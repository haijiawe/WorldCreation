//! `world-store` —— 快照容器、载荷编解码器，以及持久化的存档协议。
//!
//! 本 crate 只负责一件事：把一段序列化后的世界状态载荷变成一个经过校验、原子写出的快照
//! 文件，再把它读回来。它**不**了解世界 schema（那是 `world-domain` 的事），不调度任何
//! 东西，并把存档索引留在 [`SaveSink`] 端口背后：[`SqliteSaveSink`] 是整个工作区中唯一
//! 打开世界数据库的地方（`docs/dependency-rules.json` 给本 crate 的
//! `database_scope: world_only`）。
//!
//! # 快照文件的布局（`docs/10` §2.3）
//!
//! ```text
//! magic("WCSNAP\0\0") | format_version(u16) | codec(u8) | schema_version(u32)
//! | payload_hash(32) | payload_len(u64) | payload
//! ```
//!
//! 所有整数均为小端、定宽，文件头 55 字节。格式 v1 原样存储未压缩的载荷
//! （`file_len = 55 + payload_len`）。`payload_hash` 是未压缩载荷上的 blake3，因此即便将来
//! 某个编解码器压缩了载荷，内容身份也不变；引入这样的编解码器需要一个新的 `codec` 标签
//! （`docs/05` §9.2）。
//!
//! # 用法
//!
//! ```
//! use world_store::{read_snapshot, write_snapshot, Codec};
//!
//! # fn main() -> Result<(), world_store::SnapshotError> {
//! let dir = std::env::temp_dir();
//! let path = dir.join(format!("world-store-doc-{}.wcsnap", std::process::id()));
//!
//! // 真实的调用方会在这里用 `Codec::DEFAULT` 编码一个 `world-domain` 值。
//! let payload = b"opaque world payload".to_vec();
//! let commit = write_snapshot(&path, &payload, world_store::SUPPORTED_SCHEMA_VERSIONS[0], Codec::DEFAULT)?;
//! let snapshot = read_snapshot(&path)?;
//!
//! assert_eq!(snapshot.payload(), payload.as_slice());
//! assert_eq!(commit.content_hash, snapshot.content_hash());
//! # std::fs::remove_file(&path).ok();
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]

pub mod actor_log;
pub mod agent;
pub mod archive;
mod bits;
mod codec;
pub mod decision_log;
mod error;
mod header;
pub mod input_log;
pub mod layout;
pub mod narrative;
pub mod saves;
mod snapshot;
mod synthetic;

pub use actor_log::{
    ACTOR_LOG_FILE, ACTOR_LOG_MAGIC, ACTOR_LOG_VERSION, ActorLogError, ActorLogReport,
    ActorLogStatus, CommandActorLog, CommandActorRecord,
};
pub use agent::{
    AGENT_APPROVAL_SCOPES, AGENT_APPROVAL_STATES, AGENT_SCHEMA_VERSION, AgentApprovalRow,
    AgentStore,
};
pub use archive::{
    ARCHIVE_FILE, ArchiveError, ArchiveFile, ArchiveHeader, ArchivedEvent, ArchivedIdentity,
    BLOCK_RECORDS, INDEX_FILE, IndexEntry, chain_step, load_verified, verify,
};
pub use bits::{F32Bits, F64Bits, FloatError};
pub use codec::{BincodeCodec, Codec, CodecError, PayloadCodec, PostcardCodec};
pub use decision_log::{
    DECISION_LOG_FILE, DECISION_LOG_MAGIC, DECISION_LOG_VERSION, DecisionLog, DecisionLogError,
};
pub use error::{Field, IoFailure, SnapshotError};
pub use header::{
    FORMAT_VERSION, FORMAT_VERSIONS, HEADER_LEN, MAGIC, SnapshotHeader, decode_header,
    encode_header,
};
pub use input_log::{
    COMMAND_LOG_FILE, COMMAND_LOG_MAGIC, COMMAND_LOG_VERSION, CommandLog, CommandLogReport,
    CommandLogStatus, InputLogError,
};
pub use layout::{
    ACCESS_DIR, ACCESS_USERS_FILE, AGENT_DB_FILE, AGENT_DIR, ARTIFACT_DIR, AgentPaths,
    CONTENT_PACKS_DIR, EXPORT_DIR, GROWTH_DIR, GROWTH_JOURNAL_FILE, GROWTH_NAMES_FILE, INPUT_DIR,
    INPUT_SUFFIX, LOG_DIR, NARRATIVE_FILE, SNAPSHOT_DIR, SNAPSHOT_SUFFIX, WORLD_INDEX_FILE,
    WORLDS_DIR, WorldPaths,
};
pub use narrative::{NARRATIVE_SCHEMA_VERSION, NarrativeError, NarrativeRow, NarrativeStore};
pub use saves::{
    MINIMUM_RETAINED_GENERATIONS, SaveError, SaveMeta, SaveSink, SnapshotRef, SqliteSaveSink,
};
pub use snapshot::{
    SUPPORTED_SCHEMA_VERSIONS, Snapshot, SnapshotCommit, read_snapshot, read_snapshot_with_schemas,
    write_snapshot,
};
pub use synthetic::{
    AggregateBatch, Being, Calendar, Cause, Creature, EventKind, Indexes, InputOrigin,
    MemoryRecord, Region, RngState, Scale, Stage, SubjectRef, WorldEvent, WorldMeta,
    WorldSnapshotV1,
};

/// 快照格式 v1 冻结的编解码器——在 crate 根部重新导出，因为每个调用方都需要它。
pub const DEFAULT_CODEC: Codec = Codec::DEFAULT;

#[cfg(test)]
mod tests {
    #[test]
    fn default_codec_is_a_known_codec() {
        assert!(super::Codec::ALL.contains(&super::DEFAULT_CODEC));
        assert!(!super::DEFAULT_CODEC.is_debug_only());
    }

    #[test]
    fn header_layout_constant_matches_the_documented_size() {
        assert_eq!(super::HEADER_LEN, 55);
        assert_eq!(&super::MAGIC, b"WCSNAP\0\0");
    }
}
