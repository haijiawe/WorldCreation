//! Validation-first application of a [`ChangeSet`] to the world state.
//!
//! [`apply`] has two phases and they never interleave:
//!
//! 1. **Plan** — the whole change set is validated against the current state and the
//!    landing order is computed. This phase cannot mutate the state.
//! 2. **Land** — the mutations are written in the fixed order
//!    `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)`.
//!
//! If any mutation fails validation, [`apply`] returns an error and the state is
//! byte-identical to what it was on entry: a rejected tick leaves no partial facts
//! behind. That property is what makes "the tick either commits or it does not" true for
//! the whole kernel, not just per system.
//!
//! Within one change set a field may be written once. Writing the same field of the same
//! entity twice is a [`ApplyError::DuplicateWrite`] rather than "last write wins", because
//! silent overwrites are how non-deterministic systems hide.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Money, Stage, SystemId, Tick};

/// How far ahead an anchor may be filed, in ticks: one world year plus its grace.
///
/// An anchor that applies further out than this would be invisible to every reader and
/// would only grow the map. The bound is checked by `validate`, not by a comment.
pub const ANCHOR_WINDOW_TICKS: u64 = 4 * 400 * 24;

use crate::change::{ChangeSet, world_aggregate};
use crate::cognition::SYSTEM_COGNITION;
use crate::error::ApplyError;
use crate::event;
use crate::society::{CivilizationStage, Faction};
use crate::state::{Being, Market, WorldState};

/// Minimum accepted value of a basis-point field (`0` = no hunger, no energy).
const BASIS_POINTS_MIN: i64 = 0;

/// Longest human-readable name a faction or a being may carry, in UTF-8 bytes.
///
/// Bounded so a name cannot be used as an unbounded payload: the state is serialised and
/// cloned once per tick, and the narrative id is derived from it.
const NAME_MAX_BYTES: usize = 64;

/// Context the kernel must supply when applying a change set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplyContext {
    /// The tick being simulated. Must equal [`crate::state::WorldMeta::tick`].
    pub tick: Tick,
    /// The system whose change set this is.
    pub system_id: SystemId,
    /// The stage the system runs in, used as the primary commit-order key.
    pub stage: Stage,
}

impl ApplyContext {
    /// Creates an application context.
    #[must_use]
    pub const fn new(tick: Tick, system_id: SystemId, stage: Stage) -> Self {
        Self {
            tick,
            system_id,
            stage,
        }
    }
}

/// What one successful application did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    /// Mutations landed, including the caller's own `SetLastRun`.
    pub applied: usize,
    /// Events appended to the narrative.
    pub events_appended: usize,
}

/// Validates and lands `changes` against `state`.
///
/// # Errors
///
/// Returns the first [`ApplyError`] the plan phase finds. The state is not modified in
/// that case: validation always completes before the first write.
pub fn apply(
    state: &mut WorldState,
    changes: &ChangeSet,
    ctx: &ApplyContext,
) -> Result<ApplyReport, ApplyError> {
    let order = plan(state, changes, ctx)?;

    // `refresh_mood` asks how crowded the being's location is, and the uncached answer is an
    // O(beings) scan. A change set that refreshes a thousand moods would therefore rescan the
    // world a thousand times. The index is built once and dropped the moment a mutation lands
    // that can move or kill a being, so a refresh never reads a stale crowd.
    let mut crowd: Option<crate::cognition::Crowd> = None;

    let mut report = ApplyReport::default();
    for index in order {
        let mutation = &changes.as_slice()[index];
        land(state, mutation, ctx, &mut crowd)?;
        report.applied += 1;
        if matches!(mutation, crate::change::Mutation::AppendEvent { .. }) {
            report.events_appended += 1;
        }
    }
    Ok(report)
}

/// Validates every mutation and returns the landing order as indices into `changes`.
fn plan(
    state: &WorldState,
    changes: &ChangeSet,
    ctx: &ApplyContext,
) -> Result<Vec<usize>, ApplyError> {
    if ctx.tick != state.meta.tick {
        return Err(ApplyError::TickMismatch {
            expected: state.meta.tick,
            found: ctx.tick,
        });
    }

    let mutations = changes.as_slice();
    let mut order: Vec<usize> = (0..mutations.len()).collect();
    order.sort_by_key(|&index| {
        let mutation = &mutations[index];
        (
            ctx.stage.code(),
            ctx.system_id.get(),
            mutation.aggregate_kind(),
            mutation.subject().map_or(u128::MAX, |id| id.raw()),
            mutation.ordinal(),
            index,
        )
    });

    // The duplicate check below used a `Vec::contains`, which is O(k) per mutation and
    // therefore O(k^2) for a change set of k mutations — a thousand-being cognition tick
    // proposes two to three thousand, so the scan dominated `apply`. A set makes each check
    // O(log k). The rejection is unchanged: the same key, detected at the same mutation,
    // because the scan order over `order` is untouched.
    // 第四维之后还有一维 `discriminator`：`SetSoilWater` 的 1,000 格共用一个字段名，
    // 靠格号区分（见 `Mutation::discriminator`）。其余变体返回 `None`，键与以前逐位相同。
    let mut written: BTreeSet<(u8, &'static str, u128, &'static str, Option<u32>)> =
        BTreeSet::new();
    // Births are the one aggregate this pass creates rather than updates, so validation needs
    // to know how many it has already approved: the k-th birth of the change set must carry
    // `being_id_after(state, k)`. The offset is local to this call and dies with it, and it is
    // still derived from state — the caller cannot choose an id, only take the next ones in
    // order.
    // 出生、物种、地块、建筑、田块都是「本 pass 创建而不是更新」的聚合：第 k 个必须带
    // `*_id_after(state, k)`，所以调用方只能按顺序取下一个号，不能自己挑。五个计数器装进
    // 一个结构体，`validate` 的参数表才不会每加一种聚合就变长一次（JOB-0102 加田块时它已经
    // 到了八个参数，clippy 的 `too_many_arguments` 就是那时候响的）。
    let mut planned = Planned::default();
    for &index in &order {
        let mutation = &mutations[index];
        validate(state, mutation, ctx, &mut planned)?;
        if let Some(subject) = mutation.subject()
            && writes_one_field(mutation)
        {
            // The field is part of the key because one aggregate can hold several
            // independently writable fields of the same family: a market has one ledger per
            // good, so grain and meal stock of one location must not collide. For the eight
            // pre-existing variants the ordinal already names exactly one field, so widening
            // the key cannot reject a change set it used to accept.
            let key = (
                mutation.ordinal(),
                mutation.aggregate_kind(),
                subject.raw(),
                mutation.field(),
                mutation.discriminator(),
            );
            // `insert` reports whether the key was new, so it is the duplicate check and the
            // recording in one lookup rather than a `contains` followed by a `push`.
            if !written.insert(key) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: mutation.aggregate_kind(),
                    id: subject,
                    field: mutation.field(),
                });
            }
        }
    }

    Ok(order)
}

/// Returns `true` when the mutation overwrites a single field of one aggregate.
///
/// `AppendEvent` grows a list instead of overwriting a value, and `SetLastRun` is
/// idempotent, so neither participates in duplicate-write detection.
fn writes_one_field(mutation: &crate::change::Mutation) -> bool {
    !matches!(
        mutation,
        crate::change::Mutation::AppendEvent { .. } | crate::change::Mutation::SetLastRun { .. }
    )
}

/// 本 pass 已经批准的「创建类」聚合的个数，按聚合分栏。
///
/// 每一种都只有一个合法号：第 k 个 `AddBeing` 必须带 `being_id_after(state, k)`，第 k 块地
/// 必须带 `parcel_id_after(state, k)`，依此类推。计数器随 `plan` 的一次调用生灭，所以号只能
/// 从头往后取，调用方选不了。
#[derive(Default)]
struct Planned {
    births: u64,
    species: u64,
    parcels: u64,
    structures: u64,
    fields: u64,
    herds: u64,
    deposits: u64,
    vehicles: u64,
}

/// Validates one mutation against the pre-tick state.
///
/// `planned.births` counts the `AddBeing` mutations this change set has already approved; the
/// k-th one must carry [`crate::society::being_id_after`]`(state, k)`, which is exactly
/// [`crate::society::next_being_id`] for the first (and for a single) birth.
fn validate(
    state: &WorldState,
    mutation: &crate::change::Mutation,
    ctx: &ApplyContext,
    planned: &mut Planned,
) -> Result<(), ApplyError> {
    use crate::change::Mutation;

    match mutation {
        Mutation::SetBeingHunger { id, value } => {
            require_being(state, *id)?;
            require_basis_points("being", *id, "hunger", *value)
        }
        Mutation::SetBeingEnergy { id, value } => {
            require_being(state, *id)?;
            require_basis_points("being", *id, "energy", *value)
        }
        Mutation::SetBeingLocation { id, location } => {
            require_being(state, *id)?;
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "being",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            Ok(())
        }
        Mutation::SetBeingAlive { id, .. } => require_being(state, *id),
        Mutation::SetFoodStock { id, value } => {
            let location = state
                .physical
                .locations
                .get(id)
                .ok_or(ApplyError::UnknownEntity {
                    aggregate: "location",
                    id: *id,
                })?;
            require_food_stock(*id, *value, location.food_capacity)
        }
        Mutation::SetLastRun { system, tick } => {
            if *system != ctx.system_id {
                return Err(ApplyError::UnexpectedSystem {
                    expected: ctx.system_id,
                    found: *system,
                });
            }
            if *tick != ctx.tick {
                return Err(ApplyError::TickMismatch {
                    expected: ctx.tick,
                    found: *tick,
                });
            }
            Ok(())
        }
        Mutation::AppendEvent { draft } => {
            if state.narrative.next_sequence.checked_next().is_none() {
                return Err(ApplyError::EventSequenceOverflow);
            }
            if !state.has_entity(draft.subject) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "event subject",
                    id: draft.subject,
                });
            }
            event::event_id_for(state.narrative.next_sequence)?;
            Ok(())
        }
        Mutation::SetBeingIntent { id, .. } => {
            // The channel check comes first: a plain system emitting this mutation is a
            // structural violation (intent is an input, not a fact a simulation may invent),
            // so it must be reported as such even when the subject is also unknown. The
            // error variant is `UnexpectedSystem`, whose `Display` still talks about
            // recording a run for a system; it is the closest existing shape and the error
            // enum lives outside this crate's writable set.
            //
            // Two channels are allowed, and only two:
            //
            // * the proposal intake lands what `world-ai` proposed for a being;
            // * the cognition system fills in for every being the model did not speak for,
            //   so a world with no model still moves.
            //
            // Any other author is still refused. Which of the two wrote first this tick is
            // recorded by `land`, not decided here.
            let author = ctx.system_id;
            if author != crate::proposal::SYSTEM_PROPOSAL_INTAKE && author != SYSTEM_COGNITION {
                return Err(ApplyError::UnexpectedSystem {
                    expected: crate::proposal::SYSTEM_PROPOSAL_INTAKE,
                    found: author,
                });
            }
            require_being(state, *id)
        }
        Mutation::SetMindGoal { id, .. } => {
            require_being(state, *id)?;
            require_being_alive(state, *id)
        }
        Mutation::PushMemory { id, memory } => {
            require_being(state, *id)?;
            require_being_alive(state, *id)?;
            require_basis_points("being", *id, "salience", memory.salience)
        }
        Mutation::SetGoodStock {
            location,
            good,
            stock,
            produced_last,
            consumed_last,
        } => {
            require_market_location(state, *location)?;
            require_known_good(*location, *good)?;
            require_non_negative_grams("market", *location, "stock", *stock)?;
            require_non_negative_grams("market", *location, "produced_last", *produced_last)?;
            require_non_negative_grams("market", *location, "consumed_last", *consumed_last)
        }
        Mutation::SetGoodPrice {
            location,
            good,
            price,
        } => {
            require_market_location(state, *location)?;
            require_known_good(*location, *good)?;
            require_non_negative_money("market", *location, "price", *price)
        }
        Mutation::SetMarketTaxRate { location, tax_bp } => {
            require_market_location(state, *location)?;
            require_basis_points("market", *location, "tax_bp", *tax_bp)
        }
        Mutation::AddPolityTreasury { delta } => require_treasury_delta(state, *delta),
        Mutation::SetBeingPurse { id, value } => {
            // 新生儿也在允许之列（JOB-0111）：出生那一 tick 里，父母的钱包刚被扣、孩子的
            // 钱包要同时进账。这个人在 pre-tick 状态里还不存在，但他确实是本条 change set
            // 正在创建的那一个，判据与 `AddBeing` 完全相同（第 k 个出生必须是
            // `being_id_after(state, k)`），所以调用方依旧选不了号、也伪造不了一个。
            require_being_or_planned_birth(state, *id, planned)?;
            // 不要求活着：同一条 tick 里被饿死的人，他的欠账仍然要结；遗产也在这一 tick
            // 里从死者钱包转出去（JOB-0111 之后余额被清零，见年龄系统）。
            require_non_negative_money("being", *id, "purse", *value)
        }
        Mutation::OpenMarket { location } => {
            require_market_location(state, *location)?;
            // 一个地点一生只挂一次牌：`chartered_at` 已经是 `Some` 就是重复挂牌，拒绝而不是
            // 幂等忽略——重复挂牌会往编年史里写第二条"开张"，而那件事没有发生第二次。
            if state
                .economy
                .markets
                .get(location)
                .is_some_and(|market| market.chartered_at.is_some())
            {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "market",
                    id: *location,
                    field: "charter",
                });
            }
            Ok(())
        }
        Mutation::AddFaction {
            id,
            name,
            founded_tick,
            strength,
        } => {
            require_entity_kind("faction", *id, EntityKind::Faction, "kind")?;
            if state.society.factions.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "faction",
                    id: *id,
                    field: "faction",
                });
            }
            // A faction is founded now or in the past, never in the future: `founded_tick` is
            // narrative history, and a system that backdates it further than the tick it runs
            // in is inventing a past the world never lived through.
            let founded = founded_tick.get();
            if founded > ctx.tick.get() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "faction",
                    id: *id,
                    field: "founded_tick",
                    value: i64::try_from(founded).unwrap_or(i64::MAX),
                    min: 0,
                    max: i64::try_from(ctx.tick.get()).unwrap_or(i64::MAX),
                });
            }
            require_name("faction", *id, "name", name)?;
            require_basis_points("faction", *id, "strength", *strength)
        }
        Mutation::SetFactionStrength { id, strength } => {
            if !state.society.factions.contains_key(id) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "faction",
                    id: *id,
                });
            }
            require_basis_points("faction", *id, "strength", *strength)
        }
        Mutation::SetCivilizationStage { stage } => {
            // The stage is a one-way ratchet: equal or lower is a violation, not an
            // idempotent no-op, because silently accepting a regression would make the
            // "civilizations never go backwards" invariant unfalsifiable.
            let current = state.civilization.stage;
            if stage.ordinal() <= current.ordinal() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "civilization",
                    id: world_aggregate(),
                    field: "stage",
                    value: i64::from(stage.ordinal()),
                    min: i64::from(current.ordinal()) + 1,
                    max: i64::from(CivilizationStage::Empire.ordinal()),
                });
            }
            Ok(())
        }
        Mutation::DiscoverTech { tech } => {
            if state.civilization.discovered.contains(tech) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "civilization",
                    id: world_aggregate(),
                    field: "tech",
                });
            }
            // The ladder is cumulative: a rung is only reachable when every rung below it has
            // been discovered. With a prefix discovered, the only legal next ordinal is
            // `discovered.len()`, which is what the error range reports.
            if tech
                .prerequisites()
                .iter()
                .any(|earlier| !state.civilization.discovered.contains(earlier))
            {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "civilization",
                    id: world_aggregate(),
                    field: "tech",
                    value: i64::from(tech.code()),
                    min: 0,
                    max: i64::try_from(state.civilization.discovered.len()).unwrap_or(i64::MAX),
                });
            }
            Ok(())
        }
        Mutation::AddBeing {
            id,
            name,
            location,
            hunger,
            energy,
        } => {
            require_entity_kind("being", *id, EntityKind::Being, "kind")?;
            // §4.7.1 (revision 2): the id is not the caller's to choose. It must be exactly the
            // next id this world would issue, counting the births this change set has already
            // approved — validation sees the pre-tick state, never the post-landing one.
            let expected = crate::society::being_id_after(state, planned.births);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.society.beings.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "being",
                    id: *id,
                    field: "being",
                });
            }
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "being",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            require_name("being", *id, "name", name)?;
            require_basis_points("being", *id, "hunger", *hunger)?;
            require_basis_points("being", *id, "energy", *energy)?;
            planned.births = planned.births.saturating_add(1);
            Ok(())
        }
        Mutation::SetSoilWater { cell, value } => {
            // 三条都要在这里挡住，落地时才有资格相信输入：格号在网格内、含水量非负、
            // 含水量不超过这一世界的土壤桶容量。容量来自 `state.hydro.basin`，不是系统
            // 自己算的数，所以系统写不出「比桶还满」的土壤水。
            let cells = state.hydro.cell_count();
            if *cell >= cells {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "hydro",
                    id: world_aggregate(),
                    field: "cell",
                    value: i64::from(*cell),
                    min: 0,
                    max: i64::from(cells).saturating_sub(1),
                });
            }
            let capacity_um = state.hydro.basin.capacity().get();
            if value.get() < 0 || value.get() > capacity_um {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "hydro",
                    id: world_aggregate(),
                    field: "soil_water",
                    value: value.get(),
                    min: 0,
                    max: capacity_um,
                });
            }
            Ok(())
        }
        Mutation::SetWaterDay { value } => {
            // 水账的五条闭合断言里有四条在这里挡（第五条逐格账由 `world-hydro` 保证）：
            // 块数、非负、供给 ≤ 需求、缺口 = 需求 − 供给、产流 = 取水 + 进河道、
            // 取水 = 供给 + 损失。**系统自己不用 `.max(0)` 抹平**（`docs/14` §71），
            // 这里拒的是整条 change set，不是一个字段。
            let blocks = crate::water::SUBCATCHMENTS;
            for (field, length) in [
                ("share_ppm", value.share_ppm.len()),
                ("runoff_ml_day", value.runoff_ml_day.len()),
                ("abstracted_ml_day", value.abstracted_ml_day.len()),
                ("to_channel_ml_day", value.to_channel_ml_day.len()),
                ("lost_ml_day", value.lost_ml_day.len()),
                ("runoff_ml_year", value.runoff_ml_year.len()),
                ("abstracted_ml_year", value.abstracted_ml_year.len()),
                ("to_channel_ml_year", value.to_channel_ml_year.len()),
                ("lost_ml_year", value.lost_ml_year.len()),
            ] {
                if length != blocks {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "water",
                        id: world_aggregate(),
                        field,
                        value: length as i64,
                        min: blocks as i64,
                        max: blocks as i64,
                    });
                }
            }
            for (field, series) in [
                ("runoff_ml_day", &value.runoff_ml_day),
                ("abstracted_ml_day", &value.abstracted_ml_day),
                ("to_channel_ml_day", &value.to_channel_ml_day),
                ("lost_ml_day", &value.lost_ml_day),
                ("runoff_ml_year", &value.runoff_ml_year),
                ("abstracted_ml_year", &value.abstracted_ml_year),
                ("to_channel_ml_year", &value.to_channel_ml_year),
                ("lost_ml_year", &value.lost_ml_year),
            ] {
                for entry in series.iter() {
                    if *entry < 0 {
                        return Err(ApplyError::ValueOutOfRange {
                            aggregate: "water",
                            id: world_aggregate(),
                            field,
                            value: *entry,
                            min: 0,
                            max: i64::MAX,
                        });
                    }
                }
            }

            // 闭合断言本身只写一份，在 `WaterNet` 里；这里把它翻成一个拒绝。
            // 一行不成立就整条 change set 不落地，所以「水凭空消失」在 applier 这一层就进不来。
            //
            // R8 起 D 断言（`runoff − abstracted − to_channel == ΔS`）需要**上一天**的库存，
            // 所以走 `closure_error_against`：先把 `state.water.stored_ml`（写之前的那份）
            // 交进去，C 与 E 两条不需要历史的仍在 `closure_error` 里查。**用单参版本会让 D
            // 静默失守**——那正是「水凭空消失」最可能进来的地方。
            if value
                .closure_error_against(Some(&state.water.stored_ml))
                .is_some()
            {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "water",
                    id: world_aggregate(),
                    field: "closure",
                    value: 0,
                    min: 0,
                    max: 0,
                });
            }
            Ok(())
        }
        Mutation::SetBiomass { species, value } => {
            // Only a species that is on the roster has a ledger entry to write. Writing biomass
            // for an unknown id would invent a ghost species that no roster lists and no view can
            // explain, so it is an unknown entity rather than an implicit insertion.
            if !crate::nature::ecology::is_known_species(state, *species) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "ecology",
                    id: *species,
                });
            }
            require_non_negative_grams("ecology", *species, "biomass", *value)
        }
        Mutation::SetRegionCapacity { id, food_capacity } => {
            if !state.physical.regions.contains_key(id) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "region",
                    id: *id,
                });
            }
            require_non_negative_grams("region", *id, "food_capacity", *food_capacity)
        }
        Mutation::SetLocationCapacity {
            id,
            food_capacity,
            regen_per_tick,
        } => {
            if !state.physical.locations.contains_key(id) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "location",
                    id: *id,
                });
            }
            require_non_negative_grams("location", *id, "food_capacity", *food_capacity)?;
            require_non_negative_grams("location", *id, "regen_per_tick", *regen_per_tick)
        }
        Mutation::AddSpecies {
            id,
            name,
            trophic_code,
            biomass,
        } => {
            require_entity_kind("ecology", *id, EntityKind::CreatureSpecies, "kind")?;
            // The id is not the caller's to choose, exactly as with `AddBeing`: it must be the
            // next id this world would issue, counting the species this change set has already
            // approved. Validation sees the pre-tick state, never the post-landing one.
            let expected = crate::nature::ecology::species_id_after(state, planned.species);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "ecology",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if crate::nature::ecology::is_known_species(state, *id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "ecology",
                    id: *id,
                    field: "species",
                });
            }
            require_name("ecology", *id, "name", name)?;
            if *trophic_code > crate::nature::ecology::TROPHIC_MAX {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "ecology",
                    id: *id,
                    field: "trophic_code",
                    value: i64::from(*trophic_code),
                    min: 0,
                    max: i64::from(crate::nature::ecology::TROPHIC_MAX),
                });
            }
            require_non_negative_grams("ecology", *id, "biomass", *biomass)?;
            planned.species = planned.species.saturating_add(1);
            Ok(())
        }
        Mutation::TakeAnchor {
            being,
            anchor,
            tick,
        } => {
            require_being(state, *being)?;
            require_being_alive(state, *being)?;
            // An anchor filed for a tick already decided would rewrite history, so the window
            // is open-only. The window is also bounded: an anchor that applies ten years from
            // now changes nothing a reader can see.
            if *tick < ctx.tick {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *being,
                    field: "anchor_tick",
                    value: i64::try_from(tick.get()).unwrap_or(i64::MAX),
                    min: i64::try_from(ctx.tick.get()).unwrap_or(0),
                    max: i64::try_from(ctx.tick.get())
                        .unwrap_or(0)
                        .saturating_add(i64::try_from(ANCHOR_WINDOW_TICKS).unwrap_or(0)),
                });
            }
            if anchor.subject != *being {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *being,
                    field: "anchor_subject",
                    value: i64::try_from(anchor.subject.raw()).unwrap_or(i64::MAX),
                    min: i64::try_from(being.raw()).unwrap_or(0),
                    max: i64::try_from(being.raw()).unwrap_or(0),
                });
            }
            if anchor.label.is_empty() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *being,
                    field: "anchor_label",
                    value: 0,
                    min: 1,
                    max: 64,
                });
            }
            Ok(())
        }
        Mutation::FoundParcel {
            id,
            location,
            kind,
            area_bp,
            holder,
            rent_bp,
        } => {
            require_entity_kind("parcel", *id, EntityKind::Parcel, "kind")?;
            let expected = crate::material::parcel_id_after(state, planned.parcels);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "parcel",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.material.parcels.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "parcel",
                    id: *id,
                    field: "parcel",
                });
            }
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "parcel",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            if !kind.is_known() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "parcel",
                    id: *id,
                    field: "kind",
                    value: i64::from(kind.code()),
                    min: 0,
                    max: i64::from(
                        u32::try_from(crate::material::ParcelKind::ALL.len() - 1).unwrap_or(0),
                    ),
                });
            }
            // 地块不能铺满一个地点：面积是份额，合计超过 10_000 就等于凭空多出土地。
            let used = crate::material::area_used_bp(state, *location);
            let requested = u32::try_from(area_bp.get()).unwrap_or(0);
            if area_bp.get() <= 0 || used.saturating_add(requested) > 10_000 {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "parcel",
                    id: *id,
                    field: "area_bp",
                    value: i64::from(requested),
                    min: 1,
                    max: i64::from(10_000u32.saturating_sub(used)),
                });
            }
            require_basis_points("parcel", *id, "rent_bp", *rent_bp)?;
            if let Some(holder) = holder {
                require_being_or_faction(state, *holder)?;
            }
            planned.parcels = planned.parcels.saturating_add(1);
            Ok(())
        }
        Mutation::TransferParcel { id, holder } => {
            require_parcel(state, *id)?;
            if let Some(holder) = holder {
                require_being_or_faction(state, *holder)?;
            }
            Ok(())
        }
        Mutation::SetParcelRent { id, rent_bp } => {
            require_parcel(state, *id)?;
            require_basis_points("parcel", *id, "rent_bp", *rent_bp)
        }
        Mutation::ImproveParcel { id, improved_bp } => {
            require_parcel(state, *id)?;
            require_basis_points("parcel", *id, "improved_bp", *improved_bp)
        }
        Mutation::SetParcelArrears { id, arrears_days } => {
            require_parcel(state, *id)?;
            // 欠租天数只增不跳：一次写入一年欠租等于跳过 360 次收租，所以上限就是收回
            // 门槛再加一天，越过门槛的土地本来就该被收回。
            if *arrears_days > crate::material::ARREARS_DAYS_BEFORE_SEIZURE.saturating_add(1) {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "parcel",
                    id: *id,
                    field: "arrears_days",
                    value: i64::from(*arrears_days),
                    min: 0,
                    max: i64::from(crate::material::ARREARS_DAYS_BEFORE_SEIZURE.saturating_add(1)),
                });
            }
            Ok(())
        }
        Mutation::FoundStructure {
            id,
            location,
            parcel,
            work,
            owner,
        } => {
            require_entity_kind("structure", *id, EntityKind::Structure, "kind")?;
            let expected = crate::material::structure_id_after(state, planned.structures);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.material.structures.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "structure",
                    id: *id,
                    field: "structure",
                });
            }
            let Some(site) = state.material.parcels.get(parcel) else {
                return Err(ApplyError::DanglingReference {
                    aggregate: "structure",
                    id: *id,
                    field: "parcel",
                    target: *parcel,
                });
            };
            // 建筑必须立在自己的地块上：地块属于另一个地点还去盖房，等于在一个地方盖出
            // 来却算在别处。
            if site.location != *location {
                return Err(ApplyError::DanglingReference {
                    aggregate: "structure",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            // 只有宅地能起房子；其它用途的地在 JOB-0098 之后各归各的系统。
            if site.kind != crate::material::ParcelKind::URBAN {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "parcel_kind",
                    value: i64::from(site.kind.code()),
                    min: i64::from(crate::material::ParcelKind::URBAN.code()),
                    max: i64::from(crate::material::ParcelKind::URBAN.code()),
                });
            }
            if !state
                .material
                .catalog
                .works
                .iter()
                .any(|row| row.id == *work)
            {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "work",
                    value: i64::from(*work),
                    min: 0,
                    max: i64::from(
                        u32::try_from(state.material.catalog.works.len().saturating_sub(1))
                            .unwrap_or(0),
                    ),
                });
            }
            if let Some(owner) = owner {
                require_being_or_faction(state, *owner)?;
            }
            planned.structures = planned.structures.saturating_add(1);
            Ok(())
        }
        Mutation::AdvanceConstruction { id, progress_bp } => {
            let Some(structure) = state.material.structures.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            require_basis_points("structure", *id, "progress_bp", *progress_bp)?;
            // 进度不许倒退：它在世界里只会被施工往上推，倒退说明有人把上一次的读数
            // 当成增量写了。
            if progress_bp.get() < structure.progress_bp.get() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "progress_bp",
                    value: i64::from(progress_bp.get()),
                    min: i64::from(structure.progress_bp.get()),
                    max: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
                });
            }
            Ok(())
        }
        Mutation::DamageStructure { id, condition_bp } => {
            if !state.material.structures.contains_key(id) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            }
            require_basis_points("structure", *id, "condition_bp", *condition_bp)
        }
        Mutation::RepairStructure { id, condition_bp } => {
            let Some(structure) = state.material.structures.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            // 工地不能修：还没落成的东西没有「完好度」可言，先盖完再说。
            if !structure.is_built() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "condition_bp",
                    value: i64::from(condition_bp.get()),
                    min: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
                    max: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
                });
            }
            require_basis_points("structure", *id, "condition_bp", *condition_bp)?;
            // 维修只能往上：往下是 DamageStructure 的事。
            if condition_bp.get() < structure.condition_bp.get() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "condition_bp",
                    value: i64::from(condition_bp.get()),
                    min: i64::from(structure.condition_bp.get()),
                    max: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
                });
            }
            Ok(())
        }
        Mutation::RemoveStructure { id } => {
            if !state.material.structures.contains_key(id) {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            }
            Ok(())
        }
        Mutation::SetBeingTrade { id, trade } => {
            require_being(state, *id)?;
            if !trade.is_known() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *id,
                    field: "trade",
                    value: i64::from(trade.code()),
                    min: 0,
                    max: i64::from(crate::labour::Trade::COUNT),
                });
            }
            Ok(())
        }
        Mutation::SetBeingWorkplace { id, workplace } => {
            require_being(state, *id)?;
            if let Some(structure) = workplace {
                let Some(found) = state.material.structures.get(structure) else {
                    return Err(ApplyError::DanglingReference {
                        aggregate: "being",
                        id: *id,
                        field: "workplace",
                        target: *structure,
                    });
                };
                if !found.is_built() {
                    return Err(ApplyError::DanglingReference {
                        aggregate: "being",
                        id: *id,
                        field: "workplace",
                        target: *structure,
                    });
                }
            }
            Ok(())
        }
        Mutation::SetBeingHome { id, home } => {
            require_being(state, *id)?;
            if let Some(structure) = home {
                let Some(found) = state.material.structures.get(structure) else {
                    return Err(ApplyError::DanglingReference {
                        aggregate: "being",
                        id: *id,
                        field: "home",
                        target: *structure,
                    });
                };
                if !found.is_built() {
                    return Err(ApplyError::DanglingReference {
                        aggregate: "being",
                        id: *id,
                        field: "home",
                        target: *structure,
                    });
                }
            }
            Ok(())
        }
        Mutation::SetBeingSkill { id, skill_bp } => {
            require_being(state, *id)?;
            require_basis_points("being", *id, "skill_bp", *skill_bp)
        }
        Mutation::SetBeingLife {
            id,
            age_days,
            lifespan_days,
        } => {
            require_being(state, *id)?;
            // 寿数必须是个正经的寿数：零岁就死的命在表里没有意义，长过上限的命是数据错误。
            let days_per_year = state.rules.days_per_year.max(1);
            let max_span = crate::aging::MAX_LIFESPAN_YEARS.saturating_mul(days_per_year);
            if *lifespan_days == 0 || *lifespan_days > max_span {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *id,
                    field: "lifespan_days",
                    value: i64::from(*lifespan_days),
                    min: 1,
                    max: i64::from(max_span),
                });
            }
            // 年龄允许越过寿数一格：越过的那一 tick 就是要死的那一 tick，先记上再发讣告。
            let max_age = max_span.saturating_add(days_per_year);
            if *age_days > max_age {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "being",
                    id: *id,
                    field: "age_days",
                    value: i64::from(*age_days),
                    min: 0,
                    max: i64::from(max_age),
                });
            }
            Ok(())
        }
        Mutation::FoundField {
            id,
            location,
            parcel,
            crop,
        } => {
            require_entity_kind("field", *id, EntityKind::Field, "kind")?;
            let expected = crate::material::field_id_after(state, planned.fields);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "field",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.material.fields.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "field",
                    id: *id,
                    field: "field",
                });
            }
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "field",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            let Some(found) = state.material.parcels.get(parcel) else {
                return Err(ApplyError::DanglingReference {
                    aggregate: "field",
                    id: *id,
                    field: "parcel",
                    target: *parcel,
                });
            };
            // 只有耕地能种：林地放羊、水面打鱼，都不是田。
            if found.kind != crate::material::ParcelKind::ARABLE {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "field",
                    id: *id,
                    field: "parcel_kind",
                    value: i64::from(found.kind.code()),
                    min: i64::from(crate::material::ParcelKind::ARABLE.code()),
                    max: i64::from(crate::material::ParcelKind::ARABLE.code()),
                });
            }
            // 一块地只能有一块田：叠着种两块，等于同一片地收两份租。
            if let Some(existing) = state
                .material
                .fields
                .values()
                .find(|field| field.parcel == *parcel)
            {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "field",
                    id: existing.id,
                    field: "parcel",
                });
            }
            // 作物必须在目录里；目录是这个世界的，不是编译期的。
            if state.material.catalog.crop(*crop).is_none() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "field",
                    id: *id,
                    field: "crop",
                    value: i64::from(*crop),
                    min: 0,
                    max: i64::try_from(state.material.catalog.crops.len().saturating_sub(1))
                        .unwrap_or(0),
                });
            }
            planned.fields = planned.fields.saturating_add(1);
            Ok(())
        }
        Mutation::SetFieldGrowth { id, growth_bp } => {
            require_field(state, *id)?;
            require_basis_points("field", *id, "growth_bp", *growth_bp)
        }
        Mutation::FoundHerd {
            id,
            location,
            parcel,
            breed,
            head_count,
        } => {
            require_entity_kind("herd", *id, EntityKind::Herd, "kind")?;
            let expected = crate::material::herd_id_after(state, planned.herds);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "herd",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.material.herds.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "herd",
                    id: *id,
                    field: "herd",
                });
            }
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "herd",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            let Some(found) = state.material.parcels.get(parcel) else {
                return Err(ApplyError::DanglingReference {
                    aggregate: "herd",
                    id: *id,
                    field: "parcel",
                    target: *parcel,
                });
            };
            // 只有牧场能放牧：耕地上种庄稼，林地里砍柴。
            if found.kind != crate::material::ParcelKind::PASTURE {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "herd",
                    id: *id,
                    field: "parcel_kind",
                    value: i64::from(found.kind.code()),
                    min: i64::from(crate::material::ParcelKind::PASTURE.code()),
                    max: i64::from(crate::material::ParcelKind::PASTURE.code()),
                });
            }
            // 一块牧场只能养一群：草就那么多。
            if let Some(existing) = state
                .material
                .herds
                .values()
                .find(|herd| herd.parcel == *parcel)
            {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "herd",
                    id: existing.id,
                    field: "parcel",
                });
            }
            // 品种必须在目录里；目录是这个世界的，不是编译期的。
            if state.material.catalog.breed(*breed).is_none() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "herd",
                    id: *id,
                    field: "breed",
                    value: i64::from(*breed),
                    min: 0,
                    max: i64::try_from(state.material.catalog.breeds.len().saturating_sub(1))
                        .unwrap_or(0),
                });
            }
            // 一群至少要有一头，否则它不叫一群。
            if *head_count == 0 {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "herd",
                    id: *id,
                    field: "head_count",
                    value: 0,
                    min: 1,
                    max: i64::from(u32::MAX),
                });
            }
            planned.herds = planned.herds.saturating_add(1);
            Ok(())
        }
        Mutation::SetHerdVitals {
            id,
            head_count,
            condition_bp,
            fed_bp,
            ..
        } => {
            require_herd(state, *id)?;
            if *head_count == 0 {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "herd",
                    id: *id,
                    field: "head_count",
                    value: 0,
                    min: 1,
                    max: i64::from(u32::MAX),
                });
            }
            require_basis_points("herd", *id, "condition_bp", *condition_bp)?;
            require_basis_points("herd", *id, "fed_bp", *fed_bp)
        }
        Mutation::RemoveHerd { id } => require_herd(state, *id),
        Mutation::FoundDeposit {
            id,
            location,
            parcel,
            good,
            reserve_g,
        } => {
            require_entity_kind("deposit", *id, EntityKind::Deposit, "kind")?;
            let expected = crate::material::deposit_id_after(state, planned.deposits);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "deposit",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.material.deposits.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "deposit",
                    id: *id,
                    field: "deposit",
                });
            }
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "deposit",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            let Some(found) = state.material.parcels.get(parcel) else {
                return Err(ApplyError::DanglingReference {
                    aggregate: "deposit",
                    id: *id,
                    field: "parcel",
                    target: *parcel,
                });
            };
            // 矿脉只压矿地：别的地方没有可采的东西。
            if found.kind != crate::material::ParcelKind::MINE {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "deposit",
                    id: *id,
                    field: "parcel_kind",
                    value: i64::from(found.kind.code()),
                    min: i64::from(crate::material::ParcelKind::MINE.code()),
                    max: i64::from(crate::material::ParcelKind::MINE.code()),
                });
            }
            // 一块矿地只压一条脉：同一块地上不该有第二个储量。
            if let Some(existing) = state
                .material
                .deposits
                .values()
                .find(|deposit| deposit.parcel == *parcel)
            {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "deposit",
                    id: existing.id,
                    field: "parcel",
                });
            }
            if !crate::state::GoodId::new(*good).is_known() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "deposit",
                    id: *id,
                    field: "good",
                    value: i64::from(*good),
                    min: 0,
                    max: i64::from(crate::state::GoodId::COUNT),
                });
            }
            if *reserve_g < 0 {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "deposit",
                    id: *id,
                    field: "reserve_g",
                    value: *reserve_g,
                    min: 0,
                    max: i64::MAX,
                });
            }
            planned.deposits = planned.deposits.saturating_add(1);
            Ok(())
        }
        Mutation::SetDepositMined { id, mined_g } => {
            require_deposit(state, *id)?;
            let Some(deposit) = state.material.deposits.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "deposit",
                    id: *id,
                });
            };
            // 采走的量是累计的绝对量：写得比现在还少等于把矿倒回地里。
            let floor = deposit.mined_g.get();
            let ceiling = deposit.reserve_g.get();
            if *mined_g < floor || *mined_g > ceiling {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "deposit",
                    id: *id,
                    field: "mined_g",
                    value: *mined_g,
                    min: floor,
                    max: ceiling,
                });
            }
            Ok(())
        }
        Mutation::CommissionVehicle {
            id,
            structure,
            location,
            work,
        } => {
            require_entity_kind("vehicle", *id, EntityKind::Vehicle, "kind")?;
            let expected = crate::material::vehicle_id_after(state, planned.vehicles);
            if *id != expected {
                let value = i64::try_from(id.counter()).unwrap_or(i64::MAX);
                let expected = i64::try_from(expected.counter()).unwrap_or(i64::MAX);
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "id",
                    value,
                    min: expected,
                    max: expected,
                });
            }
            if state.material.vehicles.contains_key(id) {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "vehicle",
                    id: *id,
                    field: "vehicle",
                });
            }
            let Some(built) = state.material.structures.get(structure) else {
                return Err(ApplyError::DanglingReference {
                    aggregate: "vehicle",
                    id: *id,
                    field: "structure",
                    target: *structure,
                });
            };
            // 只有落成的载具作品才派生出载具：工地上的板车不能下水。
            if !built.is_built() {
                return Err(ApplyError::DanglingReference {
                    aggregate: "vehicle",
                    id: *id,
                    field: "structure",
                    target: *structure,
                });
            }
            // 作品本身必须是载具（works.json 的 kind）。
            let is_vehicle_work = state
                .material
                .catalog
                .work(built.work)
                .is_some_and(|def| def.kind == "vehicle");
            if !is_vehicle_work || built.work != *work {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "work",
                    value: i64::from(*work),
                    min: i64::from(built.work),
                    max: i64::from(built.work),
                });
            }
            // 一座作品只派生一辆：同一座车棚里不该凭空多出一辆车。
            if let Some(existing) = state
                .material
                .vehicles
                .values()
                .find(|vehicle| vehicle.structure == *structure)
            {
                return Err(ApplyError::DuplicateWrite {
                    aggregate: "vehicle",
                    id: existing.id,
                    field: "structure",
                });
            }
            if built.location != *location {
                return Err(ApplyError::DanglingReference {
                    aggregate: "vehicle",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            planned.vehicles = planned.vehicles.saturating_add(1);
            Ok(())
        }
        Mutation::SetVehicleCargo {
            id,
            location,
            cargo,
            condition_bp,
        } => {
            require_vehicle(state, *id)?;
            if !state.physical.locations.contains_key(location) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "vehicle",
                    id: *id,
                    field: "location",
                    target: *location,
                });
            }
            let Some(vehicle) = state.material.vehicles.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "vehicle",
                    id: *id,
                });
            };
            require_basis_points("vehicle", *id, "condition_bp", *condition_bp)?;
            let mut total: i64 = 0;
            for (good, grams) in cargo {
                if grams.get() < 0 {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "vehicle",
                        id: *id,
                        field: "cargo",
                        value: grams.get(),
                        min: 0,
                        max: i64::MAX,
                    });
                }
                if !crate::state::GoodId::new(good.code()).is_known() {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "vehicle",
                        id: *id,
                        field: "cargo",
                        value: i64::from(good.code()),
                        min: 0,
                        max: i64::from(crate::state::GoodId::COUNT),
                    });
                }
                total = total.saturating_add(grams.get());
            }
            // 装不下就别装：载重是作品定义乘完好度，坏车拉得少。
            let capacity = state.material.catalog.work(vehicle.work).map_or(0, |def| {
                crate::material::vehicle_capacity(def.capacity, *condition_bp)
            });
            if total > capacity {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "cargo",
                    value: total,
                    min: 0,
                    max: capacity,
                });
            }
            Ok(())
        }
        Mutation::DepartVehicle {
            id,
            origin,
            destination,
            arrive_tick,
            cargo,
        } => {
            require_vehicle(state, *id)?;
            let Some(vehicle) = state.material.vehicles.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "vehicle",
                    id: *id,
                });
            };
            // 一辆车同一时刻只有一段行程：在途的车不能再出发，否则第二段行程会把第一段
            // 整个盖掉，货凭空少一份。
            if vehicle.in_transit.is_some() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "in_transit",
                    value: 1,
                    min: 0,
                    max: 0,
                });
            }
            // 出发地必须是车此刻停的地方：不认这个，就能一笔把车从任意地点发出去而不先
            // 跑过去，位置事实与行程事实各说各的。
            if vehicle.location != *origin {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "origin",
                    value: i64::try_from(origin.raw()).unwrap_or(i64::MAX),
                    min: i64::try_from(vehicle.location.raw()).unwrap_or(i64::MAX),
                    max: i64::try_from(vehicle.location.raw()).unwrap_or(i64::MAX),
                });
            }
            if !state.physical.locations.contains_key(destination) {
                return Err(ApplyError::DanglingReference {
                    aggregate: "vehicle",
                    id: *id,
                    field: "destination",
                    target: *destination,
                });
            }
            // 原地打转不是一趟运输：到站就等于出发，车白烧燃料。
            if destination == origin {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "destination",
                    value: i64::try_from(destination.raw()).unwrap_or(i64::MAX),
                    min: 0,
                    max: i64::try_from(origin.raw()).unwrap_or(i64::MAX),
                });
            }
            // 到站必须在未来：落在当前 tick 或更早的行程会在下一条 tick 立刻到站，等于
            // 把「在途」这个状态又抹平成瞬移。
            if *arrive_tick <= ctx.tick {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "arrive_tick",
                    value: i64::try_from(arrive_tick.get()).unwrap_or(i64::MAX),
                    min: i64::try_from(ctx.tick.get().saturating_add(1)).unwrap_or(i64::MAX),
                    max: i64::MAX,
                });
            }
            let mut total: i64 = 0;
            for (good, grams) in cargo {
                if grams.get() < 0 {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "vehicle",
                        id: *id,
                        field: "cargo",
                        value: grams.get(),
                        min: 0,
                        max: i64::MAX,
                    });
                }
                if !crate::state::GoodId::new(good.code()).is_known() {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "vehicle",
                        id: *id,
                        field: "cargo",
                        value: i64::from(good.code()),
                        min: 0,
                        max: i64::from(crate::state::GoodId::COUNT),
                    });
                }
                total = total.saturating_add(grams.get());
            }
            // 载重按车**此刻**的完好度算：磨损在出发时才结算，所以出发这一笔用的是出发
            // 前的完好度。装不下就整笔拒绝，不做「悄悄少装一点」。
            let capacity = state.material.catalog.work(vehicle.work).map_or(0, |def| {
                crate::material::vehicle_capacity(def.capacity, vehicle.condition_bp)
            });
            if total > capacity {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "cargo",
                    value: total,
                    min: 0,
                    max: capacity,
                });
            }
            Ok(())
        }
        Mutation::SetVehicleArrived { id, condition_bp } => {
            require_vehicle(state, *id)?;
            let Some(vehicle) = state.material.vehicles.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "vehicle",
                    id: *id,
                });
            };
            let Some(transit) = vehicle.in_transit else {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "in_transit",
                    value: 0,
                    min: 1,
                    max: 1,
                });
            };
            // 早到不是到：到站这一笔只认已经走过的行程。提前落库会让位置比行程先动，
            // 按地点读状态的人就会看到「车到了但船还在开」。
            if transit.arrive_tick > ctx.tick {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "vehicle",
                    id: *id,
                    field: "arrive_tick",
                    value: i64::try_from(transit.arrive_tick.get()).unwrap_or(i64::MAX),
                    min: 0,
                    max: i64::try_from(ctx.tick.get()).unwrap_or(i64::MAX),
                });
            }
            require_basis_points("vehicle", *id, "condition_bp", *condition_bp)?;
            Ok(())
        }
        Mutation::SetStructureStores { id, stores } => {
            let Some(structure) = state.material.structures.get(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            // 工地不能存货：仓容是落成之后才有的。允许工地入库会让「先囤货再盖房」
            // 绕开仓容。
            if !structure.is_built() {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "progress_bp",
                    value: i64::from(structure.progress_bp.get()),
                    min: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
                    max: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
                });
            }
            for (good, grams) in stores {
                if grams.get() < 0 {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "structure",
                        id: *id,
                        field: "stores",
                        value: grams.get(),
                        min: 0,
                        max: i64::MAX,
                    });
                }
                if !crate::state::GoodId::new(good.code()).is_known() {
                    return Err(ApplyError::ValueOutOfRange {
                        aggregate: "structure",
                        id: *id,
                        field: "stores",
                        value: i64::from(good.code()),
                        min: 0,
                        max: i64::from(crate::state::GoodId::COUNT),
                    });
                }
            }
            // 仓容是真的：能装多少克由作品定义说（JOB-0104）。
            //
            // 只有粮仓的容量按克解释；工坊与磨坊的容量是零，等于不许囤货。这条让
            // 「先囤满一座粮仓再谈别的」成为世界里要花钱的事，而不是账上随便写个数字。
            // 判断与物流系统的入仓计划共用一处（JOB-0110），免得两边走散。
            let capacity =
                crate::material::store_capacity_in(&state.material.catalog, structure.work);
            let mut total: i64 = 0;
            for grams in stores.values() {
                total = total.saturating_add(grams.get());
            }
            if total > capacity {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "structure",
                    id: *id,
                    field: "stores",
                    value: total,
                    min: 0,
                    max: capacity,
                });
            }
            Ok(())
        }
    }
}

/// Writes one validated mutation. Existence was proven by [`validate`].
///
/// `crowd` is the location -> living-count index shared across one [`apply`] call; the arms
/// that can change a location's living count set it to `None` so the next mood refresh
/// rebuilds it instead of reading a stale crowd.
fn land(
    state: &mut WorldState,
    mutation: &crate::change::Mutation,
    ctx: &ApplyContext,
    crowd: &mut Option<crate::cognition::Crowd>,
) -> Result<(), ApplyError> {
    use crate::change::Mutation;

    match mutation {
        Mutation::SetBeingHunger { id, value } => with_being(state, *id, |being| {
            being.hunger = *value;
        }),
        Mutation::SetBeingEnergy { id, value } => with_being(state, *id, |being| {
            being.energy = *value;
        }),
        Mutation::SetBeingLocation { id, location } => {
            *crowd = None;
            with_being(state, *id, |being| {
                being.location = *location;
            })
        }
        Mutation::SetBeingAlive { id, value } => {
            *crowd = None;
            with_being(state, *id, |being| {
                being.alive = *value;
            })
        }
        Mutation::SetFoodStock { id, value } => {
            let Some(location) = state.physical.locations.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "location",
                    id: *id,
                });
            };
            location.food_stock = *value;
            Ok(())
        }
        Mutation::SetLastRun { system, tick } => {
            state.system_state.record_run(*system, *tick);
            Ok(())
        }
        Mutation::AppendEvent { draft } => {
            event::append(state, ctx.tick, draft)?;
            Ok(())
        }
        Mutation::SetBeingIntent { id, intent } => {
            // `Being` is deliberately untouched: the intent lives in
            // `Society::intents`, next to the being rather than inside it. Channel and
            // subject were proven by `validate`.
            state.society.intents.insert(*id, *intent);
            // Record *when*. Both channels land through this arm, so this one write is the
            // single fact that tells `cognition_system` somebody already spoke for this
            // being on this tick — whichever of the two spoke. Writing it anywhere else
            // would let a model proposal be overwritten in the same tick, or leave an expired
            // intent in place forever.
            state.society.intents_decided_at.insert(*id, ctx.tick);
            Ok(())
        }
        Mutation::SetMindGoal { id, goal } => {
            // Existence and life were proven by `validate`. A being's goal is authored;
            // its mood is not, which is why the refresh happens here rather than as a
            // mutation of its own (see `crate::cognition`).
            state.narrative.minds.entry(*id).or_default().goal = *goal;
            let index = crowd.get_or_insert_with(|| crate::cognition::Crowd::of(state));
            crate::cognition::refresh_mood_with(state, index, *id);
            Ok(())
        }
        Mutation::PushMemory { id, memory } => {
            // `remember` enforces `MEMORY_CAP` by dropping the oldest recollection, so a
            // world that runs for ten thousand ticks still holds at most
            // `MEMORY_CAP` memories per being.
            state
                .narrative
                .minds
                .entry(*id)
                .or_default()
                .remember(*memory);
            let index = crowd.get_or_insert_with(|| crate::cognition::Crowd::of(state));
            crate::cognition::refresh_mood_with(state, index, *id);
            Ok(())
        }
        Mutation::SetGoodStock {
            location,
            good,
            stock,
            produced_last,
            consumed_last,
        } => {
            let ledger = ledger_mut(state, *location, *good)?;
            ledger.stock = *stock;
            ledger.produced_last = *produced_last;
            ledger.consumed_last = *consumed_last;
            Ok(())
        }
        Mutation::SetGoodPrice {
            location,
            good,
            price,
        } => {
            let ledger = ledger_mut(state, *location, *good)?;
            ledger.price = *price;
            Ok(())
        }
        Mutation::SetMarketTaxRate { location, tax_bp } => {
            let market = market_mut(state, *location)?;
            market.tax_bp = *tax_bp;
            Ok(())
        }
        Mutation::AddPolityTreasury { delta } => {
            // Accumulating, not assigning: the treasury is a running balance and two
            // collectors may reach it in one tick. Overflow is an error, never a saturating
            // clamp — money that silently disappears is worse than a refused tick.
            let Some(next) = state.polity.treasury.checked_add(*delta) else {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "polity",
                    id: world_aggregate(),
                    field: "treasury",
                    value: delta.get(),
                    min: i64::MIN.saturating_sub(state.polity.treasury.get()),
                    max: i64::MAX.saturating_sub(state.polity.treasury.get()),
                });
            };
            state.polity.treasury = next;
            Ok(())
        }
        Mutation::SetBeingPurse { id, value } => {
            // 赋值，不是累加：写者在读到的余额上自己加减，见 `Mutation::SetBeingPurse` 的文档。
            state.economy.purses.insert(*id, *value);
            Ok(())
        }
        Mutation::OpenMarket { location } => {
            // 账本可能已经存在（某个流量先到过），所以这里不是 `insert` 一个新市场，而是给
            // 已经在那儿的那本账挂牌；牌只在 `None` 时写，`validate` 已经拒绝过重复。
            let market = market_mut(state, *location)?;
            market.chartered_at = Some(ctx.tick);
            Ok(())
        }
        Mutation::AddFaction {
            id,
            name,
            founded_tick,
            strength,
        } => {
            state.society.factions.insert(
                *id,
                Faction {
                    id: *id,
                    name: name.clone(),
                    founded_tick: *founded_tick,
                    strength: *strength,
                },
            );
            Ok(())
        }
        Mutation::SetFactionStrength { id, strength } => {
            let Some(faction) = state.society.factions.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "faction",
                    id: *id,
                });
            };
            faction.strength = *strength;
            Ok(())
        }
        Mutation::SetCivilizationStage { stage } => {
            // `stage_since` is the tick the rung was reached, so it moves with the rung and
            // only when the applier has accepted a strictly higher one.
            state.civilization.stage = *stage;
            state.civilization.stage_since = ctx.tick;
            Ok(())
        }
        Mutation::DiscoverTech { tech } => {
            state.civilization.discovered.insert(*tech);
            Ok(())
        }
        Mutation::AddBeing {
            id,
            name,
            location,
            hunger,
            energy,
        } => {
            // `alive: true` is the only value a birth may take. Nothing here can kill: death
            // is `Mutation::SetBeingAlive`；needs / aging / war / exploration 四个系统都发它。
            // A birth adds a living being to a location, so the crowd index is stale after this.
            *crowd = None;
            state.society.beings.insert(
                *id,
                Being {
                    id: *id,
                    name: name.clone(),
                    location: *location,
                    hunger: *hunger,
                    energy: *energy,
                    alive: true,
                },
            );
            Ok(())
        }
        Mutation::SetSoilWater { cell, value } => {
            let Some(index) = state.hydro.cell_index(*cell) else {
                return Err(ApplyError::ValueOutOfRange {
                    aggregate: "hydro",
                    id: world_aggregate(),
                    field: "cell",
                    value: i64::from(*cell),
                    min: 0,
                    max: i64::from(state.hydro.cell_count()).saturating_sub(1),
                });
            };
            // 落库走 `Basin::set_soil`：范围校验只写一份，在它自己那里；这里不再抄一遍边界。
            state
                .hydro
                .basin
                .set_soil(index, *value)
                .map_err(|_| ApplyError::ValueOutOfRange {
                    aggregate: "hydro",
                    id: world_aggregate(),
                    field: "soil_water",
                    value: value.get(),
                    min: 0,
                    max: state.hydro.basin.capacity().get(),
                })?;
            Ok(())
        }
        Mutation::SetWaterDay { value } => {
            // 校验已在 plan 阶段逐条做过（块数、非负、闭合），这里只落库。
            state.water = value.clone();
            Ok(())
        }
        Mutation::SetBiomass { species, value } => {
            // The roster proved the species exists; an entry per species was already maintained
            // by whoever created it, and inserting here keeps the ledger's key set equal to the
            // roster's id set.
            state.ecology.biomass.insert(*species, *value);
            Ok(())
        }
        Mutation::SetRegionCapacity { id, food_capacity } => {
            let Some(region) = state.physical.regions.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "region",
                    id: *id,
                });
            };
            region.food_capacity = *food_capacity;
            Ok(())
        }
        Mutation::SetLocationCapacity {
            id,
            food_capacity,
            regen_per_tick,
        } => {
            let Some(location) = state.physical.locations.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "location",
                    id: *id,
                });
            };
            location.food_capacity = *food_capacity;
            location.regen_per_tick = *regen_per_tick;
            // Shrinking a location's capacity must not leave its stock above the ceiling:
            // `SetFoodStock` promises `0..=capacity`, and a violation here would make that
            // promise false for every later tick without any system having written a bad value.
            location.food_stock = location
                .food_stock
                .min(*food_capacity)
                .max(world_domain::Grams::ZERO);
            Ok(())
        }
        Mutation::AddSpecies {
            id,
            name,
            trophic_code,
            biomass,
        } => {
            state.ecology.species.push(crate::state::SpeciesRecord {
                id: *id,
                name: name.clone(),
                trophic_code: *trophic_code,
            });
            state.ecology.species_count = state.ecology.species_count.saturating_add(1);
            state.ecology.biomass.insert(*id, *biomass);
            Ok(())
        }
        Mutation::TakeAnchor {
            being,
            anchor,
            tick,
        } => {
            // Existence and life were proven by `validate`. The map is keyed by tick so the
            // cognition layer finds an anchor for the tick it is deciding with one lookup; the
            // inner vector keeps authoring order, so the first anchor written for a being on a
            // tick is the one that wins (see `crate::state::Narrative::anchors`).
            let _ = being;
            state
                .narrative
                .anchors
                .entry(*tick)
                .or_default()
                .push(*anchor);
            Ok(())
        }
        Mutation::FoundParcel {
            id,
            location,
            kind,
            area_bp,
            holder,
            rent_bp,
        } => {
            state.material.parcels.insert(
                *id,
                crate::material::Parcel {
                    id: *id,
                    location: *location,
                    kind: *kind,
                    area_bp: *area_bp,
                    holder: *holder,
                    rent_bp: *rent_bp,
                    improved_bp: BasisPoints::new(0),
                    arrears_days: 0,
                },
            );
            Ok(())
        }
        Mutation::TransferParcel { id, holder } => {
            let Some(parcel) = state.material.parcels.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "parcel",
                    id: *id,
                });
            };
            parcel.holder = *holder;
            // 换主就是新账：上一任的欠租不跟着地走，否则买地的人替别人还债。
            parcel.arrears_days = 0;
            Ok(())
        }
        Mutation::SetParcelRent { id, rent_bp } => {
            let Some(parcel) = state.material.parcels.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "parcel",
                    id: *id,
                });
            };
            parcel.rent_bp = *rent_bp;
            Ok(())
        }
        Mutation::ImproveParcel { id, improved_bp } => {
            let Some(parcel) = state.material.parcels.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "parcel",
                    id: *id,
                });
            };
            parcel.improved_bp = *improved_bp;
            Ok(())
        }
        Mutation::SetParcelArrears { id, arrears_days } => {
            let Some(parcel) = state.material.parcels.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "parcel",
                    id: *id,
                });
            };
            parcel.arrears_days = *arrears_days;
            Ok(())
        }
        Mutation::FoundStructure {
            id,
            location,
            parcel,
            work,
            owner,
        } => {
            // 动工那一刻建筑的完好度是满的、进度是零：图纸上的房子没有破损，
            // 但也没有一砖一瓦。
            state.material.structures.insert(
                *id,
                crate::material::Structure {
                    id: *id,
                    location: *location,
                    parcel: *parcel,
                    work: *work,
                    owner: *owner,
                    condition_bp: BasisPoints::HUNDRED_PERCENT,
                    progress_bp: BasisPoints::new(0),
                    built_at: None,
                    stores: BTreeMap::new(),
                },
            );
            Ok(())
        }
        Mutation::AdvanceConstruction { id, progress_bp } => {
            let Some(structure) = state.material.structures.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            structure.progress_bp = *progress_bp;
            // 落成那一 tick 只记一次：已经落成的建筑再写满进度不改落成时间，
            // 否则重放同一段 change set 会把落成日期往后推。
            if structure.built_at.is_none()
                && progress_bp.get() >= BasisPoints::HUNDRED_PERCENT.get()
            {
                structure.built_at = Some(state.meta.tick);
            }
            Ok(())
        }
        Mutation::DamageStructure { id, condition_bp } => {
            let Some(structure) = state.material.structures.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            structure.condition_bp = *condition_bp;
            Ok(())
        }
        Mutation::RepairStructure { id, condition_bp } => {
            let Some(structure) = state.material.structures.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            structure.condition_bp = *condition_bp;
            Ok(())
        }
        Mutation::RemoveStructure { id } => {
            state.material.structures.remove(id);
            Ok(())
        }
        Mutation::SetBeingTrade { id, trade } => {
            state.society.roles.entry(*id).or_default().trade = *trade;
            Ok(())
        }
        Mutation::SetBeingWorkplace { id, workplace } => {
            state.society.roles.entry(*id).or_default().workplace = *workplace;
            Ok(())
        }
        Mutation::SetBeingHome { id, home } => {
            state.society.roles.entry(*id).or_default().home = *home;
            Ok(())
        }
        Mutation::SetBeingSkill { id, skill_bp } => {
            state.society.roles.entry(*id).or_default().skill_bp = *skill_bp;
            Ok(())
        }
        Mutation::SetBeingLife {
            id,
            age_days,
            lifespan_days,
        } => {
            state
                .society
                .lives
                .insert(*id, crate::aging::Life::new(*age_days, *lifespan_days));
            Ok(())
        }
        Mutation::FoundField {
            id,
            location,
            parcel,
            crop,
        } => {
            let area_bp = state
                .material
                .parcels
                .get(parcel)
                .map_or(BasisPoints::new(0), |parcel| parcel.area_bp);
            state.material.fields.insert(
                *id,
                crate::material::Field {
                    id: *id,
                    location: *location,
                    parcel: *parcel,
                    crop: *crop,
                    area_bp,
                    growth_bp: BasisPoints::new(0),
                    harvests: 0,
                },
            );
            Ok(())
        }
        Mutation::SetFieldGrowth { id, growth_bp } => {
            let Some(field) = state.material.fields.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "field",
                    id: *id,
                });
            };
            field.growth_bp = *growth_bp;
            Ok(())
        }
        Mutation::FoundHerd {
            id,
            location,
            parcel,
            breed,
            head_count,
        } => {
            state.material.herds.insert(
                *id,
                crate::material::Herd {
                    id: *id,
                    location: *location,
                    parcel: *parcel,
                    breed: *breed,
                    head_count: *head_count,
                    condition_bp: state.rules.herd_start_condition_bp,
                    fed_bp: BasisPoints::new(0),
                    age_ticks: 0,
                },
            );
            Ok(())
        }
        Mutation::SetHerdVitals {
            id,
            head_count,
            condition_bp,
            fed_bp,
            age_ticks,
        } => {
            let Some(herd) = state.material.herds.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "herd",
                    id: *id,
                });
            };
            herd.head_count = *head_count;
            herd.condition_bp = *condition_bp;
            herd.fed_bp = *fed_bp;
            herd.age_ticks = *age_ticks;
            Ok(())
        }
        Mutation::RemoveHerd { id } => {
            if state.material.herds.remove(id).is_none() {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "herd",
                    id: *id,
                });
            }
            Ok(())
        }
        Mutation::FoundDeposit {
            id,
            location,
            parcel,
            good,
            reserve_g,
        } => {
            state.material.deposits.insert(
                *id,
                crate::material::Deposit {
                    id: *id,
                    location: *location,
                    parcel: *parcel,
                    good: crate::state::GoodId::new(*good),
                    reserve_g: Grams::new(*reserve_g),
                    mined_g: Grams::new(0),
                },
            );
            Ok(())
        }
        Mutation::SetDepositMined { id, mined_g } => {
            let Some(deposit) = state.material.deposits.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "deposit",
                    id: *id,
                });
            };
            deposit.mined_g = Grams::new(*mined_g);
            Ok(())
        }
        Mutation::CommissionVehicle {
            id,
            structure,
            location,
            work,
        } => {
            state.material.vehicles.insert(
                *id,
                crate::material::Vehicle {
                    id: *id,
                    structure: *structure,
                    location: *location,
                    work: *work,
                    cargo: BTreeMap::new(),
                    condition_bp: BasisPoints::new(crate::material::VEHICLE_START_CONDITION_BP),
                    // 刚出厂的车上没有行程：它停在造出它的那座作品那儿。
                    in_transit: None,
                },
            );
            Ok(())
        }
        Mutation::SetVehicleCargo {
            id,
            location,
            cargo,
            condition_bp,
        } => {
            let Some(vehicle) = state.material.vehicles.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "vehicle",
                    id: *id,
                });
            };
            vehicle.location = *location;
            vehicle.cargo = cargo.clone();
            vehicle.condition_bp = *condition_bp;
            Ok(())
        }
        Mutation::DepartVehicle {
            id,
            origin,
            destination,
            arrive_tick,
            cargo,
        } => {
            let Some(vehicle) = state.material.vehicles.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "vehicle",
                    id: *id,
                });
            };
            // 位置不动：车还在出发地，只是多了「在路上」这件事。到站那一笔才挪地点。
            vehicle.cargo = cargo.clone();
            vehicle.in_transit = Some(crate::material::Transit {
                origin: *origin,
                destination: *destination,
                arrive_tick: *arrive_tick,
            });
            Ok(())
        }
        Mutation::SetVehicleArrived { id, condition_bp } => {
            let Some(vehicle) = state.material.vehicles.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "vehicle",
                    id: *id,
                });
            };
            // 目的地从行程里取，不从变更里再带一遍：两处各写一个目的地就可能对不上。
            if let Some(transit) = vehicle.in_transit.take() {
                vehicle.location = transit.destination;
            }
            vehicle.condition_bp = *condition_bp;
            Ok(())
        }
        Mutation::SetStructureStores { id, stores } => {
            let Some(structure) = state.material.structures.get_mut(id) else {
                return Err(ApplyError::UnknownEntity {
                    aggregate: "structure",
                    id: *id,
                });
            };
            structure.stores = stores.clone();
            Ok(())
        }
    }
}

/// Runs `write` against the being `id`, or reports it missing.
fn with_being(
    state: &mut WorldState,
    id: EntityId,
    write: impl FnOnce(&mut crate::state::Being),
) -> Result<(), ApplyError> {
    let Some(being) = state.society.beings.get_mut(&id) else {
        return Err(ApplyError::UnknownEntity {
            aggregate: "being",
            id,
        });
    };
    write(being);
    Ok(())
}

/// 要求 `id` 要么是这个状态里的一个人，要么是本次 change set 正在创建的新生儿。
///
/// 后者只在钱包这一处需要（JOB-0111）：孩子出生那一 tick 就要收下长辈给的那一笔，
/// 而校验跑在落库之前。放行的不是任意 id，而是 `being_id_after` 从 0 开始的第 `planned.births`
/// 个——与 `AddBeing` 用的是同一条规则，所以这条放宽并不能让人随便写别人的钱包。
fn require_being_or_planned_birth(
    state: &WorldState,
    id: EntityId,
    planned: &Planned,
) -> Result<(), ApplyError> {
    if state.society.beings.contains_key(&id) {
        return Ok(());
    }
    if (0..planned.births).any(|k| crate::society::being_id_after(state, k) == id) {
        return Ok(());
    }
    Err(ApplyError::UnknownEntity {
        aggregate: "being",
        id,
    })
}

/// Requires that `id` is a being in this state.
fn require_being(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.society.beings.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "being",
            id,
        })
    }
}

/// Requires that `id` is a being in this state **and is still alive**.
///
/// Only the mind writes use this: dying stops a being but never deletes it, so "exists" and
/// "exists and is alive" are different questions and the mind writes ask the stronger one. A
/// corpse has no new goal and forms no new memories; its existing ones stay (see
/// [`crate::cognition::Mind`]).
///
/// The two refusals stay distinct on purpose: [`ApplyError::UnknownEntity`] means there is no
/// such row at all, [`ApplyError::NotAlive`] means the row is there but the being is dead. The
/// map only ever grows (an id is never reissued), so the distinction is observable and worth
/// keeping.
fn require_being_alive(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    match state.society.beings.get(&id) {
        None => Err(ApplyError::UnknownEntity {
            aggregate: "being",
            id,
        }),
        Some(being) if being.alive => Ok(()),
        Some(_) => Err(ApplyError::NotAlive {
            aggregate: "being",
            id,
        }),
    }
}

/// Requires that `id` is a parcel in this state (JOB-0096)。
fn require_parcel(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.material.parcels.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "parcel",
            id,
        })
    }
}

/// 要求 `id` 是这个世界里的一群家畜（JOB-0103）。
fn require_herd(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.material.herds.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "herd",
            id,
        })
    }
}

/// 要求 `id` 是这个世界里的一条矿脉（JOB-0104）。
fn require_deposit(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.material.deposits.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "deposit",
            id,
        })
    }
}

/// 要求 `id` 是这个世界里的一辆载具（JOB-0104）。
fn require_vehicle(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.material.vehicles.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "vehicle",
            id,
        })
    }
}

/// Requires that `id` is a field in this state (JOB-0102).
fn require_field(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.material.fields.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "field",
            id,
        })
    }
}

/// Requires that `id` is a being or a faction.
///
/// 持有权归谁：人（活人，但允许已死者保留名下的地直到被收回）或派系。别的实体种类——
/// 地点、物种、事件——不能当地主，否则「谁在收租」这个问题就没有答案。
fn require_being_or_faction(state: &WorldState, id: EntityId) -> Result<(), ApplyError> {
    if state.society.beings.contains_key(&id) || state.society.factions.contains_key(&id) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "holder",
            id,
        })
    }
}

/// Requires `value` to be inside `0..=10_000` basis points.
fn require_basis_points(
    aggregate: &'static str,
    id: EntityId,
    field: &'static str,
    value: BasisPoints,
) -> Result<(), ApplyError> {
    let value = i64::from(value.get());
    if value < BASIS_POINTS_MIN || value > i64::from(BasisPoints::HUNDRED_PERCENT.get()) {
        return Err(ApplyError::ValueOutOfRange {
            aggregate,
            id,
            field,
            value,
            min: BASIS_POINTS_MIN,
            max: i64::from(BasisPoints::HUNDRED_PERCENT.get()),
        });
    }
    Ok(())
}

/// Requires `value` to be inside `0..=capacity` grams.
fn require_food_stock(id: EntityId, value: Grams, capacity: Grams) -> Result<(), ApplyError> {
    let value = value.get();
    if value < 0 || value > capacity.get() {
        return Err(ApplyError::ValueOutOfRange {
            aggregate: "location",
            id,
            field: "food_stock",
            value,
            min: 0,
            max: capacity.get(),
        });
    }
    Ok(())
}

/// Requires `id` to carry `expected` as its [`world_domain::EntityKind`].
///
/// Ids of the wrong kind are not "unknown entities": the aggregate's namespace is a type, and
/// a faction id issued as a being (or vice versa) is a caller bug that would only surface much
/// later as a membership that never matches. The check is reported as a range violation because
/// [`ApplyError`] has no kind variant and that enum lives outside this crate's writable set.
fn require_entity_kind(
    aggregate: &'static str,
    id: EntityId,
    expected: EntityKind,
    field: &'static str,
) -> Result<(), ApplyError> {
    if id.kind() == expected {
        return Ok(());
    }
    let code = i64::from(id.kind_code());
    let expected = i64::from(expected.code());
    Err(ApplyError::ValueOutOfRange {
        aggregate,
        id,
        field,
        value: code,
        min: expected,
        max: expected,
    })
}

/// Requires a human-readable `name` to be non-empty and at most [`NAME_MAX_BYTES`] long.
fn require_name(
    aggregate: &'static str,
    id: EntityId,
    field: &'static str,
    name: &str,
) -> Result<(), ApplyError> {
    let length = name.len();
    if name.is_empty() || length > NAME_MAX_BYTES {
        return Err(ApplyError::ValueOutOfRange {
            aggregate,
            id,
            field,
            value: i64::try_from(length).unwrap_or(i64::MAX),
            min: 1,
            max: i64::try_from(NAME_MAX_BYTES).unwrap_or(i64::MAX),
        });
    }
    Ok(())
}

/// Requires that `location` exists in `physical.locations`.
///
/// Markets are created on demand when first written, so there is nothing else to check here:
/// a market cannot exist for a location that does not.
fn require_market_location(state: &WorldState, location: EntityId) -> Result<(), ApplyError> {
    if state.physical.locations.contains_key(&location) {
        Ok(())
    } else {
        Err(ApplyError::UnknownEntity {
            aggregate: "location",
            id: location,
        })
    }
}

/// Requires `good` to be a code [`crate::economy`] defines.
fn require_known_good(location: EntityId, good: crate::state::GoodId) -> Result<(), ApplyError> {
    if good.is_known() {
        Ok(())
    } else {
        Err(ApplyError::ValueOutOfRange {
            aggregate: "market",
            id: location,
            field: "good",
            value: i64::from(good.code()),
            min: 0,
            max: i64::from(crate::state::GoodId::COUNT) - 1,
        })
    }
}

/// Requires `value` to be a non-negative number of grams.
fn require_non_negative_grams(
    aggregate: &'static str,
    id: EntityId,
    field: &'static str,
    value: Grams,
) -> Result<(), ApplyError> {
    if value.get() < 0 {
        return Err(ApplyError::ValueOutOfRange {
            aggregate,
            id,
            field,
            value: value.get(),
            min: 0,
            max: i64::MAX,
        });
    }
    Ok(())
}

/// Requires `value` to be a non-negative amount of money.
fn require_non_negative_money(
    aggregate: &'static str,
    id: EntityId,
    field: &'static str,
    value: Money,
) -> Result<(), ApplyError> {
    if value.get() < 0 {
        return Err(ApplyError::ValueOutOfRange {
            aggregate,
            id,
            field,
            value: value.get(),
            min: 0,
            max: i64::MAX,
        });
    }
    Ok(())
}

/// Requires that adding `delta` to the treasury cannot overflow.
///
/// Validation runs before any write, so a change set whose deltas sum out of range is refused
/// whole rather than half-landed: the world either banks all of it or none of it.
fn require_treasury_delta(state: &WorldState, delta: Money) -> Result<(), ApplyError> {
    let treasury = state.polity.treasury;
    if treasury.checked_add(delta).is_some() {
        return Ok(());
    }
    Err(ApplyError::ValueOutOfRange {
        aggregate: "polity",
        id: world_aggregate(),
        field: "treasury",
        value: delta.get(),
        min: i64::MIN.saturating_sub(treasury.get()),
        max: i64::MAX.saturating_sub(treasury.get()),
    })
}

/// Borrows the market of `location`, creating it if this is the first write to it.
fn market_mut(state: &mut WorldState, location: EntityId) -> Result<&mut Market, ApplyError> {
    // 新市场的税率取这一世界的规则（JOB-0114）：内容包换了税率，市场就跟着换。
    let tax_bp = state.rules.default_tax_bp;
    Ok(state
        .economy
        .markets
        .entry(location)
        .or_insert_with(|| Market::with_tax(location, tax_bp)))
}

/// Borrows one good's ledger at `location`, creating the market and the ledger as needed.
fn ledger_mut(
    state: &mut WorldState,
    location: EntityId,
    good: crate::state::GoodId,
) -> Result<&mut crate::state::GoodLedger, ApplyError> {
    let market = market_mut(state, location)?;
    Ok(market.goods.entry(good).or_default())
}
