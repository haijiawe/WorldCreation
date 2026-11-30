//! Contract tests for the growth journal export (JOB-0063).
//!
//! 这些文件的消费者是另一种语言、位于另一个进程，有它自己的
//! validator (`services/training/worldcreation_training/growth.py`). So the assertions here are
//! about the *file*: the number of lines, the bytes of a line, what a second export produces,
//! 以及一个无话可说的世界会怎样。对 `journal_line` 的单元测试证明的是
//! 函数；只有这些测试才证明归档。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use app_api::growth::{
    GrowthExportReport, GrowthExportRequest, JOURNAL_FILE, NAMES_FILE, QUALITY_UNASSESSED,
    REASON_NARRATIVE_STORE_MISSING, REASON_SUBJECT_IS_NOT_A_BEING,
};
use app_api::{ErrorCode, Workspace};
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick, WorldId};
use world_sim::state::{Being, Location, WorldState};
use world_sim::{WorldSession, default_registry};
use world_store::{NarrativeRow, NarrativeStore, SqliteSaveSink, WorldPaths};

const WORLD_BYTE: u8 = 0x5a;
const TICK: u64 = 48;
const PROSE: &str = "She traded the last of the barley for a place by the fire.";
const OTHER_PROSE: &str = "He walked the ridge until the rain found him.";

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_BYTE; 16])
}

fn being_id(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid being identifier")
}

fn location_id(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Location, counter).expect("valid location identifier")
}

/// 一个世界，同一地点有两名有名字的居民。
fn world_state() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = world_id();
    state.meta.name = "Ashfall Basin".to_string();
    state.meta.tick = Tick::new(TICK);

    let at = location_id(1);
    let region = EntityId::from_parts(EntityKind::Region, 1).expect("valid region identifier");
    state.physical.locations.insert(
        at,
        Location {
            id: at,
            region,
            name: "Greywater Mill".to_string(),
            food_stock: Grams::new(500),
            food_capacity: Grams::new(2_000),
            regen_per_tick: Grams::new(10),
        },
    );

    for (counter, name) in [(1u128, "Mira"), (2, "Corin")] {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: name.to_string(),
                location: at,
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(800),
                alive: true,
            },
        );
    }
    state
}

/// 一个会自我删除的临时数据目录。
struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-growth-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 磁盘上一个已播种的世界。
struct Fixture {
    dir: TempDataDir,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TempDataDir::new(label);

        // 通过产品自身的保存路径播种，使读取方解码的快照是真实的一份。
        let paths = WorldPaths::under_data_dir(dir.path(), &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("open a fresh save index");
        let registry = default_registry().expect("build the default registry");
        let mut session = WorldSession::new(world_state(), registry, sink);
        session.save().expect("commit the seed save");

        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn paths(&self) -> WorldPaths {
        WorldPaths::under_data_dir(self.path(), &world_id().to_hex())
    }

    /// 把 `rows` 追加到世界的旁路通道，必要时创建它。
    fn narrate(&self, rows: &[(u64, EntityId, &str)]) {
        let mut store = NarrativeStore::open(&self.paths().narratives())
            .expect("open the narrative side channel");
        for (sequence, subject, text) in rows {
            store
                .append(&NarrativeRow::new(
                    world_id(),
                    Tick::new(TICK),
                    *sequence,
                    format!("ai-fixture-{sequence:016x}"),
                    subject.to_base32(),
                    "being_action",
                    *text,
                ))
                .expect("append a narrative row");
        }
    }

    /// Appends rows with an explicit `(tick, sequence)`, in the order given.
    fn narrate_at(&self, rows: &[(u64, u64, EntityId, &str)]) {
        let mut store = NarrativeStore::open(&self.paths().narratives())
            .expect("open the narrative side channel");
        for (tick, sequence, subject, text) in rows {
            store
                .append(&NarrativeRow::new(
                    world_id(),
                    Tick::new(*tick),
                    *sequence,
                    format!("ai-fixture-{tick:08x}-{sequence:08x}"),
                    subject.to_base32(),
                    "being_action",
                    *text,
                ))
                .expect("append a narrative row");
        }
    }

    fn export(&self) -> GrowthExportReport {
        let mut workspace = Workspace::new();
        workspace
            .growth_export(
                self.path(),
                &GrowthExportRequest {
                    world_id: Some(world_id().to_hex()),
                },
                "corr-growth",
            )
            .expect("the export succeeds")
            .report
    }

    fn journal(&self) -> String {
        std::fs::read_to_string(self.paths().growth_dir().join(JOURNAL_FILE))
            .expect("the journal exists")
    }

    fn names(&self) -> String {
        std::fs::read_to_string(self.paths().growth_dir().join(NAMES_FILE))
            .expect("the name index exists")
    }
}

fn first_record(journal: &str) -> serde_json::Value {
    let line = journal.lines().next().expect("at least one line");
    serde_json::from_str(line).expect("a line is one JSON object")
}

#[test]
fn the_journal_holds_one_line_per_being_row_and_skips_the_rest() {
    let fixture = Fixture::new("lines");
    fixture.narrate(&[
        (0, being_id(1), PROSE),
        (1, being_id(2), OTHER_PROSE),
        // 地点可以携带散文；`being_id` 必须编码 being 种类码，因此这一行
        // 没有诚实的记录，只被计数而不写入。
        (2, location_id(1), "The mill stood empty for a season."),
    ]);

    let report = fixture.export();

    assert_eq!(report.narrative_rows, 3, "every stored row is looked at");
    assert_eq!(report.records_written, 2, "only the being rows are written");
    assert_eq!(
        report.skipped.subject_is_not_a_being, 1,
        "the location row is counted, not silently dropped"
    );
    assert_eq!(report.skipped.other_kind, 0);
    assert_eq!(report.reason, None, "the world did narrate");
    assert_eq!(report.world_id, world_id().to_hex());
    assert_eq!(report.world_name, "Ashfall Basin");

    let journal = fixture.journal();
    assert!(journal.ends_with('\n'), "every line is newline-terminated");
    assert_eq!(journal.lines().count(), 2, "two records, one per being row");
    assert!(journal.contains(PROSE), "the prose is stored verbatim");
    assert!(
        !journal.contains("The mill stood empty"),
        "a location's prose has no record"
    );
    assert_eq!(REASON_SUBJECT_IS_NOT_A_BEING, "subject-is-not-a-being");
}

#[test]
fn a_line_has_the_shape_the_training_side_validates() {
    let fixture = Fixture::new("shape");
    fixture.narrate(&[(0, being_id(2), OTHER_PROSE)]);
    fixture.export();

    let record = first_record(&fixture.journal());

    assert_eq!(record["kind"], "being_growth");
    assert_eq!(record["event"], "conversation");
    assert_eq!(record["event_id"], "growth-48-0");
    assert_eq!(record["world_id"], world_id().to_hex());
    assert_eq!(record["tick"], TICK);
    assert_eq!(record["sequence"], 0);

    // `being_id` 是 32 位小写十六进制，最高字节是种类码：消费者会重新推导出
    // 原始 id，并拒绝任何种类码不是 `4` 的项。
    let expected = format!("{:032x}", being_id(2).raw());
    assert_eq!(record["being_id"], expected);
    assert!(expected.starts_with("04"), "kind code 4 is the top byte");
    assert_eq!(
        expected.len(),
        32,
        "32 hex digits is what the consumer parses"
    );
}

#[test]
fn the_prose_reaches_the_trainer_verbatim_under_a_deterministic_prompt() {
    let fixture = Fixture::new("verbatim");
    fixture.narrate(&[(0, being_id(2), OTHER_PROSE)]);
    fixture.export();

    let record = first_record(&fixture.journal());
    let payload = &record["payload"];

    assert_eq!(
        payload["assistant"], OTHER_PROSE,
        "the assistant turn is the stored prose, not a rewrite"
    );
    assert_eq!(
        payload["user"],
        "At tick 48, Corin acted with the intent \"being_action\". Narrate that moment.",
        "the user turn is rendered from the row, so it repeats exactly"
    );
    assert!(
        payload["system"]
            .as_str()
            .is_some_and(|text| !text.is_empty()),
        "the system instruction is a constant"
    );
    assert_eq!(
        payload["quality"], QUALITY_UNASSESSED,
        "the producer has no quality signal and says so with a named constant"
    );
    assert_eq!(
        record["identifiers"]["being_names"][0], "Corin",
        "the consumer needs the name it may have to redact"
    );

    // 字段顺序就是线上顺序：读原始行，而不是解析后的值，因为解析后的
    // `serde_json::Value` 是排序映射，会轻易把重排过的 payload 藏起来。
    let line = fixture.journal();
    let line = line.lines().next().expect("one line");
    let mut cursor = 0;
    for key in ["system", "user", "assistant", "quality"] {
        let needle = format!("\"{key}\":");
        let found = line[cursor..]
            .find(&needle)
            .unwrap_or_else(|| panic!("the line lost its {key} field: {line}"));
        cursor += found + needle.len();
    }
}

#[test]
fn a_world_that_never_narrated_gets_an_empty_journal_and_no_new_database() {
    let fixture = Fixture::new("silent");
    assert!(
        !fixture.paths().narratives().is_file(),
        "the fixture has no side channel yet"
    );

    let report = fixture.export();

    assert_eq!(
        report.reason.as_deref(),
        Some(REASON_NARRATIVE_STORE_MISSING),
        "a world that never spoke says why the journal is empty"
    );
    assert_eq!(report.records_written, 0);
    assert_eq!(report.narrative_rows, 0);
    assert_eq!(fixture.journal(), "", "the journal exists and is empty");
    assert!(
        !fixture.paths().narratives().is_file(),
        "reading a missing side channel must not create one"
    );
    assert!(fixture.names().contains("Ashfall Basin"));
}

#[test]
fn two_exports_of_one_world_are_byte_identical() {
    let fixture = Fixture::new("repeat");
    fixture.narrate(&[(0, being_id(1), PROSE), (1, being_id(2), OTHER_PROSE)]);

    fixture.export();
    let first_journal = fixture.journal();
    let first_names = fixture.names();
    fixture.export();

    assert_eq!(fixture.journal(), first_journal, "the journal is stable");
    assert_eq!(fixture.names(), first_names, "the name index is stable");
}

#[test]
fn the_names_document_carries_every_name_the_journal_could_mention() {
    let fixture = Fixture::new("names");
    fixture.narrate(&[(0, being_id(1), PROSE)]);
    fixture.export();

    let document: serde_json::Value =
        serde_json::from_str(&fixture.names()).expect("the name index is JSON");
    assert_eq!(document["schema_version"], 1);

    let world = &document["worlds"][world_id().to_hex()];
    assert_eq!(world["world_name"], "Ashfall Basin");
    assert_eq!(world["being_names"], serde_json::json!(["Mira", "Corin"]));
    assert_eq!(
        world["place_names"],
        serde_json::json!(["Greywater Mill"]),
        "places are named too: prose mentions them"
    );
    assert!(
        fixture.names().ends_with('\n'),
        "the name index is a text file with a final newline"
    );
}

#[test]
fn an_unknown_world_is_refused_before_a_directory_is_created() {
    let dir = TempDataDir::new("unknown-world");
    let absent = WorldId::from_bytes([0x11; 16]);
    let mut workspace = Workspace::new();

    let error = workspace
        .growth_export(
            dir.path(),
            &GrowthExportRequest {
                world_id: Some(absent.to_hex()),
            },
            "corr-unknown",
        )
        .expect_err("an unknown world is refused");

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    let paths = WorldPaths::under_data_dir(dir.path(), &absent.to_hex());
    assert!(
        !paths.growth_dir().exists(),
        "nothing is written for a world that does not exist"
    );
}

#[test]
fn a_request_with_no_world_id_fails_when_nothing_is_on_screen() {
    let fixture = Fixture::new("no-screen");
    let mut workspace = Workspace::new();

    let error = workspace
        .growth_export(
            fixture.path(),
            &GrowthExportRequest { world_id: None },
            "corr-no-screen",
        )
        .expect_err("nothing is on screen, so there is nothing to export");

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        !fixture.paths().growth_dir().exists(),
        "a refused request writes nothing"
    );
}

#[test]
fn the_export_writes_only_under_the_growth_directory() {
    let fixture = Fixture::new("untouched");
    fixture.narrate(&[(0, being_id(1), PROSE)]);

    // 会话会解码的存档、它旁边的快照，以及散文本身，都是
    // 世界自己的文件。导出是对已存散文的投影，因此它唯一可以触碰的
    // 是它自己的目录。
    let paths = fixture.paths();
    let index_before = std::fs::read(paths.index()).expect("the save index exists");
    let snapshots_before = directory_bytes(&paths.snapshots());
    let narratives_before = std::fs::read(paths.narratives()).expect("the side channel exists");

    fixture.export();

    assert_eq!(
        std::fs::read(paths.index()).expect("the save index still exists"),
        index_before,
        "the export must not touch the save index"
    );
    assert_eq!(
        directory_bytes(&paths.snapshots()),
        snapshots_before,
        "the export must not write a snapshot"
    );
    assert_eq!(
        std::fs::read(paths.narratives()).expect("the side channel still exists"),
        narratives_before,
        "the export reads the prose and leaves it alone"
    );
    assert!(
        paths.growth_dir().is_dir(),
        "the only new thing is the directory the export owns"
    );
}

/// `dir` 下每个文件的字节，以文件名为键：重写相同内容算作
/// 未变，而新增或删除的文件则不算。
fn directory_bytes(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("the directory exists") {
        let entry = entry.expect("a directory entry");
        let path = entry.path();
        if path.is_file() {
            let name = path
                .file_name()
                .expect("a file has a name")
                .to_string_lossy()
                .into_owned();
            out.insert(name, std::fs::read(&path).expect("the file reads"));
        }
    }
    out
}

#[test]
fn the_journal_is_ordered_by_tick_then_sequence() {
    let fixture = Fixture::new("order");
    // 存储的行按 store 给出的顺序应答；journal 不得继承这个
    // 偶然性。同一世界的两次导出必须能干净地 diff，因此文件按某个
    // `(tick, sequence)` — the same key the training side sorts by when it re-derives the file.
    fixture.narrate_at(&[
        (60, 0, being_id(1), "the late one"),
        (48, 5, being_id(2), "the middle one"),
        (48, 1, being_id(1), "the first one"),
    ]);

    let report = fixture.export();

    assert_eq!(report.records_written, 3);
    let journal = fixture.journal();
    let keys: Vec<(u64, u64)> = journal
        .lines()
        .map(|line| {
            let record: serde_json::Value =
                serde_json::from_str(line).expect("a line is one JSON object");
            (
                record["tick"].as_u64().expect("tick is a number"),
                record["sequence"].as_u64().expect("sequence is a number"),
            )
        })
        .collect();
    assert_eq!(
        keys,
        vec![(48, 1), (48, 5), (60, 0)],
        "the journal is ordered by (tick, sequence), not by the order rows were stored"
    );

    let first: serde_json::Value =
        serde_json::from_str(journal.lines().next().expect("a first line"))
            .expect("the first line parses");
    assert_eq!(
        first["payload"]["assistant"], "the first one",
        "the first line is the earliest row, not the earliest append"
    );
}
