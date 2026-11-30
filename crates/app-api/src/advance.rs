//! `advance_world`：唯一一条推进世界时钟的宿主命令。
//!
//! 本 crate 中其它所有命令都只读取一个已存在的世界。这一条会写入：它要求打开的
//! [`WorldSession`] 运行若干 tick，然后报告世界当前所处的状态。正因如此，它是整个产品中
//! 逻辑时钟唯一会移动的地方，所以整个文件都在讲 UI 看不见的一次写入可能出的三类问题：
//! 它可能运行得比调用方愿意等待的更久，它可能在已经移动了某些东西之后才被拒绝，它可能
//! 报告一个自己并未持久化的状态。
//!
//! # 上限是一个 tick 数，而真正约束等待时长的是截止时间
//!
//! [`WorldSession::advance`] 会把自己的参数截断到会话自身的预算，且**仍然返回 `Ok`**，
//! 只记录一条 backpressure 回执而不报错。轻信这一点的调用方会请求一千个 tick，被答复"完成"，
//! 却发现世界其实多走了一百个 tick。所以上限在这里、在接触会话之前就被强制执行：超过
//! [`ADVANCE_MAX_TICKS`] 会以 `INVALID_ARGUMENT` 拒绝，绝不悄悄缩短。
//!
//! 然而仅靠上限并不能约束等待时长，因为一个 tick 的开销是世界本身的属性，与请求无关。
//! 在本机上用 `docs/10-performance-budgets-and-transport.md` §4.1 的边际测量法
//! （`(t250 − t50) / 200`，预热 20 个 tick）实测，一个含 1,000 个 being 的世界在 release 下
//! 每个 tick **5.2 ms**、在 debug 下每个 tick **29.5 ms**——而 `pnpm tauri dev` 出货用的是 debug
//! profile。于是一次完整的 [`ADVANCE_MAX_TICKS`] 请求约 29.5 s，而 `REPLY_TIMEOUT` 是 30 s：
//! 只靠上限的设计会和传输层赛跑，并且会在世界稍大或机器负载稍高时输掉。输掉这场赛跑并不是
//! 一次干净的失败——世界线程会继续 tick，调用方的接收端已丢弃，用户被告知命令失败，而世界
//! 其实照旧前进。
//!
//! 所以 tick 循环按 [`ADVANCE_SLICE_TICKS`] 分片运行，并在 [`ADVANCE_DEADLINE`] 处停下，
//! 该截止时间为 20 s：在实测的 29.5 ms/tick 下，一个分片约 1.9 s，于是循环在约 21.9 s 时返回，
//! 随后那次保存（按 `docs/10-performance-budgets-and-transport.md` P1，1 GB 世界 ≤3 s）
//! 仍落在 30 s 超时之内，还留有约 5 s 余量。慢到无法在截止时间内完成的世界会得到一份
//! **如实的分部报告**——`from_tick`/`to_tick` 精确说明跑了什么——而不是一份掩盖了已完成
//! 工作的失败。绝不为了赶上截止时间跳过任何 tick（`AGENTS.md` §3.1）。
//!
//! # 拒绝不会留下半截状态
//!
//! 上限检查和零值检查都发生在会话被打开或恢复之前，因此一个被拒绝的请求既没有读磁盘，也没有
//! 改变会话状态，更没有运行任何 tick。`crates/app-api/tests/advance.rs` 中的测试通过对比前后
//! 的 tick 来断言这一点。
//!
//! 一个*失败*的 tick 则不同，那是内核的契约而非本模块的：会话保留失败前已完成的 tick，世界
//! 停在失败的那个 tick（[`WorldSession::advance`] 自身的文档）。这种情况会以点名了前后两个
//! tick 的 `INTERNAL` 错误报告——绝不作为报告——并且什么都不保存，所以持久化的世界仍停在上
//! 一条成功的命令处。
//!
//! # 持久性
//!
//! 每条命令一次保存，发生在最后一个 tick 之后、绝不逐 tick 保存：
//! `docs/05-domain-runtime-contracts.md` 要求在 tick 边界自动保存，而每条命令只生成一代快照，
//! 就能避免一条 1,000 tick 的请求写出 1,000 份快照。若保存失败，命令会报告 `INTERNAL`，说明
//! tick 已运行但并未持久化，因为一份声称了磁盘上并不存在的进度的报告，比一个错误更糟。
//!
//! # 报告为什么携带哈希
//!
//! `state_hash` 是 [`Fingerprint`] 的十六进制形式，与 `replay` 所比对的是同一个摘要。从同一份
//! 存档出发、把同一个世界推进两次并到达同一个 tick 的调用方，必须看到相同的哈希；这是检验
//! 确定性内核是否仍然确定的最廉价的端到端检查，也是 `crates/app-api/tests/advance.rs` 所固定
//! 的东西。

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use world_sim::{Fingerprint, SessionState, WorldSession};
use world_store::saves::SaveSink;

use crate::error::ApiError;

/// 一次 `advance_world` 调用所能运行的最大 tick 数。
///
/// 取值为匹配 Studio 控件提供的最大单步（1,000），于是"用户能要求的最大量"和"本命令接受的
/// 最大量"是同一个数。想要更多的调用方分多次推进；报告中的 `from_tick`/`to_tick` 让每一次都
/// 可核对，且两次调用之间不会跳过任何 tick。
pub const ADVANCE_MAX_TICKS: u32 = 1_000;

/// 循环的每个分片在再次检查截止时间之前运行多少个 tick。
///
/// 这是截止时间的粒度，而非对请求的限制：在实测的 29.5 ms/tick 下它最多超调约 1.9 s，这正是
/// 让循环的真实上界贴近 [`ADVANCE_DEADLINE`]、而不是超出它整整一个分片的原因。
pub const ADVANCE_SLICE_TICKS: u32 = 64;

/// tick 循环在带着既有结果作答之前最多可以运行多久。
///
/// 严格低于 [`crate::workspace::REPLY_TIMEOUT`]（30 s），好让本命令总是先作答：这里的 20 s
/// 加上最坏超调（约 1.9 s）再加上一次 1 GB 保存（≤3 s）仍然放得下，于是传输层超时始终是驱动
/// 出故障的症状，而不是一种常态结果。
pub const ADVANCE_DEADLINE: Duration = Duration::from_secs(20);

/// 当请求要求的 tick 数多于 [`ADVANCE_MAX_TICKS`] 时的 `details.reason`。
pub const REASON_ADVANCE_TOO_MANY_TICKS: &str = "advance_too_many_ticks";

/// 当请求要求零个 tick 时的 `details.reason`。
///
/// 零 tick 的请求无法推进任何东西，所以回答 `Ok` 会报告一次并未发生的成功推进——这和把空
/// 导出读成空故事属于同一类谎言。控件从不发送它；真发来的调用方输入是空的，指明这一点比给出
/// 一份 `from_tick == to_tick` 的报告更有用。
pub const REASON_ADVANCE_NOTHING_TO_DO: &str = "advance_zero_ticks";

/// 一次 `advance_world` 调用做了什么。
///
/// 字段名就是线格式名。两个 tick 都是十进制字符串，与线格式上其它所有 tick 一致
/// （`WorldOverviewRow::tick`）：大于 2^53 的 `u64` tick 作为 JSON 数字会丢失精度，而
/// "世界位于 9007199254740993" 恰恰是 UI 绝不能四舍五入的那类值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvanceReport {
    /// 被推进的世界，32 位小写十六进制。
    pub world_id: String,
    /// 本次调用之前世界所处的 tick，以十进制字符串表示。
    pub from_tick: String,
    /// 世界现在所处的 tick，以十进制字符串表示。
    ///
    /// `to_tick - from_tick` 是本次调用实际运行的 tick 数。除非截止时间提前中止了循环，它等于
    /// 请求的 tick 数；调用方正是凭这个差值来判断是否发生了提前中止。
    pub to_tick: String,
    /// 本次调用运行的各 tick 所追加的事件，对全部 tick 求和。
    pub events: u64,
    /// 本次调用推进时钟所花的墙钟时间，**包含**那一次保存。
    pub elapsed_ms: u64,
    /// 推进之后世界的状态哈希，以 64 位小写十六进制数字表示。
    ///
    /// 与 `replay` 所比对的是同一个摘要，因此从同一份存档出发到同一个 tick 的两次运行，在这里
    /// 必须一致。
    pub state_hash: String,
}

/// 在触碰任何东西之前，拒绝一条命令无法满足的 `ticks` 实参。
///
/// # 错误
///
/// 返回 [`ApiError`]，带 [`crate::ErrorCode::InvalidArgument`]，并在 `details.reason` 中：
/// 零 tick 时为 [`REASON_ADVANCE_NOTHING_TO_DO`]，超大时为 [`REASON_ADVANCE_TOO_MANY_TICKS`]
/// 外加 `max_ticks` 与 `requested_ticks`。
pub fn check_ticks(ticks: u32, correlation_id: &str) -> Result<(), ApiError> {
    if ticks == 0 {
        return Err(ApiError::invalid_argument(
            "advance_world needs at least one tick; 0 would move nothing",
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_ADVANCE_NOTHING_TO_DO })));
    }
    if ticks > ADVANCE_MAX_TICKS {
        return Err(ApiError::invalid_argument(
            format!(
                "advance_world accepts at most {ADVANCE_MAX_TICKS} ticks per call, but {ticks} \
                 were requested; advance in several calls to move further"
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_ADVANCE_TOO_MANY_TICKS,
            "max_ticks": ADVANCE_MAX_TICKS,
            "requested_ticks": ticks,
        })));
    }
    Ok(())
}

/// 在 `session` 上运行 `ticks` 个 tick，然后保存一次，并报告发生了什么。
///
/// 会话会被留在 `Running`：被本命令推进过的世界就是会继续 tick 的世界，下一次调用不该再
/// 重新打开它。
///
/// # 错误
///
/// [`check_ticks`] 的拒绝发生在读取会话之前。此后：
/// 当会话无法恢复（处于 `Closed`、`Failed` 或 `Saving`）时、当内核拒绝某个 tick（消息会点名
/// 世界确实到达的那个 tick）时、或当使进度持久化的那次保存失败时，返回
/// [`crate::ErrorCode::Internal`]。
pub fn advance_requested<S: SaveSink>(
    session: &mut WorldSession<S>,
    ticks: u32,
    correlation_id: &str,
) -> Result<AdvanceReport, ApiError> {
    advance_within(session, ticks, correlation_id, ADVANCE_DEADLINE)
}

/// 带有显式截止时间的 [`advance_requested`]。
///
/// 截止时间作为实参传入、而非在循环内读取常量，是为了让测试无需等待二十秒就能证明一次被截断的
/// 推进会报告什么。当传入 [`Duration::ZERO`] 时，分片后的检查总会触发，于是循环恰好运行一个
/// 分片：此时分部报告是一个精确的预期值，而不是一次观察到的时间结果。
fn advance_within<S: SaveSink>(
    session: &mut WorldSession<S>,
    ticks: u32,
    correlation_id: &str,
    deadline: Duration,
) -> Result<AdvanceReport, ApiError> {
    check_ticks(ticks, correlation_id)?;

    let started = Instant::now();
    let from_tick = session.tick();

    match session.state() {
        SessionState::Running => {}
        // `Ready` 是一个刚打开的世界所处的状态；`Paused` 是被上一次调用方停下的世界。
        // 两者都表示"不接受 tick"，而 `resume` 是把二者任一转入 `Running` 的唯一迁移。
        SessionState::Ready | SessionState::Paused => session.resume().map_err(|error| {
            ApiError::internal(
                format!("cannot resume the world session to advance it: {error}"),
                correlation_id,
            )
        })?,
        other => {
            return Err(ApiError::internal(
                format!(
                    "cannot advance a world whose session is {other}; it must be Ready, Running \
                     or Paused"
                ),
                correlation_id,
            ));
        }
    }

    // 会话的预算是位于本命令上限*之下*的失控保护，它会悄悄施加比要求更少的 tick。把它放宽到
    // 恰好等于本次请求，好让 `advance` 全部跑完；决定一次请求能有多大的，是上面那个面向调用方的
    // 上限。
    if session.tick_budget().get() < ticks {
        let budget = NonZeroU32::new(ticks).ok_or_else(|| {
            ApiError::internal(
                format!("cannot raise the tick budget to {ticks}, which is not a positive count"),
                correlation_id,
            )
        })?;
        session.set_tick_budget(budget);
    }

    let mut events = 0u64;
    let mut remaining = ticks;
    while remaining > 0 {
        let slice = remaining.min(ADVANCE_SLICE_TICKS);
        let outcomes = session.advance(slice).map_err(|error| {
            ApiError::internal(
                format!(
                    "the world advanced from tick {} to {}, then a tick was refused: {error}",
                    from_tick.get(),
                    session.tick().get()
                ),
                correlation_id,
            )
        })?;
        for outcome in &outcomes {
            events = events.saturating_add(u64::try_from(outcome.events).unwrap_or(u64::MAX));
        }
        remaining -= slice;
        // 截止时间在分片之间检查，绝不在分片内部检查：内核不提供跑了一半的 tick，在 tick 中途
        // 停下会破坏该 tick 自身的原子性。
        if remaining > 0 && started.elapsed() >= deadline {
            break;
        }
    }

    let to_tick = session.tick();
    session.save().map_err(|error| {
        ApiError::internal(
            format!(
                "the world advanced from tick {} to {} but the save that would make that durable \
                 failed, so the durable world is unchanged: {error}",
                from_tick.get(),
                to_tick.get()
            ),
            correlation_id,
        )
    })?;

    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(AdvanceReport {
        world_id: session.world_id().to_hex(),
        from_tick: from_tick.get().to_string(),
        to_tick: to_tick.get().to_string(),
        events,
        elapsed_ms,
        state_hash: Fingerprint::of(session.world()).to_hex(),
    })
}

#[cfg(test)]
mod tests {
    //! 只有单元测试才能固定的东西：一次被截断的推进会精确报告它实际跑了什么。
    //!
    //! 截止时间是 `tests/advance.rs` 里的契约测试若不刻意把机器拖慢就无法触及的那条路径，
    //! 所以在这里用一个显式的截止时间来演练它。世界与集成测试所播种的形态相同：一个区域、
    //! 一处带食物的地点、两个 being——小到唯一能停下循环的就是截止时间本身。

    use std::time::Duration;

    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick, WorldId};
    use world_sim::state::{Being, Location, Region, WorldState};

    use super::{ADVANCE_SLICE_TICKS, advance_within};
    use crate::test_support::{TempDataDir, load_world, seed_world_with};

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x5b; 16])
    }

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
    }

    /// `WorldState::default()` 没有居民也没有地点，对它运行一个 tick 会以 `Apply(UnknownEntity)`
    /// 失败；因此夹具必须补上一个区域、一个地点和若干 being。
    fn populate(state: &mut WorldState) {
        let region = entity(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "Lowlands".to_string(),
                climate_code: 3,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        );
        let at = entity(EntityKind::Location, 1);
        state.physical.locations.insert(
            at,
            Location {
                id: at,
                region,
                name: "Greywater Mill".to_string(),
                food_stock: Grams::new(500_000),
                food_capacity: Grams::new(1_000_000),
                regen_per_tick: Grams::new(10),
            },
        );
        for counter in 1..=2u128 {
            let id = entity(EntityKind::Being, counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("B{counter}"),
                    location: at,
                    hunger: BasisPoints::new(200),
                    energy: BasisPoints::new(800),
                    alive: true,
                },
            );
        }
    }

    #[test]
    fn a_deadline_that_expires_early_reports_the_slice_it_ran_and_saves_it() {
        let dir = TempDataDir::new("advance-deadline");
        seed_world_with(dir.path(), world_id(), "Advance Basin", 0, 1, populate);
        let mut session = load_world(dir.path(), world_id());

        // 零截止时间：第一个分片之后的检查总会触发，于是恰好运行一个分片。请求的是 1000，
        // 而一份如实的报告只能声称 64。
        let report = advance_within(&mut session, 1_000, "corr-deadline", Duration::ZERO)
            .expect("a truncated advance is still a success");

        assert_eq!(report.from_tick, "0", "the seed world starts at tick 0");
        assert_eq!(
            report.to_tick,
            ADVANCE_SLICE_TICKS.to_string(),
            "a truncated advance must report the ticks it ran, not the ticks it was asked for"
        );
        assert_eq!(
            session.tick(),
            Tick::new(u64::from(ADVANCE_SLICE_TICKS)),
            "the session stands where the report says it does"
        );

        // 决定性的持久性主张：分部报告描述的是已经落盘的 tick，所以一个停止监听的调用方
        // （或一个崩溃的进程）都无法让它们回退。
        let reopened = load_world(dir.path(), world_id());
        assert_eq!(
            reopened.tick(),
            Tick::new(u64::from(ADVANCE_SLICE_TICKS)),
            "the ticks a truncated advance ran were saved, so a reopen starts at them"
        );
    }

    #[test]
    fn a_deadline_that_does_not_expire_runs_every_requested_tick() {
        let dir = TempDataDir::new("advance-complete");
        seed_world_with(dir.path(), world_id(), "Advance Basin", 0, 1, populate);
        let mut session = load_world(dir.path(), world_id());

        let report = advance_within(&mut session, 8, "corr-complete", Duration::from_secs(60))
            .expect("a small complete advance succeeds");

        assert_eq!(report.from_tick, "0");
        assert_eq!(report.to_tick, "8");
        assert_eq!(
            report.state_hash.len(),
            64,
            "a state hash is 32 bytes of hex"
        );
    }
}
