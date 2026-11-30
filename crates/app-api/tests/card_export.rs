//! CAP-079 角色卡与世界卡的集成覆盖。
//!
//! `app_api::export::cards` 内部的单元测试通过私有
//! seams. These tests use only the *public* surface a host has: seed a real world
//! 经由真实 save sink，调用卡片操作，并对磁盘上的字节做断言。
//! 这里的每一次变更都是真实的文件编辑——一张被拒绝的卡片，必须是
//! 因为文件系统上确实存在的字节而被拒绝，而不是因为一个
//! 与测试意见一致的模拟层。
//!
//! 有两个特性值得一开始就说明，因为好几个测试都依赖它们：
//!
//! * a character card is *world independent*: the document is a pure function of the
//!   草稿，而只有清单才指明卡片是在哪个世界中创建的；
//! * a card carries no clock. Nothing in an artifact is derived from `SystemTime`,
//!   所以同一输入的两次导出逐字节相同。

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

/// 每个跨世界测试在其间搬动卡片的两个世界。
const WORLD_A: u8 = 0x5a;
const WORLD_B: u8 = 0x3c;

/// 一个从未被播种的世界，用于“世界未找到”那种拒绝。
const WORLD_ABSENT: u8 = 0xb7;

/// 卡片清单的确切键集合，已排序。
const MANIFEST_KEYS: [&str; 7] = [
    "card_id",
    "content_hash",
    "export_kind",
    "files",
    "generator_version",
    "schema_version",
    "world_id",
];

/// 一个会自我删除的唯一临时目录。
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

/// 一个格式良好但在任何已播种世界中都不存在的 being id。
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

/// 像 studio 那样创建一个世界：一个全新的世界目录，里面恰好有一份
/// 已提交存档，包含一个活着的 being。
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

/// 大多数测试据以创建卡片的草稿。逐字段固定，因为这些值的每一个
/// 字节都会落进卡片 id。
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

/// `directory` 内直接包含的文件名，已排序。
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

/// 清单的已排序键，这正是“恰好七个”那句话的要点。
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

/// `text` 是否包含一段 `YYYY-MM-DD` 形状的字符，而不为一个形状引入正则
/// 引擎。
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

/// 复制卡片产物的两个文件，好让测试能损坏一份副本而让
/// 规范的卡片保持完整。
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

/// 只改动卡片文档的一个字节，同时保持 json 合法、文件长度不变：
/// 即 `description` 值的第一个字节。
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

/// 拒绝所携带的稳定原因，前提是信封是每个
/// `app_api` 拒绝都会用的那一个。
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

/// 断言一个目录恰好持有卡片产物的两个文件。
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

    // 清单恰好指名七样东西，而时钟不是其中之一。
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

    // 文档是清单的对应物，同样不携带时钟。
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

    // 两个清单不同，而世界 id 是唯一能解释这一点的字段。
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

    // 返回的文档就是存储的文档：没有重新序列化的漂移。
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

    // 再次导出到它自身是一次复核，而不是第二次写入。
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

    // 重新导入同一张卡片是幂等的，并且会持续声明来源。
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

    // 一份手工编辑过的副本：文档变了，清单没变。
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
    // 拒绝必须指名版本，而这只有在版本检查
    // 先于文件摘要比较运行时才会发生。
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

    // 再次导出同一个世界逐字节相同：卡片是
    // 世界身份的函数，而不是时钟的函数。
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

    // 世界卡绑定于它的世界：把它导入别处会被拒绝。
    let error = import_world_card(data_dir, &hex_b, &directory, "c-world-import")
        .expect_err("a world card cannot migrate to another world");
    assert_refusal(&error, REASON_CARD_WORLD_MISMATCH);
    assert!(
        !world_card_dir(data_dir, &hex_b).exists(),
        "a refused world-card import writes nothing"
    );

    // 把它导入它所描述的那个世界则是一次复核。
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

    // 一个从未被播种的世界。
    let absent_world = world(WORLD_ABSENT).to_hex();
    let error = create_character_card(data_dir, &absent_world, &draft("Nobody"), "c-no-world")
        .expect_err("a card cannot be created in a world that is not there");
    assert_refusal(&error, REASON_WORLD_NOT_FOUND);

    // 一份指名世界所不持有的 being 的草稿：被拒绝，而不是被悄悄解除绑定。
    let mut unbound = draft("Ghost");
    unbound.being_id = Some(absent_being_id().to_base32());
    let error = create_character_card(data_dir, &world_hex, &unbound, "c-no-being")
        .expect_err("a draft naming an absent being is refused");
    assert_refusal(&error, REASON_BEING_NOT_FOUND);

    // 一个格式良好但什么也不指名的卡片 id。
    let absent_card = "A".repeat(CARD_ID_LEN);
    let error = get_character_card(data_dir, &world_hex, &absent_card, "c-no-card")
        .expect_err("an absent card id is refused");
    assert_refusal(&error, REASON_CARD_NOT_FOUND);

    // 每一次拒绝都发生在任何卡片树被写入之前。
    assert!(
        !cards_dir(data_dir, &world_hex).exists(),
        "refused calls leave no card tree behind"
    );
}

#[test]
fn a_card_does_not_move_the_world_schema_version() {
    // 卡片契约有它自己的两个版本，而且两者都不是世界
    // 快照 schema：创建卡片绝不能迁移存档。
    assert_eq!(
        app_api::SCHEMA_VERSION,
        1,
        "the studio contract schema stays at 1"
    );
    assert_eq!(CARD_SCHEMA_VERSION, 1);
    assert_eq!(CARD_MANIFEST_SCHEMA_VERSION, 1);
    // 无论世界 schema 是什么，卡片都不能移动它：断言是
    // 这条记录是 store 支持的一种，而不是它是某个特定的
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

    // 卡片住在存档旁边，从不在存档里面。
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

    // 而存档仍能用这个构建唯一能读的那一个 schema 打开。
    let _sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
        .expect("the world still opens after a card was created");
}
