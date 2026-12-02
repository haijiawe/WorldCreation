//! 物质层：地块与建筑（JOB-0096）。
//!
//! 土地是自然给的，建筑是人造的。生成器只划地块；每一栋房子、粮仓、工坊都要由
//! [`crate::systems::construction_system`] 一砖一瓦地把 `progress_bp` 推到满值才算落成。
//!
//! # 为什么地块挂在地点上，而不是新的空间维度
//!
//! 世界目前唯一的空间信息是 [`crate::state::Region`] 的 x/y 网格。再加一层连续坐标会同时
//! 推翻贸易距离、地图渲染与全部金样，收益不匹配。所以一片地就是「某个地点里的一份面积
//! 份额」：面积以千分之一计，同一地点内全部地块合计不超过 10_000。
//!
//! # 身份
//!
//! 地块与建筑都是 `EntityId`，kind 分别是 `Parcel` 与 `Structure`。发号规则与
//! [`crate::society::being_id_after`] 相同：调用者不能自己挑号，只能是「下一个未发的号」，
//! 所以重放与快照比对都稳定。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick};

use crate::state::GoodId;

/// 编译期的作品规格（JOB-0096）。
///
/// 与 [`crate::economy::GoodSpec`] 同一个身份：内置包的默认值。系统一律读
/// [`crate::state::Catalog::works`]，所以用户自定义的作品同样能盖、能开。
#[derive(Clone, Copy, Debug)]
pub struct WorkSpec {
    /// 作品 id。
    pub id: u16,
    /// 稳定代码名。
    pub code: &'static str,
    /// 中文名。
    pub name_zh: &'static str,
    /// `building` 或 `vehicle`。
    pub kind: &'static str,
    /// 需要多少工。
    pub labour: u32,
    /// 满工之后还要几个 tick。
    pub build_ticks: u32,
    /// 容量，单位由作品类型解释。
    pub capacity: u32,
    /// 建造材料：每种货要多少「料」（库存单位）。一料折多少公斤见
    /// [`crate::economy::GoodSpec::mass_kg_per_unit`]（JOB-0098）。
    pub materials: &'static [(u16, i64)],
}

/// 内置包的全部作品，与 `assets/content/templates/works.json` 逐字段一致。
///
/// 这份表是「内置包的默认值」，不是唯一真相：`app-api` 创建世界时从内容包把定义
/// 编译进状态目录。两者必须一致，`crates/world-content/tests/embedded.rs` 与
/// `crates/world-sim/src/material.rs` 的单测各钉一半。
///
/// # 成本为什么长这样（JOB-0098）
///
/// 材料单位、真实质量与产量三者必须用同一把尺子，否则「二十克木材盖一间房」这种数字
/// 只是好看。这里的每一行都按真实建筑估算，质量由 `mass_kg_per_unit` 折算：木材 50 公斤
/// 一料、石料 50 公斤、黏土 50 公斤、秆草 25 公斤、铁 10 公斤、工具 5 公斤、布 5 公斤。
///
/// | 作品 | 料（折算） | 人日 |
/// | --- | --- | --- |
/// | 茅屋 30 平方米，木骨泥墙草顶 | 木 2.5 吨 + 土 1 吨 + 草 1.5 吨 | 40 |
/// | 瓦房 80 平方米，木架砖石墙瓦顶 | 木 6 吨 + 石 20 吨 + 土 5 吨 + 铁 80 公斤 | 250 |
/// | 粮仓 60 立方米 | 木 8 吨 + 石 8 吨 + 草 1 吨 | 150 |
/// | 工坊 | 木 10 吨 + 石 10 吨 + 铁 60 公斤 + 工具 20 公斤 | 300 |
/// | 马厩（20 头） | 木 4 吨 + 石 2 吨 + 草 2 吨 | 120 |
/// | 磨坊（水磨） | 木 12 吨 + 石 40 吨（磨盘）+ 铁 200 公斤 + 工具 60 公斤 | 500 |
/// | 板车 | 木 300 公斤 + 铁 20 公斤 | 8 |
/// | 小船 8 米 | 木 1.5 吨 + 帆布 60 公斤 + 铁 10 公斤 | 100 |
/// | 早期木布飞机 | 铁 600 公斤 + 工具 150 公斤 + 布 200 公斤 | 3000 |
///
/// 人日就是真的人日：一座瓦房 250 人日，八个人要三十多天（施工系统一天最多推进四
/// 分之一，所以不会被「人多」压缩成两天）。
pub const WORKS: [WorkSpec; 9] = [
    WorkSpec {
        id: 0,
        code: "hut",
        name_zh: "茅屋",
        kind: "dwelling",
        labour: 40,
        build_ticks: 6,
        capacity: 4,
        materials: &[(14, 50), (26, 20), (27, 60)],
    },
    WorkSpec {
        id: 1,
        code: "house",
        name_zh: "瓦房",
        kind: "dwelling",
        labour: 250,
        build_ticks: 20,
        capacity: 8,
        materials: &[(14, 120), (15, 400), (26, 100), (17, 8)],
    },
    WorkSpec {
        id: 2,
        code: "granary",
        name_zh: "粮仓",
        kind: "building",
        labour: 150,
        build_ticks: 12,
        capacity: 2000,
        materials: &[(14, 160), (15, 160), (27, 40)],
    },
    WorkSpec {
        id: 3,
        code: "workshop",
        name_zh: "工坊",
        kind: "building",
        labour: 300,
        build_ticks: 15,
        capacity: 0,
        materials: &[(14, 200), (15, 200), (17, 6), (18, 4)],
    },
    WorkSpec {
        id: 4,
        code: "stable",
        name_zh: "马厩",
        kind: "building",
        labour: 120,
        build_ticks: 9,
        capacity: 20,
        materials: &[(14, 80), (15, 40), (27, 80)],
    },
    WorkSpec {
        id: 5,
        code: "mill",
        name_zh: "磨坊",
        kind: "building",
        labour: 500,
        build_ticks: 24,
        capacity: 0,
        materials: &[(14, 240), (15, 800), (17, 20), (18, 12)],
    },
    WorkSpec {
        id: 6,
        code: "cart",
        name_zh: "板车",
        kind: "vehicle",
        labour: 8,
        build_ticks: 3,
        capacity: 200,
        materials: &[(14, 6), (17, 2)],
    },
    WorkSpec {
        id: 7,
        code: "boat",
        name_zh: "小船",
        kind: "vehicle",
        labour: 100,
        build_ticks: 8,
        capacity: 600,
        materials: &[(14, 30), (12, 12), (17, 1)],
    },
    WorkSpec {
        id: 8,
        code: "aeroplane",
        name_zh: "飞机",
        kind: "vehicle",
        labour: 3000,
        build_ticks: 60,
        capacity: 300,
        materials: &[(17, 60), (18, 30), (12, 40), (19, 2)],
    },
];
/// 施工的固定门槛：进度每次最多推进这么多，免得一 tick 凭空落成一栋房子。
pub const CONSTRUCTION_STEP_BP: i64 = 2_500;

/// 地块的用途。
///
/// 用 `u8` 包装而不是 Rust 枚举：状态要经 postcard 序列化，裸整数是最稳的编码，
/// 与 [`GoodId`] 同一套路。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct ParcelKind(u8);

impl ParcelKind {
    /// 宅地：可以盖房。
    pub const URBAN: Self = Self(0);
    /// 耕地：可以播种（田块排在 JOB-0098）。
    pub const ARABLE: Self = Self(1);
    /// 牧场：可以放牧。
    pub const PASTURE: Self = Self(2);
    /// 林地：可以伐木。
    pub const WOODLAND: Self = Self(3);
    /// 矿地：可以开采。
    pub const MINE: Self = Self(4);
    /// 水面：可以捕鱼。
    pub const WATER: Self = Self(5);

    /// 全部用途，按 code 升序。
    pub const ALL: [Self; 6] = [
        Self::URBAN,
        Self::ARABLE,
        Self::PASTURE,
        Self::WOODLAND,
        Self::MINE,
        Self::WATER,
    ];

    /// 从 code 构造。
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// 原始 code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }

    /// 是否是本版认识的用途。
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 < 6
    }

    /// 稳定代码名，报告与事件负载用。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self.0 {
            0 => "urban",
            1 => "arable",
            2 => "pasture",
            3 => "woodland",
            4 => "mine",
            5 => "water",
            _ => "unknown",
        }
    }
}

/// 一个地点里的一份土地。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Parcel {
    /// 持久身份。
    pub id: EntityId,
    /// 所在地点；地块不能脱离地点存在。
    pub location: EntityId,
    /// 用途。
    pub kind: ParcelKind,
    /// 面积份额，千分之一；同一地点合计不超过 10_000。
    pub area_bp: BasisPoints,
    /// 现在归谁：一个人、一个派系，或者无主（None）。
    pub holder: Option<EntityId>,
    /// 地租，按产出的千分之一计。
    pub rent_bp: BasisPoints,
    /// 水土保持改良度，0 到 10_000；越小侵蚀越强、地力与产量越低（R79）。
    pub improved_bp: BasisPoints,
    /// 欠租天数；连着欠满 [`ARREARS_DAYS_BEFORE_SEIZURE`] 天就被收回。
    pub arrears_days: u32,
}

/// 欠租多少天之后土地被收回。
pub const ARREARS_DAYS_BEFORE_SEIZURE: u32 = 12;

/// 一栋建在一个地块上的建筑。
///
/// 施工进度满 10_000 之前它只是工地：不能存东西、不能住人；完好度归零则塌掉，由
/// [`crate::change::Mutation::RemoveStructure`] 清出状态。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Structure {
    /// 持久身份。
    pub id: EntityId,
    /// 所在地点，冗余存一份，免得每次都要先查地块。
    pub location: EntityId,
    /// 所占地块。
    pub parcel: EntityId,
    /// 作品 id（works.json：0 茅屋、1 瓦房、2 粮仓……）。
    pub work: u16,
    /// 主人；无主时任何人都不能用它的仓容。
    pub owner: Option<EntityId>,
    /// 完好度，0 塌 到 10_000 完好。
    pub condition_bp: BasisPoints,
    /// 施工进度，0 刚放线 到 10_000 落成。
    pub progress_bp: BasisPoints,
    /// 落成的那一 tick；还在工地时是 None。
    pub built_at: Option<Tick>,
    /// 仓里存的货；只有落成的仓/坊才允许非空。
    pub stores: BTreeMap<GoodId, Grams>,
}

impl Structure {
    /// 是否已经落成（可以存东西、可以住人）。
    #[must_use]
    pub fn is_built(&self) -> bool {
        self.progress_bp.get() >= BasisPoints::HUNDRED_PERCENT.get()
    }

    /// 仓里这一种货现在有多少。
    #[must_use]
    pub fn stored(&self, good: GoodId) -> Grams {
        self.stores.get(&good).copied().unwrap_or(Grams::ZERO)
    }
}

/// 下一个该发的地块 id。
///
/// 与 [`crate::society::being_id_after`] 同一规则：已发号的最大值 + 1，再加上本 change set
/// 已经批准的数量。调用者不能挑号。
#[must_use]
pub fn parcel_id_after(state: &crate::state::WorldState, planned: u64) -> EntityId {
    let highest = state
        .material
        .parcels
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest
        .saturating_add(1)
        .saturating_add(u128::from(planned));
    EntityId::from_parts(EntityKind::Parcel, counter).expect("a fresh counter is valid")
}

/// 下一个该发的建筑 id。
#[must_use]
pub fn structure_id_after(state: &crate::state::WorldState, planned: u64) -> EntityId {
    let highest = state
        .material
        .structures
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest
        .saturating_add(1)
        .saturating_add(u128::from(planned));
    EntityId::from_parts(EntityKind::Structure, counter).expect("a fresh counter is valid")
}

/// 一个地点里已经划出去的面积（千分之一），用来判断还能不能再划一块。
#[must_use]
pub fn area_used_bp(state: &crate::state::WorldState, location: EntityId) -> u32 {
    state
        .material
        .parcels
        .values()
        .filter(|parcel| parcel.location == location)
        .map(|parcel| u32::try_from(parcel.area_bp.get().max(0)).unwrap_or(u32::MAX))
        .fold(0, |total, area| total.saturating_add(area))
}

/// 完好度低于这个值就该修了（JOB-0100）。
///
/// 留三成余量：房子还没坏到不能住的时候就该动手，而不是等它塌了再重建——
/// 重建一间茅屋要 2.5 吨木料，修一次只要三成。
pub const REPAIR_THRESHOLD_BP: i32 = 7_000;

/// 把一栋建筑从零修回完好，要花掉造价的多少（基点）。
///
/// 三成：一栋房子的全生命周期维护成本大约是造价的 30%，比这个数再高就没人盖房了。
/// 这是**默认值**：JOB-0114 起规则在 [`crate::state::WorldState::rules`] 的
/// `repair_share_bp`，修缮系统读状态而不是读这里。
pub const REPAIR_SHARE_BP: BasisPoints = BasisPoints::new(3_000);

/// 一栋建筑每天掉多少完好度（基点）。
///
/// 从建造工期推：工期越长，结构越结实，寿命越长。一座瓦房 20 tick 的工期折 6,000 天
/// （约 16 年）寿命，一间茅屋 6 tick 折 1,800 天（约 5 年）。这样自定义作品不必再声明一个
/// 寿命字段，只要工期合理，寿命就合理。
#[must_use]
pub fn wear_bp_per_day(build_ticks: u32) -> i32 {
    let life_days = i64::from(build_ticks.max(1)).saturating_mul(300);
    let wear = BasisPoints::HUNDRED_PERCENT.get() as i64 / life_days;
    i32::try_from(wear.clamp(1, 100)).unwrap_or(1)
}

/// 完好度打折之后的容量。
///
/// 房子掉到一半，能住的人也就剩一半；掉到零就一个人也住不下。
#[must_use]
pub fn scaled_capacity(capacity: u32, condition_bp: BasisPoints) -> u32 {
    let share = u64::from(u32::try_from(condition_bp.get().max(0)).unwrap_or(0));
    let scaled = u64::from(capacity).saturating_mul(share) / 10_000;
    u32::try_from(scaled).unwrap_or(u32::MAX)
}

/// 一座作品能存多少克货（JOB-0110）。
///
/// 判据只有一条：**只有粮仓的 `capacity` 按克解释成仓容**。别的作品各自的容量另有含义
/// ——房子是能住几个人、载具是能装多少克、工坊与磨坊是零（它们是干活的地方，不是仓）。
///
/// 为什么把它抽成一个函数：applier 的 `SetStructureStores` 校验（谁被允许进仓、进多少）
/// 与物流系统的入仓计划（卸货时能往仓里放多少）必须是同一个判断。两处一旦走散，就会变成
/// 「系统算着还装得下、applier 却报 ValueOutOfRange」的运行时错误，而不是编译错误。
#[must_use]
pub fn store_capacity_in(catalog: &crate::state::Catalog, work: u16) -> i64 {
    catalog.work(work).map_or(0, |def| {
        if def.code == "granary" {
            i64::from(def.capacity)
        } else {
            0
        }
    })
}

/// 修一段完好度要多少料：按造价的比例 `share_bp` 摊到这一段。
///
/// 比例由调用方给：JOB-0114 起是 [`crate::state::WorldState::rules`] 里的
/// `repair_share_bp`，本函数不再自己读常量（[`REPAIR_SHARE_BP`] 只是默认值的来源）。
/// 返回值按货 id 升序，件数与 [`WorkSpec::materials`] 同一把尺子（库存单位）。
#[must_use]
pub fn repair_materials(
    work: &crate::state::WorkDef,
    step_bp: i32,
    share_bp: BasisPoints,
) -> Vec<(GoodId, Grams)> {
    let step = i64::from(step_bp.max(0));
    let share = i64::from(share_bp.get().max(0));
    let full = i64::from(BasisPoints::HUNDRED_PERCENT.get());
    work.materials
        .iter()
        .map(|(good, grams)| {
            let amount = grams.get().saturating_mul(step).saturating_mul(share) / full / full;
            (*good, Grams::new(amount))
        })
        .filter(|(_, grams): &(GoodId, Grams)| grams.get() > 0)
        .collect()
}

/// 编译期的作物规格（JOB-0102）。
///
/// 与 [`WorkSpec`] 同一个身份：内置包的默认值。系统一律读
/// [`crate::state::Catalog::crops`]，所以用户自定义的作物同样能种。
#[derive(Clone, Copy, Debug)]
pub struct CropSpec {
    /// 作物 id。
    pub id: u16,
    /// 稳定代码名。
    pub code: &'static str,
    /// 中文名。
    pub name_zh: &'static str,
    /// 能长的气候，用 `rules/biosphere.json` 的 `climate_codes` 下标。
    pub climates: &'static [u8],
    /// 从播种到收割要多少 tick。
    pub grow_ticks: u32,
    /// 收成是什么货。
    pub harvest_good: u16,
    /// 一季收多少克（一块满额面积的地）。
    pub harvest_grams: i64,
    /// 播种要耗的种子。
    pub seed: &'static [(u16, i64)],
    /// 这种作物要多少水，千分之一。
    pub water_bp: i32,
}

/// 内置包的全部作物，与 `assets/content/templates/crops.json` 逐字段一致。
///
/// 气候标签在那里写的是名字（`"steppe"`），这里写的是下标，因为模拟层不认识名字，
/// 只认识 [`crate::state::Region::climate_code`] 那个数。两者的对应关系由
/// `rules/biosphere.json` 的 `climate_codes` 顺序钉死：0 热带雨林 … 14 高原。
///
/// # 产量为什么这样标定（1:1 重标，R9）
///
/// 数量单位是**公斤**：[GoodSpec::mass_kg_per_unit](crate::economy::GoodSpec) 对食物是 1，
/// 所以 `harvest_grams` 的数值就是公斤数（字段名里的 gram 是历史称呼，JOB-0099 起食物
/// 一单位 = 一公斤）。这一批按 `docs/12` / `docs/13` 的 1:1 地球尺度重标：
///
/// ```text
/// 1 area_bp = 10 km² 流域 ÷ 14 地点 ÷ 10,000 bp = 71.43 m²
/// 一块乡野地块 = 2,000 bp = 14.29 ha
/// 一季产量 = 单产(t/ha) × 14.29 ha × 1000 (kg/t)
/// harvest_grams = 一季产量 × 100 / 2,000       // harvest_grams × area_bp / 100
/// grow_ticks = 现实生育期（天）× 24 tick/日
/// ```
///
/// 例：小麦 6 t/ha → 85,714 公斤/块 → `harvest_grams = 4,285`；生育期 120 天 →
/// `grow_ticks = 2,880`。表里每个数后面的注释写着它的单产、生育期与播种量出处。
///
/// 单产与播种量取 FAO / USDA 的**世界平均量级**（小麦 6 t/ha、水稻 6.5 t/ha、玉米 9 t/ha、
/// 土豆鲜重 20 t/ha、蔬菜 25 t/ha、棉花皮棉 0.8 t/ha、亚麻纤维 0.7 t/ha；播种量小麦
/// 150 kg/ha、水稻 60 kg/ha、玉米 25 kg/ha、土豆种薯 2,500 kg/ha、蔬菜 5 kg/ha、棉花
/// 25 kg/ha、亚麻 60 kg/ha）。本仓没有引这些数据集的具体版本与年度，所以按
/// `CALIBRATION.md` 的口径它们登记为**量级参照（设计默认的实测量级）**，不是实测校准：
/// 真正升 D3 需要一片具体灌区/农场的面积、作物结构、产量与用水记录。
pub const CROPS: [CropSpec; 7] = [
    CropSpec {
        id: 0,
        code: "wheat",
        name_zh: "小麦",
        climates: &[5, 9, 10, 6, 8],
        // 小麦：单产 6 t/ha（FAO 世界平均量级），生育期 120 天，播量 150 kg/ha。
        // 6,000 kg/ha × 14.29 ha = 85,714 kg/块；85,714 × 100 / 2,000 = 4,285。
        grow_ticks: 2_880, // 120 天 × 24 tick/日
        harvest_good: 0,
        harvest_grams: 4_285,
        seed: &[(0, 2_145)], // 150 kg/ha × 14.29 ha
        water_bp: 6000,
    },
    CropSpec {
        id: 1,
        code: "rice",
        name_zh: "水稻",
        climates: &[1, 7, 0],
        // 水稻：单产 6.5 t/ha（FAO 世界平均量级），生育期 130 天，播量 60 kg/ha。
        // 6,500 kg/ha × 14.29 ha = 92,857 kg/块；× 100 / 2,000 = 4,643。
        grow_ticks: 3_120, // 130 天 × 24
        harvest_good: 0,
        harvest_grams: 4_643,
        seed: &[(0, 857)], // 60 kg/ha × 14.29 ha
        water_bp: 9000,
    },
    CropSpec {
        id: 2,
        code: "maize",
        name_zh: "玉米",
        climates: &[2, 7, 5],
        // 玉米：单产 9 t/ha（FAO 世界平均量级），生育期 110 天，播量 25 kg/ha。
        // 9,000 kg/ha × 14.29 ha = 128,571 kg/块；× 100 / 2,000 = 6,429。
        grow_ticks: 2_640, // 110 天 × 24
        harvest_good: 0,
        harvest_grams: 6_429,
        seed: &[(0, 357)], // 25 kg/ha × 14.29 ha
        water_bp: 7000,
    },
    CropSpec {
        id: 3,
        code: "potato",
        name_zh: "土豆",
        climates: &[11, 9, 14],
        // 土豆：鲜重单产 20 t/ha（FAO 世界平均量级，约为小麦的 3.3 倍），生育期 105 天，
        // 种薯 2,500 kg/ha。20,000 kg/ha × 14.29 ha = 285,714 kg/块；× 100 / 2,000 = 14,286。
        grow_ticks: 2_520, // 105 天 × 24
        harvest_good: 0,
        harvest_grams: 14_286,
        seed: &[(0, 35_714)], // 2,500 kg/ha × 14.29 ha
        water_bp: 6500,
    },
    CropSpec {
        id: 4,
        code: "vegetable",
        name_zh: "蔬菜",
        climates: &[6, 7, 8, 5],
        // 蔬菜：单产 25 t/ha（FAO 世界平均量级，露地蔬菜），生育期 75 天，播量 5 kg/ha。
        // 25,000 kg/ha × 14.29 ha = 357,143 kg/块；× 100 / 2,000 = 17,857。
        grow_ticks: 1_800, // 75 天 × 24
        harvest_good: 20,
        harvest_grams: 17_857,
        seed: &[(0, 71)], // 5 kg/ha × 14.29 ha
        water_bp: 8000,
    },
    CropSpec {
        id: 5,
        code: "cotton",
        name_zh: "棉花",
        climates: &[2, 3, 7],
        // 棉花：皮棉单产 0.8 t/ha（FAO 世界平均量级），生育期 180 天，播量 25 kg/ha。
        // 800 kg/ha × 14.29 ha = 11,429 kg/块；× 100 / 2,000 = 571。
        grow_ticks: 4_320, // 180 天 × 24
        harvest_good: 12,
        harvest_grams: 571,
        seed: &[(0, 357)], // 25 kg/ha × 14.29 ha
        water_bp: 9500,
    },
    CropSpec {
        id: 6,
        code: "flax",
        name_zh: "亚麻",
        climates: &[5, 9, 8],
        // 亚麻：纤维单产 0.7 t/ha（FAO 世界平均量级），生育期 100 天，播量 60 kg/ha。
        // 700 kg/ha × 14.29 ha = 10,000 kg/块；× 100 / 2,000 = 500。
        grow_ticks: 2_400, // 100 天 × 24
        harvest_good: 12,
        harvest_grams: 500,
        seed: &[(0, 857)], // 60 kg/ha × 14.29 ha
        water_bp: 7000,
    },
];

/// 一块田（JOB-0102）。
///
/// 田不是地块：地块是地，田是「这块地上种了什么」。一块耕地可以没有田（荒着），
/// 但一块田必须有地，而且必须是耕地。田的成长进度是绝对值，满了才收，收完写回零。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// 持久身份。
    pub id: EntityId,
    /// 所在地点；冗余存一份，免得每次先查地块。
    pub location: EntityId,
    /// 所种的地块。
    pub parcel: EntityId,
    /// 作物 id（crops.json：0 小麦、1 水稻……）。
    pub crop: u16,
    /// 面积份额，抄自地块；收成按它折算。
    pub area_bp: BasisPoints,
    /// 成长进度，0 刚播种 到 10_000 可收。
    pub growth_bp: BasisPoints,
    /// 已经收过几茬。
    pub harvests: u32,
}

impl Field {
    /// 是否已经熟到可以收割。
    #[must_use]
    pub fn is_ripe(&self) -> bool {
        self.growth_bp.get() >= BasisPoints::HUNDRED_PERCENT.get()
    }
}

/// 下一个该发的田块 id。
#[must_use]
pub fn field_id_after(state: &crate::state::WorldState, planned: u64) -> EntityId {
    let highest = state
        .material
        .fields
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest
        .saturating_add(1)
        .saturating_add(u128::from(planned));
    EntityId::from_parts(EntityKind::Field, counter).expect("a fresh counter is valid")
}

/// 靠雨水能供给多少水，千分之一。
pub const RAIN_WATER_BP: i32 = 6_000;

/// 本地有一块水面时的供水，千分之一：河渠、池塘，够水稻喝。
pub const IRRIGATED_WATER_BP: i32 = 9_000;

/// 一块田一天长多少成长进度（千分之一）。
///
/// `24 * 10_000 / grow_ticks`：`grow_ticks` 是「从播种到收割的 tick 数」，一天二十四
/// tick，所以一季正好走满 10,000。取整向下，宁可晚一 tick 熟，也不提前。
#[must_use]
pub fn growth_per_day(grow_ticks: u32) -> i32 {
    let full = i64::from(BasisPoints::HUNDRED_PERCENT.get());
    if grow_ticks == 0 {
        return i32::try_from(full).unwrap_or(10_000);
    }
    let per_day = (24 * full) / i64::from(grow_ticks);
    let per_day = per_day.clamp(1, full);
    i32::try_from(per_day).unwrap_or(1)
}

/// 一季的收成，克。
///
/// `harvest_grams × area_bp / 100`：面积是千分之一，所以满额（10,000）的地收一百倍，
/// 一块两千份额的地收二十倍。再乘季节、供水与**地力**三个系数。
///
/// `soil_bp` 是这块地所在气候的有效地力（`world_hydro::soil::farming_soil_bp`）。
/// 传 `10_000` 等于不折减——所有不关心土壤的调用点（诊断、旧测试）都该传这个值，
/// 这样它们与 R48 之前逐位相同。
#[must_use]
pub fn harvest_grams(
    crop_grams: i64,
    area_bp: BasisPoints,
    season_bp: i32,
    water_bp: i32,
    supply_bp: i32,
    soil_bp: i32,
) -> Grams {
    let area = i64::from(area_bp.get().max(0));
    let season = i64::from(season_bp.max(0));
    let need = i64::from(water_bp.max(1));
    let supply = i64::from(supply_bp.max(0)).min(need);
    let soil = i64::from(soil_bp.clamp(0, 10_000));
    let base = crop_grams.saturating_mul(area) / 100;
    let grams = base.saturating_mul(season) / 10_000 * supply / need * soil / 10_000;
    Grams::new(grams.max(0))
}

/// 编译期的家畜品种规格（JOB-0103）。
///
/// 与 [`CropSpec`] 同一个身份：内置包的默认值。系统一律读
/// [`crate::state::Catalog::breeds`]，所以用户自定义的品种同样能养。
#[derive(Clone, Copy, Debug)]
pub struct BreedSpec {
    /// 品种 id。
    pub id: u16,
    /// 稳定代码名。
    pub code: &'static str,
    /// 中文名。
    pub name_zh: &'static str,
    /// 一头一天吃掉的饲料。
    pub feed: &'static [(u16, i64)],
    /// 宰一头能出什么，克。
    pub yields: &'static [(u16, i64)],
    /// 一头一天能挤出、剪下、捡起什么，克。
    pub daily_yields: &'static [(u16, i64)],
    /// 多少天成年；未成年不繁殖。
    pub mature_ticks: u32,
    /// 多少天寿终。
    pub lifespan_ticks: u32,
    /// 一天里增一头的概率，万分之一。
    pub offspring_bp: i32,
}

/// 内置包的全部家畜，与 `assets/content/templates/breeds.json` 逐字段一致。
///
/// # 产量为什么这样标定
///
/// 每头每天的产出是活体产出（奶、毛、蛋），屠宰产出是一次性的肉与皮。以牛为例：
/// 一天八百克奶、宰一头四公斤肉与一点二公斤皮。这个量级和一块两千份额的麦田一季
/// 二点四公斤同一档，不会让一个村子的肉凭空堆成山。饲料是每天二十克谷物，与模板
/// 一致——能量上并不守恒，这是标定不是农学，见 docs/11 的偏差记录。
pub const BREEDS: [BreedSpec; 5] = [
    BreedSpec {
        id: 0,
        code: "cattle",
        name_zh: "牛",
        feed: &[(0, 20)],
        yields: &[(5, 4000), (11, 1200)],
        daily_yields: &[(8, 800)],
        mature_ticks: 240,
        lifespan_ticks: 3600,
        offspring_bp: 4000,
    },
    BreedSpec {
        id: 1,
        code: "sheep",
        name_zh: "羊",
        feed: &[(0, 12)],
        yields: &[(6, 1500), (11, 400)],
        daily_yields: &[(10, 5), (8, 60)],
        mature_ticks: 180,
        lifespan_ticks: 2400,
        offspring_bp: 6000,
    },
    BreedSpec {
        id: 2,
        code: "pig",
        name_zh: "猪",
        feed: &[(0, 15)],
        yields: &[(4, 3000), (11, 500)],
        daily_yields: &[],
        mature_ticks: 150,
        lifespan_ticks: 1800,
        offspring_bp: 9000,
    },
    BreedSpec {
        id: 3,
        code: "chicken",
        name_zh: "鸡",
        feed: &[(0, 4)],
        yields: &[(7, 150)],
        daily_yields: &[(9, 60)],
        mature_ticks: 60,
        lifespan_ticks: 900,
        offspring_bp: 12000,
    },
    BreedSpec {
        id: 4,
        code: "horse",
        name_zh: "马",
        feed: &[(0, 25)],
        yields: &[],
        daily_yields: &[],
        mature_ticks: 300,
        lifespan_ticks: 4800,
        offspring_bp: 3000,
    },
];

/// 一群家畜（JOB-0103）。
///
/// 群不是个体：一个人不会给每头牛记名字，仿真也不需要。一群有头数、体况与当天
/// 吃没吃饱三件事。群必须养在牧场地块上，一块牧场只养一群。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Herd {
    /// 持久身份。
    pub id: EntityId,
    /// 所在地点；冗余存一份，免得每次先查地块。
    pub location: EntityId,
    /// 放牧的牧场地块。
    pub parcel: EntityId,
    /// 品种 id（breeds.json：0 牛、1 羊、2 猪、3 鸡、4 马）。
    pub breed: u16,
    /// 存栏头数，至少一头。
    pub head_count: u32,
    /// 体况，千分之一：吃得饱就涨，长期饿着就掉，掉到零全群死光。
    pub condition_bp: BasisPoints,
    /// 昨天吃到几分饱，千分之一；喂料时算出来的，落库供查看。
    pub fed_bp: BasisPoints,
    /// 最高一头多少天大。
    pub age_ticks: u32,
}

/// 下一个该发的畜群 id。
#[must_use]
pub fn herd_id_after(state: &crate::state::WorldState, planned: u64) -> EntityId {
    let highest = state
        .material
        .herds
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest
        .saturating_add(1)
        .saturating_add(u128::from(planned));
    EntityId::from_parts(EntityKind::Herd, counter).expect("a fresh counter is valid")
}

/// 开一群时先放几头。
pub const HERD_START_HEAD: u32 = 3;

/// 开群时每头要从本地账本扣多少克口粮垫底。
pub const HERD_FOUND_FEED_GRAMS: i64 = 25;

/// 开群时的体况，千分之八千。
pub const HERD_START_CONDITION_BP: i32 = 8_000;

/// 载畜量的分母：每这么多份额的地块养一头（JOB-0120）。
pub const HERD_CAPACITY_DIVISOR: u32 = 500;

/// 一块牧场能养几头：每 `rules.herd_capacity_divisor` 份额一个头位，最少一头。
///
/// 两千份额的乡野牧场（默认分母五百）养四头牛。这条上限既是承载量，也是屠宰的触发
/// 条件：超出头位的部分会被宰掉，所以一群不会无限膨胀。
#[must_use]
pub fn herd_capacity_heads(area_bp: BasisPoints, rules: &crate::rules::WorldRules) -> u32 {
    // 内容包把分母配成 0 会让这里除零，退回旧分母而不是 panic；校验层同样会拒这种包。
    let divisor = i64::from(rules.herd_capacity_divisor.max(1));
    let heads = i64::from(area_bp.get().max(0)) / divisor;
    u32::try_from(heads).unwrap_or(0).max(1)
}

/// 一头一天产出乘上头数、吃饱和体况之后是多少克。
///
/// `per_head × head × fed_bp / 10000 × condition_bp / 10000`。吃饱与体况都是
/// 乘数，所以饿着的群不是不出东西，而是按比例少出。
#[must_use]
pub fn herd_yield_grams(
    per_head: i64,
    head_count: u32,
    fed_bp: BasisPoints,
    condition_bp: BasisPoints,
) -> i64 {
    let head = i64::from(head_count);
    let fed = i64::from(fed_bp.get().clamp(0, BasisPoints::HUNDRED_PERCENT.get()));
    let condition = i64::from(
        condition_bp
            .get()
            .clamp(0, BasisPoints::HUNDRED_PERCENT.get()),
    );
    let grams = per_head.saturating_mul(head).saturating_mul(fed) / 10_000;
    let grams = grams.saturating_mul(condition) / 10_000;
    grams.max(0)
}

/// 体况一天变多少：吃饱（万分之一万）涨五百，饿死（零）掉五百，半饱不动。
///
/// 也就是 `(fed_bp - 5000) / 10`：从半饱开始，吃满两千分点提五百点，二十天从零
/// 养到满；反过来饿了四十天就全群死光。这条式子让喂不喂得饱成为看得见的差别。
#[must_use]
pub fn condition_after(condition_bp: BasisPoints, fed_bp: BasisPoints) -> BasisPoints {
    let full = i64::from(BasisPoints::HUNDRED_PERCENT.get());
    let fed = i64::from(fed_bp.get().clamp(0, BasisPoints::HUNDRED_PERCENT.get()));
    let current = i64::from(
        condition_bp
            .get()
            .clamp(0, BasisPoints::HUNDRED_PERCENT.get()),
    );
    let delta = (fed - full / 2) / 10;
    let next = (current + delta).clamp(0, full);
    BasisPoints::new(i32::try_from(next).unwrap_or(0))
}

/// 一群一天要吃多少料：`feed × 头数`，按千分比折算到吃饱程度之前先用。
#[must_use]
pub fn herd_feed_per_day(feed: &[(u16, i64)], head_count: u32) -> Vec<(u16, i64)> {
    let head = i64::from(head_count);
    feed.iter()
        .map(|(good, grams)| (*good, grams.saturating_mul(head)))
        .filter(|(_, grams)| *grams > 0)
        .collect()
}

/// 一条矿脉（JOB-0104）。
///
/// 矿地过去是无限的：地块在手，`extraction_system` 每天都能出矿石。矿脉把这件事
/// 变成有限的——一块矿地上有一条脉，脉里有储量，采一点少一点，采空了这块地只剩
/// 石头。储量按地块面积发，所以「有多大地方」和「有多少矿」是同一个数。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Deposit {
    /// 持久身份。
    pub id: EntityId,
    /// 所在地点，冗余存一份。
    pub location: EntityId,
    /// 压着矿脉的那块矿地。
    pub parcel: EntityId,
    /// 挖出来的是什么货（目前只有 [`crate::state::GoodId::ORE`]）。
    pub good: GoodId,
    /// 起初埋了多少克。
    pub reserve_g: Grams,
    /// 至今挖走多少克；`reserve_g - mined_g` 就是还能挖多少。
    pub mined_g: Grams,
}

impl Deposit {
    /// 还能挖多少克，不会是负数。
    #[must_use]
    pub fn remaining_g(&self) -> Grams {
        let left = self.reserve_g.get().saturating_sub(self.mined_g.get());
        Grams::new(left.max(0))
    }

    /// 是否已经采空。
    #[must_use]
    pub fn is_exhausted(&self) -> bool {
        self.remaining_g().get() <= 0
    }
}

/// 下一个该发的矿脉 id。
#[must_use]
pub fn deposit_id_after(state: &crate::state::WorldState, planned: u64) -> EntityId {
    let highest = state
        .material
        .deposits
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest
        .saturating_add(1)
        .saturating_add(u128::from(planned));
    EntityId::from_parts(EntityKind::Deposit, counter).expect("a fresh counter is valid")
}

/// 每千分之一地块份额里埋多少克矿。
///
/// 乡野矿地是两千份额，也就是四千克矿石。满员矿地一天出五十克（JOB-0098 的标定），
/// 所以一条脉够挖八十天——短到在一代人里能看见采空，长到不会让矿地当天枯竭。
pub const DEPOSIT_RESERVE_G_PER_AREA_BP: i64 = 2;

/// 一块矿地该埋多少矿：`area_bp × 每份额储量`。
#[must_use]
pub fn deposit_reserve_for(area_bp: BasisPoints) -> Grams {
    Grams::new(
        i64::from(area_bp.get())
            .max(0)
            .saturating_mul(DEPOSIT_RESERVE_G_PER_AREA_BP),
    )
}

/// 一段在途行程（在途运输）。
///
/// 有它在的时候 [`Vehicle::location`] 仍然停在出发地：「车在路上」是一条行程事实，
/// 不是一条位置事实。地点只在到站那一笔 `SetVehicleArrived` 里才挪，所以按地点找车
/// 的人在到站之前看到的还是「车还没走」，货也不会在两头同时被算上。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transit {
    /// 从哪儿出发。
    pub origin: EntityId,
    /// 要去哪儿。
    pub destination: EntityId,
    /// 哪一 tick 到站（含这一 tick）。
    pub arrive_tick: Tick,
}

/// 一辆载具（JOB-0104）。
///
/// 载具是造出来的，不是生成器摆出来的：它由一座落成的载具作品（板车/小船/飞机）
/// 派生，记着自己是哪座作品造出来的，所以一天只会派生出这一辆，不会重复。
/// 载重来自作品定义乘以完好度：用得越旧，一趟拉得越少。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Vehicle {
    /// 持久身份。
    pub id: EntityId,
    /// 造出它的那座载具作品。
    pub structure: EntityId,
    /// 现在停在哪。
    pub location: EntityId,
    /// 作品 id（works.json：6 板车、7 小船、8 飞机）。
    pub work: u16,
    /// 车上装着的货：出发时装上，到站卸空。
    ///
    /// 在途期间它就是那批还没卸的货——卸完之后由到站那笔 `SetVehicleCargo` 清空。
    pub cargo: BTreeMap<GoodId, Grams>,
    /// 完好度，千分之一：每跑一趟掉一点，掉得越多拉得越少。
    pub condition_bp: BasisPoints,
    /// 在途行程；`None` 表示车就停在 [`Vehicle::location`]。
    ///
    /// 带 `serde(default)` 是因为这个键是后加的：旧快照里没有它，读出来就是「不在途」，
    /// 与旧语义（一趟在同一 tick 里跑完）完全一致，不需要迁移代码。
    #[serde(default)]
    pub in_transit: Option<Transit>,
}

impl Vehicle {
    /// 车上现在一共装了多少克。
    #[must_use]
    pub fn load_g(&self) -> Grams {
        let total: i64 = self.cargo.values().map(|grams| grams.get()).sum();
        Grams::new(total.max(0))
    }
}

/// 下一个该发的载具 id。
#[must_use]
pub fn vehicle_id_after(state: &crate::state::WorldState, planned: u64) -> EntityId {
    let highest = state
        .material
        .vehicles
        .keys()
        .map(|id| id.counter())
        .max()
        .unwrap_or(0);
    let counter = highest
        .saturating_add(1)
        .saturating_add(u128::from(planned));
    EntityId::from_parts(EntityKind::Vehicle, counter).expect("a fresh counter is valid")
}

/// 新车出厂时的完好度。
pub const VEHICLE_START_CONDITION_BP: i32 = 10_000;

/// 没烧燃料就跑一趟，完好度掉多少千分点。
///
/// 有燃料的载具只要烧料，不掉完好度；料不够的车就只能硬扛，跑二十趟散了架似的
/// 越拉越少。这条是「烧燃料」在世界里的落点：燃料不是装饰，是省车的钱。
pub const VEHICLE_WEAR_BP_PER_TRIP: i32 = 500;

/// 载具烧的燃料：木炭（货号 25）。
pub const VEHICLE_FUEL_GOOD: u16 = 25;

/// 每运一千克货要烧多少千分比的燃料。
///
/// 百分之二：拉两百克货烧四克炭。
pub const VEHICLE_FUEL_BP: i64 = 200;

/// 一辆载具此刻能拉多少克：作品载重乘完好度。
#[must_use]
pub fn vehicle_capacity(work_capacity: u32, condition_bp: BasisPoints) -> i64 {
    let base = i64::from(work_capacity);
    let ceiling = BasisPoints::HUNDRED_PERCENT.get();
    let condition = i64::from(condition_bp.get().clamp(0, ceiling));
    base.saturating_mul(condition) / i64::from(ceiling)
}

/// 一趟要烧多少克燃料：`shipment × VEHICLE_FUEL_BP / 10000`，至少一克。
#[must_use]
pub fn vehicle_fuel_for(shipment_g: i64) -> i64 {
    let fuel = shipment_g.max(0).saturating_mul(VEHICLE_FUEL_BP) / 10_000;
    fuel.max(1)
}

/// 物质层事件种类的机器码（JOB-0118）。
///
/// 这些是「已经发生在世界里的物质事实」：房子落成或塌了、田收了、畜群添了口或出了栏、
/// 矿采空了、车出发或到站。它们都不记录「创建」——新实体的号在同一条 change set 里
/// 才落地，事件校验用 tick 前的状态，所以创建类事实一律不事件化。
/// 一座建筑落成（施工进度第一次到满）。
pub const EVENT_STRUCTURE_BUILT: &str = "material.structure_built";
/// 一座建筑被修好一段（完好度按基点上升）。
pub const EVENT_STRUCTURE_REPAIRED: &str = "material.structure_repaired";
/// 一座建筑塌了（完好度归零被清出状态）。
pub const EVENT_STRUCTURE_COLLAPSED: &str = "material.structure_collapsed";
/// 一块田收了一季（收进本地粮食账本的克数）。
pub const EVENT_FIELD_HARVESTED: &str = "material.field_harvested";
/// 一群家畜添了新口（新生之后的总头数）。
pub const EVENT_HERD_CALVED: &str = "material.herd_calved";
/// 一群家畜出了栏（屠宰之后的剩余头数）。
pub const EVENT_HERD_SLAUGHTERED: &str = "material.herd_slaughtered";
/// 一群家畜死光了（体况归零被清出状态）。
pub const EVENT_HERD_LOST: &str = "material.herd_lost";
/// 一条矿脉采空了。
pub const EVENT_DEPOSIT_EXHAUSTED: &str = "material.deposit_exhausted";
/// 一辆载具出发了（payload 是预计到达的 tick）。
pub const EVENT_VEHICLE_DEPARTED: &str = "material.vehicle_departed";
/// 一辆载具到站了。
pub const EVENT_VEHICLE_ARRIVED: &str = "material.vehicle_arrived";

/// 造一条物质层事件草稿。
///
/// 六个系统各自持有自己的 `SYSTEM_ID`，所以系统号由调用方传进来；种类名写错（含大写、
/// 空格等）会把 `KindId` 的错误原样包成 `InvalidChange`，不静默吞掉。
///
/// # Errors
///
/// 种类名不是合法的 `KindId` 时返回 [`crate::error::SystemError::InvalidChange`]。
pub fn material_event(
    kind: &'static str,
    system: world_domain::SystemId,
    subject: EntityId,
    payload: Vec<u8>,
) -> Result<crate::change::EventDraft, crate::error::SystemError> {
    material_event_with_cause(kind, system, subject, payload, None)
}

/// 造一条物质层事件草稿，并写明它由哪条已提交的事实引起（R5a）。
///
/// [`material_event`] 是它不带因果边的简写：绝大多数物质事件（落成、修缮、出栏……）的因
/// 是状态而不是事实，硬补一条边就是编造。只有真正答得出「谁引起」的那一类才走这里
/// （例如载具到站由同车的出发引起）。
///
/// # Errors
///
/// 同 [`material_event`]。
pub fn material_event_with_cause(
    kind: &'static str,
    system: world_domain::SystemId,
    subject: EntityId,
    payload: Vec<u8>,
    caused_by: Option<world_domain::CausedBy>,
) -> Result<crate::change::EventDraft, crate::error::SystemError> {
    let kind = world_domain::KindId::new(kind).map_err(|source| {
        crate::error::SystemError::InvalidChange {
            system,
            detail: source.to_string(),
        }
    })?;
    let draft =
        crate::change::EventDraft::new(kind, world_domain::EventActor::System(system), subject)
            .with_payload(world_domain::Payload::new(payload));
    Ok(match caused_by {
        Some(cause) => draft.with_caused_by(cause),
        None => draft,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_takes_its_own_growing_time_to_ripen() {
        // 小麦 180 tick 一季：一天 24 tick，所以一天长一千三百三十三个千分点，八天到顶。
        assert_eq!(growth_per_day(180), 1333);
        assert_eq!(growth_per_day(24), 10_000);
        assert_eq!(growth_per_day(60), 4000);
        // 除不尽的往下取整，宁可晚一 tick 熟；零或荒诞值不会把田卡死。
        assert_eq!(growth_per_day(0), 10_000);
        assert_eq!(growth_per_day(1), 10_000);
    }

    #[test]
    fn a_flush_field_yields_twenty_times_its_unit_harvest() {
        // 一块两千份额的地收一百二十克单产的二十倍：两千四。季节与供水都刚好满分。
        let grams = harvest_grams(120, BasisPoints::new(2_000), 10_000, 6_000, 6_000, 10_000);
        assert_eq!(grams, Grams::new(2_400));
    }

    #[test]
    fn a_dry_field_yields_in_proportion_to_the_water_it_got() {
        // 要六千单位水的作物只拿到三千：产量减半。
        let dry = harvest_grams(120, BasisPoints::new(2_000), 10_000, 6_000, 3_000, 10_000);
        assert_eq!(dry, Grams::new(1_200));
        // 供水超过需求不会多收。
        let wet = harvest_grams(120, BasisPoints::new(2_000), 10_000, 6_000, 9_000, 10_000);
        assert_eq!(wet, Grams::new(2_400));
    }

    #[test]
    fn a_bad_season_shrinks_the_harvest() {
        let lean = harvest_grams(120, BasisPoints::new(2_000), 5_000, 6_000, 6_000, 10_000);
        assert_eq!(lean, Grams::new(1_200));
    }

    #[test]
    fn the_builtin_crops_are_the_content_pack_ones() {
        // 内置作物表与 assets/content/templates/crops.json 一一对应；这条测试是那份对应的
        // 编译期一侧的锚点。
        assert_eq!(CROPS.len(), 7);
        assert_eq!(CROPS[0].code, "wheat");
        assert_eq!(CROPS[0].harvest_good, 0);
        assert_eq!(CROPS[6].code, "flax");
        assert!(CROPS.iter().all(|crop| crop.grow_ticks >= 60));
    }

    #[test]
    fn a_pasture_holds_one_head_per_five_hundred_share_points() {
        // 两千份额的乡野牧场养四头，再小也至少养一头：承载量既是上限也是屠宰的触发点。
        let rules = crate::rules::WorldRules::default();
        assert_eq!(herd_capacity_heads(BasisPoints::new(2_000), &rules), 4);
        assert_eq!(herd_capacity_heads(BasisPoints::new(500), &rules), 1);
        assert_eq!(herd_capacity_heads(BasisPoints::new(120), &rules), 1);
        assert_eq!(herd_capacity_heads(BasisPoints::new(0), &rules), 1);
    }

    #[test]
    fn a_smaller_divisor_lets_the_same_pasture_hold_more_heads() {
        let mut rules = crate::rules::WorldRules::default();
        let pasture = BasisPoints::new(2_000);
        assert_eq!(herd_capacity_heads(pasture, &rules), 4);
        // 分母从五百降到两百五：同一块地能养八头。
        rules.herd_capacity_divisor = 250;
        assert_eq!(
            herd_capacity_heads(pasture, &rules),
            8,
            "分母调小一半，载畜量翻倍"
        );
        // 分母调大：四个头位变成一个。
        rules.herd_capacity_divisor = 2_000;
        assert_eq!(herd_capacity_heads(pasture, &rules), 1);
        // 配成 0 时按 1 处理：内容包校验会拒绝 0，这里只是保证运行期不除零。
        rules.herd_capacity_divisor = 0;
        assert_eq!(herd_capacity_heads(pasture, &rules), 2_000);
    }

    #[test]
    fn a_herd_yields_by_heads_fed_and_condition() {
        // 一头八百克奶乘三头，满饱、体况八成五：两千零四十克。
        let full = BasisPoints::HUNDRED_PERCENT;
        assert_eq!(
            herd_yield_grams(800, 3, full, BasisPoints::new(8_500)),
            2_040
        );
        // 饿着不出东西，不是出错。
        assert_eq!(herd_yield_grams(800, 3, BasisPoints::new(0), full), 0);
        // 体况为零同样是零。
        assert_eq!(herd_yield_grams(800, 3, full, BasisPoints::new(0)), 0);
    }

    #[test]
    fn condition_follows_how_well_the_herd_ate() {
        // 满饱一天涨五百点，半饱不动，一口没吃掉五百点；两头都钳在零到一万之间。
        let full = BasisPoints::HUNDRED_PERCENT;
        assert_eq!(
            condition_after(BasisPoints::new(8_000), full),
            BasisPoints::new(8_500)
        );
        assert_eq!(
            condition_after(BasisPoints::new(8_000), BasisPoints::new(5_000)),
            BasisPoints::new(8_000)
        );
        assert_eq!(
            condition_after(BasisPoints::new(8_000), BasisPoints::new(0)),
            BasisPoints::new(7_500)
        );
        assert_eq!(condition_after(BasisPoints::new(9_900), full), full);
        assert_eq!(
            condition_after(BasisPoints::new(200), BasisPoints::new(0)),
            BasisPoints::new(0)
        );
    }

    #[test]
    fn a_herd_eats_its_feed_times_its_heads() {
        // 牛一天二十克，三头六十克；零头的料不收。
        assert_eq!(herd_feed_per_day(&[(0, 20)], 3), vec![(0, 60)]);
        assert_eq!(herd_feed_per_day(&[(0, 20), (1, 0)], 2), vec![(0, 40)]);
    }

    #[test]
    fn the_builtin_breeds_are_the_content_pack_ones() {
        // 内置品种表与 assets/content/templates/breeds.json 一一对应：这条测试是那份对应的
        // 编译期一侧的锚点。
        assert_eq!(BREEDS.len(), 5);
        assert_eq!(BREEDS[0].code, "cattle");
        assert_eq!(BREEDS[4].code, "horse");
        assert!(BREEDS.iter().all(|breed| breed.feed.len() == 1));
    }
    #[test]
    fn a_field_is_ripe_only_at_a_hundred_percent() {
        let mut field = Field {
            id: EntityId::from_parts(EntityKind::Field, 1).expect("field id"),
            location: EntityId::from_parts(EntityKind::Location, 1).expect("location id"),
            parcel: EntityId::from_parts(EntityKind::Parcel, 1).expect("parcel id"),
            crop: 0,
            area_bp: BasisPoints::new(2_000),
            growth_bp: BasisPoints::new(9_999),
            harvests: 0,
        };
        assert!(!field.is_ripe());
        field.growth_bp = BasisPoints::HUNDRED_PERCENT;
        assert!(field.is_ripe());
    }
    #[test]
    fn a_mine_holds_two_grams_of_ore_per_share_point() {
        // 乡野矿地两千份额：四千克矿石。满员一天挖五十克，够挖八十天。
        assert_eq!(
            deposit_reserve_for(BasisPoints::new(2_000)),
            Grams::new(4_000)
        );
        assert_eq!(deposit_reserve_for(BasisPoints::ZERO), Grams::ZERO);
    }

    #[test]
    fn a_deposit_runs_out_and_then_stays_empty() {
        let mut deposit = Deposit {
            id: EntityId::from_parts(EntityKind::Deposit, 1).expect("deposit id"),
            location: EntityId::from_parts(EntityKind::Location, 1).expect("location id"),
            parcel: EntityId::from_parts(EntityKind::Parcel, 1).expect("parcel id"),
            good: GoodId::ORE,
            reserve_g: Grams::new(4_000),
            mined_g: Grams::ZERO,
        };
        assert_eq!(deposit.remaining_g(), Grams::new(4_000));
        assert!(!deposit.is_exhausted());
        deposit.mined_g = Grams::new(4_000);
        assert_eq!(deposit.remaining_g(), Grams::ZERO);
        assert!(deposit.is_exhausted());
        // 采过头也不会算成负数。
        deposit.mined_g = Grams::new(4_500);
        assert_eq!(deposit.remaining_g(), Grams::ZERO);
        assert!(deposit.is_exhausted());
    }

    #[test]
    fn a_cart_carries_its_capacity_times_its_condition() {
        // 板车容量两百克：全新拉两百，半好拉一百，废了拉不动。
        assert_eq!(vehicle_capacity(200, BasisPoints::HUNDRED_PERCENT), 200);
        assert_eq!(vehicle_capacity(200, BasisPoints::new(5_000)), 100);
        assert_eq!(vehicle_capacity(200, BasisPoints::ZERO), 0);
        // 载重为零的「载具」（车间一类）什么都不拉。
        assert_eq!(vehicle_capacity(0, BasisPoints::HUNDRED_PERCENT), 0);
    }

    #[test]
    fn a_trip_needs_a_small_share_of_fuel_in_charcoal() {
        // 百分之二，向上取到一克：一趟再短也要烧一点。
        assert_eq!(vehicle_fuel_for(200), 4);
        assert_eq!(vehicle_fuel_for(1), 1);
        assert_eq!(vehicle_fuel_for(0), 1);
    }
}
