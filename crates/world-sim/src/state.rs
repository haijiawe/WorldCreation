//! 权威世界状态的 13 个字段（9 个基础分区 + `material` + `rules` + `world_ruleset` + `hydro`）。
//!
//! [`WorldState`] 是 `world-sim` 推进的那一个被拥有的值。它刻意保持为纯数据：
//! 每个分区都是 `Serialize + Deserialize + Clone + Debug + PartialEq + Eq`，
//! 所以冻结的快照编解码器（postcard，按这些字段的声明顺序编码）能对它做
//! 往返编解码，[`crate::projection::state_hash`] 能对它取指纹。
//!
//! 本模块遵守的规则：
//!
//! * **字段只增不改。** 新字段加在结构体末尾；重排或改名会改变 postcard 布局，
//!   从而破坏重放与快照兼容性。这是不可逆边界（见 `docs/10-performance-budgets-and-transport.md`）。
//! * **确定性容器。** 每个实体集合都是按 [`EntityId`] 索引的 [`BTreeMap`]
//!   （系统记账则按 `u16`），所以迭代与序列化顺序永不依赖哈希。
//! * **只用整数单位。** 数值使用 `world-domain` 的新类型（newtype）
//!   [`world_domain::Grams`]、[`world_domain::BasisPoints`]、[`world_domain::Money`] 与
//!   [`world_domain::CentiCelsius`]；状态里不出现 `f64`。
//!
//! ## 气候代码
//!
//! [`Region::climate_code`] 是 `assets/content/rules/biosphere.json` 里
//! `climate_codes` 数组的下标，按文件顺序：
//!
//! `0` `tropical_rainforest`、`1` `tropical_monsoon`、`2` `tropical_savanna`、
//! `3` `desert_hot`、`4` `desert_cold`、`5` `steppe`、`6` `mediterranean`、
//! `7` `humid_subtropical`、`8` `oceanic`、`9` `continental_humid`、
//! `10` `continental_dry`、`11` `subarctic`、`12` `tundra`、`13` `ice_cap`、
//! `14` `highland`。
//!
//! 该数字存成 `u8` 而不是枚举，这样以后新增气候代码就是纯追加；拿加载的规则校验这个值、
//! 并把它翻译成生物群系，是内容层（`app-api`）的职责，不是内核的。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use world_domain::{
    BasisPoints, BeingIntent, DatasetVersion, EntityId, EventEnvelope, EventSequence,
    GeneratorVersion, Grams, Money, Revision, SchemaVersion, SystemId, Tick, WorldClock, WorldId,
};

use crate::cognition::{FateAnchor, Mind};
use crate::society::{CivilizationStage, Faction, TechNode};

/// [`WorldState`] 布局的版本号，由 postcard 快照编解码器冻结。
///
/// # 为什么是 `2` 而不是 `1`
///
/// [`Being`] 记录没有变：它今天拥有的每个字段都与第 1 批出厂时逐字段相同，
/// 工作区里二十二处字面量构造点仍能原样编译。变的是*包含它的状态的布局*：
/// [`Society`] 新增了 [`Society::intents`]，所以整个 [`WorldState`] 的 postcard
/// 字节流与 v1 流不同，即便两个版本对一个 being **是什么**的看法一致。
///
/// JOB-0008 因同样原因再次改变布局：[`Society`] 新增 [`Society::factions`]，
/// [`Civilization`] 新增 [`Civilization::stage`]、
/// [`Civilization::stage_since`] 与 [`Civilization::discovered`]。[`Being`] 仍未改动，
/// 而这个常量的值仍跟随 [`world_domain::SchemaVersion::CURRENT`]：
/// 从 `3` 到 `4` 的抬升属于那个常量，不属于这个。
///
/// JOB-0009 第三次改变它：[`Narrative`] 新增 [`Narrative::minds`] 与
/// [`Narrative::anchors`]，[`Society`] 新增 [`Society::intents_decided_at`]。同样地
/// [`Being`] 未被动过——being 的*头脑*现在进了状态，它的*记录*没有。
///
/// `postcard` 是没有字段标签的位置式格式：把 v1 载荷按 v2 读不会干净地失败，而是错位——
/// `civilization.schema_version` 的字节会被当作 intents 映射的长度前缀消费掉，其后的一切
/// 都会被误读。因此 v1 快照必须被**拒绝**，绝不尽力而为地解码：
/// [`state_schema_supported`] 是加载器在把载荷交给编解码器之前必须查询的谓词，
/// 它对 `1` 返回 `false`。
///
/// # 这个常量的范围
///
/// 内核拥有状态布局的*含义*，所以常量放在这里。守住保存容器
/// （world-store 的 `SUPPORTED_SCHEMA_VERSIONS`）是 store 的职责；本模块记录需求并提供
/// 谓词，但无法在一个它并不拥有的 crate 里强制执行。
///
/// # 数字只有一个家
///
/// 该值是*派生*自 [`world_domain::SchemaVersion::CURRENT`]，而不是再写一遍。写进每个分区的
/// 内容戳与加载器比对所用的布局版本描述的是同一个事实——一份保存的 [`WorldState`] 的字节——
/// 所以第二个字面量就是第二个会忘记同步改动的地方。布局变化（在本模块任意位置追加字段）
/// 因此必须抬升 `SchemaVersion::CURRENT`，绝不要动这个常量。
pub const STATE_SCHEMA_VERSION: u32 = world_domain::SchemaVersion::CURRENT.get();

/// 本内核仍能读取的最旧 [`WorldState`] 布局。
///
/// 等于 [`STATE_SCHEMA_VERSION`]：intents 映射改变了布局，因此没有兼容的旧版本。
/// v1 快照是被拒绝而不是迁移，因为迁移反正得为每个 being 虚构 intents（默认是
/// [`BeingIntent::Idle`]，它正好就是缺失映射的含义，但*决定*这一点是 store 必须显式做出的
/// 内容决定，不是解码器可以猜的东西）。
pub const MIN_SUPPORTED_STATE_SCHEMA_VERSION: u32 = STATE_SCHEMA_VERSION;

/// 当声明为 `version` 的快照可以作为 [`WorldState`] 解码时返回 `true`。
///
/// v1 为 `false`：见 [`STATE_SCHEMA_VERSION`]，了解为何用 v2 布局读 v1 字节会静默损坏
/// 后续分区而不是失败。
#[must_use]
pub const fn state_schema_supported(version: u32) -> bool {
    version >= MIN_SUPPORTED_STATE_SCHEMA_VERSION && version <= STATE_SCHEMA_VERSION
}

/// 世界由内置内容包生成（`assets/content`，编译进二进制）。
pub const CONTENT_ORIGIN_BUILTIN: u8 = 0;

/// 世界由用户内容包生成。
pub const CONTENT_ORIGIN_USER: u8 = 1;

/// v1 生物圈规则定义的最高气候代码（`0..=14`）。
///
/// 内核不强制这个上界：它存储内容层赋予的任何值，好让未来拥有更多气候的内容包无需状态迁移。
pub const CLIMATE_CODE_MAX: u8 = 14;

/// 一个本地日的默认 tick 数。
pub const DEFAULT_DAY_LENGTH_TICKS: u32 = 24;

/// 一个本地小时的默认 tick 数。
pub const DEFAULT_TICKS_PER_HOUR: u32 = 1;

/// 一个本地年的默认本地日数。
pub const DEFAULT_DAYS_PER_YEAR: u16 = 365;

/// 返回默认的 v1 世界时钟。
///
/// 默认每个本地小时一个 tick、每天二十四小时，所以每个 24 tick 落一个本地日边界。
/// 它满足 [`WorldClock::validate`]。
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

/// 一个世界的完整权威状态。
///
/// 字段顺序即线格式：只增不改。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldState {
    /// 身份、种子、逻辑时钟与 schema 版本。
    pub meta: WorldMeta,
    /// 行星、区域与地点。
    pub physical: Physical,
    /// 物种名录与各物种的生物量存量。
    pub ecology: Ecology,
    /// 资源流与市场，由后续 job 填充。
    pub economy: Economy,
    /// 栖居在这个世界里的 being。
    pub society: Society,
    /// 聚落、文化与技术，由后续 job 填充。
    pub civilization: Civilization,
    /// 派系与权威，由后续 job 填充。
    pub polity: Polity,
    /// 已提交的事件与下一个要发放的序号。
    pub narrative: Narrative,
    /// 不是世界内容的内核记账。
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
    /// 带 `serde(default)`：缺省的旧载荷（payload）读作 `None`，不过按布局惯例，SchemaVersion
    /// 已经因为追加这个字段升了一档，旧载荷仍会被拒绝，不做猜测。
    #[serde(default)]
    pub world_ruleset: Option<String>,
    /// 这一世界的水文状态：10 km² 流域的逐格土壤水（R4）。
    ///
    /// 追加在 `world_ruleset` 之后，即第 13 个字段。postcard 没有字段标签，
    /// **声明顺序就是编码顺序**，所以新段只能排在末尾：插在中间会让旧存档按新布局
    /// 错位解析而不是干净地失败。布局变了，`SchemaVersion::CURRENT` 也随之从 21 升到 22。
    ///
    /// 读写面仍声明为 [`world_domain::StateLens::Physical`]（它的定义原文就含
    /// hydrology），没有新增视角（lens）：视角是调度与评审用的粗粒度工具，不是字段镜像。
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
    /// 疾病与医疗的可持久化状态（R29）：谁在免疫、免疫到哪一天。
    ///
    /// 追加在 `water` 之后，即第 15 个字段；postcard 按声明顺序编码，所以新段只能
    /// 排在末尾。布局变了，`SchemaVersion::CURRENT` 从 30 升到 31。
    pub health: crate::health::Health,
    /// 舆论与审查的可持久化状态（R52）：每个区域的信任、传言、失真与审查级别。
    ///
    /// 追加在 `health` 之后，即第 16 个字段；postcard 按声明顺序编码，所以新段只能排在
    /// 末尾。布局变了，`SchemaVersion::CURRENT` 从 37 升到 38。
    ///
    /// 没有登记过的区域读作中性（信任 5,000、传言 0、失真 0、审查 0），所以空段与
    /// 「全中性」是同一个世界；默认 28 人世界一年不该写任何一条舆论变更。
    pub public_opinion: crate::opinion::PublicOpinion,
    /// 耕地表土的持久化厚度（R78）：每个区域一条，只有被侵蚀过的区域才登记。
    ///
    /// 追加在 `public_opinion` 之后，即第 17 个字段；postcard 按声明顺序编码，所以新段只能
    /// 排在末尾。布局变了，`SchemaVersion::CURRENT` 从 38 升到 39。
    ///
    /// 空段与「所有区域都还是初始 300 mm」是同一个世界。厚度只在世界年边界被
    /// `SoilSystem` 扣减；R78 之前没有这个字段，旧快照一律拒绝。
    pub soil: crate::topsoil::SoilBook,
    /// 地块水土保持措施（R81）：只登记非 `generic` 的地块。
    ///
    /// 追加在 `soil` 之后，即第 18 个字段；postcard 按声明顺序编码，所以新段只能排在
    /// 末尾。布局变了，`SchemaVersion::CURRENT` 从 39 升到 40。
    ///
    /// 空段与「所有地块都是 `generic`（R79 旧行为）」是同一个世界；`contour` 才按
    /// USDA AH-537 表 13 的坡度分档算 P。旧快照一律拒绝。
    pub parcel_practices: crate::practice::PracticeBook,
}

impl WorldState {
    /// 当 `id` 命名了一个存在于某个分区中的聚合体时返回 `true`。
    ///
    /// 事件主语必须是其中之一：内核拒绝提交主语在状态里没有归宿的事件，
    /// 这能让叙事不会悬空。
    #[must_use]
    pub fn has_entity(&self, id: EntityId) -> bool {
        // JOB-0118：物质六张表里的东西也是这个世界里的实体。
        //
        // 以前这里只认人物、地点、区域、生态与行星，于是 `Mutation::AppendEvent` 会拒掉
        // 一切以地块、建筑、田块、畜群、矿脉、载具为对象（subject）的事件——物质层因此在事件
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

    /// 返回 id 为 `id` 的 being（若存在）。
    #[must_use]
    pub fn being(&self, id: EntityId) -> Option<&Being> {
        self.society.beings.get(&id)
    }

    /// 返回 id 为 `id` 的地点（若存在）。
    #[must_use]
    pub fn location(&self, id: EntityId) -> Option<&Location> {
        self.physical.locations.get(&id)
    }
}

/// 一个世界的身份与版本元数据。
///
/// 字段顺序即线格式：只增不改。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WorldMeta {
    /// 稳定的世界身份；在快照与迁移之后依然保留。
    pub world_id: WorldId,
    /// 这个世界里每条确定性随机流的根种子。
    pub world_seed: u64,
    /// 世界的显示名。
    pub name: String,
    /// 最后一次提交 tick 的逻辑时间。
    pub tick: Tick,
    /// 已提交快照的单调计数器。
    pub revision: Revision,
    /// 生成初始世界的生成器版本。
    pub generator_version: GeneratorVersion,
    /// 生成这个世界所用内容数据集的版本。
    pub dataset_version: DatasetVersion,
    /// 用于把 [`Tick`] 换算成本地日期与时间的历法。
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

/// 行星、区域与地点：一切有位置的东西。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Physical {
    /// 这个世界切片聚焦的行星，在生成器放置了一个之后才有值。
    pub primary_planet: Option<EntityId>,
    /// 按 id 索引的区域；迭代顺序即 id 顺序。
    pub regions: BTreeMap<EntityId, Region>,
    /// 按 id 索引的地点；迭代顺序即 id 顺序。
    pub locations: BTreeMap<EntityId, Location>,
    /// 按 id 索引的城市；迭代顺序即 id 顺序。R28 追加；R35 起 `City.reference`
    /// 带坐标与时区，可做当地太阳时间投影。
    pub cities: BTreeMap<EntityId, City>,
    /// 这个世界的太阳与月球（R38）。`Celestial::default()` 是现实地球：
    /// 23.439291° 轴倾角 + 29.530588861 天的月亮。
    pub celestial: crate::celestial::Celestial,
}

/// 主行星上的一个气候区域。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// 区域的稳定身份。
    pub id: EntityId,
    /// 显示名。
    pub name: String,
    /// `biosphere.json` 的 `climate_codes` 下标，v1 数据集为 `0..=14`。
    pub climate_code: u8,
    /// 这个区域每天能供养的食物上限，单位克。
    pub food_capacity: Grams,
    /// 在世界网格上的东西向位置，单位格。
    ///
    /// `x` 是区域所在的纬度带（`0` 为赤道带，向极地计数），`y` 是它距内陆多远
    /// （`0` 海岸、`1` 内陆、`2` 高地）。合起来就是世界携带的唯一空间信息：
    /// 运输网络是在它们之上的曼哈顿距离，且没有两个区域共享同一点。
    pub x: u16,
    /// 在世界网格上的南北向位置，单位格。见 [`Region::x`]。
    pub y: u16,
}

/// being 可以占据并从中采集食物的地方。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// 地点的稳定身份。
    pub id: EntityId,
    /// 包含这个地点的区域。
    pub region: EntityId,
    /// 显示名。
    pub name: String,
    /// 此处当前可用的食物，单位克。
    pub food_stock: Grams,
    /// # 这块土地**一年的谷物产量**，单位公斤（R10 起唯一含义）
    ///
    /// 从 R10 起这个字段只有这一个含义。R9 之前它同时被当成「产量速率」和「长期容量」两件
    /// 事读，同一块地一边算得出 1,644 人的口粮、一边只给 82 个座位。消费者各自求派生量：
    ///
    /// | 消费者 | 派生 |
    /// |---|---|
    /// | [`crate::systems::agriculture_system`] | 年产量 ÷ 730（一个半模拟日） |
    /// | [`crate::systems::population_system::capacity_for`] | 年产量 ÷ 73（一人一年的口粮） |
    /// | 文化档位 / 开市门槛 / 医疗档位 | 年产量本身 |
    ///
    /// 它在 `app_api::materialise::food_capacity_of` 里由「面积 × 降水 × 水分利用效率」
    /// 算出，是 1:1 地球尺度下的**一手推算值**，不是调参结果。
    pub food_capacity: Grams,
    /// 每个 tick 再生的食物克数，在采集之前。
    pub regen_per_tick: Grams,
}

/// 一个城市：区域内的一组地点，带一个可选现实参照（R28）。
///
/// 这不是完整行政区划：没有边界、政府、人口普查或独立财政；`locations` 是城市
/// 覆盖的地点集合，地点本身仍只保留 `region` 一个上级。城市 id 用
/// [`EntityKind::Settlement`](world_domain::EntityKind::Settlement) 编码，与聚落
/// 共用实体种类；`name` 是作者命名，不是现实地名。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct City {
    /// 城市的稳定身份。
    pub id: EntityId,
    /// 城市所在的区域；城市不跨区域。
    pub region: EntityId,
    /// 显示名；由生成器按区域名派生，不是现实地名。
    pub name: String,
    /// 城市成立的 tick；开局城市为 0。
    pub founded_tick: Tick,
    /// 城市覆盖的地点；同一地点只能属于一个城市。
    pub locations: BTreeSet<EntityId>,
    /// 可选的现实参照城市：既是「这个城市像哪座真实城市」的标签，也是
    /// [`crate::astro::city_solar`] 的坐标与时区来源。R35 起参与太阳投影，
    /// 但仍是 SEEDED 的作者参照（15 个气候代表城市），不是导航坐标，不参与裁决。
    pub reference: Option<crate::geo::CityReference>,
}

/// 物种名录与现存生物量。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Ecology {
    /// [`Ecology::species`] 中记录的物种数量。
    pub species_count: u32,
    /// 按插入顺序排列的物种；顺序由生成器拥有，永不重排。
    pub species: Vec<SpeciesRecord>,
    /// 各物种的现存生物量，按物种实体 id 索引。
    pub biomass: BTreeMap<EntityId, Grams>,
    /// 各物种的三龄级细分（R49）。**不是权威**：总量永远以 [`Ecology::biomass`] 为准，
    /// 这里只是最近一次生命通路写下的拆分，缺省读作「全部是成体」。
    pub cohorts: BTreeMap<EntityId, Cohorts>,
    /// 各区域的演替成熟度（R49），按区域实体 id 索引。缺省读作 `10_000`（顶极群落），
    /// 所以没有登记的区域承载能力与 R48 逐位相同。
    pub succession: BTreeMap<EntityId, Succession>,
}

/// 一个物种的三龄级生物量（R49）。
///
/// 三项之和**允许**与 [`Ecology::biomass`] 相差一次通路的残留：生命通路每 12 tick 用当次
/// 账本整体重写三条，而 `biomass` 由同一条通路以绝对值写出。任何「把三项相加当作总量」
/// 的读取都是错的，总量只读 [`Ecology::biomass`]。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cohorts {
    /// 幼体：还不能繁殖，捕食优先吃它们。
    pub juvenile: Grams,
    /// 成体：唯一能繁殖的一档。
    pub adult: Grams,
    /// 老体：不再繁殖，按日自然死亡。
    pub elder: Grams,
}

impl Cohorts {
    /// 把一份生物量整体读作成体。
    ///
    /// 这是没有登记时的缺省语义：生成期物种与旧状态都不需要初始化，且「登记前」与
    /// 「全成体」在世界行为上等价。
    #[must_use]
    pub const fn all_adult(biomass: Grams) -> Self {
        Self {
            juvenile: Grams::ZERO,
            adult: biomass,
            elder: Grams::ZERO,
        }
    }

    /// 三项之和。只用于诊断与测试，不作为总量。
    #[must_use]
    pub fn total(&self) -> Grams {
        Grams::new(
            self.juvenile
                .get()
                .saturating_add(self.adult.get())
                .saturating_add(self.elder.get()),
        )
    }

    /// 把三龄级按比例缩放到 `target` 总量，余数给成体。
    ///
    /// 生命通路用它把细分重新对齐到权威总量：通路中间可能有出生、杂交与捕食
    /// 各自改动总量，而细分只在通路末尾统一写一次；不对齐的话误差会一轮一轮累积。
    /// `target` 为负按 0 处理；三项原本全为 0 时读作「全是成体」。
    #[must_use]
    pub fn rescaled(&self, target: Grams) -> Self {
        let target = target.get().max(0);
        let total = self.total().get();
        if total <= 0 {
            return Self::all_adult(Grams::new(target));
        }
        let juvenile = self.juvenile.get().max(0) * target / total;
        let elder = self.elder.get().max(0) * target / total;
        // 余数给成体：两次向下取整漏掉的克数都在这里，三项之和因此精确等于 `target`。
        let adult = (target - juvenile - elder).max(0);
        Self {
            juvenile: Grams::new(juvenile),
            adult: Grams::new(adult),
            elder: Grams::new(elder),
        }
    }
}

/// 一个区域的演替成熟度（R49）。
///
/// 成熟度是慢变量：退化把它**立刻**压到退化允许的上限，恢复按日推进（每天
/// [`crate::nature::ecology::SUCCESSION_PER_DAY_BP`]）。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Succession {
    /// 成熟度，`0..=10_000`，10,000 是顶极群落。
    pub maturity_bp: i32,
}

impl Default for Succession {
    fn default() -> Self {
        Self {
            maturity_bp: 10_000,
        }
    }
}

/// 一条物种条目。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SpeciesRecord {
    /// 物种实体 id。
    pub id: EntityId,
    /// 显示名。
    pub name: String,
    /// 由内容层赋予的营养级代码（`0` 生产者、`1` 食草动物、`2` 食肉动物）。
    pub trophic_code: u8,
}

/// 一种可交易货物的稳定标识符。
///
/// 代码是一个小整数而不是字符串：`postcard` 能往返一个 `u16`，但 `&'static str` 无法被
/// *反序列化*成状态字段所需的 `'static` 生命周期，而每条账本行一个 `String` 会把一次堆分配
/// 放进每次快照的热路径里。因此整数是持久身份，[`crate::economy::GoodSpec::code`] 是稳定
/// 名称——`0` 是 `grain`，`1` 是 `meal`。
///
/// 代码与状态字段同理只增不改：`0` 与 `1` 永远保持其含义，新货物取新数字。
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

    /// 从河岸或田里挖出的黏土（JOB-0098）。
    pub const CLAY: Self = Self(26);

    /// 用于茅草顶的稻草与芦苇（JOB-0098）。
    pub const THATCH: Self = Self(27);
    /// 内核自身定义的货物数量；其它任何代码要么是用户自定义货物
    /// （代码 `>= BUILTIN_LIMIT`），要么是内核未知的货物。
    ///
    /// JOB-0094（CAP-040）：`2` → `26`。内置货语义永不变，用户自定义的货从
    /// [`GoodId::USER_LIMIT`] 起另开一段区间，所以“内置扩充”与“用户自定义”两件事互不干扰。
    pub const COUNT: u16 = 28;

    /// 保留给用户自定义货物的第一个代码（内容包，JOB-0095 起）。
    pub const USER_LIMIT: u16 = 1_000;

    /// 从持久代码构造一个货物 id。
    #[must_use]
    pub const fn new(code: u16) -> Self {
        Self(code)
    }

    /// 持久代码。
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }

    /// 当 [`crate::economy`] 拥有此代码的规格时返回 `true`。
    ///
    /// 内置货与用户货都算「已知」；内核规格表 [`crate::economy::GOODS`] 只覆盖内置那 26 条，
    /// 用户货的规格来自世界目录（JOB-0095）。
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 < Self::COUNT || self.0 >= Self::USER_LIMIT
    }

    /// 当此代码属于内置区间（`0 .. COUNT`）时返回 `true`。
    #[must_use]
    pub const fn is_builtin(self) -> bool {
        self.0 < Self::COUNT
    }
}

/// 一条转化规则的稳定标识符。
///
/// 出于与 [`GoodId`] 相同的原因以整数持久化；见那个类型。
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

    /// 从持久代码构造一个配方 id。
    #[must_use]
    pub const fn new(code: u16) -> Self {
        Self(code)
    }

    /// 持久代码。
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }
}

/// 某个地点对某一种货物的账本。
///
/// `produced_last` 与 `consumed_last` 是**自上次结算以来**的流量，不是累计总量。
/// 一个 tick 内有多个系统写同一本账——农业加粮、生产磨粉、消费吃掉——每个系统都*累加*
/// 自己那笔流量，而不是覆盖别人的。随后 [`crate::systems::MarketSystem`] 对这个窗口征税，
/// 一旦定价就把两笔流量清零，正是这一点让这一对值成为一个结算窗口，而不是每个写者各留的
/// 临时值：报告者可以说「自上次定价 tick 以来这个地点吃掉了 40 克」，而无需比对快照。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoodLedger {
    /// 手上的克数。
    pub stock: Grams,
    /// 自上次结算以来产出进这本账的克数。
    pub produced_last: Grams,
    /// 自上次结算以来从这本账取出的克数。
    pub consumed_last: Grams,
    /// 一克的上次报价，以 [`Money`] 最小单位计。
    pub price: Money,
}

impl Default for GoodLedger {
    /// 一本空账：无库存、无流量、无报价。缺省报价刻意取 `Money::ZERO` 而不是价格带内的
    /// 某个成员：零表示「从未报价」，而 [`crate::economy::next_price`] 会直接把从未报价的
    /// 货物定到目标价，而不是逐步爬升，所以一种货物出现的第一个 tick 就被正确定价，
    /// 而不是从一个从来不是真实价格的地板价慢慢往上爬。
    fn default() -> Self {
        Self {
            stock: Grams::ZERO,
            produced_last: Grams::ZERO,
            consumed_last: Grams::ZERO,
            price: Money::ZERO,
        }
    }
}

/// 一个保管货物并为其定价的地方。
///
/// [`Economy::markets`] 中的映射键就是市场的 [`Market::location`]，所以一个市场恰好是
/// 「某个地点的交易站」，无需自己的 id。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Market {
    /// 这个市场所在的地点；等于它在 [`Economy::markets`] 中的键。
    pub location: EntityId,
    /// 此处持有的每种货物的账本。
    pub goods: BTreeMap<GoodId, GoodLedger>,
    /// 对交易价值征收的税，以交易额的基点计。
    pub tax_bp: BasisPoints,
    /// 这个市场是哪一刻由开设规则正式挂牌的，`None` 表示账本已经存在但还没挂牌。
    ///
    /// [`STATE_SCHEMA_VERSION`] `8` 追加（CAP-044）。在它之前，市场是"某条流量第一次落到
    /// 某个地点（location）"的副作用：`SetGoodStock` 落库时应用方顺手 `or_insert_with` 出一个
    /// [`Market`]，于是"有没有市场"这件事从来没有被任何规则决定过。
    ///
    /// 现在两个事实分开记：账本可以在挂牌之前就存在（粮仓先有粮），而"这是一个市场"
    /// 只由 [`crate::charter::should_charter`] 判定，经
    /// [`crate::change::Mutation::OpenMarket`] 写入。它也是幂等键：同一个地点不会再挂一次牌，
    /// 所以挂牌事件每个地点至多一条。
    pub chartered_at: Option<Tick>,
}

impl Market {
    /// 在 `location` 创建一个按 [`crate::economy::DEFAULT_TAX_BP`] 征税的空市场。
    ///
    /// 建出来的市场**没有挂牌**（[`Market::chartered_at`] 是 `None`）：账本先有，制度后到。
    #[must_use]
    pub fn new(location: EntityId) -> Self {
        Self::with_tax(location, crate::economy::DEFAULT_TAX_BP)
    }

    /// 在 `location` 创建一个按 `tax_bp` 征税的空市场。
    ///
    /// 世界自己的税率在 [`WorldState::rules`] 里（JOB-0114）：应用方用这条入口把内容包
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

/// 一条转化规则：克进、克出，一些工时，一些时间。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// 规则的稳定身份。
    pub id: RecipeId,
    /// 每批消耗的货物。
    pub inputs: Vec<(GoodId, Grams)>,
    /// 每批产出的货物，以及多少量。
    pub output: (GoodId, Grams),
    /// 一批占用的工人数。
    pub labour: u32,
    /// 一批所需的 tick 数；[`crate::systems::production_system`] 只运行能契合自身节奏的一批。
    pub per_ticks: u32,
}

/// 资源流与市场。
///
/// `schema_version` 仍是第一个字段（它曾是唯一的字段），新字段追加在后，
/// 所以 v2-v2 字节流保持它的前缀。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Economy {
    /// 本分区的 schema 版本。
    pub schema_version: SchemaVersion,
    /// 世界里的每个市场，按其所在地点索引。
    pub markets: BTreeMap<EntityId, Market>,
    /// 这个世界运行的转化规则。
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
    /// 从 [`crate::economy::default_recipes`] 播种 [`Economy::recipes`]。
    ///
    /// 配方表是内容，但没有任何变更能插入一条配方，所以这张表必须随状态一起到来，而不是
    /// 由某个系统写进去。一个由产出空 `recipes` 向量的加载器建出来的状态，是一个没有工业的
    /// 世界，[`crate::systems::production_system`] 于是什么也不生产——这是一次刻意、静默的
    /// 非失败，而不是恐慌（panic）。
    fn default() -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            markets: BTreeMap::new(),
            recipes: crate::economy::default_recipes(),
            purses: BTreeMap::new(),
        }
    }
}

/// 世界上的智慧居民。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Society {
    /// 按 id 索引的 being；迭代顺序即 id 顺序。
    ///
    /// # 记录永不删除
    ///
    /// 一个 being 的记录会在这个映射里待一辈子。死亡是 [`Being::alive`]` = false`，
    /// 从不 `remove`。正因如此，下一个出生 id 才能被*派生*而不是存储：映射里最大的键就是
    /// 曾经发放过的最大 id，于是 [`crate::society::next_being_id`] 能直接从映射读出它。
    /// 删除记录会让它的 id 被第二次发放，重放就会偏离它所重复的那次运行。
    ///
    /// # 谁可以写 `alive`
    ///
    /// 写入口只有一条 —— [`crate::change::Mutation::SetBeingAlive`]，由 [`crate::applier`] 落地。
    /// **有四个系统会发这条变更**，各自对应一种死法，都不是越权：
    ///
    /// | 系统 | 死法 |
    /// |---|---|
    /// | [`crate::systems::needs_system`] | 饥饿 |
    /// | [`crate::systems::aging_system`] | 寿终、SEIR 病死（`Disease`，消费 `seir.died`） |
    /// | [`crate::systems::war_system`] | 战死 |
    /// | [`crate::systems::exploration_system`] | 探险 |
    ///
    /// 这段注释此前写着「needs_system 独占该写入，别的系统不得杀死 being」，那是错的：
    /// 后三处都在各自 `#[cfg(test)]` 之上，是真生产路径。R23 没有把 SEIR 变成第五个
    /// 死亡写者，而是让已有的 `AgingSystem` 在下一个日界消费 `seir.died`；这样
    /// `seir` 仍然是 facts-only。要加新的死法，照这四处的样子发同一条变更即可，
    /// 不需要新通道。
    pub beings: BTreeMap<EntityId, Being>,
    /// 每个 being 想做什么，按 being id 索引。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `2` 追加；该字段是*追加*的，所以 [`Being`] 记录本身
    /// 无需改动。缺席条目表示 [`BeingIntent::Idle`]：意图是系统的输入，而「没有提交意图」
    /// 与「原地不动」无法区分，所以缺席与空闲是同一个值，映射只存真正写过的意图。
    ///
    /// 只有两条通道可以写这个映射：proposal 接收端
    /// （[`crate::proposal::SYSTEM_PROPOSAL_INTAKE`]）与认知系统
    /// （[`crate::systems::cognition_system::SYSTEM_ID`]）。模拟系统只读它。见
    /// [`crate::change::Mutation::SetBeingIntent`]。
    ///
    /// 两个写者都存在，是因为世界必须在有模型和无模型时都能运转：接收端落地 `world-ai`
    /// 提出的内容，认知系统为模型没有发声的每个 being 补齐。让它们不打架的规则——
    /// 「本 tick 先写者赢，[`Society::intents_decided_at`] 记录这一点」——由两个写者
    /// 共同执行，而不是靠这个映射的类型。
    ///
    /// # 线格式
    ///
    /// [`BeingIntent`] 刻意在 `world-domain` 里没有 serde 实现（那个 crate 没有序列化依赖），
    /// 所以这个字段被编码成 [`BeingIntent::code`] 值的 `BTreeMap<EntityId, u8>`——
    /// 就是冻结的 18 字节 `being_action` 载荷所用的*同一个* code，于是意图编号只有一个定义。
    /// 下面的 `with` 函数只做这个映射，别的什么都不做。
    #[serde(
        serialize_with = "serialize_intents",
        deserialize_with = "deserialize_intents"
    )]
    pub intents: BTreeMap<EntityId, BeingIntent>,
    /// 按 id 索引的派系；迭代顺序即 id 顺序。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `4` 追加。这个映射*追加*在 [`Society::intents`] 之后，
    /// 所以一个没有派系的世界，其 postcard 布局就是旧布局加一个零长度映射。
    ///
    /// 成员关系没有自己的表：一个 being 的派系是两个 id 的纯函数
    /// （见 [`crate::society::partition_members`]），这正是让 [`Being`] 保持不改的原因。
    /// 写这个映射保留给 [`crate::change::Mutation::AddFaction`]。
    pub factions: BTreeMap<EntityId, Faction>,
    /// 每个 being 的已写意图最后一次被选定的 tick。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `5` 追加。这是*本 tick 谁已经发过声*的账本，
    /// 正是它让两个意图作者在同一个 tick 里安全共存：
    ///
    /// * [`crate::systems::cognition_system`] 只为一个条目还不是当前 tick 的 being 做决定，
    ///   所以同一个 tick 里更早落地的模型 proposal 永远不会被覆盖；
    /// * 来自*更早*tick 的条目不保护任何东西，所以 tick `N` 的陈旧意图会在 tick `N + 1`
    ///   被替换，而不是永远存活下去。
    ///
    /// 两半都承重，且都在 `tests/cognition.rs` 里有回归测试。这个映射由
    /// [`crate::change::Mutation::SetBeingIntent`] 在每次该变更落地时写入——无论哪条通道——
    /// 所以「本 tick 写过意图」是一个地方的一个事实，而不是两个系统之间的约定。
    ///
    /// 缺席条目表示「从未决定」（`Tick::ZERO` 不被用作哨兵：在 tick `0` 决定过的 being
    /// 必须能与从未决定过的区分开）。
    pub intents_decided_at: BTreeMap<EntityId, Tick>,
    /// 每个人的职业、工作地点、住所与手艺，按人 id 索引。
    ///
    /// [`STATE_SCHEMA_VERSION`] `12` 追加（JOB-0097）。和 [`Society::intents`] 同一个
    /// 做法：**不往 [`Being`] 上加字段**，而是把新事实放成一张同位表。缺席等于
    /// [`crate::labour::Role::default`]，也就是没职业、没工作地点、没住所、技能为零，
    /// 所以旧世界的表是空的，读出来就是所有人都在待业。
    ///
    /// 写这个表的只有 [`crate::systems::occupation_system`]（发工牌、派工作地点与住所）
    /// 与它自己涨手艺的那一步，通道见 [`crate::change::Mutation::SetBeingTrade`] 一族。
    pub roles: BTreeMap<EntityId, crate::labour::Role>,
    /// 每个人的年龄与寿数，按人 id 索引。
    ///
    /// [`STATE_SCHEMA_VERSION`] `14` 追加（JOB-0101）。和 [`Society::roles`] 同一个做法：
    /// 不往 [`Being`] 上加字段，而是放一张同位表。缺席等于没登记过年龄，读出来是
    /// [`crate::aging::Life::default`]（零岁、寿数取上限），而「算不算育龄、能不能上工」
    /// 对缺席的人是按成年人算的，免得一开局谁都不能生育。
    ///
    /// 写这个表的只有 [`crate::systems::aging_system`]，通道见
    /// [`crate::change::Mutation::SetBeingLife`]。
    pub lives: BTreeMap<EntityId, crate::aging::Life>,
    /// 每个人的出生事实：出生日、时、分、四柱、性别、父母与祖德，按人 id 索引。
    ///
    /// [`STATE_SCHEMA_VERSION`] `26` 追加（R19）；R22（`27`）给同一张表的 `BirthRecord`
    /// 末尾追加了 `household_id`（出生户号）。和 [`Society::lives`] 同一个做法：
    /// 不往 [`Being`] 上加字段，而是放一张同位表。缺席表示没有出生记录——旧世界、
    /// 旧测试或尚未登记的路径；生产世界在物化/出生时写入，缺席不再被当作“先天”。
    ///
    /// 写这个表的只有 [`crate::systems::population_system`]（新生儿，同 tick 与
    /// `AddBeing` 一起提交）和 `app-api` 的物化（开局既有居民）。通道见
    /// [`crate::change::Mutation::SetBeingBirth`]。
    pub births: BTreeMap<EntityId, crate::birth::BirthRecord>,
    /// 出生户实体 v1，按户号索引。
    ///
    /// [`STATE_SCHEMA_VERSION`] `28` 追加（R26）。R22/R24 的户只存在
    /// `BirthRecord.household_id` 与只读摘要里；R26 把户变成真实成员表：
    /// [`crate::birth::Household`] 记录成立 tick 与成员（含死者）。它仍不是
    /// `Household` 的完整家庭模型——户主、住址、婚姻、抚养与继承仍是 OPEN-45。
    ///
    /// 写这个表的只有 `app-api` 的开局分户与 [`crate::change::Mutation::SetBeingBirth`]
    /// 落地时的新生儿入籍；不新增户命令。
    pub households: BTreeMap<u32, crate::birth::Household>,
    /// 异性婚姻 v1，按婚姻号索引。
    ///
    /// [`STATE_SCHEMA_VERSION`] `29` 追加（R27）。只有
    /// [`crate::systems::family_system`] 形成婚姻、[`crate::systems::aging_system`]
    /// 在配偶死亡时结束婚姻；没有离婚、再婚或一夫多妻。`Marriage` 不是
    /// `politics::diplomacy` 的派系联姻。
    pub marriages: BTreeMap<u32, crate::family::Marriage>,
    /// 未成年人监护关系：被监护人 → 监护人。
    ///
    /// [`STATE_SCHEMA_VERSION`] `29` 追加（R27）。由 `family_system` 指定与清理，
    /// 只指向同户成年人；缺席表示没有监护人，不表示没有父母。
    pub guardians: BTreeMap<EntityId, EntityId>,
}

impl Society {
    /// 返回 `id` 的意图，未写过时默认 [`BeingIntent::Idle`]。
    ///
    /// 系统必须走这个访问器而不是直接读映射，好让「没有意图」与「显式空闲」在行为上
    /// 永不出现分歧。
    #[must_use]
    pub fn intent_of(&self, id: EntityId) -> BeingIntent {
        self.intents.get(&id).copied().unwrap_or(BeingIntent::Idle)
    }

    /// 返回 `id` 当前意图被选定的 tick，若从未则返回 `None`。
    ///
    /// [`crate::systems::cognition_system`] 拿它和正在运行的 tick 比较：相等意味着
    /// 「本 tick 已经有人为这个 being 做过决定」，于是不得再次决定。
    /// 见 [`Society::intents_decided_at`]。
    #[must_use]
    pub fn intent_decided_at(&self, id: EntityId) -> Option<Tick> {
        self.intents_decided_at.get(&id).copied()
    }
}

/// 把 [`Society::intents`] 序列化为原始意图代码的映射。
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

/// 从原始意图代码反序列化 [`Society::intents`]，拒绝未登记的代码。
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

/// 一个 being：玩家可以对话、系统可以饿死的单位。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Being {
    /// being 的稳定身份。
    pub id: EntityId,
    /// 显示名。
    pub name: String,
    /// being 当前占据的地点。
    pub location: EntityId,
    /// 饥饿度，以基点计，`0` 吃饱 … `10_000` 濒死。
    pub hunger: BasisPoints,
    /// 精力，以基点计，`0` 精疲力竭 … `10_000` 休整充足。
    pub energy: BasisPoints,
    /// being 是否仍活着；死者保留作历史。
    pub alive: bool,
}

/// 聚落、文化与技术。
///
/// 在这个切片里是最小实现；后续 job 追加字段（绝不重排它们）。
///
/// 于 [`STATE_SCHEMA_VERSION`] `4` 追加：这个分区不再「只是一个版本」，而获得了本批
/// 使其承重的三个事实。字段顺序*就是* postcard 顺序，所以新字段追加在 `schema_version`
/// 之后，且绝不重排。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Civilization {
    /// 本分区的 schema 版本。
    pub schema_version: SchemaVersion,
    /// 文明已达到的阶段；只前进，不后退。
    ///
    /// 见 [`crate::society::CivilizationStage`] 与
    /// [`crate::change::Mutation::SetCivilizationStage`]。
    pub stage: CivilizationStage,
    /// 进入当前 `stage` 的 tick。
    pub stage_since: Tick,
    /// 世界已发现的每一项技术。
    ///
    /// 是 [`BTreeSet`] 而不是列表：「是否已知」是唯一会被问到的问题，而重复或重排的条目
    /// 会让状态哈希不稳定。这个集合在构造上对 [`TechNode::ALL`] 前缀封闭——应用方拒绝跳跃。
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

/// 派系、官职与权威。
///
/// `schema_version` 保持在最前；后续 job 追加字段（绝不重排它们）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Polity {
    /// 本分区的 schema 版本。
    pub schema_version: SchemaVersion,
    /// 权威已征收但尚未花掉的货币。
    ///
    /// 由 [`crate::systems::market_system`] 从它对交易价值征收的税里填充；
    /// 从 CAP-044 起它也不再是只进不出：同一个系统会把税金的一部分作为工资发还给市场所在
    /// 地的居民（进 [`Economy::purses`]），买粮的人再把货款付回这里。
    ///
    /// 所以国库不再是唯一持有货币的地方，但仍是唯一的公共账户：一笔买卖在这个切片里是
    /// "粮换钱"，买方付货款、市场按成交额抽税，两者都记在这里。
    pub treasury: Money,
    /// 政权的合法性，以基点计，`0` 完全失去正当性 … `10_000` 完全正当。
    ///
    /// R51 追加。由 `PolitySystem` 每日更新：向 5,000 回归，饥饿率、税负与财政余力各扣/
    /// 加一部分；`treasury_grant` 落地时 +100。这是作者设定的刻度，不是民调或选举结果。
    pub legitimacy_bp: u32,
    /// 税收遵从率，以基点计：市场抽税时乘它。
    ///
    /// R51 追加。由合法性派生（`5_000 + legitimacy/2`）：合法性 0 时只收得上一半的税，
    /// 10,000 时全额征收。
    pub tax_compliance_bp: u32,
    /// 动荡度，以基点计，`0` 平静 … `10_000` 全面失控。
    ///
    /// R51 追加。由合法性派生（`(10_000 - legitimacy) * 3 / 5`），是本轮唯一的纯观测量：
    /// 没有系统读它，只给人看。
    pub unrest_bp: u32,
    /// 上一个世界日界时的国库余额。
    ///
    /// R51 追加。`PolitySystem` 每个世界日跑一次：读当前 `treasury` 与这个基准相减，得到
    /// 「昨天国库净变化」——它既是税入与其它公共收入的合计，也已经扣掉了当天的支出。
    /// 这个差值只用来判断「国库还能撑几天」，不是第二个账本；每天结束时基准被更新成
    /// 当时的 `treasury`。
    pub treasury_at_last_day: Money,
}

impl Default for Polity {
    fn default() -> Self {
        let legitimacy_bp = crate::politics::legitimacy::NEUTRAL_LEGITIMACY_BP;
        Self {
            schema_version: SchemaVersion::CURRENT,
            treasury: Money::ZERO,
            legitimacy_bp,
            tax_compliance_bp: crate::politics::legitimacy::compliance_for(legitimacy_bp),
            unrest_bp: crate::politics::legitimacy::unrest_for(legitimacy_bp),
            treasury_at_last_day: Money::ZERO,
        }
    }
}

/// 已提交的事件与下一个序号。
///
/// 事件是只增不改的事实：任何东西都不得重写或删除条目，唯一受支持的添加方式是通过
/// [`crate::applier::apply`] 发 [`crate::change::Mutation::AppendEvent`]。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Narrative {
    /// 按 [`EventSequence`] 升序排列的已提交事件。
    pub events: Vec<EventEnvelope>,
    /// 下一个被追加事件将获得的序号。
    pub next_sequence: EventSequence,
    /// 每个 being 一个心智：记忆、情绪与目标。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `5` 追加，排在 [`Narrative::next_sequence`] 之后。
    /// 按 being id 索引，所以迭代顺序是 id 顺序，和这里其它每个实体映射一样。
    ///
    /// 不变量是 `minds.keys()` `⊆` [`Society::beings`]`.keys()：心智只为存在的 being 创建，
    /// 且永不删除，因为死亡是 [`Being::alive`]` = false`，不是删除。至于为什么一个死去的
    /// being 保留它的记忆，见 [`crate::cognition::Mind`]。
    pub minds: BTreeMap<EntityId, Mind>,
    /// 按 tick 归档的命运锚点，按作者顺序排列。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `5` 追加，排在 [`Narrative::minds`] 之后。锚点是一条
    /// 关于 being 的故事级事实（「这里就是它故事的转折点」），它被存在其生效的那个 tick 上，
    /// 好让 [`crate::cognition::decide_intent`] 用一次查找就能找到它，而不用扫描曾经归档的
    /// 每一个锚点。
    ///
    /// 内层 [`Vec`] 保留作者顺序，刻意**不**排序：当一个 being 的两个锚点共享同一 tick 时，
    /// 先写的那个赢，这让结果取决于作者顺序而不是某个 id。读取永不改变这个映射；目前还没有
    /// 任何变更会往它追加（命运引擎将拥有那项写入）。
    pub anchors: BTreeMap<Tick, Vec<FateAnchor>>,
    /// 最后一个从 [`Narrative::events`] 移入归档的事件的序号。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `7`（JOB-0073）追加，排在 [`Narrative::anchors`] 之后，
    /// 好让 postcard 布局保持只增不改。
    ///
    /// 这个边界之所以存在，是因为活日志不能无限增长，而持久事件又不能被丢弃（OPEN-25）：
    /// 最旧的持久前缀被写入 `<world>/narrative-archive.bin`，这个字段记录它写到了哪里。
    /// 两条规则让它无需查阅文件就能读懂：
    ///
    /// * **边界只向前移动。** 任何东西都不会把事件放回活日志，所以 `archived_through`
    ///   在世界的一生中单调不减。
    /// * **哨兵是零摘要下的 `EventSequence::FIRST`。** 序号 `0` 是世界的第一个事件
    ///   （`evt_0`），所以光一个 `FIRST` 不能表示「事件 0 已归档」；这一对值才能区分两种
    ///   情况。当 [`Narrative::archive_digest`] 全为零时，什么也没归档，这个字段被忽略。
    ///   当摘要非零时，这个字段就是最后归档的序号——它*可以*合法地是 `0`，表示「就是第一个事件」。
    pub archived_through: EventSequence,
    /// 每个已归档事件的链式摘要，未归档时全为零。
    ///
    /// 于 [`STATE_SCHEMA_VERSION`] `7`（JOB-0073）追加，排在
    /// [`Narrative::archived_through`] 之后。它是 `blake3(digest[i-1] || record[i])`
    /// 按序号顺序在归档上折叠的结果（[`world_store::archive::chain_step`]），所以它无需
    /// 存储那些字节就承诺了每一个已归档字节。非零值永远只描述已归档前缀，别的什么都不描述：
    /// 重放会从文件重新计算这条链，并在不匹配时拒绝，而不是跳过检查。
    pub archive_digest: [u8; 32],
    /// 已归档事件的内存镜像，供需要完整历史的折叠读取。
    ///
    /// 保存时移出 [`Narrative::events`] 的持久事件会追加到这里；加载时由
    /// [`crate::session::WorldSession`] 从 `narrative-archive.bin` 重建。它**不进入
    /// postcard 快照**，因此不改变线格式，也不进入状态哈希：快照里的
    /// [`Narrative::archive_digest`] 与 `archived_through` 已经承诺了这份镜像的内容，
    /// 重放会先校验归档再填充它。
    ///
    /// 它是 [`std::sync::Arc`]，因为每个 tick 的 `WorldState` 克隆只应复制一个指针；
    /// 只有保存归档时 `Arc::make_mut` 才复制一次。
    ///
    /// 没有它，`DungeonLedger`、`AnchorLedger`、`LifeLedger` 等每个从
    /// [`Narrative::events`] 折叠账本的读取者，都会因为一次分块保存而忘记旧的持久事实，
    /// 于是同一个历史会因为跑法不同而得到不同的人口与事件（OPEN-43）。
    #[serde(skip)]
    pub history: Arc<Vec<EventEnvelope>>,
}

impl PartialEq for Narrative {
    fn eq(&self, other: &Self) -> bool {
        self.events == other.events
            && self.next_sequence == other.next_sequence
            && self.minds == other.minds
            && self.anchors == other.anchors
            && self.archived_through == other.archived_through
            && self.archive_digest == other.archive_digest
    }
}

impl Eq for Narrative {}

impl Narrative {
    /// 归档镜像加活日志，按序号升序。折叠读取者应使用它而不是 `&events`。
    pub fn folded_events(&self) -> impl Iterator<Item = &EventEnvelope> {
        self.history.iter().chain(self.events.iter())
    }

    /// 自 `since` 起的折叠事件，按序号升序。
    ///
    /// `history` 与 `events` 都按序号升序，而序号随 tick 单调，所以两段都可以用二分
    /// 跳过 `tick < since` 的前缀。返回的迭代器只遍历窗口内的事件；如果以后允许把
    /// 旧 tick 的事件回填到任一数组，这个前提就被破坏，必须改回全量过滤。
    pub fn folded_events_since(&self, since: Tick) -> impl Iterator<Item = &EventEnvelope> {
        let archived_start = self.history.partition_point(|event| event.tick() < since);
        let live_start = self.events.partition_point(|event| event.tick() < since);
        self.history[archived_start..]
            .iter()
            .chain(self.events[live_start..].iter())
    }

    /// 把刚归档的事件追加进内存镜像；调用方必须保证它们按序号接在已有镜像之后。
    pub fn remember_archive(&mut self, archived: &[EventEnvelope]) {
        if archived.is_empty() {
            return;
        }
        Arc::make_mut(&mut self.history).extend_from_slice(archived);
    }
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
            history: Arc::new(Vec::new()),
        }
    }
}

/// 不是世界内容的内核记账。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemState {
    /// 每个系统实际运行的最后 tick，按原始 [`SystemId`] 值索引。
    pub last_run: BTreeMap<u16, Tick>,
}

impl SystemState {
    /// 返回 `system` 运行的最后 tick，若从未运行则返回 `None`。
    #[must_use]
    pub fn last_run(&self, system: SystemId) -> Option<Tick> {
        self.last_run.get(&system.get()).copied()
    }

    /// 记录 `system` 在 `tick` 运行过。
    ///
    /// 记录一个早于已存值的 tick 会被忽略：这份记账绝不能倒退，即便驱动器乱序应用变更。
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

    /// [`STATE_SCHEMA_VERSION`] 是推导出来的，而不是写死的 —— 正是这条测试让推导保持
    /// 诚实：将来若有改动只在一边重新引入字面量，它就会失败。
    #[test]
    fn the_state_layout_version_is_the_domain_schema_version() {
        assert_eq!(STATE_SCHEMA_VERSION, SchemaVersion::CURRENT.get());
        assert_eq!(
            MIN_SUPPORTED_STATE_SCHEMA_VERSION,
            SchemaVersion::CURRENT.get()
        );
        assert!(state_schema_supported(SchemaVersion::CURRENT.get()));
    }

    /// v1 载荷必须继续被拒绝：`postcard` 是按位置编码的，因此把 v2 字节当 v1 读
    /// （或者反过来）会让后面每一段都错位，而不是直接失败。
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
        // 证据行：本批验证记录 §3 第 1 条引用的就是这一对值。
        println!(
            "EVIDENCE digest_current={} digest_GRID_COLUMNS_+1={}",
            blake3::Hash::from(current).to_hex(),
            blake3::Hash::from(changed_digest).to_hex()
        );
    }

    /// 默认经济随切片自带的配方表一起到达，因为没有任何变更（mutation）能插入一条
    /// 配方；空表则会悄悄让工业失效。
    #[test]
    fn the_default_economy_carries_the_recipe_table() {
        let economy = Economy::default();
        assert_eq!(economy.schema_version, SchemaVersion::CURRENT);
        assert_eq!(economy.recipes, crate::economy::default_recipes());
        assert!(!economy.recipes.is_empty());
        assert!(economy.markets.is_empty());
        assert_eq!(Polity::default().treasury, Money::ZERO);
    }

    /// 商品与配方以裸整数形式持久化，因此编解码器必须按整数对待它们。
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
