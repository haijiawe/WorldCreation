//! Integration coverage for the CAP-079 character and world cards.
//!
//! The unit tests inside `app_api::export::cards` drive the artifact through private
//! seams. These tests use only the *public* surface a host has: seed a real world
//! through the real save sink, call the card operations, and assert about bytes on
//! disk. Every mutation here is a real file edit — a card that is refused has to be
//! refused because of bytes that are actually on the filesystem, not because of a
//! mocked layer that agrees with the test.
//!
//! Two properties are worth stating up front because several tests lean on them:
//!
//! * a character card is *world independent*: the document is a pure function of the
//!   draft, and only the manifest names the world the card was created in;
//! * a card carries no clock. Nothing in an artifact is derived from `SystemTime`,
//!   so two exports of the same input are byte identical.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::export::cards::{
    CARD_ID_LEN, REASON_BEING_NOT_FOUND, REASON_CARD_CONTENT_HASH_MISMATCH,
    REASON_CARD_FILE_DIGEST_MISMATCH, REASON_CARD_NOT_FOUND,
    REASON_CARD_SCHEMA_VERSION_UNSUPPORTED, REASON_CARD_WORLD_MISMATCH, REASON_WORLD_NOT_FOUND,
};
use app_api::export::{
    CARD_FILE, CARD_MANIFEST_SCHEMA_VERSION, CARD_REASONS, CARD_SCHEMA_VERSION, CARDS_DIR,
    CHARACTER_CARD_DIR_PREFIX, CHARACTER_CARD_KIND, CREATED_BY_MANUAL, CharacterCard,
    CharacterCardDraft, WARNING_FROM_ANOTHER_WORLD, WORLD_CARD_DIR, WORLD_CARD_FILE,
    WORLD_CARD_KIND, create_character_card, export_character_card, export_world_card,
    get_character_card, import_character_card, import_world_card,
};
use app_api::sha256_hex;
use world_domain::{EntityId, EntityKind, Revision, Tick, WorldId, units::BasisPoints};
use world_sim::{Being, WorldSession, WorldState};
use world_store::{SqliteSaveSink, WorldPaths};

/// The two worlds every cross-world test moves a card between.
const WORLD_A: u8 = 0x5a;
const WORLD_B: u8 = 0x3c;

/// A world that is never seeded, used by the "world not found" refusal.
const WORLD_ABSENT: u8 = 0xb7;

/// The exact key set of a card manifest, in sorted order.
const MANIFEST_KEYS: [&str; 7] = [
    "card_id",
    "content_hash",
    "export_kind",
    "files",
    "generator_version",
    "schema_version",
    "world_id",
];

/// A unique scratch directory that deletes itself.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "app-api-card-export-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create scratch directory");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn world(byte: u8) -> WorldId {
    WorldId::from_bytes([byte; 16])
}

fn being_id() -> EntityId {
    EntityId::from_parts(EntityKind::Being, 7).expect("a being id")
}

/// A being id that is well formed but absent from every seeded world.
fn absent_being_id() -> EntityId {
    EntityId::from_parts(EntityKind::Being, 9).expect("an absent being id")
}

fn a_being(id: EntityId) -> Being {
    Being {
        id,
        name: format!("being-{}", id.to_base32()),
        location: EntityId::from_parts(EntityKind::Location, 1).expect("a location id"),
        hunger: BasisPoints::new(1_000),
        energy: BasisPoints::HUNDRED_PERCENT,
        alive: true,
    }
}

/// Creates a world the way the studio does: a fresh world directory with exactly one
/// committed save, containing one living being.
fn seed_world(data_dir: &Path, byte: u8, tick: u64) -> WorldId {
    let world_id = world(byte);
    let paths = WorldPaths::under_data_dir(data_dir, &world_id.to_hex());
    paths.create_save_dirs().expect("create world directories");
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open save index");

    let mut world = WorldState::default();
    world.meta.world_id = world_id;
    world.meta.world_seed = u64::from(byte);
    world.meta.name = format!("card-export-{byte:02x}");
    world.meta.tick = Tick::new(tick);
    world.meta.revision = Revision::new(1);
    world.society.beings.insert(being_id(), a_being(being_id()));

    let registry = world_sim::default_registry().expect("build system registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");
    world_id
}

/// The draft most tests create a card from. Fixed field by field, because every
/// byte of these values lands in the card id.
fn draft(name: &str) -> CharacterCardDraft {
    CharacterCardDraft {
        name: name.to_owned(),
        epithet: Some("the Steadfast".to_owned()),
        description: "A card written by the integration suite for the card export.".to_owned(),
        tags: vec!["integration".to_owned(), "card".to_owned()],
        being_id: None,
        created_by: CREATED_BY_MANUAL.to_owned(),
    }
}

fn cards_dir(data_dir: &Path, world_hex: &str) -> PathBuf {
    WorldPaths::under_data_dir(data_dir, world_hex)
        .root()
        .join(CARDS_DIR)
}

fn character_card_dir(data_dir: &Path, world_hex: &str, card_id: &str) -> PathBuf {
    cards_dir(data_dir, world_hex).join(format!("{CHARACTER_CARD_DIR_PREFIX}{card_id}"))
}

fn world_card_dir(data_dir: &Path, world_hex: &str) -> PathBuf {
    cards_dir(data_dir, world_hex).join(WORLD_CARD_DIR)
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn read_text(path: &Path) -> String {
    String::from_utf8(read(path))
        .unwrap_or_else(|error| panic!("utf-8 {}: {error}", path.display()))
}

/// The sorted file names directly inside `directory`.
fn file_names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("list {}: {error}", directory.display()))
        .map(|entry| {
            entry
                .expect("a directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

fn digest(path: &Path) -> String {
    sha256_hex(&read(path))
}

fn manifest_of(directory: &Path) -> serde_json::Value {
    let path = directory.join("manifest.json");
    serde_json::from_str(&read_text(&path))
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

/// The sorted keys of a manifest, which is the whole point of the "exactly seven
/// keys" assertion: a field that appears later (a time, a tick) changes this list.
fn manifest_keys(directory: &Path) -> Vec<String> {
    let manifest = manifest_of(directory);
    let mut keys: Vec<String> = manifest
        .as_object()
        .expect("a manifest is a json object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

/// Whether `text` contains a `YYYY-MM-DD` shaped run, without pulling in a regex
/// engine for one shape.
fn contains_a_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(10).any(|window| {
        window[..4].iter().all(u8::is_ascii_digit)
            && window[4] == b'-'
            && window[5..7].iter().all(u8::is_ascii_digit)
            && window[7] == b'-'
            && window[8..].iter().all(u8::is_ascii_digit)
    })
}

/// Copies the two files of a card artifact, so a test can damage a copy and leave
/// the canonical card intact.
fn copy_artifact(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create destination directory");
    for name in file_names(from) {
        fs::copy(from.join(&name), to.join(&name))
            .unwrap_or_else(|error| panic!("copy {name}: {error}"));
    }
}

/// Rewrites a manifest in place through `mutate`, keeping the on-disk shape (pretty
/// json plus the trailing newline the writer produces).
fn rewrite_manifest(directory: &Path, mutate: impl FnOnce(&mut serde_json::Value)) {
    let path = directory.join("manifest.json");
    let mut value = manifest_of(directory);
    mutate(&mut value);
    let mut text = serde_json::to_string_pretty(&value).expect("render manifest");
    text.push('\n');
    fs::write(&path, text).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

/// Changes exactly one byte of a card document while keeping the json valid and the
/// file length unchanged: the first byte of the `description` value.
fn tamper_payload_byte(path: &Path) {
    let mut bytes = read(path);
    let needle = b"\"description\": \"";
    let start = bytes
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("a description field")
        + needle.len();
    bytes[start] = if bytes[start] == b'A' { b'B' } else { b'A' };
    fs::write(path, &bytes).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

fn flip_first_hex_digit(hash: &str) -> String {
    let mut bytes = hash.as_bytes().to_vec();
    bytes[0] = if bytes[0] == b'0' { b'1' } else { b'0' };
    String::from_utf8(bytes).expect("a hex digest is ascii")
}

/// The stable reason a refusal carries, after checking the envelope is the one every
/// `app_api` refusal uses.
fn assert_refusal(error: &app_api::ApiError, expected: &str) {
    assert_eq!(
        error.code.as_str(),
        "INVALID_ARGUMENT",
        "a card refusal is an invalid-argument: {error:?}"
    );
    assert!(
        CARD_REASONS.contains(&expected),
        "{expected} is part of the published card vocabulary"
    );
    let reason = error
        .details
        .as_ref()
        .and_then(|details| details["reason"].as_str());
    assert_eq!(reason, Some(expected), "unexpected refusal: {error:?}");
}

/// Asserts a directory holds exactly the two files of a card artifact.
fn assert_two_files(directory: &Path, payload: &str) {
    assert!(directory.is_dir(), "{} is a directory", directory.display());
    let mut expected = vec!["manifest.json".to_owned(), payload.to_owned()];
    expected.sort();
    assert_eq!(
        file_names(directory),
        expected,
        "{} holds the manifest and the payload only",
        directory.display()
    );
}

#[test]
fn creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest() {
    let scratch = Scratch::new("create");
    let data_dir = scratch.path();
    let world_id = seed_world(data_dir, WORLD_A, 12);
    let world_hex = world_id.to_hex();

    let report = create_character_card(data_dir, &world_hex, &draft("Amara"), "c-create")
        .expect("a well-formed draft creates a card");

    assert_eq!(report.export_kind, CHARACTER_CARD_KIND);
    assert_eq!(report.manifest_schema_version, CARD_MANIFEST_SCHEMA_VERSION);
    assert_eq!(report.card_schema_version, CARD_SCHEMA_VERSION);
    assert_eq!(report.world_id, world_hex);
    assert!(report.created, "the first create writes the card");
    assert!(!report.being_bound, "an unbound draft binds no being");

    let directory = character_card_dir(data_dir, &world_hex, &report.card_id);
    assert_eq!(Path::new(&report.directory), directory.as_path());
    assert_two_files(&directory, CARD_FILE);

    // The manifest names exactly seven things, and a clock is not one of them.
    assert_eq!(
        manifest_keys(&directory),
        MANIFEST_KEYS.map(str::to_owned).to_vec()
    );

    let manifest = manifest_of(&directory);
    assert_eq!(
        manifest["schema_version"],
        serde_json::json!(CARD_MANIFEST_SCHEMA_VERSION)
    );
    assert_eq!(
        manifest["export_kind"],
        serde_json::json!(CHARACTER_CARD_KIND)
    );
    assert_eq!(manifest["world_id"], serde_json::json!(world_hex));
    assert_eq!(manifest["card_id"], serde_json::json!(report.card_id));
    let files = manifest["files"].as_array().expect("files is an array");
    assert_eq!(files.len(), 1, "a character card has one payload file");
    assert_eq!(files[0]["path"], serde_json::json!(CARD_FILE));
    assert_eq!(
        files[0]["bytes"],
        serde_json::json!(read(&directory.join(CARD_FILE)).len())
    );

    let manifest_text = read_text(&directory.join("manifest.json"));
    for forbidden in [
        "exported_at",
        "exported_at_tick",
        "created_at",
        "timestamp",
        "tick",
    ] {
        assert!(
            !manifest_text.contains(forbidden),
            "the manifest carries no {forbidden}: {manifest_text}"
        );
    }
    assert!(
        !contains_a_date(&manifest_text),
        "the manifest carries no date: {manifest_text}"
    );

    // The document is the counterpart of the manifest and carries no clock either.
    let card_text = read_text(&directory.join(CARD_FILE));
    assert!(
        !contains_a_date(&card_text),
        "the card carries no date: {card_text}"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&card_text).expect("a json document")["schema_version"],
        serde_json::json!(CARD_SCHEMA_VERSION)
    );
}

#[test]
fn the_same_draft_in_two_worlds_yields_the_same_document_and_one_card_id() {
    let scratch = Scratch::new("two-worlds");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_b = seed_world(data_dir, WORLD_B, 30);
    let (hex_a, hex_b) = (world_a.to_hex(), world_b.to_hex());

    let first = create_character_card(data_dir, &hex_a, &draft("Amara"), "c-two-a")
        .expect("the card is created in the first world");
    let second = create_character_card(data_dir, &hex_b, &draft("Amara"), "c-two-b")
        .expect("the same draft is created in the second world");

    assert_eq!(
        first.card_id, second.card_id,
        "the card id is content derived"
    );

    let dir_a = character_card_dir(data_dir, &hex_a, &first.card_id);
    let dir_b = character_card_dir(data_dir, &hex_b, &second.card_id);
    assert_eq!(
        read(&dir_a.join(CARD_FILE)),
        read(&dir_b.join(CARD_FILE)),
        "the document is byte identical across worlds"
    );

    let document = read_text(&dir_a.join(CARD_FILE));
    assert!(
        !document.contains(&hex_a) && !document.contains(&hex_b),
        "the document never names its world: {document}"
    );

    // The manifests differ, and the world id is the only field that explains it.
    let manifest_a = manifest_of(&dir_a);
    let manifest_b = manifest_of(&dir_b);
    assert_ne!(
        manifest_a, manifest_b,
        "the manifests name different worlds"
    );
    assert_eq!(manifest_a["world_id"], serde_json::json!(hex_a));
    assert_eq!(manifest_b["world_id"], serde_json::json!(hex_b));
    assert_ne!(
        manifest_a["content_hash"], manifest_b["content_hash"],
        "the manifest digest binds the world id"
    );
    for key in [
        "schema_version",
        "export_kind",
        "generator_version",
        "card_id",
        "files",
    ] {
        assert_eq!(
            manifest_a[key], manifest_b[key],
            "{key} is world independent"
        );
    }
}

#[test]
fn creating_the_same_card_twice_is_idempotent_and_leaves_the_bytes_alone() {
    let scratch = Scratch::new("idempotent-create");
    let data_dir = scratch.path();
    let world_id = seed_world(data_dir, WORLD_A, 12);
    let world_hex = world_id.to_hex();

    let first = create_character_card(data_dir, &world_hex, &draft("Amara"), "c-idempotent-1")
        .expect("the first create writes the card");
    let directory = character_card_dir(data_dir, &world_hex, &first.card_id);
    let payload = read(&directory.join(CARD_FILE));
    let manifest = read(&directory.join("manifest.json"));

    let second = create_character_card(data_dir, &world_hex, &draft("Amara"), "c-idempotent-2")
        .expect("the second create finds the card");

    assert!(first.created, "the first create reports a new artifact");
    assert!(
        !second.created,
        "the second create reports the artifact already existed"
    );
    assert_eq!(second.card_id, first.card_id);
    assert_eq!(second.content_hash, first.content_hash);
    assert_eq!(Path::new(&second.directory), directory.as_path());
    assert_eq!(read(&directory.join(CARD_FILE)), payload);
    assert_eq!(read(&directory.join("manifest.json")), manifest);
}

#[test]
fn reading_a_stored_card_returns_its_document_and_its_binding() {
    let scratch = Scratch::new("read");
    let data_dir = scratch.path();
    let world_id = seed_world(data_dir, WORLD_A, 12);
    let world_hex = world_id.to_hex();

    let mut bound = draft("Amara");
    bound.being_id = Some(being_id().to_base32());
    let created = create_character_card(data_dir, &world_hex, &bound, "c-read-create")
        .expect("a draft bound to a living being creates a card");
    assert!(created.being_bound, "the being resolves in this world");
    assert!(
        created.warnings.is_empty(),
        "warnings: {:?}",
        created.warnings
    );

    let view = get_character_card(data_dir, &world_hex, &created.card_id, "c-read")
        .expect("a stored card reads back");

    assert_eq!(view.card.card_id, created.card_id);
    assert_eq!(view.card.name, bound.name);
    assert_eq!(view.card.epithet, bound.epithet);
    assert_eq!(view.card.description, bound.description);
    assert_eq!(view.card.tags, bound.tags);
    assert_eq!(view.card.being_id, bound.being_id);
    assert_eq!(view.card.created_by, CREATED_BY_MANUAL);
    assert_eq!(view.card.schema_version, CARD_SCHEMA_VERSION);
    assert!(view.report.being_bound, "the report reports the binding");

    assert_eq!(view.report.world_id, world_hex);
    assert_eq!(view.report.export_kind, CHARACTER_CARD_KIND);
    assert_eq!(view.report.content_hash, created.content_hash);
    assert!(!view.report.created, "reading does not create");
    assert_eq!(
        Path::new(&view.report.directory),
        character_card_dir(data_dir, &world_hex, &created.card_id).as_path()
    );

    // The document returned is the document stored: no reserialization drift.
    let stored = CharacterCard::from_bytes(
        &read(&character_card_dir(data_dir, &world_hex, &created.card_id).join(CARD_FILE)),
        "c-read-parse",
    )
    .expect("the stored document parses");
    assert_eq!(stored, view.card);
}

#[test]
fn exporting_a_card_to_a_chosen_directory_copies_the_canonical_bytes() {
    let scratch = Scratch::new("export");
    let data_dir = scratch.path();
    let world_id = seed_world(data_dir, WORLD_A, 12);
    let world_hex = world_id.to_hex();
    let created = create_character_card(data_dir, &world_hex, &draft("Amara"), "c-export-create")
        .expect("the card exists to be exported");
    let canonical = character_card_dir(data_dir, &world_hex, &created.card_id);

    let destination = scratch.path().join("exported-card");
    let report = export_character_card(
        data_dir,
        &world_hex,
        &created.card_id,
        Some(&destination),
        "c-export",
    )
    .expect("a stored card exports to a chosen directory");

    assert!(report.created, "the export wrote a new directory");
    assert_eq!(Path::new(&report.directory), destination.as_path());
    assert_eq!(report.card_id, created.card_id);
    assert_eq!(report.content_hash, created.content_hash);
    assert_eq!(file_names(&destination), file_names(&canonical));
    for name in ["manifest.json", CARD_FILE] {
        assert_eq!(
            digest(&destination.join(name)),
            digest(&canonical.join(name)),
            "{name} is byte identical to the canonical file"
        );
    }

    // Exporting onto itself again is a re-verification, not a second write.
    let again = export_character_card(
        data_dir,
        &world_hex,
        &created.card_id,
        Some(&destination),
        "c-export-again",
    )
    .expect("exporting over the same directory re-verifies it");
    assert!(!again.created);
    assert_eq!(
        digest(&destination.join(CARD_FILE)),
        digest(&canonical.join(CARD_FILE))
    );
}

#[test]
fn importing_a_card_from_another_world_copies_it_and_warns_about_the_origin() {
    let scratch = Scratch::new("import");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_b = seed_world(data_dir, WORLD_B, 30);
    let (hex_a, hex_b) = (world_a.to_hex(), world_b.to_hex());

    let created = create_character_card(data_dir, &hex_a, &draft("Amara"), "c-import-create")
        .expect("the card is created in the source world");
    let source = character_card_dir(data_dir, &hex_a, &created.card_id);
    let target = character_card_dir(data_dir, &hex_b, &created.card_id);
    assert!(!target.exists(), "the target world holds no such card yet");

    let imported = import_character_card(data_dir, &hex_b, &source, "c-import")
        .expect("a card from another world imports");
    assert!(imported.created);
    assert_eq!(
        imported.world_id, hex_b,
        "the report belongs to the importing world"
    );
    assert_eq!(imported.card_id, created.card_id);
    assert!(
        imported
            .warnings
            .contains(&WARNING_FROM_ANOTHER_WORLD.to_owned()),
        "a cross-world import is announced: {:?}",
        imported.warnings
    );
    assert_eq!(read(&target.join(CARD_FILE)), read(&source.join(CARD_FILE)));
    assert_eq!(
        read(&target.join("manifest.json")),
        read(&source.join("manifest.json")),
        "the install is byte exact, manifest included"
    );
    assert_eq!(
        manifest_of(&target)["world_id"],
        serde_json::json!(hex_a),
        "the manifest still names the world the card was created in"
    );

    // Re-importing the same card is idempotent, and keeps announcing the origin.
    let again = import_character_card(data_dir, &hex_b, &source, "c-import-again")
        .expect("the second import finds the card");
    assert!(!again.created);
    assert_eq!(again.content_hash, imported.content_hash);
    assert!(
        again
            .warnings
            .contains(&WARNING_FROM_ANOTHER_WORLD.to_owned())
    );
    assert_eq!(read(&target.join(CARD_FILE)), read(&source.join(CARD_FILE)));
}

#[test]
fn a_hand_edited_card_document_is_refused_by_its_file_digest() {
    let scratch = Scratch::new("tamper-payload");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_b = seed_world(data_dir, WORLD_B, 30);
    let (hex_a, hex_b) = (world_a.to_hex(), world_b.to_hex());

    let created = create_character_card(data_dir, &hex_a, &draft("Amara"), "c-tamper-create")
        .expect("the card is created before it is damaged");
    let source = character_card_dir(data_dir, &hex_a, &created.card_id);

    // A hand-edited copy: the document changes, the manifest does not.
    let tampered = scratch.path().join("hand-edited-card");
    copy_artifact(&source, &tampered);
    let manifest_before = read(&tampered.join("manifest.json"));
    tamper_payload_byte(&tampered.join(CARD_FILE));
    assert_eq!(
        read(&tampered.join("manifest.json")),
        manifest_before,
        "the manifest is untouched, so the payload digest is the only thing that can fail"
    );
    assert_ne!(
        digest(&tampered.join(CARD_FILE)),
        digest(&source.join(CARD_FILE)),
        "the payload digest really changed"
    );

    let error = import_character_card(data_dir, &hex_b, &tampered, "c-tamper")
        .expect_err("a hand-edited card is refused");
    assert_refusal(&error, REASON_CARD_FILE_DIGEST_MISMATCH);
    assert!(
        !character_card_dir(data_dir, &hex_b, &created.card_id).exists(),
        "a refused import writes nothing"
    );
}

#[test]
fn a_manifest_whose_content_hash_does_not_bind_its_files_is_refused() {
    let scratch = Scratch::new("tamper-manifest");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_b = seed_world(data_dir, WORLD_B, 30);
    let (hex_a, hex_b) = (world_a.to_hex(), world_b.to_hex());

    let created = create_character_card(data_dir, &hex_a, &draft("Amara"), "c-manifest-create")
        .expect("the card is created before its manifest is damaged");
    let source = character_card_dir(data_dir, &hex_a, &created.card_id);

    let tampered = scratch.path().join("self-inconsistent-manifest");
    copy_artifact(&source, &tampered);
    let honest_hash = manifest_of(&tampered)["content_hash"]
        .as_str()
        .expect("a hex content hash")
        .to_owned();
    rewrite_manifest(&tampered, |manifest| {
        manifest["content_hash"] = serde_json::json!(flip_first_hex_digit(&honest_hash));
    });
    assert_ne!(
        manifest_of(&tampered)["content_hash"],
        serde_json::json!(honest_hash)
    );

    let error = import_character_card(data_dir, &hex_b, &tampered, "c-manifest")
        .expect_err("a manifest that does not bind its files is refused");
    assert_refusal(&error, REASON_CARD_CONTENT_HASH_MISMATCH);
    assert!(
        !character_card_dir(data_dir, &hex_b, &created.card_id).exists(),
        "a refused import writes nothing"
    );
}

#[test]
fn a_manifest_from_a_newer_schema_is_refused_before_the_file_digests_are_read() {
    let scratch = Scratch::new("unknown-version");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_b = seed_world(data_dir, WORLD_B, 30);
    let (hex_a, hex_b) = (world_a.to_hex(), world_b.to_hex());

    let created = create_character_card(data_dir, &hex_a, &draft("Amara"), "c-version-create")
        .expect("the card is created before its manifest is rewritten");
    let source = character_card_dir(data_dir, &hex_a, &created.card_id);

    // Both faults at once: a version this build cannot read *and* a damaged payload.
    // The refusal has to name the version, which only happens if the version check
    // runs before the file digests are compared.
    let tampered = scratch.path().join("newer-schema");
    copy_artifact(&source, &tampered);
    rewrite_manifest(&tampered, |manifest| {
        manifest["schema_version"] = serde_json::json!(CARD_MANIFEST_SCHEMA_VERSION + 1);
    });
    tamper_payload_byte(&tampered.join(CARD_FILE));

    let error = import_character_card(data_dir, &hex_b, &tampered, "c-version")
        .expect_err("a manifest from a newer schema is refused");
    assert_refusal(&error, REASON_CARD_SCHEMA_VERSION_UNSUPPORTED);
    assert!(
        !character_card_dir(data_dir, &hex_b, &created.card_id).exists(),
        "a refused import writes nothing"
    );
}

#[test]
fn the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world() {
    let scratch = Scratch::new("world-card");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_b = seed_world(data_dir, WORLD_B, 30);
    let (hex_a, hex_b) = (world_a.to_hex(), world_b.to_hex());

    let first = export_world_card(data_dir, &hex_a, None, "c-world-1")
        .expect("a committed world exports its card");
    assert!(first.created);
    assert_eq!(first.export_kind, WORLD_CARD_KIND);
    assert_eq!(first.world_id, hex_a);
    assert_eq!(first.seed, u64::from(WORLD_A).to_string());
    assert_eq!(first.generator_version, "0");

    let directory = world_card_dir(data_dir, &hex_a);
    assert_eq!(Path::new(&first.directory), directory.as_path());
    assert_two_files(&directory, WORLD_CARD_FILE);
    let payload = read(&directory.join(WORLD_CARD_FILE));
    let manifest = read(&directory.join("manifest.json"));

    // Exporting the same world again is byte identical: the card is a function of
    // the world's identity, not of a clock.
    let second = export_world_card(data_dir, &hex_a, None, "c-world-2")
        .expect("the second export finds the world card");
    assert!(!second.created, "the world card already existed");
    assert_eq!(second.card_id, first.card_id);
    assert_eq!(second.content_hash, first.content_hash);
    assert_eq!(read(&directory.join(WORLD_CARD_FILE)), payload);
    assert_eq!(read(&directory.join("manifest.json")), manifest);

    assert_eq!(
        manifest_keys(&directory),
        MANIFEST_KEYS.map(str::to_owned).to_vec()
    );
    let manifest_value = manifest_of(&directory);
    assert_eq!(
        manifest_value["export_kind"],
        serde_json::json!(WORLD_CARD_KIND)
    );
    assert_eq!(manifest_value["world_id"], serde_json::json!(hex_a));
    assert_eq!(
        manifest_value["files"]
            .as_array()
            .expect("files is an array")
            .len(),
        1
    );
    assert_eq!(
        manifest_value["files"][0]["path"],
        serde_json::json!(WORLD_CARD_FILE)
    );

    let manifest_text = read_text(&directory.join("manifest.json"));
    for forbidden in [
        "exported_at",
        "exported_at_tick",
        "created_at",
        "timestamp",
        "tick",
    ] {
        assert!(
            !manifest_text.contains(forbidden),
            "the world-card manifest carries no {forbidden}: {manifest_text}"
        );
    }
    assert!(!contains_a_date(&manifest_text));
    let card_text = read_text(&directory.join(WORLD_CARD_FILE));
    assert!(!contains_a_date(&card_text));
    assert!(
        !card_text.contains("\"tick\""),
        "the world card carries no tick: {card_text}"
    );

    // A world card is bound to its world: importing it elsewhere is refused.
    let error = import_world_card(data_dir, &hex_b, &directory, "c-world-import")
        .expect_err("a world card cannot migrate to another world");
    assert_refusal(&error, REASON_CARD_WORLD_MISMATCH);
    assert!(
        !world_card_dir(data_dir, &hex_b).exists(),
        "a refused world-card import writes nothing"
    );

    // Importing it into the world it describes is a re-verification.
    let home = import_world_card(data_dir, &hex_a, &directory, "c-world-home")
        .expect("a world card imports into its own world");
    assert!(!home.created);
    assert_eq!(home.card_id, first.card_id);
}

#[test]
fn the_card_refusals_are_stable_reason_codes() {
    let scratch = Scratch::new("refusals");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_hex = world_a.to_hex();

    // A world that was never seeded.
    let absent_world = world(WORLD_ABSENT).to_hex();
    let error = create_character_card(data_dir, &absent_world, &draft("Nobody"), "c-no-world")
        .expect_err("a card cannot be created in a world that is not there");
    assert_refusal(&error, REASON_WORLD_NOT_FOUND);

    // A draft naming a being the world does not hold: refused, not silently unbound.
    let mut unbound = draft("Ghost");
    unbound.being_id = Some(absent_being_id().to_base32());
    let error = create_character_card(data_dir, &world_hex, &unbound, "c-no-being")
        .expect_err("a draft naming an absent being is refused");
    assert_refusal(&error, REASON_BEING_NOT_FOUND);

    // A well-formed card id that names nothing.
    let absent_card = "A".repeat(CARD_ID_LEN);
    let error = get_character_card(data_dir, &world_hex, &absent_card, "c-no-card")
        .expect_err("an absent card id is refused");
    assert_refusal(&error, REASON_CARD_NOT_FOUND);

    // Every refusal happened before any card tree was written.
    assert!(
        !cards_dir(data_dir, &world_hex).exists(),
        "refused calls leave no card tree behind"
    );
}

#[test]
fn a_card_does_not_move_the_world_schema_version() {
    // The card contract has its own two versions, and neither of them is the world
    // snapshot schema: creating cards must not migrate the save.
    assert_eq!(
        app_api::SCHEMA_VERSION,
        1,
        "the studio contract schema stays at 1"
    );
    assert_eq!(CARD_SCHEMA_VERSION, 1);
    assert_eq!(CARD_MANIFEST_SCHEMA_VERSION, 1);
    // Whatever the world schema is, cards must not move it: the assertion is
    // that this record is one the store supports, not that it is any particular
    // number.
    assert_eq!(
        world_store::SUPPORTED_SCHEMA_VERSIONS,
        [world_sim::STATE_SCHEMA_VERSION],
        "the store supports exactly the schema the simulation writes"
    );

    let scratch = Scratch::new("schema");
    let data_dir = scratch.path();
    let world_a = seed_world(data_dir, WORLD_A, 12);
    let world_hex = world_a.to_hex();
    let paths = WorldPaths::under_data_dir(data_dir, &world_hex);

    let snapshots_before = file_names(&paths.snapshots());
    let index_before = read(&paths.index());

    let created = create_character_card(data_dir, &world_hex, &draft("Amara"), "c-schema")
        .expect("the card is created");
    export_world_card(data_dir, &world_hex, None, "c-schema-world")
        .expect("the world card is exported");

    // The cards live beside the save, never inside it.
    assert_eq!(
        file_names(&paths.snapshots()),
        snapshots_before,
        "creating a card writes no snapshot"
    );
    assert_eq!(
        read(&paths.index()),
        index_before,
        "creating a card leaves the save index untouched"
    );
    assert_eq!(created.card_schema_version, CARD_SCHEMA_VERSION);
    assert_eq!(
        created.manifest_schema_version,
        CARD_MANIFEST_SCHEMA_VERSION
    );

    // And the save still opens with the one schema this build can read.
    let _sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
        .expect("the world still opens after a card was created");
}
