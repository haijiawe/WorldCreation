//! Threefry4x32-20 块函数，按 Random123（Salmon 等，2011）的规范实现。
//!
//! 作为**非默认**候选保留：它被完整实现、按公布的 Random123
//! 已知答案向量完整测试，可用于交叉核对，但本项目冻结的算法是
//! [`crate::philox::philox4x32_10`]。冻结决定与实测吞吐对比
//! 见 `crates/world-rng/README.md`。
//!
//! 与 [`crate::philox`] 一样，本模块只包含块函数：一个对 128 位计数器
//! 与 128 位键的纯函数。
//!
//! # 规范
//!
//! Threefry4x32 是在四个 32 位字上做 20 轮的 ARX（加-循环移位-异或）构造。
//! 密钥编排把 128 位键扩展成五个字：
//!
//! ```text
//! ks[i] = key[i]                    for i in 0..4
//! ks[4] = 0x1BD11BDA ^ ks[0] ^ ks[1] ^ ks[2] ^ ks[3]   // SKEIN_KS_PARITY32
//! ```
//!
//! 状态初始化为 `X[i] = counter[i] + ks[i]`。每四轮之后
//! （`r = 1..=5`）注入密钥
//! `X[i] += ks[(r + i) % 5]`，同时加上轮组计数器
//! `X[3] += r`。循环移位量以 8 为周期轮转：
//!
//! ```text
//! (10, 26) (11, 21) (13, 27) (23, 5) (6, 20) (17, 11) (25, 10) (18, 20)
//! ```
//!
//! 偶数轮混合 `(X0, X1)` 与 `(X2, X3)`，奇数轮混合
//! `(X0, X3)` 与 `(X2, X1)`。

/// Skein 密钥编排的奇偶常量（`SKEIN_KS_PARITY32`）。
pub const KS_PARITY: u32 = 0x1BD1_1BDA;
/// 冻结变体 `Threefry4x32-20` 的轮数。
pub const ROUNDS: u32 = 20;

/// 8 轮周期内每一轮的循环移位量，按 `(偶数轮, 奇数轮)` 给出。
const ROTATIONS: [(u32, u32); 8] = [
    (10, 26),
    (11, 21),
    (13, 27),
    (23, 5),
    (6, 20),
    (17, 11),
    (25, 10),
    (18, 20),
];

/// `Threefry4x32-20` 块函数。
///
/// 纯函数：`(counter, key)` 完全决定输出。整个定义只用
/// `u32` 回绕算术、位循环移位与异或，因此结果
/// 在每个平台上都相同。
#[inline]
pub fn threefry4x32_20(counter: [u32; 4], key: [u32; 4]) -> [u32; 4] {
    let ks = [
        key[0],
        key[1],
        key[2],
        key[3],
        KS_PARITY ^ key[0] ^ key[1] ^ key[2] ^ key[3],
    ];
    let mut x = [
        counter[0].wrapping_add(ks[0]),
        counter[1].wrapping_add(ks[1]),
        counter[2].wrapping_add(ks[2]),
        counter[3].wrapping_add(ks[3]),
    ];
    for r in 0..ROUNDS {
        let (rot_a, rot_b) = ROTATIONS[(r % 8) as usize];
        if r % 2 == 0 {
            x[0] = x[0].wrapping_add(x[1]);
            x[1] = x[1].rotate_left(rot_a) ^ x[0];
            x[2] = x[2].wrapping_add(x[3]);
            x[3] = x[3].rotate_left(rot_b) ^ x[2];
        } else {
            x[0] = x[0].wrapping_add(x[3]);
            x[3] = x[3].rotate_left(rot_a) ^ x[0];
            x[2] = x[2].wrapping_add(x[1]);
            x[1] = x[1].rotate_left(rot_b) ^ x[2];
        }
        if (r + 1) % 4 == 0 {
            let inject = (r + 1) / 4;
            x[0] = x[0].wrapping_add(ks[(inject % 5) as usize]);
            x[1] = x[1].wrapping_add(ks[((inject + 1) % 5) as usize]);
            x[2] = x[2].wrapping_add(ks[((inject + 2) % 5) as usize]);
            x[3] = x[3].wrapping_add(ks[((inject + 3) % 5) as usize]);
            x[3] = x[3].wrapping_add(inject);
        }
    }
    x
}
