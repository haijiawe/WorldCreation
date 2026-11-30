//! 把群聊实现为一个状态机：房间里有谁、轮到谁、以及一段有界的对话环形缓冲，
//! 用于 CAP-078（`聊天、群聊`，agent 侧）。
//!
//! # 本模块是什么
//!
//! [`GroupChat`] 是一个至多 [`MAX_GROUP_MEMBERS`] 名成员、带轮次顺序、回合计数器
//! 和有界 [`GroupMessage`] 日志的房间。[`GroupChat::start`] 开启对话，
//! [`GroupChat::post`] 每回合记录一条发言，[`GroupChat::mute`]、
//! [`GroupChat::unmute`] 和 [`GroupChat::leave`] 改变下一轮谁能发言。
//!
//! 旧实现是两个 React 组件（`ChatSetup.tsx`、`GroupChatRoom.tsx`）：一个挑选参与者的表单
//! 和一个渲染回合的房间。UI 仍留在桌面应用中。搬到这里的是 UI 不应拥有的那部分，
//! 因为它正是决定“谁能发言”的那部分。
//!
//! # 唯一准则：本模块做决定，调用方执行
//!
//! `agent-runtime` 是 `io_free` 的（见 `docs/dependency-rules.json`），所以这里不读取时钟、
//! 文件、套接字或环境变量。这是边界，不是缺口：
//!
//! * **时间是参数。** [`GroupChat::post`] 接收调用方观测到的 [`Tick`]，因此
//!   同一串 post 在回放时总会打上相同的消息戳。
//! * **发言不是决策。** 存下的 [`GroupMessage`] 是调用方产出（或从模型取得）并传入的文本；
//!   本模块从不生成发言，从不挑选发言者，也从不询问模型该由谁回答。它只决定这行发言
//!   *能否*被记录，以及*下一个是谁*。
//! * **传输是调用方的事。** 广播、流式传输和渲染都归调用方。
//!
//! # 确定性
//!
//! 回合顺序即成员的加入顺序，过滤掉非 [`MemberState::Active`] 的成员，并从当前游标
//! 开始——没有哈希映射、没有随机挑选、也没有时钟。由同一串调用构建的两个房间，其消息
//! 数量、顺序和序号完全相同。[`GroupMessage::seq`] 是一个能挺过淘汰的单调计数器，
//! 因此调用方能区分“缺口”和“重复”。
//!
//! # 有界，且边界可见
//!
//! 至多保留 [`MAX_GROUP_MESSAGES`] 条消息。更长的对话会淘汰其**最旧**的一条消息，
//! 并在 [`GroupChat::dropped`] 中统计损失：房间记忆是有界的，丢失量是一个调用方
//! 可以报告的数字，而不是一个静默的窟窿。回合数同样有界（[`MAX_GROUP_ROUNDS`]）：
//! 最后一轮结束时房间会自行转入 [`GroupState::Finished`]，而不是一直运行下去。
//!
//! # 房间改变之前先拒绝
//!
//! 每次拒绝都是 [`GroupErrorCode`] 的一个变体（共 17 个错误码），每次变更调用在改动任何
//! 东西之前都会先检查房间状态，因此被拒绝的调用会让房间保持原样——同样的消息、同样的回合、
//! 同样的游标。[`GroupChat::post`] 的检查顺序是冻结且可观测的：先状态，再成员资格，
//! 再成员是否已离开，再成员是否被禁言，再是否轮到该成员，最后是文本。一个既被禁言又
//! 不该他发言的成员，会被告知他被禁言了。
//!
//! # 有意留下的缺口（记录在案，而非隐瞒）
//!
//! * **没有玩家或系统角色。** 旧房间区分玩家、NPC 和一个 `system` 发言者。谁是玩家是
//!   世界模型的问题；系统通知是调用侧的消息，调用方可以以一个专门命名的成员身份发出。
//! * **没有八卦或目标（target）。** 旧表单有 `target_id` 和一种八卦模式。两者都属于
//!   prompt 塑形，归构建模型请求的调用方。
//! * **没有模型调用。** 生成发言是调用方的行为；本模块只负责放行。
//! * **没有持久化。** 房间是调用方所拥有的一个值。

use std::fmt;

use world_domain::Tick;

use crate::importer::{ImportFinding, scan};

/// 一个房间最多可容纳的成员数。
pub const MAX_GROUP_MEMBERS: usize = 16;

/// 一段对话最多可运行的回合数。
pub const MAX_GROUP_ROUNDS: u32 = 64;

/// 一个房间在淘汰最旧消息之前最多保留的消息数。
pub const MAX_GROUP_MESSAGES: usize = 256;

/// 房间或成员标识符的最大长度（字节）。
pub const MAX_GROUP_ID_BYTES: usize = 64;

/// 成员名的最大长度（字节）。
pub const MAX_GROUP_NAME_BYTES: usize = 64;

/// 消息文本的最大长度（字节）。
pub const MAX_GROUP_TEXT_BYTES: usize = 1_024;

/// 一段对话开始所需的最少活跃成员数。
pub const MIN_GROUP_ACTIVE_MEMBERS: usize = 2;

/// 群聊失败的封闭集合。
///
/// 每个变体都有一个稳定的标识（[`Self::as_str`]），使 UI、报告和测试断言都能
/// 命名同一个失败，且这里没有任何内容是自由文本消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupErrorCode {
    /// 房间或成员 id 为空、过长，或不符合 `[a-z0-9][a-z0-9_-]*`。
    InvalidId,
    /// 成员名为空或只有空白。
    EmptyName,
    /// 房间已容纳 [`MAX_GROUP_MEMBERS`] 名成员。
    TooManyMembers,
    /// 房间的活跃成员少于 [`MIN_GROUP_ACTIVE_MEMBERS`] 名。
    TooFewMembers,
    /// 两个成员共用一个 id。
    DuplicateMember,
    /// 房间中没有该成员。
    UnknownMember,
    /// 该成员已离开房间。
    MemberLeft,
    /// 该成员已被禁言。
    MemberMuted,
    /// 房间不在等候厅（lobby）中，因此不允许该变更。
    NotLobby,
    /// 房间未在对话中，因此没有可取的回合。
    NotTalking,
    /// 轮到的是另一名成员。
    NotYourTurn,
    /// 对话的回合上限为零或高于 [`MAX_GROUP_ROUNDS`]。
    InvalidRounds,
    /// 消息为空或只有空白。
    EmptyText,
    /// 消息长度超过 [`MAX_GROUP_TEXT_BYTES`]。
    FieldTooLong,
    /// 消息包含控制字符或双向文本覆盖符（bidi override）。
    ControlCharacter,
    /// 消息包含活动标记（markup）或可疑的 URI 形态。
    ForbiddenMarkup,
    /// 对话已结束。
    GroupFinished,
}

impl GroupErrorCode {
    /// 每个变体，按声明顺序。
    pub const ALL: [Self; 17] = [
        Self::InvalidId,
        Self::EmptyName,
        Self::TooManyMembers,
        Self::TooFewMembers,
        Self::DuplicateMember,
        Self::UnknownMember,
        Self::MemberLeft,
        Self::MemberMuted,
        Self::NotLobby,
        Self::NotTalking,
        Self::NotYourTurn,
        Self::InvalidRounds,
        Self::EmptyText,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::GroupFinished,
    ];

    /// 存入报告并显示在 UI 中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidId => "group_invalid_id",
            Self::EmptyName => "group_empty_name",
            Self::TooManyMembers => "group_too_many_members",
            Self::TooFewMembers => "group_too_few_members",
            Self::DuplicateMember => "group_duplicate_member",
            Self::UnknownMember => "group_unknown_member",
            Self::MemberLeft => "group_member_left",
            Self::MemberMuted => "group_member_muted",
            Self::NotLobby => "group_not_lobby",
            Self::NotTalking => "group_not_talking",
            Self::NotYourTurn => "group_not_your_turn",
            Self::InvalidRounds => "group_invalid_rounds",
            Self::EmptyText => "group_empty_text",
            Self::FieldTooLong => "group_field_too_long",
            Self::ControlCharacter => "group_control_character",
            Self::ForbiddenMarkup => "group_forbidden_markup",
            Self::GroupFinished => "group_finished",
        }
    }
}

impl fmt::Display for GroupErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次群聊失败：一个封闭的错误码和一个有界详情。
///
/// 详情点明成员、字段或计数——绝不是出问题的消息文本，因为一条对话内容不能变成
/// 错误字符串。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupError {
    code: GroupErrorCode,
    detail: String,
}

impl GroupError {
    /// 保留详情的最大长度（字节）。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构建一个错误，在字符边界处截断详情。
    #[must_use]
    pub fn new(code: GroupErrorCode, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = if detail.len() <= Self::MAX_DETAIL_BYTES {
            detail
        } else {
            let mut end = Self::MAX_DETAIL_BYTES.saturating_sub('…'.len_utf8());
            while !detail.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let mut shortened = detail;
            shortened.truncate(end);
            shortened.push('…');
            shortened
        };
        Self { code, detail }
    }

    /// 错误码。
    #[must_use]
    pub const fn code(&self) -> GroupErrorCode {
        self.code
    }

    /// 详情。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for GroupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for GroupError {}

/// 校验一个标识符的字符集和长度。
fn check_identifier(kind: &str, raw: String) -> Result<String, GroupError> {
    if raw.is_empty() {
        return Err(GroupError::new(
            GroupErrorCode::InvalidId,
            format!("{kind} is empty"),
        ));
    }
    if raw.len() > MAX_GROUP_ID_BYTES {
        return Err(GroupError::new(
            GroupErrorCode::InvalidId,
            format!("{kind} is {} bytes, limit {MAX_GROUP_ID_BYTES}", raw.len()),
        ));
    }
    let mut bytes = raw.bytes();
    let first_ok = bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let rest_ok = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
    });
    if !first_ok || !rest_ok {
        return Err(GroupError::new(
            GroupErrorCode::InvalidId,
            format!("{kind} carries a byte outside [a-z0-9][a-z0-9_-]*"),
        ));
    }
    Ok(raw)
}

/// 校验一个文本字段：非空白、有界，且不含本 crate 的硬性导入发现项。
fn check_text(
    place: &str,
    text: &str,
    limit: usize,
    blank_code: GroupErrorCode,
) -> Result<(), GroupError> {
    if text.trim().is_empty() {
        return Err(GroupError::new(blank_code, format!("{place} is empty")));
    }
    if text.len() > limit {
        return Err(GroupError::new(
            GroupErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                GroupErrorCode::ControlCharacter
            }
            _ => GroupErrorCode::ForbiddenMarkup,
        };
        return Err(GroupError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// 一个已校验的房间或成员标识符。
///
/// 字符集：`[a-z0-9][a-z0-9_-]*`，长度 1 到 [`MAX_GROUP_ID_BYTES`] 字节。没有不经校验的
/// 构造函数，因此凡是存在的 `GroupId` 都合法，房间无需再校验。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(String);

impl GroupId {
    /// 校验并封装一个 id。
    ///
    /// # 错误
    ///
    /// 当文本为空、过长，或包含字符集之外的字节时，返回 [`GroupErrorCode::InvalidId`]。
    pub fn new(raw: impl Into<String>) -> Result<Self, GroupError> {
        check_identifier("group id", raw.into()).map(Self)
    }

    /// 以文本形式返回该 id。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GroupId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// 成员当前是否可以发言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemberState {
    /// 在房间内且可以发言。
    Active,
    /// 在房间内但不允许发言。
    Muted,
    /// 永久离开房间。
    Left,
}

impl MemberState {
    /// 每个变体，按声明顺序。
    pub const ALL: [Self; 3] = [Self::Active, Self::Muted, Self::Left];

    /// 存入报告并显示在 UI 中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Muted => "muted",
            Self::Left => "left",
        }
    }
}

impl fmt::Display for MemberState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 房间处于其生命周期的哪个阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupState {
    /// 成员正在聚集；还没有人发言。
    Lobby,
    /// 回合正在进行，成员轮流发言。
    Talking,
    /// 对话已结束，无法重新开启。
    Finished,
}

impl GroupState {
    /// 每个变体，按声明顺序。
    pub const ALL: [Self; 3] = [Self::Lobby, Self::Talking, Self::Finished];

    /// 存入报告并显示在 UI 中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lobby => "lobby",
            Self::Talking => "talking",
            Self::Finished => "finished",
        }
    }

    /// 房间是否还会再次改变。
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Finished)
    }
}

impl fmt::Display for GroupState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 房间中的一名成员，已通过校验。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMember {
    id: GroupId,
    name: String,
    state: MemberState,
}

impl GroupMember {
    /// 校验并构建一个活跃成员。
    ///
    /// # 错误
    ///
    /// 当名字为空白时返回 [`GroupErrorCode::EmptyName`]，当超过 [`MAX_GROUP_NAME_BYTES`]
    /// 时返回 [`GroupErrorCode::FieldTooLong`]，当包含硬性导入发现项时返回
    /// [`GroupErrorCode::ControlCharacter`] 或 [`GroupErrorCode::ForbiddenMarkup`]。
    pub fn new(id: GroupId, name: impl Into<String>) -> Result<Self, GroupError> {
        let name = name.into();
        check_text(
            "member name",
            &name,
            MAX_GROUP_NAME_BYTES,
            GroupErrorCode::EmptyName,
        )?;
        Ok(Self {
            id,
            name,
            state: MemberState::Active,
        })
    }

    /// 成员的 id。
    #[must_use]
    pub const fn id(&self) -> &GroupId {
        &self.id
    }

    /// 成员的显示名。
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 成员当前是否可以发言。
    #[must_use]
    pub const fn state(&self) -> MemberState {
        self.state
    }
}

/// 房间已接受的一条消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMessage {
    seq: u64,
    tick: Tick,
    round: u32,
    speaker: GroupId,
    text: String,
}

impl GroupMessage {
    /// 单调递增的序号，能挺过淘汰。
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// 调用方发布该消息时的 tick。
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 它是在哪个回合说出的。
    #[must_use]
    pub const fn round(&self) -> u32 {
        self.round
    }

    /// 是谁说的。
    #[must_use]
    pub const fn speaker(&self) -> &GroupId {
        &self.speaker
    }

    /// 文本内容。
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// `after` 之后下一个活跃成员的下标（如果有的话）。
fn next_active(members: &[GroupMember], after: usize) -> Option<usize> {
    members
        .iter()
        .enumerate()
        .skip(after.saturating_add(1))
        .find(|(_, member)| member.state == MemberState::Active)
        .map(|(index, _)| index)
}

/// 第一个活跃成员的下标（如果有的话）。
fn first_active(members: &[GroupMember]) -> Option<usize> {
    members
        .iter()
        .position(|member| member.state == MemberState::Active)
}

/// 一段群聊：成员、回合、轮次，以及一段有界的发言记录。
///
/// 房间是调用方拥有的一个普通值。它以 [`GroupState::Lobby`] 状态、无任何消息开始，
/// 在 [`GroupChat::start`] 放行之前一直不开放发言，而放行至少需要
/// [`MIN_GROUP_ACTIVE_MEMBERS`] 名活跃成员。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupChat {
    id: GroupId,
    state: GroupState,
    round: u32,
    max_rounds: u32,
    members: Vec<GroupMember>,
    cursor: usize,
    messages: Vec<GroupMessage>,
    next_sequence: u64,
    dropped: u64,
}

impl GroupChat {
    /// 在其等候厅（lobby）中构建一个房间。
    ///
    /// # 错误
    ///
    /// * 当 `members` 为空时返回 [`GroupErrorCode::TooFewMembers`]；
    /// * 当成员数超过 [`MAX_GROUP_MEMBERS`] 时返回 [`GroupErrorCode::TooManyMembers`]；
    /// * 当两个成员共用一个 id 时返回 [`GroupErrorCode::DuplicateMember`]；
    /// * 当 `max_rounds` 为零或高于 [`MAX_GROUP_ROUNDS`] 时返回 [`GroupErrorCode::InvalidRounds`]。
    pub fn new(
        id: GroupId,
        members: Vec<GroupMember>,
        max_rounds: u32,
    ) -> Result<Self, GroupError> {
        if members.is_empty() {
            return Err(GroupError::new(
                GroupErrorCode::TooFewMembers,
                "a room needs at least one member",
            ));
        }
        if members.len() > MAX_GROUP_MEMBERS {
            return Err(GroupError::new(
                GroupErrorCode::TooManyMembers,
                format!("{} members, limit {MAX_GROUP_MEMBERS}", members.len()),
            ));
        }
        if !(1..=MAX_GROUP_ROUNDS).contains(&max_rounds) {
            return Err(GroupError::new(
                GroupErrorCode::InvalidRounds,
                format!("round limit {max_rounds} is outside 1..={MAX_GROUP_ROUNDS}"),
            ));
        }
        for (index, member) in members.iter().enumerate() {
            if members[..index].iter().any(|other| other.id == member.id) {
                return Err(GroupError::new(
                    GroupErrorCode::DuplicateMember,
                    format!("member {} appears twice", member.id),
                ));
            }
        }
        Ok(Self {
            id,
            state: GroupState::Lobby,
            round: 0,
            max_rounds,
            members,
            cursor: 0,
            messages: Vec::new(),
            next_sequence: 0,
            dropped: 0,
        })
    }

    /// 房间的 id。
    #[must_use]
    pub const fn id(&self) -> &GroupId {
        &self.id
    }

    /// 房间处于其生命周期的哪个阶段。
    #[must_use]
    pub const fn state(&self) -> GroupState {
        self.state
    }

    /// 当前回合：开始前为 `0`，之后为 `1..=max_rounds`。
    #[must_use]
    pub const fn round(&self) -> u32 {
        self.round
    }

    /// 构建房间时设定的回合上限。
    #[must_use]
    pub const fn max_rounds(&self) -> u32 {
        self.max_rounds
    }

    /// 成员列表，按加入顺序。
    #[must_use]
    pub fn members(&self) -> &[GroupMember] {
        &self.members
    }

    /// 一名成员，如果房间中有的话。
    #[must_use]
    pub fn member(&self, id: &GroupId) -> Option<&GroupMember> {
        self.members.iter().find(|member| member.id == *id)
    }

    /// 当前可以发言的成员数。
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.members
            .iter()
            .filter(|member| member.state == MemberState::Active)
            .count()
    }

    /// 轮到谁，房间未在对话时为 `None`。
    #[must_use]
    pub fn current_speaker(&self) -> Option<&GroupId> {
        if self.state != GroupState::Talking {
            return None;
        }
        self.members.get(self.cursor).map(GroupMember::id)
    }

    /// 房间仍保留的消息，最旧的在前。
    #[must_use]
    pub fn messages(&self) -> &[GroupMessage] {
        &self.messages
    }

    /// 房间保留的消息数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// 房间是否没有任何消息。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// 为保持在 [`MAX_GROUP_MESSAGES`] 之内而被淘汰的消息数。
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// 最近被接受的一条消息。
    #[must_use]
    pub fn last_message(&self) -> Option<&GroupMessage> {
        self.messages.last()
    }

    /// 在房间仍处于等候厅时添加一名成员。
    ///
    /// # 错误
    ///
    /// 对话已结束时返回 [`GroupErrorCode::GroupFinished`]，
    /// 已开始后返回 [`GroupErrorCode::NotLobby`]，id 已被占用时返回
    /// [`GroupErrorCode::DuplicateMember`]，房间已满时返回 [`GroupErrorCode::TooManyMembers`]。
    pub fn join(&mut self, member: GroupMember) -> Result<(), GroupError> {
        if self.state == GroupState::Finished {
            return Err(GroupError::new(
                GroupErrorCode::GroupFinished,
                "the conversation is over",
            ));
        }
        if self.state != GroupState::Lobby {
            return Err(GroupError::new(
                GroupErrorCode::NotLobby,
                format!("room is {}", self.state.as_str()),
            ));
        }
        if self.members.iter().any(|other| other.id == member.id) {
            return Err(GroupError::new(
                GroupErrorCode::DuplicateMember,
                format!("member {} already joined", member.id),
            ));
        }
        if self.members.len() >= MAX_GROUP_MEMBERS {
            return Err(GroupError::new(
                GroupErrorCode::TooManyMembers,
                format!("room holds {MAX_GROUP_MEMBERS} members"),
            ));
        }
        self.members.push(member);
        Ok(())
    }

    /// 开启对话，并把第一回合交给第一个活跃成员。
    ///
    /// # 错误
    ///
    /// 对话已结束时返回 [`GroupErrorCode::GroupFinished`]，
    /// 已开始时返回 [`GroupErrorCode::NotLobby`]，可发言成员少于
    /// [`MIN_GROUP_ACTIVE_MEMBERS`] 时返回 [`GroupErrorCode::TooFewMembers`]。
    /// 被拒绝的 start 会让房间留在等候厅。
    pub fn start(&mut self) -> Result<(), GroupError> {
        if self.state == GroupState::Finished {
            return Err(GroupError::new(
                GroupErrorCode::GroupFinished,
                "the conversation is over",
            ));
        }
        if self.state != GroupState::Lobby {
            return Err(GroupError::new(
                GroupErrorCode::NotLobby,
                format!("room is {}", self.state.as_str()),
            ));
        }
        let active = self.active_count();
        if active < MIN_GROUP_ACTIVE_MEMBERS {
            return Err(GroupError::new(
                GroupErrorCode::TooFewMembers,
                format!("{active} active members, need {MIN_GROUP_ACTIVE_MEMBERS}"),
            ));
        }
        let Some(first) = first_active(&self.members) else {
            return Err(GroupError::new(
                GroupErrorCode::TooFewMembers,
                "no member may speak",
            ));
        };
        self.state = GroupState::Talking;
        self.round = 1;
        self.cursor = first;
        Ok(())
    }

    /// 为当前该发言的成员发布一条消息。
    ///
    /// 检查以冻结的顺序执行，并在第一处失败时停止：
    ///
    /// 1. 房间正在对话——[`GroupErrorCode::NotTalking`]；
    /// 2. 发言者是房间成员——[`GroupErrorCode::UnknownMember`]；
    /// 3. 发言者未离开——[`GroupErrorCode::MemberLeft`]；
    /// 4. 发言者未被禁言——[`GroupErrorCode::MemberMuted`]；
    /// 5. 轮到发言者——[`GroupErrorCode::NotYourTurn`]；
    /// 6. 文本通过 [`check_text`]——[`GroupErrorCode::EmptyText`]、
    ///    [`GroupErrorCode::FieldTooLong`]、[`GroupErrorCode::ControlCharacter`] 或
    ///    [`GroupErrorCode::ForbiddenMarkup`]。
    ///
    /// # 错误
    ///
    /// 以上任一错误码。被拒绝的 post 会让房间保持原样：同样的消息、同样的回合、
    /// 同样的游标。
    pub fn post(
        &mut self,
        speaker: &GroupId,
        tick: Tick,
        text: impl Into<String>,
    ) -> Result<(), GroupError> {
        if self.state != GroupState::Talking {
            return Err(GroupError::new(
                GroupErrorCode::NotTalking,
                format!("room is {}", self.state.as_str()),
            ));
        }
        let Some(index) = self.members.iter().position(|member| member.id == *speaker) else {
            return Err(GroupError::new(
                GroupErrorCode::UnknownMember,
                format!("{speaker} is not in the room"),
            ));
        };
        let member_state = self.members[index].state;
        if member_state == MemberState::Left {
            return Err(GroupError::new(
                GroupErrorCode::MemberLeft,
                format!("{speaker} has left the room"),
            ));
        }
        if member_state == MemberState::Muted {
            return Err(GroupError::new(
                GroupErrorCode::MemberMuted,
                format!("{speaker} is muted"),
            ));
        }
        if index != self.cursor {
            return Err(GroupError::new(
                GroupErrorCode::NotYourTurn,
                format!("{speaker} is not the current speaker"),
            ));
        }
        let text = text.into();
        check_text(
            "message",
            &text,
            MAX_GROUP_TEXT_BYTES,
            GroupErrorCode::EmptyText,
        )?;
        if self.messages.len() >= MAX_GROUP_MESSAGES {
            self.messages.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        let message = GroupMessage {
            seq: self.next_sequence,
            tick,
            round: self.round,
            speaker: speaker.clone(),
            text,
        };
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.messages.push(message);
        self.advance_turn();
        Ok(())
    }

    /// 禁言一名成员。禁言当前发言者会把回合传递下去。
    ///
    /// # 错误
    ///
    /// 对话已结束时返回 [`GroupErrorCode::GroupFinished`]，
    /// 房间中没有该 id 时返回 [`GroupErrorCode::UnknownMember`]，
    /// 成员已离开时返回 [`GroupErrorCode::MemberLeft`]。禁言一个已被禁言的成员
    /// 会成功且不改变任何东西。
    pub fn mute(&mut self, id: &GroupId) -> Result<(), GroupError> {
        self.require_open()?;
        let Some(index) = self.members.iter().position(|member| member.id == *id) else {
            return Err(GroupError::new(
                GroupErrorCode::UnknownMember,
                format!("{id} is not in the room"),
            ));
        };
        if self.members[index].state == MemberState::Left {
            return Err(GroupError::new(
                GroupErrorCode::MemberLeft,
                format!("{id} has left the room"),
            ));
        }
        self.members[index].state = MemberState::Muted;
        if self.state == GroupState::Talking && index == self.cursor {
            self.advance_turn();
        }
        Ok(())
    }

    /// 让一名被禁言的成员重新可以发言。
    ///
    /// # 错误
    ///
    /// 对话已结束时返回 [`GroupErrorCode::GroupFinished`]，
    /// 房间中没有该 id 时返回 [`GroupErrorCode::UnknownMember`]，
    /// 成员已离开时返回 [`GroupErrorCode::MemberLeft`]。解除一个活跃成员的禁言
    /// 会成功且不改变任何东西——它不会移动游标。
    pub fn unmute(&mut self, id: &GroupId) -> Result<(), GroupError> {
        self.require_open()?;
        let Some(index) = self.members.iter().position(|member| member.id == *id) else {
            return Err(GroupError::new(
                GroupErrorCode::UnknownMember,
                format!("{id} is not in the room"),
            ));
        };
        if self.members[index].state == MemberState::Left {
            return Err(GroupError::new(
                GroupErrorCode::MemberLeft,
                format!("{id} has left the room"),
            ));
        }
        self.members[index].state = MemberState::Active;
        Ok(())
    }

    /// 永久移除一名成员。发言者离开会把回合传递下去。
    ///
    /// # 错误
    ///
    /// 对话已结束时返回 [`GroupErrorCode::GroupFinished`]，
    /// 房间中没有该 id 时返回 [`GroupErrorCode::UnknownMember`]。一个已经离开的成员
    /// 会成功且不改变任何东西。
    pub fn leave(&mut self, id: &GroupId) -> Result<(), GroupError> {
        self.require_open()?;
        let Some(index) = self.members.iter().position(|member| member.id == *id) else {
            return Err(GroupError::new(
                GroupErrorCode::UnknownMember,
                format!("{id} is not in the room"),
            ));
        };
        self.members[index].state = MemberState::Left;
        if self.state == GroupState::Talking && index == self.cursor {
            self.advance_turn();
        }
        Ok(())
    }

    /// 结束对话。
    ///
    /// 返回房间是否发生变化：关闭一个已结束的房间是空操作，返回 `false`。
    pub fn close(&mut self) -> bool {
        if self.state.is_terminal() {
            return false;
        }
        self.state = GroupState::Finished;
        true
    }

    /// 对已结束房间的变更调用予以拒绝，且在此之前不允许它改动任何东西。
    fn require_open(&self) -> Result<(), GroupError> {
        if self.state.is_terminal() {
            return Err(GroupError::new(
                GroupErrorCode::GroupFinished,
                "the conversation is over",
            ));
        }
        Ok(())
    }

    /// 把回合传递给下一个活跃成员，开启新回合或结束房间。
    fn advance_turn(&mut self) {
        if let Some(next) = next_active(&self.members, self.cursor) {
            self.cursor = next;
            return;
        }
        let Some(first) = first_active(&self.members) else {
            self.state = GroupState::Finished;
            return;
        };
        let next_round = self.round.saturating_add(1);
        if next_round > self.max_rounds {
            self.state = GroupState::Finished;
        } else {
            self.round = next_round;
            self.cursor = first;
        }
    }
}
