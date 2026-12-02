//! 耕地表土的持久化存量（R78，设计格 `S6-E4` / `S7-E4`）。
//!
//! R48/R77 的 USLE 只算“这一年冲走多少”，没有“这块地还剩多厚”。本模块只做一件事：
//! 给每个区域记一个耕地表土厚度，供 [`crate::systems::soil_system`] 在年边界扣减、
//! 供 `farming_system` 折减收成。厚度是**状态**，不是气候的纯函数；缺省读作
//! [`world_hydro::soil::INITIAL_TOPSOIL_MM_X100`]。
//!
//! 单位与边界都沿用 `world_hydro::soil`：厚度用 `0.01 mm`，初始/上限 30,000，
//! 折产阈值 20,000→5,000。这里不复制数学，只保存一个整数。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::EntityId;

/// 一个区域的耕地表土。
///
/// 只存厚度；累计侵蚀量由
/// [`world_hydro::soil::cumulative_topsoil_loss_t_per_ha_x100`] 从厚度反算，
/// 不另存第二本账。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoilCell {
    /// 耕地表土厚度，`0.01 mm`；`30_000` = 300.00 mm。
    pub topsoil_mm_x100: i32,
}

/// 全世界的耕地表土账，按区域 id 升序。
///
/// 空段与“所有区域都还是初始表土”是同一个世界：只有被侵蚀过的区域才登记。
/// 这样默认世界在第一个世界年之前不会多出一堆等于初始值的键。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SoilBook {
    /// 只登记被侵蚀过的区域。
    pub regions: BTreeMap<EntityId, SoilCell>,
}

impl SoilBook {
    /// 一个区域的当前表土厚度；未登记读作初始厚度。
    #[must_use]
    pub fn depth_of(&self, region: EntityId) -> i32 {
        self.regions
            .get(&region)
            .map_or(world_hydro::soil::INITIAL_TOPSOIL_MM_X100, |cell| {
                cell.topsoil_mm_x100
            })
    }

    /// 一个区域是否已经登记过表土。
    #[must_use]
    pub fn is_registered(&self, region: EntityId) -> bool {
        self.regions.contains_key(&region)
    }

    /// 由厚度反算的累计侵蚀量，`0.01 t/(ha·yr)`。
    #[must_use]
    pub fn cumulative_loss_t_per_ha_x100(&self, region: EntityId) -> i64 {
        world_hydro::soil::cumulative_topsoil_loss_t_per_ha_x100(self.depth_of(region))
    }

    /// 当前厚度对应的产量折减，基点。
    #[must_use]
    pub fn depth_factor_bp(&self, region: EntityId) -> i32 {
        world_hydro::soil::topsoil_depth_factor_bp(self.depth_of(region))
    }

    /// 写入一个区域的厚度；回到初始值时删键。
    ///
    /// 返回值表示账是否发生了变化。调用方负责先把厚度夹到合法范围；
    /// applier 在写入前还会再校验一次。
    pub fn set_depth(&mut self, region: EntityId, topsoil_mm_x100: i32) -> bool {
        if topsoil_mm_x100 >= world_hydro::soil::INITIAL_TOPSOIL_MM_X100 {
            return self.regions.remove(&region).is_some();
        }
        let cell = SoilCell { topsoil_mm_x100 };
        self.regions.insert(region, cell) != Some(cell)
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind};

    use super::*;

    fn region() -> EntityId {
        EntityId::from_parts(EntityKind::Region, 1).expect("region id")
    }

    #[test]
    fn an_empty_book_reads_as_the_initial_depth() {
        let book = SoilBook::default();
        assert!(!book.is_registered(region()));
        assert_eq!(
            book.depth_of(region()),
            world_hydro::soil::INITIAL_TOPSOIL_MM_X100
        );
        assert_eq!(book.cumulative_loss_t_per_ha_x100(region()), 0);
        assert_eq!(book.depth_factor_bp(region()), 10_000);
    }

    #[test]
    fn setting_the_initial_depth_removes_the_key() {
        let mut book = SoilBook::default();
        assert!(book.set_depth(region(), 20_000));
        assert!(!book.set_depth(region(), 20_000), "第二次同值不该算变化");
        assert!(book.is_registered(region()));
        assert!(book.set_depth(region(), 30_000), "回到初始值要删键");
        assert!(!book.is_registered(region()));
    }

    #[test]
    fn a_thinner_cell_reports_more_loss_and_less_yield() {
        let mut book = SoilBook::default();
        assert!(book.set_depth(region(), 12_500));
        assert_eq!(book.depth_of(region()), 12_500);
        assert_eq!(book.cumulative_loss_t_per_ha_x100(region()), 227_500);
        assert_eq!(book.depth_factor_bp(region()), 5_000);
    }
}
