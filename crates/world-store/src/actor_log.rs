//! 命令提交者审计：把“谁提交了哪条命令、裁决是什么”追加到
//! `inputs/commands.actors`。
//!
//! # 为什么需要它
//!
//! R63 的 `inputs/commands.decisions` 只回答“同一条 `command_id` 第一次被如何裁决”，
//! 不记录提交者；`command.accepted` 事件里的 actor 也只有 `User` 这一层。
//! OPEN-48 还要求审计“谁提交了什么”。本模块用一份独立旁证回答这个问题：
//!
//! - 不进入世界状态，不参与 `state_hash`；
//! - 不改 `CommandEnvelope`、`commands.wcin` 或 `commands.decisions` 的格式；
//! - 被拒绝的命令也记录，因为审计要能看见失败的尝试；
//! - 同一 `command_id` 只保留第一次记录，避免重试把审计写花。
//!
//! # 文件布局
//!
//! ```text
//! magic("WCACTOR\0") | format_version(u16) | 逐条：len(u32) + postcard(CommandActorRecord)
//! ```
//!
//! 所有整数小端。文件只追加、不改写旧记录；解析是严格的，截断或坏记录不会被静默跳过。

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::INPUT_DIR;

/// 提交者审计的文件名，位于 `<world>/inputs/`。
pub const ACTOR_LOG_FILE: &str = "commands.actors";

/// 提交者审计的魔数。
pub const ACTOR_LOG_MAGIC: &[u8; 8] = b"WCACTOR\0";

/// 提交者审计的格式版本。
pub const ACTOR_LOG_VERSION: u16 = 1;

/// 一条命令提交者记录。
///
/// 字段刻意都是稳定、可读的短值；不保存 token、摘要或请求正文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandActorRecord {
    /// 命令的幂等键。
    pub command_id: String,
    /// 认证身份名；没有用户目录时是 `local` 或 `WORLD_ACCESS_USER`。
    pub user: String,
    /// 裁决时使用的角色：`observer` / `operator`。
    pub role: String,
    /// 身份是否来自 `access/users.json` 的 token 校验。
    pub authenticated: bool,
    /// 命令是否被接受。
    pub accepted: bool,
    /// `ACCEPTED` 或稳定拒绝码。
    pub code: String,
    /// 命令种类标签。
    pub kind: String,
    /// 命令发出时的 tick。
    pub issued_at_tick: u64,
}

/// 提交者审计的读写错误。
#[derive(Debug, thiserror::Error)]
pub enum ActorLogError {
    /// 文件系统读写失败。
    #[error("命令提交者审计 IO 失败：{0}")]
    Io(#[from] std::io::Error),
    /// 文件头不是本格式，或版本不受支持。
    #[error("命令提交者审计格式错误：{0}")]
    Format(String),
    /// 单条记录无法编解码。
    #[error("命令提交者审计记录编解码失败：{0}")]
    Record(String),
}

/// 提交者审计的只读状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorLogStatus {
    /// 文件不存在。
    Missing,
    /// 文件可完整解析。
    Ok,
    /// 文件存在但无法完整解析。
    Invalid,
}

impl ActorLogStatus {
    /// 稳定短名，供 CLI/JSON 使用。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Ok => "ok",
            Self::Invalid => "invalid",
        }
    }
}

/// 提交者审计的只读报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorLogReport {
    /// 文件是否存在。
    pub exists: bool,
    /// 文件字节数；不存在时为 0。
    pub bytes: u64,
    /// 成功解析的记录数。
    pub records: usize,
    /// 出现过的不同用户名，按字典序。
    pub users: Vec<String>,
    /// 最后一条记录。
    pub last: Option<CommandActorRecord>,
    /// 健康状态。
    pub status: ActorLogStatus,
    /// 状态为 `Invalid` 时的可读原因。
    pub error: Option<String>,
}

impl ActorLogReport {
    fn missing() -> Self {
        Self {
            exists: false,
            bytes: 0,
            records: 0,
            users: Vec::new(),
            last: None,
            status: ActorLogStatus::Missing,
            error: None,
        }
    }
}

/// `<world>/inputs/commands.actors` 的读写句柄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandActorLog {
    path: PathBuf,
}

impl CommandActorLog {
    /// 指向一个世界目录下的提交者审计。
    #[must_use]
    pub fn new(world_root: impl Into<PathBuf>) -> Self {
        let root: PathBuf = world_root.into();
        Self {
            path: root.join(INPUT_DIR).join(ACTOR_LOG_FILE),
        }
    }

    /// 文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 文件是否存在。
    #[must_use]
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// 读取全部记录；文件不存在时返回空表。
    ///
    /// # Errors
    ///
    /// 头部损坏、版本不支持、记录体损坏或重复 `command_id` 时返回错误。
    pub fn load(&self) -> Result<Vec<CommandActorRecord>, ActorLogError> {
        if !self.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&self.path)?;
        if bytes.len() < 10 {
            return Err(ActorLogError::Format(format!(
                "头部只有 {} 字节，至少需要 10",
                bytes.len()
            )));
        }
        if &bytes[..8] != ACTOR_LOG_MAGIC {
            return Err(ActorLogError::Format("魔数不匹配".to_owned()));
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != ACTOR_LOG_VERSION {
            return Err(ActorLogError::Format(format!(
                "不支持的格式版本 {version}，本版本只读 {ACTOR_LOG_VERSION}"
            )));
        }
        let mut records = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cursor = 10;
        while cursor < bytes.len() {
            if bytes.len() - cursor < 4 {
                return Err(ActorLogError::Format(format!(
                    "记录长度字段在偏移 {cursor} 处被截断"
                )));
            }
            let len = u32::from_le_bytes([
                bytes[cursor],
                bytes[cursor + 1],
                bytes[cursor + 2],
                bytes[cursor + 3],
            ]) as usize;
            cursor += 4;
            let end = cursor
                .checked_add(len)
                .ok_or_else(|| ActorLogError::Format("记录长度溢出地址空间".to_owned()))?;
            if end > bytes.len() {
                return Err(ActorLogError::Format(format!(
                    "记录体在偏移 {cursor} 处被截断：需要 {len} 字节，剩 {}",
                    bytes.len() - cursor
                )));
            }
            let record = postcard::from_bytes::<CommandActorRecord>(&bytes[cursor..end])
                .map_err(|error| ActorLogError::Record(error.to_string()))?;
            if !seen.insert(record.command_id.clone()) {
                return Err(ActorLogError::Format(format!(
                    "命令 {} 在提交者审计里出现了不止一次",
                    record.command_id
                )));
            }
            records.push(record);
            cursor = end;
        }
        Ok(records)
    }

    /// 追加一批记录，按 `command_id` 去重；已存在的 id 不会被覆盖。
    ///
    /// # Errors
    ///
    /// IO 失败、已有文件损坏或记录无法编码时返回错误；坏文件不会被盲目追加。
    pub fn append(&self, records: &[CommandActorRecord]) -> Result<(), ActorLogError> {
        if records.is_empty() {
            return Ok(());
        }
        let existing = self.load()?;
        let mut known: BTreeSet<&str> = existing
            .iter()
            .map(|record| record.command_id.as_str())
            .collect();
        let fresh: Vec<&CommandActorRecord> = records
            .iter()
            .filter(|record| known.insert(record.command_id.as_str()))
            .collect();
        if fresh.is_empty() {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        if file.metadata()?.len() == 0 {
            file.write_all(ACTOR_LOG_MAGIC)?;
            file.write_all(&ACTOR_LOG_VERSION.to_le_bytes())?;
        }
        for record in fresh {
            let bytes = postcard::to_allocvec(record)
                .map_err(|error| ActorLogError::Record(error.to_string()))?;
            let len = u32::try_from(bytes.len()).map_err(|_| {
                ActorLogError::Record(format!("单条记录 {} 字节超过 u32", bytes.len()))
            })?;
            file.write_all(&len.to_le_bytes())?;
            file.write_all(&bytes)?;
        }
        file.sync_data()?;
        Ok(())
    }

    /// 只读报告：文件存在性、字节数、记录数、不同用户和最后一条记录。
    ///
    /// 坏文件不阻塞 `worldctl info`：报告 `status = invalid` 与原因，世界本身仍可打开。
    #[must_use]
    pub fn inspect(&self) -> ActorLogReport {
        let bytes = match fs::metadata(&self.path) {
            Ok(meta) if meta.is_file() => meta.len(),
            _ => {
                if !self.exists() {
                    return ActorLogReport::missing();
                }
                0
            }
        };
        match self.load() {
            Ok(records) => {
                let users: Vec<String> = records
                    .iter()
                    .map(|record| record.user.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                ActorLogReport {
                    exists: true,
                    bytes,
                    records: records.len(),
                    users,
                    last: records.last().cloned(),
                    status: ActorLogStatus::Ok,
                    error: None,
                }
            }
            Err(error) => ActorLogReport {
                exists: true,
                bytes,
                records: 0,
                users: Vec::new(),
                last: None,
                status: ActorLogStatus::Invalid,
                error: Some(error.to_string()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

    fn scratch(label: &str) -> PathBuf {
        let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("wc-actors-{label}-{}-{seq}", std::process::id()));
        fs::create_dir_all(&root).expect("创建临时目录");
        root
    }

    fn record(id: &str, user: &str, accepted: bool) -> CommandActorRecord {
        CommandActorRecord {
            command_id: id.to_owned(),
            user: user.to_owned(),
            role: "operator".to_owned(),
            authenticated: true,
            accepted,
            code: if accepted {
                "ACCEPTED"
            } else {
                "UNKNOWN_BEING"
            }
            .to_owned(),
            kind: "order_being".to_owned(),
            issued_at_tick: 7,
        }
    }

    #[test]
    fn append_load_round_trip_and_deduplicates_by_id() {
        let root = scratch("round-trip");
        let log = CommandActorLog::new(&root);
        log.append(&[record("a", "alice", true), record("b", "bob", false)])
            .expect("写");
        log.append(&[
            record("a", "alice", true),
            record("a", "mallory", false),
            record("c", "alice", true),
        ])
        .expect("再写");
        let loaded = log.load().expect("读");
        assert_eq!(loaded.len(), 3);
        assert_eq!(
            loaded
                .iter()
                .map(|record| record.command_id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );
        assert_eq!(loaded[0].user, "alice", "同 id 的第一条不能被重试覆盖");
    }

    #[test]
    fn inspect_reports_users_and_the_last_record() {
        let root = scratch("inspect");
        let log = CommandActorLog::new(&root);
        log.append(&[record("a", "alice", true), record("b", "bob", false)])
            .expect("写");
        let report = log.inspect();
        assert!(report.exists);
        assert_eq!(report.records, 2);
        assert_eq!(report.users, vec!["alice", "bob"]);
        assert_eq!(report.last.expect("last").command_id, "b");
        assert_eq!(report.status, ActorLogStatus::Ok);
    }

    #[test]
    fn a_truncated_record_is_reported_instead_of_silently_ignored() {
        let root = scratch("truncated");
        let log = CommandActorLog::new(&root);
        log.append(&[record("a", "alice", true)]).expect("写");
        let mut bytes = fs::read(log.path()).expect("读");
        bytes.pop();
        fs::write(log.path(), bytes).expect("截断");
        let error = log.load().expect_err("必须拒绝");
        assert!(error.to_string().contains("截断"), "{error}");
        assert_eq!(log.inspect().status, ActorLogStatus::Invalid);
    }
}
