//! Movement：being 走向它 intent 所指之处。
//!
//! 本切片中的状态不携带坐标，也不携带邻接关系，因此“去哪儿”只能
//! 由物理地图本身确定性地得出：
//!
//! * `Forage` 走向**自身所在区域**里最富饶的地点，且仅当那个地点
//!   严格比它脚下的地点有更多食物。觅食是在附近找吃的：一个
//!   已经站在本区域最富饶牧场上的 being 没有理由离开，而
//!   一个 being 也不能因为别的洲这个 tick 长了更多草，就瞬移到
//!   星球另一端。（旧规则把每个觅食的 being 都走向**全世界**唯一最富饶的
//!   地点，结果每个区域都被抽干汇到一点。）
//! * `Socialize` 走向**自身所在区域**里最繁忙、且**还有空位**的地点，
//!   这里的“空位”取出生规则所用的承载上限
//!   （`Location::food_capacity / 16 g`，见
//!   [`crate::systems::population_system::capacity_for`]）。达到或超过承载上限的地点
//!   不是社交目的地：它满了。单个目的地在一个 tick 内接纳的 being 数
//!   受那里剩余席位限制，并按 [`EntityId`] 升序分配，因此
//!   人群不会把两次人口增长之间的一个山谷塞爆。
//! * `Socialize` 只会走向**明显**比脚下更拥挤的人群：至少
//!   `here + [`SOCIALIZE_CROWD_GAP`]` 个 being，在出厂配置的 gap 为一的情形下即严格更
//!   繁忙。没有这个滞回，每个带 `Belong` 目标的 being 都会追同一个
//!   “最繁忙之处”：人群把它填满，次繁忙的成为目标，而一旦
//!   腾出一个席位，第一个地点又成了最繁忙的。在参照世界实测
//!   （`realistic_earth`，种子 3，600 ticks），在区域本地化与 gap 之前：15,115 次
//!   迁移，其中 10,323 次跨区域，7,277 次是 `A -> B -> A` 往返。
//!   两者都加上之后：7,655 次迁移，5,785 次跨区域，1,884 次往返。剩下的
//!   大多属于迁徙系统（`nature_life_system`），它自行迁移、不在
//!   本 job 范围内：把它关掉，这个系统在那个世界里**一个人也不搬**。
//! * `Move` 沿用下方朴素的饥饿规则：一个饥饿的 being 身处无食物之处时，
//!   走向本区域内 id 最小且有食物的地点，只有本区域完全没有食物时
//!   才看向世界其余部分；
//! * `Idle` 与 `Rest` 不离开它们所在的地点。
//!
//! intent 在这里只被*读取*，从不写入：只有 [`crate::proposal`] 能设置它。移动是
//! 每 tick 一次迁移，这正是此处“一步”的含义。该系统完全不抽取
//! 随机性，按契约：移动是纯整数逻辑。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, BeingIntent, Cadence, EntityId, EventActor, Grams, KindId, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::systems::population_system::capacity_for;

/// 移动系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(3);

/// `Move` 的 being 寻找更好去处所需的饥饿阈值，以 basis points 计。
pub const HUNGER_MOVE_THRESHOLD: BasisPoints = BasisPoints::new(2_000);

/// 一个目的地要比该 being 当前所在地多容纳多少 being，
/// `Socialize` 才会走向那里。
///
/// 读作“至少 `here + SOCIALIZE_CROWD_GAP`”，因此 gap 为一表示严格更繁忙，
/// gap 为零则意味着“不比这里更好”，即每个 being 每个 tick 都走路。这个 gap
/// 的存在是为了阻止模块文档里描述的旋转木马：一个仅仅多一个
/// being 的目的地，是下一 tick 就会翻回去的抛硬币。它是绝对值而非比例，因为
/// 普查世界里每个地点有 70–90 个 being：2 倍规则在那里永不触发，
/// 而行走通道——JOB-0023 的生育门所依赖的路径——就此死掉。
pub const SOCIALIZE_CROWD_GAP: u32 = 1;

/// 一个 tick 的迁移记录所使用的事件类型。
///
/// 每 tick 一个事件，而不是每个 being 一个：日志既给人看也给地图层读，而
/// 每分钟一千行单人移动会把编年史里其余每个事件都埋掉。payload
/// 用迈出这一步的 being 命名每一步，因此编年史可以逐个 being 重建，
/// 而地图层在读取时把这些步骤折叠成区域流量。
pub const EVENT_KIND_MOVES: &str = "society.beings_moved";

/// 一个移动事件最多携带多少步。
///
/// 普查世界里繁忙的 tick 会迁移几十个 being，因此大多数 tick 一个事件就装得下。
/// 走得更多的 tick 会拆到连续多个事件里而不是被截断：记录
/// 要完整，而 64 步是 3,076 字节 payload，远在一份快照的份量之内。
pub const MAX_STEPS_PER_EVENT: usize = 64;

/// 移动事件中一个 being 从一个地点走到另一个地点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovedStep {
    /// 该 being 离开的地点。
    pub from: EntityId,
    /// 该 being 抵达的地点。
    pub to: EntityId,
    /// 走了路的那个 being。
    pub being: EntityId,
}

/// 编码移动事件的 payload：先是步数，然后是各步。
///
/// 布局，全小端：`steps: u32`，随后每步 `from: 16 bytes`、
/// `to: 16 bytes`, `being: 16 bytes`.
#[must_use]
pub fn movement_payload(steps: &[MovedStep]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(4 + steps.len() * 48);
    payload.extend_from_slice(&(u32::try_from(steps.len()).unwrap_or(u32::MAX)).to_le_bytes());
    for step in steps {
        payload.extend_from_slice(&step.from.raw().to_le_bytes());
        payload.extend_from_slice(&step.to.raw().to_le_bytes());
        payload.extend_from_slice(&step.being.raw().to_le_bytes());
    }
    payload
}

/// 把移动 payload 读回成它的步骤。
///
/// 对不符合 `movement_payload` 布局的 payload 返回 `None`，因此一个
/// 被截断的 payload，或按更早的流聚合格式（每流 36 字节）写成的 payload，
/// 会被跳过而不是被误读。
#[must_use]
pub fn read_movement_payload(payload: &Payload) -> Option<Vec<MovedStep>> {
    let bytes = payload.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    let found = usize::try_from(u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?)).ok()?;
    if bytes.len() != 4 + found * 48 {
        return None;
    }
    let mut steps = Vec::with_capacity(found);
    for index in 0..found {
        let at = 4 + index * 48;
        let from = u128::from_le_bytes(bytes.get(at..at + 16)?.try_into().ok()?);
        let to = u128::from_le_bytes(bytes.get(at + 16..at + 32)?.try_into().ok()?);
        let being = u128::from_le_bytes(bytes.get(at + 32..at + 48)?.try_into().ok()?);
        steps.push(MovedStep {
            from: EntityId::from_raw(from).ok()?,
            to: EntityId::from_raw(to).ok()?,
            being: EntityId::from_raw(being).ok()?,
        });
    }
    Some(steps)
}

/// 移动系统的静态描述。
///
/// 它遍历 beings（ [`StateLens::Society`] ）、它们的 intents（同一 lens）以及它们的
/// 地点（ [`StateLens::Physical`] ）来决定谁移动，并且只写 being 的
/// 地点。囚犯从 `law.verdict` 事实中读出（ [`StateLens::Narrative`] ），并
/// 留在原地：一份允许囚犯走开的判决就不成其为判决。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// 按 being 的 intent 移动它们。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MovementSystem;

impl MovementSystem {
    /// 创建该系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for MovementSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 下面每个目的地都是本 tick 状态的纯函数，而该状态
        // 在 `run` 位于栈上期间不会变化（applier 在它返回之后才落定
        // 变更集）。因此每一项每 tick 至多解析一次，而不是每个 being 一次。
        // 在循环内部解析它们，会让这个系统变成 O(beings x locations x beings)。
        // `busiest_location_with_room` 只读起点所在地的区域，因此每区域
        // 一个条目就是精确的：参照世界 7 个区域，而不是 1000 个 being。
        let mut busiest: BTreeMap<EntityId, Option<EntityId>> = BTreeMap::new();
        // `best_food_with_room` 只读起点所在地的区域，因此每区域
        // 一个条目就是精确的：参照世界 7 个区域，而不是 1000 个 being。
        let mut best_food: BTreeMap<EntityId, Option<(i64, EntityId)>> = BTreeMap::new();
        // `forage_best` 只读起点所在地的区域，因此每区域一个条目
        // 就是精确的：参照世界 7 个区域，而不是 1000 个 being。
        let mut forage_best: BTreeMap<EntityId, Option<(i64, EntityId)>> = BTreeMap::new();
        // 每个地点的居民数，每 tick 只统计一次（见 [`residents_by_location`]）；
        // 下方的拥挤上限从中读取。在遇到第一个社交中的 being 之前为 `None`。
        let mut residents: Option<BTreeMap<EntityId, u32>> = None;
        // 本 tick 的变更集已按目的地发出的席位。being 按 id 升序
        // 被接纳，因此分配是确定性的。
        let mut admitted: BTreeMap<EntityId, u32> = BTreeMap::new();
        // 本 tick 谁去了哪里，每个 being 一条。最后作为事件记录：
        // 编年史保持可读（每 tick 的批次一行），而记录保持完整
        // （每一步都点名 being），这才使得历史可以逐个 being 重建。
        let mut moves: Vec<MovedStep> = Vec::new();

        let imprisoned = crate::law::prison_terms(cx.state, cx.tick);

        for being in cx.state.society.beings.values() {
            if !being.alive || imprisoned.contains_key(&being.id) {
                continue;
            }
            let Some(current) = cx.state.physical.locations.get(&being.location) else {
                continue;
            };
            let target = match cx.state.society.intent_of(being.id) {
                BeingIntent::Idle | BeingIntent::Rest => continue,
                BeingIntent::Forage => {
                    let counts = residents.get_or_insert_with(|| residents_by_location(cx.state));
                    let candidate = *forage_best.entry(current.region).or_insert_with(|| {
                        best_food_with_room(cx.state, counts, Some(current.region))
                    });
                    match candidate {
                        // 觅食是本地化的且只向上走：不跨区域瞬移，
                        // 也不远离食物。这里重做席位检查，是因为被
                        // 缓存的候选是在本 tick 接纳任何人之前选出的。
                        Some((stock, id))
                            if stock > current.food_stock.get()
                                && has_a_seat(counts, &admitted, id, cx.state) =>
                        {
                            admitted.insert(id, admitted.get(&id).copied().unwrap_or(0) + 1);
                            Some(id)
                        }
                        _ => None,
                    }
                }
                BeingIntent::Socialize => {
                    let counts = residents.get_or_insert_with(|| residents_by_location(cx.state));
                    let candidate = *busiest.entry(current.region).or_insert_with(|| {
                        busiest_location_with_room(cx.state, counts, current.region)
                    });
                    // 只有明显更多的同伴才值得社交者挪动，
                    // 超过它已有的。没有这个 gap，每个 being 都追同一群人，人群
                    // 填满目的地，下一个又变成“最繁忙”，山谷
                    // 便在一轮轮清空与回填中循环（读数见模块文档）。
                    let here = counts.get(&current.id).copied().unwrap_or(0);
                    match candidate {
                        Some(id) if id != current.id && clearly_busier(counts, id, here) => {
                            let cap = cx
                                .state
                                .physical
                                .locations
                                .get(&id)
                                .map_or(0, |location| capacity_for(location.food_capacity));
                            let taken = counts.get(&id).copied().unwrap_or(0)
                                + admitted.get(&id).copied().unwrap_or(0);
                            if taken < cap {
                                admitted.insert(id, admitted.get(&id).copied().unwrap_or(0) + 1);
                                Some(id)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                }
                BeingIntent::Move => {
                    if being.hunger < cx.state.rules.move_hunger_bp
                        || current.food_stock > Grams::ZERO
                    {
                        continue;
                    }
                    let counts = residents.get_or_insert_with(|| residents_by_location(cx.state));
                    let region = current.region;
                    let candidate = *best_food
                        .entry(region)
                        .or_insert_with(|| best_food_with_room(cx.state, counts, None));
                    match candidate {
                        Some((_, id)) if has_a_seat(counts, &admitted, id, cx.state) => {
                            admitted.insert(id, admitted.get(&id).copied().unwrap_or(0) + 1);
                            Some(id)
                        }
                        _ => None,
                    }
                }
            };
            let Some(target) = target else {
                continue;
            };
            if target == current.id {
                continue;
            }
            out.push(Mutation::SetBeingLocation {
                id: being.id,
                location: target,
            });
            moves.push(MovedStep {
                from: current.id,
                to: target,
                being: being.id,
            });
        }

        for chunk in moves.chunks(MAX_STEPS_PER_EVENT) {
            out.push(Mutation::AppendEvent {
                draft: move_event(chunk)?,
            });
        }
        Ok(())
    }
}

/// 用本 tick 若干步骤构造一个移动事件。
///
/// 事件按最繁忙的起点地点归档（并列时按 entity id 打破，绝不按哈希
/// 顺序）：一个批次没有单一 being 可点名，而编年史显示事情发生的场所。
fn move_event(steps: &[MovedStep]) -> Result<EventDraft, SystemError> {
    let mut per_origin: BTreeMap<EntityId, u32> = BTreeMap::new();
    for step in steps {
        *per_origin.entry(step.from).or_insert(0) += 1;
    }
    let Some(subject) = per_origin
        .iter()
        .max_by(|left, right| left.1.cmp(right.1).then_with(|| right.0.cmp(left.0)))
        .map(|(origin, _)| *origin)
    else {
        return Err(SystemError::Failed {
            system: SYSTEM_ID,
            detail: "a movement event with no step at all".to_string(),
        });
    };
    let kind = KindId::new(EVENT_KIND_MOVES).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })?;
    Ok(
        EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(movement_payload(steps))),
    )
}

/// 返回为食物要去的地点，形式为 `(stock, id)`。
///
/// `region` 把搜索限制在一个区域内（`Forage`）；`None` 搜索整个世界，并
/// 偏向移动者自己所在区域（`Move`）。选择依据是**每个居民的食量**，而不是总
/// 存量：一个山谷有一千克却拥挤六十人，每个居民分到的不如一个
/// 有一百克却无人的地方；按总量排序正是让每个饥饿的 being
/// 汇聚到同一个最富饶地点、直到地图只剩一个定居点的原因。
///
/// 没有食物的地点，以及已达承载上限的地点，都不是
/// 目的地——与出生规则和拥挤规则所遵循的是同一个天花板
/// （[`capacity_for`]）。一个满山谷的世界返回 `None`，它的 beings 留在原地
/// 而不是走向一个无法喂养它们的地方。
fn best_food_with_room(
    state: &WorldState,
    residents: &BTreeMap<EntityId, u32>,
    region: Option<EntityId>,
) -> Option<(i64, EntityId)> {
    let mut best: Option<(i64, EntityId, u32)> = None;
    let mut fallback: Option<(i64, EntityId, u32)> = None;
    for (id, location) in &state.physical.locations {
        if location.food_stock <= Grams::ZERO {
            continue;
        }
        let count = residents.get(id).copied().unwrap_or(0);
        if count >= capacity_for(location.food_capacity) {
            continue;
        }
        let stock = location.food_stock.get();
        let candidate = (stock, *id, count);
        if region.is_some_and(|wanted| location.region == wanted) {
            if richer_per_resident(candidate, best) {
                best = Some(candidate);
            }
        } else if richer_per_resident(candidate, fallback) {
            fallback = Some(candidate);
        }
    }
    best.or(fallback).map(|(stock, id, _)| (stock, id))
}

/// `candidate` 是否比 `current` 每个居民能提供更多食物。
///
/// 用交叉相乘以避免除法舍入：`stock_a / (res_a + 1) > stock_b / (res_b + 1)`。
/// 并列时归较小的 [`EntityId`]，这使选择具有确定性。
fn richer_per_resident(
    candidate: (i64, EntityId, u32),
    current: Option<(i64, EntityId, u32)>,
) -> bool {
    let Some((best_stock, best_id, best_residents)) = current else {
        return true;
    };
    let left = i128::from(candidate.0) * (i128::from(best_residents) + 1);
    let right = i128::from(best_stock) * (i128::from(candidate.2) + 1);
    if left != right {
        return left > right;
    }
    candidate.1 < best_id
}

/// `location` 是否仍有一个空席位，计入本 tick 的接纳。
fn has_a_seat(
    residents: &BTreeMap<EntityId, u32>,
    admitted: &BTreeMap<EntityId, u32>,
    location: EntityId,
    state: &WorldState,
) -> bool {
    let Some(record) = state.physical.locations.get(&location) else {
        return false;
    };
    let taken = residents.get(&location).copied().unwrap_or(0)
        + admitted.get(&location).copied().unwrap_or(0);
    taken < capacity_for(record.food_capacity)
}

/// 从容纳 `here` 个 being 的地方走向 `destination` 的人群，是否值得。
///
/// 一个移动者只是即将加入、从而使其变大的目的地，不算“明显更繁忙”——
/// 否则相邻且规模相同的两个村庄会永远轮流互相吸引。
/// gap 取绝对值而非比例，是因为普查世界每个区域容纳
/// 几十到几百个 being：在那里 2 倍规则无法达到，会完全关闭行走
/// 通道，而那是 JOB-0023 的生育门所依赖的通道。
fn clearly_busier(residents: &BTreeMap<EntityId, u32>, destination: EntityId, here: u32) -> bool {
    let there = residents.get(&destination).copied().unwrap_or(0);
    there >= here.saturating_add(SOCIALIZE_CROWD_GAP)
}

/// 统计每个地点站着的活着的 being。
///
/// [`crate::society::population_at`] 的批量形式，居民定义相同
/// （活着，且位于那里）：每 tick 一趟遍历，而不是每个 being 一趟。
fn residents_by_location(state: &WorldState) -> BTreeMap<EntityId, u32> {
    let mut counts: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let count = counts.entry(being.location).or_insert(0);
        *count = count.saturating_add(1);
    }
    counts
}

/// 返回 `region` 中仍低于其承载上限的最繁忙地点，并列时
/// 按 [`EntityId`] 升序打破。
///
/// 无人所在的地点不是社交目的地，而达到或超过承载上限的地点
/// 已满：`food_capacity / 16 g` 名居民，是出生规则所遵循的同一个天花板
/// （见 [`crate::systems::population_system::capacity_for`]），因此人群与出生在
/// 一个山谷容纳多少人的问题上保持一致。空的世界，或满是满山谷的世界，返回 `None`。
///
/// 搜索刻意限定在一个区域内。社交是附近的陪伴；全世界
/// 搜索正是让星球上每个 `Belong` being 都汇聚到那个 tick 恰好
/// 人群最大的山谷，然后在其填满时四散的原因。
fn busiest_location_with_room(
    state: &WorldState,
    residents: &BTreeMap<EntityId, u32>,
    region: EntityId,
) -> Option<EntityId> {
    let mut best: Option<(u32, EntityId)> = None;
    for (id, location) in &state.physical.locations {
        if location.region != region {
            continue;
        }
        let count = residents.get(id).copied().unwrap_or(0);
        if count == 0 || count >= capacity_for(location.food_capacity) {
            continue;
        }
        if best.is_none_or(|(best_count, _)| count > best_count) {
            best = Some((count, *id));
        }
    }
    best.map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Location, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// 夹具容量换算：旧口径 `100`（两天产量、8 公斤一人）在 R10 的年产量口径下是多少。
    ///
    /// `100 / 8 = 12` 个座位，新口径要给出同样的 12 个座位就需要 `12 × 73 = 876`。
    /// 场景（几个座位、谁能走进去）因此与重标前逐条相同，改的只是容量的写法。
    const ANNUAL_CAPACITY: i64 = 876;

    fn location(region: EntityId, counter: u128, stock: i64) -> Location {
        Location {
            id: id(EntityKind::Location, counter),
            region,
            name: format!("L{counter}"),
            food_stock: Grams::new(stock),
            food_capacity: Grams::new(ANNUAL_CAPACITY),
            regen_per_tick: Grams::ZERO,
        }
    }

    fn state(hunger: i32, here: EntityId, locations: Vec<Location>) -> WorldState {
        let mut state = WorldState::default();
        let regions: BTreeMap<EntityId, Region> = locations
            .iter()
            .map(|location| location.region)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|region| {
                (
                    region,
                    Region {
                        id: region,
                        name: "R".to_owned(),
                        climate_code: 8,
                        food_capacity: Grams::new(100),
                        x: 0,
                        y: 0,
                    },
                )
            })
            .collect();
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions,
            locations: locations
                .into_iter()
                .map(|location| (location.id, location))
                .collect(),
            cities: std::collections::BTreeMap::new(),
        };
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location: here,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        // 遗留的饥饿规则就是 `Move` 的含义；如今 intent 是显式输入。
        state.society.intents.insert(being, BeingIntent::Move);
        state
    }

    /// 覆盖那个唯一 being 的 intent。
    fn with_intent(mut state: WorldState, intent: BeingIntent) -> WorldState {
        state
            .society
            .intents
            .insert(id(EntityKind::Being, 1), intent);
        state
    }

    /// 变更集里的迁移。
    ///
    /// 聚合移动事件不是一次迁移，因此统计“谁移动了”的测试
    /// 经由这里过滤，而不是数遍每个 mutation。
    fn relocations(changes: &ChangeSet) -> Vec<&Mutation> {
        changes
            .as_slice()
            .iter()
            .filter(|mutation| matches!(mutation, Mutation::SetBeingLocation { .. }))
            .collect()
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
    fn a_hungry_being_moves_to_food_in_its_region() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let target = location(region, 3, 10);
        let state = state(5_000, here.id, vec![here, target]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let moves = relocations(&changes);
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].field(), "location");
    }

    #[test]
    fn a_tick_of_walking_is_recorded_with_the_being_that_walked() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let target = location(region, 3, 10);
        let here_id = here.id;
        let target_id = target.id;
        let state = state(5_000, here.id, vec![here, target]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let drafts: Vec<_> = changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(drafts.len(), 1, "one tick is one event, not one per being");
        assert_eq!(drafts[0].kind.as_str(), EVENT_KIND_MOVES);
        assert_eq!(drafts[0].subject, here_id, "filed under the place it left");
        let steps = read_movement_payload(&drafts[0].payload).expect("the payload is ours");
        assert_eq!(
            steps,
            vec![MovedStep {
                from: here_id,
                to: target_id,
                being: id(EntityKind::Being, 1),
            }]
        );
    }

    #[test]
    fn a_crowded_tick_is_split_across_several_events() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let mut target = location(region, 3, 10);
        // 2,000 口径的 250 个座位 → 年产量口径的 18,250。
        target.food_capacity = Grams::new(18_250);
        let here_id = here.id;
        let target_id = target.id;
        let mut state = state(5_000, here.id, vec![here, target]);
        for counter in 2..=65_u128 {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("B{counter}"),
                    location: here_id,
                    hunger: BasisPoints::new(5_000),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(being, BeingIntent::Move);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let walked = relocations(&changes).len();
        assert_eq!(walked, 65, "everyone with a seat walked");
        let drafts: Vec<_> = changes
            .as_slice()
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(drafts.len(), 2, "65 steps do not fit one event");
        let first = read_movement_payload(&drafts[0].payload).expect("first payload");
        let second = read_movement_payload(&drafts[1].payload).expect("second payload");
        assert_eq!(first.len(), MAX_STEPS_PER_EVENT);
        assert_eq!(second.len(), 1);
        assert_eq!(first.len() + second.len(), walked);
        assert!(
            first
                .iter()
                .chain(second.iter())
                .all(|step| step.from == here_id && step.to == target_id)
        );
    }

    #[test]
    fn a_movement_payload_survives_the_round_trip() {
        let step = MovedStep {
            from: id(EntityKind::Location, 7),
            to: id(EntityKind::Location, 9),
            being: id(EntityKind::Being, 3),
        };
        let payload = Payload::new(movement_payload(&[step]));
        assert_eq!(
            read_movement_payload(&payload).expect("round trip"),
            vec![step]
        );
        // 不属于我们的 payload 会被拒绝，而不是被误读。
        assert!(read_movement_payload(&Payload::new(vec![1, 2, 3])).is_none());
        // 更早的流聚合布局（每流 36 字节）绝不能被读作步骤。
        let mut older = vec![1_u8, 0, 0, 0];
        older.extend_from_slice(&[7_u8; 36]);
        assert!(read_movement_payload(&Payload::new(older)).is_none());
        let mut truncated = movement_payload(&[step]);
        truncated.truncate(6);
        assert!(read_movement_payload(&Payload::new(truncated)).is_none());
    }

    #[test]
    fn a_fed_being_stays_put() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 10);
        let state = state(5_000, here.id, vec![here]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty());
    }

    #[test]
    fn a_full_being_stays_put_even_without_food() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let target = location(region, 3, 10);
        let state = state(100, here.id, vec![here, target]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty());
    }

    #[test]
    fn prefers_the_lowest_id_location_with_food() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let first = location(region, 5, 10);
        let second = location(region, 9, 10);
        let state = state(5_000, here.id, vec![here, second.clone(), first.clone()]);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation { location, .. } = &changes.as_slice()[0] else {
            panic!("expected a relocation");
        };
        assert_eq!(*location, first.id);
        let _ = second;
    }

    #[test]
    fn a_foraging_being_walks_to_the_most_stocked_location() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 100);
        let richer = location(region, 7, 500);
        // 已吃饱的 being 在觅食时仍会寻找最富饶之处：决定者是 intent，不是饥饿。
        let state = with_intent(state(0, here.id, vec![here, richer]), BeingIntent::Forage);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation { location, .. } = &changes.as_slice()[0] else {
            panic!("expected a relocation");
        };
        assert_eq!(*location, id(EntityKind::Location, 7));
    }

    #[test]
    fn a_foraging_being_already_at_the_richest_location_stays_put() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 500);
        let poorer = location(region, 7, 100);
        let state = with_intent(state(0, here.id, vec![here, poorer]), BeingIntent::Forage);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty());
    }

    #[test]
    fn a_socializing_being_walks_to_the_busiest_location() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let busy = location(region, 4, 0);
        let mut state = with_intent(
            state(0, here.id, vec![here, busy.clone()]),
            BeingIntent::Socialize,
        );
        // `busy` 里还等着两个 being，这使它成为社交目的地。
        for counter in 2..=3 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: busy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        // 恰好一个 being 移动：`busy` 里已有的两个处于 idle，因此不动。
        let moves = relocations(&changes);
        assert_eq!(moves.len(), 1);
        let Mutation::SetBeingLocation {
            id: moved,
            location,
        } = moves[0]
        else {
            panic!("expected a relocation");
        };
        assert_eq!(*moved, id(EntityKind::Being, 1));
        assert_eq!(*location, busy.id);
    }

    #[test]
    fn a_foraging_being_does_not_cross_into_another_region() {
        // 觅食是本地化的：being 吃的是它自己区域长出的东西。旧规则把
        // 每个觅食的 being 瞬移到全世界唯一最富饶的地点，结果
        // 一个山谷容纳了 99.96% 的人口。
        let here_region = id(EntityKind::Region, 1);
        let there_region = id(EntityKind::Region, 2);
        let here = location(here_region, 2, 100);
        let far_richer = location(there_region, 7, 5_000);
        let state = with_intent(
            state(9_000, here.id, vec![here, far_richer]),
            BeingIntent::Forage,
        );
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a forager must not teleport to another region's harvest"
        );
    }

    #[test]
    fn a_foraging_being_stays_when_its_region_has_nothing_richer() {
        // 该 being 已经站在本区域最富饶的牧场上：没有
        // 更高的地方可走，因此它留下并在此进食。
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 500);
        let poorer = location(region, 7, 100);
        let state = with_intent(
            state(9_000, here.id, vec![here, poorer]),
            BeingIntent::Forage,
        );
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty(), "a forager does not walk away from food");
    }

    #[test]
    fn a_socializing_being_does_not_join_a_full_location() {
        // `busy` holds exactly its carrying capacity (100 g / 16 g = 6 residents), so it is
        // 满了：人群绝不能往上堆。旧规则把所有人送往最繁忙的
        // 地点，不管其承载上限，正是那份正反馈掏空了地图。
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let busy = location(region, 4, 0);
        let seats = usize::try_from(capacity_for(busy.food_capacity)).expect("seat count");
        let mut state = with_intent(
            state(0, here.id, vec![here, busy.clone()]),
            BeingIntent::Socialize,
        );
        for counter in 2..=u128::try_from(seats).expect("seats fit") + 1 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: busy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a full location is not a social destination, got {changes:?}"
        );
    }

    /// 把 `count` 个 idle being 放进 `place`，id 从 `first` 开始。
    fn fill(state: &mut WorldState, place: EntityId, first: u128, count: u128) {
        for counter in first..first + count {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: place,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
    }

    #[test]
    fn a_socialising_being_stays_in_its_own_region() {
        // 社交是附近的陪伴。另一个洲的人群不是横渡
        // 大洋的理由：全世界搜索把每个 `Belong` being 送往那个 tick 人群最大的
        // 山谷（参照世界 68% 的迁移跨越了区域）。
        let here_region = id(EntityKind::Region, 1);
        let there_region = id(EntityKind::Region, 2);
        let here = location(here_region, 2, 0);
        let there = location(there_region, 7, 0);
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), there.clone()]),
            BeingIntent::Socialize,
        );
        fill(&mut state, there.id, 2, 4);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a socializer must not cross into another region, got {changes:?}"
        );
    }

    #[test]
    fn a_socialising_being_does_not_chase_a_crowd_no_bigger_than_its_own() {
        // 这边四个、那边四个是平局，而平局正是一枚下一 tick 就翻回去的
        // 硬币：两个同样大小的村庄会轮流往对方那里倾泻。
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let there = location(region, 7, 0);
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), there.clone()]),
            BeingIntent::Socialize,
        );
        // 移动者加另外三个，这边是四个；那边还站四个。
        fill(&mut state, here.id, 2, 3);
        fill(&mut state, there.id, 10, 4);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.is_empty(),
            "a tie is not clearly bigger, got {changes:?}"
        );
    }

    #[test]
    fn a_socialising_being_walks_to_a_strictly_busier_crowd() {
        // gap 是差一个 being，所以边界是“多一个”而不是“多一倍”：
        // 普查世界每处地点容纳几十到几百个 being，那里比例
        // 永不触发，JOB-0023 依赖的行走通道会死掉。这边四个对
        // 那边五个，是最小的值得算的人群，于是该 being 走了。
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let mut there = location(region, 7, 0);
        // 1,000 口径的 125 个座位 → 年产量口径的 9,125。
        there.food_capacity = Grams::new(9_125);
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), there.clone()]),
            BeingIntent::Socialize,
        );
        fill(&mut state, here.id, 2, 3);
        fill(&mut state, there.id, 10, 5);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation {
            id: moved,
            location,
        } = &changes.as_slice()[0]
        else {
            panic!("expected a relocation, got {changes:?}");
        };
        assert_eq!(*moved, id(EntityKind::Being, 1));
        assert_eq!(*location, there.id);
    }

    #[test]
    fn a_crowd_cannot_overfill_a_location_in_one_tick() {
        // 三十个社交者、六个席位：只发放剩余席位，按 being id 顺序，
        // 因此单个 tick 不能把超过承载上限的 being 塞进山谷。
        //
        // 每个社交者独居在自己的小村，这正是如今拥挤规则
        // 要求的：一个身处三十人村庄的 being 没有理由走向两人的村庄。
        let region = id(EntityKind::Region, 1);
        let home = location(region, 2, 0);
        let busy = location(region, 4, 0);
        let seats = usize::try_from(capacity_for(busy.food_capacity)).expect("seat count");
        let mut locations = vec![home.clone(), busy.clone()];
        for counter in 4..=30_u128 {
            // 每个社交者一个小村，因此各自的人群都只有一个人。
            locations.push(location(region, 100 + counter, 0));
        }
        let mut state = with_intent(state(0, home.id, locations), BeingIntent::Socialize);
        // `busy` 里已站着两个居民，因此 `seats - 2` 个仍可被接纳。
        for counter in 2..=3 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: busy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        // 移动者起初也独居在 `home`；其余人群各自得到一个小村。
        for counter in 4..=30_u128 {
            let other = id(EntityKind::Being, counter);
            let spot = id(EntityKind::Location, 100 + counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: spot,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Socialize);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let moved = changes
            .iter()
            .filter(|mutation| mutation.field() == "location")
            .count();
        assert_eq!(
            moved,
            seats.saturating_sub(2),
            "exactly the free seats are taken: {seats} seats, 2 residents"
        );
    }

    #[test]
    fn a_socializing_being_prefers_the_busiest_location_that_still_has_room() {
        // `full` 比 `roomy` 更繁忙，但已无剩余席位，因此人群去 `roomy`。
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let full = location(region, 4, 0);
        let roomy = location(region, 6, 0);
        let seats = usize::try_from(capacity_for(full.food_capacity)).expect("seat count");
        let mut state = with_intent(
            state(0, here.id, vec![here.clone(), full.clone(), roomy.clone()]),
            BeingIntent::Socialize,
        );
        // `roomy` 必须有人才能成为社交目的地，且必须比
        // 移动者自己的地点更繁忙才能吸引人群：两个居民同时满足这两点。
        for counter in 100..=101 {
            let somebody = id(EntityKind::Being, counter);
            state.society.beings.insert(
                somebody,
                Being {
                    id: somebody,
                    name: format!("B{counter}"),
                    location: roomy.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(somebody, BeingIntent::Idle);
        }
        for counter in 2..=u128::try_from(seats).expect("seats fit") + 1 {
            let other = id(EntityKind::Being, counter);
            state.society.beings.insert(
                other,
                Being {
                    id: other,
                    name: format!("B{counter}"),
                    location: full.id,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
            state.society.intents.insert(other, BeingIntent::Idle);
        }
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        let Mutation::SetBeingLocation {
            id: moved,
            location,
        } = &changes.as_slice()[0]
        else {
            panic!("expected a relocation");
        };
        assert_eq!(*moved, id(EntityKind::Being, 1));
        assert_eq!(
            *location, roomy.id,
            "the full valley is skipped, not queued"
        );
        let _ = here;
    }

    #[test]
    fn resting_and_idle_beings_do_not_move() {
        for intent in [BeingIntent::Idle, BeingIntent::Rest] {
            let region = id(EntityKind::Region, 1);
            let here = location(region, 2, 0);
            let richer = location(region, 5, 500);
            let state = with_intent(state(9_000, here.id, vec![here, richer]), intent);
            let mut changes = ChangeSet::new();
            MovementSystem::new()
                .run(&context(&state), &mut changes)
                .expect("movement run");
            assert!(changes.is_empty(), "{intent:?} must not relocate a being");
        }
    }

    #[test]
    fn moving_leaves_a_fed_being_alone_even_beside_food() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 10);
        let richer = location(region, 5, 500);
        let state = with_intent(state(9_000, here.id, vec![here, richer]), BeingIntent::Move);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(changes.is_empty(), "Move keeps the original hunger rule");
    }

    #[test]
    fn the_system_never_writes_an_intent() {
        let region = id(EntityKind::Region, 1);
        let here = location(region, 2, 0);
        let richer = location(region, 5, 500);
        let state = with_intent(state(0, here.id, vec![here, richer]), BeingIntent::Forage);
        let mut changes = ChangeSet::new();
        MovementSystem::new()
            .run(&context(&state), &mut changes)
            .expect("movement run");
        assert!(
            changes.iter().all(|mutation| mutation.field() != "intent"),
            "movement must read the intent, never write it"
        );
    }
}
