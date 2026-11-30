//! 自然·生命通路：捕食、出生、杂交、灾害、瘟疫与迁徙。
//!
//! 这里是自然层花费与搬运生物量的地方。它运行于
//! [`Stage::ResolveDomains`]，节奏为十二个 tick，因为一次生态交互是
//! 季节尺度的事实，而非 tick 尺度的事实。
//!
//! 这条通路围绕一个记账恒等式构建，集成测试会对照一个真实推进的
//! 世界检查它：
//!
//! ```text
//! standing biomass after  == standing biomass before
//!                            - biomass eaten by the same tier
//!                            + biomass taken from the tier below
//!                            - biomass handed to children
//!                            + biomass children received
//! ```
//!
//! 具体地，每次通路中：
//!
//! * **捕食与食草**（CAP-033）——消费者只从恰好低一层的物种取食，
//!   且仅在两者共享栖息地时。栖息地闸是可证伪的部分：
//!   猎物生活在另一个区域的捕食者什么也取不到。
//! * **出生**（CAP-032）——高于出生阈值的物种会分裂；子代的生物量
//!   在同一通路中从亲代扣除，因此出生绝不可能创造生物量。
//! * **杂交**（CAP-035）——两个共享栖息地的相容物种可能产生一个杂交种，
//!   其生物量从 *双方* 亲代中取出。
//! * **灾害**（CAP-034）——运行中的灾害或瘟疫在其恢复日到来时恰好闭合
//!   一次。幂等性来自查询事件日志判断灾害是否在运行，而不是来自一个
//!   可能被第二次通路推进两次的计数器。
//! * **迁徙**（CAP-035）——处于食物压力下的 beings 迁往 *相邻* 区域，
//!   该迁移被记录为携带两个端点的一个 `nature.population.migration` 事件，
//!   因此迁移的记录就是迁移本身。
//!
//! 个体刻意不在此写入：[`crate::nature::individuals::observe`] 是
//! 对生物量的纯投影，因此个体视图无法覆盖它所派生的种群
//! （CAP-032 的“个体永不回写记录中的种群”）。
//!
//! 灾难造成的种群 *损失* 也不在此应用。杀死 beings 意味着
//! 写入 [`crate::change::Mutation::SetBeingAlive`]；needs / aging / war / exploration
//! 四个系统都发这条变更，本系统为了不改写既定的死亡口径而选择不写。
//! 生命通路改为记录该灾害，这一偏差被写入该 job 的
//! `verification.md`.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::nature::{
    EVENT_KIND_BIRTH, EVENT_KIND_DISASTER_RECOVERED, EVENT_KIND_HERBIVORY, EVENT_KIND_HYBRID,
    EVENT_KIND_MIGRATION, EVENT_KIND_PLAGUE_RECOVERED, EVENT_KIND_PLAGUE_START,
    EVENT_KIND_PREDATION, ecology, environment, geography, hazard, predation, race,
};
use crate::state::{Cohorts, WorldState};
use crate::system::{System, SystemContext};

/// 自然生命通路的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(19);

/// 该通路每十二个 tick 运行一次。
pub const RUN_EVERY_TICKS: u32 = 12;

/// 自然生命通路的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 自然生命通路的静态描述。
///
/// 它读取时钟、地理、现存生物量以及可能迁徙的 beings，
/// 并写入相同的聚合加上它所记录的事件。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Meta,
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[
        StateLens::Physical,
        StateLens::Ecology,
        StateLens::Society,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 裁决自然层的生命交互。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NatureLifeSystem;

impl NatureLifeSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NatureLifeSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        if !crate::nature::layer_active(cx.state) {
            return Ok(());
        }
        let Some(day) = crate::nature::day_index(&cx.state.meta.clock, cx.tick) else {
            return Err(SystemError::Failed {
                system: SYSTEM_ID,
                detail: "the world clock has a zero day length".to_string(),
            });
        };
        let hour = crate::nature::hour_of_tick(&cx.state.meta.clock, cx.tick);
        let night = !(6..20).contains(&hour);

        // R49：老化与演替都按「每日」速度定义，而本通路每十二个 tick 跑一次（默认日长的半天），
        // 所以两者都按「通路时长 / 日长」折算。日长为零的时钟在 `day_index` 已经报错。
        let day_share_bp = {
            let day_length = (cx.state.meta.clock.day_length_ticks as i64).max(1);
            let per_pass = i64::from(RUN_EVERY_TICKS).min(day_length);
            i32::try_from(per_pass.saturating_mul(10_000) / day_length).unwrap_or(10_000)
        };

        let roster: Vec<EntityId> = cx
            .state
            .ecology
            .species
            .iter()
            .map(|record| record.id)
            .collect();
        // 名册上限是本批的性能守卫：物种记录只增不删，所以上限用完就不再发放新物种。
        // 不能只看 `roster.len()` 而忽略本次通路已经计划的出生，否则 127 个物种时
        // 仍可能一次通路写出两个新物种，越过上限。
        let species_slots =
            MAX_SPECIES_IN_WORLD.saturating_sub(u64::try_from(roster.len()).unwrap_or(u64::MAX));
        let birth_budget = MAX_BIRTHS_PER_PASS.min(species_slots);

        // 账本是所有生物量变化被规划的地方；直到最后才写入任何东西。
        let mut ledger: BTreeMap<EntityId, Grams> = roster
            .iter()
            .map(|species| (*species, ecology::biomass_of(cx.state, *species)))
            .collect();
        let start: BTreeMap<EntityId, Grams> = ledger.clone();
        let mut added: Grams = Grams::new(0);
        let mut species_planned: u64 = 0;

        // R49：三龄级账本与生物量账本平行推进。滞后于总量的细分在这里先按比例对齐到
        // 权威总量，使「细分之和 == 总量」在每次通路开始时都为真；通路中间无论谁改了
        // 总量，都会同时改这份细分，所以二者不会越走越远。
        let mut cohorts: BTreeMap<EntityId, Cohorts> = roster
            .iter()
            .map(|species| {
                let total = ledger.get(species).copied().unwrap_or(Grams::ZERO);
                (
                    *species,
                    ecology::cohorts_of(cx.state, *species).rescaled(total),
                )
            })
            .collect();
        // 老体自然死亡的克数：新的质量出口，必须并进守恒断言。
        let mut elder_deaths: Grams = Grams::ZERO;

        // --- CAP-033：消费者只从自家栖息地内低一层的物种取食。 ---
        for predator in &roster {
            let Some(predator_trophic) = ecology::trophic_of(cx.state, *predator) else {
                continue;
            };
            if predator_trophic == ecology::TROPHIC_PRODUCER {
                continue;
            }
            let prey_tier = predator_trophic.saturating_sub(1);
            for prey in ecology::species_of_trophic(cx.state, prey_tier) {
                // 栖息地闸：地理上的邻居，而不是名册上的邻居。
                if !ecology::shares_habitat(cx.state, *predator, prey) {
                    continue;
                }
                let prey_biomass = ledger.get(&prey).copied().unwrap_or(Grams::ZERO);
                let predator_biomass = ledger.get(predator).copied().unwrap_or(Grams::ZERO);
                if prey_biomass <= Grams::ZERO || predator_biomass <= Grams::ZERO {
                    continue;
                }
                let head = predation::herd_size(prey_biomass);
                let catch = predation::catch_bp(prey_biomass, predator_biomass, head, night, 0, 0);
                let amount = predation::hunt_amount(prey_biomass, predator_biomass, catch);
                if amount <= Grams::ZERO {
                    continue;
                }
                // R49：捕食优先吃幼体，单次最多取走幼体的 60%；幼体不够时依次向成体、
                // 老体要。实际取到的量可能小于狩猎量（细分跟不上总量时），按实际取到的记账。
                let prey_cohorts = cohorts
                    .get(&prey)
                    .copied()
                    .unwrap_or_else(|| Cohorts::all_adult(prey_biomass));
                let (prey_cohorts_after, taken) = ecology::take_from_cohorts(prey_cohorts, amount);
                if taken <= Grams::ZERO {
                    continue;
                }
                let (prey_after, predator_after) =
                    ecology::transfer(prey_biomass, predator_biomass, taken);
                let _ = ledger.insert(prey, prey_after);
                let _ = ledger.insert(*predator, predator_after);
                let _ = cohorts.insert(prey, prey_cohorts_after);
                // 捕食者吃到的量全部记进成体：这里不细分「谁吃得多」，只有繁殖与老化读龄级。
                let predator_cohorts = cohorts
                    .get(predator)
                    .copied()
                    .unwrap_or_else(|| Cohorts::all_adult(predator_biomass));
                let _ = cohorts.insert(
                    *predator,
                    Cohorts {
                        juvenile: predator_cohorts.juvenile,
                        adult: Grams::new(predator_cohorts.adult.get().saturating_add(taken.get())),
                        elder: predator_cohorts.elder,
                    },
                );

                let kind = if prey_tier == ecology::TROPHIC_PRODUCER {
                    EVENT_KIND_HERBIVORY
                } else {
                    EVENT_KIND_PREDATION
                };
                let injury = predation::hunt_injury_bp(
                    true,
                    predation::prey_defense_bp(prey_biomass, predator_biomass),
                );
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(kind)?,
                        EventActor::System(SYSTEM_ID),
                        *predator,
                    )
                    .with_payload(Payload::new(predation::predation_payload(
                        prey, taken, injury, true,
                    ))),
                });
                // 每个捕食者每次通路只取一个猎物物种，使账本保持可读，并使开销
                // 受名册而非名册的平方限制。
                break;
            }
        }

        // --- CAP-032：出生，在同一通路中由亲代出资。 ---
        for parent in &roster {
            let parent_biomass = ledger.get(parent).copied().unwrap_or(Grams::ZERO);
            let Some(trophic) = ecology::trophic_of(cx.state, *parent) else {
                continue;
            };
            // R49：只有成体能繁殖。幼体再多也不生，老体不再生——这是「种群结构」改变的
            // 第一条可观测行为，也是稳态形状里幼体占约一成的原因。
            let parent_cohorts = cohorts
                .get(parent)
                .copied()
                .unwrap_or_else(|| Cohorts::all_adult(parent_biomass));
            if !ecology::can_reproduce_cohorts(parent_cohorts, trophic) {
                continue;
            }
            let (kept, child) = ecology::birth_split(parent_biomass);
            if child <= Grams::ZERO {
                continue;
            }
            if species_planned >= birth_budget {
                break;
            }
            let child_id = ecology::species_id_after(cx.state, species_planned);
            let parent_name = ecology::species_name(cx.state, *parent).unwrap_or("species");
            let name = ecology::offspring_name(
                parent_name,
                ecology::next_species_counter(cx.state).saturating_add(u128::from(species_planned)),
            );
            let _ = ledger.insert(*parent, kept);
            // 出资从三龄级里按顺序扣（幼体 → 成体 → 老体），再按比例对齐回 `kept`：
            // 亲代少了 `child` 克，细分之和必须同步少 `child` 克。
            let (parent_cohorts_after, _) = ecology::drain_from_cohorts(parent_cohorts, child);
            let _ = cohorts.insert(*parent, parent_cohorts_after.rescaled(kept));
            // 子代整份读作成体：出生只写一个总量，没有「婴儿生物量」这一说。
            let _ = cohorts.insert(child_id, Cohorts::all_adult(child));
            out.push(Mutation::AddSpecies {
                id: child_id,
                name,
                trophic_code: trophic,
                biomass: child,
            });
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    nature_kind(EVENT_KIND_BIRTH)?,
                    EventActor::System(SYSTEM_ID),
                    *parent,
                )
                .with_payload(Payload::new(ecology::birth_payload(*parent, child_id, day))),
            });
            added = Grams::new(added.get().saturating_add(child.get()));
            species_planned = species_planned.saturating_add(1);
            // 每次通路至多几例出生：生态是缓慢的一层；名册满时 birth_budget 为 0。
            if species_planned >= birth_budget {
                break;
            }
        }

        // --- CAP-035：杂交种从双方亲代取量。 ---
        let hybrid = if species_planned < birth_budget {
            hybrid_pair(cx, &roster)
        } else {
            None
        };
        if let Some((parent_a, parent_b)) = hybrid {
            let a_biomass = ledger.get(&parent_a).copied().unwrap_or(Grams::ZERO);
            let b_biomass = ledger.get(&parent_b).copied().unwrap_or(Grams::ZERO);
            let share_a = geography::scale_grams(a_biomass, HYBRID_SHARE_BP, FULL_SCALE);
            let share_b = geography::scale_grams(b_biomass, HYBRID_SHARE_BP, FULL_SCALE);
            let child_biomass = Grams::new(share_a.get().saturating_add(share_b.get()));
            if child_biomass > Grams::ZERO {
                let child_id = ecology::species_id_after(cx.state, species_planned);
                let name = race::hybrid_descendants(cx.state, parent_a, parent_b);
                let trophic = race::hybrid_trophic_code(parent_a, parent_b, cx.state);
                let a_kept = Grams::new(a_biomass.get().saturating_sub(share_a.get()));
                let b_kept = Grams::new(b_biomass.get().saturating_sub(share_b.get()));
                let _ = ledger.insert(parent_a, a_kept);
                let _ = ledger.insert(parent_b, b_kept);
                // R49：双方的出资同样要从各自的三龄级里扣掉，再对齐回扣完的总量。
                let a_cohorts = cohorts
                    .get(&parent_a)
                    .copied()
                    .unwrap_or_else(|| Cohorts::all_adult(a_biomass));
                let (a_cohorts_after, _) = ecology::drain_from_cohorts(a_cohorts, share_a);
                let _ = cohorts.insert(parent_a, a_cohorts_after.rescaled(a_kept));
                let b_cohorts = cohorts
                    .get(&parent_b)
                    .copied()
                    .unwrap_or_else(|| Cohorts::all_adult(b_biomass));
                let (b_cohorts_after, _) = ecology::drain_from_cohorts(b_cohorts, share_b);
                let _ = cohorts.insert(parent_b, b_cohorts_after.rescaled(b_kept));
                let _ = cohorts.insert(child_id, Cohorts::all_adult(child_biomass));
                out.push(Mutation::AddSpecies {
                    id: child_id,
                    name,
                    trophic_code: trophic,
                    biomass: child_biomass,
                });
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_HYBRID)?,
                        EventActor::System(SYSTEM_ID),
                        parent_a,
                    )
                    .with_payload(Payload::new(race::hybrid_payload(
                        parent_a, parent_b, child_id, day,
                    ))),
                });
                added = Grams::new(added.get().saturating_add(child_biomass.get()));
            }
        }

        // --- CAP-034：灾害恰好闭合一次。 ---
        for region in cx
            .state
            .physical
            .regions
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            if let Some(record) = hazard::active_disaster_in(cx.state, region) {
                if hazard::is_due_for_recovery(record, day) {
                    out.push(Mutation::AppendEvent {
                        draft: EventDraft::new(
                            nature_kind(EVENT_KIND_DISASTER_RECOVERED)?,
                            EventActor::System(SYSTEM_ID),
                            region,
                        )
                        .with_payload(Payload::new(
                            hazard::disaster_payload(
                                record.kind,
                                record.magnitude,
                                record.start_day,
                                record.end_day,
                            ),
                        )),
                    });
                }
                continue;
            }
            if hazard::plague_active(cx.state, region) {
                if hazard::plague_due_for_recovery(cx.state, region, day) {
                    out.push(Mutation::AppendEvent {
                        draft: EventDraft::new(
                            nature_kind(EVENT_KIND_PLAGUE_RECOVERED)?,
                            EventActor::System(SYSTEM_ID),
                            region,
                        )
                        .with_payload(Payload::new(
                            hazard::plague_payload(
                                day,
                                day.saturating_add(hazard::PLAGUE_DURATION_DAYS),
                            ),
                        )),
                    });
                }
                continue;
            }
            let inhabitants = region_inhabitants(cx.state, region);
            if inhabitants == 0 {
                continue;
            }
            let mut stream = cx.rng.stream(region, Purpose::Population);
            let roll =
                stream
                    .next_u32_below(FULL_SCALE_U32)
                    .map_err(|source| SystemError::Rng {
                        system: SYSTEM_ID,
                        source,
                    })?;
            let roll = i32::try_from(roll).unwrap_or(0);
            if let Some(_victims) = hazard::plague_trigger_bp(inhabitants, roll) {
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(
                        nature_kind(EVENT_KIND_PLAGUE_START)?,
                        EventActor::System(SYSTEM_ID),
                        region,
                    )
                    .with_payload(Payload::new(hazard::plague_payload(
                        day,
                        day.saturating_add(hazard::PLAGUE_DURATION_DAYS),
                    ))),
                });
            }
        }

        // --- CAP-035：食物压力下的迁徙，受相邻关系约束。 ---
        //
        // 近期日志每次通路只读取一次：下面的目的地测试会问它是否有
        // 某个区域刚把人倒给我们，而按区域各读一次会重复扫描该窗口。
        let recent_migrations = race::migration_records(cx.state);
        for region in cx
            .state
            .physical
            .regions
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            let capacity = cx
                .state
                .physical
                .regions
                .get(&region)
                .map_or(Grams::ZERO, |record| record.food_capacity);
            let stock = region_food_stock(cx.state, region);
            let movers = region_beings(cx.state, region);
            let pressure = race::migration_pressure_bp(stock, capacity, movers.len());
            if !race::should_migrate(pressure, &cx.state.rules) {
                continue;
            }
            let Some((target, seats)) = best_neighbour_with_room(
                cx.state,
                region,
                stock,
                movers.len(),
                &recent_migrations,
                day,
            ) else {
                continue; // no adjacent land with a free seat that is worth walking to: they stay
            };
            let count = race::migration_size(movers.len(), pressure, &cx.state.rules).min(seats);
            let moving: Vec<EntityId> = movers
                .iter()
                .take(usize::try_from(count).unwrap_or(usize::MAX))
                .copied()
                .collect();
            if moving.is_empty() {
                continue;
            }
            for being in &moving {
                out.push(Mutation::SetBeingLocation {
                    id: *being,
                    location: target,
                });
            }
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    nature_kind(EVENT_KIND_MIGRATION)?,
                    EventActor::System(SYSTEM_ID),
                    region,
                )
                .with_payload(Payload::new(race::migration_payload(
                    region,
                    cx.state
                        .physical
                        .locations
                        .get(&target)
                        .map_or(region, |record| record.region),
                    u32::try_from(moving.len()).unwrap_or(u32::MAX),
                    day,
                ))),
            });
        }

        // --- R49：演替成熟度。退化立刻压回，恢复按日爬升。 ---
        //
        // 成熟度是承载能力的慢变量，不是生物量：它不参与守恒断言，只乘在
        // `producer_capacity` 上。顶极群落（10,000）是缺省值，所以只推进有变化的区域。
        for region in cx
            .state
            .physical
            .regions
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            let health = environment::region_environment(cx.state, region);
            let output_bp = environment::output_modifier_bp(health.degradation);
            let current = ecology::succession_of(cx.state, region);
            let next = ecology::next_maturity(current, output_bp, day_share_bp);
            if next != current {
                out.push(Mutation::SetSuccession {
                    region,
                    maturity_bp: next,
                });
            }
        }

        // --- R49：老化。幼体 → 成体 → 老体；老体按日自然死亡，离开账本。 ---
        //
        // 老化排在所有「搬运」之后：捕食、出生、杂交改的是总量，这里改的是总量
        // 在三档里的分布，外加一个老体死亡的质量出口。
        for species in &roster {
            let total = ledger.get(species).copied().unwrap_or(Grams::ZERO);
            let before = cohorts
                .get(species)
                .copied()
                .unwrap_or_else(|| Cohorts::all_adult(total))
                .rescaled(total);
            if total <= Grams::ZERO {
                let _ = cohorts.insert(*species, Cohorts::all_adult(Grams::ZERO));
                continue;
            }
            let (after, died) = ecology::aging_step(before, day_share_bp);
            elder_deaths = Grams::new(elder_deaths.get().saturating_add(died.get()));
            let _ = ledger.insert(*species, Grams::new(total.get().saturating_sub(died.get())));
            let _ = cohorts.insert(*species, after);
        }

        // --- 冲刷账本。生物量按绝对值写入，每个物种一次。 ---
        for (species, after) in &ledger {
            let before = start.get(species).copied().unwrap_or(Grams::ZERO);
            if *after == before {
                continue;
            }
            if after.get() < 0 {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: format!("{species:?} would hold negative biomass"),
                });
            }
            out.push(Mutation::SetBiomass {
                species: *species,
                value: *after,
            });
        }
        // R49：三龄级细分按绝对值写回。只写与「读出来的旧值」不同的物种：没有登记过的
        // 物种缺省读作全成体，若通路没有改变它的形状，就不产生任何 mutation。
        // 这条写入不参与守恒断言——它是同一份生物量的另一种读法，不是新的质量。
        for (species, after) in &cohorts {
            let before = ecology::cohorts_of(cx.state, *species)
                .rescaled(start.get(species).copied().unwrap_or(Grams::ZERO));
            if *after == before {
                continue;
            }
            out.push(Mutation::SetCohorts {
                species: *species,
                juvenile: after.juvenile,
                adult: after.adult,
                elder: after.elder,
            });
        }
        // 出生与杂交在同一通路中由亲代出资，老体自然死亡是唯一新增的质量出口，因此
        // 账本减少的质量必须恰好等于新物种获得的质量加上老体死亡。这是保持 CAP-032
        // 守恒不变量诚实而不只是意图的运行时断言：若未来某次编辑
        // 凭空创造生物量，该通路会失败，而不是
        // 悄悄吹大世界。
        if added > Grams::ZERO || elder_deaths > Grams::ZERO {
            let before_total = start
                .values()
                .fold(0_i64, |acc, value| acc.saturating_add(value.get()));
            let after_total = ledger
                .values()
                .fold(0_i64, |acc, value| acc.saturating_add(value.get()));
            let expected = after_total
                .saturating_add(added.get())
                .saturating_add(elder_deaths.get());
            if before_total != expected {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: format!(
                        "births and hybrids added {added:?}, elders died {elder_deaths:?} but the ledger moved {before_total} -> {after_total} grams"
                    ),
                });
            }
        }
        Ok(())
    }
}

/// 单次通路最多可记录多少次出生（含杂交种）。
pub const MAX_BIRTHS_PER_PASS: u64 = 2;

/// 全世界最多保留多少个物种记录（运行期名册上限）。
///
/// 这是一个**操作守卫**，不是“真实世界有 128 个物种”的校准结论：默认世界有 14 个地点、
/// 生成期 18 个物种；128 约等于每地点 9 个物种，足够保留多个营养级。它把名册规模
/// 从 1,458 压回 128，但 R13 实测默认年的主要提速来自会话日裁剪；只加上限时 one-shot
/// 仍是 97.35 秒，不能把这个上限写成性能主因。
///
/// 上限是**生命周期**的：物种记录没有删除通道（灭绝只表现为生物量为 0），所以名额一旦
/// 用完就不会再发放。达到上限后，亲代不再分裂、也不写 `nature.species.born`；生物量原样
/// 留在亲代账上，因此总量仍然守恒。
pub const MAX_SPECIES_IN_WORLD: u64 = 128;

/// 杂交子代从每个亲代获得的生物量份额，单位为基点。
pub const HYBRID_SHARE_BP: i64 = 1_250;

/// [`Grams`] 刻度上的一百分之百，用于换算杂交份额。
const FULL_SCALE: i64 = 10_000;

/// 作为 `u32` 的一百分之百，用于有界 RNG 抽取。
const FULL_SCALE_U32: u32 = 10_000;

/// 可能产生杂交种的第一个相容物种对（若有）。
fn hybrid_pair(cx: &SystemContext<'_>, roster: &[EntityId]) -> Option<(EntityId, EntityId)> {
    for (index, first) in roster.iter().enumerate() {
        for second in roster.iter().skip(index + 1) {
            if !race::hybrid_possible(cx.state, *first, *second) {
                continue;
            }
            let mut stream = cx.rng.stream(*first, Purpose::Species);
            let roll = stream.next_u32_below(FULL_SCALE_U32).ok()?;
            if race::hybrid_roll_bp(i32::try_from(roll).unwrap_or(0)) {
                return Some((*first, *second));
            }
        }
    }
    None
}

/// 某区域按 `BTreeMap` 顺序的第一个地点。
/// 真正能接纳人口的相邻区域，以及能接纳多少。
///
/// 迁徙目的地过去是 *第一个有任何容量的邻居*，随后
/// 迁徙每个 tick 都把 [`race::migration_size`] 个 beings 移入它的第一个地点。
/// 这就是参考世界最终在一个山谷中站了 1,450 个 beings——而上限是 81——的原因：
/// 该选择既未被比较也未被限制。这里的规则与本文件其他
/// 地方已遵守的规则一致：按邻居最佳山谷 *每位居民* 提供的食物对邻居排序，
/// 并且只送出该山谷尚有空席位数量的 beings。平局归较小的区域 id，
/// 因此该选择是确定性的。
fn best_neighbour_with_room(
    state: &WorldState,
    region: EntityId,
    source_stock: Grams,
    source_beings: usize,
    recent_migrations: &[race::MigrationRecord],
    day: u64,
) -> Option<(EntityId, u32)> {
    let mut best: Option<(i128, EntityId, EntityId, u32)> = None;
    for candidate in geography::neighbours(state, region) {
        let Some(record) = state.physical.regions.get(&candidate) else {
            continue;
        };
        if record.food_capacity <= Grams::ZERO {
            continue;
        }
        // 一次迁移必须换来些什么。没有这项测试，该通路会让人们
        // 在两个同样贫瘠的区域之间来回走：一个受到压力，送走一队人，
        // 邻居于是也感受到压力，又把同一队人送回。规则与其滞后性见
        // `race::worth_migrating`。
        if !race::worth_migrating(
            source_stock,
            source_beings,
            region_food_stock(state, candidate),
            region_inhabitants(state, candidate),
            &state.rules,
        ) {
            continue;
        }
        // 不要把一队人沿着刚来的路送回去：见 `race::MIGRATION_RETURN_COOLDOWN_DAYS`。
        if race::moved_into_recently(recent_migrations, candidate, region, day, &state.rules) {
            continue;
        }
        for (location_id, location) in &state.physical.locations {
            if location.region != candidate || location.food_stock <= Grams::ZERO {
                continue;
            }
            let residents = crate::society::population_at(state, *location_id);
            let ceiling = crate::systems::population_system::capacity_for(location.food_capacity);
            let seats = ceiling.saturating_sub(residents);
            if seats == 0 {
                continue;
            }
            // 迁移 *之后* 的每位居民食物量，用交叉相乘保持整数。
            let offer = i128::from(location.food_stock.get()) * 1_000
                / (i128::from(residents) + i128::from(seats) + 1);
            let better = match best {
                None => true,
                Some((best_offer, best_region, _, _)) => {
                    offer > best_offer || (offer == best_offer && candidate < best_region)
                }
            };
            if better {
                best = Some((offer, candidate, *location_id, seats));
            }
        }
    }
    best.map(|(_, _, location, seats)| (location, seats))
}

/// 所在地点属于 `region` 的活着的 beings。
fn region_beings(state: &WorldState, region: EntityId) -> Vec<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .filter(|being| {
            state
                .physical
                .locations
                .get(&being.location)
                .is_some_and(|location| location.region == region)
        })
        .map(|being| being.id)
        .collect()
}

/// 一个区域容纳多少活着的 beings。
fn region_inhabitants(state: &WorldState, region: EntityId) -> usize {
    region_beings(state, region).len()
}

/// 某区域各地点食物储备的总和。
fn region_food_stock(state: &WorldState, region: EntityId) -> Grams {
    Grams::new(
        state
            .physical
            .locations
            .values()
            .filter(|location| location.region == region)
            .fold(0i64, |sum, location| {
                sum.saturating_add(location.food_stock.get())
            }),
    )
}

/// 构建一个自然事件类型，遇到缺陷时报告而不是 panic。
fn nature_kind(name: &str) -> Result<KindId, SystemError> {
    KindId::new(name).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}
