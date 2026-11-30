//! Import-refusal tests for the `.wcexport/` artifact (JOB-0013 §4.2).
//!
//! Every test here builds a *real* malicious or malformed package on disk — a real `..` escape,
//! 一个真实的目录联接、一对真正大小写冲突的文件——并断言导入
//! 以 `INVALID_ARGUMENT` 与冻结的 `details.reason` 拒绝它。它们都不去断言
//! 包被清理干净：拒绝才是契约，删掉用户的目录不是。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::{ErrorCode, content_hash_of, export_world, import_world, sha256_hex};
use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState};
use world_store::{SqliteSaveSink, WorldPaths};

/// 一个唯一的临时目录，会自行删除。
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

/// 构建一个已提交的世界，并返回包含它的数据目录。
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

/// 导出该世界并返回产物目录。
fn export(data_dir: &Path, id: WorldId, artifact: &Path) {
    export_world(data_dir, artifact, &id.to_hex(), "0.1.0-test", "cid-export")
        .expect("export the world");
}

fn read_manifest(artifact: &Path) -> serde_json::Value {
    let bytes = fs::read(artifact.join("manifest.json")).expect("read manifest.json");
    serde_json::from_slice(&bytes).expect("manifest.json is JSON")
}

/// 用重新计算的 `content_hash` 重写 `manifest.json`，好让包因
/// 受测缺陷而被拒绝，而不是因为 manifest 与自身不再匹配。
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

/// 断言导入以 `INVALID_ARGUMENT` 与给定的冻结原因被拒绝，并且
/// 这次拒绝没有留下任何世界目录。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // 产物之外的一个真实文件，只能通过向上走出产物目录到达。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // 两个只有大小写不同的条目。在 Windows 上它们是同一个文件；在任何
    // 大小写敏感的卷上它们是两个文件，其身份取决于打开
    // 该包的机器，而契约禁止的正是这一点。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // 产物内部一个指向外部的真实目录联接。创建它需要
    // cmd.exe；在它不可用的地方，测试会报告这一点，而不是静默通过。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // 单个条目声明为 512 MiB + 1。声明的大小在任何文件被
    // 打开之前就被检查，因此包不必真的含有半个吉字节才会被拒绝。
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

    // 两个未列出的文件：一个是损坏的垃圾，另一个以不同内容重复了
    // 某个已列出的名字。两者都不得影响导入，因为 manifest 从未列出
    // 它们——导入器不得扫描该目录。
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

    // 世界仍在：导入必须拒绝覆盖它，而不是覆盖掉一个
    // 用户自导出以来可能已推进过的世界。
    let error = import_world(&data_dir, &artifact, "cid-import")
        .expect_err("import overwrote an existing world");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("already exists"),
        "message: {}",
        error.message
    );

    // 已有的世界未被改动，且仍能载入。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");

    // The escape entry is listed *last* and its file does not exist. A path-safety pass that
    // 只在计算哈希时会报告文件缺失；契约说的是路径本身
    // 无效，因此无论顺序如何，原因都必须是 path-escape。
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
    // 删除原始世界，好让拒绝只能来自受测缺陷，
    // 而绝不来自世界已经存在。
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
