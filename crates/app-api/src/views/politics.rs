//! 政治层（politics）的读模型 —— 系统 28/29/30。
//!
//! 本层由三本账组成：官僚（bureaucracy：任命、革职、科举、考课、贪腐、党争）、外交
//! （diplomacy：使节、联姻、条约）与王朝（dynasty：登基、轮替、天命、倾覆、继承、内战）。
//! 三者都由各自的 `ledger(state, now)` 入口构建，且都把记录暴露为公开字段，因此本视图只是
//! 对已发布数据做一次面向传输格式的整理。
//!
//! # 十二年窗口属于本 crate，并且会被如实报告
//!
//! 每本账都对整份日志保留永久性事实（一次任命、一份条约、一次登基），但只对从 `now` 起算、
//! 位于 [`LEDGER_WINDOW_YEARS`] 窗口内的 *流量* 事实（一次科举、一名使节、一次天命）予以保留。
//! 该策略在账本身中不可见，因此 [`PoliticsView`] 携带 `window_start_day` 与 `window_days`：
//! 调用方看到“没有科举”时，无需猜测就能区分“一场都没考过”与“窗口内没有”。
//!
//! # 王朝阶段从轮替记录读取，而非重新推算
//!
//! 一次轮替已经记录了它 `from` 与 `to` 所移动的阶段，因此每个阵营最新的轮替 *就是* 当前阶段。
//! 视图照此报告，而不是调用某个可能与账在“当前”含义上产生分歧的谓词。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::{EntityId, EventEnvelope, Tick};
use world_sim::culture;
use world_sim::politics::bureaucracy::{
    self, Appointment, Corruption, Exam, Factionalism, Removal, Review,
};
use world_sim::politics::bureaucracy::{
    EVENT_KIND_APPOINTMENT, EVENT_KIND_CORRUPTION, EVENT_KIND_EXAM, EVENT_KIND_FACTIONALISM,
    EVENT_KIND_REMOVAL, EVENT_KIND_REVIEW,
};
use world_sim::politics::diplomacy::{
    self, EVENT_KIND_ENVOY_RESULT, EVENT_KIND_ENVOY_SENT, EVENT_KIND_MARRIAGE, EVENT_KIND_TREATY,
};
use world_sim::politics::dynasty::{
    self, CivilWar, Dynastic, DynastyTurn, EVENT_KIND_ASCENDED, EVENT_KIND_CIVIL_WAR,
    EVENT_KIND_EXTINCT, EVENT_KIND_MANDATE, EVENT_KIND_SUCCESSOR, EVENT_KIND_TURN, Fall, Mandate,
    Succession,
};
use world_sim::politics::{LEDGER_WINDOW_YEARS, Relation, power_score};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// 一个在任职位，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OfficeRow {
    /// 该职位的持有者。
    pub being: String,
    /// 该 being 的名字（当世界知晓时）。
    pub being_name: Option<String>,
    /// 品级，`1..=9`。
    pub grade: u8,
    /// 以何种途径入仕，用 wire 名称表示。
    pub path: String,
    /// 任命之日。
    pub day: u32,
}

/// 一次革职，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RemovalRow {
    /// 被革职的官员。
    pub being: String,
    /// 该 being 的名字（当世界知晓时）。
    pub being_name: Option<String>,
    /// 原因 wire 名称。
    pub cause: String,
    /// 革职之日。
    pub day: u32,
}

/// 一场科举，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExamRow {
    /// 应试的考生。
    pub being: String,
    /// 该考生的名字（当世界知晓时）。
    pub being_name: Option<String>,
    /// 这场科举所对应的品级。
    pub grade: u8,
    /// 取得的成绩。
    pub score: u16,
    /// 应考之日。
    pub day: u32,
}

/// 一次考课，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ReviewRow {
    /// 被考课的官员。
    pub being: String,
    /// 该官员的名字（当世界知晓时）。
    pub being_name: Option<String>,
    /// 考课前的品级。
    pub before: u8,
    /// 考课后的品级。
    pub after: u8,
    /// 品级是否未发生变动。
    pub unchanged: bool,
    /// 考课之日。
    pub day: u32,
}

/// 一起贪腐案件，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CorruptionRow {
    /// 涉案的官员。
    pub being: String,
    /// 该官员的名字（当世界知晓时）。
    pub being_name: Option<String>,
    /// 侵吞的数额，采用本层自己的单位。
    pub amount: i64,
    /// 是否被查获。
    pub caught: bool,
    /// 事发之日。
    pub day: u32,
}

/// 一次党争事件，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FactionalismRow {
    /// 涉事的阵营。
    pub faction: String,
    /// 该阵营的名字（当世界知晓时）。
    pub faction_name: Option<String>,
    /// 造成的伤亡人数。
    pub casualties: u16,
    /// 事发之日。
    pub day: u32,
}

/// 一名被派出的使节，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EnvoyRow {
    /// 派出方。
    pub from: String,
    /// 接收方。
    pub to: String,
    /// 动作 wire 名称。
    pub action: String,
    /// 派出之日。
    pub day: u32,
}

/// 一名使节的结果，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EnvoyOutcomeRow {
    /// 第一方，按本层规范的配对顺序排列。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 结果 wire 名称。
    pub result: String,
    /// 结果落定之日。
    pub day: u32,
}

/// 一桩联姻，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MarriageRow {
    /// 第一方，按本层规范的配对顺序排列。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 缔结之日。
    pub day: u32,
}

/// 一起条约行为，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TreatyRow {
    /// 第一方，按本层规范的配对顺序排列。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 动作 wire 名称。
    pub action: String,
    /// 签署之日。
    pub day: u32,
}

/// 一个王朝的登基，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AscensionRow {
    /// 登基的阵营。
    pub faction: String,
    /// 该阵营的名字（当世界知晓时）。
    pub faction_name: Option<String>,
    /// 纪元代号，按本层的编号方式。
    pub era: u8,
    /// 纪元的名称。
    pub era_name: String,
    /// 登基时的权力值，`0..=100`。
    pub power: u8,
    /// 登基之日。
    pub day: u32,
}

/// 一次王朝轮替，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TurnRow {
    /// 发生轮替的阵营。
    pub faction: String,
    /// 该阵营的名字（当世界知晓时）。
    pub faction_name: Option<String>,
    /// 之前的阶段，用 wire 名称表示。
    pub from: String,
    /// 之后的阶段，用 wire 名称表示。
    pub to: String,
    /// 轮替时的权力值。
    pub power: u8,
    /// 轮替之日。
    pub day: u32,
}

/// 一次天命，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MandateRow {
    /// 获得天命的阵营。
    pub faction: String,
    /// 授予的点数。
    pub points: u16,
    /// 原因 wire 名称。
    pub cause: String,
    /// 授予之日。
    pub day: u32,
}

/// 一次王朝倾覆，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FallRow {
    /// 倾覆的阵营。
    pub faction: String,
    /// 原因 wire 名称。
    pub cause: String,
    /// 倾覆之日。
    pub day: u32,
}

/// 一次继承，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SuccessionRow {
    /// 移交的阵营。
    pub from: String,
    /// 接掌的阵营。
    pub to: String,
    /// 继承之日。
    pub day: u32,
}

/// 一场内战，按 UI 展示的形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CivilWarRow {
    /// 获胜的阵营。
    pub winner: String,
    /// 落败的阵营。
    pub loser: String,
    /// 结束之日。
    pub day: u32,
}

/// 一个阵营的政治地位。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StandingRow {
    /// 该阵营。
    pub faction: String,
    /// 该阵营的名字（当世界知晓时）。
    pub faction_name: Option<String>,
    /// 权力评分，`0..=100`。
    pub power_score: u8,
}

/// 一对阵营的外交关系。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RelationRow {
    /// 第一方，按本层规范的配对顺序排列。
    pub first: String,
    /// 第二方。
    pub second: String,
    /// 关系点数，为负表示敌对。
    pub points: i16,
    /// 由本 crate 自身谓词导出的标签：`alliance_ready`、`friendly`、
    /// `hostile` 或 `neutral`。
    pub standing: String,
}

/// 政治层所做的一切，从事实日志中折叠而来。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PoliticsView {
    /// 日志持有什么，以及能从中读出什么。
    pub coverage: Coverage,
    /// 流量事实窗口覆盖的第一天。
    pub window_start_day: u32,
    /// 该窗口的宽度，以天计。
    pub window_days: u32,
    /// 当前在任的职位，按 being id 顺序。
    pub offices: Vec<OfficeRow>,
    /// 革职记录，最早的在前。
    pub removals: Vec<RemovalRow>,
    /// 窗口内的科举，最早的在前。
    pub exams: Vec<ExamRow>,
    /// 窗口内的考课，最早的在前。
    pub reviews: Vec<ReviewRow>,
    /// 窗口内的贪腐案件，最早的在前。
    pub corruption: Vec<CorruptionRow>,
    /// 窗口内的党争事件，最早的在前。
    pub factionalism: Vec<FactionalismRow>,
    /// 窗口内派出的使节，最早的在前。
    pub envoys: Vec<EnvoyRow>,
    /// 窗口内的使节结果，最早的在前。
    pub envoy_outcomes: Vec<EnvoyOutcomeRow>,
    /// 联姻记录，最早的在前。
    pub marriages: Vec<MarriageRow>,
    /// 条约记录，最早的在前。
    pub treaties: Vec<TreatyRow>,
    /// 当前执掌王朝的阵营（若有）。
    pub current_dynasty: Option<String>,
    /// 当前王朝阵营的名字（当知晓时）。
    pub current_dynasty_name: Option<String>,
    /// 登基记录，最早的在前。
    pub ascensions: Vec<AscensionRow>,
    /// 王朝轮替记录，最早的在前。
    pub turns: Vec<TurnRow>,
    /// 窗口内的天命，最早的在前。
    pub mandates: Vec<MandateRow>,
    /// 倾覆记录，最早的在前。
    pub falls: Vec<FallRow>,
    /// 继承记录，最早的在前。
    pub successions: Vec<SuccessionRow>,
    /// 内战记录，最早的在前。
    pub civil_wars: Vec<CivilWarRow>,
    /// 每个阵营的权力评分，按阵营 id 顺序。
    pub standings: Vec<StandingRow>,
    /// 每一对阵营的关系，按阵营 id 顺序。
    pub relations: Vec<RelationRow>,
}

/// 本视图折叠的事件种类，每一种都配以本 crate 自己的解码器。
const POLITICS_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_APPOINTMENT, decodes_appointment),
    (EVENT_KIND_REMOVAL, decodes_removal),
    (EVENT_KIND_EXAM, decodes_exam),
    (EVENT_KIND_REVIEW, decodes_review),
    (EVENT_KIND_CORRUPTION, decodes_corruption),
    (EVENT_KIND_FACTIONALISM, decodes_factionalism),
    (EVENT_KIND_ENVOY_SENT, decodes_envoy),
    (EVENT_KIND_ENVOY_RESULT, decodes_envoy_outcome),
    (EVENT_KIND_MARRIAGE, decodes_marriage),
    (EVENT_KIND_TREATY, decodes_treaty),
    (EVENT_KIND_ASCENDED, decodes_ascension),
    (EVENT_KIND_TURN, decodes_turn),
    (EVENT_KIND_MANDATE, decodes_mandate),
    (EVENT_KIND_EXTINCT, decodes_fall),
    (EVENT_KIND_SUCCESSOR, decodes_succession),
    (EVENT_KIND_CIVIL_WAR, decodes_civil_war),
];

fn decodes_appointment(event: &EventEnvelope) -> bool {
    Appointment::from_event(event).is_some()
}

fn decodes_removal(event: &EventEnvelope) -> bool {
    Removal::from_event(event).is_some()
}

fn decodes_exam(event: &EventEnvelope) -> bool {
    Exam::from_event(event).is_some()
}

fn decodes_review(event: &EventEnvelope) -> bool {
    Review::from_event(event).is_some()
}

fn decodes_corruption(event: &EventEnvelope) -> bool {
    Corruption::from_event(event).is_some()
}

fn decodes_factionalism(event: &EventEnvelope) -> bool {
    Factionalism::from_event(event).is_some()
}

fn decodes_envoy(event: &EventEnvelope) -> bool {
    diplomacy::Envoy::from_event(event).is_some()
}

fn decodes_envoy_outcome(event: &EventEnvelope) -> bool {
    diplomacy::EnvoyOutcome::from_event(event).is_some()
}

fn decodes_marriage(event: &EventEnvelope) -> bool {
    diplomacy::Marriage::from_event(event).is_some()
}

fn decodes_treaty(event: &EventEnvelope) -> bool {
    diplomacy::Treaty::from_event(event).is_some()
}

fn decodes_ascension(event: &EventEnvelope) -> bool {
    Dynastic::from_event(event).is_some()
}

fn decodes_turn(event: &EventEnvelope) -> bool {
    DynastyTurn::from_event(event).is_some()
}

fn decodes_mandate(event: &EventEnvelope) -> bool {
    Mandate::from_event(event).is_some()
}

fn decodes_fall(event: &EventEnvelope) -> bool {
    Fall::from_event(event).is_some()
}

fn decodes_succession(event: &EventEnvelope) -> bool {
    Succession::from_event(event).is_some()
}

fn decodes_civil_war(event: &EventEnvelope) -> bool {
    CivilWar::from_event(event).is_some()
}

/// 把政治层从 `state` 的事实日志中折叠出来，以 `now` 为基准。
///
/// `now` 在这里的重要性不同于另外四层：账对流量事实只保留从 `now` 起算的 [`LEDGER_WINDOW_YEARS`]
/// 年内的部分，因此同一份日志在两个不同 tick 读取时，对科举、使节与天命的结论可以合理地不一致。
#[must_use]
pub fn politics_view(state: &WorldState, now: Tick) -> PoliticsView {
    let bureaucracy = bureaucracy::ledger(state, now);
    let diplomacy = diplomacy::ledger(state, now);
    let dynasty = dynasty::ledger(state, now);

    let days_per_year = culture::days_per_year(state);
    let window_days =
        u32::try_from(LEDGER_WINDOW_YEARS.saturating_mul(days_per_year)).unwrap_or(u32::MAX);
    let day_now = culture::day_of(state, now);
    let window_start_day = day_now.saturating_sub(window_days);

    let current_dynasty = dynasty.current();

    PoliticsView {
        coverage: coverage_of(state, POLITICS_KINDS),
        window_start_day,
        window_days,
        offices: bureaucracy
            .offices
            .iter()
            .map(|(being, appointment)| OfficeRow {
                being: being.to_base32(),
                being_name: display_name(state, *being),
                grade: appointment.grade,
                path: appointment.path.as_str().to_owned(),
                day: appointment.day,
            })
            .collect(),
        removals: bureaucracy
            .removals
            .iter()
            .map(|removal| RemovalRow {
                being: removal.being.to_base32(),
                being_name: display_name(state, removal.being),
                cause: removal.cause.as_str().to_owned(),
                day: removal.day,
            })
            .collect(),
        exams: bureaucracy
            .exams
            .iter()
            .map(|exam| ExamRow {
                being: exam.being.to_base32(),
                being_name: display_name(state, exam.being),
                grade: exam.grade,
                score: exam.score,
                day: exam.day,
            })
            .collect(),
        reviews: bureaucracy
            .reviews
            .iter()
            .map(|review| ReviewRow {
                being: review.being.to_base32(),
                being_name: display_name(state, review.being),
                before: review.before,
                after: review.after,
                unchanged: review.unchanged(),
                day: review.day,
            })
            .collect(),
        corruption: bureaucracy
            .corruption
            .iter()
            .map(|case| CorruptionRow {
                being: case.being.to_base32(),
                being_name: display_name(state, case.being),
                amount: case.amount,
                caught: case.caught,
                day: case.day,
            })
            .collect(),
        factionalism: bureaucracy
            .factionalism
            .iter()
            .map(|episode| FactionalismRow {
                faction: episode.faction.to_base32(),
                faction_name: display_name(state, episode.faction),
                casualties: episode.casualties,
                day: episode.day,
            })
            .collect(),
        envoys: diplomacy
            .envoys
            .iter()
            .map(|envoy| EnvoyRow {
                from: envoy.from.to_base32(),
                to: envoy.to.to_base32(),
                action: envoy.action.as_str().to_owned(),
                day: envoy.day,
            })
            .collect(),
        envoy_outcomes: diplomacy
            .outcomes
            .iter()
            .map(|outcome| EnvoyOutcomeRow {
                first: outcome.pair.0.to_base32(),
                second: outcome.pair.1.to_base32(),
                result: outcome.result.as_str().to_owned(),
                day: outcome.day,
            })
            .collect(),
        marriages: diplomacy
            .marriages
            .iter()
            .map(|marriage| MarriageRow {
                first: marriage.pair.0.to_base32(),
                second: marriage.pair.1.to_base32(),
                day: marriage.day,
            })
            .collect(),
        treaties: diplomacy
            .treaties
            .iter()
            .map(|treaty| TreatyRow {
                first: treaty.pair.0.to_base32(),
                second: treaty.pair.1.to_base32(),
                action: treaty.action.as_str().to_owned(),
                day: treaty.day,
            })
            .collect(),
        current_dynasty: current_dynasty.map(|faction| faction.to_base32()),
        current_dynasty_name: current_dynasty.and_then(|faction| display_name(state, faction)),
        ascensions: dynasty
            .ascensions
            .iter()
            .map(|ascension| AscensionRow {
                faction: ascension.faction.to_base32(),
                faction_name: display_name(state, ascension.faction),
                era: ascension.era,
                era_name: ascension.era_name().to_owned(),
                power: ascension.power,
                day: ascension.day,
            })
            .collect(),
        turns: dynasty
            .turns
            .iter()
            .map(|turn| TurnRow {
                faction: turn.faction.to_base32(),
                faction_name: display_name(state, turn.faction),
                from: turn.from.as_str().to_owned(),
                to: turn.to.as_str().to_owned(),
                power: turn.power,
                day: turn.day,
            })
            .collect(),
        mandates: dynasty
            .mandates
            .iter()
            .map(|mandate| MandateRow {
                faction: mandate.faction.to_base32(),
                points: mandate.points,
                cause: mandate.cause.as_str().to_owned(),
                day: mandate.day,
            })
            .collect(),
        falls: dynasty
            .falls
            .iter()
            .map(|fall| FallRow {
                faction: fall.faction.to_base32(),
                cause: fall.cause.as_str().to_owned(),
                day: fall.day,
            })
            .collect(),
        successions: dynasty
            .successions
            .iter()
            .map(|succession| SuccessionRow {
                from: succession.from.to_base32(),
                to: succession.to.to_base32(),
                day: succession.day,
            })
            .collect(),
        civil_wars: dynasty
            .civil_wars
            .iter()
            .map(|war| CivilWarRow {
                winner: war.winner.to_base32(),
                loser: war.loser.to_base32(),
                day: war.day,
            })
            .collect(),
        standings: state
            .society
            .factions
            .keys()
            .map(|faction| StandingRow {
                faction: faction.to_base32(),
                faction_name: display_name(state, *faction),
                power_score: power_score(state, *faction),
            })
            .collect(),
        relations: relations_of(state, &diplomacy, day_now),
    }
}

/// 每一对无序阵营之间的关系，用本 crate 自身的谓词加以标注。
fn relations_of(
    state: &WorldState,
    diplomacy: &diplomacy::DiplomacyLedger,
    day: u32,
) -> Vec<RelationRow> {
    let factions: Vec<EntityId> = state.society.factions.keys().copied().collect();
    let mut rows = Vec::new();
    for (index, first) in factions.iter().enumerate() {
        for second in factions.iter().skip(index + 1) {
            let relation = diplomacy.relation_between(*first, *second, day);
            rows.push(RelationRow {
                first: first.to_base32(),
                second: second.to_base32(),
                points: relation.points(),
                standing: standing_of(&relation).to_owned(),
            });
        }
    }
    rows
}

/// 用本 crate 的谓词为一个关系命名，约束力最强者优先。
fn standing_of(relation: &Relation) -> &'static str {
    if relation.alliance_ready() {
        "alliance_ready"
    } else if relation.friendly() {
        "friendly"
    } else if relation.hostile() {
        "hostile"
    } else {
        "neutral"
    }
}

/// 调用方已按配对键好的关系，适用于它想要查表而非列表的场景。
#[must_use]
pub fn relations_by_pair(view: &PoliticsView) -> BTreeMap<(String, String), i16> {
    view.relations
        .iter()
        .map(|row| ((row.first.clone(), row.second.clone()), row.points))
        .collect()
}
