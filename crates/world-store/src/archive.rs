//! The narrative archive: the oldest durable events, moved out of the live log but never lost.
//!
//! # Why an archive exists (OPEN-25)
//!
//! The narrative log is append-only and, before this module, unbounded in the durable kinds: a
//! measured run kept 6,139 durable events at 10,000 ticks / 200 beings and the count grew with
//! the clock. Dropping those events would delete history the world can still be asked about, and
//! picking a discard cap would mean inventing a policy nobody has measured. The decided policy is
//! therefore not "keep fewer" but "keep the same events somewhere cheaper": the oldest durable
//! prefix moves into this file, the state records how far it got (`ArchivedThrough` in the
//! kernel's `Narrative`), and replay verifies the file instead of skipping it.
//!
//! # Reading it back (JOB-0090)
//!
//! Until JOB-0090 the archive could only be read whole (`ArchiveFile::read_all`), which made it
//! write-only in practice: the projection's `event_feed` stops at the first event still in memory,
//! so a world's oldest history was unreachable even though it was on disk. Two things changed:
//!
//! * a record now carries the identity triple (actor, subject, place), so an archived event can be
//!   rendered as a row exactly like a live one (before, a row would have lost who did what to whom);
//! * a block index (`narrative-archive.idx`, 20 bytes per 256 records) records where every block
//!   starts, so `ArchiveFile::page_before` reads only the blocks a page can actually come from.
//!
//! The index is derived data, never a second source of truth: if it is missing, stale or
//! inconsistent with the archive header it is rebuilt by one scan of the file, and every read still
//! goes through the archive's own bytes. Deleting the `.idx` file costs one scan, never correctness.
//!
//! # File layout (fixed, little-endian, length-prefixed)
//!
//! ```text
//!     header (70 bytes, rewritten in place after every append)
//!       magic         8   b"WCARCH01"
//!       format        u16 2
//!       world_id     16   raw bytes of the world the archive belongs to
//!       through       u32  sequence of the last archived event (meaningful only when records > 0)
//!       records       u64  number of archived records (0 = nothing archived yet)
//!       digest       32   blake3 chain over every record, in file order
//!     record (repeated, in ascending (tick, sequence) order)
//!       sequence      u32
//!       tick          u64
//!       kind_len      u32  then kind_len bytes of UTF-8 kind
//!       actor_tag     u8   0 = user, 1 = system, 2 = entity
//!       actor_value        u16 for system, u128 (16 bytes LE) for entity, nothing for user
//!       subject       16   raw `EntityId::raw()`, little-endian
//!       place_flag    u8   0 = the event names no place, 1 = the next 16 bytes are the place id
//!       place         16   only when place_flag is 1
//!       payload_len   u32  then payload_len raw bytes
//! ```
//!
//! Index file (`narrative-archive.idx`, beside the archive):
//!
//! ```text
//!     header (38 bytes)
//!       magic         8   b"WCARCHIX"
//!       version       u16 1
//!       world_id     16
//!       block_records u32 256
//!       blocks        u64 number of entries that follow
//!     entry (repeated, one per block, ascending)
//!       first_sequence u32 sequence of the block's first record
//!       first_tick     u64 tick of the block's first record
//!       offset         u64 byte offset of the block's first record in the archive
//! ```
//!
//! Binary rather than JSON for three reasons that are all verifiable: this crate has no
//! `serde_json` dependency, a canonical byte layout has no whitespace to argue about, and the
//! chain is computed over exactly the bytes on disk — a "did the file change" question answered
//! by a digest over the same bytes that were written.
//!
//! The header is fixed-size on purpose: appending a batch means writing the records at the end
//! and then overwriting the first `HEADER_LEN` bytes. There is no rewrite of the whole file, so
//! the cost of an append is the size of the batch, not the size of the archive.
//!
//! # Format version 2, and why version 1 is refused rather than guessed
//!
//! Version 1 records carried no identity, so an archived row could only say "something of kind X
//! happened at tick T". Version 2 stores the triple. There is no migration: a version-1 file is
//! `ArchiveError::UnsupportedFormat`. This mirrors the save index's rule for snapshot layouts —
//! a layout change is a version change and old bytes are refused, never reinterpreted — and the
//! repository has no user-facing version-1 archive: the only ones on disk are development
//! artifacts under `.tmp/`, which are regenerated on demand. Guessing an identity for old records
//! (actor "unknown", place none) would put a permanent lie in the world's history, which is the
//! one thing an archive must not do.
//!
//! # The chain
//!
//! Each record is hashed into a running chain: `digest[i] = blake3(digest[i-1] || record[i])`,
//! starting from 32 zero bytes (`chain_step`). The state carries the final value, so it commits
//! to every archived byte: any flipped byte, dropped record, reordering or truncation changes the
//! value the state claims and `verify` refuses it. This is the same shape as the save index's
//! content addressing, applied to a growing file instead of a fixed snapshot.
//!
//! # What this module does not do
//!
//! It does not decide *what* to archive (that is `world_sim::retention::plan_archive`), and it
//! does not mutate a state. It is the byte owner: encode, append, read back, page, verify. The
//! caller writes the file first and only then commits the watermark into the state, because a
//! state that claims a digest the file does not contain is a world whose history cannot be
//! replayed — the one failure mode this module exists to make impossible to reach accidentally.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use world_domain::{
    CausedBy, CommandId, EntityId, EventActor, EventId, ProposalId, SystemId, WorldId,
};

/// Name of the archive file inside one world directory.
///
/// This is the only place in the workspace where this name is written down; callers take
/// `crate::WorldPaths::archive` instead. See the crate's layout module for why a second literal
/// is the defect the boundary checker exists to find.
pub const ARCHIVE_FILE: &str = "narrative-archive.bin";

/// Name of the block index beside the archive.
///
/// Like `ARCHIVE_FILE`, this literal lives here only; callers take `crate::WorldPaths::archive_index`.
pub const INDEX_FILE: &str = "narrative-archive.idx";

/// Magic bytes at the head of the file.
pub const MAGIC: [u8; 8] = *b"WCARCH01";

/// Format version of the header and record layout.
///
/// Version 2（JOB-0090）给每条记录加上了身份三元组（actor / subject / place）。
/// Version 3（R5a）又给每条记录加上了 `caused_by`：一段历史如果丢掉了因果边，
/// `worldctl explain` 追到归档就只能说「不知道谁引起的」，而真相是它记过。
/// 两个旧版本一律 `ArchiveError::UnsupportedFormat`，不迁移——理由与模块文档里写的一样：
/// 猜一个身份或一条因果边，等于把永久的谎话写进世界的历史。
pub const FORMAT_VERSION: u16 = 3;

/// Size of the fixed header in bytes: magic 8 + format 2 + world 16 + through 4 + records 8 +
/// digest 32.
pub const HEADER_LEN: usize = 8 + 2 + 16 + 4 + 8 + 32;

/// The all-zero chain value an empty archive starts from.
pub const EMPTY_DIGEST: [u8; 32] = [0u8; 32];

/// Magic bytes at the head of the block index.
pub const INDEX_MAGIC: [u8; 8] = *b"WCARCHIX";

/// Version of the block index layout.
pub const INDEX_VERSION: u16 = 1;

/// Size of the fixed index header: magic 8 + version 2 + world 16 + block_records 4 + blocks 8.
pub const INDEX_HEADER_LEN: usize = 8 + 2 + 16 + 4 + 8;

/// Records per index block. A page of `event_feed` (at most 500 rows) touches at most three
/// blocks, so this trades a 20-byte entry per 256 records for "read a few kilobytes, not the file".
pub const BLOCK_RECORDS: u32 = 256;

/// The actor tag byte for a user-initiated event.
const ACTOR_USER: u8 = 0;
/// The actor tag byte for a system-initiated event (followed by a little-endian `u16`).
const ACTOR_SYSTEM: u8 = 1;
/// The actor tag byte for an entity-initiated event (followed by the raw `u128`).
const ACTOR_ENTITY: u8 = 2;
/// The place flag byte for an event that names no place.
const PLACE_NONE: u8 = 0;
/// The place flag byte for an event that names a place (followed by the raw `u128`).
const PLACE_SOME: u8 = 1;
/// 因果边 tag：没有因果边（R5a 起，位置 3 起是 v2 记录里不存在的新字节）。
const CAUSE_NONE: u8 = 0;
/// 因果边指向另一条事实。
const CAUSE_EVENT: u8 = 1;
/// 因果边指向一条命令（本仓目前追不到持久化记录，见 `worldctl explain`）。
const CAUSE_COMMAND: u8 = 2;
/// 因果边指向一条 proposal。
const CAUSE_PROPOSAL: u8 = 3;

/// 写入一段 id 文本：`u32` 小端长度前缀 + UTF-8。
fn push_id_text(out: &mut Vec<u8>, text: &str) {
    let len = u32::try_from(text.len()).expect("an id is far shorter than u32::MAX bytes");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// 读回一段 id 文本，交给调用方按自己的 id 类型重新校验。
///
/// 不在这里做类型判断：同一串字节可能是 `EventId` 也可能是 `CommandId`，tag 已经说了是哪种，
/// 交给对应的 `::new` 校验才是唯一一处「什么算合法 id」的定义。
fn read_id_text(cursor: &mut Cursor<'_>) -> Result<String, ArchiveError> {
    let len = cursor.u32()? as usize;
    let bytes = cursor.bytes(len)?;
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| ArchiveError::ShortFile {
            detail: "record caused_by id is not UTF-8",
        })
}

/// One archived narrative event.
///
/// This is the on-disk form of `world_domain::EventEnvelope`: the fields the archive needs to
/// be verifiable and readable without the kernel. The event id is derivable from the sequence
/// (`evt_<sequence>`), so it is not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedEvent {
    /// The event's sequence number in the world's log.
    pub sequence: u32,
    /// The event kind, e.g. `being.contact`.
    pub kind: String,
    /// The opaque payload bytes, exactly as the envelope held them.
    pub payload: Vec<u8>,
    /// The tick the event was filed at.
    pub tick: u64,
    /// Who acted, what the event was about, and where it happened.
    pub identity: ArchivedIdentity,
}

/// The identity triple of an archived event.
///
/// Without it an archived row could only say "kind X at tick T": the projection renders
/// "kind by actor" plus the place name, so dropping these fields made the oldest history
/// unrenderable and therefore (for the feed) unreachable. Storing them is what let JOB-0090 page
/// into the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedIdentity {
    /// Who caused the event.
    pub actor: EventActor,
    /// The entity the event is about.
    pub subject: EntityId,
    /// The place the event happened at, when the world knows one.
    pub place: Option<EntityId>,
    /// What caused the event, when the producer recorded a cause (R5a).
    ///
    /// 归档到这里的理由与身份三元组相同：一段旧历史如果丢掉了因果边，`worldctl explain`
    /// 追到归档就只会说「不知道谁引起的」，而真相是它记过、只是搬去别处时弄丢了。
    /// `None` 表示**写这条记录时就没记**（本批只补了几类事件），不是「丢了」。
    pub caused_by: Option<CausedBy>,
}

impl ArchivedEvent {
    /// Encodes this record exactly as it is written to the file.
    ///
    /// Length-prefixed and little-endian, in the order documented on the module: `sequence`,
    /// `tick`, `kind_len` + kind, the actor, the subject, the place, `payload_len` + payload. The
    /// encoder is public because the kernel's archive plan computes the same chain this module
    /// writes; both sides must hash identical bytes, so there is exactly one encoder.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let kind = self.kind.as_bytes();
        let kind_len = u32::try_from(kind.len()).expect("a kind id is at most 64 bytes");
        let payload_len = u32::try_from(self.payload.len()).expect("a payload fits in u32 bytes");
        let actor_len = match self.identity.actor {
            EventActor::User => 0,
            EventActor::System(_) => 2,
            EventActor::Entity(_) => 16,
        };
        let place_len = if self.identity.place.is_some() { 17 } else { 1 };
        let mut out = Vec::with_capacity(
            4 + 8 + 4 + kind.len() + 1 + actor_len + 16 + place_len + 4 + self.payload.len(),
        );
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&self.tick.to_le_bytes());
        out.extend_from_slice(&kind_len.to_le_bytes());
        out.extend_from_slice(kind);
        match self.identity.actor {
            EventActor::User => out.push(ACTOR_USER),
            EventActor::System(system) => {
                out.push(ACTOR_SYSTEM);
                out.extend_from_slice(&system.get().to_le_bytes());
            }
            EventActor::Entity(entity) => {
                out.push(ACTOR_ENTITY);
                out.extend_from_slice(&entity.raw().to_le_bytes());
            }
        }
        out.extend_from_slice(&self.identity.subject.raw().to_le_bytes());
        match self.identity.place {
            None => out.push(PLACE_NONE),
            Some(place) => {
                out.push(PLACE_SOME);
                out.extend_from_slice(&place.raw().to_le_bytes());
            }
        }
        out.extend_from_slice(&payload_len.to_le_bytes());
        out.extend_from_slice(&self.payload);
        // R5a：因果边。显式 tag、不省略，与 actor / place 同一口径。
        match &self.identity.caused_by {
            None => out.push(CAUSE_NONE),
            Some(CausedBy::Event(id)) => {
                out.push(CAUSE_EVENT);
                push_id_text(&mut out, id.as_str());
            }
            Some(CausedBy::Command(id)) => {
                out.push(CAUSE_COMMAND);
                push_id_text(&mut out, id.as_str());
            }
            Some(CausedBy::Proposal(id)) => {
                out.push(CAUSE_PROPOSAL);
                push_id_text(&mut out, id.as_str());
            }
        }
        out
    }

    /// Decodes one version-2 record from `bytes`, returning it and how many bytes it consumed.
    ///
    /// # Errors
    ///
    /// `ArchiveError::ShortFile` when a prefix or a body runs past the end of `bytes`, when the
    /// kind is not UTF-8, or when the actor tag or an entity id is not one this build can
    /// represent.
    pub fn decode(bytes: &[u8]) -> Result<(Self, usize), ArchiveError> {
        let mut cursor = Cursor::new(bytes);
        let sequence = cursor.u32()?;
        let tick = cursor.u64()?;
        let kind_len = cursor.u32()? as usize;
        let kind = cursor.bytes(kind_len)?;
        let kind = std::str::from_utf8(kind)
            .map_err(|_| ArchiveError::ShortFile {
                detail: "record kind is not UTF-8",
            })?
            .to_owned();
        let actor = match cursor.u8()? {
            ACTOR_USER => EventActor::User,
            ACTOR_SYSTEM => EventActor::System(SystemId::new(cursor.u16()?)),
            ACTOR_ENTITY => EventActor::Entity(decode_entity(cursor.bytes(16)?)?),
            _ => {
                return Err(ArchiveError::ShortFile {
                    detail: "record actor tag is not one this build knows",
                });
            }
        };
        let subject = decode_entity(cursor.bytes(16)?)?;
        let place = match cursor.u8()? {
            PLACE_NONE => None,
            PLACE_SOME => Some(decode_entity(cursor.bytes(16)?)?),
            _ => {
                return Err(ArchiveError::ShortFile {
                    detail: "record place flag is not one this build knows",
                });
            }
        };
        let payload_len = cursor.u32()? as usize;
        let payload = cursor.bytes(payload_len)?.to_vec();
        let caused_by = match cursor.u8()? {
            CAUSE_NONE => None,
            tag @ (CAUSE_EVENT | CAUSE_COMMAND | CAUSE_PROPOSAL) => {
                let text = read_id_text(&mut cursor)?;
                let cause = match tag {
                    CAUSE_EVENT => EventId::new(text).map(CausedBy::Event).map_err(|_| {
                        ArchiveError::ShortFile {
                            detail: "record caused_by event id is not a legal event id",
                        }
                    })?,
                    CAUSE_COMMAND => CommandId::new(text).map(CausedBy::Command).map_err(|_| {
                        ArchiveError::ShortFile {
                            detail: "record caused_by command id is not a legal command id",
                        }
                    })?,
                    _ => ProposalId::new(text).map(CausedBy::Proposal).map_err(|_| {
                        ArchiveError::ShortFile {
                            detail: "record caused_by proposal id is not a legal proposal id",
                        }
                    })?,
                };
                Some(cause)
            }
            _ => {
                return Err(ArchiveError::ShortFile {
                    detail: "record caused_by tag is not one this build knows",
                });
            }
        };
        Ok((
            Self {
                sequence,
                kind,
                payload,
                tick,
                identity: ArchivedIdentity {
                    actor,
                    subject,
                    place,
                    caused_by,
                },
            },
            cursor.position,
        ))
    }
}

/// Rebuilds an `EntityId` from its 16 little-endian bytes.
///
/// The domain type validates the layout (kind code, non-zero counter), and a failure here means
/// the archive holds an id this build cannot name — an error, not a zeroed placeholder.
fn decode_entity(bytes: &[u8]) -> Result<EntityId, ArchiveError> {
    let mut raw = [0u8; 16];
    raw.copy_from_slice(bytes);
    EntityId::from_raw(u128::from_le_bytes(raw)).map_err(|_| ArchiveError::ShortFile {
        detail: "record entity id is not one this build can represent",
    })
}

/// A minimal little-endian reader that reports truncation as `ArchiveError::ShortFile`.
struct Cursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8], ArchiveError> {
        let end = self
            .position
            .checked_add(len)
            .ok_or(ArchiveError::ShortFile {
                detail: "record length overflows the address space",
            })?;
        if end > self.bytes.len() {
            return Err(ArchiveError::ShortFile {
                detail: "a record runs past the end of the file",
            });
        }
        let slice = &self.bytes[self.position..end];
        self.position = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, ArchiveError> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ArchiveError> {
        let raw = self.bytes(2)?;
        let mut out = [0u8; 2];
        out.copy_from_slice(raw);
        Ok(u16::from_le_bytes(out))
    }

    fn u32(&mut self) -> Result<u32, ArchiveError> {
        let raw = self.bytes(4)?;
        let mut out = [0u8; 4];
        out.copy_from_slice(raw);
        Ok(u32::from_le_bytes(out))
    }

    fn u64(&mut self) -> Result<u64, ArchiveError> {
        let raw = self.bytes(8)?;
        let mut out = [0u8; 8];
        out.copy_from_slice(raw);
        Ok(u64::from_le_bytes(out))
    }
}

/// The fixed header at the head of the archive file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveHeader {
    /// The world this archive belongs to.
    pub world_id: WorldId,
    /// Sequence of the last archived event. Only meaningful when `records > 0`.
    pub through: u32,
    /// The chain over every record in the file.
    pub digest: [u8; 32],
    /// How many records the file holds.
    pub records: u64,
}

impl ArchiveHeader {
    /// The header of a file that holds nothing yet.
    #[must_use]
    pub fn empty(world_id: WorldId) -> Self {
        Self {
            world_id,
            through: 0,
            digest: EMPTY_DIGEST,
            records: 0,
        }
    }

    /// How many index blocks the current record count needs.
    #[must_use]
    pub fn blocks(&self) -> u64 {
        self.records.div_ceil(u64::from(BLOCK_RECORDS))
    }

    fn encode(&self) -> [u8; HEADER_LEN] {
        let mut out = [0u8; HEADER_LEN];
        let mut offset = 0;
        out[offset..offset + 8].copy_from_slice(&MAGIC);
        offset += 8;
        out[offset..offset + 2].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        offset += 2;
        out[offset..offset + 16].copy_from_slice(self.world_id.as_bytes());
        offset += 16;
        out[offset..offset + 4].copy_from_slice(&self.through.to_le_bytes());
        offset += 4;
        out[offset..offset + 8].copy_from_slice(&self.records.to_le_bytes());
        offset += 8;
        out[offset..offset + 32].copy_from_slice(&self.digest);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, ArchiveError> {
        if bytes.len() < HEADER_LEN {
            return Err(ArchiveError::ShortFile {
                detail: "the file is shorter than its 70-byte header",
            });
        }
        if bytes[..8] != MAGIC {
            return Err(ArchiveError::BadMagic);
        }
        let mut format = [0u8; 2];
        format.copy_from_slice(&bytes[8..10]);
        let format = u16::from_le_bytes(format);
        if format != FORMAT_VERSION {
            return Err(ArchiveError::UnsupportedFormat {
                found: format,
                supported: FORMAT_VERSION,
            });
        }
        let mut world = [0u8; 16];
        world.copy_from_slice(&bytes[10..26]);
        let mut through = [0u8; 4];
        through.copy_from_slice(&bytes[26..30]);
        let mut records = [0u8; 8];
        records.copy_from_slice(&bytes[30..38]);
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&bytes[38..70]);
        Ok(Self {
            world_id: WorldId::from_bytes(world),
            through: u32::from_le_bytes(through),
            digest,
            records: u64::from_le_bytes(records),
        })
    }
}

/// One block of the block index: where the block's first record starts and what it is.
///
/// Entries are ascending because records are appended in ascending `(tick, sequence)` order, so
/// the index is a sparse sorted array the reader can binary-search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    /// Sequence of the block's first record.
    pub first_sequence: u32,
    /// Tick of the block's first record.
    pub first_tick: u64,
    /// Byte offset of the block's first record in the archive file.
    pub offset: u64,
}

impl IndexEntry {
    fn encode(&self) -> [u8; 20] {
        let mut out = [0u8; 20];
        out[0..4].copy_from_slice(&self.first_sequence.to_le_bytes());
        out[4..12].copy_from_slice(&self.first_tick.to_le_bytes());
        out[12..20].copy_from_slice(&self.offset.to_le_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut sequence = [0u8; 4];
        sequence.copy_from_slice(&bytes[0..4]);
        let mut tick = [0u8; 8];
        tick.copy_from_slice(&bytes[4..12]);
        let mut offset = [0u8; 8];
        offset.copy_from_slice(&bytes[12..20]);
        Self {
            first_sequence: u32::from_le_bytes(sequence),
            first_tick: u64::from_le_bytes(tick),
            offset: u64::from_le_bytes(offset),
        }
    }
}

/// One step of the archive chain: `blake3(previous || record)`.
///
/// Starting from `EMPTY_DIGEST`, folding this over every record in file order reproduces
/// `ArchiveHeader::digest`. That equivalence is the whole verification: `verify` recomputes it
/// from the beginning, so a file that agrees with the header but not with the bytes cannot pass.
#[must_use]
pub fn chain_step(previous: &[u8; 32], record: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(previous);
    hasher.update(record);
    *hasher.finalize().as_bytes()
}

/// Why the archive could not be opened, read, appended or verified.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// The file could not be read or written.
    #[error("archive i/o failed: {0}")]
    Io(#[from] std::io::Error),
    /// The file ends in the middle of the header or of a record.
    #[error("archive is truncated: {detail}")]
    ShortFile {
        /// Which part of the file ran short.
        detail: &'static str,
    },
    /// The file does not start with `MAGIC`.
    #[error("archive does not begin with the expected magic")]
    BadMagic,
    /// The file's format version is not the one this build writes.
    #[error(
        "archive format version {found} is not supported; this build reads and writes {supported}"
    )]
    UnsupportedFormat {
        /// The version found in the file's header.
        found: u16,
        /// The version this build understands.
        supported: u16,
    },
    /// The file belongs to a different world.
    #[error("archive belongs to world {found}, not {expected}")]
    ForeignWorld {
        /// The world the file was written for.
        found: WorldId,
        /// The world the caller asked for.
        expected: WorldId,
    },
    /// An appended batch does not continue the file's sequence order.
    #[error("archive sequence {found} does not continue from {expected}")]
    OutOfOrder {
        /// The sequence the batch tried to append.
        found: u32,
        /// The sequence the file required next.
        expected: u32,
    },
    /// The chain recomputed from the records disagrees with the state's digest.
    #[error("archive digest mismatch: the state claims {expected}, the file chains to {found}")]
    DigestMismatch {
        /// The digest the state carries.
        expected: String,
        /// The digest recomputed from the records.
        found: String,
    },
    /// The state's watermark is not the last archived sequence.
    #[error(
        "archive watermark mismatch: the state claims through {expected}, the file ends at {found}"
    )]
    ThroughMismatch {
        /// The watermark the state carries.
        expected: u32,
        /// The last sequence actually in the file.
        found: u32,
    },
}

/// An opened archive file, positioned to append.
///
/// The handle is kept open because the caller appends in batches over the life of a run; the
/// header is rewritten in place after each batch, so the file is always self-describing.
#[derive(Debug)]
pub struct ArchiveFile {
    path: PathBuf,
    file: File,
    header: ArchiveHeader,
    /// Block index, loaded on first [`Self::page_before`] and kept in step by [`Self::append`].
    ///
    /// [`None`] means "not loaded yet": an append-only process never pays for it, and a reader pays
    /// one scan (or one index read) on its first page.
    index: Option<Vec<IndexEntry>>,
}

impl ArchiveFile {
    /// Opens the archive at `path`, creating it for `world_id` when it does not exist.
    ///
    /// A file that exists is never silently replaced: a header that does not belong to
    /// `world_id` is [`ArchiveError::ForeignWorld`], so a wrong path surfaces as an error instead
    /// of starting a fresh archive and leaving the old one orphaned.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::Io`] when the file cannot be opened, [`ArchiveError::BadMagic`] when it is
    /// not an archive, [`ArchiveError::UnsupportedFormat`] when it is an archive from an older
    /// layout, [`ArchiveError::ShortFile`] when it is shorter than its header, and
    /// [`ArchiveError::ForeignWorld`] when it belongs to another world.
    pub fn open_or_create(path: impl AsRef<Path>, world_id: WorldId) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let mut archive = Self {
            path,
            file,
            header: ArchiveHeader::empty(world_id),
            index: None,
        };
        let len = archive.file.metadata()?.len();
        if len == 0 {
            archive.file.write_all(&archive.header.encode())?;
            archive.file.sync_all()?;
            return Ok(archive);
        }
        let mut head = [0u8; HEADER_LEN];
        archive.file.seek(SeekFrom::Start(0))?;
        archive
            .file
            .read_exact(&mut head)
            .map_err(|_| ArchiveError::ShortFile {
                detail: "the file is shorter than its 70-byte header",
            })?;
        let header = ArchiveHeader::decode(&head)?;
        if header.world_id != world_id {
            return Err(ArchiveError::ForeignWorld {
                found: header.world_id,
                expected: world_id,
            });
        }
        archive.header = header;
        Ok(archive)
    }

    /// Opens an existing archive for reading; never creates one.
    ///
    /// Replay uses this instead of [`Self::open_or_create`] because a replay must not be able to
    /// invent the file it is verifying: a missing archive is [`ArchiveError::Io`] with
    /// [`std::io::ErrorKind::NotFound`], which the caller reports as "the world claims an archive
    /// that is not on disk".
    ///
    /// # Errors
    ///
    /// [`ArchiveError::Io`] when the file is absent or unreadable, [`ArchiveError::ShortFile`]
    /// when it is shorter than its header, [`ArchiveError::BadMagic`] when it is not an archive,
    /// [`ArchiveError::UnsupportedFormat`] for an older layout, and [`ArchiveError::ForeignWorld`]
    /// when it belongs to another world.
    pub fn open(path: impl AsRef<Path>, world_id: WorldId) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        let mut file = OpenOptions::new().read(true).write(true).open(&path)?;
        let mut head = [0u8; HEADER_LEN];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut head)
            .map_err(|_| ArchiveError::ShortFile {
                detail: "the file is shorter than its 70-byte header",
            })?;
        let header = ArchiveHeader::decode(&head)?;
        if header.world_id != world_id {
            return Err(ArchiveError::ForeignWorld {
                found: header.world_id,
                expected: world_id,
            });
        }
        Ok(Self {
            path,
            file,
            header,
            index: None,
        })
    }

    /// The header as it stood when the file was opened or after the last append.
    #[must_use]
    pub fn header(&self) -> &ArchiveHeader {
        &self.header
    }

    /// The path this archive was opened from.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The path of the block index beside this archive.
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.path.with_file_name(INDEX_FILE)
    }

    /// Appends `events`, continuing the chain from the header digest, and returns the new digest.
    ///
    /// The batch must be strictly ascending, and every sequence must be above the file's
    /// watermark ([`ArchiveError::OutOfOrder`] otherwise). Gaps *between* records are normal and
    /// expected: only durable events reach the archive, and the derived kinds
    /// (`being.contact`, `narrative.tick_digest`) are dropped rather than archived, so the
    /// archived sequences are a sparse subsequence of the world's history.
    ///
    /// What the archive must not contain is a record that is *older* than one it already holds,
    /// because that would make "the archived prefix" meaningless — every consumer relies on the
    /// records being the oldest history, in order.
    ///
    /// Records are written first and the header last, so an interrupted append leaves a file whose
    /// header describes only the batches that fully landed. The returned digest is what the caller
    /// must write into the state.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::OutOfOrder`] for a batch that is not ascending past the watermark, and
    /// [`ArchiveError::Io`] when the bytes cannot be written.
    pub fn append(&mut self, events: &[ArchivedEvent]) -> Result<[u8; 32], ArchiveError> {
        if events.is_empty() {
            return Ok(self.header.digest);
        }
        // The watermark is the last archived sequence; an empty file accepts anything, including
        // sequence 0 (`evt_0` is this repo's first event).
        let mut previous = if self.header.records == 0 {
            None
        } else {
            Some(self.header.through)
        };
        for event in events {
            if let Some(previous) = previous
                && event.sequence <= previous
            {
                return Err(ArchiveError::OutOfOrder {
                    found: event.sequence,
                    expected: previous.checked_add(1).ok_or(ArchiveError::OutOfOrder {
                        found: event.sequence,
                        expected: previous,
                    })?,
                });
            }
            previous = Some(event.sequence);
        }

        let mut digest = self.header.digest;
        let mut encoded = Vec::new();
        for event in events {
            let record = event.encode();
            digest = chain_step(&digest, &record);
            encoded.extend_from_slice(&record);
        }

        let start = self.file.seek(SeekFrom::End(0))?;
        // Index maintenance happens against the same record numbering the reader uses: block `b`
        // begins at record `b * BLOCK_RECORDS`, so a block entry is created exactly when a batch
        // crosses a multiple of `BLOCK_RECORDS`.
        let mut new_entries = Vec::new();
        let mut cursor = start;
        for (offset, event) in events.iter().enumerate() {
            let position = self.header.records + offset as u64;
            if position.is_multiple_of(u64::from(BLOCK_RECORDS)) {
                new_entries.push(IndexEntry {
                    first_sequence: event.sequence,
                    first_tick: event.tick,
                    offset: cursor,
                });
            }
            cursor += event.encode().len() as u64;
        }
        self.file.write_all(&encoded)?;
        self.file.sync_all()?;

        let last = &events[events.len() - 1];
        let header = ArchiveHeader {
            world_id: self.header.world_id,
            through: last.sequence,
            digest,
            records: self.header.records + events.len() as u64,
        };
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header.encode())?;
        self.file.sync_all()?;
        self.header = header;

        // A loaded index is extended and rewritten; an unloaded one stays absent so the next
        // reader rebuilds it from the file (see `Self::ensure_index`).
        if let Some(index) = &mut self.index {
            index.extend(new_entries);
            let entries = index.clone();
            self.write_index(&entries)?;
        }
        Ok(digest)
    }

    /// Reads every record back, in file order.
    ///
    /// A record that runs past the end of the file is [`ArchiveError::ShortFile`]: a truncated
    /// archive is an error, never a shorter list. Paging readers should use
    /// [`Self::page_before`] instead: this call decodes the whole file.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::Io`] when the file cannot be read, [`ArchiveError::ShortFile`] when it ends
    /// mid-record, and [`ArchiveError::BadMagic`] when the header is not an archive header.
    pub fn read_all(&self) -> Result<Vec<ArchivedEvent>, ArchiveError> {
        let bytes = std::fs::read(&self.path)?;
        let header = ArchiveHeader::decode(&bytes)?;
        if header.world_id != self.header.world_id {
            return Err(ArchiveError::ForeignWorld {
                found: header.world_id,
                expected: self.header.world_id,
            });
        }
        let mut events = Vec::new();
        let mut offset = HEADER_LEN;
        while offset < bytes.len() {
            let (event, consumed) = ArchivedEvent::decode(&bytes[offset..])?;
            events.push(event);
            offset += consumed;
        }
        if events.len() as u64 != header.records {
            return Err(ArchiveError::ShortFile {
                detail: "the header counts more records than the file holds",
            });
        }
        Ok(events)
    }

    /// Reads up to `limit` records strictly older than `before`, newest first.
    ///
    /// `before` is the `(tick, sequence)` key the caller already has (the last row it showed) or
    /// [`None`] for "from the newest archived record backwards". The result is ordered exactly like
    /// the live feed: descending by `(tick, sequence)`, so the caller can concatenate.
    ///
    /// Only the blocks a page can come from are read: the index says where each block starts, and
    /// blocks are skipped whole when their first key is not older than `before`. A short result
    /// means the archive is exhausted, not that something failed.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::Io`] when the file cannot be read, [`ArchiveError::ShortFile`] when a block
    /// does not decode, and [`ArchiveError::ForeignWorld`] or [`ArchiveError::UnsupportedFormat`]
    /// when the file on disk is no longer the archive this handle opened.
    pub fn page_before(
        &mut self,
        before: Option<(u64, u32)>,
        limit: usize,
    ) -> Result<Vec<ArchivedEvent>, ArchiveError> {
        if limit == 0 || self.header.records == 0 {
            return Ok(Vec::new());
        }
        let end_of_file = self.file.metadata()?.len();
        self.ensure_index()?;
        let entries = self.index.clone().unwrap_or_default();
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        // Last block whose first key is older than `before`; everything after it starts too new.
        let start_block = match before {
            None => entries.len() - 1,
            Some(key) => match entries
                .partition_point(|entry| (entry.first_tick, entry.first_sequence) < key)
            {
                0 => return Ok(Vec::new()),
                count => count - 1,
            },
        };
        let mut out = Vec::new();
        for block in (0..=start_block).rev() {
            let start = entries[block].offset;
            let end = entries
                .get(block + 1)
                .map_or(end_of_file, |entry| entry.offset);
            let bytes = self.read_range(start, end)?;
            let mut records = Vec::new();
            let mut offset = 0;
            while offset < bytes.len() {
                let (event, consumed) = ArchivedEvent::decode(&bytes[offset..])?;
                records.push(event);
                offset += consumed;
            }
            for event in records.into_iter().rev() {
                if let Some(key) = before
                    && (event.tick, event.sequence) >= key
                {
                    continue;
                }
                out.push(event);
                if out.len() == limit {
                    return Ok(out);
                }
            }
        }
        Ok(out)
    }

    /// Reads the byte range `[start, end)` of the archive.
    fn read_range(&mut self, start: u64, end: u64) -> Result<Vec<u8>, ArchiveError> {
        let len =
            usize::try_from(end.saturating_sub(start)).map_err(|_| ArchiveError::ShortFile {
                detail: "a block is larger than this platform can address",
            })?;
        let mut bytes = vec![0u8; len];
        self.file.seek(SeekFrom::Start(start))?;
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// Loads the block index, rebuilding it from the archive when it is missing or stale.
    fn ensure_index(&mut self) -> Result<(), ArchiveError> {
        if self.index.is_some() {
            return Ok(());
        }
        let expected = self.header.blocks();
        if let Some(index) = self.read_index()?
            && index.len() as u64 == expected
        {
            self.index = Some(index);
            return Ok(());
        }
        let rebuilt = self.rebuild_index()?;
        self.write_index(&rebuilt)?;
        self.index = Some(rebuilt);
        Ok(())
    }

    /// Reads the sidecar index, returning [`None`] when it is absent or not for this archive.
    fn read_index(&self) -> Result<Option<Vec<IndexEntry>>, ArchiveError> {
        let bytes = match std::fs::read(self.index_path()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(ArchiveError::Io(error)),
        };
        if bytes.len() < INDEX_HEADER_LEN || bytes[..8] != INDEX_MAGIC {
            return Ok(None);
        }
        let mut version = [0u8; 2];
        version.copy_from_slice(&bytes[8..10]);
        if u16::from_le_bytes(version) != INDEX_VERSION {
            return Ok(None);
        }
        if bytes[10..26] != *self.header.world_id.as_bytes() {
            return Ok(None);
        }
        let mut block_records = [0u8; 4];
        block_records.copy_from_slice(&bytes[26..30]);
        if u32::from_le_bytes(block_records) != BLOCK_RECORDS {
            return Ok(None);
        }
        let mut blocks = [0u8; 8];
        blocks.copy_from_slice(&bytes[30..38]);
        let blocks = u64::from_le_bytes(blocks);
        let expected = usize::try_from(blocks).unwrap_or(usize::MAX);
        if bytes.len() != INDEX_HEADER_LEN + expected * 20 {
            return Ok(None);
        }
        let mut entries = Vec::with_capacity(expected);
        for chunk in bytes[INDEX_HEADER_LEN..].chunks_exact(20) {
            entries.push(IndexEntry::decode(chunk));
        }
        // Offsets must be inside the file and strictly ascending, or the index is not one this
        // build can trust and a scan is cheaper than being wrong.
        let len = self.file.metadata()?.len();
        let mut previous: Option<u64> = None;
        for entry in &entries {
            if entry.offset < HEADER_LEN as u64 || entry.offset >= len {
                return Ok(None);
            }
            if let Some(previous) = previous
                && entry.offset <= previous
            {
                return Ok(None);
            }
            previous = Some(entry.offset);
        }
        Ok(Some(entries))
    }

    /// Rebuilds the index by one sequential scan of the archive file.
    fn rebuild_index(&self) -> Result<Vec<IndexEntry>, ArchiveError> {
        let bytes = std::fs::read(&self.path)?;
        let header = ArchiveHeader::decode(&bytes)?;
        if header.world_id != self.header.world_id {
            return Err(ArchiveError::ForeignWorld {
                found: header.world_id,
                expected: self.header.world_id,
            });
        }
        let mut entries = Vec::new();
        let mut offset = HEADER_LEN;
        let mut position: u64 = 0;
        while offset < bytes.len() {
            let (event, consumed) = ArchivedEvent::decode(&bytes[offset..])?;
            if position.is_multiple_of(u64::from(BLOCK_RECORDS)) {
                entries.push(IndexEntry {
                    first_sequence: event.sequence,
                    first_tick: event.tick,
                    offset: offset as u64,
                });
            }
            position += 1;
            offset += consumed;
        }
        if position != header.records {
            return Err(ArchiveError::ShortFile {
                detail: "the header counts more records than the file holds",
            });
        }
        Ok(entries)
    }

    /// Writes the sidecar index atomically (temporary file, then rename).
    fn write_index(&self, entries: &[IndexEntry]) -> Result<(), ArchiveError> {
        let path = self.index_path();
        let mut bytes = Vec::with_capacity(INDEX_HEADER_LEN + entries.len() * 20);
        bytes.extend_from_slice(&INDEX_MAGIC);
        bytes.extend_from_slice(&INDEX_VERSION.to_le_bytes());
        bytes.extend_from_slice(self.header.world_id.as_bytes());
        bytes.extend_from_slice(&BLOCK_RECORDS.to_le_bytes());
        bytes.extend_from_slice(&(entries.len() as u64).to_le_bytes());
        for entry in entries {
            bytes.extend_from_slice(&entry.encode());
        }
        let temporary = path.with_extension("idx.tmp");
        std::fs::write(&temporary, &bytes)?;
        std::fs::rename(&temporary, &path)?;
        Ok(())
    }
}

/// Verifies an archive's records against what the state claims about them.
///
/// Recomputes the chain from `EMPTY_DIGEST` over every record, and requires that the result is
/// `digest_in_state` and that `through_in_state` is the last record's sequence. Both checks are
/// mandatory and there is no "skip" path: an archive that cannot be verified is a world that
/// cannot be replayed, and reporting that is the point.
///
/// # Errors
///
/// [`ArchiveError::DigestMismatch`] when the chain differs (a flipped byte, a dropped or reordered
/// record, a truncated file), and [`ArchiveError::ThroughMismatch`] when the watermark does not
/// name the last archived sequence.
pub fn verify(
    digest_in_state: [u8; 32],
    through_in_state: u32,
    events: &[ArchivedEvent],
) -> Result<(), ArchiveError> {
    let mut digest = EMPTY_DIGEST;
    for event in events {
        digest = chain_step(&digest, &event.encode());
    }
    if digest != digest_in_state {
        return Err(ArchiveError::DigestMismatch {
            expected: hex(&digest_in_state),
            found: hex(&digest),
        });
    }
    if let Some(last) = events.last()
        && last.sequence != through_in_state
    {
        return Err(ArchiveError::ThroughMismatch {
            expected: through_in_state,
            found: last.sequence,
        });
    }
    Ok(())
}

/// Reads the archive at `path` for `world_id` and verifies it against what the state claims.
///
/// This is the whole replay-side check in one call: open without creating, read every record,
/// [`verify`] the chain and the watermark. A missing file is an [`ArchiveError::Io`] with
/// [`std::io::ErrorKind::NotFound`], never an empty archive.
///
/// # Errors
///
/// Everything [`ArchiveFile::open`], [`ArchiveFile::read_all`] and [`verify`] can report.
pub fn load_verified(
    path: &Path,
    world_id: WorldId,
    digest_in_state: [u8; 32],
    through_in_state: u32,
) -> Result<Vec<ArchivedEvent>, ArchiveError> {
    let archive = ArchiveFile::open(path, world_id)?;
    let events = archive.read_all()?;
    verify(digest_in_state, through_in_state, &events)?;
    Ok(events)
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        text.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn world(byte: u8) -> WorldId {
        WorldId::from_bytes([byte; 16])
    }

    fn scratch(name: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "world-store-archive-{}-{unique}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        dir.join(ARCHIVE_FILE)
    }

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("a valid entity id")
    }

    fn identity() -> ArchivedIdentity {
        ArchivedIdentity {
            actor: EventActor::Entity(entity(EntityKind::Being, 4)),
            subject: entity(EntityKind::Being, 9),
            place: Some(entity(EntityKind::Location, 2)),
            caused_by: None,
        }
    }

    fn event(sequence: u32, tick: u64, payload: &[u8]) -> ArchivedEvent {
        ArchivedEvent {
            sequence,
            kind: "being.contact".to_owned(),
            payload: payload.to_vec(),
            tick,
            identity: identity(),
        }
    }

    #[test]
    fn records_round_trip_including_empty_and_large_payloads() {
        let path = scratch("round-trip");
        let id = world(7);
        let mut archive = ArchiveFile::open_or_create(&path, id).expect("create the archive");
        assert_eq!(archive.header().records, 0);
        let large = vec![0xA5u8; 64 * 1024];
        let batch = vec![event(0, 0, &[]), event(1, 3, b"small"), event(2, 9, &large)];
        let digest = archive.append(&batch).expect("append");
        assert_eq!(archive.header().records, 3);
        assert_eq!(archive.header().through, 2);
        assert_eq!(archive.header().digest, digest);

        let read = archive.read_all().expect("read back");
        assert_eq!(read, batch);
        assert_eq!(read[0].payload.len(), 0);
        assert_eq!(read[2].payload.len(), large.len());
        verify(digest, 2, &read).expect("the chain verifies");

        // Reopening continues the same file rather than starting a new one.
        let mut reopened = ArchiveFile::open_or_create(&path, id).expect("reopen");
        assert_eq!(reopened.header().records, 3);
        let next = reopened.append(&[event(3, 12, b"more")]).expect("append");
        assert_eq!(reopened.header().records, 4);
        verify(next, 3, &reopened.read_all().expect("read")).expect("the longer chain verifies");
    }

    #[test]
    fn every_actor_and_place_shape_survives_a_round_trip() {
        let path = scratch("identity");
        let mut archive = ArchiveFile::open_or_create(&path, world(11)).expect("create");
        // R5a：三种因果边各自也过一遍 round-trip，包括「记过但指向 command」那一种——
        // 它在世界里的解析是断的（没有 command 输入日志），但归档这一层必须原样存回来。
        let shapes = [
            ArchivedIdentity {
                actor: EventActor::User,
                subject: entity(EntityKind::Settlement, 1),
                place: None,
                caused_by: None,
            },
            ArchivedIdentity {
                actor: EventActor::System(SystemId::new(7)),
                subject: entity(EntityKind::Faction, 3),
                place: Some(entity(EntityKind::Region, 5)),
                caused_by: Some(CausedBy::Event(
                    EventId::new("evt_12").expect("a legal event id"),
                )),
            },
            ArchivedIdentity {
                actor: EventActor::Entity(entity(EntityKind::Being, 123)),
                subject: entity(EntityKind::Being, 123),
                place: Some(entity(EntityKind::Location, 77)),
                caused_by: Some(CausedBy::Command(
                    CommandId::new("cmd-0007").expect("a legal command id"),
                )),
            },
            ArchivedIdentity {
                actor: EventActor::System(SystemId::new(3)),
                subject: entity(EntityKind::Location, 2),
                place: None,
                caused_by: Some(CausedBy::Proposal(
                    ProposalId::new("prop-0003").expect("a legal proposal id"),
                )),
            },
        ];
        let batch: Vec<ArchivedEvent> = shapes
            .into_iter()
            .enumerate()
            .map(|(index, identity)| ArchivedEvent {
                sequence: index as u32,
                kind: "being.contact".to_owned(),
                payload: vec![index as u8],
                tick: index as u64 * 10,
                identity,
            })
            .collect();
        archive.append(&batch).expect("append every shape");

        let read = archive.read_all().expect("read back");
        assert_eq!(
            read, batch,
            "actor, subject and place must come back verbatim"
        );
        assert_eq!(read[0].identity.place, None, "user event with no place");
        assert_eq!(read[1].identity.actor, EventActor::System(SystemId::new(7)));
        assert_eq!(read[2].identity.subject, entity(EntityKind::Being, 123));
    }

    /// R5a：`1` 与 `2` 都是旧布局，**都在容器头部就被拒**，错误变体是
    /// `ArchiveError::UnsupportedFormat`，且报告里写着「支持 3」。
    ///
    /// 为什么要逐版本钉而只钉「某个数」：`2` 是刚被取代的那一版，最容易被「兼容一下旧存档」
    /// 的念头加回来。加回来会让 v3 记录的最后 1 个字节（因果边 tag）被当成下一条记录的开头，
    /// 于是每条记录的字段全部错位——**错位，而不是失败**，正是这份档案最不能承受的读法。
    #[test]
    fn old_format_versions_are_refused_rather_than_guessed() {
        for stale in [1u16, 2] {
            let path = scratch(&format!("format-{stale}"));
            let id = world(2);
            // 同 magic、旧 format、claim 一条记录：这正是旧构建留下的头部形状。
            let mut header = [0u8; HEADER_LEN];
            header[..8].copy_from_slice(&MAGIC);
            header[8..10].copy_from_slice(&stale.to_le_bytes());
            header[10..26].copy_from_slice(id.as_bytes());
            header[30..38].copy_from_slice(&1u64.to_le_bytes());
            std::fs::write(&path, header).expect("write a stale header");

            let error = ArchiveFile::open(&path, id).expect_err("a stale format must be refused");
            assert!(
                matches!(
                    error,
                    ArchiveError::UnsupportedFormat {
                        found,
                        supported: FORMAT_VERSION
                    } if found == stale
                ),
                "format {stale}: {error}"
            );
        }
        assert_eq!(FORMAT_VERSION, 3, "本批支持的归档布局是 v3");
    }

    /// R5a：v3 round-trip 之后，因果边必须原样回来（包括 None 与三种变体）。
    #[test]
    fn caused_by_survives_the_v3_round_trip() {
        let path = scratch("caused-by");
        let mut archive = ArchiveFile::open_or_create(&path, world(21)).expect("create");
        let batch = vec![
            ArchivedEvent {
                sequence: 0,
                kind: "being.born".to_owned(),
                payload: Vec::new(),
                tick: 1,
                identity: ArchivedIdentity {
                    actor: EventActor::System(SystemId::new(11)),
                    subject: entity(EntityKind::Location, 1),
                    place: Some(entity(EntityKind::Location, 1)),
                    caused_by: None,
                },
            },
            ArchivedEvent {
                sequence: 1,
                kind: "being.died".to_owned(),
                payload: Vec::new(),
                tick: 2,
                identity: ArchivedIdentity {
                    actor: EventActor::System(SystemId::new(2)),
                    subject: entity(EntityKind::Being, 5),
                    place: Some(entity(EntityKind::Location, 1)),
                    caused_by: Some(CausedBy::Event(
                        EventId::new("evt_0").expect("a legal event id"),
                    )),
                },
            },
        ];
        archive.append(&batch).expect("append");
        let read = archive.read_all().expect("read back");
        assert_eq!(read, batch);
        assert_eq!(read[0].identity.caused_by, None);
        assert_eq!(
            read[1].identity.caused_by,
            Some(CausedBy::Event(EventId::new("evt_0").expect("id")))
        );
    }

    #[test]
    fn page_before_walks_backwards_across_blocks_and_then_stops() {
        let path = scratch("paging");
        let mut archive = ArchiveFile::open_or_create(&path, world(13)).expect("create");
        // Three blocks' worth, plus a partial fourth: enough that a page must cross a boundary.
        let total = BLOCK_RECORDS * 3 + 5;
        let batch: Vec<ArchivedEvent> = (0..total)
            .map(|index| event(index, u64::from(index) / 4, &[]))
            .collect();
        archive.append(&batch).expect("append four blocks");

        // The newest page, in descending (tick, sequence) order like the live feed.
        let first = archive.page_before(None, 7).expect("newest page");
        assert_eq!(first.len(), 7);
        let keys: Vec<(u64, u32)> = first.iter().map(|e| (e.tick, e.sequence)).collect();
        let mut expected: Vec<(u64, u32)> = batch
            .iter()
            .map(|e| (e.tick, e.sequence))
            .rev()
            .take(7)
            .collect();
        assert_eq!(keys, expected);

        // Walking backwards one page at a time reproduces the whole archive, newest first.
        let mut seen = Vec::new();
        let mut cursor: Option<(u64, u32)> = None;
        loop {
            let page = archive.page_before(cursor, 100).expect("page");
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|e| (e.tick, e.sequence));
            seen.extend(page);
        }
        expected = batch.iter().map(|e| (e.tick, e.sequence)).rev().collect();
        assert_eq!(
            seen.iter()
                .map(|e| (e.tick, e.sequence))
                .collect::<Vec<_>>(),
            expected,
            "paging must return every record exactly once, newest first"
        );

        // An exhausted archive answers with an empty page rather than an error.
        assert!(
            archive
                .page_before(Some((0, 0)), 10)
                .expect("past the end")
                .is_empty()
        );
    }

    #[test]
    fn a_missing_or_corrupt_index_is_rebuilt_from_the_archive() {
        let path = scratch("index-rebuild");
        let mut archive = ArchiveFile::open_or_create(&path, world(17)).expect("create");
        let total = BLOCK_RECORDS * 2 + 3;
        let batch: Vec<ArchivedEvent> = (0..total)
            .map(|index| event(index, u64::from(index), &[]))
            .collect();
        archive.append(&batch).expect("append");
        let index_path = archive.index_path();
        let fresh = archive
            .page_before(None, 5)
            .expect("first page builds the index");
        assert!(index_path.exists(), "the first page writes the sidecar");

        // Deleting the sidecar costs one scan, not correctness.
        std::fs::remove_file(&index_path).expect("delete the index");
        let mut reopened = ArchiveFile::open(&path, world(17)).expect("reopen");
        assert_eq!(reopened.page_before(None, 5).expect("rebuilt page"), fresh);
        assert!(index_path.exists(), "the rebuild is written back");

        // A truncated (or otherwise unusable) sidecar is ignored and rebuilt too.
        std::fs::write(&index_path, b"WCARCHIX\x01\x00").expect("truncate the index");
        let mut reopened = ArchiveFile::open(&path, world(17)).expect("reopen");
        assert_eq!(reopened.page_before(None, 5).expect("rebuilt page"), fresh);
    }

    #[test]
    fn one_flipped_payload_byte_changes_the_chain() {
        let events = vec![event(0, 1, b"payload-one"), event(1, 2, b"payload-two")];
        let mut digest = EMPTY_DIGEST;
        for record in &events {
            digest = chain_step(&digest, &record.encode());
        }
        verify(digest, 1, &events).expect("the untampered chain verifies");

        let mut flipped = events.clone();
        flipped[1].payload[3] ^= 0x01;
        let error = verify(digest, 1, &flipped).expect_err("a flipped byte must not verify");
        assert!(
            matches!(error, ArchiveError::DigestMismatch { .. }),
            "expected a digest mismatch, got {error}"
        );

        // The same holds for a record that is dropped rather than altered.
        let error = verify(digest, 1, &events[..1]).expect_err("a dropped record must not verify");
        assert!(matches!(error, ArchiveError::DigestMismatch { .. }));
    }

    #[test]
    fn verify_rejects_a_truncated_file() {
        let path = scratch("truncated");
        let id = world(3);
        let mut archive = ArchiveFile::open_or_create(&path, id).expect("create");
        let batch = vec![
            event(0, 0, b"first"),
            event(1, 1, b"second"),
            event(2, 2, b"third"),
        ];
        let digest = archive.append(&batch).expect("append");
        drop(archive);
        let whole = std::fs::read(&path).expect("read the whole file");
        let _ = std::fs::remove_file(path.with_file_name(INDEX_FILE));

        // Cut in the middle of a record: the tail cannot be decoded at all.
        let mut cut_in_record = whole.clone();
        cut_in_record.truncate(HEADER_LEN + 9);
        std::fs::write(&path, &cut_in_record).expect("truncate");
        let error = ArchiveFile::open_or_create(&path, id)
            .expect("the header is intact")
            .read_all()
            .expect_err("a half record must not decode");
        assert!(matches!(error, ArchiveError::ShortFile { .. }), "{error}");

        // Cut exactly between two records: every remaining byte decodes, so only the chain and
        // the header's record count can notice — and they do.
        let first_only = HEADER_LEN + batch[0].encode().len();
        std::fs::write(&path, &whole[..first_only]).expect("truncate on a boundary");
        let reopened = ArchiveFile::open_or_create(&path, id).expect("the header is intact");
        let error = reopened
            .read_all()
            .expect_err("the header counts a record the file no longer holds");
        assert!(matches!(error, ArchiveError::ShortFile { .. }), "{error}");

        // Rewriting a header that agrees with the truncated body still cannot pass `verify`,
        // because the chain is recomputed from the records the state claims.
        verify(digest, 2, &batch[..1]).expect_err("the state claims three records, one is gone");
    }

    #[test]
    fn verify_rejects_a_foreign_world() {
        let path = scratch("foreign");
        let mut archive = ArchiveFile::open_or_create(&path, world(1)).expect("create");
        archive.append(&[event(0, 0, b"mine")]).expect("append");

        let error = ArchiveFile::open_or_create(&path, world(2))
            .expect_err("a foreign world must be refused, not replaced");
        assert!(
            matches!(
                error,
                ArchiveError::ForeignWorld { found, expected }
                    if found == world(1) && expected == world(2)
            ),
            "{error}"
        );
    }

    #[test]
    fn append_rejects_a_sequence_that_does_not_continue_the_file() {
        let path = scratch("out-of-order");
        let mut archive = ArchiveFile::open_or_create(&path, world(9)).expect("create");
        archive
            .append(&[event(5, 0, b"a"), event(6, 1, b"b")])
            .expect("an ascending batch");

        // A gap is *not* a failure: the derived kinds are dropped rather than archived, so the
        // archived sequences are a sparse subsequence of the history.
        archive
            .append(&[event(8, 2, b"hole")])
            .expect("a gap after sequence 6 is normal");

        // Saying the same sequence twice is: the archive would hold two different records under
        // one sequence and "the archived prefix" would stop being a prefix.
        let error = archive
            .append(&[event(8, 3, b"again")])
            .expect_err("a repeated sequence must be refused");
        assert!(
            matches!(
                error,
                ArchiveError::OutOfOrder {
                    found: 8,
                    expected: 9
                }
            ),
            "{error}"
        );

        // Going backwards is refused too, whatever the batch's own ordering.
        let error = archive
            .append(&[event(7, 3, b"x"), event(9, 4, b"y")])
            .expect_err("a sequence below the watermark must be refused");
        assert!(
            matches!(error, ArchiveError::OutOfOrder { found: 7, .. }),
            "{error}"
        );

        // A batch that is not ascending internally is refused as a whole.
        let error = archive
            .append(&[event(10, 5, b"x"), event(9, 6, b"y")])
            .expect_err("a batch that goes backwards must be refused");
        assert!(
            matches!(error, ArchiveError::OutOfOrder { found: 9, .. }),
            "{error}"
        );

        // A refused append leaves the file exactly as it was.
        assert_eq!(archive.header().records, 3);
        assert_eq!(archive.header().through, 8);
        let read = archive.read_all().expect("read");
        assert_eq!(read.len(), 3, "the refused batches wrote nothing");
    }

    #[test]
    fn open_never_creates_the_file_it_reads() {
        let path = scratch("open-missing");
        let error = ArchiveFile::open(&path, world(4)).expect_err("a missing archive is an error");
        assert!(
            matches!(error, ArchiveError::Io(ref io) if io.kind() == std::io::ErrorKind::NotFound),
            "{error}"
        );
        assert!(
            !path.exists(),
            "reading must not create the file it is verifying"
        );
    }

    #[test]
    fn load_verified_checks_the_file_against_the_state() {
        let path = scratch("load-verified");
        let id = world(5);
        let mut archive = ArchiveFile::open_or_create(&path, id).expect("create");
        let batch = vec![event(0, 0, b"zero"), event(1, 1, b"one")];
        let digest = archive.append(&batch).expect("append");

        let read = load_verified(&path, id, digest, 1).expect("the archive verifies");
        assert_eq!(read, batch);

        // A watermark that does not name the last record is refused.
        let error = load_verified(&path, id, digest, 0).expect_err("a stale watermark must fail");
        assert!(
            matches!(error, ArchiveError::ThroughMismatch { .. }),
            "{error}"
        );

        // So is a digest the file does not produce.
        let error = load_verified(&path, id, [0xAB; 32], 1).expect_err("a wrong digest must fail");
        assert!(
            matches!(error, ArchiveError::DigestMismatch { .. }),
            "{error}"
        );

        // And a file that vanished is a missing archive, not an empty one.
        std::fs::remove_file(&path).expect("remove the archive");
        let error = load_verified(&path, id, digest, 1).expect_err("a missing archive must fail");
        assert!(
            matches!(error, ArchiveError::Io(ref io) if io.kind() == std::io::ErrorKind::NotFound),
            "{error}"
        );
        assert!(
            !path.exists(),
            "load_verified must not recreate the archive"
        );
    }
}
