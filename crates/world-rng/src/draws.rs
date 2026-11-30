//! 冻结键上的类型化抽取，以及显式的 `draw_index` 游标。
//!
//! # `draw_index` 约定
//!
//! 一个 `(world_seed, system_id, entity_id, tick, purpose_id)` 标识一条
//! *流*；`draw_index` 是该流内部的位置。本 crate 产出的每个值都是整个键的
//! 纯函数，因此：
//!
//! * `key.with_draw_index(n)` 与由同一个键构造的 [`RngStream`] 的第 `n` 个值
//!   是**同一个值**；
//! * 以不同顺序抽取、或跳过某些抽取，都不会改变给定 `draw_index` 处的
//!   值；
//! * 在某个系统的中间插入一次新的抽取不会移动任何东西，因为
//!   位置是显式的。
//!
//! 因此调用方必须把 `draw_index` 当作自己数据的一部分，而不是一个
//! 环境计数器：给每个*独立的随机变量*分配它自己的
//! `draw_index`；若某个系统每 tick 需要的抽取次数是变化的，
//! 那么这个次数必须从本身确定性的数据推导出来（绝不来自
//! `HashMap` 遍历顺序或墙钟时间）。
//!
//! 绝**不**能发生的事：两个独立变量使用同一个键。那就是
//! 流复用 bug，而 API 的形状刻意让这种复用总是需要
//! 显式写出同一个 `draw_index`。
//!
//! # 扩展方式
//!
//! 每次抽取取该键的基础块，再跑一次 `Philox4x32-10`：
//!
//! ```text
//! block(d, attempt) = Philox4x32-10(
//!     [ base[0] ^ d, base[1] ^ attempt, base[2], base[3] ],
//!     DRAW_DOMAIN_KEY )
//! ```
//!
//! 其中 `d` 是 `draw_index`，`attempt` 是拒绝循环的尝试序号
//! （第一次尝试为 0）。由于 `d` 与 `attempt` 被异或进*不同*的
//! 通道，两个不同的 `(draw_index, attempt)` 组合绝不可能产生相同的
//! 计数器输入，因此一次需要拒绝的有界抽取不会与任何
//! 其它抽取相撞。`attempt` 是内部细节：一次逻辑抽取总是恰好消耗
//! 一个 `draw_index`。
//!
//! # 从一个 128 位块中取出的值类型
//!
//! | 方法 | 来源 | 取值范围 |
//! |---|---|---|
//! | [`RngKey::u32`] | 字 0 | `0 ..= u32::MAX` |
//! | [`RngKey::u64`] | 字 0+1（字 0 为低位） | `0 ..= u64::MAX` |
//! | [`RngKey::f32_unit`] | 字 2，高 24 位 | `[0, 1)` |
//! | [`RngKey::u32_below`] | 字 0，拒绝采样 | `[0, bound)` |
//! | [`RngKey::i64_in`] | 字 0+1，拒绝采样 | `[low, high)` |
//!
//! 同一个 `draw_index` 的类型化视图按构造方式是相关的
//! （它们读同一个块）。只有当那些变量推进 `draw_index` 时，
//! 它们才属于不同的变量。

use crate::error::RngError;
use crate::key::{DRAW_DOMAIN_KEY, RngKey};
use crate::philox;

/// `2^-24`，可精确表示：`f32_unit` 把一个字的高 24 位映射到
/// `[0, 1)` 内 `2^-24` 的整数倍上。
const F32_UNIT_SCALE: f32 = 1.0 / 16_777_216.0;

/// 仍可产出的最大 `draw_index`（总共 `2^32` 个值）。
const MAX_DRAW_INDEX: u32 = u32::MAX;

impl RngKey {
    /// 该 `draw_index` 与拒绝尝试序号 `attempt` 对应的 128 位块。
    ///
    /// `attempt` 偏移的是不同的通道，因此相邻的尝试是独立
    /// 的值，而不是同一个值的旋转。
    #[inline]
    fn draw_block(self, attempt: u32) -> [u32; 4] {
        let base = self.base_block();
        philox::philox4x32_10(
            [
                base[0] ^ self.draw_index(),
                base[1] ^ attempt,
                base[2],
                base[3],
            ],
            DRAW_DOMAIN_KEY,
        )
    }

    /// 该 `draw_index` 的原始 128 位块。
    ///
    /// 优先使用类型化访问器；此方法是为哈希、golden 测试以及
    /// 需要全部 128 位的未来编码而存在的。
    #[inline]
    pub fn block_u32x4(self) -> [u32; 4] {
        self.draw_block(0)
    }

    /// 在整个取值范围内均匀分布的 `u32`。
    #[inline]
    pub fn u32(self) -> u32 {
        self.draw_block(0)[0]
    }

    /// 在整个取值范围内均匀分布的 `u64`（字 0 为低位）。
    #[inline]
    pub fn u64(self) -> u64 {
        let block = self.draw_block(0);
        u64::from(block[0]) | (u64::from(block[1]) << 32)
    }

    /// `[0, 1)` 内、粒度为 24 位的均匀 `f32`。
    ///
    /// 在 2^24 个值 `k / 2^24` 上严格均匀：高 24 位被
    /// 转成 `f32`（因为 `k < 2^24`，所以精确），再乘以 `2^-24`
    /// （同样精确）。它绝不会返回 `1.0`。
    #[inline]
    pub fn f32_unit(self) -> f32 {
        let block = self.draw_block(0);
        ((block[2] >> 8) as f32) * F32_UNIT_SCALE
    }

    /// `[0, bound)` 内的均匀整数。
    ///
    /// 使用带拒绝的 `% bound`（不是取模偏差），并对 2 的幂走掩码快路径。
    /// `bound == 0` 时返回 [`RngError::EmptyBound`]。
    pub fn u32_below(self, bound: u32) -> Result<u32, RngError> {
        if bound == 0 {
            return Err(RngError::EmptyBound { bound });
        }
        if bound.is_power_of_two() {
            // 精确：均匀字的低位同样均匀。
            return Ok(self.draw_block(0)[0] & (bound - 1));
        }
        let bound_u64 = u64::from(bound);
        // 只接受小于「能放进一个字的 bound 最大倍数」的候选，
        // 其余一律拒绝。这里 `zone > 0` 是因为 `bound` 在这里
        // 不是 2 的幂。
        let zone: u64 = (1_u64 << 32) - ((1_u64 << 32) % bound_u64);
        let mut attempt: u32 = 0;
        loop {
            let candidate = u64::from(self.draw_block(attempt)[0]);
            if candidate < zone {
                return Ok((candidate % bound_u64) as u32);
            }
            attempt = attempt.checked_add(1).ok_or(RngError::StreamExhausted)?;
        }
    }

    /// `[low, high)` 内的均匀整数。
    ///
    /// 无偏（在 64 位候选上做拒绝采样）。`low >= high` 时返回
    /// [`RngError::EmptyRange`]。`low = i64::MIN` 与
    /// `high = i64::MAX` 都是合法的：整个 `[i64::MIN, i64::MAX)` 区间
    /// 都可寻址。
    pub fn i64_in(self, low: i64, high: i64) -> Result<i64, RngError> {
        if low >= high {
            return Err(RngError::EmptyRange { low, high });
        }
        let span: u128 = (high as i128 - low as i128) as u128;
        if span == 1 {
            return Ok(low);
        }
        let zone: u128 = (1_u128 << 64) - ((1_u128 << 64) % span);
        let mut attempt: u32 = 0;
        loop {
            let block = self.draw_block(attempt);
            let candidate = u128::from(u64::from(block[0]) | (u64::from(block[1]) << 32));
            if candidate < zone {
                let offset = (candidate % span) as i128;
                return Ok((low as i128 + offset) as i64);
            }
            attempt = attempt.checked_add(1).ok_or(RngError::StreamExhausted)?;
        }
    }
}

/// 一条冻结键流上的显式游标。
///
/// 该流持有一个键，并在每次逻辑抽取时把 `draw_index` 前进一，因此
/// 它绝不会两次产出同一个块：序列恰好是
/// `key.draw_index(), key.draw_index() + 1, ...`，每个值都等于
/// 对应的纯 [`RngKey`] 抽取。
///
/// 一条流恰好产出 `2^32` 个值（`draw_index` 从 0 到 `u32::MAX`），
/// 之后永远报告 [`RngError::StreamExhausted`]。它绝不会让
/// `draw_index` 回绕，因为回绕会重放旧值。当某个 tick 或用途
/// 需要超过 `2^32` 次抽取时，那是设计错误：应当按
/// `entity_id` 或按新的 purpose 拆分工作。
///
/// ```
/// use world_rng::{Purpose, RngKey, RngStream};
///
/// let key = RngKey::builder()
///     .world_seed(1)
///     .system_id(2)
///     .entity_id(3)
///     .tick(4)
///     .purpose(Purpose::Terrain)
///     .draw_index(0)
///     .build();
///
/// let mut stream = RngStream::new(key);
/// let first = stream.next_u64().unwrap(); // == key.u64()
/// let second = stream.next_u64().unwrap(); // == key.with_draw_index(1).u64()
/// assert_eq!(first, key.u64());
/// assert_eq!(second, key.with_draw_index(1).u64());
/// assert_ne!(first, second);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RngStream {
    key: RngKey,
    exhausted: bool,
}

impl RngStream {
    /// 从该键自身的 `draw_index` 开始一条流。
    #[inline]
    pub const fn new(key: RngKey) -> Self {
        Self {
            key,
            exhausted: false,
        }
    }

    /// *下一次*抽取所用的键（其 `draw_index` 就是当前游标位置）。
    #[inline]
    pub const fn key(&self) -> RngKey {
        self.key
    }

    /// 下一次抽取将要使用的 `draw_index`。
    #[inline]
    pub const fn draw_index(&self) -> u32 {
        self.key.draw_index()
    }

    /// 本流的全部 `2^32` 个块是否都已产出。
    #[inline]
    pub const fn is_exhausted(&self) -> bool {
        self.exhausted
    }

    /// 把游标前进一，饱和进入耗尽状态。
    fn advance(&mut self) {
        if self.key.draw_index() == MAX_DRAW_INDEX {
            self.exhausted = true;
        } else {
            self.key = self.key.with_draw_index(self.key.draw_index() + 1);
        }
    }

    /// 用当前键执行一次逻辑抽取，然后前进。
    ///
    /// 参数检查失败（`EmptyBound`、`EmptyRange`）不消耗
    /// 位置：什么也没有抽到。
    fn take<T>(&mut self, draw: impl FnOnce(RngKey) -> Result<T, RngError>) -> Result<T, RngError> {
        if self.exhausted {
            return Err(RngError::StreamExhausted);
        }
        let value = draw(self.key)?;
        self.advance();
        Ok(value)
    }

    /// 越过 `draws` 个位置而不产出值。
    ///
    /// 当请求会越过最后一个位置时返回 [`RngError::StreamExhausted`]，
    /// 并让该流保持耗尽状态。
    pub fn skip(&mut self, draws: u32) -> Result<(), RngError> {
        if self.exhausted {
            return Err(RngError::StreamExhausted);
        }
        let remaining = MAX_DRAW_INDEX - self.key.draw_index();
        if draws > remaining {
            self.key = self.key.with_draw_index(MAX_DRAW_INDEX);
            self.exhausted = true;
            return Err(RngError::StreamExhausted);
        }
        self.key = self.key.with_draw_index(self.key.draw_index() + draws);
        Ok(())
    }

    /// 下一个均匀 `u32`；等同于 `self.key().u32()`。
    pub fn next_u32(&mut self) -> Result<u32, RngError> {
        self.take(|key| Ok(key.u32()))
    }

    /// 下一个均匀 `u64`；等同于 `self.key().u64()`。
    pub fn next_u64(&mut self) -> Result<u64, RngError> {
        self.take(|key| Ok(key.u64()))
    }

    /// 下一个 `[0, 1)` 内的均匀 `f32`；等同于 `self.key().f32_unit()`。
    pub fn next_f32_unit(&mut self) -> Result<f32, RngError> {
        self.take(|key| Ok(key.f32_unit()))
    }

    /// 下一个 `[0, bound)` 内的均匀整数；等同于
    /// `self.key().u32_below(bound)`。
    pub fn next_u32_below(&mut self, bound: u32) -> Result<u32, RngError> {
        self.take(|key| key.u32_below(bound))
    }

    /// 下一个 `[low, high)` 内的均匀整数；等同于
    /// `self.key().i64_in(low, high)`。
    pub fn next_i64_in(&mut self, low: i64, high: i64) -> Result<i64, RngError> {
        self.take(|key| key.i64_in(low, high))
    }
}
