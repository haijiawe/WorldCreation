//! Integration tests for the daily chronicle: CAP-078 (daily chronicle / log), pure-logic side.
//!
//! What is pinned:
//!
//! * facts are merged per tick, so one tick has one entry, whatever order the caller recorded them
//!   in — and inside an entry the facts sit in a canonical order, so a permutation of the same
//!   input produces the same bytes;
//! * both collections are bounded: [`MAX_CHRONICLE_ENTRIES`] ticks (the oldest is evicted and
//!   counted) and [`MAX_FACTS_PER_ENTRY`] facts per tick (the overflow is refused, not dropped);
//! * a subject-scoped chronicle refuses another subject's fact instead of silently mixing diaries;
//! * the window is half-open, so adjacent windows tile.

use std::collections::BTreeSet;

use agent_runtime::{
    ChronicleErrorCode, ChronicleSummary, ChronicleWindow, DailyChronicle, Fact, FactKind,
    MAX_CHRONICLE_ENTRIES, MAX_FACT_TEXT_BYTES, MAX_FACTS_PER_ENTRY,
};
use world_domain::{EntityId, EntityKind, Tick};

/// A tick from a plain number.
fn tick(value: u64) -> Tick {
    Tick::new(value)
}

/// A stable being id.
fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid being id")
}

/// A validated fact.
fn fact(at: u64, kind: FactKind, subject: EntityId, text: &str) -> Fact {
    Fact::new(tick(at), kind, subject, text).expect("a valid fact")
}

#[test]
fn facts_are_merged_per_tick_in_canonical_order() {
    let mut chronicle = DailyChronicle::new();
    for fact in [
        fact(1, FactKind::Speech, being(1), "b"),
        fact(1, FactKind::Action, being(2), "a"),
        fact(1, FactKind::Action, being(1), "z"),
        fact(1, FactKind::Action, being(1), "a"),
        fact(2, FactKind::Rest, being(1), "sleeps"),
    ] {
        chronicle.record(fact).expect("recording is accepted");
    }

    assert_eq!(chronicle.len(), 2, "two ticks, two entries");
    let first = chronicle.entry(tick(1)).expect("tick 1 holds an entry");
    assert_eq!(first.len(), 4);
    let kinds: Vec<FactKind> = first.facts().iter().map(Fact::kind).collect();
    assert_eq!(
        kinds,
        vec![
            FactKind::Action,
            FactKind::Action,
            FactKind::Action,
            FactKind::Speech
        ],
        "facts sit in declaration order of their kind"
    );
    assert_eq!(
        first.facts()[0].text(),
        "a",
        "within one kind and subject the text decides"
    );
    assert_eq!(first.facts()[1].text(), "z");
    assert_eq!(first.subjects(), vec![being(1), being(2)]);
    assert_eq!(first.count_of(FactKind::Action), 3);
    assert_eq!(first.count_of(FactKind::Speech), 1);
    assert_eq!(first.count_of(FactKind::Rest), 0);

    assert_eq!(chronicle.entry(tick(2)).expect("tick 2").len(), 1);
    assert!(chronicle.entry(tick(3)).is_none());
    assert_eq!(chronicle.entry(tick(2)).expect("tick 2").tick(), tick(2));
}

#[test]
fn recording_order_does_not_change_the_bytes() {
    let facts = [
        fact(4, FactKind::Trade, being(1), "sells bread"),
        fact(2, FactKind::Action, being(1), "walks"),
        fact(4, FactKind::Trade, being(2), "buys bread"),
        fact(2, FactKind::Speech, being(1), "greets"),
        fact(6, FactKind::Conflict, being(1), "argues"),
    ];

    let mut forward = DailyChronicle::new();
    for fact in &facts {
        forward.record(fact.clone()).expect("recording is accepted");
    }

    let mut backward = DailyChronicle::new();
    let mut reversed = facts.to_vec();
    reversed.reverse();
    for fact in reversed {
        backward.record(fact).expect("recording is accepted");
    }

    // A rotated permutation, to cover the "same set, different visit order" case as well.
    let mut rotated = DailyChronicle::new();
    for offset in 0..facts.len() {
        rotated
            .record(facts[(offset + 2) % facts.len()].clone())
            .expect("recording is accepted");
    }

    let encode = |chronicle: &DailyChronicle| {
        serde_json::to_string(chronicle).expect("a chronicle serialises")
    };
    assert_eq!(encode(&forward), encode(&backward));
    assert_eq!(encode(&forward), encode(&rotated));
    assert_eq!(forward.entries().len(), 3);
}

#[test]
fn entries_are_bounded_and_evict_the_oldest() {
    let mut chronicle = DailyChronicle::new();
    let total = MAX_CHRONICLE_ENTRIES + 1;
    for index in 0..total {
        let at = u64::try_from(index).expect("fits");
        chronicle
            .record(fact(at, FactKind::Action, being(1), "acts"))
            .expect("recording is accepted");
    }
    assert_eq!(chronicle.len(), MAX_CHRONICLE_ENTRIES);
    assert_eq!(chronicle.dropped(), 1);
    assert!(
        chronicle.entry(tick(0)).is_none(),
        "the oldest tick was the one evicted"
    );
    assert!(chronicle.entry(tick(1)).is_some());
    assert_eq!(
        chronicle
            .entries()
            .last()
            .expect("the chronicle is full")
            .tick(),
        tick(u64::try_from(total - 1).expect("fits"))
    );
}

#[test]
fn a_tick_holds_at_most_sixteen_facts() {
    let mut chronicle = DailyChronicle::new();
    for index in 0..MAX_FACTS_PER_ENTRY {
        chronicle
            .record(fact(7, FactKind::Action, being(1), &format!("act {index}")))
            .expect("the tick still has room");
    }
    let overflow = chronicle
        .record(fact(7, FactKind::Action, being(1), "one too many"))
        .expect_err("the seventeenth fact is refused");
    assert_eq!(overflow.code(), ChronicleErrorCode::TooManyFacts);
    assert_eq!(
        chronicle.entry(tick(7)).expect("tick 7").len(),
        MAX_FACTS_PER_ENTRY
    );
    assert_eq!(chronicle.len(), 1);
    assert_eq!(chronicle.dropped(), 0);

    // A different tick still has room: the bound is per tick, not per chronicle.
    chronicle
        .record(fact(8, FactKind::Action, being(1), "next tick"))
        .expect("another tick has its own budget");
    assert_eq!(chronicle.len(), 2);
}

#[test]
fn a_subject_scoped_chronicle_refuses_another_subject() {
    let mut chronicle = DailyChronicle::for_subject(being(1));
    assert_eq!(chronicle.subject(), Some(being(1)));
    chronicle
        .record(fact(1, FactKind::Action, being(1), "walks"))
        .expect("the chronicle's own subject is accepted");

    let refused = chronicle
        .record(fact(1, FactKind::Action, being(2), "walks"))
        .expect_err("another subject is refused");
    assert_eq!(refused.code(), ChronicleErrorCode::WrongSubject);
    assert_eq!(chronicle.len(), 1);
    assert_eq!(
        chronicle
            .entry(tick(1))
            .expect("tick 1")
            .count_of(FactKind::Action),
        1
    );
    assert_eq!(DailyChronicle::new().subject(), None);
}

#[test]
fn windows_are_half_open_and_summaries_aggregate() {
    let mut chronicle = DailyChronicle::new();
    chronicle
        .record(fact(1, FactKind::Action, being(1), "a"))
        .expect("accepted");
    chronicle
        .record(fact(2, FactKind::Speech, being(1), "b"))
        .expect("accepted");
    chronicle
        .record(fact(3, FactKind::Rest, being(1), "c"))
        .expect("accepted");

    let window = ChronicleWindow::new(tick(1), tick(3)).expect("a forward window is valid");
    assert!(window.contains(tick(1)));
    assert!(window.contains(tick(2)));
    assert!(!window.contains(tick(3)), "the end tick is excluded");
    assert_eq!(window.from(), tick(1));
    assert_eq!(window.to(), tick(3));

    let in_window = chronicle.entries_in(window);
    assert_eq!(in_window.len(), 2);
    assert_eq!(in_window[0].tick(), tick(1));
    assert_eq!(in_window[1].tick(), tick(2));

    let summary = chronicle.summary_in(window);
    assert_eq!(summary.entries, 2);
    assert_eq!(summary.facts, 2);
    assert_eq!(summary.count_of(FactKind::Action), 1);
    assert_eq!(summary.count_of(FactKind::Speech), 1);
    assert_eq!(summary.count_of(FactKind::Rest), 0);
    assert_eq!(
        summary.by_kind.len(),
        FactKind::ALL.len(),
        "every kind is reported, including the ones with no facts"
    );
    assert!(!summary.is_empty());

    let empty_window = ChronicleWindow::new(tick(10), tick(20)).expect("forward window");
    assert_eq!(
        chronicle.summary_in(empty_window),
        ChronicleSummary::empty()
    );
    assert!(chronicle.summary_in(empty_window).is_empty());

    let backwards =
        ChronicleWindow::new(tick(20), tick(10)).expect_err("a backwards window is refused");
    assert_eq!(backwards.code(), ChronicleErrorCode::BackwardsWindow);
}

#[test]
fn from_facts_builds_a_chronicle_without_recording() {
    let facts = vec![
        fact(2, FactKind::Action, being(1), "b"),
        fact(1, FactKind::Action, being(1), "a"),
        fact(2, FactKind::Speech, being(1), "c"),
    ];
    let chronicle = DailyChronicle::from_facts(&facts).expect("the facts are all valid");
    assert_eq!(chronicle.len(), 2);
    assert_eq!(chronicle.entry(tick(1)).expect("tick 1").len(), 1);
    assert_eq!(chronicle.entry(tick(2)).expect("tick 2").len(), 2);
    assert_eq!(chronicle.dropped(), 0);

    // The same facts are refused by a chronicle that covers another subject.
    let mut scoped = DailyChronicle::for_subject(being(9));
    scoped
        .record(fact(1, FactKind::Action, being(9), "own"))
        .expect("own subject");
    assert_eq!(scoped.len(), 1);
    let refused = scoped
        .record(fact(1, FactKind::Action, being(1), "elsewhere"))
        .expect_err("another subject is refused");
    assert_eq!(refused.code(), ChronicleErrorCode::WrongSubject);
}

#[test]
fn fact_text_is_validated() {
    let cases: Vec<(&'static str, String, ChronicleErrorCode)> = vec![
        ("blank", "   ".to_owned(), ChronicleErrorCode::EmptyText),
        (
            "oversized",
            "t".repeat(MAX_FACT_TEXT_BYTES + 1),
            ChronicleErrorCode::FieldTooLong,
        ),
        (
            "control",
            "a\u{7}b".to_owned(),
            ChronicleErrorCode::ControlCharacter,
        ),
        (
            "markup",
            "<script>alert(1)</script>".to_owned(),
            ChronicleErrorCode::ForbiddenMarkup,
        ),
    ];
    for (label, text, expected) in cases {
        let error = Fact::new(tick(1), FactKind::Action, being(1), text)
            .expect_err(&format!("case {label} was accepted"));
        assert_eq!(error.code(), expected, "case {label}");
    }

    // Exactly at the limit is accepted.
    let at_limit = Fact::new(
        tick(1),
        FactKind::Action,
        being(1),
        "t".repeat(MAX_FACT_TEXT_BYTES),
    )
    .expect("a fact exactly at the limit is accepted");
    assert_eq!(at_limit.text().len(), MAX_FACT_TEXT_BYTES);
}

#[test]
fn every_error_code_is_reachable() {
    let mut seen: BTreeSet<ChronicleErrorCode> = BTreeSet::new();

    for (text, expected) in [
        (String::new(), ChronicleErrorCode::EmptyText),
        (
            "t".repeat(MAX_FACT_TEXT_BYTES + 1),
            ChronicleErrorCode::FieldTooLong,
        ),
        ("a\u{7}b".to_owned(), ChronicleErrorCode::ControlCharacter),
        (
            "<script>alert(1)</script>".to_owned(),
            ChronicleErrorCode::ForbiddenMarkup,
        ),
    ] {
        let error =
            Fact::new(tick(1), FactKind::Action, being(1), text).expect_err("the fact is refused");
        assert_eq!(error.code(), expected);
        seen.insert(error.code());
    }

    let mut full = DailyChronicle::new();
    for index in 0..MAX_FACTS_PER_ENTRY {
        full.record(fact(1, FactKind::Action, being(1), &format!("act {index}")))
            .expect("room remains");
    }
    let too_many = full
        .record(fact(1, FactKind::Action, being(1), "one too many"))
        .expect_err("the seventeenth fact is refused");
    assert_eq!(too_many.code(), ChronicleErrorCode::TooManyFacts);
    seen.insert(too_many.code());

    let mut scoped = DailyChronicle::for_subject(being(1));
    let wrong_subject = scoped
        .record(fact(1, FactKind::Action, being(2), "elsewhere"))
        .expect_err("another subject is refused");
    assert_eq!(wrong_subject.code(), ChronicleErrorCode::WrongSubject);
    seen.insert(wrong_subject.code());

    let backwards =
        ChronicleWindow::new(tick(2), tick(1)).expect_err("a backwards window is refused");
    assert_eq!(backwards.code(), ChronicleErrorCode::BackwardsWindow);
    seen.insert(backwards.code());

    let all: BTreeSet<ChronicleErrorCode> = ChronicleErrorCode::ALL.iter().copied().collect();
    assert_eq!(seen, all, "every declared code is reachable");
    assert_eq!(all.len(), 7);
}
