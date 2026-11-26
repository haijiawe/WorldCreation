//! Round-trip and integrity tests for the `.wcexport/` artifact (JOB-0013 §4.1).
//!
//! These tests build a real world through the real save sink, export it, delete the world,
//! and import the artifact back — the same sequence a user performs. Nothing here mocks the
//! filesystem, the snapshot container, or the catalog: a bug in any of them has to show up as
//! a failing assertion about bytes on disk.
//!
//! The last test is the staged proof `tests/release/round-trip.ps1` runs: when
//! `WCEXPORT_ROUNDTRIP_DIR` names a directory, it performs a full round trip there and leaves
//! `export-report.json` and `import-report.json` behind, so the PowerShell harness can verify
//! the artifact independently instead of trusting this process's stdout.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::{
    ExportReport, ImportReport, content_hash_of, export_world, import_world, sha256_hex,
};
use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState, state_hash};
use world_store::{SqliteSaveSink, WorldPaths};

/// A unique scratch directory that deletes itself.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "app-api-export-round-trip-{label}-{}-{}",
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

    fn join(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Creates a world the way the studio does: a fresh world directory, one committed save.
fn seed_world(
    data_dir: &Path,
    world_id: WorldId,
    name: &str,
    tick: u64,
    revision: u64,
) -> WorldState {
    let paths = WorldPaths::under_data_dir(data_dir, &world_id.to_hex());
    paths.create_save_dirs().expect("create world directories");
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open save index");

    let mut world = WorldState::default();
    world.meta.world_id = world_id;
    world.meta.name = name.to_owned();
    world.meta.tick = Tick::new(tick);
    world.meta.revision = Revision::new(revision);

    let registry = world_sim::default_registry().expect("build system registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");
    session.world().clone()
}

/// Advances a world by `ticks` and commits the new save, so an artifact exported afterwards
/// differs from one exported before. Used to prove a refused export did not rewrite anything.
fn advance_world(data_dir: &Path, world_id: WorldId, ticks: u32) -> WorldState {
    let paths = WorldPaths::under_data_dir(data_dir, &world_id.to_hex());
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("reopen save index");
    let registry = world_sim::default_registry().expect("build system registry");
    let mut session = WorldSession::open(world_id, registry, sink).expect("open the world");
    session.start().expect("start the world");
    session.advance(ticks).expect("advance the world");
    session.save().expect("commit the advanced save");
    session.world().clone()
}

/// Reloads a world from disk through its own index, proving the import left something the
/// application can actually open.
fn reload_world(data_dir: &Path, world_id: WorldId) -> WorldState {
    let paths = WorldPaths::under_data_dir(data_dir, &world_id.to_hex());
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("reopen save index");
    let registry = world_sim::default_registry().expect("build system registry");
    let session = WorldSession::open(world_id, registry, sink).expect("reload the imported world");
    session.world().clone()
}

/// Every file under `root`, as `(relative path with '/', byte length)` pairs.
fn list_files(root: &Path) -> Vec<(String, u64)> {
    fn walk(base: &Path, current: &Path, out: &mut Vec<(String, u64)>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(current)
            .expect("read directory")
            .map(|entry| entry.expect("directory entry").path())
            .collect();
        entries.sort();
        for path in entries {
            let metadata = fs::metadata(&path).expect("stat entry");
            if metadata.is_dir() {
                walk(base, &path, out);
            } else {
                let relative = path
                    .strip_prefix(base)
                    .expect("entry under root")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((relative, metadata.len()));
            }
        }
    }

    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// Reads `manifest.json` as a JSON value.
fn read_manifest(artifact: &Path) -> serde_json::Value {
    let bytes = fs::read(artifact.join("manifest.json")).expect("read manifest.json");
    serde_json::from_slice(&bytes).expect("manifest.json is JSON")
}

/// Writes `manifest.json` back, re-sealing `content_hash` for its current `files[]`.
///
/// Re-sealing is what makes a malicious or stale package interesting: without it the manifest
/// would fail its own `content_hash` check and a test could pass without exercising the rule it
/// names. With it, every other rule has to do the rejecting.
fn reseal_manifest(artifact: &Path, manifest: &mut serde_json::Value) {
    let kind = manifest["export_kind"]
        .as_str()
        .expect("export_kind")
        .to_owned();
    let world_id = manifest["world_id"].as_str().expect("world_id").to_owned();
    let files: Vec<(String, String, u64)> = manifest["files"]
        .as_array()
        .expect("files[]")
        .iter()
        .map(|entry| {
            (
                entry["path"].as_str().expect("path").to_owned(),
                entry["sha256"].as_str().expect("sha256").to_owned(),
                entry["bytes"].as_u64().expect("bytes"),
            )
        })
        .collect();
    let content_hash = content_hash_of(&kind, &world_id, &files);
    manifest["content_hash"] = serde_json::Value::String(content_hash);

    let mut bytes = serde_json::to_vec_pretty(manifest).expect("serialise manifest");
    bytes.push(b'\n');
    fs::write(artifact.join("manifest.json"), bytes).expect("write manifest.json");
}

/// Sets one `files[]` entry's recorded digest and length from the bytes now on disk.
fn restate_file(artifact: &Path, manifest: &mut serde_json::Value, relative: &str) {
    let bytes = fs::read(artifact.join(relative)).expect("read payload file");
    let digest = sha256_hex(&bytes);
    for entry in manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .iter_mut()
    {
        if entry["path"].as_str() == Some(relative) {
            entry["sha256"] = serde_json::Value::String(digest.clone());
            entry["bytes"] = serde_json::Value::from(bytes.len() as u64);
        }
    }
}

fn world_id(seed: u8) -> WorldId {
    let mut bytes = [0u8; 16];
    bytes[0] = seed;
    WorldId::from_bytes(bytes)
}

#[test]
fn round_trip_restores_the_same_world() {
    let scratch = Scratch::new("restore");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(1);
    let original = seed_world(&data_dir, id, "Aurora", 41, 7);
    let export_target = scratch.join("Aurora.wcexport");

    let exported: ExportReport = export_world(
        &data_dir,
        &export_target,
        &id.to_hex(),
        "0.1.0-test",
        "cid-export-1",
    )
    .expect("export the world");
    assert_eq!(exported.world_id, id.to_hex());
    assert_eq!(exported.export_kind, "world");
    assert_eq!(exported.file_count, 2);
    assert_eq!(exported.exported_at_tick.as_deref(), Some("41"));
    assert_eq!(exported.state_hash, hex_of(&state_hash(&original)));

    // The world is gone before the import: nothing but the artifact can restore it.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    let imported: ImportReport =
        import_world(&data_dir, &export_target, "cid-import-1").expect("import the artifact");
    assert_eq!(imported.world_id, id.to_hex());
    assert_eq!(imported.state_hash, exported.state_hash);
    assert!(
        !imported.json_mismatch,
        "a faithful world.json must not report a mismatch"
    );
    assert_eq!(imported.tick, "41");
    assert_eq!(imported.revision, "7");
    assert_eq!(imported.export_kind, "world");
    assert_eq!(imported.file_count, 2);

    let restored = reload_world(&data_dir, id);
    assert_eq!(restored, original, "the imported world must be identical");
    assert_eq!(hex_of(&state_hash(&restored)), exported.state_hash);
    assert_eq!(restored.meta.name, "Aurora");
}

#[test]
fn export_covers_every_file_and_is_deterministic() {
    let scratch = Scratch::new("determinism");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(2);
    seed_world(&data_dir, id, "Borealis", 12, 3);

    let first = scratch.join("first.wcexport");
    let second = scratch.join("second.wcexport");
    let first_report =
        export_world(&data_dir, &first, &id.to_hex(), "0.1.0-test", "cid-a").expect("first export");
    let second_report = export_world(&data_dir, &second, &id.to_hex(), "0.1.0-test", "cid-b")
        .expect("second export");

    // files[] must describe the artifact exactly: every file except manifest.json, no extras.
    let manifest = read_manifest(&first);
    let mut listed: Vec<(String, u64)> = manifest["files"]
        .as_array()
        .expect("files[]")
        .iter()
        .map(|entry| {
            (
                entry["path"].as_str().expect("path").to_owned(),
                entry["bytes"].as_u64().expect("bytes"),
            )
        })
        .collect();
    listed.sort();
    let mut on_disk: Vec<(String, u64)> = list_files(&first)
        .into_iter()
        .filter(|(path, _)| path != "manifest.json")
        .collect();
    on_disk.sort();
    assert_eq!(listed, on_disk, "files[] must cover every artifact file");

    // Each listed digest really is the file's digest.
    for (path, bytes) in &on_disk {
        let digest = sha256_hex(&fs::read(first.join(path)).expect("read payload"));
        let entry = manifest["files"]
            .as_array()
            .expect("files[]")
            .iter()
            .find(|entry| entry["path"].as_str() == Some(path.as_str()))
            .expect("listed entry");
        assert_eq!(entry["sha256"].as_str(), Some(digest.as_str()), "{path}");
        assert_eq!(entry["bytes"].as_u64(), Some(*bytes), "{path}");
    }

    // The world tick, not a wall clock: two exports of an unchanged world are byte-identical.
    assert_eq!(
        manifest["exported_at_tick"].as_str(),
        Some("12"),
        "exported_at_tick must be the world tick"
    );
    for name in ["manifest.json", "world.json", "world.wcsnap"] {
        assert_eq!(
            fs::read(first.join(name)).expect("read first artifact"),
            fs::read(second.join(name)).expect("read second artifact"),
            "{name} must be deterministic"
        );
    }
    assert_eq!(first_report.content_hash, second_report.content_hash);
    assert_eq!(first_report.bytes_written, second_report.bytes_written);

    // No staging directory survives a successful export.
    let siblings: Vec<String> = fs::read_dir(scratch.path())
        .expect("list scratch dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.contains(".tmp-"))
        .collect();
    assert!(
        siblings.is_empty(),
        "leftover staging directories: {siblings:?}"
    );
}

#[test]
fn edited_world_json_is_reported_and_the_snapshot_wins() {
    let scratch = Scratch::new("mismatch");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(3);
    let original = seed_world(&data_dir, id, "Cygnus", 5, 1);
    let artifact = scratch.join("Cygnus.wcexport");
    export_world(
        &data_dir,
        &artifact,
        &id.to_hex(),
        "0.1.0-test",
        "cid-export",
    )
    .expect("export the world");

    // A self-consistent but stale text view: the manifest is resealed so the *only* defect is
    // that world.json disagrees with the snapshot.
    let mut world_json: serde_json::Value =
        serde_json::from_slice(&fs::read(artifact.join("world.json")).expect("read world.json"))
            .expect("world.json is JSON");
    world_json["meta"]["name"] = serde_json::Value::String("Tampered".to_owned());
    let mut bytes = serde_json::to_vec_pretty(&world_json).expect("serialise world.json");
    bytes.push(b'\n');
    fs::write(artifact.join("world.json"), &bytes).expect("write world.json");
    let mut manifest = read_manifest(&artifact);
    restate_file(&artifact, &mut manifest, "world.json");
    reseal_manifest(&artifact, &mut manifest);

    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    let imported = import_world(&data_dir, &artifact, "cid-import").expect("import the artifact");
    assert!(
        imported.json_mismatch,
        "an edited world.json must be reported as a mismatch"
    );
    assert_eq!(imported.state_hash, hex_of(&state_hash(&original)));

    let restored = reload_world(&data_dir, id);
    assert_eq!(
        restored.meta.name, "Cygnus",
        "the snapshot, not world.json, decides the world"
    );
}

#[test]
fn tampered_payload_file_is_refused() {
    let scratch = Scratch::new("tampered");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(4);
    seed_world(&data_dir, id, "Draco", 9, 2);
    let artifact = scratch.join("Draco.wcexport");
    export_world(
        &data_dir,
        &artifact,
        &id.to_hex(),
        "0.1.0-test",
        "cid-export",
    )
    .expect("export the world");
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // Corrupt one payload byte; the manifest still records the original digest.
    let path = artifact.join("world.wcsnap");
    let mut bytes = fs::read(&path).expect("read snapshot");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    fs::write(&path, &bytes).expect("write tampered snapshot");

    let error =
        import_world(&data_dir, &artifact, "cid-import").expect_err("tampered payload imported");
    assert_eq!(error.code, app_api::ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("sha256"),
        "the refusal must name the failed check, got: {}",
        error.message
    );
    assert!(
        !WorldPaths::under_data_dir(&data_dir, &id.to_hex())
            .root()
            .exists(),
        "a refused import must not leave a world directory behind"
    );
}

#[test]
fn tampered_human_readable_file_is_refused() {
    let scratch = Scratch::new("tampered-json");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(6);
    seed_world(&data_dir, id, "Lynx", 11, 3);
    let artifact = scratch.join("Lynx.wcexport");
    export_world(
        &data_dir,
        &artifact,
        &id.to_hex(),
        "0.1.0-test",
        "cid-export",
    )
    .expect("export the world");
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // world.json is not covered by the snapshot container, so its manifest sha256 is the only
    // thing that can catch an edit. Rewrite the world name with a same-length token: the JSON
    // stays valid, the byte count still matches the manifest, and the snapshot is intact — exactly
    // the case a hash-free importer would wave through as a plain `json_mismatch`.
    let path = artifact.join("world.json");
    let bytes = fs::read(&path).expect("read world.json");
    let replaced = replace_once(&bytes, b"Lynx", b"LYNX");
    assert_eq!(
        replaced.len(),
        bytes.len(),
        "the tamper must not change the file length, or the size check would fire first"
    );
    fs::write(&path, &replaced).expect("write tampered world.json");

    let error = import_world(&data_dir, &artifact, "cid-import")
        .expect_err("a tampered world.json imported without complaint");
    assert_eq!(error.code, app_api::ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("world.json") && error.message.contains("sha256"),
        "the refusal must name the file and the failed check, got: {}",
        error.message
    );
    assert!(
        !WorldPaths::under_data_dir(&data_dir, &id.to_hex())
            .root()
            .exists(),
        "a refused import must not leave a world directory behind"
    );
}

#[test]
fn failed_export_never_touches_an_existing_destination() {
    let scratch = Scratch::new("atomic");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(5);
    seed_world(&data_dir, id, "Eridanus", 3, 1);
    let artifact = scratch.join("Eridanus.wcexport");
    export_world(&data_dir, &artifact, &id.to_hex(), "0.1.0-test", "cid-1").expect("first export");

    let before: Vec<(String, String)> = list_files(&artifact)
        .into_iter()
        .map(|(path, _)| {
            let digest = sha256_hex(&fs::read(artifact.join(&path)).expect("read artifact file"));
            (path, digest)
        })
        .collect();

    // Move the world on, so a second export would write different bytes. Without this the
    // "artifact unchanged" assertion below would also hold for an exporter that overwrites the
    // destination in place with identical content, which is the defect this test is for.
    let advanced = advance_world(&data_dir, id, 1);
    assert!(
        advanced.meta.tick.get() > 3,
        "the world should have moved past tick 3, it is at {}",
        advanced.meta.tick.get()
    );
    let fresh = scratch.join("fresh.wcexport");
    export_world(&data_dir, &fresh, &id.to_hex(), "0.1.0-test", "cid-fresh")
        .expect("export the advanced world");
    let advanced_snapshot =
        sha256_hex(&fs::read(fresh.join("world.wcsnap")).expect("read snapshot"));
    assert_ne!(
        advanced_snapshot,
        before
            .iter()
            .find(|(path, _)| path == "world.wcsnap")
            .expect("world.wcsnap was listed")
            .1,
        "the advanced world should export different snapshot bytes"
    );

    // A second export to the same name is refused, and the refusal must not have mutated the
    // artifact that is already there: a half-written export would be exactly that mutation.
    let error = export_world(&data_dir, &artifact, &id.to_hex(), "0.1.0-test", "cid-2")
        .expect_err("export overwrote an existing destination");
    assert_eq!(error.code, app_api::ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("already exists"),
        "message: {}",
        error.message
    );

    let after: Vec<(String, String)> = list_files(&artifact)
        .into_iter()
        .map(|(path, _)| {
            let digest = sha256_hex(&fs::read(artifact.join(&path)).expect("read artifact file"));
            (path, digest)
        })
        .collect();
    assert_eq!(
        before, after,
        "the failed export mutated the existing artifact"
    );

    // The import still accepts the untouched artifact, so it is not merely unchanged but valid
    // — and it carries the world as of the first export, not the advanced one.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");
    let report =
        import_world(&data_dir, &artifact, "cid-3").expect("the untouched artifact still imports");
    assert_eq!(report.tick, "3", "the artifact kept the pre-advance tick");
    assert_eq!(reload_world(&data_dir, id).meta.tick, Tick::new(3));
}

/// The world the staged proof exports and imports.
const STAGED_WORLD_SEED: u8 = 6;

/// Reads a staged-proof setting, treating an empty value as unset.
fn staged_setting(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Writes one report next to the artifact so the PowerShell harness can read it from disk.
macro_rules! write_report {
    ($directory:expr, $name:expr, $report:expr) => {{
        let value = serde_json::to_value($report).expect("serialise report");
        let mut bytes = serde_json::to_vec_pretty(&value).expect("serialise report");
        bytes.push(b'\n');
        fs::write($directory.join($name), bytes).expect("write report");
    }};
}

/// The first half of the staged proof for `tests/release/round-trip.ps1`.
///
/// Creates a world, exports it, and writes `export-report.json`. It deliberately leaves the world
/// directory in place: deleting it is the harness's job, so the "delete the original world" step
/// happens outside this process.
///
/// Needs `WCEXPORT_ROUNDTRIP_PHASE=export`, `WCEXPORT_ROUNDTRIP_DIR` (artifact and reports) and
/// `WCEXPORT_ROUNDTRIP_DATA` (the data directory the harness owns).
#[test]
fn staged_proof_export_phase() {
    if staged_setting("WCEXPORT_ROUNDTRIP_PHASE").as_deref() != Some("export") {
        eprintln!(
            "SKIPPED: WCEXPORT_ROUNDTRIP_PHASE is not \"export\"; run tests/release/round-trip.ps1"
        );
        return;
    }
    let target_dir = PathBuf::from(
        staged_setting("WCEXPORT_ROUNDTRIP_DIR").expect("WCEXPORT_ROUNDTRIP_DIR is required"),
    );
    let data_dir = PathBuf::from(
        staged_setting("WCEXPORT_ROUNDTRIP_DATA").expect("WCEXPORT_ROUNDTRIP_DATA is required"),
    );
    let _ = fs::remove_dir_all(&data_dir);
    fs::create_dir_all(&data_dir).expect("create data dir");
    fs::create_dir_all(&target_dir).expect("create the harness directory");

    let id = world_id(STAGED_WORLD_SEED);
    let original = seed_world(&data_dir, id, "Fornax", 777, 12);
    let artifact = target_dir.join("Fornax.wcexport");
    let _ = fs::remove_dir_all(&artifact);

    let exported = export_world(
        &data_dir,
        &artifact,
        &id.to_hex(),
        "0.1.0-test",
        "cid-staged-export",
    )
    .expect("export the world");
    assert_eq!(
        exported.state_hash,
        hex_of(&state_hash(&original)),
        "the export report must name the hash of the world it exported"
    );
    write_report!(&target_dir, "export-report.json", &exported);
    eprintln!(
        "STAGED: artifact at {} world {} tick {} state_hash {}",
        artifact.display(),
        exported.world_id,
        exported.exported_at_tick.as_deref().unwrap_or("-"),
        exported.state_hash
    );
}

/// The second half of the staged proof: imports the artifact into the data directory the harness
/// emptied and writes `import-report.json`.
///
/// Runs in a **separate process** from the export phase, so the restored world is rebuilt from the
/// artifact bytes alone — this process never held the exported world in memory, and it refuses to
/// run if the harness has not actually deleted the original world.
#[test]
fn staged_proof_import_phase() {
    if staged_setting("WCEXPORT_ROUNDTRIP_PHASE").as_deref() != Some("import") {
        eprintln!(
            "SKIPPED: WCEXPORT_ROUNDTRIP_PHASE is not \"import\"; run tests/release/round-trip.ps1"
        );
        return;
    }
    let target_dir = PathBuf::from(
        staged_setting("WCEXPORT_ROUNDTRIP_DIR").expect("WCEXPORT_ROUNDTRIP_DIR is required"),
    );
    let data_dir = PathBuf::from(
        staged_setting("WCEXPORT_ROUNDTRIP_DATA").expect("WCEXPORT_ROUNDTRIP_DATA is required"),
    );
    let id = world_id(STAGED_WORLD_SEED);
    let world_root = WorldPaths::under_data_dir(&data_dir, &id.to_hex())
        .root()
        .to_path_buf();
    assert!(
        !world_root.exists(),
        "the harness must delete the exported world before the import phase; {} still exists",
        world_root.display()
    );

    let artifact = target_dir.join("Fornax.wcexport");
    let imported =
        import_world(&data_dir, &artifact, "cid-staged-import").expect("import the artifact");
    assert!(
        !imported.json_mismatch,
        "the staged artifact must round-trip cleanly"
    );

    // Reopen the world from disk in this second process and hash what the save index hands back:
    // nothing here can agree with the export phase except through the artifact's bytes.
    let reloaded = reload_world(&data_dir, id);
    assert_eq!(
        imported.state_hash,
        hex_of(&state_hash(&reloaded)),
        "the import report must name the hash of the world it left on disk"
    );
    write_report!(&target_dir, "import-report.json", &imported);
    eprintln!(
        "IMPORTED: world {} tick {} revision {} json_mismatch {} state_hash {}",
        imported.world_id,
        imported.tick,
        imported.revision,
        imported.json_mismatch,
        imported.state_hash
    );
}

/// Replaces exactly one occurrence of `from` in `bytes` with `to`, which must be the same length.
fn replace_once(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len(), "the replacement must preserve length");
    let matches: Vec<usize> = bytes
        .windows(from.len())
        .enumerate()
        .filter(|(_, window)| *window == from)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one {from:?} in the artifact file, found {}",
        matches.len()
    );
    let mut out = bytes.to_vec();
    out[matches[0]..matches[0] + to.len()].copy_from_slice(to);
    out
}

/// Lowercase hex for a 32-byte digest.
fn hex_of(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
