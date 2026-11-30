//! 需求：饥饿与精力按 being 打算做什么而变动。
//!
//! 每个 being 都携带一个 intent（[`world_domain::BeingIntent`]，只由 proposal
//! 摄入写入 —— 见 [`crate::proposal`]）；本系统*读取*它，从不写它。intent
//! 把无人引导的 being 的单纯衰减变成有后果的选择：
//!
//! | intent | 饥饿 | 精力 |
//! |---|---|---|
//! | `Idle` | `+` [`HUNGER_PER_TICK`] | `-` [`ENERGY_PER_TICK`] |
//! | `Move` | `+` [`HUNGER_PER_TICK`] | `-` [`ENERGY_PER_TICK`] |
//! | `Forage`（食物在近旁） | `-` [`FORAGE_HUNGER_RELIEF`] | `-` [`FORAGE_ENERGY_COST`] |
//! | `Forage`（无食物） | `+` [`HUNGER_PER_TICK`] | `-` [`FORAGE_ENERGY_COST`] |
//! | `Rest` | `-` [`REST_HUNGER_RELIEF`] | `+` [`REST_ENERGY_RECOVERY`] |
//! | `Socialize` | `+` [`SOCIALIZE_HUNGER_COST`] | `-` [`SOCIALIZE_ENERGY_COST`] |
//!
//! `Move` 有意保留单纯衰减：走路不是在吃东西，而移动系统
//! 才是让它在时间上昂贵的东西。`Forage` 是唯一可能走向任一方向的 intent：它只在
//! 土地仍有食物处缓解饥饿（[`crate::cognition::has_food`] —— 市场谷物或
//! 该地点自己的库存）。两者皆无之处，搜寻花费与
//! 成功搜寻相同的精力，却一无所获，因此 being 按计划挨饿，而不是从
//! 空食橱里吃出东西。究竟哪个 being 真正取走库存中的食物，是
//! [`crate::systems::resource_system`] 的账；本系统只决定搜寻是否
//! 本可找到东西。
//!
//! 所有算术都是整数基点，在刻度两端夹取，因此
//! 从不被喂养的 being 最终达到 `10_000` 基点饥饿并死亡（被标记为死亡，
//! 其记录为历史保留），而 being 的精力永不跌破零。没有浮点、没有
//! 平台数学，也没有时钟。

use world_domain::{
    BasisPoints, BeingIntent, Cadence, CausedBy, EventActor, KindId, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::death::{DeathCause, append_death_cause};
use crate::error::SystemError;
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_DIED;

/// 需求系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(2);

/// `being.died` 事件 payload 的字节大小：`tick(8) hunger(4)`。
///
/// 事件的主体就是 being 本身，这让事件可以独立阅读：
/// payload 补充 being 是*何时*、*多饿*，两者都是小端整数。
pub const DEATH_PAYLOAD_LEN: usize = 12;

/// 一个 `Idle` 或 `Move` 的人每 tick 涨多少饥饿，基点。
///
/// # 1:1 重标（R9 第二阶段）
///
/// 这条不是独立调的，它是**从食物侧那根锚点反推出来的**，推导链四步、每步都能复核：
///
/// ```text
/// ① 一块地一年 85.7 吨谷，养 1,428 人      （R9 第一阶段锚点，见 CALIBRATION.md 第 3 节）
/// ② 每人每年 85,700 ÷ 1,428 = 60 公斤谷     （口径：一年只算主粮，不含副食）
/// ③ 每人每日 60 ÷ 365 = 0.164 公斤 → 记作 0.2 公斤（整数刻度上取整）
/// ④ 谷一公斤解 600 基点 → 0.2 公斤解 120 基点/日 → 一天 24 tick → **每 tick 5 基点**
/// ```
///
/// 于是「按这块地的产量吃饭」与「饥饿涨到满格」是同一把尺子：一天涨 120 基点，饿死要
/// 10,000 ÷ 120 ≈ **83 天**。现实里断粮只喝水约 30 天，83 天偏长，但方向与食物侧一致；
/// 这一轮的任务是让两侧同尺度，不是精修绝食曲线。
///
/// 旧值 50（一天 1,200 基点，8.3 天饿死）与食物侧差着整整一个数量级：那时候一天要吃
/// 2 公斤谷才不饿，而 1:1 的口粮是 0.2 公斤——**产得够、人却饿死**。R9 第一阶段只改了
/// 产量，这一条留在旧量纲上，六臂 deaths 因此涨到 2–7 倍、births 归零。
pub const HUNGER_PER_TICK: BasisPoints = BasisPoints::new(5);

/// `Idle` 或 `Move` 的 being 每 tick 损失的精力，以基点表示（`20` = 0.2%）。
pub const ENERGY_PER_TICK: BasisPoints = BasisPoints::new(20);

/// `Forage` 的 being 每 tick 缓解的饥饿，以基点表示。
pub const FORAGE_HUNGER_RELIEF: BasisPoints = BasisPoints::new(20);

/// `Forage` 的 being 每 tick 花费的精力，以基点表示。
pub const FORAGE_ENERGY_COST: BasisPoints = BasisPoints::new(30);

/// `Rest` 的 being 既不增加也不减少的饥饿，以基点表示。
///
/// 零，且刻意如此。这里曾是 50 bp —— 正好是 [`HUNGER_PER_TICK`] —— 这使
/// 一个休息中的 being 饥饿持平，而精力以每 tick 100 bp 回填。由于
/// `decide_intent` 在精力跌到 2,000 bp 时就休息，那会形成无限的
/// Forage/Rest 振荡，饥饿停在 8,000 bp 搜寻阈值之下：being
/// 可以永不进食而永生。休息恢复精力；它不填补胃。
pub const REST_HUNGER_RELIEF: BasisPoints = BasisPoints::new(0);

/// `Rest` 的 being 每 tick 恢复的精力，以基点表示。
pub const REST_ENERGY_RECOVERY: BasisPoints = BasisPoints::new(100);

/// `Socialize` 的 being 每 tick 增加的饥饿，以基点表示。
pub const SOCIALIZE_HUNGER_COST: BasisPoints = BasisPoints::new(30);

/// `Socialize` 的 being 每 tick 花费的精力，以基点表示。
pub const SOCIALIZE_ENERGY_COST: BasisPoints = BasisPoints::new(30);

/// 某个 intent 在一个 tick 内施加的 `(hunger, energy)` 增量，假定搜寻成功。
///
/// 以带符号基点返回，使调用方只需加一次、夹取一次；模块文档里的
/// 表格就是这个函数，两者应当一起读。这里的 `Forage`
/// 是食物近在身旁的版本 —— 运行路径调用的是 [`forage_deltas`]，
/// 因为一无所获的搜寻绝不能喂养任何人。
#[must_use]
pub const fn intent_deltas(intent: BeingIntent, rules: &crate::rules::WorldRules) -> (i32, i32) {
    match intent {
        BeingIntent::Idle | BeingIntent::Move => {
            (rules.hunger_per_tick_bp.get(), -ENERGY_PER_TICK.get())
        }
        BeingIntent::Forage => forage_deltas(true, rules),
        BeingIntent::Rest => (-REST_HUNGER_RELIEF.get(), REST_ENERGY_RECOVERY.get()),
        BeingIntent::Socialize => (SOCIALIZE_HUNGER_COST.get(), -SOCIALIZE_ENERGY_COST.get()),
    }
}

/// 一次觅食 tick 所施加的 `(hunger, energy)` 增量，取决于土地是否有食物。
///
/// 失败的搜寻不是免费的：它像成功搜寻一样烧掉 [`FORAGE_ENERGY_COST`]，并让
/// 饥饿按普通 [`HUNGER_PER_TICK`] 速率上升。这种不对称正是要点 —— 它
/// 让荒地上的人群死掉，而不是靠搜寻虚无永生。
#[must_use]
pub const fn forage_deltas(has_food: bool, rules: &crate::rules::WorldRules) -> (i32, i32) {
    if has_food {
        (-FORAGE_HUNGER_RELIEF.get(), -FORAGE_ENERGY_COST.get())
    } else {
        (rules.hunger_per_tick_bp.get(), -FORAGE_ENERGY_COST.get())
    }
}

/// 需求系统的静态描述。
///
/// 本系统是对 [`StateLens::Society`] 的读-改-写：它读取每个 being 的
/// 饥饿、精力与 intent，并把饥饿、精力与存活状态写回同一个
/// 聚合体。在两个列表中都声明同一个 lens 正是这个样子；这并
/// 不矛盾。intent 在此被读取，且只由 [`crate::proposal`] 写入，这就是为何
/// 本系统无法自行引导一个 being。
///
/// 它也**写入** [`StateLens::Narrative`]：being 饿死的那个 tick 就是
/// `being.died` 事件被追加的那个 tick，因为这是 crate 中唯一把
/// [`crate::state::Being::alive`] 置为 false 的地方。声明该 lens 是对
/// 该写入的诚实描述符。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society],
    &[StateLens::Society, StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// 按每个 being 的 intent 施加饥饿与精力变化。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NeedsSystem;

impl NeedsSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NeedsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }

            let intent = cx.state.society.intent_of(being.id);
            let (hunger_delta, energy_delta) = match intent {
                // 唯一其后果取决于世界的 intent：搜寻空地
                // 绝不能让任何人吃饱，否则食物库存就完全不再是约束。
                BeingIntent::Forage => forage_deltas(
                    crate::cognition::has_food(cx.state, being.location),
                    &cx.state.rules,
                ),
                other => intent_deltas(other, &cx.state.rules),
            };

            let hunger = being
                .hunger
                .get()
                .saturating_add(hunger_delta)
                .clamp(BasisPoints::ZERO.get(), BasisPoints::HUNDRED_PERCENT.get());
            if hunger != being.hunger.get() {
                out.push(Mutation::SetBeingHunger {
                    id: being.id,
                    value: BasisPoints::new(hunger),
                });
            }

            let energy = being
                .energy
                .get()
                .saturating_add(energy_delta)
                .clamp(BasisPoints::ZERO.get(), BasisPoints::HUNDRED_PERCENT.get());
            if energy != being.energy.get() {
                out.push(Mutation::SetBeingEnergy {
                    id: being.id,
                    value: BasisPoints::new(energy),
                });
            }

            if hunger >= BasisPoints::HUNDRED_PERCENT.get() {
                out.push(Mutation::SetBeingAlive {
                    id: being.id,
                    value: false,
                });
                // 死亡记录：这是 crate 中 `being.died` 的唯一产生者，
                // 且它恰好在标志被翻转之处触发，因此事件日志与
                // `alive` 计数不可能不一致。
                let kind = KindId::new(EVENT_KIND_BEING_DIED).map_err(|source| {
                    SystemError::InvalidChange {
                        system: SYSTEM_ID,
                        detail: source.to_string(),
                    }
                })?;
                let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
                payload.extend_from_slice(&cx.tick.get().to_le_bytes());
                payload.extend_from_slice(&hunger.to_le_bytes());
                // R5a：饿死不是从天上掉下来的，是**这个地点上的口粮压力**压垮的。
                // 需求侧唯一已被记录的事实就是出生事件，所以因果边指向本地点最近一条
                // `being.born`；找不到（还没有人在这里出生过）就是 `None`——那时把它
                // 补成任何别的东西都是编造，`worldctl explain` 会把这一环显式报成缺环。
                let mut draft = EventDraft::new(kind, EventActor::System(SYSTEM_ID), being.id)
                    .with_payload(Payload::new(payload));
                if let Some(cause) =
                    crate::event::latest_birth_at(cx.events, being.location).map(CausedBy::Event)
                {
                    draft = draft.with_caused_by(cause);
                }
                out.push(Mutation::AppendEvent { draft });
                append_death_cause(out, SYSTEM_ID, being.id, DeathCause::Hunger)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::Being;
    use crate::state::{Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state_with_being(hunger: i32, energy: i32, alive: bool) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        let being = id(EntityKind::Being, 1);

        let mut state = WorldState::default();
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "R".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(100),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [(
                location,
                crate::state::Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::new(10),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
            cities: std::collections::BTreeMap::new(),
        };
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(energy),
                alive,
            },
        );
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    #[test]
    fn hunger_rises_and_energy_falls() {
        let state = state_with_being(100, 100, true);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert_eq!(changes.len(), 2);
        assert_eq!(changes.as_slice()[0].field(), "hunger");
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=105");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=80");
    }

    #[test]
    fn values_clamp_instead_of_wrapping() {
        // 9,999 + 5 越过满格，所以这条测的仍然是「钳住而不是回绕」。
        let state = state_with_being(9_999, 10, true);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=10000");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=0");
        assert_eq!(changes.as_slice()[2].after_text(), "alive=false");
    }

    #[test]
    fn a_starving_being_emits_a_death_event() {
        let being = id(EntityKind::Being, 1);
        let mut state = state_with_being(9_999, 10, true);
        state.meta.tick = Tick::new(7);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");

        let events: Vec<_> = changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 2, "death + cause must be filed together");
        let draft = events[0];
        assert_eq!(draft.kind.as_str(), EVENT_KIND_BEING_DIED);
        assert_eq!(draft.subject, being, "the subject is the being that died");
        assert_eq!(
            draft.payload.as_bytes().len(),
            DEATH_PAYLOAD_LEN,
            "tick(8) hunger(4)"
        );
        assert_eq!(
            u64::from_le_bytes(draft.payload.as_bytes()[0..8].try_into().expect("8")),
            7,
            "the payload carries the tick of death"
        );
        assert_eq!(
            i32::from_le_bytes(draft.payload.as_bytes()[8..12].try_into().expect("4")),
            10_000,
            "the payload carries the hunger the being died at"
        );
        let cause = events[1];
        assert_eq!(cause.kind.as_str(), crate::death::EVENT_KIND_DEATH_CAUSE);
        assert_eq!(cause.subject, being);
        assert_eq!(
            cause.payload.as_bytes(),
            &[DeathCause::Hunger.code()],
            "hunger death must carry the hunger cause"
        );
    }

    #[test]
    fn a_living_being_emits_no_death_event() {
        let state = state_with_being(9_000, 10, true);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert!(
            changes
                .iter()
                .all(|mutation| !matches!(mutation, Mutation::AppendEvent { .. })),
            "only a death may append an event, got {:?}",
            changes.as_slice()
        );
    }

    #[test]
    fn dead_beings_are_left_alone() {
        let state = state_with_being(100, 100, false);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert!(changes.is_empty());
    }

    /// 在 `state` 上运行该系统，并把 `being` 的 intent 设为 `intent`。
    fn run_with_intent(state: &mut WorldState, being: EntityId, intent: BeingIntent) -> ChangeSet {
        state.society.intents.insert(being, intent);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(state), &mut changes)
            .expect("needs run");
        changes
    }

    /// 休息中的 being 恢复精力，但不从饥饿中恢复。
    ///
    /// 饥饿增量被断言为恰好持平，而不只是更小，因为
    /// 它所替代的缺陷正是 `REST_HUNGER_RELIEF == HUNGER_PER_TICK`：饥饿既不升
    /// 也不降，而精力在回填，这使 being 可以永远循环 Forage/Rest 而从不进食。
    /// 一个只要求「比之前没那么饿」的测试会在该缺陷上一直通过，
    /// 只要两个常量恰好不同，并且不会注意到它们变得相等。
    #[test]
    fn a_resting_being_recovers_energy_and_not_hunger() {
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Rest);
        let after: Vec<String> = changes
            .iter()
            .map(|mutation| mutation.after_text())
            .collect();
        assert!(
            !after.iter().any(|text| text.starts_with("hunger=")),
            "resting must not move hunger at all: {after:?}"
        );
        assert!(
            after.iter().any(|text| text == "energy=1100"),
            "resting must recover energy: {after:?}"
        );
    }

    /// 在 fixture 的唯一地点放上 `grams` 克食物。
    fn feed_the_land(state: &mut WorldState, grams: i64) {
        let location = id(EntityKind::Location, 1);
        state
            .physical
            .locations
            .get_mut(&location)
            .expect("the fixture location")
            .food_stock = Grams::new(grams);
    }

    #[test]
    fn a_foraging_being_where_food_grows_loses_hunger_faster_than_an_idle_one() {
        let mut idle = state_with_being(1_000, 1_000, true);
        feed_the_land(&mut idle, 50);
        let idle_changes = run_with_intent(&mut idle, id(EntityKind::Being, 1), BeingIntent::Idle);

        let mut forage = state_with_being(1_000, 1_000, true);
        feed_the_land(&mut forage, 50);
        let forage_changes =
            run_with_intent(&mut forage, id(EntityKind::Being, 1), BeingIntent::Forage);

        assert_eq!(idle_changes.as_slice()[0].after_text(), "hunger=1005");
        assert_eq!(forage_changes.as_slice()[0].after_text(), "hunger=980");
    }

    #[test]
    fn foraging_on_empty_ground_makes_a_being_hungrier_not_fed() {
        // 这里守卫的缺陷：`Forage` 曾经在无物可寻时也缓解饥饿，因此
        // 荒地上的人群可以靠搜寻空食橱永生。
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Forage);

        assert_eq!(
            changes.as_slice()[0].after_text(),
            "hunger=1005",
            "a failed search must not feed anyone"
        );
        assert_eq!(
            changes.as_slice()[1].after_text(),
            "energy=970",
            "but it still burns the same energy a successful search does"
        );
    }

    #[test]
    fn foraging_from_the_market_granary_counts_as_food_in_reach() {
        // `has_food` 接受地点自己的库存或其市场持有的谷物；这里
        // 钉住市场这一半，使对其中之一的改动不会静默地变成对另一者的改动。
        let mut state = state_with_being(1_000, 1_000, true);
        let location = id(EntityKind::Location, 1);
        state.economy.markets.insert(
            location,
            crate::state::Market {
                location,
                goods: [(
                    crate::GoodId::GRAIN,
                    crate::state::GoodLedger {
                        stock: Grams::new(10),
                        produced_last: Grams::ZERO,
                        consumed_last: Grams::ZERO,
                        price: world_domain::Money::ZERO,
                    },
                )]
                .into_iter()
                .collect(),
                tax_bp: BasisPoints::ZERO,
                // 直接插的账本没走过挂牌规则；这个测试只关心觅食判定，不关心制度。
                chartered_at: None,
            },
        );
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Forage);
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=980");
    }

    #[test]
    fn a_socializing_being_spends_energy_and_gets_hungrier() {
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Socialize);
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=1030");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=970");
    }

    #[test]
    fn a_moving_being_decays_like_an_idle_one() {
        assert_eq!(
            intent_deltas(BeingIntent::Move, &crate::rules::WorldRules::default()),
            intent_deltas(BeingIntent::Idle, &crate::rules::WorldRules::default())
        );
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Move);
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=1005");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=980");
    }

    #[test]
    fn the_system_never_writes_an_intent() {
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Socialize);
        assert!(
            changes.iter().all(|mutation| mutation.field() != "intent"),
            "needs must read the intent, never write it"
        );
    }
}
