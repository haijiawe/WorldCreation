//! The pack as committed must load, and must describe the eleven archetypes the
//! generator knows about. These tests are the build-time guarantee behind
//! [`world_content::ContentPack::embedded`]: if content is edited without updating
//! the code (or the reverse), this file fails.

use std::path::{Path, PathBuf};

use world_content::{
    ChannelId, ContentError, ContentPack, DietCode, HabitatCode, Manifest, RULESET_ID_MAX_BYTES,
    RULESETS_DOCUMENT, TrophicCode,
};

/// Directory of the checked-in pack.
fn pack_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/content")
}

/// Reads one document from the checked-in pack.
fn read_doc(path: &str) -> Result<String, ContentError> {
    std::fs::read_to_string(pack_root().join(path)).map_err(|error| ContentError::Io {
        path: path.to_owned(),
        reason: error.to_string(),
    })
}

#[test]
fn the_embedded_pack_loads() {
    let pack = ContentPack::embedded().expect("the committed pack must load");
    assert_eq!(pack.dataset_version().get(), 1);
    assert!(!pack.content_hash().is_empty());
}

#[test]
fn the_manifest_matches_the_files_on_disk() {
    // The loader deliberately does not hash (CI does); this pins that the two
    // independent checks agree about which files exist and how large they are.
    let manifest: Manifest =
        serde_json::from_str(&read_doc("manifest.json").expect("manifest")).expect("parses");
    assert_eq!(manifest.dataset_version, 1);
    assert!(!manifest.format.bom, "content must not carry a BOM");
    assert_eq!(manifest.format.line_endings, "lf");
    let mut total = 0_u64;
    for file in &manifest.files {
        let bytes = std::fs::read(pack_root().join(&file.path)).expect("listed file exists");
        assert_eq!(
            bytes.len() as u64,
            file.bytes,
            "{} byte length disagrees with the manifest",
            file.path
        );
        total += file.bytes;
    }
    assert_eq!(total, manifest.total_bytes);
}

#[test]
fn the_pack_declares_the_eleven_archetypes() {
    let pack = ContentPack::embedded().expect("loads");
    assert_eq!(pack.archetypes().len(), 11);
    for id in [
        "binary_star",
        "custom",
        "desert_world",
        "dying_earth",
        "high_fantasy",
        "ice_world",
        "jungle_world",
        "low_fantasy",
        "ocean_world",
        "realistic_earth",
        "science_fiction",
    ] {
        assert!(pack.archetype(id).is_some(), "missing archetype {id}");
    }
    assert!(pack.archetype("not_a_world").is_none());
}

#[test]
fn the_pack_carries_the_species_and_naming_tables() {
    let pack = ContentPack::embedded().expect("loads");
    // The catalog size is a data decision, not an implementation detail: it is
    // pinned so that dropping templates (which starves climate zones) is a
    // visible change, not a silent one. Expanding it is fine — update the pin
    // and regenerate `tests/world-golden` in the same commit.
    assert_eq!(pack.species_templates().len(), 47);
    assert_eq!(pack.patterns().len(), 13);

    // Ids are referenced by tests and by the world golden; they must be unique
    // and the original sixteen must survive any expansion.
    let mut ids: Vec<&str> = pack
        .species_templates()
        .iter()
        .map(|template| template.id.as_str())
        .collect();
    ids.sort_unstable();
    let unique = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), unique, "species template ids must be unique");
    for pinned in ["abyssal_hunter", "apex_beast", "sapient_precursor"] {
        assert!(
            pack.species_template(pinned).is_some(),
            "species template {pinned} is referenced elsewhere and must not be removed"
        );
    }

    for pattern in pack.patterns() {
        assert!(
            pack.pattern(&pattern.id).is_some(),
            "pattern {} is not indexed",
            pattern.id
        );
    }
    for channel in [
        ChannelId::FactionName,
        ChannelId::PersonalName,
        ChannelId::PlaceName,
        ChannelId::SpeciesName,
        ChannelId::StarName,
    ] {
        let patterns = pack.channel_patterns(channel);
        assert!(
            !patterns.is_empty(),
            "channel {} has no patterns",
            channel.as_str()
        );
    }
}

#[test]
fn the_biosphere_matrices_line_up_with_their_code_lists() {
    let pack = ContentPack::embedded().expect("loads");
    let rules = pack.biosphere_rules();
    assert_eq!(rules.climate_codes.len(), 15);
    assert_eq!(rules.species_count_by_climate.len(), 15);
    assert_eq!(rules.diet_prey_matrix.len(), rules.diet_codes.len());
    assert_eq!(rules.diet_codes.len(), 3);
    assert_eq!(rules.prey_codes.len(), 5);
    assert_eq!(
        rules.habitat_climate_compat.len(),
        rules.habitat_codes.len()
    );
    assert_eq!(rules.habitat_codes.len(), 4);
    assert_eq!(rules.trophic_codes.len(), 5);
    assert_eq!(rules.trophic_biomass_share_bp.len(), 5);
    assert_eq!(
        rules
            .trophic_biomass_share_bp
            .values()
            .copied()
            .sum::<i32>(),
        10_000,
        "trophic biomass shares must sum to 10000 basis points"
    );
}

#[test]
fn species_templates_use_known_codes() {
    let pack = ContentPack::embedded().expect("loads");
    let rules = pack.biosphere_rules();
    for template in pack.species_templates() {
        assert!(
            rules.trophic_codes.contains(&template.trophic_level),
            "{} uses an unlisted trophic level",
            template.id
        );
        assert!(
            rules.diet_codes.contains(&template.diet),
            "{} uses an unlisted diet",
            template.id
        );
        for habitat in &template.habitat_tags {
            assert!(
                rules.habitat_codes.contains(habitat),
                "{} uses an unlisted habitat",
                template.id
            );
        }
        if template.can_be_sapient {
            assert!(
                rules.sapience_rules.allowed_diets.contains(&template.diet),
                "{} may be sapient but its diet is not allowed",
                template.id
            );
            assert!(
                rules
                    .sapience_rules
                    .allowed_trophic
                    .contains(&template.trophic_level),
                "{} may be sapient but its trophic level is not allowed",
                template.id
            );
        }
    }
}

#[test]
fn the_pack_rejects_a_dataset_version_disagreement() {
    let species = read_doc("templates/species.json")
        .expect("species")
        .replace("\"dataset_version\": 1", "\"dataset_version\": 7");
    let error = ContentPack::parse(|path| {
        if path == "templates/species.json" {
            Ok(species.clone())
        } else {
            read_doc(path)
        }
    })
    .expect_err("a mismatched dataset_version must be rejected");
    let text = error.to_string();
    assert!(
        text.contains("dataset_version") && text.contains("species.json"),
        "unexpected error: {text}"
    );
}

#[test]
fn the_pack_rejects_a_matrix_with_the_wrong_width() {
    // Dropping one column from the first diet/prey row must be caught, because the
    // generator indexes that row by prey code.
    let error = ContentPack::parse(|path| {
        let text = read_doc(path)?;
        if path == "rules/biosphere.json" {
            Ok(text.replacen(
                "[\n      1,\n      0,\n      0,\n      0,\n      1\n    ]",
                "[1, 0, 0, 0]",
                1,
            ))
        } else {
            Ok(text)
        }
    })
    .expect_err("a short matrix row must be rejected");
    let text = error.to_string();
    assert!(
        text.contains("diet_prey_matrix row 0 has 4 columns"),
        "unexpected error: {text}"
    );
}

#[test]
fn the_pack_rejects_an_unknown_key() {
    // `deny_unknown_fields` is what makes a content typo a build failure.
    let world = read_doc("templates/world.json").expect("world").replacen(
        "\"archetypes\": [",
        "\"archetypes_typo\": [],\n  \"archetypes\": [",
        1,
    );
    let error = ContentPack::parse(|path| {
        if path == "templates/world.json" {
            Ok(world.clone())
        } else {
            read_doc(path)
        }
    })
    .expect_err("an unknown key must be rejected");
    assert!(matches!(error, ContentError::Parse { .. }));
}

#[test]
fn load_from_dir_agrees_with_the_embedded_pack() {
    let pack = ContentPack::load_from_dir(&pack_root()).expect("the checked-in pack loads");
    let embedded = ContentPack::embedded().expect("loads");
    // The only field the two loaders are allowed to disagree on is where the bytes came
    // from: the same documents through a directory are a user pack, through the binary
    // are the built-in one. Everything the simulator reads must be identical (JOB-0095).
    assert_eq!(pack.content_origin(), world_content::ContentOrigin::User);
    assert_eq!(
        embedded.content_origin(),
        world_content::ContentOrigin::Builtin
    );
    assert_eq!(pack.goods(), embedded.goods());
    assert_eq!(pack.recipes(), embedded.recipes());
    assert_eq!(pack.works(), embedded.works());
    assert_eq!(pack.breeds(), embedded.breeds());
    assert_eq!(pack.crops(), embedded.crops());
    assert_eq!(pack.material_rules(), embedded.material_rules());
    assert_eq!(pack.rulesets(), embedded.rulesets(), "预设也是包的一部分");
    assert_eq!(pack.content_hash(), embedded.content_hash());
    assert_eq!(pack.archetypes(), embedded.archetypes());
    assert_eq!(pack.species_templates(), embedded.species_templates());
}

#[test]
fn a_missing_document_is_an_io_error_not_a_panic() {
    let error = ContentPack::load_from_dir(&pack_root().join("does-not-exist"))
        .expect_err("a missing pack must fail");
    assert!(matches!(error, ContentError::Io { .. }));
}

#[test]
fn the_pack_exposes_the_codes_the_generator_maps() {
    let pack = ContentPack::embedded().expect("loads");
    let rules = pack.biosphere_rules();
    // The generator maps these code lists onto its own enums positionally, and the
    // matrices are indexed by that position, so the orders are part of the contract.
    assert_eq!(
        rules.habitat_codes,
        vec![
            HabitatCode::Aquatic,
            HabitatCode::Aerial,
            HabitatCode::Terrestrial,
            HabitatCode::Subterranean,
        ]
    );
    assert_eq!(
        rules.diet_codes,
        vec![DietCode::Herbivore, DietCode::Carnivore, DietCode::Omnivore]
    );
    assert_eq!(
        rules.trophic_codes,
        vec![
            TrophicCode::Producer,
            TrophicCode::PrimaryConsumer,
            TrophicCode::SecondaryConsumer,
            TrophicCode::Decomposer,
            TrophicCode::Apex,
        ]
    );
}

/// Every archetype must be able to name every channel.
///
/// This is the check the pack shipped without, and it caught a real defect: eight
/// of the eleven archetypes listed no pattern that the faction channel allowed
/// (`binary_star`, `jungle_world`, `ocean_world`, `realistic_earth`,
/// `science_fiction` had no faction style at all, and `desert_world`,
/// `dying_earth`, `ice_world` had no personal-name style), so world generation
/// refused those worlds with `NoUsablePattern` the first time a layer asked for a
/// name. The rule is the intersection, not the union: a pattern is usable only
/// when the channel offers it *and* the archetype allows it.
///
/// Kept as a test rather than a loader check because the loader cannot know the
/// generator's channel set — but the pack's own channel list is the authority, so
/// the matrix is checked here, where both sides are visible.
#[test]
fn every_archetype_can_name_every_channel() {
    let pack = ContentPack::embedded().expect("loads");
    let naming = pack.naming_rules();
    assert_eq!(
        naming.channels.len(),
        5,
        "the channel set is part of the contract"
    );

    for (archetype, allowed) in &naming.archetype_patterns {
        for (channel, rule) in &naming.channels {
            let usable = rule
                .pattern_ids
                .iter()
                .filter(|id| allowed.contains(id))
                .count();
            assert!(
                usable > 0,
                "archetype `{archetype}` cannot name channel `{}`: it allows {allowed:?} \
                 but the channel offers {:?}, so the intersection is empty",
                channel.as_str(),
                rule.pattern_ids
            );
        }
    }
}

/// Every pattern named by the pack must exist, and `used_for` must agree with the
/// channel lists that name it — a pattern listed for a channel it does not serve
/// would be silently unreachable.
#[test]
fn naming_references_are_closed_and_consistent() {
    let pack = ContentPack::embedded().expect("loads");
    let naming = pack.naming_rules();

    for (archetype, allowed) in &naming.archetype_patterns {
        for id in allowed {
            assert!(
                pack.pattern(id).is_some(),
                "archetype `{archetype}` names missing pattern `{id}`"
            );
        }
    }

    for (channel, rule) in &naming.channels {
        for id in &rule.pattern_ids {
            let pattern = pack.pattern(id).unwrap_or_else(|| {
                panic!(
                    "channel `{}` names missing pattern `{id}`",
                    channel.as_str()
                )
            });
            assert!(
                pattern.used_for.contains(channel),
                "pattern `{id}` is listed for channel `{}` but its used_for is {:?}",
                channel.as_str(),
                pattern.used_for
            );
        }
    }
}

/// The material-layer tables are part of the pack, and the simulator now reads the
/// catalogue out of the world instead of out of the binary, so their size and order are
/// part of the contract: `GoodId` numbers are what a saved world stores.
#[test]
fn the_pack_carries_the_material_tables_in_id_order() {
    let pack = ContentPack::embedded().expect("loads");

    assert_eq!(pack.goods().len(), 28, "the built-in catalogue is 28 goods");
    assert_eq!(pack.recipes().len(), 9, "nine recipes are reachable");
    assert_eq!(pack.works().len(), 9, "six buildings and three vehicles");
    assert_eq!(
        pack.breeds().len(),
        5,
        "five breeds: cattle, sheep, pig, chicken, horse"
    );
    assert_eq!(pack.crops().len(), 7, "seven crops");

    for (index, good) in pack.goods().iter().enumerate() {
        assert_eq!(
            usize::from(good.id),
            index,
            "goods must be listed in id order; {} is at position {index}",
            good.code
        );
        assert_eq!(
            pack.good(good.id).map(|found| found.code.as_str()),
            Some(good.code.as_str())
        );
    }
    let tables = [
        pack.recipes()
            .iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
        pack.works()
            .iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
        pack.breeds()
            .iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
        pack.crops()
            .iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
    ];
    for table in tables {
        let mut sorted = table.clone();
        sorted.sort_unstable();
        assert_eq!(table, sorted, "every table must be listed in id order");
        let unique = sorted
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert_eq!(sorted.len(), unique, "ids must be unique");
    }

    let material = pack.material_rules();
    assert_eq!(material.field_yield_bp_by_season.len(), 4);
    assert!(material.parcel_area_cap_bp <= 10_000);
}

/// A crop names the climates it grows in, and those names have to be the climate codes
/// the biosphere already uses, otherwise a field could be sown where nothing can grow.
#[test]
fn crops_only_name_climates_the_biosphere_knows() {
    let pack = ContentPack::embedded().expect("loads");
    for crop in pack.crops() {
        assert!(
            !crop.climate_tags.is_empty(),
            "crop {} grows nowhere",
            crop.code
        );
        for tag in &crop.climate_tags {
            assert!(
                pack.biosphere_rules()
                    .climate_codes
                    .iter()
                    .any(|code| code.as_str() == tag),
                "crop {} names unknown climate {tag}",
                crop.code
            );
        }
    }
}

/// Builds the pack from disk with one document rewritten, so a bad table can be fed to the
/// validator without a second copy of the content on disk.
fn parse_with(
    path: &str,
    edit: impl Fn(&mut serde_json::Value),
) -> Result<ContentPack, ContentError> {
    ContentPack::parse(|relative| {
        let text = read_doc(relative)?;
        if relative != path {
            return Ok(text);
        }
        let mut document: serde_json::Value =
            serde_json::from_str(&text).expect("the honest document parses");
        edit(&mut document);
        Ok(serde_json::to_string(&document).expect("the edited document serialises"))
    })
}

/// A recipe that consumes a good nobody defined would run forever against a missing ledger.
#[test]
fn a_recipe_that_names_a_missing_good_is_refused() {
    let error = parse_with("templates/recipes.json", |document| {
        document["recipes"][0]["inputs"][0]["good"] = serde_json::json!(9_999);
    })
    .expect_err("a recipe naming an unknown good must be refused");
    match error {
        ContentError::Structure { path, reason } => {
            assert_eq!(path, "templates/recipes.json");
            assert!(
                reason.contains("unknown good"),
                "unexpected reason: {reason}"
            );
        }
        other => panic!("expected a structure error, got {other:?}"),
    }
}

/// A chain that produces a good out of itself would violate conservation, so it is refused
/// at load time rather than discovered as an infinite run.
#[test]
fn a_recipe_that_feeds_itself_is_refused() {
    let error = parse_with("templates/recipes.json", |document| {
        // Milling becomes grain -> grain: the grain good is now produced from itself.
        document["recipes"][0]["inputs"][0]["good"] = serde_json::json!(0);
        document["recipes"][0]["output"]["good"] = serde_json::json!(0);
    })
    .expect_err("a self-feeding recipe must be refused");
    match error {
        ContentError::Structure { path, reason } => {
            assert_eq!(path, "templates/recipes.json");
            assert!(
                reason.contains("produced from itself"),
                "unexpected reason: {reason}"
            );
        }
        other => panic!("expected a structure error, got {other:?}"),
    }
}

/// `rules` 段是可选的：现在仓库里这份内容没有它，读出来每个字段都是 `None`，
/// 所以物化时会退回默认规则（JOB-0114）。
#[test]
fn the_rules_section_is_optional() {
    let pack = ContentPack::embedded().expect("loads");
    let section = pack.material_rules().rules.clone();
    assert!(
        section.ticks_per_day.is_none(),
        "the shipped pack states no rules yet"
    );
    assert!(section.hunger_per_tick_bp.is_none());
    assert!(section.default_tax_bp.is_none());
    assert!(section.days_per_year.is_none());
    assert!(section.extraction_daily_yield.is_none());
}

/// 写了 `rules` 段时，写了的项就是写下的数，没写的项仍是 `None`（物化时被默认值补上）。
#[test]
fn a_rules_section_keeps_what_the_pack_says() {
    let pack = parse_with("rules/material.json", |document| {
        document["rules"] = serde_json::json!({
            "ticks_per_day": 48,
            "hunger_per_tick_bp": 75,
            "extraction_daily_yield": { "stone": 12 },
        });
    })
    .expect("a partial rules section must load");
    let section = pack.material_rules().rules.clone();
    assert_eq!(section.ticks_per_day, Some(48));
    assert_eq!(section.hunger_per_tick_bp, Some(75));
    assert_eq!(
        section
            .extraction_daily_yield
            .as_ref()
            .and_then(|table| table.stone),
        Some(12)
    );
    // 没写的仍然是 `None`：缺省不影响旧包。
    assert!(section.days_per_year.is_none());
    assert_eq!(
        section
            .extraction_daily_yield
            .as_ref()
            .and_then(|table| table.fish),
        None
    );
}

/// 明显写错的规则在装载期就被拒绝，而不是等到模拟里除以零或把份额算成负数（JOB-0114）。
#[test]
fn rules_that_are_obviously_wrong_are_refused() {
    let cases: [(&str, serde_json::Value); 5] = [
        ("ticks_per_day", serde_json::json!(0)),
        ("days_per_year", serde_json::json!(0)),
        ("default_tax_bp", serde_json::json!(10_001)),
        ("max_eat_grams", serde_json::json!(0)),
        ("extraction_max_workers", serde_json::json!(0)),
    ];
    for (field, value) in cases {
        let error = parse_with("rules/material.json", |document| {
            let mut section = serde_json::Map::new();
            section.insert(field.to_owned(), value.clone());
            document["rules"] = serde_json::Value::Object(section);
        })
        .unwrap_err();
        match error {
            ContentError::Structure { path, reason } => {
                assert_eq!(path, "rules/material.json", "for {field}");
                assert!(
                    reason.contains(field),
                    "{field} was refused, but the reason does not name it: {reason}"
                );
            }
            other => panic!("expected a structure error for {field}, got {other:?}"),
        }
    }
}

/// JOB-0120 搬进来的八类规则同样在装载期就挡住明显写错的数。
///
/// 这些字段的共同点是：写错不会报错，只会让内核算出一个荒谬的结果（负工资、零头数、
/// 育龄窗口反了、抽签区间抽不出人）。所以宁可在这里拒绝，也不让世界跑起来才奇怪。
#[test]
fn the_second_batch_of_rules_is_refused_when_it_is_obviously_wrong() {
    // 单独就能看出错的那些：零基数、超份额、负数。
    let alone: [(&str, serde_json::Value); 5] = [
        ("breeding_residents", serde_json::json!(0)),
        ("fertile_from_years", serde_json::json!(0)),
        ("herd_capacity_divisor", serde_json::json!(0)),
        ("corruption_probability_bp", serde_json::json!(10_001)),
        ("wage_base_weight", serde_json::json!(-1)),
    ];
    for (field, value) in alone {
        assert_rule_refused(field, value, None);
    }
    // 要靠另一半才看得出「区间反了」的那些。
    assert_rule_refused(
        "corruption_min_amount",
        serde_json::json!(60),
        Some(("corruption_max_amount", serde_json::json!(50))),
    );
    assert_rule_refused(
        "migration_max_beings",
        serde_json::json!(5),
        Some(("migration_min_beings", serde_json::json!(10))),
    );
}

/// 断言某条规则写错后在装载期被拒，且报错信息里点得出这条规则的名字。
fn assert_rule_refused(
    field: &str,
    value: serde_json::Value,
    counterpart: Option<(&str, serde_json::Value)>,
) {
    let error = parse_with("rules/material.json", |document| {
        let mut section = serde_json::Map::new();
        if let Some((other, other_value)) = &counterpart {
            section.insert((*other).to_owned(), other_value.clone());
        }
        section.insert(field.to_owned(), value.clone());
        document["rules"] = serde_json::Value::Object(section);
    })
    .unwrap_err();
    match error {
        ContentError::Structure { path, reason } => {
            assert_eq!(path, "rules/material.json", "for {field}");
            assert!(
                reason.contains(field),
                "{field} was refused, but the reason does not name it: {reason}"
            );
        }
        other => panic!("expected a structure error for {field}, got {other:?}"),
    }
}
/// 八类规则在内容包里写了什么，物化时就该读进世界什么（JOB-0120）。
///
/// 这条守的是「规则真的从包里来」：只要有一项没接上，世界仍会拿默认值跑，
/// 而作者以为自己改了。
#[test]
fn the_second_batch_of_rules_reaches_the_world_rules() {
    let pack = parse_with("rules/material.json", |document| {
        document["rules"] = serde_json::json!({
            "breeding_residents": 3,
            "fertile_from_years": 18,
            "fertile_to_years": 45,
            "herd_capacity_divisor": 250,
            "corruption_probability_bp": 0,
            "relief_grant": 40,
            "wage_base_weight": 500,
            "migration_return_cooldown_days": 9
        });
    })
    .expect("the pack must load");
    let rules = &pack.material_rules().rules;
    assert_eq!(rules.breeding_residents, Some(3));
    assert_eq!(rules.fertile_from_years, Some(18));
    assert_eq!(rules.fertile_to_years, Some(45));
    assert_eq!(rules.herd_capacity_divisor, Some(250));
    assert_eq!(rules.corruption_probability_bp, Some(0));
    assert_eq!(rules.relief_grant, Some(40));
    assert_eq!(rules.wage_base_weight, Some(500));
    assert_eq!(rules.migration_return_cooldown_days, Some(9));
}

/// `rules` 段里的键名拼错必须被拒绝，而不是静默忽略：静默忽略会让内容作者以为改生效了。
#[test]
fn a_misspelt_rule_key_is_refused() {
    let error = parse_with("rules/material.json", |document| {
        document["rules"] = serde_json::json!({ "tick_per_day": 48 });
    })
    .unwrap_err();
    assert!(
        matches!(error, ContentError::Parse { .. }),
        "expected a parse error for an unknown key, got {error:?}"
    );
}

// ---- 命名规则预设（JOB-0121） ----

/// 内置包必须提供两套预设：`standard` 是原样默认，`harsh` 是明显更狠的一档。
///
/// 这条钉的是「内容真的写进了包」：预设是数据，改了内容而没改这里，说明有人动了
/// `templates/rulesets.json` 却没想过对界面与命令行意味着什么。
#[test]
fn 内置包带标准与严酷两套命名预设() {
    let pack = ContentPack::embedded().expect("loads");
    let ids: Vec<&str> = pack.rulesets().iter().map(|set| set.id.as_str()).collect();
    assert_eq!(ids, vec!["standard", "harsh"], "预设按文件顺序排列");
    let names: Vec<&str> = pack
        .rulesets()
        .iter()
        .map(|set| set.name_zh.as_str())
        .collect();
    assert_eq!(names, vec!["标准", "严酷"]);

    let standard = pack.ruleset("standard").expect("standard");
    // 空 `rules` 段就是「一项都不覆盖」，所以标准预设一个字段都不该写。
    assert_eq!(standard.rules, world_content::RulesSection::default());

    let harsh = pack.ruleset("harsh").expect("harsh");
    // 饥饿翻倍（50 → 100），一次赈济减半（20 → 10）：与默认值必须真的不同。
    assert_eq!(harsh.rules.hunger_per_tick_bp, Some(100));
    assert_eq!(harsh.rules.relief_grant, Some(10));
    assert!(harsh.rules.ticks_per_day.is_none(), "没写的项仍是 None");
}

/// 按编号取预设：取得到就是那套，取不到就是 `None`（上层据此报「找不到这套规则」）。
#[test]
fn 命名预设按编号取得到() {
    let pack = ContentPack::embedded().expect("loads");
    assert!(pack.ruleset("standard").is_some());
    assert!(pack.ruleset("harsh").is_some());
    assert!(pack.ruleset("Harsh").is_none(), "编号区分大小写");
    assert!(pack.ruleset("").is_none());
    assert!(pack.ruleset("harsh ").is_none());
}

/// 没有 `templates/rulesets.json` 的内容包照常加载：预设是可选能力，不是新的必填项。
#[test]
fn 没有预设文档的内容包照常加载() {
    // 造一个「旧包」：manifest 不登记预设文档，读取器也没有那份文件。
    let pack = ContentPack::parse(|relative| {
        if relative == "manifest.json" {
            let text = read_doc(relative)?;
            let mut manifest: serde_json::Value =
                serde_json::from_str(&text).expect("manifest parses");
            let files = manifest["files"].as_array_mut().expect("files is a list");
            files.retain(|file| file["path"] != serde_json::json!(RULESETS_DOCUMENT));
            return Ok(serde_json::to_string(&manifest).expect("manifest serialises"));
        }
        if relative == RULESETS_DOCUMENT {
            return Err(ContentError::MissingFile {
                path: relative.to_owned(),
            });
        }
        read_doc(relative)
    })
    .expect("a pack without the optional document must still load");

    assert!(pack.rulesets().is_empty(), "没有预设就是空列表");
    assert!(pack.ruleset("harsh").is_none());
    // 其余文档照常可用：少了预设不该影响别的表。
    assert_eq!(
        pack.goods().len(),
        ContentPack::embedded().expect("loads").goods().len()
    );
}

/// 预设编号只认小写字母、数字与连字符，且不超过 32 字节。
///
/// 这些编号会被写进世界状态、命令行与界面，所以能在装载期挡住的就不留给运行期。
#[test]
fn 预设编号不合法会被拒绝() {
    let overlong = "a".repeat(RULESET_ID_MAX_BYTES + 1);
    for bad in [
        "Harsh",
        "har sh",
        "-harsh",
        "harsh-",
        "严酷",
        overlong.as_str(),
    ] {
        let error = parse_with(RULESETS_DOCUMENT, |document| {
            document["rulesets"][1]["id"] = serde_json::json!(bad);
        })
        .expect_err("an illegal ruleset id must be refused");
        match error {
            ContentError::Structure { path, reason } => {
                assert_eq!(path, RULESETS_DOCUMENT, "for {bad:?}");
                assert!(
                    reason.contains("ruleset id"),
                    "{bad:?} was refused, but the reason does not say why: {reason}"
                );
            }
            other => panic!("expected a structure error for {bad:?}, got {other:?}"),
        }
    }
}

/// 同一个编号出现两次会被拒绝：上层按编号取规则，重复等于悄悄丢掉一套。
#[test]
fn 重复的预设编号会被拒绝() {
    let error = parse_with(RULESETS_DOCUMENT, |document| {
        document["rulesets"][1]["id"] = serde_json::json!("standard");
    })
    .expect_err("duplicate ruleset ids must be refused");
    match error {
        ContentError::Structure { path, reason } => {
            assert_eq!(path, RULESETS_DOCUMENT);
            assert!(reason.contains("重复"), "unexpected reason: {reason}");
            assert!(reason.contains("standard"), "unexpected reason: {reason}");
        }
        other => panic!("expected a structure error, got {other:?}"),
    }
}

/// 预设里的 `rules` 段与 `rules/material.json` 的 `rules` 段同一套校验，报错要指出是哪一套。
#[test]
fn 预设的规则段写错会被拒绝并指出是哪一套() {
    let error = parse_with(RULESETS_DOCUMENT, |document| {
        document["rulesets"][1]["rules"]["ticks_per_day"] = serde_json::json!(0);
    })
    .expect_err("an obviously wrong rule inside a ruleset must be refused");
    match error {
        ContentError::Structure { path, reason } => {
            assert_eq!(path, RULESETS_DOCUMENT);
            assert!(
                reason.contains("harsh"),
                "reason must name the ruleset: {reason}"
            );
            assert!(
                reason.contains("ticks_per_day"),
                "reason must name the field: {reason}"
            );
        }
        other => panic!("expected a structure error, got {other:?}"),
    }
}

/// 中文名空白的预设选不出来（界面上会是一行没有名字的单选）。
#[test]
fn 预设名称为空会被拒绝() {
    let error = parse_with(RULESETS_DOCUMENT, |document| {
        document["rulesets"][1]["name_zh"] = serde_json::json!("   ");
    })
    .expect_err("a blank ruleset name must be refused");
    match error {
        ContentError::Structure { path, reason } => {
            assert_eq!(path, RULESETS_DOCUMENT);
            assert!(reason.contains("name_zh"), "unexpected reason: {reason}");
        }
        other => panic!("expected a structure error, got {other:?}"),
    }
}

/// 预设里出现未知键会被拒绝：静默忽略会让内容作者以为某个字段改了。
#[test]
fn 预设里的未知键会被拒绝() {
    let error = parse_with(RULESETS_DOCUMENT, |document| {
        document["rulesets"][1]["description"] = serde_json::json!("多余的一栏");
    })
    .expect_err("an unknown key inside a ruleset must be refused");
    assert!(
        matches!(error, ContentError::Parse { .. }),
        "expected a parse error for an unknown key, got {error:?}"
    );
}
