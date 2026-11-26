//! Integration tests for the group-chat state machine: CAP-078 (chat / group chat), pure-logic
//! side.
//!
//! The old evidence for this capability was two React components (`ChatSetup`, `GroupChatRoom`) that
//! *rendered* a conversation. What they encoded — at least two beings to start, one speaker per
//! turn, a bounded number of turns — is the state machine tested here. What is pinned:
//!
//! * the room moves `Lobby -> Talking -> Finished` and never back; every transition can be refused;
//! * turns rotate over the still-active members in join order, so the next speaker is a function of
//!   the roster and not of a clock or a hash map;
//! * the message log is a bounded ring: past [`MAX_GROUP_MESSAGES`] the oldest message is evicted and
//!   the eviction is counted;
//! * posting checks the room state, then the member, then the member's state, then the turn, and only
//!   then the text — so a muted member learns they are muted, not that their text was long.

use std::collections::BTreeSet;

use agent_runtime::{
    GroupChat, GroupError, GroupErrorCode, GroupId, GroupMember, GroupMessage, GroupState,
    MAX_GROUP_ID_BYTES, MAX_GROUP_MEMBERS, MAX_GROUP_MESSAGES, MAX_GROUP_NAME_BYTES,
    MAX_GROUP_ROUNDS, MAX_GROUP_TEXT_BYTES, MIN_GROUP_ACTIVE_MEMBERS, MemberState,
};
use world_domain::Tick;

/// A tick from a plain number.
fn tick(value: u64) -> Tick {
    Tick::new(value)
}

/// A validated group id.
fn gid(raw: &str) -> GroupId {
    GroupId::new(raw).expect("a valid group id")
}

/// A validated member.
fn member(raw: &str) -> GroupMember {
    GroupMember::new(gid(raw), format!("{raw} the being")).expect("a valid member name")
}

/// A two-member room with two rounds.
fn room() -> GroupChat {
    GroupChat::new(gid("market"), vec![member("ann"), member("bob")], 2).expect("a valid room")
}

/// A two-member room with two rounds, already talking, with `ann` to speak.
fn talking() -> GroupChat {
    let mut chat = room();
    chat.start().expect("two active members may start");
    chat
}

#[test]
fn new_validates_the_roster_and_the_round_budget() {
    let empty = GroupChat::new(gid("market"), Vec::new(), 2).expect_err("an empty room is refused");
    assert_eq!(empty.code(), GroupErrorCode::TooFewMembers);

    let too_many = GroupChat::new(
        gid("market"),
        (0..MAX_GROUP_MEMBERS + 1)
            .map(|index| member(&format!("m{index}")))
            .collect(),
        MAX_GROUP_ROUNDS,
    )
    .expect_err("an oversized roster is refused");
    assert_eq!(too_many.code(), GroupErrorCode::TooManyMembers);

    for rounds in [0, MAX_GROUP_ROUNDS + 1] {
        let invalid = GroupChat::new(gid("market"), vec![member("ann")], rounds)
            .expect_err("an out-of-range round budget is refused");
        assert_eq!(
            invalid.code(),
            GroupErrorCode::InvalidRounds,
            "rounds={rounds}"
        );
    }

    let duplicate = GroupChat::new(gid("market"), vec![member("ann"), member("ann")], 2)
        .expect_err("a duplicate member is refused");
    assert_eq!(duplicate.code(), GroupErrorCode::DuplicateMember);

    let chat = GroupChat::new(
        gid("market"),
        (0..MAX_GROUP_MEMBERS)
            .map(|index| member(&format!("m{index}")))
            .collect(),
        MAX_GROUP_ROUNDS,
    )
    .expect("a roster exactly at the limit is accepted");
    assert_eq!(chat.members().len(), MAX_GROUP_MEMBERS);
    assert_eq!(chat.max_rounds(), MAX_GROUP_ROUNDS);
    assert_eq!(chat.state(), GroupState::Lobby);
    assert_eq!(chat.round(), 0);
    assert!(chat.is_empty());
    assert_eq!(chat.active_count(), MAX_GROUP_MEMBERS);
}

#[test]
fn start_requires_two_active_members_and_only_from_the_lobby() {
    let chat = room();
    assert_eq!(chat.state(), GroupState::Lobby);
    assert!(chat.current_speaker().is_none());
    assert!(chat.last_message().is_none());

    let mut chat = talking();
    assert_eq!(chat.state(), GroupState::Talking);
    assert_eq!(chat.round(), 1);
    assert_eq!(
        chat.current_speaker(),
        Some(&gid("ann")),
        "join order decides"
    );
    assert_eq!(MIN_GROUP_ACTIVE_MEMBERS, 2);

    let again = chat.start().expect_err("starting twice is refused");
    assert_eq!(again.code(), GroupErrorCode::NotLobby);

    // With one member muted there is nobody to answer: the room cannot start.
    let mut lonely = room();
    lonely
        .mute(&gid("ann"))
        .expect("a lobby member can be muted");
    lonely
        .mute(&gid("bob"))
        .expect("a lobby member can be muted");
    let refused = lonely.start().expect_err("a silent room cannot start");
    assert_eq!(refused.code(), GroupErrorCode::TooFewMembers);
    assert_eq!(lonely.state(), GroupState::Lobby);
}

#[test]
fn turns_rotate_over_the_active_members_in_join_order() {
    let mut chat = GroupChat::new(
        gid("tavern"),
        vec![member("ann"), member("bob"), member("cara")],
        3,
    )
    .expect("a valid room");
    chat.start().expect("three active members may start");

    let order = ["ann", "bob", "cara", "ann", "bob"];
    for (index, speaker) in order.iter().enumerate() {
        let current = chat.current_speaker().expect("the room is talking");
        assert_eq!(current.as_str(), *speaker, "turn {index}");
        chat.post(
            &gid(speaker),
            tick(u64::try_from(index).expect("fits")),
            "hello",
        )
        .expect("it is this member's turn");
    }

    let rounds: Vec<u32> = chat.messages().iter().map(GroupMessage::round).collect();
    assert_eq!(rounds, vec![1, 1, 1, 2, 2]);
    let sequences: Vec<u64> = chat.messages().iter().map(GroupMessage::seq).collect();
    assert_eq!(sequences, vec![0, 1, 2, 3, 4]);
    assert_eq!(
        chat.messages()[0].speaker(),
        &gid("ann"),
        "the message records who spoke"
    );
    assert_eq!(chat.messages()[0].tick(), tick(0));
    assert_eq!(chat.len(), 5);
    assert_eq!(chat.dropped(), 0);
    assert_eq!(chat.last_message().expect("messages exist").text(), "hello");
}

#[test]
fn a_muted_or_departed_member_cannot_speak_and_the_turn_moves_on() {
    let mut chat = talking();
    assert_eq!(chat.current_speaker(), Some(&gid("ann")));

    chat.mute(&gid("ann")).expect("the speaker can be muted");
    assert_eq!(
        chat.current_speaker(),
        Some(&gid("bob")),
        "muting the speaker passes the turn"
    );
    assert_eq!(chat.round(), 1, "the round does not change");
    assert_eq!(
        chat.member(&gid("ann"))
            .expect("ann is in the room")
            .state(),
        MemberState::Muted
    );

    let muted = chat
        .post(&gid("ann"), tick(1), "let me speak")
        .expect_err("a muted member cannot speak");
    assert_eq!(muted.code(), GroupErrorCode::MemberMuted);

    chat.leave(&gid("bob")).expect("the speaker can leave");
    assert_eq!(chat.state(), GroupState::Finished, "nobody is left to talk");
    assert_eq!(chat.current_speaker(), None);
    let left = chat
        .post(&gid("bob"), tick(2), "still here")
        .expect_err("a finished room refuses posts");
    assert_eq!(left.code(), GroupErrorCode::NotTalking);

    // Leaving while the room is talking but with somebody else left: the turn moves on, the room
    // keeps going.
    let mut chat = GroupChat::new(
        gid("tavern"),
        vec![member("ann"), member("bob"), member("cara")],
        3,
    )
    .expect("a valid room");
    chat.start().expect("three members may start");
    chat.leave(&gid("ann")).expect("the speaker can leave");
    assert_eq!(chat.state(), GroupState::Talking);
    assert_eq!(chat.current_speaker(), Some(&gid("bob")));
    let gone = chat
        .post(&gid("ann"), tick(1), "hello")
        .expect_err("a departed member cannot speak");
    assert_eq!(gone.code(), GroupErrorCode::MemberLeft);
}

#[test]
fn posting_validates_the_room_the_member_the_state_then_the_turn() {
    let mut lobby = room();
    let not_talking = lobby
        .post(&gid("ann"), tick(1), "hello")
        .expect_err("a lobby refuses posts");
    assert_eq!(not_talking.code(), GroupErrorCode::NotTalking);

    let mut chat = talking();
    let unknown = chat
        .post(&gid("zoe"), tick(1), "hello")
        .expect_err("an unknown speaker is refused");
    assert_eq!(unknown.code(), GroupErrorCode::UnknownMember);

    let not_your_turn = chat
        .post(&gid("bob"), tick(1), "hello")
        .expect_err("bob is not the current speaker");
    assert_eq!(not_your_turn.code(), GroupErrorCode::NotYourTurn);
    assert!(chat.is_empty(), "a refused post adds nothing");

    // The text is checked last: a muted member with an oversized text hears about the mute.
    chat.mute(&gid("ann")).expect("the speaker can be muted");
    let muted_before_text = chat
        .post(&gid("ann"), tick(2), "x".repeat(MAX_GROUP_TEXT_BYTES + 1))
        .expect_err("a muted member cannot speak");
    assert_eq!(muted_before_text.code(), GroupErrorCode::MemberMuted);
}

#[test]
fn post_text_is_validated() {
    let cases: Vec<(String, GroupErrorCode)> = vec![
        (String::new(), GroupErrorCode::EmptyText),
        (
            "t".repeat(MAX_GROUP_TEXT_BYTES + 1),
            GroupErrorCode::FieldTooLong,
        ),
        ("a\u{7}b".to_owned(), GroupErrorCode::ControlCharacter),
        (
            "<script>alert(1)</script>".to_owned(),
            GroupErrorCode::ForbiddenMarkup,
        ),
    ];
    for (index, (text, expected)) in cases.into_iter().enumerate() {
        let mut chat = talking();
        let error = chat
            .post(&gid("ann"), tick(1), text)
            .expect_err(&format!("case {index} was accepted"));
        assert_eq!(error.code(), expected, "case {index}");
        assert!(chat.is_empty(), "case {index} stored nothing");
    }

    // Exactly at the limit is accepted.
    let mut chat = talking();
    chat.post(&gid("ann"), tick(1), "t".repeat(MAX_GROUP_TEXT_BYTES))
        .expect("a message exactly at the limit is accepted");
    assert_eq!(
        chat.last_message().expect("one message").text().len(),
        MAX_GROUP_TEXT_BYTES
    );
}

#[test]
fn the_message_log_is_bounded() {
    // Five members and the maximum number of rounds is more turns than the log can hold.
    let mut chat = GroupChat::new(
        gid("fair"),
        (0..5).map(|index| member(&format!("m{index}"))).collect(),
        MAX_GROUP_ROUNDS,
    )
    .expect("a valid room");
    chat.start().expect("five active members may start");

    let mut posted = 0_usize;
    while chat.state() == GroupState::Talking {
        let speaker = chat
            .current_speaker()
            .expect("a talking room has a speaker")
            .clone();
        chat.post(&speaker, tick(u64::try_from(posted).expect("fits")), "hi")
            .expect("it is this member's turn");
        posted += 1;
        assert!(posted < 10_000, "the machine must terminate");
    }

    assert_eq!(chat.state(), GroupState::Finished);
    assert_eq!(posted, 5 * MAX_GROUP_ROUNDS as usize);
    assert_eq!(chat.len(), MAX_GROUP_MESSAGES, "the log is capped");
    assert_eq!(
        chat.dropped(),
        u64::try_from(posted - MAX_GROUP_MESSAGES).expect("fits"),
        "every eviction is counted"
    );
    assert_eq!(
        chat.messages()[0].seq(),
        u64::try_from(posted - MAX_GROUP_MESSAGES).expect("fits"),
        "the survivors are the newest messages"
    );
}

#[test]
fn the_room_finishes_after_the_round_budget() {
    let mut chat =
        GroupChat::new(gid("market"), vec![member("ann"), member("bob")], 3).expect("a valid room");
    chat.start().expect("two active members may start");

    for index in 0..6_u64 {
        let speaker = chat.current_speaker().expect("talking").clone();
        chat.post(&speaker, tick(index), "hi")
            .expect("turn order holds");
    }
    assert_eq!(chat.state(), GroupState::Finished);
    assert_eq!(chat.round(), 3, "the budget was not overrun");
    assert_eq!(chat.current_speaker(), None);
    assert_eq!(chat.len(), 6, "three rounds of two members");

    let after_finish = chat
        .post(&gid("ann"), tick(99), "one more")
        .expect_err("a finished room refuses posts");
    assert_eq!(after_finish.code(), GroupErrorCode::NotTalking);

    let muted = chat
        .mute(&gid("ann"))
        .expect_err("a finished room is closed");
    assert_eq!(muted.code(), GroupErrorCode::GroupFinished);
    let left = chat
        .leave(&gid("bob"))
        .expect_err("a finished room is closed");
    assert_eq!(left.code(), GroupErrorCode::GroupFinished);
    let joined = chat
        .join(member("zoe"))
        .expect_err("a finished room takes no members");
    assert_eq!(joined.code(), GroupErrorCode::GroupFinished);
}

#[test]
fn join_only_works_in_the_lobby_and_respects_the_roster_bound() {
    let mut chat = room();
    chat.join(member("cara"))
        .expect("the lobby accepts a third member");
    assert_eq!(chat.members().len(), 3);

    let duplicate = chat
        .join(member("ann"))
        .expect_err("a duplicate is refused");
    assert_eq!(duplicate.code(), GroupErrorCode::DuplicateMember);

    let mut full = GroupChat::new(
        gid("hall"),
        (0..MAX_GROUP_MEMBERS)
            .map(|index| member(&format!("m{index}")))
            .collect(),
        MAX_GROUP_ROUNDS,
    )
    .expect("a valid room");
    let too_many = full
        .join(member("late"))
        .expect_err("a full lobby is refused");
    assert_eq!(too_many.code(), GroupErrorCode::TooManyMembers);

    let mut talking = talking();
    let not_lobby = talking
        .join(member("cara"))
        .expect_err("a talking room takes no members");
    assert_eq!(not_lobby.code(), GroupErrorCode::NotLobby);
}

#[test]
fn close_ends_the_room_once() {
    let mut chat = talking();
    assert!(chat.close());
    assert_eq!(chat.state(), GroupState::Finished);
    assert!(chat.state().is_terminal());
    assert!(
        !chat.close(),
        "closing twice reports that it was already closed"
    );
    assert_eq!(chat.state(), GroupState::Finished);
}

#[test]
fn identifiers_and_names_are_validated() {
    let mut invalid: Vec<String> = vec![String::new(), "Market".to_owned(), "_leading".to_owned()];
    invalid.push("a".repeat(MAX_GROUP_ID_BYTES + 1));
    for raw in &invalid {
        let error = GroupId::new(raw.as_str()).expect_err(&format!("{raw} was accepted"));
        assert_eq!(error.code(), GroupErrorCode::InvalidId, "raw={raw}");
    }
    assert_eq!(gid("market-1").as_str(), "market-1");

    for blank in [String::new(), "   ".to_owned()] {
        let error = GroupMember::new(gid("ann"), blank).expect_err("a blank name is refused");
        assert_eq!(error.code(), GroupErrorCode::EmptyName);
    }
    let long = GroupMember::new(gid("ann"), "n".repeat(MAX_GROUP_NAME_BYTES + 1))
        .expect_err("an oversized name is refused");
    assert_eq!(long.code(), GroupErrorCode::FieldTooLong);

    assert_eq!(member("ann").name(), "ann the being");
    assert_eq!(member("ann").state(), MemberState::Active);
    for state in MemberState::ALL {
        assert!(!state.as_str().is_empty());
    }
    for state in GroupState::ALL {
        assert!(!state.as_str().is_empty());
    }
    assert!(!GroupState::Lobby.is_terminal());
    assert!(!GroupState::Talking.is_terminal());
    assert!(GroupState::Finished.is_terminal());
}

#[test]
fn every_error_code_is_reachable() {
    let mut seen: BTreeSet<GroupErrorCode> = BTreeSet::new();
    let mut record = |label: &'static str, error: GroupError| {
        seen.insert(error.code());
        let _ = label;
    };

    record(
        "invalid id",
        GroupId::new("Market").expect_err("invalid id"),
    );
    record(
        "empty name",
        GroupMember::new(gid("ann"), " ").expect_err("empty name"),
    );
    record(
        "too many members",
        GroupChat::new(
            gid("hall"),
            (0..MAX_GROUP_MEMBERS + 1)
                .map(|index| member(&format!("m{index}")))
                .collect(),
            MAX_GROUP_ROUNDS,
        )
        .expect_err("oversized roster"),
    );

    let mut silent = room();
    silent.mute(&gid("ann")).expect("mute");
    silent.mute(&gid("bob")).expect("mute");
    record(
        "too few members",
        silent.start().expect_err("a silent room cannot start"),
    );

    record(
        "duplicate member",
        GroupChat::new(gid("market"), vec![member("ann"), member("ann")], 2)
            .expect_err("duplicate"),
    );
    record(
        "unknown member",
        talking()
            .post(&gid("zoe"), tick(1), "hi")
            .expect_err("unknown speaker"),
    );

    let mut departed = talking();
    departed.leave(&gid("bob")).expect("leave");
    record(
        "member left",
        departed
            .post(&gid("bob"), tick(1), "hi")
            .expect_err("departed speaker"),
    );

    let mut muted = talking();
    muted.mute(&gid("ann")).expect("mute the speaker");
    record(
        "member muted",
        muted
            .post(&gid("ann"), tick(1), "hi")
            .expect_err("muted speaker"),
    );

    let mut lobby = room();
    lobby.start().expect("start once");
    record("not lobby", lobby.start().expect_err("start twice"));

    record(
        "not talking",
        room()
            .post(&gid("ann"), tick(1), "hi")
            .expect_err("lobby post"),
    );
    record(
        "not your turn",
        talking()
            .post(&gid("bob"), tick(1), "hi")
            .expect_err("out of turn"),
    );
    record(
        "invalid rounds",
        GroupChat::new(gid("market"), vec![member("ann")], 0).expect_err("invalid rounds"),
    );
    record(
        "empty text",
        talking()
            .post(&gid("ann"), tick(1), "")
            .expect_err("empty text"),
    );
    record(
        "field too long",
        talking()
            .post(&gid("ann"), tick(1), "t".repeat(MAX_GROUP_TEXT_BYTES + 1))
            .expect_err("oversized text"),
    );
    record(
        "control character",
        talking()
            .post(&gid("ann"), tick(1), "a\u{7}b")
            .expect_err("control character"),
    );
    record(
        "forbidden markup",
        talking()
            .post(&gid("ann"), tick(1), "<script>alert(1)</script>")
            .expect_err("forbidden markup"),
    );

    let mut finished = talking();
    finished.close();
    record(
        "group finished",
        finished.mute(&gid("ann")).expect_err("closed room"),
    );

    let all: BTreeSet<GroupErrorCode> = GroupErrorCode::ALL.iter().copied().collect();
    assert_eq!(seen, all, "every declared code is reachable");
    assert_eq!(all.len(), 17);
}
