//! 水文：把每一天的雨走成土壤水（R4）。
//!
//! 这个系统只做一件事：**按世界日推进 10 km² 流域的水账**。它不产事件、不写别的段，
//! 只把算出来的逐格土壤含水量写回 `crate::state::Hydro`。
//!
//! # 一天一次，而不是一 tick 一次
//!
//! 雨、蒸散与下渗都是**日尺度**的事实。系统因此声明 `cadence = 1`（每 tick 都被调度），
//! 但真正的门在 `run` 里：只有「本地日的第一 tick」才做事，其余 tick 一条变更都不发。
//! 这样做的原因与 `crate::systems::nature_world_system` 相同——日长是**世界规则**
//! （`WorldRules::ticks_per_day`，可以不是 24），写死成 `Cadence::every(24)` 就等于把
//! 规则又抄了第二份。
//!
//! # 雨从哪来
//!
//! 从这一系统自己的随机流来：`RngScope::stream(行星, Purpose::Hydrology)`，键里带世界
//! 种子、系统 id、天气块与行星。R11c2 起，湿/干仍是每 256 天一块的二态 Markov 链，
//! 但初始湿日概率与湿→湿 / 干→湿转移按**月份**取自 Alptal（`rain_climatology`）；
//! 湿润日雨量不再均匀，而是按真实湿润日的 1 mm 直方图计数抽样，P99 与 160 mm 桶都进来。
//! 所以同一世界重放必然同一天下雨，别的系统也拿不到这条流
//! （`docs/05-domain-runtime-contracts.md` §5.1）。
//!
//! R11c2 把湿干转移与强度分布按 Alptal 月度表 / 直方图生成；R11c3 再把干段
//! 达到 15 天后的“转湿风险”交给实测 hazard，允许 36 天长旱尾出现。
//! 这仍是**统计对齐**，不是逐日回放；块长 256 天、给定 `(world_seed, planet, day)`
//! 仍可单独重算某一天。
//!
//! # 只写变化了的格
//!
//! 一天跑完 1,000 格，理论上要写 1,000 条 `Mutation::SetSoilWater`。实际只写**变了**的格：
//! 土壤干到蒸散目标之下以后，晴天不再改变任何一格。这不是优化，是让 `state_hash` 诚实
//! ——一个没变的值不该出现在变更集里。
//!
//! # 确定性
//!
//! 全程整数：深度是微米、体积是毫升，换算是 `world-hydro` 的整数水账。本系统一个浮点都
//! 不碰，不读墙钟，也不跳 tick。

use world_domain::{
    Cadence, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor, units::Micrometres,
};
use world_hydro::{HydroError, RunoffCoefficient, storm::storm_evapotranspiration};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::system::{RngScope, System, SystemContext};

use super::rain_climatology::{
    DRY_RUN_HAZARD_PER_MILLE, DRY_RUN_TAIL_END, DRY_RUN_TAIL_START, MONTH_DRY_TO_WET_PER_MILLE,
    MONTH_INITIAL_WET_PER_MILLE, MONTH_WET_TO_WET_PER_MILLE, RAIN_HISTOGRAM_MM,
    RAIN_HISTOGRAM_TOTAL,
};

/// 水文系统的标识符（R4 追加，接在 50 之后）。
pub const SYSTEM_ID: SystemId = SystemId::new(51);

/// 每 tick 都被调度；真正的一天一次由 `run` 里的日门决定。
pub const RUN_EVERY_TICKS: u32 = 1;

/// 调度节奏：每 tick。日门在 `run` 里，理由见模块文档。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 湿润日雨量上限（微米）：160 mm。
///
/// 来源：Alptal 48 年湿润日最大 160.356 mm，直方图最高桶取 160 mm。这里保留一个显式
/// 上限，是为了让 `rain_on` 的边界测试与快照解释有一个整数天花板；不再用 21 mm 均匀
/// 模型的上限冒充真实尾部。
pub const MAX_DAILY_RAIN_UM: i64 = 160_000;

/// 湿润日雨量上限的整毫米值：160 mm。
pub const MAX_DAILY_RAIN_MM: i64 = MAX_DAILY_RAIN_UM / 1_000;

/// 天气分块长度（世界日）：每块从初始湿日重新起链，块内由 Markov 链推进。
///
/// 选 256 天不是实测值：真实最大连旱是 36 天，256 天足够覆盖它；块边界重置的概率是
/// 1/256 天，对 48 年尺度的统计影响很小。它换来的是「不把天气状态写进快照」——
/// 给定 `(world_seed, planet, day)` 仍可单独重算某一天，`worldctl explain` 不需要新状态。
pub const WEATHER_BLOCK_DAYS: u64 = 256;

/// 概率的分母：月度初始概率与转移概率都用千分比。
pub const RAIN_CHANCE_DENOMINATOR: u32 = 1_000;

/// 公历月长，用来把 `day % days_per_year` 映射到月份。
const MONTH_LENGTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// 世界时钟没有给出年长时的兜底：地球 365 天。
const DAYS_PER_YEAR_DEFAULT: u16 = 365;

/// 静态描述。
///
/// 读时钟（`StateLens::Meta`）与地形（`StateLens::Physical`），写 `StateLens::Physical`。
/// **没有新 lens**：`StateLens::Physical` 的定义原文就含 hydrology，再开一个只会造出两个
/// 语义重叠的桶，而本批 48 个系统全是 `parallel_safe: false`，加了也不会触发任何调度
/// 冲突，纯粹是语义负担。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DerivePhysical,
    &[StateLens::Meta, StateLens::Physical],
    &[StateLens::Physical],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 按世界日推进流域水账。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HydrologySystem;

impl HydrologySystem {
    /// 建一个系统实例（无状态）。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for HydrologySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 没有行星的世界没有水文层：一条变更都不发，既有夹具因此逐位不变。
        if !crate::nature::layer_active(cx.state) {
            return Ok(());
        }
        let clock = &cx.state.meta.clock;
        let Some(day) = crate::nature::day_index(clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "世界时钟的日长为 0，无法定位世界日".to_string(),
            });
        };
        // 一天只推一次。
        if !crate::nature::is_day_start(clock, cx.tick) {
            return Ok(());
        }
        // 第 0 天是作者写好的世界：先量，不改。
        if day == 0 {
            return Ok(());
        }
        let Some(planet) = cx.state.physical.primary_planet else {
            return Ok(());
        };
        // 快照里的格数与网格声明对不上，说明这份状态不是按当前布局写的：拒绝，不猜。
        if !cx.state.hydro.is_consistent() {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "水文段的逐格含水量与网格格数对不上".to_string(),
            });
        }

        let rain = daily_rain(cx, planet)?;
        let coefficient =
            RunoffCoefficient::from_ppm(cx.state.hydro.runoff_ppm).map_err(|error| {
                SystemError::Failed {
                    system: SYSTEM_ID,
                    detail: format!("这一世界的产流系数非法：{error}"),
                }
            })?;

        let mut basin = cx.state.hydro.basin.clone();
        let evapotranspiration = storm_evapotranspiration(rain);
        // 接住逐格收支：产流是供水账的分子，丢掉它等于让取水上限没有来源（R6）。
        let fluxes = basin
            .apply_day(rain, evapotranspiration, coefficient)
            .map_err(|error| hydro_failure("推进一天的水账", error))?;
        // 逐格换体积并按 25 块子流域汇总。换算只走 `world-domain` 的唯一换算函数，
        // 这里不写第二份「深度 × 面积」。
        let runoff_ml_day = crate::water::runoff_by_subcatchment(&fluxes)
            .map_err(|error| water_failure("汇总子流域产流", error))?;

        // 只写变了的格：没变的值不该出现在变更集里。
        for (cell, (before, after)) in cx
            .state
            .hydro
            .basin
            .soils()
            .iter()
            .zip(basin.soils().iter())
            .enumerate()
        {
            if before == after {
                continue;
            }
            let Ok(cell) = u32::try_from(cell) else {
                return Err(SystemError::Failed {
                    system: SYSTEM_ID,
                    detail: "格号超出 u32 范围".to_string(),
                });
            };
            out.push(Mutation::SetSoilWater {
                cell,
                value: Micrometres::new(*after),
            });
        }

        // 供水账（R6）：产流 → 取水 → 供水/缺口。日门与土壤水共用同一处
        // `crate::nature::is_day_start`，所以同一天里两段账不会脱节。
        let sites = site_demands(cx.state);
        let mut ledger = crate::water::advance_day(&cx.state.water, &runoff_ml_day, &sites)
            .map_err(|error| water_failure("推进一天的取水与供水", error))?;
        // R46：文明层调水在单块水账之后、报缺之前。调完再报缺，缺口才是「调完还差多少」。
        let plan = crate::civil_water::plan_transfers(&ledger.water);
        if !plan.is_empty() {
            ledger.water = crate::civil_water::apply_transfers(ledger.water, &plan);
            ledger.shortage_sites = ledger
                .water
                .sites
                .values()
                .filter(|site| site.shortfall_ml_day > 0)
                .count();
            emit_transfers(cx, out, &plan)?;
        }
        emit_shortages(cx, out, &ledger)?;
        out.push(Mutation::SetWaterDay {
            value: ledger.water,
        });
        Ok(())
    }
}

/// 把这一天的缺口发成 `water.shortage` 事件（每个有缺口的地点一条）。
///
/// `caused_by` 留 `None` 是**诚实报缺**，不是偷懒：降雨由 RNG 现算、产流是 `apply_day` 的
/// 返回值，两者都不是事件，没有一条可以被指认的因。硬指一条会伪造因果，而 `explain` 遇到
/// `None` 会显式报 missing（`docs/13` §338）——那正是要的效果。
fn emit_shortages(
    cx: &SystemContext<'_>,
    out: &mut ChangeSet,
    ledger: &crate::water::DayLedger,
) -> Result<(), SystemError> {
    let kind =
        world_domain::KindId::new(crate::water::EVENT_KIND_WATER_SHORTAGE).map_err(|source| {
            SystemError::InvalidChange {
                system: SYSTEM_ID,
                detail: source.to_string(),
            }
        })?;
    for (location, site) in &ledger.water.sites {
        if site.shortfall_ml_day <= 0 {
            continue;
        }
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                kind.clone(),
                world_domain::EventActor::System(SYSTEM_ID),
                *location,
            )
            .with_payload(world_domain::Payload::new(
                crate::water::encode_water_shortage(
                    site.demand_ml_day,
                    site.supplied_ml_day,
                    site.shortfall_ml_day,
                ),
            )),
        });
    }
    let _ = cx;
    Ok(())
}

/// 把这一天的调水计划发成 `water.transfer` 事件（每对一条，R46）。
///
/// 主体取受水块里 id 最小的站点：块本身不是 `EntityId`，而调水这件事的受益方是受水站点。
/// `caused_by` 留 `None`，与 `water.shortage` 同口径——调水是规则裁决，不是某条事件引起。
fn emit_transfers(
    cx: &SystemContext<'_>,
    out: &mut ChangeSet,
    plan: &crate::civil_water::TransferPlan,
) -> Result<(), SystemError> {
    let kind = world_domain::KindId::new(crate::civil_water::EVENT_KIND_WATER_TRANSFER).map_err(
        |source| SystemError::InvalidChange {
            system: SYSTEM_ID,
            detail: source.to_string(),
        },
    )?;
    for transfer in &plan.transfers {
        let subject = cx
            .state
            .water
            .sites
            .iter()
            .find(|(_, site)| site.subcatchment == transfer.to)
            .map(|(id, _)| *id);
        let Some(subject) = subject else {
            continue;
        };
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                kind.clone(),
                world_domain::EventActor::System(SYSTEM_ID),
                subject,
            )
            .with_payload(world_domain::Payload::new(
                crate::civil_water::encode_water_transfer(
                    transfer.from,
                    transfer.to,
                    transfer.volume_ml,
                    transfer.loss_ml,
                    plan.unserved_ml,
                ),
            )),
        });
    }
    Ok(())
}

/// 每份额地块每天要取多少毫升水（R5b；R9 起按 1:1 物理量重标）。
///
/// # 这个数怎么来的（R9）
///
/// 它不再是「量级匹配」的设计默认，而是**由空间尺度直接推出来的物理量**：
///
/// ```text
/// 1 area_bp           = 10 km² 流域 ÷ 14 地点 ÷ 10,000 bp = 71.43 m²
/// 一季灌溉水深        = 0.5 m（小麦全生育期净灌溉定额的量级：600 mm 需水 − 降雨）
/// 一季每 bp 的水量    = 71.43 m² × 0.5 m = 35.71 m³ = 35,714,286 mL
/// 一季 120 天         → 35,714,286 / 120 ≈ 297,619 mL/日
/// ```
///
/// 于是 **一块 2,000 份额的耕地一季取水 2,000 × 297,619 × 120 mL ≈ 71,429 m³**，落在
/// 14.29 公顷、600 mm 灌溉定额的常识区间里（14.29 ha × 5,000 m³/ha = 71,450 m³）。
///
/// # 等级
///
/// **量级参照（设计默认）**：0.5 m 灌溉水深是农业水文的常识量级（小麦季 400–600 mm），
/// 不是本仓任何一片灌区的实测定额；空间尺度（71.43 m²/bp）是本仓自己的 1:1 设定。所以它
/// 仍进不了「实测」，D 级天花板仍是 **D2**（与 `docs/09` 的 OPEN-35 同口径）。
///
/// # 它不是作物的生理需水
///
/// 作物真正的需水判据仍是 `CropSpec::water_bp`（`material::harvest_grams` 的分母），
/// 两者不是同一个数，不许在报表里混成一栏。
pub const AREA_BP_PER_ML_DAY: i64 = 297_619;

/// 今天每个地点要多少水：**生活用水 + 地块需水**（R5b 起两笔都算）。
///
/// # 为什么把农业需求加进来
///
/// R6 的水账只数「活着的人 × 人均」，于是作物这一环没有可读的水——`farming_system` 只能靠
/// 「这个地点有没有水面地块」猜。R5b 要让六环闭合（降雨 → 土壤水 → 产流 → 取水 → **作物**
/// → 价格），作物就得是水账里的一个用户，而不是蹭居民的水。
///
/// 所以这张表的口径从此是：
///
/// ```text
/// demand_ml = 活着的人 × 人均生活用水 + Σ{ 地块 ∈ {耕地, 水面} } area_bp × AREA_BP_PER_ML_DAY
/// ```
///
/// 耕地（`ARABLE`）是能开田的地；水面（`WATER`）不产粮但也占水（渠道蒸发、水塘补给了灌溉）——
/// 而且 `farming_system` 的历史判据里，有水面地块的地灌溉条件更好，把它的水计进账才自洽。
///
/// # 一条必须写明的边界
///
/// 这里算的是**取水需求**，不是作物的生理需水。地块需水用面积份额乘一个设计常数，与那块地
/// 上种的是什么、作物自己的 `water_bp` 是多少无关。作物真正的需水判据仍在
/// [`crate::systems::farming_system`] 的 `water_bp` 里，水账只回答「这一天该地点拿到了多少
/// 水、差多少」。两个数不是同一个东西，不许在报表里混成一栏。
///
/// # 遍历序
///
/// 只数**活着**的人，死人不喝水；地点按 `EntityId` 升序遍历，所以同一份状态永远给出同一张
/// 需求表。没有人的**且没有地的**地点不进表——它的缺口也就无从谈起。
fn site_demands(
    state: &crate::state::WorldState,
) -> std::collections::BTreeMap<world_domain::EntityId, crate::water::SiteDemand> {
    let per_capita = state.water.per_capita_ml_day.max(0);
    let mut demands: std::collections::BTreeMap<world_domain::EntityId, crate::water::SiteDemand> =
        std::collections::BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let entry = site_demand(state, &mut demands, being.location);
        entry.demand_ml = entry.demand_ml.saturating_add(per_capita);
        // R46：生活用水单独记一笔，作为文明层调水的上限。
        entry.domestic_demand_ml = entry.domestic_demand_ml.saturating_add(per_capita);
    }
    for parcel in state.material.parcels.values() {
        if !irrigable(parcel.kind) {
            continue;
        }
        let litres = i64::from(parcel.area_bp.get().max(0)) * AREA_BP_PER_ML_DAY;
        let entry = site_demand(state, &mut demands, parcel.location);
        entry.demand_ml = entry.demand_ml.saturating_add(litres);
    }
    demands
}

/// 取（或建）一个地点的需求条目，顺手把它的子流域号算好。
fn site_demand<'a>(
    state: &crate::state::WorldState,
    demands: &'a mut std::collections::BTreeMap<world_domain::EntityId, crate::water::SiteDemand>,
    location: world_domain::EntityId,
) -> &'a mut crate::water::SiteDemand {
    demands
        .entry(location)
        .or_insert_with(|| crate::water::SiteDemand {
            subcatchment: subcatchment_of(state, location),
            demand_ml: 0,
            domestic_demand_ml: 0,
        })
}

/// 这个地点落在哪一块子流域上；查不到区域时记 0 块，与 R6 的既有写法一致。
fn subcatchment_of(state: &crate::state::WorldState, location: world_domain::EntityId) -> u8 {
    state
        .physical
        .locations
        .get(&location)
        .and_then(|site| state.physical.regions.get(&site.region))
        .map_or(0, |region| {
            crate::water::subcatchment_for_region(region.x, region.y)
        })
}

/// 会占水的地块类型：耕地要灌溉，水面要维持。
///
/// 其余四类（宅地、牧场、林地、矿地）不进需求表：本仓没有一条规则说它们取水，凭空给它们记
/// 一笔需求等于把「缺水」这件事变成普惠噪声。
fn irrigable(kind: crate::material::ParcelKind) -> bool {
    kind == crate::material::ParcelKind::ARABLE || kind == crate::material::ParcelKind::WATER
}

/// 今天这个行星下多少雨（微米）。
///
/// 每天都从天气块的起点重算到当天，因此同一天只由 `(world_seed, planet, day)` 决定；
/// `worldctl explain` 与系统自身走同一条路径。块长是 [`WEATHER_BLOCK_DAYS`]，最坏
/// 每算一天循环 256 次，不新增状态，也不改变快照格式。
fn daily_rain(
    cx: &SystemContext<'_>,
    planet: world_domain::EntityId,
) -> Result<Micrometres, SystemError> {
    let day = crate::nature::day_index(&cx.state.meta.clock, cx.tick).ok_or_else(|| {
        SystemError::Failed {
            system: SYSTEM_ID,
            detail: "世界时钟的日长为 0，无法定位降雨日".to_string(),
        }
    })?;
    rain_on_planet(
        cx.state.meta.world_seed,
        planet,
        day,
        cx.state.meta.clock.days_per_year,
    )
}

/// 重算某个 tick 上的降雨（微米），**不写任何状态**（R5b）。
///
/// 这是 [`daily_rain`] 的孪生入口：同一个 `RngScope` 键、同一条 `Purpose::Hydrology`
/// 流、同一个分块 Markov 链。它存在的原因是 `worldctl explain` 需要「那一天到底下了
/// 多少雨」的旁证，而语料里没有保存过任何一天的 RNG 输出，只能重抽。
///
/// 放在这里而不是放进 CLI，是为了让**键的写法只有一个来源**：将来谁改了抽取顺序，两边
/// 一起变；写在两个地方就一定会悄悄分叉。
///
/// 返回 `None` 表示这个世界没有主行星，没有雨可算。
#[must_use]
pub fn rain_on(state: &crate::state::WorldState, tick: world_domain::Tick) -> Option<Micrometres> {
    let planet = state.physical.primary_planet?;
    let day = crate::nature::day_index(&state.meta.clock, tick)?;
    rain_on_planet(
        state.meta.world_seed,
        planet,
        day,
        state.meta.clock.days_per_year,
    )
    .ok()
}

/// 把世界日映射到 0..=11 的月份。
///
/// `days_per_year` 不是 365 时，先把年内日按比例压到 365 天的概念年，再查公历月长；
/// 这样 360 天或 400 天的世界也能继承同一套地球季节，而不用在快照里多存一份月历。
/// `days_per_year == 0` 是时钟缺陷；这里按 365 兜底，不让除零把 tick 打断。
fn month_index(day: u64, days_per_year: u16) -> usize {
    let year_days = if days_per_year == 0 {
        u64::from(DAYS_PER_YEAR_DEFAULT)
    } else {
        u64::from(days_per_year)
    };
    let day_of_year = day % year_days;
    let scaled = day_of_year * 365 / year_days;
    let mut end = 0_u64;
    for (index, length) in MONTH_LENGTHS.iter().enumerate() {
        end += *length;
        if scaled < end {
            return index;
        }
    }
    11
}

/// 干段已经持续 `dry_run` 天时的转湿概率（千分比）。
///
/// 前 14 天沿用月度 `dry_to_wet`，让季节与短干段主导；从第 15 天起改用 Alptal
/// 实测的连旱风险表，直到真实最长 36 天。这样长旱尾由数据决定，不再靠一个常数
/// 转移概率碰运气。
fn dry_to_wet_per_mille(dry_run: u32, month: usize) -> u32 {
    if (DRY_RUN_TAIL_START..=DRY_RUN_TAIL_END).contains(&dry_run) {
        DRY_RUN_HAZARD_PER_MILLE[(dry_run - DRY_RUN_TAIL_START) as usize]
    } else {
        MONTH_DRY_TO_WET_PER_MILLE[month]
    }
}

/// 按 Alptal 湿润日 1 mm 直方图抽一个雨量（毫米）。
///
/// 直方图第 `i` 桶代表 `i + 1 mm`，`RAIN_HISTOGRAM_MM` 存的是天数；先抽一个
/// `0..total` 的计数，再沿桶累计，等价于按真实频数做离散逆 CDF。这样 160 mm 桶的
/// 概率是 1/9,898，不会被“101 个等权分位点”放大成 1%。
fn rain_amount_mm(stream: &mut world_rng::RngStream) -> Result<u32, SystemError> {
    let roll = stream
        .next_u32_below(RAIN_HISTOGRAM_TOTAL)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    let mut cumulative = 0_u32;
    for (index, count) in RAIN_HISTOGRAM_MM.iter().enumerate() {
        cumulative = cumulative.saturating_add(*count);
        if roll < cumulative {
            return Ok((index as u32) + 1);
        }
    }
    Err(SystemError::Failed {
        system: SYSTEM_ID,
        detail: "降雨直方图的累计计数没有覆盖抽到的 roll".to_string(),
    })
}

/// 按（世界种子、行星、世界日、年长）重放那一天的雨。
///
/// 二态 Markov 链，每 [`WEATHER_BLOCK_DAYS`] 天一块：
/// * 块首按**当月**初始湿日概率抽状态；
/// * 块内每天的转移用**前一天所在月**的湿→湿 / 干→湿概率；
/// * 若当天为湿，再按 Alptal 湿润日 1 mm 直方图抽雨量。
///
/// 为了重算第 `offset` 天，必须把块内前 `offset` 天的转移与雨量抽取都走一遍；
/// 雨量抽取决定随机流的位置，不能跳过。这是「不把天气状态写进快照」的代价。
fn rain_on_planet(
    world_seed: u64,
    planet: world_domain::EntityId,
    day: u64,
    days_per_year: u16,
) -> Result<Micrometres, SystemError> {
    let block = day / WEATHER_BLOCK_DAYS;
    let offset = day % WEATHER_BLOCK_DAYS;
    let block_start = day - offset;
    let scope = RngScope::new(world_seed, SYSTEM_ID, world_domain::Tick::new(block));
    let mut stream = scope.stream(planet, Purpose::Hydrology);

    let initial_month = month_index(block_start, days_per_year);
    let initial = stream
        .next_u32_below(RAIN_CHANCE_DENOMINATOR)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    let mut wet = initial < MONTH_INITIAL_WET_PER_MILLE[initial_month];
    // 块首不知道上一块已经干了几天；把块首的干日当成第 1 天，块内重算时保持可解释。
    let mut dry_run = if wet { 0 } else { 1 };

    for step in 0..=offset {
        if step > 0 {
            let month = month_index(block_start + step - 1, days_per_year);
            let roll = stream
                .next_u32_below(RAIN_CHANCE_DENOMINATOR)
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            if wet {
                wet = roll < MONTH_WET_TO_WET_PER_MILLE[month];
                if !wet {
                    dry_run = 1;
                }
            } else {
                wet = roll < dry_to_wet_per_mille(dry_run, month);
                if wet {
                    dry_run = 0;
                } else if dry_run < DRY_RUN_TAIL_END {
                    dry_run += 1;
                }
            }
        }
        if wet {
            let depth_mm = rain_amount_mm(&mut stream)?;
            if step == offset {
                return Ok(Micrometres::new(i64::from(depth_mm) * 1_000));
            }
        } else if step == offset {
            return Ok(Micrometres::ZERO);
        }
    }

    // `0..=offset` 必然包含 `offset`，循环里一定已经返回；此行只是让编译器安心。
    Ok(Micrometres::ZERO)
}

/// 把水账的错误翻成系统错误，并带上是哪一段账出的问题。
fn water_failure(context: &str, error: crate::water::WaterError) -> SystemError {
    SystemError::Failed {
        system: SYSTEM_ID,
        detail: format!("{context}：{error}"),
    }
}

/// 把 `world-hydro` 的错误翻成系统错误，并带上是哪一段账出的问题。
fn hydro_failure(context: &str, error: HydroError) -> SystemError {
    SystemError::Failed {
        system: SYSTEM_ID,
        detail: format!("{context}：{error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::change::ChangeSet;
    use crate::projection::state_hash;
    use crate::state::{Location, Region, WorldState};
    use crate::system::RngScope;
    use world_domain::{EntityId, EntityKind, Grams, Tick};
    use world_hydro::Basin;

    /// 一个「有行星、有区域、有地点」的最小世界：水文层只在这样的世界里活着。
    fn world() -> WorldState {
        let mut state = WorldState::default();
        let planet = EntityId::from_parts(EntityKind::Planet, 1).expect("行星 id");
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("区域 id");
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("地点 id");
        state.physical.primary_planet = Some(planet);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "测试区".to_string(),
                climate_code: 8,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location,
            Location {
                id: location,
                region,
                name: "测试点".to_string(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(1_000),
                regen_per_tick: Grams::ZERO,
            },
        );
        state
    }

    /// 在 `tick` 上跑一次系统，返回它产出的变更集。
    fn run_at(state: &WorldState, tick: Tick) -> ChangeSet {
        let mut out = ChangeSet::new();
        let cx = SystemContext {
            state,
            tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, tick),
            events: &[],
        };
        HydrologySystem::new()
            .run(&cx, &mut out)
            .expect("水文推进不该失败");
        out
    }

    /// 一个世界日的第一个 tick（默认日长 24）。
    fn day_start(day: u64) -> Tick {
        Tick::new(day * u64::from(crate::state::DEFAULT_DAY_LENGTH_TICKS))
    }

    #[test]
    fn a_world_without_a_planet_gets_no_hydrology() {
        let state = WorldState::default();
        assert!(
            run_at(&state, day_start(1)).is_empty(),
            "没有行星的世界不该收到水文写入"
        );
    }

    #[test]
    fn the_first_tick_of_the_first_day_changes_nothing() {
        // 第 0 天是作者写好的世界：系统先量，不改。
        let state = world();
        assert!(run_at(&state, Tick::ZERO).is_empty());
        // 一天中间的 tick 也不做事：日门挡住的不是只有第 0 天。
        assert!(run_at(&state, Tick::new(day_start(1).get() + 1)).is_empty());
    }

    #[test]
    fn a_day_start_only_writes_cells_that_changed() {
        let mut state = world();
        let changes = run_at(&state, day_start(1));
        assert!(
            !changes.is_empty(),
            "一整天下来总会有格变（蒸散至少扣掉若干格）"
        );
        // 「只写变了的格」这句话要能被检查，就不能只断言「变少了」：这里直接把变更集
        // 还原成「格号 → 新值」，再与系统算出来的新流域逐格比对，多的少的都算错。
        let mut written: std::collections::BTreeMap<u32, i64> = std::collections::BTreeMap::new();
        for mutation in changes.as_slice() {
            if let Mutation::SetSoilWater { cell, value } = mutation {
                assert!(
                    written.insert(*cell, value.get()).is_none(),
                    "同一格在一条变更集里只能出现一次"
                );
            }
        }
        let mut expected = 0_usize;
        let mut basin = state.hydro.basin.clone();
        let planet = state.physical.primary_planet.expect("世界有行星");
        let cx = SystemContext {
            state: &state,
            tick: day_start(1),
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, day_start(1)),
            events: &[],
        };
        let rain = daily_rain(&cx, planet).expect("抽取今日雨量");
        let coefficient = world_hydro::RunoffCoefficient::from_ppm(state.hydro.runoff_ppm)
            .expect("设计默认系数合法");
        basin
            .apply_day(
                rain,
                world_hydro::storm::storm_evapotranspiration(rain),
                coefficient,
            )
            .expect("合法输入");
        for (cell, (before, after)) in state
            .hydro
            .basin
            .soils()
            .iter()
            .zip(basin.soils().iter())
            .enumerate()
        {
            if before == after {
                assert!(
                    !written.contains_key(&(cell as u32)),
                    "第 {cell} 格没变，却被写进了变更集"
                );
                continue;
            }
            expected += 1;
            assert_eq!(
                written.get(&(cell as u32)).copied(),
                Some(*after),
                "第 {cell} 格变了却没写对"
            );
        }
        assert_eq!(
            written.len(),
            expected,
            "写了不该写的格，或者漏写了该写的格"
        );
        // R6 起这条系统一次发两段账：逐格土壤水（SetSoilWater）与当天供水账
        // （SetWaterDay）。两者的键不同（一格 vs 整天），所以同一条变更集里不会撞上
        // applier 的重复写拒绝；这里把两段的字段都核一遍。
        let mut water_days = 0_usize;
        for mutation in changes.as_slice() {
            match mutation {
                Mutation::SetSoilWater { cell, value } => {
                    assert!(*cell < state.hydro.cell_count(), "格号必须在网格内");
                    assert!(value.get() >= 0, "含水量不能为负");
                    assert!(
                        value.get() <= state.hydro.basin.capacity().get(),
                        "含水量不能超过土壤桶容量"
                    );
                }
                Mutation::SetWaterDay { value } => {
                    water_days += 1;
                    assert_eq!(
                        value.closure_error(),
                        None,
                        "水账必须自洽：{:?}",
                        value.closure_error()
                    );
                    assert_eq!(
                        value.runoff_ml_day.len(),
                        crate::water::SUBCATCHMENTS,
                        "产流必须按 25 块记"
                    );
                    // R8：蓄水加进来之后账上多了一项「存量变化」，等式从
                    // `产流 = 取水 + 进河道` 变成
                    // `产流 − 取水 − 进河道 = 年末存量 − 年初存量`（容差仍然是 0）。
                    // 这条断言没有删掉，只是换成了新的闭合式。
                    assert_eq!(
                        value.runoff_ml_day.iter().sum::<i64>()
                            - value.abstracted_ml_day.iter().sum::<i64>()
                            - value.to_channel_ml_day.iter().sum::<i64>(),
                        value.stored_ml.iter().sum::<i64>()
                            - state.water.stored_ml.iter().sum::<i64>(),
                        "产流减取水减进河道必须等于蓄水变化（容差 0）"
                    );
                }
                other => panic!("水文系统只该发 SetSoilWater / SetWaterDay，收到了 {other:?}"),
            }
        }
        assert_eq!(water_days, 1, "一个世界日只该有一条水账");
        state.meta.tick = day_start(1);
        let context = ApplyContext::new(day_start(1), SYSTEM_ID, META.stage);
        apply(&mut state, &changes, &context).expect("变更集必须能落库");
        assert!(state.hydro.is_consistent(), "落库后网格与逐格读数必须自洽");
    }

    #[test]
    fn the_same_initial_state_produces_the_same_state_hash_twice() {
        // 确定性：同一初始状态、同一 tick，两次跑出同一个 state_hash。
        let mut first = world();
        let mut second = world();
        for tick in [day_start(1), day_start(2), day_start(3)] {
            let a = run_at(&first, tick);
            let b = run_at(&second, tick);
            assert_eq!(a, b, "同一个 tick 两次跑出的变更集必须逐条相同");
            first.meta.tick = tick;
            second.meta.tick = tick;
            let context = ApplyContext::new(tick, SYSTEM_ID, META.stage);
            apply(&mut first, &a, &context).expect("第一次落库");
            apply(&mut second, &b, &context).expect("第二次落库");
        }
        assert_eq!(
            state_hash(&first),
            state_hash(&second),
            "同一个初始状态跑两遍，state_hash 必须相同"
        );
        assert_eq!(first.hydro, second.hydro, "水文段必须逐格相同");
    }

    #[test]
    fn writing_the_same_cell_twice_in_one_tick_is_rejected() {
        // 逐格写带来的新风险：同一格写两次。applier 必须拒，而不是「后写盖前写」。
        let mut state = world();
        let mut changes = ChangeSet::new();
        changes.push(Mutation::SetSoilWater {
            cell: 0,
            value: Micrometres::new(1_000),
        });
        changes.push(Mutation::SetSoilWater {
            cell: 0,
            value: Micrometres::new(2_000),
        });
        state.meta.tick = day_start(1);
        let context = ApplyContext::new(day_start(1), SYSTEM_ID, META.stage);
        let error = apply(&mut state, &changes, &context).expect_err("同一格写两次必须被拒");
        assert!(
            matches!(error, crate::error::ApplyError::DuplicateWrite { field, .. } if field == "soil_water"),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn different_cells_may_be_written_in_one_tick() {
        // 与之相对：不同的格不是重复写。没有这一条，上面那条拒绝会把整个系统一起拒掉。
        let mut state = world();
        let mut changes = ChangeSet::new();
        for cell in 0..8_u32 {
            changes.push(Mutation::SetSoilWater {
                cell,
                value: Micrometres::new(1_000),
            });
        }
        state.meta.tick = day_start(1);
        let context = ApplyContext::new(day_start(1), SYSTEM_ID, META.stage);
        apply(&mut state, &changes, &context).expect("不同的格必须能一次写进");
        for cell in 0..8_u32 {
            assert_eq!(state.hydro.soil(cell).map(|d| d.get()), Some(1_000));
        }
    }

    #[test]
    fn a_cell_beyond_the_grid_and_a_depth_above_capacity_are_refused() {
        let mut state = world();
        state.meta.tick = day_start(1);
        let context = ApplyContext::new(day_start(1), SYSTEM_ID, META.stage);

        let mut beyond = ChangeSet::new();
        beyond.push(Mutation::SetSoilWater {
            cell: state.hydro.cell_count(),
            value: Micrometres::ZERO,
        });
        assert!(
            matches!(
                apply(&mut state, &beyond, &context),
                Err(crate::error::ApplyError::ValueOutOfRange { field, .. }) if field == "cell"
            ),
            "越界格号必须被拒"
        );

        let capacity = state.hydro.basin.capacity().get();
        let mut too_deep = ChangeSet::new();
        too_deep.push(Mutation::SetSoilWater {
            cell: 0,
            value: Micrometres::new(capacity + 1),
        });
        assert!(
            matches!(
                apply(&mut state, &too_deep, &context),
                Err(crate::error::ApplyError::ValueOutOfRange { field, .. }) if field == "soil_water"
            ),
            "超过容量的含水量必须被拒"
        );

        let mut negative = ChangeSet::new();
        negative.push(Mutation::SetSoilWater {
            cell: 0,
            value: Micrometres::new(-1),
        });
        assert!(
            apply(&mut state, &negative, &context).is_err(),
            "负含水量必须被拒"
        );
    }

    /// 一整年（365 个世界日）的集成测试：`docs/13` §R4 的第一条出口条件。
    ///
    /// 断言三件事，逐日做，年末再总一次：
    ///
    /// 1. **不 panic，且每天结束时每一格都在 `0 … 容量` 之内**；
    /// 2. **状态里的水等于账上算出来的水**：把同一天的雨、蒸散、产流、下渗按系统自己的
    ///    整数水账重算一遍，年末逐格比对，必须完全相同（不是「接近」）；
    /// 3. **年账闭合**：`Σ土壤水变化 == Σ降雨 − Σ产流 − Σ蒸散 − Σ下渗`，容差 0。
    ///
    /// 第 2 条是这条测试的关键。第 1 条只说明没崩，第 3 条只说明账自己跟自己对得上；
    /// 只有「写进状态的那份水 == 账上算出来的那份水」才排除了「算对了但没写进去」
    /// 和「写进去了但写错了格」这两种失败。
    #[test]
    fn a_full_year_of_water_closes_with_zero_error() {
        const DAYS: u64 = 365;
        let mut state = world();
        let coefficient =
            RunoffCoefficient::from_ppm(state.hydro.runoff_ppm).expect("设计默认系数合法");
        let capacity = state.hydro.basin.capacity().get();
        // 影子流域：只按世界日水账走，不经过系统的写路径。年末两者必须逐格相同。
        let mut shadow = state.hydro.basin.clone();
        let mut total_rain = 0_i64;
        let mut total_runoff = 0_i64;
        let mut total_et = 0_i64;
        let mut total_percolation = 0_i64;
        let start_soil: i64 = state.hydro.basin.soils().iter().copied().sum();
        let planet = state.physical.primary_planet.expect("世界有行星");

        for day in 1..=DAYS {
            let tick = day_start(day);
            let changes = run_at(&state, tick);

            // 系统当天的输入：同一条流、同一个 tick。抽取顺序与 `run` 里完全一致。
            let cx = SystemContext {
                state: &state,
                tick,
                rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, tick),
                events: &[],
            };
            let rain = daily_rain(&cx, planet).expect("抽取今日雨量");
            let evapotranspiration = storm_evapotranspiration(rain);
            let fluxes = shadow
                .apply_day(rain, evapotranspiration, coefficient)
                .expect("合法输入");
            let total = Basin::total_flux(&fluxes);
            total_rain += total.rain.get();
            total_runoff += total.runoff.get();
            total_et += total.evapotranspiration.get();
            total_percolation += total.deep_percolation.get();
            assert_eq!(total.imbalance(), 0, "第 {day} 天的逐格水账必须闭合");

            state.meta.tick = tick;
            let context = ApplyContext::new(tick, SYSTEM_ID, META.stage);
            apply(&mut state, &changes, &context).expect("当天的变更集必须能落库");

            assert_eq!(
                state.hydro.basin, shadow,
                "第 {day} 天：状态里的水必须等于账上算出来的水"
            );
            for (cell, depth) in state.hydro.basin.soils().iter().enumerate() {
                assert!(
                    *depth >= 0 && *depth <= capacity,
                    "第 {day} 天第 {cell} 格含水量 {depth} 微米越出 0 … {capacity}"
                );
            }
        }

        let end_soil: i64 = state.hydro.basin.soils().iter().copied().sum();
        assert_eq!(
            end_soil - start_soil,
            total_rain - total_runoff - total_et - total_percolation,
            "年账必须闭合：土壤水变化 = 降雨 − 产流 − 蒸散 − 下渗（容差 0）"
        );
        // 一年下来必须真的下过雨、真的蒸散过，否则上面的等式在「全年零雨」里也成立。
        assert!(total_rain > 0, "365 天里一场雨都没有，这条测试什么也没证明");
        assert!(total_et > 0, "365 天里一点蒸散都没有，这条测试什么也没证明");
        assert!(
            total_runoff > 0,
            "365 天里一点产流都没有，这条测试什么也没证明"
        );
    }

    /// 「缺水」目前**没有事件**，只有状态。这条测试把状态侧唯一可查的那个探针钉住：
    /// 有多少格的水已经低于蒸散目标（也就是「这一天它想蒸多少，但桶里不够」）。
    ///
    /// 为什么这条要存在：`docs/13` §R4 的第四条出口是「缺水事件可查」。本批**不发事件**
    /// （系统只写 `hydro`，不产 `EventDraft`），所以那一条要等 R5 的语义回放才有落点。
    /// 但「完全查不到」和「能查但只能从状态查」是两件事，这条测试把后者钉成可执行的事实：
    /// 审计方今天就能从 `hydro.basin` 数出缺水格数，只是它没有一条带时间戳的叙事记录。
    #[test]
    fn water_shortage_is_queryable_from_the_state_even_though_no_event_is_emitted() {
        let mut state = world();
        // 跑一整年，让土壤水真的走出初始值（雨会把桶打回容量，所以短跑看不出差别）。
        for day in 1..=365 {
            let tick = day_start(day);
            let changes = run_at(&state, tick);
            state.meta.tick = tick;
            let context = ApplyContext::new(tick, SYSTEM_ID, META.stage);
            apply(&mut state, &changes, &context).expect("当天的变更集必须能落库");
        }

        // 探针一：有多少格的水低于晴天蒸散目标（2 mm）。低于它，就说明这一天它蒸不满。
        let dry_target = storm_evapotranspiration(Micrometres::ZERO).get();
        let dry_cells = state
            .hydro
            .basin
            .soils()
            .iter()
            .filter(|depth| **depth < dry_target)
            .count();
        // 探针二：有多少格没被灌满（低于容量）。
        let capacity = state.hydro.basin.capacity().get();
        let below_capacity = state
            .hydro
            .basin
            .soils()
            .iter()
            .filter(|depth| **depth < capacity)
            .count();

        // 这条测试钉的是「能查」，不是「查出来是多少」：两个探针都必须能数出来、
        // 且数与逐格读数自洽。具体数字随世界种子变，所以不写死。
        assert!(
            dry_cells <= state.hydro.cell_count() as usize,
            "缺水格数不可能超过总格数"
        );
        assert!(
            below_capacity <= state.hydro.cell_count() as usize,
            "未灌满格数不可能超过总格数"
        );
        // 一年下来总会有格不在容量上，否则说明雨一次都没停过、探针也就没被真的走到。
        assert!(
            below_capacity > 0,
            "一整年每一格都停在容量上，说明没有一天是干的，这条探针什么也没证明"
        );
        assert!(
            below_capacity >= dry_cells,
            "低于 2 mm 的格必然也在未灌满的格里"
        );

        // R6 起这条出口**有落点了**：缺水会发 water.shortage。探针仍然有用（它查的是逐格
        // 土壤水），但「只能从状态查」这句话不再成立，所以下面把事件侧也钉住。
        //
        // 这条世界没有任何居民，所以需求为零、缺口为零，日志里只能有日历与别的事件，绝不会
        // 出现 water.shortage —— 空集也是一种断言：没有需求就不许报缺水。
        assert!(
            !state
                .narrative
                .events
                .iter()
                .any(|event| { event.kind().as_str() == crate::water::EVENT_KIND_WATER_SHORTAGE }),
            "没有居民的世界不该发缺水事件"
        );
    }

    /// 产流真的接住了：系统发的 `SetWaterDay` 里的 25 块产流，必须等于把同一天的
    /// `apply_day` 返回值逐格换体积再分块汇总的结果（断言 B 的系统级复验）。
    #[test]
    fn the_water_ledger_carries_the_runoff_the_basin_produced() {
        let state = world();
        let planet = state.physical.primary_planet.expect("世界有行星");
        // R11c2 的日雨有季节与湿干持续，第 1 天不再保证下雨；先找前 60 天里第一个
        // 真有雨的日子，否则下面的「产流 > 0」断言会在干燥日空转。
        let tick = (1..=60)
            .map(day_start)
            .find(|tick| {
                let cx = SystemContext {
                    state: &state,
                    tick: *tick,
                    rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, *tick),
                    events: &[],
                };
                daily_rain(&cx, planet).expect("抽取今日雨量").get() > 0
            })
            .expect("前 60 天至少有一个雨天");
        let changes = run_at(&state, tick);

        // 影子：按系统自己的输入重算一遍逐格收支，再走同一条换算路径汇总。
        let cx = SystemContext {
            state: &state,
            tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, tick),
            events: &[],
        };
        let rain = daily_rain(&cx, planet).expect("抽取今日雨量");
        let coefficient = RunoffCoefficient::from_ppm(state.hydro.runoff_ppm).expect("系数合法");
        let mut shadow = state.hydro.basin.clone();
        let fluxes = shadow
            .apply_day(
                rain,
                world_hydro::storm::storm_evapotranspiration(rain),
                coefficient,
            )
            .expect("合法输入");
        let expected = crate::water::runoff_by_subcatchment(&fluxes).expect("汇总不该失败");

        let written = changes
            .as_slice()
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetWaterDay { value } => Some(value.runoff_ml_day.clone()),
                _ => None,
            })
            .expect("每个世界日都该有一条水账");
        assert_eq!(
            written, expected,
            "水账里的 25 块产流必须等于逐格产流换算体积后的汇总"
        );
        assert_eq!(
            written.len(),
            crate::water::SUBCATCHMENTS,
            "25 块一块都不能少"
        );
        // 与逐格体积总量对齐：一格水都不许在汇总里丢掉。
        let area = world_hydro::basin::Grid::cell_area();
        let total_cells: i64 = fluxes
            .iter()
            .map(|flux| {
                world_domain::units::Millilitres::from_depth_and_area(flux.runoff, area)
                    .expect("体积不溢出")
                    .get()
            })
            .sum();
        assert_eq!(written.iter().sum::<i64>(), total_cells);
        assert!(
            total_cells > 0,
            "第 1 天一滴产流都没有，这条测试什么也没证明"
        );
    }
}
