//! The census registry, measured rather than asserted by hand.
//!
//! Every population number this repository quotes — JOB-0008's 691/18/327, JOB-0014's
//! 706 → 759, JOB-0023's 859/6/147 — comes from `worldctl::census::run`. Before G4 that call
//! selected [`Layers::CensusOnly`]: the core systems that always run plus, by switch, `MovementSystem` and
//! `TradeSystem`, with neither the natural layer (18, 19) nor the law/information layer (20, 21)
//! registered. G4 found that this left the natural layer asleep in every number the project
//! quoted as if it were the game, so the default is now [`Layers::WithNature`] and `--nature off`
//! selects the old registry.
//!
//! The registry is also no longer a list of its own: `registry_with_layers` starts from
//! `world_sim::systems::default_registry_where` — the batch that ships — and subtracts
//! `worldctl::census::ABSENT_SYSTEM_IDS` plus whatever the switches turn off, so a system added
//! to `world-sim` cannot stay out of the census by silence. `worldctl`'s own unit tests fail if
//! the shipped batch grows an id nobody classified.
//!
//! What this file still checks is the part the population numbers rest on:
//!
//! 1. **By name.** [`Layers::CensusOnly`] — the pre-G4 measurement registry, still reachable as
//!    `--nature off` — is exactly the expected set for each switch combination the baseline
//!    uses, and 18/19/20/21 are absent from all of them.
//! 2. **By measurement.** The same parameters through [`Layers::WithNatureAndLaw`] produce a
//!    different world. If adding the layers changed nothing, the "the layers were not running"
//!    claim would be unobservable and therefore untestable.
//! 3. **By default.** A run that names no layers — what the population gate and the `census`
//!    binary both do — carries the natural layer, because G4's complaint was the default.

use worldctl::census::{registry_with_layers, run_with_layers, Layers, Parameters, Spawn};

/// The ids of the core systems that always run, in the order `registry_with_layers` pushes them.
///
/// Note what is *not* in the core list: id 3 is `MovementSystem` and id 17 is `TradeSystem`, the
/// two the switches add. That is why the core list skips 3 — the census registry is the
/// systems that always run, plus movement and trade when the arm asks for them. The
/// material-layer systems (38 land, 39 construction, 43 extraction) joined the core list in
/// JOB-0096: they ship with the world, so a census that skipped them would measure a world
/// nobody plays. JOB-0097 added 44 (occupation) for the same reason: without it nobody has a
/// trade, and every committed number would describe a world with no division of labour. JOB-0101
/// added 46 (aging) for the same reason: without it nobody has an age, children work and the dead
/// never leave, so the committed numbers would describe a different population model. JOB-0102
/// added 47 (farming) for the same reason: without it the arable land stays empty, so the grain
/// ledger in every committed number comes from the wild alone. JOB-0103 也加了 48 (husbandry)：
/// 少了它，奶、毛、蛋、肉、皮在每一份提交的基线里永远是零，牧场也就没有用处。
/// R4 加了 51 (hydrology)：它是出货系统，写 `WorldState.hydro`，census 若把它排掉就是在测一个/// 没有水的世界；而这一版没有任何系统读那段水，所以六组读数一位未动（见 baseline.json 的 reason）。
/// R27 加了 53 (family)：它是出货系统，负责婚姻、监护与配偶死亡后的婚姻收口。census 的夹具
/// 没有出生台账，婚姻因此建不起来，但它每个日界都会写 `SetLastRun`，六条 state_hash 因它换新。
/// R51 加了 54 (polity)：它是出货系统，每个世界日重算合法性并派生 `tax_compliance_bp`；
/// 少了它，抽税永远按初始的 75% 遵从率收，六组读数描述的就不是一个人口与财政互相咬合的世界。
/// R52 加了 55 (opinion)：它每个世界日写各区域的舆论三刻度，信任再回头修合法性；
/// 少了它，六组读数描述的是一个永远中性信任、也永远不会压低合法性的世界。
/// R78 加了 56 (soil)：它每个世界日写 `SetLastRun`，并在世界年日界记表土损失；
/// 六组只跑 41 个世界日，所以只贡献 `SetLastRun` 与 schema 39 的哈希位移。
const CORE: [u16; 30] = [
    1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 38, 39, 43, 44, 45, 46, 47, 48, 49, 50, 51,
    53, 54, 55, 56,
];

/// The id of `MovementSystem`, the switch that JOB-0023 rewrote.
const MOVEMENT: u16 = 3;

/// The id of `TradeSystem`, the slice JOB-0014 added.
const TRADE: u16 = 17;

/// The ids the pre-G4 measurement registry must never contain, with the job that would otherwise
/// be blamed. They are absent from [`Layers::CensusOnly`]; the natural pair is present in the
/// default, which is the whole point of G4.
const LAYER_IDS: [(u16, &str); 4] = [
    (18, "nature_world_system (JOB-0018)"),
    (19, "nature_life_system (JOB-0018)"),
    (20, "law_system (JOB-0026)"),
    (21, "information_system (JOB-0026)"),
];

/// The ids of a registry, sorted.
fn ids(layers: Layers, trade: bool, movement: bool) -> Vec<u16> {
    let registry = registry_with_layers(trade, movement, layers)
        .unwrap_or_else(|error| panic!("the census registry could not be built: {error}"));
    let mut ids: Vec<u16> = registry
        .systems()
        .map(|system| system.meta().id.get())
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn the_census_registry_never_contains_a_layer_system() {
    for trade in [false, true] {
        for movement in [false, true] {
            let present = ids(Layers::CensusOnly, trade, movement);
            let mut expected = CORE.to_vec();
            if movement {
                expected.push(MOVEMENT);
            }
            if trade {
                expected.push(TRADE);
            }
            expected.sort_unstable();
            assert_eq!(
                present, expected,
                "census registry (trade={trade}, movement={movement}) is not the core list \
                 systems plus the two switches; if this changed, every committed population \
                 number was measured in a different world and the baseline must be re-derived"
            );
            for (id, name) in LAYER_IDS {
                assert!(
                    !present.contains(&id),
                    "census (trade={trade}, movement={movement}) now runs {name} (id {id}); the \
                     committed numbers were measured without it, so either remove it from the \
                     census registry or re-derive the baseline and say so"
                );
            }
        }
    }
}

#[test]
fn the_layered_registry_adds_exactly_the_layer_systems() {
    let narrow = ids(Layers::CensusOnly, true, true);
    let wide = ids(Layers::WithNatureAndLaw, true, true);
    for (id, name) in LAYER_IDS {
        assert!(
            wide.contains(&id),
            "the layered registry is missing {name} (id {id}), so the second half of this file \
             would be comparing a registry with itself"
        );
        assert!(
            !narrow.contains(&id),
            "the census registry gained {name} (id {id})"
        );
    }
    assert_eq!(
        wide.len(),
        narrow.len() + LAYER_IDS.len(),
        "the layered registry adds exactly the four layer systems and nothing else"
    );
}

#[test]
fn the_default_run_registers_the_natural_layer() {
    // G4's complaint was the *default*: `worldctl::census::run` — what this crate's baseline
    // measurements call, and what the `census` binary does when no flag is given — must register
    // the natural layer, or the numbers it prints describe a world the game never runs.
    assert!(
        Layers::default().includes_nature(),
        "the default census registry dropped the natural layer again; --nature off exists for \
         the comparison, it must not be the default"
    );
    let default = ids(Layers::default(), true, true);
    let narrow = ids(Layers::CensusOnly, true, true);
    for id in [18, 19] {
        assert!(
            default.contains(&id),
            "the default census registry is missing system {id}"
        );
        assert!(
            !narrow.contains(&id),
            "--nature off must stay the pre-G4 registry, so it cannot carry system {id}"
        );
    }
    assert_eq!(
        default.len(),
        narrow.len() + 2,
        "the default differs from --nature off by exactly the two nature systems"
    );
}

#[test]
fn adding_the_layers_changes_the_world() {
    // Cheap on purpose: 400 beings over 200 ticks is enough to show two different worlds and
    // short enough that this file stays seconds, not minutes.
    let parameters = Parameters {
        seed: 1,
        beings: 400,
        ticks: 200,
        trade: true,
        movement: true,
        forage: true,
        spawn: Spawn::Even,
        archetype: "realistic_earth".to_owned(),
    };
    let census = run_with_layers(&parameters, Layers::CensusOnly)
        .unwrap_or_else(|error| panic!("census-only run failed: {error}"));
    let layered = run_with_layers(&parameters, Layers::WithNatureAndLaw)
        .unwrap_or_else(|error| panic!("layered run failed: {error}"));

    println!(
        "census-only: alive={} births={} deaths={} hash={}",
        census.alive, census.births, census.deaths, census.state_hash
    );
    println!(
        "with-nature-and-law: alive={} births={} deaths={} hash={}",
        layered.alive, layered.births, layered.deaths, layered.state_hash
    );

    assert_ne!(
        census.state_hash, layered.state_hash,
        "adding the natural and law layers left the world bit-identical; either the layers are \
         not running at all, or they are running and provably do nothing — both mean the census \
         numbers cannot be attributed to their absence"
    );
    assert!(
        census != layered,
        "the two registries produced the same counts even though the hashes differ"
    );
}
