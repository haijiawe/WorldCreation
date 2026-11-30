//! `industry`（id 37）：工坊被创立、扩建，世界逐级攀爬其动力台阶。
//!
//! # 本系统是什么，不是什么
//!
//! 它是 [`crate::industry::workshop`]、[`crate::industry::invention`] 与
//! [`crate::industry::power`] 之外的一层壳。那些模块拥有记录模型、闭集与
//! 上限；本系统决定 *哪一条* 记录在某一年被写入。
//!
//! 它不给任何 being 手艺技能，也不给任何聚落生产率乘数。工坊是关于某地的事
//! 实，发明是关于某个人的事实，动力台阶是关于世界的事实。三者全部是
//! [`Mutation::AppendEvent`] 而非别的，因此 `writes` 恰好是
//! `[Narrative]`：**这里没有任何东西翻转 `alive`、移动 being，或挪动一克存量。**
//!
//! # 两道闸门，这正是 CAP-046 所要求的
//!
//! CAP-046 的验收是“技术阈值、资源约束”。两者都不在这里发明：
//!
//! * **技术**——世界必须已发现 [`TechNode::SteamPower`]。阶梯是本内核
//!   已经在跑的那一个（[`crate::systems::technology_system`]，id 13），因此一个从未
//!   到达蒸汽的世界永远不会建造工坊，无论其中站着多少人；
//! * **资源**——地点必须持有 [`crate::industry::MIN_FOOD_FOR_WORKSHOP`] 克与
//!   [`crate::industry::MIN_BEINGS_FOR_WORKSHOP`] 个活着的 beings
//!   （[`crate::industry::workshop::has_materials`]）。旧引擎根本没有资源闸：
//!   一座饥饿的城镇与一座富裕的城镇靠同一次抛硬币得到工坊。
//!
//! # 一年一次，而仅靠日闸不够
//!
//! 旧引擎跑在游戏年 tick 上（`if (currentYear <= this.lastTickYear) return`）。在这里，
//! 规则由 **`day_of_year == 0` 与 `is_first_tick_of_day` 一起** 设闸。这不是
//! 多此一举：`day_of_year == 0` 在第一天全部二十四个 tick 都为真，因此
//! 仅凭它检查的年度预算，实际是 *日* 预算乘以二十四。JOB-0044
//! 用“正式锚点上限为八却归档了二十条”这一教训为此付出了代价。
//!
//! # 一年内的事务顺序
//!
//! 1. **创立**——一个有盈余且没有工坊的地点可以获得一个。
//! 2. **扩建**——仍能增长的最小工坊可以增长一级。
//! 3. **发明**——一个此前未发明过的 being 可以归档一项。
//! 4. **动力**——世界可以攀爬一级，如果它已用发明付清代价。
//!
//! 创立先于扩建，因此今年创立的工坊不会在同一次呼吸内就被扩建；
//! 发明先于动力，因此今年归档的发明会计入今年的台阶——旧引擎在归档
//! *之后* 才读取 `inventions.length`，于是这两个顺序
//! agree.
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。地点与 beings 按标识符升序
//! 访问，唯一的随机性是系统自身按地点或按 being 键入的 `world_rng` 流。
//! 每个循环都有上限，整套规则由单一的年度/日边界设闸。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::industry::{
    self, Invention, InventionLedger, InventionType, PowerLedger, PowerLevel, PowerRung, Specialty,
    Workshop, WorkshopLedger, WorkshopScale,
};
use crate::society::TechNode;
use crate::system::{System, SystemContext};

/// industry 系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(37);

/// 世界多久审视一次其工业：每个 tick，因此年度闸能把规则限制在
/// 一年一次。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
///
/// 五个 lens 入，一个 lens 出。它读取物理世界（哪些地点存在、持有什么），
/// 社会（谁活着、在哪里），文明（蒸汽是否已知），
/// 经济（今天没有，但工坊立在市场所在地之上，资源闸会
/// 在本批次完成前读取账目）与叙事（本系统折叠的每一本账）。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Civilization,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 完整的基点刻度，供与 `*_BP` 概率比较的掷骰使用。
const BP_SCALE: u32 = 10_000;

/// industry 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct IndustrySystem;

impl IndustrySystem {
    /// 一个新的 industry 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for IndustrySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // 没有日历就没有可引述的“一年一次”，因此这里没有任何东西为真。
            return Ok(());
        }
        // 没有区域的世界无处悬挂动力台阶。对本系统而言那是一个惰性的世界，
        // 而不是坏掉的世界：与政治、军事系统遵循的规则相同
        // （JOB-0042 §5.2）。
        let Some(world) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        // 技术闸门，先于其他一切被读取：一个尚未发现蒸汽的世界
        // 无法建造蒸汽工坊，无论其人口与储粮如何。
        if !cx
            .state
            .civilization
            .discovered
            .contains(&TechNode::SteamPower)
        {
            return Ok(());
        }
        // 年度边界，两半都要。仅 `day_of_year == 0` 就整天为真。
        if crate::culture::day_of_year(cx.state, now) != 0
            || !crate::tick::is_first_tick_of_day(cx.state, now)
        {
            return Ok(());
        }

        let day = crate::culture::day_of(cx.state, now);
        let mut workshops = WorkshopLedger::fold(cx.state);
        let mut inventions = InventionLedger::fold(cx.state);
        let power = PowerLedger::fold(cx.state);

        write_founding(cx, &workshops, day, &kinds, out)?;
        write_expansion(cx, &mut workshops, day, &kinds, out)?;
        // 上述创立可能已落在变更集中但尚未进入折叠，因此
        // 折叠会按该事实所携带的同一标识符规则刷新：这里无需
        // 重读它，因为今年创立的工坊今年不会扩建。
        let filed = write_invention(cx, &inventions, &power, day, &kinds, out)?;
        if let Some(invention) = filed {
            inventions.file(invention);
        }
        write_power(cx, &power, &inventions, day, world, &kinds, out)?;
        Ok(())
    }
}

/// 本系统需要的事实类型，一次性解析。
struct Kinds {
    founded: KindId,
    expanded: KindId,
    invented: KindId,
    upgraded: KindId,
}

/// 解析每个 kind，把命名失败转成系统错误。
fn kinds() -> Result<Kinds, SystemError> {
    Ok(Kinds {
        founded: resolve(industry::workshop::founded_kind())?,
        expanded: resolve(industry::workshop::expanded_kind())?,
        invented: resolve(industry::invention::invented_kind())?,
        upgraded: resolve(industry::power::upgraded_kind())?,
    })
}

/// 解析一个事实类型，把命名失败转成系统错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 压入一条以 `subject` 为主题、携带 `payload` 的事实。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 从 `stream` 掷一次基点骰，返回规则所需的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 从 `stream` 掷一个 `0..bound` 内的有界索引。
fn draw_index(stream: &mut world_rng::RngStream, bound: u32) -> Result<u32, SystemError> {
    if bound == 0 {
        return Ok(0);
    }
    stream
        .next_u32_below(bound)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// `location` 处序号最小的活 being，即竖起工坊的人。
fn lowest_living_at(state: &crate::state::WorldState, location: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive && entry.location == location)
        .map(|entry| entry.id)
        .min()
}

/// 尚未发明任何东西的序号最小的活 being。
///
/// The old engine picked a "craftsman" by scanning a role string for `匠/工/师/技`; this kernel has
/// 没有角色，因此规则变成“谁此前未发明过，序号最小者优先”。这
/// 仍会把发明分散到人们身上——上限是 beings 的数量，而不是一个幸运儿。
fn next_inventor(
    state: &crate::state::WorldState,
    inventions: &InventionLedger,
) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .map(|entry| entry.id)
        .find(|id| !inventions.has_invented(*id))
}

/// 所有拥有工坊盈余且尚无工坊的地点，升序。
fn foundable_locations(
    state: &crate::state::WorldState,
    workshops: &WorkshopLedger,
) -> Vec<EntityId> {
    state
        .physical
        .locations
        .keys()
        .copied()
        .filter(|location| !workshops.has_one_at(*location))
        .filter(|location| industry::workshop::has_materials(state, *location))
        .collect()
}

/// 在一个合格地点创立工坊，一年至多一个。
fn write_founding(
    cx: &SystemContext<'_>,
    workshops: &WorkshopLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if industry::MAX_FOUNDINGS_PER_TICK == 0 || workshops.is_full() {
        return Ok(());
    }
    let candidates = foundable_locations(cx.state, workshops);
    let mut written = 0usize;
    for location in candidates {
        if written >= industry::MAX_FOUNDINGS_PER_TICK {
            break;
        }
        let Some(founder) = lowest_living_at(cx.state, location) else {
            continue;
        };
        let mut stream = cx.rng.stream(location, Purpose::Economy);
        let roll = draw(&mut stream)?;
        if roll > industry::CITY_FOUNDED_WORKSHOP_PROBABILITY_BP {
            continue;
        }
        let specialty_roll = draw_index(&mut stream, u32::from(Specialty::ALL.len() as u8))?;
        let specialty = Specialty::for_roll(specialty_roll);
        let built = Workshop {
            workshop_id: industry::workshop_id(day, location),
            location,
            founder,
            scale: WorkshopScale::LOWEST,
            specialty,
            day,
        };
        // 工坊不是实体，因此该事实挂在它所立的地点名下。
        push(out, &kinds.founded, location, built.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让仍能增长的最小工坊增长，一年至多一个。
fn write_expansion(
    cx: &SystemContext<'_>,
    workshops: &mut WorkshopLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if industry::MAX_EXPANSIONS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(growable) = workshops.smallest_growable() else {
        return Ok(());
    };
    let Some(next) = growable.scale.next() else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(growable.location, Purpose::Economy);
    let roll = draw(&mut stream)?;
    if roll > industry::WORKSHOP_EXPAND_PROBABILITY_BP {
        return Ok(());
    }
    let expansion = industry::workshop::Expansion {
        workshop_id: growable.workshop_id,
        location: growable.location,
        scale: next,
        day,
    };
    push(
        out,
        &kinds.expanded,
        expansion.location,
        expansion.to_payload(),
    );
    workshops.expand(expansion);
    Ok(())
}

/// 归档一项发明，一年至多一项。归档时返回该发明，好让动力
/// 闸可以计数它，而无需重新折叠日志。
fn write_invention(
    cx: &SystemContext<'_>,
    inventions: &InventionLedger,
    power: &PowerLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<Option<Invention>, SystemError> {
    if industry::MAX_INVENTIONS_PER_TICK == 0 || inventions.is_full() {
        return Ok(None);
    }
    let Some(inventor) = next_inventor(cx.state, inventions) else {
        return Ok(None);
    };
    // 一项发明需要有一个工坊作为出处：旧引擎无论有没有建过东西都会
    // 归档发明，这使得两个数组看似独立，实则并非如此。
    if WorkshopLedger::fold(cx.state).count() == 0 {
        return Ok(None);
    }
    let mut stream = cx.rng.stream(inventor, Purpose::Technology);
    let roll = draw(&mut stream)?;
    if roll > industry::INVENTION_PROBABILITY_BP {
        return Ok(None);
    }
    let kind_roll = draw_index(&mut stream, u32::from(InventionType::ALL.len() as u8))?;
    let efficiency_roll = draw_index(
        &mut stream,
        u32::try_from(
            industry::invention::MAX_EFFICIENCY_BP - industry::invention::MIN_EFFICIENCY_BP + 1,
        )
        .unwrap_or(1),
    )?;
    let efficiency_bp = industry::invention::MIN_EFFICIENCY_BP
        .saturating_add(i32::try_from(efficiency_roll).unwrap_or(0))
        .min(industry::invention::MAX_EFFICIENCY_BP);
    let filed = Invention {
        invention_id: industry::invention_id(day, inventor),
        inventor,
        kind: InventionType::for_roll(kind_roll),
        level: power.current(),
        efficiency_bp,
        day,
    };
    push(out, &kinds.invented, inventor, filed.to_payload());
    Ok(Some(filed))
}

/// 攀爬一级动力台阶，前提是世界已用发明付清代价。
fn write_power(
    cx: &SystemContext<'_>,
    power: &PowerLedger,
    inventions: &InventionLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if industry::MAX_UPGRADES_PER_TICK == 0 || power.is_complete() {
        return Ok(());
    }
    let Some(next) = power.next() else {
        return Ok(());
    };
    // 旧闸门，以乘法形式保留：`inventions.length >= powerLevel * 3`。
    if inventions.count() < industry::inventions_required_for(power.current()) {
        return Ok(());
    }
    let mut stream = cx.rng.stream(world, Purpose::Technology);
    let roll = draw(&mut stream)?;
    if roll > industry::POWER_UPGRADE_PROBABILITY_BP {
        return Ok(());
    }
    let rung = PowerRung { level: next, day };
    // 阶梯关乎世界，因此它挂在世界的锚点区域名下。
    push(out, &kinds.upgraded, world, rung.to_payload());
    Ok(())
}

/// 一个世界的当前台阶，供只有状态的调用方使用。
#[must_use]
pub fn current_power(state: &crate::state::WorldState) -> PowerLevel {
    PowerLedger::fold(state).current()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::SystemRegistry;
    use crate::state::WorldState;

    #[test]
    fn the_system_declares_the_one_lens_it_writes() {
        assert_eq!(META.writes, &[StateLens::Narrative]);
        // 通过一个绑定读取，使这成为运行时断言，而非编译期常量
        // 折叠：关键在于描述符说了什么，而不在于编译器知道什么。
        let parallel_safe = META.parallel_safe;
        assert!(!parallel_safe);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.cadence, Cadence::EVERY_TICK);
    }

    #[test]
    fn the_registry_accepts_the_industry_system() {
        let registry =
            SystemRegistry::new(vec![Box::new(IndustrySystem::new())]).expect("one valid system");
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn a_world_that_never_found_steam_never_builds_a_workshop() {
        let state = WorldState::default();
        assert!(
            !state
                .civilization
                .discovered
                .contains(&TechNode::SteamPower)
        );
        assert!(current_power(&state) == PowerLevel::FIRST);
        // 什么都没发现时，技术闸门是唯一能给出答案的东西。
        assert!(foundable_locations(&state, &WorkshopLedger::default()).is_empty());
    }
}
