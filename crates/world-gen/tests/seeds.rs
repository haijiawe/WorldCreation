//! CAP-014: seed derivation across three levels (universe → star → planet).
//!
//! 这里要紧的性质，正是当年写旧 `seeds.ts` 想要
//! defend (see its header, `<legacy-repo>\packages\fate-core\src\world\universe\seeds.ts:5-22`):
//!
//! * never `parent + index` — that aliases streams between far-apart indices;
//! * derivation must not depend on generation order or process state, so a
//!   半探索的星系可以续跑并并行生成；
//! * growing the requested `count` must not move the seeds already handed out.
//!
//! Every level is a pure function of `(parent, index)`, which gives all three
//! 性质——下面的测试钉住它们，而不是信任它。

mod common;

use world_gen::config::WorldSeed;
use world_gen::seeds;

fn world(raw: u64) -> WorldSeed {
    WorldSeed::new(raw).expect("non-zero")
}

#[test]
fn universe_seeds_are_pinned_for_the_root_world_seed_one() {
    // Derived from `RngKey::from_parts(world_seed, SYSTEM_WORLD_SEEDS, seed_entity(0, i), 0,
    // Purpose::Fate, 0).u64()`. Pinned so a change to the derivation is a visible failure,
    // 而不是一次静默的全局重洗。
    let root = world(1);
    let expected = [
        15_815_476_449_933_230_765,
        6_860_404_367_372_084_155,
        3_612_270_346_354_902_795,
    ];
    for (index, want) in expected.iter().enumerate() {
        let got = seeds::derive_universe_seed(root, index as u64);
        assert_eq!(got.get(), *want, "universe seed {index}");
    }
    assert_eq!(
        seeds::derive_universe_seeds(root, 3),
        expected.iter().copied().map(world).collect::<Vec<_>>()
    );
}

#[test]
fn star_and_planet_seeds_are_pinned_and_chained() {
    let root = world(1);
    let universe = seeds::derive_universe_seed(root, 0);
    assert_eq!(universe.get(), 15_815_476_449_933_230_765);

    let stars = [
        5_556_468_046_649_765_939,
        2_944_010_911_004_688_873,
        6_382_242_237_090_806_475,
    ];
    for (index, want) in stars.iter().enumerate() {
        assert_eq!(
            seeds::derive_star_seed(universe, index as u64).get(),
            *want,
            "star seed {index}"
        );
    }

    let star = seeds::derive_star_seed(universe, 0);
    assert_eq!(star.get(), 5_556_468_046_649_765_939);
    let planets = [
        1_239_409_233_311_688_977,
        4_031_086_461_638_983_906,
        11_259_943_668_172_612_437,
    ];
    for (index, want) in planets.iter().enumerate() {
        assert_eq!(
            seeds::derive_planet_seed(star, index as u64).get(),
            *want,
            "planet seed {index}"
        );
    }

    // 快捷形式与显式链一致。
    assert_eq!(
        seeds::derive_planet_seed_at(universe, 0, 0),
        star_planet_0()
    );
    assert_eq!(
        seeds::derive_planet_seed_from_world(root, 0, 0, 0),
        star_planet_0()
    );

    fn star_planet_0() -> WorldSeed {
        world(1_239_409_233_311_688_977)
    }
}

#[test]
fn growing_the_count_keeps_the_prefix() {
    // The property CAP-014 calls "count 变化时前缀不变": asking for fewer seeds must not
    // 给出不同的种子。
    let root = world(7);

    let five = seeds::derive_universe_seeds(root, 5);
    let fifty = seeds::derive_universe_seeds(root, 50);
    assert_eq!(five.as_slice(), &fifty[..5]);
    assert_eq!(seeds::derive_universe_seeds(root, 0), Vec::new());

    let empty = seeds::derive_universe_seeds(root, 0);
    let one = seeds::derive_universe_seeds(root, 1);
    assert_eq!(empty.len(), 0);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0], fifty[0]);

    // 更低层级同理，它们取的是另一个父级。
    let universe = seeds::derive_universe_seed(root, 0);
    let stars_three = seeds::derive_star_seeds(universe, 3);
    let stars_nine = seeds::derive_star_seeds(universe, 9);
    assert_eq!(stars_three.as_slice(), &stars_nine[..3]);

    let star = stars_three[0];
    let planets_four = seeds::derive_planet_seeds(star, 4);
    let planets_twelve = seeds::derive_planet_seeds(star, 12);
    assert_eq!(planets_four.as_slice(), &planets_twelve[..4]);

    // 而批量恰好是按元素施加的按索引函数。
    for (index, seed) in planets_twelve.iter().enumerate() {
        assert_eq!(*seed, seeds::derive_planet_seed(star, index as u64));
    }
}

#[test]
fn derivation_is_order_independent() {
    // 倒着算、顺着算或从中间算都必须一致：推导之间
    // 不携带任何状态。
    let root = world(99);
    let forward = seeds::derive_universe_seeds(root, 64);
    let mut backward = vec![WorldSeed::new(u64::MAX).expect("non-zero"); 64];
    for index in (0..64).rev() {
        backward[index] = seeds::derive_universe_seed(root, index as u64);
    }
    assert_eq!(forward, backward);

    // 交错两个父级不会污染任一序列。
    let other = world(100);
    let mut interleaved = Vec::with_capacity(8);
    for index in 0..4u64 {
        interleaved.push(seeds::derive_universe_seed(root, index));
        interleaved.push(seeds::derive_universe_seed(other, index));
    }
    for index in 0..4u64 {
        assert_eq!(interleaved[index as usize * 2], forward[index as usize]);
        assert_eq!(
            interleaved[index as usize * 2 + 1],
            seeds::derive_universe_seed(other, index)
        );
    }
}

#[test]
fn a_thousand_children_are_distinct_and_never_zero() {
    // 这里若碰撞，会静默共享整条 generation 流。
    let root = world(1);
    let children = seeds::derive_universe_seeds(root, 1_000);
    assert_eq!(children.len(), 1_000);

    let mut seen = std::collections::BTreeSet::new();
    for seed in &children {
        assert_ne!(seed.get(), 0, "WorldSeed rejects zero");
        assert!(seen.insert(seed.get()), "duplicate universe seed {seed}");
    }
    assert_eq!(seen.len(), 1_000);

    // 在更低层级也一样：100 颗恒星 × 100 颗行星不得碰撞。
    let universe = seeds::derive_universe_seed(root, 0);
    let mut planets = std::collections::BTreeSet::new();
    for star_index in 0..100u64 {
        let star = seeds::derive_star_seed(universe, star_index);
        for planet_index in 0..100u64 {
            let seed = seeds::derive_planet_seed(star, planet_index);
            assert_ne!(seed.get(), 0);
            assert!(
                planets.insert(seed.get()),
                "planet seed collision at ({star_index}, {planet_index})"
            );
        }
    }
    assert_eq!(planets.len(), 10_000);
}

#[test]
fn different_parents_give_different_children() {
    let children_of = |raw: u64| seeds::derive_universe_seeds(world(raw), 32);
    let a = children_of(1);
    let b = children_of(2);
    assert_ne!(a, b);

    // 不只是第一个元素不同：两个集合是不相交的。
    let a_set: std::collections::BTreeSet<u64> = a.iter().map(|seed| seed.get()).collect();
    for seed in &b {
        assert!(!a_set.contains(&seed.get()), "shared child {seed}");
    }

    // 相邻父级是朴素 `parent + index` 方案的有趣情形。
    for raw in 1..16u64 {
        let left = seeds::derive_universe_seed(world(raw), 0);
        let right = seeds::derive_universe_seed(world(raw + 1), 0);
        assert_ne!(left, right, "parents {raw} and {}", raw + 1);
    }
}

#[test]
fn a_child_never_equals_its_parent() {
    // 不动点会意味着第 N 层与第 N+1 层共享一条流。
    let root = world(1);
    for index in 0..64u64 {
        let universe = seeds::derive_universe_seed(root, index);
        assert_ne!(universe, root);
        let star = seeds::derive_star_seed(universe, index);
        assert_ne!(star, universe);
        let planet = seeds::derive_planet_seed(star, index);
        assert_ne!(planet, star);
    }
}

#[test]
fn seed_entity_is_tagged_and_cannot_collide_with_a_real_entity_id() {
    // The old code salted with `g:`/`s:`/`p:` strings. We tag the high byte of the
    // 128-bit entity slot instead: real `EntityKind` codes are 0..=10, so 0xFF can never
    // 别名成其中之一。
    let universe = seeds::seed_entity(0, 0);
    let planet = seeds::seed_entity(2, 7);
    assert_eq!(
        universe,
        338_953_138_925_153_547_590_470_800_371_487_866_880
    );
    assert_eq!(planet, 338_953_139_083_609_872_618_999_475_558_575_767_559);

    const TAG_SHIFT: u32 = 120;
    for level in 0..=2u8 {
        for index in [0u64, 1, 7, 1_000, u64::MAX] {
            let raw = seeds::seed_entity(level, index);
            assert_eq!(raw >> TAG_SHIFT, 0xFF, "level {level} keeps the tag byte");
            assert_eq!(
                (raw >> 96) & 0xFF,
                u128::from(level),
                "level {level} is recoverable"
            );
            assert_eq!(raw & ((1u128 << 64) - 1), u128::from(index));
            // 没有真实实体 id 的种类代码高于 10。
            assert!(raw >> TAG_SHIFT > 10);
        }
    }

    // Distinct (level, index) pairs give distinct tags: no aliasing between levels.
    let mut seen = std::collections::BTreeSet::new();
    for level in 0..=2u8 {
        for index in 0..1_000u64 {
            assert!(
                seen.insert(seeds::seed_entity(level, index)),
                "tag collision at ({level}, {index})"
            );
        }
    }
}

#[test]
fn every_level_is_stable_across_repeated_calls() {
    // 没有记忆化，没有读时钟：调用两次给出同一答案。
    let root = world(2024);
    for index in 0..16u64 {
        assert_eq!(
            seeds::derive_universe_seed(root, index),
            seeds::derive_universe_seed(root, index)
        );
    }
    let universe = seeds::derive_universe_seed(root, 3);
    assert_eq!(
        seeds::derive_planet_seed_at(universe, 2, 5),
        seeds::derive_planet_seed(seeds::derive_star_seed(universe, 2), 5)
    );
    // 根种子本身绝不会作为第 0 层的子级被发放出去。
    assert!(
        (0..256u64).all(|index| seeds::derive_universe_seed(root, index) != root),
        "a derived seed must not echo the root"
    );
}
