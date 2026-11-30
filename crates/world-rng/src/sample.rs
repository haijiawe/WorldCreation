//! 确定性采样辅助：在有序输入上做 `shuffle` 与 `choose`。
//!
//! # 为什么需要一个专门的输入类型
//!
//! `shuffle` 与 `choose` 必须可复现。它们的结果取决于候选列表的
//! *顺序*，因此候选列表必须只由它的内容决定。
//! [`std::collections::HashMap`] 的遍历顺序取决于哈希种子与
//! 插入历史，因此同一份 command 日志的两次运行可能把相同内容洗成
//! 不同的顺序。那正是 `docs/01-architecture.md` §3 所禁止的
//! `HashMap` 顺序风险。
//!
//! 因此 [`SortedInput`] 在其不变量中编码了「严格升序」：
//!
//! * [`SortedInput::new`] 以
//!   [`RngError::NotStrictlyAscending`] 拒绝未排序或重复的输入，而不是悄悄把拿到手的
//!   那个顺序洗一遍；
//! * [`SortedInput::from_hash_map`] 总是以
//!   [`RngError::HashOrderNotDeterministic`] 失败，因此该风险无法被
//!   误触；
//! * [`SortedInput::sorted_from_hash_map`] 是显式的逃生舱口：它先
//!   排序（并去重），因此结果是内容的函数；
//! * [`SortedInput::from_btree_map`] 直接被接受，因为 `BTreeMap`
//!   按定义就是按键升序遍历的。
//!
//! 本模块中没有任何东西查询时钟、线程 id、地址或哈希种子，因此
//! 采样仅凭冻结的键即可复现。

use std::collections::{BTreeMap, HashMap};

use crate::draws::RngStream;
use crate::error::RngError;
use crate::key::RngKey;

/// 一个带有「严格升序、无重复」不变量的候选列表。
///
/// 正是这个不变量让 [`SortedInput::shuffled`] 成为元素自身的函数：
/// 任何两个含相同元素的列表都有相同的顺序，因此它们
/// 洗出的结果也相同。
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SortedInput<T> {
    items: Vec<T>,
}

impl<T: Ord> SortedInput<T> {
    /// 仅当 `items` 严格升序时才接受它。
    ///
    /// 以 [`RngError::NotStrictlyAscending`] 返回第一个违规
    /// 下标。重复项同样被拒绝，因为一个重复项会让 `choose`
    /// 给两个相同候选加权，也会让洗牌结果取决于
    /// 哪一份拷贝被放在哪里。
    pub fn new(items: Vec<T>) -> Result<Self, RngError> {
        for index in 1..items.len() {
            if items[index - 1] >= items[index] {
                return Err(RngError::NotStrictlyAscending { index });
            }
        }
        Ok(Self { items })
    }

    /// 把任意迭代器排序去重成一个 [`SortedInput`]。
    ///
    /// 这是把无序数据引进来的确定性做法：结果顺序
    /// 是元素的函数，而不是它们如何到达的函数。
    pub fn from_sorted_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = T>,
    {
        let mut items: Vec<T> = iter.into_iter().collect();
        items.sort();
        items.dedup();
        Self { items }
    }
}

impl<K, V> SortedInput<(K, V)>
where
    K: Ord + Clone,
    V: Clone,
{
    /// 总是返回 [`RngError::HashOrderNotDeterministic`]。
    ///
    /// 这是一条刻意的、编译期可达的死胡同：`HashMap` 并不知道
    /// 稳定的顺序，因此直接从中采样是被禁止的，而不仅仅是
    /// 不建议。当内容就是预期的候选集合时，请用
    /// [`SortedInput::sorted_from_hash_map`]。
    pub fn from_hash_map(_map: &HashMap<K, V>) -> Result<Self, RngError> {
        Err(RngError::HashOrderNotDeterministic)
    }

    /// 采样前先按 key 排序 `HashMap`，因此内容完全决定
    /// 顺序。
    pub fn sorted_from_hash_map(map: &HashMap<K, V>) -> Self {
        let mut items: Vec<(K, V)> = map
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        // `HashMap` 内部的 key 唯一，因此按 key 排序本身就已经
        // 严格升序，不需要 `V: Ord`。
        items.sort_by(|left, right| left.0.cmp(&right.0));
        Self { items }
    }

    /// 接受一个 `BTreeMap`，其遍历顺序按契约为 key 升序。
    pub fn from_btree_map(map: &BTreeMap<K, V>) -> Self {
        let items: Vec<(K, V)> = map
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Self { items }
    }
}

impl<T> SortedInput<T> {
    /// 候选列表，处于其冻结的升序。
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        &self.items
    }

    /// 候选数量。
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 是否没有候选。
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 候选数量，以 `u32` 表示；超出时返回 [`RngError::InputTooLarge`]。
    fn len_u32(&self) -> Result<u32, RngError> {
        u32::try_from(self.items.len()).map_err(|_| RngError::InputTooLarge {
            len: self.items.len(),
        })
    }

    /// 用冻结的键均匀挑出一个候选。
    ///
    /// 对输入内容与键都是确定性的：两个含相同元素的
    /// [`SortedInput`] 对同一个键总是挑出同一个元素。
    /// 无物可挑时返回 [`RngError::EmptyInput`]。
    pub fn choose(&self, key: &RngKey) -> Result<&T, RngError> {
        if self.items.is_empty() {
            return Err(RngError::EmptyInput);
        }
        let len = self.len_u32()?;
        let index = key.u32_below(len)? as usize;
        Ok(&self.items[index])
    }
}

impl<T: Clone> SortedInput<T> {
    /// 返回候选的 Fisher–Yates 洗牌，由 `key` 驱动。
    ///
    /// 每次交换消耗一个 [`RngStream`] 位置（`len - 1` 次抽取），从该键自身的
    /// `draw_index` 开始。确定性：相同内容与相同键
    /// 在每个平台、每次运行都产生相同的排列。
    ///
    /// 对空输入或单元素输入，原样返回输入，且不消耗任何
    /// 流位置。
    pub fn shuffled(&self, key: &RngKey) -> Result<Vec<T>, RngError> {
        let len = self.items.len();
        let len_u32 = self.len_u32()?;
        let mut out = self.items.clone();
        if len < 2 {
            return Ok(out);
        }
        debug_assert_eq!(len_u32 as usize, len);
        let mut stream = RngStream::new(*key);
        for i in (1..len).rev() {
            // `i + 1 <= len <= u32::MAX`，因此该上界是合法的非零 u32。
            let bound = u32::try_from(i).map_err(|_| RngError::InputTooLarge { len })? + 1;
            let j = stream.next_u32_below(bound)? as usize;
            out.swap(i, j);
        }
        Ok(out)
    }
}
