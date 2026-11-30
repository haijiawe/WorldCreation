//! `world-gen::TechId` 与 `world-sim::TechNode` 是同一个类型，不是两个。
//!
//! 这是 workspace 中唯一一个可以同时依赖 `world-gen` 的 crate，
//! and `world-sim` (`docs/dependency-rules.json`, entry `app-api`), so it is the
//! only place where the two *names* can be compared in one test. The assertion
//! 被刻意写成类型注解，而不是值比较：两个具有
//! 相同变体和相同拼写的枚举仍然能通过一次值
//! comparison, and that is exactly the drift `jobs/JOB-0008` reported — the old
//! `TechNode::as_str` 曾是 `"Fire"`，而 `TechId::as_str` 是 `"fire"`，因此一次
//! 基于名称的转换会在全部八个梯级上失败。

#[test]
fn the_generator_and_the_simulator_name_the_same_type() {
    // 编译期同一性，双向验证。重新声明一个私有的 `TechId`
    // in `world-gen` (or a private `TechNode` in `world-sim`) breaks these two
    // 赋值，这正是重点：漂移变成构建错误。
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
    // 过去需要手工维护映射的往返：世界文件
    // 所说的就是模拟解析出的，不需要翻译表。
    let generated = serde_json::to_string(&world_gen::layers::civilization::TechId::SteamPower)
        .expect("a rung serialises");
    assert_eq!(generated, "\"steam_power\"");
    let simulated: world_sim::society::TechNode =
        serde_json::from_str(&generated).expect("the simulator reads the generator's spelling");
    assert_eq!(simulated, world_sim::society::TechNode::SteamPower);

    // 并且已退役的 PascalCase 拼写不是第二条进入路径。
    assert!(serde_json::from_str::<world_sim::society::TechNode>("\"SteamPower\"").is_err());
}
