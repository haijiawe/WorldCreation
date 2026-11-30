//! 逻辑时间与单调计数器（`docs/05-domain-runtime-contracts.md` §2.2）。
//!
//! 凡是跨边界的时间都是 [`Tick`]。墙钟可以决定要运行*多少*个 tick，但它永远不会成为世界时间，也不会参与任何决策。

use core::fmt;

use crate::DomainError;

/// 整数逻辑时间。一个 tick 是模拟的最小推进单位。
///
/// tick 只会前进。不存在为了追赶墙钟而跳过 tick 的路径：模拟过慢时只会上报背压并落后。
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
pub struct Tick(u64);

impl Tick {
    /// 世界的第一个 tick。
    pub const ZERO: Self = Self(0);

    /// 可表示的最后一个 tick。
    pub const MAX: Self = Self(u64::MAX);

    /// 包装一个原始的 tick 数值。
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// 原始 tick 数值。
    pub const fn get(self) -> u64 {
        self.0
    }

    /// 下一个 tick。
    ///
    /// # Panics
    ///
    /// 在 [`Tick::MAX`] 处会 panic。在耗尽属于可恢复错误的路径上请使用 [`Self::checked_next`]；
    /// 此处保留 panic 是为了让无法表示的 tick 显式报错，而不是静默回绕。
    #[must_use]
    pub const fn next(self) -> Self {
        match self.0.checked_add(1) {
            Some(next) => Self(next),
            None => panic!("tick overflow: the world reached the end of its logical time"),
        }
    }

    /// 下一个 tick；在 [`Tick::MAX`] 处为 `None`。
    pub const fn checked_next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }

    /// 前进 `delta` 个 tick；溢出时返回 `None`。
    pub const fn checked_add(self, delta: u64) -> Option<Self> {
        match self.0.checked_add(delta) {
            Some(sum) => Some(Self(sum)),
            None => None,
        }
    }
}

impl fmt::Display for Tick {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

/// 世界修订号，单调递增，每次成功提交增加一次。
///
/// 修订号是世界的并发令牌：命令声明它期望的修订号，任何会让修订号回退的提交都会被拒绝。
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
pub struct Revision(u64);

impl Revision {
    /// 世界首次提交之前的修订号。
    pub const ZERO: Self = Self(0);

    /// 可表示的最后一个修订号。
    pub const MAX: Self = Self(u64::MAX);

    /// 包装一个原始修订号。用于快照加载路径——在那里这个数字只是数据，而不是对未来的承诺。
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// 原始修订号。
    pub const fn get(self) -> u64 {
        self.0
    }

    /// 下一个修订号；在 [`Revision::MAX`] 处为 `None`。
    pub const fn checked_next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }

    /// 前进到 `target`。
    ///
    /// # Errors
    ///
    /// 当 `target` 不大于当前修订号（包括相等的情况）时返回 [`DomainError::RevisionRegression`]：
    /// 每次提交总是恰好让修订号增加一。
    pub fn advance_to(self, target: Self) -> Result<Self, DomainError> {
        if target.0 <= self.0 {
            return Err(DomainError::RevisionRegression {
                current: self,
                target,
            });
        }
        Ok(target)
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

/// 已注册模拟系统的标识符（`docs/05` §4.1）。
///
/// 注册时一次性分配；id 到系统的映射属于冻结的系统注册表，永不依赖发现顺序或注册顺序。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SystemId(u16);

impl SystemId {
    /// 第一个系统 id。
    pub const ZERO: Self = Self(0);

    /// 可表示的最后一个系统 id。
    pub const MAX: Self = Self(u16::MAX);

    /// 包装一个原始系统 id。
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    /// 原始系统 id。
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for SystemId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_advances_monotonically() {
        let mut tick = Tick::ZERO;
        assert_eq!(tick.get(), 0);
        for expected in 1..=1_000u64 {
            tick = tick.next();
            assert_eq!(tick.get(), expected);
            assert!(tick > Tick::ZERO);
        }
        assert_eq!(Tick::ZERO.next(), Tick::new(1));
        assert_eq!(Tick::new(41).checked_add(1), Some(Tick::new(42)));
        assert_eq!(Tick::MAX.get(), u64::MAX);
        assert_eq!(Tick::new(7).get(), 7);
    }

    #[test]
    fn tick_rejects_overflow() {
        assert_eq!(Tick::MAX.checked_next(), None);
        assert_eq!(Tick::MAX.checked_add(1), None);
        assert_eq!(Tick::new(u64::MAX - 1).checked_add(1), Some(Tick::MAX));
        assert_eq!(Tick::new(10).checked_add(u64::MAX), None);
    }

    #[test]
    #[should_panic(expected = "tick overflow")]
    fn tick_next_panics_at_the_end_of_logical_time() {
        let _ = Tick::MAX.next();
    }

    #[test]
    fn revision_only_moves_forward() {
        assert_eq!(Revision::ZERO.get(), 0);
        assert_eq!(Revision::ZERO.checked_next(), Some(Revision::new(1)));
        assert_eq!(Revision::MAX.checked_next(), None);
        assert_eq!(
            Revision::new(3).advance_to(Revision::new(4)),
            Ok(Revision::new(4))
        );
        assert!(matches!(
            Revision::new(5).advance_to(Revision::new(5)),
            Err(DomainError::RevisionRegression { .. })
        ));
        assert!(matches!(
            Revision::new(5).advance_to(Revision::new(4)),
            Err(DomainError::RevisionRegression { .. })
        ));
    }

    #[test]
    fn tick_and_revision_serialize_transparently() {
        assert_eq!(serde_json::to_string(&Tick::new(9)).expect("json"), "9");
        assert_eq!(
            serde_json::from_str::<Tick>("9").expect("json"),
            Tick::new(9)
        );
        assert_eq!(
            serde_json::to_string(&Revision::new(12)).expect("json"),
            "12"
        );
        assert_eq!(serde_json::to_string(&SystemId::new(3)).expect("json"), "3");
        assert_eq!(SystemId::ZERO.get(), 0);
        assert_eq!(SystemId::MAX.get(), u16::MAX);
    }
}
