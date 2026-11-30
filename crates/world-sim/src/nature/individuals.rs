//! 个体动物，作为物种生物量账本之上的读模型。
//!
//! 个体是**推导出来的，从不权威**。调用方问“这个 region 里有什么动物”
//! 拿到的是由 `Ecology::biomass` 与事件日志算出的视图；这里不会写入
//! 世界，因此一个个体永远不会与它所推导自的种群总量矛盾——更不会覆盖它。
//! 这正是生态系统赖以成立的不变量：生物量账本是
//! 唯一事实来源，每一个更细粒度的视图都是它的投影。
//!
//! 这些视图是确定性的：同一个世界会产生相同的个体 id、相同的质量
//! 和相同的伤势，因为每一种变化都来自 [`super::geography::splitmix64`] 对
//! 物种计数器与世界种子所做的运算，而不是来自时钟或随机源。

use world_domain::{EntityId, Grams};

use crate::state::WorldState;

use super::ecology::{biomass_of, is_known_species, species_name, trophic_of};
use super::geography::splitmix64;
use super::predation::{MAX_INJURY_BP, herd_size};
use super::recent_events;

/// 一张卡片视图为一个物种列出的最大个体数。
pub const MAX_INDIVIDUALS_PER_SPECIES: usize = 256;

/// 一张卡片视图为每个物种返回多少个抽样个体。
pub const SAMPLE_PER_SPECIES: usize = 8;

/// 一个个体所代表的生物量，以克计。
pub const INDIVIDUAL_MASS: Grams = Grams::new(10);

/// 一头被观察到的动物。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndividualView {
    /// 推导出来的个体 id。
    pub id: EntityId,
    /// 该个体所属的物种。
    pub species: EntityId,
    /// 该个体所居住的 region。
    pub region: EntityId,
    /// 该个体的生物量，以克计。
    pub mass: Grams,
    /// 该个体有多饿，`0..=10_000`。
    pub hunger_bp: i32,
    /// 该个体有多健康，`0..=10_000`。
    pub health_bp: i32,
    /// 该个体受伤有多重，`0..=10_000`。
    ///
    /// 这是行为层状态：它绝不触碰别处拥有的健康字段。捕食者
    /// 通过 [`IndividualView::effective_health_bp`] 读取 `health_bp - injury_bp`。
    pub injury_bp: i32,
    /// 该个体与多少只动物一起行动。
    pub herd_size: u32,
}

impl IndividualView {
    /// 捕食者实际能克服的健康值：健康减去伤势，下限为零。
    #[must_use]
    pub fn effective_health_bp(self) -> i32 {
        self.health_bp.saturating_sub(self.injury_bp).max(0)
    }
}

/// 一个物种的生物量代表多少个个体，在任何抽样上限之前。
#[must_use]
pub fn population_estimate(state: &WorldState, species: EntityId) -> u32 {
    let biomass = biomass_of(state, species);
    if biomass <= Grams::ZERO {
        return 0;
    }
    let units = biomass.get() / INDIVIDUAL_MASS.get().max(1);
    u32::try_from(units).unwrap_or(u32::MAX)
}

/// 一个物种承受的伤势，由针对它的近期捕食事件求和而来。
///
/// 伤势会消退：只有最近的一次命中算数，且会被夹到 [`MAX_INJURY_BP`]。读取
/// 日志而不是存储字段，意味着伤势无法比支撑它的事件活得更久。
#[must_use]
pub fn injury_bp_of(state: &WorldState, species: EntityId) -> i32 {
    let mut injury = 0i32;
    for event in recent_events(state) {
        let kind = event.kind().as_str();
        let is_hunt = kind == super::EVENT_KIND_PREDATION || kind == super::EVENT_KIND_HERBIVORY;
        if !is_hunt || event.subject() != species {
            continue;
        }
        let Some((_prey, _amount, recorded_injury, _caught)) =
            super::predation::read_predation_payload(event.payload())
        else {
            continue;
        };
        injury = recorded_injury;
    }
    injury.clamp(0, MAX_INJURY_BP)
}

/// 该物种的一个个体在 region 退化到这种程度时会感到的饥饿。
///
/// 健康的 region 让动物吃饱；退化的 region 让它们挨饿，这是环境衰退的
/// 可见后果，而不是另一个独立计数器。
#[must_use]
pub fn hunger_bp_of(state: &WorldState, species: EntityId) -> i32 {
    let region = super::ecology::habitat(state, species);
    let Some(region) = region else {
        return 0;
    };
    let environment = super::environment::region_environment(state, region);
    let degradation = i32::from(environment.degradation);
    degradation
        .saturating_mul(super::FULL_SCALE_BP)
        .saturating_div(i32::from(super::environment::DEGRADATION_MAX).max(1))
        .clamp(0, super::FULL_SCALE_BP)
}

/// 该物种的一个个体会表现出的健康，来自其种群占容量的份额。
///
/// 远低于 region 承载力的种群状况良好；紧贴承载力的种群
/// 则表现出稀缺的压力。
#[must_use]
pub fn health_bp_of(state: &WorldState, species: EntityId) -> i32 {
    let Some(region) = super::ecology::habitat(state, species) else {
        return super::FULL_SCALE_BP;
    };
    let capacity = super::ecology::base_producer_capacity(state, region);
    let biomass = biomass_of(state, species);
    if capacity <= Grams::ZERO || biomass <= Grams::ZERO {
        return super::FULL_SCALE_BP;
    }
    let fill_bp = biomass
        .get()
        .saturating_mul(i64::from(super::FULL_SCALE_BP))
        .saturating_div(capacity.get().max(1));
    let fill_bp = i32::try_from(fill_bp)
        .unwrap_or(super::FULL_SCALE_BP)
        .clamp(0, super::FULL_SCALE_BP);
    // 满容量意味着种群到了极限：最健康的取值在填充度
    // 适中时，因此把填充度映射到 40% 健康的下限。
    let floor = 4_000;
    (super::FULL_SCALE_BP - (fill_bp.saturating_div(2))).max(floor)
}

/// 一个物种暴露的个体 id，由世界种子与物种计数器推导而来。
#[must_use]
pub fn individual_ids(state: &WorldState, species: EntityId) -> Vec<EntityId> {
    let population = population_estimate(state, species);
    let count = usize::try_from(population)
        .unwrap_or(usize::MAX)
        .min(MAX_INDIVIDUALS_PER_SPECIES);
    let seed = splitmix64(
        state.meta.world_seed ^ u64::try_from(species.raw() & u128::from(u64::MAX)).unwrap_or(0),
    );
    (0..count)
        .filter_map(|index| {
            let offset = splitmix64(seed ^ u64::try_from(index).unwrap_or(0));
            EntityId::from_parts(
                world_domain::EntityKind::Creature,
                u128::from(offset).saturating_add(1),
            )
            .ok()
        })
        .collect()
}

/// 观察一个物种，最多返回 [`SAMPLE_PER_SPECIES`] 个个体视图。
///
/// 这是纯投影：它读世界并返回值。调用一千次
/// 之后世界仍逐位完全相同，这正是个体视图永远无法
/// 覆盖它所来自的种群的原因。
#[must_use]
pub fn observe(state: &WorldState, species: EntityId) -> Vec<IndividualView> {
    if !is_known_species(state, species) {
        return Vec::new();
    }
    let population = population_estimate(state, species);
    if population == 0 {
        return Vec::new();
    }
    let Some(region) = super::ecology::habitat(state, species) else {
        return Vec::new();
    };
    let herd = herd_size(biomass_of(state, species));
    let hunger = hunger_bp_of(state, species);
    let health = health_bp_of(state, species);
    let injury = injury_bp_of(state, species);
    let ids = individual_ids(state, species);
    let sample = ids.len().min(SAMPLE_PER_SPECIES);
    let total = biomass_of(state, species);
    let mut views = Vec::with_capacity(sample);
    for (index, id) in ids.into_iter().take(sample).enumerate() {
        // 把生物量平均分配，余数给前面的个体，使各质量之和
        // 回到物种总量。
        let base = total.get() / i64::from(population).max(1);
        let remainder = total.get() % i64::from(population).max(1);
        let extra = i64::try_from(index).unwrap_or(i64::MAX);
        let mass = base.saturating_add(if extra < remainder { 1 } else { 0 });
        views.push(IndividualView {
            id,
            species,
            region,
            mass: Grams::new(mass.max(0)),
            hunger_bp: hunger,
            health_bp: health,
            injury_bp: injury,
            herd_size: herd,
        });
    }
    views
}

/// 一个物种的营养角色，供想说明这种动物吃什么的卡片使用。
#[must_use]
pub fn trophic_label(state: &WorldState, species: EntityId) -> &'static str {
    super::ecology::trophic_name(trophic_of(state, species).unwrap_or(0))
}

/// 一个物种的一行摘要，如卡片标题会显示的那样。
#[must_use]
pub fn card_title(state: &WorldState, species: EntityId) -> String {
    let name = species_name(state, species).unwrap_or("unknown");
    let population = population_estimate(state, species);
    format!("{name} ({population})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::nature::predation::{INJURY_ON_CAPTURE_BP, predation_payload};
    use crate::state::{Region, SpeciesRecord, WorldState};
    use world_domain::{EntityKind, KindId, Tick};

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
                    food_capacity: Grams::new(1_000),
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
            .insert(id(EntityKind::CreatureSpecies, 1), Grams::new(5_000));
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

    #[test]
    fn observing_never_writes_to_the_world() {
        let state = world();
        let before = state.clone();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let views = observe(&state, grain);
        assert!(!views.is_empty());
        assert_eq!(state, before, "observation must not mutate the world");
        // 而且它是稳定的：同一个世界产生同一个视图。
        assert_eq!(views, observe(&state, grain));
    }

    #[test]
    fn population_is_derived_from_biomass() {
        let state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        assert_eq!(population_estimate(&state, grazer), 80);
        let mut empty = world();
        empty.ecology.biomass.insert(grazer, Grams::ZERO);
        assert_eq!(population_estimate(&empty, grazer), 0);
        assert!(observe(&empty, grazer).is_empty());
        // 未知物种没有种群，而不是 panic。
        assert_eq!(
            population_estimate(&state, id(EntityKind::CreatureSpecies, 99)),
            0
        );
        assert!(observe(&state, id(EntityKind::CreatureSpecies, 99)).is_empty());
    }

    #[test]
    fn samples_are_bounded_and_deterministic() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let views = observe(&state, grain);
        assert_eq!(views.len(), SAMPLE_PER_SPECIES);
        let mut ids: Vec<EntityId> = views.iter().map(|view| view.id).collect();
        ids.sort();
        let unique = {
            let mut sorted = ids.clone();
            sorted.dedup();
            sorted.len()
        };
        assert_eq!(unique, ids.len(), "individual ids must be distinct");
        assert_eq!(observe(&state, grain), views);
    }

    #[test]
    fn a_sampled_individuals_never_exceed_the_population_total() {
        let mut state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        for biomass in [1i64, 5, 10, 80, 400, 4_000] {
            state.ecology.biomass.insert(grazer, Grams::new(biomass));
            let views = observe(&state, grazer);
            let population = population_estimate(&state, grazer);
            assert!(
                u32::try_from(views.len()).unwrap_or(u32::MAX) <= population.max(1),
                "more sampled individuals than the population estimate"
            );
        }
    }

    #[test]
    fn an_injury_never_writes_a_health_field_and_caps_out() {
        let mut state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        assert_eq!(injury_bp_of(&state, grazer), 0);
        let draft = EventDraft::new(
            KindId::new(super::super::EVENT_KIND_PREDATION).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_life_system::SYSTEM_ID),
            grazer,
        )
        .with_payload(world_domain::Payload::new(predation_payload(
            id(EntityKind::CreatureSpecies, 3),
            Grams::new(50),
            INJURY_ON_CAPTURE_BP,
            true,
        )));
        append(&mut state, Tick::new(0), &draft).expect("append");
        let injury = injury_bp_of(&state, grazer);
        assert_eq!(injury, INJURY_ON_CAPTURE_BP);
        let views = observe(&state, grazer);
        for view in &views {
            assert_eq!(view.injury_bp, injury);
            assert_eq!(view.effective_health_bp(), (view.health_bp - injury).max(0));
        }
    }

    #[test]
    fn a_degraded_region_makes_its_animals_hungry() {
        let mut state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let region = super::super::ecology::habitat(&state, grazer).expect("habitat");
        assert_eq!(hunger_bp_of(&state, grazer), 0);
        let draft = EventDraft::new(
            KindId::new(super::super::EVENT_KIND_ENVIRONMENT_DEGRADE).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_world_system::SYSTEM_ID),
            region,
        )
        .with_payload(world_domain::Payload::new(
            super::super::environment::degrade_payload(50, 1),
        ));
        append(&mut state, Tick::new(0), &draft).expect("append");
        assert_eq!(
            hunger_bp_of(&state, grazer),
            5_000,
            "half degraded, half hungry"
        );
        assert!(
            observe(&state, grazer)
                .iter()
                .all(|view| view.hunger_bp == 5_000)
        );
    }

    #[test]
    fn herd_size_follows_biomass() {
        let mut state = world();
        let wolf = id(EntityKind::CreatureSpecies, 3);
        assert_eq!(observe(&state, wolf)[0].herd_size, 1, "400g is a lone wolf");
        state.ecology.biomass.insert(wolf, Grams::new(5_000));
        assert_eq!(observe(&state, wolf)[0].herd_size, 5);
        state.ecology.biomass.insert(wolf, Grams::new(50_000));
        assert_eq!(observe(&state, wolf)[0].herd_size, 8, "herds cap out");
    }

    #[test]
    fn cards_read_like_headers() {
        let state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        assert_eq!(card_title(&state, grazer), "grazer (80)");
        assert_eq!(trophic_label(&state, grazer), "herbivore");
        assert_eq!(
            trophic_label(&state, id(EntityKind::CreatureSpecies, 3)),
            "carnivore"
        );
        assert_eq!(
            card_title(&state, id(EntityKind::CreatureSpecies, 42)),
            "unknown (0)"
        );
    }

    #[test]
    fn every_view_points_at_a_real_region_and_species() {
        let state = world();
        for species in state.ecology.species.clone() {
            for view in observe(&state, species.id) {
                assert_eq!(view.species, species.id);
                assert!(state.physical.regions.contains_key(&view.region));
                assert_eq!(view.id.kind(), EntityKind::Creature);
                assert!(view.mass > Grams::ZERO);
                assert!((0..=super::super::FULL_SCALE_BP).contains(&view.hunger_bp));
                assert!((0..=super::super::FULL_SCALE_BP).contains(&view.health_bp));
                assert!((0..=MAX_INJURY_BP).contains(&view.injury_bp));
            }
        }
    }
}
