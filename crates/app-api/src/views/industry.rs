//! Read model for the industry layer — system 37.
//!
//! Three ledgers make up this layer, and each one already folds its own fact kinds:
//! [`WorkshopLedger`] (workshops founded and expanded), [`InventionLedger`] (inventions filed)
//! and [`PowerLedger`] (the rungs of the power ladder). [`IndustryView`] runs all three over
//! the same log and adds names and coverage; it does not re-derive anything the crates expose.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EventEnvelope;
use world_sim::industry::invention::EVENT_KIND_INVENTION;
use world_sim::industry::power::EVENT_KIND_POWER_UPGRADE;
use world_sim::industry::workshop::{EVENT_KIND_WORKSHOP_EXPANDED, EVENT_KIND_WORKSHOP_FOUNDED};
use world_sim::industry::{
    Expansion, Invention, InventionLedger, PowerLedger, PowerLevel, PowerRung, Workshop,
    WorkshopLedger,
};
use world_sim::state::WorldState;

use super::coverage::{Coverage, FactDecoder, coverage_of};
use super::display_name;

/// One workshop, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorkshopRow {
    /// Decimal workshop id assigned by the layer.
    pub workshop_id: String,
    /// Where it stands.
    pub location: String,
    /// That location's name, when the world knows it.
    pub location_name: Option<String>,
    /// Who founded it.
    pub founder: String,
    /// That founder's name, when the world knows it.
    pub founder_name: Option<String>,
    /// Scale wire name, e.g. `artisan`.
    pub scale: String,
    /// Scale wire code, `1..=5`.
    pub scale_code: u8,
    /// How many hands the workshop employs at this scale.
    pub workforce: u32,
    /// Speciality wire name.
    pub specialty: String,
    /// Day it was founded.
    pub day: u32,
}

/// One invention, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InventionRow {
    /// Decimal invention id assigned by the layer.
    pub invention_id: String,
    /// Who filed it.
    pub inventor: String,
    /// That inventor's name, when the world knows it.
    pub inventor_name: Option<String>,
    /// Invention kind wire name.
    pub kind: String,
    /// The power level the invention belongs to.
    pub level: String,
    /// Efficiency in basis points, `2_000..=10_000`.
    pub efficiency_bp: i32,
    /// Day it was filed.
    pub day: u32,
}

/// One rung of the power ladder, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PowerRungRow {
    /// Level wire name, e.g. `early_steam`.
    pub level: String,
    /// Level wire code, `1..=5`.
    pub level_code: u8,
    /// Day the level was reached.
    pub day: u32,
}

/// Everything the industry layer has done, folded out of the fact log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct IndustryView {
    /// What the log held and what could be read of it.
    pub coverage: Coverage,
    /// Workshops in foundation order.
    pub workshops: Vec<WorkshopRow>,
    /// Whether the workshop ceiling is reached.
    pub workshops_full: bool,
    /// Inventions in filing order.
    pub inventions: Vec<InventionRow>,
    /// Whether the invention ceiling is reached.
    pub inventions_full: bool,
    /// Mean invention efficiency in basis points, when anything was invented.
    pub mean_efficiency_bp: Option<i32>,
    /// Current power level wire name.
    pub power_level: String,
    /// Current power level wire code.
    pub power_level_code: u8,
    /// Whether every rung has been reached.
    pub power_complete: bool,
    /// The next rung's wire name, when one is left.
    pub power_next: Option<String>,
    /// Rungs reached so far, oldest first.
    pub power_rungs: Vec<PowerRungRow>,
}

/// The kinds this view folds, each with the crate's own decoder.
const INDUSTRY_KINDS: &[(&str, FactDecoder)] = &[
    (EVENT_KIND_WORKSHOP_FOUNDED, decodes_workshop),
    (EVENT_KIND_WORKSHOP_EXPANDED, decodes_expansion),
    (EVENT_KIND_INVENTION, decodes_invention),
    (EVENT_KIND_POWER_UPGRADE, decodes_power_rung),
];

fn decodes_workshop(event: &EventEnvelope) -> bool {
    Workshop::from_event(event).is_some()
}

fn decodes_expansion(event: &EventEnvelope) -> bool {
    Expansion::from_event(event).is_some()
}

fn decodes_invention(event: &EventEnvelope) -> bool {
    Invention::from_event(event).is_some()
}

fn decodes_power_rung(event: &EventEnvelope) -> bool {
    PowerRung::from_event(event).is_some()
}

/// Folds the industry layer out of `state`'s fact log.
///
/// The three ledgers are rebuilt with their own `from_events` entry points, so this function
/// inherits every rule they already implement — id derivation, ceilings, expansion handling —
/// and adds only the wire shapes and the coverage signal.
#[must_use]
pub fn industry_view(state: &WorldState) -> IndustryView {
    let events = &state.narrative.events;
    let workshops = WorkshopLedger::from_events(events);
    let inventions = InventionLedger::from_events(events);
    let power = PowerLedger::from_events(events);

    IndustryView {
        coverage: coverage_of(state, INDUSTRY_KINDS),
        workshops: workshops
            .workshops()
            .into_iter()
            .map(|workshop| workshop_row(state, &workshop))
            .collect(),
        workshops_full: workshops.is_full(),
        inventions: inventions
            .inventions()
            .iter()
            .map(|invention| invention_row(state, invention))
            .collect(),
        inventions_full: inventions.is_full(),
        mean_efficiency_bp: inventions.mean_efficiency_bp(),
        power_level: power.current().as_str().to_owned(),
        power_level_code: power.current().code(),
        power_complete: power.is_complete(),
        power_next: power.next().map(|level| level.as_str().to_owned()),
        power_rungs: power
            .rungs()
            .iter()
            .map(|rung| PowerRungRow {
                level: rung.level.as_str().to_owned(),
                level_code: rung.level.code(),
                day: rung.day,
            })
            .collect(),
    }
}

fn workshop_row(state: &WorldState, workshop: &Workshop) -> WorkshopRow {
    WorkshopRow {
        workshop_id: workshop.workshop_id.to_string(),
        location: workshop.location.to_base32(),
        location_name: display_name(state, workshop.location),
        founder: workshop.founder.to_base32(),
        founder_name: display_name(state, workshop.founder),
        scale: workshop.scale.as_str().to_owned(),
        scale_code: workshop.scale.code(),
        workforce: workshop.scale.workforce(),
        specialty: workshop.specialty.as_str().to_owned(),
        day: workshop.day,
    }
}

fn invention_row(state: &WorldState, invention: &Invention) -> InventionRow {
    InventionRow {
        invention_id: invention.invention_id.to_string(),
        inventor: invention.inventor.to_base32(),
        inventor_name: display_name(state, invention.inventor),
        kind: invention.kind.as_str().to_owned(),
        level: invention.level.as_str().to_owned(),
        efficiency_bp: invention.efficiency_bp,
        day: invention.day,
    }
}

/// Resolves a [`PowerLevel`] back from its code, for callers that round-trip the wire shape.
#[must_use]
pub fn power_level_of(code: u8) -> Option<PowerLevel> {
    PowerLevel::from_code(code)
}
