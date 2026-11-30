//! 命盘导出（CAP-097）：把单个 being 的命盘写成一个自描述目录。
//!
//! # 产物结构
//!
//! ```text
//! <data_dir>/worlds/<world-hex>/exports/fate-<being-base32>/
//!   manifest.json   入口文件：引擎版本、命盘 schema 版本、files[]
//!   chart.json      fate-engine 计算出的 `FateChart`，含其携带的全部字段
//! ```
//!
//! `manifest.json` 最后写入，其 `files[]` 记录载荷文件的 SHA-256 与精确字节长度，另带一个绑定
//! 整个文件集的 `content_hash`。该摘要复用 [`super::content_hash_of`]，即 `.wcexport` 使用的同一
//! 规范算法，因此整个工作区只保留一份内容哈希定义，而不是再留一份微妙不同的实现。暂存目录就位后，
//! 会重新读取 manifest 并重新哈希命盘，之后才把导出报告为成功。
//!
//! # 命盘是派生视图，不是世界状态
//!
//! `FateChart` 从不进入 `WorldState`，本切片也不改动任何 `SchemaVersion`：命盘在每次调用时都
//! 从世界最新的已提交存档重新计算，产物只是这次计算的记录，并非真值来源。
//!
//! # 确定性
//!
//! 这里不读取墙钟、系统时区或随机源，也不遍历哈希表。产物不含时间戳、不含世界 tick：manifest
//! 记录*计算了什么*（引擎版本、命盘 schema 版本、世界 id、being id、文件摘要），而从不记录*何时*
//! 计算。因此同一个 `(world_id, being_id)` 在每次调用、每台机器、每个 tick 上都导出相同的字节——
//! 这正是让重复导出成为有记录的空操作而非无谓变动的原因（见 [`export_fate_chart`] 的幂等规则）。
//!
//! # 出生输入是有据可查的代理
//!
//! being 在世界状态里没有出生记录，世界也不携带地理信息，因此没有真实的太阳出生时间可交给
//! fate-engine。与其凭空发明一个墙钟"现在"（那会让命盘每个 tick 都变、产物不可复现），出生输入改
//! 为从稳定的世界事实——`world_id`、世界种子和 being 的 id——确定性地派生，并把派生值写入
//! `chart.json` 的 `input` 下，读者可据此看清命盘究竟来自哪一个出生。这与 fate-engine 对其
//! 代理农历所持的是同一种诚实代理姿态：代理被写明，而非隐藏。
//!
//! # 已知缺口（记录于 `jobs/JOB-0020-fate-chart-export/verification.md`）
//!
//! * `FateChart` 不携带五行局或命宫的地支编号，因此这两项不导出。二者都在 `fate_engine::ziwei`
//!   内部计算后被丢弃；要交付它们需要在 `ZiweiChart` 上新增两个字段，这不在本切片冻结的接缝内。
//! * 没有 UI：本切片止于 IPC 边界。
//! * 命盘导出一人一次，没有批量导出。
//! * 代理时钟为 UTC（偏移 `0`），代理出生没有经度，因为一个世界既无时区也无球面位置。

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use world_domain::{EntityId, EntityKind, LocalDateTime, Tick, WorldClock, WorldId};
use world_sim::WorldState;

use crate::error::ApiError;

use super::hash;
use super::manifest::FileRecord;
use super::paths;
use super::{
    committed_snapshot, content_hash_of, decode_snapshot, decode_world_state, write_artifact,
};

/// 命盘产物 `manifest.json` 的 schema 版本。
///
/// 独立于 `.wcexport` 的 manifest schema：两种产物描述不同的东西，把它们钉在同一个数字上会在任一方
/// 新增字段时强迫两者都做无谓的版本递增。
pub const FATE_EXPORT_SCHEMA_VERSION: u32 = 1;

/// 写入 manifest 的 `export_kind`。
///
/// 已经是合法的 `.wcexport` 类型，因此熟悉一种 manifest 词汇表的读者无需再学一套就能读懂这一份。
pub const FATE_EXPORT_KIND: &str = "chart";

/// 唯一的载荷文件，与 `manifest.json` 并列命名。
pub const CHART_FILE: &str = "chart.json";

/// 世界根目录下存放该世界全部导出的目录。
pub const EXPORTS_DIR: &str = "exports";

/// 命盘产物目录名的前缀。
pub const ARTIFACT_PREFIX: &str = "fate-";

/// 该世界 id 未指向本 profile 持有的世界。
pub const REASON_WORLD_NOT_FOUND: &str = "world-not-found";
/// 该 being id 不是实体 id，或世界中不存在该 being。
pub const REASON_BEING_NOT_FOUND: &str = "being-not-found";
/// being 存在但已死亡；命盘只为生者而排。
pub const REASON_BEING_NOT_ALIVE: &str = "being-not-alive";
/// 目标无法创建、已被另一个不同的产物占用，或写入中途失败。
pub const REASON_DESTINATION_NOT_WRITABLE: &str = "destination-not-writable";
/// 该产物将超出单文件或总字节预算。
pub const REASON_TOO_LARGE: &str = "too-large";
/// 该 being id 的路径形态可能逃出 exports 根目录。
pub const REASON_PATH_ESCAPE: &str = "path-escape";
/// exports 根目录解析到了它不该去的位置。
pub const REASON_SYMLINK: &str = "symlink";
/// 两个产物名仅大小写不同。
pub const REASON_CASE_COLLISION: &str = "case-collision";
/// exports 根目录存在但不是目录。
pub const REASON_NOT_A_DIRECTORY: &str = "not-a-directory";

/// 命盘导出被拒绝的原因：一个封闭集合。
///
/// 每次拒绝都是这些字符串之一，置于 `ApiError.details.reason`。其中五个（`too-large`、
/// `path-escape`、`symlink`、`case-collision`、`not-a-directory`）字面上就是
/// [`RejectReason::as_str`] 的值——CAP-093 的路径安全词汇表，被复用而非另造拼写，这样审计者无论读
/// 哪种产物都看到同一套词。
pub const FATE_EXPORT_REASONS: [&str; 9] = [
    REASON_WORLD_NOT_FOUND,
    REASON_BEING_NOT_FOUND,
    REASON_BEING_NOT_ALIVE,
    REASON_DESTINATION_NOT_WRITABLE,
    REASON_TOO_LARGE,
    REASON_PATH_ESCAPE,
    REASON_SYMLINK,
    REASON_CASE_COLLISION,
    REASON_NOT_A_DIRECTORY,
];

/// 混入出生代理摘要域，使派生方式的改变表现为一份不同的命盘，而非悄无声息地重塑每一份既有命盘。
const BIRTH_PROXY_DOMAIN: &[u8] = b"fate-chart-proxy/1";

/// 代理日历纪元名，记录在 `chart.json` 的 `input.clock` 内。
const BIRTH_PROXY_EPOCH: &str = "fate-proxy-solar";

/// `export_fate_chart` 产生的报告。
///
/// 产物是一个目录；`directory` 是它落地处，`content_hash` 是 manifest 的绑定摘要，`chart_hash`
/// 是 `chart.json` 的摘要，调用方可借此记录一条日后无需打开产物即可验证的日志。凡是 `u64` 会放到
/// 线上的东西都是十进制字符串，这里也没有任何墙钟。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FateExportReport {
    /// 写入的 manifest schema 版本（目前为 `1`）。
    pub schema_version: u32,
    /// 写入的导出类型（本切片为 `"chart"`）。
    pub export_kind: String,
    /// 世界标识符，32 位十六进制数字。
    pub world_id: String,
    /// being 标识符，规范的 26 字符 base32（大写）。
    pub being_id: String,
    /// `chart.json` 形状的版本（`fate_engine::CHART_SCHEMA_VERSION`）。
    pub chart_schema_version: u32,
    /// 计算该命盘的引擎版本（`fate_engine::ENGINE_VERSION`）。
    pub generator_version: String,
    /// 写入的产物目录的绝对路径。
    pub directory: String,
    /// `manifest.json` 的 `content_hash`：绑定整个文件集。
    pub content_hash: String,
    /// `chart.json` 的 SHA-256，64 位十六进制数字。
    pub chart_hash: String,
    /// 写入的载荷文件数量（`files[]` 长度）。
    pub file_count: u32,
    /// 写入的载荷总字节数，十进制字符串。
    pub bytes_written: String,
    /// 本次调用是否写入了产物（当已存在一份完全相同时为 `false`）。
    pub created: bool,
    /// 该命盘派生自的已提交存档的世界 tick，十进制字符串。
    ///
    /// 仅出于可审计性而报告：它特意不写入产物，因为本命盘不能随世界 tick 而改变。
    pub source_tick: String,
    /// 该命盘派生自的已提交存档的世界修订号，十进制字符串。
    pub source_revision: String,
    /// 产生本报告的命令的关联 id。
    pub correlation_id: String,
}

/// 产物的 `manifest.json`。
///
/// 仅在其描述的每个文件都已存在后才写入，并在暂存目录就位后重新读取、重新校验。字段顺序即序列化
/// 顺序，因此对同样事实的两次运行产生相同的字节。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FateManifest {
    /// 写入时的 `FATE_EXPORT_SCHEMA_VERSION`。
    schema_version: u32,
    /// 写入时的 `FATE_EXPORT_KIND`。
    export_kind: String,
    /// 写入时的 `fate_engine::ENGINE_VERSION`：哪个引擎重跑能得出这份命盘。
    generator_version: String,
    /// 写入时的 `fate_engine::CHART_SCHEMA_VERSION`：`chart.json` 的形状。
    chart_schema_version: u32,
    /// 世界标识符，32 位小写十六进制数字。
    world_id: String,
    /// being 标识符，规范的 26 字符 base32。
    being_id: String,
    /// 绑定 `export_kind`、`world_id` 和 `files[]` 的规范摘要。
    content_hash: String,
    /// 所有载荷文件，按路径排序。
    files: Vec<FileRecord>,
}

/// 单个产物的字节预算。
///
/// 默认取自 CAP-093 的常量，使生产与 `.wcexport` 共享一个上限；可注入，以便测试能在不分配 512 MiB
/// 的情况下走到超预算分支。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Budget {
    max_file_bytes: u64,
    max_total_bytes: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_file_bytes: paths::MAX_FILE_BYTES,
            max_total_bytes: paths::MAX_TOTAL_BYTES,
        }
    }
}

/// 把单个 being 的命盘导出为世界 `exports/` 下的一个目录。
///
/// 真值来源是世界最新的*已提交*存档，通过其存档索引读取，因此命盘绝不会反映某个应用了一半的 tick。
///
/// # 幂等性
///
/// 再次导出同一个 `(world_id, being_id)` 不算错误：当磁盘上已有的产物与本次调用所计算的逐字节相同
/// 时，报告会给出 `created = false`，不重写任何东西。当它不同（旧引擎、被手改过的文件）时，导出会被
/// 拒绝而非覆盖——这段代码无法区分一份用户想留着的过期命盘和一份它可以删除的命盘。
///
/// # 错误
///
/// 每次拒绝都是 [`crate::ErrorCode::InvalidArgument`]，并在 `details.reason` 中携带来自
/// [`FATE_EXPORT_REASONS`] 的稳定字符串：
///
/// * `world-not-found` — 对 `world_id_hex` 而言没有世界目录，或没有已提交存档；
/// * `being-not-found` — `being_id_text` 不是实体 id，或世界中不存在该 being；
/// * `being-not-alive` — being 的记录表明其已死亡（对应 `world_sim::applier` 的 `NotAlive` 拒绝：
///   一具尸体无所得，而一份已终结生命的命盘是历史问题，而非导出）；
/// * `path-escape` / `symlink` / `case-collision` / `not-a-directory` — CAP-093 的路径安全词汇表，
///   应用于 being id 和 exports 根目录；
/// * `destination-not-writable` — exports 根目录或产物目录无法创建，或已被另一个不同的产物占用；
/// * `too-large` — 命盘超出单文件或总字节预算。
///
/// [`crate::ErrorCode::Internal`] 预留给调用方无法修复的自相矛盾：无法解码的已提交快照，或写入后
/// 无法通过自身校验的产物。
pub fn export_fate_chart(
    data_dir: &Path,
    world_id_hex: &str,
    being_id_text: &str,
    correlation_id: &str,
) -> Result<FateExportReport, ApiError> {
    export_fate_chart_with_budget(
        data_dir,
        world_id_hex,
        being_id_text,
        correlation_id,
        Budget::default(),
    )
}

/// [`export_fate_chart`] 的可注入字节预算版本，使 `too-large` 可测试。
fn export_fate_chart_with_budget(
    data_dir: &Path,
    world_id_hex: &str,
    being_id_text: &str,
    correlation_id: &str,
    budget: Budget,
) -> Result<FateExportReport, ApiError> {
    let world_id = WorldId::from_hex(world_id_hex).map_err(|_| {
        reason_error(
            REASON_WORLD_NOT_FOUND,
            format!("world id {world_id_hex:?} is not a 32-hex world identifier"),
            correlation_id,
        )
    })?;

    // 路径安全先行：路径形态的 being id 会报告为冻结的路径安全原因，而非查找失败，因为调用方的错误
    // 在于字符串的形状。
    paths::validate_relative(being_id_text).map_err(|rejection| {
        super::audit_error(
            paths::Audit::Rejected(rejection),
            "being id",
            correlation_id,
        )
    })?;
    let being_id = EntityId::from_base32(being_id_text).map_err(|_| {
        reason_error(
            REASON_BEING_NOT_FOUND,
            format!("being id {being_id_text:?} is not a 26-character entity identifier"),
            correlation_id,
        )
    })?;
    if being_id.kind() != EntityKind::Being {
        return Err(reason_error(
            REASON_BEING_NOT_FOUND,
            format!(
                "entity {} is a {:?}, not a being",
                being_id.to_base32(),
                being_id.kind()
            ),
            correlation_id,
        ));
    }

    let world_root = crate::catalog::world_paths(data_dir, world_id)
        .root()
        .to_path_buf();
    match fs::symlink_metadata(&world_root) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has an entry at {} that is not a directory",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
        Err(error) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has no directory at {}: {error}",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
    }

    let (latest, snapshot_path) =
        committed_snapshot(data_dir, world_id, correlation_id).map_err(|error| {
            if error.code == crate::ErrorCode::InvalidArgument {
                // `committed_snapshot` 唯一会给出的 INVALID_ARGUMENT 是"没有已提交存档"：对一个导出器
                // 而言，一个无从派生的世界目录就不是一个世界。
                reason_error(REASON_WORLD_NOT_FOUND, error.message, correlation_id)
            } else {
                error
            }
        })?;
    let snapshot_bytes = fs::read(&snapshot_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the snapshot {} of world {}: {error}",
                snapshot_path.display(),
                world_id.to_hex()
            ),
            correlation_id,
        )
    })?;
    let snapshot = decode_snapshot(&snapshot_bytes, correlation_id)?;
    let header = snapshot.header();
    if header.payload_hash != latest.snapshot.payload_hash
        || header.payload_len != latest.snapshot.payload_len
        || header.schema_version != latest.snapshot.schema_version.get()
    {
        return Err(ApiError::internal(
            format!(
                "the save index of world {} disagrees with the snapshot header at {}; refusing to derive a chart from an unfaithful save",
                world_id.to_hex(),
                snapshot_path.display()
            ),
            correlation_id,
        ));
    }
    let state = decode_world_state(&snapshot, correlation_id)?;
    if state.meta.world_id != world_id {
        return Err(ApiError::internal(
            format!(
                "the committed snapshot of world {} holds world {}",
                world_id.to_hex(),
                state.meta.world_id.to_hex()
            ),
            correlation_id,
        ));
    }

    let being = state.society.beings.get(&being_id).ok_or_else(|| {
        reason_error(
            REASON_BEING_NOT_FOUND,
            format!(
                "world {} holds no being {}",
                world_id.to_hex(),
                being_id.to_base32()
            ),
            correlation_id,
        )
    })?;
    if !being.alive {
        return Err(reason_error(
            REASON_BEING_NOT_ALIVE,
            format!(
                "being {} of world {} is dead; a chart is cast for the living",
                being_id.to_base32(),
                world_id.to_hex()
            ),
            correlation_id,
        ));
    }

    let input = derive_birth_input(&state, being_id);
    let chart = fate_engine::compute_chart(&input).map_err(|error| {
        ApiError::internal(
            format!(
                "the derived birth input of being {} is not representable: {error}",
                being_id.to_base32()
            ),
            correlation_id,
        )
    })?;
    let chart_bytes = to_pretty_json(&chart, CHART_FILE, correlation_id)?;
    let chart_hash = hash::sha256_hex(&chart_bytes);

    let world_id_hex_owned = world_id.to_hex();
    let being_id_text_owned = being_id.to_base32();
    let mut files = vec![FileRecord {
        path: CHART_FILE.to_owned(),
        sha256: chart_hash.clone(),
        bytes: chart_bytes.len() as u64,
    }];
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let hash_input: Vec<(String, String, u64)> = files
        .iter()
        .map(|file| (file.path.clone(), file.sha256.clone(), file.bytes))
        .collect();
    let content_hash = content_hash_of(FATE_EXPORT_KIND, &world_id_hex_owned, &hash_input);

    let document = FateManifest {
        schema_version: FATE_EXPORT_SCHEMA_VERSION,
        export_kind: FATE_EXPORT_KIND.to_owned(),
        generator_version: fate_engine::ENGINE_VERSION.to_owned(),
        chart_schema_version: fate_engine::CHART_SCHEMA_VERSION,
        world_id: world_id_hex_owned.clone(),
        being_id: being_id_text_owned.clone(),
        content_hash: content_hash.clone(),
        files,
    };
    let manifest_bytes = to_pretty_json(&document, super::manifest::MANIFEST_FILE, correlation_id)?;

    let total_bytes = chart_bytes.len() as u64 + manifest_bytes.len() as u64;
    if chart_bytes.len() as u64 > budget.max_file_bytes || total_bytes > budget.max_total_bytes {
        return Err(reason_error(
            REASON_TOO_LARGE,
            format!(
                "the fate chart of being {} would be {} bytes (chart {} + manifest {}), above the {} / {} budget",
                being_id_text_owned,
                total_bytes,
                chart_bytes.len(),
                manifest_bytes.len(),
                budget.max_file_bytes,
                budget.max_total_bytes
            ),
            correlation_id,
        ));
    }

    let exports_root = world_root.join(EXPORTS_DIR);
    prepare_exports_root(&world_root, &exports_root, correlation_id)?;
    let artifact = exports_root.join(artifact_name(being_id));
    let created = publish(&artifact, &chart_bytes, &manifest_bytes, correlation_id)?;
    verify_artifact(
        &artifact,
        &chart_bytes,
        &manifest_bytes,
        &document,
        correlation_id,
    )?;

    let file_count = document.files.len() as u32;
    Ok(FateExportReport {
        schema_version: FATE_EXPORT_SCHEMA_VERSION,
        export_kind: FATE_EXPORT_KIND.to_owned(),
        world_id: world_id_hex_owned,
        being_id: being_id_text_owned,
        chart_schema_version: fate_engine::CHART_SCHEMA_VERSION,
        generator_version: fate_engine::ENGINE_VERSION.to_owned(),
        directory: artifact.display().to_string(),
        content_hash,
        chart_hash,
        file_count,
        bytes_written: chart_bytes.len().to_string(),
        created,
        source_tick: state.meta.tick.to_string(),
        source_revision: state.meta.revision.to_string(),
        correlation_id: correlation_id.to_owned(),
    })
}

/// 派生交给 fate-engine 排盘的出生输入。
///
/// 见模块文档：being 没有出生记录，世界也没有地理信息，因此出生是对不变事实——世界 id、世界种子、
/// being 的 id——的确定性代理。世界自身的 `days_per_year` 被尊重（366 天的世界会得到闰年出生），
/// 使代理始终是 [`fate_engine::compute_chart`] 接受的日期。世界 tick、修订号、being 的名字、饥饿与
/// 能量被特意排除在输入之外：一份每个 tick 都变的本命盘既不成为命盘，也不可复现。
fn derive_birth_input(state: &WorldState, being_id: EntityId) -> fate_engine::BirthInput {
    let mut digest = hash::Sha256::new();
    digest.update(BIRTH_PROXY_DOMAIN);
    digest.update(state.meta.world_id.to_hex().as_bytes());
    digest.update(&state.meta.world_seed.to_be_bytes());
    digest.update(&being_id.raw().to_be_bytes());
    let derived = digest.finish();

    let days_per_year: u16 = match state.meta.clock.days_per_year {
        365 | 366 => state.meta.clock.days_per_year,
        // fate-engine 拒绝年份既非 365 也非 366 天的日历。年份奇特的世界仍能得到可导出的命盘；此时
        // 代理年取 365 天，且 `chart.json` 记录排盘所用的代理时钟，故没有任何东西被隐藏。
        _ => 365,
    };

    fate_engine::BirthInput {
        world_id: state.meta.world_id,
        local: LocalDateTime {
            year: proxy_year(
                u32::from_be_bytes([derived[0], derived[1], derived[2], derived[3]]),
                days_per_year,
            ),
            day_of_year: u16::from_be_bytes([derived[4], derived[5]]) % days_per_year,
            hour: derived[6] % 24,
            minute: derived[7] % 60,
            second: u16::from(derived[8] % 60),
            is_epoch_boundary: false,
        },
        clock: WorldClock {
            day_length_ticks: 86_400,
            ticks_per_hour: 3_600,
            days_per_year,
            epoch_name: BIRTH_PROXY_EPOCH.to_owned(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        },
        longitude_east_milli: 0,
        latitude_north_milli: 0,
    }
}

/// 确定性地选取一个具有所需长度的民用年份。
///
/// 代理年份由摘要派生，然后向后走到下一个长度匹配世界 `days_per_year` 的年份。该行走会终止：在
/// 前推格里高利历中闰年最多相隔八年，且下方的兜底覆盖了连 `fate_engine` 的 `astro` 模块都不共享其
/// 规则的日历。
fn proxy_year(seed: u32, days_per_year: u16) -> u32 {
    let wanted = u32::from(days_per_year);
    let mut year = 1 + seed % 4096;
    let mut walked = 0u32;
    while fate_engine::civil_year_days(year) != wanted {
        year += 1;
        walked += 1;
        if walked > 8 {
            return if wanted == 366 { 2000 } else { 2001 };
        }
    }
    year
}

/// 让 `<world>/exports` 存在、成为真实目录，并解析到世界目录内部。
///
/// 复用 CAP-093 的 [`paths::ensure_artifact_directory`]，使符号链接或文件形态的 exports 根目录
/// 以 `.wcexport` 导入所用的同一套措辞被拒绝；随后把规范结果钉在世界根下，这样即便平台的链接检查
/// 漏掉某个重解析点，重定向也无法逃逸。
fn prepare_exports_root(
    world_root: &Path,
    exports_root: &Path,
    correlation_id: &str,
) -> Result<(), ApiError> {
    match fs::create_dir(exports_root) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => {
            return Err(reason_error(
                REASON_DESTINATION_NOT_WRITABLE,
                format!(
                    "cannot create the exports directory {}: {error}",
                    exports_root.display()
                ),
                correlation_id,
            ));
        }
    }
    paths::ensure_artifact_directory(exports_root)
        .map_err(|audit| super::audit_error(audit, "the exports directory", correlation_id))?;

    let canonical_exports = exports_root.canonicalize().map_err(|error| {
        reason_error(
            REASON_DESTINATION_NOT_WRITABLE,
            format!(
                "cannot resolve the exports directory {}: {error}",
                exports_root.display()
            ),
            correlation_id,
        )
    })?;
    let canonical_world = world_root.canonicalize().map_err(|error| {
        reason_error(
            REASON_DESTINATION_NOT_WRITABLE,
            format!(
                "cannot resolve the world directory {}: {error}",
                world_root.display()
            ),
            correlation_id,
        )
    })?;
    if !canonical_exports.starts_with(&canonical_world) {
        return Err(reason_error(
            REASON_SYMLINK,
            format!(
                "the exports directory {} resolves to {}, which is outside the world directory {}",
                exports_root.display(),
                canonical_exports.display(),
                canonical_world.display()
            ),
            correlation_id,
        ));
    }
    Ok(())
}

/// 单个 being 产物的目录名：`fate-<规范 base32>`。
///
/// 由解析后的 id 构造，绝不取自调用方的字符串，因此同一 id 的两种拼写映射到同一个目录，且没有任何
/// 调用方提供的字节进入路径。
fn artifact_name(being_id: EntityId) -> String {
    format!("{ARTIFACT_PREFIX}{}", being_id.to_base32())
}

/// 写入产物，或识别出已就位的一份完全相同的产物。
///
/// 返回本次调用是否创建了目录。字节相同的完整产物不会被重写；该路径下的任何其他东西都被拒绝，因为
/// 导出无法区分一份用户想留着的过期命盘和一份它可以删除的命盘。
fn publish(
    artifact: &Path,
    chart_bytes: &[u8],
    manifest_bytes: &[u8],
    correlation_id: &str,
) -> Result<bool, ApiError> {
    match fs::symlink_metadata(artifact) {
        Ok(_) => {
            if artifact_holds(artifact, chart_bytes, manifest_bytes) {
                return Ok(false);
            }
            Err(reason_error(
                REASON_DESTINATION_NOT_WRITABLE,
                format!(
                    "{} already holds a different fate-chart artifact; delete it to re-export",
                    artifact.display()
                ),
                correlation_id,
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            write_artifact(
                artifact,
                &[(CHART_FILE, chart_bytes)],
                manifest_bytes,
                correlation_id,
            )
            .map_err(|error| {
                reason_error(
                    REASON_DESTINATION_NOT_WRITABLE,
                    error.message,
                    correlation_id,
                )
            })?;
            Ok(true)
        }
        Err(error) => Err(reason_error(
            REASON_DESTINATION_NOT_WRITABLE,
            format!("cannot inspect {}: {error}", artifact.display()),
            correlation_id,
        )),
    }
}

/// `artifact` 处的目录是否与本次调用将写入的产物逐字节相同。
fn artifact_holds(artifact: &Path, chart_bytes: &[u8], manifest_bytes: &[u8]) -> bool {
    let manifest_path = artifact.join(super::manifest::MANIFEST_FILE);
    let chart_path = artifact.join(CHART_FILE);
    match (fs::read(&manifest_path), fs::read(&chart_path)) {
        (Ok(existing_manifest), Ok(existing_chart)) => {
            existing_manifest == manifest_bytes && existing_chart == chart_bytes
        }
        _ => false,
    }
}

/// 重新读取已完成的产物，并证明它能自描述。
///
/// 这正是让"绝无写了一半的产物"可观测的手段：只有当磁盘上的目录能解析为命盘产物、其 manifest 与本次
/// 调用计算的字节逐字段相符、且其命盘重新哈希等于 manifest 所声称的摘要时，导出才报告成功。
fn verify_artifact(
    artifact: &Path,
    chart_bytes: &[u8],
    manifest_bytes: &[u8],
    expected: &FateManifest,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let manifest_path = artifact.join(super::manifest::MANIFEST_FILE);
    let written_manifest = fs::read(&manifest_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot re-read the written manifest {}: {error}",
                manifest_path.display()
            ),
            correlation_id,
        )
    })?;
    if written_manifest != manifest_bytes {
        return Err(ApiError::internal(
            format!(
                "the written manifest {} is not the bytes this export computed",
                manifest_path.display()
            ),
            correlation_id,
        ));
    }
    let document: FateManifest = serde_json::from_slice(&written_manifest).map_err(|error| {
        ApiError::internal(
            format!("the written artifact does not validate as a fate-chart export: {error}"),
            correlation_id,
        )
    })?;
    validate_manifest(&document, expected, correlation_id)?;

    let chart_path = artifact.join(CHART_FILE);
    let written_chart = fs::read(&chart_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot re-read the written chart {}: {error}",
                chart_path.display()
            ),
            correlation_id,
        )
    })?;
    if written_chart != chart_bytes {
        return Err(ApiError::internal(
            format!(
                "the written chart {} is not the bytes this export computed",
                chart_path.display()
            ),
            correlation_id,
        ));
    }
    let recomputed = hash::sha256_hex(&written_chart);
    if recomputed != expected.files[0].sha256
        || written_chart.len() as u64 != expected.files[0].bytes
    {
        return Err(ApiError::internal(
            format!(
                "the written chart {} re-hashes to {recomputed}, not to the digest its manifest claims",
                chart_path.display()
            ),
            correlation_id,
        ));
    }
    // 无法解析为 JSON 的命盘仍可能重新哈希一致；解析它，以便确知产物对其消费者可读，而不仅完好。
    serde_json::from_slice::<serde_json::Value>(&written_chart).map_err(|error| {
        ApiError::internal(
            format!(
                "the written chart {} is not parseable JSON: {error}",
                chart_path.display()
            ),
            correlation_id,
        )
    })?;
    Ok(())
}

/// 校验重新读取的 manifest 与本次导出本想写入的 manifest 是否一致，以及它是否自洽。
fn validate_manifest(
    document: &FateManifest,
    expected: &FateManifest,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let fail = |message: String| ApiError::internal(message, correlation_id);
    if document.schema_version != FATE_EXPORT_SCHEMA_VERSION {
        return Err(fail(format!(
            "the written manifest has schema version {}, not {FATE_EXPORT_SCHEMA_VERSION}",
            document.schema_version
        )));
    }
    if document.export_kind != FATE_EXPORT_KIND {
        return Err(fail(format!(
            "the written manifest has export kind {:?}, not {FATE_EXPORT_KIND:?}",
            document.export_kind
        )));
    }
    if document.chart_schema_version != fate_engine::CHART_SCHEMA_VERSION {
        return Err(fail(format!(
            "the written manifest has chart schema version {}, not {}",
            document.chart_schema_version,
            fate_engine::CHART_SCHEMA_VERSION
        )));
    }
    if document.generator_version != fate_engine::ENGINE_VERSION {
        return Err(fail(format!(
            "the written manifest names generator {:?}, not {:?}",
            document.generator_version,
            fate_engine::ENGINE_VERSION
        )));
    }
    if document.world_id != expected.world_id || document.being_id != expected.being_id {
        return Err(fail(format!(
            "the written manifest names ({}, {}), not ({}, {})",
            document.world_id, document.being_id, expected.world_id, expected.being_id
        )));
    }
    if document.files.len() != 1 || document.files[0].path != CHART_FILE {
        return Err(fail(
            "the written manifest does not list exactly one chart.json payload".to_owned(),
        ));
    }
    if document.content_hash != expected.content_hash {
        return Err(fail(format!(
            "the written manifest has content hash {}, not {}",
            document.content_hash, expected.content_hash
        )));
    }
    let hash_input: Vec<(String, String, u64)> = document
        .files
        .iter()
        .map(|file| (file.path.clone(), file.sha256.clone(), file.bytes))
        .collect();
    let recomputed = content_hash_of(FATE_EXPORT_KIND, &document.world_id, &hash_input);
    if recomputed != document.content_hash {
        return Err(fail(format!(
            "the written manifest's content hash {} does not bind its own files[] ({recomputed})",
            document.content_hash
        )));
    }
    Ok(())
}

/// 把值序列化为产物的美化 JSON，并带一个结尾换行。
fn to_pretty_json<T: Serialize>(
    value: &T,
    name: &str,
    correlation_id: &str,
) -> Result<Vec<u8>, ApiError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| {
        ApiError::internal(format!("cannot serialise {name}: {error}"), correlation_id)
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// 构造一个在 `details.reason` 中携带稳定原因码的拒绝。
fn reason_error(
    reason: &'static str,
    message: impl Into<String>,
    correlation_id: &str,
) -> ApiError {
    debug_assert!(
        FATE_EXPORT_REASONS.contains(&reason),
        "reason {reason:?} is not in the frozen set"
    );
    ApiError::invalid_argument(message, correlation_id).with_details(json!({ "reason": reason }))
}

#[cfg(test)]
mod vocabulary_tests {
    use super::paths::RejectReason;
    use super::*;

    #[test]
    fn the_path_reasons_are_the_cap_093_words_not_new_ones() {
        assert_eq!(REASON_TOO_LARGE, RejectReason::TooLarge.as_str());
        assert_eq!(REASON_PATH_ESCAPE, RejectReason::PathEscape.as_str());
        assert_eq!(REASON_SYMLINK, RejectReason::Symlink.as_str());
        assert_eq!(REASON_CASE_COLLISION, RejectReason::CaseCollision.as_str());
        assert_eq!(REASON_NOT_A_DIRECTORY, RejectReason::NotADirectory.as_str());
    }

    #[test]
    fn the_reason_set_is_closed_and_kebab_case() {
        let mut seen: Vec<&str> = FATE_EXPORT_REASONS.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen.len(),
            FATE_EXPORT_REASONS.len(),
            "duplicate reason code"
        );
        for reason in FATE_EXPORT_REASONS {
            assert!(
                reason.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "reason {reason:?} is not a lower-kebab code"
            );
        }
    }

    #[test]
    fn the_artifact_name_is_built_from_the_parsed_id() {
        for counter in [1u128, 2, 42, u128::from(u64::MAX)] {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("a being id");
            let name = artifact_name(id);
            assert_eq!(name, format!("fate-{}", id.to_base32()));
            assert!(name.is_ascii());
            assert!(!name.contains('\\') && !name.contains('/') && !name.contains(':'));
            paths::validate_relative(&name).expect("the artifact name is a safe relative path");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::manifest::MANIFEST_FILE;
    use super::*;

    use world_domain::BasisPoints;
    use world_sim::Being;

    use crate::test_support::{TempDataDir, seed_world_with};

    fn being_id(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("a being id")
    }

    fn a_location() -> EntityId {
        EntityId::from_parts(EntityKind::Location, 1).expect("a location id")
    }

    fn a_being(id: EntityId, alive: bool) -> Being {
        Being {
            id,
            name: format!("being-{}", id.to_base32()),
            location: a_location(),
            hunger: BasisPoints::new(1_000),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive,
        }
    }

    /// 播种一个世界，其社会持有 `beings`（id、是否存活）并带一份已提交存档。
    fn seed(dir: &Path, world_id: WorldId, tick: u64, revision: u64, beings: &[(EntityId, bool)]) {
        seed_world_with(dir, world_id, "fate-export", tick, revision, |world| {
            for (id, alive) in beings {
                world.society.beings.insert(*id, a_being(*id, *alive));
            }
        });
    }

    fn export(
        dir: &Path,
        world_id: WorldId,
        being: EntityId,
    ) -> Result<FateExportReport, ApiError> {
        export_fate_chart(dir, &world_id.to_hex(), &being.to_base32(), "corr-test")
    }

    fn reason_of(error: &ApiError) -> &str {
        error
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(serde_json::Value::as_str)
            .expect("a refusal must carry details.reason")
    }

    fn fixture(label: &str) -> (TempDataDir, WorldId, EntityId) {
        let scratch = TempDataDir::new(label);
        let world_id = WorldId::from_bytes([0x33; 16]);
        let being = being_id(7);
        seed(scratch.path(), world_id, 5, 1, &[(being, true)]);
        (scratch, world_id, being)
    }

    /// 必需的守卫：相同事实、从零开始、两次导出，得到相同字节。
    #[test]
    fn exporting_twice_produces_byte_identical_artifacts() {
        let (scratch, world_id, being) = fixture("fate-determinism");

        let first = export(scratch.path(), world_id, being).expect("first export");
        let directory = PathBuf::from(&first.directory);
        let chart_first = fs::read(directory.join(CHART_FILE)).expect("read chart.json");
        let manifest_first = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");

        fs::remove_dir_all(&directory).expect("delete the first artifact");
        let second = export(scratch.path(), world_id, being).expect("second export");
        let second_directory = PathBuf::from(&second.directory);
        let chart_second = fs::read(second_directory.join(CHART_FILE)).expect("read chart.json");
        let manifest_second =
            fs::read(second_directory.join(MANIFEST_FILE)).expect("read manifest");

        println!(
            "first  chart.json sha256={} manifest.json sha256={} content_hash={}",
            hash::sha256_hex(&chart_first),
            hash::sha256_hex(&manifest_first),
            first.content_hash
        );
        println!(
            "second chart.json sha256={} manifest.json sha256={} content_hash={}",
            hash::sha256_hex(&chart_second),
            hash::sha256_hex(&manifest_second),
            second.content_hash
        );

        assert_eq!(chart_first, chart_second, "chart.json must be identical");
        assert_eq!(
            manifest_first, manifest_second,
            "manifest.json must be identical"
        );
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(first.chart_hash, second.chart_hash);
        assert!(
            first.created && second.created,
            "both exports wrote the artifact"
        );
    }

    #[test]
    fn re_exporting_over_a_complete_artifact_is_an_idempotent_no_op() {
        let (scratch, world_id, being) = fixture("fate-idempotent");
        let first = export(scratch.path(), world_id, being).expect("first export");
        let directory = PathBuf::from(&first.directory);
        let manifest_before = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");

        let second = export(scratch.path(), world_id, being).expect("re-export");
        assert!(first.created, "the first call creates the artifact");
        assert!(!second.created, "the second call recognises the artifact");
        assert_eq!(first.directory, second.directory);
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(
            manifest_before,
            fs::read(directory.join(MANIFEST_FILE)).expect("read manifest"),
            "an idempotent re-export must not rewrite the manifest"
        );
    }

    #[test]
    fn the_chart_does_not_change_when_the_world_ticks() {
        let being = being_id(11);
        let world_id = WorldId::from_bytes([0x44; 16]);

        let early = TempDataDir::new("fate-tick-early");
        seed(early.path(), world_id, 5, 1, &[(being, true)]);
        let early_report = export(early.path(), world_id, being).expect("export at tick 5");
        let early_chart =
            fs::read(PathBuf::from(&early_report.directory).join(CHART_FILE)).expect("read chart");

        let late = TempDataDir::new("fate-tick-late");
        seed(late.path(), world_id, 900, 77, &[(being, true)]);
        let late_report = export(late.path(), world_id, being).expect("export at tick 900");
        let late_chart =
            fs::read(PathBuf::from(&late_report.directory).join(CHART_FILE)).expect("read chart");

        assert_eq!(
            early_chart, late_chart,
            "a natal chart must not depend on the tick it is exported at"
        );
        assert_eq!(early_report.content_hash, late_report.content_hash);
        assert_ne!(
            early_report.source_tick, late_report.source_tick,
            "the report still names which tick it read, so the invariance is provable"
        );
    }

    #[test]
    fn path_escape_attempts_are_refused_with_the_frozen_reason() {
        let (scratch, world_id, _being) = fixture("fate-escapes");
        let escapes = [
            "..",
            "../../../etc",
            "C:\\Windows\\System32",
            "\\\\server\\share\\fate",
            "D:\\evil",
            "fate-../../etc",
            "/absolute/etc",
            "....//....//etc",
        ];
        for attempt in escapes {
            let outcome =
                export_fate_chart(scratch.path(), &world_id.to_hex(), attempt, "corr-escape");
            let error = outcome.expect_err(&format!("{attempt:?} must be refused"));
            assert_eq!(
                error.code.as_str(),
                "INVALID_ARGUMENT",
                "{attempt:?} must be an argument refusal"
            );
            assert_eq!(
                reason_of(&error),
                REASON_PATH_ESCAPE,
                "{attempt:?} must report the frozen path-escape reason, got {:?}",
                reason_of(&error)
            );
            println!(
                "escape {attempt:?} refused: code={} reason={}",
                error.code.as_str(),
                reason_of(&error)
            );
        }

        let exports_root = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .join(EXPORTS_DIR);
        if exports_root.is_dir() {
            let entries: Vec<_> = fs::read_dir(&exports_root)
                .expect("read the exports root")
                .collect();
            assert!(
                entries.is_empty(),
                "a refused export must not create anything: {entries:?}"
            );
        }
    }

    #[test]
    fn an_unknown_world_is_refused() {
        let scratch = TempDataDir::new("fate-no-world");
        let world_id = WorldId::from_bytes([0x55; 16]);
        let error = export(scratch.path(), world_id, being_id(1))
            .expect_err("a world that was never seeded has no chart");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_WORLD_NOT_FOUND);
        assert!(
            !crate::catalog::world_paths(scratch.path(), world_id)
                .root()
                .exists(),
            "a failed lookup must not materialise a world directory"
        );
    }

    #[test]
    fn a_world_id_that_is_not_a_world_id_is_refused_as_world_not_found() {
        let scratch = TempDataDir::new("fate-bad-world-id");
        let error = export_fate_chart(
            scratch.path(),
            "not-a-world-id",
            &being_id(1).to_base32(),
            "corr",
        )
        .expect_err("a malformed world id cannot name a world");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_WORLD_NOT_FOUND);
    }

    #[test]
    fn an_unknown_being_is_refused() {
        let (scratch, world_id, _being) = fixture("fate-no-being");
        let error = export(scratch.path(), world_id, being_id(9_999)).expect_err("no such being");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_BEING_NOT_FOUND);

        let malformed =
            export_fate_chart(scratch.path(), &world_id.to_hex(), "NOT-A-BEING-ID", "corr")
                .expect_err("a malformed being id is not a being");
        assert_eq!(reason_of(&malformed), REASON_BEING_NOT_FOUND);
    }

    #[test]
    fn a_dead_being_is_refused() {
        let scratch = TempDataDir::new("fate-dead");
        let world_id = WorldId::from_bytes([0x66; 16]);
        let dead = being_id(3);
        seed(scratch.path(), world_id, 12, 4, &[(dead, false)]);

        let error = export(scratch.path(), world_id, dead).expect_err("a corpse has no chart");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_BEING_NOT_ALIVE);
        println!(
            "dead being refused: code={} reason={} message={}",
            error.code.as_str(),
            reason_of(&error),
            error.message
        );
    }

    #[test]
    fn an_oversized_chart_is_refused_by_the_budget() {
        let (scratch, world_id, being) = fixture("fate-too-large");
        let error = export_fate_chart_with_budget(
            scratch.path(),
            &world_id.to_hex(),
            &being.to_base32(),
            "corr",
            Budget {
                max_file_bytes: 8,
                max_total_bytes: u64::MAX,
            },
        )
        .expect_err("an 8-byte budget cannot hold a chart");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_TOO_LARGE);

        let total = export_fate_chart_with_budget(
            scratch.path(),
            &world_id.to_hex(),
            &being.to_base32(),
            "corr",
            Budget {
                max_file_bytes: u64::MAX,
                max_total_bytes: 8,
            },
        )
        .expect_err("an 8-byte total budget cannot hold a chart");
        assert_eq!(reason_of(&total), REASON_TOO_LARGE);

        let artifact = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .join(EXPORTS_DIR)
            .join(artifact_name(being));
        assert!(
            !artifact.exists(),
            "a refused export must leave no artifact behind"
        );
    }

    #[test]
    fn an_exports_root_that_is_a_file_is_refused() {
        let (scratch, world_id, being) = fixture("fate-exports-file");
        let world_root = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .to_path_buf();
        fs::write(world_root.join(EXPORTS_DIR), b"not a directory")
            .expect("occupy the exports root");

        let error =
            export(scratch.path(), world_id, being).expect_err("a file is not an exports root");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_NOT_A_DIRECTORY);
    }

    #[test]
    fn a_destination_occupied_by_a_foreign_artifact_is_refused() {
        let (scratch, world_id, being) = fixture("fate-occupied");
        let first = export(scratch.path(), world_id, being).expect("first export");
        let directory = PathBuf::from(&first.directory);
        fs::write(directory.join(CHART_FILE), b"{\"tampered\": true}\n").expect("tamper the chart");

        let error = export(scratch.path(), world_id, being)
            .expect_err("a different artifact is not overwritten");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_DESTINATION_NOT_WRITABLE);
        assert_eq!(
            fs::read(directory.join(CHART_FILE)).expect("read the tampered chart"),
            b"{\"tampered\": true}\n",
            "the refusal must leave the existing artifact exactly as it was"
        );
    }

    #[test]
    fn the_written_artifact_names_every_field_fate_engine_computed() {
        let (scratch, world_id, being) = fixture("fate-manifest");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);

        assert_eq!(report.being_id, being.to_base32());
        assert_eq!(report.world_id, world_id.to_hex());
        assert_eq!(report.file_count, 1);
        assert_eq!(report.export_kind, FATE_EXPORT_KIND);
        assert_eq!(report.generator_version, fate_engine::ENGINE_VERSION);
        assert_eq!(
            report.chart_schema_version,
            fate_engine::CHART_SCHEMA_VERSION
        );
        assert_eq!(
            directory.file_name().and_then(|name| name.to_str()),
            Some(artifact_name(being).as_str())
        );

        let manifest_text =
            fs::read_to_string(directory.join(MANIFEST_FILE)).expect("read manifest.json");
        for forbidden in ["exported_at", "timestamp", "generated_at", "tick"] {
            assert!(
                !manifest_text.contains(forbidden),
                "manifest.json must not carry {forbidden:?}: {manifest_text}"
            );
        }
        let document: FateManifest =
            serde_json::from_str(&manifest_text).expect("manifest.json parses");
        assert_eq!(document.files.len(), 1);
        assert_eq!(document.files[0].path, CHART_FILE);
        assert_eq!(document.files[0].sha256, report.chart_hash);
        assert_eq!(document.content_hash, report.content_hash);

        let chart_text = fs::read_to_string(directory.join(CHART_FILE)).expect("read chart.json");
        let chart: serde_json::Value =
            serde_json::from_str(&chart_text).expect("chart.json parses");
        for field in ["input", "bazi", "ziwei"] {
            assert!(
                chart.get(field).is_some(),
                "chart.json must keep the {field} block fate-engine produced"
            );
        }
        for field in [
            "year_pillar",
            "month_pillar",
            "day_pillar",
            "hour_pillar",
            "element_counts",
        ] {
            assert!(
                chart["bazi"].get(field).is_some(),
                "chart.json must keep bazi.{field}"
            );
        }
        let ziwei = &chart["ziwei"];
        assert_eq!(
            ziwei["palaces"].as_array().map(Vec::len),
            Some(fate_engine::PALACE_COUNT)
        );
        assert!(ziwei.get("body_palace").is_some());
        assert!(
            ziwei["palaces"][0]["stars"]
                .as_array()
                .is_some_and(|stars| !stars.is_empty()),
            "the twelve palaces must carry their main stars"
        );

        println!(
            "artifact {} files={} chart_bytes={} manifest_bytes={}",
            directory.display(),
            report.file_count,
            chart_text.len(),
            manifest_text.len()
        );
    }

    #[test]
    fn a_lowercase_being_id_lands_in_the_same_canonical_directory() {
        let (scratch, world_id, being) = fixture("fate-case");
        let canonical = export(scratch.path(), world_id, being).expect("canonical export");
        let lowercase = export_fate_chart(
            scratch.path(),
            &world_id.to_hex(),
            &being.to_base32().to_lowercase(),
            "corr",
        )
        .expect("a lowercase id is the same id");
        assert_eq!(canonical.directory, lowercase.directory);
        assert!(
            !lowercase.created,
            "the canonical artifact was already there"
        );
        assert_eq!(canonical.being_id, lowercase.being_id);
    }

    #[test]
    fn a_tampered_artifact_fails_its_own_verification() {
        let (scratch, world_id, being) = fixture("fate-verify");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);

        let chart_text = fs::read(directory.join(CHART_FILE)).expect("read chart.json");
        let manifest_text = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");
        let document: FateManifest =
            serde_json::from_slice(&manifest_text).expect("manifest parses");

        let mut tampered = chart_text;
        tampered.push(b' ');
        let error = verify_artifact(&directory, &tampered, &manifest_text, &document, "corr")
            .expect_err("bytes that are not the computed bytes must fail");
        assert_eq!(error.code.as_str(), "INTERNAL");
        println!(
            "tampered artifact refused: code={} message={}",
            error.code.as_str(),
            error.message
        );
    }

    #[test]
    fn a_manifest_that_lies_about_its_files_is_refused() {
        let (scratch, world_id, being) = fixture("fate-manifest-tamper");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);

        let manifest_text = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");
        let mut document: FateManifest =
            serde_json::from_slice(&manifest_text).expect("manifest parses");
        // 一份记录长度不可能是其自身文件长度的 manifest，就不是 manifest。
        document.files[0].bytes += 1;
        let error = validate_manifest(&document, &document, "corr")
            .expect_err("a manifest must bind its own files[]");
        assert_eq!(error.code.as_str(), "INTERNAL");
    }

    #[test]
    fn the_proxy_birth_respects_the_world_year_length_and_is_stable() {
        let derive = |days_per_year: u16, seed: [u8; 8]| -> (u64, u64, u64) {
            let world_id = WorldId::from_bytes([0x77; 16]);
            let scratch = TempDataDir::new("fate-proxy");
            let being = being_id(21);
            seed_world_with(scratch.path(), world_id, "fate-proxy", 5, 1, |world| {
                world.meta.world_seed = u64::from_be_bytes(seed);
                world.meta.clock.days_per_year = days_per_year;
                world.society.beings.insert(being, a_being(being, true));
            });
            let report = export_fate_chart(
                scratch.path(),
                &world_id.to_hex(),
                &being.to_base32(),
                "corr",
            )
            .expect("export a proxy birth");
            let text = fs::read_to_string(PathBuf::from(&report.directory).join(CHART_FILE))
                .expect("read chart.json");
            let chart: serde_json::Value = serde_json::from_str(&text).expect("chart parses");
            (
                chart["input"]["local"]["year"].as_u64().expect("year"),
                chart["input"]["local"]["day_of_year"]
                    .as_u64()
                    .expect("day of year"),
                chart["input"]["clock"]["days_per_year"]
                    .as_u64()
                    .expect("days per year"),
            )
        };

        let (year_365, day_365, written_365) = derive(365, [1, 2, 3, 4, 5, 6, 7, 8]);
        let (year_366, day_366, written_366) = derive(366, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(written_365, 365);
        assert_eq!(written_366, 366);
        assert_eq!(
            fate_engine::civil_year_days(u32::try_from(year_365).expect("year fits")),
            365,
            "a 365-day world must get a common-year proxy birth"
        );
        assert_eq!(
            fate_engine::civil_year_days(u32::try_from(year_366).expect("year fits")),
            366,
            "a 366-day world must get a leap-year proxy birth"
        );
        assert!(day_365 < 365 && day_366 < 366);

        // 相同事实，相同代理：派生没有隐藏输入。
        let again = derive(365, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!((year_365, day_365, written_365), again);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_at_the_exports_root_cannot_redirect_the_export() {
        let (scratch, world_id, being) = fixture("fate-junction");
        let world_root = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .to_path_buf();
        let exports_root = world_root.join(EXPORTS_DIR);
        let outside = scratch.path().join("outside-exports");
        fs::create_dir_all(&outside).expect("create the outside directory");

        let created = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&exports_root)
            .arg(&outside)
            .output();
        if !matches!(&created, Ok(output) if output.status.success()) {
            eprintln!(
                "UNAVAILABLE: could not create a junction in {:?}: {created:?}",
                scratch.path()
            );
            return;
        }

        let error = export(scratch.path(), world_id, being)
            .expect_err("a redirected exports root must be refused");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        let reason = reason_of(&error);
        assert!(
            reason == REASON_SYMLINK || reason == REASON_PATH_ESCAPE,
            "expected symlink or path-escape, got {reason:?}"
        );
        println!(
            "junction exports root refused: code={} reason={}",
            error.code.as_str(),
            reason
        );
        let leaked: Vec<_> = fs::read_dir(&outside)
            .expect("read the outside directory")
            .collect();
        assert!(
            leaked.is_empty(),
            "a refused export must not write through a junction: {leaked:?}"
        );
    }

    /// 报告就是宿主记录日志的内容；它必须指明自己写入的产物，绝不能是猜测。
    #[test]
    fn the_report_carries_the_digests_a_log_line_needs() {
        let (scratch, world_id, being) = fixture("fate-report");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);
        let chart_path = directory.join(CHART_FILE);

        assert_eq!(
            report.chart_hash,
            hash::sha256_hex(&fs::read(&chart_path).expect("read chart.json"))
        );
        assert_eq!(
            report.bytes_written,
            fs::metadata(&chart_path)
                .expect("stat chart.json")
                .len()
                .to_string()
        );
        assert_eq!(report.correlation_id, "corr-test");
        assert_eq!(report.content_hash.len(), 64);
        assert_eq!(report.chart_hash.len(), 64);
    }
}
