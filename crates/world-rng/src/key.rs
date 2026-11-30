//! 冻结的 RNG 键，以及它到 Philox 基础块的派生。
//!
//! # 冻结的键元组
//!
//! `docs/05-domain-runtime-contracts.md` §5.1 与 `docs/01-architecture.md` §3
//! 把一次随机抽取的身份冻结为
//!
//! ```text
//! key = (world_seed, system_id, entity_id, tick, purpose_id, draw_index)
//! ```
//!
//! 本 crate 中刻意**没有**任何接受裸种子、并按调用发生顺序
//! 派生值的 API。一次抽取永远是整个元组的纯函数，因此：
//!
//! * 重放一份 command 日志会重放出相同的值，无论系统如何
//!   被调度、如何跨线程拆分或重排；
//! * 两个系统不会意外共享同一条流，因为 `system_id` 是
//!   键的一部分，而 `purpose_id` 是已注册的 [`Purpose`]；
//! * 在既有系统的中间插入一次新的抽取不会移动任何其它抽取
//!   看到的值，因为位置是显式的
//!   `draw_index` 值，而不是一个被所有东西共享的游标。
//!
//! # 派生
//!
//! 六个分量经两次 [`philox::philox4x32_10`] 调用折叠成一个 128 位*基础块*，
//! 之后每次抽取再用一次调用扩展该基础块（见 [`crate::draws`]）：
//!
//! ```text
//! entity_hash = Philox4x32-10( entity_id[0..4],  key = world_seed[0..2] )
//! base        = Philox4x32-10( entity_hash[0],
//!                              entity_hash[1] ^ system_id,
//!                              entity_hash[2] ^ purpose_id,
//!                              entity_hash[3],   key = tick[0..2] )
//! ```
//!
//! **为什么这样冻结是安全的：**
//!
//! * 对固定的键，`Philox4x32-10` 是 128 位块空间上的一个置换
//!   （其轮函数可逆）。因此对同一个种子，不同的 `entity_id`
//!   总是产生不同的 `entity_hash`；而不同的
//!   `(entity_id, system_id, purpose_id)` 三元组对第二次调用总是产生
//!   不同的计数器 —— 那部分是定理，不是
//!   统计主张。
//! * `system_id` 与 `purpose_id` 被异或进第二个计数器的*不同*通道，
//!   因此同一世界中的两个不同系统、以及同一实体的两个
//!   不同用途，绝不会因为相互抵消而产生别名。
//! * 把 `tick` 放进第二次调用的键，意味着每个 tick 都是同一基础空间上的
//!   不同置换。跨 tick 的互异性依赖于
//!   Philox 表现得像一族独立的随机置换 —— 这正是
//!   信任块函数本身时所依赖的同一个标准假设。
//!
//! 上述每个分量都是必需的。不存在 `RngKey::from_seed`。

use crate::error::RngError;
use crate::philox;
use crate::purpose::Purpose;

/// 作为每次抽取扩展所用的块密钥的固定 64 位域标签。
///
/// 它不由任何键分量派生；它只是把「基础块的扩展」
/// 与上面的两次派生调用（那两个以世界种子和 tick 为密钥）分开。
/// 改动这个常量会改变本 crate 产出过的每一个值，因此它与算法
/// 选择一起被冻结。
///
/// 取值是 Random123 的 `Philox4x32` 密钥增量常量，在这里
/// 纯粹用作一个可辨识、有文档的域分隔符。块函数内部的轮密钥
/// 编排是内部细节，不读取该常量。
pub const DRAW_DOMAIN_KEY: [u32; 2] = [philox::W0, philox::W1];

/// 标记类型状态：该键分量尚未提供。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unset;

/// 标记类型状态：该键分量已提供。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Set<T>(T);

/// 一次一个分量地构造 [`RngKey`]。
///
/// 只有当每个分量都已提供时 `build` 才存在，因此「忘了传
/// tick」是编译错误，而不是一个被悄悄填了默认值的值。
///
/// ```
/// use world_rng::{Purpose, RngKey};
///
/// let key = RngKey::builder()
///     .world_seed(0x5EED)
///     .system_id(7)
///     .entity_id(42)
///     .tick(1_000)
///     .purpose(Purpose::Species)
///     .draw_index(0)
///     .build();
/// assert_eq!(key.purpose(), Purpose::Species);
/// assert_eq!(key.world_seed(), 0x5EED);
/// ```
///
/// 有意不提供仅凭种子构造键的途径。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RngKeyBuilder<Seed, Sys, Ent, Tk, Purp, Idx> {
    world_seed: Seed,
    system_id: Sys,
    entity_id: Ent,
    tick: Tk,
    purpose: Purp,
    draw_index: Idx,
}

impl<Seed, Sys, Ent, Tk, Purp, Idx> RngKeyBuilder<Seed, Sys, Ent, Tk, Purp, Idx> {
    /// 设置 `world_seed` 分量。
    pub fn world_seed(self, world_seed: u64) -> RngKeyBuilder<Set<u64>, Sys, Ent, Tk, Purp, Idx> {
        RngKeyBuilder {
            world_seed: Set(world_seed),
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// 设置 `system_id` 分量（这次抽取归属哪个模拟系统）。
    pub fn system_id(self, system_id: u16) -> RngKeyBuilder<Seed, Set<u16>, Ent, Tk, Purp, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: Set(system_id),
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// 设置 `entity_id` 分量（being、creature、地点或记录）。
    pub fn entity_id(self, entity_id: u128) -> RngKeyBuilder<Seed, Sys, Set<u128>, Tk, Purp, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: Set(entity_id),
            tick: self.tick,
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// 设置 `tick` 分量（这次抽取的整数逻辑时间）。
    pub fn tick(self, tick: u64) -> RngKeyBuilder<Seed, Sys, Ent, Set<u64>, Purp, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: Set(tick),
            purpose: self.purpose,
            draw_index: self.draw_index,
        }
    }

    /// 通过已注册的 [`Purpose`] 枚举设置 `purpose_id` 分量。
    pub fn purpose(self, purpose: Purpose) -> RngKeyBuilder<Seed, Sys, Ent, Tk, Set<Purpose>, Idx> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: Set(purpose),
            draw_index: self.draw_index,
        }
    }

    /// 设置 `draw_index` 分量（一条 `(tick, purpose)` 流内的位置，
    /// 从 0 开始）。
    pub fn draw_index(self, draw_index: u32) -> RngKeyBuilder<Seed, Sys, Ent, Tk, Purp, Set<u32>> {
        RngKeyBuilder {
            world_seed: self.world_seed,
            system_id: self.system_id,
            entity_id: self.entity_id,
            tick: self.tick,
            purpose: self.purpose,
            draw_index: Set(draw_index),
        }
    }
}

impl RngKeyBuilder<Unset, Unset, Unset, Unset, Unset, Unset> {
    /// 空构造器；经 [`RngKey::builder`] 抵达。
    const fn empty() -> Self {
        RngKeyBuilder {
            world_seed: Unset,
            system_id: Unset,
            entity_id: Unset,
            tick: Unset,
            purpose: Unset,
            draw_index: Unset,
        }
    }
}

impl RngKeyBuilder<Set<u64>, Set<u16>, Set<u128>, Set<u64>, Set<Purpose>, Set<u32>> {
    /// 完成该键。仅当六个分量齐备时可用。
    pub fn build(self) -> RngKey {
        RngKey::from_parts(
            self.world_seed.0,
            self.system_id.0,
            self.entity_id.0,
            self.tick.0,
            self.purpose.0,
            self.draw_index.0,
        )
    }
}

/// 一个完全指定、已冻结的随机抽取键。
///
/// 构造需要全部六个分量（经由 [`RngKey::builder`] 或
/// [`RngKey::from_parts`]）；预计算的 Philox 基础块被缓存，因此一次
/// 抽取只花一次块函数调用，而不是三次。
///
/// 该类型是 `Copy`、64 字节，按值传递很便宜。两个键当且仅当六个
/// 分量全相等时相等。
///
/// 64 字节是这七个字段的编译器布局，不是猜的：
/// `u128` 字段强制 16 字节对齐，因此 `world_seed`（8）+
/// `system_id`（2）+ 6 字节填充 + `entity_id`（16）+ `tick`（8）+
/// `purpose`（2，`#[repr(u16)]`）+ 2 字节填充 + `draw_index`（4）+
/// `base`（4 × u32 = 16）= 64。下面的固定测试防止它漂移。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RngKey {
    world_seed: u64,
    system_id: u16,
    entity_id: u128,
    tick: u64,
    purpose: Purpose,
    draw_index: u32,
    base: [u32; 4],
}

impl RngKey {
    /// 开始构造一个键。`build` 之前每个分量都必须提供，
    /// 否则 [`RngKeyBuilder::build`] 通不过类型检查。
    #[allow(clippy::new_without_default)]
    pub const fn builder() -> RngKeyBuilder<Unset, Unset, Unset, Unset, Unset, Unset> {
        RngKeyBuilder::empty()
    }

    /// 从全部六个冻结分量构造一个键。
    ///
    /// 这是唯一不会失败的构造器，且它要求完整的
    /// 元组：没有只给种子的捷径，也没有任何分量被填默认值。
    pub fn from_parts(
        world_seed: u64,
        system_id: u16,
        entity_id: u128,
        tick: u64,
        purpose: Purpose,
        draw_index: u32,
    ) -> RngKey {
        let base = derive_base(world_seed, system_id, entity_id, tick, purpose);
        RngKey {
            world_seed,
            system_id,
            entity_id,
            tick,
            purpose,
            draw_index,
            base,
        }
    }

    /// 该键所属的世界种子。
    #[inline]
    pub const fn world_seed(self) -> u64 {
        self.world_seed
    }

    /// 拥有该抽取的模拟系统 id。
    #[inline]
    pub const fn system_id(self) -> u16 {
        self.system_id
    }

    /// 实体（being、creature、地点或记录）id。
    #[inline]
    pub const fn entity_id(self) -> u128 {
        self.entity_id
    }

    /// 这次抽取的整数逻辑 tick。
    #[inline]
    pub const fn tick(self) -> u64 {
        self.tick
    }

    /// 这次抽取的已注册用途。
    #[inline]
    pub const fn purpose(self) -> Purpose {
        self.purpose
    }

    /// 已注册的数值用途 id（键中原始的 `purpose_id` 分量）。
    #[inline]
    pub const fn purpose_id(self) -> u16 {
        self.purpose.id()
    }

    /// 这次抽取在其 `(tick, purpose)` 流内的位置。
    #[inline]
    pub const fn draw_index(self) -> u32 {
        self.draw_index
    }

    /// 该键身份对应的、已缓存的 128 位 Philox 基础块。
    ///
    /// 暴露出来供审计与 golden 测试使用。基础块取决于除
    /// `draw_index` 之外的每个键分量；只改 `draw_index` 绝不会
    /// 改变它。
    #[inline]
    pub const fn base_block(self) -> [u32; 4] {
        self.base
    }

    /// 同一个键、不同的 `draw_index`。
    ///
    /// 开销很小：基础块是共享的，因此这里不会重做派生。
    /// 用它可以在一条流内跳转，而无需重放此前的抽取。
    #[inline]
    pub const fn with_draw_index(mut self, draw_index: u32) -> RngKey {
        self.draw_index = draw_index;
        self
    }

    /// 同一个键、不同的世界。
    ///
    /// 相对 [`RngKey::with_draw_index`] 并不便宜：基础块会被
    /// 重新派生，因为 `world_seed` 是第一次派生调用的密钥。
    pub fn with_world_seed(self, world_seed: u64) -> RngKey {
        RngKey::from_parts(
            world_seed,
            self.system_id,
            self.entity_id,
            self.tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// 同一个键、由另一个模拟系统拥有。
    pub fn with_system_id(self, system_id: u16) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            system_id,
            self.entity_id,
            self.tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// 同一个键、不同的实体。
    pub fn with_entity_id(self, entity_id: u128) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            self.system_id,
            entity_id,
            self.tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// 同一个键、不同的 tick。
    pub fn with_tick(self, tick: u64) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            self.system_id,
            self.entity_id,
            tick,
            self.purpose,
            self.draw_index,
        )
    }

    /// 同一个键、不同的用途。
    pub fn with_purpose(self, purpose: Purpose) -> RngKey {
        RngKey::from_parts(
            self.world_seed,
            self.system_id,
            self.entity_id,
            self.tick,
            purpose,
            self.draw_index,
        )
    }

    /// 同一条流中紧随其后那次抽取的键。
    ///
    /// 当 `draw_index` 已是 `u32::MAX` 时返回 [`RngError::StreamExhausted`]；
    /// 它绝不回绕（回绕会重放旧值）。
    pub const fn next_draw_index(self) -> Result<RngKey, RngError> {
        match self.draw_index.checked_add(1) {
            Some(next) => Ok(self.with_draw_index(next)),
            None => Err(RngError::StreamExhausted),
        }
    }
}

/// 把该键的五个身份分量折叠成一个 128 位基础块。
///
/// 确切的编排与单射性论证见模块文档。
fn derive_base(
    world_seed: u64,
    system_id: u16,
    entity_id: u128,
    tick: u64,
    purpose: Purpose,
) -> [u32; 4] {
    let seed_key = [world_seed as u32, (world_seed >> 32) as u32];
    let entity_counter = [
        entity_id as u32,
        (entity_id >> 32) as u32,
        (entity_id >> 64) as u32,
        (entity_id >> 96) as u32,
    ];
    let entity_hash = philox::philox4x32_10(entity_counter, seed_key);

    // `system_id` 与 `purpose_id` 进入不同通道，因此它们不会
    // 相互抵消：`(sys, purpose)` 是单射编码。
    let context_counter = [
        entity_hash[0],
        entity_hash[1] ^ u32::from(system_id),
        entity_hash[2] ^ u32::from(purpose.id()),
        entity_hash[3],
    ];
    let tick_key = [tick as u32, (tick >> 32) as u32];
    philox::philox4x32_10(context_counter, tick_key)
}

#[cfg(test)]
mod tests {
    use super::RngKey;

    /// 每次抽取都会复制该键，因此它的布局是热路径成本的一部分。
    /// 把大小钉住，能让新增字段（或加宽某分量）成为一次可见的、受测试的
    /// 变更，而不是悄悄发生的逐次抽取性能回退。
    #[test]
    fn the_key_stays_64_bytes_and_16_byte_aligned() {
        // 8 (u64) + 2 (u16) + 6 填充 + 16 (u128) + 8 (u64) + 2 (u16) + 2 填充 + 4 (u32) + 16 ([u32; 4])。
        assert_eq!(core::mem::size_of::<RngKey>(), 64);
        // 16 字节对齐来自 `entity_id: u128`；正是它逼出了 `system_id` 之后的
        // 6 字节填充，以及 `purpose` 之后的 2 字节填充。
        assert_eq!(core::mem::align_of::<RngKey>(), 16);
    }
}
