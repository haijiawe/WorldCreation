//! Unit tests for the card module.
//!
//! These drive the parts that are hard to reach through the public API: the frozen reason closure,
//! the id derivation, every validation rule, and the manifest's own binding. The end-to-end
//! behaviour (create → export → import, byte-for-byte determinism) is covered by
//! `crates/app-api/tests/card_export.rs`, which only uses the public API.

use super::super::paths::RejectReason;
use super::artifact::CardManifest;
use super::schema::{CREATED_BY_MANUAL, CharacterCard, CharacterCardDraft, WorldCard};
use super::{
    CARD_FILE, CARD_REASONS, CARDS_DIR, CHARACTER_CARD_KIND, MAX_DESCRIPTION_BYTES,
    MAX_EPITHET_BYTES, MAX_NAME_BYTES, MAX_SUMMARY_BYTES, MAX_TAG_BYTES, MAX_TAGS, WORLD_CARD_FILE,
    WORLD_CARD_KIND, create_character_card, derive_card_id, is_canonical_u32, is_canonical_u64,
    is_card_id, is_lower_hex, list_character_cards,
};
use crate::ApiError;
use crate::test_support::{TempDataDir, seed_world, seed_world_with};
use std::fs;
use std::path::{Path, PathBuf};
use world_domain::{EntityId, EntityKind, WorldId};

/// The `details.reason` word an error carries.
fn reason_of(error: &ApiError) -> &str {
    error
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(|reason| reason.as_str())
        .expect("every card rejection carries details.reason")
}

fn world_id() -> WorldId {
    WorldId::from_bytes([0x2b; 16])
}

fn a_draft() -> CharacterCardDraft {
    CharacterCardDraft {
        name: "Ilya".to_owned(),
        epithet: Some("the Quiet".to_owned()),
        description: "A cartographer.\nMaps the coast.".to_owned(),
        tags: vec!["cartographer".to_owned(), "coastal".to_owned()],
        being_id: None,
        created_by: CREATED_BY_MANUAL.to_owned(),
    }
}

fn a_being() -> EntityId {
    EntityId::from_parts(EntityKind::Being, 7).expect("a being id")
}

// ---------------------------------------------------------------------------
// The frozen vocabulary
// ---------------------------------------------------------------------------

#[test]
fn reason_words_are_unique_and_closed() {
    assert_eq!(CARD_REASONS.len(), 31, "the reason closure is frozen at 31");
    let mut sorted = CARD_REASONS.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        CARD_REASONS.len(),
        "two card reasons spell the same word"
    );
    for reason in CARD_REASONS {
        assert!(!reason.is_empty());
        assert!(
            reason
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'),
            "{reason:?} is not a lowercase dashed word"
        );
    }
}

#[test]
fn the_path_reasons_are_the_frozen_path_safety_words() {
    // The five path reasons are repeated as literals in `mod.rs` because `RejectReason::as_str`
    // is not a `const fn`; this test is what keeps the copies honest.
    let frozen = [
        RejectReason::PathEscape,
        RejectReason::Symlink,
        RejectReason::CaseCollision,
        RejectReason::TooLarge,
        RejectReason::NotADirectory,
    ];
    for reason in frozen {
        assert!(
            CARD_REASONS.contains(&reason.as_str()),
            "{} is missing from the card reason closure",
            reason.as_str()
        );
    }
}

// ---------------------------------------------------------------------------
// Identifiers
// ---------------------------------------------------------------------------

#[test]
fn a_card_id_is_thirty_two_base32_characters() {
    let id = derive_card_id("test", &["a".to_owned()]);
    assert_eq!(id.len(), 32);
    assert!(is_card_id(&id));
    assert!(
        id.bytes()
            .all(|byte| byte.is_ascii_uppercase() || (b'2'..=b'7').contains(&byte))
    );
    // Lowercase is a different string, and refusing it keeps directory names canonical on a
    // case-insensitive filesystem.
    assert!(!is_card_id(&id.to_lowercase()));
    assert!(!is_card_id("short"));
}

#[test]
fn card_ids_are_content_bound_and_stable() {
    let first = derive_card_id("test", &["a".to_owned(), "b".to_owned()]);
    let again = derive_card_id("test", &["a".to_owned(), "b".to_owned()]);
    let other = derive_card_id("test", &["a".to_owned(), "c".to_owned()]);
    let other_domain = derive_card_id("other", &["a".to_owned(), "b".to_owned()]);
    assert_eq!(first, again);
    assert_ne!(first, other);
    assert_ne!(first, other_domain);
    // Framing is length-prefixed, so moving a byte between adjacent fields changes the id.
    assert_ne!(
        derive_card_id("test", &["ab".to_owned(), String::new()]),
        derive_card_id("test", &["a".to_owned(), "b".to_owned()])
    );
}

#[test]
fn canonical_number_and_hex_helpers_are_strict() {
    assert!(is_canonical_u64("0"));
    assert!(is_canonical_u64("18446744073709551615"));
    assert!(!is_canonical_u64("00"));
    assert!(!is_canonical_u64("+1"));
    assert!(!is_canonical_u64("18446744073709551616"));
    assert!(is_canonical_u32("0"));
    assert!(!is_canonical_u32("4294967296"));
    assert!(is_lower_hex(&"a".repeat(32), 32));
    assert!(!is_lower_hex(&"A".repeat(32), 32));
    assert!(!is_lower_hex(&"a".repeat(31), 32));
}

// ---------------------------------------------------------------------------
// Character-card validation: one rule, one reason, all reachable
// ---------------------------------------------------------------------------

#[test]
fn a_valid_draft_becomes_a_card_with_a_content_derived_id() {
    let card = CharacterCard::from_draft(&a_draft(), "corr").expect("a valid draft");
    assert_eq!(card.schema_version, 1);
    assert_eq!(card.name, "Ilya");
    assert!(is_card_id(&card.card_id));
    card.validate("corr")
        .expect("a card validates against itself");
    let bytes = card.to_bytes("corr").expect("serialise");
    assert!(bytes.ends_with(b"\n"), "card.json ends with a newline");
    let parsed = CharacterCard::from_bytes(&bytes, "corr").expect("parse back");
    assert_eq!(parsed, card);
}

#[test]
fn an_empty_or_whitespace_name_is_refused() {
    for name in ["", "   ", "\t\n"] {
        let mut draft = a_draft();
        draft.name = name.to_owned();
        let error = CharacterCard::from_draft(&draft, "corr").expect_err("empty name");
        assert_eq!(reason_of(&error), "card-name-empty");
    }
}

#[test]
fn a_name_longer_than_the_limit_is_refused() {
    let mut draft = a_draft();
    draft.name = "a".repeat(MAX_NAME_BYTES);
    CharacterCard::from_draft(&draft, "corr").expect("128 bytes is allowed");
    draft.name = "a".repeat(MAX_NAME_BYTES + 1);
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("129 bytes");
    assert_eq!(reason_of(&error), "card-name-too-long");
}

#[test]
fn an_epithet_or_description_over_its_limit_is_refused() {
    let mut draft = a_draft();
    draft.epithet = Some("e".repeat(MAX_EPITHET_BYTES + 1));
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("long epithet");
    assert_eq!(reason_of(&error), "card-epithet-too-long");

    let mut draft = a_draft();
    draft.description = "d".repeat(MAX_DESCRIPTION_BYTES + 1);
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("long description");
    assert_eq!(reason_of(&error), "card-description-too-long");
}

#[test]
fn control_characters_are_refused_outside_prose_fields() {
    let mut draft = a_draft();
    draft.name = "Il\u{7}ya".to_owned();
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("control in name");
    assert_eq!(reason_of(&error), "card-control-character");

    let mut draft = a_draft();
    draft.tags = vec!["bad\u{0}tag".to_owned()];
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("control in tag");
    assert_eq!(reason_of(&error), "card-control-character");

    // Prose may hold layout characters: a description with a newline is normal.
    let mut draft = a_draft();
    draft.description = "line one\nline two\tindented".to_owned();
    CharacterCard::from_draft(&draft, "corr").expect("layout characters are prose");
}

#[test]
fn the_tag_rules_are_each_reachable() {
    let mut draft = a_draft();
    draft.tags = (0..=MAX_TAGS).map(|index| format!("t{index}")).collect();
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("too many tags");
    assert_eq!(reason_of(&error), "card-too-many-tags");

    let mut draft = a_draft();
    draft.tags = vec![String::new()];
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("empty tag");
    assert_eq!(reason_of(&error), "card-tag-empty");

    let mut draft = a_draft();
    draft.tags = vec!["t".repeat(MAX_TAG_BYTES + 1)];
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("long tag");
    assert_eq!(reason_of(&error), "card-tag-too-long");

    let mut draft = a_draft();
    draft.tags = vec!["same".to_owned(), "same".to_owned()];
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("duplicate tag");
    assert_eq!(reason_of(&error), "card-duplicate-tag");
}

#[test]
fn created_by_must_be_a_known_provenance_word() {
    let mut draft = a_draft();
    draft.created_by = "generated".to_owned();
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("unknown provenance");
    assert_eq!(reason_of(&error), "card-created-by-invalid");
}

#[test]
fn a_malformed_being_id_is_refused_and_a_real_one_is_accepted() {
    let mut draft = a_draft();
    draft.being_id = Some("not-a-being".to_owned());
    let error = CharacterCard::from_draft(&draft, "corr").expect_err("malformed being id");
    assert_eq!(reason_of(&error), "card-being-id-invalid");

    let mut draft = a_draft();
    draft.being_id = Some(a_being().to_base32());
    let card = CharacterCard::from_draft(&draft, "corr").expect("a real being id");
    assert_eq!(card.bound_being(), Some(a_being()));
}

#[test]
fn a_document_from_a_newer_schema_says_what_this_build_supports() {
    let card = CharacterCard::from_draft(&a_draft(), "corr").expect("a valid draft");
    let mut value = serde_json::to_value(&card).expect("to value");
    value["schema_version"] = serde_json::json!(2);
    let bytes = serde_json::to_vec_pretty(&value).expect("to bytes");
    let error = CharacterCard::from_bytes(&bytes, "corr").expect_err("unknown version");
    assert_eq!(reason_of(&error), "card-schema-version-unsupported");
    assert!(
        error.message.contains("supports up to 1"),
        "the message must name the supported ceiling: {}",
        error.message
    );
}

#[test]
fn a_hand_edited_document_is_caught_by_the_id_check() {
    let card = CharacterCard::from_draft(&a_draft(), "corr").expect("a valid draft");
    let mut value = serde_json::to_value(&card).expect("to value");
    value["description"] = serde_json::json!("edited after the id was derived");
    let bytes = serde_json::to_vec_pretty(&value).expect("to bytes");
    let error = CharacterCard::from_bytes(&bytes, "corr").expect_err("edited content");
    assert_eq!(reason_of(&error), "card-id-mismatch");
}

#[test]
fn a_document_with_an_unknown_field_is_refused() {
    let card = CharacterCard::from_draft(&a_draft(), "corr").expect("a valid draft");
    let mut value = serde_json::to_value(&card).expect("to value");
    value["nickname"] = serde_json::json!("sneaky");
    let bytes = serde_json::to_vec_pretty(&value).expect("to bytes");
    let error = CharacterCard::from_bytes(&bytes, "corr").expect_err("unknown field");
    assert_eq!(reason_of(&error), "card-document-invalid");
}

// ---------------------------------------------------------------------------
// World cards
// ---------------------------------------------------------------------------

#[test]
fn a_world_card_records_the_worlds_identity_and_compares_it() {
    let root = TempDataDir::new("cards-world-card");
    seed_world(root.path(), world_id(), "before", 3, 1);
    let state = crate::test_support::load_world(root.path(), world_id())
        .world()
        .clone();
    let card = WorldCard::from_state(&state, None, "corr").expect("a valid world card");
    assert_eq!(card.world_id, world_id().to_hex());
    assert_eq!(card.seed, state.meta.world_seed.to_string());
    assert_eq!(
        card.generator_version,
        state.meta.generator_version.to_string()
    );
    assert!(card.summary.contains("Generated from seed"));
    assert!(is_card_id(&card.card_id));
    card.validate("corr").expect("validates");
    assert!(card.describes(&state));

    // A world that is not this one is refused, and the details say why.
    let other = {
        let mut other = state.clone();
        other.meta.world_seed = state.meta.world_seed.wrapping_add(1);
        other
    };
    assert!(!card.describes(&other));
    let details = card.mismatch_details(&other);
    assert_eq!(details["found"]["seed"], serde_json::json!(card.seed));
    assert_eq!(
        details["expected"]["seed"],
        serde_json::json!(other.meta.world_seed.to_string())
    );

    let bytes = card.to_bytes("corr").expect("serialise");
    assert_eq!(
        WorldCard::from_bytes(&bytes, "corr").expect("parse back"),
        card
    );
}

#[test]
fn a_world_card_needs_a_name_and_a_bounded_summary() {
    let unnamed = TempDataDir::new("cards-world-card-unnamed");
    seed_world(unnamed.path(), world_id(), "", 1, 1);
    let state = crate::test_support::load_world(unnamed.path(), world_id())
        .world()
        .clone();
    let error = WorldCard::from_state(&state, None, "corr").expect_err("unnamed world");
    assert_eq!(reason_of(&error), "card-name-empty");

    let named = TempDataDir::new("cards-world-card-named");
    seed_world_with(named.path(), world_id(), "named", 1, 1, |_| {});
    let state = crate::test_support::load_world(named.path(), world_id())
        .world()
        .clone();
    let long = "s".repeat(MAX_SUMMARY_BYTES + 1);
    let error =
        WorldCard::from_state(&state, Some(long.as_str()), "corr").expect_err("over-long summary");
    assert_eq!(reason_of(&error), "card-summary-too-long");
}

// ---------------------------------------------------------------------------
// The manifest
// ---------------------------------------------------------------------------

fn a_manifest() -> CardManifest {
    CardManifest::new(
        CHARACTER_CARD_KIND,
        "1",
        world_id().to_hex().as_str(),
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567",
        CARD_FILE,
        b"payload\n",
    )
}

#[test]
fn a_manifest_hash_binds_every_listed_file() {
    let manifest = a_manifest();
    manifest
        .validate("corr")
        .expect("a fresh manifest validates");
    let bytes = manifest.to_bytes("corr").expect("serialise");
    assert!(bytes.ends_with(b"\n"));
    let parsed = CardManifest::parse(&bytes, "corr").expect("parse back");
    assert_eq!(parsed, manifest);

    // Editing a digest, a length, or the kind must break the content hash.
    let mut edited = a_manifest();
    edited.files[0].sha256 = "0".repeat(64);
    let error = edited.validate("corr").expect_err("edited digest");
    assert_eq!(reason_of(&error), "card-content-hash-mismatch");

    let mut edited = a_manifest();
    edited.files[0].bytes += 1;
    let error = edited.validate("corr").expect_err("edited length");
    assert_eq!(reason_of(&error), "card-content-hash-mismatch");

    let mut edited = a_manifest();
    edited.export_kind = WORLD_CARD_KIND.to_owned();
    let error = edited.validate("corr").expect_err("edited kind");
    assert_eq!(reason_of(&error), "card-content-hash-mismatch");

    let mut edited = a_manifest();
    edited.card_id = "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ".to_owned();
    let error = edited.validate("corr").expect_err("edited card id");
    assert_eq!(reason_of(&error), "card-content-hash-mismatch");
}

#[test]
fn a_manifest_with_an_unknown_field_or_bad_version_is_refused() {
    let manifest = a_manifest();
    let mut value = serde_json::to_value(&manifest).expect("to value");
    value["exported_at"] = serde_json::json!("2026-01-01T00:00:00Z");
    let bytes = serde_json::to_vec_pretty(&value).expect("to bytes");
    let error = CardManifest::parse(&bytes, "corr").expect_err("unknown field");
    assert_eq!(reason_of(&error), "card-manifest-invalid");

    let mut value = serde_json::to_value(&manifest).expect("to value");
    value["schema_version"] = serde_json::json!(9);
    let bytes = serde_json::to_vec_pretty(&value).expect("to bytes");
    let error = CardManifest::parse(&bytes, "corr").expect_err("unknown version");
    assert_eq!(reason_of(&error), "card-schema-version-unsupported");
    assert!(error.message.contains("supports up to 1"));
}

#[test]
fn the_world_card_payload_name_is_the_world_card_file() {
    let manifest = CardManifest::new(
        WORLD_CARD_KIND,
        "1",
        world_id().to_hex().as_str(),
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567",
        WORLD_CARD_FILE,
        b"{}\n",
    );
    assert_eq!(manifest.files[0].path, "world-card.json");
    manifest.validate("corr").expect("valid");
}

// ---------------------------------------------------------------------------
// The card list: the read path the UI panel is built on (CAP-079)
// ---------------------------------------------------------------------------

/// `<data_dir>/worlds/<world_id>/cards` for [`world_id`].
fn cards_root(data_dir: &Path) -> PathBuf {
    crate::catalog::world_paths(data_dir, world_id())
        .root()
        .join(CARDS_DIR)
}

/// A data dir with one seeded world and no cards.
fn a_world(label: &str) -> TempDataDir {
    let root = TempDataDir::new(label);
    seed_world(root.path(), world_id(), "cards", 4, 1);
    root
}

/// Creates a card named `name` in the seeded world and returns its id.
fn create_card(root: &TempDataDir, name: &str) -> String {
    let mut draft = a_draft();
    draft.name = name.to_owned();
    let report = create_character_card(root.path(), &world_id().to_hex(), &draft, "corr-create")
        .expect("a card in a seeded world is created");
    report.card_id
}

/// Lists `world_id()`'s cards, insisting the call succeeds.
fn list(root: &TempDataDir, correlation_id: &str) -> super::schema::CharacterCardList {
    list_character_cards(root.path(), &world_id().to_hex(), correlation_id)
        .expect("listing a seeded world succeeds")
}

/// The ids in the order the list returned them.
fn listed_ids(list: &super::schema::CharacterCardList) -> Vec<&str> {
    list.cards
        .iter()
        .map(|card| card.card_id.as_str())
        .collect()
}

#[test]
fn an_absent_cards_directory_is_an_empty_list_and_is_not_created_by_listing() {
    let root = a_world("cards-list-empty");
    assert!(
        !cards_root(root.path()).exists(),
        "the fixture starts without a cards directory"
    );

    let list = list(&root, "corr-empty");
    assert_eq!(list.world_id, world_id().to_hex());
    assert_eq!(list.total, 0);
    assert_eq!(list.unreadable, 0);
    assert!(list.cards.is_empty());
    assert_eq!(list.correlation_id, "corr-empty");
    assert!(
        !cards_root(root.path()).exists(),
        "listing must not create the cards directory it reads"
    );
}

#[test]
fn the_list_is_ordered_by_card_id_whatever_order_the_cards_were_written() {
    let root = a_world("cards-list-order");
    let mut created = [
        create_card(&root, "Zeta"),
        create_card(&root, "Alpha"),
        create_card(&root, "Mu"),
    ];

    let list = list(&root, "corr-order");
    assert_eq!(list.total, 3);
    assert_eq!(list.unreadable, 0);

    let listed = listed_ids(&list);
    created.sort();
    assert_eq!(
        listed,
        created.iter().map(String::as_str).collect::<Vec<_>>(),
        "the list is card_id ascending, not the order the cards were created"
    );
    for card in &list.cards {
        assert!(card.readable, "every card here verifies");
        assert!(card.problem.is_none());
        assert_eq!(card.created_by.as_deref(), Some(CREATED_BY_MANUAL));
        assert!(!card.being_bound, "no draft bound a being");
    }
    let mut names: Vec<&str> = list
        .cards
        .iter()
        .map(|card| card.name.as_deref().expect("a readable row has a name"))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec!["Alpha", "Mu", "Zeta"],
        "every card is listed once"
    );
}

#[test]
fn a_broken_card_keeps_its_row_and_is_marked_unreadable() {
    let root = a_world("cards-list-broken");
    let good = create_card(&root, "Good");
    let broken = create_card(&root, "Broken");

    let payload = cards_root(root.path())
        .join(format!("character-{broken}"))
        .join(CARD_FILE);
    fs::write(&payload, b"{ this is not a card\n").expect("corrupt the payload");

    let list = list(&root, "corr-broken");
    assert_eq!(list.total, 2, "a broken card is still a card directory");
    assert_eq!(list.unreadable, 1);

    let listed = listed_ids(&list);
    let mut expected = vec![good.as_str(), broken.as_str()];
    expected.sort_unstable();
    assert_eq!(listed, expected, "the broken row keeps its sorted position");

    let row = list
        .cards
        .iter()
        .find(|card| card.card_id == broken)
        .expect("the broken card is listed, not skipped");
    assert!(!row.readable);
    assert!(row.name.is_none(), "there is no trustworthy text to show");
    assert!(row.epithet.is_none());
    assert!(row.created_by.is_none());
    assert!(!row.being_bound);
    let problem = row.problem.as_deref().expect("an unreadable row names why");
    assert!(
        CARD_REASONS.contains(&problem),
        "{problem:?} must be a frozen card reason word"
    );

    let readable = list
        .cards
        .iter()
        .find(|card| card.card_id == good)
        .expect("the readable card is listed");
    assert!(
        readable.readable,
        "one broken card does not poison the rest"
    );
    assert_eq!(readable.name.as_deref(), Some("Good"));
}

#[test]
fn a_directory_whose_name_is_not_a_card_id_is_marked_not_skipped() {
    let root = a_world("cards-list-not-an-id");
    let real = create_card(&root, "Real");
    fs::create_dir(cards_root(root.path()).join("character-not-a-card"))
        .expect("mkdir a hand-named card directory");

    let list = list(&root, "corr-not-an-id");
    assert_eq!(list.total, 2);
    assert_eq!(list.unreadable, 1);

    let row = list
        .cards
        .iter()
        .find(|card| card.card_id == "not-a-card")
        .expect("a hand-named directory is reported, not silently dropped");
    assert!(!row.readable);
    assert_eq!(row.problem.as_deref(), Some("card-id-invalid"));
    assert!(list.cards.iter().any(|summary| summary.card_id == real));
}

#[test]
fn a_file_where_the_card_root_belongs_is_refused() {
    let root = a_world("cards-list-root-is-a-file");
    fs::write(cards_root(root.path()), b"not a directory\n").expect("write a file in its place");

    let error = list_character_cards(root.path(), &world_id().to_hex(), "corr-file")
        .expect_err("a file where the card root belongs is a refusal");
    assert_eq!(reason_of(&error), "not-a-directory");
}

#[test]
fn an_unknown_world_is_refused_before_any_listing() {
    let root = TempDataDir::new("cards-list-no-world");
    let error = list_character_cards(root.path(), &world_id().to_hex(), "corr-no-world")
        .expect_err("there is no world to list");
    assert_eq!(reason_of(&error), "world-not-found");
}

#[test]
fn one_world_does_not_see_another_worlds_cards() {
    let root = TempDataDir::new("cards-list-isolation");
    let other = WorldId::from_bytes([0x3c; 16]);
    seed_world(root.path(), world_id(), "mine", 4, 1);
    seed_world(root.path(), other, "theirs", 4, 1);
    let mine = create_card(&root, "Only Mine");

    let my_list = list(&root, "corr-mine");
    assert_eq!(listed_ids(&my_list), vec![mine.as_str()]);

    let their_list =
        list_character_cards(root.path(), &other.to_hex(), "corr-theirs").expect("their world");
    assert_eq!(their_list.world_id, other.to_hex());
    assert_eq!(their_list.total, 0, "a sibling world's cards are invisible");
    assert!(their_list.cards.is_empty());
    assert!(
        !crate::catalog::world_paths(root.path(), other)
            .root()
            .join(CARDS_DIR)
            .exists(),
        "the other world never grew a cards directory"
    );
}
