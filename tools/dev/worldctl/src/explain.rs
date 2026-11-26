//! `worldctl explain` — 一条因果链，每一环都标明「有证据」还是「缺」（R5a）。
//!
//! 这个模块只做三件事，且顺序固定：
//!
//! 1. **先验参数包**。用当前构建重算校准数据摘要，与状态里记的那一个比。不相等就拒绝
//!    （[`Exit::Contradiction`]，退出码 1），并把两个摘要都打出来——不给近似结论。
//!    这正是 `docs/14:237` 的要求：参数包变了，回放要**拒绝**，而不是给一个换过参数的答案。
//! 2. **取目标事件**。`--event` 按事件 id 定位，`--tick` 取该 tick 内最后一条事实。
//! 3. **沿 `caused_by` 往回走**，每一环标一种 link：
//!
//!    * `evidence` —— 这条事实在叙事日志里找得到，附 kind / tick / actor / subject；
//!    * `missing` —— 这一环没有因果边（本批只给三类事件补了边，其余保持 `None`）；
//!    * `broken` —— 边指向 `CausedBy::Command`，而本仓没有任何 command 输入日志落盘，
//!      追过去追不到持久化实体；
//!    * `open` —— 这一环是未决设计项（取水上限，OPEN-34，归 R6），本批不发明数值。
//!
//! 追赶上限由 `--depth` 定（默认 6）：一条链要么走到底，要么走到上限并在末环写明
//! 「还有更早的因，本批不追」。**绝不把「没追到」写成「没有因」**。

use serde_json::{Value, json};
use world_domain::{CausedBy, EventEnvelope, Tick};
use world_sim::state::{WorldState, calibration_digest};

use crate::error::ToolError;

/// 追链的默认深度。
///
/// 六环够走完本仓目前最长的真链并留出余量；再深就得靠归档页，那是 R5 后半的事。
/// 上限存在的意义是让输出有界，不是让链变短。
pub const DEFAULT_DEPTH: u32 = 6;

/// 取水上限这一环的未决编号。
///
/// `AGENTS.md` §2：不可逆边界不得由单个 job 自行改动。取水上限判给 R6（OPEN-34），
/// 所以这里只报「未决」，不填任何数。
pub const OPEN_WITHDRAWAL_CAP: &str = "OPEN-34";

/// 本次 explain 要找的目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// 某个 tick 上的最后一条事实。
    Tick(Tick),
    /// 某条事实的 id。
    Event(String),
}

/// 跑一次 `explain`，返回要打印的那一行 JSON。
///
/// # Errors
///
/// * [`ToolError::contradiction`] —— 参数包不符（退出码 1）；
/// * [`ToolError::usage`] —— 目标在日志里找不到（退出码 2）。
pub fn explain(state: &WorldState, target: &Target, depth: u32) -> Result<Value, ToolError> {
    let pack = parameter_pack(state)?;
    let start = locate(state, target)?;
    let chain = trace(state, &start, depth.max(1));
    let head = find(state, &start);
    Ok(json!({
        "kind": "explain",
        "world_id": state.meta.world_id.to_hex(),
        "parameter_pack": pack,
        "target": {
            "event_id": start,
            "kind": head.map(|event| event.kind().as_str().to_owned()),
            "tick": head.map(|event| event.tick().get().to_string()),
        },
        "depth": depth,
        "chain": chain,
        "withdrawal_cap": {
            "link": "open",
            "decision": OPEN_WITHDRAWAL_CAP,
            "reason": "取水上限判给 R6（OPEN-34）：本批不发明数值，也不假装这一环已经有答案",
        },
        "water_chain": water_chain(state, &start),
    }))
}

/// 六环（这里是七环，土壤水单独算一环）的状态侧旁证：一个缺环都不许省略。
///
/// # 为什么不给这几环补事件
///
/// 降雨由 RNG 现算、产流是 `Basin::apply_day` 的返回值、供水是一条 mutation（`SetWaterDay`），
/// 三者**都不是事件**。`docs/14:236` 与 R6 的验证记录都定过口径：这类环的 `caused_by` 留
/// `None` 是**诚实报缺**，硬指一条就是伪造因果。所以这里不补事件，另给一条状态侧的旁证。
///
/// # 证据类型只有五种
///
/// * `event` —— 叙事日志里真有那条事实（目前只有供水/缺口这一环可能有 `water.shortage`）；
/// * `state` —— 状态里直接读得到（土壤水、产流、取水、缺口、库存与报价）；
/// * `state_recompute` —— 状态里没有，但能从状态**按同一套规则重算**（降雨）；
/// * `state_stale` —— 状态里有，但那是**当前日**的读数，而追的目标日在更早的一天。
///
/// 缺就是缺：拿不到数的环写 `missing` 并说明为什么，绝不填一个看起来像样的数。
fn water_chain(state: &WorldState, start: &str) -> Value {
    let tick = state
        .narrative
        .events
        .iter()
        .find(|event| event.event_id().as_str() == start)
        .map_or(Tick::ZERO, world_domain::EventEnvelope::tick);
    // 状态里的水账只有**最近一天**的数值（`runoff_ml_day` / `abstracted_ml_day` 每天被整列覆盖）。
    // 追一个更早的日子时，那几环读到的是今天的账，不是那天的。这一点必须写在输出里：把它当成
    // 「那天的产流」就是拿今天的数冒充历史，正是 `docs/14:236` 禁止的那种猜。
    let clock = &state.meta.clock;
    let same_day = world_sim::nature::day_index(clock, state.meta.tick)
        .zip(world_sim::nature::day_index(clock, tick))
        .is_some_and(|(current, target)| current == target);
    json!({
        "tick": tick.get().to_string(),
        "state_tick": state.meta.tick.get().to_string(),
        "note": "六环里降雨/产流/供水都不是事件：本段是状态侧旁证，不是因果证据。",
        "day_matches_target": same_day,
        "day_note": if same_day {
            "目标 tick 与状态所在的是同一天：下面几环就是那天的数值"
        } else {
            "目标 tick 早于状态所在的当前日：产流/取水/供水/缺口/库存这几环只有**当前**读数，\
             状态不保存历史日的水账。降雨与作物满足率可以按目标日重算，其余几环不要当成那天的数"
        },
        "rings": [
            rain_ring(state, tick),
            soil_ring(state),
            runoff_ring(state, same_day),
            withdrawal_ring(state, same_day),
            supply_ring(state, tick),
            crop_ring(state, same_day),
            price_ring(state, same_day),
        ],
    })
}

/// 一环的 JSON 形状：名字、数值、证据类型，外带一句人话。
fn water_ring(name: &str, evidence: &str, values: Value, note: &str) -> Value {
    json!({
        "ring": name,
        "evidence": evidence,
        "values": values,
        "note": note,
    })
}

/// 降雨：从状态按同一条 RNG 流重抽。
///
/// 语料里**没有**保存过任何一天的降雨量，所以这里只能重算。重算值可以与 `runoff_ml_day`
/// 做量级核对，但它不是「那天真的下了这么多」的实测——`state_recompute` 这个标签就是在说
/// 这件事。
fn rain_ring(state: &WorldState, tick: Tick) -> Value {
    match world_sim::systems::hydrology_system::rain_on(state, tick) {
        Some(um) => water_ring(
            "rainfall",
            "state_recompute",
            json!({ "depth_um": um.get() }),
            "按 (world_seed, SystemId(51), tick, Purpose::Hydrology) 重抽同一条 RNG 流；\
             语料里没有那一天的降雨记录，这是重算不是实测",
        ),
        None => water_ring(
            "rainfall",
            "missing",
            json!({}),
            "这个世界没有主行星，没有可重算的降雨",
        ),
    }
}

/// 土壤水：状态里直接读，25 块合计（微米是逐格深度，这里给的是全流域总量）。
fn soil_ring(state: &WorldState) -> Value {
    let soils = state.hydro.basin.soils();
    if soils.is_empty() {
        return water_ring(
            "soil_water",
            "missing",
            json!({}),
            "水文层没有激活（这个世界没有行星），逐格含水量为空",
        );
    }
    let total: i64 = soils.iter().copied().sum();
    water_ring(
        "soil_water",
        "state",
        json!({
            "cells": soils.len(),
            "total_depth_um": total,
            "capacity_um": state.hydro.basin.capacity().get(),
        }),
        "state.hydro.basin 的逐格含水量合计；单位是深度微米，不换算成体积",
    )
}

/// 产流：`Basin::apply_day` 的返回值经 25 块汇总后落进状态。
fn runoff_ring(state: &WorldState, same_day: bool) -> Value {
    let runoff: i64 = state.water.runoff_ml_day.iter().copied().sum();
    water_ring(
        "runoff",
        if same_day { "state" } else { "state_stale" },
        json!({
            "total_ml": runoff,
            "blocks": state.water.runoff_ml_day.len(),
        }),
        "state.water.runoff_ml_day 的 25 块合计；产流本身是 apply_day 的返回值，不是事件",
    )
}

/// 取水：许可（份额 × 全流域上限）与实际取走的水。
fn withdrawal_ring(state: &WorldState, same_day: bool) -> Value {
    let abstracted: i64 = state.water.abstracted_ml_day.iter().copied().sum();
    let to_channel: i64 = state.water.to_channel_ml_day.iter().copied().sum();
    water_ring(
        "withdrawal",
        if same_day { "state" } else { "state_stale" },
        json!({
            "cap_ml_day": state.water.cap_ml_day,
            "share_ppm": state.water.share_ppm.clone(),
            "abstracted_ml": abstracted,
            "to_channel_ml": to_channel,
            "decision": OPEN_WITHDRAWAL_CAP,
        }),
        "上限是 OPEN-34 的业务约束（不是实测）；取水这一环同样不是事件",
    )
}

/// 供水与缺口：站点账 + `water.shortage` 事件（有就是 event，没有就是 missing）。
///
/// 这一环是全链里**唯一**可能既有状态又有事件的一环，所以两个都报：事件证明「那天被记录了」，
/// 状态证明「今天还在账上」。
fn supply_ring(state: &WorldState, tick: Tick) -> Value {
    let shortage: Vec<&str> = state
        .narrative
        .events
        .iter()
        .filter(|event| event.tick() == tick)
        .filter(|event| event.kind().as_str() == world_sim::water::EVENT_KIND_WATER_SHORTAGE)
        .map(|event| event.event_id().as_str())
        .collect();
    let demand: i64 = state.water.sites.values().map(|s| s.demand_ml_day).sum();
    let supplied: i64 = state.water.sites.values().map(|s| s.supplied_ml_day).sum();
    let shortfall: i64 = state.water.sites.values().map(|s| s.shortfall_ml_day).sum();
    let starving = state
        .water
        .sites
        .values()
        .filter(|s| s.shortfall_ml_day > 0)
        .count();
    let evidence = if shortage.is_empty() {
        "state"
    } else {
        "event"
    };
    let note = if shortage.is_empty() {
        "这一天没有 water.shortage 事件：供水侧只有状态旁证，缺口为 0 或被日门滤掉了"
    } else {
        "这一天有 water.shortage 事件，事件 id 在 event_ids 里；缺口数同样是状态侧读数"
    };
    water_ring(
        "supply",
        evidence,
        json!({
            "sites": state.water.sites.len(),
            "demand_ml": demand,
            "supplied_ml": supplied,
            "shortfall_ml": shortfall,
            "sites_in_shortfall": starving,
            "agriculture_in_demand": true,
            "event_ids": shortage,
        }),
        note,
    )
}

/// 作物：这一天各地点的供水满足率，就是 `farming_system` 折减收成时用的那个数。
///
/// 它报的是**取水侧**的满足率（生活 + 农业的账），不是作物的生理需水满足率——差别见
/// `crate::systems::hydrology_system::site_demands` 的说明。
fn crop_ring(state: &WorldState, same_day: bool) -> Value {
    let sites: Vec<Value> = state
        .water
        .sites
        .iter()
        .map(|(location, site)| {
            let ratio = if site.demand_ml_day <= 0 {
                10_000
            } else {
                (site.supplied_ml_day.max(0) * 10_000 / site.demand_ml_day).clamp(0, 10_000)
            };
            json!({
                "location": location.to_string(),
                "supply_ratio_bp": ratio,
            })
        })
        .collect();
    water_ring(
        "crop",
        // 满足率是现算的，但**输入**是当前日的水账：追旧日子时它同样是旧读数。
        if same_day {
            "state_recompute"
        } else {
            "state_stale"
        },
        json!({
            "fields": state.material.fields.len(),
            "sites": sites,
        }),
        "满足率由 state.water.sites 现算，与 farming_system 用的是同一个商；\
         地形/气候上限（RAIN 6,000 / IRRIGATED 9,000 / DESERT 3,000）不在状态里，本环不报",
    )
}

/// 价格：各市场的库存与报价。
///
/// 价格是库存的**纯函数**（`market_system`），不是水的函数。这里报它是为了让「作物收到仓里
/// 之后会不会反映到价格」有据可查，而**不是**宣称有一条「水 → 价格」的因果边。
fn price_ring(state: &WorldState, same_day: bool) -> Value {
    let markets: Vec<Value> = state
        .economy
        .markets
        .values()
        .map(|market| {
            let goods: Vec<Value> = market
                .goods
                .iter()
                .map(|(good, ledger)| {
                    json!({
                        "good": good.code(),
                        "stock_g": ledger.stock.get(),
                        "price": ledger.price.get(),
                    })
                })
                .collect();
            json!({
                "location": market.location.to_string(),
                "goods": goods,
            })
        })
        .collect();
    water_ring(
        "price",
        if same_day { "state" } else { "state_stale" },
        json!({ "markets": markets }),
        "价格是库存的纯函数（market_system），水不直接进报价公式：这一环没有水到价格的因果边",
    )
}
/// 参数包五项，加上「是否与当前构建一致」的判定。
///
/// # Errors
///
/// 摘要对不上时 [`ToolError::contradiction`]：两个摘要都写进消息里，让人能看出差在哪一版。
pub fn parameter_pack(state: &WorldState) -> Result<Value, ToolError> {
    let current = calibration_digest();
    let recorded = state.meta.calibration_digest;
    let pack = json!({
        "world_seed": state.meta.world_seed.to_string(),
        "generator_version": state.meta.generator_version.get(),
        "dataset_version": state.meta.dataset_version.get(),
        "content_hash": hex(&state.meta.content_hash),
        "content_origin": state.meta.content_origin,
        "calibration_digest": hex(&recorded),
        "calibration_digest_current": hex(&current),
    });
    if recorded != current {
        return Err(ToolError::contradiction(format!(
            "参数包不符：这个世界记的校准摘要 {} 与当前构建的 {} 不同，\
             换过校准参数的世界不能拿当前常数解释，本命令拒绝给出结论（docs/14:237）",
            hex(&recorded),
            hex(&current)
        )));
    }
    Ok(pack)
}

/// 把目标解析成一条真实存在的事件 id。
fn locate(state: &WorldState, target: &Target) -> Result<String, ToolError> {
    let events = &state.narrative.events;
    match target {
        Target::Event(id) => {
            let found = find(state, id).is_some();
            if !found {
                // 找不到有可能是「太老，已经归档」：那与「从来没有过」是两件事，必须分开说。
                let archived = state.narrative.archived_through.get();
                let hint = if archived > 0 {
                    format!("（这段历史已归档到 seq {archived}，归档页的因果追查是 R5 后半）")
                } else {
                    String::from("（这个世界的叙事日志里没有这条事实）")
                };
                return Err(ToolError::usage(format!(
                    "找不到事件 {id}：本批 explain 只追还在叙事日志里的事实{hint}"
                )));
            }
            Ok(id.clone())
        }
        Target::Tick(tick) => {
            // 该 tick 的**最后一条**事实：一个 tick 里常有几十条，取最后一条才是「这一天结束时
            // 落定的那句话」，也才与 digest 事件指向同一批事实。
            let last = events.iter().rev().find(|event| event.tick() == *tick);
            match last {
                Some(event) => Ok(event.event_id().as_str().to_owned()),
                None => Err(ToolError::usage(format!(
                    "tick {} 上没有已提交的事实：日志里最早的一条在 tick {}、最晚的在 tick {}",
                    tick.get(),
                    events.first().map_or(0, |event| event.tick().get()),
                    events.last().map_or(0, |event| event.tick().get()),
                ))),
            }
        }
    }
}

/// 沿 `caused_by` 从 `start` 往回走，返回一环一环的 JSON。
fn trace(state: &WorldState, start: &str, depth: u32) -> Vec<Value> {
    let mut chain = Vec::new();
    let mut current = start.to_owned();
    let mut steps = 0u32;
    loop {
        let Some(event) = find(state, &current) else {
            // 指过去的那一环在日志里不存在：这说明日志被裁剪过或 id 拼错了。
            // 两种都不是「没有因」，所以单独报一种状态，而不是 missing。
            chain.push(ring(
                &current,
                None,
                "dangling",
                "因果边指向的事实不在叙事日志里（可能已归档或被裁剪）",
            ));
            break;
        };
        chain.push(ring(
            event.event_id().as_str(),
            Some(event),
            "evidence",
            "该环在叙事日志里有事实",
        ));
        steps += 1;
        match event.caused_by() {
            None => {
                chain.push(ring(
                    "-",
                    None,
                    "missing",
                    "该环无因果边：本批只给出生压力、收成、载具到站三类补了边，其余保持 None",
                ));
                break;
            }
            Some(CausedBy::Event(id)) => {
                if steps >= depth {
                    chain.push(ring(
                        id.as_str(),
                        None,
                        "truncated",
                        "还有更早的因，但已到 --depth 上限；本批不继续追",
                    ));
                    break;
                }
                current = id.as_str().to_owned();
            }
            Some(CausedBy::Command(id)) => {
                chain.push(ring(
                    id.as_str(),
                    None,
                    "broken",
                    "这一环指向一条命令，而本仓没有 command 输入日志落盘：追过去追不到持久化记录",
                ));
                break;
            }
            Some(CausedBy::Proposal(id)) => {
                chain.push(ring(
                    id.as_str(),
                    None,
                    "proposal",
                    "这一环由一条 proposal 引起；裁决记录在事件的 payload 里，不另存实体",
                ));
                break;
            }
        }
    }
    chain
}

/// 一环链条的 JSON 形状。
fn ring(id: &str, event: Option<&EventEnvelope>, link: &str, reason: &str) -> Value {
    match event {
        Some(event) => json!({
            "event_id": id,
            "link": link,
            "reason": reason,
            "kind": event.kind().as_str(),
            "tick": event.tick().get().to_string(),
            "sequence": event.sequence().get(),
            "actor": format!("{:?}", event.actor()),
            // 实体的文本形式就是它的稳定 id 表示；这里不自己拼十六进制，
            // 那等于在 CLI 里再定义一份「实体怎么写」。
            "subject": event.subject().to_string(),
            "place": event.place().map(|place| place.to_string()),
        }),
        None => json!({
            "event_id": id,
            "link": link,
            "reason": reason,
        }),
    }
}

/// 按事件 id 在叙事日志里找一条事实。
fn find<'a>(state: &'a WorldState, id: &str) -> Option<&'a EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .find(|event| event.event_id().as_str() == id)
}

/// 32 字节摘要的小写十六进制。
fn hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload,
        SystemId,
    };

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("测试用实体 id")
    }

    fn event(sequence: u32, at: u64, kind: &str, caused_by: Option<CausedBy>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("事件 id"),
            WorldState::default().meta.world_id,
            Tick::new(at),
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind"),
            EventActor::System(SystemId::new(11)),
            entity(EntityKind::Location, 1),
            Payload::new(Vec::new()),
            caused_by,
        )
    }

    fn world(events: Vec<EventEnvelope>) -> WorldState {
        let mut state = WorldState::default();
        state.narrative.events = events;
        state
    }

    /// 参数包不符必须**拒绝**，而且两个摘要都在消息里——不许给近似结论。
    #[test]
    fn a_different_calibration_pack_is_refused() {
        let mut state = world(vec![event(0, 1, "being.born", None)]);
        // 模拟「这个世界的参数包是另一套」：把记下的摘要改一位。
        state.meta.calibration_digest[0] ^= 0xFF;
        let expected = state.meta.calibration_digest;
        let error = explain(&state, &Target::Event("evt_0".to_owned()), DEFAULT_DEPTH)
            .expect_err("参数包不符必须拒绝");
        assert_eq!(
            error.exit(),
            crate::error::Exit::Contradiction,
            "必须是退出码 1"
        );
        let message = error.message();
        assert!(message.contains("参数包不符"), "{message}");
        assert!(
            message.contains(&hex(&calibration_digest())),
            "要写出当前构建的摘要：{message}"
        );
        assert!(
            message.contains(&hex(&expected)),
            "要写出世界记的摘要：{message}"
        );
    }

    /// 有因果边的一环要连着走：收成 → 出生 → 缺环，每一环都标明状态。
    #[test]
    fn a_chain_walks_the_recorded_cause_and_reports_the_missing_link() {
        let state = world(vec![
            event(0, 3, "being.born", None),
            event(
                1,
                3,
                "material.field_harvested",
                Some(CausedBy::Event(EventId::new("evt_0").expect("id"))),
            ),
        ]);
        let line =
            explain(&state, &Target::Event("evt_1".to_owned()), DEFAULT_DEPTH).expect("explain");
        let chain = line["chain"].as_array().expect("chain is an array");
        assert_eq!(chain.len(), 3, "收成 → 出生 → 缺环：{chain:?}");
        assert_eq!(chain[0]["event_id"], "evt_1");
        assert_eq!(chain[0]["link"], "evidence");
        assert_eq!(chain[1]["event_id"], "evt_0");
        assert_eq!(chain[1]["link"], "evidence");
        assert_eq!(chain[2]["link"], "missing", "没有因果边的环必须显式报缺");
    }

    /// 指向 command 的边是**断的**：本仓没有 command 输入日志，必须如实写「断」。
    #[test]
    fn a_command_cause_is_reported_as_broken() {
        let state = world(vec![event(
            0,
            1,
            "world.set_flag",
            Some(CausedBy::Command(
                world_domain::CommandId::new("cmd-0001").expect("id"),
            )),
        )]);
        let line =
            explain(&state, &Target::Event("evt_0".to_owned()), DEFAULT_DEPTH).expect("explain");
        let chain = line["chain"].as_array().expect("chain");
        assert_eq!(chain[1]["link"], "broken", "{chain:?}");
        assert!(
            chain[1]["reason"]
                .as_str()
                .expect("reason")
                .contains("没有 command 输入日志"),
            "{:?}",
            chain[1]
        );
    }

    /// 取水上限永远是 open，且只报 OPEN-34，不给数值。
    #[test]
    fn the_withdrawal_cap_is_reported_as_an_open_decision() {
        let state = world(vec![event(0, 1, "being.born", None)]);
        let line = explain(&state, &Target::Tick(Tick::new(1)), DEFAULT_DEPTH).expect("explain");
        assert_eq!(line["withdrawal_cap"]["link"], "open");
        assert_eq!(line["withdrawal_cap"]["decision"], OPEN_WITHDRAWAL_CAP);
    }

    /// 找不到目标时是用法错误（退出码 2），不是「没有因」。
    #[test]
    fn a_missing_target_is_a_usage_error() {
        let state = world(vec![event(0, 1, "being.born", None)]);
        let error = explain(&state, &Target::Event("evt_404".to_owned()), DEFAULT_DEPTH)
            .expect_err("找不到必须报错");
        assert_eq!(error.exit(), crate::error::Exit::Usage);
        let error = explain(&state, &Target::Tick(Tick::new(99)), DEFAULT_DEPTH)
            .expect_err("空 tick 必须报错");
        assert_eq!(error.exit(), crate::error::Exit::Usage);
    }

    /// 深度上限要写在末环上，不能把「没追到」写成「没有因」。
    #[test]
    fn the_depth_limit_is_reported_as_truncation() {
        let state = world(vec![
            event(0, 1, "being.born", None),
            event(
                1,
                2,
                "a.b",
                Some(CausedBy::Event(EventId::new("evt_0").expect("id"))),
            ),
            event(
                2,
                3,
                "c.d",
                Some(CausedBy::Event(EventId::new("evt_1").expect("id"))),
            ),
        ]);
        let line = explain(&state, &Target::Event("evt_2".to_owned()), 1).expect("explain");
        let chain = line["chain"].as_array().expect("chain");
        assert_eq!(
            chain.last().expect("last")["link"],
            "truncated",
            "{chain:?}"
        );
    }

    /// 六环里没有事件的那几环，必须给状态侧旁证，并且**逐环标明**证据类型。
    ///
    /// 这是 R5b 的出口：一个缺水日要能顺着把七个读数看全，缺的环写 missing，不猜。
    #[test]
    fn the_water_chain_reports_every_ring_with_its_evidence_kind() {
        let state = world(vec![event(0, 1, "being.born", None)]);
        let line = explain(&state, &Target::Tick(Tick::new(1)), DEFAULT_DEPTH).expect("explain");
        let rings = line["water_chain"]["rings"]
            .as_array()
            .expect("rings 是数组");
        let names: Vec<&str> = rings
            .iter()
            .map(|ring| ring["ring"].as_str().expect("每环都有名字"))
            .collect();
        assert_eq!(
            names,
            vec![
                "rainfall",
                "soil_water",
                "runoff",
                "withdrawal",
                "supply",
                "crop",
                "price",
            ],
            "七环一个都不许省",
        );
        for ring in rings {
            let evidence = ring["evidence"].as_str().expect("每环都要标证据类型");
            assert!(
                matches!(
                    evidence,
                    "event" | "state" | "state_recompute" | "state_stale" | "missing"
                ),
                "证据类型只有这五种，拿到的是 {evidence}",
            );
        }
        // 空世界没有主行星：降雨这一环必须是 missing，而不是编一个 0 毫米的雨天。
        assert_eq!(rings[0]["evidence"], "missing", "没有行星就没有可重算的雨");
    }

    /// 状态有、日志没有的环只能是状态侧证据；连状态都没有就报 missing。
    #[test]
    fn a_missing_ring_is_reported_as_missing_and_never_invented() {
        let state = world(vec![event(0, 1, "material.field_harvested", None)]);
        let line =
            explain(&state, &Target::Event("evt_0".to_owned()), DEFAULT_DEPTH).expect("explain");
        let rings = line["water_chain"]["rings"].as_array().expect("rings");
        // 默认世界的水文段是满的 1,000 格：土壤水这一环读得到，就必须标 state 而不是缺环。
        assert_eq!(rings[1]["ring"], "soil_water");
        assert_eq!(rings[1]["evidence"], "state");
        assert_eq!(rings[1]["values"]["cells"], 1_000, "20 × 50 的网格");
        // 没有主行星 → 降雨这一环只能是 missing（与上一个测试同一条判据，这里再钉一遍口径）。
        assert_eq!(rings[0]["evidence"], "missing");
        // 供水这一环：状态里一个站点都没有，事件也没有 → 证据仍是 state（账是空的，不是缺账）。
        assert_eq!(rings[4]["ring"], "supply");
        assert_eq!(rings[4]["values"]["sites"], 0);
        assert_eq!(
            rings[4]["values"]["event_ids"]
                .as_array()
                .expect("数组")
                .len(),
            0,
            "没有缺水事件就不许编一个",
        );
    }
}
