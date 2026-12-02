//! 边界信封（`docs/05-domain-runtime-contracts.md` §6）。
//!
//! 有三种信封跨越适配器与模拟之间的边界：
//!
//! - [`CommandEnvelope`]：经过校验、可能改变世界状态的输入；
//! - [`ProposalEnvelope`]：由模型、确定性降级逻辑或用户产生的意图，由裁决器接受或拒绝——
//!   提案绝不是事实；
//! - [`EventEnvelope`]：已提交的世界事实。
//!
//! # 序列化规则
//!
//! 字段顺序即声明顺序，因此结构体总是编码为相同的字节。
//! 本模块中没有任何映射，所以编码不会依赖哈希遍历顺序。
//! `schema_version` 是每个信封的第一个字段，必须等于 [`SchemaVersion::CURRENT`]；
//! 未知版本一律拒绝，绝不猜测。
//!
//! 载荷是不透明的 [`Payload`] 字节块：人类可读格式编码为小写十六进制，
//! 其它格式编码为原始字节。按种类划分的载荷 schema 将在后续 job 中引入；
//! 这里保持载荷不透明，意味着内核在提交路径上永不解析 JSON（`docs/10` §2.2）。
//!
//! 信封字段是私有的：只能通过构造函数或反序列化来构建信封，两者都会校验不变量。
//! 请用访问器读取它们。

use core::fmt;

use crate::{
    CommandId, DomainError, EntityId, EventId, ProposalId, Revision, SchemaVersion, Tick, WorldId,
};

closed_enum! {
    /// 输入的来源。
    ///
    /// 这三个取值正是契约所区分的来源（`docs/05-domain-runtime-contracts.md` §6.2）。
    /// 模型提案与它的确定性降级结果绝不能混淆：降级结果不是 AI 输出，也不能被记录为 AI 输出。
    pub enum Source {
        /// 由模型通过 `model-client` 生成。
        Model = 0 => "model",
        /// 模型不可用时由确定性降级逻辑产生。
        LocalFallback = 1 => "local_fallback",
        /// 由用户直接发出。
        User = 2 => "user",
    }
}

/// 不透明的、已编码的载荷。
///
/// 词汇层不解释载荷字节，只负责携带它们。十六进制是人类可读表示，
/// 这样日志、夹具与生成的契约都易于 diff，而不会暴露一长串数字数组。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Payload(Vec<u8>);

impl Payload {
    /// 原样包装原始载荷字节。
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    /// 载荷字节。
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// 载荷的字节长度。
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// 载荷是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// 消耗载荷并返回其拥有的字节。
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// 小写十六进制表示。
    pub fn to_hex(&self) -> String {
        let mut text = String::with_capacity(self.0.len() * 2);
        for byte in &self.0 {
            text.push(crate::id::hex_digit(*byte >> 4));
            text.push(crate::id::hex_digit(*byte & 0x0f));
        }
        text
    }

    /// 解析小写或大写十六进制表示。
    ///
    /// # Errors
    ///
    /// 长度为奇数或含非十六进制字符时返回 [`DomainError::InvalidIdentifier`]。
    pub fn from_hex(text: &str) -> Result<Self, DomainError> {
        let bytes = text.as_bytes();
        if !bytes.len().is_multiple_of(2) {
            return Err(DomainError::InvalidIdentifier {
                field: "Payload",
                reason: "hexadecimal payloads have an even number of characters",
            });
        }
        let mut out = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.as_chunks::<2>().0 {
            let high = crate::id::decode_hex(pair[0]).ok_or(DomainError::InvalidIdentifier {
                field: "Payload",
                reason: "contains a non-hexadecimal character",
            })?;
            let low = crate::id::decode_hex(pair[1]).ok_or(DomainError::InvalidIdentifier {
                field: "Payload",
                reason: "contains a non-hexadecimal character",
            })?;
            out.push((high << 4) | low);
        }
        Ok(Self(out))
    }
}

impl serde::Serialize for Payload {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_hex())
        } else {
            serializer.serialize_bytes(&self.0)
        }
    }
}

impl<'de> serde::Deserialize<'de> for Payload {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PayloadVisitor;

        impl<'de> serde::de::Visitor<'de> for PayloadVisitor {
            type Value = Payload;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an opaque payload")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Payload, E> {
                Payload::from_hex(value).map_err(E::custom)
            }

            fn visit_bytes<E: serde::de::Error>(self, value: &[u8]) -> Result<Payload, E> {
                Ok(Payload(value.to_vec()))
            }

            fn visit_byte_buf<E: serde::de::Error>(self, value: Vec<u8>) -> Result<Payload, E> {
                Ok(Payload(value))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<Payload, A::Error> {
                let mut bytes = Vec::with_capacity(sequence.size_hint().unwrap_or(0));
                while let Some(byte) = sequence.next_element::<u8>()? {
                    bytes.push(byte);
                }
                Ok(Payload(bytes))
            }
        }

        if deserializer.is_human_readable() {
            deserializer.deserialize_str(PayloadVisitor)
        } else {
            deserializer.deserialize_bytes(PayloadVisitor)
        }
    }
}

/// 经过校验的种类标签，用于标识信封的载荷 schema。
///
/// 允许小写字母、数字、`.` 和 `_`；必须以字母或数字开头和结尾；
/// 不允许连续两个分隔符；最多 64 字节。名称对内核不透明，
/// 由所属 job 的种类注册表负责查找。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(transparent)]
pub struct KindId(String);

impl KindId {
    /// 可接受的最大字节长度。
    pub const MAX_LEN: usize = 64;

    /// 校验并包装一个种类标签。
    ///
    /// # Errors
    ///
    /// 标签为空、过长或包含文档规定字符集之外的字符时，返回 [`DomainError::InvalidIdentifier`]。
    pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
        let value = value.into();
        validate_kind_id(&value)?;
        Ok(Self(value))
    }

    /// 种类标签文本。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for KindId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for KindId {
    type Error = DomainError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl TryFrom<&str> for KindId {
    type Error = DomainError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl<'de> serde::Deserialize<'de> for KindId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = <String as serde::Deserialize<'de>>::deserialize(deserializer)?;
        Self::new(raw).map_err(<D::Error as serde::de::Error>::custom)
    }
}

fn validate_kind_id(value: &str) -> Result<(), DomainError> {
    fn is_alphanumeric(byte: u8) -> bool {
        byte.is_ascii_lowercase() || byte.is_ascii_digit()
    }

    fn is_separator(byte: u8) -> bool {
        byte == b'.' || byte == b'_'
    }

    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return Err(DomainError::InvalidIdentifier {
            field: "KindId",
            reason: "must not be empty",
        });
    }
    if bytes.len() > KindId::MAX_LEN {
        return Err(DomainError::InvalidIdentifier {
            field: "KindId",
            reason: "must be at most 64 bytes",
        });
    }
    if !bytes
        .iter()
        .all(|byte| is_alphanumeric(*byte) || is_separator(*byte))
    {
        return Err(DomainError::InvalidIdentifier {
            field: "KindId",
            reason: "must contain only lowercase ascii letters, digits, '.' and '_'",
        });
    }
    if !is_alphanumeric(bytes[0]) || !is_alphanumeric(bytes[bytes.len() - 1]) {
        return Err(DomainError::InvalidIdentifier {
            field: "KindId",
            reason: "must start and end with a letter or digit",
        });
    }
    if bytes
        .windows(2)
        .any(|window| is_separator(window[0]) && is_separator(window[1]))
    {
        return Err(DomainError::InvalidIdentifier {
            field: "KindId",
            reason: "must not contain consecutive separators",
        });
    }
    Ok(())
}

/// 事件在其世界与 tick 内的位置。
///
/// `(world_id, tick, sequence)` 是唯一的。每个 tick 的序号都从 0 开始。
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
pub struct EventSequence(u32);

impl EventSequence {
    /// 一个 tick 中的第一个事件序号。
    pub const FIRST: Self = Self(0);

    /// 包装一个原始序号。
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// 原始序号。
    pub const fn get(self) -> u32 {
        self.0
    }

    /// 下一个序号；在 `u32::MAX` 处为 `None`。
    pub const fn checked_next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

impl fmt::Display for EventSequence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::fmt::Display::fmt(&self.0, formatter)
    }
}

/// 内容哈希，把提案与生成它的上下文绑定起来。
///
/// 文本形式：`blake3:` 后跟 64 个小写十六进制字符。解析时接受但可省略前缀，
/// 文本形式总是带前缀输出，因此从日志中抄出的哈希也能往返解析。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContextHash([u8; 32]);

impl ContextHash {
    /// 哈希的字节长度。
    pub const BYTES: usize = 32;

    /// 文本形式的算法前缀。
    pub const PREFIX: &'static str = "blake3:";

    /// 包装原始哈希字节。
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 原始哈希字节。
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// 不含算法前缀的十六进制数字。
    pub fn to_hex(self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            text.push(crate::id::hex_digit(byte >> 4));
            text.push(crate::id::hex_digit(byte & 0x0f));
        }
        text
    }

    /// 解析哈希，可带或不带 `blake3:` 前缀。
    ///
    /// # Errors
    ///
    /// 长度错误、含非十六进制字符，或前缀声明了不同算法时，返回 [`DomainError::InvalidIdentifier`]。
    pub fn from_text(text: &str) -> Result<Self, DomainError> {
        let digits = match text.strip_prefix(Self::PREFIX) {
            Some(digits) => digits,
            None => text,
        };
        let bytes = digits.as_bytes();
        if bytes.len() != 64 {
            return Err(DomainError::InvalidIdentifier {
                field: "ContextHash",
                reason: "must contain 64 hexadecimal digits",
            });
        }
        let mut out = [0u8; 32];
        for (index, slot) in out.iter_mut().enumerate() {
            let high =
                crate::id::decode_hex(bytes[index * 2]).ok_or(DomainError::InvalidIdentifier {
                    field: "ContextHash",
                    reason: "contains a non-hexadecimal character",
                })?;
            let low = crate::id::decode_hex(bytes[index * 2 + 1]).ok_or(
                DomainError::InvalidIdentifier {
                    field: "ContextHash",
                    reason: "contains a non-hexadecimal character",
                },
            )?;
            *slot = (high << 4) | low;
        }
        Ok(Self(out))
    }
}

impl fmt::Display for ContextHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(Self::PREFIX)?;
        for byte in self.0 {
            write!(
                formatter,
                "{}{}",
                crate::id::hex_digit(byte >> 4),
                crate::id::hex_digit(byte & 0x0f)
            )?;
        }
        Ok(())
    }
}

impl serde::Serialize for ContextHash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_string())
        } else {
            <[u8; 32] as serde::Serialize>::serialize(&self.0, serializer)
        }
    }
}

impl<'de> serde::Deserialize<'de> for ContextHash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let text =
                <std::borrow::Cow<'de, str> as serde::Deserialize<'de>>::deserialize(deserializer)?;
            Self::from_text(text.as_ref()).map_err(<D::Error as serde::de::Error>::custom)
        } else {
            let bytes = <[u8; 32] as serde::Deserialize<'de>>::deserialize(deserializer)?;
            Ok(Self(bytes))
        }
    }
}

/// 谁执行了事实所记录的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventActor {
    /// 在其声明的写入范围内行动的模拟系统。
    System(crate::SystemId),
    /// 行动的人物或派系实体。
    Entity(EntityId),
    /// 直接行动的用户。
    User,
}

/// 事件的成因。
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CausedBy {
    /// 另一个已提交的事件（通过事实形成的因果链）。
    Event(EventId),
    /// 被接受的命令。
    Command(CommandId),
    /// 被裁决器接受的提案。
    Proposal(ProposalId),
}

fn check_schema_version(version: SchemaVersion) -> Result<(), DomainError> {
    if version.is_supported() {
        Ok(())
    } else {
        Err(DomainError::UnsupportedSchemaVersion {
            found: version.get(),
            supported: SchemaVersion::CURRENT.get(),
        })
    }
}

/// 经过校验、可能改变世界状态的输入（`docs/05` §6.1）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CommandEnvelope {
    schema_version: SchemaVersion,
    command_id: CommandId,
    world_id: WorldId,
    expected_revision: Revision,
    issued_at_tick: Tick,
    source: Source,
    kind: KindId,
    payload: Payload,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandEnvelopeWire {
    schema_version: SchemaVersion,
    command_id: CommandId,
    world_id: WorldId,
    expected_revision: Revision,
    issued_at_tick: Tick,
    source: Source,
    kind: KindId,
    payload: Payload,
}

impl CommandEnvelope {
    /// 以当前 schema 版本构造命令信封。
    pub const fn new(
        command_id: CommandId,
        world_id: WorldId,
        expected_revision: Revision,
        issued_at_tick: Tick,
        source: Source,
        kind: KindId,
        payload: Payload,
    ) -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            command_id,
            world_id,
            expected_revision,
            issued_at_tick,
            source,
            kind,
            payload,
        }
    }

    /// 该信封的 schema 版本。
    pub const fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }

    /// 命令标识符（幂等键）。
    pub const fn command_id(&self) -> &CommandId {
        &self.command_id
    }

    /// 该命令指向的世界。
    pub const fn world_id(&self) -> WorldId {
        self.world_id
    }

    /// 提交者认为世界所处的修订号。
    pub const fn expected_revision(&self) -> Revision {
        self.expected_revision
    }

    /// 命令发出时的 tick。
    pub const fn issued_at_tick(&self) -> Tick {
        self.issued_at_tick
    }

    /// 命令来自哪里。
    pub const fn source(&self) -> Source {
        self.source
    }

    /// 载荷种类标签。
    pub const fn kind(&self) -> &KindId {
        &self.kind
    }

    /// 不透明载荷。
    pub const fn payload(&self) -> &Payload {
        &self.payload
    }
}

impl<'de> serde::Deserialize<'de> for CommandEnvelope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = CommandEnvelopeWire::deserialize(deserializer)?;
        check_schema_version(wire.schema_version)
            .map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(Self {
            schema_version: wire.schema_version,
            command_id: wire.command_id,
            world_id: wire.world_id,
            expected_revision: wire.expected_revision,
            issued_at_tick: wire.issued_at_tick,
            source: wire.source,
            kind: wire.kind,
            payload: wire.payload,
        })
    }
}

/// 尚未被接受的意图（`docs/05` §6.2）。
///
/// 提案绝不是世界事实。裁决器接受或拒绝它；同一个 `proposal_id` 必须只产生一个结果，
/// 这就是为什么 id 属于信封而不是载荷。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ProposalEnvelope {
    schema_version: SchemaVersion,
    proposal_id: ProposalId,
    world_id: WorldId,
    base_tick: Tick,
    expires_at_tick: Tick,
    context_hash: ContextHash,
    source: Source,
    subject_id: EntityId,
    kind: KindId,
    payload: Payload,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposalEnvelopeWire {
    schema_version: SchemaVersion,
    proposal_id: ProposalId,
    world_id: WorldId,
    base_tick: Tick,
    expires_at_tick: Tick,
    context_hash: ContextHash,
    source: Source,
    subject_id: EntityId,
    kind: KindId,
    payload: Payload,
}

impl ProposalEnvelope {
    /// 以当前 schema 版本构造提案信封。
    ///
    /// # Errors
    ///
    /// 当 `expires_at_tick` 早于 `base_tick` 时返回 [`DomainError::ProposalExpiresBeforeBase`]：
    /// 已经过期的提案不能被裁决。
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the documented proposal envelope field for field (docs/05 §6.2)"
    )]
    pub fn new(
        proposal_id: ProposalId,
        world_id: WorldId,
        base_tick: Tick,
        expires_at_tick: Tick,
        context_hash: ContextHash,
        source: Source,
        subject_id: EntityId,
        kind: KindId,
        payload: Payload,
    ) -> Result<Self, DomainError> {
        if expires_at_tick < base_tick {
            return Err(DomainError::ProposalExpiresBeforeBase {
                base: base_tick,
                expires: expires_at_tick,
            });
        }
        Ok(Self {
            schema_version: SchemaVersion::CURRENT,
            proposal_id,
            world_id,
            base_tick,
            expires_at_tick,
            context_hash,
            source,
            subject_id,
            kind,
            payload,
        })
    }

    /// 该信封的 schema 版本。
    pub const fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }

    /// 提案标识符，在每个世界内唯一。
    pub const fn proposal_id(&self) -> &ProposalId {
        &self.proposal_id
    }

    /// 该提案指向的世界。
    pub const fn world_id(&self) -> WorldId {
        self.world_id
    }

    /// 提案针对其生成的 tick。
    pub const fn base_tick(&self) -> Tick {
        self.base_tick
    }

    /// 此 tick 之后不得再应用该提案。
    pub const fn expires_at_tick(&self) -> Tick {
        self.expires_at_tick
    }

    /// 提案生成所依据上下文的哈希。
    pub const fn context_hash(&self) -> ContextHash {
        self.context_hash
    }

    /// 提案来自哪里（`model`、`local_fallback` 或 `user`）。
    pub const fn source(&self) -> Source {
        self.source
    }

    /// 提案所涉及的实体。
    pub const fn subject_id(&self) -> EntityId {
        self.subject_id
    }

    /// 载荷种类标签。
    pub const fn kind(&self) -> &KindId {
        &self.kind
    }

    /// 不透明载荷。
    pub const fn payload(&self) -> &Payload {
        &self.payload
    }
}

impl<'de> serde::Deserialize<'de> for ProposalEnvelope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ProposalEnvelopeWire::deserialize(deserializer)?;
        check_schema_version(wire.schema_version)
            .map_err(<D::Error as serde::de::Error>::custom)?;
        if wire.expires_at_tick < wire.base_tick {
            return Err(<D::Error as serde::de::Error>::custom(
                DomainError::ProposalExpiresBeforeBase {
                    base: wire.base_tick,
                    expires: wire.expires_at_tick,
                },
            ));
        }
        Ok(Self {
            schema_version: wire.schema_version,
            proposal_id: wire.proposal_id,
            world_id: wire.world_id,
            base_tick: wire.base_tick,
            expires_at_tick: wire.expires_at_tick,
            context_hash: wire.context_hash,
            source: wire.source,
            subject_id: wire.subject_id,
            kind: wire.kind,
            payload: wire.payload,
        })
    }
}

/// 已提交的世界事实（`docs/05` §6.3）。
///
/// 事件一旦提交即不可变：消费者只能投影它们，绝不能重写。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EventEnvelope {
    schema_version: SchemaVersion,
    event_id: EventId,
    world_id: WorldId,
    tick: Tick,
    sequence: EventSequence,
    kind: KindId,
    actor: EventActor,
    subject: EntityId,
    payload: Payload,
    caused_by: Option<CausedBy>,
    /// 这件事发生在哪里（JOB-0087，`SchemaVersion` 9）。
    ///
    /// 能定位到具体地点就是 `Location`，只能定位到区域就是 `Region`，两者都定不到就是
    /// `None`（例如一个派系的政令、整场战争）。**由内核在写入时记录**，不是读取事件时按
    /// subject 的当前位置倒推——倒推会把「当时在渡口」写成「现在在渡口」，而人的位置会变。
    place: Option<EntityId>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EventEnvelopeWire {
    schema_version: SchemaVersion,
    event_id: EventId,
    world_id: WorldId,
    tick: Tick,
    sequence: EventSequence,
    kind: KindId,
    actor: EventActor,
    subject: EntityId,
    payload: Payload,
    caused_by: Option<CausedBy>,
    /// 没有缺省值：`postcard` 是定位编码，给默认值会让旧字节静默解析成新值。所以布局
    /// 一变就升 `SchemaVersion`，旧载荷一律拒绝。
    place: Option<EntityId>,
}

impl EventEnvelope {
    /// 以当前 schema 版本构造事件信封。
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the documented event envelope field for field (docs/05 §6.3)"
    )]
    pub const fn new(
        event_id: EventId,
        world_id: WorldId,
        tick: Tick,
        sequence: EventSequence,
        kind: KindId,
        actor: EventActor,
        subject: EntityId,
        payload: Payload,
        caused_by: Option<CausedBy>,
    ) -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            event_id,
            world_id,
            tick,
            sequence,
            kind,
            actor,
            subject,
            payload,
            caused_by,
            place: None,
        }
    }

    /// 记下这件事发生在哪里，返回事件本身（写入方在最末端调用）。
    ///
    /// 只有内核知道位置（它持有世界状态），所以这里是一个建造器而不是 `new` 的参数：
    /// 62 个构造点里绝大多数不关心地点，给 `new` 加参数只会让它们各写一个 `None`。
    #[must_use]
    pub const fn with_place(mut self, place: Option<EntityId>) -> Self {
        self.place = place;
        self
    }

    /// 这件事发生的地方；`None` 表示记录时就不属于任何地点。
    pub const fn place(&self) -> Option<EntityId> {
        self.place
    }

    /// 该信封的 schema 版本。
    pub const fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }

    /// 事件标识符，在每个世界内唯一。
    pub const fn event_id(&self) -> &EventId {
        &self.event_id
    }

    /// 该事实所属的世界。
    pub const fn world_id(&self) -> WorldId {
        self.world_id
    }

    /// 事实提交时的 tick。
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 事件在其 tick 内的位置。
    pub const fn sequence(&self) -> EventSequence {
        self.sequence
    }

    /// 载荷种类标签。
    pub const fn kind(&self) -> &KindId {
        &self.kind
    }

    /// 谁执行了该动作。
    pub const fn actor(&self) -> EventActor {
        self.actor
    }

    /// 事实所涉及的实体。
    pub const fn subject(&self) -> EntityId {
        self.subject
    }

    /// 不透明载荷。
    pub const fn payload(&self) -> &Payload {
        &self.payload
    }

    /// 该事件的成因（在已知且已记录时）。
    pub fn caused_by(&self) -> Option<&CausedBy> {
        self.caused_by.as_ref()
    }
}

impl<'de> serde::Deserialize<'de> for EventEnvelope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = EventEnvelopeWire::deserialize(deserializer)?;
        check_schema_version(wire.schema_version)
            .map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(Self {
            schema_version: wire.schema_version,
            event_id: wire.event_id,
            world_id: wire.world_id,
            tick: wire.tick,
            sequence: wire.sequence,
            kind: wire.kind,
            actor: wire.actor,
            subject: wire.subject,
            payload: wire.payload,
            caused_by: wire.caused_by,
            place: wire.place,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntityKind, SystemId};

    fn world() -> WorldId {
        WorldId::from_bytes([0u8; 16])
    }

    fn being() -> EntityId {
        EntityId::from_parts(EntityKind::Being, 1).expect("valid id")
    }

    fn payload() -> Payload {
        Payload::new(vec![0x00, 0xff, 0x10])
    }

    fn command() -> CommandEnvelope {
        CommandEnvelope::new(
            CommandId::new("cmd_1").expect("valid"),
            world(),
            Revision::new(7),
            Tick::new(42),
            Source::User,
            KindId::new("world.set_flag").expect("valid"),
            payload(),
        )
    }

    fn proposal() -> ProposalEnvelope {
        ProposalEnvelope::new(
            ProposalId::new("prp_1").expect("valid"),
            world(),
            Tick::new(10),
            Tick::new(70),
            ContextHash::from_bytes([0xab; 32]),
            Source::Model,
            being(),
            KindId::new("being.plan").expect("valid"),
            payload(),
        )
        .expect("valid proposal")
    }

    fn event() -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("valid"),
            world(),
            Tick::new(12),
            EventSequence::new(3),
            KindId::new("being.plan").expect("valid"),
            EventActor::System(SystemId::new(2)),
            being(),
            payload(),
            Some(CausedBy::Proposal(ProposalId::new("prp_1").expect("valid"))),
        )
    }

    #[test]
    fn payload_round_trips_through_hex() {
        let payload = Payload::new(vec![0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(payload.to_hex(), "deadbeef");
        assert_eq!(Payload::from_hex("deadbeef"), Ok(payload.clone()));
        assert_eq!(Payload::from_hex("DEADBEEF"), Ok(payload.clone()));
        assert_eq!(Payload::from_hex(""), Ok(Payload::new(Vec::new())));
        assert!(Payload::from_hex("abc").is_err());
        assert!(Payload::from_hex("zz").is_err());
        assert_eq!(payload.len(), 4);
        assert!(!payload.is_empty());
        assert!(Payload::default().is_empty());
        assert_eq!(Payload::default().to_hex(), "");
        assert_eq!(
            serde_json::to_string(&payload).expect("json"),
            "\"deadbeef\""
        );
        assert_eq!(
            serde_json::from_str::<Payload>("\"deadbeef\"").expect("json"),
            payload
        );
        assert!(serde_json::from_str::<Payload>("\"zz\"").is_err());
    }

    #[test]
    fn kind_ids_are_validated() {
        assert!(KindId::new("world.set_flag").is_ok());
        assert!(KindId::new("being.plan").is_ok());
        assert!(KindId::new("a_b.c9").is_ok());
        assert!(KindId::new("").is_err());
        assert!(KindId::new("Upper").is_err());
        assert!(KindId::new("-leading").is_err());
        assert!(KindId::new("trailing-").is_err());
        assert!(KindId::new("double..dots").is_err());
        assert!(KindId::new("double__score").is_err());
        assert!(KindId::new("has space").is_err());
        assert!(KindId::new("x".repeat(65)).is_err());
        assert!(KindId::new("x".repeat(64)).is_ok());
        assert_eq!(KindId::new("a.b").expect("valid").to_string(), "a.b");
    }

    #[test]
    fn context_hash_round_trips_with_and_without_prefix() {
        let hash = ContextHash::from_bytes([0xab; 32]);
        assert_eq!(hash.to_hex().len(), 64);
        assert!(hash.to_string().starts_with("blake3:"));
        assert_eq!(hash.to_string().len(), 7 + 64);
        assert_eq!(ContextHash::from_text(&hash.to_string()), Ok(hash));
        assert_eq!(ContextHash::from_text(&hash.to_hex()), Ok(hash));
        assert!(ContextHash::from_text(&hash.to_hex().to_uppercase()).is_ok());
        assert!(ContextHash::from_text("blake2:").is_err());
        assert!(ContextHash::from_text(&hash.to_hex()[..63]).is_err());
        assert!(ContextHash::from_text(&format!("{}zz", &hash.to_hex()[..62])).is_err());
        let json = serde_json::to_string(&hash).expect("json");
        assert_eq!(json, format!("\"{hash}\""));
        assert_eq!(
            serde_json::from_str::<ContextHash>(&json).expect("deserialize"),
            hash
        );
    }

    #[test]
    fn command_envelope_round_trips_byte_stably() {
        let envelope = command();
        let first = serde_json::to_string(&envelope).expect("json");
        let second = serde_json::to_string(&envelope).expect("json");
        assert_eq!(first, second, "serialization must be byte stable");
        let back: CommandEnvelope = serde_json::from_str(&first).expect("json");
        assert_eq!(back, envelope);
        assert_eq!(back.command_id().as_str(), "cmd_1");
        assert_eq!(back.expected_revision(), Revision::new(7));
        assert_eq!(back.issued_at_tick(), Tick::new(42));
        assert_eq!(back.source(), Source::User);
        assert_eq!(back.kind().as_str(), "world.set_flag");
        assert_eq!(back.payload(), &payload());
        assert_eq!(back.schema_version(), SchemaVersion::CURRENT);
    }

    #[test]
    fn command_envelope_field_names_and_order_are_frozen() {
        // 版本是唯一允许变动的字段；取 `CURRENT` 的值可让本测试只关注字段名及其顺序。
        assert_eq!(
            serde_json::to_string(&command()).expect("json"),
            format!(
                concat!(
                    r#"{{"schema_version":{},"command_id":"cmd_1","#,
                    r#""world_id":"00000000000000000000000000000000","#,
                    r#""expected_revision":7,"issued_at_tick":42,"#,
                    r#""source":"user","kind":"world.set_flag","payload":"00ff10"}}"#
                ),
                SchemaVersion::CURRENT.get()
            )
        );
    }

    #[test]
    fn envelopes_reject_unknown_fields_and_unknown_versions() {
        let json = serde_json::to_string(&command()).expect("json");
        let extra = json.replace(r#""payload""#, r#""unexpected":1,"payload""#);
        assert!(
            serde_json::from_str::<CommandEnvelope>(&extra).is_err(),
            "unknown fields must be rejected"
        );
        let unknown = format!(r#""schema_version":{}"#, SchemaVersion::CURRENT.get() + 1);
        let bad_version = json.replace(
            &format!(r#""schema_version":{}"#, SchemaVersion::CURRENT.get()),
            &unknown,
        );
        assert_ne!(
            bad_version, json,
            "the sample must carry the current version"
        );
        assert!(serde_json::from_str::<CommandEnvelope>(&bad_version).is_err());
        let missing = json.replace(r#""source":"user","#, "");
        assert!(serde_json::from_str::<CommandEnvelope>(&missing).is_err());
        assert!(
            serde_json::from_str::<CommandEnvelope>(&json.replace("user", "robot")).is_err(),
            "unknown source tag must be rejected"
        );
    }

    #[test]
    fn proposal_envelope_round_trips_and_rejects_stale_windows() {
        let envelope = proposal();
        let json = serde_json::to_string(&envelope).expect("json");
        assert_eq!(json, serde_json::to_string(&envelope).expect("json"));
        let back: ProposalEnvelope = serde_json::from_str(&json).expect("json");
        assert_eq!(back, envelope);
        assert_eq!(back.base_tick(), Tick::new(10));
        assert_eq!(back.expires_at_tick(), Tick::new(70));
        assert_eq!(back.source(), Source::Model);
        assert_eq!(back.subject_id(), being());

        assert!(matches!(
            ProposalEnvelope::new(
                ProposalId::new("prp_2").expect("valid"),
                world(),
                Tick::new(70),
                Tick::new(10),
                ContextHash::from_bytes([0u8; 32]),
                Source::LocalFallback,
                being(),
                KindId::new("being.plan").expect("valid"),
                payload(),
            ),
            Err(DomainError::ProposalExpiresBeforeBase { .. })
        ));

        // 反序列化路径也必须强制同一不变量，而不只是构造函数。
        let stale = json.replace(r#""base_tick":10"#, r#""base_tick":100"#);
        assert!(serde_json::from_str::<ProposalEnvelope>(&stale).is_err());

        assert_eq!(
            ProposalEnvelope::new(
                ProposalId::new("prp_3").expect("valid"),
                world(),
                Tick::new(5),
                Tick::new(5),
                ContextHash::from_bytes([0u8; 32]),
                Source::User,
                being(),
                KindId::new("being.plan").expect("valid"),
                payload(),
            )
            .map(|envelope| envelope.expires_at_tick()),
            Ok(Tick::new(5)),
            "expiring exactly at the base tick is allowed"
        );
    }

    #[test]
    fn proposal_envelope_field_names_are_frozen() {
        let expected = format!(
            concat!(
                r#"{{"schema_version":{},"proposal_id":"prp_1","#,
                r#""world_id":"00000000000000000000000000000000","#,
                r#""base_tick":10,"expires_at_tick":70,"#,
                r#""context_hash":"blake3:abababababababababababababababab"#,
                r#"abababababababababababababababab","source":"model","#,
                r#""subject_id":"{}","#,
                r#""kind":"being.plan","payload":"00ff10"}}"#
            ),
            SchemaVersion::CURRENT.get(),
            being()
        );
        assert_eq!(serde_json::to_string(&proposal()).expect("json"), expected);
    }

    #[test]
    fn event_envelope_round_trips_with_and_without_cause() {
        let envelope = event();
        let json = serde_json::to_string(&envelope).expect("json");
        assert_eq!(json, serde_json::to_string(&envelope).expect("json"));
        let back: EventEnvelope = serde_json::from_str(&json).expect("json");
        assert_eq!(back, envelope);
        assert_eq!(back.sequence(), EventSequence::new(3));
        assert_eq!(back.actor(), EventActor::System(SystemId::new(2)));
        assert_eq!(
            back.caused_by(),
            Some(&CausedBy::Proposal(
                ProposalId::new("prp_1").expect("valid")
            ))
        );

        let root = EventEnvelope::new(
            EventId::new("evt_2").expect("valid"),
            world(),
            Tick::new(0),
            EventSequence::FIRST,
            KindId::new("world.created").expect("valid"),
            EventActor::User,
            being(),
            Payload::new(Vec::new()),
            None,
        );
        let root_json = serde_json::to_string(&root).expect("json");
        assert!(root_json.contains(r#""caused_by":null"#));
        assert_eq!(
            serde_json::from_str::<EventEnvelope>(&root_json).expect("json"),
            root
        );
        assert_eq!(root.actor(), EventActor::User);
        assert_eq!(root.caused_by(), None);
        assert_eq!(EventSequence::FIRST.get(), 0);
        assert_eq!(EventSequence::new(u32::MAX).checked_next(), None);
    }

    #[test]
    fn event_actor_and_cause_have_stable_tags() {
        assert_eq!(
            serde_json::to_string(&EventActor::User).expect("json"),
            "\"user\""
        );
        assert_eq!(
            serde_json::to_string(&EventActor::System(SystemId::new(1))).expect("json"),
            r#"{"system":1}"#
        );
        assert_eq!(
            serde_json::to_string(&EventActor::Entity(being())).expect("json"),
            format!(r#"{{"entity":"{}"}}"#, being()),
            "actor payloads use the entity text form"
        );
        assert!(
            serde_json::from_str::<EventActor>(r#"{"unknown":1}"#).is_err(),
            "unknown actor tag must be rejected"
        );
        assert_eq!(
            serde_json::to_string(&CausedBy::Command(CommandId::new("c").expect("valid")))
                .expect("json"),
            r#"{"command":"c"}"#
        );
        assert!(serde_json::from_str::<CausedBy>(r#"{"other":"x"}"#).is_err());
    }

    #[test]
    fn sources_are_the_documented_three() {
        assert_eq!(Source::ALL.len(), 3);
        assert_eq!(Source::Model.as_str(), "model");
        assert_eq!(Source::LocalFallback.as_str(), "local_fallback");
        assert_eq!(Source::User.as_str(), "user");
        assert_eq!(
            Source::from_text("local_fallback"),
            Some(Source::LocalFallback)
        );
        assert_eq!(Source::from_code(3), None);
        assert_eq!(
            serde_json::to_string(&Source::LocalFallback).expect("json"),
            "\"local_fallback\""
        );
        assert!(serde_json::from_str::<Source>("\"model_v2\"").is_err());
    }
}
