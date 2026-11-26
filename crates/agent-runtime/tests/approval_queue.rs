//! Host-facing contract tests for [`agent_runtime::approval_queue`].
//!
//! Every test drives the public API only — nothing reaches into private state. The point is that
//! a host (an IPC layer, a future `app-api` command, the approval panel) can submit requests, see
//! refusals, decide, and read back an audit that never rewrites itself.
//!
//! Times are [`Tick`]s the caller supplies: `agent-runtime` is `io_free`, so the queue has no
//! clock and these tests never sleep or read one.

use agent_runtime::Approval;
use agent_runtime::approval::ApprovalScope;
use agent_runtime::approval_queue::{
    ApprovalQueue, ApprovalQueueError, ApprovalRequestState, AuditKind, Decision, DenialReason,
    MAX_AUDIT, MAX_NOTE_BYTES, MAX_PENDING,
};
use world_domain::Tick;

/// An approval valid on `[granted, expires)`.
fn approval(granted: u64, expires: u64) -> Approval {
    Approval::new(
        "spawn_entity",
        Tick::new(granted),
        Tick::new(expires),
        ApprovalScope::OneShot,
    )
    .expect("non-empty window")
}

/// An approval valid on `[0, 1_000_000)`, i.e. not expired at the instants these tests use.
fn long_approval() -> Approval {
    approval(0, 1_000_000)
}

#[test]
fn a_new_queue_is_empty_and_has_no_audit() {
    let queue = ApprovalQueue::new();
    assert!(queue.is_empty());
    assert_eq!(queue.len(), 0);
    assert_eq!(queue.pending_count(), 0);
    assert!(queue.pending().is_empty());
    assert!(queue.audit().is_empty());
    assert!(queue.requests().is_empty());
    assert!(queue.get(0).is_none());
}

#[test]
fn submitting_records_a_pending_request_and_a_submission_entry() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(7), "why")
        .expect("room");

    let request = queue.get(id).expect("submitted");
    assert_eq!(request.id(), id);
    assert_eq!(request.state(), ApprovalRequestState::Pending);
    assert!(request.is_pending());
    assert_eq!(request.note(), "why");
    assert_eq!(request.requested_at(), Tick::new(7));
    assert_eq!(request.decided_at(), None);
    assert_eq!(request.denial(), None);
    assert_eq!(request.approval().tool, "spawn_entity");

    assert_eq!(queue.audit().len(), 1);
    assert_eq!(queue.audit()[0].kind(), AuditKind::Submitted);
    assert_eq!(queue.audit()[0].id(), id);
    assert_eq!(queue.audit()[0].at(), Tick::new(7));
    assert_eq!(queue.audit()[0].denial(), None);
    assert_eq!(queue.pending_count(), 1);
}

#[test]
fn the_queue_reaches_all_four_states() {
    let mut queue = ApprovalQueue::new();
    let pending = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    let approved = queue
        .submit(approval(2, 2_000), Tick::new(1), "")
        .expect("room");
    let denied = queue
        .submit(approval(3, 3_000), Tick::new(1), "")
        .expect("room");
    let expired = queue
        .submit(approval(4, 5), Tick::new(1), "")
        .expect("room");

    queue.approve(approved, Tick::new(2)).expect("pending");
    queue
        .deny(denied, Tick::new(2), DenialReason::RiskTooHigh)
        .expect("pending");
    queue.expire_due(Tick::new(5)).expect("room");

    let observed: Vec<ApprovalRequestState> = [pending, approved, denied, expired]
        .iter()
        .map(|id| queue.get(*id).expect("tracked").state())
        .collect();
    assert_eq!(
        observed,
        vec![
            ApprovalRequestState::Pending,
            ApprovalRequestState::Approved,
            ApprovalRequestState::Denied,
            ApprovalRequestState::Expired,
        ]
    );
    for state in ApprovalRequestState::ALL {
        assert!(observed.contains(&state), "state {state} must be reachable");
    }
}

#[test]
fn deciding_removes_a_request_from_the_pending_list() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    assert_eq!(queue.pending().len(), 1);
    queue.approve(id, Tick::new(2)).expect("pending");
    assert!(queue.pending().is_empty(), "decided is not pending");
    assert_eq!(queue.pending_count(), 0);
    assert!(queue.get(id).is_some(), "but history keeps it");
}

#[test]
fn a_denial_is_a_recorded_outcome_not_an_absence() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    queue
        .deny(id, Tick::new(2), DenialReason::RiskTooHigh)
        .expect("pending");

    let request = queue.get(id).expect("a denied request is still stored");
    assert_eq!(request.state(), ApprovalRequestState::Denied);
    assert_eq!(request.decided_at(), Some(Tick::new(2)));
    assert_eq!(request.denial(), Some(DenialReason::RiskTooHigh));

    assert_eq!(queue.audit().len(), 2, "submission + decision");
    let last = *queue.audit().last().expect("decision entry");
    assert_eq!(last.kind(), AuditKind::Denied);
    assert_eq!(last.denial(), Some(DenialReason::RiskTooHigh));
    assert_eq!(last.at(), Tick::new(2));
}

#[test]
fn a_denial_cannot_be_laundered_into_an_approval() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    queue
        .deny(id, Tick::new(2), DenialReason::PolicyForbidden)
        .expect("pending");
    assert_eq!(
        queue.approve(id, Tick::new(3)),
        Err(ApprovalQueueError::AlreadyDecided)
    );
    let request = queue.get(id).expect("tracked");
    assert_eq!(
        request.state(),
        ApprovalRequestState::Denied,
        "a refusal must never become a grant"
    );
    assert_eq!(request.denial(), Some(DenialReason::PolicyForbidden));
    assert_eq!(request.decided_at(), Some(Tick::new(2)));
    assert_eq!(queue.audit().len(), 2, "the refused retry is not audited");
}

#[test]
fn a_denial_without_a_reason_is_refused_and_changes_nothing() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    assert_eq!(
        queue.decide(id, Decision::Deny, Tick::new(2), None),
        Err(ApprovalQueueError::MissingReason),
        "a refusal must say why"
    );
    assert_eq!(
        queue.get(id).expect("tracked").state(),
        ApprovalRequestState::Pending,
        "a refused call must not move the request"
    );
    assert_eq!(queue.audit().len(), 1);
}

#[test]
fn an_approval_that_carries_a_denial_reason_is_refused_as_contradictory() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    assert_eq!(
        queue.decide(
            id,
            Decision::Approve,
            Tick::new(2),
            Some(DenialReason::OperatorDeclined)
        ),
        Err(ApprovalQueueError::UnexpectedReason),
        "approval and denial cannot both be true"
    );
    assert_eq!(
        queue.get(id).expect("tracked").state(),
        ApprovalRequestState::Pending
    );
    assert_eq!(queue.audit().len(), 1);
}

#[test]
fn deciding_twice_in_the_same_direction_is_still_refused() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(long_approval(), Tick::new(1), "")
        .expect("room");
    queue.approve(id, Tick::new(2)).expect("pending");
    assert_eq!(
        queue.approve(id, Tick::new(9)),
        Err(ApprovalQueueError::AlreadyDecided)
    );
    assert_eq!(
        queue.get(id).expect("tracked").decided_at(),
        Some(Tick::new(2)),
        "the first decision stands"
    );
    assert_eq!(queue.audit().len(), 2, "the refused retry is not audited");
}

#[test]
fn an_unknown_id_is_not_found() {
    let mut queue = ApprovalQueue::new();
    assert_eq!(
        queue.approve(42, Tick::new(1)),
        Err(ApprovalQueueError::NotFound)
    );
    assert_eq!(
        queue.deny(42, Tick::new(1), DenialReason::StaleWorld),
        Err(ApprovalQueueError::NotFound)
    );
    assert!(queue.audit().is_empty());
}

#[test]
fn an_expired_request_cannot_be_approved_and_becomes_expired() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(approval(0, 10), Tick::new(1), "")
        .expect("room");
    assert_eq!(
        queue.approve(id, Tick::new(10)),
        Err(ApprovalQueueError::Expired),
        "the expiry tick itself is expired"
    );
    let request = queue.get(id).expect("tracked");
    assert_eq!(request.state(), ApprovalRequestState::Expired);
    assert_eq!(request.decided_at(), Some(Tick::new(10)));
    assert_eq!(
        queue.audit().last().expect("entry").kind(),
        AuditKind::Expired
    );
    assert!(
        queue.pending().is_empty(),
        "an expired request must not look pending"
    );
    assert_eq!(
        queue.approve(id, Tick::new(11)),
        Err(ApprovalQueueError::AlreadyDecided),
        "expiry is terminal"
    );
}

#[test]
fn an_approval_inside_the_window_is_approved() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(approval(0, 10), Tick::new(1), "")
        .expect("room");
    queue.approve(id, Tick::new(9)).expect("9 < 10 is inside");
    assert_eq!(
        queue.get(id).expect("tracked").state(),
        ApprovalRequestState::Approved
    );
}

#[test]
fn the_pending_queue_is_bounded_at_exactly_the_limit() {
    let mut queue = ApprovalQueue::new();
    for index in 0..MAX_PENDING {
        let granted = u64::try_from(index).expect("small");
        queue
            .submit(approval(granted, granted + 100_000), Tick::new(granted), "")
            .expect("within the bound");
    }
    assert_eq!(queue.pending_count(), MAX_PENDING);
    assert_eq!(
        queue.submit(approval(900_000, 901_000), Tick::new(0), ""),
        Err(ApprovalQueueError::QueueFull)
    );
    assert_eq!(queue.pending_count(), MAX_PENDING, "no partial insert");
    assert_eq!(
        queue.audit().len(),
        MAX_PENDING,
        "the refused submission is not audited"
    );
}

#[test]
fn a_full_pending_queue_accepts_again_after_a_decision() {
    let mut queue = ApprovalQueue::new();
    let mut last = 0;
    for index in 0..MAX_PENDING {
        let granted = u64::try_from(index).expect("small");
        last = queue
            .submit(approval(granted, granted + 100_000), Tick::new(granted), "")
            .expect("within the bound");
    }
    assert_eq!(
        queue.submit(approval(900_000, 901_000), Tick::new(0), ""),
        Err(ApprovalQueueError::QueueFull)
    );
    queue
        .deny(last, Tick::new(1), DenialReason::OperatorDeclined)
        .expect("deny");
    queue
        .submit(approval(900_000, 901_000), Tick::new(1), "")
        .expect("a freed slot is usable again");
    assert_eq!(queue.pending_count(), MAX_PENDING);
}

#[test]
fn a_note_at_the_limit_is_accepted_and_one_byte_over_is_refused() {
    let mut queue = ApprovalQueue::new();
    let at_limit = "n".repeat(MAX_NOTE_BYTES);
    let id = queue
        .submit(long_approval(), Tick::new(1), &at_limit)
        .expect("exactly the limit is allowed");
    assert_eq!(queue.get(id).expect("tracked").note().len(), MAX_NOTE_BYTES);

    let over = "n".repeat(MAX_NOTE_BYTES + 1);
    assert_eq!(
        queue.submit(long_approval(), Tick::new(1), &over),
        Err(ApprovalQueueError::TextTooLong)
    );
    assert_eq!(queue.len(), 1, "the refused submission added nothing");
}

#[test]
fn submitting_the_same_pending_approval_twice_returns_the_same_id() {
    let mut queue = ApprovalQueue::new();
    let first = queue
        .submit(long_approval(), Tick::new(1), "a")
        .expect("room");
    let again = queue
        .submit(long_approval(), Tick::new(2), "b")
        .expect("idempotent");
    assert_eq!(again, first, "a retry must not create a second request");
    assert_eq!(queue.pending_count(), 1);
    assert_eq!(queue.len(), 1);
    assert_eq!(queue.audit().len(), 1, "the retry is not a second event");
}

#[test]
fn the_audit_is_append_only_and_ordered() {
    let mut queue = ApprovalQueue::new();
    let first = queue
        .submit(long_approval(), Tick::new(10), "")
        .expect("room");
    let second = queue
        .submit(approval(0, 2_000_000), Tick::new(11), "")
        .expect("room");
    queue.approve(first, Tick::new(12)).expect("approve");
    queue
        .deny(second, Tick::new(13), DenialReason::OperatorDeclined)
        .expect("deny");

    let audit = queue.audit();
    assert_eq!(audit.len(), 4, "two submissions, two decisions");
    let kinds: Vec<AuditKind> = audit.iter().map(|entry| entry.kind()).collect();
    assert_eq!(
        kinds,
        vec![
            AuditKind::Submitted,
            AuditKind::Submitted,
            AuditKind::Approved,
            AuditKind::Denied,
        ]
    );
    let instants: Vec<Tick> = audit.iter().map(|entry| entry.at()).collect();
    assert_eq!(
        instants,
        vec![Tick::new(10), Tick::new(11), Tick::new(12), Tick::new(13)]
    );

    // The prefix is untouched by later activity: a copy taken now still matches after more work.
    let snapshot: Vec<_> = audit.to_vec();
    queue
        .submit(approval(0, 3_000_000), Tick::new(14), "")
        .expect("room");
    assert_eq!(&queue.audit()[..snapshot.len()], &snapshot[..]);
}

#[test]
fn a_full_audit_refuses_new_work_instead_of_dropping_history() {
    let mut queue = ApprovalQueue::new();
    // Each request costs two audit records (submit + decide), so this fills the log exactly.
    let rounds = MAX_AUDIT / 2;
    for tick in 0..rounds {
        let instant = Tick::new(tick as u64);
        let id = queue.submit(long_approval(), instant, "").expect("submit");
        queue.approve(id, instant).expect("decide");
    }
    assert_eq!(queue.audit().len(), MAX_AUDIT);
    let head = queue.audit()[0];
    let tail = *queue.audit().last().expect("tail");

    assert_eq!(
        queue.submit(long_approval(), Tick::new(0), ""),
        Err(ApprovalQueueError::AuditFull),
        "a full audit refuses new submissions"
    );
    assert_eq!(
        queue.audit().len(),
        MAX_AUDIT,
        "nothing was evicted to make room"
    );
    assert_eq!(queue.audit()[0], head, "the oldest record survives");
    assert_eq!(*queue.audit().last().expect("tail"), tail, "the tail too");
    assert_eq!(
        queue.len(),
        rounds,
        "every accepted request is still stored"
    );
}

#[test]
fn expire_due_sweeps_only_the_pending_requests_whose_window_closed() {
    let mut queue = ApprovalQueue::new();
    let short = queue
        .submit(approval(1, 5), Tick::new(1), "")
        .expect("room");
    let long = queue
        .submit(approval(1, 500), Tick::new(1), "")
        .expect("room");
    assert_eq!(queue.expire_due(Tick::new(5)).expect("room"), 1);
    assert_eq!(
        queue.get(short).expect("tracked").state(),
        ApprovalRequestState::Expired
    );
    assert_eq!(
        queue.get(long).expect("tracked").state(),
        ApprovalRequestState::Pending,
        "a window that is still open is untouched"
    );
    assert_eq!(queue.expire_due(Tick::new(6)).expect("room"), 0);
}

#[test]
fn expire_due_never_touches_a_decided_request() {
    let mut queue = ApprovalQueue::new();
    let id = queue
        .submit(approval(1, 5), Tick::new(1), "")
        .expect("room");
    queue
        .deny(id, Tick::new(2), DenialReason::PolicyForbidden)
        .expect("deny");
    assert_eq!(queue.expire_due(Tick::new(500)).expect("room"), 0);
    let request = queue.get(id).expect("tracked");
    assert_eq!(request.state(), ApprovalRequestState::Denied);
    assert_eq!(request.denial(), Some(DenialReason::PolicyForbidden));
}

#[test]
fn every_error_variant_is_reachable_and_has_a_unique_code() {
    assert_eq!(ApprovalQueueError::ALL.len(), 8);
    for error in ApprovalQueueError::ALL {
        assert!(!error.code().is_empty(), "{error} needs a code");
        assert!(
            error
                .code()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_'),
            "{error} code must be a stable snake_case token"
        );
    }
    for pair in ApprovalQueueError::ALL.windows(2) {
        assert_ne!(pair[0].code(), pair[1].code());
        assert_ne!(pair[0], pair[1]);
    }

    // Each variant is actually produced by some call, so none is decorative.
    let mut reached: Vec<ApprovalQueueError> = Vec::new();
    let mut queue = ApprovalQueue::new();
    reached.push(
        queue
            .approve(1, Tick::new(0))
            .expect_err("unknown id is not found"),
    );
    let id = queue
        .submit(long_approval(), Tick::new(0), "")
        .expect("room");
    queue.approve(id, Tick::new(1)).expect("approve once");
    reached.push(
        queue
            .approve(id, Tick::new(2))
            .expect_err("already decided"),
    );
    // Lifecycle is checked before the shape of the call: a terminal request reports
    // `AlreadyDecided` even when the call is also malformed.
    assert_eq!(
        queue.decide(id, Decision::Deny, Tick::new(2), None),
        Err(ApprovalQueueError::AlreadyDecided)
    );
    let over = "n".repeat(MAX_NOTE_BYTES + 1);
    reached.push(
        queue
            .submit(long_approval(), Tick::new(0), &over)
            .expect_err("note too long"),
    );
    let lapsed = queue
        .submit(approval(0, 3), Tick::new(0), "")
        .expect("room");
    reached.push(
        queue
            .approve(lapsed, Tick::new(3))
            .expect_err("window lapsed"),
    );

    let mut full = ApprovalQueue::new();
    for index in 0..MAX_PENDING {
        let granted = u64::try_from(index).expect("small");
        full.submit(approval(granted, granted + 100_000), Tick::new(0), "")
            .expect("room");
    }
    reached.push(
        full.submit(approval(900_000, 901_000), Tick::new(0), "")
            .expect_err("pending queue full"),
    );

    let mut fresh = ApprovalQueue::new();
    let open = fresh
        .submit(long_approval(), Tick::new(0), "")
        .expect("room");
    reached.push(
        fresh
            .decide(open, Decision::Deny, Tick::new(1), None)
            .expect_err("a denial needs a reason"),
    );
    reached.push(
        fresh
            .decide(
                open,
                Decision::Approve,
                Tick::new(1),
                Some(DenialReason::OperatorDeclined),
            )
            .expect_err("an approval must not carry a denial reason"),
    );

    let mut audited = ApprovalQueue::new();
    for tick in 0..(MAX_AUDIT / 2) {
        let instant = Tick::new(tick as u64);
        let id = audited.submit(long_approval(), instant, "").expect("room");
        audited.approve(id, instant).expect("decide");
    }
    reached.push(
        audited
            .submit(long_approval(), Tick::new(0), "")
            .expect_err("audit full"),
    );

    let mut reached_codes: Vec<&'static str> = reached.iter().map(|error| error.code()).collect();
    reached_codes.sort_unstable();
    let mut all_codes: Vec<&'static str> = ApprovalQueueError::ALL
        .iter()
        .map(|error| error.code())
        .collect();
    all_codes.sort_unstable();
    assert_eq!(reached_codes, all_codes, "every variant must be reachable");
}

#[test]
fn the_denial_reason_set_is_closed_complete_and_unique() {
    assert_eq!(DenialReason::ALL.len(), 6);
    for reason in DenialReason::ALL {
        assert!(!reason.code().is_empty(), "{reason} needs a code");
        assert!(
            reason
                .code()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_'),
            "{reason} code must be a stable snake_case token"
        );
    }
    for pair in DenialReason::ALL.windows(2) {
        assert_ne!(pair[0].code(), pair[1].code());
        assert_ne!(pair[0], pair[1]);
    }
    // Every reason reaches a decision without panic and is stored verbatim.
    for reason in DenialReason::ALL {
        let mut queue = ApprovalQueue::new();
        let id = queue
            .submit(long_approval(), Tick::new(0), "")
            .expect("room");
        queue
            .deny(id, Tick::new(1), reason)
            .expect("deny with every reason");
        assert_eq!(queue.get(id).expect("tracked").denial(), Some(reason));
        assert_eq!(queue.audit().last().expect("entry").denial(), Some(reason));
    }
}

#[test]
fn the_request_state_set_is_closed_and_complete() {
    assert_eq!(ApprovalRequestState::ALL.len(), 4);
    for state in ApprovalRequestState::ALL {
        assert!(!state.as_str().is_empty());
        assert_eq!(state.is_terminal(), state != ApprovalRequestState::Pending);
    }
    for pair in ApprovalRequestState::ALL.windows(2) {
        assert_ne!(pair[0].as_str(), pair[1].as_str());
    }
    for decision in Decision::ALL {
        assert!(!decision.as_str().is_empty());
    }
    for kind in [
        AuditKind::Submitted,
        AuditKind::Approved,
        AuditKind::Denied,
        AuditKind::Expired,
    ] {
        assert!(!kind.as_str().is_empty());
    }
}

#[test]
fn ids_are_unique_and_strictly_increasing() {
    let mut queue = ApprovalQueue::new();
    let ids: Vec<u64> = (0..8)
        .map(|index| {
            let granted = u64::try_from(index).expect("small");
            queue
                .submit(approval(granted, granted + 100_000), Tick::new(0), "")
                .expect("room")
        })
        .collect();
    for pair in ids.windows(2) {
        assert!(pair[0] < pair[1], "ids must strictly increase");
    }
    // A decided request's id is never handed out again.
    let first = ids[0];
    queue.approve(first, Tick::new(1)).expect("approve");
    let next = queue
        .submit(approval(900_000, 901_000), Tick::new(1), "")
        .expect("room");
    assert!(next > *ids.last().expect("non-empty"));
}

#[test]
fn the_queue_is_deterministic_for_the_same_call_sequence() {
    let drive = || {
        let mut queue = ApprovalQueue::new();
        let a = queue
            .submit(approval(0, 100), Tick::new(7), "")
            .expect("room");
        // A distinct window, so this is a new request rather than an idempotent repeat.
        let b = queue
            .submit(approval(101, 150), Tick::new(8), "")
            .expect("room");
        queue
            .deny(a, Tick::new(9), DenialReason::OutOfScope)
            .expect("deny");
        queue.expire_due(Tick::new(200)).expect("room");
        assert_eq!(
            queue.get(b).expect("tracked").state(),
            ApprovalRequestState::Expired
        );
        let audit: Vec<(u64, &'static str, Tick, Option<DenialReason>)> = queue
            .audit()
            .iter()
            .map(|entry| {
                (
                    entry.id(),
                    entry.kind().as_str(),
                    entry.at(),
                    entry.denial(),
                )
            })
            .collect();
        (queue.pending_count(), queue.len(), audit)
    };
    assert_eq!(
        drive(),
        drive(),
        "no clock, no randomness: same input, same state"
    );
}
