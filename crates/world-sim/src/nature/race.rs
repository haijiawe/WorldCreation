//! Races and their movements: who migrates where, which species can produce a hybrid, and how
//! far a biosphere has climbed the civilization ladder.
//!
//! Every historical fact here is read back from the event log, never from a shadow copy. A
//! migration is a `nature.population.migration` event carrying its source region, its destination
//! region, how many beings moved and on which day; a hybrid is a `nature.species.hybrid` event
//! carrying both parents, the child species and the day. That is what makes the records
//! *traceable*: you can always answer "who moved, from where, to where, when" and "which two
//! species produced this one" by replaying the log, and no bookkeeping can drift out of sync with
//! the world because there is no bookkeeping.

use world_domain::{EntityId, Grams, Payload};

use crate::state::WorldState;

use super::ecology::{biomass_of, is_known_species, shares_habitat, species_name, trophic_of};
use super::{
    EVENT_KIND_HYBRID, EVENT_KIND_MIGRATION, FULL_SCALE_BP, PayloadReader, payload_entity,
    recent_events_of,
};

/// The chance two compatible species produce a hybrid, in basis points.
pub const HYBRID_PROBABILITY_BP: i32 = 6_000;

/// The fertility of a cross-race pairing, in basis points of a same-race pairing.
pub const CROSS_RACE_FERTILITY_BP: i32 = 8_000;

/// The aptitude bonus a hybrid carries over its parents, in basis points.
pub const HYBRID_APTITUDE_BONUS_BP: i32 = 500;

/// The biomass both parents need before a hybrid is possible.
pub const HYBRID_MIN_BIOMASS: Grams = Grams::new(300);

/// The highest civilization level.
pub const CIVILIZATION_LEVEL_MAX: u8 = 5;

/// The labels of the civilization levels, indexed by level.
pub const CIVILIZATION_LABELS: [&str; 6] = [
    "savage",
    "tribal",
    "civilized",
    "advanced",
    "golden",
    "transcendent",
];

/// The smallest number of beings a migration moves.
pub const MIGRATION_MIN_BEINGS: u32 = 10;

/// The largest number of beings a migration moves.
pub const MIGRATION_MAX_BEINGS: u32 = 100;

/// The pressure at which a population starts to migrate, in basis points.
pub const MIGRATION_PRESSURE_BP: i32 = 4_000;

/// The food per being at which a population is comfortable, in grams.
pub const SUFFICIENT_FOOD_PER_BEING: Grams = Grams::new(100);

/// A recorded migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MigrationRecord {
    /// The region the beings left.
    pub from: EntityId,
    /// The region they arrived in.
    pub to: EntityId,
    /// How many beings moved.
    pub count: u32,
    /// The absolute day the move happened.
    pub day: u64,
}

/// A recorded hybrid birth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HybridRecord {
    /// One parent species.
    pub parent_a: EntityId,
    /// The other parent species.
    pub parent_b: EntityId,
    /// The child species.
    pub child: EntityId,
    /// The absolute day the child appeared.
    pub day: u64,
}

/// The payload of a migration event.
#[must_use]
pub fn migration_payload(from: EntityId, to: EntityId, count: u32, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(44);
    payload.extend_from_slice(&from.raw().to_le_bytes());
    payload.extend_from_slice(&to.raw().to_le_bytes());
    payload.extend_from_slice(&count.to_le_bytes());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// The payload of a hybrid event.
#[must_use]
pub fn hybrid_payload(
    parent_a: EntityId,
    parent_b: EntityId,
    child: EntityId,
    day: u64,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(56);
    payload.extend_from_slice(&parent_a.raw().to_le_bytes());
    payload.extend_from_slice(&parent_b.raw().to_le_bytes());
    payload.extend_from_slice(&child.raw().to_le_bytes());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// Reads a migration payload back.
#[must_use]
pub fn read_migration_payload(payload: &Payload) -> Option<MigrationRecord> {
    let mut reader = PayloadReader::new(payload);
    let from = payload_entity(&mut reader)?;
    let to = payload_entity(&mut reader)?;
    let count = reader.u32()?;
    let day = reader.u64()?;
    Some(MigrationRecord {
        from,
        to,
        count,
        day,
    })
}

/// Reads a hybrid payload back.
#[must_use]
pub fn read_hybrid_payload(payload: &Payload) -> Option<HybridRecord> {
    let mut reader = PayloadReader::new(payload);
    let parent_a = payload_entity(&mut reader)?;
    let parent_b = payload_entity(&mut reader)?;
    let child = payload_entity(&mut reader)?;
    let day = reader.u64()?;
    Some(HybridRecord {
        parent_a,
        parent_b,
        child,
        day,
    })
}

/// Every recorded migration, oldest first.
#[must_use]
pub fn migration_records(state: &WorldState) -> Vec<MigrationRecord> {
    let mut records: Vec<MigrationRecord> = recent_events_of(state, EVENT_KIND_MIGRATION)
        .filter_map(|event| read_migration_payload(event.payload()))
        .collect();
    records.reverse();
    records
}

/// Every recorded hybrid, oldest first.
#[must_use]
pub fn hybrid_records(state: &WorldState) -> Vec<HybridRecord> {
    let mut records: Vec<HybridRecord> = recent_events_of(state, EVENT_KIND_HYBRID)
        .filter_map(|event| read_hybrid_payload(event.payload()))
        .collect();
    records.reverse();
    records
}

/// Every migration that arrived in a region.
#[must_use]
pub fn migrations_into(state: &WorldState, region: EntityId) -> Vec<MigrationRecord> {
    migration_records(state)
        .into_iter()
        .filter(|record| record.to == region)
        .collect()
}

/// Returns `true` when the two species are compatible enough to produce a hybrid.
///
/// Compatibility is deliberately narrow — different ids, both present, both carrying enough
/// biomass, sharing a habitat — because a hybrid that cannot be explained by the parents' state
/// would be an untraceable record.
#[must_use]
pub fn hybrid_possible(state: &WorldState, parent_a: EntityId, parent_b: EntityId) -> bool {
    if parent_a == parent_b {
        return false;
    }
    if !is_known_species(state, parent_a) || !is_known_species(state, parent_b) {
        return false;
    }
    if biomass_of(state, parent_a) < HYBRID_MIN_BIOMASS
        || biomass_of(state, parent_b) < HYBRID_MIN_BIOMASS
    {
        return false;
    }
    shares_habitat(state, parent_a, parent_b)
}

/// The chance a compatible pairing produces a hybrid, given the day's draw.
///
/// The draw is compared against [`HYBRID_PROBABILITY_BP`] scaled by the cross-race fertility, so a
/// pairing with low fertility needs a lower roll.
#[must_use]
pub fn hybrid_roll_bp(roll_bp: i32) -> bool {
    let threshold = HYBRID_PROBABILITY_BP
        .saturating_mul(CROSS_RACE_FERTILITY_BP)
        .saturating_div(FULL_SCALE_BP);
    roll_bp < threshold
}

/// The names of a hybrid's parents, for a readable event payload.
#[must_use]
pub fn hybrid_descendants(state: &WorldState, parent_a: EntityId, parent_b: EntityId) -> String {
    let left = species_name(state, parent_a).unwrap_or("unknown");
    let right = species_name(state, parent_b).unwrap_or("unknown");
    format!("{left}x{right}")
}

/// The pressure a population feels to leave, in basis points.
///
/// Pressure is zero while there is enough food per being and rises to the full scale as the food
/// runs out; a region with nobody in it feels nothing.
#[must_use]
pub fn migration_pressure_bp(food_stock: Grams, capacity: Grams, beings: usize) -> i32 {
    if beings == 0 || capacity <= Grams::ZERO {
        return 0;
    }
    let stock = food_stock.get().max(0);
    let per_being = stock.saturating_div(i64::try_from(beings).unwrap_or(i64::MAX));
    let sufficient = SUFFICIENT_FOOD_PER_BEING.get();
    if per_being >= sufficient {
        return 0;
    }
    let shortfall = sufficient.saturating_sub(per_being);
    let pressure = shortfall
        .saturating_mul(i64::from(FULL_SCALE_BP))
        .saturating_div(sufficient);
    i32::try_from(pressure)
        .unwrap_or(FULL_SCALE_BP)
        .clamp(0, FULL_SCALE_BP)
}

/// How many times better the destination has to look before a migration is worth it.
///
/// The pass used to move beings toward whatever neighbour offered the best food-per-resident,
/// without asking whether that offer beat what they already had. Two regions oscillating around
/// the pressure threshold then swapped the same people back and forth: the reference world
/// recorded 279 migrations in 600 ticks and 247 of them had a reverse within 60 ticks, with
/// nearly symmetric flows (23 out and 23 back on the same pair). Requiring the destination to be
/// twice as rich makes the flow one-way: after A sends a band to B, A's food-per-being rises and
/// B's falls, so B cannot turn around and send the same band home while the rule still holds.
pub const MIGRATION_MIN_GAIN: i64 = 2;

/// How many days a region has to wait before it may send people back the way they came.
///
/// Even with the gain test above, the reference world kept reversing itself: 184 migrations in
/// 600 ticks and 159 of them had a reverse within 60 ticks, because food stocks move between the
/// two events. This cooldown is the direct instrument — after a band arrives in B, B may not send
/// a band back into A for a few days. Four days is long enough to break the two-pass rhythm the
/// twelve-tick cadence creates, and short enough that a region that is genuinely dying can still
/// leave.
pub const MIGRATION_RETURN_COOLDOWN_DAYS: u64 = 4;

/// Whether `from` sent a band into `to` within the cooldown window ending at `day`.
///
/// `records` is the log's recent migrations (oldest first). Only moves between these two regions
/// in this direction count: a region may still send people to a third region, and may still
/// receive from `to`.
#[must_use]
pub fn moved_into_recently(
    records: &[MigrationRecord],
    from: EntityId,
    to: EntityId,
    day: u64,
    rules: &crate::rules::WorldRules,
) -> bool {
    records.iter().any(|record| {
        record.from == from
            && record.to == to
            && day.saturating_sub(record.day) <= rules.migration_return_cooldown_days
    })
}

/// Whether moving to `dest` is worth it, given what the movers have where they are.
///
/// Compares food per being on both sides, cross-multiplied to stay in integers. A region with
/// nobody in it is infinitely rich per being and always worth moving to; a source with nobody in
/// it never migrates (the caller does not ask). Zero food on both sides is a tie, not a gain.
#[must_use]
pub fn worth_migrating(
    source_stock: Grams,
    source_beings: usize,
    dest_stock: Grams,
    dest_beings: usize,
    rules: &crate::rules::WorldRules,
) -> bool {
    if source_beings == 0 {
        return false;
    }
    if dest_beings == 0 {
        return dest_stock > Grams::ZERO;
    }
    let source = i128::from(source_stock.get().max(0));
    let dest = i128::from(dest_stock.get().max(0));
    if dest <= 0 {
        return false;
    }
    // dest / dest_beings >= K * source / source_beings
    dest * i128::try_from(source_beings).unwrap_or(i128::MAX)
        >= i128::from(rules.migration_min_gain)
            * source
            * i128::try_from(dest_beings).unwrap_or(i128::MAX)
}

/// Returns `true` when the pressure is high enough to justify a migration.
#[must_use]
pub fn should_migrate(pressure_bp: i32, rules: &crate::rules::WorldRules) -> bool {
    pressure_bp >= rules.migration_pressure_bp.get()
}

/// How many beings a migration of this population moves.
///
/// The size scales with the pressure but never leaves the documented band, so a migration is
/// always a visible demographic event rather than a rounding error.
#[must_use]
pub fn migration_size(beings: usize, pressure_bp: i32, rules: &crate::rules::WorldRules) -> u32 {
    if beings == 0 {
        return 0;
    }
    let population = u32::try_from(beings).unwrap_or(u32::MAX);
    let scale_bp = pressure_bp.clamp(0, FULL_SCALE_BP);
    let share = u64::from(population)
        .saturating_mul(u64::try_from(scale_bp).unwrap_or(0))
        .saturating_div(10_000);
    let size = u32::try_from(share).unwrap_or(u32::MAX);
    // 内容包把上下限配反了会让 clamp 直接 panic，所以先把区间理正：以上限为准，
    // 下限被抬到不超过上限。校验层也会拒这种包，这里只是最后一道防线。
    let high = rules.migration_max_beings;
    let low = rules.migration_min_beings.min(high);
    size.clamp(low, high).min(population)
}

/// The civilization level of a biosphere, from its total biomass.
#[must_use]
pub fn civilization_level(total_biomass: Grams) -> u8 {
    let grams = total_biomass.get().max(0);
    match grams {
        0..=999 => 0,
        1_000..=2_999 => 1,
        3_000..=5_999 => 2,
        6_000..=9_999 => 3,
        10_000..=14_999 => 4,
        _ => CIVILIZATION_LEVEL_MAX,
    }
}

/// The label of a civilization level.
#[must_use]
pub fn civilization_label(level: u8) -> &'static str {
    let index = usize::from(level.min(CIVILIZATION_LEVEL_MAX));
    CIVILIZATION_LABELS[index]
}

/// The trophic code a hybrid inherits from its parents.
///
/// A hybrid of two producers is a producer; anything involving a consumer is a consumer. This
/// keeps the food web closed: a hybrid can never invent a trophic level that was not present.
#[must_use]
pub fn hybrid_trophic_code(parent_a: EntityId, parent_b: EntityId, state: &WorldState) -> u8 {
    let a = trophic_of(state, parent_a).unwrap_or(0);
    let b = trophic_of(state, parent_b).unwrap_or(0);
    a.max(b)
}

/// Events that look like a hybrid record but cannot be decoded are skipped, never guessed at.
///
/// This is a tiny helper for the integration test that plants a malformed payload and expects the
/// fold to stay quiet rather than panic.
#[must_use]
pub fn decodable_hybrids(state: &WorldState) -> usize {
    recent_events_of(state, EVENT_KIND_HYBRID)
        .filter(|event| read_hybrid_payload(event.payload()).is_some())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::nature::ecology::TROPHIC_CARNIVORE;
    use crate::rules::WorldRules;
    use crate::state::{Region, SpeciesRecord, WorldState};
    use world_domain::{BasisPoints, EntityKind, KindId, Tick};

    /// 测试一律用默认规则，除非某条测试专门要改规则。
    fn rules() -> WorldRules {
        WorldRules::default()
    }

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 5;
        for counter in 1..=2u128 {
            let region = id(EntityKind::Region, counter);
            state.physical.regions.insert(
                region,
                Region {
                    id: region,
                    name: format!("region-{counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(500),
                    x: 0,
                    y: 0,
                },
            );
        }
        for (counter, name, trophic) in [(1u128, "grain", 0u8), (2, "grazer", 1), (3, "wolf", 2)] {
            let species = id(EntityKind::CreatureSpecies, counter);
            state.ecology.species.push(SpeciesRecord {
                id: species,
                name: name.to_string(),
                trophic_code: trophic,
            });
        }
        state.ecology.species_count = 3;
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 1), Grams::new(2_000));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 2), Grams::new(800));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 3), Grams::new(400));
        state
    }

    fn push(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let draft = EventDraft::new(
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_life_system::SYSTEM_ID),
            subject,
        )
        .with_payload(Payload::new(payload));
        append(state, Tick::new(0), &draft).expect("append");
    }

    #[test]
    fn migration_payload_round_trips_and_is_traceable() {
        let mut state = world();
        let from = id(EntityKind::Region, 1);
        let to = id(EntityKind::Region, 2);
        push(
            &mut state,
            EVENT_KIND_MIGRATION,
            from,
            migration_payload(from, to, 25, 12),
        );
        let records = migration_records(&state);
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].from, from,
            "the source must survive the round trip"
        );
        assert_eq!(
            records[0].to, to,
            "the destination must survive the round trip"
        );
        assert_eq!(records[0].count, 25);
        assert_eq!(records[0].day, 12);
        assert_eq!(migrations_into(&state, to).len(), 1);
        assert!(migrations_into(&state, from).is_empty());
    }

    #[test]
    fn hybrid_payload_round_trips_and_names_both_parents() {
        let mut state = world();
        let parent_a = id(EntityKind::CreatureSpecies, 1);
        let parent_b = id(EntityKind::CreatureSpecies, 2);
        let child = id(EntityKind::CreatureSpecies, 4);
        push(
            &mut state,
            EVENT_KIND_HYBRID,
            parent_a,
            hybrid_payload(parent_a, parent_b, child, 30),
        );
        let records = hybrid_records(&state);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].parent_a, parent_a);
        assert_eq!(records[0].parent_b, parent_b);
        assert_eq!(records[0].child, child);
        assert_eq!(records[0].day, 30);
        assert_eq!(
            hybrid_descendants(&state, parent_a, parent_b),
            "grainxgrazer"
        );
        assert_eq!(decodable_hybrids(&state), 1);
    }

    #[test]
    fn malformed_payloads_are_skipped_not_guessed() {
        let mut state = world();
        let parent_a = id(EntityKind::CreatureSpecies, 1);
        push(&mut state, EVENT_KIND_HYBRID, parent_a, vec![1, 2, 3]);
        assert!(hybrid_records(&state).is_empty());
        assert_eq!(decodable_hybrids(&state), 0);
    }

    #[test]
    fn hybrids_need_two_distinct_well_fed_species_in_one_habitat() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let wolf = id(EntityKind::CreatureSpecies, 3);
        // Habitat is `counter % region_count` over two regions, so grain (1) and wolf (3) land in
        // the same region while grazer (2) sits alone in the other one. That makes this fixture
        // the habitat gate itself, not an accident of the biomass numbers.
        assert!(
            hybrid_possible(&state, grain, wolf),
            "same habitat, both fed: compatible"
        );
        assert!(
            !hybrid_possible(&state, grain, grazer),
            "different habitats cannot produce a traceable hybrid"
        );
        assert!(
            !hybrid_possible(&state, grain, grain),
            "a species cannot hybridize with itself"
        );

        let mut thin = world();
        thin.ecology.biomass.insert(wolf, Grams::new(10));
        assert!(
            !hybrid_possible(&thin, grain, wolf),
            "a starving species cannot breed"
        );

        let mut absent = world();
        absent.ecology.species.retain(|record| record.id != wolf);
        assert!(
            !hybrid_possible(&absent, grain, wolf),
            "an absent species cannot breed"
        );
    }

    #[test]
    fn hybrid_roll_needs_a_low_enough_draw() {
        let threshold = HYBRID_PROBABILITY_BP * CROSS_RACE_FERTILITY_BP / FULL_SCALE_BP;
        assert!(hybrid_roll_bp(threshold - 1));
        assert!(!hybrid_roll_bp(threshold));
        assert!(!hybrid_roll_bp(FULL_SCALE_BP));
        assert!(hybrid_roll_bp(0));
    }

    #[test]
    fn pressure_rises_as_food_runs_out() {
        let capacity = Grams::new(1_000);
        assert_eq!(migration_pressure_bp(Grams::new(1_000), capacity, 5), 0);
        assert_eq!(
            migration_pressure_bp(Grams::new(0), capacity, 0),
            0,
            "nobody feels pressure"
        );
        assert_eq!(migration_pressure_bp(Grams::new(0), Grams::ZERO, 5), 0);
        let starving = migration_pressure_bp(Grams::new(0), capacity, 10);
        // 900 grams for 10 beings is 90 each, just under the 100 gram sufficiency line.
        let hungry = migration_pressure_bp(Grams::new(900), capacity, 10);
        assert_eq!(starving, FULL_SCALE_BP);
        assert!(
            hungry > 0 && hungry < starving,
            "half the food, less pressure"
        );
        assert!(should_migrate(starving, &rules()));
        assert!(!should_migrate(hungry, &rules()));
        assert!(!should_migrate(MIGRATION_PRESSURE_BP - 1, &rules()));
        assert!(should_migrate(MIGRATION_PRESSURE_BP, &rules()));
    }

    #[test]
    fn migration_size_stays_inside_the_documented_band() {
        let rules = rules();
        assert_eq!(migration_size(0, FULL_SCALE_BP, &rules), 0);
        assert_eq!(
            migration_size(5, FULL_SCALE_BP, &rules),
            5,
            "never more than the population"
        );
        assert_eq!(
            migration_size(10, FULL_SCALE_BP, &rules),
            MIGRATION_MIN_BEINGS
        );
        let big = migration_size(10_000, FULL_SCALE_BP, &rules);
        assert_eq!(big, MIGRATION_MAX_BEINGS);
        assert!(migration_size(1_000, 5_000, &rules) >= MIGRATION_MIN_BEINGS);
        assert!(migration_size(1_000, 5_000, &rules) <= MIGRATION_MAX_BEINGS);
        // More pressure never moves fewer beings.
        assert!(
            migration_size(1_000, FULL_SCALE_BP, &rules)
                >= migration_size(1_000, MIGRATION_PRESSURE_BP, &rules)
        );
    }

    #[test]
    fn a_move_has_to_buy_something() {
        // Twice as rich per head is worth walking to; a hair richer is not.
        assert!(worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(2_000),
            10,
            &rules()
        ));
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(1_500),
            10,
            &rules()
        ));
        // Equal food and equal people is a tie, not a gain.
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(1_000),
            10,
            &rules()
        ));
        // An empty region is infinitely rich per head: always worth it if it has food.
        assert!(worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(1),
            0,
            &rules()
        ));
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::ZERO,
            0,
            &rules()
        ));
        // Nobody here means nobody to move.
        assert!(!worth_migrating(
            Grams::ZERO,
            0,
            Grams::new(1_000),
            10,
            &rules()
        ));
        // A neighbour with no food is not a destination even when it is empty of people.
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::ZERO,
            10,
            &rules()
        ));
        // The test is per head, not absolute: 1,200 grams for 10 beats 1,000 for 20.
        assert!(worth_migrating(
            Grams::new(1_000),
            20,
            Grams::new(1_200),
            10,
            &rules()
        ));
        // ... and 900 for 10 does not, even though 900 is a big pile: 90 per head is not twice 50.
        assert!(!worth_migrating(
            Grams::new(1_000),
            20,
            Grams::new(900),
            10,
            &rules()
        ));
    }

    #[test]
    fn a_region_cannot_send_people_back_the_way_they_came() {
        let here = id(EntityKind::Region, 1);
        let there = id(EntityKind::Region, 2);
        let records = vec![MigrationRecord {
            from: there,
            to: here,
            count: 10,
            day: 40,
        }];
        let rules = rules();
        assert!(
            moved_into_recently(&records, there, here, 40, &rules),
            "the same day counts"
        );
        assert!(
            moved_into_recently(
                &records,
                there,
                here,
                40 + MIGRATION_RETURN_COOLDOWN_DAYS,
                &rules
            ),
            "the last day of the window still counts"
        );
        assert!(
            !moved_into_recently(
                &records,
                there,
                here,
                40 + MIGRATION_RETURN_COOLDOWN_DAYS + 1,
                &rules
            ),
            "after the window the road is open again"
        );
        assert!(
            !moved_into_recently(&records, here, there, 41, &rules),
            "the rule is directional: the region that received may still send elsewhere"
        );
        assert!(
            moved_into_recently(&records, there, here, 39, &rules),
            "a clock that runs backwards is saturated, not a panic"
        );
    }

    #[test]
    fn migration_rules_decide_who_leaves_how_far_and_how_many() {
        // 门槛由规则给：默认四成压力才走，调低到三成之后同样的压力就该走人。
        let mut rules = WorldRules::default();
        assert!(!should_migrate(3_999, &rules), "默认四成才走");
        rules.migration_pressure_bp = BasisPoints::new(3_000);
        assert!(should_migrate(3_999, &rules), "门槛调低，三成九就够");
        rules.migration_pressure_bp = BasisPoints::new(10_000);
        assert!(!should_migrate(9_999, &rules), "门槛拉满，谁都不走");

        // 规模上下限也由规则给。
        let rules = WorldRules {
            migration_min_beings: 50,
            migration_max_beings: 60,
            ..WorldRules::default()
        };
        assert_eq!(migration_size(10_000, FULL_SCALE_BP, &rules), 60);
        assert_eq!(migration_size(1_000, 100, &rules), 50);

        // 收益门槛由规则给：默认要两倍，调成 1.5 倍之后 1.5 倍的富裕就算值得走。
        let source = (Grams::new(1_000), 10);
        let dest = (Grams::new(1_500), 10);
        let mut rules = WorldRules::default();
        assert!(
            !worth_migrating(source.0, source.1, dest.0, dest.1, &rules),
            "默认要两倍才走"
        );
        rules.migration_min_gain = 1;
        assert!(
            worth_migrating(source.0, source.1, dest.0, dest.1, &rules),
            "把倍数调到 1 之后，一样富就算值得"
        );

        // 返回冷却也由规则给。
        let here = id(EntityKind::Region, 1);
        let there = id(EntityKind::Region, 2);
        let records = vec![MigrationRecord {
            from: there,
            to: here,
            count: 10,
            day: 40,
        }];
        let mut rules = WorldRules::default();
        assert!(!moved_into_recently(&records, there, here, 45, &rules));
        rules.migration_return_cooldown_days = 8;
        assert!(moved_into_recently(&records, there, here, 45, &rules));
    }

    #[test]
    fn civilization_climbs_with_biomass_and_never_leaves_its_range() {
        assert_eq!(civilization_level(Grams::new(0)), 0);
        assert_eq!(civilization_level(Grams::new(999)), 0);
        assert_eq!(civilization_level(Grams::new(1_000)), 1);
        assert_eq!(civilization_level(Grams::new(3_000)), 2);
        assert_eq!(civilization_level(Grams::new(6_000)), 3);
        assert_eq!(civilization_level(Grams::new(10_000)), 4);
        assert_eq!(
            civilization_level(Grams::new(15_000)),
            CIVILIZATION_LEVEL_MAX
        );
        assert_eq!(
            civilization_level(Grams::new(i64::MAX)),
            CIVILIZATION_LEVEL_MAX
        );
        for grams in 0..40_000i64 {
            let level = civilization_level(Grams::new(grams));
            assert!(level <= CIVILIZATION_LEVEL_MAX);
            assert!(!civilization_label(level).is_empty());
        }
        assert_eq!(civilization_label(0), "savage");
        assert_eq!(
            civilization_label(CIVILIZATION_LEVEL_MAX + 9),
            "transcendent"
        );
    }

    #[test]
    fn a_hybrid_inherits_the_higher_trophic_code() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let wolf = id(EntityKind::CreatureSpecies, 3);
        assert_eq!(hybrid_trophic_code(grain, grazer, &state), 1);
        assert_eq!(hybrid_trophic_code(grazer, wolf, &state), TROPHIC_CARNIVORE);
        assert_eq!(hybrid_trophic_code(grain, grain, &state), 0);
    }

    #[test]
    fn records_are_oldest_first() {
        let mut state = world();
        let from = id(EntityKind::Region, 1);
        let to = id(EntityKind::Region, 2);
        push(
            &mut state,
            EVENT_KIND_MIGRATION,
            from,
            migration_payload(from, to, 10, 1),
        );
        push(
            &mut state,
            EVENT_KIND_MIGRATION,
            from,
            migration_payload(from, to, 20, 2),
        );
        let records = migration_records(&state);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].day, 1, "oldest first");
        assert_eq!(records[1].day, 2);
    }
}
