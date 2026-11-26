//! 赈济：国库的钱要花出去（JOB-0112）。
//!
//! 钱的闭环在 JOB-0108 之后只走了一半：税、罚金、抽成、没收的赃款都进国库，可国库
//! 一文钱也不往外花，于是货币总量虽然守恒，活人手里的钱却一路往国库沉。这一层补上出口：
//! 每天（二十四个 tick）看一遍全世界，把国库的钱发给「饿着又没钱」的人。
//!
//! # 为什么发钱而不是发粮
//!
//! 发粮要先决定「哪儿的粮、谁去运、算什么价」，那是三套新规则；发钱只是转账，
//! 领到钱的人下一 tick 就会照 consumption_system 的老规矩去本地市场买饭，
//! 钱于是经「卖家/在职工人 → 税」又流回国库。一条路走完整个循环，不需要新账本。
//!
//! # 为什么按全局顺序发
//!
//! 国库只有一个，预算也是全局的；发放顺序按 EntityId 升序（society.beings 本身就是
//! BTreeMap），所以同一状态必然发出同一份钱，不需要额外抽签。
//!
//! # 写什么
//!
//! 领到钱的人一条 Mutation::SetBeingPurse，国库一条 Mutation::AddPolityTreasury。
//! 一个 tick 一个人只写一条钱包，国库也只写一条。

use world_domain::{
    BasisPoints, Cadence, Money, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// 赈济系统的编号。
pub const SYSTEM_ID: SystemId = SystemId::new(50);

/// 一天跑一次：赈济是按天算的。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 赈济系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 饿到这一步才值得救济，基点数。
pub const RELIEF_HUNGER_BP: BasisPoints = BasisPoints::new(6_000);

/// 钱包低于这个数（文）才算「没钱」。
pub const RELIEF_PURSE_FLOOR: i64 = 30;

/// 一个人一次领多少文。
pub const RELIEF_GRANT: i64 = 20;

/// 一天最多拿出国库的这个比例，基点。
pub const RELIEF_BUDGET_BP: i64 = 2_000;

/// 赈济系统的静态描述。
///
/// 读社会（谁饿、谁没钱）、经济（钱包）与政体（国库），写经济与政体。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Economy, StateLens::Polity],
    &[StateLens::Economy, StateLens::Polity],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 国库发钱给饿着的人。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReliefSystem;

impl ReliefSystem {
    /// 造一个系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ReliefSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        let rules = &state.rules;
        // 一天能花多少：国库的 rules.relief_budget_bp，向下取整。国库不足时这一天不花钱。
        let budget = state
            .polity
            .treasury
            .get()
            .saturating_mul(i64::from(rules.relief_budget_bp.get()))
            / 10_000;
        if budget <= 0 {
            return Ok(());
        }
        let mut left = budget;
        let mut paid = 0_i64;
        // beings 是 BTreeMap，按 id 升序遍历即确定性的发放顺序。
        for being in state.society.beings.values() {
            if left <= 0 {
                break;
            }
            if !being.alive || being.hunger < rules.relief_hunger_bp {
                continue;
            }
            let purse = state
                .economy
                .purses
                .get(&being.id)
                .copied()
                .unwrap_or(Money::ZERO)
                .get();
            if purse >= rules.relief_purse_floor {
                continue;
            }
            let grant = rules.relief_grant.min(left);
            out.push(Mutation::SetBeingPurse {
                id: being.id,
                value: Money::new(purse.saturating_add(grant)),
            });
            left -= grant;
            paid = paid.saturating_add(grant);
        }
        if paid > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: Money::new(-paid),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityKind, Money, Tick};

    use super::*;
    use crate::state::{Being, WorldState};
    use world_domain::EntityId;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("测试用的实体 id")
    }

    fn add_person(state: &mut WorldState, counter: u128, hunger: i32, purse: i64) -> EntityId {
        let being = id(EntityKind::Being, counter);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "someone".to_owned(),
                location: id(EntityKind::Location, 1),
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        state.economy.purses.insert(being, Money::new(purse));
        being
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
        ReliefSystem::new()
            .run(&context(state), &mut changes)
            .expect("赈济不该失败");
        changes.as_slice().to_vec()
    }

    fn purses(changes: &[Mutation]) -> Vec<(EntityId, i64)> {
        let mut out = Vec::new();
        for mutation in changes.iter() {
            if let Mutation::SetBeingPurse { id, value } = mutation {
                out.push((*id, value.get()));
            }
        }
        out
    }

    fn treasury_delta(changes: &[Mutation]) -> Option<i64> {
        let mut total = None;
        for mutation in changes.iter() {
            if let Mutation::AddPolityTreasury { delta } = mutation {
                total = Some(total.unwrap_or(0) + delta.get());
            }
        }
        total
    }

    #[test]
    fn a_hungry_person_without_money_is_paid_from_the_treasury() {
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        let someone = add_person(&mut state, 1, 7_000, 0);

        let changes = run(&state);

        assert_eq!(purses(&changes), vec![(someone, RELIEF_GRANT)]);
        assert_eq!(treasury_delta(&changes), Some(-RELIEF_GRANT));
    }

    #[test]
    fn a_person_who_can_afford_a_meal_is_left_alone() {
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        add_person(&mut state, 1, 9_000, RELIEF_PURSE_FLOOR);

        let changes = run(&state);

        assert!(purses(&changes).is_empty());
        assert_eq!(treasury_delta(&changes), None);
    }

    #[test]
    fn a_person_who_is_not_hungry_is_left_alone() {
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        add_person(&mut state, 1, RELIEF_HUNGER_BP.get() - 1, 0);

        assert!(purses(&run(&state)).is_empty());
    }

    #[test]
    fn an_empty_treasury_pays_nothing() {
        let mut state = WorldState::default();
        add_person(&mut state, 1, 9_000, 0);

        assert!(purses(&run(&state)).is_empty());
    }

    #[test]
    fn the_budget_stops_at_a_share_of_the_treasury() {
        let mut state = WorldState::default();
        // 国库一百文，一天能花两成也就是二十文，正好只够一个人。
        state.polity.treasury = Money::new(100);
        let first = add_person(&mut state, 1, 9_000, 0);
        add_person(&mut state, 2, 9_000, 0);

        let changes = run(&state);

        assert_eq!(purses(&changes), vec![(first, RELIEF_GRANT)]);
        assert_eq!(treasury_delta(&changes), Some(-RELIEF_GRANT));
    }

    #[test]
    fn the_relief_rules_decide_who_is_paid_and_how_much() {
        // 预算份额调成零：一分钱也不发。
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        add_person(&mut state, 1, 9_000, 0);
        state.rules.relief_budget_bp = BasisPoints::new(0);
        assert!(purses(&run(&state)).is_empty(), "预算为零就不发钱");
        assert_eq!(treasury_delta(&run(&state)), None);

        // 单笔额度调大：同样的人领得更少的人平分也领得更多。
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        let someone = add_person(&mut state, 1, 9_000, 0);
        state.rules.relief_grant = 40;
        assert_eq!(purses(&run(&state)), vec![(someone, 40)]);

        // 饥饿门槛抬高到 9_500：饿到 9_000 的人还不算该救济。
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        add_person(&mut state, 1, 9_000, 0);
        state.rules.relief_hunger_bp = BasisPoints::new(9_500);
        assert!(purses(&run(&state)).is_empty(), "门槛抬高后没人够格");

        // 钱包门槛抬高到 200：钱包里有一百文的人也算「买不起饭」，可以领。
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        let someone = add_person(&mut state, 1, 9_000, 100);
        assert!(purses(&run(&state)).is_empty(), "默认门槛下百文不算穷");
        state.rules.relief_purse_floor = 200;
        assert_eq!(
            purses(&run(&state)),
            vec![(someone, 100 + RELIEF_GRANT)],
            "钱包原本一百文，再领一份赈济"
        );
    }

    #[test]
    fn the_dead_are_not_paid() {
        let mut state = WorldState::default();
        state.polity.treasury = Money::new(1_000);
        let dead = add_person(&mut state, 1, 9_000, 0);
        state.society.beings.get_mut(&dead).expect("being").alive = false;

        assert!(purses(&run(&state)).is_empty());
    }
}
