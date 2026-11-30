//! Narrative attachment: model prose reaches the world as a side channel (§4.6, CAP-076).
//!
//! 这里每个测试都会在以下情况失败：若散文能抵达 `WorldState`，若为世界拒绝的 proposal 存下了
//! 散文，或者四条拒绝路径中的任何一条不再以稳定错误码报告。
//!
//! The world is real (an on-disk session over the real registry); only the model is a stand-in,
//! 因为真实后端不属于本 crate 的契约。真实后端由
//! `narrative_real_model.rs` 覆盖，该文件受环境变量门控并标了 `#[ignore]`。
//!
//! # 四条拒绝路径
//!
//! | path | produced by | code |
//! |---|---|---|
//! | the proposal expired before it arrived | `world-sim` | `STALE_PROPOSAL` |
//! | the proposal already has a sentence | the side channel's unique key | `DUPLICATE_NARRATIVE` |
//! | the sentence is over the size cap | `world-ai::narrative` | `NARRATIVE_TOO_LARGE` |
//! | the reply is not the agreed JSON shape | `world-ai::narrative` | `NARRATIVE_SCHEMA_INVALID` |

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use model_client::mock::MockModelPort;
use model_client::{FinishReason, Latency, ModelError, ModelPort, ModelResponse, Usage};
use world_domain::{
    BasisPoints, BeingActionPayload, BeingIntent, ContextHash, EntityId, EntityKind, Grams, KindId,
    PROPOSAL_KIND_BEING_ACTION, Payload, ProposalEnvelope, ProposalId, Revision, Source, Tick,
    WorldId,
};
use world_sim::state::{Being, Location, Region, WorldMeta, WorldState, default_clock};
use world_sim::{WorldSession, default_registry, subject_fingerprint};
use world_store::{NarrativeStore, SqliteSaveSink, WorldPaths};

use app_api::ai::AiModel;
use app_api::projection::ProjectionRequest;
use app_api::workspace::Workspace;
use app_api::{AiPumpReport, NarratedCandidate, submit_narrated};
use world_ai::narrative::{NARRATIVE_MAX_BYTES, parse_narrative_reply};

const WORLD_ID_BYTE: u8 = 0x6e;
const WORLD_TICK: u64 = 2_500;
const WORLD_REVISION: u64 = 3;
/// 远离这些测试能到达的任何 tick，因此健康的 proposal 永远不会过期。
const EXPIRY_MARGIN: u64 = 200;

// ---------------------------------------------------------------------------- fixtures

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_ID_BYTE; 16])
}

fn world_hex() -> String {
    format!("{:02x}", WORLD_ID_BYTE).repeat(16)
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

fn ayla() -> EntityId {
    entity(EntityKind::Being, 1)
}

fn request(world_id: &str, view: &str) -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_id.to_string(),
        view: view.to_string(),
        cursor: None,
        limit: None,
    }
}

/// 磁盘上一个含单个活体 being 的世界，好让侧通道旁边有一个真实目录。
struct Fixture {
    data_dir: std::path::PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-narr-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let data_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&data_dir).expect("create the temporary data dir");

        // 通过普通会话播种，好让夹具不依赖工作区。
        let paths = WorldPaths::under_data_dir(&data_dir, &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("open a fresh save index");
        let registry = default_registry().expect("build the default registry");
        let mut session = WorldSession::new(world_state(), registry, sink);
        session.save().expect("commit the seed save");

        Self { data_dir }
    }

    fn path(&self) -> &std::path::Path {
        &self.data_dir
    }

    /// The side channel's own file: `<world dir>/narrative.sqlite`.
    fn narrative_path(&self) -> std::path::PathBuf {
        WorldPaths::under_data_dir(&self.data_dir, &world_id().to_hex()).narratives()
    }

    /// 在本夹具世界之上的一个全新、运行中的会话。
    fn session(&self) -> WorldSession<SqliteSaveSink> {
        let paths = WorldPaths::under_data_dir(&self.data_dir, &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("reopen the save index");
        let registry = default_registry().expect("build the default registry");
        let mut session = WorldSession::open(world_id(), registry, sink).expect("open the world");
        session.start().expect("start ticking");
        session
    }

    fn store(&self) -> NarrativeStore {
        NarrativeStore::open(&self.narrative_path()).expect("open the side channel")
    }

    /// 一个打开了本夹具世界的工作区，与宿主打开它的方式完全一致。
    fn workspace(&self) -> Workspace {
        let mut workspace = Workspace::new();
        workspace
            .projection_query(
                self.path(),
                &request(&world_hex(), "world_overview"),
                "test-open",
            )
            .expect("the seeded world opens");
        workspace
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

fn world_state() -> WorldState {
    let mut state = WorldState {
        meta: WorldMeta {
            world_id: world_id(),
            world_seed: 3,
            name: "Narrativetest".to_string(),
            tick: Tick::new(WORLD_TICK),
            revision: Revision::new(WORLD_REVISION),
            clock: default_clock(),
            ..WorldMeta::default()
        },
        ..WorldState::default()
    };

    let region = entity(EntityKind::Region, 1);
    state.physical.regions.insert(
        region,
        Region {
            id: region,
            name: "Lowlands".to_string(),
            climate_code: 3,
            food_capacity: Grams::new(1_000),
            x: 0,
            y: 0,
        },
    );
    let camp = entity(EntityKind::Location, 1);
    state.physical.locations.insert(
        camp,
        Location {
            id: camp,
            region,
            name: "River Camp".to_string(),
            food_stock: Grams::new(500),
            food_capacity: Grams::new(800),
            regen_per_tick: Grams::new(5),
        },
    );
    let id = ayla();
    state.society.beings.insert(
        id,
        Being {
            id,
            name: "Ayla".to_string(),
            location: camp,
            hunger: BasisPoints::new(900),
            energy: BasisPoints::new(8_000),
            alive: true,
        },
    );

    state
}

// ------------------------------------------------------------------------------- ports

/// 一条带真实用量的脚本化回复，好让 `proposal_from_response` 的空补全守卫
/// (the Anthropic-thinking-on symptom) does not fire by accident.
fn model_response(text: &str) -> Result<ModelResponse, ModelError> {
    Ok(ModelResponse {
        request_id: String::new(),
        text: text.to_string(),
        usage: Usage {
            prompt_tokens: 120,
            completion_tokens: 24,
        },
        finish: FinishReason::Stop,
        model_id: "mock-model".to_string(),
        config_id: "mock-model@mock://local".to_string(),
        latency: Latency {
            enqueue_ms: 1,
            ttft_ms: 10,
            total_ms: 40,
        },
    })
}

fn answering_model(text: &str, replies: usize) -> MockModelPort {
    let steps = (0..replies).map(|_| model_response(text)).collect();
    MockModelPort::new(steps)
}

fn pump_until(
    workspace: &mut Workspace,
    tick: Tick,
    limit: u32,
    mut done: impl FnMut(&Workspace, &AiPumpReport) -> bool,
) -> Option<AiPumpReport> {
    for _ in 0..limit {
        let report = workspace.pump_ai(tick, 1);
        if done(workspace, &report) {
            return Some(report);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

// --------------------------------------------------------------------------- envelopes

/// A model proposal for `being` that matches the world *now*, so only the property under test
/// 能让它失败。
fn envelope(
    session: &WorldSession<SqliteSaveSink>,
    proposal_id: &str,
    being: EntityId,
    intent: BeingIntent,
    base_tick: u64,
    expires_at_tick: u64,
) -> ProposalEnvelope {
    let fingerprint =
        subject_fingerprint(session.world(), being).expect("the subject is in the world");
    ProposalEnvelope::new(
        ProposalId::new(proposal_id).expect("the fixture ids are valid"),
        session.world_id(),
        Tick::new(base_tick),
        Tick::new(expires_at_tick),
        ContextHash::from_bytes(fingerprint),
        Source::Model,
        being,
        KindId::new(PROPOSAL_KIND_BEING_ACTION).expect("the kind is valid"),
        Payload::new(BeingActionPayload::new(being, intent).to_bytes()),
    )
    .expect("the fixture envelope is valid")
}

// -------------------------------------------------------- 那一句话，端到端

#[test]
fn a_model_sentence_reaches_the_side_channel_only_after_the_world_accepts() {
    let fixture = Fixture::new("end-to-end");
    let sentence = "I kneel at the water and gather what the river left behind.";
    let reply = format!(r#"{{"intent": "forage", "text": "{sentence}"}}"#);
    let mut workspace = fixture.workspace();

    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(&reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_narrative(true);
    workspace.set_ai_enabled(true).expect("the queue turns on");

    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |workspace, _report| workspace.narrative_report().attached > 0,
    )
    .expect("one accepted proposal must produce one stored sentence");

    let report = workspace.narrative_report();
    assert_eq!(report.attached, 1, "exactly one sentence was stored");
    assert_eq!(report.refused, 0, "nothing was refused: {:?}", report);
    assert!(report.last_code.is_none());

    // 该行以被接受 proposal 的观察 tick 为键，并原样携带文本，
    // 其哈希仍然匹配。
    let store = fixture.store();
    let rows = store
        .rows_for_world(world_id())
        .expect("the side channel is readable");
    assert_eq!(rows.len(), 1, "one row, got {rows:?}");
    let row = &rows[0];
    assert_eq!(row.text, sentence);
    assert!(
        row.is_intact(),
        "the stored hash must match the stored text"
    );
    assert_eq!(row.tick, Tick::new(WORLD_TICK + 1));
    assert_eq!(row.sequence, 0);
    assert_eq!(row.kind, PROPOSAL_KIND_BEING_ACTION);
    assert_eq!(row.subject, ayla().to_string());
    assert!(
        store
            .contains_proposal(world_id(), &row.proposal_id)
            .expect("the index answers"),
        "the proposal id is recorded with its sentence"
    );

    // 世界自己对这次决策的记录在种类上没有变化：一个 proposal 被应用了。
    let status = workspace.ai_status();
    assert_eq!(status.proposals_accepted, "1");
}

#[test]
fn narrative_mode_off_stores_nothing_and_creates_no_file() {
    let fixture = Fixture::new("off");
    // 模型甚至按叙事形状作答；在模式关闭时，那个额外字段被
    // ignored (the historical parser tolerates it) and no side channel is ever opened.
    let reply = r#"{"intent": "forage", "text": "A sentence nobody asked for."}"#;
    let mut workspace = fixture.workspace();

    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let report = pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, report| report.accepted > 0,
    )
    .expect("the historical path still applies proposals");
    assert!(report.accepted >= 1, "got {report:?}");

    assert_eq!(workspace.narrative_report().attached, 0);
    assert!(
        !fixture.narrative_path().exists(),
        "with narrative mode off no side channel may exist, found {:?}",
        fixture.narrative_path()
    );
}

// ------------------------------------------------------------- 拒绝 1：过期的 proposal

#[test]
fn an_expired_proposal_is_refused_as_stale_and_keeps_no_sentence() {
    let fixture = Fixture::new("expired");
    let mut session = fixture.session();
    let mut store = fixture.store();

    // 在 tick 2_400 生成、有效到 2_450、在 2_500 提交：世界已经越过它。
    let expired = envelope(
        &session,
        "narr-expired-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK - 100,
        WORLD_TICK - 50,
    );
    let (submission, attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(
            expired,
            "A sentence about a past that never was.",
        )],
    );

    assert_eq!(attach.attached, 0, "no sentence may be stored");
    assert_eq!(attach.refused, 1);
    assert_eq!(
        attach.last_code,
        Some("STALE_PROPOSAL"),
        "an expired proposal must be refused with the world's own stable code"
    );
    assert_eq!(submission.accepted, 0);
    assert_eq!(submission.expired, 1);
    eprintln!(
        "[refusal 1 expired/stale] code={:?} refused={} attached={} submission=submitted:{} accepted:{} expired:{} rows:{}",
        attach.last_code,
        attach.refused,
        attach.attached,
        submission.submitted,
        submission.accepted,
        submission.expired,
        store.count(world_id()).expect("the side channel answers")
    );
    assert_eq!(
        store.count(world_id()).expect("the side channel answers"),
        0,
        "a refused proposal leaves no row"
    );
}

// ----------------------------------------------------------- 拒绝 2：重复的 proposal

#[test]
fn a_second_sentence_for_the_same_proposal_is_refused_as_duplicate() {
    let fixture = Fixture::new("duplicate");
    let mut session = fixture.session();
    let mut store = fixture.store();

    // `submit_proposal` 按 proposal id 幂等，因此第二次提交由
    // 第一次决定来回答——又是 `Accepted`。侧通道才是拒绝把同一个 proposal
    // 存两次的那一层，这正是让重放不会重复散文的原因。
    let first = envelope(
        &session,
        "narr-duplicate-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK,
        WORLD_TICK + EXPIRY_MARGIN,
    );
    let (_, first_attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(
            first.clone(),
            "The first telling.",
        )],
    );
    assert_eq!(first_attach.attached, 1, "the first sentence is stored");

    let (submission, second_attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(
            first,
            "A second telling of the same deed.",
        )],
    );
    assert_eq!(second_attach.attached, 0);
    assert_eq!(second_attach.refused, 1);
    assert_eq!(
        second_attach.last_code,
        Some("DUPLICATE_NARRATIVE"),
        "the side channel's unique key must refuse the second row"
    );
    assert_eq!(
        submission.submitted, 0,
        "an idempotent proposal is decided once, so the counters do not move again"
    );

    let rows = store.rows_for_world(world_id()).expect("readable");
    assert_eq!(rows.len(), 1, "one proposal, one sentence: {rows:?}");
    assert_eq!(rows[0].text, "The first telling.");
    eprintln!(
        "[refusal 2 duplicate] code={:?} refused={} attached={} rows:{} text:{:?}",
        second_attach.last_code,
        second_attach.refused,
        second_attach.attached,
        rows.len(),
        rows[0].text.as_str()
    );
}

// --------------------------------------------------------- 拒绝 3：句子超出上限

#[test]
fn an_oversized_sentence_is_refused_before_it_reaches_the_world() {
    let fixture = Fixture::new("oversized");
    let mut workspace = fixture.workspace();

    // 一颗散文炸弹：JSON 合法、键正确，但远超 `NARRATIVE_MAX_BYTES`。
    let bomb = "x".repeat(NARRATIVE_MAX_BYTES * 4);
    let reply = format!(r#"{{"intent": "forage", "text": "{bomb}"}}"#);
    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(&reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_narrative(true);
    workspace.set_ai_enabled(true).expect("the queue turns on");

    // 拒绝是彻底的：该回复不产生任何 proposal，改用一个确定性回退，并且
    // 队列 `last_error` 上的稳定错误码。
    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, report| report.completed > 0 && report.submitted > 0,
    )
    .expect("the turn must still submit the deterministic fallback");

    assert_eq!(
        workspace.ai_status().last_error.as_deref(),
        Some("NARRATIVE_TOO_LARGE")
    );
    eprintln!(
        "[refusal 3 too large] last_error={:?} attached={} store_file_exists:{}",
        workspace.ai_status().last_error,
        workspace.narrative_report().attached,
        fixture.narrative_path().exists()
    );
    assert_eq!(workspace.narrative_report().attached, 0);
    assert!(
        !fixture.narrative_path().exists(),
        "nothing was accepted with prose, so the side channel was never opened"
    );
}

#[test]
fn the_size_cap_is_measured_in_bytes_of_the_sentence_only() {
    let at_limit = format!(
        r#"{{"intent": "forage", "text": "{}"}}"#,
        "y".repeat(NARRATIVE_MAX_BYTES)
    );
    let parsed = parse_narrative_reply(&at_limit).expect("exactly at the cap is accepted");
    assert_eq!(parsed.intent, BeingIntent::Forage);
    assert_eq!(parsed.text_bytes(), NARRATIVE_MAX_BYTES);

    let over = format!(
        r#"{{"intent": "forage", "text": "{}"}}"#,
        "y".repeat(NARRATIVE_MAX_BYTES + 1)
    );
    let error = parse_narrative_reply(&over).expect_err("one byte over must be refused");
    assert_eq!(error.code(), "NARRATIVE_TOO_LARGE");
    assert!(
        error.to_string().contains(&NARRATIVE_MAX_BYTES.to_string()),
        "the message must name the cap: {error}"
    );
}

// ------------------------------------------------------------ 拒绝 4：非法 schema

#[test]
fn a_reply_outside_the_agreed_schema_is_refused_and_falls_back() {
    let fixture = Fixture::new("schema");
    let mut workspace = fixture.workspace();

    // intent 正确、没有句子：这正是被截断或不受语法约束的回复的形状。
    let reply = r#"{"intent": "forage"}"#;
    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_narrative(true);
    workspace.set_ai_enabled(true).expect("the queue turns on");

    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, report| report.completed > 0 && report.submitted > 0,
    )
    .expect("the fallback still keeps the world moving");

    assert_eq!(
        workspace.ai_status().last_error.as_deref(),
        Some("NARRATIVE_SCHEMA_INVALID")
    );
    eprintln!(
        "[refusal 4 schema invalid] last_error={:?} attached={} store_file_exists:{}",
        workspace.ai_status().last_error,
        workspace.narrative_report().attached,
        fixture.narrative_path().exists()
    );
    assert_eq!(workspace.narrative_report().attached, 0);
    assert!(!fixture.narrative_path().exists());
}

#[test]
fn the_four_refusal_codes_are_stable_strings() {
    // 这些字符串就是支持日志与 UI 会展示的内容；改动其中一个就是契约变更，
    // 因此它们按字面断言，而不是按形状断言。
    use world_ai::narrative::NarrativeError;

    assert_eq!(
        NarrativeError::Empty.code(),
        "NARRATIVE_SCHEMA_INVALID",
        "an empty sentence is a schema problem, not a size problem"
    );
    assert_eq!(
        NarrativeError::TooLarge {
            bytes: NARRATIVE_MAX_BYTES + 1,
            limit: NARRATIVE_MAX_BYTES,
        }
        .code(),
        "NARRATIVE_TOO_LARGE"
    );
    assert_eq!(
        parse_narrative_reply("not json at all")
            .expect_err("garbage is refused")
            .code(),
        "NARRATIVE_SCHEMA_INVALID"
    );
    assert_eq!(
        parse_narrative_reply(r#"{"intent": "forage", "text": 7}"#)
            .expect_err("a non-string sentence is refused")
            .code(),
        "NARRATIVE_SCHEMA_INVALID"
    );
    // `STALE_PROPOSAL` 与 `DUPLICATE_NARRATIVE` 在上面它们被产生的地方断言。
}

#[test]
fn a_sentence_is_never_submitted_as_a_proposal_payload() {
    let fixture = Fixture::new("payload");
    let mut session = fixture.session();
    let mut store = fixture.store();
    let sentence = "Words that must never become state.";

    let candidate = envelope(
        &session,
        "narr-payload-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK,
        WORLD_TICK + EXPIRY_MARGIN,
    );
    let (submission, attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(candidate.clone(), sentence)],
    );
    assert_eq!(attach.attached, 1);
    assert_eq!(submission.accepted, 1);

    // proposal 自身的 payload 仍恰好是冻结的 19 字节 intent 记录，而
    // 那个句子完全不在其中。
    let payload = candidate.payload().as_bytes();
    assert_eq!(
        payload.len(),
        world_domain::BEING_ACTION_PAYLOAD_LEN,
        "the payload layout is frozen"
    );
    assert!(
        !payload
            .windows(sentence.len())
            .any(|window| window == sentence.as_bytes()),
        "the sentence must not be inside the payload"
    );
}

#[test]
fn the_same_world_keeps_working_when_the_side_channel_is_unavailable() {
    let fixture = Fixture::new("no-store");
    let mut session = fixture.session();

    // 一个携带散文但没有 store 的轮次：调用方缺陷路径。该 proposal 仍然
    // submitted (the world must not depend on the side channel), and the prose is refused.
    let candidate = envelope(
        &session,
        "narr-nostore-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK,
        WORLD_TICK + EXPIRY_MARGIN,
    );
    let (submission, attach) = submit_narrated(
        &mut session,
        None,
        &[NarratedCandidate::narrated(
            candidate,
            "A sentence with nowhere to live.",
        )],
    );

    assert_eq!(submission.accepted, 1, "the world still decides");
    assert_eq!(attach.attached, 0);
    assert_eq!(attach.last_code, Some("NARRATIVE_STORE_UNAVAILABLE"));
}
