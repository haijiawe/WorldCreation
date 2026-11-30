//! 环境退化：区域在极端天气或灾难之后承载的缓慢损伤，
//! 以及它因无人打扰而获得的恢复。
//!
//! 退化不是 [`crate::state::Region`] 的字段：它是从 `nature.*`
//! 事件日志折叠出来的。degrade 事件做加法，recover 事件做减法，折叠夹取到
//! `0..=100`。这带来两个值得点明的后果：
//!
//! * 该程度总能由已记录的事件解释，因此折叠里的 bug 在
//!   日志中可见，而不会藏在一个无人能审计的数字里；
//! * 恢复只会移除已记录的东西，因此区域永远不可能“恢复”到零以下，
//!   事件回放也无法凭空造出从未发生过的退化。

use world_domain::EntityId;

use crate::state::WorldState;

use super::{
    EVENT_KIND_ENVIRONMENT_DEGRADE, EVENT_KIND_ENVIRONMENT_RECOVER, PayloadReader, day_index,
    recent_events,
};

/// 区域可达到的最严重退化。
pub const DEGRADATION_MAX: u8 = 100;

/// 一个极端天气日所添加的退化。
///
/// 二十个极端日会彻底抹去一个区域，因此糟糕的十年能被感受到，糟糕的一周
/// survivable.
pub const DEGRADE_PER_EXTREME_WEATHER: u8 = 5;

/// 每一点灾难烈度所添加的退化：烈度为十的灾难会添加一百，
/// 即彻底毁灭。
pub const DEGRADE_PER_DISASTER_MAGNITUDE: u8 = 10;

/// 区域内某物种灭绝时所添加的退化。
pub const DEGRADE_PER_EXTINCTION: u8 = 15;

/// 每个闲置日所移除的退化。
pub const RECOVER_PER_DAY: u8 = 2;

/// 在恢复开始之前，必须经过多少天不再受损。
///
/// 旧引擎使用三十个游戏日。它长到让玩家注意到停顿，
/// 又短到让满目疮痍的区域不至于永久如此。
pub const RECOVER_INACTIVITY_DAYS: u64 = 30;

/// 每个退化点造成的产出惩罚，按基点：每一点损失百分之一。
pub const OUTPUT_PENALTY_BP_PER_POINT: i32 = 100;

/// 区域承载的退化，从事件日志折叠得出。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionEnvironment {
    /// 区域退化的程度，`0..=100`。
    pub degradation: u8,
    /// 最近一次 degrade 事件落地的日期（若其仍在扫描窗口内）。
    pub last_degradation_day: Option<u64>,
}

/// 把原始退化值夹取到可表示范围内。
#[must_use]
pub fn clamp_degradation(value: i32) -> u8 {
    if value <= 0 {
        0
    } else if value >= i32::from(DEGRADATION_MAX) {
        DEGRADATION_MAX
    } else {
        u8::try_from(value).unwrap_or(DEGRADATION_MAX)
    }
}

/// 施加一次损伤步进，在最大值处饱和。
#[must_use]
pub fn next_degradation(current: u8, delta: u8) -> u8 {
    clamp_degradation(i32::from(current) + i32::from(delta))
}

/// 施加一天的恢复，在零处饱和。
#[must_use]
pub fn recover_degradation(current: u8) -> u8 {
    clamp_degradation(i32::from(current) - i32::from(RECOVER_PER_DAY))
}

/// 某退化程度所隐含的收获乘数，按基点。
///
/// 退化为零时是一万整；为一百时为零，因此死去的区域
/// 什么也不长。构造上单调，这正是让测试可以断言该不等式
/// 而不必钉住一张表的原因。
#[must_use]
pub fn output_modifier_bp(degradation: u8) -> i32 {
    let penalty = i32::from(degradation).saturating_mul(OUTPUT_PENALTY_BP_PER_POINT);
    (super::FULL_SCALE_BP - penalty).max(0)
}

/// 区域安静足够久、可以开始愈合时返回 `true`。
///
/// 从未受损的区域返回 `false`：恢复是对损伤的响应，而不是
/// 每个区域都身处的一种状态。
#[must_use]
pub fn should_recover(current_day: u64, last_degradation_day: Option<u64>) -> bool {
    match last_degradation_day {
        Some(day) => current_day.saturating_sub(day) >= RECOVER_INACTIVITY_DAYS,
        None => false,
    }
}

/// 从近期事件日志中折叠出某区域的退化。
///
/// 对扫描窗口做一次反向遍历：最新事件在前，累加 degrade 增量、
/// 减去 recover 数量。因为折叠是求和，同类事件中两者的顺序
/// 无关紧要，且夹取只在末尾应用一次，因此中间值不会
/// 丢失信息。
#[must_use]
pub fn region_environment(state: &WorldState, region: EntityId) -> RegionEnvironment {
    let mut net: i32 = 0;
    let mut last_degradation_day = None;
    for event in recent_events(state) {
        if event.subject() != region {
            continue;
        }
        let kind = event.kind().as_str();
        let mut reader = PayloadReader::new(event.payload());
        if kind == EVENT_KIND_ENVIRONMENT_DEGRADE {
            let Some(delta) = reader.u8() else { continue };
            let day = reader.u64();
            net += i32::from(delta);
            if last_degradation_day.is_none() {
                last_degradation_day = day;
            }
        } else if kind == EVENT_KIND_ENVIRONMENT_RECOVER {
            let Some(amount) = reader.u8() else { continue };
            net -= i32::from(amount);
        }
    }
    RegionEnvironment {
        degradation: clamp_degradation(net),
        last_degradation_day,
    }
}

/// degrade 事件的 payload：先增量，后绝对日。
#[must_use]
pub fn degrade_payload(delta: u8, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(9);
    payload.push(delta);
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// recover 事件的 payload：先移除量，后绝对日。
#[must_use]
pub fn recover_payload(amount: u8, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(9);
    payload.push(amount);
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// 事件 payload 记录的日索引；payload 过短时返回 `None`。
#[must_use]
pub fn payload_day(payload: &world_domain::Payload) -> Option<u64> {
    let mut reader = PayloadReader::new(payload);
    reader.u8()?;
    reader.u64()
}

/// 从时钟与 tick 读取区域最后一次受损的日期。
///
/// 一层薄包装，使调用方无需重复时钟查询或其错误处理。
#[must_use]
pub fn current_day(state: &WorldState, tick: world_domain::Tick) -> Option<u64> {
    day_index(&state.meta.clock, tick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::state::{Region, WorldState};
    use world_domain::{EntityId, EntityKind, Grams, KindId, Tick};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region(state: &mut WorldState) -> EntityId {
        let region = id(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(600),
                x: 0,
                y: 0,
            },
        );
        region
    }

    fn push(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let draft = EventDraft::new(
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_world_system::SYSTEM_ID),
            subject,
        )
        .with_payload(world_domain::Payload::new(payload));
        append(state, Tick::new(0), &draft).expect("append");
    }

    #[test]
    fn degradation_saturates_and_never_wraps() {
        assert_eq!(next_degradation(0, 5), 5);
        assert_eq!(next_degradation(99, 5), DEGRADATION_MAX);
        assert_eq!(next_degradation(DEGRADATION_MAX, 5), DEGRADATION_MAX);
        assert_eq!(clamp_degradation(-40), 0);
        assert_eq!(clamp_degradation(1_000), DEGRADATION_MAX);
    }

    #[test]
    fn output_falls_by_one_percent_per_point() {
        assert_eq!(output_modifier_bp(0), 10_000);
        assert_eq!(output_modifier_bp(1), 9_900);
        assert_eq!(output_modifier_bp(50), 5_000);
        assert_eq!(output_modifier_bp(99), 100);
        assert_eq!(output_modifier_bp(100), 0);
        // 单调：更多损伤绝不会产出更多产量。
        let mut previous = output_modifier_bp(0);
        for level in 1..=DEGRADATION_MAX {
            let next = output_modifier_bp(level);
            assert!(next <= previous, "level {level} broke monotonicity");
            previous = next;
        }
    }

    #[test]
    fn recovery_waits_for_the_quiet_period() {
        assert!(!should_recover(100, None));
        assert!(!should_recover(129, Some(100)));
        assert!(should_recover(130, Some(100)));
        assert!(should_recover(500, Some(100)));
        // 倒退的时钟永远不会启动恢复。
        assert!(!should_recover(50, Some(100)));
    }

    #[test]
    fn recovery_steps_down_two_points_at_a_time() {
        assert_eq!(recover_degradation(0), 0);
        assert_eq!(recover_degradation(1), 0);
        assert_eq!(recover_degradation(2), 0);
        assert_eq!(recover_degradation(50), 48);
        assert_eq!(recover_degradation(DEGRADATION_MAX), 98);
    }

    #[test]
    fn a_region_folds_its_own_events_only() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        let south = id(EntityKind::Region, 2);
        state.physical.regions.insert(
            south,
            Region {
                id: south,
                name: "south".to_owned(),
                climate_code: 3,
                food_capacity: Grams::new(300),
                x: 0,
                y: 0,
            },
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(5, 10),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            south,
            degrade_payload(40, 10),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(5, 11),
        );

        let north_env = region_environment(&state, north);
        assert_eq!(north_env.degradation, 10);
        assert_eq!(north_env.last_degradation_day, Some(11));
        let south_env = region_environment(&state, south);
        assert_eq!(south_env.degradation, 40);
        assert_eq!(south_env.last_degradation_day, Some(10));
    }

    #[test]
    fn recovery_subtracts_from_the_recorded_damage() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(30, 1),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_RECOVER,
            north,
            recover_payload(2, 40),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_RECOVER,
            north,
            recover_payload(2, 41),
        );
        assert_eq!(region_environment(&state, north).degradation, 26);
        // 恢复不会重置最后受损日：安静期是从
        // 损伤起算，而不是从愈合起算。
        assert_eq!(
            region_environment(&state, north).last_degradation_day,
            Some(1)
        );
    }

    #[test]
    fn healing_more_than_the_damage_never_goes_negative() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(4, 1),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_RECOVER,
            north,
            recover_payload(50, 40),
        );
        assert_eq!(region_environment(&state, north).degradation, 0);
    }

    #[test]
    fn a_malformed_payload_is_ignored_instead_of_panicking() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            Vec::new(),
        );
        assert_eq!(region_environment(&state, north).degradation, 0);
        assert_eq!(payload_day(&world_domain::Payload::new(Vec::new())), None);
    }

    #[test]
    fn the_payload_round_trips_its_day() {
        let payload = world_domain::Payload::new(degrade_payload(7, 123_456));
        assert_eq!(payload_day(&payload), Some(123_456));
        assert_eq!(payload.as_bytes()[0], 7);
        assert_eq!(payload.as_bytes().len(), 9);
    }
}
