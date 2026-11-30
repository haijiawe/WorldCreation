//! RNG API 中可失败部分返回的错误。
//!
//! 本 crate 不依赖第三方库（只用 std），因此该类型手写实现 [`core::fmt::Display`]
//! 与 [`std::error::Error`]，而不是用 `thiserror` 派生。
//!
//! 每个变体都是原因确定的*编程*错误：它们都不会随
//! 机器、时钟、线程调度或遍历顺序而变化，因此调用方吞掉一个错误
//! 也无法造成可观测的世界快照变化。

use core::fmt;

/// RNG API 的一次可复现失败。
///
/// # 确定性说明
///
/// 这些错误是冻结契约的一部分：它们是抽取 API 唯一可能失败的方式，
/// 并且每一个命名的都是调用方错误（空上界、未排序输入、已耗尽的流），
/// 而不是环境状况。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RngError {
    /// 该流已产出其 `(world_seed, system_id, entity_id, tick, purpose_id)`
    /// 可用的全部 `2^32` 个块，没有更多 `draw_index` 值可用。
    ///
    /// 调用方必须迁移到新的 `(tick, purpose_id, draw_index = 0)` 键，
    /// 而不是让 `draw_index` 回绕，因为回绕会重放旧值。
    StreamExhausted,
    /// 请求了 `u32_below(0)`；上界至少必须是 1。
    EmptyBound {
        /// 被拒绝的上界（总是 `0`）。
        bound: u32,
    },
    /// 以 `low >= high` 调用了 `i64_in(low, high)`，这描述的是一个
    /// 空半开区间。
    EmptyRange {
        /// 被拒绝的闭区间下端。
        low: i64,
        /// 被拒绝的开区间上端。
        high: i64,
    },
    /// 对空输入调用了 `choose`。
    EmptyInput,
    /// 输入的元素多于 `u32::MAX`，而冻结的
    /// 基于 `draw_index` 的索引无法寻址这么多。
    InputTooLarge {
        /// 被拒绝的长度。
        len: usize,
    },
    /// 用这样的输入构造了 [`crate::sample::SortedInput`]：其元素在 `index` 处
    /// 不是严格升序（即 `items[index - 1] >= items[index]`）。
    NotStrictlyAscending {
        /// 第一个不大于其前驱的元素下标。
        index: usize,
    },
    /// 在要求确定性顺序的地方提供了 `HashMap`。
    ///
    /// `HashMap` 的遍历顺序取决于哈希种子与插入
    /// 历史，而不仅仅取决于内容，因此直接从中采样会让
    /// 结果依赖进程内的随机性。
    HashOrderNotDeterministic,
}

impl fmt::Display for RngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StreamExhausted => f.write_str(
                "rng stream exhausted: draw_index has used all 2^32 blocks for this (tick, purpose)",
            ),
            Self::EmptyBound { bound } => {
                write!(f, "empty bound: u32_below requires bound >= 1, got {bound}")
            }
            Self::EmptyRange { low, high } => write!(
                f,
                "empty range: i64_in requires low < high, got low={low} high={high}"
            ),
            Self::EmptyInput => f.write_str("empty input: cannot choose from zero candidates"),
            Self::InputTooLarge { len } => write!(
                f,
                "input too large: {len} elements exceed the u32 index space of draw_index"
            ),
            Self::NotStrictlyAscending { index } => write!(
                f,
                "input is not strictly ascending at index {index}: derived order would be ambiguous"
            ),
            Self::HashOrderNotDeterministic => f.write_str(
                "hash map iteration order is not a function of its contents; sort first or use \
                 SortedInput::sorted_from_hash_map",
            ),
        }
    }
}

impl std::error::Error for RngError {}
