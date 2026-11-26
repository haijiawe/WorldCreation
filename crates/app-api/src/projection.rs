//! The projection query use case: the single read-only entry point for the world page.
//!
//! The wire contract is frozen by `jobs/JOB-0004-simulation-slice/contract.md` §5.3
//! ("投影查询契约") and `docs/07-studio-ui-and-projection.md` §4. This module owns the
//! DTOs, the paging logic and the error mapping; the host implements [`WorldCatalog`]
//! and wires the Tauri command, so no SQLite driver, session or Tauri type appears here.
//!
//! # Contract rules and where they are enforced
//!
//! | §5.3 rule | enforced by |
//! | --- | --- |
//! | 1. the request always names `world_id` | `validate_world_id` |
//! | 2. `limit` defaults to 100 and maxes at 500; exceeding it is `INVALID_ARGUMENT` | `effective_limit` |
//! | 3. one page envelope; every u64 is a decimal string | [`ProjectionPage`], [`ProjectionRow`] |
//! | 4. `rows` is the only row carrier | [`ProjectionPage::rows`] |
//! | 5. absent `next_cursor` serialises as `null`, never omitted | [`ProjectionPage::next_cursor`] |
//! | 6. `reset` can only be `true` when a cursor was supplied | `build_page` call sites |
//! | 7. `BACKPRESSURE` never invalidates a cursor; `STALE_REVISION` does and resets | `decode_cursor`, `stale_revision_error` |
//! | 8. a page over 256 KiB is `PROJECTION_PAYLOAD_TOO_LARGE`, never truncated | `enforce_payload_budget` |
//! | 9. `event_feed` is ordered `(tick desc, sequence desc)` by the server | `event_page` |
//! | 10. `projection_hash` is always `null` in this batch | [`ProjectionPage::projection_hash`] |
//! | 11. `list_worlds` | [`list_worlds`] |
//!
//! # u64 on the wire
//!
//! Every `u64` field is a decimal [`String`] on purpose: a JavaScript `number` silently
//! rounds above 2^53, and the target is a world that runs for a hundred thousand ticks.
//! The fields carry `u64` (or the domain newtype's raw value) in their documentation and
//! a decimal string in their type. `u32`/`i32` counters and basis points stay JSON
//! numbers because they are far below the precision limit.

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
    /// # Errors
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

/// Maximum size in bytes of one encoded page: 256 KiB (§5.3 rule 8).
pub const MAX_PAGE_BYTES: usize = 256 * 1024;

/// `limit` used when the request omits it (§5.3 rule 2).
pub const DEFAULT_LIMIT: u32 = 100;

/// Largest accepted `limit` (§5.3 rule 2). A larger value is `INVALID_ARGUMENT`.
pub const MAX_LIMIT: u32 = 500;

/// Page sizes `PROJECTION_PAYLOAD_TOO_LARGE` tells the caller to shrink to (§5.3 rule 8).
pub const SHRINK_STEPS: [u32; 3] = [25, 10, 5];

/// Correlation id used when the caller cannot supply one.
///
/// [`projection_query`] takes the frozen §5.3 request shape, which has no
/// `correlation_id` field, so the Tauri layer is expected to call
/// [`projection_query_with_correlation_id`] with the id it logged for the command. The
/// plain entry point stamps this constant instead of inventing a random value, so a
/// projection error is still traceable to the command rather than to a fake request.
pub const UNBOUND_CORRELATION_ID: &str = "projection_query";

/// Version prefix of an encoded cursor; a cursor with another prefix is malformed.
const CURSOR_PREFIX: &str = "p1";

/// The three views the world page can page through (§5.3's closed table).
///
/// The request carries `view` as a [`String`] so an unknown name is a stable
/// `INVALID_ARGUMENT` naming the legal set, not a serde parse failure. This enum is the
/// parsed form and the single place the wire names are defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionView {
    /// One row summarising the whole world.
    WorldOverview,
    /// One row per being, ordered by `being_id` ascending.
    BeingList,
    /// One row per committed event, ordered `(tick desc, sequence desc)`.
    EventFeed,
}

impl ProjectionView {
    /// Every view, in the order §5.3 lists them.
    pub const ALL: [Self; 3] = [Self::WorldOverview, Self::BeingList, Self::EventFeed];

    /// Parses the wire name of a view.
    ///
    /// Returns `None` for anything else; the API layer turns that into
    /// `INVALID_ARGUMENT` with the legal set in the message.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "world_overview" => Some(Self::WorldOverview),
            "being_list" => Some(Self::BeingList),
            "event_feed" => Some(Self::EventFeed),
            _ => None,
        }
    }

    /// The stable wire name of the view.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WorldOverview => "world_overview",
            Self::BeingList => "being_list",
            Self::EventFeed => "event_feed",
        }
    }

    /// The `(default, maximum)` page size of this view from §5.3's table.
    ///
    /// A single-row view advertises `(1, 1)`: it ignores a larger requested `limit`
    /// instead of failing, because the default `limit` (100) is above 1 by contract and
    /// there is no second row to truncate.
    pub const fn page_size(self) -> (u32, u32) {
        match self {
            Self::WorldOverview => (1, 1),
            Self::BeingList | Self::EventFeed => (DEFAULT_LIMIT, MAX_LIMIT),
        }
    }
}

/// The request of `projection_query` (§5.3 rule 1).
///
/// `cursor` and `limit` may be omitted or `null`: serde maps a missing `Option` field to
/// `None`, and the API layer applies the defaults documented on the fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectionRequest {
    /// The world to project, as its 32-digit lowercase hex id.
    ///
    /// Required. Missing or mismatched ids are `INVALID_ARGUMENT` — without it a page
    /// could mix two worlds (rule 1).
    pub world_id: String,

    /// The view name, one of `world_overview`, `being_list`, `event_feed`.
    ///
    /// Validated in the API layer (see [`ProjectionView::parse`]).
    pub view: String,

    /// Opaque continuation token from a previous `next_cursor`, verbatim.
    ///
    /// `null` asks for the first page. A cursor from an older revision is
    /// `STALE_REVISION`; a malformed one is `INVALID_ARGUMENT`.
    pub cursor: Option<String>,

    /// Requested page size; defaults to [`DEFAULT_LIMIT`], maximum [`MAX_LIMIT`].
    ///
    /// `0` and values above [`MAX_LIMIT`] are `INVALID_ARGUMENT` (rule 2): a silently
    /// truncated page would make the UI believe it had seen everything.
    pub limit: Option<u32>,
}

/// One page of a projection view at one revision (§5.3 rule 3).
///
/// The page is a snapshot: every row was read at [`ProjectionPage::revision`], and a
/// cursor only continues at that same revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectionPage {
    /// The world the rows belong to, 32-digit lowercase hex.
    pub world_id: String,

    /// The view name, exactly as requested (`world_overview` / `being_list` / `event_feed`).
    pub view: String,

    /// The revision the rows were read at, as a decimal string (u64).
    ///
    /// Decimal string, not a JSON number: a JS `number` loses precision above 2^53.
    pub revision: String,

    /// `true` only when a supplied cursor was invalidated by a newer revision.
    ///
    /// The caller must then discard the rows it has and use this page as a full first
    /// page. A first page (no cursor) always has `reset: false` (rule 6).
    pub reset: bool,

    /// The rows of this page, in the order §5.3 freezes for the view (rule 4).
    ///
    /// `rows` is the only row carrier: a single-row view returns exactly one row here
    /// instead of a separate `detail` field.
    pub rows: Vec<ProjectionRow>,

    /// Where to continue, or `null` when the view is exhausted (rule 5).
    ///
    /// Opaque: send it back verbatim as [`ProjectionRequest::cursor`]. The field is a
    /// plain `Option` without `skip_serializing_if`, so an absent cursor is `null`.
    pub next_cursor: Option<String>,

    /// Reserved for a future content fingerprint; always `null` in this batch (rule 10).
    pub projection_hash: Option<String>,
}

/// One row of a [`ProjectionPage`] (§5.3's row table).
///
/// The wire shape is the bare row object — no tag, no wrapper: the page's
/// [`ProjectionPage::view`] selects the row type, and a client must decode rows with the
/// view it asked for. The Rust enum exists so the three row types share one `rows`
/// vector without a `serde_json::Value`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum ProjectionRow {
    /// A `world_overview` row.
    WorldOverview(WorldOverviewRow),
    /// A `being_list` row.
    Being(BeingRow),
    /// An `event_feed` row.
    Event(EventRow),
}

/// The calendar coordinate of the world tick, pre-projected for display.
///
/// Only the four fields the UI renders are carried; `second` and `is_epoch_boundary`
/// stay server-side because §5.3's row lists four fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CalendarFields {
    /// Local year, starting at 1.
    pub year: u32,
    /// Day within the year, starting at 0.
    pub day_of_year: u16,
    /// Local hour of day.
    pub hour: u8,
    /// Local minute of hour.
    pub minute: u8,
}

/// The single `world_overview` row (§5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldOverviewRow {
    /// The world id, 32-digit lowercase hex.
    pub world_id: String,
    /// Display name of the world.
    pub name: String,
    /// Current tick as a decimal string (u64).
    pub tick: String,
    /// Current revision as a decimal string (u64).
    pub revision: String,
    /// Number of beings in the world, alive or dead.
    pub being_count: u32,
    /// Number of beings still alive.
    pub alive_count: u32,
    /// Number of locations known to the world.
    pub location_count: u32,
    /// The current tick projected onto the world clock.
    pub calendar: CalendarFields,
}

/// One `being_list` row (§5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BeingRow {
    /// The being id, 26-character uppercase base32 text.
    pub being_id: String,
    /// Display name.
    pub name: String,
    /// Current location id, 26-character uppercase base32 text.
    pub location_id: String,
    /// Display name of that location.
    ///
    /// Falls back to [`BeingRow::location_id`] when the state references a location it
    /// does not contain: the wire field is a string, and an empty label would make the
    /// row unreadable instead of merely ugly.
    pub location_name: String,
    /// Hunger in basis points (`0..=10_000`), a JSON number.
    pub hunger_bp: i32,
    /// Energy in basis points (`0..=10_000`), a JSON number.
    pub energy_bp: i32,
    /// Whether the being is alive.
    pub alive: bool,
}

/// One `event_feed` row (§5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventRow {
    /// Event sequence number as a decimal string.
    ///
    /// The domain type is `u32` in this batch, but §5.3 freezes the wire type as a
    /// decimal string together with `tick`/`revision`, so widening the sequence later is
    /// not a wire break.
    pub sequence: String,
    /// Tick the event was committed at, as a decimal string (u64).
    pub tick: String,
    /// Event kind, for example `being.contact`.
    pub kind: String,
    /// The entity the event is about, 26-character uppercase base32 text.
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
    /// Human-readable one-line description, rendered by the server.
    ///
    /// §5.3 fixes the field, not the text: clients must treat it as opaque display text
    /// and must not parse it. This batch renders `<kind> by <actor>` (for example
    /// `being.contact by entity:CPT0...`), deterministically from the event envelope.
    pub summary: String,
}

/// One world listed by [`list_worlds`] (§5.3 rule 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldSummary {
    /// The world id, 32-digit lowercase hex.
    pub world_id: String,
    /// Display name of the world.
    pub name: String,
    /// Current tick as a decimal string (u64).
    pub tick: String,
    /// Current revision as a decimal string (u64).
    pub revision: String,
}

/// The storage seam behind [`list_worlds`].
///
/// The host (which owns the SQLite catalog) implements this trait; `app-api` deliberately
/// knows nothing about SQLite, sessions or the filesystem, which keeps this crate
/// testable with a hand-written fake and keeps the dependency rules satisfied.
pub trait WorldCatalog {
    /// Every world the catalog currently exposes.
    ///
    /// Order is irrelevant: [`list_worlds`] sorts and validates the result, so a catalog
    /// that iterates a hash map is still deterministic on the wire.
    fn worlds(&self) -> Vec<WorldSummary>;
}

/// Query one page of a projection view (§5.3).
///
/// This is the only projection entry point: there is no generic `query(view, Value)`
/// form, because a bare `serde_json::Value` parameter would move the view's shape out of
/// the type system (`docs/05-domain-runtime-contracts.md` §11 forbids the same pattern
/// for patches).
///
/// The function is pure and in-memory: it reads `state`, performs no IO, and every
/// rejection is a documented [`ApiError`] code.
///
/// # Errors
///
/// - [`ErrorCode::InvalidArgument`] for a missing/malformed/mismatched `world_id`, an
///   unknown view, `limit = 0`, `limit > 500`, or a malformed cursor;
/// - [`ErrorCode::StaleRevision`] when a cursor's revision is no longer the world's
///   revision. The error's `details.page` holds the full first page at the current
///   revision with `reset: true`, because the caller must be able to act on it;
/// - [`ErrorCode::ProjectionPayloadTooLarge`] when the encoded page exceeds
///   [`MAX_PAGE_BYTES`]; `details.suggested_limit` names the smaller page size to retry
///   with, and no row is ever dropped silently;
/// - [`ErrorCode::Internal`] only for a world state whose clock cannot be projected.
pub fn projection_query(
    state: &WorldState,
    request: &ProjectionRequest,
) -> Result<ProjectionPage, ApiError> {
    projection_query_with_correlation_id(state, request, UNBOUND_CORRELATION_ID)
}

/// [`projection_query`] with the caller's correlation id.
///
/// The frozen §5.3 request has no `correlation_id` field, so the host passes the id it
/// logged for the command here. [`projection_query`] is the same query with
/// [`UNBOUND_CORRELATION_ID`] stamped on any error.
///
/// # Errors
///
/// Same codes as [`projection_query`].
pub fn projection_query_with_correlation_id(
    state: &WorldState,
    request: &ProjectionRequest,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    projection_query_with_history(state, request, None, correlation_id)
}

/// [`projection_query_with_correlation_id`], with the archive in reach.
///
/// `event_feed` 只翻内存里的活日志——保留策略把更老的记录搬进归档之后，那些历史就再也翻不
/// 到了（JOB-0090）。宿主把归档打开、以 [`EventHistory`] 递进来，翻到活日志尽头时这一页会
/// 继续往归档里走。投影仍然是纯的：它只调用传进来的口子，自己不开文件。
///
/// # Errors
///
/// 与 [`projection_query`] 同码；另外归档读坏（魔数、版本、链、截断）报
/// [`ErrorCode::Internal`]——那里没有「历史到此为止」这个诚实答案。
pub fn projection_query_with_history(
    state: &WorldState,
    request: &ProjectionRequest,
    history: Option<&mut (dyn EventHistory + 'static)>,
    correlation_id: &str,
) -> Result<ProjectionPage, ApiError> {
    // The counting seam: one place turns "a page was asked for" into a counter, and one
    // place turns "the page was refused" into a row in the recent-error ring. Both are
    // behind `diagnostics.enabled`, so a user who turned diagnostics off pays nothing.
    // `projection.query` counts attempts; `projection.pages` counts the pages that were
    // actually served, so a refused query moves one counter and not the other.
    let outcome = projection_query_inner(state, request, history, correlation_id);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::ProjectionQuery);
    match &outcome {
        Ok(_) => crate::diagnostics::record(crate::diagnostics::Metric::ProjectionPages),
        Err(error) => crate::diagnostics::record_error(error, "projection_query"),
    }
    outcome
}

/// The body of [`projection_query_with_history`], without the counting seam.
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
        // §5.3 rule 7: only a stale revision invalidates a cursor, and the caller
        // gets the first page it must restart from — not an empty error.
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

/// List the worlds a catalog exposes (§5.3 rule 11).
///
/// The result is sorted by `world_id` ascending so the wire order does not depend on the
/// host's iteration order, and every record is validated before it reaches the UI: a
/// `world_id` that is not canonical lowercase hex, or a `tick`/`revision` that is not a
/// canonical decimal `u64`, is a bug in the host (the only implementer of
/// [`WorldCatalog`]) and is reported as `INTERNAL` with the offending field and value.
///
/// # Errors
///
/// - [`ErrorCode::Internal`] when the catalog returns a record the contract cannot carry.
///
/// The host may stamp its own `correlation_id` on the returned [`ApiError`] (the field is
/// public), because this signature is fixed by §5.3 and has no id parameter.
pub fn list_worlds(catalog: &dyn WorldCatalog) -> Result<Vec<WorldSummary>, ApiError> {
    let outcome = list_worlds_inner(catalog);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldList);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "list_worlds");
    }
    outcome
}

/// The body of [`list_worlds`], without the counting seam.
fn list_worlds_inner(catalog: &dyn WorldCatalog) -> Result<Vec<WorldSummary>, ApiError> {
    let mut worlds = catalog.worlds();
    for (index, world) in worlds.iter().enumerate() {
        validate_world_summary(index, world)?;
    }
    worlds.sort_by(|left, right| left.world_id.cmp(&right.world_id));
    Ok(worlds)
}

/// The continuation point a cursor pins: the last row the caller already has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Continuation {
    /// Resume after this being id (ascending order).
    Being(EntityId),
    /// Resume after this `(tick, sequence)` pair (descending order).
    Event { tick: Tick, sequence: EventSequence },
}

/// A cursor after validation: which revision it was issued at, and where to continue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedCursor {
    /// The revision of the page the cursor came from.
    revision: Revision,
    /// The last row of that page.
    continuation: Continuation,
}

/// Rejects a request whose `world_id` is missing, malformed or names another world.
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

/// The `INVALID_ARGUMENT` for an unknown view name, naming the legal set.
fn unknown_view(text: &str, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(
        format!(
            "unknown view {text:?}; expected one of [\"world_overview\", \"being_list\", \"event_feed\"]"
        ),
        correlation_id,
    )
}

/// Applies §5.3 rule 2: default 100, reject 0 and anything above 500.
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

/// Decodes and validates a cursor against the request and the loaded world.
///
/// A cursor binds `(world_id, view, revision, last key)`. The world id is part of the
/// binding even though §5.3 lists only the other three: a cursor minted for world A must
/// never page world B, and revisions alone cannot tell them apart.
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

/// Encodes the continuation point of a page as an opaque cursor.
///
/// The format is `p1.<world_id>.<view>.<revision>.<key>`: the key is a base32 being id
/// for `being_list` and `<tick>-<sequence>` for `event_feed`. Clients must not parse it;
/// every component is validated on the way back in.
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

/// Builds one page, enforcing the row order and the payload budget.
///
/// `after` is the continuation a cursor pinned; `reset` may only be `true` for a page
/// built for an invalidated cursor (§5.3 rule 6). `history` is the archive, if the host
/// had one to hand: only `event_feed` uses it, and only to reach past the live log
/// (JOB-0090).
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

/// Builds the `world_overview` page content (exactly one row, §5.3's `1 / 1`).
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

/// Builds one `being_list` page in `being_id` ascending order.
fn being_page(
    state: &WorldState,
    after: Option<EntityId>,
    limit: u32,
) -> (Vec<ProjectionRow>, Option<Continuation>) {
    let capacity = limit as usize;
    let mut rows = Vec::new();
    let mut last: Option<EntityId> = None;
    let mut has_more = false;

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
        rows.push(ProjectionRow::Being(being_row(state, *id, being)));
        last = Some(*id);
    }

    let continuation = if has_more {
        last.map(Continuation::Being)
    } else {
        None
    };
    (rows, continuation)
}

/// Builds one `event_feed` page ordered `(tick desc, sequence desc)`.
///
/// The narrative vector is in append order, which is *not* the wire order: the fixture
/// and a replayed state may hold events whose ticks interleave. Sorting happens here,
/// server-side, as §5.3 rule 9 requires.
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

/// Projects one archived event into its wire row.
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

/// Projects one being into its wire row.
fn being_row(state: &WorldState, id: EntityId, being: &Being) -> BeingRow {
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
    }
}

/// Projects one event into its wire row.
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

/// The one-line summary of an event: `<kind> by <actor>`.
///
/// The payload is opaque per-system bytes, so the summary is rendered from the envelope
/// fields that are stable across systems. Clients treat it as display text only.
fn summary_text(event: &EventEnvelope) -> String {
    format!("{} by {}", event.kind(), actor_text(event.actor()))
}

/// Renders the actor of an event for [`EventRow::summary`].
fn actor_text(actor: EventActor) -> String {
    match actor {
        EventActor::System(system) => format!("system:{}", system.get()),
        EventActor::Entity(entity) => format!("entity:{}", entity.to_base32()),
        EventActor::User => "user".to_string(),
    }
}

/// Rejects a page whose encoded form is over [`MAX_PAGE_BYTES`] (§5.3 rule 8).
///
/// The byte count is the size of the JSON the client would receive, so the check covers
/// the envelope and the cursor too, not just the rows. Nothing is ever truncated: the
/// error names the next smaller page size from [`SHRINK_STEPS`].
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

    // A single-row view has nothing to shrink: suggesting `limit: 25` would send the
    // client after a page that still cannot exist, so the suggestion is only made for
    // views whose page is actually a slice of a longer list.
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

/// The next smaller page size from [`SHRINK_STEPS`], or `None` at the floor.
fn next_shrink_step(limit: u32) -> Option<u32> {
    SHRINK_STEPS.iter().copied().find(|step| *step < limit)
}

/// The `STALE_REVISION` error, carrying the full first page in its details.
///
/// §5.3 rule 7 makes `STALE_REVISION` the only invalidator of a cursor and pairs it with
/// `reset: true`. An [`ApiError`] has no row fields, so the page travels in
/// `details.page`; that keeps the code the client matches on *and* gives it the rows to
/// restart from, instead of an empty failure it would have to re-request.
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

/// Validates one [`WorldSummary`] the host returned.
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

/// Parses a canonical decimal `u64`: no sign, no leading zeros, no whitespace.
fn parse_canonical_u64(text: &str) -> Option<u64> {
    let value = text.parse::<u64>().ok()?;
    (value.to_string() == text).then_some(value)
}

/// Parses a canonical decimal `u32`, the domain width of an event sequence.
fn parse_canonical_u32(text: &str) -> Option<u32> {
    let value = text.parse::<u32>().ok()?;
    (value.to_string() == text).then_some(value)
}

/// Saturating `usize -> u32`: a count that cannot fit the wire type is clamped, because
/// no world state can hold more entities than the row type can describe.
fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Shortens an opaque client value for an error message.
///
/// A malformed cursor is attacker-controlled text; echoing it unbounded would let one
/// bad request bloat every log line that prints the error.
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
