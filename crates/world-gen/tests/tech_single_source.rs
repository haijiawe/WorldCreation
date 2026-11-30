//! 一个阶梯，两个 crate：`world-gen` 不拥有技术枚举。
//!
//! `jobs/JOB-0008` recorded the risk directly. `world-sim`'s `TechNode` and
//! `world-gen` 的 `TechId` 曾是同一套八个变体的两份手工维护副本；
//! rungs, kept in step by hand, so adding a rung on one side, renaming one, or
//! 重排它们会悄悄让生成器与
//! 模拟脱节——而失败会显现为一个错误的世界，而不是一次构建错误。
//! error.
//!
//! 两个名字现在都是单一类型的再导出，该类型声明于
//! `world_domain::tech`。本文件就是那道警报：一旦某个私有副本
//! 再次出现，或线路拼写移动，它就会响。

use world_domain::tech::TechNode;
use world_gen::layers::civilization::{
    DEFAULT_DISCOVERED_COUNT, TECH_TABLE, TECH_THRESHOLDS, TechId, Technology,
};

/// 线路拼写，按阶梯顺序，以文本形式冻结。
///
/// Deliberately *not* derived from the enum: the job of this list is to fail
/// 当枚举改变时也如此，所以它绝不能跟随它。改动一个条目是
/// 一次人类可读的线路格式破坏，必须是一个经过评审的决定。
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

/// 位置作为 `u8`，没有收窄的 `as` 转换。
fn code_of(position: usize) -> u8 {
    u8::try_from(position).expect("the ladder is far shorter than 256 rungs")
}

/// 在编译期检查：默认配方无法发现比实际存在的更多的梯级。
const _: () = assert!(DEFAULT_DISCOVERED_COUNT <= TechId::COUNT);

#[test]
fn tech_id_is_the_domain_type_and_not_a_local_copy() {
    // 单一所有权的编译期证明。如果 `world-gen` 哪天重新声明
    // 它自己的 `enum TechId`，这两个赋值就会停止通过类型检查，
    // 因为两个有相同变体的枚举仍是不同的名义
    // 类型。这正是再导出的全部意义：漂移就是构建错误。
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
    // 合并之前存在的那些拼写已经消失。一个猜测
    // 其中之一的转换器会悄悄写出另一套词汇，所以
    // 它必须无法解析。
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
