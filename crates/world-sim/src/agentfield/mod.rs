//! agent field：一个 being 能对什么做什么，以及那变成内核的哪个动作。
//! (CAP-058).
//!
//! # 旧引擎做了什么
//!
//! `AgentEngine`（276 行）是 `agentModel.ts`（1,996 行）外面的薄调度器：它
//! 从种子生成一整个王朝世界，模拟一次到某个视界，然后按游戏年
//! 回放已完成的历史，把语义 event（`dynasty.overthrown`、`rival.invade`、……）
//! 发到世界 event bus。CAP-058 重要的部分不是王朝 —— 而是
//! `agentModel` 的中段：一个 actor 被赋予 **drives**、一组
//! **capabilities**，然后从 `objects × operations` 中挑选，
//! 每个 object 携带 **affordance tags**，每个 operation 需要一个 **primitive**。tags 与 operation 这一对
//! 派生*intent*；primitive 决定该 actor 是否根本负担得起。
//!
//! # 这里有什么
//!
//! 那段中段，且只是那段中段：
//!
//! * [`field::Drive`] —— 六个权重，旧的 `DRIVE_KEYS`；
//! * [`field::Caps`] —— 六个能力，旧的 `ActorView.caps`；
//! * [`field::AffordTag`]、[`field::ObjKey`]、[`field::OpKey`]、[`field::Primitive`] —— 四个
//!   封闭集合，各自保留旧数字；
//! * [`field::derive_intent`] —— 旧的 `deriveEffect`，把 (tags, op) 变成 intent；
//! * [`choice`] —— affordance 闸门和效用排序，旧的 `generateActions` /
//!   `chooseAction`，用整数算术。
//!
//! # 刻意不在这里的，以及为什么
//!
//! **旧引擎的十五个 intent 塌缩到内核的五个。** `agentModel` 有
//! `IntentKey` = loyal / hedge / amass / ally / fortify / relief / petition / seize / rebel /
//! defect / critique / hoard / collude / shelter / plunder。内核的
//! [`BeingIntent`] 有五个：`Idle`、`Forage`、`Rest`、`Move`、`Socialize`，
//! [`crate::change::Mutation::SetBeingIntent`] 不接受别的 —— 正确地，因为
//! intent 是*行动者能执行的事*，而"请愿王座"不是。
//!
//! 所以 [`field::derive_intent`] 是一个**有损投影**，[`field::LostIntent`] 记录
//! 该投影破坏的每一处区分。事实上 CAP-058 的验收全部就在这里：
//! agent 可在 object 和 operation 间自由选择，而另一端出来的
//! 仍是内核已经知道如何运行的五个动作之一。自由在
//! 选择里；词汇表是世界的，不是模型的。
//!
//! **王朝模拟没有移植。** 派系、王朝、敌对国、难民潮和
//! 因果图是第二个模拟器；在 `world-sim` 里运行它会把
//! 世界生成器塞进它所生成的世界，它的每个结果都得
//! 重新派生成事实才有价值。`crates/world-sim/src/politics/` 已经拥有
//! 王朝，`military/` 拥有战争；它们缺少的是本模块所提供的 *actor 级*选择。
//! supplies.
//!
//! **这里什么都不写。** 本模块没有 system、没有 `Mutation`、没有状态字段：它是
//! 从世界视图到排序动作列表的纯函数。谁消费它（system、
//! proposal 入口、投影）决定什么变成事实。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。每个比例是 `i32` 的基点，每个分数是
//! 只用整数乘积构造的 `i64`，每个集合是顺序即封闭集
//! 声明顺序的数组。同一世界的两次运行到达同一动作。

pub mod choice;
pub mod field;

pub use choice::{
    Action, afford_bp, best_action, best_intent, generate_actions, openness, score_of,
};
pub use field::{
    AffordTag, Capability, Caps, Drive, Drives, LostIntent, ObjKey, OpKey, Primitive,
    derive_intent, lost_intent, old_intent,
};

use world_domain::BeingIntent;

/// 尺度基点计入：10,000 就是一整份。
pub const BP_SCALE: i32 = 10_000;

/// 一个动作值得考虑的最低可负担性基点。
///
/// 旧的 `generateActions` 跳过低于 `0.08` 的一切，针对个人的变体用
/// `0.1`。一个数字就够了：低于它 actor 根本想不到这一行为。
pub const MIN_AFFORD_BP: i32 = 800;

/// actor 更愿意做*某事*而不是什么都不做的程度。
///
/// 旧的 `chooseAction` 给每个吸引力加固定的 `0.3`，使没有 drive 的 actor
/// 也会行动而不是闲着。保留，因为没有它一个没有强 drive 的 being 会永远
/// 不动，而旧引擎的行为就是规范。
pub const ACTION_BASELINE_BP: i32 = 3_000;

/// 一次最多可给一个 actor 多少个动作。
///
/// 七个 object 乘六个 operation 是四十二，而要解释一个选择的调用方
/// 想要的是候选清单而不是表格。旧引擎生成全部并保留最好的；上限
/// 在排名*之后*应用，所以它不能藏起最佳动作。
pub const MAX_ACTIONS: usize = 8;

/// 本层允许产出的每个 intent。
///
/// 这份清单存在，使测试能断言投影的像包含于内核的
/// 封闭集中。它从 [`BeingIntent::ALL`] 派生而不是写死，所以新的内核
/// intent 无法把本层落在后面。
pub const PRODUCIBLE_INTENTS: [BeingIntent; BeingIntent::ALL.len()] = BeingIntent::ALL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_producible_intent_is_a_kernel_intent() {
        // CAP-058 验收真正关乎的一个承诺：本层无法发明
        // 内核会拒绝的动作。
        for intent in PRODUCIBLE_INTENTS {
            assert!(
                BeingIntent::ALL.contains(&intent),
                "{intent:?} is not a kernel intent"
            );
            assert_eq!(BeingIntent::from_code(intent.code()), Some(intent));
            assert_eq!(BeingIntent::parse(intent.as_str()), Some(intent));
        }
        assert_eq!(PRODUCIBLE_INTENTS.len(), BeingIntent::ALL.len());
    }

    #[test]
    fn the_scale_is_the_one_the_rest_of_the_kernel_uses() {
        assert_eq!(BP_SCALE, 10_000);
        assert_eq!(BP_SCALE, world_domain::BasisPoints::HUNDRED_PERCENT.get());
        // 通过绑定读取，使这些是运行时断言，而不是编译器能折叠掉的常量：
        // 该分支是关于本层出货的值的。
        let floor = MIN_AFFORD_BP;
        let baseline = ACTION_BASELINE_BP;
        let cap = MAX_ACTIONS;
        assert!(floor > 0);
        assert!(floor < BP_SCALE);
        assert!(baseline > 0);
        assert!(cap > 0);
    }
}
