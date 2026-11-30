//! 市场开设规则（CAP-044）。
//!
//! 在它之前，"有没有市场"从来不是被谁决定的事实：某个地点第一次收到任何流量（收成、运进
//! 的粮、加工投入）时，[`crate::applier`] 在落 [`crate::change::Mutation::SetGoodStock`]
//! 的过程中顺手 `or_insert_with` 出一个 [`crate::state::Market`]。于是市场的存在是投递的
//! 副作用——有粮的地方自动有市场，没粮的地方永远没有，也没有任何一条记录说"这里为什么要
//! 有市场"。
//!
//! 这里把制度那一半单独拿出来：一个地点**够不够格**挂牌，由一个纯函数判定，阈值是常量，
//! 结果经 [`crate::change::Mutation::OpenMarket`] 落库，并在编年史里留一条
//! [`EVENT_KIND_MARKET_OPENED`]。账本仍然可以在挂牌之前就存在（粮仓先有粮），但"这是一个
//! 市场"从此只有一个来源。
//!
//! 判据只有两条，都是已提交状态里的事实，不看 tick、不看随机数、不看遍历顺序：
//!
//! 1. 这块地养得起人：[`crate::state::Location::food_capacity`] 至少
//!    [`CHARTER_MIN_FOOD_CAPACITY`]（按
//!    [`crate::systems::population_system::GRAIN_CAPACITY_PER_RESIDENT`] 折算是
//!    [`CHARTER_MIN_RESIDENTS`] 个居民的承载）；
//! 2. 这块地上确实有人：[`crate::society::population_at`] 至少 [`CHARTER_MIN_RESIDENTS`]。
//!
//! 两条都满足才挂牌。门槛故意定得低（一个小村落就够）：市场是"有人烟的地方就有交换"的
//! 制度，不是给大城特批的特权。

use world_domain::{EntityId, Grams, Payload, Tick};

use crate::state::WorldState;

/// 一个地点至少要有的居民数，才够开一个市场。
///
/// 四口人：比 [`crate::population_system`] 的 `BREEDING_RESIDENTS`（2，一对）多一倍，因为
/// 集市要有买有卖，一对人自己跟自己换不成市。
pub const CHARTER_MIN_RESIDENTS: u32 = 4;

/// 一个地点至少要有的年产量（公斤），才够开一个市场。
///
/// `292` = [`CHARTER_MIN_RESIDENTS`]（4）× 73 公斤/居民（见
/// [`crate::systems::population_system::GRAIN_CAPACITY_PER_RESIDENT`]，一人一年的口粮）：
/// 门槛与人口门槛是同一件事的两种算法，所以一块「养不起四口人」的地即便暂时站着四口人也不
/// 挂牌——那样的集市只会是个过路驿站。
///
/// # 1:1 重标（R10）
///
/// 旧值 64 是「4 个居民 × 16 克」，属于 `food_capacity` 还叫「两天产量」的年代。R10 把字段
/// 语义统一成**年产量**之后，门槛按同一把尺子重算：4 × 0.2 公斤/日 × 365 日 = 292 公斤。
/// 判定结果与重标前逐地点相同——改的是单位，不是门槛。
pub const CHARTER_MIN_FOOD_CAPACITY: Grams = Grams::new(292);

/// 市场开张事件的事件类型。
pub const EVENT_KIND_MARKET_OPENED: &str = "trade.market_opened";

/// 市场开张事件的载荷长度：`tick(8) residents(4) food_capacity(8)`。
///
/// 定长、小端、可解码（见 [`decode_market_opened`]）：编年史要能被离线读者反解出"这一刻
/// 这块地上有多少人、能养多少人"，否则"为什么这时候开张"就只剩一个地点 id。
pub const MARKET_OPENED_PAYLOAD_LEN: usize = 20;

/// 判定 `location` 这一刻该不该挂牌。
///
/// 纯函数：同一个已提交状态永远给出同一个答案。三条否决按"便宜且确定"的顺序排列，
/// 任何一条不满足就返回 `false`：
///
/// - 这个地点不存在（不该发生，但纯函数不 panic）；
/// - 它已经有牌（[`crate::state::Market::chartered_at`] 是 `Some`）——挂牌是幂等的，
///   一个地点一生只开张一次；
/// - 承载或人口不到门槛。
///
/// 注意这里的"已有牌"读的是 [`crate::state::Market::chartered_at`]，**不是**"账本存不存在"：
/// 账本可以因为没有挂牌的市场先攒着粮，那不算开张。
pub fn should_charter(state: &WorldState, location: EntityId) -> bool {
    let Some(entry) = state.physical.locations.get(&location) else {
        return false;
    };
    if state
        .economy
        .markets
        .get(&location)
        .is_some_and(|market| market.chartered_at.is_some())
    {
        return false;
    }
    if entry.food_capacity < CHARTER_MIN_FOOD_CAPACITY {
        return false;
    }
    crate::society::population_at(state, location) >= CHARTER_MIN_RESIDENTS
}

/// 编码一条市场开张事件的载荷，定长 [`MARKET_OPENED_PAYLOAD_LEN`] 字节。
#[must_use]
pub fn encode_market_opened(tick: Tick, residents: u32, food_capacity: Grams) -> Payload {
    let mut payload = Vec::with_capacity(MARKET_OPENED_PAYLOAD_LEN);
    payload.extend_from_slice(&tick.get().to_le_bytes());
    payload.extend_from_slice(&residents.to_le_bytes());
    payload.extend_from_slice(&food_capacity.get().to_le_bytes());
    Payload::new(payload)
}

/// 反解一条市场开张事件的载荷；长度不对就返回 `None`。
///
/// 返回 `(挂牌的 tick, 当时的人口, 当时的承载)`。解码失败不是"尽力而为"：载荷是本仓自己写
/// 的定长格式，读出一个别的长度只能是版本错配，所以 `None` 而不是猜。
#[must_use]
pub fn decode_market_opened(payload: &Payload) -> Option<(Tick, u32, Grams)> {
    let bytes = payload.as_bytes();
    if bytes.len() != MARKET_OPENED_PAYLOAD_LEN {
        return None;
    }
    let tick = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let residents = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let food_capacity = i64::from_le_bytes(bytes[12..20].try_into().ok()?);
    Some((Tick::new(tick), residents, Grams::new(food_capacity)))
}

#[cfg(test)]
mod tests {
    use world_domain::EntityKind;

    use super::*;
    use crate::state::{Being, Location, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location(counter: u128) -> EntityId {
        id(EntityKind::Location, counter)
    }

    /// 一个只有一个地点的世界，地点承载 `capacity` 克，站着 `residents` 个活人。
    fn world(capacity: i64, residents: u32) -> WorldState {
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(5);
        state.physical.primary_planet = Some(id(EntityKind::Planet, 1));
        let region = id(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "R".to_owned(),
                climate_code: 0,
                food_capacity: Grams::new(capacity),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location(1),
            Location {
                id: location(1),
                region,
                name: "L".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(capacity),
                regen_per_tick: Grams::ZERO,
            },
        );
        for index in 0..residents {
            let being = id(EntityKind::Being, u128::from(index) + 1);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("b{index}"),
                    location: location(1),
                    hunger: world_domain::BasisPoints::ZERO,
                    energy: world_domain::BasisPoints::ZERO,
                    alive: true,
                },
            );
        }
        state
    }

    #[test]
    fn a_place_that_meets_both_thresholds_is_chartered() {
        // 恰好等于两个门槛也算达标（`>=`，不是 `>`）：门槛写的是"至少"。
        let state = world(CHARTER_MIN_FOOD_CAPACITY.get(), CHARTER_MIN_RESIDENTS);
        assert!(
            should_charter(&state, location(1)),
            "a place at both thresholds must be chartered"
        );
    }

    #[test]
    fn a_place_with_too_few_residents_is_not_chartered() {
        let state = world(1_000, CHARTER_MIN_RESIDENTS - 1);
        assert!(
            !should_charter(&state, location(1)),
            "one resident short of the threshold must not be chartered"
        );
    }

    #[test]
    fn a_place_that_cannot_feed_its_residents_is_not_chartered() {
        // 人够了、地不够：过路驿站不是集市。
        let state = world(
            CHARTER_MIN_FOOD_CAPACITY.get() - 1,
            CHARTER_MIN_RESIDENTS + 10,
        );
        assert!(
            !should_charter(&state, location(1)),
            "a place that cannot feed the threshold must not be chartered"
        );
    }

    #[test]
    fn a_place_already_chartered_is_never_chartered_again() {
        let mut state = world(1_000, 10);
        assert!(should_charter(&state, location(1)));
        state
            .economy
            .markets
            .entry(location(1))
            .or_insert_with(|| crate::state::Market::new(location(1)))
            .chartered_at = Some(Tick::new(5));
        assert!(
            !should_charter(&state, location(1)),
            "a chartered place must not be chartered a second time"
        );
    }

    #[test]
    fn a_place_with_a_ledger_but_no_charter_is_still_charterable() {
        // 账本存在 ≠ 已挂牌：粮仓先有粮，制度后来。
        let mut state = world(1_000, 10);
        state
            .economy
            .markets
            .insert(location(1), crate::state::Market::new(location(1)));
        assert!(
            should_charter(&state, location(1)),
            "holding grain is not the same as being a market"
        );
    }

    #[test]
    fn an_unknown_location_is_not_chartered() {
        let state = world(1_000, 10);
        assert!(
            !should_charter(&state, location(9)),
            "no location, no charter"
        );
    }

    #[test]
    fn the_rule_reads_no_clock() {
        // 同一份地、同样的人，把 tick 推到很后面，答案不变：判据里没有时间。
        let state = world(1_000, 10);
        let mut later = state.clone();
        later.meta.tick = Tick::new(9_999);
        assert_eq!(
            should_charter(&state, location(1)),
            should_charter(&later, location(1))
        );
    }

    #[test]
    fn the_market_opened_payload_round_trips() {
        let payload = encode_market_opened(Tick::new(17), 42, Grams::new(640));
        assert_eq!(payload.len(), MARKET_OPENED_PAYLOAD_LEN);
        assert_eq!(
            decode_market_opened(&payload),
            Some((Tick::new(17), 42, Grams::new(640)))
        );
    }

    #[test]
    fn a_payload_of_the_wrong_length_does_not_decode() {
        assert_eq!(
            decode_market_opened(&Payload::new(vec![0_u8; MARKET_OPENED_PAYLOAD_LEN - 1])),
            None
        );
        assert_eq!(
            decode_market_opened(&Payload::new(vec![0_u8; MARKET_OPENED_PAYLOAD_LEN + 1])),
            None
        );
    }
}
