//! L0 元物理：钉住的金标准值、确定性、覆盖优先级。
//!
//! 金标准值是 [`MetaPhysics`] 的 `postcard` 编码，逐字节
//! 比较，因此对物理默认值、抽样顺序
//! 或量化的任何意外改动都会让测试失败，而不是静默产出新的世界。

mod common;

use common::{assert_close, encode, fnv1a64, hex, recipe};
use world_gen::config::{Archetype, Determinism, MetaPhysicsOverrides, TimeDirection};
use world_gen::layers::meta::MetaPhysics;

/// `RealisticEarth`，种子 7：朴素默认元物理，折入了种子。
// 当 `Fixed` 在线上从 `f64` 改为原始 Q20 `i64` 时重设基线
// (JOB-0004 audit finding: `f64` is not a total bijection onto `i64`, so a
// save/load path must not route through it). The old 80-byte pin was
// `0300000000000000f03f000000000000f03f76000000003433d33f
//  00000000b047d13f000000000000000000000000000000000001
//  070000000000000000f03f000000000000f03f000000000000f03f`.
// Q20 原始值是 varint，所以 L0 从 80 字节缩到 36 字节。
const REALISTIC_SEED_7_POSTCARD: &str = concat!(
    "03008080800180808001769ab326d8c722000000010700",
    "00808080018080800180808001",
);

#[test]
fn realistic_earth_meta_physics_is_pinned() {
    let meta = MetaPhysics::build(&recipe(Archetype::RealisticEarth, 7)).expect("L0 never fails");

    // 逐字段比较，单位沿用旧 `DEFAULT_META_PHYSICS` 用过的。
    assert_eq!(meta.spacetime.dimensions, 3);
    assert_eq!(meta.spacetime.time_direction, TimeDirection::Linear);
    assert_eq!(meta.spacetime.light_speed.to_f64(), 1.0);
    assert_eq!(meta.spacetime.gravity_strength.to_f64(), 1.0);

    assert_eq!(meta.matter.element_count, 118);
    assert_close(meta.matter.stable_isotope_ratio.to_f64(), 0.3);
    assert_close(meta.matter.dark_matter_density.to_f64(), 0.27);
    assert!(!meta.matter.has_magic_essence);
    assert_eq!(meta.matter.mana_conductivity.to_f64(), 0.0);
    assert_eq!(meta.matter.mana_decay_rate.to_f64(), 0.0);

    assert_eq!(meta.causality.determinism, Determinism::Statistical);
    assert_eq!(meta.causality.randomness_seed, 7);
    assert!(!meta.causality.fate_anchors);
    assert_eq!(meta.causality.max_paradox_depth, 0);

    assert_eq!(meta.constants.planck_constant.to_f64(), 1.0);
    assert_eq!(meta.constants.fine_structure.to_f64(), 1.0);
    assert_eq!(meta.constants.strong_force.to_f64(), 1.0);

    assert!(!meta.magic_is_live());

    // 逐字节精确。Q20 值是原始 `i64` varint，不是 `f64`。
    let bytes = encode(&meta);
    assert_eq!(
        hex(&bytes),
        REALISTIC_SEED_7_POSTCARD,
        "L0 encoding changed; a stored world would decode differently"
    );
    assert_eq!(
        bytes.len(),
        36,
        "postcard packs the Q20 integers as varints"
    );
}

#[test]
fn same_seed_twice_encodes_to_the_same_bytes() {
    let first = MetaPhysics::build(&recipe(Archetype::HighFantasy, 42)).expect("L0 never fails");
    let second = MetaPhysics::build(&recipe(Archetype::HighFantasy, 42)).expect("L0 never fails");

    assert_eq!(first, second);
    assert_eq!(encode(&first), encode(&second));
}

#[test]
fn different_seeds_keep_the_defaults_but_change_the_randomness_seed() {
    // Deliberate, documented deviation: the old code kept `randomnessSeed = 42` for
    // 幻想世界；本实现总是折入世界种子。
    let mut hashes = Vec::new();
    for raw_seed in [1u64, 2, 3, 42, 1234, u64::MAX] {
        let meta = MetaPhysics::build(&recipe(Archetype::RealisticEarth, raw_seed))
            .expect("L0 never fails");
        assert_eq!(meta.causality.randomness_seed, raw_seed);
        // 其余一切对现实地球而言都由原型决定。
        assert_eq!(meta.matter.element_count, 118);
        hashes.push(fnv1a64(&encode(&meta)));
    }
    hashes.sort_unstable();
    hashes.dedup();
    assert_eq!(hashes.len(), 6, "each seed gets its own encoding");
}

#[test]
fn high_fantasy_enables_magic_and_fate() {
    let meta = MetaPhysics::build(&recipe(Archetype::HighFantasy, 42)).expect("L0 never fails");

    assert!(meta.matter.has_magic_essence);
    assert_eq!(meta.causality.determinism, Determinism::FateAnchored);
    assert!(meta.causality.fate_anchors);
    assert_eq!(meta.causality.max_paradox_depth, 2);
    assert_close(meta.matter.mana_decay_rate.to_f64(), 0.01);
    // pinned 抽样：`mana = 0.6 + u * 0.35`，seed 42。R2 起这条流由 S0 宇宙背景种子开，
    // 不再是根种子，所以数值换了一批（`jobs/r2-seed-chain`）。
    assert_close(
        meta.matter.mana_conductivity.to_f64(),
        0.639_989_852_905_273_4,
    );
    assert!(meta.magic_is_live());
    assert_eq!(meta.causality.randomness_seed, 42);
    // 所有非幻想专属项都保持中性默认值。
    assert_eq!(meta.matter.element_count, 118);
    assert_eq!(meta.spacetime.gravity_strength.to_f64(), 1.0);
}

#[test]
fn low_fantasy_has_magic_but_keeps_the_neutral_mana_band() {
    let meta = MetaPhysics::build(&recipe(Archetype::LowFantasy, 9)).expect("L0 never fails");

    assert!(meta.matter.has_magic_essence);
    assert_eq!(meta.causality.determinism, Determinism::FateAnchored);
    assert!(meta.causality.fate_anchors);
    assert_close(meta.matter.mana_decay_rate.to_f64(), 0.05);
    let mana = meta.matter.mana_conductivity.to_f64();
    assert!(
        (0.05..0.20).contains(&mana),
        "low fantasy mana stays in [0.05, 0.20): {mana}"
    );
}

#[test]
fn science_fiction_raises_the_element_count_and_fine_structure() {
    let meta = MetaPhysics::build(&recipe(Archetype::ScienceFiction, 1)).expect("L0 never fails");

    // `element_count = 150 + below(50)`。R2 起这条流由 S0 种子开，seed 1 钉在 196。
    assert_eq!(meta.matter.element_count, 196);
    let fine = meta.constants.fine_structure.to_f64();
    assert!(
        (0.98..1.02).contains(&fine),
        "fine structure stays near 1: {fine}"
    );
    assert!(!meta.matter.has_magic_essence);
    // `randomness_seed` 记录的是**根种子**，不是层种子：它是「这个世界从哪个种子长出来」的
    // 记录，不是随机流的开关，所以 R2 故意不改它。
    assert_eq!(meta.causality.randomness_seed, 1);
}

#[test]
fn binary_star_strengthens_gravity() {
    let meta = MetaPhysics::build(&recipe(Archetype::BinaryStar, 5)).expect("L0 never fails");

    let gravity = meta.spacetime.gravity_strength.to_f64();
    assert!(
        (1.0..1.5).contains(&gravity),
        "binary systems raise gravity into [1.0, 1.5): {gravity}"
    );
    assert!(!meta.matter.has_magic_essence);
}

#[test]
fn dying_earth_may_or_may_not_keep_magic() {
    // 旧原型会为魔法掷骰；跨种子两种结果都必须出现。
    let mut magical = 0;
    for raw_seed in 1u64..=32 {
        let meta =
            MetaPhysics::build(&recipe(Archetype::DyingEarth, raw_seed)).expect("L0 never fails");
        assert_eq!(meta.causality.determinism, Determinism::FateAnchored);
        assert!(meta.causality.fate_anchors);
        let mana = meta.matter.mana_conductivity.to_f64();
        assert!((0.0..0.30).contains(&mana), "mana decays under 0.3: {mana}");
        if meta.matter.has_magic_essence {
            magical += 1;
        }
    }
    assert!(
        magical > 0 && magical < 32,
        "the coin is not stuck: {magical} of 32 seeds had magic"
    );
}

#[test]
fn recipe_overrides_win_over_the_archetype() {
    let mut resolved = recipe(Archetype::HighFantasy, 42);
    resolved.meta_physics = MetaPhysicsOverrides {
        has_magic_essence: Some(false),
        mana_conductivity: Some(0.25),
        gravity_strength: Some(2.0),
        element_count: Some(92),
        determinism: Some(Determinism::Strict),
        light_speed: Some(0.5),
        ..MetaPhysicsOverrides::default()
    };

    let meta = MetaPhysics::build(&resolved).expect("L0 never fails");

    assert!(!meta.matter.has_magic_essence, "explicit override wins");
    assert_close(meta.matter.mana_conductivity.to_f64(), 0.25);
    assert_eq!(meta.spacetime.gravity_strength.to_f64(), 2.0);
    assert_eq!(meta.matter.element_count, 92);
    assert_eq!(meta.causality.determinism, Determinism::Strict);
    assert_eq!(meta.spacetime.light_speed.to_f64(), 0.5);
    // 配方未覆盖的字段保留幻想基值。
    assert_eq!(meta.causality.max_paradox_depth, 2);
    assert_close(meta.matter.mana_decay_rate.to_f64(), 0.01);
    assert!(meta.causality.fate_anchors);
}

#[test]
fn randomness_seed_override_wins_over_the_world_seed() {
    let mut resolved = recipe(Archetype::RealisticEarth, 7);
    resolved.meta_physics = MetaPhysicsOverrides {
        randomness_seed: Some(999),
        ..MetaPhysicsOverrides::default()
    };

    let meta = MetaPhysics::build(&resolved).expect("L0 never fails");
    assert_eq!(meta.causality.randomness_seed, 999);
}

#[test]
fn describe_mentions_the_archetype_shape() {
    let realistic = MetaPhysics::build(&recipe(Archetype::RealisticEarth, 7)).expect("L0");
    let fantasy = MetaPhysics::build(&recipe(Archetype::HighFantasy, 7)).expect("L0");

    let realistic_text = realistic.describe();
    let fantasy_text = fantasy.describe();
    // 摘要必须携带真实字段值，而不只是非空。
    assert!(
        realistic_text.contains(&realistic.matter.element_count.to_string()),
        "the summary must count the elements: {realistic_text}"
    );
    assert!(
        realistic_text.contains(&realistic.causality.randomness_seed.to_string()),
        "the summary must name the seed: {realistic_text}"
    );
    assert!(
        realistic_text.contains("无灵气"),
        "a realistic earth has no magic: {realistic_text}"
    );
    assert!(
        fantasy_text.contains("存在灵气"),
        "a high fantasy world has live magic: {fantasy_text}"
    );
    assert_ne!(
        realistic_text, fantasy_text,
        "the summary reflects magic, not just the seed"
    );
    assert!(fantasy_text.contains("灵气"));
}
