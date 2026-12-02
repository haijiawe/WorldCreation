//! # app-api
//!
//! WorldCreation Studio 的应用层 API。
//!
//! 分层：`studio-host`（Tauri）依赖本 crate；本 crate 是组合根，因此它依赖自己所组合的领域
//! crate —— `world-domain`、`world-sim`，以及目录（catalog）背后那份存档索引所依赖的
//! `world-store`。它永不依赖 Tauri、UI 框架或桌面会话 —— 正因如此，整套 API（包括磁盘上的
//! 目录与世界会话持有者）才能在没有 GUI 的 CI 中做单元测试。
//!
//! 恰好为此存在两个模块：[`catalog`] 把磁盘上的存档索引转换成 §5.3 的 [`WorldSummary`]
//! 记录，[`workspace`] 则在一条 worker 线程背后持有唯一一个已打开的世界会话，因此跨到调用
//! 方的只有 [`ProjectionPage`]/[`WorldLayerViewDto`]/[`ApiError`]。

pub mod access;
pub mod advance;
pub mod ai;
pub mod api;
pub mod approval;
pub mod approval_host;
pub mod catalog;
pub mod command;
pub mod content;
pub mod diagnostics;
pub mod dto;
pub mod error;
pub mod export;
pub mod growth;
pub mod history;
pub mod layer_view;
pub mod materialise;
pub mod media;
pub mod model;
pub mod narrative;
pub mod projection;
pub mod sky;
pub mod state_view;
pub mod universe;
pub mod views;
pub mod workspace;

#[cfg(test)]
mod test_support;

pub use access::{
    ACCESS_ROLE_ENV, ACCESS_TOKEN_ENV, ACCESS_USER_ENV, AccessError, AccessUserView, Identity,
    Role, add_user, current_identity, current_role, denied, denied_identity, init_users,
    list_users, resolve_identity, token_digest, users_path,
};
pub use advance::{
    ADVANCE_DEADLINE, ADVANCE_MAX_TICKS, ADVANCE_SLICE_TICKS, AdvanceReport,
    REASON_ADVANCE_NOTHING_TO_DO, REASON_ADVANCE_TOO_MANY_TICKS,
};
pub use ai::{AiContext, AiModel, AiPump, AiPumpReport, AiStatusDto, Submission};
pub use api::{CONTRACT_VERSION, SCHEMA_VERSION, get_app_info};
pub use approval::{
    APPROVAL_TOOL_NAMES, ApprovalBatch, ApprovalDecideRequest, ApprovalDecisionDto,
    ApprovalRequestDto, ApprovalService, ApprovalSubmitRequest, DEFAULT_APPROVAL_LIMIT,
    MAX_APPROVAL_LIMIT, REASON_EMPTY_WINDOW, REASON_UNKNOWN_DECISION, REASON_UNKNOWN_DENIAL_REASON,
    REASON_UNKNOWN_SCOPE, REASON_UNKNOWN_TOOL, approval_limit, decision_from_wire,
    denial_from_code, parse_scope, static_tool_name,
};
pub use approval_host::{
    ApprovalAttach, ApprovalHost, REASON_AGENT_STORE_INCONSISTENT, REASON_AGENT_STORE_UNAVAILABLE,
};
pub use catalog::SaveIndexCatalog;
pub use command::{
    PlayerCommandRequest, PlayerCommandResult, submit_player_command,
    submit_player_command_authenticated,
};
pub use content::{
    ContentPackArchiveReport, ContentPackDetail, ContentPackFile, ContentPackFileContent,
    ContentPackList, ContentPackRejection, ContentPackSummary, ContentPackVerification,
    CreateContentPackRequest, CreatedWorldReport, create_pack, delete_pack, export_pack,
    import_pack, list_packs, read_pack, read_pack_file, verify_pack, write_pack_file,
};
pub use dto::{AppInfoDto, AppInfoRequest, ViewMode};
pub use error::{ApiError, ErrorCode};
pub use export::{
    CHART_FILE, ExportReport, FATE_EXPORT_KIND, FATE_EXPORT_REASONS, FATE_EXPORT_SCHEMA_VERSION,
    FateExportReport, ImportReport, content_hash_of, export_fate_chart, export_world, import_world,
    sha256_hex,
};
pub use history::{
    ARCHIVE_SCAN_LIMIT, COVERAGE_COMPLETE, COVERAGE_PARTIAL, DEFAULT_HISTORY_LIMIT,
    EntityHistoryDto, EntityHistoryRow, HistoryRequest, MAX_HISTORY_LIMIT, ORDER_NEWEST_FIRST,
    REASON_INVALID_ENTITY_ID, REASON_LIMIT_OUT_OF_RANGE, REASON_UNKNOWN_ENTITY, SOURCE_ARCHIVE,
    SOURCE_LIVE, SOURCE_STATE, entity_history,
};
pub use layer_view::{
    LayerKind, LayerView, LayerViewRequest, REASON_UNKNOWN_LAYER, WorldLayerViewDto, layer_view_dto,
};
pub use materialise::{
    BEINGS_PER_LOCATION, DEFAULT_START_BEINGS, GeneratedWorld, LOCATIONS_PER_REGION,
    MAX_START_BEINGS, REASON_ENTITY_ID_EXHAUSTED, REASON_FOUNDER_BIRTH, REASON_GENERATION_FAILED,
    REASON_START_POPULATION, REASON_UNENCODABLE_WORLD, REASON_UNKNOWN_ARCHETYPE,
    REASON_UNUSABLE_SEED, StartPopulation, digest_hex, generate, legal_archetypes, materialise,
    materialise_with_pack_population, materialise_with_population, output_digest, parse_archetype,
};
pub use media::{
    AssetState, MediaAssetDto, MediaGenerateRequest, MediaPaths, MediaStatusDto,
    REASON_MEDIA_BAD_PAYLOAD, REASON_MEDIA_BAD_REQUEST, REASON_MEDIA_CANCELLED,
    REASON_MEDIA_NOT_CONFIGURED, REASON_MEDIA_REJECTED, REASON_MEDIA_TIMEOUT,
    REASON_MEDIA_TOO_LARGE, REASON_MEDIA_UNAVAILABLE, REASON_MEDIA_WRITE_FAILED, SPEED_MILLI_MAX,
    SPEED_MILLI_MIN, StoredAsset, asset_url, generate_media, media_status, request_digest_hex,
};
pub use narrative::{
    DEFAULT_NARRATIVE_LIMIT, MAX_NARRATIVE_LIMIT, NarratedCandidate, NarrativeAttach,
    NarrativeBatch, NarrativeRequest, NarrativeRowDto, REASON_STORE_UNAVAILABLE,
    REASON_WORLD_NOT_FOUND, empty_narrative_batch, narrative_batch, narrative_limit,
    store_unavailable, submit_narrated, world_not_found,
};
pub use projection::{
    BeingRow, BirthRow, CalendarFields, DEFAULT_LIMIT, EventHistory, EventRow, MAX_LIMIT,
    MAX_PAGE_BYTES, ProjectionPage, ProjectionRequest, ProjectionRow, ProjectionView, SHRINK_STEPS,
    UNBOUND_CORRELATION_ID, WorldCatalog, WorldOverviewRow, WorldSummary, list_worlds,
    projection_query, projection_query_with_correlation_id, projection_query_with_history,
};
pub use state_view::{
    REASON_UNKNOWN_STATE_LAYER, StateLayerKind, StateView, StateViewRequest, WorldStateViewDto,
    state_view_dto,
};
pub use universe::{
    PlanetRow, StarRow, StarSystemRow, UniverseMapPage, UniverseMapRequest, UniverseTotals,
    universe_map, universe_map_with_correlation_id,
};
pub use workspace::{
    AdvanceAnswer, CreatedWorldAnswer, EntityHistoryAnswer, LayerViewAnswer, ProjectionAnswer,
    REPLY_TIMEOUT, SessionUse, StateViewAnswer, Workspace,
};
