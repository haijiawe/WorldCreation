//! 物质层：地块、建筑、田块、畜群、矿脉与载具。
//!
//! 数据全部来自 [`WorldState::material`]：七张 BTreeMap<EntityId, …> 加一份内置目录。
//! 与地理层一样，「按 id 升序」不需要排序，直接按 map 的迭代序输出；真正要算的是聚合。
//!
//! # 两种粒度
//!
//! 这一层给两份汇总行，粒度分别对齐既有读模型：
//!
//! * [`RegionMaterialRow`] 对齐 [`super::geography::RegionRow`]——一个 region 有多少地块、
//!   多少建筑、多少头牲畜；
//! * [`LocationMaterialRow`] 对齐 [`super::geography::LocationRow`]——地图把物质计数叠在
//!   地点圆点上时，按 `location` 字段 join 即可，不必自己求和。
//!
//! 两份汇总都只对**状态里存在的** region/location 出行；挂在不存在的 location 上的记录
//! （存档比当前构建新，或生成器中途写坏）不会凭空造出一行地点，但它们**照常计入**各明细表
//! 与 [`MaterialView`] 的总量——丢数据比多一行更糟。
//!
//! # 明细六表
//!
//! 地块按用途、建筑按作品、田块按作物、畜群按品种、矿脉按货、载具按作品，各一张表，行序
//! 都按 code 升序。未知 code（存档里出现比当前构建更新的 id）给 "unknown-<code>" 而不是
//! panic，与 [`super::economy`] 里 good_name 的处理一致。
//!
//! 平均生长基点、平均体况、平均完好度都是**算术平均、四舍五入**（i32），样本为零时给
//! 0：一行都没有的分类根本不会出现在表里，所以 0 只可能来自真实的零值。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EntityId;
use world_sim::state::{Catalog, GoodId, WorldState};

use crate::views::display_name;

/// 一个 region 的物质存量。
///
/// `location_count` 与 [`super::geography::RegionRow::location_count`] 同义：落在这一
/// region 里、且确实存在于 physical.locations 的地点数量。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RegionMaterialRow {
    /// region 的 base32 id。
    pub region: String,
    /// region 名，来自状态本身。
    pub region_name: String,
    /// 这一 region 里有多少 location。
    pub location_count: u32,
    /// 地块数量。
    pub parcel_count: u32,
    /// 地块面积合计，基点。
    pub parcel_area_bp: i64,
    /// 建筑数量（含未落成的）。
    pub structure_count: u32,
    /// 已落成的建筑数量。
    pub built_structure_count: u32,
    /// 田块数量。
    pub field_count: u32,
    /// 田块面积合计，基点。
    pub field_area_bp: i64,
    /// 畜群数量（不是头数）。
    pub herd_count: u32,
    /// 牲畜总头数。
    pub head_count: u32,
    /// 矿脉数量。
    pub deposit_count: u32,
    /// 矿脉剩余可采量合计，单位克。
    pub deposit_remaining_g: i64,
    /// 载具数量。
    pub vehicle_count: u32,
    /// 载具当前载重合计，单位克。
    pub vehicle_load_g: i64,
}

/// 一个 location 的物质存量，字段含义与 [`RegionMaterialRow`] 相同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct LocationMaterialRow {
    /// location 的 base32 id。
    pub location: String,
    /// location 名；状态里没有这个名字时是空串。
    pub location_name: String,
    /// 所属 region 的 base32 id。
    pub region: String,
    /// 所属 region 的名字；查不到时是空串。
    pub region_name: String,
    /// 地块数量。
    pub parcel_count: u32,
    /// 地块面积合计，基点。
    pub parcel_area_bp: i64,
    /// 建筑数量（含未落成的）。
    pub structure_count: u32,
    /// 已落成的建筑数量。
    pub built_structure_count: u32,
    /// 田块数量。
    pub field_count: u32,
    /// 田块面积合计，基点。
    pub field_area_bp: i64,
    /// 畜群数量（不是头数）。
    pub herd_count: u32,
    /// 牲畜总头数。
    pub head_count: u32,
    /// 矿脉数量。
    pub deposit_count: u32,
    /// 矿脉剩余可采量合计，单位克。
    pub deposit_remaining_g: i64,
    /// 载具数量。
    pub vehicle_count: u32,
    /// 载具当前载重合计，单位克。
    pub vehicle_load_g: i64,
    /// 这一地点里的建筑按作品分组，只统计本地点。
    ///
    /// 与 [`MaterialView::structures`] 是同一套行、同一套 code，差别只在范围：
    /// 那张表是全世界，这里只算落在本地点上的建筑。行序按 work 升序。
    pub structure_groups: Vec<StructureWorkRow>,
    /// 这一地点里的田块按作物分组，只统计本地点；行序按 crop 升序。
    pub field_groups: Vec<FieldCropRow>,
    /// 这一地点里的畜群按品种分组，只统计本地点；行序按 breed 升序。
    pub herd_groups: Vec<HerdBreedRow>,
    /// 这一地点里的器物逐件明细（JOB-0109）。
    ///
    /// 上面的计数字段是按种类折起来的，看不出「哪一件」。这里把每一件都列出来，
    /// 好让界面拿 `entity_id` 去查它的履历。顺序固定为 地块 → 建筑 → 田块 →
    /// 畜群 → 矿脉 → 载具，同种之内按 id 升序。
    pub entities: Vec<MaterialEntityRow>,
}

/// 物质层里一件器物的单行明细（JOB-0109）。
///
/// 这一行只回答「这里有一件什么、它现在怎么样」。它经历过什么不在这里，
/// 要拿 `entity_id` 去履历读口查——两件事分开，是因为这里读的是状态，
/// 那里读的是日志，取不到的理由不一样。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MaterialEntityRow {
    /// 实体的 base32 id，可直接拿去查履历。
    pub entity_id: String,
    /// 实体的机器码种类：parcel / structure / field / herd / deposit / vehicle。
    pub entity_kind: String,
    /// 实体种类的中文名：地块 / 建筑 / 田块 / 畜群 / 矿脉 / 载具。
    pub entity_kind_name: String,
    /// 这一件的标签：地块用途名、作品名、作物名、品种名或货名。
    ///
    /// 目录里查不到时退回稳定 code（`unknown-<id>`），不编一个名字出来。
    pub label: String,
    /// 一句中文现状：已落成、施工中 30.0%、生长 65.0%、12 头、剩 500 克……
    pub note: String,
    /// 这一件属于哪一组，取值与同一条地点行里的分组表对齐。
    ///
    /// 地块填用途码（`ParcelKind` 的持久 code），建筑与载具填作品 id，
    /// 田块填作物 id，畜群填品种 id，矿脉填货号。界面拿它把分组行
    /// （`structure_groups` / `field_groups` / `herd_groups` 里的一行）
    /// 展开成组内的个体，所以这里必须与那些行上的 `work` / `crop` /
    /// `breed` 逐字相同，不能另立一套编号。
    pub group_code: u16,
}

/// 一种用途的地块合计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ParcelKindRow {
    /// 用途 code，与 ParcelKind 的持久 code 一致（0 宅地 … 5 水面）。
    pub kind_code: u8,
    /// 稳定用途名（urban/arable/…）；未知 code 给 "unknown"。
    pub kind: String,
    /// 这种用途的地块数量。
    pub parcel_count: u32,
    /// 这种用途的面积合计，基点。
    pub area_bp: i64,
}

/// 一种作品（work）的建筑合计，按是否落成拆开。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct StructureWorkRow {
    /// 作品 id，指向 Catalog.works。
    pub work: u16,
    /// 作品的稳定 code（hut/house/…）；目录里没有时给 "unknown-<id>"。
    pub code: String,
    /// 作品中文名；目录里没有时是空串。
    pub name_zh: String,
    /// 作品类别（dwelling/building/vehicle）；目录里没有时是空串。
    pub kind: String,
    /// 这种作品的建筑数量。
    pub structure_count: u32,
    /// 其中已落成的数量。
    pub built_count: u32,
    /// 其中还在施工的数量。
    pub building_count: u32,
}

/// 一种作物的田块合计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FieldCropRow {
    /// 作物 id，指向 Catalog.crops。
    pub crop: u16,
    /// 作物的稳定 code（wheat/rice/…）；目录里没有时给 "unknown-<id>"。
    pub code: String,
    /// 作物中文名；目录里没有时是空串。
    pub name_zh: String,
    /// 种这种作物的田块数量。
    pub field_count: u32,
    /// 这些田块的面积合计，基点。
    pub area_bp: i64,
    /// 平均生长进度，基点（0 未播种 … 10000 成熟）。
    pub average_growth_bp: i32,
    /// 这些田块累计收割次数之和。
    pub harvests_total: u32,
}

/// 一个品种的畜群合计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HerdBreedRow {
    /// 品种 id，指向 Catalog.breeds。
    pub breed: u16,
    /// 品种的稳定 code（cattle/sheep/…）；目录里没有时给 "unknown-<id>"。
    pub code: String,
    /// 品种中文名；目录里没有时是空串。
    pub name_zh: String,
    /// 这一品种的畜群数量（不是头数）。
    pub herd_count: u32,
    /// 这一品种的总头数。
    pub head_count: u32,
    /// 平均体况，基点。
    pub average_condition_bp: i32,
}

/// 一种货的矿脉合计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DepositGoodRow {
    /// 货的持久 code，与 GoodId 一致。
    pub good: u16,
    /// 货的稳定名；目录里没有时给 "unknown-<code>"。
    pub code: String,
    /// 货的中文名；目录里没有时是空串。
    pub name_zh: String,
    /// 这种货的矿脉数量。
    pub deposit_count: u32,
    /// 剩余可采量合计，单位克（reserve_g - mined_g，饱和到 0）。
    pub remaining_g: i64,
    /// 已经采出的量合计，单位克。
    pub mined_g: i64,
}

/// 一种作品的载具合计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct VehicleWorkRow {
    /// 作品 id，指向 Catalog.works 里 kind == "vehicle" 的那几条。
    pub work: u16,
    /// 作品的稳定 code（cart/boat/aeroplane）；目录里没有时给 "unknown-<id>"。
    pub code: String,
    /// 作品中文名；目录里没有时是空串。
    pub name_zh: String,
    /// 载具数量。
    pub vehicle_count: u32,
    /// 当前载重合计，单位克（各载具 load_g() 之和）。
    pub load_g: i64,
    /// 平均完好度，基点。
    pub average_condition_bp: i32,
}

/// 物质层的完整视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MaterialView {
    /// 按 region 汇总，按 region id 升序。
    pub regions: Vec<RegionMaterialRow>,
    /// 按 location 汇总，按 location id 升序。
    pub locations: Vec<LocationMaterialRow>,
    /// 地块按用途分组，按 kind code 升序。
    pub parcels: Vec<ParcelKindRow>,
    /// 建筑按作品分组，按 work id 升序。
    pub structures: Vec<StructureWorkRow>,
    /// 田块按作物分组，按 crop id 升序。
    pub fields: Vec<FieldCropRow>,
    /// 畜群按品种分组，按 breed id 升序。
    pub herds: Vec<HerdBreedRow>,
    /// 矿脉按货分组，按 good code 升序。
    pub deposits: Vec<DepositGoodRow>,
    /// 载具按作品分组，按 work id 升序。
    pub vehicles: Vec<VehicleWorkRow>,
    /// 全世界的地块数量。
    pub total_parcel_count: u32,
    /// 全世界的地块面积，基点。
    pub total_parcel_area_bp: i64,
    /// 全世界的建筑数量（含未落成）。
    pub total_structure_count: u32,
    /// 全世界的已落成建筑数量。
    pub total_built_structure_count: u32,
    /// 全世界的田块数量。
    pub total_field_count: u32,
    /// 全世界的田块面积，基点。
    pub total_field_area_bp: i64,
    /// 全世界的畜群数量（不是头数）。
    pub total_herd_count: u32,
    /// 全世界的牲畜总头数。
    pub total_head_count: u32,
    /// 全世界的矿脉数量。
    pub total_deposit_count: u32,
    /// 全世界的矿脉剩余可采量，单位克。
    pub total_deposit_remaining_g: i64,
    /// 全世界的矿脉已采量，单位克。
    pub total_deposit_mined_g: i64,
    /// 全世界的载具数量。
    pub total_vehicle_count: u32,
    /// 全世界的载具载重合计，单位克。
    pub total_vehicle_load_g: i64,
}

/// 一份按 location 累加的计数，region 行由它合并而来。
///
/// 十三个字段全都用饱和加：读模型宁可把 4294967295 摆在面板上，也不回绕成 0。
#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    location_count: u32,
    parcel_count: u32,
    parcel_area_bp: i64,
    structure_count: u32,
    built_structure_count: u32,
    field_count: u32,
    field_area_bp: i64,
    herd_count: u32,
    head_count: u32,
    deposit_count: u32,
    deposit_remaining_g: i64,
    vehicle_count: u32,
    vehicle_load_g: i64,
}

impl Tally {
    /// 把另一份计数并进来（region 由 location 累加）。
    fn merge(&mut self, other: &Self) {
        self.location_count = self.location_count.saturating_add(other.location_count);
        self.parcel_count = self.parcel_count.saturating_add(other.parcel_count);
        self.parcel_area_bp = self.parcel_area_bp.saturating_add(other.parcel_area_bp);
        self.structure_count = self.structure_count.saturating_add(other.structure_count);
        self.built_structure_count = self
            .built_structure_count
            .saturating_add(other.built_structure_count);
        self.field_count = self.field_count.saturating_add(other.field_count);
        self.field_area_bp = self.field_area_bp.saturating_add(other.field_area_bp);
        self.herd_count = self.herd_count.saturating_add(other.herd_count);
        self.head_count = self.head_count.saturating_add(other.head_count);
        self.deposit_count = self.deposit_count.saturating_add(other.deposit_count);
        self.deposit_remaining_g = self
            .deposit_remaining_g
            .saturating_add(other.deposit_remaining_g);
        self.vehicle_count = self.vehicle_count.saturating_add(other.vehicle_count);
        self.vehicle_load_g = self.vehicle_load_g.saturating_add(other.vehicle_load_g);
    }
}

/// 一种用途的累加器。
#[derive(Debug, Default, Clone, Copy)]
struct ParcelGroup {
    parcel_count: u32,
    area_bp: i64,
}

/// 一种作品的建筑累加器。
#[derive(Debug, Default, Clone, Copy)]
struct StructureGroup {
    structure_count: u32,
    built_count: u32,
}

/// 一种作物的田块累加器。
#[derive(Debug, Default, Clone, Copy)]
struct FieldGroup {
    field_count: u32,
    area_bp: i64,
    growth_bp_sum: i64,
    harvests_total: u32,
}

/// 一个品种的畜群累加器。
#[derive(Debug, Default, Clone, Copy)]
struct HerdGroup {
    herd_count: u32,
    head_count: u32,
    condition_bp_sum: i64,
}

/// 一种货的矿脉累加器。
#[derive(Debug, Default, Clone, Copy)]
struct DepositGroup {
    deposit_count: u32,
    remaining_g: i64,
    mined_g: i64,
}

/// 一种作品的载具累加器。
#[derive(Debug, Default, Clone, Copy)]
struct VehicleGroup {
    vehicle_count: u32,
    load_g: i64,
    condition_bp_sum: i64,
}

/// 构造物质层视图。
pub(super) fn build(state: &WorldState) -> MaterialView {
    let material = &state.material;
    let mut by_location: BTreeMap<EntityId, Tally> = BTreeMap::new();
    let mut everywhere = Tally::default();
    // 已采量只需要全局合计：location 与 region 两套汇总行都不画「采了多少」，只有总量画。
    let mut total_deposit_mined_g: i64 = 0;

    // 六类记录各扫一遍：既累 location 计数与全局总量，也把明细表的分组累出来。
    // 同一趟里还把每一件器物收进 entities_by_location：六趟的先后就是行上想要的种类顺序。
    let mut entities_by_location: BTreeMap<EntityId, Vec<MaterialEntityRow>> = BTreeMap::new();
    let mut parcel_groups: BTreeMap<u8, ParcelGroup> = BTreeMap::new();
    // 建筑、田块、畜群在扫同一趟时再按 (地点, 种类) 折一层：地点行要能说清
    // 「这一地点里有什么」，而顶层六表仍是全世界口径。挂在不存在的地点上的孤儿记录
    // 只会落进没有对应地点的键，随地点行一起丢掉，不进任何地点分组。
    let mut location_structures: BTreeMap<EntityId, BTreeMap<u16, StructureGroup>> =
        BTreeMap::new();
    let mut location_fields: BTreeMap<EntityId, BTreeMap<u16, FieldGroup>> = BTreeMap::new();
    let mut location_herds: BTreeMap<EntityId, BTreeMap<u16, HerdGroup>> = BTreeMap::new();
    for parcel in material.parcels.values() {
        let area_bp = i64::from(parcel.area_bp.get());
        let group = parcel_groups.entry(parcel.kind.code()).or_default();
        group.parcel_count = group.parcel_count.saturating_add(1);
        group.area_bp = group.area_bp.saturating_add(area_bp);

        let tally = by_location.entry(parcel.location).or_default();
        tally.parcel_count = tally.parcel_count.saturating_add(1);
        tally.parcel_area_bp = tally.parcel_area_bp.saturating_add(area_bp);
        everywhere.parcel_count = everywhere.parcel_count.saturating_add(1);
        everywhere.parcel_area_bp = everywhere.parcel_area_bp.saturating_add(area_bp);

        entities_by_location
            .entry(parcel.location)
            .or_default()
            .push(MaterialEntityRow {
                entity_id: parcel.id.to_base32(),
                entity_kind: "parcel".to_owned(),
                entity_kind_name: "地块".to_owned(),
                label: parcel_kind_name(parcel.kind.code()).to_owned(),
                note: format!(
                    "已改良 {} · 欠租 {} 天",
                    percent(parcel.improved_bp.get()),
                    parcel.arrears_days
                ),
                // 地块的分组键就是用途码：地点行的分组表按 ParcelKind 折，
                // 这里必须用同一个码，才和那一行的 kind_code 对得上。
                group_code: u16::from(parcel.kind.code()),
            });
    }

    let mut structure_groups: BTreeMap<u16, StructureGroup> = BTreeMap::new();
    for structure in material.structures.values() {
        let built = structure.is_built();
        let group = structure_groups.entry(structure.work).or_default();
        group.structure_count = group.structure_count.saturating_add(1);
        if built {
            group.built_count = group.built_count.saturating_add(1);
        }

        let local = location_structures
            .entry(structure.location)
            .or_default()
            .entry(structure.work)
            .or_default();
        local.structure_count = local.structure_count.saturating_add(1);
        if built {
            local.built_count = local.built_count.saturating_add(1);
        }

        let tally = by_location.entry(structure.location).or_default();
        tally.structure_count = tally.structure_count.saturating_add(1);
        everywhere.structure_count = everywhere.structure_count.saturating_add(1);
        if built {
            tally.built_structure_count = tally.built_structure_count.saturating_add(1);
            everywhere.built_structure_count = everywhere.built_structure_count.saturating_add(1);
        }

        let work = work_label(&material.catalog, structure.work);
        entities_by_location
            .entry(structure.location)
            .or_default()
            .push(MaterialEntityRow {
                entity_id: structure.id.to_base32(),
                entity_kind: "structure".to_owned(),
                entity_kind_name: "建筑".to_owned(),
                label: label_text(&work),
                note: if built {
                    format!("已落成 · 完好度 {}", percent(structure.condition_bp.get()))
                } else {
                    format!(
                        "施工中 {} · 完好度 {}",
                        percent(structure.progress_bp.get()),
                        percent(structure.condition_bp.get())
                    )
                },
                // 建筑的分组键是作品 id，与 structure_groups 行的 work 相同。
                group_code: structure.work,
            });
    }

    let mut field_groups: BTreeMap<u16, FieldGroup> = BTreeMap::new();
    for field in material.fields.values() {
        let area_bp = i64::from(field.area_bp.get());
        let growth_bp = i64::from(field.growth_bp.get());
        let group = field_groups.entry(field.crop).or_default();
        group.field_count = group.field_count.saturating_add(1);
        group.area_bp = group.area_bp.saturating_add(area_bp);
        group.growth_bp_sum = group.growth_bp_sum.saturating_add(growth_bp);
        group.harvests_total = group.harvests_total.saturating_add(field.harvests);

        let local = location_fields
            .entry(field.location)
            .or_default()
            .entry(field.crop)
            .or_default();
        local.field_count = local.field_count.saturating_add(1);
        local.area_bp = local.area_bp.saturating_add(area_bp);
        local.growth_bp_sum = local.growth_bp_sum.saturating_add(growth_bp);
        local.harvests_total = local.harvests_total.saturating_add(field.harvests);

        let tally = by_location.entry(field.location).or_default();
        tally.field_count = tally.field_count.saturating_add(1);
        tally.field_area_bp = tally.field_area_bp.saturating_add(area_bp);
        everywhere.field_count = everywhere.field_count.saturating_add(1);
        everywhere.field_area_bp = everywhere.field_area_bp.saturating_add(area_bp);

        let crop = crop_label(&material.catalog, field.crop);
        entities_by_location
            .entry(field.location)
            .or_default()
            .push(MaterialEntityRow {
                entity_id: field.id.to_base32(),
                entity_kind: "field".to_owned(),
                entity_kind_name: "田块".to_owned(),
                label: label_text(&crop),
                note: format!(
                    "生长 {} · 已收 {} 茬",
                    percent(field.growth_bp.get()),
                    field.harvests
                ),
                // 田块的分组键是作物 id，与 field_groups 行的 crop 相同。
                group_code: field.crop,
            });
    }

    let mut herd_groups: BTreeMap<u16, HerdGroup> = BTreeMap::new();
    for herd in material.herds.values() {
        let condition_bp = i64::from(herd.condition_bp.get());
        let group = herd_groups.entry(herd.breed).or_default();
        group.herd_count = group.herd_count.saturating_add(1);
        group.head_count = group.head_count.saturating_add(herd.head_count);
        group.condition_bp_sum = group.condition_bp_sum.saturating_add(condition_bp);

        let local = location_herds
            .entry(herd.location)
            .or_default()
            .entry(herd.breed)
            .or_default();
        local.herd_count = local.herd_count.saturating_add(1);
        local.head_count = local.head_count.saturating_add(herd.head_count);
        local.condition_bp_sum = local.condition_bp_sum.saturating_add(condition_bp);

        let tally = by_location.entry(herd.location).or_default();
        tally.herd_count = tally.herd_count.saturating_add(1);
        tally.head_count = tally.head_count.saturating_add(herd.head_count);
        everywhere.herd_count = everywhere.herd_count.saturating_add(1);
        everywhere.head_count = everywhere.head_count.saturating_add(herd.head_count);

        let breed = breed_label(&material.catalog, herd.breed);
        entities_by_location
            .entry(herd.location)
            .or_default()
            .push(MaterialEntityRow {
                entity_id: herd.id.to_base32(),
                entity_kind: "herd".to_owned(),
                entity_kind_name: "畜群".to_owned(),
                label: label_text(&breed),
                note: format!(
                    "{} 头 · 体况 {}",
                    herd.head_count,
                    percent(herd.condition_bp.get())
                ),
                // 畜群的分组键是品种 id，与 herd_groups 行的 breed 相同。
                group_code: herd.breed,
            });
    }

    let mut deposit_groups: BTreeMap<GoodId, DepositGroup> = BTreeMap::new();
    for deposit in material.deposits.values() {
        let remaining_g = deposit.remaining_g().get();
        let mined_g = deposit.mined_g.get();
        let group = deposit_groups.entry(deposit.good).or_default();
        group.deposit_count = group.deposit_count.saturating_add(1);
        group.remaining_g = group.remaining_g.saturating_add(remaining_g);
        group.mined_g = group.mined_g.saturating_add(mined_g);

        let tally = by_location.entry(deposit.location).or_default();
        tally.deposit_count = tally.deposit_count.saturating_add(1);
        tally.deposit_remaining_g = tally.deposit_remaining_g.saturating_add(remaining_g);
        everywhere.deposit_count = everywhere.deposit_count.saturating_add(1);
        everywhere.deposit_remaining_g = everywhere.deposit_remaining_g.saturating_add(remaining_g);
        total_deposit_mined_g = total_deposit_mined_g.saturating_add(mined_g);

        let good = good_label(&material.catalog, deposit.good);
        entities_by_location
            .entry(deposit.location)
            .or_default()
            .push(MaterialEntityRow {
                entity_id: deposit.id.to_base32(),
                entity_kind: "deposit".to_owned(),
                entity_kind_name: "矿脉".to_owned(),
                label: label_text(&good),
                note: format!("剩 {remaining_g} 克 · 已采 {mined_g} 克"),
                // 矿脉的分组键是货号，与该货的 DepositGoodRow.good 相同。
                group_code: deposit.good.code(),
            });
    }

    let mut vehicle_groups: BTreeMap<u16, VehicleGroup> = BTreeMap::new();
    for vehicle in material.vehicles.values() {
        let load_g = vehicle.load_g().get();
        let condition_bp = i64::from(vehicle.condition_bp.get());
        let group = vehicle_groups.entry(vehicle.work).or_default();
        group.vehicle_count = group.vehicle_count.saturating_add(1);
        group.load_g = group.load_g.saturating_add(load_g);
        group.condition_bp_sum = group.condition_bp_sum.saturating_add(condition_bp);

        let tally = by_location.entry(vehicle.location).or_default();
        tally.vehicle_count = tally.vehicle_count.saturating_add(1);
        tally.vehicle_load_g = tally.vehicle_load_g.saturating_add(load_g);
        everywhere.vehicle_count = everywhere.vehicle_count.saturating_add(1);
        everywhere.vehicle_load_g = everywhere.vehicle_load_g.saturating_add(load_g);

        let work = work_label(&material.catalog, vehicle.work);
        entities_by_location
            .entry(vehicle.location)
            .or_default()
            .push(MaterialEntityRow {
                entity_id: vehicle.id.to_base32(),
                entity_kind: "vehicle".to_owned(),
                entity_kind_name: "载具".to_owned(),
                label: label_text(&work),
                note: format!(
                    "载 {load_g} 克 · 完好度 {}",
                    percent(vehicle.condition_bp.get())
                ),
                // 载具的分组键是作品 id，与 vehicle_groups 行的 work 相同。
                group_code: vehicle.work,
            });
    }

    // 下面两个循环都要查目录：地点行与顶层六表共用同一套标签函数。
    let catalog = &material.catalog;

    // location 行：只对状态里真实存在的地点出行；同时把计数折进 region。
    let mut region_tallies: BTreeMap<EntityId, Tally> = BTreeMap::new();
    let mut locations = Vec::with_capacity(state.physical.locations.len());
    for location in state.physical.locations.values() {
        let tally = by_location.get(&location.id).copied().unwrap_or_default();
        let region_tally = region_tallies.entry(location.region).or_default();
        region_tally.merge(&tally);
        region_tally.location_count = region_tally.location_count.saturating_add(1);

        locations.push(LocationMaterialRow {
            location: location.id.to_base32(),
            location_name: display_name(state, location.id).unwrap_or_default(),
            region: location.region.to_base32(),
            region_name: display_name(state, location.region).unwrap_or_default(),
            parcel_count: tally.parcel_count,
            parcel_area_bp: tally.parcel_area_bp,
            structure_count: tally.structure_count,
            built_structure_count: tally.built_structure_count,
            field_count: tally.field_count,
            field_area_bp: tally.field_area_bp,
            herd_count: tally.herd_count,
            head_count: tally.head_count,
            deposit_count: tally.deposit_count,
            deposit_remaining_g: tally.deposit_remaining_g,
            vehicle_count: tally.vehicle_count,
            vehicle_load_g: tally.vehicle_load_g,
            structure_groups: structure_rows(
                catalog,
                location_structures.remove(&location.id).unwrap_or_default(),
            ),
            field_groups: field_rows(
                catalog,
                location_fields.remove(&location.id).unwrap_or_default(),
            ),
            herd_groups: herd_rows(
                catalog,
                location_herds.remove(&location.id).unwrap_or_default(),
            ),
            entities: entities_by_location
                .remove(&location.id)
                .unwrap_or_default(),
        });
    }

    // region 行：同样只对状态里存在的 region 出行。
    let mut regions = Vec::with_capacity(state.physical.regions.len());
    for region in state.physical.regions.values() {
        let tally = region_tallies.get(&region.id).copied().unwrap_or_default();
        regions.push(RegionMaterialRow {
            region: region.id.to_base32(),
            region_name: region.name.clone(),
            location_count: tally.location_count,
            parcel_count: tally.parcel_count,
            parcel_area_bp: tally.parcel_area_bp,
            structure_count: tally.structure_count,
            built_structure_count: tally.built_structure_count,
            field_count: tally.field_count,
            field_area_bp: tally.field_area_bp,
            herd_count: tally.herd_count,
            head_count: tally.head_count,
            deposit_count: tally.deposit_count,
            deposit_remaining_g: tally.deposit_remaining_g,
            vehicle_count: tally.vehicle_count,
            vehicle_load_g: tally.vehicle_load_g,
        });
    }

    let parcels = parcel_groups
        .into_iter()
        .map(|(kind_code, group)| ParcelKindRow {
            kind_code,
            kind: parcel_kind_name(kind_code).to_owned(),
            parcel_count: group.parcel_count,
            area_bp: group.area_bp,
        })
        .collect();
    let structures = structure_rows(catalog, structure_groups);
    let fields = field_rows(catalog, field_groups);
    let herds = herd_rows(catalog, herd_groups);
    let deposits = deposit_groups
        .into_iter()
        .map(|(good, group)| {
            let label = good_label(catalog, good);
            DepositGoodRow {
                good: good.code(),
                code: label.code,
                name_zh: label.name_zh,
                deposit_count: group.deposit_count,
                remaining_g: group.remaining_g,
                mined_g: group.mined_g,
            }
        })
        .collect();
    let vehicles = vehicle_groups
        .into_iter()
        .map(|(work, group)| {
            let label = work_label(catalog, work);
            VehicleWorkRow {
                work,
                code: label.code,
                name_zh: label.name_zh,
                vehicle_count: group.vehicle_count,
                load_g: group.load_g,
                average_condition_bp: average_bp(group.condition_bp_sum, group.vehicle_count),
            }
        })
        .collect();

    MaterialView {
        regions,
        locations,
        parcels,
        structures,
        fields,
        herds,
        deposits,
        vehicles,
        total_parcel_count: everywhere.parcel_count,
        total_parcel_area_bp: everywhere.parcel_area_bp,
        total_structure_count: everywhere.structure_count,
        total_built_structure_count: everywhere.built_structure_count,
        total_field_count: everywhere.field_count,
        total_field_area_bp: everywhere.field_area_bp,
        total_herd_count: everywhere.herd_count,
        total_head_count: everywhere.head_count,
        total_deposit_count: everywhere.deposit_count,
        total_deposit_remaining_g: everywhere.deposit_remaining_g,
        total_deposit_mined_g,
        total_vehicle_count: everywhere.vehicle_count,
        total_vehicle_load_g: everywhere.vehicle_load_g,
    }
}

/// 地块用途的稳定名；未知 code 给 "unknown"，与 ParcelKind::as_str 一致。
fn parcel_kind_name(kind_code: u8) -> &'static str {
    world_sim::material::ParcelKind::new(kind_code).as_str()
}

/// 目录查表后的一行标签。
struct Label {
    code: String,
    name_zh: String,
    kind: String,
}

/// 作品（建筑或载具）的标签；目录里没有这个 id 时给 "unknown-<id>" 与两个空串。
fn work_label(catalog: &Catalog, work: u16) -> Label {
    catalog.work(work).map_or_else(
        || Label {
            code: format!("unknown-{work}"),
            name_zh: String::new(),
            kind: String::new(),
        },
        |spec| Label {
            code: spec.code.clone(),
            name_zh: spec.name_zh.clone(),
            kind: spec.kind.clone(),
        },
    )
}

/// 作物的标签。
fn crop_label(catalog: &Catalog, crop: u16) -> Label {
    catalog.crop(crop).map_or_else(
        || Label {
            code: format!("unknown-{crop}"),
            name_zh: String::new(),
            kind: String::new(),
        },
        |spec| Label {
            code: spec.code.clone(),
            name_zh: spec.name_zh.clone(),
            kind: String::new(),
        },
    )
}

/// 品种的标签。
fn breed_label(catalog: &Catalog, breed: u16) -> Label {
    catalog.breed(breed).map_or_else(
        || Label {
            code: format!("unknown-{breed}"),
            name_zh: String::new(),
            kind: String::new(),
        },
        |spec| Label {
            code: spec.code.clone(),
            name_zh: spec.name_zh.clone(),
            kind: String::new(),
        },
    )
}

/// 货的标签；目录里没有这个 code 时给 "unknown-<code>"。
fn good_label(catalog: &Catalog, good: GoodId) -> Label {
    catalog.good(good).map_or_else(
        || Label {
            code: format!("unknown-{}", good.code()),
            name_zh: String::new(),
            kind: String::new(),
        },
        |spec| Label {
            code: spec.code.clone(),
            name_zh: spec.name_zh.clone(),
            kind: spec.category.clone(),
        },
    )
}

/// 算术平均、四舍五入到最近的整数；样本为零给 0。
/// 基点到百分比文本，保留一位小数（10000 基点 = 100.0%）。
///
/// 只用在这类给人看的一句现状里，不参与任何计算；算不动的东西不在这里伪造。
fn percent(bp: i32) -> String {
    format!("{:.1}%", f64::from(bp) / 100.0)
}

/// 目录标签的展示文本：有中文名就用中文名，没有就退回稳定 code。
fn label_text(label: &Label) -> String {
    if label.name_zh.is_empty() {
        label.code.clone()
    } else {
        label.name_zh.clone()
    }
}

fn average_bp(sum: i64, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }
    let count = i64::from(count);
    let quotient = sum / count;
    let remainder = sum % count;
    let rounded = if remainder.abs().saturating_mul(2) >= count {
        if sum < 0 { quotient - 1 } else { quotient + 1 }
    } else {
        quotient
    };
    i32::try_from(rounded).unwrap_or(if rounded < 0 { i32::MIN } else { i32::MAX })
}

/// 把一份按作品折起来的分组表转成接口行，按 work 升序。
///
/// 顶层六表与地点行共用这一段，区别只在传进来的是全世界的分组表还是这一地点的
/// 分组表，所以两处的 code、中文名与平均算法不会分叉。
fn structure_rows(
    catalog: &Catalog,
    groups: BTreeMap<u16, StructureGroup>,
) -> Vec<StructureWorkRow> {
    groups
        .into_iter()
        .map(|(work, group)| {
            let label = work_label(catalog, work);
            StructureWorkRow {
                work,
                code: label.code,
                name_zh: label.name_zh,
                kind: label.kind,
                structure_count: group.structure_count,
                built_count: group.built_count,
                building_count: group.structure_count.saturating_sub(group.built_count),
            }
        })
        .collect()
}

/// 把一份按作物折起来的分组表转成接口行，按 crop 升序。
fn field_rows(catalog: &Catalog, groups: BTreeMap<u16, FieldGroup>) -> Vec<FieldCropRow> {
    groups
        .into_iter()
        .map(|(crop, group)| {
            let label = crop_label(catalog, crop);
            FieldCropRow {
                crop,
                code: label.code,
                name_zh: label.name_zh,
                field_count: group.field_count,
                area_bp: group.area_bp,
                average_growth_bp: average_bp(group.growth_bp_sum, group.field_count),
                harvests_total: group.harvests_total,
            }
        })
        .collect()
}

/// 把一份按品种折起来的分组表转成接口行，按 breed 升序。
fn herd_rows(catalog: &Catalog, groups: BTreeMap<u16, HerdGroup>) -> Vec<HerdBreedRow> {
    groups
        .into_iter()
        .map(|(breed, group)| {
            let label = breed_label(catalog, breed);
            HerdBreedRow {
                breed,
                code: label.code,
                name_zh: label.name_zh,
                herd_count: group.herd_count,
                head_count: group.head_count,
                average_condition_bp: average_bp(group.condition_bp_sum, group.herd_count),
            }
        })
        .collect()
}
