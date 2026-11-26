//! Cross-check 1 (§5.4 / task brief): `worldctl`'s generated world agrees with the frozen
//! golden file.
//!
//! `tests/world-golden/golden/world-golden.txt` is the repository's frozen record of what
//! the generator produced. It pins `blake3(postcard(WorldOutput))` per archetype and seed,
//! together with the layer summaries. If `worldctl` produced a *different* world from the
//! same recipe — a different content pack, a different generator version, an argument
//! dropped on the floor — the digest would differ and these tests would fail.
//!
//! The file is read from the repository, not copied: the path is
//! `env!("CARGO_MANIFEST_DIR")` plus three levels up (this crate lives in
//! `tools/dev/worldctl`), so the assertion cannot drift into agreeing with a fixture of
//! its own making. The assertion is deliberately exact: a mismatch is a finding to report,
//! never something to loosen.

use std::path::PathBuf;

use world_gen::Archetype;

// `support` is shared with `tests/cli.rs`, which uses more of it than this file does.
#[allow(dead_code)]
mod support;

/// The golden file, relative to this crate's manifest directory.
const GOLDEN_RELATIVE: &str = "../../../tests/world-golden/golden/world-golden.txt";

/// The ` = ` separator the golden writer uses (`KEY_VALUE_SEPARATOR`).
const SEPARATOR: &str = " = ";

/// `world.<archetype>.<16-lowercase-hex-seed>.output_blake3`.
const DIGEST_SUFFIX: &str = "output_blake3";

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_RELATIVE)
}

/// Every `key = value` line of the golden file, key and value trimmed-together as written.
fn golden_entries() -> Vec<(String, String)> {
    let path = golden_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("could not read the golden file {}: {error}", path.display())
    });
    let mut entries = Vec::new();
    for line in text.lines() {
        if line.starts_with("world-golden ") || line.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once(SEPARATOR) else {
            panic!("golden line is not `key{SEPARATOR}value`: {line:?}");
        };
        entries.push((key.trim().to_owned(), value.trim().to_owned()));
    }
    entries
}

/// The pinned digest for one archetype/seed pair.
fn golden_digest(archetype: &str, seed: u64) -> String {
    let key = format!("world.{archetype}.{seed:016x}.{DIGEST_SUFFIX}");
    golden_entries()
        .into_iter()
        .find(|(candidate, _)| *candidate == key)
        .map(|(_, value)| value)
        .unwrap_or_else(|| panic!("the golden file has no line for {key}"))
}

/// A pinned non-digest summary, e.g. `biosphere` or `civilization`.
fn golden_summary(archetype: &str, seed: u64, field: &str) -> String {
    let key = format!("world.{archetype}.{seed:016x}.{field}");
    golden_entries()
        .into_iter()
        .find(|(candidate, _)| *candidate == key)
        .map(|(_, value)| value)
        .unwrap_or_else(|| panic!("the golden file has no line for {key}"))
}

/// `blake3(postcard(WorldOutput))` computed directly, bypassing `world_store::Codec`.
///
/// This is the independent path: it uses this crate's own pinned `postcard` dev-dependency
/// and `blake3`, so it cannot silently inherit a bug from the codec the CLI uses.
fn direct_digest(output: &world_gen::WorldOutput) -> String {
    let bytes = postcard::to_allocvec(output).expect("WorldOutput is postcard-encodable");
    blake3::hash(&bytes).to_hex().to_string()
}

/// `<species_count>,<sapients>,<zones>` — the golden writer's L4 shape.
fn biosphere_summary(output: &world_gen::WorldOutput) -> String {
    format!(
        "species_count={},sapients={},zones={}",
        output.biosphere.species_count,
        output.biosphere.sapient_species.len(),
        output.biosphere.zones.len()
    )
}

/// `<society>,<population>,<tech>` — the golden writer's L5 shape.
fn civilization_summary(output: &world_gen::WorldOutput) -> String {
    format!(
        "society={},population={},tech={}",
        output.civilization.society.is_some(),
        output.civilization.population(),
        output.civilization.technology.max_level
    )
}

/// `<events>,<fate_anchors>` — the golden writer's L6 shape.
fn narrative_summary(output: &world_gen::WorldOutput) -> String {
    format!(
        "events={},fate_anchors={}",
        output.narrative.event_count, output.narrative.fate_anchor_count
    )
}

#[test]
fn the_golden_file_is_where_the_task_says_it_is() {
    let path = golden_path();
    assert!(
        path.is_file(),
        "the golden file must be readable at {} (CARGO_MANIFEST_DIR + {GOLDEN_RELATIVE})",
        path.display()
    );
    let entries = golden_entries();
    assert!(
        entries.len() > 30,
        "the golden file should pin dozens of values, found {}",
        entries.len()
    );
}

#[test]
fn realistic_earth_seed_one_matches_the_golden_digest() {
    let generated =
        worldctl::world::generate(Archetype::RealisticEarth, 1, None).expect("generates");
    let expected = golden_digest("realistic_earth", 1);
    assert_eq!(
        worldctl::world::digest_hex(&generated.digest),
        expected,
        "worldctl's blake3(postcard(WorldOutput)) for realistic_earth/1 disagrees with the golden file"
    );
    // The same value by a different route, so the agreement is not an artefact of the codec.
    assert_eq!(direct_digest(&generated.output), expected);
}

#[test]
fn every_golden_world_agrees_with_worldctl() {
    // Share one parse of the file across all 33 pinned worlds.
    let entries = golden_entries();
    let digests: Vec<(String, String)> = entries
        .iter()
        .filter(|(key, _)| key.ends_with(DIGEST_SUFFIX))
        .cloned()
        .collect();
    assert_eq!(digests.len(), 33, "the golden file pins 33 worlds");

    let mut checked = 0_usize;
    for (key, expected) in digests {
        // `world.<archetype>.<seed>.<field>`
        let parts: Vec<&str> = key.split('.').collect();
        let [_, archetype, seed, _field] = parts.as_slice() else {
            panic!("unexpected golden key shape: {key}");
        };
        let seed = u64::from_str_radix(seed, 16)
            .unwrap_or_else(|error| panic!("golden seed {seed:?} is not hex: {error}"));
        let archetype = worldctl::world::parse_archetype(archetype)
            .unwrap_or_else(|error| panic!("golden archetype {archetype:?} is not legal: {error}"));

        let generated = worldctl::world::generate(archetype, seed, None)
            .unwrap_or_else(|error| panic!("could not generate {key}: {error}"));
        assert_eq!(
            worldctl::world::digest_hex(&generated.digest),
            expected,
            "digest mismatch for {key}"
        );
        assert_eq!(
            direct_digest(&generated.output),
            expected,
            "codec mismatch for {key}"
        );

        let name = archetype.as_str();
        assert_eq!(
            generated.output.generator_version.get().to_string(),
            golden_summary(name, seed, "generator_version"),
            "generator_version mismatch for {key}"
        );
        assert_eq!(
            generated.output.dataset_version.get().to_string(),
            golden_summary(name, seed, "dataset_version"),
            "dataset_version mismatch for {key}"
        );
        assert_eq!(
            biosphere_summary(&generated.output),
            golden_summary(name, seed, "biosphere"),
            "biosphere mismatch for {key}"
        );
        assert_eq!(
            civilization_summary(&generated.output),
            golden_summary(name, seed, "civilization"),
            "civilization mismatch for {key}"
        );
        assert_eq!(
            narrative_summary(&generated.output),
            golden_summary(name, seed, "narrative"),
            "narrative mismatch for {key}"
        );
        assert_eq!(
            format!("edges={}", generated.output.feedback.len()),
            golden_summary(name, seed, "feedback"),
            "feedback mismatch for {key}"
        );
        checked += 1;
    }
    assert_eq!(checked, 33);
}

#[test]
fn the_cli_reports_the_golden_digest() {
    // The same cross-check through the real binary: what `new` prints on stdout must be the
    // pinned value, so the agreement is a property of the shipped CLI, not just of a helper.
    let sandbox = support::Sandbox::new("golden");
    let run = support::worldctl(&[
        "new",
        "--world-dir",
        &sandbox.world_arg(),
        "--seed",
        "1",
        "--archetype",
        "realistic_earth",
    ]);
    assert_eq!(run.code, 0, "new failed: {}", run.stderr);
    let line = run.single();
    assert_eq!(
        line["output_blake3"].as_str(),
        Some(golden_digest("realistic_earth", 1).as_str()),
        "the CLI printed a digest that disagrees with the golden file"
    );
}
