//! The narrative read path: stored prose reaches a caller (JOB-0025, CAP-076/CAP-077).
//!
//! JOB-0009 wrote model prose into the side channel `<world dir>/narrative.sqlite`. Nothing could
//! 把它读回来：没有 command、没有 DTO、没有 UI。这些测试覆盖读取的那一半——那些在
//! 批次对数据库内容说谎时会失败的测试：
//!
//! | property | test |
//! |---|---|
//! | a world that never narrated answers "no rows", and reading does not create the file | [`empty_side_channel_reads_as_zero_rows_without_creating_the_file`] |
//! | a stored sentence comes back verbatim, with its hash and `intact` | [`by_tick_read_returns_the_stored_sentence`] |
//! | `limit` truncates rows but never `total` | [`whole_world_limit_truncates_but_keeps_the_real_total`] |
//! | an edited `text` is reported as `intact = false`, not smoothed over | [`tampered_text_is_read_back_as_not_intact`] |
//! | a missing world and an unreadable side channel are errors, never empty pages | [`unknown_world_is_world_not_found`], [`unreadable_side_channel_is_store_unavailable`] |
//! | the wire shape is the frozen §3.2 shape | [`wire_shape_matches_the_contract`] |
//!
//! The world is real (an on-disk session over the real registry). The prose is written by this
//! 测试自己的 store，因为真实的模型往返是 `narrative_real_model.rs` 的职责，且它
//! 由环境变量开关控制；契约 §5.2 正是为此允许同形状的行。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use world_domain::{Revision, Tick, WorldId};
use world_sim::state::{WorldMeta, WorldState, default_clock};
use world_sim::{WorldSession, default_registry};
use world_store::{NarrativeRow, NarrativeStore, SqliteSaveSink, WorldPaths};

use app_api::projection::ProjectionRequest;
use app_api::workspace::Workspace;
use app_api::{
    DEFAULT_NARRATIVE_LIMIT, ErrorCode, MAX_NARRATIVE_LIMIT, NarrativeRequest,
    REASON_STORE_UNAVAILABLE, REASON_WORLD_NOT_FOUND, narrative_batch, narrative_limit,
};

const WORLD_ID_BYTE: u8 = 0x72;
/// The tick JOB-0009's round trip stored its sentence under (§5.2).
const NARRATIVE_TICK: u64 = 4_200;
/// store 自身往返所用的句子：一行模型口吻的文字。
const SENTENCE: &str = "I am simply waiting for the hunger to drop.";
const SECOND_SENTENCE: &str = "The river is low today.";
const THIRD_SENTENCE: &str = "Someone left a basket by the camp.";

// ---------------------------------------------------------------------------- fixtures

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_ID_BYTE; 16])
}

fn world_hex() -> String {
    format!("{WORLD_ID_BYTE:02x}").repeat(16)
}

fn world_state() -> WorldState {
    WorldState {
        meta: WorldMeta {
            world_id: world_id(),
            world_seed: 5,
            name: "Readtest".to_string(),
            tick: Tick::new(NARRATIVE_TICK),
            revision: Revision::new(1),
            clock: default_clock(),
            ..WorldMeta::default()
        },
        ..WorldState::default()
    }
}

/// 磁盘上一个真实的世界，使读取有保存索引可找、有目录可放
/// 旁边的侧信道。
struct Fixture {
    data_dir: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-narrread-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let data_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&data_dir).expect("create the temporary data dir");

        let paths = WorldPaths::under_data_dir(&data_dir, &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("open a fresh save index");
        let registry = default_registry().expect("build the default registry");
        let mut session = WorldSession::new(world_state(), registry, sink);
        session.save().expect("commit the seed save");

        Self { data_dir }
    }

    fn path(&self) -> &Path {
        &self.data_dir
    }

    fn paths(&self) -> WorldPaths {
        WorldPaths::under_data_dir(&self.data_dir, &world_id().to_hex())
    }

    /// The side channel's own file: `<world dir>/narrative.sqlite`.
    fn narrative_path(&self) -> PathBuf {
        self.paths().narratives()
    }

    /// 位于该夹具侧信道上的 store，首次使用时创建。
    fn store(&self) -> NarrativeStore {
        NarrativeStore::open(&self.narrative_path()).expect("open the side channel")
    }

    /// 一个已打开该夹具世界的 workspace，与宿主打开方式完全一致，因此一次读取
    /// 在省略 `world_id` 时，「屏幕上的世界」有所指。
    fn workspace(&self) -> Workspace {
        let mut workspace = Workspace::new();
        workspace
            .projection_query(
                self.path(),
                &ProjectionRequest {
                    world_id: world_hex(),
                    view: "world_overview".to_string(),
                    cursor: None,
                    limit: None,
                },
                "test-open",
            )
            .expect("the seeded world opens");
        workspace
    }

    /// 同一个 tick 上的三句话，按槽位顺序排列。
    fn store_three(&self) {
        let mut store = self.store();
        for (sequence, text) in [SENTENCE, SECOND_SENTENCE, THIRD_SENTENCE]
            .iter()
            .enumerate()
        {
            store
                .append(&narrative_row(sequence as u64, text))
                .expect("append a fixture row");
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

fn narrative_row(sequence: u64, text: &str) -> NarrativeRow {
    NarrativeRow::new(
        world_id(),
        Tick::new(NARRATIVE_TICK),
        sequence,
        format!("ai-fixture-{sequence:016x}"),
        "AEAAAAAAAAAAAAAAAAAAAAAAAB",
        "being_action",
        text,
    )
}

fn read_request(world: Option<&str>, tick: Option<u64>, limit: Option<u32>) -> NarrativeRequest {
    NarrativeRequest {
        world_id: world.map(str::to_string),
        tick,
        limit,
    }
}

fn hex32(bytes: &[u8; 32]) -> String {
    let mut text = String::with_capacity(64);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// 错误的 `details.reason`，没有时返回 `None`。
fn reason(error: &app_api::ApiError) -> Option<&str> {
    error
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(serde_json::Value::as_str)
}

// ------------------------------------------------------------------------- 空答案

#[test]
fn empty_side_channel_reads_as_zero_rows_without_creating_the_file() {
    let fixture = Fixture::new("empty");
    let db = fixture.narrative_path();
    assert!(!db.exists(), "a never-narrated world has no side channel");

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, None),
            "corr-empty",
        )
        .expect("an empty side channel is a success, not an error (§5.1)");

    assert_eq!(batch.world_id, world_hex());
    assert_eq!(batch.tick, None);
    assert!(batch.rows.is_empty(), "no rows to report");
    assert_eq!(batch.total, 0);
    assert!(!batch.truncated);

    // 读取不得物化数据库：写入方只在某个
    // turn 携带散文时才打开侧信道，而一次读取若创建了它，就会仅因观看而改变数据目录。
    assert!(
        !db.exists(),
        "reading a world that never narrated must not create {}",
        db.display()
    );
}

#[test]
fn empty_side_channel_reads_as_zero_rows_for_one_tick() {
    let fixture = Fixture::new("empty-tick");
    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, Some(NARRATIVE_TICK), Some(10)),
            "corr-empty-tick",
        )
        .expect("an empty side channel answers for a tick too");
    assert_eq!(batch.tick, Some(NARRATIVE_TICK));
    assert_eq!(batch.total, 0);
    assert!(batch.rows.is_empty());
    assert!(!batch.truncated);
}

// ---------------------------------------------------------------------- 已存句子

#[test]
fn by_tick_read_returns_the_stored_sentence() {
    let fixture = Fixture::new("by-tick");
    let row = narrative_row(0, SENTENCE);
    let expected_hash = hex32(&row.text_hash);
    fixture.store().append(&row).expect("store the sentence");

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, Some(NARRATIVE_TICK), None),
            "corr-tick",
        )
        .expect("the stored sentence is readable");

    assert_eq!(batch.world_id, world_hex());
    assert_eq!(batch.tick, Some(NARRATIVE_TICK), "the tick is echoed back");
    assert_eq!(batch.total, 1);
    assert!(!batch.truncated);
    assert_eq!(batch.rows.len(), 1);

    let stored = &batch.rows[0];
    assert_eq!(stored.tick, NARRATIVE_TICK);
    assert_eq!(stored.sequence, 0, "the first slot of that tick");
    assert_eq!(stored.text, SENTENCE, "the prose is verbatim (§3.2)");
    assert_eq!(
        stored.text_hash, expected_hash,
        "the hash is the stored one"
    );
    assert_eq!(
        stored.text_hash.len(),
        64,
        "a blake3 digest is 64 hex digits"
    );
    assert!(
        stored
            .text_hash
            .chars()
            .all(|digit| digit.is_ascii_digit() || ('a'..='f').contains(&digit)),
        "the hash is lowercase hex"
    );
    assert!(stored.intact, "a freshly written row is intact");
    assert_eq!(stored.proposal_id, row.proposal_id);
}

#[test]
fn whole_world_read_returns_every_tick() {
    let fixture = Fixture::new("whole-world");
    let mut store = fixture.store();
    store
        .append(&narrative_row(0, SENTENCE))
        .expect("row at the fixture tick");
    store
        .append(&NarrativeRow::new(
            world_id(),
            Tick::new(NARRATIVE_TICK + 1),
            0,
            "ai-fixture-next-tick",
            "AEAAAAAAAAAAAAAAAAAAAAAAAB",
            "being_action",
            SECOND_SENTENCE,
        ))
        .expect("row at the next tick");

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(fixture.path(), &read_request(None, None, None), "corr-all")
        .expect("a whole-world read works");

    assert_eq!(batch.tick, None, "a whole-world read reports no tick");
    assert_eq!(batch.total, 2);
    assert_eq!(batch.rows.len(), 2);
    assert_eq!(batch.rows[0].tick, NARRATIVE_TICK);
    assert_eq!(batch.rows[1].tick, NARRATIVE_TICK + 1);
    assert!(batch.rows.iter().all(|row| row.intact));
}

// ------------------------------------------------------------------------ limit/truncated

#[test]
fn whole_world_limit_truncates_but_keeps_the_real_total() {
    let fixture = Fixture::new("limit");
    fixture.store_three();

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, Some(2)),
            "corr-limit",
        )
        .expect("a limited read works");

    assert_eq!(batch.rows.len(), 2, "limit truncates the rows (§5.3)");
    assert_eq!(
        batch.total, 3,
        "total is the real row count, not rows.len()"
    );
    assert!(batch.truncated, "3 rows served as 2 is a truncated view");

    // 同一个世界不设限时不会被截断，这正是 `truncated`
    // 有意义而不是常量的原因。
    let full = workspace
        .narrative_query(fixture.path(), &read_request(None, None, None), "corr-full")
        .expect("the full read works");
    assert_eq!(full.rows.len(), 3);
    assert_eq!(full.total, 3);
    assert!(!full.truncated);
}

#[test]
fn tick_scoped_limit_reports_the_tick_total() {
    let fixture = Fixture::new("limit-tick");
    fixture.store_three();

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, Some(NARRATIVE_TICK), Some(2)),
            "corr-limit-tick",
        )
        .expect("a limited tick read works");

    assert_eq!(batch.rows.len(), 2);
    assert_eq!(batch.total, 3, "the tick holds three rows");
    assert!(batch.truncated);
    assert_eq!(
        batch
            .rows
            .iter()
            .map(|row| row.sequence)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "rows come back in slot order"
    );

    let other = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, Some(NARRATIVE_TICK + 500), None),
            "corr-other-tick",
        )
        .expect("an unrelated tick reads as empty");
    assert_eq!(other.total, 0);
    assert!(other.rows.is_empty());
    assert!(!other.truncated);
}

#[test]
fn narrative_limit_clamps_instead_of_refusing() {
    assert_eq!(narrative_limit(None), DEFAULT_NARRATIVE_LIMIT);
    assert_eq!(narrative_limit(Some(0)), MAX_NARRATIVE_LIMIT);
    assert_eq!(narrative_limit(Some(1)), 1);
    assert_eq!(narrative_limit(Some(200)), 200);
    assert_eq!(
        narrative_limit(Some(MAX_NARRATIVE_LIMIT)),
        MAX_NARRATIVE_LIMIT
    );
    assert_eq!(
        narrative_limit(Some(MAX_NARRATIVE_LIMIT + 1)),
        MAX_NARRATIVE_LIMIT
    );
    assert_eq!(narrative_limit(Some(u32::MAX)), MAX_NARRATIVE_LIMIT);
}

// -------------------------------------------------------------------------- 篡改证据

#[test]
fn tampered_text_is_read_back_as_not_intact() {
    let fixture = Fixture::new("tamper");
    let db = fixture.narrative_path();

    // 写入方存储时的那一行。
    let mut row = narrative_row(0, SENTENCE);
    let honest_hash = hex32(&row.text_hash);
    // Stand in for `UPDATE narrative SET text = ? WHERE ...`: only the `text` column moves, the
    // `text_hash` 列仍然描述着过去待在那里的句子。该行通过
    // store 自己的公开 API 写入，并以那条 UPDATE 会留下的
    // 字节形态落到磁盘上。
    //
    // `rusqlite` is a forbidden technology for this module (`docs/dependency-rules.json`,
    // app-api entry), so a literal SQL statement cannot be issued from here; see §6 of
    // `jobs/JOB-0025-narrative-read-path/verification.md`.
    row.text = "The river is high and the camp is gone.".to_string();
    fixture
        .store()
        .append(&row)
        .expect("store the altered sentence");

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, None),
            "corr-tamper",
        )
        .expect("a tampered side channel still reads");

    assert_eq!(batch.rows.len(), 1);
    let stored = &batch.rows[0];
    assert_eq!(stored.text, "The river is high and the camp is gone.");
    assert_eq!(
        stored.text_hash, honest_hash,
        "the hash column was not touched, exactly as a one-column UPDATE leaves it"
    );
    assert!(
        !stored.intact,
        "intact must come from NarrativeRow::is_intact(): the text no longer hashes to the stored digest"
    );
    assert!(
        db.is_file(),
        "the tamper was done to the real side channel, not to a mock"
    );
}

// ------------------------------------------------------------------------------- errors

#[test]
fn unknown_world_is_world_not_found() {
    let fixture = Fixture::new("unknown-world");
    let mut workspace = Workspace::new();
    let error = workspace
        .narrative_query(
            fixture.path(),
            &read_request(Some(&"0f".repeat(16)), None, None),
            "corr-unknown",
        )
        .expect_err("a world with no save index does not exist");

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.correlation_id, "corr-unknown");
    assert_eq!(reason(&error), Some(REASON_WORLD_NOT_FOUND));
    assert!(
        error.message.contains("no save index at"),
        "the message names the missing index: {}",
        error.message
    );
}

#[test]
fn malformed_world_id_is_world_not_found() {
    let fixture = Fixture::new("malformed-world");
    let mut workspace = Workspace::new();
    let error = workspace
        .narrative_query(
            fixture.path(),
            &read_request(Some("not-a-world-id"), None, None),
            "corr-malformed",
        )
        .expect_err("a malformed id names no world either");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason(&error), Some(REASON_WORLD_NOT_FOUND));
}

#[test]
fn unreadable_side_channel_is_store_unavailable() {
    let fixture = Fixture::new("garbage-store");
    // 在侧信道位置存在一个文件，但它不是数据库：store 无法
    // be opened, and that must surface as an error rather than as an empty page (§3.3, §6).
    std::fs::write(
        fixture.narrative_path(),
        b"this is not a sqlite database, it is a test of the error path",
    )
    .expect("write the broken side channel");

    let mut workspace = fixture.workspace();
    let error = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, None),
            "corr-broken",
        )
        .expect_err("an unopenable side channel is an error");

    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(error.correlation_id, "corr-broken");
    assert_eq!(reason(&error), Some(REASON_STORE_UNAVAILABLE));
    assert!(
        error.message.contains("narrative.sqlite"),
        "the message names the file: {}",
        error.message
    );
}

#[test]
fn a_store_less_read_never_fakes_an_empty_page() {
    // The contract's frozen semantic (§3.3) at the narrowest level: no store is an error with
    // JOB-0009 的 code，绝不是用 `rows: []` 假装成功。
    let error = narrative_batch(world_id(), None, None, None, "corr-none")
        .expect_err("no store means no prose is reachable");
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(reason(&error), Some(REASON_STORE_UNAVAILABLE));
    assert!(
        error.message.contains("is not open"),
        "the message says the channel is not open: {}",
        error.message
    );
}

#[test]
fn omitted_world_id_reads_the_open_world() {
    let fixture = Fixture::new("open-world");
    fixture.store_three();

    let mut workspace = fixture.workspace();
    let batch = workspace
        .narrative_query(fixture.path(), &read_request(None, None, None), "corr-open")
        .expect("the open world is the default subject");
    assert_eq!(batch.world_id, world_hex());
    assert_eq!(batch.total, 3);
}

#[test]
fn omitted_world_id_with_no_open_world_is_world_not_found() {
    let fixture = Fixture::new("no-open-world");
    fixture.store_three();

    // 从未有投影运行过，因此没有「屏幕上的世界」供 `None` 指代。
    let mut workspace = Workspace::new();
    let error = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, None),
            "corr-no-open",
        )
        .expect_err("there is no open world to read");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason(&error), Some(REASON_WORLD_NOT_FOUND));
    assert!(
        error.message.contains("no world is open"),
        "the message says why: {}",
        error.message
    );

    // 停止 workspace 会关闭屏幕上的世界，因此默认 subject 再次消失。
    let mut workspace = fixture.workspace();
    workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, None),
            "corr-before-stop",
        )
        .expect("the open world reads");
    workspace.stop();
    let error = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, None),
            "corr-after-stop",
        )
        .expect_err("a stopped workspace has no open world");
    assert_eq!(reason(&error), Some(REASON_WORLD_NOT_FOUND));
}

// -------------------------------------------------------------------------- 线上形状

#[test]
fn wire_shape_matches_the_contract() {
    let fixture = Fixture::new("wire");
    fixture.store_three();

    let mut workspace = fixture.workspace();
    let whole = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, None, Some(2)),
            "corr-wire",
        )
        .expect("read for the wire test");
    let value = serde_json::to_value(&whole).expect("the batch serialises");

    let object = value.as_object().expect("the batch is a JSON object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec!["rows", "tick", "total", "truncated", "world_id"],
        "the §3.2 field names, snake_case, no extras"
    );
    assert_eq!(object["world_id"], serde_json::json!(world_hex()));
    assert_eq!(
        object["tick"],
        serde_json::Value::Null,
        "tick is null for a whole-world read"
    );
    assert_eq!(
        object["total"],
        serde_json::json!(3),
        "total is a JSON number"
    );
    assert_eq!(object["truncated"], serde_json::json!(true));

    let rows = object["rows"].as_array().expect("rows is an array");
    assert_eq!(rows.len(), 2);
    let row = rows[0].as_object().expect("a row is a JSON object");
    let mut row_keys: Vec<&str> = row.keys().map(String::as_str).collect();
    row_keys.sort_unstable();
    assert_eq!(
        row_keys,
        vec![
            "intact",
            "proposal_id",
            "sequence",
            "text",
            "text_hash",
            "tick"
        ],
        "the §3.2 row fields, snake_case, no extras"
    );
    assert_eq!(row["tick"], serde_json::json!(NARRATIVE_TICK));
    assert_eq!(row["sequence"], serde_json::json!(0));
    assert_eq!(row["text"], serde_json::json!(SENTENCE));
    assert_eq!(row["intact"], serde_json::json!(true));

    let per_tick = workspace
        .narrative_query(
            fixture.path(),
            &read_request(None, Some(NARRATIVE_TICK), None),
            "corr-wire-tick",
        )
        .expect("read one tick for the wire test");
    let value = serde_json::to_value(&per_tick).expect("the tick batch serialises");
    assert_eq!(
        value["tick"],
        serde_json::json!(NARRATIVE_TICK),
        "a tick read echoes the tick as a number"
    );
}

#[test]
fn reading_does_not_change_the_side_channel() {
    let fixture = Fixture::new("read-only");
    fixture.store_three();
    let before = fixture.store().count(world_id()).expect("count the rows");

    let mut workspace = fixture.workspace();
    for correlation_id in ["corr-read-1", "corr-read-2", "corr-read-3"] {
        let batch = workspace
            .narrative_query(
                fixture.path(),
                &read_request(None, None, None),
                correlation_id,
            )
            .expect("the read works");
        assert_eq!(batch.total, before);
    }

    let after = fixture
        .store()
        .count(world_id())
        .expect("count the rows again");
    assert_eq!(
        before, after,
        "reads never append (§3.1: strictly read-only)"
    );
}
