//! 种族及其迁徙：谁迁往何处、哪些物种能产生混种，以及
//! 一个生物圈在文明阶梯上爬了多远。
//!
//! 这里所有历史事实都从事件日志读回，绝不从影子副本读取。一次
//! 迁徙是一条 `nature.population.migration` 事件，携带其源区域、目标
//! 区域、移动了多少 being 以及在哪一天；一个混种是一条 `nature.species.hybrid` 事件，
//! 携带两个亲本、子代物种和日期。这正是让记录
//! 成为*可追溯*的原因：你总能通过回放日志回答「谁在何时从何处迁往何处」以及
//! 「哪两个物种产生了这一个」，而且任何簿记都不会与世界失步，
//! 因为根本没有簿记。

use world_domain::{EntityId, Grams, Payload};

use crate::state::WorldState;

use super::ecology::{biomass_of, is_known_species, shares_habitat, species_name, trophic_of};
use super::{
    EVENT_KIND_HYBRID, EVENT_KIND_MIGRATION, FULL_SCALE_BP, PayloadReader, payload_entity,
    recent_events_of,
};

/// 两个相容物种产生混种的概率，以基点表示。
pub const HYBRID_PROBABILITY_BP: i32 = 6_000;

/// 跨种族配对相对同种族配对的生育力，以基点表示。
pub const CROSS_RACE_FERTILITY_BP: i32 = 8_000;

/// 混种相对其亲本携带的资质加成，以基点表示。
pub const HYBRID_APTITUDE_BONUS_BP: i32 = 500;

/// 产生混种之前两个亲本各自所需的生物量。
pub const HYBRID_MIN_BIOMASS: Grams = Grams::new(300);

/// 最高的文明等级。
pub const CIVILIZATION_LEVEL_MAX: u8 = 5;

/// 文明等级的标签，按等级索引。
pub const CIVILIZATION_LABELS: [&str; 6] = [
    "savage",
    "tribal",
    "civilized",
    "advanced",
    "golden",
    "transcendent",
];

/// 一次迁徙移动的 being 数下限。
pub const MIGRATION_MIN_BEINGS: u32 = 10;

/// 一次迁徙移动的 being 数上限。
pub const MIGRATION_MAX_BEINGS: u32 = 100;

/// 种群开始迁徙时的压力，以基点表示。
pub const MIGRATION_PRESSURE_BP: i32 = 4_000;

/// 每个 being 拥有的食物达到多少克时种群感到舒适。
pub const SUFFICIENT_FOOD_PER_BEING: Grams = Grams::new(100);

/// 一条已记录的迁徙。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MigrationRecord {
    /// being 们离开的区域。
    pub from: EntityId,
    /// 它们抵达的区域。
    pub to: EntityId,
    /// 移动了多少 being。
    pub count: u32,
    /// 这次移动发生的绝对日。
    pub day: u64,
}

/// 一次已记录的混种出生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HybridRecord {
    /// 一个亲本物种。
    pub parent_a: EntityId,
    /// 另一个亲本物种。
    pub parent_b: EntityId,
    /// 子代物种。
    pub child: EntityId,
    /// 子代出现的绝对日。
    pub day: u64,
}

/// 迁徙事件的 payload。
#[must_use]
pub fn migration_payload(from: EntityId, to: EntityId, count: u32, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(44);
    payload.extend_from_slice(&from.raw().to_le_bytes());
    payload.extend_from_slice(&to.raw().to_le_bytes());
    payload.extend_from_slice(&count.to_le_bytes());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// 混种事件的 payload。
#[must_use]
pub fn hybrid_payload(
    parent_a: EntityId,
    parent_b: EntityId,
    child: EntityId,
    day: u64,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(56);
    payload.extend_from_slice(&parent_a.raw().to_le_bytes());
    payload.extend_from_slice(&parent_b.raw().to_le_bytes());
    payload.extend_from_slice(&child.raw().to_le_bytes());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// 把迁徙 payload 读回。
#[must_use]
pub fn read_migration_payload(payload: &Payload) -> Option<MigrationRecord> {
    let mut reader = PayloadReader::new(payload);
    let from = payload_entity(&mut reader)?;
    let to = payload_entity(&mut reader)?;
    let count = reader.u32()?;
    let day = reader.u64()?;
    Some(MigrationRecord {
        from,
        to,
        count,
        day,
    })
}

/// 把混种 payload 读回。
#[must_use]
pub fn read_hybrid_payload(payload: &Payload) -> Option<HybridRecord> {
    let mut reader = PayloadReader::new(payload);
    let parent_a = payload_entity(&mut reader)?;
    let parent_b = payload_entity(&mut reader)?;
    let child = payload_entity(&mut reader)?;
    let day = reader.u64()?;
    Some(HybridRecord {
        parent_a,
        parent_b,
        child,
        day,
    })
}

/// 每条已记录的迁徙，最旧的在前。
#[must_use]
pub fn migration_records(state: &WorldState) -> Vec<MigrationRecord> {
    let mut records: Vec<MigrationRecord> = recent_events_of(state, EVENT_KIND_MIGRATION)
        .filter_map(|event| read_migration_payload(event.payload()))
        .collect();
    records.reverse();
    records
}

/// 每个已记录的混种，最旧的在前。
#[must_use]
pub fn hybrid_records(state: &WorldState) -> Vec<HybridRecord> {
    let mut records: Vec<HybridRecord> = recent_events_of(state, EVENT_KIND_HYBRID)
        .filter_map(|event| read_hybrid_payload(event.payload()))
        .collect();
    records.reverse();
    records
}

/// 抵达某个区域的每一次迁徙。
#[must_use]
pub fn migrations_into(state: &WorldState, region: EntityId) -> Vec<MigrationRecord> {
    migration_records(state)
        .into_iter()
        .filter(|record| record.to == region)
        .collect()
}

/// 当两个物种相容到足以产生混种时返回 `true`。
///
/// 相容性有意收得很窄 —— 不同 id、两者都存在、两者都携带足够
/// 生物量、共享生境 —— 因为无法用亲本状态解释的混种
/// 会是一条无法追溯的记录。
#[must_use]
pub fn hybrid_possible(state: &WorldState, parent_a: EntityId, parent_b: EntityId) -> bool {
    if parent_a == parent_b {
        return false;
    }
    if !is_known_species(state, parent_a) || !is_known_species(state, parent_b) {
        return false;
    }
    if biomass_of(state, parent_a) < HYBRID_MIN_BIOMASS
        || biomass_of(state, parent_b) < HYBRID_MIN_BIOMASS
    {
        return false;
    }
    shares_habitat(state, parent_a, parent_b)
}

/// 给定当日的抽取，相容配对产生混种的概率。
///
/// 抽取值会与经跨种族生育力缩放的 [`HYBRID_PROBABILITY_BP`] 比较，因此
/// 生育力低的配对需要更低的掷骰。
#[must_use]
pub fn hybrid_roll_bp(roll_bp: i32) -> bool {
    let threshold = HYBRID_PROBABILITY_BP
        .saturating_mul(CROSS_RACE_FERTILITY_BP)
        .saturating_div(FULL_SCALE_BP);
    roll_bp < threshold
}

/// 混种亲本的名字，用于可读的事件 payload。
#[must_use]
pub fn hybrid_descendants(state: &WorldState, parent_a: EntityId, parent_b: EntityId) -> String {
    let left = species_name(state, parent_a).unwrap_or("unknown");
    let right = species_name(state, parent_b).unwrap_or("unknown");
    format!("{left}x{right}")
}

/// 种群感到要离开的压力，以基点表示。
///
/// 每个 being 食物充足时压力为零，随着食物耗尽
/// 升到满刻度；无人的区域感受不到压力。
#[must_use]
pub fn migration_pressure_bp(food_stock: Grams, capacity: Grams, beings: usize) -> i32 {
    if beings == 0 || capacity <= Grams::ZERO {
        return 0;
    }
    let stock = food_stock.get().max(0);
    let per_being = stock.saturating_div(i64::try_from(beings).unwrap_or(i64::MAX));
    let sufficient = SUFFICIENT_FOOD_PER_BEING.get();
    if per_being >= sufficient {
        return 0;
    }
    let shortfall = sufficient.saturating_sub(per_being);
    let pressure = shortfall
        .saturating_mul(i64::from(FULL_SCALE_BP))
        .saturating_div(sufficient);
    i32::try_from(pressure)
        .unwrap_or(FULL_SCALE_BP)
        .clamp(0, FULL_SCALE_BP)
}

/// 目的地要好多少倍，一次迁徙才值得。
///
/// 这条限制用于把 being 移向某个食物-居民比最好的邻居，
/// 而不去问那个报价是否优于他们已有的。两个区域在
/// 压力阈值附近振荡时，于是把同一批人来回对调：参考世界
/// 在 600 tick 内记录了 279 次迁徙，其中 247 次在 60 tick 内出现反向，流量
/// 近乎对称（同一对上 23 次去、23 次回）。要求目的地富足
/// 两倍使流量单向化：A 把一群人送往 B 之后，A 的人均食物上升，
/// B 的下降，因此在该规则仍成立时，B 无法掉头把同一群人送回家。
pub const MIGRATION_MIN_GAIN: i64 = 2;

/// 一个区域在可以把人送回原路之前需要等多少天。
///
/// 即便有上面的增益检验，参考世界仍不断自我反转：600 tick 内 184 次
/// 迁徙中有 159 次在 60 tick 内出现反向，因为食物库存在两个事件之间
/// 会变动。这段冷却就是直接手段 —— 一群人到 B 之后，B 在数天内
/// 不得把一群人送回 A。四天足以打破十二 tick 节奏所造的
/// 两趟韵律，又短到让真正在衰亡的区域仍能
/// leave.
pub const MIGRATION_RETURN_COOLDOWN_DAYS: u64 = 4;

/// `from` 是否在截至 `day` 的冷却窗口内往 `to` 送过一群人。
///
/// `records` 是日志中最近的迁徙（最旧的在前）。只有这两个区域之间、
/// 这个方向上的移动才计入：一个区域仍可把人送往第三个区域，也仍可
/// 从 `to` 接收。
#[must_use]
pub fn moved_into_recently(
    records: &[MigrationRecord],
    from: EntityId,
    to: EntityId,
    day: u64,
    rules: &crate::rules::WorldRules,
) -> bool {
    records.iter().any(|record| {
        record.from == from
            && record.to == to
            && day.saturating_sub(record.day) <= rules.migration_return_cooldown_days
    })
}

/// 给定迁徙者在原地拥有的东西，迁往 `dest` 是否值得。
///
/// 比较双方的人均食物，用交叉相乘保持整数。无人的区域
/// 人均富足无穷，永远值得迁入；无人的源区域
/// 永不迁徙（调用方不会问）。双方食物皆零是平局，不是增益。
#[must_use]
pub fn worth_migrating(
    source_stock: Grams,
    source_beings: usize,
    dest_stock: Grams,
    dest_beings: usize,
    rules: &crate::rules::WorldRules,
) -> bool {
    if source_beings == 0 {
        return false;
    }
    if dest_beings == 0 {
        return dest_stock > Grams::ZERO;
    }
    let source = i128::from(source_stock.get().max(0));
    let dest = i128::from(dest_stock.get().max(0));
    if dest <= 0 {
        return false;
    }
    // dest / dest_beings >= K * source / source_beings
    dest * i128::try_from(source_beings).unwrap_or(i128::MAX)
        >= i128::from(rules.migration_min_gain)
            * source
            * i128::try_from(dest_beings).unwrap_or(i128::MAX)
}

/// 当压力高到足以支持一次迁徙时返回 `true`。
#[must_use]
pub fn should_migrate(pressure_bp: i32, rules: &crate::rules::WorldRules) -> bool {
    pressure_bp >= rules.migration_pressure_bp.get()
}

/// 这个种群的迁徙会移动多少 being。
///
/// 规模随压力缩放，但绝不离开文档记载的区间，因此一次迁徙
/// 总是可见的人口事件，而不是舍入误差。
#[must_use]
pub fn migration_size(beings: usize, pressure_bp: i32, rules: &crate::rules::WorldRules) -> u32 {
    if beings == 0 {
        return 0;
    }
    let population = u32::try_from(beings).unwrap_or(u32::MAX);
    let scale_bp = pressure_bp.clamp(0, FULL_SCALE_BP);
    let share = u64::from(population)
        .saturating_mul(u64::try_from(scale_bp).unwrap_or(0))
        .saturating_div(10_000);
    let size = u32::try_from(share).unwrap_or(u32::MAX);
    // 内容包把上下限配反了会让 clamp 直接 panic，所以先把区间理正：以上限为准，
    // 下限被抬到不超过上限。校验层也会拒这种包，这里只是最后一道防线。
    let high = rules.migration_max_beings;
    let low = rules.migration_min_beings.min(high);
    size.clamp(low, high).min(population)
}

/// 生物圈的文明等级，由其总生物量决定。
#[must_use]
pub fn civilization_level(total_biomass: Grams) -> u8 {
    let grams = total_biomass.get().max(0);
    match grams {
        0..=999 => 0,
        1_000..=2_999 => 1,
        3_000..=5_999 => 2,
        6_000..=9_999 => 3,
        10_000..=14_999 => 4,
        _ => CIVILIZATION_LEVEL_MAX,
    }
}

/// 文明等级的标签。
#[must_use]
pub fn civilization_label(level: u8) -> &'static str {
    let index = usize::from(level.min(CIVILIZATION_LEVEL_MAX));
    CIVILIZATION_LABELS[index]
}

/// 混种从亲本继承的营养级代码。
///
/// 两个生产者产生的混种是生产者；任何涉及消费者的都是消费者。这
/// 保持了食物网的封闭：混种永远不会发明一个原本不存在的营养级。
#[must_use]
pub fn hybrid_trophic_code(parent_a: EntityId, parent_b: EntityId, state: &WorldState) -> u8 {
    let a = trophic_of(state, parent_a).unwrap_or(0);
    let b = trophic_of(state, parent_b).unwrap_or(0);
    a.max(b)
}

/// 看起来像混种记录但无法解码的事件会被跳过，绝不被猜测。
///
/// 这是集成测试用的小助手，它埋入一个畸形 payload 并期望
/// 折账保持安静而不是 panic。
#[must_use]
pub fn decodable_hybrids(state: &WorldState) -> usize {
    recent_events_of(state, EVENT_KIND_HYBRID)
        .filter(|event| read_hybrid_payload(event.payload()).is_some())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::nature::ecology::TROPHIC_CARNIVORE;
    use crate::rules::WorldRules;
    use crate::state::{Region, SpeciesRecord, WorldState};
    use world_domain::{BasisPoints, EntityKind, KindId, Tick};

    /// 测试一律用默认规则，除非某条测试专门要改规则。
    fn rules() -> WorldRules {
        WorldRules::default()
    }

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 5;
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
        for (counter, name, trophic) in [(1u128, "grain", 0u8), (2, "grazer", 1), (3, "wolf", 2)] {
            let species = id(EntityKind::CreatureSpecies, counter);
            state.ecology.species.push(SpeciesRecord {
                id: species,
                name: name.to_string(),
                trophic_code: trophic,
            });
        }
        state.ecology.species_count = 3;
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 1), Grams::new(2_000));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 2), Grams::new(800));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 3), Grams::new(400));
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
    fn migration_payload_round_trips_and_is_traceable() {
        let mut state = world();
        let from = id(EntityKind::Region, 1);
        let to = id(EntityKind::Region, 2);
        push(
            &mut state,
            EVENT_KIND_MIGRATION,
            from,
            migration_payload(from, to, 25, 12),
        );
        let records = migration_records(&state);
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].from, from,
            "the source must survive the round trip"
        );
        assert_eq!(
            records[0].to, to,
            "the destination must survive the round trip"
        );
        assert_eq!(records[0].count, 25);
        assert_eq!(records[0].day, 12);
        assert_eq!(migrations_into(&state, to).len(), 1);
        assert!(migrations_into(&state, from).is_empty());
    }

    #[test]
    fn hybrid_payload_round_trips_and_names_both_parents() {
        let mut state = world();
        let parent_a = id(EntityKind::CreatureSpecies, 1);
        let parent_b = id(EntityKind::CreatureSpecies, 2);
        let child = id(EntityKind::CreatureSpecies, 4);
        push(
            &mut state,
            EVENT_KIND_HYBRID,
            parent_a,
            hybrid_payload(parent_a, parent_b, child, 30),
        );
        let records = hybrid_records(&state);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].parent_a, parent_a);
        assert_eq!(records[0].parent_b, parent_b);
        assert_eq!(records[0].child, child);
        assert_eq!(records[0].day, 30);
        assert_eq!(
            hybrid_descendants(&state, parent_a, parent_b),
            "grainxgrazer"
        );
        assert_eq!(decodable_hybrids(&state), 1);
    }

    #[test]
    fn malformed_payloads_are_skipped_not_guessed() {
        let mut state = world();
        let parent_a = id(EntityKind::CreatureSpecies, 1);
        push(&mut state, EVENT_KIND_HYBRID, parent_a, vec![1, 2, 3]);
        assert!(hybrid_records(&state).is_empty());
        assert_eq!(decodable_hybrids(&state), 0);
    }

    #[test]
    fn hybrids_need_two_distinct_well_fed_species_in_one_habitat() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let wolf = id(EntityKind::CreatureSpecies, 3);
        // 生境是 `counter % region_count` 作用于两个区域，因此谷物（1）与狼（3）落在
        // 同一区域，而食草动物（2）独自待在另一个里。这让本 fixture 成为
        // 生境门禁本身，而不是生物量数字上的偶然。
        assert!(
            hybrid_possible(&state, grain, wolf),
            "same habitat, both fed: compatible"
        );
        assert!(
            !hybrid_possible(&state, grain, grazer),
            "different habitats cannot produce a traceable hybrid"
        );
        assert!(
            !hybrid_possible(&state, grain, grain),
            "a species cannot hybridize with itself"
        );

        let mut thin = world();
        thin.ecology.biomass.insert(wolf, Grams::new(10));
        assert!(
            !hybrid_possible(&thin, grain, wolf),
            "a starving species cannot breed"
        );

        let mut absent = world();
        absent.ecology.species.retain(|record| record.id != wolf);
        assert!(
            !hybrid_possible(&absent, grain, wolf),
            "an absent species cannot breed"
        );
    }

    #[test]
    fn hybrid_roll_needs_a_low_enough_draw() {
        let threshold = HYBRID_PROBABILITY_BP * CROSS_RACE_FERTILITY_BP / FULL_SCALE_BP;
        assert!(hybrid_roll_bp(threshold - 1));
        assert!(!hybrid_roll_bp(threshold));
        assert!(!hybrid_roll_bp(FULL_SCALE_BP));
        assert!(hybrid_roll_bp(0));
    }

    #[test]
    fn pressure_rises_as_food_runs_out() {
        let capacity = Grams::new(1_000);
        assert_eq!(migration_pressure_bp(Grams::new(1_000), capacity, 5), 0);
        assert_eq!(
            migration_pressure_bp(Grams::new(0), capacity, 0),
            0,
            "nobody feels pressure"
        );
        assert_eq!(migration_pressure_bp(Grams::new(0), Grams::ZERO, 5), 0);
        let starving = migration_pressure_bp(Grams::new(0), capacity, 10);
        // 10 个 being 分 900 克，即每人 90，刚好低于 100 克的充足线。
        let hungry = migration_pressure_bp(Grams::new(900), capacity, 10);
        assert_eq!(starving, FULL_SCALE_BP);
        assert!(
            hungry > 0 && hungry < starving,
            "half the food, less pressure"
        );
        assert!(should_migrate(starving, &rules()));
        assert!(!should_migrate(hungry, &rules()));
        assert!(!should_migrate(MIGRATION_PRESSURE_BP - 1, &rules()));
        assert!(should_migrate(MIGRATION_PRESSURE_BP, &rules()));
    }

    #[test]
    fn migration_size_stays_inside_the_documented_band() {
        let rules = rules();
        assert_eq!(migration_size(0, FULL_SCALE_BP, &rules), 0);
        assert_eq!(
            migration_size(5, FULL_SCALE_BP, &rules),
            5,
            "never more than the population"
        );
        assert_eq!(
            migration_size(10, FULL_SCALE_BP, &rules),
            MIGRATION_MIN_BEINGS
        );
        let big = migration_size(10_000, FULL_SCALE_BP, &rules);
        assert_eq!(big, MIGRATION_MAX_BEINGS);
        assert!(migration_size(1_000, 5_000, &rules) >= MIGRATION_MIN_BEINGS);
        assert!(migration_size(1_000, 5_000, &rules) <= MIGRATION_MAX_BEINGS);
        // 压力更大永远不会移动更少的 being。
        assert!(
            migration_size(1_000, FULL_SCALE_BP, &rules)
                >= migration_size(1_000, MIGRATION_PRESSURE_BP, &rules)
        );
    }

    #[test]
    fn a_move_has_to_buy_something() {
        // 人均富足两倍值得走一趟；只多一点则不。
        assert!(worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(2_000),
            10,
            &rules()
        ));
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(1_500),
            10,
            &rules()
        ));
        // 食物相等、人数相等是平局，不是增益。
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(1_000),
            10,
            &rules()
        ));
        // 空区域的人均富足无穷：只要有食物就永远值得。
        assert!(worth_migrating(
            Grams::new(1_000),
            10,
            Grams::new(1),
            0,
            &rules()
        ));
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::ZERO,
            0,
            &rules()
        ));
        // 这里没有人就意味着没人可迁。
        assert!(!worth_migrating(
            Grams::ZERO,
            0,
            Grams::new(1_000),
            10,
            &rules()
        ));
        // 没有食物的邻居即使无人也不是目的地。
        assert!(!worth_migrating(
            Grams::new(1_000),
            10,
            Grams::ZERO,
            10,
            &rules()
        ));
        // 检验是按人均而非绝对值：10 人 1,200 克胜于 20 人 1,000 克。
        assert!(worth_migrating(
            Grams::new(1_000),
            20,
            Grams::new(1_200),
            10,
            &rules()
        ));
        // ... 而 10 人 900 克则不行，尽管 900 是很大一堆：人均 90 并非 50 的两倍。
        assert!(!worth_migrating(
            Grams::new(1_000),
            20,
            Grams::new(900),
            10,
            &rules()
        ));
    }

    #[test]
    fn a_region_cannot_send_people_back_the_way_they_came() {
        let here = id(EntityKind::Region, 1);
        let there = id(EntityKind::Region, 2);
        let records = vec![MigrationRecord {
            from: there,
            to: here,
            count: 10,
            day: 40,
        }];
        let rules = rules();
        assert!(
            moved_into_recently(&records, there, here, 40, &rules),
            "the same day counts"
        );
        assert!(
            moved_into_recently(
                &records,
                there,
                here,
                40 + MIGRATION_RETURN_COOLDOWN_DAYS,
                &rules
            ),
            "the last day of the window still counts"
        );
        assert!(
            !moved_into_recently(
                &records,
                there,
                here,
                40 + MIGRATION_RETURN_COOLDOWN_DAYS + 1,
                &rules
            ),
            "after the window the road is open again"
        );
        assert!(
            !moved_into_recently(&records, here, there, 41, &rules),
            "the rule is directional: the region that received may still send elsewhere"
        );
        assert!(
            moved_into_recently(&records, there, here, 39, &rules),
            "a clock that runs backwards is saturated, not a panic"
        );
    }

    #[test]
    fn migration_rules_decide_who_leaves_how_far_and_how_many() {
        // 门槛由规则给：默认四成压力才走，调低到三成之后同样的压力就该走人。
        let mut rules = WorldRules::default();
        assert!(!should_migrate(3_999, &rules), "默认四成才走");
        rules.migration_pressure_bp = BasisPoints::new(3_000);
        assert!(should_migrate(3_999, &rules), "门槛调低，三成九就够");
        rules.migration_pressure_bp = BasisPoints::new(10_000);
        assert!(!should_migrate(9_999, &rules), "门槛拉满，谁都不走");

        // 规模上下限也由规则给。
        let rules = WorldRules {
            migration_min_beings: 50,
            migration_max_beings: 60,
            ..WorldRules::default()
        };
        assert_eq!(migration_size(10_000, FULL_SCALE_BP, &rules), 60);
        assert_eq!(migration_size(1_000, 100, &rules), 50);

        // 收益门槛由规则给：默认要两倍，调成 1.5 倍之后 1.5 倍的富裕就算值得走。
        let source = (Grams::new(1_000), 10);
        let dest = (Grams::new(1_500), 10);
        let mut rules = WorldRules::default();
        assert!(
            !worth_migrating(source.0, source.1, dest.0, dest.1, &rules),
            "默认要两倍才走"
        );
        rules.migration_min_gain = 1;
        assert!(
            worth_migrating(source.0, source.1, dest.0, dest.1, &rules),
            "把倍数调到 1 之后，一样富就算值得"
        );

        // 返回冷却也由规则给。
        let here = id(EntityKind::Region, 1);
        let there = id(EntityKind::Region, 2);
        let records = vec![MigrationRecord {
            from: there,
            to: here,
            count: 10,
            day: 40,
        }];
        let mut rules = WorldRules::default();
        assert!(!moved_into_recently(&records, there, here, 45, &rules));
        rules.migration_return_cooldown_days = 8;
        assert!(moved_into_recently(&records, there, here, 45, &rules));
    }

    #[test]
    fn civilization_climbs_with_biomass_and_never_leaves_its_range() {
        assert_eq!(civilization_level(Grams::new(0)), 0);
        assert_eq!(civilization_level(Grams::new(999)), 0);
        assert_eq!(civilization_level(Grams::new(1_000)), 1);
        assert_eq!(civilization_level(Grams::new(3_000)), 2);
        assert_eq!(civilization_level(Grams::new(6_000)), 3);
        assert_eq!(civilization_level(Grams::new(10_000)), 4);
        assert_eq!(
            civilization_level(Grams::new(15_000)),
            CIVILIZATION_LEVEL_MAX
        );
        assert_eq!(
            civilization_level(Grams::new(i64::MAX)),
            CIVILIZATION_LEVEL_MAX
        );
        for grams in 0..40_000i64 {
            let level = civilization_level(Grams::new(grams));
            assert!(level <= CIVILIZATION_LEVEL_MAX);
            assert!(!civilization_label(level).is_empty());
        }
        assert_eq!(civilization_label(0), "savage");
        assert_eq!(
            civilization_label(CIVILIZATION_LEVEL_MAX + 9),
            "transcendent"
        );
    }

    #[test]
    fn a_hybrid_inherits_the_higher_trophic_code() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let wolf = id(EntityKind::CreatureSpecies, 3);
        assert_eq!(hybrid_trophic_code(grain, grazer, &state), 1);
        assert_eq!(hybrid_trophic_code(grazer, wolf, &state), TROPHIC_CARNIVORE);
        assert_eq!(hybrid_trophic_code(grain, grain, &state), 0);
    }

    #[test]
    fn records_are_oldest_first() {
        let mut state = world();
        let from = id(EntityKind::Region, 1);
        let to = id(EntityKind::Region, 2);
        push(
            &mut state,
            EVENT_KIND_MIGRATION,
            from,
            migration_payload(from, to, 10, 1),
        );
        push(
            &mut state,
            EVENT_KIND_MIGRATION,
            from,
            migration_payload(from, to, 20, 2),
        );
        let records = migration_records(&state);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].day, 1, "oldest first");
        assert_eq!(records[1].day, 2);
    }
}
