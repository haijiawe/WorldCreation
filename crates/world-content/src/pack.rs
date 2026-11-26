//! Loading the pack: from the filesystem (development) or from the binary (shipped).
//!
//! # Why two paths
//!
//! `assets/content` is authored data, not code, so it must be loadable without a
//! rebuild while a content author iterates: that is [`ContentPack::load_from_dir`].
//! A shipped build must not depend on a directory that a user can edit, so the
//! release path embeds the same bytes with `include_str!` and parses them once
//! ([`ContentPack::embedded`]). Both paths run the **same** validation, so a pack
//! that loads in development cannot fail to load in production for a different
//! reason than "the embedded copy is stale", which the build enforces.
//!
//! # What is checked here, and what is not
//!
//! Checked: JSON shape (via `deny_unknown_fields`), `dataset_version` agreement
//! between the manifest and every document, manifest-listed byte lengths, and the
//! structural table-size invariants the generator relies on (matrix dimensions,
//! pattern references, archetype uniqueness).
//!
//! Not checked: SHA-256 of each file. That belongs to CI
//! (`tools/dev/boundary-check --check-assets`), because it is a property of the
//! pack as committed, not of a single load.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use world_domain::DatasetVersion;

use crate::error::ContentError;
use crate::model::{
    ArchetypeTemplate, BiosphereRules, BreedTemplate, BreedsCatalog, ChannelId, ChannelRule,
    CropTemplate, CropsCatalog, GoodTemplate, GoodsCatalog, Manifest, ManifestFile, MaterialRules,
    NamePattern, NamePatterns, NamingRules, RecipeCatalog, RecipeTemplate, RulesSection,
    RulesetCatalog, RulesetTemplate, SpeciesCatalog, SpeciesTemplate, Syllables, WorkTemplate,
    WorksCatalog, WorldTemplates,
};

/// Paths the pack must list, relative to its root.
pub const REQUIRED_DOCUMENTS: [&str; 13] = [
    "manifest.json",
    "names/patterns.json",
    "names/syllables.json",
    "rules/biosphere.json",
    "rules/material.json",
    "rules/naming.json",
    "templates/breeds.json",
    "templates/crops.json",
    "templates/goods.json",
    "templates/recipes.json",
    "templates/species.json",
    "templates/works.json",
    "templates/world.json",
];

/// 命名规则预设的文档路径（JOB-0121）。
///
/// 它刻意**不在** [`REQUIRED_DOCUMENTS`] 里：预设是可选能力，没有这份文档的内容包照样能
/// 建世界；只有 manifest 登记了它，加载器才会去读。
pub const RULESETS_DOCUMENT: &str = "templates/rulesets.json";

/// 一套预设 `id` 的字节上限（JOB-0121）。
///
/// 32 字节足够写出 `harsh-winter` 这样的名字，又短到能安全地印在命令行、日志与界面里；
/// 它也是这套 id 唯一要守的长度约定，与内容包名（64 字节）刻意不同。
pub const RULESET_ID_MAX_BYTES: usize = 32;

/// Where a pack came from.
///
/// The distinction is recorded in every world the pack generates
/// (`WorldMeta.content_origin`), so a save can say whether it was born from the
/// content compiled into the binary or from a pack a user wrote (JOB-0095).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentOrigin {
    /// `assets/content`, `include_str!`-ed into the binary.
    Builtin,
    /// A directory the user pointed at.
    User,
}

/// A loaded, validated content pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentPack {
    manifest: Manifest,
    origin: ContentOrigin,
    world: WorldTemplates,
    species: SpeciesCatalog,
    biosphere: BiosphereRules,
    naming: NamingRules,
    patterns: NamePatterns,
    syllables: Syllables,
    goods: GoodsCatalog,
    recipes: RecipeCatalog,
    works: WorksCatalog,
    breeds: BreedsCatalog,
    crops: CropsCatalog,
    material: MaterialRules,
    /// 命名规则预设目录（JOB-0121）；内容包没写这份文档时是空目录。
    rulesets: RulesetCatalog,
    /// `archetype` id to index in [`WorldTemplates::archetypes`].
    archetype_index: BTreeMap<String, usize>,
    /// Pattern id to index in [`NamePatterns::patterns`].
    pattern_index: BTreeMap<String, usize>,
    /// Good id to index in [`GoodsCatalog::goods`].
    good_index: BTreeMap<u16, usize>,
    /// Recipe id to index in [`RecipeCatalog::recipes`].
    recipe_index: BTreeMap<u16, usize>,
    /// Work id to index in [`WorksCatalog::works`].
    work_index: BTreeMap<u16, usize>,
    /// Breed id to index in [`BreedsCatalog::breeds`].
    breed_index: BTreeMap<u16, usize>,
    /// Crop id to index in [`CropsCatalog::crops`].
    crop_index: BTreeMap<u16, usize>,
    /// 预设 id to index in [`RulesetCatalog::rulesets`]（JOB-0121）。
    ruleset_index: BTreeMap<String, usize>,
}

impl ContentPack {
    /// The pack compiled into this binary.
    ///
    /// The bytes are `include_str!`-ed from `assets/content`, so a release build
    /// cannot ship without a pack, and the parse happens once per process.
    ///
    /// # Errors
    ///
    /// Whatever [`Self::parse`] reports. A failure here means the repository's own
    /// content is invalid, which the test suite also checks; it is not a runtime
    /// condition a user can cause.
    pub fn embedded() -> Result<&'static ContentPack, ContentError> {
        static EMBEDDED: OnceLock<Result<ContentPack, ContentError>> = OnceLock::new();
        match EMBEDDED.get_or_init(Self::parse_embedded) {
            Ok(pack) => Ok(pack),
            Err(error) => Err(error.clone()),
        }
    }

    /// Loads the pack from `root` (the directory holding `manifest.json`).
    ///
    /// # Errors
    ///
    /// [`ContentError::Io`] when a listed file cannot be read,
    /// [`ContentError::MissingFile`] when it is absent, plus everything
    /// [`Self::parse`] can report.
    pub fn load_from_dir(root: &Path) -> Result<ContentPack, ContentError> {
        let mut pack = Self::parse(|relative| {
            let path = root.join(relative);
            std::fs::read_to_string(&path).map_err(|error| ContentError::Io {
                path: relative.to_owned(),
                reason: error.to_string(),
            })
        })?;
        pack.origin = ContentOrigin::User;
        Ok(pack)
    }

    /// Parses a pack through an injectable reader.
    ///
    /// # Errors
    ///
    /// Any [`ContentError`]: a document that is absent from the reader, that is not
    /// valid JSON for its shape, whose `dataset_version` disagrees with the
    /// manifest, or whose tables do not line up.
    pub fn parse(
        read: impl Fn(&str) -> Result<String, ContentError>,
    ) -> Result<ContentPack, ContentError> {
        let manifest: Manifest = parse_document(&read, "manifest.json")?;
        if manifest.dataset_version == 0 {
            return Err(ContentError::ZeroDatasetVersion);
        }
        for required in REQUIRED_DOCUMENTS {
            if required != "manifest.json"
                && !manifest.files.iter().any(|file| file.path == required)
            {
                return Err(ContentError::UnlistedDocument {
                    path: required.to_owned(),
                });
            }
        }

        let world: WorldTemplates = parse_document(&read, "templates/world.json")?;
        let species: SpeciesCatalog = parse_document(&read, "templates/species.json")?;
        let biosphere: BiosphereRules = parse_document(&read, "rules/biosphere.json")?;
        let naming: NamingRules = parse_document(&read, "rules/naming.json")?;
        let patterns: NamePatterns = parse_document(&read, "names/patterns.json")?;
        let syllables: Syllables = parse_document(&read, "names/syllables.json")?;
        let goods: GoodsCatalog = parse_document(&read, "templates/goods.json")?;
        let recipes: RecipeCatalog = parse_document(&read, "templates/recipes.json")?;
        let works: WorksCatalog = parse_document(&read, "templates/works.json")?;
        let breeds: BreedsCatalog = parse_document(&read, "templates/breeds.json")?;
        let crops: CropsCatalog = parse_document(&read, "templates/crops.json")?;
        let material: MaterialRules = parse_document(&read, "rules/material.json")?;
        // 预设文档是**可选**的：只有 manifest 登记了才去读。于是没有这份文档的旧内容包
        // 照常加载，只是「没有可选规则」——与写了空数组是同一件事（JOB-0121）。
        let rulesets: RulesetCatalog = if manifest
            .files
            .iter()
            .any(|file| file.path == RULESETS_DOCUMENT)
        {
            parse_document(&read, RULESETS_DOCUMENT)?
        } else {
            RulesetCatalog::empty(manifest.dataset_version)
        };

        let expected = manifest.dataset_version;
        for (path, found) in [
            ("templates/world.json", world.dataset_version),
            ("templates/species.json", species.dataset_version),
            ("rules/biosphere.json", biosphere.dataset_version),
            ("rules/naming.json", naming.dataset_version),
            ("names/patterns.json", patterns.dataset_version),
            ("names/syllables.json", syllables.dataset_version),
            ("templates/goods.json", goods.dataset_version),
            ("templates/recipes.json", recipes.dataset_version),
            ("templates/works.json", works.dataset_version),
            ("templates/breeds.json", breeds.dataset_version),
            ("templates/crops.json", crops.dataset_version),
            ("rules/material.json", material.dataset_version),
            (RULESETS_DOCUMENT, rulesets.dataset_version),
        ] {
            if found != expected {
                return Err(ContentError::DatasetVersionMismatch {
                    path: path.to_owned(),
                    expected,
                    found,
                });
            }
        }

        let mut archetype_index = BTreeMap::new();
        for (index, archetype) in world.archetypes.iter().enumerate() {
            if archetype_index
                .insert(archetype.archetype.clone(), index)
                .is_some()
            {
                return Err(ContentError::Structure {
                    path: "templates/world.json".to_owned(),
                    reason: format!("duplicate archetype id {:?}", archetype.archetype),
                });
            }
        }

        let mut pattern_index = BTreeMap::new();
        for (index, pattern) in patterns.patterns.iter().enumerate() {
            if pattern_index.insert(pattern.id.clone(), index).is_some() {
                return Err(ContentError::Structure {
                    path: "names/patterns.json".to_owned(),
                    reason: format!("duplicate pattern id {:?}", pattern.id),
                });
            }
        }

        let good_index = index_by_id("templates/goods.json", &goods.goods, |good| good.id)?;
        let recipe_index = index_by_id("templates/recipes.json", &recipes.recipes, |recipe| {
            recipe.id
        })?;
        let work_index = index_by_id("templates/works.json", &works.works, |work| work.id)?;
        let breed_index = index_by_id("templates/breeds.json", &breeds.breeds, |breed| breed.id)?;
        let crop_index = index_by_id("templates/crops.json", &crops.crops, |crop| crop.id)?;

        // 预设 id 是字符串，所以另建一张表；重复 id 由 `validate_rulesets` 拒绝，这里只建
        // 「id → 下标」，好让上层按 id 一次取到那套规则。
        let mut ruleset_index = BTreeMap::new();
        for (index, ruleset) in rulesets.rulesets.iter().enumerate() {
            ruleset_index.insert(ruleset.id.clone(), index);
        }

        let pack = ContentPack {
            manifest,
            origin: ContentOrigin::Builtin,
            world,
            species,
            biosphere,
            naming,
            patterns,
            syllables,
            goods,
            recipes,
            works,
            breeds,
            crops,
            material,
            rulesets,
            archetype_index,
            pattern_index,
            good_index,
            recipe_index,
            work_index,
            breed_index,
            crop_index,
            ruleset_index,
        };
        pack.validate_structure()?;
        Ok(pack)
    }

    /// Where this pack came from.
    #[must_use]
    pub fn content_origin(&self) -> ContentOrigin {
        self.origin
    }

    /// The manifest, including the per-file hashes CI verifies.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The pack's `dataset_version`, as a domain newtype.
    #[must_use]
    pub fn dataset_version(&self) -> DatasetVersion {
        DatasetVersion::new(self.manifest.dataset_version)
    }

    /// The manifest's `content_hash`.
    #[must_use]
    pub fn content_hash(&self) -> &str {
        &self.manifest.content_hash
    }

    /// Every archetype, in file order.
    #[must_use]
    pub fn archetypes(&self) -> &[ArchetypeTemplate] {
        &self.world.archetypes
    }

    /// The archetype with this id, if the pack has it.
    #[must_use]
    pub fn archetype(&self, id: &str) -> Option<&ArchetypeTemplate> {
        self.archetype_index
            .get(id)
            .map(|index| &self.world.archetypes[*index])
    }

    /// Every species template, in file order.
    #[must_use]
    pub fn species_templates(&self) -> &[SpeciesTemplate] {
        &self.species.species_templates
    }

    /// The species template with this id, if the pack has it.
    #[must_use]
    pub fn species_template(&self, id: &str) -> Option<&SpeciesTemplate> {
        self.species
            .species_templates
            .iter()
            .find(|template| template.id == id)
    }

    /// The food-web rules.
    #[must_use]
    pub fn biosphere_rules(&self) -> &BiosphereRules {
        &self.biosphere
    }

    /// The naming rules.
    #[must_use]
    pub fn naming_rules(&self) -> &NamingRules {
        &self.naming
    }

    /// Every naming pattern, in file order.
    #[must_use]
    pub fn patterns(&self) -> &[NamePattern] {
        &self.patterns.patterns
    }

    /// The pattern with this id, if the pack has it.
    #[must_use]
    pub fn pattern(&self, id: &str) -> Option<&NamePattern> {
        self.pattern_index
            .get(id)
            .map(|index| &self.patterns.patterns[*index])
    }

    /// The channel rule for `channel`.
    #[must_use]
    pub fn channel(&self, channel: ChannelId) -> Option<&ChannelRule> {
        self.naming.channels.get(&channel)
    }

    /// The syllable inventory.
    #[must_use]
    pub fn syllables(&self) -> &Syllables {
        &self.syllables
    }

    /// Pattern ids allowed for `channel`, resolved against the pack.
    ///
    /// Unknown ids are dropped rather than failing: the loader has already proven
    /// every referenced id exists (see [`Self::validate_structure`]), so a miss here
    /// would be a bug, and dropping keeps the accessor total for the generator.
    #[must_use]
    pub fn channel_patterns(&self, channel: ChannelId) -> Vec<&NamePattern> {
        match self.channel(channel) {
            Some(rule) => rule
                .pattern_ids
                .iter()
                .filter_map(|id| self.pattern(id))
                .collect(),
            None => Vec::new(),
        }
    }

    /// Every good, in ascending id order.
    #[must_use]
    pub fn goods(&self) -> &[GoodTemplate] {
        &self.goods.goods
    }

    /// The good with this id, if the pack has it.
    #[must_use]
    pub fn good(&self, id: u16) -> Option<&GoodTemplate> {
        self.good_index
            .get(&id)
            .map(|index| &self.goods.goods[*index])
    }

    /// Every recipe, in ascending id order.
    #[must_use]
    pub fn recipes(&self) -> &[RecipeTemplate] {
        &self.recipes.recipes
    }

    /// The recipe with this id, if the pack has it.
    #[must_use]
    pub fn recipe(&self, id: u16) -> Option<&RecipeTemplate> {
        self.recipe_index
            .get(&id)
            .map(|index| &self.recipes.recipes[*index])
    }

    /// Every building and vehicle, in ascending id order.
    #[must_use]
    pub fn works(&self) -> &[WorkTemplate] {
        &self.works.works
    }

    /// The work with this id, if the pack has it.
    #[must_use]
    pub fn work(&self, id: u16) -> Option<&WorkTemplate> {
        self.work_index
            .get(&id)
            .map(|index| &self.works.works[*index])
    }

    /// Every domestic breed, in ascending id order.
    #[must_use]
    pub fn breeds(&self) -> &[BreedTemplate] {
        &self.breeds.breeds
    }

    /// The breed with this id, if the pack has it.
    #[must_use]
    pub fn breed(&self, id: u16) -> Option<&BreedTemplate> {
        self.breed_index
            .get(&id)
            .map(|index| &self.breeds.breeds[*index])
    }

    /// Every crop, in ascending id order.
    #[must_use]
    pub fn crops(&self) -> &[CropTemplate] {
        &self.crops.crops
    }

    /// The crop with this id, if the pack has it.
    #[must_use]
    pub fn crop(&self, id: u16) -> Option<&CropTemplate> {
        self.crop_index
            .get(&id)
            .map(|index| &self.crops.crops[*index])
    }

    /// The material-layer numbers.
    #[must_use]
    pub fn material_rules(&self) -> &MaterialRules {
        &self.material
    }

    /// 这个内容包提供的命名规则预设，按文件顺序（JOB-0121）。
    ///
    /// 内容包没写 `templates/rulesets.json` 时返回空切片——「没有预设」与「预设为空」
    /// 在调用方看来是同一件事，不必区分。
    #[must_use]
    pub fn rulesets(&self) -> &[RulesetTemplate] {
        &self.rulesets.rulesets
    }

    /// 按 id 取一套预设，没有就返回 `None`（JOB-0121）。
    #[must_use]
    pub fn ruleset(&self, id: &str) -> Option<&RulesetTemplate> {
        self.ruleset_index
            .get(id)
            .map(|index| &self.rulesets.rulesets[*index])
    }

    /// Table-size invariants the generator relies on.
    ///
    /// A matrix whose row count does not match its code list would make L4 read the
    /// wrong column instead of failing; so the pack is rejected here, once.
    fn validate_structure(&self) -> Result<(), ContentError> {
        let rules = &self.biosphere;
        let structure = |path: &str, reason: String| ContentError::Structure {
            path: path.to_owned(),
            reason,
        };

        if rules.climate_codes.is_empty() {
            return Err(structure(
                "rules/biosphere.json",
                "climate_codes is empty".to_owned(),
            ));
        }
        if rules.species_count_by_climate.len() != rules.climate_codes.len() {
            return Err(structure(
                "rules/biosphere.json",
                format!(
                    "species_count_by_climate has {} entries but climate_codes has {}",
                    rules.species_count_by_climate.len(),
                    rules.climate_codes.len()
                ),
            ));
        }
        if rules.diet_prey_matrix.len() != rules.diet_codes.len() {
            return Err(structure(
                "rules/biosphere.json",
                format!(
                    "diet_prey_matrix has {} rows but diet_codes has {}",
                    rules.diet_prey_matrix.len(),
                    rules.diet_codes.len()
                ),
            ));
        }
        if let Some((row, columns)) = rules
            .diet_prey_matrix
            .iter()
            .enumerate()
            .map(|(row, columns)| (row, columns.len()))
            .find(|(_, columns)| *columns != rules.prey_codes.len())
        {
            return Err(structure(
                "rules/biosphere.json",
                format!(
                    "diet_prey_matrix row {row} has {columns} columns but prey_codes has {}",
                    rules.prey_codes.len()
                ),
            ));
        }
        if rules.habitat_climate_compat.len() != rules.habitat_codes.len() {
            return Err(structure(
                "rules/biosphere.json",
                format!(
                    "habitat_climate_compat has {} rows but habitat_codes has {}",
                    rules.habitat_climate_compat.len(),
                    rules.habitat_codes.len()
                ),
            ));
        }
        if rules
            .habitat_climate_compat
            .iter()
            .any(|row| row.len() != rules.climate_codes.len())
        {
            return Err(structure(
                "rules/biosphere.json",
                "a habitat_climate_compat row does not have one column per climate code".to_owned(),
            ));
        }
        // Square over habitats: `[from][to] == 1` means a species whose home habitat
        // is `from` can forage in `to`. Both axes are `habitat_codes`.
        if rules.habitat_feeding_compat.len() != rules.habitat_codes.len()
            || rules
                .habitat_feeding_compat
                .iter()
                .any(|row| row.len() != rules.habitat_codes.len())
        {
            return Err(structure(
                "rules/biosphere.json",
                "habitat_feeding_compat must be square over habitat_codes".to_owned(),
            ));
        }
        if rules.trophic_codes.is_empty() {
            return Err(structure(
                "rules/biosphere.json",
                "trophic_codes is empty".to_owned(),
            ));
        }
        if rules.trophic_biomass_share_bp.len() != rules.trophic_codes.len() {
            return Err(structure(
                "rules/biosphere.json",
                "trophic_biomass_share_bp must have one entry per trophic code".to_owned(),
            ));
        }

        for (archetype, ids) in &self.naming.archetype_patterns {
            if self.archetype(archetype).is_none() {
                return Err(structure(
                    "rules/naming.json",
                    format!("archetype_patterns names unknown archetype {archetype:?}"),
                ));
            }
            for id in ids {
                if self.pattern(id).is_none() {
                    return Err(structure(
                        "rules/naming.json",
                        format!("archetype {archetype:?} references unknown pattern {id:?}"),
                    ));
                }
            }
        }
        for (channel, rule) in &self.naming.channels {
            for id in &rule.pattern_ids {
                if self.pattern(id).is_none() {
                    return Err(structure(
                        "rules/naming.json",
                        format!(
                            "channel {} references unknown pattern {id:?}",
                            channel.as_str()
                        ),
                    ));
                }
            }
        }

        if self.species.species_templates.is_empty() {
            return Err(structure(
                "templates/species.json",
                "species_templates is empty".to_owned(),
            ));
        }
        self.validate_material()?;

        for template in &self.species.species_templates {
            if template.size_grams.min > template.size_grams.max {
                return Err(structure(
                    "templates/species.json",
                    format!("size_grams.min exceeds max for {:?}", template.id),
                ));
            }
            if template.habitat_tags.is_empty() || template.biochemistries.is_empty() {
                return Err(structure(
                    "templates/species.json",
                    format!("{:?} declares no habitat or no biochemistry", template.id),
                ));
            }
        }

        Ok(())
    }

    /// The material layer's own tables: ids, cross-references, cycles, and the
    /// climate tags crops are allowed to name.
    fn validate_material(&self) -> Result<(), ContentError> {
        let structure = |path: &str, reason: String| ContentError::Structure {
            path: path.to_owned(),
            reason,
        };

        for good in self.goods() {
            if good.base <= 0 || good.target_stock <= 0 {
                return Err(structure(
                    "templates/goods.json",
                    format!("good {} has a non-positive base or target_stock", good.code),
                ));
            }
            if !matches!(good.category.as_str(), "raw" | "food" | "material" | "good") {
                return Err(structure(
                    "templates/goods.json",
                    format!(
                        "good {} has an unknown category {:?}",
                        good.code, good.category
                    ),
                ));
            }
            if good.nutrition_bp < 0 {
                return Err(structure(
                    "templates/goods.json",
                    format!("good {} has a negative nutrition", good.code),
                ));
            }
        }

        let known_good = |good: u16| self.good(good).is_some();
        let check_amounts = |path: &str, owner: &str, amounts: &[crate::model::GoodAmount]| {
            for amount in amounts {
                if !known_good(amount.good) {
                    return Err(structure(
                        path,
                        format!("{owner} names unknown good {}", amount.good),
                    ));
                }
                if amount.grams <= 0 {
                    return Err(structure(
                        path,
                        format!("{owner} names a non-positive amount"),
                    ));
                }
            }
            Ok(())
        };

        for recipe in self.recipes() {
            check_amounts(
                "templates/recipes.json",
                &format!("recipe {}", recipe.code),
                &recipe.inputs,
            )?;
            if !known_good(recipe.output.good) {
                return Err(structure(
                    "templates/recipes.json",
                    format!(
                        "recipe {} outputs unknown good {}",
                        recipe.code, recipe.output.good
                    ),
                ));
            }
            if recipe.per_ticks == 0 {
                return Err(structure(
                    "templates/recipes.json",
                    format!("recipe {} takes zero ticks", recipe.code),
                ));
            }
        }
        self.validate_recipe_graph()?;

        for work in self.works() {
            if !matches!(work.kind.as_str(), "building" | "dwelling" | "vehicle") {
                return Err(structure(
                    "templates/works.json",
                    format!("work {} has an unknown kind {:?}", work.code, work.kind),
                ));
            }
            check_amounts(
                "templates/works.json",
                &format!("work {}", work.code),
                &work.materials,
            )?;
        }

        for breed in self.breeds() {
            check_amounts(
                "templates/breeds.json",
                &format!("breed {}", breed.code),
                &breed.feed,
            )?;
            check_amounts(
                "templates/breeds.json",
                &format!("breed {}", breed.code),
                &breed.yields,
            )?;
            check_amounts(
                "templates/breeds.json",
                &format!("breed {}", breed.code),
                &breed.daily_yields,
            )?;
            if let Some(species) = &breed.species
                && self.species_template(species).is_none()
            {
                return Err(structure(
                    "templates/breeds.json",
                    format!(
                        "breed {} descends from unknown species {species:?}",
                        breed.code
                    ),
                ));
            }
        }

        for crop in self.crops() {
            for tag in &crop.climate_tags {
                if !self
                    .biosphere
                    .climate_codes
                    .iter()
                    .any(|code| code.as_str() == tag.as_str())
                {
                    return Err(structure(
                        "templates/crops.json",
                        format!("crop {} names unknown climate {tag:?}", crop.code),
                    ));
                }
            }
            check_amounts(
                "templates/crops.json",
                &format!("crop {}", crop.code),
                &crop.seed,
            )?;
            if !known_good(crop.harvest.good) {
                return Err(structure(
                    "templates/crops.json",
                    format!(
                        "crop {} harvests unknown good {}",
                        crop.code, crop.harvest.good
                    ),
                ));
            }
            if crop.grow_ticks == 0 {
                return Err(structure(
                    "templates/crops.json",
                    format!("crop {} grows in zero ticks", crop.code),
                ));
            }
        }

        if self.material.field_yield_bp_by_season.len() != 4 {
            return Err(structure(
                "rules/material.json",
                "field_yield_bp_by_season must have four entries, one per season".to_owned(),
            ));
        }
        if self.material.parcel_area_cap_bp > 10_000 {
            return Err(structure(
                "rules/material.json",
                "parcel_area_cap_bp cannot exceed 10000 (a full cell)".to_owned(),
            ));
        }

        self.validate_world_rules()?;
        self.validate_rulesets()?;

        Ok(())
    }

    /// 校验 `templates/rulesets.json` 的命名预设（JOB-0121）。
    ///
    /// 四类硬错：`id` 重复、`id` 不是「小写字母 / 数字 / 连字符」或超过
    /// [`RULESET_ID_MAX_BYTES`]、`name_zh` 空白、某套预设的 `rules` 段通不过
    /// [`Self::validate_rules_section`]。前者是「选不出来」，后者是「选出来会算崩」。
    ///
    /// 错误里的路径一律是 `templates/rulesets.json`，原因里带预设 id——内容包作者要能
    /// 一眼看出是哪一套写错了。
    fn validate_rulesets(&self) -> Result<(), ContentError> {
        let structure = |reason: String| ContentError::Structure {
            path: RULESETS_DOCUMENT.to_owned(),
            reason,
        };

        let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
        for ruleset in &self.rulesets.rulesets {
            if !is_valid_ruleset_id(&ruleset.id) {
                return Err(structure(format!(
                    "ruleset id {:?} 只能用小写字母、数字与连字符，且不超过 {} 个字节",
                    ruleset.id, RULESET_ID_MAX_BYTES
                )));
            }
            if seen.insert(ruleset.id.as_str(), ()).is_some() {
                return Err(structure(format!("ruleset id {:?} 重复", ruleset.id)));
            }
            if ruleset.name_zh.trim().is_empty() {
                return Err(structure(format!(
                    "ruleset {:?} 的 name_zh 不能为空",
                    ruleset.id
                )));
            }
            Self::validate_rules_section(RULESETS_DOCUMENT, &ruleset.rules).map_err(|error| {
                match error {
                    ContentError::Structure { reason, .. } => structure(format!(
                        "ruleset {:?} 的 rules 段不合法：{reason}",
                        ruleset.id
                    )),
                    // `validate_rules_section` 只会返回 `Structure`；其余分支保持原样，
                    // 免得把别的错误类型（例如将来加的）静默改写成结构错误。
                    other => other,
                }
            })?;
        }

        Ok(())
    }

    /// 校验 `rules/material.json` 的 `"rules"` 段（JOB-0114）。
    ///
    /// 这里只把文档路径钉成 `rules/material.json`；形状校验本身与命名预设共用
    /// [`Self::validate_rules_section`]（JOB-0121），于是同一类错误在两处是同一句话。
    fn validate_world_rules(&self) -> Result<(), ContentError> {
        Self::validate_rules_section("rules/material.json", &self.material.rules)
    }

    /// 校验一份 `rules` 段（JOB-0114 起；JOB-0121 让命名预设与之共用）。
    ///
    /// 只拒绝「明显错」的数：会让内核除零或算出负数的，以及份额超过 10000（即 100%）的。
    /// 数值本身的调参空间留给内容作者——这正是把规则搬到内容包里的意义，所以这里不设
    /// 上下限之外的合理性检查。
    ///
    /// `path` 是出错时写进错误里的文档路径：`rules/material.json` 的 `rules` 段与
    /// `templates/rulesets.json` 里每套预设的 `rules` 段是同一形状，校验也就只有这一份。
    fn validate_rules_section(path: &str, rules: &RulesSection) -> Result<(), ContentError> {
        let structure = |reason: String| ContentError::Structure {
            path: path.to_owned(),
            reason,
        };

        if rules.ticks_per_day == Some(0) {
            return Err(structure(
                "rules.ticks_per_day 不能是 0：一天至少得有一个 tick".to_owned(),
            ));
        }
        if rules.days_per_year == Some(0) {
            return Err(structure(
                "rules.days_per_year 不能是 0：一年至少得有一天".to_owned(),
            ));
        }
        if rules.days_per_year.is_some_and(|days| days > 65_535) {
            return Err(structure(
                "rules.days_per_year 超过 65535，放不进世界时钟（时钟的年长是 u16）".to_owned(),
            ));
        }
        if rules.extraction_max_workers == Some(0) {
            return Err(structure(
                "rules.extraction_max_workers 不能是 0：没有工人的采掘场产不出东西".to_owned(),
            ));
        }
        if rules
            .countryside_parcel_bp
            .is_some_and(|value| value > 10_000)
        {
            return Err(structure(
                "rules.countryside_parcel_bp 不能超过 10000（即一整块地）".to_owned(),
            ));
        }

        // 份额类字段统一限制在 0..=10000：10000 基点就是 100%，再大就不再是「份额」。
        for (name, value) in [
            ("hunger_per_tick_bp", rules.hunger_per_tick_bp),
            ("eat_threshold_bp", rules.eat_threshold_bp),
            ("satiation_bp", rules.satiation_bp),
            ("forage_hunger_bp", rules.forage_hunger_bp),
            ("move_hunger_bp", rules.move_hunger_bp),
            ("default_tax_bp", rules.default_tax_bp),
            ("desert_rain_bp", rules.desert_rain_bp),
            ("repair_threshold_bp", rules.repair_threshold_bp),
            ("repair_share_bp", rules.repair_share_bp),
            ("skill_gain_per_day_bp", rules.skill_gain_per_day_bp),
            ("trade_loss_per_hop_bp", rules.trade_loss_per_hop_bp),
            ("trade_levy_per_hop_bp", rules.trade_levy_per_hop_bp),
            ("migration_pressure_bp", rules.migration_pressure_bp),
            ("corruption_probability_bp", rules.corruption_probability_bp),
            ("corruption_caught_bp", rules.corruption_caught_bp),
            ("relief_hunger_bp", rules.relief_hunger_bp),
            ("relief_budget_bp", rules.relief_budget_bp),
            ("herd_start_condition_bp", rules.herd_start_condition_bp),
        ] {
            if let Some(value) = value
                && !(0..=10_000).contains(&value)
            {
                return Err(structure(format!(
                    "rules.{name} 是份额，必须落在 0 到 10000 之间，实际是 {value}"
                )));
            }
        }

        if rules.max_eat_grams.is_some_and(|grams| grams <= 0) {
            return Err(structure(
                "rules.max_eat_grams 必须大于 0：否则居民永远吃不饱".to_owned(),
            ));
        }

        // 人数、年数、头数这类计数的基数都不能为零：零会让内核算不出东西。
        for (name, value) in [
            ("breeding_residents", rules.breeding_residents),
            ("fertile_from_years", rules.fertile_from_years),
            ("fertile_to_years", rules.fertile_to_years),
            ("herd_capacity_divisor", rules.herd_capacity_divisor),
        ] {
            if value == Some(0) {
                return Err(structure(format!(
                    "rules.{name} 不能是 0：它是人数、年数或头数的基数"
                )));
            }
        }

        // 金额与权重不能为负：负工资、负赈济、负饲料都会让账本倒着走。
        for (name, value) in [
            ("wage_base_weight", rules.wage_base_weight),
            ("corruption_min_amount", rules.corruption_min_amount),
            ("corruption_max_amount", rules.corruption_max_amount),
            ("relief_purse_floor", rules.relief_purse_floor),
            ("relief_grant", rules.relief_grant),
            ("herd_found_feed_grams", rules.herd_found_feed_grams),
        ] {
            if value.is_some_and(|value| value < 0) {
                return Err(structure(format!("rules.{name} 不能是负数")));
            }
        }

        // 育龄窗口、迁徙规模、贪腐金额都是闭区间：下限超过上限会让内核要么抽不出签、
        // 要么在 clamp 上 panic，所以在内容包这一层就拒掉。
        if let (Some(from), Some(to)) = (rules.fertile_from_years, rules.fertile_to_years)
            && from > to
        {
            return Err(structure(format!(
                "rules.fertile_from_years（{from}）不能大于 fertile_to_years（{to}）"
            )));
        }
        if let (Some(min), Some(max)) = (rules.corruption_min_amount, rules.corruption_max_amount)
            && min > max
        {
            return Err(structure(format!(
                "rules.corruption_min_amount（{min}）不能大于 corruption_max_amount（{max}）"
            )));
        }
        if let (Some(min), Some(max)) = (rules.migration_min_beings, rules.migration_max_beings)
            && min > max
        {
            return Err(structure(format!(
                "rules.migration_min_beings（{min}）不能大于 migration_max_beings（{max}）"
            )));
        }
        if rules.migration_min_gain == Some(0) {
            return Err(structure(
                "rules.migration_min_gain 不能是 0：否则任何一点余粮都值得搬迁".to_owned(),
            ));
        }

        if let Some(occupation) = &rules.occupation {
            // 一份活要的原料为零会让「几个人干得完」除零，必须为正。
            for (name, hands) in [
                ("miller", &occupation.miller),
                ("baker", &occupation.baker),
                ("weaver", &occupation.weaver),
                ("smith", &occupation.smith),
                ("carpenter", &occupation.carpenter),
            ] {
                if hands
                    .as_ref()
                    .is_some_and(|hands| hands.lot_grams.is_some_and(|grams| grams <= 0))
                {
                    return Err(structure(format!(
                        "rules.occupation.{name}.lot_grams 必须大于 0：它是「一份活多少料」的分母"
                    )));
                }
            }
        }

        if let Some(yields) = &rules.extraction_daily_yield {
            for (name, value) in [
                ("timber", yields.timber),
                ("stone", yields.stone),
                ("ore", yields.ore),
                ("clay", yields.clay),
                ("thatch", yields.thatch),
                ("fish", yields.fish),
            ] {
                if value.is_some_and(|grams| grams < 0) {
                    return Err(structure(format!(
                        "rules.extraction_daily_yield.{name} 不能是负数"
                    )));
                }
            }
        }

        Ok(())
    }

    /// Rejects a production chain that feeds itself.
    ///
    /// A recipe is an edge from every good it consumes to the good it makes; a cycle
    /// would let a world manufacture something out of nothing.
    fn validate_recipe_graph(&self) -> Result<(), ContentError> {
        let structure = |reason: String| ContentError::Structure {
            path: "templates/recipes.json".to_owned(),
            reason,
        };
        // 0 = unvisited, 1 = on the stack, 2 = done.
        let mut state: BTreeMap<u16, u8> = BTreeMap::new();
        fn visit(
            good: u16,
            recipes: &[RecipeTemplate],
            state: &mut BTreeMap<u16, u8>,
        ) -> Result<(), String> {
            match state.get(&good) {
                Some(1) => return Err(format!("good {good} is produced from itself")),
                Some(2) => return Ok(()),
                _ => {}
            }
            state.insert(good, 1);
            for recipe in recipes.iter().filter(|r| r.output.good == good) {
                for input in &recipe.inputs {
                    visit(input.good, recipes, state)?;
                }
            }
            state.insert(good, 2);
            Ok(())
        }
        for recipe in self.recipes() {
            visit(recipe.output.good, self.recipes(), &mut state).map_err(structure)?;
        }
        Ok(())
    }

    /// Reads the embedded documents.
    fn parse_embedded() -> Result<ContentPack, ContentError> {
        Self::parse(|relative| match relative {
            "manifest.json" => Ok(include_str!("../../../assets/content/manifest.json").to_owned()),
            "templates/world.json" => {
                Ok(include_str!("../../../assets/content/templates/world.json").to_owned())
            }
            "templates/species.json" => {
                Ok(include_str!("../../../assets/content/templates/species.json").to_owned())
            }
            "rules/biosphere.json" => {
                Ok(include_str!("../../../assets/content/rules/biosphere.json").to_owned())
            }
            "rules/naming.json" => {
                Ok(include_str!("../../../assets/content/rules/naming.json").to_owned())
            }
            "names/patterns.json" => {
                Ok(include_str!("../../../assets/content/names/patterns.json").to_owned())
            }
            "names/syllables.json" => {
                Ok(include_str!("../../../assets/content/names/syllables.json").to_owned())
            }
            "templates/goods.json" => {
                Ok(include_str!("../../../assets/content/templates/goods.json").to_owned())
            }
            "templates/recipes.json" => {
                Ok(include_str!("../../../assets/content/templates/recipes.json").to_owned())
            }
            "templates/works.json" => {
                Ok(include_str!("../../../assets/content/templates/works.json").to_owned())
            }
            "templates/breeds.json" => {
                Ok(include_str!("../../../assets/content/templates/breeds.json").to_owned())
            }
            "templates/crops.json" => {
                Ok(include_str!("../../../assets/content/templates/crops.json").to_owned())
            }
            "rules/material.json" => {
                Ok(include_str!("../../../assets/content/rules/material.json").to_owned())
            }
            "templates/rulesets.json" => {
                Ok(include_str!("../../../assets/content/templates/rulesets.json").to_owned())
            }
            other => Err(ContentError::MissingFile {
                path: other.to_owned(),
            }),
        })
    }
}

/// 预设 `id` 是否合法：非空、不超过 [`RULESET_ID_MAX_BYTES`]、只含 ASCII 小写字母 / 数字 /
/// 连字符，且连字符不在首尾。
///
/// 只收这三类字符，是为了让 id 能原样出现在命令行参数、日志、存档与 URL 片段里而不必转义；
/// 开头不能是连字符，免得被命令行当成选项。
fn is_valid_ruleset_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= RULESET_ID_MAX_BYTES
        && !id.starts_with('-')
        && !id.ends_with('-')
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Indexes a table by its numeric id, refusing duplicates.
///
/// # Errors
///
/// [`ContentError::Structure`] when two entries share an id: the simulator looks goods up
/// by number, so a duplicate would silently shadow one of them.
fn index_by_id<T>(
    path: &str,
    entries: &[T],
    id_of: impl Fn(&T) -> u16,
) -> Result<BTreeMap<u16, usize>, ContentError> {
    let mut index = BTreeMap::new();
    for (position, entry) in entries.iter().enumerate() {
        if index.insert(id_of(entry), position).is_some() {
            return Err(ContentError::Structure {
                path: path.to_owned(),
                reason: format!("duplicate id {}", id_of(entry)),
            });
        }
    }
    Ok(index)
}

/// Parses one document, attaching its path to a `serde` failure.
fn parse_document<T: serde::de::DeserializeOwned>(
    read: &impl Fn(&str) -> Result<String, ContentError>,
    path: &str,
) -> Result<T, ContentError> {
    let text = read(path)?;
    serde_json::from_str(&text).map_err(|error| ContentError::Parse {
        path: path.to_owned(),
        reason: error.to_string(),
    })
}

/// The manifest entry for `path`, if the pack lists it.
#[must_use]
pub fn manifest_entry<'a>(manifest: &'a Manifest, path: &str) -> Option<&'a ManifestFile> {
    manifest.files.iter().find(|file| file.path == path)
}

#[cfg(test)]
mod tests {
    use super::RULESET_ID_MAX_BYTES;
    use super::is_valid_ruleset_id;

    #[test]
    fn 预设编号接受小写字母数字与连字符() {
        for ok in ["harsh", "harsh-winter", "v2", "a1-b2-c3"] {
            assert!(is_valid_ruleset_id(ok), "{ok} 应当合法");
        }
    }

    #[test]
    fn 预设编号拒绝大写空格与超长() {
        let overlong = "a".repeat(RULESET_ID_MAX_BYTES + 1);
        for bad in [
            "",
            "Harsh",
            "har sh",
            "-harsh",
            "harsh-",
            " harsh",
            "严酷",
            overlong.as_str(),
        ] {
            assert!(!is_valid_ruleset_id(bad), "{bad:?} 不应当合法");
        }
    }
}
