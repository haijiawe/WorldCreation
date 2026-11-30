//! 流水线：L0 → L1 → … → L6，全有或全无。
//!
//! # 本文件执行的契约
//!
//! 1. **顺序。** 各层按 [`Layer::ALL`] 的顺序运行。一层只能看到
//!    它之前各层的输出。
//! 2. **全有或全无。** 第一个错误中止整个生成，并以所属层
//!    为归属返回。不存在部分填充的 [`WorldOutput`]，不存在“尽力而为”
//!    模式，也没有任何途径观察到半成品世界：只要任何一层失败，
//!    该值就根本不存在。
//! 3. **`life_exists` is back-filled from L4.** L1 writes `false` (it cannot know);
//!    L4 之后流水线把 [`biosphere::Biosphere::has_life`] 写入主行星。
//!    这是对旧代码缺陷的修复（`VirtualWorldEngine.ts:288-293`）：
//!    天体层过去*拥有* `lifeExists`，因此每当 L4 改变时它便与
//!    物种表相矛盾。
//! 4. **跨层反馈是推导的，不是施加的。** [`derive_cross_layer_feedback`]
//!    记录事后耦合了什么；它从不回流进某一层的
//!    数字，因此生成保持无环且可复现。

use world_content::ContentPack;

use crate::catalog::CosmosCatalog;
use crate::config::ResolvedRecipe;
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::{biosphere, celestial, civilization, climate, geology, meta, narrative};
use crate::output::WorldOutput;
use crate::provenance_section::{CONTENT_PACK_DATASET_ID, WorldProvenance};
use crate::types::{CrossLayerFeedback, FeedbackEdge, FeedbackKind, Fixed, Layer, WorldGenInput};
use crate::version;

/// 生成一个世界。
///
/// # Order
///
/// 1. 版本门，在设置了 [`WorldGenInput::expected_generator_version`] 时生效。
///    不匹配会在做任何工作之前被拒绝，因此旧快照永远不会
///    被同一 seed 生成的不同世界悄悄替换。
/// 2. Recipe 解析：先校验，然后让显式字段覆盖 archetype
///    preset.
/// 3. 按顺序 L0 → L6，遇到第一个错误即中止。
/// 4. L4 → L1 的 `life_exists` 回填。
/// 5. 跨层反馈。
///
/// # Errors
///
/// - 期望版本过期或来自未来时返回 [`GenError::GeneratorVersionMismatch`]。
/// - recipe 校验失败时返回 [`GenError::InvalidConfig`]。
/// - 编译好的内容包无法服务该 archetype 时返回 [`GenError::Content`]；
///   该检查在任何层运行之前进行。
/// - 任何层自身的错误，以 [`GenError::in_layer`] 归属。自 JOB-0003 起
///   已没有占位层，因此这里不再产生 [`GenError::NotImplemented`]；
///   该变体保留在枚举里，因为将来新增系统种类的批次可能需要拒绝
///   它尚未实现的系统。
pub fn generate(input: &WorldGenInput) -> Result<WorldOutput, GenError> {
    generate_with_pack(input, ContentPack::embedded()?)
}

/// 用显式内容包生成一个世界（JOB-0095）。
///
/// `generate` 就是使用内嵌内容包的本函数，因此两条路径的唯一区别在于
/// 世界诞生时使用*哪一套*定义。调用方提供它稍后将
/// 冻结进 `WorldState.material.catalog` 的内容包，从而让生成与
/// 编译目录永不彼此矛盾。
///
/// # Errors
///
/// 与 `generate` 记录的同一集合。
pub fn generate_with_pack(
    input: &WorldGenInput,
    pack: &ContentPack,
) -> Result<WorldOutput, GenError> {
    if let Some(expected) = input.expected_generator_version {
        version::require_current(expected)?;
    }

    let mut recipe: ResolvedRecipe = input.recipe.merge()?;

    // 变量优先于常量：只有诊断路径会先改写这一层，从而**只**让该层及其下游变。
    // 这条覆盖口是「改任一层 seed，下游必变」的判别力测试用的，正常生成永远走默认派生链。
    if let Some((level, seed)) = input.seed_override {
        recipe.layer_seeds = recipe.layer_seeds.with_level_override(level, seed)?;
    }

    // 内容包在编译期就嵌入（`world-content`），因此这里失败意味着
    // 构建坏了，而不是 recipe 有误；它在任何层运行前就被检查，
    // 以免用代码无法理解的内容产出任何世界。
    let content = ResolvedContent::resolve(pack, recipe.archetype)?;

    let meta_physics =
        meta::MetaPhysics::build(&recipe).map_err(|error| error.in_layer(Layer::MetaPhysics))?;
    let mut celestial = celestial::CelestialSystem::build(&recipe, &meta_physics)
        .map_err(|error| error.in_layer(Layer::Celestial))?;
    let geology = geology::build(&recipe, &meta_physics, &celestial)
        .map_err(|error| error.in_layer(Layer::Geology))?;
    let climate = climate::build(&recipe, &meta_physics, &celestial, &geology, &content)
        .map_err(|error| error.in_layer(Layer::Climate))?;
    let biosphere = biosphere::build(
        &recipe,
        &meta_physics,
        &celestial,
        &geology,
        &climate,
        &content,
    )
    .map_err(|error| error.in_layer(Layer::Biosphere))?;

    // L4 → L1：物种表决定主行星是否有生命。
    backfill_life_exists(&mut celestial, &biosphere)?;

    let civilization = civilization::build(
        &recipe,
        &meta_physics,
        &celestial,
        &geology,
        &climate,
        &biosphere,
        &content,
    )
    .map_err(|error| error.in_layer(Layer::Civilization))?;
    let narrative = narrative::build(
        &recipe,
        &meta_physics,
        &celestial,
        &geology,
        &climate,
        &biosphere,
        &civilization,
    )
    .map_err(|error| error.in_layer(Layer::Narrative))?;

    let feedback =
        derive_cross_layer_feedback(&meta_physics, &geology, &climate, &biosphere, &civilization);

    // 溯源段与七层读的是同一份 `LayerSeeds`（`recipe` 里的那一份），所以段里记的种子就是
    // 七层实际开流用的种子，不可能各说各话。
    let provenance = WorldProvenance::build(
        &recipe.layer_seeds,
        CONTENT_PACK_DATASET_ID,
        pack.dataset_version(),
    )
    .map_err(|error| GenError::Content {
        path: "provenance_section".to_owned(),
        reason: error.to_string(),
    })
    .map_err(|error| error.in_layer(Layer::MetaPhysics))?;

    // S0–S2 目录：三段各读自己那一格的种子，互不读取，也不读 L0–L6 的任何产物。
    // 因此「改任一层种子只有那一层的目录变」是结构上成立的，且目录内容不会渗回七层。
    let catalog = CosmosCatalog::build(&recipe.layer_seeds)
        .map_err(|error| error.in_layer(Layer::MetaPhysics))?;

    Ok(WorldOutput {
        generator_version: version::CURRENT_GENERATOR_VERSION,
        seed: recipe.seed,
        name: recipe.name.clone(),
        dataset_version: pack.dataset_version(),
        meta_physics,
        celestial,
        geology,
        climate,
        biosphere,
        civilization,
        narrative,
        feedback,
        provenance,
        catalog,
    })
}

/// 把 L4 的答案写入 L1：主行星有生命当且仅当生物圈如此宣称。
///
/// 它之所以独立成函数（而不是 [`generate`] 里的三行），
/// 是因为这是把两层绑在一起的唯一规则，也因为它能
/// 在 L2..L6 仍是占位层时被直接测试。
///
/// # Errors
///
/// 当 L1 没有产出主行星时返回 [`GenError::Invariant`]。L1 总是产出
/// 至少 [`crate::layers::celestial::PLANET_COUNT_MIN`] 颗行星，因此实际中不会触发；
/// 把它作为错误而非静默跳过，是因为没有
/// 主行星的世界会破坏之后每一层。
pub fn backfill_life_exists(
    celestial: &mut crate::layers::celestial::CelestialSystem,
    biosphere: &crate::layers::biosphere::Biosphere,
) -> Result<(), GenError> {
    let has_life = biosphere.has_life();
    let planet = celestial.primary_planet_mut().ok_or(GenError::Invariant {
        layer: Layer::Celestial,
        rule: "a generated system always has a primary planet",
    })?;
    planet.life_exists = has_life;
    Ok(())
}

/// 从已完成的各层推导六条跨层耦合。
///
/// 集合与阈值来自旧的 `deriveCrossLayerFeedback`
/// （`VirtualWorldEngine.ts:98-141`）；边按 [`FeedbackKind::ALL`] 顺序产出，
/// 因此结果无需排序就是稳定的。`narrative_highlights` 保持为空，正如
/// 旧实现中一样。
///
/// [`FeedbackEdge::trigger`] 以该量自身单位携带观测到的上游量：一个
/// 电导率、一个比例、降雨毫米数、满足的布尔条件记为 `1.0`，
/// 或一个人口数。
#[must_use]
pub fn derive_cross_layer_feedback(
    meta: &meta::MetaPhysics,
    geology: &geology::Geology,
    climate: &climate::Climate,
    biosphere: &biosphere::Biosphere,
    civilization: &civilization::Civilization,
) -> CrossLayerFeedback {
    let mut edges = Vec::with_capacity(FeedbackKind::ALL.len());

    // L0 → L4：魔力精粹传导进生物圈。
    if meta.matter.has_magic_essence {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::PhysicsToBiology,
            trigger: meta.matter.mana_conductivity,
        });
    }

    // L2 → L3：高火山活动让气候变暖变干。
    if geology.volcanism_index() > Fixed::from_milli(600) {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::GeologyToClimate,
            trigger: geology.volcanism_index(),
        });
    }

    // L3 → L4：雨林强降雨驱动生物多样性。
    if let Some(zone) = climate.is_tropical_rainforest() {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::ClimateToBiology,
            trigger: zone.avg_precipitation_mm,
        });
    }

    // L4 → L5：有火或能使用工具的智慧物种建立文明。
    if let Some(sapient) = biosphere.first_sapient()
        && (sapient.fire_use || sapient.manipulators)
    {
        edges.push(FeedbackEdge {
            kind: FeedbackKind::BiologyToCivilization,
            trigger: Fixed::ONE,
        });
    }

    // L5 → L3 与 L5 → L2：工业化改变气候与地质。
    let industrial = civilization.population() > 1_000_000
        && civilization.has_technology(civilization::TechId::SteamPower);
    if industrial {
        let population = i64::try_from(civilization.population()).unwrap_or(i64::MAX);
        let trigger = Fixed::from_f64(population as f64).unwrap_or(Fixed::ZERO);
        edges.push(FeedbackEdge {
            kind: FeedbackKind::CivilizationToClimate,
            trigger,
        });
        edges.push(FeedbackEdge {
            kind: FeedbackKind::CivilizationToGeology,
            trigger,
        });
    }

    CrossLayerFeedback {
        edges,
        narrative_highlights: Vec::new(),
    }
}
