//! 农业：耕地上的田块按作物一天天长，熟了要有人收（JOB-0102）。
//!
//! 这个系统只做一件新事：把「一块地」变成「一季庄稼」。它每二十四个 tick（一个模拟日）跑一次，
//! 做两件事：
//!
//! 1. **开田**——某块耕地还荒着，目录里又有一种作物在这个地点的气候里长，就开一块田。
//!    开田要种子，种子从那块地所在地点的粮食账本里扣，扣不够就不开（没有种子就没有收成）。
//! 2. **长田 / 收田**——每块田按作物自己的 `grow_ticks` 涨成长进度；满了一千个千分点之后，
//!    只有当地真的有农夫才收，没有农夫就留在田里等人。收成进同一本粮食账本，进度归零。
//!
//! # 为什么产量要按面积与季节折算
//!
//! 一块田的面积抄自它占的地块（乡野地的份额由 [`crate::state::WorldState::rules`] 的
//! `countryside_parcel_bp` 给，宅地 500，合计不能超过一个地点的 10,000），
//! 收成按 `作物单产 × 面积 / 100` 折算，再乘季节与供水两个千分系数。三个系数都能在状态里
//! 找到来源，没有一个是凭空写死的手感：
//!
//! | 系数 | 来源 |
//! |------|------|
//! | 面积 | 地块的 `area_bp`，开田时抄进田里 |
//! | 季节 | [`economy::season_factor_bp`]，与野生采集同一个日历 |
//! | 供水 | 本地有水面地块给 [`material::IRRIGATED_WATER_BP`]，否则 [`material::RAIN_WATER_BP`]；沙漠气候只有一半雨水 |
//!
//! # 供水这一环接到水账上（R5b）
//!
//! 上表的「供水」一条是 R5b 之前的**全部**判据：它只看地块与气候，完全不知道那天流域里有没有
//! 水。R5b 把它改成两级：
//!
//! 1. **上限**——上表那三条分支原样保留（历史决定，不是垃圾）；
//! 2. **折减**——再乘上这一天该地点的供水满足率 `supplied_ml_day / demand_ml_day`（来自
//!    [`crate::water::WaterSite`]，由 `hydrology_system` 每天写一次）。
//!
//! 结果是「沙漠里的田，就算河里水足也只有三成需水被满足」这种事仍然成立，而「不缺水的一天
//! 收成与 R5b 之前逐位相同」也成立——满足率是 10,000 时乘积就是上限本身。
//!
//! 满足率是**比例**，乘在**绝对供水**上。不能把它直接当成 `supply_bp` 传下去：
//! [`material::harvest_grams`] 的分母是作物自己的 `water_bp`，两者不是同一把尺子。
//!
//! # 为什么不在同一 tick 里既播种又收割
//!
//! 新开的田成长进度是零，当天不涨。这条约束让「第一天开田、第二天就有粮」不可能发生，也让
//! 单测能逐日对上账。
//!
//! # 写什么
//!
//! 物质层两条（[`Mutation::FoundField`] / [`Mutation::SetFieldGrowth`]），粮食账本一条
//! （[`Mutation::SetGoodStock`]）。同一地点的粮食账本**一个 tick 只写一次**：开田扣的种子与
//! 收割进的粮食先在内存里合成一本账，最后一次性落库，否则同一条 change set 会写同一个字段两次，
//! 被 applier 判成 [`crate::error::ApplyError::DuplicateWrite`]。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::economy;
use crate::error::SystemError;
use crate::labour::Trade;
use crate::material;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// 农业系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(47);

/// 一天跑一次：田是按天长的。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 农业系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 沙漠热带的雨水系数，千分：沙漠里下雨也只够耐旱作物喝一半。
///
/// 这是**默认值**（JOB-0114 起规则在 [`crate::state::WorldState::rules`] 的
/// `desert_rain_bp`），系统读状态而不是读这里。
pub const DESERT_RAIN_BP: BasisPoints = BasisPoints::new(3_000);

/// 沙漠气候的两个码：3 热带沙漠、4 寒带沙漠。
const DESERT_CLIMATES: [u8; 2] = [3, 4];

/// 农业系统的静态描述。
///
/// 读地理（气候）、社会（谁在当农夫）、物质层（地块、田块、作物目录）与日历；写物质层与市场。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Material,
        StateLens::Meta,
    ],
    &[
        StateLens::Material,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 种地与收割。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FarmingSystem;

impl FarmingSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for FarmingSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let season_bp = season_bp(cx)?;

        // 同一地点的粮食账本只落库一次，所以先在内存里合成。键是（地点，货）。
        let mut ledgers: BTreeMap<(EntityId, GoodId), GoodLedger> = BTreeMap::new();

        // ── 开田 ───────────────────────────────────────────────────────────
        let mut planned: u64 = 0;
        let locations: Vec<EntityId> = cx.state.physical.locations.keys().copied().collect();
        for location in locations {
            let Some(climate) = climate_code(cx.state, location) else {
                continue;
            };
            let parcel_of_field: Vec<EntityId> = cx
                .state
                .material
                .fields
                .values()
                .filter(|field| field.location == location)
                .map(|field| field.parcel)
                .collect();
            let parcels: Vec<(EntityId, BasisPoints)> = cx
                .state
                .material
                .parcels_at(location)
                .into_iter()
                .filter(|parcel| parcel.kind == material::ParcelKind::ARABLE)
                .filter(|parcel| !parcel_of_field.contains(&parcel.id))
                .map(|parcel| (parcel.id, parcel.area_bp))
                .collect();
            for (parcel, _area) in parcels {
                let Some((crop_id, seed)) = choose_crop(cx.state, climate, &mut ledgers, location)
                else {
                    continue;
                };
                let id = material::field_id_after(cx.state, planned);
                planned = planned.saturating_add(1);
                out.push(Mutation::FoundField {
                    id,
                    location,
                    parcel,
                    crop: crop_id,
                });
                charge_seed(&mut ledgers, cx.state, location, &seed);
            }
        }

        // ── 长田与收田 ─────────────────────────────────────────────────────
        for field in cx.state.material.fields.values() {
            let Some(crop) = cx.state.material.catalog.crop(field.crop) else {
                continue;
            };
            let per_day = material::growth_per_day(crop.grow_ticks);
            let grown = BasisPoints::new(
                field
                    .growth_bp
                    .get()
                    .saturating_add(per_day)
                    .min(BasisPoints::HUNDRED_PERCENT.get()),
            );
            if grown.get() < BasisPoints::HUNDRED_PERCENT.get() {
                out.push(Mutation::SetFieldGrowth {
                    id: field.id,
                    growth_bp: grown,
                });
                continue;
            }
            // 熟了。没有农夫就等：田里的庄稼不会自己走进粮仓。
            if !farmer_at(cx.state, field.location) {
                if field.growth_bp.get() < BasisPoints::HUNDRED_PERCENT.get() {
                    out.push(Mutation::SetFieldGrowth {
                        id: field.id,
                        growth_bp: BasisPoints::HUNDRED_PERCENT,
                    });
                }
                continue;
            }
            let supply = water_supply_bp(cx.state, field.location);
            // R48：这块地的地力由它所在区域的气候决定（纯函数，不进状态）。
            // R77：同一气候下，R76 派生的坡度越陡，USLE 的 LS 越大、地力越低。
            // R78：再乘该区域当前表土厚度的折减；厚度在 `WorldState.soil` 里，缺省 300 mm。
            let soil_bp = farming_soil_bp_at(cx.state, field.parcel);
            let grams = material::harvest_grams(
                crop.harvest_grams.get(),
                field.area_bp,
                season_bp,
                crop.water_bp,
                supply,
                soil_bp,
            );
            if grams.get() > 0 {
                let ledger = ledger_for(&mut ledgers, cx.state, field.location, crop.harvest);
                ledger.stock = Grams::new(ledger.stock.get().saturating_add(grams.get()));
                ledger.produced_last =
                    Grams::new(ledger.produced_last.get().saturating_add(grams.get()));
            }
            // 收到仓里的那一笔要在编年里留下（JOB-0118）：payload 是收成克数。
            if grams.get() > 0 {
                // R5a：这一茬为什么要收——因为这块地上的口粮压力。需求侧唯一被记录的事实
                // 是出生事件，所以边指向本地最近一条 `being.born`；没有就是 `None`（缺环，
                // 由 `worldctl explain` 显式报出）。
                let cause = crate::event::latest_birth_at(cx.events, field.location)
                    .map(world_domain::CausedBy::Event);
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event_with_cause(
                        crate::material::EVENT_FIELD_HARVESTED,
                        SYSTEM_ID,
                        field.id,
                        grams.get().to_le_bytes().to_vec(),
                        cause,
                    )?,
                });
            }
            out.push(Mutation::SetFieldGrowth {
                id: field.id,
                growth_bp: BasisPoints::new(0),
            });
        }

        // ── 落库 ───────────────────────────────────────────────────────────
        for ((location, good), ledger) in ledgers {
            let existing = existing_ledger(cx.state, location, good);
            if ledger.stock == existing.stock && ledger.produced_last == existing.produced_last {
                continue;
            }
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: existing.consumed_last,
            });
        }
        Ok(())
    }
}

/// 一个地点的粮食账本（读世界状态里的那一本，不是内存里的那本）。
fn existing_ledger(state: &WorldState, location: EntityId, good: GoodId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&good))
        .copied()
        .unwrap_or_default()
}

/// 取（或建）内存里合成的那本账。
fn ledger_for<'a>(
    ledgers: &'a mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    state: &WorldState,
    location: EntityId,
    good: GoodId,
) -> &'a mut GoodLedger {
    ledgers
        .entry((location, good))
        .or_insert_with(|| existing_ledger(state, location, good))
}

/// 这个地点的气候码；地点没有区域就算没有气候。
fn climate_code(state: &WorldState, location: EntityId) -> Option<u8> {
    let region = state.physical.locations.get(&location)?.region;
    state
        .physical
        .regions
        .get(&region)
        .map(|region| region.climate_code)
}

/// 这个地点的区域派生坡度（基点）；地点没有区域或气候未知时返回 `None`/0。
fn region_slope_bp(state: &WorldState, location: EntityId) -> Option<i32> {
    let region = state.physical.locations.get(&location)?.region;
    state
        .physical
        .regions
        .get(&region)
        .map(|region| i32::try_from(crate::terrain::region_slope_bp(region)).unwrap_or(i32::MAX))
}

/// 这个地块当前应使用的地力：气候 + 坡度 + 表土厚度 + 地块措施/改良度。
///
/// 地块/地点/区域/气候任一缺失时返回 [`world_hydro::soil::UNKNOWN_SOIL_BP`]；
/// `soil` 没登记时 [`crate::topsoil::SoilBook::depth_of`] 读作初始 300 mm，
/// 措施没登记读作 `generic`、改良度缺省为 0（`P=1`），所以 R79 之前的世界
/// 与“还没被侵蚀、没改良”的世界走同一条路径。
fn farming_soil_bp_at(state: &WorldState, parcel: EntityId) -> i32 {
    let Some(parcel) = state.material.parcels.get(&parcel) else {
        return world_hydro::soil::UNKNOWN_SOIL_BP;
    };
    let Some(location) = state.physical.locations.get(&parcel.location) else {
        return world_hydro::soil::UNKNOWN_SOIL_BP;
    };
    let Some(region) = state.physical.regions.get(&location.region) else {
        return world_hydro::soil::UNKNOWN_SOIL_BP;
    };
    let slope_bp = region_slope_bp(state, location.id).unwrap_or(0);
    let practice = state.parcel_practices.practice_of(parcel.id);
    let practice_bp = world_hydro::soil::support_practice_factor_bp_with_practice(
        parcel.improved_bp.get(),
        practice.code(),
        slope_bp,
    );
    world_hydro::soil::farming_soil_bp_with_slope_depth_and_practice(
        region.climate_code,
        slope_bp,
        state.soil.depth_of(region.id),
        practice_bp,
    )
}

/// 挑一种这里能长、种子也够的作物：按目录 id 升序取第一种，所以结果只取决于状态。
fn choose_crop(
    state: &WorldState,
    climate: u8,
    ledgers: &mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    location: EntityId,
) -> Option<(u16, Vec<(GoodId, Grams)>)> {
    for crop in &state.material.catalog.crops {
        if !crop.grows_in(climate) {
            continue;
        }
        let affordable = crop.seed.iter().all(|(good, grams)| {
            let stock = ledger_for(ledgers, state, location, *good).stock.get();
            stock >= grams.get()
        });
        if affordable {
            return Some((crop.id, crop.seed.clone()));
        }
    }
    None
}

/// 从账本里扣种子。
fn charge_seed(
    ledgers: &mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    state: &WorldState,
    location: EntityId,
    seed: &[(GoodId, Grams)],
) {
    for (good, grams) in seed {
        let ledger = ledger_for(ledgers, state, location, *good);
        ledger.stock = Grams::new(ledger.stock.get().saturating_sub(grams.get()));
    }
}

/// 这个地点今天有没有农夫上工。
///
/// 「有农夫」不是「有耕地」：地是地，人是人。没有人的田只能荒在那里——这正是 JOB-0102 要
/// 让仿真里出现的那件事。
fn farmer_at(state: &WorldState, location: EntityId) -> bool {
    state.society.beings.values().any(|being| {
        being.alive
            && being.location == location
            && state
                .society
                .roles
                .get(&being.id)
                .is_some_and(|role| role.trade == Trade::FARMER)
    })
}

/// 满足率的分母：万分之万。
///
/// 与水账的 ppm（百万分之）不是同一把尺子：这里比的是「作物需水满足了几成」，
/// [`crate::water::PPM_DENOMINATOR`] 比的是「份额占了多少」。两个常数各留一份，不互相借。
const SUPPLY_RATIO_BP: i64 = 10_000;

/// 一个地点这一天能供给多少水，千分。
///
/// 两级：先算**上限**（干旱气候 / 有水面地块 / 靠天吃饭这三条历史分支，顺序也不许动），
/// 再把这一天该地点的**供水满足率**乘上去（R5b）。
///
/// 满足率的三个边界，每一个都有理由：
///
/// * **这个地点没有水账**——说明那里没人住，[`crate::systems::hydrology_system`] 的
///   `site_demands` 不给空地点建表。没有账不等于没有水，所以不折减；
/// * **需求为 0**——没有需求就没有稀缺，同样不折减（分母为零绝不能变成绝收）；
/// * **供给为 0**——真的断水，系数为 0，全季绝收。这一条是水账能被看见的地方。
///
/// 全程整数，中间精度走 `i64`：收益是「一块 10,000 份额的地也不会有毫厘误差」，
/// 代价是一次转换。
fn water_supply_bp(state: &WorldState, location: EntityId) -> i32 {
    let ceiling = water_supply_ceiling_bp(state, location);
    let ratio = supply_ratio_bp(state, location);
    let scaled = i64::from(ceiling) * ratio / SUPPLY_RATIO_BP;
    i32::try_from(scaled).unwrap_or(ceiling)
}

/// 供给的**上限**，千分：R5b 之前 `water_supply_bp` 的全部逻辑，一条分支都没丢。
///
/// 干旱气候（热带沙漠 3、寒带沙漠 4）先判：沙漠里下雨也只够耐旱作物喝三成，与地里有没有
/// 水面无关——这是 JOB-0114 的决定，本批不推翻。
fn water_supply_ceiling_bp(state: &WorldState, location: EntityId) -> i32 {
    if let Some(climate) = climate_code(state, location)
        && DESERT_CLIMATES.contains(&climate)
    {
        return state.rules.desert_rain_bp.get();
    }
    let has_water = state
        .material
        .parcels_at(location)
        .into_iter()
        .any(|parcel| parcel.kind == material::ParcelKind::WATER);
    if has_water {
        material::IRRIGATED_WATER_BP
    } else {
        material::RAIN_WATER_BP
    }
}

/// 这一天该地点的供水满足率，千分：`supplied / demand`，落在 0 … 10,000。
///
/// 没有水账、没有需求都返回满额（10,000），理由见 [`water_supply_bp`]。钳位写在这里而不是
/// 靠下游兜底：满足率超过 100% 只可能来自坏账，静默夹住比让它溢出到收成里诚实。
///
/// 年度实测（`a_full_year_says_how_often_the_sky_pays_for_everything`）量「一年里有多少天
/// 作物喝饱」时用的也是这一个函数，不在测试里重写一份商。
fn supply_ratio_bp(state: &WorldState, location: EntityId) -> i64 {
    let Some(site) = state.water.sites.get(&location) else {
        return SUPPLY_RATIO_BP;
    };
    if site.demand_ml_day <= 0 {
        return SUPPLY_RATIO_BP;
    }
    let supplied = site.supplied_ml_day.max(0);
    (supplied.saturating_mul(SUPPLY_RATIO_BP) / site.demand_ml_day).clamp(0, SUPPLY_RATIO_BP)
}

/// 这一 tick 的季节系数。
fn season_bp(cx: &SystemContext<'_>) -> Result<i32, SystemError> {
    let local = cx
        .state
        .meta
        .clock
        .tick_to_local_datetime(cx.tick)
        .map_err(|source| SystemError::Failed {
            system: SYSTEM_ID,
            detail: format!(
                "the world clock cannot represent tick {tick}: {source}",
                tick = cx.tick
            ),
        })?;
    Ok(economy::season_factor_bp(
        local.day_of_year,
        cx.state.meta.clock.days_per_year,
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::labour::Role;
    use crate::material::{Field, Parcel, ParcelKind};
    use crate::state::{Being, Location, Market, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn place() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn parcel(counter: u128, kind: ParcelKind) -> Parcel {
        Parcel {
            id: id(EntityKind::Parcel, counter),
            location: place(),
            kind,
            area_bp: BasisPoints::new(2_000),
            holder: None,
            rent_bp: BasisPoints::new(0),
            improved_bp: BasisPoints::new(0),
            arrears_days: 0,
        }
    }

    fn state_with(climate: u8, parcels: Vec<Parcel>) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut markets = BTreeMap::new();
        let mut market = Market::new(place());
        // R9 之后播量是 2,145 公斤/块（150 kg/ha × 14.29 ha），仓里十吨谷子够播四次，
        // 也够让测试看清算完种子之后还剩多少。
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(10_000),
                produced_last: Grams::ZERO,
                consumed_last: Grams::ZERO,
                price: world_domain::Money::ZERO,
            },
        );
        markets.insert(place(), market);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::from([(
                    region_id,
                    Region {
                        id: region_id,
                        name: "here".to_owned(),
                        climate_code: climate,
                        food_capacity: Grams::new(1_000),
                        x: 0,
                        y: 0,
                    },
                )]),
                locations: BTreeMap::from([(
                    place(),
                    Location {
                        id: place(),
                        region: region_id,
                        name: "site".to_owned(),
                        food_stock: Grams::new(1_000),
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::new(1),
                    },
                )]),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for parcel in parcels {
            state.material.parcels.insert(parcel.id, parcel);
        }
        state.economy.markets = markets;
        state
    }

    fn add_field(state: &mut WorldState, counter: u128, crop: u16, growth: i32) {
        let field_parcel = id(EntityKind::Parcel, counter);
        state
            .material
            .parcels
            .entry(field_parcel)
            .or_insert_with(|| {
                let mut holder = parcel(counter, ParcelKind::ARABLE);
                holder.id = field_parcel;
                holder
            });
        let field = Field {
            id: id(EntityKind::Field, counter),
            location: place(),
            parcel: field_parcel,
            crop,
            area_bp: BasisPoints::new(2_000),
            growth_bp: BasisPoints::new(growth),
            harvests: 0,
        };
        state.material.fields.insert(field.id, field);
    }

    fn employ_farmer(state: &mut WorldState) {
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "farmer".to_owned(),
                location: place(),
                hunger: BasisPoints::new(0),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        state.society.roles.insert(
            being,
            Role {
                trade: Trade::FARMER,
                ..Role::default()
            },
        );
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        FarmingSystem::new()
            .run(&context(state), &mut changes)
            .expect("farming system runs");
        changes.as_slice().to_vec()
    }

    fn fields(changes: &[Mutation]) -> Vec<(EntityId, u16, EntityId)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::FoundField {
                    id, crop, parcel, ..
                } => Some((*id, *crop, *parcel)),
                _ => None,
            })
            .collect()
    }

    fn stock_of(changes: &[Mutation], good: GoodId) -> Option<Grams> {
        changes.iter().rev().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                good: written,
                stock,
                ..
            } if *written == good => Some(*stock),
            _ => None,
        })
    }

    #[test]
    fn an_arable_parcel_gets_a_crop_that_grows_in_that_climate() {
        // 热带雨林（0）在目录里只有水稻能长，所以荒地开出的是水稻，不是小麦。
        let state = state_with(0, vec![parcel(1, ParcelKind::ARABLE)]);
        let found = fields(&run(&state));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, 1, "水稻 id 是 1");
        assert_eq!(
            found[0].2,
            id(EntityKind::Parcel, 1),
            "田要记着它种在哪块地上"
        );
    }

    #[test]
    fn a_parcel_that_already_has_a_field_is_not_sown_again() {
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        add_field(&mut state, 1, 0, 0);
        assert!(fields(&run(&state)).is_empty(), "一块地只能有一块田");
    }

    #[test]
    fn a_field_grows_one_day_of_growth_per_run() {
        // 草原（5）种小麦，R9 之后一季 2,880 tick（120 天），所以一天长
        // 24 × 10_000 / 2_880 = 83 个千分点。
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        add_field(&mut state, 1, 0, 0);
        let changes = run(&state);
        let growth = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetFieldGrowth { growth_bp, .. } => Some(growth_bp.get()),
            _ => None,
        });
        assert_eq!(growth, Some(83));
    }

    #[test]
    fn a_ripe_field_waits_for_a_farmer() {
        // 熟了但没有农夫：田停在满值，一粒粮也不进账本。
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        // R9 之后一天只长 83 个千分点，所以「差一天熟」要从 10_000 − 83 起算。
        add_field(&mut state, 1, 0, 9_917);
        let changes = run(&state);
        assert!(
            stock_of(&changes, GoodId::GRAIN).is_none(),
            "没人收就不该有粮"
        );
        let growth = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetFieldGrowth { growth_bp, .. } => Some(growth_bp.get()),
            _ => None,
        });
        assert_eq!(growth, Some(10_000), "田要停在满值等人");
    }

    #[test]
    fn a_farmer_harvests_into_the_ledger_and_clears_the_field() {
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        add_field(&mut state, 1, 0, 10_000);
        employ_farmer(&mut state);
        let season = {
            let local = state
                .meta
                .clock
                .tick_to_local_datetime(state.meta.tick)
                .expect("tick zero is a date");
            economy::season_factor_bp(local.day_of_year, state.meta.clock.days_per_year)
        };
        // 小麦每满额地块 4,285 公斤（R9：6 t/ha × 14.29 ha），两千份额收五分之一，
        // 再乘季节系数与这块地的地力（R48；地力的数值由 world-hydro 自己的单测钉住，
        // 这条测试管的是「收成进账本、田清零、编年记一笔」）。
        let soil = expected_soil_bp(&state);
        let expected =
            material::harvest_grams(4_285, BasisPoints::new(2_000), season, 6_000, 6_000, soil);
        let changes = run(&state);
        assert_eq!(
            stock_of(&changes, GoodId::GRAIN),
            Some(Grams::new(10_000 + expected.get())),
            "收成要进本地账本"
        );
        let growth = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetFieldGrowth { growth_bp, .. } => Some(growth_bp.get()),
            _ => None,
        });
        assert_eq!(growth, Some(0), "收完重新从零长");
        // 收成要进编年（JOB-0118）：payload 是这一季进了账本的克数。
        let harvested = changes.iter().find_map(|mutation| match mutation {
            Mutation::AppendEvent { draft }
                if draft.kind.as_str() == crate::material::EVENT_FIELD_HARVESTED =>
            {
                Some(draft.payload.as_bytes().to_vec())
            }
            _ => None,
        });
        let payload = harvested.expect("收割要记一笔");
        let grams = i64::from_le_bytes(payload.as_slice().try_into().expect("八字节"));
        assert_eq!(grams, expected.get());
    }

    #[test]
    fn a_thinner_topsoil_lowers_the_same_fields_harvest() {
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        add_field(&mut state, 1, 0, 10_000);
        employ_farmer(&mut state);
        let deep = harvest_grams_of(&state).expect("厚土要收一季");
        let deep_soil = expected_soil_bp(&state);
        state.soil.set_depth(id(EntityKind::Region, 1), 12_900);
        let thin_soil = expected_soil_bp(&state);
        let thin = harvest_grams_of(&state).expect("薄土也要收一季");
        assert!(thin_soil < deep_soil, "12,900 的折产因子应低于 10,000");
        assert!(thin < deep, "同一块地薄土收成 {thin} 应低于厚土 {deep}");
    }

    #[test]
    fn sowing_takes_seed_from_the_ledger() {
        // R9 之后小麦播量是 2,145 公斤/块（150 kg/ha × 14.29 ha）：仓里一万吨，
        // 开完一亩田应该剩 7,855 吨。
        let state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        let changes = run(&state);
        assert_eq!(fields(&changes).len(), 1);
        assert_eq!(
            stock_of(&changes, GoodId::GRAIN),
            Some(Grams::new(10_000 - 2_145))
        );
    }

    #[test]
    fn a_woodland_parcel_is_never_sown() {
        let state = state_with(5, vec![parcel(1, ParcelKind::WOODLAND)]);
        assert!(fields(&run(&state)).is_empty(), "林地不是耕地");
    }

    /// 一整年的实测：**水账到底有没有跨日蓄水**（R5b 第 2 次运行补的证据）。
    ///
    /// # 这条测试在回答什么
    ///
    /// `crate::water::advance_day` 的供给池只来自**当天**的 `runoff_ml_day`：产流每天被整列
    /// 覆盖、取水每天清零，`runoff_ml_year` / `supplied_ml_year` 只是报表累计，不参与供给。
    /// 全仓没有水库、没有地下水、没有跨日存量。于是每一天的水账都是「当天降多少、当天能用
    /// 多少」，旱天就是滴水全无。
    ///
    /// 这决定了「作物接水」到底接成了什么：如果零产流的天数占很高比例，那就是「大部分日子
    /// 绝收」，模型是坏的；如果很少，说明 35% 的日降雨概率配得上。**这一条不许只凭印象下结论。**
    ///
    /// # 量什么
    ///
    /// 跑满 365 个世界日，逐日推进真实的水文系统并把水账落库，再数：零产流天数、喝饱/部分/
    /// 一滴没有各多少天、平均供水满足率、`water.shortage` 事件总数、单日收成的最大/最小值。
    /// 满足率走 `supply_ratio_bp`——与作物折减用的是同一个商，测试里不另写一份。
    #[test]
    fn a_full_year_says_how_often_the_sky_pays_for_everything() {
        use crate::applier::{ApplyContext, apply};
        use world_hydro::Basin;

        let days = 365_u64;
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        let planet = id(EntityKind::Planet, 1);
        let region = id(EntityKind::Region, 1);
        state.physical.primary_planet = Some(planet);
        state
            .physical
            .regions
            .get_mut(&region)
            .expect("区域存在")
            .climate_code = 5;
        // 目录与流域都要有，否则水文学与农学都无从谈起。
        state.material.catalog = crate::state::Catalog::builtin();
        state.hydro.basin = Basin::default();

        let mut zero_runoff_days = 0_u64;
        let mut full_days = 0_u64;
        let mut partial_days = 0_u64;
        let mut ratio_sum = 0_i64;
        let mut shortage_events = 0_usize;
        let mut harvest_min = i64::MAX;
        let mut harvest_min_after_warmup = i64::MAX;
        let mut zero_harvest_days = 0_u64;
        let mut zero_harvest_after_warmup = 0_u64;
        let mut harvest_max = 0_i64;
        let mut harvest_sum = 0_i64;

        for day in 1..=days {
            let tick = Tick::new(day * u64::from(crate::state::DEFAULT_DAY_LENGTH_TICKS));
            // 水文：产流 → 取水 → 供水/缺口。落库之后 `state.water.sites` 才有当天的账。
            let mut hydro = ChangeSet::new();
            let hydro_cx = SystemContext {
                state: &state,
                tick,
                rng: crate::system::RngScope::new(
                    state.meta.world_seed,
                    crate::systems::hydrology_system::SYSTEM_ID,
                    tick,
                ),
                events: &[],
            };
            crate::systems::hydrology_system::HydrologySystem::new()
                .run(&hydro_cx, &mut hydro)
                .expect("水文推进不该失败");
            state.meta.tick = tick;
            if !hydro.is_empty() {
                apply(
                    &mut state,
                    &hydro,
                    &ApplyContext::new(
                        tick,
                        crate::systems::hydrology_system::SYSTEM_ID,
                        crate::systems::hydrology_system::META.stage,
                    ),
                )
                .expect("水账必须能落库");
            }

            if state.water.runoff_ml_day.iter().sum::<i64>() == 0 {
                zero_runoff_days += 1;
            }
            let ratio = supply_ratio_bp(&state, place());
            ratio_sum += ratio;
            if ratio >= 10_000 {
                full_days += 1;
            } else if ratio > 0 {
                partial_days += 1;
            }
            shortage_events += hydro
                .as_slice()
                .iter()
                .filter(|mutation| {
                    matches!(
                        mutation,
                        Mutation::AppendEvent { draft }
                            if draft.kind.as_str() == crate::water::EVENT_KIND_WATER_SHORTAGE
                    )
                })
                .count();

            // 单日收成：这一天一块 2,000 份额的麦田能收多少克（成熟才收，这里只算量）。
            let local = state
                .meta
                .clock
                .tick_to_local_datetime(tick)
                .expect("tick 落在一个合法日期上");
            let season =
                economy::season_factor_bp(local.day_of_year, state.meta.clock.days_per_year);
            let grams = material::harvest_grams(
                4_285,
                BasisPoints::new(2_000),
                season,
                6_000,
                i32::try_from(6_000_i64 * ratio / 10_000).unwrap_or(0),
                10_000,
            )
            .get();
            harvest_min = harvest_min.min(grams);
            harvest_max = harvest_max.max(grams);
            harvest_sum += grams;
            if grams == 0 {
                zero_harvest_days += 1;
            }
            // 前 10 天是库容从空到有水的起动期；R11c2 换成季节化天气后，
            // 年初可能连续几天没有产流，不能拿“第 1 天就有蓄水”当常态。
            if day > 10 {
                harvest_min_after_warmup = harvest_min_after_warmup.min(grams);
                if grams == 0 {
                    zero_harvest_after_warmup += 1;
                }
            }
        }

        let average_ratio = ratio_sum / i64::try_from(days).expect("365 落在 i64 里");
        println!(
            "R5b 年度实测（{days} 天）：零产流 {zero_runoff_days} 天（{}%）、\
             喝饱 {full_days} 天、部分供给 {partial_days} 天、一滴没有 {} 天、\
             平均满足率 {average_ratio} bp、water.shortage {shortage_events} 条、\
             单日收成 {harvest_min}…{harvest_max} g（合计 {harvest_sum} g）、\
             零收成 {zero_harvest_days} 天（起动后 {zero_harvest_after_warmup} 天）",
            zero_runoff_days * 100 / days,
            days - full_days - partial_days,
        );

        // 口径断言（不是数值钉死）：这些量必须自洽，否则上面的读数不可信。
        assert!(zero_runoff_days <= days, "零产流天数不可能超过总天数");
        assert!(
            (0..=10_000).contains(&average_ratio),
            "平均满足率落在 0 … 10,000：{average_ratio}"
        );
        assert_eq!(
            full_days + partial_days + (days - full_days - partial_days),
            days,
            "三档天数加起来必须是全年"
        );
        assert!(
            harvest_min <= harvest_max,
            "单日收成的区间必须有序：{harvest_min} > {harvest_max}"
        );
        // R8 之前这里钉的是 `harvest_min == 0`（「没有蓄水 → 旱天必然绝收」）。
        // **蓄水加上之后这条如预期变红**（实测 `left: 600, right: 0`），所以改成新断言：
        // 起动期之后最差的一天也必须有余粮，也就是「零产流不再等于绝收」。
        // R11c2 把日雨换成月度转移 + 经验强度，年初可能连着几天无产流，库容从空开始，
        // 所以只把起动期（前 10 天）排除，不把「第 1 天就有蓄水」当成常态。
        assert!(
            zero_harvest_after_warmup == 0,
            "R8 加了跨日蓄水之后，起动期之后零产流的日子不该再绝收；\
             实测起动后零收成 {zero_harvest_after_warmup} 天、最小收成 \
             {harvest_min_after_warmup} g（0 说明蓄水没接上，回看 water.rs 的 stored_ml）",
        );

        // 蓄水的另一半：默认库容按取水许可定（许可 × STORAGE_DAYS），比世界日需求大七个
        // 数量级，所以 **「部分供给」这一档在默认场景里恒为 0**——库永远灌满、永远抽不干。
        // 这不是接线错误：`storage_makes_partial_supply_structurally_possible` 用压小的库容
        // 证明那条路径是通的。要让默认场景出这一档，得把库容锚点从「许可」改成「需求」，
        // 那是产品决定（见 `docs/11` §3.0 与 `jobs/r8-water-storage/verification.md` §6.B）。
        // 这里只把「恒为 0」记成可断言的事实，不假装它出现了。
        // R9 之后农业需水从 1 mL/bp/日 抬到 297,619 mL/bp/日，取水许可（8,000 m³/日）第一次
        // 成为约束：默认场景里「部分供给」不再是结构性的 0 天，而是常态。这里量的是**比例**
        // 而不是钉死一个天数，因为天数取决于降雨 RNG 与许可两个锚点。
        assert!(
            full_days < days,
            "R9 之后农业需水已经能顶到取水许可，不该全年喝饱（实测 {full_days}/{days} 天）",
        );
    }

    #[test]
    fn a_climate_nothing_grows_in_stays_fallow() {
        // 冰原（13）：目录里没有一种作物认这个气候。
        let state = state_with(13, vec![parcel(1, ParcelKind::ARABLE)]);
        assert!(fields(&run(&state)).is_empty(), "冰原上种不出东西");
    }

    /// 给这个地点记一本水账：需求与供给都由调用方给。
    fn water_account(state: &mut WorldState, demand_ml: i64, supplied_ml: i64) {
        state.water.sites.insert(
            place(),
            crate::water::WaterSite {
                subcatchment: 0,
                demand_ml_day: demand_ml,
                supplied_ml_day: supplied_ml,
                shortfall_ml_day: (demand_ml - supplied_ml).max(0),
                demand_ml_year: demand_ml,
                supplied_ml_year: supplied_ml,
                shortfall_ml_year: (demand_ml - supplied_ml).max(0),
                domestic_demand_ml_day: demand_ml,
            },
        );
    }

    /// 这一块地当前应该用的地力（与系统同一条气候+坡度+厚度+改良度路径）。
    fn expected_soil_bp(state: &WorldState) -> i32 {
        super::farming_soil_bp_at(state, id(EntityKind::Parcel, 1))
    }

    /// 一场收割进账本的克数（没有收成时是 `None`）。
    fn harvest_grams_of(state: &WorldState) -> Option<i64> {
        let changes = run(state);
        let payload = changes.iter().find_map(|mutation| match mutation {
            Mutation::AppendEvent { draft }
                if draft.kind.as_str() == crate::material::EVENT_FIELD_HARVESTED =>
            {
                Some(draft.payload.as_bytes().to_vec())
            }
            _ => None,
        })?;
        Some(i64::from_le_bytes(
            payload.as_slice().try_into().expect("八字节"),
        ))
    }

    /// R5b 的核心：水账的满足率真的折减收成，而且是**乘**在绝对供水上。
    ///
    /// 三行情景就是「作物这一环接上了」的最小证据：满额、缺一半、全断。
    #[test]
    fn the_water_account_scales_the_harvest_by_its_supply_ratio() {
        let season = {
            let probe = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
            let local = probe
                .meta
                .clock
                .tick_to_local_datetime(probe.meta.tick)
                .expect("tick zero is a date");
            economy::season_factor_bp(local.day_of_year, probe.meta.clock.days_per_year)
        };
        // 上限 6,000（草原、没有水面地块）；满足率 100% / 50% / 0% 各算一次。
        let full = {
            let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
            add_field(&mut state, 1, 0, 10_000);
            employ_farmer(&mut state);
            water_account(&mut state, 1_000, 1_000);
            harvest_grams_of(&state).expect("满额供水要收得进仓")
        };
        let half = {
            let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
            add_field(&mut state, 1, 0, 10_000);
            employ_farmer(&mut state);
            water_account(&mut state, 1_000, 500);
            harvest_grams_of(&state).expect("缺水一半仍然有收成")
        };
        let none = {
            let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
            add_field(&mut state, 1, 0, 10_000);
            employ_farmer(&mut state);
            water_account(&mut state, 1_000, 0);
            harvest_grams_of(&state)
        };
        // 满额供水时乘积就是上限本身（再乘地力，R48/R77）。
        let probe = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        let soil = expected_soil_bp(&probe);
        assert_eq!(
            full,
            material::harvest_grams(4_285, BasisPoints::new(2_000), season, 6_000, 6_000, soil)
                .get(),
            "满额供水不许改变既有收成",
        );
        let half_expected =
            material::harvest_grams(4_285, BasisPoints::new(2_000), season, 6_000, 3_000, soil)
                .get();
        assert_eq!(half, half_expected, "满足率 50% 等于供水 3,000");
        assert!(half < full, "缺一半必须真的减产：{half} vs {full}");
        assert_eq!(none, None, "完全断水这一季一粒不收");
        // 三行实测数供 verification 引用（`-- --nocapture` 才看得见）。
        println!(
            "R5b 收成实测：满足率 100% → {full} g；50% → {half} g；0% → 0 g\
             （季节系数 {season}，小麦 4,285 公斤/满额地块，2,000 份额，上限 6,000）",
        );
    }

    /// 同一块地搬到高地，收成必须因为 R76 派生的坡度而下降。
    #[test]
    fn a_highland_field_harvests_less_than_a_coastal_field() {
        let at_y = |y: u16| {
            let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
            add_field(&mut state, 1, 0, 10_000);
            employ_farmer(&mut state);
            for region in state.physical.regions.values_mut() {
                region.y = y;
            }
            harvest_grams_of(&state).expect("这块地能收")
        };
        let coast = at_y(0);
        let highland = at_y(2);
        assert!(highland < coast, "高地收成 {highland} 必须低于海岸 {coast}");
    }

    /// 干旱气候与「有没有水面地块」这两条历史语义一条都不许丢（R5b 把它们降为上限）。
    #[test]
    fn desert_and_dry_plots_keep_their_old_supply_as_a_ceiling() {
        let desert = state_with(3, vec![parcel(1, ParcelKind::ARABLE)]);
        assert_eq!(
            water_supply_bp(&desert, place()),
            desert.rules.desert_rain_bp.get(),
            "沙漠气候先判，与有没有水面无关",
        );
        let wet = state_with(5, vec![parcel(1, ParcelKind::WATER)]);
        assert_eq!(
            water_supply_bp(&wet, place()),
            material::IRRIGATED_WATER_BP,
            "有水面地块就是灌溉上限",
        );
        let dry = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        assert_eq!(
            water_supply_bp(&dry, place()),
            material::RAIN_WATER_BP,
            "没有水面地块就靠天吃饭",
        );
    }

    /// 没有水账、需求为零都不是「缺水」：不能用零分母把庄稼判死。
    #[test]
    fn a_place_without_a_water_account_is_not_throttled() {
        let mut state = state_with(5, vec![parcel(1, ParcelKind::ARABLE)]);
        assert_eq!(supply_ratio_bp(&state, place()), 10_000, "没有账就不折减");
        water_account(&mut state, 0, 0);
        assert_eq!(
            supply_ratio_bp(&state, place()),
            10_000,
            "没有需求就没有稀缺"
        );
        water_account(&mut state, 4_000, 1_000);
        assert_eq!(supply_ratio_bp(&state, place()), 2_500, "四分之一");
    }
}
