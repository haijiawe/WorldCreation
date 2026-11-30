# R31 玩家命令闭环 契约

## 1. 身份与状态

- job_id：r31-player-command
- 状态：in_progress
- owner：MainAgent
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R27（户/家庭）、R28（城市）、R29（健康）、R30（十年回放）；无待决 OPEN 阻塞本批
- 是否可与其他 job 并行：no；原因：触碰 `world-sim` 的 `session.rs`、`applier.rs` 与 `apps/studio`，是本轮唯一在跑的批次
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

玩家在 Studio 面板或 `worldctl command` 里下一条命令，世界在下一个 tick 的输入阶段落地为**事实**（状态改变 + `command.accepted`/`command.rejected` 事件），失败有稳定错误码、重复提交不产生第二条事实。

### 对应 capability

- `CAP-122`（新登记）：玩家命令与交互闭环——命令 kind、payload 编码、提交入口、审计事件、失败码
- `CAP-043`：税收、财政、经济周期——本批让"税率"可被玩家改、"财政"可以出账（转移支付），补上"只进不出"
- `CAP-002`：类型安全 IPC、事件、命令取消——本批交付端到端命令往返（取消仍不做）

### 非目标

- 不做：建造/招募/战争宣言/外交动作/多人、命令取消与撤销、命令排队 UI、跨进程幂等、命令权限分级（本批只有 `Source::User` 一种来源）。
- 不做：新 `Mutation`（全部复用已存在的 `SetMarketTaxRate` / `AddPolityTreasury` / `SetBeingPurse` / `SetBeingIntent`），不升 `SchemaVersion`。
- 不属于本批但发现的问题记录位置：`docs/09` 新增 OPEN-48（命令的跨进程幂等与权限分级）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-domain/src/command.rs            （新）
crates/world-domain/src/lib.rs                （只加 mod/pub use）
crates/world-sim/src/command.rs               （新）
crates/world-sim/src/lib.rs
crates/world-sim/src/session.rs
crates/world-sim/src/applier.rs               （只加 SetBeingIntent 的第三个白名单通道）
crates/app-api/src/command.rs                 （新）
crates/app-api/src/lib.rs
crates/app-api/src/error.rs                   （只加错误码映射，若需要）
tools/dev/worldctl/src/commands.rs
tools/dev/worldctl/src/main.rs                （只加子命令分发）
apps/studio/src-tauri/src/lib.rs              （加 player_command 一个 Tauri 命令）
apps/studio/src/**                            （命令面板、api client、类型、测试）
jobs/r31-player-command/**
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
docs/16-remaining-work-queue.md
README.md
HANDOVER.md
AGENTS.md
```

### Forbidden paths（即使相关也不改）

```text
crates/world-store/**            （不改快照/归档格式）
crates/fate-engine/**、crates/world-hydro/**
crates/world-sim/src/systems/**  （不改任何系统；命令只在输入阶段写入）
crates/agent-runtime/**、model-client/**
docs/11-open-work.md             （本批不改待办汇总）
gen/**、docs/agent-map.md        （生成物，只跑检查不手改）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**。命令不新增状态字段（幂等缓存只在会话内存），事件追加进既有 `Narrative.events`，schema 仍 31。
- 若 yes：不适用。

## 4. 输入与约束

- 必读文档：`docs/05` §6.1（命令信封）、`docs/08`（安全能力）、`docs/13` R30 小节、`docs/14` R30 段
- 相关 ADR：ADR-0004（核心重写）
- 当前数据/快照版本：schema 31、generator 4、201 段 / 3,934 passed
- 不可违反的不变量：
  - 同步 tick 永不等待 LLM；命令不触网。
  - 命令只能通过 `world-sim` 的输入阶段落地；系统不得产生 `SetBeingIntent`。
  - 同构建、同初始快照、同输入日志 → 同 `state_hash`；命令的 changes 必须被复现（`replay_to` 覆盖）。
  - `polity.treasury + Σ purses` 只因抽税增加；本批的转移支付只搬运、不创造。
- 未决事项及采用的默认：跨进程幂等不做（会话内幂等），登记 OPEN-48；命令来源只有 `Source::User`。
- 安全能力：命令不带文件/网络/模型访问；Tauri 侧沿用 `call_app_api` 的 correlation id 与错误映射。
- 禁止引入的依赖/技术：不加 crate、不用 serde 编码 payload（手写定长，与 `BeingActionPayload` 一致）。

## 5. 设计摘要

### 模块与依赖边

`world-domain::command`（kind 常量 + 三个定长 payload）← `world-sim::command`（evaluate/land）← `world-sim::session`（submit/queue/advance/replay）← `app-api::command` ← Tauri `player_command` ← React 面板；CLI 走 `worldctl command`。

### 状态写者

- 新通道 `SYSTEM_PLAYER_COMMAND: SystemId = SystemId::new(1001)`，只在 `Stage::ValidateInputs` 落地。
- `applier.rs` 的 `SetBeingIntent` 白名单从两个扩到三个（proposal 接入、cognition、玩家命令）；其他 mutation 的权限不变。
- 落地复用 `applier::apply`，`ApplyContext { tick: 落地 tick, system_id: 1001, stage: ValidateInputs }`。

### 新命令/事件/proposal

| kind | payload（定长，schema 1） | 字节 | 落地 changes | 领域失败码 |
|---|---|---|---:|---|
| `set_market_tax` | `location: EntityId` + `tax_bp: u16` | 19 | `SetMarketTaxRate` | `UNKNOWN_LOCATION`、`TAX_OUT_OF_RANGE` |
| `treasury_grant` | `being: EntityId` + `amount: i64` | 25 | `AddPolityTreasury{-amount}` + `SetBeingPurse{being, purse+amount}` | `UNKNOWN_BEING`、`AMOUNT_NOT_POSITIVE`、`TREASURY_INSUFFICIENT` |
| `order_being` | `being: EntityId` + `intent: u8` | 18 | `SetBeingIntent` | `UNKNOWN_BEING`、`INTENT_OUT_OF_RANGE` |

- 事件：`command.accepted`（payload = `[schema][kind 长度 u8][kind][command_id 长度 u16][command_id]`，caused_by `CausedBy::Command`，actor `EventActor::User`）；`command.rejected`（payload 同构 + 拒绝码）。
- 校验顺序（第一个失败胜出，固定）：世界不符 → 重复（会话缓存）→ `issued_at_tick > 当前 tick` → `expected_revision` 不符 → kind 未知 → payload 解码失败 → 领域校验。

### 失败与降级

- 被拒绝的命令不是会话错误：返回 `CommandOutcome::Rejected { code, detail }`，`command.rejected` 事件与计数器各一次。
- 会话状态非法（Closed/Failed/Saving）返回 `SessionError::IllegalTransition`。
- 落地失败（如叙事序号溢出）与 proposal 相同：整个 tick 回滚。

### 性能规模与最坏输入

- 每条命令 ≤ 3 个 mutation；会话内缓存 ≤ 数千条（命令是人工操作，量级远小于 proposal）。
- 不新增每 tick 扫描；`evaluate` 只读 `meta`、目标实体与国库。

### 回滚方案

- 移除 `command` 模块与 `submit_command` 入口、恢复 `SetBeingIntent` 双通道白名单；命令不写状态字段，旧快照仍可加载（schema 未变）。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试 |
|---|---|---|---|
| `proposal.rs:339-447` | 外部输入固定顺序裁决、接受即同 change set 写事实 | 命令沿用同一形态，顺序见上 | `submit_command_*` 单测 |
| `applier.rs:289-313` | `SetBeingIntent` 只允许输入通道 | 增加玩家通道，其余仍拒绝 | `a_system_cannot_write_an_intent` 沿用 + 新白名单断言 |
| `advance:883-902` | 输入 changes 在 tick 前落地并记录用于 replay | 命令 changes 与 proposal 同一队列/落地/replay 路径 | `a_command_survives_replay` |
| `law.rs:619`、`consumption_system.rs:375` | `tax_bp` 已被征税逻辑消费 | 改税率会真实改变税收与国库 | 真实世界：设 800bp 后一年 `tax_bp` 与国库变化 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：三条命令各一条（状态真的变了 + `command.accepted` 事件 + `CausedBy::Command`）。
- 边界/失败：世界不符、重复（幂等）、未来 tick、revision 不符、未知 kind、payload 长度/schema/越界、目标不存在、国库不足。
- 确定性/golden：`kernel-vectors` 若含命令信封则重钉；`world-golden` 不应变化（无命令时不改世界）。
- 回放/存档：命令落地后 `replay_to` 无分叉；保存/重开世界后税率仍是新值。
- 权限/安全：系统写 `SetBeingIntent` 仍被拒；`Source::User` 之外的来源被拒（若实现）。
- UI/E2E：Studio 面板发出命令 → 结果行出现；`tsc --noEmit` + `vitest run` 通过。
- 性能：不新增基准；记录命令往返耗时（人工操作量级）。

### 验收命令

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -D warnings
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
just check-generated / check-boundaries / check-assets
cargo run -p kernel-vectors -- --check / world-golden -- --check / repo-map -- --check docs/agent-map.md
node .tmp/verify-grid-audit.mjs
worldctl：new → command set_market_tax → tick 8760 → info/replay
apps/studio：tsc --noEmit、vitest run
```

### 完成定义

- `CAP-122` 有真实入口（Tauri 命令 + CLI）与真实世界证据；`CAP-043` 的"只进不出"缺口在矩阵里改为"可出账（转移支付）"。
- 无越界依赖，生成物无 diff。
- 命令落地后 replay 无分叉；世界重开后税率保持。
- `verification.md` 写清实测/推断/未验证/偏差；跨进程幂等、权限分级明确登记 OPEN-48。

## 7. 风险与恢复

- 主要风险：给 `SetBeingIntent` 加第三个写者会削弱"只有输入通道写 intent"的性质——用白名单断言与"系统仍被拒"测试守住。
- 失败检测：replay 分叉、`state_hash` 变化超出预期、命令重复产生第二条事件。
- 回滚步骤：见 §5；提交为单批 `feat(r31)`，文档单独一条。
- 备份/数据恢复：真实世界目录留在 `jobs/r31-player-command/`，可重跑。
- 需要人工确认的门：无（不涉及不可逆边界）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crates/world-sim/src/command.rs`（命令表扩展点）、`app-api::command`（DTO）、Tauri `player_command`。
- 下一 job 入口：R32 千人与桌面端到端；命令的权限分级/取消/跨进程幂等在 OPEN-48。
- 若阻塞：无。
