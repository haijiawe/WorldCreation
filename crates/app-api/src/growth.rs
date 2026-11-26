//! The growth journal: a projection of the prose a world already holds.
//!
//! `world-sim` records what happened; `narrative.sqlite` records how a model *said* it. The
//! training pipeline consumes those sentences as a growth corpus, one record per line, under a
//! wire format defined by `services/training/worldcreation_training/growth.py` — that Python
//! module is the contract, and this module is the only producer of what it reads.
//!
//! Nothing here invents prose. A record is:
//!
//! | field | source |
//! |---|---|
//! | `assistant` | `NarrativeRow::text`, byte for byte |
//! | `tick`, `sequence` | `NarrativeRow::tick` / `NarrativeRow::sequence` |
//! | `being_id` | the entity the row's `subject` names, as 32 lowercase hex |
//! | `kind` | the constant `"being_growth"` |
//! | `event` | the constant `"conversation"` |
//! | `payload.system` | [`SYSTEM_INSTRUCTION`], one constant line |
//! | `payload.user` | rendered from the row's `kind`, the being's name and the tick |
//! | `payload.quality` | [`QUALITY_UNASSESSED`], a named placeholder (see its docs) |
//! | `identifiers.being_names` | the being's display name |
//!
//! Two consequences of "projection, not generation" are load-bearing:
//!
//! * A row whose subject is **not** an existing being is not exportable — `being_id` must encode
//!   the being kind code and a non-zero counter, or the consumer rejects the whole line. Those
//!   rows are counted in [`GrowthSkipped`] rather than dropped silently.
//! * A world that never narrated has no `narrative.sqlite`, and that is not an error: the export
//!   is an empty journal plus a name index, with [`REASON_NARRATIVE_STORE_MISSING`] on the report.
//!   Note that [`NarrativeStore::open`] *creates* a missing database, so the absence has to be
//!   tested with `Path::is_file` before anything opens it.
//!
//! Output is deterministic and atomic. Determinism makes two exports of one world byte-identical
//! (the consumer's own promise is "two exports of the same archive with the same salt are
//! byte-identical", and a producer that reshuffles would break it); atomicity means a reader never
//! sees a half-written journal, because each file is written to a sibling temp name and renamed
//! over the target.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, WorldId};
use world_sim::WorldState;
use world_store::{NarrativeRow, NarrativeStore};

use crate::catalog::world_paths;
use crate::error::ApiError;

/// Subdirectory holding the export, relative to the world directory.
pub const GROWTH_DIR: &str = world_store::GROWTH_DIR;

/// The journal's file name, relative to [`growth_dir_of`].
pub const JOURNAL_FILE: &str = world_store::GROWTH_JOURNAL_FILE;

/// The name index's file name, beside [`JOURNAL_FILE`].
pub const NAMES_FILE: &str = world_store::GROWTH_NAMES_FILE;

/// `schema_version` of [`NAMES_FILE`]; the consumer accepts exactly `1`.
pub const NAMES_SCHEMA_VERSION: u32 = 1;

/// `details.reason` when the world has no prose side channel yet.
pub const REASON_NARRATIVE_STORE_MISSING: &str = "narrative-store-missing";

/// `details.reason` family for a row whose subject is not an existing being.
pub const REASON_SUBJECT_IS_NOT_A_BEING: &str = "subject-is-not-a-being";

/// `details.reason` when the export directory or one of its files cannot be written.
pub const REASON_GROWTH_DIR_UNWRITABLE: &str = "growth-dir-unwritable";

/// A neutral stand-in for a quality signal this producer does not have.
///
/// **We have no quality signal.** The row was accepted as narration for an approved proposal;
/// that is evidence it was *used*, not evidence of how good it is. Emitting `1.0` would claim a
/// measurement we never made, and `0.0` would get the sample filtered by the consumer's `0.3`
/// floor. So this constant is a neutral placeholder standing in for a signal the producer does not
/// have, chosen so the consumer's floor does not silently discard real prose, and recorded as a
/// known gap rather than computed from text length or anything else — a fake formula would be
/// worse than a named constant.
///
/// Replacing it is a data-quality task with its own instrument (a judge, a human rating, a
/// downstream loss); until then every exported record carries this one honest value.
pub const QUALITY_UNASSESSED: f64 = 0.5;

/// The one instruction line the corpus will be conditioned on.
///
/// It is a constant on purpose: the model that learned from the corpus is asked the same question
/// at inference time, so a per-record paraphrase would train on a prompt nobody ever sends.
pub const SYSTEM_INSTRUCTION: &str =
    "Narrate one moment of this being's life in a simulated world.";

/// The consumer's `GROWTH_KIND`: a line without it is skipped, not converted.
const RECORD_KIND: &str = "being_growth";

/// The consumer's event name for a being's own moment. A narrative row is always prose about one
/// being, so it is always a `conversation`; `reflection` is reserved for a later producer that has
/// something to say about the being's interior in the being's own voice.
const EVENT_CONVERSATION: &str = "conversation";

/// Stamped on errors raised by the pure entry point, which has no caller to take an id from.
///
/// [`crate::Workspace::growth_export`] re-stamps its own correlation id on the way out, so this
/// value is only ever seen by a direct [`growth_export`] caller.
const UNBOUND_CORRELATION_ID: &str = "growth_export";

/// Suffix of the sibling file an atomic write goes through.
const TEMP_SUFFIX: &str = ".tmp";

/// Rows a world holds that the journal cannot state truthfully.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthSkipped {
    /// Rows whose subject is not a being in the world state (a location, a region, or text that
    /// is not an entity id at all). `being_id` must encode the being kind code, so such a row has
    /// no honest record.
    pub subject_is_not_a_being: u64,
    /// Rows skipped because the narrative `kind` is not one this producer renders.
    ///
    /// A reserved counter, honestly reported: every kind a being's intent can currently produce
    /// (`idle`, `forage`, `rest`, `move`, `socialize`) renders as a `conversation`, so this is `0`
    /// today. It exists so that adding a kind the producer *cannot* render is a visible number in
    /// a report rather than a quietly shorter journal.
    pub other_kind: u64,
}

/// What one export produced, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthExportReport {
    /// 32 lowercase hex, the world the export belongs to.
    pub world_id: String,
    /// The world's display name, as the name index spells it.
    pub world_name: String,
    /// Absolute path of the journal that was written.
    pub journal_path: String,
    /// Absolute path of the name index that was written.
    pub names_path: String,
    /// Journal lines written: one per exportable narrative row.
    pub records_written: u64,
    /// Narrative rows the store returned, including the skipped ones.
    pub narrative_rows: u64,
    /// What was left out, by reason.
    pub skipped: GrowthSkipped,
    /// [`REASON_NARRATIVE_STORE_MISSING`] when the world never narrated; otherwise `None`.
    pub reason: Option<String>,
}

/// Which world to export. `None` means the world on screen, like every other read command.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthExportRequest {
    /// Optional 32-hex world id.
    pub world_id: Option<String>,
}

/// `<data_dir>/worlds/<world_id>/growth`.
///
/// Mirrors `cards_dir_of`: the layout owns the path, so an exporter cannot drift from the
/// directory the reader looks in.
#[must_use]
pub fn growth_dir_of(data_dir: &Path, world_id: WorldId) -> PathBuf {
    world_paths(data_dir, world_id).growth_dir()
}

/// One journal line, without its trailing newline.
///
/// Pure and deterministic: the same row and name always produce the same bytes, which is what
/// makes two exports of one world byte-identical.
///
/// # Panics
///
/// When `row.subject` is not an entity id. [`growth_export`] establishes that precondition before
/// calling this function, and a caller that skips it would otherwise get a `being_id` that is not
/// the being the row is about — a wrong record is worse than a loud failure.
#[must_use]
pub fn journal_line(row: &NarrativeRow, being_name: &str) -> String {
    let being = EntityId::from_base32(&row.subject)
        .expect("a narrative row's subject must be an entity id before it is exported");
    record_json(row, being, being_name)
}

/// Exports one world's prose side channel into its growth journal.
///
/// Reads `narrative.sqlite`, writes `<world dir>/growth/journal.jsonl` and
/// `<world dir>/growth/names.json`, and reports what it did. Both files are replaced atomically,
/// so a failed export leaves the previous export intact and never a truncated journal.
///
/// `state` is the world's current state: it supplies the display names and answers "is this
/// subject a being", which is the only question the consumer's `being_id` check asks (`kind` code
/// `4` and a non-zero counter). A world with no side channel is exported as an empty journal with
/// [`REASON_NARRATIVE_STORE_MISSING`], not an error.
///
/// # Errors
///
/// [`crate::ErrorCode::Internal`] with `details.reason = REASON_GROWTH_DIR_UNWRITABLE` when the
/// directory or a file cannot be written (the temp file is removed, so nothing is left half
/// written), or [`crate::ErrorCode::Internal`] when the side channel exists but cannot be read.
pub fn growth_export(
    data_dir: &Path,
    state: &WorldState,
    world_id: WorldId,
) -> Result<GrowthExportReport, ApiError> {
    let dir = growth_dir_of(data_dir, world_id);
    let journal_path = dir.join(JOURNAL_FILE);
    let names_path = dir.join(NAMES_FILE);

    // Read before writing: an unreadable side channel must fail without touching the export
    // directory, so a broken read never replaces a good export with a worse one.
    let (rows, reason) = narrative_rows(data_dir, world_id)?;

    let mut journal = String::new();
    let mut skipped = GrowthSkipped::default();
    let mut records_written: u64 = 0;
    for row in &rows {
        let Some(being_name) = being_name_of(state, row) else {
            skipped.subject_is_not_a_being += 1;
            continue;
        };
        journal.push_str(&journal_line(row, being_name));
        journal.push('\n');
        records_written += 1;
    }

    let names = names_document(world_id, state);

    write_atomic(&dir, JOURNAL_FILE, &journal)?;
    write_atomic(&dir, NAMES_FILE, &names)?;

    Ok(GrowthExportReport {
        world_id: world_id.to_hex(),
        world_name: state.meta.name.clone(),
        journal_path: journal_path.display().to_string(),
        names_path: names_path.display().to_string(),
        records_written,
        narrative_rows: rows.len() as u64,
        skipped,
        reason,
    })
}

/// The stored prose rows for `world_id`, plus the reason there are none when the file is absent.
///
/// `NarrativeStore::open` creates a missing database, so the absence has to be decided here: a
/// first export of a world that never narrated must report `narrative-store-missing`, not leave an
/// empty `narrative.sqlite` behind as if the world had spoken and said nothing.
fn narrative_rows(
    data_dir: &Path,
    world_id: WorldId,
) -> Result<(Vec<NarrativeRow>, Option<String>), ApiError> {
    let db = world_paths(data_dir, world_id).narratives();
    if !db.is_file() {
        return Ok((Vec::new(), Some(REASON_NARRATIVE_STORE_MISSING.to_string())));
    }

    let store = NarrativeStore::open(&db).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot open the narrative side channel {}: {error}",
                db.display()
            ),
            UNBOUND_CORRELATION_ID,
        )
    })?;

    // `rows_for_world` already orders by (tick, sequence), which is the order the journal must be
    // in: the consumer's own determinism check compares the file it reads with the order it sorts.
    let rows = store.rows_for_world(world_id).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the narrative side channel {}: {error}",
                db.display()
            ),
            UNBOUND_CORRELATION_ID,
        )
    })?;

    Ok((rows, None))
}

/// The display name of the being a row is about, or `None` when its subject is not a being.
fn being_name_of<'a>(state: &'a WorldState, row: &NarrativeRow) -> Option<&'a str> {
    let id = EntityId::from_base32(&row.subject).ok()?;
    state.being(id).map(|being| being.name.as_str())
}

/// The record itself. Field order is the wire order: append only.
#[derive(Serialize)]
struct GrowthRecord<'a> {
    event_id: String,
    world_id: String,
    kind: &'static str,
    tick: u64,
    sequence: u64,
    being_id: String,
    event: &'static str,
    payload: GrowthPayload<'a>,
    identifiers: GrowthIdentifiers<'a>,
}

/// The bytes a trainer conditions on. Field order is the wire order: append only.
#[derive(Serialize)]
struct GrowthPayload<'a> {
    system: &'static str,
    user: String,
    assistant: &'a str,
    quality: f64,
}

/// Names the consumer may redact; the record itself never spells them twice.
#[derive(Serialize)]
struct GrowthIdentifiers<'a> {
    being_names: [&'a str; 1],
}

/// Serialises one record for a subject already proven to be an entity id.
fn record_json(row: &NarrativeRow, being: EntityId, being_name: &str) -> String {
    let tick = row.tick.get();
    let sequence = row.sequence;
    let record = GrowthRecord {
        // Digits and hyphens only: the consumer's event-id pattern is
        // `^[A-Za-z0-9._\-]{1,128}$`, and (tick, sequence) is unique per world by the store's
        // primary key, so this id is unique without a random suffix.
        event_id: format!("growth-{tick}-{sequence}"),
        world_id: row.world_id.to_hex(),
        kind: RECORD_KIND,
        tick,
        sequence,
        // 32 lowercase hex of the raw 128 bits: kind code in the top eight bits, counter below —
        // exactly the shape `growth.py::_being_id` re-derives and validates.
        being_id: format!("{:032x}", being.raw()),
        event: EVENT_CONVERSATION,
        payload: GrowthPayload {
            system: SYSTEM_INSTRUCTION,
            user: user_instruction(row, being_name),
            // Verbatim. Rewording here would make the corpus a paraphrase of a world that never
            // said it, and the whole point of the export is that the prose is the stored prose.
            assistant: &row.text,
            quality: QUALITY_UNASSESSED,
        },
        identifiers: GrowthIdentifiers {
            being_names: [being_name],
        },
    };

    // Plain owned data with no map keys and no non-finite floats: serialisation cannot fail.
    serde_json::to_string(&record).expect("a growth record always serialises")
}

/// The deterministic user line: every word is a fact about the row, none is invented.
fn user_instruction(row: &NarrativeRow, being_name: &str) -> String {
    let tick = row.tick.get();
    let kind = row.kind.as_str();
    format!("At tick {tick}, {being_name} acted with the intent \"{kind}\". Narrate that moment.")
}

/// The `<world dir>/growth/names.json` document.
#[derive(Serialize)]
struct NamesDocument {
    schema_version: u32,
    worlds: BTreeMap<String, WorldNames>,
}

/// One world's names, keyed by world id in [`NamesDocument::worlds`].
#[derive(Serialize)]
struct WorldNames {
    being_names: Vec<String>,
    place_names: Vec<String>,
    world_name: String,
}

/// Every name this world's journal might have to be redacted against.
///
/// Ordered by entity id (the state's maps are `BTreeMap`s), so the file is deterministic without
/// a sort of its own — and sorted order means a reader can diff two exports line by line.
fn names_document(world_id: WorldId, state: &WorldState) -> String {
    let mut worlds = BTreeMap::new();
    worlds.insert(
        world_id.to_hex(),
        WorldNames {
            being_names: state
                .society
                .beings
                .values()
                .map(|being| being.name.clone())
                .collect(),
            place_names: state
                .physical
                .locations
                .values()
                .map(|location| location.name.clone())
                .collect(),
            world_name: state.meta.name.clone(),
        },
    );

    let document = NamesDocument {
        schema_version: NAMES_SCHEMA_VERSION,
        worlds,
    };
    let mut text = serde_json::to_string_pretty(&document)
        .expect("the names document is plain data and always serialises");
    text.push('\n');
    text
}

/// Replaces `dir/file_name` with `contents` through a sibling temp file.
///
/// The rename is the commit point: a reader either sees the previous file or the new one. A
/// failure before the rename removes the temp file, so a failed export leaves nothing behind that
/// a later reader could mistake for a partial journal.
fn write_atomic(dir: &Path, file_name: &str, contents: &str) -> Result<(), ApiError> {
    fs::create_dir_all(dir).map_err(|error| unwritable(dir, &error))?;

    let target = dir.join(file_name);
    let temp = dir.join(format!("{file_name}{TEMP_SUFFIX}"));
    if let Err(error) = fs::write(&temp, contents).and_then(|()| fs::rename(&temp, &target)) {
        let _ = fs::remove_file(&temp);
        return Err(unwritable(&target, &error));
    }
    Ok(())
}

/// `INTERNAL` + `growth-dir-unwritable` for any write failure under the export directory.
///
/// The export is derived data: a full disk or a read-only directory costs the user a re-run, not a
/// world, so the code stays `INTERNAL` and the reason names the one thing that can be fixed.
fn unwritable(path: &Path, error: &std::io::Error) -> ApiError {
    let message = format!("cannot write the growth export {}: {error}", path.display());
    ApiError::internal(message, UNBOUND_CORRELATION_ID)
        .with_details(serde_json::json!({ "reason": REASON_GROWTH_DIR_UNWRITABLE }))
}

#[cfg(test)]
mod tests {
    use super::*;

    use world_domain::{EntityKind, Tick};

    /// `AEAAAAAAAAAAAAAAAAAAAAAAAB`: kind code 4 (being), counter 1 — the same subject
    /// `tests/narrative_read.rs` stores its prose under.
    const BEING_SUBJECT: &str = "AEAAAAAAAAAAAAAAAAAAAAAAAB";

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x67; 16])
    }

    fn being_id() -> EntityId {
        EntityId::from_parts(EntityKind::Being, 1).expect("being id 1 exists")
    }

    fn row(subject: &str, kind: &str, text: &str) -> NarrativeRow {
        NarrativeRow::new(
            world_id(),
            Tick::new(4_200),
            7,
            "ai-fixture-0000000000000007",
            subject,
            kind,
            text,
        )
    }

    /// The index of a top-level key, so field order can be asserted without a schema.
    fn at(line: &str, needle: &str) -> usize {
        line.find(needle)
            .unwrap_or_else(|| panic!("{needle} must appear in {line}"))
    }

    #[test]
    fn journal_line_writes_the_record_the_consumer_parses() {
        let text = "I am simply waiting for the hunger to drop.";
        let line = journal_line(&row(BEING_SUBJECT, "socialize", text), "Mira");

        // One line of JSON, no trailing newline: the writer adds it, so a caller that joins lines
        // cannot accidentally produce a blank one.
        assert!(!line.contains('\n'), "a record is one line: {line}");
        assert!(line.starts_with('{') && line.ends_with('}'));

        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        assert_eq!(value["event_id"], "growth-4200-7");
        assert_eq!(value["world_id"], world_id().to_hex());
        assert_eq!(value["kind"], "being_growth");
        assert_eq!(value["tick"], 4_200);
        assert_eq!(value["sequence"], 7);
        assert_eq!(
            value["being_id"],
            format!("{:032x}", being_id().raw()),
            "being_id is the raw id as 32 lowercase hex"
        );
        assert_eq!(value["event"], "conversation");
        assert_eq!(value["payload"]["assistant"], text, "prose is verbatim");
        assert_eq!(value["payload"]["quality"], 0.5, "the named placeholder");
        assert_eq!(value["payload"]["system"], SYSTEM_INSTRUCTION);
        assert_eq!(value["identifiers"]["being_names"][0], "Mira");
    }

    #[test]
    fn journal_line_keeps_the_frozen_key_order() {
        let line = journal_line(
            &row(BEING_SUBJECT, "forage", "The basket was empty."),
            "Mira",
        );

        // Top level: the consumer reads objects by name, but the order is what makes two exports
        // byte-identical, so it is pinned here rather than left to the struct's evolution.
        let order = [
            "\"event_id\"",
            "\"world_id\"",
            "\"kind\"",
            "\"tick\"",
            "\"sequence\"",
            "\"being_id\"",
            "\"event\"",
            "\"payload\"",
            "\"identifiers\"",
        ];
        let mut previous = 0;
        for key in order {
            let index = at(&line, key);
            assert!(index >= previous, "{key} is out of order in {line}");
            previous = index;
        }

        // The payload's own order, and the fact that it is a nested object rather than spilled.
        // The needle starts at the key, not at a brace: `payload` is never the first key of the
        // record, so a `{"payload"` prefix would only ever match by accident.
        assert!(line.contains("\"payload\":{\"system\":"));
        let payload = at(&line, "\"payload\"");
        let system = at(&line, "\"system\"");
        let user = at(&line, "\"user\"");
        let assistant = at(&line, "\"assistant\"");
        let quality = at(&line, "\"quality\"");
        assert!(payload < system && system < user && user < assistant && assistant < quality);
    }

    #[test]
    fn journal_line_uses_an_event_id_inside_the_consumers_charset() {
        let line = journal_line(&row(BEING_SUBJECT, "idle", "Nothing moved."), "Mira");
        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        let event_id = value["event_id"].as_str().expect("event_id is a string");

        // `^[A-Za-z0-9._\-]{1,128}$`, spelled out because this crate takes no regex dependency.
        assert!(!event_id.is_empty() && event_id.len() <= 128);
        assert!(
            event_id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-')),
            "{event_id} must match the consumer's event-id pattern"
        );
        assert!(event_id.starts_with("growth-"));
    }

    #[test]
    fn journal_line_escapes_quotes_and_newlines_instead_of_breaking_the_line() {
        let text = "She said \"I am tired.\"\nThe wind answered from the ridge.\n";
        let line = journal_line(&row(BEING_SUBJECT, "rest", text), "Mira");

        assert!(
            !line.contains('\n'),
            "a newline in the prose must not end the record"
        );
        assert!(line.contains("\\n"), "the newline is escaped");
        assert!(line.contains("\\\""), "the quotes are escaped");

        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        assert_eq!(
            value["payload"]["assistant"], text,
            "escaping round-trips the prose byte for byte"
        );
    }

    #[test]
    fn journal_line_renders_the_user_line_from_the_row_facts() {
        let line = journal_line(
            &row(BEING_SUBJECT, "socialize", "We shared the bread."),
            "Mira",
        );
        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        let user = value["payload"]["user"].as_str().expect("user is a string");
        assert!(user.contains("Mira"), "the being's name: {user}");
        assert!(user.contains("4200"), "the tick: {user}");
        assert!(user.contains("socialize"), "the row's kind: {user}");
        assert_eq!(
            user, "At tick 4200, Mira acted with the intent \"socialize\". Narrate that moment.",
            "one deterministic rendering, so two exports agree byte for byte"
        );
    }

    #[test]
    fn growth_dir_sits_under_the_world_directory() {
        let dir = growth_dir_of(Path::new("data"), world_id());
        assert_eq!(
            dir,
            PathBuf::from(format!("data/worlds/{}/growth", world_id().to_hex()))
        );
    }

    #[test]
    fn skipped_counters_start_at_zero() {
        let skipped = GrowthSkipped::default();
        assert_eq!(skipped.subject_is_not_a_being, 0);
        assert_eq!(skipped.other_kind, 0);
    }

    #[test]
    #[should_panic(expected = "must be an entity id")]
    fn journal_line_refuses_a_subject_that_is_not_an_entity_id() {
        // The precondition is documented and loud: exporting this would need a `being_id` for a
        // subject that names no entity, and any value this function could write would be a lie.
        let _ = journal_line(&row("not-an-entity-id", "idle", "Nothing moved."), "Mira");
    }
}
