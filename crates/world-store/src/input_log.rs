//! 命令输入日志：把**命令信封**按提交顺序追加到 `inputs/commands.wcin`。
//!
//! # 为什么是输入而不是变更集
//!
//! `WorldSession` 的 `landed_commands` 存的是裁决后的 `ChangeSet`，它不实现
//! `Serialize`，也从不落盘；因此含命令的世界在新进程里加载快照后重放必分叉
//! （OPEN-48）。本模块改存**输入事实**——`CommandEnvelope`——由回放重新裁决，
//! 命令的裁决是纯函数（`world-sim::command::evaluate`），同一份输入在同一份
//! 状态上必然得到同一份变更。
//!
//! # 文件布局
//!
//! ```text
//! magic("WCINPUT\0") | format_version(u16) | 逐条：len(u32) + postcard(CommandEnvelope)
//! ```
//!
//! 所有整数小端。记录按追加顺序排列，读取时循环到文件末尾；追加不需要重写
//! 已有记录，因此命令日志可以逐条增长，而快照仍是原子的整文件写出。
//!
//! 单个活动段是 `inputs/commands.wcin`。活动段超过
//! [`COMMAND_LOG_MAX_BYTES`] 时先改名为 `inputs/commands.NNNNNN.wcin`，再新建
//! 一个空活动段；`load()` 先按段号读归档段、最后读活动段，因此对调用方仍是
//! 同一条有序输入历史。段文件各自带完整头部，单条记录格式与
//! [`COMMAND_LOG_VERSION`] 不变。
//!
//! 该格式只服务本机重放：它不是世界状态，不参与 `Fingerprint`，也不改 schema。

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use world_domain::{CommandEnvelope, Tick};

use crate::layout::INPUT_DIR;

/// 命令日志活动段的文件名，位于 `<world>/inputs/`。
pub const COMMAND_LOG_FILE: &str = "commands.wcin";

/// 归档段文件名的前缀；完整名字形如 `commands.000001.wcin`。
pub const COMMAND_LOG_SEGMENT_PREFIX: &str = "commands.";

/// 归档段文件名的后缀。
pub const COMMAND_LOG_SEGMENT_SUFFIX: &str = ".wcin";

/// 活动段达到多少字节后轮转。轮转阈值，不是单条记录上限。
pub const COMMAND_LOG_MAX_BYTES: u64 = 1_048_576;

/// 命令日志的魔数。
pub const COMMAND_LOG_MAGIC: &[u8; 8] = b"WCINPUT\0";

/// 命令日志的格式版本。与快照格式独立演进。
pub const COMMAND_LOG_VERSION: u16 = 1;

/// 命令日志的读写错误。
#[derive(Debug, thiserror::Error)]
pub enum InputLogError {
    /// 文件系统读写失败。
    #[error("命令日志 IO 失败：{0}")]
    Io(#[from] std::io::Error),
    /// 文件头不是本格式，或版本不受支持。
    #[error("命令日志格式错误：{0}")]
    Format(String),
    /// 单条记录无法编解码。
    #[error("命令日志记录编解码失败：{0}")]
    Record(String),
}

/// 命令日志的只读健康状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandLogStatus {
    /// 文件不存在（这是一个还没有命令的世界）。
    Missing,
    /// 头部与全部记录都能完整解析。
    Ok,
    /// 头部可读，但末尾有长度或记录体不完整；前面的记录仍然有效。
    Truncated,
    /// 头部不可读、版本不支持，或至少一条记录无法解码。
    Invalid,
}

impl CommandLogStatus {
    /// 稳定的短名称，供 CLI/JSON 使用。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Ok => "ok",
            Self::Truncated => "truncated",
            Self::Invalid => "invalid",
        }
    }
}

/// 命令日志的只读诊断报告。
///
/// `inspect()` 不修改文件，也不改变 [`CommandLog::load`] 的严格拒绝语义；
/// 它只把“文件是否存在、能读出多少条、尾巴坏在哪里”变成可观察结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLogReport {
    /// 文件是否存在。
    pub exists: bool,
    /// 文件字节数；文件不存在时为 0。
    pub bytes: u64,
    /// 头部魔数是否匹配。
    pub header_ok: bool,
    /// 从头部读到的格式版本；头部不足 10 字节时为 `None`。
    pub version: Option<u16>,
    /// 在第一个错误/截断之前成功解析的记录数。
    pub records: usize,
    /// 成功解析的记录里不同 `command_id` 的数量。
    pub unique_command_ids: usize,
    /// 重复 `command_id` 的记录数（同一 id 第三次出现算第二次重复）。
    pub duplicate_command_id_count: usize,
    /// 重复 id 的前 16 个不同值，按首次重复出现的顺序。
    pub duplicate_command_ids: Vec<String>,
    /// 第一条有效记录的命令发出 tick。
    pub first_issued_at_tick: Option<u64>,
    /// 最后一条有效记录的命令发出 tick。
    pub last_issued_at_tick: Option<u64>,
    /// 最后一个完整记录之后尚未解释的字节数；头部无效时为整个文件长度。
    pub unparsed_bytes: usize,
    /// 健康状态。
    pub status: CommandLogStatus,
    /// 状态不是 `Ok`/`Missing` 时的可读原因。
    pub error: Option<String>,
}

impl CommandLogReport {
    fn missing() -> Self {
        Self {
            exists: false,
            bytes: 0,
            header_ok: false,
            version: None,
            records: 0,
            unique_command_ids: 0,
            duplicate_command_id_count: 0,
            duplicate_command_ids: Vec::new(),
            first_issued_at_tick: None,
            last_issued_at_tick: None,
            unparsed_bytes: 0,
            status: CommandLogStatus::Missing,
            error: None,
        }
    }
}

/// 一个世界的命令输入日志。
///
/// 路径固定在 `<root>/inputs/commands.wcin`；构造不触碰磁盘，第一次
/// [`CommandLog::append`] 才创建目录与文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLog {
    path: PathBuf,
}

impl CommandLog {
    /// 指向 `root` 下命令日志的句柄。
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join(INPUT_DIR).join(COMMAND_LOG_FILE),
        }
    }

    /// 日志文件的绝对路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 日志是否存在（活动段或任一归档段存在）。
    ///
    /// 目录读不了时按“存在”处理：让后续 [`CommandLog::load`] 报错并拒绝打开世界，
    /// 而不是把不可读的历史当成空历史。
    #[must_use]
    pub fn exists(&self) -> bool {
        self.path.exists()
            || match self.segments() {
                Ok(segments) => !segments.is_empty(),
                Err(_) => true,
            }
    }

    /// 追加若干条命令信封。
    ///
    /// 文件不存在时先写头部；已存在时只追加记录。命令按传入顺序追加，
    /// 调用方应保证它们是本次会话的提交顺序。活动段超过
    /// [`COMMAND_LOG_MAX_BYTES`] 时先轮转成归档段，再写新活动段。
    ///
    /// # Errors
    ///
    /// 目录无法创建、文件无法写入或单条记录无法编码时返回 [`InputLogError`]。
    pub fn append(&self, envelopes: &[CommandEnvelope]) -> Result<(), InputLogError> {
        self.append_with_limit(envelopes, COMMAND_LOG_MAX_BYTES)
    }

    fn append_with_limit(
        &self,
        envelopes: &[CommandEnvelope],
        max_bytes: u64,
    ) -> Result<(), InputLogError> {
        if envelopes.is_empty() {
            return Ok(());
        }
        let mut records = Vec::new();
        for envelope in envelopes {
            let bytes = postcard::to_allocvec(envelope)
                .map_err(|error| InputLogError::Record(error.to_string()))?;
            let len = u32::try_from(bytes.len())
                .map_err(|_| InputLogError::Record("单条记录超过 u32 字节".to_owned()))?;
            records.extend_from_slice(&len.to_le_bytes());
            records.extend_from_slice(&bytes);
        }

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let active_len = fs::metadata(&self.path).map_or(0, |meta| meta.len());
        if active_len > 10
            && active_len.saturating_add(u64::try_from(records.len()).unwrap_or(u64::MAX))
                > max_bytes
        {
            self.rotate_active()?;
        }

        let existed = self.path.exists();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        if !existed {
            let mut header = Vec::with_capacity(10 + records.len());
            header.extend_from_slice(COMMAND_LOG_MAGIC);
            header.extend_from_slice(&COMMAND_LOG_VERSION.to_le_bytes());
            header.extend_from_slice(&records);
            file.write_all(&header)?;
        } else {
            file.write_all(&records)?;
        }
        file.flush()?;
        file.sync_data()?;
        Ok(())
    }

    fn rotate_active(&self) -> Result<(), InputLogError> {
        let mut next = self
            .segments()?
            .into_iter()
            .map(|(sequence, _)| sequence)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| InputLogError::Record("命令日志段号耗尽".to_owned()))?;
        loop {
            let target = self.segment_path(next);
            if !target.exists() {
                fs::rename(&self.path, &target)?;
                return Ok(());
            }
            next = next
                .checked_add(1)
                .ok_or_else(|| InputLogError::Record("命令日志段号耗尽".to_owned()))?;
        }
    }

    fn segment_path(&self, sequence: u32) -> PathBuf {
        let Some(directory) = self.path.parent() else {
            return self.path.clone();
        };
        directory.join(format!(
            "{COMMAND_LOG_SEGMENT_PREFIX}{sequence:06}{COMMAND_LOG_SEGMENT_SUFFIX}"
        ))
    }

    fn segments(&self) -> Result<Vec<(u32, PathBuf)>, InputLogError> {
        let Some(directory) = self.path.parent() else {
            return Ok(Vec::new());
        };
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(InputLogError::Io(error)),
        };
        let mut segments = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(sequence) = segment_number(&name) else {
                continue;
            };
            segments.push((sequence, entry.path()));
        }
        segments.sort_by_key(|(sequence, _)| *sequence);
        Ok(segments)
    }

    fn files(&self) -> Result<Vec<PathBuf>, InputLogError> {
        let mut files: Vec<PathBuf> = self.segments()?.into_iter().map(|(_, path)| path).collect();
        if self.path.exists() {
            files.push(self.path.clone());
        }
        Ok(files)
    }

    /// 读出全部命令信封，按写入顺序。
    ///
    /// 文件不存在时返回空列表（这是一个还没有命令的世界）。归档段按段号
    /// 升序、活动段最后读出。
    ///
    /// # Errors
    ///
    /// 头部不匹配、记录截断或单条记录无法解码时返回 [`InputLogError`]。
    pub fn load(&self) -> Result<Vec<CommandEnvelope>, InputLogError> {
        let mut envelopes = Vec::new();
        for path in self.files()? {
            let bytes = fs::read(&path)?;
            let scan = scan_segment(&bytes);
            if scan.status != CommandLogStatus::Ok {
                let reason = scan.error.unwrap_or_else(|| "未知格式错误".to_owned());
                return Err(InputLogError::Format(format!(
                    "{}：{reason}",
                    path.display()
                )));
            }
            envelopes.extend(scan.envelopes);
        }
        Ok(envelopes)
    }

    /// 读出**已提交**的命令信封：只保留 `issued_at_tick < baseline` 的记录。
    ///
    /// 日志追加发生在推进/保存之前，所以崩溃后日志可能领先快照。快照 tick
    /// 就是提交水位：达到或晚于水位的命令没有随快照落盘，不能注入会话。
    ///
    /// # Errors
    ///
    /// 与 [`CommandLog::load`] 相同。
    pub fn load_committed(&self, baseline: Tick) -> Result<Vec<CommandEnvelope>, InputLogError> {
        Ok(self
            .load()?
            .into_iter()
            .filter(|envelope| envelope.issued_at_tick() < baseline)
            .collect())
    }

    /// 只读扫描日志，报告健康状态而不修改文件。
    ///
    /// 与 [`CommandLog::load`] 的区别只在错误处理：`load` 遇到截断或坏记录就
    /// 返回错误；`inspect` 把错误收进 [`CommandLogReport`]，并保留错误之前已经
    /// 成功解析的记录。文件不存在、IO 失败、头部错误都不会 panic。
    ///
    /// # 不变量
    ///
    /// 本方法不创建目录、不写文件、不改变日志内容；`status == Ok` 时
    /// `records` 与 `load()` 的条数一致。
    #[must_use]
    pub fn inspect(&self) -> CommandLogReport {
        let files = match self.files() {
            Ok(files) => files,
            Err(error) => {
                let mut report = CommandLogReport::missing();
                report.exists = self.path.exists();
                report.status = CommandLogStatus::Invalid;
                report.error = Some(format!("命令日志 IO 失败：{error}"));
                return report;
            }
        };
        if files.is_empty() {
            return CommandLogReport::missing();
        }

        let mut report = CommandLogReport {
            exists: true,
            bytes: 0,
            header_ok: true,
            version: None,
            records: 0,
            unique_command_ids: 0,
            duplicate_command_id_count: 0,
            duplicate_command_ids: Vec::new(),
            first_issued_at_tick: None,
            last_issued_at_tick: None,
            unparsed_bytes: 0,
            status: CommandLogStatus::Ok,
            error: None,
        };
        let mut seen = BTreeSet::new();
        // 字节数是所有段的总量，不因后面的段坏掉而只算到错误处。
        report.bytes = files
            .iter()
            .filter_map(|path| fs::metadata(path).ok())
            .map(|meta| meta.len())
            .sum();

        for path in files {
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    report.status = CommandLogStatus::Invalid;
                    report.error = Some(format!("{}：命令日志 IO 失败：{error}", path.display()));
                    return report;
                }
            };
            let scan = scan_segment(&bytes);
            report.header_ok &= scan.header_ok;
            if report.version.is_none() {
                report.version = scan.version;
            }
            for envelope in &scan.envelopes {
                let command_id = envelope.command_id().as_str().to_owned();
                if !seen.insert(command_id.clone()) {
                    report.duplicate_command_id_count += 1;
                    if report.duplicate_command_ids.len() < 16
                        && !report
                            .duplicate_command_ids
                            .iter()
                            .any(|existing| existing == &command_id)
                    {
                        report.duplicate_command_ids.push(command_id);
                    }
                }
                let issued_at_tick = envelope.issued_at_tick().get();
                if report.first_issued_at_tick.is_none() {
                    report.first_issued_at_tick = Some(issued_at_tick);
                }
                report.last_issued_at_tick = Some(issued_at_tick);
            }
            report.records += scan.envelopes.len();
            report.unique_command_ids = seen.len();

            if scan.status != CommandLogStatus::Ok {
                report.status = scan.status;
                report.unparsed_bytes = scan.unparsed_bytes;
                report.error = scan
                    .error
                    .map(|error| format!("{}：{error}", path.display()));
                return report;
            }
        }

        report.unparsed_bytes = 0;
        report.status = CommandLogStatus::Ok;
        report
    }
}

fn segment_number(name: &str) -> Option<u32> {
    let digits = name
        .strip_prefix(COMMAND_LOG_SEGMENT_PREFIX)?
        .strip_suffix(COMMAND_LOG_SEGMENT_SUFFIX)?;
    if digits.len() < 6 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[derive(Debug)]
struct SegmentScan {
    header_ok: bool,
    version: Option<u16>,
    envelopes: Vec<CommandEnvelope>,
    unparsed_bytes: usize,
    status: CommandLogStatus,
    error: Option<String>,
}

fn scan_segment(bytes: &[u8]) -> SegmentScan {
    let mut scan = SegmentScan {
        header_ok: false,
        version: None,
        envelopes: Vec::new(),
        unparsed_bytes: bytes.len(),
        status: CommandLogStatus::Invalid,
        error: None,
    };
    if bytes.len() < 10 {
        scan.error = Some("文件短于头部 10 字节".to_owned());
        return scan;
    }
    scan.version = Some(u16::from_le_bytes([bytes[8], bytes[9]]));
    if &bytes[..8] != COMMAND_LOG_MAGIC {
        scan.error = Some("魔数不匹配".to_owned());
        return scan;
    }
    scan.header_ok = true;
    let version = scan.version.expect("头部已确认至少 10 字节");
    if version != COMMAND_LOG_VERSION {
        scan.error = Some(format!(
            "不支持的格式版本 {version}，本版本只读 {COMMAND_LOG_VERSION}"
        ));
        return scan;
    }

    let mut cursor = 10;
    while cursor < bytes.len() {
        let record_start = cursor;
        if cursor + 4 > bytes.len() {
            scan.status = CommandLogStatus::Truncated;
            scan.unparsed_bytes = bytes.len() - record_start;
            scan.error = Some("记录长度字段被截断".to_owned());
            return scan;
        }
        let len = u32::from_le_bytes([
            bytes[cursor],
            bytes[cursor + 1],
            bytes[cursor + 2],
            bytes[cursor + 3],
        ]) as usize;
        cursor += 4;
        let Some(end) = cursor.checked_add(len).filter(|end| *end <= bytes.len()) else {
            scan.status = CommandLogStatus::Truncated;
            scan.unparsed_bytes = bytes.len() - record_start;
            scan.error = Some("记录体被截断".to_owned());
            return scan;
        };
        let envelope = match postcard::from_bytes::<CommandEnvelope>(&bytes[cursor..end]) {
            Ok(envelope) => envelope,
            Err(error) => {
                scan.status = CommandLogStatus::Invalid;
                scan.unparsed_bytes = bytes.len() - record_start;
                scan.error = Some(format!("命令日志记录编解码失败：{error}"));
                return scan;
            }
        };
        cursor = end;
        scan.envelopes.push(envelope);
    }

    scan.unparsed_bytes = 0;
    scan.status = CommandLogStatus::Ok;
    scan
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{CommandId, KindId, Payload, Revision, Source, Tick, WorldId};

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("wc-command-log-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn envelope(id: &str, tick: u64) -> CommandEnvelope {
        CommandEnvelope::new(
            CommandId::new(id).expect("命令 id"),
            WorldId::from_bytes([0u8; 16]),
            Revision::new(0),
            Tick::new(tick),
            Source::User,
            KindId::new("command.set_tax_rate").expect("kind"),
            Payload::new(vec![1, 2, 3]),
        )
    }

    #[test]
    fn missing_file_reads_as_empty() {
        let dir = scratch("missing");
        let log = CommandLog::new(&dir);
        assert!(!log.exists());
        assert!(log.load().expect("空日志").is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn round_trip_preserves_order_and_fields() {
        let dir = scratch("roundtrip");
        let log = CommandLog::new(&dir);
        let first = envelope("cmd-1", 3);
        let second = envelope("cmd-2", 9);
        log.append(std::slice::from_ref(&first))
            .expect("追加第一条");
        // 第二次追加必须只追加记录，不重写头部。
        log.append(std::slice::from_ref(&second))
            .expect("追加第二条");
        let loaded = log.load().expect("读取");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].command_id(), first.command_id());
        assert_eq!(loaded[0].issued_at_tick(), first.issued_at_tick());
        assert_eq!(loaded[1].command_id(), second.command_id());
        assert_eq!(loaded[1].issued_at_tick(), second.issued_at_tick());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_append_does_not_create_the_file() {
        let dir = scratch("empty-append");
        let log = CommandLog::new(&dir);
        log.append(&[]).expect("空追加");
        assert!(!log.exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupted_magic_is_rejected() {
        let dir = scratch("bad-magic");
        let log = CommandLog::new(&dir);
        fs::create_dir_all(log.path().parent().expect("父目录")).expect("建目录");
        fs::write(log.path(), b"NOTMAGIC\0\x01\x00").expect("写坏文件");
        let error = log.load().expect_err("坏魔数必须报错");
        assert!(matches!(error, InputLogError::Format(_)));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn truncated_record_is_rejected() {
        let dir = scratch("truncated");
        let log = CommandLog::new(&dir);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(COMMAND_LOG_MAGIC);
        bytes.extend_from_slice(&COMMAND_LOG_VERSION.to_le_bytes());
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 1, 2]);
        fs::create_dir_all(log.path().parent().expect("父目录")).expect("建目录");
        fs::write(log.path(), bytes).expect("写截断文件");
        let error = log.load().expect_err("截断必须报错");
        assert!(matches!(error, InputLogError::Format(_)));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_reports_missing_log() {
        let dir = scratch("inspect-missing");
        let log = CommandLog::new(&dir);
        let report = log.inspect();
        assert!(!report.exists);
        assert_eq!(report.bytes, 0);
        assert_eq!(report.records, 0);
        assert_eq!(report.unique_command_ids, 0);
        assert_eq!(report.duplicate_command_id_count, 0);
        assert!(report.duplicate_command_ids.is_empty());
        assert_eq!(report.first_issued_at_tick, None);
        assert_eq!(report.last_issued_at_tick, None);
        assert_eq!(report.unparsed_bytes, 0);
        assert_eq!(report.status, CommandLogStatus::Missing);
        assert_eq!(report.error, None);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_reports_valid_log_and_duplicates() {
        let dir = scratch("inspect-valid");
        let log = CommandLog::new(&dir);
        let first = envelope("cmd-1", 3);
        let second = envelope("cmd-2", 9);
        log.append(&[first.clone(), second, first])
            .expect("追加三条");
        let report = log.inspect();
        assert!(report.exists);
        assert!(report.bytes > 10);
        assert!(report.header_ok);
        assert_eq!(report.version, Some(COMMAND_LOG_VERSION));
        assert_eq!(report.records, 3);
        assert_eq!(report.unique_command_ids, 2);
        assert_eq!(report.duplicate_command_id_count, 1);
        assert_eq!(report.duplicate_command_ids, vec!["cmd-1".to_owned()]);
        assert_eq!(report.first_issued_at_tick, Some(3));
        assert_eq!(report.last_issued_at_tick, Some(3));
        assert_eq!(report.unparsed_bytes, 0);
        assert_eq!(report.status, CommandLogStatus::Ok);
        assert_eq!(report.error, None);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_reports_truncated_length_field_and_keeps_valid_prefix() {
        let dir = scratch("inspect-truncated-length");
        let log = CommandLog::new(&dir);
        log.append(&[envelope("cmd-1", 3)]).expect("追加一条");
        let mut bytes = fs::read(log.path()).expect("读日志");
        bytes.extend_from_slice(&[0x10, 0x00]);
        fs::write(log.path(), bytes).expect("写截断尾巴");
        let report = log.inspect();
        assert_eq!(report.records, 1);
        assert_eq!(report.unique_command_ids, 1);
        assert_eq!(report.status, CommandLogStatus::Truncated);
        assert_eq!(report.unparsed_bytes, 2);
        assert!(
            report
                .error
                .as_deref()
                .is_some_and(|error| error.contains("记录长度字段被截断"))
        );
        assert!(log.load().is_err(), "load 的严格拒绝必须保持不变");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_reports_truncated_record_body() {
        let dir = scratch("inspect-truncated-body");
        let log = CommandLog::new(&dir);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(COMMAND_LOG_MAGIC);
        bytes.extend_from_slice(&COMMAND_LOG_VERSION.to_le_bytes());
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 1, 2]);
        fs::create_dir_all(log.path().parent().expect("父目录")).expect("建目录");
        fs::write(log.path(), bytes).expect("写截断文件");
        let report = log.inspect();
        assert_eq!(report.records, 0);
        assert_eq!(report.status, CommandLogStatus::Truncated);
        assert_eq!(report.unparsed_bytes, 7);
        assert!(
            report
                .error
                .as_deref()
                .is_some_and(|error| error.contains("记录体被截断"))
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_reports_short_header_and_bad_magic_as_invalid() {
        let dir = scratch("inspect-bad-header");
        let log = CommandLog::new(&dir);
        fs::create_dir_all(log.path().parent().expect("父目录")).expect("建目录");

        fs::write(log.path(), COMMAND_LOG_MAGIC).expect("写短头");
        let short = log.inspect();
        assert!(!short.header_ok);
        assert_eq!(short.version, None);
        assert_eq!(short.status, CommandLogStatus::Invalid);
        assert_eq!(short.unparsed_bytes, COMMAND_LOG_MAGIC.len());

        fs::write(log.path(), b"NOTMAGI\0\x01\x00").expect("写坏魔数");
        let bad_magic = log.inspect();
        assert!(!bad_magic.header_ok);
        assert_eq!(bad_magic.version, Some(1));
        assert_eq!(bad_magic.status, CommandLogStatus::Invalid);
        assert!(
            bad_magic
                .error
                .as_deref()
                .is_some_and(|error| error.contains("魔数不匹配"))
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_reports_unknown_version_and_bad_record_as_invalid() {
        let dir = scratch("inspect-invalid");
        let log = CommandLog::new(&dir);
        fs::create_dir_all(log.path().parent().expect("父目录")).expect("建目录");

        let mut future = Vec::new();
        future.extend_from_slice(COMMAND_LOG_MAGIC);
        future.extend_from_slice(&99u16.to_le_bytes());
        fs::write(log.path(), future).expect("写未来版本");
        let version = log.inspect();
        assert!(version.header_ok);
        assert_eq!(version.version, Some(99));
        assert_eq!(version.status, CommandLogStatus::Invalid);
        assert!(
            version
                .error
                .as_deref()
                .is_some_and(|error| error.contains("不支持的格式版本 99"))
        );

        let mut bad_record = Vec::new();
        bad_record.extend_from_slice(COMMAND_LOG_MAGIC);
        bad_record.extend_from_slice(&COMMAND_LOG_VERSION.to_le_bytes());
        bad_record.extend_from_slice(&3u32.to_le_bytes());
        bad_record.extend_from_slice(&[0xff, 0xff, 0xff]);
        fs::write(log.path(), bad_record).expect("写坏记录");
        let record = log.inspect();
        assert_eq!(record.records, 0);
        assert_eq!(record.status, CommandLogStatus::Invalid);
        assert_eq!(record.unparsed_bytes, 7);
        assert!(
            record
                .error
                .as_deref()
                .is_some_and(|error| error.contains("记录"))
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn segments_rotate_and_load_in_order() {
        let dir = scratch("segments-order");
        let log = CommandLog::new(&dir);
        let first = envelope("cmd-1", 1);
        let second = envelope("cmd-2", 2);

        log.append_with_limit(std::slice::from_ref(&first), u64::MAX)
            .expect("写第一段");
        let limit = fs::metadata(log.path()).expect("活动段存在").len();
        log.append_with_limit(std::slice::from_ref(&second), limit)
            .expect("第二段触发轮转");

        assert!(log.segment_path(1).exists(), "活动段应改名为段 1");
        assert!(log.path().exists(), "轮转后应新建活动段");
        let loaded = log.load().expect("跨段读取");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].command_id(), first.command_id());
        assert_eq!(loaded[1].command_id(), second.command_id());

        let report = log.inspect();
        assert_eq!(report.status, CommandLogStatus::Ok);
        assert_eq!(report.records, 2);
        assert_eq!(
            report.bytes,
            fs::metadata(log.segment_path(1)).expect("段 1").len()
                + fs::metadata(log.path()).expect("活动段").len()
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_reads_archived_segments_without_an_active_segment() {
        let dir = scratch("segments-no-active");
        let log = CommandLog::new(&dir);
        log.append(&[envelope("cmd-1", 1), envelope("cmd-2", 2)])
            .expect("写日志");
        fs::rename(log.path(), log.segment_path(1)).expect("只留归档段");

        assert!(log.exists());
        let loaded = log.load().expect("没有活动段仍能读");
        assert_eq!(loaded.len(), 2);
        let report = log.inspect();
        assert_eq!(report.status, CommandLogStatus::Ok);
        assert_eq!(report.records, 2);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_committed_drops_records_at_or_after_the_snapshot() {
        let dir = scratch("committed-filter");
        let log = CommandLog::new(&dir);
        log.append(&[envelope("cmd-before", 3), envelope("cmd-at", 9)])
            .expect("写日志");

        let before = log
            .load_committed(Tick::new(9))
            .expect("早于水位的记录保留");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].command_id().as_str(), "cmd-before");

        let at = log
            .load_committed(Tick::new(3))
            .expect("达到水位的记录被丢弃");
        assert!(at.is_empty(), "issued_at_tick == baseline 是未提交尾巴");

        let after = log
            .load_committed(Tick::new(10))
            .expect("晚于水位的记录保留");
        assert_eq!(after.len(), 2);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_names_the_bad_segment_and_keeps_earlier_records() {
        let dir = scratch("segments-bad");
        let log = CommandLog::new(&dir);
        let first = envelope("cmd-1", 1);
        let second = envelope("cmd-2", 2);
        log.append_with_limit(std::slice::from_ref(&first), u64::MAX)
            .expect("写第一段");
        let limit = fs::metadata(log.path()).expect("活动段存在").len();
        log.append_with_limit(std::slice::from_ref(&second), limit)
            .expect("轮转并写第二段");

        let active = log.path().to_path_buf();
        let mut bytes = fs::read(&active).expect("读活动段");
        bytes.extend_from_slice(&[0x10, 0x00]);
        fs::write(&active, bytes).expect("写截断尾巴");

        let report = log.inspect();
        assert_eq!(report.records, 2, "前一段与活动段的完整记录都应计入");
        assert_eq!(
            report.bytes,
            fs::metadata(log.segment_path(1)).expect("段 1").len()
                + fs::metadata(&active).expect("活动段").len(),
            "bytes 是所有段的总量，不能只算到坏段之前"
        );
        assert_eq!(report.status, CommandLogStatus::Truncated);
        assert_eq!(report.unparsed_bytes, 2);
        assert!(
            report
                .error
                .as_deref()
                .is_some_and(|error| error.contains(COMMAND_LOG_FILE)),
            "错误必须点名坏掉的活动段：{:?}",
            report.error
        );
        assert!(log.load().is_err(), "load 的严格拒绝必须保持不变");
        fs::remove_dir_all(&dir).ok();
    }
}
