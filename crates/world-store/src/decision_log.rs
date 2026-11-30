//! 命令裁决台账：把“这条命令当时被如何裁决”追加到 `inputs/commands.decisions`。
//!
//! # 为什么需要它
//!
//! R60/R62 让同一个 `command_id` 在重启后不再二次落地，但只能返回
//! `DUPLICATE_COMMAND`。本模块把第一次的裁决也保存下来：重启后同一个 id 返回原来的
//! `ACCEPTED`/拒绝码与说明，而不是把“已经裁决过”当成一次新拒绝。
//!
//! # 文件布局
//!
//! ```text
//! magic("WCDECSN\0") | format_version(u16) | 逐条：len(u32) + postcard(CommandDecisionRecord)
//! ```
//!
//! 所有整数小端。只追加、不改写旧记录；同一 `command_id` 只在文件里出现一次。
//! 台账不参与 `state_hash`，也不是世界状态：它只是输入历史旁的裁决旁证。
//!
//! 读取按“快照 tick 水位”过滤（[`DecisionLog::load_committed`]）：记录在推进与保存
//! 之前追加，崩溃后可能领先快照；领先的那条命令还没有落地，不能在打开世界时被当成
//! 已提交历史。

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use world_domain::{CommandDecisionRecord, Tick};

use crate::layout::INPUT_DIR;

/// 裁决台账的文件名，位于 `<world>/inputs/`。
pub const DECISION_LOG_FILE: &str = "commands.decisions";

/// 裁决台账的魔数。
pub const DECISION_LOG_MAGIC: &[u8; 8] = b"WCDECSN\0";

/// 裁决台账的格式版本。
pub const DECISION_LOG_VERSION: u16 = 1;

/// 裁决台账的读写错误。
#[derive(Debug, thiserror::Error)]
pub enum DecisionLogError {
    /// 文件系统读写失败。
    #[error("命令裁决台账 IO 失败：{0}")]
    Io(#[from] std::io::Error),
    /// 文件头不是本格式，或版本不受支持。
    #[error("命令裁决台账格式错误：{0}")]
    Format(String),
    /// 单条记录无法编解码。
    #[error("命令裁决台账记录编解码失败：{0}")]
    Record(String),
}

/// `<world>/inputs/commands.decisions` 的读写句柄。
#[derive(Debug, Clone)]
pub struct DecisionLog {
    path: PathBuf,
}

impl DecisionLog {
    /// 指向一个世界目录下的裁决台账。
    #[must_use]
    pub fn new(world_root: impl Into<PathBuf>) -> Self {
        let root: PathBuf = world_root.into();
        Self {
            path: root.join(INPUT_DIR).join(DECISION_LOG_FILE),
        }
    }

    /// 台账文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 台账文件是否存在。
    #[must_use]
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// 读取全部记录；文件不存在时返回空表。
    ///
    /// # Errors
    ///
    /// 头部损坏、版本不支持、任一记录体无法解码时返回错误；不静默跳过坏记录。
    pub fn load(&self) -> Result<Vec<CommandDecisionRecord>, DecisionLogError> {
        if !self.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&self.path)?;
        if bytes.len() < 10 {
            return Err(DecisionLogError::Format(format!(
                "头部只有 {} 字节，至少需要 10",
                bytes.len()
            )));
        }
        if &bytes[..8] != DECISION_LOG_MAGIC {
            return Err(DecisionLogError::Format("魔数不匹配".to_owned()));
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != DECISION_LOG_VERSION {
            return Err(DecisionLogError::Format(format!(
                "不支持的格式版本 {version}，本版本只读 {DECISION_LOG_VERSION}"
            )));
        }
        let mut records = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cursor = 10;
        while cursor < bytes.len() {
            if bytes.len() - cursor < 4 {
                return Err(DecisionLogError::Format(format!(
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
                .ok_or_else(|| DecisionLogError::Format("记录长度溢出地址空间".to_owned()))?;
            if end > bytes.len() {
                return Err(DecisionLogError::Format(format!(
                    "记录体在偏移 {cursor} 处被截断：需要 {len} 字节，剩 {}",
                    bytes.len() - cursor
                )));
            }
            let record = postcard::from_bytes::<CommandDecisionRecord>(&bytes[cursor..end])
                .map_err(|error| DecisionLogError::Record(error.to_string()))?;
            if !seen.insert(record.command_id().as_str().to_owned()) {
                return Err(DecisionLogError::Format(format!(
                    "命令 {} 在台账里出现了不止一次",
                    record.command_id().as_str()
                )));
            }
            records.push(record);
            cursor = end;
        }
        Ok(records)
    }

    /// 只读取命令发出 tick 严格早于 `baseline` 的已接受记录。
    ///
    /// 这就是打开世界时的提交水位：`baseline` 是快照 tick，晚于或等于它的已接受
    /// 记录来自一次没有保存成功的推进，不能注入新会话。
    ///
    /// 拒绝记录不受水位限制：拒绝不改变世界，它只是同一 `command_id` 的幂等墓碑；
    /// 崩溃前写下的拒绝在重启后仍应返回原拒绝码，否则 `worldctl command` 的拒绝
    /// 会因为“没有推进、快照 tick 不变”而丢失。
    ///
    /// # Errors
    ///
    /// 与 [`Self::load`] 相同。
    pub fn load_committed(
        &self,
        baseline: Tick,
    ) -> Result<Vec<CommandDecisionRecord>, DecisionLogError> {
        Ok(self
            .load()?
            .into_iter()
            .filter(|record| {
                record.decision.is_rejected() || record.command.issued_at_tick() < baseline
            })
            .collect())
    }

    /// 追加一批记录，按 `command_id` 去重；已存在的 id 不会被覆盖。
    ///
    /// 文件不存在时先写头部。一次只追加新记录，不重写旧记录。
    ///
    /// # Errors
    ///
    /// IO 失败或已有文件无法读取时返回错误；已有文件损坏时不会盲目追加。
    pub fn append(&self, records: &[CommandDecisionRecord]) -> Result<(), DecisionLogError> {
        if records.is_empty() {
            return Ok(());
        }
        let existing = self.load()?;
        let mut known: BTreeSet<&str> = existing
            .iter()
            .map(|record| record.command_id().as_str())
            .collect();
        let mut fresh = Vec::new();
        for record in records {
            if known.insert(record.command_id().as_str()) {
                fresh.push(record);
            }
        }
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
            file.write_all(DECISION_LOG_MAGIC)?;
            file.write_all(&DECISION_LOG_VERSION.to_le_bytes())?;
        }
        for record in fresh {
            let bytes = postcard::to_allocvec(record)
                .map_err(|error| DecisionLogError::Record(error.to_string()))?;
            let len = u32::try_from(bytes.len()).map_err(|_| {
                DecisionLogError::Record(format!("单条记录 {} 字节超过 u32", bytes.len()))
            })?;
            file.write_all(&len.to_le_bytes())?;
            file.write_all(&bytes)?;
        }
        file.sync_data()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use world_domain::{
        CommandDecision, CommandEnvelope, CommandId, KindId, Payload, Revision, Source, WorldId,
    };

    static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

    fn scratch(label: &str) -> PathBuf {
        let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("wc-decisions-{label}-{}-{seq}", std::process::id()));
        fs::create_dir_all(&root).expect("创建临时目录");
        root
    }

    fn envelope(id: &str, tick: u64) -> CommandEnvelope {
        CommandEnvelope::new(
            CommandId::new(id).expect("id"),
            WorldId::from_bytes([7u8; 16]),
            Revision::new(tick),
            Tick::new(tick),
            Source::User,
            KindId::new("set_market_tax").expect("kind"),
            Payload::new(Vec::new()),
        )
    }

    fn record(id: &str, tick: u64) -> CommandDecisionRecord {
        CommandDecisionRecord::new(
            envelope(id, tick),
            CommandDecision::Accepted {
                kind: "set_market_tax".to_owned(),
                decided_at_tick: Tick::new(tick),
            },
        )
    }

    #[test]
    fn append_load_round_trip_and_deduplicates_by_id() {
        let root = scratch("round-trip");
        let log = DecisionLog::new(&root);
        log.append(&[record("a", 1), record("b", 2)]).expect("写");
        log.append(&[record("a", 1), record("a", 1), record("c", 3)])
            .expect("再写");
        let loaded = log.load().expect("读");
        assert_eq!(loaded.len(), 3);
        assert_eq!(
            loaded
                .iter()
                .map(|r| r.command_id().as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn load_committed_drops_accepted_records_at_the_watermark_but_keeps_rejections() {
        let root = scratch("watermark");
        let log = DecisionLog::new(&root);
        let rejected = CommandDecisionRecord::new(
            envelope("rejected", 2),
            CommandDecision::Rejected {
                code: "FUTURE_COMMAND".to_owned(),
                detail: "issued in the future".to_owned(),
            },
        );
        log.append(&[record("a", 1), record("b", 2), rejected, record("c", 3)])
            .expect("写");
        let committed = log.load_committed(Tick::new(2)).expect("读");
        assert_eq!(
            committed
                .iter()
                .map(|record| record.command_id().as_str())
                .collect::<Vec<_>>(),
            vec!["a", "rejected"],
            "已接受记录按水位过滤；拒绝是幂等墓碑，不能因为是当前 tick 的尾巴就丢掉"
        );
    }

    #[test]
    fn a_truncated_record_is_reported_instead_of_silently_ignored() {
        let root = scratch("truncated");
        let log = DecisionLog::new(&root);
        log.append(&[record("a", 1)]).expect("写");
        let mut bytes = fs::read(log.path()).expect("读");
        bytes.pop();
        fs::write(log.path(), bytes).expect("截断");
        let error = log.load().expect_err("必须拒绝");
        assert!(error.to_string().contains("截断"), "{error}");
    }
}
