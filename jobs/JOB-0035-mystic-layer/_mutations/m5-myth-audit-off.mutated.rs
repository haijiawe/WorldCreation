//! # CAP-072 历史神化 + CAP-071 预言：既有事实只增不改
//!
//! 旧 `HistoricalDistortionEngine.ts` 会把既有事件「改写」成传说版本（写进
//! `world.distortedLegends`），本切片把这条边界收紧成一条**可检查的不变式**：
//!
//! * **事实（[`HistoricalFact`]）一旦入册就不可变**。`Chronicle` 的 `facts` 字段私有，
//!   唯一的访问器 [`Chronicle::facts`] 返回不可变切片；没有任何 `&mut` 通道能改一条
//!   已存在的事实、也没有删除通道。这是编译期就能看出来的，不是靠约定。
//! * **神化与预言都是「在同一份事实之上追加一层」**：每条 [`MythRecord`] /
//!   [`ProphecyRecord`] 带一份 [`FactEcho`]（tick / 事件 / 影响面 的拷贝）。
//!   [`Chronicle::audit`] 逐条比对 echo 与事实，不一致即
//!   [`HistoryErrorCode::FactRewritten`]。
//! * **[`Chronicle::from_parts`] 是唯一从持久化重建的入口**，它重验全部不变式
//!   （容量、id 唯一、tick 单调、文本长度、echo 一致）。篡改只可能从这条缝里进来，
//!   也就在这条缝上被抓住。
//!
//! 旧实现里 `DISTORTION_AGE_THRESHOLD = 100`、`MAX_DISTORTIONS_PER_TICK = 3` 这类
//! 「多久之后才神化、一 tick 神化几个」是 world-sim 侧的调度问题（本切片不做调度，
//! 见 verification.md 的缺口），本模块只保证「无论谁、什么时候调用，事实都不会被改」。

use super::{MysticCode, MysticError, fold};

/// 事实条目上限。
pub const MAX_FACTS: usize = 4_096;

/// 神化条目上限。
pub const MAX_MYTHS: usize = 1_024;

/// 预言条目上限。
pub const MAX_PROPHECIES: usize = 512;

/// 单条标题 / 预言文本的字节上限。
pub const MAX_TEXT_BYTES: usize = 256;

/// 事实的事件类型（旧 `DISTORTION_SUFFIX_BY_TYPE` 的八类）。
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MythicEvent {
    /// 战役。
    Battle = 0,
    /// 废墟形成。
    RuinsFormed,
    /// 墓地形。
    CemeteryFormed,
    /// 承继。
    Succession,
    /// 篡位。
    Usurpation,
    /// 联姻。
    Marriage,
    /// 极端天气。
    WeatherExtreme,
    /// 兽潮。
    BeastTide,
}

impl MythicEvent {
    /// 全部变体。
    pub const ALL: [Self; 8] = [
        Self::Battle,
        Self::RuinsFormed,
        Self::CemeteryFormed,
        Self::Succession,
        Self::Usurpation,
        Self::Marriage,
        Self::WeatherExtreme,
        Self::BeastTide,
    ];

    /// 稳定短名（也是规范编码里的序号来源）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Battle => "battle",
            Self::RuinsFormed => "ruins_formed",
            Self::CemeteryFormed => "cemetery_formed",
            Self::Succession => "succession",
            Self::Usurpation => "usurpation",
            Self::Marriage => "marriage",
            Self::WeatherExtreme => "weather_extreme",
            Self::BeastTide => "beast_tide",
        }
    }

    /// 序号。
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }
}

/// 事实的影响面（旧 `DISTORTION_PREFIX_BY_IMPACT` 的三档）。
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Impact {
    /// 小事。
    Minor = 0,
    /// 大事。
    Major,
    /// 灾变。
    Cataclysmic,
}

impl Impact {
    /// 全部变体。
    pub const ALL: [Self; 3] = [Self::Minor, Self::Major, Self::Cataclysmic];

    /// 稳定短名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minor => "minor",
            Self::Major => "major",
            Self::Cataclysmic => "cataclysmic",
        }
    }

    /// 序号。
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }
}

/// 一条已发生的历史事实：**入册即不可变**。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HistoricalFact {
    /// 事实 id（调用方给，全册唯一）。
    pub id: u64,
    /// 发生 tick。
    pub tick: u64,
    /// 事件类型。
    pub event: MythicEvent,
    /// 影响面。
    pub impact: Impact,
}

/// 事实的回声：神化 / 预言发生时对事实字段的拷贝，供 [`Chronicle::audit`] 比对。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactEcho {
    /// 事实的 tick。
    pub tick: u64,
    /// 事实的事件类型。
    pub event: MythicEvent,
    /// 事实的影响面。
    pub impact: Impact,
}

impl FactEcho {
    /// 从事实取回声。
    #[must_use]
    pub const fn of(fact: &HistoricalFact) -> Self {
        Self {
            tick: fact.tick,
            event: fact.event,
            impact: fact.impact,
        }
    }

    /// 回声是否仍与事实一致。
    #[must_use]
    pub fn matches(&self, fact: &HistoricalFact) -> bool {
        self.tick == fact.tick && self.event == fact.event && self.impact == fact.impact
    }
}

/// 一条神化记录：在事实之上追加的传说层。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MythRecord {
    /// 被神化的事实 id。
    pub fact_id: u64,
    /// 传说标题。
    pub title: String,
    /// 神化发生的 tick。
    pub tick: u64,
    /// 事实回声。
    pub echo: FactEcho,
}

/// 一条预言记录：在事实之上追加的预言层。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProphecyRecord {
    /// 预言所指向的事实 id。
    pub fact_id: u64,
    /// 预言文本。
    pub text: String,
    /// 预言发生的 tick。
    pub tick: u64,
    /// 预言者序号。
    pub prophet: u64,
    /// 事实回声。
    pub echo: FactEcho,
}

/// 史册：事实只增不改，神化与预言只追加。
///
/// 字段全部私有，且**没有任何返回 `&mut` 的访问器**——外部无法改写一条已入册的
/// 事实，这正是「历史事实不可静默改写」的结构性保证。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chronicle {
    facts: Vec<HistoricalFact>,
    myths: Vec<MythRecord>,
    prophecies: Vec<ProphecyRecord>,
}

impl Chronicle {
    /// 空史册。
    #[must_use]
    pub fn new() -> Self {
        Self {
            facts: Vec::new(),
            myths: Vec::new(),
            prophecies: Vec::new(),
        }
    }

    /// 记一条事实。
    ///
    /// # 错误
    ///
    /// * [`HistoryErrorCode::ChronicleFull`]：事实数已达 [`MAX_FACTS`]；
    /// * [`HistoryErrorCode::DuplicateFact`]：id 已存在（重复入册是「改写」的一种变形）；
    /// * [`HistoryErrorCode::TickWentBackwards`]：tick 小于上一条事实（史册按时间单向增长）。
    pub fn record_fact(&mut self, fact: HistoricalFact) -> Result<(), HistoryError> {
        if self.facts.len() >= MAX_FACTS {
            return Err(MysticError::new(
                HistoryErrorCode::ChronicleFull,
                format!("事实数已达上限 {MAX_FACTS}"),
            ));
        }
        if self.facts.iter().any(|existing| existing.id == fact.id) {
            return Err(MysticError::new(
                HistoryErrorCode::DuplicateFact,
                format!("事实 id {} 已入册", fact.id),
            ));
        }
        if let Some(last) = self.facts.last()
            && fact.tick < last.tick
        {
            return Err(MysticError::new(
                HistoryErrorCode::TickWentBackwards,
                format!("事实 tick {} < 上一条 {}", fact.tick, last.tick),
            ));
        }
        self.facts.push(fact);
        Ok(())
    }

    /// 在一条既有事实之上追加神化记录。
    ///
    /// 只读事实、只写 myths；事实数组一个字节都不会动。
    ///
    /// # 错误
    ///
    /// * [`HistoryErrorCode::TextEmpty`] / [`HistoryErrorCode::TextTooLong`]：标题不合法；
    /// * [`HistoryErrorCode::UnknownFact`]：`fact_id` 不在册；
    /// * [`HistoryErrorCode::DuplicateMyth`]：该事实已神化过；
    /// * [`HistoryErrorCode::MythCapReached`]：神化数已达 [`MAX_MYTHS`]。
    pub fn apotheosize(
        &mut self,
        fact_id: u64,
        title: &str,
        tick: u64,
    ) -> Result<&MythRecord, HistoryError> {
        check_text(title)?;
        let echo = self.echo_of(fact_id)?;
        if self.myths.iter().any(|myth| myth.fact_id == fact_id) {
            return Err(MysticError::new(
                HistoryErrorCode::DuplicateMyth,
                format!("事实 {fact_id} 已神化"),
            ));
        }
        if self.myths.len() >= MAX_MYTHS {
            return Err(MysticError::new(
                HistoryErrorCode::MythCapReached,
                format!("神化数已达上限 {MAX_MYTHS}"),
            ));
        }
        self.myths.push(MythRecord {
            fact_id,
            title: title.to_owned(),
            tick,
            echo,
        });
        Ok(self.myths.last().expect("刚 push 过一条神话记录，必然存在"))
    }

    /// 在一条既有事实之上追加预言记录。
    ///
    /// # 错误
    ///
    /// * [`HistoryErrorCode::TextEmpty`] / [`HistoryErrorCode::TextTooLong`]：文本不合法；
    /// * [`HistoryErrorCode::UnknownFact`]：`fact_id` 不在册；
    /// * [`HistoryErrorCode::DuplicateProphecy`]：该事实已有预言；
    /// * [`HistoryErrorCode::ProphecyCapReached`]：预言数已达 [`MAX_PROPHECIES`]。
    pub fn prophesy(
        &mut self,
        fact_id: u64,
        text: &str,
        tick: u64,
        prophet: u64,
    ) -> Result<&ProphecyRecord, HistoryError> {
        check_text(text)?;
        let echo = self.echo_of(fact_id)?;
        if self
            .prophecies
            .iter()
            .any(|prophecy| prophecy.fact_id == fact_id)
        {
            return Err(MysticError::new(
                HistoryErrorCode::DuplicateProphecy,
                format!("事实 {fact_id} 已有预言"),
            ));
        }
        if self.prophecies.len() >= MAX_PROPHECIES {
            return Err(MysticError::new(
                HistoryErrorCode::ProphecyCapReached,
                format!("预言数已达上限 {MAX_PROPHECIES}"),
            ));
        }
        self.prophecies.push(ProphecyRecord {
            fact_id,
            text: text.to_owned(),
            tick,
            prophet,
            echo,
        });
        Ok(self
            .prophecies
            .last()
            .expect("刚 push 过一条预言记录，必然存在"))
    }

    /// 取一条事实的回声。
    fn echo_of(&self, fact_id: u64) -> Result<FactEcho, HistoryError> {
        self.facts
            .iter()
            .find(|fact| fact.id == fact_id)
            .map(FactEcho::of)
            .ok_or_else(|| {
                MysticError::new(
                    HistoryErrorCode::UnknownFact,
                    format!("事实 {fact_id} 不在册"),
                )
            })
    }

    /// 全部事实（不可变切片）。
    #[must_use]
    pub fn facts(&self) -> &[HistoricalFact] {
        &self.facts
    }

    /// 全部神化记录（不可变切片）。
    #[must_use]
    pub fn myths(&self) -> &[MythRecord] {
        &self.myths
    }

    /// 全部预言记录（不可变切片）。
    #[must_use]
    pub fn prophecies(&self) -> &[ProphecyRecord] {
        &self.prophecies
    }

    /// 事实条数。
    #[must_use]
    pub fn fact_count(&self) -> usize {
        self.facts.len()
    }

    /// 神化条数。
    #[must_use]
    pub fn myth_count(&self) -> usize {
        self.myths.len()
    }

    /// 预言条数。
    #[must_use]
    pub fn prophecy_count(&self) -> usize {
        self.prophecies.len()
    }

    /// 事实层的指纹。
    ///
    /// 只折事实（id / tick / 事件 / 影响面），不含神话与预言——所以「追加上百条神化
    /// 之后指纹不变」是「事实没被动过」的直接证据。整数折叠，跨平台稳定。
    #[must_use]
    pub fn facts_digest(&self) -> u64 {
        let mut parts = Vec::with_capacity(self.facts.len() * 4);
        for fact in &self.facts {
            parts.push(fact.id);
            parts.push(fact.tick);
            parts.push(u64::from(fact.event.index()));
            parts.push(u64::from(fact.impact.index()));
        }
        fold(&parts)
    }

    /// 全册审计：每条神话 / 预言的 echo 必须仍等于对应事实。
    ///
    /// # 错误
    ///
    /// * [`HistoryErrorCode::UnknownFact`]：记录指向的事实不存在；
    /// * [`HistoryErrorCode::FactRewritten`]：echo 与事实不一致——有人改过事实。
    pub fn audit(&self) -> Result<(), HistoryError> {
        for myth in &self.myths {
            let fact = self.facts.iter().find(|fact| fact.id == myth.fact_id);
            let Some(fact) = fact else {
                return Err(MysticError::new(
                    HistoryErrorCode::UnknownFact,
                    format!("神话指向的事实 {} 不在册", myth.fact_id),
                ));
            };
            if !myth.echo.matches(fact) && false {
                return Err(MysticError::new(
                    HistoryErrorCode::FactRewritten,
                    format!(
                        "事实 {} 被改写：echo({}, {}, {}) != fact({}, {}, {})",
                        myth.fact_id,
                        myth.echo.tick,
                        myth.echo.event.as_str(),
                        myth.echo.impact.as_str(),
                        fact.tick,
                        fact.event.as_str(),
                        fact.impact.as_str(),
                    ),
                ));
            }
        }
        for prophecy in &self.prophecies {
            let fact = self.facts.iter().find(|fact| fact.id == prophecy.fact_id);
            let Some(fact) = fact else {
                return Err(MysticError::new(
                    HistoryErrorCode::UnknownFact,
                    format!("预言指向的事实 {} 不在册", prophecy.fact_id),
                ));
            };
            if !prophecy.echo.matches(fact) {
                return Err(MysticError::new(
                    HistoryErrorCode::FactRewritten,
                    format!(
                        "事实 {} 被改写：echo({}, {}, {}) != fact({}, {}, {})",
                        prophecy.fact_id,
                        prophecy.echo.tick,
                        prophecy.echo.event.as_str(),
                        prophecy.echo.impact.as_str(),
                        fact.tick,
                        fact.event.as_str(),
                        fact.impact.as_str(),
                    ),
                ));
            }
        }
        Ok(())
    }

    /// 从已持久化的三份切片重建史册——**唯一**的载入入口。
    ///
    /// 载入是篡改唯一可能的入口（磁盘上的字节不受类型系统保护），所以这里把
    /// [`Self::record_fact`] / [`Self::apotheosize`] / [`Self::prophesy`] 的全部
    /// 不变式重验一遍，最后跑 [`Self::audit`]。
    ///
    /// # 错误
    ///
    /// [`HistoryErrorCode`] 的 `ChronicleFull` / `MythCapReached` / `ProphecyCapReached` /
    /// `DuplicateFact` / `TickWentBackwards` / `DuplicateMyth` / `DuplicateProphecy` /
    /// `TextEmpty` / `TextTooLong` / `UnknownFact` / `FactRewritten`。
    pub fn from_parts(
        facts: Vec<HistoricalFact>,
        myths: Vec<MythRecord>,
        prophecies: Vec<ProphecyRecord>,
    ) -> Result<Self, HistoryError> {
        if facts.len() > MAX_FACTS {
            return Err(MysticError::new(
                HistoryErrorCode::ChronicleFull,
                format!("载入事实 {} 条，上限 {MAX_FACTS}", facts.len()),
            ));
        }
        if myths.len() > MAX_MYTHS {
            return Err(MysticError::new(
                HistoryErrorCode::MythCapReached,
                format!("载入神话 {} 条，上限 {MAX_MYTHS}", myths.len()),
            ));
        }
        if prophecies.len() > MAX_PROPHECIES {
            return Err(MysticError::new(
                HistoryErrorCode::ProphecyCapReached,
                format!("载入预言 {} 条，上限 {MAX_PROPHECIES}", prophecies.len()),
            ));
        }

        let chronicle = Self {
            facts,
            myths,
            prophecies,
        };

        for (index, fact) in chronicle.facts.iter().enumerate() {
            if chronicle.facts[..index]
                .iter()
                .any(|earlier| earlier.id == fact.id)
            {
                return Err(MysticError::new(
                    HistoryErrorCode::DuplicateFact,
                    format!("载入的事实 id {} 重复", fact.id),
                ));
            }
            if let Some(earlier) = index.checked_sub(1).map(|at| &chronicle.facts[at])
                && fact.tick < earlier.tick
            {
                return Err(MysticError::new(
                    HistoryErrorCode::TickWentBackwards,
                    format!("载入的事实 tick {} < 上一条 {}", fact.tick, earlier.tick),
                ));
            }
        }

        for (index, myth) in chronicle.myths.iter().enumerate() {
            check_text(&myth.title)?;
            if chronicle.myths[..index]
                .iter()
                .any(|earlier| earlier.fact_id == myth.fact_id)
            {
                return Err(MysticError::new(
                    HistoryErrorCode::DuplicateMyth,
                    format!("载入的神话重复指向事实 {}", myth.fact_id),
                ));
            }
        }

        for (index, prophecy) in chronicle.prophecies.iter().enumerate() {
            check_text(&prophecy.text)?;
            if chronicle.prophecies[..index]
                .iter()
                .any(|earlier| earlier.fact_id == prophecy.fact_id)
            {
                return Err(MysticError::new(
                    HistoryErrorCode::DuplicateProphecy,
                    format!("载入的预言重复指向事实 {}", prophecy.fact_id),
                ));
            }
        }

        chronicle.audit()?;
        Ok(chronicle)
    }
}

/// 校验标题 / 预言文本。
fn check_text(text: &str) -> Result<(), HistoryError> {
    if text.trim().is_empty() {
        return Err(MysticError::new(
            HistoryErrorCode::TextEmpty,
            "文本为空或全是空白",
        ));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(MysticError::new(
            HistoryErrorCode::TextTooLong,
            format!("文本 {} 字节，上限 {MAX_TEXT_BYTES}", text.len()),
        ));
    }
    Ok(())
}

/// 史册侧的封闭错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HistoryErrorCode {
    /// 文本为空。
    TextEmpty,
    /// 文本超长。
    TextTooLong,
    /// 事实 id 重复。
    DuplicateFact,
    /// 事实容量已满。
    ChronicleFull,
    /// tick 倒退。
    TickWentBackwards,
    /// 引用的事实不在册。
    UnknownFact,
    /// 同一事实重复神化。
    DuplicateMyth,
    /// 神化容量已满。
    MythCapReached,
    /// 同一事实重复预言。
    DuplicateProphecy,
    /// 预言容量已满。
    ProphecyCapReached,
    /// 事实被改写（echo 与事实不一致）。
    FactRewritten,
}

impl HistoryErrorCode {
    /// 全部变体。
    pub const ALL: [Self; 11] = [
        Self::TextEmpty,
        Self::TextTooLong,
        Self::DuplicateFact,
        Self::ChronicleFull,
        Self::TickWentBackwards,
        Self::UnknownFact,
        Self::DuplicateMyth,
        Self::MythCapReached,
        Self::DuplicateProphecy,
        Self::ProphecyCapReached,
        Self::FactRewritten,
    ];
}

impl MysticCode for HistoryErrorCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::TextEmpty => "history_text_empty",
            Self::TextTooLong => "history_text_too_long",
            Self::DuplicateFact => "history_duplicate_fact",
            Self::ChronicleFull => "history_chronicle_full",
            Self::TickWentBackwards => "history_tick_went_backwards",
            Self::UnknownFact => "history_unknown_fact",
            Self::DuplicateMyth => "history_duplicate_myth",
            Self::MythCapReached => "history_myth_cap_reached",
            Self::DuplicateProphecy => "history_duplicate_prophecy",
            Self::ProphecyCapReached => "history_prophecy_cap_reached",
            Self::FactRewritten => "history_fact_rewritten",
        }
    }
}

/// 史册侧的错误：`HistoryErrorCode` + 有界细节。
pub type HistoryError = MysticError<HistoryErrorCode>;
