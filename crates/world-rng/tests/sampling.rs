//! Deterministic `shuffle` / `choose` over ordered input, and the rejection of
//! unordered input.
//!
//! The property under test is not "the shuffle looks random"; it is
//! "the shuffle is a function of the *contents* and the key alone". Two inputs
//! holding the same elements in the same frozen order must shuffle identically,
//! and an input whose order is not a function of its contents must be refused.

use std::collections::{BTreeMap, HashMap};

use world_rng::{Purpose, RngError, RngKey, SortedInput};

fn key_for(draw_index: u32) -> RngKey {
    RngKey::builder()
        .world_seed(0x5eed_0000_0000_0001)
        .system_id(9)
        .entity_id(7)
        .tick(4_242)
        .purpose(Purpose::Settlement)
        .draw_index(draw_index)
        .build()
}

/// A strictly ascending input of `count` integers.
fn ascending(count: usize) -> SortedInput<u32> {
    SortedInput::new((0..count as u32).collect()).expect("0..n is strictly ascending")
}

fn sorted_copy(values: &[u32]) -> Vec<u32> {
    let mut copy = values.to_vec();
    copy.sort_unstable();
    copy
}

#[test]
fn shuffle_is_deterministic_for_sorted_input() {
    let input = ascending(64);
    let key = key_for(0);
    let first = input.shuffled(&key).unwrap();
    let second = input.shuffled(&key).unwrap();
    assert_eq!(first, second, "same input and key must shuffle identically");
    assert_eq!(first.len(), 64);
}

#[test]
fn shuffle_depends_on_the_key() {
    let input = ascending(64);
    let base = input.shuffled(&key_for(0)).unwrap();
    let mut differs = false;
    for draw_index in 1..8 {
        if input.shuffled(&key_for(draw_index)).unwrap() != base {
            differs = true;
        }
    }
    assert!(differs, "different draw_index values must change the order");
}

#[test]
fn shuffle_is_a_permutation() {
    for count in 0..=40_usize {
        let input = ascending(count);
        for draw_index in 0..3_u32 {
            let shuffled = input.shuffled(&key_for(draw_index)).unwrap();
            assert_eq!(shuffled.len(), count);
            assert_eq!(
                sorted_copy(&shuffled),
                input.as_slice(),
                "count {count} draw_index {draw_index} lost or duplicated an element"
            );
        }
    }
}

#[test]
fn shuffle_of_trivial_inputs_is_unchanged() {
    let empty: SortedInput<u32> = SortedInput::new(Vec::new()).unwrap();
    assert_eq!(empty.shuffled(&key_for(0)).unwrap(), Vec::<u32>::new());

    let single = ascending(1);
    assert_eq!(single.shuffled(&key_for(0)).unwrap(), vec![0_u32]);
}

#[test]
fn shuffle_does_not_depend_on_how_the_input_was_built() {
    // Same contents, two construction paths: identical order, identical shuffle.
    let from_vec = SortedInput::new(vec![10_u32, 20, 30, 40, 50]).unwrap();
    let from_iter = SortedInput::from_sorted_iter(vec![50_u32, 10, 40, 20, 30]);
    assert_eq!(from_vec.as_slice(), from_iter.as_slice());

    let key = key_for(3);
    assert_eq!(
        from_vec.shuffled(&key).unwrap(),
        from_iter.shuffled(&key).unwrap(),
        "shuffle must not depend on construction history"
    );
}

#[test]
fn unsorted_input_is_rejected_with_the_offending_index() {
    assert_eq!(
        SortedInput::new(vec![1_u32, 2, 3]).map(|input| input.len()),
        Ok(3)
    );
    assert_eq!(
        SortedInput::new(vec![2_u32, 1]).err(),
        Some(RngError::NotStrictlyAscending { index: 1 })
    );
    assert_eq!(
        SortedInput::new(vec![1_u32, 2, 2, 3]).err(),
        Some(RngError::NotStrictlyAscending { index: 2 }),
        "duplicates are rejected: two identical candidates make the sample ambiguous"
    );
    assert_eq!(
        SortedInput::new(vec![3_u32, 2, 1]).err(),
        Some(RngError::NotStrictlyAscending { index: 1 })
    );
}

#[test]
fn hash_map_input_is_explicitly_rejected() {
    let mut map: HashMap<u32, &str> = HashMap::new();
    map.insert(1, "one");
    map.insert(2, "two");
    assert_eq!(
        SortedInput::from_hash_map(&map).err(),
        Some(RngError::HashOrderNotDeterministic),
        "a HashMap has no order that is a function of its contents"
    );
    let empty: HashMap<u32, &str> = HashMap::new();
    assert_eq!(
        SortedInput::from_hash_map(&empty).err(),
        Some(RngError::HashOrderNotDeterministic),
        "even an empty HashMap is refused: the API must not be conditional"
    );
}

#[test]
fn sorted_from_hash_map_is_independent_of_insertion_order() {
    // Two maps with the same contents, built in opposite insertion orders. Their
    // iteration order may differ, but the sorted candidate list must not.
    let mut forward: HashMap<u32, u32> = HashMap::new();
    let mut backward: HashMap<u32, u32> = HashMap::new();
    for value in 0..32_u32 {
        forward.insert(value, value * 7);
    }
    for value in (0..32_u32).rev() {
        backward.insert(value, value * 7);
    }

    let left = SortedInput::sorted_from_hash_map(&forward);
    let right = SortedInput::sorted_from_hash_map(&backward);
    assert_eq!(left.as_slice(), right.as_slice());

    let key = key_for(5);
    assert_eq!(left.shuffled(&key).unwrap(), right.shuffled(&key).unwrap());
    assert_eq!(left.choose(&key).unwrap(), right.choose(&key).unwrap());
}

#[test]
fn btree_map_is_accepted_directly() {
    let mut map: BTreeMap<u32, &str> = BTreeMap::new();
    map.insert(30, "c");
    map.insert(10, "a");
    map.insert(20, "b");
    let input = SortedInput::from_btree_map(&map);
    assert_eq!(
        input.as_slice(),
        &[(10_u32, "a"), (20, "b"), (30, "c")],
        "BTreeMap iteration is key-ascending"
    );
}

#[test]
fn choose_is_deterministic_and_covers_the_input() {
    let input = ascending(16);
    let key = key_for(0);
    let first = *input.choose(&key).unwrap();
    assert_eq!(first, *input.choose(&key).unwrap());

    // Every candidate must be reachable, and the choice must follow draw_index.
    let mut seen: Vec<u32> = Vec::new();
    for draw_index in 0..2_000_u32 {
        let chosen = *input.choose(&key_for(draw_index)).unwrap();
        assert!(chosen < 16);
        if !seen.contains(&chosen) {
            seen.push(chosen);
        }
    }
    assert_eq!(seen.len(), 16, "some candidate is unreachable");
}

#[test]
fn choose_rejects_empty_input() {
    let empty: SortedInput<u32> = SortedInput::new(Vec::new()).unwrap();
    assert_eq!(empty.choose(&key_for(0)).err(), Some(RngError::EmptyInput));
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
}

#[test]
fn shuffle_and_choose_agree_with_the_explicit_stream() {
    // `shuffled` must be driven by the same `draw_index` sequence a caller would
    // get from `RngStream`, so a caller can reproduce it by hand.
    let input = ascending(8);
    let key = key_for(0);
    let via_helper = input.shuffled(&key).unwrap();

    let mut manual: Vec<u32> = input.as_slice().to_vec();
    let mut stream = world_rng::RngStream::new(key);
    for i in (1..manual.len()).rev() {
        let j = stream.next_u32_below(i as u32 + 1).unwrap() as usize;
        manual.swap(i, j);
    }
    assert_eq!(via_helper, manual);
}
