//! Session lifecycle: opening, transcript numbering, closing, and the id rules.

mod common;

use agent_runtime::{
    AgentError, AgentRole, AgentSessionId, MAX_MESSAGE_BYTES, MAX_SESSION_ID_LEN, TraceKind,
};
use common::{runtime, session, tick};

#[test]
fn opening_a_session_records_its_id_tick_and_an_opened_event() {
    let mut runtime = runtime();
    let id = session("s-1");
    runtime
        .open_session(id.clone(), tick(7))
        .expect("session opens");

    let opened = runtime.session(&id).expect("session is stored");
    assert_eq!(opened.id, id);
    assert_eq!(opened.opened_at_tick, tick(7));
    assert_eq!(opened.closed_at_tick, None);
    assert!(opened.messages.is_empty());
    assert_eq!(opened.next_sequence, 0);
    assert!(runtime.is_open(&id));
    assert_eq!(runtime.session_count(), 1);
    assert_eq!(runtime.trace().len(), 1);
    assert_eq!(runtime.trace()[0].kind, TraceKind::SessionOpened);
}

#[test]
fn opening_the_same_id_twice_is_refused_even_after_a_close() {
    let mut runtime = runtime();
    let id = session("s-2");
    runtime
        .open_session(id.clone(), tick(1))
        .expect("first open");
    assert!(matches!(
        runtime.open_session(id.clone(), tick(2)),
        Err(AgentError::SessionAlreadyOpen(_))
    ));

    runtime.close_session(&id, tick(3)).expect("session closes");
    assert!(
        matches!(
            runtime.open_session(id.clone(), tick(4)),
            Err(AgentError::SessionAlreadyOpen(_))
        ),
        "a closed id must not be recycled: two sessions would share one trace identity"
    );
}

#[test]
fn appending_messages_numbers_them_without_gaps() {
    let mut runtime = runtime();
    let id = session("s-3");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    for expected in 0..5u64 {
        let sequence = runtime
            .append_message(&id, AgentRole::User, format!("m{expected}"), None, tick(1))
            .expect("append succeeds");
        assert_eq!(sequence, expected);
    }

    let stored = runtime.session(&id).expect("session is stored");
    let sequences: Vec<u64> = stored
        .messages
        .iter()
        .map(|message| message.sequence)
        .collect();
    assert_eq!(sequences, vec![0, 1, 2, 3, 4]);
    assert_eq!(stored.next_sequence, 5);
    assert_eq!(
        runtime
            .trace()
            .iter()
            .filter(|event| event.kind == TraceKind::MessageAppended)
            .count(),
        5
    );
}

#[test]
fn a_message_at_the_limit_is_accepted_and_one_byte_over_is_refused() {
    let mut runtime = runtime();
    let id = session("s-4");
    runtime
        .open_session(id.clone(), tick(0))
        .expect("session opens");

    let at_limit = "x".repeat(MAX_MESSAGE_BYTES);
    runtime
        .append_message(&id, AgentRole::User, at_limit, None, tick(1))
        .expect("a message exactly at the limit is accepted");

    let over = "x".repeat(MAX_MESSAGE_BYTES + 1);
    let error = runtime
        .append_message(&id, AgentRole::User, over, None, tick(2))
        .expect_err("a message over the limit is refused");
    assert!(
        matches!(error, AgentError::MessageTooLong { len, max }
            if len == MAX_MESSAGE_BYTES + 1 && max == MAX_MESSAGE_BYTES),
        "unexpected error: {error}"
    );
    assert_eq!(
        runtime.session(&id).expect("stored").messages.len(),
        1,
        "a refused message must not be appended"
    );
}

#[test]
fn closing_stamps_the_tick_and_refuses_a_second_close() {
    let mut runtime = runtime();
    let id = session("s-5");
    runtime
        .open_session(id.clone(), tick(1))
        .expect("session opens");
    runtime.close_session(&id, tick(9)).expect("session closes");

    let closed = runtime.session(&id).expect("session is stored");
    assert_eq!(closed.closed_at_tick, Some(tick(9)));
    assert!(!runtime.is_open(&id));
    assert_eq!(
        runtime.trace().last().expect("trace").kind,
        TraceKind::SessionClosed
    );

    assert!(matches!(
        runtime.close_session(&id, tick(10)),
        Err(AgentError::SessionClosed(_))
    ));
}

#[test]
fn unknown_sessions_are_refused_everywhere() {
    let mut runtime = runtime();
    let ghost = session("never-opened");

    assert!(matches!(
        runtime.append_message(&ghost, AgentRole::User, "hi", None, tick(1)),
        Err(AgentError::UnknownSession(_))
    ));
    assert!(matches!(
        runtime.close_session(&ghost, tick(1)),
        Err(AgentError::UnknownSession(_))
    ));
    assert!(runtime.session(&ghost).is_none());
    assert!(runtime.budget(&ghost).is_none());
    assert!(!runtime.is_open(&ghost));
    assert!(
        runtime.trace().is_empty(),
        "a refused operation still must not invent a session"
    );
}

#[test]
fn session_ids_reject_empty_oversized_and_foreign_text() {
    assert!(matches!(
        AgentSessionId::try_new(""),
        Err(AgentError::InvalidSessionId { .. })
    ));
    let too_long = "a".repeat(MAX_SESSION_ID_LEN + 1);
    assert!(matches!(
        AgentSessionId::try_new(too_long),
        Err(AgentError::InvalidSessionId { .. })
    ));
    for bad in ["has space", "has/slash", "has.dot", "sneaky\n", "世界"] {
        assert!(
            matches!(
                AgentSessionId::try_new(bad),
                Err(AgentError::InvalidSessionId { .. })
            ),
            "{bad:?} must be refused"
        );
    }
    for good in ["a", "A-9_z", &"b".repeat(MAX_SESSION_ID_LEN)] {
        assert!(
            AgentSessionId::try_new(good).is_ok(),
            "{good:?} must be accepted"
        );
    }
}

#[test]
fn a_session_id_round_trips_through_its_text_form_and_serde() {
    let id = session("round-trip_9");
    assert_eq!(id.as_str(), "round-trip_9");
    assert_eq!(id.to_string(), "round-trip_9");
    let as_text: String = id.clone().into();
    assert_eq!(as_text, "round-trip_9");
    let restored = AgentSessionId::try_from(as_text).expect("the text form round-trips");
    assert_eq!(restored, id);
    assert!(
        AgentSessionId::try_from("not a valid id".to_owned()).is_err(),
        "the text form is re-validated, not trusted"
    );

    let json = serde_json::to_string(&id).expect("id serialises");
    assert_eq!(json, "\"round-trip_9\"");
    let back: AgentSessionId = serde_json::from_str(&json).expect("id deserialises");
    assert_eq!(back, id);
    assert!(
        serde_json::from_str::<AgentSessionId>("\"not a valid id\"").is_err(),
        "deserialisation must re-run the id rules, not trust the wire"
    );
}
