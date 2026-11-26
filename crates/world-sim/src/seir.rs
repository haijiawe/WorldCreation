//! SEIR 传染病事实层：暴露、发病、恢复、死亡，以及每天一条分舱汇总（R7a）。
//!
//! # 这一层是什么，以及为什么它不碰状态
//!
//! 本模块是本 crate 的**事实层**，对应的系统是
//! [`crate::systems::seir_system`]。它不给 [`crate::state::WorldState`] 增加任何字段：
//! [`crate::state::Being`] 只有 `hunger` / `energy` / `alive` 三项，再加一个 `health` 或
//! `infection_state` 会改变每一份快照的 postcard 布局，逼迫内核向量、黄金世界与人口基线
//! 全部重新生成，并按 `docs/05-domain-runtime-contracts.md` 的快照条款让旧存档一律被拒。
//! 这与 [`crate::life`] 当初的取舍是同一条：日志**就是**记录。
//!
//! 因此四类转移全部是事件：
//!
//! * `seir.exposed` —— 一个易感者进入潜伏（E）。
//! * `seir.infectious` —— 潜伏期满，进入传染期（I）。
//! * `seir.recovered` —— 传染期满且活下来，进入康复（R）。
//! * `seir.died` —— 传染期满且病死（D）。
//!
//! # 为什么不写 `Being::alive`
//!
//! `jobs/r7a-seir-habitat/design.md` §1.1 记着一个事实：本仓的「死亡」语义已经至少有四个
//! 写者（饥饿 [`crate::systems::needs_system`]、寿终 [`crate::systems::aging_system`]、
//! 战死 [`crate::systems::war_system`]、探险 [`crate::systems::exploration_system`]），
//! 而 [`crate::systems`] 与 [`crate::state`] 的文档还停在「只有一个写者」。
//! SEIR 再插一个进去，只会让 `being.died` 这条事实的语义更乱。**所以感染致死只写一条
//! `seir.died` 事实，不翻 `alive` 标志**。代价写在明处：[`crate::systems::chronicle_system`]
//! 的 `deaths` 计数只从 `being.died` 取，因此它**不含**感染死亡；要改这件事是后续批次的
//! 裁决，不是本模块能自己决定的。
//!
//! # 为什么还要 `seir.census`（A′）
//!
//! 纯 facts-only 折叠有一个致命缺陷。日志分两段：实时段受
//! [`crate::retention::DURABLE_KEEP`] 限制，超出的持久事件被搬进归档文件，而
//! [`crate::state::Narrative::events`] 里再也看不到它们 —— 本 crate 与 `app-api` 都**不读
//! 归档**。一次跨百日的流行会写出几千条转移事件，越过 2000 之后折叠会把早期病例忘掉，
//! 「凭空痊愈」然后二次感染。这不是精度问题，是语义错误。
//!
//! A′ 的办法是每天写一条 `seir.census`：把「折叠需要全部历史」降成「折叠只需要最近一天」。
//! [`fold`] 因此先找**最近一条** census，再从它之后重放转移事件。census 登记为
//! [`crate::retention::Retention::Derived`]（一天一条，对
//! [`crate::retention::DERIVED_KEEP`] 完全无压力），四类转移事件保持 `Durable`。
//!
//! # 窗口下界（唯一还需要窗口的地方）
//!
//! census 保住了**计数**，但保不住**身份**：要知道下一个该恢复的是谁，仍得在实时段里找到
//! 那条 `seir.infectious`。因此本模块依赖一条可核算的窗口下界：
//!
//! ```text
//! 一个病例的最长病程 = INCUBATION_DAYS_MAX + INFECTIOUS_DAYS_MAX = 4 + 7 = 11 天
//! 每天最多写出的 seir.* 事件 = 4 类 × MAX_TRANSITIONS_PER_TICK + 1 条 census = 9 条
//! 一个完整病程最多占用 = 11 × 9 = 99 条持久事件，远小于 DURABLE_KEEP = 2000
//! ```
//!
//! [`the_live_window_holds_a_whole_case`] 把这条下界钉住。**一旦有人把每日上限或病程上限
//! 调大到让这个乘积逼近 2000，A′ 就不再成立** —— 那个测试会先红。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 [`std::collections::HashMap`]。事件按序号升序折叠，being 按
//! [`std::collections::BTreeMap`] 序访问，每次随机都来自
//! [`crate::system::RngScope`] 按 `(world seed, system id, being, purpose, tick)` 派生的流。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{EntityId, EventEnvelope};

/// 事实种类：一个易感者进入潜伏。payload 见 [`Transition`]。
pub const EVENT_KIND_EXPOSED: &str = "seir.exposed";
/// 事实种类：潜伏期满，进入传染期。payload 见 [`Transition`]。
pub const EVENT_KIND_INFECTIOUS: &str = "seir.infectious";
/// 事实种类：传染期满且康复。payload 见 [`Transition`]。
pub const EVENT_KIND_RECOVERED: &str = "seir.recovered";
/// 事实种类：传染期满且病死。payload 见 [`Transition`]。
pub const EVENT_KIND_DIED: &str = "seir.died";
/// 事实种类：每日分舱汇总。payload 见 [`Census`]。
pub const EVENT_KIND_CENSUS: &str = "seir.census";

/// 一次转移在 payload 里的字节数：`from(16) ‖ to(16) ‖ 事件码(1) ‖ day(4)`。
pub const TRANSITION_LEN: usize = 16 + 16 + 1 + 4;
/// 一条 census 在 payload 里的字节数：`day(4) ‖ s(4) ‖ e(4) ‖ i(4) ‖ r(4) ‖ d(4)`。
pub const CENSUS_LEN: usize = 4 + 4 * 5;

/// 每 tick 最多写出的**单类**转移事件数。
///
/// 这是照 [`crate::life`] 的 [`crate::life::MAX_EDUCATION_PER_TICK`] 一类的纪律定的：
/// 每个循环都必须有上限，否则一个拥挤的世界会让日志量随时间线性爆掉
/// （[`crate::systems::life_cycle_system`] 的文件头把这条写成「每个循环都有上限，
/// 所以拥挤的世界和空世界代价一样」）。
///
/// 二不是量级上的选择而是形状上的：它让**每 tick 的写入成本与人口无关**，与世界里有 5 个
/// 还是 1000 个 being 无关。真正的传播速度由 `day_start` 上的概率决定，不由这个上限决定。
pub const MAX_TRANSITIONS_PER_TICK: usize = 2;
/// 每 tick 最多写出的 census 条数：一天一条，绝不更多。
pub const MAX_CENSUS_PER_TICK: usize = 1;

/// 潜伏期最短天数。WHO 季节性流感 fact sheet 原文：「the incubation period, is about 2 days,
/// but ranges from 1-4 days」。
pub const INCUBATION_DAYS_MIN: u32 = 1;
/// 潜伏期最长天数。同上。
pub const INCUBATION_DAYS_MAX: u32 = 4;
/// 传染期最短天数。**设计默认**：快速综述（PMC11883656）说季节性流感 ≥70% 在第 7 天、
/// ≥90% 在第 9 天停止排毒；「排毒」是「传染」的代理，不是直接测量，因此取 3-7 天这一区间。
pub const INFECTIOUS_DAYS_MIN: u32 = 3;
/// 传染期最长天数。同上。
pub const INFECTIOUS_DAYS_MAX: u32 = 7;

/// 一个已感染者每天把病传给同处一位易感者的概率，基点。
///
/// 这个数**不是**从文献里抄的：文献给的是 `R0`，而 `R0` 是「一个病例在其整个传染期内
/// 产生的继发病例数」。本仓的接触结构由 [`crate::systems::contact_system`] 与地点的人口
/// 密度决定，所以正确的做法是由 `R0` 反解每日概率：
///
/// ```text
/// R0 = 每日传播概率 x 平均传染期
/// 1.3 = p x 5 天   ->   p = 0.26
/// ```
///
/// 其中 `R0 = 1.3` 是 Chowell/Miller/Viboud 2008（*Epidemiol Infect* 136:852-64,
/// PMID 17634159）摘要里的季节性流感均值，平均传染期 `(3+7)/2 = 5` 天来自上面两个常数。
/// 校准报告 `crates/world-sim/SEIR_CALIBRATION.md` 记录这条推导与实测到的模型内 `R0`。
pub const INFECTION_PROBABILITY_BP: i64 = 2_600;

/// 病死率，基点。**设计默认**：Taubenberger & Morens 2006（*EID* 12(1)，PMC3291398）全文写
/// 「Case-fatality rates were >2.5%, compared to <0.1% in other influenza pandemics」。
/// 本仓取 `<0.1%` 的上界 0.1%，是季节性流感参照下的保守取值，不是实测的季节性流感 CFR。
pub const CASE_FATALITY_BP: i64 = 10;

/// 一次转移的种类。闭集：payload 里的事件码不在这四个里就是坏事实，解码器拒绝它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransitionKind {
    /// 易感 → 潜伏。
    Exposed,
    /// 潜伏 → 传染。
    Infectious,
    /// 传染 → 康复。
    Recovered,
    /// 传染 → 病死。
    Died,
}

impl TransitionKind {
    /// 稳定的字节码。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Exposed => 0,
            Self::Infectious => 1,
            Self::Recovered => 2,
            Self::Died => 3,
        }
    }

    /// 从字节码解码；不在闭集里返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Exposed),
            1 => Some(Self::Infectious),
            2 => Some(Self::Recovered),
            3 => Some(Self::Died),
            _ => None,
        }
    }

    /// 这条转移对应的事件种类。
    #[must_use]
    pub const fn event_kind(self) -> &'static str {
        match self {
            Self::Exposed => EVENT_KIND_EXPOSED,
            Self::Infectious => EVENT_KIND_INFECTIOUS,
            Self::Recovered => EVENT_KIND_RECOVERED,
            Self::Died => EVENT_KIND_DIED,
        }
    }

    /// 从事件种类反查转移种类；不是四类转移之一时返回 `None`。
    #[must_use]
    pub fn from_event_kind(kind: &str) -> Option<Self> {
        match kind {
            EVENT_KIND_EXPOSED => Some(Self::Exposed),
            EVENT_KIND_INFECTIOUS => Some(Self::Infectious),
            EVENT_KIND_RECOVERED => Some(Self::Recovered),
            EVENT_KIND_DIED => Some(Self::Died),
            _ => None,
        }
    }
}

/// 一条转移事实：谁把病传给了谁、哪一天、走到哪一步。
///
/// `from` 与 `to` 分开记而不是只记 `to`，是因为「谁传染了谁」是 SEIR 唯一能回答、
/// 而聚合 compartment 回答不了的问题（`docs/13:100` 把「接触网络」写成一等公民）。
/// 第一条转移（外部引入）的 `from` 等于 `to`，表示没有已知的传染源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    /// 传染源；外部引入时等于 [`Transition::to`]。
    pub from: EntityId,
    /// 这条事实说的是谁。
    pub to: EntityId,
    /// 走到哪一步。
    pub kind: TransitionKind,
    /// 当地日。
    pub day: u32,
}

impl Transition {
    /// 编码成 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TRANSITION_LEN);
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 从一条已提交的事件解码；种类或长度不符时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        let kind = TransitionKind::from_event_kind(event.kind().as_str())?;
        let payload = event.payload().as_bytes();
        if payload.len() != TRANSITION_LEN {
            return None;
        }
        Some(Self {
            from: EntityId::from_raw(u128::from_le_bytes(word128(payload, 0))).ok()?,
            to: EntityId::from_raw(u128::from_le_bytes(word128(payload, 16))).ok()?,
            kind,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }
}

/// 分舱计数。A′ 的全部意义就是让这个结构能从「最近一条 census + 其后的事件」算出来。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Census {
    /// 当地日。
    pub day: u32,
    /// 易感（S）。
    pub susceptible: u32,
    /// 潜伏（E）。
    pub exposed: u32,
    /// 传染（I）。
    pub infectious: u32,
    /// 康复（R）。
    pub recovered: u32,
    /// 病死（D）。**不**是 `Being::alive == false` 的人数，见模块文档。
    pub died: u32,
}

impl Census {
    /// 编码成 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CENSUS_LEN);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.susceptible.to_le_bytes());
        payload.extend_from_slice(&self.exposed.to_le_bytes());
        payload.extend_from_slice(&self.infectious.to_le_bytes());
        payload.extend_from_slice(&self.recovered.to_le_bytes());
        payload.extend_from_slice(&self.died.to_le_bytes());
        payload
    }

    /// 从一条已提交的事件解码；长度不符时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CENSUS {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CENSUS_LEN {
            return None;
        }
        Some(Self {
            day: u32::from_le_bytes(word4(payload, 0)),
            susceptible: u32::from_le_bytes(word4(payload, 4)),
            exposed: u32::from_le_bytes(word4(payload, 8)),
            infectious: u32::from_le_bytes(word4(payload, 12)),
            recovered: u32::from_le_bytes(word4(payload, 16)),
            died: u32::from_le_bytes(word4(payload, 20)),
        })
    }

    /// 记上一条转移。返回 `false` 表示这条转移与当前分舱对不上（已经转移过），不作改动。
    ///
    /// 「对不上就跳过」是本模块唯一的幂等规则：同一条转移事实被折叠两次必须是幂等的，
    /// 因为窗口边界可能让同一个病例的相邻两条事实分处 census 两侧。
    pub fn apply(
        &mut self,
        transition: Transition,
        moved: &mut BTreeSet<(EntityId, TransitionKind)>,
    ) -> bool {
        // 幂等的粒度是「同一位 being 的同一类转移」：一条事实被折叠两次不能再扣一个人，
        // 但同一位 being 依次走过 Exposed / Infectious / Recovered 是三个不同的事实，必须都算。
        if !moved.insert((transition.to, transition.kind)) {
            return false;
        }
        match transition.kind {
            TransitionKind::Exposed => {
                self.susceptible = self.susceptible.saturating_sub(1);
                self.exposed = self.exposed.saturating_add(1);
            }
            TransitionKind::Infectious => {
                self.exposed = self.exposed.saturating_sub(1);
                self.infectious = self.infectious.saturating_add(1);
            }
            TransitionKind::Recovered => {
                self.infectious = self.infectious.saturating_sub(1);
                self.recovered = self.recovered.saturating_add(1);
            }
            TransitionKind::Died => {
                self.infectious = self.infectious.saturating_sub(1);
                self.died = self.died.saturating_add(1);
            }
        }
        true
    }
}

/// 在日志上折叠出当前的分舱计数。
///
/// 这是 A′ 的全部兑现方式：先找**最近一条** `seir.census` 作为起点，再从它之后逐条应用
/// 转移事件。日志里没有 census 时从全零开始 —— 那只会发生在 census 出现之前，而系统在
/// 每个当地日的第一个 tick 就会写下第一条。
///
/// 复杂度：一次反向扫描到最近的 census，再一次正向扫描它之后的事件。
#[must_use]
pub fn fold(events: &[EventEnvelope]) -> Census {
    let mut census = Census::default();
    let mut start = 0usize;
    for (index, event) in events.iter().enumerate().rev() {
        if event.kind().as_str() == EVENT_KIND_CENSUS
            && let Some(found) = Census::from_event(event)
        {
            census = found;
            start = index + 1;
            break;
        }
    }
    let mut moved: BTreeSet<(EntityId, TransitionKind)> = BTreeSet::new();
    for event in &events[start..] {
        if let Some(transition) = Transition::from_event(event) {
            census.apply(transition, &mut moved);
        }
    }
    census
}

/// 从日志里重建「现在还有哪些病例开着」，以及它们各自走到了哪一步。
///
/// 与 [`fold`] 不同，这里必须走过整个窗口里的转移事件：census 只保住计数，保不住身份。
/// 模块文档里的窗口下界就是为这件事立的规矩。
#[must_use]
pub fn open_cases(events: &[EventEnvelope]) -> BTreeMap<EntityId, Case> {
    let mut cases: BTreeMap<EntityId, Case> = BTreeMap::new();
    for event in events {
        let Some(transition) = Transition::from_event(event) else {
            continue;
        };
        match transition.kind {
            TransitionKind::Exposed => {
                cases.insert(
                    transition.to,
                    Case {
                        being: transition.to,
                        stage: CaseStage::Exposed,
                        since_day: transition.day,
                    },
                );
            }
            TransitionKind::Infectious => {
                if let Some(case) = cases.get_mut(&transition.to) {
                    case.stage = CaseStage::Infectious;
                    case.since_day = transition.day;
                }
            }
            TransitionKind::Recovered | TransitionKind::Died => {
                cases.remove(&transition.to);
            }
        }
    }
    cases
}

/// 一个病例走到了哪一步。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CaseStage {
    /// 潜伏中，等 `INCUBATION_DAYS_MIN..=INCUBATION_DAYS_MAX` 走完。
    Exposed,
    /// 传染中，等 `INFECTIOUS_DAYS_MIN..=INFECTIOUS_DAYS_MAX` 走完。
    Infectious,
}

/// 一个开着的病例。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Case {
    /// 病例本人。
    pub being: EntityId,
    /// 走到哪一步。
    pub stage: CaseStage,
    /// 进入当前阶段的当地日。
    pub since_day: u32,
}

/// 一个**还没有任何 SEIR 事实**的世界，在某个当地日的第一个 tick 上引入零号病例的概率，基点。
///
/// 这不是流行病学参数，是本仓的工程选择：世界必须有一个入口，否则 SEIR 永远是空跑。
/// 一天一次、每次 5%，意味着一个健康的世界平均二十天出现第一个病例；而一旦有了事实，
/// 这条路径就永久关闭（见 [`crate::systems::seir_system`] 的 `introduce`）。
pub const INTRODUCTION_PROBABILITY_BP: i64 = 500;

/// 一次百分基点的掷骰是否命中 `probability_bp`。
///
/// 与 [`crate::life::triggers`] 同一个判定式，单独写一份是为了不把 `life` 的私有语义
/// 借到传染病上来。
#[must_use]
pub const fn triggers(roll: i64, probability_bp: i64) -> bool {
    roll < probability_bp
}

/// 把一次 `0..N` 的掷骰落成 `[min, max]` 上的天数。
///
/// 取模而不是除法：`draw % span` 在 `span` 不是 2 的幂时分布略偏，但这里 `min`/`max`
/// 是常量、`span` 至多 5，偏差量级远小于常数本身的不确定度；用取模换来「不使用浮点、
/// 不使用超越函数」这条硬约束（`AGENTS.md` §3.1）。
#[must_use]
pub const fn roll_days(min: u32, max: u32, draw: u32) -> u32 {
    let span = max - min + 1;
    min + draw % span
}

/// 取出 payload 里一个 16 字节的小端 u128。
fn word128(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut buffer = [0u8; 16];
    buffer.copy_from_slice(&payload[offset..offset + 16]);
    buffer
}

/// 取出 payload 里一个 4 字节的小端 u32。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut buffer = [0u8; 4];
    buffer.copy_from_slice(&payload[offset..offset + 4]);
    buffer
}

/// 把 `usize` 饱和成 `u32`，让 payload 字段永远不会回绕。
#[must_use]
pub fn count_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use world_domain::{
        EntityId, EntityKind, EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick,
        WorldId,
    };

    use super::*;

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being id")
    }

    fn event(sequence: u32, kind: &str, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind"),
            EventActor::System(SystemId::new(52)),
            being(1),
            Payload::new(payload),
            None,
        )
    }

    fn transition(
        sequence: u32,
        from: u128,
        to: u128,
        kind: TransitionKind,
        day: u32,
    ) -> EventEnvelope {
        event(
            sequence,
            kind.event_kind(),
            Transition {
                from: being(from),
                to: being(to),
                kind,
                day,
            }
            .to_payload(),
        )
    }

    fn census(sequence: u32, value: Census) -> EventEnvelope {
        event(sequence, EVENT_KIND_CENSUS, value.to_payload())
    }

    #[test]
    fn an_empty_log_folds_to_zero() {
        assert_eq!(fold(&[]), Census::default());
    }

    #[test]
    fn a_whole_case_moves_through_every_compartment() {
        let log = vec![
            census(
                0,
                Census {
                    day: 0,
                    susceptible: 10,
                    ..Census::default()
                },
            ),
            transition(1, 1, 1, TransitionKind::Exposed, 0),
            transition(2, 1, 1, TransitionKind::Infectious, 2),
            transition(3, 1, 1, TransitionKind::Recovered, 7),
        ];
        let folded = fold(&log);
        assert_eq!(folded.susceptible, 9);
        assert_eq!(folded.exposed, 0);
        assert_eq!(folded.infectious, 0);
        assert_eq!(folded.recovered, 1);
        assert_eq!(folded.died, 0);
    }

    #[test]
    fn a_death_leaves_the_infectious_compartment_without_touching_the_susceptible_one() {
        let log = vec![
            census(
                0,
                Census {
                    day: 0,
                    susceptible: 5,
                    ..Census::default()
                },
            ),
            transition(1, 2, 2, TransitionKind::Exposed, 0),
            transition(2, 2, 2, TransitionKind::Infectious, 2),
            transition(3, 2, 2, TransitionKind::Died, 7),
        ];
        let folded = fold(&log);
        assert_eq!(folded.susceptible, 4);
        assert_eq!(folded.infectious, 0);
        assert_eq!(folded.recovered, 0);
        assert_eq!(folded.died, 1);
    }

    #[test]
    fn the_fold_starts_from_the_newest_census_and_ignores_older_transitions() {
        // A′ 的形状：census 之前的转移事件被完全忽略，因为它们已经被算进 census。
        // 若折叠从全零开始，susceptible 会是 0 而不是 100。
        let log = vec![
            transition(0, 1, 1, TransitionKind::Exposed, 0),
            transition(1, 1, 1, TransitionKind::Infectious, 2),
            census(
                2,
                Census {
                    day: 3,
                    susceptible: 100,
                    exposed: 4,
                    infectious: 3,
                    recovered: 2,
                    died: 1,
                },
            ),
            transition(3, 9, 9, TransitionKind::Exposed, 3),
        ];
        let folded = fold(&log);
        assert_eq!(folded.day, 3, "折叠结果必须带着 census 的日期");
        assert_eq!(folded.susceptible, 99);
        assert_eq!(folded.exposed, 5);
        assert_eq!(folded.infectious, 3);
        assert_eq!(folded.recovered, 2);
        assert_eq!(folded.died, 1);
    }

    #[test]
    fn folding_the_same_transition_twice_is_idempotent() {
        let log = vec![
            census(
                0,
                Census {
                    day: 0,
                    susceptible: 3,
                    ..Census::default()
                },
            ),
            transition(1, 1, 1, TransitionKind::Exposed, 0),
            transition(2, 1, 1, TransitionKind::Exposed, 0),
        ];
        let folded = fold(&log);
        assert_eq!(folded.susceptible, 2, "第二次同样的转移不得再扣一个人");
        assert_eq!(folded.exposed, 1, "第二次同样的转移不得再加一个病例");
    }

    #[test]
    fn open_cases_tracks_both_stages_and_forgets_the_closed_ones() {
        let log = vec![
            transition(0, 1, 1, TransitionKind::Exposed, 0),
            transition(1, 1, 2, TransitionKind::Exposed, 1),
            transition(2, 1, 1, TransitionKind::Infectious, 2),
            transition(3, 2, 2, TransitionKind::Recovered, 4),
        ];
        let cases = open_cases(&log);
        assert_eq!(cases.len(), 1);
        let case = cases.get(&being(1)).expect("being 1 is still infectious");
        assert_eq!(case.stage, CaseStage::Infectious);
        assert_eq!(case.since_day, 2);
        assert!(!cases.contains_key(&being(2)), "recovered cases are closed");
    }

    /// A′ 的核心判据：即使转移事件多到越过 `DURABLE_KEEP`、被搬进归档，
    /// 从最近一条 `seir.census` 折叠出来的 S/E/I/R 仍然正确。
    ///
    /// 没有这条测试，A′ 就只是「加了个系统」：纯 facts-only 在窗口外会凭空痊愈。
    #[test]
    fn the_fold_survives_archived_transitions() {
        let keep = crate::retention::DURABLE_KEEP;
        // 造一场远远超过实时窗口的流行：每位 being 走完 Exposed → Infectious → Recovered。
        let cases = keep; // 一个病例三条事实，总数早已越过 DURABLE_KEEP
        let mut log: Vec<EventEnvelope> = Vec::new();
        log.push(census(
            0,
            Census {
                day: 0,
                susceptible: count_u32(cases),
                ..Census::default()
            },
        ));
        let mut sequence = 1u32;
        for index in 0..cases {
            let being = u128::try_from(index + 1).expect("small");
            log.push(transition(
                sequence,
                being,
                being,
                TransitionKind::Exposed,
                1,
            ));
            sequence += 1;
            log.push(transition(
                sequence,
                being,
                being,
                TransitionKind::Infectious,
                3,
            ));
            sequence += 1;
            log.push(transition(
                sequence,
                being,
                being,
                TransitionKind::Recovered,
                8,
            ));
            sequence += 1;
        }
        assert!(
            log.len() > keep,
            "这一场流行必须真的越过 DURABLE_KEEP，否则测的不是 A′：{} 条事件",
            log.len()
        );

        // 走完这一场之后的真值：每个病例都已康复。
        let truth = fold(&log);
        assert_eq!(truth.recovered, count_u32(cases));
        assert_eq!(truth.susceptible, 0);
        assert_eq!(truth.infectious, 0);

        // 归档会把这些转移事件搬出实时段（`commit_archive` 只留下 census 之后的尾巴）。
        // 这里模拟那一刻：把整段日志压成「一条 census 记着刚才的计数」。
        let mut archived: Vec<EventEnvelope> = vec![census(sequence, Census { day: 8, ..truth })];
        sequence += 1;

        // 归档之后又发生了一次传染：折叠必须在这条新事实之上继续算。
        archived.push(transition(sequence, 7, 7, TransitionKind::Exposed, 9));
        let folded = fold(&archived);
        assert_eq!(folded.day, 8, "折叠必须从最近一条 census 起算");
        assert_eq!(folded.recovered, truth.recovered);
        assert_eq!(folded.died, truth.died);
        assert_eq!(folded.exposed, 1, "census 之后的新病例必须被算进来");
        assert_eq!(folded.susceptible, 0);

        // 反证：如果没有 census，同一段实时日志折叠出来的是错的——
        // 这正是纯 A（不带 A′）会犯的错，写在这里是为了让判据可证伪。
        let without_census: Vec<EventEnvelope> = archived[1..].to_vec();
        let naive = fold(&without_census);
        assert_ne!(
            naive.recovered, truth.recovered,
            "没有 census 时折叠应当丢掉历史，否则这条测试没有在测 A′"
        );
    }
    #[test]
    fn a_payload_of_the_wrong_length_is_refused_rather_than_guessed() {
        let short = event(0, EVENT_KIND_EXPOSED, vec![0u8; TRANSITION_LEN - 1]);
        assert!(Transition::from_event(&short).is_none());
        let short_census = event(0, EVENT_KIND_CENSUS, vec![0u8; CENSUS_LEN - 1]);
        assert!(Census::from_event(&short_census).is_none());
    }

    #[test]
    fn a_transition_kind_outside_the_closed_set_is_refused() {
        assert!(TransitionKind::from_code(4).is_none());
        assert!(TransitionKind::from_event_kind("seir.unknown").is_none());
        for kind in [
            TransitionKind::Exposed,
            TransitionKind::Infectious,
            TransitionKind::Recovered,
            TransitionKind::Died,
        ] {
            assert_eq!(TransitionKind::from_code(kind.code()), Some(kind));
            assert_eq!(
                TransitionKind::from_event_kind(kind.event_kind()),
                Some(kind)
            );
        }
    }

    #[test]
    fn every_kind_name_is_a_legal_world_domain_kind() {
        // KindId 只收 [a-z0-9._] 且不超过 64 字节（envelope.rs:184-258）。
        for kind in [
            EVENT_KIND_EXPOSED,
            EVENT_KIND_INFECTIOUS,
            EVENT_KIND_RECOVERED,
            EVENT_KIND_DIED,
            EVENT_KIND_CENSUS,
        ] {
            KindId::new(kind).expect("seir kind is legal");
        }
    }

    #[test]
    fn the_live_window_holds_a_whole_case() {
        // A′ 的唯一窗口依赖：一个病例的最长病程所占的持久事件数必须远小于 DURABLE_KEEP。
        // 余量不足时 A′ 的折叠会漏病例，这个断言先红。
        let longest_case_days = INCUBATION_DAYS_MAX + INFECTIOUS_DAYS_MAX;
        let per_day =
            u32::try_from(4 * MAX_TRANSITIONS_PER_TICK + MAX_CENSUS_PER_TICK).expect("small");
        let worst = longest_case_days * per_day;
        let keep = u32::try_from(crate::retention::DURABLE_KEEP).expect("small");
        assert!(
            worst * 4 < keep,
            "一个完整病程最多占 {worst} 条持久事件，而 DURABLE_KEEP 是 {keep}；             余量不足四倍时 A′ 不再成立（见 seir.rs 模块文档的窗口下界）"
        );
    }

    #[test]
    fn roll_days_stays_inside_its_interval() {
        for draw in 0..64u32 {
            let days = roll_days(INCUBATION_DAYS_MIN, INCUBATION_DAYS_MAX, draw);
            assert!(
                (INCUBATION_DAYS_MIN..=INCUBATION_DAYS_MAX).contains(&days),
                "draw {draw}"
            );
            let days = roll_days(INFECTIOUS_DAYS_MIN, INFECTIOUS_DAYS_MAX, draw);
            assert!(
                (INFECTIOUS_DAYS_MIN..=INFECTIOUS_DAYS_MAX).contains(&days),
                "draw {draw}"
            );
        }
    }
}
