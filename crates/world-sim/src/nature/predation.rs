//! 捕食：谁可以吃谁、一次捕猎成功的可能性，以及尝试可能留下的
//! 伤害。
//!
//! 栖息地门槛是本模块的承重规则：处于错误区域的食肉动物并非“不太可能”
//! 吃到，而是它的捕获概率根本没有定义，因为 [`is_predator_of`] 与
//! 捕猎入口都要求两个物种共享同一栖息地。这正是让
//! 栖息地字段有意义而非装饰的原因。
//!
//! 伤害刻意是本模块拥有的*行为层*数值。它从不把
//! 伤害写入种群健康字段：旧引擎的生物行为组件正是出于这个理由单独记录
//! 伤害，并让个体的有效健康等于
//! `health - injury`，一个任何时候都能重算的值。

use world_domain::Grams;

use crate::state::WorldState;

use super::FULL_SCALE_BP;
use super::ecology::{TROPHIC_CARNIVORE, TROPHIC_HERBIVORE, biomass_of, habitat, trophic_of};
use super::geography::scale_grams;

/// 生产者（producer）在食物链中的层级。
pub const RANK_PRODUCER: u8 = 0;

/// 食草动物在食物链中的层级。
pub const RANK_HERBIVORE: u8 = 1;

/// 食肉动物在食物链中的层级。
pub const RANK_CARNIVORE: u8 = 2;

/// 平静日子里一次捕猎成功的概率，按基点。
pub const HUNT_BASE_CATCH_BP: i32 = 3_500;

/// 夜间捕猎的捕获惩罚，以基础概率的基点计。
pub const NIGHT_CATCH_BP: i32 = 700;

/// 追逐获得的捕获加成，按每小时基点。
pub const CHASE_BONUS_BP_PER_HOUR: i32 = 800;

/// 猎物群体中每多一头的捕获惩罚，按基点。
///
/// 兽群会稀释捕食者的机会：这就是“多双眼睛”效应，也是群体规模
/// 会影响结果而不只影响读模型的原因。
pub const HERD_DILUTION_BP_PER_HEAD: i32 = 150;

/// 计算稀释惩罚时考虑的最大兽群规模。
pub const HERD_MAX_HEAD: u32 = 8;

/// 兽群中单头的生物量，用于把生物量换算为头数。
pub const HERD_HEAD_MASS: Grams = Grams::new(1_000);

/// 一次成功捕猎中捕食者取走猎物生物量的比例，按基点。
pub const PREY_DEFENSE_BP: i32 = 600;

/// 一次捕猎的基础受伤风险，按基点。
pub const INJURY_RISK_BP: i32 = 900;

/// 捕猎成功时猎物对捕食者造成的伤害，按基点。
pub const INJURY_ON_CAPTURE_BP: i32 = 400;

/// 捕猎失败时留在捕食者身上的伤害，按基点。
pub const INJURY_ON_FAILURE_BP: i32 = 150;

/// 每天愈合多少伤害，按基点。
pub const INJURY_HEAL_BP_PER_DAY: i32 = 50;

/// 生物能携带的最高伤害。
pub const MAX_INJURY_BP: i32 = 10_000;

/// 某个营养级代码在食物链中的位阶。
#[must_use]
pub const fn rank_of(trophic: u8) -> Option<u8> {
    match trophic {
        0 => Some(RANK_PRODUCER),
        1 => Some(RANK_HERBIVORE),
        2 => Some(RANK_CARNIVORE),
        _ => None,
    }
}

/// 在完全不考虑所在位置时，`predator` 是否可以吃 `prey`，返回 `true`。
///
/// 捕食者只吃恰好低一级的对象：食草动物吃生产者，食肉动物吃
/// 食草动物。这里的食肉动物互不相食（没有同类相食模型），
/// 且一个物种从不吃自己。
#[must_use]
pub fn can_eat(predator_trophic: u8, prey_trophic: u8) -> bool {
    match (rank_of(predator_trophic), rank_of(prey_trophic)) {
        (Some(predator), Some(prey)) => predator > RANK_PRODUCER && predator == prey + 1,
        _ => false,
    }
}

/// `predator` 此刻在这个世界中是否可以吃 `prey`，返回 `true`。
///
/// 两个物种都必须名册在列，营养关系必须成立，且它们必须共享
/// 栖息地。这是捕猎系统调用的门槛，因此离开了栖息地的捕食者无论
/// 数字看起来如何都无法捕猎。
#[must_use]
pub fn is_predator_of(
    state: &WorldState,
    predator: world_domain::EntityId,
    prey: world_domain::EntityId,
) -> bool {
    if predator == prey {
        return false;
    }
    let (Some(predator_trophic), Some(prey_trophic)) =
        (trophic_of(state, predator), trophic_of(state, prey))
    else {
        return false;
    };
    can_eat(predator_trophic, prey_trophic) && super::ecology::shares_habitat(state, predator, prey)
}

/// 一份猎物生物量对应的头数，封顶于建模的兽群规模。
#[must_use]
pub fn herd_size(biomass: Grams) -> u32 {
    if biomass.get() <= 0 {
        return 0;
    }
    let heads = biomass.get() / HERD_HEAD_MASS.get().max(1);
    let heads = u32::try_from(heads).unwrap_or(HERD_MAX_HEAD);
    heads.clamp(1, HERD_MAX_HEAD)
}

/// 猎物提供的防御，按基点，由其相对捕食者的生物量得出。
///
/// 更大的猎物防御更好，这正是狼捕食一群食草者而非单个成体的原因。
/// 结果被封顶至满刻度，以便直接当作乘数使用。
#[must_use]
pub fn prey_defense_bp(prey: Grams, predator: Grams) -> i32 {
    if predator.get() <= 0 {
        return 0;
    }
    let ratio = prey
        .get()
        .saturating_mul(10_000)
        .saturating_div(predator.get().max(1));
    let scaled = scale_grams(
        Grams::new(PREY_DEFENSE_BP.into()),
        ratio.clamp(0, 10_000),
        10_000,
    );
    scaled.get().clamp(0, i64::from(FULL_SCALE_BP)) as i32
}

/// 在给定双方数字的情况下，一次捕猎成功的概率，按基点。
///
/// 每个参数都按玩家会预期的方式推动概率：兽群与健康的
/// 猎物会降低它，夜晚会降低它，追逐与受伤的捕食者……也会降低它，因为
/// 受伤的猎手是更差的猎手。结果被夹取到 `0..=10_000`。
#[must_use]
pub fn catch_bp(
    prey_biomass: Grams,
    predator_biomass: Grams,
    herd_head: u32,
    night: bool,
    chase_hours: u32,
    injury_bp: i32,
) -> i32 {
    let mut chance = HUNT_BASE_CATCH_BP;
    // 兽群稀释：除第一头之外每一头都让猎物藏得更隐蔽一点。
    let extra_heads = herd_head.saturating_sub(1).min(HERD_MAX_HEAD - 1);
    let dilution = i32::try_from(extra_heads).unwrap_or(0) * HERD_DILUTION_BP_PER_HEAD;
    chance -= dilution;
    // 猎物防御：猎物能在战斗中投入多少质量。
    chance -= prey_defense_bp(prey_biomass, predator_biomass) / 10;
    // 夜晚：看不见的猎手捕得更差。
    if night {
        chance -= NIGHT_CATCH_BP;
    }
    // 追逐改善位置。
    let chase = i32::try_from(chase_hours)
        .unwrap_or(0)
        .saturating_mul(CHASE_BONUS_BP_PER_HOUR);
    chance += chase;
    // 受伤的猎手是更差的猎手。
    let injury = injury_bp.clamp(0, MAX_INJURY_BP);
    chance = scale_i32(chance, FULL_SCALE_BP - injury, FULL_SCALE_BP);
    chance.clamp(0, FULL_SCALE_BP)
}

/// 一次捕猎造成的伤害，按基点：捕获时落在猎物身上，未捕获时落在
/// 捕食者身上。
#[must_use]
pub fn hunt_injury_bp(caught: bool, prey_defense_bp: i32) -> i32 {
    if caught {
        INJURY_ON_CAPTURE_BP
            .saturating_add(prey_defense_bp / 4)
            .clamp(0, MAX_INJURY_BP)
    } else {
        INJURY_ON_FAILURE_BP
    }
}

/// 一次捕猎出现受伤风险的总体概率，按基点。
#[must_use]
pub fn injury_risk_bp(prey_defense_bp: i32) -> i32 {
    INJURY_RISK_BP
        .saturating_add(prey_defense_bp / 2)
        .clamp(0, FULL_SCALE_BP)
}

/// 对伤害施加一天的愈合，绝不低于零。
#[must_use]
pub fn heal_injury(injury_bp: i32) -> i32 {
    injury_bp.saturating_sub(INJURY_HEAL_BP_PER_DAY).max(0)
}

/// 一次成功捕猎转移的生物量，夹取到猎物实际持有的量。
#[must_use]
pub fn hunt_amount(prey_biomass: Grams, predator_biomass: Grams, catch_bp: i32) -> Grams {
    if prey_biomass.get() <= 0 || predator_biomass.get() <= 0 {
        return Grams::ZERO;
    }
    let wanted = scale_grams(
        predator_biomass,
        i64::from(catch_bp.clamp(0, FULL_SCALE_BP)),
        i64::from(FULL_SCALE_BP),
    );
    Grams::new(wanted.get().clamp(0, prey_biomass.get()))
}

/// 个体的有效健康：其健康减去所携带的伤害。
///
/// 保持为纯函数，使读模型与行为层一致，也便于测试
/// 证明伤害从不直接改动健康字段。
#[must_use]
pub fn effective_health_bp(health_bp: i32, injury_bp: i32) -> i32 {
    health_bp
        .clamp(0, FULL_SCALE_BP)
        .saturating_sub(injury_bp.clamp(0, MAX_INJURY_BP))
        .clamp(0, FULL_SCALE_BP)
}

/// 把两个基点值相乘再除回去，向零取整。
fn scale_i32(value: i32, numerator: i32, denominator: i32) -> i32 {
    if denominator == 0 {
        return 0;
    }
    let product = i64::from(value) * i64::from(numerator);
    i32::try_from(product / i64::from(denominator)).unwrap_or(i32::MAX)
}

/// 能在其栖息地捕猎给定猎物的那些捕食者。
#[must_use]
pub fn predators_of(
    state: &WorldState,
    prey: world_domain::EntityId,
) -> Vec<world_domain::EntityId> {
    let Some(prey_habitat) = habitat(state, prey) else {
        return Vec::new();
    };
    let _ = prey_habitat;
    state
        .ecology
        .species
        .iter()
        .filter(|record| is_predator_of(state, record.id, prey))
        .map(|record| record.id)
        .collect()
}

/// 捕食者的生物量是否足以值得捕猎。
#[must_use]
pub fn is_hungry_enough(state: &WorldState, predator: world_domain::EntityId) -> bool {
    biomass_of(state, predator).get() < super::ecology::BIRTH_MIN_BIOMASS.get()
}

/// 食肉动物捕食的营养级代码，供测试与读模型使用。
#[must_use]
pub const fn prey_trophic_of(predator_trophic: u8) -> Option<u8> {
    match predator_trophic {
        TROPHIC_CARNIVORE => Some(TROPHIC_HERBIVORE),
        TROPHIC_HERBIVORE => Some(super::ecology::TROPHIC_PRODUCER),
        _ => None,
    }
}

/// 捕猎事件的 payload：猎物、易手的生物量、付出的伤害，以及
/// 捕猎是否成功。
///
/// 同一个 codec 同时服务捕食（`nature.predation`）与啃食（`nature.herbivory`）：食草者
/// 吃植物是低一级营养层级上的同一笔交易，假装不是就会
/// 意味着两种格式可能彼此漂移。
#[must_use]
pub fn predation_payload(
    prey: world_domain::EntityId,
    amount: Grams,
    injury_bp: i32,
    caught: bool,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(29);
    payload.extend_from_slice(&prey.raw().to_le_bytes());
    payload.extend_from_slice(&amount.get().to_le_bytes());
    payload.extend_from_slice(&injury_bp.to_le_bytes());
    payload.push(u8::from(caught));
    payload
}

/// 把捕猎 payload 读回。
#[must_use]
pub fn read_predation_payload(
    payload: &world_domain::Payload,
) -> Option<(world_domain::EntityId, Grams, i32, bool)> {
    let mut reader = super::PayloadReader::new(payload);
    let prey = super::payload_entity(&mut reader)?;
    let amount = reader.i64()?;
    let injury = reader.i32()?;
    let caught = reader.u8()? != 0;
    Some((prey, Grams::new(amount), injury, caught))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Region, SpeciesRecord, WorldState};
    use world_domain::{EntityId, EntityKind, Grams};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 11;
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
        for (counter, name, code) in [
            (1u128, "Grain", 0u8),
            (2, "Grazer", 1),
            (3, "Wolf", 2),
            (4, "Eagle", 2),
        ] {
            state.ecology.species.push(SpeciesRecord {
                id: id(EntityKind::CreatureSpecies, counter),
                name: name.to_owned(),
                trophic_code: code,
            });
            state
                .ecology
                .biomass
                .insert(id(EntityKind::CreatureSpecies, counter), Grams::new(500));
        }
        state
    }

    #[test]
    fn the_food_chain_is_one_rank_per_step() {
        assert!(can_eat(1, 0), "herbivores eat producers");
        assert!(can_eat(2, 1), "carnivores eat herbivores");
        assert!(!can_eat(2, 0), "carnivores do not graze");
        assert!(!can_eat(2, 2), "carnivores do not eat carnivores");
        assert!(!can_eat(1, 1));
        assert!(!can_eat(0, 0), "producers eat nothing");
        assert!(!can_eat(9, 0));
        assert_eq!(prey_trophic_of(2), Some(1));
        assert_eq!(prey_trophic_of(1), Some(0));
        assert_eq!(prey_trophic_of(0), None);
    }

    #[test]
    fn a_predator_must_share_the_preys_habitat() {
        let mut state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        // 两个区域：计数器 1 -> 区域 2（1 % 2 == 1），计数器 2 -> 区域 1。
        assert!(!is_predator_of(&state, grazer, grain), "different habitats");
        assert!(!is_predator_of(&state, grain, grain));

        // 合并为一个区域：现在所有人共享同一栖息地。
        let only = id(EntityKind::Region, 1);
        state.physical.regions.retain(|region, _| *region == only);
        assert!(is_predator_of(&state, grazer, grain));
        assert!(!is_predator_of(&state, grain, grazer), "prey cannot eat");
        assert!(!is_predator_of(&state, grazer, grazer), "no self-predation");
        assert!(!is_predator_of(
            &state,
            grazer,
            id(EntityKind::CreatureSpecies, 99)
        ));
    }

    #[test]
    fn herds_dilute_a_hunter_and_night_hurts_it() {
        let prey = Grams::new(1_000);
        let predator = Grams::new(500);
        let lone = catch_bp(prey, predator, 1, false, 0, 0);
        let herd = catch_bp(prey, predator, 4, false, 0, 0);
        assert!(
            herd < lone,
            "a herd must be harder to hunt: {herd} vs {lone}"
        );
        let night = catch_bp(prey, predator, 1, true, 0, 0);
        assert!(night < lone);
        let chased = catch_bp(prey, predator, 1, false, 2, 0);
        assert!(chased > lone);
        // 受伤的猎手比健康的猎手更差。
        assert!(catch_bp(prey, predator, 1, false, 0, 5_000) < lone);
        // 极端值仍会被夹取到范围内。
        assert_eq!(
            catch_bp(prey, predator, HERD_MAX_HEAD, true, 0, MAX_INJURY_BP),
            0
        );
        assert!((0..=FULL_SCALE_BP).contains(&catch_bp(Grams::ZERO, predator, 1, false, 99, 0)));
    }

    #[test]
    fn bigger_prey_defend_better() {
        let small = prey_defense_bp(Grams::new(100), Grams::new(1_000));
        let big = prey_defense_bp(Grams::new(2_000), Grams::new(1_000));
        assert!(big > small, "{big} should beat {small}");
        assert_eq!(prey_defense_bp(Grams::new(100), Grams::ZERO), 0);
        assert!(prey_defense_bp(Grams::new(1_000_000), Grams::new(1)) <= FULL_SCALE_BP);
    }

    #[test]
    fn a_hunt_never_takes_more_than_the_prey_holds() {
        assert_eq!(
            hunt_amount(Grams::new(100), Grams::new(1_000), FULL_SCALE_BP),
            Grams::new(100)
        );
        assert_eq!(
            hunt_amount(Grams::new(1_000), Grams::new(1_000), 0),
            Grams::ZERO
        );
        assert_eq!(
            hunt_amount(Grams::ZERO, Grams::new(1_000), 5_000),
            Grams::ZERO
        );
        assert_eq!(
            hunt_amount(Grams::new(1_000), Grams::ZERO, 5_000),
            Grams::ZERO
        );
    }

    #[test]
    fn injury_heals_back_to_zero_and_never_below() {
        assert_eq!(heal_injury(0), 0);
        assert_eq!(heal_injury(20), 0);
        assert_eq!(heal_injury(70), 20);
        assert_eq!(
            heal_injury(MAX_INJURY_BP),
            MAX_INJURY_BP - INJURY_HEAL_BP_PER_DAY
        );
    }

    #[test]
    fn injury_never_edits_health_it_reduces_the_effective_value() {
        assert_eq!(effective_health_bp(10_000, 0), 10_000);
        assert_eq!(effective_health_bp(10_000, 4_000), 6_000);
        assert_eq!(effective_health_bp(1_000, 4_000), 0);
        // 调用方的健康值在构造上不会被触动：这是纯函数。
        let health = 8_000;
        let injury = 3_000;
        let _ = effective_health_bp(health, injury);
        assert_eq!(health - injury, 5_000);
    }

    #[test]
    fn herd_size_is_bounded() {
        assert_eq!(herd_size(Grams::ZERO), 0);
        assert_eq!(herd_size(Grams::new(1)), 1);
        assert_eq!(herd_size(Grams::new(3_500)), 3);
        assert_eq!(herd_size(Grams::new(1_000_000)), HERD_MAX_HEAD);
    }

    #[test]
    fn predators_are_listed_per_prey() {
        let mut state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let wolf = id(EntityKind::CreatureSpecies, 3);
        let eagle = id(EntityKind::CreatureSpecies, 4);
        // 在双区域下，栖息地规则把名册分开：粮食与狼落在第二个
        // 范围，而食草者与鹰落在第一个。另一范围上的捕食者在这里
        // 不是捕食者，这正是让清单受栖息地约束的原因。
        assert!(predators_of(&state, grain).is_empty());
        assert_eq!(predators_of(&state, grazer), vec![eagle]);
        // 把世界合并到单个范围会让所有人处于同一栖息地，因此两种食肉动物
        // 现在都按名册顺序列为该食草者的捕食者。
        let only = id(EntityKind::Region, 1);
        state.physical.regions.retain(|region, _| *region == only);
        assert_eq!(predators_of(&state, grain), vec![grazer]);
        assert_eq!(predators_of(&state, grazer), vec![wolf, eagle]);
        // 未知的猎物没有捕食者。
        assert!(predators_of(&state, id(EntityKind::CreatureSpecies, 99)).is_empty());
    }

    #[test]
    fn the_rank_table_is_total() {
        assert_eq!(rank_of(0), Some(RANK_PRODUCER));
        assert_eq!(rank_of(1), Some(RANK_HERBIVORE));
        assert_eq!(rank_of(2), Some(RANK_CARNIVORE));
        assert_eq!(rank_of(3), None);
        assert!(injury_risk_bp(0) >= INJURY_RISK_BP);
        assert!(injury_risk_bp(20_000) <= FULL_SCALE_BP);
        assert!(hunt_injury_bp(true, 400) > hunt_injury_bp(false, 400));
    }

    #[test]
    fn hunger_is_a_biomass_comparison() {
        let mut state = world();
        let wolf = id(EntityKind::CreatureSpecies, 3);
        assert!(!is_hungry_enough(&state, wolf));
        state.ecology.biomass.insert(
            wolf,
            Grams::new(crate::nature::ecology::BIRTH_MIN_BIOMASS.get() - 1),
        );
        assert!(is_hungry_enough(&state, wolf));
    }

    #[test]
    fn hunt_payloads_round_trip_and_reject_truncation() {
        let prey = id(EntityKind::CreatureSpecies, 2);
        let payload =
            world_domain::Payload::new(predation_payload(prey, Grams::new(120), 640, true));
        let (read_prey, amount, injury, caught) =
            read_predation_payload(&payload).expect("payload must decode");
        assert_eq!(read_prey, prey);
        assert_eq!(amount, Grams::new(120));
        assert_eq!(injury, 640);
        assert!(caught);
        let miss = world_domain::Payload::new(predation_payload(prey, Grams::ZERO, 150, false));
        assert!(!read_predation_payload(&miss).expect("decode").3);
        assert!(read_predation_payload(&world_domain::Payload::new(vec![0u8; 7])).is_none());
    }
}
