//! `law`（id 20）：指控世界状态所隐含的罪行，就地裁决，并供养囚犯。
//!
//! # 本系统是什么，又不是什么
//!
//! 这是 [`crate::law`] 的外壳。模块拥有犯罪表、裁决规则表
//! 与幂等契约；本系统则把 [`crate::law::Verdict`] 转成
//! 一条已提交事实，把赔偿收进 [`crate::state::Polity::treasury`]，并让
//! 囚犯有饭吃。
//!
//! 它*不是*一次模型调用，也不是一个可自由裁量的法官。裁决是
//! 罪行被发现那个 tick 的世界状态的纯函数，因此回放到达同一个
//! 裁决，且同一案件无论被复核多少次都恰好裁决一次。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. **检测。** [`crate::law::detect_crimes`] 读取饥饿、市场存货与国库
//!    缺口，至多返回 [`crate::law::MAX_CRIMES_PER_TICK`] 个案件。
//! 2. **复核。** 同一 tick 内较早提交的任何 `law.review` 事实都会交给
//!    [`crate::law::review`]。已在日志中的案件会以
//!    [`crate::law::ReviewOutcome::AlreadyAdjudicated`] 返回并被*丢弃*：复核是请求
//!    查看，绝不是第二次惩罚。复核与检测共用同一个 `decided` 集合，因此
//!    案件在一个 tick 内也不可能被惩罚两次。
//! 3. **收缴。** 罚款先汇总，再作为一次
//!    [`Mutation::AddPolityTreasury`] 施加，因为一个变更集里的两次国库变更
//!    会在同一字段上冲突。
//! 4. **配给。** 在配给日，每名囚犯从其所在
//!    地点的市场抽取 [`crate::law::PRISON_RATION_GRAMS`]——按地点汇总，每处一次
//!    [`Mutation::SetGoodStock`]——并将饥饿压在或低于
//!    [`crate::law::PRISON_RATION_HUNGER_BP`]。养不起犯人的监狱不会
//!    假装供养：没有粮食就没有配给。
//!
//! # 为何刑期对其他系统可见
//!
//! [`crate::state::WorldState`] 中没有 `prisoners` 字段。刑期之所以可见，是因为它
//! 是叙事日志中的一条裁决，而必须尊重它的系统
//! （[`crate::systems::production_system`]、[`crate::systems::movement_system`]）在读取中声明
//! [`StateLens::Narrative`] 并查询 [`crate::law::prison_terms`]。这使
//! 状态 schema 保持在版本 5，同时让刑罚仍然生效。
//!
//! # 确定性
//!
//! being 按 [`std::collections::BTreeMap`] 顺序遍历，案件数有上限，罚款为
//! 整数 [`Money`]，且完全不开任何 RNG 流。同一随机种子的两次运行提交
//! 同样的裁决字节，顺序也相同。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, Grams, KindId, Money, Stage, StateLens, SystemId, Tick};
use world_domain::{Cadence, SystemMetaDescriptor};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::law::{self, LawReview, Verdict};
use crate::state::{GoodId, WorldState};
use crate::system::{System, SystemContext};
use world_domain::EventActor;

/// law 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(20);

/// 开庭的频率：每个 tick，因此罪行在其成因出现的那一 tick 就被发现。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Economy,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Polity, StateLens::Narrative],
    CADENCE,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// law 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct LawSystem;

impl LawSystem {
    /// 一个新的 law 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for LawSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let verdict_kind = law::verdict_kind().map_err(|source| SystemError::InvalidChange {
            system: SYSTEM_ID,
            detail: source.to_string(),
        })?;
        let ration_kind = law::ration_kind().map_err(|source| SystemError::InvalidChange {
            system: SYSTEM_ID,
            detail: source.to_string(),
        })?;

        let mut decided: BTreeSet<u64> = BTreeSet::new();
        // 每个当事人这一 tick 欠下的罚金（JOB-0108）：钱必须从钱包里扣，不能凭空记进国库。
        let mut charges: BTreeMap<EntityId, i64> = BTreeMap::new();
        let mut fines: i64 = 0;

        // 1. 世界状态所隐含的案件。
        for cause in law::detect_crimes(cx.state, now) {
            let verdict = law::adjudicate(&cause);
            if !decided.insert(verdict.crime_id) {
                continue;
            }
            let charged = charges.entry(verdict.being).or_insert(0);
            *charged = charged.saturating_add(verdict.fine.get());
            commit(&verdict_kind, &verdict, out);
        }

        // 2. 复核者在本 tick 较早时问及的案件。
        for request in reviews_in(cx.events) {
            let outcome = law::review(cx.state, &request);
            if !outcome.is_new() {
                // 已裁决。复核是一个问题，答案是现行
                // 裁决：没有第二次罚款、没有第二次刑罚、没有第二条事件。
                continue;
            }
            let verdict = outcome.verdict();
            if !decided.insert(verdict.crime_id) {
                continue;
            }
            let charged = charges.entry(verdict.being).or_insert(0);
            *charged = charged.saturating_add(verdict.fine.get());
            commit(&verdict_kind, &verdict, out);
        }

        // 3. 罚金从当事人钱包里扣（JOB-0108）。钱包不够就扣到零，剩下的不收：国库拿到的
        //    必须是真从人手里收上来的钱，按名义罚单记账就是凭空造币。
        for (being, requested) in charges {
            if requested <= 0 {
                continue;
            }
            let current = cx
                .state
                .economy
                .purses
                .get(&being)
                .copied()
                .unwrap_or(Money::ZERO);
            let paid = current.get().min(requested).max(0);
            if paid <= 0 {
                continue;
            }
            fines = fines.saturating_add(paid);
            out.push(Mutation::SetBeingPurse {
                id: being,
                value: Money::new(current.get() - paid),
            });
        }
        if fines > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: Money::new(fines),
            });
        }

        // 4. 配给。监狱每个 tick 都供养其囚犯；粮仓只在
        // 配给日扣减，成本也记在那里。
        hold_prisoners(cx.state, now, out);
        if law::is_ration_day(cx.state, now) {
            feed_prisoners(cx.state, now, &ration_kind, out);
        }

        Ok(())
    }
}

/// 写入一条裁决事实。
fn commit(kind: &KindId, verdict: &Verdict, out: &mut ChangeSet) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), verdict.being)
            .with_payload(world_domain::Payload::new(verdict.to_payload())),
    });
}

/// 本 tick 较早提交的事件中所有格式良好的复核请求。
fn reviews_in(events: &[world_domain::EventEnvelope]) -> Vec<LawReview> {
    events.iter().filter_map(LawReview::from_event).collect()
}

/// 为每名囚犯抽取配给，并把每人保持在配给饥饿线。
/// 在每个 tick 都把每名囚犯保持在配给线。
///
/// 这是刑期的“最低配给”一半：刑期让一个 being 退出生产与
/// 迁徙，但绝不退出被供养。在此处而非只在配给日守住这条线，
/// 才使该保证成为真正的保证——一个在 95% 饥饿时入狱的 being，
/// 否则在下个配给日到来之前就已死去。
fn hold_prisoners(state: &WorldState, now: Tick, out: &mut ChangeSet) {
    for (prisoner, _term) in law::prison_terms(state, now) {
        let Some(being) = state.society.beings.get(&prisoner) else {
            continue;
        };
        if !being.alive || being.hunger <= law::PRISON_RATION_HUNGER_BP {
            continue;
        }
        out.push(Mutation::SetBeingHunger {
            id: prisoner,
            value: law::PRISON_RATION_HUNGER_BP,
        });
    }
}

/// 记账当日配给：每处营地一次粮食扣减，每名囚犯一条 `law.ration` 事实。
fn feed_prisoners(state: &WorldState, now: Tick, kind: &KindId, out: &mut ChangeSet) {
    let mut debits: BTreeMap<EntityId, Grams> = BTreeMap::new();
    for (prisoner, term) in law::prison_terms(state, now) {
        let Some(being) = state.society.beings.get(&prisoner) else {
            continue;
        };
        if !being.alive {
            continue;
        }
        let Some(ledger) = state
            .economy
            .markets
            .get(&being.location)
            .and_then(|market| market.goods.get(&GoodId::GRAIN))
        else {
            continue;
        };
        let queued = debits.get(&being.location).map_or(0, |grams| grams.get());
        if ledger.stock.get().saturating_sub(queued) < law::PRISON_RATION_GRAMS.get() {
            continue;
        }
        *debits.entry(being.location).or_insert(Grams::new(0)) =
            Grams::new(queued.saturating_add(law::PRISON_RATION_GRAMS.get()));

        let mut payload = Vec::with_capacity(law::RATION_PAYLOAD_LEN);
        payload.extend_from_slice(&law::PRISON_RATION_GRAMS.get().to_le_bytes());
        payload.extend_from_slice(&term.until.get().to_le_bytes());
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), prisoner)
                .with_payload(world_domain::Payload::new(payload)),
        });
    }

    for (location, grams) in debits {
        let Some(ledger) = state
            .economy
            .markets
            .get(&location)
            .and_then(|market| market.goods.get(&GoodId::GRAIN))
        else {
            continue;
        };
        let Some(updated) = law::draw_ration(Some(ledger), grams) else {
            continue;
        };
        out.push(Mutation::SetGoodStock {
            location,
            good: GoodId::GRAIN,
            stock: updated.stock,
            produced_last: updated.produced_last,
            consumed_last: updated.consumed_last,
        });
    }
}

/// 囚犯在被配给拉回之前允许达到的饥饿值。
///
/// 公开出来，使文档读者能看到系统实际执行的数字。
pub const RATION_HUNGER_CEILING: BasisPoints = law::PRISON_RATION_HUNGER_BP;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{
        EntityKind, EventEnvelope, EventId, EventSequence, KindId, Payload, Tick, WorldId,
    };

    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::law::CrimeCause;
    use crate::state::{Being, Location, Market, Physical, Polity, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being(counter: u128, hunger: i32) -> Being {
        Being {
            id: id(EntityKind::Being, counter),
            name: format!("being {counter}"),
            location: location(),
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    /// 一条固定饥饿值的 being 记录，供已持有 id 的测试使用。
    fn being_record(counter: u128, hunger: i32) -> Being {
        being(counter, hunger)
    }

    fn world(beings: &[Being], grain: i64, treasury: Money) -> WorldState {
        let mut state = WorldState::default();
        let region = id(EntityKind::Region, 1);
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: BTreeMap::from([(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                location(),
                Location {
                    id: location(),
                    region,
                    name: "square".to_owned(),
                    food_stock: Grams::new(100),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::new(1),
                },
            )]),
            cities: std::collections::BTreeMap::new(),
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            crate::state::GoodLedger {
                stock: Grams::new(grain),
                ..crate::state::GoodLedger::default()
            },
        );
        state.economy.markets.insert(location(), market);
        state.polity = Polity {
            schema_version: world_domain::SchemaVersion::CURRENT,
            treasury,
            ..Polity::default()
        };
        for record in beings {
            state.society.beings.insert(record.id, record.clone());
        }
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut out = ChangeSet::new();
        LawSystem::new()
            .run(&context(state), &mut out)
            .expect("law system runs");
        out.as_slice().to_vec()
    }

    fn verdicts(changes: &[Mutation]) -> Vec<Verdict> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => {
                    let event = envelope(draft.kind.clone(), draft.subject, draft.payload.clone());
                    Verdict::from_event(&event)
                }
                _ => None,
            })
            .collect()
    }

    fn envelope(kind: KindId, subject: EntityId, payload: Payload) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::FIRST,
            kind,
            EventActor::System(SYSTEM_ID),
            subject,
            payload,
            None,
        )
    }

    fn apply_changes(state: &mut WorldState, changes: &[Mutation]) {
        let mut set = ChangeSet::new();
        for mutation in changes {
            set.push(mutation.clone());
        }
        let tick = state.meta.tick;
        apply(
            state,
            &set,
            &ApplyContext::new(tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("law changes apply");
    }

    #[test]
    fn a_desperate_thief_is_tried_and_let_go() {
        let state = world(&[being(1, 9_500)], 1_000, Money::new(500));
        let changes = run(&state);
        let verdicts = verdicts(&changes);
        assert_eq!(verdicts.len(), 1, "one case: {verdicts:?}");
        assert_eq!(verdicts[0].kind, law::VerdictKind::Innocent);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::AddPolityTreasury { .. })),
            "an excused thief pays nothing"
        );
    }

    /// 罚金从当事人钱包里扣（JOB-0108）：国库只收到真收上来的钱。
    ///
    /// 以前这条变异直接往国库加金额、没人被扣，等于凭空造币。现在罚单还是要开（判词照写），
    /// 但钱从钱包里出；钱包不够就扣到零，剩下的不收。
    #[test]
    fn a_fine_comes_out_of_the_offenders_purse() {
        let mut state = world(&[being(1, 7_000)], 1_000, Money::new(500));
        state.meta.tick = Tick::new(4);
        let offender = id(EntityKind::Being, 1);
        state.economy.purses.insert(offender, Money::new(500));
        let changes = run(&state);
        assert_eq!(verdicts(&changes).len(), 1);
        let deltas: Vec<i64> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .collect();
        assert_eq!(
            deltas,
            vec![law::THEFT_FINE.get()],
            "one treasury write, one fine"
        );
        let purse = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetBeingPurse { id, value } => Some((*id, value.get())),
            _ => None,
        });
        assert_eq!(
            purse,
            Some((offender, 500 - law::THEFT_FINE.get())),
            "the fine leaves the offender's purse"
        );
    }

    /// 钱包不够时只扣到零，国库不会收到比人手里更多的钱。
    #[test]
    fn a_fine_stops_at_an_empty_purse() {
        let mut state = world(&[being(1, 7_000)], 1_000, Money::new(500));
        state.meta.tick = Tick::new(4);
        let offender = id(EntityKind::Being, 1);
        state.economy.purses.insert(offender, Money::new(3));
        let changes = run(&state);
        let collected: i64 = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .sum();
        assert_eq!(
            collected, 3,
            "the treasury takes what the purse holds, no more"
        );
        let purse = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetBeingPurse { value, .. } => Some(value.get()),
            _ => None,
        });
        assert_eq!(purse, Some(0));
    }

    #[test]
    fn a_review_of_a_decided_case_adds_no_verdict() {
        let being = id(EntityKind::Being, 1);
        // 一个安静的世界：没人饥饿到要偷窃或斗殴，国库也高于
        // 下限，因此唯一可能把裁决放进变更集的只有复核
        // 本身。这正是让该测试只关乎重复惩罚、别无其他的原因。
        let mut state = world(&[being_record(1, 100)], 0, Money::new(500));
        state.meta.tick = Tick::new(10);
        // 该案件在两个 tick 前已裁决；复核指名了它。
        let cause = CrimeCause {
            being,
            crime: law::Crime::Assault,
            at: Tick::new(8),
            severity_bp: BasisPoints::new(8_500),
        };
        let verdict = law::adjudicate(&cause);
        let mut decided_set = ChangeSet::new();
        decided_set.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                law::verdict_kind().expect("kind"),
                EventActor::System(SYSTEM_ID),
                being,
            )
            .with_payload(Payload::new(verdict.to_payload())),
        });
        let prior_tick = state.meta.tick;
        apply(
            &mut state,
            &decided_set,
            &ApplyContext::new(prior_tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("prior verdict applies");

        // 一条复核事件位于本 tick 的窗口内；法庭不得再次惩罚。
        let review_event = envelope(
            law::review_kind().expect("kind"),
            being,
            Payload::new(
                LawReview {
                    being,
                    crime: law::Crime::Assault,
                    at: Tick::new(8),
                    confidence_bp: BasisPoints::HUNDRED_PERCENT,
                }
                .to_payload(),
            ),
        );
        let events = vec![review_event];
        let mut out = ChangeSet::new();
        LawSystem::new()
            .run(
                &SystemContext {
                    state: &state,
                    tick: state.meta.tick,
                    rng: crate::system::RngScope::new(
                        state.meta.world_seed,
                        SYSTEM_ID,
                        state.meta.tick,
                    ),
                    events: &events,
                },
                &mut out,
            )
            .expect("law system runs");
        assert!(
            !out.as_slice()
                .iter()
                .any(|mutation| matches!(mutation, Mutation::AppendEvent { .. })),
            "a decided case must not be punished twice: {:?}",
            out.as_slice()
        );
    }

    #[test]
    fn a_prisoner_is_fed_on_a_ration_day_and_hunger_is_capped() {
        let being = id(EntityKind::Being, 1);
        let mut state = world(&[being_record(1, 9_500)], 1_000, Money::new(500));
        state.meta.tick = Tick::ZERO;
        let cause = CrimeCause {
            being,
            crime: law::Crime::Assault,
            at: Tick::ZERO,
            severity_bp: BasisPoints::new(8_500),
        };
        let mut seed = ChangeSet::new();
        seed.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                law::verdict_kind().expect("kind"),
                EventActor::System(SYSTEM_ID),
                being,
            )
            .with_payload(Payload::new(law::adjudicate(&cause).to_payload())),
        });
        // 饥饿值高于配给线，以便观察上限。
        seed.push(Mutation::SetBeingHunger {
            id: being,
            value: BasisPoints::new(9_500),
        });
        let seed_tick = state.meta.tick;
        apply(
            &mut state,
            &seed,
            &ApplyContext::new(seed_tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("seed applies");
        // 下一个配给 tick：配给日是当天的第一个 tick，因此它必须是
        // 时钟日长（24）的整数倍，而不是简单地取裁决之后的那个 tick。
        // 刑期持续到 tick 48，因此囚犯仍在服刑中。
        state.meta.tick = Tick::new(24);

        let changes = run(&state);
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetBeingHunger { id: touched, value } if *touched == being && *value == law::PRISON_RATION_HUNGER_BP)),
            "the ration holds the prisoner at the line: {changes:?}"
        );
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetGoodStock { good, .. } if *good == GoodId::GRAIN)),
            "the ration is drawn from a market"
        );
    }

    #[test]
    fn a_free_being_on_a_ration_day_gets_no_ration() {
        let state = world(&[being(1, 9_500)], 1_000, Money::new(500));
        // 不是配给 tick：与监狱有关的事一概不发生。
        let mut state = state;
        state.meta.tick = Tick::new(1);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetGoodStock { .. })),
            "nobody is in prison, so nothing is drawn: {changes:?}"
        );
    }

    #[test]
    fn the_law_system_is_deterministic() {
        let state = world(&[being(1, 9_500), being(2, 7_000)], 1_000, Money::new(10));
        let left = {
            let mut state = state.clone();
            let changes = run(&state);
            apply_changes(&mut state, &changes);
            crate::projection::state_hash(&state)
        };
        let right = {
            let mut state = state.clone();
            let changes = run(&state);
            apply_changes(&mut state, &changes);
            crate::projection::state_hash(&state)
        };
        assert_eq!(left, right);
    }
}
