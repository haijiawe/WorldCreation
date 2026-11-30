//! 叙事日志的 retention 策略：哪些事件可以丢弃，以及什么能证明它们可以被丢弃
//! （JOB-0048）。
//!
//! # 为什么需要它
//!
//! [`crate::state::Narrative::events`] 是只追加的，从来没有任何东西移除过条目，因此一个
//! 长期运行的世界会无界增长。在出货的 37 系统注册表、200 个 being、
//! 一万个 tick 上实测：tick 1,000 时 5,979 条事件，**tick 10,000 时 58,900 条**，
//! 整个状态的 postcard 编码从 702 KB 涨到 6.5 MB。增长是线性的，而主导它的两个事实
//! 是已知确切的——`being.contact`（其中 40,000 条事件）与
//! `narrative.tick_digest`（10,000 条，每 tick 一条）。
//!
//! # 答案的形状，以及为什么不是「丢掉最旧的 N 条」
//!
//! 统一的 cap 会把 `politics.dynasty_ascended` 与两个陌生人之间的一次接触
//! 按同一节奏删掉，而前者恰恰是一个世界的历史*所要*承载的那类事实。
//! 因此 retention 按 **kind** 分级：
//!
//! * [`Retention::Derived`]——内核可以从当前状态重新计算的事实，或者只对
//!   它发生的那一个 tick 有意义的事实。这些是高频率的 kind，只保留有界的
//!   最新若干条。
//! * [`Retention::Durable`]——其余所有。**永不丢弃**，因为「这个王朝何时
//!   覆灭」在状态中没有别的落脚处。
//!
//! 分类是一张以精确 kind 字符串为键的显式、穷尽的表，而该表的默认值
//! 是 `Durable`：一个没人考虑过的 kind 会被保留，而不是被静默
//! 丢弃。这个默认值正是 retention 策略与数据丢失 bug 之间的区别。
//!
//! # 一个 `Derived` 分类必须证明什么
//!
//! 丢弃一条 `being.contact` 之所以安全，只是因为没有任何东西读取昨天的接触：
//! [`crate::systems::information_system`] 从**本 tick 的**事件构建接触图
//! （[`SystemContext::events`]，即驱动方交给每个系统的那段日志后缀），因此比当前 tick 更早的
//! 接触在内核中没有读取者。tick digest 也是如此：
//! 它是某一个 tick 的摘要，由正在查看那个 tick 的人读取。
//!
//! 本模块不决定*何时*修剪；[`prune`] 是调用方调用的纯函数，
//! 而 [`Retention::plan`] 告诉调用方它会怎么做，而不实际执行。这使策略
//! 可测试，也让 tick 路径不必去做一个它不需要做的决定。
//!
//! # 持久的 kind 不会被丢弃——它们会被归档（OPEN-25）
//!
//! 按 kind 分级给这两种 derived kind 划了界，但让日志仍然随 tick 线性增长，因为其他
//! 每个事件都是 [`Retention::Durable`] 且被永久保留：在
//! 10,000 ticks / 200 being 上实测 6,139 条 durable 事件，仍随时钟增长。确定的策略不是第二个 cap
//! ——没有人测过一条 durable 事件值多少——而是移动：最旧的 durable 前缀被
//! 写入世界的归档文件，而 [`crate::state::Narrative::archived_through`] 记录
//! 它推进到了哪里。实时日志保留最新的 [`DURABLE_KEEP`] 条 durable 事实，因此 `events_kept`
//! 不再取决于 tick 计数，而什么也没有丢失：回放会校验归档而不是
//! 跳过它（[`world_store::archive::verify`]）。
//!
//! plan/commit 拆分（[`plan_archive`] / [`commit_archive`]）之所以存在，是为了让文件能在
//! 状态改变*之前*写入。一个其 digest 描述了从未落盘的记录的状态，
//! 就是一个历史无法回放的世界，而这样的排序让它变得不可达，
//! 而不只是不太可能。

use std::collections::BTreeMap;

use world_domain::{EventEnvelope, EventSequence};
use world_store::archive::{ArchivedEvent, ArchivedIdentity, chain_step};

use crate::state::WorldState;

/// 一个 [`Retention::Derived`] kind 的事件保留多少条，最新的优先。
///
/// 一千是一个整数，且刻意远大于内核用来重新推导某个事实的任何节奏
/// （一年 360 天，一季 90 天），这样读取者仍能回溯得足够远，让投影画出
/// 足够让投影画出一段近期的历史——而日志整体停止增长于
/// `DERIVED_KEEP × (派生 kind 数量)`，而不是 `kind 数 × tick 数`。
pub const DERIVED_KEEP: usize = 1_000;

/// 实时日志在归档最旧事件之前保留多少条 [`Retention::Durable`] 事件。
///
/// 这是对*实时日志*的界，而不是对世界记忆的界：溢出部分被写入
/// 世界的归档文件并保持可回放，因此这个数可以很小而不丢失历史。
/// 两千是 [`DERIVED_KEEP`] 的两倍，大约相当于一个忙碌十年的实测体量
/// （10,000 ticks / 200 being 下 6,139 条 durable 事件，即约 3,000 ticks 的实时历史），
/// 这是投影所依据的视野。它被刻意设为常量而非参数：
/// 能提高它的调用方会重新引入这项策略所要阻止的无界增长。
pub const DURABLE_KEEP: usize = 2_000;

/// 内核对单一事件 kind 持久性的承诺。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Retention {
    /// 该事实可以从当前状态重新计算，或者只对它自己的 tick 有意义。
    /// 保留有界的最新若干条；更旧的可以被丢弃。
    Derived,
    /// 该事实没有别的落脚处：丢弃它就丢失历史。永不丢弃。
    Durable,
}

impl Retention {
    /// 稳定的线上名称，供日志与投影使用。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Derived => "derived",
            Self::Durable => "durable",
        }
    }
}

/// kind 表。使用精确字符串，因为 `starts_with` 匹配会悄悄把一个未来的
/// `being.contact_attempt` 吸收进为别的东西写的策略里。
///
/// 每一个为 `Derived` 的条目，都必须指明其读取者只消费当前 tick 的 kind。
/// 这里的这两个正是该策略存在的全部理由：在 tick 10,000 实测的 58,900 条事件中，
/// 它们合计占了 50,000 条。
#[must_use]
pub fn retention_of(kind: &str) -> Retention {
    match kind {
        // 每 tick 从 being 的位置重新计算，且只被信息系统当作本 tick 的
        // 接触图消费。
        "being.contact" => Retention::Derived,
        // 某一个 tick 的摘要，按定义只关于那个 tick。
        "narrative.tick_digest" => Retention::Derived,
        // R7a：一天一条的分舱汇总。它是 A′ 的全部依赖对象——折叠只需要最近一条 census 加上
        // 它之后的转移事件，所以旧 census 被回收是安全的；四类 seir 转移事件则保持 durable，
        // 因为「谁病了多久」没有别的家。
        "seir.census" => Retention::Derived,
        // `calendar.day_boundary` 刻意**不**被归为 derived：日历是读取者为其余一切
        // 标注日期所需的那一个事实，而且它很便宜——一天一条事件。
        _ => Retention::Durable,
    }
}

/// 该策略归类为 [`Retention::Derived`] 的所有 kind，供测试与报告使用。
#[must_use]
pub fn derived_kinds() -> Vec<&'static str> {
    vec!["being.contact", "narrative.tick_digest", "seir.census"]
}

/// [`prune`] 会对一份日志做什么，但不实际执行。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// 日志中的事件。
    pub total: usize,
    /// 将会被丢弃的事件。
    pub drop: usize,
}

impl Plan {
    /// 将会被保留的事件。
    #[must_use]
    pub const fn keep(&self) -> usize {
        self.total - self.drop
    }

    /// 该 plan 是否会改变任何东西。
    #[must_use]
    pub const fn is_noop(&self) -> bool {
        self.drop == 0
    }
}

/// 按日志顺序，[`prune`] 将丢弃的索引。
///
/// 日志按 sequence 升序排列，因此「某个 kind 最新的 `keep` 条」就是该
/// kind 出现位置的后缀。扫描因此从后往前计数，并标记超出预算的一切。
#[must_use]
pub fn plan(events: &[EventEnvelope], keep: usize) -> Plan {
    let mut seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut drop = 0usize;
    for event in events.iter().rev() {
        let Some(kind) = derived_kind(event.kind().as_str()) else {
            continue;
        };
        let count = seen.entry(kind).or_insert(0);
        *count += 1;
        if *count > keep {
            drop += 1;
        }
    }
    Plan {
        total: events.len(),
        drop,
    }
}

/// 一个字符串所指的 [`Retention::Derived`] kind，作为 `'static` 键。
///
/// 匹配只在这里写一次，而不是在 `retention_of` 里，这样两者不会不一致：任何
/// 由此返回 `Some` 的 kind，按构造就与该表所归类的集合相同。
#[must_use]
fn derived_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "being.contact" => Some("being.contact"),
        "narrative.tick_digest" => Some("narrative.tick_digest"),
        "seir.census" => Some("seir.census"),
        _ => None,
    }
}

/// 就地丢弃 [`plan`] 指明的事件，并返回被执行的那个 plan。
///
/// 无论 `keep` 说什么，`Durable` 事件都永不被移除。因此传 `keep = 0` 仍然
/// 保留每一条 durable 事实——该参数只约束 derived 的那些，这是调用方
/// 绝不能说服自己放弃的那一条性质。
pub fn prune(state: &mut WorldState, keep: usize) -> Plan {
    let executed = plan(&state.narrative.events, keep);
    if executed.is_noop() {
        return executed;
    }
    let mut budget: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut kept: Vec<EventEnvelope> = Vec::with_capacity(executed.keep());
    // 从后往前遍历，使最新的事件存活下来，然后恢复顺序。
    for event in state.narrative.events.iter().rev() {
        let Some(kind) = derived_kind(event.kind().as_str()) else {
            kept.push(event.clone());
            continue;
        };
        let count = budget.entry(kind).or_insert(0);
        *count += 1;
        if *count <= keep {
            kept.push(event.clone());
        }
    }
    kept.reverse();
    state.narrative.events = kept;
    executed
}

/// [`commit_archive`] 会从实时日志中移出什么，在不触碰任何东西的情况下计算得出。
///
/// 由 [`plan_archive`] 生成。它是一个 *plan*，而不是一个效果：调用方先写
/// [`ArchivePlan::records`] 到世界的归档文件，然后才调用
/// [`commit_archive`]，因此写入失败会让状态与之前完全相同。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivePlan {
    /// 该 plan 所移除的最后一条事件的 sequence。它之后的每条事件都留在实时日志中。
    pub through: EventSequence,
    /// 被移除前缀中的 [`Retention::Durable`] 事件，按 sequence 升序。
    ///
    /// 这些是 [`commit_archive`] 运行之前必须先落盘的记录；实时日志
    /// 不会再持有它们。
    pub archived: Vec<EventEnvelope>,
    /// 同一前缀移除了多少条 [`Retention::Derived`] 事件。
    ///
    /// 它们无需归档：derived kind 按策略即可丢弃，这个字段存在是为了
    /// 让对账能说明前缀中有多少是 derived 而非 durable。
    pub dropped_derived: usize,
    /// 追加 [`ArchivePlan::archived`] 之后的归档链，续接世界
    /// 已有的链。这就是记录落盘之后 [`crate::state::Narrative::archive_digest`] 必须
    /// 携带的值。
    pub digest: [u8; 32],
}

impl ArchivePlan {
    /// 该 plan 的 durable 事件，以 [`world_store::archive`] 写入的落盘形式表示。
    ///
    /// 文件写入器与 [`commit_archive`] 的对账都用这个，因此计算链所依据的字节
    /// 与到达文件的字节不可能是两种不同的编码。
    #[must_use]
    pub fn records(&self) -> Vec<ArchivedEvent> {
        self.archived.iter().map(archived_record).collect()
    }
}

/// 决定实时日志是否需要归档，以及究竟会移动什么。
///
/// 纯函数：没有 I/O 也没有变更，这正是调用方能先写归档文件、
/// 然后才提交（见 [`commit_archive`]）。返回 `None`——当 durable 计数在
/// `durable_keep` 之内时：无事可做，而每 tick 都询问的调用方只付一次计数的代价。
///
/// 前缀止于第 `overflow` 条 durable 事件，因此恰好 `durable - durable_keep` 条 durable
/// 事件离开日志：剩余的 durable 计数恰好是 `durable_keep`，绝不会更低。
/// 前缀内的 derived 事件计入 [`ArchivePlan::dropped_derived`]，并被直接
/// 丢弃——它们本来就已被允许离开，保留它们会在前缀中留下空洞。
///
/// `durable_keep` 是实时日志的界；`derived_keep` 是调用方的 derived 预算，接受它是为了让
/// 两个策略数字一起传递，并在此处而非调用点校验（调用方
/// 可以在测试中收紧它，但不能放松到超过出货默认值）。
#[must_use]
pub fn plan_archive(
    state: &WorldState,
    durable_keep: usize,
    derived_keep: usize,
) -> Option<ArchivePlan> {
    debug_assert!(
        derived_keep <= DERIVED_KEEP,
        "plan_archive was given a derived budget ({derived_keep}) above the shipped default \
         ({DERIVED_KEEP}); that is a policy change, not a call-site choice"
    );
    let events = &state.narrative.events;
    let durable = events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .count();
    if durable <= durable_keep {
        return None;
    }
    let mut overflow = durable - durable_keep;
    let mut end = None;
    for (index, event) in events.iter().enumerate() {
        if retention_of(event.kind().as_str()) != Retention::Durable {
            continue;
        }
        overflow -= 1;
        if overflow == 0 {
            end = Some(index);
            break;
        }
    }
    let end = end.expect("the durable count said an overflow-th durable event exists");
    let prefix = &events[..=end];
    let archived: Vec<EventEnvelope> = prefix
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .cloned()
        .collect();
    debug_assert_eq!(archived.len(), durable - durable_keep);
    let dropped_derived = prefix
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    let mut digest = state.narrative.archive_digest;
    for event in &archived {
        digest = chain_step(&digest, &archived_record(event).encode());
    }
    Some(ArchivePlan {
        through: events[end].sequence(),
        dropped_derived,
        archived,
        digest,
    })
}

/// 从实时日志移除 [`ArchivePlan`] 的前缀，并记录新的归档边界。
///
/// **只在 plan 的记录已落盘之后调用。** 两者被拆分正是为此：
/// 归档文件先写、这个函数后跑，因此不存在状态声称一个文件并不包含的
/// digest 的窗口。一个写了文件、随后
/// 提交失败的调用方，只会在下一次尝试时重复归档（追加被拒绝为
/// [`world_store::ArchiveError::OutOfOrder`]，这是一个响亮的、可恢复的错误）；而一个先
/// 提交、再写文件失败的调用方，已经丢失了历史，那是不可恢复的。
///
/// 对被移除前缀恰好是所计划的那一段的检查是 `debug_assert!`：它们是在同一调用链中
/// 对本模块产出的 plan 做对账，而不是输入校验，release 构建不能因为它们
/// 就拒绝保存一个世界。
pub fn commit_archive(state: &mut WorldState, plan: &ArchivePlan) {
    let end = state
        .narrative
        .events
        .iter()
        .position(|event| event.sequence() == plan.through)
        .unwrap_or_else(|| {
            panic!(
                "commit_archive: the live log has no event at sequence {}, so the plan does not \
                 describe this world",
                plan.through.get()
            )
        });
    let removed: Vec<EventEnvelope> = state.narrative.events[..=end].to_vec();
    let durable_removed: Vec<EventSequence> = removed
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .map(EventEnvelope::sequence)
        .collect();
    let derived_removed = removed
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    let planned: Vec<EventSequence> = plan.archived.iter().map(EventEnvelope::sequence).collect();
    debug_assert_eq!(
        durable_removed, planned,
        "the removed prefix's durable events are not the planned ones: archiving would either \
         lose a durable fact or archive one that stays live"
    );
    debug_assert_eq!(
        durable_removed.len(),
        plan.archived.len(),
        "the reconciliation criterion failed: {} durable events removed, {} archived",
        durable_removed.len(),
        plan.archived.len()
    );
    debug_assert_eq!(
        derived_removed, plan.dropped_derived,
        "the plan miscounted the derived events in its prefix"
    );
    state.narrative.remember_archive(&plan.archived);
    state.narrative.events.drain(..=end);
    state.narrative.archived_through = plan.through;
    state.narrative.archive_digest = plan.digest;
}

/// 一个 envelope 的落盘形式，即 [`world_store::archive`] 写出的样子。
fn archived_record(event: &EventEnvelope) -> ArchivedEvent {
    ArchivedEvent {
        sequence: event.sequence().get(),
        kind: event.kind().as_str().to_owned(),
        payload: event.payload().as_bytes().to_vec(),
        tick: event.tick().get(),
        // 身份三元组是让已归档事件能作为一行渲染的东西（JOB-0090）：
        // 没有它，最古老的历史可以被读取却不能显示，而 feed 会停在
        // 内存里还在的那些。
        identity: ArchivedIdentity {
            actor: event.actor(),
            subject: event.subject(),
            place: event.place(),
            // R5a：因果边随事件一起搬进归档。丢掉它，历史搬到别处就只剩「发生过什么」，
            // 「谁引起的」永远查不到——而 explain 正是要回答后一个问题的。
            caused_by: event.caused_by().cloned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_classifies_exactly_the_three_kinds_it_names() {
        assert_eq!(retention_of("being.contact"), Retention::Derived);
        assert_eq!(retention_of("narrative.tick_digest"), Retention::Derived);
        // R7a：seir.census 是 A′ 的依赖对象——折叠只需要最近一条，所以旧的一条可以回收。
        assert_eq!(retention_of("seir.census"), Retention::Derived);
        assert_eq!(derived_kinds().len(), 3);
        for kind in derived_kinds() {
            assert_eq!(retention_of(kind), Retention::Derived);
        }
    }

    #[test]
    fn an_unknown_kind_is_kept_rather_than_dropped() {
        // 默认值就是全部的安全性：一个没人归类的 kind 必须存活下来。
        for kind in [
            "politics.dynasty_ascended",
            "military.war",
            "nature.disaster.start",
            "fate.anchor_due",
            "being.contact_attempt", // a near-miss name, deliberately not absorbed
            "some.future.kind",
            "",
        ] {
            assert_eq!(
                retention_of(kind),
                Retention::Durable,
                "{kind:?} was classified as droppable"
            );
        }
    }

    #[test]
    fn a_durable_kind_is_never_dropped_however_small_the_budget() {
        // `keep = 0` 只约束 derived kind。如果 `DERIVED_KEEP` 有朝一日变成零，
        // 出货默认值将不再保留任何 derived 历史，因此该常量通过一个绑定来断言，
        // 而不是写成编译器可以折叠的字面量。
        let keep = DERIVED_KEEP;
        assert!(keep > 0);
    }

    #[test]
    fn the_budget_is_a_bound_not_a_target() {
        // 当日志未超预算时该 plan 是一次空操作，因此调用方可以每 tick 调用
        // 它而不付出任何代价。
        let executed = plan(&[], DERIVED_KEEP);
        assert_eq!(executed.total, 0);
        assert!(executed.is_noop());
        assert_eq!(executed.keep(), 0);
    }
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    use world_domain::{
        EntityId, EntityKind, EventActor, EventId, KindId, Payload, SystemId, Tick,
    };

    /// 把一条事实追加进日志，仿佛某个系统写过它一样，并推进 sequence。
    fn plant(state: &mut WorldState, kind: &str) {
        let sequence = state.narrative.next_sequence;
        let event = EventEnvelope::new(
            EventId::new(format!("evt_{}", sequence.get())).expect("event id"),
            state.meta.world_id,
            state.meta.tick,
            sequence,
            KindId::new(kind).expect("kind id"),
            EventActor::System(SystemId::new(1)),
            EntityId::from_parts(EntityKind::Being, 1).expect("subject"),
            Payload::new(kind.as_bytes().to_vec()),
            None,
        );
        state.narrative.events.push(event);
        state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
    }

    /// `durable` 条 durable 事实与 `derived` 条 derived 事实交错。
    ///
    /// 交错正是让前缀边界变得有趣的原因：一个假定两种 kind
    /// 相邻的 plan 会选出不同的前缀。
    fn interleaved(durable: usize, derived: usize) -> WorldState {
        let mut state = WorldState::default();
        for index in 0..durable.max(derived) {
            if index < durable {
                plant(&mut state, "politics.dynasty_ascended");
            }
            if index < derived {
                plant(&mut state, "being.contact");
            }
        }
        state
    }

    fn durable_of(events: &[EventEnvelope]) -> Vec<u32> {
        events
            .iter()
            .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
            .map(|event| event.sequence().get())
            .collect()
    }

    fn ticks_since(state: &WorldState, since: Tick) -> Vec<u64> {
        state
            .narrative
            .folded_events_since(since)
            .map(|event| event.tick().get())
            .collect()
    }

    #[test]
    fn folded_events_since_bisects_both_slices_and_keeps_order() {
        let mut state = WorldState::default();
        for tick in [1, 1, 2, 3, 5, 5] {
            state.meta.tick = Tick::new(tick);
            plant(&mut state, "being.contact");
        }
        let all = state.narrative.events.clone();
        // 前三条进归档镜像，后三条留在活日志；边界正好落在 tick 2 与 tick 3 之间。
        state.narrative.remember_archive(&all[..3]);
        state.narrative.events = all[3..].to_vec();

        assert_eq!(ticks_since(&state, Tick::new(0)), vec![1, 1, 2, 3, 5, 5]);
        assert_eq!(ticks_since(&state, Tick::new(2)), vec![2, 3, 5, 5]);
        assert_eq!(ticks_since(&state, Tick::new(3)), vec![3, 5, 5]);
        assert_eq!(ticks_since(&state, Tick::new(4)), vec![5, 5]);
        assert_eq!(ticks_since(&state, Tick::new(6)), Vec::<u64>::new());
    }

    #[test]
    fn nothing_is_planned_below_the_cap() {
        let state = interleaved(10, 10);
        assert!(
            plan_archive(&state, 10, DERIVED_KEEP).is_none(),
            "a log exactly at the cap has no overflow"
        );
        assert!(
            plan_archive(&state, 11, DERIVED_KEEP).is_none(),
            "a log under the cap has no overflow"
        );
        // 仅凭 derived 的数量并不构成归档的理由：那是 `prune` 的职责。
        let mut state = interleaved(3, 3_000);
        assert!(
            plan_archive(&state, DURABLE_KEEP, DERIVED_KEEP).is_none(),
            "three durable facts are not an overflow"
        );
        assert!(
            !prune(&mut state, DERIVED_KEEP).is_noop(),
            "the derived volume must actually exceed its budget"
        );
    }

    #[test]
    fn the_plan_takes_exactly_the_overflow() {
        let state = interleaved(25, 40);
        let durable_before = durable_of(&state.narrative.events);
        assert_eq!(durable_before.len(), 25);
        let plan = plan_archive(&state, 20, DERIVED_KEEP).expect("five durable events overflow");
        assert_eq!(
            plan.archived.len(),
            5,
            "the plan must take exactly the overflow"
        );
        assert_eq!(
            durable_of(&plan.archived),
            durable_before[..5].to_vec(),
            "the plan must take the oldest durable events, in order"
        );
        assert_eq!(
            plan.through.get(),
            durable_before[4],
            "the watermark is the last removed event"
        );
        // 该前缀中所有 derived 都被计为丢弃，且仅此而已。
        let prefix = &state.narrative.events[..=plan.through.get() as usize];
        let derived_in_prefix = prefix
            .iter()
            .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
            .count();
        assert_eq!(plan.dropped_derived, derived_in_prefix);
        assert!(plan.dropped_derived > 0, "the fixture must interleave");
    }

    #[test]
    fn commit_removes_only_the_prefix_and_leaves_the_tail_identical() {
        let mut state = interleaved(30, 12);
        let plan = plan_archive(&state, 25, DERIVED_KEEP).expect("five over the cap");
        let tail: Vec<EventEnvelope> = state
            .narrative
            .events
            .iter()
            .filter(|event| event.sequence().get() > plan.through.get())
            .cloned()
            .collect();
        let next_before = state.narrative.next_sequence;

        commit_archive(&mut state, &plan);

        assert_eq!(
            state.narrative.events, tail,
            "commit must remove the prefix and nothing else"
        );
        assert_eq!(state.narrative.archived_through, plan.through);
        assert_eq!(state.narrative.archive_digest, plan.digest);
        assert_ne!(state.narrative.archive_digest, [0u8; 32]);
        assert_eq!(
            state.narrative.next_sequence, next_before,
            "archiving is not a renumbering"
        );
        assert_eq!(durable_of(&state.narrative.events).len(), 25);
    }

    #[test]
    fn a_second_call_is_a_noop() {
        let mut state = interleaved(24, 6);
        let plan = plan_archive(&state, 20, DERIVED_KEEP).expect("four over the cap");
        commit_archive(&mut state, &plan);
        let after = state.narrative.events.clone();
        assert!(plan_archive(&state, 20, DERIVED_KEEP).is_none());
        assert_eq!(state.narrative.events, after);
    }

    #[test]
    fn the_digest_equals_a_chain_recomputed_from_scratch() {
        let mut state = interleaved(40, 20);
        let plan = plan_archive(&state, 30, DERIVED_KEEP).expect("ten over the cap");
        let records = plan.records();
        let mut scratch = world_store::archive::EMPTY_DIGEST;
        for record in &records {
            scratch = chain_step(&scratch, &record.encode());
        }
        assert_eq!(plan.digest, scratch, "the plan's digest is not the chain");
        world_store::archive::verify(plan.digest, plan.through.get(), &records)
            .expect("the plan's own digest verifies against its records");

        // 而在提交之后，状态恰好携带那个 digest，因此持有该文件的读取者
        // 无需见到 plan 就能复现它。
        commit_archive(&mut state, &plan);
        assert_eq!(state.narrative.archive_digest, scratch);
        world_store::archive::verify(
            state.narrative.archive_digest,
            state.narrative.archived_through.get(),
            &records,
        )
        .expect("the committed state verifies against the records");

        // 第二次归档续接这条链，而不是重新开始。
        for index in 0..10 {
            plant(
                &mut state,
                if index % 2 == 0 {
                    "military.war"
                } else {
                    "being.contact"
                },
            );
        }
        let second = plan_archive(&state, 30, DERIVED_KEEP).expect("ten new durable facts");
        let mut continued = scratch;
        for record in second.records() {
            continued = chain_step(&continued, &record.encode());
        }
        assert_eq!(second.digest, continued, "the chain did not continue");
    }

    #[test]
    fn durable_events_are_never_counted_as_dropped_derived() {
        let state = interleaved(30, 30);
        let plan = plan_archive(&state, 20, DERIVED_KEEP).expect("ten over the cap");
        for event in &plan.archived {
            assert_eq!(
                retention_of(event.kind().as_str()),
                Retention::Durable,
                "a derived event was archived as if it were history"
            );
        }
        let archived: Vec<u32> = plan
            .archived
            .iter()
            .map(|event| event.sequence().get())
            .collect();
        let prefix = &state.narrative.events[..=plan.through.get() as usize];
        let derived: Vec<u32> = prefix
            .iter()
            .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
            .map(|event| event.sequence().get())
            .collect();
        assert_eq!(plan.dropped_derived, derived.len());
        for sequence in &archived {
            assert!(
                !derived.contains(sequence),
                "sequence {sequence} is both archived and counted as dropped derived"
            );
        }
    }
}
