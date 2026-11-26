//! Integration coverage for the CAP-097 fate-chart export.
//!
//! The unit tests inside `app_api::export::fate` drive the export through private
//! seams (`Budget`, the artifact verifier). These tests use only the *public* API
//! surface a host has: seed a real world through the real save sink, call
//! `app_api::export_fate_chart`, and assert about bytes on disk. If the module
//! boundary ever hides a needed fact, these fail where the unit tests cannot.
//!
//! The last test is the manual evidence run: when `WCE_FATE_EXPORT_DIR` names a
//! directory it exports there and leaves the artifact behind, so the tree and the
//! manifest can be inspected by a human instead of trusted from this process's
//! stdout. It returns early (passing) when the variable is unset, so a plain
//! `cargo test` writes nothing outside its own scratch directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::{FATE_EXPORT_KIND, FATE_EXPORT_SCHEMA_VERSION, export_fate_chart, sha256_hex};
use fate_engine::{CHART_SCHEMA_VERSION, ENGINE_VERSION};
use world_domain::{EntityId, EntityKind, Revision, Tick, WorldId, units::BasisPoints};
use world_sim::{Being, WorldSession, WorldState};
use world_store::{SqliteSaveSink, WorldPaths};

/// The world every test here exports from.
const WORLD_BYTE: u8 = 0x5a;

/// A unique scratch directory that deletes itself.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "app-api-fate-chart-export-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create scratch directory");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_BYTE; 16])
}

fn being_id() -> EntityId {
    EntityId::from_parts(EntityKind::Being, 7).expect("a being id")
}

fn a_being(id: EntityId, alive: bool) -> Being {
    Being {
        id,
        name: format!("being-{}", id.to_base32()),
        location: EntityId::from_parts(EntityKind::Location, 1).expect("a location id"),
        hunger: BasisPoints::new(1_000),
        energy: BasisPoints::HUNDRED_PERCENT,
        alive,
    }
}

/// Creates a world the way the studio does: a fresh world directory with exactly
/// one committed save, containing one living being.
fn seed_world(data_dir: &Path, tick: u64) -> WorldId {
    let world_id = world_id();
    let paths = WorldPaths::under_data_dir(data_dir, &world_id.to_hex());
    paths.create_save_dirs().expect("create world directories");
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open save index");

    let mut world = WorldState::default();
    world.meta.world_id = world_id;
    world.meta.name = "fate-chart-export".to_owned();
    world.meta.tick = Tick::new(tick);
    world.meta.revision = Revision::new(1);
    world
        .society
        .beings
        .insert(being_id(), a_being(being_id(), true));

    let registry = world_sim::default_registry().expect("build system registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");
    world_id
}

/// The artifact directory the API is expected to produce.
fn artifact_path(data_dir: &Path) -> PathBuf {
    WorldPaths::under_data_dir(data_dir, &world_id().to_hex())
        .root()
        .join("exports")
        .join(format!("fate-{}", being_id().to_base32()))
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// §CAP-097: the artifact is two files, and the manifest names the chart by its
/// own digest, so a partial or hand-edited export cannot pass as complete.
#[test]
fn exporting_a_living_being_writes_a_self_describing_artifact() {
    let scratch = Scratch::new("self-describing");
    let world_id = seed_world(scratch.path(), 12);

    let report = export_fate_chart(
        scratch.path(),
        &world_id.to_hex(),
        &being_id().to_base32(),
        "c1",
    )
    .expect("a living being exports");

    assert_eq!(report.schema_version, FATE_EXPORT_SCHEMA_VERSION);
    assert_eq!(report.export_kind, FATE_EXPORT_KIND);
    assert_eq!(report.world_id, world_id.to_hex());
    assert_eq!(report.being_id, being_id().to_base32());
    assert_eq!(report.chart_schema_version, CHART_SCHEMA_VERSION);
    assert_eq!(report.generator_version, ENGINE_VERSION);
    assert_eq!(report.file_count, 1);
    assert!(report.created, "a first export must report a write");
    assert_eq!(report.correlation_id, "c1");

    let artifact = artifact_path(scratch.path());
    assert_eq!(report.directory, artifact.to_string_lossy());

    let chart_bytes = read(&artifact.join("chart.json"));
    let manifest_bytes = read(&artifact.join("manifest.json"));
    assert_eq!(report.chart_hash, sha256_hex(&chart_bytes));
    // `bytes_written` counts payload files only — the world export in
    // `crates/app-api/src/export.rs` sums `files[].bytes` the same way, so the
    // manifest is deliberately excluded here too.
    assert_eq!(report.bytes_written, chart_bytes.len().to_string());

    // The manifest is the artifact's own description, so it must parse on its own
    // and agree with what the report claims.
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).expect("the manifest is JSON");
    assert_eq!(manifest["schema_version"], serde_json::json!(1));
    assert_eq!(manifest["export_kind"], serde_json::json!(FATE_EXPORT_KIND));
    assert_eq!(
        manifest["chart_schema_version"],
        serde_json::json!(CHART_SCHEMA_VERSION)
    );
    assert_eq!(
        manifest["generator_version"],
        serde_json::json!(ENGINE_VERSION)
    );
    assert_eq!(manifest["world_id"], serde_json::json!(world_id.to_hex()));
    assert_eq!(
        manifest["being_id"],
        serde_json::json!(being_id().to_base32())
    );
    assert_eq!(
        manifest["content_hash"],
        serde_json::json!(report.content_hash)
    );
    assert_eq!(
        manifest["files"],
        serde_json::json!([{
            "path": "chart.json",
            "sha256": sha256_hex(&chart_bytes),
            "bytes": chart_bytes.len(),
        }])
    );

    // The chart carries every field fate-engine computed. Asserting the blocks
    // rather than the whole document keeps this readable while still failing if a
    // field is silently dropped from the serialisation.
    let chart: serde_json::Value =
        serde_json::from_slice(&chart_bytes).expect("chart.json is JSON");
    for key in ["input", "bazi", "ziwei"] {
        assert!(!chart[key].is_null(), "chart.json must carry `{key}`");
    }
    for key in [
        "year_pillar",
        "month_pillar",
        "day_pillar",
        "hour_pillar",
        "element_counts",
    ] {
        assert!(!chart["bazi"][key].is_null(), "bazi.{key} must be present");
    }
    let palaces = chart["ziwei"]["palaces"]
        .as_array()
        .expect("ziwei.palaces is an array");
    assert_eq!(palaces.len(), 12, "a ziwei chart has twelve palaces");
    assert!(!chart["ziwei"]["body_palace"].is_null());

    // No wall clock, and no world tick: two exports of the same being must be the
    // same bytes even after the world moves on.
    let manifest_text = String::from_utf8(manifest_bytes).expect("manifest is UTF-8");
    for forbidden in ["exported_at", "generated_at", "timestamp", "\"tick\""] {
        assert!(
            !manifest_text.contains(forbidden),
            "the manifest must not carry `{forbidden}`: {manifest_text}"
        );
    }
}

/// §CAP-097: re-exporting an unchanged chart is an idempotent no-op, so a caller
/// can invoke this after every commit without rewriting the artifact.
#[test]
fn re_exporting_is_an_idempotent_no_op() {
    let scratch = Scratch::new("idempotent");
    let world_id = seed_world(scratch.path(), 3);
    let being = being_id().to_base32();

    let first =
        export_fate_chart(scratch.path(), &world_id.to_hex(), &being, "c1").expect("first export");
    let artifact = artifact_path(scratch.path());
    let chart_before = read(&artifact.join("chart.json"));

    let second =
        export_fate_chart(scratch.path(), &world_id.to_hex(), &being, "c2").expect("second export");

    assert!(!second.created, "an unchanged chart must not be rewritten");
    assert_eq!(second.content_hash, first.content_hash);
    assert_eq!(second.chart_hash, first.chart_hash);
    assert_eq!(read(&artifact.join("chart.json")), chart_before);
}

/// §CAP-097: the determinism red line. Two exports of the same being from the same
/// committed save are byte-identical, including after the world ticks forward,
/// because the chart is derived from world identity and seed — not from the clock.
#[test]
fn two_exports_are_byte_identical_and_ignore_the_world_tick() {
    let scratch = Scratch::new("byte-identical");
    seed_world(scratch.path(), 5);
    let being = being_id().to_base32();
    let world_hex = world_id().to_hex();
    let artifact = artifact_path(scratch.path());

    let first = export_fate_chart(scratch.path(), &world_hex, &being, "c1").expect("first export");
    let chart_first = read(&artifact.join("chart.json"));
    let manifest_first = read(&artifact.join("manifest.json"));

    // A second world, identical except that it has ticked 895 times further and its
    // revision moved, must still export the same chart bytes.
    let other = Scratch::new("byte-identical-other");
    seed_world(other.path(), 900);
    let reticked = export_fate_chart(other.path(), &world_hex, &being, "c2")
        .expect("export from the advanced world");

    assert!(
        reticked.source_tick != first.source_tick
            || reticked.source_revision != first.source_revision,
        "the two saves must genuinely differ, or this proves nothing"
    );
    assert_eq!(
        read(&artifact_path(other.path()).join("chart.json")),
        chart_first,
        "the chart must not depend on the world tick"
    );
    assert_eq!(
        read(&artifact_path(other.path()).join("manifest.json")),
        manifest_first,
        "the manifest must not depend on the world tick"
    );
    assert_eq!(reticked.content_hash, first.content_hash);

    // And re-deriving in the first world after deleting the artifact reproduces it.
    fs::remove_dir_all(&artifact).expect("delete the first artifact");
    let again = export_fate_chart(scratch.path(), &world_hex, &being, "c3").expect("re-export");
    assert!(
        again.created,
        "the artifact was deleted, so this is a fresh write"
    );
    assert_eq!(read(&artifact.join("chart.json")), chart_first);
    assert_eq!(read(&artifact.join("manifest.json")), manifest_first);
}

/// §CAP-097: refusals are stable strings, and a refusal leaves nothing behind.
#[test]
fn the_refusal_codes_are_stable_and_write_nothing() {
    let scratch = Scratch::new("refusals");
    let world_id = seed_world(scratch.path(), 1);
    let world_hex = world_id.to_hex();
    let exports = WorldPaths::under_data_dir(scratch.path(), &world_hex)
        .root()
        .join("exports");

    // Four distinct refusals: two about the world, two about the being id. The
    // being id is only reached once the world parses, so the escape cases use the
    // real world — which is exactly the order a malicious caller would try.
    let absent_world = "11111111111111111111111111111111";
    let cases: [(&str, String, &str); 4] = [
        ("not-a-world-id", being_id().to_base32(), "world-not-found"),
        ("../../../etc", being_id().to_base32(), "world-not-found"),
        (&world_hex, "../".to_owned(), "path-escape"),
        (&world_hex, "../../../etc/passwd".to_owned(), "path-escape"),
    ];

    for (world, being, code) in cases {
        let error = export_fate_chart(scratch.path(), world, &being, "c-refusal")
            .expect_err("this request must be refused");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(
            error
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str()),
            Some(code),
            "refusing {world:?}/{being:?} must report `{code}`"
        );
    }

    // An absent-but-well-formed world is also `world-not-found`, and it must not
    // materialise a directory for a world that does not exist.
    let error = export_fate_chart(
        scratch.path(),
        absent_world,
        &being_id().to_base32(),
        "c-absent",
    )
    .expect_err("an absent world must be refused");
    assert_eq!(
        error
            .details
            .as_ref()
            .and_then(|details| details["reason"].as_str()),
        Some("world-not-found")
    );
    assert!(
        !WorldPaths::under_data_dir(scratch.path(), absent_world)
            .root()
            .exists(),
        "refusing an absent world must not create its directory"
    );

    assert!(
        !exports.exists()
            || fs::read_dir(&exports)
                .expect("read exports")
                .next()
                .is_none(),
        "refusals must not leave an artifact behind"
    );
}

/// The manual evidence run: leaves a real artifact where a human can inspect it.
#[test]
fn leaves_the_evidence_artifact_when_the_env_var_is_set() {
    let Ok(target) = std::env::var("WCE_FATE_EXPORT_DIR") else {
        return;
    };
    let data_dir = PathBuf::from(target);
    let _ = fs::remove_dir_all(&data_dir);
    fs::create_dir_all(&data_dir).expect("create the evidence data dir");

    let world_id = seed_world(&data_dir, 12);
    let report = export_fate_chart(
        &data_dir,
        &world_id.to_hex(),
        &being_id().to_base32(),
        "evidence",
    )
    .expect("the evidence export");

    let artifact = artifact_path(&data_dir);
    println!("EVIDENCE data_dir={}", data_dir.display());
    println!("EVIDENCE artifact={}", artifact.display());
    println!(
        "EVIDENCE chart.json sha256={} manifest.json sha256={}",
        report.chart_hash,
        sha256_hex(&read(&artifact.join("manifest.json")))
    );
    println!("EVIDENCE content_hash={}", report.content_hash);
    println!(
        "EVIDENCE manifest.json:\n{}",
        String::from_utf8(read(&artifact.join("manifest.json"))).expect("manifest is UTF-8")
    );
    println!(
        "EVIDENCE chart.json:\n{}",
        String::from_utf8(read(&artifact.join("chart.json"))).expect("chart is UTF-8")
    );
}
