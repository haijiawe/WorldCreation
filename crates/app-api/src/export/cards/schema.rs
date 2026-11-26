//! The two card documents (`card.json`, `world-card.json`) and their validators.
//!
//! Both are plain serde structs whose *declaration order is the JSON order*: a card document is
//! written once and read back byte-for-byte, so field order is part of the format. The derived
//! `card_id` is computed from an explicitly framed field list (`super::derive_card_id`), never
//! from the serialised document, so hashing a document and hashing a document's id cannot
//! disagree because of pretty-printing.
//!
//! Validation is deliberately split in two:
//!
//! * [`CharacterCard::from_draft`] / [`WorldCard::from_state`] validate a caller's *draft* and
//!   then derive the id.
//! * [`CharacterCard::validate`] / [`WorldCard::validate`] re-validate a *document read from
//!   disk*, including the id-versus-content check. That is what lets an import prove a
//!   `card.json` was not hand-edited, instead of trusting whatever JSON it was handed.

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, EntityKind, WorldId};
use world_sim::WorldState;

use super::{
    CARD_ID_LEN, CARD_SCHEMA_VERSION, CHARACTER_CARD_KIND, MAX_DESCRIPTION_BYTES,
    MAX_EPITHET_BYTES, MAX_NAME_BYTES, MAX_SUMMARY_BYTES, MAX_TAG_BYTES, MAX_TAGS,
    REASON_CARD_BEING_ID_INVALID, REASON_CARD_CONTROL_CHARACTER, REASON_CARD_CREATED_BY_INVALID,
    REASON_CARD_DESCRIPTION_TOO_LONG, REASON_CARD_DUPLICATE_TAG, REASON_CARD_EPITHET_TOO_LONG,
    REASON_CARD_ID_INVALID, REASON_CARD_ID_MISMATCH, REASON_CARD_NAME_EMPTY,
    REASON_CARD_NAME_TOO_LONG, REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
    REASON_CARD_SUMMARY_TOO_LONG, REASON_CARD_TAG_EMPTY, REASON_CARD_TAG_TOO_LONG,
    REASON_CARD_TOO_MANY_TAGS, REASON_CARD_WORLD_IDENTITY_INVALID, WORLD_CARD_KIND, derive_card_id,
    is_canonical_u32, is_canonical_u64, is_card_id, reason_error,
};
use crate::ApiError;

/// `created_by` value for a card a human wrote.
pub const CREATED_BY_MANUAL: &str = "manual";

/// `created_by` value for a card the AI layer proposed.
pub const CREATED_BY_AI: &str = "ai";

/// Every accepted `created_by` value.
pub const CREATED_BY_VALUES: [&str; 2] = [CREATED_BY_MANUAL, CREATED_BY_AI];

/// What a caller hands to `create_character_card`.
///
/// The optional fields are optional on the wire too: a caller may omit `epithet`, `tags` and
/// `being_id`, and `created_by` is required because it is a provenance claim rather than a
/// default. An exhaustive `deny_unknown_fields` keeps a typo'd key from being silently dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardDraft {
    /// Display name, at most [`MAX_NAME_BYTES`] bytes and never empty.
    pub name: String,
    /// Optional short title, at most [`MAX_EPITHET_BYTES`] bytes.
    #[serde(default)]
    pub epithet: Option<String>,
    /// Prose description, at most [`MAX_DESCRIPTION_BYTES`] bytes. Newlines and tabs are allowed.
    pub description: String,
    /// At most [`MAX_TAGS`] tags, each at most [`MAX_TAG_BYTES`] bytes, no duplicates.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional binding to a being in the world the card is created in.
    #[serde(default)]
    pub being_id: Option<String>,
    /// Who wrote the card: [`CREATED_BY_MANUAL`] or [`CREATED_BY_AI`].
    pub created_by: String,
}

/// A character card: the `card.json` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCard {
    /// Document schema version written (`1` today).
    pub schema_version: u32,
    /// Content-derived identity; also the directory name suffix.
    pub card_id: String,
    /// Display name.
    pub name: String,
    /// Optional short title.
    pub epithet: Option<String>,
    /// Prose description.
    pub description: String,
    /// Tags, in the order the author wrote them.
    pub tags: Vec<String>,
    /// Optional binding to a being of the world the card was created in.
    pub being_id: Option<String>,
    /// Who wrote the card: `manual` or `ai`.
    pub created_by: String,
}

impl CharacterCard {
    /// Validates a draft and derives the card id from its content.
    pub fn from_draft(draft: &CharacterCardDraft, correlation_id: &str) -> Result<Self, ApiError> {
        validate_character_fields(
            draft.name.as_str(),
            draft.epithet.as_deref(),
            draft.description.as_str(),
            &draft.tags,
            draft.being_id.as_deref(),
            draft.created_by.as_str(),
            correlation_id,
        )?;
        let card_id = character_card_id(
            draft.name.as_str(),
            draft.epithet.as_deref(),
            draft.description.as_str(),
            &draft.tags,
            draft.being_id.as_deref(),
            draft.created_by.as_str(),
        );
        Ok(Self {
            schema_version: CARD_SCHEMA_VERSION,
            card_id,
            name: draft.name.clone(),
            epithet: draft.epithet.clone(),
            description: draft.description.clone(),
            tags: draft.tags.clone(),
            being_id: draft.being_id.clone(),
            created_by: draft.created_by.clone(),
        })
    }

    /// Parses and fully re-validates a `card.json` read from disk.
    pub fn from_bytes(bytes: &[u8], correlation_id: &str) -> Result<Self, ApiError> {
        let card: Self = serde_json::from_slice(bytes).map_err(|error| {
            reason_error(
                super::REASON_CARD_DOCUMENT_INVALID,
                format!("card.json is not a character card: {error}"),
                correlation_id,
            )
        })?;
        card.validate(correlation_id)?;
        Ok(card)
    }

    /// The exact bytes written to `card.json`: pretty JSON with one trailing newline.
    pub fn to_bytes(&self, correlation_id: &str) -> Result<Vec<u8>, ApiError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| {
            ApiError::internal(
                format!("cannot serialise card.json: {error}"),
                correlation_id,
            )
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Re-checks a document read from disk: schema version, field rules, and the id.
    ///
    /// The last check is the interesting one — it recomputes the id from the card's own fields and
    /// refuses a document whose `card_id` does not match, so hand-editing `card.json` cannot
    /// smuggle content past an import that only compares digests.
    pub fn validate(&self, correlation_id: &str) -> Result<(), ApiError> {
        if self.schema_version != CARD_SCHEMA_VERSION {
            return Err(reason_error(
                REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
                format!(
                    "card.json declares schema_version {}; this build supports up to {CARD_SCHEMA_VERSION}",
                    self.schema_version
                ),
                correlation_id,
            ));
        }
        validate_character_fields(
            self.name.as_str(),
            self.epithet.as_deref(),
            self.description.as_str(),
            &self.tags,
            self.being_id.as_deref(),
            self.created_by.as_str(),
            correlation_id,
        )?;
        if !is_card_id(&self.card_id) {
            return Err(reason_error(
                REASON_CARD_ID_INVALID,
                format!(
                    "card_id {:?} is not a {CARD_ID_LEN}-character base32 identifier",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        let derived = character_card_id(
            self.name.as_str(),
            self.epithet.as_deref(),
            self.description.as_str(),
            &self.tags,
            self.being_id.as_deref(),
            self.created_by.as_str(),
        );
        if derived != self.card_id {
            return Err(reason_error(
                REASON_CARD_ID_MISMATCH,
                format!(
                    "card_id {} is not the digest of this card's content (expected {derived})",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        Ok(())
    }

    /// The being this card is bound to, when `being_id` is a canonical being id.
    ///
    /// Validation has already proved it parses, so this cannot disagree with
    /// [`Self::being_id`] on a validated document.
    pub fn bound_being(&self) -> Option<EntityId> {
        self.being_id
            .as_deref()
            .and_then(|text| EntityId::from_base32(text).ok())
    }
}

/// A world card: the `world-card.json` document.
///
/// A world card is the *identity* of a world written down: which world it is, the seed it was
/// generated from, the generator version that produced it, and a human title/summary. It exists so
/// that a card found later can be compared with the world it claims to describe — importing a
/// world card into a different world is refused, not silently accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldCard {
    /// Document schema version written (`1` today).
    pub schema_version: u32,
    /// Content-derived identity; also the directory name (`world-card`).
    pub card_id: String,
    /// The world's display name.
    pub name: String,
    /// Human summary of the world.
    pub summary: String,
    /// The world this card describes, 32 lowercase hex digits.
    pub world_id: String,
    /// The world's root seed, as a canonical decimal string (`u64`).
    pub seed: String,
    /// The generator version that produced the world, as a canonical decimal string.
    pub generator_version: String,
    /// Who wrote the card: `manual` or `ai`.
    pub created_by: String,
}

impl WorldCard {
    /// Builds a world card from a committed world state.
    ///
    /// `summary` is the caller's prose; when it is absent the card gets a deterministic one built
    /// from the two immutable facts (seed and generator version), so a summary never depends on
    /// the tick, the clock, or how much has happened in the world.
    pub fn from_state(
        state: &WorldState,
        summary: Option<&str>,
        correlation_id: &str,
    ) -> Result<Self, ApiError> {
        let seed = state.meta.world_seed.to_string();
        let generator_version = state.meta.generator_version.to_string();
        let summary = match summary {
            Some(text) => text.to_owned(),
            None => default_world_summary(seed.as_str(), generator_version.as_str()),
        };
        let name = state.meta.name.clone();
        let world_id = state.meta.world_id.to_hex();
        validate_world_fields(
            name.as_str(),
            summary.as_str(),
            world_id.as_str(),
            seed.as_str(),
            generator_version.as_str(),
            CREATED_BY_MANUAL,
            correlation_id,
        )?;
        let card_id = world_card_id(
            name.as_str(),
            summary.as_str(),
            world_id.as_str(),
            seed.as_str(),
            generator_version.as_str(),
            CREATED_BY_MANUAL,
        );
        Ok(Self {
            schema_version: CARD_SCHEMA_VERSION,
            card_id,
            name,
            summary,
            world_id,
            seed,
            generator_version,
            created_by: CREATED_BY_MANUAL.to_owned(),
        })
    }

    /// Parses and fully re-validates a `world-card.json` read from disk.
    pub fn from_bytes(bytes: &[u8], correlation_id: &str) -> Result<Self, ApiError> {
        let card: Self = serde_json::from_slice(bytes).map_err(|error| {
            reason_error(
                super::REASON_CARD_DOCUMENT_INVALID,
                format!("world-card.json is not a world card: {error}"),
                correlation_id,
            )
        })?;
        card.validate(correlation_id)?;
        Ok(card)
    }

    /// The exact bytes written to `world-card.json`.
    pub fn to_bytes(&self, correlation_id: &str) -> Result<Vec<u8>, ApiError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| {
            ApiError::internal(
                format!("cannot serialise world-card.json: {error}"),
                correlation_id,
            )
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Re-checks a document read from disk: schema version, field rules, and the id.
    pub fn validate(&self, correlation_id: &str) -> Result<(), ApiError> {
        if self.schema_version != CARD_SCHEMA_VERSION {
            return Err(reason_error(
                REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
                format!(
                    "world-card.json declares schema_version {}; this build supports up to {CARD_SCHEMA_VERSION}",
                    self.schema_version
                ),
                correlation_id,
            ));
        }
        validate_world_fields(
            self.name.as_str(),
            self.summary.as_str(),
            self.world_id.as_str(),
            self.seed.as_str(),
            self.generator_version.as_str(),
            self.created_by.as_str(),
            correlation_id,
        )?;
        if !is_card_id(&self.card_id) {
            return Err(reason_error(
                REASON_CARD_ID_INVALID,
                format!(
                    "card_id {:?} is not a {CARD_ID_LEN}-character base32 identifier",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        let derived = world_card_id(
            self.name.as_str(),
            self.summary.as_str(),
            self.world_id.as_str(),
            self.seed.as_str(),
            self.generator_version.as_str(),
            self.created_by.as_str(),
        );
        if derived != self.card_id {
            return Err(reason_error(
                REASON_CARD_ID_MISMATCH,
                format!(
                    "card_id {} is not the digest of this card's content (expected {derived})",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        Ok(())
    }

    /// Whether this card describes exactly `state`: same world, same seed, same generator version.
    ///
    /// Comparing all three is what makes "not the same world" observable: a seed or generator
    /// version that disagrees means the card and the world cannot describe the same run, even if
    /// the ids were copied from somewhere.
    pub fn describes(&self, state: &WorldState) -> bool {
        self.world_id == state.meta.world_id.to_hex()
            && self.seed == state.meta.world_seed.to_string()
            && self.generator_version == state.meta.generator_version.to_string()
    }

    /// The machine-readable comparison this card lost, for `card-world-mismatch` details.
    pub fn mismatch_details(&self, state: &WorldState) -> serde_json::Value {
        serde_json::json!({
            "found": {
                "world_id": self.world_id,
                "seed": self.seed,
                "generator_version": self.generator_version,
            },
            "expected": {
                "world_id": state.meta.world_id.to_hex(),
                "seed": state.meta.world_seed.to_string(),
                "generator_version": state.meta.generator_version.to_string(),
            },
        })
    }
}

/// What `create_character_card` / `get_character_card` / `import_character_card` /
/// `export_character_card` produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardReport {
    /// Manifest schema version written or read (`1` today).
    pub manifest_schema_version: u32,
    /// Card document schema version written or read (`1` today).
    pub card_schema_version: u32,
    /// Export kind of the artifact (`character-card`).
    pub export_kind: String,
    /// The world the card lives in, 32 hex digits.
    pub world_id: String,
    /// Content-derived card id.
    pub card_id: String,
    /// Absolute path of the card directory this call touched.
    pub directory: String,
    /// `manifest.json`'s `content_hash`.
    pub content_hash: String,
    /// Whether this call wrote the card (false when an identical one already existed).
    pub created: bool,
    /// Whether the card names a being that exists in this world.
    pub being_bound: bool,
    /// Frozen warning words ([`super::CARD_WARNINGS`]); never a failure.
    pub warnings: Vec<String>,
    /// Correlation id of the command that produced this report.
    pub correlation_id: String,
}

/// What `get_character_card` returns: the document plus the report describing where it lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardView {
    /// The verified card document, exactly as stored.
    pub card: CharacterCard,
    /// Where the card lives and whether the portable-card warnings apply.
    pub report: CharacterCardReport,
}

/// One row of [`CharacterCardList`]: the summary of one `character-<card_id>/` directory.
///
/// This is a *read view*, not a document: it is derived from the artifact on every call and never
/// written anywhere. It is deliberately not a `Vec<CharacterCard>`, because a card directory can
/// be present and yet not verify — a truncated `card.json`, a hand-edited manifest, a symlinked
/// directory. A list that skipped such an entry would make a broken card indistinguishable from an
/// absent one in the UI, so the row stays and says `readable: false` plus the reason word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardSummary {
    /// The card id, taken from the directory name (`character-<card_id>`), 32 base32 characters.
    pub card_id: String,
    /// Whether the stored artifact verified and its document parsed.
    pub readable: bool,
    /// Display name, exactly as stored; `None` exactly when `readable` is false.
    #[serde(default)]
    pub name: Option<String>,
    /// Optional short title, exactly as stored.
    #[serde(default)]
    pub epithet: Option<String>,
    /// The stored provenance word (`manual` or `ai`), never re-spelled.
    #[serde(default)]
    pub created_by: Option<String>,
    /// Whether the card names a being that exists in this world (`false` when unreadable).
    pub being_bound: bool,
    /// Why the card does not read.
    ///
    /// A card refusal carries its frozen [`super::CARD_REASONS`] word here; a failure with no card
    /// reason (an IO error reported as `INTERNAL`, say) carries its [`crate::ErrorCode`] wire
    /// spelling instead, so the value is always one of two closed vocabularies and never an
    /// invented third. `None` exactly when `readable` is true.
    #[serde(default)]
    pub problem: Option<String>,
}

/// What `list_character_cards` returns: every character card directory of one world.
///
/// `cards` is ordered by `card_id` ascending (byte order of the ASCII ids), so two calls against
/// an unchanged world directory return the same sequence no matter what order `read_dir` walked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardList {
    /// The world this list was taken from, 32 hex digits.
    pub world_id: String,
    /// Number of character-card directories found, readable or not (`cards.len()`).
    pub total: u64,
    /// How many of them do not read (`problem` is `Some` on exactly those).
    pub unreadable: u64,
    /// The rows, by card id.
    pub cards: Vec<CharacterCardSummary>,
    /// Correlation id of the command that produced this list.
    pub correlation_id: String,
}

/// What `export_world_card` / `import_world_card` produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldCardReport {
    /// Manifest schema version written or read (`1` today).
    pub manifest_schema_version: u32,
    /// Card document schema version written or read (`1` today).
    pub card_schema_version: u32,
    /// Export kind of the artifact (`world-card`).
    pub export_kind: String,
    /// The world this card describes, 32 hex digits.
    pub world_id: String,
    /// Content-derived card id.
    pub card_id: String,
    /// The world's root seed, decimal string.
    pub seed: String,
    /// The generator version that produced the world, decimal string.
    pub generator_version: String,
    /// Absolute path of the world-card directory this call touched.
    pub directory: String,
    /// `manifest.json`'s `content_hash`.
    pub content_hash: String,
    /// Whether this call wrote the card (false when an identical one already existed).
    pub created: bool,
    /// Correlation id of the command that produced this report.
    pub correlation_id: String,
}

/// The id of a character card, derived from its content and nothing else.
fn character_card_id(
    name: &str,
    epithet: Option<&str>,
    description: &str,
    tags: &[String],
    being_id: Option<&str>,
    created_by: &str,
) -> String {
    let mut fields: Vec<String> = Vec::with_capacity(6 + tags.len() * 2);
    fields.push(name.to_owned());
    fields.push(epithet.unwrap_or_default().to_owned());
    fields.push(description.to_owned());
    fields.push(tags.len().to_string());
    for tag in tags {
        fields.push(tag.clone());
    }
    // A presence flag keeps "no being" distinct from "a being whose id is the empty string".
    fields.push(if being_id.is_some() { "1" } else { "0" }.to_owned());
    fields.push(being_id.unwrap_or_default().to_owned());
    fields.push(created_by.to_owned());
    derive_card_id(CHARACTER_CARD_KIND, &fields)
}

/// The id of a world card, derived from its content and nothing else.
fn world_card_id(
    name: &str,
    summary: &str,
    world_id: &str,
    seed: &str,
    generator_version: &str,
    created_by: &str,
) -> String {
    let fields = vec![
        name.to_owned(),
        summary.to_owned(),
        world_id.to_owned(),
        seed.to_owned(),
        generator_version.to_owned(),
        created_by.to_owned(),
    ];
    derive_card_id(WORLD_CARD_KIND, &fields)
}

/// The deterministic default summary of a world card.
fn default_world_summary(seed: &str, generator_version: &str) -> String {
    format!("Generated from seed {seed} by generator version {generator_version}.")
}

/// Every rule a character card's fields must satisfy.
fn validate_character_fields(
    name: &str,
    epithet: Option<&str>,
    description: &str,
    tags: &[String],
    being_id: Option<&str>,
    created_by: &str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    // Emptiness is checked before control characters so a whitespace-only name is reported as the
    // mistake it is ("you gave no name"), not as a character-level complaint.
    if name.trim().is_empty() {
        return Err(reason_error(
            REASON_CARD_NAME_EMPTY,
            "name is empty or only whitespace",
            correlation_id,
        ));
    }
    reject_control("name", name, false, correlation_id)?;
    reject_over_long(
        "name",
        name,
        MAX_NAME_BYTES,
        REASON_CARD_NAME_TOO_LONG,
        correlation_id,
    )?;

    if let Some(text) = epithet {
        reject_control("epithet", text, false, correlation_id)?;
        reject_over_long(
            "epithet",
            text,
            MAX_EPITHET_BYTES,
            REASON_CARD_EPITHET_TOO_LONG,
            correlation_id,
        )?;
    }

    reject_control("description", description, true, correlation_id)?;
    reject_over_long(
        "description",
        description,
        MAX_DESCRIPTION_BYTES,
        REASON_CARD_DESCRIPTION_TOO_LONG,
        correlation_id,
    )?;

    if tags.len() > MAX_TAGS {
        return Err(reason_error(
            REASON_CARD_TOO_MANY_TAGS,
            format!("{} tags, more than the {MAX_TAGS}-tag limit", tags.len()),
            correlation_id,
        ));
    }
    for (index, tag) in tags.iter().enumerate() {
        let field = format!("tags[{index}]");
        reject_control(field.as_str(), tag, false, correlation_id)?;
        if tag.is_empty() {
            return Err(reason_error(
                REASON_CARD_TAG_EMPTY,
                format!("tags[{index}] is empty"),
                correlation_id,
            ));
        }
        reject_over_long(
            field.as_str(),
            tag,
            MAX_TAG_BYTES,
            REASON_CARD_TAG_TOO_LONG,
            correlation_id,
        )?;
        if tags[..index].contains(tag) {
            return Err(reason_error(
                REASON_CARD_DUPLICATE_TAG,
                format!("tags[{index}] repeats the tag {tag:?}"),
                correlation_id,
            ));
        }
    }

    if let Some(text) = being_id {
        let parsed = EntityId::from_base32(text)
            .ok()
            .filter(|id| id.kind() == EntityKind::Being);
        if parsed.is_none() {
            return Err(reason_error(
                REASON_CARD_BEING_ID_INVALID,
                format!("being_id {text:?} is not a 26-character being identifier"),
                correlation_id,
            ));
        }
    }

    if !CREATED_BY_VALUES.contains(&created_by) {
        return Err(reason_error(
            REASON_CARD_CREATED_BY_INVALID,
            format!("created_by {created_by:?} is not one of {CREATED_BY_VALUES:?}"),
            correlation_id,
        ));
    }
    Ok(())
}

/// Every rule a world card's fields must satisfy.
fn validate_world_fields(
    name: &str,
    summary: &str,
    world_id: &str,
    seed: &str,
    generator_version: &str,
    created_by: &str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    if name.trim().is_empty() {
        return Err(reason_error(
            REASON_CARD_NAME_EMPTY,
            "name is empty or only whitespace",
            correlation_id,
        ));
    }
    reject_control("name", name, false, correlation_id)?;
    reject_over_long(
        "name",
        name,
        MAX_NAME_BYTES,
        REASON_CARD_NAME_TOO_LONG,
        correlation_id,
    )?;

    reject_control("summary", summary, true, correlation_id)?;
    reject_over_long(
        "summary",
        summary,
        MAX_SUMMARY_BYTES,
        REASON_CARD_SUMMARY_TOO_LONG,
        correlation_id,
    )?;

    if !CREATED_BY_VALUES.contains(&created_by) {
        return Err(reason_error(
            REASON_CARD_CREATED_BY_INVALID,
            format!("created_by {created_by:?} is not one of {CREATED_BY_VALUES:?}"),
            correlation_id,
        ));
    }

    match WorldId::from_hex(world_id) {
        Ok(parsed) if parsed.to_hex() == world_id => {}
        _ => {
            return Err(reason_error(
                REASON_CARD_WORLD_IDENTITY_INVALID,
                format!("world_id {world_id:?} is not a canonical 32-hex world identifier"),
                correlation_id,
            ));
        }
    }
    if !is_canonical_u64(seed) {
        return Err(reason_error(
            REASON_CARD_WORLD_IDENTITY_INVALID,
            format!("seed {seed:?} is not a canonical decimal u64"),
            correlation_id,
        ));
    }
    if !is_canonical_u32(generator_version) {
        return Err(reason_error(
            REASON_CARD_WORLD_IDENTITY_INVALID,
            format!("generator_version {generator_version:?} is not a canonical decimal u32"),
            correlation_id,
        ));
    }
    Ok(())
}

/// Refuses a control character in `text`.
///
/// `layout_allowed` is true for prose fields (`description`, `summary`), where a newline and a tab
/// are ordinary text; every other card field is a single line, so any control character there
/// would render the value unreadable in the UI that later displays it.
fn reject_control(
    field: &str,
    text: &str,
    layout_allowed: bool,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let offender = text.chars().find(|character| {
        let layout = *character == '\n' || *character == '\t';
        character.is_control() && !(layout_allowed && layout)
    });
    match offender {
        Some(character) => Err(reason_error(
            REASON_CARD_CONTROL_CHARACTER,
            format!(
                "{field} contains the control character U+{:04X}",
                u32::from(character)
            ),
            correlation_id,
        )),
        None => Ok(()),
    }
}

/// Refuses a UTF-8 byte length above `max`, with the field's own reason word.
fn reject_over_long(
    field: &str,
    text: &str,
    max: usize,
    reason: &'static str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    if text.len() > max {
        return Err(reason_error(
            reason,
            format!(
                "{field} is {} bytes, more than the {max}-byte limit",
                text.len()
            ),
            correlation_id,
        ));
    }
    Ok(())
}
