//! 64 卦 → 世界配方的映射金样（生成物，勿手改）。
//!
//! 期望值来自旧实现 oracle（见 `fate-engine/tests/ported_vectors.rs` 的说明），
//! `f64` 期望值以**位模式**保存，因此「1 ulp 差异」也会被抓到。

use world_gen::config::{Archetype, Determinism, ZoomLevel};
use world_gen::hexagram::{
    HEXAGRAM_ARCHETYPE_OVERRIDE, HEXAGRAM_COUNT, HexagramFacts, TRIGRAM_PROFILES, from_hexagram,
};

#[derive(Clone, Copy)]
struct Row {
    index: u8,
    archetype: Archetype,
    abundance: f64,
    abundance_bits: u64,
    has_magic_essence: bool,
    mana_conductivity: f64,
    mana_bits: u64,
    determinism: Determinism,
    fate_anchors: bool,
    narrative_zoom: ZoomLevel,
}

const ROWS: [Row; 64] = [
    // 1 乾为天（上乾 下乾）
    Row {
        index: 1,
        archetype: Archetype::ScienceFiction,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 2 坤为地（上坤 下坤）
    Row {
        index: 2,
        archetype: Archetype::RealisticEarth,
        abundance: 1.5999999999999999,
        abundance_bits: 0x3ff9999999999999,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 3 水雷屯（上坎 下震）
    Row {
        index: 3,
        archetype: Archetype::DyingEarth,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 4 山水蒙（上艮 下坎）
    Row {
        index: 4,
        archetype: Archetype::JungleWorld,
        abundance: 0.8999999999999999,
        abundance_bits: 0x3feccccccccccccc,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 5 水天需（上坎 下乾）
    Row {
        index: 5,
        archetype: Archetype::OceanWorld,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 6 天水讼（上乾 下坎）
    Row {
        index: 6,
        archetype: Archetype::ScienceFiction,
        abundance: 1.3,
        abundance_bits: 0x3ff4cccccccccccd,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 7 地水师（上坤 下坎）
    Row {
        index: 7,
        archetype: Archetype::RealisticEarth,
        abundance: 1.7,
        abundance_bits: 0x3ffb333333333333,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 8 水地比（上坎 下坤）
    Row {
        index: 8,
        archetype: Archetype::OceanWorld,
        abundance: 1.2,
        abundance_bits: 0x3ff3333333333333,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 9 风天小畜（上巽 下乾）
    Row {
        index: 9,
        archetype: Archetype::DesertWorld,
        abundance: 0.6000000000000001,
        abundance_bits: 0x3fe3333333333334,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 10 天泽履（上乾 下兑）
    Row {
        index: 10,
        archetype: Archetype::ScienceFiction,
        abundance: 1.3499999999999999,
        abundance_bits: 0x3ff5999999999999,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 11 地天泰（上坤 下乾）
    Row {
        index: 11,
        archetype: Archetype::RealisticEarth,
        abundance: 1.4999999999999998,
        abundance_bits: 0x3ff7ffffffffffff,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 12 天地否（上乾 下坤）
    Row {
        index: 12,
        archetype: Archetype::DyingEarth,
        abundance: 1.2,
        abundance_bits: 0x3ff3333333333333,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 13 天火同人（上乾 下离）
    Row {
        index: 13,
        archetype: Archetype::ScienceFiction,
        abundance: 0.9,
        abundance_bits: 0x3feccccccccccccd,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 14 火天大有（上离 下乾）
    Row {
        index: 14,
        archetype: Archetype::BinaryStar,
        abundance: 0.9000000000000001,
        abundance_bits: 0x3fecccccccccccce,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 15 地山谦（上坤 下艮）
    Row {
        index: 15,
        archetype: Archetype::RealisticEarth,
        abundance: 1.45,
        abundance_bits: 0x3ff7333333333333,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 16 雷地豫（上震 下坤）
    Row {
        index: 16,
        archetype: Archetype::JungleWorld,
        abundance: 1.4,
        abundance_bits: 0x3ff6666666666666,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 17 泽雷随（上兑 下震）
    Row {
        index: 17,
        archetype: Archetype::HighFantasy,
        abundance: 1.4000000000000001,
        abundance_bits: 0x3ff6666666666667,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 18 山风蛊（上艮 下巽）
    Row {
        index: 18,
        archetype: Archetype::IceWorld,
        abundance: 0.7,
        abundance_bits: 0x3fe6666666666666,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 19 地泽临（上坤 下兑）
    Row {
        index: 19,
        archetype: Archetype::RealisticEarth,
        abundance: 1.7499999999999998,
        abundance_bits: 0x3ffbffffffffffff,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 20 风地观（上巽 下坤）
    Row {
        index: 20,
        archetype: Archetype::DesertWorld,
        abundance: 0.7,
        abundance_bits: 0x3fe6666666666666,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 21 火雷噬嗑（上离 下震）
    Row {
        index: 21,
        archetype: Archetype::BinaryStar,
        abundance: 0.9,
        abundance_bits: 0x3feccccccccccccd,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 22 山火贲（上艮 下离）
    Row {
        index: 22,
        archetype: Archetype::IceWorld,
        abundance: 0.5,
        abundance_bits: 0x3fe0000000000000,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 23 山地剥（上艮 下坤）
    Row {
        index: 23,
        archetype: Archetype::DesertWorld,
        abundance: 0.8,
        abundance_bits: 0x3fe999999999999a,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 24 地雷复（上坤 下震）
    Row {
        index: 24,
        archetype: Archetype::JungleWorld,
        abundance: 1.5,
        abundance_bits: 0x3ff8000000000000,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 25 天雷无妄（上乾 下震）
    Row {
        index: 25,
        archetype: Archetype::ScienceFiction,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 26 山天大畜（上艮 下乾）
    Row {
        index: 26,
        archetype: Archetype::IceWorld,
        abundance: 0.7,
        abundance_bits: 0x3fe6666666666666,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 27 山雷颐（上艮 下震）
    Row {
        index: 27,
        archetype: Archetype::IceWorld,
        abundance: 0.7,
        abundance_bits: 0x3fe6666666666666,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 28 泽风大过（上兑 下巽）
    Row {
        index: 28,
        archetype: Archetype::HighFantasy,
        abundance: 1.4,
        abundance_bits: 0x3ff6666666666666,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 29 坎为水（上坎 下坎）
    Row {
        index: 29,
        archetype: Archetype::OceanWorld,
        abundance: 1.3,
        abundance_bits: 0x3ff4cccccccccccd,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 30 离为火（上离 下离）
    Row {
        index: 30,
        archetype: Archetype::BinaryStar,
        abundance: 0.7000000000000001,
        abundance_bits: 0x3fe6666666666667,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 31 泽山咸（上兑 下艮）
    Row {
        index: 31,
        archetype: Archetype::HighFantasy,
        abundance: 1.35,
        abundance_bits: 0x3ff599999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 32 雷风恒（上震 下巽）
    Row {
        index: 32,
        archetype: Archetype::JungleWorld,
        abundance: 1.2999999999999998,
        abundance_bits: 0x3ff4cccccccccccc,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 33 天山遁（上乾 下艮）
    Row {
        index: 33,
        archetype: Archetype::ScienceFiction,
        abundance: 1.05,
        abundance_bits: 0x3ff0cccccccccccd,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 34 雷天大壮（上震 下乾）
    Row {
        index: 34,
        archetype: Archetype::JungleWorld,
        abundance: 1.2999999999999998,
        abundance_bits: 0x3ff4cccccccccccc,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 35 火地晋（上离 下坤）
    Row {
        index: 35,
        archetype: Archetype::BinaryStar,
        abundance: 1.0,
        abundance_bits: 0x3ff0000000000000,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 36 地火明夷（上坤 下离）
    Row {
        index: 36,
        archetype: Archetype::RealisticEarth,
        abundance: 1.2999999999999998,
        abundance_bits: 0x3ff4cccccccccccc,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 37 风火家人（上巽 下离）
    Row {
        index: 37,
        archetype: Archetype::DesertWorld,
        abundance: 0.4,
        abundance_bits: 0x3fd999999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 38 火泽睽（上离 下兑）
    Row {
        index: 38,
        archetype: Archetype::BinaryStar,
        abundance: 1.1500000000000001,
        abundance_bits: 0x3ff2666666666667,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 39 水山蹇（上坎 下艮）
    Row {
        index: 39,
        archetype: Archetype::OceanWorld,
        abundance: 1.05,
        abundance_bits: 0x3ff0cccccccccccd,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 40 雷水解（上震 下坎）
    Row {
        index: 40,
        archetype: Archetype::JungleWorld,
        abundance: 1.5,
        abundance_bits: 0x3ff8000000000000,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 41 山泽损（上艮 下兑）
    Row {
        index: 41,
        archetype: Archetype::IceWorld,
        abundance: 0.95,
        abundance_bits: 0x3fee666666666666,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 42 风雷益（上巽 下震）
    Row {
        index: 42,
        archetype: Archetype::DesertWorld,
        abundance: 0.6,
        abundance_bits: 0x3fe3333333333333,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 43 泽天夬（上兑 下乾）
    Row {
        index: 43,
        archetype: Archetype::HighFantasy,
        abundance: 1.4,
        abundance_bits: 0x3ff6666666666666,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 44 天风姤（上乾 下巽）
    Row {
        index: 44,
        archetype: Archetype::ScienceFiction,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 45 泽地萃（上兑 下坤）
    Row {
        index: 45,
        archetype: Archetype::HighFantasy,
        abundance: 1.5,
        abundance_bits: 0x3ff8000000000000,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 46 地风升（上坤 下巽）
    Row {
        index: 46,
        archetype: Archetype::RealisticEarth,
        abundance: 1.4999999999999998,
        abundance_bits: 0x3ff7ffffffffffff,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 47 泽水困（上兑 下坎）
    Row {
        index: 47,
        archetype: Archetype::HighFantasy,
        abundance: 1.6,
        abundance_bits: 0x3ff999999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 48 水风井（上坎 下巽）
    Row {
        index: 48,
        archetype: Archetype::OceanWorld,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 49 泽火革（上兑 下离）
    Row {
        index: 49,
        archetype: Archetype::DyingEarth,
        abundance: 1.2,
        abundance_bits: 0x3ff3333333333333,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 50 火风鼎（上离 下巽）
    Row {
        index: 50,
        archetype: Archetype::HighFantasy,
        abundance: 0.9000000000000001,
        abundance_bits: 0x3fecccccccccccce,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 51 震为雷（上震 下震）
    Row {
        index: 51,
        archetype: Archetype::JungleWorld,
        abundance: 1.3,
        abundance_bits: 0x3ff4cccccccccccd,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 52 艮为山（上艮 下艮）
    Row {
        index: 52,
        archetype: Archetype::IceWorld,
        abundance: 0.65,
        abundance_bits: 0x3fe4cccccccccccd,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::FateAnchored,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 53 风山渐（上巽 下艮）
    Row {
        index: 53,
        archetype: Archetype::DesertWorld,
        abundance: 0.55,
        abundance_bits: 0x3fe199999999999a,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 54 雷泽归妹（上震 下兑）
    Row {
        index: 54,
        archetype: Archetype::JungleWorld,
        abundance: 1.5499999999999998,
        abundance_bits: 0x3ff8cccccccccccc,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 55 雷火丰（上震 下离）
    Row {
        index: 55,
        archetype: Archetype::JungleWorld,
        abundance: 1.0999999999999999,
        abundance_bits: 0x3ff1999999999999,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 56 火山旅（上离 下艮）
    Row {
        index: 56,
        archetype: Archetype::BinaryStar,
        abundance: 0.8500000000000001,
        abundance_bits: 0x3feb333333333334,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
    // 57 巽为风（上巽 下巽）
    Row {
        index: 57,
        archetype: Archetype::DesertWorld,
        abundance: 0.6000000000000001,
        abundance_bits: 0x3fe3333333333334,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 58 兑为泽（上兑 下兑）
    Row {
        index: 58,
        archetype: Archetype::HighFantasy,
        abundance: 1.65,
        abundance_bits: 0x3ffa666666666666,
        has_magic_essence: true,
        mana_conductivity: 0.6,
        mana_bits: 0x3fe3333333333333,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 59 风水涣（上巽 下坎）
    Row {
        index: 59,
        archetype: Archetype::DesertWorld,
        abundance: 0.8,
        abundance_bits: 0x3fe999999999999a,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 60 水泽节（上坎 下兑）
    Row {
        index: 60,
        archetype: Archetype::OceanWorld,
        abundance: 1.3499999999999999,
        abundance_bits: 0x3ff5999999999999,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 61 风泽中孚（上巽 下兑）
    Row {
        index: 61,
        archetype: Archetype::DesertWorld,
        abundance: 0.8500000000000001,
        abundance_bits: 0x3feb333333333334,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Global,
    },
    // 62 雷山小过（上震 下艮）
    Row {
        index: 62,
        archetype: Archetype::JungleWorld,
        abundance: 1.25,
        abundance_bits: 0x3ff4000000000000,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 63 水火既济（上坎 下离）
    Row {
        index: 63,
        archetype: Archetype::RealisticEarth,
        abundance: 0.9,
        abundance_bits: 0x3feccccccccccccd,
        has_magic_essence: true,
        mana_conductivity: 0.35,
        mana_bits: 0x3fd6666666666666,
        determinism: Determinism::Strict,
        fate_anchors: true,
        narrative_zoom: ZoomLevel::Regional,
    },
    // 64 火水未济（上离 下坎）
    Row {
        index: 64,
        archetype: Archetype::ScienceFiction,
        abundance: 1.1,
        abundance_bits: 0x3ff199999999999a,
        has_magic_essence: false,
        mana_conductivity: 0.0,
        mana_bits: 0x0,
        determinism: Determinism::Statistical,
        fate_anchors: false,
        narrative_zoom: ZoomLevel::Global,
    },
];

/// 由卦序取出该卦的六爻阴阳（由旧表的上下卦推回，仅供映射测试使用）。
fn lines_of(index: u8) -> [bool; 6] {
    let (upper, lower) = world_gen::hexagram::HEXAGRAM_TRIGRAMS[(index - 1) as usize];
    let trigram_lines =
        |trigram: u8| -> [bool; 3] { [trigram & 1 != 0, trigram & 2 != 0, trigram & 4 != 0] };
    let lo = trigram_lines(lower);
    let hi = trigram_lines(upper);
    [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
}

fn facts(index: u8) -> HexagramFacts {
    HexagramFacts::new(7, index, lines_of(index))
}

#[test]
fn every_hexagram_maps_like_the_legacy_table() {
    for row in &ROWS {
        let recipe = from_hexagram(facts(row.index)).expect("合法卦序必须成功");
        assert_eq!(recipe.archetype, row.archetype, "卦 {} 的原型", row.index);
        assert_eq!(
            recipe.resource_abundance,
            Some(f64::from_bits(row.abundance_bits)),
            "卦 {} 的资源丰裕度（位模式 {:#x}，十进制 {}）",
            row.index,
            row.abundance_bits,
            row.abundance
        );
        let meta = recipe.meta_physics.expect("元物理必须被覆写");
        assert_eq!(
            meta.has_magic_essence,
            Some(row.has_magic_essence),
            "卦 {} 的灵气存在性",
            row.index
        );
        assert_eq!(
            meta.mana_conductivity.map(f64::to_bits),
            Some(row.mana_bits),
            "卦 {} 的灵气导率（{}）",
            row.index,
            row.mana_conductivity
        );
        assert_eq!(
            meta.determinism,
            Some(row.determinism),
            "卦 {} 的天道秩序",
            row.index
        );
        assert_eq!(
            meta.fate_anchors,
            Some(row.fate_anchors),
            "卦 {} 的命运锚点",
            row.index
        );
        assert_eq!(
            recipe.narrative_zoom,
            Some(row.narrative_zoom),
            "卦 {} 的叙事规模",
            row.index
        );
        assert_eq!(recipe.allow_sapient, Some(true));
    }
}

#[test]
fn abundance_bits_are_exact_not_approximate() {
    for row in &ROWS {
        let recipe = from_hexagram(facts(row.index)).expect("合法卦序必须成功");
        let actual = recipe.resource_abundance.expect("丰裕度必须被设置");
        assert_eq!(
            actual.to_bits(),
            row.abundance_bits,
            "卦 {} 的丰裕度必须逐位一致（actual {} vs expected {}）",
            row.index,
            actual,
            row.abundance
        );
    }
}

#[test]
fn archetype_distribution_is_nine_reachable_presets() {
    // 分布必须由 from_hexagram 的**实际输出**统计，否则改坏查表也测不出来。
    let mut counts: Vec<(Archetype, usize)> = Vec::new();
    for index in 1u8..=HEXAGRAM_COUNT {
        let recipe = from_hexagram(facts(index)).expect("合法卦序必须成功");
        let archetype = recipe.archetype;
        match counts.iter_mut().find(|(a, _)| *a == archetype) {
            Some((_, n)) => *n += 1,
            None => counts.push((archetype, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut expected: Vec<(Archetype, usize)> = vec![
        (Archetype::JungleWorld, 10),
        (Archetype::DesertWorld, 9),
        (Archetype::HighFantasy, 8),
        (Archetype::RealisticEarth, 8),
        (Archetype::ScienceFiction, 8),
        (Archetype::BinaryStar, 6),
        (Archetype::IceWorld, 6),
        (Archetype::OceanWorld, 6),
        (Archetype::DyingEarth, 3),
    ];
    expected.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    assert_eq!(counts, expected, "64 卦 → 原型的分布必须与旧 oracle 一致");
    assert_eq!(counts.iter().map(|(_, n)| n).sum::<usize>(), 64);
    assert_eq!(counts.len(), 9, "只有 9 个原型可达");
}

#[test]
fn low_fantasy_and_custom_are_unreachable() {
    for row in &ROWS {
        assert_ne!(
            row.archetype,
            Archetype::LowFantasy,
            "卦 {} 落到了 low_fantasy",
            row.index
        );
        assert_ne!(
            row.archetype,
            Archetype::Custom,
            "卦 {} 落到了 custom",
            row.index
        );
        let archetype = from_hexagram(facts(row.index))
            .expect("合法卦序必须成功")
            .archetype;
        assert!(
            !matches!(archetype, Archetype::LowFantasy | Archetype::Custom),
            "卦 {} 的实际输出落到了 {}",
            row.index,
            archetype.as_str()
        );
    }
    assert!(
        !HEXAGRAM_ARCHETYPE_OVERRIDE
            .iter()
            .flatten()
            .any(|a| matches!(a, Archetype::LowFantasy | Archetype::Custom))
    );
    assert!(
        !TRIGRAM_PROFILES
            .iter()
            .any(|p| matches!(p.archetype, Archetype::LowFantasy | Archetype::Custom))
    );
}
