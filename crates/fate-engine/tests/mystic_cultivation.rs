//! CAP-070「修真、境界、功法、宗门、天劫」——验收点「境界单调、突破代价上限」。
//!
//! 这两条不变式在本文件里被**分成两组**钉住：
//!
//! * 境界单调：阈值表严格递增（`realm_ladder_is_closed_and_strictly_increasing`）、
//!   `realm_of` 在整条单位轴上非降（`realm_of_never_decreases_as_units_grow`）、
//!   突破只能升一档（`breakthrough_advances_exactly_one_realm_and_keeps_units`）、
//!   以及最要紧的一条：**不存在「把数字改小让境界自己掉下来」的通路**
//!   （`realm_cannot_be_dragged_down_by_shrinking_units`）。
//! * 突破代价上限：`every_breakthrough_cost_stays_within_its_ceiling` 逐档检查三轴之和
//!   ≤ `MAX_BREAKTHROUGH_COST_MILLI`，并要求最高一档**恰好等于**上界。

mod mystic_support;

use fate_engine::mystic::cultivation::{
    BREAKTHROUGH_COSTS, CultivationErrorCode, CultivationState, Fall, FallCause,
    MAX_BREAKTHROUGH_COST_MILLI, MAX_REALM_LAYER, REALM_COUNT, REALM_THRESHOLDS, Realm,
    Tribulation, VITAL_FULL_MILLI, Vitals, next_realm, next_realm_cost, realm_of,
};
use mystic_support::assert_all_codes_reachable;

/// 合法起手状态：满层、单位刚好够到本档。
fn at_realm(realm: Realm) -> CultivationState {
    CultivationState::new(realm, MAX_REALM_LAYER, REALM_THRESHOLDS[realm.index()])
        .expect("满层 + 本档门槛单位必须是合法状态")
}

#[test]
fn realm_ladder_is_closed_and_strictly_increasing() {
    assert_eq!(
        REALM_COUNT, 8,
        "境界数（含凡人）；改这个数必须同步改 REALM_THRESHOLDS"
    );
    assert_eq!(Realm::ALL.len(), REALM_COUNT);
    assert_eq!(REALM_THRESHOLDS.len(), REALM_COUNT);
    assert_eq!(REALM_THRESHOLDS[0], 0, "凡人必须从 0 单位起算");
    assert_eq!(Realm::ALL[0], Realm::Mortal, "阶梯底部是凡人");

    for index in 0..REALM_COUNT {
        assert_eq!(
            Realm::ALL[index].index(),
            index,
            "Realm::ALL 的顺序必须就是阶梯顺序"
        );
        assert!(
            !Realm::ALL[index].as_str().is_empty(),
            "第 {index} 档缺稳定拼写"
        );
        assert!(
            !Realm::ALL[index].name_zh().is_empty(),
            "第 {index} 档缺中文名"
        );
    }

    for index in 1..REALM_COUNT {
        assert!(
            REALM_THRESHOLDS[index] > REALM_THRESHOLDS[index - 1],
            "第 {index} 档门槛 {} 未严格高于上一档 {}——阈值表一旦不严格递增，境界单调就失去机制来源",
            REALM_THRESHOLDS[index],
            REALM_THRESHOLDS[index - 1],
        );
    }

    for index in 0..REALM_COUNT - 1 {
        assert_eq!(next_realm(Realm::ALL[index]), Some(Realm::ALL[index + 1]));
    }
    assert_eq!(next_realm(Realm::Mahayana), None, "大乘之上没有档位");
}

#[test]
fn realm_of_never_decreases_as_units_grow() {
    let mut probes: Vec<u64> = (0..=2_000u64).collect();
    for threshold in REALM_THRESHOLDS {
        probes.push(threshold);
        probes.push(threshold.saturating_sub(1));
        probes.push(threshold.saturating_add(1));
    }
    probes.extend([u64::MAX, u64::MAX / 2, 4_000_000_000, 999_999_999_999]);
    probes.sort_unstable();
    probes.dedup();

    let mut previous = realm_of(0);
    for units in probes {
        let realm = realm_of(units);
        assert!(
            realm.index() >= previous.index(),
            "units = {units}: realm_of 从 {} 掉到 {}——单位只增不减时境界不可能下降",
            previous.as_str(),
            realm.as_str(),
        );
        previous = realm;
    }

    // 边界精确性：门槛值恰好落在这一档，门槛前 1 单位还在上一档。
    for (index, threshold) in REALM_THRESHOLDS.iter().enumerate().skip(1) {
        assert_eq!(
            realm_of(*threshold),
            Realm::ALL[index],
            "门槛 {threshold} 必须恰好够到第 {index} 档",
        );
        assert_eq!(
            realm_of(*threshold - 1),
            Realm::ALL[index - 1],
            "门槛前 1 单位必须还在第 {} 档（境界单调的另一半）",
            index - 1,
        );
    }
    assert_eq!(realm_of(u64::MAX), Realm::Mahayana, "上界之上不再有档位");
}

#[test]
fn realm_of_is_repeatable_over_100_calls() {
    for units in [0u64, 999, 1_000, 9_999, 10_000, 123_456_789, u64::MAX] {
        let expected = realm_of(units);
        for round in 0..100 {
            assert_eq!(
                realm_of(units),
                expected,
                "units = {units} 第 {round} 轮——realm_of 必须是纯函数"
            );
        }
    }
}

#[test]
fn every_breakthrough_cost_stays_within_its_ceiling() {
    assert_eq!(
        BREAKTHROUGH_COSTS.len(),
        REALM_COUNT - 1,
        "每一档（除最高的）都要有一档代价"
    );

    let mut previous_total = 0u32;
    for (index, cost) in BREAKTHROUGH_COSTS.iter().enumerate() {
        let total = cost.total_milli();
        assert!(
            total <= MAX_BREAKTHROUGH_COST_MILLI,
            "第 {index} 档总代价 {total} 毫超过上界 {MAX_BREAKTHROUGH_COST_MILLI} 毫",
        );
        for (axis, value) in [
            ("health", cost.health_milli),
            ("fortune", cost.fortune_milli),
            ("spirit", cost.spirit_milli),
        ] {
            assert!(
                value <= MAX_BREAKTHROUGH_COST_MILLI,
                "第 {index} 档单轴 {axis} = {value} 超过上界——只要有一轴能绕过去，上界就是假的",
            );
        }
        assert!(
            total >= previous_total,
            "第 {index} 档总代价 {total} 低于上一档 {previous_total}：越往上越便宜说不通",
        );
        previous_total = total;
    }

    let last = BREAKTHROUGH_COSTS[BREAKTHROUGH_COSTS.len() - 1];
    assert_eq!(
        last.total_milli(),
        MAX_BREAKTHROUGH_COST_MILLI,
        "最高一档必须恰好等于上界，否则上界只是个随手填的松数",
    );

    assert_eq!(next_realm_cost(Realm::Mahayana), None);
    for (index, cost) in BREAKTHROUGH_COSTS.iter().enumerate() {
        assert_eq!(
            next_realm_cost(Realm::ALL[index]),
            Some(*cost),
            "第 {index} 档的代价必须能按境界取回",
        );
    }
}

#[test]
fn tribulations_only_guard_the_top_three_steps() {
    assert_eq!(Tribulation::ALL.len(), 3);
    for tribulation in Tribulation::ALL {
        assert!(!tribulation.as_str().is_empty());
    }

    let without: Vec<usize> = (0..BREAKTHROUGH_COSTS.len())
        .filter(|index| BREAKTHROUGH_COSTS[*index].tribulation.is_some())
        .collect();
    assert_eq!(
        without,
        vec![4, 5, 6],
        "旧实现只在元婴→化神、化神→渡劫、渡劫→大乘有天劫"
    );
    assert_eq!(
        BREAKTHROUGH_COSTS[4].tribulation,
        Some(Tribulation::Lightning)
    );
    assert_eq!(
        BREAKTHROUGH_COSTS[5].tribulation,
        Some(Tribulation::HeartDemon)
    );
    assert_eq!(
        BREAKTHROUGH_COSTS[6].tribulation,
        Some(Tribulation::NineHeaven)
    );
}

#[test]
fn breakthrough_advances_exactly_one_realm_and_keeps_units() {
    let vitals = Vitals::full();
    for index in 0..REALM_COUNT - 1 {
        let realm = Realm::ALL[index];
        let target = Realm::ALL[index + 1];
        let units = REALM_THRESHOLDS[index + 1] + 77;
        let state = CultivationState::new(realm, MAX_REALM_LAYER, units)
            .expect("合法起手状态（满层 + 足单位）");

        let (next, record) = state
            .breakthrough(&vitals)
            .expect("满层、足单位、满本命：规则上必须允许突破");
        assert_eq!(record.from, realm);
        assert_eq!(record.to, target);
        assert_eq!(next.realm(), target);
        assert_eq!(
            next.realm().index(),
            state.realm().index() + 1,
            "突破只能升一档，不能跳档"
        );
        assert_eq!(next.layer(), 1, "跨境界后层回 1");
        assert_eq!(
            next.cultivation_units(),
            units,
            "突破不消耗累计修为单位（单位只增不减）"
        );
        assert_eq!(
            record.vitals_after.health_milli(),
            VITAL_FULL_MILLI - record.cost.health_milli,
        );
        assert_eq!(
            record.vitals_after.fortune_milli(),
            VITAL_FULL_MILLI - record.cost.fortune_milli,
        );
        assert_eq!(
            record.vitals_after.spirit_milli(),
            VITAL_FULL_MILLI - record.cost.spirit_milli,
        );
    }
}

#[test]
fn breakthrough_gates_reject_in_order() {
    let vitals = Vitals::full();

    let not_peak = CultivationState::new(Realm::Mortal, MAX_REALM_LAYER - 1, REALM_THRESHOLDS[1])
        .expect("合法状态");
    assert_eq!(
        not_peak.can_breakthrough(&vitals).unwrap_err().code(),
        CultivationErrorCode::LayerNotAtPeak,
    );

    let peak = at_realm(Realm::Mahayana);
    assert_eq!(
        peak.can_breakthrough(&vitals).unwrap_err().code(),
        CultivationErrorCode::RealmPeak,
    );

    let short = CultivationState::new(Realm::QiRefining, MAX_REALM_LAYER, REALM_THRESHOLDS[1])
        .expect("合法状态");
    assert_eq!(
        short.can_breakthrough(&vitals).unwrap_err().code(),
        CultivationErrorCode::NotEnoughUnits,
    );

    // 单位够了、但气血低于「代价 + 1」这一档：境界与单位都合格，只有本命不够。
    let able = CultivationState::new(Realm::Mortal, MAX_REALM_LAYER, REALM_THRESHOLDS[1])
        .expect("合法状态");
    let poor = Vitals::new(20, VITAL_FULL_MILLI, VITAL_FULL_MILLI).expect("合法本命");
    let err = able.can_breakthrough(&poor).unwrap_err();
    assert_eq!(err.code(), CultivationErrorCode::VitalsTooLow);
    assert!(
        err.to_string().contains("health"),
        "细节要点名是哪一轴不够：{}",
        err
    );
}

#[test]
fn state_constructor_rejects_impossible_combinations() {
    assert_eq!(
        CultivationState::new(Realm::Mortal, 0, 0)
            .unwrap_err()
            .code(),
        CultivationErrorCode::InvalidLayer,
    );
    assert_eq!(
        CultivationState::new(Realm::Mortal, MAX_REALM_LAYER + 1, 0)
            .unwrap_err()
            .code(),
        CultivationErrorCode::InvalidLayer,
    );
    assert_eq!(
        CultivationState::new(Realm::GoldenCore, 1, REALM_THRESHOLDS[3] - 1)
            .unwrap_err()
            .code(),
        CultivationErrorCode::RealmAheadOfUnits,
    );
    assert_eq!(
        Vitals::new(VITAL_FULL_MILLI + 1, 0, 0).unwrap_err().code(),
        CultivationErrorCode::VitalsOutOfRange,
    );
    assert_eq!(
        Vitals::new(0, VITAL_FULL_MILLI + 1, 0).unwrap_err().code(),
        CultivationErrorCode::VitalsOutOfRange,
    );
    assert_eq!(
        Vitals::new(0, 0, VITAL_FULL_MILLI + 1).unwrap_err().code(),
        CultivationErrorCode::VitalsOutOfRange,
    );
}

/// 最要紧的一条：境界**不能**被数值回退拖下来。
#[test]
fn realm_cannot_be_dragged_down_by_shrinking_units() {
    let state = at_realm(Realm::GoldenCore);
    assert_eq!(state.realm(), Realm::GoldenCore);

    // 把单位改到金丹门槛以下、境界仍写金丹：状态根本构造不出来。
    let err = CultivationState::new(Realm::GoldenCore, 1, REALM_THRESHOLDS[3] - 1).unwrap_err();
    assert_eq!(err.code(), CultivationErrorCode::RealmAheadOfUnits);

    // 唯一降档通路是显式跌落事件：带目标、带起因、带代价，并留下作废量。
    let (fallen, record) = state
        .fall(&Fall {
            to: Realm::Foundation,
            cause: FallCause::QigongDeviation,
            cost_milli: 30,
        })
        .expect("显式跌落应当成立");
    assert_eq!(fallen.realm(), Realm::Foundation);
    assert_eq!(fallen.layer(), 1, "跌落后层回 1");
    assert_eq!(
        fallen.cultivation_units(),
        REALM_THRESHOLDS[2],
        "跌落后单位落在目标门槛上（作废的部分不能悄悄留在状态里）",
    );
    assert_eq!(
        record.forfeited_units,
        REALM_THRESHOLDS[3] - REALM_THRESHOLDS[2],
        "作废量必须被记录下来，才谈得上审计",
    );
    assert_eq!(record.cause, FallCause::QigongDeviation);
    assert_eq!(record.cost_milli, 30);
}

#[test]
fn fall_must_be_downward_and_costed() {
    let state = at_realm(Realm::GoldenCore);

    for to in [Realm::GoldenCore, Realm::NascentSoul, Realm::Mahayana] {
        assert_eq!(
            state
                .fall(&Fall {
                    to,
                    cause: FallCause::Exile,
                    cost_milli: 10,
                })
                .unwrap_err()
                .code(),
            CultivationErrorCode::FallNotDownward,
            "目标 {} 不低于当前境界，不能算跌落",
            to.as_str(),
        );
    }

    assert_eq!(
        state
            .fall(&Fall {
                to: Realm::Foundation,
                cause: FallCause::Exile,
                cost_milli: 0,
            })
            .unwrap_err()
            .code(),
        CultivationErrorCode::FallNotCosted,
        "免费跌落等于「数值回退」，不允许",
    );
    assert_eq!(
        state
            .fall(&Fall {
                to: Realm::Foundation,
                cause: FallCause::Exile,
                cost_milli: VITAL_FULL_MILLI + 1,
            })
            .unwrap_err()
            .code(),
        CultivationErrorCode::FallNotCosted,
        "代价是毫比例，不能超过满值",
    );
}

#[test]
fn every_fall_cause_can_drive_a_fall() {
    let state = at_realm(Realm::NascentSoul);
    for (offset, cause) in FallCause::ALL.iter().enumerate() {
        let to = Realm::ALL[3 - offset];
        let (fallen, record) = state
            .fall(&Fall {
                to,
                cause: *cause,
                cost_milli: 10,
            })
            .expect("每个起因都必须能驱动一次合法跌落");
        assert_eq!(fallen.realm(), to);
        assert_eq!(record.cause, *cause);
        assert_eq!(record.from, Realm::NascentSoul);
        assert_eq!(record.to, to);
        assert!(!cause.as_str().is_empty());
    }
}

#[test]
fn every_cultivation_error_code_is_reachable() {
    let vitals = Vitals::full();
    let seen = vec![
        CultivationState::new(Realm::Mortal, 0, 0)
            .unwrap_err()
            .code(),
        CultivationState::new(Realm::GoldenCore, 1, 0)
            .unwrap_err()
            .code(),
        Vitals::new(VITAL_FULL_MILLI + 1, 0, 0).unwrap_err().code(),
        CultivationState::new(Realm::Mortal, MAX_REALM_LAYER - 1, REALM_THRESHOLDS[1])
            .expect("合法状态")
            .can_breakthrough(&vitals)
            .unwrap_err()
            .code(),
        at_realm(Realm::Mahayana)
            .can_breakthrough(&vitals)
            .unwrap_err()
            .code(),
        CultivationState::new(Realm::QiRefining, MAX_REALM_LAYER, REALM_THRESHOLDS[1])
            .expect("合法状态")
            .can_breakthrough(&vitals)
            .unwrap_err()
            .code(),
        CultivationState::new(Realm::Mortal, MAX_REALM_LAYER, REALM_THRESHOLDS[1])
            .expect("合法状态")
            .can_breakthrough(
                &Vitals::new(20, VITAL_FULL_MILLI, VITAL_FULL_MILLI).expect("合法本命"),
            )
            .unwrap_err()
            .code(),
        at_realm(Realm::GoldenCore)
            .fall(&Fall {
                to: Realm::GoldenCore,
                cause: FallCause::Exile,
                cost_milli: 5,
            })
            .unwrap_err()
            .code(),
        at_realm(Realm::GoldenCore)
            .fall(&Fall {
                to: Realm::Foundation,
                cause: FallCause::Exile,
                cost_milli: 0,
            })
            .unwrap_err()
            .code(),
    ];

    assert_all_codes_reachable("cultivation_", &seen, &CultivationErrorCode::ALL);
}
