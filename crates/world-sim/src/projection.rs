//! 只读投影类型与回放指纹。
//!
//! 本模块刻意只含**类型**——把这些值序列化
//! 为面向应用的契约属于 `app-api`。这里存在的是双方
//! 一致同意的词汇，外加 [`state_hash`]，即用于
//! 回放比较与快照 payload 哈希的唯一指纹。
//!
//! 投影页是某个 [`Revision`] 下某个视图的快照：
//!
//! * `revision` 是读取这些行时所处的版本；
//! * `reset` 告诉调用方其游标已过期，本页是完整刷新
//!   而不是续页；
//! * 视图没有更多行时 `next_cursor` 为 `None`。
//!
//! 游标对客户端是不透明的：除了“从哪里继续”，它们不携带任何世界语义。
//! continue".

use serde::{Deserialize, Serialize};
use world_domain::{
    BasisPoints, EntityId, EventActor, EventSequence, KindId, Revision, Tick, WorldId,
};

use crate::state::WorldState;

/// 客户端可分页读取的只读视图。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionView {
    /// 汇总整个世界的一行。
    WorldOverview,
    /// 每个 being 一行。
    BeingList,
    /// 每条已提交事件一行，最新的在最后。
    EventFeed,
}

impl ProjectionView {
    /// 全部视图，按契约列出的顺序。
    pub const ALL: [Self; 3] = [Self::WorldOverview, Self::BeingList, Self::EventFeed];

    /// 视图的稳定 wire 名称。
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::WorldOverview => "world_overview",
            Self::BeingList => "being_list",
            Self::EventFeed => "event_feed",
        }
    }
}

/// 用于分页读取投影的不透明续页令牌。
///
/// 所包裹的数字是当前版本中的行偏移。客户端必须把它当作
/// 不透明：如何解释是投影层的事务。
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct ProjectionCursor(pub u64);

/// 某一固定版本下的一页投影。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectionPage {
    /// 读取这些行时所处的版本。
    pub revision: Revision,
    /// 调用方游标已过期且本页为完整刷新时为 `true`。
    pub reset: bool,
    /// 本页的各行。
    pub rows: Vec<ProjectionRow>,
    /// 继续的位置；视图已耗尽时为 `None`。
    pub next_cursor: Option<ProjectionCursor>,
}

impl ProjectionPage {
    /// 在 `revision` 处创建一个非重置的空页。
    #[must_use]
    pub const fn empty(revision: Revision) -> Self {
        Self {
            revision,
            reset: false,
            rows: Vec::new(),
            next_cursor: None,
        }
    }
}

/// 投影页的一行。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionRow {
    /// [`ProjectionView::WorldOverview`] 的一行。
    WorldOverview(WorldOverviewRow),
    /// [`ProjectionView::BeingList`] 的一行。
    Being(BeingRow),
    /// [`ProjectionView::EventFeed`] 的一行。
    Event(EventRow),
}

/// 整个世界的摘要。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WorldOverviewRow {
    /// 世界的身份。
    pub world_id: WorldId,
    /// 世界的显示名。
    pub name: String,
    /// 当前逻辑 tick。
    pub tick: Tick,
    /// 当前版本。
    pub revision: Revision,
    /// 仍然存活的 being 数量。
    pub alive_beings: u32,
    /// 世界已知的位置数量。
    pub locations: u32,
    /// 已提交事件的数量。
    pub events: u64,
}

/// 列表中的一个 being。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BeingRow {
    /// being 身份。
    pub id: EntityId,
    /// 显示名。
    pub name: String,
    /// 当前位置。
    pub location: EntityId,
    /// 饥饿值，按基点。
    pub hunger: BasisPoints,
    /// 精力，按基点。
    pub energy: BasisPoints,
    /// 该 being 是否存活。
    pub alive: bool,
}

/// 事件流中的一个已提交事件。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    /// 事件的序号。
    pub sequence: EventSequence,
    /// 事件提交所在的 tick。
    pub tick: Tick,
    /// 事件种类。
    pub kind: KindId,
    /// 事件所涉及的实体。
    pub subject: EntityId,
    /// 引起该事件的行动者。
    pub actor: EventActor,
}

/// 以 `blake3(postcard(state))` 对 `state` 取指纹。
///
/// 这是回放指纹：同一输入两次运行得到相同值，即说明它们产出了
/// 逐字节相同的历史。它也是快照层哈希进 `payload_hash` 的字节，
/// 因此快照与运行中的世界保持一致。
///
/// # Panics
///
/// 只有当 postcard 无法编码该状态时才会 panics。 [`WorldState`] 的每个字段都是
/// 普通整数、字符串、映射、序列或它们的嵌套结构，因此编码进
/// 可增长缓冲区实际上没有失败情形。必须不 panic 的调用方应改用
/// [`try_state_hash`].
#[must_use]
pub fn state_hash(state: &WorldState) -> [u8; 32] {
    try_state_hash(state).expect("postcard encoding of WorldState cannot fail")
}

/// [`state_hash`] 的可失败形式。
///
/// # Errors
///
/// postcard 拒绝该状态时返回 codec 失败，这表示 `Serialize`
/// 实现坏了，而不是数据有问题。
pub fn try_state_hash(state: &WorldState) -> Result<[u8; 32], world_store::CodecError> {
    let bytes = world_store::Codec::Postcard.serialize(state)?;
    Ok(*blake3::hash(&bytes).as_bytes())
}
