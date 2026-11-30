//! CAP-097 命运图导出的集成覆盖。
//!
//! `app_api::export::fate` 内部的单元测试通过私有
//! seams (`Budget`, the artifact verifier). These tests use only the *public* API
//! 表面来驱动导出，那个表面是宿主拥有的：经由真实 save sink 播种一个真实世界，调用
//! `app_api::export_fate_chart`，并对磁盘上的字节做断言。如果模块
//! 边界哪天藏起了一个需要的事实，这些测试会在单元测试做不到的地方失败。
//!
//! 最后一个测试是手工证据运行：当 `WCE_FATE_EXPORT_DIR` 指名一个
//! 目录时，它导出到那里并把产物留在身后，于是目录树和
//! 清单可以由人来检查，而不是从本进程的
//! stdout. It returns early (passing) when the variable is unset, so a plain
//! `cargo test` 不在自己的临时目录之外写任何东西。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app_api::{FATE_EXPORT_KIND, FATE_EXPORT_SCHEMA_VERSION, export_fate_chart, sha256_hex};
use fate_engine::{CHART_SCHEMA_VERSION, ENGINE_VERSION};
use world_domain::{EntityId, EntityKind, Revision, Tick, WorldId, units::BasisPoints};
use world_sim::{Being, WorldSession, WorldState};
use world_store::{SqliteSaveSink, WorldPaths};

/// 这里每个测试都从中导出的那个世界。
const WORLD_BYTE: u8 = 0x5a;

/// 一个会自我删除的唯一临时目录。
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

/// 像 studio 那样创建一个世界：一个全新的世界目录，里面恰好
/// 有一份已提交存档，包含一个活着的 being。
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

/// API 预期产生的那个产物目录。
fn artifact_path(data_dir: &Path) -> PathBuf {
    WorldPaths::under_data_dir(data_dir, &world_id().to_hex())
        .root()
        .join("exports")
        .join(format!("fate-{}", being_id().to_base32()))
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// §CAP-097：产物是两个文件，而清单按图形自身的
/// 摘要来指名它，所以一份不完整或手工编辑过的导出不能冒充完整。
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
    // `bytes_written` 只统计 payload 文件——清单里的世界导出
    // `crates/app-api/src/export.rs` sums `files[].bytes` the same way, so the
    // 在这里同样被有意排除。
    assert_eq!(report.bytes_written, chart_bytes.len().to_string());

    // 清单是产物自身的描述，所以它必须能独立解析
    // 并与报告所声称的一致。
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

    // 图形携带 fate-engine 计算过的每一个字段。断言这些块
    // 而不是整个文档，既保持可读，也仍在某个
    // 字段从序列化中被悄悄丢掉时失败。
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

    // 没有墙钟，也没有世界 tick：同一个 being 的两次导出必须是
    // 同样的字节，即使世界已经往前走。
    let manifest_text = String::from_utf8(manifest_bytes).expect("manifest is UTF-8");
    for forbidden in ["exported_at", "generated_at", "timestamp", "\"tick\""] {
        assert!(
            !manifest_text.contains(forbidden),
            "the manifest must not carry `{forbidden}`: {manifest_text}"
        );
    }
}

/// §CAP-097：重新导出未变的图形是幂等的空操作，所以调用方
/// 可以在每次提交之后都调用它而不重写产物。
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

/// §CAP-097：确定性红线。同一个 being 从同一份
/// 已提交存档出发的两次导出逐字节相同，包括在世界向前推进之后，
/// 因为图形源自世界身份与种子——而不是时钟。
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

    // 第二个世界，除它又多 tick 了 895 次、它的
    // revision 也移动了之外完全相同，必须仍导出同样的图形字节。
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

    // 而在第一个世界里删掉产物后重新推导，能复现它。
    fs::remove_dir_all(&artifact).expect("delete the first artifact");
    let again = export_fate_chart(scratch.path(), &world_hex, &being, "c3").expect("re-export");
    assert!(
        again.created,
        "the artifact was deleted, so this is a fresh write"
    );
    assert_eq!(read(&artifact.join("chart.json")), chart_first);
    assert_eq!(read(&artifact.join("manifest.json")), manifest_first);
}

/// §CAP-097：拒绝是稳定的字符串，而一次拒绝什么也不留下。
#[test]
fn the_refusal_codes_are_stable_and_write_nothing() {
    let scratch = Scratch::new("refusals");
    let world_id = seed_world(scratch.path(), 1);
    let world_hex = world_id.to_hex();
    let exports = WorldPaths::under_data_dir(scratch.path(), &world_hex)
        .root()
        .join("exports");

    // 四种不同的拒绝：两种关于世界，两种关于 being id。
    // 只有世界解析成功之后才会走到 being id，所以那些逃跑用例用的是
    // 真实世界——这正是恶意调用方会尝试的顺序。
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

    // 一个不存在但格式良好的世界也是 `world-not-found`，而且它绝不能
    // 为一个不存在的世界建出目录。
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

/// 手工证据运行：把真实产物留在人可以检查的地方。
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
