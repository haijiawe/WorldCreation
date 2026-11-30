//! 模拟与模型侧相遇的地方（§4.6）。
//!
//! 两个单向翻译住在这里，而把它们放在一处正是要点：
//!
//! - **向外**，[`WorldState`] 变成若干 [`AiContext`] —— 对世界当前拥有的 being 的确定性摘要，
//!   每个 AI 可替其决定的 subject 一份；
//! - **向内**，返回的 [`ProposalEnvelope`] 经
//!   [`WorldSession::submit_proposal`] 变成模拟事实。
//!
//! 向外方向携带模拟中的一样并非描述的东西：
//! [`world_sim::subject_fingerprint`]。proposal 落地时 `world-sim` 会重算该摘要，
//! 并在字节不同时拒绝 proposal，所以决策所依据的值必须随决策一起传输。
//! `world-ai` 把它接收为
//! [`ContextView::subject_state_hash`] 并写入 envelope，这就是为什么
//! 这里无需后处理 envelope：由这些上下文之一构建的 proposal 已经锚定在
//! 它据以规划的状态上。

use std::convert::TryFrom;

use world_domain::{BeingIntent, EntityId, ProposalEnvelope, Tick};
use world_sim::{WorldSession, WorldState};
use world_store::SqliteSaveSink;

use world_ai::context::{ContextBeingView, ContextView};

/// 某个 subject 的规划上下文，加上其回退决策所用的种子。
///
/// 种子随行是因为 [`world_ai::fallback::fallback_proposal`] 需要它，
/// 而 tick 路径必须能在不再触碰世界的情况下回退。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiContext {
    view: ContextView,
    world_seed: u64,
}

impl AiContext {
    /// 为一个 subject 构建上下文。
    fn new(view: ContextView, world_seed: u64) -> Self {
        Self { view, world_seed }
    }

    /// 请求所据以构建的视图。
    #[must_use]
    pub fn view(&self) -> &ContextView {
        &self.view
    }

    /// 本上下文所决定的 subject。
    #[must_use]
    pub fn subject_id(&self) -> EntityId {
        self.view.subject.being_id
    }

    /// 世界种子，用于确定性回退。
    #[must_use]
    pub fn world_seed(&self) -> u64 {
        self.world_seed
    }

    /// 本 tick AI 可替其决定的每个 subject，按 `EntityId` 顺序。
    ///
    /// 构造上即确定性：being 住在 `BTreeMap` 中，所以顺序
    /// 不依赖插入历史，这里也不读墙钟。`limit`
    /// 限定一次 tick 可规划的工作量；调用方传入队列深度，所以计划
    /// 永远不会为比队列能容纳的更多 subject 构建。
    ///
    /// 死亡的 being 被跳过：绝不能问模型一具尸体有什么意图。
    #[must_use]
    pub fn for_world(state: &WorldState, tick: Tick, limit: usize) -> Vec<Self> {
        let world_id = state.meta.world_id;
        let revision = state.meta.revision.get();
        let world_seed = state.meta.world_seed;
        // 日历错误在这里不致命：时钟无法定位该 tick 的世界
        // 仍然会被决策，只是把 hour/day 钉为零，而不是抛出一个
        // tick 路径无能为力的错误。
        let calendar = state.meta.clock.tick_to_local_datetime(tick).ok();

        let mut contexts = Vec::new();
        for (id, being) in &state.society.beings {
            if contexts.len() >= limit {
                break;
            }
            if !being.alive {
                continue;
            }
            // 活着的 being 总有物理记录；手工构建的世界可能没有，
            // 而模拟无法为其取指纹的 subject 永远无法接受 proposal，
            // 所以它被排除，而不是先询问再拒绝。
            let Some(subject_state_hash) = world_sim::subject_fingerprint(state, *id) else {
                continue;
            };

            let location_name = state
                .physical
                .locations
                .get(&being.location)
                .map_or_else(String::new, |location| location.name.clone());
            let nearby_beings = state
                .society
                .beings
                .values()
                .filter(|other| other.alive && other.id != *id && other.location == being.location)
                .count();
            let nearby_beings = u8::try_from(nearby_beings).unwrap_or(u8::MAX);

            let subject = ContextBeingView {
                being_id: *id,
                name: being.name.clone(),
                location_name,
                hunger_bp: being.hunger.get(),
                energy_bp: being.energy.get(),
                alive: being.alive,
                hour: calendar.as_ref().map_or(0, |local| local.hour),
                day_of_year: calendar.as_ref().map_or(0, |local| local.day_of_year),
                nearby_beings,
            };

            contexts.push(Self::new(
                ContextView {
                    world_id,
                    tick,
                    revision,
                    subject_state_hash,
                    subject,
                    legal_intents: BeingIntent::ALL.to_vec(),
                },
                world_seed,
            ));
        }

        contexts
    }
}

/// 一次 [`submit_candidates`] 调用对会话做了什么。
///
/// `submitted` 是三种结果之和，而不是递交的 envelope 数：
/// 直接拒绝一个 proposal 的会话（比如已关闭的会话）从不记录
/// 决策，那个 envelope 就不是一次提交。从
/// 会话自身的增量推导 `submitted`，让 `accepted + rejected + expired == submitted` 在
/// 构造上成立，而状态计数器正是对照这条不变量读取的。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Submission {
    /// 本次调用中模拟已裁决的 proposal。
    pub submitted: u32,
    /// 模拟已应用的 proposal。
    pub accepted: u32,
    /// 模拟因过期之外的原因拒绝的 proposal。
    pub rejected: u32,
    /// 在其过期 tick 之后到达的 proposal。
    pub expired: u32,
}

/// 把候选 proposal 交给模拟并报告它的裁决。
///
/// 这些计数是会话计数器的增量，而不是对它裁决的
/// 重推导：会话是发生了什么事的权威，包括同一个
/// `proposal_id` 已被裁决因而只计一次的情况。
#[must_use]
pub fn submit_candidates(
    session: &mut WorldSession<SqliteSaveSink>,
    candidates: &[ProposalEnvelope],
) -> Submission {
    let applied_before = session.proposals_applied();
    let rejected_before = session.proposals_rejected();
    let expired_before = session.proposals_expired();

    for candidate in candidates {
        // 会话级拒绝不是本模块该报告的错误：proposal 只是
        // 没有成为事实，而计数器增量如实说了这件事。
        let _ = session.submit_proposal(candidate.clone());
    }

    let accepted = session.proposals_applied().saturating_sub(applied_before);
    let rejected = session.proposals_rejected().saturating_sub(rejected_before);
    let expired = session.proposals_expired().saturating_sub(expired_before);

    Submission {
        submitted: narrow(accepted.saturating_add(rejected).saturating_add(expired)),
        accepted: narrow(accepted),
        rejected: narrow(rejected),
        expired: narrow(expired),
    }
}

/// 把一个会话计数器当作报告字段。
fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    use world_ai::context::ContextBeingView;
    use world_ai::fallback::fallback_proposal;
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Revision, Tick, WorldId};
    use world_sim::state::{Being, Location, Region, WorldMeta, default_clock};

    fn world() -> WorldId {
        WorldId::from_bytes([0x42; 16])
    }

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
    }

    fn fixture() -> WorldState {
        let mut state = WorldState {
            meta: WorldMeta {
                world_id: world(),
                world_seed: 11,
                name: "Testworld".to_string(),
                tick: Tick::new(2_500),
                revision: Revision::new(7),
                clock: default_clock(),
                ..WorldMeta::default()
            },
            ..WorldState::default()
        };

        let region = entity(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "Lowlands".to_string(),
                climate_code: 3,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        let camp = entity(EntityKind::Location, 1);
        state.physical.locations.insert(
            camp,
            Location {
                id: camp,
                region,
                name: "River Camp".to_string(),
                food_stock: Grams::new(500),
                food_capacity: Grams::new(800),
                regen_per_tick: Grams::new(5),
            },
        );

        for (counter, name, hunger, energy, alive) in [
            (1_u128, "Ayla", 900_i32, 8_000_i32, true),
            (2, "Borin", 1_200, 7_500, true),
            (3, "Doran", 9_000, 100, false),
        ] {
            let id = entity(EntityKind::Being, counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: name.to_string(),
                    location: camp,
                    hunger: BasisPoints::new(hunger),
                    energy: BasisPoints::new(energy),
                    alive,
                },
            );
        }

        state
    }

    #[test]
    fn contexts_cover_live_beings_in_id_order_and_skip_the_dead() {
        let state = fixture();
        let contexts = AiContext::for_world(&state, Tick::new(2_500), 8);

        let subjects: Vec<EntityId> = contexts.iter().map(AiContext::subject_id).collect();
        assert_eq!(
            subjects,
            vec![entity(EntityKind::Being, 1), entity(EntityKind::Being, 2)],
            "contexts must be the live beings, in id order"
        );
        assert_eq!(contexts[0].view().subject.name, "Ayla");
        assert_eq!(contexts[0].view().subject.location_name, "River Camp");
        assert_eq!(contexts[0].view().subject.hunger_bp, 900);
        assert_eq!(
            contexts[0].view().subject.nearby_beings,
            1,
            "the other live being shares the location; the dead one does not count"
        );
        assert_eq!(contexts[0].world_seed(), 11);
        assert_eq!(contexts[0].view().revision, 7);
        assert_eq!(
            contexts[0].view().legal_intents.len(),
            BeingIntent::ALL.len()
        );
    }

    #[test]
    fn contexts_are_deterministic_and_bounded_by_the_limit() {
        let state = fixture();
        let first = AiContext::for_world(&state, Tick::new(2_500), 8);
        let again = AiContext::for_world(&state, Tick::new(2_500), 8);
        assert_eq!(
            first, again,
            "the same state must produce the same contexts"
        );

        let bounded = AiContext::for_world(&state, Tick::new(2_500), 1);
        assert_eq!(bounded.len(), 1, "the limit must cap the plan");
    }

    #[test]
    fn a_context_carries_the_fingerprint_the_simulation_will_compare() {
        let state = fixture();
        let context = AiContext::for_world(&state, Tick::new(2_500), 8)
            .into_iter()
            .next()
            .expect("the fixture has a live being");

        let expected = world_sim::subject_fingerprint(&state, context.subject_id())
            .expect("the subject exists");
        assert_eq!(
            context.view().subject_state_hash,
            expected,
            "a context must carry the simulation's causal fingerprint, not a view digest"
        );
    }

    #[test]
    fn a_fallback_proposal_lands_against_the_state_it_was_planned_from() {
        let state = fixture();
        let context = AiContext::for_world(&state, Tick::new(2_500), 8)
            .into_iter()
            .next()
            .expect("the fixture has a live being");
        let proposal = fallback_proposal(context.view(), context.world_seed(), Tick::new(2_500));

        assert_eq!(
            proposal.context_hash().as_bytes(),
            &context.view().subject_state_hash,
            "world-ai must write the simulation fingerprint into the envelope"
        );
        assert_eq!(
            Some(proposal.context_hash().as_bytes()),
            world_sim::subject_fingerprint(&state, context.subject_id()).as_ref(),
            "which is exactly what the simulation compares the envelope against"
        );
        assert_eq!(
            proposal.source(),
            world_domain::Source::LocalFallback,
            "a fallback decision must say so"
        );
    }

    #[test]
    fn a_context_reports_its_seed_for_the_fallback() {
        let view = ContextView {
            world_id: world(),
            tick: Tick::new(2_500),
            revision: 7,
            subject_state_hash: [3u8; 32],
            subject: ContextBeingView {
                being_id: entity(EntityKind::Being, 1),
                name: "Ayla".to_string(),
                location_name: "River Camp".to_string(),
                hunger_bp: 900,
                energy_bp: 8_000,
                alive: true,
                hour: 4,
                day_of_year: 104,
                nearby_beings: 0,
            },
            legal_intents: BeingIntent::ALL.to_vec(),
        };
        let context = AiContext::new(view, 11);
        assert_eq!(context.world_seed(), 11);
        assert_eq!(context.view().subject.hour, 4);
    }
}
