//! A pending-approval queue the host can drive: submit, list, approve, deny.
//!
//! # Why this exists next to [`crate::approval`]
//!
//! [`crate::approval::ApprovalLedger`] answers one question — *was this exact grant handed in?* —
//! and it answers it for the dispatch path, after the fact. It has no notion of a request that is
//! *waiting for a human*: nothing there can be listed, nothing can be refused, and a refusal
//! leaves no record at all.
//!
//! The host needs the other half. `docs/08-security-capabilities.md` §6 requires an approval UI
//! where the operator sees what is pending and says yes or no; a UI cannot be built on a ledger
//! whose only outcome is "granted". So this module models the request lifecycle, and it makes
//! **denial a first-class outcome** rather than the absence of a grant:
//!
//! * every request is visible while pending ([`ApprovalQueue::pending`]);
//! * approving and denying are both recorded in an append-only [`ApprovalQueue::audit`];
//! * a denial carries a reason from a closed vocabulary ([`DenialReason`]) — an operator who
//!   refuses must say why, and the reason survives in the audit trail.
//!
//! The queue is the authority on *state*; it is not the authority on *permission*. Approving a
//! request here does not by itself let a call through: the host still has to hand the resulting
//! [`Approval`] to [`AgentRuntime::grant_approval`](crate::AgentRuntime::grant_approval), which
//! is the only path that writes the ledger. Keeping the two apart is deliberate — an approval UI
//! that could write the ledger directly would be a second, unaudited way to grant permission.
//!
//! # No clock, no IO
//!
//! `agent-runtime` is `io_free` (see `docs/dependency-rules.json`): this module never reads a
//! clock. Every timestamp is a [`Tick`] the caller supplies, so a replay with the same arguments
//! produces the same queue. Expiry is judged with [`Approval::is_expired_at`], which is half-open
//! — the expiry tick itself is expired.
//!
//! # Bounded on purpose
//!
//! An unbounded queue is a memory leak a hostile agent can drive, and an unbounded audit log is
//! a disk leak a chatty one can drive. Both are capped:
//!
//! * [`MAX_PENDING`] pending requests — a submit past the cap is [`ApprovalQueueError::QueueFull`];
//! * [`MAX_NOTE_BYTES`] per request justification — a longer note is
//!   [`ApprovalQueueError::TextTooLong`];
//! * [`MAX_AUDIT`] audit entries — a submit that could not be recorded is
//!   [`ApprovalQueueError::AuditFull`], and **nothing is recorded or changed**.
//!
//! The audit cap is enforced the strict way round: a request that cannot be audited is *refused*,
//! never accepted and quietly dropped from the trail. Dropping history is the one failure mode
//! that would make the audit worthless exactly when it matters.

use core::fmt;

use world_domain::Tick;

use crate::approval::Approval;

/// How many requests may wait for a decision at the same time.
pub const MAX_PENDING: usize = 256;

/// How many bytes of justification one request may carry.
pub const MAX_NOTE_BYTES: usize = 512;

/// How many audit entries the queue keeps.
pub const MAX_AUDIT: usize = 1024;

/// Where a request is in its lifecycle.
///
/// `Expired` is a terminal state reached by the clock, not by a decision: a request whose window
/// closed before anyone acted on it can neither be approved nor denied afterwards, because
/// approving it would grant a permission that is already dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApprovalRequestState {
    /// Waiting for an operator. The only state a decision may move.
    Pending,
    /// An operator said yes.
    Approved,
    /// An operator said no, with a [`DenialReason`].
    Denied,
    /// Nobody acted before the approval's window closed.
    Expired,
}

impl ApprovalRequestState {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 4] = [Self::Pending, Self::Approved, Self::Denied, Self::Expired];

    /// The stable lowercase name used in traces and in the host's wire format.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }

    /// Whether no further decision may be applied.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

impl fmt::Display for ApprovalRequestState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// What an operator decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Decision {
    /// Let the call through. The host must then grant the approval to the runtime.
    Approve,
    /// Refuse it. A reason is mandatory — see [`ApprovalQueue::decide`].
    Deny,
}

impl Decision {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 2] = [Self::Approve, Self::Deny];

    /// The stable lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Deny => "deny",
        }
    }
}

/// Why an operator refused a request.
///
/// Closed on purpose: "it was denied" is not an explanation an operator can act on six months
/// later, and free text would not be greppable. Six reasons cover the cases the host can
/// actually distinguish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DenialReason {
    /// The operator simply declined this particular call.
    OperatorDeclined,
    /// The world's policy forbids this tool regardless of who asks.
    PolicyForbidden,
    /// The request asked for more than its scope covers (another tool, another world, longer).
    OutOfScope,
    /// The call would write in a way the operator judges too risky to allow unattended.
    RiskTooHigh,
    /// The session has spent the budget this approval would have authorised.
    BudgetSpent,
    /// The world the request names no longer exists, or never did.
    StaleWorld,
}

impl DenialReason {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::OperatorDeclined,
        Self::PolicyForbidden,
        Self::OutOfScope,
        Self::RiskTooHigh,
        Self::BudgetSpent,
        Self::StaleWorld,
    ];

    /// The stable, log-safe wire code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::OperatorDeclined => "approval_operator_declined",
            Self::PolicyForbidden => "approval_policy_forbidden",
            Self::OutOfScope => "approval_out_of_scope",
            Self::RiskTooHigh => "approval_risk_too_high",
            Self::BudgetSpent => "approval_budget_spent",
            Self::StaleWorld => "approval_stale_world",
        }
    }
}

impl fmt::Display for DenialReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

/// Why an operation on the queue was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApprovalQueueError {
    /// No request carries that id.
    NotFound,
    /// The request is not pending: it was already decided, or it expired.
    AlreadyDecided,
    /// [`MAX_PENDING`] requests are already waiting.
    QueueFull,
    /// The justification is longer than [`MAX_NOTE_BYTES`].
    TextTooLong,
    /// The approval's window had already closed when the decision was attempted. The request is
    /// now [`ApprovalRequestState::Expired`] and can never be approved.
    Expired,
    /// Recording the entry would push the audit past [`MAX_AUDIT`]. Nothing was changed.
    AuditFull,
    /// [`Decision::Deny`] was given without a [`DenialReason`].
    MissingReason,
    /// [`Decision::Approve`] was given a [`DenialReason`], which contradicts itself.
    UnexpectedReason,
}

impl ApprovalQueueError {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::NotFound,
        Self::AlreadyDecided,
        Self::QueueFull,
        Self::TextTooLong,
        Self::Expired,
        Self::AuditFull,
        Self::MissingReason,
        Self::UnexpectedReason,
    ];

    /// The stable, log-safe wire code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotFound => "approval_queue_not_found",
            Self::AlreadyDecided => "approval_queue_already_decided",
            Self::QueueFull => "approval_queue_full",
            Self::TextTooLong => "approval_queue_text_too_long",
            Self::Expired => "approval_queue_expired",
            Self::AuditFull => "approval_queue_audit_full",
            Self::MissingReason => "approval_queue_missing_reason",
            Self::UnexpectedReason => "approval_queue_unexpected_reason",
        }
    }
}

impl fmt::Display for ApprovalQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for ApprovalQueueError {}

/// One request waiting for (or already given) an operator's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    id: u64,
    approval: Approval,
    requested_at: Tick,
    note: String,
    state: ApprovalRequestState,
    decided_at: Option<Tick>,
    denial: Option<DenialReason>,
}

impl ApprovalRequest {
    /// The queue-assigned id. Stable for the request's whole life, and never reused.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The grant the operator is being asked to allow.
    #[must_use]
    pub const fn approval(&self) -> &Approval {
        &self.approval
    }

    /// When the request arrived.
    #[must_use]
    pub const fn requested_at(&self) -> Tick {
        self.requested_at
    }

    /// The requester's justification, capped at [`MAX_NOTE_BYTES`].
    #[must_use]
    pub fn note(&self) -> &str {
        &self.note
    }

    /// Where the request is in its lifecycle.
    #[must_use]
    pub const fn state(&self) -> ApprovalRequestState {
        self.state
    }

    /// When it was decided, if it has been.
    #[must_use]
    pub const fn decided_at(&self) -> Option<Tick> {
        self.decided_at
    }

    /// Why it was denied, if it was denied.
    #[must_use]
    pub const fn denial(&self) -> Option<DenialReason> {
        self.denial
    }

    /// Whether this request may still be acted on.
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        matches!(self.state, ApprovalRequestState::Pending)
    }
}

/// What kind of event an audit entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuditKind {
    /// A request arrived.
    Submitted,
    /// An operator approved it.
    Approved,
    /// An operator denied it, with a reason.
    Denied,
    /// Its window closed with nobody acting.
    Expired,
}

impl AuditKind {
    /// The stable lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }
}

/// One appended fact about the queue. Entries are never edited or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditEntry {
    id: u64,
    kind: AuditKind,
    at: Tick,
    denial: Option<DenialReason>,
}

impl AuditEntry {
    /// Which request the entry is about.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// What happened.
    #[must_use]
    pub const fn kind(&self) -> AuditKind {
        self.kind
    }

    /// When it happened.
    #[must_use]
    pub const fn at(&self) -> Tick {
        self.at
    }

    /// The denial reason, for a denial. Always `Some` for [`AuditKind::Denied`], never otherwise.
    #[must_use]
    pub const fn denial(&self) -> Option<DenialReason> {
        self.denial
    }
}

/// The queue itself: pending requests, decided requests, and the audit trail of both.
///
/// Requests are kept after they are decided so that [`get`](Self::get) can answer "what happened
/// to request 3?" long after the operator clicked. The list is therefore bounded by
/// [`MAX_AUDIT`] in the worst case rather than by [`MAX_PENDING`]; [`pending`](Self::pending) is
/// what the UI should render.
#[derive(Debug, Clone, Default)]
pub struct ApprovalQueue {
    next_id: u64,
    requests: Vec<ApprovalRequest>,
    audit: Vec<AuditEntry>,
}

impl ApprovalQueue {
    /// An empty queue: nothing pending, nothing audited.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Submit a request for an operator to decide on.
    ///
    /// Submitting an approval that is already pending is idempotent: the existing id comes back
    /// instead of a second request, so a retrying caller cannot flood the UI with duplicates.
    ///
    /// # Errors
    ///
    /// * [`ApprovalQueueError::TextTooLong`] when `note` exceeds [`MAX_NOTE_BYTES`];
    /// * [`ApprovalQueueError::QueueFull`] when [`MAX_PENDING`] requests already wait;
    /// * [`ApprovalQueueError::AuditFull`] when the entry could not be recorded. Nothing is
    ///   changed in that case — a request that cannot be audited is not accepted.
    pub fn submit(
        &mut self,
        approval: Approval,
        requested_at: Tick,
        note: &str,
    ) -> Result<u64, ApprovalQueueError> {
        if note.len() > MAX_NOTE_BYTES {
            return Err(ApprovalQueueError::TextTooLong);
        }
        if let Some(existing) = self
            .requests
            .iter()
            .find(|request| request.is_pending() && request.approval == approval)
        {
            return Ok(existing.id);
        }
        if self.pending_count() >= MAX_PENDING {
            return Err(ApprovalQueueError::QueueFull);
        }
        // Room for *this* entry is not enough: the request being accepted must still be decidable
        // later, and deciding it writes one more entry. Admitting a request whose decision could
        // never be recorded would leave it `Pending` forever — visible in the UI as actionable,
        // and every click returning `AuditFull`. So the guard reserves one slot per waiting
        // request plus one for the decision of the request being submitted now.
        if self.audit.len() + self.pending_count() + 2 > MAX_AUDIT {
            return Err(ApprovalQueueError::AuditFull);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.requests.push(ApprovalRequest {
            id,
            approval,
            requested_at,
            note: note.to_owned(),
            state: ApprovalRequestState::Pending,
            decided_at: None,
            denial: None,
        });
        self.audit.push(AuditEntry {
            id,
            kind: AuditKind::Submitted,
            at: requested_at,
            denial: None,
        });
        Ok(id)
    }

    /// Every request still waiting, oldest first.
    #[must_use]
    pub fn pending(&self) -> Vec<&ApprovalRequest> {
        self.requests
            .iter()
            .filter(|request| request.is_pending())
            .collect()
    }

    /// How many requests are waiting.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.requests.iter().filter(|r| r.is_pending()).count()
    }

    /// Look a request up by id, whatever its state.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&ApprovalRequest> {
        self.requests.iter().find(|request| request.id == id)
    }

    /// Every request ever submitted, oldest first. Bounded by [`MAX_AUDIT`].
    #[must_use]
    pub fn requests(&self) -> &[ApprovalRequest] {
        &self.requests
    }

    /// The append-only audit trail.
    #[must_use]
    pub fn audit(&self) -> &[AuditEntry] {
        &self.audit
    }

    /// How many requests have ever been submitted.
    #[must_use]
    pub fn len(&self) -> usize {
        self.requests.len()
    }

    /// Whether nothing has ever been submitted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }

    /// Approve a pending request.
    ///
    /// # Errors
    ///
    /// [`ApprovalQueueError::NotFound`] for an unknown id, [`AlreadyDecided`](ApprovalQueueError::AlreadyDecided)
    /// for a terminal request, [`Expired`](ApprovalQueueError::Expired) when the window has
    /// closed — in which case the request is marked expired and the refusal is audited.
    pub fn approve(&mut self, id: u64, at: Tick) -> Result<(), ApprovalQueueError> {
        self.decide(id, Decision::Approve, at, None)
    }

    /// Deny a pending request. The reason is mandatory and is kept in the audit trail.
    ///
    /// # Errors
    ///
    /// As [`approve`](Self::approve), plus [`ApprovalQueueError::MissingReason`] if `reason` is
    /// [`None`].
    pub fn deny(
        &mut self,
        id: u64,
        at: Tick,
        reason: DenialReason,
    ) -> Result<(), ApprovalQueueError> {
        self.decide(id, Decision::Deny, at, Some(reason))
    }

    /// Apply an operator decision.
    ///
    /// `reason` must accompany [`Decision::Deny`] and must be absent for
    /// [`Decision::Approve`]; a mismatch is refused rather than silently corrected, because
    /// guessing would put words in the operator's mouth in the audit trail.
    ///
    /// # Errors
    ///
    /// See [`approve`](Self::approve) and [`deny`](Self::deny).
    pub fn decide(
        &mut self,
        id: u64,
        decision: Decision,
        at: Tick,
        reason: Option<DenialReason>,
    ) -> Result<(), ApprovalQueueError> {
        // Precedence: the request's identity and lifecycle are checked before the shape of the
        // call. A caller who asks to deny request 9 twice should learn "already decided", not
        // "you forgot a reason" — the reason is only meaningful for a decision that could be
        // applied, and reporting the shape first would hide the fact that nothing can change.
        let position = self
            .requests
            .iter()
            .position(|request| request.id == id)
            .ok_or(ApprovalQueueError::NotFound)?;

        if self.requests[position].state.is_terminal() {
            return Err(ApprovalQueueError::AlreadyDecided);
        }

        match (decision, reason) {
            (Decision::Deny, None) => return Err(ApprovalQueueError::MissingReason),
            (Decision::Approve, Some(_)) => return Err(ApprovalQueueError::UnexpectedReason),
            _ => {}
        }

        if self.requests[position].approval.is_expired_at(at) {
            if self.audit.len() >= MAX_AUDIT {
                return Err(ApprovalQueueError::AuditFull);
            }
            self.requests[position].state = ApprovalRequestState::Expired;
            self.requests[position].decided_at = Some(at);
            self.audit.push(AuditEntry {
                id,
                kind: AuditKind::Expired,
                at,
                denial: None,
            });
            return Err(ApprovalQueueError::Expired);
        }

        if self.audit.len() >= MAX_AUDIT {
            return Err(ApprovalQueueError::AuditFull);
        }

        let (state, kind) = match decision {
            Decision::Approve => (ApprovalRequestState::Approved, AuditKind::Approved),
            Decision::Deny => (ApprovalRequestState::Denied, AuditKind::Denied),
        };
        self.requests[position].state = state;
        self.requests[position].decided_at = Some(at);
        self.requests[position].denial = reason;
        self.audit.push(AuditEntry {
            id,
            kind,
            at,
            denial: reason,
        });
        Ok(())
    }

    /// Mark every pending request whose window has closed at `at` as expired, returning how many.
    ///
    /// This is the sweep a host runs on its tick loop; without it a request nobody clicked would
    /// sit in [`pending`](Self::pending) forever and show up in the UI as still actionable.
    ///
    /// # Errors
    ///
    /// [`ApprovalQueueError::AuditFull`] when the expiries could not all be recorded. In that
    /// case **nothing is marked** — the queue is left exactly as it was rather than partially
    /// expiring without a trail.
    pub fn expire_due(&mut self, at: Tick) -> Result<usize, ApprovalQueueError> {
        let due: Vec<u64> = self
            .requests
            .iter()
            .filter(|request| request.is_pending() && request.approval.is_expired_at(at))
            .map(|request| request.id)
            .collect();
        if due.is_empty() {
            return Ok(0);
        }
        if self.audit.len() + due.len() > MAX_AUDIT {
            return Err(ApprovalQueueError::AuditFull);
        }
        for id in &due {
            if let Some(request) = self.requests.iter_mut().find(|r| r.id == *id) {
                request.state = ApprovalRequestState::Expired;
                request.decided_at = Some(at);
            }
            self.audit.push(AuditEntry {
                id: *id,
                kind: AuditKind::Expired,
                at,
                denial: None,
            });
        }
        Ok(due.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::approval::ApprovalScope;

    fn approval(granted: u64, expires: u64) -> Approval {
        Approval::new(
            "spawn_entity",
            Tick::new(granted),
            Tick::new(expires),
            ApprovalScope::OneShot,
        )
        .expect("valid window")
    }

    fn queued() -> (ApprovalQueue, u64) {
        let mut queue = ApprovalQueue::new();
        let id = queue
            .submit(approval(1, 10), Tick::new(1), "please")
            .expect("room");
        (queue, id)
    }

    #[test]
    fn a_fresh_queue_is_empty_and_has_nothing_pending() {
        let queue = ApprovalQueue::new();
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
        assert_eq!(queue.pending_count(), 0);
        assert!(queue.pending().is_empty());
        assert!(queue.audit().is_empty());
    }

    #[test]
    fn submitting_records_a_pending_request_and_an_audit_entry() {
        let (queue, id) = queued();
        assert_eq!(id, 0);
        let request = queue.get(id).expect("submitted");
        assert_eq!(request.state(), ApprovalRequestState::Pending);
        assert!(request.is_pending());
        assert_eq!(request.note(), "please");
        assert_eq!(request.requested_at(), Tick::new(1));
        assert_eq!(request.decided_at(), None);
        assert_eq!(request.denial(), None);
        assert_eq!(queue.audit().len(), 1);
        assert_eq!(queue.audit()[0].kind(), AuditKind::Submitted);
        assert_eq!(queue.pending_count(), 1);
    }

    #[test]
    fn ids_are_never_reused_even_after_a_request_is_decided() {
        let (mut queue, first) = queued();
        queue.approve(first, Tick::new(2)).expect("pending");
        let second = queue
            .submit(approval(2, 20), Tick::new(2), "again")
            .expect("room");
        assert_ne!(first, second);
        assert_eq!(second, 1);
    }

    #[test]
    fn submitting_the_same_pending_approval_twice_returns_the_same_id() {
        let (mut queue, first) = queued();
        let again = queue
            .submit(approval(1, 10), Tick::new(1), "duplicate")
            .expect("idempotent");
        assert_eq!(again, first, "a retry must not create a second request");
        assert_eq!(queue.pending_count(), 1);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.audit().len(), 1, "the retry is not a second event");
    }

    #[test]
    fn approving_moves_the_request_to_approved_and_audits_it() {
        let (mut queue, id) = queued();
        queue.approve(id, Tick::new(2)).expect("pending");
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Approved);
        assert_eq!(request.decided_at(), Some(Tick::new(2)));
        assert_eq!(request.denial(), None);
        assert!(queue.pending().is_empty());
        assert_eq!(queue.audit().len(), 2);
        assert_eq!(queue.audit()[1].kind(), AuditKind::Approved);
        assert_eq!(queue.audit()[1].denial(), None);
    }

    #[test]
    fn denying_recorded_with_a_reason_so_the_refusal_survives() {
        let (mut queue, id) = queued();
        queue
            .deny(id, Tick::new(3), DenialReason::RiskTooHigh)
            .expect("pending");
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Denied);
        assert_eq!(request.denial(), Some(DenialReason::RiskTooHigh));
        assert_eq!(request.decided_at(), Some(Tick::new(3)));
        let last = *queue.audit().last().expect("audited");
        assert_eq!(last.kind(), AuditKind::Denied);
        assert_eq!(last.denial(), Some(DenialReason::RiskTooHigh));
        assert!(queue.pending().is_empty());
    }

    #[test]
    fn a_denial_without_a_reason_is_refused_and_leaves_the_request_pending() {
        let (mut queue, id) = queued();
        let error = queue
            .decide(id, Decision::Deny, Tick::new(3), None)
            .expect_err("a denial must say why");
        assert_eq!(error, ApprovalQueueError::MissingReason);
        assert_eq!(
            queue.get(id).expect("known").state(),
            ApprovalRequestState::Pending,
            "a refused call must not move the request"
        );
        assert_eq!(queue.audit().len(), 1);
    }

    #[test]
    fn an_approval_that_carries_a_denial_reason_is_refused_as_contradictory() {
        let (mut queue, id) = queued();
        let error = queue
            .decide(
                id,
                Decision::Approve,
                Tick::new(3),
                Some(DenialReason::OperatorDeclined),
            )
            .expect_err("approval and denial cannot both be true");
        assert_eq!(error, ApprovalQueueError::UnexpectedReason);
        assert_eq!(
            queue.get(id).expect("known").state(),
            ApprovalRequestState::Pending
        );
    }

    #[test]
    fn deciding_twice_is_refused_and_the_first_decision_stands() {
        let (mut queue, id) = queued();
        queue.approve(id, Tick::new(2)).expect("pending");
        let error = queue
            .deny(id, Tick::new(3), DenialReason::OperatorDeclined)
            .expect_err("already decided");
        assert_eq!(error, ApprovalQueueError::AlreadyDecided);
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Approved);
        assert_eq!(request.decided_at(), Some(Tick::new(2)));
        assert_eq!(request.denial(), None);
        assert_eq!(queue.audit().len(), 2, "the refused denial left no trace");
    }

    #[test]
    fn an_expired_window_cannot_be_approved_and_becomes_expired() {
        let (mut queue, id) = queued();
        let error = queue
            .approve(id, Tick::new(10))
            .expect_err("the expiry tick itself is expired");
        assert_eq!(error, ApprovalQueueError::Expired);
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Expired);
        assert_eq!(request.decided_at(), Some(Tick::new(10)));
        assert_eq!(
            queue.audit().last().expect("audited").kind(),
            AuditKind::Expired
        );
        let again = queue
            .approve(id, Tick::new(11))
            .expect_err("expired is terminal");
        assert_eq!(again, ApprovalQueueError::AlreadyDecided);
    }

    #[test]
    fn the_approval_window_is_half_open_so_the_last_valid_tick_still_works() {
        let (mut queue, id) = queued();
        queue
            .approve(id, Tick::new(9))
            .expect("tick 9 < expires 10");
        assert_eq!(
            queue.get(id).expect("known").state(),
            ApprovalRequestState::Approved
        );
    }

    #[test]
    fn an_unknown_id_is_not_found() {
        let (mut queue, _id) = queued();
        assert_eq!(
            queue
                .approve(99, Tick::new(2))
                .expect_err("no such request"),
            ApprovalQueueError::NotFound
        );
        assert_eq!(
            queue
                .deny(99, Tick::new(2), DenialReason::StaleWorld)
                .expect_err("no such request"),
            ApprovalQueueError::NotFound
        );
    }

    #[test]
    fn an_over_long_note_is_refused() {
        let mut queue = ApprovalQueue::new();
        let note = "x".repeat(MAX_NOTE_BYTES + 1);
        let error = queue
            .submit(approval(1, 10), Tick::new(1), &note)
            .expect_err("too long");
        assert_eq!(error, ApprovalQueueError::TextTooLong);
        assert!(queue.is_empty());
        let exact = "x".repeat(MAX_NOTE_BYTES);
        queue
            .submit(approval(1, 10), Tick::new(1), &exact)
            .expect("the cap itself is allowed");
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn the_pending_queue_is_capped() {
        let mut queue = ApprovalQueue::new();
        for index in 0..MAX_PENDING {
            let granted = u64::try_from(index).expect("small");
            queue
                .submit(approval(granted, granted + 100), Tick::new(granted), "")
                .expect("room");
        }
        assert_eq!(queue.pending_count(), MAX_PENDING);
        let error = queue
            .submit(approval(9_000, 9_100), Tick::new(9_000), "")
            .expect_err("full");
        assert_eq!(error, ApprovalQueueError::QueueFull);
        assert_eq!(
            queue.pending_count(),
            MAX_PENDING,
            "the refusal added nothing"
        );
    }

    #[test]
    fn a_decided_request_frees_a_pending_slot() {
        let mut queue = ApprovalQueue::new();
        for index in 0..MAX_PENDING {
            let granted = u64::try_from(index).expect("small");
            queue
                .submit(approval(granted, granted + 100), Tick::new(granted), "")
                .expect("room");
        }
        queue.approve(0, Tick::new(0)).expect("pending");
        assert_eq!(queue.pending_count(), MAX_PENDING - 1);
        queue
            .submit(approval(9_000, 9_100), Tick::new(1), "")
            .expect("a decided request frees its slot");
    }

    #[test]
    fn the_audit_cap_refuses_rather_than_dropping_history() {
        let mut queue = ApprovalQueue::new();
        // Fill the audit to one short of the cap by submitting and deciding in pairs.
        for index in 0..(MAX_AUDIT / 2) {
            let granted = u64::try_from(index).expect("small");
            let id = queue
                .submit(approval(granted, granted + 100_000), Tick::new(granted), "")
                .expect("room");
            queue.approve(id, Tick::new(granted)).expect("pending");
        }
        assert_eq!(queue.audit().len(), MAX_AUDIT);
        assert_eq!(queue.len(), MAX_AUDIT / 2, "no request was dropped");
        let error = queue
            .submit(approval(9_000, 9_100), Tick::new(9_000), "")
            .expect_err("the audit cannot grow");
        assert_eq!(error, ApprovalQueueError::AuditFull);
        assert_eq!(queue.audit().len(), MAX_AUDIT, "history is untouched");
        assert_eq!(queue.len(), MAX_AUDIT / 2);
    }

    /// The reason `submit` reserves room for a decision, not just for itself.
    ///
    /// If it admitted a request whose decision could never be audited, that request would sit in
    /// `pending()` forever: the UI would keep offering it, and every click would return
    /// `AuditFull`. A request nobody can ever decide is worse than a refused submission, so the
    /// queue refuses to create one.
    #[test]
    fn a_request_that_is_admitted_can_always_be_decided() {
        let mut queue = ApprovalQueue::new();
        // Leave exactly the room the guard reserves: one submission plus one decision.
        let rounds = (MAX_AUDIT - 2) / 2;
        for index in 0..rounds {
            let granted = u64::try_from(index).expect("small");
            let id = queue
                .submit(approval(granted, granted + 100_000), Tick::new(granted), "")
                .expect("room");
            queue.approve(id, Tick::new(granted)).expect("pending");
        }
        assert_eq!(queue.audit().len(), rounds * 2);

        let last = queue
            .submit(approval(9_000, 9_100), Tick::new(9_000), "")
            .expect("the guard keeps room for exactly this pair");
        assert_eq!(
            queue.submit(approval(9_200, 9_300), Tick::new(9_200), ""),
            Err(ApprovalQueueError::AuditFull),
            "a second pending request would push its own decision out of the log"
        );
        queue
            .approve(last, Tick::new(9_050))
            .expect("an admitted request is always decidable");
        assert_eq!(queue.audit().len(), MAX_AUDIT, "the log is now full");
        assert_eq!(queue.pending_count(), 0, "nothing is left stranded");
    }

    #[test]
    fn expire_due_sweeps_only_the_pending_requests_whose_window_closed() {
        let mut queue = ApprovalQueue::new();
        let short = queue
            .submit(approval(1, 5), Tick::new(1), "short")
            .expect("room");
        let long = queue
            .submit(approval(1, 50), Tick::new(1), "long")
            .expect("room");
        assert_eq!(queue.expire_due(Tick::new(5)).expect("room"), 1);
        assert_eq!(
            queue.get(short).expect("known").state(),
            ApprovalRequestState::Expired
        );
        assert_eq!(
            queue.get(long).expect("known").state(),
            ApprovalRequestState::Pending
        );
        assert_eq!(queue.pending_count(), 1);
        assert_eq!(queue.expire_due(Tick::new(6)).expect("room"), 0);
    }

    #[test]
    fn expire_due_never_touches_a_decided_request() {
        let (mut queue, id) = queued();
        queue
            .deny(id, Tick::new(2), DenialReason::PolicyForbidden)
            .expect("pending");
        assert_eq!(queue.expire_due(Tick::new(50)).expect("room"), 0);
        let request = queue.get(id).expect("known");
        assert_eq!(request.state(), ApprovalRequestState::Denied);
        assert_eq!(request.denial(), Some(DenialReason::PolicyForbidden));
    }

    #[test]
    fn every_denial_reason_has_a_distinct_non_empty_code() {
        let mut seen: Vec<&'static str> = DenialReason::ALL.iter().map(|r| r.code()).collect();
        assert_eq!(seen.len(), 6);
        seen.sort_unstable();
        let before = seen.len();
        seen.dedup();
        assert_eq!(seen.len(), before, "two reasons share a wire code");
        assert!(seen.iter().all(|code| !code.is_empty()));
    }

    #[test]
    fn every_queue_error_has_a_distinct_non_empty_code() {
        let mut seen: Vec<&'static str> =
            ApprovalQueueError::ALL.iter().map(|e| e.code()).collect();
        assert_eq!(seen.len(), 8);
        seen.sort_unstable();
        let before = seen.len();
        seen.dedup();
        assert_eq!(seen.len(), before, "two errors share a wire code");
        assert!(seen.iter().all(|code| !code.is_empty()));
    }

    #[test]
    fn every_request_state_is_reachable_and_only_pending_is_not_terminal() {
        let (mut queue, approved) = queued();
        queue.approve(approved, Tick::new(2)).expect("pending");
        let denied = queue
            .submit(approval(2, 20), Tick::new(2), "")
            .expect("room");
        queue
            .deny(denied, Tick::new(3), DenialReason::OperatorDeclined)
            .expect("pending");
        let expired = queue
            .submit(approval(3, 30), Tick::new(3), "")
            .expect("room");
        let still_pending = queue
            .submit(approval(4, 400), Tick::new(4), "")
            .expect("room");
        queue.expire_due(Tick::new(30)).expect("room");
        let states: Vec<ApprovalRequestState> = [approved, denied, expired, still_pending]
            .iter()
            .map(|id| queue.get(*id).expect("known").state())
            .collect();
        assert_eq!(
            states,
            vec![
                ApprovalRequestState::Approved,
                ApprovalRequestState::Denied,
                ApprovalRequestState::Expired,
                ApprovalRequestState::Pending,
            ]
        );
        assert!(!ApprovalRequestState::Pending.is_terminal());
        for state in ApprovalRequestState::ALL {
            if state != ApprovalRequestState::Pending {
                assert!(state.is_terminal(), "{state} must be terminal");
            }
        }
    }
}
