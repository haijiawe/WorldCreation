//! CAP-100: conversation state, streamed deltas, resume-after-drop and reconnect backoff.
//!
//! The acceptance column for CAP-100 is "reconnect, cancel, resume after a broken stream". All
//! three are exercised here against pure state: no clock is read, no socket is opened, and the
//! reconnect policy hands the host a delay in ticks instead of sleeping. The gap this crate cannot
//! close — carrying the bytes — is named in `verification.md`.

use std::collections::BTreeSet;

use agent_runtime::{AgentRole, ToolCall};
use agent_runtime::{
    Backoff, ChatError, ChatErrorCode, ChatMessage, Conversation, ConversationState,
    DeliveryOutcome, MAX_BACKOFF_FACTOR, MAX_DELTA_BYTES, MAX_DELTAS, MAX_PARTS_PER_MESSAGE,
    MAX_RECONNECT_ATTEMPTS, MessageLog, Part, ReconnectPolicy, ResumeRange,
};

/// A conversation that has been started and is ready to receive deltas.
fn running() -> Conversation {
    let mut conversation = Conversation::new();
    conversation.start().expect("a fresh conversation starts");
    conversation
}

/// Build a conversation in the given state.
fn in_state(state: ConversationState) -> Conversation {
    let mut conversation = Conversation::new();
    match state {
        ConversationState::Idle => {}
        ConversationState::Running => conversation.start().expect("idle starts"),
        ConversationState::Cancelling => {
            conversation.start().expect("idle starts");
            conversation
                .request_cancel()
                .expect("running requests cancel");
        }
        ConversationState::Cancelled => {
            conversation.start().expect("idle starts");
            assert!(conversation.cancel(), "running cancels");
        }
        ConversationState::Failed => {
            conversation.start().expect("idle starts");
            conversation
                .fail("the transport died")
                .expect("running fails");
        }
        ConversationState::Complete => {
            conversation.start().expect("idle starts");
            conversation.finish().expect("running finishes");
        }
    }
    assert_eq!(conversation.state(), state);
    conversation
}

// ---------------------------------------------------------------------------------------------
// The state machine
// ---------------------------------------------------------------------------------------------

#[test]
fn a_new_conversation_is_idle_and_not_terminal() {
    let conversation = Conversation::new();

    assert_eq!(conversation.state(), ConversationState::Idle);
    assert_eq!(conversation.state_str(), "idle");
    assert!(!conversation.is_terminal());
    assert_eq!(conversation.expected_seq(), 0);
    assert_eq!(conversation.delta_count(), 0);
    assert_eq!(conversation.acked_seq(), None);
    assert_eq!(conversation.failure_reason(), None);
    assert!(conversation.partial_text().is_empty());
}

#[test]
fn cancel_reaches_a_terminal_state_from_every_state_in_one_step() {
    for state in ConversationState::ALL {
        let mut conversation = in_state(state);

        let transitioned = conversation.cancel();

        assert!(
            conversation.is_terminal(),
            "cancel from {state:?} must reach a terminal state, got {:?}",
            conversation.state()
        );
        if state.is_terminal() {
            assert_eq!(
                conversation.state(),
                state,
                "a terminal conversation keeps its terminal state"
            );
        } else {
            assert_eq!(
                conversation.state(),
                ConversationState::Cancelled,
                "cancel from {state:?} lands in cancelled"
            );
        }
        assert_eq!(
            transitioned,
            !state.is_terminal(),
            "cancel from {state:?} reports whether it did anything"
        );
    }
}

#[test]
fn cancel_is_idempotent_and_never_leaves_a_terminal_state() {
    for state in ConversationState::ALL {
        let mut conversation = in_state(state);
        let first = conversation.cancel();

        let second = conversation.cancel();
        let third = conversation.cancel();

        assert!(!second, "the second cancel from {state:?} is a no-op");
        assert!(!third, "and so is the third");
        if first {
            assert_eq!(conversation.state(), ConversationState::Cancelled);
        } else {
            assert_eq!(
                conversation.state(),
                state,
                "a terminal conversation is left alone"
            );
        }
        assert!(conversation.is_terminal());
    }
}

#[test]
fn a_cancel_request_is_the_cooperative_half_and_is_repeatable() {
    let mut conversation = running();

    conversation
        .request_cancel()
        .expect("running requests a cancel");
    assert_eq!(conversation.state(), ConversationState::Cancelling);
    assert!(
        !conversation.is_terminal(),
        "requesting is not the same as finishing"
    );

    conversation
        .request_cancel()
        .expect("a second request while cancelling is a no-op");
    assert_eq!(conversation.state(), ConversationState::Cancelling);

    assert!(conversation.cancel(), "the hard cancel then finishes it");
    assert_eq!(conversation.state(), ConversationState::Cancelled);
}

#[test]
fn every_state_has_a_stable_name_and_exactly_three_are_terminal() {
    assert_eq!(ConversationState::ALL.len(), 6);
    let names: Vec<&str> = ConversationState::ALL
        .iter()
        .map(|state| state.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "idle",
            "running",
            "cancelling",
            "cancelled",
            "failed",
            "complete"
        ]
    );
    let terminal: Vec<ConversationState> = ConversationState::ALL
        .into_iter()
        .filter(|state| state.is_terminal())
        .collect();
    assert_eq!(
        terminal,
        [
            ConversationState::Cancelled,
            ConversationState::Failed,
            ConversationState::Complete
        ]
    );
}

#[test]
fn transitions_out_of_a_terminal_state_are_refused() {
    let mut cancelled = in_state(ConversationState::Cancelled);
    assert_eq!(
        cancelled.start().expect_err("cannot start again").code(),
        ChatErrorCode::InvalidTransition
    );
    assert_eq!(
        cancelled
            .finish()
            .expect_err("cannot finish a cancelled run")
            .code(),
        ChatErrorCode::InvalidTransition
    );
    assert_eq!(
        cancelled
            .fail("too late")
            .expect_err("cannot fail a cancelled run")
            .code(),
        ChatErrorCode::InvalidTransition
    );

    let failed = in_state(ConversationState::Failed);
    assert!(failed.is_terminal());
}

#[test]
fn starting_twice_is_refused_and_a_failure_keeps_its_reason() {
    let mut conversation = Conversation::new();
    conversation.start().expect("idle starts");
    assert_eq!(
        conversation
            .start()
            .expect_err("running cannot start again")
            .code(),
        ChatErrorCode::InvalidTransition
    );

    conversation
        .fail("the stream broke")
        .expect("running fails");
    assert_eq!(conversation.state(), ConversationState::Failed);
    assert_eq!(conversation.failure_reason(), Some("the stream broke"));
    assert!(conversation.is_terminal());
}

#[test]
fn a_finished_conversation_is_terminal_and_holds_its_stream() {
    let mut conversation = running();
    conversation
        .append_delta(0, "hello ")
        .expect("the first delta");
    conversation.finish().expect("running finishes");

    assert_eq!(conversation.state(), ConversationState::Complete);
    assert!(conversation.is_terminal());
    assert_eq!(
        conversation.partial_text(),
        "hello ",
        "finishing does not discard what already arrived"
    );
}

// ---------------------------------------------------------------------------------------------
// Streamed deltas: ordering, duplication, gaps
// ---------------------------------------------------------------------------------------------

#[test]
fn deltas_are_accepted_only_in_contiguous_order() {
    let mut conversation = running();

    conversation
        .append_delta(0, "one ")
        .expect("seq 0 is expected");
    conversation
        .append_delta(1, "two ")
        .expect("seq 1 is expected");
    conversation
        .append_delta(2, "three")
        .expect("seq 2 is expected");

    assert_eq!(conversation.delta_count(), 3);
    assert_eq!(conversation.expected_seq(), 3);
    assert_eq!(conversation.partial_text(), "one two three");
}

#[test]
fn a_skipped_sequence_is_a_gap_not_a_guess() {
    let mut conversation = running();
    conversation.append_delta(0, "one ").expect("expected");

    let error = conversation
        .append_delta(2, "three")
        .expect_err("seq 1 never arrived");

    assert_eq!(error.code(), ChatErrorCode::DeltaGap);
    assert!(
        error.detail().contains("skips expected 1"),
        "the detail says what was expected, got {:?}",
        error.detail()
    );
    assert_eq!(
        conversation.expected_seq(),
        1,
        "a refused delta changes nothing"
    );
    assert_eq!(conversation.delta_count(), 1);
}

#[test]
fn a_repeated_sequence_is_a_duplicate_and_not_a_second_copy() {
    let mut conversation = running();
    conversation.append_delta(0, "one ").expect("expected");

    let again = conversation
        .append_delta(0, "one ")
        .expect_err("seq 0 is already stored");

    assert_eq!(again.code(), ChatErrorCode::DeltaDuplicate);
    assert_eq!(again.code().as_str(), "chat_delta_duplicate");
    assert_eq!(
        conversation.partial_text(),
        "one ",
        "the repeated text must not be appended twice"
    );
    assert_eq!(conversation.delta_count(), 1);
}

#[test]
fn a_lower_sequence_is_reported_as_a_duplicate_because_stored_sequences_are_contiguous() {
    // The accepted set is contiguous by construction, so any sequence below the expected one is
    // necessarily already stored. The duplicate check therefore fires first and
    // `ChatErrorCode::DeltaOutOfOrder` is a defensive code, exactly like `ImportErrorCode::
    // InvalidUtf8`: it exists so the code is total, not because a caller can reach it.
    let mut conversation = running();
    for (seq, text) in [(0u64, "a"), (1, "b"), (2, "c")] {
        conversation.append_delta(seq, text).expect("contiguous");
    }

    for stale in [0u64, 1, 2] {
        let error = conversation
            .append_delta(stale, "x")
            .expect_err("a stored sequence cannot be stored twice");
        assert_eq!(error.code(), ChatErrorCode::DeltaDuplicate);
    }

    assert!(
        ChatErrorCode::ALL.contains(&ChatErrorCode::DeltaOutOfOrder),
        "the out-of-order code is part of the closed set even when unreachable"
    );
}

#[test]
fn a_delta_over_the_byte_ceiling_is_refused() {
    let mut conversation = running();

    let error = conversation
        .append_delta(0, "x".repeat(MAX_DELTA_BYTES + 1))
        .expect_err("one delta is capped");

    assert_eq!(error.code(), ChatErrorCode::DeltaTooLarge);
    assert_eq!(conversation.delta_count(), 0);
}

#[test]
fn the_delta_count_ceiling_is_enforced_before_the_map_grows_past_it() {
    let mut conversation = running();
    for seq in 0..MAX_DELTAS {
        conversation
            .append_delta(seq as u64, "x")
            .expect("under the ceiling");
    }
    assert_eq!(conversation.delta_count(), MAX_DELTAS);

    let error = conversation
        .append_delta(MAX_DELTAS as u64, "y")
        .expect_err("the ceiling is a real bound");

    assert_eq!(error.code(), ChatErrorCode::TooManyDeltas);
    assert_eq!(
        conversation.delta_count(),
        MAX_DELTAS,
        "a refused delta does not grow the stream"
    );
}

#[test]
fn a_delta_outside_the_running_state_is_refused_with_its_own_code() {
    for state in [
        ConversationState::Idle,
        ConversationState::Cancelling,
        ConversationState::Cancelled,
        ConversationState::Failed,
        ConversationState::Complete,
    ] {
        let mut conversation = in_state(state);
        let error = conversation
            .append_delta(0, "x")
            .expect_err("deltas belong to a running conversation");
        assert_eq!(
            error.code(),
            ChatErrorCode::NotRunning,
            "delta in {state:?} must be NotRunning"
        );
    }
}

#[test]
fn the_partial_text_is_rebuildable_from_the_stored_deltas() {
    let mut conversation = running();
    let pieces = ["雨", "停", "了", "。"];
    for (seq, piece) in pieces.iter().enumerate() {
        conversation
            .append_delta(seq as u64, *piece)
            .expect("contiguous");
    }

    assert_eq!(conversation.partial_text(), "雨停了。");
    assert_eq!(
        conversation.partial_text(),
        conversation.rebuilt_partial_text(),
        "the incremental and rebuilt texts must agree"
    );
    assert_eq!(conversation.delta(2), Some("了"));
    assert_eq!(conversation.delta(99), None);
}

// ---------------------------------------------------------------------------------------------
// Resume after a broken stream
// ---------------------------------------------------------------------------------------------

#[test]
fn resume_names_exactly_the_unacknowledged_tail() {
    let mut conversation = running();
    for (seq, text) in [(0u64, "a"), (1, "b"), (2, "c"), (3, "d")] {
        conversation.append_delta(seq, text).expect("contiguous");
    }
    conversation.ack(1).expect("the client has a and b");

    let range = conversation
        .resume_from(1)
        .expect("c and d are outstanding");

    assert_eq!(range, ResumeRange { from: 2, to: 3 });
    assert_eq!(range.len(), 2);
    assert!(!range.is_empty());
    assert!(range.contains(2));
    assert!(range.contains(3));
    assert!(!range.contains(1));
    assert_eq!(conversation.acked_seq(), Some(1));
}

#[test]
fn resume_from_the_newest_sequence_has_nothing_to_send() {
    let mut conversation = running();
    conversation.append_delta(0, "a").expect("contiguous");
    conversation.append_delta(1, "b").expect("contiguous");

    assert_eq!(conversation.resume_from(1), None);
    assert_eq!(conversation.resume_from(5), None);
}

#[test]
fn resume_from_before_the_first_delta_returns_the_whole_stream() {
    let mut conversation = running();
    conversation.append_delta(0, "a").expect("contiguous");
    conversation.append_delta(1, "b").expect("contiguous");

    let range = conversation.resume_from(0).expect("everything after 0");
    assert_eq!(range, ResumeRange { from: 1, to: 1 });

    let whole = conversation.resume_from(u64::MAX);
    assert!(
        whole.is_none(),
        "an ack past the end leaves nothing to resend"
    );
}

#[test]
fn an_acknowledgement_cannot_run_ahead_of_the_stream_or_backwards() {
    let mut conversation = running();
    conversation.append_delta(0, "a").expect("contiguous");
    conversation.append_delta(1, "b").expect("contiguous");

    let ahead = conversation.ack(2).expect_err("seq 2 has not arrived");
    assert_eq!(ahead.code(), ChatErrorCode::AckUnknownDelta);

    conversation.ack(1).expect("seq 1 arrived");
    let backwards = conversation
        .ack(0)
        .expect_err("a lower ack is out of order");
    assert_eq!(backwards.code(), ChatErrorCode::AckOutOfOrder);
    assert_eq!(conversation.acked_seq(), Some(1));
}

#[test]
fn a_redelivered_delta_is_ignored_not_stored_twice() {
    let mut conversation = running();
    conversation.deliver(0, "a").expect("new");
    conversation.deliver(1, "b").expect("new");
    assert_eq!(conversation.delta_count(), 2);

    let outcome = conversation
        .deliver(1, "b")
        .expect("an exact repeat is tolerated");
    assert_eq!(outcome, DeliveryOutcome::DuplicateIgnored);
    assert_eq!(outcome.as_str(), "duplicate_ignored");
    assert_eq!(
        conversation.delta_count(),
        2,
        "deduplication keeps one copy of each sequence"
    );
    assert_eq!(conversation.partial_text(), "ab");
    assert_eq!(conversation.expected_seq(), 2);
}

#[test]
fn a_repeat_with_different_text_is_a_conflict_between_two_streams() {
    let mut conversation = running();
    conversation.deliver(0, "a").expect("new");

    let error = conversation
        .deliver(0, "different")
        .expect_err("two different bodies for one sequence");

    assert_eq!(error.code(), ChatErrorCode::DeltaConflict);
    assert_eq!(
        conversation.partial_text(),
        "a",
        "the original text wins; the conflict does not overwrite it"
    );
}

#[test]
fn a_clean_stream_and_a_flaky_stream_converge_on_the_same_conversation() {
    let mut clean = running();
    let mut flaky = running();
    let pieces = [(0u64, "一"), (1, "二"), (2, "三"), (3, "四")];

    for (seq, text) in pieces {
        clean.append_delta(seq, text).expect("contiguous");
    }

    // The flaky transport re-sends sequence 1 twice and only then moves on.
    flaky.deliver(0, "一").expect("new");
    flaky.deliver(1, "二").expect("new");
    flaky.deliver(1, "二").expect("repeat is ignored");
    flaky.deliver(2, "三").expect("new");
    flaky.deliver(3, "四").expect("new");

    assert_eq!(clean.partial_text(), flaky.partial_text());
    assert_eq!(clean.delta_count(), flaky.delta_count());
    assert_eq!(clean.expected_seq(), flaky.expected_seq());
    assert_eq!(
        clean, flaky,
        "the two conversations are equal, so the stream is a function of its deltas and not of their arrival order"
    );
}

#[test]
fn the_delivery_outcomes_have_stable_names() {
    assert_eq!(DeliveryOutcome::Applied.as_str(), "applied");
    assert_eq!(
        DeliveryOutcome::DuplicateIgnored.as_str(),
        "duplicate_ignored"
    );
    assert_eq!(DeliveryOutcome::Applied.to_string(), "applied");
}

// ---------------------------------------------------------------------------------------------
// Reconnect backoff (a pure function of the attempt number)
// ---------------------------------------------------------------------------------------------

#[test]
fn the_default_policy_doubles_up_to_its_ceiling() {
    let policy = ReconnectPolicy::default();
    assert_eq!(policy.base_ticks(), 1);
    assert_eq!(policy.factor(), 2);
    assert_eq!(policy.max_ticks(), 64);
    assert_eq!(policy.max_attempts(), 6);

    let delays: Vec<u64> = (0..8).map(|attempt| policy.delay_ticks(attempt)).collect();
    assert_eq!(delays, [1, 2, 4, 8, 16, 32, 64, 64]);
}

#[test]
fn the_backoff_ceiling_holds_for_an_absurd_attempt_number() {
    let policy = ReconnectPolicy::default();

    assert_eq!(
        policy.delay_ticks(u32::MAX),
        policy.max_ticks(),
        "a saturating multiply means a huge attempt saturates at the ceiling"
    );
    assert_eq!(policy.delay_ticks(1_000), 64);
    for attempt in [7u32, 20, 100, 1_000] {
        assert_eq!(
            policy.delay_ticks(attempt),
            policy.max_ticks(),
            "attempt {attempt} stays at the ceiling"
        );
    }
}

#[test]
fn giving_up_is_decided_by_the_attempt_number_alone() {
    let policy = ReconnectPolicy::new(2, 3, 100, 4).expect("a valid policy");

    assert!(!policy.should_give_up(0));
    assert!(!policy.should_give_up(3));
    assert!(policy.should_give_up(4));
    assert!(policy.should_give_up(5));

    let last = policy.backoff(3);
    assert_eq!(
        last,
        Backoff {
            delay_ticks: 54,
            should_give_up: false
        },
        "attempt 3 waits 2 * 3^3 = 54 ticks and is still allowed"
    );

    let done = policy.backoff(4);
    assert_eq!(
        done.delay_ticks, 100,
        "the ceiling applies at the last attempt"
    );
    assert!(done.should_give_up);
}

#[test]
fn the_policy_refuses_values_that_would_make_it_a_time_bomb() {
    assert_eq!(
        ReconnectPolicy::new(0, 2, 64, 6)
            .expect_err("a zero base would spin")
            .code(),
        ChatErrorCode::InvalidPolicy
    );
    assert_eq!(
        ReconnectPolicy::new(1, 1, 64, 6)
            .expect_err("a factor of one is not exponential")
            .code(),
        ChatErrorCode::InvalidPolicy
    );
    assert_eq!(
        ReconnectPolicy::new(1, MAX_BACKOFF_FACTOR + 1, 64, 6)
            .expect_err("an outsized factor is refused")
            .code(),
        ChatErrorCode::InvalidPolicy
    );
    assert_eq!(
        ReconnectPolicy::new(10, 2, 9, 6)
            .expect_err("a ceiling below the base is contradictory")
            .code(),
        ChatErrorCode::InvalidPolicy
    );
    assert_eq!(
        ReconnectPolicy::new(1, 2, 64, 0)
            .expect_err("never retrying is not a policy")
            .code(),
        ChatErrorCode::InvalidPolicy
    );
    assert_eq!(
        ReconnectPolicy::new(1, 2, 64, MAX_RECONNECT_ATTEMPTS + 1)
            .expect_err("an unbounded attempt count is refused")
            .code(),
        ChatErrorCode::InvalidPolicy
    );
}

#[test]
fn the_chat_error_codes_are_closed_and_stable() {
    assert_eq!(ChatErrorCode::ALL.len(), 12);
    let mut spellings = BTreeSet::new();
    for code in ChatErrorCode::ALL {
        let spelling = code.as_str();
        assert!(
            spelling.starts_with("chat_"),
            "{spelling} must be namespaced"
        );
        assert!(
            spelling
                .chars()
                .all(|character| character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || character == '_'),
            "{spelling} must be lowercase ASCII with underscores"
        );
        assert!(spellings.insert(spelling), "{spelling} is used twice");
    }
    assert_eq!(spellings.len(), 12);
    assert!(spellings.contains("chat_delta_gap"));
    assert!(spellings.contains("chat_delta_duplicate"));
    assert!(spellings.contains("chat_ack_out_of_order"));

    let long = ChatError::new(ChatErrorCode::DeltaGap, "x".repeat(500));
    assert!(
        long.detail().len() <= ChatError::MAX_DETAIL_BYTES + '…'.len_utf8(),
        "details are bounded, got {} bytes",
        long.detail().len()
    );
    assert!(long.detail().ends_with('…'));
    assert_eq!(
        long.to_string(),
        format!("chat_delta_gap: {}", long.detail())
    );
}

// ---------------------------------------------------------------------------------------------
// Messages, parts and replay
// ---------------------------------------------------------------------------------------------

#[test]
fn a_message_replays_its_parts_in_order() {
    let mut message = ChatMessage::new(AgentRole::Assistant);
    message
        .push(Part::Text {
            text: "let me look".to_string(),
        })
        .expect("under the ceiling");
    message
        .push(Part::ToolCall {
            call: ToolCall::new("read_file", r#"{"path":"a.md"}"#),
        })
        .expect("under the ceiling");
    message
        .push(Part::ToolResult {
            call_id: "read_file".to_string(),
            text: "contents".to_string(),
        })
        .expect("under the ceiling");

    let kinds: Vec<&str> = message.parts().iter().map(Part::kind).collect();
    assert_eq!(kinds, ["text", "tool_call", "tool_result"]);
    assert_eq!(message.len(), 3);
    assert!(!message.is_empty());
    assert_eq!(message.role, AgentRole::Assistant);
}

#[test]
fn a_log_replays_every_part_in_message_then_part_order() {
    let mut first = ChatMessage::new(AgentRole::User);
    first
        .push(Part::Text {
            text: "write a scene".to_string(),
        })
        .expect("under the ceiling");
    let mut second = ChatMessage::new(AgentRole::Tool);
    second
        .push(Part::ToolCall {
            call: ToolCall::new("content_generation", "{}"),
        })
        .expect("under the ceiling");
    second
        .push(Part::Text {
            text: "done".to_string(),
        })
        .expect("under the ceiling");

    let mut log = MessageLog::new();
    log.push(first.clone());
    log.push(second.clone());

    assert_eq!(log.len(), 2);
    assert!(!log.is_empty());
    assert_eq!(log.replay().len(), 3);
    let kinds: Vec<&str> = log.replay().iter().map(Part::kind).collect();
    assert_eq!(kinds, ["text", "tool_call", "text"]);
    assert_eq!(
        log.replay()[0],
        Part::Text {
            text: "write a scene".to_string()
        }
    );
    assert_eq!(
        log.replay(),
        {
            let mut expected = first.parts().to_vec();
            expected.extend(second.parts().iter().cloned());
            expected
        },
        "replay is the flattened concatenation, not a reordering"
    );
}

#[test]
fn two_logs_built_the_same_way_compare_equal() {
    let build = || {
        let mut log = MessageLog::new();
        let mut message = ChatMessage::new(AgentRole::Assistant);
        message
            .push(Part::Text {
                text: "same".to_string(),
            })
            .expect("under the ceiling");
        log.push(message);
        log
    };

    assert_eq!(
        build(),
        build(),
        "the part order is comparable, not incidental"
    );
}

#[test]
fn a_message_cannot_hold_more_parts_than_its_ceiling() {
    let mut message = ChatMessage::new(AgentRole::Assistant);
    for index in 0..MAX_PARTS_PER_MESSAGE {
        message
            .push(Part::Text {
                text: format!("part {index}"),
            })
            .expect("under the ceiling");
    }
    assert_eq!(message.len(), MAX_PARTS_PER_MESSAGE);

    let error = message
        .push(Part::Text {
            text: "one too many".to_string(),
        })
        .expect_err("the ceiling is a real bound");

    assert_eq!(error.code(), ChatErrorCode::TooManyParts);
    assert_eq!(message.len(), MAX_PARTS_PER_MESSAGE);
}

#[test]
fn a_tool_call_part_keeps_the_call_it_carries() {
    let call = ToolCall::new("research_assistant", r#"{"query":"lighthouse"}"#);
    let part = Part::ToolCall { call: call.clone() };

    assert_eq!(part.kind(), "tool_call");
    match &part {
        Part::ToolCall { call: carried } => {
            assert_eq!(carried.tool, "research_assistant");
            assert_eq!(carried.input_json, r#"{"query":"lighthouse"}"#);
        }
        other => panic!("expected a tool call part, got {other:?}"),
    }
}
