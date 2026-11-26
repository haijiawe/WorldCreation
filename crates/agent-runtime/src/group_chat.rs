//! Group conversation as a state machine: who is in the room, whose turn it is, and a bounded ring
//! of what was said, for CAP-078 (`聊天、群聊`, agent side).
//!
//! # What this module is
//!
//! A [`GroupChat`] is a room with up to [`MAX_GROUP_MEMBERS`] members, a turn order, a round counter
//! and a bounded log of [`GroupMessage`]s. [`GroupChat::start`] opens the conversation,
//! [`GroupChat::post`] records one line per turn, and [`GroupChat::mute`],
//! [`GroupChat::unmute`] and [`GroupChat::leave`] change who may speak next.
//!
//! The old implementation was two React components (`ChatSetup.tsx`, `GroupChatRoom.tsx`): a form
//! that picked participants and a room that rendered turns. The UI stays with the desktop app. What
//! moves here is the part a UI must not own, because it is the part that decides who gets to speak.
//!
//! # The one rule: this module decides, its caller acts
//!
//! `agent-runtime` is `io_free` (see `docs/dependency-rules.json`), so nothing here reads a clock,
//! a file, a socket or an environment variable. That is the boundary, not a gap:
//!
//! * **Time is a parameter.** [`GroupChat::post`] takes the [`Tick`] its caller observed, so the
//!   same post sequence always stamps the same messages on a replay.
//! * **Speaking is not a decision.** A stored [`GroupMessage`] is text the caller produced (or got
//!   from a model) and handed in; this module never generates a line, never picks a participant to
//!   speak and never asks a model who should answer. It only decides *whether* the line may be
//!   recorded and *who is next*.
//! * **Transport is the caller's job.** Broadcasting, streaming and rendering belong to the caller.
//!
//! # Determinism
//!
//! Turn order is the join order of the members, filtered to those still [`MemberState::Active`] and
//! starting at the current cursor — no hash map, no random pick and no clock. Two rooms built by the
//! same sequence of calls hold the same messages in the same order with the same sequence numbers.
//! Message [`GroupMessage::seq`] is a monotonic counter that survives eviction, so a caller can tell
//! a gap from a duplicate.
//!
//! # Bounded, and the bound is visible
//!
//! At most [`MAX_GROUP_MESSAGES`] messages are kept. A longer conversation evicts its **oldest**
//! message and counts the loss in [`GroupChat::dropped`]: the room's memory is bounded, and what was
//! lost is a number the caller can report instead of a silent hole. Rounds are bounded too
//! ([`MAX_GROUP_ROUNDS`]): when the last round ends the room moves to [`GroupState::Finished`] by
//! itself instead of running forever.
//!
//! # Refusal before the room changes
//!
//! Every refusal is one variant of [`GroupErrorCode`] (17 codes) and every mutating call checks the
//! room's state before it changes anything, so a refused call leaves the room exactly as it was —
//! same messages, same round, same cursor. The check order of [`GroupChat::post`] is frozen and
//! observable: state, then membership, then whether the member left, then whether they are muted,
//! then whether it is their turn, then the text. A muted member who is also out of turn is told they
//! are muted.
//!
//! # Deliberate gaps (recorded, not hidden)
//!
//! * **No player or system role.** The old room distinguished the player, NPCs and a `system`
//!   speaker. Who is a player is a world-model question; a system notice is a caller-side message
//!   the caller can post as a member named for the purpose.
//! * **No gossip or target.** The old form had `target_id` and a gossip mode. Both are prompt
//!   shaping, which belongs to the caller that builds the model request.
//! * **No model call.** Generating the line is the caller's act; this module only admits it.
//! * **No persistence.** The room is a value the caller owns.

use std::fmt;

use world_domain::Tick;

use crate::importer::{ImportFinding, scan};

/// Most members one room may hold.
pub const MAX_GROUP_MEMBERS: usize = 16;

/// Most rounds one conversation may run.
pub const MAX_GROUP_ROUNDS: u32 = 64;

/// Most messages one room keeps before evicting the oldest.
pub const MAX_GROUP_MESSAGES: usize = 256;

/// Longest room or member identifier, in bytes.
pub const MAX_GROUP_ID_BYTES: usize = 64;

/// Longest member name, in bytes.
pub const MAX_GROUP_NAME_BYTES: usize = 64;

/// Longest message text, in bytes.
pub const MAX_GROUP_TEXT_BYTES: usize = 1_024;

/// The fewest active members a conversation needs to start.
pub const MIN_GROUP_ACTIVE_MEMBERS: usize = 2;

/// The closed set of group-chat failures.
///
/// Every variant has a stable spelling ([`Self::as_str`]) so a UI, a report and a test assertion can
/// name the same failure, and nothing here is a free-text message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupErrorCode {
    /// A room or member id is empty, too long, or outside `[a-z0-9][a-z0-9_-]*`.
    InvalidId,
    /// A member name is empty or whitespace.
    EmptyName,
    /// The room already holds [`MAX_GROUP_MEMBERS`] members.
    TooManyMembers,
    /// The room has fewer than [`MIN_GROUP_ACTIVE_MEMBERS`] active members.
    TooFewMembers,
    /// Two members share an id.
    DuplicateMember,
    /// The room does not hold that member.
    UnknownMember,
    /// The member has left the room.
    MemberLeft,
    /// The member is muted.
    MemberMuted,
    /// The room is not in its lobby, so the change is not allowed.
    NotLobby,
    /// The room is not talking, so there is no turn to take.
    NotTalking,
    /// It is another member's turn.
    NotYourTurn,
    /// The conversation's round limit is zero or above [`MAX_GROUP_ROUNDS`].
    InvalidRounds,
    /// A message is empty or whitespace.
    EmptyText,
    /// A message is longer than [`MAX_GROUP_TEXT_BYTES`].
    FieldTooLong,
    /// A message carries a control character or a bidi override.
    ControlCharacter,
    /// A message carries active markup or a suspicious URI shape.
    ForbiddenMarkup,
    /// The conversation is over.
    GroupFinished,
}

impl GroupErrorCode {
    /// Every variant, in declaration order.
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

    /// The stable lowercase name stored in reports and shown in the UI.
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

/// One group-chat failure: a closed code and a bounded detail.
///
/// The detail names the member, the field or the count — never the offending message text, because
/// a conversation line must not become an error string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupError {
    code: GroupErrorCode,
    detail: String,
}

impl GroupError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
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

    /// The code.
    #[must_use]
    pub const fn code(&self) -> GroupErrorCode {
        self.code
    }

    /// The detail.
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

/// Validate one identifier's alphabet and length.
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

/// Validate one text field: non-blank, bounded, and free of the crate's hard import findings.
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

/// A validated room or member identifier.
///
/// Alphabet: `[a-z0-9][a-z0-9_-]*`, 1 to [`MAX_GROUP_ID_BYTES`] bytes. There is no unchecked
/// constructor, so every `GroupId` that exists is valid and the room never has to re-check one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(String);

impl GroupId {
    /// Validate and wrap an id.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::InvalidId`] when the text is empty, too long, or carries a byte outside the
    /// alphabet.
    pub fn new(raw: impl Into<String>) -> Result<Self, GroupError> {
        check_identifier("group id", raw.into()).map(Self)
    }

    /// The id as text.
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

/// Whether a member may speak right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemberState {
    /// In the room and may take a turn.
    Active,
    /// In the room but not allowed to speak.
    Muted,
    /// Out of the room for good.
    Left,
}

impl MemberState {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 3] = [Self::Active, Self::Muted, Self::Left];

    /// The stable lowercase name stored in reports and shown in the UI.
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

/// Where the room is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupState {
    /// Members are being gathered; nobody has spoken.
    Lobby,
    /// Rounds are running and members are taking turns.
    Talking,
    /// The conversation is over and cannot be reopened.
    Finished,
}

impl GroupState {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 3] = [Self::Lobby, Self::Talking, Self::Finished];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lobby => "lobby",
            Self::Talking => "talking",
            Self::Finished => "finished",
        }
    }

    /// Whether the room will change again.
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

/// One member of a room, already validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMember {
    id: GroupId,
    name: String,
    state: MemberState,
}

impl GroupMember {
    /// Validate and build an active member.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::EmptyName`] when the name is blank, [`GroupErrorCode::FieldTooLong`] when it
    /// is longer than [`MAX_GROUP_NAME_BYTES`], and [`GroupErrorCode::ControlCharacter`] or
    /// [`GroupErrorCode::ForbiddenMarkup`] when it carries a hard import finding.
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

    /// The member's id.
    #[must_use]
    pub const fn id(&self) -> &GroupId {
        &self.id
    }

    /// The member's display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the member may speak right now.
    #[must_use]
    pub const fn state(&self) -> MemberState {
        self.state
    }
}

/// One message the room accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMessage {
    seq: u64,
    tick: Tick,
    round: u32,
    speaker: GroupId,
    text: String,
}

impl GroupMessage {
    /// The monotonic sequence number, which survives eviction.
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// The tick the caller posted it at.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// The round it was said in.
    #[must_use]
    pub const fn round(&self) -> u32 {
        self.round
    }

    /// Who said it.
    #[must_use]
    pub const fn speaker(&self) -> &GroupId {
        &self.speaker
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The index of the next active member after `after`, if any.
fn next_active(members: &[GroupMember], after: usize) -> Option<usize> {
    members
        .iter()
        .enumerate()
        .skip(after.saturating_add(1))
        .find(|(_, member)| member.state == MemberState::Active)
        .map(|(index, _)| index)
}

/// The index of the first active member, if any.
fn first_active(members: &[GroupMember]) -> Option<usize> {
    members
        .iter()
        .position(|member| member.state == MemberState::Active)
}

/// A group conversation: members, rounds, turns and a bounded log of what was said.
///
/// The room is a plain value the caller owns. It starts in [`GroupState::Lobby`] with no messages
/// and stays closed to speaking until [`GroupChat::start`] admits it, which needs at least
/// [`MIN_GROUP_ACTIVE_MEMBERS`] active members.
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
    /// Build a room in its lobby.
    ///
    /// # Errors
    ///
    /// * [`GroupErrorCode::TooFewMembers`] when `members` is empty;
    /// * [`GroupErrorCode::TooManyMembers`] when it holds more than [`MAX_GROUP_MEMBERS`];
    /// * [`GroupErrorCode::DuplicateMember`] when two members share an id;
    /// * [`GroupErrorCode::InvalidRounds`] when `max_rounds` is zero or above [`MAX_GROUP_ROUNDS`].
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

    /// The room's id.
    #[must_use]
    pub const fn id(&self) -> &GroupId {
        &self.id
    }

    /// Where the room is in its life.
    #[must_use]
    pub const fn state(&self) -> GroupState {
        self.state
    }

    /// The current round: `0` before the start, then `1..=max_rounds`.
    #[must_use]
    pub const fn round(&self) -> u32 {
        self.round
    }

    /// The round limit the room was built with.
    #[must_use]
    pub const fn max_rounds(&self) -> u32 {
        self.max_rounds
    }

    /// The members, in join order.
    #[must_use]
    pub fn members(&self) -> &[GroupMember] {
        &self.members
    }

    /// One member, if the room holds it.
    #[must_use]
    pub fn member(&self, id: &GroupId) -> Option<&GroupMember> {
        self.members.iter().find(|member| member.id == *id)
    }

    /// How many members may speak right now.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.members
            .iter()
            .filter(|member| member.state == MemberState::Active)
            .count()
    }

    /// Whose turn it is, or `None` when the room is not talking.
    #[must_use]
    pub fn current_speaker(&self) -> Option<&GroupId> {
        if self.state != GroupState::Talking {
            return None;
        }
        self.members.get(self.cursor).map(GroupMember::id)
    }

    /// The messages the room still keeps, oldest first.
    #[must_use]
    pub fn messages(&self) -> &[GroupMessage] {
        &self.messages
    }

    /// How many messages the room keeps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Whether the room holds no message.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// How many messages were evicted to stay inside [`MAX_GROUP_MESSAGES`].
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The most recently accepted message.
    #[must_use]
    pub fn last_message(&self) -> Option<&GroupMessage> {
        self.messages.last()
    }

    /// Add a member while the room is still a lobby.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::GroupFinished`] when the conversation is over,
    /// [`GroupErrorCode::NotLobby`] once it has started, [`GroupErrorCode::DuplicateMember`] when the
    /// id is taken and [`GroupErrorCode::TooManyMembers`] when the room is full.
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

    /// Open the conversation and hand the first turn to the first active member.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::GroupFinished`] when the conversation is over,
    /// [`GroupErrorCode::NotLobby`] when it already started, and
    /// [`GroupErrorCode::TooFewMembers`] when fewer than [`MIN_GROUP_ACTIVE_MEMBERS`] members may
    /// speak. A refused start leaves the room in its lobby.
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

    /// Post one message for the member whose turn it is.
    ///
    /// The checks run in a frozen order and stop at the first failure:
    ///
    /// 1. the room is talking — [`GroupErrorCode::NotTalking`];
    /// 2. the speaker is a member — [`GroupErrorCode::UnknownMember`];
    /// 3. the speaker has not left — [`GroupErrorCode::MemberLeft`];
    /// 4. the speaker is not muted — [`GroupErrorCode::MemberMuted`];
    /// 5. it is the speaker's turn — [`GroupErrorCode::NotYourTurn`];
    /// 6. the text passes [`check_text`] — [`GroupErrorCode::EmptyText`],
    ///    [`GroupErrorCode::FieldTooLong`], [`GroupErrorCode::ControlCharacter`] or
    ///    [`GroupErrorCode::ForbiddenMarkup`].
    ///
    /// # Errors
    ///
    /// Any of the codes above. A refused post leaves the room untouched: same messages, same round,
    /// same cursor.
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

    /// Mute a member. Muting the current speaker passes the turn on.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::GroupFinished`] when the conversation is over,
    /// [`GroupErrorCode::UnknownMember`] when the room does not hold the id and
    /// [`GroupErrorCode::MemberLeft`] when the member already left. Muting a member who is already
    /// muted succeeds and changes nothing.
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

    /// Let a muted member speak again.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::GroupFinished`] when the conversation is over,
    /// [`GroupErrorCode::UnknownMember`] when the room does not hold the id and
    /// [`GroupErrorCode::MemberLeft`] when the member already left. Unmuting an active member
    /// succeeds and changes nothing — it does not move the cursor.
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

    /// Remove a member for good. A speaker who leaves passes the turn on.
    ///
    /// # Errors
    ///
    /// [`GroupErrorCode::GroupFinished`] when the conversation is over and
    /// [`GroupErrorCode::UnknownMember`] when the room does not hold the id. A member who already
    /// left succeeds and changes nothing.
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

    /// End the conversation.
    ///
    /// Returns whether the room changed: closing a finished room is a no-op that returns `false`.
    pub fn close(&mut self) -> bool {
        if self.state.is_terminal() {
            return false;
        }
        self.state = GroupState::Finished;
        true
    }

    /// Refuse a mutating call on a finished room, before it can change anything.
    fn require_open(&self) -> Result<(), GroupError> {
        if self.state.is_terminal() {
            return Err(GroupError::new(
                GroupErrorCode::GroupFinished,
                "the conversation is over",
            ));
        }
        Ok(())
    }

    /// Pass the turn to the next active member, opening a new round or finishing the room.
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
