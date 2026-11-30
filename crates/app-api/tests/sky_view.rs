//! `sky_view`（R37）：一屏天空的命令层契约测试。
//!
//! 纯投影的单测在 `src/sky.rs`；这里只验证命令层：世界怎么被打开、`world_id` 怎么被拒、
//! 第二次读是否复用会话，以及封套序列化之后 `tick` / `revision` 仍是十进制字符串。
//!
//! 夹具里放三座城，是为了让三种日照状态同时出现：赤道（正常日出日落）、
//! 69°N 的 1 月 1 日（极夜）、没有参照坐标（`unknown` + 原因）。任何一者被
//! 折叠成另一者，界面都会说出关于天空的假话。

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use app_api::workspace::Workspace;
use serde_json::json;
use world_domain::{EntityId, EntityKind, Revision, Tick, WorldId};
use world_sim::geo::reference_city_for_climate;
use world_sim::state::{City, WorldState};
use world_sim::{WorldSession, default_registry};
use world_store::{SqliteSaveSink, WorldPaths};

const WORLD_BYTE: u8 = 0x5a;

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_BYTE; 16])
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

/// 三座城：赤道、极圈、没有参照。tick 是 1979-01-01 零点（8760 = 一年的第一个 tick）。
fn state_with_cities() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = world_id();
    state.meta.name = "Sky Basin".to_string();
    state.meta.tick = Tick::new(8_760);
    state.meta.revision = Revision::new(3);

    let region = entity(EntityKind::Region, 1);
    for (counter, name, climate) in [
        (1u128, "赤道城", 0u8),
        (2, "极夜城", 12),
        (3, "无参照城", 15),
    ] {
        let id = entity(EntityKind::Settlement, counter);
        state.physical.cities.insert(
            id,
            City {
                id,
                region,
                name: name.to_string(),
                founded_tick: Tick::ZERO,
                locations: BTreeSet::new(),
                reference: reference_city_for_climate(climate),
            },
        );
    }
    state
}

/// 落盘用的临时数据目录；`Drop` 里清掉，免得测试之间互相看见。
struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-sky-view-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 把夹具世界写进一份新存档，好让工作线程从目录里打开它。
fn seeded(label: &str) -> TempDataDir {
    let dir = TempDataDir::new(label);
    let paths = WorldPaths::under_data_dir(dir.path(), &world_id().to_hex());
    let sink =
        SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open a fresh save index");
    let registry = default_registry().expect("build the default registry");
    let mut session = WorldSession::new(state_with_cities(), registry, sink);
    session.save().expect("commit the seed save");
    dir
}

#[test]
fn the_command_reads_civil_time_and_three_kinds_of_daylight() {
    let dir = seeded("command");
    let mut workspace = Workspace::new();
    let hex = world_id().to_hex();

    let answer = workspace
        .sky_view(dir.path(), &hex, "corr-sky")
        .expect("已保存的世界必须读得出天空");
    assert_eq!(answer.session.as_str(), "opened", "第一次读会打开世界");
    assert_eq!(answer.view.world_id, hex);
    assert_eq!(answer.view.tick, "8760");
    assert_eq!(answer.view.civil_time, "1979-01-01 00:00:00");
    assert_eq!(answer.view.civil_date, "1979-01-01");
    assert_eq!(answer.view.civil_weekday, Some(1), "1979-01-01 是周一");
    assert!(answer.view.solar_term.index < 24);
    let moon = answer.view.moon.as_ref().expect("现实地球有月亮");
    assert!(moon.illumination_permille <= 1000);
    assert_eq!(moon.fraction_permille, 74, "R37 钉住的蛾眉月相位");

    assert_eq!(answer.view.cities.len(), 3, "三座城各一行");
    let equator = &answer.view.cities[0];
    assert_eq!(equator.reference_city.as_deref(), Some("马瑙斯"));
    assert_eq!(equator.polar, "normal");
    assert!(equator.sunrise_minute.is_some());

    let arctic = &answer.view.cities[1];
    assert_eq!(arctic.reference_city.as_deref(), Some("诺里尔斯克"));
    assert_eq!(arctic.polar, "polar_night");
    assert!(arctic.sunrise_minute.is_none());
    assert!(arctic.solar_noon_minute.is_some(), "极夜仍有太阳正午");

    let blind = &answer.view.cities[2];
    assert_eq!(blind.polar, "unknown");
    assert!(blind.reference_city.is_none());
    assert_eq!(blind.note.as_deref(), Some("城市没有现实参照坐标"));

    // 同一个世界再读一次：会话被复用，读到的仍是同一份天空。
    let again = workspace
        .sky_view(dir.path(), &hex, "corr-sky-2")
        .expect("第二次读也必须成功");
    assert_eq!(again.session.as_str(), "reused");
    assert_eq!(again.view, answer.view, "同一 tick 的天空必须逐字段相同");
}

#[test]
fn a_missing_or_unknown_world_id_is_invalid_argument() {
    let dir = seeded("reject");
    let mut workspace = Workspace::new();

    let error = workspace
        .sky_view(dir.path(), "", "corr-empty")
        .expect_err("缺 world_id 必须被拒");
    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
    assert!(
        error.message.contains("world_id"),
        "拒绝应当点名 world_id，实际是 {:?}",
        error.message
    );

    let error = workspace
        .sky_view(dir.path(), "not-hex", "corr-bad-hex")
        .expect_err("格式错的 world_id 必须被拒");
    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");

    let absent = WorldId::from_bytes([0x11; 16]).to_hex();
    let error = workspace
        .sky_view(dir.path(), &absent, "corr-absent")
        .expect_err("不存在的世界必须被拒");
    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
}

#[test]
fn the_wire_keeps_ids_and_counts_in_their_declared_shapes() {
    let dir = seeded("wire");
    let mut workspace = Workspace::new();
    let answer = workspace
        .sky_view(dir.path(), &world_id().to_hex(), "corr-wire")
        .expect("天空必须读得出来");

    let wire = serde_json::to_value(&answer.view).expect("封套必须可序列化");
    assert_eq!(wire["world_id"], json!(world_id().to_hex()));
    assert_eq!(wire["tick"], json!("8760"), "tick 是十进制字符串");
    assert_eq!(wire["revision"], json!("3"), "revision 是十进制字符串");
    assert!(
        wire["cities"][0]["sunrise_minute"].is_number(),
        "日照分钟是数字"
    );
    assert_eq!(wire["cities"][1]["polar"], json!("polar_night"));
    assert_eq!(wire["cities"][2]["note"], json!("城市没有现实参照坐标"));

    // 多一个不认识的字段必须被拒：读模型是契约，不是可以随手加键的字典。
    let mut with_extra = wire.clone();
    with_extra["mystery"] = json!(true);
    assert!(
        serde_json::from_value::<app_api::sky::SkyViewDto>(with_extra).is_err(),
        "封套里塞一个不认识的字段必须被拒绝"
    );
}
