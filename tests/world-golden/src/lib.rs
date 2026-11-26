//! The committed golden for the bytes `world-gen` puts on disk.
//!
//! # What this crate pins
//!
//! [`render`] generates one world for every [`Archetype`] and every seed in
//! [`SEED_VALUES`], encodes it with `postcard` (the codec committed by
//! `crates/world-store`), and records
//!
//! * the BLAKE3 digest of those bytes,
//! * the five layer summary counters that a human can read in a diff, and
//! * the `content_hash` of the content pack the binary was built with.
//!
//! A digest alone tells you *that* something changed; the counters tell you
//! *which* layer moved. That pairing is the whole point of the extra lines: the
//! golden has to be diagnosable, not just red.
//!
//! # Why a file instead of a test
//!
//! `crates/world-gen` already compares two in-process runs. That proves the
//! generator is deterministic *today*; it does not stop a change from silently
//! rewriting the stored-world bytes of yesterday. The file in
//! [`GOLDEN_RELATIVE_PATH`] is the only artifact in the repository that goes red
//! when a field is appended to, removed from, reordered in, or re-derived by
//! [`WorldOutput`].
//!
//! # Determinism
//!
//! Nothing here reads the clock, the network, the environment or a random
//! source: the seeds are constants of this crate and every random draw happens
//! inside `world-gen` through `world-rng`'s purpose-keyed streams. Rendering
//! twice in the same process, or in two processes on the same machine, produces
//! byte-identical output.
//!
//! The golden is a *same-machine* pin only. `postcard` is endianness-agnostic and
//! the generator is integer/fixed-point, so cross-platform identity is expected,
//! but it is **not verified by this crate** (see `README.md`).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fmt::{self, Write as _};
use std::path::PathBuf;

use world_domain::{DatasetVersion, GeneratorVersion};
use world_gen::{
    Archetype, GenError, WorldGenInput, WorldOutput, WorldRecipe, WorldSeed, generate,
};

/// The committed golden, relative to this crate's manifest directory.
pub const GOLDEN_RELATIVE_PATH: &str = "golden/world-golden.txt";

/// The first line of the golden: the format name and its revision.
///
/// It is a line of its own rather than a comment so a parser cannot silently
/// accept a file written by a different revision of the format.
pub const GOLDEN_HEADER: &str = "world-golden v1";

/// The separator between a key and its value.
///
/// Exactly one ASCII space on each side: `key = value`.
pub const KEY_VALUE_SEPARATOR: &str = " = ";

/// Number of [`Archetype`] variants the golden covers (all of them).
pub const ARCHETYPE_COUNT: usize = 11;

/// Number of seeds each archetype is generated with.
pub const SEED_COUNT: usize = 3;

/// The fixed seeds, in the order they are rendered per archetype.
///
/// `1` is the smallest legal seed, `0xFF` is a short seed whose high bytes are
/// zero, and `0xDEAD_BEEF_CAFE_F00D` is a full-width seed with both halves busy.
/// Together they cover the three shapes of seed a caller actually passes without
/// pretending to be a statistical sample.
pub const SEED_VALUES: [u64; SEED_COUNT] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_00FF,
    0xDEAD_BEEF_CAFE_F00D,
];

/// Vector lines emitted per generated world.
pub const RECORDS_PER_WORLD: usize = 7;

/// Worlds in the golden: every archetype crossed with every seed.
pub const WORLD_COUNT: usize = ARCHETYPE_COUNT * SEED_COUNT;

/// Provenance lines that describe the file rather than one world.
pub const PROVENANCE_RECORD_COUNT: usize = 1;

/// Summary lines appended after the per-world records.
pub const SUMMARY_RECORD_COUNT: usize = 2;

/// Vector lines expected in a complete golden, beside the header.
pub const EXPECTED_VECTOR_COUNT: usize =
    PROVENANCE_RECORD_COUNT + WORLD_COUNT * RECORDS_PER_WORLD + SUMMARY_RECORD_COUNT;

/// The per-world fields, in the order they appear in a record.
///
/// Exposed as a constant so `--check` and the tests agree on the field list
/// instead of restating it.
pub const WORLD_FIELDS: [&str; RECORDS_PER_WORLD] = [
    "output_blake3",
    "generator_version",
    "dataset_version",
    "biosphere",
    "civilization",
    "narrative",
    "feedback",
];

/// The key of the "how many worlds" summary line.
pub const ALL_COUNT_KEY: &str = "world.all.count";

/// The key of the "how many archetypes" summary line.
pub const ARCHETYPE_COUNT_KEY: &str = "world.archetypes.count";

/// The key recording *which* content pack the worlds were generated from.
///
/// `WorldOutput` embeds the dataset version but not its hash, so without this
/// line a content-pack edit would show up only as 33 unexplained digest moves.
/// With it, the first differing line of a `--check` says whether the data or the
/// code moved — and the two call for opposite responses.
pub const DATASET_CONTENT_HASH_KEY: &str = "world.dataset.content_hash";

/// Absolute path of the committed golden on this machine.
///
/// Derived from `CARGO_MANIFEST_DIR`, never from the working directory, so the
/// binary can be run from anywhere.
#[must_use]
pub fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_RELATIVE_PATH)
}

/// Every archetype name in the golden, sorted.
///
/// Sorting happens here, once, so the file order is a property of this function
/// and not of [`Archetype::ALL`]. A variant added upstream cannot silently move
/// existing lines to a different position.
#[must_use]
pub fn archetype_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Archetype::ALL
        .iter()
        .map(|archetype| archetype.as_str())
        .collect();
    names.sort_unstable();
    names
}

/// Render the golden file's full text.
#[must_use]
pub fn render() -> String {
    render_with_count().0
}

/// Render the golden and report how many vector lines it contains.
///
/// The count is produced by the same pass that writes the lines, so a caller
/// comparing counts is comparing the writer against the writer, not against a
/// constant that could be edited to match a bug.
#[must_use]
pub fn render_with_count() -> (String, usize) {
    let mut vectors = Vectors::new();
    // Provenance first: when the pack changes, the very first differing line says
    // "the data moved", before 231 digest lines say "something moved".
    vectors.push(DATASET_CONTENT_HASH_KEY, dataset_content_hash());
    for archetype in sorted_archetypes() {
        for raw_seed in SEED_VALUES {
            push_world(&mut vectors, archetype, raw_seed);
        }
    }
    vectors.push(ALL_COUNT_KEY, WORLD_COUNT);
    vectors.push(ARCHETYPE_COUNT_KEY, ARCHETYPE_COUNT);
    vectors.finish()
}

/// The pinned `content_hash` of the content pack this binary was built with.
///
/// Taken from [`world_content::ContentPack::embedded`], i.e. from the bytes
/// `include_str!` compiled into the binary. Reading `assets/content/manifest.json`
/// from disk instead would report the *working tree* hash, which silently differs
/// from the hash the generator used whenever the build is stale.
fn dataset_content_hash() -> String {
    match world_content::ContentPack::embedded() {
        Ok(pack) => pack.content_hash().to_owned(),
        Err(_) => CONTENT_PACK_FAILURE.to_owned(),
    }
}

/// Split one golden line into its key and value.
///
/// Returns `None` for the header, for blank lines, and for anything that does not
/// carry both a non-empty key and a non-empty value separated by
/// [`KEY_VALUE_SEPARATOR`].
#[must_use]
pub fn parse_vector_line(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(KEY_VALUE_SEPARATOR)?;
    if key.trim().is_empty() || value.trim().is_empty() {
        return None;
    }
    Some((key, value))
}

/// Count the vector lines in `text`, ignoring the header and anything unparsable.
#[must_use]
pub fn count_vectors(text: &str) -> usize {
    text.lines()
        .filter(|line| parse_vector_line(line).is_some())
        .count()
}

/// The archetypes in golden order: by [`Archetype::as_str`], ascending.
fn sorted_archetypes() -> Vec<Archetype> {
    let mut archetypes = Archetype::ALL.to_vec();
    archetypes.sort_unstable_by_key(|archetype| archetype.as_str());
    archetypes
}

/// Append the seven vector lines of one world.
///
/// A failure is rendered as a value, never as a panic: a golden run that dies
/// tells you nothing about *which* combination broke, and the point of this file
/// is that "this combination started failing" is a visible red diff.
fn push_world(vectors: &mut Vectors, archetype: Archetype, raw_seed: u64) {
    let prefix = format!("world.{}.{:016x}.", archetype.as_str(), raw_seed);
    let outcome = match WorldSeed::new(raw_seed) {
        Ok(seed) => generate_world(archetype, seed),
        // Unreachable with `SEED_VALUES` (it rejects zero), kept so the record
        // count stays at seven even if a seed constant is ever edited badly.
        Err(_) => Err("ZeroSeed".to_owned()),
    };
    match outcome {
        Ok(output) => {
            let digest = digest_of(&output).unwrap_or_else(|_| ENCODE_FAILURE.to_owned());
            vectors.push(&format!("{prefix}output_blake3"), digest);
            vectors.push(
                &format!("{prefix}generator_version"),
                generator_version_text(output.generator_version),
            );
            vectors.push(
                &format!("{prefix}dataset_version"),
                dataset_version_text(output.dataset_version),
            );
            vectors.push(&format!("{prefix}biosphere"), biosphere_summary(&output));
            vectors.push(
                &format!("{prefix}civilization"),
                civilization_summary(&output),
            );
            vectors.push(&format!("{prefix}narrative"), narrative_summary(&output));
            vectors.push(&format!("{prefix}feedback"), feedback_summary(&output));
        }
        Err(variant) => {
            let marker = format!("ERROR:{variant}");
            for field in WORLD_FIELDS {
                vectors.push(&format!("{prefix}{field}"), &marker);
            }
        }
    }
}

/// Rendered in place of a digest when `postcard` refuses to encode a world.
///
/// Its own token, never an `ERROR:` from the generator, so a reader can tell "the
/// generator broke" from "the codec broke".
const ENCODE_FAILURE: &str = "ERROR:EncodeFailed";

/// Rendered in place of a hash when the embedded content pack cannot be loaded.
const CONTENT_PACK_FAILURE: &str = "ERROR:ContentPack";

/// Generate one world: the only place this crate calls `world-gen`.
fn generate_world(archetype: Archetype, seed: WorldSeed) -> Result<WorldOutput, String> {
    let mut recipe = WorldRecipe::new(seed);
    recipe.archetype = archetype;
    generate(&WorldGenInput::new(recipe)).map_err(|error| error_variant(&error).to_owned())
}

/// The stable spelling of a generator error inside a golden value.
///
/// The match is exhaustive on purpose: adding a [`GenError`] variant upstream must
/// be a compile error here, so the new variant gets a name in the golden's
/// vocabulary instead of silently entering it as `Other`.
fn error_variant(error: &GenError) -> &'static str {
    match error {
        GenError::InvalidConfig { .. } => "InvalidConfig",
        GenError::GeneratorVersionMismatch { .. } => "GeneratorVersionMismatch",
        GenError::NotImplemented { .. } => "NotImplemented",
        GenError::LayerFailed { .. } => "LayerFailed",
        GenError::Invariant { .. } => "Invariant",
        GenError::Rng { .. } => "Rng",
        GenError::Content { .. } => "Content",
        GenError::Quantise { .. } => "Quantise",
    }
}

/// Encode any golden-relevant value the way the on-disk format encodes a world.
///
/// Generic over `serde::Serialize` so the dependency on `serde` is the trait that
/// `postcard` actually needs, not an accidental re-export.
fn postcard_bytes<T>(value: &T) -> Result<Vec<u8>, postcard::Error>
where
    T: serde::Serialize,
{
    postcard::to_allocvec(value)
}

/// `blake3(postcard(WorldOutput))` as lowercase hex.
fn digest_of(output: &WorldOutput) -> Result<String, postcard::Error> {
    let bytes = postcard_bytes(output)?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

/// The generator version, taken through `world-domain`'s newtype so the golden
/// records a [`GeneratorVersion`] and not a bare `u32`.
fn generator_version_text(version: GeneratorVersion) -> u32 {
    version.get()
}

/// The dataset version, taken through `world-domain`'s newtype so the golden
/// records a [`DatasetVersion`] and not a bare `u32`.
fn dataset_version_text(version: DatasetVersion) -> u32 {
    version.get()
}

/// `<species_count>,<sapients>,<zones>` for L4.
fn biosphere_summary(output: &WorldOutput) -> String {
    format!(
        "species_count={},sapients={},zones={}",
        output.biosphere.species_count,
        output.biosphere.sapient_species.len(),
        output.biosphere.zones.len()
    )
}

/// `<society>,<population>,<tech>` for L5.
fn civilization_summary(output: &WorldOutput) -> String {
    format!(
        "society={},population={},tech={}",
        output.civilization.society.is_some(),
        output.civilization.population(),
        output.civilization.technology.max_level
    )
}

/// `<events>,<fate_anchors>` for L6.
fn narrative_summary(output: &WorldOutput) -> String {
    format!(
        "events={},fate_anchors={}",
        output.narrative.event_count, output.narrative.fate_anchor_count
    )
}

/// `<edges>` for the cross-layer feedback.
fn feedback_summary(output: &WorldOutput) -> String {
    format!("edges={}", output.feedback.len())
}

/// Accumulates the golden text and counts the lines it emitted.
///
/// The writer is the only thing that knows the line format; `--check` compares
/// against [`parse_vector_line`] and [`render_with_count`], so a format change
/// cannot pass by editing a constant.
struct Vectors {
    out: String,
    emitted: usize,
}

impl Vectors {
    /// A buffer already carrying [`GOLDEN_HEADER`] and its newline.
    fn new() -> Self {
        // 231 records of ~60 bytes plus slack: one allocation, no reallocs.
        let mut out = String::with_capacity(16 * 1024);
        out.push_str(GOLDEN_HEADER);
        out.push('\n');
        Self { out, emitted: 0 }
    }

    /// Append `key = value\n`.
    fn push(&mut self, key: &str, value: impl fmt::Display) {
        writeln!(self.out, "{key}{KEY_VALUE_SEPARATOR}{value}")
            .expect("writing into a String cannot fail");
        self.emitted += 1;
    }

    /// The finished text and the number of vector lines in it.
    fn finish(self) -> (String, usize) {
        (self.out, self.emitted)
    }
}
