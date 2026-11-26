//! 整数水账：土壤桶、产流、蒸散、深层下渗与子流域汇聚。
//!
//! # 为什么误差恒为 0
//!
//! 每一格每天按顺序做四件事，每一步都是**精确的整数加减**，没有任何一处除法会丢水：
//!
//! 1. 产流 = `降雨 × 产流系数 / 1,000,000`（向零取整），余下的部分准备入渗；
//! 2. 入渗部分全部落进土壤桶；
//! 3. 蒸散取 `min(桶内水量, 蒸散目标)`，从桶里扣掉；
//! 4. 桶内超过容量的部分成为深层下渗，从桶里扣掉。
//!
//! 于是 `降雨 = 土壤增量 + 产流 + 蒸散 + 下渗` 在**每一格**精确成立，
//! 全局只是逐格求和，误差自然也是 0。第 1 步的除法余数被显式写回土壤（入渗），
//! 不会凭空消失。
//!
//! 产流写在**降雨**上而不是写在桶里的存量上，这不是实现细节：产流系数的定义就是
//! 「径流 / 降水」，把 0.735 乘在桶内存量上等于换了一个物理量。
//!
//! 量纲：深度用微米，体积用毫升，1 µm × 1 m² = 1 mL，所以「深度 × 面积」
//! 全部走 [`Millilitres::from_depth_and_area`]，本 crate 不再写第二份换算。

// ---------------------------------------------------------------------------
// 网格几何：20 × 50 单元格，以及把 1,000 格聚成 25 块子流域的映射。
//
// 网格形状是**本仓选择**（见 calibration.rs 的 Origin::RepositoryChoice）：
// 20 × 50 格、每格 100 m，合 10 km²。真实流域边界要等 GIS 数据批次。
// ---------------------------------------------------------------------------

use serde::{Deserialize, Serialize};
use world_domain::units::{Micrometres, Millilitres, SquareMetres};

use crate::HydroError;
use crate::calibration::{
    CELL_COUNT, CELL_SIDE_M, COEFFICIENT_DENOMINATOR, GRID_COLUMNS, GRID_ROWS, SUBCATCHMENTS,
};

/// 每块子流域覆盖的行数：50 行 / 5 块 = 10 行。
pub const ROWS_PER_SUBCATCHMENT: usize = GRID_ROWS / 5;

/// 每块子流域覆盖的列数：20 列 / 5 块 = 4 列。
pub const COLUMNS_PER_SUBCATCHMENT: usize = GRID_COLUMNS / 5;

/// 子流域每边的块数（5 × 5 = 25）。
pub const SUBCATCHMENTS_PER_SIDE: usize = 5;

/// 网格上的一个位置，行在前、列在后。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellIndex {
    /// 行号（0 … 49）。
    pub row: usize,
    /// 列号（0 … 19）。
    pub column: usize,
}

impl CellIndex {
    /// 校验并构造一个单元格坐标（构造期校验用）。
    ///
    /// # Errors
    ///
    /// 行列越界时返回 [`HydroError::CellOutOfGrid`]。
    pub fn new(row: usize, column: usize) -> Result<Self, HydroError> {
        if row >= GRID_ROWS || column >= GRID_COLUMNS {
            return Err(HydroError::CellOutOfGrid { row, column });
        }
        Ok(Self { row, column })
    }

    /// 行主序的线性下标：row * 20 + column。
    #[must_use]
    pub const fn linear(self) -> usize {
        self.row * GRID_COLUMNS + self.column
    }

    /// 由线性下标还原坐标。
    ///
    /// # Errors
    ///
    /// 下标越界时返回 [`HydroError::CellOutOfGrid`]。
    pub fn from_linear(index: usize) -> Result<Self, HydroError> {
        if index >= CELL_COUNT {
            return Err(HydroError::CellOutOfGrid {
                row: index / GRID_COLUMNS,
                column: index % GRID_COLUMNS,
            });
        }
        Ok(Self {
            row: index / GRID_COLUMNS,
            column: index % GRID_COLUMNS,
        })
    }

    /// 该格所属子流域（0 … 24）。
    ///
    /// 均匀切块：列落在第 column / 4 块、行落在第 row / 10 块，
    /// 编号 行块 * 5 + 列块。25 块面积完全相同，每块 40 格 = 0.4 km²。
    #[must_use]
    pub const fn subcatchment(self) -> usize {
        (self.row / ROWS_PER_SUBCATCHMENT) * SUBCATCHMENTS_PER_SIDE
            + (self.column / COLUMNS_PER_SUBCATCHMENT)
    }
}

/// 网格几何。本身无状态，只是一个命名空间：全部是常量与迭代器。
#[derive(Debug, Clone, Copy, Default)]
pub struct Grid;

impl Grid {
    /// 列数。
    pub const COLUMNS: usize = GRID_COLUMNS;
    /// 行数。
    pub const ROWS: usize = GRID_ROWS;
    /// 单元格总数。
    pub const CELLS: usize = CELL_COUNT;
    /// 子流域块数。
    pub const SUBCATCHMENTS: usize = SUBCATCHMENTS;

    /// 单个单元格面积：10,000 m²。
    #[must_use]
    pub const fn cell_area() -> SquareMetres {
        SquareMetres::new(CELL_SIDE_M * CELL_SIDE_M)
    }

    /// 整个流域面积：10,000,000 m² = 10 km²。
    #[must_use]
    pub const fn area() -> SquareMetres {
        SquareMetres::new(CELL_COUNT as i64 * CELL_SIDE_M * CELL_SIDE_M)
    }

    /// 一块子流域的面积：0.4 km² = 400,000 m²。
    #[must_use]
    pub const fn subcatchment_area() -> SquareMetres {
        SquareMetres::new(
            (ROWS_PER_SUBCATCHMENT * COLUMNS_PER_SUBCATCHMENT) as i64 * CELL_SIDE_M * CELL_SIDE_M,
        )
    }

    /// 行主序遍历全部 1,000 格。顺序固定，不依赖任何容器遍历序。
    pub fn cells() -> impl Iterator<Item = CellIndex> {
        (0..CELL_COUNT).map(|index| CellIndex {
            row: index / GRID_COLUMNS,
            column: index % GRID_COLUMNS,
        })
    }

    /// 某一块子流域覆盖的 40 格，同样按行主序。
    ///
    /// # Errors
    ///
    /// 编号 ≥ 25 时返回 [`HydroError::UnknownSubcatchment`]。
    pub fn cells_of_subcatchment(
        index: usize,
    ) -> Result<impl Iterator<Item = CellIndex>, HydroError> {
        if index >= SUBCATCHMENTS {
            return Err(HydroError::UnknownSubcatchment { index });
        }
        let first_row = (index / SUBCATCHMENTS_PER_SIDE) * ROWS_PER_SUBCATCHMENT;
        let first_column = (index % SUBCATCHMENTS_PER_SIDE) * COLUMNS_PER_SUBCATCHMENT;
        Ok((0..ROWS_PER_SUBCATCHMENT).flat_map(move |row_offset| {
            (0..COLUMNS_PER_SUBCATCHMENT).map(move |column_offset| CellIndex {
                row: first_row + row_offset,
                column: first_column + column_offset,
            })
        }))
    }
}

/// 产流系数，百万分之一为单位（0.735 = 735,000）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunoffCoefficient(i64);

impl RunoffCoefficient {
    /// 1.0 的系数：降雨全部产流。
    pub const UNITY: Self = Self(COEFFICIENT_DENOMINATOR);

    /// 零点：降雨一点不产流（全部入渗）。
    pub const ZERO: Self = Self(0);

    /// 由 ppm 构造并校验范围。
    ///
    /// # Errors
    ///
    /// 超出 0 … 1,000,000 ppm 时返回 [`HydroError::CoefficientOutOfRange`]。
    pub const fn from_ppm(ppm: i64) -> Result<Self, HydroError> {
        if ppm < 0 || ppm > COEFFICIENT_DENOMINATOR {
            return Err(HydroError::CoefficientOutOfRange { ppm });
        }
        Ok(Self(ppm))
    }

    /// 原始 ppm。
    #[must_use]
    pub const fn ppm(self) -> i64 {
        self.0
    }

    /// 把一段降雨切成 `(产流, 入渗)`，两者之和恒等于输入。
    ///
    /// 产流向零取整；不能整除的余数全部回到入渗，所以不会有水凭空出现或消失。
    #[must_use]
    pub const fn split(self, rainfall: Micrometres) -> (Micrometres, Micrometres) {
        let product = rainfall.get() * self.0;
        let runoff = product / COEFFICIENT_DENOMINATOR;
        let infiltration = rainfall.get() - runoff;
        (Micrometres::new(runoff), Micrometres::new(infiltration))
    }
}

/// 一格在某一天的收支。五个出口之和恒等于降雨。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellFlux {
    /// 当天降雨深度。
    pub rain: Micrometres,
    /// 当天蒸散深度。
    pub evapotranspiration: Micrometres,
    /// 当天深层下渗深度。
    pub deep_percolation: Micrometres,
    /// 当天产流深度。
    pub runoff: Micrometres,
    /// 当天土壤含水量变化（末 − 初）。
    pub soil_delta: Micrometres,
    /// 植被截留深度：本轮恒为 0，字段留着是为了让闭合式能扩展到截留。
    pub interception: Micrometres,
}

impl CellFlux {
    /// 闭合检验：降雨 − (土壤增量 + 产流 + 蒸散 + 下渗 + 截留)。
    ///
    /// 本 crate 里这个值恒为 0；写成函数而不是断言，是为了让测试与报告
    /// 拿到同一个数，而不是各写一份减法。
    #[must_use]
    pub const fn imbalance(self) -> i64 {
        self.rain.get()
            - (self.soil_delta.get()
                + self.runoff.get()
                + self.evapotranspiration.get()
                + self.deep_percolation.get()
                + self.interception.get())
    }
}

/// 10 km² 流域的全部逐格状态。
///
/// # 这段结构是快照格式的一部分（R4 起）
///
/// `Basin` 从 R4 起住在 `WorldState.hydro` 里，所以它的**字段声明顺序就是 postcard
/// 的编码顺序**：先 `capacity_um`，再 `soil_um`。这条顺序一旦发出去就不能再改，
/// 追加字段只能排在末尾，否则旧存档会被按新布局错位解析——**不会报错，只会读出另一个
/// 世界**（见 `crates/world-sim/src/state.rs` 的 `STATE_SCHEMA_VERSION` 与
/// `crates/world-domain/src/version.rs` 的 `SchemaVersion::CURRENT`）。
///
/// `soil_um` 是 1,000 个 `i64` 的位置编码：postcard 把 `Vec` 写成「长度前缀 + 逐元素」，
/// 没有标签也没有分隔符。所以它既不能换成 `BTreeMap`，也不能在中间插入任何字段。
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Basin {
    /// 土壤桶容量（微米）。定标常数，随世界走，因为每个世界的土壤容量可以不同。
    capacity_um: i64,
    /// 逐格土壤含水量（微米），下标与 [`Grid::cells`] 的行主序一致。
    soil_um: Vec<i64>,
}

impl Basin {
    /// 用统一的初始含水量建一个满格流域。
    ///
    /// # Errors
    ///
    /// 容量 ≤ 0，或初始含水量为负 / 超过容量。
    pub fn new(capacity: Micrometres, initial: Micrometres) -> Result<Self, HydroError> {
        if capacity.get() <= 0 {
            return Err(HydroError::NonPositiveCapacity {
                capacity_um: capacity.get(),
            });
        }
        if initial.get() < 0 || initial.get() > capacity.get() {
            return Err(HydroError::InitialSoilAboveCapacity {
                initial_um: initial.get(),
                capacity_um: capacity.get(),
            });
        }
        Ok(Self {
            capacity_um: capacity.get(),
            soil_um: vec![initial.get(); Grid::CELLS],
        })
    }

    /// 用一份**已经存在的**逐格读数建一个流域（快照读回与重放用）。
    ///
    /// 与 [`Basin::new`] 的区别只有输入形状：那里是「统一初始值」，这里是「逐格现值」。
    /// 校验强度一样：格数必须等于网格格数，每格都必须在 `0 … 容量` 之内。
    ///
    /// # Errors
    ///
    /// 格数不对时返回 [`HydroError::SoilCountMismatch`]；容量 ≤ 0 或某格越界时返回
    /// [`HydroError::NonPositiveCapacity`] / [`HydroError::InitialSoilAboveCapacity`]。
    pub fn from_soil(capacity: Micrometres, soil_um: Vec<i64>) -> Result<Self, HydroError> {
        if capacity.get() <= 0 {
            return Err(HydroError::NonPositiveCapacity {
                capacity_um: capacity.get(),
            });
        }
        if soil_um.len() != Grid::CELLS {
            return Err(HydroError::SoilCountMismatch {
                cells: soil_um.len(),
            });
        }
        for &depth in &soil_um {
            if depth < 0 || depth > capacity.get() {
                return Err(HydroError::InitialSoilAboveCapacity {
                    initial_um: depth,
                    capacity_um: capacity.get(),
                });
            }
        }
        Ok(Self {
            capacity_um: capacity.get(),
            soil_um,
        })
    }

    /// 土壤桶容量。
    #[must_use]
    pub const fn capacity(&self) -> Micrometres {
        Micrometres::new(self.capacity_um)
    }

    /// 逐格含水量的只读切片，下标与 [`Grid::cells`] 的行主序一致。
    #[must_use]
    pub fn soils(&self) -> &[i64] {
        &self.soil_um
    }

    /// 某一格的含水量。
    ///
    /// # Errors
    ///
    /// 坐标越界时返回 [`HydroError::CellOutOfGrid`]。
    pub fn soil(&self, cell: CellIndex) -> Result<Micrometres, HydroError> {
        self.soil_um
            .get(cell.linear())
            .copied()
            .map(Micrometres::new)
            .ok_or(HydroError::CellOutOfGrid {
                row: cell.row,
                column: cell.column,
            })
    }

    /// 把某一格的含水量设成指定值（重放、故障注入与测试用）。
    ///
    /// # Errors
    ///
    /// 坐标越界，或取值不在 0 … 容量之内。
    pub fn set_soil(&mut self, cell: CellIndex, depth: Micrometres) -> Result<(), HydroError> {
        if depth.get() < 0 || depth.get() > self.capacity_um {
            return Err(HydroError::InitialSoilAboveCapacity {
                initial_um: depth.get(),
                capacity_um: self.capacity_um,
            });
        }
        let slot = self
            .soil_um
            .get_mut(cell.linear())
            .ok_or(HydroError::CellOutOfGrid {
                row: cell.row,
                column: cell.column,
            })?;
        *slot = depth.get();
        Ok(())
    }

    /// 全部格的含水量之和。
    #[must_use]
    pub fn total_soil(&self) -> Micrometres {
        Micrometres::new(self.soil_um.iter().copied().sum())
    }

    /// 对每一格应用一天：产流、入渗、蒸散、深层下渗。
    ///
    /// `evapotranspiration_target` 是**上限**：土壤里没有那么多水时按实际扣。
    /// 返回逐格收支，下标与 [`Grid::cells`] 的行主序一致。
    ///
    /// # Errors
    ///
    /// 雨量或蒸散目标为负时返回对应错误；整数运算溢出时返回 [`HydroError::Overflow`]。
    pub fn apply_day(
        &mut self,
        rainfall: Micrometres,
        evapotranspiration_target: Micrometres,
        coefficient: RunoffCoefficient,
    ) -> Result<Vec<CellFlux>, HydroError> {
        if rainfall.get() < 0 {
            return Err(HydroError::NegativeRainfall {
                depth_um: rainfall.get(),
            });
        }
        if evapotranspiration_target.get() < 0 {
            return Err(HydroError::NegativeEvapotranspiration {
                depth_um: evapotranspiration_target.get(),
            });
        }
        let (runoff, infiltration) = coefficient.split(rainfall);
        let mut fluxes = Vec::with_capacity(Grid::CELLS);
        for slot in &mut self.soil_um {
            let before = *slot;
            // 1. 入渗全部落桶。
            let after_infiltration =
                before
                    .checked_add(infiltration.get())
                    .ok_or(HydroError::Overflow {
                        context: "降雨入渗",
                    })?;
            // 2. 蒸散：不超过桶内水量。
            let evapotranspiration = after_infiltration.min(evapotranspiration_target.get());
            let after_et = after_infiltration - evapotranspiration;
            // 3. 深层下渗：超过容量的部分。
            let deep_percolation = (after_et - self.capacity_um).max(0);
            let after = after_et - deep_percolation;
            *slot = after;
            fluxes.push(CellFlux {
                rain: rainfall,
                evapotranspiration: Micrometres::new(evapotranspiration),
                deep_percolation: Micrometres::new(deep_percolation),
                runoff,
                soil_delta: Micrometres::new(after - before),
                interception: Micrometres::ZERO,
            });
        }
        Ok(fluxes)
    }

    /// 把逐格产流按 25 块子流域汇总成体积。
    ///
    /// 体积换算只走 [`Millilitres::from_depth_and_area`]，一格一次求和。
    ///
    /// # Errors
    ///
    /// 面积换算溢出或块编号越界时返回对应错误。
    pub fn route_subcatchments(fluxes: &[CellFlux]) -> Result<Vec<Millilitres>, HydroError> {
        let mut volumes = vec![Millilitres::ZERO; Grid::SUBCATCHMENTS];
        for (index, flux) in fluxes.iter().enumerate() {
            let cell = CellIndex::from_linear(index)?;
            let volume = Millilitres::from_depth_and_area(flux.runoff, Grid::cell_area()).ok_or(
                HydroError::Overflow {
                    context: "逐格产流换算体积",
                },
            )?;
            let block = cell.subcatchment();
            let slot = volumes
                .get_mut(block)
                .ok_or(HydroError::UnknownSubcatchment { index: block })?;
            *slot = slot.checked_add(volume).ok_or(HydroError::Overflow {
                context: "子流域汇聚",
            })?;
        }
        Ok(volumes)
    }

    /// 全部逐格收支的各项求和。
    #[must_use]
    pub fn total_flux(fluxes: &[CellFlux]) -> CellFlux {
        let mut total = CellFlux {
            rain: Micrometres::ZERO,
            evapotranspiration: Micrometres::ZERO,
            deep_percolation: Micrometres::ZERO,
            runoff: Micrometres::ZERO,
            soil_delta: Micrometres::ZERO,
            interception: Micrometres::ZERO,
        };
        for flux in fluxes {
            total.rain = Micrometres::new(total.rain.get() + flux.rain.get());
            total.evapotranspiration =
                Micrometres::new(total.evapotranspiration.get() + flux.evapotranspiration.get());
            total.deep_percolation =
                Micrometres::new(total.deep_percolation.get() + flux.deep_percolation.get());
            total.runoff = Micrometres::new(total.runoff.get() + flux.runoff.get());
            total.soil_delta = Micrometres::new(total.soil_delta.get() + flux.soil_delta.get());
            total.interception =
                Micrometres::new(total.interception.get() + flux.interception.get());
        }
        total
    }
}

impl Default for Basin {
    /// 设计默认值建出来的满格流域：容量 150 mm、初始 60 mm（`calibration.rs` 的两条
    /// **设计默认**常数）。
    ///
    /// 为什么 `Default` 落在水文 crate 而不是 `world-sim`：默认值就是那两条校准常数，
    /// 让 `world-sim` 再抄一份等于给同一个数开第二个权威来源。
    fn default() -> Self {
        Self::new(
            Micrometres::new(crate::calibration::SOIL_CAPACITY_UM),
            Micrometres::new(crate::calibration::INITIAL_SOIL_UM),
        )
        .expect("设计默认值在编译期就自洽：容量为正、初始含水量不超过容量")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibration::INITIAL_SOIL_UM;
    use crate::calibration::SOIL_CAPACITY_UM;

    fn basin() -> Basin {
        Basin::new(
            Micrometres::new(SOIL_CAPACITY_UM),
            Micrometres::new(INITIAL_SOIL_UM),
        )
        .expect("设计默认值必须自洽")
    }

    fn coefficient() -> RunoffCoefficient {
        RunoffCoefficient::from_ppm(crate::calibration::ALPTAL_RUNOFF_PPM).expect("0.735 在范围内")
    }

    #[test]
    fn 逐格与全局水账误差都为零() {
        let mut basin = basin();
        let fluxes = basin
            .apply_day(
                Micrometres::new(80_000),
                Micrometres::new(5_000),
                coefficient(),
            )
            .expect("合法输入");
        assert_eq!(fluxes.len(), Grid::CELLS);
        for (index, flux) in fluxes.iter().enumerate() {
            assert_eq!(flux.imbalance(), 0, "第 {index} 格水账不闭合：{flux:?}");
        }
        let total = Basin::total_flux(&fluxes);
        assert_eq!(total.imbalance(), 0, "全局水账不闭合：{total:?}");
        // 全局增量必须等于逐格增量之和，不能只在平均意义上成立。
        let soil_delta = basin.total_soil().get() - (INITIAL_SOIL_UM * Grid::CELLS as i64);
        assert_eq!(total.soil_delta.get(), soil_delta);
    }

    #[test]
    fn 零降雨不产流也不蒸散出水() {
        let mut basin = basin();
        let fluxes = basin
            .apply_day(
                Micrometres::ZERO,
                Micrometres::new(5_000),
                RunoffCoefficient::UNITY,
            )
            .expect("合法输入");
        let total = Basin::total_flux(&fluxes);
        assert_eq!(total.rain.get(), 0);
        assert_eq!(total.runoff.get(), 0);
        assert_eq!(total.imbalance(), 0);
        // 晴天蒸散把土壤从 60 mm 扣到 55 mm。
        assert_eq!(
            basin.total_soil().get(),
            (INITIAL_SOIL_UM - 5_000) * Grid::CELLS as i64
        );
    }

    #[test]
    fn 超过土壤容量的部分全部变成深层下渗() {
        let mut basin = Basin::new(
            Micrometres::new(SOIL_CAPACITY_UM),
            Micrometres::new(140_000),
        )
        .expect("140 mm 未超容量");
        let fluxes = basin
            .apply_day(
                Micrometres::new(80_000),
                Micrometres::ZERO,
                RunoffCoefficient::ZERO,
            )
            .expect("合法输入");
        // 140 + 80 = 220 mm，容量 150 mm，下渗 70 mm。
        for flux in &fluxes {
            assert_eq!(flux.deep_percolation.get(), 70_000);
            assert_eq!(flux.imbalance(), 0);
        }
        for soil in basin.soils() {
            assert_eq!(*soil, SOIL_CAPACITY_UM);
        }
    }

    #[test]
    fn 负降雨与负蒸散被拒绝() {
        let mut basin = basin();
        assert_eq!(
            basin.apply_day(
                Micrometres::new(-1),
                Micrometres::ZERO,
                RunoffCoefficient::UNITY
            ),
            Err(HydroError::NegativeRainfall { depth_um: -1 })
        );
        assert_eq!(
            basin.apply_day(
                Micrometres::ZERO,
                Micrometres::new(-1),
                RunoffCoefficient::UNITY
            ),
            Err(HydroError::NegativeEvapotranspiration { depth_um: -1 })
        );
    }

    #[test]
    fn 系数越界与初始含水量超容都被拒绝() {
        assert_eq!(
            RunoffCoefficient::from_ppm(-1),
            Err(HydroError::CoefficientOutOfRange { ppm: -1 })
        );
        assert_eq!(
            RunoffCoefficient::from_ppm(1_000_001),
            Err(HydroError::CoefficientOutOfRange { ppm: 1_000_001 })
        );
        assert_eq!(
            Basin::new(Micrometres::new(150_000), Micrometres::new(150_001)),
            Err(HydroError::InitialSoilAboveCapacity {
                initial_um: 150_001,
                capacity_um: 150_000,
            })
        );
        assert_eq!(
            Basin::new(Micrometres::ZERO, Micrometres::ZERO),
            Err(HydroError::NonPositiveCapacity { capacity_um: 0 })
        );
    }

    #[test]
    fn 子流域汇聚之和等于全流域折算体积() {
        let mut basin = basin();
        let fluxes = basin
            .apply_day(
                Micrometres::new(80_000),
                Micrometres::new(5_000),
                coefficient(),
            )
            .expect("合法输入");
        let blocks = Basin::route_subcatchments(&fluxes).expect("换算不溢出");
        assert_eq!(blocks.len(), Grid::SUBCATCHMENTS);
        let total_ml: i64 = blocks.iter().map(|volume| volume.get()).sum();
        let expected =
            Millilitres::from_depth_and_area(Micrometres::new(58_800), <Grid as GridArea>::area())
                .expect("换算不溢出");
        assert_eq!(total_ml, expected.get());
        // 每块面积相同、产流相同，所以 25 块体积必须完全相等。
        let first = blocks[0].get();
        assert!(blocks.iter().all(|volume| volume.get() == first));
    }

    /// 让测试里能直接拿到流域面积（`Grid::area` 是关联函数，不能当值传）。
    trait GridArea {
        fn area() -> world_domain::units::SquareMetres;
    }

    impl GridArea for Grid {
        fn area() -> world_domain::units::SquareMetres {
            Grid::area()
        }
    }
}
