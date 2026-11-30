//! L4（生物圈）：资格判定、逐区数量、全局物种上限、智慧物种门控，
//! 以及派生的智慧物种特质与确定性。
//!
//! [`world_gen::pipeline::generate`] 目前还不能使用——它仍停在 L5/L6——
//! 所以每个测试都直接驱动 L0 → L4，正如 `layers_l2_l3.rs` 驱动 L0 → L3 那样。
//!
//! 这里有两类测试：
//!
//! * 针对*出货*内容包（`assets/content/**`）的断言，锁定发布构建实际应用的规则；
//! * 针对*合成*内容包的断言：克隆出货的 [`BiosphereRules`] / 替换 [`SpeciesTemplate`]，
//!   仅在某个不变量无法在出货数据中观察到时使用（例如：出货的
//!   `habitat_climate_compat` 表在每个气候列都至少有一个正值项，
//!   因此没有任何出货模板会在某个区中失去资格）。

mod common;

use std::collections::BTreeSet;

use common::{encode, recipe};
use world_content::{
    BiochemistryCode, BiosphereRules, BodyPlanCode, ClimateCode, CountMode, DietCode, HabitatCode,
    PreyCode, SizeRange, SpeciesTemplate, TrophicCode,
};
use world_gen::error::GenError;
use world_gen::layers::biosphere::{self, plan_roster, supplied_prey};
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::climate::{self, Climate, ClimateKind, ClimateZone};
use world_gen::layers::geology::{self, Geology};
use world_gen::layers::meta::MetaPhysics;
use world_gen::{Archetype, Fixed, ResolvedContent};

/// 生物圈测试所需的全部层，均已针对一组 `(archetype, seed)` 构建完毕。
struct World {
    recipe: world_gen::config::ResolvedRecipe,
    content: ResolvedContent<'static>,
    meta: MetaPhysics,
    celestial: CelestialSystem,
    geology: Geology,
    climate: Climate,
}

/// 运行 L0 → L3 并保留解析后的内容，以便反复调用 L4。
fn build_world(archetype: Archetype, raw_seed: u64) -> World {
    let pack = world_content::ContentPack::embedded().expect("embedded content pack");
    let resolved = recipe(archetype, raw_seed);
    let content = ResolvedContent::resolve(pack, resolved.archetype).expect("resolved content");
    let meta = MetaPhysics::build(&resolved).expect("L0");
    let celestial = CelestialSystem::build(&resolved, &meta).expect("L1");
    let geology = geology::build(&resolved, &meta, &celestial).expect("L2");
    let climate = climate::build(&resolved, &meta, &celestial, &geology, &content).expect("L3");
    World {
        recipe: resolved,
        content,
        meta,
        celestial,
        geology,
        climate,
    }
}

impl World {
    /// 用本世界的输入调用 `biosphere::build`。
    fn build(&self) -> Result<world_gen::layers::biosphere::Biosphere, GenError> {
        biosphere::build(
            &self.recipe,
            &self.meta,
            &self.celestial,
            &self.geology,
            &self.climate,
            &self.content,
        )
    }

    /// 用本世界的输入调用 [`plan_roster`]。
    fn roster(&self) -> Result<biosphere::Roster, GenError> {
        plan_roster(&self.recipe, &self.celestial, &self.climate, &self.content)
    }

    /// 替换生物圈规则，其余内容保持不变（`Box::leak` 提供解析内容所要求的
    /// `'static` 引用）。
    fn with_rules(mut self, rules: BiosphereRules) -> Self {
        self.content = ResolvedContent {
            biosphere: Box::leak(Box::new(rules)),
            ..self.content
        };
        self
    }

    /// 替换物种目录。
    fn with_species(mut self, species: Vec<SpeciesTemplate>) -> Self {
        self.content = ResolvedContent {
            species: Box::leak(species.into_boxed_slice()),
            ..self.content
        };
        self
    }

    /// 在不重新运行配方校验的前提下设置硬性物种上限。
    fn with_cap(mut self, cap: u16) -> Self {
        self.recipe.species_cap = cap;
        self
    }

    /// 设置是否完全允许智慧物种。
    fn with_sapients_allowed(mut self, allowed: bool) -> Self {
        self.recipe.allow_sapient = allowed;
        self
    }

    /// 设置配方要求的智慧物种数量（在随机计数模式下被忽略）。
    fn with_requested_sapients(mut self, count: u16) -> Self {
        self.recipe.sapient_species_count = count;
        self
    }

    /// 覆盖预设读取智慧物种数量的方式。
    ///
    /// 每个出货原型都是 `CountMode::Fixed`——`custom` 曾经是 `Random`，
    /// 这使配方上显式设置的 `sapient_species_count` 变成一句谎言。`Random`
    /// 分支仍为将来的作者保留，因此通过这个 setter 来演练它，而
    /// 不借助出货数据。
    fn with_sapient_count_mode(mut self, mode: CountMode) -> Self {
        let mut template = self.content.archetype.clone();
        template.preset.sapient_species_count_mode = mode;
        self.content = ResolvedContent {
            archetype: Box::leak(Box::new(template)),
            ..self.content
        };
        self
    }

    /// 用一个手工构建的气候替换 L3 的输出。
    fn with_climate(mut self, climate: Climate) -> Self {
        self.climate = climate;
        self
    }
}

/// 出货规则，克隆后加以改动。
fn mutated_rules(mutate: impl FnOnce(&mut BiosphereRules)) -> BiosphereRules {
    let pack = world_content::ContentPack::embedded().expect("embedded content pack");
    let mut rules = pack.biosphere_rules().clone();
    mutate(&mut rules);
    rules
}

/// `habitat` 在规则自身 `habitat_codes` 中的位置（即兼容矩阵的行序）。
/// 从数据中读取，而不是假定某个枚举序号。
fn habitat_row(rules: &BiosphereRules, habitat: HabitatCode) -> usize {
    rules
        .habitat_codes
        .iter()
        .position(|code| *code == habitat)
        .unwrap_or_else(|| panic!("habitat_codes does not list {habitat:?}"))
}

/// `kind` 在规则自身 `climate_codes` 中的位置（即列序）。
///
/// `ClimateKind` 没有 `as_str` 到 `ClimateCode` 的转换，因此通过它们的序列化 id 来匹配
/// ——正是 `biosphere.json` 所写出的那些字符串。
fn climate_column(rules: &BiosphereRules, kind: ClimateKind) -> usize {
    let name = kind.as_str();
    rules
        .climate_codes
        .iter()
        .position(|code| code_name(code) == name)
        .unwrap_or_else(|| panic!("climate_codes does not list {name}"))
}

/// 内容代码的 serde id（`tropical_rainforest`、`terrestrial` 等）。
fn code_name(code: &impl serde::Serialize) -> String {
    serde_json::to_string(code)
        .expect("content codes serialise")
        .trim_matches('"')
        .to_owned()
}

/// 模板的任一栖息地标签在给定气候列上所能达到的最高 `habitat_climate_compat`；
/// `<= 0` 表示“无法在那里生存”。
fn best_compat(rules: &BiosphereRules, template: &SpeciesTemplate, column: usize) -> i8 {
    template
        .habitat_tags
        .iter()
        .map(|habitat| rules.habitat_climate_compat[habitat_row(rules, *habitat)][column])
        .max()
        .unwrap_or(0)
}

/// 按 id 在世界目录中查找模板。
fn template<'a>(content: &'a ResolvedContent<'_>, id: &str) -> &'a SpeciesTemplate {
    content
        .species
        .iter()
        .find(|template| template.id == id)
        .unwrap_or_else(|| panic!("catalog has no template {id}"))
}

/// 一条合成的目录条目：陆生、中等体型、体重为 `weight`。
fn synthetic_species(id: &str, weight: i32) -> SpeciesTemplate {
    SpeciesTemplate {
        id: id.to_owned(),
        name_zh: id.to_owned(),
        weight,
        habitat_tags: vec![HabitatCode::Terrestrial],
        trophic_level: TrophicCode::SecondaryConsumer,
        diet: DietCode::Omnivore,
        biochemistries: vec![BiochemistryCode::CarbonWater],
        body_plans: vec![BodyPlanCode::Bilateral],
        can_be_sapient: false,
        life_span_years: 40,
        offspring_per_year: 2,
        size_grams: SizeRange {
            min: 10_000,
            max: 100_000,
        },
    }
}

/// 断言生成的名称遵守内容包的命名契约：全局字符上下界与经过校验的字符集。
/// 空名称会不满足下界，因此这里也顺带涵盖了“非空”检查。
fn assert_naming_bounds(world: &World, name: &str, context: &str) {
    let bounds = world.content.naming.global_bounds;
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

/// 恰好只含一个区带的气候，使合成目录针对一组已知的气候列进行测试。
fn single_zone_climate(kind: ClimateKind, temperature_c: i64, precipitation_mm: i64) -> Climate {
    let zone = ClimateZone {
        kind,
        x: 1,
        y: 0,
        avg_temperature_c: Fixed::from_whole(temperature_c),
        avg_precipitation_mm: Fixed::from_whole(precipitation_mm),
    };
    Climate {
        zones: vec![zone],
        mean_temperature_c: Fixed::from_whole(temperature_c),
        mean_precipitation_mm: Fixed::from_whole(precipitation_mm),
    }
}

/// 某个区带提供的猎物代码，由该层放入其中的物种推导得出。
fn prey_in_zone(zone: &biosphere::ZoneRoster, content: &ResolvedContent<'_>) -> BTreeSet<PreyCode> {
    zone.species
        .iter()
        .map(|id| supplied_prey(template(content, id).trophic_level))
        .collect()
}

/// `id` 能否吃到确实存在于 `zone` 中的东西：即该层所承诺的合法食物网，
/// 通过作者提供的 `diet_prey_matrix` 进行检查。
///
/// 生产者自行固碳，予以豁免；其余每个营养级都需要同区中存在至少一个猎物代码，
/// 且其食谱行对应位置为 `1`。
fn feeds_legally(id: &str, zone: &biosphere::ZoneRoster, content: &ResolvedContent<'_>) -> bool {
    let rules = content.biosphere;
    let placed = template(content, id);
    if placed.trophic_level == TrophicCode::Producer {
        return true;
    }
    let row = rules
        .diet_codes
        .iter()
        .position(|code| *code == placed.diet)
        .and_then(|row| rules.diet_prey_matrix.get(row))
        .unwrap_or_else(|| panic!("{id}: diet_prey_matrix has no row for {:?}", placed.diet));
    prey_in_zone(zone, content).iter().any(|prey| {
        rules
            .prey_codes
            .iter()
            .position(|code| code == prey)
            .and_then(|column| row.get(column))
            .is_some_and(|value| *value == 1)
    })
}

/// `position` 处的 `id` 在*同一区带列表更靠前*处是否有被允许的猎物。
///
/// 该层按营养级顺序逐个放置物种，因此消费者只能在它所吃的某物已经存在之后
/// 才被放置。检查顺序（而不只是集合）正是使食物网成为构造性质、而非巧合的关键。
fn prey_before(
    position: usize,
    zone: &biosphere::ZoneRoster,
    content: &ResolvedContent<'_>,
) -> bool {
    let rules = content.biosphere;
    let placed = template(content, &zone.species[position]);
    if placed.trophic_level == TrophicCode::Producer {
        return true;
    }
    let row = rules
        .diet_codes
        .iter()
        .position(|code| *code == placed.diet)
        .and_then(|row| rules.diet_prey_matrix.get(row))
        .unwrap_or_else(|| panic!("{placed:?}: diet_prey_matrix has no row for its diet"));
    zone.species[..position].iter().any(|earlier| {
        let prey = supplied_prey(template(content, earlier).trophic_level);
        rules
            .prey_codes
            .iter()
            .position(|code| *code == prey)
            .and_then(|column| row.get(column))
            .is_some_and(|value| *value == 1)
    })
}

#[test]
fn jungle_worlds_fill_their_rainforest_zone() {
    // L3 保证该原型有一片热带雨林，因此雨林区带必然带着非空的物种集合返回——
    // 且这些物种必须是真实的目录条目，而非占位符。
    for raw_seed in 1..=12_u64 {
        let world = build_world(Archetype::JungleWorld, raw_seed);
        let roster = world.roster().expect("L4 roster");
        let biosphere = world.build().expect("L4");

        let rainforest = roster
            .zones
            .iter()
            .find(|zone| zone.kind == ClimateKind::TropicalRainforest)
            .unwrap_or_else(|| panic!("jungle_world seed {raw_seed} has no rainforest zone"));
        // 默认上限远高于该区带的目标值，且目录中有足够的丛林兼容模板，
        // 因此该区带必须*恰好*填满到目标值，而不仅仅是非空：填不满就意味着
        // 目录再次陷入物种匮乏。
        assert_eq!(
            rainforest.species.len(),
            rainforest.target as usize,
            "jungle_world seed {raw_seed} did not fill its rainforest target {}",
            rainforest.target
        );
        for id in &rainforest.species {
            template(&world.content, id);
        }

        assert!(biosphere.has_life(), "jungle_world seed {raw_seed}");
        assert!(biosphere.species_count > 0, "jungle_world seed {raw_seed}");
    }
}

#[test]
fn tropical_only_species_never_cross_into_an_ice_world() {
    // 出货的兼容表在每个气候列都至少有一个正值栖息地，因此“不合格”无法
    // 按原样观察到。这个合成内容包使其变得可观察：`terrestrial` *仅*在
    // 热带雨林列达到正兼容度，而目录中只含一个纯陆生物种。
    // 因此该物种是严格的热带专一物种。
    let rules = mutated_rules(|rules| {
        let row = habitat_row(rules, HabitatCode::Terrestrial);
        let column = rules
            .climate_codes
            .iter()
            .position(|code| *code == ClimateCode::TropicalRainforest)
            .expect("climate_codes lists the tropical rainforest");
        for (position, value) in rules.habitat_climate_compat[row].iter_mut().enumerate() {
            *value = if position == column { 3 } else { 0 };
        }
    });
    assert_eq!(
        rules.habitat_climate_compat[habitat_row(&rules, HabitatCode::Terrestrial)],
        {
            let mut expected = vec![0_i8; 15];
            expected[rules
                .climate_codes
                .iter()
                .position(|code| *code == ClimateCode::TropicalRainforest)
                .expect("tropical rainforest column")] = 3;
            expected
        },
        "the synthetic table must leave exactly one positive terrestrial column"
    );

    let mut bloom = synthetic_species("tropical_bloom", 20);
    bloom.habitat_tags = vec![HabitatCode::Terrestrial];
    // 一个生产者：生产者可自行取食，所以该层的食物网规则
    // 不会干扰此测试所衡量的内容（仅气候资格）。
    bloom.trophic_level = TrophicCode::Producer;
    bloom.diet = DietCode::Herbivore;

    // 丛林世界：存在雨林区带，因此该专一物种只在雨林中被选中，
    // 别处皆无——它是这个世界唯一的物种。
    for raw_seed in 1..=6_u64 {
        let world = build_world(Archetype::JungleWorld, raw_seed)
            .with_rules(rules.clone())
            .with_species(vec![bloom.clone()]);
        let roster = world.roster().expect("L4 roster");
        let rainforest = roster
            .zones
            .iter()
            .find(|zone| zone.kind == ClimateKind::TropicalRainforest)
            .unwrap_or_else(|| panic!("jungle_world seed {raw_seed} has no rainforest zone"));

        assert_eq!(
            rainforest.species,
            vec!["tropical_bloom".to_owned()],
            "jungle_world seed {raw_seed} did not select the tropical specialist"
        );
        let elsewhere: Vec<&str> = roster
            .zones
            .iter()
            .filter(|zone| zone.kind != ClimateKind::TropicalRainforest)
            .flat_map(|zone| zone.species.iter().map(String::as_str))
            .collect();
        assert!(
            elsewhere.is_empty(),
            "jungle_world seed {raw_seed} placed the tropical specialist outside the rainforest: {elsewhere:?}"
        );

        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.species_count, 1);
        assert!(biosphere.has_life());
    }

    // 冰封世界：没有雨林区带，因此每个区带的可选模板都为零。
    // 这是一个合理的空生物圈，而非错误。
    for raw_seed in 1..=6_u64 {
        let world = build_world(Archetype::IceWorld, raw_seed)
            .with_rules(rules.clone())
            .with_species(vec![bloom.clone()]);
        assert!(
            world.climate.is_tropical_rainforest().is_none(),
            "ice_world seed {raw_seed} has a rainforest zone"
        );

        let roster = world.roster().expect("L4 roster");
        // L4 必须逐区对应 L3：名册永不为空，也不会相对其来源气候
        // 增加或删除任何区带。
        assert_eq!(
            roster.zones.len(),
            world.climate.zones.len(),
            "ice_world seed {raw_seed}: one roster entry per climate zone"
        );
        assert!(
            !roster.zones.is_empty(),
            "ice_world seed {raw_seed}: L3 emits at least one zone"
        );
        for zone in &roster.zones {
            assert!(
                zone.target > 0,
                "ice_world seed {raw_seed}: the rules asked for no species at all, \
                 so an empty zone would prove nothing"
            );
            assert!(
                zone.species.is_empty(),
                "ice_world seed {raw_seed}: {} selected for {}",
                zone.species.join(", "),
                zone.kind.as_str()
            );
        }
        assert!(
            roster.sapients.is_empty(),
            "the synthetic species is not sapient"
        );

        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.species_count, 0, "ice_world seed {raw_seed}");
        assert!(!biosphere.has_life(), "ice_world seed {raw_seed}");
    }
}

#[test]
fn every_zone_stays_inside_its_climate_bounds_and_the_global_cap() {
    let mut full_zones = 0_usize;

    for archetype in Archetype::ALL {
        for raw_seed in 1..=6_u64 {
            let world = build_world(archetype, raw_seed);
            let rules = world.content.biosphere;
            let roster = world.roster().expect("L4 roster");
            let biosphere = world.build().expect("L4");

            assert_eq!(
                roster.zones.len(),
                world.climate.zones.len(),
                "{} seed {raw_seed}: one roster entry per climate zone",
                archetype.as_str()
            );
            for (zone, climate_zone) in roster.zones.iter().zip(&world.climate.zones) {
                assert_eq!(
                    zone.kind,
                    climate_zone.kind,
                    "{} seed {raw_seed}: roster order must follow climate order",
                    archetype.as_str()
                );
                let range = rules.species_count_by_climate[climate_column(rules, zone.kind)];
                assert!(
                    (range.min..=range.max).contains(&zone.target),
                    "{} seed {raw_seed}: {} target {} outside {}..={}",
                    archetype.as_str(),
                    zone.kind.as_str(),
                    zone.target,
                    range.min,
                    range.max
                );
                assert!(
                    zone.species.len() <= zone.target as usize,
                    "{} seed {raw_seed}: {} picked {} > target {}",
                    archetype.as_str(),
                    zone.kind.as_str(),
                    zone.species.len(),
                    zone.target
                );
                if zone.species.len() == zone.target as usize {
                    full_zones += 1;
                }
            }

            let total = biosphere.species_count as usize + biosphere.sapient_species.len();
            assert!(
                total <= usize::from(world.recipe.species_cap),
                "{} seed {raw_seed}: {total} species exceed the cap {}",
                archetype.as_str(),
                world.recipe.species_cap
            );
            assert_eq!(
                biosphere.species_count as usize,
                roster.species_count() as usize,
                "{} seed {raw_seed}: the count must be the roster's zone total",
                archetype.as_str()
            );

            // 每个世界内每个模板 id 至多出现一次，含智慧物种。
            let ids: Vec<&str> = roster
                .zones
                .iter()
                .flat_map(|zone| zone.species.iter().map(String::as_str))
                .chain(roster.sapients.iter().map(String::as_str))
                .collect();
            let distinct = ids.iter().collect::<BTreeSet<_>>().len();
            assert_eq!(
                distinct,
                ids.len(),
                "{} seed {raw_seed}: a template was selected twice",
                archetype.as_str()
            );
        }
    }

    // 非平凡性：在默认上限下，决定填充的是目录而非上限，所以这里要证明的性质是
    // 目标值确实在某些地方被填满。一旦目录足够大，在默认上限 64 下截断已不会再发生，
    // 因此其证伪放到下文用一个真正生效的上限单独验证——若某道校验要求发生截断、
    // 而数据却从不截断，就会迫使数据一直停留在匮乏状态。
    assert!(full_zones > 0, "no zone ever filled its target");

    // 一个真正生效的上限必须既发生截断、又恰好被用尽：上限是跨区带共享的
    // 单份预算，而非每个区带的额度。
    let capped = build_world(Archetype::RealisticEarth, 5).with_cap(8);
    let capped_roster = capped.roster().expect("L4 roster");
    let placed: usize = capped_roster
        .zones
        .iter()
        .map(|zone| zone.species.len())
        .sum();
    assert_eq!(
        placed + capped_roster.sapients.len(),
        usize::from(capped.recipe.species_cap),
        "a binding cap must be spent exactly, not left part-used"
    );
    assert!(
        capped_roster
            .zones
            .iter()
            .any(|zone| zone.species.len() < zone.target as usize),
        "with a cap of eight some zone must be short of its target"
    );

    let world = build_world(Archetype::RealisticEarth, 5).with_cap(1024);
    let roster = world.roster().expect("L4 roster");
    assert_eq!(
        roster.zones[0].species.len(),
        roster.zones[0].target as usize,
        "with a cap of 1024 the first zone must fill its whole target"
    );

    // 上限为一则全部花在智慧物种上，不给任何区带留下份额。
    let world = build_world(Archetype::RealisticEarth, 5).with_cap(1);
    let biosphere = world.build().expect("L4");
    assert_eq!(biosphere.sapient_species.len(), 1);
    assert_eq!(biosphere.species_count, 0);
    assert!(biosphere.has_life(), "the sapient still counts as life");
}

#[test]
fn no_species_lands_in_a_zone_it_cannot_inhabit() {
    // `habitat_climate_compat[habitat][climate] == 0` 表示“无法在那里生存”，所以被选中的
    // 模板对其所在区带必须至少有一个栖息地标签的兼容度大于零。在出货数据中唯一的零值格是
    // 地下 × 海洋，这正是本测试得以非平凡的原因。
    let mut oceanic_zones = 0_usize;
    let mut zero_cells = 0_usize;

    for archetype in Archetype::ALL {
        for raw_seed in 1..=6_u64 {
            let world = build_world(archetype, raw_seed);
            let rules = world.content.biosphere;
            if rules.habitat_climate_compat[habitat_row(rules, HabitatCode::Subterranean)]
                [climate_column(rules, ClimateKind::Oceanic)]
                != 0
            {
                continue;
            }
            zero_cells += 1;
            let roster = world.roster().expect("L4 roster");

            for zone in &roster.zones {
                if zone.kind == ClimateKind::Oceanic {
                    oceanic_zones += 1;
                }
                let column = climate_column(rules, zone.kind);
                for id in &zone.species {
                    let template = template(&world.content, id);
                    assert!(
                        best_compat(rules, template, column) > 0,
                        "{} seed {raw_seed}: {} was selected for {}, where none of its \
                         habitats reach a positive compatibility ({:?}, column {column})",
                        archetype.as_str(),
                        id,
                        zone.kind.as_str(),
                        template.habitat_tags
                    );
                }
            }
        }
    }

    assert!(zero_cells > 0, "the shipped table lost its only zero cell");
    assert!(
        oceanic_zones > 0,
        "no oceanic zone was generated, so the subterranean exclusion was never exercised"
    );

    // 唯一一个纯地下的出货物种。
    let world = build_world(Archetype::RealisticEarth, 1);
    let lichen = template(&world.content, "crystal_lichen");
    assert_eq!(lichen.habitat_tags, vec![HabitatCode::Subterranean]);

    // 同一条规则的确定性版本：给 L4 一个仅含海洋的气候，以及一个只装有该地下专一
    // 物种的目录。`crystal_lichen` 的每个栖息地标签对 `oceanic` 的兼容度都是 0，
    // 因此任何区带都不得选中它——一旦资格检查消失，这个世界就会突然有生命。
    let ocean = Climate {
        zones: vec![world_gen::layers::climate::ClimateZone {
            kind: ClimateKind::Oceanic,
            x: 1,
            y: 0,
            avg_temperature_c: world_gen::Fixed::from_whole(12),
            avg_precipitation_mm: world_gen::Fixed::from_whole(900),
        }],
        mean_temperature_c: world_gen::Fixed::from_whole(12),
        mean_precipitation_mm: world_gen::Fixed::from_whole(900),
    };
    let world = build_world(Archetype::RealisticEarth, 1)
        .with_climate(ocean)
        .with_species(vec![lichen.clone()]);
    let roster = world.roster().expect("L4 roster");
    assert_eq!(roster.zones.len(), 1);
    assert!(
        roster.zones[0].target > 0,
        "the rules must ask for species, or an empty zone proves nothing"
    );
    assert!(
        roster.zones[0].species.is_empty(),
        "a subterranean-only species was selected for an oceanic zone"
    );
    let biosphere = world.build().expect("L4");
    assert_eq!(biosphere.species_count, 0);
    assert!(
        !biosphere.has_life(),
        "an inhabitable-by-nobody world must report no life"
    );
}

#[test]
fn sapients_are_gated_by_recipe_diet_trophic_and_mass() {
    // 一个禁止智慧物种的配方保持数量为零，即便出货目录中存在合格候选。
    for raw_seed in 1..=6_u64 {
        let world = build_world(Archetype::RealisticEarth, raw_seed).with_sapients_allowed(false);
        let roster = world.roster().expect("L4 roster");
        assert!(
            roster.sapients.is_empty(),
            "allow_sapient = false still produced {:?}",
            roster.sapients
        );
        let biosphere = world.build().expect("L4");
        assert!(biosphere.sapient_species.is_empty());
        assert!(biosphere.first_sapient().is_none());
    }

    // 每个模板恰好违反一道门控一次。只有前两个可被选中。
    let mut valid = synthetic_species("valid_sapient", 10);
    valid.can_be_sapient = true;
    valid.trophic_level = TrophicCode::SecondaryConsumer;
    valid.diet = DietCode::Omnivore;
    valid.size_grams = SizeRange {
        min: 30_000,
        max: 90_000,
    };

    let mut on_the_boundary = synthetic_species("mass_on_the_boundary", 10);
    on_the_boundary.can_be_sapient = true;
    on_the_boundary.trophic_level = TrophicCode::Apex;
    on_the_boundary.diet = DietCode::Carnivore;
    // 恰好等于 `min_body_mass_g`：比较在 `size_grams.min` 上是闭区间的。
    on_the_boundary.size_grams = SizeRange {
        min: 1_000,
        max: 2_000,
    };

    let mut wrong_diet = synthetic_species("wrong_diet", 10);
    wrong_diet.can_be_sapient = true;
    wrong_diet.diet = DietCode::Herbivore;
    wrong_diet.trophic_level = TrophicCode::SecondaryConsumer;
    wrong_diet.size_grams = SizeRange {
        min: 40_000,
        max: 40_000,
    };

    let mut wrong_trophic = synthetic_species("wrong_trophic", 10);
    wrong_trophic.can_be_sapient = true;
    wrong_trophic.diet = DietCode::Carnivore;
    wrong_trophic.trophic_level = TrophicCode::Producer;
    wrong_trophic.size_grams = SizeRange {
        min: 40_000,
        max: 40_000,
    };

    let mut too_light = synthetic_species("too_light", 10);
    too_light.can_be_sapient = true;
    too_light.diet = DietCode::Carnivore;
    too_light.trophic_level = TrophicCode::Apex;
    // 比闭区间边界轻一克。
    too_light.size_grams = SizeRange { min: 999, max: 999 };

    let expected: BTreeSet<&str> = ["valid_sapient", "mass_on_the_boundary"]
        .into_iter()
        .collect();

    for raw_seed in 1..=4_u64 {
        let world = build_world(Archetype::RealisticEarth, raw_seed)
            .with_requested_sapients(8)
            .with_species(vec![
                valid.clone(),
                on_the_boundary.clone(),
                wrong_diet.clone(),
                wrong_trophic.clone(),
                too_light.clone(),
            ]);
        let roster = world.roster().expect("L4 roster");
        let chosen: BTreeSet<&str> = roster.sapients.iter().map(String::as_str).collect();
        assert_eq!(
            chosen, expected,
            "seed {raw_seed}: a candidate that breaks a sapience rule was chosen"
        );
        assert_eq!(roster.sapients.len(), expected.len());

        // 请求数量超过候选数也绝不会把候选复制出来，且上限
        // 不会被突破。
        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.sapient_species.len(), expected.len());
        for traits in &biosphere.sapient_species {
            assert_naming_bounds(
                &world,
                &traits.common_name,
                &format!("seed {raw_seed}: a sapient's common name"),
            );
        }
    }

    // 出货目录提供三个具备智慧潜力的模板，因此 `high_fantasy` 请求的两个
    // 恰好得到满足。
    let world = build_world(Archetype::HighFantasy, 1);
    assert_eq!(world.recipe.sapient_species_count, 2);
    assert_eq!(world.build().expect("L4").sapient_species.len(), 2);

    // 请求八个（出货的 `max_sapient_species`）也无法凭空创造候选：
    // 数量被钳制到实际存在的三个，且不重复。
    let world = build_world(Archetype::HighFantasy, 1).with_requested_sapients(8);
    assert_eq!(
        world.content.biosphere.sapience_rules.max_sapient_species,
        8
    );
    let expected_sapients: BTreeSet<&str> = world
        .content
        .species
        .iter()
        .filter(|template| template.can_be_sapient)
        .map(|template| template.id.as_str())
        .collect();
    assert_eq!(
        expected_sapients.len(),
        3,
        "the shipped catalog holds three sapient-capable templates"
    );
    let roster = world.roster().expect("L4 roster");
    assert_eq!(
        roster
            .sapients
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        expected_sapients,
        "every sapient-capable template is selected once"
    );
    assert_eq!(world.build().expect("L4").sapient_species.len(), 3);

    // `custom` 与其他原型一样读取配方的数量：出货包中预设的模式为
    // `fixed`。它曾经是 `random`，会悄悄忽略显式设置的 `sapient_species_count`
    // ——而这正是合并规则所禁止的一点。两张表不一致是根本原因；内容包
    // 现已完全不再携带这些重复字段。
    let world = build_world(Archetype::Custom, 1);
    assert_eq!(
        world.content.archetype.preset.sapient_species_count_mode,
        CountMode::Fixed,
        "custom must honour the recipe's sapient count"
    );
    assert_eq!(world.recipe.sapient_species_count, 1);
    assert_eq!(
        world.roster().expect("L4 roster").sapients.len(),
        1,
        "the shipped custom preset asks for exactly one sapient"
    );

    // `random` 模式仍可触达，含义仍是“在 `1..=max_sapient_species` 内均匀取值，
    // 忽略配方”。这里强制使用它，因为没有出货原型用到它。
    //
    // 出货目录只有三个具备智慧潜力的模板，而数量会被其钳制：三个候选之下，
    // 任何三次或以上的抽取都会塌缩为 3，从而完全掩盖抽取。因此此例先把目录
    // 扩展到八个合格候选，使抽到的数量可被观察到。
    let seed_world = build_world(Archetype::Custom, 1);
    let mut species = seed_world.content.species.to_vec();
    let base = template(&seed_world.content, "abyssal_hunter").clone();
    for index in 0..5u8 {
        let mut extra = base.clone();
        extra.id = format!("synthetic_sapient_{index}");
        species.push(extra);
    }
    drop(seed_world);
    let wide = |seed: u64| {
        build_world(Archetype::Custom, seed)
            .with_species(species.clone())
            .with_sapient_count_mode(CountMode::Random)
            .with_requested_sapients(0)
    };

    // R2 种子链接线之后，seed 1 这次抽到 1 个（流改由 S4 行星种子开）。用 seed 3 固定这组
    // 断言：它抽 6 个，既不是下界也不是上界，能证明抽样真的发生、没有塌缩成 1。
    let world = wide(3);
    let roster = world.roster().expect("L4 roster");
    assert_eq!(
        roster.sapients.len(),
        6,
        "seed 3 must draw six sapients from the widened catalog"
    );
    assert_eq!(
        roster.sapients,
        world.roster().expect("L4 roster").sapients,
        "a random count is still deterministic for one seed"
    );

    // 配方中的数量必须被忽略：两个要求完全不同数量的配方
    // 对同一种子抽到相同结果。
    let asked_zero = wide(3).with_requested_sapients(0);
    let asked_eight = wide(3).with_requested_sapients(8);
    assert_eq!(
        asked_zero.roster().expect("L4 roster").sapients,
        asked_eight.roster().expect("L4 roster").sapients,
        "random mode must ignore the recipe's sapient count"
    );

    // 并且它必须真正随种子变化，同时保持在 `1..=8` 之内。种子
    // 都是字面量，因此这是一条稳定断言，而非偶发断言。
    let counts: BTreeSet<usize> = (1..=8u64)
        .map(|seed| wide(seed).roster().expect("L4 roster").sapients.len())
        .collect();
    assert!(
        counts.len() > 1,
        "the random mode must vary with the seed, saw counts {counts:?}"
    );
    assert!(
        counts.iter().all(|count| (1..=8).contains(count)),
        "a random count stays inside 1..=max_sapient_species, saw {counts:?}"
    );
}

#[test]
fn sapient_traits_are_derived_from_body_plan_and_chemistry() {
    // 三份单物种目录分别隔离出两个派生布尔值。
    let cases = [
        // (体型方案, 生化类型, 操作肢, 用火)
        (
            vec![BodyPlanCode::Bilateral],
            vec![BiochemistryCode::CarbonWater],
            true,
            true,
        ),
        (
            vec![BodyPlanCode::Bilateral],
            vec![BiochemistryCode::Exotic],
            true,
            false,
        ),
        (
            vec![BodyPlanCode::Colonial],
            vec![BiochemistryCode::CarbonWater],
            false,
            false,
        ),
    ];

    for (plans, chemistries, manipulators, fire_use) in cases {
        let mut candidate = synthetic_species("derived_sapient", 10);
        candidate.can_be_sapient = true;
        candidate.diet = DietCode::Omnivore;
        candidate.trophic_level = TrophicCode::SecondaryConsumer;
        candidate.size_grams = SizeRange {
            min: 50_000,
            max: 60_000,
        };
        candidate.body_plans = plans.clone();
        candidate.biochemistries = chemistries.clone();

        let world = build_world(Archetype::RealisticEarth, 3)
            .with_requested_sapients(1)
            .with_species(vec![candidate]);
        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.sapient_species.len(), 1);
        let traits = biosphere.first_sapient().expect("one sapient");
        assert_eq!(
            traits.manipulators, manipulators,
            "body plans {plans:?} should give manipulators = {manipulators}"
        );
        assert_eq!(
            traits.fire_use, fire_use,
            "body plans {plans:?} with {chemistries:?} should give fire_use = {fire_use}"
        );
        assert_naming_bounds(
            &world,
            &traits.common_name,
            &format!("body plans {plans:?} common name"),
        );
    }
}

#[test]
fn identical_seeds_encode_identically_and_distinct_seeds_diverge() {
    let mut seen = BTreeSet::new();

    for archetype in [
        Archetype::RealisticEarth,
        Archetype::JungleWorld,
        Archetype::IceWorld,
        Archetype::HighFantasy,
        Archetype::Custom,
    ] {
        for raw_seed in [1_u64, 9, 34] {
            let first = build_world(archetype, raw_seed);
            let second = build_world(archetype, raw_seed);
            let first_bytes = encode(&first.build().expect("L4"));
            let second_bytes = encode(&second.build().expect("L4"));
            assert_eq!(
                first_bytes,
                second_bytes,
                "{} seed {raw_seed}: L4 is not reproducible",
                archetype.as_str()
            );
            assert_eq!(
                first.roster().expect("roster"),
                second.roster().expect("roster"),
                "{} seed {raw_seed}: the roster is not reproducible",
                archetype.as_str()
            );
            seen.insert(first_bytes);
        }
    }

    // 非平凡性：编码必须依赖于种子，否则上面的相等性
    // 检查就会在一个恒定输出上通过。
    assert!(
        seen.len() > 1,
        "all seed/archetype pairs produced one identical biosphere"
    );
}

#[test]
fn two_hundred_seeds_across_every_archetype_stay_bounded() {
    let mut archetypes_seen = BTreeSet::new();
    let mut living_worlds = 0_usize;

    for raw_seed in 1..=200_u64 {
        let archetype = Archetype::ALL[(raw_seed as usize - 1) % Archetype::ALL.len()];
        archetypes_seen.insert(archetype.as_str());

        let world = build_world(archetype, raw_seed);
        let roster = world.roster().expect("L4 roster");
        let biosphere = world.build().expect("L4");

        assert_eq!(
            biosphere.species_count as usize,
            roster.species_count() as usize,
            "{} seed {raw_seed}: count disagrees with the roster",
            archetype.as_str()
        );
        assert_eq!(
            roster.zones.len(),
            world.climate.zones.len(),
            "{} seed {raw_seed}",
            archetype.as_str()
        );

        let total = biosphere.species_count as usize + biosphere.sapient_species.len();
        assert!(
            total <= usize::from(world.recipe.species_cap),
            "{} seed {raw_seed}: {total} species exceed the cap",
            archetype.as_str()
        );
        let ceiling: usize = roster.zones.iter().map(|zone| zone.target as usize).sum();
        assert!(
            biosphere.species_count as usize <= ceiling,
            "{} seed {raw_seed}: more species than the zones asked for",
            archetype.as_str()
        );

        if biosphere.has_life() {
            living_worlds += 1;
        }
        for id in roster
            .zones
            .iter()
            .flat_map(|zone| zone.species.iter())
            .chain(roster.sapients.iter())
        {
            template(&world.content, id);
        }
    }

    assert_eq!(
        archetypes_seen.len(),
        11,
        "the sweep must cover every archetype"
    );
    assert!(
        living_worlds > 100,
        "only {living_worlds} of 200 worlds had life, the sweep proves little"
    );
}

#[test]
fn climate_codes_must_match_the_compiled_climate_order() {
    // `species_count_by_climate` 按 `ClimateKind` 索引，因此若内容包的
    // `climate_codes` 列表与编译期顺序不一致，就会悄悄读到错误的行。
    // 这必须是一个数据错误，而不是一个错误的世界。
    let rules = mutated_rules(|rules| rules.climate_codes.swap(0, 1));
    let world = build_world(Archetype::RealisticEarth, 1).with_rules(rules);
    let error = world
        .build()
        .expect_err("a swapped climate order must fail");
    assert!(
        matches!(error, GenError::Content { ref path, .. } if path == "rules/biosphere.json"),
        "expected a content error about rules/biosphere.json, got {error:?}"
    );

    // 按气候的表被截短时，会以同样的方式被捕获。
    let rules = mutated_rules(|rules| {
        rules.species_count_by_climate.truncate(14);
    });
    let error = build_world(Archetype::RealisticEarth, 1)
        .with_rules(rules)
        .build()
        .expect_err("a short species_count_by_climate must fail");
    assert!(
        matches!(error, GenError::Content { ref path, .. } if path == "rules/biosphere.json"),
        "expected a content error about rules/biosphere.json, got {error:?}"
    );

    // 缺少某一列的矩阵同理。
    let rules = mutated_rules(|rules| {
        rules.habitat_climate_compat[0].pop();
    });
    let error = build_world(Archetype::RealisticEarth, 1)
        .with_rules(rules)
        .build()
        .expect_err("a short habitat row must fail");
    assert!(
        matches!(error, GenError::Content { ref path, .. } if path == "rules/biosphere.json"),
        "expected a content error about rules/biosphere.json, got {error:?}"
    );

    // 还有一种情况：目录中被选中的 id 消失了——名册由同一个切片规划而来，
    // 因此只能通过不一致的目录切片触达。改为显式守护正常路径：
    // 每个被选中的 id 都存在于目录中。
    let world = build_world(Archetype::JungleWorld, 2);
    let roster = world.roster().expect("L4 roster");
    for id in roster
        .zones
        .iter()
        .flat_map(|zone| zone.species.iter())
        .chain(roster.sapients.iter())
    {
        assert!(
            world.content.species.iter().any(|entry| &entry.id == id),
            "{id} is not in the catalog"
        );
    }
}

#[test]
fn a_zone_whose_only_candidates_are_carnivores_stays_empty() {
    // 次级消费者只能生活在它可吃的某物已经存在的地方。一个只提供食肉动物的
    // 区带因此退化为零物种——这是有据可查的降级，而非错误。
    let mut hunter = synthetic_species("lonely_hunter", 10);
    hunter.trophic_level = TrophicCode::SecondaryConsumer;
    hunter.diet = DietCode::Carnivore;
    let eligible_hunter = hunter.clone();

    let world = build_world(Archetype::JungleWorld, 1)
        .with_climate(single_zone_climate(
            ClimateKind::TropicalRainforest,
            24,
            2_400,
        ))
        .with_species(vec![hunter])
        .with_sapients_allowed(false);
    let roster = world.roster().expect("L4 roster");

    // 非平凡性：这里的猎手*确实*在气候上合格，因此食物网是它缺席的
    // 唯一原因。没有那条规则，这个区带本会容纳一个物种。
    let rules = world.content.biosphere;
    let column = climate_column(rules, ClimateKind::TropicalRainforest);
    assert!(
        best_compat(rules, &eligible_hunter, column) > 0,
        "the synthetic hunter must be climate-eligible, otherwise this proves nothing"
    );

    assert_eq!(roster.zones.len(), 1);
    let zone = &roster.zones[0];
    assert_eq!(zone.kind, ClimateKind::TropicalRainforest);
    assert!(
        zone.target > 0,
        "the rules asked for no species, so an empty zone proves nothing"
    );
    assert!(
        zone.species.is_empty(),
        "a secondary consumer with no prey in its zone was placed: {:?}",
        zone.species
    );

    let biosphere = world.build().expect("L4");
    assert_eq!(biosphere.species_count, 0);
    assert!(
        !biosphere.has_life(),
        "a zone of carnivores alone is no biosphere"
    );
    assert_eq!(biosphere.zones, roster.zones);
}

#[test]
fn a_zone_is_filled_into_a_legal_food_web() {
    // 一个区带、三个模板：生产者、食草动物和食肉动物。三者都在气候上合格，
    // 但只有整条链才合法——食肉动物只能出现在它所吃的食草动物之后，
    // 而食草动物只能出现在生产者之后。
    let mut bloom = synthetic_species("chain_bloom", 10);
    bloom.trophic_level = TrophicCode::Producer;
    bloom.diet = DietCode::Herbivore;

    let mut grazer = synthetic_species("chain_grazer", 10);
    grazer.trophic_level = TrophicCode::PrimaryConsumer;
    grazer.diet = DietCode::Herbivore;

    let mut hunter = synthetic_species("chain_hunter", 10);
    hunter.trophic_level = TrophicCode::SecondaryConsumer;
    hunter.diet = DietCode::Carnivore;

    let world = build_world(Archetype::JungleWorld, 1)
        .with_climate(single_zone_climate(
            ClimateKind::TropicalRainforest,
            24,
            2_400,
        ))
        // 故意打乱营养级顺序：该层必须自行对其排序。
        .with_species(vec![hunter, grazer, bloom])
        .with_sapients_allowed(false);
    let roster = world.roster().expect("L4 roster");
    let zone = &roster.zones[0];

    let placed: BTreeSet<&str> = zone.species.iter().map(String::as_str).collect();
    let expected: BTreeSet<&str> = ["chain_bloom", "chain_grazer", "chain_hunter"]
        .into_iter()
        .collect();
    assert_eq!(
        placed, expected,
        "the whole chain is eligible and must be placed: {:?}",
        zone.species
    );

    // 食肉动物被允许的猎物（一种食草动物）存在于同一区带，食草动物的
    // 猎物（生产者）同样如此。
    let prey = prey_in_zone(zone, &world.content);
    assert!(
        prey.contains(&PreyCode::Herbivore),
        "the carnivore has nothing to eat: prey codes in zone = {prey:?}"
    );
    assert!(
        prey.contains(&PreyCode::Producer),
        "the herbivore has nothing to eat: prey codes in zone = {prey:?}"
    );
    for id in &zone.species {
        assert!(
            feeds_legally(id, zone, &world.content),
            "{id} has no permitted prey in {:?}",
            zone.species
        );
    }
    // ……并且它按营养级顺序出现：生产者最前，食肉动物最后。
    for (position, id) in zone.species.iter().enumerate() {
        assert!(
            prey_before(position, zone, &world.content),
            "{id} at position {position} precedes the prey it eats: {:?}",
            zone.species
        );
    }
    assert_eq!(zone.species.len(), 3);
    assert_eq!(world.build().expect("L4").species_count, 3);
}

#[test]
fn shipped_worlds_only_place_species_that_can_eat_something_in_their_zone() {
    // 对出货目录施加同样的合法性检查：任何原型的任何区带都不得
    // 含有其被允许猎物在该区带缺席的物种。
    let mut zones_checked = 0_usize;
    let mut consumers_checked = 0_usize;

    for archetype in Archetype::ALL {
        for raw_seed in 1..=8_u64 {
            let world = build_world(archetype, raw_seed);
            let roster = world.roster().expect("L4 roster");
            for zone in &roster.zones {
                if zone.species.is_empty() {
                    continue;
                }
                zones_checked += 1;
                let prey = prey_in_zone(zone, &world.content);
                for (position, id) in zone.species.iter().enumerate() {
                    let placed = template(&world.content, id);
                    if placed.trophic_level == TrophicCode::Producer {
                        continue;
                    }
                    consumers_checked += 1;
                    assert!(
                        feeds_legally(id, zone, &world.content),
                        "{} seed {raw_seed}: {id} ({:?} / {:?}) sits in {} with no permitted prey; \
                         prey codes in zone = {prey:?}",
                        archetype.as_str(),
                        placed.trophic_level,
                        placed.diet,
                        zone.kind.as_str()
                    );
                    assert!(
                        prey_before(position, zone, &world.content),
                        "{} seed {raw_seed}: {id} sits at position {position} of {} before any prey \
                         it may eat; zone = {:?}",
                        archetype.as_str(),
                        zone.kind.as_str(),
                        zone.species
                    );
                }
            }
        }
    }

    assert!(
        zones_checked > 100,
        "only {zones_checked} non-empty zones were checked, the sweep proves little"
    );
    assert!(
        consumers_checked > 50,
        "only {consumers_checked} consumers were checked, the sweep proves little"
    );
}

#[test]
fn biosphere_zones_mirror_the_climate_and_the_roster() {
    // 升级 A：输出携带逐区名册，消费者因此能看到哪些
    // 物种生活在哪种气候中。它必须与 `plan_roster` 规划的结果完全一致。
    for archetype in Archetype::ALL {
        for raw_seed in 1..=5_u64 {
            let world = build_world(archetype, raw_seed);
            let roster = world.roster().expect("L4 roster");
            let biosphere = world.build().expect("L4");

            assert_eq!(
                biosphere.zones.len(),
                world.climate.zones.len(),
                "{} seed {raw_seed}: one emitted zone per climate zone",
                archetype.as_str()
            );
            for (emitted, planned) in biosphere.zones.iter().zip(&roster.zones) {
                assert_eq!(
                    emitted,
                    planned,
                    "{} seed {raw_seed}: the emitted zone disagrees with the plan",
                    archetype.as_str()
                );
            }

            let recomputed: usize = biosphere.zones.iter().map(|zone| zone.species.len()).sum();
            assert_eq!(
                recomputed,
                biosphere.species_count as usize,
                "{} seed {raw_seed}: species_count is not the non-sapient zone total",
                archetype.as_str()
            );
            assert_eq!(biosphere.species_count, roster.species_count());
        }
    }
}
