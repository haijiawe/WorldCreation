//! 自然·世界通路：地形承载、天气、退化与现存生态系统。
//!
//! 这是自然层的慢通路。它运行于 [`Stage::DerivePhysical`]，在任何东西
//! 读取物理世界之前，而且它的工作每个 **世界日** 做一次，而不是
//! 每个 tick 一次：天气、衰变与增长是每日事实，逐 tick 通路只会
//! 把同样的数字按日照长度乘一遍。
//!
//! 该通路依次推导的东西：
//!
//! 1. **地形承载**（CAP-030）——区域的承载容量由地形与其当前
//!    健康推导，因此地形是原因，而不是标签。
//! 2. **天气与退化**（CAP-031）——每个区域每天一次天气抽取；极端
//!    的日子会退化区域，而足够长时间安静的区域会恢复。
//! 3. **生产者增长**（CAP-032）——生产者朝其能承载的容量增长，
//!    受区域健康约束，以绝对生物量写入。
//! 4. **资源同步**（CAP-036）——每个地点的荒野存量被提升到由容量与
//!    生产者生物量算出的目标，绝不降低、也绝不累加。
//! 5. **领地**（CAP-030）——与自己土地相邻的派系可以宣称相邻
//!    区域；相邻关系就是闸门，这正是该 CAP 不变量所关于的东西。
//!
//! 每个数字都由状态与 tick 推导；唯一的随机性是天气
//! 抽取，它走系统自身的 [`RngScope`](crate::system::RngScope) 流。该
//! 通路通过规划 map 写入绝对值，因此一个物种或地点每个 tick 至多
//! 写入一次。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::nature::{
    EVENT_KIND_DISASTER_START, EVENT_KIND_ENVIRONMENT_DEGRADE, EVENT_KIND_ENVIRONMENT_RECOVER,
    EVENT_KIND_TERRITORY_CLAIM, EVENT_KIND_WEATHER_EXTREME, climate, ecology, environment,
    geography, hazard, resource_sync,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use world_rng::Purpose;

/// 自然世界通路的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(18);

/// 该通路每个 tick 运行；其中每日闸才是真正的调度。
pub const RUN_EVERY_TICKS: u32 = 1;

/// 自然世界通路的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 每隔多少个世界日，一个派系尝试宣称相邻区域。
pub const CLAIM_INTERVAL_DAYS: u64 = 5;

/// 自然世界通路的静态描述。
///
/// 它读取时钟（[`StateLens::Meta`]）、地理与现存生物量
/// （[`StateLens::Physical`]、[`StateLens::Ecology`]）以及它折叠的历史
/// （[`StateLens::Narrative`]）；它写入相同的物理与生态聚合，外加它宣告的
/// 事件。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DerivePhysical,
    &[
        StateLens::Meta,
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Narrative,
    ],
    &[
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 每天推导一次世界的物理与生态状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NatureWorldSystem;

impl NatureWorldSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NatureWorldSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 没有星球的世界没有自然层。在这里不做任何 mutation 就返回，
        // 使每个自然层之前的测试夹具保持逐位不变。
        if !crate::nature::layer_active(cx.state) {
            return Ok(());
        }
        let clock = &cx.state.meta.clock;
        let Some(day) = crate::nature::day_index(clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "the world clock has a zero day length".to_string(),
            });
        };
        let Some(season) = crate::nature::season_of_tick(clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "the world clock cannot place this tick in a season".to_string(),
            });
        };
        // 以下一切都是每日事实。
        if !crate::nature::is_day_start(clock, cx.tick) {
            return Ok(());
        }
        if day == 0 {
            // 第零日是世界被撰写时的样子：测量它，不要改写它。
            return Ok(());
        }

        let regions: Vec<EntityId> = cx.state.physical.regions.keys().copied().collect();
        let mut biomass_plan: BTreeMap<EntityId, Grams> = BTreeMap::new();
        let mut capacity_plan: BTreeMap<EntityId, Grams> = BTreeMap::new();
        let mut stock_plan: BTreeMap<EntityId, Grams> = BTreeMap::new();

        // --- 1/2. 地形承载、天气与退化，一次一个区域。 ---
        for region in &regions {
            let health = environment::region_environment(cx.state, *region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let terrain = geography::terrain(cx.state, *region);
            let derived = geography::derived_capacity(terrain, output_bp);
            let current = cx
                .state
                .physical
                .regions
                .get(region)
                .map_or(Grams::ZERO, |record| record.food_capacity);
            if derived != current {
                capacity_plan.insert(*region, derived);
            }

            // 每个区域每天一次天气抽取。该掷骰按区域与 tick 键入，
            // 因此同一区域的同一天每次运行都抽到同样的天气。
            let mut stream = cx.rng.stream(*region, Purpose::Climate);
            let weather_roll = stream
                .next_u32_below(u32::from(climate::WEATHER_WEIGHT_TOTAL_BP))
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            let weather = climate::pick_weather(season, weather_roll);
            let extreme_roll = stream
                .next_u32_below(u32::from(climate::WEATHER_WEIGHT_TOTAL_BP) * 4)
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            let extreme = climate::extreme_weather(season, extreme_roll);
            // 普通的极端天气（一场风暴、一个冰雹日）会被记录，但不会给
            // 土地留下伤痕；更罕见的气候极端才会退化它。把这两个
            // 触发条件分开，正是让恢复所需的安静月份真正可达的原因。
            let mut degraded = false;
            if let Some(extreme) = extreme {
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_WEATHER_EXTREME)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(weather_payload(extreme.code(), day))),
                });
                // 极端气候事件才是退化土地的东西。
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_ENVIRONMENT_DEGRADE)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(environment::degrade_payload(
                        environment::DEGRADE_PER_EXTREME_WEATHER,
                        day,
                    ))),
                });
                degraded = true;
            } else if weather.is_extreme() {
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_WEATHER_EXTREME)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(weather_payload(weather.code(), day))),
                });
            }
            // 恢复是它自己的事实，且不会被湿润天气取消：重要的是
            // 没有极端事件在 `RECOVER_INACTIVITY_DAYS` 内退化过该区域。
            if !degraded
                && health.degradation > 0
                && environment::should_recover(day, health.last_degradation_day)
            {
                let amount = health.degradation.min(environment::RECOVER_PER_DAY);
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_ENVIRONMENT_RECOVER)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(environment::recover_payload(amount, day))),
                });
            }
        }

        // --- 3. 生产者朝其区域能承载的量增长。 ---
        for species in ecology::producer_species(cx.state) {
            let Some(region) = ecology::habitat(cx.state, species) else {
                continue;
            };
            let health = environment::region_environment(cx.state, region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let capacity = ecology::producer_capacity(cx.state, region, output_bp);
            let current = biomass_after(&biomass_plan, cx.state, species);
            let growth = ecology::growth_grams(current, capacity, ecology::GROWTH_PER_DAY_BP);
            if growth > Grams::ZERO {
                biomass_plan.insert(
                    species,
                    Grams::new(current.get().saturating_add(growth.get())),
                );
            }
        }

        // --- 4. 资源同步：把现存作物压到生物圈能承载的量。 ---
        let mut per_region_producers: BTreeMap<EntityId, Grams> = BTreeMap::new();
        for species in ecology::producer_species(cx.state) {
            let Some(region) = ecology::habitat(cx.state, species) else {
                continue;
            };
            let biomass = biomass_after(&biomass_plan, cx.state, species);
            let entry = per_region_producers
                .entry(region)
                .or_insert_with(|| Grams::new(0));
            *entry = Grams::new(entry.get().saturating_add(biomass.get()));
        }
        for (location_id, location) in &cx.state.physical.locations {
            let region = location.region;
            let producers = per_region_producers
                .get(&region)
                .copied()
                .unwrap_or(Grams::ZERO);
            let health = environment::region_environment(cx.state, region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let ceiling = resource_sync::target_stock(location.food_capacity, producers, output_bp);
            // 这是上限，不是下限，而这正是经济与自来水的全部区别。
            // 增长属于 `resource_system`，它每六个 tick 加上 `Location::regen_per_tick`；
            // 本通路只把现存作物降低到当地生物圈能承载的量。
            // 若写为下限，它会在下一个 tick 就补满每个亏空，
            // 于是任何收获都不再花费什么，自然层也记录了零死亡
            // （JOB-0069）。写为上限后，`target_stock` 的承诺成立：一个濒危的
            // 生产者基底确实会停止喂养其上的聚落。目标是
            // 绝对值，因此在未变化的世界中运行两次会让存量保持不变。
            if ceiling.get() < location.food_stock.get() {
                stock_plan.insert(*location_id, ceiling);
            }
        }

        // --- 5. 领地：只有已持有相邻土地的派系才能宣称。 ---
        let claims = geography::territorial_claims(cx.state);
        if day % CLAIM_INTERVAL_DAYS == 0 {
            for faction in cx.state.society.factions.keys() {
                let candidate = if claims.values().any(|holder| holder == faction) {
                    // 一个已成型的派系推进其边界。
                    claims.iter().find_map(|(region, holder)| {
                        if holder != faction {
                            return None;
                        }
                        geography::neighbours(cx.state, *region)
                            .into_iter()
                            .find(|candidate| !claims.contains_key(candidate))
                    })
                } else {
                    // 一个无地派系夺取它所能夺的第一个区域。
                    regions.first().copied()
                };
                let Some(candidate) = candidate else {
                    continue;
                };
                if !geography::can_claim(cx.state, *faction, candidate) {
                    continue;
                }
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_TERRITORY_CLAIM)?,
                        EventActor::System(SYSTEM_ID),
                        candidate,
                    )
                    .with_payload(Payload::new(claim_payload(*faction, candidate))),
                });
            }
        }

        // --- 灾害从这里开始，因此生命通路永远只 *闭合* 它们。 ---
        for region in &regions {
            if hazard::has_active_disaster(cx.state, *region) {
                continue; // idempotent: one live disaster per region, ever
            }
            let terrain = geography::terrain(cx.state, *region);
            let has_coast = geography::neighbours(cx.state, *region)
                .into_iter()
                .any(|neighbour| {
                    geography::terrain(cx.state, neighbour) == geography::Terrain::Coastal
                });
            let mut stream = cx.rng.stream(*region, Purpose::Terrain);
            let trigger =
                stream
                    .next_u32_below(FULL_SCALE_U32)
                    .map_err(|source| SystemError::Rng {
                        system: SYSTEM_ID,
                        source,
                    })?;
            for kind in hazard::DisasterKind::ALL {
                if !hazard::gate(kind, terrain, season, has_coast) {
                    continue;
                }
                let probability = hazard::DISASTER_PROBABILITY_BP[kind.code() as usize];
                if i64::from(trigger) >= i64::from(probability) {
                    continue;
                }
                let magnitude_roll =
                    stream
                        .next_u32_below(MAX_MAGNITUDE_ROLL)
                        .map_err(|source| SystemError::Rng {
                            system: SYSTEM_ID,
                            source,
                        })?;
                let magnitude = hazard::roll_magnitude(magnitude_roll);
                let end_day = day.saturating_add(hazard::duration_days(magnitude));
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_DISASTER_START)?,
                        EventActor::System(SYSTEM_ID),
                        *region,
                    )
                    .with_payload(Payload::new(hazard::disaster_payload(
                        kind, magnitude, day, end_day,
                    ))),
                });
                break;
            }
        }

        for (region, capacity) in capacity_plan {
            out.push(Mutation::SetRegionCapacity {
                id: region,
                food_capacity: capacity,
            });
        }
        for (species, value) in biomass_plan {
            out.push(Mutation::SetBiomass { species, value });
        }
        for (location, value) in stock_plan {
            out.push(Mutation::SetFoodStock {
                id: location,
                value,
            });
        }
        Ok(())
    }
}

/// 作为 `u32` 的一百分之百，用于有界 RNG 抽取。
const FULL_SCALE_U32: u32 = 10_000;

/// 灾害表能接受的最大强度掷骰。
const MAX_MAGNITUDE_ROLL: u32 = 10;

/// 构建一个自然事件类型，遇到缺陷时报告而不是 panic。
fn nature_kind(name: &str) -> Result<KindId, SystemError> {
    KindId::new(name).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 某物种经本通路规划写入后的生物量。
fn biomass_after(plan: &BTreeMap<EntityId, Grams>, state: &WorldState, species: EntityId) -> Grams {
    plan.get(&species)
        .copied()
        .unwrap_or_else(|| ecology::biomass_of(state, species))
}

/// 领地宣称的 payload：先是宣称的派系，然后是宣称的区域。
/// 天气事件的 payload：天气 code 与它发生的绝对日。
fn weather_payload(code: u8, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(9);
    payload.push(code);
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

fn claim_payload(faction: EntityId, region: EntityId) -> Vec<u8> {
    let mut payload = Vec::with_capacity(32);
    payload.extend_from_slice(&faction.raw().to_le_bytes());
    payload.extend_from_slice(&region.raw().to_le_bytes());
    payload
}
