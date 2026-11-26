//! One ladder, two crates: `world-gen` does not own a technology enum.
//!
//! `jobs/JOB-0008` recorded the risk directly. `world-sim`'s `TechNode` and
//! `world-gen`'s `TechId` were two hand-maintained copies of the same eight
//! rungs, kept in step by hand, so adding a rung on one side, renaming one, or
//! reordering them would silently desynchronise the generator from the
//! simulation — and the failure would surface as a wrong world, not as a build
//! error.
//!
//! Both names are now re-exports of the single type declared in
//! `world_domain::tech`. This file is the alarm that fires if a private copy
//! ever comes back or if the wire spelling moves.

use world_domain::tech::TechNode;
use world_gen::layers::civilization::{
    DEFAULT_DISCOVERED_COUNT, TECH_TABLE, TECH_THRESHOLDS, TechId, Technology,
};

/// The wire spellings, in ladder order, frozen as text.
///
/// Deliberately *not* derived from the enum: the job of this list is to fail
/// when the enum changes, so it must not follow it. Changing an entry is a
/// human-readable wire-format break and has to be a reviewed decision.
const FROZEN_TEXT: [&str; 8] = [
    "fire",
    "agriculture",
    "metallurgy",
    "writing",
    "steam_power",
    "electricity",
    "computing",
    "spaceflight",
];

/// The position as a `u8`, without a narrowing `as` cast.
fn code_of(position: usize) -> u8 {
    u8::try_from(position).expect("the ladder is far shorter than 256 rungs")
}

/// Checked at compile time: the default recipe cannot discover more rungs than exist.
const _: () = assert!(DEFAULT_DISCOVERED_COUNT <= TechId::COUNT);

#[test]
fn tech_id_is_the_domain_type_and_not_a_local_copy() {
    // Compile-time proof of single ownership. If `world-gen` ever re-declared
    // its own `enum TechId`, these two assignments would stop type-checking,
    // because two enums with the same variants are still distinct nominal
    // types. That is the whole point of the re-export: drift is a build error.
    let shared: TechNode = TechId::SteamPower;
    let back: TechId = shared;
    assert_eq!(back, TechId::SteamPower);
    assert_eq!(TechId::COUNT, TechNode::COUNT);
}

#[test]
fn the_generator_table_is_the_shared_ladder_in_the_shared_order() {
    assert_eq!(
        TECH_TABLE.len(),
        TechId::COUNT,
        "the generator table and the shared ladder must have the same length"
    );
    assert_eq!(
        TechId::ALL.len(),
        TechId::COUNT,
        "ALL and COUNT must describe the same ladder"
    );
    for (position, tech) in TechId::ALL.iter().copied().enumerate() {
        assert_eq!(
            TECH_TABLE.get(position).copied(),
            Some(tech),
            "position {position} of TECH_TABLE must be the shared rung {tech:?}"
        );
        assert_eq!(
            tech.code(),
            code_of(position),
            "{tech:?} must encode its own position in the ladder"
        );
    }
}

#[test]
fn every_rung_has_exactly_one_unlock_threshold() {
    assert_eq!(
        TECH_THRESHOLDS.len(),
        TechId::COUNT,
        "each rung needs a threshold; the array length is tied to COUNT"
    );
    assert!(
        TECH_THRESHOLDS.windows(2).all(|pair| pair[0] < pair[1]),
        "thresholds must strictly increase, or a later rung would unlock before an earlier one"
    );
    assert_eq!(
        TECH_TABLE.get(..DEFAULT_DISCOVERED_COUNT),
        Some(&TechId::ALL[..DEFAULT_DISCOVERED_COUNT]),
        "the default recipe discovers the bottom of the ladder, not a selection"
    );
    assert_eq!(
        TECH_TABLE.get(DEFAULT_DISCOVERED_COUNT),
        Some(&TechId::Electricity),
        "the first undiscovered rung at the default level is the one the feedback layer gates on"
    );
}

#[test]
fn the_text_names_are_the_frozen_wire_spelling() {
    for (position, tech) in TechId::ALL.iter().copied().enumerate() {
        let text = FROZEN_TEXT[position];
        assert_eq!(tech.as_str(), text, "{tech:?} changed its wire spelling");
        assert_eq!(
            tech.to_string(),
            text,
            "{tech:?} changed its Display output"
        );
        assert_eq!(
            TechId::from_text(text),
            Some(tech),
            "{text:?} must parse back to {tech:?}"
        );
        assert_eq!(
            TechId::from_code(code_of(position)),
            Some(tech),
            "code {} must decode to {tech:?}",
            code_of(position)
        );
        assert_eq!(
            TechNode::from_text(text),
            Some(tech),
            "the domain name and the generator name must agree on {text:?}"
        );
    }
    // The spellings that existed before the merge are gone. A converter that
    // guesses one of them would be silently writing a different vocabulary, so
    // it must not resolve.
    for retired in ["Fire", "SteamPower", "steamPower", "steam power", ""] {
        assert_eq!(
            TechId::from_text(retired),
            None,
            "{retired:?} is not a wire spelling"
        );
    }
}

#[test]
fn the_binary_tag_is_the_declared_u8_code() {
    for (position, tech) in TechId::ALL.iter().copied().enumerate() {
        let bytes = postcard::to_allocvec(&tech).expect("a technology tag encodes");
        assert_eq!(
            bytes.as_slice(),
            &[code_of(position)],
            "{tech:?} must be one declared byte, not a varint of its variant index"
        );
        let decoded: TechId = postcard::from_bytes(&bytes).expect("a technology tag decodes");
        assert_eq!(decoded, tech);
    }
}

#[test]
fn a_default_technology_keeps_its_historic_json_shape() {
    let default = Technology {
        discovered: TECH_TABLE[..DEFAULT_DISCOVERED_COUNT].to_vec(),
        max_level: 5,
    };
    assert_eq!(
        serde_json::to_string(&default).expect("a technology state serialises"),
        r#"{"discovered":["fire","agriculture","metallurgy","writing","steam_power"],"max_level":5}"#
    );
    let decoded: Technology =
        serde_json::from_str(r#"{"discovered":["fire"],"max_level":1}"#).expect("it parses back");
    assert_eq!(decoded.discovered, vec![TechId::Fire]);
    assert_eq!(decoded.max_level, 1);
}
