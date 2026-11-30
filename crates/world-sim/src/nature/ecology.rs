//! 生态系统核算：营养级、栖息地、生产者增长，以及必须守恒其搬运量的生物量操作。
//! 必须守恒其所搬运之物。
//!
//! 两条规则承载本模块：
//!
//! * **质量在转移和出生中守恒。** 捕食、植食和繁殖
//!   只在账目之间搬运克数；之后的总量等于之前的，分毫不差。
//!   生产者增长是唯一声明的外部输入（阳光），而它只填入
//!   区域承载能力下方的剩余空间。
//! * **栖息地是物种的属性，不是个体的属性。** 一个动物个体是
//!   由其物种生物量派生的采样视图；这里没有任何东西从
//!   个体写回种群账目。

use world_domain::{EntityId, EntityKind, Grams};

use crate::state::{Cohorts, SpeciesRecord, WorldState};

use super::FULL_SCALE_BP;
use super::geography::scale_grams;

/// 生产者（植物）的营养码。
pub const TROPHIC_PRODUCER: u8 = 0;

/// 食草动物（初级消费者）的营养码。
pub const TROPHIC_HERBIVORE: u8 = 1;

/// 食肉动物（次级消费者或顶级掠食者）的营养码。
pub const TROPHIC_CARNIVORE: u8 = 2;

/// 一个物种可携带的最高营养码。
pub const TROPHIC_MAX: u8 = TROPHIC_CARNIVORE;

/// 生产者每日的生长率，以承载能力下方剩余空间的基点计。
///
/// 每天百分之二十意味着一个枯竭的区域在几天好日子后大约一周内回满，
/// 快到可见，慢到过度捕捞仍然有害。
pub const GROWTH_PER_DAY_BP: i32 = 2_000;

/// 一个区域每克食物承载能力所支持的生产者生物量克数。
pub const CARRYING_CAPACITY_PER_CAPACITY_GRAM: i64 = 2;

/// 一个物种无法繁殖的生物量下限。
pub const BIRTH_MIN_BIOMASS: Grams = Grams::new(400);

/// 后代占据亲本生物量的份额，以基点计。
pub const BIRTH_FRACTION_BP: i32 = 2_500;

/// 一个物种被视为局地灭绝的生物量下限。
pub const EXTINCTION_BELOW: Grams = Grams::new(10);

/// 当营养码是本模块能理解的一个时返回 `true`。
#[must_use]
pub const fn is_known_trophic(code: u8) -> bool {
    code <= TROPHIC_MAX
}

/// 营养码的稳定拼写。
#[must_use]
pub const fn trophic_name(code: u8) -> &'static str {
    match code {
        TROPHIC_PRODUCER => "producer",
        TROPHIC_HERBIVORE => "herbivore",
        TROPHIC_CARNIVORE => "carnivore",
        _ => "unknown",
    }
}

/// 当该码命名一个生产者时返回 `true`。
#[must_use]
pub const fn is_producer(code: u8) -> bool {
    code == TROPHIC_PRODUCER
}

/// 当该码命名一个动物（任意等级的消费者）时返回 `true`。
#[must_use]
pub const fn is_consumer(code: u8) -> bool {
    code == TROPHIC_HERBIVORE || code == TROPHIC_CARNIVORE
}

/// 在名册中查找一个物种。
#[must_use]
pub fn species_record(state: &WorldState, species: EntityId) -> Option<&SpeciesRecord> {
    state
        .ecology
        .species
        .iter()
        .find(|record| record.id == species)
}

/// 物种在名册上时返回 `true`。
#[must_use]
pub fn is_known_species(state: &WorldState, species: EntityId) -> bool {
    species_record(state, species).is_some()
}

/// 一个物种的营养码，不在名册上时为 `None`。
#[must_use]
pub fn trophic_of(state: &WorldState, species: EntityId) -> Option<u8> {
    species_record(state, species).map(|record| record.trophic_code)
}

/// 一个物种的名字，不在名册上时为 `None`。
#[must_use]
pub fn species_name(state: &WorldState, species: EntityId) -> Option<&str> {
    species_record(state, species).map(|record| record.name.as_str())
}

/// 一个物种持有的生物量，没有账目条目时为零。
#[must_use]
pub fn biomass_of(state: &WorldState, species: EntityId) -> Grams {
    state
        .ecology
        .biomass
        .get(&species)
        .copied()
        .unwrap_or(Grams::ZERO)
}

/// 名册上每个物种的生物量之和。
///
/// 不在名册上的账目条目不计数：名册是存在之物的真
/// 相来源，所以一个游离的账目行无法抬高总量。
#[must_use]
pub fn total_biomass(state: &WorldState) -> Grams {
    let mut total = 0i64;
    for record in &state.ecology.species {
        total = total.saturating_add(biomass_of(state, record.id).get());
    }
    Grams::new(total)
}

/// 某一营养级的每个物种，按名册顺序。
#[must_use]
pub fn species_of_trophic(state: &WorldState, code: u8) -> Vec<EntityId> {
    state
        .ecology
        .species
        .iter()
        .filter(|record| record.trophic_code == code)
        .map(|record| record.id)
        .collect()
}

/// 每个生产者，按名册顺序。
#[must_use]
pub fn producer_species(state: &WorldState) -> Vec<EntityId> {
    species_of_trophic(state, TROPHIC_PRODUCER)
}

/// 每个食草动物，按名册顺序。
#[must_use]
pub fn herbivore_species(state: &WorldState) -> Vec<EntityId> {
    species_of_trophic(state, TROPHIC_HERBIVORE)
}

/// 每个食肉动物，按名册顺序。
#[must_use]
pub fn carnivore_species(state: &WorldState) -> Vec<EntityId> {
    species_of_trophic(state, TROPHIC_CARNIVORE)
}

/// 一个物种生活的区域。
///
/// 栖息地是派生的，不是存储的：物种的计数器从排序的
/// 区域列表中挑一个区域。这使它对于给定世界稳定（区域列表是 `BTreeMap`，所以
/// 顺序是规范的），也意味着计数器相邻的两个物种共享栖息地，
/// 这正是捕食得以可能的原因。
#[must_use]
pub fn habitat(state: &WorldState, species: EntityId) -> Option<EntityId> {
    let count = state.physical.regions.len();
    if count == 0 {
        return None;
    }
    let index = (species.counter() % count as u128) as usize;
    state.physical.regions.keys().nth(index).copied()
}

/// 两个物种生活在同一区域时返回 `true`。
///
/// 没有栖息地的物种（空世界）永不共享。
#[must_use]
pub fn shares_habitat(state: &WorldState, a: EntityId, b: EntityId) -> bool {
    match (habitat(state, a), habitat(state, b)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// 一个区域在承受收获压力前能支持的生产者生物量。
#[must_use]
pub fn base_producer_capacity(state: &WorldState, region: EntityId) -> Grams {
    let capacity = state
        .physical
        .regions
        .get(&region)
        .map_or(Grams::ZERO, |record| record.food_capacity);
    Grams::new(
        capacity
            .get()
            .saturating_mul(CARRYING_CAPACITY_PER_CAPACITY_GRAM),
    )
}

/// 一个区域在计入其退化后所支持的生产者生物量。
///
/// `output_bp` 是 [`super::environment::output_modifier_bp`]：被毁坏的区域几乎没有
/// 剩余承载能力，退化就是这样抵达食物链的。
///
/// R49 起还要乘上本区的演替成熟度系数（[`succession_coefficient_bp`]）。没有登记演替的
/// 区域成熟度读作顶极群落，系数是 10,000，所以 R48 及以前的世界逐位不变。
#[must_use]
pub fn producer_capacity(state: &WorldState, region: EntityId, output_bp: i32) -> Grams {
    let after_degradation = scale_grams(
        base_producer_capacity(state, region),
        i64::from(output_bp),
        i64::from(FULL_SCALE_BP),
    );
    scale_grams(
        after_degradation,
        i64::from(succession_coefficient_bp(succession_of(state, region))),
        i64::from(FULL_SCALE_BP),
    )
}

/// 一个生产者一天内增加的生物量。
///
/// 增长是承载能力下方剩余空间的固定份额，所以区域填满时它逐渐降为零，
/// 且永不越过：结果被钳制到承载能力。已达或超过承载能力的区域
/// 什么也不生长。
#[must_use]
pub fn growth_grams(current: Grams, capacity: Grams, growth_bp: i32) -> Grams {
    if current.get() >= capacity.get() || growth_bp <= 0 {
        return Grams::ZERO;
    }
    let headroom = capacity.get().saturating_sub(current.get());
    let growth = scale_grams(
        Grams::new(headroom),
        i64::from(growth_bp),
        i64::from(FULL_SCALE_BP),
    );
    // 在区域填满之前很久，比例份额就会舍入为零，这会让
    // 承载能力永远够不着。只要有剩余空间，就至少生长一克，
    // 使生物量收敛于承载能力，而不是渐近地逼近它。
    // 这个下限无法越过：结果仍被钳制到剩余空间。
    Grams::new(growth.get().max(1).clamp(0, headroom))
}

/// 一个物种生物量足够繁殖时返回 `true`。
#[must_use]
pub fn can_reproduce(biomass: Grams, trophic: u8) -> bool {
    is_known_trophic(trophic) && biomass.get() >= BIRTH_MIN_BIOMASS.get()
}

/// 把亲本的生物量拆成亲本保留的和后代得到的。
///
/// 两部分精确相加等于输入，所以一次出生搬运质量而不是创造质量。
/// 拆分是先算后代份额再相减，绝不用两个独立百分比，
/// 因为那才是该不变量对每个输入都成立的原因。
#[must_use]
pub fn birth_split(parent: Grams) -> (Grams, Grams) {
    if parent.get() <= 0 {
        return (Grams::ZERO, Grams::ZERO);
    }
    let child = scale_grams(
        parent,
        i64::from(BIRTH_FRACTION_BP),
        i64::from(FULL_SCALE_BP),
    );
    let child = Grams::new(child.get().clamp(0, parent.get()));
    let kept = Grams::new(parent.get().saturating_sub(child.get()));
    (kept, child)
}

/// 把生物量从猎物移向捕食者，精确保守总量。
///
/// `amount` 被钳制到猎物实际持有的量，所以一次捕猎既不能创造生物量，
/// 也不能让猎物变成负数。返回的一对总是等于 `prey + predator`。
#[must_use]
pub fn transfer(prey: Grams, predator: Grams, amount: Grams) -> (Grams, Grams) {
    let moved = amount.get().clamp(0, prey.get().max(0));
    (
        Grams::new(prey.get().saturating_sub(moved)),
        Grams::new(predator.get().saturating_add(moved)),
    )
}

/// 生物量水平算作局地灭绝时返回 `true`。
#[must_use]
pub fn is_extinct(biomass: Grams) -> bool {
    biomass.get() < EXTINCTION_BELOW.get()
}

// ---------------------------------------------------------------------------
// R49：三龄级与演替
// ---------------------------------------------------------------------------

/// 幼体每天长成成体的份额，以基点计（300 bp = 3%/日，约 33 天成熟）。
pub const RECRUIT_PER_DAY_BP: i32 = 300;

/// 成体每天进入老年的份额（40 bp = 0.4%/日，约 250 天）。
pub const SENESCE_PER_DAY_BP: i32 = 40;

/// 老体每天自然死亡的份额（120 bp = 1.2%/日，约 83 天）。
pub const ELDER_MORTALITY_PER_DAY_BP: i32 = 120;

/// 单次捕食最多能从幼体一档取走的份额（6,000 bp = 60%）：一窝幼体不会被一口吃光。
pub const JUVENILE_TAKE_BP: i32 = 6_000;

/// 演替成熟度每天上升的基点（10 bp/日：从 50% 恢复到顶极约 500 天）。
pub const SUCCESSION_PER_DAY_BP: i32 = 10;

/// 成熟度为零的区域仍保留的承载能力份额（2,000 bp = 20%，先锋群落）。
pub const SUCCESSION_FLOOR_BP: i32 = 2_000;

/// 一个物种的三龄级细分；没有登记时整份生物量都读作成体。
#[must_use]
pub fn cohorts_of(state: &WorldState, species: EntityId) -> Cohorts {
    state
        .ecology
        .cohorts
        .get(&species)
        .copied()
        .unwrap_or_else(|| Cohorts::all_adult(biomass_of(state, species)))
}

/// 一个区域的演替成熟度；没有登记时读作 10,000（顶极群落，与 R48 行为一致）。
#[must_use]
pub fn succession_of(state: &WorldState, region: EntityId) -> i32 {
    state
        .ecology
        .succession
        .get(&region)
        .map_or(10_000, |record| record.maturity_bp)
}

/// 成熟度折算成承载能力系数：0 → 20%，10,000 → 100%。
#[must_use]
pub fn succession_coefficient_bp(maturity_bp: i32) -> i32 {
    let maturity = maturity_bp.clamp(0, 10_000);
    SUCCESSION_FLOOR_BP + (10_000 - SUCCESSION_FLOOR_BP) * maturity / 10_000
}

/// 一个世界日之后的成熟度。
///
/// 退化（`output_bp` 下降）**立刻**把成熟度压到它允许的上限；没有退化时按
/// `day_share_bp` 折算的日速度上升，封顶 10,000。
#[must_use]
pub fn next_maturity(current_bp: i32, output_bp: i32, day_share_bp: i32) -> i32 {
    let current = current_bp.clamp(0, 10_000);
    let ceiling = output_bp.clamp(0, 10_000);
    if current > ceiling {
        return ceiling;
    }
    let grown = current.saturating_add(
        SUCCESSION_PER_DAY_BP.saturating_mul(day_share_bp.clamp(0, 10_000)) / 10_000,
    );
    grown.min(10_000)
}

/// 一次通路的老化：幼体 → 成体 → 老体，老体按日自然死亡。
///
/// 返回新的三龄级与「老体自然死亡的克数」。三龄级之间的搬运精确守恒，
/// 死亡的克数离开账本——调用方必须把它计进守恒断言，否则第一次有老体死亡的
/// 通路就会红。
#[must_use]
pub fn aging_step(cohorts: Cohorts, day_share_bp: i32) -> (Cohorts, Grams) {
    let share = i64::from(day_share_bp.clamp(0, 10_000));
    let recruit_bp = i64::from(RECRUIT_PER_DAY_BP).saturating_mul(share) / 10_000;
    let senesce_bp = i64::from(SENESCE_PER_DAY_BP).saturating_mul(share) / 10_000;
    let elder_die_bp = i64::from(ELDER_MORTALITY_PER_DAY_BP).saturating_mul(share) / 10_000;

    let juvenile = cohorts.juvenile.get().max(0);
    let adult = cohorts.adult.get().max(0);
    let elder = cohorts.elder.get().max(0);

    let to_adult = scale_grams(Grams::new(juvenile), recruit_bp, 10_000)
        .get()
        .clamp(0, juvenile);
    let to_elder = scale_grams(Grams::new(adult), senesce_bp, 10_000)
        .get()
        .clamp(0, adult);
    let died = scale_grams(Grams::new(elder), elder_die_bp, 10_000)
        .get()
        .clamp(0, elder);

    (
        Cohorts {
            juvenile: Grams::new(juvenile - to_adult),
            adult: Grams::new(adult - to_elder + to_adult),
            elder: Grams::new(elder - died + to_elder),
        },
        Grams::new(died),
    )
}

/// 从三龄级里取走一份捕食量：幼体优先，但单次最多取走幼体的 60%。
///
/// 返回新的三龄级与实际取到的克数。取到的量可能小于请求（三档加起来不够），
/// 调用方按实际取到的量记账。
#[must_use]
pub fn take_from_cohorts(cohorts: Cohorts, amount: Grams) -> (Cohorts, Grams) {
    take_with_juvenile_cap(cohorts, amount, JUVENILE_TAKE_BP)
}

/// 从三龄级里按顺序扣掉一份出资（出生、杂交）：幼体 → 成体 → 老体，不设幼体上限。
///
/// 与 [`take_from_cohorts`] 的区别只在幼体那一档的上限：捕食是一次事件，一窝幼体
/// 不该被一口吃光；出资是亲代自己的账，按顺序扣到底才是对的。
#[must_use]
pub fn drain_from_cohorts(cohorts: Cohorts, amount: Grams) -> (Cohorts, Grams) {
    take_with_juvenile_cap(cohorts, amount, 10_000)
}

fn take_with_juvenile_cap(
    cohorts: Cohorts,
    amount: Grams,
    juvenile_cap_bp: i32,
) -> (Cohorts, Grams) {
    let want = amount.get().max(0);
    let juvenile = cohorts.juvenile.get().max(0);
    let adult = cohorts.adult.get().max(0);
    let elder = cohorts.elder.get().max(0);

    let juvenile_cap =
        juvenile.saturating_mul(i64::from(juvenile_cap_bp.clamp(0, 10_000))) / 10_000;
    let from_juvenile = want.min(juvenile_cap).clamp(0, juvenile);
    let remaining = want - from_juvenile;
    let from_adult = remaining.min(adult);
    let remaining = remaining - from_adult;
    let from_elder = remaining.min(elder);
    let taken = from_juvenile + from_adult + from_elder;

    (
        Cohorts {
            juvenile: Grams::new(juvenile - from_juvenile),
            adult: Grams::new(adult - from_adult),
            elder: Grams::new(elder - from_elder),
        },
        Grams::new(taken),
    )
}

/// 一个物种能否繁殖：只看成体，且仍受与总量相同的下限约束。
#[must_use]
pub fn can_reproduce_cohorts(cohorts: Cohorts, trophic: u8) -> bool {
    can_reproduce(cohorts.adult, trophic)
}

/// 为某物种的一个后代构建名字。
///
/// 计数器是名字的一部分，所以同一亲本的两次出生永不碰撞，这很重要，
/// 因为名字正是让 event 日志可读的东西。
#[must_use]
pub fn offspring_name(parent: &str, counter: u128) -> String {
    let mut name = String::with_capacity(parent.len() + 8);
    name.push_str(parent);
    name.push('\'');
    name.push_str(&counter.to_string());
    name.truncate(64);
    name
}

/// 下一个空闲的物种计数器。
#[must_use]
pub fn next_species_counter(state: &WorldState) -> u128 {
    state
        .ecology
        .species
        .iter()
        .map(|record| record.id.counter())
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

/// `nature.species.born` event 的 payload：亲本、子代和世界日。
///
/// 母方：`parent.raw()`，子方：`child.raw()`，以及 day。being 不回写 —— 一次出生
/// 被记录为关于物种的事实，而记录在案的种群只通过
/// 生物量变化，所以 payload 必须同时标识双方。
#[must_use]
pub fn birth_payload(parent: EntityId, child: EntityId, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(40);
    payload.extend_from_slice(&parent.raw().to_le_bytes());
    payload.extend_from_slice(&child.raw().to_le_bytes());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// 把 [`birth_payload`] 读回来。
#[must_use]
pub fn read_birth_payload(payload: &world_domain::Payload) -> Option<(EntityId, EntityId, u64)> {
    let mut reader = crate::nature::PayloadReader::new(payload);
    let parent = crate::nature::payload_entity(&mut reader)?;
    let child = crate::nature::payload_entity(&mut reader)?;
    let day = reader.u64()?;
    Some((parent, child, day))
}

/// 本 tick 出生的第 `offset` 个物种将收到的 id。
///
/// applier 对 `AddSpecies` 强制此顺序，正如对 `AddBeing` 一样，所以
/// system 不能凭空铸造 id。
#[must_use]
pub fn species_id_after(state: &WorldState, offset: u64) -> EntityId {
    let counter = next_species_counter(state).saturating_add(u128::from(offset));
    EntityId::from_parts(EntityKind::CreatureSpecies, counter)
        .expect("a species counter is always a representable entity id")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Region, WorldState};
    use world_domain::Grams;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 7;
        for counter in 1..=3u128 {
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
        for (counter, name, code) in [
            (1u128, "Grain", TROPHIC_PRODUCER),
            (2, "Grazer", TROPHIC_HERBIVORE),
            (3, "Wolf", TROPHIC_CARNIVORE),
        ] {
            state.ecology.species.push(SpeciesRecord {
                id: id(EntityKind::CreatureSpecies, counter),
                name: name.to_owned(),
                trophic_code: code,
            });
        }
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 1), Grams::new(2_000));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 2), Grams::new(500));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 3), Grams::new(100));
        state
    }

    #[test]
    fn trophic_codes_are_classified() {
        assert!(is_known_trophic(TROPHIC_PRODUCER));
        assert!(is_known_trophic(TROPHIC_CARNIVORE));
        assert!(!is_known_trophic(3));
        assert!(is_producer(0));
        assert!(!is_producer(1));
        assert!(is_consumer(1));
        assert!(is_consumer(2));
        assert!(!is_consumer(0));
        assert_eq!(trophic_name(0), "producer");
        assert_eq!(trophic_name(9), "unknown");
    }

    #[test]
    fn the_roster_is_the_source_of_truth_for_biomass() {
        let mut state = world();
        // 没有名册条目对应的账目行不得计数。
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 77), Grams::new(9_999));
        assert_eq!(total_biomass(&state), Grams::new(2_600));
        assert_eq!(
            producer_species(&state),
            vec![id(EntityKind::CreatureSpecies, 1)]
        );
        assert_eq!(
            herbivore_species(&state),
            vec![id(EntityKind::CreatureSpecies, 2)]
        );
        assert_eq!(
            carnivore_species(&state),
            vec![id(EntityKind::CreatureSpecies, 3)]
        );
        assert!(!is_known_species(
            &state,
            id(EntityKind::CreatureSpecies, 77)
        ));
        // 账目是原始存储，所以游离行可读；它只是不属于
        // 名册的总和，而不变量正是关于那个事实。
        assert_eq!(
            biomass_of(&state, id(EntityKind::CreatureSpecies, 77)),
            Grams::new(9_999)
        );
    }

    #[test]
    fn habitat_is_stable_and_derived_from_the_counter() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let first = habitat(&state, grain).expect("habitat");
        assert_eq!(habitat(&state, grain), Some(first));
        // Counter 1 % 3 = 1, counter 4 % 3 = 1: the same habitat.
        assert_eq!(
            habitat(&state, id(EntityKind::CreatureSpecies, 4)),
            Some(first)
        );
        assert!(shares_habitat(
            &state,
            grain,
            id(EntityKind::CreatureSpecies, 4)
        ));
        assert!(!shares_habitat(
            &state,
            grain,
            id(EntityKind::CreatureSpecies, 2)
        ));
    }

    #[test]
    fn an_empty_world_has_no_habitats() {
        let state = WorldState::default();
        assert_eq!(habitat(&state, id(EntityKind::CreatureSpecies, 1)), None);
        assert!(!shares_habitat(
            &state,
            id(EntityKind::CreatureSpecies, 1),
            id(EntityKind::CreatureSpecies, 1)
        ));
    }

    #[test]
    fn growth_fills_headroom_and_never_overshoots() {
        let capacity = Grams::new(1_000);
        assert_eq!(
            growth_grams(Grams::new(0), capacity, GROWTH_PER_DAY_BP),
            Grams::new(200)
        );
        assert_eq!(
            growth_grams(Grams::new(900), capacity, GROWTH_PER_DAY_BP),
            Grams::new(20)
        );
        assert_eq!(
            growth_grams(Grams::new(1_000), capacity, GROWTH_PER_DAY_BP),
            Grams::ZERO
        );
        assert_eq!(
            growth_grams(Grams::new(2_000), capacity, GROWTH_PER_DAY_BP),
            Grams::ZERO
        );
        // 没有生长率就没有增长。
        assert_eq!(growth_grams(Grams::new(0), capacity, 0), Grams::ZERO);

        // 一千天的增长也永不离开承载能力。
        let mut current = Grams::new(1);
        for _ in 0..1_000 {
            current = Grams::new(
                current.get() + growth_grams(current, capacity, GROWTH_PER_DAY_BP).get(),
            );
            assert!(current.get() <= capacity.get());
        }
        assert_eq!(current, capacity);
    }

    #[test]
    fn capacity_scales_with_the_region_and_its_health() {
        let state = world();
        let region = id(EntityKind::Region, 1);
        assert_eq!(base_producer_capacity(&state, region), Grams::new(1_000));
        assert_eq!(
            producer_capacity(&state, region, FULL_SCALE_BP),
            Grams::new(1_000)
        );
        assert_eq!(producer_capacity(&state, region, 5_000), Grams::new(500));
        assert_eq!(producer_capacity(&state, region, 0), Grams::ZERO);
        // 未知区域什么也不支持。
        assert_eq!(
            base_producer_capacity(&state, id(EntityKind::Region, 99)),
            Grams::ZERO
        );
    }

    #[test]
    fn birth_splits_without_creating_or_losing_a_gram() {
        for parent in [0i64, 1, 3, 400, 401, 2_000, 1_000_001] {
            let (kept, child) = birth_split(Grams::new(parent));
            assert_eq!(
                kept.get() + child.get(),
                parent,
                "birth of {parent} broke conservation"
            );
            assert!(kept.get() >= 0 && child.get() >= 0);
        }
        let (kept, child) = birth_split(Grams::new(1_000));
        assert_eq!(child, Grams::new(250));
        assert_eq!(kept, Grams::new(750));
    }

    #[test]
    fn reproduction_needs_a_minimum_standing_crop() {
        assert!(!can_reproduce(Grams::new(399), TROPHIC_PRODUCER));
        assert!(can_reproduce(Grams::new(400), TROPHIC_PRODUCER));
        assert!(!can_reproduce(Grams::new(1_000), 9));
    }

    #[test]
    fn transfers_conserve_the_total_exactly() {
        for (prey, predator, amount) in [
            (500i64, 100i64, 50i64),
            (500, 100, 0),
            (500, 100, 500),
            (500, 100, 9_999),
            (0, 100, 50),
            (7, 3, 4),
        ] {
            let before = prey + predator;
            let (after_prey, after_predator) =
                transfer(Grams::new(prey), Grams::new(predator), Grams::new(amount));
            assert_eq!(
                after_prey.get() + after_predator.get(),
                before,
                "transfer of {amount} from {prey} to {predator} lost mass"
            );
            assert!(after_prey.get() >= 0);
        }
    }

    #[test]
    fn extinction_is_a_threshold_not_a_sign() {
        assert!(is_extinct(Grams::ZERO));
        assert!(is_extinct(Grams::new(9)));
        assert!(!is_extinct(Grams::new(10)));
        assert!(!is_extinct(Grams::new(2_000)));
    }

    #[test]
    fn ids_are_allocated_in_order() {
        let state = world();
        let first = species_id_after(&state, 0);
        let second = species_id_after(&state, 1);
        assert_eq!(first.kind(), EntityKind::CreatureSpecies);
        assert_eq!(first.counter(), 4);
        assert_eq!(second.counter(), 5);
        assert_eq!(next_species_counter(&WorldState::default()), 1);
    }

    #[test]
    fn offspring_names_are_unique_and_bounded() {
        let long = "a".repeat(80);
        let name = offspring_name(&long, 12);
        assert!(name.len() <= 64);
        assert_ne!(offspring_name("Grain", 1), offspring_name("Grain", 2));
    }

    // --- R49 ---

    #[test]
    fn an_unregistered_species_reads_as_all_adults() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let cohorts = cohorts_of(&state, grain);
        assert_eq!(cohorts, Cohorts::all_adult(Grams::new(2_000)));
        assert_eq!(cohorts.total(), biomass_of(&state, grain));
    }

    #[test]
    fn aging_moves_mass_from_juvenile_to_adult_to_elder() {
        // 一天（day_share = 10,000）：幼体 3% 进成体，成体 0.4% 进老体。
        let before = Cohorts {
            juvenile: Grams::new(10_000),
            adult: Grams::new(10_000),
            elder: Grams::new(10_000),
        };
        let (after, died) = aging_step(before, 10_000);
        assert_eq!(after.juvenile, Grams::new(9_700));
        assert_eq!(after.adult, Grams::new(10_000 - 40 + 300));
        // 老体 1.2% 死亡：10,000 → 120 克离开账本，另加新进老体的 40 克。
        assert_eq!(died, Grams::new(120));
        assert_eq!(after.elder, Grams::new(10_000 - 120 + 40));
        assert_eq!(
            after.total().get() + died.get(),
            before.total().get(),
            "aging must conserve mass once the dead are counted"
        );
    }

    #[test]
    fn an_all_adult_species_never_loses_mass_to_old_age_in_its_first_pass() {
        // 没有老体时老体死亡为 0：默认世界第一年不该凭空少掉生物量。
        let before = Cohorts::all_adult(Grams::new(5_000));
        let (after, died) = aging_step(before, 5_000);
        assert_eq!(died, Grams::ZERO);
        assert_eq!(after.total(), before.total());
        assert!(after.elder > Grams::ZERO);
    }

    #[test]
    fn predation_prefers_juveniles_but_caps_at_sixty_percent() {
        let before = Cohorts {
            juvenile: Grams::new(1_000),
            adult: Grams::new(1_000),
            elder: Grams::new(1_000),
        };
        // 请求 900 克：幼体只肯给 60%（600），剩下 300 从成体拿。
        let (after, taken) = take_from_cohorts(before, Grams::new(900));
        assert_eq!(taken, Grams::new(900));
        assert_eq!(after.juvenile, Grams::new(400));
        assert_eq!(after.adult, Grams::new(700));
        assert_eq!(after.elder, Grams::new(1_000));
        assert_eq!(after.total().get(), before.total().get() - taken.get());
    }

    #[test]
    fn a_capped_juvenile_bite_falls_through_to_elders_when_adults_are_gone() {
        let before = Cohorts {
            juvenile: Grams::new(1_000),
            adult: Grams::ZERO,
            elder: Grams::new(500),
        };
        let (after, taken) = take_from_cohorts(before, Grams::new(900));
        assert_eq!(taken, Grams::new(900));
        assert_eq!(after.juvenile, Grams::new(400));
        assert_eq!(after.adult, Grams::ZERO);
        // 幼体只肯给 600，剩下 300 从老体拿：500 → 200。
        assert_eq!(after.elder, Grams::new(200));
    }

    #[test]
    fn a_drain_has_no_juvenile_cap() {
        let before = Cohorts {
            juvenile: Grams::new(1_000),
            adult: Grams::ZERO,
            elder: Grams::ZERO,
        };
        let (after, taken) = drain_from_cohorts(before, Grams::new(900));
        assert_eq!(taken, Grams::new(900));
        assert_eq!(after.juvenile, Grams::new(100));
    }

    #[test]
    fn succession_coefficient_runs_from_the_floor_to_full() {
        assert_eq!(succession_coefficient_bp(0), SUCCESSION_FLOOR_BP);
        assert_eq!(succession_coefficient_bp(10_000), 10_000);
        assert_eq!(succession_coefficient_bp(5_000), 6_000);
        assert_eq!(succession_coefficient_bp(-500), SUCCESSION_FLOOR_BP);
        assert_eq!(succession_coefficient_bp(20_000), 10_000);
    }

    #[test]
    fn degradation_collapses_maturity_immediately_and_recovery_is_daily() {
        // 退化到 7,000：成熟度从顶极立刻压到 7,000。
        assert_eq!(next_maturity(10_000, 7_000, 5_000), 7_000);
        // 没有退化时按半个世界日爬 5 bp。
        assert_eq!(next_maturity(7_000, 10_000, 5_000), 7_005);
        // 顶极封顶。
        assert_eq!(next_maturity(9_999, 10_000, 10_000), 10_000);
    }

    #[test]
    fn rescaling_keeps_the_target_total_and_the_shape() {
        let before = Cohorts {
            juvenile: Grams::new(1_000),
            adult: Grams::new(8_000),
            elder: Grams::new(1_000),
        };
        let after = before.rescaled(Grams::new(5_000));
        assert_eq!(after.total(), Grams::new(5_000));
        assert_eq!(after.juvenile, Grams::new(500));
        assert_eq!(after.adult, Grams::new(4_000));
        assert_eq!(after.elder, Grams::new(500));
    }

    #[test]
    fn an_empty_split_rescales_to_all_adults() {
        let empty = Cohorts {
            juvenile: Grams::ZERO,
            adult: Grams::ZERO,
            elder: Grams::ZERO,
        };
        assert_eq!(
            empty.rescaled(Grams::new(42)),
            Cohorts::all_adult(Grams::new(42))
        );
    }
}
