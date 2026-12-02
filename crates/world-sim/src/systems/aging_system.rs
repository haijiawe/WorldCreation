//! `aging`（id 46）：年龄、寿数与年龄别死亡，一天长一天，到寿数自然死亡（JOB-0101 / R12 / R15 / R29）。
//!
//! # 一个 tick 里做什么
//!
//! 0. **收口 SEIR 病死**：读前一日或更早的 `seir.died`，对仍活着的 subject 写
//!    `being.died` + `being.death_cause=Disease(6)`，翻 `alive=false`；
//! 1. **孕产妇死亡**（R29）：扫描出生日为昨天的 `BirthRecord`，对仍活着的母亲按 MMR
//!    抽一次，命中写 `being.died` + `DeathCause::Maternal(8)`；
//! 2. **婴儿死亡**（R29）：对 `age_days < 365` 的活人每日按 NMR 折日风险抽一次，命中写
//!    `being.died` + `DeathCause::Infant(9)`；
//! 3. **登记**：谁的表里没有年龄，就按世界种子抽一条命（生成期的人由此得到零到八十五岁的
//!    起始年龄）；
//! 4. **年龄别随机死亡**：已登记且满 1 岁的人每天按
//!    [`crate::aging::AGE_DEATH_RATE_PER_MILLION_PER_YEAR`] 中该年龄段的年率抽一次
//!    “无名死亡”；0 岁留给 R29 的婴儿通道，避免双重计算；
//! 5. **变老**：还活着的人年龄加一天；
//! 6. **寿终**：年龄到了 98 岁生理硬上限的人，翻 alive = false 并发一条 being.died，
//!    负载与 [crate::systems::needs_system] 饿死时写的完全一样（8 字节 tick + 4 字节
//!    饥饿度），所以下游（编年史、丧亲、法律、体育）不需要知道这个人是怎么死的。
//!
//! R73 起默认构造走现实年龄别表；`with_fate_lifespan` 才回到 R18 的四柱命理寿元，
//! `with_mortality_rate_per_mille` 的固定率与 `with_maternal_and_infant_chance`
//! 的高概率只留给测试与诊断，不把全国 8‰ 或百万分级风险直接套到每个年龄的人身上。
//!
//! # 它为什么不改别的表
//!
//! 年龄只写 [crate::state::Society::lives]，死人只翻 [crate::state::Being::alive]。
//! SEIR 的 `seir.died` 不直接翻 alive；本系统在下一个日界把这条事实收口为疾病死亡，
//! 这样“事实链”和“死亡写者”仍是两件事。
//! 「孩子不上工」「超过育龄不生育」两条判断是**读者**的事：
//! [crate::systems::occupation_system] 用 [crate::aging::can_work]，
//! [crate::systems::population_system] 用 [crate::aging::fertile_at]。一个系统只写一张表，
//! 冲突图才小，改规则也只需要改一处。
//!
//! # 确定性与成本
//!
//! 抽签用 [world_rng] 的 BeingTraits 流，作用域固定在 Tick::ZERO，所以同一个人在任何时刻
//! 被第一次看到都得到同一条命。年龄别死亡用本系统、本 tick、本人为键的 Population 流，
//! 因此可重放。每个人每天最多写一条变异与一条事件，成本与人数成线性。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Money, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor, Tick,
};
use world_rng::Purpose;

use crate::aging;
use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::death::{DeathCause, append_death_cause};
use crate::error::SystemError;
use crate::health;
use crate::seir::{Transition, TransitionKind};
use crate::stage::anchor::AnchorLedger;
use crate::state::WorldState;
use crate::system::{RngScope, System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_DIED;

/// 年龄系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(46);

/// 一天等于二十四 tick，与地块系统同一个时钟。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 每千人每年的参照粗死亡数（‰/年）。
///
/// 现实参照：瑞士 2024 年死亡 **71,800**、常住人口 **9,048,900**，粗死亡率
/// `71,800 / 9,048,900 × 1000 = 7.93‰`，取整为 **8‰**。这是**全国年龄结构**的合计，
/// 不是每个人的年率；默认系统用 [`crate::aging::AGE_DEATH_RATE_PER_MILLION_PER_YEAR`]
/// 的分年龄表，`DEATHS_PER_MILLE_PER_YEAR` 只保留作参照与测试固定率。
pub const DEATHS_PER_MILLE_PER_YEAR: u32 = 8;

/// 把“每千人每年”的粗死亡率折成“这个人今天死”的百万分概率。
///
/// 分母是该 being 自身，不是地点人口；`days_per_year` 为 0 时按 365 兜底。
#[must_use]
pub fn mortality_chance_per_million(deaths_per_mille_per_year: u32, days_per_year: u32) -> u32 {
    let days = u64::from(if days_per_year == 0 {
        365
    } else {
        days_per_year
    });
    let raw = u64::from(deaths_per_mille_per_year).saturating_mul(1_000_000)
        / (1_000_u64.saturating_mul(days));
    u32::try_from(raw.min(1_000_000)).unwrap_or(1_000_000)
}

/// 有开放命运锚点的人，粗死亡概率为零；没有锚点的人原样返回。
///
/// 命运只挡“无名随机死”，不挡寿终、饥饿、战争、探险与疾病。这样锚点不会
/// 变成复活币，也不会让一个人因为故事没写完就永远不死。
#[must_use]
pub fn mortality_chance_with_fate(base: u32, has_open_anchor: bool) -> u32 {
    if has_open_anchor { 0 } else { base }
}

/// 节奏：一天一次。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 讣告负载的长度：tick(8) + 饥饿度(4)，与饿死那条逐字节相同。
pub const DEATH_PAYLOAD_LEN: usize = 12;

/// 年龄系统的静态描述。
///
/// 读人（谁活着、谁在哪）、钱包（遗产有多少）与命运锚点（谁有开放故事线，
/// 因而跳过粗死亡），写社会层（年龄表与生死）、经济层（遗产转账）、政体层
/// （无继承人时归国库）与叙事层（`being.died`）。
///
/// 这三张表是 JOB-0111 加的：在此之前一个人寿终，他的钱包就跟着人一起沉在那儿再也花不出去，
/// 等于把货币烧掉。现在分给同地点的活人，没有人继承才进国库。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[StateLens::Society, StateLens::Economy, StateLens::Narrative],
    &[
        StateLens::Society,
        StateLens::Economy,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 给每个人分配年龄，按现实年龄别表、命理寿元或显式固定率带走自然死亡，并在各自寿数到了的时候把人带走。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgingSystem {
    /// 测试显式指定的全年龄固定率；`None` 表示年龄别表或命理寿元。
    fixed_mortality_per_mille_per_year: Option<u32>,
    /// 是否使用 R18 的命理寿元；`false` 是 R73 起的默认现实年龄别表。
    fate_lifespan: bool,
    /// 测试/诊断用的孕产妇与婴儿单次概率（百万分）；`None` 表示用 R29 默认。
    diagnostic_maternal_infant_chance: Option<(u32, u32)>,
}

impl AgingSystem {
    /// 创建使用 UN WPP 2024 瑞士年龄别表的系统（R73 起默认注册表用这个）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            fixed_mortality_per_mille_per_year: None,
            fate_lifespan: false,
            diagnostic_maternal_infant_chance: None,
        }
    }

    /// 用 R18 的四柱命理寿元创建系统。
    ///
    /// 这是显式变化轴/诊断模式：默认 `new()` 不再走命理寿元，`Fate` 也不会在默认世界出现。
    #[must_use]
    pub const fn with_fate_lifespan() -> Self {
        Self {
            fixed_mortality_per_mille_per_year: None,
            fate_lifespan: true,
            diagnostic_maternal_infant_chance: None,
        }
    }

    /// 用一个显式全年龄固定率创建系统。
    ///
    /// 只给测试与诊断用：默认注册表永远用 [`Self::new`]，不会把全年龄 8‰ 套回现实世界。
    #[must_use]
    pub const fn with_mortality_rate_per_mille(mortality_per_mille_per_year: u32) -> Self {
        Self {
            fixed_mortality_per_mille_per_year: Some(mortality_per_mille_per_year),
            fate_lifespan: false,
            diagnostic_maternal_infant_chance: None,
        }
    }

    /// 显式指定孕产妇与婴儿死亡的单次概率（百万分），只给测试与诊断。
    ///
    /// 默认路径始终走 [`crate::health`] 的 MMR/NMR；这个构造器让夹具不必等小概率命中。
    #[must_use]
    pub const fn with_maternal_and_infant_chance(
        maternal_per_million: u32,
        infant_per_million: u32,
    ) -> Self {
        Self {
            fixed_mortality_per_mille_per_year: None,
            fate_lifespan: false,
            diagnostic_maternal_infant_chance: Some((maternal_per_million, infant_per_million)),
        }
    }

    /// 这个系统使用的固定率；年龄别/命理模式下返回参照粗死亡率 [`DEATHS_PER_MILLE_PER_YEAR`]。
    #[must_use]
    pub const fn mortality_rate_per_mille_per_year(&self) -> u32 {
        match self.fixed_mortality_per_mille_per_year {
            Some(rate) => rate,
            None => DEATHS_PER_MILLE_PER_YEAR,
        }
    }

    /// 是否使用 R18 的命理寿元（默认 `false`，只有 [`Self::with_fate_lifespan`] 为 `true`）。
    #[must_use]
    pub const fn uses_fate_lifespan(&self) -> bool {
        self.fate_lifespan
    }

    /// 是否使用年龄别表：没有固定率、也不是命理模式时成立。
    #[must_use]
    pub const fn uses_age_specific_mortality(&self) -> bool {
        self.fixed_mortality_per_mille_per_year.is_none() && !self.fate_lifespan
    }
}

impl Default for AgingSystem {
    fn default() -> Self {
        Self::new()
    }
}

fn fate_system_error(source: fate_engine::FateError) -> SystemError {
    SystemError::Failed {
        system: SYSTEM_ID,
        detail: source.to_string(),
    }
}

fn record_death(
    out: &mut ChangeSet,
    cx: &SystemContext<'_>,
    id: EntityId,
    hunger: i32,
    cause: DeathCause,
    deaths: &mut Vec<EntityId>,
) -> Result<(), SystemError> {
    out.push(Mutation::SetBeingAlive { id, value: false });
    let kind = KindId::new(EVENT_KIND_BEING_DIED).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })?;
    let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
    payload.extend_from_slice(&cx.tick.get().to_le_bytes());
    payload.extend_from_slice(&hunger.to_le_bytes());
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), id)
            .with_payload(Payload::new(payload)),
    });
    append_death_cause(out, SYSTEM_ID, id, cause)?;
    deaths.push(id);
    Ok(())
}

/// 把已经写入历史、但还没有翻 `Being.alive` 的 `seir.died` 收口为真正的死亡。
///
/// R7a 的 SEIR 是 facts-only 系统：它写 `seir.died`，但不写 `Society`。本函数由
/// [`AgingSystem`]（既有死亡写者）运行，在下一个日界读取前一日或更早的
/// `seir.died`，对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died` 与
/// `being.death_cause=Disease(6)`。SEIR 本身仍然不碰 `alive`，这个边界不改。
///
/// 只读 `folded_events()`：归档里的旧 `seir.died` 也能被看到。坏事件或已死者跳过，
/// 不凭一条坏事实造死亡；同一 subject 在同一次运行里只收口一次。
fn reconcile_seir_deaths(
    cx: &SystemContext<'_>,
    deaths: &mut Vec<EntityId>,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for event in cx.state.narrative.folded_events() {
        // 只收口已经提交到更早 tick 的事实；当前 tick 的 seir.died 由 SEIR 在本系统之后
        // 写入，下一日界才是它的收口时机。
        if event.tick() >= cx.tick {
            continue;
        }
        let Some(transition) = Transition::from_event(event) else {
            continue;
        };
        if transition.kind != TransitionKind::Died || deaths.contains(&transition.to) {
            continue;
        }
        let Some(being) = cx.state.society.beings.get(&transition.to) else {
            continue;
        };
        if !being.alive {
            continue;
        }
        record_death(
            out,
            cx,
            transition.to,
            being.hunger.get(),
            DeathCause::Disease,
            deaths,
        )?;
    }
    Ok(())
}

/// 孕产妇死亡：昨天生过孩子、今天仍活着的母亲，各抽一次 MMR。
///
/// 一眼看过去像“产后一天内死亡”，不是完整的孕产期窗口；R29 只做这一条最小通道，
/// 不建孕检、产房或产后 42 天随访。`diagnostic_override` 只给测试与诊断。
fn maternal_deaths(
    cx: &SystemContext<'_>,
    current_day: u32,
    diagnostic_override: Option<u32>,
    deaths: &mut Vec<EntityId>,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let day = i64::from(current_day);
    let yesterday = day.saturating_sub(1);
    let mothers: BTreeSet<EntityId> = cx
        .state
        .society
        .births
        .values()
        .filter(|record| record.birth_day == yesterday)
        .filter_map(|record| record.mother)
        .collect();
    for mother in mothers {
        if deaths.contains(&mother) {
            continue;
        }
        let Some(being) = cx.state.society.beings.get(&mother) else {
            continue;
        };
        if !being.alive {
            continue;
        }
        let chance = diagnostic_override.unwrap_or_else(|| {
            health::maternal_death_chance_per_million(person_age_years(
                cx.state,
                mother,
                current_day,
            ))
        });
        if chance == 0 {
            continue;
        }
        let roll = population_roll(cx, mother)?;
        if roll < chance {
            record_death(
                out,
                cx,
                mother,
                being.hunger.get(),
                DeathCause::Maternal,
                deaths,
            )?;
        }
    }
    Ok(())
}

/// 婴儿死亡：一岁内每个日界抽一次，年风险 2.4‰ 折成日风险。
fn infant_deaths(
    cx: &SystemContext<'_>,
    current_day: u32,
    diagnostic_override: Option<u32>,
    deaths: &mut Vec<EntityId>,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let days_per_year = cx.state.rules.days_per_year.max(1);
    let default_chance =
        health::infant_death_chance_per_million(health::INFANT_MORTALITY_PER_10_000, days_per_year);
    for being in cx.state.society.beings.values() {
        if !being.alive || deaths.contains(&being.id) {
            continue;
        }
        let Some(age_days) = person_age_days(cx.state, being.id, current_day) else {
            continue;
        };
        if age_days >= days_per_year {
            continue;
        }
        let chance = diagnostic_override.unwrap_or(default_chance);
        if chance == 0 {
            continue;
        }
        let roll = population_roll(cx, being.id)?;
        if roll < chance {
            record_death(
                out,
                cx,
                being.id,
                being.hunger.get(),
                DeathCause::Infant,
                deaths,
            )?;
        }
    }
    Ok(())
}

/// 一次 `0..1_000_000` 的人口抽签。
fn population_roll(cx: &SystemContext<'_>, being: EntityId) -> Result<u32, SystemError> {
    cx.rng
        .stream(being, Purpose::Population)
        .next_u32_below(1_000_000)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// 整岁：出生台账优先，其次既有 `Life`；都没有就是未知。
fn person_age_years(state: &WorldState, being: EntityId, current_day: u32) -> Option<u32> {
    let days_per_year = state.rules.days_per_year.max(1);
    person_age_days(state, being, current_day)
        .map(|days| days / days_per_year)
        .or_else(|| crate::family::age_years(state, being))
}

/// 年龄天数：出生台账优先，其次既有 `Life` 的 `age_days`。
fn person_age_days(state: &WorldState, being: EntityId, current_day: u32) -> Option<u32> {
    if let Some(record) = state.society.births.get(&being) {
        let age = i64::from(current_day)
            .saturating_sub(record.birth_day)
            .max(0);
        return Some(u32::try_from(age).unwrap_or(u32::MAX));
    }
    state.society.lives.get(&being).map(|life| life.age_days)
}

impl System for AgingSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 抽签作用域钉在零时刻：起始年龄不该随「第一次被看见」是哪一天而变。
        let inception = RngScope::new(cx.state.meta.world_seed, SYSTEM_ID, Tick::ZERO);
        // 命运账本每天折叠一次：开放锚点只影响固定率诊断路径；命理路径把已兑现锚点
        // 作为寿元事件，不用“开放故事线”当免死金牌。
        let anchors = AnchorLedger::fold(cx.state, cx.tick);
        let fate_mode = self.uses_fate_lifespan();
        let age_specific = self.uses_age_specific_mortality();
        let days_per_year = cx.state.rules.days_per_year.max(1);

        // 这一 tick 走掉的人。分两趟做：先定生死，再分遗产——分遗产时只能给「这一 tick 之后
        // 还活着」的人，否则同一天走的两个人会互相继承，钱在两个死人之间来回。
        let mut deaths: Vec<EntityId> = Vec::new();

        // R23：先收口前一日或更早的 SEIR 病死，再走年龄/寿终。SEIR 仍只写事实。
        reconcile_seir_deaths(cx, &mut deaths, out)?;

        // R29：孕产妇与婴儿死亡。它们和命理寿元独立：命理只挡“无名自然死”，
        // 不挡产后一日内的母亲或一岁内的婴儿。
        let current_day = crate::culture::day_of(cx.state, cx.tick);
        maternal_deaths(
            cx,
            current_day,
            self.diagnostic_maternal_infant_chance
                .map(|chances| chances.0),
            &mut deaths,
            out,
        )?;
        infant_deaths(
            cx,
            current_day,
            self.diagnostic_maternal_infant_chance
                .map(|chances| chances.1),
            &mut deaths,
            out,
        )?;

        for being in cx.state.society.beings.values() {
            if !being.alive || deaths.contains(&being.id) {
                continue;
            }
            let seen = cx.state.society.lives.get(&being.id).copied();
            let before = match seen {
                Some(life) => life,
                None => {
                    // 第一次见到这个人。R19：有出生台账就从台账算年龄（新生儿 0 岁），
                    // 只有没有出生台账的旧路径才按种子抽起始年龄。
                    let mut fresh = if let Some(record) = cx.state.society.births.get(&being.id) {
                        let current_day = i64::from(crate::culture::day_of(cx.state, cx.tick));
                        let age_days = current_day.saturating_sub(record.birth_day).max(0);
                        let age_days = u32::try_from(age_days).unwrap_or(u32::MAX);
                        crate::aging::Life::new(
                            age_days,
                            crate::aging::Life::default().lifespan_days,
                        )
                    } else {
                        aging::initial_life(inception, being.id, &cx.state.rules)
                    };
                    if fate_mode {
                        fresh.lifespan_days = crate::fate_lifespan::fate_lifespan_days(
                            cx.state, being.id, fresh, &anchors, cx.tick,
                        )
                        .map_err(fate_system_error)?;
                    }
                    out.push(Mutation::SetBeingLife {
                        id: being.id,
                        age_days: fresh.age_days,
                        lifespan_days: fresh.lifespan_days,
                    });
                    fresh
                }
            };

            // 年龄别默认路径：只对已登记且满 1 岁的人抽；0 岁留给婴儿通道。
            // 固定率诊断路径保留原来的“开放命运锚点免抽”语义；命理路径不抽这一刀，
            // 自然死亡只由寿元到点产生。
            if seen.is_some() && !fate_mode {
                let chance = if age_specific {
                    let age = before.age_days / days_per_year;
                    if age > 0 {
                        crate::aging::daily_death_chance_per_billion(
                            age,
                            cx.state.rules.days_per_year,
                        )
                    } else {
                        0
                    }
                } else {
                    let base = mortality_chance_per_million(
                        self.fixed_mortality_per_mille_per_year.unwrap_or(0),
                        cx.state.rules.days_per_year,
                    );
                    mortality_chance_with_fate(base, anchors.open_for(being.id).is_some())
                        .saturating_mul(1_000)
                };
                if chance > 0 {
                    let roll = cx
                        .rng
                        .stream(being.id, Purpose::Population)
                        .next_u32_below(1_000_000_000)
                        .map_err(|source| SystemError::Rng {
                            system: SYSTEM_ID,
                            source,
                        })?;
                    if roll < chance {
                        record_death(
                            out,
                            cx,
                            being.id,
                            being.hunger.get(),
                            DeathCause::Natural,
                            &mut deaths,
                        )?;
                        continue;
                    }
                }
            }

            let after = before.aged();
            // 登记过的老居民每天加一天；刚登记的这一天不再加，免得一天长两岁。
            if seen.is_some() {
                let mut next = after;
                if fate_mode && next.age_days % days_per_year == 0 {
                    next.lifespan_days = crate::fate_lifespan::fate_lifespan_days(
                        cx.state, being.id, next, &anchors, cx.tick,
                    )
                    .map_err(fate_system_error)?;
                }
                out.push(Mutation::SetBeingLife {
                    id: being.id,
                    age_days: next.age_days,
                    lifespan_days: next.lifespan_days,
                });
                if !next.is_spent() {
                    continue;
                }
                let cause = if fate_mode {
                    DeathCause::Fate
                } else {
                    DeathCause::OldAge
                };
                record_death(out, cx, being.id, being.hunger.get(), cause, &mut deaths)?;
            }
        }

        // 配偶死亡时结束婚姻。放在死亡判定之后、遗产之前：遗产仍能读到这段婚姻，
        // 下一日界 FamilySystem 再补监护。同一段婚姻只结束一次。
        let mut ended_marriages = std::collections::BTreeSet::new();
        for dead in &deaths {
            if let Some(marriage) = crate::family::active_marriage(cx.state, *dead) {
                ended_marriages.insert(marriage.id);
            }
        }
        for id in ended_marriages {
            out.push(Mutation::EndMarriage { id });
        }

        // 遗产：一人一份，余数给第一个继承人。同一个继承人可能同时继承好几个人，所以先在
        // 这里累加，末尾统一写一次——一 tick 一个人只许写一次钱包。
        //
        // 要结的不只是今天走的人：饿死（needs_system 翻的 alive）也留着一只钱包。所以这里
        // 把「今天走的」和「早就死了但钱包还没结」的两类人一起算进来，否则饿死的人的钱会
        // 永远沉在户头上，总量守恒就只是账面好看。同一个人只会被结一次——结完钱包是零，
        // 下一轮不再入选。
        let mut credits: BTreeMap<EntityId, Money> = BTreeMap::new();
        let mut treasury_gain = Money::ZERO;
        let mut settling: Vec<EntityId> = Vec::new();
        for being in cx.state.society.beings.values() {
            let dead = deaths.contains(&being.id) || !being.alive;
            if !dead {
                continue;
            }
            let purse = cx
                .state
                .economy
                .purses
                .get(&being.id)
                .copied()
                .unwrap_or(Money::ZERO);
            if purse.get() > 0 {
                settling.push(being.id);
            }
        }
        for dead in &settling {
            let purse = cx
                .state
                .economy
                .purses
                .get(dead)
                .copied()
                .unwrap_or(Money::ZERO);
            // 死者钱包清零：钱要么已经分给活着的人，要么进了国库，不能留在一个再也花不出去
            // 的户头上——那样「货币总量」会虚高，读数也就不再可信。
            out.push(Mutation::SetBeingPurse {
                id: *dead,
                value: Money::ZERO,
            });
            let heirs = crate::family::heirs(cx.state, *dead, &deaths);
            if heirs.is_empty() {
                // 一个活着的人都没有：这份钱归国库，仍然没有离开世界。
                treasury_gain = Money::new(treasury_gain.get().saturating_add(purse.get()));
                continue;
            }
            // 遗产税（R47）：先从遗产里抽一份进国库，余额再按继承人分。
            // 默认税率为零，所以这段在默认世界里不改变任何一枚钱。
            let tax_bp = i64::from(cx.state.rules.civil.inheritance_tax_bp.get());
            let tax = if tax_bp > 0 {
                Money::new(purse.get().max(0).saturating_mul(tax_bp) / 10_000)
            } else {
                Money::ZERO
            };
            treasury_gain = Money::new(treasury_gain.get().saturating_add(tax.get()));
            let taxable = Money::new(purse.get().saturating_sub(tax.get()));
            let shares = crate::inheritance::heir_shares(taxable, heirs.len());
            for (heir, share) in heirs.iter().zip(shares) {
                // 未成年继承人的份额交给同户监护人；监护人同 tick 也死则不转交。
                let recipient = if crate::family::is_minor(cx.state, *heir) {
                    crate::family::guardian_of(cx.state, *heir)
                        .filter(|guardian| !deaths.contains(guardian))
                        .unwrap_or(*heir)
                } else {
                    *heir
                };
                let before = credits.get(&recipient).copied().unwrap_or(Money::ZERO);
                credits.insert(
                    recipient,
                    Money::new(before.get().saturating_add(share.get())),
                );
            }
        }
        for (heir, credit) in credits {
            let purse = cx
                .state
                .economy
                .purses
                .get(&heir)
                .copied()
                .unwrap_or(Money::ZERO);
            out.push(Mutation::SetBeingPurse {
                id: heir,
                value: Money::new(purse.get().saturating_add(credit.get())),
            });
        }
        if treasury_gain.get() > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: treasury_gain,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence,
        Grams, KindId, Payload, WorldId,
    };

    use super::*;
    use crate::aging::{self, DAYS_PER_YEAR};
    use crate::birth::{BirthRecord, Sex, bazi_for_day};
    use crate::stage::anchor::{AnchorCause, AnchorRecord, due_payload};
    use crate::state::{Being, Location, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn here() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state_with(beings: u128) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: [(
                    region,
                    Region {
                        id: region,
                        name: "north".to_owned(),
                        climate_code: 0,
                        food_capacity: Grams::new(4_000),
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: [(
                    here(),
                    Location {
                        id: here(),
                        region,
                        name: "kaifeng".to_owned(),
                        food_stock: Grams::new(2_000),
                        food_capacity: Grams::new(2_600),
                        regen_per_tick: Grams::new(4),
                    },
                )]
                .into_iter()
                .collect(),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for counter in 1..=beings {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("resident {counter}"),
                    location: here(),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        // 现有测试只关心寿终与遗产；固定率单独测，默认置零以免随机死混进断言。
        run_with_rate(state, 0)
    }

    fn run_default(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        AgingSystem::new()
            .run(&context, &mut changes)
            .expect("the default age-specific system runs");
        changes.as_slice().to_vec()
    }

    fn run_with_fate(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        AgingSystem::with_fate_lifespan()
            .run(&context, &mut changes)
            .expect("the explicit fate system runs");
        changes.as_slice().to_vec()
    }

    fn run_with_rate(state: &WorldState, rate: u32) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        AgingSystem::with_mortality_rate_per_mille(rate)
            .run(&context, &mut changes)
            .expect("the system runs");
        changes.as_slice().to_vec()
    }

    fn run_with_diagnostic(
        state: &WorldState,
        maternal_per_million: u32,
        infant_per_million: u32,
    ) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        AgingSystem::with_maternal_and_infant_chance(maternal_per_million, infant_per_million)
            .run(&context, &mut changes)
            .expect("the diagnostic system runs");
        changes.as_slice().to_vec()
    }

    fn anchor_event(state: &WorldState, being: EntityId, cause: AnchorCause) -> EventEnvelope {
        let record = AnchorRecord::new(being, cause, 0, state.rules.days_per_year);
        EventEnvelope::new(
            EventId::new("evt_anchor_0").expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(0),
            KindId::new(crate::stage::anchor::EVENT_KIND_ANCHOR_DUE).expect("anchor kind"),
            EventActor::System(crate::stage::anchor::SYSTEM_ID),
            being,
            Payload::new(due_payload(&record)),
            None,
        )
    }

    fn seir_died_event(
        state: &WorldState,
        being: EntityId,
        tick: Tick,
        sequence: u32,
    ) -> EventEnvelope {
        let transition = Transition {
            from: being,
            to: being,
            kind: TransitionKind::Died,
            day: 0,
        };
        EventEnvelope::new(
            EventId::new(format!("evt_seir_died_{sequence}")).expect("event id"),
            state.meta.world_id,
            tick,
            EventSequence::new(sequence),
            KindId::new(crate::seir::EVENT_KIND_DIED).expect("seir kind"),
            EventActor::System(crate::systems::seir_system::SYSTEM_ID),
            being,
            Payload::new(transition.to_payload()),
            None,
        )
    }

    fn lives(changes: &[Mutation]) -> Vec<(EntityId, u32, u32)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetBeingLife {
                    id,
                    age_days,
                    lifespan_days,
                } => Some((*id, *age_days, *lifespan_days)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_newborn_with_a_birth_record_is_registered_at_zero() {
        // R19：出生台账说 birth_day=0，AgingSystem 首次看到时不能再抽 12–85 岁。
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        let bazi = bazi_for_day(&state, 0, 0, 0).expect("chart");
        state.society.births.insert(
            being,
            BirthRecord {
                birth_day: 0,
                birth_hour: 0,
                birth_minute: 0,
                sex: Sex::Female,
                father: None,
                mother: None,
                ancestral_virtue: 0,
                bazi,
                household_id: 0,
            },
        );
        let changes = run_default(&state);
        let written = lives(&changes);
        let (_, age_days, _) = written
            .iter()
            .find(|(id, _, _)| *id == being)
            .expect("the newborn is registered");
        assert_eq!(*age_days, 0, "a birth-day-zero newborn starts at age zero");
    }

    #[test]
    fn a_stranger_gets_an_age_and_is_not_aged_twice_on_the_same_day() {
        let state = state_with(2);
        let changes = run(&state);
        let written = lives(&changes);
        assert_eq!(written.len(), 2, "两个人都登记年龄，且当天不长岁");
        for (being, age_days, lifespan_days) in written {
            assert!(
                age_days < lifespan_days,
                "登记的人不会当场到寿（{being:?}）",
            );
            assert!(age_days < aging::STARTING_AGE_YEARS * DAYS_PER_YEAR);
        }
    }

    #[test]
    fn a_known_being_grows_exactly_one_day() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
        let changes = run(&state);
        assert_eq!(
            lives(&changes),
            vec![(being, 30 * DAYS_PER_YEAR + 1, 70 * DAYS_PER_YEAR)],
            "一天长一天，寿数不变",
        );
        assert!(
            changes
                .iter()
                .all(|mutation| !matches!(mutation, Mutation::SetBeingAlive { .. })),
            "还没到寿数，不该收尸",
        );
    }

    #[test]
    fn the_fate_system_writes_a_fate_lifespan_not_a_fixed_ninety_eight() {
        let state = state_with(3);
        let changes = run_with_fate(&state);
        let mut written = 0;
        for mutation in &changes {
            let Mutation::SetBeingLife {
                id,
                age_days,
                lifespan_days,
            } = mutation
            else {
                continue;
            };
            written += 1;
            let life = aging::Life::new(*age_days, *lifespan_days);
            let expected = crate::fate_lifespan::fate_lifespan_days(
                &state,
                *id,
                life,
                &AnchorLedger::default(),
                state.meta.tick,
            )
            .expect("fate lifespan");
            assert_eq!(
                *lifespan_days, expected,
                "显式命理系统登记时写入的寿数必须与命理重算一致"
            );
            assert!(
                *lifespan_days
                    <= u32::from(crate::fate_lifespan::MAX_FATE_LIFESPAN_YEARS) * DAYS_PER_YEAR,
                "命理寿元不得超过 98 岁生理上限"
            );
        }
        assert_eq!(written, 3, "三个人都必须登记");
    }

    #[test]
    fn the_default_system_writes_a_ninety_eight_year_cap() {
        let state = state_with(3);
        let changes = run_default(&state);
        let mut written = 0;
        for mutation in &changes {
            let Mutation::SetBeingLife { lifespan_days, .. } = mutation else {
                continue;
            };
            written += 1;
            assert_eq!(
                *lifespan_days,
                aging::MAX_LIFESPAN_YEARS * DAYS_PER_YEAR,
                "R73 默认路径只写 98 岁生理硬上限，不再写命理寿元"
            );
        }
        assert_eq!(written, 3, "三个人都必须登记");
    }

    #[test]
    fn reaching_a_fate_lifespan_files_fate_not_old_age() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(40 * DAYS_PER_YEAR, 40 * DAYS_PER_YEAR + 1),
        );
        let changes = run_with_fate(&state);
        assert!(
            changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingAlive { id, value: false } if *id == being
            )),
            "寿元到点的人翻 alive = false"
        );
        let causes: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft }
                    if draft.kind.as_str() == crate::death::EVENT_KIND_DEATH_CAUSE =>
                {
                    Some(draft)
                }
                _ => None,
            })
            .collect();
        assert_eq!(causes.len(), 1, "死亡原因必须与死亡同 tick 落一条");
        assert_eq!(causes[0].payload.as_bytes(), &[DeathCause::Fate.code()]);
    }

    #[test]
    fn the_default_system_is_age_specific_and_not_fate() {
        let default = AgingSystem::new();
        assert!(!default.uses_fate_lifespan());
        assert!(default.uses_age_specific_mortality());
        assert!(!AgingSystem::with_fate_lifespan().uses_age_specific_mortality());
        assert!(AgingSystem::with_fate_lifespan().uses_fate_lifespan());
    }

    #[test]
    fn reaching_the_lifespan_kills_and_files_a_death_event() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(70 * DAYS_PER_YEAR - 1, 70 * DAYS_PER_YEAR),
        );
        state
            .society
            .beings
            .get_mut(&being)
            .expect("the being")
            .hunger = BasisPoints::new(2_500);
        let changes = run(&state);
        assert!(
            changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingAlive { id, value: false } if *id == being
            )),
            "到寿数的人翻 alive = false",
        );
        let events: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 2, "death + cause must be filed together");
        let death = events[0];
        assert_eq!(
            death.kind,
            KindId::new(EVENT_KIND_BEING_DIED).expect("kind")
        );
        assert_eq!(death.subject, being);
        let payload = death.payload.as_bytes();
        assert_eq!(payload.len(), DEATH_PAYLOAD_LEN);
        assert_eq!(&payload[0..8], &state.meta.tick.get().to_le_bytes());
        assert_eq!(&payload[8..12], &2_500_u32.to_le_bytes());
        let cause = events[1];
        assert_eq!(cause.kind.as_str(), crate::death::EVENT_KIND_DEATH_CAUSE);
        assert_eq!(cause.subject, being);
        assert_eq!(
            cause.payload.as_bytes(),
            &[DeathCause::OldAge.code()],
            "寿终必须带 OldAge"
        );
    }

    #[test]
    fn the_dead_are_left_alone() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state
            .society
            .beings
            .get_mut(&being)
            .expect("the being")
            .alive = false;
        state.society.lives.insert(
            being,
            aging::Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
        assert!(run(&state).is_empty(), "死人不再长岁，也不再发讣告");
    }

    #[test]
    fn a_seir_death_is_settled_by_aging_on_the_next_day() {
        // R23：SEIR 仍只写 seir.died；下一个日界的 Aging 把它收口成真正的疾病死亡。
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state
            .narrative
            .events
            .push(seir_died_event(&state, being, Tick::ZERO, 0));
        state.meta.tick = Tick::new(u64::from(RUN_EVERY_TICKS));

        let changes = run_with_rate(&state, 0);
        assert!(
            changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingAlive { id, value: false } if *id == being
            )),
            "SEIR 病死必须翻 alive = false",
        );
        let events: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 2, "death + cause must be filed together");
        let death = events[0];
        assert_eq!(
            death.kind,
            KindId::new(EVENT_KIND_BEING_DIED).expect("kind")
        );
        assert_eq!(death.subject, being);
        assert_eq!(death.payload.as_bytes().len(), DEATH_PAYLOAD_LEN);
        let cause = events[1];
        assert_eq!(cause.kind.as_str(), crate::death::EVENT_KIND_DEATH_CAUSE);
        assert_eq!(cause.subject, being);
        assert_eq!(
            cause.payload.as_bytes(),
            &[DeathCause::Disease.code()],
            "SEIR 病死必须带 Disease"
        );
    }

    #[test]
    fn a_seir_death_is_not_double_counted() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state
            .narrative
            .events
            .push(seir_died_event(&state, being, Tick::ZERO, 0));
        state
            .narrative
            .events
            .push(seir_died_event(&state, being, Tick::ZERO, 1));
        state.meta.tick = Tick::new(u64::from(RUN_EVERY_TICKS));

        let changes = run_with_rate(&state, 0);
        assert_eq!(
            changes
                .iter()
                .filter(|mutation| matches!(
                    mutation,
                    Mutation::SetBeingAlive { id, value: false } if *id == being
                ))
                .count(),
            1,
            "同一个人只能被收口一次"
        );
        assert_eq!(
            changes
                .iter()
                .filter(|mutation| matches!(
                    mutation,
                    Mutation::AppendEvent { draft }
                        if draft.kind.as_str() == EVENT_KIND_BEING_DIED
                ))
                .count(),
            1,
            "同一个人只能有一份讣告"
        );
    }

    #[test]
    fn the_first_look_is_the_same_life_whatever_the_tick() {
        let mut early = state_with(1);
        early.meta.tick = Tick::new(0);
        let mut late = state_with(1);
        late.meta.tick = Tick::new(24 * 400);
        let being = id(EntityKind::Being, 1);
        assert_eq!(
            lives(&run(&early)),
            lives(&run(&late)),
            "第几天被第一次看见，都不该换一条命",
        );
        assert_eq!(lives(&run(&early))[0].0, being, "登记的是这个人的年龄",);
    }

    #[test]
    fn a_being_without_an_anchor_dies_when_the_crude_rate_is_guaranteed() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
        let changes = run_with_rate(&state, 1_000_000);
        assert!(
            changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingAlive { id, value: false } if *id == being
            )),
            "1,000,000‰/年 = 每天必死，没有锚点的人应该走"
        );
        let events: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 2, "death + cause must be filed together");
        assert_eq!(
            events[1].kind.as_str(),
            crate::death::EVENT_KIND_DEATH_CAUSE
        );
        assert_eq!(
            events[1].payload.as_bytes(),
            &[DeathCause::Natural.code()],
            "年龄别抽签必须带 Natural"
        );
    }

    #[test]
    fn an_open_fate_anchor_skips_the_crude_death_roll() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
        state
            .narrative
            .events
            .push(anchor_event(&state, being, AnchorCause::Turning));
        let changes = run_with_rate(&state, 1_000_000);
        assert!(
            !changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingAlive { id, value: false } if *id == being
            )),
            "开放命运锚点只挡粗死亡；寿终与饥饿仍照常"
        );
    }

    #[test]
    fn the_meta_names_the_four_layers_a_death_touches() {
        let system = AgingSystem::new();
        let meta = system.meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::DecideLocal);
        // JOB-0111：寿终要分遗产，所以除了社会层（年龄与生死）还写经济层与政体层；
        // R12：粗死亡要发 being.died，所以还写叙事层。
        assert_eq!(
            meta.writes,
            &[
                StateLens::Society,
                StateLens::Economy,
                StateLens::Polity,
                StateLens::Narrative,
            ]
        );
        assert_eq!(meta.cadence, CADENCE);
        assert_eq!(RUN_EVERY_TICKS, 24);
    }
    #[test]
    fn a_starved_body_still_settles_its_purse_on_the_next_day() {
        // 饿死是 needs_system 翻的 alive，不经过这里；但钱不能就此沉在户头上，
        // 所以每天都要扫一遍「已经死了但钱包还没结」的人。
        let mut state = state_with(2);
        let starved = id(EntityKind::Being, 1);
        let survivor = id(EntityKind::Being, 2);
        state.society.beings.get_mut(&starved).expect("being").alive = false;
        state.economy.purses.insert(starved, Money::new(90));

        let written = purses(&run(&state));

        assert_eq!(
            written,
            vec![(starved, 0), (survivor, 90)],
            "已经死了一天的人也要把钱包交出来"
        );
    }

    /// 让某个人到达寿数：年龄等于寿数，下一次变老就寿终。
    fn at_the_end(state: &mut WorldState, being: EntityId) {
        state.society.lives.insert(
            being,
            aging::Life::new(70 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
    }

    fn purses(changes: &[Mutation]) -> Vec<(EntityId, i64)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetBeingPurse { id, value } => Some((*id, value.get())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_dead_hand_their_purse_to_the_living_and_it_is_not_burned() {
        let mut state = state_with(3);
        let dying = id(EntityKind::Being, 1);
        at_the_end(&mut state, dying);
        state.economy.purses.insert(dying, Money::new(300));

        let changes = run(&state);
        let written = purses(&changes);

        // 死者清零，两个活人各得一半。
        assert!(
            written.contains(&(dying, 0)),
            "死者的钱包必须清零，否则钱留在一个再也花不出去的户头上"
        );
        let inherited: i64 = written
            .iter()
            .filter(|(being, _)| *being != dying)
            .map(|(_, value)| *value)
            .sum();
        assert_eq!(inherited, 300, "遗产一分不少地分给了活人");
        let heirs: Vec<i64> = written
            .iter()
            .filter(|(being, _)| *being != dying)
            .map(|(_, value)| *value)
            .collect();
        assert_eq!(heirs, vec![150, 150], "两人平分");
    }

    #[test]
    fn an_estate_without_heirs_goes_to_the_treasury() {
        let mut state = state_with(1);
        let dying = id(EntityKind::Being, 1);
        at_the_end(&mut state, dying);
        state.economy.purses.insert(dying, Money::new(250));

        let changes = run(&state);
        assert_eq!(purses(&changes), vec![(dying, 0)], "没人继承就清零");
        let donated: i64 = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .sum();
        assert_eq!(donated, 250, "孤老的钱归国库，仍然在世界里");
    }

    #[test]
    fn a_corpse_inherits_nothing_even_if_it_dies_the_same_day() {
        // 两个人同一天寿终：钱只能给还活着的那个人，不能给另一个也在今天走的人。
        let mut state = state_with(3);
        let first = id(EntityKind::Being, 1);
        let second = id(EntityKind::Being, 2);
        let survivor = id(EntityKind::Being, 3);
        at_the_end(&mut state, first);
        at_the_end(&mut state, second);
        state.economy.purses.insert(first, Money::new(100));
        state.economy.purses.insert(second, Money::new(100));

        let written = purses(&run(&state));
        assert_eq!(
            written,
            vec![(first, 0), (second, 0), (survivor, 200)],
            "两笔遗产都给了唯一的活人"
        );
    }

    #[test]
    fn a_spouse_inherits_before_the_children() {
        let mut state = state_with(3);
        let father = id(EntityKind::Being, 1);
        let mother = id(EntityKind::Being, 2);
        let child = id(EntityKind::Being, 3);
        at_the_end(&mut state, father);
        state.society.marriages.insert(
            1,
            crate::family::Marriage {
                id: 1,
                first: father,
                second: mother,
                started_tick: Tick::ZERO,
                ended_tick: None,
            },
        );
        state.society.households.insert(
            1,
            crate::birth::Household {
                id: 1,
                founded_tick: Tick::ZERO,
                members: [father, mother, child].into_iter().collect(),
            },
        );
        state.economy.purses.insert(father, Money::new(300));

        let changes = run(&state);
        assert_eq!(purses(&changes), vec![(father, 0), (mother, 300)]);
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::EndMarriage { id } if *id == 1)),
            "配偶死亡必须结束婚姻"
        );
    }

    #[test]
    fn an_inheritance_tax_lands_in_the_treasury_before_the_heirs() {
        let mut state = state_with(3);
        let father = id(EntityKind::Being, 1);
        let mother = id(EntityKind::Being, 2);
        let child = id(EntityKind::Being, 3);
        at_the_end(&mut state, father);
        state.society.marriages.insert(
            1,
            crate::family::Marriage {
                id: 1,
                first: father,
                second: mother,
                started_tick: Tick::ZERO,
                ended_tick: None,
            },
        );
        state.society.households.insert(
            1,
            crate::birth::Household {
                id: 1,
                founded_tick: Tick::ZERO,
                members: [father, mother, child].into_iter().collect(),
            },
        );
        state.rules.civil.inheritance_tax_bp = BasisPoints::new(1_000);
        state.economy.purses.insert(father, Money::new(300));
        state.polity.treasury = Money::new(50);

        let changes = run(&state);
        assert_eq!(
            purses(&changes),
            vec![(father, 0), (mother, 270)],
            "税前 300：国库拿 30，配偶拿 270"
        );
        assert!(
            changes.iter().any(
                |mutation| matches!(mutation, Mutation::AddPolityTreasury { delta } if delta.get() == 30)
            ),
            "遗产税必须进国库"
        );
    }

    #[test]
    fn a_minors_share_goes_to_the_guardian() {
        let mut state = state_with(3);
        let father = id(EntityKind::Being, 1);
        let child = id(EntityKind::Being, 2);
        let guardian = id(EntityKind::Being, 3);
        at_the_end(&mut state, father);
        state.society.lives.insert(
            child,
            aging::Life::new(5 * DAYS_PER_YEAR, 98 * DAYS_PER_YEAR),
        );
        state.society.households.insert(
            1,
            crate::birth::Household {
                id: 1,
                founded_tick: Tick::ZERO,
                members: [father, child, guardian].into_iter().collect(),
            },
        );
        state.society.guardians.insert(child, guardian);
        state.economy.purses.insert(father, Money::new(400));

        let changes = run(&state);
        assert_eq!(
            purses(&changes),
            vec![(father, 0), (guardian, 400)],
            "未成年人的份额交给同户监护人"
        );
    }

    #[test]
    fn a_mother_who_gave_birth_yesterday_can_die_of_maternal_cause() {
        let mut state = state_with(2);
        let mother = id(EntityKind::Being, 1);
        let child = id(EntityKind::Being, 2);
        state.meta.tick = Tick::new(24);
        state.meta.clock.day_length_ticks = 24;
        let bazi = bazi_for_day(&state, 0, 0, 0).expect("bazi");
        state.society.births.insert(
            child,
            BirthRecord {
                birth_day: 0,
                birth_hour: 0,
                birth_minute: 0,
                sex: Sex::Female,
                father: None,
                mother: Some(mother),
                ancestral_virtue: 0,
                bazi,
                household_id: 0,
            },
        );

        let changes = run_with_diagnostic(&state, 1_000_000, 0);
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetBeingAlive { id, value: false } if *id == mother)),
            "高 MMR 夹具必须让母亲死亡"
        );
        assert!(
            changes.iter().any(|mutation| {
                matches!(
                    mutation,
                    Mutation::AppendEvent { draft }
                        if draft.kind.as_str() == crate::death::EVENT_KIND_DEATH_CAUSE
                            && draft.subject == mother
                            && draft.payload.as_bytes() == [DeathCause::Maternal.code()]
                )
            }),
            "母亲必须留下 Maternal(8) 原因"
        );
    }

    #[test]
    fn an_infant_under_one_can_die_of_infant_cause() {
        let mut state = state_with(1);
        let child = id(EntityKind::Being, 1);
        state.meta.tick = Tick::new(24);
        state.meta.clock.day_length_ticks = 24;
        let bazi = bazi_for_day(&state, 0, 0, 0).expect("bazi");
        state.society.births.insert(
            child,
            BirthRecord {
                birth_day: 0,
                birth_hour: 0,
                birth_minute: 0,
                sex: Sex::Female,
                father: None,
                mother: None,
                ancestral_virtue: 0,
                bazi,
                household_id: 0,
            },
        );

        let changes = run_with_diagnostic(&state, 0, 1_000_000);
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetBeingAlive { id, value: false } if *id == child)),
            "高 NMR 夹具必须让婴儿死亡"
        );
        assert!(
            changes.iter().any(|mutation| {
                matches!(
                    mutation,
                    Mutation::AppendEvent { draft }
                        if draft.kind.as_str() == crate::death::EVENT_KIND_DEATH_CAUSE
                            && draft.subject == child
                            && draft.payload.as_bytes() == [DeathCause::Infant.code()]
                )
            }),
            "婴儿必须留下 Infant(9) 原因"
        );
    }
}
