//! 供水账：水源（子流域）→ 水厂 → 管网 → 用户四段的账（R6）。
//!
//! # 这一层做账，不做网
//!
//! `docs/12` 第 213 行把「电网、管网、真实流体、热量传导」列为不做；R6 反转的只是**供水账**
//! 那一段。所以这里没有管径、没有节点水头、没有拓扑求解，也没有压力场——**假造一个没人能验
//! 的压力场比不做压力更糟**（`jobs/r6-water-grid-market/design.md` §1.2）。
//!
//! 「压力简化」在本仓的正解是一句话：**供给 ≤ 需求，缺口显式记账**。
//!
//! # 四段账
//!
//! | 段 | 量 | 单位 |
//! |---|---|---|
//! | 水源 | 当日产流 `runoff_ml_day[25]` | mL |
//! | 水源 | 当日取水 `abstracted_ml_day[25]` | mL |
//! | 水源 | 当日未取走、进河道 `to_channel_ml_day[25]` | mL |
//! | 水厂 | 处理损失 `treatment_loss_ppm` | ppm |
//! | 管网 | 输配损失 `loss_ppm` | ppm |
//! | 用户 | 每地点的需求 / 供给 / 缺口 | mL |
//! | 账 | 年度累计（产流 / 取水 / 进河道 / 损失 + 每地点三项） | mL |
//!
//! # 五条闭合断言（容差全部为 0）
//!
//! `advance_day` 的返回值必须同时满足：
//!
//! ```text
//! B  runoff_ml_day[c] == Σ{ cell ∈ 子流域 c } (flux.runoff × 10_000 m²)
//! C  abstracted_ml_day[c] == Σ{ site ∈ c } supplied_ml_day[site] + lost_ml_day[c]
//! D  runoff_ml_day[c] − abstracted_ml_day[c] − to_channel_ml_day[c] == ΔS[c]
//! E  shortfall_ml_day == demand_ml_day − supplied_ml_day，且 0 ≤ supplied ≤ demand
//! ```
//!
//! D 里的 `ΔS[c] = stored_ml[c](今天) − stored_ml[c](昨天)`：R8 加上蓄水之后，账上多了一项
//! **存量变化**。当天降雨要么被取走、要么流进河道、要么存进水库；反过来，水库放水补取水时
//! `ΔS` 为负。**这一项不能省**——省掉它，取水超过当天产流的那部分就成了凭空生出来的水。
//!
//! # 蓄水的进出顺序
//!
//! 一天之内按这个顺序落账（[`advance_day`] 的主循环）：
//!
//! 1. **可用池** `available = runoff_ml_day[c] + stored_ml[c]`（后者是昨天的存量）；
//! 2. **取水** `abstracted = min(available, 许可份额, 原水需求)`——旱天也能从水库取水，
//!    这是「零产流的日子不一定绝收」的唯一机制；
//! 3. **临时余额** `tentative = stored_ml[c] − abstracted + runoff_ml_day[c]`；
//! 4. **收盘**：`stored_ml[c] = min(tentative, storage_capacity_ml[c])`，超出容量的那一截
//!    `to_channel_ml_day[c] = tentative − stored_ml[c]` 进河道。
//!
//! 第 3 步的写法是这一层最容易写错的地方：**不能写成「昨天库存 + 剩余水」**，因为剩余水里
//! 已经含了昨天库存那一笔，那样库存会被算两遍、`ΔS` 凭空翻倍。写成「昨天库存 + 产流 − 取水」
//! 才逐位等于 `storage_delta`。
//!
//! A（逐格水账 `CellFlux::imbalance() == 0`）由 `world-hydro` 保证，R4 已证，这一层只复验。
//!
//! # 余数规则（写死，不许随遍历实现漂）
//!
//! * 份额 `share_ppm × cap` 除不尽时，余数记给**编号最小的那块**；
//! * 一块的供给池按需求分给地点时向下取整，余数同样记给**该块 id 最小的站点**。
//!
//! 两条都照 `economy::tax_on` 的先例（向下取整，余数去向显式），不丢水、不凭空生水。
//!
//! # 溯源
//!
//! 本段整体 `SEEDED`：份额切法是**程序化补值**（25 块均分，OPEN-35），取水许可
//! `cap_ml_day` 是**业务约束**（OPEN-34，不是实测），人均生活用水与漏损率是**设计默认**。
//! 全仓没有一条真实用水统计支撑它们，所以这一批的 D 级天花板是 **D2**，不是 D3。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use world_domain::EntityId;
use world_domain::units::{Micrometres, Millilitres, SquareMetres};
use world_hydro::basin::{CellFlux, Grid};

/// 子流域块数：20 × 50 的网格按 4 列 × 10 行聚成 5 × 5 = 25 块。
///
/// 直接引用 `world-hydro` 的定标常数，不在本 crate 重抄一份（同一件事只能有一个权威来源）。
pub const SUBCATCHMENTS: usize = world_hydro::calibration::SUBCATCHMENTS;

/// 每块子流域的默认取水份额，ppm：25 × 40,000 = 1,000,000。
///
/// OPEN-34 的 `watershed_share`。**业务约束，不是实测**：25 块均分只是「还没有真实水权制度」
/// 时的占位（OPEN-35 同口径），相对任何真实流域边界均未校准。
pub const DEFAULT_SHARE_PPM: i64 = 1_000_000 / SUBCATCHMENTS as i64;

/// 全流域每日取水许可，立方米/日（OPEN-34 的 `watershed_cap_m3`）。
///
/// # 取值的来历（R9 起是 1:1 量级参照，不是随手拍的）
///
/// 10 km² 流域、年径流 500 mm（温带流域的常见量级）→ 年径流
/// `10 × 10⁶ m² × 0.5 m = 5,000,000 m³/年`，折日均 **13,699 m³/日**。许可取这个日均产流，
/// 含义是「许可的量级与流域自己的来水相当」——它仍然是**业务约束**（OPEN-34），但**不再是一个
/// 与流域来水脱钩的常数**。
///
/// # 为什么从 8,000 改到 13,699（R9）
///
/// 旧的 8,000 是「10 km² 养活上万人」那个尺度的自洽值。R9 把农业需水按 1:1 重标之后，
/// 一个默认世界（1,000 人 + 14 块 14.29 公顷耕地）的日需求是
/// `150 m³（生活）+ 14 × 595 m³（耕地）= 8,483 m³/日`——**比 8,000 多 483 m³**。
/// 于是每一天都差一点，`water.shortage` 从 0 条变成 365 条：不是干旱，是**许可被顶在边界上**。
///
/// 那 365 条短缺是「账对、参数错」的典型症状：账没算错，是尺度和流域脱钩了。
///
/// # 它仍然是约束
///
/// 13,699 是**年均**产流，而单日产流随降雨波动（本仓 35% 的日降雨概率下，雨天一天的产流
/// 远高于此）。所以它照样会在暴雨日截断取水，`to_channel_ml_day` 照样不为零——**约束还在，
/// 只是不再与需求贴身**。
pub const DEFAULT_WATERSHED_CAP_M3_PER_DAY: i64 = 13_699;

/// 每日取水许可，毫升：由立方米换算，走 `Millilitres::PER_CUBIC_METRE`。
pub const DEFAULT_WATERSHED_CAP_ML_PER_DAY: i64 =
    DEFAULT_WATERSHED_CAP_M3_PER_DAY * Millilitres::PER_CUBIC_METRE;

/// 人均生活用水，毫升/人/日：150 L。
///
/// **设计默认**：本仓没有任何真实用水统计，`docs/13` 只给出产流系数一个实测出处。这个数属于
/// 需求侧，不属于 `world-hydro` 的水文物理，所以登记在这里而不是 `CALIBRATION.md`。
pub const PER_CAPITA_ML_PER_DAY: i64 = 150 * Millilitres::PER_LITRE;

/// 水厂处理损失，ppm：3% 在净化流程里损失掉。**设计默认**，不是某个水厂的实测回收率。
pub const DEFAULT_TREATMENT_LOSS_PPM: i64 = 30_000;

/// 管网输配损失，ppm：8% 在管里漏掉。**设计默认**，不是任何一份管网漏损统计。
pub const DEFAULT_LOSS_PPM: i64 = 80_000;

/// ppm 的分母。
pub const PPM_DENOMINATOR: i64 = 1_000_000;

/// 蓄水容量相当于多少天的取水许可：每块的 `storage_capacity_ml = cap_ml_day × 份额 × STORAGE_DAYS`。
///
/// **设计默认（SEEDED），不是实测。** 真实水库常备 60–180 天供水，但本仓没有任何一手数据
/// 能指出这 10 km² 流域的水库有多大，所以这个数照 `CALIBRATION.md` §1.2 的口径登记为设计默认，
/// 与 `AREA_BP_PER_ML_DAY` 同一档，进不了「实测」。
///
/// 取 90 天（落在那条经验区间的正中）的理由是**让蓄水能跨过一个旱季**：本仓的降雨是每天
/// 独立的 572‰ 抓阄（`hydrology_system::RAIN_CHANCE_PER_MILLE`，Alptal 湿润日频率），
/// 平均连旱约 2–3 天、尾部能到二三十天。容量小于十天时水库在旱季开头就见底，蓄水这一层等于没加；容量给到一年以上，
/// 水库又永远装不满，`ΔS` 常年为正、账上看不出「放水」这条分支。90 天两头都不落空。
///
/// 它**不是**一个可以被引用为「本流域水库容量」的数：换流域要换这一项，且必须重新登记。
pub const STORAGE_DAYS: i64 = 90;

/// 「这个地点今天没喝够」的事件类型（R6）。
///
/// 设计文档 §5.2 的结论：产流→取水→供水这一段里**唯一值得发的事件**是它。上游的降雨与产流
/// 都不是事件（雨由 RNG 现算、产流是 `apply_day` 的返回值），所以这条事件的 `caused_by`
/// 只能是 `None`——照 `needs_system` 的写法：找不到就报缺，不编造一条因果。
pub const EVENT_KIND_WATER_SHORTAGE: &str = "water.shortage";

/// 缺水事件的载荷长度：`demand_ml(8) supplied_ml(8) shortfall_ml(8)`。
///
/// 定长、小端、可解码（见 [`decode_water_shortage`]）：离线读者要能反解出「今天要多少、
/// 给了多少、差多少」，否则「缺水」只剩一个地点 id 和一句结论。
pub const WATER_SHORTAGE_PAYLOAD_LEN: usize = 24;

/// 编码一条缺水事件的载荷，定长 [`WATER_SHORTAGE_PAYLOAD_LEN`] 字节。
#[must_use]
pub fn encode_water_shortage(demand_ml: i64, supplied_ml: i64, shortfall_ml: i64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(WATER_SHORTAGE_PAYLOAD_LEN);
    payload.extend_from_slice(&demand_ml.to_le_bytes());
    payload.extend_from_slice(&supplied_ml.to_le_bytes());
    payload.extend_from_slice(&shortfall_ml.to_le_bytes());
    payload
}

/// 反解一条缺水事件的载荷；长度不对就返回 `None`。
///
/// 解码失败不是「尽力而为」：载荷是本仓自己写的定长格式，别的长度只能是版本错配。
#[must_use]
pub fn decode_water_shortage(bytes: &[u8]) -> Option<(i64, i64, i64)> {
    if bytes.len() != WATER_SHORTAGE_PAYLOAD_LEN {
        return None;
    }
    Some((
        i64::from_le_bytes(bytes[0..8].try_into().ok()?),
        i64::from_le_bytes(bytes[8..16].try_into().ok()?),
        i64::from_le_bytes(bytes[16..24].try_into().ok()?),
    ))
}

/// 水账自己会失败的那几种情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterError {
    /// 产流数组的块数与网格声明的块数对不上。
    SubcatchmentCountMismatch {
        /// 实际拿到的块数。
        blocks: usize,
    },
    /// 逐格产流换算体积时溢出。
    VolumeOverflow {
        /// 哪一步。
        context: &'static str,
    },
    /// 份额表加起来不是 1,000,000 ppm。
    ShareTotalNotFull {
        /// 实际的总额。
        total_ppm: i64,
    },
    /// 份额、损失率或人均用水越出合法范围。
    ParameterOutOfRange {
        /// 哪个参数。
        field: &'static str,
        /// 实际取值。
        value: i64,
    },
    /// 站点声明的子流域编号越界。
    UnknownSubcatchment {
        /// 越界的块号。
        index: u8,
    },
}

impl std::fmt::Display for WaterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SubcatchmentCountMismatch { blocks } => {
                write!(formatter, "子流域块数是 {blocks}，应为 {SUBCATCHMENTS}")
            }
            Self::VolumeOverflow { context } => write!(formatter, "{context}时体积换算溢出"),
            Self::ShareTotalNotFull { total_ppm } => {
                write!(
                    formatter,
                    "取水份额合计 {total_ppm} ppm，应为 {PPM_DENOMINATOR}"
                )
            }
            Self::ParameterOutOfRange { field, value } => {
                write!(formatter, "水账参数 {field} 取值 {value} 越界")
            }
            Self::UnknownSubcatchment { index } => write!(formatter, "子流域编号 {index} 越界"),
        }
    }
}

impl std::error::Error for WaterError {}

/// 一个地点在这一世界里的用水账。
///
/// `subcatchment` 是本批**唯一的新空间事实**：`Region.x/y` 是 JOB-0064 的运输网格（纬度带 ×
/// 内陆度），与 20 × 50 的水文网格不是同一个坐标系，所以映射单独记在这里，不去改 `Location` /
/// `Region` / `Basin`。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaterSite {
    /// 该地点落在哪一块子流域（0 … 24）。
    ///
    /// **程序化补值（SEEDED）**：把区域的 `x`（0 … 14 的纬度带）与 `y`（0 … 2 的内陆度）线性
    /// 缩放到 5 × 5 块。**这是均匀切块的二次投影，不是流域边界**，分辨率 0.4 km²，相对真实
    /// 流域边界未校准（OPEN-35）。
    pub subcatchment: u8,
    /// 当日需求，毫升。
    pub demand_ml_day: i64,
    /// 当日供给，毫升。恒 ≤ `demand_ml_day`。
    pub supplied_ml_day: i64,
    /// 当日缺口，毫升，`demand − supplied`，恒 ≥ 0。
    ///
    /// **不许用调整值抹平**（`docs/14` §71 / §249）：缺口是「缺水」这件事唯一的判据，抹平它
    /// 等于把缺水改成没事发生。
    pub shortfall_ml_day: i64,
    /// 年度累计需求，毫升。
    pub demand_ml_year: i64,
    /// 年度累计供给，毫升。
    pub supplied_ml_year: i64,
    /// 年度累计缺口，毫升。
    pub shortfall_ml_year: i64,
    /// 当日生活用水需求，毫升（R46：调水只补这一笔的上限）。
    pub domestic_demand_ml_day: i64,
}

/// 这一世界的供水账（R6）。
///
/// # 为什么年度累计进状态
///
/// 日志有 `crate::retention::DURABLE_KEEP = 2_000` 的实时段上限，一年 365 天的逐日事件会被搬
/// 进归档，而 `world-sim` **不读归档**。年度闭合因而必须能从状态直接读出来，而不是靠事件
/// 算术：跑完一年，账还在。
///
/// # 为什么不复用 `GoodLedger`
///
/// `GoodLedger` 是「克 + 钱」的账，水是体积且**不走市场报价**。硬塞会让货账与水账共用一个
/// 类型，而 `docs/13` §5.1 要求两者分开核。
///
/// # 字段顺序就是 postcard 编码顺序
///
/// 与 `WorldState` 同一条规矩：只能追加，不能重排。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WaterNet {
    /// 各子流域的取水份额，ppm，长度 [`SUBCATCHMENTS`]，合计必须是 1,000,000。
    pub share_ppm: Vec<i64>,
    /// 当日产流，毫升。
    pub runoff_ml_day: Vec<i64>,
    /// 当日取水（从子流域取走的原水），毫升。
    pub abstracted_ml_day: Vec<i64>,
    /// 当日未取走、进河道的产流，毫升。
    ///
    /// **不记它账本就有个洞**：产流减去取水的那部分水去哪了说不清。
    pub to_channel_ml_day: Vec<i64>,
    /// 当日损失（处理 + 输配 + 取水后没送出去的部分），毫升。
    pub lost_ml_day: Vec<i64>,
    /// 年度累计产流，毫升。
    pub runoff_ml_year: Vec<i64>,
    /// 年度累计取水，毫升。
    pub abstracted_ml_year: Vec<i64>,
    /// 年度累计进河道，毫升。
    pub to_channel_ml_year: Vec<i64>,
    /// 年度累计损失，毫升。
    pub lost_ml_year: Vec<i64>,
    /// 水厂处理损失率，ppm。
    pub treatment_loss_ppm: i64,
    /// 管网输配损失率，ppm。
    pub loss_ppm: i64,
    /// 每日取水许可（全流域），毫升。OPEN-34 的业务约束。
    pub cap_ml_day: i64,
    /// 人均生活用水，毫升/人/日。
    pub per_capita_ml_day: i64,
    /// 每地点的用水账，按 `EntityId` 排序，遍历序确定。
    pub sites: BTreeMap<EntityId, WaterSite>,
    /// 各子流域当前蓄水量，毫升，长度 [`SUBCATCHMENTS`]，恒落在 `0 … storage_capacity_ml`。
    ///
    /// **为什么进状态而不是算出来**（R8）：蓄水量是**存量**，重放必须读回来，与
    /// `state.hydro.basin` 的逐格土壤水同一条判据——它是 25 个随世界变化的数，不是当天输入的
    /// 纯函数。只追加在末尾：postcard 是位置编码，重排会让旧字节悄悄读成别的值。
    pub stored_ml: Vec<i64>,
    /// 各子流域的蓄水容量，毫升，长度 [`SUBCATCHMENTS`]。
    ///
    /// **设计默认（SEEDED）**：按每块的取水许可份额乘 [`STORAGE_DAYS`] 天算出来，见
    /// [`WaterNet::default`]。换流域换一套容量，所以要能随快照读回来。
    pub storage_capacity_ml: Vec<i64>,
    /// 当日从别块调入本块的净水量，毫升，长度 [`SUBCATCHMENTS`]（R46）。
    ///
    /// **不进蓄水**：调来的水当天就分给站点，`supplied_ml_day` 增加、`stored_ml` 不变。
    /// 供水侧的 C 断言因此是 `abstracted + transferred_in == supplied + lost`。
    pub transferred_in_ml_day: Vec<i64>,
    /// 当日从本块调出的原水量，毫升，长度 [`SUBCATCHMENTS`]（R46）。
    ///
    /// **从蓄水取**：调出与 [`Self::transfer_lost_ml_day`] 一起扣减 `stored_ml`，不经过取水
    /// 许可。D 断言因此多两项 `−transferred_out −transfer_lost`。
    pub transferred_out_ml_day: Vec<i64>,
    /// 当日调出路上损失的水量，毫升，长度 [`SUBCATCHMENTS`]（R46）。
    ///
    /// 与 `lost_ml_day`（水厂 + 管网损失）分开记：后者是「取水到供给」的账，前者是「跨块
    /// 输水」的账，混在一起会让 C 断言说不出是哪一段丢的水。
    pub transfer_lost_ml_day: Vec<i64>,
    /// 累计调入，毫升，长度 [`SUBCATCHMENTS`]（R46）。
    pub transferred_in_ml_year: Vec<i64>,
    /// 累计调出，毫升，长度 [`SUBCATCHMENTS`]（R46）。
    pub transferred_out_ml_year: Vec<i64>,
    /// 累计调水路上损失，毫升，长度 [`SUBCATCHMENTS`]（R46）。
    pub transfer_lost_ml_year: Vec<i64>,
}

impl Default for WaterNet {
    /// 空网：25 块零账、份额均分、设计默认的损失率与许可。
    ///
    /// 给设计默认而不是全零，是因为「换了流域换一套约束」这件事要能在状态里读回来；全零的
    /// 许可等于「一份水也取不到」，那不是一个缺省的世界，而是一个坏掉的世界。
    fn default() -> Self {
        Self {
            share_ppm: vec![DEFAULT_SHARE_PPM; SUBCATCHMENTS],
            runoff_ml_day: vec![0; SUBCATCHMENTS],
            abstracted_ml_day: vec![0; SUBCATCHMENTS],
            to_channel_ml_day: vec![0; SUBCATCHMENTS],
            lost_ml_day: vec![0; SUBCATCHMENTS],
            runoff_ml_year: vec![0; SUBCATCHMENTS],
            abstracted_ml_year: vec![0; SUBCATCHMENTS],
            to_channel_ml_year: vec![0; SUBCATCHMENTS],
            lost_ml_year: vec![0; SUBCATCHMENTS],
            treatment_loss_ppm: DEFAULT_TREATMENT_LOSS_PPM,
            loss_ppm: DEFAULT_LOSS_PPM,
            cap_ml_day: DEFAULT_WATERSHED_CAP_ML_PER_DAY,
            per_capita_ml_day: PER_CAPITA_ML_PER_DAY,
            sites: BTreeMap::new(),
            // 蓄水从空库起步：世界第 0 天是作者写好的世界，`hydro` 段的土壤水有初始值
            // （`INITIAL_SOIL_UM`），但水库没有——凭空给一个半满的水库等于给世界白送一笔水，
            // 而这笔水会立刻进 `ΔS`，让第一天的账对不上任何输入。
            stored_ml: vec![0; SUBCATCHMENTS],
            storage_capacity_ml: default_storage_capacity(),
            transferred_in_ml_day: vec![0; SUBCATCHMENTS],
            transferred_out_ml_day: vec![0; SUBCATCHMENTS],
            transfer_lost_ml_day: vec![0; SUBCATCHMENTS],
            transferred_in_ml_year: vec![0; SUBCATCHMENTS],
            transferred_out_ml_year: vec![0; SUBCATCHMENTS],
            transfer_lost_ml_year: vec![0; SUBCATCHMENTS],
        }
    }
}

/// 设计默认的每块蓄水容量，毫升：`cap_ml_day × 份额 × STORAGE_DAYS`。
///
/// 用**许可**而不是「多年平均产流」定容量，是因为许可才是这个世界承认的取水规模：一座按
/// 许可量备 90 天水的水库，正好能在连旱 90 天里照常供水。用产流定容量会把 `STORAGE_DAYS`
/// 混进一个降雨频率的估计里，而那是另一个没有一手数据的数。
///
/// 除不尽的零头记给编号最小的块（与 [`split_cap`] 同一条余数规则），所以 25 块容量之和
/// 逐位等于 `cap_ml_day × STORAGE_DAYS`——**账上不会凭空多出或少掉一口水**。
fn default_storage_capacity() -> Vec<i64> {
    let shares: Vec<i64> = vec![DEFAULT_SHARE_PPM; SUBCATCHMENTS];
    split_cap(
        DEFAULT_WATERSHED_CAP_ML_PER_DAY.saturating_mul(STORAGE_DAYS),
        &shares,
    )
}

/// 把区域坐标投到 5 × 5 块上（SEEDED，均匀切块的二次投影，不是流域边界）。
///
/// `x` 是纬度带（0 赤道，往极地数，本仓数据里是 0 … 14），`y` 是内陆度（0 海岸、1 内陆、
/// 2 高原）。两轴各线性缩放到 5 档，编号 `行块 × 5 + 列块`，与
/// `world_hydro::CellIndex::subcatchment` 的编号方式一致。
#[must_use]
pub fn subcatchment_for_region(x: u16, y: u16) -> u8 {
    // 15 个纬度带、3 档内陆度；先缩放到 0 … 4 再夹住上界，越界输入不会算出块号 ≥ 25。
    let column = (i64::from(x) * 5 / 15).clamp(0, 4);
    let row = (i64::from(y) * 5 / 3).clamp(0, 4);
    u8::try_from(row * 5 + column).unwrap_or(0)
}

/// 把逐格产流按 25 块子流域汇总成体积（断言 B）。
///
/// 一格一次求和，顺序是 `Grid::cells` 的行主序，不依赖任何容器遍历序。体积换算只走
/// [`Millilitres::from_depth_and_area`]（`1 µm × 1 m² = 1 mL`），本 crate 不写第二份乘法。
///
/// **不用** `Basin::route_subcatchments`：它的输出形状对，但那是设计暴雨（`world-hydro` 的
/// `storm` 路径）专用的整块径流，复用会把暴雨语义带进逐日账。
///
/// # Errors
///
/// 逐格定位越界、体积换算溢出或块号越界时返回 [`WaterError`]。
pub fn runoff_by_subcatchment(fluxes: &[CellFlux]) -> Result<Vec<i64>, WaterError> {
    let area: SquareMetres = Grid::cell_area();
    let mut volumes = vec![0_i64; SUBCATCHMENTS];
    for (index, flux) in fluxes.iter().enumerate() {
        let cell = world_hydro::basin::CellIndex::from_linear(index).map_err(|_| {
            WaterError::VolumeOverflow {
                context: "逐格产流定位",
            }
        })?;
        let volume = Millilitres::from_depth_and_area(Micrometres::new(flux.runoff.get()), area)
            .ok_or(WaterError::VolumeOverflow {
                context: "逐格产流换算体积",
            })?;
        let block = cell.subcatchment();
        let slot = volumes
            .get_mut(block)
            .ok_or(WaterError::UnknownSubcatchment {
                index: u8::try_from(block).unwrap_or(u8::MAX),
            })?;
        *slot = slot
            .checked_add(volume.get())
            .ok_or(WaterError::VolumeOverflow {
                context: "子流域汇聚",
            })?;
    }
    Ok(volumes)
}

/// 一个地点的需求输入：落在哪一块、要多少水。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiteDemand {
    /// 子流域编号。
    pub subcatchment: u8,
    /// 当日需求，毫升。
    pub demand_ml: i64,
    /// 当日**生活用水**需求，毫升（R46：调水的上限只认这一笔）。
    ///
    /// 跨区调水是文明层保居民喝水的机制，不补贴农业灌溉：农业缺口只能靠本地水，否则
    /// 一个连通的水网会把所有站点都补到满水，水账就失去了「哪里缺水」的意义。
    pub domestic_demand_ml: i64,
}

/// 一天的水账结果，连同「约束前」的反事实。
///
/// 「约束前」只做报表，**不进状态**：它是产流的纯函数，同一份输入永远同一个结果，所以重放
/// 读得回来，没有必要把它也编码进快照（`docs/09` 的 OPEN-34 要求报表两行，没要求两份状态）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayLedger {
    /// 这一天的账（也是要写进状态的下一份 `WaterNet`）。
    pub water: WaterNet,
    /// 约束前：把取水许可拿掉（`abstractable = runoff`）时的取水总量，毫升。
    pub unconstrained_abstracted_ml: i64,
    /// 约束前这一天的缺口总量，毫升。
    pub unconstrained_shortfall_ml: i64,
    /// 约束前有缺口的站点数。
    pub unconstrained_shortage_sites: usize,
    /// 约束后有缺口的站点数。
    pub shortage_sites: usize,
}

/// 推进一天：产流 → 取水（受许可约束）→ 处理 → 输配 → 分配到站点。
///
/// 参数 `sites` 是「今天有谁要水、各自落在哪一块」，由调用方从已提交状态里数出来（人口 ×
/// 人均用水），本函数不读状态。返回的 `WaterNet` 满足模块文档里的 B/C/D/E 四条。
///
/// # Errors
///
/// 份额表长度或合计不对、参数越界、站点块号越界、体积换算溢出时返回 [`WaterError`]。
pub fn advance_day(
    previous: &WaterNet,
    runoff_ml_day: &[i64],
    sites: &BTreeMap<EntityId, SiteDemand>,
) -> Result<DayLedger, WaterError> {
    if runoff_ml_day.len() != SUBCATCHMENTS {
        return Err(WaterError::SubcatchmentCountMismatch {
            blocks: runoff_ml_day.len(),
        });
    }
    if previous.share_ppm.len() != SUBCATCHMENTS {
        return Err(WaterError::SubcatchmentCountMismatch {
            blocks: previous.share_ppm.len(),
        });
    }
    let share_total: i64 = previous.share_ppm.iter().copied().sum();
    if share_total != PPM_DENOMINATOR {
        return Err(WaterError::ShareTotalNotFull {
            total_ppm: share_total,
        });
    }
    require_ppm("treatment_loss_ppm", previous.treatment_loss_ppm)?;
    require_ppm("loss_ppm", previous.loss_ppm)?;
    if previous.cap_ml_day < 0 {
        return Err(WaterError::ParameterOutOfRange {
            field: "cap_ml_day",
            value: previous.cap_ml_day,
        });
    }
    if previous.per_capita_ml_day < 0 {
        return Err(WaterError::ParameterOutOfRange {
            field: "per_capita_ml_day",
            value: previous.per_capita_ml_day,
        });
    }

    // 每块的需求：站点按 id 升序遍历，所以同一份输入永远同一份需求表。
    let mut demand_by_block = [0_i64; SUBCATCHMENTS];
    for demand in sites.values() {
        let block = usize::from(demand.subcatchment);
        let slot = demand_by_block
            .get_mut(block)
            .ok_or(WaterError::UnknownSubcatchment {
                index: demand.subcatchment,
            })?;
        *slot = slot
            .checked_add(demand.demand_ml)
            .ok_or(WaterError::VolumeOverflow {
                context: "子流域需求汇总",
            })?;
    }

    let mut water = previous.clone();
    water.runoff_ml_day = runoff_ml_day.to_vec();
    water.abstracted_ml_day = vec![0; SUBCATCHMENTS];
    water.to_channel_ml_day = vec![0; SUBCATCHMENTS];
    water.lost_ml_day = vec![0; SUBCATCHMENTS];
    // R46：调水的三个日账每天清零；年度累计（`*_ml_year`）保留。
    water.transferred_in_ml_day = vec![0; SUBCATCHMENTS];
    water.transferred_out_ml_day = vec![0; SUBCATCHMENTS];
    water.transfer_lost_ml_day = vec![0; SUBCATCHMENTS];

    // 许可按份额切到 25 块；除不尽的零头记给编号最小的块（余数规则写死在这里）。
    let caps = split_cap(previous.cap_ml_day, &previous.share_ppm);

    // 蓄水容量与存量必须与块数对齐：读的是 25 个随世界变化的数，长度不对就是坏账，不猜。
    if previous.stored_ml.len() != SUBCATCHMENTS {
        return Err(WaterError::SubcatchmentCountMismatch {
            blocks: previous.stored_ml.len(),
        });
    }
    if previous.storage_capacity_ml.len() != SUBCATCHMENTS {
        return Err(WaterError::SubcatchmentCountMismatch {
            blocks: previous.storage_capacity_ml.len(),
        });
    }
    water.stored_ml = vec![0; SUBCATCHMENTS];

    let mut pool_by_block = [0_i64; SUBCATCHMENTS];
    for (block, pool) in pool_by_block.iter_mut().enumerate() {
        let runoff = runoff_ml_day[block];
        // 今天能用的水 = 当天产流 + 昨天的存量（R8）。水库放水就是这里多出来的那一截，
        // 也是「零产流的日子仍可能供水」的唯一来源。
        let stored_before = previous.stored_ml[block];
        if !(0..=previous.storage_capacity_ml[block]).contains(&stored_before) {
            return Err(WaterError::ParameterOutOfRange {
                field: "stored_ml",
                value: stored_before,
            });
        }
        let capacity = previous.storage_capacity_ml[block];
        let available = runoff
            .checked_add(stored_before)
            .ok_or(WaterError::VolumeOverflow {
                context: "当日产流与存量相加",
            })?;
        let abstractable = available.min(caps[block]);
        // 需要多少原水才能送出 demand：把两级损失（水厂 + 管网）折进需求里再向上取整。
        let needed = raw_need(demand_by_block[block], previous)?;
        let abstracted = abstractable.min(needed);
        let treated =
            abstracted * (PPM_DENOMINATOR - previous.treatment_loss_ppm) / PPM_DENOMINATOR;
        let delivered = treated * (PPM_DENOMINATOR - previous.loss_ppm) / PPM_DENOMINATOR;
        let served = delivered.min(demand_by_block[block]);
        // 损失取残差：取水减去真正送出去的那部分。这样 C 断言按定义成立，而且损失里既含按 ppm
        // 算的两级损失，也含取整余量——账上没有洞，也没有被抹平的数。
        let lost = abstracted - served;
        // 取完之后剩下的水先补蓄水（到容量为止），装不下的才进河道。
        //
        // 账要这样算：库存的**临时余额**是「昨天的库存 + 今天产流 − 今天取水」，超过容量的
        // 那一截溢出去进河道，剩下的就是收盘库存。**不能写成「昨天库存 + 剩余水」**——
        // 剩余水里已经含了昨天库存那一笔，那样会把库存算两遍，`ΔS` 凭空翻倍。
        let tentative = stored_before
            .checked_add(runoff)
            .and_then(|value| value.checked_sub(abstracted))
            .ok_or(WaterError::VolumeOverflow {
                context: "库存临时余额",
            })?;
        let stored_after = tentative.min(capacity);
        let to_channel = tentative - stored_after;
        water.abstracted_ml_day[block] = abstracted;
        water.to_channel_ml_day[block] = to_channel;
        water.lost_ml_day[block] = lost;
        water.stored_ml[block] = stored_after;
        *pool = served;
        water.runoff_ml_year[block] =
            water.runoff_ml_year[block]
                .checked_add(runoff)
                .ok_or(WaterError::VolumeOverflow {
                    context: "年度产流累计",
                })?;
        water.abstracted_ml_year[block] = water.abstracted_ml_year[block]
            .checked_add(abstracted)
            .ok_or(WaterError::VolumeOverflow {
            context: "年度取水累计",
        })?;
        water.to_channel_ml_year[block] = water.to_channel_ml_year[block]
            .checked_add(to_channel)
            .ok_or(WaterError::VolumeOverflow {
            context: "年度进河道累计",
        })?;
        water.lost_ml_year[block] =
            water.lost_ml_year[block]
                .checked_add(lost)
                .ok_or(WaterError::VolumeOverflow {
                    context: "年度损失累计",
                })?;
    }

    // 每块的供给池按需求分给站点，向下取整，余数给该块 id 最小的站点。
    let mut supplied: BTreeMap<EntityId, i64> = BTreeMap::new();
    for (block, pool) in pool_by_block.iter().enumerate() {
        let members: Vec<(EntityId, i64)> = sites
            .iter()
            .filter(|(_, demand)| usize::from(demand.subcatchment) == block)
            .map(|(id, demand)| (*id, demand.demand_ml))
            .collect();
        for (id, amount) in split_pool(*pool, &members, demand_by_block[block]) {
            supplied.insert(id, amount);
        }
    }

    water.sites = BTreeMap::new();
    for (id, demand) in sites {
        let delivered = supplied.get(id).copied().unwrap_or(0);
        let shortfall = demand.demand_ml - delivered;
        let before = previous.sites.get(id).copied().unwrap_or_default();
        let site = WaterSite {
            subcatchment: demand.subcatchment,
            demand_ml_day: demand.demand_ml,
            supplied_ml_day: delivered,
            shortfall_ml_day: shortfall,
            demand_ml_year: before.demand_ml_year + demand.demand_ml,
            supplied_ml_year: before.supplied_ml_year + delivered,
            shortfall_ml_year: before.shortfall_ml_year + shortfall,
            domestic_demand_ml_day: demand.domestic_demand_ml,
        };
        water.sites.insert(*id, site);
    }

    // 约束前：把许可拿掉，看缺口还剩多少。两行都进报表，哪怕它们一模一样。
    let (unconstrained_abstracted, unconstrained_shortfall, unconstrained_sites) =
        unconstrained_day(previous, runoff_ml_day, sites)?;

    let shortage_sites = water
        .sites
        .values()
        .filter(|site| site.shortfall_ml_day > 0)
        .count();

    Ok(DayLedger {
        water,
        unconstrained_abstracted_ml: unconstrained_abstracted,
        unconstrained_shortfall_ml: unconstrained_shortfall,
        unconstrained_shortage_sites: unconstrained_sites,
        shortage_sites,
    })
}

/// 约束前的反事实：`abstractable = runoff`（不看许可，**也不看蓄水**）。
///
/// R8 加上蓄水之后这一行故意不含库存：它的用途是回答「许可咬住了多少」，掺进库存就再也
/// 分不清是许可还是水库在起作用。库存那一份的对照是 [`advance_day`] 的实测行。
fn unconstrained_day(
    previous: &WaterNet,
    runoff_ml_day: &[i64],
    sites: &BTreeMap<EntityId, SiteDemand>,
) -> Result<(i64, i64, usize), WaterError> {
    let mut total_abstracted = 0_i64;
    let mut total_shortfall = 0_i64;
    let mut shortage_sites = 0usize;
    let mut demand_by_block = [0_i64; SUBCATCHMENTS];
    for demand in sites.values() {
        let block = usize::from(demand.subcatchment);
        if let Some(slot) = demand_by_block.get_mut(block) {
            *slot += demand.demand_ml;
        }
    }
    let mut pool_by_block = [0_i64; SUBCATCHMENTS];
    for block in 0..SUBCATCHMENTS {
        let needed = raw_need(demand_by_block[block], previous)?;
        let abstracted = runoff_ml_day[block].min(needed);
        let treated =
            abstracted * (PPM_DENOMINATOR - previous.treatment_loss_ppm) / PPM_DENOMINATOR;
        let delivered = treated * (PPM_DENOMINATOR - previous.loss_ppm) / PPM_DENOMINATOR;
        total_abstracted += abstracted;
        pool_by_block[block] = delivered;
    }
    for demand in sites.values() {
        let block = usize::from(demand.subcatchment);
        let block_demand = demand_by_block[block];
        let pool = pool_by_block[block];
        let mine = if block_demand == 0 {
            0
        } else {
            demand.demand_ml * pool / block_demand
        };
        let shortfall = (demand.demand_ml - mine).max(0);
        if shortfall > 0 {
            shortage_sites += 1;
            total_shortfall += shortfall;
        }
    }
    Ok((total_abstracted, total_shortfall, shortage_sites))
}

/// 校验一个 ppm 参数落在 `0 … 1,000,000` 内。
fn require_ppm(field: &'static str, value: i64) -> Result<(), WaterError> {
    if (0..=PPM_DENOMINATOR).contains(&value) {
        Ok(())
    } else {
        Err(WaterError::ParameterOutOfRange { field, value })
    }
}

/// 把全流域许可按份额切到 25 块，除不尽的零头记给编号最小的块。
fn split_cap(cap_ml_day: i64, share_ppm: &[i64]) -> Vec<i64> {
    // `许可 × 份额` 两个 i64 相乘可以溢出，中间精度走 i128（与 `raw_need` 同一条理由）。
    let mut caps: Vec<i64> = share_ppm
        .iter()
        .map(|share| {
            i64::try_from(i128::from(cap_ml_day) * i128::from(*share) / i128::from(PPM_DENOMINATOR))
                .unwrap_or(i64::MAX)
        })
        .collect();
    let handed_out: i64 = caps.iter().copied().sum();
    let remainder = cap_ml_day - handed_out;
    if let Some(first) = caps.first_mut() {
        *first += remainder;
    }
    caps
}

/// 一块的供给池按需求分给站点：向下取整，余数给该块 id 最小的站点。
fn split_pool(pool: i64, members: &[(EntityId, i64)], block_demand: i64) -> Vec<(EntityId, i64)> {
    if members.is_empty() || pool <= 0 || block_demand <= 0 {
        return members.iter().map(|(id, _)| (*id, 0)).collect();
    }
    let mut out: Vec<(EntityId, i64)> = Vec::with_capacity(members.len());
    let mut handed_out = 0_i64;
    for (id, demand) in members {
        // 每一份都不许超过它自己的需求：需求为 0 的站点（今天没人）一滴都不该拿到，
        // 否则「供给 ≤ 需求」这条断言当场破，而那是被抹平过的另一种写法。
        let share = (demand * pool / block_demand).min(*demand);
        handed_out += share;
        out.push((*id, share));
    }
    // 余数按 id 升序补给**还差得最多**的成员，一人一毫升地补到用完为止；谁的缺口先补满
    // 就跳到下一个。这样余数不会落到一个需求已经满足的站点上（那会让供给超过需求）。
    let mut remainder = pool - handed_out;
    while remainder > 0 {
        let mut progressed = false;
        for (index, (_, demand)) in members.iter().enumerate() {
            if remainder == 0 {
                break;
            }
            let slot = &mut out[index].1;
            if *slot < *demand {
                *slot += 1;
                remainder -= 1;
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    out
}

/// 送出 `demand` 毫升需要多少原水：把水厂与管网两级损失折进需求，再向上取整。
fn raw_need(demand: i64, water: &WaterNet) -> Result<i64, WaterError> {
    if demand <= 0 {
        return Ok(0);
    }
    let treated_factor = PPM_DENOMINATOR - water.treatment_loss_ppm;
    let delivered_factor = PPM_DENOMINATOR - water.loss_ppm;
    let denominator = i128::from(treated_factor) * i128::from(delivered_factor);
    if denominator <= 0 {
        return Err(WaterError::ParameterOutOfRange {
            field: "loss_ppm",
            value: water.loss_ppm,
        });
    }
    let numerator = i128::from(demand) * i128::from(PPM_DENOMINATOR) * i128::from(PPM_DENOMINATOR);
    // 向上取整：宁可多取一点点（多出来的进损失），也不能因为取整让一个人喝不到水。
    let needed = (numerator + denominator - 1) / denominator;
    i64::try_from(needed).map_err(|_| WaterError::VolumeOverflow {
        context: "需求折算原水",
    })
}

/// 一个世界的年度水账摘要，报表用。
///
/// 五项都是「从状态里数出来」的：年度闭合断言因而与日志留存无关（见 [`WaterNet`] 的说明）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaterYearSummary {
    /// 年度产流合计，毫升。
    pub runoff_ml: i64,
    /// 年度取水合计，毫升。
    pub abstracted_ml: i64,
    /// 年度进河道合计，毫升。
    pub to_channel_ml: i64,
    /// 年度损失合计，毫升。
    pub lost_ml: i64,
    /// 年度供给合计（站点侧），毫升。
    pub supplied_ml: i64,
    /// 年度需求合计（站点侧），毫升。
    pub demand_ml: i64,
    /// 年度缺口合计（站点侧），毫升。
    pub shortfall_ml: i64,
    /// 年末各块蓄水合计，毫升（R8：存量，不是流量）。
    ///
    /// 年度 D 断言 `runoff − abstracted − to_channel == 年末存量 − 年初存量` 要用它；年初存量
    /// 不进状态（账只记今天），由调用方自己记住——报表因此把「存量」与「净增量」分开给。
    pub stored_ml: i64,
    /// 年度调入合计，毫升（R46）。
    pub transferred_in_ml: i64,
    /// 年度调出合计，毫升（R46）。
    pub transferred_out_ml: i64,
    /// 年度调水路上损失合计，毫升（R46）。
    ///
    /// 年度 D 断言因此是
    /// `runoff − abstracted − to_channel − transferred_out − transfer_lost == ΔS`。
    pub transfer_lost_ml: i64,
}

impl WaterNet {
    /// 年度摘要：全部从状态里数出来，不读日志。
    ///
    /// R8 起多两项蓄水。年度 D 断言因此是
    /// `runoff_ml − abstracted_ml − to_channel_ml == stored_ml − stored_start_ml`：一年里
    /// 降雨要么被取走、要么进河道、要么留在库里，**容差 0**。
    #[must_use]
    pub fn year_summary(&self) -> WaterYearSummary {
        WaterYearSummary {
            runoff_ml: self.runoff_ml_year.iter().copied().sum(),
            abstracted_ml: self.abstracted_ml_year.iter().copied().sum(),
            to_channel_ml: self.to_channel_ml_year.iter().copied().sum(),
            lost_ml: self.lost_ml_year.iter().copied().sum(),
            supplied_ml: self.sites.values().map(|site| site.supplied_ml_year).sum(),
            demand_ml: self.sites.values().map(|site| site.demand_ml_year).sum(),
            shortfall_ml: self.sites.values().map(|site| site.shortfall_ml_year).sum(),
            stored_ml: self.stored_ml.iter().copied().sum(),
            transferred_in_ml: self.transferred_in_ml_year.iter().copied().sum(),
            transferred_out_ml: self.transferred_out_ml_year.iter().copied().sum(),
            transfer_lost_ml: self.transfer_lost_ml_year.iter().copied().sum(),
        }
    }

    /// 四条闭合断言（B/C/D/E 里属于本段的部分），逐条检查；返回第一条不成立的原因。
    ///
    /// 容差全部为 0：整数水账不该有舍入余地，容差本身就是一块遮羞布。
    ///
    /// # D 断言去哪了
    ///
    /// R8 加了蓄水之后，D 变成 `runoff − abstracted − to_channel == ΔS[c]`，而 `ΔS` 必须跟
    /// **昨天**的 `stored_ml` 比。`WaterNet` 只写今天，所以这一条单独成函数
    /// [`Self::closure_error_against`]；本函数只做不需要历史的那几条（C 与 E）。
    ///
    /// 两者不是两套规则：`closure_error_against` 先调本函数，再补 D。
    #[must_use]
    pub fn closure_error(&self) -> Option<String> {
        if self.runoff_ml_day.len() != SUBCATCHMENTS
            || self.abstracted_ml_day.len() != SUBCATCHMENTS
            || self.to_channel_ml_day.len() != SUBCATCHMENTS
            || self.lost_ml_day.len() != SUBCATCHMENTS
            || self.stored_ml.len() != SUBCATCHMENTS
            || self.storage_capacity_ml.len() != SUBCATCHMENTS
            || self.transferred_in_ml_day.len() != SUBCATCHMENTS
            || self.transferred_out_ml_day.len() != SUBCATCHMENTS
            || self.transfer_lost_ml_day.len() != SUBCATCHMENTS
            || self.transferred_in_ml_year.len() != SUBCATCHMENTS
            || self.transferred_out_ml_year.len() != SUBCATCHMENTS
            || self.transfer_lost_ml_year.len() != SUBCATCHMENTS
        {
            return Some("日账数组的块数与子流域数不一致".to_string());
        }
        for block in 0..SUBCATCHMENTS {
            // C：取水 + 调入 = 各站点供给 + 损失（R46 起调入是供水侧的第二个来源）
            let supplied: i64 = self
                .sites
                .values()
                .filter(|site| usize::from(site.subcatchment) == block)
                .map(|site| site.supplied_ml_day)
                .sum();
            if self.abstracted_ml_day[block] + self.transferred_in_ml_day[block]
                != supplied + self.lost_ml_day[block]
            {
                return Some(format!(
                    "第 {block} 块取水 {} + 调入 {} ≠ 供给 {supplied} + 损失 {}",
                    self.abstracted_ml_day[block],
                    self.transferred_in_ml_day[block],
                    self.lost_ml_day[block]
                ));
            }
            // 存量必须落在 0 … 容量：越界的存量会让下一天的 available 变成负的或凭空多出。
            if self.stored_ml[block] < 0 || self.stored_ml[block] > self.storage_capacity_ml[block]
            {
                return Some(format!(
                    "第 {block} 块蓄水 {} 越出 0 … {}",
                    self.stored_ml[block], self.storage_capacity_ml[block]
                ));
            }
            // 调水的三个数组都不许为负：负的调入/调出等于反过来记一笔账。
            if self.transferred_in_ml_day[block] < 0
                || self.transferred_out_ml_day[block] < 0
                || self.transfer_lost_ml_day[block] < 0
            {
                return Some(format!("第 {block} 块的调水量为负"));
            }
        }
        // T：调出 = 调入 + 路上损失（容差 0；调水不是取水，不该在 C 里出现净增）
        let out_total: i64 = self.transferred_out_ml_day.iter().copied().sum();
        let in_total: i64 = self.transferred_in_ml_day.iter().copied().sum();
        let lost_total: i64 = self.transfer_lost_ml_day.iter().copied().sum();
        if out_total != in_total + lost_total {
            return Some(format!(
                "调出 {out_total} ≠ 调入 {in_total} + 路上损失 {lost_total}"
            ));
        }
        // E：缺口不抹平
        for (id, site) in &self.sites {
            if site.supplied_ml_day < 0 || site.demand_ml_day < 0 {
                return Some(format!("站点 {id:?} 的需求或供给为负"));
            }
            if site.supplied_ml_day > site.demand_ml_day {
                return Some(format!("站点 {id:?} 的供给超过需求"));
            }
            if site.shortfall_ml_day != site.demand_ml_day - site.supplied_ml_day
                || site.shortfall_ml_day < 0
            {
                return Some(format!("站点 {id:?} 的缺口不等于需求减供给"));
            }
            if usize::from(site.subcatchment) >= SUBCATCHMENTS {
                return Some(format!("站点 {id:?} 的子流域编号越界"));
            }
        }
        None
    }

    /// R8 的 D 断言：`runoff − abstracted − to_channel == ΔS`，容差 0。
    ///
    /// 参数 `stored_before` 是**昨天**收盘时的存量。传 `None` 表示「这是这一层账的第一天，
    /// 昨天没有库」——那时 `ΔS` 只能按 `stored_ml` 全为 0 来读，本函数因此直接拿全零比对，
    /// 不放过任何一天。
    ///
    /// 语义：当天降雨要么被取走、要么流进河道、要么存进水库；反过来水库放水补取水时
    /// `ΔS` 为负。这一条**不能省**——省掉它，取水超过当天产流的那部分就成了凭空生出来的水。
    #[must_use]
    pub fn closure_error_against(&self, stored_before: Option<&[i64]>) -> Option<String> {
        if let Some(reason) = self.closure_error() {
            return Some(reason);
        }
        let zeros = vec![0_i64; SUBCATCHMENTS];
        let before = stored_before.unwrap_or(&zeros);
        if before.len() != SUBCATCHMENTS {
            return Some("上一天的蓄水数组与子流域数不一致".to_string());
        }
        for (block, delta) in self
            .stored_ml
            .iter()
            .zip(before.iter())
            .map(|(after, was)| after - was)
            .enumerate()
        {
            let left = self.runoff_ml_day[block]
                - self.abstracted_ml_day[block]
                - self.to_channel_ml_day[block]
                - self.transferred_out_ml_day[block]
                - self.transfer_lost_ml_day[block];
            if left != delta {
                return Some(format!(
                    "第 {block} 块产流 {} − 取水 {} − 进河道 {} − 调出 {} − 调水损失 {} = {left} ≠ 蓄水变化 {delta}",
                    self.runoff_ml_day[block],
                    self.abstracted_ml_day[block],
                    self.to_channel_ml_day[block],
                    self.transferred_out_ml_day[block],
                    self.transfer_lost_ml_day[block]
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EntityKind;

    fn site(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("测试地点 id")
    }

    /// 每块产流相同的一天：便于把「汇总」与「取水」分开看。
    fn even_runoff(per_block: i64) -> Vec<i64> {
        vec![per_block; SUBCATCHMENTS]
    }

    /// 一份没有需求的站点表。
    fn no_sites() -> BTreeMap<EntityId, SiteDemand> {
        BTreeMap::new()
    }

    #[test]
    fn a_subcatchment_sum_is_the_sum_of_its_cells() {
        // 断言 B：25 块汇总必须等于逐格产流之和，且逐格换算走 world-domain 的唯一换算函数。
        // 造一份每格产流不同的收支表，逐格手算体积再分块加总，最后与汇总结果比对。
        let area = Grid::cell_area();
        let mut fluxes = Vec::with_capacity(Grid::CELLS);
        for index in 0..Grid::CELLS {
            let depth = i64::try_from(index % 977).expect("小整数") + 1;
            fluxes.push(CellFlux {
                rain: Micrometres::new(depth),
                evapotranspiration: Micrometres::ZERO,
                deep_percolation: Micrometres::ZERO,
                runoff: Micrometres::new(depth),
                soil_delta: Micrometres::ZERO,
                interception: Micrometres::ZERO,
            });
        }
        let summary = runoff_by_subcatchment(&fluxes).expect("汇总不该失败");
        let mut expected = vec![0_i64; SUBCATCHMENTS];
        let mut total_cells = 0_i64;
        for (index, flux) in fluxes.iter().enumerate() {
            let cell = world_hydro::basin::CellIndex::from_linear(index).expect("格号合法");
            let volume = Millilitres::from_depth_and_area(flux.runoff, area)
                .expect("体积不溢出")
                .get();
            expected[cell.subcatchment()] += volume;
            total_cells += volume;
        }
        assert_eq!(summary, expected, "逐块汇总必须与逐格产流之和逐位相同");
        assert_eq!(
            summary.iter().sum::<i64>(),
            total_cells,
            "汇总的合计必须等于逐格的合计：一格水都不许漏"
        );
        // 每块 40 格 × 10,000 m²，所以一块的体积 = 该块 40 格的微米之和 × 10,000。
        for (block, volume) in summary.iter().enumerate() {
            let depth: i64 = Grid::cells_of_subcatchment(block)
                .expect("块号合法")
                .map(|cell| fluxes[cell.linear()].runoff.get())
                .sum();
            assert_eq!(
                *volume,
                depth * world_hydro::calibration::CELL_AREA_M2,
                "第 {block} 块的体积必须等于该块 40 格深度之和 × 单格面积"
            );
        }
    }

    #[test]
    fn runoff_is_abstracted_or_reaches_the_channel_and_never_vanishes() {
        // 断言 D：产流 − 取水 − 进河道 = 蓄水变化。这条最容易漏：只做 C 的话，取水少于产流时
        // 账是平的，但水凭空消失了。
        //
        // **R8 改了这条断言，没有删掉它**：蓄水加进来之后账上多了一项「存量变化」，
        // `runoff == abstracted + to_channel` 不再成立（下雨不取的水可以进库而不是进河道）。
        // 新的等式是 `runoff − abstracted − to_channel == ΔS`，容差仍然是 0。
        // 许可大到没有约束力：取水只受需求限制。
        let water = WaterNet {
            cap_ml_day: i64::MAX / 1_000,
            ..WaterNet::default()
        };
        let runoff = even_runoff(5_000_000);
        let mut sites = BTreeMap::new();
        sites.insert(
            site(1),
            SiteDemand {
                subcatchment: 7,
                demand_ml: 1_000_000,
                domestic_demand_ml: 1_000_000,
            },
        );
        let ledger = advance_day(&water, &runoff, &sites).expect("水账不该失败");
        let built = &ledger.water;
        assert_eq!(
            built.closure_error_against(Some(&water.stored_ml)),
            None,
            "闭合断言必须同时成立：{:?}",
            built.closure_error_against(Some(&water.stored_ml))
        );
        for block in 0..SUBCATCHMENTS {
            // R8 的 D：产流 − 取水 − 进河道 = 蓄水变化。
            assert_eq!(
                built.runoff_ml_day[block]
                    - built.abstracted_ml_day[block]
                    - built.to_channel_ml_day[block],
                built.stored_ml[block] - water.stored_ml[block],
                "第 {block} 块：产流减取水减进河道必须正好等于蓄水变化"
            );
            assert_eq!(built.runoff_ml_day[block], 5_000_000);
        }
        // 有需求的那一块真的取了水，其余 24 块一滴都没取。
        assert!(built.abstracted_ml_day[7] > 0, "有需求的块必须取到水");
        assert_eq!(built.to_channel_ml_day[7].min(0), 0);
        for block in 0..SUBCATCHMENTS {
            if block != 7 {
                assert_eq!(built.abstracted_ml_day[block], 0);
                assert_eq!(
                    built.to_channel_ml_day[block] + built.stored_ml[block],
                    5_000_000,
                    "没被取走的产流必须分成「进河道」与「进水库」两笔，一笔都不许消失"
                );
            }
        }
        // 年度累计也闭合：Σ产流年 == Σ取水年 + Σ进河道年 + 蓄水净增量（容差 0）。
        let summary = built.year_summary();
        assert_eq!(
            summary.runoff_ml,
            summary.abstracted_ml + summary.to_channel_ml + summary.stored_ml,
            "年账必须闭合：产流 = 取水 + 进河道 + 年末存量（年初为空库）"
        );
        assert!(
            summary.stored_ml > 0,
            "没被取走的产流必须先补蓄水：容量足够时一滴都不该流出河道"
        );
    }

    #[test]
    fn supply_never_exceeds_demand_and_the_shortfall_is_not_smoothed_away() {
        // 断言 E：缺口 = 需求 − 供给，且供给 ≤ 需求、缺口 ≥ 0。故意让产流为 0，逼出缺口。
        let water = WaterNet::default();
        let runoff = vec![0_i64; SUBCATCHMENTS];
        let mut sites = BTreeMap::new();
        for counter in 1..=3_u128 {
            sites.insert(
                site(counter),
                SiteDemand {
                    subcatchment: 3,
                    demand_ml: 400_000,
                    domestic_demand_ml: 400_000,
                },
            );
        }
        let ledger = advance_day(&water, &runoff, &sites).expect("水账不该失败");
        let built = &ledger.water;
        assert_eq!(built.closure_error(), None, "四条断言必须同时成立");
        assert_eq!(ledger.shortage_sites, 3, "三处都该记缺口");
        let mut total_shortfall = 0;
        for s in built.sites.values() {
            assert_eq!(s.supplied_ml_day, 0, "一滴水都没有，供给必须是 0");
            assert_eq!(s.demand_ml_day, 400_000);
            assert_eq!(s.shortfall_ml_day, 400_000, "缺口不许被抹平");
            assert!(s.supplied_ml_day <= s.demand_ml_day);
            total_shortfall += s.shortfall_ml_day;
        }
        assert_eq!(total_shortfall, 1_200_000);
        // 年度侧同样成立：缺口年累计 = 需求年累计 − 供给年累计。
        let summary = built.year_summary();
        assert_eq!(
            summary.shortfall_ml,
            summary.demand_ml - summary.supplied_ml
        );
        assert_eq!(summary.runoff_ml, 0);
    }

    #[test]
    fn the_abstraction_cap_actually_binds_and_the_report_shows_both_rows() {
        // OPEN-34：报表要同时给「约束前」与「约束后」两行，哪怕两行一样。
        // 这里让许可成为真约束：产流很大，但许可只放行一点点。
        let water = WaterNet {
            cap_ml_day: 100_000,
            ..WaterNet::default()
        };
        let runoff = even_runoff(50_000_000);
        let mut sites = BTreeMap::new();
        sites.insert(
            site(1),
            SiteDemand {
                subcatchment: 0,
                demand_ml: 10_000_000,
                domestic_demand_ml: 10_000_000,
            },
        );
        let ledger = advance_day(&water, &runoff, &sites).expect("水账不该失败");
        assert!(
            ledger.unconstrained_abstracted_ml > ledger.water.abstracted_ml_day.iter().sum::<i64>(),
            "许可必须真的成为约束，否则这一条什么也没证明：约束前 {} 约束后 {}",
            ledger.unconstrained_abstracted_ml,
            ledger.water.abstracted_ml_day.iter().sum::<i64>()
        );
        // 许可是按份额切到 25 块的（跨块调水本批不做），需求全在第 0 块，所以取水就是第 0 块
        // 那一份：100,000 × 40,000 ppm = 4,000 mL。
        let share_of_block = 100_000 * DEFAULT_SHARE_PPM / PPM_DENOMINATOR;
        assert_eq!(
            ledger.water.abstracted_ml_day[0], share_of_block,
            "约束后取水必须正好落在该块的份额上"
        );
        assert_eq!(
            ledger.water.abstracted_ml_day.iter().sum::<i64>(),
            share_of_block,
            "没有需求的块不该取水，跨块调水本批不做"
        );
        assert!(
            ledger.unconstrained_shortfall_ml < ledger.water.year_summary().demand_ml,
            "约束前的缺口也得算出来，不能只给一行"
        );
        assert!(ledger.shortage_sites >= ledger.unconstrained_shortage_sites);
        assert_eq!(ledger.water.closure_error(), None);
    }

    #[test]
    fn a_full_year_closes_with_zero_tolerance() {
        // 跑满一年（365 天 × 25 块 + 两个站点的年度累计），年度闭合断言容差 0。
        const DAYS: i64 = 365;
        let mut water = WaterNet::default();
        let mut sites = BTreeMap::new();
        sites.insert(
            site(1),
            SiteDemand {
                subcatchment: 0,
                demand_ml: 300_000,
                domestic_demand_ml: 300_000,
            },
        );
        sites.insert(
            site(2),
            SiteDemand {
                subcatchment: 12,
                demand_ml: 120_000,
                domestic_demand_ml: 120_000,
            },
        );
        let mut total_runoff = 0_i64;
        for day in 1..=DAYS {
            // 雨的节奏随天变，但完全确定：同一份输入永远同一份账。
            let runoff: Vec<i64> = (0..SUBCATCHMENTS)
                .map(|block| ((day * 7 + block as i64 * 3) % 11) * 900_000)
                .collect();
            total_runoff += runoff.iter().sum::<i64>();
            let ledger = advance_day(&water, &runoff, &sites).expect("水账不该失败");
            assert_eq!(
                ledger.water.closure_error_against(Some(&water.stored_ml)),
                None,
                "第 {day} 天的闭合断言必须成立"
            );
            water = ledger.water;
        }
        let summary = water.year_summary();
        assert_eq!(summary.runoff_ml, total_runoff, "年度产流必须是逐日之和");
        assert_eq!(
            summary.runoff_ml,
            summary.abstracted_ml + summary.to_channel_ml + summary.stored_ml,
            "年账闭合：产流 = 取水 + 进河道 + 年末存量（年初为空库，容差 0）"
        );
        assert_eq!(
            summary.abstracted_ml,
            summary.supplied_ml + summary.lost_ml,
            "年账闭合：取水 = 供水 + 损失（容差 0）"
        );
        assert_eq!(
            summary.shortfall_ml,
            summary.demand_ml - summary.supplied_ml,
            "年账闭合：缺口 = 需求 − 供给（容差 0）"
        );
        assert!(summary.runoff_ml > 0 && summary.abstracted_ml > 0);
        assert_eq!(summary.demand_ml, DAYS * (300_000 + 120_000));
    }

    /// R8 的验收判据：**「部分供给」在结构上可能出现**了。
    ///
    /// 这条测试把库容压到比需求小的量级，跑 4 天连旱：第 1、2 天库存够，满额；第 3 天库存只剩
    /// 一半，**部分供给**；第 4 天空库，一滴没有。三种档位在同一条时间线上依次出现——这正是
    /// R5b 里「结构上不可能」的那一档。
    ///
    /// 为什么不靠默认参数去出这一档：默认库容按取水许可乘 [`STORAGE_DAYS`] 算（2.9e10 mL/块），
    /// 而这个测试世界的日需求是 2,000 mL 量级，差着六个数量级——库永远灌满、永远抽不干。
    /// 这不是 bug，是「一座按许可规模备了 90 天水的水库，喂两块田绰绰有余」的真实结论。
    #[test]
    fn storage_makes_partial_supply_structurally_possible() {
        let capacity = 5_000_000_i64;
        // 从满库起步：这条测试要看的不是「库怎么攒满的」，而是「库里的水怎么放出来」。
        let mut water = WaterNet {
            stored_ml: vec![capacity; SUBCATCHMENTS],
            storage_capacity_ml: vec![capacity; SUBCATCHMENTS],
            ..WaterNet::default()
        };
        let mut sites = BTreeMap::new();
        sites.insert(
            site(1),
            SiteDemand {
                subcatchment: 0,
                demand_ml: 2_000_000,
                domestic_demand_ml: 2_000_000,
            },
        );
        // 一天一滴雨都不下：所有供给只能来自库存。
        let dry = vec![0_i64; SUBCATCHMENTS];
        let mut ratios = Vec::new();
        for _ in 0..4 {
            let ledger = advance_day(&water, &dry, &sites).expect("水账不该失败");
            assert_eq!(
                ledger.water.closure_error_against(Some(&water.stored_ml)),
                None,
                "旱天的账也必须闭合：{:?}",
                ledger.water.closure_error_against(Some(&water.stored_ml))
            );
            let served = ledger.water.sites[&site(1)].supplied_ml_day;
            ratios.push(served * 10_000 / sites[&site(1)].demand_ml);
            water = ledger.water;
        }
        // 满额、满额、部分、一滴没有：区间里三档都在，中间那档就是 R8 要的东西。
        // 满额那两天是 9,999 而不是 10,000：两级损失按 ppm 取整，取整的那点零头算在损失里，
        // 供给因此可能差一毫升。钉死成 10,000 会是假精确，钉「接近满额」才是这条测试的本意。
        assert!(ratios[0] >= 9_900, "满库第一天必须基本喝饱：{}", ratios[0]);
        assert!(ratios[1] >= 9_900, "第二天仍然基本喝饱：{}", ratios[1]);
        assert!(
            ratios[2] > 0 && ratios[2] < 9_900,
            "第三天必须落在「部分供给」这一档：{}",
            ratios[2]
        );
        assert_eq!(ratios[3], 0, "第四天库存抽干，一滴都没有");
        assert_eq!(water.stored_ml[0], 0, "第四天库存必须正好抽干");
        // 第六个数量级那句话的证据：默认库容远大于这个测试世界的日需求。
        assert!(WaterNet::default().storage_capacity_ml[0] > 1_000_000_000);
    }

    /// R8：产流先补库、超出容量的才进河道；库存满了以后一滴都不能再留在库里。
    #[test]
    fn runoff_fills_the_reservoir_before_it_reaches_the_channel() {
        let capacity = 3_000_000_i64;
        let water = WaterNet {
            storage_capacity_ml: vec![capacity; SUBCATCHMENTS],
            ..WaterNet::default()
        };
        // 没有需求：取水为 0，产流要么进库、要么进河道。
        let ledger =
            advance_day(&water, &even_runoff(5_000_000), &no_sites()).expect("水账不该失败");
        let built = &ledger.water;
        for block in 0..SUBCATCHMENTS {
            assert_eq!(built.stored_ml[block], capacity, "库必须先装到容量为止");
            assert_eq!(
                built.to_channel_ml_day[block],
                5_000_000 - capacity,
                "装不下的那一截才进河道"
            );
        }
        // 第二天同样下雨，库已经满了：这一次产流一滴都留不下，全进河道。
        let next = advance_day(built, &even_runoff(5_000_000), &no_sites()).expect("水账不该失败");
        for block in 0..SUBCATCHMENTS {
            assert_eq!(next.water.stored_ml[block], capacity, "满库不再吸水");
            assert_eq!(next.water.to_channel_ml_day[block], 5_000_000);
        }
        assert_eq!(
            next.water.closure_error_against(Some(&built.stored_ml)),
            None,
            "满库的账同样要闭合"
        );
    }

    #[test]
    fn a_bad_share_table_is_refused_instead_of_guessed() {
        let mut water = WaterNet::default();
        water.share_ppm[0] += 1;
        let error = advance_day(&water, &even_runoff(0), &no_sites()).expect_err("份额不对必须拒");
        assert!(
            matches!(error, WaterError::ShareTotalNotFull { .. }),
            "{error:?}"
        );

        let mut short = WaterNet::default();
        short.share_ppm.pop();
        let error = advance_day(&short, &even_runoff(0), &no_sites()).expect_err("块数不对必须拒");
        assert!(
            matches!(error, WaterError::SubcatchmentCountMismatch { .. }),
            "{error:?}"
        );

        let out_of_range = WaterNet {
            loss_ppm: PPM_DENOMINATOR + 1,
            ..WaterNet::default()
        };
        let error =
            advance_day(&out_of_range, &even_runoff(0), &no_sites()).expect_err("损失率越界必须拒");
        assert!(
            matches!(error, WaterError::ParameterOutOfRange { field, .. } if field == "loss_ppm"),
            "{error:?}"
        );
    }

    #[test]
    fn every_region_maps_to_one_of_the_twenty_five_blocks() {
        // 映射是 SEEDED 的二次投影，不是流域边界；这条测试钉的是「值域」与「确定性」。
        let mut seen = std::collections::BTreeSet::new();
        for x in 0..=14_u16 {
            for y in 0..=2_u16 {
                let block = subcatchment_for_region(x, y);
                assert!(
                    usize::from(block) < SUBCATCHMENTS,
                    "({x}, {y}) 投到了 {block}，超出 25 块"
                );
                assert_eq!(block, subcatchment_for_region(x, y), "同一输入必须同一块");
                seen.insert(block);
            }
        }
        assert!(!seen.is_empty());
    }

    #[test]
    fn the_same_input_produces_the_same_ledger_twice() {
        let water = WaterNet {
            cap_ml_day: 3_000_000,
            ..WaterNet::default()
        };
        let runoff = even_runoff(700_000);
        let mut sites = BTreeMap::new();
        sites.insert(
            site(2),
            SiteDemand {
                subcatchment: 4,
                demand_ml: 250_000,
                domestic_demand_ml: 250_000,
            },
        );
        sites.insert(
            site(1),
            SiteDemand {
                subcatchment: 4,
                demand_ml: 250_000,
                domestic_demand_ml: 250_000,
            },
        );
        let first = advance_day(&water, &runoff, &sites).expect("第一次");
        let second = advance_day(&water, &runoff, &sites).expect("第二次");
        assert_eq!(first, second, "同一份输入必须得到逐位相同的账");
        // 余数规则写死：一块的供给池分给两个站点，除不尽的零头给 id 最小的那个。
        let first_site = first
            .water
            .sites
            .get(&site(1))
            .expect("站点 1")
            .supplied_ml_day;
        let second_site = first
            .water
            .sites
            .get(&site(2))
            .expect("站点 2")
            .supplied_ml_day;
        let pool = first_site + second_site;
        assert!(first_site >= second_site, "零头必须归 id 最小的站点");
        assert!(pool > 0);
    }

    /// 报表用的全年实测：跑满 365 天，把取水/供水/漏损/进河道/缺口与 OPEN-34 的
    /// 「约束前 / 约束后」两行都算出来并打印。
    ///
    /// 跑**两档许可**，因为「约束后与约束前一样」本身就是一个必须如实报的结论（设计文档
    /// §1.7 第 3 条：若两行相同，说明 cap 没有约束力，这一批的取水许可是装饰，不许因为它
    /// 好看就省掉约束前那一行）。所以报表同时给「默认许可（不约束）」与「收紧许可（约束）」
    /// 两组，让人一眼看出这条约束什么时候有效。
    ///
    /// 这条测试同时是**证据生成器**：数字随人均用水、许可、雨的节奏变，所以断言只钉关系
    /// （账闭合、约束只会收紧取水），具体数进 `verification.md`。
    #[test]
    fn a_full_year_reports_the_open_34_before_and_after_rows() {
        const DAYS: i64 = 365;
        // 六个地点、每处 20 人：120 人 × 150 L/人/日。
        // 三档许可：设计默认（不约束）、中等（仍不约束，因为真正的约束是需求）、以及一档
        // 真正会咬住需求的极端值。第三档必须存在，否则「约束前 / 约束后」两行永远相同，
        // 也就无法证明这条约束**能**起作用。
        // 标签里的许可数字直接读常量，避免常量改了标签还写旧值（R42 修：这里曾写死
        // `默认许可 8000 m³/日`，而常量自 R9 起是 13,699）。
        for (label, cap_ml_day) in [
            (
                format!("默认许可 {} m³/日", DEFAULT_WATERSHED_CAP_M3_PER_DAY),
                DEFAULT_WATERSHED_CAP_ML_PER_DAY,
            ),
            (
                "收紧许可 300 m³/日".to_string(),
                300 * Millilitres::PER_CUBIC_METRE,
            ),
            ("极端许可 1 m³/日".to_string(), Millilitres::PER_CUBIC_METRE),
        ] {
            let water = WaterNet {
                cap_ml_day,
                ..WaterNet::default()
            };
            let mut sites = BTreeMap::new();
            for counter in 1..=6_u128 {
                sites.insert(
                    site(counter),
                    SiteDemand {
                        subcatchment: u8::try_from(counter % 25).expect("块号"),
                        demand_ml: 20 * PER_CAPITA_ML_PER_DAY,
                        domestic_demand_ml: 20 * PER_CAPITA_ML_PER_DAY,
                    },
                );
            }
            let mut water = water;
            let mut before = WaterYearSummary::default();
            for day in 1..=DAYS {
                // 雨的节奏：每 3 天一个雨天，雨量按块错开，完全确定。
                let runoff: Vec<i64> = (0..SUBCATCHMENTS)
                    .map(|block| {
                        if (day + block as i64) % 3 == 0 {
                            2_400_000 + (block as i64) * 1_000
                        } else {
                            0
                        }
                    })
                    .collect();
                let ledger = advance_day(&water, &runoff, &sites).expect("水账不该失败");
                before.runoff_ml += runoff.iter().sum::<i64>();
                before.abstracted_ml += ledger.unconstrained_abstracted_ml;
                before.shortfall_ml += ledger.unconstrained_shortfall_ml;
                let demand_today: i64 = sites.values().map(|demand| demand.demand_ml).sum();
                before.demand_ml += demand_today;
                before.supplied_ml += demand_today - ledger.unconstrained_shortfall_ml;
                water = ledger.water;
            }
            let after = water.year_summary();
            eprintln!(
                "OPEN-34 报表[{label}]（{DAYS} 天，{} 个站点，许可 {} mL/日）：",
                sites.len(),
                cap_ml_day
            );
            eprintln!(
                "  约束前 abstractable=runoff：取水 {} mL，供水 {} mL，缺口 {} mL",
                before.abstracted_ml, before.supplied_ml, before.shortfall_ml
            );
            eprintln!(
                "  约束后 abstractable=min(runoff+库存,cap×share)：取水 {} mL，供水 {} mL，漏损 {} mL，进河道 {} mL，年末库存 {} mL，缺口 {} mL",
                after.abstracted_ml,
                after.supplied_ml,
                after.lost_ml,
                after.to_channel_ml,
                after.stored_ml,
                after.shortfall_ml
            );
            assert_eq!(
                after.runoff_ml,
                after.abstracted_ml + after.to_channel_ml + after.stored_ml,
                "年账闭合：产流 = 取水 + 进河道 + 年末存量（年初是空库）"
            );
            assert_eq!(
                after.abstracted_ml,
                after.supplied_ml + after.lost_ml,
                "年账闭合：取水 = 供水 + 损失"
            );
            assert!(after.runoff_ml > 0, "一年下来总得下雨");
            assert!(
                before.abstracted_ml >= after.abstracted_ml,
                "约束前取水不可能少于约束后：约束只会收紧"
            );
            // 极端档必须真的咬住：否则这条测试无法说明「许可」是一个有作用的参数。
            if cap_ml_day == Millilitres::PER_CUBIC_METRE {
                assert!(
                    after.abstracted_ml < before.abstracted_ml,
                    "1 m³/日的许可必须真的收紧取水，否则约束形同虚设"
                );
            }
        }
    }
}
