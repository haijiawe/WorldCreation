//! 从生成的 [`WorldOutput`] 到可运行的 [`WorldState`]，以及两者之间的身份。
//!
//! `world-gen` 产出一个世界的*描述*（气候带、物种名册、一个文明）；`world-sim` 模拟的是*状态*。
//! 本模块就是这座桥，而且放在这里——放在桌面应用本就依赖的组合根里——而不是放进某个开发工具，
//! 这样「用这颗种子给我造一个世界」就成了一次库调用：创建一个世界不再需要 shell 出去调
//! `worldctl`。
//!
//! 这套映射是刻意无趣的：下面每一个决策都是生成输出的纯函数，所以用同一颗种子跑两遍
//! `generate` + `materialise` 会得到同一个 `state_hash`，这正是契约 §5.4 第 2 条要求的。
//!
//! # 这套映射，以及每一块为什么存在
//!
//! * **世界 id** —— `blake3(postcard(WorldOutput))` 的前 16 字节。从内容派生它（而不是用计数器
//!   或随机抽取）使得 id 只凭种子就可复现，也让金样摘要与运行时世界共享同一个信任根。
//! * **regions** —— 每个气候带一个，按带顺序排列，带上该带的气候码
//!   （[`ClimateKind::ALL`] 中的位置，即文档化的 `0..=14` 码）以及一份由该带年降水量派生的
//!   食物容量。
//! * **locations** —— 每个区域 [`LOCATIONS_PER_REGION`] 个，每个都以满仓食物存量与一个很小的
//!   再生速率开局，好让资源系统有活可干。
//! * **species** —— 生成器抽出的每个物种对应一条 [`SpeciesRecord`]，好让生态计数与记录列表
//!   保持一致。
//! * **beings** —— 每个地点 [`BEINGS_PER_LOCATION`] 个，仅当生物圈有生命时才创建。饥饿与能量
//!   是错开的，使得有些居民会移动、有些不会，这正是让一次 `tick` 运行能操练不止一个系统的
//!   原因。
//!
//! 这里不读时钟、不读环境、也不读随机源：同一颗种子跑两遍产生逐字节相同的状态。
//!
//! # 失败如何上报
//!
//! 十个 [`ErrorCode`] 变体是一个冻结的封闭集合，所以本模块需要的区分改放在
//! `details.reason` 里（[`crate::layer_view`] 定下的惯例）。调用方的错误——[`Archetype::ALL`]
//! 之外的 archetype 名、生成器拒绝的种子、失败的生成运行——都是 [`ErrorCode::InvalidArgument`]；
//! 而意味着*世界*无法被编码或识别的失败是 [`ErrorCode::Internal`]，因为调用方能发来的任何输入
//! 都躲不开它们。
//!
//! 每个可失败的入口都接收调用方的 `correlation_id`，返回的 [`ApiError`] 会原样携带它。若调用方
//! 没有属于自己的请求可供归属，可以传 [`UNBOUND_CORRELATION_ID`]。
//!
//! # 本模块不做什么
//!
//! 它不用某个场景的居民来填充世界，也不构建系统注册表：那些是即将进行仿真的那一方的策略，
//! 而非物化的职责。census 工具保留它自己的 `populate` 与 `registry_with_layers`，正是出于这个
//! 原因。

use std::collections::BTreeSet;

use world_content::{ContentOrigin, ContentPack, RulesSection, RulesetTemplate};
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Money, Revision, Tick, WorldId};
use world_gen::layers::climate::{ClimateKind, ClimateZone};
use world_gen::{Archetype, Fixed, WorldGenInput, WorldOutput, WorldRecipe, WorldSeed};
use world_sim::aging;
use world_sim::birth;
use world_sim::rules::WorldRules;
use world_sim::state::{
    Being, BreedDef, CONTENT_ORIGIN_BUILTIN, CONTENT_ORIGIN_USER, Catalog, City, CropDef, GoodDef,
    Location, Region, SpeciesRecord, WorkDef, WorldState, default_clock,
};
use world_sim::state::{GoodId, Recipe, RecipeId};
use world_sim::system::RngScope;
use world_sim::systems::aging_system::SYSTEM_ID as AGING_SYSTEM_ID;

use crate::error::{ApiError, ErrorCode};

/// 世界开局发给每个居民的钱包（JOB-0108）。
///
/// 一公斤谷物基准价 `Money::new(6)`，一人一天吃一到两公斤，所以这笔钱够吃上一年半载；
/// 它的量级只要能撑起「买饭 → 税与工钱 → 再买饭」的循环即可，不影响任何物质读数。
pub const GENESIS_PURSE: i64 = 1_000;

/// 当 archetype 名落在 [`Archetype::ALL`] 之外时的稳定 `details.reason`。
pub const REASON_UNKNOWN_ARCHETYPE: &str = "unknown-archetype";

/// 当生成器拒绝某个种子时的稳定 `details.reason`（它接受 `1..`，不接受 `0`）。
pub const REASON_UNUSABLE_SEED: &str = "unusable-seed";

/// 当一次生成运行失败时的稳定 `details.reason`。
pub const REASON_GENERATION_FAILED: &str = "generation-failed";

/// 当生成的世界无法为计算摘要而编码时的稳定 `details.reason`。
pub const REASON_UNENCODABLE_WORLD: &str = "unencodable-world";

/// 当本构建无法读取某个内容包时的稳定 `details.reason`。
pub const REASON_CONTENT_UNAVAILABLE: &str = "content-unavailable";

/// 当某个内容包的哈希不是 32 字节十六进制字符串时的稳定 `details.reason`。
pub const REASON_CONTENT_HASH_MALFORMED: &str = "content-hash-malformed";

/// 当某个实体 id 无法铸造时的稳定 `details.reason`。
pub const REASON_ENTITY_ID_EXHAUSTED: &str = "entity-id-exhausted";

/// 当内容包未定义某个 ruleset id 时的稳定 `details.reason`（JOB-0121）。
pub const REASON_UNKNOWN_RULESET: &str = "unknown-ruleset";

/// 当开局既有居民的出生台账无法生成时使用的稳定 `details.reason`（R19）。
pub const REASON_FOUNDER_BIRTH: &str = "founder-birth";

/// 当调用方没有可归属的请求时所使用的 `correlation_id`。
pub const UNBOUND_CORRELATION_ID: &str = "materialise";

/// 每个气候带创建的地点数量。两个让移动系统有得选。
pub const LOCATIONS_PER_REGION: usize = 2;

/// 每个地点创建的居民数量。两个足以让接触系统凑成对；不传 [`StartPopulation`] 时的默认值。
pub const BEINGS_PER_LOCATION: usize = 2;

/// 默认世界的开局总人数：14 个地点 × 2 人（R19 基线）。
///
/// 显式传 `--region` 但没传 `--beings` 时也用它，避免“选了地区却得到 0 人”的歧义。
pub const DEFAULT_START_BEINGS: u32 = 28;

/// 可配置开局人口的硬上限。
///
/// 这是防止一次误调用把内存打爆的护栏，不是世界引擎的人口上限。100,000 人已经远超
/// 当前默认 14 个地点的承载；真要在单次 `materialise` 里造更多人，应当另立分批/流式入口。
pub const MAX_START_BEINGS: u32 = 100_000;

/// 开局人口的稳定 `details.reason`（R20）。
pub const REASON_START_POPULATION: &str = "start-population";

/// 第一世界的开局人口参数（R20）。
///
/// 它不是“外来人口名单”，也不是“逐人八字清单”：用户只选总人数与 Region，年龄、性别、
/// 出生时刻与四柱由 [`aging::initial_life`] / [`birth::founder_record`] 自动生成。
/// `regions` 为空表示使用全部 Region；非空时按 [`Region::name`] 精确匹配。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPopulation {
    /// 开局总人数，必须落在 `1..=MAX_START_BEINGS`。
    pub total: u32,
    /// 选中的 Region 名；空表示全部。
    pub regions: Vec<String>,
}

impl StartPopulation {
    /// 全部 Region、指定总人数。
    #[must_use]
    pub fn everywhere(total: u32) -> Self {
        Self {
            total,
            regions: Vec::new(),
        }
    }

    /// 指定 Region、指定总人数。
    #[must_use]
    pub fn in_regions(total: u32, regions: impl IntoIterator<Item = String>) -> Self {
        Self {
            total,
            regions: regions.into_iter().collect(),
        }
    }
}

/// 生成器接受的每一个 archetype 名，逗号分隔（用于诊断）。
#[must_use]
pub fn legal_archetypes() -> String {
    Archetype::ALL
        .iter()
        .map(|archetype| archetype.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// 将 archetype 名解析到 [`Archetype::ALL`] 中的一个。
///
/// 匹配是精确的，不做大小写折叠：这个名字是调用方发来的线上值，在这里接受
/// `HighFantasy` 会把它的另一种拼写塞进词汇表。
///
/// # 错误
///
/// [`ErrorCode::InvalidArgument`]，带 [`REASON_UNKNOWN_ARCHETYPE`]，并点名合法集合。这里刻意
/// 不用生成器自己的 serde 表示：未知名字必须产出一条*列出所有备选*的诊断，而反序列化错误做不到。
pub fn parse_archetype(name: &str, correlation_id: &str) -> Result<Archetype, ApiError> {
    match Archetype::ALL
        .iter()
        .find(|archetype| archetype.as_str() == name)
    {
        Some(archetype) => Ok(*archetype),
        None => Err(reason_error(
            ErrorCode::InvalidArgument,
            REASON_UNKNOWN_ARCHETYPE,
            format!(
                "unknown archetype {name:?}; legal archetypes: {}",
                legal_archetypes()
            ),
            correlation_id,
        )),
    }
}

/// 一个生成的世界，外加它的内容摘要与派生出的身份。
#[derive(Debug, Clone)]
pub struct GeneratedWorld {
    /// 冻结的生成器输出。
    pub output: WorldOutput,
    /// `blake3(postcard(WorldOutput))` —— 金样文件钉住的那个值。
    pub digest: [u8; 32],
    /// 由摘要派生出的世界 id。
    pub world_id: WorldId,
}

/// `blake3(postcard(output))` —— 金样交叉校验值，以原始字节表示。
///
/// # 错误
///
/// 若输出无法编码，则返回带 [`REASON_UNENCODABLE_WORLD`] 的 [`ErrorCode::Internal`]（这是 `serde`
/// 实现坏了，不是调用方的错误）。
pub fn output_digest(output: &WorldOutput, correlation_id: &str) -> Result<[u8; 32], ApiError> {
    let bytes = world_store::Codec::Postcard
        .serialize(output)
        .map_err(|error| {
            reason_error(
                ErrorCode::Internal,
                REASON_UNENCODABLE_WORLD,
                format!("could not encode the generated world: {error}"),
                correlation_id,
            )
        })?;
    Ok(*blake3::hash(&bytes).as_bytes())
}

/// 为 `archetype`/`seed` 生成一个世界，可选地覆盖世界名。
///
/// 结果是*描述*：把它交给 [`materialise`] 得到 [`WorldState`]。
///
/// # 错误
///
/// 生成器拒绝的种子（`0`）返回带 [`REASON_UNUSABLE_SEED`] 的 [`ErrorCode::InvalidArgument`]；任何
/// 生成失败返回带 [`REASON_GENERATION_FAILED`] 的错误；若输出无法计算摘要则返回
/// [`REASON_UNENCODABLE_WORLD`] 对应的内部同族错误。这些都是调用方的输入问题，不是内部损坏。
pub fn generate(
    archetype: Archetype,
    seed: u64,
    name: Option<&str>,
    correlation_id: &str,
) -> Result<GeneratedWorld, ApiError> {
    // 内嵌包就是内置内容；读不出它的构建是坏的，所以这是内部错误而非调用方的错误。
    let pack = ContentPack::embedded().map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_UNAVAILABLE,
            format!("the embedded content pack cannot be read: {error}"),
            correlation_id,
        )
    })?;
    generate_with_pack(archetype, seed, name, pack, correlation_id)
}

/// 针对一个显式内容包生成一个世界（JOB-0095）。
///
/// # 错误
///
/// 与 [`generate`] 相同的错误集合。
pub fn generate_with_pack(
    archetype: Archetype,
    seed: u64,
    name: Option<&str>,
    pack: &ContentPack,
    correlation_id: &str,
) -> Result<GeneratedWorld, ApiError> {
    // 这条消息保留开发者 CLI 打印的 `--seed` 拼法，因为种子的契约（“一个从 1 起算的句柄，而
    // 非随机抽取”）两者都一样，而 CLI 的诊断是本模块继承下来的行为的一部分。
    let seed = WorldSeed::new(seed).map_err(|error| {
        reason_error(
            ErrorCode::InvalidArgument,
            REASON_UNUSABLE_SEED,
            format!("--seed {seed} is not usable: {error}"),
            correlation_id,
        )
    })?;
    let mut recipe = WorldRecipe::new(seed);
    recipe.archetype = archetype;
    if let Some(name) = name {
        recipe.name = Some(name.to_owned());
    }

    let output = world_gen::pipeline::generate_with_pack(&WorldGenInput::new(recipe), pack)
        .map_err(|error| {
            reason_error(
                ErrorCode::InvalidArgument,
                REASON_GENERATION_FAILED,
                format!("world generation failed: {error}"),
                correlation_id,
            )
        })?;
    let digest = output_digest(&output, correlation_id)?;
    let mut id_bytes = [0u8; 16];
    id_bytes.copy_from_slice(&digest[..16]);
    let world_id = WorldId::from_bytes(id_bytes);
    Ok(GeneratedWorld {
        output,
        digest,
        world_id,
    })
}

/// 为一个生成的世界构建初始 [`WorldState`]。
///
/// # 错误
///
/// 若某个实体 id 无法铸造，则返回带 [`REASON_ENTITY_ID_EXHAUSTED`] 的 [`ErrorCode::Internal`]；
/// 这意味生成的世界拥有超过 `ENTITY_ID_MAX_COUNTER` 个带，实际上不可能发生，报告它而非 panic。
pub fn materialise(
    generated: &GeneratedWorld,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    let pack = ContentPack::embedded().map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_UNAVAILABLE,
            format!("the embedded content pack cannot be read: {error}"),
            correlation_id,
        )
    })?;
    materialise_with_pack(generated, pack, correlation_id)
}

/// 针对一个显式内容包构建初始状态（JOB-0095）。
///
/// 内容包被冻结进 `state.material.catalog`，并盖印到 `state.meta.content_hash`，所以这个世界
/// 携带着它与生俱来的那些定义。
///
/// # 错误
///
/// 与 [`materialise`] 相同的错误集合。
pub fn materialise_with_pack(
    generated: &GeneratedWorld,
    pack: &ContentPack,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    materialise_with_pack_and_ruleset(generated, pack, None, correlation_id)
}

/// 针对一个内容包构建初始状态，可选地使用它的某一套具名规则预设（JOB-0121）。
///
/// `ruleset` 指定包中 `templates/rulesets.json` 里的一套预设；`None` 表示「内容包自己的 `rules`
/// 段说什么就是什么」，这正是 [`materialise_with_pack`] 的做法。预设是*叠加在*内容包 `rules` 段
/// 之上，而非替换它，所以选 `standard`（内置包里的空段）造出的世界与什么都不选完全相同；
/// 一个写了自己 `rules` 的用户包，在每套预设下都能保住它们。
///
/// 本函数等价于 [`materialise_with_population`] 传 `population=None`：默认仍是 R19 的
/// 每地点 [`BEINGS_PER_LOCATION`] 人，逐位不变。
///
/// # 错误
///
/// 若包没有这样的预设，返回带 [`REASON_UNKNOWN_RULESET`] 的 [`ErrorCode::InvalidArgument`]；
/// 另外还有与 [`materialise`] 相同的错误集合。
pub fn materialise_with_pack_and_ruleset(
    generated: &GeneratedWorld,
    pack: &ContentPack,
    ruleset: Option<&str>,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    materialise_with_pack_population(generated, pack, ruleset, None, correlation_id)
}

/// 针对内置内容包构建初始状态，可选地带开局人口参数（R20）。
///
/// 这是 `worldctl new --beings/--region` 使用的入口：`None` 等价于 [`materialise`]，
/// `Some` 走可配置路径，但仍只读取内置内容包。
///
/// # 错误
///
/// 与 [`materialise_with_pack_population`] 相同，外加内置内容包读取失败。
pub fn materialise_with_population(
    generated: &GeneratedWorld,
    population: Option<&StartPopulation>,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    let pack = ContentPack::embedded().map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_UNAVAILABLE,
            format!("the embedded content pack cannot be read: {error}"),
            correlation_id,
        )
    })?;
    materialise_with_pack_population(generated, pack, None, population, correlation_id)
}

/// 针对一个内容包构建初始状态，可选地使用具名规则预设与开局人口参数（R20）。
///
/// `population` 为 `None` 时走 R19 默认路径：每个地点 [`BEINGS_PER_LOCATION`] 人，ID、年龄流、
/// 饥饿/能量、出生台账与初始哈希都保持不变。为 `Some` 时，先按 `population.regions` 过滤
/// [`Region::name`]（空表示全部），再把 `population.total` 人连续、确定性地分配到选中地点：
/// 前 `total % locations` 个地点各多 1 人。每人的年龄仍由 [`aging::initial_life`] 从现实参照的
/// 年龄金字塔抽，出生日/时与四柱仍由 [`birth::founder_record`] 从出生时刻自动排出；本函数不接受
/// 外部八字，也不生成“外来人口”。
///
/// # 错误
///
/// - `total=0`、`total>MAX_START_BEINGS`、空/未知 Region、选中 Region 没有 Location：
///   [`ErrorCode::InvalidArgument`]，带 [`REASON_START_POPULATION`]。
/// - 与 [`materialise`] 相同的生成/内容包错误。
pub fn materialise_with_pack_population(
    generated: &GeneratedWorld,
    pack: &ContentPack,
    ruleset: Option<&str>,
    population: Option<&StartPopulation>,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    // 用户点了某套预设而包里没有：报错，不悄悄退回默认——否则他以为自己在玩「严酷」。
    let preset = match ruleset {
        Some(id) => Some(known_ruleset(pack, id, correlation_id)?),
        None => None,
    };
    let output = &generated.output;
    let mut state = WorldState::default();

    state.meta.world_id = generated.world_id;
    state.meta.world_seed = output.seed.get();
    state.meta.name = output.name.clone();
    state.meta.tick = Tick::ZERO;
    state.meta.revision = Revision::ZERO;
    state.meta.generator_version = output.generator_version;
    state.meta.dataset_version = output.dataset_version;
    state.meta.clock = default_clock();
    state.meta.content_hash = content_hash_bytes(pack, correlation_id)?;
    state.meta.content_origin = if pack.content_origin() == ContentOrigin::User {
        CONTENT_ORIGIN_USER
    } else {
        CONTENT_ORIGIN_BUILTIN
    };
    // R5a：参数包第五项——这个世界用的是哪一套水文校准数据。它是编译期常数的摘要，
    // 不随内容包变，所以这里不是「从包里读」而是「把当前构建的那一套记下来」：
    // 换个构建（改了任一校准常数或它的出处）摘要就不同，旧世界随后在 `explain` 里被拒绝，
    // 而不是拿新常数解释旧世界（docs/14:237）。
    state.meta.calibration_digest = world_sim::state::calibration_digest();
    state.material.catalog = catalog_from_pack(pack, correlation_id)?;
    state.economy.recipes = recipes_from_pack(pack, correlation_id)?;
    // 规则三层叠加（JOB-0121）：默认值 → 内容包的 `rules` 段 → 选中预设的 `rules` 段。包没写
    // 的那几项落到 `WorldRules::default()`，而默认值逐位等于改前的那些常量，所以旧内容包、
    // 没选预设时生成的世界与改前一致。
    let mut sections: Vec<&RulesSection> = vec![&pack.material_rules().rules];
    if let Some(preset) = preset {
        sections.push(&preset.rules);
    }
    state.rules = world_rules_from_sections(&sections);
    // 记住用的是哪套预设：存编号而不是规则，以后预设文件改了，旧世界仍说得清自己是按哪一套
    // 造出来的。None 表示没选，也就是「按内容包的 rules 段或默认值」。
    state.world_ruleset = preset.map(|preset| preset.id.clone());
    // 让 `ticks_per_day` 真正生效：时钟的日长就是这条规则。两者以前是两个各自为政的常量
    // （`DEFAULT_DAY_LENGTH_TICKS` 与 `ticks_per_day`），现在只有一个来源，系统读时钟时看到的
    // 就是内容包说的那一天。默认包给的是 24，与 `default_clock()` 相同，因此旧包读数不变。
    state.meta.clock.day_length_ticks = state.rules.ticks_per_day.max(1);
    state.meta.clock.days_per_year = u16::try_from(state.rules.days_per_year).unwrap_or(u16::MAX);

    state.physical.primary_planet = Some(entity(EntityKind::Planet, 1, correlation_id)?);

    let mut region_counter: u128 = 0;
    let mut location_counter: u128 = 0;
    for zone in &output.climate.zones {
        region_counter += 1;
        let region_id = entity(EntityKind::Region, region_counter, correlation_id)?;
        let capacity = food_capacity_of(zone);
        let region_name = format!("{} {}", zone.kind.as_str(), region_counter);
        let climate_code = climate_code_of(zone.kind);
        state.physical.regions.insert(
            region_id,
            Region {
                id: region_id,
                name: region_name.clone(),
                climate_code,
                food_capacity: Grams::new(capacity),
                x: zone.x,
                y: zone.y,
            },
        );

        let per_location = capacity / i64::try_from(LOCATIONS_PER_REGION).unwrap_or(1);
        let mut city_locations = BTreeSet::new();
        for slot in 1..=LOCATIONS_PER_REGION {
            location_counter += 1;
            let location_id = entity(EntityKind::Location, location_counter, correlation_id)?;
            let capacity = Grams::new(per_location.max(1));
            state.physical.locations.insert(
                location_id,
                Location {
                    id: location_id,
                    region: region_id,
                    name: format!("{} site {slot}", zone.kind.as_str()),
                    food_stock: capacity,
                    food_capacity: capacity,
                    regen_per_tick: Grams::new((per_location / 100).max(1)),
                },
            );
            city_locations.insert(location_id);
        }
        let city_id = entity(EntityKind::Settlement, region_counter, correlation_id)?;
        state.physical.cities.insert(
            city_id,
            City {
                id: city_id,
                region: region_id,
                name: format!("{region_name}城"),
                founded_tick: state.meta.tick,
                locations: city_locations,
                reference: world_sim::geo::reference_city_for_climate(climate_code),
            },
        );
    }

    state.ecology.species_count = output.biosphere.species_count;
    let mut species_counter: u128 = 0;
    for zone in &output.biosphere.zones {
        for (position, template) in zone.species.iter().enumerate() {
            species_counter += 1;
            let id = entity(EntityKind::CreatureSpecies, species_counter, correlation_id)?;
            state.ecology.species.push(SpeciesRecord {
                id,
                name: template.clone(),
                // 营养级由生成器带出来：模板在食物网里的位置本来就是生成规则的一部分，
                // 只是以前没被抄到世界状态里（JOB-0080）。两个向量由同一个 `chosen` 列表
                // 生成，索引一定对得上；取不到时退回 0 并保持「未知」而不是假装已知。
                trophic_code: zone
                    .roles
                    .get(position)
                    .copied()
                    .map_or(0, world_gen::layers::biosphere::trophic_level),
            });
            state.ecology.biomass.insert(id, Grams::new(500));
        }
    }

    if output.biosphere.has_life() {
        let species_name = output.biosphere.first_sapient().map_or_else(
            || "dweller".to_owned(),
            |sapient| sapient.common_name.clone(),
        );
        // R19：开局居民没有父母记录，但必须在入世时拿到固化的出生台账。起始年龄仍由
        // `aging::initial_life` 抽（与 R15/R18 同一条种子流），然后写进 `BirthRecord`；
        // AgingSystem 第一次看到时会从台账算年龄，不再重抽。R20 只在“写多少人、写到哪些
        // 地点”上加参数，不另造年龄表或八字表。
        let inception = RngScope::new(state.meta.world_seed, AGING_SYSTEM_ID, Tick::ZERO);
        match population {
            None => populate_default(&mut state, &species_name, inception, correlation_id)?,
            Some(start) => {
                populate_start(&mut state, &species_name, inception, start, correlation_id)?
            }
        }
    }

    Ok(state)
}

/// R19 默认开局：每个地点 [`BEINGS_PER_LOCATION`] 人。
///
/// 顺序、ID、hunger/energy 与 R19 逐位相同；R20 不传参数时必须走这里，才能保住
/// `8356c413…` 这个初始哈希。
fn populate_default(
    state: &mut WorldState,
    species_name: &str,
    inception: RngScope<'_>,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let locations: Vec<EntityId> = state.physical.locations.keys().copied().collect();
    let mut being_counter: u128 = 0;
    for location in locations {
        for slot in 0..BEINGS_PER_LOCATION {
            being_counter += 1;
            let id = entity(EntityKind::Being, being_counter, correlation_id)?;
            // 错开设置，让第一个槽位开局就饿到要出门、第二个则不；两者的初始能量都够短途一跑。
            let hunger = 400 + i32::try_from(slot).unwrap_or(0) * 1_900;
            let energy = 6_000 + i32::try_from(being_counter % 4).unwrap_or(0) * 500;
            insert_founder(
                state,
                id,
                location,
                species_name,
                being_counter,
                hunger,
                energy,
            );
            let life = aging::initial_life(inception, id, &state.rules);
            insert_birth_record(state, id, life.age_days, correlation_id)?;
        }
    }
    birth::assign_founder_households(state);
    Ok(())
}

/// R20 自定义开局：按 Region 过滤地点，再把 `start.total` 人连续分配到这些地点。
///
/// 前 `total % locations` 个地点各多 1 人；每个地点内部 slot 从 0 连续编号。这样
/// `total=28` 且不过滤时，分配恰好回到每地点 2 人，与 [`populate_default`] 同序。
fn populate_start(
    state: &mut WorldState,
    species_name: &str,
    inception: RngScope<'_>,
    start: &StartPopulation,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let locations = start_locations(state, start, correlation_id)?;
    let total = start.total;
    let location_count = u32::try_from(locations.len()).map_err(|_| {
        reason_error(
            ErrorCode::InvalidArgument,
            REASON_START_POPULATION,
            "the selected location count does not fit in u32".to_owned(),
            correlation_id,
        )
    })?;
    let base = total / location_count;
    let extra = total % location_count;
    let mut being_counter: u128 = 0;
    for (position, location) in locations.into_iter().enumerate() {
        let position = u32::try_from(position).unwrap_or(u32::MAX);
        let count = base + u32::from(position < extra);
        for slot in 0..count {
            being_counter += 1;
            let id = entity(EntityKind::Being, being_counter, correlation_id)?;
            // 28 人默认布局逐位复现：slot 0 → 400，slot 1 → 2,300；超过两人的地点在
            // 400/2,300 之间交替，既不同时饿死，也不把 BasisPoints 顶出上限。
            let hunger = 400 + i32::try_from(slot % 2).unwrap_or(0) * 1_900;
            let energy = 6_000 + i32::try_from(being_counter % 4).unwrap_or(0) * 500;
            insert_founder(
                state,
                id,
                location,
                species_name,
                being_counter,
                hunger,
                energy,
            );
            let life = aging::initial_life(inception, id, &state.rules);
            insert_birth_record(state, id, life.age_days, correlation_id)?;
        }
    }
    birth::assign_founder_households(state);
    Ok(())
}

/// 把一名开局居民插入 `society.beings` 并领开局钱包。
fn insert_founder(
    state: &mut WorldState,
    id: EntityId,
    location: EntityId,
    species_name: &str,
    counter: u128,
    hunger: i32,
    energy: i32,
) {
    state.society.beings.insert(
        id,
        Being {
            id,
            name: format!("{species_name} {counter}"),
            location,
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::new(energy),
            alive: true,
        },
    );
    // 开局钱包（JOB-0108）：这是全世界唯一的造币点。此后每一文钱都在居民、
    // 商队与国库之间转手，一分也不会凭空长出来，所以 `money` 门禁可以要求
    // 「总数守恒」。不发这笔钱，居民就买不起饭、国库收不到税、谁也拿不到
    // 工钱——钱这一层在真实世界里是空转的。
    state.economy.purses.insert(id, Money::new(GENESIS_PURSE));
}

/// 用起始年龄反推出生日/时，并写入出生台账（R19）。
fn insert_birth_record(
    state: &mut WorldState,
    id: EntityId,
    age_days: u32,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let record = birth::founder_record(state, id, age_days).map_err(|source| {
        reason_error(
            ErrorCode::Internal,
            REASON_FOUNDER_BIRTH,
            source.to_string(),
            correlation_id,
        )
    })?;
    state.society.births.insert(id, record);
    Ok(())
}

/// 校验 `StartPopulation` 并返回选中的地点。
///
/// 空 `regions` = 全部地点；非空时按 `Region.name` 精确匹配。未知名字直接报错并列出
/// 可选 Region，不静默退回全部，否则用户以为自己在选“宿州”，引擎却给了整个世界。
fn start_locations(
    state: &WorldState,
    start: &StartPopulation,
    correlation_id: &str,
) -> Result<Vec<EntityId>, ApiError> {
    if start.total == 0 {
        return Err(reason_error(
            ErrorCode::InvalidArgument,
            REASON_START_POPULATION,
            "start population must be at least one person".to_owned(),
            correlation_id,
        ));
    }
    if start.total > MAX_START_BEINGS {
        return Err(reason_error(
            ErrorCode::InvalidArgument,
            REASON_START_POPULATION,
            format!(
                "start population {} exceeds the materialise cap {MAX_START_BEINGS}; \
                 split it into batches instead of one materialise call",
                start.total
            ),
            correlation_id,
        ));
    }

    let all: Vec<EntityId> = state.physical.locations.keys().copied().collect();
    if start.regions.is_empty() {
        if all.is_empty() {
            return Err(reason_error(
                ErrorCode::InvalidArgument,
                REASON_START_POPULATION,
                "the world has no locations to place the start population".to_owned(),
                correlation_id,
            ));
        }
        return Ok(all);
    }

    let mut selected_regions: Vec<EntityId> = Vec::new();
    for name in &start.regions {
        if name.trim().is_empty() {
            return Err(reason_error(
                ErrorCode::InvalidArgument,
                REASON_START_POPULATION,
                "region names must not be blank".to_owned(),
                correlation_id,
            ));
        }
        let region = state
            .physical
            .regions
            .iter()
            .find(|(_, region)| region.name.as_str() == name.as_str())
            .map(|(id, _)| *id);
        let Some(region) = region else {
            let available = state
                .physical
                .regions
                .values()
                .map(|region| region.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(reason_error(
                ErrorCode::InvalidArgument,
                REASON_START_POPULATION,
                format!("unknown region {name:?}; available regions: {available}"),
                correlation_id,
            ));
        };
        if !selected_regions.contains(&region) {
            selected_regions.push(region);
        }
    }

    let locations: Vec<EntityId> = state
        .physical
        .locations
        .iter()
        .filter(|(_, location)| selected_regions.contains(&location.region))
        .map(|(id, _)| *id)
        .collect();
    if locations.is_empty() {
        return Err(reason_error(
            ErrorCode::InvalidArgument,
            REASON_START_POPULATION,
            "the selected regions contain no locations".to_owned(),
            correlation_id,
        ));
    }
    Ok(locations)
}

/// 按顺序把若干 `rules` 段叠到默认世界规则上（JOB-0121）。
///
/// 后一层只覆盖自己写了的字段，所以「内容包 + 预设」两层都生效；空段等于没写。这份顺序也
/// 就是 `standard`（内置包里是空段）与「不选预设」逐位相同的原因。
///
/// R50 起 `content::rules::compile_rules` 复用本函数做搬运，自己只负责记「哪个字段来自哪
/// 一层」。所以搬运动作始终只有这一份实现，编译结果与这里逐位相同。
pub(crate) fn world_rules_from_sections(sections: &[&RulesSection]) -> WorldRules {
    let mut rules = WorldRules::default();
    for section in sections {
        apply_rules_section(&mut rules, section);
    }
    rules
}

/// 把一层 `rules` 段里写了的字段覆盖到 `rules` 上（JOB-0114 起，JOB-0121 拆出来复用）。
///
/// 这里只做搬运，不做合理性判断：拒绝明显错误（`ticks_per_day = 0`、份额超过 10000）
/// 是内容层校验的事，包能走到这里就说明已经通过 `crates/world-content` 的校验。
fn apply_rules_section(rules: &mut WorldRules, section: &RulesSection) {
    if let Some(value) = section.ticks_per_day {
        rules.ticks_per_day = value;
    }
    if let Some(value) = section.hunger_per_tick_bp {
        rules.hunger_per_tick_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.eat_threshold_bp {
        rules.eat_threshold_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.satiation_bp {
        rules.satiation_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.max_eat_grams {
        rules.max_eat_grams = Grams::new(value);
    }
    if let Some(value) = section.forage_hunger_bp {
        rules.forage_hunger_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.move_hunger_bp {
        rules.move_hunger_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.default_tax_bp {
        rules.default_tax_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.days_per_year {
        rules.days_per_year = value;
    }
    if let Some(value) = section.countryside_parcel_bp {
        rules.countryside_parcel_bp = value;
    }
    if let Some(value) = section.extraction_max_workers {
        rules.extraction_max_workers = value;
    }
    if let Some(value) = section.desert_rain_bp {
        rules.desert_rain_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.repair_threshold_bp {
        rules.repair_threshold_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.repair_share_bp {
        rules.repair_share_bp = BasisPoints::new(value);
    }

    if let Some(value) = section.breeding_residents {
        rules.breeding_residents = value;
    }
    if let Some(value) = section.fertile_from_years {
        rules.fertile_from_years = value;
    }
    if let Some(value) = section.fertile_to_years {
        rules.fertile_to_years = value;
    }
    if let Some(value) = section.wage_base_weight {
        rules.wage_base_weight = value;
    }
    if let Some(value) = section.skill_gain_per_day_bp {
        rules.skill_gain_per_day_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.trade_loss_per_hop_bp {
        rules.trade_loss_per_hop_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.trade_levy_per_hop_bp {
        rules.trade_levy_per_hop_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.trade_max_extra_hops {
        rules.trade_max_extra_hops = value;
    }
    if let Some(value) = section.migration_pressure_bp {
        rules.migration_pressure_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.migration_min_gain {
        rules.migration_min_gain = value;
    }
    if let Some(value) = section.migration_return_cooldown_days {
        rules.migration_return_cooldown_days = value;
    }
    if let Some(value) = section.migration_min_beings {
        rules.migration_min_beings = value;
    }
    if let Some(value) = section.migration_max_beings {
        rules.migration_max_beings = value;
    }
    if let Some(value) = section.corruption_probability_bp {
        rules.corruption_probability_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.corruption_caught_bp {
        rules.corruption_caught_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.corruption_min_amount {
        rules.corruption_min_amount = value;
    }
    if let Some(value) = section.corruption_max_amount {
        rules.corruption_max_amount = value;
    }
    if let Some(value) = section.max_corruption_per_tick {
        rules.max_corruption_per_tick = value;
    }
    if let Some(value) = section.relief_hunger_bp {
        rules.relief_hunger_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.relief_budget_bp {
        rules.relief_budget_bp = BasisPoints::new(value);
    }
    if let Some(value) = section.relief_purse_floor {
        rules.relief_purse_floor = value;
    }
    if let Some(value) = section.relief_grant {
        rules.relief_grant = value;
    }
    if let Some(value) = section.herd_capacity_divisor {
        rules.herd_capacity_divisor = value;
    }
    if let Some(value) = section.herd_start_head {
        rules.herd_start_head = value;
    }
    if let Some(value) = section.herd_found_feed_grams {
        rules.herd_found_feed_grams = value;
    }
    if let Some(value) = section.herd_start_condition_bp {
        rules.herd_start_condition_bp = BasisPoints::new(value);
    }

    // 职业权重与名额逐项覆盖：内容包只调磨坊工的名额，就不必重抄另外四门手艺。
    if let Some(occupation) = &section.occupation {
        let mut table = rules.occupation;
        if let Some(value) = occupation.farmer_base {
            table.farmer_base = value;
        }
        if let Some(value) = occupation.herder_base {
            table.herder_base = value;
        }
        if let Some(value) = occupation.forester_base {
            table.forester_base = value;
        }
        if let Some(value) = occupation.miner_base {
            table.miner_base = value;
        }
        if let Some(value) = occupation.builder_base {
            table.builder_base = value;
        }
        let hands = [
            (occupation.miller.as_ref(), &mut table.miller),
            (occupation.baker.as_ref(), &mut table.baker),
            (occupation.weaver.as_ref(), &mut table.weaver),
            (occupation.smith.as_ref(), &mut table.smith),
            (occupation.carpenter.as_ref(), &mut table.carpenter),
        ];
        for (source, target) in hands {
            if let Some(source) = source {
                if let Some(value) = source.lot_grams {
                    target.lot_grams = value;
                }
                if let Some(value) = source.most {
                    target.most = value;
                }
            }
        }
        rules.occupation = table;
    }

    // 产量表按货种逐项覆盖：内容包只想减产石头，就不必重抄另外五种。
    if let Some(yields) = &section.extraction_daily_yield {
        let mut table = rules.extraction_daily_yield;
        if let Some(value) = yields.timber {
            table.timber = value;
        }
        if let Some(value) = yields.stone {
            table.stone = value;
        }
        if let Some(value) = yields.ore {
            table.ore = value;
        }
        if let Some(value) = yields.clay {
            table.clay = value;
        }
        if let Some(value) = yields.thatch {
            table.thatch = value;
        }
        if let Some(value) = yields.fish {
            table.fish = value;
        }
        rules.extraction_daily_yield = table;
    }
}

/// 按编号在包里找一套预设，找不到就带着可用编号列表报错（JOB-0121）。
///
/// 报错而不是退回默认：调用方点名要「严酷」，给他一套默认规则等于撒谎。
fn known_ruleset<'a>(
    pack: &'a ContentPack,
    id: &str,
    correlation_id: &str,
) -> Result<&'a RulesetTemplate, ApiError> {
    if let Some(preset) = pack.ruleset(id) {
        return Ok(preset);
    }
    let available = pack
        .rulesets()
        .iter()
        .map(|preset| preset.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let available = if available.is_empty() {
        "this content pack ships no named rulesets".to_owned()
    } else {
        format!("available rulesets: {available}")
    };
    Err(reason_error(
        ErrorCode::InvalidArgument,
        REASON_UNKNOWN_RULESET,
        format!("the content pack has no ruleset {id:?}; {available}"),
        correlation_id,
    ))
}

/// 把内容包的商品表编译进这个世界将携带的目录。
///
/// 在这里派生价格区间，与在内置表里派生的理由相同：一个包点明基准价与目标存量，而
/// `min = base / 2`、`max = base * 10` 让区间不至于漂离基准价。用 `i64` 并带饱和计算，
/// 这样内容包无法让区间回绕。
fn catalog_from_pack(pack: &ContentPack, correlation_id: &str) -> Result<Catalog, ApiError> {
    let mut goods = Vec::with_capacity(pack.goods().len());
    for template in pack.goods() {
        let id = GoodId::new(template.id);
        if !id.is_known() {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "the pack names good id {}, outside the known range",
                    template.id
                ),
                correlation_id,
            ));
        }
        let base = template.base;
        if base <= 0 {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "good {} ({}) has a non-positive base price",
                    template.id, template.code
                ),
                correlation_id,
            ));
        }
        goods.push(GoodDef {
            id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            category: template.category.clone(),
            base: Money::new(base),
            min: Money::new(base / 2),
            max: Money::new(base.saturating_mul(10)),
            target_stock: Grams::new(template.target_stock),
            nutrition_bp: BasisPoints::new(template.nutrition_bp),
            perish_ticks: template.perish_ticks,
            mass_kg_per_unit: template.mass_kg_per_unit,
        });
    }
    goods.sort_by_key(|def| def.id);
    let mut works = Vec::with_capacity(pack.works().len());
    for template in pack.works() {
        let mut materials = Vec::with_capacity(template.materials.len());
        for amount in &template.materials {
            let good = GoodId::new(amount.good);
            if !good.is_known() {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "work {} ({}) is built from unknown good {}",
                        template.id, template.code, amount.good
                    ),
                    correlation_id,
                ));
            }
            materials.push((good, Grams::new(amount.grams)));
        }
        works.push(WorkDef {
            id: template.id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            kind: template.kind.clone(),
            labour: template.labour,
            build_ticks: template.build_ticks,
            capacity: template.capacity,
            materials,
        });
    }
    works.sort_by_key(|def| def.id);
    // 作物：内容包写的是气候名字（`"steppe"`），世界状态里存的是 `Region::climate_code`
    // 那个下标，所以在这里把名字翻成号。名字找不到就是内容包的错，拒绝整包而不是猜测。
    let mut crops = Vec::with_capacity(pack.crops().len());
    for template in pack.crops() {
        let mut climates = Vec::with_capacity(template.climate_tags.len());
        for tag in &template.climate_tags {
            let Some(index) = pack
                .biosphere_rules()
                .climate_codes
                .iter()
                .position(|code| code.as_str() == tag)
            else {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "crop {} ({}) names unknown climate {tag:?}",
                        template.id, template.code
                    ),
                    correlation_id,
                ));
            };
            climates.push(u8::try_from(index).unwrap_or(u8::MAX));
        }
        let harvest = GoodId::new(template.harvest.good);
        if !harvest.is_known() {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "crop {} ({}) harvests unknown good {}",
                    template.id, template.code, template.harvest.good
                ),
                correlation_id,
            ));
        }
        let mut seed = Vec::with_capacity(template.seed.len());
        for amount in &template.seed {
            let good = GoodId::new(amount.good);
            if !good.is_known() {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "crop {} ({}) is sown with unknown good {}",
                        template.id, template.code, amount.good
                    ),
                    correlation_id,
                ));
            }
            seed.push((good, Grams::new(amount.grams)));
        }
        crops.push(CropDef {
            id: template.id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            climates,
            grow_ticks: template.grow_ticks,
            harvest,
            harvest_grams: Grams::new(template.harvest.grams),
            seed,
            water_bp: template.water_bp,
        });
    }
    crops.sort_by_key(|def| def.id);
    // 品种：与作物同理，内容包里的货号要逐个查一遍，查不到就整包拒绝而不是猜一个货。
    // species 这一层不用：品种来自某一种野生动物这件事，只影响内容包的内洽性，仿真不看。
    let mut breeds = Vec::with_capacity(pack.breeds().len());
    for template in pack.breeds() {
        let convert = |label: &str, amounts: &[world_content::GoodAmount]| {
            let mut out = Vec::with_capacity(amounts.len());
            for amount in amounts {
                let good = GoodId::new(amount.good);
                if !good.is_known() {
                    return Err(reason_error(
                        ErrorCode::Internal,
                        REASON_CONTENT_UNAVAILABLE,
                        format!(
                            "breed {} ({}) {label} unknown good {}",
                            template.id, template.code, amount.good
                        ),
                        correlation_id,
                    ));
                }
                out.push((good, Grams::new(amount.grams)));
            }
            Ok(out)
        };
        let feed = convert("feeds on", &template.feed)?;
        let yields = convert("yields", &template.yields)?;
        let daily_yields = convert("yields daily", &template.daily_yields)?;
        breeds.push(BreedDef {
            id: template.id,
            code: template.code.clone(),
            name_zh: template.name_zh.clone(),
            feed,
            yields,
            daily_yields,
            mature_ticks: template.mature_ticks,
            lifespan_ticks: template.lifespan_ticks,
            offspring_bp: template.offspring_bp,
        });
    }
    breeds.sort_by_key(|def| def.id);
    Ok(Catalog {
        goods,
        works,
        crops,
        breeds,
    })
}

/// 把内容包的配方编译进状态的配方表。
///
/// `Recipe` 正是 `production_system` 已经在读的东西，所以一个改了配方的用户包会直接生效，
/// 而没有任何系统需要知道内容来自别处。
fn recipes_from_pack(pack: &ContentPack, correlation_id: &str) -> Result<Vec<Recipe>, ApiError> {
    let mut recipes = Vec::with_capacity(pack.recipes().len());
    for template in pack.recipes() {
        let id = RecipeId::new(template.id);
        let output_good = GoodId::new(template.output.good);
        if !output_good.is_known() {
            return Err(reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_UNAVAILABLE,
                format!(
                    "recipe {} outputs unknown good {}",
                    template.id, template.output.good
                ),
                correlation_id,
            ));
        }
        let mut inputs = Vec::with_capacity(template.inputs.len());
        for input in &template.inputs {
            let good = GoodId::new(input.good);
            if !good.is_known() {
                return Err(reason_error(
                    ErrorCode::Internal,
                    REASON_CONTENT_UNAVAILABLE,
                    format!(
                        "recipe {} consumes unknown good {}",
                        template.id, input.good
                    ),
                    correlation_id,
                ));
            }
            inputs.push((good, Grams::new(input.grams)));
        }
        recipes.push(Recipe {
            id,
            inputs,
            output: (output_good, Grams::new(template.output.grams)),
            labour: template.labour,
            per_ticks: template.per_ticks,
        });
    }
    recipes.sort_by_key(|recipe| recipe.id);
    Ok(recipes)
}

/// 内容包的 `content_hash`，即状态所存储的那 32 个字节。
fn content_hash_bytes(pack: &ContentPack, correlation_id: &str) -> Result<[u8; 32], ApiError> {
    let hex = pack.content_hash();
    if hex.len() != 64 {
        return Err(reason_error(
            ErrorCode::Internal,
            REASON_CONTENT_HASH_MALFORMED,
            format!("content hash {hex:?} is not 32 bytes of hex"),
            correlation_id,
        ));
    }
    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        let pair = hex.get(index * 2..index * 2 + 2).unwrap_or("00");
        *byte = u8::from_str_radix(pair, 16).map_err(|error| {
            reason_error(
                ErrorCode::Internal,
                REASON_CONTENT_HASH_MALFORMED,
                format!("content hash {hex:?} is not hexadecimal: {error}"),
                correlation_id,
            )
        })?;
    }
    Ok(out)
}

/// 把摘要格式化为小写十六进制（金样文件的形态）。
///
/// 编码器来自 [`crate::export`]，所以一个摘要与一个快照的 `payload_hash` 不会在「32 字节身份怎么
/// 拼写」这件事上出现分歧。
#[must_use]
pub fn digest_hex(digest: &[u8; 32]) -> String {
    crate::export::hash::to_hex(digest)
}

/// 一个气候带的气候码：它在 [`ClimateKind::ALL`] 中的位置，`world_sim::state` 把该位置记录为
/// 状态上的码（`0..=CLIMATE_CODE_MAX`）。
fn climate_code_of(kind: ClimateKind) -> u8 {
    ClimateKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .and_then(|position| u8::try_from(position).ok())
        .unwrap_or(0)
}

/// 一个地点的 `food_capacity`：这块土地**一年的谷物产量**，单位是**公斤**。
///
/// # 推导（R9 定形，R10 换了输出口径）
///
/// ```text
/// 一个地点 = 10 km² ÷ 14 地点 = 71.43 ha          （1 area_bp = 71.43 m²，10,000 bp）
/// 耕地占比 = 25%                                   → 17.86 ha
/// 水分利用效率 WUE = 7.5 kg 谷物 / ha / mm          （雨养谷物的常用量级：1 mm 水 ≈ 7.5 kg/ha）
/// 年产量 = 17.86 ha × 降水(mm) × 7.5 kg/ha/mm
/// 日产量 = 年产量 ÷ 365
/// food_capacity = 年产量                            （R10 起就是这个数，不再折成两天）
/// ```
///
/// 即 `区域容量 = 降水(mm) × 133,955 / 1000 × 2 个地点`，除回地点数之后每个地点
/// `降水(mm) × 133,955 / 1000` 公斤。800 mm 的温带地点得 107,164 公斤，也就是
/// 17.86 × 800 × 7.5 ≈ 107 吨谷物——年产量与这条 1:1 公式逐位对齐。
///
/// # 为什么是「一年的产量」（R10）
///
/// R9 把这个字段写成「两天的产量」，于是同一块地被两个消费者读成两件事：
/// `agriculture_system` 把它当**流量**（每 12 tick 收 `/ 4`，一天 `/ 2`），
/// `population_system::capacity_for` 把它当**存量**（`/ 8` 个座位）。结果是一块年产 107 吨、
/// 够养 1,464 人的地只给出 73 个座位——**同一块地，粮食够养 1,644 人，座位只给 82**。
///
/// R10 把语义统一到**年产量**之后，每个消费者各自求自己需要的派生量：
///
/// | 消费者 | 派生 | 位置 |
/// |---|---|---|
/// | 收成 | 年产量 ÷ 730（一个半模拟日的产量） | `agriculture_system::cycle_capacity` |
/// | 座位 | 年产量 ÷ 73（一人一年的口粮） | `population_system::capacity_for` |
/// | 文化档位 / 开市门槛 / 医疗档位 | 年产量本身 | `culture.rs` / `charter.rs` / `life.rs` |
///
/// 1:1 的产量锚点一分不动：日产量仍然是「面积 × 降水 × WUE ÷ 365」，与 R9 逐位相同。
///
/// # 等级
///
/// 空间尺度（71.43 ha/地点）、耕地占比 25%、WUE 7.5 kg/ha/mm 都是**量级参照（设计默认）**：
/// 前者是本仓自己的 1:1 设定，后两者是农业水文的常识区间，不是任何一块具体流域的实测。
/// 降水本身来自 `world-gen` 的 L2 气候层，是这个世界的一手事实。
///
/// 旧值 `200 + mm`（钳到 200..2_600）是**模型自洽值**：它没有面积、没有单产，只是「让容量
/// 恒为正」的占位。R9 之前的地点容量与它自己的耕地面积、降水单产都没有关系。
fn food_capacity_of(zone: &ClimateZone) -> i64 {
    // 一个**地点**的年产量：71.43 ha × 25% × 7.5 kg/ha/mm × 365 天
    //                    = 降水(mm) × 133,955 / 1,000
    // 一个**区域**的年产量还要乘上地点数（LOCATIONS_PER_REGION）：容量字段挂在 `Region` 上，
    // `materialise` 随后把它平均分给该区域的每个地点。乘 2 之后再除回去，正好是一个地点的
    // 年产量。
    //
    // 800 mm 的温带地点：800 × 133,955 / 1,000 = 107,164 公斤/年 —— 与 R9 的 1:1 锚点
    // （17.86 ha、WUE 7.5、年产约 107 吨）逐位对齐，也与 brief 的「一块地年产约 120 吨
    // （895 mm）」同一个公式。
    whole(zone.avg_precipitation_mm).clamp(0, 2_400) * 133_955 / 1_000 * 2
}

/// 一个 Q20 [`Fixed`] 的整数部分，向零截断。
///
/// 标度取自 [`Fixed::ONE`] 而非字面量 `1 << 20`，这样本模块就不必重复它无法依赖的定点契约
/// （`world-math` 并非本 crate 的依赖）。
fn whole(fixed: Fixed) -> i64 {
    fixed.raw() / Fixed::ONE.raw()
}

/// 铸造一个确定性的实体 id，溢出时报错而非 panic。
fn entity(kind: EntityKind, counter: u128, correlation_id: &str) -> Result<EntityId, ApiError> {
    EntityId::from_parts(kind, counter).map_err(|error| {
        reason_error(
            ErrorCode::Internal,
            REASON_ENTITY_ID_EXHAUSTED,
            format!("could not mint a {kind:?} id for counter {counter}: {error}"),
            correlation_id,
        )
    })
}

/// 本模块上报的每一种失败都共用一个错误形态：`code` + `details.reason` + 调用方看到的消息。
fn reason_error(code: ErrorCode, reason: &str, message: String, correlation_id: &str) -> ApiError {
    ApiError::new(code, message, correlation_id)
        .with_details(serde_json::json!({ "reason": reason }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// 类地世界 seed 1 的物化状态哈希。它最初是桥接迁到这里之前从 CLI 记录的
    /// （`worldctl new --seed 1 --archetype realistic_earth`），JOB-0064 用同一条命令重新记录
    /// （`.tmp/target-main/release/worldctl.exe new --world-dir <dir> --seed 1 --archetype
    /// realistic_earth`，生成器版本 2），JOB-0073 又记录了一次。它是「本模块仍然物化出同一个
    /// 世界」的见证：每个区域、地点、物种与居民，都在同一槽位、每个区域都落在同一个格点，如今
    /// 还多了叙事档案的两个新字段。
    ///
    /// JOB-0073 移动了这个哈希，却没有移动世界：`Narrative` 多了
    /// `archived_through`/`archive_digest`（OPEN-25），而 `state_hash` 是对整个 `WorldState` 的
    /// postcard 编码求 `blake3`，所以任何新字段都会按构造移动它——这正是 JOB-0064 为它的两个坐标
    /// 字段重录这个常数的原因。此处两个新字段都处于空值（水位 `EventSequence::FIRST`、摘要全零），
    /// 这正是一个刚物化出的世界必须携带的东西。
    ///
    /// JOB-0080 又移动了它，而这一次世界真的变了：以前 `SpeciesRecord` 给每个物种都带
    /// `trophic_code: 0`，因为物化桥漏掉了生物圈的营养级角色。通过文档点名的那同一个入口重新记录
    /// （`worldctl new --seed 1 --archetype realistic_earth`，不带 `--name`）：世界的名字是
    /// `WorldState` 的一部分，所以一次给世界命名的运行会记录到不同的哈希——这个常数第一次尝试时
    /// 就是这么被逮到的。
    ///
    /// JOB-0087 第三次移动了它，而这一次世界**没有**变：每个 `EventEnvelope` 多了 `place`，而
    /// `state_hash` 对整个 `WorldState` 的 postcard 布局求哈希——`Narrative.events` 就在其中，所以
    /// 每个事件多一个字段就会移动摘要，即便相同的事实仍发生在相同的 tick 上。place 值是世界以前
    /// 无法陈述的事实（它压根没记录）；没有哪条曾经为真的事实因此变得不真。通过文档点名的同一个
    /// 入口重新记录（`worldctl new --seed 1 --archetype realistic_earth`，不带 `--name`）。
    /// 类地世界 seed 1 的物化状态哈希。
    ///
    /// 这个数会随**世界里装了什么**而变，不只是随桥接代码而变：JOB-0094 把配方表从 1 条
    /// 扩到 9 条、把商品目录从 2 种扩到 26 种，Economy 的默认值因此不同，哈希随之改变；
    /// JOB-0098 又把目录扩到 28 种（黏土、秆草）并给每种货加了质量量纲；JOB-0099 把
    /// 食物从「按克计价」改成「按公斤计价」，食物基准价整体下调。
    /// JOB-0101 给 Society 加了年龄表（`lives`），`SchemaVersion` 13 → 14：同样是类地世界 seed 1，
    /// 物化出来的字节多了一个空表与一个新的版本号，哈希因此再换一次。表在物化时是空的——年龄
    /// 由 `aging_system` 在仿真里按种子抽，生成器不写年龄，所以这里变的是**格式**不是人口。
    ///
    /// JOB-0102 又让物质层多了一张田块表（`Material.fields`）与一张作物目录
    /// （`Catalog.crops`），`SchemaVersion` 14 → 15。物化时两张表都不是空的：目录里有七种作物，
    /// 田块表还是空的（田由 `farming_system` 在仿真里开，生成器不种地），所以这一次变的是
    /// 「世界多了一份作物目录」这件真事，而不是别的。
    ///
    /// JOB-0103 让物质层再多一张畜群表（`Material.herds`）与一张品种目录（`Catalog.breeds`），
    /// `SchemaVersion` 15 → 16。与田块同理：品种目录里是五种家畜（牛、羊、猪、鸡、马），
    /// 畜群表是空的——群由 `husbandry_system` 在仿真里开，生成器不给谁发羊。
    ///
    /// JOB-0104 让物质层再多两张表：`Material.deposits`（矿脉）与 `Material.vehicles`（载具），
    /// `SchemaVersion` 16 → 17。物化时两张都是空的——矿脉由 `land_system` 划出矿地时一起登记，
    /// 车由 `logistics_system` 从落成的载具作品派生，生成器两样都不写。所以这次变的是格式与版本号，
    /// 顺带把两张空表摆进字节里。
    ///
    /// JOB-0108 又换了它，而这一回世界真的不一样了：物化时给每个居民发一笔开局钱包
    /// （`GENESIS_PURSE`），`Economy.purses` 从空表变成「每人一笔」。这是全世界唯一的
    /// 造币点，也是「货币总量守恒」这条门禁的起点——此后每一文钱都只在居民、商队与
    /// 国库之间转手。
    ///
    /// JOB-0114 让 `WorldState` 多了一个 `rules` 字段（世界规则从常量变成数据，`SchemaVersion`
    /// 17 → 18）：字段按线格式追加在末尾，所以同样的类地世界 seed 1 现在多编码 15 个整数。
    /// 默认规则逐位等于旧常量，模拟行为不变；变的是**格式**，因此哈希照例再换一次。
    /// JOB-0116 让 `Vehicle` 多了一个 `in_transit` 字段（在途运输，`SchemaVersion` 18 → 19）。
    /// 车在物化时一辆都没有——载具由 `logistics_system` 从落成的作品派生，生成器不造车。
    /// 所以这一次变的**不是**世界，而是 `Economy`/`Civilization` 里那个跟着版本走的
    /// `schema_version` 字段（它同时在 `WorldState` 的线格式里），以及 `Vehicle` 的字段声明。
    /// 同一个理由已经在 JOB-0101、0102、0103、0104 上出现过：格式改了，字节就改，读数不必改。
    /// 至于「车不再瞬移」这件事在六组对照里为什么一位都没动，见 `tests/population/baseline.json`
    /// 的 `reason`：六组世界里既没有落成的载具作品，也就跑不到那条路径。
    ///
    /// JOB-0120 又把剩下的八类硬编码规则搬进了 `WorldRules`（生育与育龄、职业权重、工资份额、
    /// 贸易抽成与损耗、迁徙门槛、贪污额度、赈济阈值、畜群承载）：同样是往 `rules` 这个末尾字段里
    /// 追加 30 个整数与两个嵌套表，默认值逐位等于旧常量，所以仿真行为一位不动，变的只是字节。
    /// `SchemaVersion` 也顺带从 19 升到 20：`rules` 是 `WorldState` 的线格式字段，字段一多，
    /// 旧 payload 再也读不出同一个世界，按惯例整档拒绝（理由与 JOB-0101/0102/0103/0104/0116 相同）。
    ///
    /// JOB-0121 再走一遍同一条路：`WorldState` 末尾多了 `world_ruleset: Option<String>`（这一版
    /// 的默认世界里它是 `None`，postcard 只多出一个 0 字节），`SchemaVersion` 从 20 升到 21。
    /// 规则读数一位没变——`a_pack_without_a_rules_section_materialises_the_default_rules` 仍在
    /// 钉着这一点——变的只是字节。
    ///
    /// R4 又一次只改格式：`WorldState` 末尾多了 `hydro`（水文段：网格定标常数、产流系数与
    /// 1,000 格土壤含水量），`SchemaVersion` 从 21 升到 22。物化出来的世界每一格都是设计默认的
    /// 初始含水量（60 mm），1,000 个 `i64` 全是同一个数——但它们是**新的字节**，所以哈希照例再换
    /// 一次。规则读数、人口、货架一位没变（六臂人口基线的逐字段核对记在
    /// `jobs/r4-hydro-in-world-sim/verification.md`）。
    ///
    /// R2（种子链与溯源段）是第一次**世界内容变了、格式没变**的重钉：`WorldOutput` 末尾追加了
    /// `provenance` 溯源段，七层生成器也从「共用根种子」改成「各用自己那一层的派生种子」。
    /// `SchemaVersion` 仍是 22——`provenance` 不进 `WorldState`（`docs/14:192`）——但
    /// `world_id` 是 `blake3(postcard(WorldOutput))` 的前 16 字节派生的（`materialise.rs:15-17`），
    /// 生成物字节一变，`world_id` 就变，`state.meta.world_id` 跟着变，`state_hash` 也就变。
    /// 换句话说：**快照格式没动，世界里装的东西动了**。基准值 `cd47a486…` 记的是 R4 那一版内容。
    ///
    /// 所以它证明的是「物化结果与这一版内容逐位一致」，不是「桥接没动」。
    ///
    /// R5a 又一次只改格式：`WorldMeta` 末尾多了 `calibration_digest`（这个世界用的是哪一套
    /// 水文校准数据），`SchemaVersion` 从 22 升到 23。世界里装的东西一位没变——生成器的种子链
    /// 没动、物质层没动、人口没动——变的是**快照字节**：多出 32 字节摘要，后面的字段整体后移。
    /// 所以重钉的是哈希，不是任何一条读数。
    ///
    /// R7b 又一次只改内容、不改格式：`WorldOutput` 末尾追加了 `catalog`（S0–S2 宇宙背景 /
    /// 大尺度结构 / 星系目录），`PROVENANCE_SCHEMA` 1→2（多三条数据集出处），
    /// `GeneratorVersion` 3→4。`SchemaVersion` 仍是 23——目录不进 `WorldState`——但
    /// `world_id` 是 `blake3(postcard(WorldOutput))` 的前 16 字节派生的，生成物字节一变，
    /// `state.meta.world_id` 就变，`state_hash` 跟着变。这次变的是**世界里装的东西**：
    /// 同一颗种子现在多带一段宇宙目录，而七层的产物一位没动（金样的 biosphere /
    /// civilization / narrative / feedback 四类计数器在重钉前后逐字相同）。
    ///
    /// R8 第六次重钉，也是只改格式：`WaterNet` 末尾追加了 `stored_ml` /
    /// `storage_capacity_ml`（跨日蓄水），`SchemaVersion` 从 24 升到 25。物化出来的世界一位
    /// 没变——生成器不写水库，两列都是默认值（库存全零、容量按许可乘 `STORAGE_DAYS`）——
    /// 变的是快照字节：`water` 段多两列，版本号多一。所以重钉的是哈希，不是任何一条读数。
    ///
    /// R9 第七次重钉，而这一回**世界真的不一样了**：`food_capacity_of` 从 `200 + 降水mm`
    /// （钳到 200..2_600）改成按 1:1 空间尺度推的 `降水mm × 734 / 1000` 公斤，每个地点的
    /// `Location::food_capacity` 都换了量级（800 mm 的地点从 1,000 变成 587）。同一个种子
    /// 现在物化出的是一颗容量按现实面积与单产标定的行星，所以哈希必须跟着换，而不是
    /// 「格式又动了」。
    ///
    /// R10 第八次重钉，同样是**世界真的变了**：`food_capacity_of` 的输出口径从「两天产量」
    /// 换成「一年产量」（同一块地乘 365 / 2，800 mm 的地点从 587 变成 107,164 公斤），
    /// 因为 `food_capacity` 从此只有一个含义。种子的其他一切未动：生成器、物化桥、
    /// 每个地点的坐标与名称、每种物种的生物量，连 `food_stock` 都是原值。
    /// R18 第九次重钉，原因不是生成器或物化桥，而是**世界规则变了**：默认
    /// `days_per_year` 从 360 改成 365，`WorldRules` 是 `WorldState` 的一部分，
    /// 因此同一个 seed 的初始 `state_hash` 换新；生成器、地点、物种与
    /// `food_stock` 都未动。CLI 的 `new` 仍产出同一颗星球，只是历法字段不同。
    ///
    /// R19 第十次重钉：开局人口现在带 `Society.births`（无父母、祖德 0、按种子定性别），
    /// 并且 `SchemaVersion` 25→26。生成器、地点、物种、钱包都没动。
    ///
    /// R22 第十一次重钉：`BirthRecord` 末尾追加 `household_id`，`SchemaVersion` 26→27；
    /// 28 个开局居民按地点分成 14 户。生成器、地点、物种、钱包与人口数都没动。
    ///
    /// R26 第十二次重钉：`Society` 末尾追加 `households`（户实体：户号、成立 tick、成员表），
    /// `SchemaVersion` 27→28。开局还是 14 户、28 名成员，生成器、地点、物种、钱包与人口数都没动。
    ///
    /// R29 第十四次重钉：`WorldState` 末尾追加 `health`（空的免疫表），
    /// `SchemaVersion` 30→31；生成器、地点、城市、物种、钱包、人口与户都没动。
    ///
    /// R35 第十五次重钉：`CityReference` 末尾追加 `utc_offset_minutes`（标准时偏移），
    /// `SchemaVersion` 31→32；生成器、地点、城市数、物种、钱包、人口与户都没动。
    ///
    /// R38 第十六次重钉：`Physical` 末尾追加 `celestial`（黄赤交角 + 可选月球轨道），
    /// `SchemaVersion` 32→33；默认即现实地球，生成器、地点、城市数、物种、钱包、人口与户都没动。
    ///
    /// R47 第十八次重钉：`WorldRules` 末尾追加 `civil`（文明法七字段），
    /// `SchemaVersion` 34→35；默认值逐位等于 R27 的常量，生成器、地点、城市数、
    /// 物种、钱包、人口与户都没动，差异只来自新结构本身。
    ///
    /// R49 第十九次重钉：`Ecology` 末尾追加 `cohorts`/`succession`（三龄级与演替），
    /// `SchemaVersion` 35→36；两者在开局都是空表（缺省读作「全是成体」「顶极群落」），
    /// 生成器、地点、城市数、物种、钱包、人口与户都没动，差异只来自两个空表的长度前缀。
    ///
    /// R51 第二十次重钉：`Polity` 末尾追加 `legitimacy_bp`/`tax_compliance_bp`/
    /// `unrest_bp`/`treasury_at_last_day` 四个标量，`SchemaVersion` 36→37；开局取
    /// 中性值（合法性 5000、遵从 7500、动荡 3000、上一日国库 0），生成器、地点、
    /// 城市数、物种、钱包、人口与户都没动，差异只来自这四个标量的字节。
    ///
    /// R81 第二十三次重钉：`WorldState` 末尾追加 `parcel_practices`（空的地块措施簿），
    /// `SchemaVersion` 39→40；生成器、地点、城市数、物种、钱包、人口与户都没动，差异只
    /// 来自这个空表的长度前缀与 schema 号。
    const REALISTIC_EARTH_SEED_ONE_STATE_HASH: &str =
        "221ef1ba50bfa8fcf8df166500bec34b563b21b291eaeddff78f6855ecc7e1b7";

    /// R10 的量化锚点：一块 17.86 ha 的雨养耕地，年产 107 吨谷，够养 1,468 人。
    ///
    /// 这是 brief §2 第 1、2 条目标的直接读数，也是本批唯一一处把「面积 × 降水 × 水分利用
    /// 效率」与「一人一年的口粮」摆在一起的地方。两条都从**公开入口**测：容量走
    /// `world_sim::state::Location::food_capacity`，座位走
    /// `world_sim::systems::population_system::capacity_for`。
    #[test]
    fn an_800_mm_location_yields_107_tonnes_a_year_and_seats_about_1468() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        // 每个地点的年产量按材料化时的派生量复算：区域容量 ÷ LOCATIONS_PER_REGION。
        let mut yields: Vec<i64> = state
            .physical
            .locations
            .values()
            .map(|location| location.food_capacity.get())
            .collect();
        yields.sort_unstable();
        let median = yields[yields.len() / 2];
        // 800 mm 的温带地点：800 × 133,955 / 1,000 = 107,164 公斤/年（±10% 覆盖气候层取整）。
        assert!(
            (90_000..=130_000).contains(&median),
            "a mid-latitude location must yield about 107 tonnes a year, got {median} kg"
        );
        // 座位：107,164 ÷ 73 ≈ 1,468 人，落在 brief 要求的 1,400–1,800 之间。
        let seats = world_sim::systems::population_system::capacity_for(Grams::new(median));
        assert!(
            (1_400..=1_800).contains(&seats),
            "a mid-latitude location must seat about 1,468, got {seats}"
        );
    }

    #[test]
    fn every_archetype_name_round_trips_through_the_parser() {
        for archetype in Archetype::ALL {
            let parsed = parse_archetype(archetype.as_str(), UNBOUND_CORRELATION_ID)
                .expect("a legal name parses");
            assert_eq!(parsed, archetype);
        }
    }

    #[test]
    fn an_unknown_archetype_lists_the_legal_set() {
        let error = parse_archetype("realistic_mars", UNBOUND_CORRELATION_ID).expect_err("refused");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.as_ref().expect("details")["reason"],
            serde_json::json!(REASON_UNKNOWN_ARCHETYPE)
        );
        for archetype in Archetype::ALL {
            assert!(
                error.message.contains(archetype.as_str()),
                "{} does not mention {}",
                error.message,
                archetype.as_str()
            );
        }
    }

    #[test]
    fn generation_is_deterministic_for_a_seed_and_archetype() {
        let first = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let second = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        assert_eq!(first.digest, second.digest);
        assert_eq!(first.world_id, second.world_id);

        let left = materialise(&first, UNBOUND_CORRELATION_ID).expect("materialises");
        let right = materialise(&second, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(
            world_sim::projection::state_hash(&left),
            world_sim::projection::state_hash(&right)
        );
    }

    #[test]
    fn a_zero_seed_is_refused_as_a_bad_argument() {
        let error = generate(Archetype::RealisticEarth, 0, None, UNBOUND_CORRELATION_ID)
            .expect_err("refused");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.as_ref().expect("details")["reason"],
            serde_json::json!(REASON_UNUSABLE_SEED)
        );
        assert!(error.message.contains("--seed"), "{}", error.message);
    }

    #[test]
    fn materialised_state_has_regions_locations_and_a_clock() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert!(!state.physical.regions.is_empty());
        assert_eq!(
            state.physical.locations.len(),
            state.physical.regions.len() * LOCATIONS_PER_REGION
        );
        assert_eq!(state.meta.world_id, generated.world_id);
        assert_eq!(state.meta.world_seed, 1);
        assert_eq!(state.meta.tick, Tick::ZERO);
        assert_eq!(state.meta.revision, Revision::ZERO);
        assert!(state.meta.clock.validate().is_ok());
        for location in state.physical.locations.values() {
            assert!(location.food_capacity.get() > 0);
            assert!(location.food_stock.get() > 0);
        }
        for region in state.physical.regions.values() {
            assert!(region.climate_code <= world_sim::state::CLIMATE_CODE_MAX);
        }
        // R28：每个 region 一座城市，覆盖该区全部地点；城市不是 Location 的别名。
        assert_eq!(
            state.physical.cities.len(),
            state.physical.regions.len(),
            "默认每个区域建一座城"
        );
        for city in state.physical.cities.values() {
            assert_eq!(
                state.physical.regions[&city.region].id, city.region,
                "城市只挂一个存在的 region"
            );
            assert_eq!(city.locations.len(), LOCATIONS_PER_REGION);
            assert!(city.name.ends_with('城'), "城市名由 region 名派生");
            assert_eq!(city.founded_tick, Tick::ZERO, "开局城市成立于 0 tick");
            for location in &city.locations {
                assert_eq!(
                    state.physical.locations[location].region, city.region,
                    "城市不能跨区域覆盖地点"
                );
            }
            let climate = state.physical.regions[&city.region].climate_code;
            assert_eq!(
                city.reference,
                world_sim::geo::reference_city_for_climate(climate),
                "现实参照由该区气候代码决定"
            );
        }
        // 每个地点恰好属于一座城，不重不漏。
        let covered: BTreeSet<world_domain::EntityId> = state
            .physical
            .cities
            .values()
            .flat_map(|city| city.locations.iter().copied())
            .collect();
        assert_eq!(covered.len(), state.physical.locations.len());
    }

    #[test]
    fn a_named_world_carries_the_name_into_the_state() {
        let generated = generate(
            Archetype::HighFantasy,
            7,
            Some("Vespera"),
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(state.meta.name, "Vespera");
    }

    /// 「搬走桥接没有改变任何东西」的回归见证：开发者在搬走之前
    /// CLI 为这个 seed 构建出的世界，就是本模块在搬走之后构建出的世界。
    #[test]
    fn the_materialised_world_keeps_the_cli_recorded_state_hash() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(
            digest_hex(&world_sim::projection::state_hash(&state)),
            REALISTIC_EARTH_SEED_ONE_STATE_HASH
        );
    }

    #[test]
    fn every_founder_carries_a_birth_record_without_parents() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(
            state.society.births.len(),
            state.society.beings.len(),
            "R19: every starting being has a birth record"
        );
        for id in state.society.beings.keys() {
            let record = state
                .society
                .births
                .get(id)
                .unwrap_or_else(|| panic!("{id} has no birth record"));
            assert_eq!(
                record.father, None,
                "开局居民在本世界没有父亲记录，不是没有父亲"
            );
            assert_eq!(
                record.mother, None,
                "开局居民在本世界没有母亲记录，不是没有母亲"
            );
            assert_eq!(record.ancestral_virtue, 0, "开局居民的祖德按未知中性记");
            assert!(record.birth_day <= 0, "开局居民出生在本世界纪元之前");
            assert!(record.birth_hour < 24, "出生小时是本地小时");
            assert!(record.birth_minute < 60, "出生分钟是本地分钟");
            assert_eq!(
                record.bazi,
                world_sim::birth::bazi_for_day(
                    &state,
                    record.birth_day,
                    record.birth_hour,
                    record.birth_minute,
                )
                .expect("开局居民的四柱可以复算"),
                "开局居民同样有四柱完整命盘"
            );
            for [stem, branch] in record.bazi.pillars {
                assert!(stem < 10, "天干编码合法");
                assert!(branch < 12, "地支编码合法");
            }
            assert!(
                matches!(
                    record.sex,
                    world_sim::birth::Sex::Female | world_sim::birth::Sex::Male
                ),
                "开局居民有确定的性别"
            );
        }
        let households: BTreeSet<u32> = state
            .society
            .births
            .values()
            .map(|record| record.household_id)
            .collect();
        assert!(
            households.iter().all(|id| *id > 0),
            "R22：开局既有居民都必须有出生户号"
        );
        assert_eq!(
            households.len(),
            state.physical.locations.len(),
            "默认每地点 2 人，按 2.2 尺寸循环应恰好一地一户"
        );
        for household in households {
            let members = state
                .society
                .births
                .values()
                .filter(|record| record.household_id == household)
                .count();
            assert_eq!(members, 2, "默认 28 人每户 2 人");
            // R26：台账户号必须有对应户实体，且实体成员与台账户号一致。
            let entity = state
                .society
                .households
                .get(&household)
                .unwrap_or_else(|| panic!("户 {household} 没有实体"));
            assert_eq!(entity.id, household, "实体户号与键一致");
            assert_eq!(
                entity.founded_tick, state.meta.tick,
                "开局户成立于初始 tick"
            );
            assert_eq!(entity.members.len(), 2, "实体成员含全部开局居民");
            for member in &entity.members {
                assert_eq!(
                    state.society.births[member].household_id, household,
                    "实体成员与出生台账户号一致"
                );
            }
        }
    }

    #[test]
    fn start_population_defaults_to_the_r19_twenty_eight() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise_with_population(
            &generated,
            Some(&StartPopulation::everywhere(DEFAULT_START_BEINGS)),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");
        assert_eq!(state.society.beings.len(), 28);
        assert_eq!(state.society.births.len(), 28);
        assert_eq!(
            digest_hex(&world_sim::projection::state_hash(&state)),
            REALISTIC_EARTH_SEED_ONE_STATE_HASH,
            "显式 28 人且不过滤 Region 时，必须逐位回到 R28 默认世界（R29 只为空免疫表重钉）"
        );
    }

    #[test]
    fn start_population_places_the_requested_number_in_the_chosen_region() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let default = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        let (region_id, region_name) = default
            .physical
            .regions
            .iter()
            .map(|(id, region)| (*id, region.name.clone()))
            .next()
            .expect("a generated world has at least one region");

        let state = materialise_with_population(
            &generated,
            Some(&StartPopulation::in_regions(3, [region_name.clone()])),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");

        assert_eq!(state.society.beings.len(), 3);
        assert_eq!(state.society.births.len(), 3);
        for being in state.society.beings.values() {
            let location = state
                .physical
                .locations
                .get(&being.location)
                .expect("being is in a location");
            assert_eq!(location.region, region_id, "所有人都落在选中的 Region");
            let record = state
                .society
                .births
                .get(&being.id)
                .unwrap_or_else(|| panic!("{} has no birth record", being.id));
            assert_eq!(
                record.bazi,
                world_sim::birth::bazi_for_day(
                    &state,
                    record.birth_day,
                    record.birth_hour,
                    record.birth_minute,
                )
                .expect("bazi recomputes"),
                "四柱仍由出生时刻自动排出，不是外部输入"
            );
        }
        let households: BTreeSet<u32> = state
            .society
            .births
            .values()
            .map(|record| record.household_id)
            .collect();
        let occupied: BTreeSet<EntityId> = state
            .society
            .beings
            .values()
            .map(|being| being.location)
            .collect();
        assert_eq!(
            households.len(),
            occupied.len(),
            "3 人分在已占用的每个地点至少 1 户"
        );
        assert!(households.iter().all(|id| *id > 0));
        for household in households {
            let members = state
                .society
                .births
                .values()
                .filter(|record| record.household_id == household)
                .count();
            assert!((1..=2).contains(&members), "3 人开局每户不超过 2 人");
        }
    }

    #[test]
    fn start_population_scales_to_one_thousand_with_birth_records() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise_with_population(
            &generated,
            Some(&StartPopulation::everywhere(1_000)),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");

        assert_eq!(state.society.beings.len(), 1_000);
        assert_eq!(state.society.births.len(), 1_000);
        let mut by_location: BTreeMap<EntityId, usize> = BTreeMap::new();
        for being in state.society.beings.values() {
            *by_location.entry(being.location).or_default() += 1;
            let record = state
                .society
                .births
                .get(&being.id)
                .unwrap_or_else(|| panic!("{} has no birth record", being.id));
            assert_eq!(
                record.bazi,
                world_sim::birth::bazi_for_day(
                    &state,
                    record.birth_day,
                    record.birth_hour,
                    record.birth_minute,
                )
                .expect("bazi recomputes"),
                "1000 人开局也没有一条四柱是外部输入的"
            );
        }
        assert_eq!(by_location.len(), state.physical.locations.len());
        let smallest = by_location.values().copied().min().expect("has locations");
        let largest = by_location.values().copied().max().expect("has locations");
        assert_eq!(
            (smallest, largest),
            (71, 72),
            "1000 人按 14 个地点连续分配：前 6 个 72，其余 71"
        );
        let households: BTreeSet<u32> = state
            .society
            .births
            .values()
            .map(|record| record.household_id)
            .collect();
        assert!(
            (400..=500).contains(&households.len()),
            "1000 人按平均 2.2 人/户应落在 400–500 户，实际 {}",
            households.len()
        );
        for household in households {
            let members = state
                .society
                .births
                .values()
                .filter(|record| record.household_id == household)
                .count();
            assert!(
                (1..=4).contains(&members),
                "户内人数 {members} 超出尺寸循环"
            );
        }
    }

    #[test]
    fn start_population_rejects_zero_unknown_region_and_over_cap() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let zero = materialise_with_population(
            &generated,
            Some(&StartPopulation::everywhere(0)),
            UNBOUND_CORRELATION_ID,
        )
        .expect_err("zero is refused");
        assert_eq!(zero.code, ErrorCode::InvalidArgument);
        assert_eq!(
            zero.details
                .as_ref()
                .and_then(|details| details.get("reason"))
                .and_then(serde_json::Value::as_str),
            Some(REASON_START_POPULATION)
        );

        let unknown = materialise_with_population(
            &generated,
            Some(&StartPopulation::in_regions(3, ["not-a-region".to_owned()])),
            UNBOUND_CORRELATION_ID,
        )
        .expect_err("unknown region is refused");
        assert_eq!(unknown.code, ErrorCode::InvalidArgument);
        assert!(
            unknown.message.contains("available regions"),
            "{}",
            unknown.message
        );

        let over = materialise_with_population(
            &generated,
            Some(&StartPopulation::everywhere(MAX_START_BEINGS + 1)),
            UNBOUND_CORRELATION_ID,
        )
        .expect_err("over cap is refused");
        assert_eq!(over.code, ErrorCode::InvalidArgument);
        assert!(over.message.contains("exceeds"), "{}", over.message);
    }

    #[test]
    fn the_world_id_is_the_first_sixteen_digest_bytes() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let digest = digest_hex(&generated.digest);
        assert_eq!(digest.len(), 64, "a blake3 digest is 64 hex digits");
        assert_eq!(generated.world_id.to_hex(), digest[..32]);
    }

    #[test]
    fn the_climate_code_is_the_documented_order() {
        assert_eq!(climate_code_of(ClimateKind::TropicalRainforest), 0);
        assert_eq!(climate_code_of(ClimateKind::DesertHot), 3);
        assert_eq!(climate_code_of(ClimateKind::Highland), 14);
    }

    #[test]
    fn whole_truncates_toward_zero() {
        assert_eq!(whole(Fixed::from_whole(7)), 7);
        assert_eq!(whole(Fixed::from_milli(2_500)), 2);
        assert_eq!(whole(Fixed::ZERO), 0);
    }

    #[test]
    fn the_reasons_are_distinct_and_kebab_case() {
        let reasons = [
            REASON_UNKNOWN_ARCHETYPE,
            REASON_UNUSABLE_SEED,
            REASON_GENERATION_FAILED,
            REASON_UNENCODABLE_WORLD,
            REASON_ENTITY_ID_EXHAUSTED,
            REASON_UNKNOWN_RULESET,
        ];
        for (index, reason) in reasons.iter().enumerate() {
            assert!(
                reason.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{reason} is not a lowercase, kebab-case reason"
            );
            assert!(
                !reasons[..index].contains(reason),
                "{reason} is reported by two failures"
            );
        }
    }

    /// 旧内容包（没有 `rules` 段）物化出来的规则必须逐位等于默认值，时钟也仍是默认时钟，
    /// 这就是「规则数据化不改变行为」在物化这一层的证据（JOB-0114）。
    #[test]
    fn a_pack_without_a_rules_section_materialises_the_default_rules() {
        let generated = generate(Archetype::RealisticEarth, 1, None, UNBOUND_CORRELATION_ID)
            .expect("generates");
        let state = materialise(&generated, UNBOUND_CORRELATION_ID).expect("materialises");
        assert_eq!(state.rules, WorldRules::default());
        assert_eq!(state.meta.clock, default_clock());
    }

    /// 内容包写了 `rules` 段时，世界规则跟着包走，`ticks_per_day` 也真的进了世界时钟
    /// （JOB-0114）。没写的项仍然取默认值，所以包可以只写想改的那几项。
    #[test]
    fn a_pack_that_states_rules_moves_the_world_rules_and_the_clock() {
        let pack = pack_with_rules(serde_json::json!({
            "ticks_per_day": 48,
            "hunger_per_tick_bp": 75,
            "default_tax_bp": 250,
            "days_per_year": 300,
            "extraction_daily_yield": { "stone": 12 },
            "repair_threshold_bp": 6_000,
        }));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let state =
            materialise_with_pack(&generated, &pack, UNBOUND_CORRELATION_ID).expect("materialises");

        let defaults = WorldRules::default();
        assert_eq!(state.rules.ticks_per_day, 48);
        assert_eq!(state.rules.hunger_per_tick_bp, BasisPoints::new(75));
        assert_eq!(state.rules.default_tax_bp, BasisPoints::new(250));
        assert_eq!(state.rules.days_per_year, 300);
        assert_eq!(state.rules.repair_threshold_bp, BasisPoints::new(6_000));
        // 产量表按货种逐项覆盖：写了石头，别的仍是默认。
        assert_eq!(state.rules.extraction_daily_yield.stone, 12);
        assert_eq!(
            state.rules.extraction_daily_yield.timber,
            defaults.extraction_daily_yield.timber
        );
        // 包没写的项保持默认。
        assert_eq!(state.rules.eat_threshold_bp, defaults.eat_threshold_bp);
        assert_eq!(state.rules.max_eat_grams, defaults.max_eat_grams);

        // 时钟的日长与年长就是规则说的那两个数，所以系统读时钟时看到的是包里那一天。
        assert_eq!(state.meta.clock.day_length_ticks, 48);
        assert_eq!(state.meta.clock.days_per_year, 300);
        assert!(state.meta.clock.validate().is_ok());
    }

    /// 选中预设时，预设的 `rules` 段叠在内容包的 `rules` 段之上，而不是把它整个换掉
    /// （JOB-0121）：包写了包的那几项，预设写了预设的那几项，两层都生效。
    #[test]
    fn a_chosen_ruleset_layers_on_top_of_the_pack_rules() {
        let pack = pack_with_rules(serde_json::json!({ "ticks_per_day": 48 }));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let state = materialise_with_pack_and_ruleset(
            &generated,
            &pack,
            Some("harsh"),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");
        let defaults = WorldRules::default();

        // 内置的「严酷」预设把饥饿抬到 100 基点/tick（默认 5 的二十倍）、把赈济砍半（20 → 10）。
        // 预设里写的是绝对值，所以默认值从 50 收到 5 之后，两层的差从两倍变成了二十倍；
        // 这是内容包数据（assets/content/templates/rulesets.json），不在本批允许修改的路径里。
        assert_eq!(defaults.hunger_per_tick_bp, BasisPoints::new(5));
        assert_eq!(defaults.relief_grant, 20);
        assert_eq!(state.rules.hunger_per_tick_bp, BasisPoints::new(100));
        assert_eq!(state.rules.relief_grant, 10);
        // 包自己写的那项仍在：预设是叠加，不是替换。
        assert_eq!(state.rules.ticks_per_day, 48);
        assert_eq!(state.meta.clock.day_length_ticks, 48);
        // 两层都没写的项仍是默认值。
        assert_eq!(state.rules.max_eat_grams, defaults.max_eat_grams);
        // 世界记住自己用的是哪一套。
        assert_eq!(state.world_ruleset.as_deref(), Some("harsh"));
    }

    /// 「标准」预设在内置包里是一个空 `rules` 段，所以选它与不选必须造出同一个世界
    /// （JOB-0121）——这条断言就是「预设入口不会悄悄改变旧世界」的证据。
    #[test]
    fn the_standard_ruleset_materialises_the_same_world_as_no_ruleset() {
        let pack = pack_with_rules(serde_json::json!({ "hunger_per_tick_bp": 75 }));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let plain =
            materialise_with_pack(&generated, &pack, UNBOUND_CORRELATION_ID).expect("materialises");
        let standard = materialise_with_pack_and_ruleset(
            &generated,
            &pack,
            Some("standard"),
            UNBOUND_CORRELATION_ID,
        )
        .expect("materialises");

        // 规则与时钟逐位相同：空预设没有覆盖任何一项，也就没有改变这个世界。
        assert_eq!(standard.rules, plain.rules);
        assert_eq!(standard.meta.clock, plain.meta.clock);
        // 没选就不记编号；选了就记下是哪一套。指纹因此不同——记的是「你点了哪一套」，
        // 不是规则本身；同一份输入仍然只有唯一结果，确定性不受影响。
        assert_eq!(plain.world_ruleset, None);
        assert_eq!(standard.world_ruleset.as_deref(), Some("standard"));
        assert_ne!(
            world_sim::projection::state_hash(&standard),
            world_sim::projection::state_hash(&plain),
            "选中的预设编号是状态的一部分，指纹就该跟着变"
        );
    }

    /// 点名要一套包里没有的预设必须报错，并列出这个包到底有哪几套（JOB-0121）。
    #[test]
    fn an_unknown_ruleset_is_refused_with_the_available_ids() {
        let pack = pack_with_rules(serde_json::json!({}));
        let generated = generate_with_pack(
            Archetype::RealisticEarth,
            1,
            None,
            &pack,
            UNBOUND_CORRELATION_ID,
        )
        .expect("generates");
        let error =
            materialise_with_pack_and_ruleset(&generated, &pack, Some("gentle"), "corr-ruleset")
                .expect_err("refused");

        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.as_ref().expect("details")["reason"],
            serde_json::json!(REASON_UNKNOWN_RULESET)
        );
        assert!(error.message.contains("gentle"), "{}", error.message);
        assert!(error.message.contains("standard"), "{}", error.message);
        assert!(error.message.contains("harsh"), "{}", error.message);
        assert_eq!(error.correlation_id, "corr-ruleset");
    }

    /// 拿内置内容包，把 `rules/material.json` 换成带 `rules` 段的版本再解析。
    ///
    /// 只替换一份文档，让「包说了规则」这条路径在单测里真的走一遍，而不是靠一份改过的
    /// 仓库内容来证明（JOB-0114）。
    fn pack_with_rules(section: serde_json::Value) -> ContentPack {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/content");
        ContentPack::parse(|path| {
            let text = std::fs::read_to_string(root.join(path)).map_err(|error| {
                world_content::ContentError::Io {
                    path: path.to_owned(),
                    reason: error.to_string(),
                }
            })?;
            if path != "rules/material.json" {
                return Ok(text);
            }
            let parse_failure = |error: serde_json::Error| world_content::ContentError::Parse {
                path: path.to_owned(),
                reason: error.to_string(),
            };
            let mut document: serde_json::Value =
                serde_json::from_str(&text).map_err(parse_failure)?;
            document["rules"] = section.clone();
            serde_json::to_string(&document).map_err(parse_failure)
        })
        .expect("一份带 rules 段的包必须能解析")
    }
}
