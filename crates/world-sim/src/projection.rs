//! Read-only projection types and the replay fingerprint.
//!
//! This module deliberately contains **types only** — the serialization of these values
//! into the app-facing contract belongs to `app-api`. What lives here is the vocabulary
//! both sides agree on, plus [`state_hash`], which is the single fingerprint used for
//! replay comparison and for snapshot payload hashing.
//!
//! A projection page is a snapshot of one view at one [`Revision`]:
//!
//! * `revision` is the revision the rows were read at;
//! * `reset` tells the caller that its cursor is stale and the page is a full refresh
//!   rather than a continuation;
//! * `next_cursor` is `None` when the view has no more rows.
//!
//! Cursors are opaque to the client: they carry no world semantics beyond "where to
//! continue".

use serde::{Deserialize, Serialize};
use world_domain::{
    BasisPoints, EntityId, EventActor, EventSequence, KindId, Revision, Tick, WorldId,
};

use crate::state::WorldState;

/// The read-only views a client can page through.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionView {
    /// One row summarising the world.
    WorldOverview,
    /// One row per being.
    BeingList,
    /// One row per committed event, newest last.
    EventFeed,
}

impl ProjectionView {
    /// Every view, in the order the contract lists them.
    pub const ALL: [Self; 3] = [Self::WorldOverview, Self::BeingList, Self::EventFeed];

    /// The stable wire name of the view.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::WorldOverview => "world_overview",
            Self::BeingList => "being_list",
            Self::EventFeed => "event_feed",
        }
    }
}

/// An opaque continuation token for paging a projection.
///
/// The wrapped number is a row offset in the current revision. Clients must treat it as
/// opaque: its interpretation is the projection layer's business.
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct ProjectionCursor(pub u64);

/// One page of a projection at a fixed revision.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectionPage {
    /// The revision the rows were read at.
    pub revision: Revision,
    /// `true` when the caller's cursor was stale and this page is a full refresh.
    pub reset: bool,
    /// The rows of this page.
    pub rows: Vec<ProjectionRow>,
    /// Where to continue, or `None` when the view is exhausted.
    pub next_cursor: Option<ProjectionCursor>,
}

impl ProjectionPage {
    /// Creates an empty page at `revision` that is not a reset.
    #[must_use]
    pub const fn empty(revision: Revision) -> Self {
        Self {
            revision,
            reset: false,
            rows: Vec::new(),
            next_cursor: None,
        }
    }
}

/// One row of a projection page.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionRow {
    /// A row of [`ProjectionView::WorldOverview`].
    WorldOverview(WorldOverviewRow),
    /// A row of [`ProjectionView::BeingList`].
    Being(BeingRow),
    /// A row of [`ProjectionView::EventFeed`].
    Event(EventRow),
}

/// Summary of the whole world.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WorldOverviewRow {
    /// Identity of the world.
    pub world_id: WorldId,
    /// Display name of the world.
    pub name: String,
    /// Current logical tick.
    pub tick: Tick,
    /// Current revision.
    pub revision: Revision,
    /// Number of beings still alive.
    pub alive_beings: u32,
    /// Number of locations known to the world.
    pub locations: u32,
    /// Number of committed events.
    pub events: u64,
}

/// One being, as shown in a list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BeingRow {
    /// Being identity.
    pub id: EntityId,
    /// Display name.
    pub name: String,
    /// Current location.
    pub location: EntityId,
    /// Hunger in basis points.
    pub hunger: BasisPoints,
    /// Energy in basis points.
    pub energy: BasisPoints,
    /// Whether the being is alive.
    pub alive: bool,
}

/// One committed event, as shown in the feed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    /// Sequence number of the event.
    pub sequence: EventSequence,
    /// Tick the event was committed at.
    pub tick: Tick,
    /// Event kind.
    pub kind: KindId,
    /// Entity the event is about.
    pub subject: EntityId,
    /// Actor that caused the event.
    pub actor: EventActor,
}

/// Fingerprints `state` as `blake3(postcard(state))`.
///
/// This is the replay fingerprint: two runs that produce the same value from the same
/// inputs produced the same history, byte for byte. It is also the bytes the snapshot
/// layer hashes into `payload_hash`, so a snapshot and a live world agree.
///
/// # Panics
///
/// Panics only if postcard cannot encode the state. Every field of [`WorldState`] is a
/// plain integer, string, map, sequence or nested struct of those, so encoding into a
/// growable buffer has no failing case in practice. Callers that must not panic should use
/// [`try_state_hash`].
#[must_use]
pub fn state_hash(state: &WorldState) -> [u8; 32] {
    try_state_hash(state).expect("postcard encoding of WorldState cannot fail")
}

/// Fallible form of [`state_hash`].
///
/// # Errors
///
/// Returns the codec failure if postcard rejects the state, which indicates a broken
/// `Serialize` implementation rather than bad data.
pub fn try_state_hash(state: &WorldState) -> Result<[u8; 32], world_store::CodecError> {
    let bytes = world_store::Codec::Postcard.serialize(state)?;
    Ok(*blake3::hash(&bytes).as_bytes())
}
