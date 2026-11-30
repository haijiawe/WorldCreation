//! 灾害与瘟疫：什么能袭击一个区域、有多重、持续多久，以及——让整件事可测试的那条规则——
//! 同一场袭击不可能发生两次。
//!
//! 灾害的存续时间不是一个被存储的对象。它由自身 start 与 recovered
//! 事件推导：一个 start 事件若没有更晚的 recovered 事件，就是一场运行中的灾害，其结束日
//! 为 `start_day + duration_days(magnitude)`。由此产生两个推论，二者都由
//! tests:
//!
//! * **幂等性。** 在发出 start 之前，系统会查询 [`has_active_disaster`]，它
//!   看到未闭合的 start 并拒绝，因此一个区域不可能被同一场灾害击中两次。
//! * **生命周期。** 已过结束日的运行中事件只能被闭合一次，因为
//!   recovered 事件本身就是“闭合已发生过”的证明。

use std::collections::BTreeMap;

use world_domain::EntityId;

use crate::state::WorldState;

use super::geography::{Terrain, terrain};
use super::{
    EVENT_KIND_DISASTER_RECOVERED, EVENT_KIND_DISASTER_START, EVENT_KIND_PLAGUE_RECOVERED,
    EVENT_KIND_PLAGUE_START, EVENT_SCAN_WINDOW, PayloadReader,
};

/// 一种灾害类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisasterKind {
    /// 地震：任何地方，无地形要求。
    Earthquake,
    /// 火山喷发：仅山地与火山地形。
    Volcano,
    /// 海啸：仅沿海区域。
    Tsunami,
    /// 台风：沿海区域，夏季与秋季。
    Typhoon,
    /// 洪水：低洼、潮湿的地形，春季与夏季。
    Flood,
    /// 陨石撞击：任何地方，极其罕见。
    Meteor,
}

impl DisasterKind {
    /// 所有类型，按 code 顺序。
    pub const ALL: [Self; 6] = [
        Self::Earthquake,
        Self::Volcano,
        Self::Tsunami,
        Self::Typhoon,
        Self::Flood,
        Self::Meteor,
    ];

    /// 共有多少种类型。
    pub const COUNT: usize = Self::ALL.len();

    /// 该类型的稳定 code。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Earthquake => 0,
            Self::Volcano => 1,
            Self::Tsunami => 2,
            Self::Typhoon => 3,
            Self::Flood => 4,
            Self::Meteor => 5,
        }
    }

    /// 该类型的稳定拼写。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Earthquake => "earthquake",
            Self::Volcano => "volcano",
            Self::Tsunami => "tsunami",
            Self::Typhoon => "typhoon",
            Self::Flood => "flood",
            Self::Meteor => "meteor",
        }
    }

    /// 按 code 查找一种类型。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Earthquake),
            1 => Some(Self::Volcano),
            2 => Some(Self::Tsunami),
            3 => Some(Self::Typhoon),
            4 => Some(Self::Flood),
            5 => Some(Self::Meteor),
            _ => None,
        }
    }
}

/// 在某一天被掷骰时各灾害类型的概率，单位为基点。
///
/// 按 [`DisasterKind::code`] 索引。台风与洪水是常见灾害，陨石是
/// 罕见的那一个：外太空不在乎地形，因此陨石在任何地方都合法，但几乎
/// 从不发生。
pub const DISASTER_PROBABILITY_BP: [i32; DisasterKind::COUNT] = [30, 50, 40, 200, 300, 5];

/// 灾害能掷出的最高强度。
pub const MAGNITUDE_MAX: u8 = 10;

/// 低于该强度，灾害甚至不值得一条编年史记录。
pub const CHRONICLE_MAGNITUDE_THRESHOLD: u8 = 5;

/// 灾害达到该强度即成为灾难。
pub const CATASTROPHE_MAGNITUDE_THRESHOLD: u8 = 7;

/// 每个强度点对应的活跃天数。
pub const DURATION_DAYS_PER_MAGNITUDE: u64 = 10;

/// 灾害结束后一个区域用于恢复的天数。
pub const RECOVERY_DAYS: u64 = 90;

/// 每个强度点造成的人口损失，单位为基点。
pub const POPULATION_LOSS_PER_MAGNITUDE_BP: i32 = 500;

/// 人口损失上限，单位为基点：一个区域一半的 beings。
pub const POPULATION_LOSS_CAP_BP: i32 = 5_000;

/// 每个强度点造成的产出损失，单位为基点。
pub const OUTPUT_LOSS_PER_MAGNITUDE_BP: i32 = 500;

/// 灾害留给区域产出修正量的下限，单位为基点。
pub const OUTPUT_MODIFIER_FLOOR_BP: i32 = 5_000;

/// 每个强度点造成的环境退化。
pub const DEGRADATION_PER_MAGNITUDE: u8 = 10;

/// 瘟疫持续时间，单位为天。
pub const PLAGUE_DURATION_DAYS: u64 = 6;

/// 在掷骰日瘟疫爆发的概率，单位为基点。
pub const PLAGUE_BASE_TRIGGER_BP: i32 = 1_500;

/// 暴露的 being 被感染的概率，单位为基点。
pub const PLAGUE_INFECTION_BP: i32 = 2_500;

/// 瘟疫传播到相邻区域的概率，单位为基点。
pub const PLAGUE_SPREAD_BP: i32 = 1_200;

/// 瘟疫施加于某 being 的死亡概率倍数，以基础概率的基点表示。
pub const PLAGUE_DEATH_MULTIPLIER_BP: i32 = 2_500;

/// 高于该 being 数量瘟疫才能真正扎根。
pub const PLAGUE_DENSITY_THRESHOLD: usize = 20;

/// 一场运行中的灾害，由事件日志折叠而来。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisasterRecord {
    /// 灾害的类型。
    pub kind: DisasterKind,
    /// 它袭击的区域。
    pub region: EntityId,
    /// 袭击强度，`1..=10`。
    pub magnitude: u8,
    /// 开始的绝对日。
    pub start_day: u64,
    /// 不再活跃的绝对日。
    pub end_day: u64,
}

impl DisasterRecord {
    /// 当该灾害在 `day` 当天仍在运行时返回 `true`。
    #[must_use]
    pub const fn is_active(self, day: u64) -> bool {
        day < self.end_day
    }

    /// 当区域在灾害之后处于恢复期时返回 `true`。
    ///
    /// 恢复从灾害结束时开始，持续 [`RECOVERY_DAYS`]，因此两个窗口
    /// 互不相交，不存在某天区域既被袭击又在恢复。
    #[must_use]
    pub const fn is_recovering(self, day: u64) -> bool {
        day >= self.end_day && day < self.end_day.saturating_add(RECOVERY_DAYS)
    }

    /// 当区域已过恢复窗口时返回 `true`。
    #[must_use]
    pub const fn is_past(self, day: u64) -> bool {
        day >= self.end_day.saturating_add(RECOVERY_DAYS)
    }
}

/// 由一次抽样掷出强度：总是 `1..=10`，每档十分之一。
#[must_use]
pub fn roll_magnitude(roll: u32) -> u8 {
    let raw = u8::try_from(roll % u32::from(MAGNITUDE_MAX)).unwrap_or(0);
    raw.saturating_add(1).min(MAGNITUDE_MAX)
}

/// 该强度的灾害持续多少天。
#[must_use]
pub fn duration_days(magnitude: u8) -> u64 {
    u64::from(magnitude.clamp(1, MAGNITUDE_MAX)).saturating_mul(DURATION_DAYS_PER_MAGNITUDE)
}

/// 损失的人口比例，单位为基点，上限为一半。
#[must_use]
pub fn population_loss_bp(magnitude: u8) -> i32 {
    i32::from(magnitude.clamp(0, MAGNITUDE_MAX))
        .saturating_mul(POPULATION_LOSS_PER_MAGNITUDE_BP)
        .min(POPULATION_LOSS_CAP_BP)
}

/// 灾害运行期间区域保留的产出修正量，单位为基点。
#[must_use]
pub fn output_modifier_bp(magnitude: u8) -> i32 {
    (super::FULL_SCALE_BP
        - i32::from(magnitude.clamp(0, MAGNITUDE_MAX)).saturating_mul(OUTPUT_LOSS_PER_MAGNITUDE_BP))
    .max(OUTPUT_MODIFIER_FLOOR_BP)
}

/// 灾害增加的环境退化。
#[must_use]
pub fn degradation_delta(magnitude: u8) -> u8 {
    u8::try_from(
        i32::from(magnitude.clamp(0, MAGNITUDE_MAX))
            .saturating_mul(i32::from(DEGRADATION_PER_MAGNITUDE)),
    )
    .unwrap_or(100)
    .min(super::environment::DEGRADATION_MAX)
}

/// 当该强度的灾害算作灾难时返回 `true`。
#[must_use]
pub const fn is_catastrophe(magnitude: u8) -> bool {
    magnitude >= CATASTROPHE_MAGNITUDE_THRESHOLD
}

/// 当该强度的灾害值得一条编年史记录时返回 `true`。
#[must_use]
pub const fn is_chronicle_worthy(magnitude: u8) -> bool {
    magnitude >= CHRONICLE_MAGNITUDE_THRESHOLD
}

/// 当某种灾害类型被允许袭击该地形与季节时返回 `true`。
///
/// 这是让地理产生意义的闸门：沼泽中的火山或冬季的台风
/// 不是不太可能，而是不可能。
#[must_use]
pub fn gate(kind: DisasterKind, terrain: Terrain, season: usize, has_coast: bool) -> bool {
    let summer_or_autumn = season == 1 || season == 2;
    let spring_or_summer = season == 0 || season == 1;
    match kind {
        DisasterKind::Earthquake | DisasterKind::Meteor => true,
        DisasterKind::Volcano => terrain.erupts(),
        DisasterKind::Tsunami => has_coast,
        DisasterKind::Typhoon => has_coast && summer_or_autumn,
        DisasterKind::Flood => terrain.floods() && spring_or_summer,
    }
}

/// 灾害 start 事件的 payload。
#[must_use]
pub fn disaster_payload(
    kind: DisasterKind,
    magnitude: u8,
    start_day: u64,
    end_day: u64,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(18);
    payload.push(kind.code());
    payload.push(magnitude);
    payload.extend_from_slice(&start_day.to_le_bytes());
    payload.extend_from_slice(&end_day.to_le_bytes());
    payload
}

/// 把灾害 start payload 读回来。
#[must_use]
pub fn read_disaster_payload(
    payload: &world_domain::Payload,
    region: EntityId,
) -> Option<DisasterRecord> {
    let mut reader = PayloadReader::new(payload);
    let kind = DisasterKind::from_code(reader.u8()?)?;
    let magnitude = reader.u8()?;
    let start_day = reader.u64()?;
    let end_day = reader.u64()?;
    Some(DisasterRecord {
        kind,
        region,
        magnitude,
        start_day,
        end_day,
    })
}

/// 世界中运行中的灾害，由事件日志折叠而来。
///
/// 每个区域至多一条记录。一个其连续段已被 recovered 事件闭合的 start 不算
/// 运行中，而在区域已被袭击时到达的 start 会被忽略：站得住的记录
/// 是开放连续段的第一个 start。
#[must_use]
pub fn active_disasters(state: &WorldState) -> Vec<DisasterRecord> {
    // 日志以每区域状态机的形式从最旧开始折叠。方向很重要：start 仅在区域
    // 空闲时才被接受，因此一个连续段的第一个 start 才是站得住的记录，
    // 重复的 start 无法改变其强度、开始日或结束日。recovered 事件
    // 把区域送回空闲，这正是让 *下一场* 灾害能够开始、同时使
    // 重复 start 保持惰性的原因。若改为从最新开始折叠，重复的就会胜出，
    // 而那正是本规则要防止的非幂等行为。
    let events = &state.narrative.events;
    let first = events.len().saturating_sub(EVENT_SCAN_WINDOW);
    let mut running: BTreeMap<EntityId, DisasterRecord> = BTreeMap::new();
    for event in &events[first..] {
        let subject = event.subject();
        let kind = event.kind().as_str();
        if kind == EVENT_KIND_DISASTER_RECOVERED {
            running.remove(&subject);
        } else if kind == EVENT_KIND_DISASTER_START
            && !running.contains_key(&subject)
            && let Some(record) = read_disaster_payload(event.payload(), subject)
        {
            let _ = running.insert(subject, record);
        }
    }
    running.into_values().collect()
}

/// 当某区域当前正被灾害袭击时返回 `true`。
///
/// 这是幂等性闸门：遵守它的调用方无法发出第二个 start，因为
/// 上述折叠在未闭合的 start 存续期间会一直报告它。
#[must_use]
pub fn has_active_disaster(state: &WorldState, region: EntityId) -> bool {
    active_disasters(state)
        .iter()
        .any(|record| record.region == region)
}

/// 某区域运行中的灾害（若有）。
#[must_use]
pub fn active_disaster_in(state: &WorldState, region: EntityId) -> Option<DisasterRecord> {
    active_disasters(state)
        .into_iter()
        .find(|record| record.region == region)
}

/// 当一场运行中的灾害已超过其持续时间、可以被闭合时返回 `true`。
///
/// 闭合与“是否活跃”分开，因为闭合是一个决定（发出 recovered
/// 事件），而活跃检查是一个事实。
#[must_use]
pub fn is_due_for_recovery(record: DisasterRecord, day: u64) -> bool {
    day >= record.end_day
}

/// 瘟疫 start 事件的 payload：开始日与结束日。
#[must_use]
pub fn plague_payload(start_day: u64, end_day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(16);
    payload.extend_from_slice(&start_day.to_le_bytes());
    payload.extend_from_slice(&end_day.to_le_bytes());
    payload
}

/// 读取瘟疫 payload。
#[must_use]
pub fn read_plague_payload(payload: &world_domain::Payload) -> Option<(u64, u64)> {
    let mut reader = PayloadReader::new(payload);
    let start = reader.u64()?;
    let end = reader.u64()?;
    Some((start, end))
}

/// 某区域运行中的瘟疫（若有）：其开始日与结束日。
///
/// 以与 [`active_disasters`] 相同的状态机从最旧开始折叠：已在运行的瘟疫
/// 会忽略重复的 start，而 recovered 事件把区域送回空闲，
/// 使下一次爆发能够开始。
#[must_use]
pub fn plague_record(state: &WorldState, region: EntityId) -> Option<(u64, u64)> {
    let events = &state.narrative.events;
    let first = events.len().saturating_sub(EVENT_SCAN_WINDOW);
    let mut running: Option<(u64, u64)> = None;
    for event in &events[first..] {
        if event.subject() != region {
            continue;
        }
        match event.kind().as_str() {
            EVENT_KIND_PLAGUE_RECOVERED => running = None,
            EVENT_KIND_PLAGUE_START if running.is_none() => {
                running = read_plague_payload(event.payload());
            }
            _ => {}
        }
    }
    running
}

/// 当某区域有瘟疫在运行时返回 `true`。
#[must_use]
pub fn plague_active(state: &WorldState, region: EntityId) -> bool {
    plague_record(state, region).is_some()
}

/// 当瘟疫已走完病程、可以被闭合时返回 `true`。
#[must_use]
pub fn plague_due_for_recovery(state: &WorldState, region: EntityId, day: u64) -> bool {
    plague_record(state, region).is_some_and(|(_start, end)| day >= end)
}
/// 给定当地密度与当日抽样，瘟疫爆发的概率。
///
/// 密度为此事件设闸：beings 太少、无法维持的区域不会爆发瘟疫，
/// 这正是让瘟疫不至于沦为纯随机灯光秀的原因。
#[must_use]
pub fn plague_trigger_bp(regional_beings: usize, roll_bp: i32) -> Option<usize> {
    if regional_beings < PLAGUE_DENSITY_THRESHOLD {
        return None;
    }
    if roll_bp < PLAGUE_BASE_TRIGGER_BP {
        Some(0)
    } else {
        None
    }
}

/// 灾害将要袭击的地形，供只有区域的调用方使用。
#[must_use]
pub fn disaster_terrain(state: &WorldState, region: EntityId) -> Terrain {
    terrain(state, region)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::state::{Region, WorldState};

    use world_domain::{EntityKind, Grams, KindId, Payload, Tick};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 3;
        for counter in 1..=2u128 {
            let region = id(EntityKind::Region, counter);
            state.physical.regions.insert(
                region,
                Region {
                    id: region,
                    name: format!("region-{counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(500),
                    x: 0,
                    y: 0,
                },
            );
        }
        state
    }

    fn push(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let draft = EventDraft::new(
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_life_system::SYSTEM_ID),
            subject,
        )
        .with_payload(Payload::new(payload));
        append(state, Tick::new(0), &draft).expect("append");
    }

    #[test]
    fn magnitudes_are_always_in_range() {
        for roll in 0..1_000u32 {
            let magnitude = roll_magnitude(roll);
            assert!((1..=MAGNITUDE_MAX).contains(&magnitude));
        }
        // 连续十次掷骰恰好覆盖整个范围一次。
        let mut seen = [false; 11];
        for roll in 0..10u32 {
            seen[usize::from(roll_magnitude(roll))] = true;
        }
        assert!(seen[1..=10].iter().all(|value| *value));
    }

    #[test]
    fn severity_scales_and_caps() {
        assert_eq!(population_loss_bp(1), 500);
        assert_eq!(population_loss_bp(10), POPULATION_LOSS_CAP_BP);
        assert_eq!(population_loss_bp(10), 5_000);
        assert!(output_modifier_bp(10) >= OUTPUT_MODIFIER_FLOOR_BP);
        assert_eq!(output_modifier_bp(0), super::super::FULL_SCALE_BP);
        assert_eq!(degradation_delta(1), 10);
        assert_eq!(
            degradation_delta(10),
            super::super::environment::DEGRADATION_MAX
        );
        assert!(is_catastrophe(7));
        assert!(!is_catastrophe(6));
        assert!(is_chronicle_worthy(5));
        assert!(!is_chronicle_worthy(4));
        assert_eq!(duration_days(3), 30);
        assert_eq!(
            duration_days(0),
            10,
            "a zero magnitude still runs a day-set"
        );
    }

    #[test]
    fn terrain_and_season_gate_what_can_strike() {
        assert!(gate(DisasterKind::Earthquake, Terrain::Plains, 0, false));
        assert!(gate(DisasterKind::Meteor, Terrain::Swamp, 3, false));
        assert!(!gate(DisasterKind::Volcano, Terrain::Swamp, 0, false));
        assert!(gate(DisasterKind::Volcano, Terrain::Volcanic, 3, false));
        assert!(gate(DisasterKind::Volcano, Terrain::Mountains, 3, false));
        assert!(!gate(DisasterKind::Flood, Terrain::Mountains, 0, false));
        assert!(gate(DisasterKind::Flood, Terrain::Plains, 0, false));
        assert!(
            !gate(DisasterKind::Flood, Terrain::Plains, 3, false),
            "not in winter"
        );
        assert!(
            !gate(DisasterKind::Typhoon, Terrain::Plains, 1, false),
            "needs a coast"
        );
        assert!(gate(DisasterKind::Typhoon, Terrain::Coastal, 1, true));
        assert!(
            !gate(DisasterKind::Typhoon, Terrain::Coastal, 3, true),
            "not in winter"
        );
        assert!(!gate(DisasterKind::Tsunami, Terrain::Coastal, 1, false));
    }

    #[test]
    fn a_disasters_phases_are_disjoint_and_ordered() {
        let record = DisasterRecord {
            kind: DisasterKind::Flood,
            region: id(EntityKind::Region, 1),
            magnitude: 3,
            start_day: 100,
            end_day: 130,
        };
        assert!(record.is_active(100));
        assert!(record.is_active(129));
        assert!(!record.is_active(130));
        assert!(record.is_recovering(130));
        assert!(record.is_recovering(219));
        assert!(!record.is_recovering(220));
        assert!(record.is_past(220));
        assert!(!record.is_past(219));
        // 不存在某天既活跃又在恢复。
        for day in 0..400u64 {
            assert!(!(record.is_active(day) && record.is_recovering(day)));
        }
    }

    #[test]
    fn one_running_disaster_per_region_and_no_second_start() {
        let mut state = world();
        let region = id(EntityKind::Region, 1);
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Flood, 4, 10, 50),
        );
        assert!(has_active_disaster(&state, region));
        // 第二个 start 被折叠忽略：幂等性闸门看到了第一个。
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Flood, 9, 11, 101),
        );
        let active = active_disasters(&state);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].magnitude, 4);
        // 另一个区域相互独立。
        assert!(!has_active_disaster(&state, id(EntityKind::Region, 2)));
    }

    #[test]
    fn a_recovered_disaster_is_no_longer_running() {
        let mut state = world();
        let region = id(EntityKind::Region, 1);
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Earthquake, 6, 10, 70),
        );
        assert!(has_active_disaster(&state, region));
        push(
            &mut state,
            EVENT_KIND_DISASTER_RECOVERED,
            region,
            Vec::new(),
        );
        assert!(!has_active_disaster(&state, region));
        assert!(active_disasters(&state).is_empty());
        // 恢复之后可以开始新灾害：闸门针对的是正在运行的实例，
        // 而不是该区域永远如此。
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Flood, 2, 200, 220),
        );
        assert!(has_active_disaster(&state, region));
    }

    #[test]
    fn recovery_is_due_only_after_the_end_day() {
        let record = DisasterRecord {
            kind: DisasterKind::Typhoon,
            region: id(EntityKind::Region, 1),
            magnitude: 2,
            start_day: 0,
            end_day: 20,
        };
        assert!(!is_due_for_recovery(record, 19));
        assert!(is_due_for_recovery(record, 20));
        assert!(is_due_for_recovery(record, 999));
    }

    #[test]
    fn plague_needs_density_to_start() {
        assert_eq!(plague_trigger_bp(0, 0), None);
        assert_eq!(plague_trigger_bp(PLAGUE_DENSITY_THRESHOLD - 1, 0), None);
        assert_eq!(plague_trigger_bp(PLAGUE_DENSITY_THRESHOLD, 0), Some(0));
        assert_eq!(
            plague_trigger_bp(PLAGUE_DENSITY_THRESHOLD, PLAGUE_BASE_TRIGGER_BP),
            None
        );
    }

    #[test]
    fn a_plague_runs_its_course_and_closes_once() {
        let mut state = world();
        let region = id(EntityKind::Region, 1);
        push(
            &mut state,
            EVENT_KIND_PLAGUE_START,
            region,
            plague_payload(10, 16),
        );
        assert!(plague_active(&state, region));
        assert!(!plague_due_for_recovery(&state, region, 15));
        assert!(plague_due_for_recovery(&state, region, 16));
        push(&mut state, EVENT_KIND_PLAGUE_RECOVERED, region, Vec::new());
        assert!(!plague_active(&state, region));
        assert!(!plague_active(&state, id(EntityKind::Region, 2)));
    }

    #[test]
    fn payloads_round_trip() {
        let payload = Payload::new(disaster_payload(DisasterKind::Volcano, 7, 3, 73));
        let record = read_disaster_payload(&payload, id(EntityKind::Region, 1)).expect("record");
        assert_eq!(record.kind, DisasterKind::Volcano);
        assert_eq!(record.magnitude, 7);
        assert_eq!(record.start_day, 3);
        assert_eq!(record.end_day, 73);
        assert!(
            read_disaster_payload(&Payload::new(Vec::new()), id(EntityKind::Region, 1)).is_none()
        );
        assert_eq!(
            read_plague_payload(&Payload::new(plague_payload(4, 10))),
            Some((4, 10))
        );
    }

    #[test]
    fn disaster_codes_round_trip() {
        for kind in DisasterKind::ALL {
            assert_eq!(DisasterKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        assert_eq!(DisasterKind::from_code(6), None);
        assert_eq!(DisasterKind::COUNT, 6);
        assert_eq!(DISASTER_PROBABILITY_BP.len(), DisasterKind::COUNT);
    }

    #[test]
    fn every_region_has_a_terrain_to_gate_on() {
        let state = world();
        let terrain = disaster_terrain(&state, id(EntityKind::Region, 1));
        assert!(Terrain::ALL.contains(&terrain));
    }
}
