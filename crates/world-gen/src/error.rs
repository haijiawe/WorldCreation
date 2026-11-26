//! The two error types a caller of this crate can observe.
//!
//! [`ConfigError`] is produced by [`crate::config`] when a [`crate::WorldRecipe`]
//! is malformed: it is the "the caller described a world that cannot exist"
//! error and is always raised *before* any layer runs.
//!
//! [`GenError`] is produced by the pipeline. It wraps [`ConfigError`], adds the
//! layer that failed, and carries the version-gate refusal. Every variant is a
//! deterministic function of the input: none of them can depend on the machine,
//! the clock, thread scheduling or file system state.

use thiserror::Error;
use world_math::QuantiseError;
use world_rng::RngError;

use crate::types::Layer;
use crate::version::GeneratorVersion;

/// Why a [`crate::WorldRecipe`] cannot be turned into a world.
///
/// Ranges are stated in the units the field is written in, so a UI can show the
/// same numbers it validated against. `value`/`min`/`max` are `f64` because
/// fixed-point recipe quantities are authored and displayed as decimals.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ConfigError {
    /// A zero seed was requested.
    ///
    /// `0` is reserved: it is the "unset" value of a Java-style `long` seed and
    /// every derived seed would be indistinguishable from the default world.
    #[error("world seed 0 is reserved and never describes a world (use a non-zero u64)")]
    ZeroSeed,

    /// A numeric field is outside its declared range.
    #[error("`{field}` is out of range: {value} is not in [{min}, {max}]")]
    OutOfRange {
        /// Name of the offending recipe field, as written in the spec.
        field: &'static str,
        /// The rejected value.
        value: f64,
        /// Inclusive lower bound.
        min: f64,
        /// Inclusive upper bound.
        max: f64,
    },

    /// A numeric field is not finite, or could not be quantised to Q20.
    #[error("`{field}` must be a finite decimal that fits Q20 fixed-point")]
    NotQuantisable {
        /// Name of the offending recipe field.
        field: &'static str,
    },

    /// A text field is empty where the spec requires content.
    #[error("`{field}` must not be empty")]
    EmptyField {
        /// Name of the offending recipe field.
        field: &'static str,
    },

    /// A text field exceeds its maximum length in bytes.
    #[error("`{field}` is {len} bytes, above the limit of {max}")]
    TooLong {
        /// Name of the offending recipe field.
        field: &'static str,
        /// Actual length in UTF-8 bytes.
        len: usize,
        /// Maximum allowed length in UTF-8 bytes.
        max: usize,
    },

    /// A text field contains an ASCII control character.
    ///
    /// Names reach logs, file names and the UI; control characters would let a
    /// recipe smuggle a terminal escape sequence into an otherwise plain name.
    #[error("`{field}` contains a control character")]
    ControlCharacter {
        /// Name of the offending recipe field.
        field: &'static str,
    },

    /// `species_cap` was set below `sapient_species_count`, which leaves no room
    /// for the requested sapients plus any non-sapient species at all.
    #[error(
        "`species_cap` ({species_cap}) is smaller than `sapient_species_count` ({sapient_species_count})"
    )]
    SpeciesCapTooSmall {
        /// The configured cap.
        species_cap: u16,
        /// The configured number of sapient species.
        sapient_species_count: u16,
    },
}

/// Why world generation failed.
///
/// The pipeline is total or nothing: any `Err` means the caller gets no world at
/// all, never a half-populated one.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum GenError {
    /// The recipe was rejected before any layer ran.
    #[error("invalid world config: {source}")]
    InvalidConfig {
        /// The failing recipe check.
        #[source]
        source: ConfigError,
    },

    /// The caller expected a generator version this build does not implement.
    ///
    /// Recomputing would silently produce a *different* world from the same
    /// seed, so the request is refused instead
    /// (`VirtualWorldEngine.ts:241-248`).
    #[error("generator version mismatch: found {found}, expected {expected}")]
    GeneratorVersionMismatch {
        /// Version the caller asked for (e.g. read from a stored snapshot).
        found: GeneratorVersion,
        /// Version this build implements ([`crate::CURRENT_GENERATOR_VERSION`]).
        expected: GeneratorVersion,
    },

    /// The layer exists in the pipeline but its generator is not written yet.
    ///
    /// This is the placeholder contract: L2..L6 return it until their owner
    /// implements them, and the pipeline converts it into a hard failure.
    #[error("layer {layer} is not implemented yet")]
    NotImplemented {
        /// The layer that has no implementation.
        layer: Layer,
    },

    /// A layer failed; the inner error says why.
    ///
    /// The layer is recorded here so the caller can report *where* generation
    /// stopped without parsing the message.
    #[error("layer {layer} failed: {source}")]
    LayerFailed {
        /// The failing layer.
        layer: Layer,
        /// The underlying cause.
        #[source]
        source: Box<GenError>,
    },

    /// A layer broke one of its own output invariants.
    ///
    /// This is a bug in the generator, not in the recipe, so it is a separate
    /// variant rather than [`Self::InvalidConfig`].
    #[error("layer {layer} broke invariant `{rule}`")]
    Invariant {
        /// The layer that produced the invalid output.
        layer: Layer,
        /// Stable identifier of the violated rule.
        rule: &'static str,
    },

    /// A random draw failed (an empty bound, an empty range, a consumed stream).
    ///
    /// Every one of these is a generator bug: the keys and bounds are constants
    /// of this crate, so a failure can only mean the code asked for something
    /// impossible.
    #[error("random draw failed: {source}")]
    Rng {
        /// The underlying RNG refusal.
        #[source]
        source: RngError,
    },

    /// The content data pack could not be used, or does not describe this world.
    ///
    /// The pack is compiled into the binary (`world-content`), so this is an
    /// authoring bug or a corrupted build, never a recipe problem: it is separate
    /// from [`Self::InvalidConfig`] for that reason.
    #[error("content: {path}: {reason}")]
    Content {
        /// Document inside the pack that is at fault.
        path: String,
        /// What is wrong with it.
        reason: String,
    },

    /// A computed value could not be quantised to Q20 (`NaN`, `±∞`, or too
    /// large for the fixed-point range).
    ///
    /// Reaching this means a generator formula produced a non-finite or absurd
    /// intermediate value; it is never a recipe problem.
    #[error("quantisation failed: {source}")]
    Quantise {
        /// The underlying quantisation refusal.
        #[source]
        source: QuantiseError,
    },
}

impl GenError {
    /// Attribute a failure to `layer` if it is not attributed yet.
    ///
    /// Nested attribution is a no-op, so wrapping at every level of the pipeline
    /// does not build `L2 failed: L2 failed: ...` chains.
    #[must_use]
    pub fn in_layer(self, layer: Layer) -> Self {
        match self {
            Self::LayerFailed { .. } | Self::NotImplemented { .. } => self,
            other => Self::LayerFailed {
                layer,
                source: Box::new(other),
            },
        }
    }

    /// The layer this error is attributed to, if any.
    #[must_use]
    pub fn layer(&self) -> Option<Layer> {
        match self {
            Self::NotImplemented { layer } | Self::LayerFailed { layer, .. } => Some(*layer),
            Self::Invariant { layer, .. } => Some(*layer),
            _ => None,
        }
    }
}

impl GenError {
    /// A content-pack failure, attributed to the document at fault.
    ///
    /// A constructor rather than `From<world_content::ContentError>` so the pack
    /// path is always recorded: `ContentError` carries its own path for load
    /// failures, but resolution failures (an archetype the pack lacks) have none.
    #[must_use]
    pub fn content(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Content {
            path: path.into(),
            reason: reason.into(),
        }
    }
}

impl From<world_content::ContentError> for GenError {
    fn from(source: world_content::ContentError) -> Self {
        Self::Content {
            path: source.path().to_owned(),
            reason: source.to_string(),
        }
    }
}

impl From<ConfigError> for GenError {
    fn from(source: ConfigError) -> Self {
        Self::InvalidConfig { source }
    }
}

impl From<RngError> for GenError {
    fn from(source: RngError) -> Self {
        Self::Rng { source }
    }
}

impl From<QuantiseError> for GenError {
    fn from(source: QuantiseError) -> Self {
        Self::Quantise { source }
    }
}
