//! The committed golden must stay in step with the kernel.
//!
//! `kernel-vectors --check` is the command a CI job runs; this test makes the same
//! assertion part of `cargo test`, so a drifting golden fails locally before anyone
//! pushes. It also pins the two file properties that silently break cross-platform
//! comparison: no byte order mark and no carriage returns.
//!
//! Three of these tests exist because the golden once contained lines with no space
//! before `=` (`rng.key.purpose_biome.u32= 1378395864`). The counter and the
//! duplicate-key check both looked for `" = "`, so those lines were invisible: the
//! reported total was 41 while the renderer emitted 44, and two content-identity pins
//! (the proposal hash and the snapshot payload hash) were among the uncounted. The
//! shape test below fails on any line the parser would skip.

use std::path::Path;

use kernel_vectors::{
    EXPECTED_VECTOR_COUNT, GOLDEN_HEADER, GOLDEN_RELATIVE_PATH, KEY_VALUE_SEPARATOR, count_vectors,
    parse_vector_line, render, render_with_count,
};

fn golden() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_RELATIVE_PATH);
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nRun `cargo run -p kernel-vectors -- --write` and commit the result.",
            path.display()
        )
    })
}

/// The `^[a-z0-9_.]+ = .+$` predicate, written without a regex dependency.
///
/// `.+` matches anything, so only the key has a character class and the value merely
/// has to be non-empty; splitting on the first separator is exactly `split_once`.
fn is_well_formed_vector(line: &str) -> bool {
    let Some((key, value)) = line.split_once(KEY_VALUE_SEPARATOR) else {
        return false;
    };
    !key.is_empty()
        && !value.is_empty()
        && key.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'.'
        })
}

fn vector_keys(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| parse_vector_line(line).map(|(key, _)| key))
        .collect()
}

#[test]
fn committed_golden_matches_the_kernel() {
    let committed = golden();
    let actual = render();
    assert_eq!(
        committed, actual,
        "the committed kernel vector golden drifted from the kernel output;\n\
         regenerate with `cargo run -p kernel-vectors -- --write` only if the change is intended"
    );
}

#[test]
fn every_golden_line_is_a_well_formed_vector() {
    let committed = golden();
    let mut checked = 0;
    for (index, line) in committed.lines().enumerate() {
        if line == GOLDEN_HEADER || line.trim().is_empty() {
            continue;
        }
        assert!(
            is_well_formed_vector(line),
            "golden line {} is not `key{KEY_VALUE_SEPARATOR}value` and would be skipped by the \
             counter and the duplicate-key check:\n  {line}",
            index + 1
        );
        checked += 1;
    }
    assert_eq!(
        checked, EXPECTED_VECTOR_COUNT,
        "every non-header line must be a vector line"
    );
}

#[test]
fn golden_vector_count_is_exact_and_no_line_is_skipped() {
    let committed = golden();

    // The number of literal separators is what the old counter used; it must equal
    // the number of parsed vectors, otherwise some line is in another shape.
    let separator_lines = committed
        .lines()
        .filter(|line| line.contains(KEY_VALUE_SEPARATOR))
        .count();
    assert_eq!(
        separator_lines, EXPECTED_VECTOR_COUNT,
        "expected exactly {EXPECTED_VECTOR_COUNT} lines containing {KEY_VALUE_SEPARATOR:?}, \
         found {separator_lines}"
    );

    let parsed = count_vectors(&committed);
    assert_eq!(
        parsed, separator_lines,
        "the parser and the separator predicate disagree: a line is not in the golden shape"
    );
    assert_eq!(
        parsed, EXPECTED_VECTOR_COUNT,
        "expected exactly {EXPECTED_VECTOR_COUNT} vectors, parsed {parsed}"
    );

    // The renderer counts what it emits; it must equal what the parser finds.
    let (rendered, emitted) = render_with_count();
    assert_eq!(
        emitted,
        count_vectors(&rendered),
        "the renderer emitted {emitted} vectors but only {} are in the golden shape",
        count_vectors(&rendered)
    );
    assert_eq!(emitted, EXPECTED_VECTOR_COUNT);
}

#[test]
fn content_identity_pins_are_present_by_name() {
    let committed = golden();
    let keys = vector_keys(&committed);
    for required in [
        "rng.key.purpose_biome.u32",
        "domain.envelope.proposal.blake3",
        "store.snapshot.payload_hash",
    ] {
        assert!(
            keys.contains(&required),
            "{required} is missing from the golden; it must be present as its own counted \
             vector line (it was once emitted as `{required}= value` and skipped)"
        );
    }
}

#[test]
fn golden_has_the_expected_shape() {
    let committed = golden();
    let lines: Vec<&str> = committed.lines().collect();
    assert_eq!(lines.first().copied(), Some(GOLDEN_HEADER));

    let vectors: Vec<&&str> = lines
        .iter()
        .filter(|line| line.contains(KEY_VALUE_SEPARATOR))
        .collect();
    assert_eq!(
        vectors.len(),
        EXPECTED_VECTOR_COUNT,
        "expected exactly {EXPECTED_VECTOR_COUNT} vectors, found {}",
        vectors.len()
    );

    for section in ["rng.", "math.", "domain.", "store."] {
        assert!(
            vectors.iter().any(|line| line.contains(section)),
            "no {section} vectors in the golden"
        );
    }
}

#[test]
fn golden_has_no_duplicate_keys() {
    let committed = golden();
    let mut keys = vector_keys(&committed);
    let total = keys.len();
    keys.sort_unstable();
    keys.dedup();
    // Duplicate keys would let one vector silently shadow another; comparing lengths
    // after the sort is the check, and `total` keeps the failure message concrete.
    assert_eq!(
        keys.len(),
        total,
        "duplicate vector keys in the golden: {} lines, {} distinct keys",
        total,
        keys.len()
    );
}

#[test]
fn golden_is_byte_stable_across_platforms() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_RELATIVE_PATH);
    let bytes = std::fs::read(&path).expect("golden file");

    assert!(
        !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        "the golden must not start with a UTF-8 byte order mark"
    );
    assert!(
        !bytes.contains(&b'\r'),
        "the golden must use LF line endings only: a CRLF checkout would make the \
         Linux and Windows baselines differ for reasons unrelated to the kernel"
    );
    assert!(bytes.ends_with(b"\n"), "the golden must end with a newline");
}

#[test]
fn render_is_reproducible_within_a_process() {
    assert_eq!(render(), render(), "render() must be a pure function");
}
