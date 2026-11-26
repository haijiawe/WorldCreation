//! The closed vocabularies of the agent field: drives, capabilities, affordances, and the
//! projection from the old engine's fifteen intents onto the kernel's five (CAP-058).
//!
//! Everything in the old `agentModel.ts` that a *decision* is built from is a small closed set
//! there too — `DRIVE_KEYS` has six entries, `ActorView.caps` has six, `AffordTag` has seventeen,
//! `ObjKey` seven, `OpKey` six, `Primitive` six. They were TypeScript union types, so they were
//! already closed; this module gives them stable numeric codes and `ALL` arrays so that a replay
//! can validate one and a test can enumerate one.
//!
//! # The one real decision in this file
//!
//! [`derive_intent`] is the old `deriveEffect`, and then a projection. The old function returned
//! one of fifteen `IntentKey`s; the kernel's [`BeingIntent`] has five. The projection is a
//! product decision, not a mechanical one, so it is written out as a table with a comment per
//! entry and [`LostIntent`] names every distinction it destroys. `docs/05` is the reason this
//! exists at all: an intent is what a being can *carry out*, and "petition the throne" is not
//! something `Mutation::SetBeingIntent` — or the movement system — can act on.

use world_domain::BeingIntent;

/// One of the six weights that make an actor want things. The old `DRIVE_KEYS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Drive {
    /// To hold command.
    Power = 0,
    /// To be safe.
    Security = 1,
    /// To be spoken of.
    Fame = 2,
    /// To be rich.
    Wealth = 3,
    /// To see the line continue.
    Succession = 4,
    /// To answer to nobody.
    Autonomy = 5,
}

impl Drive {
    /// Every drive, in wire-code order.
    pub const ALL: [Self; 6] = [
        Self::Power,
        Self::Security,
        Self::Fame,
        Self::Wealth,
        Self::Succession,
        Self::Autonomy,
    ];

    /// Number of drives.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Power),
            1 => Some(Self::Security),
            2 => Some(Self::Fame),
            3 => Some(Self::Wealth),
            4 => Some(Self::Succession),
            5 => Some(Self::Autonomy),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Power => "power",
            Self::Security => "security",
            Self::Fame => "fame",
            Self::Wealth => "wealth",
            Self::Succession => "succession",
            Self::Autonomy => "autonomy",
        }
    }

    /// This drive's index into [`Drives::weights`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.code() as usize
    }
}

/// One of the six capabilities an actor acts through. The old `ActorView.caps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Bodies it can put somewhere.
    Force = 0,
    /// Goods it can move.
    Wealth = 1,
    /// People it can reach.
    Influence = 2,
    /// Right it can claim.
    Authority = 3,
    /// Distance it can cover.
    Mobility = 4,
    /// Will it can rely on.
    Loyalty = 5,
}

impl Capability {
    /// Every capability, in wire-code order.
    pub const ALL: [Self; 6] = [
        Self::Force,
        Self::Wealth,
        Self::Influence,
        Self::Authority,
        Self::Mobility,
        Self::Loyalty,
    ];

    /// Number of capabilities.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Force),
            1 => Some(Self::Wealth),
            2 => Some(Self::Influence),
            3 => Some(Self::Authority),
            4 => Some(Self::Mobility),
            5 => Some(Self::Loyalty),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Force => "force",
            Self::Wealth => "wealth",
            Self::Influence => "influence",
            Self::Authority => "authority",
            Self::Mobility => "mobility",
            Self::Loyalty => "loyalty",
        }
    }

    /// This capability's index into [`Caps::values`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.code() as usize
    }
}

/// An actor's six weights, in basis points. The old `Record<DriveKey, number>` in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Drives {
    /// One weight per [`Drive`], indexed by [`Drive::index`].
    pub weights: [i32; Drive::COUNT],
}

impl Drives {
    /// An actor that wants nothing.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            weights: [0; Drive::COUNT],
        }
    }

    /// An actor weighted entirely towards one drive.
    #[must_use]
    pub const fn only(drive: Drive, weight: i32) -> Self {
        let mut weights = [0; Drive::COUNT];
        weights[drive.index()] = weight;
        Self { weights }
    }

    /// The weight of one drive, in basis points.
    #[must_use]
    pub const fn get(&self, drive: Drive) -> i32 {
        self.weights[drive.index()]
    }

    /// How much this actor wants what an operation serves.
    ///
    /// `serve` is the operation's drive table, exactly as the old `OPS[].serve` was: a set of
    /// partial weights. The sum is the appeal, in basis points of "how much of what I want does
    /// this do".
    #[must_use]
    pub fn appeal(&self, serve: &[(Drive, i32)]) -> i32 {
        let mut total: i64 = 0;
        for (drive, weight) in serve {
            total += i64::from(self.get(*drive)) * i64::from(*weight);
        }
        // Each term is at most 10_000 * 10_000, and there are at most six terms, so the sum fits
        // comfortably; the division brings it back to basis points of appeal.
        i32::try_from(total / i64::from(super::BP_SCALE)).unwrap_or(i32::MAX)
    }
}

/// An actor's six capabilities, in basis points. The old `ActorView.caps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Caps {
    /// One value per [`Capability`], indexed by [`Capability::index`].
    pub values: [i32; Capability::COUNT],
}

impl Caps {
    /// An actor that can do nothing.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            values: [0; Capability::COUNT],
        }
    }

    /// An actor with one capability at one value.
    #[must_use]
    pub const fn only(capability: Capability, value: i32) -> Self {
        let mut values = [0; Capability::COUNT];
        values[capability.index()] = value;
        Self { values }
    }

    /// The value of one capability, in basis points.
    #[must_use]
    pub const fn get(&self, capability: Capability) -> i32 {
        self.values[capability.index()]
    }

    /// The mean of the capabilities an operation needs — the old `meanCaps`.
    ///
    /// An empty need list is a programming error rather than a runtime case, so it answers zero
    /// instead of panicking: a system that finds itself here has a table to fix, not a world to
    /// halt.
    #[must_use]
    pub fn mean(&self, need: &[Capability]) -> i32 {
        if need.is_empty() {
            return 0;
        }
        let mut total: i64 = 0;
        for capability in need {
            total += i64::from(self.get(*capability));
        }
        let count = i64::try_from(need.len()).unwrap_or(1).max(1);
        i32::try_from(total / count).unwrap_or(i32::MAX)
    }
}

/// What an object affords being done to it. The old `AffordTag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AffordTag {
    /// Somebody's own footing.
    Base = 0,
    /// A seat of authority.
    Seat = 1,
    /// Stored goods.
    Stock = 2,
    /// A crowd.
    Populace = 3,
    /// A rival.
    Foe = 4,
    /// The edge of the realm.
    Frontier = 5,
    /// Armed followers.
    Retinue = 6,
    /// Another person.
    Person = 7,
    /// A place.
    Place = 8,
    /// An item.
    Item = 9,
    /// Can be kept.
    Holdable = 10,
    /// Can be improved.
    Improvable = 11,
    /// Can be moved.
    Movable = 12,
    /// Can change hands.
    Transferable = 13,
    /// Can be defended.
    Defensible = 14,
    /// Can be persuaded.
    Swayable = 15,
    /// Can be impressed.
    Impressible = 16,
}

impl AffordTag {
    /// Every tag, in wire-code order.
    pub const ALL: [Self; 17] = [
        Self::Base,
        Self::Seat,
        Self::Stock,
        Self::Populace,
        Self::Foe,
        Self::Frontier,
        Self::Retinue,
        Self::Person,
        Self::Place,
        Self::Item,
        Self::Holdable,
        Self::Improvable,
        Self::Movable,
        Self::Transferable,
        Self::Defensible,
        Self::Swayable,
        Self::Impressible,
    ];

    /// Number of tags.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Base),
            1 => Some(Self::Seat),
            2 => Some(Self::Stock),
            3 => Some(Self::Populace),
            4 => Some(Self::Foe),
            5 => Some(Self::Frontier),
            6 => Some(Self::Retinue),
            7 => Some(Self::Person),
            8 => Some(Self::Place),
            9 => Some(Self::Item),
            10 => Some(Self::Holdable),
            11 => Some(Self::Improvable),
            12 => Some(Self::Movable),
            13 => Some(Self::Transferable),
            14 => Some(Self::Defensible),
            15 => Some(Self::Swayable),
            16 => Some(Self::Impressible),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Seat => "seat",
            Self::Stock => "stock",
            Self::Populace => "populace",
            Self::Foe => "foe",
            Self::Frontier => "frontier",
            Self::Retinue => "retinue",
            Self::Person => "person",
            Self::Place => "place",
            Self::Item => "item",
            Self::Holdable => "holdable",
            Self::Improvable => "improvable",
            Self::Movable => "movable",
            Self::Transferable => "transferable",
            Self::Defensible => "defensible",
            Self::Swayable => "swayable",
            Self::Impressible => "impressible",
        }
    }
}

/// What an actor can act on. The old `ObjKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjKey {
    /// Its own footing.
    SelfGround = 0,
    /// The seat of authority.
    Throne = 1,
    /// The treasury.
    Treasury = 2,
    /// The people.
    People = 3,
    /// Rival houses.
    Rivals = 4,
    /// The border.
    Border = 5,
    /// Its retainers.
    Retainers = 6,
}

impl ObjKey {
    /// Every object, in wire-code order.
    pub const ALL: [Self; 7] = [
        Self::SelfGround,
        Self::Throne,
        Self::Treasury,
        Self::People,
        Self::Rivals,
        Self::Border,
        Self::Retainers,
    ];

    /// Number of objects.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::SelfGround),
            1 => Some(Self::Throne),
            2 => Some(Self::Treasury),
            3 => Some(Self::People),
            4 => Some(Self::Rivals),
            5 => Some(Self::Border),
            6 => Some(Self::Retainers),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SelfGround => "self",
            Self::Throne => "throne",
            Self::Treasury => "treasury",
            Self::People => "people",
            Self::Rivals => "rivals",
            Self::Border => "border",
            Self::Retainers => "retainers",
        }
    }

    /// What this object affords. The old `OBJECTS[].tags`, entry for entry.
    #[must_use]
    pub const fn tags(self) -> &'static [AffordTag] {
        match self {
            Self::SelfGround => &[
                AffordTag::Base,
                AffordTag::Improvable,
                AffordTag::Defensible,
            ],
            Self::Throne => &[AffordTag::Seat, AffordTag::Holdable],
            Self::Treasury => &[
                AffordTag::Stock,
                AffordTag::Improvable,
                AffordTag::Transferable,
            ],
            Self::People => &[AffordTag::Populace, AffordTag::Swayable, AffordTag::Movable],
            Self::Rivals => &[AffordTag::Foe, AffordTag::Holdable],
            Self::Border => &[
                AffordTag::Frontier,
                AffordTag::Defensible,
                AffordTag::Transferable,
            ],
            Self::Retainers => &[AffordTag::Retinue, AffordTag::Movable],
        }
    }
}

/// What an actor can do to an object. The old `OpKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpKey {
    /// Take it.
    Seize = 0,
    /// Make more of it.
    Grow = 1,
    /// Keep it.
    Hold = 2,
    /// Trade with it.
    Exchange = 3,
    /// Stay away from it.
    Avoid = 4,
    /// Talk about it.
    Speak = 5,
}

impl OpKey {
    /// Every operation, in wire-code order.
    pub const ALL: [Self; 6] = [
        Self::Seize,
        Self::Grow,
        Self::Hold,
        Self::Exchange,
        Self::Avoid,
        Self::Speak,
    ];

    /// Number of operations.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Seize),
            1 => Some(Self::Grow),
            2 => Some(Self::Hold),
            3 => Some(Self::Exchange),
            4 => Some(Self::Avoid),
            5 => Some(Self::Speak),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seize => "seize",
            Self::Grow => "grow",
            Self::Hold => "hold",
            Self::Exchange => "exchange",
            Self::Avoid => "avoid",
            Self::Speak => "speak",
        }
    }

    /// The primitive this operation is built from. The old `OPS[].prim`.
    #[must_use]
    pub const fn primitive(self) -> Primitive {
        match self {
            Self::Seize => Primitive::Transfer,
            Self::Grow | Self::Hold => Primitive::Shift,
            Self::Exchange => Primitive::Link,
            Self::Avoid => Primitive::Abandon,
            Self::Speak => Primitive::Speak,
        }
    }

    /// Its risk of going wrong, in basis points. The old `OPS[].risk`.
    #[must_use]
    pub const fn risk_bp(self) -> i32 {
        match self {
            Self::Seize => 4_500,
            Self::Grow => 1_500,
            Self::Hold => 500,
            Self::Exchange => 1_500,
            Self::Avoid => 0,
            Self::Speak => 1_500,
        }
    }

    /// What drives this operation serves, and how much. The old `OPS[].serve`.
    ///
    /// This is the *only* place a drive is attached to an operation, exactly as `OPS` was, so a
    /// test can check the whole table at once.
    #[must_use]
    pub const fn serves(self) -> &'static [(Drive, i32)] {
        match self {
            Self::Seize => &[
                (Drive::Power, 5_500),
                (Drive::Autonomy, 4_500),
                (Drive::Security, 3_500),
            ],
            Self::Grow => &[
                (Drive::Wealth, 4_000),
                (Drive::Power, 3_000),
                (Drive::Security, 2_000),
            ],
            Self::Hold => &[(Drive::Security, 5_000)],
            Self::Exchange => &[
                (Drive::Security, 4_000),
                (Drive::Wealth, 3_000),
                (Drive::Fame, 2_000),
            ],
            Self::Avoid => &[(Drive::Security, 5_000)],
            Self::Speak => &[(Drive::Fame, 6_000), (Drive::Power, 2_000)],
        }
    }
}

/// The one physical verb under a group of operations. The old `Primitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Primitive {
    /// Look at it — needs attention.
    Read = 0,
    /// Move it about — needs goods or reach.
    Shift = 1,
    /// Make it change hands — needs bodies or reach.
    Transfer = 2,
    /// Attach oneself to it — needs reach or goods.
    Link = 3,
    /// Stop touching it — needs the ability to leave.
    Abandon = 4,
    /// Say something about it — needs reach.
    Speak = 5,
}

impl Primitive {
    /// Every primitive, in wire-code order.
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::Shift,
        Self::Transfer,
        Self::Link,
        Self::Abandon,
        Self::Speak,
    ];

    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Read),
            1 => Some(Self::Shift),
            2 => Some(Self::Transfer),
            3 => Some(Self::Link),
            4 => Some(Self::Abandon),
            5 => Some(Self::Speak),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Shift => "shift",
            Self::Transfer => "transfer",
            Self::Link => "link",
            Self::Abandon => "abandon",
            Self::Speak => "speak",
        }
    }

    /// What an actor needs in order to perform it. The old `PRIMITIVE_NEED`.
    #[must_use]
    pub const fn need(self) -> &'static [Capability] {
        match self {
            Self::Read => &[Capability::Influence],
            Self::Shift => &[Capability::Wealth, Capability::Influence],
            Self::Transfer => &[Capability::Force, Capability::Influence],
            Self::Link => &[Capability::Influence, Capability::Wealth],
            Self::Abandon => &[Capability::Mobility],
            Self::Speak => &[Capability::Influence],
        }
    }
}

/// One of the fifteen intents the old engine could produce. The old `IntentKey`.
///
/// Kept in full, rather than collapsed immediately, because the collapse is the interesting part:
/// [`Self::kernel_intent`] says what each one becomes, and [`lost_intent`] reconstructs which old
/// intents a kernel intent absorbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LostIntent {
    /// Stay true.
    Loyal = 0,
    /// Wait and see.
    Hedge = 1,
    /// Gather goods.
    Amass = 2,
    /// Make a friend.
    Ally = 3,
    /// Strengthen a position.
    Fortify = 4,
    /// Give relief.
    Relief = 5,
    /// Ask for something.
    Petition = 6,
    /// Take something outright.
    Seize = 7,
    /// Rise against.
    Rebel = 8,
    /// Leave a master.
    Defect = 9,
    /// Speak against.
    Critique = 10,
    /// Keep it back.
    Hoard = 11,
    /// Plot with the enemy.
    Collude = 12,
    /// Take someone in.
    Shelter = 13,
    /// Strip it bare.
    Plunder = 14,
}

impl LostIntent {
    /// Every old intent, in wire-code order.
    pub const ALL: [Self; 15] = [
        Self::Loyal,
        Self::Hedge,
        Self::Amass,
        Self::Ally,
        Self::Fortify,
        Self::Relief,
        Self::Petition,
        Self::Seize,
        Self::Rebel,
        Self::Defect,
        Self::Critique,
        Self::Hoard,
        Self::Collude,
        Self::Shelter,
        Self::Plunder,
    ];

    /// Number of old intents.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Decode a wire code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Loyal),
            1 => Some(Self::Hedge),
            2 => Some(Self::Amass),
            3 => Some(Self::Ally),
            4 => Some(Self::Fortify),
            5 => Some(Self::Relief),
            6 => Some(Self::Petition),
            7 => Some(Self::Seize),
            8 => Some(Self::Rebel),
            9 => Some(Self::Defect),
            10 => Some(Self::Critique),
            11 => Some(Self::Hoard),
            12 => Some(Self::Collude),
            13 => Some(Self::Shelter),
            14 => Some(Self::Plunder),
            _ => None,
        }
    }

    /// The stable English name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Loyal => "loyal",
            Self::Hedge => "hedge",
            Self::Amass => "amass",
            Self::Ally => "ally",
            Self::Fortify => "fortify",
            Self::Relief => "relief",
            Self::Petition => "petition",
            Self::Seize => "seize",
            Self::Rebel => "rebel",
            Self::Defect => "defect",
            Self::Critique => "critique",
            Self::Hoard => "hoard",
            Self::Collude => "collude",
            Self::Shelter => "shelter",
            Self::Plunder => "plunder",
        }
    }

    /// The kernel intent this old intent becomes.
    ///
    /// The rule is "what can a being actually *do* with this in one tick", and the five kernel
    /// intents are the whole answer:
    ///
    /// | kernel intent | old intents | why |
    /// |---|---|---|
    /// | `Idle` | loyal | standing by is doing nothing |
    /// | `Rest` | hedge, fortify, shelter | all three are stay-put-and-consolidate |
    /// | `Forage` | amass, hoard, seize, plunder | all four are acquiring goods |
    /// | `Socialize` | ally, relief, petition, critique, collude | all five need another person's ear |
    /// | `Move` | rebel, defect | both are leaving a place |
    ///
    /// Five of the fifteen survive as themselves; ten are absorbed. `Move` is the thinnest rung —
    /// only the two defections reach it — which is why it is the one to watch if the old semantics
    /// ever matter again.
    #[must_use]
    pub const fn kernel_intent(self) -> BeingIntent {
        match self {
            Self::Loyal => BeingIntent::Idle,
            Self::Hedge | Self::Fortify | Self::Shelter => BeingIntent::Rest,
            Self::Amass | Self::Hoard | Self::Seize | Self::Plunder => BeingIntent::Forage,
            Self::Ally | Self::Relief | Self::Petition | Self::Critique | Self::Collude => {
                BeingIntent::Socialize
            }
            Self::Rebel | Self::Defect => BeingIntent::Move,
        }
    }
}

/// The old `deriveEffect`: (what the object affords, what is being done) -> an old intent.
///
/// The branches are the old switch, in the old order. The order matters: `seize` on the throne
/// is a petition, not a seizure, because a seat is something you can only ask for.
#[must_use]
pub fn old_intent(tags: &[AffordTag], op: OpKey) -> LostIntent {
    let has = |tag: AffordTag| tags.contains(&tag);
    match op {
        OpKey::Seize => {
            if has(AffordTag::Frontier) || has(AffordTag::Foe) {
                LostIntent::Plunder
            } else if has(AffordTag::Seat) {
                LostIntent::Petition
            } else if has(AffordTag::Populace) {
                LostIntent::Rebel
            } else if has(AffordTag::Stock) {
                LostIntent::Amass
            } else if has(AffordTag::Retinue) {
                LostIntent::Defect
            } else {
                LostIntent::Seize
            }
        }
        OpKey::Grow => {
            if has(AffordTag::Populace) {
                LostIntent::Relief
            } else if has(AffordTag::Stock) || has(AffordTag::Retinue) {
                LostIntent::Amass
            } else if has(AffordTag::Seat) {
                LostIntent::Seize
            } else {
                LostIntent::Fortify
            }
        }
        OpKey::Hold => {
            if has(AffordTag::Stock) {
                LostIntent::Hoard
            } else if has(AffordTag::Populace) {
                LostIntent::Shelter
            } else if has(AffordTag::Foe) {
                LostIntent::Hedge
            } else {
                LostIntent::Loyal
            }
        }
        OpKey::Exchange => {
            if has(AffordTag::Populace) {
                LostIntent::Relief
            } else if has(AffordTag::Frontier) {
                LostIntent::Collude
            } else {
                LostIntent::Ally
            }
        }
        OpKey::Avoid => {
            if has(AffordTag::Populace) || has(AffordTag::Foe) {
                LostIntent::Shelter
            } else {
                LostIntent::Hedge
            }
        }
        OpKey::Speak => {
            if has(AffordTag::Populace) || has(AffordTag::Retinue) {
                LostIntent::Ally
            } else if has(AffordTag::Stock) {
                LostIntent::Relief
            } else {
                LostIntent::Critique
            }
        }
    }
}

/// The projection CAP-058 is really about: (tags, op) -> one of the kernel's five intents.
#[must_use]
pub fn derive_intent(tags: &[AffordTag], op: OpKey) -> BeingIntent {
    old_intent(tags, op).kernel_intent()
}

/// The old intents that a kernel intent absorbed, in code order.
///
/// Used by tests and by any projection that wants to say "this being is foraging, which in the old
/// engine would have been described as hoarding" — the loss is visible rather than silent.
#[must_use]
pub fn lost_intent(intent: BeingIntent) -> Vec<LostIntent> {
    LostIntent::ALL
        .into_iter()
        .filter(|old| old.kernel_intent() == intent)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_closed_set_round_trips_and_is_exhaustive() {
        for drive in Drive::ALL {
            assert_eq!(Drive::from_code(drive.code()), Some(drive));
            assert!(!drive.as_str().is_empty());
            assert_eq!(drive.index(), drive.code() as usize);
        }
        assert_eq!(Drive::from_code(6), None);
        for capability in Capability::ALL {
            assert_eq!(Capability::from_code(capability.code()), Some(capability));
            assert!(!capability.as_str().is_empty());
        }
        assert_eq!(Capability::from_code(6), None);
        for tag in AffordTag::ALL {
            assert_eq!(AffordTag::from_code(tag.code()), Some(tag));
            assert!(!tag.as_str().is_empty());
        }
        assert_eq!(AffordTag::from_code(17), None);
        for object in ObjKey::ALL {
            assert_eq!(ObjKey::from_code(object.code()), Some(object));
            assert!(!object.tags().is_empty());
        }
        assert_eq!(ObjKey::from_code(7), None);
        for op in OpKey::ALL {
            assert_eq!(OpKey::from_code(op.code()), Some(op));
            assert_eq!(
                Primitive::from_code(op.primitive().code()),
                Some(op.primitive())
            );
            assert!(!op.serves().is_empty(), "{op:?} serves no drive at all");
            assert!((0..=super::super::BP_SCALE).contains(&op.risk_bp()));
        }
        assert_eq!(OpKey::from_code(6), None);
        for primitive in Primitive::ALL {
            assert_eq!(Primitive::from_code(primitive.code()), Some(primitive));
            assert!(!primitive.need().is_empty());
        }
        assert_eq!(Primitive::from_code(6), None);
        for old in LostIntent::ALL {
            assert_eq!(LostIntent::from_code(old.code()), Some(old));
            assert!(!old.as_str().is_empty());
        }
        assert_eq!(LostIntent::from_code(15), None);
    }

    #[test]
    fn the_operation_table_is_the_old_one() {
        // The six serve tables and six risks, transcribed from `OPS` and checked here so a later
        // edit cannot quietly rebalance the game.
        assert_eq!(OpKey::Seize.risk_bp(), 4_500);
        assert_eq!(OpKey::Grow.risk_bp(), 1_500);
        assert_eq!(OpKey::Hold.risk_bp(), 500);
        assert_eq!(OpKey::Exchange.risk_bp(), 1_500);
        assert_eq!(OpKey::Avoid.risk_bp(), 0);
        assert_eq!(OpKey::Speak.risk_bp(), 1_500);
        assert_eq!(OpKey::Hold.serves(), &[(Drive::Security, 5_000)]);
        assert_eq!(OpKey::Avoid.serves(), &[(Drive::Security, 5_000)]);
        assert_eq!(
            OpKey::Speak.serves(),
            &[(Drive::Fame, 6_000), (Drive::Power, 2_000)]
        );
        // Every operation maps onto a primitive, and every primitive is reachable.
        let mut seen = std::collections::BTreeSet::new();
        for op in OpKey::ALL {
            seen.insert(op.primitive());
        }
        // `read` has no operation in the old table: nothing in it was a pure look.
        assert_eq!(seen.len(), 5);
        assert!(!seen.contains(&Primitive::Read));
    }

    #[test]
    fn the_object_table_is_the_old_one() {
        assert_eq!(
            ObjKey::SelfGround.tags(),
            &[
                AffordTag::Base,
                AffordTag::Improvable,
                AffordTag::Defensible
            ]
        );
        assert_eq!(
            ObjKey::Throne.tags(),
            &[AffordTag::Seat, AffordTag::Holdable]
        );
        assert_eq!(
            ObjKey::People.tags(),
            &[AffordTag::Populace, AffordTag::Swayable, AffordTag::Movable]
        );
        assert_eq!(
            ObjKey::Rivals.tags(),
            &[AffordTag::Foe, AffordTag::Holdable]
        );
        // No object is untagged, or it could never be acted on.
        for object in ObjKey::ALL {
            assert!(
                !object.tags().is_empty(),
                "{object:?} affords nothing and could never be chosen"
            );
        }
    }

    #[test]
    fn the_projection_reaches_every_kernel_intent() {
        // The image of the projection is the whole kernel vocabulary: no intent is dead.
        let mut reached = std::collections::BTreeSet::new();
        for object in ObjKey::ALL {
            for op in OpKey::ALL {
                reached.insert(derive_intent(object.tags(), op));
            }
        }
        assert_eq!(reached.len(), BeingIntent::ALL.len());
        for intent in BeingIntent::ALL {
            assert!(
                reached.contains(&intent),
                "{intent:?} can never be produced"
            );
            assert!(
                !lost_intent(intent).is_empty(),
                "{intent:?} absorbed nothing"
            );
        }
    }

    #[test]
    fn the_projection_is_lossy_and_the_loss_is_named() {
        // Fifteen old intents become five, so ten distinctions are gone. The number is asserted
        // rather than described: if a later edit keeps more of them, this fails and the count in
        // the module documentation has to move with it.
        let total: usize = BeingIntent::ALL
            .into_iter()
            .map(|intent| lost_intent(intent).len())
            .sum();
        assert_eq!(total, LostIntent::COUNT);
        let surviving = BeingIntent::ALL
            .into_iter()
            .filter(|intent| lost_intent(*intent).len() == 1)
            .count();
        assert_eq!(surviving, 1, "only `Idle` maps one-to-one");
    }

    #[test]
    fn a_seat_is_asked_for_and_a_border_is_plundered() {
        // The ordering of the old switch, checked on the two cases it was written for.
        assert_eq!(
            old_intent(ObjKey::Throne.tags(), OpKey::Seize),
            LostIntent::Petition
        );
        assert_eq!(
            derive_intent(ObjKey::Throne.tags(), OpKey::Seize),
            BeingIntent::Socialize
        );
        assert_eq!(
            old_intent(ObjKey::Border.tags(), OpKey::Seize),
            LostIntent::Plunder
        );
        assert_eq!(
            derive_intent(ObjKey::Border.tags(), OpKey::Seize),
            BeingIntent::Forage
        );
        // An untagged object cannot be seized into anything but a bare seizure.
        assert_eq!(old_intent(&[], OpKey::Seize), LostIntent::Seize);
        assert_eq!(old_intent(&[], OpKey::Hold), LostIntent::Loyal);
    }

    #[test]
    fn appeal_is_a_weighted_sum_in_basis_points() {
        // A being that wants only security, offered an operation that is half security, gets half
        // of its want back.
        let drives = Drives::only(Drive::Security, super::super::BP_SCALE);
        assert_eq!(drives.appeal(&[(Drive::Security, 5_000)]), 5_000);
        // Wants nothing, gets nothing.
        assert_eq!(Drives::none().appeal(OpKey::Seize.serves()), 0);
        // A drive the operation does not serve contributes nothing.
        let fame_only = Drives::only(Drive::Fame, super::super::BP_SCALE);
        assert_eq!(fame_only.appeal(&[(Drive::Security, 5_000)]), 0);
        assert_eq!(fame_only.appeal(OpKey::Speak.serves()), 6_000);
    }

    #[test]
    fn capability_means_ignore_the_capabilities_an_action_does_not_need() {
        let caps = Caps {
            values: [
                super::super::BP_SCALE, // force
                0,                      // wealth
                5_000,                  // influence
                0,                      // authority
                super::super::BP_SCALE, // mobility
                0,                      // loyalty
            ],
        };
        assert_eq!(caps.mean(Primitive::Speak.need()), 5_000);
        assert_eq!(
            caps.mean(Primitive::Transfer.need()),
            7_500,
            "force and influence average"
        );
        assert_eq!(caps.mean(Primitive::Abandon.need()), super::super::BP_SCALE);
        // An empty need list answers zero rather than panicking.
        assert_eq!(caps.mean(&[]), 0);
        // An actor who can do nothing has a zero mean everywhere.
        for primitive in Primitive::ALL {
            assert_eq!(Caps::none().mean(primitive.need()), 0);
        }
    }
}
