//! Determinism, key-separation and draw-index-contract tests.
//!
//! These are the properties the architecture depends on: the same key always
//! yields the same value, different key components yield different streams, and
//! `draw_index` is an explicit position rather than an ambient cursor.

use std::collections::HashSet;

use world_rng::{Purpose, RngError, RngKey, RngStream};

/// A key with every component spelled out; tests perturb one component at a time.
fn key_for(
    world_seed: u64,
    system_id: u16,
    entity_id: u128,
    tick: u64,
    purpose: Purpose,
    draw_index: u32,
) -> RngKey {
    RngKey::builder()
        .world_seed(world_seed)
        .system_id(system_id)
        .entity_id(entity_id)
        .tick(tick)
        .purpose(purpose)
        .draw_index(draw_index)
        .build()
}

/// The default key used by most tests.
fn base_key() -> RngKey {
    key_for(0x5eed_0000_0000_0001, 1, 42, 1_000, Purpose::Terrain, 0)
}

/// First `count` values of the `u64` stream starting at the key's `draw_index`.
fn u64_stream(key: RngKey, count: u32) -> Vec<u64> {
    (0..count)
        .map(|offset| key.with_draw_index(key.draw_index() + offset).u64())
        .collect()
}

/// Asserts two keys describe different streams, without relying on a single
/// comparison that a coincidence could satisfy.
fn assert_distinct_streams(left: RngKey, right: RngKey, label: &str) {
    let left_values = u64_stream(left, 8);
    let right_values = u64_stream(right, 8);
    assert_ne!(left_values, right_values, "{label}: streams are identical");
    for (index, value) in left_values.iter().enumerate() {
        assert!(
            !right_values.contains(value),
            "{label}: value at draw_index {index} collides"
        );
    }
}

#[test]
fn same_key_yields_same_value_across_call_orders() {
    let keys: Vec<RngKey> = (0..64)
        .map(|index| base_key().with_draw_index(index))
        .collect();

    let forward: Vec<u64> = keys.iter().map(|key| key.u64()).collect();

    let mut reversed_keys = keys.clone();
    reversed_keys.reverse();
    let mut backward: Vec<u64> = reversed_keys.iter().map(|key| key.u64()).collect();
    backward.reverse();

    assert_eq!(forward, backward, "evaluation order must not matter");
}

#[test]
fn typed_views_do_not_interfere() {
    let key = base_key();
    let first = (
        key.u32(),
        key.u64(),
        key.f32_unit(),
        key.u32_below(1_000).unwrap(),
        key.i64_in(-3, 3).unwrap(),
    );
    // Draw other things in between; the views above must be unchanged.
    for index in 1..100 {
        let _ = key.with_draw_index(index).u64();
    }
    let second = (
        key.u32(),
        key.u64(),
        key.f32_unit(),
        key.u32_below(1_000).unwrap(),
        key.i64_in(-3, 3).unwrap(),
    );
    assert_eq!(first, second);
}

#[test]
fn rebuilt_key_is_identical() {
    let built = base_key();
    let from_parts = RngKey::from_parts(0x5eed_0000_0000_0001, 1, 42, 1_000, Purpose::Terrain, 0);
    assert_eq!(built, from_parts);
    assert_eq!(built.u64(), from_parts.u64());
    assert_eq!(built, built.with_draw_index(0));
}

#[test]
fn base_block_depends_on_identity_but_not_on_draw_index() {
    let key = base_key();
    assert_eq!(key.base_block(), key.with_draw_index(7).base_block());
    assert_ne!(key.base_block(), key.with_world_seed(9).base_block());
    assert_ne!(key.base_block(), key.with_system_id(2).base_block());
    assert_ne!(key.base_block(), key.with_entity_id(43).base_block());
    assert_ne!(key.base_block(), key.with_tick(1_001).base_block());
    assert_ne!(
        key.base_block(),
        key.with_purpose(Purpose::Species).base_block()
    );
    assert_eq!(
        key.with_draw_index(9).base_block(),
        key_for(0x5eed_0000_0000_0001, 1, 42, 1_000, Purpose::Terrain, 9).base_block()
    );
}

#[test]
fn different_purpose_yields_a_different_stream() {
    let purposes = Purpose::ALL;
    for (left_index, left) in purposes.iter().enumerate() {
        for right in purposes.iter().skip(left_index + 1) {
            assert_distinct_streams(
                base_key().with_purpose(*left),
                base_key().with_purpose(*right),
                &format!("purpose {left:?} vs {right:?}"),
            );
        }
    }
}

#[test]
fn different_tick_yields_a_different_stream() {
    for tick in [0_u64, 1, 2, 999, 1_001, u64::MAX] {
        if tick == base_key().tick() {
            continue;
        }
        assert_distinct_streams(
            base_key().with_tick(tick),
            base_key(),
            &format!("tick {tick}"),
        );
    }
}

#[test]
fn different_entity_yields_a_different_stream() {
    // Includes ids that differ only in a high lane, to catch a derivation that
    // only hashes the low 32 (or 64) bits.
    let entities = [0_u128, 1, 2, 41, 43, u128::MAX, 1 << 32, 1 << 64, 1 << 96];
    for entity in entities {
        if entity == base_key().entity_id() {
            continue;
        }
        assert_distinct_streams(
            base_key().with_entity_id(entity),
            base_key(),
            &format!("entity {entity}"),
        );
    }
}

#[test]
fn different_system_yields_a_different_stream() {
    for system in [0_u16, 2, 3, u16::MAX] {
        if system == base_key().system_id() {
            continue;
        }
        assert_distinct_streams(
            base_key().with_system_id(system),
            base_key(),
            &format!("system {system}"),
        );
    }
}

#[test]
fn different_world_seed_yields_a_different_stream() {
    for seed in [0_u64, 1, 0x5eed_0000_0000_0002, u64::MAX] {
        if seed == base_key().world_seed() {
            continue;
        }
        assert_distinct_streams(
            key_for(seed, 1, 42, 1_000, Purpose::Terrain, 0),
            base_key(),
            &format!("seed {seed}"),
        );
    }
}

#[test]
fn draw_index_positions_are_distinct_over_a_large_sample() {
    const SAMPLE: u32 = 200_000;
    let key = base_key();
    let mut seen: HashSet<u64> = HashSet::with_capacity(SAMPLE as usize);
    for index in 0..SAMPLE {
        let value = key.with_draw_index(index).u64();
        assert!(seen.insert(value), "duplicate u64 at draw_index {index}");
    }
    assert_eq!(seen.len(), SAMPLE as usize);
}

#[test]
fn stream_sequence_equals_pure_draws() {
    let key = base_key();
    let mut stream = RngStream::new(key);
    for index in 0..64_u32 {
        assert_eq!(stream.draw_index(), index);
        let from_stream = stream.next_u64().unwrap();
        let from_key = key.with_draw_index(index).u64();
        assert_eq!(from_stream, from_key, "stream position {index}");
    }
    assert_eq!(stream.key().draw_index(), 64);
    assert!(!stream.is_exhausted());
}

#[test]
fn stream_skip_matches_pure_draws() {
    let key = base_key();
    let mut stream = RngStream::new(key);
    stream.skip(10).unwrap();
    assert_eq!(stream.next_u64().unwrap(), key.with_draw_index(10).u64());
    stream.skip(0).unwrap();
    assert_eq!(stream.next_u64().unwrap(), key.with_draw_index(11).u64());
}

#[test]
fn stream_reports_exhaustion_instead_of_wrapping() {
    let key = base_key().with_draw_index(u32::MAX);
    let mut stream = RngStream::new(key);
    // The last position is still producible, and equals the pure draw.
    assert_eq!(stream.next_u64().unwrap(), key.u64());
    assert!(stream.is_exhausted());
    assert_eq!(stream.next_u64(), Err(RngError::StreamExhausted));
    assert_eq!(stream.next_u32(), Err(RngError::StreamExhausted));
    assert_eq!(stream.next_u32_below(10), Err(RngError::StreamExhausted));
    assert_eq!(stream.skip(1), Err(RngError::StreamExhausted));

    // `draw_index` never wraps.
    assert_eq!(
        key.next_draw_index(),
        Err(RngError::StreamExhausted),
        "next_draw_index must not wrap to 0"
    );
    assert_eq!(
        base_key().next_draw_index().unwrap().draw_index(),
        1,
        "next_draw_index advances by one"
    );
}

#[test]
fn failed_bound_checks_do_not_consume_positions() {
    let mut stream = RngStream::new(base_key());
    assert_eq!(
        stream.next_u32_below(0),
        Err(RngError::EmptyBound { bound: 0 })
    );
    assert_eq!(
        stream.next_i64_in(5, 5),
        Err(RngError::EmptyRange { low: 5, high: 5 })
    );
    assert_eq!(stream.draw_index(), 0, "no position consumed");
    assert_eq!(stream.next_u64().unwrap(), base_key().u64());
}

#[test]
fn u32_below_stays_in_range_and_is_reproducible() {
    const DRAWS: u32 = 2_000;
    let key = base_key();
    for bound in [1_u32, 2, 3, 7, 1024, 1_000_000, u32::MAX] {
        let mut seen = HashSet::new();
        for index in 0..DRAWS {
            let value = key.with_draw_index(index).u32_below(bound).unwrap();
            assert!(value < bound, "{value} out of range for bound {bound}");
            assert_eq!(value, key.with_draw_index(index).u32_below(bound).unwrap());
            seen.insert(value);
        }
        if bound <= 64 {
            // Coupon collector: 2000 draws easily cover a tiny bound.
            assert_eq!(
                seen.len(),
                bound as usize,
                "bound {bound} should cover every value in a {DRAWS}-draw sample"
            );
        } else if bound <= DRAWS {
            // 2000 draws over e.g. 1024 buckets leave some empties; require a
            // spread consistent with uniformity without pinning an exact count.
            assert!(
                seen.len() * 3 >= (bound as usize) * 2,
                "bound {bound} covered only {} distinct values",
                seen.len()
            );
        } else {
            // The bound is far larger than the sample: collisions should not
            // happen at all.
            assert_eq!(
                seen.len(),
                DRAWS as usize,
                "bound {bound} produced duplicate values below the sample size"
            );
        }
    }
    assert_eq!(key.u32_below(0), Err(RngError::EmptyBound { bound: 0 }));
    assert_eq!(key.u32_below(1), Ok(0));
}

#[test]
fn u32_below_is_roughly_uniform() {
    const DRAWS: u32 = 60_000;
    const BUCKETS: u32 = 6;
    let key = base_key();
    let mut counts = [0_u32; BUCKETS as usize];
    for index in 0..DRAWS {
        let bucket = key.with_draw_index(index).u32_below(BUCKETS).unwrap();
        counts[bucket as usize] += 1;
    }
    let expected = DRAWS / BUCKETS;
    for (bucket, count) in counts.iter().enumerate() {
        let deviation = count.abs_diff(expected);
        assert!(
            deviation * 20 < expected,
            "bucket {bucket} count {count} deviates more than 5% from {expected}"
        );
    }
}

#[test]
fn i64_in_stays_in_range() {
    let key = base_key();
    let cases = [
        (0_i64, 1_i64),
        (-5, 5),
        (i64::MIN, i64::MIN + 1),
        (i64::MAX - 1, i64::MAX),
        (i64::MIN, i64::MAX),
        (-1_000_000, 1_000_000),
    ];
    for (low, high) in cases {
        for index in 0..500_u32 {
            let value = key.with_draw_index(index).i64_in(low, high).unwrap();
            assert!(
                value >= low && value < high,
                "{value} not in [{low}, {high})"
            );
        }
    }
    assert_eq!(
        key.i64_in(1, 1),
        Err(RngError::EmptyRange { low: 1, high: 1 })
    );
    assert_eq!(
        key.i64_in(2, 1),
        Err(RngError::EmptyRange { low: 2, high: 1 })
    );
}

#[test]
fn f32_unit_is_in_the_half_open_unit_interval() {
    let key = base_key();
    let mut sum = 0.0_f64;
    const DRAWS: u32 = 100_000;
    for index in 0..DRAWS {
        let value = key.with_draw_index(index).f32_unit();
        assert!((0.0..1.0).contains(&value), "{value} outside [0,1)");
        assert_eq!(value, key.with_draw_index(index).f32_unit());
        sum += f64::from(value);
    }
    let mean = sum / f64::from(DRAWS);
    assert!((mean - 0.5).abs() < 0.01, "mean {mean} is not near 0.5");
}

#[test]
fn purpose_ids_are_registered_and_contiguous() {
    // Runtime half of the registration gate: the compile-time assertion in
    // `src/purpose.rs` proves uniqueness/density of `ALL`, this proves nothing
    // was registered outside `ALL` (a new variant with an id, but missing from
    // the array, is caught by scanning every id the enum can answer for).
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for id in 0..=1_024_u16 {
        let Some(purpose) = Purpose::from_id(id) else {
            continue;
        };
        assert_eq!(purpose.id(), id, "from_id must round-trip");
        assert!(ids.insert(id), "duplicate purpose id {id}");
        assert!(
            names.insert(purpose.name()),
            "duplicate purpose name at {id}"
        );
        assert_eq!(Purpose::ALL[id as usize - 1], purpose);
    }
    assert_eq!(
        ids.len(),
        Purpose::ALL.len(),
        "Purpose::ALL must list every registered id"
    );
    assert_eq!(Purpose::ALL.len(), 20);
    assert_eq!(Purpose::Terrain.id(), 1);
    assert_eq!(Purpose::from_id(0), None);
    assert_eq!(Purpose::from_id(1_024), None);
    for pair in Purpose::ALL.windows(2) {
        assert!(pair[0].id() < pair[1].id(), "ALL must be ascending");
    }
}
