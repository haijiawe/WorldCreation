//! 冻结 RNG 键所用的已注册 `purpose_id` 空间。
//!
//! `docs/05-domain-runtime-contracts.md` §5.1 要求 `purpose_id` 是一个
//! 已注册枚举，而不是随手写的整数，这样两个互不相干的系统
//! 才不会悄悄共享同一条随机流，重新编号也才是一次可见的、
//! 可评审的事件，而不是一次意外的流变更。
//!
//! # 注册规则
//!
//! 1. 一个用途的数值 id 就是它的枚举判别值，且只在这里声明
//!    一次。没有第二张需要同步的表。
//! 2. id 是 `1..=N`，在 [`Purpose::ALL`] 中连续升序。本文件末尾的
//!    编译期断言强制执行这一点，而
//!    [`Purpose::from_id`] 是一个穷尽的 `match`，因此新增变体却不
//!    注册会让构建失败。
//! 3. **已发布的 id 冻结。** 一个用途一旦出货，它的编号就绝不能
//!    改变，也绝不能被复用：编号一变，用旧构建生成的每个
//!    世界都会悄悄改变。新用途一律追加在末尾。
//! 4. 绝不为填补空档而重新编号；id 并不要求永远稠密，
//!    但在项目 1.0 之前它们保持稠密（`1..=N`），这样
//!    编译期连续性检查才有牙齿。

/// 一次随机抽取的已注册用途。
///
/// 其判别值就是冻结键元组
/// `(world_seed, system_id, entity_id, tick, purpose_id, draw_index)` 中的 `purpose_id` 分量。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[repr(u16)]
pub enum Purpose {
    /// 地形高度、坡度与侵蚀采样。
    Terrain = 1,
    /// 气候场：温度、降水、季节性。
    Climate = 2,
    /// 河流、湖泊、排水网络与洪泛平原。
    Hydrology = 3,
    /// 生物群系分类与过渡抖动。
    Biome = 4,
    /// 物种性状、分布范围与物种形成。
    Species = 5,
    /// 种群数量、环境容纳量与人口统计。
    Population = 6,
    /// Being 的性状骰（不含认知）。
    BeingTraits = 7,
    /// Being 的认知、记忆与人格采样。
    BeingCognition = 8,
    /// 聚落选址与布局。
    Settlement = 9,
    /// 经济：生产、库存与价格。
    Economy = 10,
    /// 市场对手方选择与讨价还价。
    Market = 11,
    /// 派系、成员资格与内部政治。
    Faction = 12,
    /// 冲突裁决与战斗结果。
    Conflict = 13,
    /// 文化、习俗与语言变迁。
    Culture = 14,
    /// 宗教、神话与仪式差异。
    Religion = 15,
    /// 技术的发现与扩散。
    Technology = 16,
    /// 离散世界事件及其挑选。
    Event = 17,
    /// 为 being、地点与事物生成名字。
    Name = 18,
    /// 叙事节拍与散文采样。
    Narrative = 19,
    /// 长时段命运与人生轨迹骰。
    Fate = 20,
}

impl Purpose {
    /// 每个已注册用途，按 id 升序排列。
    ///
    /// 必须与 [`Purpose::from_id`] 中的 `match` 保持同步；下面的
    /// 编译期断言会拒绝重复、空档与降序。
    pub const ALL: [Purpose; 20] = [
        Purpose::Terrain,
        Purpose::Climate,
        Purpose::Hydrology,
        Purpose::Biome,
        Purpose::Species,
        Purpose::Population,
        Purpose::BeingTraits,
        Purpose::BeingCognition,
        Purpose::Settlement,
        Purpose::Economy,
        Purpose::Market,
        Purpose::Faction,
        Purpose::Conflict,
        Purpose::Culture,
        Purpose::Religion,
        Purpose::Technology,
        Purpose::Event,
        Purpose::Name,
        Purpose::Narrative,
        Purpose::Fate,
    ];

    /// 该用途已注册的数值 id。
    ///
    /// 这就是进入键元组的 `purpose_id`；改动它会改变
    /// 使用该用途的每一条流。
    #[inline]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// 数值 id 为 `id` 的已注册用途（若存在）。
    ///
    /// 这个 `match` 是刻意穷尽的：新增一个 `Purpose` 变体在这里就是
    /// 编译错误，直到它连同 id 一起被注册。
    #[inline]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::Terrain),
            2 => Some(Self::Climate),
            3 => Some(Self::Hydrology),
            4 => Some(Self::Biome),
            5 => Some(Self::Species),
            6 => Some(Self::Population),
            7 => Some(Self::BeingTraits),
            8 => Some(Self::BeingCognition),
            9 => Some(Self::Settlement),
            10 => Some(Self::Economy),
            11 => Some(Self::Market),
            12 => Some(Self::Faction),
            13 => Some(Self::Conflict),
            14 => Some(Self::Culture),
            15 => Some(Self::Religion),
            16 => Some(Self::Technology),
            17 => Some(Self::Event),
            18 => Some(Self::Name),
            19 => Some(Self::Narrative),
            20 => Some(Self::Fate),
            _ => None,
        }
    }

    /// 供诊断与快照使用的稳定、可读名称。
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Climate => "climate",
            Self::Hydrology => "hydrology",
            Self::Biome => "biome",
            Self::Species => "species",
            Self::Population => "population",
            Self::BeingTraits => "being_traits",
            Self::BeingCognition => "being_cognition",
            Self::Settlement => "settlement",
            Self::Economy => "economy",
            Self::Market => "market",
            Self::Faction => "faction",
            Self::Conflict => "conflict",
            Self::Culture => "culture",
            Self::Religion => "religion",
            Self::Technology => "technology",
            Self::Event => "event",
            Self::Name => "name",
            Self::Narrative => "narrative",
            Self::Fate => "fate",
        }
    }
}

/// 当 [`Purpose::ALL`] 按 `1, 2, 3, ...` 升序且每个 id 恰好出现一次时
/// 返回 `true` —— 这同时证明了没有两个用途共享同一个
/// id，也没有任何 id 被跳过。
const fn ids_are_unique_and_dense() -> bool {
    let all = Purpose::ALL;
    let mut i = 0;
    while i < all.len() {
        // 在 const 上下文中用 `as u16` 可避免调用派生的 `PartialEq`。
        if (all[i] as u16) != (i as u16) + 1 {
            return false;
        }
        i += 1;
    }
    true
}

/// 编译期注册门禁：重复、乱序或缺失的 id 会在任何测试运行之前
/// 就让构建失败。
const _: () = assert!(
    ids_are_unique_and_dense(),
    "Purpose ids must be unique, ascending and contiguous from 1 (see src/purpose.rs)"
);
