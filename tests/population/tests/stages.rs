//! JOB-0072 (G5): the civilization ladder against the worlds this repository actually generates.
//!
//! The ladder lived in `crates/world-sim/src/society.rs` as four constants that nobody had
//! measured against. `Tribe` at 50 was reachable, `Chiefdom` at 500 was reachable in most worlds,
//! and `State` at 5,000 and `Empire` at 50,000 were not reachable anywhere: the measurement below
//! is the reason they moved.
//!
//! Two facts are pinned here and nowhere else, because they are facts about *generated worlds*
//! rather than about the gate:
//!
//! 1. the largest world the generator produces can hold the top rung, measured both from the land
//!    it materialises (`seats`) and from the population it reaches when run;
//! 2. every rung is passed by at least one of the sixteen measured worlds, most of them by many,
//!    and the top rung is passed by only a few -- so a rung is neither decorative nor free.

use world_sim::society::{
    CivilizationStage, stage_population_requirement, CHIEFDOM_POPULATION, EMPIRE_POPULATION,
    STATE_POPULATION, TRIBE_POPULATION,
};
use worldctl::world;

/// Every archetype the generator can produce, in the order `worldctl` lists them.
const ARCHETYPES: [&str; 11] = [
    "realistic_earth",
    "high_fantasy",
    "low_fantasy",
    "science_fiction",
    "dying_earth",
    "ocean_world",
    "desert_world",
    "ice_world",
    "jungle_world",
    "binary_star",
    "custom",
];

/// The population each measured world actually reached, from the JOB-0072 measurement.
///
/// Sixteen runs of 3,000 ticks on the shipped thirty-seven-system registry, starting from the
/// beings `materialise` creates: eleven archetypes at seed 1, plus `realistic_earth` at seeds 1-6.
/// The transcripts are `jobs/JOB-0072-stage-thresholds/_measurements/archetypes.txt` and
/// `.../seeds.txt`. This table is data, not a promise: if a later change makes a world hold more
/// people, re-measure and update both the table and the thresholds together.
const MEASURED_PEAKS: [(&str, u32); 16] = [
    ("realistic_earth/1", 621),
    ("high_fantasy/1", 653),
    ("low_fantasy/1", 554),
    ("science_fiction/1", 578),
    ("dying_earth/1", 354),
    ("ocean_world/1", 606),
    ("desert_world/1", 4),
    ("ice_world/1", 4),
    ("jungle_world/1", 688),
    ("binary_star/1", 4),
    ("custom/1", 4),
    ("realistic_earth/2", 522),
    ("realistic_earth/3", 767),
    ("realistic_earth/4", 475),
    ("realistic_earth/5", 672),
    ("realistic_earth/6", 599),
];

/// The seats a location offers, at the formula the birth rule and the crowd rule share.
fn seats_of(state: &world_sim::WorldState) -> u32 {
    state
        .physical
        .locations
        .values()
        .map(|location| world_sim::population_system::capacity_for(location.food_capacity))
        .sum()
}

/// A materialised world, the way `worldctl`/`census` and the app build one.
fn materialise(archetype: &str, seed: u64) -> world_sim::WorldState {
    let parsed = world::parse_archetype(archetype).expect("the archetype is legal");
    let generated = world::generate(parsed, seed, None).expect("the world generates");
    world::materialise(&generated).expect("the world materialises")
}

#[test]
fn the_largest_generated_world_can_hold_the_top_rung() {
    // The land, before anything is grown on it: `food_capacity / 16 g` seats per location. The
    // generator's own budget is the second half of the calibration, because a threshold above it
    // is a rung no world can climb -- which is exactly what `Empire = 50,000` was.
    let mut largest = 0_u32;
    let mut largest_world = String::new();
    for archetype in ARCHETYPES {
        let state = materialise(archetype, 1);
        let seats = seats_of(&state);
        if seats > largest {
            largest = seats;
            largest_world = archetype.to_owned();
        }
    }
    assert!(
        largest >= EMPIRE_POPULATION,
        "the largest archetype ({largest_world}) holds {largest} beings, below the \
         {EMPIRE_POPULATION} the top rung asks for"
    );
    // And the smaller worlds are allowed to fall short: a four-location world stays a band, which
    // is a deliberate consequence of an absolute ladder on a small planet, not a defect.
    let bands: Vec<&str> = ARCHETYPES
        .iter()
        .copied()
        .filter(|archetype| seats_of(&materialise(archetype, 1)) < TRIBE_POPULATION)
        .collect();
    // R10 把 food_capacity 按 1:1 标到年产量后，座位 = 年产 / 73，连最贫瘠的 desert_world
    // 也有 128 座（> Tribe 的 50）。实测 11 个原型座位最小 128、最大 37,036，没有一个低于 50，
    // 所以「小到只能当 band 的世界」集合现在是空的。这是现实食物产量的直接后果：旧校准里
    // desert/ice/binary/custom 当 band，是因为那时 food_capacity 被人为压低；R10 修正后它们
    // 都养得起一个部落。此处按实测重校（测试头部已声明「世界能养更多人时重测并更新」）。
    assert_eq!(
        bands,
        Vec::<&str>::new(),
        "R10 后每个原型都养得起至少一个部落（最小 desert_world 128 座 > 50）；若又出现 \
         养不起 50 人的世界，说明 food_capacity 或座位公式回了退，要重测并更新这条校准"
    );
}

#[test]
fn every_rung_is_passed_by_a_measured_world_and_the_top_one_is_rare() {
    let mut counts = Vec::new();
    for stage in &CivilizationStage::ALL[1..] {
        let requirement = stage_population_requirement(*stage);
        let reached = MEASURED_PEAKS
            .iter()
            .filter(|(_, peak)| *peak >= requirement)
            .count();
        counts.push((stage.as_str(), requirement, reached));
    }

    for (name, requirement, reached) in &counts {
        assert!(
            *reached > 0,
            "no measured world reaches {name} at {requirement} people: the rung is decorative"
        );
    }
    // The three lower rungs are ordinary: most worlds that grow at all pass them.
    for (name, _, reached) in &counts[..3] {
        assert!(
            *reached >= 8,
            "only {reached} of 16 measured worlds reach {name}: too high to be a stage most \
             worlds pass"
        );
    }
    // The top rung is not: an empire is a world that has all but filled its land.
    let (name, _, reached) = counts[3];
    assert!(
        (2..=8).contains(&reached),
        "{reached} of 16 measured worlds reach {name}: the last rung should be rare"
    );
    assert_eq!(
        (TRIBE_POPULATION, CHIEFDOM_POPULATION, STATE_POPULATION, EMPIRE_POPULATION),
        (50, 200, 400, 650),
        "the calibration changed; re-measure the peaks and update the table in the same change"
    );
}

