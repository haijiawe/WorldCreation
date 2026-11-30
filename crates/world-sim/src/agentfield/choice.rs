//! 选择：一个行动者实际会考虑的四十二种行为中的哪些，以及它最终
//! 挑中哪一个（CAP-058）。
//!
//! 旧引擎的 `generateActions` 遍历 `objects × operations`，依据操作原语所需的能力
//! 计算可负担度，丢弃低于下限的一切，再按行动者的驱力
//! 与操作的风险对其余的评分，最后由 `chooseAction` 取最大值。这一切
//! 都在这里，且以整数实现。
//!
//! # 为何没有噪声
//!
//! 旧的 `chooseAction` 在排序前给每个分数加上 `noise(rng, w, eps)`，以免
//! 两个处境相同的行动者步调一致地行动。这里根本没有 `rng` 参数：
//! 调用方提供驱力与能力，而驱力与能力相同的两个行动者会做出相同的选择。
//! 这是**刻意的差异**，也正是本模块值得存在的属性——“同一个世界到达同一个
//! 选择”就是回放保证；若要去取系统的 `world_rng` 流，就必须以本纯函数之外的
//! 某个东西为键，才可能可回放。而*确实*拥有带键流的调用方（一个
//! 在 `SystemContext` 下运行的系统）可以通过改变驱力来加入自己的变化，
//! 旧引擎的大部分变化也正是放在那里。
//! 在那里。
//!
//! # 并列决胜
//!
//! 相同分数按声明顺序决胜：先对象，后操作，两者都按 wire-code
//! order. The old engine's `sort` was stable and its comment says plainly that "并列保持生成序"
//! （并列保留生成顺序），而生成顺序正是这个嵌套循环，因此
//! 这里的决胜规则是旧的，而非新发明的。

use world_domain::BeingIntent;

use super::field::{Caps, Drive, Drives, ObjKey, OpKey, derive_intent};
use super::{ACTION_BASELINE_BP, BP_SCALE, MAX_ACTIONS, MIN_AFFORD_BP};

/// 一个行动者此刻可以执行的一种行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    /// 它作用的对象。
    pub object: ObjKey,
    /// 将要执行的操作。
    pub op: OpKey,
    /// 该行为所变成的内核 intent。
    pub intent: BeingIntent,
    /// 行动者执行它的能力，以 basis points 计。
    pub afford_bp: i32,
    /// 行动者对其所服务之物的渴望程度，以 basis points 计。
    pub appeal_bp: i32,
    /// 它据此排序的确定性分数。
    pub score: i64,
}

impl Action {
    /// 供日志与测试使用的稳定文本形式：`"seize/throne"`。
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.op.as_str(), self.object.as_str())
    }
}

/// 一种行为的分数，由可负担度、吸引力与操作的风险得出。
///
/// 公式即旧的
/// `aff * (appeal + 0.3) - (1 - aff) * risk * 0.5`，整体乘以 `BP_SCALE`，
/// 使结果为整数。做不到一件事的行动者会把风险反复双重计入，
/// 而轻易能做到的行动者则不会。
#[must_use]
pub fn score_of(afford_bp: i32, appeal_bp: i32, risk_bp: i32) -> i64 {
    let afford = i64::from(afford_bp);
    let appeal = i64::from(appeal_bp) + i64::from(ACTION_BASELINE_BP);
    let risk = i64::from(risk_bp);
    let scale = i64::from(BP_SCALE);
    // afford * appeal 至多为 1e4 * 1.3e4；风险项至多为 1e4 * 0.45e4 / 2。两者都
    // 能宽裕地放进 i64，且两个除法都不会截断一个可能意外归零的值：
    // 风险项只会在风险为偶数时对偶数乘积做 `/ 2`，而向零截断
    // 与旧的浮点运算对非负乘积所做的正是同一件事。
    afford * appeal - (scale - afford) * risk / 2
}

/// 对 `object` 执行 `op` 的可负担度，以 basis points 计。
///
/// 可负担度是两个读数的乘积：行动者在操作所需原语上的能力，
/// 以及对象对施加操作本身的开放程度。旧引擎把第二个
/// 数字当作世界的实时函数（`OBJECTS[].open`）；这里是
/// [`Self::openness`]，一张封闭表，因为本模块没有世界可读——
/// 拥有世界的调用方可以按比例缩放结果。
#[must_use]
pub fn afford_bp(caps: &Caps, op: OpKey, object: ObjKey) -> i32 {
    let mean = i64::from(caps.mean(op.primitive().need()));
    let open = i64::from(openness(object));
    let scale = i64::from(BP_SCALE);
    let product = mean * open / scale;
    i32::try_from(product.clamp(0, scale)).unwrap_or(BP_SCALE)
}

/// 对象对施加操作的开放程度，以 basis points 计——旧的 `OBJECTS[].open`，冻结。
///
/// The old values were functions of the world (the throne is as open as the sovereign is weak);
/// 这就是那些函数在一个静止的世界中所返回的值。在此保留一个常量，
/// 正是本模块保持纯粹的原因；拥有真实世界的调用方传入自己的数字。
#[must_use]
pub const fn openness(object: ObjKey) -> i32 {
    match object {
        ObjKey::SelfGround => 8_000,
        ObjKey::Throne => 4_000,
        ObjKey::Treasury => 5_500,
        ObjKey::People => 6_000,
        ObjKey::Rivals => 5_000,
        ObjKey::Border => 5_500,
        ObjKey::Retainers => 6_000,
    }
}

/// 所有值得考虑的行为，最优者在前。
///
/// Deeds below [`MIN_AFFORD_BP`] are not generated at all — the old engine's "做不到的不会去想"
/// （做不到的事不会被想到）。列表在排序*之后*才截断到 [`MAX_ACTIONS`]，
/// 因此上限不会藏起最优行为。
#[must_use]
pub fn generate_actions(drives: &Drives, caps: &Caps) -> Vec<Action> {
    let mut actions: Vec<Action> = Vec::new();
    for object in ObjKey::ALL {
        for op in OpKey::ALL {
            let afford = afford_bp(caps, op, object);
            if afford < MIN_AFFORD_BP {
                continue;
            }
            let appeal = drives.appeal(op.serves());
            actions.push(Action {
                object,
                op,
                intent: derive_intent(object.tags(), op),
                afford_bp: afford,
                appeal_bp: appeal,
                score: score_of(afford, appeal, op.risk_bp()),
            });
        }
    }
    // 最优者在前，并列按生成顺序：`sort_by_key` 是稳定排序，
    // 而上文的生成顺序以对象为外层、操作为内层，也就是旧的嵌套循环。
    actions.sort_by_key(|action| std::cmp::Reverse(action.score));
    actions.truncate(MAX_ACTIONS);
    actions
}

/// 行动者挑中的那一种行为，或在什么都负担不起时为 `None`。
#[must_use]
pub fn best_action(drives: &Drives, caps: &Caps) -> Option<Action> {
    generate_actions(drives, caps).into_iter().next()
}

/// 行动者会选择的内核 intent，或在它什么都负担不起时为 `None`。
///
/// `None` 不是 `Idle`：什么也做不了的行动者，与选择
/// 什么都不做的行动者并不相同，旧引擎也做了区分（它的兜底是一个编造的
/// `{obj: 'self', op: 'hold'}`，`afford: 0.5`，在此那将是一个被捏造出来的
/// 有能力的行动者）。没有可选项的行动者该做什么，由调用方决定。
#[must_use]
pub fn best_intent(drives: &Drives, caps: &Caps) -> Option<BeingIntent> {
    best_action(drives, caps).map(|action| action.intent)
}

/// 一张驱力表与一张能力表，与旧引擎形态的行动者会拥有的相符。
///
/// 旧的 `viewOfClan` / `viewOfGeneral` / `viewOfAggregate` 用实时的世界数字构建它们。
/// 本构造函数是静止版本，供测试以及那些有行动者但
/// 没有世界的调用方使用：一个驱力取给定权重，其余全为零。
#[must_use]
pub const fn focused(drive: Drive, weight_bp: i32) -> Drives {
    Drives::only(drive, weight_bp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentfield::field::Capability;

    fn all_round() -> Caps {
        Caps {
            values: [BP_SCALE; crate::agentfield::field::Capability::COUNT],
        }
    }

    #[test]
    fn a_capable_actor_considers_many_deeds_and_a_hopeless_one_considers_none() {
        let driven = focused(Drive::Power, BP_SCALE);
        let capable = generate_actions(&driven, &all_round());
        assert!(!capable.is_empty());
        assert!(capable.len() <= MAX_ACTIONS);
        // 最优者在前。
        for pair in capable.windows(2) {
            assert!(pair[0].score >= pair[1].score, "the list is not sorted");
        }
        // 没有任何能力的行动者什么也做不了。
        assert!(generate_actions(&driven, &Caps::none()).is_empty());
        assert!(best_action(&driven, &Caps::none()).is_none());
        assert!(best_intent(&driven, &Caps::none()).is_none());
    }

    #[test]
    fn the_cap_is_applied_after_ranking_so_the_best_deed_survives() {
        // 完整交叉积是四十二种行为；一个有驱力的能干行动者看到的超过
        // 上限，而最优的那一个仍在首位。
        let driven = focused(Drive::Security, BP_SCALE);
        let capable = all_round();
        let mut counted = 0;
        for object in ObjKey::ALL {
            for op in OpKey::ALL {
                if afford_bp(&capable, op, object) >= MIN_AFFORD_BP {
                    counted += 1;
                }
            }
        }
        assert!(counted > MAX_ACTIONS, "the arm is not exercising the cap");
        let listed = generate_actions(&driven, &capable);
        assert_eq!(listed.len(), MAX_ACTIONS);
        assert_eq!(
            best_action(&driven, &capable).map(|a| a.score),
            Some(listed[0].score)
        );
    }

    #[test]
    fn what_an_actor_wants_changes_what_it_picks() {
        // 同样的能力、四种不同的驱力：四种不同的首选。这正是
        // 驱力表存在的全部理由，因此要断言而非假设。
        let capable = all_round();
        let mut chosen = std::collections::BTreeSet::new();
        for drive in Drive::ALL {
            let action = best_action(&focused(drive, BP_SCALE), &capable).expect("an action");
            chosen.insert((action.op, action.object));
        }
        assert!(
            chosen.len() >= 2,
            "every drive picked the same deed: the drive table is decorative"
        );
    }

    #[test]
    fn a_wealthy_actor_can_afford_what_a_penniless_one_cannot() {
        // `shift` 需要财富与影响力，因此富有的行动者能成长，贫穷的不能。
        let rich = Caps::only(Capability::Wealth, BP_SCALE);
        let poor = Caps::only(Capability::Force, BP_SCALE);
        assert!(afford_bp(&rich, OpKey::Grow, ObjKey::Treasury) >= MIN_AFFORD_BP);
        assert!(afford_bp(&poor, OpKey::Grow, ObjKey::Treasury) < MIN_AFFORD_BP);
        // 单凭暴力即可打开 `seize`，它需要暴力与影响力。
        assert!(afford_bp(&poor, OpKey::Seize, ObjKey::Rivals) >= MIN_AFFORD_BP);
    }

    #[test]
    fn the_score_falls_with_risk_and_rises_with_appeal() {
        let base = score_of(5_000, 3_000, 0);
        assert!(
            score_of(5_000, 3_000, 4_500) < base,
            "risk did not cost anything"
        );
        assert!(score_of(5_000, 5_000, 0) > base, "more appeal did not help");
        assert!(
            score_of(8_000, 3_000, 0) > base,
            "more affordable did not help"
        );
        // 什么都负担不起的行动者，对任何有风险的行为都得负分，对无风险的
        // 行为得零分：风险项就是全部成本，而 `avoid` 没有风险。
        assert!(score_of(0, 3_000, 4_500) < 0);
        assert_eq!(score_of(0, 3_000, 0), 0);
        assert_eq!(score_of(0, 0, 0), 0);
    }

    #[test]
    fn ties_are_broken_by_declaration_order() {
        // 两个开放度相同、标签也相同的对象会并列；wire-code 顺序中
        // 较早者必须在前。`self`（0）与 `retainers`（6）标签不同，因此
        // 并列直接在生成顺序上检查。
        let driven = Drives::none();
        let capable = all_round();
        let listed = generate_actions(&driven, &capable);
        for pair in listed.windows(2) {
            if pair[0].score == pair[1].score {
                let left = (pair[0].object.code(), pair[0].op.code());
                let right = (pair[1].object.code(), pair[1].op.code());
                assert!(
                    left < right,
                    "equal scores came out of declaration order: {left:?} then {right:?}"
                );
            }
        }
    }

    #[test]
    fn a_label_names_the_deed_in_wire_text() {
        let action = Action {
            object: ObjKey::Throne,
            op: OpKey::Seize,
            intent: derive_intent(ObjKey::Throne.tags(), OpKey::Seize),
            afford_bp: 5_000,
            appeal_bp: 5_000,
            score: 0,
        };
        assert_eq!(action.label(), "seize/throne");
        assert_eq!(action.intent, BeingIntent::Socialize);
    }
}
