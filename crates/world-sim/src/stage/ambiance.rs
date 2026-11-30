//! 舞台情绪：一场战争、一次灾难或一个节庆，会让世界在几天内带着某种情绪
//! （CAP-024；源自旧的 `StageDirectorEngine` 与 `stageDirectorLogic`）。
//!
//! # 旧引擎做了什么，又有什么存活下来
//!
//! 旧引擎订阅事件总线，把战争 / 灾难 / 节庆事件折叠成一种
//! of three moods (肃杀 *stern*, 压抑 *oppressive*, 欢腾 *festive*), and pushed the result into
//! `setStageAmbiance` 供渲染使用。这一切都只关乎*显示*，因此不发出任何因果事件，
//! 情绪也从未进入世界。
//!
//! 在这里，情绪是 [`crate::state::Narrative::events`] 中的一条事实，因此可回放
//! 也可投影。三套剖面、它们的基础强度、TTL，以及“坏消息先行”的
//! 并列决胜规则，都逐字沿用旧数字：
//!
//! | 情绪 | 光照 | 强度 | TTL |
//! |------|----------|-----------|-----|
//! | stern | 猩红 | 0.9 | 6 天 |
//! | oppressive | 深蓝 | 0.8 | 5 天 |
//! | festive | 暖金 | 0.7 | 3 天 |
//!
//! 旧的 `scaleOf(weight)` 把 `0..1` 的量度映射到 `[0.6, 1]`，**同时**用于强度与
//! 时长，且下限刻意取 0.6：一场小规模遭遇战也必须被感知到
//! （`0.9 × 0.6 = 0.54` 仍能越过 `0.5` 的情绪阈值），否则该机制就
//! 对小事件视而不见。[`scale_bp_for`] 保留了这一下限。
//!
//! # 刻意舍弃的东西
//!
//! * **事实中不带光照字符串。** 颜色作为剖面常量存在于 [`AmbianceKind::lighting`]，
//!   而不在 payload 中。任何按运行生成的内容都不进入事实（见
//!   `docs/05` §9.6，D-NARR-1）。
//! * **没有订阅表。** 旧引擎遍历分组表来订阅。内核系统改为读取
//!   已提交日志，因此“哪些事件重要”就是 [`reason_for_kind`]——一个针对本世界
//!   实际发出的事件类型的纯函数。
//! * **不叠加。** 旧引擎在重复时刷新强度与到期时间，而不是
//!   相乘。现在这是结构性的：每个情绪至多保留一条归档。

use world_domain::{
    Cadence, DomainError, EventActor, EventEnvelope, KindId, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};

use super::{BP_SCALE, event_matches, half, word4};

/// 一次情绪归档的事实类型。
pub const EVENT_KIND_AMBIANCE: &str = "stage.ambiance";

/// 冻结的 payload 长度：kind(1) + weight(2) + day(4) + expire_day(4) + reason(1) = 12。
pub const AMBIANCE_LEN: usize = 1 + 2 + 4 + 4 + 1;

/// 量度标尺的下限：`0.6`，以 basis points 计。
///
/// 旧引擎选 0.6 而非 0，是为了让一场小遭遇战仍能给舞台染上颜色。
pub const AMBIANCE_MIN_SCALE_BP: i32 = 6_000;

/// 一个世界事件使舞台进入的情绪。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AmbianceKind {
    /// 肃杀 — a war, a siege, an open revolt. Crimson, strongest, longest.
    Stern = 0,
    /// 压抑 — a disaster, a plague, a famine. Dark blue, long but weaker than steel.
    Oppressive = 1,
    /// 欢腾 — a festival, a champion, a founding. Warm gold, brief.
    Festive = 2,
}

impl AmbianceKind {
    /// 全部类型，按 wire code 顺序。
    pub const ALL: [Self; 3] = [Self::Stern, Self::Oppressive, Self::Festive];

    /// 稳定的 wire code。已有编号永不重新分配。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Stern => 0,
            Self::Oppressive => 1,
            Self::Festive => 2,
        }
    }

    /// [`Self::code`] 的逆运算。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Stern),
            1 => Some(Self::Oppressive),
            2 => Some(Self::Festive),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stern => "stern",
            Self::Oppressive => "oppressive",
            Self::Festive => "festive",
        }
    }

    /// 基础强度，以 basis points 计（`0.9` / `0.8` / `0.7`）。
    #[must_use]
    pub const fn base_intensity_bp(self) -> i32 {
        match self {
            Self::Stern => 9_000,
            Self::Oppressive => 8_000,
            Self::Festive => 7_000,
        }
    }

    /// 基础时长，以世界天数计（`6` / `5` / `3`）。
    #[must_use]
    pub const fn base_ttl_days(self) -> u32 {
        match self {
            Self::Stern => 6,
            Self::Oppressive => 5,
            Self::Festive => 3,
        }
    }

    /// 渲染器应使用的颜色。它是剖面的常量，绝不来自世界。
    #[must_use]
    pub const fn lighting(self) -> &'static str {
        match self {
            Self::Stern => "crimson",
            Self::Oppressive => "dark_blue",
            Self::Festive => "warm_gold",
        }
    }
}

/// 舞台为何改变情绪。封闭集合，因此事实无法凭空造出理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AmbianceReason {
    /// 宣战或交战。
    War = 0,
    /// 一场起义或地盘之争。
    Unrest = 1,
    /// 灾难降临。
    Disaster = 2,
    /// 瘟疫爆发。
    Plague = 3,
    /// 饥荒，或它的预警。
    Famine = 4,
    /// 举行了节庆。
    Festival = 5,
    /// 一位冠军被加冕。
    Champion = 6,
    /// 一个王朝掌权。
    Coronation = 7,
}

impl AmbianceReason {
    /// 全部理由，按 wire code 顺序。
    pub const ALL: [Self; 8] = [
        Self::War,
        Self::Unrest,
        Self::Disaster,
        Self::Plague,
        Self::Famine,
        Self::Festival,
        Self::Champion,
        Self::Coronation,
    ];

    /// 稳定的 wire code。已有编号永不重新分配。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::War => 0,
            Self::Unrest => 1,
            Self::Disaster => 2,
            Self::Plague => 3,
            Self::Famine => 4,
            Self::Festival => 5,
            Self::Champion => 6,
            Self::Coronation => 7,
        }
    }

    /// [`Self::code`] 的逆运算。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::War),
            1 => Some(Self::Unrest),
            2 => Some(Self::Disaster),
            3 => Some(Self::Plague),
            4 => Some(Self::Famine),
            5 => Some(Self::Festival),
            6 => Some(Self::Champion),
            7 => Some(Self::Coronation),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::War => "war",
            Self::Unrest => "unrest",
            Self::Disaster => "disaster",
            Self::Plague => "plague",
            Self::Famine => "famine",
            Self::Festival => "festival",
            Self::Champion => "champion",
            Self::Coronation => "coronation",
        }
    }

    /// 该理由通常使舞台进入的情绪。
    #[must_use]
    pub const fn mood(self) -> AmbianceKind {
        match self {
            Self::War | Self::Unrest => AmbianceKind::Stern,
            Self::Disaster | Self::Plague | Self::Famine => AmbianceKind::Oppressive,
            Self::Festival | Self::Champion | Self::Coronation => AmbianceKind::Festive,
        }
    }
}

/// 某个已提交事实类型所暗示的理由（若有）。
///
/// 它取代了旧的 `STAGE_AMBIANCE_EVENT_GROUPS`：把**本**内核
/// 发出的事件类型映射到旧理由，而不是列出订阅。旧表列出了
/// 本项目从未拥有的事件类型（`faction.war`、`war.battle`、`disaster.struck`、
/// `plague.outbreak`、`world.festival`、……）；其中的每一个在此都有真实对应物。
#[must_use]
pub fn reason_for_kind(kind: &str) -> Option<AmbianceReason> {
    match kind {
        "military.war" | "military.battle" => Some(AmbianceReason::War),
        "underworld.revolt" | "underworld.gang_hit" => Some(AmbianceReason::Unrest),
        "nature.disaster.start" | "nature.weather.extreme" => Some(AmbianceReason::Disaster),
        "nature.plague.start" => Some(AmbianceReason::Plague),
        "law.ration" => Some(AmbianceReason::Famine),
        "culture.festival" | "customs.rite" => Some(AmbianceReason::Festival),
        "sports.champion_crowned" => Some(AmbianceReason::Champion),
        "politics.dynasty_ascended" => Some(AmbianceReason::Coronation),
        _ => None,
    }
}

/// 某个已提交事实类型所暗示的情绪，并遵循旧的天降异象重新分类。
///
/// 流星或火山是天降的征兆——敬畏与恐惧——给舞台染上 *stern*；
/// 地震或洪水是时节的疲惫，染上 *oppressive*。旧引擎靠嗅探
/// `disasterType` 字符串做到这点；这里 `nature.disaster.start` 是
/// 征兆通道，`nature.weather.extreme` 是季节通道，于是区分本身就基于
/// 事件类型。
#[must_use]
pub fn ambiance_kind_for_event(kind: &str) -> Option<AmbianceKind> {
    let reason = reason_for_kind(kind)?;
    if reason == AmbianceReason::Disaster && kind == "nature.disaster.start" {
        return Some(AmbianceKind::Stern);
    }
    Some(reason.mood())
}

/// 把 `0..=BP_SCALE` 的权重映射为 basis points 量度的标尺，下限为
/// [`AMBIANCE_MIN_SCALE_BP`].
#[must_use]
pub fn scale_bp_for(weight_bp: u16) -> i32 {
    let weight = i32::from(weight_bp).clamp(0, BP_SCALE);
    AMBIANCE_MIN_SCALE_BP + (BP_SCALE - AMBIANCE_MIN_SCALE_BP) * weight / BP_SCALE
}

/// 某种情绪在给定量度下呈现的强度，以 basis points 计。
#[must_use]
pub fn intensity_bp_for(kind: AmbianceKind, weight_bp: u16) -> i32 {
    kind.base_intensity_bp() * scale_bp_for(weight_bp) / BP_SCALE
}

/// 某种情绪在给定量度下持续多少天。
///
/// 永不为零，也永不超过剖面的基础值：一个在归档当天就到期的情绪
/// 将无法被证伪，而一个超出其剖面的情绪也不是该剖面。
#[must_use]
pub fn ttl_days_for(kind: AmbianceKind, weight_bp: u16) -> u32 {
    let base = kind.base_ttl_days();
    if base <= 1 {
        return base;
    }
    let span = i32::try_from(base - 1).unwrap_or(0);
    let extra = span * scale_bp_for(weight_bp) / BP_SCALE;
    1 + u32::try_from(extra).unwrap_or(0)
}

/// 一次情绪归档：舞台在 `day` 处于 `kind`，因为 `reason`，直到 `expire_day`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmbianceFact {
    /// 哪种情绪。
    pub kind: AmbianceKind,
    /// 归档时的量度，`0..=BP_SCALE`。
    pub weight_bp: u16,
    /// 它开始适用的第一天。
    pub day: u32,
    /// 它不再适用的第一天（不含该日）。
    pub expire_day: u32,
    /// 是什么让舞台进入这种情绪。
    pub reason: AmbianceReason,
}

impl AmbianceFact {
    /// 创建一条事实，依据剖面与量度推导到期时间。
    #[must_use]
    pub fn new(kind: AmbianceKind, weight_bp: u16, day: u32, reason: AmbianceReason) -> Self {
        let weight = weight_bp.min(u16::try_from(BP_SCALE).unwrap_or(u16::MAX));
        Self {
            kind,
            weight_bp: weight,
            day,
            expire_day: day.saturating_add(ttl_days_for(kind, weight)),
            reason,
        }
    }

    /// 该情绪在 `day` 是否仍然适用。
    #[must_use]
    pub const fn covers(&self, day: u32) -> bool {
        self.day <= day && day < self.expire_day
    }

    /// 本次归档呈现的强度，以 basis points 计。
    #[must_use]
    pub fn intensity_bp(&self) -> i32 {
        intensity_bp_for(self.kind, self.weight_bp)
    }

    /// 冻结的 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(AMBIANCE_LEN);
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.weight_bp.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.expire_day.to_le_bytes());
        payload.push(self.reason.code());
        payload
    }

    /// 从已提交事件解码事实；事件不是该类事实时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_AMBIANCE, AMBIANCE_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let kind = AmbianceKind::from_code(payload[0])?;
        let weight_bp = u16::from_le_bytes(half(payload, 1));
        if i32::from(weight_bp) > BP_SCALE {
            return None;
        }
        let day = u32::from_le_bytes(word4(payload, 3));
        let expire_day = u32::from_le_bytes(word4(payload, 7));
        if expire_day <= day {
            return None;
        }
        let reason = AmbianceReason::from_code(payload[11])?;
        Some(Self {
            kind,
            weight_bp,
            day,
            expire_day,
            reason,
        })
    }
}

/// 氛围事实的类型限定。
///
/// # Errors
///
/// 当 [`EVENT_KIND_AMBIANCE`] 不是有效的类型字面量时返回 [`DomainError`]。
pub fn ambiance_kind() -> Result<KindId, DomainError> {
    KindId::new(EVENT_KIND_AMBIANCE)
}

/// 折叠后的情绪历史：每个情绪至多一条归档，保留最新的一条。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AmbianceLedger {
    facts: Vec<AmbianceFact>,
}

impl AmbianceLedger {
    /// 账本持有的全部归档，按情绪编码顺序排列。
    #[must_use]
    pub fn facts(&self) -> &[AmbianceFact] {
        &self.facts
    }

    /// 账本持有多少条归档。
    #[must_use]
    pub fn len(&self) -> usize {
        self.facts.len()
    }

    /// 账本是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    /// `day` 当天呈现的情绪，规则为“强度最高者优先，坏消息在前”。
    ///
    /// 决胜依据是 [`AmbianceKind::code`] 的升序，这恰好就是旧的
    /// `AMBIANCE_KIND_ORDER = ["肃杀", "压抑", "欢腾"]`: when two moods are equally strong the
    /// 更坏者胜，因此处于战争的世界绝不会显得喜庆。
    #[must_use]
    pub fn active(&self, day: u32) -> Option<&AmbianceFact> {
        self.facts
            .iter()
            .filter(|fact| fact.covers(day))
            .max_by(|left, right| {
                left.intensity_bp()
                    .cmp(&right.intensity_bp())
                    .then_with(|| right.kind.code().cmp(&left.kind.code()))
                    .then_with(|| right.day.cmp(&left.day))
            })
    }

    /// 归档一种情绪。再次归档同一类型会**替换**较早的那条，而非
    /// stacking: the old note "同气氛重复触发只刷新强度与到期日，不叠加成倍率" is now
    /// 结构性使然，因为这个 fold 对每种情绪只保留一条归档。
    pub fn file(&mut self, fact: AmbianceFact) {
        if let Some(slot) = self
            .facts
            .iter_mut()
            .find(|existing| existing.kind == fact.kind)
        {
            *slot = fact;
            return;
        }
        self.facts.push(fact);
        self.facts.sort_by_key(|fact| fact.kind.code());
    }

    /// `kind` 最新的一条归档（若有）。
    #[must_use]
    pub fn filing(&self, kind: AmbianceKind) -> Option<&AmbianceFact> {
        self.facts.iter().find(|fact| fact.kind == kind)
    }

    /// `day` 当天是否已存在 `kind` 的归档。
    #[must_use]
    pub fn filed_on(&self, kind: AmbianceKind, day: u32) -> bool {
        self.facts
            .iter()
            .any(|fact| fact.kind == kind && fact.day == day)
    }

    /// 在 `now` 时折叠 [`crate::state::Narrative::events`]。
    #[must_use]
    pub fn fold(state: &WorldState, now: Tick) -> Self {
        let day = crate::culture::day_of(state, now);
        let floor = day.saturating_sub(super::AMBIANCE_WINDOW_DAYS);
        let mut ledger = Self::default();
        for event in state.narrative.folded_events() {
            let Some(fact) = AmbianceFact::from_event(event) else {
                continue;
            };
            if fact.day < floor {
                continue;
            }
            ledger.file(fact);
        }
        ledger
    }
}

/// 舞台系统：每个本地日归档一条情绪事实（CAP-024）。
pub const SYSTEM_ID: SystemId = SystemId::new(35);

/// 节奏：旧引擎在事件到达时即时反应，因此本系统每个 tick 都运行，
/// 只在日界线处*写入*。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 舞台系统声明它读取和写入什么。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 把已提交事件转成舞台情绪的系统。
#[derive(Debug, Default)]
pub struct StageSystem;

impl StageSystem {
    /// 创建该系统。
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl System for StageSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let days_per_year = crate::culture::days_per_year(cx.state);
        if days_per_year == 0 {
            return Ok(());
        }
        // 情绪每个本地日归档一次。日界线是窗口到期时间可能
        // 变化的唯一时刻，因此每个 tick 都检查会把同一事实重复归档 24 次，
        // 徒然撑大日志而不带来新信息。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }
        let Some(subject) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        let day = crate::culture::day_of(cx.state, now);
        let kind = match ambiance_kind() {
            Ok(kind) => kind,
            Err(source) => {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                });
            }
        };
        let ledger = AmbianceLedger::fold(cx.state, now);
        // **前一个**本地日中最强的事件决定今天的情绪。是昨天，
        // 而非今天：跨越边界时当天的事件仍在陆续到达，若在当日最后一战
        // 落地前就归档情绪，那只是一种猜测。
        let previous = day.saturating_sub(1);
        let ticks_per_day = crate::culture::ticks_per_day(cx.state).max(1);
        let floor = now.get().saturating_sub(ticks_per_day);
        let mut best: Option<AmbianceFact> = None;
        for event in cx.state.narrative.folded_events() {
            if event.tick().get() < floor || event.tick() >= now {
                continue;
            }
            let Some(reason) = reason_for_kind(event.kind().as_str()) else {
                continue;
            };
            let Some(mood) = ambiance_kind_for_event(event.kind().as_str()) else {
                continue;
            };
            // 当事件自带量度时，就采用它。本模块读不懂的 payload
            // 不算失败：该情绪仍值得按满量度归档，而一个猜出来的数字
            // 只会比默认值更糟。
            let weight_bp = weight_of(event).unwrap_or(u16::try_from(BP_SCALE).unwrap_or(0));
            let fact = AmbianceFact::new(mood, weight_bp, previous, reason);
            let replace = match &best {
                None => true,
                Some(current) => {
                    fact.intensity_bp() > current.intensity_bp()
                        || (fact.intensity_bp() == current.intensity_bp()
                            && fact.kind.code() < current.kind.code())
                }
            };
            if replace {
                best = Some(fact);
            }
        }
        let Some(fact) = best else {
            return Ok(());
        };
        // 本日对本情绪已归档过，就不再归档第二次。
        if ledger.filed_on(fact.kind, fact.day) {
            return Ok(());
        }
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                .with_payload(Payload::new(fact.to_payload())),
        });
        Ok(())
    }
}

/// 事件自述的量度，以 basis points 计（若它自述的话）。
///
/// 读取两种形态，两者都诚实：伤亡计数（`military.battle`，其
/// payload 末字节为 `casualties`）与严重程度字节（`nature.disaster.start`、
/// `nature.plague.start`）。其余一律回落到默认量度。
#[must_use]
fn weight_of(event: &EventEnvelope) -> Option<u16> {
    let payload = event.payload().as_bytes();
    match event.kind().as_str() {
        "military.battle" => {
            if payload.len() < crate::military::BATTLE_LEN {
                return None;
            }
            Some(scale_hint(
                u32::from(payload[crate::military::BATTLE_LEN - 1]),
                8,
            ))
        }
        "nature.disaster.start" | "nature.plague.start" => Some(scale_hint(
            u32::from(payload.last().copied().unwrap_or(0)),
            5,
        )),
        _ => None,
    }
}

/// 把一个小计数映射到 `0..=BP_SCALE` 的量度标尺。
fn scale_hint(value: u32, full_at: u32) -> u16 {
    let bound = full_at.max(1);
    let clamped = value.min(bound);
    let scale = u32::try_from(BP_SCALE).unwrap_or(10_000);
    u16::try_from(clamped.saturating_mul(scale) / bound).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EntityId, EventEnvelope, EventId, EventSequence, WorldId};

    fn envelope(kind: &str, tick: u64, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(tick),
            EventSequence::new(1),
            KindId::new(kind).expect("valid kind"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Region, counter).expect("valid region id")
    }

    #[test]
    fn the_three_profiles_are_the_old_numbers() {
        assert_eq!(AmbianceKind::Stern.base_intensity_bp(), 9_000);
        assert_eq!(AmbianceKind::Stern.base_ttl_days(), 6);
        assert_eq!(AmbianceKind::Oppressive.base_intensity_bp(), 8_000);
        assert_eq!(AmbianceKind::Oppressive.base_ttl_days(), 5);
        assert_eq!(AmbianceKind::Festive.base_intensity_bp(), 7_000);
        assert_eq!(AmbianceKind::Festive.base_ttl_days(), 3);
        assert_eq!(AmbianceKind::Stern.lighting(), "crimson");
        assert_eq!(AmbianceKind::Oppressive.lighting(), "dark_blue");
        assert_eq!(AmbianceKind::Festive.lighting(), "warm_gold");
    }

    #[test]
    fn the_codes_round_trip_and_the_sets_are_exhaustive() {
        for kind in AmbianceKind::ALL {
            assert_eq!(AmbianceKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        for reason in AmbianceReason::ALL {
            assert_eq!(AmbianceReason::from_code(reason.code()), Some(reason));
            assert!(!reason.as_str().is_empty());
        }
        assert_eq!(AmbianceKind::from_code(3), None);
        assert_eq!(AmbianceReason::from_code(8), None);
    }

    #[test]
    fn the_scale_never_falls_below_its_floor_and_never_exceeds_one() {
        assert_eq!(scale_bp_for(0), AMBIANCE_MIN_SCALE_BP);
        assert_eq!(scale_bp_for(u16::try_from(BP_SCALE).unwrap_or(0)), BP_SCALE);
        assert_eq!(scale_bp_for(u16::MAX), BP_SCALE);
        // The old note: stern at zero magnitude is 0.9 x 0.6 = 0.54, still above the 0.5
        // 即决定某种情绪是否可见的阈值。
        assert_eq!(
            intensity_bp_for(AmbianceKind::Stern, 0),
            9_000 * AMBIANCE_MIN_SCALE_BP / BP_SCALE
        );
        assert!(intensity_bp_for(AmbianceKind::Stern, 0) > 5_000);
    }

    #[test]
    fn a_mood_never_expires_on_the_day_it_is_filed() {
        for kind in AmbianceKind::ALL {
            let fact = AmbianceFact::new(kind, 0, 0, AmbianceReason::War);
            assert!(fact.expire_day > fact.day);
            assert!(fact.covers(0));
            assert!(!fact.covers(fact.expire_day));
            let full = AmbianceFact::new(
                kind,
                u16::try_from(BP_SCALE).unwrap_or(0),
                0,
                AmbianceReason::War,
            );
            assert_eq!(
                full.expire_day - full.day,
                kind.base_ttl_days(),
                "a full-magnitude filing must last exactly its profile's TTL"
            );
        }
    }

    #[test]
    fn a_fact_round_trips_through_its_payload_and_refuses_bad_bytes() {
        let fact = AmbianceFact::new(AmbianceKind::Festive, 2_500, 40, AmbianceReason::Festival);
        let event = envelope(EVENT_KIND_AMBIANCE, 0, region(1), fact.to_payload());
        assert_eq!(AmbianceFact::from_event(&event), Some(fact));
        assert_eq!(
            fact.to_payload().len(),
            AMBIANCE_LEN,
            "the payload length is frozen"
        );

        // 类型错误、长度错误、未知编码以及不会推进的到期时间，一律拒绝。
        let wrong_kind = envelope("stage.other", 0, region(1), fact.to_payload());
        assert_eq!(AmbianceFact::from_event(&wrong_kind), None);
        let short = envelope(EVENT_KIND_AMBIANCE, 0, region(1), vec![0; AMBIANCE_LEN - 1]);
        assert_eq!(AmbianceFact::from_event(&short), None);

        let mut bytes = fact.to_payload();
        bytes[0] = 9;
        assert_eq!(
            AmbianceFact::from_event(&envelope(EVENT_KIND_AMBIANCE, 0, region(1), bytes)),
            None
        );

        let mut bad_expiry = fact.to_payload();
        bad_expiry[7..11].copy_from_slice(&fact.day.to_le_bytes());
        assert_eq!(
            AmbianceFact::from_event(&envelope(EVENT_KIND_AMBIANCE, 0, region(1), bad_expiry)),
            None
        );
    }

    #[test]
    fn the_tie_break_prefers_the_bad_news() {
        let day = 365;
        // *不同*剖面的两条事实只有在较弱情绪以更高
        // 量度归档时才相等，因此这种并列是构造出来的而非断言的：stern 在 0 处
        // 9_000 x 0.6 = 5_400, and oppressive reaches the same 5_400 at weight 1_875 because
        // 8_000 x 0.675 = 5_400. If either profile number moves, this test stops tying and
        // 会明确说明，而不是悄悄通过。
        let stern = AmbianceFact::new(AmbianceKind::Stern, 0, day, AmbianceReason::War);
        let oppressive =
            AmbianceFact::new(AmbianceKind::Oppressive, 1_875, day, AmbianceReason::Famine);
        assert_eq!(stern.intensity_bp(), 5_400);
        assert_eq!(oppressive.intensity_bp(), 5_400);
        assert_eq!(stern.intensity_bp(), oppressive.intensity_bp());

        let mut ledger = AmbianceLedger::default();
        ledger.file(oppressive);
        ledger.file(stern);
        // 并列时编码较小者获胜，也就是旧的 `AMBIANCE_KIND_ORDER`：stern（0）
        // 胜过 oppressive（1），无论谁最后归档。
        assert_eq!(
            ledger.active(day).map(|fact| fact.kind),
            Some(AmbianceKind::Stern)
        );
        let mut only_oppressive = AmbianceLedger::default();
        only_oppressive.file(oppressive);
        assert_eq!(
            only_oppressive.active(day).map(|fact| fact.kind),
            Some(AmbianceKind::Oppressive)
        );
        // 更强的情绪仍按强度取胜，而非按编码顺序。
        let mut mixed = AmbianceLedger::default();
        mixed.file(AmbianceFact::new(
            AmbianceKind::Festive,
            u16::try_from(BP_SCALE).unwrap_or(0),
            day,
            AmbianceReason::Festival,
        ));
        mixed.file(stern);
        assert_eq!(
            mixed.active(day).map(|fact| fact.kind),
            Some(AmbianceKind::Festive),
            "7_000 x 1.0 beats 9_000 x 0.6"
        );
    }

    #[test]
    fn a_mood_does_not_stack_when_it_fires_again() {
        let mut ledger = AmbianceLedger::default();
        let first = AmbianceFact::new(AmbianceKind::Stern, 1_000, 10, AmbianceReason::War);
        ledger.file(first);
        let second = AmbianceFact::new(AmbianceKind::Stern, 9_000, 20, AmbianceReason::War);
        ledger.file(second);
        assert_eq!(ledger.len(), 1, "one filing per mood, never a stack");
        assert_eq!(ledger.filing(AmbianceKind::Stern), Some(&second));
        // 9_000 是*量度*，不是强度：强度是该剖面的 0.9
        // scaled by `scale_bp_for(9_000)` = 9_600, so 8_640. The point of the assertion is
        // 从而它等于一条归档，而不是两条之和。
        assert_eq!(second.intensity_bp(), 8_640);
        assert_eq!(
            ledger.active(20).map(|fact| fact.intensity_bp()),
            Some(second.intensity_bp()),
            "a re-filing refreshes, it does not add"
        );
        assert!(
            ledger.active(20).map(|fact| fact.intensity_bp())
                < Some(first.intensity_bp() + second.intensity_bp())
        );
    }

    #[test]
    fn the_expiry_is_observed_so_the_stage_returns_to_its_base() {
        let fact = AmbianceFact::new(AmbianceKind::Festive, 0, 3, AmbianceReason::Festival);
        let mut ledger = AmbianceLedger::default();
        ledger.file(fact);
        assert!(ledger.active(3).is_some());
        assert!(ledger.active(fact.expire_day).is_none(), "a mood must退场");
    }

    #[test]
    fn the_kind_table_is_the_only_thing_that_decides_what_colours_the_stage() {
        assert_eq!(reason_for_kind("military.war"), Some(AmbianceReason::War));
        assert_eq!(
            reason_for_kind("military.battle"),
            Some(AmbianceReason::War)
        );
        assert_eq!(reason_for_kind("military.peace"), None);
        assert_eq!(
            ambiance_kind_for_event("nature.disaster.start"),
            Some(AmbianceKind::Stern),
            "heavenfall is an omen, not the weariness of a season"
        );
        assert_eq!(
            ambiance_kind_for_event("nature.weather.extreme"),
            Some(AmbianceKind::Oppressive)
        );
        assert_eq!(
            ambiance_kind_for_event("politics.dynasty_ascended"),
            Some(AmbianceKind::Festive)
        );
        assert_eq!(ambiance_kind_for_event("being.born"), None);
    }

    #[test]
    fn the_system_declares_the_one_lens_it_writes() {
        let writes = META.writes;
        assert_eq!(writes, &[StateLens::Narrative]);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.id.get(), 35);
    }

    fn run_once(state: &mut WorldState, system: &StageSystem) -> ChangeSet {
        let tick = state.meta.tick;
        let out = {
            let cx = SystemContext {
                state,
                tick,
                rng: crate::system::RngScope::new(state.meta.world_seed, META.id, tick),
                events: &[],
            };
            let mut changes = ChangeSet::default();
            system.run(&cx, &mut changes).expect("run");
            changes
        };
        crate::applier::apply(
            state,
            &out,
            &crate::applier::ApplyContext::new(tick, META.id, Stage::ResolveDomains),
        )
        .expect("apply");
        state.meta.tick = tick.next();
        out
    }

    fn stage_world() -> WorldState {
        let mut state = WorldState::default();
        let id = region(1);
        state.physical.regions.insert(
            id,
            crate::state::Region {
                id,
                name: "home".to_string(),
                climate_code: 3,
                food_capacity: world_domain::Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        state
    }

    #[test]
    fn a_world_without_regions_files_no_mood() {
        let mut state = WorldState::default();
        let system = StageSystem::new();
        let out = run_once(&mut state, &system);
        assert!(out.is_empty(), "a regionless world is inert, not broken");
    }

    #[test]
    fn a_regioned_but_quiet_world_files_no_mood() {
        let mut state = stage_world();
        let system = StageSystem::new();
        let out = run_once(&mut state, &system);
        assert!(out.is_empty(), "a quiet world has nothing to colour");
    }

    #[test]
    fn a_war_yesterday_colours_the_stage_today_once_and_only_once() {
        let mut state = stage_world();
        // 在第一个日界线之前的那一天放入一条战争事实。
        let day = crate::culture::ticks_per_day(&state).max(1);
        let battle = envelope(
            "military.war",
            0,
            region(1),
            vec![0; crate::military::WAR_LEN],
        );
        let _ = battle;
        // 一份宣战记录就足够：`military.war` 无需战役 payload 即可给舞台染色。
        state.narrative.events.push(envelope(
            "military.war",
            0,
            region(1),
            vec![0; crate::military::WAR_LEN],
        ));
        state.narrative.next_sequence = world_domain::EventSequence::new(2);
        let system = StageSystem::new();
        // 运行到第一个日界线（tick `day`），此时前一个本地日为 0。
        let mut filed = 0;
        for _ in 0..=day {
            let out = run_once(&mut state, &system);
            filed += out
                .iter()
                .filter(|mutation| {
                    matches!(mutation, Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_KIND_AMBIANCE)
                })
                .count();
        }
        assert_eq!(filed, 1, "one filing a day, not one a tick");
        let ledger = AmbianceLedger::fold(&state, state.meta.tick);
        assert_eq!(ledger.len(), 1, "the fold sees exactly the one fact");
        assert_eq!(
            ledger.facts()[0].kind,
            AmbianceKind::Stern,
            "a war colours the stage stern"
        );
    }
}
