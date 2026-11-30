//! 维护：房子会旧，旧了就住不下人，修要料也要人（JOB-0100）。
//!
//! 每一「天」这个系统做一件事，但对每座落成的建筑分两步算：
//!
//! 1. **折旧**：完好度按 [`crate::material::wear_bp_per_day`] 往下掉。折旧率从建造工期推出来，
//!    工期越长结构越结实，所以自定义作品不必再声明一个寿命字段。
//! 2. **维修**：掉到 [`crate::material::REPAIR_THRESHOLD_BP`] 以下，且本地点有泥瓦匠、
//!    市场账本里也有料，就按 [`crate::material::repair_materials`] 扣料把完好度修回去一段。
//!
//! # 为什么只写一条变异
//!
//! 折旧与维修都会改同一个字段（`condition_bp`），而 applier 拒绝同一 tick 对同一字段写两次。
//! 所以这里先把「折旧之后的完好度」和「维修之后的完好度」算成一个终值，只发一条变异：
//! 终值比现在高就发 [`Mutation::RepairStructure`]，比现在低就发 [`Mutation::DamageStructure`]。
//!
//! # 完好度归零就塌
//!
//! 掉到 0 的房子发 [`Mutation::RemoveStructure`]，从此不占地块、不提供床位。这条让「资产」
//! 第一次有了真实的生命周期：不修，房子是会没的。

use world_domain::EntityId;
use world_domain::{
    BasisPoints, Cadence, Grams, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::labour::Trade;
use crate::material::{CONSTRUCTION_STEP_BP, repair_materials, scaled_capacity, wear_bp_per_day};
use crate::state::{GoodId, GoodLedger, WorkDef, WorldState};
use crate::system::{System, SystemContext};

/// 维护系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(45);

/// 维护的节奏：一天一次。
pub const RUN_EVERY_TICKS: u32 = 12;

/// 维护系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 维护系统的静态描述。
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

/// 让房子旧下去，也让人把它修回来。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceSystem;

impl MaintenanceSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for MaintenanceSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let mut stores_written: std::collections::BTreeSet<(EntityId, GoodId)> =
            std::collections::BTreeSet::new();

        let mut ids: Vec<EntityId> = cx.state.material.structures.keys().copied().collect();
        ids.sort_unstable();

        for id in ids {
            let Some(site) = cx.state.material.structures.get(&id) else {
                continue;
            };
            if !site.is_built() {
                continue;
            }
            let Some(work) = cx.state.material.catalog.work(site.work) else {
                continue;
            };
            let now = site.condition_bp.get();
            let worn = now.saturating_sub(wear_bp_per_day(work.build_ticks)).max(0);

            // 完好度归零：塌了。
            if worn == 0 {
                out.push(Mutation::RemoveStructure { id });
                // 塌了要留个记录（JOB-0118）。事件按 aggregate 排在 structure 之前落库，
                // 所以地点还能从状态里读出来。
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event(
                        crate::material::EVENT_STRUCTURE_COLLAPSED,
                        SYSTEM_ID,
                        id,
                        Vec::new(),
                    )?,
                });
                continue;
            }

            let mut after = worn;
            let mut spent: Vec<(GoodId, i64)> = Vec::new();
            if worn < cx.state.rules.repair_threshold_bp.get() {
                let crew = repair_crew(cx.state, site.location);
                if crew > 0 {
                    let step = step_for(crew, work);
                    let target = after
                        .saturating_add(step)
                        .min(BasisPoints::HUNDRED_PERCENT.get());
                    let need =
                        repair_materials(work, target - after, cx.state.rules.repair_share_bp);
                    let affordable = need.iter().all(|(good, grams)| {
                        existing_ledger(cx.state, site.location, *good).stock.get() >= grams.get()
                    });
                    if affordable && !need.is_empty() {
                        after = target;
                        spent = need
                            .into_iter()
                            .map(|(good, grams)| (good, grams.get()))
                            .collect();
                    }
                }
            }

            for (good, need) in &spent {
                if !stores_written.insert((site.location, *good)) {
                    continue;
                }
                let ledger = existing_ledger(cx.state, site.location, *good);
                out.push(Mutation::SetGoodStock {
                    location: site.location,
                    good: *good,
                    stock: Grams::new(ledger.stock.get().saturating_sub(*need)),
                    produced_last: ledger.produced_last,
                    consumed_last: Grams::new(ledger.consumed_last.get().saturating_add(*need)),
                });
            }

            if after > now {
                out.push(Mutation::RepairStructure {
                    id,
                    condition_bp: BasisPoints::new(after),
                });
                // 修好一段也留记录，payload 是修完之后的完好度基点（JOB-0118）。
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event(
                        crate::material::EVENT_STRUCTURE_REPAIRED,
                        SYSTEM_ID,
                        id,
                        after.to_le_bytes().to_vec(),
                    )?,
                });
            } else if after < now {
                out.push(Mutation::DamageStructure {
                    id,
                    condition_bp: BasisPoints::new(after),
                });
            }
        }
        Ok(())
    }
}

/// 一个地点能派出来维修的人。
///
/// 与 `production_system` 同一规则：没分过工的地点退回「人人都是万用工人」，分过工的只数
/// 泥瓦匠。这样没有职业系统的世界（比如只开物质层三个系统的对照世界）照样会修房子。
fn repair_crew(state: &WorldState, location: EntityId) -> u32 {
    let mut all: u32 = 0;
    let mut builders: u32 = 0;
    let mut staffed = false;
    for being in state.society.beings.values() {
        if !being.alive || being.location != location {
            continue;
        }
        all = all.saturating_add(1);
        if let Some(role) = state.society.roles.get(&being.id) {
            staffed = true;
            if role.trade == Trade::BUILDER {
                builders = builders.saturating_add(1);
            }
        }
    }
    if staffed { builders } else { all }
}

/// 这一天最多修多少份额：人越多越快，但一天最多四分之一栋。
fn step_for(crew: u32, work: &WorkDef) -> i32 {
    let labour = work.labour.max(1);
    let by_crew = i64::from(crew).saturating_mul(i64::from(BasisPoints::HUNDRED_PERCENT.get()))
        / i64::from(labour);
    let step = by_crew.min(CONSTRUCTION_STEP_BP);
    i32::try_from(step.max(0)).unwrap_or(0)
}

/// 这个地点这个货当前的账本；没有账本就给一份空的。
fn existing_ledger(state: &WorldState, location: EntityId, good: GoodId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&good).copied())
        .unwrap_or_default()
}

/// 这个地点已落成房屋按完好度折算之后的总床位（给测试用）。
#[must_use]
pub fn shelter_beds(state: &WorldState, location: EntityId) -> u32 {
    let mut total: u32 = 0;
    for site in state.material.structures.values() {
        if site.location != location || !site.is_built() {
            continue;
        }
        if let Some(work) = state.material.catalog.work(site.work)
            && work.kind == "dwelling"
        {
            total = total.saturating_add(scaled_capacity(work.capacity, site.condition_bp));
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{BasisPoints, EntityKind, Grams, Tick};

    use super::*;
    use crate::material::{Parcel, ParcelKind, Structure};
    use crate::state::{Being, Location, Market, Physical, Region, WorldState};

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

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        MaintenanceSystem::new()
            .run(&context(state), &mut changes)
            .expect("maintenance runs");
        changes.as_slice().to_vec()
    }

    fn add_house(state: &mut WorldState, counter: u128, condition: i32) -> EntityId {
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
        let structure = id(EntityKind::Structure, counter);
        state.material.structures.insert(
            structure,
            Structure {
                id: structure,
                location: place(),
                parcel,
                work: 0,
                owner: None,
                condition_bp: BasisPoints::new(condition),
                progress_bp: BasisPoints::HUNDRED_PERCENT,
                built_at: Some(Tick::new(1)),
                stores: BTreeMap::new(),
            },
        );
        structure
    }

    fn stock(state: &mut WorldState, good: GoodId, grams: i64) {
        let market = state
            .economy
            .markets
            .entry(place())
            .or_insert_with(|| Market::new(place()));
        market.goods.insert(
            good,
            GoodLedger {
                stock: Grams::new(grams),
                ..GoodLedger::default()
            },
        );
    }

    #[test]
    fn a_house_wears_down_by_its_own_age() {
        let mut state = state_with(0);
        let structure = add_house(&mut state, 1, BasisPoints::HUNDRED_PERCENT.get());
        let changes = run(&state);
        let worn = changes
            .iter()
            .find(|mutation| matches!(mutation, Mutation::DamageStructure { .. }))
            .expect("a house wears");
        match worn {
            Mutation::DamageStructure { id, condition_bp } => {
                assert_eq!(*id, structure);
                // 茅屋工期 6 tick -> 1,800 天寿命 -> 每天 5 基点。
                assert_eq!(condition_bp.get(), BasisPoints::HUNDRED_PERCENT.get() - 5);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_worn_house_is_repaired_when_the_materials_are_there() {
        let mut state = state_with(8);
        let structure = add_house(&mut state, 1, 6_000);
        stock(&mut state, GoodId::TIMBER, 1_000);
        stock(&mut state, GoodId::CLAY, 1_000);
        stock(&mut state, GoodId::THATCH, 1_000);
        let changes = run(&state);
        let repaired = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::RepairStructure { id, condition_bp } => Some((*id, *condition_bp)),
                _ => None,
            })
            .expect("a worn house gets repaired");
        assert_eq!(repaired.0, structure);
        // 八个人、四十人日的一间茅屋：一天能修 2,000 基点，先扣掉当天的 5 基点折旧。
        assert_eq!(repaired.1.get(), 7_995);
        // 料从本地市场的账本里扣，并且记成「被消费」。
        let timber = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodStock { good, stock, .. } if *good == GoodId::TIMBER => Some(*stock),
            _ => None,
        });
        assert_eq!(timber, Some(Grams::new(997)));
    }

    #[test]
    fn repair_waits_for_the_materials() {
        let mut state = state_with(8);
        add_house(&mut state, 1, 6_000);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::RepairStructure { .. })),
            "no materials, no repair"
        );
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetGoodStock { .. })),
            "nothing may be deducted from an empty ledger"
        );
    }

    #[test]
    fn a_house_that_reaches_zero_is_gone() {
        let mut state = state_with(0);
        let structure = add_house(&mut state, 1, 3);
        let changes = run(&state);
        assert!(
            changes.iter().any(
                |mutation| matches!(mutation, Mutation::RemoveStructure { id } if *id == structure)
            ),
            "a house worn to nothing must be removed"
        );
    }

    #[test]
    fn beds_shrink_as_the_house_wears() {
        let mut state = state_with(0);
        add_house(&mut state, 1, 5_000);
        // 四张床的房子掉到一半，只剩两张。
        assert_eq!(shelter_beds(&state, place()), 2);
    }

    #[test]
    fn nobody_repairs_a_building_in_a_town_with_nobody_in_it() {
        let mut state = state_with(0);
        add_house(&mut state, 1, 6_000);
        stock(&mut state, GoodId::TIMBER, 1_000);
        stock(&mut state, GoodId::CLAY, 1_000);
        stock(&mut state, GoodId::THATCH, 1_000);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::RepairStructure { .. })),
            "no people, no repair"
        );
    }
}
