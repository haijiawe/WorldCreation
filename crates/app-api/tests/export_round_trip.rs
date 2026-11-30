//! Round-trip and integrity tests for the `.wcexport/` artifact (JOB-0013 §4.1).
//!
//! These tests build a real world through the real save sink, export it, delete the world,
//! 再把它导回来——这正是用户会走的顺序。这里没有 mock 任何
//! 文件系统、快照容器或目录：其中任何一处出 bug 都必须表现为
//! 一条关于磁盘字节的失败断言。
//!
//! The last test is the staged proof `tests/release/round-trip.ps1` runs: when
//! `WCEXPORT_ROUNDTRIP_DIR` 指向一个目录时，它会在那里做一次完整往返，并留下
//! `export-report.json` 和 `import-report.json`，让 PowerShell 测试脚本可以
//! 独立校验产物，而不必相信这个进程的 stdout。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::{
    ExportReport, ImportReport, content_hash_of, export_world, import_world, sha256_hex,
};
use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState, state_hash};
use world_store::{SqliteSaveSink, WorldPaths};

/// 一个会自我删除的唯一临时目录。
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

/// 按 studio 的方式建一个世界：全新的世界目录，一次已提交的存档。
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

/// 把世界推进 `ticks` 并提交新存档，这样之后导出的产物
/// 就与之前导出的不同。用来证明被拒绝的导出没有改写任何东西。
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

/// 通过世界自己的索引从磁盘重新加载，证明导入留下了
/// 应用确实能打开的东西。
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

/// 把 `manifest.json` 读成一个 JSON 值。
fn read_manifest(artifact: &Path) -> serde_json::Value {
    let bytes = fs::read(artifact.join("manifest.json")).expect("read manifest.json");
    serde_json::from_slice(&bytes).expect("manifest.json is JSON")
}

/// 把 `manifest.json` 写回，为它当前的 `files[]` 重新封印 `content_hash`。
///
/// 重新封印正是让恶意或过期包变得有意思的原因：不重新封印，manifest
/// 自己就过不了 `content_hash` 校验，测试就可能在没走到它
/// 要检验的那条规则的情况下通过。有了它，拒绝就得靠其他每一条规则来做。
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

/// 按磁盘上当前的字节，设置某条 `files[]` 记录里登记的摘要和长度。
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

    // 导入之前世界已经不在了：除了产物，没有东西能恢复它。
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

    // files[] 必须精确描述产物：除 manifest.json 之外的每个文件，不多不少。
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

    // 列出的每个摘要确实就是那个文件的摘要。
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

    // 用的是世界 tick 而不是墙钟：对未改变的世界导出两次，字节完全一致。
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

    // 导出成功后不留任何暂存目录。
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
    // 即世界.json 与快照不一致。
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

    // 破坏一个 payload 字节；manifest 仍然记录原始摘要。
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

    // 世界.json 不在快照容器的覆盖范围内，所以它的 manifest sha256 是唯一
    // 能抓到改动的依据。用等长记号改写世界名称：JSON
    // 仍然合法，字节数仍与 manifest 相符，快照完好无损——这恰恰是
    // 一个不做哈希的导入器会当成普通 `json_mismatch` 放过去的情形。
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

    // 把世界往前推，这样第二次导出会写出不同的字节。没有这一步，
    // 下面那条“产物未变”的断言，对那种原地用相同内容覆盖
    // 目标的导出器也会成立，而那正是本测试针对的缺陷。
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

    // 向同名目标第二次导出会被拒绝，而这次拒绝不得改动
    // 已经存在的产物：写了一半的导出正是那种改动。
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

    // 导入仍然接受这个未被触碰的产物，所以它不仅没变，而且有效
    // ——并且它承载的是第一次导出时的世界，而不是推进后的那个。
    fs::remove_dir_all(WorldPaths::under_data_dir(&data_dir, &id.to_hex()).root())
        .expect("delete the original world");
    let report =
        import_world(&data_dir, &artifact, "cid-3").expect("the untouched artifact still imports");
    assert_eq!(report.tick, "3", "the artifact kept the pre-advance tick");
    assert_eq!(reload_world(&data_dir, id).meta.tick, Tick::new(3));
}

/// 分阶段证明里导出与导入的那个世界。
const STAGED_WORLD_SEED: u8 = 6;

/// 读取一个分阶段证明的设置，空值视为未设置。
fn staged_setting(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// 在产物旁边写一份报告，让 PowerShell 测试脚本能从磁盘读到它。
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
/// 建一个世界、导出它，并写 `export-report.json`。它故意把世界
/// 目录留在原处：删除它是测试脚本的活，所以“删掉原始世界”这一步
/// 发生在本进程之外。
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

/// 分阶段证明的后半段：把产物导入到测试脚本
/// 清空过的数据目录，并写 `import-report.json`。
///
/// Runs in a **separate process** from the export phase, so the restored world is rebuilt from the
/// 产物字节——本进程从未在内存里持有导出的世界，而且
/// 如果测试脚本没有真正删掉原始世界，它就拒绝运行。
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

    // 在这个第二进程里从磁盘重新打开世界，并对存档索引交回的内容取哈希：
    // 这里除了通过产物的字节，没有别的办法能和导出阶段对上。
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

/// 把 `bytes` 中恰好一处 `from` 换成 `to`，两者长度必须相同。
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

/// 32 字节摘要的小写十六进制。
fn hex_of(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
