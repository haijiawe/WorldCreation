//! 叙事档案：最古老且持久的事件被移出实时日志，但从不丢失。
//!
//! # 为什么需要档案（OPEN-25）
//!
//! 叙事日志只追加，且在本模块出现之前，其持久类别没有上限：一次实测运行
//! 在 10,000 tick / 200 个 being 下保留了 6,139 条持久事件，数量还随时钟
//! 增长。丢弃这些事件会删掉世界仍可被追问的历史；而
//! 定义一个丢弃上限，又意味着发明一条没人测量过的策略。因此定下的策略
//! 不是「少保留」，而是「把同样的事件存到更便宜的地方」：最古老的持久
//! 前缀搬进本文件，状态记录它推进到哪（内核 `Narrative` 中的
//! `ArchivedThrough`），回放则校验该文件而不是跳过它。
//!
//! # 读回归档（JOB-0090）
//!
//! 在 JOB-0090 之前，档案只能整体读取（`ArchiveFile::read_all`），实际等同于只写：
//! 投影的 `event_feed` 到第一条仍在内存中的事件就停下，于是世界最古老的历史即使存在磁盘上也访问不到。改了两处：
//!
//!
//! * 记录现在携带身份三元组（actor、subject、place），所以归档事件可以像实时事件一样
//!   渲染成一行（此前这样一行会丢掉谁对谁做了什么）；
//! * 块索引（`narrative-archive.idx`，每 256 条记录 20 字节）记录每个块
//!   从哪里开始，于是 `ArchiveFile::page_before` 只读取一页真正可能命中的块。
//!
//! 索引是派生数据，绝不是第二个事实源：它缺失、过期或
//! 与档案头不一致时，就靠对文件的一次扫描重建，而每次读取仍
//! 走档案自身的字节。删除 `.idx` 文件只付出一次扫描，绝不影响正确性。
//!
//! # 文件布局（固定、小端、带长度前缀）
//!
//! ```text
//!     header（70 字节，每次追加后原地重写）
//!       magic         8   b"WCARCH01"
//!       format        u16 2
//!       world_id     16   本档案所属世界的原始字节
//!       through       u32  最后一条已归档事件的 sequence（仅当 records > 0 时有意义）
//!       records       u64  已归档记录数（0 = 尚未归档任何内容）
//!       digest       32   按文件顺序覆盖每条记录的 blake3 链
//!     record（重复，按 (tick, sequence) 升序）
//!       sequence      u32
//!       tick          u64
//!       kind_len      u32  后跟 kind_len 字节的 UTF-8 kind
//!       actor_tag     u8   0 = user，1 = system，2 = entity
//!       actor_value       系统为 u16，实体为 u128（16 字节小端），用户无
//!       subject       16   原始 `EntityId::raw()`，小端
//!       place_flag    u8   0 = 事件不含地点，1 = 接下来 16 字节是地点 id
//!       place         16   仅当 place_flag 为 1
//!       payload_len   u32  后跟 payload_len 个原始字节
//! ```
//!
//! 索引文件（`narrative-archive.idx`，位于档案旁边）：
//!
//! ```text
//!     header（38 字节）
//!       magic         8   b"WCARCHIX"
//!       version       u16 1
//!       world_id     16
//!       block_records u32 256
//!       blocks        u64 后续条目数
//!     entry（重复，每块一条，升序）
//!       first_sequence u32 块内第一条记录的 sequence
//!       first_tick     u64 块内第一条记录的 tick
//!       offset         u64 块内第一条记录在档案中的字节偏移
//! ```
//!
//! 用二进制而非 JSON，理由有三，且都可验证：本 crate 没有
//! `serde_json` 依赖；规范的字节布局没有空白可以争；而且链恰好是对
//! 磁盘上那批字节计算的——「文件是否被改过」这个问题，由对写下去的那批
//! 字节做摘要来回答。
//!
//! 头部刻意定为定长：追加一批就是把记录写到末尾，
//! 再覆写开头 `HEADER_LEN` 个字节。不需要重写整个文件，所以
//! 一次追加的代价是这批的大小，而不是整份档案的大小。
//!
//! # 格式版本 2，以及为什么拒绝版本 1 而不是猜测
//!
//! 版本 1 的记录不带身份，所以归档的一行只能说「在 tick T 发生了 kind X 的
//! 某事」。版本 2 存三元组。没有迁移：版本 1 的文件就是
//! `ArchiveError::UnsupportedFormat`。这与保存索引对快照布局的规则一致——
//! 布局改变即版本改变，旧字节一律拒绝、绝不重新解释——而
//! 仓库里也没有面向用户的版本 1 档案：磁盘上仅有的都是 `.tmp/` 下的开发
//! 产物，按需重新生成。为旧记录猜一个身份
//! （actor「unknown」、place 无）会把一句永久的谎话写进世界的历史，而这正是
//! 档案绝不能做的一件事。
//!
//! # 哈希链
//!
//! 每条记录都并入一条滚动链：`digest[i] = blake3(digest[i-1] || record[i])`，
//! 从 32 个零字节开始（`chain_step`）。状态持有最终值，因此它对归档的每个字节
//! 做出承诺：任何一个翻转的字节、丢弃的记录、重排或截断，都会改变
//! 状态所声称的值，`verify` 便会拒绝它。这与保存索引的
//! 内容寻址是同一种形状，只是用在增长的文件上，而非固定快照。
//!
//! # 本模块不做什么
//!
//! 它不决定*归档什么*（那由 `world_sim::retention::plan_archive` 负责），也不改动状态。
//! 它是字节的拥有者：编码、追加、读回、分页、校验。调用方先写文件，
//! 然后才把水位提交进状态；因为一个声称了文件并不包含的摘要的状态，
//! 就是一段历史无法回放的世界——而这个模块存在的意义，
//! 正是让这种失败模式不可能被意外触及。

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use world_domain::{
    CausedBy, CommandId, EntityId, EventActor, EventId, ProposalId, SystemId, WorldId,
};

/// 一个世界目录里档案文件的文件名。
///
/// 这是整个工作区里唯一写下这个文件名的地方；调用方改用
/// `crate::WorldPaths::archive`。至于为什么第二处字面量正是边界检查器要
/// 找的缺陷，见本 crate 的布局模块。
pub const ARCHIVE_FILE: &str = "narrative-archive.bin";

/// 档案旁边块索引的文件名。
///
/// 与 `ARCHIVE_FILE` 一样，这个字面量只在这里出现；调用方改用 `crate::WorldPaths::archive_index`。
pub const INDEX_FILE: &str = "narrative-archive.idx";

/// 文件头部的魔数字节。
pub const MAGIC: [u8; 8] = *b"WCARCH01";

/// 头部与记录布局的格式版本。
///
/// 版本 2（JOB-0090）给每条记录加上了身份三元组（actor / subject / place）。
/// Version 3（R5a）又给每条记录加上了 `caused_by`：一段历史如果丢掉了因果边，
/// `worldctl explain` 追到归档就只能说「不知道谁引起的」，而真相是它记过。
/// 两个旧版本一律 `ArchiveError::UnsupportedFormat`，不迁移——理由与模块文档里写的一样：
/// 猜一个身份或一条因果边，等于把永久的谎话写进世界的历史。
pub const FORMAT_VERSION: u16 = 3;

/// 固定头部的字节大小：magic 8 + format 2 + world 16 + through 4 + records 8 +
/// digest 32。
pub const HEADER_LEN: usize = 8 + 2 + 16 + 4 + 8 + 32;

/// 空档案起始的全零链值。
pub const EMPTY_DIGEST: [u8; 32] = [0u8; 32];

/// 单个档案文件允许持有的记录上限（R30）。
///
/// 这不是一个物理格式常量，而是一条**读取护栏**：`Narrative` 的折叠读取者需要
/// 全历史，所以加载时会把整个档案读进内存。没有上限时，一个被写坏或被人为放大的
/// 头部（`records` 是 u64）可以让一次打开就吃掉整台机器的内存，而不是给出一句
/// 「这个档案太大了」。
///
/// 数值由实测决定：28 人十年世界是 100,835 条 / 9.13 MB（约 90 字节/条），所以
/// 100 万条约 90 MB，是 28 人世界约 100 年的量；1000 人 1,000 tick 实测 801 条
/// （约 126 字节/条），按年换算约 10 年 7 万条，同样远低于上限。超过它就应该走
/// 分层归档（OPEN-47），而不是继续全量加载。上限只拒绝**读取**，不改变写入格式，
/// 也不进快照。
pub const MAX_ARCHIVE_RECORDS: u64 = 1_000_000;

/// 块索引头部的魔数字节。
pub const INDEX_MAGIC: [u8; 8] = *b"WCARCHIX";

/// 块索引布局的版本。
pub const INDEX_VERSION: u16 = 1;

/// 索引固定头部的大小：magic 8 + version 2 + world 16 + block_records 4 + blocks 8。
pub const INDEX_HEADER_LEN: usize = 8 + 2 + 16 + 4 + 8;

/// 每个索引块的记录数。`event_feed` 的一页（至多 500 行）至多触及三个
/// 块，所以这相当于用每 256 条记录 20 字节的条目，换取「读几 KB，而不是整份文件」。
pub const BLOCK_RECORDS: u32 = 256;

/// 用户发起事件的 actor tag 字节。
const ACTOR_USER: u8 = 0;
/// 系统发起事件的 actor tag 字节（后跟一个小端 `u16`）。
const ACTOR_SYSTEM: u8 = 1;
/// 实体发起事件的 actor tag 字节（后跟原始 `u128`）。
const ACTOR_ENTITY: u8 = 2;
/// 事件不含地点时的 place flag 字节。
const PLACE_NONE: u8 = 0;
/// 事件含地点时的 place flag 字节（后跟原始 `u128`）。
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

/// 一条已归档的叙事事件。
///
/// 这是 `world_domain::EventEnvelope` 的磁盘形态：档案要能在不依赖内核的情况下
/// 校验并读取这些字段。事件 id 可由 sequence 推导
/// （`evt_<sequence>`），因此不存储。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedEvent {
    /// 事件在世界日志中的 sequence 号。
    pub sequence: u32,
    /// 事件 kind，例如 `being.contact`。
    pub kind: String,
    /// 不透明的 payload 字节，与信封持有它们时完全一致。
    pub payload: Vec<u8>,
    /// 事件归档时的 tick。
    pub tick: u64,
    /// 谁的动作、事件关于什么、发生在哪里。
    pub identity: ArchivedIdentity,
}

/// 已归档事件的身份三元组。
///
/// 没有它，归档的一行只能说「tick T 的 kind X」：投影渲染的是
/// 「actor 的 kind」加上地点名，所以丢掉这些字段会让最古老的历史
/// 无法渲染，从而（对 feed 而言）无法访问。正是存下它们，才让 JOB-0090 能分页
/// 读进档案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedIdentity {
    /// 事件的起因者。
    pub actor: EventActor,
    /// 事件关于的实体。
    pub subject: EntityId,
    /// 事件发生的地点，当世界知道时。
    pub place: Option<EntityId>,
    /// 事件的起因，当生产方记录了因果时（R5a）。
    ///
    /// 归档到这里的理由与身份三元组相同：一段旧历史如果丢掉了因果边，`worldctl explain`
    /// 追到归档就只会说「不知道谁引起的」，而真相是它记过、只是搬去别处时弄丢了。
    /// `None` 表示**写这条记录时就没记**（本批只补了几类事件），不是「丢了」。
    pub caused_by: Option<CausedBy>,
}

impl ArchivedEvent {
    /// 按写入文件时的样子编码这条记录。
    ///
    /// 带长度前缀、小端，顺序如模块文档所述：`sequence`、
    /// `tick`、`kind_len` + kind、actor、subject、place、`payload_len` + payload。
    /// 编码器是公开的，因为内核的归档计划会计算与本模块写入的相同的链；
    /// 两侧必须哈希完全相同的字节，因此编码器只有一个。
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

    /// 从 `bytes` 解码一条版本 2 记录，返回该记录及其消耗的字节数。
    ///
    /// # 错误
    ///
    /// 当一个前缀或主体越过 `bytes` 末尾、当
    /// kind 不是 UTF-8，或当 actor tag 或某个实体 id 不是本构建
    /// 能表示的时候，返回 `ArchiveError::ShortFile`。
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

/// 从 16 个小端字节重建一个 `EntityId`。
///
/// 领域类型会校验布局（kind 码、非零计数器）；这里失败意味着
/// 档案持有一个本构建无法命名的 id——这是错误，而不是补零的占位符。
fn decode_entity(bytes: &[u8]) -> Result<EntityId, ArchiveError> {
    let mut raw = [0u8; 16];
    raw.copy_from_slice(bytes);
    EntityId::from_raw(u128::from_le_bytes(raw)).map_err(|_| ArchiveError::ShortFile {
        detail: "record entity id is not one this build can represent",
    })
}

/// 一个极简的小端读取器，把截断报告为 `ArchiveError::ShortFile`。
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

/// 档案文件头部的固定头部。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveHeader {
    /// 本档案所属的世界。
    pub world_id: WorldId,
    /// 最后一条已归档事件的 sequence。仅当 `records > 0` 时有意义。
    pub through: u32,
    /// 文件中每条记录上的链。
    pub digest: [u8; 32],
    /// 文件持有的记录数。
    pub records: u64,
}

impl ArchiveHeader {
    /// 尚不含任何内容的文件之头部。
    #[must_use]
    pub fn empty(world_id: WorldId) -> Self {
        Self {
            world_id,
            through: 0,
            digest: EMPTY_DIGEST,
            records: 0,
        }
    }

    /// 当前记录数需要的索引块数。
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

/// 块索引的一个块：块内第一条记录的起点，以及它是什么。
///
/// 条目按升序排列，因为记录按 `(tick, sequence)` 升序追加，
/// 所以索引是一个稀疏有序数组，读取方可二分查找。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    /// 块内第一条记录的 sequence。
    pub first_sequence: u32,
    /// 块内第一条记录的 tick。
    pub first_tick: u64,
    /// 块内第一条记录在档案文件中的字节偏移。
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

/// 归档链的一步：`blake3(previous || record)`。
///
/// 从 `EMPTY_DIGEST` 起，按文件顺序对每条记录折叠此操作，即可重现
/// `ArchiveHeader::digest`。这个等价关系就是全部校验：`verify` 从头重新计算它，
/// 所以一个与头部一致但与字节不一致的文件无法通过。
#[must_use]
pub fn chain_step(previous: &[u8; 32], record: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(previous);
    hasher.update(record);
    *hasher.finalize().as_bytes()
}

/// 档案为何无法打开、读取、追加或校验。
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// 文件无法读取或写入。
    #[error("archive i/o failed: {0}")]
    Io(#[from] std::io::Error),
    /// 文件在头部或某条记录中途结束。
    #[error("archive is truncated: {detail}")]
    ShortFile {
        /// 文件的哪一部分过短。
        detail: &'static str,
    },
    /// 文件不以 `MAGIC` 开头。
    #[error("archive does not begin with the expected magic")]
    BadMagic,
    /// 文件的格式版本不是本构建所写入的版本。
    #[error(
        "archive format version {found} is not supported; this build reads and writes {supported}"
    )]
    UnsupportedFormat {
        /// 文件头部中发现的版本。
        found: u16,
        /// 本构建理解的版本。
        supported: u16,
    },
    /// 文件属于另一个世界。
    #[error("archive belongs to world {found}, not {expected}")]
    ForeignWorld {
        /// 文件为其写入的世界。
        found: WorldId,
        /// 调用方请求的世界。
        expected: WorldId,
    },
    /// 追加的批次没有延续文件的 sequence 顺序。
    #[error("archive sequence {found} does not continue from {expected}")]
    OutOfOrder {
        /// 批次试图追加的 sequence。
        found: u32,
        /// 文件要求的下一个 sequence。
        expected: u32,
    },
    /// 从记录重算出的链与状态的摘要不一致。
    #[error("archive digest mismatch: the state claims {expected}, the file chains to {found}")]
    DigestMismatch {
        /// 状态携带的摘要。
        expected: String,
        /// 从记录重算出的摘要。
        found: String,
    },
    /// 状态的水位不是最后一条已归档的 sequence。
    #[error(
        "archive watermark mismatch: the state claims through {expected}, the file ends at {found}"
    )]
    ThroughMismatch {
        /// 状态携带的水位。
        expected: u32,
        /// 文件中实际的最后一条 sequence。
        found: u32,
    },
    /// 档案记录数超过读取方允许的上限。
    ///
    /// 这条错误只由 [`ArchiveFile::read_all_limited`] 产生：它先看头部计数，
    /// 在分配整份记录之前就拒绝，所以超限档案不会把机器拖进 OOM。
    #[error("archive holds {found} records, more than the {limit} this reader accepts")]
    TooManyRecords {
        /// 头部声明的记录数。
        found: u64,
        /// 读取方允许的上限。
        limit: u64,
    },
}

/// 一个已打开、定位到追加位置的档案文件。
///
/// 句柄保持打开，因为调用方在一次运行的生命周期内按批追加；
/// 每批之后头部都会被原地重写，所以文件始终是自描述的。
#[derive(Debug)]
pub struct ArchiveFile {
    path: PathBuf,
    file: File,
    header: ArchiveHeader,
    /// 块索引，首次 [`Self::page_before`] 时加载，并由 [`Self::append`] 保持同步。
    ///
    /// [`None`] 表示「尚未加载」：只追加的进程永远不为它付出代价，读取方
    /// 只在第一次分页时付出一次扫描（或一次索引读取）。
    index: Option<Vec<IndexEntry>>,
}

impl ArchiveFile {
    /// 打开 `path` 处的档案；不存在时为 `world_id` 创建它。
    ///
    /// 已存在的文件绝不被静默替换：不属于 `world_id` 的头部是 [`ArchiveError::ForeignWorld`]，
    /// 这样错误的路径会暴露为错误，而不是新建一份档案
    /// 并把旧的丢在一边成为孤儿。
    ///
    /// # 错误
    ///
    /// [`ArchiveError::Io`]：文件无法打开；[`ArchiveError::BadMagic`]：它不是
    /// 档案；[`ArchiveError::UnsupportedFormat`]：它是旧布局的
    /// 档案；[`ArchiveError::ShortFile`]：它比头部还短；
    /// [`ArchiveError::ForeignWorld`]：它属于另一个世界。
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

    /// 打开一个已存在的档案用于读取；绝不创建。
    ///
    /// 回放用这个而非 [`Self::open_or_create`]，因为回放绝不能
    /// 凭空造出它正在校验的文件：档案缺失就是带
    /// [`std::io::ErrorKind::NotFound`] 的 [`ArchiveError::Io`]，调用方据此报告「世界声称有一份
    /// 磁盘上并不存在的档案」。
    ///
    /// # 错误
    ///
    /// 文件缺失或不可读时为 [`ArchiveError::Io`]；比头部短时为
    /// [`ArchiveError::ShortFile`]；不是档案时为 [`ArchiveError::BadMagic`]；旧布局时为
    /// [`ArchiveError::UnsupportedFormat`]；属于另一个世界时为
    /// [`ArchiveError::ForeignWorld`]。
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

    /// 打开时、或最近一次追加之后的头部。
    #[must_use]
    pub fn header(&self) -> &ArchiveHeader {
        &self.header
    }

    /// 此档案打开所用的路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 此档案旁块索引的路径。
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.path.with_file_name(INDEX_FILE)
    }

    /// 追加 `events`，从头部摘要续接链，返回新的摘要。
    ///
    /// 批次必须严格升序，且每个 sequence 都必须高于文件的
    /// 水位（否则为 [`ArchiveError::OutOfOrder`]）。记录*之间*的空洞是正常且
    /// 预期的：只有持久事件进入档案，派生类别
    /// （`being.contact`、`narrative.tick_digest`）被丢弃而非归档，所以
    /// 归档的 sequence 是世界历史的一个稀疏子序列。
    ///
    /// 档案绝不能含有的，是比它已持有者更*旧*的记录，
    /// 因为那会让「已归档前缀」失去意义——每个消费者都依赖
    /// 记录是最古老的历史，且有序。
    ///
    /// 记录先写、头部后写，所以被中断的追加会留下一个
    /// 头部只描述完全落地批次的文件。返回的摘要正是调用方
    /// 必须写入状态的值。
    ///
    /// # 错误
    ///
    /// 批次未能升序越过水位时为 [`ArchiveError::OutOfOrder`]，
    /// 字节无法写入时为 [`ArchiveError::Io`]。
    pub fn append(&mut self, events: &[ArchivedEvent]) -> Result<[u8; 32], ArchiveError> {
        if events.is_empty() {
            return Ok(self.header.digest);
        }
        // 水位是最后一条已归档的 sequence；空文件接受任何值，包括
        // sequence 0（`evt_0` 是本仓库的第一条事件）。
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
        // 索引维护与读取方使用同一套记录编号：块 `b`
        // 从记录 `b * BLOCK_RECORDS` 开始，所以一个块条目恰好在批次
        // 跨过 `BLOCK_RECORDS` 的整数倍时创建。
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

        // 已加载的索引会被扩展并重写；未加载的保持缺席，好让下一个
        // 读取方从文件重建它（见 `Self::ensure_index`）。
        if let Some(index) = &mut self.index {
            index.extend(new_entries);
            let entries = index.clone();
            self.write_index(&entries)?;
        }
        Ok(digest)
    }

    /// 按文件顺序读回每一条记录。
    ///
    /// 越过文件末尾的记录是 [`ArchiveError::ShortFile`]：被截断的
    /// 档案是错误，绝不是一份更短的列表。分页读取方应改用
    /// [`Self::page_before`]：本次调用会解码整个文件。
    ///
    /// # 错误
    ///
    /// 文件无法读取时为 [`ArchiveError::Io`]，在记录中途结束时为 [`ArchiveError::ShortFile`]，
    /// 头部不是档案头部时为 [`ArchiveError::BadMagic`]。
    pub fn read_all(&self) -> Result<Vec<ArchivedEvent>, ArchiveError> {
        self.read_all_limited(MAX_ARCHIVE_RECORDS)
    }

    /// 与 [`Self::read_all`] 相同，但允许调用方收紧记录上限。
    ///
    /// 上限在读取文件内容之前用头部计数检查，所以一份被放大的头部不会先吃掉内存
    /// 再报错；`limit` 只会比 [`MAX_ARCHIVE_RECORDS`] 更严，不会更宽——传更大的值
    /// 仍按默认上限执行。
    ///
    /// # 错误
    ///
    /// 头部计数超过上限时为 [`ArchiveError::TooManyRecords`]；其余错误与
    /// [`Self::read_all`] 一致。
    pub fn read_all_limited(&self, limit: u64) -> Result<Vec<ArchivedEvent>, ArchiveError> {
        let limit = limit.min(MAX_ARCHIVE_RECORDS);
        if self.header.records > limit {
            return Err(ArchiveError::TooManyRecords {
                found: self.header.records,
                limit,
            });
        }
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

    /// 读取严格早于 `before` 的、至多 `limit` 条记录，最新的在前。
    ///
    /// `before` 是调用方已持有的 `(tick, sequence)` 键（它显示的最后一行），
    /// 或 [`None`] 表示「从最新的归档记录往回」。结果顺序与实时 feed 完全一致：
    /// 按 `(tick, sequence)` 降序，方便调用方直接拼接。
    ///
    /// 只读取一页可能来自的块：索引说明每个块的起点，
    /// 块的第一个键不早于 `before` 时整块跳过。结果偏短
    /// 意味着档案已读尽，而不是出了错。
    ///
    /// # 错误
    ///
    /// 文件无法读取时为 [`ArchiveError::Io`]，某块
    /// 无法解码时为 [`ArchiveError::ShortFile`]，磁盘文件已不再是本句柄打开的那份档案时为
    /// [`ArchiveError::ForeignWorld`] 或 [`ArchiveError::UnsupportedFormat`]。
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
        // 第一个键早于 `before` 的最后一个块；它之后的一切起点都太新。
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

    /// 读取档案的字节区间 `[start, end)`。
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

    /// 加载块索引，缺失或过期时从档案重建。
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

    /// 读取旁路索引文件，缺失或不是本档案的索引时返回 [`None`]。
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
        for chunk in bytes[INDEX_HEADER_LEN..].as_chunks::<20>().0 {
            entries.push(IndexEntry::decode(chunk));
        }
        // 偏移必须落在文件内且严格递增，否则索引不是本构建
        // 能信任的，扫描一次比出错更划算。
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

    /// 一次顺序扫描档案文件重建索引。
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

    /// 原子地写入旁路索引（先写临时文件，再重命名）。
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

/// 按状态所声称的内容校验档案的记录。
///
/// 从 `EMPTY_DIGEST` 起对每条记录重算链，并要求结果等于
/// `digest_in_state`，且 `through_in_state` 是最后一条记录的 sequence。两项检查都
/// 强制、没有「跳过」路径：无法校验的档案就是无法回放的世界，
/// 而报告这一点正是关键。
///
/// # 错误
///
/// 链不一致时为 [`ArchiveError::DigestMismatch`]（翻转的字节、丢弃或重排的
/// 记录、被截断的文件），水位没有命名最后一条已归档
/// sequence 时为 [`ArchiveError::ThroughMismatch`]。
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

/// 读取 `path` 处属于 `world_id` 的档案，并按状态所声称的内容校验它。
///
/// 这是一次调用完成整个回放侧的检查：不创建地打开、读取每条记录、
/// [`verify`] 链与水位。文件缺失是带
/// [`std::io::ErrorKind::NotFound`] 的 [`ArchiveError::Io`]，绝不是空档案。
///
/// # 错误
///
/// [`ArchiveFile::open`]、[`ArchiveFile::read_all`] 与 [`verify`] 可能报告的一切。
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
    fn a_reader_limit_refuses_an_oversized_archive_before_allocating_it() {
        let path = scratch("limit");
        let id = world(12);
        let mut archive = ArchiveFile::open_or_create(&path, id).expect("create");
        archive
            .append(&[event(0, 0, b"a"), event(1, 1, b"b"), event(2, 2, b"c")])
            .expect("append");

        let error = archive
            .read_all_limited(2)
            .expect_err("three records do not fit a two-record reader");
        match error {
            ArchiveError::TooManyRecords { found, limit } => {
                assert_eq!(found, 3, "the error reports the header count");
                assert_eq!(limit, 2, "the error reports the reader's own limit");
            }
            other => panic!("expected TooManyRecords, got {other:?}"),
        }

        // 上限只会收紧：传一个比默认更大的值仍按默认上限执行。
        let relaxed = archive
            .read_all_limited(MAX_ARCHIVE_RECORDS + 10)
            .expect("the default ceiling still accepts three records");
        assert_eq!(relaxed.len(), 3);

        // 恰好等于上限的读取不被拒绝。
        assert_eq!(
            archive.read_all_limited(3).expect("three of three").len(),
            3
        );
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

        // 重新打开会续接同一个文件，而不是新建一个。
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
        // 四个块的量，外加不完整的第四块：足够让一页必须跨过边界。
        let total = BLOCK_RECORDS * 3 + 5;
        let batch: Vec<ArchivedEvent> = (0..total)
            .map(|index| event(index, u64::from(index) / 4, &[]))
            .collect();
        archive.append(&batch).expect("append four blocks");

        // 最新的一页，按 (tick, sequence) 降序，与实时 feed 一致。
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

        // 一页页往回走能重现整份档案，最新的在前。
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

        // 已读尽的档案返回空页，而不是报错。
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

        // 删除旁路索引只付出一次扫描，不影响正确性。
        std::fs::remove_file(&index_path).expect("delete the index");
        let mut reopened = ArchiveFile::open(&path, world(17)).expect("reopen");
        assert_eq!(reopened.page_before(None, 5).expect("rebuilt page"), fresh);
        assert!(index_path.exists(), "the rebuild is written back");

        // 被截断（或其它不可用）的旁路索引会被忽略并重建。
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

        // 对一条被丢弃而非改动的记录，结论同样成立。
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

        // 在记录中途截断：尾部根本无法解码。
        let mut cut_in_record = whole.clone();
        cut_in_record.truncate(HEADER_LEN + 9);
        std::fs::write(&path, &cut_in_record).expect("truncate");
        let error = ArchiveFile::open_or_create(&path, id)
            .expect("the header is intact")
            .read_all()
            .expect_err("a half record must not decode");
        assert!(matches!(error, ArchiveError::ShortFile { .. }), "{error}");

        // 恰好在两条记录之间截断：剩下的每个字节都能解码，所以只有链与
        // 头部的记录数能察觉——而它们确实察觉了。
        let first_only = HEADER_LEN + batch[0].encode().len();
        std::fs::write(&path, &whole[..first_only]).expect("truncate on a boundary");
        let reopened = ArchiveFile::open_or_create(&path, id).expect("the header is intact");
        let error = reopened
            .read_all()
            .expect_err("the header counts a record the file no longer holds");
        assert!(matches!(error, ArchiveError::ShortFile { .. }), "{error}");

        // 重写一个与截断正文一致的头部仍然无法通过 `verify`，
        // 因为链是从状态所声称的记录重新计算的。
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

        // 空洞*不是*失败：派生类别被丢弃而非归档，所以
        // 归档的 sequence 是历史的稀疏子序列。
        archive
            .append(&[event(8, 2, b"hole")])
            .expect("a gap after sequence 6 is normal");

        // 同一 sequence 说两次则是：档案会在一个 sequence 下持有两条不同记录，
        // 而「已归档前缀」将不再是一个前缀。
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

        // 往回走也会被拒绝，无论批次自身的顺序如何。
        let error = archive
            .append(&[event(7, 3, b"x"), event(9, 4, b"y")])
            .expect_err("a sequence below the watermark must be refused");
        assert!(
            matches!(error, ArchiveError::OutOfOrder { found: 7, .. }),
            "{error}"
        );

        // 内部不升序的批次会被整批拒绝。
        let error = archive
            .append(&[event(10, 5, b"x"), event(9, 6, b"y")])
            .expect_err("a batch that goes backwards must be refused");
        assert!(
            matches!(error, ArchiveError::OutOfOrder { found: 9, .. }),
            "{error}"
        );

        // 被拒绝的追加让文件保持原样。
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

        // 未命名最后一条记录的水位会被拒绝。
        let error = load_verified(&path, id, digest, 0).expect_err("a stale watermark must fail");
        assert!(
            matches!(error, ArchiveError::ThroughMismatch { .. }),
            "{error}"
        );

        // 文件不产生的摘要同样会被拒绝。
        let error = load_verified(&path, id, [0xAB; 32], 1).expect_err("a wrong digest must fail");
        assert!(
            matches!(error, ArchiveError::DigestMismatch { .. }),
            "{error}"
        );

        // 文件消失是缺失的档案，而不是空档案。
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
