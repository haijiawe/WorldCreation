//! CAP-014 / CAP-015：从同一个 [`UniverseSeed`] 生成多个恒星系，再按选定的细节层级
//! 生成各自的星球。
//!
//! # 本模块在 JOB-0003 之上补充了什么
//!
//! JOB-0003 把**一个**世界种子变成**一个** [`crate::WorldOutput`]。本模块把
//! **一个**宇宙种子变成一组确定性的恒星系，每个恒星系各有自己的世界种子，并且
//! 只对当前聚焦的那颗星球（[`PlanetLod::Full`]）跑 JOB-0003 流水线。其余一切都
//! 只是索引记录——三级详情以及"由生成器而非地图 UI 决定一颗星球携带什么"的
//! 理由见 [`crate::planet`]。
//!
//! # 种子链，以及为什么复用前缀规则
//!
//! ```text
//! UniverseSeed u
//!   └─ system i   world_seed = seeds::derive_star_seed(u, i)   (STAR_LEVEL, index i)
//!        └─ planet k at orbital position k: record + (focus only) WorldOutput
//! ```
//!
//! 恒星系的种子*不是* `u + i`，也不再用本地盐重新哈希：它调用
//! [`crate::seeds::derive_star_seed`]，经由冻结的 Philox 密钥对
//! `(parent, STAR_LEVEL, index)` 做哈希。由此有两条被测试固定下来的结论：
//!
//! 1. **前缀稳定性。** 增加恒星系数量永远不会改变你已有的那些恒星系
//!    （[`derive_star_seeds`](crate::seeds::derive_star_seeds) 是 `(parent, index)`
//!    的纯函数）。
//! 2. **同一颗种子，与单星路径得到同一个世界。** JOB-0003 的
//!    [`crate::generate`] 使用配方里携带的任意 [`crate::WorldSeed`]。把
//!    [`world_seed_of_single_star`] 交给它，就会得到与宇宙聚焦星球逐字节相同的
//!    输出，因为二者是用同一颗种子调用的同一个纯函数。这就是此处"同种同果"的
//!    可观测含义：宇宙从不为它聚焦的世界另造一套推导。
//!
//! # 宇宙索引*不做*什么
//!
//! * 没有聚焦缓存，没有增量重算，也没有跨 tick 的 LOD 提升——那些是模拟切片拥有的
//!   CAP-015 后续项，不属于生成器。
//! * 没有 `universe_map` 投影视图（CAP-016），也没有跨尺度资源账（CAP-023）。
//! * 没有新增 [`crate::WorldOutput`] 字段：完整世界存放在
//!   [`crate::planet::PlanetRecord::detail`] 中，因此世界的编码顺序保持不变，
//!   golden 向量也不会移动。
//!
//! # 层级归属
//!
//! [`crate::types::Layer`] 是一个封闭的 L0..L6 集合，没有 "universe" 成员，新增
//! 一个是领域决策而非本 job 的事。因此宇宙索引的失败归属于
//! [`Layer::Celestial`]：恒星系及其星球*就是* L1 形态的数据，这里打开的每条 RNG
//! 流都与 `Star` 或 `Planet` 实体绑定，与 L1 的做法一致。

use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use world_content::{ChannelId, ContentPack};
use world_domain::{EntityId, EntityKind};
use world_rng::Purpose;

use crate::config::{Archetype, WorldRecipe, WorldSeed};
use crate::content::ResolvedContent;
use crate::error::{ConfigError, GenError};
use crate::layers::{Draws, layer_key, planet_entity};
use crate::naming::NameResolver;

use crate::pipeline::generate;
use crate::planet::{PlanetClass, PlanetLod, PlanetRecord, PlanetSummary};
use crate::seeds::derive_star_seed;
use crate::types::{Fixed, Layer, WorldGenInput};

/// 本生成器能构建的最大宇宙：64 个恒星系。
pub const MAX_UNIVERSE_SYSTEMS: u32 = 64;

/// 单个恒星系可容纳的最大星球数：12。
pub const MAX_PLANETS_PER_SYSTEM: u8 = 12;

/// 未显式提供 [`UniverseShape`] 构建宇宙时的默认恒星系数。
///
/// 本切片中 [`crate::config::WorldRecipe`] 没有 `universe_systems` 字段，
/// 所以默认值放在这里，而不是放进本 job 无权新增的配方字段。
pub const DEFAULT_UNIVERSE_SYSTEMS: u32 = 8;

/// 未显式提供 [`UniverseShape`] 构建宇宙时每个恒星系的默认星球数。
pub const DEFAULT_PLANETS_PER_SYSTEM: u8 = 4;

/// 一个宇宙种子。**零不是合法种子。**
///
/// 刻意与 [`WorldSeed`] 保持一致：`0` 是裸整数的"未设置"值，若从它推导宇宙，
/// 就会与一个未初始化的宇宙无从区分。构造与反序列化都会拒绝它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UniverseSeed(u64);

impl UniverseSeed {
    /// 可接受的最小种子。
    pub const MIN: u64 = 1;

    /// 种子 `1`，可在 `const` 上下文中作为确定性回退值。
    pub const ONE: Self = Self(1);

    /// 校验并封装一个原始种子。
    ///
    /// # Errors
    ///
    /// 当 `raw == 0` 时返回 [`ConfigError::ZeroSeed`]。该变体的措辞说的是"world
    /// seed"；宇宙种子是再高一级的世界种子，共用该变体可避免本切片扩展已冻结的
    /// 错误枚举。
    pub const fn new(raw: u64) -> Result<Self, ConfigError> {
        if raw == 0 {
            Err(ConfigError::ZeroSeed)
        } else {
            Ok(Self(raw))
        }
    }

    /// 原始种子。
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// 把一个已有的世界种子封装为宇宙种子（无损：二者都拒绝 `0`）。
    #[must_use]
    pub const fn from_world_seed(seed: WorldSeed) -> Self {
        Self(seed.get())
    }

    /// 同一颗种子以 [`WorldSeed`] 表示，便于交给 [`crate::seeds`]。
    ///
    /// 不会失败：`self` 按构造必为非零。
    #[must_use]
    pub fn as_world_seed(self) -> WorldSeed {
        WorldSeed::new(self.0).expect("a UniverseSeed is non-zero by construction")
    }
}

impl fmt::Display for UniverseSeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl Serialize for UniverseSeed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0)
    }
}

impl<'de> Deserialize<'de> for UniverseSeed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u64::deserialize(deserializer)?;
        Self::new(raw).map_err(serde::de::Error::custom)
    }
}

/// 一个宇宙容纳多少恒星系和星球。
///
/// 边界取自契约：`1..=64` 个恒星系，每个恒星系 `0..=12` 颗星球。
/// [`crate::config::WorldRecipe`] 目前还没有这些字段，所以调用方要么显式传入一个
/// 形状，要么使用 [`Self::default`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniverseShape {
    /// 恒星系数量，`1..=64`。
    pub systems: u32,
    /// 每个恒星系中的星球数，`0..=12`。
    pub planets_per_system: u8,
}

impl UniverseShape {
    /// 合法的恒星系数下限。
    pub const MIN_SYSTEMS: u32 = 1;
    /// 合法的恒星系数上限，[`MAX_UNIVERSE_SYSTEMS`]。
    pub const MAX_SYSTEMS: u32 = MAX_UNIVERSE_SYSTEMS;
    /// 合法的星球数下限；一个恒星系可以没有星球。
    pub const MIN_PLANETS_PER_SYSTEM: u8 = 0;
    /// 合法的星球数上限，[`MAX_PLANETS_PER_SYSTEM`]。
    pub const MAX_PLANETS_PER_SYSTEM: u8 = MAX_PLANETS_PER_SYSTEM;

    /// 校验一个形状。
    ///
    /// # Errors
    ///
    /// 当 `systems` 或 `planets_per_system` 超出其文档范围时返回
    /// [`ConfigError::OutOfRange`]。字段名沿用配方字段将来会用的名字，这样日后把
    /// 它提升为 [`crate::config::WorldRecipe`] 的真实字段时，调用方看到的错误不会
    /// 改变。
    pub fn new(systems: u32, planets_per_system: u8) -> Result<Self, ConfigError> {
        if !(Self::MIN_SYSTEMS..=Self::MAX_SYSTEMS).contains(&systems) {
            return Err(ConfigError::OutOfRange {
                field: "universe_systems",
                value: f64::from(systems),
                min: f64::from(Self::MIN_SYSTEMS),
                max: f64::from(Self::MAX_SYSTEMS),
            });
        }
        if !(Self::MIN_PLANETS_PER_SYSTEM..=Self::MAX_PLANETS_PER_SYSTEM)
            .contains(&planets_per_system)
        {
            return Err(ConfigError::OutOfRange {
                field: "planets_per_system",
                value: f64::from(planets_per_system),
                min: f64::from(Self::MIN_PLANETS_PER_SYSTEM),
                max: f64::from(Self::MAX_PLANETS_PER_SYSTEM),
            });
        }
        Ok(Self {
            systems,
            planets_per_system,
        })
    }
}

impl Default for UniverseShape {
    fn default() -> Self {
        Self {
            systems: DEFAULT_UNIVERSE_SYSTEMS,
            planets_per_system: DEFAULT_PLANETS_PER_SYSTEM,
        }
    }
}

/// 恒星的光谱型，从最热到最冷。
///
/// 只存储光谱型字母：星图需要该字母与光度，而完整的恒星模型（质量、半径）属于
/// 聚焦世界的 L1。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectralClass {
    /// 炽热的蓝色恒星，寿命极短。
    O = 0,
    /// 蓝白色恒星。
    B = 1,
    /// 白色恒星。
    A = 2,
    /// 黄白色恒星。
    F = 3,
    /// 黄色恒星（太阳）。
    G = 4,
    /// 橙色恒星。
    K = 5,
    /// 红矮星，数量远超其它类型。
    M = 6,
}

impl SpectralClass {
    /// 所有光谱型，从最热开始排列。
    pub const ALL: [Self; 7] = [
        Self::O,
        Self::B,
        Self::A,
        Self::F,
        Self::G,
        Self::K,
        Self::M,
    ];

    /// 光谱型字母（`"O"`..`"M"`）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::O => "O",
            Self::B => "B",
            Self::A => "A",
            Self::F => "F",
            Self::G => "G",
            Self::K => "K",
            Self::M => "M",
        }
    }

    /// 相对丰度权重；七个权重之和为 `100`。
    ///
    /// 大致接近太阳邻域，取整后使抽取值恰好是一次 `below(100)`：红矮星占绝大
    /// 多数，O 型星只是个舍入误差。
    #[must_use]
    pub const fn weight(self) -> u32 {
        match self {
            Self::O => 1,
            Self::B => 3,
            Self::A => 8,
            Self::F => 12,
            Self::G => 15,
            Self::K => 20,
            Self::M => 41,
        }
    }

    /// 光度区间，单位为太阳光度的千分之一（`1000` 表示太阳）。
    ///
    /// 生成值从该区间内均匀抽取。`O` 型区间的上界仍能装进一个 `u32`，这正是
    /// 单位取千分之一而非百万分之一的原因。
    #[must_use]
    pub const fn luminosity_milli_range(self) -> (u32, u32) {
        match self {
            Self::O => (1_000_000_000, 3_000_000_000),
            Self::B => (100_000_000, 1_000_000_000),
            Self::A => (10_000_000, 100_000_000),
            Self::F => (1_500_000, 10_000_000),
            Self::G => (500_000, 1_500_000),
            Self::K => (50_000, 500_000),
            Self::M => (1_000, 50_000),
        }
    }

    /// 大致的主序星寿命，单位为十亿年的千分之一。
    #[must_use]
    pub const fn lifespan_gyr_milli(self) -> u32 {
        match self {
            Self::O => 10,
            Self::B => 100,
            Self::A => 1_000,
            Self::F => 3_000,
            Self::G => 10_000,
            Self::K => 30_000,
            Self::M => 100_000,
        }
    }

    /// 光球层温度，单位为开尔文的千分之一。
    ///
    /// 供非聚焦星球的摘要温度阶梯使用。聚焦星球的温度来自其 [`crate::WorldOutput`]
    /// 的 L3，绝不出自这里。
    #[must_use]
    pub const fn surface_k_milli(self) -> u32 {
        match self {
            Self::O => 30_000_000,
            Self::B => 15_000_000,
            Self::A => 9_000_000,
            Self::F => 6_500_000,
            Self::G => 5_700_000,
            Self::K => 4_500_000,
            Self::M => 3_200_000,
        }
    }

    /// 使用 [`Self::weight`] 从 `draws` 中抽取一个光谱型。
    ///
    /// 无论结果如何都恰好消耗一次抽取，因此流位置不取决于抽中了哪个光谱型。
    ///
    /// # Errors
    ///
    /// 当流耗尽时返回 [`GenError::Rng`]。
    fn draw(draws: &mut Draws) -> Result<Self, GenError> {
        let roll = draws.below(100)?;
        let mut cumulative = 0;
        for class in Self::ALL {
            cumulative += class.weight();
            if roll < cumulative {
                return Ok(class);
            }
        }
        // 权重之和恰为 100 且 `roll < 100`，所以循环一定会返回。
        Err(GenError::Invariant {
            layer: Layer::Celestial,
            rule: "spectral class weights sum to the draw bound",
        })
    }
}

/// 一颗恒星，按宇宙索引所记录的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarRecord {
    /// 稳定的身份标识，在整个宇宙中唯一。
    pub id: EntityId,
    /// 显示名称，取自 [`ChannelId::StarName`]。
    pub name: String,
    /// 光谱型。
    pub spectral_class: SpectralClass,
    /// 光度，单位为太阳光度的千分之一（`1000` 表示太阳）。
    pub luminosity_milli: u32,
    /// 年龄，单位为十亿年的千分之一。
    pub age_gyr_milli: u32,
}

/// 一个恒星系：一颗恒星、它的行星，以及它们所属的世界种子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarSystem {
    /// 在宇宙中的稳定位置，等于其在 [`Universe::systems`] 中的下标。
    pub index: u32,
    /// 本恒星系主星球的世界种子。
    ///
    /// 由 [`derive_star_seed`] 从宇宙种子推导而来，因此它也是交给
    /// [`crate::generate`] 以重新生成本恒星系聚焦世界时所用的种子。
    pub world_seed: WorldSeed,
    /// 本恒星系的恒星。
    pub star: StarRecord,
    /// 按轨道顺序排列的星球，`orbit_index` 升序。
    pub planets: Vec<PlanetRecord>,
}

/// 由单个 [`UniverseSeed`] 推导出的一组确定性恒星系。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Universe {
    /// 本宇宙所依据的种子。
    pub seed: UniverseSeed,
    /// 各恒星系，按 [`StarSystem::index`] 排序。
    pub systems: Vec<StarSystem>,
}

/// 单星（JOB-0003）生成对 `seed` 应当使用的世界种子。
///
/// 这与 [`Universe`] 为其恒星系 `0` 所用的推导相同，因此
/// `generate(WorldRecipe::new(world_seed_of_single_star(u)))` 与
/// `Universe::generate(u, ...)` 的聚焦星球描述的是同一个世界。它作为一个具名函数
/// 存在，是为了让调用方无法用另一套推导去"复刻"单星路径而悄悄得到不同的世界。
#[must_use]
pub fn world_seed_of_single_star(seed: UniverseSeed) -> WorldSeed {
    derive_star_seed(seed.as_world_seed(), 0)
}

/// 一颗星球按其相对聚焦点的位置所得的层级。
///
/// 该规则是坐标的纯函数——没有计数器，不依赖调用顺序——因此同一颗星球总是得到
/// 同一层级，测试无需运行生成器就能算出预期层级：
///
/// * 聚焦星球（恒星系 [`FOCUS_SYSTEM_INDEX`]、轨道 [`FOCUS_ORBIT_INDEX`]）为
///   [`PlanetLod::Full`]；
/// * 下标在 `0..REDUCED_REACH_SYSTEMS` 内的恒星系得到 [`PlanetLod::Reduced`] 星球；
/// * 更远的一切都是 [`PlanetLod::Aggregate`]。
///
/// 若每个恒星系的星球数为零，则完全没有聚焦星球；这是合法的（形状允许 `0`），
/// 此时 [`Universe::focus_planet`] 返回 `None`。
#[must_use]
pub const fn lod_for(system_index: u32, orbit_index: u8) -> PlanetLod {
    if system_index == FOCUS_SYSTEM_INDEX && orbit_index == FOCUS_ORBIT_INDEX {
        PlanetLod::Full
    } else if system_index < REDUCED_REACH_SYSTEMS {
        PlanetLod::Reduced
    } else {
        PlanetLod::Aggregate
    }
}

/// 容纳聚焦星球的恒星系。
pub const FOCUS_SYSTEM_INDEX: u32 = 0;

/// 聚焦星球在 [`FOCUS_SYSTEM_INDEX`] 内的轨道位置。
pub const FOCUS_ORBIT_INDEX: u8 = 0;

/// 下标小于本值的恒星系得到 [`PlanetLod::Reduced`] 星球；其余得到
/// [`PlanetLod::Aggregate`]。
///
/// 取三个恒星系是刻意的选择，而非物理常数：它是在默认 8 恒星系宇宙中仍能展现全部
/// 三个层级的最小范围，也是聚焦/缓存切片可以据此转换为半径的单一数值。
pub const REDUCED_REACH_SYSTEMS: u32 = 3;

/// 开尔文到摄氏度的偏移，单位为千分之一度。
const CELSIUS_OFFSET_MILLI: i64 = 273_150;

/// [`PlanetLod::Reduced`] 星球的温度抖动，单位为千分之一度：`±4000` = `±4 °C`。
const REDUCED_TEMPERATURE_JITTER_MILLI: u32 = 4_000;

/// 允许把 [`PlanetLod::Reduced`] 星球记为有生命的温度区间，单位为千分之一度。
const LIFE_BAND_MILLI: core::ops::RangeInclusive<i64> = -20_000..=40_000;

/// 一颗温度适宜且具备宜居条件的 [`PlanetLod::Reduced`] 星球被记为有生命的概率，
/// 以 `100` 为分母。
const REDUCED_LIFE_CHANCE: u32 = 35;

impl Universe {
    /// 从 `seed` 构建一个宇宙。
    ///
    /// # 确定性
    ///
    /// 结果是 `(seed, archetype, shape)` 的纯函数：每一次抽取都绑定到其所属的
    /// `Star` 或 `Planet` 实体，绝不依赖调用顺序。恒星系按 index 顺序构建，但即便
    /// 换任意顺序构建，各个恒星系的数据也会完全相同。
    ///
    /// # 代价
    ///
    /// 只生成一个 [`crate::WorldOutput`]（聚焦星球）；其余每颗星球都只是摘要记录。
    /// 参见 [`crate::planet`]。
    ///
    /// # Errors
    ///
    /// - 当编译好的内容包无法为 `archetype` 命名时返回 [`GenError::Content`]。
    /// - 当抽取流耗尽时返回 [`GenError::Rng`]（生成器的 bug：边界都是常量）。
    /// - 若最终宇宙未通过 [`Self::validate`]，返回 [`GenError::Invariant`]——
    ///   包括聚焦世界自身生成的任何失败，该失败会被原样向上传播。
    pub fn generate(
        seed: UniverseSeed,
        archetype: Archetype,
        shape: UniverseShape,
    ) -> Result<Self, GenError> {
        let pack: &'static ContentPack = ContentPack::embedded()?;
        let content = ResolvedContent::resolve(pack, archetype)?;
        let resolver = NameResolver::new(&content).map_err(GenError::from)?;

        let mut systems = Vec::with_capacity(shape.systems as usize);
        for index in 0..shape.systems {
            systems.push(build_system(seed, index, archetype, shape, &resolver)?);
        }

        let universe = Self { seed, systems };
        universe.validate()?;
        Ok(universe)
    }

    /// 用默认形状与原型构建一个宇宙。
    ///
    /// # Errors
    ///
    /// 同 [`Self::generate`]。
    pub fn generate_defaults(seed: UniverseSeed) -> Result<Self, GenError> {
        Self::generate(seed, Archetype::default(), UniverseShape::default())
    }

    /// 恒星系数量。
    #[must_use]
    pub fn system_count(&self) -> usize {
        self.systems.len()
    }

    /// 跨所有恒星系的星球记录总数。
    #[must_use]
    pub fn planet_count(&self) -> usize {
        self.systems.iter().map(|system| system.planets.len()).sum()
    }

    /// 聚焦星球，前提是某个恒星系拥有它。
    #[must_use]
    pub fn focus_planet(&self) -> Option<&PlanetRecord> {
        self.systems
            .iter()
            .flat_map(|system| system.planets.iter())
            .find(|planet| planet.lod == PlanetLod::Full)
    }

    /// 携带完整 [`crate::WorldOutput`] 的星球数量；契约最多允许一个。
    #[must_use]
    pub fn full_planet_count(&self) -> usize {
        self.systems
            .iter()
            .flat_map(|system| system.planets.iter())
            .filter(|planet| planet.lod == PlanetLod::Full)
            .count()
    }

    /// 重新检查宇宙索引的每一条不变量。
    ///
    /// [`Self::generate`] 会在返回前调用它，因此一旦违反，就是生成器的 bug 而非
    /// 输入的问题。它以公开形式提供，方便存储层或测试在无需重新生成的情况下校验
    /// 一个已解码的宇宙。
    ///
    /// # Errors
    ///
    /// 返回命名了第一条被破坏规则的 [`GenError::Invariant`]：
    ///
    /// * `"a universe has 1..=64 systems"`，
    /// * `"a system index matches its position in the universe"`，
    /// * `"a system has 0..=12 planets"`，
    /// * `"planet orbit indices are exactly 0..n in order"`，
    /// * `"planet ids belong to their own orbit position"`，
    /// * `"a universe has at most one full planet"`，
    /// * `"detail is present iff the planet is full"`，
    /// * `"a full planet's detail carries the system's world seed"`，
    /// * `"system world seeds follow the seed prefix rule"`。
    pub fn validate(&self) -> Result<(), GenError> {
        let invariant = |rule: &'static str| GenError::Invariant {
            layer: Layer::Celestial,
            rule,
        };

        if self.systems.is_empty() || self.systems.len() > MAX_UNIVERSE_SYSTEMS as usize {
            return Err(invariant("a universe has 1..=64 systems"));
        }
        if self.full_planet_count() > 1 {
            return Err(invariant("a universe has at most one full planet"));
        }

        for (position, system) in self.systems.iter().enumerate() {
            if system.index as usize != position {
                return Err(invariant(
                    "a system index matches its position in the universe",
                ));
            }
            if system.planets.len() > MAX_PLANETS_PER_SYSTEM as usize {
                return Err(invariant("a system has 0..=12 planets"));
            }
            if system.world_seed != derive_star_seed(self.seed.as_world_seed(), position as u64) {
                return Err(invariant("system world seeds follow the seed prefix rule"));
            }

            for (orbit, planet) in system.planets.iter().enumerate() {
                if usize::from(planet.orbit_index) != orbit {
                    return Err(invariant("planet orbit indices are exactly 0..n in order"));
                }
                if planet.lod != lod_for(system.index, planet.orbit_index) {
                    return Err(invariant("planet tiers follow the focus distance rule"));
                }
                if !planet.lod_is_consistent() {
                    return Err(invariant("detail is present iff the planet is full"));
                }
                if planet.id != planet_entity(global_planet_index(system.index, planet.orbit_index))
                {
                    return Err(invariant("planet ids belong to their own orbit position"));
                }
                if planet.lod == PlanetLod::Full {
                    let detail = planet
                        .detail
                        .as_deref()
                        .ok_or_else(|| invariant("a full planet carries a detail"))?;
                    if detail.seed != system.world_seed {
                        return Err(invariant(
                            "a full planet's detail carries the system's world seed",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// 给定 `(system, orbit)` 时全宇宙范围的 0 起星球计数。
///
/// 星球在整个宇宙范围内编号，而非按恒星系各自编号，这样
/// [`crate::layers::planet_entity`] 的 id 无需在 128 位 id 布局中引入第二个维度
/// 也能保持唯一。
fn global_planet_index(system_index: u32, orbit_index: u8) -> usize {
    (system_index as usize) * (MAX_PLANETS_PER_SYSTEM as usize) + usize::from(orbit_index)
}

/// 恒星系 `index` 对应的 `Star` 实体。
fn star_entity(index: u32) -> EntityId {
    EntityId::from_parts(EntityKind::Star, u128::from(index) + 1)
        .expect("a system index is a valid EntityId counter")
}

/// 构建一个恒星系，当它承载聚焦世界时也一并构建该世界。
fn build_system(
    seed: UniverseSeed,
    index: u32,
    archetype: Archetype,
    shape: UniverseShape,
    resolver: &NameResolver<'_>,
) -> Result<StarSystem, GenError> {
    // 恒星系的世界种子*就是*恒星的种子：每一层只做一次推导，所以单星路径与宇宙
    // 不会对"第 i 个恒星系"的含义产生分歧。
    let world_seed = derive_star_seed(seed.as_world_seed(), u64::from(index));

    let star = build_star(world_seed, index, resolver)?;

    let mut planets = Vec::with_capacity(usize::from(shape.planets_per_system));
    for orbit in 0..shape.planets_per_system {
        planets.push(build_planet(
            world_seed, index, orbit, archetype, &star, resolver,
        )?);
    }

    Ok(StarSystem {
        index,
        world_seed,
        star,
        planets,
    })
}

/// 构建恒星系 `index` 的恒星记录。
fn build_star(
    world_seed: WorldSeed,
    index: u32,
    resolver: &NameResolver<'_>,
) -> Result<StarRecord, GenError> {
    let entity = star_entity(index);
    let mut draws = Draws::open(world_seed, entity, Purpose::Terrain, Layer::Celestial);

    let spectral_class = SpectralClass::draw(&mut draws)?;

    let (low, high) = spectral_class.luminosity_milli_range();
    let span = u64::from(high - low);
    let jitter = draws.below(1_001)?;
    let luminosity_milli = u32::try_from(u64::from(low) + span * u64::from(jitter) / 1_000)
        .map_err(|_| GenError::Invariant {
            layer: Layer::Celestial,
            rule: "star luminosity fits a u32 in thousandths of Sol",
        })?;

    // 年龄取主序星寿命的 30% 到 95% 之间：真实存在的恒星都已存续了一段时间，
    // 而寿命达到 100% 的恒星即将离开主序。
    let age_percent = 30 + draws.below(66)?;
    let age_gyr_milli = spectral_class.lifespan_gyr_milli() * age_percent / 100;

    let name = resolver
        .generate_from_key(
            ChannelId::StarName,
            layer_key(world_seed.get(), entity, Purpose::Name, 0),
        )
        .map_err(|error| GenError::from(error).in_layer(Layer::Celestial))?;

    Ok(StarRecord {
        id: entity,
        name,
        spectral_class,
        luminosity_milli,
        age_gyr_milli,
    })
}

/// 按 [`lod_for`] 分配的层级构建一条星球记录。
fn build_planet(
    world_seed: WorldSeed,
    system_index: u32,
    orbit_index: u8,
    archetype: Archetype,
    star: &StarRecord,
    resolver: &NameResolver<'_>,
) -> Result<PlanetRecord, GenError> {
    let entity = planet_entity(global_planet_index(system_index, orbit_index));
    let lod = lod_for(system_index, orbit_index);

    let name = resolver
        .generate_from_key(
            ChannelId::PlaceName,
            layer_key(world_seed.get(), entity, Purpose::Name, 0),
        )
        .map_err(|error| GenError::from(error).in_layer(Layer::Celestial))?;

    match lod {
        // 唯一一颗真正"是一个世界"的星球：用它的种子跑 JOB-0003 流水线，
        // 并直接从结果中投影出记录。
        PlanetLod::Full => {
            let mut recipe = WorldRecipe::new(world_seed);
            recipe.archetype = archetype;
            let world = generate(&WorldGenInput::new(recipe))?;
            PlanetRecord::new_detailed(entity, name, orbit_index, world)
        }
        // 按星球逐颗抽取，不跑流水线。
        PlanetLod::Reduced => {
            let mut draws = Draws::open(world_seed, entity, Purpose::Terrain, Layer::Celestial);
            let zone = orbital_zone(orbit_index, star, system_index);
            let kind = kind_for_zone(zone, draws.below(100)?);
            let mass_earth_milli = mass_for_kind(kind, draws.below(1_001)?);
            let celsius_milli = mean_temperature_milli(star, orbit_index)
                + i64::from(draws.below(2 * REDUCED_TEMPERATURE_JITTER_MILLI + 1)?)
                - i64::from(REDUCED_TEMPERATURE_JITTER_MILLI);
            let has_life = reduced_has_life(kind, celsius_milli, draws.below(100)?);
            PlanetRecord::new_summary(
                entity,
                name,
                orbit_index,
                lod,
                PlanetSummary {
                    kind,
                    mean_temperature_c: Fixed::from_milli(celsius_milli),
                    mass_earth_milli,
                    has_life,
                },
            )
        }
        // 粗略：按区给定众数分类，完全不做抽取。`Aggregate` 不得声称知道一颗
        // 星球是否有生命。
        PlanetLod::Aggregate => {
            let zone = orbital_zone(orbit_index, star, system_index);
            let kind = modal_kind_for_zone(zone);
            let mass_earth_milli = midpoint_mass_for_kind(kind);
            let celsius_milli = mean_temperature_milli(star, orbit_index);
            PlanetRecord::new_summary(
                entity,
                name,
                orbit_index,
                lod,
                PlanetSummary {
                    kind,
                    mean_temperature_c: Fixed::from_milli(celsius_milli),
                    mass_earth_milli,
                    has_life: false,
                },
            )
        }
    }
}

/// `orbit_index` 所在的轨道区，取值 `0`（内侧）、`1`（中段）或 `2`（外侧）。
///
/// 纯整数运算，基于轨道位置并参照恒星系的星球数缩放，使 8 星球系与 2 星球系都
/// 各有一个内侧区和一个外侧区。单星球系永远是"中段"。
fn orbital_zone(orbit_index: u8, _star: &StarRecord, _system_index: u32) -> u8 {
    let position = u32::from(orbit_index);
    match position {
        // 区边界刻意不依赖每个恒星系的星球数：地图只需要"内/中/外"，用绝对位置
        // 能让星球所属区在宇宙增长时保持稳定（摘要也享有前缀稳定性）。
        0..=1 => 0,
        2..=3 => 1,
        _ => 2,
    }
}

/// [`PlanetLod::Reduced`] 星球在 `zone` 中、由 `0..100` 的掷值决定的种类。
fn kind_for_zone(zone: u8, roll: u32) -> PlanetClass {
    // 累积权重，按 `PlanetClass::ALL` 顺序（Rocky、GasGiant、Ice、Ocean、Barren）；
    // 每一行的和恰为 100。
    const CUMULATIVE: [[u32; 5]; 3] = [
        // 内侧：以岩石为主，少量贫瘠，少许海洋，偶有气态巨行星。
        [55, 60, 65, 80, 100],
        // 中段：岩石与海洋占主导，开始出现气态巨行星。
        [40, 50, 60, 90, 100],
        // 外侧：气态巨行星与冰，几乎没有其它。
        [10, 55, 90, 95, 100],
    ];
    let row = CUMULATIVE[usize::from(zone.min(2))];
    for (index, kind) in PlanetClass::ALL.iter().enumerate() {
        if roll < row[index] {
            return *kind;
        }
    }
    // 每一行都以 100 结尾且 `roll < 100`，所以循环一定会返回。
    PlanetClass::Barren
}

/// [`PlanetLod::Aggregate`] 星球对 `zone` 所报告的单一一种。
///
/// 聚合层级是众数分类而非随机抽取：它回答的是"这个区里的星球通常是什么样"。
fn modal_kind_for_zone(zone: u8) -> PlanetClass {
    match zone {
        0 => PlanetClass::Rocky,
        1 => PlanetClass::Rocky,
        _ => PlanetClass::GasGiant,
    }
}

/// [`PlanetLod::Reduced`] 下 `kind` 的质量，由 `0..1000` 的掷值决定。
fn mass_for_kind(kind: PlanetClass, roll: u32) -> u32 {
    let low = kind.min_mass_milli();
    let high = kind.max_mass_milli();
    low + (high - low) * roll / 1_000
}

/// [`PlanetLod::Aggregate`] 下 `kind` 的质量：取区间的中值。
fn midpoint_mass_for_kind(kind: PlanetClass) -> u32 {
    let low = kind.min_mass_milli();
    let high = kind.max_mass_milli();
    low + (high - low) / 2
}

/// 摘要星球的平均温度，单位为摄氏度的千分之一。
///
/// 一个刻意简化、单调的阶梯——恒星的光球层温度除以 `4 * (orbit + 1)^2`——而非
/// 辐射模型。这正是该层级的意义所在：`Reduced`/`Aggregate` 星球只记录"大致这么
/// 暖"，而一旦星球变为 `Full`，玩家看到的是聚焦 [`crate::WorldOutput`] 的 L3。
fn mean_temperature_milli(star: &StarRecord, orbit_index: u8) -> i64 {
    let distance = i64::from(orbit_index) + 1;
    let factor = distance * distance * 4;
    let kelvin_milli = i64::from(star.spectral_class.surface_k_milli()) / factor;
    kelvin_milli - CELSIUS_OFFSET_MILLI
}

/// [`PlanetLod::Reduced`] 星球是否被记为有生命。
///
/// 生命需要地表、温度适宜带，以及一次幸运的掷骰（`100` 分之
/// [`REDUCED_LIFE_CHANCE`]）。`Reduced` 星球说"无生命"只是摘要层面的回答，
/// 并不代表 L4 会同意：只有聚焦世界的 `life_exists` 才是权威，它来自 L4。
fn reduced_has_life(kind: PlanetClass, celsius_milli: i64, roll: u32) -> bool {
    kind.can_host_life() && LIFE_BAND_MILLI.contains(&celsius_milli) && roll < REDUCED_LIFE_CHANCE
}

#[cfg(test)]
mod tests {
    use super::{
        REDUCED_REACH_SYSTEMS, SpectralClass, UniverseSeed, UniverseShape, lod_for,
        mean_temperature_milli,
    };
    use crate::planet::PlanetLod;

    /// 层级规则是坐标的纯函数。
    #[test]
    fn lod_rule_puts_the_focus_first_and_aggregates_at_distance() {
        assert_eq!(lod_for(0, 0), PlanetLod::Full);
        assert_eq!(lod_for(0, 1), PlanetLod::Reduced);
        assert_eq!(lod_for(REDUCED_REACH_SYSTEMS - 1, 0), PlanetLod::Reduced);
        assert_eq!(lod_for(REDUCED_REACH_SYSTEMS, 0), PlanetLod::Aggregate);
        assert_eq!(lod_for(63, 11), PlanetLod::Aggregate);
    }

    /// 契约边界之外的形状会被拒绝，端点包含在内。
    #[test]
    fn shape_bounds_are_open_only_inside_the_contract() {
        assert!(UniverseShape::new(0, 4).is_err());
        assert!(UniverseShape::new(1, 0).is_ok());
        assert!(UniverseShape::new(64, 12).is_ok());
        assert!(UniverseShape::new(65, 4).is_err());
        assert!(UniverseShape::new(4, 13).is_err());
    }

    /// 零宇宙种子在构造时和传输时都会被拒绝。
    #[test]
    fn zero_universe_seed_is_refused() {
        assert!(UniverseSeed::new(0).is_err());
        assert_eq!(UniverseSeed::new(7).expect("7 is non-zero").get(), 7);
        let encoded = postcard::to_allocvec(&UniverseSeed::ONE).expect("encodes");
        let decoded: UniverseSeed = postcard::from_bytes(&encoded).expect("decodes");
        assert_eq!(decoded, UniverseSeed::ONE);
        let zero = postcard::to_allocvec(&0_u64).expect("encodes");
        assert!(postcard::from_bytes::<UniverseSeed>(&zero).is_err());
    }

    /// 光谱型权重构成了 `0..100` 上的完整分布。
    #[test]
    fn spectral_weights_sum_to_the_draw_bound() {
        let total: u32 = SpectralClass::ALL.iter().map(|class| class.weight()).sum();
        assert_eq!(total, 100);
        for class in SpectralClass::ALL {
            let (low, high) = class.luminosity_milli_range();
            assert!(low <= high);
            assert!(class.lifespan_gyr_milli() > 0);
        }
    }

    /// 温度阶梯是单调的：越近越热。
    #[test]
    fn summary_temperature_falls_with_orbit() {
        let star = super::StarRecord {
            id: world_domain::EntityId::from_parts(world_domain::EntityKind::Star, 1)
                .expect("counter 1"),
            name: "Test".to_owned(),
            spectral_class: SpectralClass::G,
            luminosity_milli: 1_000,
            age_gyr_milli: 4_600,
        };
        let inner = mean_temperature_milli(&star, 0);
        let outer = mean_temperature_milli(&star, 5);
        assert!(inner > outer, "{inner} should be hotter than {outer}");
    }
}
