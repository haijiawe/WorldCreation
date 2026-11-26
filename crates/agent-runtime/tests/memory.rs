//! Batch-2 acceptance tests for `agent-runtime::memory` (contract `JOB-0011` §8.5 proofs 5-7).
//!
//! The memory is a bounded log with a content digest: bounded so a long session cannot grow it
//! without limit, digests so a planner can be handed "what the agent remembers" as one stable
//! value. There is no clock here — every record carries the `Tick` it was told.

mod common;

use agent_runtime::{MEMORY_CAP, MEMORY_TEXT_MAX_BYTES, MemoryKind, MemoryRecord, MemoryStore};

fn hex(digest: [u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for byte in digest {
        // Writing to a String cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The digest of an empty store is the hash of zero bytes — distinguishable from "a record that
/// happens to be blank". BLAKE3's digest of the empty input is a published constant.
#[test]
fn an_empty_store_has_the_empty_digest_and_no_records() {
    let store = MemoryStore::new();

    assert_eq!(store.len(), 0);
    assert!(store.is_empty());
    assert!(store.recent(None, 10).is_empty());
    assert_eq!(
        hex(store.digest()),
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        "an empty store must digest to BLAKE3 of zero bytes"
    );
    assert_eq!(MemoryStore::default(), store);
    assert_eq!(MemoryStore::new().digest(), store.digest());
}

/// Proof 5: pushing more than the capacity evicts the oldest records, never the newest, and the
/// sequence numbers keep counting without gaps or reuse.
#[test]
fn the_oldest_records_are_evicted_at_capacity() {
    let mut store = MemoryStore::new();
    let total = MEMORY_CAP + 10;
    for index in 0..total {
        let returned = store.push(common::tick(index as u64), MemoryKind::Observation, "note");
        assert_eq!(
            returned.sequence,
            index as u64 + 1,
            "sequence starts at 1 and counts every push"
        );
        assert_eq!(
            store.len(),
            (index + 1).min(MEMORY_CAP),
            "the store grows to the cap and then stays there"
        );
    }

    assert_eq!(store.len(), MEMORY_CAP, "the store is bounded");

    let all = store.recent(None, MEMORY_CAP);
    assert_eq!(all.len(), MEMORY_CAP);

    let sequences: Vec<u64> = all.iter().rev().map(|record| record.sequence).collect();
    assert_eq!(
        sequences.first().copied(),
        Some(11),
        "the oldest 10 are gone"
    );
    assert_eq!(
        sequences.last().copied(),
        Some(total as u64),
        "the newest is kept"
    );
    assert_eq!(
        sequences[0] + (sequences.len() as u64) - 1,
        sequences[sequences.len() - 1],
        "sequences are contiguous: no gaps, no reuse"
    );
    assert!(!sequences.contains(&10), "record 10 must have been evicted");
    assert!(sequences.contains(&11), "record 11 is the new oldest");

    // Newest first, and the newest one is the last thing pushed.
    assert_eq!(store.recent(None, 1)[0].sequence, total as u64);
    assert_eq!(
        store.recent(None, 1)[0].tick,
        common::tick(total as u64 - 1)
    );
}

/// `push` returns exactly what it stored, including a truncated body.
#[test]
fn push_returns_the_stored_record() {
    let mut store = MemoryStore::new();
    let long = "x".repeat(MEMORY_TEXT_MAX_BYTES + 40);

    let returned = store.push(common::tick(7), MemoryKind::Decision, &long);

    assert_eq!(returned.text.len(), MEMORY_TEXT_MAX_BYTES);
    assert_eq!(returned.sequence, 1);
    assert_eq!(returned.tick, common::tick(7));
    assert_eq!(returned.kind, MemoryKind::Decision);
    let stored = store.recent(None, 1);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0], &returned);
    assert_eq!(
        *stored[0],
        MemoryRecord {
            sequence: 1,
            tick: common::tick(7),
            kind: MemoryKind::Decision,
            text: long[..MEMORY_TEXT_MAX_BYTES].to_owned(),
        }
    );
}

/// Proof 6, ASCII half: over-long text is cut to the byte limit, exactly.
#[test]
fn ascii_text_is_truncated_to_the_byte_limit() {
    let mut store = MemoryStore::new();
    let long = "a".repeat(MEMORY_TEXT_MAX_BYTES + 88);

    let returned = store.push(common::tick(1), MemoryKind::Observation, &long);

    assert_eq!(long.len(), 600);
    assert_eq!(returned.text.len(), 512);
    assert_eq!(returned.text, "a".repeat(MEMORY_TEXT_MAX_BYTES));
}

/// Proof 6, multi-byte half: a cut that would split a character walks back to the previous
/// boundary. 200 CJK characters are 600 bytes; a naive 512-byte slice would end inside a
/// character, so the correct answer is 510 bytes / 170 characters.
#[test]
fn multi_byte_text_is_truncated_on_a_character_boundary() {
    let mut store = MemoryStore::new();
    let original = "汉".repeat(200);
    assert_eq!(original.len(), 600, "three bytes per character");
    assert_eq!(original.chars().count(), 200);
    assert!(
        !original.is_char_boundary(MEMORY_TEXT_MAX_BYTES),
        "the byte limit lands inside a character, so the cut must move"
    );
    assert!(original.is_char_boundary(510));

    let returned = store.push(common::tick(2), MemoryKind::Observation, &original);

    // Printed evidence for the acceptance report: run with `--nocapture` to see it.
    println!(
        "CJK truncation: original {} bytes / {} chars -> stored {} bytes / {} chars",
        original.len(),
        original.chars().count(),
        returned.text.len(),
        returned.text.chars().count()
    );
    println!(
        "char boundary at 512: {} | at 510: {} | stored end {}",
        original.is_char_boundary(MEMORY_TEXT_MAX_BYTES),
        original.is_char_boundary(510),
        returned.text.is_char_boundary(returned.text.len())
    );

    assert_eq!(
        returned.text.len(),
        510,
        "the cut walked back from 512 to 510 bytes"
    );
    assert_eq!(
        returned.text.chars().count(),
        170,
        "170 whole characters survive"
    );
    assert_eq!(returned.text, "汉".repeat(170));
    assert!(
        returned.text.is_char_boundary(returned.text.len()),
        "the stored text is valid UTF-8 ending on a boundary"
    );
}

/// Proof 6, mixed half: an ASCII prefix plus one wide character. A naive slice at the limit would
/// split the wide character; the walk-back leaves the prefix untouched.
#[test]
fn a_truncation_that_would_split_a_trailing_wide_character_walks_back() {
    let mut store = MemoryStore::new();
    let original = format!("{}{}", "a".repeat(511), "汉");
    assert_eq!(original.len(), 514);

    let returned = store.push(common::tick(3), MemoryKind::Observation, &original);

    assert_eq!(returned.text.len(), 511);
    assert_eq!(returned.text, "a".repeat(511));
    assert!(
        !returned.text.contains('汉'),
        "the split character is dropped whole"
    );
}

/// Exactly at the limit is kept whole; one byte over is cut. The boundary is inclusive.
#[test]
fn text_at_the_limit_is_kept_whole() {
    let mut store = MemoryStore::new();
    let exact = "b".repeat(MEMORY_TEXT_MAX_BYTES);
    let kept = store.push(common::tick(1), MemoryKind::Advice, &exact);
    assert_eq!(kept.text, exact);

    let one_more = "c".repeat(MEMORY_TEXT_MAX_BYTES + 1);
    let cut = store.push(common::tick(2), MemoryKind::Advice, &one_more);
    assert_eq!(cut.text.len(), MEMORY_TEXT_MAX_BYTES);
    assert_eq!(cut.text, "c".repeat(MEMORY_TEXT_MAX_BYTES));
}

/// Proof 7: the digest is stable across identical stores and changes when text, kind or tick
/// changes. Each of the three changes is asserted separately.
#[test]
fn the_digest_is_stable_and_covers_text_kind_and_tick() {
    let mut first = MemoryStore::new();
    first.push(
        common::tick(10),
        MemoryKind::Observation,
        "the door is locked",
    );
    first.push(
        common::tick(11),
        MemoryKind::Denial,
        "spawn_entity was refused",
    );

    let mut second = MemoryStore::new();
    second.push(
        common::tick(10),
        MemoryKind::Observation,
        "the door is locked",
    );
    second.push(
        common::tick(11),
        MemoryKind::Denial,
        "spawn_entity was refused",
    );

    let digest = first.digest();
    assert_eq!(
        digest,
        first.digest(),
        "the same store digests the same twice"
    );
    assert_eq!(digest, second.digest(), "equal stores digest equally");

    // 1. Changing a text changes the digest.
    let mut text_changed = MemoryStore::new();
    text_changed.push(
        common::tick(10),
        MemoryKind::Observation,
        "the door is open",
    );
    text_changed.push(
        common::tick(11),
        MemoryKind::Denial,
        "spawn_entity was refused",
    );
    assert_ne!(digest, text_changed.digest(), "text must be covered");

    // 2. Changing a kind changes the digest (same text, same ticks).
    let mut kind_changed = MemoryStore::new();
    kind_changed.push(common::tick(10), MemoryKind::Decision, "the door is locked");
    kind_changed.push(
        common::tick(11),
        MemoryKind::Denial,
        "spawn_entity was refused",
    );
    assert_ne!(digest, kind_changed.digest(), "kind must be covered");

    // 3. Changing a tick changes the digest (same text, same kinds).
    let mut tick_changed = MemoryStore::new();
    tick_changed.push(
        common::tick(12),
        MemoryKind::Observation,
        "the door is locked",
    );
    tick_changed.push(
        common::tick(11),
        MemoryKind::Denial,
        "spawn_entity was refused",
    );
    assert_ne!(digest, tick_changed.digest(), "tick must be covered");

    // And eviction changes it: the digest covers what is *stored*, not what was ever pushed.
    let mut evicted = MemoryStore::new();
    for index in 0..=MEMORY_CAP {
        evicted.push(common::tick(index as u64), MemoryKind::Observation, "noise");
    }
    let before = evicted.digest();
    evicted.push(common::tick(999), MemoryKind::Reflection, "one more");
    assert_ne!(before, evicted.digest(), "eviction must change the digest");
}

/// Record order and filtering: newest first, filtered by kind when asked, and `limit` is honest.
#[test]
fn recent_is_newest_first_and_filters_by_kind() {
    let mut store = MemoryStore::new();
    for index in 0..5 {
        store.push(common::tick(index), MemoryKind::Observation, "seen");
        store.push(common::tick(index), MemoryKind::Decision, "chose");
    }

    let newest = store.recent(None, 3);
    assert_eq!(newest.len(), 3);
    assert_eq!(newest[0].sequence, 10);
    assert_eq!(newest[1].sequence, 9);
    assert_eq!(newest[2].sequence, 8);

    let decisions = store.recent(Some(MemoryKind::Decision), 10);
    assert_eq!(decisions.len(), 5);
    assert!(
        decisions
            .iter()
            .all(|record| record.kind == MemoryKind::Decision)
    );
    assert_eq!(
        decisions
            .iter()
            .map(|record| record.sequence)
            .collect::<Vec<_>>(),
        vec![10, 8, 6, 4, 2],
        "filtered newest first"
    );

    assert!(store.recent(None, 0).is_empty(), "a limit of zero is zero");
    assert_eq!(store.recent(None, 100).len(), store.len());
    assert!(store.recent(Some(MemoryKind::Advice), 10).is_empty());
}

/// The five kinds are distinct bytes, so the digest cannot confuse them, and `as_str` is stable.
#[test]
fn kinds_have_distinct_codes_and_names() {
    let kinds = MemoryKind::ALL;
    assert_eq!(kinds.len(), 5);

    let mut codes: Vec<u8> = kinds.iter().map(|kind| kind.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), 5, "each kind has its own byte");

    let mut names: Vec<&str> = kinds.iter().map(|kind| kind.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 5, "each kind has its own name");
    assert_eq!(MemoryKind::Observation.code(), 1);
    assert_eq!(MemoryKind::Reflection.code(), 5);
    assert_eq!(MemoryKind::Denial.as_str(), "denial");
}
