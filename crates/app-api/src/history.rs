//! 按实体查履历：一个地块、建筑、田块、畜群、矿脉、载具（或人物、地点、势力）经历过什么。
//!
//! # 三条来源，行上标清，绝不混演
//!
//! 1. `live` —— 内存里已提交的事件（[`world_sim::state::Narrative::events`]），
//!    只留最近 `DURABLE_KEEP` 条持久类事件，更早的已经进归档；
//! 2. `archive` —— 已归档的更早事件（[`EventHistory`]）。归档文件只按
//!    `(tick, sequence)` 做块索引，**没有实体索引**，所以按实体查只能从新到旧顺序
//!    扫描，单次查询最多扫 [`ARCHIVE_SCAN_LIMIT`] 条；
//! 3. `state` —— 状态里自带 tick 的事实。当前只有建筑的
//!    [`world_sim::material::Structure::built_at`]：内核在施工进度首次达到 100% 的那一 tick 写入一次。
//!
//! # 物质实体记的是「变化」，不是「存在」
//!
//! JOB-0118 之前这里写着「物质六表结构上不可能出现」，现在不是了：`has_entity` 认了
//! material 的六张表，施工、维护、耕作、畜牧、开采、运输六个系统也开始发事件（落成、修葺、
//! 倒塌、收成、添口、出栏、死光、采空、上路、到站）。所以一个地块、一座建筑、一条矿脉
//! 现在查得到自己经历过什么。
//!
//! 但「开始存在」那一刻仍然不记：`FoundParcel`、`FoundStructure`、`FoundField`、`FoundHerd`、
//! `FoundDeposit`、`CommissionVehicle` 都不发事件，物化出来的世界照样一行都没有。所以
//! 刚开出来的世界查物质实体得到的是空履历，`coverage` 是 `partial`，`notes` 会写明
//! 「创建本身没有记」。**不许为了凑数编历史。**
//!
//! # 顺序
//!
//! 一律按 tick **倒序**（新的在前，[`ORDER_NEWEST_FIRST`]）：tick 大的在前；同一 tick 内事件按
//! `sequence` 倒序，状态推导行（没有序号）排在同 tick 的事件之后。

use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use world_domain::{EntityId, EntityKind, EventActor, EventEnvelope, Tick};
use world_sim::state::WorldState;

use crate::error::ApiError;
use crate::projection::{EventHistory, validate_world_id};

/// `limit` 省略时的条数。
pub const DEFAULT_HISTORY_LIMIT: u32 = 100;

/// `limit` 的上限。超过它是 `INVALID_ARGUMENT`，不静默截断：
/// 调用方以为已经看到全部、其实被削掉一截，比直接报错更糟。
pub const MAX_HISTORY_LIMIT: u32 = 1000;

/// 单次查询最多扫描多少条归档事件。
///
/// 归档没有实体索引，只能顺序扫；不设上限的话，一个从来不出现的实体就能让读口把整个归档
/// 扫一遍。扫到上限还没凑够行时，返回值会在 `notes` 里说明「更早的没有扫完」。
pub const ARCHIVE_SCAN_LIMIT: usize = 4096;

/// 每次向归档要多少条（从新到旧）。
const ARCHIVE_PAGE: usize = 256;

/// 顺序标记：tick 倒序，新的在前。
pub const ORDER_NEWEST_FIRST: &str = "newest_first";

/// 原因码：`entity_id` 不是合法的 base32 实体 id。
pub const REASON_INVALID_ENTITY_ID: &str = "invalid-entity-id";

/// 原因码：实体 id 合法，但这个世界里没有这个实体（不是「它没做过事」）。
pub const REASON_UNKNOWN_ENTITY: &str = "unknown-entity";

/// 原因码：`limit` 为 0 或超过 [`MAX_HISTORY_LIMIT`]。
pub const REASON_LIMIT_OUT_OF_RANGE: &str = "limit-out-of-range";

/// 来源标记：内存里的事件日志。
pub const SOURCE_LIVE: &str = "live";

/// 来源标记：已归档的更早事件。
pub const SOURCE_ARCHIVE: &str = "archive";

/// 来源标记：状态里自带 tick 的事实。
pub const SOURCE_STATE: &str = "state";

/// 覆盖标记：这个世界里能查到的记录都查了。
pub const COVERAGE_COMPLETE: &str = "complete";

/// 覆盖标记：有一段没记或没读到，`notes` 会说明是哪一段。
pub const COVERAGE_PARTIAL: &str = "partial";

/// 状态推导行的机器码前缀：`state.` 开头的种类不是事件种类，别把它当事件查。
const STATE_KIND_PREFIX: &str = "state.";

/// 按实体查履历的请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct HistoryRequest {
    /// 要查的世界，32 位小写十六进制 id。
    pub world_id: String,
    /// 要查的实体，26 位大写 base32 实体 id（地块、建筑、人物、地点……都行）。
    pub entity_id: String,
    /// 最多返回多少行；省略时 [`DEFAULT_HISTORY_LIMIT`]，上限 [`MAX_HISTORY_LIMIT`]。
    ///
    /// `0` 和超过上限的值都是 `INVALID_ARGUMENT`（原因码 [`REASON_LIMIT_OUT_OF_RANGE`]）。
    pub limit: Option<u32>,
}

/// 履历里的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct EntityHistoryRow {
    /// 发生的那一 tick，u64 十进制字符串。
    pub tick: String,
    /// 事件在该 tick 内的序号；状态推导行没有序号，给 `null`。
    pub sequence: Option<u32>,
    /// 机器码：事件种类名（如 `being.born`），或状态推导行的 `state.*`。
    pub kind: String,
    /// 中文种类名；表里没有的机器码直接回退成机器码本身，不编中文。
    pub kind_name: String,
    /// 一句中文摘要。
    pub summary: String,
    /// 相关地点 id（base32）；事件没记地点、或地点不在状态里时给 `null`。
    pub place_id: Option<String>,
    /// 相关地点名；取不到给 `null`。
    pub place_name: Option<String>,
    /// 数据来源：`live` / `archive` / `state`。
    pub source: String,
}

/// 一个实体的履历。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct EntityHistoryDto {
    /// 这个实体所在的世界，32 位小写十六进制 id。
    pub world_id: String,
    /// 被查的实体，26 位大写 base32 id。
    pub entity_id: String,
    /// 实体的种类机器码（`parcel`、`structure`、`being`……）。
    pub entity_kind: String,
    /// 实体种类的中文名。
    pub entity_kind_name: String,
    /// 行序，恒为 [`ORDER_NEWEST_FIRST`]（tick 倒序，新的在前）。
    pub order: String,
    /// 读取时世界的 tick，u64 十进制字符串。
    pub now_tick: String,
    /// 本次请求实际生效的 `limit`。
    pub limit: u32,
    /// 实际返回的行数。
    pub returned: u32,
    /// `true` 表示还有更早的行没返回（不是「没有更多」）。
    pub truncated: bool,
    /// `complete` 或 `partial`；`partial` 时看 `notes`。
    pub coverage: String,
    /// 中文说明：哪一段没记、哪一段没读到。空数组表示没有要说明的。
    pub notes: Vec<String>,
    /// 履历行，按 [`ORDER_NEWEST_FIRST`]。
    pub rows: Vec<EntityHistoryRow>,
}

/// 内部收集项：排序需要原始数值，行里存的是字符串。
struct Entry {
    tick: u64,
    /// 0 = 事件行，1 = 状态推导行；同 tick 内事件排在状态行前面。
    class: u8,
    sequence: u32,
    row: EntityHistoryRow,
}

/// 按实体查履历。
///
/// `history` 是归档的读口；传 `None` 表示这次调用拿不到归档（世界还没有归档文件，
/// 或归档打不开）——那样更早的一段读不到，返回值里会写明，而不是假装「它只做过这些事」。
///
/// # Errors
///
/// * `INVALID_ARGUMENT` + `details.reason = "invalid-entity-id"` —— 实体 id 写错；
/// * `INVALID_ARGUMENT` + `details.reason = "unknown-entity"` —— 这个世界里没有这个实体；
/// * `INVALID_ARGUMENT` + `details.reason = "limit-out-of-range"` —— `limit` 越界；
/// * `INVALID_ARGUMENT` —— `world_id` 缺失/写错/不是当前世界；
/// * `INTERNAL` —— 归档读不动。
pub fn entity_history(
    state: &WorldState,
    request: &HistoryRequest,
    history: Option<&mut (dyn EventHistory + 'static)>,
    correlation_id: &str,
) -> Result<EntityHistoryDto, ApiError> {
    let world_id = validate_world_id(state, &request.world_id, correlation_id)?;
    let limit = resolve_limit(request.limit, correlation_id)?;
    let entity_id = parse_entity_id(&request.entity_id, correlation_id)?;
    let kind = entity_id.kind();

    if !entity_present(state, entity_id) {
        return Err(ApiError::invalid_argument(
            format!(
                "entity {} does not exist in world {:?}",
                entity_id.to_base32(),
                world_id.to_hex()
            ),
            correlation_id,
        )
        .with_details(json!({
            "reason": REASON_UNKNOWN_ENTITY,
            "entity_id": entity_id.to_base32(),
            "entity_kind": kind.as_str(),
        })));
    }

    let now = state.meta.tick.get();
    let cap = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut entries: Vec<Entry> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut partial = false;

    // 一、内存里的事件日志。
    for event in &state.narrative.events {
        if event.subject() == entity_id {
            entries.push(event_entry(state, event, SOURCE_LIVE));
        }
    }

    // 二、状态里自带的 tick 事实（目前只有建筑落成）。
    if kind == EntityKind::Structure
        && let Some(structure) = state.material.structures.get(&entity_id)
    {
        if let Some(built_at) = structure.built_at {
            entries.push(state_entry(state, structure, built_at));
        } else {
            notes.push(
                "这座建筑还没有落成：施工进度第一次达到满值的那一 tick 才会被记下，之前它没有自己的时间线。"
                    .to_owned(),
            );
        }
    }

    // 三、更早的归档。只在还需要更多行、且确实有归档时才扫。
    // 「有没有归档」不能看 archived_through：它是每 tick 从 0 起算的序号，0 也是合法的
    // 「第 0 条已归档」。状态里用「摘要全是零」当哨兵（见 Narrative::archive_digest 的注释）。
    if entries.len() <= cap && state.narrative.archive_digest != [0u8; 32] {
        match history {
            None => {
                partial = true;
                notes.push(
                    "这个世界有更早的事件已经归档（状态里记着归档边界与链摘要），但这次调用打不开归档文件，那一段读不到。"
                        .to_owned(),
                );
            }
            Some(history) => {
                let (scanned, hit_cap) = scan_archive(
                    state,
                    entity_id,
                    history,
                    &mut entries,
                    cap.saturating_add(1),
                    correlation_id,
                )?;
                if hit_cap {
                    partial = true;
                    notes.push(format!(
                        "更早的归档只按从新到旧扫了 {scanned} 条（单次查询上限 {ARCHIVE_SCAN_LIMIT} 条），没有扫完；这不代表更早没有记录。"
                    ));
                }
            }
        }
    }

    // 物质层记的是「变化」不是「存在」：创建不发事件，所以刚开出来的世界查物质实体
    // 得到的是空履历（JOB-0118）。说明白，而不是给个空数组让调用方猜。
    if is_material_kind(kind) {
        partial = true;
        notes.push(
            "物质层（地块、建筑、田块、畜群、矿脉、载具）记的是变化：落成、修葺、倒塌、收成、添口、出栏、死光、采空、上路、到站都会记一笔。但「开始存在」那一刻不记（开地、开矿、开田、开群、造车都不发事件），所以刚开出来的世界查这些实体会是空履历。状态里另有一条证据：建筑落成的 tick。"
                .to_owned(),
        );
    }

    notes.push(
        "事件按主体（subject）匹配：只有这个实体本身是事件主体时才会出现在这里；行上的地点是事件发生地，不代表这个实体经历过那件事。"
            .to_owned(),
    );

    // tick 倒序，同 tick 内事件在前（class 0 先），事件之间 sequence 倒序。
    entries.sort_by(|a, b| {
        b.tick
            .cmp(&a.tick)
            .then_with(|| a.class.cmp(&b.class))
            .then_with(|| b.sequence.cmp(&a.sequence))
    });

    let total = entries.len();
    let truncated = total > cap;
    entries.truncate(cap);
    let rows: Vec<EntityHistoryRow> = entries.into_iter().map(|entry| entry.row).collect();

    Ok(EntityHistoryDto {
        world_id: world_id.to_hex(),
        entity_id: entity_id.to_base32(),
        entity_kind: kind.as_str().to_owned(),
        entity_kind_name: entity_kind_name(kind).to_owned(),
        order: ORDER_NEWEST_FIRST.to_owned(),
        now_tick: now.to_string(),
        limit,
        returned: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        truncated,
        coverage: if partial {
            COVERAGE_PARTIAL.to_owned()
        } else {
            COVERAGE_COMPLETE.to_owned()
        },
        notes,
        rows,
    })
}

/// 解析 `limit`：省略给默认值，越界直接拒绝。
fn resolve_limit(limit: Option<u32>, correlation_id: &str) -> Result<u32, ApiError> {
    match limit {
        None => Ok(DEFAULT_HISTORY_LIMIT),
        Some(value) if value == 0 || value > MAX_HISTORY_LIMIT => Err(ApiError::invalid_argument(
            format!("limit {value} is out of range; expected 1..={MAX_HISTORY_LIMIT}"),
            correlation_id,
        )
        .with_details(json!({
            "reason": REASON_LIMIT_OUT_OF_RANGE,
            "limit": value,
            "max": MAX_HISTORY_LIMIT,
        }))),
        Some(value) => Ok(value),
    }
}

/// 解析实体 id：空的、写错的都给 `invalid-entity-id`，不当成「没这个实体」。
pub(crate) fn parse_entity_id(text: &str, correlation_id: &str) -> Result<EntityId, ApiError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_argument(
            "missing entity_id; the request must name the entity to look up",
            correlation_id,
        )
        .with_details(json!({ "reason": REASON_INVALID_ENTITY_ID })));
    }
    EntityId::from_base32(trimmed).map_err(|source| {
        ApiError::invalid_argument(
            format!("malformed entity_id {trimmed:?}: {source}"),
            correlation_id,
        )
        .with_details(json!({
            "reason": REASON_INVALID_ENTITY_ID,
            "entity_id": trimmed,
        }))
    })
}

/// 这个实体是不是真的在状态里。
///
/// 物质层六张表现在也在 [`WorldState::has_entity`] 里了，但这里仍先按种类查（读口不依赖内核口径），其余的交给
/// `has_entity`。两者都不认，就是这个世界里没有它。
fn entity_present(state: &WorldState, id: EntityId) -> bool {
    match id.kind() {
        EntityKind::Parcel => state.material.parcels.contains_key(&id),
        EntityKind::Structure => state.material.structures.contains_key(&id),
        EntityKind::Field => state.material.fields.contains_key(&id),
        EntityKind::Herd => state.material.herds.contains_key(&id),
        EntityKind::Deposit => state.material.deposits.contains_key(&id),
        EntityKind::Vehicle => state.material.vehicles.contains_key(&id),
        _ => state.has_entity(id),
    }
}

/// 物质层六种实体：它们只记变化，不记创建（JOB-0118）。
const fn is_material_kind(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Parcel
            | EntityKind::Structure
            | EntityKind::Field
            | EntityKind::Herd
            | EntityKind::Deposit
            | EntityKind::Vehicle
    )
}

/// 实体种类的中文名。
const fn entity_kind_name(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Universe => "宇宙",
        EntityKind::Star => "恒星",
        EntityKind::Planet => "行星",
        EntityKind::Creature => "生物",
        EntityKind::Being => "人物",
        EntityKind::Faction => "势力",
        EntityKind::Settlement => "聚落",
        EntityKind::Artifact => "器物",
        EntityKind::Region => "地区",
        EntityKind::Location => "地点",
        EntityKind::CreatureSpecies => "物种",
        EntityKind::Parcel => "地块",
        EntityKind::Structure => "建筑",
        EntityKind::Field => "田块",
        EntityKind::Herd => "畜群",
        EntityKind::Deposit => "矿脉",
        EntityKind::Vehicle => "载具",
    }
}

/// 事件种类的中文名；表里没有的给 `None`，由调用方回退成机器码（不编中文）。
fn event_kind_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "being.born" => "人物出生",
        "being.died" => "人物死亡",
        "being.death_cause" => "死亡原因",
        "being.contact" => "人物往来",
        "life.illness" => "染病",
        "life.illness_healed" => "病愈",
        "life.medical" => "就医",
        "life.trauma" => "创伤",
        "life.trauma_recovered" => "创伤愈合",
        "life.education" => "受教育",
        "life.cascade" => "连锁反应",
        "society.beings_moved" => "人口迁徙",
        "info.message" => "消息",
        "info.spread" => "消息扩散",
        "language.region_shift" => "地区语言变化",
        "customs.region" => "地区风俗",
        "customs.taboo_violated" => "触犯禁忌",
        "customs.rite" => "仪式",
        "culture.work" => "文化作品",
        "culture.work_retired" => "作品退场",
        "culture.reference" => "文化引用",
        "culture.building" => "建筑文化",
        "culture.building_state" => "建筑文化状态",
        "culture.festival" => "节庆",
        "culture.performance" => "演出",
        "trade.market_opened" => "市场开张",
        "trade.clearing" => "交易结算",
        "industry.invention" => "发明",
        "industry.workshop_founded" => "作坊创立",
        "industry.workshop_expanded" => "作坊扩建",
        "industry.power_upgrade" => "动力升级",
        "law.verdict" => "判决",
        "law.review" => "复核",
        "law.ration" => "配给",
        "exploration.quest_posted" => "发布委托",
        "exploration.quest_closed" => "委托结束",
        "exploration.route_charted" => "绘制路线",
        "exploration.colony_founded" => "建立殖民地",
        "exploration.first_contact" => "首次接触",
        "exploration.expedition_launched" => "派出远征",
        "exploration.dungeon_discovered" => "发现秘境",
        "exploration.dungeon_delved" => "探入秘境",
        "religion.sect_founded" => "教派创立",
        "religion.conversion" => "改宗",
        "religion.conflict" => "教派冲突",
        "religion.deity_ascended" => "神格升格",
        "religion.dharma" => "法理",
        "underworld.bonded" => "结契",
        "underworld.freed" => "解脱",
        "underworld.revolt" => "暴动",
        "underworld.gang" => "帮派",
        "underworld.gang_hit" => "帮派火并",
        "underworld.society" => "地下社会",
        "underworld.exposed" => "曝光",
        "underworld.identity" => "身份",
        "politics.dynasty_ascended" => "王朝建立",
        "politics.dynasty_turn" => "王朝更替",
        "politics.mandate" => "天命",
        "politics.dynasty_extinct" => "王朝覆灭",
        "politics.successor" => "继位",
        "politics.civil_war" => "内战",
        "politics.appointment" => "任命",
        "politics.removal" => "罢免",
        "politics.exam" => "科举",
        "politics.review" => "考核",
        "politics.corruption" => "贪腐",
        "politics.factionalism" => "党争",
        "diplomacy.envoy_sent" => "遣使",
        "diplomacy.envoy_result" => "使节回报",
        "diplomacy.marriage" => "联姻",
        "diplomacy.treaty" => "缔约",
        "military.rank" => "军衔",
        "military.war" => "宣战",
        "military.battle" => "交战",
        "military.peace" => "议和",
        "sports.tournament" => "赛事",
        "sports.champion_crowned" => "夺冠",
        "hero.awakened" => "英雄觉醒",
        "hero.deed" => "英雄事迹",
        "hero.fallen" => "英雄陨落",
        "stage.ambiance" => "舞台氛围",
        "fate.anchor_due" => "天命节点到期",
        "fate.anchor_resolved" => "天命节点应验",
        "fate.anchor_missed" => "天命节点错过",
        "nature.weather.extreme" => "极端天气",
        "nature.environment.degrade" => "环境恶化",
        "nature.environment.recover" => "环境恢复",
        "nature.disaster.start" => "灾害发生",
        "nature.disaster.recovered" => "灾害平息",
        "nature.plague.start" => "瘟疫爆发",
        "nature.plague.recovered" => "瘟疫平息",
        "nature.predation" => "捕食",
        "nature.herbivory" => "啃食",
        "nature.species.born" => "物种出现",
        "nature.species.hybrid" => "物种杂交",
        "nature.population.migration" => "物种迁徙",
        "nature.territory.claim" => "领地宣示",
        // 物质层的事件（JOB-0118 起物质系统也发事件）。
        "material.structure_built" => "建筑落成",
        "material.structure_repaired" => "建筑修葺",
        "material.structure_collapsed" => "建筑倒塌",
        "material.field_harvested" => "田块收成",
        "material.herd_calved" => "畜群添口",
        "material.herd_slaughtered" => "畜群出栏",
        "material.herd_lost" => "畜群死光",
        "material.deposit_exhausted" => "矿脉采空",
        "material.vehicle_departed" => "载具上路",
        "material.vehicle_arrived" => "载具到站",
        "calendar.day_boundary" => "日期分界",
        "narrative.tick_digest" => "tick 摘要",
        _ => return None,
    })
}

/// 地点（或地区）的显示名；状态里查不到就给 `None`，不拿 id 冒充名字。
fn place_display(state: &WorldState, id: EntityId) -> Option<String> {
    if let Some(location) = state.physical.locations.get(&id) {
        return Some(location.name.clone());
    }
    state
        .physical
        .regions
        .get(&id)
        .map(|region| region.name.clone())
}

/// 触发者用中文说：系统 N / 实体 BASE32 / 用户。
fn actor_text(actor: EventActor) -> String {
    match actor {
        EventActor::System(system) => format!("系统 {}", system.get()),
        EventActor::Entity(id) => format!("实体 {}", id.to_base32()),
        EventActor::User => "用户".to_owned(),
    }
}

/// 一条事件 → 一行履历（内存日志与归档共用）。
fn event_row_body(
    state: &WorldState,
    tick: u64,
    sequence: u32,
    kind_code: &str,
    actor: EventActor,
    place: Option<EntityId>,
    source: &str,
) -> EntityHistoryRow {
    let kind_name = event_kind_name(kind_code).unwrap_or(kind_code);
    EntityHistoryRow {
        tick: tick.to_string(),
        sequence: Some(sequence),
        kind: kind_code.to_owned(),
        kind_name: kind_name.to_owned(),
        summary: format!("{kind_name}；触发者：{}", actor_text(actor)),
        place_id: place.map(EntityId::to_base32),
        place_name: place.and_then(|id| place_display(state, id)),
        source: source.to_owned(),
    }
}

/// 内存事件日志里的一条 → 收集项。
fn event_entry(state: &WorldState, event: &EventEnvelope, source: &str) -> Entry {
    let tick = event.tick().get();
    let sequence = event.sequence().get();
    Entry {
        tick,
        class: 0,
        sequence,
        row: event_row_body(
            state,
            tick,
            sequence,
            event.kind().as_str(),
            event.actor(),
            event.place(),
            source,
        ),
    }
}

/// 状态推导出来的一行：建筑落成。
fn state_entry(
    state: &WorldState,
    structure: &world_sim::material::Structure,
    built_at: Tick,
) -> Entry {
    let tick = built_at.get();
    let place = Some(structure.location);
    Entry {
        tick,
        class: 1,
        sequence: 0,
        row: EntityHistoryRow {
            tick: tick.to_string(),
            sequence: None,
            kind: format!("{STATE_KIND_PREFIX}structure_built"),
            kind_name: "建筑落成（状态推导）".to_owned(),
            summary: "工程落成：施工进度在这一 tick 第一次达到满值，内核记下落成时刻。".to_owned(),
            place_id: place.map(EntityId::to_base32),
            place_name: place.and_then(|id| place_display(state, id)),
            source: SOURCE_STATE.to_owned(),
        },
    }
}

/// 从新到旧扫归档，把主体是 `entity_id` 的事件收进 `entries`。
///
/// 返回值是 `(扫过的条数, 是否撞到扫描上限)`。凑够 `want` 条就停。
fn scan_archive(
    state: &WorldState,
    entity_id: EntityId,
    history: &mut (dyn EventHistory + 'static),
    entries: &mut Vec<Entry>,
    want: usize,
    correlation_id: &str,
) -> Result<(usize, bool), ApiError> {
    let mut before: Option<(u64, u32)> = None;
    let mut scanned = 0usize;
    while entries.len() < want && scanned < ARCHIVE_SCAN_LIMIT {
        let page = history.older_than(before, ARCHIVE_PAGE).map_err(|source| {
            ApiError::internal(
                format!("archive cannot page history: {source}"),
                correlation_id,
            )
        })?;
        if page.is_empty() {
            return Ok((scanned, false));
        }
        for archived in &page {
            scanned += 1;
            if archived.identity.subject == entity_id {
                entries.push(Entry {
                    tick: archived.tick,
                    class: 0,
                    sequence: archived.sequence,
                    row: event_row_body(
                        state,
                        archived.tick,
                        archived.sequence,
                        &archived.kind,
                        archived.identity.actor,
                        archived.identity.place,
                        SOURCE_ARCHIVE,
                    ),
                });
            }
            before = Some((archived.tick, archived.sequence));
            if entries.len() >= want || scanned >= ARCHIVE_SCAN_LIMIT {
                break;
            }
        }
    }
    Ok((
        scanned,
        entries.len() < want && scanned >= ARCHIVE_SCAN_LIMIT,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use serde_json::Value;
    use world_domain::{BasisPoints, KindId, Stage, SystemId, WorldId};
    use world_sim::material::{Parcel, ParcelKind, Structure};
    use world_sim::{ApplyContext, ChangeSet, EventDraft, Mutation, apply};

    /// 测试用的 correlation id：错误里带它，断言只看原因码。
    const CORRELATION: &str = "history-test";

    /// 造一个 tick 已就位、世界 id 固定的空世界。
    fn world_at(tick: u64) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_id = WorldId::from_bytes([0x11; 16]);
        state.meta.tick = Tick::new(tick);
        state
    }

    /// 用 primary_planet 造一个「状态里认、又不用搭地点」的实体，供事件主体使用。
    ///
    /// `WorldState::has_entity` 认 primary_planet，所以这个主体能被内核接受；
    /// 换成地块/建筑就永远追加不成事件（内核会拒），那正是本单要说明的事实。
    fn planet(state: &mut WorldState) -> EntityId {
        let id = EntityId::from_parts(EntityKind::Planet, 1).expect("行星 id 应当合法");
        state.physical.primary_planet = Some(id);
        id
    }

    /// 走内核唯一公开的写路径追加一条事件，返回它的序号。
    fn append_event(state: &mut WorldState, kind: &str, subject: EntityId) -> u32 {
        let mut changes = ChangeSet::new();
        changes.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                KindId::new(kind).expect("种类 id 应当合法"),
                EventActor::System(SystemId::new(3)),
                subject,
            ),
        });
        let context = ApplyContext::new(state.meta.tick, SystemId::new(3), Stage::ResolveDomains);
        apply(state, &changes, &context).expect("事件应当落地");
        state
            .narrative
            .events
            .last()
            .expect("刚追加的事件")
            .sequence()
            .get()
    }

    /// 组一个请求。
    fn request(world: &WorldState, entity: EntityId, limit: Option<u32>) -> HistoryRequest {
        HistoryRequest {
            world_id: world.meta.world_id.to_hex(),
            entity_id: entity.to_base32(),
            limit,
        }
    }

    /// 往状态里放一块空地块（没有田、没有建筑）。
    fn parcel(state: &mut WorldState) -> EntityId {
        let id = EntityId::from_parts(EntityKind::Parcel, 1).expect("地块 id 应当合法");
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("地点 id 应当合法");
        state.material.parcels.insert(
            id,
            Parcel {
                id,
                location,
                kind: ParcelKind::ARABLE,
                area_bp: BasisPoints::new(1000),
                holder: None,
                rent_bp: BasisPoints::ZERO,
                improved_bp: BasisPoints::ZERO,
                arrears_days: 0,
            },
        );
        id
    }

    /// 正常路径：查得到、tick 倒序、种类有中文名、触发者是中文。
    #[test]
    fn events_come_back_newest_first_with_chinese_kind_names() {
        let mut state = world_at(5);
        let subject = planet(&mut state);
        let early = append_event(&mut state, "being.born", subject);
        state.meta.tick = Tick::new(9);
        let late = append_event(&mut state, "calendar.day_boundary", subject);

        let dto = entity_history(&state, &request(&state, subject, None), None, CORRELATION)
            .expect("这个实体查得到");

        assert_eq!(dto.order, ORDER_NEWEST_FIRST);
        assert_eq!(dto.limit, DEFAULT_HISTORY_LIMIT);
        assert_eq!(dto.entity_kind, "planet");
        assert_eq!(dto.entity_kind_name, "行星");
        assert_eq!(dto.now_tick, "9");
        assert_eq!(dto.returned, 2);
        assert!(!dto.truncated);
        assert_eq!(dto.coverage, COVERAGE_COMPLETE);
        assert_eq!(dto.rows.len(), 2);

        assert_eq!(dto.rows[0].tick, "9");
        assert_eq!(dto.rows[0].kind, "calendar.day_boundary");
        assert_eq!(dto.rows[0].kind_name, "日期分界");
        assert_eq!(dto.rows[0].sequence, Some(late));
        assert_eq!(dto.rows[0].source, SOURCE_LIVE);
        assert!(dto.rows[0].summary.contains("触发者：系统 3"));

        assert_eq!(dto.rows[1].tick, "5");
        assert_eq!(dto.rows[1].kind_name, "人物出生");
        assert_eq!(dto.rows[1].sequence, Some(early));

        assert!(
            dto.notes.iter().any(|note| note.contains("事件按主体")),
            "返回值必须说明匹配口径：{:?}",
            dto.notes
        );
    }

    /// 找不到实体：给原因码，不是给一个空数组冒充「它没做过事」。
    #[test]
    fn an_absent_entity_is_a_reason_code_not_an_empty_history() {
        let state = world_at(5);
        let ghost = EntityId::from_parts(EntityKind::Being, 99).expect("人物 id 应当合法");

        let error = entity_history(&state, &request(&state, ghost, None), None, CORRELATION)
            .expect_err("这个世界里没有这个人");

        assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
        let details = error.details.expect("必须带原因码");
        assert_eq!(
            details["reason"],
            Value::String(REASON_UNKNOWN_ENTITY.to_owned())
        );
        assert_eq!(details["entity_kind"], Value::String("being".to_owned()));
        assert_eq!(details["entity_id"], Value::String(ghost.to_base32()));
    }

    /// 实体 id 写错：另一个原因码，也不能退化成「没这个实体」。
    #[test]
    fn a_malformed_entity_id_has_its_own_reason_code() {
        let state = world_at(5);
        let some = EntityId::from_parts(EntityKind::Planet, 1).expect("行星 id 应当合法");
        let mut bad = request(&state, some, None);
        bad.entity_id = "not-base32".to_owned();

        let error = entity_history(&state, &bad, None, CORRELATION).expect_err("id 写错了");

        assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
        assert_eq!(
            error.details.expect("必须带原因码")["reason"],
            Value::String(REASON_INVALID_ENTITY_ID.to_owned())
        );

        bad.entity_id = "  ".to_owned();
        let empty = entity_history(&state, &bad, None, CORRELATION).expect_err("空 id 也不行");
        assert_eq!(
            empty.details.expect("必须带原因码")["reason"],
            Value::String(REASON_INVALID_ENTITY_ID.to_owned())
        );
    }

    /// limit 边界：0 与超过上限都拒绝；恰好 1 条时 truncated 必须是 true。
    #[test]
    fn limit_at_the_edges_is_rejected_and_one_row_still_reports_truncation() {
        let mut state = world_at(5);
        let subject = planet(&mut state);
        append_event(&mut state, "being.born", subject);
        state.meta.tick = Tick::new(9);
        append_event(&mut state, "calendar.day_boundary", subject);

        for bad in [0u32, MAX_HISTORY_LIMIT + 1] {
            let error = entity_history(
                &state,
                &request(&state, subject, Some(bad)),
                None,
                CORRELATION,
            )
            .expect_err("越界的 limit 必须拒绝");
            assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
            assert_eq!(
                error.details.expect("必须带原因码")["reason"],
                Value::String(REASON_LIMIT_OUT_OF_RANGE.to_owned())
            );
        }

        let one = entity_history(
            &state,
            &request(&state, subject, Some(1)),
            None,
            CORRELATION,
        )
        .expect("1 条也是合法上限");
        assert_eq!(one.limit, 1);
        assert_eq!(one.returned, 1);
        assert!(one.truncated, "还有一条更早的没返回，必须说出来");
        assert_eq!(one.rows[0].tick, "9");

        let top = entity_history(
            &state,
            &request(&state, subject, Some(MAX_HISTORY_LIMIT)),
            None,
            CORRELATION,
        )
        .expect("上限本身合法");
        assert_eq!(top.limit, MAX_HISTORY_LIMIT);
        assert_eq!(top.returned, 2);
        assert!(!top.truncated);
    }

    /// 未知字段：三个 DTO 都要拒绝，字段是契约不是建议。
    #[test]
    fn every_dto_rejects_unknown_fields() {
        let mut state = world_at(5);
        let subject = planet(&mut state);
        append_event(&mut state, "being.born", subject);
        let dto = entity_history(&state, &request(&state, subject, None), None, CORRELATION)
            .expect("查得到");

        let mut raw = serde_json::to_value(&dto).expect("序列化");
        raw.as_object_mut()
            .expect("应当是对象")
            .insert("extra".to_owned(), Value::Bool(true));
        assert!(
            serde_json::from_value::<EntityHistoryDto>(raw).is_err(),
            "EntityHistoryDto 必须拒绝未知字段"
        );

        let mut row = serde_json::to_value(&dto.rows[0]).expect("序列化");
        row.as_object_mut()
            .expect("应当是对象")
            .insert("extra".to_owned(), Value::Bool(true));
        assert!(
            serde_json::from_value::<EntityHistoryRow>(row).is_err(),
            "EntityHistoryRow 必须拒绝未知字段"
        );

        let mut ask = serde_json::to_value(request(&state, subject, None)).expect("序列化");
        ask.as_object_mut()
            .expect("应当是对象")
            .insert("extra".to_owned(), Value::Bool(true));
        assert!(
            serde_json::from_value::<HistoryRequest>(ask).is_err(),
            "HistoryRequest 必须拒绝未知字段"
        );

        // 少字段同样不行。
        assert!(serde_json::from_str::<HistoryRequest>("{\"world_id\":\"00\"}").is_err());
    }

    /// 物质实体：查得到，但一行都没有；必须用中文说明哪一段没记，且 coverage 是 partial。
    #[test]
    fn a_parcel_with_no_recorded_past_says_so_in_chinese() {
        let mut state = world_at(5);
        let parcel = parcel(&mut state);

        let dto = entity_history(&state, &request(&state, parcel, None), None, CORRELATION)
            .expect("地块本身查得到");

        assert_eq!(dto.entity_kind, "parcel");
        assert_eq!(dto.entity_kind_name, "地块");
        assert_eq!(dto.returned, 0);
        assert!(dto.rows.is_empty());
        assert!(!dto.truncated);
        assert_eq!(dto.coverage, COVERAGE_PARTIAL);
        assert!(
            dto.notes
                .iter()
                .any(|note| note.contains("物质层") && note.contains("开始存在")),
            "必须说清物质层只记变化、不记创建：{:?}",
            dto.notes
        );
    }

    /// 物质实体真的能有履历了（JOB-0118）：收成一事以地块为主体进事件日志。
    #[test]
    fn a_material_event_shows_up_in_the_subject_history() {
        let mut state = world_at(5);
        let parcel = parcel(&mut state);
        append_event(&mut state, "material.field_harvested", parcel);

        let dto = entity_history(&state, &request(&state, parcel, None), None, CORRELATION)
            .expect("地块查得到");

        assert_eq!(dto.returned, 1, "收成要在履历里");
        assert_eq!(dto.rows[0].kind, "material.field_harvested");
        assert_eq!(dto.rows[0].kind_name, "田块收成");
        assert_eq!(dto.rows[0].source, SOURCE_LIVE);
        assert_eq!(dto.coverage, COVERAGE_PARTIAL, "创建那一刻仍然没记");
    }

    /// 建筑落成：状态推导行，没有序号，来源是 state，地点名取不到就给 null。
    #[test]
    fn a_finished_structure_yields_a_state_row_without_a_sequence() {
        let mut state = world_at(20);
        let structure = EntityId::from_parts(EntityKind::Structure, 1).expect("建筑 id 应当合法");
        let parcel = EntityId::from_parts(EntityKind::Parcel, 1).expect("地块 id 应当合法");
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("地点 id 应当合法");
        state.material.structures.insert(
            structure,
            Structure {
                id: structure,
                location,
                parcel,
                work: 1,
                owner: None,
                condition_bp: BasisPoints::HUNDRED_PERCENT,
                progress_bp: BasisPoints::HUNDRED_PERCENT,
                built_at: Some(Tick::new(3)),
                stores: BTreeMap::new(),
            },
        );

        let dto = entity_history(&state, &request(&state, structure, None), None, CORRELATION)
            .expect("建筑查得到");

        assert_eq!(dto.returned, 1);
        let row = &dto.rows[0];
        assert_eq!(row.tick, "3");
        assert_eq!(row.sequence, None);
        assert_eq!(row.kind, "state.structure_built");
        assert_eq!(row.kind_name, "建筑落成（状态推导）");
        assert_eq!(row.source, SOURCE_STATE);
        assert_eq!(row.place_id, Some(location.to_base32()));
        assert_eq!(row.place_name, None, "地点不在状态里就不拿 id 冒充名字");
        assert_eq!(dto.coverage, COVERAGE_PARTIAL);
    }

    /// 桩归档：按页给出事先排好的记录，并记下被问了几次。
    struct StubArchive {
        pages: Vec<Vec<world_store::archive::ArchivedEvent>>,
        calls: usize,
    }

    impl EventHistory for StubArchive {
        fn older_than(
            &mut self,
            _before: Option<(u64, u32)>,
            _limit: usize,
        ) -> Result<Vec<world_store::archive::ArchivedEvent>, world_store::archive::ArchiveError>
        {
            let page = self.pages.get(self.calls).cloned().unwrap_or_default();
            self.calls += 1;
            Ok(page)
        }
    }

    /// 造一条归档记录。
    fn archived(
        tick: u64,
        sequence: u32,
        kind: &str,
        subject: EntityId,
    ) -> world_store::archive::ArchivedEvent {
        world_store::archive::ArchivedEvent {
            sequence,
            kind: kind.to_owned(),
            payload: Vec::new(),
            tick,
            identity: world_store::archive::ArchivedIdentity {
                actor: EventActor::System(SystemId::new(4)),
                subject,
                place: None,
                // 变更史不读因果边：它按主体筛行，不追链。
                caused_by: None,
            },
        }
    }

    /// 归档分支：只留主体对得上的那一条，来源标 archive，扫到空页就停。
    #[test]
    fn archive_rows_are_kept_only_when_they_belong_to_the_entity() {
        let mut state = world_at(20);
        let subject = planet(&mut state);
        // 有归档的哨兵是「链摘要不是全零」，不是序号。
        state.narrative.archive_digest = [7u8; 32];

        let other = EntityId::from_parts(EntityKind::Being, 2).expect("人物 id 应当合法");
        let mut archive = StubArchive {
            pages: vec![vec![
                archived(4, 3, "being.born", subject),
                archived(4, 2, "law.verdict", other),
            ]],
            calls: 0,
        };

        let reader: &mut (dyn EventHistory + 'static) = &mut archive;
        let dto = entity_history(
            &state,
            &request(&state, subject, None),
            Some(reader),
            CORRELATION,
        )
        .expect("查得到");

        assert_eq!(dto.returned, 1);
        assert_eq!(dto.rows[0].source, SOURCE_ARCHIVE);
        assert_eq!(dto.rows[0].tick, "4");
        assert_eq!(dto.rows[0].sequence, Some(3));
        assert_eq!(dto.rows[0].kind_name, "人物出生");
        assert_eq!(dto.coverage, COVERAGE_COMPLETE);
        assert_eq!(archive.calls, 2, "第二页是空的，扫完就该停");
    }

    /// 有归档但这次打不开：coverage 变 partial，并用中文说明那一段读不到。
    #[test]
    fn a_missing_archive_is_reported_rather_than_silently_dropped() {
        let mut state = world_at(20);
        let subject = planet(&mut state);
        state.narrative.archive_digest = [7u8; 32];

        let dto = entity_history(&state, &request(&state, subject, None), None, CORRELATION)
            .expect("查得到");

        assert_eq!(dto.returned, 0);
        assert_eq!(dto.coverage, COVERAGE_PARTIAL);
        assert!(
            dto.notes.iter().any(|note| note.contains("打不开归档")),
            "打不开归档必须说出来：{:?}",
            dto.notes
        );
    }
}
