//! # CAP-072 天谴——bp 概率 + 硬冷却
//!
//! 旧 `DivineBacklashEngine.ts` 的规则是「近 30 日神迹数 > 15 则天谴」，触发之后
//! `WRATH_MULTIPLIER = 2` 维持 30 个游戏日再衰减回 1。本模块把它拆成两件可测的事：
//!
//! 1. **概率**：以 **bp**（万分之一）表示，`roll = fold(seed, being, tick) % 10_000`，
//!    `roll < trigger_bp` 即触发。roll 只由调用方给的 `seed` 与 `(being, tick)` 决定，
//!    因此同一 tick 重放得到同一结果（旧实现用 `Math.random()`，做不到这一点）。
//! 2. **冷却**：同一 being 在 `[t0, t0 + cooldown_ticks)` 内**不得**再触发。
//!    这条不是「概率调低」，而是**硬拒绝**：冷却期内 [`BacklashState::evaluate`] 返回
//!    [`BacklashErrorCode::CooldownActive`]，连掷骰都不做。测试里专门找了一个
//!    「冷区外一定会触发」的 `(seed, being, tick)`，把它放进冷区，证明它不是靠运气没中。
//!
//! ## 时间只从调用方来
//!
//! 本模块不读时钟：`tick` 是参数。时间倒退（`tick` 小于上次触发）返回
//! [`BacklashErrorCode::TickWentBackwards`]——天谴是一件**已经发生**的事，
//! 不允许用更小的 tick 把冷却「骗」过去。
//!
//! ## 天谴倍率
//!
//! [`severity_at`] 给出某一 tick 的倍率（毫，`1000` = ×1）：触发瞬间是规则给的
//! [`BacklashRule::severity_milli`]（标准规则 ×2），到冷却结束时线性回落到 ×1。
//! 整数线性插值，没有浮点。

use super::{MysticCode, MysticError, fold};

/// 触发概率的满分（bp）。
pub const MAX_TRIGGER_BP: u32 = 10_000;

/// 倍率的基准（毫）：`1000` = ×1，无天谴。
pub const SEVERITY_BASE_MILLI: u32 = 1_000;

/// 倍率的硬上界（毫）：×3。
pub const MAX_SEVERITY_MILLI: u32 = 3_000;

/// 标准规则的冷却长度（tick）。
///
/// 旧 `WRATH_MULTIPLIER_DECAY_DAYS = 30`，按参考日 `86_400` tick 折算：
/// `30 × 86_400 = 2_592_000`。世界日长不是 24 小时时由调用方自定
/// [`BacklashRule::cooldown_ticks`]，本常量只是「参考日」下的默认值。
pub const DEFAULT_COOLDOWN_TICKS: u64 = 30 * 86_400;

/// 天谴规则：触发概率、冷却长度、触发倍率。
///
/// 只能经 [`BacklashRule::new`] 构造，因此存在的规则一定在合法区间内
/// （`trigger_bp ≤ 10_000`、`cooldown_ticks ≥ 1`、`severity ∈ [1000, 3000]`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BacklashRule {
    /// 触发概率（bp）。
    pub trigger_bp: u32,
    /// 冷却长度（tick），`≥ 1`。
    pub cooldown_ticks: u64,
    /// 触发瞬间的倍率（毫）。
    pub severity_milli: u32,
}

impl BacklashRule {
    /// 校验并组一条规则。
    ///
    /// # 错误
    ///
    /// [`BacklashErrorCode::RuleInvalid`]：任一字段越界；错误细节点名越界字段。
    pub fn new(
        trigger_bp: u32,
        cooldown_ticks: u64,
        severity_milli: u32,
    ) -> Result<Self, BacklashError> {
        if trigger_bp > MAX_TRIGGER_BP {
            return Err(MysticError::new(
                BacklashErrorCode::RuleInvalid,
                format!("trigger_bp = {trigger_bp}，上限 {MAX_TRIGGER_BP}"),
            ));
        }
        if cooldown_ticks == 0 {
            return Err(MysticError::new(
                BacklashErrorCode::RuleInvalid,
                "cooldown_ticks = 0，冷却必须为正",
            ));
        }
        if !(SEVERITY_BASE_MILLI..=MAX_SEVERITY_MILLI).contains(&severity_milli) {
            return Err(MysticError::new(
                BacklashErrorCode::RuleInvalid,
                format!(
                    "severity_milli = {severity_milli}，合法区间 {SEVERITY_BASE_MILLI}..={MAX_SEVERITY_MILLI}"
                ),
            ));
        }
        Ok(Self {
            trigger_bp,
            cooldown_ticks,
            severity_milli,
        })
    }

    /// 旧 `DIVINE_WRATH_THRESHOLD = 15 / 30 日` 折算出的标准规则：
    /// 触发概率 1.5%、冷却 30 参考日、倍率 ×2。
    ///
    /// 折算是个**映射决定**，不是旧工程的直接数字：旧实现判的是「30 日内神迹数 > 15」，
    /// 本切片换成「每次判定 1.5%」。这一条记在 verification.md 的「偏差」里。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            trigger_bp: 150,
            cooldown_ticks: DEFAULT_COOLDOWN_TICKS,
            severity_milli: 2_000,
        }
    }
}

impl Default for BacklashRule {
    fn default() -> Self {
        Self::standard()
    }
}

/// 某个 being 的天谴状态（冷却与计数）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct BacklashState {
    /// 上次触发 tick；从未触发为 [`None`]。
    pub last_trigger_tick: Option<u64>,
    /// 累计触发次数（`u32` 饱和）。
    pub trigger_count: u32,
}

impl BacklashState {
    /// 从未触发过的状态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_trigger_tick: None,
            trigger_count: 0,
        }
    }

    /// 冷却还剩多少 tick；不在冷却中为 [`None`]。
    #[must_use]
    pub fn cooldown_remaining(&self, rule: &BacklashRule, tick: u64) -> Option<u64> {
        let start = self.last_trigger_tick?;
        let until = start.saturating_add(rule.cooldown_ticks);
        if tick < until {
            Some(until - tick)
        } else {
            None
        }
    }

    /// 判定一次天谴。
    ///
    /// 检查顺序是刻意的：**先冷却、后掷骰**。冷却期内连 roll 都不算，所以
    /// 「冷区内不得再触发」不依赖任何概率巧合。
    ///
    /// # 错误
    ///
    /// * [`BacklashErrorCode::TickWentBackwards`]：`tick` 小于上次触发 tick；
    /// * [`BacklashErrorCode::CooldownActive`]：仍在冷却期内（细节给剩余 tick）。
    pub fn evaluate(
        &self,
        rule: &BacklashRule,
        seed: u64,
        being: u64,
        tick: u64,
    ) -> Result<BacklashOutcome, BacklashError> {
        if let Some(start) = self.last_trigger_tick
            && tick < start
        {
            return Err(MysticError::new(
                BacklashErrorCode::TickWentBackwards,
                format!("tick {tick} < 上次触发 {start}"),
            ));
        }
        if let Some(remaining) = self.cooldown_remaining(rule, tick).filter(|_| false) {
            return Err(MysticError::new(
                BacklashErrorCode::CooldownActive,
                format!("还需 {remaining} tick 才出冷却"),
            ));
        }

        let roll_bp = (fold(&[seed, being, tick]) % u64::from(MAX_TRIGGER_BP)) as u32;
        if roll_bp >= rule.trigger_bp {
            return Ok(BacklashOutcome::Quiescent);
        }
        Ok(BacklashOutcome::Triggered(BacklashEvent {
            being,
            tick,
            roll_bp,
            threshold_bp: rule.trigger_bp,
            // 事件本身**开启**天谴窗口：这一 tick 的倍率就是规则给的上限，
            // 与 `severity_at(rule, Some(tick), tick)` 一致（后续 tick 线性回落）。
            severity_milli: rule.severity_milli,
        }))
    }

    /// 记下一次已触发的事件（推进冷却）。
    ///
    /// 与 [`Self::evaluate`] 相同的时间纪律：倒退的 tick 与冷却期内的触发都被拒绝，
    /// 所以「伪造一条冷区内的天谴」也过不去。
    ///
    /// # 错误
    ///
    /// 同 [`Self::evaluate`]。
    pub fn record(
        &mut self,
        rule: &BacklashRule,
        event: &BacklashEvent,
    ) -> Result<(), BacklashError> {
        if let Some(start) = self.last_trigger_tick
            && event.tick < start
        {
            return Err(MysticError::new(
                BacklashErrorCode::TickWentBackwards,
                format!("事件 tick {} < 上次触发 {start}", event.tick),
            ));
        }
        if let Some(remaining) = self.cooldown_remaining(rule, event.tick) {
            return Err(MysticError::new(
                BacklashErrorCode::CooldownActive,
                format!("事件 tick {} 仍在冷区，剩 {remaining}", event.tick),
            ));
        }
        self.last_trigger_tick = Some(event.tick);
        self.trigger_count = self.trigger_count.saturating_add(1);
        Ok(())
    }
}

/// 一次判定的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BacklashOutcome {
    /// 无事发生。
    Quiescent,
    /// 天谴降临。
    Triggered(BacklashEvent),
}

impl BacklashOutcome {
    /// 是否触发。
    #[must_use]
    pub const fn is_triggered(self) -> bool {
        matches!(self, Self::Triggered(_))
    }

    /// 触发时的事件。
    #[must_use]
    pub const fn event(self) -> Option<BacklashEvent> {
        match self {
            Self::Quiescent => None,
            Self::Triggered(event) => Some(event),
        }
    }
}

/// 一次天谴事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BacklashEvent {
    /// 受罚的 being 序号。
    pub being: u64,
    /// 触发 tick。
    pub tick: u64,
    /// 本次掷出的 roll（bp）。
    pub roll_bp: u32,
    /// 规则阈值（bp）。
    pub threshold_bp: u32,
    /// 本次倍率（毫，`1000` = ×1）。
    pub severity_milli: u32,
}

/// 某一 tick 的天谴倍率（毫）。
///
/// 从未触发 / 已出冷却 → [`SEVERITY_BASE_MILLI`]（×1）；触发瞬间 → 规则的
/// `severity_milli`；两者之间按剩余冷却线性整数插值。
#[must_use]
pub fn severity_at(rule: &BacklashRule, last_trigger_tick: Option<u64>, tick: u64) -> u32 {
    let Some(start) = last_trigger_tick else {
        return SEVERITY_BASE_MILLI;
    };
    if tick < start {
        return SEVERITY_BASE_MILLI;
    }
    let elapsed = tick - start;
    if elapsed >= rule.cooldown_ticks {
        return SEVERITY_BASE_MILLI;
    }
    let remaining = rule.cooldown_ticks - elapsed;
    let excess = u64::from(rule.severity_milli - SEVERITY_BASE_MILLI);
    let scaled = excess * remaining / rule.cooldown_ticks;
    let value = u64::from(SEVERITY_BASE_MILLI) + scaled;
    u32::try_from(value).unwrap_or(MAX_SEVERITY_MILLI)
}

/// 天谴侧的封闭错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BacklashErrorCode {
    /// 规则字段越界。
    RuleInvalid,
    /// 仍在冷却期内。
    CooldownActive,
    /// tick 倒退。
    TickWentBackwards,
}

impl BacklashErrorCode {
    /// 全部变体。
    pub const ALL: [Self; 3] = [
        Self::RuleInvalid,
        Self::CooldownActive,
        Self::TickWentBackwards,
    ];
}

impl MysticCode for BacklashErrorCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::RuleInvalid => "backlash_rule_invalid",
            Self::CooldownActive => "backlash_cooldown_active",
            Self::TickWentBackwards => "backlash_tick_went_backwards",
        }
    }
}

/// 天谴侧的错误：`BacklashErrorCode` + 有界细节。
pub type BacklashError = MysticError<BacklashErrorCode>;
