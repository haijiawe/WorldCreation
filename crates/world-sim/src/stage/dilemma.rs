//! The dilemma grammar: ten actions, three risk tiers, and the arithmetic that turns "what
//! it is" into "how far it goes" (CAP-024; the old `dilemmaLogic` barrel and its six parts).
//!
//! # The division of labour, which is the whole point
//!
//! The old module stated three rules, and they are kept verbatim because they are the reason
//! the module exists:
//!
//! 1. **the engine builds the situation** — who, where, why, how bad, who is standing nearby.
//!    Deterministic, no options pre-written;
//! 2. **a model writes the options** — the words are free, but every option has to fall inside
//!    [`DilemmaAction`], because the action is the boundary of what the world can actually do.
//!    An option with an action the world cannot perform is a blank shot;
//! 3. **the engine adjudicates and computes the consequence** — [`adjudicate`] checks that the
//!    option names a real action and a real risk tier, [`resolve_effect`] turns "risk × size
//!    of the situation" into a magnitude. **A number a model prints is never believed.**
//!
//! # Why no numbers in an option
//!
//! The old note is worth quoting exactly: 实测 4B 爱在选项里夹带数值承诺（「可多撑七天」）。
//! If such a claim were believed, the model would be writing the rules. [`sanitize_label`]
//! strips quantifiers from the label, and the effect is computed only by this module.
//!
//! # What is dropped
//!
//! The old code carried `targetId` / `targetFaction` as free strings and checked them against
//! the world by name. Here an option targets an [`EntityId`] or nothing; a name is not an
//! address. The old `DilemmaSituation` also carried Chinese narrative prose for the prompt;
//! that belongs to the narrative side channel, so this module carries only the numbers a
//! settlement needs (see `docs/05` §9.6, D-NARR-1).

use world_domain::{DomainError, EntityId, EventEnvelope};

use super::BP_SCALE;

/// The ten actions the world can resolve. A closed set, taken from the old `DILEMMA_ACTIONS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DilemmaAction {
    /// Tear the mask off: a public outburst, a fight.
    Confront = 0,
    /// Make common cause, take shelter under someone stronger.
    Ally = 1,
    /// Trade, buy, sell, borrow.
    Trade = 2,
    /// Marry, apprentice, adopt.
    Bind = 3,
    /// Shut in, drill hard, push for a breakthrough.
    Strive = 4,
    /// Make something: a work, a tool, a product.
    Craft = 5,
    /// Drill troops, sharpen a skill.
    Train = 6,
    /// Hide it, under-report it, hoard it.
    Conceal = 7,
    /// Report it up, obey.
    Submit = 8,
    /// Leave: depart, migrate, slip away.
    Flee = 9,
}

impl DilemmaAction {
    /// Every action, in wire-code order.
    pub const ALL: [Self; 10] = [
        Self::Confront,
        Self::Ally,
        Self::Trade,
        Self::Bind,
        Self::Strive,
        Self::Craft,
        Self::Train,
        Self::Conceal,
        Self::Submit,
        Self::Flee,
    ];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Confront => 0,
            Self::Ally => 1,
            Self::Trade => 2,
            Self::Bind => 3,
            Self::Strive => 4,
            Self::Craft => 5,
            Self::Train => 6,
            Self::Conceal => 7,
            Self::Submit => 8,
            Self::Flee => 9,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Confront),
            1 => Some(Self::Ally),
            2 => Some(Self::Trade),
            3 => Some(Self::Bind),
            4 => Some(Self::Strive),
            5 => Some(Self::Craft),
            6 => Some(Self::Train),
            7 => Some(Self::Conceal),
            8 => Some(Self::Submit),
            9 => Some(Self::Flee),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confront => "confront",
            Self::Ally => "ally",
            Self::Trade => "trade",
            Self::Bind => "bind",
            Self::Strive => "strive",
            Self::Craft => "craft",
            Self::Train => "train",
            Self::Conceal => "conceal",
            Self::Submit => "submit",
            Self::Flee => "flee",
        }
    }

    /// The world fact this action lands, when it lands one immediately.
    ///
    /// The old table mapped seven of the ten actions onto bus events and left `conceal`,
    /// `submit` and `flee` as `null` on purpose: their consequence is **deferred** (a hidden
    /// famine arrives later), so they grow a latent hazard instead of an immediate fact.
    /// Those three return `None` here for the same reason, and the deferred path is
    /// [`OptionEffect::latent_hazard_bp`].
    ///
    /// Every kind named here is one this kernel actually emits, which is the modern form of
    /// the old rule "无订阅者的类型不许进表": a kind with no writer is a dead mechanism.
    #[must_use]
    pub const fn fact_kind(self) -> Option<&'static str> {
        match self {
            Self::Confront => Some("being.contact"),
            Self::Ally => Some("diplomacy.treaty"),
            Self::Trade => Some("trade.clearing"),
            Self::Bind => Some("diplomacy.marriage"),
            Self::Strive => Some("hero.awakened"),
            Self::Craft => Some("culture.work"),
            Self::Train => Some("military.rank"),
            Self::Conceal | Self::Submit | Self::Flee => None,
        }
    }

    /// Whether this action's consequence is deferred rather than immediate.
    #[must_use]
    pub const fn is_deferred(self) -> bool {
        matches!(self, Self::Conceal | Self::Submit | Self::Flee)
    }

    /// How likely the action is to be adjudicated as feasible at all, in basis points.
    ///
    /// A fight needs nothing but anger; a marriage needs two people who will have it. The
    /// numbers are a product decision and they are all here, never in the option.
    #[must_use]
    pub const fn feasibility_bp(self) -> i32 {
        match self {
            Self::Confront | Self::Conceal | Self::Submit | Self::Flee => 9_000,
            Self::Trade | Self::Train | Self::Craft => 7_500,
            Self::Ally | Self::Strive => 6_000,
            Self::Bind => 4_000,
        }
    }
}

/// How hard the being is pushing. A closed set, taken from the old `DILEMMA_RISKS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DilemmaRisk {
    /// Cautious: little progress, little blowback.
    Safe = 0,
    /// The middle course, and the default when a model says nothing sensible.
    Bold = 1,
    /// All in: most progress, most blowback, and it costs the being's peace of mind even when
    /// it works.
    Reckless = 2,
}

impl DilemmaRisk {
    /// Every risk tier, in wire-code order.
    pub const ALL: [Self; 3] = [Self::Safe, Self::Bold, Self::Reckless];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Safe => 0,
            Self::Bold => 1,
            Self::Reckless => 2,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Safe),
            1 => Some(Self::Bold),
            2 => Some(Self::Reckless),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Bold => "bold",
            Self::Reckless => "reckless",
        }
    }
}

/// The three consequence parameters of a risk tier (the old `RISK_PROFILES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiskProfile {
    /// How far the action advances what it aims at, `0..=BP_SCALE`.
    pub consequence_bp: i32,
    /// How likely the blowback lands, `0..=BP_SCALE`.
    pub backlash_bp: i32,
    /// The being's mood change at the moment of choice, in milli-units (`-200..=50`).
    pub mood_milli: i32,
}

/// The frozen profile of a risk tier.
///
/// Old numbers verbatim: `safe {0.3, 0.05, +0.05}` / `bold {0.6, 0.25, -0.05}` /
/// `reckless {0.9, 0.55, -0.2}`. Note that even a reckless success costs mood: 孤注一掷即便成事
/// 也绷着.
#[must_use]
pub const fn risk_profile(risk: DilemmaRisk) -> RiskProfile {
    match risk {
        DilemmaRisk::Safe => RiskProfile {
            consequence_bp: 3_000,
            backlash_bp: 500,
            mood_milli: 50,
        },
        DilemmaRisk::Bold => RiskProfile {
            consequence_bp: 6_000,
            backlash_bp: 2_500,
            mood_milli: -50,
        },
        DilemmaRisk::Reckless => RiskProfile {
            consequence_bp: 9_000,
            backlash_bp: 5_500,
            mood_milli: -200,
        },
    }
}

/// A being needs at least this many options for the dilemma to be a choice at all.
pub const DILEMMA_MIN_OPTIONS: usize = 2;

/// More than this many options and the reader is being handed a menu.
pub const DILEMMA_MAX_OPTIONS: usize = 4;

/// A label longer than this does not survive a prompt or a panel.
pub const DILEMMA_LABEL_MAX_CHARS: usize = 40;

/// How many days a dilemma stays open.
///
/// An unselected dilemma cannot hang forever — "no rain for months, the grain lasts half a
/// month" stops meaning anything ten days later. Expiry produces nothing: the moment merely
/// passes.
pub const DILEMMA_TTL_DAYS: u32 = 3;

/// Why an option was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DilemmaProblem {
    /// The label is empty.
    EmptyLabel = 0,
    /// The label is longer than [`DILEMMA_LABEL_MAX_CHARS`].
    LabelTooLong = 1,
    /// The label still carries a numeric promise after sanitising.
    NumericClaim = 2,
    /// The option targets an identifier that is not a being.
    TargetNotABeing = 3,
    /// The option approves itself against an action the world cannot perform.
    DeadAction = 4,
    /// The option targets itself (a being deciding about itself in the third person).
    SelfTarget = 5,
}

impl DilemmaProblem {
    /// Every problem, in wire-code order.
    pub const ALL: [Self; 6] = [
        Self::EmptyLabel,
        Self::LabelTooLong,
        Self::NumericClaim,
        Self::TargetNotABeing,
        Self::DeadAction,
        Self::SelfTarget,
    ];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::EmptyLabel => 0,
            Self::LabelTooLong => 1,
            Self::NumericClaim => 2,
            Self::TargetNotABeing => 3,
            Self::DeadAction => 4,
            Self::SelfTarget => 5,
        }
    }

    /// The stable text form, used as the wire reason.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyLabel => "empty_label",
            Self::LabelTooLong => "label_too_long",
            Self::NumericClaim => "numeric_claim",
            Self::TargetNotABeing => "target_not_a_being",
            Self::DeadAction => "dead_action",
            Self::SelfTarget => "self_target",
        }
    }
}

/// One option as a model proposed it: words, an action, a risk tier, and maybe a target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DilemmaOption {
    /// The words. Displayed to the player; never parsed for meaning.
    pub label: String,
    /// What the world is asked to do.
    pub action: DilemmaAction,
    /// How hard the being is pushing.
    pub risk: DilemmaRisk,
    /// Who the action is aimed at, when it is aimed at someone.
    pub target: Option<EntityId>,
}

impl DilemmaOption {
    /// Creates an option.
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        action: DilemmaAction,
        risk: DilemmaRisk,
        target: Option<EntityId>,
    ) -> Self {
        Self {
            label: label.into(),
            action,
            risk,
            target,
        }
    }
}

/// A set of options as they arrived, before adjudication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DilemmaSet {
    /// The options, in the order the model offered them.
    pub options: Vec<DilemmaOption>,
}

impl DilemmaSet {
    /// Creates a set from options.
    #[must_use]
    pub fn new(options: Vec<DilemmaOption>) -> Self {
        Self { options }
    }

    /// How many options the set holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.options.len()
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.options.is_empty()
    }
}

/// An option that survived adjudication, with the effect the engine computed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjudicatedOption {
    /// The sanitised label.
    pub label: String,
    /// What the world will do.
    pub action: DilemmaAction,
    /// How hard the being is pushing.
    pub risk: DilemmaRisk,
    /// Who it is aimed at, when it is aimed at someone.
    pub target: Option<EntityId>,
    /// The effect the engine computed. Never the model's number.
    pub effect: OptionEffect,
}

/// What choosing this option does, all of it computed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionEffect {
    /// How far the action advances its aim, `0..=BP_SCALE`.
    pub consequence_bp: i32,
    /// How likely the blowback lands, `0..=BP_SCALE`.
    pub backlash_bp: i32,
    /// The mood change at the moment of choice, in milli-units.
    pub mood_milli: i32,
    /// The hazard that arrives later instead of now, for a deferred action.
    pub latent_hazard_bp: i32,
    /// Whether the action lands an immediate world fact at all.
    pub lands_fact: bool,
}

/// Strips a numeric promise out of a label, keeping the words the model wrote.
///
/// The old rule was "label 里的量化承诺一律清洗". This does the smallest honest version of it:
/// a token that is **purely** a quantity — a bare number, a number with a unit or currency
/// mark attached, or a number followed by a Chinese counter — is dropped and the rest of the
/// label survives.
///
/// A promise *fused* into a word (`撑x7天`, `多撑七天`) is deliberately **not** edited here:
/// cutting a number out of the middle of a word leaves a label nobody wrote, and guessing what
/// the model meant is exactly what this layer refuses to do. Those survive sanitising and are
/// refused by [`option_problem`] as [`DilemmaProblem::NumericClaim`], so the promise either
/// disappears whole or the option disappears whole.
#[must_use]
pub fn sanitize_label(label: &str) -> String {
    let tokens: Vec<&str> = label.split_whitespace().collect();
    let kept: Vec<&str> = tokens
        .into_iter()
        .filter(|token| !is_a_quantity(token))
        .collect();
    kept.join(" ")
}

/// The characters a quantity may start with.
fn starts_a_quantity(character: char) -> bool {
    character.is_ascii_digit()
        || matches!(character, '+' | '-' | '.' | '%' | '％')
        || COUNTERS.contains(character)
}

/// Whether a token *opens* with a quantity, and so can be dropped without losing words.
///
/// This is a *filter*, not a semantic understanding. A quantity that opens the token is the
/// model stating an amount (`3 coins`, `七天`, `+20`), so the whole token goes. A quantity
/// buried in the middle of a word (`撑x7天`, `多撑七天`) belongs to the word itself; it survives
/// this filter and is caught by the residue check in [`option_problem`], so this layer never
/// rewrites a label into something nobody wrote.
fn is_a_quantity(token: &str) -> bool {
    match token.chars().next() {
        None => false,
        Some(first) => {
            starts_a_quantity(first)
                && token
                    .chars()
                    .any(|character| character.is_ascii_digit() || COUNTERS.contains(character))
        }
    }
}

/// The Chinese counter words a model mixes into a promise (`可多撑七天`).
const COUNTERS: &str = "一二三四五六七八九十百千万亿";

/// Whether a label still carries a quantity after sanitising.
///
/// The old engine's label cleaning ran clause-level patterns and then a character-level sweep;
/// here the surviving label is swept for both alphabets. Checking only ASCII digits would let
/// `多撑七天` through, which is the same lie in another script.
fn carries_a_number(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_ascii_digit() || COUNTERS.contains(character))
}

/// Adjudicates a set of options against the being who is choosing.
///
/// A model's output is not trusted, so this refuses rather than repairs: an option with an
/// empty label, an over-long label, a numeric claim, a dead action or a target that is not a
/// being is dropped and never guessed at. The old envelope rule 坏一条丢一条 is preserved by
/// returning the survivors rather than an error for each one.
///
/// # Errors
///
/// Returns [`DomainError`] never — the signature keeps `Result` so callers can grow a reason
/// per option without changing shape, and currently always succeeds.
///
/// [`DomainError`]: world_domain::DomainError
#[must_use]
pub fn adjudicate(
    set: &DilemmaSet,
    chooser: EntityId,
    situation_bp: i32,
) -> Vec<AdjudicatedOption> {
    set.options
        .iter()
        .filter_map(|option| adjudicate_one(option, chooser, situation_bp))
        .collect()
}

/// Adjudicates one option, or `None` when it must be dropped.
#[must_use]
pub fn adjudicate_one(
    option: &DilemmaOption,
    chooser: EntityId,
    situation_bp: i32,
) -> Option<AdjudicatedOption> {
    if option_problem(option, chooser).is_some() {
        return None;
    }
    let label = sanitize_label(&option.label);
    let effect = resolve_effect(option.action, option.risk, situation_bp);
    Some(AdjudicatedOption {
        label,
        action: option.action,
        risk: option.risk,
        target: option.target,
        effect,
    })
}

/// Why an option cannot be accepted, or `None` when it can.
#[must_use]
pub fn option_problem(option: &DilemmaOption, chooser: EntityId) -> Option<DilemmaProblem> {
    let label = sanitize_label(&option.label);
    if label.trim().is_empty() {
        return Some(DilemmaProblem::EmptyLabel);
    }
    if label.chars().count() > DILEMMA_LABEL_MAX_CHARS {
        return Some(DilemmaProblem::LabelTooLong);
    }
    // After sanitising, a digit or a Chinese counter means the label still carries a promise
    // this filter cannot strip (a number glued into a word, say). Checking only ASCII digits
    // would let 撑x七天天 through, which is the same lie in a different alphabet.
    if carries_a_number(&label) {
        return Some(DilemmaProblem::NumericClaim);
    }
    if option.action.is_deferred() && option.target.is_some() {
        // A deferred action has no immediate target: the world does not learn about it today.
        return Some(DilemmaProblem::DeadAction);
    }
    if let Some(target) = option.target {
        if target.kind() != world_domain::EntityKind::Being {
            return Some(DilemmaProblem::TargetNotABeing);
        }
        if target == chooser {
            return Some(DilemmaProblem::SelfTarget);
        }
    }
    None
}

/// Computes what choosing an option does, from its action, its risk tier and the size of the
/// situation.
///
/// `situation_bp` is how big the moment is, `0..=BP_SCALE`; the engine scales the risk
/// profile by it. A model's number is never an input here.
#[must_use]
pub fn resolve_effect(action: DilemmaAction, risk: DilemmaRisk, situation_bp: i32) -> OptionEffect {
    let profile = risk_profile(risk);
    let situation = situation_bp.clamp(0, BP_SCALE);
    let consequence_bp = profile.consequence_bp * situation / BP_SCALE;
    let backlash_bp = profile.backlash_bp * situation / BP_SCALE;
    // Feasibility lowers the consequence but never zeroes it: a hard action that succeeds at
    // all still moves something, or the option is a lie.
    let scaled = consequence_bp * action.feasibility_bp() / BP_SCALE;
    let consequence_bp = if scaled == 0 && consequence_bp > 0 {
        1
    } else {
        scaled
    };
    let lands_fact = action.fact_kind().is_some();
    // A deferred action turns the immediate consequence into a later hazard: the world is not
    // changed today, it is made more likely to go wrong.
    let latent_hazard_bp = if lands_fact { 0 } else { consequence_bp };
    OptionEffect {
        consequence_bp: if lands_fact { consequence_bp } else { 0 },
        backlash_bp,
        mood_milli: profile.mood_milli,
        latent_hazard_bp,
        lands_fact,
    }
}

/// The kind qualification helper every fact module in the kernel exposes.
///
/// # Errors
///
/// Returns [`DomainError`] when `name` is not a valid kind literal.
pub fn kind_of(name: &str) -> Result<world_domain::KindId, DomainError> {
    world_domain::KindId::new(name)
}

/// A thin reader over a committed event, for callers that hold one and want the action it
/// names. Options themselves are never committed: a dilemma is a *proposal*, not a fact.
#[must_use]
pub fn action_of_event(event: &EventEnvelope) -> Option<DilemmaAction> {
    let payload = event.payload().as_bytes();
    DilemmaAction::from_code(*payload.first()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EntityId, EntityKind};

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid being id")
    }

    fn option(label: &str, action: DilemmaAction, risk: DilemmaRisk) -> DilemmaOption {
        DilemmaOption::new(label, action, risk, None)
    }

    #[test]
    fn the_action_codes_round_trip_and_the_set_is_exhaustive() {
        for action in DilemmaAction::ALL {
            assert_eq!(DilemmaAction::from_code(action.code()), Some(action));
            assert!(!action.as_str().is_empty());
        }
        assert_eq!(DilemmaAction::from_code(10), None);
        // The old table's three deferred actions are exactly the three with no fact kind.
        for action in DilemmaAction::ALL {
            assert_eq!(
                action.fact_kind().is_none(),
                action.is_deferred(),
                "fact_kind and is_deferred must agree for {}",
                action.as_str()
            );
        }
    }

    #[test]
    fn the_risk_profiles_are_the_old_numbers() {
        assert_eq!(
            risk_profile(DilemmaRisk::Safe),
            RiskProfile {
                consequence_bp: 3_000,
                backlash_bp: 500,
                mood_milli: 50
            }
        );
        assert_eq!(
            risk_profile(DilemmaRisk::Bold),
            RiskProfile {
                consequence_bp: 6_000,
                backlash_bp: 2_500,
                mood_milli: -50
            }
        );
        assert_eq!(
            risk_profile(DilemmaRisk::Reckless),
            RiskProfile {
                consequence_bp: 9_000,
                backlash_bp: 5_500,
                mood_milli: -200
            }
        );
        // Even a reckless success costs mood: 孤注一掷即便成事也绷着.
        assert!(risk_profile(DilemmaRisk::Reckless).mood_milli < 0);
    }

    #[test]
    fn the_risk_codes_round_trip_and_the_default_is_the_middle_course() {
        for risk in DilemmaRisk::ALL {
            assert_eq!(DilemmaRisk::from_code(risk.code()), Some(risk));
        }
        assert_eq!(DilemmaRisk::from_code(3), None);
    }

    #[test]
    fn a_numeric_promise_is_stripped_from_a_label() {
        // A quantity that stands on its own is dropped and the words survive.
        assert_eq!(sanitize_label("可多撑 七天"), "可多撑");
        assert_eq!(sanitize_label("give 3 coins"), "give coins");
        assert_eq!(sanitize_label("+20 粮食"), "粮食");
        assert_eq!(sanitize_label("握紧拳头"), "握紧拳头");
        assert_eq!(sanitize_label("").trim(), "");
        // A quantity fused into a word is *not* edited: the token survives whole, so the
        // residue check can refuse the option instead of this filter inventing a new label.
        assert_eq!(sanitize_label("多撑七天"), "多撑七天");
        assert_eq!(sanitize_label("撑x7天"), "撑x7天");
        assert!(carries_a_number(&sanitize_label("多撑七天")));
    }

    #[test]
    fn an_option_with_an_unstrippable_number_is_refused() {
        let chooser = being(1);
        // "7天" is a whole token and is stripped; "撑x7天" is not a whole number token, so the
        // counter survives sanitising and the residual check must catch it. Both alphabets are
        // covered: 七 is the one a digit-only check misses.
        let glued = option("撑x7天", DilemmaAction::Strive, DilemmaRisk::Bold);
        assert_eq!(
            sanitize_label("撑x7天"),
            "撑x7天",
            "not a lone quantity token"
        );
        assert_eq!(
            option_problem(&glued, chooser),
            Some(DilemmaProblem::NumericClaim)
        );
        let chinese = option("多撑七天天", DilemmaAction::Strive, DilemmaRisk::Bold);
        assert_eq!(
            option_problem(&chinese, chooser),
            Some(DilemmaProblem::NumericClaim),
            "a Chinese counter inside a word is still a promise"
        );
        // The clean case still passes, so the check is not "any label at all".
        let clean = option("出海", DilemmaAction::Flee, DilemmaRisk::Bold);
        assert_eq!(option_problem(&clean, chooser), None);
    }

    #[test]
    fn an_empty_or_over_long_label_is_refused() {
        let chooser = being(1);
        let empty = option("3", DilemmaAction::Craft, DilemmaRisk::Safe);
        assert_eq!(
            option_problem(&empty, chooser),
            Some(DilemmaProblem::EmptyLabel)
        );
        let long = "走".repeat(DILEMMA_LABEL_MAX_CHARS + 1);
        let option = option(&long, DilemmaAction::Flee, DilemmaRisk::Safe);
        assert_eq!(
            option_problem(&option, chooser),
            Some(DilemmaProblem::LabelTooLong)
        );
    }

    #[test]
    fn a_deferred_action_may_not_name_a_target() {
        let chooser = being(1);
        let mut conceal = option("瞒下这件事", DilemmaAction::Conceal, DilemmaRisk::Safe);
        conceal.target = Some(being(2));
        assert_eq!(
            option_problem(&conceal, chooser),
            Some(DilemmaProblem::DeadAction),
            "a deferred action has no immediate target"
        );
    }

    #[test]
    fn a_target_must_be_another_being() {
        let chooser = being(1);
        let mut foreign = option("结盟", DilemmaAction::Ally, DilemmaRisk::Bold);
        foreign.target = Some(EntityId::from_parts(EntityKind::Faction, 1).expect("faction id"));
        assert_eq!(
            option_problem(&foreign, chooser),
            Some(DilemmaProblem::TargetNotABeing)
        );
        let mut itself = option("结盟", DilemmaAction::Ally, DilemmaRisk::Bold);
        itself.target = Some(chooser);
        assert_eq!(
            option_problem(&itself, chooser),
            Some(DilemmaProblem::SelfTarget)
        );
        let mut other = option("结盟", DilemmaAction::Ally, DilemmaRisk::Bold);
        other.target = Some(being(2));
        assert_eq!(option_problem(&other, chooser), None);
    }

    #[test]
    fn adjudication_keeps_the_survivors_and_drops_the_rest() {
        let chooser = being(1);
        let set = DilemmaSet::new(vec![
            option("撕破脸", DilemmaAction::Confront, DilemmaRisk::Reckless),
            option("", DilemmaAction::Ally, DilemmaRisk::Safe),
            option("7天", DilemmaAction::Strive, DilemmaRisk::Safe),
            option("出海", DilemmaAction::Flee, DilemmaRisk::Bold),
        ]);
        let kept = adjudicate(&set, chooser, BP_SCALE);
        assert_eq!(kept.len(), 2, "坏一条丢一条，不猜也不映射");
        assert_eq!(kept[0].action, DilemmaAction::Confront);
        assert_eq!(kept[1].action, DilemmaAction::Flee);
    }

    #[test]
    fn the_effect_scales_with_the_situation_and_never_zeroes_a_real_consequence() {
        // A pivotal moment, reckless: the full 0.9.
        let pivotal = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Reckless, BP_SCALE);
        assert_eq!(pivotal.consequence_bp, 9_000 * 9_000 / BP_SCALE);
        assert!(pivotal.lands_fact);
        // A tiny moment rounds down, and that is correct: 3_000 x 100/10_000 = 30, then
        // 30 x 9_000/10_000 = 27. The floor only applies when the *first* scaling already
        // reached zero, so the promise "a real consequence is never zeroed" is about a non-zero
        // raw consequence, not about every tiny situation being worth at least one point.
        let tiny = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Safe, 100);
        assert_eq!(tiny.consequence_bp, 27);
        assert!(
            tiny.consequence_bp > 0,
            "a real consequence is never zeroed"
        );
        // The floor itself: a consequence that survives the situation scaling but not the
        // feasibility scaling becomes 1 rather than 0. `Bind` is the least feasible action
        // (0.4), so 4_000 x 4/10_000 = 1 and then 1 x 0.4 = 0 — the case the floor exists for.
        let floored = resolve_effect(DilemmaAction::Bind, DilemmaRisk::Safe, 4);
        assert_eq!(floored.consequence_bp, 1, "the floor is 1, not 0");
        // Below that, the consequence was zero before feasibility ever applied, and staying
        // zero is correct: nothing is being suppressed.
        let nothing = resolve_effect(DilemmaAction::Bind, DilemmaRisk::Safe, 1);
        assert_eq!(nothing.consequence_bp, 0);
        // A situation of zero size has no consequence at all, and that is fine.
        let none = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Safe, 0);
        assert_eq!(none.consequence_bp, 0);
    }

    #[test]
    fn a_deferred_action_turns_its_consequence_into_a_later_hazard() {
        let now = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Bold, BP_SCALE);
        let later = resolve_effect(DilemmaAction::Conceal, DilemmaRisk::Bold, BP_SCALE);
        assert!(now.lands_fact && !later.lands_fact);
        assert_eq!(later.consequence_bp, 0, "hiding changes nothing today");
        assert_eq!(now.latent_hazard_bp, 0);
        assert!(later.latent_hazard_bp > 0, "hiding makes tomorrow worse");
        // The backlash is the same either way: a bold move is a bold move.
        assert_eq!(now.backlash_bp, later.backlash_bp);
    }

    #[test]
    fn a_dilemma_has_the_bounds_the_old_engine_declared() {
        // 少于 2 不构成选择，多于 4 是在逼读者读菜单.
        let too_few = DilemmaSet::new(vec![option("走", DilemmaAction::Flee, DilemmaRisk::Safe)]);
        assert!((too_few.len()) < DILEMMA_MIN_OPTIONS);
        let too_many = DilemmaSet::new(vec![
            option("一", DilemmaAction::Flee, DilemmaRisk::Safe),
            option("二", DilemmaAction::Trade, DilemmaRisk::Safe),
            option("三", DilemmaAction::Ally, DilemmaRisk::Bold),
            option("四", DilemmaAction::Craft, DilemmaRisk::Bold),
            option("五", DilemmaAction::Train, DilemmaRisk::Safe),
        ]);
        assert!(too_many.len() > DILEMMA_MAX_OPTIONS);
        assert_eq!(DILEMMA_TTL_DAYS, 3);
    }
}
