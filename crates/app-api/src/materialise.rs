//! From a generated [`WorldOutput`] to a live [`WorldState`], and the identity in between.
//!
//! `world-gen` produces a *description* of a world (climate zones, a species roster, a
//! civilisation); `world-sim` simulates a *state*. This module is the bridge, and it lives
//! here — in the composition root the desktop app already depends on — rather than in a
//! developer tool, so that "make me a world from this seed" is a library call: a shell-out
//! to `worldctl` is no longer needed to create a world.
//!
//! The mapping is deliberately boring: every decision below is a pure function of the
//! generated output, so `generate` + `materialise` twice with the same seed produces the same
//! `state_hash`, which is what contract §5.4 rule 2 demands.
//!
//! # The mapping, and why each part of it exists
//!
//! * **world id** — the first 16 bytes of `blake3(postcard(WorldOutput))`. Deriving it from
//!   content (rather than a counter or a random draw) makes the id reproducible from the
//!   seed alone and makes the golden digest and the live world share one root of trust.
//! * **regions** — one per climate zone, in zone order, with the zone's climate code
//!   ([`ClimateKind::ALL`] position, the documented `0..=14` code) and a food capacity derived
//!   from the zone's annual precipitation.
//! * **locations** — [`LOCATIONS_PER_REGION`] per region, each starting with a full food
//!   stock and a small regeneration rate, so the resource system has something to do.
//! * **species** — one [`SpeciesRecord`] per generator-drawn species, so the ecology count and
//!   the record list agree.
//! * **beings** — [`BEINGS_PER_LOCATION`] per location, only when the biosphere has life.
//!   Hunger and energy are staggered so that some beings move and some do not, which is what
//!   makes a `tick` run exercise more than one system.
//!
//! Nothing here reads the clock, the environment or a random source: two runs of the same
//! seed produce byte-identical state.
//!
//! # How failures are reported
//!
//! The ten [`ErrorCode`] variants are a frozen closed set, so the distinctions this module
//! needs ride in `details.reason` instead (the convention [`crate::layer_view`] set). Caller
//! mistakes — an archetype name outside [`Archetype::ALL`], a seed the generator refuses, a
//! generation run that fails — are [`ErrorCode::InvalidArgument`]; failures that mean the
//! *world* could not be encoded or identified are [`ErrorCode::Internal`], because no input
//! a caller can send would avoid them.
//!
//! Every fallible entry point takes the caller's `correlation_id`, which the returned
//! [`ApiError`] carries verbatim. A caller with no request of its own to attribute the call
//! to can pass [`UNBOUND_CORRELATION_ID`].
//!
//! # What this module does not do
//!
//! It does not populate the world with a scenario's beings and it does not build a system
//! registry: those are policies of whoever is about to simulate, not of materialisation. The
//! census tool keeps its own `populate` and `registry_with_layers` for exactly that reason.

use world_content::{ContentOrigin, ContentPack, RulesSection, RulesetTemplate};
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Money, Revision, Tick, WorldId};
use world_gen::layers::climate::{ClimateKind, ClimateZone};
use world_gen::{Archetype, Fixed, WorldGenInput, WorldOutput, WorldRecipe, WorldSeed};
use world_sim::rules::WorldRules;
use world_sim::state::{
    Being, BreedDef, CONTENT_ORIGIN_BUILTIN, CONTENT_ORIGIN_USER, Catalog, CropDef, GoodDef,
    Location, Region, SpeciesRecord, WorkDef, WorldState, default_clock,
};
use world_sim::state::{GoodId, Recipe, RecipeId};

use crate::error::{ApiError, ErrorCode};

/// 世界开局发给每个居民的钱包（JOB-0108）。
///
/// 一公斤谷物基准价 `Money::new(6)`，一人一天吃一到两公斤，所以这笔钱够吃上一年半载；
/// 它的量级只要能撑起「买饭 → 税与工钱 → 再买饭」的循环即可，不影响任何物质读数。
pub const GENESIS_PURSE: i64 = 1_000;

/// Stable `details.reason` for an archetype name outside [`Archetype::ALL`].
pub const REASON_UNKNOWN_ARCHETYPE: &str = "unknown-archetype";

/// Stable `details.reason` for a seed the generator refuses (it accepts `1..`, not `0`).
pub const REASON_UNUSABLE_SEED: &str = "unusable-seed";

/// Stable `details.reason` for a generation run that failed.
pub const REASON_GENERATION_FAILED: &str = "generation-failed";

/// Stable `details.reason` for a generated world that could not be encoded for its digest.
pub const REASON_UNENCODABLE_WORLD: &str = "unencodable-world";

/// Stable `details.reason` for a content pack this build cannot read.
pub const REASON_CONTENT_UNAVAILABLE: &str = "content-unavailable";

/// Stable `details.reason` for a content pack whose hash is not a 32-byte hex string.
pub const REASON_CONTENT_HASH_MALFORMED: &str = "content-hash-malformed";

/// Stable `details.reason` for an entity id that could not be minted.
pub const REASON_ENTITY_ID_EXHAUSTED: &str = "entity-id-exhausted";

/// Stable `details.reason` for a ruleset id the content pack does not define（JOB-0121）.
pub const REASON_UNKNOWN_RULESET: &str = "unknown-ruleset";

/// The `correlation_id` used when the caller has no request to attribute the call to.
pub const UNBOUND_CORRELATION_ID: &str = "materialise";

/// Locations created per climate zone. Two gives the movement system a choice to make.
pub const LOCATIONS_PER_REGION: usize = 2;

/// Beings created per location. Two is enough for the contact system to have pairs.
pub const BEINGS_PER_LOCATION: usize = 2;

/// Every archetype name the generator accepts, comma separated (for diagnostics).
#[must_use]
pub fn legal_archetypes() -> String {
    Archetype::ALL
        .iter()
        .map(|archetype| archetype.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Resolves an archetype name against [`Archetype::ALL`].
///
/// The match is exact, not case-folded: the name is a wire value a caller sends, and accepting
/// `HighFantasy` here would put a second spelling of it in the vocabulary.
///
/// # Errors
///
/// [`ErrorCode::InvalidArgument`] with [`REASON_UNKNOWN_ARCHETYPE`], naming the legal set. The
/// generator's own serde representation is not used here on purpose: an unknown name must
/// produce a diagnostic that *lists the alternatives*, which a deserialiser error cannot do.
pub fn parse_archetype(name: &str, correlation_id: &str) -> Result<Archetype, ApiError> {
    match Archetype::ALL
        .iter()
        .find(|archetype| archetype.as_str() == name)
    {
        Some(archetype) => Ok(*archetype),
        None => Err(reason_error(
            ErrorCode::InvalidArgument,
            REASON_UNKNOWN_ARCHETYPE,
            format!(
                "unknown archetype {name:?}; legal archetypes: {}",
                legal_archetypes()
            ),
            correlation_id,
        )),
    }
}

/// A generated world plus its content digest and derived identity.
#[derive(Debug, Clone)]
pub struct GeneratedWorld {
    /// The frozen generator output.
    pub output: WorldOutput,
    /// `blake3(postcard(WorldOutput))` — the value the golden file pins.
    pub digest: [u8; 32],
    /// The world id derived from the digest.
    pub world_id: WorldId,
}

/// `blake3(postcard(output))` — the golden cross-check value, as raw bytes.
///
/// # Errors
///
/// [`ErrorCode::Internal`] with [`REASON_UNENCODABLE_WORLD`] if the output cannot be encoded (a
/// broken `serde` implementation, not a caller mistake).
pub fn output_digest(output: &WorldOutput, correlation_id: &str) -> Result<[u8; 32], ApiError> {
    let bytes = world_store::Codec::Postcard
        .serialize(output)
        .map_err(|error| {
            reason_error(
                ErrorCode::Internal,
                REASON_UNENCODABLE_WORLD,
                format!("could not encode the generated world: {error}"),
                correlation_id,
            )
        })?;
    Ok(*blake3::hash(&bytes).as_bytes())
}

/// Generates a world for `archetype`/`seed`, optionally overriding the world name.
///
/// The result is a *description*: pass it to [`materialise`] for a [`WorldState`].
///
/// # Errors
///
/// [`ErrorCode::InvalidArgument`] with [`REASON_UNUSABLE_SEED`] for a seed the generator
/// rejects (`0`), with [`REASON_GENERATION_FAILED`] for any generation failure, or with
/// [`REASON_UNENCODABLE_WORLD`]'s internal sibling if the output cannot be digested. All of
/// those are the caller's input, not internal breakage.
pub fn generate(
    archetype: Archetype,
    seed: u64,
    name: Option<&str>,
    correlation_id: &str,
) -> Result<GeneratedWorld, ApiError> {
    // The embedded pack is the built-in content; a build that cannot read it is broken, so
    // this is an internal error rather than a caller mistake.
    let pack = ContentPack::embedded().map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_UNAVAILABLE,
            format!("the embedded content pack cannot be read: {error}"),
            correlation_id,
        )
    })?;
    generate_with_pack(archetype, seed, name, pack, correlation_id)
}

/// Generates a world against an explicit content pack (JOB-0095).
///
/// # Errors
///
/// The same set as [`generate`].
pub fn generate_with_pack(
    archetype: Archetype,
    seed: u64,
    name: Option<&str>,
    pack: &ContentPack,
    correlation_id: &str,
) -> Result<GeneratedWorld, ApiError> {
    // The message keeps the `--seed` spelling the developer CLI prints, because the seed's
    // contract ("a one-based handle, not a random draw") is the same one either way and the
    // CLI's diagnostic is part of the behaviour this module inherited.
    let seed = WorldSeed::new(seed).map_err(|error| {
        reason_error(
            ErrorCode::InvalidArgument,
            REASON_UNUSABLE_SEED,
            format!("--seed {seed} is not usable: {error}"),
            correlation_id,
        )
    })?;
    let mut recipe = WorldRecipe::new(seed);
    recipe.archetype = archetype;
    if let Some(name) = name {
        recipe.name = Some(name.to_owned());
    }

    let output = world_gen::pipeline::generate_with_pack(&WorldGenInput::new(recipe), pack)
        .map_err(|error| {
            reason_error(
                ErrorCode::InvalidArgument,
                REASON_GENERATION_FAILED,
                format!("world generation failed: {error}"),
                correlation_id,
            )
        })?;
    let digest = output_digest(&output, correlation_id)?;
    let mut id_bytes = [0u8; 16];
    id_bytes.copy_from_slice(&digest[..16]);
    let world_id = WorldId::from_bytes(id_bytes);
    Ok(GeneratedWorld {
        output,
        digest,
        world_id,
    })
}

/// Builds the initial [`WorldState`] for a generated world.
///
/// # Errors
///
/// [`ErrorCode::Internal`] with [`REASON_ENTITY_ID_EXHAUSTED`] if an entity id cannot be
/// minted, which would mean the generated world has more than `ENTITY_ID_MAX_COUNTER` zones —
/// impossible in practice, and reported rather than panicked on.
pub fn materialise(
    generated: &GeneratedWorld,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    let pack = ContentPack::embedded().map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_UNAVAILABLE,
            format!("the embedded content pack cannot be read: {error}"),
            correlation_id,
        )
    })?;
    materialise_with_pack(generated, pack, correlation_id)
}

/// Builds the initial state against an explicit content pack (JOB-0095).
///
/// The pack is frozen into `state.material.catalog` and stamped into
/// `state.meta.content_hash`, so the world carries the definitions it was born with.
///
/// # Errors
///
/// The same set as [`materialise`].
pub fn materialise_with_pack(
    generated: &GeneratedWorld,
    pack: &ContentPack,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    materialise_with_pack_and_ruleset(generated, pack, None, correlation_id)
}

/// Builds the initial state against a pack and, optionally, one of its named rulesets
/// (JOB-0121).
///
/// `ruleset` names a preset in the pack's `templates/rulesets.json`; `None` means "whatever the
/// pack's own `rules` section says", which is what [`materialise_with_pack`] does. A preset is
/// layered *on top of* the pack's `rules` section rather than replacing it, so choosing
/// `standard` (an empty section in the built-in pack) produces the very same world as choosing
/// nothing, and a user pack that wrote its own `rules` keeps them under every preset.
///
/// # Errors
///
/// [`ErrorCode::InvalidArgument`] with [`REASON_UNKNOWN_RULESET`] if the pack has no such
/// preset, plus the same set as [`materialise`].
pub fn materialise_with_pack_and_ruleset(
    generated: &GeneratedWorld,
    pack: &ContentPack,
    ruleset: Option<&str>,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    // 用户点了某套预设而包里没有：报错，不悄悄退回默认——否则他以为自己在玩「严酷」。
    let preset = match ruleset {
        Some(id) => Some(known_ruleset(pack, id, correlation_id)?),
        None => None,
    };
    let output = &generated.output;
    let mut state = WorldState::default();

    state.meta.world_id = generated.world_id;
    state.meta.world_seed = output.seed.get();
    state.meta.name = output.name.clone();
    state.meta.tick = Tick::ZERO;
    state.meta.revision = Revision::ZERO;
    state.meta.generator_version = output.generator_version;
    state.meta.dataset_version = output.dataset_version;
    state.meta.clock = default_clock();
    state.meta.content_hash = content_hash_bytes(pack, correlation_id)?;
    state.meta.content_origin = if pack.content_origin() == ContentOrigin::User {
        CONTENT_ORIGIN_USER
    } else {
        CONTENT_ORIGIN_BUILTIN
    };
    // R5a：参数包第五项——这个世界用的是哪一套水文校准数据。它是编译期常数的摘要，
    // 不随内容包变，所以这里不是「从包里读」而是「把当前构建的那一套记下来」：
    // 换个构建（改了任一校准常数或它的出处）摘要就不同，旧世界随后在 `explain` 里被拒绝，
    // 而不是拿新常数解释旧世界（docs/14:237）。
    state.meta.calibration_digest = world_sim::state::calibration_digest();
    state.material.catalog = catalog_from_pack(pack, correlation_id)?;
    state.economy.recipes = recipes_from_pack(pack, correlation_id)?;
    // 规则三层叠加（JOB-0121）：默认值 → 内容包的 `rules` 段 → 选中预设的 `rules` 段。包没写
    // 的那几项落到 `WorldRules::default()`，而默认值逐位等于改前的那些常量，所以旧内容包、
    // 没选预设时生成的世界与改前一致。
    let mut sections: Vec<&RulesSection> = vec![&pack.material_rules().rules];
    if let Some(preset) = preset {
        sections.push(&preset.rules);
    }
    state.rules = world_rules_from_sections(&sections);
    // 记住用的是哪套预设：存编号而不是规则，以后预设文件改了，旧世界仍说得清自己是按哪一套
    // 造出来的。None 表示没选，也就是「按内容包的 rules 段或默认值」。
    state.world_ruleset = preset.map(|preset| preset.id.clone());
    // 让 `ticks_per_day` 真正生效：时钟的日长就是这条规则。两者以前是两个各自为政的常量
    // （`DEFAULT_DAY_LENGTH_TICKS` 与 `ticks_per_day`），现在只有一个来源，系统读时钟时看到的
    // 就是内容包说的那一天。默认包给的是 24，与 `default_clock()` 相同，因此旧包读数不变。
    state.meta.clock.day_length_ticks = state.rules.ticks_per_day.max(1);
    state.meta.clock.days_per_year = u16::try_from(state.rules.days_per_year).unwrap_or(u16::MAX);

    state.physical.primary_planet = Some(entity(EntityKind::Planet, 1, correlation_id)?);

    let mut region_counter: u128 = 0;
    let mut location_counter: u128 = 0;
    for zone in &output.climate.zones {
        region_counter += 1;
        let region_id = entity(EntityKind::Region, region_counter, correlation_id)?;
        let capacity = food_capacity_of(zone);
        state.physical.regions.insert(
            region_id,
            Region {
                id: region_id,
                name: format!("{} {}", zone.kind.as_str(), region_counter),
                climate_code: climate_code_of(zone.kind),
                food_capacity: Grams::new(capacity),
                x: zone.x,
                y: zone.y,
            },
        );

        let per_location = capacity / i64::try_from(LOCATIONS_PER_REGION).unwrap_or(1);
        for slot in 1..=LOCATIONS_PER_REGION {
            location_counter += 1;
            let location_id = entity(EntityKind::Location, location_counter, correlation_id)?;
            let capacity = Grams::new(per_location.max(1));
            state.physical.locations.insert(
                location_id,
                Location {
                    id: location_id,
                    region: region_id,
                    name: format!("{} site {slot}", zone.kind.as_str()),
                    food_stock: capacity,
                    food_capacity: capacity,
                    regen_per_tick: Grams::new((per_location / 100).max(1)),
                },
            );
        }
    }

    state.ecology.species_count = output.biosphere.species_count;
    let mut species_counter: u128 = 0;
    for zone in &output.biosphere.zones {
        for (position, template) in zone.species.iter().enumerate() {
            species_counter += 1;
            let id = entity(EntityKind::CreatureSpecies, species_counter, correlation_id)?;
            state.ecology.species.push(SpeciesRecord {
                id,
                name: template.clone(),
                // 营养级由生成器带出来：模板在食物网里的位置本来就是生成规则的一部分，
                // 只是以前没被抄到世界状态里（JOB-0080）。两个向量由同一个 `chosen` 列表
                // 生成，索引一定对得上；取不到时退回 0 并保持「未知」而不是假装已知。
                trophic_code: zone
                    .roles
                    .get(position)
                    .copied()
                    .map_or(0, world_gen::layers::biosphere::trophic_level),
            });
            state.ecology.biomass.insert(id, Grams::new(500));
        }
    }

    if output.biosphere.has_life() {
        let species_name = output.biosphere.first_sapient().map_or_else(
            || "dweller".to_owned(),
            |sapient| sapient.common_name.clone(),
        );
        let locations: Vec<EntityId> = state.physical.locations.keys().copied().collect();
        let mut being_counter: u128 = 0;
        for location in locations {
            for slot in 0..BEINGS_PER_LOCATION {
                being_counter += 1;
                let id = entity(EntityKind::Being, being_counter, correlation_id)?;
                // Staggered so that the first slot starts hungry enough to travel and the
                // second does not; both start with enough energy for a short run.
                let hunger = 400 + i32::try_from(slot).unwrap_or(0) * 1_900;
                let energy = 6_000 + i32::try_from(being_counter % 4).unwrap_or(0) * 500;
                state.society.beings.insert(
                    id,
                    Being {
                        id,
                        name: format!("{species_name} {being_counter}"),
                        location,
                        hunger: BasisPoints::new(hunger),
                        energy: BasisPoints::new(energy),
                        alive: true,
                    },
                );
                // 开局钱包（JOB-0108）：这是全世界唯一的造币点。此后每一文钱都在居民、
                // 商队与国库之间转手，一分也不会凭空长出来，所以 `money` 门禁可以要求
                // 「总数守恒」。不发这笔钱，居民就买不起饭、国库收不到税、谁也拿不到
                // 工钱——钱这一层在真实世界里是空转的。
                state.economy.purses.insert(id, Money::new(GENESIS_PURSE));
            }
        }
    }

    Ok(state)
}

/// 按顺序把若干 `rules` 段叠到默认世界规则上（JOB-0121）。
///
/// 后一层只覆盖自己写了的字段，所以「内容包 + 预设」两层都生效；空段等于没写。这份顺序也
/// 就是 `standard`（内置包里是空段）与「不选预设」逐位相同的原因。
fn world_rules_from_sections(sections: &[&RulesSection]) -> WorldRules {
    let mut rules = WorldRules::default();
    for section in sections {
        apply_rules_section(&mut rules, section);
    }
    rules
}

/// 把一层 `rules` 段里写了的字段覆盖到 `rules` 上（JOB-0114 起，JOB-0121 拆出来复用）。
///
/// 这里只做搬运，不做合理性判断：拒绝明显错误（`ticks_per_day = 0`、份额超过 10000）
/// 是内容层校验的事，包能走到这里就说明已经通过 `crates/world-content` 的校验。
fn apply_rules_section(rules: &mut WorldRules, section: &RulesSection) {
    if let Some(value) = section.ticks_per_day {
        rules.ticks_per_day = value;
    }
    if let Some(value) = section.hunger_per_tick_bp {
        rules.hunger_per_tick_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.eat_threshold_bp {
        rules.eat_threshold_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.satiation_bp {
        rules.satiation_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.max_eat_grams {
        rules.max_eat_grams = Grams::new(value);
    }
    if let Some(value) = section.forage_hunger_bp {
        rules.forage_hunger_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.move_hunger_bp {
        rules.move_hunger_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.default_tax_bp {
        rules.default_tax_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.days_per_year {
        rules.days_per_year = value;
    }
    if let Some(value) = section.countryside_parcel_bp {
        rules.countryside_parcel_bp = value;
    }
    if let Some(value) = section.extraction_max_workers {
        rules.extraction_max_workers = value;
    }
    if let Some(value) = section.desert_rain_bp {
        rules.desert_rain_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.repair_threshold_bp {
        rules.repair_threshold_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.repair_share_bp {
        rules.repair_share_bp = BasisPoints::new(value);
    }

    if let Some(value) = section.breeding_residents {
        rules.breeding_residents = value;
    }
    if let Some(value) = section.fertile_from_years {
        rules.fertile_from_years = value;
    }
    if let Some(value) = section.fertile_to_years {
        rules.fertile_to_years = value;
    }
    if let Some(value) = section.wage_base_weight {
        rules.wage_base_weight = value;
    }
    if let Some(value) = section.skill_gain_per_day_bp {
        rules.skill_gain_per_day_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.trade_loss_per_hop_bp {
        rules.trade_loss_per_hop_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.trade_levy_per_hop_bp {
        rules.trade_levy_per_hop_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.trade_max_extra_hops {
        rules.trade_max_extra_hops = value;
    }
    if let Some(value) = section.migration_pressure_bp {
        rules.migration_pressure_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.migration_min_gain {
        rules.migration_min_gain = value;
    }
    if let Some(value) = section.migration_return_cooldown_days {
        rules.migration_return_cooldown_days = value;
    }
    if let Some(value) = section.migration_min_beings {
        rules.migration_min_beings = value;
    }
    if let Some(value) = section.migration_max_beings {
        rules.migration_max_beings = value;
    }
    if let Some(value) = section.corruption_probability_bp {
        rules.corruption_probability_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.corruption_caught_bp {
        rules.corruption_caught_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.corruption_min_amount {
        rules.corruption_min_amount = value;
    }
    if let Some(value) = section.corruption_max_amount {
        rules.corruption_max_amount = value;
    }
    if let Some(value) = section.max_corruption_per_tick {
        rules.max_corruption_per_tick = value;
    }
    if let Some(value) = section.relief_hunger_bp {
        rules.relief_hunger_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.relief_budget_bp {
        rules.relief_budget_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.relief_purse_floor {
        rules.relief_purse_floor = value;
    }
    if let Some(value) = section.relief_grant {
        rules.relief_grant = value;
    }
    if let Some(value) = section.herd_capacity_divisor {
        rules.herd_capacity_divisor = value;
    }
    if let Some(value) = section.herd_start_head {
        rules.herd_start_head = value;
    }
    if let Some(value) = section.herd_found_feed_grams {
        rules.herd_found_feed_grams = value;
    }
    if let Some(value) = section.herd_start_condition_bp {
        rules.herd_start_condition_bp = BasisPoints::new(value);
    }

    // 职业权重与名额逐项覆盖：内容包只调磨坊工的名额，就不必重抄另外四门手艺。
    if let Some(occupation) = &section.occupation {
        let mut table = rules.occupation;
        if let Some(value) = occupation.farmer_base {
            table.farmer_base = value;
        }
        if let Some(value) = occupation.herder_base {
            table.herder_base = value;
        }
        if let Some(value) = occupation.forester_base {
            table.forester_base = value;
        }
        if let Some(value) = occupation.miner_base {
            table.miner_base = value;
        }
        if let Some(value) = occupation.builder_base {
            table.builder_base = value;
        }
        let hands = [
            (occupation.miller.as_ref(), &mut table.miller),
            (occupation.baker.as_ref(), &mut table.baker),
            (occupation.weaver.as_ref(), &mut table.weaver),
            (occupation.smith.as_ref(), &mut table.smith),
            (occupation.carpenter.as_ref(), &mut table.carpenter),
        ];
        for (source, target) in hands {
            if let Some(source) = source {
                if let Some(value) = source.lot_grams {
                    target.lot_grams = value;
                }
                if let Some(value) = source.most {
                    target.most = value;
                }
            }
        }
        rules.occupation = table;
    }

    // 产量表按货种逐项覆盖：内容包只想减产石头，就不必重抄另外五种。
    if let Some(yields) = &section.extraction_daily_yield {
        let mut table = rules.extraction_daily_yield;
        if let Some(value) = yields.timber {
            table.timber = value;
        }
        if let Some(value) = yields.stone {
            table.stone = value;
        }
        if let Some(value) = yields.ore {
            table.ore = value;
        }
        if let Some(value) = yields.clay {
            table.clay = value;
        }
        if let Some(value) = yields.thatch {
            table.thatch = value;
        }
        if let Some(value) = yields.fish {
            table.fish = value;
        }
        rules.extraction_daily_yield = table;
    }
}

/// 按编号在包里找一套预设，找不到就带着可用编号列表报错（JOB-0121）。
///
/// 报错而不是退回默认：调用方点名要「严酷」，给他一套默认规则等于撒谎。
fn known_ruleset<'a>(
    pack: &'a ContentPack,
    id: &str,
    correlation_id: &str,
) -> Result<&'a RulesetTemplate, ApiError> {
    if let Some(preset) = pack.ruleset(id) {
        return Ok(preset);
    }
    let available = pack
        .rulesets()
        .iter()
        .map(|preset| preset.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let available = if available.is_empty() {
        "this content pack ships no named rulesets".to_owned()
    } else {
        format!("available rulesets: {available}")
    };
    Err(reason_error(
        ErrorCode::InvalidArgument,
        REASON_UNKNOWN_RULESET,
        format!("the content pack has no ruleset {id:?}; {available}"),
        correlation_id,
    ))
}

/// Compiles the pack's goods table into the catalogue this world will carry.
///
/// The price band is derived here for the same reason it is derived in the built-in table:
/// a pack names a base price and a target stock, and `min = base / 2`, `max = base * 10`
/// keep the band from drifting away from it. Computed in `i64` with saturation so a pack
/// cannot make the band wrap.
fn catalog_from_pack(pack: &ContentPack, correlation_id: &str) -> Result<Catalog, ApiError> {
    let mut goods = Vec::with_capacity(pack.goods().len());
    for template in pack.goods() {
        let id = GoodId::new(template.id);
        if !id.is_known() {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "the pack names good id {}, outside the known range",
                    template.id
                ),
                correlation_id,
            ));
        }
        let base = template.base;
        if base <= 0 {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "good {} ({}) has a non-positive base price",
                    template.id, template.code
                ),
                correlation_id,
            ));
        }
        goods.push(GoodDef {
            id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            category: template.category.clone(),
            base: Money::new(base),
            min: Money::new(base / 2),
            max: Money::new(base.saturating_mul(10)),
            target_stock: Grams::new(template.target_stock),
            nutrition_bp: BasisPoints::new(template.nutrition_bp),
            perish_ticks: template.perish_ticks,
            mass_kg_per_unit: template.mass_kg_per_unit,
        });
    }
    goods.sort_by_key(|def| def.id);
    let mut works = Vec::with_capacity(pack.works().len());
    for template in pack.works() {
        let mut materials = Vec::with_capacity(template.materials.len());
        for amount in &template.materials {
            let good = GoodId::new(amount.good);
            if !good.is_known() {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "work {} ({}) is built from unknown good {}",
                        template.id, template.code, amount.good
                    ),
                    correlation_id,
                ));
            }
            materials.push((good, Grams::new(amount.grams)));
        }
        works.push(WorkDef {
            id: template.id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            kind: template.kind.clone(),
            labour: template.labour,
            build_ticks: template.build_ticks,
            capacity: template.capacity,
            materials,
        });
    }
    works.sort_by_key(|def| def.id);
    // 作物：内容包写的是气候名字（`"steppe"`），世界状态里存的是 `Region::climate_code`
    // 那个下标，所以在这里把名字翻成号。名字找不到就是内容包的错，拒绝整包而不是猜测。
    let mut crops = Vec::with_capacity(pack.crops().len());
    for template in pack.crops() {
        let mut climates = Vec::with_capacity(template.climate_tags.len());
        for tag in &template.climate_tags {
            let Some(index) = pack
                .biosphere_rules()
                .climate_codes
                .iter()
                .position(|code| code.as_str() == tag)
            else {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "crop {} ({}) names unknown climate {tag:?}",
                        template.id, template.code
                    ),
                    correlation_id,
                ));
            };
            climates.push(u8::try_from(index).unwrap_or(u8::MAX));
        }
        let harvest = GoodId::new(template.harvest.good);
        if !harvest.is_known() {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "crop {} ({}) harvests unknown good {}",
                    template.id, template.code, template.harvest.good
                ),
                correlation_id,
            ));
        }
        let mut seed = Vec::with_capacity(template.seed.len());
        for amount in &template.seed {
            let good = GoodId::new(amount.good);
            if !good.is_known() {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "crop {} ({}) is sown with unknown good {}",
                        template.id, template.code, amount.good
                    ),
                    correlation_id,
                ));
            }
            seed.push((good, Grams::new(amount.grams)));
        }
        crops.push(CropDef {
            id: template.id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            climates,
            grow_ticks: template.grow_ticks,
            harvest,
            harvest_grams: Grams::new(template.harvest.grams),
            seed,
            water_bp: template.water_bp,
        });
    }
    crops.sort_by_key(|def| def.id);
    // 品种：与作物同理，内容包里的货号要逐个查一遍，查不到就整包拒绝而不是猜一个货。
    // species 这一层不用：品种来自某一种野生动物这件事，只影响内容包的内洽性，仿真不看。
    let mut breeds = Vec::with_capacity(pack.breeds().len());
    for template in pack.breeds() {
        let convert = |label: &str, amounts: &[world_content::GoodAmount]| {
            let mut out = Vec::with_capacity(amounts.len());
            for amount in amounts {
                let good = GoodId::new(amount.good);
                if !good.is_known() {
                    return Err(reason_error(
                        ErrorCode::Internal,
                        REASON_CONTENT_UNAVAILABLE,
                        format!(
                            "breed {} ({}) {label} unknown good {}",
                            template.id, template.code, amount.good
                        ),
                        correlation_id,
                    ));
                }
                out.push((good, Grams::new(amount.grams)));
            }
            Ok(out)
        };
        let feed = convert("feeds on", &template.feed)?;
        let yields = convert("yields", &template.yields)?;
        let daily_yields = convert("yields daily", &template.daily_yields)?;
        breeds.push(BreedDef {
            id: template.id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            feed,
            yields,
            daily_yields,
            mature_ticks: template.mature_ticks,
            lifespan_ticks: template.lifespan_ticks,
            offspring_bp: template.offspring_bp,
        });
    }
    breeds.sort_by_key(|def| def.id);
    Ok(Catalog {
        goods,
        works,
        crops,
        breeds,
    })
}

/// Compiles the pack's recipes into the state's recipe table.
///
/// `Recipe` is what `production_system` already reads, so a user pack that changes a recipe
/// takes effect without any system knowing content came from somewhere else.
fn recipes_from_pack(pack: &ContentPack, correlation_id: &str) -> Result<Vec<Recipe>, ApiError> {
    let mut recipes = Vec::with_capacity(pack.recipes().len());
    for template in pack.recipes() {
        let id = RecipeId::new(template.id);
        let output_good = GoodId::new(template.output.good);
        if !output_good.is_known() {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "recipe {} outputs unknown good {}",
                    template.id, template.output.good
                ),
                correlation_id,
            ));
        }
        let mut inputs = Vec::with_capacity(template.inputs.len());
        for input in &template.inputs {
            let good = GoodId::new(input.good);
            if !good.is_known() {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "recipe {} consumes unknown good {}",
                        template.id, input.good
                    ),
                    correlation_id,
                ));
            }
            inputs.push((good, Grams::new(input.grams)));
        }
        recipes.push(Recipe {
            id,
            inputs,
            output: (output_good, Grams::new(template.output.grams)),
            labour: template.labour,
            per_ticks: template.per_ticks,
        });
    }
    recipes.sort_by_key(|recipe| recipe.id);
    Ok(recipes)
}

/// The pack's `content_hash` as the 32 bytes the state stores.
fn content_hash_bytes(pack: &ContentPack, correlation_id: &str) -> Result<[u8; 32], ApiError> {
    let hex = pack.content_hash();
    if hex.len() != 64 {
        return Err(reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_HASH_MALFORMED,
            format!("content hash {hex:?} is not 32 bytes of hex"),
            correlation_id,
        ));
    }
    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        let pair = hex.get(index * 2..index * 2 + 2).unwrap_or("00");
        *byte = u8::from_str_radix(pair, 16).map_err(|error| {
            reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_HASH_MALFORMED,
                format!("content hash {hex:?} is not hexadecimal: {error}"),
                correlation_id,
            )
        })?;
    }
    Ok(out)
}

/// Formats a digest as lowercase hex (the golden file's form).
///
/// The encoder is [`crate::export`]'s, so a digest and a snapshot's `payload_hash` cannot
/// disagree about how a 32-byte identity is spelled.
#[must_use]
pub fn digest_hex(digest: &[u8; 32]) -> String {
    crate::export::hash::to_hex(digest)
}

/// The climate code of a zone: its position in [`ClimateKind::ALL`], which
/// `world_sim::state` documents as the on-state code (`0..=CLIMATE_CODE_MAX`).
fn climate_code_of(kind: ClimateKind) -> u8 {
    ClimateKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .and_then(|position| u8::try_from(position).ok())
        .unwrap_or(0)
}

/// 一个地点的食物容量，单位是**公斤**（R9 按 1:1 地球尺度重算）。
///
/// # 推导
///
/// ```text
/// 一个地点 = 10 km² ÷ 14 地点 = 71.43 ha          （1 area_bp = 71.43 m²，10,000 bp）
/// 耕地占比 = 25%                                   → 17.86 ha
/// 水分利用效率 WUE = 7.5 kg 谷物 / ha / mm          （雨养谷物的常用量级：1 mm 水 ≈ 7.5 kg/ha）
/// 年产量 = 17.86 ha × 降水(mm) × 7.5 kg/ha/mm
/// 日产量 = 年产量 ÷ 365
/// food_capacity = 2 × 日产量                       （两天的存量，见下）
/// ```
///
/// 即 `food_capacity = 降水(mm) × 734 / 1000`。800 mm 的温带地点得 587 公斤；
/// 这个地点一年产 17.86 × 800 × 7.5 ≈ 107 吨谷物，够 293 人吃一年（每人每日 1 公斤）。
///
/// # 为什么是「两天的存量」而不是「一年的产量」
///
/// ``world_sim::systems::agriculture_system` 每 12 tick（半个模拟日）产出
/// `food_capacity / 4` × 气候 × 季节 × 生态，也就是一天 `food_capacity / 2`。要让这个产量
/// 等于上面的日产量，容量就必须是**两天**的产量。容量被当作存量来用：
/// `population_system` 拿 `food_capacity / GRAIN_CAPACITY_PER_RESIDENT` 当常住人口上限，
/// 拿一年的产量去除会把它放大 180 倍。
///
/// # 等级
///
/// 空间尺度（71.43 ha/地点）、耕地占比 25%、WUE 7.5 kg/ha/mm 都是**量级参照（设计默认）**：
/// 前者是本仓自己的 1:1 设定，后两者是农业水文的常识区间，不是任何一块具体流域的实测。
/// 降水本身来自 `world-gen` 的 L2 气候层，是这个世界的一手事实。
///
/// 旧值 `200 + mm`（钳到 200..2_600）是**模型自洽值**：它没有面积、没有单产，只是「让容量
/// 恒为正」的占位。R9 之前的地点容量与它自己的耕地面积、降水单产都没有关系。
fn food_capacity_of(zone: &ClimateZone) -> i64 {
    // 1,000 分之 734：71.43 ha × 25% × 7.5 kg/ha/mm × 2 ÷ 365 天，约到千分位。
    whole(zone.avg_precipitation_mm).clamp(0, 2_400) * 734 / 1_000
}

/// The whole-number part of a Q20 [`Fixed`], truncated toward zero.
///
/// The scale comes from [`Fixed::ONE`] rather than a literal `1 << 20` so this module does not
/// duplicate the fixed-point contract it cannot depend on (`world-math` is not a dependency of
/// this crate).
fn whole(fixed: Fixed) -> i64 {
    fixed.raw() / Fixed::ONE.raw()
}

/// Mints a deterministic entity id, reporting overflow instead of panicking.
fn entity(kind: EntityKind, counter: u128, correlation_id: &str) -> Result<EntityId, ApiError> {
    EntityId::from_parts(kind, counter).map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_ENTITY_ID_EXHAUSTED,
            format!("could not mint a {kind:?} id for counter {counter}: {error}"),
            correlation_id,
        )
    })
}

/// One error shape for every failure this module reports: `code` + `details.reason` + the
/// message the caller sees.
fn reason_error(code: ErrorCode, reason: &str, message: String, correlation_id: &str) -> ApiError {
    ApiError::new(code, message, correlation_id)
        .with_details(serde_json::json!({ "reason": reason }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `worldctl new --seed 1 --archetype realistic_earth` state hash, recorded from the
    /// CLI before the bridge moved here, re-recorded for JOB-0064 from the same command
    /// (`.tmp/target-main/release/worldctl.exe new --world-dir <dir> --seed 1 --archetype
    /// realistic_earth`, generator version 2), and re-recorded once more for JOB-0073. It is the
    /// witness that this module still materialises the same world: every region, location,
    /// species and being, in the same slots, the same grid point on every region, and now the
    /// narrative archive's two new fields.
    ///
    /// JOB-0073 moved this hash without moving the world: `Narrative` gained
    /// `archived_through`/`archive_digest` (OPEN-25), and `state_hash` is `blake3` over the
    /// postcard encoding of the whole `WorldState`, so any new field moves it by construction —
    /// exactly why JOB-0064 re-recorded this constant for its two coordinate fields. Both new
    /// fields are at their empty value here (watermark `EventSequence::FIRST`, digest all zeros),
    /// which is what a freshly materialised world must carry.
    ///
    /// JOB-0080 moved it again, and this time the world really did change: `SpeciesRecord` used to
    /// carry `trophic_code: 0` for every species because the materialisation bridge dropped the
    /// biosphere's trophic roles. Re-recorded through the same entry the doc names (`worldctl new
    /// --seed 1 --archetype realistic_earth`, no `--name`): the world's name is part of
    /// `WorldState`, so a run that names the world records a different hash — that is how the
    /// first attempt at this constant was caught.
    ///
    /// JOB-0087 moved it a third time and this time the world did **not** change: every
    /// `EventEnvelope` gained `place`, and `state_hash` hashes the postcard layout of the whole
    /// `WorldState` — `Narrative.events` sits inside it, so one more field per event moves the
    /// digest even though the same facts happen at the same ticks. The place values are facts the
    /// old world could not state (it did not record them at all); nothing that used to be true
    /// stopped being true. Re-recorded through the same entry the doc names (`worldctl new --seed 1
    /// --archetype realistic_earth`, no `--name`).
    /// 类地世界 seed 1 的物化状态哈希。
    ///
    /// 这个数会随**世界里装了什么**而变，不只是随桥接代码而变：JOB-0094 把配方表从 1 条
    /// 扩到 9 条、把商品目录从 2 种扩到 26 种，Economy 的默认值因此不同，哈希随之改变；
    /// JOB-0098 又把目录扩到 28 种（黏土、秆草）并给每种货加了质量量纲；JOB-0099 把
    /// 食物从「按克计价」改成「按公斤计价」，食物基准价整体下调。
    /// JOB-0101 给 Society 加了年龄表（`lives`），`SchemaVersion` 13 → 14：同样是类地世界 seed 1，
    /// 物化出来的字节多了一个空表与一个新的版本号，哈希因此再换一次。表在物化时是空的——年龄
    /// 由 `aging_system` 在仿真里按种子抽，生成器不写年龄，所以这里变的是**格式**不是人口。
    ///
    /// JOB-0102 又让物质层多了一张田块表（`Material.fields`）与一张作物目录
    /// （`Catalog.crops`），`SchemaVersion` 14 → 15。物化时两张表都不是空的：目录里有七种作物，
    /// 田块表还是空的（田由 `farming_system` 在仿真里开，生成器不种地），所以这一次变的是
    /// 「世界多了一份作物目录」这件真事，而不是别的。
    ///
    /// JOB-0103 让物质层再多一张畜群表（`Material.herds`）与一张品种目录（`Catalog.breeds`），
    /// `SchemaVersion` 15 → 16。与田块同理：品种目录里是五种家畜（牛、羊、猪、鸡、马），
    /// 畜群表是空的——群由 `husbandry_system` 在仿真里开，生成器不给谁发羊。
    ///
    /// JOB-0104 让物质层再多两张表：`Material.deposits`（矿脉）与 `Material.vehicles`（载具），
    /// `SchemaVersion` 16 → 17。物化时两张都是空的——矿脉由 `land_system` 划出矿地时一起登记，
    /// 车由 `logistics_system` 从落成的载具作品派生，生成器两样都不写。所以这次变的是格式与版本号，
    /// 顺带把两张空表摆进字节里。
    ///
    /// JOB-0108 又换了它，而这一回世界真的不一样了：物化时给每个居民发一笔开局钱包
    /// （`GENESIS_PURSE`），`Economy.purses` 从空表变成「每人一笔」。这是全世界唯一的
    /// 造币点，也是「货币总量守恒」这条门禁的起点——此后每一文钱都只在居民、商队与
    /// 国库之间转手。
    ///
    /// JOB-0114 让 `WorldState` 多了一个 `rules` 字段（世界规则从常量变成数据，`SchemaVersion`
    /// 17 → 18）：字段按线格式追加在末尾，所以同样的类地世界 seed 1 现在多编码 15 个整数。
    /// 默认规则逐位等于旧常量，模拟行为不变；变的是**格式**，因此哈希照例再换一次。
    /// JOB-0116 让 `Vehicle` 多了一个 `in_transit` 字段（在途运输，`SchemaVersion` 18 → 19）。
    /// 车在物化时一辆都没有——载具由 `logistics_system` 从落成的作品派生，生成器不造车。
    /// 所以这一次变的**不是**世界，而是 `Economy`/`Civilization` 里那个跟着版本走的
    /// `schema_version` 字段（它同时在 `WorldState` 的线格式里），以及 `Vehicle` 的字段声明。
    /// 同一个理由已经在 JOB-0101、0102、0103、0104 上出现过：格式改了，字节就改，读数不必改。
    /// 至于「车不再瞬移」这件事在六组对照里为什么一位都没动，见 `tests/population/baseline.json`
    /// 的 `reason`：六组世界里既没有落成的载具作品，也就跑不到那条路径。
    ///
    /// JOB-0120 又把剩下的八类硬编码规则搬进了 `WorldRules`（生育与育龄、职业权重、工资份额、
    /// 贸易抽成与损耗、迁徙门槛、贪污额度、赈济阈值、畜群承载）：同样是往 `rules` 这个末尾字段里
    /// 追加 30 个整数与两个嵌套表，默认值逐位等于旧常量，所以仿真行为一位不动，变的只是字节。
    /// `SchemaVersion` 也顺带从 19 升到 20：`rules` 是 `WorldState` 的线格式字段，字段一多，
    /// 旧 payload 再也读不出同一个世界，按惯例整档拒绝（理由与 JOB-0101/0102/0103/0104/0116 相同）。
    ///
    /// JOB-0121 再走一遍同一条路：`WorldState` 末尾多了 `world_ruleset: Option<String>`（这一版
    /// 的默认世界里它是 `None`，postcard 只多出一个 0 字节），`SchemaVersion` 从 20 升到 21。
    /// 规则读数一位没变——`a_pack_without_a_rules_section_materialises_the_default_rules` 仍在
    /// 钉着这一点——变的只是字节。
    ///
    /// R4 又一次只改格式：`WorldState` 末尾多了 `hydro`（水文段：网格定标常数、产流系数与
    /// 1,000 格土壤含水量），`SchemaVersion` 从 21 升到 22。物化出来的世界每一格都是设计默认的
    /// 初始含水量（60 mm），1,000 个 `i64` 全是同一个数——但它们是**新的字节**，所以哈希照例再换
    /// 一次。规则读数、人口、货架一位没变（六臂人口基线的逐字段核对记在
    /// `jobs/r4-hydro-in-world-sim/verification.md`）。
    ///
    /// R2（种子链与溯源段）是第一次**世界内容变了、格式没变**的重钉：`WorldOutput` 末尾追加了
    /// `provenance` 溯源段，七层生成器也从「共用根种子」改成「各用自己那一层的派生种子」。
    /// `SchemaVersion` 仍是 22——`provenance` 不进 `WorldState`（`docs/14:192`）——但
    /// `world_id` 是 `blake3(postcard(WorldOutput))` 的前 16 字节派生的（`materialise.rs:15-17`），
    /// 生成物字节一变，`world_id` 就变，`state.meta.world_id` 跟着变，`state_hash` 也就变。
    /// 换句话说：**快照格式没动，世界里装的东西动了**。基准值 `cd47a486…` 记的是 R4 那一版内容。
    ///
    /// 所以它证明的是「物化结果与这一版内容逐位一致」，不是「桥接没动」。
    ///
    /// R5a 又一次只改格式：`WorldMeta` 末尾多了 `calibration_digest`（这个世界用的是哪一套
    /// 水文校准数据），`SchemaVersion` 从 22 升到 23。世界里装的东西一位没变——生成器的种子链
    /// 没动、物质层没动、人口没动——变的是**快照字节**：多出 32 字节摘要，后面的字段整体后移。
    /// 所以重钉的是哈希，不是任何一条读数。
    ///
    /// R7b 又一次只改内容、不改格式：`WorldOutput` 末尾追加了 `catalog`（S0–S2 宇宙背景 /
    /// 大尺度结构 / 星系目录），`PROVENANCE_SCHEMA` 1→2（多三条数据集出处），
    /// `GeneratorVersion` 3→4。`SchemaVersion` 仍是 23——目录不进 `WorldState`——但
    /// `world_id` 是 `blake3(postcard(WorldOutput))` 的前 16 字节派生的，生成物字节一变，
    /// `state.meta.world_id` 就变，`state_hash` 跟着变。这次变的是**世界里装的东西**：
    /// 同一颗种子现在多带一段宇宙目录，而七层的产物一位没动（金样的 biosphere /
    /// civilization / narrative / feedback 四类计数器在重钉前后逐字相同）。
    ///
    /// R8 第六次重钉，也是只改格式：`WaterNet` 末尾追加了 `stored_ml` /
    /// `storage_capacity_ml`（跨日蓄水），`SchemaVersion` 从 24 升到 25。物化出来的世界一位
    /// 没变——生成器不写水库，两列都是默认值（库存全零、容量按许可乘 `STORAGE_DAYS`）——
    /// 变的是快照字节：`water` 段多两列，版本号多一。所以重钉的是哈希，不是任何一条读数。
    ///
    /// R9 第七次重钉，而这一回**世界真的不一样了**：`food_capacity_of` 从 `200 + 降水mm`
    /// （钳到 200..2_600）改成按 1:1 空间尺度推的 `降水mm × 734 / 1000` 公斤，每个地点的
    /// `Location::food_capacity` 都换了量级（800 mm 的地点从 1,000 变成 587）。同一个种子
    /// 现在物化出的是一颗容量按现实面积与单产标定的行星，所以哈希必须跟着换，而不是
    /// 「格式又动了」。
    const REALISTIC_EARTH_SEED_ONE_STATE_HASH: &str =
        "3c43f9f95e5df4a564ee000df3c6ef65ea8cf2de4cbcf0681b1001331255fa4a";

    #[test]
    fn every_archetype_name_round_trips_through_the_parser() {
        for archetype in Archetype::ALL {
            let parsed = parse_archetype(archetype.as_str(), UNBOUND_CORRELATION_ID)
                .expect("a legal name parses");
            assert_eq!(parsed, archetype);
        }
    }

    #[test]
    fn an_unknown_archetype_lists_the_legal_set() {
        let error = parse_archetype("realistic_mars", UNBOUND_CORRELATION_ID).expect_err("refused");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.as_ref().expect("details")["reason"],
            serde_json::json!(REASON_UNKNOWN_ARCHETYPE)
        );
        for archetype in Archetype::ALL {
            assert!(
                error.message.contains(archetype.as_str()),
                "{} does not mention {}",
                error.message,
                archetype.as_str()
            );
        }
    }

    #[test]
    fn generation_is_deterministic_for_a_seed_and_archetype() {
        let first = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let second = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        assert_eq!(first.digest, second.digest);
        assert_eq!(first.world_id, second.world_id);

        let left = materialise(&first, UNBOUND_CORRELATION_ID).expect("materialises");
        let right = materialise(&second, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(
            world_sim::projection::state_hash(&left),
            world_sim::projection::state_hash(&right)
        );
    }

    #[test]
    fn a_zero_seed_is_refused_as_a_bad_argument() {
        let error = generate(Archetype::RealisticEarth, 0, None, UNBOUND_CORRELATION_ID)
            .expect_err("refused");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.as_ref().expect("details")["reason"],
            serde_json::json!(REASON_UNUSABLE_SEED)
        );
        assert!(error.message.contains("--seed"), "{}", error.message);
    }

    #[test]
    fn materialised_state_has_regions_locations_and_a_clock() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert!(!state.physical.regions.is_empty());
        assert_eq!(
            state.physical.locations.len(),
            state.physical.regions.len() * LOCATIONS_PER_REGION
        );
        assert_eq!(state.meta.world_id, generated.world_id);
        assert_eq!(state.meta.world_seed, 1);
        assert_eq!(state.meta.tick, Tick::ZERO);
        assert_eq!(state.meta.revision, Revision::ZERO);
        assert!(state.meta.clock.validate().is_ok());
        for location in state.physical.locations.values() {
            assert!(location.food_capacity.get() > 0);
            assert!(location.food_stock.get() > 0);
        }
        for region in state.physical.regions.values() {
            assert!(region.climate_code <= world_sim::state::CLIMATE_CODE_MAX);
        }
    }

    #[test]
    fn a_named_world_carries_the_name_into_the_state() {
        let generated = generate(
            Archetype::HighFantasy,
            7,
            Some("Vespera"),
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(state.meta.name, "Vespera");
    }

    /// The regression witness for "moving the bridge changed nothing": the world the developer
    /// CLI built for this seed before the move is the world this module builds after it.
    #[test]
    fn the_materialised_world_keeps_the_cli_recorded_state_hash() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(
            digest_hex(&world_sim::projection::state_hash(&state)),
            REALISTIC_EARTH_SEED_ONE_STATE_HASH
        );
    }

    #[test]
    fn the_world_id_is_the_first_sixteen_digest_bytes() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let digest = digest_hex(&generated.digest);
        assert_eq!(digest.len(), 64, "a blake3 digest is 64 hex digits");
        assert_eq!(generated.world_id.to_hex(), digest[..32]);
    }

    #[test]
    fn the_climate_code_is_the_documented_order() {
        assert_eq!(climate_code_of(ClimateKind::TropicalRainforest), 0);
        assert_eq!(climate_code_of(ClimateKind::DesertHot), 3);
        assert_eq!(climate_code_of(ClimateKind::Highland), 14);
    }

    #[test]
    fn whole_truncates_toward_zero() {
        assert_eq!(whole(Fixed::from_whole(7)), 7);
        assert_eq!(whole(Fixed::from_milli(2_500)), 2);
        assert_eq!(whole(Fixed::ZERO), 0);
    }

    #[test]
    fn the_reasons_are_distinct_and_kebab_case() {
        let reasons = [
            REASON_UNKNOWN_ARCHETYPE,
            REASON_UNUSABLE_SEED,
            REASON_GENERATION_FAILED,
            REASON_UNENCODABLE_WORLD,
            REASON_ENTITY_ID_EXHAUSTED,
            REASON_UNKNOWN_RULESET,
        ];
        for (index, reason) in reasons.iter().enumerate() {
            assert!(
                reason.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{reason} is not a lowercase, kebab-case reason"
            );
            assert!(
                !reasons[..index].contains(reason),
                "{reason} is reported by two failures"
            );
        }
    }

    /// 旧内容包（没有 `rules` 段）物化出来的规则必须逐位等于默认值，时钟也仍是默认时钟，
    /// 这就是「规则数据化不改变行为」在物化这一层的证据（JOB-0114）。
    #[test]
    fn a_pack_without_a_rules_section_materialises_the_default_rules() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(state.rules, WorldRules::default());
        assert_eq!(state.meta.clock, default_clock());
    }

    /// 内容包写了 `rules` 段时，世界规则跟着包走，`ticks_per_day` 也真的进了世界时钟
    /// （JOB-0114）。没写的项仍然取默认值，所以包可以只写想改的那几项。
    #[test]
    fn a_pack_that_states_rules_moves_the_world_rules_and_the_clock() {
        let pack = pack_with_rules(serde_json::json!({
            "ticks_per_day": 48,
            "hunger_per_tick_bp": 75,
            "default_tax_bp": 250,
            "days_per_year": 300,
            "extraction_daily_yield": { "stone": 12 },
            "repair_threshold_bp": 6_000,
        }));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let state =
            materialise_with_pack(&generated, &pack, UNBOUND_CORRELATION_ID).expect("materialises");

        let defaults = WorldRules::default();
        assert_eq!(state.rules.ticks_per_day, 48);
        assert_eq!(state.rules.hunger_per_tick_bp, BasisPoints::new(75));
        assert_eq!(state.rules.default_tax_bp, BasisPoints::new(250));
        assert_eq!(state.rules.days_per_year, 300);
        assert_eq!(state.rules.repair_threshold_bp, BasisPoints::new(6_000));
        // 产量表按货种逐项覆盖：写了石头，别的仍是默认。
        assert_eq!(state.rules.extraction_daily_yield.stone, 12);
        assert_eq!(
            state.rules.extraction_daily_yield.timber,
            defaults.extraction_daily_yield.timber
        );
        // 包没写的项保持默认。
        assert_eq!(state.rules.eat_threshold_bp, defaults.eat_threshold_bp);
        assert_eq!(state.rules.max_eat_grams, defaults.max_eat_grams);

        // 时钟的日长与年长就是规则说的那两个数，所以系统读时钟时看到的是包里那一天。
        assert_eq!(state.meta.clock.day_length_ticks, 48);
        assert_eq!(state.meta.clock.days_per_year, 300);
        assert!(state.meta.clock.validate().is_ok());
    }

    /// 选中预设时，预设的 `rules` 段叠在内容包的 `rules` 段之上，而不是把它整个换掉
    /// （JOB-0121）：包写了包的那几项，预设写了预设的那几项，两层都生效。
    #[test]
    fn a_chosen_ruleset_layers_on_top_of_the_pack_rules() {
        let pack = pack_with_rules(serde_json::json!({ "ticks_per_day": 48 }));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let state = materialise_with_pack_and_ruleset(
            &generated,
            &pack,
            Some("harsh"),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");
        let defaults = WorldRules::default();

        // 内置的「严酷」预设把饥饿翻倍（50 → 100）、把赈济砍半（20 → 10）。
        assert_eq!(defaults.hunger_per_tick_bp, BasisPoints::new(50));
        assert_eq!(defaults.relief_grant, 20);
        assert_eq!(state.rules.hunger_per_tick_bp, BasisPoints::new(100));
        assert_eq!(state.rules.relief_grant, 10);
        // 包自己写的那项仍在：预设是叠加，不是替换。
        assert_eq!(state.rules.ticks_per_day, 48);
        assert_eq!(state.meta.clock.day_length_ticks, 48);
        // 两层都没写的项仍是默认值。
        assert_eq!(state.rules.max_eat_grams, defaults.max_eat_grams);
        // 世界记住自己用的是哪一套。
        assert_eq!(state.world_ruleset.as_deref(), Some("harsh"));
    }

    /// 「标准」预设在内置包里是一个空 `rules` 段，所以选它与不选必须造出同一个世界
    /// （JOB-0121）——这条断言就是「预设入口不会悄悄改变旧世界」的证据。
    #[test]
    fn the_standard_ruleset_materialises_the_same_world_as_no_ruleset() {
        let pack = pack_with_rules(serde_json::json!({ "hunger_per_tick_bp": 75 }));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let plain =
            materialise_with_pack(&generated, &pack, UNBOUND_CORRELATION_ID).expect("materialises");
        let standard = materialise_with_pack_and_ruleset(
            &generated,
            &pack,
            Some("standard"),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");

        // 规则与时钟逐位相同：空预设没有覆盖任何一项，也就没有改变这个世界。
        assert_eq!(standard.rules, plain.rules);
        assert_eq!(standard.meta.clock, plain.meta.clock);
        // 没选就不记编号；选了就记下是哪一套。指纹因此不同——记的是「你点了哪一套」，
        // 不是规则本身；同一份输入仍然只有唯一结果，确定性不受影响。
        assert_eq!(plain.world_ruleset, None);
        assert_eq!(standard.world_ruleset.as_deref(), Some("standard"));
        assert_ne!(
            world_sim::projection::state_hash(&standard),
            world_sim::projection::state_hash(&plain),
            "选中的预设编号是状态的一部分，指纹就该跟着变"
        );
    }

    /// 点名要一套包里没有的预设必须报错，并列出这个包到底有哪几套（JOB-0121）。
    #[test]
    fn an_unknown_ruleset_is_refused_with_the_available_ids() {
        let pack = pack_with_rules(serde_json::json!({}));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let error =
            materialise_with_pack_and_ruleset(&generated, &pack, Some("gentle"), "corr-ruleset")
                .expect_err("refused");

        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.as_ref().expect("details")["reason"],
            serde_json::json!(REASON_UNKNOWN_RULESET)
        );
        assert!(error.message.contains("gentle"), "{}", error.message);
        assert!(error.message.contains("standard"), "{}", error.message);
        assert!(error.message.contains("harsh"), "{}", error.message);
        assert_eq!(error.correlation_id, "corr-ruleset");
    }

    /// 拿内置内容包，把 `rules/material.json` 换成带 `rules` 段的版本再解析。
    ///
    /// 只替换一份文档，让「包说了规则」这条路径在单测里真的走一遍，而不是靠一份改过的
    /// 仓库内容来证明（JOB-0114）。
    fn pack_with_rules(section: serde_json::Value) -> ContentPack {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/content");
        ContentPack::parse(|path| {
            let text = std::fs::read_to_string(root.join(path)).map_err(|error| {
                world_content::ContentError::Io {
                    path: path.to_owned(),
                    reason: error.to_string(),
                }
            })?;
            if path != "rules/material.json" {
                return Ok(text);
            }
            let parse_failure = |error: serde_json::Error| world_content::ContentError::Parse {
                path: path.to_owned(),
                reason: error.to_string(),
            };
            let mut document: serde_json::Value =
                serde_json::from_str(&text).map_err(parse_failure)?;
            document["rules"] = section.clone();
            serde_json::to_string(&document).map_err(parse_failure)
        })
        .expect("一份带 rules 段的包必须能解析")
    }
}
