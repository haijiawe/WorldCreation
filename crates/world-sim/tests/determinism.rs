//! Determinism: the same inputs must produce byte-identical worlds.

mod common;

use world_domain::{Revision, Tick};
use world_sim::advance_once;
use world_sim::projection::state_hash;

const TICKS: u32 = 500;

#[test]
fn same_seed_same_history() {
    let mut left = common::sample_state(0x0bad_c0de_dead_beef);
    let mut right = common::sample_state(0x0bad_c0de_dead_beef);
    assert_eq!(
        state_hash(&left),
        state_hash(&right),
        "two worlds built from one seed start identical"
    );

    let registry = common::registry();
    for _ in 0..TICKS {
        advance_once(&mut left, &registry).expect("left tick");
        advance_once(&mut right, &registry).expect("right tick");
    }

    assert_eq!(
        state_hash(&left),
        state_hash(&right),
        "500 ticks of the same seed diverged"
    );
    assert_eq!(left.meta.tick, right.meta.tick);
    assert_eq!(left.meta.revision, right.meta.revision);
    assert_eq!(left.meta.tick, Tick::new(u64::from(TICKS)));
    assert_eq!(left.meta.revision, Revision::new(u64::from(TICKS)));
    assert!(
        !left.narrative.events.is_empty(),
        "500 ticks must have produced events, otherwise this test proves nothing"
    );
}

#[test]
fn different_seed_differs() {
    let mut left = common::sample_state(1);
    let mut right = common::sample_state(2);
    assert_ne!(
        state_hash(&left),
        state_hash(&right),
        "the seed is part of the state"
    );

    let registry = common::registry();
    common::run_ticks(&mut left, &registry, 50);
    common::run_ticks(&mut right, &registry, 50);

    assert_ne!(
        state_hash(&left),
        state_hash(&right),
        "two different seeds converged to one history"
    );
}

#[test]
fn no_float_in_state() {
    let mut state = common::sample_state(7);
    let registry = common::registry();
    common::run_ticks(&mut state, &registry, 40);

    // A clone must serialize to the very same bytes: nothing in the state can be a
    // pointer, a hash-map iteration order or a non-canonical encoding.
    let bytes = state_hash(&state);
    assert_eq!(bytes, state_hash(&state.clone()));

    // And nothing in the state may be a floating point number. `serde_json` renders a
    // float with a fractional part or an exponent, so a whole-tree scan catches an `f64`
    // field added to any of the twelve fields.
    let json = serde_json::to_value(&state).expect("state serializes to JSON");
    assert!(
        !contains_float(&json),
        "state contains a floating point value: {json}"
    );
    assert!(
        !contains_needle(&json, "NaN") && !contains_needle(&json, "Infinity"),
        "state contains a non-finite number: {json}"
    );
}

fn contains_float(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Number(number) => {
            number.is_f64() || number.to_string().contains(['.', 'e', 'E'])
        }
        serde_json::Value::Array(items) => items.iter().any(contains_float),
        serde_json::Value::Object(map) => map.values().any(contains_float),
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::String(_) => {
            false
        }
    }
}

fn contains_needle(value: &serde_json::Value, needle: &str) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains(needle),
        serde_json::Value::Array(items) => items.iter().any(|item| contains_needle(item, needle)),
        serde_json::Value::Object(map) => map
            .iter()
            .any(|(key, item)| key.contains(needle) || contains_needle(item, needle)),
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {
            false
        }
    }
}
