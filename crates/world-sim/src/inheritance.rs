//! 钱在代际之间转：出生时由长辈给一笔，寿终时把钱交给继承人（JOB-0111）。
//!
//! # 为什么要这一条
//!
//! 钱在世界里只有一个入口：造世界时发给第一批居民的「开局钱包」
//! （app-api 的 GENESIS_PURSE）。此后每一文钱都只能在人、市场与国库之间转手，
//! 总量必须恒定。于是两件事必须说清楚，否则总量会凭空变：
//!
//! 1. **出生的孩子哪来的钱**：不能凭空发，只能是他父母（同地点的育龄居民）从自己钱包里
//!    分出来的一小笔。这是赠予，不是发行；
//! 2. **死了的人钱包去哪**：不能跟着人一起消失，否则钱就烧掉了。交给同地点的活人（遗产），
//!    一个人都没有时归国库。
//!
//! # 这一层只放规则，不放写入
//!
//! 本模块只回答「给多少」「分给谁」这两个纯函数问题，一条变异都不发：谁在什么时候调用它、
//! 合并不合并同 tick 的多次写入，都是调用方（人口系统与年龄系统）的事。这样规则可以单独
//! 测，也不会因为某天两个系统想用不同口径而互相牵制。

use world_domain::Money;

/// 出生时从长辈钱包里分出多少：万分之千，即十分之一。
///
/// 十分之一是个刻意的选择：既能让新生儿一落地就有一点自己的钱（他第一顿饭得付得起），
/// 又不会把父母的积蓄一次掏空——一个家庭连着生几个孩子，也不至于把长辈自己饿死。
pub const NEWBORN_SHARE_BP: i32 = 1_000;

/// 出生赠予的上限，单位与 [Money] 相同。
///
/// 没有上限时，富人家里出生的孩子一落地就比穷人一生攒得还多，那会把「开局钱包」这件
/// 事变成血统继承的放大镜。上限让赠予保持在「够用」的量级：够吃几十顿饭。
pub const NEWBORN_PURSE_CAP: i64 = 200;

/// 万分比的底数。
const BP_SCALE: i64 = 10_000;

/// 一个长辈应当分给新生儿多少钱。
///
/// 算法：父母的余额乘 [NEWBORN_SHARE_BP]，再封顶到 [NEWBORN_PURSE_CAP]，负余额按零算。
/// 余额本来就少的时候，按比例给的数会向下取整到零——这时孩子拿零文，
/// 而不是让父母倒欠（这个切片没有债务）。
#[must_use]
pub fn newborn_gift(parent_purse: Money) -> Money {
    let share = parent_purse
        .get()
        .max(0)
        .saturating_mul(i64::from(NEWBORN_SHARE_BP))
        / BP_SCALE;
    Money::new(share.clamp(0, NEWBORN_PURSE_CAP))
}

/// 把一份遗产按人头平分，余数给第一个继承人。
///
/// 返回的向量长度恒等于 heirs（heirs 为零时返回空向量），各项之和恰好等于 total：
/// 这一点由调用方的守恒断言盯着，所以这里宁可把除不尽的零头塞给第一个人，也不四舍五入。
#[must_use]
pub fn heir_shares(total: Money, heirs: usize) -> Vec<Money> {
    if heirs == 0 {
        return Vec::new();
    }
    let count = i64::try_from(heirs).unwrap_or(i64::MAX);
    let total = total.get().max(0);
    let base = total / count;
    let remainder = total - base.saturating_mul(count);
    let mut shares = vec![Money::new(base); heirs];
    if let Some(first) = shares.first_mut() {
        *first = Money::new(base.saturating_add(remainder));
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_gets_a_tenth_of_the_purse_up_to_the_cap() {
        assert_eq!(newborn_gift(Money::new(1_000)), Money::new(100));
        assert_eq!(newborn_gift(Money::new(500)), Money::new(50));
        // 十分之一超过上限，只给上限。
        assert_eq!(newborn_gift(Money::new(10_000)), Money::new(200));
    }

    #[test]
    fn a_purse_too_thin_gives_nothing_rather_than_a_debt() {
        assert_eq!(newborn_gift(Money::ZERO), Money::ZERO);
        assert_eq!(newborn_gift(Money::new(5)), Money::ZERO);
        assert_eq!(newborn_gift(Money::new(-40)), Money::ZERO);
    }

    #[test]
    fn an_estate_is_split_evenly_and_the_remainder_goes_first() {
        let shares = heir_shares(Money::new(100), 3);
        assert_eq!(shares, vec![Money::new(34), Money::new(33), Money::new(33)]);
        let total: i64 = shares.iter().map(|share| share.get()).sum();
        assert_eq!(total, 100);
    }

    #[test]
    fn an_estate_without_heirs_is_empty_and_nothing_is_invented() {
        assert!(heir_shares(Money::new(500), 0).is_empty());
        assert_eq!(heir_shares(Money::ZERO, 2), vec![Money::ZERO, Money::ZERO]);
        let shares = heir_shares(Money::new(-10), 2);
        assert_eq!(shares.iter().map(|share| share.get()).sum::<i64>(), 0);
    }
}
