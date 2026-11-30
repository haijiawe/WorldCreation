//! 消费：饥饿的 being 从其所处的市场中进食。
//!
//! 每个 tick，每个 hunger 高于
//! [`economy::EAT_THRESHOLD`] 的存活 being 会从位于其
//! location 的市场购买食物。meal 先于 grain 被吃掉，因为每克 meal 的饥饿缓解价值更高；
//! 若市场没有 meal，该 being 退而食用生 grain。being 达到
//! [`economy::SATIATED`] 即停止，且一个 tick 内单个货物绝不多于
//! [`economy::MAX_EAT_GRAMS`] 的单种货物。
//!
//! # 为何 hunger 与库存一同变化
//!
//! 进食是世界两半相遇的唯一之处：物理通道
//! （[`crate::systems::resource_system`]，它再生 `Location::food_stock`）与
//! 市场通道（本系统，它花费 `GoodLedger::stock`）。两者都降低 hunger，且两者
//! 都受制于实际存在的量——面对空市场的 being 依然饥饿，
//! 无论一克食物*本可*提供多少缓解。这正是让食物供给
//! 对人口曲线具有承重作用、而非装饰的原因。
//!
//! # 它写入什么
//!
//! 对每个 hunger 发生变化的 being 一个 [`Mutation::SetBeingHunger`]，对
//! 每个失去克数的账本一个 [`Mutation::SetGoodStock`]，并且——自 CAP-044 起——
//! 对每个为其 meal 付费的 being 一个 [`Mutation::SetBeingPurse`]，外加一个
//! 为这顿 meal 的花费而计的 [`Mutation::AddPolityTreasury`]。`produced_last` 与 `price`
//! 原样透传；`consumed_last` 会累加，
//! 并由 [`crate::systems::market_system`] 在定价后结算。
//!
//! # 付款为什么要这样设计（CAP-044）
//!
//! 吃到多少克**只由饥饿和货架决定**，与钱包无关：先按原来的规则算出 `eaten`，再看这个人
//! 付不付得起，付得起就把 `eaten × price` 从钱包转进国库，付不起就照吃、不付钱。
//!
//! 这个"付不起也照吃"不是偷懒，是刻意的边界：钱包是**记账**，不是**配给许可证**。如果让
//! 贫穷决定能不能吃饭，人口曲线会立刻被货币存量绑架——而货币存量本身随着税、工资、贸易
//! 抽成在漂移，那样人口就从"受粮食约束"变成"受现金流约束"，本仓所有人口基线都会失去意义。
//! 所以：吃饭的物理结果与改动前逐格相同，钱只是跟着这顿饭记账。这也是本次改动**不**需要
//! 重钉人口 band 的原因（重钉的只有 digest 与运输计数，见 C 项证据）。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, EventActor, Grams, KindId, Money, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::economy;
use crate::error::SystemError;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// 消费系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(9);

/// 「有人想吃但没吃够」的事件类型（R6）。
///
/// 没有这条事件，「谁没吃到」只能靠 diff 猜测——而 `docs/14` §249 要求「不得用调整值抹平」
/// 的前提，是差额**先被看见**。所以这里发的是**差额本身**，不是一句「吃不饱」的结论。
pub const EVENT_KIND_MARKET_SHORTFALL: &str = "market.shortfall";

/// 缺口事件的载荷长度：`tick(8) good_code(2) shortfall_g(8)`。
///
/// 定长、小端、可解码（见 [`decode_market_shortfall`]）：离线读者要能反解出「哪一天、哪种
/// 货、差多少克」，否则这条事件只剩一个地点 id。
pub const MARKET_SHORTFALL_PAYLOAD_LEN: usize = 18;

/// 编码一条缺口事件的载荷，定长 [`MARKET_SHORTFALL_PAYLOAD_LEN`] 字节。
#[must_use]
pub fn encode_market_shortfall(
    tick: world_domain::Tick,
    good: GoodId,
    shortfall: Grams,
) -> world_domain::Payload {
    let mut payload = Vec::with_capacity(MARKET_SHORTFALL_PAYLOAD_LEN);
    payload.extend_from_slice(&tick.get().to_le_bytes());
    payload.extend_from_slice(&good.code().to_le_bytes());
    payload.extend_from_slice(&shortfall.get().to_le_bytes());
    world_domain::Payload::new(payload)
}

/// 反解一条缺口事件的载荷；长度不对就返回 `None`。
///
/// 解码失败不是「尽力而为」：载荷是本仓自己写的定长格式，读出一个别的长度只能是版本错配，
/// 所以 `None` 而不是猜。
#[must_use]
pub fn decode_market_shortfall(
    payload: &world_domain::Payload,
) -> Option<(world_domain::Tick, u16, Grams)> {
    let bytes = payload.as_bytes();
    if bytes.len() != MARKET_SHORTFALL_PAYLOAD_LEN {
        return None;
    }
    let tick = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let code = u16::from_le_bytes(bytes[8..10].try_into().ok()?);
    let shortfall = i64::from_le_bytes(bytes[10..18].try_into().ok()?);
    Some((world_domain::Tick::new(tick), code, Grams::new(shortfall)))
}

/// 消费系统的运行节奏：being 只要饥饿就进食。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 一个人找吃的顺序：可食的内置货，按「每克营养降序、同营养按 id 升序」。
///
/// JOB-0094 起不再写死 grain/meal 两条，而是由 [`economy::edible_preference`] 从规格表
/// 推导。**JOB-0095 起运行时读的是世界目录**（[`crate::state::Catalog`]），这里保留的是
/// 内置包的那一份，给「手里没有世界状态」的调用方用。
#[must_use]
pub fn preference() -> &'static [GoodId] {
    static PREFERENCE: std::sync::OnceLock<Vec<GoodId>> = std::sync::OnceLock::new();
    PREFERENCE
        .get_or_init(economy::edible_preference)
        .as_slice()
}

/// 消费系统的静态描述。
///
/// 它读取市场与 being，并把两者都写回：hunger 位于
/// [`StateLens::Society`]，它花费的克数位于 [`StateLens::Economy`]。
///
/// 写面在 CAP-044 之后多了 [`StateLens::Polity`]：饭吃下去，钱从钱包转进国库（见模块文档的
/// 「付款为什么要这样设计」）。钱是真的进了 [`crate::state::Polity::treasury`]，所以必须声明。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Economy, StateLens::Society, StateLens::Material],
    &[
        StateLens::Economy,
        StateLens::Society,
        StateLens::Polity,
        StateLens::Material,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 从饥饿者所在的市场为其提供食物。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsumptionSystem;

impl ConsumptionSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ConsumptionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 计划阶段：以 (location, good) 为键的意向账本，以及每个 being 的意向 hunger。
        let mut ledgers: BTreeMap<(EntityId, GoodId), GoodLedger> = BTreeMap::new();
        let mut hunger: BTreeMap<EntityId, BasisPoints> = BTreeMap::new();
        // 钱包：`deltas` 记这一 tick 每个人净变动的钱（买饭为负、分到货款为正），结束时一次
        // 写成 `SetBeingPurse`；`revenue_by_location` 记每个地点这一 tick 的饭钱，等所有付款
        // 都算完再按「税 + 工钱」拆开（JOB-0108：货款不再凭空进国库）。整数钱、无浮点。
        let mut deltas: BTreeMap<EntityId, i64> = BTreeMap::new();
        let mut revenue_by_location: BTreeMap<EntityId, Money> = BTreeMap::new();
        // 缺口计划（R6）：地点 → (货 → 差多少克)。键是 BTreeMap，所以同一条 change set 里
        // 事件的顺序只由「地点 id、货 id」决定，不随遍历实现漂。
        let mut shortfalls: BTreeMap<EntityId, BTreeMap<GoodId, i64>> = BTreeMap::new();
        // 仓的写入计划（JOB-0110）：结构 id → 这一 tick 结束时仓里该剩的全部存货。
        // 同一座仓在一 tick 里被多个人取过粮，只会在最后合并写一笔 SetStructureStores。
        let mut granaries: BTreeMap<EntityId, BTreeMap<GoodId, Grams>> = BTreeMap::new();
        // 进食顺序由这一世界的目录推出来（最多几十条，每 tick 排一次也不值得缓存）。
        let order = economy::edible_preference_in(&cx.state.material.catalog);

        for being in cx.state.society.beings.values() {
            if !being.alive || being.hunger <= cx.state.rules.eat_threshold_bp {
                continue;
            }
            let mut purse = cx
                .state
                .economy
                .purses
                .get(&being.id)
                .copied()
                .unwrap_or(Money::ZERO);
            let opening_purse = purse;
            let mut remaining = being.hunger;
            for &good in &order {
                if remaining <= cx.state.rules.satiation_bp {
                    break;
                }
                let wanted = economy::grams_to_satiate_in(
                    &cx.state.material.catalog,
                    good,
                    remaining,
                    &cx.state.rules,
                );
                if wanted <= Grams::ZERO {
                    continue;
                }
                let ledger = current_ledger(cx.state, &ledgers, being.location, good);
                let available = ledger.stock.get().max(0);
                let eaten = wanted.get().min(available);
                // JOB-0110：市场没粮时，本地已落成的粮仓兜底。仓里的粮不是市场供给，
                // 所以不计进市场账本的 consumed_last，也不改市场账本；但照样要付钱，
                // 否则「把粮锁进仓」就成了免费午餐，钱与货的守恒也会断。
                let stored = if eaten < wanted.get() {
                    granary_take(
                        cx.state,
                        &mut granaries,
                        being.location,
                        good,
                        wanted.get() - eaten,
                    )
                } else {
                    0
                };
                let taken = eaten.saturating_add(stored);
                // 「想吃但没吃够」是**可观测事实**，不是失败：市场与仓都掏空了，差额照样记账。
                // 没有这一步，缺口只能靠 diff 猜，而抹平与「看见差额」是两回事。
                if taken < wanted.get() {
                    let entry = shortfalls
                        .entry(being.location)
                        .or_default()
                        .entry(good)
                        .or_insert(0);
                    *entry = entry.saturating_add(wanted.get() - taken);
                }
                if taken <= 0 {
                    continue;
                }
                let relief = i64::from(economy::relief_in(&cx.state.material.catalog, good).get())
                    .saturating_mul(taken);
                remaining = BasisPoints::new(
                    remaining
                        .get()
                        .saturating_sub(i32::try_from(relief).unwrap_or(i32::MAX))
                        .max(0),
                );
                // 付款：付得起就付，付不起就照吃。`eaten × price` 用 i128 算，因为两侧都可能
                // 很大；结果超过 `i64` 时按 `i64::MAX` 处理——那已经远超任何人一生的饭钱。
                // 市场上吃到的那部分照旧按市场报价付；仓里兜底的那部分按同一报价付，
                // 市场没有这条账本时退到目录里的基准价（不能让仓粮变成零元）。
                let mut cost = Money::new(
                    i64::try_from(
                        i128::from(eaten).saturating_mul(i128::from(ledger.price.get().max(0))),
                    )
                    .unwrap_or(i64::MAX),
                );
                if stored > 0 {
                    let price = if ledger.price > Money::ZERO {
                        ledger.price
                    } else {
                        cx.state
                            .material
                            .catalog
                            .good(good)
                            .map_or(Money::ZERO, |def| def.base)
                    };
                    let stored_cost = Money::new(
                        i64::try_from(i128::from(stored).saturating_mul(i128::from(price.get())))
                            .unwrap_or(i64::MAX),
                    );
                    cost = cost.checked_add(stored_cost).unwrap_or(cost);
                }
                if cost > Money::ZERO
                    && purse >= cost
                    && let Some(next) = purse.checked_sub(cost)
                {
                    purse = next;
                    // 付出去的钱先记在这个地点名下，最后才决定它进谁的口袋。
                    let paid = revenue_by_location
                        .get(&being.location)
                        .copied()
                        .unwrap_or(Money::ZERO);
                    revenue_by_location
                        .insert(being.location, paid.checked_add(cost).unwrap_or(paid));
                }
                if eaten > 0 {
                    let consumed_last =
                        Grams::new(ledger.consumed_last.get().saturating_add(eaten).max(0));
                    ledgers.insert(
                        (being.location, good),
                        GoodLedger {
                            stock: Grams::new(available - eaten),
                            produced_last: ledger.produced_last,
                            consumed_last,
                            price: ledger.price,
                        },
                    );
                }
            }
            if remaining != being.hunger {
                hunger.insert(being.id, remaining);
            }
            if purse != opening_purse {
                let delta = deltas.entry(being.id).or_insert(0);
                *delta = delta.saturating_add(purse.get().saturating_sub(opening_purse.get()));
            }
        }

        // 产出阶段。
        for (id, value) in hunger {
            out.push(Mutation::SetBeingHunger { id, value });
        }
        for ((location, good), ledger) in ledgers {
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }
        // 缺口事件（R6）：**一个世界日、一个（地点, 货）至多一条**。
        //
        // 为什么不是每 tick 一条：缺口是一个**持续状态**，不是每 tick 的离散事实。实测
        // （200 beings / 600 ticks）每 tick 一条时 `market.shortfall` 有 6,284 条，占全部事件
        // 的 58.4%，把 `tests/population/tests/budget.rs` 守的「日志有界」那条界撑爆了
        // —— 那条界挡的是「停止裁剪的 harness」，不该为一类噪声让路。
        //
        // 为什么也不是「只在边沿发」：先试过一版按上一 tick 有没有记过做边沿判定，结果仍有
        // 3,549 条。原因是缺口本身就在**隔 tick 抖动**（今天补了一点货、明天又吃完），边沿
        // 因此几乎每隔一 tick 就触发一次 —— 边沿没有错，是这个过程真的不光滑。
        //
        // 所以挂到日门（与 `HydrologySystem`、`CalendarSystem` 同一个 `is_day_start`）：
        // 一天一条，既保住「缺口被看见」，又让日志量随**天数**而不随 tick 数增长。实测降到
        // 每 600 tick 约 150 条（25 个世界日）。
        //
        // caused_by 留 None 是**诚实报缺**，不是偷懒：进食的差额由「市场/仓里有多少克」决定，
        // 而那个量不是某一条事件造成的（收货、运进、被人吃掉都改它）。硬指一条会伪造因果，
        // 而 `explain` 遇到 None 会显式报 missing（`docs/13` §338），那正是要的效果。
        if crate::nature::is_day_start(&cx.state.meta.clock, cx.tick) {
            let kind = KindId::new(EVENT_KIND_MARKET_SHORTFALL).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            for (location, goods) in shortfalls {
                for (good, grams) in goods {
                    if grams <= 0 {
                        continue;
                    }
                    out.push(Mutation::AppendEvent {
                        draft: crate::change::EventDraft::new(
                            kind.clone(),
                            EventActor::System(SYSTEM_ID),
                            location,
                        )
                        .with_payload(encode_market_shortfall(
                            cx.tick,
                            good,
                            Grams::new(grams),
                        )),
                    });
                }
            }
        }

        // 仓：一 tick 只写一次；没有变化就不写（避免同一座仓白写一笔）。
        for (id, stores) in granaries {
            let Some(structure) = cx.state.material.structures.get(&id) else {
                continue;
            };
            if structure.stores == stores {
                continue;
            }
            out.push(Mutation::SetStructureStores { id, stores });
        }
        // 分钱：税进国库，货款进本地在职者的钱包。整数除不尽的零头也归国库——钱要么在
        // 人手里，要么在国库里，不会凭空多出来也不会凭空消失。
        let mut to_treasury = Money::ZERO;
        for (location, revenue) in revenue_by_location {
            if revenue <= Money::ZERO {
                continue;
            }
            let tax_bp = cx
                .state
                .economy
                .markets
                .get(&location)
                .map_or(BasisPoints::ZERO, |market| market.tax_bp);
            let tax = economy::tax_on(revenue, tax_bp);
            // R51：抽税要过一遍政权的税收遵从率——合法性低的地方收不上来全额。
            // 遵从率满格（10,000）时这一个乘法是恒等，逐位等于 R50。
            let tax = crate::politics::legitimacy::tax_with_compliance(
                tax,
                cx.state.polity.tax_compliance_bp,
            );
            let pool = revenue.checked_sub(tax).unwrap_or(Money::ZERO);
            to_treasury = to_treasury.checked_add(tax).unwrap_or(to_treasury);
            // 谁算「本地劳动者」沿用原先发工资的规矩：分过工的地点只付在职者，没分过工的
            // 地点人人有份；份额按手艺权重。
            let locals: Vec<(EntityId, crate::labour::Role)> = cx
                .state
                .society
                .beings
                .values()
                .filter(|being| being.alive && being.location == location)
                .map(|being| {
                    let role = cx
                        .state
                        .society
                        .roles
                        .get(&being.id)
                        .cloned()
                        .unwrap_or_default();
                    (being.id, role)
                })
                .collect();
            let staffed = locals
                .iter()
                .any(|(id, _)| cx.state.society.roles.contains_key(id));
            let earners: Vec<(EntityId, i64)> = locals
                .into_iter()
                .filter(|(_, role)| !staffed || role.trade.is_employed())
                .map(|(id, role)| {
                    (
                        id,
                        crate::labour::wage_weight(role.skill_bp, &cx.state.rules),
                    )
                })
                .collect();
            let total_weight: i64 = earners.iter().map(|(_, weight)| *weight).sum();
            if total_weight <= 0 {
                // 没人能收这笔钱：整笔归国库，钱不出世界。
                to_treasury = to_treasury.checked_add(pool).unwrap_or(to_treasury);
                continue;
            }
            let mut handed_out = Money::ZERO;
            for (earner, weight) in earners {
                let share = Money::new(pool.get().saturating_mul(weight) / total_weight);
                if share <= Money::ZERO {
                    continue;
                }
                handed_out = handed_out.checked_add(share).unwrap_or(handed_out);
                let delta = deltas.entry(earner).or_insert(0);
                *delta = delta.saturating_add(share.get());
            }
            let left = pool.checked_sub(handed_out).unwrap_or(Money::ZERO);
            to_treasury = to_treasury.checked_add(left).unwrap_or(to_treasury);
        }
        for (id, delta) in deltas {
            let current = cx
                .state
                .economy
                .purses
                .get(&id)
                .copied()
                .unwrap_or(Money::ZERO);
            let value = current.get().saturating_add(delta);
            if value < 0 || value == current.get() {
                continue;
            }
            out.push(Mutation::SetBeingPurse {
                id,
                value: Money::new(value),
            });
        }
        if to_treasury > Money::ZERO {
            out.push(Mutation::AddPolityTreasury { delta: to_treasury });
        }
        Ok(())
    }
}

/// 在目前已计划的写入之后，`location` 处 `good` 将拥有的账本。
/// 从本地已落成的粮仓里取 `grams` 克某种货，返回真取到的克数（JOB-0110）。
///
/// 遍历 `structures` 是 `BTreeMap` 的 id 升序，装到取够为止：结果只由状态决定，
/// 与人的遍历顺序无关。取的时候先看这一 tick 已经计划过的存量，所以同一天里前一个人
/// 取走的粮，后一个人看到的是取完之后的样子。
///
/// 只认「同一地点 + 已落成」的建筑：工地里没有东西可取，别的地方的仓也够不着。
fn granary_take(
    state: &WorldState,
    planned: &mut BTreeMap<EntityId, BTreeMap<GoodId, Grams>>,
    location: EntityId,
    good: GoodId,
    grams: i64,
) -> i64 {
    if grams <= 0 {
        return 0;
    }
    let mut left = grams;
    let mut taken: i64 = 0;
    for structure in state.material.structures.values() {
        if left <= 0 {
            break;
        }
        if structure.location != location || !structure.is_built() {
            continue;
        }
        let current = planned
            .get(&structure.id)
            .cloned()
            .unwrap_or_else(|| structure.stores.clone());
        let have = current
            .get(&good)
            .copied()
            .unwrap_or(Grams::ZERO)
            .get()
            .max(0);
        if have <= 0 {
            continue;
        }
        let take = left.min(have);
        let mut next = current;
        next.insert(good, Grams::new(have - take));
        planned.insert(structure.id, next);
        left = left.saturating_sub(take);
        taken = taken.saturating_add(take);
    }
    taken
}
fn current_ledger(
    state: &WorldState,
    planned: &BTreeMap<(EntityId, GoodId), GoodLedger>,
    location: EntityId,
    good: GoodId,
) -> GoodLedger {
    if let Some(ledger) = planned.get(&(location, good)) {
        return *ledger;
    }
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
    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Market, Physical, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state(hunger: i32, meal: i64, grain: i64) -> WorldState {
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::new(),
                locations: BTreeMap::new(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        let mut market = Market::new(location());
        for (good, stock) in [(GoodId::MEAL, meal), (GoodId::GRAIN, grain)] {
            market.goods.insert(
                good,
                GoodLedger {
                    stock: Grams::new(stock),
                    ..GoodLedger::default()
                },
            );
        }
        state.economy.markets.insert(location(), market);
        let being_id = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being_id,
            Being {
                id: being_id,
                name: "B".to_owned(),
                location: location(),
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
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
        ConsumptionSystem::new()
            .run(&context(state), &mut changes)
            .expect("consumption run");
        changes.as_slice().to_vec()
    }

    fn hunger_of(changes: &[Mutation]) -> Option<i32> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetBeingHunger { value, .. } => Some(value.get()),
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

    /// 缺口事件的日门语义（R6）：只在世界日的第一 tick 发，其余 tick 一条不发。
    ///
    /// 这条是 `tests/population/tests/budget.rs` 失败的回归：每 tick 一条时
    /// `market.shortfall` 占全部事件的 58.4%，把「日志有界」那条界撑爆了。
    #[test]
    fn a_persisting_shortfall_is_filed_once_a_day_not_once_a_tick() {
        let base = state(9_000, 0, 0);
        let filed = |tick: world_domain::Tick| -> usize {
            let mut changes = ChangeSet::new();
            let cx = SystemContext {
                state: &base,
                tick,
                rng: crate::system::RngScope::new(base.meta.world_seed, SYSTEM_ID, tick),
                events: &[],
            };
            ConsumptionSystem::new()
                .run(&cx, &mut changes)
                .expect("consumption run");
            changes
                .as_slice()
                .iter()
                .filter(|mutation| {
                    matches!(mutation, Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_KIND_MARKET_SHORTFALL)
                })
                .count()
        };
        // 世界日的第一 tick（默认日长 24，tick 0 就是一天的开始）。
        let day_start = world_domain::Tick::new(24);
        assert!(
            filed(day_start) > 0,
            "日门当天必须发事件，否则这条测试什么也没证明"
        );
        // 同一天里的其余 tick：一条都不发（缺口是持续状态，不是每 tick 的离散事实）。
        for offset in 1..24_u64 {
            assert_eq!(
                filed(world_domain::Tick::new(24 + offset)),
                0,
                "第 {offset} 个 tick 不该重复记同一个缺口"
            );
        }
    }

    #[test]
    fn a_hungry_being_eats_meal_and_the_ledger_shrinks() {
        let changes = run(&state(3_000, 100, 100));
        // R9：一公斤口粮 1,000 基点，单次上限也是一公斤，所以缺口 2,500 只吃到 1,000
        // （一场正餐的量），剩 1,400（饥饿阈值 100 那部分还没算进缺口里）。
        assert_eq!(
            hunger_of(&changes),
            Some(1_400),
            "一公斤口粮抵消一千基点，缺口还剩一千四"
        );
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some(99));
        // R9 之后单次上限是一公斤**每一种**可食货（上限在按货遍历的循环里生效，
        // 既有的结构如此，见 jobs/r9-food-economy-1to1/verification.md §7）。所以吃完
        // 一公斤口粮还饿的人会接着吃一公斤谷物，而不是空着肚子等到明天。
        assert_eq!(
            stock_of(&changes, GoodId::GRAIN),
            Some(99),
            "口粮没吃饱时接着吃谷物，谷物也只吃一公斤"
        );
    }

    #[test]
    fn a_being_below_the_threshold_does_not_eat() {
        assert!(run(&state(1_000, 100, 100)).is_empty());
    }

    #[test]
    fn a_market_without_meal_is_eaten_out_of_grain() {
        let changes = run(&state(3_000, 0, 100));
        // R9：谷物每单位 600 基点、单次上限一公斤，所以吃到一千点时剩下 1,400 基点。
        assert_eq!(
            hunger_of(&changes),
            Some(2_400),
            "一公斤谷物 600 基点，缺口还剩两千四"
        );
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some(99));
    }

    #[test]
    fn an_empty_market_leaves_the_being_hungry_and_records_the_shortfall() {
        // R6：空市场不再只是「什么也没发生」。饥饿不动、库存不动，但**缺口被记成一条可解码
        // 的事实**——「谁没吃到」从只能靠 diff 猜，变成能直接查。
        let changes = run(&state(9_000, 0, 0));
        assert_eq!(hunger_of(&changes), None, "没有货，饥饿不该被改动");
        assert_eq!(stock_of(&changes, GoodId::MEAL), None);
        assert_eq!(stock_of(&changes, GoodId::GRAIN), None);
        let shortfalls: Vec<&Mutation> = changes
            .iter()
            .filter(|mutation| {
                matches!(mutation, Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_KIND_MARKET_SHORTFALL)
            })
            .collect();
        // 内置目录里可食的货不止一种（谷物、餐食、蔬果……），每个都缺就每个都记一条：
        // 缺口是**逐货**的事实，合并成一个总数会把「缺什么」抹掉。
        assert_eq!(
            shortfalls.len(),
            economy::edible_preference().len(),
            "每一道可食的货都该有一条缺口事件"
        );
        let Mutation::AppendEvent { draft } = shortfalls[0] else {
            unreachable!("上面已经筛过");
        };
        assert_eq!(draft.subject, location(), "缺口事件必须带地点");
        let (tick, code, grams) =
            decode_market_shortfall(&draft.payload).expect("缺口载荷必须能反解");
        assert_eq!(tick, state(9_000, 0, 0).meta.tick);
        assert!(
            code > 0 || code == GoodId::GRAIN.code(),
            "载荷里必须带得出货号"
        );
        assert!(grams.get() > 0, "缺口必须是正数，不能记成 0");
    }

    #[test]
    fn a_being_eats_only_what_is_there_and_never_below_zero() {
        // 只有两个单位的口粮：R9 之后单次上限是一公斤，所以这一 tick 只吃得到一个单位，
        // 3,000 降到 2,000——量的是「有多少吃多少，且不超过上限」。
        let changes = run(&state(3_000, 2, 0));
        assert_eq!(hunger_of(&changes), Some(2_000));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some(1));
    }

    #[test]
    fn one_tick_never_feeds_a_being_past_the_cap() {
        // 饿到 9,500 的人想吃掉整个缺口，但一个 tick 最多吃 MAX_EAT_GRAMS 单位口粮
        // （R9 之后是一公斤 = 1,000 基点）。
        let changes = run(&state(9_500, 100, 0));
        assert_eq!(hunger_of(&changes), Some(8_500));
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some(99));
    }

    #[test]
    fn the_dead_do_not_eat() {
        let mut state = state(9_000, 100, 0);
        for being in state.society.beings.values_mut() {
            being.alive = false;
        }
        assert!(run(&state).is_empty());
    }

    #[test]
    fn two_hungry_beings_share_the_same_ledger() {
        let mut state = state(3_000, 3, 0);
        let second = id(EntityKind::Being, 2);
        let first = id(EntityKind::Being, 1);
        let template = state.society.beings.get(&first).cloned().expect("being");
        state.society.beings.insert(
            second,
            Being {
                id: second,
                name: "B2".to_owned(),
                ..template
            },
        );
        let changes = run(&state);
        // R9：总共三份口粮，每人每 tick 上限一公斤：第一个人吃一份，第二个人再吃一份，
        // 所以两个人各降 1,000 基点、账本剩一份。
        assert_eq!(stock_of(&changes, GoodId::MEAL), Some(1));
        assert_eq!(hunger_of(&changes), Some(2_000));
        // R9：账本里剩一份口粮，第二个人这一 tick 也吃得到，所以两个人都会被改动。
        assert_eq!(
            changes
                .iter()
                .filter(|mutation| matches!(mutation, Mutation::SetBeingHunger { .. }))
                .count(),
            2,
            "两个人都吃到了一份"
        );
    }

    #[test]
    fn consumption_accumulates_the_settled_flow() {
        let mut state = state(3_000, 100, 0);
        let market = state
            .economy
            .markets
            .get_mut(&location())
            .expect("market exists");
        market
            .goods
            .get_mut(&GoodId::MEAL)
            .expect("meal")
            .consumed_last = Grams::new(4);
        let changes = run(&state);
        let consumed = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                good: GoodId::MEAL,
                consumed_last,
                ..
            } => Some(consumed_last.get()),
            _ => None,
        });
        // R9：单次上限一公斤，所以这一 tick 只再吃一个单位。
        assert_eq!(consumed, Some(5), "账上原有 4，这一 tick 再吃 1");
    }

    /// 饭钱按「税进国库、货款进本地劳动者」拆开（JOB-0108）。
    ///
    /// 以前货款整笔进国库，钱到了死人账上；现在只按真实付款额抽税，剩下的给本地在职者
    /// （没分过工的地方人人有份）。这个测试只放一个人：他既是买家也是唯一的本地劳动者，
    /// 所以饭钱扣掉税之后原样回到他手里，国库净得税额。
    #[test]
    fn a_meal_pays_tax_to_the_treasury_and_wages_to_the_local_workers() {
        let mut state = state(9_000, 0, 200);
        // 这条只测「税基是真实付出去的饭钱」，把遵从率钉在满格让乘法成为恒等。
        state.polity.tax_compliance_bp = 10_000;
        let market = state.economy.markets.get_mut(&location()).expect("market");
        market.tax_bp = BasisPoints::new(500);
        market.goods.get_mut(&GoodId::GRAIN).expect("grain").price = Money::new(20);
        let eater = id(EntityKind::Being, 1);
        state.economy.purses.insert(eater, Money::new(1_000));

        let changes = run(&state);
        let eaten = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetGoodStock {
                    good: GoodId::GRAIN,
                    consumed_last,
                    ..
                } => Some(consumed_last.get()),
                _ => None,
            })
            .expect("the grain ledger was written");
        let cost = eaten * 20;
        let tax = cost * 500 / 10_000;
        assert!(tax > 0, "the fixture must actually owe tax");
        let treasury: i64 = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .sum();
        assert_eq!(treasury, tax, "税只按真付出去的饭钱抽");
        let purse = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetBeingPurse { value, .. } => Some(value.get()),
                _ => None,
            })
            .expect("the eater's purse was written");
        assert_eq!(
            purse,
            1_000 - tax,
            "货款扣掉税之后回到本地劳动者手里，不再整笔归国库"
        );
    }

    /// 一场变更里进了国库多少钱。
    fn treasury_of(changes: &[Mutation]) -> i64 {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .sum()
    }

    #[test]
    fn a_low_compliance_world_collects_only_part_of_the_tax() {
        let mut state = state(9_000, 0, 200);
        let market = state.economy.markets.get_mut(&location()).expect("market");
        // 税率与遵从率都取「一半」，好让两边都算得出整文钱：5% 的税、50% 的遵从。
        market.tax_bp = BasisPoints::new(5_000);
        market.goods.get_mut(&GoodId::GRAIN).expect("grain").price = Money::new(20);
        let eater = id(EntityKind::Being, 1);
        state.economy.purses.insert(eater, Money::new(1_000));

        state.polity.tax_compliance_bp = 10_000;
        let full = treasury_of(&run(&state));
        assert!(full > 0, "满格遵从率必须先收到税");
        state.polity.tax_compliance_bp = 5_000;
        let half = treasury_of(&run(&state));
        assert_eq!(half, full * 5_000 / 10_000, "半格遵从率只收上来一半税");
    }

    #[test]
    fn the_registry_accepts_the_consumption_system_on_every_tick() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(ConsumptionSystem::new())])
                .expect("the consumption descriptor is valid");
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence, Cadence::EVERY_TICK);
        assert!(!meta.parallel_safe);
    }

    /// 在本地插一座已落成的粮仓（作品 2），仓里放 `grain` 克谷。
    fn add_granary(state: &mut WorldState, grain: i64) -> EntityId {
        let granary = id(EntityKind::Structure, 1);
        let mut stores = BTreeMap::new();
        stores.insert(GoodId::GRAIN, Grams::new(grain));
        state.material.structures.insert(
            granary,
            crate::material::Structure {
                id: granary,
                location: location(),
                parcel: id(EntityKind::Parcel, 1),
                work: 2,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::HUNDRED_PERCENT,
                built_at: Some(Tick::ZERO),
                stores,
            },
        );
        granary
    }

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

    #[test]
    fn a_hungry_town_eats_the_grain_out_of_the_granary() {
        let mut state = state(3_000, 0, 0);
        let granary = add_granary(&mut state, 100);
        let changes = run(&state);

        // R9：单次上限一公斤口粮 = 1,000 基点，缺口 2,500 一次吃不完。
        assert_eq!(hunger_of(&changes), Some(2_400), "仓里的粮也能让人吃上一顿");
        assert_eq!(
            stock_of(&changes, GoodId::GRAIN),
            None,
            "仓粮不是市场供给，不该写市场账本"
        );
        let writes = stores_written(&changes, granary);
        assert_eq!(writes.len(), 1, "一座仓一个 tick 只写一次");
        assert!(
            writes[0]
                .get(&GoodId::GRAIN)
                .copied()
                .unwrap_or(Grams::ZERO)
                < Grams::new(100),
            "仓里的粮要真的少下去"
        );
    }

    #[test]
    fn a_granary_is_written_once_even_when_two_people_eat_from_it() {
        let mut state = state(3_000, 0, 0);
        let granary = add_granary(&mut state, 1_000);
        let second = id(EntityKind::Being, 2);
        let mut clone = state.society.beings[&id(EntityKind::Being, 1)].clone();
        clone.id = second;
        state.society.beings.insert(second, clone);
        let changes = run(&state);

        assert_eq!(
            stores_written(&changes, granary).len(),
            1,
            "同一天两个人从同一座仓取粮，只写一笔"
        );
    }

    #[test]
    fn a_building_site_holds_nothing_to_eat() {
        let mut state = state(3_000, 0, 0);
        let granary = add_granary(&mut state, 100);
        // 工地：进度没满，`is_built()` 为假（判据是 progress_bp，不是 built_at）。
        let site = state
            .material
            .structures
            .get_mut(&granary)
            .expect("granary");
        site.progress_bp = BasisPoints::ZERO;
        site.built_at = None;
        let changes = run(&state);

        assert_eq!(hunger_of(&changes), None, "工地里的粮不能吃");
        assert!(stores_written(&changes, granary).is_empty());
    }
}
