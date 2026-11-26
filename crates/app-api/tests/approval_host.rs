//! The approval queue survives a restart, and a restart cannot invent a grant (JOB-0039 +).
//!
//! `crates/app-api/src/approval.rs` proved the queue's logic; nothing wrote it down. This file
//! covers the half that makes it a product surface: `agent.sqlite` under the data directory,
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
//! Every test builds its own data directory under the system temp dir and writes nothing into the
//! repository. There is no global state and no log sink, so these tests may run in parallel with
//! each other and with the rest of the suite.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::Value;
use world_store::NarrativeStore;
use world_store::layout::AgentPaths;

use app_api::{
    ApprovalHost, ApprovalSubmitRequest, ErrorCode, REASON_AGENT_STORE_UNAVAILABLE, Workspace,
    approval::{ApprovalDecideRequest, ApprovalRequestDto},
};

/// A data directory of its own, so tests cannot see each other's `agent.sqlite`.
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

    /// The documented location, taken from the layout rather than spelled again: `app-api` must
    /// not name a database file, and the store's own path type is the single source of truth.
    fn database(&self) -> PathBuf {
        AgentPaths::under_data_dir(&self.data_dir).database()
    }

    /// A workspace with the approval queue opened against this data directory.
    fn workspace(&self) -> Workspace {
        let mut workspace = Workspace::new();
        workspace
            .approval_list(self.path(), None, "test-list")
            .expect("the queue must open on a fresh data directory");
        workspace
    }
}

/// A submission the queue accepts: `spawn_entity` is one of the seven frozen tool names.
fn submission(note: &str, granted_at: u64, expires_at: u64) -> ApprovalSubmitRequest {
    ApprovalSubmitRequest {
        tool: "spawn_entity".to_string(),
        granted_at,
        expires_at,
        scope: "one_shot".to_string(),
        note: note.to_string(),
    }
}

/// The error as the wire sees it, so assertions pin the frozen surface rather than Rust fields.
fn wire(error: &app_api::ApiError) -> Value {
    serde_json::to_value(error).expect("ApiError must serialise")
}

/// `details.reason`, the only place new semantics may appear.
fn reason(error: &app_api::ApiError) -> String {
    wire(error)["details"]["reason"]
        .as_str()
        .expect("the error must carry a details.reason string")
        .to_string()
}

/// The rows of a batch whose id is `id`.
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

    // The assertion the whole slice exists for: the next list call agrees with the decision,
    // including the tick it was made at.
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

    // Queueing it wrote a row and changed the queue — and still granted nothing. The only way to
    // read a grant is the service, and the service has none for a pending request.
    let host = ApprovalHost::open(fixture.path(), "test-open").expect("open the database");
    assert!(
        host.service().granted_approval(id).is_none(),
        "a pending request must not be usable as a capability"
    );
    assert_eq!(host.service().queue().pending_count(), 1);

    // Approving it is what creates the capability, and only afterwards.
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

    // And a denial never becomes one, however it is read.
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

    // A brand new host, as if the application had been restarted.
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

    // Deciding one a second time is still refused: the replay restored the state, not a blank
    // request that could be decided again.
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

    // A perfectly valid SQLite file this build did not write: the narrative side channel's own
    // schema. It has a `schema_migrations` row at the same version as the agent schema with a
    // different checksum, which is exactly the "someone else's file" case.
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

    // Refused, not replaced: the file is still the foreign database it was.
    let after = std::fs::metadata(&database)
        .expect("the file is still there")
        .len();
    assert!(after >= before, "the refused file must not be truncated");
    // `NarrativeStore::open` re-checks the schema checksum, so a successful reopen proves the
    // file is still the narrative database it was rather than an adopted or rewritten one.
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

    // The frozen surface: no new variant, a reason inside details.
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
    // is an installation-level grant; putting it inside a save would make it vanish with a world.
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
