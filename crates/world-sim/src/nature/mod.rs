//! 自然层：地理、气候、环境、生态、捕食、灾害与物种分化。
//!
//! 自然层是社会系统会读取但并不拥有的慢速物理与生物基底。
//! 它刻意*状态轻*：这里的任何东西都不向
//! [`crate::state::WorldState`] 添加字段，因此快照 schema 版本不会变动。取而代之，
//! 这一层保留两类事实：
//!
//! * 状态中已存在的**存量值**——物种生物量
//!   （[`crate::state::Ecology::biomass`]）、地区与地点的承载力、食物库存
//!   以及 being 的位置；
//! * 事件日志中的**历史**——携带定宽小端 payload 的 `nature.*` 事件。
//!   派生活动（退化等级、灾害阶段、领地声称、
//!   迁徙与杂交记录、个体观察）在每次读取时从该日志折叠而来。
//!   read.
//!
//! 折叠有两个后果，是测试所依赖的：
//!
//! * *可追溯性*：一条迁徙或杂交记录不是历史的副本，它本身就是历史；
//! * *幂等性*：「这里是否已有灾害在运行」是关于日志的问题，因此
//!   同一窗口内的第二次触发只有一个正确答案。
//!
//! 折叠只扫描最新的 [`EVENT_SCAN_WINDOW`] 条事件，这把每 tick 的成本界定在
//! O(window)，无论世界已经运行了多久。这个界是一处已记录的偏差：
//! 早于窗口的自然事实被视为已过时效。
//!
//! # 确定性
//!
//! 每一个随机决定都经过 [`crate::system::SystemContext::rng`]，以
//! 系统 id、实体与 tick 为键；折叠从不查询随机源。所有值都是
//! 来自 [`world_domain`] 的整数或定点单位；没有浮点进入状态。

pub mod climate;
pub mod ecology;
pub mod ecology_sensitivity;
pub mod environment;
pub mod geography;
pub mod hazard;
pub mod individuals;
pub mod predation;
pub mod race;
pub mod resource_sync;

use world_domain::calendar::WorldClock;
use world_domain::{EntityId, EventEnvelope, Payload, Tick};

use crate::state::WorldState;

/// 派生状态的折叠查看多少条最新事件。
///
/// 这个窗口正是让折叠在日志长度上保持 O(1) 的东西。早于
/// 窗口的自然事实被视为已过时效（退化向零愈合，灾害超过
/// 其恢复窗口后不再被报告为运行中）。
pub const EVENT_SCAN_WINDOW: usize = 512;

/// 百分之百的基点值，本模块中每个比率都以此刻度表示。
///
/// 天气权重、捕获概率、迁徙压力与退化额度都用它作除数，
/// 因此读取者永远不必猜一个数字处于哪种刻度。
pub const FULL_SCALE_BP: i32 = 10_000;

/// `nature.weather.extreme`——一个地区上空的极端天气日。
pub const EVENT_KIND_WEATHER_EXTREME: &str = "nature.weather.extreme";

/// `nature.environment.degrade`——一个地区的环境退化了。
pub const EVENT_KIND_ENVIRONMENT_DEGRADE: &str = "nature.environment.degrade";

/// `nature.environment.recover`——一个地区的环境恢复了一步。
pub const EVENT_KIND_ENVIRONMENT_RECOVER: &str = "nature.environment.recover";

/// `nature.disaster.start`——一场灾害在一个地区上开始了。
pub const EVENT_KIND_DISASTER_START: &str = "nature.disaster.start";

/// `nature.disaster.recovered`——一场灾害完成了恢复。
pub const EVENT_KIND_DISASTER_RECOVERED: &str = "nature.disaster.recovered";

/// `nature.plague.start`——一场瘟疫在一个地区开始了。
pub const EVENT_KIND_PLAGUE_START: &str = "nature.plague.start";

/// `nature.plague.recovered`——一场瘟疫燃尽了。
pub const EVENT_KIND_PLAGUE_RECOVERED: &str = "nature.plague.recovered";

/// `nature.predation`——一个捕食物种从猎食物种身上取得了生物量。
pub const EVENT_KIND_PREDATION: &str = "nature.predation";

/// `nature.herbivory`——一个食草物种从生产者物种身上取得了生物量。
pub const EVENT_KIND_HERBIVORY: &str = "nature.herbivory";

/// `nature.species.born`——一个物种从父物种分化出来。
pub const EVENT_KIND_BIRTH: &str = "nature.species.born";

/// `nature.species.hybrid`——两个父物种产生了一个杂交物种。
pub const EVENT_KIND_HYBRID: &str = "nature.species.hybrid";

/// `nature.population.migration`——being 在相邻地区之间移动。
pub const EVENT_KIND_MIGRATION: &str = "nature.population.migration";

/// `nature.territory.claim`——一个阵营声称了一个地区。
pub const EVENT_KIND_TERRITORY_CLAIM: &str = "nature.territory.claim";

/// 当自然层可以作用于这个世界时返回 `true`。
///
/// 该门禁是主行星：一个已生成的世界有主行星，而未生成的
/// 世界仍只是一堆数字，自然层不得为它编造历史。
/// 第二条是给部分构建状态的保护（有行星 id 却没有地理）。
///
/// 这正是让自然层对每一个没有行星的测试装配保持不可见的东西：
/// 系统返回 `Ok(())` 而不产生任何变更，因此既有测试的事件计数与哈希
/// 不受影响。
#[must_use]
pub fn layer_active(state: &WorldState) -> bool {
    state.physical.primary_planet.is_some() && !state.physical.regions.is_empty()
}

/// 一个 tick 落入的世界日索引，从 tick 零开始计数。
///
/// `day_length_ticks` 为零的时钟返回 `None`：这样的时钟无法
/// 做除法，是调用方必须上报而不能掩盖的领域错误。
#[must_use]
pub fn day_index(clock: &WorldClock, tick: Tick) -> Option<u64> {
    if clock.day_length_ticks == 0 {
        return None;
    }
    Some(tick.get() / u64::from(clock.day_length_ticks))
}

/// 当 `tick` 是某个世界日的第一个 tick 时返回 `true`。
#[must_use]
pub fn is_day_start(clock: &WorldClock, tick: Tick) -> bool {
    if clock.day_length_ticks == 0 {
        return false;
    }
    tick.get().is_multiple_of(u64::from(clock.day_length_ticks))
}

/// 一个 tick 落入的季节索引（`0..4`，春天在前）。
///
/// 时钟无法表示该 tick 时返回 `None`；调用方应上报它，
/// 而不是猜一个季节。
#[must_use]
pub fn season_of_tick(clock: &WorldClock, tick: Tick) -> Option<usize> {
    let local = clock.tick_to_local_datetime(tick).ok()?;
    Some(crate::economy::season_of(
        local.day_of_year,
        clock.days_per_year,
    ))
}

/// 一个 tick 落入的本地小时（`0..24`），时钟无法表示它时为 `0`。
#[must_use]
pub fn hour_of_tick(clock: &WorldClock, tick: Tick) -> u8 {
    clock
        .tick_to_local_datetime(tick)
        .map_or(0, |local| local.hour)
}

/// 最新的自然事件，最新的在前，上限为 [`EVENT_SCAN_WINDOW`]。
///
/// 下面的所有折叠都从这里开始。最新在前正是让「这件事是否
/// 已经发生过」这类问题便宜的原因：答案通常就在最新的几条事件里。
pub fn recent_events(state: &WorldState) -> impl Iterator<Item = &EventEnvelope> {
    state.narrative.events.iter().rev().take(EVENT_SCAN_WINDOW)
}

/// 按 kind 迭代最新的事件，最新的在前。
pub fn recent_events_of<'a>(
    state: &'a WorldState,
    kind: &'a str,
) -> impl Iterator<Item = &'a EventEnvelope> + 'a {
    recent_events(state).filter(move |event| event.kind().as_str() == kind)
}

/// 从自然事件 payload 中读取定宽小端字段。
///
/// 编码就是生产系统用 `extend_from_slice` 写下的那一种；每个读取者
/// 都是全函数（payload 过短时返回 `None`），因此手改过的或陌生来源的
/// 同 kind 事件永远不会让折叠 panic。
#[derive(Clone, Copy, Debug)]
pub struct PayloadReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> PayloadReader<'a> {
    /// 从第一个字节开始读取 payload。
    ///
    /// 不是 `const fn`：为字节切片取框架是一次运行时借用，而这个读取者
    /// 的常量时间部分在于下面的逐字段游标，而不是它的构造。
    #[must_use]
    pub fn new(payload: &'a Payload) -> Self {
        Self {
            bytes: payload.as_bytes(),
            at: 0,
        }
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.at.checked_add(N)?;
        let slice = self.bytes.get(self.at..end)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        self.at = end;
        Some(out)
    }

    /// 读取一个字节。
    pub fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|bytes| bytes[0])
    }

    /// 读取一个无符号 32 位整数。
    pub fn u32(&mut self) -> Option<u32> {
        self.take::<4>().map(u32::from_le_bytes)
    }

    /// 读取一个无符号 64 位整数。
    pub fn u64(&mut self) -> Option<u64> {
        self.take::<8>().map(u64::from_le_bytes)
    }

    /// 读取一个无符号 128 位整数。
    pub fn u128(&mut self) -> Option<u128> {
        self.take::<16>().map(u128::from_le_bytes)
    }

    /// 读取一个有符号 32 位整数。
    pub fn i32(&mut self) -> Option<i32> {
        self.take::<4>().map(i32::from_le_bytes)
    }

    /// 读取一个有符号 64 位整数。
    pub fn i64(&mut self) -> Option<i64> {
        self.take::<8>().map(i64::from_le_bytes)
    }

    /// 当 payload 的每个字节都已被读取时返回 `true`。
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

/// 从 payload 中读取一个 [`EntityId`]。
pub fn payload_entity(reader: &mut PayloadReader<'_>) -> Option<EntityId> {
    let raw = reader.u128()?;
    EntityId::from_raw(raw).ok()
}
