//! `world-gen::TechId` and `world-sim::TechNode` are one type, not two.
//!
//! This is the only crate in the workspace that may depend on both `world-gen`
//! and `world-sim` (`docs/dependency-rules.json`, entry `app-api`), so it is the
//! only place where the two *names* can be compared in one test. The assertion
//! is deliberately a type annotation, not a value comparison: two enums with
//! identical variants and identical spellings would still pass a value
//! comparison, and that is exactly the drift `jobs/JOB-0008` reported — the old
//! `TechNode::as_str` was `"Fire"` where `TechId::as_str` was `"fire"`, so a
//! name-based conversion would have failed on all eight rungs.

#[test]
fn the_generator_and_the_simulator_name_the_same_type() {
    // Compile-time identity, both directions. Re-declaring a private `TechId`
    // in `world-gen` (or a private `TechNode` in `world-sim`) breaks these two
    // assignments, which is the point: drift becomes a build error.
    let from_generator: world_domain::tech::TechNode =
        world_gen::layers::civilization::TechId::Fire;
    let from_simulator: world_sim::society::TechNode = from_generator;
    let back: world_gen::layers::civilization::TechId = from_simulator;
    assert_eq!(back, world_gen::layers::civilization::TechId::Fire);
}

#[test]
fn both_names_spell_every_rung_the_same_way_and_number_it_the_same_way() {
    let generator = world_gen::layers::civilization::TechId::ALL;
    let simulator = world_sim::society::TechNode::ALL;
    assert_eq!(
        generator.len(),
        simulator.len(),
        "the two names must expose the same number of rungs"
    );
    for (position, (generated, simulated)) in generator.iter().zip(simulator).enumerate() {
        assert_eq!(
            generated, simulated,
            "position {position} is a different rung under each name"
        );
        assert_eq!(
            generated.as_str(),
            simulated.as_str(),
            "position {position} is spelled differently under each name"
        );
        assert_eq!(
            generated.code(),
            simulated.code(),
            "position {position} is numbered differently under each name"
        );
        assert_eq!(
            serde_json::to_string(generated).expect("a generator rung serialises"),
            serde_json::to_string(simulated).expect("a simulator rung serialises"),
            "position {position} has a different human-readable encoding"
        );
    }
}

#[test]
fn a_rung_written_by_the_generator_reads_back_in_the_simulator() {
    // The round trip that used to be a hand-maintained mapping: what the world
    // file says is what the simulation resolves, with no translation table.
    let generated = serde_json::to_string(&world_gen::layers::civilization::TechId::SteamPower)
        .expect("a rung serialises");
    assert_eq!(generated, "\"steam_power\"");
    let simulated: world_sim::society::TechNode =
        serde_json::from_str(&generated).expect("the simulator reads the generator's spelling");
    assert_eq!(simulated, world_sim::society::TechNode::SteamPower);

    // And the retired PascalCase spelling is not a second way in.
    assert!(serde_json::from_str::<world_sim::society::TechNode>("\"SteamPower\"").is_err());
}
