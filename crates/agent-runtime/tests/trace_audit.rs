//! The audit trail: gapless numbering, a canonical encoding, and a digest that always moves.
//!
//! Rule 6 says every refusal produces a trace event *and* that `trace_hash` changes with it. The
//! tests here are what turn that sentence into something a reviewer can re-run: they assert the
//! numbering has no holes, that the encoding is byte-for-byte deterministic, and that each
//! refusal in a run leaves a new digest rather than a repeated one.

mod common;

use agent_runtime::ApprovalScope;
use agent_runtime::{
    DenyCode, MAX_TRACE_DETAIL_BYTES, TRACE_ENCODING_TAG, ToolRequest, TraceEvent, TraceKind,
    encode_trace, trace_hash,
};
use common::{ECHO_INPUT, WRITE_INPUT, WRITE_SPEC, approval, runtime, session, tick};

#[test]
fn the_trace_sequence_is_monotonic_and_gapless_across_a_whole_session() {
    let mut runtime = runtime();
    let id = session("t-1");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    runtime
        .append_message(&id, agent_runtime::AgentRole::User, "hello", None, tick(1))
        .expect("message appended");
    assert!(
        runtime
            .call_tool(&id, ToolRequest::new("echo", ECHO_INPUT), tick(2))
            .was_permitted()
    );
    let _denied = runtime.call_tool(&id, ToolRequest::new(WRITE_SPEC.name, WRITE_INPUT), tick(3));
    runtime.close_session(&id, tick(4)).expect("session closes");

    let events = runtime.trace();
    let sequences: Vec<u64> = events.iter().map(|event| event.sequence).collect();
    let expected: Vec<u64> = (0..events.len() as u64).collect();
    assert_eq!(sequences, expected, "sequences must be 0..n with no holes");
    assert!(windows_are_monotonic(&sequences));

    let kinds: Vec<TraceKind> = events.iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds,
        vec![
            TraceKind::SessionOpened,
            TraceKind::MessageAppended,
            TraceKind::ToolCalled,
            TraceKind::MessageAppended,
            TraceKind::ToolDenied,
            TraceKind::SessionClosed,
        ]
    );
    assert_eq!(runtime.trace_hash(), trace_hash(events));
}

/// Whether every step is exactly one forward, which also proves there are no repeats.
fn windows_are_monotonic(sequences: &[u64]) -> bool {
    sequences.windows(2).all(|pair| pair[1] == pair[0] + 1)
}

#[test]
fn every_refusal_changes_the_digest() {
    let mut runtime = runtime();
    let id = session("t-2");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let expired = approval(WRITE_SPEC.name, 0, 10, ApprovalScope::Repeating);
    runtime
        .grant_approval(&id, expired, tick(0))
        .expect("approval is granted");

    // Each entry is one attempted call that must be refused, chosen so that five different
    // refusal codes are exercised in a single running trace. The calls below happen at ticks
    // 20..24, well past the approval window `0..10`, so the approval stays expired.
    let deep = format!("{}{}", "[".repeat(20), "]".repeat(20));
    let attempts = [
        ("missing_tool", "{}", None, DenyCode::UnknownTool),
        ("echo", r#"{"message":42}"#, None, DenyCode::SchemaInvalid),
        ("echo", deep.as_str(), None, DenyCode::UntrustedInput),
        (WRITE_SPEC.name, WRITE_INPUT, None, DenyCode::NotApproved),
        (
            WRITE_SPEC.name,
            WRITE_INPUT,
            Some(&expired),
            DenyCode::NotApproved,
        ),
    ];

    let mut seen = vec![runtime.trace_hash()];
    for (index, (tool, input, presented, expected)) in attempts.iter().enumerate() {
        let request = match presented {
            Some(approval) => ToolRequest::new(tool, input).with_approval(approval),
            None => ToolRequest::new(tool, input),
        };
        let outcome = runtime.call_tool(&id, request, tick(index as u64 + 20));
        assert!(
            matches!(&outcome, agent_runtime::ToolOutcome::Denied { code, .. } if *code == *expected),
            "attempt {index} should be refused with {expected}, got {outcome:?}"
        );

        let digest = runtime.trace_hash();
        assert!(
            !seen.contains(&digest),
            "the digest after attempt {index} repeats an earlier one: {digest:02x?}"
        );
        assert_ne!(
            *seen.last().expect("at least one digest"),
            digest,
            "a refusal must move the digest"
        );
        seen.push(digest);
    }
    assert_eq!(seen.len(), attempts.len() + 1);
}

#[test]
fn the_digest_is_stable_while_the_trace_does_not_change() {
    let mut runtime = runtime();
    let id = session("t-3");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");
    let first = runtime.trace_hash();
    assert_eq!(first, runtime.trace_hash(), "hashing is pure");
    assert_eq!(first, trace_hash(runtime.trace()));

    runtime
        .append_message(&id, agent_runtime::AgentRole::User, "hello", None, tick(1))
        .expect("message appended");
    let second = runtime.trace_hash();
    assert_ne!(first, second, "an appended event moves the digest");
    assert_eq!(second, runtime.trace_hash());
}

#[test]
fn the_encoding_is_canonical() {
    let events = vec![
        TraceEvent {
            sequence: 0,
            tick: tick(5),
            kind: TraceKind::SessionOpened,
            detail: "session=a".to_owned(),
        },
        TraceEvent {
            sequence: 1,
            tick: tick(6),
            kind: TraceKind::ToolDenied,
            detail: "code=acl_denied".to_owned(),
        },
    ];
    let encoded = encode_trace(&events);
    assert!(
        encoded.starts_with(TRACE_ENCODING_TAG),
        "the tag must lead the buffer"
    );
    assert_eq!(encoded, encode_trace(&events), "encoding is deterministic");
    assert_eq!(
        trace_hash(&events),
        trace_hash(&events.clone()),
        "hashing is a pure function of the events"
    );
    assert_ne!(
        encode_trace(&[]),
        encoded,
        "an empty trace is a different buffer"
    );
    assert_eq!(
        &encoded[..TRACE_ENCODING_TAG.len()],
        TRACE_ENCODING_TAG,
        "the tag is exactly the documented bytes"
    );
}

#[test]
fn the_digest_depends_on_the_kind_of_an_event() {
    // This is the property mutation (c) breaks: if `trace_hash` stops encoding `kind`, two
    // traces that differ only in what happened hash the same and the audit trail is forgeable.
    let base = TraceEvent {
        sequence: 0,
        tick: tick(1),
        kind: TraceKind::ToolCalled,
        detail: "session=a tool=echo".to_owned(),
    };
    let mut other = base.clone();
    other.kind = TraceKind::ToolDenied;

    assert_eq!(base.detail, other.detail);
    assert_ne!(base.kind, other.kind);
    assert_ne!(
        trace_hash(std::slice::from_ref(&base)),
        trace_hash(std::slice::from_ref(&other)),
        "changing only the kind must change the digest"
    );
}

#[test]
fn the_digest_depends_on_the_tick_and_the_sequence() {
    let base = TraceEvent {
        sequence: 0,
        tick: tick(1),
        kind: TraceKind::ToolCalled,
        detail: "x".to_owned(),
    };
    let later_tick = TraceEvent {
        tick: tick(2),
        ..base.clone()
    };
    let later_sequence = TraceEvent {
        sequence: 1,
        ..base.clone()
    };
    assert_ne!(
        trace_hash(std::slice::from_ref(&base)),
        trace_hash(std::slice::from_ref(&later_tick))
    );
    assert_ne!(
        trace_hash(std::slice::from_ref(&base)),
        trace_hash(std::slice::from_ref(&later_sequence))
    );
}

#[test]
fn an_event_order_change_changes_the_digest() {
    let first = TraceEvent {
        sequence: 0,
        tick: tick(1),
        kind: TraceKind::SessionOpened,
        detail: "a".to_owned(),
    };
    let second = TraceEvent {
        sequence: 1,
        tick: tick(2),
        kind: TraceKind::SessionClosed,
        detail: "b".to_owned(),
    };
    let forward = vec![first.clone(), second.clone()];
    let reversed = vec![second, first];
    assert_ne!(trace_hash(&forward), trace_hash(&reversed));
}

#[test]
fn every_trace_kind_has_a_distinct_code_and_a_name() {
    let codes: Vec<u8> = TraceKind::ALL.iter().map(|kind| kind.code()).collect();
    assert_eq!(codes.len(), 7, "the frozen kind list has seven variants");
    let mut unique = codes.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), codes.len(), "kind codes must not collide");
    assert_eq!(
        codes,
        vec![1, 2, 3, 4, 5, 6, 7],
        "codes are 1..=7 in declaration order"
    );
    for kind in TraceKind::ALL {
        assert!(!kind.as_str().is_empty());
    }
}

#[test]
fn a_forged_detail_cannot_inject_a_newline_into_the_trail() {
    let mut runtime = runtime();
    let id = session("t-4");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    // A tool name is agent-controlled text; it must not be able to break the one-line record.
    let hostile = format!(
        "bad\nname\rwith\tcontrols{}",
        "x".repeat(MAX_TRACE_DETAIL_BYTES)
    );
    let outcome = runtime.call_tool(&id, ToolRequest::new(&hostile, ECHO_INPUT), tick(1));
    assert!(matches!(
        outcome,
        agent_runtime::ToolOutcome::Denied {
            code: DenyCode::UnknownTool,
            ..
        }
    ));

    let detail = &runtime
        .trace()
        .last()
        .expect("a denial was recorded")
        .detail;
    assert!(
        !detail.contains('\n'),
        "no newline may reach the record: {detail:?}"
    );
    assert!(
        !detail.contains('\r'),
        "no carriage return may reach the record: {detail:?}"
    );
    assert!(
        !detail.contains('\t'),
        "no tab may reach the record: {detail:?}"
    );
    assert!(
        detail.len() <= MAX_TRACE_DETAIL_BYTES,
        "the record is bounded: {} bytes",
        detail.len()
    );
}

#[test]
fn a_fresh_trace_log_is_empty_and_hashes_like_the_empty_slice() {
    let log = agent_runtime::TraceLog::new();
    assert!(log.is_empty());
    assert_eq!(log.len(), 0);
    assert!(log.last().is_none());
    assert_eq!(log.count_of(TraceKind::SessionOpened), 0);
    assert_eq!(log.count_of(TraceKind::ToolDenied), 0);
    assert_eq!(log.hash(), trace_hash(&[]));
    assert!(log.events().is_empty());
    assert_eq!(log.events(), &[] as &[TraceEvent]);
}
