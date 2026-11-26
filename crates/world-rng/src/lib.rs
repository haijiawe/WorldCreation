//! `world-rng` —— 本项目的计数器型随机数生成器。
//!
//! 本 crate 是确定性世界模拟中**唯一**允许的随机源。它刻意不是一个「全局 RNG 流」：没有
//! 线程局部生成器，没有改变全局状态的 `seed()` 调用，也没有任何接受一个裸种子然后按调用
//! 顺序发值的 API。取而代之，每一个随机值都是一个完全确定的 key 的纯函数
//!
//! ```text
//! key = (world_seed, system_id, entity_id, tick, purpose_id, draw_index)
//! ```
//!
//! 因此重放一份命令日志能复现每一个值，即使各系统以不同顺序、在不同线程或不同进程中运行。
//!
//! # 冻结的决定
//!
//! | 决定 | 取值 |
//! |---|---|
//! | 算法 | **Philox4x32-10**（`crate::philox`） |
//! | 非默认候选 | Threefry4x32-20（`crate::threefry`），已完整实现并通过 KAT |
//! | 字节序 | 无 —— 块函数只在 `u32` 字上工作，从不作用于字节流 |
//! | 轮数 | 10（Philox）、20（Threefry） |
//! | 公开测试向量 | Random123 `tests/kat_vectors` + `tests/old_kat_vectors` |
//! | `draw_index` 宽度 | `u32`；一次逻辑抽取恰好消耗一个 index |
//!
//! 冻结理由、实测吞吐对比与已知答案测试的确切来源见 `crates/world-rng/README.md`。
//!
//! # 分层
//!
//! * [`philox`] 与 [`threefry`] 是 `(counter, key)` 的纯块函数。它们对世界、实体或 tick
//!   一无所知，这正是公开向量能直接测试它们的原因。
//! * [`purpose`] 登记冻结的 `purpose_id` 空间。
//! * [`key`] 把六个 key 分量折叠成一个 Philox 基础块。
//! * [`draws`] 把 key 变成带类型的值，并提供显式的 [`RngStream`] 游标。
//! * [`sample`] 在有序输入上提供确定性的 `shuffle`/`choose`，并拒绝无序输入。
//!
//! # 保证与非保证
//!
//! * 确定：同一 key → 同一值，在任何平台、任何构建上都成立。所有算术都是 `u32`/`u64`
//!   的环绕算术与位运算；唯一的浮点是在 [`RngKey::f32_unit`] 中精确的 `2^-24` 缩放。
//! * 在 Philox4x32-10 的质量范围内，跨 `purpose_id`、`system_id`、`entity_id` 与 `tick`
//!   统计独立；Philox4x32-10 是公开的 Random123 构造，已在此对照其向量验证。
//! * **不是**用于对抗场景的密码学 RNG：它是一个快速、可复现的模拟 RNG。不要拿它保管机密。
//! * **不**抵御把同一个 `draw_index` 复用于两个不同变量的调用方 —— 那是流复用，API 要求
//!   把它显式写出来，而不是让它意外发生。
//!
//! # 类型系统拒绝什么
//!
//! 下面两种被禁止的写法都是编译错误，这些 doctest 在每次 `cargo test` 中都会证明这一点：
//!
//! ```compile_fail
//! // 没有只用种子的构造函数：裸种子不是 key。
//! let key = world_rng::RngKey::from_seed(0x5EED);
//! ```
//!
//! ```compile_fail
//! use world_rng::{Purpose, RngKey};
//! // 六个分量到齐之前 `build` 不存在，所以漏掉 `entity_id` 和 `tick`
//! // 不能被悄悄取默认值。
//! let key = RngKey::builder()
//!     .world_seed(1)
//!     .system_id(2)
//!     .purpose(Purpose::Terrain)
//!     .draw_index(0)
//!     .build();
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod draws;
pub mod error;
pub mod key;
pub mod philox;
pub mod purpose;
pub mod sample;
pub mod threefry;

pub use draws::RngStream;
pub use error::RngError;
pub use key::{DRAW_DOMAIN_KEY, RngKey, RngKeyBuilder, Set, Unset};
pub use purpose::Purpose;
pub use sample::SortedInput;
