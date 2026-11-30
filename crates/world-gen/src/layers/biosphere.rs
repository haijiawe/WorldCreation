//! L4 —— 生物圈：生物群系、物种、食物网、智慧物种。
//!
//! # 本层决定什么
//!
//! L4 把 L3 的气候区转化为主要星球的物种名册：
//! 世界承载多少物种、哪些作者模板
//! ([`SpeciesTemplate`]) 填充这份预算，以及其中哪些是智慧物种。
//! 它读取的一切均为作者数据 —— `templates/species.json`、
//! `rules/biosphere.json`、`templates/world.json` 中的原型预设以及
//! `rules/naming.json` —— 外加 L3 的气候区列表。元物理与地质
//! 仅为签名稳定而接受：在当前版本中没有任何 L0/L2 量
//! 会改变选择，因为内容包所编写的每物种耐受度
//! 只有栖息地和营养级，不涉及温度或地壳化学。
//!
//! # 接口约定（请勿改名）
//!
//! - [`Biosphere::has_life`] —— [`crate::layers::celestial::Planet::life_exists`]
//!   的**唯一事实来源**。流水线在 L4 之后调用它，并把结果写回 L1；
//!   L1 绝不能自行猜测。旧代码正是这么做的
//!   (`VirtualWorldEngine.ts:288-293`：
//!   `lifeExists = species.length > 0 || sapientSpecies.length > 0`)，因为
//!   让天体层来决定，会导致每当 L4 改变时 `lifeExists` 与物种表
//!   不一致。
//! - [`Biosphere::first_sapient`] —— L4→L5 反馈会查看它的 `fire_use` 与
//!   `manipulators`。
//! - [`Biosphere::species_count`] —— 被选中的**非智慧**物种数量。
//!   全世界去重后的物种总数为
//!   `species_count + sapient_species.len()`，且永不超过
//!   [`ResolvedRecipe::species_cap`]；参见 [`build`]。
//!
//! 可自由新增字段（追加到末尾，保留各 derive）。
//!
//! # 确定性
//!
//! 恰好两条流，都落在主要星球的实体上：
//!
//! | 流 | 用途 | 消费者 |
//! |--------|---------|-------------|
//! | `Planet#(i+1)` | [`Purpose::Species`] | 每一次选择抽取 |
//! | `Planet#(i+1)` | [`Purpose::Biome`] | 每个智慧物种名一次 |
//!
//! 名字使用 `Purpose::Biome`，这样改动 `rules/naming.json`
//! （不同的音节库存、不同的模式权重）只会移动名字，
//! 不牵动其它任何东西：物种选择从不与名字解析器共用同一条流。这
//! 与 [`crate::layers`] 中的分配表一致，该表恰好给 L4
//! `Species` 和 `Biome` 两条。
//!
//! `Species` 流内部的抽取顺序（固定）：
//!
//! 1. 为请求的智慧物种数量做一次 `below(max_sapient_species)` —— **仅当**
//!    [`ResolvedRecipe::allow_sapient`] 为真、原型预设指定
//!    [`CountMode::Random`] 且 `max_sapient_species > 0` 时；
//! 2. 每个智慧物种的选择各做一次加权抽取；
//! 3. 按 [`Climate::zones`] 顺序逐气候区：为该区的目标数量做一次
//!    `below(max - min + 1)`，然后对每个真正被**放置**的物种各做一次加权抽取。
//!    无法放置的候选（见“食物网”）从不被抽取，因此一个区
//!    花 `1 + placed` 次抽取，而不是 `1 + target`。
//!
//! 即便该区一个也填不满，第 3 步的目标抽取依然会发生，因此流
//! 位置绝不单独取决于可放置性。这里没有墙钟、没有
//! `HashMap` 遍历（涉及的两个 map 都是内容包提供的 `BTreeMap`），
//! 也**没有浮点**：本模块读取的每个量（权重、基点、
//! 克质量）以及它计算的每个中间量都是整数，因此
//! 没有小数需要量化，本文件也不含任何 `f32`、
//! `f64`、[`crate::types::Fixed`] 或 libm 调用。
//!
//! # 选择公式
//!
//! 模板 `t` 对气候索引 `z` **可放置**，当且仅当它的
//! `habitat_tags` 中至少有一个栖息地满足 `habitat_climate_compat[habitat][z] > 0`；
//! 不可放置的模板永不会被选中。对可放置的模板，设
//!
//! ```text
//! best  = max over t.habitat_tags of habitat_climate_compat[h][z]   (1..=3)
//! h*    = the first habitat in t.habitat_tags reaching that maximum
//! spread = |{ h' : habitat_feeding_compat[h*][h'] == 1 }|            (0..=4)
//! delta = habitat_trophic_delta_bp[t.trophic_level][h*]              (bp, 0 if absent)
//! share = trophic_biomass_share_bp[t.trophic_level]                  (bp, 1000 if absent)
//!
//! compat_bp  = 1000 + 500 * (best - 1)                 -> 1000 / 1500 / 2000
//! trophic_bp = max(10000 + delta, 100)                 -> 100x the habitat's trophic fit
//! feeding_bp = 1000 + 250 * spread                     -> 1250 .. 2000
//! weight     = floor(t.weight * compat_bp * trophic_bp * share * feeding_bp / 10^10)
//! ```
//!
//! 于是 `t` 以权重 `weight` 进入该区的加权抽取，前提是
//! `t.weight > 0`。作者 `weight` 为 `<= 0` 的模板永不被抽取；
//! 随包发布的包只含正权重，因此这是一道保护，而非生效中的规则。
//! 各因子的作用如下：
//!
//! - `compat_bp` 奖励规则认定为更契合的栖息地/气候组合
//!   （文件用 0..3：0 = 不可能，3 = 理想）；
//! - `trophic_bp` 使用作者编写的逐栖息地营养级调整：顶级
//!   捕食者在空中更易维持（`apex.aerial = +800`），而
//!   分解者在土壤中容易、在冠层中不易（`decomposer.aerial = -2000`）；
//! - `share` 使用作者编写的生物量金字塔：生物量中有 4000 bp 是
//!   生产者、500 bp 是顶级捕食者，因此生产者模板天生比
//!   顶级捕食者模板更可能被选中，其余条件相同；
//! - `feeding_bp` 奖励广泛的取食范围 —— 既能取食自身
//!   栖息地、又能取食三个邻近栖息地的物种，比只能在
//!   栖身之处取食的物种更易存续。
//!
//! 除数 `10^10` 把结果保持在几千的量级（针对真实权重，
//! 随包发布的包约在 500..270000 之间），同时保证任何
//! `weight >= 1` 且各因子皆正的模板仍保持正整数
//! 权重，从而使写明的公式永不悄悄丢弃候选。中间乘积
//! 以 `i128` 计算，因此任何由 `i32` 权重和
//! 基点组成的包都不会使其溢出。
//!
//! # 食物网（构造上合法）
//!
//! 一个区的名册必须是真正能取食的网，而不是一堆碰巧共享同一气候的模板。
//! `rules/biosphere.json` 已经编写了该关系的两半：每个营养级
//! *供给*的猎物，以及每种食性*接受*的猎物：
//!
//! ```text
//! supplied prey   producer -> producer, primary_consumer -> herbivore,
//!                 secondary_consumer -> carnivore, apex -> carnivore,
//!                 decomposer -> detritus
//! accepted prey   diet_prey_matrix[template.diet][supplied code] == 1
//! ```
//!
//! 猎物列**按代码**查找，绝不按位置，因此一个以另一种顺序
//! 列出 `prey_codes` 的包仍会被正确读取；`validate_rules`
//! 仍要求每个代码都在场。因此，一个候选只有在区内已经持有它能吃的
//! 东西时，才能被放置到该区，L4 通过以下方式逐营养级递增地填充每个区
//! 来保证这一点：
//!
//! 1. 从游标处或其之后挑选第一个仍有可放置候选的营养级
//!    —— 生产者、然后初级消费者、然后次级
//!    消费者／顶级捕食者／分解者，在下一次挑选时回绕到生产者；
//! 2. 从该级的候选池中抽取一个候选，按上文“选择
//!    公式”加权；
//! 3. 记录它供给的猎物代码，并把游标前进一个营养级。
//!
//! 回绕正是让一个区被*生态地*填满、而非仅仅合法地填满的原因：
//! 目标为三时会产生一个生产者、一个食草动物和一个捕食者（一条真实的
//! 食物链），而不是三个生产者 —— 若无回绕，第一个区会耗尽
//! 整个目录的生产者，之后的每个区都会贫瘠。
//!
//! [`TrophicCode::Producer`] 不受猎物要求约束：生产者
//! 自行固定碳，因此只要栖息地/气候
//! 兼容性为正，它在任何区都可放置，包括空区。其它每个营养级
//! 都需要**在同一区中**有匹配的猎物代码，因此一个区若其唯一
//! 可放置模板都是捕食者，则获得零个物种：L4 拒绝生造一个
//! 没有猎物的捕食者，而不是编写一个非法的网。
//!
//! 这是一条逐区规则。智慧物种在任何区之前全局抽取，
//! 不属于任何区的网（见“智慧物种”）。
//!
//! 有一个值得点明的后果：一个区现在可能出于
//! *食物网*原因而非仅仅因为模板耗尽而达不到目标。这也就是下文
//! 同样的、写明了的降级 —— `ZoneRoster::target` 保留请求，
//! `species` 保留现实 —— 并且仍不是错误。
//!
//! # 降级（显式，绝不静默）
//!
//! - 一个区的可放置集合小于其目标时，会取**全部**可放置
//!   模板并停止：`ZoneRoster::target` 记录规则要求什么，
//!   `ZoneRoster::species` 记录世界实际拥有什么。
//! - 一个**没有**可放置模板的区贡献**零个**物种。这是一个
//!   合法结果（无空气或无菌的世界），不是错误。若每个
//!   区都产出零且没有智慧物种，[`Biosphere::has_life`]
//!   为 `false` —— 同样合法。L4 仅在*数据*
//!   不一致时返回错误（见 `validate_rules`）。
//! - 模板**全局**去重：一个模板 id 在世界中最多出现一次，
//!   因此后续区看到的是更小的可放置集合。区按
//!   [`Climate::zones`] 顺序遍历，所以先认领某模板的区保有它。
//! - [`ResolvedRecipe::species_cap`] 是去重物种总数上的硬上限。
//!   智慧物种先抽取，故先预留其预算；随后每个区取
//!   `min(target, remaining cap)`。
//!
//! 随包发布的 `habitat_climate_compat` 在每个气候
//! 列都有正值（仅 `subterranean x oceanic` 为 0），因此在随包发布的包里
//! 没有任何模板会完全不可放置 —— 零物种路径只能通过
//! 一个真正无菌的作者包触达，或通过某个行在世界各气候下
//! 皆为零的栖息地触达。模块文档之所以说明这一点，是因为
//! 否则读者会以为冰封世界完全无生命。
//!
//! # 智慧物种
//!
//! 候选是满足以下条件的模板：`can_be_sapient == true`、食性在
//! `sapience_rules.allowed_diets` 中、营养级在
//! `sapience_rules.allowed_trophic` 中，且
//! `size_grams.min >= sapience_rules.min_body_mass_g`。该比较刻意使用
//! `size_grams.min`：一个物种只有在连其**最轻**的
//! 成年个体都越过阈值时才合格，这是“智慧物种的最小体重”
//! 的保守读法，也不奖励那种只在其分布范围
//! 顶端才够大的模板。
//!
//! `sapience_rules.min_intelligence_bp` 在此无法求值：
//! [`SpeciesTemplate`] 没有智力字段，因此 `can_be_sapient` 是
//! “足够聪明”的作者代理。这是一个内容模型缺口，如实报告
//! 而非粉饰。
//!
//! 当原型预设的 `sapient_species_count_mode` 为 [`CountMode::Fixed`] 时，请求数量为
//! [`ResolvedRecipe::sapient_species_count`]；为 [`CountMode::Random`] 时，
//! 则是在 `1..=max_sapient_species` 内的均匀抽取。最终数量为
//! `min(requested, max_sapient_species, candidates, species_cap)`，
//! 按（作者模板权重）加权、无放回地抽取。智慧物种在
//! 任何区之前抽取，因此一个模板永不会既是智慧物种又是
//! 背景物种，智慧物种也不会被逐区抽取挤出。
//!
//! 派生特征 —— 绝不生造：
//!
//! - `manipulators` 为真，当且仅当模板具有 [`BodyPlanCode::Bilateral`] 或
//!   [`BodyPlanCode::Radial`] 体型。这两种体型给出一套一致的
//!   成对或序列附肢；[`BodyPlanCode::Amorphous`]、
//!   [`BodyPlanCode::Asymmetric`] 和 [`BodyPlanCode::Colonial`] 不提供可靠的
//!   可用于操作的肢体。
//! - `fire_use` 为 `manipulators && biochemistries contains
//!   [`BiochemistryCode::CarbonWater`]`。用火需要操作器来
//!   照管，也需要水基化学才有可燃烧之物；硅-氨或
//!   奇异化学的智慧物种没有作者给出的理由去使用燃烧。
//!
//! # 已校验但未使用
//!
//! `rules/biosphere.json` 还带有 `diet_codes` 和 `trophic_codes`（仅用作
//! 级序以及上文的猎物代码映射），以及
//! `producer_grounded_rule`。最后一个被接受，但在当前版本
//! 未应用：它描述生产者的能量预算如何在栖息地之间变化，
//! 而选择公式已通过 `compat_bp` 和
//! `feeding_bp` 近似了这一点；再应用它会重复计算栖息地契合度。这些表的
//! 每一个仍会做形状校验，因此一个各表与自身代码列表相互矛盾的包
//! 会在此大声失败，而不是产出悄悄偏斜的
//! 名册。`diet_prey_matrix`、`prey_codes` 和 `habitat_feeding_compat` 会被
//! 真正读取 —— 分别由上文食物网和 `feeding_bp` 使用。
//!
//! # 实现时发现的内容注意事项（此处未修复）
//!
//! 1. `habitat_climate_compat` 在每个气候列都有正值
//!    （仅 `subterranean x oceanic` 为 0），因此用随包发布的包
//!    无法触达“没有可放置模板”的区；该路径需要一个作者编写的
//!    无菌包。
//! 2. 目录含七个生产者和八个消费者/分解者模板，
//!    且生产者全局去重，因此星球的全部初级
//!    生产量会在最先认领它的几个区里耗尽。后续区可能因缺少
//!    生产者而贫瘠，即便其气候宜人 ——
//!    这是内容压力，不是缺失的规则。
//! 3. `species_count_by_climate` 抽取较小的目标（最湿的区为 3..=6）；
//!    这十五个区的总和为 52，因此默认的
//!    [`crate::config::DEFAULT_SPECIES_CAP`] 64 留有余量，上限只对
//!    刻意要求更贫瘠生物圈的配方才生效。
//! 4. 三个随包发布的模板 `can_be_sapient == true`
//!    （`sapient_precursor`、`abyssal_hunter`、`apex_beast`），因此 `high_fantasy`
//!    对两个智慧物种的请求可达；`max_sapient_species = 8` 仍
//!    不可达。

use serde::{Deserialize, Serialize};
use world_content::{
    BiochemistryCode, BiosphereRules, BodyPlanCode, ChannelId, ClimateCode, CountMode, DietCode,
    HabitatCode, PreyCode, SapienceRules, SpeciesTemplate, TrophicCode,
};
use world_rng::{Purpose, RngStream};

use crate::config::ResolvedRecipe;
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::celestial::CelestialSystem;
use crate::layers::climate::{Climate, ClimateKind};
use crate::layers::geology::Geology;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, layer_key, planet_entity};
use crate::naming::{NameResolver, NamingError};
use crate::types::Layer;

/// 本层各表所来自的规则文档。
const RULES_PATH: &str = "rules/biosphere.json";

/// 物种目录，用于“被选中的 id 必须存在”这一校验。
const SPECIES_PATH: &str = "templates/species.json";

/// 命名规则，用于名字抽取失败时的错误归因。
const NAMING_PATH: &str = "rules/naming.json";

/// 规范气候顺序，等同于 [`ClimateKind::ALL`]，也等同于
/// `rules/biosphere.json` 的 `climate_codes`。
///
/// 包中每张逐气候表都按此顺序索引；若某个包以任何其它顺序
/// 列出代码，会被 [`validate_rules`] 拒绝，而不是
/// 用错误的列去读取。
const CLIMATE_ORDER: [ClimateCode; 15] = [
    ClimateCode::TropicalRainforest,
    ClimateCode::TropicalMonsoon,
    ClimateCode::TropicalSavanna,
    ClimateCode::DesertHot,
    ClimateCode::DesertCold,
    ClimateCode::Steppe,
    ClimateCode::Mediterranean,
    ClimateCode::HumidSubtropical,
    ClimateCode::Oceanic,
    ClimateCode::ContinentalHumid,
    ClimateCode::ContinentalDry,
    ClimateCode::Subarctic,
    ClimateCode::Tundra,
    ClimateCode::IceCap,
    ClimateCode::Highland,
];

/// 规范栖息地顺序：`habitat_climate_compat` 与
/// `habitat_feeding_compat` 的行序，也是包中 `habitat_codes` 的顺序。
const HABITAT_ORDER: [HabitatCode; 4] = [
    HabitatCode::Aquatic,
    HabitatCode::Aerial,
    HabitatCode::Terrestrial,
    HabitatCode::Subterranean,
];

/// 把四个基点因子折算为抽取权重的除数。
///
/// 参见模块级的“选择公式”：四个因子是三个 bp 值加
/// 一个由计数导出的 bp 值，因此 `bp^4 / 10^10` 使结果保持在
/// 几千的量级，并对任何 `weight >= 1` 的模板严格为正。
const WEIGHT_DIVISOR: i128 = 10_000_000_000;

/// 一个整体的基点数，仅在权重公式内部使用。
const BP_SCALE: i64 = 10_000;

/// L4 输出：主要星球的生物圈。
///
/// 字段顺序即编码顺序：只追加，绝不重排。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Biosphere {
    /// 非智慧物种数量，对所有区求和。
    ///
    /// 全世界去重后的物种总数为
    /// `species_count + sapient_species.len()`；永不超过
    /// [`ResolvedRecipe::species_cap`]。构造上它等于
    /// [`Self::zones`] 各长度之和 —— 物种本身正存放在 [`Self::zones`] 中。
    pub species_count: u32,
    /// 智慧物种，按发现顺序排列。当
    /// [`crate::config::ResolvedRecipe::allow_sapient`] 为 false 时为空。
    pub sapient_species: Vec<SapientTraits>,
    /// 逐区物种组成，每个 [`Climate::zones`] 条目对应一项，且顺序相同。
    ///
    /// 这正是上面那个计数只做汇总的物种表：CAP-013 和
    /// 世界预览需要知道*哪些*物种住在*哪里*，而食物网
    /// 规则是按区生效的。构造上 `species_count == sum(zones[*].species.len())`
    /// 成立。智慧物种不属于任何一个区 —— 智慧物种是
    /// 全局抽取的，在填充各区之前（见 [`build`]）。
    pub zones: Vec<ZoneRoster>,
}

impl Biosphere {
    /// 是否根本存在生命 —— L1 `life_exists` 的**唯一**事实来源。
    #[must_use]
    pub fn has_life(&self) -> bool {
        self.species_count > 0 || !self.sapient_species.is_empty()
    }

    /// 第一个智慧物种（若有）—— L5 在其之上构建文明。
    #[must_use]
    pub fn first_sapient(&self) -> Option<&SapientTraits> {
        self.sapient_species.first()
    }
}

/// 上层各层会消费的一个智慧物种的特征。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SapientTraits {
    /// 显示名，使用世界的语言。
    pub common_name: String,
    /// 该物种是否掌控火。
    pub fire_use: bool,
    /// 该物种是否拥有能使用工具的操作器。
    pub manipulators: bool,
}

/// 一个气候区的物种选择。
///
/// 属于冻结输出（[`Biosphere::zones`]），也是 [`plan_roster`] 的
/// 返回值，因此逐区选择规则可以直接断言，
/// 而不必从全世界计数中推断。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneRoster {
    /// 该区的气候种类。它在逐气候表中的索引，就是该种类在
    /// [`ClimateKind::ALL`] 中的位置，与 `rules/biosphere.json` 的
    /// `climate_codes` 顺序相同（每次构建都会校验）。
    pub kind: ClimateKind,
    /// 规则要求的物种数量，尚未应用可放置性与全局
    /// 上限。
    pub target: u32,
    /// 为本区选中的模板 id，按抽取顺序排列。
    pub species: Vec<String>,
    /// [`Self::species`] 中每一项的营养级角色，顺序相同。
    ///
    /// 刻意用平行向量而非结构体字段：`species` 是预览和测试已读取的冻结形状，
    /// 而这两个向量由同一个 `chosen` 列表生成，因此二者
    /// 不可能不一致。过去这个角色在这里被整个丢弃 —— 每个世界进入
    /// 模拟时每个物种都是 `trophic_code: 0`（JOB-0080）—— 尽管食物网规则
    /// 正是由这个角色构建的。
    ///
    /// 追加在 `species` 之后：字段顺序即编码顺序。
    pub roles: Vec<TrophicCode>,
}

/// 一个世界选定后的物种名册，名字尚未渲染。
///
/// 由 [`plan_roster`] 生成、由 [`build`] 消费；之所以暴露出来，是为了让测试（以及
/// UI 预览）能看到 [`Biosphere`] 只做计数的逐区组成。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roster {
    /// 智慧物种的模板 id，按选择顺序排列。
    pub sapients: Vec<String>,
    /// 逐区选择，按 [`Climate::zones`] 顺序排列。
    pub zones: Vec<ZoneRoster>,
}

impl Roster {
    /// 所有区合起来选中的非智慧物种总数。
    #[must_use]
    pub fn species_count(&self) -> u32 {
        self.zones
            .iter()
            .map(|zone| zone.species.len())
            .sum::<usize>()
            .try_into()
            .unwrap_or(u32::MAX)
    }
}

/// 构建 L4。
///
/// 选择由 [`plan_roster`] 决定；本函数添加冻结输出在模板 id 之外所需的
/// 两样东西：智慧物种的名字（从 `Purpose::Biome` 流抽取，每个一次，
/// 按名册顺序），以及派生的 `fire_use` / `manipulators` 特征。非智慧物种
/// 保留其模板 id（列在 [`Biosphere::zones`] 中）但不命名：
/// L4 以上没有任何东西消费背景物种的名字，而给每个物种一个名字
/// 会把解析器耗费在无人读取的输出上。
///
/// `meta` 与 `geology` 仅为签名稳定而接受；在当前版本中没有任何 L0/L2 值
/// 进入选择。
///
/// # 错误
///
/// 当 `rules/biosphere.json` 或 `templates/species.json` 与自身或与编译内置的
/// `CLIMATE_ORDER` / `HABITAT_ORDER` 不一致，或某个被选中的模板 id
/// 在目录中缺失时，返回 [`GenError::Content`]；
/// 当 L1 未产出主要星球时返回 [`GenError::Invariant`]；
/// 当抽取流耗尽时返回 [`GenError::Rng`]。
pub fn build(
    recipe: &ResolvedRecipe,
    _meta: &MetaPhysics,
    celestial: &CelestialSystem,
    _geology: &Geology,
    climate: &Climate,
    content: &ResolvedContent<'_>,
) -> Result<Biosphere, GenError> {
    let roster = plan_roster(recipe, celestial, climate, content)?;
    let mut sapient_species = Vec::with_capacity(roster.sapients.len());

    // 惰性：没有智慧物种的世界根本不需要名字，因此一张损坏的命名
    // 文档不应让一个永远读不到它的世界失败。
    if !roster.sapients.is_empty() {
        let resolver = NameResolver::new(content).map_err(naming_error)?;
        let entity = planet_entity(usize::from(celestial.primary_planet_index));
        let mut names = RngStream::new(layer_key(
            recipe.layer_seeds.planet.get(),
            entity,
            Purpose::Biome,
            0,
        ));
        for id in &roster.sapients {
            let template = template_by_id(content, id)?;
            let common_name = resolver
                .generate(ChannelId::SpeciesName, &mut names)
                .map_err(naming_error)?;
            sapient_species.push(SapientTraits {
                common_name,
                fire_use: uses_fire(template),
                manipulators: has_manipulators(template),
            });
        }
    }

    Ok(Biosphere {
        species_count: roster.species_count(),
        sapient_species,
        zones: roster.zones,
    })
}

/// 规划世界物种名册，不渲染任何名字。
///
/// 这就是 L4 决策逻辑的全部：校验内容包、抽取智慧物种
/// 数量与智慧物种，然后按顺序遍历各气候区，用其可放置且
/// 尚未使用的模板填充每一个区。[`build`] 对它进行封装。
///
/// # 错误
///
/// 与 [`build`] 相同的数据与 RNG 错误，去掉命名相关的。
pub fn plan_roster(
    recipe: &ResolvedRecipe,
    celestial: &CelestialSystem,
    climate: &Climate,
    content: &ResolvedContent<'_>,
) -> Result<Roster, GenError> {
    validate_rules(content.biosphere)?;

    if celestial.primary_planet().is_none() {
        return Err(GenError::Invariant {
            layer: Layer::Biosphere,
            rule: "L1 always produces a primary planet",
        });
    }

    let rules = content.biosphere;
    let species = content.species;
    let entity = planet_entity(usize::from(celestial.primary_planet_index));
    let mut draws = Draws::open(
        recipe.layer_seeds.planet,
        entity,
        Purpose::Species,
        Layer::Biosphere,
    );

    // 一张共享的已认领模板表：先智慧物种，再逐区抽取，均按
    // 抽取顺序，因此“每个 world 中一个 id 至多一次”无需二次查找。
    let mut used = vec![false; species.len()];

    // --- 1. 智慧物种 ---------------------------------------------------------
    let sapience = &rules.sapience_rules;
    let requested = if recipe.allow_sapient {
        match content.archetype.preset.sapient_species_count_mode {
            CountMode::Fixed => u32::from(recipe.sapient_species_count),
            CountMode::Random => {
                let ceiling = u32::from(sapience.max_sapient_species);
                if ceiling == 0 {
                    0
                } else {
                    // 如文档所述，在 `1..=ceiling` 内均匀抽取。
                    1 + draws.below(ceiling)?
                }
            }
        }
    } else {
        0
    };

    let candidates = sapient_candidates(species, sapience);
    let limit = requested
        .min(u32::from(sapience.max_sapient_species))
        .min(u32::try_from(candidates.len()).unwrap_or(u32::MAX))
        .min(u32::from(recipe.species_cap));

    let mut sapients: Vec<usize> = Vec::new();
    while u32::try_from(sapients.len()).unwrap_or(u32::MAX) < limit {
        let pool: Vec<Candidate> = candidates
            .iter()
            .copied()
            .filter(|index| !used[*index])
            .filter_map(|index| {
                let weight = u64::try_from(species[index].weight).unwrap_or(0);
                (weight > 0).then_some(Candidate {
                    template_index: index,
                    weight,
                })
            })
            .collect();
        let Some(index) = weighted_pick(&mut draws, &pool)? else {
            break;
        };
        used[index] = true;
        sapients.push(index);
    }

    // --- 2. 逐区物种 ---------------------------------------------------------
    let mut remaining_cap = u32::from(recipe.species_cap)
        .saturating_sub(u32::try_from(sapients.len()).unwrap_or(u32::MAX));
    let mut zones = Vec::with_capacity(climate.zones.len());
    for zone in &climate.zones {
        let zone_index = climate_index(zone.kind);
        let range = rules
            .species_count_by_climate
            .get(zone_index)
            .copied()
            .ok_or_else(|| {
                content_error(format!(
                    "`species_count_by_climate` has no entry {zone_index} for climate `{kind}`",
                    kind = zone.kind.as_str()
                ))
            })?;

        // 每个区固定做一次抽取：目标不取决于可放置性。
        let span = range.max - range.min + 1;
        let target = range.min + draws.below(span)?;
        let take = target.min(remaining_cap);

        // 按营养级顺序填充该区，每次抽取仅在该区已持有该选择能吃的
        // 东西后才进行（模块文档“食物网”）。`prey` 是本区已存在的猎物
        // 代码；`cursor` 是首先尝试的营养级。
        let mut prey: Vec<PreyCode> = Vec::new();
        let mut chosen: Vec<usize> = Vec::new();
        let mut cursor = 0_usize;
        while u32::try_from(chosen.len()).unwrap_or(u32::MAX) < take {
            let Some((index, stage)) =
                place_next(species, rules, zone_index, &used, &prey, cursor, &mut draws)?
            else {
                // 任何营养级都没有可放置的模板了：候选少于
                // 目标所求，或该网无法再扩展。这是写明了的
                // 降级，不是错误。
                break;
            };
            used[index] = true;
            prey.push(supplied_prey(species[index].trophic_level));
            chosen.push(index);
            cursor = (stage + 1) % TROPHIC_STAGES;
        }

        remaining_cap =
            remaining_cap.saturating_sub(u32::try_from(chosen.len()).unwrap_or(u32::MAX));
        zones.push(ZoneRoster {
            kind: zone.kind,
            target,
            species: chosen
                .iter()
                .map(|index| species[*index].id.clone())
                .collect(),
            roles: chosen
                .iter()
                .map(|index| species[*index].trophic_level)
                .collect(),
        });
        // 两个平行向量必须同长：它们由同一个 `chosen` 列表生成，读者按索引取角色。
        debug_assert_eq!(
            zones.last().map_or(0, |zone| zone.species.len()),
            zones.last().map_or(0, |zone| zone.roles.len()),
            "the per-zone species and roles vectors must stay in step"
        );
    }

    Ok(Roster {
        sapients: sapients
            .iter()
            .map(|index| species[*index].id.clone())
            .collect(),
        zones,
    })
}

/// 一个可放置模板及其抽取权重。
///
/// 对到达 [`weighted_pick`] 的候选，`weight` 恒为 `>= 1`。
struct Candidate {
    /// 在 [`ResolvedContent::species`] 中的索引。
    template_index: usize,
    /// 未归一化的整数权重，见模块级公式。
    weight: u64,
}

/// `kind` 在 [`CLIMATE_ORDER`]（等同于 [`ClimateKind::ALL`]）中的索引。
///
/// 用普通 `match` 而非判别式转换：该映射是本层自有的冻结表，
/// 而枚举顺序并不是 ABI 承诺。
fn climate_index(kind: ClimateKind) -> usize {
    match kind {
        ClimateKind::TropicalRainforest => 0,
        ClimateKind::TropicalMonsoon => 1,
        ClimateKind::TropicalSavanna => 2,
        ClimateKind::DesertHot => 3,
        ClimateKind::DesertCold => 4,
        ClimateKind::Steppe => 5,
        ClimateKind::Mediterranean => 6,
        ClimateKind::HumidSubtropical => 7,
        ClimateKind::Oceanic => 8,
        ClimateKind::ContinentalHumid => 9,
        ClimateKind::ContinentalDry => 10,
        ClimateKind::Subarctic => 11,
        ClimateKind::Tundra => 12,
        ClimateKind::IceCap => 13,
        ClimateKind::Highland => 14,
    }
}

/// `habitat` 在 [`HABITAT_ORDER`] 中的行索引。
fn habitat_index(habitat: HabitatCode) -> usize {
    match habitat {
        HabitatCode::Aquatic => 0,
        HabitatCode::Aerial => 1,
        HabitatCode::Terrestrial => 2,
        HabitatCode::Subterranean => 3,
    }
}

/// `template` 对 `zone_index` 的最佳栖息地/气候契合度。
///
/// 当没有任何栖息地标签达到正的兼容性时返回 `None`，这正是
/// “对本区不可放置”的条件（模块规则 4）。平局按模板自身的标签顺序
/// 打破，因此结果是确定的。
fn best_compatibility(
    template: &SpeciesTemplate,
    rules: &BiosphereRules,
    zone_index: usize,
) -> Option<(i8, HabitatCode)> {
    let mut best: Option<(i8, HabitatCode)> = None;
    for habitat in &template.habitat_tags {
        // 格式不良的行会被 `validate_rules` 拒绝；此处跳过，可避免一行过短或
        // 缺失时掩盖掉另一个*不同的*、确实契合的栖息地标签。
        let Some(row) = rules.habitat_climate_compat.get(habitat_index(*habitat)) else {
            continue;
        };
        let Some(&compat) = row.get(zone_index) else {
            continue;
        };
        if best.is_none_or(|(current, _)| compat > current) {
            best = Some((compat, *habitat));
        }
    }
    best.filter(|(compat, _)| *compat > 0)
}

/// 该物种从 `habitat` 出发能取食的栖息地数量（含其自身）。
///
/// `habitat_feeding_compat[from][to] == 1` 表示栖息于 `from` 的物种能在
/// `to` 取食；该计数即物种的取食范围。
fn feeding_spread(rules: &BiosphereRules, habitat: HabitatCode) -> i64 {
    let Some(row) = rules.habitat_feeding_compat.get(habitat_index(habitat)) else {
        return 0;
    };
    i64::try_from(row.iter().filter(|value| **value == 1).count()).unwrap_or(0)
}

/// 一个可放置的 `(template, zone)` 组合的抽取权重；见模块文档。
///
/// `0` 表示“永不抽取”，仅源于作者编写的非正
/// [`SpeciesTemplate::weight`]。
fn adjusted_weight(
    template: &SpeciesTemplate,
    rules: &BiosphereRules,
    compat: i8,
    habitat: HabitatCode,
) -> u64 {
    if template.weight <= 0 {
        return 0;
    }

    let compat_bp = 1_000 + 500 * (i64::from(compat) - 1);
    let delta_bp = rules
        .habitat_trophic_delta_bp
        .get(&template.trophic_level)
        .and_then(|per_habitat| per_habitat.get(&habitat))
        .copied()
        .unwrap_or(0);
    let trophic_bp = (BP_SCALE + i64::from(delta_bp)).max(100);
    let share_bp = i64::from(
        rules
            .trophic_biomass_share_bp
            .get(&template.trophic_level)
            .copied()
            .unwrap_or(1_000),
    )
    .max(1);
    let feeding_bp = 1_000 + 250 * feeding_spread(rules, habitat);

    let numerator = i128::from(template.weight)
        * i128::from(compat_bp)
        * i128::from(trophic_bp)
        * i128::from(share_bp)
        * i128::from(feeding_bp);
    u64::try_from(numerator / WEIGHT_DIVISOR).unwrap_or(u64::MAX)
}

/// 一个区被填充所经的营养级数量，按放置顺序。
const TROPHIC_STAGES: usize = 3;

/// 填充区时模板参与竞争的营养级：生产者，然后
/// 初级消费者，然后是所有吃消费者的（模块文档“食物
/// 网”）。
fn trophic_stage(trophic: TrophicCode) -> usize {
    match trophic {
        TrophicCode::Producer => 0,
        TrophicCode::PrimaryConsumer => 1,
        TrophicCode::SecondaryConsumer | TrophicCode::Apex | TrophicCode::Decomposer => 2,
    }
}

/// 该营养级的物种供给捕食者的猎物代码。
///
/// 这就是 `prey_codes` 所编写的映射，只声明一次，使食物网规则拥有
/// 唯一定义：食草动物是食肉动物所吃之物，碎屑是
/// 分解者留下的东西。之所以公开，是为了让 `tests/layers_l4_biosphere.rs` 中的
/// 食物网断言绑定到这个定义，而不是
/// 绑定到它的第二份副本。
pub fn supplied_prey(trophic: TrophicCode) -> PreyCode {
    match trophic {
        TrophicCode::Producer => PreyCode::Producer,
        TrophicCode::PrimaryConsumer => PreyCode::Herbivore,
        TrophicCode::SecondaryConsumer | TrophicCode::Apex => PreyCode::Carnivore,
        TrophicCode::Decomposer => PreyCode::Detritus,
    }
}

/// 角色所占据的营养级，即模拟在
/// [`SpeciesRecord`](../../world_sim/state/struct.SpeciesRecord.html) 中记录的值。
///
/// 之所以公开，是为了让 `app-api` 能把生成器的角色带入世界状态而不必直接依赖
/// `world-content`（它已经在读 `ZoneRoster`），并让营养级的定义只存在于
/// 一处，而不是被每个读者各自重新匹配。
#[must_use]
pub fn trophic_level(trophic: TrophicCode) -> u8 {
    trophic.level()
}

/// 在当场所存在的猎物代码为 `prey` 时，`template` 是否可被放置。
///
/// 生产者自行固定碳，无需猎物；其它每个营养级都需要
/// 区中有一个作者认可的猎物，这正是使名册在构造上（而非
/// 靠运气）成为合法食物网的原因（模块文档“食物网”）。
fn can_feed(template: &SpeciesTemplate, rules: &BiosphereRules, prey: &[PreyCode]) -> bool {
    if template.trophic_level == TrophicCode::Producer {
        return true;
    }
    let Some(row) = rules
        .diet_codes
        .iter()
        .position(|code| *code == template.diet)
        .and_then(|row| rules.diet_prey_matrix.get(row))
    else {
        // `validate_rules` 会拒绝未覆盖所有食性的矩阵；此处缺失一行
        // 只可能意味着某张表在校验之后被改动了。
        return false;
    };
    prey.iter().any(|code| {
        rules
            .prey_codes
            .iter()
            .position(|candidate| candidate == code)
            .and_then(|column| row.get(column))
            .is_some_and(|value| *value == 1)
    })
}

/// 某气候区、某营养级下可放置、未被认领的候选。
fn stage_candidates(
    species: &[SpeciesTemplate],
    rules: &BiosphereRules,
    zone_index: usize,
    used: &[bool],
    prey: &[PreyCode],
    stage: usize,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (index, template) in species.iter().enumerate() {
        if used[index] || trophic_stage(template.trophic_level) != stage {
            continue;
        }
        let Some((compat, habitat)) = best_compatibility(template, rules, zone_index) else {
            continue;
        };
        let weight = adjusted_weight(template, rules, compat, habitat);
        if weight == 0 || !can_feed(template, rules, prey) {
            continue;
        }
        out.push(Candidate {
            template_index: index,
            weight,
        });
    }
    out
}

/// 在一个区里放置一个物种：从 `cursor` 起回绕，取第一个有可放置
/// 候选的营养级，转满一圈后停止。
///
/// 返回模板索引及它被抽取的营养级（调用方随后把游标推过该
/// 营养级）。`None` 表示该区无法再被*任何*营养级
/// 扩展。
fn place_next(
    species: &[SpeciesTemplate],
    rules: &BiosphereRules,
    zone_index: usize,
    used: &[bool],
    prey: &[PreyCode],
    cursor: usize,
    draws: &mut Draws,
) -> Result<Option<(usize, usize)>, GenError> {
    for offset in 0..TROPHIC_STAGES {
        let stage = (cursor + offset) % TROPHIC_STAGES;
        let pool = stage_candidates(species, rules, zone_index, used, prey, stage);
        if pool.is_empty() {
            continue;
        }
        if let Some(index) = weighted_pick(draws, &pool)? {
            return Ok(Some((index, stage)));
        }
    }
    Ok(None)
}

/// 按权重比例抽取一个候选（没有剩余时返回 `None`）。
///
/// 抽取宽度用 `u32`，因为这是 [`Draws::below`] 所接受的类型；权重之和
/// 超过 `u32::MAX` 时会先按比例缩放回范围内。真实内容包
/// 远不会接近（随包发布的名册总和约 10^6），因此该缩放只是
/// 防范病态的目录，并不会改变任何真实世界。
fn weighted_pick(draws: &mut Draws, candidates: &[Candidate]) -> Result<Option<usize>, GenError> {
    if candidates.is_empty() {
        return Ok(None);
    }
    let total: u128 = candidates.iter().map(|c| u128::from(c.weight)).sum();
    if total == 0 {
        return Ok(None);
    }

    let mut weights: Vec<u64> = candidates.iter().map(|c| c.weight).collect();
    if total > u128::from(u32::MAX) {
        let ceiling = u128::from(u32::MAX);
        for weight in &mut weights {
            let scaled = (u128::from(*weight) * ceiling / total).max(1);
            *weight = u64::try_from(scaled).unwrap_or(u64::MAX);
        }
    }

    let width = weights
        .iter()
        .copied()
        .fold(0_u64, u64::saturating_add)
        .min(u64::from(u32::MAX));
    let width = u32::try_from(width).unwrap_or(u32::MAX).max(1);
    let draw = u64::from(draws.below(width)?);

    let mut cumulative = 0_u64;
    for (position, weight) in weights.iter().enumerate() {
        cumulative = cumulative.saturating_add(*weight);
        if draw < cumulative {
            return Ok(Some(candidates[position].template_index));
        }
    }
    // 仅在因病态目录而把宽度钳制时可达：最重的剩余
    // 尾部吸收被截断的抽取。
    Ok(candidates.last().map(|candidate| candidate.template_index))
}

/// 可能成为智慧物种的模板索引，按目录顺序。
fn sapient_candidates(species: &[SpeciesTemplate], sapience: &SapienceRules) -> Vec<usize> {
    species
        .iter()
        .enumerate()
        .filter(|(_, template)| template.can_be_sapient)
        .filter(|(_, template)| sapience.allowed_diets.contains(&template.diet))
        .filter(|(_, template)| sapience.allowed_trophic.contains(&template.trophic_level))
        .filter(|(_, template)| template.size_grams.min >= sapience.min_body_mass_g)
        .map(|(index, _)| index)
        .collect()
}

/// 模板的体型是否赋予其操作器（见模块文档）。
fn has_manipulators(template: &SpeciesTemplate) -> bool {
    template
        .body_plans
        .iter()
        .any(|plan| matches!(plan, BodyPlanCode::Bilateral | BodyPlanCode::Radial))
}

/// 模板是否同时具备操作器与水基化学。
fn uses_fire(template: &SpeciesTemplate) -> bool {
    has_manipulators(template)
        && template
            .biochemistries
            .contains(&BiochemistryCode::CarbonWater)
}

/// 在目录中查找一个被选中的模板 id。
fn template_by_id<'a>(
    content: &'a ResolvedContent<'_>,
    id: &str,
) -> Result<&'a SpeciesTemplate, GenError> {
    content
        .species
        .iter()
        .find(|template| template.id == id)
        .ok_or_else(|| {
            GenError::content(
                SPECIES_PATH,
                format!(
                    "the biosphere selected template `{id}`, which the catalog does not define"
                ),
            )
        })
}

/// 把一次命名失败归因到命名规则文档。
///
/// [`NamingError`] 没有路径访问器，且它已在自己的消息中指明出错的
/// 文档、id 或 channel，因此本层报告本层所读取的文档，
/// 并原样转发原因。
fn naming_error(source: NamingError) -> GenError {
    GenError::content(NAMING_PATH, source.to_string())
}

/// 一处 `rules/biosphere.json` 不一致，归因到该文档。
fn content_error(reason: impl Into<String>) -> GenError {
    GenError::content(RULES_PATH, reason)
}

/// 针对内容包某表与本层顺序之间位置不匹配的错误。
fn order_error(table: &str, position: usize, found: &str, expected: &str) -> GenError {
    content_error(format!(
        "`{table}[{position}]` is `{found}`, but this generator indexes that table by \
         `{expected}` at position {position}"
    ))
}

/// 校验 L4 读取的每一张表，每次构建执行一次。
///
/// 要点是让内容包与编译内置顺序之间的位置不一致变成一次
/// 大声失败，而不是一个悄悄出错的世界：每张逐气候表的索引 `i`
/// 必须对应 [`CLIMATE_ORDER`]`[i]`，每一条逐
/// 栖息地的行必须对应 [`HABITAT_ORDER`]`[i]`。形状也会校验
/// （矩阵宽度、代码列表是否匹配、生物量金字塔是否合计 100%）。
///
/// # 错误
///
/// [`GenError::Content`]，指明出错的表与位置。
fn validate_rules(rules: &BiosphereRules) -> Result<(), GenError> {
    // --- 代码列表 -------------------------------------------------------------
    if rules.climate_codes.len() != CLIMATE_ORDER.len() {
        return Err(content_error(format!(
            "`climate_codes` has {} entries, this generator knows {} climates",
            rules.climate_codes.len(),
            CLIMATE_ORDER.len()
        )));
    }
    for (position, code) in rules.climate_codes.iter().enumerate() {
        if *code != CLIMATE_ORDER[position] {
            return Err(order_error(
                "climate_codes",
                position,
                &format!("{code:?}"),
                &format!("{:?}", CLIMATE_ORDER[position]),
            ));
        }
    }

    if rules.habitat_codes.len() != HABITAT_ORDER.len() {
        return Err(content_error(format!(
            "`habitat_codes` has {} entries, this generator knows {} habitats",
            rules.habitat_codes.len(),
            HABITAT_ORDER.len()
        )));
    }
    for (position, code) in rules.habitat_codes.iter().enumerate() {
        if *code != HABITAT_ORDER[position] {
            return Err(order_error(
                "habitat_codes",
                position,
                &format!("{code:?}"),
                &format!("{:?}", HABITAT_ORDER[position]),
            ));
        }
    }

    check_code_list("diet_codes", rules.diet_codes.len(), 3, || {
        rules.diet_codes.contains(&DietCode::Herbivore)
            && rules.diet_codes.contains(&DietCode::Carnivore)
            && rules.diet_codes.contains(&DietCode::Omnivore)
    })?;
    check_code_list("prey_codes", rules.prey_codes.len(), 5, || {
        rules.prey_codes.contains(&PreyCode::Producer)
            && rules.prey_codes.contains(&PreyCode::Herbivore)
            && rules.prey_codes.contains(&PreyCode::Carnivore)
            && rules.prey_codes.contains(&PreyCode::Omnivore)
            && rules.prey_codes.contains(&PreyCode::Detritus)
    })?;
    check_code_list("trophic_codes", rules.trophic_codes.len(), 5, || {
        rules.trophic_codes.contains(&TrophicCode::Producer)
            && rules.trophic_codes.contains(&TrophicCode::PrimaryConsumer)
            && rules
                .trophic_codes
                .contains(&TrophicCode::SecondaryConsumer)
            && rules.trophic_codes.contains(&TrophicCode::Decomposer)
            && rules.trophic_codes.contains(&TrophicCode::Apex)
    })?;

    // --- 矩阵 -----------------------------------------------------------------
    check_matrix(
        "habitat_climate_compat",
        &rules.habitat_climate_compat,
        HABITAT_ORDER.len(),
        CLIMATE_ORDER.len(),
    )?;
    check_matrix(
        "habitat_feeding_compat",
        &rules.habitat_feeding_compat,
        HABITAT_ORDER.len(),
        HABITAT_ORDER.len(),
    )?;
    check_matrix(
        "diet_prey_matrix",
        &rules.diet_prey_matrix,
        rules.diet_codes.len(),
        rules.prey_codes.len(),
    )?;

    // --- 逐气候物种预算 -------------------------------------------------------
    if rules.species_count_by_climate.len() != CLIMATE_ORDER.len() {
        return Err(content_error(format!(
            "`species_count_by_climate` has {} entries, this generator knows {} climates",
            rules.species_count_by_climate.len(),
            CLIMATE_ORDER.len()
        )));
    }
    for (position, range) in rules.species_count_by_climate.iter().enumerate() {
        if range.min > range.max {
            return Err(content_error(format!(
                "`species_count_by_climate[{position}]` has min {} above max {}",
                range.min, range.max
            )));
        }
    }

    // --- 生物量金字塔 ---------------------------------------------------------
    let mut biomass_sum = 0_i64;
    for trophic in [
        TrophicCode::Producer,
        TrophicCode::PrimaryConsumer,
        TrophicCode::SecondaryConsumer,
        TrophicCode::Decomposer,
        TrophicCode::Apex,
    ] {
        let share = rules
            .trophic_biomass_share_bp
            .get(&trophic)
            .copied()
            .ok_or_else(|| {
                content_error(format!(
                    "`trophic_biomass_share_bp` has no entry for `{trophic:?}`"
                ))
            })?;
        if share < 0 {
            return Err(content_error(format!(
                "`trophic_biomass_share_bp.{trophic:?}` is negative ({share})"
            )));
        }
        biomass_sum += i64::from(share);
    }
    if biomass_sum != BP_SCALE {
        return Err(content_error(format!(
            "`trophic_biomass_share_bp` sums to {biomass_sum} bp, not {} bp",
            BP_SCALE
        )));
    }

    Ok(())
}

/// 校验一张代码列表：长度精确，且“每个已知代码都在场”。
fn check_code_list(
    table: &str,
    length: usize,
    expected: usize,
    covers_all: impl FnOnce() -> bool,
) -> Result<(), GenError> {
    if length != expected {
        return Err(content_error(format!(
            "`{table}` has {length} entries, this generator knows {expected}"
        )));
    }
    if !covers_all() {
        return Err(content_error(format!(
            "`{table}` does not list every code this generator knows"
        )));
    }
    Ok(())
}

/// 按预期形状校验一个 `i8` 的 `rows x columns` 矩阵。
fn check_matrix(
    table: &str,
    matrix: &[Vec<i8>],
    rows: usize,
    columns: usize,
) -> Result<(), GenError> {
    if matrix.len() != rows {
        return Err(content_error(format!(
            "`{table}` has {} rows, expected {rows}",
            matrix.len()
        )));
    }
    for (position, row) in matrix.iter().enumerate() {
        if row.len() != columns {
            return Err(content_error(format!(
                "`{table}[{position}]` has {} columns, expected {columns}",
                row.len()
            )));
        }
    }
    Ok(())
}
