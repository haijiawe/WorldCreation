//! `world-math` —— 跨平台逐位一致数学的唯一合法归处。
//!
//! 确定性契约：`docs/05-domain-runtime-contracts.md` §2.3 与 §5.2，
//! `docs/10-performance-budgets-and-transport.md` §6（D-MATH-1）。
//!
//! # 本 crate 的用途
//!
//! 任何结果可能进入权威世界状态（或快照哈希）的算术，都必须在 Windows 与 Linux 上逐位
//! 可复现。`std` 的超越函数委托给平台 libm（Windows 上是 MSVC UCRT，Linux 上是 glibc）；
//! 这些实现*并非*逐位相同，因此领域层不得调用它们。本 crate 用一份固定、纯 Rust 的实现
//! （`libm`）替换它们，并补上定点量化边界 —— 靠它在 `f64` 被存下来之前转成整数。
//!
//! 本库在每个非测试构建中都是 `no_std`，这意味着平台超越函数不只是被约定禁用 —— 它们根本
//! 不可触达：作用域里没有 `std`，叫不出 `f64::sin` 之类。
//!
//! # 对外表面
//!
//! * [`sin`]、[`cos`]、[`tan`]、[`asin`]、[`acos`]、[`atan`]、[`atan2`]、[`exp`]、
//!   [`ln`]、[`log10`]、[`powf`]、[`sqrt`] —— 钉在 [`mod@transcendental`]。
//! * [`quantise`]、[`quantise_saturating`]、[`dequantise`]、[`QuantiseError`]、
//!   [`QUANTUM`]、[`UNITS_PER_UNIT`]、[`MAX_INPUT_EXCLUSIVE`]、[`MIN_INPUT_INCLUSIVE`]
//!   —— 钉在 [`mod@fixed`]。
//! * [`mul_div_floor`]、[`mul_div_round_half_even`]、[`saturating_mul_div_floor`]、
//!   [`saturating_mul_div_round_half_even`] —— 钉在 [`mod@int`]。
//!
//! 除此之外不导出任何东西。本 crate 刻意不包含实体、单位或状态类型：那些属于
//! `world-domain`。
//!
//! # 边界规则
//!
//! **只在边界处量化一次，绝不在每个调用点各量化一次**：进入权威状态（或进入快照编码器）
//! 的那一步，是 `f64` 变成整数的唯一位置。内部计算保持 `f64`（或整数），下游任何地方都
//! 不再量化。完整规则见 [`mod@fixed`]。
//!
//! # 未经批准的用法
//!
//! 带大指数的 `powi`、`exp2`、`log2`、`ln_1p`、`exp_m1`、`hypot`、`sin_cos`、
//! `to_degrees`/`to_radians` 以及所有其他藏着平台 libm 调用的 `std` 浮点方法，
//! 都**不在**本表面之内。如果领域层需要其中之一，先在这里加 —— 连同一条包装测试和一个
//! 冻结向量 —— 而不是在调用点直接调它。
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(not(test), no_std)]

mod fixed;
mod int;
mod transcendental;

pub use fixed::{
    MAX_INPUT_EXCLUSIVE, MIN_INPUT_INCLUSIVE, QUANTUM, QuantiseError, SCALE_BITS, UNITS_PER_UNIT,
    dequantise, quantise, quantise_saturating,
};
pub use int::{
    mul_div_floor, mul_div_round_half_even, saturating_mul_div_floor,
    saturating_mul_div_round_half_even,
};
pub use transcendental::{acos, asin, atan, atan2, cos, exp, ln, log10, powf, sin, sqrt, tan};
