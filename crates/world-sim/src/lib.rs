//! WorldCreation 世界的确定性模拟内核。
//!
//! 本 crate 持有世界权威状态的*唯一*可变副本，也是唯一被允许推进它的代码。它暴露的一切都
//! 以「同样的输入在任何机器、任何一次运行上都产出逐字节相同的输出」为前提设计：
//!
//! * 状态是 [`state::WorldState`] 中的纯数据 —— 12 个字段（9 个基础分区 + `material` + `rules`
//!   + `world_ruleset`），字段只追加、不改序；
//! * 时间只通过定长整数 tick 前进，永不取自墙钟；
//! * 随机性只来自 `world-rng` 的 key，由
//!   `(world_seed, system_id, entity_id, tick, purpose_id, draw_index)` 派生；
//! * 系统是 `(state, tick, rng, events)` 的纯函数，返回一个变更集，由 applier 在改动任何
//!   东西之前完整校验。
//!
//! # 流水线
//!
//! 一次 [`advance_once`] 调用逐阶段跑完注册表：
//!
//! 1. 每个到期的系统读取 [`SystemContext`]，写出一个 [`ChangeSet`]；
//! 2. [`applier::apply`] 在触碰状态之前校验每一处变更，然后按稳定顺序落地；
//! 3. 成功则 tick 与 revision 前进，失败则该 tick 一无所获。
//!
//! 第一批（batch-1）系统集住在 [`systems`]。
//!
//! # 确定性规则
//!
//! 本 crate 中没有任何代码可以读时钟、开套接字或碰数据库。模拟唯一的时间概念是
//! [`world_domain::Tick`]，唯一的随机源是交给系统的 [`RngScope`]。每个实体集合都由有序映射
//! （[`std::collections::BTreeMap`]）持有，从而序列化顺序与遍历顺序在任何地方都一致。
//!
//! # 布局
//!
//! JOB-0004 契约点名的接缝（[`WorldState`]、[`System`]、[`SystemContext`]、
//! [`ChangeSet`]、[`SystemRegistry`]、[`applier::apply`]、[`advance_once`]、投影）就是
//! 其他 crate 编写代码所依据的冻结表面。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod agentfield;
pub mod aging;
pub mod almanac;
pub mod applier;
pub mod astro;
pub mod birth;
pub mod celestial;
pub mod change;
pub mod charter;
pub mod civil_water;
pub mod cognition;
pub mod command;
pub mod culture;
pub mod customs;
pub mod death;
pub mod economy;
pub mod error;
pub mod event;
pub mod exploration;
pub mod family;
pub mod fate_lifespan;
pub mod geo;
pub mod health;
pub mod industry;
pub mod inflation;
pub mod information;
pub mod inheritance;
pub mod labour;
pub mod law;
pub mod life;
pub mod material;
pub mod military;
pub mod nature;
pub mod opinion;
pub mod politics;
pub mod practice;
pub mod projection;
pub mod proposal;
pub mod registry;
pub mod religion;
pub mod retention;
pub mod rules;
pub mod seir;
pub mod session;
pub mod society;
pub mod sports;
pub mod stage;
pub mod state;
pub mod system;
pub mod systems;
pub mod terrain;
pub mod tick;
pub mod topsoil;
pub mod underworld;
pub mod water;

pub use applier::{ApplyContext, ApplyReport, apply};
pub use change::{ChangeSet, EventDraft, Mutation};
pub use cognition::{
    AnchorKind, ENERGY_REST_THRESHOLD, FateAnchor, Goal, HUNGER_FORAGE_THRESHOLD, MEMORY_CAP,
    Memory, MemoryKind, Mind, Mood, SOCIAL_MIN_ALIVE_AT_LOCATION, SYSTEM_COGNITION, anchor_for,
    decide_intent, derive_goal, has_food, mood_for, neighbours_alive, observe_memory,
};
pub use command::{
    AMOUNT_OVERFLOW, CommandOutcome, DUPLICATE_COMMAND, EVENT_COMMAND_ACCEPTED,
    EVENT_COMMAND_REJECTED, EVENT_PARCEL_PRACTICE_CHANGED, FUTURE_COMMAND, INVALID_PRACTICE,
    MALFORMED_COMMAND, STALE_COMMAND, SYSTEM_PLAYER_COMMAND, TREASURY_INSUFFICIENT, UNKNOWN_BEING,
    UNKNOWN_COMMAND_KIND, UNKNOWN_INTENT, UNKNOWN_MARKET, UNKNOWN_PARCEL,
};
pub use economy::{DEFAULT_TAX_BP, GoodSpec, MAX_PRICE_STEP_BP, harvest_grams, next_price, tax_on};
pub use error::{ApplyError, RegistryError, SimError, SystemError};
pub use event::{EVENT_ID_PREFIX, event_id_for};
pub use fate_lifespan::{
    FATE_PROXY_EPOCH, FATE_PROXY_YEAR_BASE, FateProfile, MAX_BASE_LIFESPAN_YEARS,
    MAX_FATE_LIFESPAN_YEARS, MIN_BASE_LIFESPAN_YEARS, MIN_FATE_LIFESPAN_YEARS, base_lifespan_years,
    birth_input, current_civil_year, day_element, fate_lifespan_days, fate_profile,
    favorable_element, resource_element, unfavorable_element,
};
// R84：生态生产者链的 OAT 预设。与 R82/R83 同一个 `world-hydro::sensitivity` 引擎，
// 只是模型换成 `nature::ecology` 的承载与增长纯函数。
pub use nature::ecology_sensitivity::{
    ECOLOGY_MAX_CAPACITY_G, ECOLOGY_PARAMETERS, EcologySensitivityInput, EcologySensitivityReport,
    EcologySensitivityRow, ecology_sensitivity,
};
pub use practice::{ParcelPractice, PracticeBook};
pub use projection::{
    BeingRow, EventRow, ProjectionCursor, ProjectionPage, ProjectionRow, ProjectionView,
    WorldOverviewRow, state_hash, try_state_hash,
};
pub use proposal::{
    ACCEPTED, AcceptedProposal, EVENT_PROPOSAL_ACCEPTED, EVENT_PROPOSAL_EXPIRED,
    EVENT_PROPOSAL_MALFORMED, EVENT_PROPOSAL_STALE, EVENT_PROPOSAL_UNKNOWN_KIND, INVALID_ARGUMENT,
    PERMISSION_DENIED, ProposalOutcome, STALE_PROPOSAL, SYSTEM_PROPOSAL_INTAKE,
    subject_fingerprint,
};
pub use registry::{ConflictKind, ParallelConflict, SystemRegistry};
pub use rules::{ExtractionYields, WorldRules};
// R48：土壤与侵蚀是 `world-hydro` 的纯函数。这里重导出一次，是为了让 `worldctl` 这类
// 已经依赖 `world-sim` 的调用方不必再加一条依赖边（依赖方向仍是 world-sim → world-hydro）。
pub use session::{
    Backpressure, DEFAULT_TICK_BUDGET, Divergence, Fingerprint, ReplayReport, SessionError,
    SessionState, SinkStep, WorldSession,
};
pub use society::{CivilizationStage, Faction, TechNode};
pub use state::{
    Being, CLIMATE_CODE_MAX, Civilization, DEFAULT_DAY_LENGTH_TICKS, DEFAULT_DAYS_PER_YEAR,
    DEFAULT_TICKS_PER_HOUR, Ecology, Economy, GoodId, GoodLedger, Location,
    MIN_SUPPORTED_STATE_SCHEMA_VERSION, Market, Narrative, Physical, Polity, Recipe, RecipeId,
    Region, STATE_SCHEMA_VERSION, Society, SpeciesRecord, SystemState, WorldMeta, WorldState,
    calibration_digest, default_clock, state_schema_supported,
};
pub use system::{RngScope, System, SystemContext};
pub use systems::{
    ALL_META, agriculture_system, calendar_system, chronicle_system, civilization_stage_system,
    cognition_system, consumption_system, contact_system, culture_system, customs_system,
    default_registry, faction_system, information_system, law_system, life_cycle_system,
    market_system, movement_system, narrative_system, needs_system, population_system,
    production_system, religion_system, resource_system, soil_system, sports_system,
    technology_system, trade_system, underworld_system,
};
pub use tick::{TickOutcome, advance_once};
pub use world_hydro::soil;

// `persist` 属于单独的 JOB-0004 分片；它由该分片的所有者声明，而不在
// here.
