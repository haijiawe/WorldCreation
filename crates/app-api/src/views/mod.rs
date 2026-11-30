//! 为只写事实的模拟层准备的读模型。
//!
//! 模拟里有六个层从不写派生状态：`politics`（系统 28/29/30）、
//! `military` (31/32), `exploration` (33/34), `stage` (35/36), `industry` (37) and `culture`
//! （24）。它们每一个只把 [`world_domain::EventEnvelope`] 事实追加到日志，别的什么都不做，因此
//! 调用方能看到的关于它们的一切，都是*对事实日志的一次折叠*。
//!
//! 这次折叠在 `world-sim` 内部已经存在：每一层都有一个账本，带一个
//! 能把事实变成记录的 `from_events` 或 `fold` 入口。这些视图是盖在
//! 那些账本之上的一层薄读模型 —— 它们从不手工重新解码 payload，也
//! 从不编造这个 crate 造不出来的记录。它们额外提供的是：
//!
//! * **线上形状。** Base32 的 [`EntityId`] 与十进制的 `u64` id 会变成 `String`，每个枚举
//!   都变成它稳定的线上名字，基点仍是 `i32`/`i16` 数字。这遵循
//!   投影 DTO 已经在用的同一套规则，因此整个应用共用一种 JSON 方言。
//! * **名字。** 调用方在 id 旁边还能拿到 being、阵营、地点与区域的名字。
//! * **一个覆盖率信号。** [`coverage::Coverage`] 说明日志里每种事实一共有
//!   多少条被记录、这个 crate 自己的解码器能读出多少条、又有多少条被裁掉。一个只会静默返回空账本的
//!   读模型是在骗人；这个模型可以被追问。
//!
//! # 如何解读覆盖率信号
//!
//! [`coverage::Coverage::verdict`] 给出一个层四种可能的状态：
//!
//! | verdict | 含义 |
//! | --- | --- |
//! | `no_facts_written` | 日志为空，因为什么都还没发生 |
//! | `log_pruned` | 明明提交过 event，日志却为空：历史被丢弃了 |
//! | `payloads_unreadable` | 事实在，但这个 crate 的解码器拒绝了它们的 payload |
//! | `complete` | 每种事实的每一条都干净地折叠完成 |
//!
//! # 为什么「被裁掉」瞒不过这六个层
//!
//! [`world_sim::retention`] 把每一种事实归类为 `Durable` 或 `Derived`；只有 `Derived`
//! 的那几类会被裁掉，而简报里提到的五个层只写 `Durable` 种类 —— culture 的种类
//! 也不在 `Derived` 列表上，所以六层都成立。于是对这六个视图来说，一份被裁空的
//! 日志*按协议*不可能出现 —— 但 [`coverage::Coverage`] 仍然
//! 把它当数据报告出来，而不是断言它，因为某一层的种类被
//! 重新分类的那天，就是一个沉默的空视图变成谎言的那天。

use world_domain::EntityId;
use world_sim::state::WorldState;

pub mod coverage;
pub mod culture;
pub mod exploration;
pub mod industry;
pub mod military;
pub mod politics;
pub mod stage;

/// `id` 所指实体的可读名字，前提是世界知道它。
///
/// 读取状态自己的映射表，所以一个从未被物化过的 id —— 一个合成的测试 id、一个
/// 已经不存在的区域 —— 干脆就没有名字，而不是一个编出来的名字。
///
/// `pub(crate)` 是因为 [`crate::state_view`] 那一族也要在同一批状态 map 里查名字：名字只有
/// 一套查法，两个族各写一份就会在下一次加实体种类时分叉。
pub(crate) fn display_name(state: &WorldState, id: EntityId) -> Option<String> {
    state
        .physical
        .locations
        .get(&id)
        .map(|location| location.name.clone())
        .or_else(|| {
            state
                .society
                .beings
                .get(&id)
                .map(|being| being.name.clone())
        })
        .or_else(|| {
            state
                .society
                .factions
                .get(&id)
                .map(|faction| faction.name.clone())
        })
        .or_else(|| {
            state
                .physical
                .regions
                .get(&id)
                .map(|region| region.name.clone())
        })
}
