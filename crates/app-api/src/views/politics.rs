//! Read model for the politics layer — systems 28/29/30.
//!
//! Three ledgers make up this layer: bureaucracy (appointments, removals, exams, reviews,
//! corruption, factionalism), diplomacy (envoys, marriages, treaties) and dynasty (ascensions,
//! turns, mandates, falls, successions, civil wars). All three are built by their own
//! `ledger(state, now)` entry point and all three expose their records as public fields, so
//! this view is a wire-shaping pass over published data.
//!
//! # The twelve-year window is the crate's, and it is reported
//!
//! Each ledger keeps permanent facts (an appointment, a treaty, an ascension) for the whole
//! log but keeps *flow* facts (an exam, an envoy, a mandate) only inside a
//! [`LEDGER_WINDOW_YEARS`] window measured from `now`. That policy is invisible in the ledger
//! itself, so [`PoliticsView`] carries `window_start_day` and `window_days`: a caller that
//! sees no exams can tell "none were taken" from "none inside the window" without guessing.
//!
//! # Dynasty phase is read from the turns, not recomputed
//!
//! A turn already records the phase it moved `from` and `to`, so the latest turn per faction
//! *is* the current phase. The view reports it that way rather than calling a predicate that
//! might disagree with the ledger about what "current" means.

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

/// One office held, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OfficeRow {
    /// The office holder.
    pub being: String,
    /// That being's name, when the world knows it.
    pub being_name: Option<String>,
    /// Grade, `1..=9`.
    pub grade: u8,
    /// How the office was entered, as a wire name.
    pub path: String,
    /// Day of appointment.
    pub day: u32,
}

/// One removal, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RemovalRow {
    /// The official removed.
    pub being: String,
    /// That being's name, when the world knows it.
    pub being_name: Option<String>,
    /// Cause wire name.
    pub cause: String,
    /// Day of removal.
    pub day: u32,
}

/// One exam, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExamRow {
    /// The candidate.
    pub being: String,
    /// That candidate's name, when the world knows it.
    pub being_name: Option<String>,
    /// Grade the exam was for.
    pub grade: u8,
    /// Score achieved.
    pub score: u16,
    /// Day it was sat.
    pub day: u32,
}

/// One review, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ReviewRow {
    /// The official reviewed.
    pub being: String,
    /// That official's name, when the world knows it.
    pub being_name: Option<String>,
    /// Grade before the review.
    pub before: u8,
    /// Grade after the review.
    pub after: u8,
    /// Whether the grade did not move.
    pub unchanged: bool,
    /// Day of review.
    pub day: u32,
}

/// One corruption case, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CorruptionRow {
    /// The official involved.
    pub being: String,
    /// That official's name, when the world knows it.
    pub being_name: Option<String>,
    /// Amount embezzled, in the layer's own units.
    pub amount: i64,
    /// Whether it was caught.
    pub caught: bool,
    /// Day it happened.
    pub day: u32,
}

/// One factionalist episode, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FactionalismRow {
    /// The faction involved.
    pub faction: String,
    /// That faction's name, when the world knows it.
    pub faction_name: Option<String>,
    /// Casualties it cost.
    pub casualties: u16,
    /// Day it happened.
    pub day: u32,
}

/// One envoy sent, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EnvoyRow {
    /// Sending side.
    pub from: String,
    /// Receiving side.
    pub to: String,
    /// Action wire name.
    pub action: String,
    /// Day it was sent.
    pub day: u32,
}

/// One envoy's result, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EnvoyOutcomeRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Result wire name.
    pub result: String,
    /// Day the result landed.
    pub day: u32,
}

/// One marriage, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MarriageRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Day it was made.
    pub day: u32,
}

/// One treaty act, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TreatyRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Action wire name.
    pub action: String,
    /// Day it was signed.
    pub day: u32,
}

/// One dynasty's ascendancy, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AscensionRow {
    /// The faction that ascended.
    pub faction: String,
    /// That faction's name, when the world knows it.
    pub faction_name: Option<String>,
    /// Era code, as the layer numbers them.
    pub era: u8,
    /// The era's name.
    pub era_name: String,
    /// Power at ascension, `0..=100`.
    pub power: u8,
    /// Day of ascension.
    pub day: u32,
}

/// One dynastic turn, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TurnRow {
    /// The faction turning.
    pub faction: String,
    /// That faction's name, when the world knows it.
    pub faction_name: Option<String>,
    /// Phase before, as a wire name.
    pub from: String,
    /// Phase after, as a wire name.
    pub to: String,
    /// Power at the turn.
    pub power: u8,
    /// Day of the turn.
    pub day: u32,
}

/// One mandate, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MandateRow {
    /// The faction mandated.
    pub faction: String,
    /// Points granted.
    pub points: u16,
    /// Cause wire name.
    pub cause: String,
    /// Day it was granted.
    pub day: u32,
}

/// One dynastic fall, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FallRow {
    /// The faction that fell.
    pub faction: String,
    /// Cause wire name.
    pub cause: String,
    /// Day it fell.
    pub day: u32,
}

/// One succession, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SuccessionRow {
    /// The faction handing over.
    pub from: String,
    /// The faction taking over.
    pub to: String,
    /// Day of succession.
    pub day: u32,
}

/// One civil war, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CivilWarRow {
    /// The winning faction.
    pub winner: String,
    /// The losing faction.
    pub loser: String,
    /// Day it ended.
    pub day: u32,
}

/// One faction's political standing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StandingRow {
    /// The faction.
    pub faction: String,
    /// That faction's name, when the world knows it.
    pub faction_name: Option<String>,
    /// Power score, `0..=100`.
    pub power_score: u8,
}

/// One pair's diplomatic relation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RelationRow {
    /// First side, in the layer's canonical pair order.
    pub first: String,
    /// Second side.
    pub second: String,
    /// Relation points, negative for hostility.
    pub points: i16,
    /// A label derived from the crate's own predicates: `alliance_ready`, `friendly`,
    /// `hostile` or `neutral`.
    pub standing: String,
}

/// Everything the politics layer has done, folded out of the fact log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PoliticsView {
    /// What the log held and what could be read of it.
    pub coverage: Coverage,
    /// First day the flow-fact window covers.
    pub window_start_day: u32,
    /// Width of that window, in days.
    pub window_days: u32,
    /// Offices currently held, in being id order.
    pub offices: Vec<OfficeRow>,
    /// Removals, oldest first.
    pub removals: Vec<RemovalRow>,
    /// Exams inside the window, oldest first.
    pub exams: Vec<ExamRow>,
    /// Reviews inside the window, oldest first.
    pub reviews: Vec<ReviewRow>,
    /// Corruption cases inside the window, oldest first.
    pub corruption: Vec<CorruptionRow>,
    /// Factionalist episodes inside the window, oldest first.
    pub factionalism: Vec<FactionalismRow>,
    /// Envoys sent inside the window, oldest first.
    pub envoys: Vec<EnvoyRow>,
    /// Envoy results inside the window, oldest first.
    pub envoy_outcomes: Vec<EnvoyOutcomeRow>,
    /// Marriages, oldest first.
    pub marriages: Vec<MarriageRow>,
    /// Treaties, oldest first.
    pub treaties: Vec<TreatyRow>,
    /// The faction currently holding the dynasty, if any.
    pub current_dynasty: Option<String>,
    /// Current dynasty faction's name, when known.
    pub current_dynasty_name: Option<String>,
    /// Ascensions, oldest first.
    pub ascensions: Vec<AscensionRow>,
    /// Dynastic turns, oldest first.
    pub turns: Vec<TurnRow>,
    /// Mandates inside the window, oldest first.
    pub mandates: Vec<MandateRow>,
    /// Falls, oldest first.
    pub falls: Vec<FallRow>,
    /// Successions, oldest first.
    pub successions: Vec<SuccessionRow>,
    /// Civil wars, oldest first.
    pub civil_wars: Vec<CivilWarRow>,
    /// Every faction's power score, in faction id order.
    pub standings: Vec<StandingRow>,
    /// Every faction pair's relation, in faction id order.
    pub relations: Vec<RelationRow>,
}

/// The kinds this view folds, each with the crate's own decoder.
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

/// Folds the politics layer out of `state`'s fact log, as of `now`.
///
/// `now` matters here in a way it does not for the other four layers: the ledger keeps flow
/// facts only for [`LEDGER_WINDOW_YEARS`] years back from `now`, so the same log read at two
/// different ticks legitimately disagrees about exams, envoys and mandates.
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

/// Every unordered faction pair's relation, labelled by the crate's own predicates.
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

/// Names a relation using the crate's predicates, most binding first.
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

/// The relations a caller has already keyed by pair, when it wants a lookup rather than a list.
#[must_use]
pub fn relations_by_pair(view: &PoliticsView) -> BTreeMap<(String, String), i16> {
    view.relations
        .iter()
        .map(|row| ((row.first.clone(), row.second.clone()), row.points))
        .collect()
}
