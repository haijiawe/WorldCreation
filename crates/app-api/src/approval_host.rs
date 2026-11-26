//! The approval queue with a file behind it (JOB-0039 next slice: persistence + host reach).
//!
//! # The shape of this module
//!
//! [`ApprovalService`] is the frozen, in-memory interface: it owns an
//! `agent_runtime::ApprovalQueue` and converts between wire types and the runtime's types. It
//! never touches a disk. [`ApprovalHost`] wraps it with a `world_store::AgentStore` and keeps the
//! two in step, so that
//!
//! - a submission that the runtime accepted is on disk before the caller is told it worked, and
//! - a decision that the runtime took is on disk before the caller is told it worked.
//!
//! The wire types crossing this module are the ones `approval` already froze. Nothing here adds a
//! field, and in particular nothing here hands a caller a runtime handle: the only way to reach
//! the queue is through [`ApprovalService`], whose `granted_approval` is the *only* thing that
//! can authorise a tool call, and which requires the queue to have approved that id first. Storing
//! a row cannot create such a grant — the store only ever records what the queue already said.
//!
//! # Why reopening replays instead of loading rows
//!
//! `agent_runtime::ApprovalQueue` keeps its requests private and has no constructor that accepts
//! rows, by design: a persisted row that could be injected would be a way to fabricate a decided
//! approval without the audit trail that `decide` writes. So [`ApprovalHost::open`] restores the
//! queue by re-running, in id order, the same public calls the previous session made — `submit`,
//! then `decide` for the rows that have a decision. The id the queue allocates during replay is
//! compared with the stored id, so a database whose rows do not line up is refused instead of
//! being silently renumbered.
//!
//! One consequence is worth stating because it is visible in the counters: `audit_total` after a
//! reopen counts the replayed transitions (one per submission, one per decision), which is
//! exactly what the previous session's queue counted. Nothing is invented and nothing is lost.
//!
//! # Error surface
//!
//! `ErrorCode` is frozen at ten variants (`crates/app-api/src/error.rs`), and this module adds
//! none. A database that cannot be opened or replayed is [`crate::error::ErrorCode::Internal`] with
//! `details.reason` set to [`REASON_AGENT_STORE_UNAVAILABLE`] or [`REASON_AGENT_STORE_INCONSISTENT`], the
//! same shape [`crate::narrative`] uses for its own side channel.

use std::path::{Path, PathBuf};

use world_store::agent::{AgentApprovalRow, AgentStore};
use world_store::layout::AgentPaths;

use crate::approval::{
    ApprovalBatch, ApprovalDecideRequest, ApprovalDecisionDto, ApprovalRequestDto, ApprovalService,
    ApprovalSubmitRequest,
};
use crate::error::ApiError;

/// Stable `details.reason` for an `agent.sqlite` that cannot be opened, read or written.
pub const REASON_AGENT_STORE_UNAVAILABLE: &str = "AGENT_STORE_UNAVAILABLE";

/// Stable `details.reason` for a database whose rows do not describe the queue they claim to.
pub const REASON_AGENT_STORE_INCONSISTENT: &str = "AGENT_STORE_INCONSISTENT";

/// The approval queue plus the database it is mirrored to.
pub struct ApprovalHost {
    service: ApprovalService,
    store: AgentStore,
    path: PathBuf,
}

impl std::fmt::Debug for ApprovalHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApprovalHost")
            .field("path", &self.path)
            .field("pending", &self.service.queue().pending_count())
            .field("total", &self.service.queue().len())
            .finish_non_exhaustive()
    }
}

impl ApprovalHost {
    /// Opens `<data_dir>/agent/agent.sqlite` and restores the queue it holds.
    ///
    /// # Errors
    ///
    /// [`crate::error::ErrorCode::Internal`] with [`REASON_AGENT_STORE_UNAVAILABLE`] when the file cannot be opened
    /// (wrong schema, foreign file, unreadable), or with [`REASON_AGENT_STORE_INCONSISTENT`] when it
    /// opens but its rows cannot be replayed into the same queue.
    pub fn open(data_dir: &Path, correlation_id: &str) -> Result<Self, ApiError> {
        let paths = AgentPaths::under_data_dir(data_dir);
        let path = paths.database();
        let store = AgentStore::open_for(&paths)
            .map_err(|error| unavailable(&path, &error, correlation_id))?;
        let mut host = Self {
            service: ApprovalService::new(),
            store,
            path,
        };
        host.restore(correlation_id)?;
        Ok(host)
    }

    /// An in-memory host, for callers that must not touch a disk (tests, dry runs).
    ///
    /// # Errors
    ///
    /// [`crate::error::ErrorCode::Internal`] with [`REASON_AGENT_STORE_UNAVAILABLE`] when SQLite cannot be prepared
    /// in memory.
    pub fn open_in_memory(correlation_id: &str) -> Result<Self, ApiError> {
        let store = AgentStore::open_in_memory()
            .map_err(|error| unavailable(Path::new(":memory:"), &error, correlation_id))?;
        Ok(Self {
            service: ApprovalService::new(),
            store,
            path: PathBuf::from(":memory:"),
        })
    }

    /// Where the queue is mirrored to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The narrow service, for callers that only evaluate a grant.
    #[must_use]
    pub fn service(&self) -> &ApprovalService {
        &self.service
    }

    /// The queue page, exactly as [`ApprovalService::batch`] builds it.
    #[must_use]
    pub fn batch(&self, limit: Option<u32>) -> ApprovalBatch {
        self.service.batch(limit)
    }

    /// Queues one approval, then records it.
    ///
    /// The write happens before this returns, so a caller that saw `Ok` can rely on the row
    /// surviving a crash. A failed write is reported as an error even though the queue already
    /// accepted the request: the caller must not believe in a durable queue that is not durable.
    ///
    /// # Errors
    ///
    /// Whatever [`ApprovalService::submit`] refuses (unknown tool, unknown scope, empty window,
    /// a full queue), plus [`REASON_AGENT_STORE_UNAVAILABLE`] when the row cannot be written.
    pub fn submit(
        &mut self,
        request: ApprovalSubmitRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let answer = self.service.submit(request, correlation_id)?;
        self.persist(answer.id, correlation_id)?;
        Ok(answer)
    }

    /// Decides one approval, then records the decision.
    ///
    /// Approving here still grants nothing: the grant is
    /// [`ApprovalService::granted_approval`], called by whoever is about to run the tool.
    ///
    /// # Errors
    ///
    /// Whatever [`ApprovalService::decide`] refuses (unknown id, already decided, missing or
    /// unexpected denial reason), plus [`REASON_AGENT_STORE_UNAVAILABLE`] when the row cannot be written.
    pub fn decide(
        &mut self,
        request: ApprovalDecideRequest,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let answer = self.service.decide(request, correlation_id)?;
        self.persist(answer.id, correlation_id)?;
        Ok(answer)
    }

    /// Expires every request whose window closed at `at`, and records each one.
    ///
    /// # Errors
    ///
    /// Whatever [`ApprovalService::expire_due`] refuses, plus [`REASON_AGENT_STORE_UNAVAILABLE`] when a
    /// row cannot be written.
    pub fn expire_due(
        &mut self,
        at: u64,
        correlation_id: &str,
    ) -> Result<ApprovalDecisionDto, ApiError> {
        let answer = self.service.expire_due(at, correlation_id)?;
        // `expire_due` reports how many it expired; each such id is now terminal, so persist
        // every terminal row that is not yet on disk. Reading the queue is cheaper and more
        // honest than guessing which ids changed.
        for row in self.service.queue().requests() {
            if row.state().is_terminal() {
                self.persist(row.id(), correlation_id)?;
            }
        }
        Ok(answer)
    }

    /// Writes the row for `id`, or fails loudly.
    fn persist(&self, id: u64, correlation_id: &str) -> Result<(), ApiError> {
        let request = self
            .service
            .request(id)
            .ok_or_else(|| inconsistent(id, correlation_id))?;
        let row = row_of(&request);
        self.store
            .save(&row)
            .map_err(|error| unavailable(&self.path, &error, correlation_id))
    }

    /// Rebuilds the queue by replaying the stored rows in id order.
    fn restore(&mut self, correlation_id: &str) -> Result<(), ApiError> {
        let rows = self
            .store
            .rows()
            .map_err(|error| unavailable(&self.path, &error, correlation_id))?;

        for row in rows {
            let submitted = self.service.submit(
                ApprovalSubmitRequest {
                    tool: row.tool.clone(),
                    granted_at: row.granted_at,
                    expires_at: row.expires_at,
                    scope: row.scope.clone(),
                    note: row.note.clone(),
                },
                correlation_id,
            )?;
            if submitted.id != row.id {
                return Err(inconsistent(row.id, correlation_id));
            }
            if row.state == "pending" {
                continue;
            }

            // Re-running the decision is what makes this a restore rather than an injection: the
            // queue re-derives the state, and an approval whose window had already closed comes
            // back as `expired` — which is why the expected state is compared, not assumed.
            let at = row
                .decided_at
                .ok_or_else(|| inconsistent(row.id, correlation_id))?;
            let decided = self.service.decide(
                ApprovalDecideRequest {
                    id: row.id,
                    decision: if row.state == "denied" {
                        "deny"
                    } else {
                        "approve"
                    }
                    .to_string(),
                    at,
                    reason: row.denial.clone(),
                },
                correlation_id,
            );
            let restored = self.service.request(row.id).map(|dto| dto.state);
            if restored.as_deref() != Some(row.state.as_str()) {
                return Err(match decided {
                    Ok(_) => inconsistent(row.id, correlation_id),
                    Err(error) => error,
                });
            }
        }
        Ok(())
    }
}

/// The stored shape of one wire request.
fn row_of(request: &ApprovalRequestDto) -> AgentApprovalRow {
    AgentApprovalRow {
        id: request.id,
        tool: request.tool.clone(),
        scope: request.scope.clone(),
        granted_at: request.granted_at,
        expires_at: request.expires_at,
        requested_at: request.granted_at,
        note: request.note.clone(),
        state: request.state.clone(),
        decided_at: request.decided_at,
        denial: request.denial.clone(),
    }
}

/// The store failure, as the frozen error surface can express it.
fn unavailable(path: &Path, source: &impl std::fmt::Display, correlation_id: &str) -> ApiError {
    ApiError::internal(
        format!("agent database {} cannot be used: {source}", path.display()),
        correlation_id,
    )
    .with_details(serde_json::json!({ "reason": REASON_AGENT_STORE_UNAVAILABLE }))
}

/// A database whose rows do not describe the queue they claim to.
fn inconsistent(id: u64, correlation_id: &str) -> ApiError {
    ApiError::internal(
        format!("agent database row {id} does not replay into the queue it was written from"),
        correlation_id,
    )
    .with_details(serde_json::json!({ "reason": REASON_AGENT_STORE_INCONSISTENT }))
}

/// The queue this workspace keeps open for one data directory.
///
/// Mirrors [`crate::narrative`]'s attach record and the worker's `ensure_worker` discipline: the
/// opened database is reused only while the data directory is the same, and opening is lazy so a
/// command that never touches approvals never creates `agent.sqlite`.
#[derive(Debug, Default)]
pub struct ApprovalAttach {
    data_dir: Option<PathBuf>,
    host: Option<ApprovalHost>,
}

impl ApprovalAttach {
    /// No database opened yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The data directory the open database belongs to, when one is open.
    #[must_use]
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// Where the open database lives, when one is open.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.host.as_ref().map(ApprovalHost::path)
    }

    /// The open database, when one is open.
    #[must_use]
    pub fn host(&self) -> Option<&ApprovalHost> {
        self.host.as_ref()
    }

    /// The open database, mutably.
    pub fn host_mut(&mut self) -> Option<&mut ApprovalHost> {
        self.host.as_mut()
    }

    /// Remembers `host` as the database for `data_dir`, dropping whatever was open before.
    pub fn attach(&mut self, data_dir: &Path, host: ApprovalHost) {
        self.data_dir = Some(data_dir.to_path_buf());
        self.host = Some(host);
    }

    /// Forgets the open database (the file stays where it is).
    pub fn detach(&mut self) {
        self.data_dir = None;
        self.host = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_attach_opens_nothing() {
        let attach = ApprovalAttach::new();
        assert!(attach.data_dir().is_none());
        assert!(attach.path().is_none());
        assert!(attach.host().is_none());
    }

    #[test]
    fn the_row_carries_the_window_and_the_note_across() {
        let request = ApprovalRequestDto {
            id: 3,
            tool: "spawn_entity".to_string(),
            scope: "one_shot".to_string(),
            granted_at: 4,
            expires_at: 8,
            state: "pending".to_string(),
            decided_at: None,
            denial: None,
            note: "one being".to_string(),
        };
        let row = row_of(&request);
        assert_eq!(row.id, 3);
        assert_eq!(row.tool, "spawn_entity");
        assert_eq!(row.requested_at, 4);
        assert_eq!(row.note, "one being");
        row.validate().expect("the row must be a valid row");
    }
}
