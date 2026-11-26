//! Tests over the committed golden file and over the renderer that produces it.
//!
//! These are the assertions that give the file its teeth: a golden that is only
//! compared by `--check` in CI is one careless `--write` away from being no pin at
//! all, so the shape, ordering and hygiene of the file are asserted here too.

use std::collections::BTreeSet;
use std::fs;

use world_gen::{Archetype, WorldGenInput, WorldOutput, WorldRecipe, WorldSeed, generate};
use world_golden::{
    ALL_COUNT_KEY, ARCHETYPE_COUNT, ARCHETYPE_COUNT_KEY, DATASET_CONTENT_HASH_KEY,
    EXPECTED_VECTOR_COUNT, GOLDEN_HEADER, PROVENANCE_RECORD_COUNT, RECORDS_PER_WORLD, SEED_COUNT,
    SEED_VALUES, SUMMARY_RECORD_COUNT, WORLD_COUNT, WORLD_FIELDS, archetype_names, count_vectors,
    golden_path, parse_vector_line, render, render_with_count,
};

/// The committed golden, or a message that says how to create it.
fn golden() -> String {
    let path = golden_path();
    fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nrun `cargo run --quiet -- --write` in tests/world-golden",
            path.display()
        )
    })
}

/// The vector lines of `text`, in file order.
fn vector_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.is_empty()).collect()
}

/// Whether `line` is `key = value` with a key the format allows.
///
/// The key charset is checked byte by byte instead of with a regex: one fewer
/// dependency, and the check reads as the format rule it enforces.
fn is_well_formed(line: &str) -> bool {
    let Some((key, value)) = parse_vector_line(line) else {
        return false;
    };
    let key_is_legal = key.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'.'
    });
    key_is_legal && !value.trim().is_empty() && value == value.trim()
}

/// The key of every vector line.
fn vector_keys(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(parse_vector_line)
        .map(|(key, _)| key)
        .collect()
}

/// `world.<archetype>.<seed>` prefixes in file order, without the provenance and
/// summary lines.
fn world_prefixes(text: &str) -> Vec<String> {
    vector_keys(text)
        .into_iter()
        .filter(|key| {
            !key.starts_with(ALL_COUNT_KEY)
                && !key.starts_with(ARCHETYPE_COUNT_KEY)
                && !key.starts_with(DATASET_CONTENT_HASH_KEY)
        })
        .map(|key| {
            let (world, rest) = key.split_once('.').expect("a key has at least one dot");
            assert_eq!(
                world, "world",
                "unexpected key outside the `world.` namespace"
            );
            let (archetype, rest) = rest.split_once('.').expect("a key has a seed");
            let (seed, _field) = rest.split_once('.').expect("a key has a field");
            format!("world.{archetype}.{seed}")
        })
        .collect()
}

#[test]
fn golden_matches_the_kernels() {
    let committed = golden();
    let rendered = render();
    if committed == rendered {
        return;
    }
    for (index, (golden_line, actual_line)) in committed.lines().zip(rendered.lines()).enumerate() {
        assert_eq!(
            golden_line,
            actual_line,
            "the golden and the generator disagree at line {} (1-based). Regenerating is only \
             correct after confirming the change is intentional: run `--write`, then put the diff \
             of golden/world-golden.txt in the commit message",
            index + 1
        );
    }
    panic!(
        "the golden and the generator have different lengths: {} lines vs {} lines, and the first \
         {} lines are identical",
        committed.lines().count(),
        rendered.lines().count(),
        committed.lines().count().min(rendered.lines().count())
    );
}

#[test]
fn golden_shape() {
    let text = golden();
    let lines = vector_lines(&text);
    assert_eq!(lines[0], GOLDEN_HEADER, "the first line must be the header");
    assert!(
        lines[1].starts_with(DATASET_CONTENT_HASH_KEY),
        "the provenance line must follow the header, found {:?}",
        lines[1]
    );
    assert_eq!(
        lines.len(),
        EXPECTED_VECTOR_COUNT + 1,
        "one header line plus {EXPECTED_VECTOR_COUNT} vectors"
    );
    assert_eq!(
        lines.len() - 1,
        PROVENANCE_RECORD_COUNT + WORLD_COUNT * RECORDS_PER_WORLD + SUMMARY_RECORD_COUNT
    );

    let all_count = format!("{ALL_COUNT_KEY} = {WORLD_COUNT}");
    let archetype_count = format!("{ARCHETYPE_COUNT_KEY} = {ARCHETYPE_COUNT}");
    assert!(lines.contains(&all_count.as_str()), "missing `{all_count}`");
    assert!(
        lines.contains(&archetype_count.as_str()),
        "missing `{archetype_count}`"
    );

    for name in archetype_names() {
        let prefix = format!("world.{name}.");
        let matching = lines
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .count();
        assert_eq!(
            matching,
            SEED_COUNT * RECORDS_PER_WORLD,
            "archetype `{name}` must have {SEED_COUNT} seeds x {RECORDS_PER_WORLD} records"
        );
    }
}

#[test]
fn no_duplicate_keys() {
    let text = golden();
    let mut seen = BTreeSet::new();
    for key in vector_keys(&text) {
        assert!(seen.insert(key), "duplicate key `{key}`");
    }
    assert_eq!(seen.len(), EXPECTED_VECTOR_COUNT);
}

#[test]
fn line_format_is_uniform() {
    let text = golden();
    let lines = vector_lines(&text);
    for (index, line) in lines.iter().enumerate().skip(1) {
        assert!(
            is_well_formed(line),
            "line {} is not `<key> = <value>`: {line:?}",
            index + 1
        );
        assert_eq!(
            *line,
            line.trim_end(),
            "line {} has trailing space",
            index + 1
        );
        assert!(
            !line.contains("  "),
            "line {} has a double space",
            index + 1
        );
    }
}

#[test]
fn file_hygiene() {
    let path = golden_path();
    let bytes =
        fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    assert!(
        !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        "the golden must not start with a UTF-8 BOM"
    );
    assert!(
        !bytes.contains(&b'\r'),
        "the golden must use LF line endings only"
    );
    assert!(
        bytes.ends_with(b"\n"),
        "the golden must end with a single LF"
    );
    assert!(
        !bytes.ends_with(b"\n\n"),
        "the golden must not end with a blank line"
    );
    assert!(
        bytes.iter().all(u8::is_ascii),
        "the golden is ASCII; a non-ASCII byte means a name leaked into it"
    );
}

#[test]
fn render_is_reproducible_within_a_process() {
    assert_eq!(render(), render(), "render() is not deterministic");
    let (first, first_count) = render_with_count();
    let (second, second_count) = render_with_count();
    assert_eq!(first, second);
    assert_eq!(first_count, second_count);
}

#[test]
fn render_with_count_agrees_with_the_parser() {
    let (text, emitted) = render_with_count();
    assert_eq!(
        emitted,
        count_vectors(&text),
        "the writer and the parser disagree about what a vector line is"
    );
    assert_eq!(emitted, EXPECTED_VECTOR_COUNT);
}

#[test]
fn committed_golden_contains_no_error_records() {
    let text = golden();
    let bad = text
        .lines()
        .find(|line| line.contains("ERROR:"))
        .map(str::to_owned);
    assert!(
        bad.is_none(),
        "the committed golden records a generation failure: {bad:?}\nthat combination must be fixed, \
         not committed as an expected error"
    );
}

#[test]
fn golden_is_sorted_by_archetype_then_seed() {
    let text = golden();
    let prefixes = world_prefixes(&text);
    assert_eq!(prefixes.len(), WORLD_COUNT * RECORDS_PER_WORLD);

    // Each world contributes seven consecutive lines with the same prefix.
    for chunk in prefixes.chunks(RECORDS_PER_WORLD) {
        assert!(
            chunk.iter().all(|prefix| prefix == &chunk[0]),
            "a world's records are not contiguous: {chunk:?}"
        );
    }

    let mut previous: Option<(&str, u64)> = None;
    for prefix in prefixes
        .chunks(RECORDS_PER_WORLD)
        .map(|chunk| chunk[0].as_str())
    {
        let rest = prefix
            .strip_prefix("world.")
            .expect("prefix starts with `world.`");
        let (archetype, seed) = rest
            .rsplit_once('.')
            .expect("prefix is `world.<archetype>.<seed>`");
        let seed = u64::from_str_radix(seed, 16).expect("seed is lowercase hex");
        if let Some((previous_archetype, previous_seed)) = previous {
            let ordered = previous_archetype < archetype
                || (previous_archetype == archetype && previous_seed < seed);
            assert!(
                ordered,
                "worlds are not sorted by archetype then seed: {previous_archetype}/{previous_seed:016x} \
                 before {archetype}/{seed:016x}"
            );
        }
        previous = Some((archetype, seed));
    }

    let lines = vector_lines(&text);
    let last_two = &lines[lines.len() - 2..];
    assert!(last_two[0].starts_with(ALL_COUNT_KEY));
    assert!(last_two[1].starts_with(ARCHETYPE_COUNT_KEY));
}

#[test]
fn every_archetype_and_seed_has_seven_records() {
    let text = golden();
    let keys: BTreeSet<&str> = vector_keys(&text).into_iter().collect();
    for name in archetype_names() {
        for raw_seed in SEED_VALUES {
            let prefix = format!("world.{}.{:016x}.", name, raw_seed);
            for field in WORLD_FIELDS {
                let key = format!("{prefix}{field}");
                assert!(
                    keys.contains(key.as_str()),
                    "missing `{key}` for archetype `{name}` seed {raw_seed:016x}"
                );
            }
            assert!(
                !keys.contains(format!("{prefix}extra").as_str()),
                "unexpected field after `{prefix}`"
            );
        }
    }
}

#[test]
fn dataset_content_hash_is_pinned() {
    let text = golden();
    let line = text
        .lines()
        .find(|line| line.starts_with(DATASET_CONTENT_HASH_KEY))
        .unwrap_or_else(|| panic!("the golden has no `{DATASET_CONTENT_HASH_KEY}` line"));
    let (_, value) = parse_vector_line(line).expect("the provenance line must be `key = value`");
    assert_eq!(
        value.len(),
        64,
        "a content_hash is a 64-digit hex digest: {value}"
    );
    assert!(
        value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "the content_hash must be lowercase hex: {value}"
    );

    let pack = world_content::ContentPack::embedded()
        .expect("the content pack compiled into this binary must load");
    assert_eq!(
        value,
        pack.content_hash(),
        "the golden pins the content pack `{}`, but this binary was built with `{}`; a content \
         change moves every world digest, so regenerate only after confirming the pack change is \
         intentional",
        value,
        pack.content_hash()
    );
}

#[test]
fn blake3_values_are_lowercase_hex_64() {
    let text = golden();
    for (key, value) in text.lines().filter_map(parse_vector_line) {
        if !key.ends_with(".output_blake3") {
            continue;
        }
        assert_eq!(
            value.len(),
            64,
            "`{key}` is not a BLAKE3 hex digest: {value}"
        );
        assert!(
            value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "`{key}` is not lowercase hex: {value}"
        );
    }
}

#[test]
fn summary_lines_report_the_expected_totals() {
    let text = golden();
    let lines = vector_lines(&text);
    assert_eq!(
        lines[lines.len() - 2],
        format!("{ALL_COUNT_KEY} = {WORLD_COUNT}")
    );
    assert_eq!(
        lines[lines.len() - 1],
        format!("{ARCHETYPE_COUNT_KEY} = {ARCHETYPE_COUNT}")
    );
    assert_eq!(
        world_prefixes(&text)
            .chunks(RECORDS_PER_WORLD)
            .map(|chunk| chunk[0].clone())
            .collect::<BTreeSet<_>>()
            .len(),
        WORLD_COUNT,
        "the summary line must count the worlds the file actually contains"
    );
}

/// The digest pin must survive a serde round trip through JSON.
///
/// `postcard` is not self-describing, so a `#[serde(skip)]`, a rename or a field
/// that only serialises in one direction changes the bytes while the JSON stays
/// plausible. Encoding through a JSON hop and back catches that class of bug
/// before the next golden write hides it.
#[test]
fn json_round_trip_preserves_the_postcard_pin() {
    let text = golden();
    for raw_seed in SEED_VALUES {
        let seed = WorldSeed::new(raw_seed).expect("golden seeds are non-zero");
        for archetype in Archetype::ALL {
            let mut recipe = WorldRecipe::new(seed);
            recipe.archetype = archetype;
            let output =
                generate(&WorldGenInput::new(recipe)).expect("every golden world must generate");
            let bytes = postcard::to_allocvec(&output).expect("a generated world must encode");

            let json = serde_json::to_string(&output).expect("a generated world must serialise");
            let via_json: WorldOutput =
                serde_json::from_str(&json).expect("a generated world must deserialise");
            let json_bytes =
                postcard::to_allocvec(&via_json).expect("a round-tripped world must encode");
            assert_eq!(
                bytes,
                json_bytes,
                "{} seed {raw_seed:016x}: a JSON round trip changed the postcard bytes",
                archetype.as_str()
            );

            let expected = format!(
                "world.{}.{:016x}.output_blake3 = {}",
                archetype.as_str(),
                raw_seed,
                blake3::hash(&bytes).to_hex()
            );
            assert!(
                text.lines().any(|line| line == expected),
                "{} seed {raw_seed:016x}: the golden does not pin this digest: {expected}",
                archetype.as_str()
            );
        }
    }
}
