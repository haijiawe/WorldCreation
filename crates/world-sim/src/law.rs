//! Law: which facts are crimes, what the local court decides, and what a prison term costs.
//!
//! This module is the *derivation* half of CAP-052 (law, crime, imprisonment, enforcement).
//! [`crate::systems::law_system`] is the half that turns a derivation into a committed fact;
//! everything here is a pure function of [`WorldState`] and a [`Tick`], so it can be unit
//! tested without a registry, an applier or a running world.
//!
//! # No new state
//!
//! A verdict is a **fact**, not a counter. [`WorldState`] carries no `crimes`, no `verdicts`
//! and no `prisoners` field: the whole capability lives in the narrative event log, where each
//! committed `law.verdict` names the being that was judged, the crime, the sentence and the
//! tick of the crime. Everything a caller wants to know — who is in prison, whether a case was
//! already decided, how long a sentence still has to run — is *derived* by scanning that log.
//!
//! That is a deliberate trade. Adding a field to [`WorldState`] would change the postcard
//! layout of every snapshot, which invalidates the kernel vectors, the golden worlds and the
//! population baselines; a fact log keeps the schema at version 5 and still makes the decision
//! replayable, auditable and idempotent. The price is that every read is a scan, so every scan
//! is windowed — see [`verdicts_within`] and [`LAW_LOOKBACK_TICKS`].
//!
//! # The crime table
//!
//! Crimes are *derived from state that already exists*, never from hidden rolls:
//!
//! | crime | cause | sign | default verdict |
//! |-------|-------|------|-----------------|
//! | [`Crime::Theft`] | [`Being::hunger`](crate::state::Being::hunger) at or above [`THEFT_HUNGER_BP`], with grain in the market the being stands on | hunger is high, the larder is full | [`VerdictKind::Fine`] |
//! | [`Crime::Assault`] | two beings on one location, the hungrier one at or above [`ASSAULT_HUNGER_BP`] | hunger plus a neighbour | [`VerdictKind::Prison`] |
//! | [`Crime::TaxEvasion`] | [`Polity::treasury`](crate::state::Polity::treasury) below [`TAX_TREASURY_FLOOR`] at a taxed market | the levy did not arrive | [`VerdictKind::Fine`] |
//!
//! The court is a rule table, not a model call: a theft committed out of desperation
//! (hunger at or above [`DESPERATION_HUNGER_BP`]) is excused as [`VerdictKind::Innocent`],
//! because punishing a starving person for eating is not a verdict this world can defend. The
//! same case is a fine when the thief was not starving, and an assault is a prison term. That
//! is the whole of the "local verdict is available" acceptance criterion for CAP-052: no
//! model, no proposal, no I/O, same answer on every machine.
//!
//! # The idempotence contract (CAP-052's second half)
//!
//! A case is identified by `(being, crime_tick, crime_id)`, where `crime_id` is
//! [`crime_id_for`] — a deterministic mix of exactly those two values, so the identity cannot
//! be forged or lost. [`review`] is the structured entry point a model复核 would call: it
//! takes a [`LawReview`] as **pure input** and either returns the verdict the court would now
//! commit, or [`ReviewOutcome::AlreadyAdjudicated`] carrying the verdict that is already in the
//! log. The second answer is the contract: a review of a decided case must not punish twice.
//!
//! # Determinism
//!
//! No hashing of pointers, no iteration over a [`std::collections::HashMap`], no float in the
//! state, no clock and no RNG. Money arithmetic is integer [`Money`]; hunger arithmetic is
//! integer [`BasisPoints`].

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EventEnvelope, Grams, KindId, Money, Tick};

use crate::state::{GoodId, GoodLedger, WorldState};

/// Event kind of a committed verdict.
pub const EVENT_KIND_VERDICT: &str = "law.verdict";

/// Event kind of a review request waiting for the court.
///
/// The kernel never writes this kind itself: it is the structured entry point a model-side
/// reviewer (or an operator) uses to ask the court to look at a case again. See [`LawReview`].
pub const EVENT_KIND_REVIEW: &str = "law.review";

/// Event kind of a prison ration drawn for one prisoner.
pub const EVENT_KIND_RATION: &str = "law.ration";

/// Length in bytes of a `law.verdict` payload.
///
/// `crime_id (u64) | crime (u8) | verdict (u8) | fine (i64) | sentence (u64) | crime_tick (u64)`
pub const VERDICT_PAYLOAD_LEN: usize = 8 + 1 + 1 + 8 + 8 + 8;

/// Length in bytes of a `law.review` payload.
///
/// `crime (u8) | crime_tick (u64)`. The judged being is the event's subject.
pub const REVIEW_PAYLOAD_LEN: usize = 1 + 8;

/// Length in bytes of a `law.ration` payload.
///
/// `grams (i64) | sentence_until (u64)`.
pub const RATION_PAYLOAD_LEN: usize = 8 + 8;

/// Code of [`Crime::Theft`].
pub const CRIME_THEFT: u8 = 0;

/// Code of [`Crime::Assault`].
pub const CRIME_ASSAULT: u8 = 1;

/// Code of [`Crime::TaxEvasion`].
pub const CRIME_TAX_EVASION: u8 = 2;

/// Code of [`VerdictKind::Innocent`].
pub const VERDICT_INNOCENT: u8 = 0;

/// Code of [`VerdictKind::Fine`].
pub const VERDICT_FINE: u8 = 1;

/// Code of [`VerdictKind::Prison`].
pub const VERDICT_PRISON: u8 = 2;

/// Hunger at or above which a being with a stocked market beside it is charged with theft.
pub const THEFT_HUNGER_BP: BasisPoints = BasisPoints::new(6_000);

/// Hunger at or above which theft is excused as necessity rather than punished.
pub const DESPERATION_HUNGER_BP: BasisPoints = BasisPoints::new(9_000);

/// Hunger at or above which a being in company is charged with assault.
pub const ASSAULT_HUNGER_BP: BasisPoints = BasisPoints::new(8_000);

/// Grain the market must hold before a theft is worth adjudicating.
pub const THEFT_MIN_GRAIN: Grams = Grams::new(50);

/// Treasury level below which a taxed market is charged with tax evasion.
pub const TAX_TREASURY_FLOOR: Money = Money::new(100);

/// Restitution a non-desperate thief pays into the treasury.
pub const THEFT_FINE: Money = Money::new(10);

/// Restitution a delinquent market pays into the treasury.
pub const TAX_EVASION_FINE: Money = Money::new(25);

/// Ticks an assault sentence runs.
pub const PRISON_SENTENCE_TICKS: u64 = 48;

/// Longest sentence the court can hand down; bounds the prison window scan.
pub const MAX_SENTENCE_TICKS: u64 = 96;

/// Grain issued to one prisoner on one ration day.
pub const PRISON_RATION_GRAMS: Grams = Grams::new(12);

/// Hunger a fed prisoner is held at or below.
pub const PRISON_RATION_HUNGER_BP: BasisPoints = BasisPoints::new(4_000);

/// How far back [`verdicts_within`] looks when the caller has no better cursor.
///
/// A prison term can never exceed [`MAX_SENTENCE_TICKS`], so a verdict older than
/// `MAX_SENTENCE_TICKS + 1` ticks cannot keep anybody imprisoned and is not needed to answer
/// "who is in prison now". Dedupe deliberately does *not* use this window: it scans forward
/// from the tick of the crime, so it stays exact however late a review arrives.
pub const LAW_LOOKBACK_TICKS: u64 = MAX_SENTENCE_TICKS + 1;

/// Most cases one tick may open.
pub const MAX_CRIMES_PER_TICK: usize = 4;

/// Ticks a being is left alone after a conviction before the same crime can be charged again.
///
/// Without it a starving thief would be charged every single tick and the log would drown in
/// verdicts. The cooldown is derived from the log, so it costs no state.
pub const CASE_COOLDOWN_TICKS: u64 = 96;

/// A crime the court knows how to adjudicate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Crime {
    /// Taking food that is not yours: hunger beside a stocked market.
    Theft,
    /// Violence against a neighbour: two beings, one of them hungry.
    Assault,
    /// Failing to deliver the levy: a taxed market while the treasury is short.
    TaxEvasion,
}

impl Crime {
    /// The stable numeric code written into a verdict payload.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Theft => CRIME_THEFT,
            Self::Assault => CRIME_ASSAULT,
            Self::TaxEvasion => CRIME_TAX_EVASION,
        }
    }

    /// The crime for a numeric code, or `None` when the code is not one of ours.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            CRIME_THEFT => Some(Self::Theft),
            CRIME_ASSAULT => Some(Self::Assault),
            CRIME_TAX_EVASION => Some(Self::TaxEvasion),
            _ => None,
        }
    }

    /// The crime's stable text name, used in diagnostics and documentation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Theft => "theft",
            Self::Assault => "assault",
            Self::TaxEvasion => "tax_evasion",
        }
    }
}

/// What the court decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VerdictKind {
    /// No penalty: the act was lawful, or excused.
    Innocent,
    /// A restitution paid into [`crate::state::Polity::treasury`].
    Fine,
    /// A prison term: production and migration are cut for its duration.
    Prison,
}

impl VerdictKind {
    /// The stable numeric code written into a verdict payload.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Innocent => VERDICT_INNOCENT,
            Self::Fine => VERDICT_FINE,
            Self::Prison => VERDICT_PRISON,
        }
    }

    /// The verdict for a numeric code, or `None` when the code is not one of ours.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            VERDICT_INNOCENT => Some(Self::Innocent),
            VERDICT_FINE => Some(Self::Fine),
            VERDICT_PRISON => Some(Self::Prison),
            _ => None,
        }
    }

    /// The verdict's stable text name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Innocent => "innocent",
            Self::Fine => "fine",
            Self::Prison => "prison",
        }
    }
}

/// One case the court has opened: who did what, and how badly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrimeCause {
    /// The being charged.
    pub being: EntityId,
    /// The crime charged.
    pub crime: Crime,
    /// The tick the crime happened on.
    pub at: Tick,
    /// How bad the circumstances were, in basis points of hunger or shortfall.
    pub severity_bp: BasisPoints,
}

impl CrimeCause {
    /// The identity of this case.
    #[must_use]
    pub const fn crime_id(&self) -> u64 {
        crime_id_for(self.being, self.crime, self.at)
    }
}

/// A case the court has decided, as it is written into the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The being judged.
    pub being: EntityId,
    /// The crime.
    pub crime: Crime,
    /// The identity of the case: `(being, crime, at)` mixed into one word.
    pub crime_id: u64,
    /// The tick the crime happened on.
    pub crime_tick: Tick,
    /// What the court decided.
    pub kind: VerdictKind,
    /// Restitution owed to the treasury.
    pub fine: Money,
    /// Ticks the prison term runs, counting from `crime_tick`.
    pub sentence_ticks: u64,
}

impl Verdict {
    /// The tick the sentence ends on, or `None` when there is no prison term.
    #[must_use]
    pub const fn released_at(&self) -> Option<Tick> {
        match self.crime_tick.checked_add(self.sentence_ticks) {
            Some(tick) if !matches!(self.kind, VerdictKind::Innocent) => Some(tick),
            _ => None,
        }
    }

    /// The payload this verdict is committed with.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(VERDICT_PAYLOAD_LEN);
        payload.extend_from_slice(&self.crime_id.to_le_bytes());
        payload.push(self.crime.code());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.fine.get().to_le_bytes());
        payload.extend_from_slice(&self.sentence_ticks.to_le_bytes());
        payload.extend_from_slice(&self.crime_tick.get().to_le_bytes());
        payload
    }

    /// Decodes a verdict from an event, or `None` when the event is not a well-formed verdict.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_VERDICT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != VERDICT_PAYLOAD_LEN {
            return None;
        }
        let crime_id = u64::from_le_bytes(word(payload, 0));
        let crime = Crime::from_code(payload[8])?;
        let kind = VerdictKind::from_code(payload[9])?;
        let fine = Money::new(i64::from_le_bytes(word(payload, 10)));
        let sentence_ticks = u64::from_le_bytes(word(payload, 18));
        let crime_tick = Tick::new(u64::from_le_bytes(word(payload, 26)));
        Some(Self {
            being: event.subject(),
            crime,
            crime_id,
            crime_tick,
            kind,
            fine,
            sentence_ticks,
        })
    }
}

/// A prison term that is still running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrisonTerm {
    /// The prisoner.
    pub being: EntityId,
    /// The tick the sentence started:
    pub since: Tick,
    /// The tick the sentence ends.
    pub until: Tick,
    /// The identity of the case.
    pub crime_id: u64,
    /// The crime that earned the term.
    pub crime: Crime,
}

/// A model-side request that the court look at one case.
///
/// This is CAP-052's structured entry point for AI review: it is **pure input** — no proposal
/// id, no text, no wall clock — and the court answers with [`ReviewOutcome`]. The review
/// deliberately does not carry a `crime_id`: the identity is derived from
/// `(being, crime, at)`, so a reviewer cannot conjure a fresh identity for a case that was
/// already decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LawReview {
    /// The being under review.
    pub being: EntityId,
    /// The crime under review.
    pub crime: Crime,
    /// The tick the crime happened on.
    pub at: Tick,
    /// How sure the reviewer is, in basis points; recorded for diagnostics only.
    pub confidence_bp: BasisPoints,
}

impl LawReview {
    /// The identity of the case this review names.
    #[must_use]
    pub const fn crime_id(&self) -> u64 {
        crime_id_for(self.being, self.crime, self.at)
    }

    /// The payload this review request is written with.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REVIEW_PAYLOAD_LEN);
        payload.push(self.crime.code());
        payload.extend_from_slice(&self.at.get().to_le_bytes());
        payload
    }

    /// Decodes a review request from an event.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REVIEW {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REVIEW_PAYLOAD_LEN {
            return None;
        }
        Some(Self {
            being: event.subject(),
            crime: Crime::from_code(payload[0])?,
            at: Tick::new(u64::from_le_bytes(word(payload, 1))),
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        })
    }
}

/// What the court answered to a [`LawReview`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewOutcome {
    /// The case was open; this verdict is new and the system must commit it.
    Adjudicated(Verdict),
    /// The case was already decided; this is the standing verdict and it must not be
    /// punished a second time.
    AlreadyAdjudicated(Verdict),
}

impl ReviewOutcome {
    /// The verdict, whichever arm this is.
    #[must_use]
    pub const fn verdict(&self) -> Verdict {
        match self {
            Self::Adjudicated(verdict) | Self::AlreadyAdjudicated(verdict) => *verdict,
        }
    }

    /// Whether committing this outcome would open a new case.
    #[must_use]
    pub const fn is_new(&self) -> bool {
        matches!(self, Self::Adjudicated(_))
    }
}

/// The identity of the case `(being, crime, at)`.
///
/// A 64-bit mix of the being's raw id, the crime code and the tick. It is stable across
/// machines and runs because every input is an integer from the world state.
#[must_use]
pub const fn crime_id_for(being: EntityId, crime: Crime, at: Tick) -> u64 {
    let raw = being.raw();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut index = 0;
    while index < 2 {
        let part = if index == 0 {
            raw as u64
        } else {
            (raw >> 64) as u64
        };
        hash ^= part;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        index += 1;
    }
    hash ^= crime.code() as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= at.get();
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// Reads the last eight bytes of `payload` starting at `offset` as one word.
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&payload[offset..offset + 8]);
    bytes
}

/// Every verdict committed at or after `since`, in log order.
///
/// The scan starts at `since` rather than at the beginning of history: narrative events are
/// appended in non-decreasing tick order, so a binary search finds the window edge without
/// touching the older log.
#[must_use]
pub fn verdicts_since(state: &WorldState, since: Tick) -> Vec<Verdict> {
    let start = state
        .narrative
        .events
        .partition_point(|event| event.tick() < since);
    state.narrative.events[start..]
        .iter()
        .filter_map(Verdict::from_event)
        .collect()
}

/// Every verdict still relevant at `now`, in log order.
#[must_use]
pub fn verdicts_within(state: &WorldState, now: Tick) -> Vec<Verdict> {
    let since = Tick::new(now.get().saturating_sub(LAW_LOOKBACK_TICKS));
    verdicts_since(state, since)
}

/// The verdict already standing for `(being, crime, at)`, if any.
///
/// The scan starts at the crime's own tick, so a review that arrives arbitrarily late still
/// finds the original decision. That is what makes [`review`] idempotent without a state
/// field.
#[must_use]
pub fn standing_verdict(
    state: &WorldState,
    being: EntityId,
    crime: Crime,
    at: Tick,
) -> Option<Verdict> {
    let wanted = crime_id_for(being, crime, at);
    verdicts_since(state, at)
        .into_iter()
        .find(|verdict| verdict.crime_id == wanted && verdict.being == being)
}

/// Whether the court has already decided `(being, crime, at)`.
#[must_use]
pub fn is_adjudicated(state: &WorldState, being: EntityId, crime: Crime, at: Tick) -> bool {
    standing_verdict(state, being, crime, at).is_some()
}

/// Every prison term still running at `now`, keyed by prisoner.
///
/// When one being has several overlapping terms the longest-running one wins, so a second
/// conviction can never shorten a sentence already being served.
#[must_use]
pub fn prison_terms(state: &WorldState, now: Tick) -> BTreeMap<EntityId, PrisonTerm> {
    let mut terms: BTreeMap<EntityId, PrisonTerm> = BTreeMap::new();
    for verdict in verdicts_within(state, now) {
        if !matches!(verdict.kind, VerdictKind::Prison) {
            continue;
        }
        let Some(until) = verdict.released_at() else {
            continue;
        };
        if until <= now {
            continue;
        }
        let term = PrisonTerm {
            being: verdict.being,
            since: verdict.crime_tick,
            until,
            crime_id: verdict.crime_id,
            crime: verdict.crime,
        };
        match terms.get(&verdict.being) {
            Some(existing) if existing.until >= term.until => {}
            _ => {
                terms.insert(verdict.being, term);
            }
        }
    }
    terms
}

/// Whether `being` is serving a prison term at `now`.
#[must_use]
pub fn is_imprisoned(state: &WorldState, now: Tick, being: EntityId) -> bool {
    prison_terms(state, now).contains_key(&being)
}

/// Whether `now` is a ration day on this world's clock.
#[must_use]
pub fn is_ration_day(state: &WorldState, now: Tick) -> bool {
    let day = u64::from(state.meta.clock.day_length_ticks);
    day != 0 && now.get().is_multiple_of(day)
}

/// The crimes the world state commits at `now`, in a stable order.
///
/// At most [`MAX_CRIMES_PER_TICK`] cases are opened, and a being is left alone for
/// [`CASE_COOLDOWN_TICKS`] after a conviction of the same crime, so a standing situation
/// cannot flood the log with one verdict per tick.
#[must_use]
pub fn detect_crimes(state: &WorldState, now: Tick) -> Vec<CrimeCause> {
    let mut causes: Vec<CrimeCause> = Vec::new();

    // Assault and theft are charged per being, in ascending id order, so the fixture's shape
    // rather than a hash decides who is charged first.
    for being in state.society.beings.values() {
        if causes.len() >= MAX_CRIMES_PER_TICK {
            break;
        }
        if !being.alive {
            continue;
        }
        if charged_recently(state, now, being.id, Crime::Theft) {
            continue;
        }
        // Theft needs something to take: hunger plus grain on the market the being stands on.
        // If the grain is there, the hungry being steals rather than fights, so the two crimes
        // are alternatives and never charged for the same being on the same tick.
        let grain = market_grain(state, being.location);
        if !charged_recently(state, now, being.id, Crime::Theft)
            && being.hunger >= THEFT_HUNGER_BP
            && grain >= THEFT_MIN_GRAIN.get()
        {
            causes.push(CrimeCause {
                being: being.id,
                crime: Crime::Theft,
                at: now,
                severity_bp: being.hunger,
            });
            continue;
        }
        // Assault needs hunger with no food to take and somebody in reach who still has
        // something worth taking. A crowd where everybody is starving has no victim: the
        // hungry rob the fed, they do not brawl with each other.
        if being.hunger < ASSAULT_HUNGER_BP {
            continue;
        }
        if charged_recently(state, now, being.id, Crime::Assault) {
            continue;
        }
        let has_victim = state.society.beings.values().any(|other| {
            other.alive
                && other.id != being.id
                && other.location == being.location
                && other.hunger < ASSAULT_HUNGER_BP
        });
        if has_victim {
            causes.push(CrimeCause {
                being: being.id,
                crime: Crime::Assault,
                at: now,
                severity_bp: being.hunger,
            });
        }
    }

    // Tax evasion is charged against the lowest-id taxed market with stock to seize, and only
    // while the treasury is short. One case per tick is enough to make the levy visible.
    if causes.len() < MAX_CRIMES_PER_TICK && state.polity.treasury < TAX_TREASURY_FLOOR {
        for (location, market) in &state.economy.markets {
            if market.tax_bp == BasisPoints::ZERO {
                continue;
            }
            let grain = market
                .goods
                .get(&GoodId::GRAIN)
                .map_or(0, |ledger| ledger.stock.get());
            if grain < THEFT_MIN_GRAIN.get() {
                continue;
            }
            let Some(culprit) = lowest_alive_at(state, *location) else {
                continue;
            };
            if charged_recently(state, now, culprit, Crime::TaxEvasion) {
                continue;
            }
            causes.push(CrimeCause {
                being: culprit,
                crime: Crime::TaxEvasion,
                at: now,
                severity_bp: BasisPoints::HUNDRED_PERCENT,
            });
            break;
        }
    }

    causes
}

/// Whether `being` was convicted of `crime` recently enough to be left alone.
fn charged_recently(state: &WorldState, now: Tick, being: EntityId, crime: Crime) -> bool {
    let since = Tick::new(now.get().saturating_sub(CASE_COOLDOWN_TICKS));
    verdicts_since(state, since)
        .into_iter()
        .any(|verdict| verdict.being == being && verdict.crime == crime)
}

/// The grain a market holds, or zero when there is no market there.
fn market_grain(state: &WorldState, location: EntityId) -> i64 {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GoodId::GRAIN))
        .map_or(0, |ledger| ledger.stock.get())
}

/// The lowest-id living being standing on `location`.
fn lowest_alive_at(state: &WorldState, location: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .find(|being| being.alive && being.location == location)
        .map(|being| being.id)
}

/// The verdict the local rule table hands down for `cause`.
#[must_use]
pub fn adjudicate(cause: &CrimeCause) -> Verdict {
    let (kind, fine, sentence_ticks) = match cause.crime {
        // A starving person taking food is excused; a fed person doing it pays it back.
        Crime::Theft if cause.severity_bp >= DESPERATION_HUNGER_BP => {
            (VerdictKind::Innocent, Money::ZERO, 0)
        }
        Crime::Theft => (VerdictKind::Fine, THEFT_FINE, 0),
        // Violence against a neighbour costs liberty, not money.
        Crime::Assault => (VerdictKind::Prison, Money::ZERO, PRISON_SENTENCE_TICKS),
        // A levy that did not arrive is collected with a penalty.
        Crime::TaxEvasion => (VerdictKind::Fine, TAX_EVASION_FINE, 0),
    };
    Verdict {
        being: cause.being,
        crime: cause.crime,
        crime_id: cause.crime_id(),
        crime_tick: cause.at,
        kind,
        fine,
        sentence_ticks,
    }
}

/// The court's answer to a review request.
///
/// This is the whole idempotence contract in one function: if a verdict for
/// `(review.being, review.crime, review.at)` is already in the log, the standing verdict is
/// returned as [`ReviewOutcome::AlreadyAdjudicated`] and nothing may be punished again.
#[must_use]
pub fn review(state: &WorldState, request: &LawReview) -> ReviewOutcome {
    if let Some(standing) = standing_verdict(state, request.being, request.crime, request.at) {
        return ReviewOutcome::AlreadyAdjudicated(standing);
    }
    let cause = CrimeCause {
        being: request.being,
        crime: request.crime,
        at: request.at,
        severity_bp: request.confidence_bp,
    };
    ReviewOutcome::Adjudicated(adjudicate(&cause))
}

/// Every review request in the recent log that names a still-running case.
///
/// Requests are deduplicated by case identity, so a reviewer that repeats itself costs one
/// lookup rather than one verdict.
#[must_use]
pub fn pending_reviews(state: &WorldState, now: Tick) -> Vec<LawReview> {
    let mut seen = std::collections::BTreeSet::new();
    let mut reviews = Vec::new();
    for event in recent_events(state, now) {
        let Some(review) = LawReview::from_event(event) else {
            continue;
        };
        if seen.insert(review.crime_id()) {
            reviews.push(review);
        }
    }
    reviews
}

/// The event log window a verdict or a review can still matter in, in log order.
fn recent_events(state: &WorldState, now: Tick) -> &[EventEnvelope] {
    let since = Tick::new(now.get().saturating_sub(LAW_LOOKBACK_TICKS));
    let start = state
        .narrative
        .events
        .partition_point(|event| event.tick() < since);
    &state.narrative.events[start..]
}

/// The grain a prison draws from the market a prisoner stands on, and the ledger to write.
///
/// Returns `None` when there is no market there or it holds less than one ration: a prison
/// that cannot feed its inmates does not feed them, and the prisoner starves like anybody else.
#[must_use]
pub fn draw_ration(ledger: Option<&GoodLedger>, grams: Grams) -> Option<GoodLedger> {
    let ledger = *ledger?;
    if ledger.stock.get() < grams.get() {
        return None;
    }
    Some(GoodLedger {
        stock: Grams::new(ledger.stock.get() - grams.get()),
        produced_last: ledger.produced_last,
        consumed_last: Grams::new(ledger.consumed_last.get().saturating_add(grams.get())),
        price: ledger.price,
    })
}

/// The kind id of a verdict event.
///
/// # Errors
///
/// Returns the [`world_domain::DomainError`] when the constant stops being a valid [`KindId`],
/// which would be a programming error in this crate.
pub fn verdict_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_VERDICT)
}

/// The kind id of a review event.
///
/// # Errors
///
/// Returns the [`world_domain::DomainError`] when the constant stops being a valid [`KindId`].
pub fn review_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_REVIEW)
}

/// The kind id of a ration event.
///
/// # Errors
///
/// Returns the [`world_domain::DomainError`] when the constant stops being a valid [`KindId`].
pub fn ration_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_RATION)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Money, Tick};

    use super::*;
    use crate::state::{Being, Location, Market, Physical, Polity, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being(counter: u128, hunger: i32) -> Being {
        Being {
            id: id(EntityKind::Being, counter),
            name: format!("being {counter}"),
            location: location(),
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    /// A world with one location, one stocked market and the beings given.
    fn world(beings: &[Being], grain: i64, treasury: Money) -> WorldState {
        let mut state = WorldState::default();
        state.meta.tick = Tick::ZERO;
        let region = id(EntityKind::Region, 1);
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::from([(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                location(),
                Location {
                    id: location(),
                    region,
                    name: "square".to_owned(),
                    food_stock: Grams::new(100),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::new(1),
                },
            )]),
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(grain),
                ..GoodLedger::default()
            },
        );
        state.economy.markets.insert(location(), market);
        state.polity = Polity {
            schema_version: world_domain::SchemaVersion::CURRENT,
            treasury,
        };
        for record in beings {
            state.society.beings.insert(record.id, record.clone());
        }
        state
    }

    #[test]
    fn a_starving_thief_is_excused_and_not_fined() {
        let state = world(&[being(1, 9_500)], 1_000, Money::new(500));
        let causes = detect_crimes(&state, Tick::ZERO);
        assert_eq!(causes.len(), 1, "one being, one charge: {causes:?}");
        assert_eq!(causes[0].crime, Crime::Theft);
        let verdict = adjudicate(&causes[0]);
        assert_eq!(verdict.kind, VerdictKind::Innocent);
        assert_eq!(verdict.fine, Money::ZERO);
        assert_eq!(verdict.sentence_ticks, 0);
    }

    #[test]
    fn a_hungry_but_not_desperate_thief_is_fined() {
        let state = world(&[being(1, 7_000)], 1_000, Money::new(500));
        let causes = detect_crimes(&state, Tick::ZERO);
        assert_eq!(causes[0].crime, Crime::Theft);
        let verdict = adjudicate(&causes[0]);
        assert_eq!(verdict.kind, VerdictKind::Fine);
        assert_eq!(verdict.fine, THEFT_FINE);
    }

    #[test]
    fn a_hungry_being_with_a_neighbour_is_imprisoned() {
        // No grain at the market: there is nothing to steal, so the hunger turns on the
        // neighbour instead.
        let state = world(&[being(1, 8_500), being(2, 100)], 0, Money::new(500));
        let causes = detect_crimes(&state, Tick::ZERO);
        let assault = causes
            .iter()
            .find(|cause| cause.crime == Crime::Assault)
            .expect("the hungry neighbour is charged with assault");
        let verdict = adjudicate(assault);
        assert_eq!(verdict.kind, VerdictKind::Prison);
        assert_eq!(verdict.sentence_ticks, PRISON_SENTENCE_TICKS);
        assert_eq!(
            verdict.released_at(),
            Some(Tick::new(PRISON_SENTENCE_TICKS)),
            "the sentence runs from the tick of the crime"
        );
    }

    #[test]
    fn a_short_treasury_charges_the_taxed_market() {
        let state = world(&[being(1, 100)], 1_000, Money::new(10));
        let causes = detect_crimes(&state, Tick::ZERO);
        let evasion = causes
            .iter()
            .find(|cause| cause.crime == Crime::TaxEvasion)
            .expect("a short treasury is a tax-evasion cause");
        let verdict = adjudicate(evasion);
        assert_eq!(verdict.kind, VerdictKind::Fine);
        assert_eq!(verdict.fine, TAX_EVASION_FINE);
    }

    #[test]
    fn every_verdict_payload_round_trips() {
        for (crime, kind, fine, sentence) in [
            (Crime::Theft, VerdictKind::Innocent, Money::ZERO, 0),
            (Crime::Theft, VerdictKind::Fine, THEFT_FINE, 0),
            (
                Crime::Assault,
                VerdictKind::Prison,
                Money::ZERO,
                PRISON_SENTENCE_TICKS,
            ),
            (Crime::TaxEvasion, VerdictKind::Fine, TAX_EVASION_FINE, 0),
        ] {
            let verdict = Verdict {
                being: id(EntityKind::Being, 7),
                crime,
                crime_id: crime_id_for(id(EntityKind::Being, 7), crime, Tick::new(3)),
                crime_tick: Tick::new(3),
                kind,
                fine,
                sentence_ticks: sentence,
            };
            let payload = verdict.to_payload();
            assert_eq!(payload.len(), VERDICT_PAYLOAD_LEN);
            let event = envelope(EVENT_KIND_VERDICT, verdict.being, payload);
            assert_eq!(Verdict::from_event(&event), Some(verdict));
        }
    }

    #[test]
    fn a_malformed_verdict_event_is_ignored_rather_than_panicking() {
        let event = envelope(EVENT_KIND_VERDICT, id(EntityKind::Being, 1), vec![0_u8; 4]);
        assert_eq!(Verdict::from_event(&event), None);
        let event = envelope(
            "being.died",
            id(EntityKind::Being, 1),
            vec![0_u8; VERDICT_PAYLOAD_LEN],
        );
        assert_eq!(Verdict::from_event(&event), None);
    }

    #[test]
    fn a_case_identity_is_stable_and_depends_on_all_three_parts() {
        let at = Tick::new(9);
        let being = id(EntityKind::Being, 4);
        let base = crime_id_for(being, Crime::Theft, at);
        assert_eq!(
            base,
            crime_id_for(being, Crime::Theft, at),
            "same case, same id"
        );
        assert_ne!(base, crime_id_for(being, Crime::Assault, at));
        assert_ne!(
            base,
            crime_id_for(id(EntityKind::Being, 5), Crime::Theft, at)
        );
        assert_ne!(base, crime_id_for(being, Crime::Theft, Tick::new(10)));
    }

    #[test]
    fn a_review_of_an_undecided_case_returns_the_local_verdict() {
        let state = world(&[being(1, 8_500), being(2, 100)], 1_000, Money::new(500));
        let request = LawReview {
            being: id(EntityKind::Being, 1),
            crime: Crime::Assault,
            at: Tick::new(2),
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        };
        let outcome = review(&state, &request);
        assert!(outcome.is_new());
        assert_eq!(outcome.verdict().kind, VerdictKind::Prison);
    }

    #[test]
    fn a_review_of_a_decided_case_reports_it_instead_of_punishing_again() {
        let being = id(EntityKind::Being, 1);
        let at = Tick::new(2);
        let mut state = world(&[being_clone(being)], 1_000, Money::new(500));
        // Commit the local verdict for the case, exactly as the system would.
        let cause = CrimeCause {
            being,
            crime: Crime::Assault,
            at,
            severity_bp: BasisPoints::new(8_500),
        };
        let verdict = adjudicate(&cause);
        commit(&mut state, &verdict);

        let request = LawReview {
            being,
            crime: Crime::Assault,
            at,
            confidence_bp: BasisPoints::HUNDRED_PERCENT,
        };
        let outcome = review(&state, &request);
        assert_eq!(outcome, ReviewOutcome::AlreadyAdjudicated(verdict));
        assert!(!outcome.is_new());
        assert_eq!(
            outcome.verdict(),
            verdict,
            "the standing verdict is returned"
        );
    }

    #[test]
    fn prison_terms_run_down_and_end() {
        let being = id(EntityKind::Being, 1);
        let mut state = world(&[being_clone(being)], 1_000, Money::new(500));
        let cause = CrimeCause {
            being,
            crime: Crime::Assault,
            at: Tick::new(0),
            severity_bp: BasisPoints::new(8_500),
        };
        commit(&mut state, &adjudicate(&cause));

        assert!(is_imprisoned(&state, Tick::new(0), being));
        assert!(is_imprisoned(
            &state,
            Tick::new(PRISON_SENTENCE_TICKS - 1),
            being
        ));
        // The scan window is bounded, so ask from inside it.
        let terms = prison_terms(&state, Tick::new(PRISON_SENTENCE_TICKS - 1));
        assert_eq!(
            terms.get(&being).expect("still serving").until,
            Tick::new(PRISON_SENTENCE_TICKS)
        );
        assert!(
            !is_imprisoned(
                &state,
                Tick::new(PRISON_SENTENCE_TICKS - 1),
                id(EntityKind::Being, 2)
            ),
            "an unconvicted being is free"
        );
    }

    #[test]
    fn a_ration_is_drawn_from_the_ledger_and_refused_when_empty() {
        let ledger = GoodLedger {
            stock: Grams::new(50),
            ..GoodLedger::default()
        };
        let drawn =
            draw_ration(Some(&ledger), PRISON_RATION_GRAMS).expect("a stocked ledger feeds");
        assert_eq!(drawn.stock, Grams::new(38));
        assert_eq!(drawn.consumed_last, Grams::new(12));
        assert_eq!(
            draw_ration(Some(&GoodLedger::default()), PRISON_RATION_GRAMS),
            None,
            "an empty larder cannot feed a prisoner"
        );
        assert_eq!(draw_ration(None, PRISON_RATION_GRAMS), None);
    }

    fn being_clone(id: EntityId) -> Being {
        Being {
            id,
            name: "one".to_owned(),
            location: location(),
            hunger: BasisPoints::new(8_500),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    fn envelope_at(kind: &str, at: Tick, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            world_domain::EventId::new("evt_1").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            at,
            world_domain::EventSequence::FIRST,
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::law_system::SYSTEM_ID),
            subject,
            world_domain::Payload::new(payload),
            None,
        )
    }

    fn envelope(kind: &str, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        envelope_at(kind, Tick::ZERO, subject, payload)
    }

    /// Files a verdict into the log the way the driver would: stamped at the tick it was
    /// decided, which is never earlier than the crime it answers.
    fn commit(state: &mut WorldState, verdict: &Verdict) {
        let event = envelope_at(
            EVENT_KIND_VERDICT,
            verdict.crime_tick,
            verdict.being,
            verdict.to_payload(),
        );
        state.narrative.events.push(event);
        state.narrative.next_sequence = state
            .narrative
            .next_sequence
            .checked_next()
            .expect("sequence room");
    }
}
