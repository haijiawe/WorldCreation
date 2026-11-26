//! The single path that appends committed events to the narrative.
//!
//! Events are facts: once appended they are never edited or removed. A system cannot
//! append one directly — it emits [`crate::change::Mutation::AppendEvent`], and
//! [`crate::applier::apply`] calls into this module after the whole change set has been
//! validated. The kernel owns the two fields that describe the commit itself
//! ([`world_domain::EventId`] and [`world_domain::EventSequence`]); the system owns only
//! the intent.
//!
//! [`crate::state::Narrative::next_sequence`] is the high-water mark: it advances by one
//! per appended event and therefore the sequence is strictly monotonic with no gaps and
//! no repeats.

use world_domain::{EntityId, EntityKind, EventEnvelope, EventId, EventSequence, Tick};

use crate::change::EventDraft;
use crate::error::ApplyError;
use crate::state::WorldState;

/// Prefix of kernel-assigned event identifiers.
///
/// Identifiers are `evt_<sequence>`, for example `evt_0` for the first event of a world.
pub const EVENT_ID_PREFIX: &str = "evt_";

/// Builds the deterministic identifier for the event at `sequence`.
///
/// # Errors
///
/// Returns [`ApplyError::InvalidEvent`] when the generated text is not a legal
/// [`EventId`], which cannot happen for a `u32` sequence in practice.
pub fn event_id_for(sequence: EventSequence) -> Result<EventId, ApplyError> {
    let text = format!("{EVENT_ID_PREFIX}{}", sequence.get());
    EventId::new(text).map_err(|source| ApplyError::InvalidEvent {
        detail: source.to_string(),
    })
}

/// 某个地点最近一条 `being.born` 事件的 id（R5a 的因果边）。
///
/// 用途只有一处：给「这个地点上饿死的人」和「这块田的收成」补上 `CausedBy::Event`。
/// 这两件事的因都是**需求侧**——本地人口涨了，口粮压力跟着涨；而人口增长在叙事日志里
/// 唯一的事实就是出生事件，所以指向它答得出「谁引起的」。
///
/// 读的是 `log`（本 tick 已提交的 + 之前提交的全部事件），取**最后一条**：同一天里
/// 出生与死亡按发生顺序排列，指向最近一条才是「这一批新生儿压下来的」。
///
/// 找不到就是 `None`：一个还没有人出生的地点没有因果边，这时把边补成任何别的东西都是编造。
/// `worldctl explain` 会把这种环显式报成「缺环」。
#[must_use]
pub fn latest_birth_at(events: &[EventEnvelope], location: EntityId) -> Option<EventId> {
    events
        .iter()
        .rev()
        .find(|event| event.kind().as_str() == BIRTH_EVENT_KIND && event.subject() == location)
        .map(|event| event.event_id().clone())
}

/// 出生事件的 kind 文本。
///
/// 复制了一份 `chronicle_system::EVENT_KIND_BEING_BORN` 的字面量是有代价的（两份字符串），
/// 但 `event` 模块被 `applier` 依赖，`systems` 又被 `event` 依赖，反向引入会成环。
/// 两份字面量由测试钉住：`crates/world-sim/tests/` 里断言二者相等。
pub const BIRTH_EVENT_KIND: &str = "being.born";

/// 这件事发生在哪里，在写入那一刻从世界状态里读出（JOB-0087）。
///
/// 规则按 subject 的种类分三种，没有第四种：
///
/// * `Location` —— 事件就关于这个地点，地点自己就是地方；
/// * `Being` —— 人在哪，事就发生在哪（死人的记录不删除，所以死亡事件仍能定位到
///   死亡地点，这正是应该记下的东西）；
/// * `Region` —— 区域级的事实（例如边疆推进），地方就是这块区域。
///
/// 其余 subject（派系、星辰、物种……）在世界切片里没有位置，记 `None`：一个派系的
/// 政令可以同时落在所有地点，硬挑一个就是编造。**这里是唯一写 place 的地方**，系统不再
/// 各自传递位置，读侧也不许倒推——人走开以后，倒推会把「当时在渡口」写成「现在在渡口」。
fn place_of(state: &WorldState, subject: EntityId) -> Option<EntityId> {
    match subject.kind() {
        EntityKind::Location => state
            .physical
            .locations
            .contains_key(&subject)
            .then_some(subject),
        EntityKind::Being => state
            .society
            .beings
            .get(&subject)
            .map(|being| being.location),
        EntityKind::Region => state
            .physical
            .regions
            .contains_key(&subject)
            .then_some(subject),
        // 物质层的六种实体自己就记着自己在哪儿（JOB-0118）：地块、建筑、田块、畜群、
        // 矿脉、载具都有 `location` 字段，所以不必再从别处倒推。
        EntityKind::Parcel => state.material.parcels.get(&subject).map(|x| x.location),
        EntityKind::Structure => state.material.structures.get(&subject).map(|x| x.location),
        EntityKind::Field => state.material.fields.get(&subject).map(|x| x.location),
        EntityKind::Herd => state.material.herds.get(&subject).map(|x| x.location),
        EntityKind::Deposit => state.material.deposits.get(&subject).map(|x| x.location),
        EntityKind::Vehicle => state.material.vehicles.get(&subject).map(|x| x.location),
        _ => None,
    }
}

/// Appends `draft` as the next committed fact and advances the sequence.
///
/// This is crate-internal on purpose: [`crate::applier::apply`] is the only caller, which
/// keeps "append an event" a single, validated operation.
///
/// # Errors
///
/// Returns [`ApplyError::EventSequenceOverflow`] when history is full and
/// [`ApplyError::InvalidEvent`] when the identifier cannot be built.
pub(crate) fn append(
    state: &mut WorldState,
    tick: Tick,
    draft: &EventDraft,
) -> Result<EventSequence, ApplyError> {
    let sequence = state.narrative.next_sequence;
    let next = sequence
        .checked_next()
        .ok_or(ApplyError::EventSequenceOverflow)?;
    let event_id = event_id_for(sequence)?;
    let place = place_of(state, draft.subject);
    let envelope = EventEnvelope::new(
        event_id,
        state.meta.world_id,
        tick,
        sequence,
        draft.kind.clone(),
        draft.actor,
        draft.subject,
        draft.payload.clone(),
        draft.caused_by.clone(),
    )
    .with_place(place);
    state.narrative.events.push(envelope);
    state.narrative.next_sequence = next;
    Ok(sequence)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EventActor, KindId, SystemId};

    use super::*;
    use crate::material::{Parcel, ParcelKind, Vehicle};
    use crate::state::{Location, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("测试用的实体 id")
    }

    fn place() -> EntityId {
        id(EntityKind::Location, 1)
    }

    /// 一个只有区域与地点的最小世界。
    fn bare_world() -> WorldState {
        let region = id(EntityKind::Region, 1);
        WorldState {
            physical: Physical {
                primary_planet: None,
                regions: std::collections::BTreeMap::from([(
                    region,
                    Region {
                        id: region,
                        name: "here".to_owned(),
                        climate_code: 6,
                        food_capacity: world_domain::Grams::new(1_000),
                        x: 0,
                        y: 0,
                    },
                )]),
                locations: std::collections::BTreeMap::from([(
                    place(),
                    Location {
                        id: place(),
                        region,
                        name: "site".to_owned(),
                        food_stock: world_domain::Grams::new(1_000),
                        food_capacity: world_domain::Grams::new(1_000),
                        regen_per_tick: world_domain::Grams::new(1),
                    },
                )]),
            },
            ..WorldState::default()
        }
    }

    /// 地块也是实体，而且知道自己在哪里（JOB-0118 之前它两者都不成立）。
    #[test]
    fn a_parcel_is_an_entity_that_knows_where_it_is() {
        let mut state = bare_world();
        let parcel = id(EntityKind::Parcel, 1);
        state.material.parcels.insert(
            parcel,
            Parcel {
                id: parcel,
                location: place(),
                kind: ParcelKind::ARABLE,
                area_bp: BasisPoints::new(2_000),
                holder: None,
                rent_bp: BasisPoints::new(0),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
        assert!(state.has_entity(parcel), "物质层的实体也该算实体");
        assert_eq!(place_of(&state, parcel), Some(place()));
    }

    /// 载具停在哪儿，事件的地点就记在哪儿。
    #[test]
    fn a_vehicle_event_is_pinned_to_the_place_the_vehicle_stands() {
        let mut state = bare_world();
        let vehicle = id(EntityKind::Vehicle, 1);
        state.material.vehicles.insert(
            vehicle,
            Vehicle {
                id: vehicle,
                structure: id(EntityKind::Structure, 1),
                location: place(),
                work: 6,
                cargo: std::collections::BTreeMap::new(),
                condition_bp: BasisPoints::new(10_000),
                in_transit: None,
            },
        );
        let draft = EventDraft::new(
            KindId::new(crate::material::EVENT_VEHICLE_ARRIVED).expect("种类名"),
            EventActor::System(SystemId::new(49)),
            vehicle,
        );
        append(&mut state, Tick::new(7), &draft).expect("事件落库");
        let written = state.narrative.events.last().expect("刚写进去");
        assert_eq!(
            written.place(),
            Some(place()),
            "地点由内核按实体当前位置记下"
        );
        assert_eq!(written.subject(), vehicle);
    }
}
