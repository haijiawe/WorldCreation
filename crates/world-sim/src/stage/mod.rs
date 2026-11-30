//! 舞台层：世界情绪、困境语法与命运锚点排程（CAP-024）。
//!
//! 这里有三种东西，三者都是*推导*出来的，而不是存储为新字段：
//!
//! * [`ambiance`] 把已提交的事实（一场战争、一场灾害、一个节庆）转化为一段短命的
//!   **舞台情绪**，它会自行过期。这是旧 `StageDirectorEngine` 的工作
//!   （战争 6 天 / 灾害 5 / 节庆 3，强度由量级缩放）的重建版，使
//!   情绪成为**日志中的事实**，而不是状态上的可变字段；
//! * [`dilemma`] 是选择语法：十种行动的闭集与三个风险层级、
//!   一个选项的合理边界，以及把「它是什么」变成「它走多远」的算术。内容（模型印出的
//!   文字）不归本层管；
//!   模型印出的数字从不被采信；
//! * [`anchor`] 是命运锚点排程：哪些 being 得到一个故事级锚点、何时
//!   到期、宽限何时耗尽。[旧服务][`old`] 每个世界年掷一次骰；
//!   它之所以是一个服务而不是引擎，与它在这里之所以是一个系统原因相同：
//!   它一年发生一次，而不是每 tick 一次。
//!
//! # 情绪为什么是事实
//!
//! 旧引擎把 `ambianceOverride` 存在一个 store 上并推入渲染。那使
//! 情绪对模拟不可见、也无法回放。这里情绪是
//! [`crate::stage::ambiance::AmbianceFact`] in
//! [`crate::stage::ambiance::AmbianceFact`]，因此快照能回放它、投影能渲染它，
//! 而决定「正在显示哪种情绪」的折叠是日志的纯函数。
//!
//! 唯一留在状态之外的是*光照颜色*与散文：
//! profile 为一个归档视图携带稳定的类 ASCII 标签，而每次运行生成的东西
//! 都不进入事实。见 `docs/05` §9.6（D-NARR-1）。
//!
//! # 本层不做什么
//!
//! * 它不调用模型。困境层裁决模型可能提出的选项，
//!   而 proposal 接收拥有那次往返；这里没有 IO（本 crate 是 `io_free`）。
//! * 它不写 being 字段。情绪、困境与锚点全都是关于
//!   世界或某个 being 的*故事*的事实，绝不是 `hunger`/`energy`/`alive`。
//!
//! [`old`]: crate::stage

use world_domain::{DomainError, EntityId, EventEnvelope, KindId};

pub mod ambiance;
pub mod anchor;
pub mod dilemma;

pub use ambiance::{
    AMBIANCE_MIN_SCALE_BP, AmbianceFact, AmbianceKind, AmbianceLedger, ambiance_kind_for_event,
    intensity_bp_for, scale_bp_for, ttl_days_for,
};
pub use anchor::{
    ANCHOR_GRACE_YEARS, AnchorLedger, AnchorRecord, anchor_label, classify_anchor,
    effective_probability_bp, is_due, is_expired,
};
pub use dilemma::{
    AdjudicatedOption, DILEMMA_LABEL_MAX_CHARS, DILEMMA_MAX_OPTIONS, DILEMMA_MIN_OPTIONS,
    DILEMMA_TTL_DAYS, DilemmaAction, DilemmaOption, DilemmaProblem, DilemmaRisk, DilemmaSet,
    OptionEffect, RiskProfile, adjudicate, resolve_effect, risk_profile,
};

/// 本模块存储的每个比率所用的基点刻度。
pub const BP_SCALE: i32 = 10_000;

/// 一个世界日，以世界 tick 计，按舞台层的假定。
///
/// 这刻意是一个*兜底*：日历拥有真实的一天长度，
/// [`crate::culture::ticks_per_day`] 从它回答。该常量存在是为了那些纯
/// 函数，它们必须在没有 [`crate::state::WorldState`] 时仍可调用。
pub const DEFAULT_TICKS_PER_DAY: u64 = 24;

/// 情绪折叠读取的末尾窗口，以世界日计。
///
/// 大于最长的 profile TTL（[`AmbianceKind::base_ttl_days`] 为 6）并留有余量，
/// 因此折叠永远不会漏掉让一种情绪存续的那条事实。
pub const AMBIANCE_WINDOW_DAYS: u32 = 24;

/// 锚点折叠记住多少天的事实。三个宽限年 × 360 天，另加余量。
pub const ANCHOR_WINDOW_DAYS: u32 = 1_200;

/// 从 payload 中读取一个 16 字节块作为 [`EntityId`]，前提是字节能解码。
///
/// # Errors
///
/// 当切片过短或原始值不是合法标识符时返回 `None`；调用方
/// 把它视为「这条事实无法解码」，而不是要向上传播的错误。
#[must_use]
pub fn id_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    // 在委托之前先做边界检查：politics 的辅助函数直接索引切片，因此
    // 来自另一种 schema 的事实只会解码失败，而不会中止整个 tick。
    if payload.len() < offset.saturating_add(16) {
        return None;
    }
    crate::politics::id_at(payload, offset)
}

/// 从 payload 中读取一个 4 字节小端字。
///
/// # Panics
///
/// 当 `payload` 短于 `offset + 4` 时 panic；调用方总是先按事实冻结的
/// `*_LEN` 检查 payload 长度。
#[must_use]
pub fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    crate::politics::word4(payload, offset)
}

/// 从 payload 中读取一个 2 字节小端字。
///
/// # Panics
///
/// 当 `payload` 短于 `offset + 2` 时 panic；调用方总是先按事实冻结的
/// `*_LEN` 检查 payload 长度。
#[must_use]
pub fn half(payload: &[u8], offset: usize) -> [u8; 2] {
    crate::politics::half(payload, offset)
}

/// `event` 是否携带恰好 `len` 个 payload 字节的 `kind`。
#[must_use]
pub fn event_matches(event: &EventEnvelope, kind: &str, len: usize) -> bool {
    crate::politics::event_matches(event, kind, len)
}

/// 内核中每个事实模块都会暴露的 kind 辅助函数。
///
/// # Errors
///
/// 当 `name` 不是合法的 kind 字面量时返回 [`DomainError`]。
pub fn kind_of(name: &str) -> Result<KindId, DomainError> {
    KindId::new(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_byte_helpers_agree_with_the_politics_ones() {
        let mut payload: Vec<u8> = vec![1, 2, 3, 4, 5, 6, 0, 0];
        let region = EntityId::from_parts(world_domain::EntityKind::Region, 7).expect("region id");
        payload.extend_from_slice(&region.raw().to_le_bytes());
        assert_eq!(payload.len(), 24);
        assert_eq!(word4(&payload, 0), [1, 2, 3, 4]);
        assert_eq!(half(&payload, 4), [5, 6]);
        assert_eq!(
            id_at(&payload, 8),
            Some(region),
            "a 16-byte block decodes whole"
        );
        // 会冲出末尾的读取被拒绝而不是 panic：被截断的
        // payload 是来自另一种 schema 的事实，不是中止一个 tick 的理由。
        assert_eq!(id_at(&payload, 9), None);
        assert_eq!(id_at(&payload, payload.len()), None);
    }

    #[test]
    fn the_windows_cover_the_longest_ttl_and_the_grace() {
        let longest_ttl = AmbianceKind::ALL
            .into_iter()
            .map(AmbianceKind::base_ttl_days)
            .max()
            .expect("three kinds");
        // 窗口必须覆盖 profile 可能携带的最长 ttl，而它是一个常量
        // 关系，因此在编译期而非运行期检查。
        const { assert!(AMBIANCE_WINDOW_DAYS >= 6) };
        assert!(AMBIANCE_WINDOW_DAYS >= longest_ttl);
        // 一条记录从它被归档的那天存活到它的宽限耗尽，即
        // `ANCHOR_GRACE_YEARS` 个世界年。年长是数据，因此窗口按
        // 生成器能产出的最长日历经尺寸（400 天，见 `climate.rs`），
        // 而不是按经典的 360。
        const { assert!(ANCHOR_WINDOW_DAYS >= ANCHOR_GRACE_YEARS * 400) };
    }

    #[test]
    fn the_basis_point_scale_is_the_one_the_rest_of_the_kernel_uses() {
        assert_eq!(BP_SCALE, crate::military::BP_SCALE);
        assert_eq!(DEFAULT_TICKS_PER_DAY, 24);
    }
}
