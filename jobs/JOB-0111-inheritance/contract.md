# JOB-0111 契约：钱在代际之间转

## 1. 身份

- 工单：JOB-0111（不进 docs/12 原阶段表，属经济层的收口，排在 JOB-0108「钱的闭环」之后）。
- 触发：用户 m13517 指出「新生儿哪来的钱，都是长辈给的，符合逻辑点好不好」。把「出生就发钱」当缺口的写法本身就是设计错误；JOB-0111 把它改成转账。
- 回滚点：JOB-0110 的绑定提交 `752885afb79626980511e4dfd2b80e11396de1d0`。

## 2. 目标

- **A 出生要钱，钱从长辈手里出。** 同地点、育龄（`aging::is_fertile`）的活人每人出「自己钱包的十分之一、封顶 200 文」；钱包太薄就出 0，不欠债、不印钱。
- **B 人死了钱要交出来。** 寿终（`aging_system` 判的寿命）与饿死（`needs_system` 判的饥饿）都算；钱分给同地点还在世的人，一个都没有才归国库；死者户头清零。
- **C 一分钱不许新印。** `tests/population/tests/money.rs` 的判据「600 tick 内货币总量增长正好为 0」必须继续成立。
- **D 不许吃掉别的东西。** 存活、出生、死亡、地点、运量这些读数一位都不能变——钱只影响「谁买得起」，不影响「谁活着」。
- **E 规则要能被单测钉住。** 赠予与分产都是纯函数，放在 `crates/world-sim/src/inheritance.rs`，各有正反例。

## 3. 范围与所有权

**Owned（本单可以改）**

- `crates/world-sim/src/inheritance.rs`（新建）与 `crates/world-sim/src/lib.rs` 的模块注册。
- `crates/world-sim/src/systems/population_system.rs`（出生出资）。
- `crates/world-sim/src/systems/aging_system.rs`（遗产结算）。
- `crates/world-sim/src/applier.rs` 的 `require_being_or_planned_birth` 与 `SetBeingPurse` 校验。
- 冲突表 `crates/world-sim/tests/registry_validation.rs`（aging 的 META 变了，必须重钉）。
- `tests/population/baseline.json`（抽成与 `state_hash` 变了，必须重钉并写清原因）。
- 文档：本目录、`docs/03`、`docs/06`、`docs/11`、`docs/12`、`README.md`。

**Forbidden（本单不许碰）**

- 不新增系统、不改系统数量（仍 46），不动 `SchemaVersion`（仍 17）。
- 不改 `Mutation` 的变体与 ordinal（`SetBeingPurse` 仍 25、`AddBeing` 仍 17）。
- 不改 `crates/app-api/**`、`apps/studio/**`、`packages/contracts/**`、`assets/content/**`。
- 不实现家庭/户、抚养义务、遗弃、继承顺序、遗嘱、遗产税——这些都记在 `docs/11` §24。

## 4. 输入与约束

1. 赠予必须**先从长辈账上扣**再去写孩子，一 tick 一个长辈只许一条 `SetBeingPurse`（同一个 change set 里重复写同一字段会被 `DuplicateWrite` 拒）。
2. 同一 tick 出生的多个人按 `slot` 轮流出资；长辈列表按 `EntityId` 升序取，保证确定性。
3. 遗产必须**当天结清零**：寿终的人立刻结，饿死的人由下一次 `aging_system` 补结（`needs_system` 不写钱包）。
4. 继承人集合 = 同地点 `alive == true` 且不在本 tick 死亡名单里的人；一个都没有则整笔进国库。
5. 分产均分，余数给 `EntityId` 最小的那个（`heir_shares` 的约定），保证同一状态必得同一结果。
6. 同一继承人可能同时继承几个人：先在内存 `BTreeMap` 里累加，末尾统一写一次。
7. 所有金额用 `Money`，不做饱和之外的隐式转换；负数一律按 0 处理。
8. 新生儿钱包写入必须能过 applier 校验：`require_being_or_planned_birth` 允许「本 change set 里正在被 `AddBeing` 创建的那一个 id」。

## 5. 行为提取

| 场景 | 期望行为 |
| --- | --- |
| 长辈钱包 1,000 文，生一个孩子 | 孩子 100 文，长辈 900 文 |
| 长辈钱包 10,000 文，生一个孩子 | 孩子 200 文（封顶），长辈 9,800 文 |
| 长辈钱包 5 文 | 孩子 0 文，长辈一条钱包写入都不产生 |
| 同地点没有育龄长辈 | 孩子 0 文，不报错 |
| 一人寿终、钱包 300 文、两个活人 | 死者清零，两个活人各 150 文 |
| 一人寿终、无活人同住 | 死者清零，250 文进国库 |
| 同一天死两个人、只剩一个活人 | 两笔遗产都归唯一的活人 |
| 饿死了一天、钱包 90 文 | 次日结清，90 文给同地点活人 |
| 已经死掉且钱包为 0 | 不再写任何钱包（幂等） |

## 6. 验收命令

- `cargo test -p world-sim --lib inheritance`（4 条纯函数单测）
- `cargo test -p world-sim --lib aging`（26 条，含遗产 4 条）
- `cargo test -p world-sim --lib population`（含出生赠予 3 条）
- `cargo test -p world-sim --test registry_validation`（冲突集 735）
- `cargo test --manifest-path tests/population/Cargo.toml --test money`（总量增长为 0）
- `cargo test --manifest-path tests/population/Cargo.toml --test baseline`（六组带宽）
- `just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

- 新建 `crates/world-sim/src/inheritance.rs` 与模块注册。
- `population_system` 出资、`aging_system` 分产、`applier` 放行新生儿钱包。
- 11 条新单测（inheritance 4 + aging 4 + population 3）。
- 冲突表 733 → 735；六组 baseline 重钉（只有抽成与 `state_hash` 变）。
- `jobs/JOB-0111-inheritance/{contract,verification}.md`、`docs/03`、`docs/06`、`docs/11`（§19 改写 + 新 §24）、`docs/12`、`README.md`。

## 8. 风险与回滚

- 风险一：赠予让长辈更快变穷，可能压低后续消费与抽成。实测抽成反而上升（镇上一直有人付得起），但这是「钱不再断流」的结果，不是赠予本身的好坏。
- 风险二：一 tick 内 multiple writers 撞同一只钱包（`consumption`/`law`/`trade`/`bureaucracy` 都写）。applier 会整步失败而不是记错账；六组对照没有撞上，但这只是没观测到。
- 风险三：饿死的补结晚一天，期间那笔钱在总量里还在、花不出去。
- 回滚：`git revert` 本单实现提交即可；回滚点是 `752885af`，`baseline.json` 与冲突表会同时回到 733 与旧抽成。
