//! 生命周期事实：教育、心理、医疗照护与死亡连锁（CAP-053）。
//!
//! # 本模块是什么，以及不是什么
//!
//! 这是 [`crate::systems::life_cycle_system`] 背后的事实层。它里面没有
//! `education`、`trauma`、`illness` 或 `health` 字段在 [`crate::state::WorldState`] 中，而
//! 新增一个会改变每份快照的 postcard 布局，并迫使内核向量
//! 与基准（golden）世界重新生成。取而代之，每条生命周期事实都是
//! [`crate::state::Narrative`] 里的一条事件，正如 [`crate::law`] 记录一次裁决、
//! [`crate::information`] 记录一条消息。状态 schema 仍停留在版本 5，两项
//! 能力也都保持可回放、可审计：日志*就是*记录。
//!
//! 本模块拥有载荷编解码、从旧 TypeScript 引擎移植过来的数值规则
//! （`life/EducationEngine.ts`、`life/PsychologyEngine.ts`、`life/medicalLogic.ts`、
//! `life/DeathCascadeEngine.ts`），以及把事实读回来的 [`LifeLedger`]。它不拥有
//! 调度，也不拥有 [`crate::change::ChangeSet`]；那是系统的职责。
//!
//! # 这些事实描述的链条
//!
//! 一个 tick 只能记录一环，绝不能跳跃：一次死亡由
//! [`crate::systems::needs_system`] 记为 `being.died`；此处的连锁读取这条事实，并
//! 记录丧亲，丧亲的 being 之后可能携带创伤，携带创伤或已疲惫的
//! being 处于低情绪，低情绪中的 being 可能患病，患病的 being
//! 可能得到治疗。这使 CAP-053 的「生命周期单调」有了可检验的含义：
//!
//! 教育是一条**阶梯**：being 的阶梯值永不下降，且每个学年窗口
//!   最多只记录一次尝试；
//! 创伤或疾病**只开一次、只关一次**，并且关闭总是在其
//!   开启之后；
//! 死亡是**终局**：本模块没有任何事实会让谁复活，连锁事实也
//!   只会为已经有 `being.died` 事实的 being 写入；
//! 医疗记录**成链**：每次就诊都写明病人上一次就诊，链无环、
//!   且严格按时间排序，于是「医疗记录可追溯」就是对日志的一次遍历。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 [`std::collections::HashMap`]。being 按
//! [`std::collections::BTreeMap`] 顺序遍历，事实按升序的
//! [`world_domain::EventSequence`] 遍历，每个上限都是 `const`，所有抽样都取自
//! [`crate::system::RngScope`] 流，其键为 `(world seed, system id, being, purpose, tick)`
//! ——而非任何环境随机源。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EventActor, KindId, Tick};

use crate::state::WorldState;

/// 事实种类：一个 being 在一个学年窗口入学。载荷：[`EducationRecord`]。
pub const EVENT_KIND_EDUCATION: &str = "life.education";
/// 事实种类：一次创伤被开启。载荷：[`Trauma`]。
pub const EVENT_KIND_TRAUMA: &str = "life.trauma";
/// 事实种类：一次创伤被关闭。载荷：[`Recovery`]。
pub const EVENT_KIND_TRAUMA_RECOVERED: &str = "life.trauma_recovered";
/// 事实种类：一次疾病被开启。载荷：[`Illness`]。
pub const EVENT_KIND_ILLNESS: &str = "life.illness";
/// 事实种类：一次疾病被关闭。载荷：[`Recovery`]。
pub const EVENT_KIND_ILLNESS_HEALED: &str = "life.illness_healed";
/// 事实种类：一次就诊。载荷：[`MedicalVisit`]。
pub const EVENT_KIND_MEDICAL: &str = "life.medical";
/// 事实种类：一次死亡连锁。载荷：[`Cascade`]。
pub const EVENT_KIND_CASCADE: &str = "life.cascade";

/// 本模块响应的 `being.died` 事实（由需求（needs）系统发布）。
pub const EVENT_KIND_DEATH: &str = "being.died";

/// 每个学年窗口的本地天数：一个本地年，所以一个 being 每年最多入学一次。
pub const DAYS_PER_SCHOOL_WINDOW: u32 = 365;

/// 每个季节的本地天数，即按季节去重的判断所用的窗口。
pub const DAYS_PER_SEASON: u32 = 91;

/// 账本回读日志的时间跨度，单位本地年。
///
/// 事实日志会无界增长，若某个系统每个 tick 都全量遍历，每个 tick 的开销
/// 就会与世界历史的长度成平方关系。十二个本地年比任何创伤
/// （[`TRAUMA_MAX_DAYS`]）、赎身期限以及一个 being 仍可能就读的教育阶梯都长，
/// 它与 [`crate::information`] 为一条消息的寿命所用的
/// 是同一种有界窗口。
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// 一个符合条件的 being 在一个学年窗口入学的概率（基点）。
pub const EDUCATION_PROBABILITY_BP: i64 = 3_000;
/// 一次入学以失败而非升级收场的概率（基点）。
///
/// 旧引擎把命运修正折进了这个数值；本仓没有可供事实系统读取的命运通道，
/// 因此只保留基础概率。
pub const EDUCATION_DROP_OUT_BP: i64 = 1_500;
/// 教育阶梯的最高一级。
pub const EDUCATION_LADDER_MAX: u8 = 5;
/// 一个 being 要能上学所需的最低精力（基点）。
pub const EDUCATION_MIN_ENERGY_BP: i64 = 2_000;

/// 一个丧亲的 being 把创伤带回家的概率（基点）。
pub const DEATH_TRAUMA_BP: i64 = 3_000;
/// 最短的创伤，单位本地天（旧引擎中的 `TRAUMA_MIN_DAYS`）。
pub const TRAUMA_MIN_DAYS: u32 = 30;
/// 最长的创伤，单位本地天（旧引擎中的 `TRAUMA_MAX_DAYS`）。
pub const TRAUMA_MAX_DAYS: u32 = 365;

/// 处于低情绪的 being 患病的概率（基点）。
pub const ILLNESS_PROBABILITY_BP: i64 = 3_000;
/// 疾病要持续多少个本地天才开始考虑自愈。
pub const ILLNESS_MIN_DURATION_DAYS: u32 = 60;
/// 患病足够久且不再处于低情绪的 being 自愈的概率（基点）。
pub const ILLNESS_SELF_HEAL_BP: i64 = 1_000;
/// 低于此精力值（基点）的 being 就算处于低情绪。
pub const LOW_MOOD_ENERGY_BP: i64 = 3_000;

/// 一次就诊的基础失败率，单位基点。
pub const MEDICAL_FAIL_BASE_BP: i64 = 6_000;
/// 每提升一点设施档位所降低的失败率，单位基点。
pub const MEDICAL_FAIL_PER_LEVEL_BP: i64 = 1_000;
/// 每一点设施档位恢复的健康值，单位基点。
pub const MEDICAL_RESTORE_PER_LEVEL: i64 = 4;
/// 一次幸运就诊额外恢复的健康值，单位健康点（`0..=2`）。
pub const MEDICAL_JITTER: u32 = 3;
/// 同一病人可以再次就诊之前的本地天数。
pub const MEDICAL_COOLDOWN_DAYS: u32 = 7;
/// 一个聚落可有的最低设施档位。
pub const MEDICAL_LEVEL_MIN: u8 = 1;
/// 一个聚落可有的最高设施档位。
pub const MEDICAL_LEVEL_MAX: u8 = 5;
/// 多少公斤年产量买一级医疗设施档位。
///
/// 旧值 20,000 属于 `food_capacity` 还叫「两天产量」的年代；R10 把字段改成**一年产量**
/// 之后乘 365（20,000 × 365 = 7,300,000），同一个地点的档位与重标前逐点相同。
pub const MEDICAL_LEVEL_GRAIN_STEP: i64 = 7_300_000;

/// 一次死亡连锁最多点名多少个丧亲的 being。
pub const MAX_MOURNERS: usize = 8;

/// 一个 tick 对每一族事实最多可追加的条数。
pub const MAX_EDUCATION_PER_TICK: usize = 2;
/// 一个 tick 最多可追加的创伤事实条数。
pub const MAX_TRAUMA_PER_TICK: usize = 2;
/// 一个 tick 最多可追加的康复事实条数。
pub const MAX_RECOVERY_PER_TICK: usize = 2;
/// 一个 tick 最多可追加的疾病事实条数。
pub const MAX_ILLNESS_PER_TICK: usize = 2;
/// 一个 tick 最多可追加的就诊事实条数。
pub const MAX_MEDICAL_PER_TICK: usize = 2;
/// 一个 tick 最多可追加的连锁事实条数。
pub const MAX_CASCADE_PER_TICK: usize = 2;

/// [`EducationRecord`] 载荷的头部长度。
pub const EDUCATION_LEN: usize = 16 + 4 + 1 + 1 + 1;
/// [`EducationRecord`] 载荷的最大长度。
pub const MAX_EDUCATION_PAYLOAD_LEN: usize = EDUCATION_LEN;
/// [`Trauma`] 载荷的头部长度。
pub const TRAUMA_LEN: usize = 16 + 1 + 4 + 4;
/// [`Trauma`] 载荷的最大长度。
pub const MAX_TRAUMA_PAYLOAD_LEN: usize = TRAUMA_LEN;
/// [`Recovery`] 载荷的头部长度。
pub const RECOVERY_LEN: usize = 16 + 1 + 1 + 4;
/// [`Recovery`] 载荷的最大长度。
pub const MAX_RECOVERY_PAYLOAD_LEN: usize = RECOVERY_LEN;
/// [`Illness`] 载荷的头部长度。
pub const ILLNESS_LEN: usize = 16 + 1 + 1 + 4;
/// [`Illness`] 载荷的最大长度。
pub const MAX_ILLNESS_PAYLOAD_LEN: usize = ILLNESS_LEN;
/// [`MedicalVisit`] 载荷的头部长度。
pub const MEDICAL_LEN: usize = 8 + 16 + 1 + 1 + 1 + 4 + 8;
/// [`MedicalVisit`] 载荷的最大长度。
pub const MAX_MEDICAL_PAYLOAD_LEN: usize = MEDICAL_LEN;
/// [`Cascade`] 载荷的头部长度。
pub const CASCADE_HEADER_LEN: usize = 16 + 2;
/// [`Cascade`] 载荷的最大长度。
pub const MAX_CASCADE_PAYLOAD_LEN: usize = CASCADE_HEADER_LEN + 16 * MAX_MOURNERS;

/// 一条生命周期记录为什么被写入。
///
/// 这些变体是刻意封闭的集合：不属于其中之一的载荷代码就是一条
/// 损坏的事实，解码器通过拒绝它来说明这一点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    /// 该 being 为住在它所在之地死去的某个人悲伤。
    Bereavement,
    /// 该 being 身上已经带着未闭合的创伤。
    PriorTrauma,
    /// 该 being 是疲惫不堪，而不是在哀悼。
    Exhaustion,
    /// 为一次死亡开启了丧亲连锁。
    Death,
}

impl Cause {
    /// 该变体的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Bereavement => 0,
            Self::PriorTrauma => 1,
            Self::Exhaustion => 2,
            Self::Death => 3,
        }
    }

    /// 解码一个字节码；不在封闭集合里时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Bereavement),
            1 => Some(Self::PriorTrauma),
            2 => Some(Self::Exhaustion),
            3 => Some(Self::Death),
            _ => None,
        }
    }

    /// 稳定的文本形式，用于日志与错误消息。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bereavement => "bereavement",
            Self::PriorTrauma => "prior_trauma",
            Self::Exhaustion => "exhaustion",
            Self::Death => "death",
        }
    }
}

/// 一个 being 携带的是哪一种创伤。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TraumaKind {
    /// 无法平息的悲伤。
    Grief,
    /// 比危险活得更久的恐惧。
    Fear,
    /// 无处可去的愤怒。
    Rage,
}

impl TraumaKind {
    /// 该变体的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Grief => 0,
            Self::Fear => 1,
            Self::Rage => 2,
        }
    }

    /// 解码一个字节码；不在封闭集合里时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Grief),
            1 => Some(Self::Fear),
            2 => Some(Self::Rage),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Grief => "grief",
            Self::Fear => "fear",
            Self::Rage => "rage",
        }
    }
}

/// 一个 being 携带的是哪一种疾病。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IllnessKind {
    /// 狂乱。
    Frenzy,
    /// 迟钝。
    Dullness,
    /// 固着的猜疑。
    Obsession,
}

impl IllnessKind {
    /// 该变体的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Frenzy => 0,
            Self::Dullness => 1,
            Self::Obsession => 2,
        }
    }

    /// 解码一个字节码；不在封闭集合里时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Frenzy),
            1 => Some(Self::Dullness),
            2 => Some(Self::Obsession),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Frenzy => "frenzy",
            Self::Dullness => "dullness",
            Self::Obsession => "obsession",
        }
    }
}

/// 一次就诊的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisitOutcome {
    /// 疾病闭合了。
    Cured,
    /// 疾病仍未闭合。
    Failed,
}

impl VisitOutcome {
    /// 该变体的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Cured => 0,
            Self::Failed => 1,
        }
    }

    /// 解码一个字节码；不在封闭集合里时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Cured),
            1 => Some(Self::Failed),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cured => "cured",
            Self::Failed => "failed",
        }
    }
}

/// 一次入学。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EducationRecord {
    /// 入学的 being。
    pub being: EntityId,
    /// 学年窗口，按自纪元起的本地年计数。
    pub window: u32,
    /// 这次入学之后达到的等级；绝不会低于上一级。
    pub ladder: u8,
    /// 这次入学使 being 升级（`true`）还是以失败告终（`false`）。
    pub promoted: bool,
    /// 所教的科目，用小代码表示（`0..=4`）。
    pub subject: u8,
}

/// 一次创伤。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Trauma {
    /// 携带它的 being。
    pub being: EntityId,
    /// 它是哪一种创伤。
    pub kind: TraumaKind,
    /// 创伤开启的本地日。
    pub start_day: u32,
    /// 创伤关闭的本地日。
    pub end_day: u32,
}

/// 一条 [`Recovery`] 闭合的是哪一族。
///
/// 创伤种类与疾病种类都从零开始编号，所以一条康复记录必须说清它说的是
/// 哪一套编号，否则被关闭的创伤会静默地关掉同代码的另一种无关疾病。
/// 事实种类 已经把两者区分开；这个代码让载荷自己也说出来，
/// 而 [`Recovery::from_event`] 会拒绝与自身事实种类 不一致的载荷。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RecoveryFamily {
    /// 一次创伤闭合。
    Trauma,
    /// 一次疾病闭合。
    Illness,
}

impl RecoveryFamily {
    /// 该族的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Trauma => 0,
            Self::Illness => 1,
        }
    }

    /// 解码一个字节码；不在封闭集合里时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Trauma),
            1 => Some(Self::Illness),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trauma => "trauma",
            Self::Illness => "illness",
        }
    }
}

/// 一次创伤或疾病的闭合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Recovery {
    /// 康复的 being。
    pub being: EntityId,
    /// 闭合的是哪一族记录。
    pub family: RecoveryFamily,
    /// [`Recovery::family`] 之内的种类代码。
    pub kind: u8,
    /// 该记录闭合的本地日。
    pub day: u32,
}

/// 一次疾病。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Illness {
    /// 它是哪一种疾病。
    pub being: EntityId,
    /// 严重度，`1..=4`。
    pub kind: IllnessKind,
    /// 疾病开启的本地日。
    pub severity: u8,
    /// 疾病开始的那一天（本地日）。
    pub onset_day: u32,
}

/// 一次就诊。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MedicalVisit {
    /// 这次就诊的标识符，由提交它的事实序号推导而来。
    pub visit_id: u64,
    /// 被接诊的 being。
    pub patient: EntityId,
    /// 就诊所在聚落的设施档位，`1..=5`。
    pub level: u8,
    /// 这次就诊取得了什么结果。
    pub outcome: VisitOutcome,
    /// 被诊治疾病的严重度，`1..=4`。
    pub severity: u8,
    /// 就诊的本地日。
    pub day: u32,
    /// 病人上一次就诊；当这是账本窗口内的第一次时是 `0`。
    pub prev_visit: u64,
}

/// 一次死亡连锁：谁死了，以及它死去之处谁在哀悼。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cascade {
    /// 死去的 being。
    pub deceased: EntityId,
    /// 同一地点活着的 being，升序，上限为 [`MAX_MOURNERS`]。
    pub mourners: Vec<EntityId>,
}

impl EducationRecord {
    /// 把该记录编码为事实载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EDUCATION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.window.to_le_bytes());
        payload.push(self.ladder);
        payload.push(u8::from(self.promoted));
        payload.push(self.subject);
        payload
    }

    /// 解码一条事实；种类、长度或某个代码不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_EDUCATION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EDUCATION_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            window: u32::from_le_bytes(word4(payload, 16)),
            ladder: payload[20],
            promoted: payload[21] != 0,
            subject: payload[22],
        })
    }
}

impl Trauma {
    /// 把该记录编码为事实载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TRAUMA_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.start_day.to_le_bytes());
        payload.extend_from_slice(&self.end_day.to_le_bytes());
        payload
    }

    /// 解码一条事实；种类、长度或某个代码不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_TRAUMA {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != TRAUMA_LEN {
            return None;
        }
        let start_day = u32::from_le_bytes(word4(payload, 17));
        let end_day = u32::from_le_bytes(word4(payload, 21));
        if end_day < start_day {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: TraumaKind::from_code(payload[16])?,
            start_day,
            end_day,
        })
    }

    /// 该创伤在 `day` 当天是否仍未闭合。
    pub const fn is_open_at(&self, day: u32) -> bool {
        day < self.end_day
    }
}

impl Recovery {
    /// 把该记录编码为事实载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(RECOVERY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.family.code());
        payload.push(self.kind);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码两种康复种类之一的事实；种类或长度不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        let family = match event.kind().as_str() {
            EVENT_KIND_TRAUMA_RECOVERED => RecoveryFamily::Trauma,
            EVENT_KIND_ILLNESS_HEALED => RecoveryFamily::Illness,
            _ => return None,
        };
        let payload = event.payload().as_bytes();
        if payload.len() != RECOVERY_LEN {
            return None;
        }
        if RecoveryFamily::from_code(payload[16])? != family {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            family,
            kind: payload[17],
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

impl Illness {
    /// 把该记录编码为事实载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ILLNESS_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.push(self.severity);
        payload.extend_from_slice(&self.onset_day.to_le_bytes());
        payload
    }

    /// 解码一条事实；种类、长度或某个代码不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_ILLNESS {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != ILLNESS_LEN {
            return None;
        }
        let severity = payload[17];
        if !(1..=4).contains(&severity) {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: IllnessKind::from_code(payload[16])?,
            severity,
            onset_day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

impl MedicalVisit {
    /// 把该记录编码为事实载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(MEDICAL_LEN);
        payload.extend_from_slice(&self.visit_id.to_le_bytes());
        payload.extend_from_slice(&self.patient.raw().to_le_bytes());
        payload.push(self.level);
        payload.push(self.outcome.code());
        payload.push(self.severity);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.prev_visit.to_le_bytes());
        payload
    }

    /// 解码一条事实；种类、长度或某个代码不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_MEDICAL {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != MEDICAL_LEN {
            return None;
        }
        let level = payload[24];
        if !(MEDICAL_LEVEL_MIN..=MEDICAL_LEVEL_MAX).contains(&level) {
            return None;
        }
        let severity = payload[26];
        if !(1..=4).contains(&severity) {
            return None;
        }
        Some(Self {
            visit_id: u64::from_le_bytes(word(payload, 0)),
            patient: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            level,
            outcome: VisitOutcome::from_code(payload[25])?,
            severity,
            day: u32::from_le_bytes(word4(payload, 27)),
            prev_visit: u64::from_le_bytes(word(payload, 31)),
        })
    }
}

impl Cascade {
    /// 把该记录编码为事实载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mourners: Vec<EntityId> = self.mourners.iter().copied().take(MAX_MOURNERS).collect();
        let mut payload = Vec::with_capacity(CASCADE_HEADER_LEN + 16 * mourners.len());
        payload.extend_from_slice(&self.deceased.raw().to_le_bytes());
        payload.extend_from_slice(&(mourners.len() as u16).to_le_bytes());
        for mourner in &mourners {
            payload.extend_from_slice(&mourner.raw().to_le_bytes());
        }
        payload
    }

    /// 解码一条事实；种类、长度或计数不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CASCADE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() < CASCADE_HEADER_LEN || payload.len() > MAX_CASCADE_PAYLOAD_LEN {
            return None;
        }
        let count = usize::from(u16::from_le_bytes(word2(payload, 16)));
        if count > MAX_MOURNERS || payload.len() != CASCADE_HEADER_LEN + 16 * count {
            return None;
        }
        let mut mourners = Vec::with_capacity(count);
        for index in 0..count {
            let offset = CASCADE_HEADER_LEN + 16 * index;
            mourners.push(EntityId::from_raw(u128::from_le_bytes(block(payload, offset))).ok()?);
        }
        Some(Self {
            deceased: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            mourners,
        })
    }
}

/// 教育记录的事实种类。
///
/// # 错误
///
/// 种类字符串为空或过长时返回 [`world_domain::DomainError`]；该字符串是
/// 一个 `const`，所以这是契约检查，而不是运行期条件。
pub fn education_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_EDUCATION)
}

/// 创伤的事实种类。
///
/// # 错误
///
/// 见 [`education_kind`]。
pub fn trauma_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_TRAUMA)
}

/// 创伤闭合的事实种类。
///
/// # 错误
///
/// 见 [`education_kind`]。
pub fn trauma_recovered_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_TRAUMA_RECOVERED)
}

/// 疾病的事实种类。
///
/// # 错误
///
/// 见 [`education_kind`]。
pub fn illness_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_ILLNESS)
}

/// 疾病闭合的事实种类。
///
/// # 错误
///
/// 见 [`education_kind`]。
pub fn illness_healed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_ILLNESS_HEALED)
}

/// 就诊的事实种类。
///
/// # 错误
///
/// 见 [`education_kind`]。
pub fn medical_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_MEDICAL)
}

/// 死亡连锁的事实种类。
///
/// # 错误
///
/// 见 [`education_kind`]。
pub fn cascade_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_CASCADE)
}

/// 一个本地日持续多少个 tick，取自世界时钟。
///
/// 日长为零的时钟是损坏状态，会让这里的所有除法都失去定义，
/// 所以改用世界自己的规则日长，而不是在系统里恐慌
/// （JOB-0114：用规则值，而不是编译期常量）。
pub fn ticks_per_day(state: &WorldState) -> u64 {
    let day = u64::from(state.meta.clock.day_length_ticks);
    if day == 0 {
        return u64::from(state.rules.ticks_per_day);
    }
    day
}

/// 一个本地年持续多少个 tick，取自世界时钟。
pub fn ticks_per_year(state: &WorldState) -> u64 {
    let days = u64::from(state.meta.clock.days_per_year);
    let days = if days == 0 {
        u64::from(crate::state::DEFAULT_DAYS_PER_YEAR)
    } else {
        days
    };
    ticks_per_day(state).saturating_mul(days)
}

/// 一个 tick 落在哪一个本地日。
pub fn day_of(state: &WorldState, tick: Tick) -> u32 {
    let day = tick.get() / ticks_per_day(state);
    u32::try_from(day).unwrap_or(u32::MAX)
}

/// 一个 tick 落在哪一个学年窗口（一个本地年）。
pub fn school_window_of(state: &WorldState, tick: Tick) -> u32 {
    let window = tick.get() / ticks_per_year(state);
    u32::try_from(window).unwrap_or(u32::MAX)
}

/// 一个 tick 落在哪一个季节（一个本地年的四分之一）。
pub fn season_of(state: &WorldState, tick: Tick) -> u32 {
    let days = u64::from(crate::culture::day_of_year(state, tick));
    let year = crate::culture::days_per_year(state);
    if year == 0 {
        return 0;
    }
    u32::try_from((days.saturating_mul(4) / year).min(3)).unwrap_or(0)
}

/// 一条记录写在哪个学年窗口，单位本地年。
pub fn education_window(state: &WorldState, event: &world_domain::EventEnvelope) -> Option<u32> {
    let _ = state;
    EducationRecord::from_event(event).map(|record| record.window)
}

/// 由 `roll` 抽出的创伤持续多久，单位本地天。
///
/// 这个 `+ 1` 是承重的：没有它，最大值就取不到，区间顶端
/// 会是空的，这正是旧引擎 `rollInRange` 警告的那种陷阱。
pub fn roll_trauma_days(roll: u32) -> u32 {
    let span = TRAUMA_MAX_DAYS - TRAUMA_MIN_DAYS + 1;
    TRAUMA_MIN_DAYS + (roll % span)
}

/// 由 `roll` 抽出的疾病严重度，`1..=4`。
pub fn roll_illness_severity(roll: u32) -> u8 {
    let severity = 1 + (roll % 4);
    u8::try_from(severity).unwrap_or(4)
}

/// 以基点为单位的抽样在 `probability` 处是否会触发。
///
/// 严格低于：正好等于阈值时什么也不会发生，所以 30% 的概率仍是 30%。
pub const fn triggers(roll: i64, probability_bp: i64) -> bool {
    roll < probability_bp
}

/// 一个聚落的医疗设施档位，由它的食物容量推出。
///
/// 旧引擎读的是地点*类型*；本仓的 [`crate::state::Location`] 没有类型字段，所以由容量代表
/// 「这个地方有多大」：越大的地方越养得起好一点的大夫。结果钳在
/// [`MEDICAL_LEVEL_MIN`]`..=`[`MEDICAL_LEVEL_MAX`]。
///
/// # 1:1 重标（R10）
///
/// [`crate::state::Location::food_capacity`] 的含义从「两天产量」改成「一年产量」，
/// [`MEDICAL_LEVEL_GRAIN_STEP`] 同步乘 365（20,000 → 7,300,000 公斤），于是同一个地点
/// 的医疗档位与重标前逐点相同。
pub fn medical_level(food_capacity: world_domain::Grams) -> u8 {
    let capacity = food_capacity.get().max(0);
    let step = MEDICAL_LEVEL_GRAIN_STEP.max(1);
    let level = MEDICAL_LEVEL_MIN as i64 + capacity / step;
    let level = level.clamp(i64::from(MEDICAL_LEVEL_MIN), i64::from(MEDICAL_LEVEL_MAX));
    u8::try_from(level).unwrap_or(MEDICAL_LEVEL_MIN)
}

/// 一次就诊的失败率，单位基点：`(fail_base - level) * per_level`，并做钳制。
///
/// 这个钳制是刻意双向的。档位越高失败越*不可能*，而超出基础率的档位
/// 必须在零处取底，而不是回绕成大于一的概率。
pub fn medical_fail_bp(level: u8) -> i64 {
    let raw = (MEDICAL_FAIL_BASE_BP - i64::from(level) * MEDICAL_FAIL_PER_LEVEL_BP).max(0);
    raw.min(BasisPoints::SCALE)
}

/// 一次成功就诊恢复的健康值，单位健康点。
pub fn medical_restore(level: u8, jitter: u32) -> i64 {
    i64::from(level) * MEDICAL_RESTORE_PER_LEVEL + i64::from(jitter % MEDICAL_JITTER)
}

/// 一份 [`BasisPoints`] 精力读数对应的健康点，`0..=100`。
pub fn energy_health(energy: BasisPoints) -> i64 {
    i64::from(energy.get() / 100).clamp(0, 100)
}

/// 一个 being 是否处于低情绪：疲惫，或携带未闭合的创伤。
pub fn in_low_mood(energy: BasisPoints, open_traumas: usize) -> bool {
    open_traumas > 0 || i64::from(energy.get()) < LOW_MOOD_ENERGY_BP
}

/// 一个 being 是否有资格在 `window` 入学。
///
/// 旧引擎按年龄、生命阶段和死亡率设门槛；本仓的
/// [`crate::state::Being`] 没有这些字段，所以门槛是「活着且不疲惫」。
pub fn education_eligible(being: &crate::state::Being, energy_floor: i64) -> bool {
    being.alive && i64::from(being.energy.get()) >= energy_floor
}

/// 一个 being 所学的科目代码，来自 `0..5` 的抽样。
pub fn subject_of(roll: u32) -> u8 {
    u8::try_from(roll % 5).unwrap_or(0)
}

/// 一次升级达到的等级：不会低于 being 已经持有的等级。
pub const fn promote_ladder(current: u8, roll: u32) -> u8 {
    let candidate = 1 + (roll % (EDUCATION_LADDER_MAX as u32)) as u8;
    if candidate > current {
        candidate
    } else {
        current
    }
}

/// 一次就诊的稳定、与顺序无关的标识符。
///
/// 它的形状与 [`crate::information::message_id_for`] 相同：对提交序号和一个族标签做
/// 确定性哈希，于是一次就诊由写下它的事实来标识，而两条不同的事实
/// 在构造上永远不可能因序号而碰撞。
pub const fn visit_id_for(sequence: world_domain::EventSequence, patient: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= sequence.get() as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (patient.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4c49_4645;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 在 `now` 可见的生命周期事实。
///
/// 读取被限制在 [`LEDGER_WINDOW_YEARS`] 个本地年之内，且每个集合都有序：
/// being 与种类按 [`EntityId`]，记录按写下它们的事实的序号。
#[derive(Debug, Clone, Default)]
pub struct LifeLedger {
    /// 每个 being 的入学尝试，按提交顺序。
    pub education: BTreeMap<EntityId, Vec<EducationRecord>>,
    /// 每个 being 的每一次创伤，按提交顺序，无论是否闭合。
    pub traumas: BTreeMap<EntityId, Vec<Trauma>>,
    /// 每个 being 的每一次疾病，按提交顺序，无论是否闭合。
    pub illnesses: BTreeMap<EntityId, Vec<Illness>>,
    /// 每个病人的就诊记录，按提交顺序。
    pub visits: BTreeMap<EntityId, Vec<MedicalVisit>>,
    /// 哪些创伤/疾病的开启已被关闭，键为 `(being, family, kind)`。
    pub closed: BTreeSet<(EntityId, u8, u8)>,
    /// 哪些死亡已经有连锁事实。
    pub cascaded: BTreeSet<EntityId>,
}

impl LifeLedger {
    /// 一个 being 已达到的等级；从未入学时为 `0`。
    pub fn ladder(&self, being: EntityId) -> u8 {
        self.education
            .get(&being)
            .and_then(|records| records.last())
            .map_or(0, |record| record.ladder)
    }

    /// 该 being 是否已在 `window` 学年窗口入学。
    pub fn attended_in(&self, being: EntityId, window: u32) -> bool {
        self.education
            .get(&being)
            .is_some_and(|records| records.iter().any(|record| record.window == window))
    }

    /// 一个 being 在 `day` 当天仍未闭合的创伤，按提交顺序。
    pub fn open_traumas(&self, being: EntityId, day: u32) -> Vec<Trauma> {
        self.traumas
            .get(&being)
            .map(|records| {
                records
                    .iter()
                    .copied()
                    .filter(|trauma| {
                        trauma.is_open_at(day)
                            && !self.closed.contains(&(
                                being,
                                RecoveryFamily::Trauma.code(),
                                trauma.kind.code(),
                            ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 一个 being 在 `day` 当天仍未闭合的疾病，按提交顺序。
    pub fn open_illnesses(&self, being: EntityId, day: u32) -> Vec<Illness> {
        self.illnesses
            .get(&being)
            .map(|records| {
                records
                    .iter()
                    .copied()
                    .filter(|illness| {
                        day >= illness.onset_day
                            && !self.closed.contains(&(
                                being,
                                RecoveryFamily::Illness.code(),
                                illness.kind.code(),
                            ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 病人最近一次就诊；若在窗口内从未被接诊，则为 `None`。
    pub fn last_visit(&self, patient: EntityId) -> Option<MedicalVisit> {
        self.visits
            .get(&patient)
            .and_then(|records| records.last())
            .copied()
    }

    /// 该 being 是否已有连锁事实。
    pub fn has_cascade(&self, deceased: EntityId) -> bool {
        self.cascaded.contains(&deceased)
    }

    /// 账本持有的入学尝试数，供测试使用。
    pub fn education_count(&self) -> usize {
        self.education.values().map(Vec::len).sum()
    }
}

/// 从叙事日志中的事实重建账本。
///
/// 窗口从 `now` 往前 [`LEDGER_WINDOW_YEARS`] 个本地年开始；更早的事实
/// 在账本视野之外，这个取舍让每个 tick 的开销保持有界。
pub fn ledger(state: &WorldState, now: Tick) -> LifeLedger {
    let mut ledger = LifeLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(ticks_per_year(state)));
    for event in state
        .narrative
        .folded_events()
        .filter(|event| event.tick().get() >= window_start)
    {
        if let Some(record) = EducationRecord::from_event(event) {
            ledger
                .education
                .entry(record.being)
                .or_default()
                .push(record);
        } else if let Some(trauma) = Trauma::from_event(event) {
            ledger.traumas.entry(trauma.being).or_default().push(trauma);
        } else if let Some(illness) = Illness::from_event(event) {
            ledger
                .illnesses
                .entry(illness.being)
                .or_default()
                .push(illness);
        } else if let Some(visit) = MedicalVisit::from_event(event) {
            ledger.visits.entry(visit.patient).or_default().push(visit);
        } else if let Some(recovery) = Recovery::from_event(event) {
            ledger
                .closed
                .insert((recovery.being, recovery.family.code(), recovery.kind));
        } else if let Some(cascade) = Cascade::from_event(event) {
            ledger.cascaded.insert(cascade.deceased);
        }
    }
    ledger
}

/// 与 `subject` 同处一个地点的活着的 being，升序。
///
/// 这是死亡连锁的哀悼者集合，也是庆典的观众。它被限制在
/// `cap` 以内，这样一个拥挤的地方就不会让某个 tick 的变更集无界。
pub fn co_located_living(state: &WorldState, subject: EntityId, cap: usize) -> Vec<EntityId> {
    let Some(being) = state.society.beings.get(&subject) else {
        return Vec::new();
    };
    let location = being.location;
    state
        .society
        .beings
        .values()
        .filter(|other| other.id != subject && other.alive && other.location == location)
        .map(|other| other.id)
        .take(cap)
        .collect()
}

/// 当前 tick 的死亡事件，按提交顺序。
///
/// 死亡是需求（needs）系统本 tick 已经提交的事实；本模块对它作出反应，
/// 而不是凭空造一个。
pub fn deaths_this_tick(
    events: &[world_domain::EventEnvelope],
) -> Vec<&world_domain::EventEnvelope> {
    events
        .iter()
        .filter(|event| event.kind().as_str() == EVENT_KIND_DEATH)
        .collect()
}

/// 给定死者和它的哀悼者，一次连锁写入的载荷。
pub fn cascade_for(state: &WorldState, deceased: EntityId) -> Cascade {
    Cascade {
        deceased,
        mourners: co_located_living(state, deceased, MAX_MOURNERS),
    }
}

/// 从载荷中读出一个 8 字节小端字。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// 从载荷中读出一个 4 字节小端字。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从载荷中读出一个 2 字节小端字。
fn word2(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// 从载荷中读出一个 16 字节标识符。
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

/// 本模块的事实以哪个行为者（actor）身份提交。放在这里是为了让测试构造出
/// 与应用方相同的事件信封（envelope）。
pub const fn actor(system: world_domain::SystemId) -> EventActor {
    EventActor::System(system)
}

/// 压下一个未使用导入的警告，同时让这个再导出（re-export）对下游模块保持诚实。
const _: fn(EntityId) -> u128 = EntityId::raw;

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventEnvelope, EventId, EventSequence, Payload, SystemId, WorldId,
    };

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind id"),
            EventActor::System(SystemId::new(22)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn an_education_record_round_trips_through_its_payload() {
        let record = EducationRecord {
            being: id(EntityKind::Being, 7),
            window: 3,
            ladder: 4,
            promoted: true,
            subject: 2,
        };
        let event = envelope(EVENT_KIND_EDUCATION, 1, record.being, record.to_payload());
        assert_eq!(EducationRecord::from_event(&event), Some(record));
    }

    #[test]
    fn an_education_record_of_the_wrong_kind_is_rejected() {
        let record = EducationRecord {
            being: id(EntityKind::Being, 7),
            window: 0,
            ladder: 0,
            promoted: false,
            subject: 0,
        };
        let event = envelope(EVENT_KIND_ILLNESS, 1, record.being, record.to_payload());
        assert_eq!(EducationRecord::from_event(&event), None);
    }

    #[test]
    fn a_truncated_payload_is_rejected_rather_than_guessed() {
        let event = envelope(EVENT_KIND_TRAUMA, 1, id(EntityKind::Being, 1), vec![0u8; 3]);
        assert_eq!(Trauma::from_event(&event), None);
    }

    #[test]
    fn an_unknown_trauma_code_is_rejected() {
        let mut payload = Trauma {
            being: id(EntityKind::Being, 1),
            kind: TraumaKind::Grief,
            start_day: 10,
            end_day: 20,
        }
        .to_payload();
        payload[16] = 9;
        let event = envelope(EVENT_KIND_TRAUMA, 1, id(EntityKind::Being, 1), payload);
        assert_eq!(Trauma::from_event(&event), None);
    }

    #[test]
    fn a_recovery_round_trips_under_both_fact_kinds() {
        let being = id(EntityKind::Being, 2);
        let trauma = Recovery {
            being,
            family: RecoveryFamily::Trauma,
            kind: TraumaKind::Grief.code(),
            day: 40,
        };
        let event = envelope(EVENT_KIND_TRAUMA_RECOVERED, 1, being, trauma.to_payload());
        assert_eq!(Recovery::from_event(&event), Some(trauma));

        let illness = Recovery {
            being,
            family: RecoveryFamily::Illness,
            kind: IllnessKind::Frenzy.code(),
            day: 41,
        };
        let event = envelope(EVENT_KIND_ILLNESS_HEALED, 2, being, illness.to_payload());
        assert_eq!(Recovery::from_event(&event), Some(illness));
    }

    #[test]
    fn a_recovery_whose_family_disagrees_with_its_fact_kind_is_rejected() {
        let being = id(EntityKind::Being, 2);
        let recovery = Recovery {
            being,
            family: RecoveryFamily::Trauma,
            kind: TraumaKind::Fear.code(),
            day: 40,
        };
        // 载荷声称是创伤，事实种类 声称是疾病：两者谁都不能静默胜出。
        let event = envelope(EVENT_KIND_ILLNESS_HEALED, 1, being, recovery.to_payload());
        assert_eq!(Recovery::from_event(&event), None);

        let mut payload = recovery.to_payload();
        payload[16] = 7;
        let event = envelope(EVENT_KIND_TRAUMA_RECOVERED, 2, being, payload);
        assert_eq!(Recovery::from_event(&event), None);
    }

    #[test]
    fn a_closed_trauma_does_not_close_an_illness_of_the_same_code() {
        let being = id(EntityKind::Being, 3);
        let mut ledger = LifeLedger::default();
        ledger.traumas.insert(
            being,
            vec![Trauma {
                being,
                kind: TraumaKind::Grief,
                start_day: 0,
                end_day: 30,
            }],
        );
        ledger.illnesses.insert(
            being,
            vec![Illness {
                being,
                kind: IllnessKind::Frenzy,
                severity: 2,
                onset_day: 5,
            }],
        );
        // 两种种类携带的代码都是 0。关闭创伤必须让疾病保持开启。
        ledger
            .closed
            .insert((being, RecoveryFamily::Trauma.code(), 0));
        assert!(ledger.open_traumas(being, 10).is_empty());
        assert_eq!(ledger.open_illnesses(being, 10).len(), 1);

        // 反过来也一样。
        let mut ledger = LifeLedger::default();
        ledger.traumas.insert(
            being,
            vec![Trauma {
                being,
                kind: TraumaKind::Grief,
                start_day: 0,
                end_day: 30,
            }],
        );
        ledger.illnesses.insert(
            being,
            vec![Illness {
                being,
                kind: IllnessKind::Frenzy,
                severity: 2,
                onset_day: 5,
            }],
        );
        ledger
            .closed
            .insert((being, RecoveryFamily::Illness.code(), 0));
        assert_eq!(ledger.open_traumas(being, 10).len(), 1);
        assert!(ledger.open_illnesses(being, 10).is_empty());
    }

    #[test]
    fn a_trauma_that_ends_before_it_starts_is_rejected() {
        let mut payload = Trauma {
            being: id(EntityKind::Being, 1),
            kind: TraumaKind::Fear,
            start_day: 20,
            end_day: 20,
        }
        .to_payload();
        payload[21..25].copy_from_slice(&10u32.to_le_bytes());
        let event = envelope(EVENT_KIND_TRAUMA, 1, id(EntityKind::Being, 1), payload);
        assert_eq!(Trauma::from_event(&event), None);
    }

    #[test]
    fn a_medical_visit_round_trips_and_chains() {
        let visit = MedicalVisit {
            visit_id: 11,
            patient: id(EntityKind::Being, 3),
            level: 4,
            outcome: VisitOutcome::Cured,
            severity: 2,
            day: 40,
            prev_visit: 9,
        };
        let event = envelope(EVENT_KIND_MEDICAL, 1, visit.patient, visit.to_payload());
        assert_eq!(MedicalVisit::from_event(&event), Some(visit));
    }

    #[test]
    fn a_medical_visit_outside_the_level_range_is_rejected() {
        let mut payload = MedicalVisit {
            visit_id: 1,
            patient: id(EntityKind::Being, 3),
            level: 5,
            outcome: VisitOutcome::Failed,
            severity: 1,
            day: 1,
            prev_visit: 0,
        }
        .to_payload();
        payload[24] = 0;
        let event = envelope(EVENT_KIND_MEDICAL, 1, id(EntityKind::Being, 3), payload);
        assert_eq!(MedicalVisit::from_event(&event), None);
    }

    #[test]
    fn a_cascade_round_trips_with_its_mourners() {
        let cascade = Cascade {
            deceased: id(EntityKind::Being, 1),
            mourners: vec![id(EntityKind::Being, 2), id(EntityKind::Being, 3)],
        };
        let event = envelope(
            EVENT_KIND_CASCADE,
            1,
            cascade.deceased,
            cascade.to_payload(),
        );
        assert_eq!(Cascade::from_event(&event), Some(cascade));
    }

    #[test]
    fn a_cascade_that_promises_more_mourners_than_it_carries_is_rejected() {
        let cascade = Cascade {
            deceased: id(EntityKind::Being, 1),
            mourners: vec![id(EntityKind::Being, 2)],
        };
        let mut payload = cascade.to_payload();
        payload[16..18].copy_from_slice(&3u16.to_le_bytes());
        let event = envelope(EVENT_KIND_CASCADE, 1, cascade.deceased, payload);
        assert_eq!(Cascade::from_event(&event), None);
    }

    #[test]
    fn every_closed_code_set_round_trips_and_rejects_the_sentinel() {
        for code in 0..=3 {
            assert_eq!(Cause::from_code(code).map(Cause::code), Some(code));
        }
        assert_eq!(Cause::from_code(4), None);
        for code in 0..=2 {
            assert_eq!(
                TraumaKind::from_code(code).map(TraumaKind::code),
                Some(code)
            );
            assert_eq!(
                IllnessKind::from_code(code).map(IllnessKind::code),
                Some(code)
            );
        }
        assert_eq!(TraumaKind::from_code(3), None);
        assert_eq!(IllnessKind::from_code(3), None);
        for code in 0..=1 {
            assert_eq!(
                VisitOutcome::from_code(code).map(VisitOutcome::code),
                Some(code)
            );
        }
        assert_eq!(VisitOutcome::from_code(2), None);
    }

    #[test]
    fn the_trauma_range_reaches_both_ends() {
        assert_eq!(roll_trauma_days(0), TRAUMA_MIN_DAYS);
        assert_eq!(
            roll_trauma_days(TRAUMA_MAX_DAYS - TRAUMA_MIN_DAYS),
            TRAUMA_MAX_DAYS
        );
        for roll in 0..1_000u32 {
            let days = roll_trauma_days(roll);
            assert!((TRAUMA_MIN_DAYS..=TRAUMA_MAX_DAYS).contains(&days));
        }
    }

    #[test]
    fn the_severity_range_reaches_both_ends() {
        assert_eq!(roll_illness_severity(0), 1);
        assert_eq!(roll_illness_severity(3), 4);
        for roll in 0..1_000u32 {
            assert!((1..=4).contains(&roll_illness_severity(roll)));
        }
    }

    #[test]
    fn a_roll_exactly_at_the_threshold_does_not_trigger() {
        assert!(triggers(2_999, EDUCATION_PROBABILITY_BP));
        assert!(!triggers(3_000, EDUCATION_PROBABILITY_BP));
    }

    #[test]
    fn the_medical_failure_rate_falls_with_the_facility_and_floors_at_zero() {
        assert_eq!(medical_fail_bp(1), 5_000);
        assert_eq!(medical_fail_bp(5), 1_000);
        assert_eq!(medical_fail_bp(MEDICAL_LEVEL_MAX), 1_000);
        for level in MEDICAL_LEVEL_MIN..=MEDICAL_LEVEL_MAX {
            let rate = medical_fail_bp(level);
            assert!(rate >= 0);
            assert!(rate <= BasisPoints::SCALE);
        }
        assert!(medical_fail_bp(5) < medical_fail_bp(1));
    }

    #[test]
    fn the_facility_level_saturates_at_both_ends() {
        assert_eq!(
            medical_level(world_domain::Grams::new(0)),
            MEDICAL_LEVEL_MIN
        );
        assert_eq!(
            medical_level(world_domain::Grams::new(MEDICAL_LEVEL_GRAIN_STEP * 100)),
            MEDICAL_LEVEL_MAX
        );
    }

    #[test]
    fn the_education_ladder_never_falls() {
        let mut current = 0u8;
        for roll in 0..200u32 {
            let next = promote_ladder(current, roll);
            assert!(next >= current, "the ladder fell from {current} to {next}");
            current = next;
        }
        assert_eq!(promote_ladder(5, 0), 5);
    }

    #[test]
    fn a_visit_id_is_stable_and_distinguishes_sequences() {
        let patient = id(EntityKind::Being, 3);
        let first = visit_id_for(EventSequence::new(1), patient);
        let second = visit_id_for(EventSequence::new(2), patient);
        assert_eq!(first, visit_id_for(EventSequence::new(1), patient));
        assert_ne!(first, second);
        assert_ne!(first, 0);
    }
}
