//! What a being wants when no model is available.
//!
//! `world-ai` may propose an action for a being ([`BeingIntent`]) through the proposal
//! intake channel, but a world must keep moving when the model is offline, rate-limited
//! or simply not configured. This module is that fallback: [`decide_intent`] is a **pure
//! function** of `(state, being, tick)` that never reads a clock, never draws random
//! numbers and never allocates from a runtime source, so an offline world is as
//! deterministic as an online one.
//!
//! # Who is allowed to call it
//!
//! [`crate::systems::cognition_system`] decides for every living being that has no
//! intent yet *this tick* (see [`crate::state::Society::intents_decided_at`]). A model
//! proposal landed earlier in the same tick therefore always wins; a decision taken now
//! always replaces an intent left over from an earlier tick. Both halves of that rule
//! are load-bearing:
//!
//! * deciding unconditionally would overwrite the model in the same tick;
//! * deciding only when the intent map is empty would leave an expired intent in place
//!   forever, because [`crate::state::Society::intents`] is never cleared.
//!
//! # The decision order
//!
//! The order is a contract, not an implementation detail: a hungry being that is also
//! exhausted must eat first, and a being at a fate anchor is doing what the story says
//! *before* its body's complaints are consulted. The list below is exhaustive and each
//! step is pinned by a test in `tests/cognition.rs`.
//!
//! | # | condition | intent |
//! |---|-----------|--------|
//! | 1 | being missing or not [`crate::state::Being::alive`] | [`BeingIntent::Idle`] |
//! | 2 | a [`FateAnchor`] on this tick for this being | anchored kind (see below) |
//! | 3 | hunger `>=` [`HUNGER_FORAGE_THRESHOLD`] and food is available here | [`BeingIntent::Forage`] |
//! | 4 | hunger `>=` [`HUNGER_FORAGE_THRESHOLD`] and no food is available here | [`BeingIntent::Move`] |
//! | 5 | energy `<=` [`ENERGY_REST_THRESHOLD`] | [`BeingIntent::Rest`] |
//! | 6 | goal is [`Goal::Belong`] and at least [`SOCIAL_MIN_ALIVE_AT_LOCATION`] living
//! beings are at the location (the decided being included) | [`BeingIntent::Socialize`] |
//! | 7 | otherwise | [`BeingIntent::Idle`] |
//!
//! The anchor mapping of step 2 is deliberate and closed:
//! [`AnchorKind::Doom`] makes a being stop and rest, [`AnchorKind::Rise`] makes it travel,
//! and [`AnchorKind::TurningPoint`] makes it seek other people. When a being has more than
//! one anchor on the same tick the first one in the vector wins, because anchors are stored
//! in authoring order and re-reading them must not depend on a sort that the state does not
//! preserve.
//!
//! # What "food is available here" means
//!
//! Two sources are consulted, and **either one is enough**:
//!
//! 1. the market at the being's location, when it carries a [`GoodId::GRAIN`] ledger with a
//!    positive `stock` (the economy's own figure, the one the consumption and market
//!    systems trade against);
//! 2. the location's own [`crate::state::Location::food_stock`], (the pre-economy figure
//!    that [`crate::systems::resource_system`] regenerates), used as a fallback when the
//!    location has no market or no grain ledger.
//!
//! Only when **both** sources are empty or absent is there no food, which sends a hungry
//! being into [`BeingIntent::Move`] instead of a pointless [`BeingIntent::Forage`] at an
//! empty market. Taking the union rather than "market wins when present" is what keeps a
//! world whose economy regressed to an empty ledger from starving next to a full larder.
//!
//! # Mood and memory are derived, never authored
//!
//! [`Mind::mood`] is **derive-on-write**: the applier recomputes it from the current state
//! whenever a mind write lands (see [`crate::applier`]). There is deliberately no
//! `SetMindMood` mutation — a mood is an opinion about the state, and letting two systems
//! author it independently would let them disagree with the world. [`Mind::goal`] and
//! [`Mind::memories`] *are* authored, through
//! [`crate::change::Mutation::SetMindGoal`] and
//! [`crate::change::Mutation::PushMemory`].
//!
//! # Bounded memory
//!
//! [`Mind::memories`] is a ring of at most [`MEMORY_CAP`] recollections, oldest dropped
//! first. A being that has lived ten thousand ticks does not carry ten thousand memories;
//! it carries its last thirty-two, which is what keeps a long-running world's state file
//! from growing without bound.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};
use world_domain::{BasisPoints, BeingIntent, EntityId, Grams, SystemId, Tick};

use crate::state::WorldState;

/// The system id of [`crate::systems::cognition_system`].
///
/// It lives here, next to the rules the system applies, because two other places need the
/// number without needing the system: [`crate::applier`] authorises `SetBeingIntent` from
/// this id, and [`crate::state::Society::intents_decided_at`] documents it. Registered
/// systems are `1..=999`, so `15` is inside the reserved range and does not collide with
/// the non-registered proposal intake (`1000`).
pub const SYSTEM_COGNITION: SystemId = SystemId::new(15);

/// How many recollections one mind keeps before the oldest is dropped.
///
/// Thirty-two is a product decision, not a storage accident: the batch needs the *latest*
/// experiences (did I eat? was I attacked? did the anchor fire?) and a power of two keeps
/// the ring cheap to inspect in the archive view.
pub const MEMORY_CAP: usize = 32;

/// Hunger at or above which a being looks for food (`8000` basis points, 80 %).
pub const HUNGER_FORAGE_THRESHOLD: BasisPoints = BasisPoints::new(8_000);

/// Energy at or below which a being rests (`2000` basis points, 20 %).
pub const ENERGY_REST_THRESHOLD: BasisPoints = BasisPoints::new(2_000);

/// Living beings that must be at a location, **the decided being included**, before a
/// [`Goal::Belong`] being socialises there.
///
/// The count is self-inclusive on purpose: the frozen contract phrases the rule as "alive
/// beings at location >= 2", which counts the actor, so one companion is enough company. This
/// is deliberately different from [`crate::cognition::neighbours_alive`], which excludes the
/// actor and is used to fill the mood meter.
pub const SOCIAL_MIN_ALIVE_AT_LOCATION: usize = 2;

/// Hunger at or below which a being counts as fed for [`Goal::Prosper`] (`2000` bp).
pub const PROSPER_HUNGER_MAX: BasisPoints = BasisPoints::new(2_000);

/// Energy at or above which a being counts as rested for [`Goal::Prosper`] (`8000` bp).
pub const PROSPER_ENERGY_MIN: BasisPoints = BasisPoints::new(8_000);

/// Safety gained per living neighbour, in basis points (`2500`, a quarter of full).
pub const SAFETY_PER_NEIGHBOUR: i32 = 2_500;

/// Neighbours beyond this many add no further safety (four of them fill the meter).
pub const SAFETY_FULL_NEIGHBOURS: usize = 4;

/// Salience of a recollection about a fate anchor.
pub const SALIENCE_FATE_ANCHOR: BasisPoints = BasisPoints::new(10_000);

/// Salience of a recollection about moving (`3000`, a routine event).
pub const SALIENCE_MOVED: BasisPoints = BasisPoints::new(3_000);

/// Salience of a recollection about meeting somebody (`5000`, worth retelling).
pub const SALIENCE_MET: BasisPoints = BasisPoints::new(5_000);

/// What kind of thing a being remembers.
///
/// Closed on purpose: a memory is a *typed* fact that projections and the archive view can
/// group by, not a free-form log line. Adding a variant is a contract change.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryKind {
    /// The being was fed.
    Ate,
    /// The being went hungry.
    Starved,
    /// The being recovered.
    Rested,
    /// The being travelled.
    Moved,
    /// The being met somebody.
    Met,
    /// The being was told something by an outside author (a model, a script).
    WasTold,
    /// The being lived through a [`FateAnchor`].
    FateAnchor,
}

impl MemoryKind {
    /// Every kind, in wire-code order. Used by exhaustive tests and projections.
    pub const ALL: [Self; 7] = [
        Self::Ate,
        Self::Starved,
        Self::Rested,
        Self::Moved,
        Self::Met,
        Self::WasTold,
        Self::FateAnchor,
    ];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Ate => 0,
            Self::Starved => 1,
            Self::Rested => 2,
            Self::Moved => 3,
            Self::Met => 4,
            Self::WasTold => 5,
            Self::FateAnchor => 6,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Ate),
            1 => Some(Self::Starved),
            2 => Some(Self::Rested),
            3 => Some(Self::Moved),
            4 => Some(Self::Met),
            5 => Some(Self::WasTold),
            6 => Some(Self::FateAnchor),
            _ => None,
        }
    }

    /// The stable text form, used by logs, projections and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ate => "ate",
            Self::Starved => "starved",
            Self::Rested => "rested",
            Self::Moved => "moved",
            Self::Met => "met",
            Self::WasTold => "was_told",
            Self::FateAnchor => "fate_anchor",
        }
    }

    /// Inverse of [`Self::as_str`], accepting only the exact lowercase spelling.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// One thing a being remembers: when it happened, what it was, how much it mattered.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    /// The tick the experience happened at.
    pub tick: Tick,
    /// What kind of experience it was.
    pub kind: MemoryKind,
    /// How much it mattered, `0..=10_000` basis points.
    ///
    /// Salience is a weight for later selection (what does this being bring up?), not a
    /// clamp on storage: every memory that is pushed is kept until [`MEMORY_CAP`] evicts
    /// it, however small its salience.
    pub salience: BasisPoints,
}

impl Memory {
    /// Creates a memory.
    #[must_use]
    pub const fn new(tick: Tick, kind: MemoryKind, salience: BasisPoints) -> Self {
        Self {
            tick,
            kind,
            salience,
        }
    }
}

/// How a being feels, in basis points.
///
/// A mood is **derived on write**, never authored: see the module documentation. The three
/// components are computed by [`mood_for`] and refreshed by the applier whenever a mind
/// write lands.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mood {
    /// How safe the being feels; from the number of living neighbours (see
    /// [`SAFETY_PER_NEIGHBOUR`]).
    pub safety: BasisPoints,
    /// How fed the being feels; the complement of its hunger.
    pub satiety: BasisPoints,
    /// How much the being feels it belongs; full only for a [`Goal::Belong`] being that has
    /// company.
    pub belonging: BasisPoints,
}

impl Mood {
    /// The all-zero mood: unsafe, starving, alone. This is what a mind starts with.
    pub const ZERO: Self = Self {
        safety: BasisPoints::ZERO,
        satiety: BasisPoints::ZERO,
        belonging: BasisPoints::ZERO,
    };
}

impl Default for Mood {
    fn default() -> Self {
        Self::ZERO
    }
}

/// What a being is trying to achieve, beyond this tick's [`BeingIntent`].
///
/// A goal is coarser and more durable than an intent: an intent is one tick's action, a
/// goal explains a run of actions. [`Goal::SeekMeaning`] is only reachable through a
/// [`AnchorKind::TurningPoint`] — a being does not decide on its own that its life needs a
/// story.
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum Goal {
    /// Stay fed and breathing.
    #[default]
    Survive,
    /// Find and keep company.
    Belong,
    /// Build something beyond survival.
    Prosper,
    /// Look for meaning after a turning point.
    SeekMeaning,
}

impl Goal {
    /// Every goal, in wire-code order. Used by exhaustive tests.
    pub const ALL: [Self; 4] = [
        Self::Survive,
        Self::Belong,
        Self::Prosper,
        Self::SeekMeaning,
    ];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Survive => 0,
            Self::Belong => 1,
            Self::Prosper => 2,
            Self::SeekMeaning => 3,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Survive),
            1 => Some(Self::Belong),
            2 => Some(Self::Prosper),
            3 => Some(Self::SeekMeaning),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Survive => "survive",
            Self::Belong => "belong",
            Self::Prosper => "prosper",
            Self::SeekMeaning => "seek_meaning",
        }
    }

    /// Inverse of [`Self::as_str`], accepting only the exact lowercase spelling.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|goal| goal.as_str() == text)
    }
}

/// Everything a being carries in its head: recollections, mood and goal.
///
/// # Why the memories are a `VecDeque` and not a `Vec`
///
/// Eviction drops the *oldest* memory, which is the front of a queue. [`MEMORY_CAP`] makes
/// this a ring buffer, so the cost of remembering one more thing is constant and the
/// memory footprint of a being is bounded however long the world runs.
///
/// # Why death does not reclaim a mind
///
/// A dead being's [`Mind`] stays in [`crate::state::Narrative::minds`]. There is no delete
/// mutation, and inventing one would let the universe forget a person while
/// [`crate::state::Society::beings`] still holds the record — the two maps would drift and
/// a replay would depend on which one a system happened to read. The invariant that keeps
/// this honest is `minds.keys() ⊆ beings.keys()`: a mind is created for a being and never
/// outlives it, because the only writer is
/// [`crate::systems::cognition_system`], which visits living beings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Mind {
    /// The most recent recollections, oldest first, at most [`MEMORY_CAP`] of them.
    pub memories: VecDeque<Memory>,
    /// How the being feels about the world right now.
    ///
    /// **Derive-on-write:** this is not an independent input. [`mood_for`] computes it from
    /// the current state and the applier refreshes it whenever
    /// [`crate::change::Mutation::SetMindGoal`] or
    /// [`crate::change::Mutation::PushMemory`] lands. Do not look for a mutation that sets
    /// a mood; there is none, because two authors of one opinion is how a being ends up
    /// happy while it starves.
    pub mood: Mood,
    /// What the being is trying to achieve over a run of ticks.
    pub goal: Goal,
}

impl Default for Mind {
    fn default() -> Self {
        Self {
            memories: VecDeque::new(),
            mood: Mood::ZERO,
            goal: Goal::Survive,
        }
    }
}

impl Mind {
    /// Records one memory, dropping the oldest when [`MEMORY_CAP`] is exceeded.
    ///
    /// This is the *only* way a memory enters a mind; the applier calls it from
    /// [`crate::change::Mutation::PushMemory`] after validating the salience range.
    pub fn remember(&mut self, memory: Memory) {
        self.memories.push_back(memory);
        while self.memories.len() > MEMORY_CAP {
            self.memories.pop_front();
        }
    }

    /// The most recent memory, if the being has any.
    #[must_use]
    pub fn latest(&self) -> Option<&Memory> {
        self.memories.back()
    }

    /// How many memories the being carries.
    #[must_use]
    pub fn memory_count(&self) -> usize {
        self.memories.len()
    }
}

/// What kind of turning point a [`FateAnchor`] marks.
///
/// The three kinds are the closed vocabulary the generator and the fate engine may write;
/// each one maps to a behaviour in [`decide_intent`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnchorKind {
    /// A choice that changes the being's course: it seeks other people.
    TurningPoint,
    /// The being's story turns towards its end: it stops and rests.
    Doom,
    /// The being's story turns upward: it travels on.
    Rise,
}

impl AnchorKind {
    /// Every kind, in wire-code order. Used by exhaustive tests.
    pub const ALL: [Self; 3] = [Self::TurningPoint, Self::Doom, Self::Rise];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::TurningPoint => 0,
            Self::Doom => 1,
            Self::Rise => 2,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::TurningPoint),
            1 => Some(Self::Doom),
            2 => Some(Self::Rise),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurningPoint => "turning_point",
            Self::Doom => "doom",
            Self::Rise => "rise",
        }
    }

    /// The intent this anchor kind imposes on its subject.
    ///
    /// Doom makes a being stop, Rise makes it travel, a TurningPoint makes it look for
    /// other people. See step 2 of the decision order in the module documentation.
    #[must_use]
    pub const fn intent(self) -> BeingIntent {
        match self {
            Self::TurningPoint => BeingIntent::Socialize,
            Self::Doom => BeingIntent::Rest,
            Self::Rise => BeingIntent::Move,
        }
    }
}

/// A story-level fact about a being, attached to a tick.
///
/// Anchors are how the fate engine (and, later, the model) says "this moment matters"
/// without being allowed to write prose into the state. They are stored per tick, in
/// authoring order, so [`decide_intent`] can find them without scanning the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FateAnchor {
    /// The being the anchor is about.
    pub subject: EntityId,
    /// What kind of moment it is.
    pub kind: AnchorKind,
    /// A short stable label, for the archive view. Never prose, never generated per run.
    pub label: &'static str,
}

impl FateAnchor {
    /// Creates an anchor.
    #[must_use]
    pub const fn new(subject: EntityId, kind: AnchorKind, label: &'static str) -> Self {
        Self {
            subject,
            kind,
            label,
        }
    }
}

/// The serialisable form of a [`FateAnchor`]: the label travels as a string.
#[derive(Serialize)]
struct AnchorRef<'a> {
    subject: EntityId,
    kind: AnchorKind,
    label: &'a str,
}

/// The deserialisable form of a [`FateAnchor`].
#[derive(Deserialize)]
struct AnchorOwned {
    subject: EntityId,
    kind: AnchorKind,
    label: String,
}

impl Serialize for FateAnchor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        AnchorRef {
            subject: self.subject,
            kind: self.kind,
            label: self.label,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FateAnchor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let owned = AnchorOwned::deserialize(deserializer)?;
        Ok(Self {
            subject: owned.subject,
            kind: owned.kind,
            label: intern_label(owned.label),
        })
    }
}

/// Turns a decoded label back into a `&'static str`.
///
/// [`FateAnchor::label`] is typed `&'static str` because anchors are authored from content
/// literals; decoding a snapshot is the only place where the text arrives as owned data.
/// The bytes are leaked once per decoded anchor, which is safe, bounded by the number of
/// anchors in the snapshot, and keeps the type the frozen contract specifies instead of
/// widening it to `String` (which would change the wire layout of every anchor).
fn intern_label(label: String) -> &'static str {
    Box::leak(label.into_boxed_str())
}

/// A count of the living beings at each location, built in one pass and then queried.
///
/// [`alive_count_at`] and [`neighbours_alive`] answer that question by walking the whole being
/// map, so a system that asks it once per being pays O(beings x beings) per tick. This index
/// answers the same question in one map lookup: build it once per tick
/// ([`Crowd::of`], O(beings log locations)) and ask it per being, O(beings log locations) total.
///
/// It is exact, not an approximation: the counts are a pure projection of
/// [`crate::state::Society::beings`], so an index built from a state and reused while that
/// state does not change is indistinguishable from recomputing the scan every time. Callers are
/// responsible for the "does not change" half — [`crate::applier`] drops its cached copy the
/// moment a mutation lands that can move or kill a being.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crowd {
    alive_at: BTreeMap<EntityId, usize>,
}

impl Crowd {
    /// Counts the living beings at every location, in one pass over `state`.
    #[must_use]
    pub fn of(state: &WorldState) -> Self {
        let mut alive_at: BTreeMap<EntityId, usize> = BTreeMap::new();
        for being in state.society.beings.values() {
            if being.alive {
                *alive_at.entry(being.location).or_insert(0) += 1;
            }
        }
        Self { alive_at }
    }

    /// How many living beings are at `location`, `location`'s whole crowd.
    ///
    /// Equal to [`alive_count_at`] for the same state.
    #[must_use]
    pub fn alive_count_at(&self, location: EntityId) -> usize {
        self.alive_at.get(&location).copied().unwrap_or(0)
    }

    /// How many *other* living beings share `being`'s location.
    ///
    /// Equal to [`neighbours_alive`] for the same state: a living `being` is one of the
    /// counted crowd, while a dead one is counted by neither.
    #[must_use]
    pub fn neighbours_alive(&self, state: &WorldState, being: EntityId) -> usize {
        let Some(record) = state.society.beings.get(&being) else {
            return 0;
        };
        let here = self.alive_count_at(record.location);
        if record.alive {
            here.saturating_sub(1)
        } else {
            here
        }
    }
}

/// Decides what `being` does on `tick`, using nothing but the state it can see.
///
/// Pure: the same `(state, being, tick)` always yields the same intent on every machine and
/// every run. See the module documentation for the full, ordered decision table.
///
/// This is the one-shot form: it builds a [`Crowd`] for the single call. A caller deciding for
/// many beings in a row over one state should build the crowd once and use
/// [`decide_intent_with`].
#[must_use]
pub fn decide_intent(state: &WorldState, being: EntityId, tick: Tick) -> BeingIntent {
    decide_intent_with(state, &Crowd::of(state), being, tick)
}

/// [`decide_intent`] against a prebuilt [`Crowd`], which must have been built from `state`.
///
/// Identical results to [`decide_intent`]; it exists so a per-tick loop can pay for the crowd
/// index once instead of once per being.
#[must_use]
pub fn decide_intent_with(
    state: &WorldState,
    crowd: &Crowd,
    being: EntityId,
    tick: Tick,
) -> BeingIntent {
    let Some(record) = state.society.beings.get(&being) else {
        return BeingIntent::Idle;
    };
    if !record.alive {
        return BeingIntent::Idle;
    }

    if let Some(anchor) = anchor_for(state, being, tick) {
        return anchor.kind.intent();
    }

    if record.hunger >= state.rules.forage_hunger_bp {
        return if has_food(state, record.location) {
            BeingIntent::Forage
        } else {
            BeingIntent::Move
        };
    }

    if record.energy <= ENERGY_REST_THRESHOLD {
        return BeingIntent::Rest;
    }

    let goal = state
        .narrative
        .minds
        .get(&being)
        .map(|mind| mind.goal)
        .unwrap_or_default();
    if goal == Goal::Belong && crowd.alive_count_at(record.location) >= SOCIAL_MIN_ALIVE_AT_LOCATION
    {
        return BeingIntent::Socialize;
    }

    BeingIntent::Idle
}

/// The first anchor filed for `being` on `tick`, in authoring order.
#[must_use]
pub fn anchor_for(state: &WorldState, being: EntityId, tick: Tick) -> Option<FateAnchor> {
    state
        .narrative
        .anchors
        .get(&tick)?
        .iter()
        .find(|anchor| anchor.subject == being)
        .copied()
}

/// Whether a being at `location` could eat there right now.
///
/// Two sources, either of which is enough: the market's edible ledgers and the location's own
/// food stock. See the module documentation for why it is a union and not a precedence.
///
/// # 判据是「够不够吃一顿」，不是「有没有」（R6）
///
/// 以前这里问的是 `stock > 0`：一个只剩 1 克的账本和 9,695 克在判定上等价。后果是把
/// `Forage` 意图发给一个根本吃不饱的人——而 `Forage` 每 tick 只降 20 bp 饥饿、`Idle` 涨
/// 50 bp，追不上的时候人就饿死了，而日志里显示「他那里有粮」。这不是调参能救的，是判据错
/// 了：**「有没有」不等于「够不够这一顿」**。
///
/// 现在按同一套 `economy::grams_to_satiate_in` 问「要吃多少克才饱」，再看账本/存粮够不够。
/// 阈值只有一条，和消费系统共用，所以「判定说有饭吃」与「真的吃到了」不会再各说各的。
#[must_use]
pub fn has_food(state: &WorldState, location: EntityId) -> bool {
    let scarce_hunger = state.rules.forage_hunger_bp;
    let market_edible = state.economy.markets.get(&location).is_some_and(|market| {
        crate::economy::edible_preference_in(&state.material.catalog)
            .into_iter()
            .any(|good| {
                let Some(ledger) = market.goods.get(&good) else {
                    return false;
                };
                let wanted = crate::economy::grams_to_satiate_in(
                    &state.material.catalog,
                    good,
                    scarce_hunger,
                    &state.rules,
                );
                wanted > Grams::ZERO && ledger.stock >= wanted
            })
    });
    if market_edible {
        return true;
    }
    let location_stock = state
        .physical
        .locations
        .get(&location)
        .map(|entry| entry.food_stock.get())
        .unwrap_or(0);
    // 本地存粮不分公司：够吃到饱就算有得吃。份量按最顶饱的那种可食货估算，取最小需求。
    crate::economy::edible_preference_in(&state.material.catalog)
        .into_iter()
        .filter_map(|good| {
            let wanted = crate::economy::grams_to_satiate_in(
                &state.material.catalog,
                good,
                scarce_hunger,
                &state.rules,
            );
            (wanted > Grams::ZERO).then_some(wanted.get())
        })
        .min()
        .is_some_and(|needed| location_stock >= needed)
}

/// How many *other* living beings share `being`'s location.
#[must_use]
pub fn neighbours_alive(state: &WorldState, being: EntityId) -> usize {
    let Some(record) = state.society.beings.get(&being) else {
        return 0;
    };
    state
        .society
        .beings
        .values()
        .filter(|other| other.alive && other.id != being && other.location == record.location)
        .count()
}

/// How many living beings, `being` included, are at `location`.
#[must_use]
pub fn alive_count_at(state: &WorldState, location: EntityId) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|other| other.alive && other.location == location)
        .count()
}

/// The mood implied by the being's current body and company, given `goal`.
///
/// The three formulas are integer-only and pinned in the module documentation:
///
/// * `satiety = 10_000 - hunger`, saturating at both ends;
/// * `safety = min(neighbours, 4) * 2_500`, so four living neighbours fill the meter;
/// * `belonging = 10_000` only for a [`Goal::Belong`] being with at least one neighbour,
///   `0` otherwise.
#[must_use]
pub fn mood_for(state: &WorldState, being: EntityId, goal: Goal) -> Mood {
    mood_for_with(state, &Crowd::of(state), being, goal)
}

/// [`mood_for`] against a prebuilt [`Crowd`], which must have been built from `state`.
///
/// Identical results to [`mood_for`]; the applier builds the crowd once per change set so a
/// change set that refreshes a thousand moods does not rescan the world a thousand times.
#[must_use]
pub fn mood_for_with(state: &WorldState, crowd: &Crowd, being: EntityId, goal: Goal) -> Mood {
    let Some(record) = state.society.beings.get(&being) else {
        return Mood::ZERO;
    };
    let neighbours = crowd.neighbours_alive(state, being);

    let hunger = record.hunger.get().clamp(0, 10_000);
    let satiety = BasisPoints::new(10_000 - hunger);

    let capped = i32::try_from(neighbours.min(SAFETY_FULL_NEIGHBOURS)).unwrap_or(4);
    let safety = BasisPoints::new((capped * SAFETY_PER_NEIGHBOUR).min(10_000));

    let belonging = if goal == Goal::Belong && neighbours > 0 {
        BasisPoints::HUNDRED_PERCENT
    } else {
        BasisPoints::ZERO
    };

    Mood {
        safety,
        satiety,
        belonging,
    }
}

/// The goal the world implies for `being` right now.
///
/// The derivation is deliberately simple and total, so a being always has a goal even when
/// nothing has been authored for it:
///
/// 1. a [`AnchorKind::TurningPoint`] on this tick makes it [`Goal::SeekMeaning`];
/// 2. hunger at or above [`HUNGER_FORAGE_THRESHOLD`] makes it [`Goal::Survive`];
/// 3. [`SOCIAL_MIN_ALIVE_AT_LOCATION`] living beings at the location (the actor included)
///    make it [`Goal::Belong`];
/// 4. a fed and rested being alone with itself makes it [`Goal::Prosper`];
/// 5. otherwise [`Goal::Survive`].
///
/// Step 4 requires *both* [`PROSPER_HUNGER_MAX`] and [`PROSPER_ENERGY_MIN`]: prosperity is
/// what a being does with a surplus, and a being with either complaint has no surplus.
#[must_use]
pub fn derive_goal(state: &WorldState, being: EntityId, tick: Tick) -> Goal {
    derive_goal_with(state, &Crowd::of(state), being, tick)
}

/// [`derive_goal`] against a prebuilt [`Crowd`], which must have been built from `state`.
///
/// Identical results to [`derive_goal`]; see [`decide_intent_with`] for why the split exists.
#[must_use]
pub fn derive_goal_with(state: &WorldState, crowd: &Crowd, being: EntityId, tick: Tick) -> Goal {
    let Some(record) = state.society.beings.get(&being) else {
        return Goal::Survive;
    };
    if !record.alive {
        return Goal::Survive;
    }
    if anchor_for(state, being, tick).map(|anchor| anchor.kind) == Some(AnchorKind::TurningPoint) {
        return Goal::SeekMeaning;
    }
    if record.hunger >= state.rules.forage_hunger_bp {
        return Goal::Survive;
    }
    if crowd.alive_count_at(record.location) >= SOCIAL_MIN_ALIVE_AT_LOCATION {
        return Goal::Belong;
    }
    if record.hunger <= PROSPER_HUNGER_MAX && record.energy >= PROSPER_ENERGY_MIN {
        return Goal::Prosper;
    }
    Goal::Survive
}

/// The memory, if any, that `being` forms on `tick` from what it just decided.
///
/// At most one memory per being per tick, chosen by this order:
///
/// 1. a fate anchor on this tick → [`MemoryKind::FateAnchor`], salience
///    [`SALIENCE_FATE_ANCHOR`];
/// 2. hunger at or above [`HUNGER_FORAGE_THRESHOLD`] → [`MemoryKind::Starved`], salience
///    equal to the hunger itself (the hungrier, the more memorable);
/// 3. the decided intent being [`BeingIntent::Rest`] → [`MemoryKind::Rested`], salience the
///    missing energy;
/// 4. [`BeingIntent::Move`] → [`MemoryKind::Moved`], salience [`SALIENCE_MOVED`];
/// 5. [`BeingIntent::Socialize`] → [`MemoryKind::Met`], salience [`SALIENCE_MET`];
/// 6. hunger at or below [`crate::economy::EAT_THRESHOLD`] → [`MemoryKind::Ate`], salience
///    the surplus satiety;
/// 7. otherwise nothing: a fed being standing still has nothing worth remembering.
///
/// [`MemoryKind::WasTold`] is never produced here. It exists for an outside author (a
/// model's explanation, a scripted beat) that pushes a memory through
/// [`crate::change::Mutation::PushMemory`] directly.
#[must_use]
pub fn observe_memory(
    state: &WorldState,
    being: EntityId,
    tick: Tick,
    intent: BeingIntent,
) -> Option<Memory> {
    let record = state.society.beings.get(&being)?;
    if !record.alive {
        return None;
    }

    if anchor_for(state, being, tick).is_some() {
        return Some(Memory::new(
            tick,
            MemoryKind::FateAnchor,
            SALIENCE_FATE_ANCHOR,
        ));
    }

    let hunger = record.hunger.get().clamp(0, 10_000);
    if record.hunger >= state.rules.forage_hunger_bp {
        return Some(Memory::new(tick, MemoryKind::Starved, record.hunger));
    }

    match intent {
        BeingIntent::Rest => {
            let energy = record.energy.get().clamp(0, 10_000);
            return Some(Memory::new(
                tick,
                MemoryKind::Rested,
                BasisPoints::new(10_000 - energy),
            ));
        }
        BeingIntent::Move => {
            return Some(Memory::new(tick, MemoryKind::Moved, SALIENCE_MOVED));
        }
        BeingIntent::Socialize => {
            return Some(Memory::new(tick, MemoryKind::Met, SALIENCE_MET));
        }
        BeingIntent::Idle | BeingIntent::Forage => {}
    }

    if hunger <= state.rules.eat_threshold_bp.get() {
        return Some(Memory::new(
            tick,
            MemoryKind::Ate,
            BasisPoints::new(10_000 - hunger),
        ));
    }

    None
}

/// Recomputes `being`'s stored mood from the current state, against a prebuilt [`Crowd`].
///
/// Called by [`crate::applier`] when a mind write lands; see the module documentation for
/// why a mood is derived rather than authored. A being with no mind is left alone — the
/// applier validates that the being exists before this runs.
///
/// The crowd must have been built from `state`. The applier keeps the index beside the state
/// rather than inside it, because the index is derived: it is rebuilt the moment a mutation
/// lands that can move or kill a being, and dropped with the change set otherwise.
pub(crate) fn refresh_mood_with(state: &mut WorldState, crowd: &Crowd, being: EntityId) {
    let Some(goal) = state.narrative.minds.get(&being).map(|mind| mind.goal) else {
        return;
    };
    let mood = mood_for_with(state, crowd, being, goal);
    if let Some(mind) = state.narrative.minds.get_mut(&being) {
        mind.mood = mood;
    }
}
