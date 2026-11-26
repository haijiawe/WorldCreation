//! Character and world cards (CAP-079): portable, self-describing side artifacts.
//!
//! A card is **not** world state. It lives beside the world in
//! `<data_dir>/worlds/<world_id>/cards/`, never enters [`world_sim::WorldState`], and therefore
//! cannot move `state_hash` or [`crate::SCHEMA_VERSION`]. What a card shares with the world
//! export ([`crate::export`]) is the *artifact shape*: a directory holding one pretty-JSON
//! document plus a `manifest.json` that binds that document by digest, with no wall clock and
//! no tick anywhere in the manifest. Creating or exporting the same card twice therefore
//! writes identical bytes, which is the property the round-trip tests pin.
//!
//! # Layout
//!
//! ```text
//! worlds/<world_id>/cards/
//!   character-<card_id>/
//!     card.json
//!     manifest.json
//!   world-card/
//!     world-card.json
//!     manifest.json
//! ```
//!
//! `create_character_card` and `import_character_card` write the canonical directory above;
//! `export_character_card` copies the same two files to a caller-chosen directory (or
//! re-verifies the canonical one when no destination is given), so the layout travels
//! unchanged. `export_world_card` and `import_world_card` do the same for the world card.
//!
//! # Identity is content
//!
//! A character card's `card_id` is `base32(sha256("wccard/1", framed fields)[..20])` — 32
//! base32 characters, a valid directory name, derived from the card's own content and nothing
//! else. There is no counter, no clock and no randomness in it: two identical drafts are one
//! card, and an import can prove a `card.json` was not hand-edited by recomputing the digest.
//!
//! # Refusals
//!
//! Every refusal is `INVALID_ARGUMENT` with a frozen [`CARD_REASONS`] word in
//! `details.reason`. Five of those words (`too-large`, `path-escape`, `symlink`, `case-collision`,
//! `not-a-directory`) are literally [`paths::RejectReason::as_str`] values — the CAP-093
//! path-safety vocabulary is reused, never re-spelled. Two more (`world-not-found`,
//! `being-not-found`) are the words the fate-chart export already uses, and two
//! ([`WARNING_FROM_ANOTHER_WORLD`], [`WARNING_BEING_NOT_IN_WORLD`]) are *warnings*: they ride in
//! a report's `warnings[]` and never fail an import, because a card is portable data and refusing
//! it over a stale reference would make imports useless.

mod artifact;
mod ops;
mod schema;

#[cfg(test)]
mod tests;

pub use ops::{
    create_character_card, export_character_card, export_world_card, get_character_card,
    import_character_card, import_world_card, list_character_cards,
};
pub use schema::{
    CREATED_BY_AI, CREATED_BY_MANUAL, CREATED_BY_VALUES, CharacterCard, CharacterCardDraft,
    CharacterCardList, CharacterCardReport, CharacterCardSummary, CharacterCardView, WorldCard,
    WorldCardReport,
};

use serde_json::json;

use crate::ApiError;

use super::paths;

/// Schema version of the card document (`card.json` / `world-card.json`).
pub const CARD_SCHEMA_VERSION: u32 = 1;

/// Schema version of a card `manifest.json`, tracked separately from the document.
pub const CARD_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// `export_kind` written into a character-card manifest.
pub const CHARACTER_CARD_KIND: &str = "character-card";

/// `export_kind` written into a world-card manifest.
pub const WORLD_CARD_KIND: &str = "world-card";

/// Payload file of a character card.
pub const CARD_FILE: &str = "card.json";

/// Payload file of a world card.
pub const WORLD_CARD_FILE: &str = "world-card.json";

/// The directory under a world root that holds every card.
pub const CARDS_DIR: &str = "cards";

/// Directory-name prefix of a character card: `character-<card_id>`.
pub const CHARACTER_CARD_DIR_PREFIX: &str = "character-";

/// Directory name of the one world card a world can have.
pub const WORLD_CARD_DIR: &str = "world-card";

/// Bytes of a derived card id (160 bits, exactly 32 base32 characters).
pub const CARD_ID_BYTES: usize = 20;

/// Text length of a card id in its canonical spelling.
pub const CARD_ID_LEN: usize = 32;

/// Maximum length of a card name, in UTF-8 bytes.
pub const MAX_NAME_BYTES: usize = 128;

/// Maximum length of a card epithet, in UTF-8 bytes.
pub const MAX_EPITHET_BYTES: usize = 128;

/// Maximum length of a character-card description, in UTF-8 bytes.
pub const MAX_DESCRIPTION_BYTES: usize = 4096;

/// Maximum length of a world-card summary, in UTF-8 bytes.
pub const MAX_SUMMARY_BYTES: usize = 4096;

/// Maximum number of tags on a character card.
pub const MAX_TAGS: usize = 16;

/// Maximum length of one tag, in UTF-8 bytes.
pub const MAX_TAG_BYTES: usize = 32;

/// The card's name is empty (or only whitespace).
pub const REASON_CARD_NAME_EMPTY: &str = "card-name-empty";
/// The card's name is longer than [`MAX_NAME_BYTES`].
pub const REASON_CARD_NAME_TOO_LONG: &str = "card-name-too-long";
/// The card's epithet is longer than [`MAX_EPITHET_BYTES`].
pub const REASON_CARD_EPITHET_TOO_LONG: &str = "card-epithet-too-long";
/// The character card's description is longer than [`MAX_DESCRIPTION_BYTES`].
pub const REASON_CARD_DESCRIPTION_TOO_LONG: &str = "card-description-too-long";
/// The world card's summary is longer than [`MAX_SUMMARY_BYTES`].
pub const REASON_CARD_SUMMARY_TOO_LONG: &str = "card-summary-too-long";
/// The character card carries more than [`MAX_TAGS`] tags.
pub const REASON_CARD_TOO_MANY_TAGS: &str = "card-too-many-tags";
/// A tag is empty.
pub const REASON_CARD_TAG_EMPTY: &str = "card-tag-empty";
/// A tag is longer than [`MAX_TAG_BYTES`].
pub const REASON_CARD_TAG_TOO_LONG: &str = "card-tag-too-long";
/// The same tag appears twice on one card.
pub const REASON_CARD_DUPLICATE_TAG: &str = "card-duplicate-tag";
/// A field contains a control character (a layout character where prose is allowed).
pub const REASON_CARD_CONTROL_CHARACTER: &str = "card-control-character";
/// `created_by` is not one of `manual`/`ai`.
pub const REASON_CARD_CREATED_BY_INVALID: &str = "card-created-by-invalid";
/// `being_id` is not a canonical 26-character being identifier.
pub const REASON_CARD_BEING_ID_INVALID: &str = "card-being-id-invalid";
/// `card_id` is not the canonical 32-character base32 spelling.
pub const REASON_CARD_ID_INVALID: &str = "card-id-invalid";
/// `card_id` is not the digest of the card's own content.
pub const REASON_CARD_ID_MISMATCH: &str = "card-id-mismatch";
/// The document's `schema_version` is newer than this build implements.
pub const REASON_CARD_SCHEMA_VERSION_UNSUPPORTED: &str = "card-schema-version-unsupported";
/// The document is not parseable JSON of the shape it claims.
pub const REASON_CARD_DOCUMENT_INVALID: &str = "card-document-invalid";
/// `manifest.json` is missing a field, carries an unknown one, or holds a non-canonical value.
pub const REASON_CARD_MANIFEST_INVALID: &str = "card-manifest-invalid";
/// The manifest's `content_hash` does not bind its own `files[]`.
pub const REASON_CARD_CONTENT_HASH_MISMATCH: &str = "card-content-hash-mismatch";
/// A payload file's bytes or digest disagree with the manifest.
pub const REASON_CARD_FILE_DIGEST_MISMATCH: &str = "card-file-digest-mismatch";
/// The artifact holds files the manifest does not describe, or not exactly the ones it must.
pub const REASON_CARD_FILE_SET_MISMATCH: &str = "card-file-set-mismatch";
/// A world-identity field (`world_id`, `seed`, `generator_version`) is not canonical.
pub const REASON_CARD_WORLD_IDENTITY_INVALID: &str = "card-world-identity-invalid";
/// The card describes a different world than the one it is being compared with.
pub const REASON_CARD_WORLD_MISMATCH: &str = "card-world-mismatch";
/// The card destination cannot be written, or holds a different card already.
pub const REASON_CARD_DESTINATION_NOT_WRITABLE: &str = "card-destination-not-writable";
/// The card directory does not exist.
pub const REASON_CARD_NOT_FOUND: &str = "card-not-found";
/// The world id names no world directory (shared word with the world/fate exports).
pub const REASON_WORLD_NOT_FOUND: &str = "world-not-found";
/// The referenced being does not exist in the world (shared word with the fate export).
pub const REASON_BEING_NOT_FOUND: &str = "being-not-found";
/// A path in the artifact is outside the artifact root (CAP-093 word).
///
/// The five path words below are spelled out rather than taken from
/// [`paths::RejectReason::as_str`] because that function is not `const`; a test in `tests.rs`
/// asserts each literal still equals the CAP-093 spelling, so the two vocabularies cannot drift.
pub const REASON_PATH_ESCAPE: &str = "path-escape";
/// A path in the artifact routes through a link (CAP-093 word).
pub const REASON_SYMLINK: &str = "symlink";
/// Two paths in the artifact differ only by case (CAP-093 word).
pub const REASON_CASE_COLLISION: &str = "case-collision";
/// A file in the artifact exceeds the byte budget (CAP-093 word).
pub const REASON_TOO_LARGE: &str = "too-large";
/// A path in the artifact exists but is not a directory (CAP-093 word).
pub const REASON_NOT_A_DIRECTORY: &str = "not-a-directory";

/// Why a card operation was refused: the closed set.
///
/// Every string is carried in `ApiError.details.reason`, and every one of them is reachable —
/// `tests::every_card_reason_is_reachable` drives one refusal per word and compares the observed
/// set with this array, so a word that stops being produced (or a new branch that invents one)
/// fails the suite.
pub const CARD_REASONS: [&str; 31] = [
    REASON_WORLD_NOT_FOUND,
    REASON_BEING_NOT_FOUND,
    REASON_CARD_NOT_FOUND,
    REASON_CARD_NAME_EMPTY,
    REASON_CARD_NAME_TOO_LONG,
    REASON_CARD_EPITHET_TOO_LONG,
    REASON_CARD_DESCRIPTION_TOO_LONG,
    REASON_CARD_SUMMARY_TOO_LONG,
    REASON_CARD_TOO_MANY_TAGS,
    REASON_CARD_TAG_EMPTY,
    REASON_CARD_TAG_TOO_LONG,
    REASON_CARD_DUPLICATE_TAG,
    REASON_CARD_CONTROL_CHARACTER,
    REASON_CARD_CREATED_BY_INVALID,
    REASON_CARD_BEING_ID_INVALID,
    REASON_CARD_ID_INVALID,
    REASON_CARD_ID_MISMATCH,
    REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
    REASON_CARD_DOCUMENT_INVALID,
    REASON_CARD_MANIFEST_INVALID,
    REASON_CARD_CONTENT_HASH_MISMATCH,
    REASON_CARD_FILE_DIGEST_MISMATCH,
    REASON_CARD_FILE_SET_MISMATCH,
    REASON_CARD_WORLD_IDENTITY_INVALID,
    REASON_CARD_WORLD_MISMATCH,
    REASON_CARD_DESTINATION_NOT_WRITABLE,
    REASON_PATH_ESCAPE,
    REASON_SYMLINK,
    REASON_CASE_COLLISION,
    REASON_TOO_LARGE,
    REASON_NOT_A_DIRECTORY,
];

/// The card's manifest records a different world than the one it was imported into.
pub const WARNING_FROM_ANOTHER_WORLD: &str = "card-from-another-world";

/// The card names a being the target world does not have.
pub const WARNING_BEING_NOT_IN_WORLD: &str = "being-not-in-world";

/// Every warning a card report can carry.
pub const CARD_WARNINGS: [&str; 2] = [WARNING_FROM_ANOTHER_WORLD, WARNING_BEING_NOT_IN_WORLD];

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Builds a refusal with a frozen reason code in `details.reason`.
///
/// The `debug_assert` keeps the closed set honest during development: a new refusal path that
/// forgets to add its word to [`CARD_REASONS`] trips every debug test run.
pub(crate) fn reason_error(
    reason: &'static str,
    message: impl Into<String>,
    correlation_id: &str,
) -> ApiError {
    debug_assert!(
        CARD_REASONS.contains(&reason),
        "reason {reason:?} is not in the frozen card set"
    );
    ApiError::invalid_argument(message, correlation_id).with_details(json!({ "reason": reason }))
}

/// Builds a refusal with a frozen reason code plus extra machine-readable details.
pub(crate) fn reason_error_with(
    reason: &'static str,
    message: impl Into<String>,
    details: serde_json::Value,
    correlation_id: &str,
) -> ApiError {
    debug_assert!(
        CARD_REASONS.contains(&reason),
        "reason {reason:?} is not in the frozen card set"
    );
    let mut details = details;
    if let Some(object) = details.as_object_mut() {
        object.insert("reason".to_owned(), json!(reason));
    }
    ApiError::invalid_argument(message, correlation_id).with_details(details)
}

/// Maps a path-safety audit failure onto the card error shape.
pub(crate) fn audit_error(audit: paths::Audit, correlation_id: &str) -> ApiError {
    super::audit_error(audit, "card artifact", correlation_id)
}

/// Derives a card id from a domain tag and the framed content of the card.
///
/// Framing is `"<byte length>:<bytes>\n"` per part, so no two different field lists can frame to
/// the same text (a `["a", "bc"]` list and `["a, bc"]` list stay distinct even though `String`
/// concatenation would not keep them apart). The domain tag is framed first, so a character card
/// and a world card with identical content never collide.
pub(crate) fn derive_card_id(domain: &str, fields: &[String]) -> String {
    let mut framed = String::new();
    frame(&mut framed, domain);
    for field in fields {
        frame(&mut framed, field);
    }

    let mut hasher = super::hash::Sha256::new();
    hasher.update(framed.as_bytes());
    let digest = hasher.finish();
    base32_upper(&digest[..CARD_ID_BYTES])
}

fn frame(out: &mut String, part: &str) {
    out.push_str(&part.len().to_string());
    out.push(':');
    out.push_str(part);
    out.push('\n');
}

/// Encodes bytes as uppercase, unpadded RFC 4648 base32 — the same alphabet the domain uses for
/// entity ids, so a card id and an entity id look like the same kind of name.
fn base32_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u64 = 0;
    let mut bits: u32 = 0;
    for byte in bytes {
        buffer = (buffer << 8) | u64::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(BASE32_ALPHABET[((buffer >> bits) & 0x1f) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(BASE32_ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

/// Whether `text` is the canonical spelling of a card id.
///
/// Lowercase is refused even though base32 parsing would accept it: a card id is a directory name,
/// and two spellings of one id must not be able to address two directories on a case-insensitive
/// filesystem.
pub(crate) fn is_card_id(text: &str) -> bool {
    text.len() == CARD_ID_LEN && text.bytes().all(|byte| BASE32_ALPHABET.contains(&byte))
}

/// Whether `text` is exactly `width` lowercase hex digits.
pub(crate) fn is_lower_hex(text: &str, width: usize) -> bool {
    text.len() == width
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether `text` is a canonical decimal rendering of a `u64` (no sign, no leading zeros).
pub(crate) fn is_canonical_u64(text: &str) -> bool {
    text.parse::<u64>()
        .is_ok_and(|value| value.to_string() == text)
}

/// Whether `text` is a canonical decimal rendering of a `u32`.
pub(crate) fn is_canonical_u32(text: &str) -> bool {
    text.parse::<u32>()
        .is_ok_and(|value| value.to_string() == text)
}
