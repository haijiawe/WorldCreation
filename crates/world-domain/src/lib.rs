//! # `world-domain` —— 确定性内核的纯词汇表
//!
//! 本 crate 持有标识符、逻辑时间、版本号、定点单位、调度词汇表以及各种边界信封。它刻意
//! 无行为：没有 IO、没有时钟、没有随机、没有数据库、没有网络、没有 `HashMap`，也没有任何
//! 行为。*使用*这套词汇表的模拟住在其他 crate 里。
//!
//! ```text
//! adapters ──command/proposal──▶ world-sim ──event──▶ projections / storage
//!                                    │
//!                                    └── everything it writes is typed by this crate
//! ```
//!
//! ## 为什么词汇表要自成一个 crate
//!
//! 这里的每个类型都由模拟、存储层、IPC 层以及生成的 TypeScript 契约共享。保持无依赖，意味
//! 着这里的一处改动无法把运行时依赖拖进确定性内核，而边界检查器能证明这一点：
//! `docs/dependency-rules.json` 不允许本 crate 有任何工作区依赖，并直接禁止 `tauri`、
//! `tokio`、`reqwest`、`rusqlite`、`react` 与 `rayon`。
//!
//! ## 在此编码的确定性规则
//!
//! - **实体 id** 来自 [`EntityIdAllocator`] 计数器加上 [`EntityKind`]，永不来自 UUID、墙钟、
//!   内存地址或哈希（`docs/05` §2.1）。
//! - **跨边界的时间**永远是 [`Tick`]；墙钟只决定要跑多少个 tick（`docs/05` §2.2）。
//! - **浮点**永不进入权威状态。[`units`] 是把 `f64` 变成定点单位的唯一位置，并且拒绝
//!   `NaN`/`±Infinity`（`docs/05` §2.3）。
//! - **没有映射遍历决定任何事情**：本 crate 里没有 `HashMap`，每个信封都按声明顺序编码
//!   自己的字段（`docs/10` §2.2）。
//!
//! ## 序列化约定
//!
//! 本 crate 中每一套封闭词汇表都有两种表示，且都来自同一份声明：
//!
//! | 格式种类 | 表示 |
//! |---|---|
//! | 人类可读（JSON：日志、夹具、契约生成） | 稳定的文本名，例如 `"being"` |
//! | 二进制（快照、IPC） | 显式的 `u8` 码，例如 `4` |
//!
//! 显式的 `u8` 码满足字节级确定性规则：枚举的标签宽度必须被声明，而不是从编码器的默认值
//! 继承。编码是冻结的：永不重编已有变体的编号，新变体追加下一个未使用的码。未知码与未知
//! 文本名在两条路径上都被拒绝，因此来自更新构建的载荷会大声失败，而不是被误读。
//!
//! Newtype 透明序列化（一个 [`Tick`] 就是裸数字，一个 [`WorldId`] 就是十六进制字符串），
//! 这让生成的契约既小又无歧义。
//!
//! ## 本 crate 刻意*不*定义什么
//!
//! - `System` trait、变更缓冲与提交流水线（JOB-0004）；
//! - 按种类划分的载荷 schema：这里的 [`Payload`] 是不透明字节；
//! - 快照容器头（`magic`、`format_version`、`codec`），它属于 `world-store`
//!   （`docs/10` §2.3）。
//!
//! 在往这里加行为之前先问一句。本 crate 中的一个函数，处在每一次重放的确定性路径上。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[macro_use]
mod macros;

pub mod calendar;
pub mod civil;
pub mod command;
pub mod decision;
pub mod envelope;
pub mod error;
pub mod id;
pub mod proposal;
pub mod provenance;
pub mod stage;
pub mod tech;
pub mod time;
pub mod units;
pub mod version;

pub use calendar::{CalendarError, LocalDateTime, WorldClock};
pub use command::{
    COMMAND_KIND_IMPROVE_PARCEL, COMMAND_KIND_ORDER_BEING, COMMAND_KIND_SET_CENSORSHIP,
    COMMAND_KIND_SET_CIVIL_LAW, COMMAND_KIND_SET_MARKET_TAX, COMMAND_KIND_SET_PARCEL_PRACTICE,
    COMMAND_KIND_TREASURY_GRANT, COMMAND_KINDS, COMMAND_SCHEMA_VERSION, CivilLawField,
    CivilLawPayload, IMPROVE_PARCEL_PAYLOAD_LEN, ImproveParcelPayload, MAX_CENSORSHIP_BP,
    MAX_IMPROVED_BP, MAX_PARCEL_PRACTICE_CODE, MAX_TAX_BP, ORDER_BEING_PAYLOAD_LEN,
    OrderBeingPayload, SET_CENSORSHIP_PAYLOAD_LEN, SET_CIVIL_LAW_PAYLOAD_LEN,
    SET_MARKET_TAX_PAYLOAD_LEN, SET_PARCEL_PRACTICE_PAYLOAD_LEN, SetCensorshipPayload,
    SetMarketTaxPayload, SetParcelPracticePayload, TREASURY_GRANT_PAYLOAD_LEN,
    TreasuryGrantPayload,
};
pub use decision::{CommandDecision, CommandDecisionRecord};
pub use envelope::{
    CausedBy, CommandEnvelope, ContextHash, EventActor, EventEnvelope, EventSequence, KindId,
    Payload, ProposalEnvelope, Source,
};
pub use error::{DomainError, InvalidEntityIdReason, PayloadDefect};
pub use id::{
    CommandId, ENTITY_ID_COUNTER_BITS, ENTITY_ID_MAX_COUNTER, ENTITY_ID_TEXT_LEN, EntityId,
    EntityIdAllocator, EntityKind, EventId, OperationId, ProposalId, WorldId,
};
pub use proposal::{
    BEING_ACTION_PAYLOAD_LEN, BEING_ACTION_SCHEMA_VERSION, BeingActionPayload, BeingIntent,
    PROPOSAL_KIND_BEING_ACTION,
};
pub use provenance::{
    Authority, DataClass, MAX_RESOLUTION_CHARS, MAX_SOURCE_CHARS, ObservedOn, Provenance,
    ProvenanceError, Resolution, SeedFingerprint, SourceRef, days_in_month, is_leap_year,
};
pub use stage::{Cadence, Stage, StateLens, SystemMetaDescriptor};
pub use tech::TechNode;
pub use time::{Revision, SystemId, Tick};
pub use units::{
    BasisPoints, CentiCelsius, CubicMetres, Grams, Litres, Meters, Millimetres, Money,
    SquareMetres, quantize_scaled_i32, quantize_scaled_i64, require_finite,
};
pub use version::{
    DatasetVersion, EventVersion, GeneratorVersion, ModelArtifactVersion, ProposalVersion,
    SchemaVersion, SnapshotVersion,
};

#[cfg(test)]
mod crate_tests {
    use super::*;

    #[test]
    fn the_crate_exposes_the_documented_vocabulary() {
        // 编译期冒烟测试：这些是其它 crate 依赖的名字。
        let _: WorldId = WorldId::from_bytes([0u8; 16]);
        let _: EntityId = EntityId::from_parts(EntityKind::Planet, 1).expect("valid");
        let _: Tick = Tick::ZERO;
        let _: Revision = Revision::ZERO;
        let _: SystemId = SystemId::ZERO;
        let _: SchemaVersion = SchemaVersion::CURRENT;
        let _: Money = Money::ZERO;
        let _: Grams = Grams::ZERO;
        let _: Meters = Meters::ZERO;
        let _: CentiCelsius = CentiCelsius::ZERO;
        let _: BasisPoints = BasisPoints::ZERO;
        let _: Stage = Stage::ValidateInputs;
        let _: StateLens = StateLens::Meta;
        let _: Cadence = Cadence::EVERY_TICK;
        let _: TechNode = TechNode::Fire;
        let _: Source = Source::User;
        let _: Payload = Payload::new(Vec::new());
        let _: KindId = KindId::new("world.set_flag").expect("valid");
        let _: EventSequence = EventSequence::FIRST;
        let _: ContextHash = ContextHash::from_bytes([0u8; 32]);
        let _: CommandId = CommandId::new("cmd").expect("valid");
        let _: ProposalId = ProposalId::new("prp").expect("valid");
        let _: OperationId = OperationId::new("op").expect("valid");
        let _: EventId = EventId::new("evt").expect("valid");
    }
}
