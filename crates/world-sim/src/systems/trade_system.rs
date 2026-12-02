//! 贸易：把谷物从粮食过多的市场运往粮食过少的市场。
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是**跨区域贸易的确定性成本模型，而不是道路网络**。
//! 世界状态没有坐标、没有邻接边、也没有路线实体（
//! [`crate::systems::movement_system`] 为本地移动所记录的正是同一缺口），因此「A 离 B 多远」
//! 无法从图里读出。本系统改为这样做：
//!
//! * 每个市场都有一个目标库存（该商品的 [`economy::GoodSpec::target_stock`]）；
//!   高于它的市场有**盈余**，低于它的市场有**需求**；
//! * 每个有序对 `(surplus, demand)` 都是候选路线；其**跳数**在区域内部为一，
//!   跨区域时则随两个区域的网格
//!   点之间的曼哈顿距离增长，并以上限 [`MAX_HOPS`] 封顶。跳数是*伪度量*：它
//!   按便宜程度给贸易排序，
//!   并不声称两条同跳数的路线是同一条路；
//! * 运输成本是**真实的**：一部分货物在途中烧掉
//!   （每跳 [`LOSS_PER_HOP_BP`]），而商会对接运的
//!   value ([`LEVY_PER_HOP_BP`] per hop) which lands in `Polity.treasury`;
//! * 每条路线每次运行至多移动 [`MAX_SHIPMENT_PER_ROUTE`] 克。运输在
//!   吞吐量有界这个意义上花费时间；货物不会在两个
//!   tick 之间「在途中」停留，因为不存在这样的状态。该上限是实测而非假定 —— 它
//!   截断了约五分之一的装运，但限制一次运行的还是供给侧，
//!   而不是上限（见其校准说明）。
//!
//! 本系统弥合的缺口正是 JOB-0007/0008 所测到的：富庶区域堆积谷物，而
//! 没有产出的寒冷区域挨饿，因为从未有任何东西在市场之间调动食物。
//!
//! # 需求先于市场存在（JOB-0047）
//!
//! 本系统的第一版只知道**市场**，而市场由
//! 农业在某个地点首次收获时创建（[`crate::systems::agriculture_system`]）。一个
//! 气候毫无产出的地方因此永远不会得到市场，也就永远不能成为
//! 目的地 —— 这正是人口普查测到的冰盖与苔原：
//! `ice_cap` 的两个地点在两组里以相同方式死亡，因为贸易看不到它们。
//!
//! 饥饿并不取决于是否存在粮仓。因此需求现在读取**人**：
//! 任何至少有一个存活 being 的地点都是需求点，无论它是否有
//! 账本，而它缺少的账本就是空账。供给仍然只来自市场，
//! 因为从未收获的谷物无法装运。这种不对称正是要点：一个
//! 存活的 being 就是对食物的索取，而索取不需要背后有仓库。
//!
//! 填补这样一个地点的写入会创建市场和账本
//! （[`crate::applier::apply`] 通过 `ledger_mut` 完成），因此被贸易喂养的荒地
//! 从那个 tick 起开始记账。
//!
//! # 账本纪律
//!
//! 一次装运以**已消费**名义离开原产地的账，并以
//! 以**已生产**名义落到目的地的账上：
//!
//! ```text
//! origin.stock      -= shipped
//! origin.consumed_last += shipped
//! destination.stock += delivered
//! destination.produced_last += delivered
//! burned            == shipped - delivered > 0
//! ```
//!
//! 这使仅就贸易这一步而言 `Σ stock + burned` 保持恒定，并让市场
//! 系统在下一 tick 像对待任何其他消费一样对交易量征税。贸易从不
//! 触碰 `Location.food_stock`（物理觅食池）：只有市场账本移动。
//!
//! # 确定性
//!
//! 每个集合都是 [`BTreeMap`] 或按全序排序的 `Vec`，每个数量都是
//! 整数（[`Grams`]、[`Money`]、中间值乘积用 `i128`），且不抽取任何
//! 随机流。同一种子的两次运行把相同的克数运到相同的
//! places.
//!
//! # 每次运行一条事件，而不是每条路线一条
//!
//! 按路线记录事件会在每 tick 追加数百条事件，让叙事日志
//! 无界增长。一次运出了东西的运行只追加一条
//! [`EVENT_KIND_TRADE_CLEARING`] 事件，携带该次运行的总计（shipped、delivered、
//! burned、levy），这正是投影或人口普查工具读回的内容。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Money, Payload, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::rules::WorldRules;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// 贸易系统的标识符：`17`，十六系统注册表之后的第一个 id。
pub const SYSTEM_ID: SystemId = SystemId::new(17);

/// 本切片唯一交易的商品。
///
/// 谷物是生存商品：它是寒冷区域无法种植、而出生
/// 与消费系统所消耗的东西。膳食由本地研磨，
/// 经 [`crate::systems::production_system`]，因此调动谷物就调动了整条食物链。
pub const GOOD: GoodId = GoodId::GRAIN;

/// 贸易每个 tick 结算一次，与它所服务的市场一样。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 一条路线在一次运行中至多可移动的量。
///
/// 这是运输层的吞吐量：没有它，单个 tick 就能剥光一个
/// 区域并把每一克交给邻居，这会让成本模型
/// 失去意义（也会让它看到的市场价格失去意义）。
///
/// # 校准：它确实生效，但不是瓶颈
///
/// 这个数字是实测的，不是挑了个整数。在 JOB-0047 的人口普查入口
/// （seed 1、1 000 个 being、1 000 tick、`realistic_earth`、`--spawn even --trade on
/// --movement on --forage on`）上，一次带探针的 `allocate` 运行显示贸易只在
/// 仅在**1 000 个 tick 中的 81 个**上有任何装运，而这 81 次运行共**1 042 次装运，其中 197
/// 次（18.9 %）恰好以 120 g 出发** —— 81 个有装运的 tick 中有 80 个发生截断。所以该上限
/// 并非装饰：它砍掉了近五分之一的装运。人口普查自身看不到这一点，
/// 因为 [`EVENT_KIND_TRADE_CLEARING`] 的 payload 携带的是该次运行的总计
/// （`shipped, delivered, burned, levy`），从不含单条路线的规模；带探针的运行合计
/// 运出 52 036 g，与那些事件报告的 `transport.shipped` 逐字节相同。
///
/// 该上限*不是*什么：它不是食物经济上的刚性约束。在**全部 81** 个有装运的
/// tick 上，离开原产地的克数*恰好*等于高出目标的总盈余：
/// 每个 tick 都没有留下任何克。分割总能找到接手方，因为
/// 有 **10–13** 个需求点合计想要 1 719–6 896 g（中位数 1 734 g），而只有 **1–4**
/// 个盈余市场合计持有 107–660 g（中位数 660 g，且单个市场从不超过 260 g）
/// —— 需求以中位 **2.6 倍**超出供给。因此盈余总是整车离开，
/// 表现为三条路线上的 `120 + 120 + 20`，而不是一次 260 g 的装运：上限决定
/// 怎么分，从不决定分多少。扫描该上限即可确认。962 存活 / 9 出生 / 47 死亡
/// 在 120 g、240 g 和 480 g 下都一样地返回，而 480 g 复现出未封顶（`100 000` g）的
/// 状态哈希，同时总运出量随上限升高反而*略微下降*
/// （52 036 → 51 878 g），送达量也随之下降（46 079 → 45 919 g）。一条路线在
/// 在*原产地*耗尽之前很久就已耗尽上限，这就是为何放宽上限喂不饱任何人。真正的
/// 天花板是农业：贸易总共只在 8 % 的 tick 上有装运，因为其余 92 % 的 tick 里
/// 世界上没有任何市场高于其 600 g 目标库存。
///
/// 因此该值保留 120 g。判据是人口普查：只有
/// 在能多喂饱一个 being、多送达一些克数、或烧掉更少的条件下，其他上限才更好。在
/// `{120, 240, 480, 100 000}` g 上它三者皆未做到，而其中最小的那个已经
/// 浪费最少。该论证的两半都由测试钉住。
/// `the_cap_truncates_a_shipment_and_supply_binds_below_it`.
pub const MAX_SHIPMENT_PER_ROUTE: Grams = Grams::new(120);

/// 每跳损失的货物，以装运重量的基点表示。
///
/// 每跳 4%：便宜到跨两个区域运粮仍划算，又贵到
/// 让一个盈余区域无法从它的一侧喂养整个世界。
pub const LOSS_PER_HOP_BP: i64 = 400;

/// 商会的每跳征税，以装运价值的基点表示。
///
/// 每跳 2%，按 `shipped × origin price` 收取并缴入
/// `Polity.treasury`。这是本切片中**唯一**的货币创造渠道，因此它
/// 在构造上有界：参见 [`levy_for`] 与通胀边界测试。
pub const LEVY_PER_HOP_BP: i64 = 200;

/// 一条路线所能拥有的最大跳数。
///
/// 区域内部路线为一跳，另加 [`MAX_EXTRA_HOPS`]，用于两者之间
/// 两个区域 id 的距离。
pub const MAX_HOPS: u32 = 4;

/// 跨区域路线可因两个区域 id 之间的距离而增加的额外跳数。
pub const MAX_EXTRA_HOPS: u32 = 3;

/// 一次运出了东西的运行所记录的事件 kind。
pub const EVENT_KIND_TRADE_CLEARING: &str = "trade.clearing";

/// 结算事件 payload 的字节大小：
/// `shipped(8) delivered(8) burned(8) levy(8)`.
pub const CLEARING_PAYLOAD_LEN: usize = 32;

/// 贸易系统的静态描述。
///
/// 它从物理世界读取每个市场所属的区域（路线伪度量），
/// 从经济读取它所移动的账本与价格；它写入经济（移动的谷物）
/// 与政体（商会征税）。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Economy],
    &[StateLens::Economy, StateLens::Polity],
    CADENCE,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// 把谷物从盈余市场移往赤字市场。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TradeSystem;

impl TradeSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// 本次运行打算进行的一次装运。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shipment {
    /// 货物离开的市场。
    origin: EntityId,
    /// 货物抵达的市场。
    destination: EntityId,
    /// 路线花费的跳数。
    hops: u32,
    /// 离开原产地的克数。
    shipped: Grams,
    /// 抵达目的地的克数（`shipped` 减去烧掉的比例）。
    delivered: Grams,
}

impl System for TradeSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        // 有载具之后，货由 logistics_system 拉（JOB-0104）：一套路线比两套更好解释，
        // 而且两套都写同一本账会互相抵消。这里留着是退化分支——没有车的世界仍然靠
        // 肩挑的粮，两个对照（trade_off / trade_on）才可比。
        if !state.material.vehicles.is_empty() {
            return Ok(());
        }
        let ledgers = market_ledgers(state);
        // 供给是市场所持有的；需求则是一切有人的地方。两张映射的差异
        // 恰好是那些从未收获过任何东西的地点，这正是本系统过去
        // 落入的缺口。
        let demand_sites = demand_sites(state);
        let target = target_stock(state);

        let mut surplus = BTreeMap::new();
        let mut demand = BTreeMap::new();
        for (location, ledger) in &ledgers {
            let stock = ledger.stock.get().max(0);
            let target = target.get().max(0);
            if stock > target {
                surplus.insert(*location, Grams::new(stock - target));
            }
        }
        for (location, ledger) in &demand_sites {
            let stock = ledger.stock.get().max(0);
            let target = target.get().max(0);
            if stock < target {
                demand.insert(*location, Grams::new(target - stock));
            }
        }
        if surplus.is_empty() || demand.is_empty() {
            return Ok(());
        }

        // 候选路线，按 (hops, origin id, destination id) 排序：最便宜的路
        // 在前，同序时按实体 id 打破，使排序成为全序而非哈希序。
        let mut routes: Vec<(u32, EntityId, EntityId)> = Vec::new();
        for origin in surplus.keys() {
            for destination in demand.keys() {
                if origin == destination {
                    continue;
                }
                if let Some(hops) = hops_between(state, *origin, *destination) {
                    routes.push((hops, *origin, *destination));
                }
            }
        }
        routes.sort_unstable();

        let shipments = allocate(&routes, &surplus, &demand, &state.rules);
        if shipments.is_empty() {
            return Ok(());
        }

        let mut delta: BTreeMap<EntityId, StockDelta> = BTreeMap::new();
        let mut totals = Clearing::default();
        for shipment in &shipments {
            let shipped = shipment.shipped.get();
            let delivered = shipment.delivered.get();
            delta.entry(shipment.origin).or_default().ship_out(shipped);
            delta
                .entry(shipment.destination)
                .or_default()
                .receive(delivered);
            let price = ledgers
                .get(&shipment.origin)
                .map_or(Money::ZERO, |ledger| ledger.price);
            totals.add(shipment, price, &state.rules);
        }

        for (location, movement) in delta {
            // 一个原本没有账本的目的地 —— 有人的荒地 —— 从
            // 空账本起步。它的库存无论怎样都不会为负：到货只会增加。
            let ledger = ledgers.get(&location).copied().unwrap_or_default();
            let stock = Grams::new(ledger.stock.get() + movement.stock);
            if stock.get() < 0 {
                continue;
            }
            out.push(Mutation::SetGoodStock {
                location,
                good: GOOD,
                stock,
                produced_last: Grams::new(ledger.produced_last.get() + movement.produced),
                consumed_last: Grams::new(ledger.consumed_last.get() + movement.consumed),
            });
        }

        // 商队抽成得有人出（JOB-0108）。以前这条 levy 直接记进国库，没人被扣钱，就是凭空
        // 造币。现在按出发地逐笔收：出发地的在职者（分过工只算在职，没分过工人人有份）
        // 按手艺权重分摊，每人扣到钱包见底为止；国库只收真收上来的部分，事件载荷也改成
        // 实际值——名义值减不掉任何人的余额，写进日志就是假账。
        let mut levy_by_origin: BTreeMap<EntityId, Money> = BTreeMap::new();
        for shipment in &shipments {
            let price = ledgers
                .get(&shipment.origin)
                .map_or(Money::ZERO, |ledger| ledger.price);
            let levy = levy_for(shipment.shipped.get(), price, shipment.hops, &state.rules);
            let entry = levy_by_origin.entry(shipment.origin).or_insert(Money::ZERO);
            *entry = entry.checked_add(levy).unwrap_or(*entry);
        }

        let mut balances: BTreeMap<EntityId, i64> = BTreeMap::new();
        let mut collected = Money::ZERO;
        for (origin, levy) in levy_by_origin {
            if levy <= Money::ZERO {
                continue;
            }
            let locals: Vec<(EntityId, i64)> = state
                .society
                .beings
                .values()
                .filter(|being| being.alive && being.location == origin)
                .map(|being| {
                    let role = state
                        .society
                        .roles
                        .get(&being.id)
                        .cloned()
                        .unwrap_or_default();
                    let staffed = state.society.roles.contains_key(&being.id);
                    let weight = if !staffed || role.trade.is_employed() {
                        crate::labour::wage_weight(role.skill_bp, &state.rules)
                    } else {
                        0
                    };
                    (being.id, weight)
                })
                .filter(|(_, weight)| *weight > 0)
                .collect();
            let total_weight: i64 = locals.iter().map(|(_, weight)| *weight).sum();
            if total_weight <= 0 {
                // 出发地没人能出这笔钱：这一份不收，也不记账。
                continue;
            }
            for (payer, weight) in locals {
                let share = Money::new(levy.get().saturating_mul(weight) / total_weight);
                if share <= Money::ZERO {
                    continue;
                }
                let current = balances.entry(payer).or_insert_with(|| {
                    state
                        .economy
                        .purses
                        .get(&payer)
                        .copied()
                        .unwrap_or(Money::ZERO)
                        .get()
                });
                let paid = (*current).min(share.get()).max(0);
                if paid <= 0 {
                    continue;
                }
                *current -= paid;
                collected = collected.checked_add(Money::new(paid)).unwrap_or(collected);
            }
        }
        if collected > Money::ZERO {
            out.push(Mutation::AddPolityTreasury { delta: collected });
        }
        for (payer, balance) in balances {
            let before = state
                .economy
                .purses
                .get(&payer)
                .copied()
                .unwrap_or(Money::ZERO)
                .get();
            if balance != before {
                out.push(Mutation::SetBeingPurse {
                    id: payer,
                    value: Money::new(balance),
                });
            }
        }
        // 日志里记实际收上来的抽成。
        totals.levy = collected;

        if let Some(subject) = clearing_subject(state) {
            let kind = KindId::new(EVENT_KIND_TRADE_CLEARING).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            let mut payload = Vec::with_capacity(CLEARING_PAYLOAD_LEN);
            payload.extend_from_slice(&totals.shipped.to_le_bytes());
            payload.extend_from_slice(&totals.delivered.to_le_bytes());
            payload.extend_from_slice(&totals.burned().to_le_bytes());
            payload.extend_from_slice(&totals.levy.get().to_le_bytes());
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                    .with_payload(Payload::new(payload)),
            });
        }

        Ok(())
    }
}

/// 所有装运对一个市场的累计效果，以克表示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StockDelta {
    /// 施加到账本 `stock` 字段的变化。
    stock: i64,
    /// 施加到 `produced_last`（到货）的变化。
    produced: i64,
    /// 施加到 `consumed_last`（离货）的变化。
    consumed: i64,
}

impl StockDelta {
    /// 货物离开本市场：库存下降、消费上升。
    fn ship_out(&mut self, grams: i64) {
        self.stock -= grams;
        self.consumed += grams;
    }

    /// 货物抵达本市场：库存上升、生产上升。
    fn receive(&mut self, grams: i64) {
        self.stock += grams;
        self.produced += grams;
    }
}

/// 一次运行的总计，既供结算事件使用，也供测试使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clearing {
    /// 离开原产地的克数。
    shipped: i64,
    /// 抵达目的地的克数。
    delivered: i64,
    /// 商会征收的金钱。
    levy: Money,
}

impl Default for Clearing {
    fn default() -> Self {
        Self {
            shipped: 0,
            delivered: 0,
            levy: Money::ZERO,
        }
    }
}

impl Clearing {
    /// 途中烧掉的克数：离开的减去抵达的。
    fn burned(&self) -> i64 {
        self.shipped - self.delivered
    }

    /// 折入一次装运，按货物在原产地的价格计价。
    fn add(&mut self, shipment: &Shipment, price: Money, rules: &WorldRules) {
        let shipped = shipment.shipped.get();
        self.shipped += shipped;
        self.delivered += shipment.delivered.get();
        self.levy = Money::new(
            self.levy
                .get()
                .saturating_add(levy_for(shipped, price, shipment.hops, rules).get()),
        );
    }
}

/// 每个市场的谷物账本，按市场 id 顺序。
fn market_ledgers(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {
    state
        .economy
        .markets
        .iter()
        .map(|(location, market)| {
            (
                *location,
                market.goods.get(&GOOD).copied().unwrap_or_default(),
            )
        })
        .collect()
}

/// 每个对谷物有索取权的地方，按地点 id 顺序。
///
/// 有人的地方即使没有市场也是需求点：人口普查的冰盖
/// 有人口而无农业，因此那里从未存在账本，本系统的市场专版
/// 无法路由到它们。有账本但无人的地点也被包含 ——
/// 它们仍是谷物可以存放的地方，排除它们会让盈余映射
/// 与账本映射不一致。
fn demand_sites(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {
    let mut sites = market_ledgers(state);
    for location in state.physical.locations.keys() {
        if !sites.contains_key(location) && crate::society::population_at(state, *location) > 0 {
            sites.insert(*location, GoodLedger::default());
        }
    }
    sites
}

/// 市场想要持有的库存：该商品的目标库存，商品未知时为零。
fn target_stock(state: &WorldState) -> Grams {
    state
        .material
        .catalog
        .good(GOOD)
        .map_or(Grams::ZERO, |def| def.target_stock)
}

/// 从 `origin` 到 `destination` 的路线跳数（若两者都有区域）。
///
/// 区域内部路线花一跳。两个区域之间的路线花一跳，
/// 再加上它们在世界网格上的曼哈顿距离，以及 [`crate::terrain::extra_hops`] 给出的
/// 地形额外跳数，并以 [`MAX_EXTRA_HOPS`] 封顶，使下面的征税与途中损失界限保住其证明。
///
/// 网格是真实的：[`Region::x`]/[`Region::y`] 是该区域所由生成的
/// 气候单元的纬度带与内陆列（JOB-0064），且没有两个
/// 区域共享同一点。它*不是*的东西是道路网络：仍然没有
/// 邻接、没有容量、也没有路线实体，本函数不假装
/// 相反。它把距离测作粗网格上的直线距离，地形只按 250 米一档加阻力。
fn hops_between(state: &WorldState, origin: EntityId, destination: EntityId) -> Option<u32> {
    let from = state.physical.locations.get(&origin)?.region;
    let to = state.physical.locations.get(&destination)?.region;
    if from == to {
        return Some(1);
    }
    let origin = state.physical.regions.get(&from)?;
    let destination = state.physical.regions.get(&to)?;
    let distance =
        u32::from(origin.x.abs_diff(destination.x)) + u32::from(origin.y.abs_diff(destination.y));
    let distance = distance.saturating_add(crate::terrain::extra_hops(origin, destination));
    // 两个区域从不共享同一点，因此距离至少为一，
    // 跨区域路线总是比本地路线贵。
    // 额外跳数上限是规则（JOB-0120）。内容包可能把它配成零，clamp 的上下界反过来会 panic，
    // 所以下限自己兜一次。
    let extra = distance.clamp(1, state.rules.trade_max_extra_hops.max(1));
    Some(1 + extra)
}

/// 挑选一次运行所做的装运：最便宜的路线优先，每条受原产地
/// 剩余、目的地仍有需求以及单路线上限三者约束。
fn allocate(
    routes: &[(u32, EntityId, EntityId)],
    surplus: &BTreeMap<EntityId, Grams>,
    demand: &BTreeMap<EntityId, Grams>,
    rules: &WorldRules,
) -> Vec<Shipment> {
    let mut left: BTreeMap<EntityId, i64> = surplus
        .iter()
        .map(|(location, grams)| (*location, grams.get().max(0)))
        .collect();
    let mut needed: BTreeMap<EntityId, i64> = demand
        .iter()
        .map(|(location, grams)| (*location, grams.get().max(0)))
        .collect();

    let mut shipments = Vec::new();
    for (hops, origin, destination) in routes {
        let available = left.get(origin).copied().unwrap_or(0).max(0);
        let wanted = needed.get(destination).copied().unwrap_or(0).max(0);
        let shipped = available
            .min(wanted)
            .min(MAX_SHIPMENT_PER_ROUTE.get().max(0));
        if shipped <= 0 {
            continue;
        }
        let shipped = Grams::new(shipped);
        let delivered = delivered_after_loss(shipped, *hops, rules);
        if delivered.get() <= 0 {
            // 烧掉全部货物不算贸易；一条什么都送达不了的路线
            // 不值得走，为它收费会是无货之费。
            continue;
        }
        left.insert(*origin, available - shipped.get());
        needed.insert(*destination, wanted - shipped.get());
        shipments.push(Shipment {
            origin: *origin,
            destination: *destination,
            hops: *hops,
            shipped,
            delivered,
        });
    }
    shipments
}

/// 经过 `hops` 跳的途中损失后剩下的货物，以整克向下取整。
#[must_use]
pub fn delivered_after_loss(shipped: Grams, hops: u32, rules: &WorldRules) -> Grams {
    let grams = shipped.get().max(0);
    let loss = transport_loss(grams, hops, rules);
    Grams::new((grams - loss).max(0))
}

/// 把 `shipped` 克运过 `hops` 跳所损失的克数，向下取整。
///
/// 非空装运至少损失一克：一条零成本的路线会让
/// 成本模型不可观测，而「处处免费运输」正是本模块
/// 变异测试所寻找的 bug。
#[must_use]
pub fn transport_loss(shipped: i64, hops: u32, rules: &WorldRules) -> i64 {
    if shipped <= 0 {
        return 0;
    }
    let hops = i64::from(hops.max(1));
    let per_hop = i64::from(rules.trade_loss_per_hop_bp.get());
    let loss = scale_bp(shipped, hops.saturating_mul(per_hop));
    loss.max(1).min(shipped)
}

/// 商会就 `shipped` 克、每克 `price` 的装运所征的税，跨越
/// `hops` 跳，以整数货币单位向下取整。
///
/// 这就是本切片的全部通胀故事：钱只在这里创造，别处没有，
/// 税率以基点固定，金额是交易价值的下取整 —— 因此
/// 国库的增长速度永远不会快过 [`LEVY_PER_HOP_BP`] × [`MAX_HOPS`]，相对于
/// 真正经市场流动的价值。
#[must_use]
pub fn levy_for(shipped: i64, price: Money, hops: u32, rules: &WorldRules) -> Money {
    let shipped = i128::from(shipped.max(0));
    let price = i128::from(price.get().max(0));
    let rate =
        i128::from(hops.max(1)).saturating_mul(i128::from(rules.trade_levy_per_hop_bp.get()));
    let levy = shipped.saturating_mul(price).saturating_mul(rate) / 10_000;
    Money::new(i64::try_from(levy).unwrap_or(i64::MAX).max(0))
}

/// `value × bp / 10_000`，向下取整，以 `i128` 精度计算。
fn scale_bp(value: i64, bp: i64) -> i64 {
    let scaled = i128::from(value.max(0)).saturating_mul(i128::from(bp.max(0))) / 10_000;
    i64::try_from(scaled).unwrap_or(i64::MAX)
}

/// 结算事件所登记到的实体：行星，否则第一个市场。
///
/// 结算事件关乎整个贸易网络，而事件需要*某个*
/// 已存在于 tick 前状态的主体（applier 会拒绝悬空主体），因此
/// 有行星时用行星，否则用第一个市场。
fn clearing_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.economy.markets.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Money, Tick};

    use super::*;
    use crate::rules::WorldRules;
    use crate::state::{Location, Market, Region};

    /// 默认世界规则：这些纯函数的单测只关心函数本身，规则取默认值。
    fn rules() -> WorldRules {
        WorldRules::default()
    }

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// 一个区域带一个地点，其市场持有 `grain` 克。
    fn world(locations: &[(u128, u128, i64)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(5);
        state.physical.primary_planet = Some(id(EntityKind::Planet, 1));
        for (location_counter, region_counter, grain) in locations {
            let region = id(EntityKind::Region, *region_counter);
            let location = id(EntityKind::Location, *location_counter);
            state.physical.regions.entry(region).or_insert(Region {
                id: region,
                name: "R".to_owned(),
                climate_code: 0,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            });
            state.physical.locations.insert(
                location,
                Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::ZERO,
                },
            );
            let mut market = Market::new(location);
            market.goods.insert(
                GOOD,
                GoodLedger {
                    stock: Grams::new(*grain),
                    produced_last: Grams::ZERO,
                    consumed_last: Grams::ZERO,
                    price: Money::new(20),
                },
            );
            state.economy.markets.insert(location, market);
        }
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> ChangeSet {
        let mut changes = ChangeSet::new();
        TradeSystem::new()
            .run(&context(state), &mut changes)
            .expect("trade run");
        changes
    }

    /// 应用贸易变更集并返回结果状态。
    fn applied(state: &WorldState) -> WorldState {
        let mut next = state.clone();
        let changes = run(state);
        crate::applier::apply(
            &mut next,
            &changes,
            &crate::applier::ApplyContext::new(state.meta.tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("the trade change set validates");
        next
    }

    fn stock(state: &WorldState, location: EntityId) -> i64 {
        state.economy.markets[&location].goods[&GOOD].stock.get()
    }

    #[test]
    fn a_place_with_people_is_a_demand_site_even_with_no_market() {
        // 微缩版的人口普查失败：气候毫无产出的地点永远不会得到
        // 账本，因为农业只在收获非零时才写入。在
        // JOB-0047 之前，这样的地方根本不能成为目的地。
        let barren = id(EntityKind::Location, 1);
        let granary = id(EntityKind::Location, 2);
        let mut state = world(&[(2, 1, 2_000)]);
        // 第二个地点，没有市场，其上站着一个存活的 being。
        let region = id(EntityKind::Region, 1);
        state.physical.locations.insert(
            barren,
            Location {
                id: barren,
                region,
                name: "barren".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::ZERO,
            },
        );
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            crate::state::Being {
                id: being,
                name: "castaway".to_owned(),
                location: barren,
                hunger: BasisPoints::new(9_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );

        // 市场映射不知道那个荒地...
        assert!(!market_ledgers(&state).contains_key(&barren));
        // ...但需求映射知道，路线能抵达它。
        assert!(demand_sites(&state).contains_key(&barren));
        let next = applied(&state);
        let ledger = next
            .economy
            .markets
            .get(&barren)
            .and_then(|market| market.goods.get(&GOOD))
            .copied()
            .unwrap_or_default();
        assert!(
            ledger.stock.get() > 0,
            "cargo never reached a place with people and no market"
        );
        // 粮仓为此付了钱，而账本恒等式仍然成立。
        assert_eq!(stock(&next, granary), 2_000 - MAX_SHIPMENT_PER_ROUTE.get());
        assert_eq!(
            stock(&next, granary)
                + ledger.stock.get()
                + transport_loss(MAX_SHIPMENT_PER_ROUTE.get(), 1, &rules()),
            2_000
        );
    }

    #[test]
    fn a_location_with_nobody_on_it_gets_no_delivery() {
        // 规则的另一半：空地方不是索取。一个没有
        // 存活 being 的荒芜地点绝不能吸引装运，否则贸易会填满没人喝的水洼。
        let barren = id(EntityKind::Location, 1);
        let mut state = world(&[(2, 1, 2_000)]);
        let region = id(EntityKind::Region, 1);
        state.physical.locations.insert(
            barren,
            Location {
                id: barren,
                region,
                name: "empty".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::ZERO,
            },
        );
        assert!(!demand_sites(&state).contains_key(&barren));
        assert_eq!(run(&state).len(), 0, "trade shipped to an empty place");
    }

    #[test]
    fn a_surplus_feeds_a_deficit() {
        let poor = id(EntityKind::Location, 1);
        let rich = id(EntityKind::Location, 2);
        let state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        let next = applied(&state);
        assert_eq!(stock(&next, poor), 120 - transport_loss(120, 1, &rules()));
        assert_eq!(stock(&next, rich), 2_000 - 120);
    }

    #[test]
    fn the_cap_truncates_a_shipment_and_supply_binds_below_it() {
        // 关于 MAX_SHIPMENT_PER_ROUTE 的校准说明的两个半面，任一半都无法
        // 从另一半看出：高于上限时由上限决定，低于上限时由原产地的
        // 自身盈余决定。量级就是人口普查运行所测到的那些。
        let origin = id(EntityKind::Location, 1);
        let dest = id(EntityKind::Location, 2);

        // A：1 400 g 盈余面对 600 g 需求。两端都高于上限，因此上限是
        // 决定性项，路线移动 120 g，而不是目的地想要的 600 g。
        let mut surplus = BTreeMap::new();
        surplus.insert(origin, Grams::new(1_400));
        let mut demand = BTreeMap::new();
        demand.insert(dest, Grams::new(600));
        let shipments = allocate(&[(1, origin, dest)], &surplus, &demand, &rules());
        assert_eq!(shipments.len(), 1);
        assert_eq!(
            shipments[0].shipped, MAX_SHIPMENT_PER_ROUTE,
            "a surplus deeper than the cap must be truncated to the cap"
        );

        // B：同一个目的地，原产地只高出目标 100 g。上限在此不是限制
        // 项 —— 供给才是 —— 因此全部盈余都被移动。
        let mut thin = BTreeMap::new();
        thin.insert(origin, Grams::new(100));
        let shipments = allocate(&[(1, origin, dest)], &thin, &demand, &rules());
        assert_eq!(
            shipments[0].shipped,
            Grams::new(100),
            "a surplus below the cap must move whole"
        );

        // C：人口普查实际具有的形态 —— 260 g 盈余（那次运行实测的最大值）
        // 面对三个各要 600 g 的目的地。无论如何离开原产地的都是它的 260 g；
        // 上限只把它分成 120 + 120 + 20。这就是为何提高上限
        // 没有改变任何人口数字：它改变拆分，从不改变总量。
        let mut routes = Vec::new();
        let mut wanting = BTreeMap::new();
        for counter in 2..=4 {
            let site = id(EntityKind::Location, counter);
            wanting.insert(site, Grams::new(600));
            routes.push((1, origin, site));
        }
        let mut shallow = BTreeMap::new();
        shallow.insert(origin, Grams::new(260));
        let shipments = allocate(&routes, &shallow, &wanting, &rules());
        let shipped: i64 = shipments
            .iter()
            .map(|shipment| shipment.shipped.get())
            .sum();
        assert_eq!(shipped, 260, "the origin's surplus must leave it whole");
        assert_eq!(
            shipments[0].shipped, MAX_SHIPMENT_PER_ROUTE,
            "the first route takes the cap, and that is what splits the surplus"
        );
        assert!(
            shipments
                .iter()
                .all(|shipment| shipment.shipped <= MAX_SHIPMENT_PER_ROUTE),
            "no route may exceed the cap"
        );
    }

    #[test]
    fn trade_without_a_deficit_does_nothing() {
        let state = world(&[(1, 1, 2_000), (2, 1, 900)]);
        // 两者都高于目标库存，因此没有赤字要填。
        let changes = run(&state);
        assert_eq!(changes.len(), 0);
    }

    #[test]
    fn transport_always_costs_at_least_one_gram() {
        let rules = rules();
        assert_eq!(transport_loss(1, 1, &rules), 1);
        assert_eq!(transport_loss(0, 1, &rules), 0);
        assert_eq!(transport_loss(100, 2, &rules), 8);
        assert!(transport_loss(120, 1, &rules) > 0);
        assert_eq!(
            delivered_after_loss(Grams::new(120), 1, &rules),
            Grams::new(116)
        );
    }

    #[test]
    fn the_trade_rules_decide_the_cut_taken_in_transit_and_at_the_gate() {
        // 路上损耗归零：只掉「至少一克」的底损，而不是默认规则下的四克。
        let poor = id(EntityKind::Location, 1);
        let mut free = world(&[(1, 1, 0), (2, 1, 2_000)]);
        free.rules.trade_loss_per_hop_bp = BasisPoints::new(0);
        assert_eq!(
            stock(&applied(&free), poor),
            119,
            "损耗份额为零，只剩运输本身必扣的那一克"
        );
        assert_eq!(
            stock(&applied(&world(&[(1, 1, 0), (2, 1, 2_000)])), poor),
            116,
            "默认规则仍按每跳四成损耗烧掉四克"
        );

        // 抽成归零：同样的货同样的价，国库收不到一分。
        let mut free = rules();
        free.trade_levy_per_hop_bp = BasisPoints::new(0);
        assert_eq!(
            levy_for(120, Money::new(20), 1, &free),
            Money::ZERO,
            "抽成比例为零就不收"
        );
        assert!(
            levy_for(120, Money::new(20), 1, &rules()) > Money::ZERO,
            "默认规则必须收得上来"
        );
    }

    #[test]
    fn a_cross_region_route_costs_more_than_a_local_one() {
        let local = hops_between(
            &world(&[(1, 1, 0), (2, 1, 1_000)]),
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
        )
        .expect("same region");
        let far = hops_between(
            &world(&[(1, 1, 0), (2, 4, 1_000)]),
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
        )
        .expect("cross region");
        assert_eq!(local, 1);
        assert!(far > local, "far {far} must cost more than local {local}");
        assert!(far <= MAX_HOPS);
    }

    #[test]
    fn a_highland_route_costs_more_than_the_same_manhattan_distance_on_the_coast() {
        let flat = world(&[(1, 1, 0), (2, 2, 1_000)]);
        let mut highland = flat.clone();
        let region = id(EntityKind::Region, 2);
        let region = highland
            .physical
            .regions
            .get_mut(&region)
            .expect("second region");
        region.climate_code = 10;
        region.y = 2;

        let flat_hops = hops_between(
            &flat,
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
        )
        .expect("flat route");
        let highland_hops = hops_between(
            &highland,
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
        )
        .expect("highland route");
        assert_eq!(flat_hops, 2, "同坐标、同气候：1 + 曼哈顿 0 的下限 1");
        assert!(
            highland_hops > flat_hops,
            "高地路线 {highland_hops} 应比同距离的平地 {flat_hops} 贵"
        );
        assert!(highland_hops <= 1 + MAX_EXTRA_HOPS);
    }

    #[test]
    fn the_levy_is_bounded_by_the_traded_value() {
        for hops in 1..=MAX_HOPS {
            let value = Money::new(120 * 20);
            let levy = levy_for(120, Money::new(20), hops, &rules());
            let cap = Money::new(value.get() * i64::from(hops) * LEVY_PER_HOP_BP / 10_000);
            assert!(levy <= cap, "levy {levy:?} over cap {cap:?}");
        }
        assert_eq!(levy_for(0, Money::new(20), 1, &rules()), Money::ZERO);
        assert_eq!(levy_for(120, Money::ZERO, 1, &rules()), Money::ZERO);
    }

    #[test]
    fn a_run_that_ships_pays_the_levy_into_the_treasury() {
        // 上面的界限是单次装运的界。这一支检查钱确实
        // 到账：一个悄悄停止收费的系统会满足上面每一条 `levy <= cap`
        // 断言，因为零在任何上限之下。国库从零开始，必须
        // 恰好以各次装运征税之和结束。
        let mut state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        // 抽成要有人出（JOB-0108）：出发地站一个带钱的居民，否则这一份根本收不上来，
        // 而「收不上来」和「收了但没人被扣」在国库读数上没法区分。
        let payer = id(EntityKind::Being, 1);
        state.society.beings.insert(
            payer,
            crate::state::Being {
                id: payer,
                name: "出发地居民".to_owned(),
                location: id(EntityKind::Location, 2),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        state.economy.purses.insert(payer, Money::new(500));
        assert_eq!(
            state.polity.treasury,
            Money::ZERO,
            "the arm starts with no money"
        );
        let changes = run(&state);
        let expected = Money::new(levy_for(120, Money::new(20), 1, &rules()).get());
        assert!(
            expected > Money::ZERO,
            "the fixture must levy something, or the arm proves nothing"
        );
        let mut charged = Money::ZERO;
        for change in changes.as_slice() {
            if let Mutation::AddPolityTreasury { delta } = change {
                charged = charged.checked_add(*delta).expect("treasury sum");
            }
        }
        assert_eq!(
            charged, expected,
            "the run did not charge the levy it computed"
        );
        let next = applied(&state);
        assert_eq!(
            next.polity.treasury, expected,
            "the levy never reached the treasury"
        );
        assert_eq!(
            next.economy.purses[&payer],
            Money::new(500 - expected.get()),
            "the levy came out of the payer's purse, not out of nowhere"
        );
    }

    #[test]
    fn only_markets_supply_grain() {
        // JOB-0047 让需求读取人而非账本。供给绝不能跟进：一个
        // 没有账本的地点什么都没收获，因此也没有东西可运。这一支
        // 通过给一个荒芜、无市场的地点一群*人群*并检查路线
        // 仍从市场通向它、绝不反向，来钉住这种不对称。
        let barren = id(EntityKind::Location, 1);
        let granary = id(EntityKind::Location, 2);
        let mut state = world(&[(2, 1, 2_000)]);
        let region = id(EntityKind::Region, 1);
        state.physical.locations.insert(
            barren,
            Location {
                id: barren,
                region,
                name: "barren".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::ZERO,
            },
        );
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            crate::state::Being {
                id: being,
                name: "castaway".to_owned(),
                location: barren,
                hunger: BasisPoints::new(9_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        // 荒芜地点有一个为零的无市场账本：它永远不可能成为盈余。
        let sites = demand_sites(&state);
        assert_eq!(
            sites.get(&barren).copied().unwrap_or_default().stock,
            Grams::ZERO,
            "a market-less place must read as empty, not as stocked"
        );
        let next = applied(&state);
        assert_eq!(
            stock(&next, granary),
            2_000 - MAX_SHIPMENT_PER_ROUTE.get(),
            "grain must leave the market, not arrive at it"
        );
        assert!(stock(&next, barren) > 0, "the barren site received nothing");
    }

    #[test]
    fn the_ledger_identity_holds_for_one_shipment() {
        let poor = id(EntityKind::Location, 1);
        let rich = id(EntityKind::Location, 2);
        let state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        let next = applied(&state);
        let shipped = 120;
        let delivered = stock(&next, poor);
        // 独立于状态钉住烧损，使一个把*shipped* 克记账的接收方
        // （凭空从运输成本里变出谷物）无法通过
        // 从账本读回自己的错误来满足下面的恒等式。
        assert_eq!(
            shipped - delivered,
            transport_loss(shipped, 1, &rules()),
            "the missing grams are exactly the transport loss of a one-hop route"
        );
        assert!(delivered > 0, "a one-hop route still delivers something");
        assert_eq!(
            stock(&next, rich) + stock(&next, poor) + transport_loss(shipped, 1, &rules()),
            2_000,
            "stock plus what burned must equal the pre-trade stock"
        );
        let rich_ledger = &next.economy.markets[&rich].goods[&GOOD];
        let poor_ledger = &next.economy.markets[&poor].goods[&GOOD];
        assert_eq!(rich_ledger.consumed_last, Grams::new(shipped));
        assert_eq!(poor_ledger.produced_last, Grams::new(delivered));
    }

    #[test]
    fn the_clearing_event_carries_the_run_totals() {
        let state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        let changes = run(&state);
        let event = changes
            .as_slice()
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .expect("a run that shipped appends one clearing event");
        assert_eq!(event.kind.as_str(), EVENT_KIND_TRADE_CLEARING);
        assert_eq!(event.payload.len(), CLEARING_PAYLOAD_LEN);
        let shipped = i64::from_le_bytes(event.payload.as_bytes()[0..8].try_into().expect("8"));
        let delivered = i64::from_le_bytes(event.payload.as_bytes()[8..16].try_into().expect("8"));
        let burned = i64::from_le_bytes(event.payload.as_bytes()[16..24].try_into().expect("8"));
        assert_eq!(shipped, 120);
        assert!(delivered < shipped);
        assert_eq!(shipped - delivered, burned);
    }

    #[test]
    fn trade_is_deterministic_across_runs() {
        let state = world(&[(1, 1, 0), (2, 1, 2_000), (3, 2, 0), (4, 2, 1_500)]);
        let left = applied(&state);
        let right = applied(&state);
        assert_eq!(
            crate::projection::state_hash(&left),
            crate::projection::state_hash(&right)
        );
    }

    #[test]
    fn one_market_is_never_stripped_below_its_target() {
        let rich = id(EntityKind::Location, 2);
        let state = world(&[(1, 1, 0), (2, 1, 700)]);
        let next = applied(&state);
        assert!(
            stock(&next, rich) >= target_stock(&next).get(),
            "a market must keep its target stock, got {}",
            stock(&next, rich)
        );
        assert!(stock(&next, rich) < 700);
        assert_eq!(next.meta.tick, Tick::new(5));
    }

    #[test]
    fn hunger_free_world_is_untouched() {
        // 完全没有市场：系统无物可读，且绝不能 panic。
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(1);
        let mut changes = ChangeSet::new();
        TradeSystem::new()
            .run(&context(&state), &mut changes)
            .expect("empty world");
        assert_eq!(changes.len(), 0);
        assert_eq!(BasisPoints::HUNDRED_PERCENT.get(), 10_000);
    }
}
