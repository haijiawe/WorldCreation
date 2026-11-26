//! `aging`（id 46）：年龄与寿数，一天长一天，到寿数自然死亡（JOB-0101）。
//!
//! # 一个 tick 里做什么
//!
//! 1. **登记**：谁的表里没有年龄，就按世界种子抽一条命（生成期的人由此得到零到六十岁的
//!    起始年龄）；
//! 2. **变老**：活着的人年龄加一天；
//! 3. **寿终**：年龄到了寿数的人，翻 alive = false 并发一条 being.died，负载与
//!    [crate::systems::needs_system] 饿死时写的完全一样（8 字节 tick + 4 字节饥饿度），
//!    所以下游（编年史、丧亲、法律、体育）不需要知道这个人是怎么死的。
//!
//! # 它为什么不改别的表
//!
//! 年龄只写 [crate::state::Society::lives]，死人只翻 [crate::state::Being::alive]。
//! 「孩子不上工」「超过育龄不生育」两条判断是**读者**的事：
//! [crate::systems::occupation_system] 用 [crate::aging::can_work]，
//! [crate::systems::population_system] 用 [crate::aging::fertile_at]。一个系统只写一张表，
//! 冲突图才小，改规则也只需要改一处。
//!
//! # 确定性与成本
//!
//! 抽签用 [world_rng] 的 BeingTraits 流，作用域固定在 Tick::ZERO，所以同一个人在任何时刻
//! 被第一次看到都得到同一条命。每个人每天最多写一条变异与一条事件，成本与人数成线性。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Money, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor, Tick,
};

use crate::aging;
use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::system::{RngScope, System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_DIED;

/// Identifier of the aging system.
pub const SYSTEM_ID: SystemId = SystemId::new(46);

/// 一天等于二十四 tick，与地块系统同一个时钟。
pub const RUN_EVERY_TICKS: u32 = 24;

/// Cadence: once a day.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 讣告负载的长度：tick(8) + 饥饿度(4)，与饿死那条逐字节相同。
pub const DEATH_PAYLOAD_LEN: usize = 12;

/// Static description of the aging system.
///
/// 读人（谁活着、谁在哪）与钱包（遗产有多少），写社会层（年龄表与生死）、经济层（遗产转账）
/// 与政体层（无继承人时归国库）。
///
/// 这三张表是 JOB-0111 加的：在此之前一个人寿终，他的钱包就跟着人一起沉在那儿再也花不出去，
/// 等于把货币烧掉。现在分给同地点的活人，没有人继承才进国库。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[StateLens::Society, StateLens::Economy],
    &[StateLens::Society, StateLens::Economy, StateLens::Polity],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Hands out ages and takes people at their time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgingSystem;

impl AgingSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for AgingSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 抽签作用域钉在零时刻：起始年龄不该随「第一次被看见」是哪一天而变。
        let inception = RngScope::new(cx.state.meta.world_seed, SYSTEM_ID, Tick::ZERO);

        // 这一 tick 走掉的人。分两趟做：先定生死，再分遗产——分遗产时只能给「这一 tick 之后
        // 还活着」的人，否则同一天走的两个人会互相继承，钱在两个死人之间来回。
        let mut deaths: Vec<EntityId> = Vec::new();

        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }
            let seen = cx.state.society.lives.get(&being.id).copied();
            let before = match seen {
                Some(life) => life,
                None => {
                    // 第一次见到这个人：按种子给他一条命。新生儿与生成期的人走同一条路。
                    let fresh = aging::initial_life(inception, being.id, &cx.state.rules);
                    out.push(Mutation::SetBeingLife {
                        id: being.id,
                        age_days: fresh.age_days,
                        lifespan_days: fresh.lifespan_days,
                    });
                    fresh
                }
            };
            let after = before.aged();
            // 登记过的老居民每天加一天；刚登记的这一天不再加，免得一天长两岁。
            if seen.is_some() {
                out.push(Mutation::SetBeingLife {
                    id: being.id,
                    age_days: after.age_days,
                    lifespan_days: after.lifespan_days,
                });
            }
            if !after.is_spent() {
                continue;
            }
            out.push(Mutation::SetBeingAlive {
                id: being.id,
                value: false,
            });
            let kind = KindId::new(EVENT_KIND_BEING_DIED).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
            payload.extend_from_slice(&cx.tick.get().to_le_bytes());
            payload.extend_from_slice(&being.hunger.get().to_le_bytes());
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), being.id)
                    .with_payload(Payload::new(payload)),
            });
            deaths.push(being.id);
        }

        // 遗产：一人一份，余数给第一个继承人。同一个继承人可能同时继承好几个人，所以先在
        // 这里累加，末尾统一写一次——一 tick 一个人只许写一次钱包。
        //
        // 要结的不只是今天走的人：饿死（needs_system 翻的 alive）也留着一只钱包。所以这里
        // 把「今天走的」和「早就死了但钱包还没结」的两类人一起算进来，否则饿死的人的钱会
        // 永远沉在户头上，总量守恒就只是账面好看。同一个人只会被结一次——结完钱包是零，
        // 下一轮不再入选。
        let mut credits: BTreeMap<EntityId, Money> = BTreeMap::new();
        let mut treasury_gain = Money::ZERO;
        let mut settling: Vec<EntityId> = Vec::new();
        for being in cx.state.society.beings.values() {
            let dead = deaths.contains(&being.id) || !being.alive;
            if !dead {
                continue;
            }
            let purse = cx
                .state
                .economy
                .purses
                .get(&being.id)
                .copied()
                .unwrap_or(Money::ZERO);
            if purse.get() > 0 {
                settling.push(being.id);
            }
        }
        for dead in &settling {
            let purse = cx
                .state
                .economy
                .purses
                .get(dead)
                .copied()
                .unwrap_or(Money::ZERO);
            // 死者钱包清零：钱要么已经分给活着的人，要么进了国库，不能留在一个再也花不出去
            // 的户头上——那样「货币总量」会虚高，读数也就不再可信。
            out.push(Mutation::SetBeingPurse {
                id: *dead,
                value: Money::ZERO,
            });
            let location = cx
                .state
                .society
                .beings
                .get(dead)
                .map(|being| being.location);
            let heirs: Vec<EntityId> = cx
                .state
                .society
                .beings
                .values()
                .filter(|being| {
                    being.alive
                        && Some(being.location) == location
                        && being.id != *dead
                        && !deaths.contains(&being.id)
                })
                .map(|being| being.id)
                .collect();
            if heirs.is_empty() {
                // 一个活着的人都没有：这份钱归国库，仍然没有离开世界。
                treasury_gain = Money::new(treasury_gain.get().saturating_add(purse.get()));
                continue;
            }
            let shares = crate::inheritance::heir_shares(purse, heirs.len());
            for (heir, share) in heirs.iter().zip(shares) {
                let before = credits.get(heir).copied().unwrap_or(Money::ZERO);
                credits.insert(*heir, Money::new(before.get().saturating_add(share.get())));
            }
        }
        for (heir, credit) in credits {
            let purse = cx
                .state
                .economy
                .purses
                .get(&heir)
                .copied()
                .unwrap_or(Money::ZERO);
            out.push(Mutation::SetBeingPurse {
                id: heir,
                value: Money::new(purse.get().saturating_add(credit.get())),
            });
        }
        if treasury_gain.get() > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: treasury_gain,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, KindId};

    use super::*;
    use crate::aging::{self, DAYS_PER_YEAR};
    use crate::state::{Being, Location, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn here() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state_with(beings: u128) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: [(
                    region,
                    Region {
                        id: region,
                        name: "north".to_owned(),
                        climate_code: 0,
                        food_capacity: Grams::new(4_000),
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: [(
                    here(),
                    Location {
                        id: here(),
                        region,
                        name: "kaifeng".to_owned(),
                        food_stock: Grams::new(2_000),
                        food_capacity: Grams::new(2_600),
                        regen_per_tick: Grams::new(4),
                    },
                )]
                .into_iter()
                .collect(),
            },
            ..WorldState::default()
        };
        for counter in 1..=beings {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("resident {counter}"),
                    location: here(),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        AgingSystem::new()
            .run(&context, &mut changes)
            .expect("the system runs");
        changes.as_slice().to_vec()
    }

    fn lives(changes: &[Mutation]) -> Vec<(EntityId, u32, u32)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetBeingLife {
                    id,
                    age_days,
                    lifespan_days,
                } => Some((*id, *age_days, *lifespan_days)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_stranger_gets_an_age_and_is_not_aged_twice_on_the_same_day() {
        let state = state_with(2);
        let changes = run(&state);
        let written = lives(&changes);
        assert_eq!(written.len(), 2, "两个人都登记年龄，且当天不长岁");
        for (being, age_days, lifespan_days) in written {
            assert!(
                age_days < lifespan_days,
                "登记的人不会当场到寿（{being:?}）",
            );
            assert!(age_days < aging::STARTING_AGE_YEARS * DAYS_PER_YEAR);
        }
    }

    #[test]
    fn a_known_being_grows_exactly_one_day() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
        let changes = run(&state);
        assert_eq!(
            lives(&changes),
            vec![(being, 30 * DAYS_PER_YEAR + 1, 70 * DAYS_PER_YEAR)],
            "一天长一天，寿数不变",
        );
        assert!(
            changes
                .iter()
                .all(|mutation| !matches!(mutation, Mutation::SetBeingAlive { .. })),
            "还没到寿数，不该收尸",
        );
    }

    #[test]
    fn reaching_the_lifespan_kills_and_files_a_death_event() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state.society.lives.insert(
            being,
            aging::Life::new(70 * DAYS_PER_YEAR - 1, 70 * DAYS_PER_YEAR),
        );
        state
            .society
            .beings
            .get_mut(&being)
            .expect("the being")
            .hunger = BasisPoints::new(2_500);
        let changes = run(&state);
        assert!(
            changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingAlive { id, value: false } if *id == being
            )),
            "到寿数的人翻 alive = false",
        );
        let death = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .expect("一条讣告");
        assert_eq!(
            death.kind,
            KindId::new(EVENT_KIND_BEING_DIED).expect("kind")
        );
        assert_eq!(death.subject, being);
        let payload = death.payload.as_bytes();
        assert_eq!(payload.len(), DEATH_PAYLOAD_LEN);
        assert_eq!(&payload[0..8], &state.meta.tick.get().to_le_bytes());
        assert_eq!(&payload[8..12], &2_500_u32.to_le_bytes());
    }

    #[test]
    fn the_dead_are_left_alone() {
        let mut state = state_with(1);
        let being = id(EntityKind::Being, 1);
        state
            .society
            .beings
            .get_mut(&being)
            .expect("the being")
            .alive = false;
        state.society.lives.insert(
            being,
            aging::Life::new(30 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
        assert!(run(&state).is_empty(), "死人不再长岁，也不再发讣告");
    }

    #[test]
    fn the_first_look_is_the_same_life_whatever_the_tick() {
        let mut early = state_with(1);
        early.meta.tick = Tick::new(0);
        let mut late = state_with(1);
        late.meta.tick = Tick::new(24 * 400);
        let being = id(EntityKind::Being, 1);
        assert_eq!(
            lives(&run(&early)),
            lives(&run(&late)),
            "第几天被第一次看见，都不该换一条命",
        );
        assert_eq!(lives(&run(&early))[0].0, being, "登记的是这个人的年龄",);
    }

    #[test]
    fn the_meta_names_the_three_layers_a_death_touches() {
        let system = AgingSystem::new();
        let meta = system.meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::DecideLocal);
        // JOB-0111：寿终要分遗产，所以除了社会层（年龄与生死）还写经济层与政体层。
        assert_eq!(
            meta.writes,
            &[StateLens::Society, StateLens::Economy, StateLens::Polity,]
        );
        assert_eq!(meta.cadence, CADENCE);
        assert_eq!(RUN_EVERY_TICKS, 24);
    }
    #[test]
    fn a_starved_body_still_settles_its_purse_on_the_next_day() {
        // 饿死是 needs_system 翻的 alive，不经过这里；但钱不能就此沉在户头上，
        // 所以每天都要扫一遍「已经死了但钱包还没结」的人。
        let mut state = state_with(2);
        let starved = id(EntityKind::Being, 1);
        let survivor = id(EntityKind::Being, 2);
        state.society.beings.get_mut(&starved).expect("being").alive = false;
        state.economy.purses.insert(starved, Money::new(90));

        let written = purses(&run(&state));

        assert_eq!(
            written,
            vec![(starved, 0), (survivor, 90)],
            "已经死了一天的人也要把钱包交出来"
        );
    }

    /// 让某个人到达寿数：年龄等于寿数，下一次变老就寿终。
    fn at_the_end(state: &mut WorldState, being: EntityId) {
        state.society.lives.insert(
            being,
            aging::Life::new(70 * DAYS_PER_YEAR, 70 * DAYS_PER_YEAR),
        );
    }

    fn purses(changes: &[Mutation]) -> Vec<(EntityId, i64)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetBeingPurse { id, value } => Some((*id, value.get())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_dead_hand_their_purse_to_the_living_and_it_is_not_burned() {
        let mut state = state_with(3);
        let dying = id(EntityKind::Being, 1);
        at_the_end(&mut state, dying);
        state.economy.purses.insert(dying, Money::new(300));

        let changes = run(&state);
        let written = purses(&changes);

        // 死者清零，两个活人各得一半。
        assert!(
            written.contains(&(dying, 0)),
            "死者的钱包必须清零，否则钱留在一个再也花不出去的户头上"
        );
        let inherited: i64 = written
            .iter()
            .filter(|(being, _)| *being != dying)
            .map(|(_, value)| *value)
            .sum();
        assert_eq!(inherited, 300, "遗产一分不少地分给了活人");
        let heirs: Vec<i64> = written
            .iter()
            .filter(|(being, _)| *being != dying)
            .map(|(_, value)| *value)
            .collect();
        assert_eq!(heirs, vec![150, 150], "两人平分");
    }

    #[test]
    fn an_estate_without_heirs_goes_to_the_treasury() {
        let mut state = state_with(1);
        let dying = id(EntityKind::Being, 1);
        at_the_end(&mut state, dying);
        state.economy.purses.insert(dying, Money::new(250));

        let changes = run(&state);
        assert_eq!(purses(&changes), vec![(dying, 0)], "没人继承就清零");
        let donated: i64 = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .sum();
        assert_eq!(donated, 250, "孤老的钱归国库，仍然在世界里");
    }

    #[test]
    fn a_corpse_inherits_nothing_even_if_it_dies_the_same_day() {
        // 两个人同一天寿终：钱只能给还活着的那个人，不能给另一个也在今天走的人。
        let mut state = state_with(3);
        let first = id(EntityKind::Being, 1);
        let second = id(EntityKind::Being, 2);
        let survivor = id(EntityKind::Being, 3);
        at_the_end(&mut state, first);
        at_the_end(&mut state, second);
        state.economy.purses.insert(first, Money::new(100));
        state.economy.purses.insert(second, Money::new(100));

        let written = purses(&run(&state));
        assert_eq!(
            written,
            vec![(first, 0), (second, 0), (survivor, 200)],
            "两笔遗产都给了唯一的活人"
        );
    }
}
