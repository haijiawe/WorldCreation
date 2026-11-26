//! Read model for the stage layer — systems 35/36.
//!
//! Two ledgers make up this layer: [`AmbianceLedger`] (the mood facts that colour a stretch of
//! days) and [`AnchorLedger`] (fate anchors: a being's story is due to turn, and then it either
//! resolves or it lapses). Both fold with a `now`, because both are *windowed*: an ambiance
//! fact survives [`AMBIANCE_WINDOW_DAYS`], an anchor survives [`ANCHOR_WINDOW_DAYS`]. The view
//! therefore reports the day it was folded for, along with the two windows' effect, so a caller
//! never has to guess why a fact it expected is absent.
//!
//! # Anchors are the one place a code beats a name
//!
//! [`AnchorKind`] is a cognition type with a stable wire code and no string form. Rather than
//! invent a mapping here — a second source of truth that would drift the moment the crate adds
//! a kind — the view exposes `kind_code` and lets the crate stay the only place that decides
//! what a kind is called. The *cause* does have a string form, and that is what the UI shows.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::{EventEnvelope, Tick};
use world_sim::culture;
use world_sim::stage::ambiance::{self, AmbianceFact, EVENT_KIND_AMBIANCE};
use world_sim::stage::anchor::{
    self, AnchorFact, EVENT_KIND_ANCHOR_DUE, EVENT_KIND_ANCHOR_MISSED, EVENT_KIND_ANCHOR_RESOLVED,
};
use world_sim::stage::{AMBIANCE_WINDOW_DAYS, ANCHOR_WINDOW_DAYS};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// One ambiance fact, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AmbianceRow {
    /// Kind wire name.
    pub kind: String,
    /// Kind wire code.
    pub kind_code: u8,
    /// The lighting this kind implies, for a renderer that wants it.
    pub lighting: String,
    /// Weight in basis points.
    pub weight_bp: u16,
    /// Intensity in basis points, as the crate scales it.
    pub intensity_bp: i32,
    /// Reason wire name.
    pub reason: String,
    /// Day it was filed.
    pub day: u32,
    /// Day it stops covering.
    pub expire_day: u32,
    /// Whether it still colours the day the view was folded for.
    pub covers_today: bool,
}

/// One fate anchor, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnchorRow {
    /// The being the anchor is about.
    pub subject: String,
    /// That being's name, when the world knows it.
    pub subject_name: Option<String>,
    /// Anchor kind wire code; the crate owns the code-to-kind mapping.
    pub kind_code: u8,
    /// Cause wire name.
    pub cause: String,
    /// Cause label, as the crate words it.
    pub cause_label: String,
    /// Day it was filed.
    pub day: u32,
    /// Day it is due.
    pub due_day: u32,
    /// Last day it may still resolve.
    pub grace_day: u32,
    /// Whether it resolved.
    pub resolved: bool,
    /// Whether it lapsed unresolved.
    pub missed: bool,
    /// Years left before it lapses, from the folded day.
    pub years_left: u32,
}

/// Everything the stage layer has staged, folded out of the fact log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StageView {
    /// What the log held and what could be read of it.
    pub coverage: Coverage,
    /// The day this view was folded for.
    pub day: u32,
    /// Ambiance facts inside the window, oldest first.
    pub ambiance: Vec<AmbianceRow>,
    /// Ambiance facts still covering the folded day.
    pub ambiance_active: u32,
    /// Fate anchors inside the window, oldest first.
    pub anchors: Vec<AnchorRow>,
    /// Anchors due on the folded day and still open.
    pub anchors_fireable: u32,
    /// Anchors whose grace ran out on the folded day.
    pub anchors_lapsed: u32,
    /// How many days of ambiance facts this view keeps.
    ///
    /// The ledger drops anything older before it is shown, so `coverage.facts_matched` can
    /// legitimately exceed the number of rows below. This field says by how much, instead of
    /// leaving the caller to guess why the log and the view disagree.
    pub ambiance_window_days: u32,
    /// How many days of fate anchors this view keeps, with the same caveat.
    pub anchor_window_days: u32,
}

/// The kinds this view folds, each with the crate's own decoder.
const STAGE_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_AMBIANCE, decodes_ambiance),
    (EVENT_KIND_ANCHOR_DUE, decodes_anchor),
    (EVENT_KIND_ANCHOR_RESOLVED, decodes_anchor),
    (EVENT_KIND_ANCHOR_MISSED, decodes_anchor),
];

fn decodes_ambiance(event: &EventEnvelope) -> bool {
    AmbianceFact::from_event(event).is_some()
}

fn decodes_anchor(event: &EventEnvelope) -> bool {
    AnchorFact::from_event(event).is_some()
}

/// Folds the stage layer out of `state`'s fact log, as of `now`.
///
/// Both ledgers are windowed from `now`, so the same log read at two ticks legitimately
/// disagrees about what is still worth showing.
#[must_use]
pub fn stage_view(state: &WorldState, now: Tick) -> StageView {
    let day = culture::day_of(state, now);
    let days_per_year = u32::try_from(culture::days_per_year(state)).unwrap_or(u32::MAX);
    let ambiance = ambiance::AmbianceLedger::fold(state, now);
    let anchors = anchor::AnchorLedger::fold(state, now);

    let ambiance_rows: Vec<AmbianceRow> = ambiance
        .facts()
        .iter()
        .map(|fact| AmbianceRow {
            kind: fact.kind.as_str().to_owned(),
            kind_code: fact.kind.code(),
            lighting: fact.kind.lighting().to_owned(),
            weight_bp: fact.weight_bp,
            intensity_bp: fact.intensity_bp(),
            reason: fact.reason.as_str().to_owned(),
            day: fact.day,
            expire_day: fact.expire_day,
            covers_today: fact.covers(day),
        })
        .collect();

    StageView {
        coverage: coverage_of(state, STAGE_KINDS),
        day,
        ambiance_active: u32::try_from(ambiance_rows.iter().filter(|row| row.covers_today).count())
            .unwrap_or(u32::MAX),
        ambiance: ambiance_rows,
        anchors: anchors
            .records()
            .iter()
            .map(|record| AnchorRow {
                subject: record.subject.to_base32(),
                subject_name: display_name(state, record.subject),
                kind_code: record.kind.code(),
                cause: record.cause.as_str().to_owned(),
                cause_label: record.cause.label().to_owned(),
                day: record.day,
                due_day: record.due_day,
                grace_day: record.grace_day,
                resolved: record.resolved,
                missed: record.missed,
                years_left: record.years_left(day, days_per_year),
            })
            .collect(),
        anchors_fireable: u32::try_from(anchors.fireable_on(day).len()).unwrap_or(u32::MAX),
        anchors_lapsed: u32::try_from(anchors.lapsed_on(day).len()).unwrap_or(u32::MAX),
        ambiance_window_days: AMBIANCE_WINDOW_DAYS,
        anchor_window_days: ANCHOR_WINDOW_DAYS,
    }
}
