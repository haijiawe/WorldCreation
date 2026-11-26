//! CAP-072「天谴」——验收点「触发冷却」（docs/06 原文「触发冷却」）。
//!
//! 冷却这条判据最容易被写成「概率调低所以看起来不会连发」，那测不出来。
//! 这里的做法是：把 `trigger_bp` 拉到 10 000（任何 tick 都必中）构造一条规则，
//! 于是「冷区内仍不触发」只能来自**硬拒绝**。若把冷却分支删掉，同一测试立刻变红。

mod mystic_support;

use fate_engine::mystic::backlash::{
    BacklashErrorCode, BacklashEvent, BacklashOutcome, BacklashRule, BacklashState,
    DEFAULT_COOLDOWN_TICKS, MAX_SEVERITY_MILLI, MAX_TRIGGER_BP, SEVERITY_BASE_MILLI, severity_at,
};
use mystic_support::{assert_all_codes_reachable, assert_code_inventory};

/// 必定触发的规则：`trigger_bp = 10_000`，任何 roll（`0..10_000`）都 `< 10_000`。
fn always_fire(cooldown_ticks: u64) -> BacklashRule {
    BacklashRule::new(MAX_TRIGGER_BP, cooldown_ticks, MAX_SEVERITY_MILLI).expect("合法规则")
}

#[test]
fn rule_constructor_rejects_out_of_range_fields() {
    let mut seen = Vec::new();

    for result in [
        BacklashRule::new(MAX_TRIGGER_BP + 1, 1, SEVERITY_BASE_MILLI),
        BacklashRule::new(0, 0, SEVERITY_BASE_MILLI),
        BacklashRule::new(0, 1, SEVERITY_BASE_MILLI - 1),
        BacklashRule::new(0, 1, MAX_SEVERITY_MILLI + 1),
    ] {
        let err = result.unwrap_err();
        assert_eq!(err.code(), BacklashErrorCode::RuleInvalid);
        seen.push(err.code());
    }

    // 边界值必须被接受，否则「越界」的判据本身是错的。
    BacklashRule::new(MAX_TRIGGER_BP, 1, SEVERITY_BASE_MILLI).expect("上界");
    BacklashRule::new(0, 1, MAX_SEVERITY_MILLI).expect("下界概率 + 上界倍率");

    assert_code_inventory("backlash_", &BacklashErrorCode::ALL);
}

#[test]
fn standard_rule_is_within_bounds() {
    let rule = BacklashRule::standard();
    assert_eq!(rule.trigger_bp, 150, "1.5% 的触发概率");
    assert_eq!(rule.cooldown_ticks, DEFAULT_COOLDOWN_TICKS);
    assert_eq!(DEFAULT_COOLDOWN_TICKS, 30 * 86_400);
    assert_eq!(DEFAULT_COOLDOWN_TICKS, 2_592_000);
    assert_eq!(rule.severity_milli, 2_000, "×2 天谴倍率");
    assert_eq!(BacklashRule::default(), rule);
    assert!(rule.trigger_bp <= MAX_TRIGGER_BP);
    assert!(rule.severity_milli >= SEVERITY_BASE_MILLI);
    assert!(rule.severity_milli <= MAX_SEVERITY_MILLI);
    assert!(rule.cooldown_ticks >= 1);
}

#[test]
fn same_seed_is_repeatable_over_100_rounds() {
    let rule = BacklashRule::standard();
    let state = BacklashState::new();
    for seed in [0u64, 1, 7, 41, 20_241_116, u64::MAX] {
        for being in [0u64, 1, 9] {
            let baseline = state.evaluate(&rule, seed, being, 1_000).expect("无冷却");
            for round in 0..100 {
                let again = state.evaluate(&rule, seed, being, 1_000).expect("无冷却");
                assert_eq!(
                    again, baseline,
                    "seed = {seed}, being = {being}, 第 {round} 轮：同一 (seed, being, tick) 必须同判",
                );
            }
        }
    }
}

#[test]
fn cooldown_blocks_every_reroll_inside_the_window() {
    const COOLDOWN: u64 = 50;
    let rule = always_fire(COOLDOWN);
    let mut state = BacklashState::new();

    // 先证明这条规则在冷区外「每 tick 必中」。
    let first = state.evaluate(&rule, 9, 3, 0).expect("首次判定");
    assert!(
        first.is_triggered(),
        "trigger_bp = 10000 时任何 roll 都必须命中"
    );
    let event = first.event().expect("触发必有事件");
    assert_eq!(event.tick, 0);
    assert_eq!(event.threshold_bp, MAX_TRIGGER_BP);
    assert_eq!(event.severity_milli, rule.severity_milli);
    state.record(&rule, &event).expect("首次触发可以入账");
    assert_eq!(state.trigger_count, 1);

    // 冷区内每一个 tick 都必须是硬拒绝，而不是「这次没掷中」。
    for tick in 1..COOLDOWN {
        let err = state
            .evaluate(&rule, 9, 3, tick)
            .expect_err("冷区内必须拒绝");
        assert_eq!(
            err.code(),
            BacklashErrorCode::CooldownActive,
            "tick {tick} 冷区内不得再触发",
        );
        assert_eq!(
            state.cooldown_remaining(&rule, tick),
            Some(COOLDOWN - tick),
            "剩余冷却必须线性可见",
        );
    }

    // 冷区结束的那一 tick 立刻恢复判定，并且仍然必中。
    assert_eq!(state.cooldown_remaining(&rule, COOLDOWN), None);
    let second = state
        .evaluate(&rule, 9, 3, COOLDOWN)
        .expect("出冷却后必须可判");
    assert!(
        second.is_triggered(),
        "出了冷区仍必中，说明前面的拒绝来自冷却而不是运气"
    );
}

#[test]
fn cooldown_expires_exactly_at_cooldown_ticks() {
    let rule = always_fire(10);
    let mut state = BacklashState::new();
    let event = state.evaluate(&rule, 1, 1, 100).expect("首次").event();
    let event = event.unwrap();
    state.record(&rule, &event).expect("入账");

    assert_eq!(state.last_trigger_tick, Some(100));
    assert_eq!(state.cooldown_remaining(&rule, 100), Some(10));
    assert_eq!(state.cooldown_remaining(&rule, 109), Some(1));
    assert_eq!(state.cooldown_remaining(&rule, 110), None);
    assert_eq!(state.cooldown_remaining(&rule, 111), None);

    for tick in 100..110 {
        assert_eq!(
            state.evaluate(&rule, 1, 1, tick).unwrap_err().code(),
            BacklashErrorCode::CooldownActive,
        );
    }
    state.evaluate(&rule, 1, 1, 110).expect("正好出冷却");
}

#[test]
fn tick_regression_is_rejected() {
    let rule = always_fire(10);
    let mut state = BacklashState::new();
    let event = state
        .evaluate(&rule, 4, 4, 100)
        .expect("首次")
        .event()
        .expect("触发");
    state.record(&rule, &event).expect("入账");

    let err = state.evaluate(&rule, 4, 4, 99).unwrap_err();
    assert_eq!(err.code(), BacklashErrorCode::TickWentBackwards);
    assert!(
        err.to_string().contains("99"),
        "错误细节必须点名倒退到的 tick：{err}"
    );

    let forged = BacklashEvent { tick: 99, ..event };
    assert_eq!(
        state.record(&rule, &forged).unwrap_err().code(),
        BacklashErrorCode::TickWentBackwards,
        "用更小的 tick 回放也不能把冷却骗过去",
    );
    assert_eq!(
        state.last_trigger_tick,
        Some(100),
        "状态不得被倒退的 tick 改写"
    );
    assert_eq!(state.trigger_count, 1);
}

#[test]
fn record_rejects_forged_events_inside_cooldown() {
    let rule = always_fire(50);
    let mut state = BacklashState::new();
    let event = state
        .evaluate(&rule, 2, 2, 0)
        .expect("首次")
        .event()
        .expect("触发");
    state.record(&rule, &event).expect("入账");

    // 伪造一条冷区内的天谴：vitality/severity 随便填，但 tick 在冷区里。
    for tick in 1..50 {
        let forged = BacklashEvent {
            being: 2,
            tick,
            roll_bp: 0,
            threshold_bp: MAX_TRIGGER_BP,
            severity_milli: MAX_SEVERITY_MILLI,
        };
        assert_eq!(
            state.record(&rule, &forged).unwrap_err().code(),
            BacklashErrorCode::CooldownActive,
            "伪造 tick {tick} 的天谴必须被拒",
        );
    }
    assert_eq!(state.trigger_count, 1, "被拒的伪造事件不能计数");
    assert_eq!(state.last_trigger_tick, Some(0));
}

#[test]
fn trigger_polarity() {
    let never = BacklashRule::new(0, 1, SEVERITY_BASE_MILLI).expect("合法");
    let state = BacklashState::new();
    for tick in 0..200u64 {
        let outcome = state.evaluate(&never, tick, tick, tick).expect("无冷却");
        assert_eq!(
            outcome,
            BacklashOutcome::Quiescent,
            "trigger_bp = 0 时永不触发"
        );
        assert!(!outcome.is_triggered());
        assert!(outcome.event().is_none());
    }

    let always = always_fire(1);
    for tick in 0..200u64 {
        let outcome = state.evaluate(&always, tick, tick, tick).expect("无冷却");
        assert!(
            outcome.is_triggered(),
            "trigger_bp = 10000 时永不落空（tick {tick}）"
        );
        assert!(outcome.event().is_some());
    }
}

#[test]
fn severity_decays_to_baseline() {
    let rule = BacklashRule::new(MAX_TRIGGER_BP, 1_000, MAX_SEVERITY_MILLI).expect("合法");
    assert_eq!(severity_at(&rule, None, 0), SEVERITY_BASE_MILLI);
    assert_eq!(
        severity_at(&rule, Some(0), 0),
        rule.severity_milli,
        "触发瞬间必须是规则给的倍率"
    );
    assert_eq!(
        severity_at(&rule, Some(0), rule.cooldown_ticks),
        SEVERITY_BASE_MILLI,
        "冷却结束必须回到基准"
    );
    assert_eq!(
        severity_at(&rule, Some(0), rule.cooldown_ticks * 3),
        SEVERITY_BASE_MILLI
    );
    assert_eq!(
        severity_at(&rule, Some(5), 4),
        SEVERITY_BASE_MILLI,
        "tick 早于触发时按无天谴算"
    );

    let mut previous = u32::MAX;
    for tick in 0..=rule.cooldown_ticks {
        let value = severity_at(&rule, Some(0), tick);
        assert!(
            (SEVERITY_BASE_MILLI..=rule.severity_milli).contains(&value),
            "tick {tick} 的倍率 {value} 越界"
        );
        assert!(
            value <= previous,
            "倍率必须随 tick 单调不减地回落：tick {tick} 得 {value}，上一 tick 是 {previous}"
        );
        previous = value;
    }

    // 事件自带的倍率与「事件 tick 处的 severity_at」一致。
    let mut state = BacklashState::new();
    let event = state
        .evaluate(&rule, 3, 3, 777)
        .expect("无冷却")
        .event()
        .expect("必中");
    assert_eq!(
        event.severity_milli,
        severity_at(&rule, Some(event.tick), event.tick)
    );
    state.record(&rule, &event).expect("入账");
    assert_eq!(
        severity_at(&rule, state.last_trigger_tick, 777),
        rule.severity_milli
    );
}

#[test]
fn every_backlash_error_code_is_reachable() {
    let mut seen = Vec::new();
    seen.push(
        BacklashRule::new(MAX_TRIGGER_BP + 1, 1, SEVERITY_BASE_MILLI)
            .unwrap_err()
            .code(),
    );

    let rule = always_fire(10);
    let mut state = BacklashState::new();
    let event = state.evaluate(&rule, 1, 1, 100).expect("首次").event();
    let event = event.expect("触发");
    state.record(&rule, &event).expect("入账");
    seen.push(state.evaluate(&rule, 1, 1, 105).unwrap_err().code());
    seen.push(state.evaluate(&rule, 1, 1, 99).unwrap_err().code());

    assert_all_codes_reachable("backlash_", &seen, &BacklashErrorCode::ALL);
}
