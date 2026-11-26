//! Import-refusal tests for the `.wcexport/` artifact (JOB-0013 §4.2).
//!
//! Every test here builds a *real* malicious or malformed package on disk — a real `..` escape,
//! a real directory junction, a real case-colliding pair of files — and asserts that the import
//! refuses it with `INVALID_ARGUMENT` and the frozen `details.reason`. None of them assert that
//! the package is cleaned up: refusing is the contract, deleting the user's directory is not.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::{ErrorCode, content_hash_of, export_world, import_world, sha256_hex};
use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState};
use world_store::{SqliteSaveSink, WorldPaths};

/// A unique scratch directory that deletes itself.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "app-api-export-safety-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create scratch directory");
        Self { root }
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

fn world_id(seed: u8) -> WorldId {
    let mut bytes = [0u8; 16];
    bytes[0] = seed;
    WorldId::from_bytes(bytes)
}

/// Builds a committed world and returns a data directory containing it.
fn seed_world(data_dir: &Path, world_id: WorldId, name: &str) -> WorldState {
    let paths = WorldPaths::under_data_dir(data_dir, &world_id.to_hex());
    paths.create_save_dirs().expect("create world directories");
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open save index");

    let mut world = WorldState::default();
    world.meta.world_id = world_id;
    world.meta.name = name.to_owned();
    world.meta.tick = Tick::new(21);
    world.meta.revision = Revision::new(4);

    let registry = world_sim::default_registry().expect("build system registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");
    session.world().clone()
}

/// Exports the world and returns the artifact directory.
fn export(data_dir: &Path, id: WorldId, artifact: &Path) {
    export_world(data_dir, artifact, &id.to_hex(), "0.1.0-test", "cid-export")
        .expect("export the world");
}

fn read_manifest(artifact: &Path) -> serde_json::Value {
    let bytes = fs::read(artifact.join("manifest.json")).expect("read manifest.json");
    serde_json::from_slice(&bytes).expect("manifest.json is JSON")
}

/// Rewrites `manifest.json` with a recomputed `content_hash`, so that a package is rejected for
/// the defect under test and not because the manifest stopped matching itself.
fn write_manifest(artifact: &Path, mut manifest: serde_json::Value) {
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
    manifest["content_hash"] = serde_json::Value::String(content_hash_of(&kind, &world_id, &files));

    let mut bytes = serde_json::to_vec_pretty(&manifest).expect("serialise manifest");
    bytes.push(b'\n');
    fs::write(artifact.join("manifest.json"), bytes).expect("write manifest.json");
}

/// Asserts the import was refused with `INVALID_ARGUMENT` and the given frozen reason, and that
/// the refusal left no world directory behind.
fn assert_refused(data_dir: &Path, artifact: &Path, reason: &str, world: WorldId) {
    let error = import_world(data_dir, artifact, "cid-import")
        .expect_err(&format!("import accepted a package with reason {reason}"));
    assert_eq!(error.code, ErrorCode::InvalidArgument, "code for {reason}");
    let details = error
        .details
        .as_ref()
        .unwrap_or_else(|| panic!("refusal {reason} carried no details"));
    assert_eq!(
        details["reason"].as_str(),
        Some(reason),
        "reason for a refused import: {}",
        error.message
    );
    assert_eq!(
        details.as_object().expect("details object").len(),
        1,
        "details must be exactly {{reason}}"
    );
    assert!(
        !WorldPaths::under_data_dir(data_dir, &world.to_hex())
            .root()
            .exists(),
        "a refused import must not create the world directory"
    );
}

#[test]
fn parent_directory_escape_is_refused() {
    let scratch = Scratch::new("escape");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(11);
    seed_world(&data_dir, id, "Escape");
    let artifact = scratch.join("Escape.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // A real file outside the artifact, reachable only by walking up out of it.
    let outside = scratch.join("outside.bin");
    fs::write(&outside, b"outside the artifact").expect("write outside file");

    let mut manifest = read_manifest(&artifact);
    let entry = serde_json::json!({
        "path": "../outside.bin",
        "sha256": sha256_hex(b"outside the artifact"),
        "bytes": 20,
    });
    manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .push(entry);
    write_manifest(&artifact, manifest);

    assert_refused(&data_dir, &artifact, "path-escape", id);
    assert!(
        !WorldPaths::under_data_dir(&data_dir, &id.to_hex())
            .root()
            .exists(),
        "a refused import must not create the world"
    );
}

#[test]
fn absolute_path_is_refused() {
    let scratch = Scratch::new("absolute");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(12);
    seed_world(&data_dir, id, "Absolute");
    let artifact = scratch.join("Absolute.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    let outside = scratch.join("absolute.bin");
    fs::write(&outside, b"absolute").expect("write outside file");
    let mut manifest = read_manifest(&artifact);
    let entry = serde_json::json!({
        "path": outside.to_string_lossy().replace('\\', "/"),
        "sha256": sha256_hex(b"absolute"),
        "bytes": 8,
    });
    manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .push(entry);
    write_manifest(&artifact, manifest);

    assert_refused(&data_dir, &artifact, "path-escape", id);
}

#[test]
fn windows_drive_and_unc_paths_are_refused() {
    let scratch = Scratch::new("drive");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(13);
    seed_world(&data_dir, id, "Drive");
    let artifact = scratch.join("Drive.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    for (label, path) in [
        ("drive letter", "C:/Windows/system32/config/SAM"),
        ("unc", "//server/share/world.json"),
        ("device", "\\\\?\\C:\\Windows"),
    ] {
        let mut manifest = read_manifest(&artifact);
        let entry = serde_json::json!({
            "path": path,
            "sha256": sha256_hex(b"x"),
            "bytes": 1,
        });
        manifest["files"]
            .as_array_mut()
            .expect("files[]")
            .push(entry);
        write_manifest(&artifact, manifest);
        assert_refused(&data_dir, &artifact, "path-escape", id);
        eprintln!("refused a {label} path: {path}");
    }
}

#[test]
fn case_colliding_file_names_are_refused() {
    let scratch = Scratch::new("case");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(14);
    seed_world(&data_dir, id, "Case");
    let artifact = scratch.join("Case.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // Two entries that differ only in case. On Windows they are the same file; on any
    // case-sensitive volume they are two files whose identity depends on the machine that
    // opens the package, which is exactly what the contract forbids.
    fs::write(artifact.join("Extra.json"), b"{}").expect("write Extra.json");
    let mut manifest = read_manifest(&artifact);
    let checksum = sha256_hex(b"{}");
    for path in ["Extra.json", "extra.json"] {
        let entry = serde_json::json!({ "path": path, "sha256": checksum, "bytes": 2 });
        manifest["files"]
            .as_array_mut()
            .expect("files[]")
            .push(entry);
    }
    write_manifest(&artifact, manifest);

    assert_refused(&data_dir, &artifact, "case-collision", id);
}

#[test]
fn symlinked_entries_are_refused() {
    let scratch = Scratch::new("junction");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(15);
    seed_world(&data_dir, id, "Junction");
    let artifact = scratch.join("Junction.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // A real directory junction inside the artifact, pointing outside it. Creating one needs
    // cmd.exe; where that is unavailable the test reports it instead of passing silently.
    let target = scratch.join("junction-target");
    fs::create_dir_all(&target).expect("create junction target");
    fs::write(target.join("payload.bin"), b"linked payload").expect("write linked payload");
    let link = artifact.join("linked");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .status();
    let created = matches!(&status, Ok(status) if status.success()) && link.exists();
    if !created {
        eprintln!(
            "UNAVAILABLE: could not create a directory junction at {}; skipping the symlink case",
            link.display()
        );
        return;
    }

    let mut manifest = read_manifest(&artifact);
    let entry = serde_json::json!({
        "path": "linked/payload.bin",
        "sha256": sha256_hex(b"linked payload"),
        "bytes": 14,
    });
    manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .push(entry);
    write_manifest(&artifact, manifest);

    assert_refused(&data_dir, &artifact, "symlink", id);
}

#[test]
fn declared_oversized_entries_are_refused() {
    let scratch = Scratch::new("too-large");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(16);
    seed_world(&data_dir, id, "Large");
    let artifact = scratch.join("Large.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // 512 MiB + 1 declared for a single entry. The declared size is checked before any file is
    // opened, so the package does not have to contain half a gigabyte to be refused.
    fs::write(artifact.join("huge.bin"), b"tiny").expect("write huge.bin");
    let mut manifest = read_manifest(&artifact);
    let entry = serde_json::json!({
        "path": "huge.bin",
        "sha256": sha256_hex(b"tiny"),
        "bytes": 512u64 * 1024 * 1024 + 1,
    });
    manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .push(entry);
    write_manifest(&artifact, manifest);

    assert_refused(&data_dir, &artifact, "too-large", id);
    assert!(
        !WorldPaths::under_data_dir(&data_dir, &id.to_hex())
            .root()
            .exists(),
        "a refused import must not create the world"
    );
}

#[test]
fn a_source_that_is_not_a_directory_is_refused() {
    let scratch = Scratch::new("not-a-directory");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");

    let file = scratch.join("artifact.wcexport");
    fs::write(&file, b"not a directory").expect("write the file");
    assert_refused(&data_dir, &file, "not-a-directory", world_id(30));

    let missing = scratch.join("missing.wcexport");
    assert_refused(&data_dir, &missing, "not-a-directory", world_id(31));
}

#[test]
fn only_listed_files_are_read() {
    let scratch = Scratch::new("listed-only");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(17);
    seed_world(&data_dir, id, "Listed");
    let artifact = scratch.join("Listed.wcexport");
    export(&data_dir, id, &artifact);

    // Two unlisted files: one is corrupt rubbish, the other duplicates a listed name with
    // different content. Neither may influence the import, because the manifest never lists
    // them — the importer must not scan the directory.
    fs::write(
        artifact.join("unlisted.bin"),
        b"rubbish that is not in the manifest",
    )
    .expect("write unlisted file");
    fs::create_dir_all(artifact.join("stray")).expect("create stray dir");
    fs::write(artifact.join("stray").join("deep.bin"), b"also unlisted").expect("write stray file");

    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");
    let imported = import_world(&data_dir, &artifact, "cid-import")
        .expect("unlisted files must not affect the import");
    assert_eq!(imported.world_id, id.to_hex());
    assert_eq!(
        imported.file_count, 2,
        "file_count counts only listed files"
    );
    assert!(!imported.json_mismatch);
}

#[test]
fn an_existing_world_id_is_refused() {
    let scratch = Scratch::new("existing");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(18);
    let original = seed_world(&data_dir, id, "Existing");
    let artifact = scratch.join("Existing.wcexport");
    export(&data_dir, id, &artifact);

    // The world is still there: importing must refuse to overwrite it rather than clobber a
    // world the user may have advanced since the export.
    let error = import_world(&data_dir, &artifact, "cid-import")
        .expect_err("import overwrote an existing world");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("already exists"),
        "message: {}",
        error.message
    );

    // The existing world is untouched and still loads.
    let paths = WorldPaths::under_data_dir(&data_dir, &id.to_hex());
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("reopen index");
    let registry = world_sim::default_registry().expect("build registry");
    let session = WorldSession::open(id, registry, sink).expect("the original world still loads");
    assert_eq!(session.world(), &original);
}

#[test]
fn manifest_paths_are_checked_before_anything_is_hashed() {
    let scratch = Scratch::new("order");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(19);
    seed_world(&data_dir, id, "Order");
    let artifact = scratch.join("Order.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // The escape entry is listed *last* and its file does not exist. A path-safety pass that
    // only runs while hashing would report a missing file; the contract says the path itself
    // is invalid, so the reason must be path-escape regardless of order.
    let mut manifest = read_manifest(&artifact);
    let entry = serde_json::json!({
        "path": "sub/../../escape.bin",
        "sha256": "0".repeat(64),
        "bytes": 1,
    });
    manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .push(entry);
    write_manifest(&artifact, manifest);

    assert_refused(&data_dir, &artifact, "path-escape", id);
}

#[test]
fn a_truncated_snapshot_is_refused() {
    let scratch = Scratch::new("truncated");
    let data_dir = scratch.join("data");
    fs::create_dir_all(&data_dir).expect("create data dir");
    let id = world_id(20);
    seed_world(&data_dir, id, "Truncated");
    let artifact = scratch.join("Truncated.wcexport");
    export(&data_dir, id, &artifact);
    // Delete the original world so a refusal can only come from the defect under test,
    // never from the world already being present.
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // Cut the snapshot in half and re-seal the manifest so the *size* checks pass: the
    // container's own header/length validation is what must catch this.
    let snapshot = artifact.join("world.wcsnap");
    let bytes = fs::read(&snapshot).expect("read snapshot");
    let truncated = &bytes[..bytes.len() / 2];
    fs::write(&snapshot, truncated).expect("write truncated snapshot");

    let mut manifest = read_manifest(&artifact);
    manifest["snapshot"]["payload_len"] = serde_json::Value::from(0u64);
    for entry in manifest["files"]
        .as_array_mut()
        .expect("files[]")
        .iter_mut()
    {
        if entry["path"].as_str() == Some("world.wcsnap") {
            entry["sha256"] = serde_json::Value::String(sha256_hex(truncated));
            entry["bytes"] = serde_json::Value::from(truncated.len() as u64);
        }
    }
    write_manifest(&artifact, manifest);

    let error = import_world(&data_dir, &artifact, "cid-import")
        .expect_err("import accepted a truncated snapshot");
    assert_eq!(
        error.code,
        ErrorCode::SnapshotCorrupt,
        "a truncated container must be SnapshotCorrupt, got {:?}: {}",
        error.code,
        error.message
    );
    assert!(
        !WorldPaths::under_data_dir(&data_dir, &id.to_hex())
            .root()
            .exists(),
        "a refused import must not create the world"
    );
}
