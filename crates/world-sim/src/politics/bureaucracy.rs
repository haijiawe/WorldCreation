//! 官僚制：官职、科举考核、考评、腐败与党争（CAP-065）。
//!
//! 这是 [`crate::systems::bureaucracy_system`] 背后的账本。官职是一项**事实**，而不是
//! [`crate::state::WorldState`] 的字段：状态里既没有 `rank`，也没有 `office`，更没有
//! `loyalty`，新增任何一个都会推动 [`world_domain::SchemaVersion`]。“今天谁居何品级”
//! 因此是对任命与免职记录的一次折叠，而回放会得到
//! 相同的答案。
//!
//! # 旧的官阶表，以及四处替代
//!
//! 旧朝廷有九级官阶（`GRADE_MAX = 9`），通过每
//! 三年的科举从最低一级进入，又靠对首尾五分之一官员的考评每年挪动一级，并因
//! 侵吞而流失。移植保留了品级轴、科举间隔、考评比例与
//! 腐败判定。它记录——而不是掩盖——哪些东西没能保留：
//!
//! * **年龄没有对应字段。** 旧引擎考察十八到三十五岁的候选人，并且
//!   三十岁之前不授任何职。[`crate::state::Being`] 只有饥饿、精力、位置与名字，
//!   因此候选资格就是精力加上“未任官职”，年龄窗口**没有**建模。这
//!   是一种语义降级：两个精力相同的候选人无法区分。
//! * **识字没有对应字段。** 学识被当作持续精力，复用
//!   [`crate::life::EDUCATION_MIN_ENERGY_BP`]，即生命周期层使用的同一个代理量。
//! * **权力没有对应字段。** 旧代码党争时的 `faction.power -= 10` 没有可写之处。
//!   党争作为事实归档，其效果留给推导声望的一方——这里就是
//!   普查（[`crate::politics::power_score`]）——因此移植无法假装惩罚已经落地。
//! * **品级内的名次**（`RANK_MAX = 18`）被丢弃：那只是排序细节，没有任何规则能
//!   在折叠里观测到它。
//!
//! # 该能力据以评判的性质
//!
//! "科举、任免、考核都有确定规则" — each is a closed table over the grade axis and each record
//! 都带有发生当日，因此审计者无需知道历法就能回放该规则。
//! [`promote`] 与 [`demote`] 在 `GRADE_MIN..=GRADE_MAX` 上是全函数，且每次转变都是
//! 一项事实，而不是对隐藏计数器的变更。

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, Tick};

use crate::politics::{
    GRADE_MAX, GRADE_MIN, LEDGER_WINDOW_YEARS, event_matches, faction_at, half, id_at, word, word4,
};
use crate::state::WorldState;

/// 事实种类：某 being 被任命到某个品级。
pub const EVENT_KIND_APPOINTMENT: &str = "politics.appointment";
/// 事实种类：某 being 失去了官职。
pub const EVENT_KIND_REMOVAL: &str = "politics.removal";
/// 事实种类：某 being 参加了科举并得分。
pub const EVENT_KIND_EXAM: &str = "politics.exam";
/// 事实种类：某官员的年度考评使其发生变动。
pub const EVENT_KIND_REVIEW: &str = "politics.review";
/// 事实种类：某官员侵占了公款。
pub const EVENT_KIND_CORRUPTION: &str = "politics.corruption";
/// 事实种类：派系内部的党争。
pub const EVENT_KIND_FACTIONALISM: &str = "politics.factionalism";

/// 两次科举之间的当地年数：旧引擎每三年举行一次科举。
pub const EXAM_INTERVAL_YEARS: u32 = 3;

/// 上榜考生中被授职的比例，按千分比。
pub const EXAM_TOP_PER_MILLE: u16 = 100;

/// 年度考评晋升的官员比例，按千分比。
pub const REVIEW_TOP_PER_MILLE: u16 = 200;

/// 年度考评降职的官员比例，按千分比。
pub const REVIEW_BOTTOM_PER_MILLE: u16 = 200;

/// 官员每年侵占公款的概率，按基点。
pub const CORRUPTION_PROBABILITY_BP: i64 = 3_000;

/// 贪污被查出的比例，按基点。
pub const CORRUPTION_CAUGHT_BP: i64 = 1_000;

/// 单次贪污转移的最小额，按国库最小单位。
pub const CORRUPTION_MIN_AMOUNT: i64 = 10;

/// 单次贪污转移的最大额，按国库最小单位。
pub const CORRUPTION_MAX_AMOUNT: i64 = 50;

/// 单个派系内每年发生党争的概率，按基点。
pub const FACTIONALISM_PROBABILITY_BP: i64 = 3_000;

/// 至少存在多少个派系才可能发生党争。
pub const FACTIONALISM_MIN_FACTIONS: usize = 4;

/// 官僚机构同时容纳的官员上限。
pub const MAX_OFFICIALS: usize = 500;

/// 一次折叠保留的科举记录上限。
pub const MAX_EXAM_HISTORY: usize = 100;

/// 每种流事实（科举、考评、贪污、党争）一次折叠保留的记录上限。
pub const MAX_RECORDS_PER_KIND: usize = 4_096;

/// 每 tick 最多写入的科举记录数。
pub const MAX_EXAMS_PER_TICK: usize = 4;

/// 每 tick 最多写入的任命记录数。
pub const MAX_APPOINTMENTS_PER_TICK: usize = 4;

/// 每 tick 最多写入的免职记录数。
pub const MAX_REMOVALS_PER_TICK: usize = 2;

/// 每 tick 最多写入的考评记录数。
pub const MAX_REVIEWS_PER_TICK: usize = 4;

/// 每 tick 最多写入的贪污记录数。
pub const MAX_CORRUPTION_PER_TICK: usize = 2;

/// 每 tick 最多写入的党争记录数。
pub const MAX_FACTIONALISM_PER_TICK: usize = 1;

/// 任命记录的 payload 长度。
pub const APPOINTMENT_LEN: usize = 16 + 1 + 1 + 4;
/// 免职记录的 payload 长度。
pub const REMOVAL_LEN: usize = 16 + 1 + 4;
/// 科举记录的 payload 长度。
pub const EXAM_LEN: usize = 16 + 1 + 2 + 4;
/// 考评记录的 payload 长度。
pub const REVIEW_LEN: usize = 16 + 1 + 1 + 4;
/// 贪污记录的 payload 长度。
pub const CORRUPTION_LEN: usize = 16 + 8 + 1 + 4;
/// 党争记录的 payload 长度。
pub const FACTIONALISM_LEN: usize = 16 + 2 + 4;
/// 只含一个标识符与一条日的记录 payload 长度。
pub const ID_DAY_LEN: usize = 16 + 4;

/// 官职属于哪一条仕途阶梯。
///
/// The old 世界 had two: a court (`皇帝` down to `衙役`) and a sect (`掌门` down to `杂役`). The
/// 品级轴是共用的，因此该路径是一个单字节标签，而不是第二张表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OfficePath {
    /// 朝廷。
    Court,
    /// 某教派的内部等级。
    Cultivation,
}

impl OfficePath {
    /// 全部变体，按编码顺序。
    pub const ALL: [Self; 2] = [Self::Court, Self::Cultivation];

    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Court => 0,
            Self::Cultivation => 1,
        }
    }

    /// 解码一个字节码；不在封闭集合内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Court),
            1 => Some(Self::Cultivation),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Court => "court",
            Self::Cultivation => "cultivation",
        }
    }
}

/// 官职失去的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RemovalCause {
    /// 年度考评降到了最后一级之下。
    Demoted,
    /// 该 being 死亡。
    Died,
    /// 法律层记录了定罪。
    Convicted,
    /// 该 being 辞职。
    Resigned,
    /// 王朝周期把该官职一并扫除。
    Dynasty,
}

impl RemovalCause {
    /// 全部变体，按编码顺序。
    pub const ALL: [Self; 5] = [
        Self::Demoted,
        Self::Died,
        Self::Convicted,
        Self::Resigned,
        Self::Dynasty,
    ];

    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Demoted => 0,
            Self::Died => 1,
            Self::Convicted => 2,
            Self::Resigned => 3,
            Self::Dynasty => 4,
        }
    }

    /// 解码一个字节码；不在封闭集合内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Demoted),
            1 => Some(Self::Died),
            2 => Some(Self::Convicted),
            3 => Some(Self::Resigned),
            4 => Some(Self::Dynasty),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Demoted => "demoted",
            Self::Died => "died",
            Self::Convicted => "convicted",
            Self::Resigned => "resigned",
            Self::Dynasty => "dynasty",
        }
    }
}

/// 一条任命：`being` 从 `day` 起在 `path` 上持有 `grade`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Appointment {
    /// 任职者。
    pub being: EntityId,
    /// 品级；一品为最高官职。
    pub grade: u8,
    /// 属于哪条阶梯。
    pub path: OfficePath,
    /// 任命的当地日。
    pub day: u32,
}

impl Appointment {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(APPOINTMENT_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.grade);
        payload.push(self.path.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条任命；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_APPOINTMENT, APPOINTMENT_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let grade = payload[16];
        if !(GRADE_MIN..=GRADE_MAX).contains(&grade) {
            return None;
        }
        let being = id_at(payload, 0)?;
        if being.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            being,
            grade,
            path: OfficePath::from_code(payload[17])?,
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

/// 一条免职：`being` 于 `day` 因 `cause` 失去官职。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Removal {
    /// 原任职者。
    pub being: EntityId,
    /// 失去官职的原因。
    pub cause: RemovalCause,
    /// 免职的当地日。
    pub day: u32,
}

impl Removal {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REMOVAL_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条免职；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_REMOVAL, REMOVAL_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        Some(Self {
            being: id_at(payload, 0)?,
            cause: RemovalCause::from_code(payload[16])?,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// 一条科举：`being` 得分 `score` 千分比，并被授职于 `grade`，或未获授职。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Exam {
    /// 考生。
    pub being: EntityId,
    /// 其所授的品级；零表示“落榜”。
    pub grade: u8,
    /// 得分，`0..=1_000` 千分比。
    pub score: u16,
    /// 科举的当地日。
    pub day: u32,
}

impl Exam {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXAM_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.grade);
        payload.extend_from_slice(&self.score.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条科举；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_EXAM, EXAM_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let grade = payload[16];
        if grade != 0 && !(GRADE_MIN..=GRADE_MAX).contains(&grade) {
            return None;
        }
        let score = u16::from_le_bytes(half(payload, 17));
        if score > 1_000 {
            return None;
        }
        Some(Self {
            being: id_at(payload, 0)?,
            grade,
            score,
            day: u32::from_le_bytes(word4(payload, 19)),
        })
    }

    /// 该科举是否给该 being 授了职。
    pub const fn seated(&self) -> bool {
        self.grade != 0
    }
}

/// 一次年度考评：`being` 于 `day` 从 `before` 变动到 `after`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Review {
    /// 被考评的官员。
    pub being: EntityId,
    /// 考评前所持的品级。
    pub before: u8,
    /// 考评后所持的品级；未发生变动时与 `before` 相同。
    pub after: u8,
    /// 考评的当地日。
    pub day: u32,
}

impl Review {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REVIEW_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.before);
        payload.push(self.after);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一次考评；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_REVIEW, REVIEW_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let before = payload[16];
        let after = payload[17];
        if !(GRADE_MIN..=GRADE_MAX).contains(&before) || !(GRADE_MIN..=GRADE_MAX).contains(&after) {
            return None;
        }
        Some(Self {
            being: id_at(payload, 0)?,
            before,
            after,
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }

    /// 该考评是否让官员留在原位。
    pub const fn unchanged(&self) -> bool {
        self.before == self.after
    }
}

/// 一次贪污：`being` 于 `day` 把 `amount` 移出国库。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Corruption {
    /// 侵占公款的官员。
    pub being: EntityId,
    /// 移出国库的金额，按最小单位。
    pub amount: i64,
    /// 是否被查出。
    pub caught: bool,
    /// 发生的当地日。
    pub day: u32,
}

impl Corruption {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CORRUPTION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.amount.to_le_bytes());
        payload.push(u8::from(self.caught));
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一次贪污；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_CORRUPTION, CORRUPTION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let amount = i64::from_le_bytes(word(payload, 16));
        // JOB-0120：这里按**旧常量**校验，而不是读 `WorldRules`。规则只管系统此刻取多少
        // 金额，事件线的载荷格式（十到五十）属于已经落盘的历史记录，改了它旧存档就读不回来。
        if !(CORRUPTION_MIN_AMOUNT..=CORRUPTION_MAX_AMOUNT).contains(&amount) {
            return None;
        }
        let caught = match payload[24] {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Self {
            being: id_at(payload, 0)?,
            amount,
            caught,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// 一条党争记录：`faction` 于 `day` 遭受一次清洗。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Factionalism {
    /// 党争所在的派系。
    pub faction: EntityId,
    /// 其成员被扫出局的人数。
    pub casualties: u16,
    /// 党争的当地日。
    pub day: u32,
}

impl Factionalism {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FACTIONALISM_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.extend_from_slice(&self.casualties.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条党争记录；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_FACTIONALISM, FACTIONALISM_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        Some(Self {
            faction: faction_at(payload, 0)?,
            casualties: u16::from_le_bytes(half(payload, 16)),
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

/// 一位不再持有官职的 being，按该 being 归档。
///
/// 这是王朝层扫除朝廷时写入的记录；它自身不带原因，
/// 因为 [`Removal`] 已经带了。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dismissal {
    /// 原任职者。
    pub being: EntityId,
    /// 罢免的当地日。
    pub day: u32,
}

impl Dismissal {
    /// 把该事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ID_DAY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条罢免；种类、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope, kind: &str) -> Option<Self> {
        if !event_matches(event, kind, ID_DAY_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        Some(Self {
            being: id_at(payload, 0)?,
            day: u32::from_le_bytes(word4(payload, 16)),
        })
    }
}

/// 比 `grade` 高一级的品级；已在顶端时返回 `None`。
///
/// 一品是最高官职，因此晋升是一次减法。该函数在
/// `GRADE_MIN..=GRADE_MAX` 上是全函数，也是唯一表达方向的地方。
pub const fn promote(grade: u8) -> Option<u8> {
    if grade > GRADE_MIN {
        Some(grade - 1)
    } else {
        None
    }
}

/// 比 `grade` 低一级的品级；已在底端时返回 `None`。
pub const fn demote(grade: u8) -> Option<u8> {
    if grade < GRADE_MAX {
        Some(grade + 1)
    } else {
        None
    }
}

/// 某 being 今天是否为读书人：存活，且精力不低于求学门槛。
///
/// 这替代了旧引擎的识字字段；见模块文档。
pub fn candidate_is_scholar(state: &WorldState, being: EntityId) -> bool {
    let Some(entry) = state.society.beings.get(&being) else {
        return false;
    };
    entry.alive && i64::from(entry.energy.get()) >= crate::life::EDUCATION_MIN_ENERGY_BP
}

/// 某 being 今天会取得的科举分数，`0..=1_000` 千分比。
///
/// 精力是状态携带的唯一可测输入，因此分数就是把精力归一化到
/// 千分比刻度。它是状态的纯函数，这正是回放的科举能
/// 产出相同品级的原因。
pub fn exam_score(state: &WorldState, being: EntityId) -> Option<u16> {
    let entry = state.society.beings.get(&being)?;
    if !entry.alive {
        return None;
    }
    let vigour = i64::from(entry.energy.get().clamp(0, 10_000));
    Some(u16::try_from(vigour / 10).unwrap_or(0))
}

/// 一次科举从 `ranked` 名考生中授职多少人。
///
/// 只要有人值得授职就至少一名：一条谁都授不了的规则会悄悄
/// 让该能力在小世界上失效。
pub fn seats_for(ranked: usize) -> usize {
    let seats = ranked.saturating_mul(usize::from(EXAM_TOP_PER_MILLE)) / 1_000;
    if seats == 0 && ranked > 0 { 1 } else { seats }
}

/// 年度考评晋升多少名官员。
pub fn promotions_for(officials: usize) -> usize {
    officials.saturating_mul(usize::from(REVIEW_TOP_PER_MILLE)) / 1_000
}

/// 年度考评降职多少名官员。
///
/// 在小朝廷里降职与晋升绝不重叠：同一位官员被考评两次会
/// 让记录自相矛盾。
pub fn demotions_for(officials: usize) -> usize {
    let share = officials.saturating_mul(usize::from(REVIEW_BOTTOM_PER_MILLE)) / 1_000;
    share.min(officials.saturating_sub(promotions_for(officials)))
}

/// 当地年份 `year` 是否举行科举。
pub fn is_exam_year(year: u32) -> bool {
    year.is_multiple_of(EXAM_INTERVAL_YEARS)
}

/// 从已提交日志折叠出的账本。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BureaucracyLedger {
    /// 每位在任 being 所持的官职。
    pub offices: BTreeMap<EntityId, Appointment>,
    /// 按提交顺序的每一条免职。
    pub removals: Vec<Removal>,
    /// 按提交顺序的每一条科举。
    pub exams: Vec<Exam>,
    /// 按提交顺序的每一次考评。
    pub reviews: Vec<Review>,
    /// 按提交顺序的每一次贪污。
    pub corruption: Vec<Corruption>,
    /// 按提交顺序的每一条党争记录。
    pub factionalism: Vec<Factionalism>,
}

impl BureaucracyLedger {
    /// `being` 所持的官职（若有）。
    pub fn office_of(&self, being: EntityId) -> Option<Appointment> {
        self.offices.get(&being).copied()
    }

    /// `being` 所持的品级（若有）。
    pub fn grade_of(&self, being: EntityId) -> Option<u8> {
        self.offices
            .get(&being)
            .map(|appointment| appointment.grade)
    }

    /// `being` 是否持有官职。
    pub fn is_official(&self, being: EntityId) -> bool {
        self.offices.contains_key(&being)
    }

    /// 全部任职者，按标识符升序。
    pub fn officials(&self) -> Vec<EntityId> {
        self.offices.keys().copied().collect()
    }

    /// 在任官员的数量。
    pub fn official_count(&self) -> usize {
        self.offices.len()
    }

    /// `being` 是否已在自 `year_start_day` 起算的当地年份参加过科举。
    pub fn examined_this_year(
        &self,
        being: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.exams.iter().any(|exam| {
            exam.being == being
                && exam.day >= year_start_day
                && exam.day < year_start_day.saturating_add(days_per_year)
        })
    }

    /// `being` 是否已在自 `year_start_day` 起算的当地年份被考评过。
    pub fn reviewed_this_year(
        &self,
        being: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.reviews.iter().any(|review| {
            review.being == being
                && review.day >= year_start_day
                && review.day < year_start_day.saturating_add(days_per_year)
        })
    }

    /// 自 `year_start_day` 起算的当地年份内的每一次贪污。
    pub fn corruption_in(&self, year_start_day: u32, days_per_year: u32) -> Vec<Corruption> {
        self.corruption
            .iter()
            .copied()
            .filter(|fact| {
                fact.day >= year_start_day
                    && fact.day < year_start_day.saturating_add(days_per_year)
            })
            .collect()
    }

    /// 自 `year_start_day` 起算的当地年份内被贪污的金额。
    pub fn embezzled_in(&self, year_start_day: u32, days_per_year: u32) -> i64 {
        self.corruption_in(year_start_day, days_per_year)
            .iter()
            .map(|fact| fact.amount)
            .sum()
    }

    /// 自 `year_start_day` 起算的当地年份内的每一条党争记录。
    pub fn factionalism_in(&self, year_start_day: u32, days_per_year: u32) -> Vec<Factionalism> {
        self.factionalism
            .iter()
            .copied()
            .filter(|fact| {
                fact.day >= year_start_day
                    && fact.day < year_start_day.saturating_add(days_per_year)
            })
            .collect()
    }

    /// `faction` 是否已在那个当地年份遭受党争。
    pub fn factionalism_in_year(
        &self,
        faction: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.factionalism_in(year_start_day, days_per_year)
            .iter()
            .any(|fact| fact.faction == faction)
    }

    /// `being` 是否已经离任。
    pub fn removed(&self, being: EntityId) -> bool {
        self.removals.iter().any(|removal| removal.being == being)
    }
}

/// 任命记录的事实种类。
///
/// # Errors
///
/// 见 [`EVENT_KIND_APPOINTMENT`](EVENT_KIND_APPOINTMENT)。
pub fn appointment_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_APPOINTMENT)
}

/// 免职记录的事实种类。
///
/// # Errors
///
/// 见 [`EVENT_KIND_REMOVAL`](EVENT_KIND_REMOVAL)。
pub fn removal_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_REMOVAL)
}

/// 科举记录的事实种类。
///
/// # Errors
///
/// 见 [`EVENT_KIND_EXAM`](EVENT_KIND_EXAM)。
pub fn exam_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_EXAM)
}

/// 考评记录的事实种类。
///
/// # Errors
///
/// 见 [`EVENT_KIND_REVIEW`](EVENT_KIND_REVIEW)。
pub fn review_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_REVIEW)
}

/// 腐败行为的事实种类。
///
/// # Errors
///
/// 见 [`EVENT_KIND_CORRUPTION`](EVENT_KIND_CORRUPTION)。
pub fn corruption_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CORRUPTION)
}

/// 党争的事实种类。
///
/// # Errors
///
/// 见 [`EVENT_KIND_FACTIONALISM`](EVENT_KIND_FACTIONALISM)。
pub fn factionalism_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_FACTIONALISM)
}
/// 从 `state` 的已提交日志折叠出官僚制账本。
///
/// 任命与免职是永久的，会读取整个日志。科举、考评、
/// 贪污与党争是流事实，只在 `now` 的 [`LEDGER_WINDOW_YEARS`] 之内读取，
/// 每个列表最多保留最新的 [`MAX_RECORDS_PER_KIND`] 条记录，因此长期运行的世界不会
/// 让折叠无界增长。
pub fn ledger(state: &WorldState, now: Tick) -> BureaucracyLedger {
    let days_per_year = crate::culture::days_per_year(state);
    let day_now = crate::culture::day_of(state, now);
    let window = u32::try_from(LEDGER_WINDOW_YEARS)
        .unwrap_or(u32::MAX)
        .saturating_mul(u32::try_from(days_per_year).unwrap_or(u32::MAX));
    let window_start = day_now.saturating_sub(window);

    let mut folded = BureaucracyLedger::default();
    for event in state.narrative.folded_events() {
        match event.kind().as_str() {
            EVENT_KIND_APPOINTMENT => {
                if let Some(appointment) = Appointment::from_event(event) {
                    folded.offices.insert(appointment.being, appointment);
                }
            }
            EVENT_KIND_REMOVAL => {
                if let Some(removal) = Removal::from_event(event) {
                    // 免职只在该 being 的任命先被看到时才落地；
                    // 日志按提交顺序读取，因此这不会与官职映射相冲突。
                    if folded.offices.remove(&removal.being).is_some() {
                        folded.removals.push(removal);
                    }
                }
            }
            EVENT_KIND_EXAM => {
                if let Some(exam) = Exam::from_event(event)
                    && exam.day >= window_start
                {
                    folded.exams.push(exam);
                }
            }
            EVENT_KIND_REVIEW => {
                if let Some(review) = Review::from_event(event)
                    && review.day >= window_start
                {
                    folded.reviews.push(review);
                }
            }
            EVENT_KIND_CORRUPTION => {
                if let Some(fact) = Corruption::from_event(event)
                    && fact.day >= window_start
                {
                    folded.corruption.push(fact);
                }
            }
            EVENT_KIND_FACTIONALISM => {
                if let Some(fact) = Factionalism::from_event(event)
                    && fact.day >= window_start
                {
                    folded.factionalism.push(fact);
                }
            }
            _ => {}
        }
    }
    trim_to_newest(&mut folded.exams);
    trim_to_newest(&mut folded.reviews);
    trim_to_newest(&mut folded.corruption);
    trim_to_newest(&mut folded.factionalism);
    folded
}

/// 只保留 `list` 中最新的 [`MAX_RECORDS_PER_KIND`] 条记录。
fn trim_to_newest<T>(list: &mut Vec<T>) {
    let excess = list.len().saturating_sub(MAX_RECORDS_PER_KIND);
    if excess > 0 {
        list.drain(..excess);
    }
}

/// 解析事实种类名，或说明它为何不是。
pub fn kind_name(kind: &str) -> Result<&str, String> {
    if kind.contains('.') && !kind.starts_with('.') && !kind.ends_with('.') {
        Ok(kind)
    } else {
        Err(format!("`{kind}` is not a dotted fact kind"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grade_ladders_are_consistent() {
        assert_eq!(GRADE_MIN, 1);
        assert_eq!(GRADE_MAX, 9);
        assert_eq!(promote(2), Some(1));
        assert_eq!(demote(1), Some(2));
    }

    #[test]
    fn the_top_and_bottom_are_walled() {
        assert_eq!(promote(GRADE_MIN), None);
        assert_eq!(demote(GRADE_MAX), None);
        assert_eq!(promote(GRADE_MAX), Some(GRADE_MAX - 1));
        assert_eq!(demote(GRADE_MIN), Some(GRADE_MIN + 1));
    }

    #[test]
    fn the_payload_round_trips_are_byte_identical() {
        let being = EntityId::from_parts(EntityKind::Being, 7).expect("being");
        let appointment = Appointment {
            being,
            grade: 3,
            path: OfficePath::Court,
            day: 12,
        };
        let payload = appointment.to_payload();
        assert_eq!(payload.len(), APPOINTMENT_LEN);
        let back =
            Appointment::from_event(&envelope(EVENT_KIND_APPOINTMENT, &payload)).expect("decode");
        assert_eq!(back, appointment);
    }

    fn envelope(kind: &str, payload: &[u8]) -> EventEnvelope {
        use world_domain::{EventActor, EventId, EventSequence, KindId, Payload, Tick, WorldId};
        EventEnvelope::new(
            EventId::new("evt_1").expect("id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(3),
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(crate::systems::bureaucracy_system::SYSTEM_ID),
            EntityId::from_parts(EntityKind::Being, 7).expect("being"),
            Payload::new(payload.to_vec()),
            None,
        )
    }

    #[test]
    fn a_seated_examination_and_a_failed_one_are_distinguishable() {
        let seated = Exam {
            being: EntityId::from_parts(EntityKind::Being, 2).expect("being"),
            grade: 9,
            score: 812,
            day: 3,
        };
        assert!(seated.seated());
        let failed = Exam { grade: 0, ..seated };
        assert!(!failed.seated());
        let payload = failed.to_payload();
        assert_eq!(
            Exam::from_event(&envelope(EVENT_KIND_EXAM, &payload)),
            Some(failed)
        );
    }

    #[test]
    fn an_out_of_range_value_is_refused_rather_than_clamped() {
        let mut payload = Exam::from_event(&envelope(
            EVENT_KIND_EXAM,
            &Exam {
                being: EntityId::from_parts(EntityKind::Being, 1).expect("being"),
                grade: 9,
                score: 900,
                day: 1,
            }
            .to_payload(),
        ))
        .expect("decode")
        .to_payload();
        payload[17..19].copy_from_slice(&1_001u16.to_le_bytes());
        assert_eq!(
            Exam::from_event(&envelope(EVENT_KIND_EXAM, &payload)),
            None,
            "a score above one thousand is not a score"
        );
    }

    #[test]
    fn the_exam_seats_at_least_one_but_never_nobody() {
        assert_eq!(seats_for(0), 0);
        assert_eq!(seats_for(1), 1);
        assert_eq!(seats_for(5), 1);
        assert_eq!(seats_for(10), 1);
        assert_eq!(seats_for(1_000), 100);
        assert_eq!(seats_for(2_000), 200);
    }

    #[test]
    fn the_review_shares_cannot_overlap() {
        for officials in 0..=400usize {
            let promoted = promotions_for(officials);
            let demoted = demotions_for(officials);
            assert!(
                promoted + demoted <= officials,
                "{officials} officials cannot promote {promoted} and demote {demoted}"
            );
        }
    }

    #[test]
    fn every_third_year_is_an_examination_year() {
        assert!(is_exam_year(0));
        assert!(is_exam_year(3));
        assert!(is_exam_year(6));
        assert!(!is_exam_year(1));
        assert!(!is_exam_year(2));
    }

    #[test]
    fn the_kind_names_are_dotted() {
        for kind in [
            EVENT_KIND_APPOINTMENT,
            EVENT_KIND_REMOVAL,
            EVENT_KIND_EXAM,
            EVENT_KIND_REVIEW,
            EVENT_KIND_CORRUPTION,
            EVENT_KIND_FACTIONALISM,
        ] {
            assert_eq!(kind_name(kind), Ok(kind));
        }
        assert!(kind_name("appointment").is_err());
        assert!(kind_name(".appointment").is_err());
        assert!(kind_name("appointment.").is_err());
    }

    #[test]
    fn the_trim_keeps_the_newest_records() {
        let mut list: Vec<u32> = (0..(MAX_RECORDS_PER_KIND + 10))
            .map(|value| u32::try_from(value).expect("value"))
            .collect();
        trim_to_newest(&mut list);
        assert_eq!(list.len(), MAX_RECORDS_PER_KIND);
        assert_eq!(list.first(), Some(&10));
        assert_eq!(
            list.last(),
            Some(&u32::try_from(MAX_RECORDS_PER_KIND + 9).expect("last"))
        );
    }
}
