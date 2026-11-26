//! L5 — civilisation: society, technology, and the demography L3/L2 feel.
//!
//! ### Interface contract (do not rename)
//!
//! - [`Civilization::population`] — the L5→L3/L2 feedback fires above
//!   `1_000_000` people.
//! - [`Civilization::has_technology`] — the same feedback also requires
//!   [`TechId::SteamPower`]; both conditions come from
//!   `VirtualWorldEngine.ts:98-141`.
//! - [`Civilization::society`] is `Option` because a world may have sapient life
//!   but no organised society yet.
//!
//! New fields may be added freely (append them at the end, keep the derives).
//!
//! # What this layer decides, and how
//!
//! L5 adds no randomness of its own to the *demography*: every number below is a
//! pure function of L0..L4 and of the recipe. The only draw is the society's name,
//! and it comes from the frozen [`crate::naming`] resolver on the L5
//! `Settlement #1` / [`world_rng::Purpose::Settlement`] stream (`draw_index` 0) —
//! unless the recipe overrides it, as section 5 describes. A world regenerated
//! from the same recipe and seed therefore produces the same bytes.
//!
//! ## 1. Does a society exist?
//!
//! ```text
//! society = Some(..)  iff  biosphere.first_sapient().is_some()      // L4 found a mind
//!                     &&   recipe.allow_sapient                     // the recipe permits minds
//!                     &&   recipe.sapient_species_count > 0          // and asked for at least one
//!                     &&   content.archetype.preset.civilization_expected
//! ```
//!
//! The last conjunct is the important one: `civilization_expected` lives in the
//! content pack's [`PresetTemplate`], never in [`ResolvedRecipe`], because it is a
//! statement about the *archetype* ("this is a story about people") rather than
//! about a particular world. `binary_star`, `desert_world`, `ice_world`,
//! `ocean_world` and `dying_earth` ship `civilization_expected: false` — the
//! pre-civilisational state, a world that has sapients but has not organised a
//! society yet. That is exactly what makes [`Civilization::population`] `0` for
//! them even though [`Biosphere::first_sapient`] answers `Some`.
//!
//! Nothing is *assumed*: a world with sapients and `civilization_expected: true`
//! but `allow_sapient: false` gets no society, and neither does a world whose L4
//! produced no sapient at all.
//!
//! ## 2. Population = integer carrying capacity
//!
//! ```text
//! capacity = BASE_CARRYING_CAPACITY            // 3_500_000_000（R9 起）
//!          * habitability_bp  / 1_000          // 0 .. 1_000
//!          * richness_bp      / 10_000         // 5_000 .. 25_000
//!          * sapient_bp       / 1_000          // 1_000 .. 4_000
//! ```
//!
//! * `habitability_bp` is a weighted mean of four terms, weights summing to 100:
//!   * 40 % climate: the mean over [`Climate::zones`] of
//!     [`climate_habitability_bp`], the per-[`ClimateKind`] weight of "this
//!     climate feeds people" (tropical rainforest 950, ice cap 30);
//!   * 30 % forest cover: `content.archetype.climate_bias.forest_cover_bp`
//!     rescaled to `0..=1_000`;
//!   * 20 % hydrosphere: the primary planet's
//!     [`water_coverage`](crate::layers::celestial::Planet::water_coverage),
//!     `300 + min(water_bp, 7_000) * 7 / 100` — people need fresh water and
//!     arable land, so both a bone-dry and a completely drowned world score
//!     below a balanced one;
//!   * 10 % ice cover: `1_000 - content.archetype.climate_bias.ice_cover_bp / 10`,
//!     because kilometres of ice are not farmland.
//! * `richness_bp = 5_000 + 1_000 * min(biosphere.species_count, 20)` — a richer
//!   food web carries more people; the cap keeps one very diverse world from
//!   swamping the climate term.
//! * `sapient_bp = 1_000 + 500 * min(sapient_species, 6) - 500`, i.e. each
//!   additional sapient species adds half the capacity of the first.
//!
//! `habitability_bp` is then reduced by a small volcanism penalty
//! (`geology.volcanism_index() / 20`, at most 50 bp) since lava fields and ash
//! falls erode arable land.
//!
//! All arithmetic is integer. Intermediate products are widened to `u128`, so the
//! bounded factors cannot wrap; the result is then saturated to `u64::MAX`. A
//! society that exists always has at least
//! [`MIN_SOCIETY_POPULATION`] member, because a polity of nobody is not a polity.
//!
//! The qualitative direction is what matters and is pinned by tests: a steamy,
//! life-rich world lands far above `1_000_000`, a harsh one far below.
//!
//! ## 3. Technology is a prefix of a fixed ladder
//!
//! `recipe.tech_level` (default [`crate::config::DEFAULT_TECH_LEVEL`] `= 5.0`) is
//! quantised once into a [`Fixed`] and compared against whole-level thresholds:
//! technology *k* (0-based) unlocks iff `tech_level >= k + 1`. The ladder is
//! [`TECH_TABLE`], so `discovered` is always a prefix of it and `max_level` is
//! `discovered.len()`. The default level `5.0` therefore yields the first five
//! entries — up to and including [`TechId::SteamPower`], and *not*
//! [`TechId::Electricity`], which is the boundary the cross-layer feedback
//! depends on.
//!
//! ## 4. Errors
//!
//! L5 has exactly four error paths, all of them "the data is inconsistent", never
//! "this world turned out harsh":
//!
//! 1. [`GenError::Quantise`] when `recipe.tech_level` is `NaN` or `±∞` — it cannot
//!    be represented as Q20.
//! 2. [`GenError::Invariant`] when the quantised `tech_level` lies outside
//!    [`crate::config::TECH_LEVEL_RANGE`]. Recipe validation already refuses
//!    that, but [`ResolvedRecipe`]'s fields are public, so a hand-built recipe can
//!    reach this layer.
//! 3. [`GenError::Invariant`] when L1 produced no primary planet — L2..L6 are all
//!    defined on one planet, so continuing would silently invent one.
//! 4. [`GenError::Rng`] / naming failures when the naming stream is exhausted or
//!    the content pack cannot satisfy the naming bounds; both are attributed to
//!    [`Layer::Civilization`].
//! 5. [`GenError::Invariant`] when `recipe.civilization_name` is longer than
//!    [`crate::config::MAX_NAME_BYTES`] after trimming. The override is user data
//!    with the same limit as `WorldRecipe::name`, so an oversized one is a
//!    configuration mistake rather than a harsh world.
//!
//! ## 5. The society's name
//!
//! Name precedence, highest first:
//!
//! 1. `recipe.civilization_name`, when it is `Some(name)` and `name.trim()` is not
//!    empty. The *trimmed* text is used verbatim, and **no** random number is
//!    drawn, so adding an override cannot shift any other stream.
//! 2. Otherwise the [`crate::naming`] resolver on the L5 `Settlement #1` /
//!    [`world_rng::Purpose::Settlement`] stream, channel [`ChannelId::FactionName`],
//!    `draw_index` 0.
//!
//! An override that is empty or whitespace-only counts as absent and falls back to
//! the generated name. [`crate::config::WorldRecipe::merge`] already rejects that
//! case as a configuration error, so reaching L5 with one means a hand-built
//! [`ResolvedRecipe`]; treating "left blank" as "use the generator" is friendlier
//! than turning it into a failure here. An override longer than
//! [`crate::config::MAX_NAME_BYTES`] (64 bytes) after trimming is
//! [`GenError::Invariant`], mirroring the recipe's own limit.
//!
//! ## 6. No floating point
//!
//! Nothing in this module computes in `f64`/`f32`. `recipe.tech_level` is `f64`
//! by contract and is converted exactly once at the boundary, like every other
//! quantisation in this crate; every other quantity is an integer or a [`Fixed`].
//!
//! [`PresetTemplate`]: world_content::PresetTemplate

use world_content::ChannelId;
use world_domain::{EntityId, EntityKind};
use world_rng::{Purpose, RngStream};

use crate::config::{MAX_NAME_BYTES, ResolvedRecipe, TECH_LEVEL_RANGE};
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::biosphere::Biosphere;
use crate::layers::celestial::CelestialSystem;
use crate::layers::climate::{Climate, ClimateKind};
use crate::layers::geology::Geology;
use crate::layers::layer_key;
use crate::layers::meta::MetaPhysics;
use crate::naming::NameResolver;
use crate::types::{Fixed, Layer};

/// L5 output: the world's civilisation, if it has one.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Civilization {
    /// The organised society, when one exists.
    pub society: Option<Society>,
    /// The technology state, discovered empty by default.
    pub technology: Technology,
}

impl Civilization {
    /// Total population, `0` when there is no society.
    #[must_use]
    pub fn population(&self) -> u64 {
        self.society
            .as_ref()
            .map_or(0, |society| society.population)
    }

    /// Whether `tech` has been discovered.
    #[must_use]
    pub fn has_technology(&self, tech: TechId) -> bool {
        self.technology.discovered.contains(&tech)
    }
}

/// An organised society.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Society {
    /// Total population.
    pub population: u64,
    /// Display name.
    pub name: String,
}

/// The technology state.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Technology {
    /// Discovered technologies, in discovery order.
    pub discovered: Vec<TechId>,
    /// Highest technology level reached.
    pub max_level: u16,
}

/// A technology marker: one rung of the shared ladder.
///
/// This is a re-export, not a declaration. The ladder is defined once, in `world-domain`,
/// because `world-sim` needs the same vocabulary and neither crate may depend on the other
/// (`docs/dependency-rules.json`). `world_gen::layers::civilization::TechId` and
/// `world_sim::society::TechNode` are therefore the same type: one text name, one numeric
/// code, and a private copy in either crate fails to compile against this one.
///
/// Codes and text names are the ones this generator has always written: `"fire"` ..
/// `"spaceflight"` for human-readable formats, the `u8` code `0` .. `7` for binary formats.
pub use world_domain::tech::TechNode as TechId;

/// The technology ladder, in discovery order; `discovered` is always a prefix.
///
/// This is the shared declaration itself ([`TechId::ALL`]) rather than a second hand-written
/// list, so a rung can never be missing here or present here alone.
pub const TECH_TABLE: &[TechId] = TechId::ALL;

/// The `tech_level` at which each [`TECH_TABLE`] entry unlocks, in whole levels.
///
/// Entry `k` unlocks iff `tech_level >= k + 1`, so the default level `5.0`
/// discovers exactly the first five entries.
///
/// The length is tied to [`TechId::COUNT`]: adding a rung without deciding its threshold is a
/// compile error, not a silently truncated ladder.
pub const TECH_THRESHOLDS: [i64; TechId::COUNT] = [1, 2, 3, 4, 5, 6, 7, 8];

/// 一个「biodiversity 最丰富、气候最宜人」的 1:1 地球尺度世界能承载多少人（R9 重标）。
///
/// # 这个数怎么来的
///
/// 行星承载量是 `BASE × 宜居度 × 物种丰富度 × 智慧种数`：
///
/// ```text
/// 宜居度   habitability_bp / 1000     0 .. 1.0   （温带林地典型 0.90）
/// 丰富度   richness_bp / 10000        0.5 .. 2.5 （20 种以上取满 2.5）
/// 智慧种   sapient_bp / 1000          1.0 .. 4.0 （一个智慧种取 1.0）
/// ```
///
/// 1:1 的参照是**地球**：可耕地约 15 亿公顷、按谷物单产折算养得活约 80 亿人。取温带林地
/// 一个典型世界（0.90 × 2.5 × 1.0 = 2.25 倍），
/// `BASE = 8.0e9 / 2.25 ≈ 3.56e9`，取整到 3.5e9。
///
/// 于是类地温带世界落在 79 亿（与地球同量级），丛林世界更高，冰盖世界远低于此。
///
/// # 与旧值的关系
///
/// 旧值 `4_000_000` 是**模型自洽值**：它唯一的依据是「要让类地世界稳过 100 万工业化阈值」，
/// 与任何 1:1 人口尺度无关——它让一颗行星只能站下 40 万人到 4,000 万人，比一个中等国家还少。
/// 工业化阈值（`world_gen::layers::narrative::INDUSTRIAL_POPULATION_THRESHOLD` = 100 万）
/// 仍然远低于新尺度下的任何一个有人类文明的世界，所以阈值的判定方向没有变。
pub const BASE_CARRYING_CAPACITY: u64 = 3_500_000_000;

/// The smallest population a society can have. A polity of nobody is not a polity,
/// so the formula never rounds down to `0` when [`Civilization::society`] is
/// `Some`.
pub const MIN_SOCIETY_POPULATION: u64 = 1;

/// The default `tech_level` (the recipe default) discovers this many technologies.
///
/// `discovered.len()` for a default recipe: [`TechId::Fire`] through
/// [`TechId::SteamPower`], never [`TechId::Electricity`].
pub const DEFAULT_DISCOVERED_COUNT: usize = 5;

/// Per-[`ClimateKind`] habitability weight, in basis points of a fully habitable
/// climate (`0..=1_000`).
///
/// The ranking follows how many people a biome can feed: wet tropical and
/// temperate zones first, dry and frozen ones last. It is an *ordering*, not a
/// measurement; the tests only pin the direction.
#[must_use]
pub const fn climate_habitability_bp(kind: ClimateKind) -> i64 {
    match kind {
        ClimateKind::TropicalRainforest => 950,
        ClimateKind::TropicalMonsoon => 900,
        ClimateKind::HumidSubtropical => 880,
        ClimateKind::Oceanic => 850,
        ClimateKind::Mediterranean => 780,
        ClimateKind::TropicalSavanna => 750,
        ClimateKind::ContinentalHumid => 720,
        ClimateKind::Steppe => 420,
        ClimateKind::Highland => 400,
        ClimateKind::ContinentalDry => 320,
        ClimateKind::Subarctic => 260,
        ClimateKind::DesertHot => 120,
        ClimateKind::Tundra => 120,
        ClimateKind::DesertCold => 90,
        ClimateKind::IceCap => 30,
    }
}

/// Builds L5.
///
/// # Errors
///
/// See the module documentation: an unrepresentable or out-of-range
/// `recipe.tech_level`, a missing primary planet, or a naming/RNG failure. A harsh
/// world is never an error — it simply has no society, or a small one.
pub fn build(
    recipe: &ResolvedRecipe,
    _meta: &MetaPhysics,
    celestial: &CelestialSystem,
    geology: &Geology,
    climate: &Climate,
    biosphere: &Biosphere,
    content: &ResolvedContent<'_>,
) -> Result<Civilization, GenError> {
    let technology = technology_from_level(recipe.tech_level)?;

    let society = if expects_society(recipe, biosphere, content) {
        Some(Society {
            population: carrying_capacity(celestial, geology, climate, biosphere, content)?,
            name: society_name(recipe, content)?,
        })
    } else {
        None
    };

    Ok(Civilization {
        society,
        technology,
    })
}

/// The society-existence predicate from the module docs.
///
/// Four independent signals must agree: L4 found a sapient, the recipe permits
/// sapients, the recipe asked for at least one, and the archetype's preset expects
/// an organised civilisation. Any one of them missing means no society — this is
/// a derivation, not a default.
fn expects_society(
    recipe: &ResolvedRecipe,
    biosphere: &Biosphere,
    content: &ResolvedContent<'_>,
) -> bool {
    biosphere.first_sapient().is_some()
        && recipe.allow_sapient
        && recipe.sapient_species_count > 0
        && content.archetype.preset.civilization_expected
}

/// Builds the technology state from `tech_level`.
///
/// The level is quantised exactly once, then compared against
/// [`TECH_THRESHOLDS`]; because the comparison is a `>=` on an increasing ladder,
/// `discovered` is a prefix by construction and `max_level` is its length.
fn technology_from_level(tech_level: f64) -> Result<Technology, GenError> {
    let level = Fixed::from_f64(tech_level).map_err(|error| error.in_layer(Layer::Civilization))?;

    let (low, high) = TECH_LEVEL_RANGE;
    let low = Fixed::from_f64(low).map_err(|error| error.in_layer(Layer::Civilization))?;
    let high = Fixed::from_f64(high).map_err(|error| error.in_layer(Layer::Civilization))?;
    if level.raw() < low.raw() || level.raw() > high.raw() {
        return Err(GenError::Invariant {
            layer: Layer::Civilization,
            rule: "recipe validation confines tech_level to TECH_LEVEL_RANGE",
        });
    }

    let mut discovered = Vec::with_capacity(TECH_TABLE.len());
    for (tech, threshold) in TECH_TABLE.iter().zip(TECH_THRESHOLDS) {
        if level.raw() >= Fixed::from_whole(threshold).raw() {
            discovered.push(*tech);
        } else {
            // The ladder is monotonic, so the first miss ends the prefix.
            break;
        }
    }

    let max_level = u16::try_from(discovered.len()).unwrap_or(u16::MAX);
    Ok(Technology {
        discovered,
        max_level,
    })
}

/// The integer carrying capacity described in the module docs.
///
/// Widened to `u128` for the intermediate products and saturated to `u64::MAX`;
/// never panics and never wraps.
fn carrying_capacity(
    celestial: &CelestialSystem,
    geology: &Geology,
    climate: &Climate,
    biosphere: &Biosphere,
    content: &ResolvedContent<'_>,
) -> Result<u64, GenError> {
    let habitability = habitability_bp(celestial, geology, climate, content)?;
    let richness = richness_bp(biosphere.species_count);
    let sapient = sapient_bp(biosphere.sapient_species.len());

    // Every factor is a non-negative bounded integer, so `as u128` cannot lose a
    // sign and the products below cannot overflow 128 bits.
    let mut capacity = u128::from(BASE_CARRYING_CAPACITY);
    capacity = capacity * (habitability as u128) / 1_000;
    capacity = capacity * (richness as u128) / 10_000;
    capacity = capacity * (sapient as u128) / 1_000;

    let capacity = u64::try_from(capacity.min(u128::from(u64::MAX))).unwrap_or(u64::MAX);
    Ok(capacity.max(MIN_SOCIETY_POPULATION))
}

/// Habitability in basis points (`0..=1_000`): the weighted mean of climate,
/// forest, water and ice, minus the volcanism penalty.
fn habitability_bp(
    celestial: &CelestialSystem,
    geology: &Geology,
    climate: &Climate,
    content: &ResolvedContent<'_>,
) -> Result<i64, GenError> {
    let climate_bp = climate_term_bp(climate);
    let forest_bp = i64::from(
        content
            .archetype
            .climate_bias
            .forest_cover_bp
            .clamp(0, 10_000)
            / 10,
    );
    let water_bp = water_term_bp(celestial)?;
    let ice_bp =
        1_000 - i64::from(content.archetype.climate_bias.ice_cover_bp.clamp(0, 10_000) / 10);

    // Weights sum to 100, so the result stays inside 0..=1_000.
    let weighted = climate_bp * 40 + forest_bp * 30 + water_bp * 20 + ice_bp * 10;
    let penalty = volcanism_penalty_bp(geology);
    Ok((weighted / 100 - penalty).max(0))
}

/// Mean habitability weight over the climate zones.
///
/// An empty zone list is not reachable from L3, but yields `0` rather than a
/// division by zero: a planet with no climate cannot feed anyone.
fn climate_term_bp(climate: &Climate) -> i64 {
    let Some(zone_count) = i64::try_from(climate.zones.len()).ok().filter(|n| *n > 0) else {
        return 0;
    };
    let total: i64 = climate
        .zones
        .iter()
        .map(|zone| climate_habitability_bp(zone.kind))
        .sum();
    total / zone_count
}

/// The hydrosphere term: `300 + min(water_bp, 7_000) * 7 / 100`, i.e. `300..=790`.
///
/// `water_coverage` is a Q20 fraction in `[0, 1]`; it is converted to basis points
/// with integer arithmetic only. The cap at 70 % is deliberate: beyond that a
/// world is mostly ocean, and ocean is not farmland.
fn water_term_bp(celestial: &CelestialSystem) -> Result<i64, GenError> {
    let planet = celestial.primary_planet().ok_or(GenError::Invariant {
        layer: Layer::Civilization,
        rule: "a generated system always has a primary planet",
    })?;
    let raw = planet.water_coverage.raw().max(0);
    let water_bp = (i128::from(raw) * 10_000 / i128::from(Fixed::ONE.raw())).max(0);
    let water_bp = i64::try_from(water_bp).unwrap_or(i64::MAX);
    Ok(300 + water_bp.min(7_000) * 7 / 100)
}

/// A small habitability penalty for volcanism: `volcanism_index / 20`, i.e. at
/// most 50 bp. Lava fields and ash falls are real, but not decisive.
fn volcanism_penalty_bp(geology: &Geology) -> i64 {
    let raw = geology.volcanism_index().raw().max(0);
    let volcanism_bp = i128::from(raw) * 1_000 / i128::from(Fixed::ONE.raw());
    i64::try_from((volcanism_bp / 20).max(0)).unwrap_or(i64::MAX)
}

/// Food-web richness in basis points: `5_000 + 1_000 * min(species_count, 20)`.
fn richness_bp(species_count: u32) -> i64 {
    5_000 + 1_000 * i64::from(species_count.min(20))
}

/// Sapient-species multiplier in thousandths: the first species is `1_000`, and
/// each additional one adds `500`, capped at six extra species.
fn sapient_bp(sapient_species_count: usize) -> i64 {
    let extra = u32::try_from(sapient_species_count.saturating_sub(1))
        .unwrap_or(u32::MAX)
        .min(6);
    1_000 + 500 * i64::from(extra)
}

/// Resolves the society's name, honouring the recipe override first.
///
/// Precedence and normalisation are documented in section 5 of the module docs: a
/// non-blank `recipe.civilization_name` wins and is trimmed; anything else falls
/// back to the naming resolver on the frozen `Settlement #1` /
/// [`Purpose::Settlement`] / `draw_index 0` allocation from [`crate::layers`]'s
/// table. The override path draws nothing, so it cannot shift another stream.
fn society_name(
    recipe: &ResolvedRecipe,
    content: &ResolvedContent<'_>,
) -> Result<String, GenError> {
    let override_name = recipe
        .civilization_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());

    if let Some(name) = override_name {
        if name.len() > MAX_NAME_BYTES {
            return Err(GenError::Invariant {
                layer: Layer::Civilization,
                rule: "a civilization_name override is at most MAX_NAME_BYTES after trimming",
            });
        }
        return Ok(name.to_owned());
    }

    let resolver = NameResolver::new(content)
        .map_err(|error| GenError::from(error).in_layer(Layer::Civilization))?;
    let key = layer_key(
        recipe.layer_seeds.civilization.get(),
        settlement_entity(),
        Purpose::Settlement,
        0,
    );
    let mut stream = RngStream::new(key);
    resolver
        .generate(ChannelId::FactionName, &mut stream)
        .map_err(|error| GenError::from(error).in_layer(Layer::Civilization))
}

/// The single `Settlement` entity L5 owns, per [`crate::layers`]'s allocation
/// table.
fn settlement_entity() -> EntityId {
    EntityId::from_parts(EntityKind::Settlement, 1).expect("counter 1 is a valid EntityId counter")
}
