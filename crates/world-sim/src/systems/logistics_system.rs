//! 物流：有车之后，货才真的能被拉走（JOB-0104）。
//!
//! 在它有载具之前，世界里的货只在账本上动：`trade_system` 只搬粮，而且只搬「一克
//! 一克」地补到目标库存。矿石、木材、木炭从来没有离开过产地，所以冶炼链一直点不着
//! 火——不是配方写错了，是货没运到。
//!
//! 这个系统做五件事：
//!
//! 1. **造车**：一座落成的载具作品（板车、小船、飞机）派生出一辆车。车记着自己是从
//!    哪座作品造出来的，所以同一天不会造出第二辆，明天也不会重造。
//! 2. **装货**：车停在哪儿，就从那儿的账本里装「超过目标库存」的货，装到载重为止。
//! 3. **出发**：货装上车、燃料与磨损当场结算，然后记下这趟的终点与到站 tick
//!    （`DepartVehicle`）。车**还在出发地**，只是车斗里的货已经算在路上的人了。
//! 4. **到站**：到站 tick 到了，才把车挪到目的地、卸货、清空车斗（`SetVehicleArrived`
//!    与 `SetVehicleCargo`）。
//! 5. **入仓**（JOB-0110）：卸货时如果目的地有落成的粮仓、仓里还有地方，能放住的吃食
//!    先进仓，剩下的才进市场账本。在此之前 `Structure::stores` 有字段、仓容有校验，
//!    但**没有人往里搬**（docs/11 §18.3 记的「仓储只拦不搬」）。
//!
//! # 在途运输
//!
//! 车不在一个 tick 里跑完全程。出发那一笔只把「origin → destination，arrive_tick」写进
//! `Vehicle::in_transit`，位置一格不动；到站那一笔才把 `location` 挪过去。于是两头都
//! 看得见这辆车：它停在出发地，车斗里装着货，账上记着它哪天到。
//!
//! 路程按**跳数**算：同一区域内一跳，跨区域按两个区域坐标的曼哈顿距离加一跳，钳在
//! `1..=3`。一跳是一天（[`RUN_EVERY_TICKS`]），所以到站 tick 只由出发地与目的地决定，
//! 与车的遍历顺序、与别的车跑得快慢无关。
//!
//! **燃料与磨损在出发时结算**，不在到站时补结算。理由有两条：出车才烧油、才磨车，这是
//! 直觉上对的那一半；结算放在出发之后，目的地账本在货真到之前一分不动，「货晚一天到」
//! 这件事才在账上看得见。
//!
//! # 不变量
//!
//! * 一辆车同一时刻只有一段行程：在途的车不会再出发；
//! * 装货只动超过目标库存的部分，不把产地掏空；
//! * 燃料（木炭）从出发地账本扣，扣不出来就掉完好度而不是不出车；
//! * 掉完好度会让车斗变小：出发时按新完好度重算载重、把装不下的货削掉（applier 校验
//!   `SetVehicleCargo` 用的是**新的**完好度，不削就会被「载重越界」拒掉）；
//! * 一个账本一个 tick 只写一次（applier 的重复写拒绝）；
//! * 一座建筑的仓一个 tick 也只写一次：同一 tick 里两辆车卸到同一座仓，计划会先在内存
//!   里合并，最后补一笔 `SetStructureStores`；
//! * 入仓绝不超容量：写之前按「定义容量 − 已计划的存量」重算余量，理论上限就是 applier
//!   会接受的上限（两边读同一个 [`crate::material::store_capacity_in`]）。
//!
//! # 什么货能进仓
//!
//! 判据是「能吃，而且不会腐坏」（`nutrition_bp > 0 && perish_ticks == 0`）。理由有三条：
//!
//! * 能进仓的地点只有粮仓（applier 只认 `code == "granary"` 的容量），粮仓装的是放得住
//!   的吃食，不是材料棚；
//! * 腐坏只在 [`crate::systems::market_system`] 对**市场账本**记账，货一进仓就再也不会
//!   掉——把有保质期的肉、果、菜、馒头堆进仓，等于让腐坏凭空消失；
//! * 不吃的木石矿放进粮仓只是白占仓容（那是材料棚该做的事，本 job 不做）。
//!
//! 内置包里符合这条的正好是谷物与口粮两种。自定义的货只要填了营养、又不腐坏，同样会
//! 入仓——判据读的是世界目录，不是写死的 id。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::material::{
    VEHICLE_FUEL_GOOD, VEHICLE_WEAR_BP_PER_TRIP, vehicle_capacity, vehicle_fuel_for,
    vehicle_id_after,
};
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// 物流系统的系统号。
pub const SYSTEM_ID: SystemId = SystemId::new(49);

/// 一天等于二十四 tick，也是「一跳」要走的时间。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 一天跑一次。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => panic!("物流的节拍必须是正的"),
};

/// 静态描述。
///
/// 读地形、人、物质层（车与作品定义）与账本，写物质层（车的位置、货与行程）与账本。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Material,
        StateLens::Economy,
        StateLens::Meta,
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

/// 物流：把超额的货从有的地方拉到缺的地方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogisticsSystem;

impl LogisticsSystem {
    /// 造一个。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for LogisticsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        // 一、造车。
        let mut commissioned: u64 = 0;
        for structure in state.material.structures.values() {
            if !structure.is_built() {
                continue;
            }
            let Some(def) = state.material.catalog.work(structure.work) else {
                continue;
            };
            if def.kind != "vehicle" {
                continue;
            }
            if state
                .material
                .vehicles
                .values()
                .any(|vehicle| vehicle.structure == structure.id)
            {
                continue;
            }
            out.push(Mutation::CommissionVehicle {
                id: vehicle_id_after(state, commissioned),
                structure: structure.id,
                location: structure.location,
                work: structure.work,
            });
            commissioned = commissioned.saturating_add(1);
        }

        // 账本与仓的写入计划：到站与出发两段共用，最后各落一笔。
        let mut ledgers: BTreeMap<(EntityId, GoodId), GoodLedger> = BTreeMap::new();
        // 仓的写入计划：结构 id → 这一 tick 结束时仓里该有的全部存货。同一 tick 里
        // 两辆车卸到同一座仓时，第二辆会在这份计划上接着装，所以仓容不会被重复算进去，
        // 也不会为同一座仓写出两笔 SetStructureStores（applier 的 DuplicateWrite）。
        let mut granaries: BTreeMap<EntityId, BTreeMap<GoodId, Grams>> = BTreeMap::new();

        // 二、到站：到站 tick 已到的车才挪地点、卸货。
        //
        // 货在出发时就从出发地账本上扣掉了，所以这里只有「收货」那一半：能放住的先进仓，
        // 放不下的进目的地市场账本。目的地还没有账本就照旧建一本（ledger_for 处理）。
        for vehicle in state.material.vehicles.values() {
            let Some(transit) = vehicle.in_transit else {
                continue;
            };
            if transit.arrive_tick > cx.tick {
                continue;
            }
            let destination = transit.destination;
            for (good, grams) in &vehicle.cargo {
                if grams.get() <= 0 {
                    continue;
                }
                let stored =
                    stash_at_destination(state, destination, *good, grams.get(), &mut granaries);
                // 仓里放不下的部分才是市场「收到」的货：只按进市场的克数记账，免得
                // produced_last 把锁进仓的粮也算成市场上多出来的供给。
                let to_market = grams.get().saturating_sub(stored);
                if to_market <= 0 {
                    continue;
                }
                let target = ledger_for(&mut ledgers, state, destination, *good);
                target.stock = Grams::new(target.stock.get().saturating_add(to_market));
                target.produced_last =
                    Grams::new(target.produced_last.get().saturating_add(to_market));
            }
            // 车挪到目的地，车斗清空。位置由 SetVehicleArrived 从行程里取，这一笔只清货；
            // 两笔写的是不同字段（load 与 arrive），不会撞 applier 的重复写。
            out.push(Mutation::SetVehicleCargo {
                id: vehicle.id,
                location: destination,
                cargo: BTreeMap::new(),
                condition_bp: vehicle.condition_bp,
            });
            out.push(Mutation::SetVehicleArrived {
                id: vehicle.id,
                condition_bp: vehicle.condition_bp,
            });
            // 到站也是事实（JOB-0118）：payload 空，位置由事件自己从车身上读。
            //
            // R5a：到站的因就是同一辆车的那次出发，所以因果边指向本 tick 日志里该车最近
            // 一条 `material.vehicle_departed`。这是一条真正闭合的链——出发与到站都在日志里，
            // 追过去追得到实体。没有出发记录时（世界的开头就没有）保持 `None`。
            let cause =
                latest_departure_of(cx.events, vehicle.id).map(world_domain::CausedBy::Event);
            out.push(Mutation::AppendEvent {
                draft: crate::material::material_event_with_cause(
                    crate::material::EVENT_VEHICLE_ARRIVED,
                    SYSTEM_ID,
                    vehicle.id,
                    Vec::new(),
                    cause,
                )?,
            });
        }

        // 三、出发：只开场上没有行程的车。
        //
        // 上面刚发完到站单的车这一轮也不会接着出车：状态里它还在路上（in_transit 是出发
        // 那一刻的快照，本轮的变更要下一 tick 才落库），下一轮才轮到它。
        for vehicle in state.material.vehicles.values() {
            if vehicle.in_transit.is_some() {
                continue;
            }
            let Some(def) = state.material.catalog.work(vehicle.work) else {
                continue;
            };
            let capacity = vehicle_capacity(def.capacity, vehicle.condition_bp);
            if capacity <= 0 {
                continue;
            }
            // 装货：只装超过目标库存的那部分。
            let mut loaded: BTreeMap<GoodId, Grams> = BTreeMap::new();
            let mut total: i64 = 0;
            for (good, ledger) in market_goods(state, vehicle.location) {
                if total >= capacity {
                    break;
                }
                let target = state
                    .material
                    .catalog
                    .good(good)
                    .map_or(Grams::ZERO, |def| def.target_stock);
                let surplus = ledger.stock.get().saturating_sub(target.get()).max(0);
                let take = surplus.min(capacity - total);
                if take > 0 {
                    loaded.insert(good, Grams::new(take));
                    total = total.saturating_add(take);
                }
            }
            if loaded.is_empty() {
                continue;
            }
            // 燃料与磨损：出车时结算。
            //
            // 结算放在出发而不是到站，是因为出车才烧油、才磨车；副作用是目的地账本在货
            // 真到之前一分不动，「货晚一天到」才在账上看得见。
            let fuel = vehicle_fuel_for(total);
            let fuel_good = GoodId::new(VEHICLE_FUEL_GOOD);
            // 同一地点这一 tick 可能有两辆车先后出发：先走的已经从这份计划账上扣过油了，
            // 所以余量要看计划，不能只看落库的账——否则第二辆会以为「还有油」，
            // 白白多记一笔消耗，而不掉完好度。
            let fuel_left = ledgers.get(&(vehicle.location, fuel_good)).map_or_else(
                || {
                    existing_ledger(state, vehicle.location, fuel_good)
                        .stock
                        .get()
                },
                |ledger| ledger.stock.get(),
            );
            let has_fuel = fuel_left >= fuel;
            let mut condition = vehicle.condition_bp.get();
            if !has_fuel {
                condition = condition.saturating_sub(VEHICLE_WEAR_BP_PER_TRIP);
                condition = condition.clamp(0, BasisPoints::HUNDRED_PERCENT.get());
                // 掉完完好度车斗就小了。applier 校验 SetVehicleCargo 用的是**新的**完好度，
                // 不在这里削，那一笔就会被「载重越界」拒掉。削掉的部分留在出发地账本上
                // （账是削完才记的），所以货既不会凭空消失，也不会超载上路。
                let smaller = vehicle_capacity(def.capacity, BasisPoints::new(condition));
                // 削减结果就是车斗里现在剩下的货，燃料早在削之前按原载重算过了，
                // 所以这里不接返回值，只让它把 loaded 改小。
                let _ = trim_to_capacity(&mut loaded, smaller);
                if loaded.is_empty() {
                    continue;
                }
            }
            // 挑目的地：装得最多的那种货最缺的地方。
            let Some(primary) = loaded
                .iter()
                .max_by_key(|(good, grams)| (grams.get(), std::cmp::Reverse(good.code())))
                .map(|(good, _)| *good)
            else {
                continue;
            };
            let Some(destination) = best_destination(state, vehicle.location, primary, &loaded)
            else {
                continue;
            };
            // 到站 tick：跳数乘一天。跳数只由两地的区域与坐标决定。
            let hops = route_hops(state, vehicle.location, destination);
            let Some(arrive_tick) = cx
                .tick
                .checked_add(u64::from(hops).saturating_mul(u64::from(RUN_EVERY_TICKS)))
            else {
                // 时钟见底了：这一趟排不进世界的时间线，车就别走。
                continue;
            };
            // 货离手：出发地的账减、消耗记上。目的地那边等到了站才记收货。
            if has_fuel {
                let ledger = ledger_for(&mut ledgers, state, vehicle.location, fuel_good);
                ledger.stock = Grams::new(ledger.stock.get().saturating_sub(fuel));
                ledger.consumed_last = Grams::new(ledger.consumed_last.get().saturating_add(fuel));
            }
            for (good, grams) in &loaded {
                let source = ledger_for(&mut ledgers, state, vehicle.location, *good);
                source.stock = Grams::new(source.stock.get().saturating_sub(grams.get()));
                source.consumed_last =
                    Grams::new(source.consumed_last.get().saturating_add(grams.get()));
            }
            // 装车（位置仍是出发地）与上路分两笔写：ordinal 51 在前、52 在后，applier 的
            // 排序保证装货先落库，DepartVehicle 校验看到的才是装好货的那辆车。
            out.push(Mutation::SetVehicleCargo {
                id: vehicle.id,
                location: vehicle.location,
                cargo: loaded.clone(),
                condition_bp: BasisPoints::new(condition),
            });
            out.push(Mutation::DepartVehicle {
                id: vehicle.id,
                origin: vehicle.location,
                destination,
                arrive_tick,
                cargo: loaded,
            });
            // 出发也记一笔（JOB-0118）：payload 是预计到站的 tick，读侧不必再猜。
            out.push(Mutation::AppendEvent {
                draft: crate::material::material_event(
                    crate::material::EVENT_VEHICLE_DEPARTED,
                    SYSTEM_ID,
                    vehicle.id,
                    arrive_tick.get().to_le_bytes().to_vec(),
                )?,
            });
        }

        // 四、落库仓：一座仓一个 tick 只写一次，写完的仓就是这一 tick 的最终存货。
        for (id, stores) in granaries {
            let Some(structure) = state.material.structures.get(&id) else {
                continue;
            };
            let total = stores
                .values()
                .fold(0i64, |sum, grams| sum.saturating_add(grams.get()));
            // 这一笔如果超容量就是本系统算错了，applier 也会拒绝——宁可测试里当场炸。
            debug_assert!(
                total
                    <= crate::material::store_capacity_in(&state.material.catalog, structure.work),
                "入仓不能超容量：{total} > 定义容量"
            );
            if structure.stores == stores {
                continue;
            }
            out.push(Mutation::SetStructureStores { id, stores });
        }

        // 五、落库账：一个账本一个 tick 只写一次。
        for ((location, good), ledger) in ledgers {
            let before = existing_ledger(state, location, good);
            if before == ledger {
                continue;
            }
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }
        Ok(())
    }
}

/// 这段路要走几跳：同一区域内一跳，跨区域按两个区域坐标的曼哈顿距离加一跳，钳在 1..=3。
///
/// 只读 Region 的 `x`/`y`——那是世界里唯一的空间信息。地点本身没有坐标，所以要从地点
/// 找到它的区域再取坐标。查不到区域就按一跳算：宁可早到，不能让车永远在路上。
/// 本 tick 已提交事实里，某辆车最近一条出发事件的 id（R5a 的因果边）。
///
/// 只扫 `cx.events`（本 tick 早先提交的事件）：出发与到站不可能跨 tick 配对——一辆还在
/// 路上的车这一轮不会被派去别处，到站那条记录出现时，它的出发必然已经在本 tick 之前
/// 提交过，而那次提交发生在更早的 tick 里，本轮的日志看不到它。
///
/// 看清楚这一点很重要：**跨 tick 的那一段仍然是断的**，本批只把「同一 tick 内看得见的那条」
/// 接上；更早的出发要靠归档去追，那是 R5 后半（`worldctl explain` 会把找不到的一环报成缺环，
/// 不会假装接上了）。
fn latest_departure_of(
    events: &[world_domain::EventEnvelope],
    vehicle: EntityId,
) -> Option<world_domain::EventId> {
    events
        .iter()
        .rev()
        .find(|event| {
            event.kind().as_str() == crate::material::EVENT_VEHICLE_DEPARTED
                && event.subject() == vehicle
        })
        .map(|event| event.event_id().clone())
}

fn route_hops(state: &WorldState, origin: EntityId, destination: EntityId) -> u32 {
    let region_of = |place: EntityId| {
        state
            .physical
            .locations
            .get(&place)
            .map(|location| location.region)
    };
    let (Some(from), Some(to)) = (region_of(origin), region_of(destination)) else {
        return 1;
    };
    if from == to {
        return 1;
    }
    let (distance, terrain) = match (
        state.physical.regions.get(&from),
        state.physical.regions.get(&to),
    ) {
        (Some(a), Some(b)) => (
            u32::from(a.x.abs_diff(b.x)).saturating_add(u32::from(a.y.abs_diff(b.y))),
            crate::terrain::extra_hops(a, b),
        ),
        // 两边都查不到区域：按一跳算，别把车卡死。
        _ => (0, 0),
    };
    1u32.saturating_add(distance)
        .saturating_add(terrain)
        .clamp(1, 3)
}

/// 把车斗里的货削到 `capacity` 以内，返回削完的总重。
///
/// 从货号最大的那种开始削：BTreeMap 的顺序本身就是确定性的，所以「削哪一份」只由货号
/// 决定，与装车顺序、车辆遍历顺序无关。削空的种类直接从车斗里删掉——空着的货位写进
/// 变更只会让重放多出一堆噪声。
fn trim_to_capacity(loaded: &mut BTreeMap<GoodId, Grams>, capacity: i64) -> i64 {
    let mut total: i64 = loaded
        .values()
        .fold(0i64, |sum, grams| sum.saturating_add(grams.get()));
    let mut excess = total.saturating_sub(capacity);
    if excess <= 0 {
        return total;
    }
    let goods: Vec<GoodId> = loaded.keys().rev().copied().collect();
    for good in goods {
        if excess <= 0 {
            break;
        }
        let Some(grams) = loaded.get(&good).copied() else {
            continue;
        };
        let cut = grams.get().min(excess);
        let left = grams.get().saturating_sub(cut);
        if left <= 0 {
            loaded.remove(&good);
        } else {
            loaded.insert(good, Grams::new(left));
        }
        excess = excess.saturating_sub(cut);
        total = total.saturating_sub(cut);
    }
    total
}

/// 一个地点的全部账本，按货号升序。
fn market_goods(state: &WorldState, location: EntityId) -> Vec<(GoodId, GoodLedger)> {
    state
        .economy
        .markets
        .get(&location)
        .map(|market| {
            market
                .goods
                .iter()
                .map(|(good, ledger)| (*good, *ledger))
                .collect()
        })
        .unwrap_or_default()
}

/// 这批货最该去哪：目的地缺得最多的地方，按 id 升序打破平局。
fn best_destination(
    state: &WorldState,
    origin: EntityId,
    primary: GoodId,
    loaded: &BTreeMap<GoodId, Grams>,
) -> Option<EntityId> {
    let mut best: Option<(i64, EntityId)> = None;
    for (location, market) in &state.economy.markets {
        if *location == origin {
            continue;
        }
        if crate::society::population_at(state, *location) == 0 {
            continue;
        }
        let mut deficit: i64 = 0;
        for good in loaded.keys() {
            let target = state
                .material
                .catalog
                .good(*good)
                .map_or(Grams::ZERO, |def| def.target_stock)
                .get();
            let stock = market
                .goods
                .get(good)
                .map_or(0, |ledger| ledger.stock.get());
            // 最缺的那种货算双份：车是去救急的，不是去凑数的。
            let short = target.saturating_sub(stock).max(0);
            let weight = if *good == primary { 2 } else { 1 };
            deficit = deficit.saturating_add(short.saturating_mul(weight));
        }
        if deficit <= 0 {
            continue;
        }
        // 缺得多的优先；一样多时取 id 小的，保证顺序只由状态决定。
        match best {
            Some((best_score, best_id))
                if best_score > deficit || (best_score == deficit && best_id < *location) => {}
            _ => best = Some((deficit, *location)),
        }
    }
    best.map(|(_, location)| location)
}

/// 这种货能不能进粮仓：能吃，而且不会腐坏。
///
/// 判据为什么不能是「凡是货都能进仓」，见模块文档的「什么货能进仓」：仓里没有腐坏记账，
/// 有保质期的货进去就再也不掉了；不吃的货进仓只是白占粮仓的容量。这两条都让「仓容」
/// 从约束变成一个可以随手绕开的形式。
fn storable_in_granary(catalog: &crate::state::Catalog, good: GoodId) -> bool {
    catalog
        .good(good)
        .is_some_and(|def| def.nutrition_bp > BasisPoints::ZERO && def.perish_ticks == 0)
}

/// 把 `grams` 克货卸进目的地那几座仓，返回真的入仓的克数（剩下的由调用方进市场）。
///
/// 遍历 `structures` 是 BTreeMap 的 id 升序，装到放不下为止：这既是确定性，也让
/// 「一座仓装满、另一座还空着」的结果只由状态决定，与车辆遍历顺序无关。剩余容量每次
/// 都按「定义容量 − 这一 tick 已计划的存量」重算，所以同一 tick 里第二辆车卸到同一座仓
/// 时看到的是第一辆装完之后的样子。
fn stash_at_destination(
    state: &WorldState,
    location: EntityId,
    good: GoodId,
    grams: i64,
    planned: &mut BTreeMap<EntityId, BTreeMap<GoodId, Grams>>,
) -> i64 {
    if grams <= 0 || !storable_in_granary(&state.material.catalog, good) {
        return 0;
    }
    let mut left = grams;
    let mut stored: i64 = 0;
    for structure in state.material.structures.values() {
        if left <= 0 {
            break;
        }
        // 只有目的地的、已落成的建筑才有仓容；工地不能存货（applier 同样拒绝）。
        if structure.location != location || !structure.is_built() {
            continue;
        }
        let capacity = crate::material::store_capacity_in(&state.material.catalog, structure.work);
        if capacity <= 0 {
            continue;
        }
        let current = planned
            .get(&structure.id)
            .cloned()
            .unwrap_or_else(|| structure.stores.clone());
        let used = current
            .values()
            .fold(0i64, |sum, grams| sum.saturating_add(grams.get()));
        let free = capacity.saturating_sub(used);
        if free <= 0 {
            continue;
        }
        let take = left.min(free);
        let mut next = current;
        let already = next.get(&good).copied().unwrap_or(Grams::ZERO).get();
        next.insert(good, Grams::new(already.saturating_add(take)));
        planned.insert(structure.id, next);
        left = left.saturating_sub(take);
        stored = stored.saturating_add(take);
    }
    stored
}

/// 一个地点的某种货现在的账本；没有账本就给一份空的。
fn existing_ledger(state: &WorldState, location: EntityId, good: GoodId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&good))
        .copied()
        .unwrap_or_default()
}

/// 取（或建）内存里合成的那本账。
fn ledger_for<'a>(
    ledgers: &'a mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    state: &WorldState,
    location: EntityId,
    good: GoodId,
) -> &'a mut GoodLedger {
    ledgers
        .entry((location, good))
        .or_insert_with(|| existing_ledger(state, location, good))
}
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{EntityKind, Money, Tick};

    use super::*;
    use crate::material::Structure;
    use crate::state::{Being, Location, Market, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("测试用的实体 id")
    }

    fn here() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn there() -> EntityId {
        id(EntityKind::Location, 2)
    }

    fn ledger(stock: i64) -> GoodLedger {
        GoodLedger {
            stock: Grams::new(stock),
            produced_last: Grams::ZERO,
            consumed_last: Grams::ZERO,
            price: Money::ZERO,
        }
    }

    fn state_with(grain_here: i64, grain_there: i64, charcoal: i64) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let mut market_here = Market::new(here());
        market_here.goods.insert(GoodId::GRAIN, ledger(grain_here));
        if charcoal > 0 {
            market_here
                .goods
                .insert(GoodId::new(VEHICLE_FUEL_GOOD), ledger(charcoal));
        }
        let mut market_there = Market::new(there());
        market_there
            .goods
            .insert(GoodId::GRAIN, ledger(grain_there));
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::from([(
                    region,
                    Region {
                        id: region,
                        name: "here".to_owned(),
                        climate_code: 6,
                        food_capacity: Grams::new(10_000),
                        x: 0,
                        y: 0,
                    },
                )]),
                locations: BTreeMap::from([
                    (
                        here(),
                        Location {
                            id: here(),
                            region,
                            name: "here".to_owned(),
                            food_stock: Grams::new(1_000),
                            food_capacity: Grams::new(10_000),
                            regen_per_tick: Grams::new(1),
                        },
                    ),
                    (
                        there(),
                        Location {
                            id: there(),
                            region,
                            name: "there".to_owned(),
                            food_stock: Grams::new(1_000),
                            food_capacity: Grams::new(10_000),
                            regen_per_tick: Grams::new(1),
                        },
                    ),
                ]),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        state.economy.markets = BTreeMap::from([(here(), market_here), (there(), market_there)]);
        // 两地都有人：车是为人拉货的，没有人就没有需求。
        for (counter, place) in [(1u128, here()), (2u128, there())] {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("being-{counter}"),
                    location: place,
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    fn add_cart(state: &mut WorldState, condition: i32) -> EntityId {
        let structure = id(EntityKind::Structure, 1);
        state.material.structures.insert(
            structure,
            Structure {
                id: structure,
                location: here(),
                parcel: id(EntityKind::Parcel, 1),
                work: 6,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::HUNDRED_PERCENT,
                built_at: Some(Tick::ZERO),
                stores: BTreeMap::new(),
            },
        );
        let vehicle = id(EntityKind::Vehicle, 1);
        state.material.vehicles.insert(
            vehicle,
            crate::material::Vehicle {
                id: vehicle,
                structure,
                location: here(),
                work: 6,
                cargo: BTreeMap::new(),
                condition_bp: BasisPoints::new(condition),
                // 刚造出来的车停在车棚里，没有行程。
                in_transit: None,
            },
        );
        vehicle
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
        LogisticsSystem::new()
            .run(&context(state), &mut changes)
            .expect("物流系统能跑");
        changes.iter().cloned().collect()
    }

    /// 这一批变更里给某辆车的出发单：起点、终点、到站 tick 与装上车的货。
    fn departure_of(
        changes: &[Mutation],
        vehicle: EntityId,
    ) -> Option<(EntityId, EntityId, Tick, BTreeMap<GoodId, Grams>)> {
        changes.iter().find_map(|mutation| {
            if let Mutation::DepartVehicle {
                id,
                origin,
                destination,
                arrive_tick,
                cargo,
            } = mutation
                && *id == vehicle
            {
                return Some((*origin, *destination, *arrive_tick, cargo.clone()));
            }
            None
        })
    }

    /// 这一批变更里给某辆车的车斗写入：写在哪（位置）、装了什么、完好度多少。
    fn cargo_write(
        changes: &[Mutation],
        vehicle: EntityId,
    ) -> Option<(EntityId, BTreeMap<GoodId, Grams>, BasisPoints)> {
        changes.iter().find_map(|mutation| {
            if let Mutation::SetVehicleCargo {
                id,
                location,
                cargo,
                condition_bp,
            } = mutation
                && *id == vehicle
            {
                return Some((*location, cargo.clone(), *condition_bp));
            }
            None
        })
    }

    /// 这一批变更里有没有给某辆车的到站单。
    /// 这一批变更里有没有记下某种事件（JOB-0118 起物流也发事件）。
    fn event_recorded(changes: &[Mutation], kind: &str) -> bool {
        changes.iter().any(|mutation| match mutation {
            Mutation::AppendEvent { draft } => draft.kind.as_str() == kind,
            _ => false,
        })
    }

    fn has_arrived(changes: &[Mutation], vehicle: EntityId) -> bool {
        changes.iter().any(
            |mutation| matches!(mutation, Mutation::SetVehicleArrived { id, .. } if *id == vehicle),
        )
    }

    /// 把出发单落进状态：车斗装上货、记下行程，但**时钟不动**——车刚上路，还在出发地。
    fn put_on_the_road(state: &mut WorldState, changes: &[Mutation], vehicle: EntityId) {
        let (origin, destination, arrive_tick, cargo) =
            departure_of(changes, vehicle).expect("这一轮该有一笔出发");
        let cart = state
            .material
            .vehicles
            .get_mut(&vehicle)
            .expect("刚放进去的车");
        cart.cargo = cargo;
        cart.in_transit = Some(crate::material::Transit {
            origin,
            destination,
            arrive_tick,
        });
    }

    /// 把时钟推到车到站的那一刻。
    fn advance_to_arrival(state: &mut WorldState, vehicle: EntityId) {
        let arrive_tick = state
            .material
            .vehicles
            .get(&vehicle)
            .and_then(|cart| cart.in_transit)
            .map(|transit| transit.arrive_tick)
            .expect("车该在路上");
        state.meta.tick = arrive_tick;
    }

    /// 把目的地挪到很远很远的另一个区域：两地的曼哈顿距离是十格。
    fn move_there_far_away(state: &mut WorldState) {
        let far = id(EntityKind::Region, 2);
        state.physical.regions.insert(
            far,
            Region {
                id: far,
                name: "far".to_owned(),
                climate_code: 6,
                food_capacity: Grams::new(10_000),
                x: 5,
                y: 5,
            },
        );
        state
            .physical
            .locations
            .get_mut(&there())
            .expect("目的地")
            .region = far;
    }

    /// 跑完一整趟：先在出发那一轮装货上路，再把时钟推到到站，返回到站那一轮的变更。
    fn run_a_full_trip(state: &mut WorldState) -> (Vec<Mutation>, Vec<Mutation>) {
        let departure = run(state);
        for vehicle in state.material.vehicles.keys().copied().collect::<Vec<_>>() {
            if departure_of(&departure, vehicle).is_some() {
                put_on_the_road(state, &departure, vehicle);
            }
        }
        if let Some(arrive_tick) = state
            .material
            .vehicles
            .values()
            .filter_map(|cart| cart.in_transit)
            .map(|transit| transit.arrive_tick)
            .max()
        {
            state.meta.tick = arrive_tick;
        }
        let arrival = run(state);
        (departure, arrival)
    }

    #[test]
    fn a_built_cart_is_commissioned_once() {
        let mut state = state_with(2_000, 0, 0);
        let structure = id(EntityKind::Structure, 1);
        state.material.structures.insert(
            structure,
            Structure {
                id: structure,
                location: here(),
                parcel: id(EntityKind::Parcel, 1),
                work: 6,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::HUNDRED_PERCENT,
                built_at: Some(Tick::ZERO),
                stores: BTreeMap::new(),
            },
        );
        let changes = run(&state);
        let commissioned: Vec<_> = changes
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::CommissionVehicle { .. }))
            .collect();
        assert_eq!(commissioned.len(), 1, "一座落成的板车棚只该派出一辆车");
        let Mutation::CommissionVehicle {
            structure: from, ..
        } = commissioned[0]
        else {
            unreachable!()
        };
        assert_eq!(*from, structure);

        // 车已经在场时不再造第二辆。
        add_cart(&mut state, 10_000);
        let again = run(&state);
        assert!(
            !again
                .iter()
                .any(|mutation| matches!(mutation, Mutation::CommissionVehicle { .. }))
        );
    }

    /// 装货与上路在同一轮：产地账上少两百克、车斗里多两百克，但目的地账本一分不动
    /// ——货还在路上，到站那一轮才收货（语义变化：以前一个 tick 内全程写完）。
    #[test]
    fn a_cart_carries_the_surplus_to_the_hungriest_place() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);

        let (origin, destination, _, cargo) =
            departure_of(&changes, vehicle).expect("该有一笔出发");
        assert_eq!(origin, here());
        assert_eq!(destination, there(), "车该往缺粮的那一地跑");
        assert_eq!(
            cargo.get(&GoodId::GRAIN).map(|grams| grams.get()),
            Some(200)
        );
        // 板车载重两百克：产地只剩一千八百克，目的地还没收到。
        assert_eq!(market_stock(&changes, here(), GoodId::GRAIN), Some(1_800));
        assert_eq!(
            market_stock(&changes, there(), GoodId::GRAIN),
            None,
            "货还在路上：到站之前目的地账本一分不动"
        );

        // 到站那一轮才收货。
        put_on_the_road(&mut state, &changes, vehicle);
        advance_to_arrival(&mut state, vehicle);
        let arrived = run(&state);
        assert_eq!(market_stock(&arrived, there(), GoodId::GRAIN), Some(200));
    }

    /// 出发只是「记下行程」：车还停在出发地，位置一格没动。
    #[test]
    fn a_departure_leaves_the_cart_where_it_was() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);

        let (origin, destination, arrive_tick, _) =
            departure_of(&changes, vehicle).expect("该有一笔出发");
        assert_eq!(origin, here(), "车从它停的地方出发");
        assert_eq!(destination, there());
        assert_eq!(arrive_tick, Tick::new(24), "同一区域一跳，一天到");

        let (location, cargo, condition) = cargo_write(&changes, vehicle).expect("装车那一笔");
        assert_eq!(
            location,
            here(),
            "地点还是出发地：位置要等 SetVehicleArrived 才挪"
        );
        assert_eq!(
            cargo.get(&GoodId::GRAIN).map(|grams| grams.get()),
            Some(200)
        );
        assert_eq!(condition.get(), 10_000, "有料烧料，车不掉完好度");
        assert!(!has_arrived(&changes, vehicle), "出发那一轮不该同时到站");
        assert!(
            event_recorded(&changes, crate::material::EVENT_VEHICLE_DEPARTED),
            "上路要记一笔（JOB-0118）"
        );
        assert_eq!(
            market_stock(&changes, there(), GoodId::GRAIN),
            None,
            "货还在路上"
        );
    }

    /// 到站 tick 没到，车一动不动；到了才挪地点、清车斗、记账。
    #[test]
    fn a_cart_moves_only_when_it_arrives() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);
        put_on_the_road(&mut state, &changes, vehicle);

        // 还差一天：什么也不该发生。
        state.meta.tick = Tick::new(23);
        let early = run(&state);
        assert!(!has_arrived(&early, vehicle), "到站 tick 没到就不能到");
        assert!(
            cargo_write(&early, vehicle).is_none(),
            "在途的车不该再被写货位"
        );
        assert_eq!(market_stock(&early, there(), GoodId::GRAIN), None);

        // 到了：地点挪到目的地，车斗清空。
        advance_to_arrival(&mut state, vehicle);
        let arrived = run(&state);
        assert!(has_arrived(&arrived, vehicle), "到站 tick 到了就该到站");
        let (location, cargo, _) = cargo_write(&arrived, vehicle).expect("到站要清车斗");
        assert_eq!(location, there(), "SetVehicleCargo 把位置挪到目的地");
        assert!(cargo.is_empty(), "卸完货车斗是空的");
        assert_eq!(market_stock(&arrived, there(), GoodId::GRAIN), Some(200));
        assert!(
            event_recorded(&arrived, crate::material::EVENT_VEHICLE_ARRIVED),
            "到站要记一笔（JOB-0118）"
        );
    }

    /// 跨区域按两个区域坐标的曼哈顿距离加一跳，钳在三跳以内：远的那一地要三天。
    #[test]
    fn a_far_region_takes_longer_to_reach() {
        let mut near = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut near, 10_000);
        let changes = run(&near);
        let (_, destination, arrive_tick, _) =
            departure_of(&changes, vehicle).expect("该有一笔出发");
        assert_eq!(destination, there());
        assert_eq!(arrive_tick, Tick::new(24), "同一区域一跳");

        let mut far = state_with(2_000, 0, 100);
        move_there_far_away(&mut far);
        let vehicle = add_cart(&mut far, 10_000);
        let changes = run(&far);
        let (_, destination, arrive_tick, _) =
            departure_of(&changes, vehicle).expect("该有一笔出发");
        assert_eq!(destination, there(), "远的那一地一样是最缺的");
        assert_eq!(
            arrive_tick,
            Tick::new(72),
            "曼哈顿距离十格，钳到三跳；三跳三天"
        );
    }

    /// 同一气候、同一曼哈顿距离，高地目的地要多走一跳。
    #[test]
    fn a_highland_destination_adds_a_hop_to_a_one_step_crossing() {
        let mut state = state_with(2_000, 0, 100);
        let near = id(EntityKind::Region, 2);
        state.physical.regions.insert(
            near,
            Region {
                id: near,
                name: "near".to_owned(),
                climate_code: 6,
                food_capacity: Grams::new(10_000),
                x: 1,
                y: 0,
            },
        );
        state
            .physical
            .locations
            .get_mut(&there())
            .expect("目的地")
            .region = near;
        assert_eq!(
            route_hops(&state, here(), there()),
            2,
            "同气候低地：1 + 曼哈顿 1 + 地形 0"
        );

        state.physical.regions.get_mut(&near).expect("新区域").y = 2;
        assert_eq!(
            route_hops(&state, here(), there()),
            3,
            "同气候高地：0 → 312 米，多一跳"
        );
    }

    /// 一辆车同一时刻只有一段行程：在路上的车不会再次出发。
    #[test]
    fn a_cart_on_the_road_does_not_depart_again() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);
        put_on_the_road(&mut state, &changes, vehicle);

        // 时钟不动再跑一轮：车还在路上，既不出车也不再装货。
        let again = run(&state);
        assert!(
            departure_of(&again, vehicle).is_none(),
            "在路上的车不能再出发"
        );
        assert!(cargo_write(&again, vehicle).is_none(), "车斗也不该被改写");
        assert!(!has_arrived(&again, vehicle), "到站 tick 还没到");
    }

    /// 燃料在出发时结算：拉两百克烧四克炭。
    #[test]
    fn a_trip_burns_charcoal_when_there_is_some() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);
        // 拉两百克烧四克炭。
        assert_eq!(
            market_stock(&changes, here(), GoodId::new(VEHICLE_FUEL_GOOD)),
            Some(96)
        );
        // 有料烧料的车不掉完好度。
        let (_, _, condition) = cargo_write(&changes, vehicle).expect("装车那一笔");
        assert_eq!(condition.get(), 10_000);
    }

    /// 一趟路只烧一次燃料：出发时烧，到站那一轮不再烧。
    #[test]
    fn a_trip_burns_charcoal_once() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);
        let fuel = GoodId::new(VEHICLE_FUEL_GOOD);
        assert_eq!(market_stock(&changes, here(), fuel), Some(96));

        put_on_the_road(&mut state, &changes, vehicle);
        // 还在路上：不该再烧一次。
        let on_the_road = run(&state);
        assert_eq!(
            market_stock(&on_the_road, here(), fuel),
            None,
            "路上的车不再烧油"
        );

        advance_to_arrival(&mut state, vehicle);
        let arrived = run(&state);
        assert_eq!(
            market_stock(&arrived, here(), fuel),
            None,
            "到站不补结算燃料：烧油是出发那一刻的事"
        );
    }

    /// 没料的车掉完好度；掉完车斗跟着小，装不下的货留在产地（语义变化：以前车斗不会
    /// 因为掉完好度而变小，现在出发前要按新完好度重算载重，否则 applier 会拒收）。
    #[test]
    fn a_cart_without_fuel_loses_condition() {
        let mut state = state_with(2_000, 0, 0);
        let vehicle = add_cart(&mut state, 10_000);
        let changes = run(&state);
        let (location, cargo, condition) = cargo_write(&changes, vehicle).expect("装车那一笔");
        assert_eq!(location, here());
        assert_eq!(condition.get(), 9_500, "没烧料的车跑一趟掉百分之五");
        // 载重从两百克降到一百九十克，剩下的十克留在产地账本上。
        assert_eq!(
            cargo.get(&GoodId::GRAIN).map(|grams| grams.get()),
            Some(190)
        );
        assert_eq!(market_stock(&changes, here(), GoodId::GRAIN), Some(1_810));
    }

    /// 半好的板车载重一百克（到站那一轮才在目的地账上看得见）。
    #[test]
    fn a_worn_cart_carries_less() {
        let mut state = state_with(2_000, 0, 100);
        let vehicle = add_cart(&mut state, 5_000);
        let (departure, arrival) = run_a_full_trip(&mut state);
        assert_eq!(
            departure_of(&departure, vehicle)
                .expect("该有一笔出发")
                .3
                .get(&GoodId::GRAIN)
                .map(|grams| grams.get()),
            Some(100)
        );
        let shipped: i64 = arrival
            .iter()
            .filter_map(|mutation| {
                if let Mutation::SetGoodStock {
                    location,
                    good,
                    produced_last,
                    ..
                } = mutation
                    && *good == GoodId::GRAIN
                    && *location == there()
                {
                    return Some(produced_last.get());
                }
                None
            })
            .sum();
        assert_eq!(shipped, 100);
    }

    #[test]
    fn an_empty_surplus_makes_no_trip() {
        let mut state = state_with(600, 0, 100);
        add_cart(&mut state, 10_000);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::DepartVehicle { .. }))
        );
    }

    /// 在指定地点插一座已落成的粮仓（作品 2）。counter 用 10 以上，别和脚手架里的
    /// 板车棚（结构 1、地块 1）撞车。
    fn add_granary(state: &mut WorldState, counter: u128, place: EntityId) -> EntityId {
        let granary = id(EntityKind::Structure, counter);
        state.material.structures.insert(
            granary,
            Structure {
                id: granary,
                location: place,
                parcel: id(EntityKind::Parcel, counter),
                work: 2,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::HUNDRED_PERCENT,
                built_at: Some(Tick::ZERO),
                stores: BTreeMap::new(),
            },
        );
        granary
    }

    /// 这一批变更里写给某座仓的全部存货快照。长度大于一就说明同一 tick 写了两次。
    fn stores_written(changes: &[Mutation], structure: EntityId) -> Vec<BTreeMap<GoodId, Grams>> {
        changes
            .iter()
            .filter_map(|mutation| {
                if let Mutation::SetStructureStores { id, stores } = mutation
                    && *id == structure
                {
                    return Some(stores.clone());
                }
                None
            })
            .collect()
    }

    /// 某一地某种货最终落在市场账本上的存量（没有这笔变更就是 None）。
    fn market_stock(changes: &[Mutation], place: EntityId, good: GoodId) -> Option<i64> {
        changes.iter().find_map(|mutation| {
            if let Mutation::SetGoodStock {
                location,
                good: shipped,
                stock,
                ..
            } = mutation
                && *location == place
                && *shipped == good
            {
                return Some(stock.get());
            }
            None
        })
    }

    /// 车把粮卸进粮仓：仓里收到两百克，市场账本一分不涨——否则等于凭空多出一份供给。
    #[test]
    fn a_cart_puts_grain_into_the_granary() {
        let mut state = state_with(2_000, 0, 100);
        add_cart(&mut state, 10_000);
        let granary = add_granary(&mut state, 10, there());
        let (departure, arrival) = run_a_full_trip(&mut state);

        assert_eq!(
            market_stock(&departure, here(), GoodId::GRAIN),
            Some(1_800),
            "装车时产地账上少两百克"
        );
        let writes = stores_written(&arrival, granary);
        assert_eq!(writes.len(), 1, "同一座仓一个 tick 只写一次");
        assert_eq!(
            writes[0].get(&GoodId::GRAIN).map(|grams| grams.get()),
            Some(200),
            "板车拉的两百克粮先入仓"
        );
        assert_eq!(
            market_stock(&arrival, there(), GoodId::GRAIN),
            None,
            "仓里放得下的粮不该再记进市场账本，否则等于凭空多出一份供给"
        );
    }

    /// 仓快满了：先把仓补到容量上限，放不下的多余额才进市场账本。
    #[test]
    fn grain_beyond_the_granary_goes_to_the_market() {
        let mut state = state_with(2_000, 0, 100);
        add_cart(&mut state, 10_000);
        let granary = add_granary(&mut state, 10, there());
        state
            .material
            .structures
            .get_mut(&granary)
            .expect("刚插进去的仓")
            .stores
            .insert(GoodId::GRAIN, Grams::new(1_950));
        let (_, arrival) = run_a_full_trip(&mut state);

        let writes = stores_written(&arrival, granary);
        assert_eq!(writes.len(), 1);
        assert_eq!(
            writes[0].get(&GoodId::GRAIN).map(|grams| grams.get()),
            Some(2_000),
            "仓只收到剩下的五十克，装到容量上限为止"
        );
        assert_eq!(
            market_stock(&arrival, there(), GoodId::GRAIN),
            Some(150),
            "放不进仓的一百五十克才进市场"
        );
    }

    /// 目的地没有粮仓时，货全部进目的地市场账本。
    #[test]
    fn without_a_granary_the_market_gets_everything() {
        let mut state = state_with(2_000, 0, 100);
        add_cart(&mut state, 10_000);
        let (_, arrival) = run_a_full_trip(&mut state);

        assert!(
            !arrival
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetStructureStores { .. })),
            "没有仓就一笔仓的写入都不该有"
        );
        assert_eq!(
            market_stock(&arrival, there(), GoodId::GRAIN),
            Some(200),
            "整车货都进市场账本"
        );
    }

    /// 同一 tick 两辆车卸进同一座仓：合并成一笔写入，不触发 applier 的重复写拒绝。
    #[test]
    fn two_carts_in_one_tick_write_the_granary_once() {
        let mut state = state_with(2_000, 0, 100);
        let first = add_cart(&mut state, 10_000);
        let template = state
            .material
            .vehicles
            .get(&first)
            .cloned()
            .expect("刚插进去的板车");
        let second = id(EntityKind::Vehicle, 2);
        state.material.vehicles.insert(
            second,
            crate::material::Vehicle {
                id: second,
                ..template
            },
        );
        let granary = add_granary(&mut state, 10, there());
        let (_, arrival) = run_a_full_trip(&mut state);

        let writes = stores_written(&arrival, granary);
        assert_eq!(
            writes.len(),
            1,
            "两辆车卸进同一座仓，也只该有一笔写入（applier 会拒重复写）"
        );
        assert_eq!(
            writes[0].get(&GoodId::GRAIN).map(|grams| grams.get()),
            Some(400),
            "两辆车的两百克在仓里合并成四百克"
        );
    }

    /// 没落成的粮仓（工地）不能存货，货照旧走市场账本。
    #[test]
    fn a_building_site_stores_nothing() {
        let mut state = state_with(2_000, 0, 100);
        add_cart(&mut state, 10_000);
        let granary = add_granary(&mut state, 10, there());
        state
            .material
            .structures
            .get_mut(&granary)
            .expect("刚插进去的仓")
            .progress_bp = BasisPoints::new(5_000);
        let (_, arrival) = run_a_full_trip(&mut state);

        assert!(
            stores_written(&arrival, granary).is_empty(),
            "没落成的粮仓不能存货：applier 会以 progress_bp 拒绝"
        );
        assert_eq!(market_stock(&arrival, there(), GoodId::GRAIN), Some(200));
    }

    /// 有保质期的吃食不进仓：仓里没有腐坏记账，进去了就再也掉不了。
    #[test]
    fn perishable_goods_never_enter_the_granary() {
        let mut state = state_with(600, 0, 100);
        state
            .economy
            .markets
            .get_mut(&here())
            .expect("产地的市场")
            .goods
            .insert(GoodId::BREAD, ledger(3_000));
        add_cart(&mut state, 10_000);
        let granary = add_granary(&mut state, 10, there());
        let (_, arrival) = run_a_full_trip(&mut state);

        assert!(
            stores_written(&arrival, granary).is_empty(),
            "馒头有保质期：仓里没有腐坏记账，放进去就再也掉不了"
        );
        assert_eq!(
            market_stock(&arrival, there(), GoodId::BREAD),
            Some(200),
            "放不住的吃食还是走市场账本"
        );
    }
}
