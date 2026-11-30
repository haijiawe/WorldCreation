//! L5（文明）与 L6（叙事）。
//!
//! [`world_gen::pipeline::generate`] 仍停在 L4 占位实现上，所以这里的测试几乎都
//! 直接用真实的 L0..L3 加一个**合成的** L4 [`Biosphere`] 来驱动
//! [`civilization::build`] / [`narrative::build`]。这是有意为之：L5 与 L6 必须能独立
//! 测试，而两个有意思的 L4 输入（“有智慧种”/“没有”）并不需要真实的生物圈模拟。
//! 唯一的端到端测试容忍 L4 占位并跳过，但对任何其它错误都会明确失败，因此 L4 一旦
//! 落地它就开始覆盖完整流水线。
//!
//! ## 本文件绕开的一处内容不一致
//!
//! `assets/content/templates/world.json` 为 `ice_world`、`desert_world`、`ocean_world`、
//! `dying_earth`、`binary_star` 和 `custom` 都写了 `civilization_expected: false`，
//! 尽管它们全都设置了 `allow_sapient: true`。按 L5 的判据
//! （有智慧种 ∧ `civilization_expected`），这些原型有智慧种却没有社会，因此它们的
//! [`Civilization::population`] 为 `0`。于是那条被要求的
//! “生命丰富胜过严酷、两者都有智慧种”的对比，改用一个**打过补丁**的 `ice_world`
//! 模板来做，其唯一改动就是 `preset.civilization_expected = true`；该原型的气候偏向
//! ——也就是被测之物——保持不动。详见报告中的同一说明。

mod common;

use std::collections::BTreeSet;

use common::{encode, recipe};
use world_content::{ArchetypeTemplate, ContentPack};
use world_gen::config::Determinism;
use world_gen::layers::biosphere::{Biosphere, SapientTraits};
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::civilization::{
    self, Civilization, DEFAULT_DISCOVERED_COUNT, Society, TECH_TABLE, TechId, Technology,
};
use world_gen::layers::climate::{self, Climate};
use world_gen::layers::geology::{self, Geology};
use world_gen::layers::meta::MetaPhysics;
use world_gen::layers::narrative::{self, Narrative};
use world_gen::{
    Archetype, GenError, Layer, ResolvedContent, ResolvedRecipe, WorldGenInput, WorldRecipe,
};

/// 任何一个原型能到的人口上限（R9 重标）。
///
/// `BASE_CARRYING_CAPACITY` 是 1:1 地球尺度的 3.5e9，乘满宜居度（1.0）、丰富度（2.5）
/// 与四个智慧种（4.0）得 3.5e10；上界取 1e11，仍然只是抓算术爆炸，不钉任何调过的值。
const POPULATION_SANITY_CEILING: u64 = 100_000_000_000;

/// L0..L5，放在一起，好让测试把同一个世界交给 L6。
struct L5World {
    meta: MetaPhysics,
    celestial: CelestialSystem,
    geology: Geology,
    climate: Climate,
    civilization: Civilization,
}

fn embedded() -> &'static ContentPack {
    ContentPack::embedded().expect("the embedded content pack parses")
}

fn resolve<'a>(pack: &'a ContentPack, archetype: Archetype) -> ResolvedContent<'a> {
    ResolvedContent::resolve(pack, archetype).expect("every Archetype has a template")
}

/// 克隆一个原型模板，好让测试对它打补丁。
fn template(pack: &ContentPack, archetype: Archetype) -> ArchetypeTemplate {
    pack.archetype(archetype.as_str())
        .expect("every Archetype has a template")
        .clone()
}

/// 围绕一个打过补丁的模板重建 [`ResolvedContent`]。
fn content_for<'a>(
    pack: &'a ContentPack,
    archetype_template: &'a ArchetypeTemplate,
    archetype: Archetype,
) -> ResolvedContent<'a> {
    ResolvedContent {
        archetype: archetype_template,
        archetype_id: archetype,
        biosphere: pack.biosphere_rules(),
        naming: pack.naming_rules(),
        species: pack.species_templates(),
        patterns: pack.patterns(),
        syllables: pack.syllables(),
    }
}

/// 一个合成的 L4：共 `species_count` 个物种，其中前 `sapient_count` 个为智慧种且会使用火。
///
/// 写成 `..Biosphere::default()` 再加一次字段写入，而不是完整的字面量，这样 L4 负责人
/// 新增的第四个字段就不会弄坏本文件。
fn biosphere_with(species_count: u32, sapient_count: usize) -> Biosphere {
    let sapients = (0..sapient_count)
        .map(|index| SapientTraits {
            common_name: format!("test-people-{index}"),
            fire_use: true,
            ..SapientTraits::default()
        })
        .collect();

    let mut biosphere = Biosphere {
        species_count,
        ..Biosphere::default()
    };
    biosphere.sapient_species = sapients;
    biosphere
}

/// 一个合成的 L4，其智慧种无法对世界施加行动（没有火、没有手）。
fn helpless_biosphere(species_count: u32) -> Biosphere {
    let mut biosphere = Biosphere {
        species_count,
        ..Biosphere::default()
    };
    biosphere.sapient_species = vec![SapientTraits {
        common_name: "test-observers".to_owned(),
        ..SapientTraits::default()
    }];
    biosphere
}

/// 生成的名字必须落在内容包的全局字符长度界限之内，并且只使用校验过的字符集；
/// 空名字会触犯下界，所以这项检查已涵盖单纯的“非空”判断。
fn assert_name_bounds(content: &ResolvedContent<'_>, name: &str, context: &str) {
    let bounds = content.naming.global_bounds;
    let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
    assert!(
        chars >= bounds.min_chars && chars <= bounds.max_chars,
        "{context}: `{name}` has {chars} characters, outside [{}, {}]",
        bounds.min_chars,
        bounds.max_chars
    );
    assert!(
        name.chars().all(|character| character.is_ascii_alphabetic()
            || character == '-'
            || character == '\''),
        "{context}: `{name}` uses characters outside the name charset"
    );
}

/// 运行 L0 → L5。
fn l5_world(
    resolved: &ResolvedRecipe,
    content: &ResolvedContent<'_>,
    biosphere: &Biosphere,
) -> L5World {
    let meta = MetaPhysics::build(resolved).expect("L0");
    let celestial = CelestialSystem::build(resolved, &meta).expect("L1");
    let geology = geology::build(resolved, &meta, &celestial).expect("L2");
    let climate = climate::build(resolved, &meta, &celestial, &geology, content).expect("L3");
    let civilization = civilization::build(
        resolved, &meta, &celestial, &geology, &climate, biosphere, content,
    )
    .expect("L5");
    L5World {
        meta,
        celestial,
        geology,
        climate,
        civilization,
    }
}

/// 在已建好的 L5 世界上运行 L6。
fn narrative_of(world: &L5World, resolved: &ResolvedRecipe, biosphere: &Biosphere) -> Narrative {
    narrative::build(
        resolved,
        &world.meta,
        &world.celestial,
        &world.geology,
        &world.climate,
        biosphere,
        &world.civilization,
    )
    .expect("L6")
}

/// 取一个必定有社会的世界的那个社会，失败时给出可读信息。
fn society_of(world: &L5World, expected: bool) -> &Society {
    match (&world.civilization.society, expected) {
        (Some(society), true) => society,
        (None, false) => panic!("this test only asks for worlds that have a society"),
        (Some(society), false) => {
            panic!(
                "expected no society, got one with {} people",
                society.population
            )
        }
        (None, true) => panic!("expected a society, got none"),
    }
}

#[test]
fn realistic_earth_has_a_society() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    assert!(
        content.archetype.preset.civilization_expected,
        "realistic_earth is the archetype the preset marks as a civilisation"
    );

    let biosphere = biosphere_with(12, 1);
    let mut populations = Vec::new();

    for raw_seed in [1_u64, 7, 42, 1234] {
        let resolved = recipe(Archetype::RealisticEarth, raw_seed);
        let world = l5_world(&resolved, &content, &biosphere);

        let society = society_of(&world, true);
        assert!(
            society.population > 0,
            "seed {raw_seed}: a society cannot have zero people"
        );
        assert!(
            society.population <= POPULATION_SANITY_CEILING,
            "seed {raw_seed}: implausible population {}",
            society.population
        );
        assert_name_bounds(
            &content,
            &society.name,
            &format!("seed {raw_seed}: the society name"),
        );
        assert_eq!(
            world.civilization.population(),
            society.population,
            "population() must agree with the society it exposes"
        );
        populations.push(society.population);
    }

    // 温带、生物丰富的世界必须过工业化阈值（`derive_cross_layer_feedback` 读的那个数），
    // 这正是这条公式存在的理由。R9 把承载量抬到 1:1 尺度之后这个方向只会更松，不会更紧。
    for population in populations {
        assert!(
            population > 1_000_000,
            "realistic_earth only supports {population} people, below the L5→L3/L2 threshold"
        );
    }
}

#[test]
fn culture_needs_a_mind() {
    // 同原型、同配方：只有 L4 不同。光有宜居性不能凭空造出社会——一个只有动植物
    // 的世界没有政体。
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 3);

    let lifeless_minds = l5_world(&resolved, &content, &biosphere_with(12, 0));
    assert!(
        lifeless_minds.civilization.society.is_none(),
        "a biosphere with no sapient produced a society"
    );
    assert_eq!(lifeless_minds.civilization.population(), 0);

    let with_minds = l5_world(&resolved, &content, &biosphere_with(12, 1));
    let society = society_of(&with_minds, true);
    assert!(
        society.population > 0,
        "adding one sapient species produced a society with no people"
    );
}

#[test]
fn binary_star_has_sapients_but_no_society() {
    let pack = embedded();
    let content = resolve(pack, Archetype::BinaryStar);
    assert!(
        !content.archetype.preset.civilization_expected,
        "binary_star is the archetype the preset explicitly excludes"
    );

    let biosphere = biosphere_with(10, 2);
    let resolved = recipe(Archetype::BinaryStar, 5);
    let world = l5_world(&resolved, &content, &biosphere);

    assert!(
        world.civilization.society.is_none(),
        "binary_star has sapients but expects no civilisation, yet produced a society"
    );
    assert_eq!(
        world.civilization.population(),
        0,
        "a world with no society reports zero people"
    );

    let narrative = narrative_of(&world, &resolved, &biosphere);
    assert_eq!(
        narrative.event_count, 0,
        "a world with no society has no recorded historical beats"
    );
    // binary_star 自带 `fate_anchors_count: 0` 且是统计因果，所以命运锚规则因两个独立
    // 原因都给出零。
    assert_eq!(resolved.fate_anchors_count, 0);
    assert_eq!(narrative.fate_anchor_count, 0);

    // 为*技术*这一半做反空转：同一个世界仍会发现其配方要求的技术。L6 的零是关于社会
    // 的，而不是关于 L5 的。
    assert_eq!(
        world.civilization.technology.max_level as usize,
        world.civilization.technology.discovered.len()
    );
    // 默认技术等级恰好是随包阶梯的前五级：空列表或顺序不同的列表会破坏前缀约定。
    assert_eq!(
        world.civilization.technology.discovered,
        TECH_TABLE[..DEFAULT_DISCOVERED_COUNT].to_vec(),
        "the default tech level discovers the first {DEFAULT_DISCOVERED_COUNT} \
         technologies, in order"
    );
    assert_eq!(
        world.civilization.technology.max_level,
        u16::try_from(DEFAULT_DISCOVERED_COUNT).expect("five fits in u16"),
        "the max level is the last discovered rung"
    );
}

#[test]
fn technology_is_a_prefix_ladder() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let mut previous_count = 0_usize;

    // 0.0 .. 10.0，以十分之一为步长：足以走遍阶梯上的每个阈值。
    for tenths in 0_u32..=100 {
        let mut resolved = recipe(Archetype::RealisticEarth, 11);
        resolved.tech_level = f64::from(tenths) / 10.0;

        let technology = civilization::build(
            &resolved,
            &MetaPhysics::build(&resolved).expect("L0"),
            &CelestialSystem::build(&resolved, &MetaPhysics::build(&resolved).expect("L0"))
                .expect("L1"),
            &Geology::default(),
            &Climate::default(),
            &biosphere,
            &content,
        )
        .expect("L5")
        .technology;

        let level = f64::from(tenths) / 10.0;
        // 第 k 项在整级 k + 1 处解锁，所以数量是等级的向下取整，并以阶梯长度为上限。
        let expected = usize::try_from(tenths / 10)
            .unwrap_or(usize::MAX)
            .min(TECH_TABLE.len());

        assert_eq!(
            technology.discovered,
            TECH_TABLE[..expected],
            "tech_level {level} discovered the wrong prefix"
        );
        assert_eq!(
            technology.max_level as usize,
            technology.discovered.len(),
            "max_level must be the number of discovered technologies"
        );
        assert!(
            technology.discovered.len() >= previous_count,
            "tech_level {level} discovered fewer technologies than a lower level"
        );
        previous_count = technology.discovered.len();
    }

    assert_eq!(
        previous_count,
        TECH_TABLE.len(),
        "the sweep must reach the top of the ladder"
    );
}

#[test]
fn default_tech_level_discovers_steam_but_not_electricity() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let resolved = recipe(Archetype::RealisticEarth, 11);
    assert_eq!(resolved.tech_level, 5.0, "the recipe default is 5.0");

    let world = l5_world(&resolved, &content, &biosphere);
    let technology = &world.civilization.technology;

    assert_eq!(
        technology.max_level, 5,
        "the default level discovers five technologies"
    );
    assert!(
        world.civilization.has_technology(TechId::SteamPower),
        "the L5→L3/L2 feedback requires steam power at the default level"
    );
    assert!(
        !world.civilization.has_technology(TechId::Electricity),
        "electricity must stay undiscovered at the default level"
    );
    assert_eq!(
        technology.discovered.last().copied(),
        Some(TechId::SteamPower),
        "the prefix must end exactly at steam power"
    );
}

#[test]
fn tech_level_outside_the_representable_range_is_refused() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let meta_recipe = recipe(Archetype::RealisticEarth, 13);
    let meta = MetaPhysics::build(&meta_recipe).expect("L0");
    let celestial = CelestialSystem::build(&meta_recipe, &meta).expect("L1");
    let geology = geology::build(&meta_recipe, &meta, &celestial).expect("L2");
    let climate = climate::build(&meta_recipe, &meta, &celestial, &geology, &content).expect("L3");

    // NaN / ±∞ 根本无法量化。
    for impossible in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut resolved = recipe(Archetype::RealisticEarth, 13);
        resolved.tech_level = impossible;
        let error = civilization::build(
            &resolved, &meta, &celestial, &geology, &climate, &biosphere, &content,
        )
        .expect_err("a non-finite tech_level must be refused");
        let GenError::LayerFailed { layer, source } = error else {
            panic!("expected a layer failure for tech_level {impossible}, got {error:?}");
        };
        assert_eq!(layer, Layer::Civilization);
        assert!(
            matches!(*source, GenError::Quantise { .. }),
            "a non-finite tech_level must be refused as unquantisable, got {source:?}"
        );
    }

    // 可表示但超出契约范围：这是一个不一致的配方，而不是一个严酷的世界。这条路径
    // 已经标明了所在层，所以不再重新包装。
    for out_of_range in [-0.5_f64, 10.5] {
        let mut resolved = recipe(Archetype::RealisticEarth, 13);
        resolved.tech_level = out_of_range;
        let error = civilization::build(
            &resolved, &meta, &celestial, &geology, &climate, &biosphere, &content,
        )
        .expect_err("a tech_level outside TECH_LEVEL_RANGE must be refused");
        assert!(
            matches!(
                error,
                GenError::Invariant {
                    layer: Layer::Civilization,
                    ..
                }
            ),
            "an out-of-range tech_level is an invariant violation, got {error:?}"
        );
    }
}

#[test]
fn fate_anchors_require_fate_anchored_causality() {
    let pack = embedded();
    let biosphere = biosphere_with(9, 1);

    for archetype in [
        Archetype::HighFantasy,
        Archetype::LowFantasy,
        Archetype::DyingEarth,
    ] {
        let content = resolve(pack, archetype);
        let resolved = recipe(archetype, 21);
        assert!(
            resolved.fate_anchors_count > 0,
            "{} is supposed to be fate-anchored at the recipe level",
            archetype.as_str()
        );

        let world = l5_world(&resolved, &content, &biosphere);
        assert_eq!(
            world.meta.causality.determinism,
            Determinism::FateAnchored,
            "{} must be fate-anchored at the L0 level too",
            archetype.as_str()
        );
        assert!(
            world.meta.causality.fate_anchors,
            "{} must place anchors at the L0 level",
            archetype.as_str()
        );

        let narrative = narrative_of(&world, &resolved, &biosphere);
        assert_eq!(
            narrative.fate_anchor_count,
            resolved.fate_anchors_count,
            "{} did not carry its fate-anchor budget through L6",
            archetype.as_str()
        );
    }

    // 那个统计决定论的原型一个也没有，尽管 L5 从中推导出了一个完全正常的社会。
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 21);
    assert_eq!(resolved.fate_anchors_count, 0);
    let world = l5_world(&resolved, &content, &biosphere);
    assert_eq!(
        world.meta.causality.determinism,
        Determinism::Statistical,
        "realistic_earth must not be fate-anchored"
    );
    let society = society_of(&world, true);
    assert!(
        society.population > 0,
        "a statistical world still supports a society with people"
    );
    assert_eq!(
        narrative_of(&world, &resolved, &biosphere).fate_anchor_count,
        0
    );
}

#[test]
fn fate_anchors_ignore_a_statistical_world_that_asks_for_them() {
    // 守护 `determinism == FateAnchored` 这一合取项：配方可以被赋予非零的
    // `fate_anchors_count`（该字段是公开的），而统计因果的世界仍必须产出零锚。
    // 去掉这道守卫，本测试就会在一个统计世界上以 9 个锚失败。
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(9, 1);

    let mut resolved = recipe(Archetype::RealisticEarth, 22);
    resolved.fate_anchors_count = 9;
    let world = l5_world(&resolved, &content, &biosphere);
    assert_eq!(world.meta.causality.determinism, Determinism::Statistical);

    assert_eq!(
        narrative_of(&world, &resolved, &biosphere).fate_anchor_count,
        0,
        "a statistically-determined world minted fate anchors"
    );
}

#[test]
fn society_names_are_ascii_and_reproducible() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(12, 1);
    let mut seen = BTreeSet::new();

    for raw_seed in [1_u64, 2, 3, 99, 424242] {
        let resolved = recipe(Archetype::RealisticEarth, raw_seed);
        let first = l5_world(&resolved, &content, &biosphere);
        let second = l5_world(&resolved, &content, &biosphere);

        let first_name = &society_of(&first, true).name;
        let second_name = &society_of(&second, true).name;

        assert_eq!(
            first_name, second_name,
            "seed {raw_seed}: the same seed produced two different society names"
        );
        assert!(
            first_name.is_ascii(),
            "seed {raw_seed}: society name {first_name:?} is not ASCII"
        );
        assert!(
            first_name
                .chars()
                .all(|character| character.is_ascii_alphanumeric()
                    || matches!(character, ' ' | '-' | '\'')),
            "seed {raw_seed}: society name {first_name:?} uses characters the naming rules forbid"
        );
        seen.insert(first_name.clone());
    }

    assert!(
        seen.len() >= 2,
        "five seeds produced one society name ({seen:?}); the name is not seed-dependent"
    );
}

#[test]
fn recipe_override_wins_the_society_name() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(12, 1);

    let mut overridden = recipe(Archetype::RealisticEarth, 17);
    overridden.civilization_name = Some("Sigil of the Long Dawn".to_owned());

    let first = l5_world(&overridden, &content, &biosphere);
    let second = l5_world(&overridden, &content, &biosphere);
    assert_eq!(
        society_of(&first, true).name,
        "Sigil of the Long Dawn",
        "the recipe override did not become the society name"
    );
    assert_eq!(
        encode(&first.civilization),
        encode(&second.civilization),
        "the override path is not reproducible"
    );

    // 反空转：同一 seed 不加覆盖会抽到不同的名字，所以上面的断言确实是在检验覆盖，
    // 而不是在检验一个常量。
    let generated = l5_world(&recipe(Archetype::RealisticEarth, 17), &content, &biosphere);
    assert_ne!(
        society_of(&generated, true).name,
        "Sigil of the Long Dawn",
        "the generated name happened to equal the override"
    );

    // 首尾空白不属于名字；存下来的是裁剪后的文本。
    let mut padded = recipe(Archetype::RealisticEarth, 17);
    padded.civilization_name = Some("  \tSigil of the Long Dawn \r\n".to_owned());
    assert_eq!(
        society_of(&l5_world(&padded, &content, &biosphere), true).name,
        "Sigil of the Long Dawn",
        "the override was not trimmed before use"
    );
}

#[test]
fn blank_override_falls_back_to_the_generated_name() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(12, 1);

    let generated = l5_world(&recipe(Archetype::RealisticEarth, 23), &content, &biosphere);
    let expected = society_of(&generated, true).name.clone();

    // 空覆盖表示“未设置”，而不是“一个无名的民族”：配方校验本就拒绝空白名字，所以
    // 空名字只能从手工构造的 `ResolvedRecipe` 走到这里，回退比报错更友好。
    for blank in ["", " ", "\t", " \n\r\t "] {
        let mut resolved = recipe(Archetype::RealisticEarth, 23);
        resolved.civilization_name = Some(blank.to_owned());
        let world = l5_world(&resolved, &content, &biosphere);
        assert_eq!(
            society_of(&world, true).name,
            expected,
            "a blank override ({blank:?}) changed the name instead of falling back"
        );
    }
}

#[test]
fn overlong_override_is_refused() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let biosphere = biosphere_with(8, 1);
    let base = recipe(Archetype::RealisticEarth, 29);
    let meta = MetaPhysics::build(&base).expect("L0");
    let celestial = CelestialSystem::build(&base, &meta).expect("L1");
    let geology = geology::build(&base, &meta, &celestial).expect("L2");
    let climate = climate::build(&base, &meta, &celestial, &geology, &content).expect("L3");

    let mut resolved = base;
    resolved.civilization_name = Some("a".repeat(world_gen::config::MAX_NAME_BYTES + 1));
    let error = civilization::build(
        &resolved, &meta, &celestial, &geology, &climate, &biosphere, &content,
    )
    .expect_err("an oversized civilization_name must be refused");
    assert!(
        matches!(
            error,
            GenError::Invariant {
                layer: Layer::Civilization,
                ..
            }
        ),
        "an oversized override is an invariant violation, got {error:?}"
    );

    // 恰好等于上限会被接受：这个界限是闭区间，与 `WorldRecipe` 中一致。
    let mut at_limit = recipe(Archetype::RealisticEarth, 29);
    at_limit.civilization_name = Some("b".repeat(world_gen::config::MAX_NAME_BYTES));
    let accepted = civilization::build(
        &at_limit, &meta, &celestial, &geology, &climate, &biosphere, &content,
    )
    .expect("a name of exactly MAX_NAME_BYTES must be accepted");
    assert_eq!(
        accepted.society.expect("a society").name.len(),
        world_gen::config::MAX_NAME_BYTES
    );
}

#[test]
fn pre_civilisational_archetypes_have_sapients_but_no_society() {
    // 内容包有意为这五个原型设置 `civilization_expected: false`：它们处于前文明状态
    // ——心智已存在，但尚无有组织的社会。这里钉住 L5 判据所依赖的这一区分，
    // 使“没有社会”永远不会与“没有智慧种”混淆。
    let pack = embedded();
    let biosphere = biosphere_with(12, 2);
    assert_eq!(
        biosphere.sapient_species.len(),
        2,
        "the fixture must contain two sapients, otherwise this test proves nothing"
    );
    assert!(
        biosphere.first_sapient().is_some(),
        "the fixture must contain a sapient, otherwise this test proves nothing"
    );

    for archetype in [
        Archetype::BinaryStar,
        Archetype::DesertWorld,
        Archetype::DyingEarth,
        Archetype::IceWorld,
        Archetype::OceanWorld,
    ] {
        let content = resolve(pack, archetype);
        assert!(
            !content.archetype.preset.civilization_expected,
            "{} is supposed to ship civilization_expected: false",
            archetype.as_str()
        );

        let world = l5_world(&recipe(archetype, 5), &content, &biosphere);
        assert!(
            world.civilization.society.is_none(),
            "{} has sapients but expects no civilisation, yet a society was built",
            archetype.as_str()
        );
        assert_eq!(
            world.civilization.population(),
            0,
            "{} has no society, so it cannot have people",
            archetype.as_str()
        );
        assert_eq!(
            narrative_of(&world, &recipe(archetype, 5), &biosphere).event_count,
            0,
            "{} has no society, so L6 must record no beats",
            archetype.as_str()
        );
    }
}

#[test]
fn population_is_larger_on_a_life_rich_world() {
    // `ice_world` 有意自带 `civilization_expected: false`：它处于前文明状态，有智慧种
    // 但没有有组织的社会，按定义这样的世界人口为 0。本测试针对的是*承载量*公式，
    // 所以把严酷一侧的预设标志打开，好让社会能存在；除此之外不做任何补丁，尤其人口
    // 公式所读的气候偏向就是内容包自带的那一份。前文明原型本身由
    // `pre_civilisational_archetypes_have_sapients_but_no_society` 单独钉住。
    let pack = embedded();
    let jungle_content = resolve(pack, Archetype::JungleWorld);
    let mut ice_template = template(pack, Archetype::IceWorld);
    ice_template.preset.civilization_expected = true;
    let ice_content = content_for(pack, &ice_template, Archetype::IceWorld);

    let biosphere = biosphere_with(12, 1);
    let mut jungle_total = 0_u128;
    let mut ice_total = 0_u128;

    for raw_seed in 1..=40_u64 {
        let jungle_recipe = recipe(Archetype::JungleWorld, raw_seed);
        let ice_recipe = recipe(Archetype::IceWorld, raw_seed);

        let jungle = l5_world(&jungle_recipe, &jungle_content, &biosphere);
        let ice = l5_world(&ice_recipe, &ice_content, &biosphere);

        let jungle_society = society_of(&jungle, true);
        let ice_society = society_of(&ice, true);
        let jungle_population = jungle_society.population;
        let ice_population = ice_society.population;
        jungle_total += u128::from(jungle_population);
        ice_total += u128::from(ice_population);

        assert!(
            jungle_population > ice_population,
            "seed {raw_seed}: jungle_world supports {jungle_population} people but ice_world {ice_population}"
        );
    }

    assert!(
        jungle_total > ice_total,
        "the life-rich archetype is not larger on average"
    );
}

#[test]
fn more_species_means_more_people() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 31);

    let barren_food_web = l5_world(&resolved, &content, &biosphere_with(1, 1))
        .civilization
        .population();
    let rich_food_web = l5_world(&resolved, &content, &biosphere_with(30, 1))
        .civilization
        .population();
    assert!(
        rich_food_web > barren_food_web,
        "a 30-species food web ({rich_food_web}) is not richer than a 1-species one ({barren_food_web})"
    );

    let one_people = l5_world(&resolved, &content, &biosphere_with(12, 1))
        .civilization
        .population();
    let several_peoples = l5_world(&resolved, &content, &biosphere_with(12, 4))
        .civilization
        .population();
    assert!(
        several_peoples > one_people,
        "four sapient species ({several_peoples}) do not out-populate one ({one_people})"
    );
}

#[test]
fn narrative_counts_grow_with_capability() {
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 37);

    let with_hands = biosphere_with(12, 1);
    let without_hands = helpless_biosphere(12);

    let capable = l5_world(&resolved, &content, &with_hands);
    let passive = l5_world(&resolved, &content, &without_hands);
    // 两个世界只在智慧种能否行动上不同，所以 L4→L5 的反馈节拍是计数上唯一的差异。
    assert_eq!(
        narrative_of(&capable, &resolved, &with_hands).event_count,
        narrative_of(&passive, &resolved, &without_hands).event_count + 1,
        "the L4→L5 mind beat is missing or double-counted"
    );

    // 更多技术必须意味着更多节拍：它是公式中最直接的文明驱动因素。
    let mut industrial = recipe(Archetype::RealisticEarth, 37);
    industrial.tech_level = 9.0;
    let industrial_world = l5_world(&industrial, &content, &with_hands);
    assert!(
        narrative_of(&industrial_world, &industrial, &with_hands).event_count
            > narrative_of(&capable, &resolved, &with_hands).event_count,
        "raising tech_level did not add any historical beats"
    );
}

#[test]
fn society_with_zero_population_is_refused() {
    // L5 保证至少有一名成员，所以这只能来自手工构造的值——但 L6 绝不能默默叙述一个
    // 无人的政体。
    let pack = embedded();
    let content = resolve(pack, Archetype::RealisticEarth);
    let resolved = recipe(Archetype::RealisticEarth, 41);
    let biosphere = biosphere_with(12, 1);
    let world = l5_world(&resolved, &content, &biosphere);

    let empty_society = Civilization {
        society: Some(Society {
            population: 0,
            name: "nobody".to_owned(),
        }),
        technology: Technology::default(),
    };

    let error = narrative::build(
        &resolved,
        &world.meta,
        &world.celestial,
        &world.geology,
        &world.climate,
        &biosphere,
        &empty_society,
    )
    .expect_err("a zero-population society must be refused");

    assert!(
        matches!(
            error,
            GenError::Invariant {
                layer: Layer::Narrative,
                ..
            }
        ),
        "expected an L6 invariant, got {error:?}"
    );
}

#[test]
fn determinism_two_runs_are_byte_identical() {
    let pack = embedded();
    let biosphere = biosphere_with(12, 1);
    let mut distinct_societies = 0_usize;

    for archetype in Archetype::ALL {
        let content = resolve(pack, archetype);
        let resolved = recipe(archetype, 77);

        let first = l5_world(&resolved, &content, &biosphere);
        let second = l5_world(&resolved, &content, &biosphere);

        assert_eq!(
            encode(&first.civilization),
            encode(&second.civilization),
            "{}: L5 is not reproducible",
            archetype.as_str()
        );
        assert_eq!(
            encode(&narrative_of(&first, &resolved, &biosphere)),
            encode(&narrative_of(&second, &resolved, &biosphere)),
            "{}: L6 is not reproducible",
            archetype.as_str()
        );

        if first.civilization.society.is_some() {
            distinct_societies += 1;
        }
    }

    // 反空转：编码必须依赖该 seed 抽到的名字，否则上面的比较可能在一个常量输出上
    // 通过。
    let content = resolve(pack, Archetype::RealisticEarth);
    let low = l5_world(
        &recipe(Archetype::RealisticEarth, 1000),
        &content,
        &biosphere,
    );
    let high = l5_world(
        &recipe(Archetype::RealisticEarth, 1001),
        &content,
        &biosphere,
    );
    assert_ne!(
        encode(&low.civilization),
        encode(&high.civilization),
        "two seeds produced byte-identical civilisations"
    );

    assert!(
        distinct_societies > 0,
        "no archetype in the sweep produced a society at all"
    );
}

#[test]
fn hundred_seeds_and_eleven_archetypes_stay_sane() {
    let pack = embedded();
    let biosphere = biosphere_with(11, 2);
    let mut with_society = 0_usize;
    let mut without_society = 0_usize;
    let mut max_population = 0_u64;
    let mut populations: BTreeSet<u64> = BTreeSet::new();
    let mut event_counts: BTreeSet<u32> = BTreeSet::new();

    for raw_seed in 1..=100_u64 {
        for archetype in Archetype::ALL {
            let content = resolve(pack, archetype);
            let resolved = recipe(archetype, raw_seed);
            let world = l5_world(&resolved, &content, &biosphere);
            let narrative = narrative_of(&world, &resolved, &biosphere);

            let civilization = &world.civilization;
            assert_eq!(
                civilization.technology.max_level as usize,
                civilization.technology.discovered.len(),
                "{} seed {raw_seed}: max_level disagrees with discovered",
                archetype.as_str()
            );
            assert!(
                civilization.technology.max_level as usize <= TECH_TABLE.len(),
                "{} seed {raw_seed}: discovered more technologies than the ladder holds",
                archetype.as_str()
            );
            assert!(
                narrative.fate_anchor_count <= resolved.fate_anchors_count,
                "{} seed {raw_seed}: L6 minted more fate anchors than the recipe allows",
                archetype.as_str()
            );

            match &civilization.society {
                Some(society) => {
                    with_society += 1;
                    max_population = max_population.max(society.population);
                    populations.insert(society.population);
                    event_counts.insert(narrative.event_count);
                    assert!(
                        society.population > 0 && society.population <= POPULATION_SANITY_CEILING,
                        "{} seed {raw_seed}: implausible population {}",
                        archetype.as_str(),
                        society.population
                    );
                    assert_name_bounds(
                        &content,
                        &society.name,
                        &format!("{} seed {raw_seed}: society name", archetype.as_str()),
                    );
                    assert!(
                        narrative.event_count > 0,
                        "{} seed {raw_seed}: a society recorded no historical beats",
                        archetype.as_str()
                    );
                }
                None => {
                    without_society += 1;
                    assert_eq!(
                        civilization.population(),
                        0,
                        "{} seed {raw_seed}: no society but a non-zero population",
                        archetype.as_str()
                    );
                    assert_eq!(
                        narrative.event_count,
                        0,
                        "{} seed {raw_seed}: no society but recorded beats",
                        archetype.as_str()
                    );
                }
            }
        }
    }

    assert_eq!(
        with_society + without_society,
        100 * Archetype::ALL.len(),
        "the sweep must visit every (seed, archetype) pair exactly once"
    );
    // 两个分支都必须被走到，否则上面的 match 就是半空转的。
    assert!(with_society > 0, "no world in the sweep had a society");
    assert!(
        without_society > 0,
        "every world in the sweep had a society; the None branch is untested"
    );
    assert!(
        max_population > 1_000_000,
        "no world in the sweep cleared the industrialisation threshold"
    );
    // 要看分布，而不只是合理性。若人口与事件计数公式对全部 1100 个 (seed, 原型) 组合
    // 都塌缩成一个常量，上面每条断言仍会通过——`population > 0` 与 `event_count > 0`
    // 只是形状检查，不是分布检查。一个不再读取其输入的公式，正是 golden 文件抓不到的
    // 那种静默回归（golden 只比较三个 seed），所以这里给多样性钉一个下限。
    //
    // 阈值是实测的，不是猜的。在随包内容上，这一轮扫掠产出 600 个社会，覆盖 247 个
    // 不同人口值与 7 个不同事件计数，跨度 2,236,800 .. 7,084,800（3.17 倍）。下面的
    // 下限远低于这些数字，使有意的调参改动不会触发它们，而塌缩成一两个值仍会触发。
    assert!(
        populations.len() >= 100,
        "the sweep produced only {} distinct population(s) across {} societies; \
         a formula that ignores its inputs would look like this",
        populations.len(),
        with_society
    );
    assert!(
        event_counts.len() >= 5,
        "the sweep produced only {} distinct event count(s) across {} societies; \
         L6's beats are supposed to vary with population, tech and zone count",
        event_counts.len(),
        with_society
    );
    let min_population = populations.iter().next().copied().unwrap_or(0);
    assert!(
        min_population.saturating_mul(2) < max_population,
        "population span is {min_population}..{max_population}, under 2x; the \\
         habitability/richness inputs are barely moving the result"
    );
}

#[test]
fn civilization_guard_is_load_bearing() {
    // 必须三者一致社会才会存在的三个信号。若从判据中去掉 `civilization_expected`
    // 这一合取项，本测试就会失败。
    let pack = embedded();
    let biosphere = biosphere_with(12, 1);

    let mut suppressed = template(pack, Archetype::RealisticEarth);
    suppressed.preset.civilization_expected = false;
    let suppressed_content = content_for(pack, &suppressed, Archetype::RealisticEarth);

    let mut allowed = template(pack, Archetype::IceWorld);
    allowed.preset.civilization_expected = true;
    let allowed_content = content_for(pack, &allowed, Archetype::IceWorld);

    let realistic = recipe(Archetype::RealisticEarth, 51);
    let ice = recipe(Archetype::IceWorld, 51);

    assert!(
        l5_world(&realistic, &suppressed_content, &biosphere)
            .civilization
            .society
            .is_none(),
        "an archetype that does not expect a civilisation produced one"
    );
    let allowed_world = l5_world(&ice, &allowed_content, &biosphere);
    let allowed_society = society_of(&allowed_world, true);
    assert!(
        allowed_society.population > 0,
        "an archetype that does expect a civilisation produced an empty one"
    );

    // 再看配方一侧：一个禁止智慧种的世界，即使 L4 交给它智慧种、原型也期望有文明，
    // 也得不到社会。
    let mut no_sapients = recipe(Archetype::RealisticEarth, 51);
    no_sapients.allow_sapient = false;
    let content = resolve(pack, Archetype::RealisticEarth);
    assert!(
        l5_world(&no_sapients, &content, &biosphere)
            .civilization
            .society
            .is_none(),
        "a recipe with allow_sapient = false produced a society"
    );
}

#[test]
fn end_to_end_pipeline_reaches_l5_and_l6() {
    // 当 L4 还是占位实现时，本测试只容忍那一个错误、别的都不容忍；如今 L4 已能构建，
    // 下面 `Ok` 分支承载了真正的断言。容忍分支保留下来，这样若日后有改动在 L5 上游
    // 重新引入占位，测试仍会给出一个有意义的跳过。
    let mut request = WorldRecipe::new(common::seed(9));
    request.archetype = Archetype::RealisticEarth;

    let first = world_gen::generate(&WorldGenInput::new(request.clone()));
    let second = world_gen::generate(&WorldGenInput::new(request));

    match (first, second) {
        (Ok(first), Ok(second)) => {
            // 规则 8：整个装配好的世界（不只是 L5/L6）在同一配方与 seed 下必须序列化
            // 成相同的字节。
            assert_eq!(
                encode(&first),
                encode(&second),
                "two identical requests produced different worlds"
            );

            let has_society = first.civilization.society.is_some();
            // RealisticEarth 期望有文明，所以从 L4 出来的智慧种必须在这里变成社会
            // ——该判据是一种推导，而不是一个默认值。
            assert_eq!(
                has_society,
                first.biosphere.first_sapient().is_some(),
                "L5 disagrees with L4 about whether the world has a people"
            );
            assert_eq!(
                first.narrative.event_count == 0,
                !has_society,
                "L6 recorded beats for a world without a society, or none for one with a society"
            );
            assert_eq!(
                first.civilization.population() > 0,
                has_society,
                "population and society disagree in the assembled output"
            );
        }
        (
            Err(GenError::NotImplemented {
                layer: Layer::Biosphere,
            }),
            _,
        )
        | (
            _,
            Err(GenError::NotImplemented {
                layer: Layer::Biosphere,
            }),
        ) => {
            // 在 L4 不再是占位实现之前一直容忍。
        }
        (Err(other), _) | (_, Err(other)) => {
            panic!("the pipeline failed below L5 with {other:?}");
        }
    }
}
