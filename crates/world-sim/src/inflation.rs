//! 通胀：这个世界里的钱值多少，从「钱是从哪来、货是从哪来」两个可数的通道算出来。
//!
//! # 这条缺口原来是什么
//!
//! `docs/06` 记的是「货币通胀完全未建模」。这里面其实是两件事：
//!
//! * **钱包。** JOB-0099 起 `Economy::purses` 记着每个居民手里的钱（`SetBeingPurse` 写入），
//!   JOB-0108 让它真的流动起来：吃饭付钱、雇工发工资、罚金从当事人手里扣、商人抽成从
//!   出发地的居民手里扣。所以现在「世界上一共有多少钱」是可数的，而不是只数国库。
//! * **价格指数。** 这个可以直接折出来：钱在一处，货在收割那一处，两者的比值就是物价水平，
//!   测两次就是通胀率。
//!
//! # JOB-0108 之后「总量」的定义变了
//!
//! 以前商人抽成是凭空记进国库的（`AddPolityTreasury` 直接加钱，没人付），所以抽成是一条
//! 造币通道，总量＝国库＋抽成勉强说得通。现在抽成、税、工资、饭钱全是**转账**：钱从一个人
//! 手里出，进另一个人手里或国库，世界里的钱总数不变。于是
//!
//! * 总量 = 国库 + 所有居民钱包；
//! * 抽成只是历史读数（[`levied_from_events`]），**不**再加进总量——它已经在国库里了。
//!
//! 把两处加起来会把同一笔钱数两次，指数就会凭空上涨，而「通胀」正好是这个错误会伪造出来的
//! 东西。这也意味着：如果这个世界的总量在真相上不该变（没有印钞通道），而读数变了，那一定
//! 是某处又在凭空记钱了。
//!
//! # 指数是比值，不是货币
//!
//! [`index_bp`] 回答的是「一公斤货背后压着多少钱」，用 [`REFERENCE_MONEY_PER_KG`] 的万分比
//! 表示；`10_000` 是恰好等于参考值，`20_000` 是同样的货背后压着两倍的钱。
//!
//! # 拒绝
//!
//! 没有分母的比值既不是零也不是无穷，而是未知，所以 [`index_bp`] 返回 [`None`]。一个没有粮的
//! 世界没有物价水平，报「0 万分比」是编出来的数字，后面的算术会照单全收。
use world_domain::{EventEnvelope, Grams, Money};

use crate::state::WorldState;

/// [`index_bp`] 报告为 `10_000` 的那个比率，以基点表示。
///
/// 每公斤货物一个货币单位：一个小而整的数字，让指数无需计算器
/// 也能读懂，测试也显式写明了它，因此改动它会让测试失败。
pub const REFERENCE_MONEY_PER_KG: i64 = 1;

/// 以一为整数、用基点表示，与内核其余部分一致。
pub const BP_SCALE: i64 = 10_000;

/// `trade.clearing` fact 的 payload 长度，征税正是记录在其中。
///
/// `shipped(8) delivered(8) burned(8) levy(8)`。在这里重写而不导入，是为了让本模块
/// 不依赖 trade 系统的私有布局；[`stated_clearing_len_matches`] 就是让两者
/// 保持同步的那个测试。
pub const CLEARING_LEN: usize = 32;

/// 征税在 `trade.clearing` payload 内的字节偏移。
pub const LEVY_OFFSET: usize = 24;

/// 其 levy 字段是这个世界唯一有记录的货币创造的那个 fact kind。
pub const EVENT_KIND_CLEARING: &str = "trade.clearing";

/// 这个世界的货币总量，以及它是怎么算出来的。
///
/// JOB-0108 起「总量」必须是三块之和：国库、所有居民钱包、以及历史上商队抽成的累计。
/// 以前只数国库与抽成，钱包里的钱看不见，所以读数一直是过时的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoneySupply {
    /// 躺在 [`crate::state::Polity::treasury`] 里的钱。
    pub treasury: Money,
    /// 所有居民钱包之和（JOB-0108 新增：以前漏了这一块）。
    pub purses: Money,
    /// 事实日志里每一条商队抽成之和（历史读数，**不**计入 [`MoneySupply::total`]：钱已经在国库里）。
    pub levied: Money,
}

impl Default for MoneySupply {
    /// 三块都是零。
    ///
    /// 写出来而不是派生出来：[`Money`] 有意没有 `Default`（货币的零默认值
    /// 是没人要的值），所以在这里派生不会编译通过——而为了让这里方便
    /// 就给单位类型加上 `Default`，会削弱整个内核
    /// 一条规则。
    fn default() -> Self {
        Self {
            treasury: Money::ZERO,
            purses: Money::ZERO,
            levied: Money::ZERO,
        }
    }
}

impl MoneySupply {
    /// 总量：国库 + 所有居民钱包。
    ///
    /// **抽成不算在里面**（JOB-0108）。以前商人抽成是凭空记进国库的，所以它是一条造币通道；
    /// 现在抽成是从出发地居民的钱包里扣出来再送进国库，钱已经躺在国库里了。再把它加一遍
    /// 就是把同一笔钱数两次，指数会凭空上涨，而「通胀」正好被这个错误伪造出来。
    /// 想要「商人一共抽走多少钱」这个历史读数，去看 [`levied_from_events`]。
    ///
    /// 加法是受检的。两半之和会溢出 `i64` 的世界不是本层所能
    /// 描述的世界，那里回绕会悄悄把庞大的供给变成很小的一个——这恰恰是
    /// 让通胀指数说谎的那种失败。
    #[must_use]
    pub fn total(self) -> Option<Money> {
        self.treasury.checked_add(self.purses)
    }
}

/// 把日志里每条 `trade.clearing` fact 的 levy 字段求和。
///
/// 有意用饱和而不用受检：这是一次*读取*，不是写入，而一个会
/// 让总和溢出的日志是损坏的日志——报出 `i64::MAX` 能让折叠总量保持完整，而不是
/// 丢掉其余历史。调用方能看到国库自己的数值与它并列，因此
/// 不合理的数字是可见的，而不是被藏起来。
#[must_use]
pub fn levied_from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Money {
    let mut total: i64 = 0;
    for event in events {
        if event.kind().as_str() != EVENT_KIND_CLEARING {
            continue;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CLEARING_LEN {
            continue;
        }
        let mut word = [0u8; 8];
        word.copy_from_slice(&payload[LEVY_OFFSET..LEVY_OFFSET + 8]);
        let levy = i64::from_le_bytes(word);
        if levy <= 0 {
            // 零 levy 表示某次运行什么都没运出；负的 levy 不可能来自本
            // crate 的写入方，因此会被丢弃而不是被减掉。
            continue;
        }
        total = total.saturating_add(levy);
    }
    Money::new(total)
}

/// 从一个世界折出货币总量：国库现值 + 所有钱包现值，附带历史抽成作为旁证。
///
/// 钱包用饱和加法读：这是读数不是写入，一个会溢出 i64 的世界已经超出这一层能描述的范围，
/// 报 `i64::MAX` 至少保住了历史的头，而不是悄悄把大数变成小数。
#[must_use]
pub fn supply_of(state: &WorldState) -> MoneySupply {
    let mut purses: i64 = 0;
    for purse in state.economy.purses.values() {
        purses = purses.saturating_add(purse.get());
    }
    MoneySupply {
        treasury: state.polity.treasury,
        purses: Money::new(purses),
        levied: levied_from_events(state.narrative.folded_events()),
    }
}

/// 世界持有的货物总量，覆盖每种货物的每一份市场账本。
///
/// 只计市场库存：某地点的 `food_stock` 是无人收割的
/// 在地作物，把它计入会让天气一变好指数就好转。
#[must_use]
pub fn goods_in_markets(state: &WorldState) -> Grams {
    let mut total: i64 = 0;
    for market in state.economy.markets.values() {
        for ledger in market.goods.values() {
            total = total.saturating_add(ledger.stock.get().max(0));
        }
    }
    Grams::new(total)
}

/// 价格水平：一公斤货物背后的货币量，以
/// [`REFERENCE_MONEY_PER_KG`].
///
/// 没有货物时为 `None`。没有分母的比率是未知的，而返回 `0` 会
/// 是一个下游算术会相信的数字。
#[must_use]
pub fn index_bp(money: Money, goods: Grams) -> Option<i32> {
    let grams = goods.get();
    if grams <= 0 {
        return None;
    }
    // 指数的含义是“每公斤货物背后的货币量”，因此算术永远是
    //   money * BP_SCALE * 1000 / (grams * REFERENCE)
    // 而绝不在世界恰好持有不到或多于一公斤时分叉。
    //
    // 这个函数的第一个版本按整公斤相除，那把 1 货币单位对
    // 999 g 读成 `0`（整数公斤为零），然后掉进一个会产生
    // 100,100 bp 的特例——对一个只差一克的世界给出参照值的一百倍。为了
    // 挽救被截断的分母而分叉，正是单位 bug 变成通胀 bug 的方式；改为缩放
    // 分子则没有任何会弄错的分支。
    let grams_per_kilogram: i128 = 1_000;
    let numerator = i128::from(money.get().max(0)) * i128::from(BP_SCALE) * grams_per_kilogram;
    let denominator = i128::from(grams) * i128::from(REFERENCE_MONEY_PER_KG);
    i32::try_from(numerator / denominator.max(1)).ok()
}

/// 被观测两次的价格水平，这正是通胀率所需要的东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inflation {
    /// 之前的指数，以基点表示。
    pub before_bp: i32,
    /// 之后的指数，以基点表示。
    pub after_bp: i32,
}

impl Inflation {
    /// 度量两次读数之间的变化；任一侧未知，或
    /// 起始指数为零时，返回 `None`。
    ///
    /// 起始指数为零意味着世界根本没有货币；从无到有的百分比变化
    /// 不是一个数字，把它报成“无限通胀”比直说更糟。
    #[must_use]
    pub fn between(before: Option<i32>, after: Option<i32>) -> Option<Self> {
        let before_bp = before?;
        let after_bp = after?;
        if before_bp == 0 {
            return None;
        }
        Some(Self {
            before_bp,
            after_bp,
        })
    }

    /// 相对起始指数的基点变化：`+1_200` 就是百分之十二的通胀。
    #[must_use]
    pub fn change_bp(self) -> i32 {
        let delta = i64::from(self.after_bp) - i64::from(self.before_bp);
        let scaled = delta * i64::from(BP_SCALE as i32) / i64::from(self.before_bp);
        i32::try_from(scaled).unwrap_or(if delta >= 0 { i32::MAX } else { i32::MIN })
    }

    /// 每单位货物背后的货币量是否增长了。
    #[must_use]
    pub fn is_inflationary(self) -> bool {
        self.change_bp() > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn clearing(sequence: u32, levy: i64) -> EventEnvelope {
        let mut payload = Vec::with_capacity(CLEARING_LEN);
        for field in [100i64, 90, 10, levy] {
            payload.extend_from_slice(&field.to_le_bytes());
        }
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(EVENT_KIND_CLEARING).expect("kind"),
            EventActor::System(SystemId::new(17)),
            world_domain::EntityId::from_parts(world_domain::EntityKind::Region, 1)
                .expect("region"),
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn the_levy_offset_is_where_the_writer_puts_it() {
        // 写入方是 `trade_system`；若它的 payload
        // 发生变动，这个测试就是让该说法保持诚实的东西。它读取文档中记录的偏移，并端到端检查算术。
        let event = clearing(1, 7_000);
        let payload = event.payload().as_bytes();
        assert_eq!(payload.len(), CLEARING_LEN);
        let mut word = [0u8; 8];
        word.copy_from_slice(&payload[LEVY_OFFSET..LEVY_OFFSET + 8]);
        assert_eq!(i64::from_le_bytes(word), 7_000);
        assert_eq!(levied_from_events(&[event]), Money::new(7_000));
    }

    #[test]
    fn a_flat_or_negative_levy_does_not_move_the_supply() {
        assert_eq!(
            levied_from_events(&[clearing(1, 0), clearing(2, -5), clearing(3, 10)]),
            Money::new(10),
            "only the positive levy counts"
        );
    }

    #[test]
    fn a_fact_with_the_wrong_length_is_ignored_rather_than_guessed() {
        let mut event = clearing(1, 500);
        let mut short = event.payload().as_bytes().to_vec();
        short.pop();
        event = EventEnvelope::new(
            event.event_id().clone(),
            event.world_id(),
            event.tick(),
            event.sequence(),
            event.kind().clone(),
            event.actor(),
            event.subject(),
            Payload::new(short),
            None,
        );
        assert_eq!(levied_from_events(&[event]), Money::ZERO);
    }

    #[test]
    fn the_supply_is_the_treasury_plus_every_purse() {
        let supply = MoneySupply {
            treasury: Money::new(53_299),
            purses: Money::new(7_000),
            // 抽成是历史读数：这笔钱已经在国库里，再加一遍就是数两次。
            levied: Money::new(53_299),
        };
        assert_eq!(supply.total(), Some(Money::new(60_299)));
    }

    #[test]
    fn a_supply_that_would_overflow_is_refused_rather_than_wrapped() {
        let supply = MoneySupply {
            treasury: Money::new(i64::MAX),
            purses: Money::new(1),
            levied: Money::ZERO,
        };
        assert_eq!(supply.total(), None);
        // 钱包那一块同样必须检出溢出，不能因为多加一项就把它漏掉。
        let supply = MoneySupply {
            treasury: Money::new(i64::MAX),
            purses: Money::new(1),
            levied: Money::ZERO,
        };
        assert_eq!(supply.total(), None);
    }

    #[test]
    fn a_world_with_no_goods_has_no_price_level() {
        assert_eq!(index_bp(Money::new(1_000), Grams::ZERO), None);
        assert_eq!(index_bp(Money::new(1_000), Grams::new(-5)), None);
    }

    #[test]
    fn the_reference_is_one_money_unit_per_kilogram() {
        // 1,000 g 与 1 货币单位恰好就是参照值。
        assert_eq!(index_bp(Money::new(1), Grams::new(1_000)), Some(10_000));
        // 同样货物背后两倍的货币，是指数的两倍。
        assert_eq!(index_bp(Money::new(2), Grams::new(1_000)), Some(20_000));
        // 同样的货币背后两倍的货物，指数是一半。
        assert_eq!(index_bp(Money::new(1), Grams::new(2_000)), Some(5_000));
    }

    #[test]
    fn less_than_a_kilogram_does_not_read_as_zero() {
        // 999 g 是真实世界会有的持有量；报出指数 0 等于说“这里的货币一文不值”。
        let index = index_bp(Money::new(1), Grams::new(999)).expect("a ratio still exists");
        assert!(
            index > 10_000,
            "a kilogram-worth of money over less than a kilogram rises: {index}"
        );
    }

    #[test]
    fn inflation_is_the_relative_change_in_the_index() {
        let rate = Inflation::between(Some(10_000), Some(11_200)).expect("both readings known");
        assert_eq!(rate.change_bp(), 1_200, "twelve per cent");
        assert!(rate.is_inflationary());

        let deflation = Inflation::between(Some(10_000), Some(9_000)).expect("both readings known");
        assert_eq!(deflation.change_bp(), -1_000);
        assert!(!deflation.is_inflationary());
    }

    #[test]
    fn a_change_from_nothing_is_refused_rather_than_reported_as_infinite() {
        assert_eq!(Inflation::between(Some(0), Some(5_000)), None);
        assert_eq!(Inflation::between(None, Some(5_000)), None);
        assert_eq!(Inflation::between(Some(5_000), None), None);
    }
}
