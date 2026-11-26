//! The six layer read models as one wire envelope.
//!
//! [`crate::views`] folds the event log into six per-layer read models — politics, military,
//! exploration, stage, industry and culture — and until this module existed nothing outside `app-api`
//! could reach them. This module is the envelope they travel in: the layer name, the world, the
//! tick the fold ran at, the [`Coverage`] verdict, and the layer's own view struct.
//!
//! # Why one envelope and a union body
//!
//! The six views differ in their bodies but agree on the four fields around them, so the
//! envelope carries the shared part once and [`LayerView`] carries the body. The body is an
//! untagged union, exactly like [`crate::projection::ProjectionRow`]: the wire is the bare view
//! object rather than an extra `{"politics": …}` nesting level, and
//! [`WorldLayerViewDto::layer`] — the same string the request carried — is what tells a client
//! which member it received.
//!
//! # What this module does not do
//!
//! No fold is re-implemented here: every body comes from its [`crate::views`] entry point
//! ([`politics_view`], [`military_view`], [`exploration_view`], [`stage_view`],
//! [`industry_view`], [`culture_view`]). That is deliberate — JOB-0059 froze those folds and
//! their tests, culture's fold is frozen by its own, and a second reading of the ledger here is
//! exactly how the two would drift.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use world_domain::{Tick, WorldId};
use world_sim::state::WorldState;

use crate::error::ApiError;
use crate::views::coverage::Coverage;
use crate::views::culture::{CultureView, culture_view};
use crate::views::exploration::{ExplorationView, exploration_view};
use crate::views::industry::{IndustryView, industry_view};
use crate::views::military::{MilitaryView, military_view};
use crate::views::politics::{PoliticsView, politics_view};
use crate::views::stage::{StageView, stage_view};

/// Stable `details.reason` for a `layer` outside [`LayerKind::NAMES`].
///
/// The ten [`crate::ErrorCode`] variants are a frozen closed set, so "that is not a layer"
/// cannot get a code of its own: it is the same structural mistake as any other bad argument,
/// and this string is what a UI branches on (the convention [`crate::approval`] already set).
pub const REASON_UNKNOWN_LAYER: &str = "unknown-layer";

/// The six simulated layers that have a read model.
///
/// The wire name ([`LayerKind::as_str`]) is the only name a caller sends. The enum exists so an
/// unknown layer is rejected once, up front, instead of reaching a fold that would answer with
/// an empty ledger and let the UI draw "nothing happened" for "you asked for nothing".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerKind {
    /// Systems 28/29/30: offices, dynasties, treaties, succession.
    Politics,
    /// Systems 31/32: wars, battles, sieges, ranks, armies.
    Military,
    /// Systems 33/34: dungeons, routes, colonies, contacts, quests.
    Exploration,
    /// Systems 35/36: the day's stage, its ambiance and its anchors.
    Stage,
    /// System 37: workshops, inventions, power rungs.
    Industry,
    /// System 24: works, buildings and festivals.
    ///
    /// Declared last on purpose: [`Self::NAMES`] is append-only wire vocabulary, so a layer
    /// joins at the end even though its system id is older than all the others here.
    Culture,
}

impl LayerKind {
    /// Every wire name, in declaration order.
    pub const NAMES: [&'static str; 6] = [
        "politics",
        "military",
        "exploration",
        "stage",
        "industry",
        "culture",
    ];

    /// Every kind, in declaration order.
    pub const ALL: [LayerKind; 6] = [
        LayerKind::Politics,
        LayerKind::Military,
        LayerKind::Exploration,
        LayerKind::Stage,
        LayerKind::Industry,
        LayerKind::Culture,
    ];

    /// The name a caller sends and a response echoes.
    pub const fn as_str(self) -> &'static str {
        match self {
            LayerKind::Politics => "politics",
            LayerKind::Military => "military",
            LayerKind::Exploration => "exploration",
            LayerKind::Stage => "stage",
            LayerKind::Industry => "industry",
            LayerKind::Culture => "culture",
        }
    }

    /// Parses a wire name; anything else is `None` (see [`Self::unknown_layer`]).
    ///
    /// The match is exact, not case-folded: the name is a wire value the UI sends, and
    /// accepting `Politics` here would put a second spelling of it in the vocabulary.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// The [`crate::ErrorCode::InvalidArgument`] an unknown `layer` produces.
    ///
    /// `text` is echoed verbatim so the message names what the caller actually sent, and the
    /// valid names are listed because the remedy is "send one of these", not "send something
    /// else".
    pub fn unknown_layer(text: &str, correlation_id: &str) -> ApiError {
        ApiError::invalid_argument(
            format!(
                "unknown layer {text:?}; expected one of {}",
                Self::NAMES.join(", ")
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_UNKNOWN_LAYER }))
    }

    /// Folds `state` into this layer's view at `now`.
    ///
    /// Three of the six folds look at the clock: politics and stage window their ledgers from
    /// `now`, and culture windows its own from `state.meta.tick` — the same value, since
    /// [`layer_view_dto`] passes `state.meta.tick` as `now`. The other three read the log as it
    /// stands.
    #[must_use]
    pub fn view(self, state: &WorldState, now: Tick) -> LayerView {
        match self {
            LayerKind::Politics => LayerView::Politics(Box::new(politics_view(state, now))),
            LayerKind::Military => LayerView::Military(Box::new(military_view(state))),
            LayerKind::Exploration => LayerView::Exploration(Box::new(exploration_view(state))),
            LayerKind::Stage => LayerView::Stage(Box::new(stage_view(state, now))),
            LayerKind::Industry => LayerView::Industry(Box::new(industry_view(state))),
            LayerKind::Culture => LayerView::Culture(Box::new(culture_view(state))),
        }
    }
}

/// A layer read-model request: which world, and which of the six layers.
///
/// Both fields travel as the caller sent them; the layer is validated on the world thread, the
/// same place [`crate::workspace::Workspace::projection_query`] validates `world_id`, so a bad
/// layer name fails through the same round trip as a bad world id instead of a second rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerViewRequest {
    /// The world to fold, 32-digit lowercase hex.
    pub world_id: String,
    /// The layer name, one of [`LayerKind::NAMES`].
    pub layer: String,
}

/// The body of one [`WorldLayerViewDto`]: one layer's read model.
///
/// The wire shape is the bare view object — no tag, no wrapper — exactly like
/// [`crate::projection::ProjectionRow`]: the envelope's `layer` selects the member, so a client
/// decodes the body with the layer it asked for. The Rust enum exists only so the six view
/// types share one field without a `serde_json::Value`.
///
/// Every variant is boxed. The six views differ by an order of magnitude in size (politics
/// carries eighteen row vectors, stage three), so holding them inline would make every answer
/// as large as the largest one and every move of it a memcpy of that size. A `Box` is
/// transparent to both `serde` and `ts_rs`: the JSON, and the generated TypeScript, are the
/// same as they would be unboxed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum LayerView {
    /// A `politics` body (system 28/29/30 ledgers).
    Politics(Box<PoliticsView>),
    /// A `military` body (system 31/32 ledgers).
    Military(Box<MilitaryView>),
    /// An `exploration` body (system 33/34 ledgers).
    Exploration(Box<ExplorationView>),
    /// A `stage` body (system 35/36 ledgers).
    Stage(Box<StageView>),
    /// An `industry` body (system 37 ledgers).
    Industry(Box<IndustryView>),
    /// A `culture` body (system 24 ledgers).
    Culture(Box<CultureView>),
}

impl LayerView {
    /// The coverage verdict this body carries.
    ///
    /// Every view reports its own coverage, so [`WorldLayerViewDto::coverage`] is this value
    /// repeated: all six answers then say "can this read model be trusted?" at one path,
    /// whatever the body is.
    #[must_use]
    pub fn coverage(&self) -> &Coverage {
        match self {
            LayerView::Politics(view) => &view.coverage,
            LayerView::Military(view) => &view.coverage,
            LayerView::Exploration(view) => &view.coverage,
            LayerView::Stage(view) => &view.coverage,
            LayerView::Industry(view) => &view.coverage,
            LayerView::Culture(view) => &view.coverage,
        }
    }

    /// Whether this body belongs to `kind`.
    ///
    /// What a client does with `layer`, done in Rust so the answer and the bodies cannot
    /// disagree about which layer a fold produced.
    #[must_use]
    pub const fn is_kind(&self, kind: LayerKind) -> bool {
        matches!(
            (self, kind),
            (LayerView::Politics(_), LayerKind::Politics)
                | (LayerView::Military(_), LayerKind::Military)
                | (LayerView::Exploration(_), LayerKind::Exploration)
                | (LayerView::Stage(_), LayerKind::Stage)
                | (LayerView::Industry(_), LayerKind::Industry)
                | (LayerView::Culture(_), LayerKind::Culture)
        )
    }
}

/// One layer's read model at one tick: the answer of `world_layer_view`.
///
/// The envelope is identical for all six layers; only [`WorldLayerViewDto::view`] differs.
/// Nothing here is a snapshot of the world's own types: `WorldState`, the ledgers and the event
/// log stay on the world thread, and this DTO is what crosses to a caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldLayerViewDto {
    /// The layer this body belongs to, exactly as requested: `politics`, `military`,
    /// `exploration`, `stage`, `industry` or `culture`.
    pub layer: String,

    /// The world the read model was folded from, 32-digit lowercase hex.
    pub world_id: String,

    /// The tick the fold ran at, as a decimal string (u64).
    ///
    /// Decimal string, not a JSON number: a JS `number` loses precision above 2^53.
    pub tick: String,

    /// What the fact log held for this layer's kinds when the fold ran.
    ///
    /// The same value as the body's own `coverage` field, hoisted so a client can ask "is this
    /// view complete?" without knowing which member of [`LayerView`] it received. See
    /// [`Coverage::verdict`] for the five states and what each one means.
    pub coverage: Coverage,

    /// The layer's own read model.
    pub view: LayerView,
}

/// Builds one layer's answer from an open world's state.
///
/// The tick is read once from `state` and used for both the fold and [`WorldLayerViewDto::tick`],
/// so the reported tick and the window the fold applied cannot disagree. `world_id` is passed in
/// rather than read back out of `state`: the session is the authority on which world is open
/// (the same reason `projection_query` takes the page's `world_id` as the answer).
#[must_use]
pub fn layer_view_dto(kind: LayerKind, world_id: WorldId, state: &WorldState) -> WorldLayerViewDto {
    let now = state.meta.tick;
    let view = kind.view(state, now);
    WorldLayerViewDto {
        layer: kind.as_str().to_string(),
        world_id: world_id.to_hex(),
        tick: now.to_string(),
        coverage: view.coverage().clone(),
        view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(byte: u8) -> WorldId {
        WorldId::from_bytes([byte; 16])
    }

    #[test]
    fn an_unknown_layer_is_invalid_argument_with_a_stable_reason() {
        // The code is frozen at ten variants, so the reason string is the branchable part; a
        // UI that shows "unknown layer" needs it, and the message names the valid set.
        let error = LayerKind::unknown_layer("politix", "corr-layer");
        assert_eq!(error.code, crate::ErrorCode::InvalidArgument);
        assert_eq!(error.correlation_id, "corr-layer");
        assert_eq!(
            error.details.expect("details")["reason"],
            REASON_UNKNOWN_LAYER
        );
        for name in LayerKind::NAMES {
            assert!(
                error.message.contains(name),
                "the message must list {name}: {}",
                error.message
            );
        }
        assert!(
            error.message.contains("politix"),
            "the message must echo what was sent: {}",
            error.message
        );
    }

    #[test]
    fn the_six_names_round_trip_and_nothing_else_parses() {
        for kind in LayerKind::ALL {
            assert_eq!(LayerKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(LayerKind::ALL.len(), LayerKind::NAMES.len());
        // Six layers: JOB-0059's five folds plus culture; a new one must be appended, not slotted
        // in, or the list a client shows and the list it can send would disagree.
        assert_eq!(
            LayerKind::NAMES,
            [
                "politics",
                "military",
                "exploration",
                "stage",
                "industry",
                "culture"
            ]
        );
        // Exactly six, no aliases: `Politics` and `politics ` are not wire values.
        assert_eq!(LayerKind::parse("Politics"), None);
        assert_eq!(LayerKind::parse("politics "), None);
        assert_eq!(LayerKind::parse(""), None);
    }

    #[test]
    fn every_layer_answers_in_the_same_envelope_and_round_trips() {
        // An empty world is enough for the envelope: what this pins is the shape (one tag, one
        // coverage, one body) and that each body decodes back to its own variant rather than to
        // a sibling's.
        let world_id = world(0x7A);
        let state = WorldState::default();

        for kind in LayerKind::ALL {
            let dto = layer_view_dto(kind, world_id, &state);
            assert_eq!(dto.layer, kind.as_str());
            assert_eq!(dto.world_id, world_id.to_hex());
            assert_eq!(dto.tick, state.meta.tick.to_string());
            assert!(dto.view.is_kind(kind), "the body must match the tag");
            assert_eq!(
                &dto.coverage,
                dto.view.coverage(),
                "the envelope repeats the body's coverage"
            );
            assert_eq!(
                dto.coverage.verdict(),
                "no_facts_written",
                "an empty log is the empty verdict, not an error"
            );

            let wire = serde_json::to_value(&dto).expect("the DTO serializes");
            assert_eq!(wire["layer"], serde_json::json!(kind.as_str()));
            assert_eq!(wire["tick"], serde_json::json!("0"));
            assert_eq!(wire["world_id"], serde_json::json!(world_id.to_hex()));
            assert!(
                wire["view"].is_object(),
                "the body is the bare view object, with no tag wrapper: {}",
                wire["view"]
            );
            assert!(
                wire["view"].get("coverage").is_some(),
                "the body keeps its own coverage field"
            );

            let back: WorldLayerViewDto =
                serde_json::from_value(wire).expect("the DTO round-trips");
            assert_eq!(back, dto);
        }
    }

    #[test]
    fn the_tick_is_a_decimal_string_on_the_wire() {
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(42);
        let dto = layer_view_dto(LayerKind::Stage, world(0x01), &state);
        assert_eq!(dto.tick, "42");
        let wire = serde_json::to_value(&dto).expect("serialize");
        assert_eq!(
            wire["tick"],
            serde_json::json!("42"),
            "a JSON number here would be a different wire shape"
        );
        assert!(
            wire["tick"].is_string(),
            "u64 ids and ticks travel as strings"
        );
    }
}
