//! 地块水土保持措施（R81，设计格 `S6-E4` / `S7-E4`）。
//!
//! R79 的 [`crate::material::Parcel::improved_bp`] 只表达“改良强度”，没有表达
//! “这是什么措施”。本模块给地块加一个**可持久化**的措施标签，先支持两种：
//!
//! * `generic`：R79 旧行为，`P=10_000−improved/2`；
//! * `contour`：等高耕作，`P` 从 1 线性插值到 USDA AH-537 表 13 的坡度分档值。
//!
//! 只登记非 `generic` 的地块；缺省就是 `generic`，所以空表与“所有地块都没设措施”
//! 是同一个世界。措施是状态，不是从改良度猜出来的：同一条 `improved_bp=10_000`
//! 在 `generic` 与 `contour` 下会得到不同的 `P`，重放必须读回。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::EntityId;

use world_hydro::soil::{MAX_PRACTICE_CODE, PRACTICE_CONTOUR_CODE, PRACTICE_GENERIC_CODE};

/// 一个地块的水土保持措施代码。
///
/// 用 `u8` 包装而不是 Rust 枚举：状态经 postcard 序列化，裸整数最稳，
/// 与 [`crate::material::ParcelKind`] 同一套路。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct ParcelPractice(u8);

impl ParcelPractice {
    /// 不设措施：R79 旧行为。
    pub const GENERIC: Self = Self(PRACTICE_GENERIC_CODE);
    /// 等高耕作：P 按坡度表插值。
    pub const CONTOUR: Self = Self(PRACTICE_CONTOUR_CODE);

    /// 全部已实现措施，按 code 升序。
    pub const ALL: [Self; 2] = [Self::GENERIC, Self::CONTOUR];

    /// 从 code 构造；是否认识由 [`Self::is_known`] 判断。
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// 原始 code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }

    /// 是否本版认识的措施。
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 <= MAX_PRACTICE_CODE
    }

    /// 稳定名称，命令与投影用。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self.0 {
            PRACTICE_GENERIC_CODE => "generic",
            PRACTICE_CONTOUR_CODE => "contour",
            _ => "unknown",
        }
    }

    /// 从稳定名称解析。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "generic" => Some(Self::GENERIC),
            "contour" => Some(Self::CONTOUR),
            _ => None,
        }
    }
}

/// 全世界的地块措施账，按地块 id 升序。
///
/// 空表与“所有地块都是 `generic`”是同一个世界；只有非默认措施才登记。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PracticeBook {
    /// 只登记非 `generic` 的地块。
    pub parcels: BTreeMap<EntityId, ParcelPractice>,
}

impl PracticeBook {
    /// 一块地的措施；未登记读作 `generic`。
    #[must_use]
    pub fn practice_of(&self, parcel: EntityId) -> ParcelPractice {
        self.parcels
            .get(&parcel)
            .copied()
            .unwrap_or(ParcelPractice::GENERIC)
    }

    /// 一块地是否登记过非默认措施。
    #[must_use]
    pub fn is_registered(&self, parcel: EntityId) -> bool {
        self.parcels.contains_key(&parcel)
    }

    /// 写入措施；回到 `generic` 时删键。
    ///
    /// 未知 code 不写入并返回 `false`。调用方（applier）在写入前还会再校验一次。
    pub fn set_practice(&mut self, parcel: EntityId, practice: ParcelPractice) -> bool {
        if !practice.is_known() {
            return false;
        }
        if practice == ParcelPractice::GENERIC {
            return self.parcels.remove(&parcel).is_some();
        }
        self.parcels.insert(parcel, practice) != Some(practice)
    }

    /// 登记的地块数（只算非 `generic`）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.parcels.len()
    }

    /// 是否没有任何非默认措施。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parcels.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EntityId, EntityKind};

    fn parcel(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Parcel, counter).expect("parcel id")
    }

    #[test]
    fn missing_parcels_are_generic_and_generic_is_removed() {
        let mut book = PracticeBook::default();
        let id = parcel(1);
        assert_eq!(book.practice_of(id), ParcelPractice::GENERIC);
        assert!(!book.is_registered(id));
        assert!(!book.set_practice(id, ParcelPractice::GENERIC));
        assert!(book.set_practice(id, ParcelPractice::CONTOUR));
        assert_eq!(book.practice_of(id), ParcelPractice::CONTOUR);
        assert!(book.is_registered(id));
        assert_eq!(book.len(), 1);
        assert!(book.set_practice(id, ParcelPractice::GENERIC));
        assert!(!book.is_registered(id));
        assert!(book.is_empty());
    }

    #[test]
    fn unknown_codes_are_not_written() {
        let mut book = PracticeBook::default();
        let id = parcel(2);
        assert!(!book.set_practice(id, ParcelPractice::new(2)));
        assert!(book.is_empty());
        assert!(!ParcelPractice::new(2).is_known());
        assert_eq!(ParcelPractice::new(2).as_str(), "unknown");
    }

    #[test]
    fn names_round_trip() {
        for practice in ParcelPractice::ALL {
            assert_eq!(ParcelPractice::from_name(practice.as_str()), Some(practice));
        }
        assert_eq!(ParcelPractice::from_name("terrace"), None);
    }
}
