//! 权威世界状态的 13 个字段（9 个基础分区 + `material` + `rules` + `world_ruleset` + `hydro`）。
//!
//! [`WorldState`] is the single owned value `world-sim` advances. It is deliberately
//! plain data: every section is `Serialize + Deserialize + Clone + Debug + PartialEq + Eq`,
//! so the frozen snapshot codec (postcard over the declaration order of these fields)
//! can round-trip it and [`crate::projection::state_hash`] can fingerprint it.
//!
//! Rules this module keeps:
//!
//! * **Append-only fields.** New fields go at the end of a struct; reordering or
//!   renaming one changes the postcard layout and therefore breaks replay and snapshot
//!   compatibility. This is an irreversible boundary (see `docs/10-performance-budgets-and-transport.md`).
//! * **Deterministic containers.** Every entity collection is a [`BTreeMap`] keyed by
//!   [`EntityId`] (or by `u16` for system bookkeeping), so iteration and serialization
//!   order never depend on hashing.
//! * **Integer units only.** Values use the `world-domain` newtypes
//!   [`world_domain::Grams`], [`world_domain::BasisPoints`], [`world_domain::Money`] and
//!   [`world_domain::CentiCelsius`]; no `f64` appears in state.
//!
//! ## Climate codes
//!
//! [`Region::climate_code`] is an index into the `climate_codes` array of
//! `assets/content/rules/biosphere.json`, in file order:
//!
//! `0` `tropical_rainforest`, `1` `tropical_monsoon`, `2` `tropical_savanna`,
//! `3` `desert_hot`, `4` `desert_cold`, `5` `steppe`, `6` `mediterranean`,
//! `7` `humid_subtropical`, `8` `oceanic`, `9` `continental_humid`,
//! `10` `continental_dry`, `11` `subarctic`, `12` `tundra`, `13` `ice_cap`,
//! `14` `highland`.
//!
//! The number is stored as a `u8` rather than an enum so adding a climate code later is
//! append-only; validating the value against the loaded rules and translating it to a
//! biome is the content layer's job (`app-api`), not the kernel's.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use world_domain::{
    BasisPoints, BeingIntent, DatasetVersion, EntityId, EventEnvelope, EventSequence,
    GeneratorVersion, Grams, Money, Revision, SchemaVersion, SystemId, Tick, WorldClock, WorldId,
};

use crate::cognition::{FateAnchor, Mind};
use crate::society::{CivilizationStage, Faction, TechNode};

/// Version of the [`WorldState`] layout, as frozen by the postcard snapshot codec.
///
/// # Why this is `2` and not `1`
///
/// The [`Being`] record did not change: every field it has today is field-for-field what
/// batch 1 shipped, and the twenty-two literal construction sites across the workspace still
/// compile untouched. What changed is the *layout of the state that contains it*:
/// [`Society`] gained [`Society::intents`], so the postcard byte stream of a whole
/// [`WorldState`] is different from the v1 stream even though the two versions agree about
/// what a being **is**.
///
/// JOB-0008 changed the layout again for the same reason: [`Society`] gained
/// [`Society::factions`] and [`Civilization`] gained [`Civilization::stage`],
/// [`Civilization::stage_since`] and [`Civilization::discovered`]. [`Being`] is still
/// untouched, and the value of this constant still tracks
/// [`world_domain::SchemaVersion::CURRENT`]: the bump from `3` to `4` belongs to that
/// constant, not to this one.
///
/// JOB-0009 changed it a third time: [`Narrative`] gained [`Narrative::minds`] and
/// [`Narrative::anchors`], and [`Society`] gained [`Society::intents_decided_at`]. Again
/// [`Being`] is untouched — a being's *head* is now in the state, its *record* is not.
///
/// `postcard` is a positional format with no field tags: a v1 payload read as v2 does not
/// fail cleanly, it shifts — the bytes of `civilization.schema_version` would be consumed as
/// the length prefix of the intents map, and everything after them would be misread. A v1
/// snapshot must therefore be **rejected**, never best-effort decoded:
/// [`state_schema_supported`] is the predicate a loader has to consult before handing a
/// payload to the codec, and it answers `false` for `1`.
///
/// # Scope of this constant
///
/// The kernel owns the *meaning* of the state layout, so the constant lives here. Gate-keeping
/// the save container (world-store's `SUPPORTED_SCHEMA_VERSIONS`) is the store's job; this
/// module documents the requirement and provides the predicate, but cannot enforce it inside
/// a crate it does not own.
///
/// # One home for the number
///
/// The value is *derived* from [`world_domain::SchemaVersion::CURRENT`] rather than spelled
/// out again. The content stamp written into every section and the layout version a loader
/// compares against describe the same fact — the bytes of a saved [`WorldState`] — so a second
/// literal was a second place to forget to change. A layout change (appending a field anywhere
/// in this module) must therefore bump `SchemaVersion::CURRENT`, never this constant.
pub const STATE_SCHEMA_VERSION: u32 = world_domain::SchemaVersion::CURRENT.get();

/// Oldest [`WorldState`] layout this kernel can still read.
///
/// Equal to [`STATE_SCHEMA_VERSION`]: the intents map changes the layout, so there is no
/// compatible older version. A v1 snapshot is rejected rather than migrated, because a
/// migration would have to invent intents for every being anyway (the default is
/// [`BeingIntent::Idle`], which is exactly what a missing map means, but *deciding* that is a
/// content decision the store must make explicitly, not something a decoder may guess).
pub const MIN_SUPPORTED_STATE_SCHEMA_VERSION: u32 = STATE_SCHEMA_VERSION;

/// Returns `true` when a snapshot declaring `version` may be decoded as a [`WorldState`].
///
/// `false` for v1: see [`STATE_SCHEMA_VERSION`] for why reading v1 bytes with the v2 layout
/// silently corrupts the later sections instead of failing.
#[must_use]
pub const fn state_schema_supported(version: u32) -> bool {
    version >= MIN_SUPPORTED_STATE_SCHEMA_VERSION && version <= STATE_SCHEMA_VERSION
}

/// 世界由内置内容包生成（`assets/content`，编译进二进制）。
pub const CONTENT_ORIGIN_BUILTIN: u8 = 0;

/// 世界由用户内容包生成。
pub const CONTENT_ORIGIN_USER: u8 = 1;

/// Highest climate code defined by the v1 biosphere rules (`0..=14`).
///
/// The kernel does not enforce this bound: it stores whatever the content layer assigns
/// so that a future content pack with more climates needs no state migration.
pub const CLIMATE_CODE_MAX: u8 = 14;

/// Default number of ticks in one local day.
pub const DEFAULT_DAY_LENGTH_TICKS: u32 = 24;

/// Default number of ticks in one local hour.
pub const DEFAULT_TICKS_PER_HOUR: u32 = 1;

/// Default number of local days in one local year.
pub const DEFAULT_DAYS_PER_YEAR: u16 = 360;

/// Returns the default v1 world clock.
///
/// The default is one tick per local hour and twenty-four hours per day, so a local day
/// boundary falls every 24 ticks. It satisfies [`WorldClock::validate`].
pub fn default_clock() -> WorldClock {
    WorldClock {
        day_length_ticks: DEFAULT_DAY_LENGTH_TICKS,
        ticks_per_hour: DEFAULT_TICKS_PER_HOUR,
        days_per_year: DEFAULT_DAYS_PER_YEAR,
        epoch_name: String::new(),
        epoch_start_tick: Tick::ZERO,
        time_zone_offset_ticks: 0,
    }
}

/// The complete authoritative state of one world.
///
/// Field order is the wire format: append only.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldState {
    /// Identity, seed, logical clock and schema versions.
    pub meta: WorldMeta,
    /// Planets, regions and locations.
    pub physical: Physical,
    /// Species roster and biomass stock per species.
    pub ecology: Ecology,
    /// Resource flows and markets, filled by later jobs.
    pub economy: Economy,
    /// The beings that inhabit the world.
    pub society: Society,
    /// Settlement, culture and technology, filled by later jobs.
    pub civilization: Civilization,
    /// Factions and authority, filled by later jobs.
    pub polity: Polity,
    /// Committed events and the next sequence number to hand out.
    pub narrative: Narrative,
    /// Kernel bookkeeping that is not world content.
    pub system_state: SystemState,
    /// 世界目录与物质层（JOB-0095 起）。目录是这一世界**实际用到**的定义快照，
    /// 编译进状态而不是运行时读文件：重放不受用户改内容包影响、快照自包含、可审计。
    pub material: Material,
    /// 这一世界自己的数字规则（JOB-0114）。
    ///
    /// 内容包在生成世界时给一套，缺省即 JOB-0114 之前的那些常量值。运行期各系统只读这里，
    /// 所以规则跟着快照与重放走，而不是跟着用户文件走。
    pub rules: crate::rules::WorldRules,
    /// 这个世界的规则取自内容包里的哪一套**命名预设**（JOB-0121）。
    ///
    /// 记的是预设的 `id`（例如 `"harsh"`），不是整套规则本身——规则已经逐字段落在
    /// `rules` 里，这里只回答「当初选的是哪一套」，让界面与存档能说清来路。
    ///
    /// `None` 有两个意思，且刻意不区分：建世界时没选预设，或者选了但没有这套预设时
    /// 就按内容包 `rules` 段（再退到默认值）生成。两种情况规则来自同一个地方，界面
    /// 上也都显示「用内容包默认」。
    ///
    /// 带 `serde(default)`：缺省的旧 payload 读作 `None`，不过按布局惯例，SchemaVersion
    /// 已经因为追加这个字段升了一档，旧 payload 仍会被拒绝，不做猜测。
    #[serde(default)]
    pub world_ruleset: Option<String>,
    /// 这一世界的水文状态：10 km² 流域的逐格土壤水（R4）。
    ///
    /// 追加在 `world_ruleset` 之后，即第 13 个字段。postcard 没有字段标签，
    /// **声明顺序就是编码顺序**，所以新段只能排在末尾：插在中间会让旧存档按新布局
    /// 错位解析而不是干净地失败。布局变了，`SchemaVersion::CURRENT` 也随之从 21 升到 22。
    ///
    /// 读写面仍声明为 [`world_domain::StateLens::Physical`]（它的定义原文就含
    /// hydrology），没有新增 lens：lens 是调度与评审用的粗粒度工具，不是字段镜像。
    pub hydro: Hydro,
    /// 这一世界的供水账：水源（子流域）→ 水厂 → 管网 → 用户四段（R6）。
    ///
    /// 追加在 `hydro` 之后，即第 14 个字段。postcard 没有字段标签，**声明顺序就是编码
    /// 顺序**，所以新段只能排在末尾：插在中间会让旧存档按新布局错位解析而不是干净地失败。
    /// 布局变了，`SchemaVersion::CURRENT` 也随之从 23 升到 24。
    ///
    /// 这一段只装**账**，不装**网形**：没有管径、没有节点水头、没有拓扑。压力场属于
    /// `docs/12` 明确排除的「真实流体」，假造一个没人能验的压力场比不做更糟；「容量与压力
    /// 简化」的正解是「供给 ≤ 需求，缺口显式记账」。
    pub water: crate::water::WaterNet,
}

impl WorldState {
    /// Returns `true` when `id` names an aggregate that exists in any section.
    ///
    /// Event subjects must be one of these: the kernel refuses to commit an event whose
    /// subject has no home in the state, which keeps the narrative from dangling.
    #[must_use]
    pub fn has_entity(&self, id: EntityId) -> bool {
        // JOB-0118：物质六张表里的东西也是这个世界里的实体。
        //
        // 以前这里只认人物、地点、区域、生态与行星，于是 `Mutation::AppendEvent` 会拒掉
        // 一切以地块、建筑、田块、畜群、矿脉、载具为 subject 的事件——物质层因此在事件
        // 日志里结构上不存在，器物履历永远查不到东西。六张表都在 `WorldState` 里，
        // 都带 `EntityId`，把它们补进来才是「实体」该有的口径。
        self.material.parcels.contains_key(&id)
            || self.material.structures.contains_key(&id)
            || self.material.fields.contains_key(&id)
            || self.material.herds.contains_key(&id)
            || self.material.deposits.contains_key(&id)
            || self.material.vehicles.contains_key(&id)
            || self.society.beings.contains_key(&id)
            || self.physical.locations.contains_key(&id)
            || self.physical.regions.contains_key(&id)
            || self.ecology.biomass.contains_key(&id)
            || self.ecology.species.iter().any(|species| species.id == id)
            || self.physical.primary_planet == Some(id)
    }

    /// Returns the being with `id`, if it exists.
    #[must_use]
    pub fn being(&self, id: EntityId) -> Option<&Being> {
        self.society.beings.get(&id)
    }

    /// Returns the location with `id`, if it exists.
    #[must_use]
    pub fn location(&self, id: EntityId) -> Option<&Location> {
        self.physical.locations.get(&id)
    }
}

/// Identity and version metadata for a world.
///
/// Field order is the wire format: append only.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WorldMeta {
    /// Stable world identity; survives snapshots and migrations.
    pub world_id: WorldId,
    /// Root seed of every deterministic random stream in this world.
    pub world_seed: u64,
    /// Display name of the world.
    pub name: String,
    /// Logical time of the last committed tick.
    pub tick: Tick,
    /// Monotonic counter of committed snapshots.
    pub revision: Revision,
    /// Version of the generator that produced the initial world.
    pub generator_version: GeneratorVersion,
    /// Version of the content dataset the world was generated from.
    pub dataset_version: DatasetVersion,
    /// Calendar used to translate [`Tick`] into local date and time.
    pub clock: WorldClock,
    /// 这一世界由哪一份内容包生成：按文档名排序的规范化 JSON 的 blake3 摘要（JOB-0095）。
    ///
    /// 目录已经把定义冻结进状态，这个摘要只是「这世界自称出自哪份包」的凭据，
    /// 供审计与重放时核对，不参与任何计算。
    pub content_hash: [u8; 32],
    /// 内容来源：[`CONTENT_ORIGIN_BUILTIN`] 或 [`CONTENT_ORIGIN_USER`]。
    pub content_origin: u8,
    /// 这个世界用的是哪一套水文校准数据（R5）：[`calibration_digest`] 的 32 字节。
    ///
    /// `seed` / `generator_version` / `dataset_version` / `content_hash` 四项之外，
    /// `docs/14:231-237` 要求参数包里还有「校准数据版本」这一项，它在本结构里原本不存在。
    /// 这里记的是 [`world_hydro::calibration::CATALOG`] 的规范化字节串的 blake3：任何一个
    /// 校准常数、单位、来源分类或出处文字改了，摘要就变，于是旧快照在 `explain` 里被拒绝，
    /// 而不是拿新常数去解释旧世界（`docs/14:237`）。
    pub calibration_digest: [u8; 32],
}

impl Default for WorldMeta {
    fn default() -> Self {
        Self {
            world_id: WorldId::from_bytes([0; 16]),
            world_seed: 0,
            name: String::new(),
            tick: Tick::ZERO,
            revision: Revision::ZERO,
            generator_version: GeneratorVersion::ZERO,
            dataset_version: DatasetVersion::ZERO,
            clock: default_clock(),
            content_hash: [0; 32],
            content_origin: CONTENT_ORIGIN_BUILTIN,
            // 默认值取**当前构建**的校准摘要，而不是全零：全零的语义是「这个世界从没说过
            // 自己用的是哪套参数」，与「用的是这一套」必须分得开，否则默认世界永远解释不了。
            calibration_digest: calibration_digest(),
        }
    }
}

/// 当前构建的校准数据摘要：`blake3(calibration::catalog_encoding())`（R5）。
///
/// 这是参数包里「校准数据版本」那一项的真身。为什么摘要算在这里而不是 `world-hydro`：
/// 那个 crate 的 `allowed_dependencies` 只有 `world-domain`，引不进 `blake3`；本 crate 已经有
/// `blake3`（快照与状态哈希都走同一条边），所以编码留在那边、哈希留在这边。
#[must_use]
pub fn calibration_digest() -> [u8; 32] {
    *blake3::hash(&world_hydro::calibration::catalog_encoding()).as_bytes()
}

/// Planets, regions and locations: everything with a place.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Physical {
    /// The planet this world slice focuses on, once the generator has placed one.
    pub primary_planet: Option<EntityId>,
    /// Regions keyed by id; iteration order equals id order.
    pub regions: BTreeMap<EntityId, Region>,
    /// Locations keyed by id; iteration order equals id order.
    pub locations: BTreeMap<EntityId, Location>,
}

/// A climate region of the primary planet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// Stable identity of the region.
    pub id: EntityId,
    /// Display name.
    pub name: String,
    /// Index into `biosphere.json`'s `climate_codes`, `0..=14` for the v1 dataset.
    pub climate_code: u8,
    /// Upper bound of food this region can host per day, in grams.
    pub food_capacity: Grams,
    /// East-west position on the world grid, in cells.
    ///
    /// `x` is the latitude band the region occupies (`0` is the equatorial band,
    /// counting poleward) and `y` is how far inland it sits (`0` coast, `1`
    /// interior, `2` highland). Together they are the only spatial information a
    /// world carries: the transport network is a Manhattan distance over them, and
    /// no two regions share a point.
    pub x: u16,
    /// North-south position on the world grid, in cells. See [`Region::x`].
    pub y: u16,
}

/// A place beings can occupy and harvest food from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// Stable identity of the location.
    pub id: EntityId,
    /// The region that contains this location.
    pub region: EntityId,
    /// Display name.
    pub name: String,
    /// Food currently available here, in grams.
    pub food_stock: Grams,
    /// Upper bound of [`Location::food_stock`], in grams.
    pub food_capacity: Grams,
    /// Grams of food regenerated per tick, before harvesting.
    pub regen_per_tick: Grams,
}

/// Species roster and standing biomass.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Ecology {
    /// Number of species recorded in [`Ecology::species`].
    pub species_count: u32,
    /// Species in insertion order; the generator owns the order and never reshuffles it.
    pub species: Vec<SpeciesRecord>,
    /// Standing biomass per species, keyed by the species entity id.
    pub biomass: BTreeMap<EntityId, Grams>,
}

/// One species entry.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SpeciesRecord {
    /// Species entity id.
    pub id: EntityId,
    /// Display name.
    pub name: String,
    /// Trophic level code assigned by the content layer (`0` producer, `1` herbivore, `2` carnivore).
    pub trophic_code: u8,
}

/// Stable identifier of a tradeable good.
///
/// The code is a small integer, not a string: `postcard` can round-trip a `u16` but a
/// `&'static str` cannot be *deserialised* into the `'static` lifetime a state field would
/// need, and a `String` per ledger row would put a heap allocation in the hot path of every
/// snapshot. The integer is therefore the persisted identity and
/// [`crate::economy::GoodSpec::code`] is the stable name — `0` is `grain`, `1` is `meal`.
///
/// Codes are append-only for the same reason state fields are: `0` and `1` keep their meaning
/// forever, new goods take new numbers.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct GoodId(u16);

impl GoodId {
    /// 谷物（code `0`）。
    pub const GRAIN: Self = Self(0);
    /// 口粮（code `1`）。
    pub const MEAL: Self = Self(1);
    /// 馒头（code `2`）。
    pub const BREAD: Self = Self(2);
    /// 面条（code `3`）。
    pub const NOODLES: Self = Self(3);
    /// 猪肉（code `4`）。
    pub const PORK: Self = Self(4);
    /// 牛肉（code `5`）。
    pub const BEEF: Self = Self(5);
    /// 羊肉（code `6`）。
    pub const MUTTON: Self = Self(6);
    /// 禽肉（code `7`）。
    pub const POULTRY: Self = Self(7);
    /// 奶（code `8`）。
    pub const MILK: Self = Self(8);
    /// 蛋（code `9`）。
    pub const EGG: Self = Self(9);
    /// 羊毛（code `10`）。
    pub const WOOL: Self = Self(10);
    /// 皮（code `11`）。
    pub const HIDE: Self = Self(11);
    /// 布（code `12`）。
    pub const CLOTH: Self = Self(12);
    /// 衣物（code `13`）。
    pub const CLOTHES: Self = Self(13);
    /// 木材（code `14`）。
    pub const TIMBER: Self = Self(14);
    /// 石料（code `15`）。
    pub const STONE: Self = Self(15);
    /// 矿石（code `16`）。
    pub const ORE: Self = Self(16);
    /// 铁（code `17`）。
    pub const IRON: Self = Self(17);
    /// 工具（code `18`）。
    pub const TOOLS: Self = Self(18);
    /// 家具（code `19`）。
    pub const FURNITURE: Self = Self(19);
    /// 蔬菜（code `20`）。
    pub const VEGETABLES: Self = Self(20);
    /// 水果（code `21`）。
    pub const FRUIT: Self = Self(21);
    /// 鱼（code `22`）。
    pub const FISH: Self = Self(22);
    /// 盐（code `23`）。
    pub const SALT: Self = Self(23);
    /// 煤（code `24`）。
    pub const COAL: Self = Self(24);
    /// 木炭（code `25`）。
    pub const CHARCOAL: Self = Self(25);

    /// Clay dug out of a riverbank or a field (JOB-0098).
    pub const CLAY: Self = Self(26);

    /// Straw and reeds for thatch (JOB-0098).
    pub const THATCH: Self = Self(27);
    /// Number of goods the kernel itself defines; every other code is either a user-defined
    /// good (code `>= BUILTIN_LIMIT`) or unknown to the kernel.
    ///
    /// JOB-0094（CAP-040）：`2` → `26`。内置货语义永不变，用户自定义的货从
    /// [`GoodId::USER_LIMIT`] 起另开一段区间，所以“内置扩充”与“用户自定义”两件事互不干扰。
    pub const COUNT: u16 = 28;

    /// First code reserved for user-defined goods (content packs, JOB-0095 起）。
    pub const USER_LIMIT: u16 = 1_000;

    /// Builds a good id from its persisted code.
    #[must_use]
    pub const fn new(code: u16) -> Self {
        Self(code)
    }

    /// The persisted code.
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }

    /// Returns `true` when [`crate::economy`] has a specification for this code.
    ///
    /// 内置货与用户货都算「已知」；内核规格表 [`crate::economy::GOODS`] 只覆盖内置那 26 条，
    /// 用户货的规格来自世界目录（JOB-0095）。
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 < Self::COUNT || self.0 >= Self::USER_LIMIT
    }

    /// Returns `true` when this code belongs to the built-in range (`0 .. COUNT`).
    #[must_use]
    pub const fn is_builtin(self) -> bool {
        self.0 < Self::COUNT
    }
}

/// Stable identifier of a transformation rule.
///
/// Persisted as an integer for the same reason as [`GoodId`]; see that type.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct RecipeId(u16);

impl RecipeId {
    /// 谷物磨成口粮（code `0`）。
    pub const MILLING: Self = Self(0);
    /// 口粮烤成馒头（code `1`）。
    pub const BAKING: Self = Self(1);
    /// 口粮制面条（code `2`）。
    pub const NOODLE_MAKING: Self = Self(2);
    /// 屠宰生猪（code `3`）。
    pub const SLAUGHTER_PIG: Self = Self(3);
    /// 屠宰牛（code `4`）。
    pub const SLAUGHTER_CATTLE: Self = Self(4);
    /// 屠宰羊（code `5`）。
    pub const SLAUGHTER_SHEEP: Self = Self(5);
    /// 屠宰家禽（code `6`）。
    pub const SLAUGHTER_POULTRY: Self = Self(6);
    /// 挤奶（code `7`）。
    pub const MILKING: Self = Self(7);
    /// 剪毛（code `8`）。
    pub const SHEARING: Self = Self(8);
    /// 织布（code `9`）。
    pub const WEAVING: Self = Self(9);
    /// 裁衣（code `10`）。
    pub const TAILORING: Self = Self(10);
    /// 炼铁（code `11`）。
    pub const SMELTING: Self = Self(11);
    /// 打铁（code `12`）。
    pub const BLACKSMITHING: Self = Self(12);
    /// 木工（code `13`）。
    pub const CARPENTRY: Self = Self(13);
    /// 捕鱼（code `14`）。
    pub const FISHING: Self = Self(14);
    /// 烧炭（code `15`）。
    pub const CHARCOAL_BURNING: Self = Self(15);

    /// Builds a recipe id from its persisted code.
    #[must_use]
    pub const fn new(code: u16) -> Self {
        Self(code)
    }

    /// The persisted code.
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }
}

/// One location's ledger for one good.
///
/// `produced_last` and `consumed_last` are the flows **since the last settlement**, not running
/// totals. Several systems write the same ledger inside one tick — agriculture adds grain,
/// production mills it, consumption eats it — and each of them *adds* to the flow it owns
/// rather than overwriting the other's. [`crate::systems::MarketSystem`] then taxes the window
/// and zeroes both flows once it has priced them, which is what makes the pair a settlement
/// window instead of a per-writer scratch value: a reporter can say "this location ate 40 g
/// since the last price tick" without diffing snapshots.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoodLedger {
    /// Grams on hand.
    pub stock: Grams,
    /// Grams produced into this ledger since the last settlement.
    pub produced_last: Grams,
    /// Grams taken out of this ledger since the last settlement.
    pub consumed_last: Grams,
    /// Last quoted price of one gram, in [`Money`] minor units.
    pub price: Money,
}

impl Default for GoodLedger {
    /// An empty ledger with no stock, no flows and no quote. The absent quote is deliberately
    /// `Money::ZERO` rather than a band member: zero means "never quoted", and
    /// [`crate::economy::next_price`] prices a never-quoted good at the outright target instead
    /// of stepping it, so the first tick a good appears it is priced correctly rather than
    /// creeping up from a floor that was never a real price.
    fn default() -> Self {
        Self {
            stock: Grams::ZERO,
            produced_last: Grams::ZERO,
            consumed_last: Grams::ZERO,
            price: Money::ZERO,
        }
    }
}

/// A place where goods are held and priced.
///
/// The map key in [`Economy::markets`] is the market's [`Market::location`], so a market is
/// exactly "the trade post of one location" and needs no id of its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Market {
    /// The location this market sits on; equal to its key in [`Economy::markets`].
    pub location: EntityId,
    /// Ledger per good held here.
    pub goods: BTreeMap<GoodId, GoodLedger>,
    /// Tax levied on trade value, in basis points of the transaction.
    pub tax_bp: BasisPoints,
    /// 这个市场是哪一刻由开设规则正式挂牌的，`None` 表示账本已经存在但还没挂牌。
    ///
    /// [`STATE_SCHEMA_VERSION`] `8` 追加（CAP-044）。在它之前，市场是"某条流量第一次落到
    /// 某个 location"的副作用：`SetGoodStock` 落库时 applier 顺手 `or_insert_with` 出一个
    /// [`Market`]，于是"有没有市场"这件事从来没有被任何规则决定过。
    ///
    /// 现在两个事实分开记：账本可以在挂牌之前就存在（粮仓先有粮），而"这是一个市场"
    /// 只由 [`crate::charter::should_charter`] 判定，经
    /// [`crate::change::Mutation::OpenMarket`] 写入。它也是幂等键：同一个地点不会再挂一次牌，
    /// 所以挂牌事件每个地点至多一条。
    pub chartered_at: Option<Tick>,
}

impl Market {
    /// Creates an empty market at `location` paying [`crate::economy::DEFAULT_TAX_BP`] tax.
    ///
    /// 建出来的市场**没有挂牌**（[`Market::chartered_at`] 是 `None`）：账本先有，制度后到。
    #[must_use]
    pub fn new(location: EntityId) -> Self {
        Self::with_tax(location, crate::economy::DEFAULT_TAX_BP)
    }

    /// Creates an empty market at `location` paying `tax_bp`.
    ///
    /// 世界自己的税率在 [`WorldState::rules`] 里（JOB-0114）：applier 用这条入口把内容包
    /// 给的税率写进新市场，而不是永远写死默认税率。
    #[must_use]
    pub fn with_tax(location: EntityId, tax_bp: BasisPoints) -> Self {
        Self {
            location,
            goods: BTreeMap::new(),
            tax_bp,
            chartered_at: None,
        }
    }
}

/// A transformation rule: grams in, grams out, some labour, some time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// Stable identity of the rule.
    pub id: RecipeId,
    /// Goods consumed per batch.
    pub inputs: Vec<(GoodId, Grams)>,
    /// The good produced per batch, and how much of it.
    pub output: (GoodId, Grams),
    /// Workers one batch occupies.
    pub labour: u32,
    /// Ticks one batch takes; [`crate::systems::production_system`] runs batches that fit in
    /// its own cadence.
    pub per_ticks: u32,
}

/// Resource flows and markets.
///
/// `schema_version` stays the first field (it was the only one), and the new fields are
/// appended, so a v2-v2 byte stream keeps its prefix.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Economy {
    /// Schema version of this section.
    pub schema_version: SchemaVersion,
    /// Every market in the world, keyed by the location it sits on.
    pub markets: BTreeMap<EntityId, Market>,
    /// The transformation rules this world runs.
    pub recipes: Vec<Recipe>,
    /// 每个人的钱包，键是 being id，值是他手头还剩下的货币。
    ///
    /// [`STATE_SCHEMA_VERSION`] `8` 追加（CAP-044）。放在 `Economy` 而不是 [`Being`] 上，
    /// 因为钱是经济侧的事实，而 [`Being`] 是生存记录：把它塞进 `Being` 会让每一条
    /// 生死/生育判定的构造点都要多填一个与判定无关的字段。
    ///
    /// 存在的键不必是活人：死亡是 [`Being::alive`]` = false`，记录不删，钱包也不删，
    /// 所以死人留下的钱在这个切片里既不流通也不继承（没有继承规则）。
    ///
    /// 钱的来源与去向只有两条，都由系统写成 [`crate::change::Mutation`]：
    /// [`crate::systems::market_system`] 把市场税金的一部分当工资发给该地居民，
    /// [`crate::systems::consumption_system`] 让买粮的人从钱包里付货款。两条都是
    /// 搬运而不是印钞，所以 `polity.treasury + Σ purses` 只会因抽税而增加。
    pub purses: BTreeMap<EntityId, Money>,
}

impl Default for Economy {
    /// Seeds [`Economy::recipes`] from [`crate::economy::default_recipes`].
    ///
    /// The recipe table is content, but there is no mutation that inserts a recipe, so the
    /// table has to arrive with the state rather than be written into it by a system. A state
    /// built by a loader that yields an empty `recipes` vector is a world with no industry, and
    /// [`crate::systems::production_system`] then produces nothing — a deliberate, silent
    /// non-failure rather than a panic.
    fn default() -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            markets: BTreeMap::new(),
            recipes: crate::economy::default_recipes(),
            purses: BTreeMap::new(),
        }
    }
}

/// The intelligent inhabitants of the world.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Society {
    /// Beings keyed by id; iteration order equals id order.
    ///
    /// # Records are never removed
    ///
    /// A being's record stays in this map for the life of the world. Death is
    /// [`Being::alive`]` = false`, never a `remove`. That is what lets the next birth id be
    /// *derived* instead of stored: the highest key in the map is the highest id ever issued,
    /// so [`crate::society::next_being_id`] can read it straight off the map. Removing a record
    /// would let its id be handed out a second time and a replay would diverge from the run it
    /// repeats.
    ///
    /// # 谁可以写 `alive`
    ///
    /// 写入口只有一条 —— [`crate::change::Mutation::SetBeingAlive`]，由 [`crate::applier`] 落地。
    /// **有四个系统会发这条变更**，各自对应一种死法，都不是越权：
    ///
    /// | 系统 | 死法 |
    /// |---|---|
    /// | [`crate::systems::needs_system`] | 饥饿 |
    /// | [`crate::systems::aging_system`] | 寿终 |
    /// | [`crate::systems::war_system`] | 战死 |
    /// | [`crate::systems::exploration_system`] | 探险 |
    ///
    /// 这段注释此前写着「needs_system 独占该写入，别的系统不得杀死 being」，那是错的：
    /// 后三处都在各自 `#[cfg(test)]` 之上，是真生产路径。要加新的死法（例如 R7a 的
    /// SEIR 病死），照这四处的样子发同一条变更即可，不需要新通道。
    pub beings: BTreeMap<EntityId, Being>,
    /// What each being is trying to do, keyed by being id.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `2`; the field is *appended*, which is why the
    /// [`Being`] record itself needed no change. A missing entry means
    /// [`BeingIntent::Idle`]: intent is an input to the systems, and "no intent submitted"
    /// is indistinguishable from "standing still", so absent and idle are the same value and
    /// the map only ever stores intents that were actually written.
    ///
    /// Only two channels may write this map: the proposal intake
    /// ([`crate::proposal::SYSTEM_PROPOSAL_INTAKE`]) and the cognition system
    /// ([`crate::systems::cognition_system::SYSTEM_ID`]). Simulation systems only read it. See
    /// [`crate::change::Mutation::SetBeingIntent`].
    ///
    /// Both writers exist because a world has to work with and without a model: the
    /// intake lands what `world-ai` proposed, and cognition fills in for every being the
    /// model did not speak for. The rule that keeps them from fighting — "whoever writes
    /// first this tick wins, and [`Society::intents_decided_at`] records that" — is
    /// enforced by both writers, not by the type of this map.
    ///
    /// # Wire format
    ///
    /// [`BeingIntent`] deliberately has no serde implementation in `world-domain` (that crate
    /// has no serializer dependency), so this field is encoded as a
    /// `BTreeMap<EntityId, u8>` of [`BeingIntent::code`] values — the *same* code the frozen
    /// 18-byte `being_action` payload uses, so intent numbers have exactly one definition.
    /// The `with` functions below do that mapping and nothing else.
    #[serde(
        serialize_with = "serialize_intents",
        deserialize_with = "deserialize_intents"
    )]
    pub intents: BTreeMap<EntityId, BeingIntent>,
    /// Factions keyed by id; iteration order equals id order.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `4`. The map is *appended* after [`Society::intents`]
    /// so the postcard layout of a world that has no factions is the old layout plus one
    /// zero-length map.
    ///
    /// Membership has no table of its own: a being's faction is a pure function of the two
    /// ids (see [`crate::society::partition_members`]), which is what keeps [`Being`]
    /// untouched. Writing this map is reserved to
    /// [`crate::change::Mutation::AddFaction`].
    pub factions: BTreeMap<EntityId, Faction>,
    /// The last tick on which a written intent was chosen for each being.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `5`. This is the *who already spoke this tick*
    /// ledger, and it is what makes two intent authors safe in one tick:
    ///
    /// * [`crate::systems::cognition_system`] decides only for a being whose entry is not
    ///   already the current tick, so a model proposal that landed earlier the same tick is
    ///   never overwritten;
    /// * an entry from an *earlier* tick does not protect anything, so a stale intent from
    ///   tick `N` is replaced on tick `N + 1` instead of living forever.
    ///
    /// Both halves are load-bearing and both have a regression test in
    /// `tests/cognition.rs`. The map is written by
    /// [`crate::change::Mutation::SetBeingIntent`] whenever that mutation lands — by either
    /// channel — so "an intent was written this tick" is one fact in one place rather than
    /// an agreement between two systems.
    ///
    /// Missing entry means "never decided" (`Tick::ZERO` is not used as a sentinel: a being
    /// decided on tick `0` must be distinguishable from one never decided).
    pub intents_decided_at: BTreeMap<EntityId, Tick>,
    /// 每个人的职业、工作地点、住所与手艺，按人 id 索引。
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `12`（JOB-0097）。和 [`Society::intents`] 同一个
    /// 做法：**不往 [`Being`] 上加字段**，而是把新事实放成一张同位表。缺席等于
    /// [`crate::labour::Role::default`]，也就是没职业、没工作地点、没住所、技能为零，
    /// 所以旧世界的表是空的，读出来就是所有人都在待业。
    ///
    /// 写这个表的只有 [`crate::systems::occupation_system`]（发工牌、派工作地点与住所）
    /// 与它自己涨手艺的那一步，通道见 [`crate::change::Mutation::SetBeingTrade`] 一族。
    pub roles: BTreeMap<EntityId, crate::labour::Role>,
    /// 每个人的年龄与寿数，按人 id 索引。
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `14`（JOB-0101）。和 [`Society::roles`] 同一个做法：
    /// 不往 [`Being`] 上加字段，而是放一张同位表。缺席等于没登记过年龄，读出来是
    /// [`crate::aging::Life::default`]（零岁、寿数取上限），而「算不算育龄、能不能上工」
    /// 对缺席的人是按成年人算的，免得一开局谁都不能生育。
    ///
    /// 写这个表的只有 [`crate::systems::aging_system`]，通道见
    /// [`crate::change::Mutation::SetBeingLife`]。
    pub lives: BTreeMap<EntityId, crate::aging::Life>,
}

impl Society {
    /// Returns the intent of `id`, defaulting to [`BeingIntent::Idle`] when none was written.
    ///
    /// Systems must go through this accessor rather than the map directly, so that "no
    /// intent" and "explicitly idle" can never diverge in behaviour.
    #[must_use]
    pub fn intent_of(&self, id: EntityId) -> BeingIntent {
        self.intents.get(&id).copied().unwrap_or(BeingIntent::Idle)
    }

    /// Returns the tick on which `id`'s current intent was chosen, or `None` if never.
    ///
    /// [`crate::systems::cognition_system`] compares this against the tick it is running
    /// for: equal means "somebody already decided for this being this tick", so it must not
    /// decide again. See [`Society::intents_decided_at`].
    #[must_use]
    pub fn intent_decided_at(&self, id: EntityId) -> Option<Tick> {
        self.intents_decided_at.get(&id).copied()
    }
}

/// Serializes [`Society::intents`] as a map of raw intent codes.
fn serialize_intents<S: serde::Serializer>(
    intents: &BTreeMap<EntityId, BeingIntent>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let codes: BTreeMap<EntityId, u8> = intents
        .iter()
        .map(|(id, intent)| (*id, intent.code()))
        .collect();
    Serialize::serialize(&codes, serializer)
}

/// Deserializes [`Society::intents`] from raw intent codes, rejecting unregistered ones.
fn deserialize_intents<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<EntityId, BeingIntent>, D::Error> {
    use serde::de::Error as _;

    let codes = BTreeMap::<EntityId, u8>::deserialize(deserializer)?;
    codes
        .into_iter()
        .map(|(id, code)| {
            BeingIntent::from_code(code)
                .map(|intent| (id, intent))
                .ok_or_else(|| D::Error::custom(format!("unknown being intent code {code}")))
        })
        .collect()
}

/// One being: the unit a player can talk to and a system can starve.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Being {
    /// Stable identity of the being.
    pub id: EntityId,
    /// Display name.
    pub name: String,
    /// The location the being currently occupies.
    pub location: EntityId,
    /// Hunger in basis points, `0` fed … `10_000` starving.
    pub hunger: BasisPoints,
    /// Energy in basis points, `0` exhausted … `10_000` rested.
    pub energy: BasisPoints,
    /// Whether the being is still alive; dead beings are kept for history.
    pub alive: bool,
}

/// Settlements, culture and technology.
///
/// Minimal in this slice; later jobs append fields (never reorder them).
///
/// Added in [`STATE_SCHEMA_VERSION`] `4`: the section stopped being "just a version" and
/// gained the three facts this batch makes load-bearing. Field order *is* postcard order, so
/// the new fields are appended after `schema_version` and never reordered.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Civilization {
    /// Schema version of this section.
    pub schema_version: SchemaVersion,
    /// The stage the civilization has reached; only ever moves forward.
    ///
    /// See [`crate::society::CivilizationStage`] and
    /// [`crate::change::Mutation::SetCivilizationStage`].
    pub stage: CivilizationStage,
    /// The tick the current `stage` was entered at.
    pub stage_since: Tick,
    /// Every technology the world has discovered.
    ///
    /// A [`BTreeSet`], not a list: "is it known" is the only question anyone asks, and
    /// duplicate or reordered entries would make the state hash unstable. The set is
    /// prefix-closed over [`TechNode::ALL`] by construction — the applier rejects a jump.
    pub discovered: BTreeSet<TechNode>,
}

impl Default for Civilization {
    fn default() -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            stage: CivilizationStage::Band,
            stage_since: Tick::ZERO,
            discovered: BTreeSet::new(),
        }
    }
}

/// Factions, offices and authority.
///
/// `schema_version` stays first; later jobs append fields (never reorder them).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Polity {
    /// Schema version of this section.
    pub schema_version: SchemaVersion,
    /// Money the authority has collected and not yet spent.
    ///
    /// Filled by [`crate::systems::market_system`] out of the tax it levies on trade value;
    /// 从 CAP-044 起它也不再是只进不出：同一个系统会把税金的一部分作为工资发还给市场所在
    /// 地的居民（进 [`Economy::purses`]），买粮的人再把货款付回这里。
    ///
    /// 所以国库不再是唯一持有货币的地方，但仍是唯一的公共账户：一笔买卖在这个切片里是
    /// "粮换钱"，买方付货款、市场按成交额抽税，两者都记在这里。
    pub treasury: Money,
}

impl Default for Polity {
    fn default() -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            treasury: Money::ZERO,
        }
    }
}

/// Committed events and the next sequence number.
///
/// Events are append-only facts: nothing may rewrite or remove an entry, and the only
/// supported way to add one is [`crate::change::Mutation::AppendEvent`] through
/// [`crate::applier::apply`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Narrative {
    /// Committed events in ascending [`EventSequence`] order.
    pub events: Vec<EventEnvelope>,
    /// Sequence number the next appended event will receive.
    pub next_sequence: EventSequence,
    /// One mind per being: memories, mood and goal.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `5`, appended after [`Narrative::next_sequence`].
    /// Keyed by being id, so iteration order is id order like every other entity map here.
    ///
    /// The invariant is `minds.keys()` `⊆` [`Society::beings`]`.keys(): a mind is created
    /// for a being that exists and is never removed, because death is
    /// [`Being::alive`]` = false`, not a deletion. See [`crate::cognition::Mind`] for why
    /// a dead being keeps its memories.
    pub minds: BTreeMap<EntityId, Mind>,
    /// Fate anchors filed per tick, in authoring order.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `5`, appended after [`Narrative::minds`]. An anchor
    /// is a story-level fact about a being ("this is where its story turns"), and it is
    /// stored on the tick it applies to so
    /// [`crate::cognition::decide_intent`] can find it with one lookup instead of scanning
    /// every anchor ever filed.
    ///
    /// The inner [`Vec`] preserves authoring order and is deliberately **not** sorted:
    /// when two anchors for one being share a tick the first one written wins, which makes
    /// the outcome depend on the author's order rather than on an id. Reading never mutates
    /// this map; there is no mutation that appends to it yet (the fate engine will own
    /// that write).
    pub anchors: BTreeMap<Tick, Vec<FateAnchor>>,
    /// Sequence of the last event moved out of [`Narrative::events`] into the archive.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `7` (JOB-0073), appended after
    /// [`Narrative::anchors`] so the postcard layout stays append-only.
    ///
    /// The boundary exists because the live log must not grow forever and durable events
    /// must not be thrown away (OPEN-25): the oldest durable prefix is written to
    /// `<world>/narrative-archive.bin` and this field records how far it got. Two rules
    /// make it readable without consulting the file:
    ///
    /// * **The boundary only moves forward.** Nothing ever puts an event back into the live
    ///   log, so `archived_through` is monotonic for the life of a world.
    /// * **The sentinel is `EventSequence::FIRST` with a zero digest.** Sequence `0` is the
    ///   world's first event (`evt_0`), so a bare `FIRST` cannot mean "event 0 was
    ///   archived"; the pair is what distinguishes the two cases. When
    ///   [`Narrative::archive_digest`] is all zero, nothing has been archived and this
    ///   field is ignored. When the digest is non-zero, this field is the last archived
    ///   sequence — which *may* legitimately be `0`, meaning "the very first event".
    pub archived_through: EventSequence,
    /// The chain digest of every archived event, or all zero when nothing is archived.
    ///
    /// Added in [`STATE_SCHEMA_VERSION`] `7` (JOB-0073), after
    /// [`Narrative::archived_through`]. It is
    /// `blake3(digest[i-1] || record[i])` folded over the archive in sequence order
    /// ([`world_store::archive::chain_step`]), so it commits to every archived byte without
    /// storing them. A non-zero value always describes the archived prefix and nothing
    /// else: replay recomputes the chain from the file and refuses a mismatch rather than
    /// skipping the check.
    pub archive_digest: [u8; 32],
}

impl Default for Narrative {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            next_sequence: EventSequence::FIRST,
            minds: BTreeMap::new(),
            anchors: BTreeMap::new(),
            archived_through: EventSequence::FIRST,
            archive_digest: [0u8; 32],
        }
    }
}

/// Kernel bookkeeping that is not world content.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemState {
    /// Last tick each system actually ran, keyed by the raw [`SystemId`] value.
    pub last_run: BTreeMap<u16, Tick>,
}

impl SystemState {
    /// Returns the last tick `system` ran, or `None` when it never ran.
    #[must_use]
    pub fn last_run(&self, system: SystemId) -> Option<Tick> {
        self.last_run.get(&system.get()).copied()
    }

    /// Records that `system` ran at `tick`.
    ///
    /// Recording an earlier tick than the stored one is ignored: the bookkeeping must
    /// never move backwards, even if a driver applies changes out of order.
    pub fn record_run(&mut self, system: SystemId, tick: Tick) {
        let entry = self.last_run.entry(system.get()).or_insert(tick);
        if tick > *entry {
            *entry = tick;
        }
    }
}

/// 这一世界的水文状态：10 km² 流域的逐格土壤水（R4）。
///
/// # 为什么自成一个段，而不是塞进 [`Physical`]
///
/// [`Physical`] 装的是「哪儿有海、哪儿是山」这类**一次性生成**的事实；水文是**每天都会被
/// 重算一遍**的那一半。分开的第二个理由是可读性：一眼能分清「地形」与「水账」，
/// 而不必在一份 `locations` 里找哪个字段是今天下的雨。
///
/// [`world_domain::StateLens::Physical`] 的定义原文就是「Climate, terrain, geology,
/// hydrology」，所以这一段的读写**仍声明为 `Physical`**，不新增 lens。
///
/// # 哪些进状态，哪些留在代码里
///
/// 进状态的判据是「重放时必须读回来，或换一个世界就可能不同」：
///
/// * 网格形状与每格边长 —— 读回时要能自证「这 1,000 格是哪个网格写的」；
/// * 土壤桶容量 —— 换个流域就是换一个容量；
/// * 产流系数 —— 本 crate 唯一有实测出处的系数，跟着世界走才说得清用的是哪一个；
/// * 逐格含水量 —— 每天都变，且是重放的起点。
///
/// 留在代码里的是**能重算出来的**与**算法本身**：子流域切法
/// （[`world_hydro::CellIndex::subcatchment`] 是纯函数）、蒸散目标与暴雨情景（那是输入
/// 而不是状态）、Manning 河道几何（不随 tick 变，且现在还没有河道实体）。
///
/// # 字段顺序就是 postcard 编码顺序
///
/// 与 [`WorldState`] 同一条规矩：只能追加，不能重排。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Hydro {
    /// 网格列数。
    pub columns: u16,
    /// 网格行数。
    pub rows: u16,
    /// 每格边长，米。
    pub cell_side_m: u32,
    /// 产流系数，百万分之一（0.735 = 735,000）。
    ///
    /// 这是本仓唯一有实测出处的系数（EnviDat `10.16904/envidat.380`，
    /// Alptal/Erlenbach 1978–2025 共 48 个水文年的年径流系数中位数）。它跟着世界走
    /// 而不是写死在系统里，理由与 JOB-0114 把规则收进 `rules` 相同：换个流域就是换个
    /// 系数，而快照必须能说清自己用的是哪一个。**年尺度系数外推到一场暴雨是外推，
    /// 不是实测**，细则见 `crates/world-hydro/CALIBRATION.md`。
    pub runoff_ppm: i64,
    /// 流域本体：土壤桶容量与逐格含水量（微米），见 [`world_hydro::Basin`]。
    pub basin: world_hydro::Basin,
}

impl Default for Hydro {
    /// 设计默认值：20 × 50 格、每格 100 m、容量 150 mm、初始 60 mm、系数 0.735。
    ///
    /// 全部取自 [`world_hydro::calibration`]，这里一个数都不重抄：那些常数的
    /// 来源分类（实测 / 设计默认 / 本仓选择）在 `CALIBRATION.md` 里有逐条登记，
    /// 在 `world-sim` 里再写一遍就是给同一个数开第二个权威来源。
    fn default() -> Self {
        use world_hydro::calibration::{ALPTAL_RUNOFF_PPM, CELL_SIDE_M, GRID_COLUMNS, GRID_ROWS};

        Self {
            columns: GRID_COLUMNS as u16,
            rows: GRID_ROWS as u16,
            cell_side_m: CELL_SIDE_M as u32,
            runoff_ppm: ALPTAL_RUNOFF_PPM,
            basin: world_hydro::Basin::default(),
        }
    }
}

impl Hydro {
    /// 网格声明的格数（列 × 行）。
    #[must_use]
    pub fn cell_count(&self) -> u32 {
        u32::from(self.columns) * u32::from(self.rows)
    }

    /// 网格声明与逐格读数是否自洽：格数对得上、容量对得上。
    ///
    /// 读回一份快照之后应当成立。不成立就说明这份字节不是按当前布局写的，
    /// 调用方应当拒绝它，而不是截断或补零把错误藏起来。
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        self.basin.soils().len() == self.cell_count() as usize
    }

    /// 某一格的行主序下标对应的坐标，越界返回 `None`。
    #[must_use]
    pub fn cell_index(&self, cell: u32) -> Option<world_hydro::basin::CellIndex> {
        if cell >= self.cell_count() {
            return None;
        }
        world_hydro::basin::CellIndex::from_linear(cell as usize).ok()
    }

    /// 某一格的土壤含水量（微米），越界返回 `None`。
    #[must_use]
    pub fn soil(&self, cell: u32) -> Option<world_domain::units::Micrometres> {
        let index = self.cell_index(cell)?;
        self.basin.soil(index).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`STATE_SCHEMA_VERSION`] is derived, not spelled out — this test is what keeps the
    /// derivation honest, by failing if a future edit reintroduces a literal on one side only.
    #[test]
    fn the_state_layout_version_is_the_domain_schema_version() {
        assert_eq!(STATE_SCHEMA_VERSION, SchemaVersion::CURRENT.get());
        assert_eq!(
            MIN_SUPPORTED_STATE_SCHEMA_VERSION,
            SchemaVersion::CURRENT.get()
        );
        assert!(state_schema_supported(SchemaVersion::CURRENT.get()));
    }

    /// A v1 payload must stay rejected: `postcard` is positional, so reading v2 bytes as v1
    /// (or the other way round) shifts every later section instead of failing.
    #[test]
    fn an_older_layout_version_is_refused() {
        for version in [0, 1] {
            assert!(
                !state_schema_supported(version),
                "layout version {version} must be refused"
            );
        }
        assert!(!state_schema_supported(STATE_SCHEMA_VERSION + 1));
    }

    /// R5a：`calibration_digest` 是参数包第五项的真身，必须满足三件事。
    ///
    /// 1. 与当前构建的 `world-hydro` 校准表逐位对应：同一个构建算两次一样；
    /// 2. 换一套参数（这里用测试表模拟「改了一个常数」）摘要就不同——这是
    ///    `docs/14:237` 的「参数包变更会让回放拒绝」在状态这一侧的证据；
    /// 3. 默认世界的摘要就是当前构建的摘要，不是全零：全零的语义是「没说过用哪套参数」，
    ///    与「用的是这一套」必须分得开。
    #[test]
    fn 校准摘要随参数包变化且默认值取当前构建() {
        let current = calibration_digest();
        assert_eq!(current, calibration_digest(), "同一构建必须可复算");
        assert_ne!(current, [0u8; 32], "默认摘要不能是全零");
        assert_eq!(WorldMeta::default().calibration_digest, current);

        // 改一个常数（模拟另一个构建的参数包）：编码不同，因此摘要不同。
        let mut changed: Vec<world_hydro::calibration::ConstantNote> =
            world_hydro::calibration::CATALOG.to_vec();
        changed[0].value += 1;
        let changed_digest =
            *blake3::hash(&world_hydro::calibration::encode_catalog(&changed)).as_bytes();
        assert_ne!(
            changed_digest, current,
            "改一个校准常数必须换一个摘要，否则它就是假门禁"
        );
        // 证据行：本批 verification §3 第 1 条引用的就是这一对值。
        println!(
            "EVIDENCE digest_current={} digest_GRID_COLUMNS_+1={}",
            blake3::Hash::from(current).to_hex(),
            blake3::Hash::from(changed_digest).to_hex()
        );
    }

    /// The default economy arrives with the slice's recipe table, because no mutation can
    /// insert a recipe; an empty table would silently disable industry.
    #[test]
    fn the_default_economy_carries_the_recipe_table() {
        let economy = Economy::default();
        assert_eq!(economy.schema_version, SchemaVersion::CURRENT);
        assert_eq!(economy.recipes, crate::economy::default_recipes());
        assert!(!economy.recipes.is_empty());
        assert!(economy.markets.is_empty());
        assert_eq!(Polity::default().treasury, Money::ZERO);
    }

    /// Goods and recipes are persisted as bare integers, so the codec must treat them as such.
    #[test]
    fn good_and_recipe_ids_round_trip_as_their_codes() {
        assert_eq!(GoodId::new(1), GoodId::MEAL);
        assert_eq!(GoodId::MEAL.code(), 1);
        assert!(GoodId::GRAIN.is_known());
        assert!(!GoodId::new(GoodId::COUNT).is_known());
        assert_eq!(RecipeId::new(0), RecipeId::MILLING);
    }
}

/// 世界上到底有哪些货，价格带、营养与保质期各是多少（JOB-0095）。
///
/// 目录是**世界的一部分**：创建世界时把用到的定义编译进来，此后冻结。内核里
/// [`crate::economy::GOODS`] 只剩「内置包的默认值」这一个身份，系统一律读目录，
/// 所以用户自定义的货同样能被报价、被吃、会腐坏。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Catalog {
    /// 全部货的定义，按 code 升序（内置包天然有序，用户包解析时也排序）。
    pub goods: Vec<GoodDef>,
    /// 全部作品（房子与载具）的定义，按 id 升序（JOB-0096）。
    pub works: Vec<WorkDef>,
    /// 全部作物的定义，按 id 升序（JOB-0102）。
    pub crops: Vec<CropDef>,
    /// 全部家畜品种的定义，按 id 升序（JOB-0103）。
    pub breeds: Vec<BreedDef>,
}

impl Catalog {
    /// 内置包的目录，从 [`crate::economy::GOODS`] 抄一份带名字的副本。
    #[must_use]
    pub fn builtin() -> Self {
        Self {
            goods: crate::economy::GOODS
                .iter()
                .map(GoodDef::from_spec)
                .collect(),
            works: crate::material::WORKS
                .iter()
                .map(WorkDef::from_spec)
                .collect(),
            crops: crate::material::CROPS
                .iter()
                .map(CropDef::from_spec)
                .collect(),
            breeds: crate::material::BREEDS
                .iter()
                .map(BreedDef::from_spec)
                .collect(),
        }
    }

    /// 按 code 找一条货的定义。
    #[must_use]
    pub fn good(&self, id: GoodId) -> Option<&GoodDef> {
        self.goods.iter().find(|def| def.id == id)
    }

    /// 按 id 找一条作品的定义（JOB-0096）。
    #[must_use]
    pub fn work(&self, id: u16) -> Option<&WorkDef> {
        self.works.iter().find(|def| def.id == id)
    }

    /// 按 id 找一条作物的定义（JOB-0102）。
    #[must_use]
    pub fn crop(&self, id: u16) -> Option<&CropDef> {
        self.crops.iter().find(|def| def.id == id)
    }

    /// 按 id 找一条家畜品种的定义（JOB-0103）。
    #[must_use]
    pub fn breed(&self, id: u16) -> Option<&BreedDef> {
        self.breeds.iter().find(|def| def.id == id)
    }
}

/// 一种货在这个世界里的定义。与 [`crate::economy::GoodSpec`] 的区别只有所有权：
/// 规格表是编译期常量（`&'static str`），目录里的名字是运行期的 `String`。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GoodDef {
    /// 持久身份。
    pub id: GoodId,
    /// 稳定代码名，报告与日志用，永不反解析。
    pub code: String,
    /// 中文名，界面直接显示。
    pub name_zh: String,
    /// 分类：`raw` 原料 / `food` 食物 / `material` 材料 / `good` 成品。
    pub category: String,
    /// 库存正好在 [`Self::target_stock`] 时一克的价格。
    pub base: Money,
    /// 价格带下沿。
    pub min: Money,
    /// 价格带上沿。
    pub max: Money,
    /// 价格曲线的支点库存，单位克。
    pub target_stock: Grams,
    /// 一克抵多少饥饿，基点；`0` 表示不能吃。
    pub nutrition_bp: BasisPoints,
    /// 保质期，天；`0` 表示不腐坏。
    pub perish_ticks: u32,
    /// 一个库存单位折合多少公斤真实质量；`0` 表示按「份」计（JOB-0098）。
    pub mass_kg_per_unit: u32,
}

impl GoodDef {
    /// 从编译期规格抄一份目录条目。
    #[must_use]
    pub fn from_spec(spec: &crate::economy::GoodSpec) -> Self {
        Self {
            id: spec.id,
            code: spec.code.to_owned(),
            name_zh: spec.name_zh.to_owned(),
            category: spec.category.to_owned(),
            base: spec.base,
            min: spec.min,
            max: spec.max,
            target_stock: spec.target_stock,
            nutrition_bp: spec.nutrition_bp,
            perish_ticks: spec.perish_ticks,
            mass_kg_per_unit: spec.mass_kg_per_unit,
        }
    }
}

/// 一件作品（房子或载具）在这个世界里的定义（JOB-0096）。
///
/// 与 [`crate::material::WorkSpec`] 的关系同货：规格表是编译期常量，目录里的名字是
/// 运行期 `String`。建造要用的材料不在这里——材料属于内容包，施工系统（JOB-0097）
/// 从包的表里读，状态只需要知道这件作品是什么、要多少工、多大容量。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WorkDef {
    /// 作品 id，`WorksCatalog` 里的号。
    pub id: u16,
    /// 稳定代码名，报告与日志用。
    pub code: String,
    /// 作品类型：`building` 或 `vehicle`。
    pub kind: String,
    /// 中文名，界面直接显示。
    pub name_zh: String,
    /// 需要多少工（人·日）才能落成。
    pub labour: u32,
    /// 满工之后还要几个 tick 才落成，表示施工的节奏下限。
    pub build_ticks: u32,
    /// 容量。单位由作品类型解释：房子是能住几人，粮仓是能存多少克，载具是能载多少克。
    pub capacity: u32,
    /// 建造材料：每种货要多少克。
    pub materials: Vec<(GoodId, Grams)>,
}

impl WorkDef {
    /// 从编译期规格抄一份目录条目。
    #[must_use]
    pub fn from_spec(spec: &crate::material::WorkSpec) -> Self {
        Self {
            id: spec.id,
            code: spec.code.to_owned(),
            kind: spec.kind.to_owned(),
            name_zh: spec.name_zh.to_owned(),
            labour: spec.labour,
            build_ticks: spec.build_ticks,
            capacity: spec.capacity,
            materials: spec
                .materials
                .iter()
                .map(|&(good, grams)| (GoodId::new(good), Grams::new(grams)))
                .collect(),
        }
    }
}

/// 一种作物在这个世界里的定义（JOB-0102）。与 [`crate::material::CropSpec`] 的区别只有
/// 所有权：规格是编译期常量（`&'static str`、`&'static [u8]`），目录里的是运行期容器。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CropDef {
    /// 作物 id，`crops.json` 里的号。
    pub id: u16,
    /// 稳定代码名。
    pub code: String,
    /// 中文名，界面直接显示。
    pub name_zh: String,
    /// 能长的气候，`Region::climate_code` 的下标。
    pub climates: Vec<u8>,
    /// 从播种到收割的 tick 数。
    pub grow_ticks: u32,
    /// 收成是什么货。
    pub harvest: GoodId,
    /// 一季收多少克（满额面积）。
    pub harvest_grams: Grams,
    /// 播种要耗的种子，每种多少克。
    pub seed: Vec<(GoodId, Grams)>,
    /// 这种作物要多少水，千分之一。
    pub water_bp: i32,
}

impl CropDef {
    /// 从编译期规格抄一份目录条目。
    #[must_use]
    pub fn from_spec(spec: &crate::material::CropSpec) -> Self {
        Self {
            id: spec.id,
            code: spec.code.to_owned(),
            name_zh: spec.name_zh.to_owned(),
            climates: spec.climates.to_vec(),
            grow_ticks: spec.grow_ticks,
            harvest: GoodId::new(spec.harvest_good),
            harvest_grams: Grams::new(spec.harvest_grams),
            seed: spec
                .seed
                .iter()
                .map(|&(good, grams)| (GoodId::new(good), Grams::new(grams)))
                .collect(),
            water_bp: spec.water_bp,
        }
    }

    /// 这种作物在某个气候里长不长。
    #[must_use]
    pub fn grows_in(&self, climate_code: u8) -> bool {
        self.climates.contains(&climate_code)
    }
}

/// 一个家畜品种在这个世界里的定义（JOB-0103）。与 [`crate::material::BreedSpec`] 的区别
/// 只有所有权：规格是编译期常量，目录里的是运行期容器。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BreedDef {
    /// 品种 id，`breeds.json` 里的号。
    pub id: u16,
    /// 稳定代码名。
    pub code: String,
    /// 中文名，界面直接显示。
    pub name_zh: String,
    /// 一头一天吃掉的饲料。
    pub feed: Vec<(GoodId, Grams)>,
    /// 宰一头能出什么。
    pub yields: Vec<(GoodId, Grams)>,
    /// 一头一天能挤出、剪下、捡起什么。
    pub daily_yields: Vec<(GoodId, Grams)>,
    /// 多少天成年。
    pub mature_ticks: u32,
    /// 多少天寿终。
    pub lifespan_ticks: u32,
    /// 一天里增一头的概率，万分之一。
    pub offspring_bp: i32,
}

impl BreedDef {
    /// 从编译期规格抄一份目录条目。
    #[must_use]
    pub fn from_spec(spec: &crate::material::BreedSpec) -> Self {
        Self {
            id: spec.id,
            code: spec.code.to_owned(),
            name_zh: spec.name_zh.to_owned(),
            feed: spec
                .feed
                .iter()
                .map(|&(good, grams)| (GoodId::new(good), Grams::new(grams)))
                .collect(),
            yields: spec
                .yields
                .iter()
                .map(|&(good, grams)| (GoodId::new(good), Grams::new(grams)))
                .collect(),
            daily_yields: spec
                .daily_yields
                .iter()
                .map(|&(good, grams)| (GoodId::new(good), Grams::new(grams)))
                .collect(),
            mature_ticks: spec.mature_ticks,
            lifespan_ticks: spec.lifespan_ticks,
            offspring_bp: spec.offspring_bp,
        }
    }
}

/// 物质层（JOB-0095 起逐段填）：目录已经在了，地块、建筑、载具、畜群、田赋等
/// 由 JOB-0096~0098 追加，所以这个结构只准在末尾追加字段。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Material {
    /// 这一世界的货目录。
    pub catalog: Catalog,
    /// 地块，按 id 升序（JOB-0096）。
    pub parcels: BTreeMap<EntityId, crate::material::Parcel>,
    /// 建筑，按 id 升序（JOB-0096）。
    pub structures: BTreeMap<EntityId, crate::material::Structure>,
    /// 田块，按 id 升序（JOB-0102）。
    pub fields: BTreeMap<EntityId, crate::material::Field>,
    /// 畜群，按 id 升序（JOB-0103）。
    pub herds: BTreeMap<EntityId, crate::material::Herd>,
    /// 矿脉，按 id 升序（JOB-0104）。
    pub deposits: BTreeMap<EntityId, crate::material::Deposit>,
    /// 载具，按 id 升序（JOB-0104）。
    pub vehicles: BTreeMap<EntityId, crate::material::Vehicle>,
}

impl Default for Material {
    /// 默认物质层带**内置目录**，不是空目录：单元测试与 `WorldState::default()` 建出来的世界
    /// 要能直接报价、进食、腐坏，否则每个测试都得先手动装目录。
    fn default() -> Self {
        Self::with_builtin_catalog()
    }
}

impl Material {
    /// 用内置目录开一个物质层。
    #[must_use]
    pub fn with_builtin_catalog() -> Self {
        Self {
            catalog: Catalog::builtin(),
            parcels: BTreeMap::new(),
            structures: BTreeMap::new(),
            fields: BTreeMap::new(),
            herds: BTreeMap::new(),
            deposits: BTreeMap::new(),
            vehicles: BTreeMap::new(),
        }
    }

    /// 一个地点里的地块，按 id 升序。
    #[must_use]
    pub fn parcels_at(&self, location: EntityId) -> Vec<&crate::material::Parcel> {
        self.parcels
            .values()
            .filter(|parcel| parcel.location == location)
            .collect()
    }

    /// 一个地点里已经落成的建筑。
    #[must_use]
    pub fn structures_at(&self, location: EntityId) -> Vec<&crate::material::Structure> {
        self.structures
            .values()
            .filter(|structure| structure.location == location)
            .collect()
    }

    /// 一个地点里的田块，按 id 升序（JOB-0102）。
    #[must_use]
    pub fn fields_at(&self, location: EntityId) -> Vec<&crate::material::Field> {
        self.fields
            .values()
            .filter(|field| field.location == location)
            .collect()
    }

    /// 一个地点里的畜群，按 id 升序（JOB-0103）。
    #[must_use]
    pub fn herds_at(&self, location: EntityId) -> Vec<&crate::material::Herd> {
        self.herds
            .values()
            .filter(|herd| herd.location == location)
            .collect()
    }

    /// 一个地点里的矿脉，按 id 升序（JOB-0104）。
    #[must_use]
    pub fn deposits_at(&self, location: EntityId) -> Vec<&crate::material::Deposit> {
        self.deposits
            .values()
            .filter(|deposit| deposit.location == location)
            .collect()
    }

    /// 一个地点里的载具，按 id 升序（JOB-0104）。
    #[must_use]
    pub fn vehicles_at(&self, location: EntityId) -> Vec<&crate::material::Vehicle> {
        self.vehicles
            .values()
            .filter(|vehicle| vehicle.location == location)
            .collect()
    }
}
