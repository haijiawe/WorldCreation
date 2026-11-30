//! 人口：出生与承载容量；死亡不在本系统。
//!
//! 每 [`RUN_EVERY_TICKS`] 个 tick，每个地点都可能获得 being。一次出生花费该地点
//! [`GoodId::GRAIN`](crate::state::GoodId::GRAIN) 账目中的谷物，并在同一份
//! 变更集里付讫，因此一个 tick 要么为子代供粮、要么拒绝出生：不存在
//! “being 已存在而谷物从未支出”的状态。
//!
//! # 各项上限
//!
//! 出生受五个相互独立的上限约束，它们都是普通整数：
//!
//! | 上限 | 常量/规则 | 读取 |
//! |---------|----------|-------|
//! | 居民数 | [`BREEDING_RESIDENTS`] | 该处必须至少站有两个活着的 being |
//! | 承载容量 | [`GRAIN_CAPACITY_PER_RESIDENT`] | `Location::food_capacity / 73` |
//! | 食物预算 | [`GRAIN_PER_NEW_BEING`] | 该地点谷物的 `stock / 73` |
//! | 年出生率 | [`BIRTHS_PER_MILLE_PER_YEAR`] | 每千人每年 9 个活产（瑞士 2024 参照） |
//! | 每日次数 | [`MAX_BIRTHS_PER_LOCATION_PER_RUN`] | 每次运行每地点至多一次 |
//!
//! 第一项是让承载容量成为真正上限的 *地板*。一次出生是一个
//! 已存在于某处的 being（见 [`BREEDING_RESIDENTS`]）；土地无法凭空铸造
//! 居民，而一处居民全部离开或死亡的地点没有
//! 人口可繁衍，无论其 `food_capacity` 允许多大 `room`。没有它，
//! 席位上限根本不成为上限：空谷中每个出生的 being 都会在下一个
//! tick 走开，谷的 `residents` 归零，同一份 `room` 在下一次运行
//! 再次被花掉——这是人口印刷机，而不是承载容量。
//!
//! 第一项是长期上限——土地按 [`GRAIN_CAPACITY_PER_RESIDENT`]（73 公斤）
//! 常备收获容量可承载多少居民。第二项是短期上限：只有账目中 *此刻* 有谷物，
//! 一次出生才付得起，这正是让种群曲线受食物限制、
//! 而非地图的纯函数的原因。第三项让一次运行不会在单个 tick 内填满
//! 整条山谷，因此食物盈余会分摊到多次运行，而不是一次用完。
//!
//! 两个克数常量是策略，不是测量：它们是本切片在
//! “土地能长这么多”与“这么多人”之间选择的换算。它们被命名并记录，
//! 使这一选择可被审查，而不是埋在一个表达式里。
//!
//! # 它写入什么
//!
//! 每次出生一个 [`Mutation::AddBeing`]，其 id 由
//! [`crate::society::being_id_after`] 从已在
//! [`crate::state::Society::beings`] 中的 beings 推导——绝不是计数器、哈希或时钟——外加
//! 每个为出生付过账的地点一个 [`Mutation::SetGoodStock`]。供粮被计入
//! 账目的 `consumed_last` 流，因为谷物确实离开了市场，而隐藏这一点的账目
//! 无法审计。`produced_last` 与 `price` 原样传递：本系统
//! 两者都不产生。
//!
//! # 它不写入什么
//!
//! 新生儿出生即 `alive`，而本系统没有任何把 `alive` 设为 `false` 的路径。死亡
//! 归 [`crate::systems::needs_system`]（饥饿）、[`crate::systems::aging_system`]
//! （寿终与粗死亡）、[`crate::systems::war_system`]（战死）与
//! [`crate::systems::exploration_system`]（探险死）所有；人口增长是加法，
//! 减法不在本系统。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, EventActor, Grams, KindId, Money, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::birth::{self, Sex};
use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::inheritance;
use crate::society::{
    NAME_SYLLABLES, NAME_SYLLABLES_PER_NAME, being_id_after, compose_name, population_at,
};
use crate::stage::anchor::{AnchorCause, AnchorLedger};
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_BORN;

/// 人口系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(11);

/// 多久考虑一次出生，单位为 tick：在默认时钟下每天一次。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 人口系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 添一个人要从本地市场拿出多少谷，单位**公斤**（食物的一单位就是一公斤，见
/// [`crate::economy::GoodSpec::mass_kg_per_unit`]）。
///
/// 这是**垫底口粮**，不是价钱：一个新生儿先要有一段时间的饭才活得下来，所以一次生育必须由
/// 真实余粮背书，而不是「来了第一把谷就生」。
///
/// # 1:1 重标（R9 第二阶段）
///
/// 旧值 64，注释写的是「64 克，约等于每天 4 克的两周口粮」——那是食物还叫「克」的年代。
/// 食物的一单位改成公斤之后（JOB-0099），同一个 64 就悄悄变成了 **64 公斤**，是原意的一千倍。
/// R9 第二阶段按同一句话重算：
///
/// ```text
/// 一人一天的谷口粮 = 0.2 公斤   （产量锚点见 HUNGER_PER_TICK）
/// 头一年           = 365 日
/// 一次生育垫底     = 0.2 × 365 = 73 公斤
/// ```
///
/// 一年而不是两周：新生儿在第一年里**不产出任何粮食**，全靠存量供养；两周的垫底粮只够他
/// 活到下一次收成之前，那不是「由真实余粮背书」，而是「谁先抢到一把谷谁就生」。一年这个
/// 口径与产量锚点是同一把尺子——这块地一年的产量正好养得起一个人一年，所以「多一个人」
/// 在账上就是「多一份一年的口粮」。
///
/// # R10 为什么不动它
///
/// R10 把 [`GRAIN_CAPACITY_PER_RESIDENT`] 改成 73（一人一年的口粮），与这个常数数值相同，
/// 但两者是**两个问题**：座位问「这块地一年产的口粮够几个人常年吃」，垫底粮问「添一个人
/// 之前账上要先有几年口粮」。曾被试过把这个常数降到 7（一个月）以拉开差距，实测六臂
/// `births` 从 1,038–1,745 全部顶到速率上限（每地点每天 4 个）——那不是「由余粮背书」，
/// 而是「速率上限背书」，所以回退。真正的差距由量级给出：一个地点 1,468 个座位，而市场
/// 里常年只有几百公斤谷，先耗尽的永远是后者。
pub const GRAIN_PER_NEW_BEING: Grams = Grams::new(73);

/// 一块地要留住一个常住居民，需要多少**年产量**，单位**公斤**。
///
/// 一个地点的长期人口上限是 `Location::food_capacity / GRAIN_CAPACITY_PER_RESIDENT` 人。
/// `food_capacity` 从 R10 起只有一个含义：这块土地**一年的谷物产量**（派生关系见
/// [`crate::economy::HARVEST_CAPACITY_DIVISOR`] 的那张表）。所以这个常数就是**一个人一年
/// 吃掉的谷**，不是别的折算系数。
///
/// # 1:1 重标（R10）
///
/// ```text
/// 一人一天的谷口粮 = 0.2 公斤              （见 needs_system::HUNGER_PER_TICK）
/// 一年              = 365 天
/// 每人每年的口粮   = 0.2 × 365 = 73 公斤
/// ```
///
/// 于是 800 mm 的地点（年产量 107,160 公斤）有 `107,160 / 73 = 1,468` 个座位，与「这块地
/// 的粮够养 1,468 人」是同一句话。这正是 R10 要修的那个矛盾：R9 读出的是 82 座，因为那时
/// `food_capacity` 同时被当成「两天的产量」和「长期容量」两件事——同一块地，粮食够养
/// 1,644 人，座位只给 82。
///
/// # 与 [`GRAIN_PER_NEW_BEING`] 的关系
///
/// 两者数值相同（都是一人一年的口粮 73 公斤），但回答**两个不同的问题**：座位问「这块地
/// 一年的产量够几个人常年吃」，垫底粮问「添一个人之前账上要先垫多少粮」。数值撞在一起是
/// 因为两把尺子都从同一个 1:1 锚点（0.2 公斤/日 × 365）推出来，不是巧合也不是偷懒。
///
/// 曾试过把垫底粮降到一个月（7 公斤）以拉开两者差距，实测六臂 `births` 全部顶到速率上限
/// （每地点每天 4 个）——那时生育由「速率上限」背书而不是「真实余粮」背书，违背了这条常数
/// 的本意，所以回退到 73。真正的约束差距由量级给出：一个地点约 1,468 个座位，而市场里常年
/// 只有几百公斤谷，先耗尽的永远是后者。
///
/// # 这个数没有调过
///
/// 它是从 1:1 锚点推出来的，不是为了让六臂好看而试出来的：0.2 公斤/日来自
/// [`crate::systems::needs_system::HUNGER_PER_TICK`]（一天 120 基点即一天 0.2 公斤），365 是
/// 一年的天数，两者都是既成事实。R9 的 8 公斤同样不是调出来的，它只是把 `food_capacity`
/// 当成了两天产量。R10 换掉的是**字段语义**，不是这把尺子。
pub const GRAIN_CAPACITY_PER_RESIDENT: Grams = Grams::new(73);

/// 每千人每年的活产数（粗出生率，‰/年）。
///
/// 现实参照：瑞士 2024 年粗出生率 **8.7‰**（World Bank WDI / FRED
/// `SPDYNCBRTINCHE`，2024）。这里是整数规则，取四舍五入后的 **9‰**；测试从
/// `tests/data/demography_switzerland_2024.json` 反算这个整数，改常数会先红。
///
/// 28 人一年期望 `28 × 9 / 1000 = 0.252` 个出生。旧行为是“每地点每天最多
/// 4 个”，14 个地点在 42 天里把 28 人推到 1,299 人；这个常数是那条爆炸曲线
/// 的直接替代，不是又一层速率上限。
pub const BIRTHS_PER_MILLE_PER_YEAR: u32 = 9;

/// 单个地点在一次运行中最多生育几次。
///
/// 现实出生率已经很小；这里保留一个硬上限，防止未来把年率调高时同一个
/// 地点在一天里生出一代人。一次运行至多一个。
pub const MAX_BIRTHS_PER_LOCATION_PER_RUN: u32 = 1;

/// 把“每千人每年”的出生率折成“这个地点今天生一个”的百万分概率。
///
/// `residents` 是该地点的总人口（不是只数育龄者：粗出生率的分母是全体人口）。
/// `days_per_year` 为 0 时按 365 兜底。结果夹在 `0..=1_000_000`，因此
/// 一个地点一天最多只有一次抽签，不会因为调高规则而溢出。
#[must_use]
pub fn birth_chance_per_million(
    residents: u32,
    births_per_mille_per_year: u32,
    days_per_year: u32,
) -> u32 {
    let days = u64::from(if days_per_year == 0 {
        365
    } else {
        days_per_year
    });
    let raw = u64::from(residents)
        .saturating_mul(u64::from(births_per_mille_per_year))
        .saturating_mul(1_000_000)
        / (1_000_u64.saturating_mul(days));
    u32::try_from(raw.min(1_000_000)).unwrap_or(1_000_000)
}

/// 有“转折”命运锚点的地点，出生概率翻倍；没有锚点或锚点不是转折时原样返回。
///
/// 这是“命运推动”的唯一入口：概率仍然由现实出生率给出，命运只做一个
/// 有界的乘二，不另造一条随机率。翻倍后同样夹在 `0..=1_000_000`。
#[must_use]
pub fn birth_chance_with_fate(base: u32, has_turning_anchor: bool) -> u32 {
    if has_turning_anchor {
        base.saturating_mul(2).min(1_000_000)
    } else {
        base
    }
}

/// 在一组非负权重里按累计区间选一个下标。
///
/// `roll` 必须落在 `[0, sum(weights))`；超出时返回最后一个非零权重或 0。
/// 所有重量为 0 时返回 0，调用方必须先处理“无法选择”的退化情况。
#[must_use]
fn weighted_index(weights: &[u32], roll: u64) -> usize {
    let mut cumulative = 0_u64;
    let mut last_non_zero = 0_usize;
    for (index, weight) in weights.iter().copied().enumerate() {
        if weight == 0 {
            continue;
        }
        last_non_zero = index;
        cumulative = cumulative.saturating_add(u64::from(weight));
        if roll < cumulative {
            return index;
        }
    }
    last_non_zero
}

/// 按母亲年龄别生育率权重选一个母亲。
///
/// 选择复用“这个地点今天已经出生”的那次抽签：条件分布 `roll ∈ [0, chance)` 是均匀的，
/// 把它按 `total_weight / chance` 放大后仍是 `[0, total_weight)` 上的均匀值。因此不额外消耗
/// RNG，出生时刻/数量与 R24 逐位不变，只有母亲 id 会变。
fn choose_mother(mothers: &[(EntityId, u32)], selection_roll: u64, ordinal: usize) -> EntityId {
    if mothers.len() == 1 {
        return mothers[0].0;
    }
    let weights: Vec<u32> = mothers.iter().map(|(_, weight)| *weight).collect();
    let total: u64 = weights.iter().map(|weight| u64::from(*weight)).sum();
    if total == 0 {
        return mothers[ordinal % mothers.len()].0;
    }
    mothers[weighted_index(&weights, selection_roll % total)].0
}

/// 母亲候选的权重总和；0 表示没有可用的年龄权重。
fn mother_weight_total(mothers: &[(EntityId, u32)]) -> u64 {
    mothers.iter().map(|(_, weight)| u64::from(*weight)).sum()
}

/// 父亲选择：母亲有有效配偶且配偶在本地点合格父亲时优先配偶，否则退回旧轮转。
fn choose_father(
    fathers: &[EntityId],
    state: &crate::state::WorldState,
    mother: EntityId,
    ordinal: usize,
) -> EntityId {
    if let Some(spouse) = crate::family::spouse_of(state, mother)
        && fathers.contains(&spouse)
    {
        return spouse;
    }
    fathers[ordinal % fathers.len()]
}

/// 一个地点在能增长之前所需的居民数：两个。
///
/// 这是承载容量之下的地板，它让容量成为
/// *土地* 的上限，而不是单个变更集的上限。出生不是挨着粮仓创造出来的；
/// 它由已经住在那里的人创造，因此无人（或只有
/// 一个居民）的地点无论账目中堆了多少谷物、
/// `food_capacity` 允许多大 `room`，都无法增长。
///
/// 两个是最小的诚实数字：需要一对才能生育。它刻意等于
/// [`crate::cognition::SOCIAL_MIN_ALIVE_AT_LOCATION`]——这个世界仍然称之为
/// 社交的最小人群——但这两个常量回答不同的问题（谁能繁衍 vs. 谁
/// 能社交），并保持分离，以免其中任一随另一个静默漂移。
pub const BREEDING_RESIDENTS: u32 = 2;

/// 新生儿起步时的饥饿度：无。
pub const NEWBORN_HUNGER: BasisPoints = BasisPoints::new(0);

/// 新生儿起步时的能量：满。
pub const NEWBORN_ENERGY: BasisPoints = BasisPoints::HUNDRED_PERCENT;

/// 为出生付账所用的 good。
pub const GOOD: GoodId = GoodId::GRAIN;

/// `being.born` 事件 payload 的字节大小：`tick(8) newborn(16)`。
///
/// 该事件的 subject 是 being 出生的 **地点**，而不是 being：
/// applier 只接受在 tick 前状态中已存在的事件 subject，而
/// 本 tick 出生的 being 不是。因此 payload 在 tick 之外携带新生儿的裸
/// [`world_domain::EntityId`]（16 个小端字节）。
pub const BIRTH_PAYLOAD_LEN: usize = 24;

/// 每个新生儿名字抽取的音节数。
const SYLLABLE_COUNT: u32 = NAME_SYLLABLES.len() as u32;

/// 人口系统的静态描述。
///
/// 它从物理世界读取各地点的承载容量，从经济读取
/// 一次出生必须支付的谷物，从社会读取已住在那里的居民；它写入
/// 社会（每次出生一个新 being）与经济（这些出生消耗的谷物）。
///
/// 出生时要给孩子一笔钱（JOB-0111）：不能凭空印，只能从同地点育龄长辈的钱包里分出一小笔
/// （[crate::inheritance::newborn_gift]）。所以它读 Economy 的钱包表，也写钱包表——但只写
/// 两个已有钱包：长辈的（扣）与新生儿的（进），总量一分不增。
///
/// 它还读取 [`StateLens::Narrative`] 的命运锚点：有“转折”开放锚点的地点，
/// 当日出生概率翻倍；这个读取不写锚点，避免人口系统与命运系统互相驱动。
///
/// 它还写入 [`StateLens::Narrative`]：每次出生追加一个 `being.born` 事件。
/// subject 是出生地点，因为新生儿在 tick 前状态中不存在，
/// 而 applier 拒绝关于悬空实体的事件；新生儿的 id 改为在
/// payload 中传递（见 [`BIRTH_PAYLOAD_LEN`]）。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Economy,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Economy, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 通过为出生供粮来增长人口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopulationSystem {
    /// 这个系统使用的年出生率（‰/年）。默认 [`BIRTHS_PER_MILLE_PER_YEAR`]；
    /// 测试可以显式抬高它来验证出生账目，而不改全局常数。
    birth_per_mille_per_year: u32,
}

impl PopulationSystem {
    /// 创建使用现实参照出生率的系统。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            birth_per_mille_per_year: BIRTHS_PER_MILLE_PER_YEAR,
        }
    }

    /// 用一个显式年出生率创建系统。
    ///
    /// 只给测试与诊断用：默认注册表永远用 [`Self::new`]。把率调到 1,000,000
    /// 可以让“每个合格地点每天一定生一个”，从而把出生账目与概率分开测。
    #[must_use]
    pub const fn with_birth_rate_per_mille(birth_per_mille_per_year: u32) -> Self {
        Self {
            birth_per_mille_per_year,
        }
    }

    /// 这个系统使用的年出生率。
    #[must_use]
    pub const fn birth_rate_per_mille_per_year(&self) -> u32 {
        self.birth_per_mille_per_year
    }
}

impl Default for PopulationSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl System for PopulationSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 本次运行已占用的出生数。id 本身由状态推导
        // （见 [`crate::society::being_id_after`]）；该偏移只是让单个
        // 变更集的出生保持稠密，并随运行结束而消失。
        let mut births = 0_u64;
        // 每个长辈这一 tick 一共要给出多少（JOB-0111）。一个地点一天可能生好几个，若每个
        // 孩子都对着父母的原始余额算，父母会被写成好几笔、applier 直接判重复写；所以先在
        // 这里累加，run 末尾统一写一次。
        let mut gifts: BTreeMap<EntityId, Money> = BTreeMap::new();

        // 命运锚点账本：本系统只读它，不写。每天折叠一次，而不是每个地点折一次。
        let anchors = AnchorLedger::fold(cx.state, cx.tick);

        for (location_id, location) in &cx.state.physical.locations {
            let residents = population_at(cx.state, *location_id);
            // 能生的人不是「有人住」而是「有育龄的人住」：孩子和过了育龄的人不生（JOB-0101）。
            let breeders = crate::aging::fertile_at(cx.state, *location_id);
            // 土地不能铸造居民：居民少于一对可繁殖者的地点
            // 无人可供增长，因此其食物容量允许的 `room` 不会被花掉。
            if breeders < usize::try_from(cx.state.rules.breeding_residents).unwrap_or(usize::MAX) {
                continue;
            }
            let ledger = existing_ledger(cx.state, *location_id);
            let room = capacity_for(location.food_capacity).saturating_sub(residents);
            if room == 0 {
                continue;
            }
            // 食物与容量先过关，再掷“今天生不生”。先掷会把“没饭也生”的账
            // 记在概率上；这里宁可少抽一次，也不让一次出生没有粮食背书。
            if affordable_births(ledger.stock) == 0 {
                continue;
            }

            // 谁掏这一笔：同地点、活着、还在育龄的人，按 id 升序（BTreeMap 的遍历序，
            // 确定性由此而来）。R19：父母必须一男一女；没有出生台账的人不能当父母。
            let fathers: Vec<EntityId> = cx
                .state
                .society
                .beings
                .values()
                .filter(|being| {
                    being.alive
                        && being.location == *location_id
                        && crate::aging::is_fertile(cx.state, being.id)
                        && cx
                            .state
                            .society
                            .births
                            .get(&being.id)
                            .is_some_and(|record| record.sex == Sex::Male)
                })
                .map(|being| being.id)
                .collect();
            let mothers: Vec<(EntityId, u32)> = cx
                .state
                .society
                .beings
                .values()
                .filter(|being| {
                    being.alive
                        && being.location == *location_id
                        && crate::aging::is_fertile(cx.state, being.id)
                        && cx
                            .state
                            .society
                            .births
                            .get(&being.id)
                            .is_some_and(|record| record.sex == Sex::Female)
                })
                .map(|being| (being.id, crate::aging::fertility_weight(cx.state, being.id)))
                .collect();
            if fathers.is_empty() || mothers.is_empty() {
                continue;
            }

            // “命运推动”：地点里有育龄者持有“转折”开放锚点时，出生概率翻倍。
            let turning = fathers
                .iter()
                .chain(mothers.iter().map(|(mother, _)| mother))
                .any(|parent| {
                    anchors
                        .open_for(*parent)
                        .is_some_and(|record| record.cause == AnchorCause::Turning)
                });
            let base = birth_chance_per_million(
                residents,
                self.birth_per_mille_per_year,
                cx.state.rules.days_per_year,
            );
            let chance = birth_chance_with_fate(base, turning);
            let roll = cx
                .rng
                .stream(*location_id, Purpose::Population)
                .next_u32_below(1_000_000)
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            if roll >= chance {
                continue;
            }

            let count = room
                .min(affordable_births(ledger.stock))
                .min(MAX_BIRTHS_PER_LOCATION_PER_RUN);
            if count == 0 {
                continue;
            }
            // 把“已出生”的条件抽签放大到母亲权重区间；chance > 0，因为 roll < chance。
            let mother_total = mother_weight_total(&mothers);
            let base_mother_roll = u64::from(roll)
                .saturating_mul(mother_total)
                .saturating_div(u64::from(chance.max(1)));

            for slot in 0..count {
                let slot_index = usize::try_from(slot).unwrap_or(usize::MAX);
                let id = being_id_after(cx.state, births);
                let name = newborn_name(cx, id)?;
                let day_index = usize::try_from(crate::culture::day_of(cx.state, cx.tick))
                    .unwrap_or(usize::MAX);
                let mother = choose_mother(
                    &mothers,
                    base_mother_roll.saturating_add(
                        u64::try_from(slot_index)
                            .unwrap_or(u64::MAX)
                            .saturating_mul(1_000_003),
                    ),
                    day_index.saturating_add(slot_index).saturating_add(1),
                );
                let father = choose_father(
                    &fathers,
                    cx.state,
                    mother,
                    day_index.saturating_add(slot_index),
                );
                let father_virtue = cx
                    .state
                    .society
                    .births
                    .get(&father)
                    .map_or(0, |record| record.ancestral_virtue);
                let mother_virtue = cx
                    .state
                    .society
                    .births
                    .get(&mother)
                    .map_or(0, |record| record.ancestral_virtue);
                let father_deeds = birth::parent_deeds(&anchors, father);
                let mother_deeds = birth::parent_deeds(&anchors, mother);
                let ancestral_virtue = birth::inherited_virtue(
                    father_virtue,
                    mother_virtue,
                    father_deeds,
                    mother_deeds,
                );
                let record =
                    birth::newborn_record(cx.state, cx.tick, id, father, mother, ancestral_virtue)
                        .map_err(|source| SystemError::Failed {
                            system: SYSTEM_ID,
                            detail: source.to_string(),
                        })?;
                out.push(Mutation::AddBeing {
                    id,
                    name,
                    location: *location_id,
                    hunger: NEWBORN_HUNGER,
                    energy: NEWBORN_ENERGY,
                });
                out.push(Mutation::SetBeingBirth { id, record });
                // 孩子的那一笔由母亲给：读母亲当前余额，减掉本 tick 已经给出去的，
                // 按十分之一且封顶算。母亲一分没有，孩子就拿零文——不印钞。
                let purse = cx
                    .state
                    .economy
                    .purses
                    .get(&mother)
                    .copied()
                    .unwrap_or(Money::ZERO);
                let already = gifts.get(&mother).copied().unwrap_or(Money::ZERO);
                let left = Money::new(purse.get().saturating_sub(already.get()).max(0));
                let gift = inheritance::newborn_gift(left);
                if gift.get() > 0 {
                    gifts.insert(mother, Money::new(already.get().saturating_add(gift.get())));
                    out.push(Mutation::SetBeingPurse { id, value: gift });
                }
                // 出生记录。每个 being 一条事件，因此编年史的 `births` 字段
                // 是出生的 being 数量，而不是发生过出生的地点数量。
                let kind = KindId::new(EVENT_KIND_BEING_BORN).map_err(|source| {
                    SystemError::InvalidChange {
                        system: SYSTEM_ID,
                        detail: source.to_string(),
                    }
                })?;
                let mut payload = Vec::with_capacity(BIRTH_PAYLOAD_LEN);
                payload.extend_from_slice(&cx.tick.get().to_le_bytes());
                payload.extend_from_slice(&id.raw().to_le_bytes());
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), *location_id)
                        .with_payload(Payload::new(payload)),
                });
                births = births.saturating_add(1);
            }

            let cost = Grams::new(GRAIN_PER_NEW_BEING.get().saturating_mul(i64::from(count)));
            let stock = Grams::new(ledger.stock.get().saturating_sub(cost.get()).max(0));
            let consumed = Grams::new(ledger.consumed_last.get().saturating_add(cost.get()));
            out.push(Mutation::SetGoodStock {
                location: *location_id,
                good: GOOD,
                stock,
                produced_last: ledger.produced_last,
                consumed_last: consumed,
            });
        }

        // 长辈的钱包：一 tick 一个人只写一次，读原始余额减去这一 tick 给出去的总数。
        for (parent, given) in gifts {
            let purse = cx
                .state
                .economy
                .purses
                .get(&parent)
                .copied()
                .unwrap_or(Money::ZERO);
            out.push(Mutation::SetBeingPurse {
                id: parent,
                value: Money::new(purse.get().saturating_sub(given.get()).max(0)),
            });
        }
        Ok(())
    }
}

/// 一个地点的常驻人口上限：`food_capacity` 除以 [`GRAIN_CAPACITY_PER_RESIDENT`]。
///
/// 这是全仓唯一一处把「这块地一年产多少粮」换算成「能养几口人」的地方，所以它是公开的：
/// [`crate::systems::movement_system`] 判一个人能不能走进某个地点时问的是同一个问题，
/// [`crate::systems::nature_life_system`] 的迁徙目标也问它。若各写一份，就会出现「生育
/// 规则认为此地已满、迁徙规则却还往里送人」这种自相矛盾。
#[must_use]
pub fn capacity_for(food_capacity: Grams) -> u32 {
    let per_resident = GRAIN_CAPACITY_PER_RESIDENT.get().max(1);
    let residents = food_capacity.get().max(0) / per_resident;
    u32::try_from(residents).unwrap_or(u32::MAX)
}

/// `stock` 克在 [`GRAIN_PER_NEW_BEING`] 每人的标准下能支付多少次出生。
fn affordable_births(stock: Grams) -> u32 {
    let cost = GRAIN_PER_NEW_BEING.get().max(1);
    let births = stock.get().max(0) / cost;
    u32::try_from(births).unwrap_or(u32::MAX)
}

/// `location` 当前拥有的谷物账目，或一个空账目。
fn existing_ledger(state: &WorldState, location: EntityId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GOOD))
        .copied()
        .unwrap_or_default()
}

/// 为新生儿 `id` 组合一个名字。
///
/// 该流以新 being 自身的 id 为键，因此名字是
/// `(world_seed, tick, system, entity, purpose)` 的纯函数，同一世界的两次运行
/// 会一致，而名字从不被存为输入。
fn newborn_name(cx: &SystemContext<'_>, id: EntityId) -> Result<String, SystemError> {
    let mut stream = cx.rng.stream(id, Purpose::Name);
    let mut syllables = [0u32; NAME_SYLLABLES_PER_NAME];
    for slot in &mut syllables {
        *slot = stream
            .next_u32_below(SYLLABLE_COUNT)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
    }
    Ok(compose_name(&syllables))
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::birth::{BirthRecord, Sex};
    use crate::state::{Being, Location, Market, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// 五个座位折成 R10 的年产量口径：`5 × 73`。
    const SEATS_5: i64 = 365;

    /// 二十个座位折成 R10 的年产量口径：`20 × 73`。
    const SEATS_20: i64 = 1_460;

    #[test]
    fn weighted_mother_selection_respects_age_weights_and_never_picks_zero() {
        let weights = [10_u32, 100, 0];
        assert_eq!(weighted_index(&weights, 0), 0);
        assert_eq!(weighted_index(&weights, 9), 0);
        assert_eq!(weighted_index(&weights, 10), 1);
        assert_eq!(weighted_index(&weights, 109), 1);
        assert_eq!(weighted_index(&weights, 110), 1, "越界落到最后一个非零");
        assert_eq!(weighted_index(&[0, 0, 0], 0), 0, "全零时不空选");
        assert_ne!(weighted_index(&weights, 10), 2, "零权重永不被选中");
    }

    /// 一个没有物理食物储备的测试地点：出生由市场支付，不从这里支付。
    fn location(id: EntityId, region: EntityId, capacity: i64) -> Location {
        Location {
            id,
            region,
            name: "L".to_owned(),
            food_stock: Grams::ZERO,
            food_capacity: Grams::new(capacity),
            regen_per_tick: Grams::ZERO,
        }
    }

    /// 一个世界，含 `count` 个容量为 `capacity` 克的地点，全部持有 `grain` 克，
    /// 并在第一个地点放 `residents` 个 beings。
    ///
    /// 居民获得 id `1..=residents`，这正是下一个出生 id 可推导的原因：
    /// 见 [`crate::society::next_being_id`]。
    fn state(count: usize, capacity: i64, grain: i64, residents: u32) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: [(
                    region_id,
                    Region {
                        id: region_id,
                        name: "R".to_owned(),
                        climate_code: 8,
                        food_capacity: Grams::new(capacity),
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: (1..=count)
                    .map(|index| {
                        let location_id = id(
                            EntityKind::Location,
                            u128::try_from(index).expect("small index"),
                        );
                        (location_id, location(location_id, region_id, capacity))
                    })
                    .collect(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for location_id in state.physical.locations.keys().copied().collect::<Vec<_>>() {
            let mut market = Market::new(location_id);
            market.goods.insert(
                GOOD,
                GoodLedger {
                    stock: Grams::new(grain),
                    ..GoodLedger::default()
                },
            );
            state.economy.markets.insert(location_id, market);
        }
        let first = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("at least one location");
        // R19：测试里的居民也得有出生台账，否则没有性别、不能当父母。
        // 年纪统一 20 岁，性别按 id 奇偶一男一女；八字用第 0 天正子时。
        let test_bazi =
            crate::birth::bazi_for_day(&state, 0, 0, 0).expect("test chart for day zero");
        for counter in 1..=u128::from(residents) {
            let being_id = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("being {counter}"),
                    location: first,
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.births.insert(
                being_id,
                BirthRecord {
                    birth_day: -20 * i64::from(state.rules.days_per_year),
                    birth_hour: 0,
                    birth_minute: 0,
                    sex: if counter % 2 == 0 {
                        Sex::Female
                    } else {
                        Sex::Male
                    },
                    father: None,
                    mother: None,
                    ancestral_virtue: 0,
                    bazi: test_bazi,
                    household_id: 0,
                },
            );
        }
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    fn run(state: &WorldState, tick: u64) -> ChangeSet {
        let mut changes = ChangeSet::new();
        // 大多数出生账目测试只关心“生不生得起/记不记得住”，不关心概率；
        // 把率拉到 1,000,000‰/年等于“每天每个合格地点必生一个”，让
        // 概率分支与账目分支分开。现实率由 `new()` 与校准测试单独钉。
        PopulationSystem::with_birth_rate_per_mille(1_000_000)
            .run(&context(state, tick), &mut changes)
            .expect("population run");
        changes
    }

    fn births(changes: &ChangeSet) -> Vec<(EntityId, EntityId)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddBeing {
                    id,
                    location,
                    hunger,
                    energy,
                    ..
                } => {
                    assert_eq!(*hunger, NEWBORN_HUNGER, "a newborn starts unhungry");
                    assert_eq!(*energy, NEWBORN_ENERGY, "a newborn starts rested");
                    Some((*id, *location))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_breeding_pair_rule_decides_whether_a_place_grows() {
        // 默认要一对育龄居民才生：一个人守着满仓粮食也不会添丁。
        let lonely = state(1, 1_600, 128, 1);
        assert!(
            births(&run(&lonely, 24)).is_empty(),
            "一个人不算一对，地不会自己添人"
        );
        // 把门槛降到一个人：单人仍然无偶，R19 不会凭空生出另一半；两人一男一女才生。
        let mut one = state(1, 1_600, 128, 1);
        one.rules.breeding_residents = 1;
        assert!(
            births(&run(&one, 24)).is_empty(),
            "门槛再低，单人也没有配偶"
        );
        // 反过来把门槛抬到三个人：两个人也不生。
        let pair = state(1, 1_600, 128, 2);
        assert!(!births(&run(&pair, 24)).is_empty(), "默认两人可生");
        let mut crowded = state(1, 1_600, 128, 2);
        crowded.rules.breeding_residents = 3;
        assert!(births(&run(&crowded, 24)).is_empty(), "门槛抬到三人就不生");
    }

    #[test]
    fn every_birth_emits_a_birth_event_at_the_location() {
        // 一个地点只能从已在其上的居民增长（BREEDING_RESIDENTS），因此
        // 山谷以一对可繁殖者起步；现实率下一天至多一个。
        let state = state(1, SEATS_20, 146, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        let location = id(EntityKind::Location, 1);
        let born = births(&changes);
        assert_eq!(born.len(), 1);

        let drafts: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(drafts.len(), born.len(), "one event per birth, no more");

        for draft in &drafts {
            assert_eq!(draft.kind.as_str(), EVENT_KIND_BEING_BORN);
            // 新生儿在 tick 前状态中尚不存在，因此事件被归档
            // 在它出生的地点名下。
            assert_eq!(draft.subject, location, "the subject is the birthplace");
            assert_eq!(
                draft.payload.as_bytes().len(),
                BIRTH_PAYLOAD_LEN,
                "tick(8) id(16)"
            );
            assert_eq!(
                u64::from_le_bytes(draft.payload.as_bytes()[0..8].try_into().expect("8")),
                24,
                "the payload carries the tick of birth"
            );
            let carried =
                u128::from_le_bytes(draft.payload.as_bytes()[8..24].try_into().expect("16"));
            assert!(
                born.iter().any(|(id, _)| id.raw() == carried),
                "the payload names the newborn {carried}, one of {:?}",
                born.iter().map(|(id, _)| id.raw()).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_birth_deducts_its_grain_cost() {
        // 73 公斤谷正好供一个孩子；地点每天至多生一个。
        let state = state(1, SEATS_20, 146, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert_eq!(
            births(&changes).len(),
            1,
            "73 kg funds exactly one birth; the day's cap is one"
        );
        let paid: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetGoodStock {
                    stock,
                    consumed_last,
                    ..
                } => Some((stock.get(), consumed_last.get())),
                _ => None,
            })
            .collect();
        assert_eq!(
            paid,
            vec![(73, 73)],
            "73 kg leaves the ledger and is recorded as consumed"
        );
    }

    #[test]
    fn a_birth_carries_a_birth_record_with_both_parents() {
        // R19：同一个 change set 里，AddBeing 之后必须跟 SetBeingBirth；
        // 父母是一男一女（测试夹具 id 1 男、id 2 女），祖德 0。
        let mut state = state(1, SEATS_20, 146, BREEDING_RESIDENTS);
        for record in state.society.births.values_mut() {
            record.household_id = 3;
        }
        let changes = run(&state, 24);
        let born = births(&changes);
        assert_eq!(born.len(), 1, "one birth");
        let record = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetBeingBirth { id, record } if *id == born[0].0 => Some(*record),
                _ => None,
            })
            .expect("the newborn has a birth record in the same change set");
        assert_eq!(record.father, Some(id(EntityKind::Being, 1)));
        assert_eq!(record.mother, Some(id(EntityKind::Being, 2)));
        assert_eq!(record.ancestral_virtue, 0);
        // tick 24 是第 1 天的开始；测试时钟 24 tick/日、1 tick/小时。
        assert_eq!(record.birth_day, 1);
        assert_eq!(record.birth_hour, 0);
        assert_eq!(record.birth_minute, 0);
        // 性别由父母八字 + 祖德给出；这一条不强求男或女，只要求是合法值。
        assert!(matches!(record.sex, Sex::Female | Sex::Male));
        assert!(!record.has_no_parent_record(), "a native child has parents");
        assert_eq!(record.household_id, 3, "R22：新生儿继承母亲的出生户");
        assert_eq!(
            record.bazi,
            crate::birth::bazi_for_day(
                &state,
                record.birth_day,
                record.birth_hour,
                record.birth_minute
            )
            .expect("the newborn chart recomputes")
        );
    }

    #[test]
    fn no_grain_means_no_birth_and_no_write() {
        // 72 公斤差一公斤才够一个人：什么也不会发生，连空账本写入都没有。
        // 这里有育龄的一对，所以唯一能拒绝生育的就是粮食。
        let state = state(1, SEATS_20, 72, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert!(
            changes.is_empty(),
            "an unaffordable birth is not half-written"
        );
    }

    #[test]
    fn the_carrying_capacity_caps_births() {
        // 五个座位（5 × 73 公斤年产量），这里已经住了四个。
        let state = state(1, SEATS_5, 10_000, 4);
        let changes = run(&state, 24);
        assert_eq!(births(&changes).len(), 1, "one seat left in the valley");
    }

    #[test]
    fn the_rate_limit_caps_births() {
        // 空间与谷物够数千人，但单次运行只能增加四个。
        let state = state(1, 100_000, 100_000, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert_eq!(
            births(&changes).len(),
            usize::try_from(MAX_BIRTHS_PER_LOCATION_PER_RUN).expect("small constant")
        );
    }

    #[test]
    fn births_take_consecutive_ids_after_the_highest_existing_one() {
        // 七个 beings 已持有 id 1..=7，因此接下来出生的是 8；id 由
        // 地图推导，绝不重新发放，也绝不由本系统选择。
        let state = state(1, SEATS_20, 146, 7);
        let changes = run(&state, 24);
        let counters: Vec<u128> = births(&changes)
            .iter()
            .map(|(being, _)| being.counter())
            .collect();
        assert_eq!(counters, vec![8]);
        for (being, _) in births(&changes) {
            assert_eq!(being.kind(), EntityKind::Being);
        }
    }

    #[test]
    fn a_birth_is_paid_at_the_location_the_child_is_born_into() {
        // 两个地点，只有第一个有储备：第二个无法资助任何人，也绝不能被
        // 为第一个地点的孩子扣账。居民都住在第一个地点。
        let mut state = state(2, 1_600, 0, BREEDING_RESIDENTS);
        let first = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("at least one location");
        state
            .economy
            .markets
            .get_mut(&first)
            .expect("market")
            .goods
            .get_mut(&GOOD)
            .expect("grain ledger")
            .stock = Grams::new(146);
        let changes = run(&state, 24);
        let locations: Vec<EntityId> = births(&changes).into_iter().map(|(_, at)| at).collect();
        assert_eq!(locations, vec![first]);
        let charged: Vec<EntityId> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetGoodStock { location, .. } => Some(*location),
                _ => None,
            })
            .collect();
        assert_eq!(charged, vec![first], "only the funding location is debited");
    }

    #[test]
    fn births_never_kill_anyone() {
        let state = state(1, 1_600, 1_000, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetBeingAlive { .. })),
            "death stays owned by needs_system"
        );
    }

    #[test]
    fn a_birth_keeps_the_ledger_flows_and_price_of_the_market() {
        let mut state = state(1, SEATS_20, 146, BREEDING_RESIDENTS);
        let first = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("at least one location");
        let ledger = state
            .economy
            .markets
            .get_mut(&first)
            .expect("market")
            .goods
            .get_mut(&GOOD)
            .expect("grain ledger");
        ledger.produced_last = Grams::new(40);
        ledger.consumed_last = Grams::new(5);
        let changes = run(&state, 24);
        let written = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetGoodStock {
                    produced_last,
                    consumed_last,
                    ..
                } => Some((produced_last.get(), consumed_last.get())),
                _ => None,
            })
            .expect("the funding location is written");
        assert_eq!(
            written,
            (40, 5 + 73),
            "flows accumulate, they are not reset"
        );
    }

    #[test]
    fn the_registry_accepts_the_population_system_with_its_daily_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(PopulationSystem::new())])
                .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = PopulationSystem::new();
        assert!(!system.meta().parallel_safe, "births are not parallel safe");
        assert!(
            META.cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS))),
            "the first run happens one day in"
        );
    }

    #[test]
    fn the_capacity_and_cost_constants_are_the_documented_ones() {
        assert_eq!(GRAIN_PER_NEW_BEING.get(), 73);
        assert_eq!(GRAIN_CAPACITY_PER_RESIDENT.get(), 73);
        assert_eq!(MAX_BIRTHS_PER_LOCATION_PER_RUN, 1);
        assert_eq!(BREEDING_RESIDENTS, 2);
        // 座位 = 年产量 ÷ 73。800 mm 的温带地点年产 107,164 公斤 → 1,468 座：
        // 这就是 brief 里「17.86 ha 一年产 120 吨、够养 1,644 人」在本仓每地点 17.86 ha
        // 的口径下的值（brief 的 1,644 用的是 0.2 公斤/日与 120 吨年产量）。
        assert_eq!(capacity_for(Grams::new(107_164)), 1_468);
        assert_eq!(capacity_for(Grams::new(120_000)), 1_643);
        assert_eq!(capacity_for(Grams::new(73)), 1);
        assert_eq!(capacity_for(Grams::new(72)), 0);
        assert_eq!(capacity_for(Grams::ZERO), 0);
    }

    #[test]
    fn an_empty_location_grows_no_one_however_much_grain_it_holds() {
        // 本测试钉住的 bug：一个谷物盈余的空谷过去每天铸造四个
        // beings，而它们在下一个 tick 就走开，于是同一份 `room` 被反复花掉。
        // 无人站立的土地无人可供增长。
        let state = state(1, 100_000, 100_000, 0);
        let changes = run(&state, 24);
        assert!(
            changes.iter().all(|mutation| !matches!(
                mutation,
                Mutation::AddBeing { .. }
                    | Mutation::AppendEvent { .. }
                    | Mutation::SetGoodStock { .. }
            )),
            "an empty location must not give birth, chronicle it or spend grain, got {changes:?}"
        );
        assert!(
            births(&changes).is_empty(),
            "no being is born out of nobody"
        );
    }

    #[test]
    fn a_single_resident_cannot_grow_the_valley() {
        let state = state(1, 100_000, 100_000, 1);
        let changes = run(&state, 24);
        assert!(
            births(&changes).is_empty(),
            "one resident is not a breeding pair, so the valley cannot grow"
        );
    }

    #[test]
    fn a_breeding_pair_can_grow_the_valley() {
        let state = state(1, 100_000, 100_000, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert_eq!(
            births(&changes).len(),
            usize::try_from(MAX_BIRTHS_PER_LOCATION_PER_RUN).expect("small constant"),
            "a breeding pair with grain and room does have children"
        );
    }

    #[test]
    fn the_breeding_floor_blocks_only_the_empty_land() {
        // 同样的谷物、同样的空间：只有居民数不同，而它决定
        // 山谷是否增长。这是让席位上限成为土地上限的性质：
        // 在这些情形中，单看 `room` 都会说“席位充足”。
        for residents in 0..BREEDING_RESIDENTS {
            let state = state(1, 100_000, 100_000, residents);
            assert!(
                births(&run(&state, 24)).is_empty(),
                "{residents} residents cannot grow a valley"
            );
        }
        let state = state(1, 100_000, 100_000, BREEDING_RESIDENTS);
        assert!(!births(&run(&state, 24)).is_empty(), "two residents can");
    }
    /// 本 change set 里所有钱包写入，按出现顺序。
    fn purses(changes: &ChangeSet) -> Vec<(EntityId, i64)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetBeingPurse { id, value } => Some((*id, value.get())),
                _ => None,
            })
            .collect()
    }

    /// 给同地点的居民每人一份开局钱包。
    fn with_purses(mut state: WorldState, money: i64) -> WorldState {
        let ids: Vec<EntityId> = state.society.beings.keys().copied().collect();
        for being in ids {
            state.economy.purses.insert(being, Money::new(money));
        }
        state
    }

    #[test]
    fn a_newborn_is_given_a_tenth_of_a_elders_purse_and_nothing_is_minted() {
        // 两个育龄居民各 1,000 文，一天生一个孩子：第 0 位长辈出 100 文，孩子收 100 文。
        let state = with_purses(state(1, SEATS_20, 146, BREEDING_RESIDENTS), 1_000);
        let changes = run(&state, 24);
        let born = births(&changes);
        assert_eq!(born.len(), 1);

        let written = purses(&changes);
        // 一笔是长辈扣款，一笔是孩子进账。
        assert_eq!(written.len(), 2, "one debit and one credit, one per being");

        let mut minted = 0_i64;
        let mut spent_by_elders = 0_i64;
        for (being, value) in &written {
            if born.iter().any(|(newborn, _)| newborn == being) {
                assert_eq!(*value, 100, "孩子拿到父母余额的十分之一");
                minted = minted.saturating_add(*value);
            } else {
                assert_eq!(*value, 900, "长辈只少了 100 文");
                spent_by_elders = spent_by_elders.saturating_sub(1_000 - *value);
            }
        }
        // 守恒：孩子收到的正好等于长辈给出的，世界上没有多出一文钱。
        assert_eq!(minted, -spent_by_elders, "赠予是转账，不是发行");
    }

    #[test]
    fn a_purse_too_thin_gives_the_newborn_nothing() {
        // 每个长辈只有 5 文，十分之零点五向下取整为零：孩子拿零文，长辈一分不动。
        let state = with_purses(state(1, 1_600, 128, BREEDING_RESIDENTS), 5);
        let written = purses(&run(&state, 24));
        assert_eq!(written.len(), 0, "太薄的钱包不写任何一笔");
    }

    #[test]
    fn elders_without_a_purse_do_not_owe_the_newborn_anything() {
        // 一条钱包都没有的世界：孩子照样出生，只是手里没钱。
        let state = state(1, 1_600, 128, BREEDING_RESIDENTS);
        assert_eq!(purses(&run(&state, 24)).len(), 0);
    }
}
