//! 投影查询用例：世界页面唯一的只读入口。
//!
//! 线缆契约由 `jobs/JOB-0004-simulation-slice/contract.md` §5.3（"投影查询契约"）和
//! `docs/07-studio-ui-and-projection.md` §4 冻结。本模块拥有 DTO、分页逻辑和错误映射；宿主负责实现
//! [`WorldCatalog`] 并接好 Tauri 命令，所以这里不会出现 SQLite 驱动、会话或 Tauri 类型。
//!
//! # 契约规则及其执行位置
//!
//! | §5.3 规则 | 执行者 |
//! | --- | --- |
//! | 1. 请求总是指明 `world_id` | `validate_world_id` |
//! | 2. `limit` 缺省为 100、上限 500；超出即 `INVALID_ARGUMENT` | `effective_limit` |
//! | 3. 单一分页信封；每个 u64 都是十进制字符串 | [`ProjectionPage`]、[`ProjectionRow`] |
//! | 4. `rows` 是唯一的行载体 | [`ProjectionPage::rows`] |
//! | 5. 缺省的 `next_cursor` 序列化为 `null`，绝不省略 | [`ProjectionPage::next_cursor`] |
//! | 6. 只有提供了游标时 `reset` 才可为 `true` | `build_page` 各调用点 |
//! | 7. `BACKPRESSURE` 绝不使游标失效；`STALE_REVISION` 会使游标失效并重置 | `decode_cursor`、`stale_revision_error` |
//! | 8. 超过 256 KiB 的一页即 `PROJECTION_PAYLOAD_TOO_LARGE`，绝不截断 | `enforce_payload_budget` |
//! | 9. `event_feed` 由服务器按 `(tick desc, sequence desc)` 排序 | `event_page` |
//! | 10. 本批次 `projection_hash` 恒为 `null` | [`ProjectionPage::projection_hash`] |
//! | 11. `list_worlds` | [`list_worlds`] |
//!
//! # 线缆上的 u64
//!
//! 每个 `u64` 字段有意写成十进制 [`String`]：JavaScript 的 `number` 在 2^53 以上会静默
//! 舍入，而目标世界会运行十万个 tick。这些字段在文档里写的是 `u64`（或领域 newtype 的原始值），
//! 在类型里却是十进制字符串。`u32`/`i32` 计数器与基点仍保持 JSON 数字，
//! 因为它们远低于精度上限。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use world_domain::{EntityId, EventActor, EventEnvelope, EventSequence, Revision, Tick, WorldId};
use world_sim::state::{Being, WorldState};

use crate::error::{ApiError, ErrorCode};

/// 已经不在内存里、但还该翻得到的历史（JOB-0090）。
///
/// 投影本身是纯函数：它只读 `state`，不碰磁盘。归档是文件，所以要翻更老的历史时由宿主
/// 把这个口子递进来。默认没有（[`projection_query`] 就不带），那时的世界照旧只翻活日志。
///
/// 实现者只需要回答一个问题：给定一个起点，往前（更老的方向）最多取多少条。返回的行必须
/// 按 `(tick desc, sequence desc)` 排好，和活日志同序，拼接处才不会错位。
pub trait EventHistory {
    /// 取 `before` **之前**（严格更老）的至多 `limit` 条，降序返回。
    ///
    /// `before` 是 `None` 时表示「从最新的往回取」。取不到就返回空，不是错误。
    ///
    /// # 错误
    ///
    /// 只有归档本身坏了才报错（魔数、版本、链对不上、文件被截断）。调用方应把它当内部
    /// 错误报出去，而不是悄悄少给几行——少给的历史看起来和「历史到此为止」一模一样。
    fn older_than(
        &mut self,
        before: Option<(u64, u32)>,
        limit: usize,
    ) -> Result<Vec<world_store::archive::ArchivedEvent>, world_store::archive::ArchiveError>;
}

/// 归档文件自己就是最直接的实现：格式 v2 的块索引让一次翻页只碰一两块。
impl EventHistory for world_store::archive::ArchiveFile {
    fn older_than(
        &mut self,
        before: Option<(u64, u32)>,
        limit: usize,
    ) -> Result<Vec<world_store::archive::ArchivedEvent>, world_store::archive::ArchiveError> {
        // 显式写全路径：trait 方法与固有方法同名，不然会绕回自己。
        world_store::archive::ArchiveFile::page_before(self, before, limit)
    }
}

/// 一页编码后的最大字节数：256 KiB（§5.3 规则 8）。
pub const MAX_PAGE_BYTES: usize = 256 * 1024;

/// 请求省略 `limit` 时使用的值（§5.3 规则 2）。
pub const DEFAULT_LIMIT: u32 = 100;

/// 允许的最大 `limit`（§5.3 规则 2）。更大的值即 `INVALID_ARGUMENT`。
pub const MAX_LIMIT: u32 = 500;

/// `PROJECTION_PAYLOAD_TOO_LARGE` 告知调用方应缩小到的页面大小（§5.3 规则 8）。
pub const SHRINK_STEPS: [u32; 3] = [25, 10, 5];

/// 调用方无法提供关联 id 时使用的关联 id。
///
/// [`projection_query`] 接受冻结的 §5.3 请求形状，其中没有
/// `correlation_id` 字段，所以 Tauri 层应带上该命令记录的 id 调用
/// [`projection_query_with_correlation_id`]。纯入口点则盖上这个常量而非虚构随机值，
/// 这样投影错误仍能追溯到该命令，而不是一个假的请求。
pub const UNBOUND_CORRELATION_ID: &str = "projection_query";

/// 编码后的游标版本前缀；带其它前缀的游标即格式错误。
const CURSOR_PREFIX: &str = "p1";

/// 世界页面可以翻页的三种视图（§5.3 的封闭表）。
///
/// 请求以 [`String`] 携带 `view`，这样未知名称会得到稳定命名的合法集合的
/// `INVALID_ARGUMENT`，而非 serde 解析失败。本枚举是解析后的形式，也是线缆名称的唯一定义处。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionView {
    /// 概括整个世界的一行。
    WorldOverview,
    /// 每个 being 一行，按 `being_id` 升序排列。
    BeingList,
    /// 每个已提交事件一行，按 `(tick desc, sequence desc)` 排序。
    EventFeed,
}

impl ProjectionView {
    /// 所有视图，按 §5.3 列出它们的顺序。
    pub const ALL: [Self; 3] = [Self::WorldOverview, Self::BeingList, Self::EventFeed];

    /// 解析视图的线缆名称。
    ///
    /// 其它任何值返回 `None`；API 层会把它变成带合法集合信息的
    /// `INVALID_ARGUMENT`。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "world_overview" => Some(Self::WorldOverview),
            "being_list" => Some(Self::BeingList),
            "event_feed" => Some(Self::EventFeed),
            _ => None,
        }
    }

    /// 视图稳定的线缆名称。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WorldOverview => "world_overview",
            Self::BeingList => "being_list",
            Self::EventFeed => "event_feed",
        }
    }

    /// 本视图来自 §5.3 表格的 `(默认, 最大)` 页面大小。
    ///
    /// 单行视图声明为 `(1, 1)`：它忽略更大的请求 `limit` 而不报错，
    /// 因为按契约缺省 `limit`（100）本就大于 1，且没有第二行可供截断。
    pub const fn page_size(self) -> (u32, u32) {
        match self {
            Self::WorldOverview => (1, 1),
            Self::BeingList | Self::EventFeed => (DEFAULT_LIMIT, MAX_LIMIT),
        }
    }
}

/// `projection_query` 的请求（§5.3 规则 1）。
///
/// `cursor` 与 `limit` 可省略或为 `null`：serde 会把缺失的 `Option` 字段映射为
/// `None`，而 API 层会套用字段上记录的默认值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectionRequest {
    /// 要投影的世界，32 位小写十六进制 id。
    ///
    /// 必需。缺失或不匹配的 id 即 `INVALID_ARGUMENT`——没有它，一页可能混入两个世界（规则 1）。
    pub world_id: String,

    /// 视图名称，取 `world_overview`、`being_list`、`event_feed` 之一。
    ///
    /// 在 API 层校验（见 [`ProjectionView::parse`]）。
    pub view: String,

    /// 上一次 `next_cursor` 的不透明续读令牌，原样使用。
    ///
    /// `null` 表示请求第一页。来自旧 revision 的游标是 `STALE_REVISION`；
    /// 格式错误的游标是 `INVALID_ARGUMENT`。
    pub cursor: Option<String>,

    /// 请求的页面大小；缺省为 [`DEFAULT_LIMIT`]，上限 [`MAX_LIMIT`]。
    ///
    /// `0` 以及大于 [`MAX_LIMIT`] 的值是 `INVALID_ARGUMENT`（规则 2）：静默截断的一页
    /// 会让 UI 误以为已看到全部。
    pub limit: Option<u32>,
}

/// 某一 revision 下投影视图的一页（§5.3 规则 3）。
///
/// 该页是一个快照：每一行都在 [`ProjectionPage::revision`] 处读取，游标只在该同一 revision 处续读。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectionPage {
    /// 这些行所属的世界，32 位小写十六进制。
    pub world_id: String,

    /// 视图名称，与请求完全一致（`world_overview` / `being_list` / `event_feed`）。
    pub view: String,

    /// 读取这些行时的 revision，为十进制字符串（u64）。
    ///
    /// 十进制字符串而非 JSON 数字：JS 的 `number` 在 2^53 以上会丢失精度。
    pub revision: String,

    /// 仅当提供的游标被更新的 revision 作废时为 `true`。
    ///
    /// 调用方此后必须丢弃手上的行，并把本页当作完整的第一页。
    /// 第一页（无游标）的 `reset` 恒为 `false`（规则 6）。
    pub reset: bool,

    /// 本页的行，按 §5.3 为该视图冻结的顺序排列（规则 4）。
    ///
    /// `rows` 是唯一的行载体：单行视图在此返回恰好一行，
    /// 而非单独的 `detail` 字段。
    pub rows: Vec<ProjectionRow>,

    /// 续读位置，视图耗尽时为 `null`（规则 5）。
    ///
    /// 不透明：原样回传为 [`ProjectionRequest::cursor`]。该字段是普通
    /// `Option` 且无 `skip_serializing_if`，所以缺省游标即 `null`。
    pub next_cursor: Option<String>,

    /// 保留给将来的内容指纹；本批次恒为 `null`（规则 10）。
    pub projection_hash: Option<String>,
}

/// [`ProjectionPage`] 的一行（§5.3 的行表）。
///
/// 线缆形状就是裸行对象——无标签、无包装：页面的
/// [`ProjectionPage::view`] 决定行类型，客户端必须用它请求的视图来解码行。
/// 该 Rust 枚举的存在，是为了让三种行类型共用一个 `rows`
/// 向量而不必借助 `serde_json::Value`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum ProjectionRow {
    /// 一行 `world_overview`。
    WorldOverview(WorldOverviewRow),
    /// 一行 `being_list`。
    Being(BeingRow),
    /// 一行 `event_feed`。
    Event(EventRow),
}

/// 世界 tick 的日历坐标，为展示预先投影。
///
/// 只携带 UI 渲染所需的四个字段；`second` 与 `is_epoch_boundary`
/// 留在服务端，因为 §5.3 的行只列出四个字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CalendarFields {
    /// 本地年份，从 1 开始。
    pub year: u32,
    /// 年内的第几天，从 0 开始。
    pub day_of_year: u16,
    /// 本地小时。
    pub hour: u8,
    /// 本地分钟。
    pub minute: u8,
}

/// 唯一的 `world_overview` 行（§5.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldOverviewRow {
    /// 世界 id，32 位小写十六进制。
    pub world_id: String,
    /// 世界的显示名。
    pub name: String,
    /// 当前 tick，为十进制字符串（u64）。
    pub tick: String,
    /// 当前 revision，为十进制字符串（u64）。
    pub revision: String,
    /// 世界中 being 的数量，含已故。
    pub being_count: u32,
    /// 仍存活的 being 数量。
    pub alive_count: u32,
    /// 世界已知地点的数量。
    pub location_count: u32,
    /// 当前 tick 投影到世界时钟上的结果。
    pub calendar: CalendarFields,
}

/// 一行 `being_list`（§5.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BeingRow {
    /// being id，26 位大写 base32 文本。
    pub being_id: String,
    /// 显示名。
    pub name: String,
    /// 当前位置 id，26 位大写 base32 文本。
    pub location_id: String,
    /// 该地点的显示名。
    ///
    /// 当状态引用了一个它并不包含的地点时，退回 [`BeingRow::location_id`]：
    /// 线缆字段是字符串，而空的标签会让该行无法阅读，而不只是难看。
    pub location_name: String,
    /// 饥饿度，单位为基点（`0..=10_000`），JSON 数字。
    pub hunger_bp: i32,
    /// 体力，单位为基点（`0..=10_000`），JSON 数字。
    pub energy_bp: i32,
    /// 该 being 是否存活。
    pub alive: bool,
    /// 出生台账的只读投影；`census` 等没有台账的路径为 `null`。
    ///
    /// 这是 R21 追加的字段，不改变已有字段的语义；正式开局与新生儿都有台账，
    /// 只有不经过 `materialise` 的诊断状态才可能为空。
    pub birth: Option<BirthRow>,
}

/// 一行 `being_list` 里的出生台账投影（R21；R22 追加出生户号与户内人数）。
///
/// 字段是 `BirthRecord` 的只读展开，不反向写回状态；四柱顺序固定为年、月、日、时，
/// 每柱是两个汉字的干支文本。`age_days`/`age_years` 是投影时按世界历算出的派生值，
/// 不是出生记录的一部分。`household_id` 是出生户号，不是当前住址。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BirthRow {
    /// 出生日；世界日可以为负，表示早于世界纪元。
    ///
    /// 线缆上是 JSON 数字：世界日远小于 2^53，前端不需要 `BigInt`。
    #[ts(type = "number")]
    pub birth_day: i64,
    /// 本地出生小时，`0..=23`。
    pub birth_hour: u8,
    /// 本地出生分钟，`0..=59`。
    pub birth_minute: u8,
    /// 性别，`female` 或 `male`。
    pub sex: String,
    /// 父亲 id；开局既有居民为 `null`，不表示没有父亲。
    pub father_id: Option<String>,
    /// 母亲 id；开局既有居民为 `null`，不表示没有母亲。
    pub mother_id: Option<String>,
    /// 祖德，`-100..=100`；开局既有居民为 0，表示未知中性。
    pub ancestral_virtue: i16,
    /// 四柱，顺序年、月、日、时；每柱形如 `甲子`。
    pub pillars: [String; 4],
    /// 五行计数，顺序木、火、土、金、水。
    pub element_counts: [u16; 5],
    /// 投影时从出生日到当前世界日的天数。
    pub age_days: u32,
    /// 投影时按世界历算出的整岁数。
    pub age_years: u16,
    /// 出生户号；0 表示未立户。不是当前住址，也不随搬迁/婚姻改变。
    pub household_id: u32,
    /// 投影时同一出生户号下仍存活的 being 数；户号 0 为 0。
    pub household_size: u32,
    /// R24：出生户的只读摘要；户号 0 或没有台账时为 `null`。
    ///
    /// 这是从 `BirthRecord` 派生的视图，不是 `Household` 实体：没有户主变更、
    /// 婚姻、抚养或继承语义。`head_*` 只是“同户存活成员里最年长者”的推定，
    /// `current_location_*` 只是存活成员当前最常见的地点，不是住址。
    ///
    /// 装箱是为了不让 `BirthRow` 把 `ProjectionRow` 的枚举变体撑得过大；
    /// 线缆形状仍是 `HouseholdSummary | null`。
    pub household: Option<Box<HouseholdSummary>>,
}

/// 出生户的只读摘要（R24）。
///
/// 所有字段都由投影现场计算，不写回状态；同户成员优先取 `Society.households`
/// 的成员表，没有实体的旧测试/诊断状态回退到 `BirthRecord.household_id` 分组，
/// 户号 0 不参与。`member_count` 包含已死亡成员，`alive_count` 只统计
/// `Being.alive=true` 的成员；没有存活成员时 `head_*` 与 `current_location_*`
/// 都是 `None`，不伪造一个已死者当户主。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HouseholdSummary {
    /// 推定户主 id（同户存活成员中出生日最早者，平局取 being id 较小者）。
    pub head_id: Option<String>,
    /// 推定户主显示名；与 `head_id` 同时为 `None` 或同时有值。
    pub head_name: Option<String>,
    /// 推定户主整岁；户口成员都有出生台账，缺失时不猜。
    pub head_age_years: Option<u16>,
    /// 同户出生成员总数，包含已死亡成员。
    pub member_count: u32,
    /// 同户仍存活成员数。
    pub alive_count: u32,
    /// 存活成员当前最常见的地点 id；平局取地点 id 较小者。不是住址。
    pub current_location_id: Option<String>,
    /// 存活成员当前最常见的地点名；读不到名字时退回 base32 原值。
    pub current_location_name: Option<String>,
}

/// 一行 `event_feed`（§5.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventRow {
    /// 事件序号，为十进制字符串。
    ///
    /// 本批次领域类型是 `u32`，但 §5.3 将线缆类型冻结为
    /// 十进制字符串，与 `tick`/`revision` 一同处理，所以日后加宽序号不构成线缆破坏。
    pub sequence: String,
    /// 事件提交时的 tick，为十进制字符串（u64）。
    pub tick: String,
    /// 事件类型，例如 `being.contact`。
    pub kind: String,
    /// 事件所涉及的实体，26 位大写 base32 文本。
    pub subject_id: String,
    /// 这件事发生的地点或区域 id（JOB-0087），26 位 base32；写入时不属于任何地方就是 null。
    ///
    /// 值可能是一个 `Location`，也可能是一个 `Region`——事件能定位到多细就记多细。
    /// 判别方法不是猜：28 个地点的 id 集合与 12 个区域的 id 集合是同一份地理数据，
    /// 客户端用 `place_id` 查一遍即可（两类 id 的位模式不相交）。
    pub place_id: Option<String>,
    /// `place_id` 的显示名；读不到名字时退回 base32 原值，与 `being_row` 同一约定。
    ///
    /// 名字是**现在**的名字，不是事发时的名字：世界切片里地点不会改名，所以两者相同；
    /// 如果将来会改名，这里要改成"事发时的名字"，否则界面就在叙述一件没发生过的事。
    pub place_name: Option<String>,
    /// 人类可读的一行描述，由服务器渲染。
    ///
    /// §5.3 固定的是字段，而非文本：客户端必须把它当作不透明的展示文本，
    /// 不得解析。本批次由事件信封确定性地渲染 `<kind> by <actor>`（例如
    /// `being.contact by entity:CPT0...`）。
    pub summary: String,
}

/// [`list_worlds`] 列出的一个世界（§5.3 规则 11）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldSummary {
    /// 世界 id，32 位小写十六进制。
    pub world_id: String,
    /// 世界的显示名。
    pub name: String,
    /// 当前 tick，为十进制字符串（u64）。
    pub tick: String,
    /// 当前 revision，为十进制字符串（u64）。
    pub revision: String,
}

/// [`list_worlds`] 背后的存储接缝。
///
/// 宿主（拥有 SQLite 目录）实现该 trait；`app-api` 刻意对
/// SQLite、会话或文件系统一无所知，这使本 crate 可用手写假件测试，
/// 也让依赖规则保持满足。
pub trait WorldCatalog {
    /// 目录当前公开的每个世界。
    ///
    /// 顺序无关：[`list_worlds`] 会排序并校验结果，所以遍历哈希表的目录
    /// 在线缆上仍然是确定性的。
    fn worlds(&self) -> Vec<WorldSummary>;
}

/// 查询投影视图的一页（§5.3）。
///
/// 这是唯一的投影入口：不存在泛型的 `query(view, Value)` 形式，
/// 因为裸的 `serde_json::Value` 参数会把视图的形状移出类型系统
/// （`docs/05-domain-runtime-contracts.md` §11 对 patch 禁止同一模式）。
/// 该函数是纯的、在内存中完成：它读取 `state`，不进行任何 IO，每个
/// 拒绝都是文档化的 [`ApiError`] 码。
///
/// # 错误
///
/// - [`ErrorCode::InvalidArgument`]：`world_id` 缺失/格式错误/不匹配、
///   未知视图、`limit = 0`、`limit > 500`，或游标格式错误；
/// - [`ErrorCode::StaleRevision`]：游标的 revision 不再是世界的
///   revision。该错误的 `details.page` 携带当前 revision 下的完整第一页，
///   且 `reset: true`，因为调用方必须能据此行动；
/// - [`ErrorCode::ProjectionPayloadTooLarge`]：编码后的页面超过
///   [`MAX_PAGE_BYTES`]；`details.suggested_limit` 给出可重试的更小页面大小，
///   绝不静默丢行；
/// - [`ErrorCode::Internal`]：仅当某世界状态的时钟无法投影时。
pub fn projection_query(
    state: &WorldState,
    request: &ProjectionRequest,
) -> Result<ProjectionPage, ApiError> {
    projection_query_with_correlation_id(state, request, UNBOUND_CORRELATION_ID)
}

/// 带调用方关联 id 的 [`projection_query`]。
///
/// 冻结的 §5.3 请求没有 `correlation_id` 字段，所以宿主在此传入它为
/// 该命令记录的 id。[`projection_query`] 是同一个查询，只是任一错误都盖上
/// [`UNBOUND_CORRELATION_ID`]。
///
/// # 错误
///
/// 与 [`projection_query`] 同码。
pub fn projection_query_with_correlation_id(
    state: &WorldState,
    request: &ProjectionRequest,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    projection_query_with_history(state, request, None, correlation_id)
}

/// [`projection_query_with_correlation_id`]，但能够触达归档。
///
/// `event_feed` 只翻内存里的活日志——保留策略把更老的记录搬进归档之后，那些历史就再也翻不
/// 到了（JOB-0090）。宿主把归档打开、以 [`EventHistory`] 递进来，翻到活日志尽头时这一页会
/// 继续往归档里走。投影仍然是纯的：它只调用传进来的口子，自己不开文件。
///
/// # 错误
///
/// 与 [`projection_query`] 同码；另外归档读坏（魔数、版本、链、截断）报
/// [`ErrorCode::Internal`]——那里没有「历史到此为止」这个诚实答案。
pub fn projection_query_with_history(
    state: &WorldState,
    request: &ProjectionRequest,
    history: Option<&mut (dyn EventHistory + 'static)>,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    // 计数接缝：一处把「有人请求了一页」变成计数器，另一处
    // 把「这页被拒绝」变成最近错误环里的一行。两者都在
    // `diagnostics.enabled` 之后，所以关掉诊断的用户不付任何代价。
    // `projection.query` 计尝试次数；`projection.pages` 计实际提供的页面数，
    // 所以一次被拒绝的查询只动一个计数器而不动另一个。
    let outcome = projection_query_inner(state, request, history, correlation_id);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::ProjectionQuery);
    match &outcome {
        Ok(_) => crate::diagnostics::record(crate::diagnostics::Metric::ProjectionPages),
        Err(error) => crate::diagnostics::record_error(error, "projection_query"),
    }
    outcome
}

/// [`projection_query_with_history`] 的主体，不含计数接缝。
fn projection_query_inner(
    state: &WorldState,
    request: &ProjectionRequest,
    mut history: Option<&mut (dyn EventHistory + 'static)>,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    let world_id = validate_world_id(state, &request.world_id, correlation_id)?;
    let view = ProjectionView::parse(&request.view)
        .ok_or_else(|| unknown_view(&request.view, correlation_id))?;
    let limit = effective_limit(request.limit, correlation_id)?;

    let cursor = match request.cursor.as_deref() {
        None => None,
        Some(text) => Some(decode_cursor(text, world_id, view, correlation_id)?),
    };

    let revision = state.meta.revision;
    if let Some(cursor) = &cursor
        && cursor.revision != revision
    {
        // §5.3 规则 7：只有过期的 revision 会使游标失效，调用方
        // 得到的是它必须重起的第一页——而非一个空错误。
        let page = build_page(
            state,
            view,
            None,
            limit,
            true,
            history.as_deref_mut(),
            correlation_id,
        )?;
        return Err(stale_revision_error(
            cursor.revision,
            revision,
            &page,
            correlation_id,
        ));
    }

    let after = cursor.as_ref().map(|cursor| &cursor.continuation);
    build_page(state, view, after, limit, false, history, correlation_id)
}

/// 列出目录公开的世界（§5.3 规则 11）。
///
/// 结果按 `world_id` 升序排序，使线缆顺序不依赖宿主的遍历顺序，
/// 并且每条记录在到达 UI 前都会校验：不是规范小写十六进制的
/// `world_id`，或不是规范十进制 `u64` 的 `tick`/`revision`，
/// 都是宿主的 bug（宿主是 [`WorldCatalog`] 的唯一实现者），
/// 会以 `INTERNAL` 报出并带上出错的字段与值。
///
/// # 错误
///
/// - [`ErrorCode::Internal`]：当目录返回了契约无法承载的记录。
///
/// 宿主可为返回的 [`ApiError`] 盖上自己的 `correlation_id`（该字段是公开的），
/// 因为此签名由 §5.3 固定、没有 id 参数。
pub fn list_worlds(catalog: &dyn WorldCatalog) -> Result<Vec<WorldSummary>, ApiError> {
    let outcome = list_worlds_inner(catalog);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldList);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "list_worlds");
    }
    outcome
}

/// [`list_worlds`] 的主体，不含计数接缝。
fn list_worlds_inner(catalog: &dyn WorldCatalog) -> Result<Vec<WorldSummary>, ApiError> {
    let mut worlds = catalog.worlds();
    for (index, world) in worlds.iter().enumerate() {
        validate_world_summary(index, world)?;
    }
    worlds.sort_by(|left, right| left.world_id.cmp(&right.world_id));
    Ok(worlds)
}

/// 游标钉住的续读点：调用方已持有的最后一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Continuation {
    /// 在该 being id 之后继续（升序）。
    Being(EntityId),
    /// 在该 `(tick, sequence)` 对之后继续（降序）。
    Event { tick: Tick, sequence: EventSequence },
}

/// 校验后的游标：它在哪个 revision 签发，以及从哪里继续。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedCursor {
    /// 该游标来自的那一页的 revision。
    revision: Revision,
    /// 那一页的最后一行。
    continuation: Continuation,
}

/// 拒绝 `world_id` 缺失、格式错误或指向另一个世界的请求。
pub(crate) fn validate_world_id(
    state: &WorldState,
    text: &str,
    correlation_id: &str,
) -> Result<WorldId, ApiError> {
    if text.trim().is_empty() {
        return Err(ApiError::invalid_argument(
            "missing world_id; the request must name the world to project",
            correlation_id,
        ));
    }
    let parsed = WorldId::from_hex(text).map_err(|source| {
        ApiError::invalid_argument(
            format!("malformed world_id {text:?}: {source}"),
            correlation_id,
        )
    })?;
    let expected = state.meta.world_id;
    if parsed != expected {
        return Err(ApiError::invalid_argument(
            format!(
                "world_id {text:?} does not match the loaded world {:?}",
                expected.to_hex()
            ),
            correlation_id,
        ));
    }
    Ok(parsed)
}

/// 未知视图名对应的 `INVALID_ARGUMENT`，并给出合法集合。
fn unknown_view(text: &str, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(
        format!(
            "unknown view {text:?}; expected one of [\"world_overview\", \"being_list\", \"event_feed\"]"
        ),
        correlation_id,
    )
}

/// 应用 §5.3 规则 2：缺省 100，拒绝 0 及任何大于 500 的值。
fn effective_limit(requested: Option<u32>, correlation_id: &str) -> Result<u32, ApiError> {
    let limit = requested.unwrap_or(DEFAULT_LIMIT);
    if limit == 0 {
        return Err(ApiError::invalid_argument(
            "limit must be at least 1, got 0",
            correlation_id,
        ));
    }
    if limit > MAX_LIMIT {
        return Err(ApiError::invalid_argument(
            format!("limit {limit} exceeds the maximum page size {MAX_LIMIT}"),
            correlation_id,
        ));
    }
    Ok(limit)
}

/// 对照请求与已加载的世界解码并校验游标。
///
/// 游标绑定 `(world_id, view, revision, last key)`。世界 id 也属于
/// 绑定的一部分，尽管 §5.3 只列出另外三项：为世界 A 铸造的游标绝不可翻世界 B，
/// 而单凭 revision 无法区分二者。
fn decode_cursor(
    text: &str,
    world_id: WorldId,
    view: ProjectionView,
    correlation_id: &str,
) -> Result<ParsedCursor, ApiError> {
    let malformed = |detail: String| {
        ApiError::invalid_argument(
            format!("malformed cursor {:?}: {detail}", brief(text)),
            correlation_id,
        )
    };

    let fields: Vec<&str> = text.splitn(5, '.').collect();
    if fields.len() != 5 {
        return Err(malformed(
            "expected <version>.<world_id>.<view>.<revision>.<key>".to_string(),
        ));
    }
    let (version, world_text, view_text, revision_text, key_text) =
        (fields[0], fields[1], fields[2], fields[3], fields[4]);

    if version != CURSOR_PREFIX {
        return Err(malformed(format!(
            "unsupported cursor version {version:?}, expected {CURSOR_PREFIX:?}"
        )));
    }

    let cursor_world = WorldId::from_hex(world_text)
        .map_err(|source| malformed(format!("world id is not canonical hex: {source}")))?;
    if cursor_world != world_id {
        return Err(ApiError::invalid_argument(
            format!(
                "cursor belongs to world {} but the request names {}",
                cursor_world.to_hex(),
                world_id.to_hex()
            ),
            correlation_id,
        ));
    }

    let cursor_view = ProjectionView::parse(view_text)
        .ok_or_else(|| malformed(format!("unknown view {view_text:?}")))?;
    if cursor_view != view {
        return Err(ApiError::invalid_argument(
            format!(
                "cursor belongs to view {} but the request names {}",
                cursor_view.as_str(),
                view.as_str()
            ),
            correlation_id,
        ));
    }
    if view == ProjectionView::WorldOverview {
        return Err(ApiError::invalid_argument(
            "world_overview is a single-row view and takes no cursor",
            correlation_id,
        ));
    }

    let revision = parse_canonical_u64(revision_text)
        .map(Revision::new)
        .ok_or_else(|| malformed(format!("revision {revision_text:?} is not a decimal u64")))?;

    let continuation = match view {
        ProjectionView::WorldOverview => {
            return Err(ApiError::internal(
                "world_overview reached cursor decoding; this is a bug",
                correlation_id,
            ));
        }
        ProjectionView::BeingList => Continuation::Being(
            EntityId::from_base32(key_text)
                .map_err(|source| malformed(format!("being id is not base32: {source}")))?,
        ),
        ProjectionView::EventFeed => {
            let (tick_text, sequence_text) = key_text
                .split_once('-')
                .ok_or_else(|| malformed("event key is not <tick>-<sequence>".to_string()))?;
            let tick = parse_canonical_u64(tick_text)
                .map(Tick::new)
                .ok_or_else(|| {
                    malformed(format!("event tick {tick_text:?} is not a decimal u64"))
                })?;
            let sequence = parse_canonical_u32(sequence_text)
                .map(EventSequence::new)
                .ok_or_else(|| {
                    malformed(format!(
                        "event sequence {sequence_text:?} is not a decimal u32"
                    ))
                })?;
            Continuation::Event { tick, sequence }
        }
    };

    Ok(ParsedCursor {
        revision,
        continuation,
    })
}

/// 把一页的续读点编码为不透明游标。
///
/// 格式为 `p1.<world_id>.<view>.<revision>.<key>`：其中 key 对 `being_list` 是 base32 being id，
/// 对 `event_feed` 是 `<tick>-<sequence>`。客户端不得解析它；
/// 每个组成部分在回传时都会被校验。
fn encode_cursor(
    world_id: WorldId,
    view: ProjectionView,
    revision: Revision,
    continuation: &Continuation,
) -> String {
    let key = match continuation {
        Continuation::Being(id) => id.to_base32(),
        Continuation::Event { tick, sequence } => {
            format!("{}-{}", tick.get(), sequence.get())
        }
    };
    format!(
        "{CURSOR_PREFIX}.{}.{}.{}.{key}",
        world_id.to_hex(),
        view.as_str(),
        revision.get()
    )
}

/// 构建一页，强制行序与载荷预算。
///
/// `after` 是游标钉住的续读点；`reset` 只有当这一页是为失效游标构建时才可为
/// `true`（§5.3 规则 6）。`history` 是归档（若宿主手上有）：
/// 只有 `event_feed` 会用它，且只为触达活日志之外（JOB-0090）。
#[allow(clippy::too_many_arguments)]
fn build_page(
    state: &WorldState,
    view: ProjectionView,
    after: Option<&Continuation>,
    limit: u32,
    reset: bool,
    history: Option<&mut (dyn EventHistory + 'static)>,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    let revision = state.meta.revision;
    let world_id = state.meta.world_id;

    let (rows, continuation) = match view {
        ProjectionView::WorldOverview => {
            let row = overview_row(state, correlation_id)?;
            (vec![ProjectionRow::WorldOverview(row)], None)
        }
        ProjectionView::BeingList => {
            let after = match after {
                None => None,
                Some(Continuation::Being(id)) => Some(*id),
                Some(_) => {
                    return Err(ApiError::internal(
                        "cursor kind does not match the being_list view",
                        correlation_id,
                    ));
                }
            };
            being_page(state, after, limit)
        }
        ProjectionView::EventFeed => {
            let after = match after {
                None => None,
                Some(Continuation::Event { tick, sequence }) => Some((*tick, *sequence)),
                Some(_) => {
                    return Err(ApiError::internal(
                        "cursor kind does not match the event_feed view",
                        correlation_id,
                    ));
                }
            };
            event_page(state, after, limit, history, correlation_id)?
        }
    };

    let next_cursor =
        continuation.map(|continuation| encode_cursor(world_id, view, revision, &continuation));

    let page = ProjectionPage {
        world_id: world_id.to_hex(),
        view: view.as_str().to_string(),
        revision: revision.get().to_string(),
        reset,
        rows,
        next_cursor,
        projection_hash: None,
    };
    enforce_payload_budget(page, view, limit, correlation_id)
}

/// 构建 `world_overview` 的页面内容（恰好一行，§5.3 的 `1 / 1`）。
fn overview_row(state: &WorldState, correlation_id: &str) -> Result<WorldOverviewRow, ApiError> {
    let clock = &state.meta.clock;
    let tick = state.meta.tick;
    let local = clock.tick_to_local_datetime(tick).map_err(|source| {
        ApiError::internal(
            format!("world clock cannot project tick {}: {source}", tick.get()),
            correlation_id,
        )
    })?;

    Ok(WorldOverviewRow {
        world_id: state.meta.world_id.to_hex(),
        name: state.meta.name.clone(),
        tick: tick.get().to_string(),
        revision: state.meta.revision.get().to_string(),
        being_count: saturating_u32(state.society.beings.len()),
        alive_count: saturating_u32(
            state
                .society
                .beings
                .values()
                .filter(|being| being.alive)
                .count(),
        ),
        location_count: saturating_u32(state.physical.locations.len()),
        calendar: CalendarFields {
            year: local.year,
            day_of_year: local.day_of_year,
            hour: local.hour,
            minute: local.minute,
        },
    })
}

/// 按出生户号汇总只读摘要；户号 0、找不到 being 或没有台账的记录不参与。
fn household_summaries(state: &WorldState) -> BTreeMap<u32, HouseholdSummary> {
    #[derive(Default)]
    struct Accumulator {
        member_count: u32,
        alive_count: u32,
        head: Option<(i64, EntityId)>,
        locations: BTreeMap<EntityId, u32>,
    }

    let mut members_by_household: BTreeMap<u32, BTreeSet<EntityId>> = BTreeMap::new();
    for (household_id, household) in &state.society.households {
        if *household_id == 0 {
            continue;
        }
        members_by_household
            .entry(*household_id)
            .or_default()
            .extend(household.members.iter().copied());
    }
    // 回退：只有仍没有实体户的旧状态才按出生台账分组；实体户不再从台账追加，
    // 否则同一成员会被成员表与台账各计一次。
    for (id, record) in &state.society.births {
        if record.household_id == 0 || state.society.households.contains_key(&record.household_id) {
            continue;
        }
        members_by_household
            .entry(record.household_id)
            .or_default()
            .insert(*id);
    }

    let mut accumulators: BTreeMap<u32, Accumulator> = BTreeMap::new();
    for (household_id, members) in members_by_household {
        for id in members {
            let Some(being) = state.society.beings.get(&id) else {
                continue;
            };
            let Some(record) = state.society.births.get(&id) else {
                continue;
            };
            let accumulator = accumulators.entry(household_id).or_default();
            accumulator.member_count = accumulator.member_count.saturating_add(1);
            if !being.alive {
                continue;
            }
            accumulator.alive_count = accumulator.alive_count.saturating_add(1);
            let candidate = (record.birth_day, id);
            if accumulator.head.is_none_or(|current| candidate < current) {
                accumulator.head = Some(candidate);
            }
            let count = accumulator.locations.entry(being.location).or_insert(0);
            *count = count.saturating_add(1);
        }
    }

    accumulators
        .into_iter()
        .map(|(household_id, accumulator)| {
            let head = accumulator.head.and_then(|(birth_day, id)| {
                let being = state.society.beings.get(&id)?;
                let record = state.society.births.get(&id)?;
                Some((
                    id,
                    being.name.clone(),
                    age_years_at(state, record.birth_day),
                    birth_day,
                ))
            });
            let mut best_location: Option<(EntityId, u32)> = None;
            for (location, count) in &accumulator.locations {
                let better = best_location.is_none_or(|(best, best_count)| {
                    *count > best_count || (*count == best_count && *location < best)
                });
                if better {
                    best_location = Some((*location, *count));
                }
            }
            let location_name = best_location.map(|(location, _)| {
                state
                    .physical
                    .locations
                    .get(&location)
                    .map_or_else(|| location.to_base32(), |place| place.name.clone())
            });
            let summary = HouseholdSummary {
                head_id: head.as_ref().map(|(id, _, _, _)| id.to_base32()),
                head_name: head.as_ref().map(|(_, name, _, _)| name.clone()),
                head_age_years: head.as_ref().map(|(_, _, age, _)| *age),
                member_count: accumulator.member_count,
                alive_count: accumulator.alive_count,
                current_location_id: best_location.map(|(location, _)| location.to_base32()),
                current_location_name: location_name,
            };
            (household_id, summary)
        })
        .collect()
}

/// 出生日到当前世界日的整岁数；与 `birth_row` 的派生规则共用，避免两套算法。
fn age_years_at(state: &WorldState, birth_day: i64) -> u16 {
    let current_day = i64::from(world_sim::culture::day_of(state, state.meta.tick));
    let age_days = u32::try_from(current_day.saturating_sub(birth_day).max(0)).unwrap_or(u32::MAX);
    let days_per_year = state.rules.days_per_year.max(1);
    u16::try_from(age_days / days_per_year).unwrap_or(u16::MAX)
}

/// 把一个 being 投影为它的线缆行。
fn being_row(
    state: &WorldState,
    id: EntityId,
    being: &Being,
    households: &BTreeMap<u32, HouseholdSummary>,
) -> BeingRow {
    let location_name = state.physical.locations.get(&being.location).map_or_else(
        || being.location.to_base32(),
        |location| location.name.clone(),
    );
    BeingRow {
        being_id: id.to_base32(),
        name: being.name.clone(),
        location_id: being.location.to_base32(),
        location_name,
        hunger_bp: being.hunger.get(),
        energy_bp: being.energy.get(),
        alive: being.alive,
        birth: state
            .society
            .births
            .get(&id)
            .map(|record| birth_row(state, record, households)),
    }
}

/// 按 `being_id` 升序构建一页 `being_list`。
fn being_page(
    state: &WorldState,
    after: Option<EntityId>,
    limit: u32,
) -> (Vec<ProjectionRow>, Option<Continuation>) {
    let capacity = limit as usize;
    let mut rows = Vec::new();
    let mut last: Option<EntityId> = None;
    let mut has_more = false;
    let households = household_summaries(state);

    for (id, being) in &state.society.beings {
        if let Some(after) = after
            && *id <= after
        {
            continue;
        }
        if rows.len() >= capacity {
            has_more = true;
            break;
        }
        rows.push(ProjectionRow::Being(being_row(
            state,
            *id,
            being,
            &households,
        )));
        last = Some(*id);
    }

    let continuation = if has_more {
        last.map(Continuation::Being)
    } else {
        None
    };
    (rows, continuation)
}

/// 构建一页按 `(tick desc, sequence desc)` 排序的 `event_feed`。
///
/// 叙事向量按追加序存放，这*不是*线缆顺序：测试夹具
/// 与重放状态可能持有 tick 交错的事件。排序在服务端于此进行，
/// 正如 §5.3 规则 9 所要求。
///
/// 活日志翻到头并不等于历史到头：保留策略把更老的记录搬进了归档（JOB-0090）。有 `history`
/// 时这一页会接着往归档里走，所以同一条游标能一路翻到世界的第一条事件。
fn event_page(
    state: &WorldState,
    after: Option<(Tick, EventSequence)>,
    limit: u32,
    history: Option<&mut (dyn EventHistory + 'static)>,
    correlation_id: &str,
) -> Result<(Vec<ProjectionRow>, Option<Continuation>), ApiError> {
    let capacity = limit as usize;
    /*
     * 正常世界里语料是追加序：tick 只前进，sequence 只递增，两元组天然升序。这时
     * 反向迭代就是 wire 顺序，既不用复制整条语料也不必排序——每页 O(n) 扫描而不是
     * O(n log n) 排序加一次 n 个指针的分配。导入/重放的样本可能交错，检查一遍再退回
     * 全量排序；两条路径产出的行必须逐行相同。
     */
    let ascending = is_ascending_by_key(&state.narrative.events);
    let sorted: Option<Vec<&EventEnvelope>> = if ascending {
        None
    } else {
        let mut events: Vec<&EventEnvelope> = state.narrative.events.iter().collect();
        events.sort_by(|left, right| {
            (right.tick(), right.sequence()).cmp(&(left.tick(), left.sequence()))
        });
        Some(events)
    };
    let ordered: Box<dyn Iterator<Item = &EventEnvelope>> = match &sorted {
        None => Box::new(state.narrative.events.iter().rev()),
        Some(events) => Box::new(events.iter().copied()),
    };

    let mut rows: Vec<ProjectionRow> = Vec::new();
    // 最后一行的位置就是下一页的游标；活日志与归档两段共用它，拼接处才不会错位。
    let mut last: Option<(Tick, EventSequence)> = None;
    let mut has_more = false;

    for event in ordered {
        if let Some((after_tick, after_sequence)) = after
            && (event.tick(), event.sequence()) >= (after_tick, after_sequence)
        {
            continue;
        }
        if rows.len() >= capacity {
            has_more = true;
            break;
        }
        rows.push(ProjectionRow::Event(event_row(state, event)));
        last = Some((event.tick(), event.sequence()));
    }

    if let Some(history) = history
        && !has_more
    {
        // 活日志已经到底。多要一条：拿到 `need + 1` 条就说明归档里还有更老的行，
        // 否则这一页就是真正的最后一页——游标不发出去，界面才知道没有下一页了。
        let need = capacity.saturating_sub(rows.len());
        let before = last
            .map(|(tick, sequence)| (tick.get(), sequence.get()))
            .or_else(|| after.map(|(tick, sequence)| (tick.get(), sequence.get())));
        let older = history.older_than(before, need + 1).map_err(|source| {
            ApiError::internal(
                format!("archive cannot page history: {source}"),
                correlation_id,
            )
        })?;
        for archived in older.iter().take(need) {
            rows.push(ProjectionRow::Event(archived_row(state, archived)));
            last = Some((
                Tick::new(archived.tick),
                EventSequence::new(archived.sequence),
            ));
        }
        has_more = older.len() > need;
    }

    let continuation = if has_more {
        last.map(|(tick, sequence)| Continuation::Event { tick, sequence })
    } else {
        None
    };
    Ok((rows, continuation))
}

/// 把一个归档事件投影为它的线缆行。
///
/// 归档只存了信封的身份与载荷，展示文本要在这里重新渲染：摘要与活日志同一个公式，地点用
/// **现在**的名字——和 [`EventRow::place_name`] 的既有约定一致，历史行不该显示一个界面上
/// 已不存在的旧名。
fn archived_row(state: &WorldState, archived: &world_store::archive::ArchivedEvent) -> EventRow {
    let place = archived.identity.place;
    EventRow {
        sequence: archived.sequence.to_string(),
        tick: archived.tick.to_string(),
        kind: archived.kind.clone(),
        subject_id: archived.identity.subject.to_base32(),
        place_id: place.map(EntityId::to_base32),
        place_name: place.map(|id| place_name(state, id)),
        summary: format!(
            "{} by {}",
            archived.kind,
            actor_text(archived.identity.actor)
        ),
    }
}

/// 语料是否已按 `(tick, sequence)` 升序——升序时反向迭代即 wire 顺序。
fn is_ascending_by_key(events: &[EventEnvelope]) -> bool {
    events
        .windows(2)
        .all(|pair| (pair[0].tick(), pair[0].sequence()) <= (pair[1].tick(), pair[1].sequence()))
}

/// 把出生台账展开为只读线缆行；四柱编码只在 `fate-engine` 的常量表里转文本。
fn birth_row(
    state: &WorldState,
    record: &world_sim::birth::BirthRecord,
    households: &BTreeMap<u32, HouseholdSummary>,
) -> BirthRow {
    use fate_engine::constants::{EARTHLY_BRANCHES, HEAVENLY_STEMS};

    let current_day = i64::from(world_sim::culture::day_of(state, state.meta.tick));
    let age_days =
        u32::try_from(current_day.saturating_sub(record.birth_day).max(0)).unwrap_or(u32::MAX);
    let age_years = age_years_at(state, record.birth_day);
    let household = households.get(&record.household_id).cloned().map(Box::new);
    let household_size = household.as_ref().map_or(0, |summary| summary.alive_count);
    let pillar = |[stem, branch]: [u8; 2]| {
        let stem = HEAVENLY_STEMS
            .get(usize::from(stem))
            .copied()
            .unwrap_or("?");
        let branch = EARTHLY_BRANCHES
            .get(usize::from(branch))
            .copied()
            .unwrap_or("?");
        format!("{stem}{branch}")
    };
    BirthRow {
        birth_day: record.birth_day,
        birth_hour: record.birth_hour,
        birth_minute: record.birth_minute,
        sex: record.sex.as_str().to_string(),
        father_id: record.father.map(EntityId::to_base32),
        mother_id: record.mother.map(EntityId::to_base32),
        ancestral_virtue: record.ancestral_virtue,
        pillars: record.bazi.pillars.map(pillar),
        element_counts: record.bazi.element_counts,
        age_days,
        age_years,
        household_id: record.household_id,
        household_size,
        household,
    }
}

/// 把一个事件投影为它的线缆行。
fn event_row(state: &WorldState, event: &EventEnvelope) -> EventRow {
    let place = event.place();
    EventRow {
        sequence: event.sequence().get().to_string(),
        tick: event.tick().get().to_string(),
        kind: event.kind().as_str().to_string(),
        subject_id: event.subject().to_base32(),
        place_id: place.map(EntityId::to_base32),
        place_name: place.map(|id| place_name(state, id)),
        summary: summary_text(event),
    }
}

/// 地点或区域的显示名；查不到就退回 base32 原值，界面因此总能显示一个可对照的 id。
fn place_name(state: &WorldState, id: EntityId) -> String {
    if let Some(location) = state.physical.locations.get(&id) {
        return location.name.clone();
    }
    if let Some(region) = state.physical.regions.get(&id) {
        return region.name.clone();
    }
    id.to_base32()
}

/// 事件的一行摘要：`<kind> by <actor>`。
///
/// 载荷是各系统间不透明的字节，所以摘要只从跨系统稳定的信封字段渲染。
/// 客户端只把它当作展示文本。
fn summary_text(event: &EventEnvelope) -> String {
    format!("{} by {}", event.kind(), actor_text(event.actor()))
}

/// 为 [`EventRow::summary`] 渲染事件的执行者。
fn actor_text(actor: EventActor) -> String {
    match actor {
        EventActor::System(system) => format!("system:{}", system.get()),
        EventActor::Entity(entity) => format!("entity:{}", entity.to_base32()),
        EventActor::User => "user".to_string(),
    }
}

/// 拒绝编码后超过 [`MAX_PAGE_BYTES`] 的一页（§5.3 规则 8）。
///
/// 字节数是客户端将收到的 JSON 大小，所以检查也覆盖信封与游标，
/// 而不只是行。绝不截断：该错误给出 [`SHRINK_STEPS`] 中更小的下一个页面大小。
fn enforce_payload_budget(
    page: ProjectionPage,
    view: ProjectionView,
    limit: u32,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    let bytes = serde_json::to_vec(&page).map_err(|source| {
        ApiError::internal(
            format!("cannot encode the {} page: {source}", view.as_str()),
            correlation_id,
        )
    })?;
    if bytes.len() <= MAX_PAGE_BYTES {
        return Ok(page);
    }

    // 单行视图无处可缩：建议 `limit: 25` 会让客户端去追一个
    // 依旧不可能存在的页面，所以只对页面确实是更长列表切片的视图给出建议。
    let suggested = match view {
        ProjectionView::WorldOverview => None,
        ProjectionView::BeingList | ProjectionView::EventFeed => next_shrink_step(limit),
    };
    let advice = match suggested {
        Some(step) => format!("retry with a smaller limit (suggested {step})"),
        None if view == ProjectionView::WorldOverview => {
            "this view has a single row that cannot be split, so no smaller limit exists"
                .to_string()
        }
        None => "retry with the smallest supported limit".to_string(),
    };
    Err(
        ApiError::new(
            ErrorCode::ProjectionPayloadTooLarge,
            format!(
                "the {} page with limit {limit} encodes to {} bytes, over the {MAX_PAGE_BYTES} byte budget; {advice} instead of truncating rows",
                view.as_str(),
                bytes.len()
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "view": view.as_str(),
            "limit": limit,
            "max_bytes": MAX_PAGE_BYTES,
            "actual_bytes": bytes.len(),
            "suggested_limit": suggested,
            "shrink_steps": SHRINK_STEPS,
        })),
    )
}

/// [`SHRINK_STEPS`] 中更小的下一个页面大小，到底部时为 `None`。
fn next_shrink_step(limit: u32) -> Option<u32> {
    SHRINK_STEPS.iter().copied().find(|step| *step < limit)
}

/// `STALE_REVISION` 错误，在 details 中携带完整的第一页。
///
/// §5.3 规则 7 使 `STALE_REVISION` 成为游标唯一的失效原因，并配以
/// `reset: true`。[`ApiError`] 没有行字段，所以页面放在 `details.page` 里；
/// 这既保留了客户端用于匹配的码，*又*给了它可重起的行，
/// 而非一个它得重新请求的空失败。
fn stale_revision_error(
    cursor_revision: Revision,
    current_revision: Revision,
    page: &ProjectionPage,
    correlation_id: &str,
) -> ApiError {
    let Ok(page_value) = serde_json::to_value(page) else {
        return ApiError::internal(
            "cannot encode the first page carried by a stale cursor",
            correlation_id,
        );
    };
    ApiError::new(
        ErrorCode::StaleRevision,
        format!(
            "cursor was issued at revision {} but the world is now at revision {}; discard the rows you have and restart from the first page",
            cursor_revision.get(),
            current_revision.get()
        ),
        correlation_id,
    )
    .with_details(serde_json::json!({
        "cursor_revision": cursor_revision.get().to_string(),
        "current_revision": current_revision.get().to_string(),
        "page": page_value,
    }))
}

/// 校验宿主返回的一条 [`WorldSummary`]。
fn validate_world_summary(index: usize, summary: &WorldSummary) -> Result<(), ApiError> {
    let invalid = |field: &str, value: &str, reason: &str| {
        ApiError::internal(
            format!("worlds[{index}].{field} {value:?} {reason}"),
            UNBOUND_CORRELATION_ID,
        )
    };

    let id = WorldId::from_hex(&summary.world_id).map_err(|source| {
        invalid(
            "world_id",
            &summary.world_id,
            &format!("is not a world id: {source}"),
        )
    })?;
    let canonical = id.to_hex();
    if canonical != summary.world_id {
        return Err(invalid(
            "world_id",
            &summary.world_id,
            &format!("is not canonical lowercase hex (expected {canonical:?})"),
        ));
    }
    for (field, value) in [("tick", &summary.tick), ("revision", &summary.revision)] {
        if parse_canonical_u64(value).is_none() {
            return Err(invalid(field, value, "is not a canonical decimal u64"));
        }
    }
    Ok(())
}

/// 解析规范的十进制 `u64`：无符号、无前导零、无空白。
fn parse_canonical_u64(text: &str) -> Option<u64> {
    let value = text.parse::<u64>().ok()?;
    (value.to_string() == text).then_some(value)
}

/// 解析规范的十进制 `u32`，即事件序号的领域宽度。
fn parse_canonical_u32(text: &str) -> Option<u32> {
    let value = text.parse::<u32>().ok()?;
    (value.to_string() == text).then_some(value)
}

/// 饱和的 `usize -> u32`：装不进线缆类型的计数会被夹紧，
/// 因为没有任何世界状态能容纳超出该行类型可描述范围的实体。
fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// 缩短不透明的客户端值以用于错误信息。
///
/// 格式错误的游标是攻击者可控的文本；无界地回显它，会让一个
/// 坏请求撑大每一条打印该错误的日志行。
fn brief(text: &str) -> String {
    const MAX: usize = 64;
    if text.len() <= MAX {
        return text.to_string();
    }
    let mut end = MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_names_round_trip() {
        for view in ProjectionView::ALL {
            assert_eq!(ProjectionView::parse(view.as_str()), Some(view));
            let json = serde_json::to_string(&view).expect("serialize");
            assert_eq!(json, format!("{:?}", view.as_str()));
        }
        assert_eq!(ProjectionView::parse("timeline_page"), None);
    }

    #[test]
    fn cursor_round_trips_through_its_text_form() {
        let world = WorldId::from_bytes([0x11; 16]);
        let being = EntityId::from_parts(world_domain::EntityKind::Being, 7).expect("valid id");
        let encoded = encode_cursor(
            world,
            ProjectionView::BeingList,
            Revision::new(9),
            &Continuation::Being(being),
        );
        let decoded =
            decode_cursor(&encoded, world, ProjectionView::BeingList, "corr").expect("decodes");
        assert_eq!(decoded.revision, Revision::new(9));
        assert_eq!(decoded.continuation, Continuation::Being(being));
    }

    #[test]
    fn cursor_of_another_view_is_rejected() {
        let world = WorldId::from_bytes([0x11; 16]);
        let being = EntityId::from_parts(world_domain::EntityKind::Being, 7).expect("valid id");
        let encoded = encode_cursor(
            world,
            ProjectionView::BeingList,
            Revision::new(9),
            &Continuation::Being(being),
        );
        let error = decode_cursor(&encoded, world, ProjectionView::EventFeed, "corr")
            .expect_err("view binding must be enforced");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(error.message.contains("being_list"));
    }
}
