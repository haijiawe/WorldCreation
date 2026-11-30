//! 围城：对设防之地的强攻，从一条 battle fact 折叠而来（CAP-068）。
//!
//! # 旧引擎的移植
//!
//! `military/MilitaryDetailEngine.ts` 里曾有 `SIEGE_ATTACKER_RATIO = 1.5`（进攻方拿下该地需要守方
//! 一倍半的力量）、`MAX_SIEGE_HISTORY = 100`，以及每条记录一个
//! `siegeResult: "attacker_win" | "defender_win"`。
//!
//! # 这次移植保留什么，又不得不舍弃什么
//!
//! 保留：比率规则、两种结局，以及历史条数上界。
//!
//! 舍弃：**`controlledByFaction`**。[`crate::state::Location`] 没有归属者，因此围城无法
//! 把一个地点交给任何人。它能做——也确实在做——的是记录某地遭到强攻、由谁
//! 、以何等胜算、以及谁守住了它；需要“谁拥有这个地方”的读者必须去问
//! 战争日志里的各派系，而不是地点本身。
//!
//! 本模块刻意不复制 [`crate::military::war::Battle`]：围城**就是**
//! 一条带 `siege: true` 的 battle。围城视图是 battle 折叠的过滤投影，因此
//! 只存在一份事发记录，而不是两份会彼此漂移的记录。
//!
//! # 确定性
//!
//! 作用于 [`crate::military::war::Battle`] 的纯函数；无时钟、无随机。

use world_domain::EntityId;

use crate::military::SIEGE_ATTACKER_RATIO_BP;
use crate::military::war::{Battle, WarLedger};

/// 谁守住了该地。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SiegeOutcome {
    /// 进攻方拿下了它。
    #[default]
    AttackerWon = 0,
    /// 守方守住了它。
    DefenderWon = 1,
}

impl SiegeOutcome {
    /// 每一种结局，按代码顺序。
    pub const ALL: [Self; 2] = [Self::AttackerWon, Self::DefenderWon];

    /// 稳定的数值代码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 某个代码对应的结局；代码不是这两种之一时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::AttackerWon),
            1 => Some(Self::DefenderWon),
            _ => None,
        }
    }

    /// 稳定的文本名——旧引擎的 `siegeResult` 字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AttackerWon => "attacker_win",
            Self::DefenderWon => "defender_win",
        }
    }
}

/// 在给定的掷定力量下强攻是否成功。
///
/// 旧规则，以整数表述：进攻方需要
/// [`SIEGE_ATTACKER_RATIO_BP`] / `BP_SCALE` 倍于守方的力量。比较依据是
/// 掷定后的力量，而不是人口普查，因为战斗正是由此决定的。
#[must_use]
pub fn succeeds(attacker: u32, defender: u32) -> bool {
    let lhs = u64::from(attacker)
        .saturating_mul(u64::try_from(crate::military::BP_SCALE).unwrap_or(10_000));
    let rhs = u64::from(defender)
        .saturating_mul(u64::try_from(SIEGE_ATTACKER_RATIO_BP).unwrap_or(15_000));
    lhs > rhs
}

/// 进攻方发动围城所需的力量数值。
#[must_use]
pub fn requirement(defender: u32) -> u64 {
    u64::from(defender).saturating_mul(u64::try_from(SIEGE_ATTACKER_RATIO_BP).unwrap_or(15_000))
        / u64::try_from(crate::military::BP_SCALE).unwrap_or(10_000)
}

/// 一次围城，作为决定它的那场 battle 之上的视图。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Siege {
    /// 该对，按标识符顺序。
    pub pair: (EntityId, EntityId),
    /// 本地日。
    pub day: u32,
    /// 谁赢了。
    pub outcome: SiegeOutcome,
    /// 进攻方掷定后的力量。
    pub attacker: u32,
    /// 守方掷定后的力量。
    pub defender: u32,
    /// 死了多少 being。
    pub casualties: u8,
}

impl Siege {
    /// 一场 battle 相当于的围城；若该 battle 是野战则返回 `None`。
    #[must_use]
    pub fn of(battle: &Battle) -> Option<Self> {
        if !battle.siege {
            return None;
        }
        let outcome = if battle.low_won {
            SiegeOutcome::AttackerWon
        } else {
            SiegeOutcome::DefenderWon
        };
        Some(Self {
            pair: battle.pair,
            day: battle.day,
            outcome,
            attacker: battle.attacker,
            defender: battle.defender,
            casualties: battle.casualties,
        })
    }

    /// 强攻是否达到了要求。
    ///
    /// 自身各列无法重新推导出来的围城记录会被
    /// 测试中的 [`Siege::of`] 调用方拒绝；这就是那道检查。
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        let expected = succeeds(self.attacker, self.defender);
        (self.outcome == SiegeOutcome::AttackerWon) == expected
    }
}

/// battle 日志中每一次围城的投影。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiegeLedger {
    sieges: Vec<Siege>,
}

impl SiegeLedger {
    /// 日志仍保留的每一次围城，最早的在前。
    #[must_use]
    pub fn sieges(&self) -> &[Siege] {
        &self.sieges
    }

    /// 围城的总数。
    #[must_use]
    pub fn count(&self) -> usize {
        self.sieges.len()
    }

    /// 进攻方拿下多少次。
    #[must_use]
    pub fn taken(&self) -> usize {
        self.sieges
            .iter()
            .filter(|siege| siege.outcome == SiegeOutcome::AttackerWon)
            .count()
    }

    /// 守方守住多少次。
    #[must_use]
    pub fn held(&self) -> usize {
        self.sieges
            .iter()
            .filter(|siege| siege.outcome == SiegeOutcome::DefenderWon)
            .count()
    }

    /// 某个派系攻击过的每一次围城。
    #[must_use]
    pub fn assaults_by(&self, faction: EntityId) -> Vec<&Siege> {
        let pair = faction;
        self.sieges
            .iter()
            .filter(|siege| siege.pair.0 == pair || siege.pair.1 == pair)
            .filter(|siege| siege.outcome == SiegeOutcome::AttackerWon)
            .collect()
    }

    /// 最新的若干次围城，最新的在最后，上界为 [`crate::military::war::MAX_BATTLES`]。
    #[must_use]
    pub fn fold(wars: &WarLedger) -> Self {
        let sieges = wars
            .battles()
            .iter()
            .filter_map(Siege::of)
            .collect::<Vec<_>>();
        Self { sieges }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::military::pair_key;
    use crate::military::war::{Battle, WarIntensity};
    use crate::state::WorldState;

    fn faction(counter: u128) -> world_domain::EntityId {
        world_domain::EntityId::from_parts(world_domain::EntityKind::Faction, counter)
            .expect("test faction")
    }

    fn battle(attacker: u32, defender: u32, siege: bool, low_won: bool) -> Battle {
        Battle {
            pair: pair_key(faction(1), faction(2)),
            day: 40,
            intensity: WarIntensity::Limited,
            low_won,
            siege,
            attacker,
            defender,
            casualties: 3,
        }
    }

    #[test]
    fn both_outcomes_round_trip_and_use_the_old_engine_names() {
        for outcome in SiegeOutcome::ALL {
            assert_eq!(SiegeOutcome::from_code(outcome.code()), Some(outcome));
        }
        assert_eq!(SiegeOutcome::from_code(2), None);
        assert_eq!(SiegeOutcome::AttackerWon.as_str(), "attacker_win");
        assert_eq!(SiegeOutcome::DefenderWon.as_str(), "defender_win");
    }

    #[test]
    fn the_attacker_needs_half_again_the_defenders_field() {
        // 恰好 1.5 倍还不够：规则是“严格大于该比率”。
        assert!(!succeeds(1_500, 1_000));
        assert!(succeeds(1_501, 1_000));
        assert!(!succeeds(900, 1_000));
        assert_eq!(requirement(1_000), 1_500);
        assert_eq!(requirement(0), 0);
        assert!(succeeds(1, 0), "an undefended place always falls");
    }

    #[test]
    fn only_a_siege_battle_becomes_a_siege() {
        assert_eq!(
            Siege::of(&battle(700, 300, false, true)),
            None,
            "a field battle is not a siege"
        );
        let siege = Siege::of(&battle(1_600, 1_000, true, true)).expect("siege");
        assert_eq!(siege.outcome, SiegeOutcome::AttackerWon);
        assert!(siege.is_consistent());

        let siege = Siege::of(&battle(1_400, 1_000, true, false)).expect("siege");
        assert_eq!(siege.outcome, SiegeOutcome::DefenderWon);
        assert!(siege.is_consistent());
    }

    #[test]
    fn a_siege_whose_columns_do_not_re_derive_is_inconsistent() {
        // 以低于所需比率的力量声称获胜，是一条自相矛盾的记录。
        let bogus = Siege {
            pair: pair_key(faction(1), faction(2)),
            day: 40,
            outcome: SiegeOutcome::AttackerWon,
            attacker: 1_000,
            defender: 1_000,
            casualties: 0,
        };
        assert!(
            !bogus.is_consistent(),
            "a win below the ratio cannot be consistent"
        );
    }

    #[test]
    fn a_ledger_projects_only_the_sieges_and_counts_both_outcomes() {
        let mut state = WorldState::default();
        let pair = pair_key(faction(1), faction(2));
        for (day, siege, attacker, defender, low_won) in [
            (10u32, true, 1_600u32, 1_000u32, true),
            (11, false, 500, 500, true),
            (12, true, 1_400, 1_000, false),
        ] {
            state.narrative.events.push(envelope_for(
                crate::military::war::EVENT_KIND_BATTLE,
                day + 1,
                Battle {
                    pair,
                    day,
                    intensity: WarIntensity::Border,
                    low_won,
                    siege,
                    attacker,
                    defender,
                    casualties: 1,
                }
                .to_payload(),
            ));
        }
        let wars = WarLedger::fold(&state);
        assert_eq!(wars.battles().len(), 3);
        assert_eq!(wars.sieges(), 2);
        let ledger = SiegeLedger::fold(&wars);
        assert_eq!(ledger.count(), 2, "the field battle must not be projected");
        assert_eq!(ledger.taken(), 1);
        assert_eq!(ledger.held(), 1);
        assert_eq!(ledger.assaults_by(pair.0).len(), 1);
        assert_eq!(ledger.sieges()[0].day, 10, "order is the log's order");
    }

    fn envelope_for(kind: &str, sequence: u32, payload: Vec<u8>) -> world_domain::EventEnvelope {
        use world_domain::{
            EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload, SystemId, Tick,
            WorldId,
        };

        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(31)),
            world_domain::EntityId::from_parts(world_domain::EntityKind::Region, 1)
                .expect("test region"),
            Payload::new(payload),
            None,
        )
    }
}
