//! The approval queue survives a restart, and a restart cannot invent a grant (JOB-0039 +).
//!
//! `crates/app-api/src/approval.rs` proved the queue's logic; nothing wrote it down. This file
//! 覆盖了让它成为产品表面的那一半：数据目录下的 `agent.sqlite`，
//! owned by [`world_store::AgentStore`] and driven by [`app_api::ApprovalHost`] / [`app_api::Workspace`].
//!
//! | property | test |
//! |---|---|
//! | a decision through the service is what the next list call sees | [`a_decision_is_what_the_next_list_sees`] |
//! | queueing an approval is not granting it | [`a_queued_approval_is_not_a_grant`] |
//! | a pending approval is still pending after a reopen | [`a_pending_approval_survives_reopening`] |
//! | a decision is still that decision after a reopen, and still a grant only when approved | [`a_decision_survives_reopening`] |
//! | a foreign database is refused, not adopted or replaced | [`a_foreign_database_is_refused_rather_than_replaced`] |
//! | a file that is not a database is refused and left byte-for-byte alone | [`a_file_that_is_not_a_database_is_refused_and_left_alone`] |
//! | an unknown id stays `INVALID_ARGUMENT` — no eleventh `ErrorCode` | [`an_unknown_id_stays_inside_the_frozen_error_surface`] |
//! | the file lives at `<data_dir>/agent/agent.sqlite`, never inside a world | [`the_queue_lives_beside_the_worlds_and_never_inside_one`] |
//!
//! 每个测试在系统临时目录下建自己的数据目录，不向仓库里写
//! 任何东西。没有全局状态，也没有日志 sink，所以这些测试可以彼此
//! 并行运行，也可以与套件的其余部分并行。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::Value;
use world_store::NarrativeStore;
use world_store::layout::AgentPaths;

use app_api::{
    ApprovalHost, ApprovalSubmitRequest, ErrorCode, REASON_AGENT_STORE_UNAVAILABLE, Workspace,
    approval::{ApprovalDecideRequest, ApprovalRequestDto},
};

/// 一个属于它自己的数据目录，所以测试看不到彼此的 `agent.sqlite`。
struct Fixture {
    data_dir: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-approval-host-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let data_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&data_dir).expect("create the temporary data dir");
        Self { data_dir }
    }

    fn path(&self) -> &Path {
        &self.data_dir
    }

    /// 文档化的位置，取自布局而不是再拼一遍：`app-api` 不得
    /// 指名数据库文件，而 store 自己的路径类型是唯一事实来源。
    fn database(&self) -> PathBuf {
        AgentPaths::under_data_dir(&self.data_dir).database()
    }

    /// 一个 workspace，其审批队列对着这个数据目录打开。
    fn workspace(&self) -> Workspace {
        let mut workspace = Workspace::new();
        workspace
            .approval_list(self.path(), None, "test-list")
            .expect("the queue must open on a fresh data directory");
        workspace
    }
}

/// 一次队列会接受的提交：`spawn_entity` 是七个冻结工具名之一。
fn submission(note: &str, granted_at: u64, expires_at: u64) -> ApprovalSubmitRequest {
    ApprovalSubmitRequest {
        tool: "spawn_entity".to_string(),
        granted_at,
        expires_at,
        scope: "one_shot".to_string(),
        note: note.to_string(),
    }
}

/// 错误在线路上看到的样子，所以断言钉住的是冻结表面而不是 Rust 字段。
fn wire(error: &app_api::ApiError) -> Value {
    serde_json::to_value(error).expect("ApiError must serialise")
}

/// `details.reason`，新语义唯一可以出现的地方。
fn reason(error: &app_api::ApiError) -> String {
    wire(error)["details"]["reason"]
        .as_str()
        .expect("the error must carry a details.reason string")
        .to_string()
}

/// 一个 id 为 `id` 的批次的各行。
fn row_of(rows: &[ApprovalRequestDto], id: u64) -> Option<ApprovalRequestDto> {
    rows.iter().find(|row| row.id == id).cloned()
}

#[test]
fn a_decision_is_what_the_next_list_sees() {
    let fixture = Fixture::new("decision");
    let mut workspace = fixture.workspace();

    let queued = workspace
        .approval_submit(
            fixture.path(),
            &submission("one being", 10, 20),
            "test-submit",
        )
        .expect("the queue accepts a well formed submission");
    let id = queued.id;
    assert_eq!(queued.state, "pending", "a new request starts pending");

    let before = workspace
        .approval_list(fixture.path(), None, "test-list-before")
        .expect("list");
    assert_eq!(before.pending, 1, "one request waits");
    assert_eq!(
        row_of(&before.rows, id).map(|row| row.state),
        Some("pending".to_string())
    );

    let decided = workspace
        .approval_decide(
            fixture.path(),
            &ApprovalDecideRequest {
                id,
                decision: "approve".to_string(),
                at: 12,
                reason: None,
            },
            "test-decide",
        )
        .expect("approving a pending request is accepted");
    assert_eq!(decided.state, "approved");
    assert_eq!(
        decided.pending, 0,
        "the decision moved it out of the pending set"
    );

    // 整个切片存在的那个断言：下一次列表调用与裁决一致，
    // 包括做出裁决时的那个 tick。
    let after = workspace
        .approval_list(fixture.path(), None, "test-list-after")
        .expect("list");
    let row = row_of(&after.rows, id).expect("the request is still on the page");
    assert_eq!(row.state, "approved");
    assert_eq!(row.decided_at, Some(12));
    assert_eq!(row.denial, None);
    assert_eq!(after.pending, 0);
    assert_eq!(
        after.total, before.total,
        "a decision does not add a request"
    );
}

#[test]
fn a_queued_approval_is_not_a_grant() {
    let fixture = Fixture::new("not-a-grant");
    let mut workspace = fixture.workspace();

    let queued = workspace
        .approval_submit(fixture.path(), &submission("please", 10, 20), "test-submit")
        .expect("submit");
    let id = queued.id;

    // 把它入队写了一行并改变了队列——却仍然什么都没授予。要
    // 读一个授予只能通过服务，而服务对一个待处理请求没有任何授予。
    let host = ApprovalHost::open(fixture.path(), "test-open").expect("open the database");
    assert!(
        host.service().granted_approval(id).is_none(),
        "a pending request must not be usable as a capability"
    );
    assert_eq!(host.service().queue().pending_count(), 1);

    // 批准它才是创建能力的那一步，而且只在之后。
    let mut host = host;
    host.decide(
        ApprovalDecideRequest {
            id,
            decision: "approve".to_string(),
            at: 11,
            reason: None,
        },
        "test-decide",
    )
    .expect("approve");
    assert!(
        host.service().granted_approval(id).is_some(),
        "an approved request is the only thing that becomes a grant"
    );

    // 而一次拒绝无论怎么读，都永远变不成能力。
    let denied = host
        .submit(submission("no thanks", 10, 20), "test-submit-denied")
        .expect("submit a second request");
    host.decide(
        ApprovalDecideRequest {
            id: denied.id,
            decision: "deny".to_string(),
            at: 11,
            reason: Some("approval_operator_declined".to_string()),
        },
        "test-deny",
    )
    .expect("deny");
    assert!(
        host.service().granted_approval(denied.id).is_none(),
        "a denied request must never be a grant"
    );
}

#[test]
fn a_pending_approval_survives_reopening() {
    let fixture = Fixture::new("reopen-pending");

    let id = {
        let mut workspace = fixture.workspace();
        workspace
            .approval_submit(
                fixture.path(),
                &submission("survive me", 10, 20),
                "test-submit",
            )
            .expect("submit")
            .id
    };

    assert!(fixture.database().is_file(), "the row must be on disk");

    // 一个全新的宿主，仿佛应用被重启过。
    let reopened = ApprovalHost::open(fixture.path(), "test-reopen").expect("reopen");
    let batch = reopened.batch(None);
    assert_eq!(batch.pending, 1, "the pending request came back");
    let row = row_of(&batch.rows, id).expect("with the id it was given");
    assert_eq!(row.state, "pending");
    assert_eq!(row.tool, "spawn_entity");
    assert_eq!(row.scope, "one_shot");
    assert_eq!(row.granted_at, 10);
    assert_eq!(row.expires_at, 20);
    assert_eq!(row.note, "survive me");
    assert_eq!(row.decided_at, None);
    assert_eq!(row.denial, None);
    assert!(
        reopened.service().granted_approval(id).is_none(),
        "surviving a restart must not turn a pending request into a grant"
    );
}

#[test]
fn a_decision_survives_reopening() {
    let fixture = Fixture::new("reopen-decided");

    let (approved_id, denied_id) = {
        let mut host = ApprovalHost::open(fixture.path(), "test-open").expect("open");
        let approved = host
            .submit(submission("yes", 10, 20), "test-submit-a")
            .expect("submit");
        host.decide(
            ApprovalDecideRequest {
                id: approved.id,
                decision: "approve".to_string(),
                at: 13,
                reason: None,
            },
            "test-approve",
        )
        .expect("approve");

        let denied = host
            .submit(submission("no", 10, 20), "test-submit-d")
            .expect("submit");
        host.decide(
            ApprovalDecideRequest {
                id: denied.id,
                decision: "deny".to_string(),
                at: 14,
                reason: Some("approval_out_of_scope".to_string()),
            },
            "test-deny",
        )
        .expect("deny");
        (approved.id, denied.id)
    };

    let reopened = ApprovalHost::open(fixture.path(), "test-reopen").expect("reopen");
    let batch = reopened.batch(None);
    assert_eq!(batch.pending, 0, "both requests are terminal");
    assert_eq!(batch.total, 2, "and both are still there");

    let approved = row_of(&batch.rows, approved_id).expect("the approved row");
    assert_eq!(approved.state, "approved");
    assert_eq!(approved.decided_at, Some(13));
    assert_eq!(approved.denial, None);
    assert!(
        reopened.service().granted_approval(approved_id).is_some(),
        "an approval granted before the restart is still the same grant"
    );

    let denied = row_of(&batch.rows, denied_id).expect("the denied row");
    assert_eq!(denied.state, "denied");
    assert_eq!(denied.decided_at, Some(14));
    assert_eq!(denied.denial.as_deref(), Some("approval_out_of_scope"));
    assert!(
        reopened.service().granted_approval(denied_id).is_none(),
        "a denial replayed from disk must not come back as a grant"
    );

    // 第二次裁决同一个请求仍会被拒绝：回放恢复的是状态，而不是一个
    // 可以再次裁决的空白请求。
    let mut reopened = reopened;
    let error = reopened
        .decide(
            ApprovalDecideRequest {
                id: approved_id,
                decision: "approve".to_string(),
                at: 15,
                reason: None,
            },
            "test-decide-again",
        )
        .expect_err("an already decided request cannot be decided again");
    assert_eq!(
        wire(&error)["code"],
        Value::String("INVALID_ARGUMENT".to_string())
    );
    assert_eq!(reason(&error), "approval_queue_already_decided");
}

#[test]
fn a_foreign_database_is_refused_rather_than_replaced() {
    let fixture = Fixture::new("foreign");
    let database = fixture.database();
    std::fs::create_dir_all(database.parent().expect("the agent directory"))
        .expect("create the agent directory");

    // 一个本构建没有写过、完全合法的 SQLite 文件：叙事侧信道自己的
    // schema。它在与 agent schema 相同的版本上有一行 `schema_migrations`，
    // 但校验和不同，而这正是“别人的文件”那种情况。
    {
        let _foreign = NarrativeStore::open(&database).expect("write a foreign database");
    }
    let before = std::fs::metadata(&database)
        .expect("the foreign file exists")
        .len();
    assert!(before > 0);

    let error = ApprovalHost::open(fixture.path(), "test-foreign")
        .expect_err("a database with another schema must not be opened");
    assert_eq!(wire(&error)["code"], Value::String("INTERNAL".to_string()));
    assert_eq!(reason(&error), REASON_AGENT_STORE_UNAVAILABLE);

    // 被拒绝，而不是被替换：文件仍是它原本那个外来数据库。
    let after = std::fs::metadata(&database)
        .expect("the file is still there")
        .len();
    assert!(after >= before, "the refused file must not be truncated");
    // `NarrativeStore::open` 会重新检查 schema 校验和，所以一次成功的重开证明
    // 文件仍是它原本那个叙事数据库，而不是被采纳或重写过的。
    let _reopened = NarrativeStore::open(&database)
        .expect("the foreign database must still be a narrative store after the refusal");
}

#[test]
fn a_file_that_is_not_a_database_is_refused_and_left_alone() {
    let fixture = Fixture::new("not-a-database");
    let database = fixture.database();
    std::fs::create_dir_all(database.parent().expect("the agent directory"))
        .expect("create the agent directory");
    let junk: &[u8] = b"this is not a sqlite file, it is a note to whoever opens it\x00\x01\x02";
    std::fs::write(&database, junk).expect("write the junk file");

    let error = ApprovalHost::open(fixture.path(), "test-junk")
        .expect_err("a file that is not a database must be refused");
    assert_eq!(wire(&error)["code"], Value::String("INTERNAL".to_string()));
    assert_eq!(reason(&error), REASON_AGENT_STORE_UNAVAILABLE);

    let kept = std::fs::read(&database).expect("the junk file is still there");
    assert_eq!(
        kept, junk,
        "the refused file must be left byte-for-byte alone"
    );
}

#[test]
fn an_unknown_id_stays_inside_the_frozen_error_surface() {
    let fixture = Fixture::new("unknown-id");
    let mut workspace = fixture.workspace();

    let error = workspace
        .approval_decide(
            fixture.path(),
            &ApprovalDecideRequest {
                id: 9999,
                decision: "approve".to_string(),
                at: 10,
                reason: None,
            },
            "test-unknown",
        )
        .expect_err("an id that names no request is refused");

    // 冻结的表面：没有新变体，原因放在 details 里。
    assert_eq!(
        wire(&error)["code"],
        Value::String("INVALID_ARGUMENT".to_string())
    );
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(reason(&error), "approval_queue_not_found");
    assert_eq!(
        wire(&error)["correlation_id"],
        Value::String("test-unknown".to_string())
    );
}

#[test]
fn the_queue_lives_beside_the_worlds_and_never_inside_one() {
    let fixture = Fixture::new("layout");
    let mut workspace = fixture.workspace();
    workspace
        .approval_submit(
            fixture.path(),
            &submission("where am i", 10, 20),
            "test-submit",
        )
        .expect("submit");

    let database = fixture.database();
    assert!(
        database.is_file(),
        "the row must land in {}",
        database.display()
    );

    // The path is `<data_dir>/agent/agent.sqlite` — beside `worlds/`, not under it. An approval
    // 是安装级授予；把它放进存档会让它随世界一起消失。
    let worlds = fixture.path().join("worlds");
    assert!(
        !database.starts_with(&worlds),
        "the agent database must never live inside a world"
    );
    let agent_dir = fixture.path().join("agent");
    assert_eq!(
        database.parent().map(Path::to_path_buf),
        Some(agent_dir),
        "the database sits in the agent directory the layout names"
    );
}
