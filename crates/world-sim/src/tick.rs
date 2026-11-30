//! tick 驱动器：运行每一个到期系统，应用其改动，然后推进时间。
//!
//! [`advance_once`] 是唯一推动世界前进的函数。它按执行顺序（先 stage、再 system id）
//! 运行已注册的系统，遵守每个系统的
//! 节奏，并通过 [`crate::applier::apply`] 应用每一组改动，因此校验
//! 先于每一次写入。
//!
//! ## 整 tick 回滚
//!
//! 驱动器推进 state 的一个克隆，只有在所有系统都
//! 运行过、且每一组改动都已应用之后，才把它换进去。若有任何失败——系统错误或
//! 被拒绝的 mutation——函数就返回错误，调用方的 [`WorldState`]
//! 保持不变，因此失败的 tick 不会留下半应用的事实。
//!
//! 代价是每个 tick 一次完整 [`WorldState`] 克隆（复制 `O(state size)` 字节）。这对本切片
//! 是最简单、显然正确的选择；后续 job 可以在性能预算提出要求时换成
//! 撤销日志或写时复制 arena，而不改变本模块中的任何接缝。
//! 这里不读任何时钟：tick 就是逻辑时间。因此 [`TickOutcome::stage_timings`]
//!
//! ## 没有时钟
//!
//! 承载的是**操作计数**（每个 stage 应用的 mutation 数），而不是流逝的
//! 微秒；真正的计时属于 `benches/`，那里允许使用单调时钟。
//! 一次成功的 tick 做了什么。

use world_domain::{Cadence, Revision, Stage, SystemId, Tick};

use crate::applier::{self, ApplyContext};
use crate::change::{ChangeSet, Mutation};
use crate::error::SimError;
use crate::registry::SystemRegistry;
use crate::state::WorldState;
use crate::system::{RngScope, SystemContext};

/// 世界现在所处的 tick：被模拟的 tick 加一。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickOutcome {
    /// 世界现在所处的 revision。
    pub tick: Tick,
    /// tick 期间追加的事件。
    pub revision: Revision,
    /// tick 期间落地的 mutation，包括每个系统的 `SetLastRun`。
    pub events: usize,
    /// 按 stage 首次运行的顺序排列的每 stage 操作计数。
    pub mutations: usize,
    /// 其中的 `u64` 是落地 mutation 的计数，绝不是流逝时间：tick 路径
    ///
    /// 被禁止读取时钟。
    /// 把世界恰好推进一个 tick。
    pub stage_timings: Vec<(Stage, u64)>,
}

/// 当某个系统失败、某组改动被拒绝，或逻辑时钟或
///
/// # Errors
///
/// revision 计数器耗尽时，返回 [`SimError`]。上述每种情况下，调用方的 state
/// 都保持不变。
/// 本次 tick 中已提交的事件构成日志的一个后缀，因为 tick
pub fn advance_once(
    state: &mut WorldState,
    registry: &SystemRegistry,
) -> Result<TickOutcome, SimError> {
    let tick = state.meta.tick;
    let mut working = state.clone();
    let mut mutations = 0usize;
    let mut events = 0usize;
    let mut stage_ops: Vec<(Stage, u64)> = Vec::new();

    for system in registry.systems() {
        let meta = *system.meta();
        if !is_due(&working, meta.id, meta.cadence, tick) {
            continue;
        }

        // 只会递增。
        // 记录“该系统运行过”的是驱动器，而不是系统本身：关于
        let first_event = working
            .narrative
            .events
            .partition_point(|event| event.tick() < tick);

        let mut changes = ChangeSet::new();
        {
            let cx = SystemContext {
                state: &working,
                tick,
                rng: RngScope::new(working.meta.world_seed, meta.id, tick),
                events: &working.narrative.events[first_event..],
            };
            system.run(&cx, &mut changes)?;
        }

        // 调度器的记账不能让系统伪造。
        // 当 `system` 在 `tick` 到期时返回 `true`。
        changes.push(Mutation::SetLastRun {
            system: meta.id,
            tick,
        });

        let ctx = ApplyContext::new(tick, meta.id, meta.stage);
        let report = applier::apply(&mut working, &changes, &ctx)?;
        mutations += report.applied;
        events += report.events_appended;

        match stage_ops.iter_mut().find(|(stage, _)| *stage == meta.stage) {
            Some(entry) => entry.1 += report.applied as u64,
            None => stage_ops.push((meta.stage, report.applied as u64)),
        }
    }

    let next_tick = tick.checked_next().ok_or(SimError::TickOverflow { tick })?;
    let next_revision = working
        .meta
        .revision
        .checked_next()
        .ok_or(SimError::RevisionOverflow {
            revision: working.meta.revision,
        })?;

    working.meta.tick = next_tick;
    working.meta.revision = next_revision;
    *state = working;

    Ok(TickOutcome {
        tick: next_tick,
        revision: next_revision,
        events,
        mutations,
        stage_timings: stage_ops,
    })
}

/// 从未运行过的系统立即到期；否则由节奏决定，这使得
///
/// 节奏为 `n` 会在 tick `0, n, 2n, …` 上产生运行。
/// 当 `tick` 是本地日的第一个 tick 时返回 `true`。
fn is_due(state: &WorldState, system: SystemId, cadence: Cadence, tick: Tick) -> bool {
    match state.system_state.last_run(system) {
        Some(last) => cadence.is_due(last, tick),
        None => true,
    }
}

/// 若干系统按本地*日*或本地*年*表述自己的概率，而
///
/// 调度器每个 tick 都运行它们。每个 tick 都掷这样的概率，会把比如
/// “一年百分之三十”在世界头一个小时内变成必然，而一条以
/// “一年中的第几天是九十的倍数”为条件的季节规则会在那一天的全部
/// 二十四个 tick 上都触发。因此那些系统只在本地日的第一个
/// tick 做掷骰工作，其余时间留给必须每个 tick 观察的
/// 分支（例如一次死亡只在恰好一个 tick 的变更窗口内可见）。
/// 时钟从世界读取，绝不从宿主读取，因此这里保持确定性。
///
/// 环境退化：region 在极端天气或
pub fn is_first_tick_of_day(state: &WorldState, tick: Tick) -> bool {
    let day = u64::from(state.meta.clock.day_length_ticks);
    let day = if day == 0 {
        // 时钟坏掉时用这一世界自己的规则（JOB-0114），而不是编译期常量。
        u64::from(state.rules.ticks_per_day)
    } else {
        day
    };
    tick.get().is_multiple_of(day)
}
