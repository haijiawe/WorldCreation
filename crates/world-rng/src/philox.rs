//! Philox4x32-10 块函数，按 Random123（Salmon 等，2011）的规范实现。
//!
//! 本模块*只*包含块函数：一个对 128 位计数器与 64 位键的纯的、全函数。
//! 它没有内部可变状态，没有会变化的静态量，也没有调用顺序依赖。
//! 从本项目冻结键元组出发的密钥派生位于 [`crate::key`]，并有意
//! 留在本文件之外，以便 Random123 的已知答案向量只检验
//! 算术本身。
//!
//! # 规范
//!
//! `Philox4x32` 的轮函数是
//!
//! ```text
//! (lo0, hi0) = M0 * ctr[0]        // 32x32 -> 64-bit multiply, split
//! (lo1, hi1) = M1 * ctr[2]
//! ctr' = [ hi1 ^ ctr[1] ^ key[0],
//!          lo1,
//!          hi0 ^ ctr[3] ^ key[1],
//!          lo0 ]
//! ```
//!
//! 其中 `M0 = 0xD2511F53`、`M1 = 0xCD9E8D57`。`Philox4x32-10` 执行十轮；
//! 键由第一轮直接加入，此后在每一轮之前
//! 分别按 `W0 = 0x9E3779B9` / `W1 = 0xBB67AE85` 递进。
//! 没有最后一次密钥加法：输出块就是第十轮之后的
//! 计数器状态。
//!
//! # 状态
//!
//! 这是**本项目的默认块函数**（冻结决定以及
//! 与 [`crate::threefry`] 的实测吞吐对比见 `crates/world-rng/README.md`）。

/// 用于 `counters[0]` / `counters[1]` 的乘数（`PHILOX_M4x32_0`）。
pub const M0: u32 = 0xD251_1F53;
/// 用于 `counters[2]` / `counters[3]` 的乘数（`PHILOX_M4x32_1`）。
pub const M1: u32 = 0xCD9E_8D57;
/// 轮与轮之间施加到 `key[0]` 上的密钥增量（`PHILOX_W32_0`）。
pub const W0: u32 = 0x9E37_79B9;
/// 轮与轮之间施加到 `key[1]` 上的密钥增量（`PHILOX_W32_1`）。
pub const W1: u32 = 0xBB67_AE85;
/// 冻结变体 `Philox4x32-10` 的轮数。
pub const ROUNDS: u32 = 10;

/// 把两个 32 位字的 64 位乘积拆成 `(low, high)`。
#[inline]
const fn mulhilo(a: u32, b: u32) -> (u32, u32) {
    let product = (a as u64) * (b as u64);
    (product as u32, (product >> 32) as u32)
}

/// 一轮 `Philox4x32`：混合计数器各字并加入轮密钥。
#[inline]
const fn round(ctr: [u32; 4], key: [u32; 2]) -> [u32; 4] {
    let (lo0, hi0) = mulhilo(M0, ctr[0]);
    let (lo1, hi1) = mulhilo(M1, ctr[2]);
    [hi1 ^ ctr[1] ^ key[0], lo1, hi0 ^ ctr[3] ^ key[1], lo0]
}

/// 指定轮数的 `Philox4x32`。
///
/// 它存在是为了轮数已知答案向量，以及 job 报告中记录的变异
/// 实验。项目默认是
/// [`philox4x32_10`]；模拟中的调用方不得用本函数
/// 选择不同的轮数，因为那会改变每一条流。
///
/// `rounds` 至少为 1。`rounds == 0` 时 panic（没有轮次会让
/// 计数器不被混合，从而悄悄劣化生成器）。
pub fn philox4x32_with_rounds(counter: [u32; 4], key: [u32; 2], rounds: u32) -> [u32; 4] {
    assert!(rounds >= 1, "philox4x32 requires at least one round");
    let mut ctr = round(counter, key);
    let mut key = key;
    for _ in 1..rounds {
        key[0] = key[0].wrapping_add(W0);
        key[1] = key[1].wrapping_add(W1);
        ctr = round(ctr, key);
    }
    ctr
}

/// 冻结的块函数：`Philox4x32-10`。
///
/// 纯函数：`(counter, key)` 完全决定输出，相同输入
/// 在每个平台上都总是产生相同输出（整个实现只用
/// `u32` 回绕算术与 32x32→64 位乘法，不含浮点，也不含
/// 平台相关类型）。
#[inline]
pub fn philox4x32_10(counter: [u32; 4], key: [u32; 2]) -> [u32; 4] {
    philox4x32_with_rounds(counter, key, ROUNDS)
}
