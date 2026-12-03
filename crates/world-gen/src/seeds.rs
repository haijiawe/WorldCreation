//! CAP-014：派生种子链 —— 根种子 → 宇宙背景 → 大尺度结构 → 星系 → 恒星 → 行星 →
//! 区域 → 文明。
//!
//! # 规则：为什么不是 `parent + index`
//!
//! 子种子是 `H(以 (parent, level, index) 为 key 的世界 RNG 流)`，绝不是
//! `parent.wrapping_add(index)`。旧宇宙代码
//! （`<legacy-repo>\packages\fate-core\src\world\universe\seeds.ts:5-22`）写明了理由：可加的种子会让
//! 行星 *i* 的 L2 流与行星 *i+200* 的 L0 流撞车，因为从 `s+k` 起步的线性同余/哈希流在取够次数后
//! 会绕回 `s`。把 `(parent, level, index)` 经冻结的 Philox key 哈希，三个坐标互相独立，于是每个
//! `(parent, level, index)` 三元组独占一条别人够不到的流。
//!
//! # 前缀稳定性、顺序无关、可并行
//!
//! 本模块的派生函数都是 `(parent, index)` 的纯函数：第 `i` 个元素不知道向量长度、不读计数器、
//! 不碰任何全局状态。因此
//!
//! * 放大 `count` 永不改变既有前缀（`derive(k, 10)[..4] == derive(k, 4)`）；
//! * 乱序或并行计算得到同样的值；
//! * 一次被取消的生成不留下任何能挪动后续种子的痕迹。
//!
//! # level 标签
//!
//! 每个 level 折进 RNG key 时变成一个合成 entity id，最高字节固定为 `SEED_ENTITY_TAG`
//! （`0xFF`）。真实 `world_domain::EntityId` 的 kind 码最大只有 `10`，所以派生种子用的
//! entity id 永不与真实实体的流撞车。这是旧代码 `SEED_SALT = { galaxy: g => \`g:${g}\`, ... }`
//! 字符串标签的等价物，但不哈希字符串。
//!
//! # 两套编号并存，故意不重排
//!
//! 设计包的 S0–S7 与这里的 level 常量既不同名也不同义：[\`UNIVERSE_LEVEL`] 里的
//! 「universe」指的是恒星系集合，跨在 S2 与 S3 之间，不是 S0 宇宙背景。因此新层一律**追加**
//! level 编号（3 起），不重排 0/1/2——重排会让 `tests/seeds.rs` 的 pinned 值、宇宙索引的断言
//! 以及一切已经落库的 `StarSystem.world_seed` 全变，换来的只是「编号好看一点」。
//! 两个编号体系的对照表由 [\`Scale`] 给出。

use serde::{Deserialize, Serialize};
use world_rng::{Purpose, RngKey};

use crate::config::WorldSeed;
use crate::layers::SYSTEM_WORLD_SEEDS;

/// 派生种子时使用的合成 entity id 标签：`u128` 的最高字节。
///
/// 选 `0xFF` 是因为真实 entity id 的高位只有 `EntityKind` 码 `0..=10`，`0xFF` 不在其中。
pub const SEED_ENTITY_TAG: u128 = 0xFF;

/// 恒星系集合的嵌套层，派生链上最早的一条（本仓自有编号，与设计包 S0 无关）。
pub const UNIVERSE_LEVEL: u8 = 0;
/// 恒星在其恒星系集合里的嵌套层。
pub const STAR_LEVEL: u8 = 1;
/// 行星绕其恒星的嵌套层。
pub const PLANET_LEVEL: u8 = 2;
/// S0 宇宙背景（`jobs/r2-seed-chain/design.md` §2.2）。
pub const COSMOS_LEVEL: u8 = 3;
/// S1 大尺度结构。
pub const LARGE_SCALE_LEVEL: u8 = 4;
/// S2 星系。
pub const GALAXY_LEVEL: u8 = 5;
/// S6 区域/局地。
pub const REGION_LEVEL: u8 = 6;
/// S7 文明。
pub const CIVILIZATION_LEVEL: u8 = 7;

/// 每次派生都用的固定 draw index。
///
/// 一个固定 index 就够了：`(parent, level, index)` 已经唯一确定子种子，取 `draw_index = 0`
/// 让派生过程一眼可审。
const SEED_DRAW_INDEX: u32 = 0;

/// 派生用的 RNG purpose。
///
/// `Purpose::Fate` 是现有冻结 purpose 里最贴近的一个（`Purpose` 闭集为 `1..=20`，新增专用
/// `Seed` 需要改 `world-rng`）；派生是一次性、命运式的决定，不是地形也不是命名。
const SEED_PURPOSE: Purpose = Purpose::Fate;

/// 为本层构造 `(level, index)` 对应的合成 entity id。
///
/// 布局：`tag(0xFF) << 120 | level << 96 | index`，`index` 占低 64 位。`level` 必须在
/// `<= 0xFF` 范围内；超出的值会被掩码截断，而内部只使用本模块的 level 常量，所以不会发生。
#[must_use]
pub const fn seed_entity(level: u8, index: u64) -> u128 {
    (SEED_ENTITY_TAG << 120) | ((level as u128) << 96) | (index as u128)
}

/// 从 `parent` 派生 `level` 上的一个子种子。
///
/// 这是所有公开派生函数背后唯一的哈希原语。它不会失败：取出的原始 `0` 会被换成
/// [`WorldSeed::ONE`]，因为 `0` 不是合法的 `WorldSeed`。取到恰好 `0` 是 2^-64 量级的事件；
/// 换成 1 之后仍然确定（同一个 parent/index 永远得到同一个种子）。
#[must_use]
pub fn derive_child_seed(parent: WorldSeed, level: u8, index: u64) -> WorldSeed {
    let key = RngKey::from_parts(
        parent.get(),
        SYSTEM_WORLD_SEEDS,
        seed_entity(level, index),
        0,
        SEED_PURPOSE,
        SEED_DRAW_INDEX,
    );
    WorldSeed::new(key.u64()).unwrap_or(WorldSeed::ONE)
}

/// 从根世界种子派生序号 `index` 的恒星系集合种子。
#[must_use]
pub fn derive_universe_seed(root: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(root, UNIVERSE_LEVEL, index)
}

/// 从恒星系集合派生其中第 `index` 颗恒星的种子。
#[must_use]
pub fn derive_star_seed(universe: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(universe, STAR_LEVEL, index)
}

/// 从恒星派生其第 `index` 颗行星的种子。
#[must_use]
pub fn derive_planet_seed(star: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(star, PLANET_LEVEL, index)
}

/// S0：从根种子派生宇宙背景种子。一个世界只有一个宇宙背景，`index` 固定为 `0`。
#[must_use]
pub fn derive_cosmos_seed(root: WorldSeed) -> WorldSeed {
    derive_child_seed(root, COSMOS_LEVEL, 0)
}

/// S1：从宇宙背景派生第 `index` 个大尺度结构单元（纤维/空洞/晕代理）的种子。
#[must_use]
pub fn derive_large_scale_seed(cosmos: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(cosmos, LARGE_SCALE_LEVEL, index)
}

/// S2：从大尺度结构派生星系目录中第 `index` 个星系的种子。
#[must_use]
pub fn derive_galaxy_seed(large_scale: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(large_scale, GALAXY_LEVEL, index)
}

/// S6：从行星种子派生第 `index` 个区域的种子。
#[must_use]
pub fn derive_region_seed(planet: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(planet, REGION_LEVEL, index)
}

/// S7：从区域种子派生第 `index` 个文明的种子。
#[must_use]
pub fn derive_civilization_seed(region: WorldSeed, index: u64) -> WorldSeed {
    derive_child_seed(region, CIVILIZATION_LEVEL, index)
}

/// 从 `root` 派生 `count` 个恒星系集合种子，按序号排列。
///
/// 是 `(root, index)` 的纯函数：放大 `count` 不动已有前缀。
#[must_use]
pub fn derive_universe_seeds(root: WorldSeed, count: usize) -> Vec<WorldSeed> {
    (0..count as u64)
        .map(|index| derive_universe_seed(root, index))
        .collect()
}

/// 从恒星系集合派生 `count` 个恒星种子，按序号排列。
#[must_use]
pub fn derive_star_seeds(universe: WorldSeed, count: usize) -> Vec<WorldSeed> {
    (0..count as u64)
        .map(|index| derive_star_seed(universe, index))
        .collect()
}

/// 从恒星派生 `count` 个行星种子，按序号排列。
#[must_use]
pub fn derive_planet_seeds(star: WorldSeed, count: usize) -> Vec<WorldSeed> {
    (0..count as u64)
        .map(|index| derive_planet_seed(star, index))
        .collect()
}

/// 走完整条链：`root`（恒星系集合）→ 恒星 `star_index` → 行星 `planet_index`。
///
/// 等价于 `derive_planet_seed(derive_star_seed(root, star_index), planet_index)`；存在的意义是
/// 让调用方不必自己记住中间那一步。
///
/// 注意这里的 `root` 是**恒星系集合种子**，不是世界种子：请传 [`derive_universe_seed`] 的结果，
/// 或者用 [`derive_planet_seed_from_world`] 从世界种子起步。
#[must_use]
pub fn derive_planet_seed_at(universe: WorldSeed, star_index: u64, planet_index: u64) -> WorldSeed {
    let star = derive_star_seed(universe, star_index);
    derive_planet_seed(star, planet_index)
}

/// 从根世界种子走完整条链：世界 → 恒星系集合 → 恒星 → 行星。
#[must_use]
pub fn derive_planet_seed_from_world(
    world: WorldSeed,
    universe_index: u64,
    star_index: u64,
    planet_index: u64,
) -> WorldSeed {
    let universe = derive_universe_seed(world, universe_index);
    derive_planet_seed_at(universe, star_index, planet_index)
}

/// 设计包的尺度编号 S0–S7。
///
/// 与 [`crate::types::Layer`]（L0–L6，闭集且没有宇宙成员）并存而不互相替代：S0–S2 在
/// `Layer` 里无处安放。两者的映射就是各层的实现归属表（`jobs/r2-seed-chain/design.md` §1.2）。
///
/// # 本实现里 S4 与 S5 是同一条链节点
///
/// 本仓一次生成只面向一颗焦点行星，所以「S4 行星系统」与「S5 行星」落在同一个派生节点上
/// （都走 [`PLANET_LEVEL`]）。两条记录保留各自的尺度名，指纹相同是事实，不是笔误。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Scale {
    /// S0 宇宙背景。
    S0,
    /// S1 大尺度结构。
    S1,
    /// S2 星系。
    S2,
    /// S3 恒星。
    S3,
    /// S4 行星系统。
    S4,
    /// S5 行星。
    S5,
    /// S6 区域/局地。
    S6,
    /// S7 文明。
    S7,
}

impl Scale {
    /// 全部尺度，按 S0 → S7 顺序。
    pub const ALL: [Self; 8] = [
        Self::S0,
        Self::S1,
        Self::S2,
        Self::S3,
        Self::S4,
        Self::S5,
        Self::S6,
        Self::S7,
    ];

    /// 稳定机器可读名（`s0` … `s7`）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::S0 => "s0",
            Self::S1 => "s1",
            Self::S2 => "s2",
            Self::S3 => "s3",
            Self::S4 => "s4",
            Self::S5 => "s5",
            Self::S6 => "s6",
            Self::S7 => "s7",
        }
    }

    /// 本尺度的派生 level 常量（即派生路径上用的那一格）。
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::S0 => COSMOS_LEVEL,
            Self::S1 => LARGE_SCALE_LEVEL,
            Self::S2 => GALAXY_LEVEL,
            Self::S3 => STAR_LEVEL,
            Self::S4 | Self::S5 => PLANET_LEVEL,
            Self::S6 => REGION_LEVEL,
            Self::S7 => CIVILIZATION_LEVEL,
        }
    }

    /// 焦点链上本尺度使用的 index（一律 `0`：一次生成只走一条焦点路径）。
    #[must_use]
    pub const fn index(self) -> u64 {
        0
    }

    /// 尺度序号（S0 = 0）。
    #[must_use]
    pub const fn ordinal(self) -> u8 {
        match self {
            Self::S0 => 0,
            Self::S1 => 1,
            Self::S2 => 2,
            Self::S3 => 3,
            Self::S4 => 4,
            Self::S5 => 5,
            Self::S6 => 6,
            Self::S7 => 7,
        }
    }
}

impl core::fmt::Display for Scale {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次世界生成实际使用的、按层拆开的种子。
///
/// 这是 R2 出口「改任一层 seed，下游必变」的落点：七层不再各自拿根种子开流，而是读这里属于
/// 自己那一格的种子。整条链在 [`Self::from_root`] 里一次算完，之后只读。
///
/// 字段是**链上的节点**，不是「七层各一个」：[\`Self::planet\`] 同时被 L1 的行星流、L2、L3、L4
/// 消费，这样 `geology.rs` 记录的「L2 与 L1 行星共用同一个 RNG 元组」才继续成立。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayerSeeds {
    /// 根世界种子（派生链的起点，也是 `WorldOutput.seed`）。
    pub root: WorldSeed,
    /// S0 宇宙背景。L0 消费。
    pub cosmos: WorldSeed,
    /// S1 大尺度结构。本批只有目录与指纹，无内容消费方。
    pub large_scale: WorldSeed,
    /// S2 星系。本批只有目录与指纹，无内容消费方。
    pub galaxy: WorldSeed,
    /// S3 恒星。L1 的系统级随机流消费。
    pub star: WorldSeed,
    /// S4/S5 行星。L1 的每颗行星流、L2 地质、L3 气候、L4 生物圈消费。
    pub planet: WorldSeed,
    /// S6 区域。本批只有目录与指纹，无内容消费方。
    pub region: WorldSeed,
    /// S7 文明。L5 消费；L6 只记录指纹（不开随机流）。
    pub civilization: WorldSeed,
}

impl LayerSeeds {
    /// 从根世界种子一次算出整条焦点链。
    #[must_use]
    pub fn from_root(root: WorldSeed) -> Self {
        let cosmos = derive_cosmos_seed(root);
        let large_scale = derive_large_scale_seed(cosmos, 0);
        let galaxy = derive_galaxy_seed(large_scale, 0);
        let star = derive_star_seed(galaxy, 0);
        let planet = derive_planet_seed(star, 0);
        let region = derive_region_seed(planet, 0);
        let civilization = derive_civilization_seed(region, 0);
        Self {
            root,
            cosmos,
            large_scale,
            galaxy,
            star,
            planet,
            region,
            civilization,
        }
    }

    /// 取某个尺度上的种子。
    #[must_use]
    pub const fn for_scale(&self, scale: Scale) -> WorldSeed {
        match scale {
            Scale::S0 => self.cosmos,
            Scale::S1 => self.large_scale,
            Scale::S2 => self.galaxy,
            Scale::S3 => self.star,
            Scale::S4 | Scale::S5 => self.planet,
            Scale::S6 => self.region,
            Scale::S7 => self.civilization,
        }
    }

    /// 只改写某一层的派生结果，其余层按链从新值重新派生。
    ///
    /// 「重新派生」是关键：改 S0 会连带改掉 S1..S7，改 S6 只改 S7，改 S7 什么都不连带。这正是
    /// 种子链该有的传递性，也是判别力测试能区分「接没接线」的原因。
    ///
    /// # 错误
    ///
    /// [`crate::error::GenError::Invariant`]：该层的派生结果算出来不合法（正常派生不会发生，
    /// 因为 [`WorldSeed`] 拒绝 0，而派生原语已把 0 换成 1）。
    pub fn with_level_override(
        self,
        scale: Scale,
        seed: WorldSeed,
    ) -> Result<Self, crate::error::GenError> {
        let root = self.root;
        let cosmos = if scale == Scale::S0 {
            seed
        } else {
            derive_cosmos_seed(root)
        };
        let large_scale = if scale == Scale::S1 {
            seed
        } else {
            derive_large_scale_seed(cosmos, 0)
        };
        let galaxy = if scale == Scale::S2 {
            seed
        } else {
            derive_galaxy_seed(large_scale, 0)
        };
        let star = if scale == Scale::S3 {
            seed
        } else {
            derive_star_seed(galaxy, 0)
        };
        // S4 与 S5 是同一条链节点（见 [`Scale`] 的文档），任一处改写都落到同一个字段。
        let planet = if matches!(scale, Scale::S4 | Scale::S5) {
            seed
        } else {
            derive_planet_seed(star, 0)
        };
        let region = if scale == Scale::S6 {
            seed
        } else {
            derive_region_seed(planet, 0)
        };
        let civilization = if scale == Scale::S7 {
            seed
        } else {
            derive_civilization_seed(region, 0)
        };
        Ok(Self {
            root,
            cosmos,
            large_scale,
            galaxy,
            star,
            planet,
            region,
            civilization,
        })
    }

    /// 按 S0 → S7 顺序给出 `(尺度, 种子)` 表，供 UV/溯源段与审计使用。
    #[must_use]
    pub fn levels(&self) -> Vec<(Scale, WorldSeed)> {
        Scale::ALL
            .iter()
            .copied()
            .map(|scale| (scale, self.for_scale(scale)))
            .collect()
    }
}
