//! 战争、战役、伤亡与和平：[`crate::systems::war_system`] 背后的事实层
//! (CAP-068).
//!
//! # 移植自旧引擎
//!
//! `military/WarEngine.ts` 持有一个 `activeWars` 数组，每场战争每个游戏日掷一次战役
//! （`BATTLE_TRIGGER_PROB = 0.3`），按双方实力之和给战争定级
//! （总计 `>= 140`、`>= 80` 为有限战争，否则为边境冲突），掷出两个强度
//! `0.7..=1.3`，让 `power` 变动 `+2..5` / `-5..15`，杀死双方士兵 NPC 的 10–20%，
//! 给败方的地点 30% 的易手概率，让长期战争走向和谈
//! （`WAR_FATIGUE_MIN_DAYS = 30`、`WAR_FATIGUE_PEACE_PROB = 0.08`），并把每一步都
//! `recordNarrative`.
//!
//! # 本移植保留了什么，又不得不舍弃什么
//!
//! 保留：按日触发、三档强度、掷出的强度、伤亡
//! 概率、战争疲劳带来的和平，以及两条记录（一场战争与一场战役），采用定宽
//! payloads.
//!
//! 舍弃之处均写明理由，而非凭空编造：
//!
//! * **作为字段的 `power`。** 不存在 `faction.power`。实力地位是
//!   [`crate::politics::power_score`]，因此战争强度是两个推导出的实力地位之和
//!   （[`crate::military::combined_power`]），战役的强度则是
//!   [`crate::military::army_strength`]。战役之后不会调整 `power`——那需要一个新的
//!   field.
//! * **`controlledByFaction`。** [`crate::state::Location`] 没有归属，因此 `TERRITORY_CHANGE_PROB`
//!   无处可写。围城被记录为该地点上 `siege: true` 的一场战役及其
//!   结果，这才是读者能据以行动的东西。
//! * **`loc.population` 的战争损失。** 人口即 [`crate::state::Society::beings`]，因此一场战役
//!   杀死具名的 being（败方阵营中 id 最小者，最多
//!   [`crate::military::MAX_CASUALTIES_PER_BATTLE`]），而不是去缩放一个数字。死者由
//!   [`crate::change::Mutation::SetBeingAlive`] 杀死，并获得各自的 `being.died` 事实，因此
//!   tick 摘要中的死亡数仍与存活数一致。
//! * **`military.totalStrength`。** [`crate::military::army_strength`] 即人口普查数乘以
//!   该世界的装备水平。
//!
//! # fold 承载的两条不变量
//!
//! * **战争的一对阵营是有序的。** [`crate::military::pair_key`] 把较小的标识符放在前面，因此
//!   “这两者之间是否存在战争”只需一次查询，宣战也不会以
//!   两种写法重复作出。
//! * **战役必须先有战争。** [`WarLedger::is_at_war`] 把关每一次战役写入，因此没有
//!   存活战争的战役事实无法 fold 进历史——[`Battle::from_event`] 无法证明它，
//!   但系统也产生不了它。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 [`std::collections::HashMap`]。阵营对按 `(low, high)` 顺序遍历，
//! 每个循环都有上界，每次掷骰都来自所属系统的流，以该对中
//! 较小的标识符为键。

use std::collections::BTreeMap;

use world_domain::{EntityId, EventEnvelope};

use crate::military::{half, pairing_at, word4};
use crate::state::WorldState;

/// 事实类型：两个阵营处于战争状态。
pub const EVENT_KIND_WAR: &str = "military.war";
/// 事实类型：发生过一场战役。
pub const EVENT_KIND_BATTLE: &str = "military.battle";
/// 事实类型：一场战争结束了。
pub const EVENT_KIND_PEACE: &str = "military.peace";

/// `military.war` payload 布局：`pair.low(16) pair.high(16) day(4) cause(1) = 37`。
pub const WAR_LEN: usize = 16 + 16 + 4 + 1;

/// `military.battle` payload 布局：
/// `pair.low(16) pair.high(16) day(4) intensity(1) winner(1) siege(1) attacker(4) defender(4) casualties(1) = 48`.
pub const BATTLE_LEN: usize = 16 + 16 + 4 + 1 + 1 + 1 + 4 + 4 + 1;

/// `military.peace` payload 布局：`pair.low(16) pair.high(16) day(4) days(2) = 38`。
pub const PEACE_LEN: usize = 16 + 16 + 4 + 2;

/// 一场进行中的战争在一个游戏日打一仗的概率，以 basis points 计（`3_000` = 30%）。
pub const BATTLE_TRIGGER_PROBABILITY_BP: i32 = 3_000;

/// 合计实力地位达到或高于此值时，战争为全面战争（旧引擎中为 `140`）。
pub const TOTAL_WAR_THRESHOLD: u16 = 140;

/// 合计实力地位达到或高于此值时，战争为有限战争（旧引擎中为 `80`）。
pub const LIMITED_WAR_THRESHOLD: u16 = 80;

/// 战争超过这么多本地日后，可能以和谈结束。
pub const WAR_FATIGUE_MIN_DAYS: u32 = 30;

/// 疲惫的战争每日以和平结束的概率，以 basis points 计（`800` = 8%）。
pub const WAR_FATIGUE_PEACE_PROBABILITY_BP: i32 = 800;

/// 士兵死亡概率区间，以 basis points 计（`1_000..=2_000` = 10–20%）。
pub const SOLDIER_DEATH_PROBABILITY_MIN_BP: i32 = 1_000;

/// 士兵死亡概率区间的上限。
pub const SOLDIER_DEATH_PROBABILITY_MAX_BP: i32 = 2_000;

/// 发起围城所需的攻守强度比（旧引擎中为 `1.5`）。
pub const SIEGE_ATTACKER_RATIO_BP: i32 = 15_000;

/// 宣战的事实类型。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_WAR`]。
pub fn war_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_WAR)
}

/// 战役的事实类型。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_BATTLE`]。
pub fn battle_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_BATTLE)
}

/// 和平的事实类型。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_PEACE`]。
pub fn peace_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_PEACE)
}

/// 一个阵营实际出战的份额，以 basis points 计：十分之一。
///
/// 旧引擎把 `soldier` NPC 与人口分列，并杀死其中 10–20% 的
/// *士兵*。本世界没有士兵，因此同样的意图表达为阵营成员的
/// 一个份额：十分之一出战，其中一部分死亡。没有这个份额，
/// 两个各两百人的阵营之间的一场战役会杀死近百个 being，这从来不是
/// “士兵 NPC 的 10–20%”的意思。
pub const FIELDED_SHARE_BP: i32 = 1_000;

/// 一个阵营继续作战所需的最少存活成员数。
///
/// 只剩一名成员的家族无法拉起军队，因此它所参与的战争以和平结束。这是
/// 本移植中唯一不依赖 `power` 字段的战争终结方式：人口普查就是军队，而
/// 普查数为一时并不算军队。
pub const WAR_MIN_MEMBERS: u32 = 2;

/// 一场战役杀死多少 being，取决于败方人口普查数、其强度与掷出的份额。
///
/// 三个因子，与旧引擎完全一致：出战的十分之一
/// （[`FIELDED_SHARE_BP`]）、强度倍率（[`WarIntensity::casualty_scale_bp`]），以及
/// 掷出的 10–20% 死亡率。折算后为零的战役仍会杀死一个 being——
/// 没有伤亡的战役不是战役，而是阅兵——并且任何战役杀死的数量不得超过
/// [`crate::military::MAX_CASUALTIES_PER_BATTLE`]，这正是防止一个下午就清空
/// world.
#[must_use]
pub fn casualties_for(members: u32, scale_bp: i32, share_bp: i32) -> u8 {
    if members == 0 {
        return 0;
    }
    let fielded =
        u64::from(members).saturating_mul(u64::try_from(FIELDED_SHARE_BP).unwrap_or(1_000));
    let scale = u64::try_from(scale_bp.max(0)).unwrap_or(0);
    let share = u64::try_from(share_bp.max(0)).unwrap_or(0);
    let raw = fielded.saturating_mul(scale).saturating_mul(share) / 1_000_000_000_000u64;
    let killed = raw
        .max(1)
        .min(crate::military::MAX_CASUALTIES_PER_BATTLE as u64);
    u8::try_from(killed).unwrap_or(1)
}

/// 战争为何开始。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarCause {
    /// 双方除相邻之外别无理由——旧引擎的默认值。
    #[default]
    Border = 0,
    /// 一方的实力地位增长超出了另一方的容忍。
    Ambition = 1,
    /// 双方在关系曲线上本已敌对。
    Grievance = 2,
    /// 一个覆灭的王朝留下了有待结束战争的继承者。
    Succession = 3,
}

impl WarCause {
    /// 全部成因，按编码顺序。
    pub const ALL: [Self; 4] = [
        Self::Border,
        Self::Ambition,
        Self::Grievance,
        Self::Succession,
    ];

    /// 稳定的数字编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 编码对应的成因；若该编码不属于这四种则返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Border),
            1 => Some(Self::Ambition),
            2 => Some(Self::Grievance),
            3 => Some(Self::Succession),
            _ => None,
        }
    }

    /// 稳定的文本名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Border => "border",
            Self::Ambition => "ambition",
            Self::Grievance => "grievance",
            Self::Succession => "succession",
        }
    }
}

/// 战争的激烈程度：旧引擎按合计实力划分的三档。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarIntensity {
    /// 合计八十分以下：边境上的一场冲突。
    #[default]
    Border = 0,
    /// 八十分及以上：一场区域战争。
    Limited = 1,
    /// 一百四十分及以上：双方倾其所有。
    Total = 2,
}

impl WarIntensity {
    /// 全部强度，按编码顺序。
    pub const ALL: [Self; 3] = [Self::Border, Self::Limited, Self::Total];

    /// 稳定的数字编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 编码对应的强度；若该编码不属于这三种则返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Border),
            1 => Some(Self::Limited),
            2 => Some(Self::Total),
            _ => None,
        }
    }

    /// 稳定的文本名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Border => "border",
            Self::Limited => "limited",
            Self::Total => "total",
        }
    }

    /// 合计实力地位的档位：旧 `classifyWarIntensity` 规则，原样不变。
    #[must_use]
    pub const fn of(combined: u16) -> Self {
        if combined >= TOTAL_WAR_THRESHOLD {
            Self::Total
        } else if combined >= LIMITED_WAR_THRESHOLD {
            Self::Limited
        } else {
            Self::Border
        }
    }

    /// 伤亡倍率，以 `BP_SCALE` 的比例表示：0.6 / 1.0 / 1.5，均为整数。
    #[must_use]
    pub const fn casualty_scale_bp(self) -> i32 {
        match self {
            Self::Border => 6_000,
            Self::Limited => 10_000,
            Self::Total => 15_000,
        }
    }
}

/// 一场战争的两个阵营，按标识符 `(lower, higher)` 顺序排列。
pub type WarPair = (EntityId, EntityId);

/// 一场尚未结束的战争的宣战记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct War {
    /// 按标识符顺序排列的阵营对。
    pub pair: WarPair,
    /// 战争开始的本地日。
    pub day: u32,
    /// 它为何开始。
    pub cause: WarCause,
}

impl War {
    /// 把宣战记录编码为其定宽 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WAR_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.cause.code());
        payload
    }

    /// 从已提交事实解码宣战记录；若不是则返回 `None`。
    ///
    /// 拒绝自配对、非阵营标识符、未知成因以及长度错误的
    /// payload：一个阵营与自身之间的战争不是战争，无法 fold 的
    /// 事实也绝不能进入 fold。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !crate::military::event_matches(event, EVENT_KIND_WAR, WAR_LEN) {
            return None;
        }
        let pair = pairing_at(event.payload().as_bytes(), 0)?;
        let day = u32::from_le_bytes(word4(event.payload().as_bytes(), 32));
        let cause = WarCause::from_code(event.payload().as_bytes()[36])?;
        Some(Self { pair, day, cause })
    }

    /// 该战争是否涉及 `faction`。
    #[must_use]
    pub fn involves(&self, faction: EntityId) -> bool {
        self.pair.0 == faction || self.pair.1 == faction
    }
}

/// 两个阵营之间打过的一场战役。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battle {
    /// 按标识符顺序排列的阵营对。
    pub pair: WarPair,
    /// 战役发生的本地日。
    pub day: u32,
    /// 战斗的激烈程度。
    pub intensity: WarIntensity,
    /// 标识符较小的阵营是否获胜。
    pub low_won: bool,
    /// 这场战斗是否是对设防地点的进攻。
    pub siege: bool,
    /// 攻方掷出的强度。
    pub attacker: u32,
    /// 守方掷出的强度。
    pub defender: u32,
    /// 战役杀死了多少 being。
    pub casualties: u8,
}

impl Battle {
    /// 把战役编码为其定宽 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BATTLE_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.intensity.code());
        payload.push(u8::from(self.low_won));
        payload.push(u8::from(self.siege));
        payload.extend_from_slice(&self.attacker.to_le_bytes());
        payload.extend_from_slice(&self.defender.to_le_bytes());
        payload.push(self.casualties);
        payload
    }

    /// 从已提交事实解码战役；若不是则返回 `None`。
    ///
    /// 拒绝自配对、未知强度、既非 `0` 也非 `1` 的标志位，以及
    /// 超出 `0..=255` 的伤亡计数——字节本身无法表达——还有长度错误的 payload。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !crate::military::event_matches(event, EVENT_KIND_BATTLE, BATTLE_LEN) {
            return None;
        }
        let bytes = event.payload().as_bytes();
        let pair = pairing_at(bytes, 0)?;
        let day = u32::from_le_bytes(word4(bytes, 32));
        let intensity = WarIntensity::from_code(bytes[36])?;
        let low_won = flag(bytes[37])?;
        let siege = flag(bytes[38])?;
        let attacker = u32::from_le_bytes(word4(bytes, 39));
        let defender = u32::from_le_bytes(word4(bytes, 43));
        let casualties = bytes[47];
        Some(Self {
            pair,
            day,
            intensity,
            low_won,
            siege,
            attacker,
            defender,
            casualties,
        })
    }

    /// 获胜的阵营。
    #[must_use]
    pub fn winner(&self) -> EntityId {
        if self.low_won {
            self.pair.0
        } else {
            self.pair.1
        }
    }

    /// 落败的阵营。
    #[must_use]
    pub fn loser(&self) -> EntityId {
        if self.low_won {
            self.pair.1
        } else {
            self.pair.0
        }
    }

    /// 这次失败是否具有压倒性：败方投入的不到胜方的一半。
    ///
    /// 这是旧引擎的 `isCataclysmic`，之所以重述，是因为原版拿败方的
    /// *剩余*实力与其损失相比，因而永远跨不过一半。这里没有士兵
    /// 计数，所以比例取两次掷出的强度之比：败方
    /// 败方带来的不足胜方带来的一半即为溃败，而双方势均力敌的战役则不是，
    /// 无论最终伤亡数如何。
    #[must_use]
    pub fn is_cataclysmic(&self) -> bool {
        let (winner, loser) = if self.low_won {
            (self.attacker, self.defender)
        } else {
            (self.defender, self.attacker)
        };
        if loser == 0 {
            return false;
        }
        u64::from(loser).saturating_mul(2) < u64::from(winner)
    }
}

/// 一场战争的结束。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peace {
    /// 按标识符顺序排列的阵营对。
    pub pair: WarPair,
    /// 战争结束的本地日。
    pub day: u32,
    /// 战争持续了多少本地日。
    pub days: u16,
}

impl Peace {
    /// 把战争的结束编码为其定宽 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(PEACE_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.days.to_le_bytes());
        payload
    }

    /// 从已提交事实解码战争的结束；若不是则返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !crate::military::event_matches(event, EVENT_KIND_PEACE, PEACE_LEN) {
            return None;
        }
        let bytes = event.payload().as_bytes();
        let pair = pairing_at(bytes, 0)?;
        let day = u32::from_le_bytes(word4(bytes, 32));
        let days = u16::from_le_bytes(half(bytes, 36));
        Some(Self { pair, day, days })
    }
}

/// 把 `0`/`1` 字节解码为标志位，拒绝任何其他取值。
fn flag(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// 一个账本保留多少条存活战争事实。已结束的战争按此长度保留其历史。
pub const MAX_WARS: usize = 64;

/// 一个账本保留多少条战役事实，最新在前。
pub const MAX_BATTLES: usize = 512;

/// 一个账本保留多少条和平事实，最新在前。
pub const MAX_PEACES: usize = 128;

/// 从已提交日志 fold 出的战争、战役与和平。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarLedger {
    wars: Vec<War>,
    battles: Vec<Battle>,
    peaces: Vec<Peace>,
    /// 所有已宣战过的阵营对，无论是否已经结束。
    declared: BTreeMap<WarPair, u32>,
}

impl WarLedger {
    /// 全部进行中的战争，按宣战顺序排列。
    #[must_use]
    pub fn wars(&self) -> &[War] {
        &self.wars
    }

    /// 日志仍保留的全部战役，最新的在最后。
    #[must_use]
    pub fn battles(&self) -> &[Battle] {
        &self.battles
    }

    /// 日志仍保留的全部和平，最新的在最后。
    #[must_use]
    pub fn peaces(&self) -> &[Peace] {
        &self.peaces
    }

    /// 该阵营对今天是否处于战争状态。
    #[must_use]
    pub fn is_at_war(&self, low: EntityId, high: EntityId) -> bool {
        let pair = crate::military::pair_key(low, high);
        self.wars.iter().any(|war| war.pair == pair)
    }

    /// 该阵营对之间进行中的战争（若有）。
    #[must_use]
    pub fn war_between(&self, low: EntityId, high: EntityId) -> Option<&War> {
        let pair = crate::military::pair_key(low, high);
        self.wars.iter().find(|war| war.pair == pair)
    }

    /// 一个阵营正在进行的全部战争，按宣战顺序排列。
    #[must_use]
    pub fn wars_of(&self, faction: EntityId) -> Vec<&War> {
        self.wars
            .iter()
            .filter(|war| war.involves(faction))
            .collect()
    }

    /// 该阵营对是否曾经宣战过。
    #[must_use]
    pub fn ever_declared(&self, low: EntityId, high: EntityId) -> bool {
        self.declared
            .contains_key(&crate::military::pair_key(low, high))
    }

    /// 该阵营对首次宣战的日期（若曾有）。
    #[must_use]
    pub fn first_declaration_day(&self, low: EntityId, high: EntityId) -> Option<u32> {
        self.declared
            .get(&crate::military::pair_key(low, high))
            .copied()
    }

    /// 该阵营自 `since_day`（含）以来赢得的战役。
    #[must_use]
    pub fn victories_of(&self, faction: EntityId, since_day: u32) -> usize {
        self.battles
            .iter()
            .filter(|battle| battle.day >= since_day && battle.winner() == faction)
            .count()
    }

    /// 该阵营自 `since_day`（含）以来输掉的战役。
    #[must_use]
    pub fn defeats_of(&self, faction: EntityId, since_day: u32) -> usize {
        self.battles
            .iter()
            .filter(|battle| battle.day >= since_day && battle.loser() == faction)
            .count()
    }

    /// 该阵营自 `since_day`（含）以来在战役中损失了多少 being。
    #[must_use]
    pub fn casualties_of(&self, faction: EntityId, since_day: u32) -> u32 {
        self.battles
            .iter()
            .filter(|battle| battle.day >= since_day && battle.loser() == faction)
            .map(|battle| u32::from(battle.casualties))
            .sum()
    }

    /// 该阵营参与过多少次围城。
    #[must_use]
    pub fn sieges(&self) -> usize {
        self.battles.iter().filter(|battle| battle.siege).count()
    }

    /// 从已提交日志 fold 出该账本。
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        let mut ledger = Self::default();
        for event in state.narrative.folded_events() {
            if let Some(war) = War::from_event(event) {
                ledger.declared.entry(war.pair).or_insert(war.day);
                ledger.push_war(war);
            } else if let Some(battle) = Battle::from_event(event) {
                ledger.push_battle(battle);
            } else if let Some(peace) = Peace::from_event(event) {
                ledger.push_peace(peace);
            }
        }
        ledger
    }

    fn push_war(&mut self, war: War) {
        self.wars.retain(|existing| existing.pair != war.pair);
        self.wars.push(war);
        if self.wars.len() > MAX_WARS {
            self.wars.remove(0);
        }
    }

    fn push_battle(&mut self, battle: Battle) {
        self.battles.push(battle);
        if self.battles.len() > MAX_BATTLES {
            self.battles.remove(0);
        }
    }

    fn push_peace(&mut self, peace: Peace) {
        self.wars.retain(|war| war.pair != peace.pair);
        self.peaces.push(peace);
        if self.peaces.len() > MAX_PEACES {
            self.peaces.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    use crate::military::pair_key;

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("test faction")
    }

    fn subject() -> EntityId {
        EntityId::from_parts(EntityKind::Region, 1).expect("test region")
    }

    fn envelope(kind: &str, sequence: u32, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(31)),
            subject(),
            Payload::new(payload),
            None,
        )
    }

    fn war_of(low: u128, high: u128, day: u32, cause: WarCause) -> War {
        War {
            pair: pair_key(faction(low), faction(high)),
            day,
            cause,
        }
    }

    #[test]
    fn every_cause_round_trips_through_its_code() {
        for cause in WarCause::ALL {
            assert_eq!(WarCause::from_code(cause.code()), Some(cause));
            assert!(!cause.as_str().is_empty());
        }
        assert_eq!(WarCause::from_code(4), None);
    }

    #[test]
    fn the_intensity_grades_are_the_old_thresholds() {
        assert_eq!(WarIntensity::of(0), WarIntensity::Border);
        assert_eq!(WarIntensity::of(79), WarIntensity::Border);
        assert_eq!(WarIntensity::of(80), WarIntensity::Limited);
        assert_eq!(WarIntensity::of(139), WarIntensity::Limited);
        assert_eq!(WarIntensity::of(140), WarIntensity::Total);
        assert_eq!(WarIntensity::Border.casualty_scale_bp(), 6_000);
        assert_eq!(WarIntensity::Limited.casualty_scale_bp(), 10_000);
        assert_eq!(WarIntensity::Total.casualty_scale_bp(), 15_000);
    }

    #[test]
    fn a_war_declaration_round_trips_and_refuses_a_self_pair() {
        let war = war_of(1, 2, 40, WarCause::Grievance);
        let payload = war.to_payload();
        assert_eq!(payload.len(), WAR_LEN);
        let event = envelope(EVENT_KIND_WAR, 1, payload);
        assert_eq!(War::from_event(&event), Some(war));
        assert!(war.involves(faction(1)));
        assert!(!war.involves(faction(3)));

        // 一个阵营不能对自己宣战。
        let mut same = war.to_payload();
        let low = same[0..16].to_vec();
        same[16..32].copy_from_slice(&low);
        let event = envelope(EVENT_KIND_WAR, 2, same);
        assert_eq!(War::from_event(&event), None);
    }

    #[test]
    fn a_battle_round_trips_and_names_its_winner_from_the_flag() {
        let pair = pair_key(faction(1), faction(2));
        let battle = Battle {
            pair,
            day: 41,
            intensity: WarIntensity::Total,
            low_won: true,
            siege: false,
            attacker: 700,
            defender: 300,
            casualties: 4,
        };
        let payload = battle.to_payload();
        assert_eq!(payload.len(), BATTLE_LEN);
        let event = envelope(EVENT_KIND_BATTLE, 3, payload);
        assert_eq!(Battle::from_event(&event), Some(battle));
        assert_eq!(battle.winner(), pair.0);
        assert_eq!(battle.loser(), pair.1);
        // 败方带来的不到一半：一场溃败。
        assert!(battle.is_cataclysmic());

        let even = Battle {
            attacker: 500,
            defender: 500,
            ..battle
        };
        assert!(!even.is_cataclysmic());
        let lopsided = Battle {
            low_won: false,
            attacker: 300,
            defender: 700,
            ..battle
        };
        assert!(lopsided.is_cataclysmic());
        assert_eq!(lopsided.winner(), pair.1);
    }

    #[test]
    fn a_battle_with_a_bad_flag_or_intensity_is_refused() {
        let pair = pair_key(faction(1), faction(2));
        let battle = Battle {
            pair,
            day: 41,
            intensity: WarIntensity::Limited,
            low_won: false,
            siege: true,
            attacker: 400,
            defender: 600,
            casualties: 2,
        };
        let mut payload = battle.to_payload();
        payload[36] = 3; // no such intensity
        let event = envelope(EVENT_KIND_BATTLE, 4, payload);
        assert_eq!(
            Battle::from_event(&event),
            None,
            "an unknown intensity must be refused"
        );

        let mut payload = battle.to_payload();
        payload[37] = 2; // not a flag
        let event = envelope(EVENT_KIND_BATTLE, 5, payload);
        assert_eq!(
            Battle::from_event(&event),
            None,
            "a flag that is not 0 or 1 must be refused"
        );

        let mut payload = battle.to_payload();
        payload.pop();
        let event = envelope(EVENT_KIND_BATTLE, 6, payload);
        assert_eq!(
            Battle::from_event(&event),
            None,
            "a short payload must be refused"
        );
    }

    #[test]
    fn a_peace_round_trips_and_ends_the_war_it_names() {
        let peace = Peace {
            pair: pair_key(faction(1), faction(2)),
            day: 70,
            days: 30,
        };
        let payload = peace.to_payload();
        assert_eq!(payload.len(), PEACE_LEN);
        let event = envelope(EVENT_KIND_PEACE, 7, payload);
        assert_eq!(Peace::from_event(&event), Some(peace));
    }

    #[test]
    fn a_ledger_folds_declarations_battles_and_peaces_in_order() {
        let mut state = WorldState::default();
        let low = faction(1);
        let high = faction(2);
        state.narrative.events.push(envelope(
            EVENT_KIND_WAR,
            1,
            war_of(1, 2, 40, WarCause::Border).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_BATTLE,
            2,
            Battle {
                pair: pair_key(low, high),
                day: 41,
                intensity: WarIntensity::Border,
                low_won: true,
                siege: true,
                attacker: 700,
                defender: 300,
                casualties: 3,
            }
            .to_payload(),
        ));
        let ledger = WarLedger::fold(&state);
        assert!(ledger.is_at_war(low, high));
        assert_eq!(ledger.war_between(high, low).map(|war| war.day), Some(40));
        assert_eq!(ledger.victories_of(low, 0), 1);
        assert_eq!(ledger.defeats_of(high, 0), 1);
        assert_eq!(ledger.casualties_of(high, 0), 3);
        assert_eq!(ledger.sieges(), 1);
        assert_eq!(ledger.first_declaration_day(low, high), Some(40));
        assert_eq!(ledger.wars_of(low).len(), 1);

        // 和平结束战争，但留下历史。
        state.narrative.events.push(envelope(
            EVENT_KIND_PEACE,
            3,
            Peace {
                pair: pair_key(low, high),
                day: 70,
                days: 30,
            }
            .to_payload(),
        ));
        let ledger = WarLedger::fold(&state);
        assert!(!ledger.is_at_war(low, high), "a peace must end the war");
        assert!(
            ledger.ever_declared(low, high),
            "history must outlive the war"
        );
        assert_eq!(ledger.peaces().len(), 1);
        assert_eq!(
            ledger.battles().len(),
            1,
            "a peace must not forget the battles"
        );
    }

    #[test]
    fn a_redeclaration_replaces_the_live_war_instead_of_stacking() {
        let mut state = WorldState::default();
        state.narrative.events.push(envelope(
            EVENT_KIND_WAR,
            1,
            war_of(1, 2, 40, WarCause::Border).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_WAR,
            2,
            war_of(1, 2, 41, WarCause::Ambition).to_payload(),
        ));
        let ledger = WarLedger::fold(&state);
        assert_eq!(ledger.wars().len(), 1, "one pair fights one war");
        assert_eq!(ledger.wars()[0].day, 41);
        assert_eq!(
            ledger.first_declaration_day(faction(1), faction(2)),
            Some(40)
        );
    }

    #[test]
    fn a_battle_kills_a_fraction_of_a_tenth_of_the_loser() {
        // 五十个 being 出战五个，其中一场边境战役杀死一个：是下限，不是零。
        assert_eq!(
            casualties_for(50, WarIntensity::Border.casualty_scale_bp(), 1_500),
            1
        );
        // 五百多个 being 的全面战争杀死上限数，不会更多。
        assert_eq!(
            usize::from(casualties_for(
                500,
                WarIntensity::Total.casualty_scale_bp(),
                2_000
            )),
            crate::military::MAX_CASUALTIES_PER_BATTLE
        );
        // 没有普查，就没有伤亡。
        assert_eq!(
            casualties_for(0, WarIntensity::Total.casualty_scale_bp(), 2_000),
            0
        );
        // 结果随普查数单调，因此更大的阵营绝不会损失更少。
        let mut previous = 0;
        for members in [0u32, 1, 10, 50, 100, 200, 500] {
            let killed = casualties_for(members, WarIntensity::Limited.casualty_scale_bp(), 1_500);
            assert!(
                killed >= previous,
                "casualties must not fall as the census grows"
            );
            previous = killed;
        }
    }

    #[test]
    fn a_tie_goes_to_the_defender_because_low_won_is_strictly_greater() {
        // 系统把 `low_won` 算作 `attacker > defender`，因此平手掷骰会让标志位
        // 为假，标识符较大的一方——即守方——成为胜者。
        let battle = Battle {
            pair: pair_key(faction(1), faction(2)),
            day: 3,
            intensity: WarIntensity::Limited,
            low_won: false,
            siege: false,
            attacker: 700,
            defender: 700,
            casualties: 1,
        };
        assert_eq!(
            battle.winner(),
            battle.pair.1,
            "an even field is held by the defender"
        );
        assert_eq!(battle.loser(), battle.pair.0);
        assert!(
            !battle.is_cataclysmic(),
            "an even exchange is not cataclysmic"
        );
    }

    #[test]
    fn the_battle_history_is_capped() {
        let mut state = WorldState::default();
        let pair = pair_key(faction(1), faction(2));
        for day in 0..(MAX_BATTLES as u32 + 5) {
            state.narrative.events.push(envelope(
                EVENT_KIND_BATTLE,
                day + 1,
                Battle {
                    pair,
                    day,
                    intensity: WarIntensity::Border,
                    low_won: true,
                    siege: false,
                    attacker: 500,
                    defender: 500,
                    casualties: 0,
                }
                .to_payload(),
            ));
        }
        let ledger = WarLedger::fold(&state);
        assert_eq!(
            ledger.battles().len(),
            MAX_BATTLES,
            "the battle log must be bounded"
        );
        assert_eq!(
            ledger.battles()[0].day,
            5,
            "the oldest battles are dropped first"
        );
    }
}
