# JOB-0046 — Agent 场（CAP-058）：可作用物 × 操作 → 内核意图

> 状态：`completed`（**本批施工已完成**）—— 能力判定为 **partial**（见 `verification.md` §9）。
> 施工状态看下面的 Owned paths / 验收命令 / 变异是否做完；能力判定看 `docs/06-feature-matrix.md` §1.1 的 CAP-058 现状列。
> 两者不是同一句话。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0046 |
| 能力 | CAP-058 Agent 社会发展引擎 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `5a08b74` |
| schema 影响 | **无**。`SchemaVersion` 仍 5；本批**没有任何状态字段、没有任何系统、没有任何 `Mutation` 变体** |
| 注册表影响 | **无**。系统仍 **37**，冲突集仍 **523**——这是一个纯逻辑模块，不注册 |

## Owned paths（本次只动这些）

- `crates/world-sim/src/agentfield/{mod,field,choice}.rs`（新建）
- `crates/world-sim/src/lib.rs`（加一行 `pub mod agentfield;`）
- `crates/world-sim/tests/agentfield.rs`（新建，13 条集成测试）
- `jobs/JOB-0046-agent-field/**`

## Forbidden paths（本次没有写）

- `crates/world-sim/src/state.rs`：加字段 = 升 `SchemaVersion`。
- `crates/world-sim/src/change.rs`：**没有新增 `Mutation`**。
- `crates/world-sim/src/systems/mod.rs`：**没有注册新系统**，本模块不是系统。
- `crates/world-sim/src/proposal.rs`：本批**没有**把推导出的意图接进提案通道（那是 §8 记录的可选下一步）。
- `crates/world-domain/src/proposal.rs`：`BeingIntent` 的五个变体是**既有**契约，本批只读它。
- `crates/app-api/**`、`apps/**`、`packages/**`、`tools/**`、`services/**`。

## 六条不可违反的不变量

1. **本模块是纯函数，不是系统**：没有 `System` 实现、没有 `run`、不碰 `WorldState`、不取 `world_rng`。签名只吃 `(drives, caps)`，只吐 `Vec<Action>` / `Option<BeingIntent>`。
2. **投影必须落进内核的闭集**。`derive_intent` 的像必须含于 `BeingIntent::ALL`（5 个）。这条是 CAP-058 的验收本身：agent 可以自由选择对象与操作，但**出来的东西必须是世界已经知道怎么执行的动作**。
3. **有损必须被点名**。15 个旧意图 → 5 个内核意图，10 个区别被吸收；每一个都能用 `lost_intent(intent)` 反查回来，且 `Σ lost_intent(i).len() == LostIntent::COUNT` 由测试钉死。
4. **能力门槛不能伪造**。`generate_actions` 丢掉 `afford_bp < MIN_AFFORD_BP` 的组合；`best_action` 在无路可走时返回 `None`，**不得**造一个假的 `{self, hold}` 兜底（旧引擎正是这么做的）。
5. **上限在排序之后**。`MAX_ACTIONS` 的截断必须发生在排名之后，否则短名单里剩下的都是表头几个对象。
6. **同输入必得同输出**。没有 `rng`、没有时钟、没有浮点、没有 `HashMap`；两两相等的分数按封闭集的声明序（对象码、再操作码）打破。

## 冻结项（施工中不改）

- `SchemaVersion` 仍 **5**；系统仍 **37**；冲突集仍 **523**；两条金样未重生成。
- 旧引擎的六个驱动、六个能力、十七个可作用性标签、七个对象、六个操作、六个原语、十五个旧意图——**码值全部沿用旧声明序**，只追加不重编号。
- `OPS[].risk`：`seize 0.45` / `grow 0.15` / `hold 0.05` / `exchange 0.15` / `avoid 0.0` / `speak 0.15`（本仓按基点写）。
- `OPS[].serve` 六张表逐条搬运（`seize {power .55, autonomy .45, security .35}` 等）。
- `MIN_AFFORD_BP = 800`（旧 `generateActions` 的 `0.08`）、`ACTION_BASELINE_BP = 3_000`（旧 `chooseAction` 的 `+0.3`）、`MAX_ACTIONS = 8`。
- **不搬王朝推演**：`agentModel.ts` 的 1,996 行（世家/将领/敌国/难民/因果图）不进本仓。

## 验收命令（全部必须 exit 0）

```
cargo test -p world-sim --all-targets --no-fail-fast
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test -p worldctl --test golden
```

## 变异要求

≥6 条真红（含至少一条 relaxation 型）。证据放 `_mutations/`，驱动脚本不复用（`finally` 无条件还原 + 逐文件 SHA-256 核对 + `post-restore` 必须绿）。

## 回滚点

`5a08b74`（JOB-0045 收口）。`git reset --hard 5a08b74` 即回到 37 系统 / 523 冲突 / 870 passed 的状态。
