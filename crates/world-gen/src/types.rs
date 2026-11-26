//! Vocabulary shared by every layer: the layer order, the Q20 boundary type and
//! the cross-layer feedback record.
//!
//! Nothing here depends on a specific layer's data structures. Layer payloads
//! live in [`crate::layers`], which is what lets an L2..L6 implementer add fields
//! to their own struct without editing this module.

use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use world_math::{QUANTUM, dequantise, quantise};

use crate::config::{WorldRecipe, WorldSeed};
use crate::error::GenError;
use crate::version::GeneratorVersion;

/// A Q20 fixed-point number: `i64` units of `2^-20`.
///
/// # Why a wrapper instead of `f64`
///
/// Generation computes in `f64` and hands the world over through these fields, so
/// the authoritative output cannot contain `NaN`, `±∞`, or a value that compares
/// unequal to itself. Integers also make snapshot bytes trivially reproducible:
/// the golden tests compare `postcard` output byte for byte.
///
/// # Encoding
///
/// Serialised as an `f64` of the *exact* Q20 value ([`Self::to_f64`] scales by
/// `2^-20`, which is exact in binary floating point), so JSON stays readable while
/// the payload stays byte-stable across runs. Deserialisation rejects `NaN`,
/// `±∞` and magnitudes outside the Q20 range instead of coercing them.
///
/// # Range
///
/// `±i64::MAX * 2^-20 ≈ ±8.8e12`, i.e. the range of [`world_math::quantise`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fixed(i64);

impl Fixed {
    /// Zero.
    pub const ZERO: Self = Self(0);

    /// One (`1.0`).
    pub const ONE: Self = Self(1 << world_math::SCALE_BITS);

    /// One Q20 step, `2^-20`.
    pub const QUANTUM: f64 = QUANTUM;

    /// Wraps raw Q20 units without conversion.
    ///
    /// Intended for compile-time tables and for decoding a value that is already
    /// quantised; use [`Self::from_f64`] for anything computed.
    #[must_use]
    pub const fn from_raw(units: i64) -> Self {
        Self(units)
    }

    /// Wraps a whole number (`whole * 2^20`), for compile-time tables.
    ///
    /// # Panics
    ///
    /// Panics at compile time (const evaluation) if `whole` does not fit the Q20
    /// range. That is intentional: a table constant outside `±8.8e12` is a bug.
    #[must_use]
    pub const fn from_whole(whole: i64) -> Self {
        Self(whole << world_math::SCALE_BITS)
    }

    /// Wraps thousandths (`milli / 1000`), rounded to the nearest Q20 step, for
    /// compile-time tables such as `0.27`.
    ///
    /// Rounds half away from zero so the table constants agree with
    /// [`world_math::quantise`] for every value this crate uses; the golden tests
    /// pin the resulting bits either way.
    ///
    /// # Panics
    ///
    /// Panics at compile time if `milli` does not fit the Q20 range.
    #[must_use]
    pub const fn from_milli(milli: i64) -> Self {
        let half = if milli >= 0 { 500 } else { -500 };
        Self((milli << world_math::SCALE_BITS).saturating_add(half) / 1000)
    }

    /// Quantises an `f64` into Q20 units (nearest, ties to even).
    ///
    /// # Errors
    ///
    /// Returns [`GenError::Quantise`] for `NaN`, `±∞`, or a magnitude outside the
    /// Q20 range. Callers must not pre-round: quantise once, at the boundary.
    pub fn from_f64(value: f64) -> Result<Self, GenError> {
        quantise(value).map(Self).map_err(GenError::from)
    }

    /// The raw Q20 units.
    #[must_use]
    pub const fn raw(self) -> i64 {
        self.0
    }

    /// The exact `f64` value of these units.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        dequantise(self.0)
    }

    /// Clamps to the inclusive range `[low, high]`.
    #[must_use]
    pub fn clamp(self, low: Self, high: Self) -> Self {
        Self(self.0.clamp(low.0, high.0))
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.to_f64(), formatter)
    }
}

// `Fixed` travels on the wire as its **raw Q20 integer**, never as `f64`.
//
// `f64` looks friendlier in a JSON dump, but it is the wrong wire format for a
// determinism-critical type because it is not a total bijection onto `i64`:
// round tripping through `f64` loses one unit near the bottom of the range
// (`i64::MIN + 1` comes back as `i64::MIN`), and `i64::MAX` fails to decode at
// all because its nearest `f64` rounds outside the representable range.
// Generation never produces those two values, but a save/load path must not rest
// on that being true forever, and `--check` style goldens want a byte stream that
// is exact rather than merely close.
//
// The integer form is also what a human diff wants: two neighbouring quanta
// compare exactly as integers, while their `f64` dumps can print the same decimal.
impl Serialize for Fixed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.0)
    }
}

impl<'de> Deserialize<'de> for Fixed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(i64::deserialize(deserializer)?))
    }
}

/// A generation layer, in pipeline order.
///
/// The discriminant is the pipeline position: `MetaPhysics` is `0` and
/// `Narrative` is `6`. Never renumber; new layers are appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Layer {
    /// L0 — cosmic ground rules: spacetime, matter, causality, constants.
    MetaPhysics = 0,
    /// L1 — the star, its planets, moons and habitable zone.
    Celestial = 1,
    /// L2 — plates, terrain, volcanism and seismicity.
    Geology = 2,
    /// L3 — climate zones, temperature and precipitation.
    Climate = 3,
    /// L4 — biomes, species, food webs and sapient species.
    Biosphere = 4,
    /// L5 — civilisations, societies and technology.
    Civilization = 5,
    /// L6 — narrative events, fate anchors and timeline.
    Narrative = 6,
}

impl Layer {
    /// Every layer, in pipeline order.
    pub const ALL: [Self; 7] = [
        Self::MetaPhysics,
        Self::Celestial,
        Self::Geology,
        Self::Climate,
        Self::Biosphere,
        Self::Civilization,
        Self::Narrative,
    ];

    /// Number of layers.
    pub const COUNT: usize = Self::ALL.len();

    /// Stable machine-readable name (`meta_physics`, `celestial`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MetaPhysics => "meta_physics",
            Self::Celestial => "celestial",
            Self::Geology => "geology",
            Self::Climate => "climate",
            Self::Biosphere => "biosphere",
            Self::Civilization => "civilization",
            Self::Narrative => "narrative",
        }
    }

    /// Human-readable label including the layer number (`L0 meta-physics`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MetaPhysics => "L0 meta-physics",
            Self::Celestial => "L1 celestial",
            Self::Geology => "L2 geology",
            Self::Climate => "L3 climate",
            Self::Biosphere => "L4 biosphere",
            Self::Civilization => "L5 civilization",
            Self::Narrative => "L6 narrative",
        }
    }

    /// Pipeline position, `0` for L0.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Which directed dependency a [`FeedbackEdge`] records.
///
/// The six kinds are the six groups of the old
/// `deriveCrossLayerFeedback` (`VirtualWorldEngine.ts:98-141`); they are the
/// cross-layer couplings that are *observable in the output* rather than applied
/// silently while generating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackKind {
    /// L0 → L4: magic essence conducts into biology.
    PhysicsToBiology = 0,
    /// L2 → L3: high volcanism warms and dries the climate.
    GeologyToClimate = 1,
    /// L3 → L4: tropical rainforest with heavy rainfall drives biodiversity.
    ClimateToBiology = 2,
    /// L4 → L5: a sapient species with fire and manipulators founds civilisation.
    BiologyToCivilization = 3,
    /// L5 → L3: an industrial population changes the climate.
    CivilizationToClimate = 4,
    /// L5 → L2: an industrial population changes the geology (extraction).
    CivilizationToGeology = 5,
}

impl FeedbackKind {
    /// Every kind, in the order the derivation emits them.
    pub const ALL: [Self; 6] = [
        Self::PhysicsToBiology,
        Self::GeologyToClimate,
        Self::ClimateToBiology,
        Self::BiologyToCivilization,
        Self::CivilizationToClimate,
        Self::CivilizationToGeology,
    ];

    /// The upstream layer of the coupling.
    #[must_use]
    pub const fn from_layer(self) -> Layer {
        match self {
            Self::PhysicsToBiology => Layer::MetaPhysics,
            Self::GeologyToClimate => Layer::Geology,
            Self::ClimateToBiology => Layer::Climate,
            Self::BiologyToCivilization => Layer::Biosphere,
            Self::CivilizationToClimate | Self::CivilizationToGeology => Layer::Civilization,
        }
    }

    /// The downstream layer of the coupling.
    #[must_use]
    pub const fn to_layer(self) -> Layer {
        match self {
            Self::PhysicsToBiology => Layer::Biosphere,
            Self::GeologyToClimate | Self::CivilizationToClimate => Layer::Climate,
            Self::ClimateToBiology => Layer::Biosphere,
            Self::BiologyToCivilization => Layer::Civilization,
            Self::CivilizationToGeology => Layer::Geology,
        }
    }

    /// Stable machine-readable name (`physics_to_biology`, ...).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PhysicsToBiology => "physics_to_biology",
            Self::GeologyToClimate => "geology_to_climate",
            Self::ClimateToBiology => "climate_to_biology",
            Self::BiologyToCivilization => "biology_to_civilization",
            Self::CivilizationToClimate => "civilization_to_climate",
            Self::CivilizationToGeology => "civilization_to_geology",
        }
    }
}

impl fmt::Display for FeedbackKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One observed cross-layer dependency.
///
/// The edge is *evidence*, not an instruction: the value that triggered it is kept
/// as [`Self::trigger`] so a UI (or a later layer) can explain the coupling
/// without re-deriving it. Text is deliberately absent — prose belongs in the
/// narrative layer, not in state (`docs/05` §2.3 spirit: no prose as data).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackEdge {
    /// Which coupling was observed.
    pub kind: FeedbackKind,
    /// The upstream quantity that crossed its threshold, in that quantity's own
    /// unit (a conductivity, a fraction, millimetres, a boolean as `0`/`1`, or a
    /// population count).
    pub trigger: Fixed,
}

impl FeedbackEdge {
    /// The upstream layer, convenience for [`FeedbackKind::from_layer`].
    #[must_use]
    pub const fn from_layer(&self) -> Layer {
        self.kind.from_layer()
    }

    /// The downstream layer, convenience for [`FeedbackKind::to_layer`].
    #[must_use]
    pub const fn to_layer(&self) -> Layer {
        self.kind.to_layer()
    }
}

/// The cross-layer couplings observed while generating one world.
///
/// Emitted in [`FeedbackKind::ALL`] order, so the vector is stable across runs
/// without sorting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossLayerFeedback {
    /// One entry per coupling that actually fired.
    pub edges: Vec<FeedbackEdge>,
    /// Reserved for narrative highlights. Empty in this version: the old
    /// implementation also returned a constant empty array
    /// (`VirtualWorldEngine.ts:98-141`).
    pub narrative_highlights: Vec<String>,
}

impl CrossLayerFeedback {
    /// An empty record (no coupling fired).
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Number of edges that fired.
    #[must_use]
    pub fn len(&self) -> usize {
        self.edges.len()
    }

    /// Whether no coupling fired.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    /// Whether the coupling of `kind` fired.
    #[must_use]
    pub fn contains(&self, kind: FeedbackKind) -> bool {
        self.edges.iter().any(|edge| edge.kind == kind)
    }
}

/// Everything [`crate::generate`] needs.
///
/// `expected_generator_version` is the *stored* version the caller is trying to
/// regenerate (e.g. read from a snapshot). When it is present and not
/// [`crate::CURRENT_GENERATOR_VERSION`], generation is refused instead of
/// silently producing a different world from the same seed.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldGenInput {
    /// The recipe describing the world to build.
    pub recipe: WorldRecipe,
    /// Optional version gate: the generator version the caller expects.
    pub expected_generator_version: Option<GeneratorVersion>,
    /// 可选的种子链覆盖口：只改写某一层派生出的种子，其余层照常从它下游派生。
    ///
    /// 存在的理由是 R2 的出口判据「改任一层 seed，下游必变」需要一个**能判别接没接线**的
    /// 测试：同一根种子、只改某一层的派生结果，其余不变。没有这个口子，测试只能改根种子，
    /// 而那连「七层用的是层种子还是根种子」都区分不出来。
    ///
    /// 正常生成永远把它留作 `None`；它不是配方的一部分，也不进 `WorldOutput`。
    pub seed_override: Option<(crate::seeds::Scale, WorldSeed)>,
}

impl WorldGenInput {
    /// A request with no version gate.
    #[must_use]
    pub fn new(recipe: WorldRecipe) -> Self {
        Self {
            recipe,
            expected_generator_version: None,
            seed_override: None,
        }
    }

    /// 只改写某一层派生的种子（诊断与判别力测试用）。
    ///
    /// 改的是「这一层派生出了什么」，不是「怎么派生」：该层的父节点保持原值，子节点全部按新值
    /// 重新派生。因此它恰好检验「下游必变」这一条。
    #[must_use]
    pub fn with_seed_override(mut self, scale: crate::seeds::Scale, seed: WorldSeed) -> Self {
        self.seed_override = Some((scale, seed));
        self
    }

    /// Adds a version gate to this request.
    #[must_use]
    pub fn with_expected_generator_version(mut self, version: GeneratorVersion) -> Self {
        self.expected_generator_version = Some(version);
        self
    }

    /// The world seed of the recipe, for logging and error context.
    #[must_use]
    pub const fn seed(&self) -> WorldSeed {
        self.recipe.seed
    }
}

#[cfg(test)]
mod tests {
    use super::Fixed;

    /// The wire form is the raw Q20 integer — see the comment on the `Serialize`
    /// impl. These cases are exactly the ones `f64` could not carry.
    #[test]
    fn fixed_survives_the_wire_at_the_extremes_of_i64() {
        for raw in [i64::MAX, i64::MIN, i64::MIN + 1, i64::MAX - 1, 0, -1, 1] {
            let value = Fixed::from_raw(raw);
            let bytes = postcard::to_allocvec(&value).expect("encoding a Fixed cannot fail");
            let back: Fixed = postcard::from_bytes(&bytes).expect("decoding a Fixed cannot fail");
            assert_eq!(back, value, "raw {raw} did not survive the wire");
            assert_eq!(back.raw(), raw);
        }
    }

    /// A one-quantum step must be visible on the wire: this is the property that
    /// made `f64` unacceptable (two neighbouring quanta printed the same decimal).
    #[test]
    fn one_quantum_is_one_integer_step_and_never_collapses() {
        let base = 1_048_576_i64;
        let a = postcard::to_allocvec(&Fixed::from_raw(base)).unwrap();
        let b = postcard::to_allocvec(&Fixed::from_raw(base + 1)).unwrap();
        assert_ne!(a, b, "adjacent quanta must not encode to the same bytes");
        let decoded: Fixed = postcard::from_bytes(&b).unwrap();
        assert_eq!(decoded.raw() - Fixed::from_raw(base).raw(), 1);
    }

    /// `Display` stays human-facing decimal, so log lines and `assert_eq!`
    /// messages keep reading like the numbers people typed.
    #[test]
    fn display_still_prints_a_decimal_number() {
        assert_eq!(Fixed::from_whole(3).to_string(), "3");
        assert_eq!(Fixed::from_milli(1500).to_string(), "1.5");
    }
}
