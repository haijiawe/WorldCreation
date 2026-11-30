//! 施工：房子是人盖起来的，不是生成器摆好的（JOB-0096）。
//!
//! 每一「天」这个系统做两件事：
//!
//! 1. **动工**：一个地点住的人比已有的房子装得下的多，就找一块空宅地开一间茅屋；
//! 2. **推进**：所有没盖完的工地按在场工人数与材料库存往前推，材料按进度切片从本地
//!    市场账本里扣。
//!
//! # 为什么工地要有材料才动
//!
//! 一间茅屋要二十克木材、五克石料。木材靠 `extraction_system` 从林地砍出来，石料从矿地
//! 采出来。没有这些，工地就只能晾着——这正是「房子是盖出来的」与「房子是凭空出现的」的
//! 分界。所以材料不够时系统什么都不写，而不是欠着账往前推。
//!
//! # 材料的扣法
//!
//! 一次推进 `delta` 份额，第 i 种材料该扣的克数是
//!
//! ```text
//! need_i = grams_i × after / 10_000 − grams_i × before / 10_000
//! ```
//!
//! 两段都是整除，所以整条进度走完时累计正好等于 `grams_i`，既不会漏也不会多扣。

use world_domain::{
    BasisPoints, Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::material::{CONSTRUCTION_STEP_BP, ParcelKind, scaled_capacity, structure_id_after};
use crate::state::{GoodId, GoodLedger, WorkDef, WorldState};
use crate::system::{System, SystemContext};

/// 施工系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(39);

/// 施工的节奏：一天一次（默认时钟十二 tick 一次日落）。
pub const RUN_EVERY_TICKS: u32 = 12;

/// 施工系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 人口超过现有房子容量时改盖的那一种作品：茅屋。
pub const BASIC_SHELTER: u16 = 0;

/// 施工系统的静态描述。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Material,
        StateLens::Economy,
    ],
    &[
        StateLens::Material,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 开工地，并让工地按材料与人力往前推。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConstructionSystem;

impl ConstructionSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ConstructionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let mut planned_index: u64 = 0;
        let mut stores_written: std::collections::BTreeSet<(EntityId, GoodId)> =
            std::collections::BTreeSet::new();

        // 第一步：装不下就动工。
        for location_id in cx.state.physical.locations.keys() {
            let residents = alive_at(cx.state, *location_id);
            if residents == 0 {
                continue;
            }
            if residents <= shelter_capacity(cx.state, *location_id) {
                continue;
            }
            let Some(parcel) = first_empty_urban(cx.state, *location_id) else {
                continue;
            };
            out.push(Mutation::FoundStructure {
                id: structure_id_after(cx.state, planned_index),
                location: *location_id,
                parcel,
                work: BASIC_SHELTER,
                owner: None,
            });
            planned_index = planned_index.saturating_add(1);
        }

        // 第二步：能推的工地就推，燃料按进度切片扣。
        let mut sites: Vec<(EntityId, EntityId, u16, i32, i32)> = cx
            .state
            .material
            .structures
            .values()
            .map(|site| {
                (
                    site.id,
                    site.location,
                    site.work,
                    site.progress_bp.get(),
                    site.condition_bp.get(),
                )
            })
            .collect();
        sites.sort_by_key(|(id, ..)| *id);
        for (structure_id, location, work_id, progress, _condition) in sites {
            if progress >= BasisPoints::HUNDRED_PERCENT.get() {
                continue;
            }
            let Some(work) = cx.state.material.catalog.work(work_id) else {
                continue;
            };
            let workers = alive_at(cx.state, location);
            if workers == 0 {
                continue;
            }
            let before = progress;
            let after = before
                .saturating_add(step_for(workers, work))
                .min(BasisPoints::HUNDRED_PERCENT.get());
            if after <= before {
                continue;
            }
            let mut owed: Vec<(GoodId, i64)> = Vec::new();
            for (good, grams) in &work.materials {
                let need = due_by(grams.get(), after) - due_by(grams.get(), before);
                if need > 0 {
                    owed.push((*good, need));
                }
            }
            // 材料不够就整步不动：不能欠着账把房子盖起来。
            if owed
                .iter()
                .any(|(good, need)| existing_ledger(cx.state, location, *good).stock.get() < *need)
            {
                continue;
            }
            for (good, need) in owed {
                if !stores_written.insert((location, good)) {
                    continue;
                }
                let ledger = existing_ledger(cx.state, location, good);
                out.push(Mutation::SetGoodStock {
                    location,
                    good,
                    stock: Grams::new(ledger.stock.get().saturating_sub(need)),
                    produced_last: ledger.produced_last,
                    consumed_last: Grams::new(ledger.consumed_last.get().saturating_add(need)),
                });
            }
            out.push(Mutation::AdvanceConstruction {
                id: structure_id,
                progress_bp: BasisPoints::new(after),
            });
            // 进度第一次到满就是落成（JOB-0118）。applier 在同一个 tick 写 built_at，但那一刻
            // 已经发不出事件了，所以这一笔在这里记：房子的落成日期从此在编年里查得到。
            if before < BasisPoints::HUNDRED_PERCENT.get()
                && after >= BasisPoints::HUNDRED_PERCENT.get()
            {
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event(
                        crate::material::EVENT_STRUCTURE_BUILT,
                        SYSTEM_ID,
                        structure_id,
                        Vec::new(),
                    )?,
                });
            }
        }
        Ok(())
    }
}

/// 这一步能推进多少份额：工人越多越快，但一天最多四分之一座房。
fn step_for(workers: u32, work: &WorkDef) -> i32 {
    let labour = work.labour.max(1);
    let by_crew = i64::from(workers).saturating_mul(i64::from(BasisPoints::HUNDRED_PERCENT.get()))
        / i64::from(labour);
    let step = by_crew.min(CONSTRUCTION_STEP_BP);
    i32::try_from(step.max(0)).unwrap_or(0)
}

/// 进度走到 bp 时，这种材料累计该扣多少克。
fn due_by(grams: i64, bp: i32) -> i64 {
    grams.saturating_mul(i64::from(bp)) / i64::from(BasisPoints::HUNDRED_PERCENT.get())
}

/// 这个地点还活着的人数。
fn alive_at(state: &WorldState, location: EntityId) -> u32 {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count()
        .try_into()
        .unwrap_or(u32::MAX)
}

/// 这个地点已落成房屋的总容量。
fn shelter_capacity(state: &WorldState, location: EntityId) -> u32 {
    let mut total: u32 = 0;
    for site in state.material.structures.values() {
        if site.location != location || !site.is_built() {
            continue;
        }
        if let Some(work) = state.material.catalog.work(site.work) {
            // 只有住所能住人；粮仓的两千是克，不是床位。
            // 房子旧了能住的人就少：床位按完好度打折（JOB-0100）。
            if work.kind == "dwelling" {
                total = total.saturating_add(scaled_capacity(work.capacity, site.condition_bp));
            }
        }
    }
    total
}

/// 这个地点第一块还没被建筑占住的宅地。
fn first_empty_urban(state: &WorldState, location: EntityId) -> Option<EntityId> {
    let taken: std::collections::BTreeSet<EntityId> = state
        .material
        .structures
        .values()
        .map(|site| site.parcel)
        .collect();
    state
        .material
        .parcels
        .values()
        .find(|parcel| {
            parcel.location == location
                && parcel.kind == ParcelKind::URBAN
                && !taken.contains(&parcel.id)
        })
        .map(|parcel| parcel.id)
}

/// 这个地点这个货当前的账本；没有账本就给一份空的。
fn existing_ledger(state: &WorldState, location: EntityId, good: GoodId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&good))
        .copied()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::material::{Parcel, ParcelKind, Structure};
    use crate::state::{Being, GoodId, GoodLedger, Location, Market, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn place() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state_with(beings: u128) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::from([(
                    region_id,
                    Region {
                        id: region_id,
                        name: "here".to_owned(),
                        climate_code: 0,
                        food_capacity: Grams::new(1_000),
                        x: 0,
                        y: 0,
                    },
                )]),
                locations: BTreeMap::from([(
                    place(),
                    Location {
                        id: place(),
                        region: region_id,
                        name: "site".to_owned(),
                        food_stock: Grams::new(1_000),
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::new(1),
                    },
                )]),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for counter in 1..=beings {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("being {counter}"),
                    location: place(),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state.economy.markets.insert(place(), Market::new(place()));
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    fn add_parcel(state: &mut WorldState, counter: u128) -> EntityId {
        let parcel = id(EntityKind::Parcel, counter);
        state.material.parcels.insert(
            parcel,
            Parcel {
                id: parcel,
                location: place(),
                kind: ParcelKind::URBAN,
                area_bp: BasisPoints::new(500),
                holder: None,
                rent_bp: BasisPoints::new(500),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
        parcel
    }

    fn stock_ledger(state: &mut WorldState, good: GoodId, grams: i64) {
        let market = state.economy.markets.get_mut(&place()).expect("market");
        market.goods.insert(
            good,
            GoodLedger {
                stock: Grams::new(grams),
                produced_last: Grams::ZERO,
                consumed_last: Grams::ZERO,
                price: world_domain::Money::new(1),
            },
        );
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        ConstructionSystem::new()
            .run(&context(state), &mut changes)
            .expect("construction runs");
        changes.as_slice().to_vec()
    }

    fn found(changes: &[Mutation]) -> Option<EntityId> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::FoundStructure { id, .. } => Some(*id),
            _ => None,
        })
    }

    fn stock_of(changes: &[Mutation], good: GoodId) -> Option<i64> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                good: written,
                stock,
                ..
            } if *written == good => Some(stock.get()),
            _ => None,
        })
    }

    fn with_site(state: &mut WorldState, parcel: EntityId, progress: i32) {
        let site = id(EntityKind::Structure, 1);
        state.material.structures.insert(
            site,
            Structure {
                id: site,
                location: place(),
                parcel,
                work: BASIC_SHELTER,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::new(progress),
                built_at: None,
                stores: BTreeMap::new(),
            },
        );
    }

    #[test]
    fn a_hut_goes_up_when_the_materials_are_there() {
        let mut state = state_with(6);
        let parcel = add_parcel(&mut state, 1);
        // 茅屋要木材 50 料、黏土 20 料、秆草 60 料（JOB-0098 的真实配比）。
        stock_ledger(&mut state, GoodId::TIMBER, 100);
        stock_ledger(&mut state, GoodId::CLAY, 50);
        stock_ledger(&mut state, GoodId::THATCH, 100);
        let first = run(&state);
        assert!(found(&first).is_some(), "people without a roof start one");

        with_site(&mut state, parcel, 0);
        let second = run(&state);
        let progress = second.iter().find_map(|mutation| match mutation {
            Mutation::AdvanceConstruction { progress_bp, .. } => Some(progress_bp.get()),
            _ => None,
        });
        // 六个人、茅屋要四十份工：6 x 10_000 / 40 = 1_500 份额一天。
        assert_eq!(progress, Some(1_500));
        // 这一步该扣的木材是 50 x 1500 / 10000 = 7 料（黏土 3、秆草 9）。
        assert_eq!(stock_of(&second, GoodId::TIMBER), Some(93));
        assert_eq!(stock_of(&second, GoodId::CLAY), Some(47));
        assert_eq!(stock_of(&second, GoodId::THATCH), Some(91));
    }

    /// 进度第一次到满的那一步要留下「落成」这件事（JOB-0118）。
    #[test]
    fn finishing_the_house_leaves_a_record() {
        let mut state = state_with(6);
        let parcel = add_parcel(&mut state, 1);
        stock_ledger(&mut state, GoodId::TIMBER, 100);
        stock_ledger(&mut state, GoodId::CLAY, 50);
        stock_ledger(&mut state, GoodId::THATCH, 100);
        with_site(&mut state, parcel, 9_000);
        let changes = run(&state);
        assert_eq!(
            recorded(&changes),
            vec![crate::material::EVENT_STRUCTURE_BUILT.to_owned()],
            "进度到满要记一笔落成"
        );
    }

    /// 这一批变更里记了哪些事件（JOB-0118 起物质系统也发事件）。
    fn recorded(changes: &[Mutation]) -> Vec<String> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft.kind.as_str().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_site_waits_for_its_materials() {
        let mut state = state_with(6);
        let parcel = add_parcel(&mut state, 1);
        with_site(&mut state, parcel, 0);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::AdvanceConstruction { .. })),
            "no timber on the site means no progress"
        );
    }

    #[test]
    fn nobody_starts_a_building() {
        let mut state = state_with(0);
        add_parcel(&mut state, 1);
        assert!(run(&state).is_empty());
    }

    #[test]
    fn a_finished_house_raises_the_shelter_capacity() {
        let mut state = state_with(6);
        let first = add_parcel(&mut state, 1);
        add_parcel(&mut state, 2);
        with_site(&mut state, first, BasisPoints::HUNDRED_PERCENT.get());
        assert_eq!(shelter_capacity(&state, place()), 4);
        assert!(
            found(&run(&state)).is_some(),
            "four beds for six people is not enough"
        );
    }
}
