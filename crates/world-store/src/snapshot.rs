//! 快照文件：容器字节、原子写入与经过校验的读取。
//!
//! 布局（`docs/10-performance-budgets-and-transport.md` §2.3）：
//!
//! ```text
//! magic("WCSNAP\0\0") | format_version(u16) | codec(u8) | schema_version(u32)
//! | payload_hash(32) | payload_len(u64) | payload
//! ```
//!
//! 格式 v1 原样保存未压缩载荷，因此文件恰好是 55 字节文件头加上
//! `payload_len` 字节。`payload_hash` 是对未压缩载荷做的 blake3，因此编码不属于内容身份：
//! 若将来某个编解码器压缩载荷，同一世界状态的两种编码仍会哈希相等，
//! 而这正是 SQLite 指针与确定性检查所比较的东西
//! （`docs/05` §9.2、`docs/10` §2.3）。
//!
//! # 写入协议（`docs/10` §2.3、§7）
//!
//! 1. 在内存中序列化容器，文件头由载荷推导；
//! 2. 在目标**同一目录**中写一个唯一命名的临时文件
//!    （同一卷，因此替换是重命名而非复制）；
//! 3. `flush` + `sync_all`，让字节在任何东西指向它之前就已持久化；
//! 4. 重新打开并校验临时文件（魔数、版本、长度、哈希）——读不回来的文件
//!    绝不允许成为已提交的快照；
//! 5. 原子替换目标，对可重试的共享/锁失败做有限次重试；
//! 6. 重新读取目标并校验哈希，然后报告 [`SnapshotCommit`]。
//!
//! 上一代从不会被先删除：它一直是已提交文件，直到第 5 步
//! 成功；在此之前任何失败都不会触碰它，因此“保存失败”绝不可能
//! 意味着“最后一份好快照没了”。
//!
//! # 平台说明
//!
//! Windows 上的 `std::fs::rename` 是带 `MOVEFILE_REPLACE_EXISTING` 的 `MoveFileExW`——即文档记载的
//! *后备方案*（`docs/10` §7）。首选的 `ReplaceFileW` 路径需要 `windows-sys` 和 `unsafe`，
//! 而本 crate 禁用它们，因此 v1 使用后备方案；取舍见 `README.md`。

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::codec::{Codec, CodecError};
use crate::error::{Field, IoFailure, SnapshotError};
use crate::header::{HEADER_LEN, SnapshotHeader, decode_header};

/// 本构建写入并读取的载荷 schema 版本。
///
/// schema 变更就是一次迁移（`docs/10` §2.4）：提升版本、保留旧读取器或加入
/// 迁移器，并在发布前证明 `N → N+1` 往返。绝不复用版本号。
///
/// 这里只列出当前版本。`1` 是 `world-sim` 的 `Society.intents` 之前的布局（JOB-0005）；
/// 当前读取器会误解那些字节，因此容器在文件头处拒绝它们，而不是让解码产生看似合理的垃圾。
/// `6` 是 `Narrative.archived_through`/`archive_digest`（JOB-0073）之前的布局，因同样原因拒绝：
/// 一份没有说明日志归档到何处的快照，不能被当作日志完整的快照来读。
///
/// `7` 是 CAP-044 给每个人物钱包（`Economy::purses`）、给每个市场特许 tick（`Market::chartered_at`）之前的布局，
/// 与其余版本同理拒绝——一个钱只在国库里的世界，不同于每个人都能持币的世界；按 `8` 读它会凭空造出钱包。
///
/// `8` 是每个事件都携带发生地点之前的布局（JOB-0087，`Narrative.events` 增加了 `EventEnvelope.place`），
/// 与其余版本同理拒绝——一个说不出事情发生在哪里的事件日志，不同于能说出的日志；按 `9` 读旧字节会让 `caused_by` 之后每个字段错位。
///
/// `17` 是 `WorldState` 增加 `rules`（JOB-0114，`WorldRules`）之前的布局，与其余同理拒绝：
/// 一个日长、饥饿阈值和税率隐含在恰好运行的代码里的世界，不同于携带这些值的世界；按 `18` 读旧字节会让 `material` 之后的字段错位。
///
/// `18` 是 `Vehicle` 增加 `in_transit`（JOB-0116，`Option<Transit>`）之前的布局，与其余同理拒绝：
/// 一个板车在同一 tick 穿越区域的世界，不同于道路要走上几天的世界；按 `19` 读旧字节会把每辆载具都解成永久停驶。
///
/// `21` 是 `WorldState` 追加 `hydro`（R4，水文段：10 km² 流域的网格常数、产流系数与 1,000 格土壤含水量）之前的布局，
/// 照例拒绝：一个水只存在于代码里、跑完就丢的世界不是同一个世界，而按 `22` 去读 `21` 的字节会把 `hydro` 的长度前缀吃成后面字段的值。
///
/// `22` 是 `WorldMeta` 追加 `calibration_digest`（R5a，这个世界用的是哪一套水文校准数据）之前的布局，
/// 照例拒绝：一个不记自己用哪套校准参数的世界，重放时只能拿**当前**常数去解释它，
/// 而「参数包变更会让回放拒绝」正是这一项存在的理由。按 `23` 去读 `22` 的字节，会把摘要的 32 字节读成紧随其后的字段。
///
/// `23` 是 `WorldState` 追加 `water`（R6，供水账：水源/水厂/管网/用户四段的日账与年账）之前的布局，
/// 照例拒绝：一个取了多少水、漏了多少、有多少人没喝上水都算不出来的世界，不是同一个世界；
/// 而按 `24` 去读 `23` 的字节，会把 `water` 的长度前缀吃成后面字段的值。
///
/// `24` 是 `WaterNet` 追加 `stored_ml` / `storage_capacity_ml`（R8，跨日蓄水）之前的布局，
/// 照例拒绝：一个水账里没有水库的世界不是同一个世界——它的每一天都只能花当天降下来的雨，
/// 而按 `25` 去读 `24` 的字节会把 `stored_ml` 的长度前缀读成 `storage_capacity_ml` 的第一个数。
///
/// `25` 是 `Society` 追加 `births`（R19，出生台账：出生日、时、分、四柱、性别、父母、祖德）
/// 之前的布局，照例拒绝：一个没有出生台账的世界只能按年龄反推八字，读档后同一个人的
/// 本命盘与性别会漂移；而按 `26` 去读 `25` 的字节会把 `births` 的长度前缀吃成后面字段的值。
///
/// `26` 是 `BirthRecord` 追加 `household_id`（R22，出生户号）之前的布局，照例拒绝：
/// 一个没有出生户号的台账会在读档后把同户关系丢掉；而按 `27` 去读 `26` 的字节会把
/// `household_id` 的位置吃成下一个字段的值。
///
/// `27` 是 `Society` 追加 `households`（R26，户实体：户号、成立 tick、成员表）之前的布局，
/// 照例拒绝：一个没有户实体的世界只能把户当台账标签，读档后同户成员会退回分组；
/// 而按 `28` 去读 `27` 的字节会把 `households` 的长度前缀吃成后面字段的值。
///
/// `37` 是 `Polity` 追加合法性、税收遵从、动荡度与上一世界日税入（R51，政治 v1）之后的布局；
/// `36` 及更旧一律拒绝：按 `37` 去读 `36` 的字节会把四个新标量吃成 `treasury` 之后的
/// 垃圾，而按 `36` 读 `37` 会把四个标量当成后面聚合的前缀——两者都不是那份存档当时的世界。
/// R81 把 `40`（`WorldState` 追加 `parcel_practices`）变成唯一支持版本。
pub const SUPPORTED_SCHEMA_VERSIONS: &[u32] = &[40];

/// 放弃前尝试原子替换的次数。
const REPLACE_ATTEMPTS: u32 = 6;

/// 替换尝试之间的首次退避，每次翻倍（5、10、20、40、80 毫秒）。
const REPLACE_BACKOFF_FIRST_MILLIS: u64 = 5;

/// 单次退避的上限，避免病态锁让保存长时间停滞。
const REPLACE_BACKOFF_MAX_MILLIS: u64 = 200;

/// 区分同一进程内创建的临时文件。
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 经过校验的快照：文件头加上（未压缩的）载荷字节。
///
/// [`read_snapshot`] 返回的 `Snapshot` 已经校验过魔数、格式版本、编解码器标签、
/// 长度与 blake3 哈希；没有任何内容是猜出来的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    header: SnapshotHeader,
    payload: Vec<u8>,
}

impl Snapshot {
    /// 从载荷字节构造快照，推导哈希与长度。
    #[must_use]
    pub fn new(payload: impl Into<Vec<u8>>, schema_version: u32, codec: Codec) -> Self {
        let payload = payload.into();
        let header = SnapshotHeader::new(codec, schema_version, &payload);
        Self { header, payload }
    }

    /// 解码后的文件头。
    #[must_use]
    pub fn header(&self) -> &SnapshotHeader {
        &self.header
    }

    /// 文件头中保存的容器格式版本。
    #[must_use]
    pub fn format_version(&self) -> u16 {
        self.header.format_version
    }

    /// 文件头中的编解码器标签。
    #[must_use]
    pub fn codec(&self) -> Codec {
        self.header.codec
    }

    /// 文件头中的载荷 schema 版本。
    #[must_use]
    pub fn schema_version(&self) -> u32 {
        self.header.schema_version
    }

    /// 未压缩的载荷字节。
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// 消耗快照，产出载荷。
    #[must_use]
    pub fn into_payload(self) -> Vec<u8> {
        self.payload
    }

    /// 载荷的 blake3 内容身份——SQLite 指针与重放所比较的值。
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.header.payload_hash
    }

    /// 以小写十六进制表示的内容身份。
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        self.header.payload_hash_hex()
    }

    /// 用载荷自带的编解码器标签解码载荷。
    ///
    /// 错误属于编解码器层面：容器格式正确但载荷与 `T` 不匹配属于
    /// 编程错误（schema 用错），而不是文件损坏。
    pub fn decode_typed<T>(&self) -> Result<T, CodecError>
    where
        T: DeserializeOwned,
    {
        self.header.codec.deserialize(&self.payload)
    }

    /// 把容器编码为其磁盘字节。
    #[must_use]
    pub fn encode_file(&self) -> Vec<u8> {
        let header = self.header.encode();
        let mut bytes = Vec::with_capacity(HEADER_LEN + self.payload.len());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&self.payload);
        bytes
    }

    /// 解析并完整校验容器字节。
    ///
    /// 顺序决定报错是否有用：先看结构（截断、魔数、版本），再拿声明长度对比实际存在的
    /// 字节数，最后校验哈希。比 `payload_len` 短的载荷属于*截断*（`Corrupt`）；
    /// 比 `payload_len` 长的载荷意味着文件头在撒谎（`LengthMismatch`）。
    pub fn decode_file(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let header = decode_header(bytes)?;
        let body = &bytes[HEADER_LEN..];
        let found = body.len() as u64;

        if found < header.payload_len {
            return Err(SnapshotError::corrupt(
                Field::File,
                format!(
                    "file truncated: header declares {} payload bytes, only {} present",
                    header.payload_len, found
                ),
            ));
        }
        if found > header.payload_len {
            return Err(SnapshotError::length_mismatch(
                Field::PayloadLen,
                header.payload_len,
                found,
            ));
        }

        let payload = body.to_vec();
        let actual = blake3::hash(&payload);
        if actual.as_bytes() != &header.payload_hash {
            return Err(SnapshotError::corrupt(
                Field::PayloadHash,
                format!(
                    "header declares {}, actual payload is {}",
                    header.payload_hash_hex(),
                    actual.to_hex()
                ),
            ));
        }

        Ok(Self { header, payload })
    }

    /// 只解码文件头，不碰载荷。
    ///
    /// 用于在哈希一个可能上 GB 的载荷之前，先拒绝不支持的 `schema_version`。
    pub fn inspect_header(bytes: &[u8]) -> Result<SnapshotHeader, SnapshotError> {
        decode_header(bytes)
    }
}

/// 一次成功的 [`write_snapshot`] 实际提交了什么。
///
/// 调用方（world-sim / SQLite 指针事务）记录 `content_hash` 与
/// `schema_version`；它无需重读文件就能知道写了什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotCommit {
    /// 最终快照路径（此时临时文件已不在）。
    pub path: PathBuf,
    /// 写入的容器格式版本。
    pub format_version: u16,
    /// 写入的编解码器标签。
    pub codec: Codec,
    /// 写入的载荷 schema 版本。
    pub schema_version: u32,
    /// 未压缩载荷的 blake3。
    pub content_hash: [u8; 32],
    /// 未压缩载荷长度。
    pub payload_len: u64,
    /// 磁盘上的总字节数（55 字节文件头 + 载荷；v1 原样保存载荷）。
    pub file_len: u64,
}

impl SnapshotCommit {
    /// 以小写十六进制表示的内容身份。
    #[must_use]
    pub fn content_hash_hex(&self) -> String {
        blake3::Hash::from(self.content_hash).to_hex().to_string()
    }
}

/// 把 `payload` 作为快照写入 `path`，原子且持久。
///
/// `schema_version` 必须是本构建能读回的版本（[`SUPPORTED_SCHEMA_VERSIONS`]）；
/// 写一个读取器会拒绝的 schema 是 bug，因此在这里就拒绝，而不是等到加载时才发现。
pub fn write_snapshot(
    path: impl AsRef<Path>,
    payload: &[u8],
    schema_version: u32,
    codec: Codec,
) -> Result<SnapshotCommit, SnapshotError> {
    write_snapshot_with(path.as_ref(), payload, schema_version, codec, &StdRename)
}

/// 读取并完整校验 `path` 处的快照。
///
/// 只接受 [`SUPPORTED_SCHEMA_VERSIONS`]；当有迁移器参与时改用 [`read_snapshot_with_schemas`]。
pub fn read_snapshot(path: impl AsRef<Path>) -> Result<Snapshot, SnapshotError> {
    read_snapshot_with_schemas(path.as_ref(), SUPPORTED_SCHEMA_VERSIONS)
}

/// 读取并校验快照，接受一组显式的载荷 schema 版本。
///
/// 这是 `N → N+1` 迁移的接缝：迁移器用 `read_snapshot_with_schemas(path, &[old])`
/// 读取旧 schema，转换值，再写出新 schema。无论接受哪些版本，哈希与长度校验都相同。
pub fn read_snapshot_with_schemas(
    path: impl AsRef<Path>,
    supported_schema_versions: &[u32],
) -> Result<Snapshot, SnapshotError> {
    let path = path.as_ref();
    let bytes = read_all(path, "read snapshot")?;

    // 在哈希之前先拒绝未知 schema：一个未知 schema 的 1 GiB 载荷，不值得读到文件头之后
    // 才得知我们无法解释它。
    let header = Snapshot::inspect_header(&bytes)?;
    check_schema_version(header.schema_version, supported_schema_versions)?;

    Snapshot::decode_file(&bytes)
}

/// 原子写入中的替换步骤，可注入以便做失败测试。
///
/// 生产代码用 [`StdRename`]；测试用的计数器注入 Windows 共享冲突，
/// 从而在不依赖时序运气的情况下证明重试循环与错误分类。
trait ReplaceFile {
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()>;
}

/// `std::fs::rename` —— 在 Windows 上是 `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`。
struct StdRename;

impl ReplaceFile for StdRename {
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
        fs::rename(temp, target)
    }
}

fn write_snapshot_with(
    path: &Path,
    payload: &[u8],
    schema_version: u32,
    codec: Codec,
    replacer: &dyn ReplaceFile,
) -> Result<SnapshotCommit, SnapshotError> {
    check_schema_version(schema_version, SUPPORTED_SCHEMA_VERSIONS)?;

    let file_name = path.file_name().ok_or_else(|| {
        SnapshotError::corrupt(
            Field::File,
            format!("snapshot path {} has no file name", path.display()),
        )
    })?;
    // 父目录为空表示“当前目录”；`Path::new("")` 会让 `join` 生成只有相对名的路径，
    // 那正是我们想要的，但这里还是写显式一些。
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };

    let snapshot = Snapshot::new(payload, schema_version, codec);
    let bytes = snapshot.encode_file();

    let temp_path = temp_path_for(parent, file_name);

    // 第 2-3 步：创建、写入、flush、fsync。此处任何失败都不会触碰目标文件。
    write_all_synced(&temp_path, &bytes).inspect_err(|_| {
        // 尽力而为：残留临时文件只是噪音，不是正确性问题。
        let _ = fs::remove_file(&temp_path);
    })?;

    // 第 4 步：证明磁盘上的字节正是我们打算提交的字节。
    verify_file(&temp_path, &snapshot, "verify temporary snapshot file").inspect_err(|_| {
        let _ = fs::remove_file(&temp_path);
    })?;

    // 第 5 步：原子替换，只对归类为可重试的失败进行重试。
    replace_with_retry(replacer, &temp_path, path)?;

    // 第 6 步：已提交的文件必须读回相同的内容身份。
    let committed = verify_file(path, &snapshot, "verify committed snapshot file")?;

    Ok(SnapshotCommit {
        path: path.to_path_buf(),
        format_version: snapshot.format_version(),
        codec: snapshot.codec(),
        schema_version: snapshot.schema_version(),
        content_hash: snapshot.content_hash(),
        payload_len: snapshot.header().payload_len,
        file_len: committed as u64,
    })
}

/// 重读 `path`，要求其内容身份与 `expected` 逐字节一致。
///
/// 返回文件长度，让调用方能报告实际落盘的字节数。
fn verify_file(
    path: &Path,
    expected: &Snapshot,
    operation: &'static str,
) -> Result<usize, SnapshotError> {
    let bytes = read_all(path, operation)?;
    let actual = Snapshot::decode_file(&bytes)
        .map_err(|error| SnapshotError::corrupt(Field::File, format!("{operation}: {error}")))?;
    if actual.header.payload_hash != expected.header.payload_hash {
        return Err(SnapshotError::corrupt(
            Field::PayloadHash,
            format!(
                "{operation}: expected {}, found {}",
                expected.header.payload_hash_hex(),
                actual.header.payload_hash_hex()
            ),
        ));
    }
    if actual.payload != expected.payload {
        return Err(SnapshotError::corrupt(
            Field::Payload,
            format!(
                "{operation}: payload bytes differ despite matching length {}",
                expected.payload.len()
            ),
        ));
    }
    Ok(bytes.len())
}

fn write_all_synced(path: &Path, bytes: &[u8]) -> Result<(), SnapshotError> {
    let mut file = File::create(path).map_err(|e| io_failure("create temporary file", path, e))?;
    file.write_all(bytes)
        .map_err(|e| io_failure("write temporary file", path, e))?;
    file.flush()
        .map_err(|e| io_failure("flush temporary file", path, e))?;
    file.sync_all()
        .map_err(|e| io_failure("fsync temporary file", path, e))?;
    Ok(())
}

fn replace_with_retry(
    replacer: &dyn ReplaceFile,
    temp: &Path,
    target: &Path,
) -> Result<(), SnapshotError> {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        match replacer.replace(temp, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let failure = IoFailure::new("replace snapshot", target, error);
                let give_up = !failure.is_retryable() || attempt >= REPLACE_ATTEMPTS;
                if give_up {
                    // 目标仍保留上一代；丢的只是临时文件。
                    let _ = fs::remove_file(temp);
                    return Err(SnapshotError::Io(failure));
                }
                let backoff = REPLACE_BACKOFF_FIRST_MILLIS
                    .saturating_mul(1u64 << (attempt - 1).min(16))
                    .min(REPLACE_BACKOFF_MAX_MILLIS);
                thread::sleep(Duration::from_millis(backoff));
            }
        }
    }
}

fn read_all(path: &Path, operation: &'static str) -> Result<Vec<u8>, SnapshotError> {
    let mut file = OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|e| io_failure(operation, path, e))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes)
        .map_err(|e| io_failure(operation, path, e))?;
    Ok(bytes)
}

fn io_failure(operation: &'static str, path: &Path, error: io::Error) -> SnapshotError {
    SnapshotError::Io(IoFailure::new(operation, path, error))
}

fn check_schema_version(schema_version: u32, supported: &[u32]) -> Result<(), SnapshotError> {
    if supported.contains(&schema_version) {
        return Ok(());
    }
    let supported_u64: Vec<u64> = supported.iter().map(|v| u64::from(*v)).collect();
    Err(SnapshotError::version_unsupported(
        Field::SchemaVersion,
        u64::from(schema_version),
        &supported_u64,
    ))
}

/// `parent` 中 `file_name` 的一个唯一临时同级文件。
///
/// 同目录、近似隐藏的点前缀、进程 id 加计数器，确保两个写入方（或同一进程内的两次保存）
/// 绝不会撞名。刻意不用 `NamedTempFile`：文件必须有一个稳定的名字，好让我们自己
/// `fsync` 并重命名，而删除它已在每条错误路径上处理。
fn temp_path_for(parent: &Path, file_name: &OsStr) -> PathBuf {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = OsString::from(".");
    name.push(file_name);
    name.push(format!(".tmp-{}-{counter}", std::process::id()));
    parent.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 本构建写入的 schema。测试从常量读取而不是钉死字面量，这样升版本不会留下一堆
    /// 过期的 `2`：只有该常量和刻意冻结线格式的测试可以写死数字。
    fn schema() -> u32 {
        SUPPORTED_SCHEMA_VERSIONS[0]
    }
    use std::sync::atomic::AtomicU32;

    fn scratch_dir(tag: &str) -> PathBuf {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "world-store-unit-{}-{counter}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    fn container_bytes(payload: &[u8], schema_version: u32) -> Vec<u8> {
        Snapshot::new(payload, schema_version, Codec::Postcard).encode_file()
    }

    /// 一个先以 Windows 共享冲突失败 `failures` 次、然后成功的替换器。
    struct FlakyRename {
        failures: u32,
        attempts: AtomicU32,
    }

    impl FlakyRename {
        fn new(failures: u32) -> Self {
            Self {
                failures,
                attempts: AtomicU32::new(0),
            }
        }

        fn attempts(&self) -> u32 {
            self.attempts.load(Ordering::Relaxed)
        }
    }

    impl ReplaceFile for FlakyRename {
        fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
            let attempt = self.attempts.fetch_add(1, Ordering::Relaxed);
            if attempt < self.failures {
                // ERROR_SHARING_VIOLATION 在 Windows 是 32；Unix 的 32 是 EPIPE，
                // 会被正确地判为不可重试，因此注入平台自己的瞬时锁错误。
                #[cfg(windows)]
                let code = 32; // ERROR_SHARING_VIOLATION
                #[cfg(unix)]
                let code = 16; // EBUSY
                #[cfg(not(any(windows, unix)))]
                let code = 32;
                return Err(io::Error::from_raw_os_error(code));
            }
            fs::rename(temp, target)
        }
    }

    /// 一个总是以不可重试的访问拒绝失败的替换器。
    struct DeniedRename;

    impl ReplaceFile for DeniedRename {
        fn replace(&self, _temp: &Path, _target: &Path) -> io::Result<()> {
            #[cfg(windows)]
            let code = 5; // ERROR_ACCESS_DENIED
            #[cfg(unix)]
            let code = 13; // EACCES
            #[cfg(not(any(windows, unix)))]
            let code = 5;
            Err(io::Error::from_raw_os_error(code))
        }
    }

    #[test]
    fn encode_and_decode_round_trip_without_a_file() {
        let payload = b"the world, serialised".to_vec();
        let bytes = container_bytes(&payload, 1);
        let snapshot = Snapshot::decode_file(&bytes).expect("decode");
        assert_eq!(snapshot.payload(), payload.as_slice());
        assert_eq!(snapshot.codec(), Codec::Postcard);
        assert_eq!(snapshot.schema_version(), 1);
        assert_eq!(snapshot.encode_file(), bytes);
    }

    #[test]
    fn truncated_header_is_corrupt_not_a_panic() {
        let bytes = container_bytes(b"abc", 1);
        for cut in [0, 1, 8, 20, HEADER_LEN - 1] {
            let error = Snapshot::decode_file(&bytes[..cut]).expect_err("must fail");
            assert_eq!(error.field(), Field::File, "cut {cut}: {error}");
        }
    }

    #[test]
    fn truncated_body_is_corrupt_and_names_the_file() {
        let mut bytes = container_bytes(b"0123456789", 1);
        bytes.pop();
        let error = Snapshot::decode_file(&bytes).expect_err("must fail");
        assert_eq!(error.field(), Field::File);
        assert!(error.to_string().contains("truncated"), "{error}");
    }

    #[test]
    fn longer_body_than_declared_is_a_length_mismatch() {
        let mut bytes = container_bytes(b"0123456789", 1);
        bytes.extend_from_slice(&[0xAA, 0xBB]);
        let error = Snapshot::decode_file(&bytes).expect_err("must fail");
        match error {
            SnapshotError::LengthMismatch {
                field,
                expected,
                found,
            } => {
                assert_eq!(field, Field::PayloadLen);
                assert_eq!(expected, 10);
                assert_eq!(found, 12);
            }
            other => panic!("expected LengthMismatch, got {other:?}"),
        }
    }

    #[test]
    fn empty_payload_is_a_valid_snapshot() {
        let bytes = container_bytes(b"", 1);
        assert_eq!(bytes.len(), HEADER_LEN);
        let snapshot = Snapshot::decode_file(&bytes).expect("decode");
        assert!(snapshot.payload().is_empty());
        assert_eq!(snapshot.content_hash(), <[u8; 32]>::from(blake3::hash(b"")));
    }

    #[test]
    fn hash_mismatch_is_corrupt() {
        let mut bytes = container_bytes(b"payload", 1);
        bytes[HEADER_LEN] ^= 0xFF;
        let error = Snapshot::decode_file(&bytes).expect_err("must fail");
        assert_eq!(error.field(), Field::PayloadHash);
        assert!(error.to_string().contains("actual payload is"), "{error}");
    }

    #[test]
    fn unknown_schema_version_is_version_unsupported() {
        // 版本号要挑一个**当前不支持**的：JOB-0087 把 9、JOB-0095 把 10、JOB-0096 把 11、
        // JOB-0098 把 13、JOB-0101 把 14、JOB-0102 把 15、JOB-0103 把 16、JOB-0104 把 17、
        // JOB-0114 把 18、JOB-0116 把 19、JOB-0120 把 20、JOB-0121 把 21、R4 把 22、R5a 把 23、
        // R19 把 26 变成了自己支持的版本；R22 把 27 变成支持版本；R26 再把 28 变成支持版本，
        // R27 把 29 变成支持版本，R28 再把 30 变成支持版本，R29 把 31 变成支持版本，R35 把 32
        // 变成支持版本，R38 把 33 变成支持版本，R46 把 34、R47 把 35、R49 把 36 变成支持版本，
        // R51 把 37、R52 把 38、R78 把 39、R81 把 40 变成支持版本。
        // 这条用例原本钉的是 9
        // （后来是 10、11），于是它跟着变成「支持 11 却断言被拒」。往后每次升版本都必须同步
        // 挪这个数字，否则这里会先于真实缺陷变红/变绿。
        let bytes = container_bytes(b"payload", 41);
        let header = Snapshot::inspect_header(&bytes).expect("header");
        let error = check_schema_version(header.schema_version, SUPPORTED_SCHEMA_VERSIONS)
            .expect_err("schema 41 must be rejected");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(field, Field::SchemaVersion);
                assert_eq!(found, 41);
                let expected: Vec<u64> = SUPPORTED_SCHEMA_VERSIONS
                    .iter()
                    .map(|version| u64::from(*version))
                    .collect();
                assert_eq!(supported, expected);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
    }

    /// R5a：`22` 是 `WorldMeta` 追加 `calibration_digest` 之前的布局，必须在**容器头部**就被拒。
    ///
    /// 这一条与上面那条分工不同：上面钉的是「任何未知版本都被拒」，这条钉的是
    /// **具体某一个旧版本**会被拒。将来若有人把 `22` 加回 `SUPPORTED_SCHEMA_VERSIONS`
    /// 去「兼容旧存档」，上面那条仍然绿（24 依旧未知），只有这一条会红。
    ///
    /// 为什么必须拒而不是尽力解码：postcard 是位置编码，多 32 字节摘要的新布局去读旧字节
    /// 不会报错，只会把摘要读成紧随其后的字段——**错位，而不是失败**。而不记校准参数的世界
    /// 被当成「用当前参数的世界」读进来，正是 `docs/14:237` 要禁的那件事。
    ///
    /// 同一条用例也钉住 `21`（R4 之前的布局）：两个旧版本都必须被拒，且支持集里只有当前版本。
    #[test]
    fn the_schema_22_layout_is_refused_at_the_header() {
        for stale in [21u32, 22, 23, 24, 25, 26, 27, 28, 29, 30] {
            let bytes = container_bytes(b"payload", stale);
            let header = Snapshot::inspect_header(&bytes).expect("header");
            assert_eq!(
                header.schema_version, stale,
                "fixture declares the old layout"
            );
            let error = check_schema_version(header.schema_version, SUPPORTED_SCHEMA_VERSIONS)
                .expect_err("a stale snapshot must be refused");
            match error {
                SnapshotError::VersionUnsupported { field, found, .. } => {
                    assert_eq!(field, Field::SchemaVersion);
                    assert_eq!(found, u64::from(stale));
                }
                other => panic!("expected VersionUnsupported, got {other:?}"),
            }
        }
        // 支持集里只应有当前版本；R26–R78 的 28–39 都不能再被旧版本兼容逻辑误收。
        assert_eq!(SUPPORTED_SCHEMA_VERSIONS, &[40]);
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&36));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&37));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&38));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&39));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&21));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&22));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&23));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&24));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&27));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&28));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&29));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&30));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&31));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&32));
    }

    /// R5a：`22` 的旧快照必须被 **`read_snapshot` 这条真实入口**拒绝，而不是只被
    /// `check_schema_version` 这个内部函数拒绝——契约 §6 要求的是「实测证据」，
    /// 真实入口拒绝才算数，错误变体是 `SnapshotError::VersionUnsupported`。
    #[test]
    fn a_written_schema_22_file_is_refused_by_the_public_reader() {
        // R6 加了 23（R6 之前、没有 water 段），R8 再加 24（没有蓄水的布局）：都必须被真实入口拒绝。
        for stale in [22u32, 23, 24] {
            let dir = scratch_dir("stale-schema");
            let target = dir.join("stale.wcsnap");
            // 手工写一份声明旧布局的容器：这正是旧构建留下的字节布局。
            fs::write(&target, container_bytes(b"old layout payload", stale))
                .expect("write fixture");
            let error =
                read_snapshot(&target).expect_err("a stale snapshot must not be read as 40");
            match error {
                SnapshotError::VersionUnsupported {
                    field,
                    found,
                    supported,
                } => {
                    assert_eq!(field, Field::SchemaVersion);
                    assert_eq!(found, u64::from(stale));
                    assert_eq!(supported, vec![40]);
                }
                other => panic!("expected VersionUnsupported, got {other:?}"),
            }
            fs::remove_dir_all(&dir).expect("cleanup");
        }
    }

    /// R6 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 23 的快照。
    ///
    /// 与上面的循环分开写一条，是因为契约 §6 要的正是「23 被拒」这个具体事实；写成循环时
    /// 一旦有人把 23 加回支持集，循环仍会因为 22 而被拒、上面那条测试也仍会红，但红的理由
    /// 指向的是 22。这一条只钉 23。
    #[test]
    fn a_written_schema_23_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-23");
        let target = dir.join("stale23.wcsnap");
        fs::write(&target, container_bytes(b"pre-water payload", 23)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 23 snapshot must not be read as 35");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 23);
                assert_eq!(supported, vec![40]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// R8 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 24 的快照。
    ///
    /// `24` 是 `WaterNet` 加上 `stored_ml` / `storage_capacity_ml` 之前的布局。
    /// 与上面几条分写，是因为契约要的正是「24 被拒」这个具体事实：写成循环时一旦有人把 24
    /// 加回支持集，循环里仍然会有人被拒、上面几条也仍会红，但红的理由指向的不是 24。
    #[test]
    fn a_written_schema_24_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-24");
        let target = dir.join("stale24.wcsnap");
        fs::write(&target, container_bytes(b"pre-storage payload", 24)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 24 snapshot must not be read as 35");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 24);
                assert_eq!(supported, vec![40]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// R22 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 26 的快照。
    ///
    /// `26` 是 `BirthRecord` 加上 `household_id` 之前的布局；按 `27` 去读会把户号位置
    /// 吃成下一条出生记录的字段。与上面几条分写，是为了让「26 被拒」有独立的失败理由。
    #[test]
    fn a_written_schema_26_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-26");
        let target = dir.join("stale26.wcsnap");
        fs::write(&target, container_bytes(b"pre-household payload", 26)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 26 snapshot must not be read as 35");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 26);
                assert_eq!(supported, vec![40]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// R29 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 30 的快照。
    ///
    /// `30` 是 `WorldState` 末尾追加 `health` 之前的布局；按 `31` 去读会把免疫表的
    /// 长度前缀吃成状态末尾的字段。这一条只钉 30，避免「30 被拒」的理由被别的旧版本盖住。
    #[test]
    fn a_written_schema_30_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-30");
        let target = dir.join("stale30.wcsnap");
        fs::write(&target, container_bytes(b"pre-health payload", 30)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 30 snapshot must not be read as 35");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 30);
                assert_eq!(supported, vec![40]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// R28 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 29 的快照。
    ///
    /// `29` 是 `Physical` 追加 `cities` 之前的布局；按 `31` 去读会把城市表的长度前缀
    /// 吃成状态末尾的字段。这一条只钉 29，避免「29 被拒」的理由被别的旧版本盖住。
    #[test]
    fn a_written_schema_29_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-29");
        let target = dir.join("stale29.wcsnap");
        fs::write(&target, container_bytes(b"pre-city payload", 29)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 29 snapshot must not be read as 35");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 29);
                assert_eq!(supported, vec![40]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn replace_retries_retryable_failures_then_succeeds() {
        let dir = scratch_dir("retry");
        let target = dir.join("world.wcsnap");
        let replacer = FlakyRename::new(2);
        let commit = write_snapshot_with(&target, b"second", schema(), Codec::Postcard, &replacer)
            .expect("write must succeed after retries");
        assert_eq!(replacer.attempts(), 3);
        assert_eq!(commit.payload_len, 6);
        let read = read_snapshot(&target).expect("read");
        assert_eq!(read.payload(), b"second");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn non_retryable_replace_failure_keeps_previous_generation() {
        let dir = scratch_dir("denied");
        let target = dir.join("world.wcsnap");
        write_snapshot(&target, b"first", schema(), Codec::Postcard).expect("first write");
        let before = fs::read(&target).expect("read first");

        let error =
            write_snapshot_with(&target, b"second", schema(), Codec::Postcard, &DeniedRename)
                .expect_err("denied replace must fail");
        assert!(matches!(error, SnapshotError::Io(_)), "{error}");
        assert!(!error.is_retryable(), "{error}");

        // 旧一代逐字节保持完好，也没有留下临时文件。
        assert_eq!(fs::read(&target).expect("read again"), before);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn exhausted_retries_surface_a_retryable_error() {
        let dir = scratch_dir("exhausted");
        let target = dir.join("world.wcsnap");
        let replacer = FlakyRename::new(u32::MAX);
        let error = write_snapshot_with(&target, b"payload", schema(), Codec::Postcard, &replacer)
            .expect_err("must give up");
        assert!(error.is_retryable(), "{error}");
        assert_eq!(replacer.attempts(), REPLACE_ATTEMPTS);
        assert!(!target.exists(), "target must not be created");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn writer_refuses_a_schema_its_reader_would_reject() {
        let dir = scratch_dir("schema");
        let target = dir.join("world.wcsnap");
        let refused = schema() + 1;
        let error = write_snapshot(&target, b"payload", refused, Codec::Postcard)
            .expect_err("a schema this build does not read must be refused");
        assert_eq!(error.field(), Field::SchemaVersion);
        assert!(!target.exists());
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn temp_names_are_unique_and_share_the_target_directory() {
        let dir = Path::new("C:/world/snapshots");
        let first = temp_path_for(dir, OsStr::new("gen.wcsnap"));
        let second = temp_path_for(dir, OsStr::new("gen.wcsnap"));
        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(dir));
        assert_eq!(second.parent(), Some(dir));
    }
}
