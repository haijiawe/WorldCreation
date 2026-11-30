//! 没有模型应答可用时采用的本地决策。
//!
//! # 本模块为何存在
//!
//! 一个没有 sidecar、没有网络或没有预算的世界仍必须运转。与其
//! 让每个调用点各自发明一个占位物，回退是基于模型本会看到的同一个
//! [`ContextView`] 的单一确定性函数：being 的行为在质量上降级，
//! 但在*形状*上绝不降级 —— 模拟收到的是同一种信封类型、
//! 同一份冻结载荷与同一套过期规则。
//!
//! # 边界
//!
//! * 回退绝不冒充模型：信封里的
//!   [`world_domain::Source`] 永远是 `LocalFallback`，消费者区分的正是这个字段
//!   —— 不是标识符前缀，也不是载荷。
//! * 它在按用途限定的键下从 `world-rng` 抽取，这意味着它
//!   仅凭世界种子即可复现，且绝不扰动模拟自身
//!   所使用的那些流。
//! * 它不读时钟：同一个 `(context, seed, now)` 三元组在任何机器上、
//!   任何运行顺序下总是给出同一个意图。

use world_domain::{BeingIntent, ProposalEnvelope, Source, SystemId, Tick};
use world_rng::{Purpose, RngKey, RngStream};

use crate::context::ContextView;
use crate::proposal::{DEFAULT_EXPIRY_TICKS, assemble, derived_proposal_id};

/// 本 crate 派生种子所用的系统身份。
///
/// 已注册系统占用 `1..=999`；AI 通道不是已注册
/// 系统，因此它位于该区间之上并且必须留在那里。`9` 已经是
/// `world-sim` 中已出货的消耗系统，复用它会让这两个
/// 系统共享每一次派生抽取。`world-sim` 的 proposal 入口是另一个
/// 未注册通道（`1000`），因此这里从 `1001` 起，好让两者
/// 在种子派生中保持分离，尽管两者最终都作用于同一个世界。
pub const SYSTEM_WORLD_AI: SystemId = SystemId::new(1001);

/// being 认知回退在其 tick 内的抽取下标。
///
/// 为零：回退是 AI 系统在一个 tick 内为一个对象所做的第一次、
/// 也是目前唯一一次抽取。
pub const FALLBACK_DRAW_INDEX: u32 = 0;

/// 回退从上下文的合法集合中均匀挑选的意图。
///
/// 它与 [`fallback_proposal`] 分开暴露，因为它是值得在不构造信封的前提下
/// 测试均匀性与可复现性的那部分。
///
/// 没有合法意图的上下文无从决策；返回 `Idle`
/// 是因为 being 必须被给予*某个*合法动作，而拒绝作计划比
/// 什么都不做更糟。实践中调用方从不会计划这样的上下文。
#[must_use]
pub fn choose_intent(ctx: &ContextView, world_seed: u64, now: Tick) -> BeingIntent {
    if ctx.legal_intents.is_empty() {
        return BeingIntent::Idle;
    }
    let key = RngKey::from_parts(
        world_seed,
        SYSTEM_WORLD_AI.get(),
        ctx.subject.being_id.raw(),
        now.get(),
        Purpose::BeingCognition,
        FALLBACK_DRAW_INDEX,
    );
    let mut stream = RngStream::new(key);
    let bound = u32::try_from(ctx.legal_intents.len()).unwrap_or(u32::MAX);
    match stream.next_u32_below(bound) {
        Ok(index) => ctx.legal_intents[index as usize],
        // `next_u32_below` 只会在上界为零时失败，而上方的空集检查
        // 已排除了这种情况；退回到第一个合法意图让该函数保持全函数，
        // 而不是在一个不可达分支上 panic。
        Err(_) => ctx.legal_intents[0],
    }
}

/// 模型无法作答时世界所采用的 proposal。
///
/// 形状与模型 proposal 相同，以上下文所在 tick 标注日期，
/// 在 [`DEFAULT_EXPIRY_TICKS`] 之后过期，并标记为 `LocalFallback`。见
/// [`fallback_proposal_with_expiry`]。
#[must_use]
pub fn fallback_proposal(ctx: &ContextView, world_seed: u64, now: Tick) -> ProposalEnvelope {
    fallback_proposal_with_expiry(ctx, world_seed, now, DEFAULT_EXPIRY_TICKS)
}

/// 带显式过期时间的回退 proposal，与队列的
/// `expiry_ticks` 设置相匹配。
///
/// # Panics
///
/// 实践中绝不会 panic：过期时间饱和到 [`Tick::MAX`] 而不是
/// 溢出，载荷是固定的 18 字节形式，因此信封
/// 构造不可能失败。这里的 `expect` 是在陈述该不变量，而不是
/// 掩盖一条可失败路径。
#[must_use]
pub fn fallback_proposal_with_expiry(
    ctx: &ContextView,
    world_seed: u64,
    now: Tick,
    expiry_ticks: u32,
) -> ProposalEnvelope {
    let intent = choose_intent(ctx, world_seed, now);
    let expires_at_tick = ctx
        .tick
        .checked_add(u64::from(expiry_ticks))
        .unwrap_or(Tick::MAX);
    let proposal_id = derived_proposal_id(ctx, "fallback", intent, "fallback")
        .expect("a blake3-derived identifier is always a legal proposal id");
    assemble(
        ctx,
        proposal_id,
        expires_at_tick,
        intent,
        Source::LocalFallback,
    )
    .expect("a fallback proposal is always a well formed envelope")
}
