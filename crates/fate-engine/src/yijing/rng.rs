//! `mulberry32`：旧工程 `YijingSystem.ts:213-221` 的逐位复刻。
//!
//! 旧实现（TypeScript）：
//!
//! ```js
//! function mulberry32(seed) {
//!   let a = seed >>> 0;
//!   return function () {
//!     a = (a + 0x6d2b79f5) | 0;
//!     let t = Math.imul(a ^ (a >>> 15), 1 | a);
//!     t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
//!     return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
//!   };
//! }
//! ```
//!
//! 三处 JS 语义在这里都要显式还原，不然位型会漂：
//!
//! * `| 0` / `Math.imul` 都是 **32 位**运算，所以中间量全程 `u32`，用
//!   [`u32::wrapping_add`] / [`u32::wrapping_mul`]；
//! * `>>>` 是**逻辑**右移（`u32` 的 `>>` 即逻辑右移，不是 `i32` 的算术右移）；
//! * 最后 `/ 4294967296` 只是把 `u32` 归一到 `[0, 1)`，本模块**不在**里面做除法，
//!   直接吐原始 `u32` 让调用方用整数阈值判桶（见 `yijing` 模块文档）。
//!
//! `seed >>> 0` 等价于取低 32 位，所以 `seed` 与 `seed + 2^32` 出同一卦；
//! 超出 `u32` 的种子在旧工程里本来就被截断，本实现保持同一行为。

/// 旧工程的 `mulberry32` 生成器。
///
/// 逐位等价于 `YijingSystem.ts:213-221`：同一个 `seed`、第 `n` 次
/// [`next_u32`](Self::next_u32) 的返回值与旧实现第 `n` 次调用相同。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mulberry32 {
    /// 当前 32 位状态（旧闭包里的 `a`）。
    state: u32,
}

impl Mulberry32 {
    /// 旧 `let a = seed >>> 0;`：只留低 32 位。
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed as u32 }
    }

    /// 生产下一个 32 位值（旧闭包体的三行算术）。
    ///
    /// 旧实现返回 `((t ^ (t >>> 14)) >>> 0) / 2^32`，这里返回除法之前的
    /// `u32`；调用方做整数阈值比较时两者等价。
    pub fn next_u32(&mut self) -> u32 {
        // a = (a + 0x6d2b79f5) | 0;
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let a = self.state;

        // let t = Math.imul(a ^ (a >>> 15), 1 | a);
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        // t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        // return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
        t ^ (t >> 14)
    }
}
