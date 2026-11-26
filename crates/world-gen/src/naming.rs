//! Deterministic name generation from the compiled content pack.
//!
//! World generation needs names in five channels — stars, planets and places,
//! factions, persons, and species — and every one of them has to be a pure
//! function of the world seed. This module is the single implementation of that
//! function: L4 (species), L5 (factions, settlements, persons) and L6 (narrative
//! anchors) all call [`NameResolver`] instead of inventing their own scheme, so a
//! name can never depend on layer order or on which layer happened to ask first.
//!
//! # Inputs
//!
//! All three documents come from the content pack ([`crate::content::ResolvedContent`]):
//!
//! * `rules/naming.json` ([`NamingRules`]) — per-channel syllable bounds and
//!   allowed pattern ids, per-archetype pattern ids, and the global bounds no
//!   name may leave.
//! * `names/patterns.json` ([`NamePattern`]) — the pattern table: syllable
//!   shapes, separator, capitalisation, tone, which channels a pattern serves,
//!   and its sampling weight.
//! * `names/syllables.json` ([`Syllables`]) — the syllable inventory (onsets,
//!   nuclei, codas) and the phonotactics that restrict how they may combine.
//!
//! # Algorithm
//!
//! 1. **Resolve the candidate set once, at construction.** For a channel, a
//!    pattern is a candidate only if all of these hold:
//!    * it is listed in `naming.channels[channel].pattern_ids`,
//!    * it is listed in `naming.archetype_patterns[archetype]` (an `ice_world`
//!      must not draw from `exotic_flowing` just because a `jungle_world` does),
//!    * its `used_for` list contains the channel (the two lists must agree; a
//!      pattern that is allowed by one and not the other is a pack inconsistency
//!      and is refused, not silently unioned),
//!    * its `weight` is positive,
//!    * its `syllable_shapes`, intersected with `phonotactics.syllable_shapes`,
//!      is non-empty,
//!    * a syllable count exists that satisfies the pattern, the channel, and the
//!      global bounds at once.
//!
//!    If no pattern survives, the world is refused
//!    ([`NamingError::NoUsablePattern`]) rather than given a placeholder name.
//!    Resolving here means a bad pack fails on the first world, not on the
//!    thousandth name.
//!
//! 2. **Draw a pattern** by weight, then a syllable count uniformly inside the
//!    surviving `[min, max]`. Both draws come from the caller's [`RngStream`], so
//!    a name is a function of its key and of nothing else.
//!
//! 3. **Draw each syllable**: a shape (uniform over the candidate's usable
//!    shapes), then an onset, a nucleus and a coda as that shape requires. The
//!    `phonotactics.open_syllable_marker` coda (`"-"`) means "no coda", which is
//!    how the data expresses an open syllable. A syllable that lands on a
//!    `phonotactics.forbidden_onset_coda` pair is redrawn up to
//!    [`MAX_SYLLABLE_ATTEMPTS`] times.
//!
//! 4. **Join** the syllables with the pattern's separator and apply its
//!    capitalisation, then check the result against `naming.global_bounds`
//!    ([`GlobalBounds`]). A name outside those bounds is redrawn from step 2 up to
//!    [`MAX_NAME_ATTEMPTS`] times before the world is refused
//!    ([`NamingError::BoundsUnsatisfiable`]) — a name that cannot satisfy the
//!    pack is a pack bug, and silently truncating it would make the seed lie.
//!
//! # Decisions worth knowing
//!
//! * **Separator placement.** `NamePattern.separator` documents itself as
//!   "between syllables", so it is inserted between *every* pair of syllables,
//!   not once between two halves of a compound. With `separator: "-"` and three
//!   syllables the result is `Ka-li-no`, not `Ka-lino`.
//! * **Title case.** `Capitalization::TitleCase` documents itself as "each word
//!   capitalised", and a word is what the separator delimits, so it upper-cases
//!   the first character of every separator-delimited part. With an empty
//!   separator that is one word and therefore one capital (`Kalino`); with `'-'`
//!   it is `Ka'Li'No`. That is faithful to the declared semantics; if the
//!   apostrophe-separated result is judged ugly, the fix belongs in
//!   `names/patterns.json` (drop `title_case` for `exotic_flowing`, or accept and
//!   document the look) or in the `Capitalization` documentation — not in a
//!   silent divergence here.
//! * **Uniqueness is the caller's.** Two draws with different keys may produce
//!   the same string; the channel vocabulary is small by construction. A layer
//!   that needs unique names must retry with the next draw index and say so in
//!   its own module documentation.
//! * **Rules are refusals, not warnings.** An unknown syllable shape, a pattern
//!   id that names no pattern, a channel with no rule, an archetype with no
//!   pattern list, an onset longer than `phonotactics.max_onset_length`, or a
//!   charset this generator does not write in all fail the world. They are all
//!   pack-authoring mistakes, and a world built on a half-understood pack is
//!   worse than no world.
//! * **No floating point, no allocation-order dependence.** Weights are integers
//!   summed in `i64`, candidate lists follow the pack's file order, and lookups
//!   go through `BTreeMap`. The same inputs and the same key give the same string
//!   on every machine.

use std::collections::BTreeMap;

use thiserror::Error;
use world_content::{Capitalization, ChannelId, GlobalBounds, NamePattern, NamingRules, Syllables};
use world_rng::{RngError, RngKey, RngStream};

use crate::config::Archetype;
use crate::content::ResolvedContent;
use crate::error::GenError;

/// Pack document this module reads; used as the `path` of a [`GenError::Content`]
/// when a refusal is a pack problem rather than a recipe problem.
pub const NAMING_DOCUMENT: &str = "rules/naming.json";

/// How many times one syllable may be redrawn before the syllable draw gives up
/// with [`NamingError::BoundsUnsatisfiable`] on the `"internal"` channel. A
/// syllable failure is fatal for the call, not a request to redraw the name.
pub const MAX_SYLLABLE_ATTEMPTS: u32 = 32;

/// How many times one name may be redrawn before the world is refused.
pub const MAX_NAME_ATTEMPTS: u32 = 16;

/// Every naming channel, in the order the content pack documents them.
///
/// [`ChannelId`] lives in `world-content` and deliberately carries no `ALL`
/// constant of its own, so the exhaustive list lives here — next to the code that
/// must handle every variant.
pub const CHANNELS: [ChannelId; 5] = [
    ChannelId::StarName,
    ChannelId::PlaceName,
    ChannelId::FactionName,
    ChannelId::PersonalName,
    ChannelId::SpeciesName,
];

/// The syllable shapes the inventory supports.
///
/// The strings in `patterns.json` and `syllables.json` (`"cv"`, `"cvc"`, `"vc"`)
/// are this enum, spelled out. A shape is what decides which of onset, nucleus and
/// coda are present in one syllable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyllableShape {
    /// Onset then nucleus (`ka`).
    Cv,
    /// Onset, nucleus, coda (`kal`).
    Cvc,
    /// Nucleus then coda (`al`).
    Vc,
}

impl SyllableShape {
    /// Every shape, in the order the pack writes them.
    pub const ALL: [Self; 3] = [Self::Cv, Self::Cvc, Self::Vc];

    /// The shape's spelling in the content pack.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cv => "cv",
            Self::Cvc => "cvc",
            Self::Vc => "vc",
        }
    }

    /// Parses the pack spelling.
    ///
    /// Returns [`NamingError::UnknownShape`] for anything else, so a typo in the
    /// pack cannot quietly become a shorter name.
    pub fn parse(text: &str) -> Result<Self, NamingError> {
        match text {
            "cv" => Ok(Self::Cv),
            "cvc" => Ok(Self::Cvc),
            "vc" => Ok(Self::Vc),
            other => Err(NamingError::UnknownShape {
                shape: other.to_owned(),
            }),
        }
    }

    /// Whether a syllable of this shape starts with an onset.
    #[must_use]
    pub const fn has_onset(self) -> bool {
        matches!(self, Self::Cv | Self::Cvc)
    }

    /// Whether a syllable of this shape ends with a coda.
    #[must_use]
    pub const fn has_coda(self) -> bool {
        matches!(self, Self::Cvc | Self::Vc)
    }
}

/// Why a name could not be produced.
///
/// Every variant is a property of the content pack (or of the key namespace), not
/// of the world recipe: the recipe never selects a name directly.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NamingError {
    /// `rules/naming.json` has no rule for a channel this generator must fill.
    #[error("rules/naming.json has no `channels.{channel}` entry")]
    ChannelNotConfigured {
        /// The channel with no rule, spelled as the JSON key.
        channel: &'static str,
    },

    /// The archetype has no pattern list, so no name style is defined for it.
    #[error("rules/naming.json has no `archetype_patterns.{archetype}` entry")]
    ArchetypeNotConfigured {
        /// The archetype with no pattern list, spelled as the JSON id.
        archetype: &'static str,
    },

    /// A pattern id named by the pack does not exist in `names/patterns.json`.
    #[error("`{path}` names pattern `{id}`, which names/patterns.json does not define")]
    UnknownPatternId {
        /// Which list named the missing pattern (`channels.<channel>` or
        /// `archetype_patterns.<archetype>`).
        path: String,
        /// The id that was not found.
        id: String,
    },

    /// Every pattern for a channel was filtered out, so no name is possible.
    #[error(
        "channel `{channel}` has no usable pattern for archetype `{archetype}` \
         (no positive weight, no shared syllable shape, or no feasible syllable count)"
    )]
    NoUsablePattern {
        /// The channel that could not be filled.
        channel: &'static str,
        /// The archetype being generated.
        archetype: &'static str,
    },

    /// A channel and a pattern disagree about which channels the pattern serves.
    #[error(
        "pattern `{id}` is listed for channel `{channel}` but its `used_for` omits that channel"
    )]
    ChannelPatternDisagreement {
        /// The pattern id.
        id: String,
        /// The channel that listed it.
        channel: &'static str,
    },

    /// A syllable shape is not one of `cv`, `cvc`, `vc`.
    #[error("unknown syllable shape `{shape}` (expected one of cv, cvc, vc)")]
    UnknownShape {
        /// The unrecognised string, as written in the pack.
        shape: String,
    },

    /// An onset is longer than `phonotactics.max_onset_length` allows.
    #[error("onset `{onset}` is {len} characters, above phonotactics.max_onset_length = {max}")]
    OnsetTooLong {
        /// The offending onset.
        onset: String,
        /// Its length in characters.
        len: usize,
        /// The declared maximum.
        max: u8,
    },

    /// A syllable inventory list is empty, so no syllable can be built.
    #[error("names/syllables.json lists no {field}")]
    EmptyInventory {
        /// Which list was empty (`onsets`, `nuclei`, `codas`, or
        /// `phonotactics.syllable_shapes`).
        field: &'static str,
    },

    /// The declared charset is not one this generator writes in.
    #[error("names/syllables.json declares charset `{charset}`, which this generator cannot write")]
    UnsupportedCharset {
        /// The declared charset.
        charset: String,
    },

    /// A separator contains a letter, so joining with it would break the charset.
    #[error("pattern `{id}` uses separator `{separator}`, which is not punctuation or empty")]
    SeparatorNotPunctuation {
        /// The pattern id.
        id: String,
        /// The offending separator.
        separator: String,
    },

    /// The summed pattern weights do not fit the draw type.
    #[error("pattern weights for channel `{channel}` sum to {total}, above the maximum of {max}")]
    WeightOverflow {
        /// The channel whose weights overflowed.
        channel: &'static str,
        /// The computed sum.
        total: i64,
        /// The maximum a single draw can address.
        max: u32,
    },

    /// No draw sequence produced a name inside `naming.global_bounds`.
    #[error("channel `{channel}` produced no name inside global_bounds after {attempts} attempts")]
    BoundsUnsatisfiable {
        /// The channel that could not satisfy its bounds.
        channel: &'static str,
        /// How many whole-name draws were spent.
        attempts: u32,
    },

    /// A random draw was refused (an empty bound, or an exhausted stream).
    ///
    /// The bounds in this module are constants validated at construction, so this
    /// is a generator bug, not a pack problem.
    #[error("random draw failed: {source}")]
    Rng {
        /// The underlying refusal.
        #[source]
        source: RngError,
    },
}

impl From<RngError> for NamingError {
    fn from(source: RngError) -> Self {
        Self::Rng { source }
    }
}

impl From<NamingError> for GenError {
    fn from(source: NamingError) -> Self {
        match source {
            // A refused draw is a generator bug and keeps its own variant; every
            // other refusal is the content pack at fault.
            NamingError::Rng { source } => Self::Rng { source },
            other => Self::content(NAMING_DOCUMENT, other.to_string()),
        }
    }
}

/// One pattern that survived filtering, with the bounds and shapes it may use.
#[derive(Debug, Clone)]
struct Candidate<'a> {
    /// The pack pattern.
    pattern: &'a NamePattern,
    /// Positive sampling weight, as drawn.
    weight: u32,
    /// Fewest syllables any rule allows for this pattern.
    min_syllables: u8,
    /// Most syllables any rule allows for this pattern.
    max_syllables: u8,
    /// Shapes this pattern may use, already intersected with phonotactics, in
    /// pack order.
    shapes: Vec<SyllableShape>,
}

/// Every candidate for one channel, plus its cumulative draw table.
#[derive(Debug, Clone)]
struct ChannelPlan<'a> {
    /// Candidates in pack order.
    candidates: Vec<Candidate<'a>>,
    /// Sum of the candidate weights (fits `u32`; validated at construction).
    total_weight: u32,
}

impl<'a> ChannelPlan<'a> {
    /// Draws one candidate, weighted by `pattern.weight`.
    ///
    /// The walk is over candidates in pack order, so the mapping from a draw to a
    /// pattern is stable across runs and machines.
    fn choose(&self, stream: &mut RngStream) -> Result<&Candidate<'a>, NamingError> {
        let mut ticket = stream.next_u32_below(self.total_weight)?;
        for candidate in &self.candidates {
            if ticket < candidate.weight {
                return Ok(candidate);
            }
            ticket -= candidate.weight;
        }
        // Unreachable: `total_weight` is the exact sum of the candidate weights.
        Ok(&self.candidates[self.candidates.len() - 1])
    }
}

/// Generates names for one world, from one content pack.
///
/// Construction resolves and validates every channel up front (see the module
/// documentation), so [`Self::generate`] cannot fail for a pack reason — it can
/// only fail if the pack's own bounds are unsatisfiable, and that is reported.
///
/// ```no_run
/// # fn demo(content: &world_gen::ResolvedContent<'_>, key: world_rng::RngKey) {
/// let resolver = world_gen::naming::NameResolver::new(content).unwrap();
/// let mut stream = world_rng::RngStream::new(key);
/// let star = resolver
///     .generate(world_content::ChannelId::StarName, &mut stream)
///     .unwrap();
/// # let _ = star;
/// # }
/// ```
#[derive(Debug)]
pub struct NameResolver<'a> {
    /// The channel rules document.
    naming: &'a NamingRules,
    /// The syllable inventory document.
    syllables: &'a Syllables,
    /// Resolved per-channel candidate tables.
    plans: BTreeMap<ChannelId, ChannelPlan<'a>>,
    /// `(onset, coda)` pairs that may not meet inside one syllable.
    forbidden: Vec<(&'a str, &'a str)>,
    /// The `coda` value that means "this syllable is open".
    open_marker: &'a str,
    /// Maximum onset length in characters.
    max_onset_length: u8,
    /// The archetype these names are styled for.
    archetype: Archetype,
}

impl<'a> NameResolver<'a> {
    /// Resolves and validates every channel for one world.
    ///
    /// # Errors
    ///
    /// Returns a [`NamingError`] when the pack cannot produce a name for some
    /// channel: a missing channel rule, a missing archetype pattern list, a
    /// pattern id that names nothing, a channel that disagrees with a pattern's
    /// `used_for`, every pattern filtered out, an unknown syllable shape, an onset
    /// above `max_onset_length`, an empty inventory, an unsupported charset, a
    /// separator containing a letter, or weights that overflow the draw width.
    pub fn new(content: &ResolvedContent<'a>) -> Result<Self, NamingError> {
        let naming = content.naming;
        let syllables = content.syllables;
        let archetype = content.archetype_id;

        validate_charset(&syllables.charset)?;
        validate_inventory(syllables)?;

        let mut forbidden = Vec::with_capacity(syllables.phonotactics.forbidden_onset_coda.len());
        for pair in &syllables.phonotactics.forbidden_onset_coda {
            // `[onset, coda]`: the two may not meet inside one syllable.
            forbidden.push((pair[0].as_str(), pair[1].as_str()));
        }

        let mut allowed_shapes = Vec::with_capacity(syllables.phonotactics.syllable_shapes.len());
        for shape in &syllables.phonotactics.syllable_shapes {
            allowed_shapes.push(SyllableShape::parse(shape)?);
        }
        if allowed_shapes.is_empty() {
            return Err(NamingError::EmptyInventory {
                field: "phonotactics.syllable_shapes",
            });
        }

        let bounds = &naming.global_bounds;
        let archetype_patterns = naming.archetype_patterns.get(archetype.as_str()).ok_or(
            NamingError::ArchetypeNotConfigured {
                archetype: archetype.as_str(),
            },
        )?;

        // Every pattern id the archetype names must exist, so a typo fails here
        // instead of silently shrinking the style.
        for id in archetype_patterns {
            if !content.patterns.iter().any(|pattern| &pattern.id == id) {
                return Err(NamingError::UnknownPatternId {
                    path: format!("archetype_patterns.{}", archetype.as_str()),
                    id: id.clone(),
                });
            }
        }

        let mut plans = BTreeMap::new();
        for channel in CHANNELS {
            let rule = naming
                .channels
                .get(&channel)
                .ok_or(NamingError::ChannelNotConfigured {
                    channel: channel.as_str(),
                })?;

            for id in &rule.pattern_ids {
                if !content.patterns.iter().any(|pattern| &pattern.id == id) {
                    return Err(NamingError::UnknownPatternId {
                        path: format!("channels.{}", channel.as_str()),
                        id: id.clone(),
                    });
                }
            }

            let mut candidates = Vec::new();
            for id in &rule.pattern_ids {
                // A channel may only draw from patterns its archetype allows.
                if !archetype_patterns.iter().any(|allowed| allowed == id) {
                    continue;
                }
                let pattern = content
                    .patterns
                    .iter()
                    .find(|pattern| &pattern.id == id)
                    .ok_or_else(|| NamingError::UnknownPatternId {
                        path: format!("channels.{}", channel.as_str()),
                        id: id.clone(),
                    })?;

                if !pattern.used_for.contains(&channel) {
                    return Err(NamingError::ChannelPatternDisagreement {
                        id: pattern.id.clone(),
                        channel: channel.as_str(),
                    });
                }
                if pattern.weight <= 0 {
                    continue;
                }
                validate_separator(pattern)?;

                let mut shapes = Vec::new();
                for shape in &pattern.syllable_shapes {
                    let parsed = SyllableShape::parse(shape)?;
                    if allowed_shapes.contains(&parsed) {
                        shapes.push(parsed);
                    }
                }
                if shapes.is_empty() {
                    continue;
                }

                // The pattern, the channel and the global bounds must agree on at
                // least one syllable count.
                let lo = pattern
                    .min_syllables
                    .max(rule.min_syllables)
                    .max(bounds.min_syllables);
                let hi = pattern
                    .max_syllables
                    .min(rule.max_syllables)
                    .min(bounds.max_syllables);
                if lo > hi {
                    continue;
                }

                candidates.push(Candidate {
                    pattern,
                    weight: pattern.weight.cast_unsigned(),
                    min_syllables: lo,
                    max_syllables: hi,
                    shapes,
                });
            }

            if candidates.is_empty() {
                return Err(NamingError::NoUsablePattern {
                    channel: channel.as_str(),
                    archetype: archetype.as_str(),
                });
            }

            let total: i64 = candidates
                .iter()
                .map(|candidate| i64::from(candidate.weight))
                .sum();
            let total_weight = u32::try_from(total).map_err(|_| NamingError::WeightOverflow {
                channel: channel.as_str(),
                total,
                max: u32::MAX,
            })?;

            plans.insert(
                channel,
                ChannelPlan {
                    candidates,
                    total_weight,
                },
            );
        }

        Ok(Self {
            naming,
            syllables,
            plans,
            forbidden,
            open_marker: syllables.phonotactics.open_syllable_marker.as_str(),
            max_onset_length: syllables.phonotactics.max_onset_length,
            archetype,
        })
    }

    /// The archetype these names are styled for.
    #[must_use]
    pub const fn archetype(&self) -> Archetype {
        self.archetype
    }

    /// The naming rules document this resolver reads.
    #[must_use]
    pub const fn rules(&self) -> &'a NamingRules {
        self.naming
    }

    /// The pattern ids this world may use for `channel`, in pack order.
    ///
    /// Lets a caller choose deterministically between styles (for example "the
    /// faction's court style") instead of drawing blindly.
    #[must_use]
    pub fn pattern_ids(&self, channel: ChannelId) -> Vec<&'a str> {
        self.plans.get(&channel).map_or_else(Vec::new, |plan| {
            plan.candidates
                .iter()
                .map(|candidate| candidate.pattern.id.as_str())
                .collect()
        })
    }

    /// The syllable counts this world may use for `channel`, as a closed range.
    ///
    /// `None` when the channel is not configured, which [`Self::new`] already
    /// refuses, so a constructed resolver always answers `Some`.
    #[must_use]
    pub fn syllable_range(&self, channel: ChannelId) -> Option<(u8, u8)> {
        let plan = self.plans.get(&channel)?;
        let lo = plan
            .candidates
            .iter()
            .map(|candidate| candidate.min_syllables)
            .min()?;
        let hi = plan
            .candidates
            .iter()
            .map(|candidate| candidate.max_syllables)
            .max()?;
        Some((lo, hi))
    }

    /// Draws one name for `channel` from `stream`.
    ///
    /// The stream position advances by however many draws the name needed, so
    /// consecutive calls produce a deterministic sequence.
    ///
    /// # Errors
    ///
    /// Returns [`NamingError::BoundsUnsatisfiable`] if no draw sequence inside
    /// [`MAX_NAME_ATTEMPTS`] lands within `naming.global_bounds`, and
    /// [`NamingError::Rng`] if the stream is exhausted or a draw bound is empty.
    pub fn generate(
        &self,
        channel: ChannelId,
        stream: &mut RngStream,
    ) -> Result<String, NamingError> {
        let plan = self
            .plans
            .get(&channel)
            .ok_or(NamingError::ChannelNotConfigured {
                channel: channel.as_str(),
            })?;
        let bounds = &self.naming.global_bounds;

        for _ in 0..MAX_NAME_ATTEMPTS {
            let candidate = plan.choose(stream)?;
            let (name, syllables) = self.draw_name(candidate, stream)?;
            if self.fits_bounds(&name, syllables, bounds) {
                return Ok(name);
            }
        }

        Err(NamingError::BoundsUnsatisfiable {
            channel: channel.as_str(),
            attempts: MAX_NAME_ATTEMPTS,
        })
    }

    /// Draws one name for `channel`, starting a fresh stream at `key`.
    ///
    /// # Errors
    ///
    /// As [`Self::generate`].
    pub fn generate_from_key(
        &self,
        channel: ChannelId,
        key: RngKey,
    ) -> Result<String, NamingError> {
        let mut stream = RngStream::new(key);
        self.generate(channel, &mut stream)
    }

    /// Draws a whole name for one candidate pattern.
    ///
    /// Returns the rendered name and the syllable count it used, so the caller can
    /// check the global bounds without re-counting.
    ///
    /// A syllable that cannot be built inside [`MAX_SYLLABLE_ATTEMPTS`] fails the
    /// whole call: the caller propagates the error with `?`, it is not converted
    /// into a retry of the enclosing whole-name loop.
    fn draw_name(
        &self,
        candidate: &Candidate<'a>,
        stream: &mut RngStream,
    ) -> Result<(String, u8), NamingError> {
        let span = u32::from(
            candidate
                .max_syllables
                .checked_sub(candidate.min_syllables)
                .ok_or(NamingError::BoundsUnsatisfiable {
                    channel: "internal",
                    attempts: 0,
                })?,
        );
        let offset = stream.next_u32_below(span.saturating_add(1))?;
        // The span is at most 255 (a `u8` difference), so this cannot truncate.
        let count = u8::try_from(offset)
            .unwrap_or(u8::MAX)
            .saturating_add(candidate.min_syllables);

        let mut parts = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            parts.push(self.draw_syllable(candidate, stream)?);
        }

        let joined = parts.join(candidate.pattern.separator.as_str());
        let rendered = apply_capitalization(&joined, candidate.pattern.capitalization);
        Ok((rendered, count))
    }

    /// Draws one syllable, retrying when phonotactics forbid the onset/coda pair.
    fn draw_syllable(
        &self,
        candidate: &Candidate<'a>,
        stream: &mut RngStream,
    ) -> Result<String, NamingError> {
        for _ in 0..MAX_SYLLABLE_ATTEMPTS {
            let shape_index =
                stream.next_u32_below(u32::try_from(candidate.shapes.len()).map_err(|_| {
                    NamingError::EmptyInventory {
                        field: "pattern.syllable_shapes",
                    }
                })?)?;
            let shape = candidate.shapes[shape_index as usize];

            let onset = if shape.has_onset() {
                pick(stream, &self.syllables.onsets)?.as_str()
            } else {
                ""
            };
            let nucleus = pick(stream, &self.syllables.nuclei)?.as_str();
            let drawn_coda = if shape.has_coda() {
                pick(stream, &self.syllables.codas)?.as_str()
            } else {
                ""
            };
            // The open marker means "no coda at all".
            let coda = if drawn_coda == self.open_marker {
                ""
            } else {
                drawn_coda
            };

            if onset.chars().count() > usize::from(self.max_onset_length) {
                return Err(NamingError::OnsetTooLong {
                    onset: onset.to_owned(),
                    len: onset.chars().count(),
                    max: self.max_onset_length,
                });
            }
            if !onset.is_empty()
                && !coda.is_empty()
                && self.forbidden.iter().any(|(banned_onset, banned_coda)| {
                    *banned_onset == onset && *banned_coda == coda
                })
            {
                continue;
            }

            let mut syllable = String::with_capacity(onset.len() + nucleus.len() + coda.len() + 1);
            syllable.push_str(onset);
            syllable.push_str(nucleus);
            syllable.push_str(coda);
            return Ok(syllable);
        }

        Err(NamingError::BoundsUnsatisfiable {
            channel: "internal",
            attempts: MAX_SYLLABLE_ATTEMPTS,
        })
    }

    /// Whether `name` respects the pack's global bounds.
    fn fits_bounds(&self, name: &str, syllables: u8, bounds: &GlobalBounds) -> bool {
        let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
        if chars < bounds.min_chars || chars > bounds.max_chars {
            return false;
        }
        syllables >= bounds.min_syllables && syllables <= bounds.max_syllables
    }
}

/// Draws one item uniformly from a non-empty slice.
fn pick<'slice, T>(stream: &mut RngStream, items: &'slice [T]) -> Result<&'slice T, NamingError> {
    let bound =
        u32::try_from(items.len()).map_err(|_| NamingError::EmptyInventory { field: "unknown" })?;
    let index = stream.next_u32_below(bound)?;
    items
        .get(index as usize)
        .ok_or(NamingError::EmptyInventory { field: "unknown" })
}

/// Applies a pattern's capitalisation to a rendered name.
///
/// Only ASCII is rewritten: the inventory is ASCII by construction, and that is
/// checked by [`validate_charset`].
fn apply_capitalization(name: &str, capitalization: Capitalization) -> String {
    match capitalization {
        Capitalization::UpperCase => name.to_ascii_uppercase(),
        Capitalization::TitleCase => {
            // "Each word capitalised", where a word is what the separator delimits.
            // The separator is still in the string, so walk characters and
            // capitalise the first alphabetic character of each run.
            let mut out = String::with_capacity(name.len());
            let mut at_word_start = true;
            for character in name.chars() {
                if character.is_ascii_alphabetic() {
                    if at_word_start {
                        out.push(character.to_ascii_uppercase());
                        at_word_start = false;
                    } else {
                        out.push(character.to_ascii_lowercase());
                    }
                } else {
                    at_word_start = true;
                    out.push(character);
                }
            }
            out
        }
    }
}

/// Refuses a charset this generator cannot write.
fn validate_charset(charset: &str) -> Result<(), NamingError> {
    if charset == "ascii_lowercase" {
        return Ok(());
    }
    Err(NamingError::UnsupportedCharset {
        charset: charset.to_owned(),
    })
}

/// Refuses an inventory that cannot build a syllable, and onsets above the limit.
fn validate_inventory(syllables: &Syllables) -> Result<(), NamingError> {
    if syllables.onsets.is_empty() {
        return Err(NamingError::EmptyInventory { field: "onsets" });
    }
    if syllables.nuclei.is_empty() {
        return Err(NamingError::EmptyInventory { field: "nuclei" });
    }
    if syllables.codas.is_empty() {
        return Err(NamingError::EmptyInventory { field: "codas" });
    }
    let max = syllables.phonotactics.max_onset_length;
    for onset in &syllables.onsets {
        let len = onset.chars().count();
        if len > usize::from(max) {
            return Err(NamingError::OnsetTooLong {
                onset: onset.clone(),
                len,
                max,
            });
        }
    }
    Ok(())
}

/// Refuses a separator that would smuggle letters into a name.
fn validate_separator(pattern: &NamePattern) -> Result<(), NamingError> {
    if pattern
        .separator
        .chars()
        .any(|character| character.is_alphanumeric())
    {
        return Err(NamingError::SeparatorNotPunctuation {
            id: pattern.id.clone(),
            separator: pattern.separator.clone(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_content::{ContentPack, SpeciesTemplate};

    use super::*;
    use crate::config::Archetype;

    /// The embedded pack, which every "the real data works" test uses.
    fn pack() -> &'static ContentPack {
        ContentPack::embedded().expect("the embedded content pack loads")
    }

    /// The real resolved content for `archetype`.
    fn content(archetype: Archetype) -> ResolvedContent<'static> {
        ResolvedContent::resolve(pack(), archetype).expect("the archetype resolves")
    }

    /// The real naming resolver for `archetype`.
    fn resolver(archetype: Archetype) -> NameResolver<'static> {
        NameResolver::new(&content(archetype)).expect("the embedded pack resolves every channel")
    }

    /// A key in the naming namespace, different for each `(seed, entity, draw)`.
    fn key(seed: u64, entity: u128, draw: u32) -> RngKey {
        RngKey::builder()
            .world_seed(seed)
            .system_id(2)
            .entity_id(entity)
            .tick(0)
            .purpose(world_rng::Purpose::Name)
            .draw_index(draw)
            .build()
    }

    /// Every character a name may contain: the inventory letters plus the
    /// separators the pack uses.
    fn is_legal_name_character(character: char) -> bool {
        character.is_ascii_alphabetic() || character == '-' || character == '\''
    }

    #[test]
    fn every_archetype_resolves_every_channel() {
        for archetype in Archetype::ALL {
            let resolver = resolver(archetype);
            let content = content(archetype);
            assert_eq!(resolver.archetype(), archetype);
            let allowed = content
                .naming
                .archetype_patterns
                .get(archetype.as_str())
                .expect("the archetype lists patterns");
            for channel in CHANNELS {
                // The plan offers exactly the channel's declared patterns that the
                // archetype allows: the shipped pack never filters a candidate out
                // for a zero weight or a shape the inventory lacks, so this
                // intersection is the complete candidate list, in declaration
                // order.
                let expected: Vec<&str> = content.naming.channels[&channel]
                    .pattern_ids
                    .iter()
                    .map(String::as_str)
                    .filter(|id| allowed.iter().any(|allowed_id| allowed_id == id))
                    .collect();
                assert_eq!(
                    resolver.pattern_ids(channel),
                    expected,
                    "{archetype:?} {} must offer exactly the patterns both the \
                     channel and the archetype allow",
                    channel.as_str()
                );
                let (lo, hi) = resolver
                    .syllable_range(channel)
                    .unwrap_or_else(|| panic!("{archetype:?} must declare a range"));
                assert!(lo >= 1, "{archetype:?} {} lower bound", channel.as_str());
                assert!(lo <= hi, "{archetype:?} {} range", channel.as_str());
            }
        }
    }

    #[test]
    fn names_differ_by_key() {
        let resolver = resolver(Archetype::HighFantasy);
        let mut stream = RngStream::new(key(7, 1, 0));
        let mut names = Vec::new();
        for _ in 0..32 {
            let name = resolver
                .generate(ChannelId::PersonalName, &mut stream)
                .expect("a name");
            names.push(name);
        }
        // 32 draws from 20 onsets × 16 nuclei × shapes: a repeat is possible but
        // a stream that ignores the key would repeat always.
        let distinct = names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert!(
            distinct > 4,
            "32 personal names collapsed to {distinct} distinct values: {names:?}"
        );
    }

    #[test]
    fn same_key_gives_the_same_name_and_a_fresh_stream_agrees() {
        let resolver = resolver(Archetype::RealisticEarth);
        for entity in 0..16_u128 {
            let direct = resolver
                .generate_from_key(ChannelId::PlaceName, key(11, entity, 0))
                .expect("a name");
            let mut stream = RngStream::new(key(11, entity, 0));
            let streamed = resolver
                .generate(ChannelId::PlaceName, &mut stream)
                .expect("a name");
            assert_eq!(
                direct, streamed,
                "the convenience path must equal the stream path"
            );
        }
    }

    #[test]
    fn different_channels_from_one_key_do_not_collapse() {
        let resolver = resolver(Archetype::Custom);
        let mut names = Vec::new();
        for channel in CHANNELS {
            names.push(
                resolver
                    .generate_from_key(channel, key(5, 9, 0))
                    .expect("a name"),
            );
        }
        assert_eq!(names.len(), 5);
        let bounds = resolver.naming.global_bounds;
        // Not a hard guarantee for every key, but a shared stream would make the
        // first two collide immediately; this pins that each channel has its own
        // draw path. Each name must also sit inside the global bounds and stay
        // inside the charset the inventory validates.
        for (index, name) in names.iter().enumerate() {
            let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
            assert!(
                chars >= bounds.min_chars && chars <= bounds.max_chars,
                "channel {} produced `{name}` with {chars} characters, outside \
                 [{}, {}]",
                CHANNELS[index].as_str(),
                bounds.min_chars,
                bounds.max_chars
            );
            assert!(
                name.chars().all(is_legal_name_character),
                "channel {} produced `{name}` outside the charset",
                CHANNELS[index].as_str()
            );
        }
    }

    #[test]
    fn generated_names_respect_the_global_bounds_and_the_charset() {
        for archetype in Archetype::ALL {
            let content = content(archetype);
            let resolver = NameResolver::new(&content).expect("resolver");
            let bounds = content.naming.global_bounds;
            for channel in CHANNELS {
                for index in 0..40_u128 {
                    let name = resolver
                        .generate_from_key(channel, key(23, index, 0))
                        .unwrap_or_else(|error| {
                            panic!("{archetype:?} {}: {error}", channel.as_str())
                        });
                    let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
                    assert!(
                        chars >= bounds.min_chars && chars <= bounds.max_chars,
                        "{archetype:?} {}: `{name}` has {chars} characters, \
                         outside [{}, {}]",
                        channel.as_str(),
                        bounds.min_chars,
                        bounds.max_chars
                    );
                    for character in name.chars() {
                        assert!(
                            is_legal_name_character(character),
                            "{archetype:?} {}: `{name}` contains `{character}`",
                            channel.as_str()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn drawn_syllable_counts_stay_inside_the_candidate_range() {
        for archetype in Archetype::ALL {
            let resolver = resolver(archetype);
            for channel in CHANNELS {
                let plan = resolver
                    .plans
                    .get(&channel)
                    .unwrap_or_else(|| panic!("{archetype:?} {} plan", channel.as_str()));
                for candidate in &plan.candidates {
                    for draw in 0..24_u32 {
                        let mut stream = RngStream::new(key(31, 3, draw));
                        let (name, syllables) =
                            resolver.draw_name(candidate, &mut stream).expect("a name");
                        assert!(
                            syllables >= candidate.min_syllables
                                && syllables <= candidate.max_syllables,
                            "{} drew {syllables} syllables, outside [{}, {}]",
                            candidate.pattern.id,
                            candidate.min_syllables,
                            candidate.max_syllables
                        );
                        // Each syllable contributes at least one character, so a
                        // rendered name can never be shorter than its syllable
                        // count (this also rules out an empty name), and every
                        // character must come from the validated inventory plus
                        // the pattern separators.
                        let chars = name.chars().count();
                        assert!(
                            chars >= usize::from(syllables),
                            "{} drew `{name}` with {chars} characters for \
                             {syllables} syllables",
                            candidate.pattern.id
                        );
                        assert!(
                            name.chars().all(is_legal_name_character),
                            "{} drew `{name}` outside the charset",
                            candidate.pattern.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn archetype_narrows_the_pattern_set() {
        // ice_world may only use archaic_epic, exotic_harsh, place_short,
        // species_latin and star_designation; the species channel is the tightest
        // interesting intersection with the channel rule.
        let ice = resolver(Archetype::IceWorld);
        assert_eq!(
            ice.pattern_ids(ChannelId::SpeciesName),
            vec!["exotic_harsh", "species_latin"],
            "exotic_flowing must not reach an ice world"
        );

        let jungle = resolver(Archetype::JungleWorld);
        assert_eq!(
            jungle.pattern_ids(ChannelId::SpeciesName),
            vec!["exotic_flowing", "species_latin"],
            "the jungle style must not gain exotic_harsh"
        );
    }

    #[test]
    fn every_archetype_restricts_the_star_channel_to_its_own_styles() {
        // `star_designation` is listed for every archetype, so the star channel is
        // where the per-archetype list is easiest to read off.
        for archetype in Archetype::ALL {
            let resolver = resolver(archetype);
            let ids = resolver.pattern_ids(ChannelId::StarName);
            assert!(
                ids.contains(&"star_designation") || ids.contains(&"modern_compound"),
                "{archetype:?} lost its star styles: {ids:?}"
            );
            for id in ids {
                assert!(
                    content(archetype)
                        .archetype_patterns()
                        .iter()
                        .any(|pattern| pattern.id == id),
                    "{archetype:?} star pattern `{id}` is not in its archetype list"
                );
            }
        }
    }

    #[test]
    fn shapes_parse_and_reject() {
        assert_eq!(SyllableShape::parse("cv"), Ok(SyllableShape::Cv));
        assert_eq!(SyllableShape::parse("cvc"), Ok(SyllableShape::Cvc));
        assert_eq!(SyllableShape::parse("vc"), Ok(SyllableShape::Vc));
        assert_eq!(
            SyllableShape::parse("ccv"),
            Err(NamingError::UnknownShape {
                shape: "ccv".to_owned()
            })
        );
        assert_eq!(SyllableShape::ALL.len(), 3);
        assert!(SyllableShape::Cv.has_onset());
        assert!(!SyllableShape::Cv.has_coda());
        assert!(SyllableShape::Vc.has_coda());
        assert!(!SyllableShape::Vc.has_onset());
        assert!(SyllableShape::Cvc.has_onset() && SyllableShape::Cvc.has_coda());
        for shape in SyllableShape::ALL {
            assert_eq!(SyllableShape::parse(shape.as_str()), Ok(shape));
        }
    }

    #[test]
    fn title_case_capitalises_each_separated_word() {
        assert_eq!(
            apply_capitalization("kalino", Capitalization::TitleCase),
            "Kalino"
        );
        assert_eq!(
            apply_capitalization("ka-li-no", Capitalization::TitleCase),
            "Ka-Li-No"
        );
        assert_eq!(
            apply_capitalization("ka'li'no", Capitalization::TitleCase),
            "Ka'Li'No"
        );
        assert_eq!(
            apply_capitalization("ka-li-no", Capitalization::UpperCase),
            "KA-LI-NO"
        );
        assert_eq!(apply_capitalization("", Capitalization::TitleCase), "");
    }

    #[test]
    fn unresolved_content_is_built_from_the_real_pack_and_patched() {
        // Establishes the fixture the negative tests mutate: a real
        // `ResolvedContent` with hand-built naming documents.
        let base = content(Archetype::Custom);
        let patched = ResolvedContent {
            naming: base.naming,
            patterns: base.patterns,
            syllables: base.syllables,
            ..base
        };
        assert!(NameResolver::new(&patched).is_ok());
    }

    /// A minimal, valid pair of naming documents, cloned from the pack so a test
    /// can break exactly one thing.
    fn fixture() -> (
        NamingRules,
        Vec<NamePattern>,
        Syllables,
        ResolvedContent<'static>,
    ) {
        let base = content(Archetype::Custom);
        let naming = base.naming.clone();
        let patterns = base.patterns.to_vec();
        let syllables = base.syllables.clone();
        // Leak the owned documents so the returned `ResolvedContent` can borrow
        // them for the rest of the process: tests are short-lived and the volume
        // is tiny.
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let patterns: &'static [NamePattern] = Box::leak(patterns.into_boxed_slice());
        let syllables: &'static Syllables = Box::leak(Box::new(syllables));
        let content = ResolvedContent {
            naming,
            patterns,
            syllables,
            ..base
        };
        (
            naming.clone(),
            patterns.to_vec(),
            syllables.clone(),
            content,
        )
    }

    #[test]
    fn missing_channel_rule_is_refused() {
        let (mut naming, patterns, syllables, base) = fixture();
        naming.channels.remove(&ChannelId::PersonalName);
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::ChannelNotConfigured { channel }) => {
                assert_eq!(channel, "personal_name");
            }
            other => panic!("expected ChannelNotConfigured, got {other:?}"),
        }
    }

    #[test]
    fn missing_archetype_list_is_refused() {
        let (mut naming, patterns, syllables, base) = fixture();
        naming.archetype_patterns.remove("custom");
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::ArchetypeNotConfigured { archetype }) => {
                assert_eq!(archetype, "custom");
            }
            other => panic!("expected ArchetypeNotConfigured, got {other:?}"),
        }
    }

    #[test]
    fn unknown_pattern_id_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        patterns.retain(|pattern| pattern.id != "given_soft");
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::UnknownPatternId { path, id }) => {
                assert_eq!(id, "given_soft");
                assert!(
                    path.starts_with("channels.") || path.starts_with("archetype_patterns."),
                    "path was `{path}`"
                );
            }
            other => panic!("expected UnknownPatternId, got {other:?}"),
        }
    }

    #[test]
    fn channel_pattern_disagreement_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        for pattern in &mut patterns {
            if pattern.id == "given_soft" {
                pattern
                    .used_for
                    .retain(|channel| *channel != ChannelId::PersonalName);
            }
        }
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::ChannelPatternDisagreement { id, channel }) => {
                assert_eq!(id, "given_soft");
                assert_eq!(channel, "personal_name");
            }
            other => panic!("expected ChannelPatternDisagreement, got {other:?}"),
        }
    }

    #[test]
    fn no_usable_pattern_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        // Star names may only use modern_compound and star_designation; strangle
        // both so the channel has nothing left.
        for pattern in &mut patterns {
            if pattern.used_for.contains(&ChannelId::StarName) {
                pattern.weight = 0;
            }
        }
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::NoUsablePattern { channel, archetype }) => {
                assert_eq!(channel, "star_name");
                assert_eq!(archetype, "custom");
            }
            other => panic!("expected NoUsablePattern, got {other:?}"),
        }
    }

    #[test]
    fn unknown_shape_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        patterns[0].syllable_shapes = vec!["ccv".to_owned()];
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        assert!(matches!(
            NameResolver::new(&content),
            Err(NamingError::UnknownShape { shape }) if shape == "ccv"
        ));
    }

    #[test]
    fn onset_longer_than_the_declared_maximum_is_refused() {
        let (naming, patterns, mut syllables, base) = fixture();
        syllables.phonotactics.max_onset_length = 1;
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::OnsetTooLong { onset, len, max }) => {
                assert_eq!(len, 2, "`{onset}` should be a two-letter onset");
                assert_eq!(max, 1);
            }
            other => panic!("expected OnsetTooLong, got {other:?}"),
        }
    }

    #[test]
    fn empty_inventory_is_refused() {
        let (naming, patterns, mut syllables, base) = fixture();
        syllables.onsets.clear();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        assert!(matches!(
            NameResolver::new(&content),
            Err(NamingError::EmptyInventory { field }) if field == "onsets"
        ));
    }

    #[test]
    fn unsupported_charset_is_refused() {
        let (naming, patterns, mut syllables, base) = fixture();
        syllables.charset = "utf8_extended".to_owned();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        assert!(matches!(
            NameResolver::new(&content),
            Err(NamingError::UnsupportedCharset { charset }) if charset == "utf8_extended"
        ));
    }

    #[test]
    fn separator_containing_a_letter_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        patterns[0].separator = "x".to_owned();
        let bad_id = patterns[0].id.clone();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::SeparatorNotPunctuation { id, separator }) => {
                assert_eq!(id, bad_id);
                assert_eq!(separator, "x");
            }
            other => panic!("expected SeparatorNotPunctuation, got {other:?}"),
        }
    }

    #[test]
    fn unsatisfiable_global_bounds_are_refused_at_draw_time() {
        let (mut naming, patterns, syllables, base) = fixture();
        naming.global_bounds.min_chars = 200;
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        let resolver = NameResolver::new(&content).expect("construction only checks the range");
        let mut stream = RngStream::new(key(3, 3, 0));
        match resolver.generate(ChannelId::PlaceName, &mut stream) {
            Err(NamingError::BoundsUnsatisfiable { channel, attempts }) => {
                assert_eq!(channel, "place_name");
                assert_eq!(attempts, MAX_NAME_ATTEMPTS);
            }
            other => panic!("expected BoundsUnsatisfiable, got {other:?}"),
        }
    }

    #[test]
    fn a_fully_forbidden_onset_coda_inventory_exhausts_the_retries() {
        // Every onset is forbidden with every coda, the open marker is removed so
        // "no coda" is not available, and the only pattern demands a coda. The
        // phonotactic ban must therefore fire on every attempt.
        let (naming, mut patterns, mut syllables, base) = fixture();
        syllables.codas.retain(|coda| coda != "-");
        syllables.phonotactics.forbidden_onset_coda = syllables
            .onsets
            .iter()
            .flat_map(|onset| {
                syllables
                    .codas
                    .iter()
                    .map(move |coda| [onset.clone(), coda.clone()])
            })
            .collect();
        // Force the coda-bearing shape everywhere so an open syllable is no escape.
        for pattern in &mut patterns {
            pattern.syllable_shapes = vec!["cvc".to_owned()];
        }
        syllables.phonotactics.syllable_shapes = vec!["cvc".to_owned()];
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        let resolver = NameResolver::new(&content).expect("construction succeeds");
        let mut stream = RngStream::new(key(4, 4, 0));
        let error = resolver
            .generate(ChannelId::SpeciesName, &mut stream)
            .expect_err("every syllable must be banned");
        // The ban fires inside a single syllable draw, not in the whole-name loop:
        // `draw_syllable` burns MAX_SYLLABLE_ATTEMPTS and reports the "internal"
        // channel, and `generate` propagates that with `?` instead of retrying the
        // name. So this is the one reachable error, with exactly this attempt
        // count; an `Rng` failure cannot occur because the key builds a valid
        // stream and the local generator is deterministic.
        match error {
            NamingError::BoundsUnsatisfiable { channel, attempts } => {
                assert_eq!(channel, "internal");
                assert_eq!(attempts, MAX_SYLLABLE_ATTEMPTS);
            }
            other => panic!("expected the syllable-draw BoundsUnsatisfiable, got {other:?}"),
        }
    }

    #[test]
    fn every_channel_of_every_archetype_produces_stable_names_across_two_runs() {
        // The end-to-end determinism statement a layer depends on: two independent
        // resolvers built from the same pack produce identical names for identical
        // keys.
        for archetype in Archetype::ALL {
            let first = resolver(archetype);
            let second = resolver(archetype);
            for channel in CHANNELS {
                for entity in 0..8_u128 {
                    let left = first
                        .generate_from_key(channel, key(97, entity, 0))
                        .expect("a name");
                    let right = second
                        .generate_from_key(channel, key(97, entity, 0))
                        .expect("a name");
                    assert_eq!(
                        left,
                        right,
                        "{archetype:?} {} entity {entity} drifted",
                        channel.as_str()
                    );
                }
            }
        }
    }

    #[test]
    fn rules_and_channels_are_reachable() {
        let resolver = resolver(Archetype::ScienceFiction);
        assert_eq!(resolver.rules().dataset_version, 1);
        assert_eq!(CHANNELS.len(), 5);
        assert_eq!(
            resolver
                .plans
                .get(&ChannelId::SpeciesName)
                .expect("species plan")
                .total_weight,
            resolver
                .plans
                .get(&ChannelId::SpeciesName)
                .expect("species plan")
                .candidates
                .iter()
                .map(|candidate| candidate.weight)
                .sum::<u32>()
        );
    }

    #[test]
    fn an_open_syllable_marker_is_not_written_into_a_name() {
        // `"-"` in `codas` means "open syllable"; it must never leak into the text
        // except as a pattern separator.
        let syllables = pack().syllables();
        assert_eq!(syllables.phonotactics.open_syllable_marker, "-");
        let resolver = resolver(Archetype::HighFantasy);
        for channel in CHANNELS {
            for entity in 0..64_u128 {
                let name = resolver
                    .generate_from_key(channel, key(13, entity, 0))
                    .expect("a name");
                assert!(
                    !name.contains("--"),
                    "`{name}` looks like a leaked open marker"
                );
            }
        }
    }

    #[test]
    fn species_templates_are_not_needed_by_naming() {
        // Guards the negative: the resolver must not start depending on L4 data,
        // which would couple name generation to biosphere order.
        let (naming, patterns, syllables, base) = fixture();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let empty: &'static [SpeciesTemplate] = Box::leak(Vec::new().into_boxed_slice());
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            species: empty,
            ..base
        };
        assert!(NameResolver::new(&content).is_ok());
    }

    #[test]
    fn phonotactics_open_marker_and_shapes_match_the_documented_inventory() {
        let syllables = pack().syllables();
        assert_eq!(syllables.phonotactics.max_onset_length, 2);
        assert_eq!(
            syllables.phonotactics.syllable_shapes,
            vec!["cv".to_owned(), "cvc".to_owned(), "vc".to_owned()]
        );
        // The marker must be one of the codas, otherwise an open syllable would be
        // impossible and `cvc` would be the only coda shape.
        assert!(
            syllables
                .codas
                .iter()
                .any(|coda| coda == &syllables.phonotactics.open_syllable_marker)
        );
    }
}
