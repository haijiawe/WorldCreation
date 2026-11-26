//! 职业分配：给每个干活的人发一张工牌，顺手派住所与上工地点。
//!
//! 每 [`RUN_EVERY_TICKS`] 个 tick 跑一次，按**本地实况**决定一个地方该有多少种手艺人：
//!
//! | 本地有什么 | 多出什么职业 |
//! | --- | --- |
//! | 永远 | 农夫（保底，采集也算农活） |
//! | 耕地地块 | 每块再多一个农夫 |
//! | 林地地块 | 林工 |
//! | 矿地地块 | 矿工 |
//! | 有没完工的工地 | 泥瓦匠 |
//! | 市场账本里有谷 | 磨坊工 |
//! | 有口粮 | 厨工 |
//! | 有羊毛 | 织工 |
//! | 有矿石 | 铁匠 |
//! | 有木材 | 木匠 |
//!
//! 分配**不看谁是谁**，只看这一地有几个人、本地有几样活：按权重把人数切成一份份工牌，
//! 再按人 id 升序发下去。所以同一份状态永远分出同一张分工表，换台机器也一样。
//!
//! # 为什么先发工牌再谈工资
//!
//! [`crate::systems::production_system`] 要按手艺数工人，[`crate::systems::market_system`] 要按
//! 有没有职业决定谁领工资。两个系统都在 `ResolveDomains` 阶段、比本系统晚，所以本系统在
//! `DecideLocal` 里发牌，同一天的生产与工资就用上新牌。
//!
//! # 住所有上限，上工地点没有
//!
//! 住所按建筑容量填：`dwelling` 类作品的容量是「能住几个人」，填满就不再往里塞。上工地点
//! 只看有没有落成的非住宅建筑，同一座工坊可以站很多人——现实里也是。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::labour::{Trade, gain_skill};
use crate::material::ParcelKind;
use crate::state::{GoodId, WorldState};
use crate::system::{System, SystemContext};

/// Identifier of the occupation system.
pub const SYSTEM_ID: SystemId = SystemId::new(44);

/// How often the trades are re-struck, in ticks. One day.
pub const RUN_EVERY_TICKS: u32 = 24;

/// Cadence of the occupation system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Static description of the occupation system.
///
/// Reads the land, the buildings, the ledgers and the people; writes only the role table.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Material,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    &[StateLens::Society],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Hands out trades, homes and workplaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OccupationSystem;

impl OccupationSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for OccupationSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let imprisoned = crate::law::prison_terms(cx.state, cx.tick);
        let mut by_location: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for being in cx.state.society.beings.values() {
            if !being.alive || imprisoned.contains_key(&being.id) {
                continue;
            }
            by_location
                .entry(being.location)
                .or_default()
                .push(being.id);
        }

        // 已经有人住的床位先占上，新来的人再填空位。
        let mut bed_taken: BTreeMap<EntityId, u32> = BTreeMap::new();
        for role in cx.state.society.roles.values() {
            if let Some(home) = role.home {
                let entry = bed_taken.entry(home).or_insert(0);
                *entry = entry.saturating_add(1);
            }
        }

        for (location, people) in &by_location {
            // 孩子不上工：分工表按能干活的人数切，孩子只分床位、不发工牌（JOB-0101）。
            let workers: Vec<EntityId> = people
                .iter()
                .copied()
                .filter(|being| crate::aging::can_work(cx.state, *being))
                .collect();
            let plan = plan_trades(cx.state, *location, workers.len());
            let dwellings = dwellings_at(cx.state, *location);
            let workplaces = workplaces_at(cx.state, *location);

            let mut worker_index = 0_usize;
            for being_id in people {
                let trade = if crate::aging::can_work(cx.state, *being_id) {
                    let assigned = plan.get(worker_index).copied().unwrap_or(Trade::IDLE);
                    worker_index = worker_index.saturating_add(1);
                    assigned
                } else {
                    Trade::IDLE
                };
                let current = cx
                    .state
                    .society
                    .roles
                    .get(being_id)
                    .cloned()
                    .unwrap_or_default();

                if trade != current.trade {
                    out.push(Mutation::SetBeingTrade {
                        id: *being_id,
                        trade,
                    });
                }

                // 有活干才涨手艺；闲着的人手艺不倒退，也不长。
                if trade.is_employed() {
                    let next = gain_skill(current.skill_bp, &cx.state.rules);
                    if next != current.skill_bp {
                        out.push(Mutation::SetBeingSkill {
                            id: *being_id,
                            skill_bp: next,
                        });
                    }
                }

                let home = if current.home.is_some() {
                    current.home
                } else {
                    take_bed(&dwellings, &mut bed_taken)
                };
                if home != current.home {
                    out.push(Mutation::SetBeingHome {
                        id: *being_id,
                        home,
                    });
                }

                let workplace = if trade.is_employed() {
                    if current.workplace.is_some() {
                        current.workplace
                    } else if workplaces.is_empty() {
                        None
                    } else {
                        workplaces.get(worker_index % workplaces.len()).copied()
                    }
                } else {
                    None
                };
                if workplace != current.workplace {
                    out.push(Mutation::SetBeingWorkplace {
                        id: *being_id,
                        workplace,
                    });
                }
            }
        }

        Ok(())
    }
}

/// 农夫的保底权重：采集也算农活，所以这一份永远有（JOB-0120）。
pub const FARMER_BASE: u32 = 3;

/// 有牧场时牧民的保底权重（JOB-0120）；每多一块牧场再加一。
pub const HERDER_BASE: u32 = 2;

/// 有林地时林夫的保底权重（JOB-0120）；每多一块林地再加一。
pub const FORESTER_BASE: u32 = 2;

/// 有矿地时矿工的保底权重（JOB-0120）；每多一块矿地再加一。
pub const MINER_BASE: u32 = 2;

/// 有没完工的工地时泥瓦匠的权重（JOB-0120）。
pub const BUILDER_BASE: u32 = 2;

/// 磨坊工的一份活是多少克谷（JOB-0120）。
pub const MILLER_LOT_GRAMS: i64 = 500;

/// 磨坊工最多几个名额（JOB-0120）。
pub const MILLER_MOST: u32 = 5;

/// 厨工的一份活是多少克口粮（JOB-0120）。
pub const BAKER_LOT_GRAMS: i64 = 500;

/// 厨工最多几个名额（JOB-0120）。
pub const BAKER_MOST: u32 = 4;

/// 织工的一份活是多少克羊毛（JOB-0120）。
pub const WEAVER_LOT_GRAMS: i64 = 300;

/// 织工最多几个名额（JOB-0120）。
pub const WEAVER_MOST: u32 = 3;

/// 铁匠的一份活是多少克矿石（JOB-0120）。
pub const SMITH_LOT_GRAMS: i64 = 300;

/// 铁匠最多几个名额（JOB-0120）。
pub const SMITH_MOST: u32 = 3;

/// 木匠的一份活是多少克木材（JOB-0120）。
pub const CARPENTER_LOT_GRAMS: i64 = 500;

/// 木匠最多几个名额（JOB-0120）。
pub const CARPENTER_MOST: u32 = 3;

/// 一堆原料要几个人才干得完。
///
/// 库存为零就是零个人；有一份活就至少一个人；每多 `lot` 克加一个，最多 `most` 个。
fn hands_for(grams: i64, lot: i64, most: u32) -> u32 {
    if grams <= 0 || lot <= 0 {
        return 0;
    }
    let scaled = grams / lot;
    let capped = u32::try_from(scaled).unwrap_or(u32::MAX).min(most);
    capped.saturating_add(1)
}

/// 按本地实况把 `count` 个人切成一份分工表。
///
/// 权重表是固定的、顺序是固定的、取整方式是「第 i 个人落在总权重的第 i/count 段」，
/// 所以没有任何随机来源。
#[must_use]
pub fn plan_trades(state: &WorldState, location: EntityId, count: usize) -> Vec<Trade> {
    if count == 0 {
        return Vec::new();
    }
    let mut arable = 0_u32;
    let mut woodland = 0_u32;
    let mut mine = 0_u32;
    let mut pasture = 0_u32;
    for parcel in state
        .material
        .parcels
        .values()
        .filter(|parcel| parcel.location == location)
    {
        match parcel.kind {
            ParcelKind::ARABLE => arable = arable.saturating_add(1),
            ParcelKind::WOODLAND => woodland = woodland.saturating_add(1),
            ParcelKind::MINE => mine = mine.saturating_add(1),
            ParcelKind::PASTURE => pasture = pasture.saturating_add(1),
            _ => {}
        }
    }
    let has_site = state
        .material
        .structures
        .values()
        .any(|structure| structure.location == location && !structure.is_built());
    let stock = |good: GoodId| {
        state
            .economy
            .markets
            .get(&location)
            .and_then(|market| market.goods.get(&good))
            .map_or(0, |ledger| ledger.stock.get())
    };
    // 手艺人的人数跟着**摊子有多大**走，不跟几个固定名额走：粮仓里堆着二十吨谷子，
    // 一个磨坊工就够了的说法站不住。每一档都以「够干一份活的量」为单位，最多翻到上限。
    // 权重表本身是规则（JOB-0120）：基数、地块增量、手艺人的「一份活多少克」与名额上限
    // 都读 state.rules.occupation，默认值逐位等于写死时的那张表。
    let occ = state.rules.occupation;
    let weights: [(Trade, u32); 10] = [
        (Trade::FARMER, occ.farmer_base.saturating_add(arable)),
        (
            Trade::HERDER,
            if pasture > 0 {
                occ.herder_base.saturating_add(pasture)
            } else {
                0
            },
        ),
        (
            Trade::FORESTER,
            if woodland > 0 {
                occ.forester_base.saturating_add(woodland)
            } else {
                0
            },
        ),
        (
            Trade::MINER,
            if mine > 0 {
                occ.miner_base.saturating_add(mine)
            } else {
                0
            },
        ),
        (Trade::BUILDER, if has_site { occ.builder_base } else { 0 }),
        (
            Trade::MILLER,
            hands_for(stock(GoodId::GRAIN), occ.miller.lot_grams, occ.miller.most),
        ),
        (
            Trade::BAKER,
            hands_for(stock(GoodId::MEAL), occ.baker.lot_grams, occ.baker.most),
        ),
        (
            Trade::WEAVER,
            hands_for(stock(GoodId::WOOL), occ.weaver.lot_grams, occ.weaver.most),
        ),
        (
            Trade::SMITH,
            hands_for(stock(GoodId::ORE), occ.smith.lot_grams, occ.smith.most),
        ),
        (
            Trade::CARPENTER,
            hands_for(
                stock(GoodId::TIMBER),
                occ.carpenter.lot_grams,
                occ.carpenter.most,
            ),
        ),
    ];
    let total: u32 = weights.iter().map(|(_, weight)| *weight).sum();
    if total == 0 {
        return vec![Trade::IDLE; count];
    }
    let mut plan = Vec::with_capacity(count);
    for index in 0..count {
        let scaled = u64::try_from(index)
            .unwrap_or(0)
            .saturating_mul(u64::from(total))
            / u64::try_from(count).unwrap_or(1);
        let target = u32::try_from(scaled).unwrap_or(u32::MAX);
        let mut walked = 0_u32;
        let mut chosen = Trade::IDLE;
        for (trade, weight) in &weights {
            if *weight == 0 {
                continue;
            }
            walked = walked.saturating_add(*weight);
            if target < walked {
                chosen = *trade;
                break;
            }
        }
        plan.push(chosen);
    }
    plan
}

/// 这个地点能住人的建筑，按 id 升序，附容量。
fn dwellings_at(state: &WorldState, location: EntityId) -> Vec<(EntityId, u32)> {
    let mut out: Vec<(EntityId, u32)> = Vec::new();
    for structure in state.material.structures.values() {
        if structure.location != location || !structure.is_built() {
            continue;
        }
        let Some(work) = state.material.catalog.work(structure.work) else {
            continue;
        };
        if work.kind != "dwelling" || work.capacity == 0 {
            continue;
        }
        // 房子旧了住的人就少：床位按完好度打折（JOB-0100）。
        let beds = crate::material::scaled_capacity(work.capacity, structure.condition_bp);
        if beds > 0 {
            out.push((structure.id, beds));
        }
    }
    out.sort_by_key(|(id, _)| *id);
    out
}

/// 这个地点能上工的建筑，按 id 升序。
fn workplaces_at(state: &WorldState, location: EntityId) -> Vec<EntityId> {
    let mut out: Vec<EntityId> = Vec::new();
    for structure in state.material.structures.values() {
        if structure.location != location || !structure.is_built() {
            continue;
        }
        let Some(work) = state.material.catalog.work(structure.work) else {
            continue;
        };
        if work.kind != "building" {
            continue;
        }
        out.push(structure.id);
    }
    out.sort_by_key(|id| *id);
    out
}

/// 找一个还有空床的建筑，占下它。
fn take_bed(
    dwellings: &[(EntityId, u32)],
    taken: &mut BTreeMap<EntityId, u32>,
) -> Option<EntityId> {
    for (id, capacity) in dwellings {
        let used = taken.get(id).copied().unwrap_or(0);
        if used < *capacity {
            let entry = taken.entry(*id).or_insert(0);
            *entry = entry.saturating_add(1);
            return Some(*id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Tick};

    use super::*;
    use crate::change::ChangeSet;
    use crate::material::{Parcel, Structure};
    use crate::state::{Being, GoodLedger, Location, Market, Physical, Region};
    use crate::system::RngScope;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn here() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state_with(beings: u128) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: [(
                    region,
                    Region {
                        id: region,
                        name: "north".to_owned(),
                        climate_code: 0,
                        food_capacity: world_domain::Grams::new(4_000),
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: [(
                    here(),
                    Location {
                        id: here(),
                        region,
                        name: "kaifeng".to_owned(),
                        food_stock: world_domain::Grams::new(2_000),
                        food_capacity: world_domain::Grams::new(2_600),
                        regen_per_tick: world_domain::Grams::new(4),
                    },
                )]
                .into_iter()
                .collect(),
            },
            ..WorldState::default()
        };
        for counter in 1..=beings {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("resident {counter}"),
                    location: here(),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::new(10_000),
                    alive: true,
                },
            );
        }
        state
    }

    fn add_parcel(state: &mut WorldState, counter: u128, kind: ParcelKind) {
        let parcel = id(EntityKind::Parcel, counter);
        state.material.parcels.insert(
            parcel,
            Parcel {
                id: parcel,
                location: here(),
                kind,
                area_bp: BasisPoints::new(2_000),
                holder: None,
                rent_bp: BasisPoints::new(500),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
    }

    fn add_structure(state: &mut WorldState, counter: u128, work: u16, progress: i32) {
        let structure = id(EntityKind::Structure, counter);
        state.material.structures.insert(
            structure,
            Structure {
                id: structure,
                location: here(),
                parcel: id(EntityKind::Parcel, 1),
                work,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::new(progress),
                built_at: if progress >= BasisPoints::HUNDRED_PERCENT.get() {
                    Some(Tick::new(1))
                } else {
                    None
                },
                stores: std::collections::BTreeMap::new(),
            },
        );
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        };
        OccupationSystem::new()
            .run(&context, &mut changes)
            .expect("the system runs");
        changes.as_slice().to_vec()
    }

    #[test]
    fn occupation_weights_and_hands_follow_the_rules() {
        // 一块牧场：农夫保底 3，牧民 2+1=3，四个人里两个下地、两个放牧。
        let mut state = state_with(4);
        add_parcel(&mut state, 1, ParcelKind::PASTURE);
        let plan = plan_trades(&state, here(), 4);
        assert_eq!(
            plan.iter().filter(|trade| **trade == Trade::HERDER).count(),
            2,
            "默认权重里牧场只值两份"
        );

        // 把牧民的基数抬到二十：同一块牧场吸走更多人。
        let mut state = state_with(4);
        add_parcel(&mut state, 1, ParcelKind::PASTURE);
        state.rules.occupation.herder_base = 20;
        let plan = plan_trades(&state, here(), 4);
        assert_eq!(
            plan.iter().filter(|trade| **trade == Trade::HERDER).count(),
            3,
            "基数抬高后牧民挤掉农夫"
        );

        // 手艺人的名额跟着「一份活多少克」与名额上限走：一千五百克谷默认两个磨坊工。
        let stocked = |most: u32, lot: i64| {
            let mut state = state_with(4);
            let mut market = Market::new(here());
            market.goods.insert(
                GoodId::GRAIN,
                GoodLedger {
                    stock: world_domain::Grams::new(1_500),
                    ..GoodLedger::default()
                },
            );
            state.economy.markets.insert(here(), market);
            state.rules.occupation.miller = crate::rules::HandsRule {
                lot_grams: lot,
                most,
            };
            plan_trades(&state, here(), 4)
                .iter()
                .filter(|trade| **trade == Trade::MILLER)
                .count()
        };
        assert_eq!(stocked(5, 500), 2, "默认一份活五百克");
        assert_eq!(stocked(1, 500), 1, "名额上限压到一，只剩一个磨坊工");
        assert_eq!(stocked(5, 1_500), 1, "一份活抬到一千五百克，也只剩一个人");
    }

    #[test]
    fn a_settlement_with_nothing_but_people_farms() {
        let state = state_with(4);
        let plan = plan_trades(&state, here(), 4);
        assert_eq!(plan, vec![Trade::FARMER; 4]);
    }

    #[test]
    fn farmland_and_woodland_show_up_as_trades() {
        let mut state = state_with(1);
        add_parcel(&mut state, 1, ParcelKind::ARABLE);
        add_parcel(&mut state, 2, ParcelKind::ARABLE);
        add_parcel(&mut state, 3, ParcelKind::WOODLAND);
        let plan = plan_trades(&state, here(), 8);
        // 农夫权重 3+2=5、林工 2+1=3，八个人按 5:3 切。
        let farmers = plan.iter().filter(|trade| **trade == Trade::FARMER).count();
        let foresters = plan
            .iter()
            .filter(|trade| **trade == Trade::FORESTER)
            .count();
        assert_eq!((farmers, foresters), (5, 3), "plan = {plan:?}");
    }

    #[test]
    fn an_unfinished_building_puts_masons_on_the_site() {
        let mut state = state_with(1);
        add_parcel(&mut state, 1, ParcelKind::URBAN);
        add_structure(&mut state, 1, 0, 0);
        let plan = plan_trades(&state, here(), 5);
        assert!(
            plan.contains(&Trade::BUILDER),
            "a site under construction must attract masons, got {plan:?}"
        );
    }

    #[test]
    fn a_village_with_no_building_has_no_masons() {
        let mut state = state_with(1);
        add_parcel(&mut state, 1, ParcelKind::URBAN);
        add_structure(&mut state, 1, 0, BasisPoints::HUNDRED_PERCENT.get());
        let plan = plan_trades(&state, here(), 5);
        assert!(!plan.contains(&Trade::BUILDER));
    }

    #[test]
    fn homes_are_handed_out_to_the_capacity_of_the_house() {
        let mut state = state_with(6);
        add_parcel(&mut state, 1, ParcelKind::URBAN);
        // 0 号作品是茅屋，容量四个人。
        add_structure(&mut state, 1, 0, BasisPoints::HUNDRED_PERCENT.get());
        let changes = run(&state);
        let housed: Vec<EntityId> = changes
            .iter()
            .filter_map(|change| match change {
                Mutation::SetBeingHome { id, home: Some(_) } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(housed.len(), 4, "a hut sleeps four, got {housed:?}");
    }

    #[test]
    fn nobody_gets_a_role_out_of_thin_air() {
        let state = state_with(0);
        assert!(run(&state).is_empty());
    }
}
