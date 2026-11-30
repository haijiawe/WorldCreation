# R31 玩家命令闭环 验收记录

状态：**passed（D2，命令管道 + Studio 面板 + 真实世界证据；跨进程输入重放未做，见 §5、§6）**
日期：2026-11-29
分支：`main`
HEAD（开工时）：`576ad1c`（R30 记录提交号）
本批提交：见 §9（提交后回填）

## 1. 交付内容

| 层 | 文件 | 内容 |
|---|---|---|
| 领域 | `crates/world-domain/src/command.rs`（新） | 三条命令的 kind、定长 payload（19/25/18 B）、`COMMAND_SCHEMA_VERSION=1`、`MAX_TAX_BP=10000` |
| 领域 | `crates/world-domain/src/error.rs` | `PayloadDefect::ValueOutOfRange` |
| 内核 | `crates/world-sim/src/command.rs`（新） | `SYSTEM_PLAYER_COMMAND=1001`、固定裁决顺序、`command.accepted`/`command.rejected` 审计事实、10 条拒绝码 |
| 内核 | `crates/world-sim/src/applier.rs` | `SetBeingIntent` 白名单加入玩家通道 |
| 内核 | `crates/world-sim/src/session.rs` | `submit_command`、命令队列、`advance` 落地、`replay_to` 注入、会话内幂等 |
| 应用层 | `crates/app-api/src/command.rs`（新） | JSON 请求/回执、字段校验、信封构造 |
| 应用层 | `crates/app-api/src/workspace.rs` | `Command::PlayerCommand`、`submit_player_command`、`player_command_of`（同一常驻会话） |
| 宿 主 | `apps/studio/src-tauri/src/lib.rs` | `player_command` Tauri 命令（注册进 handler） |
| 前端 | `apps/studio/src/command/*`（新） | 传输层（严格解码）、命令面板、5 条 vitest |
| 工具 | `tools/dev/worldctl/src/cli.rs`、`commands.rs` | `worldctl command` 子命令；`info` 增加 `treasury`/`markets` |

不升 schema（31），不加系统，不改快照格式。

## 2. 已实测

### 2.1 单元与集成测试

| 命令 | 结果 |
|---|---|
| `cargo test -p world-domain --lib command` | 8 passed / 0 failed（6 条命令 + 2 条既有信封） |
| `cargo test -p world-sim --lib command` | 12 passed / 0 failed（10 条裁决/审计 + 2 条 session 端到端） |
| `cargo test -p worldctl --lib` | 45 passed / 0 failed（含新增 `command` 解析） |
| `npx vitest run`（apps/studio） | 85 文件 / 1,285 passed（含 `src/command` 5 条） |
| `npx tsc --noEmit`（apps/studio） | exit 0 |

session 端到端覆盖：提交→`advance`→`税 500→800`→审计事件 1 条→`replay_to` 无分叉；同 ID 重提返回同一结果、只写 1 条事实。

### 2.2 真实世界（28 人，seed 1，`realistic_earth`）

世界目录 `jobs/r31-player-command/world-28-tax`（命令世界）、`world-28-plain`（对照）、`world-28-tax-b`（确定性对照）。

| 步骤 | 结果 |
|---|---|
| 初始 | `state_hash=e94e0d14…`，28 alive，与 R30 基线逐位相同 |
| `tick 1` | `878a054d…` |
| `command set_market_tax 800 (loc 1)` | `ACCEPTED`，落地 tick 2，`d236805e…` |
| `tick 10`（命令世界） | `ac397fab…`，28 alive |
| `tick 10`（无命令对照） | `fff281b8…`，28 alive |
| `treasury_grant 100` | `ACCEPTED`，tick 11，`c13f8a1e…` |
| `order_being forage` | `ACCEPTED`，tick 12，`a7634dad…` |
| 一年（tick 8,760） | `31e0966f…`，28 alive / 28 being / 4,069 事件 |
| `info` 市场 | 14 个市场：`AJ…AB` 税率 **800**，其余 13 个 500；`treasury=1708` |
| 负路径 | 开局 tick 0 无市场账本→`UNKNOWN_MARKET`（exit 1）；tick 1 后同命令接受 |

命令确实改变历史：同 seed、同 tick 10，命令世界 `ac397fab…` ≠ 对照 `fff281b8…`。

### 2.3 确定性

`world-28-tax` 与 `world-28-tax-b` 走同一序列（new → tick 1 → 同参数命令 → tick 8），tick 10 均得 `ac397fab…`；`jobs/r31-player-command/determinism.txt`。

### 2.4 重放

- 无命令世界 `world-28-plain`：`replay --to 10` → `first_divergence=null`，`ticks_compared=10`（`replay-plain-world.jsonl`）。
- 命令世界 `world-28-tax-b`：`replay --to 2`（baseline gen 2/tick 1）→ 分叉，expected `d236805e…` / actual `26dfbac6…`（`replay-command-world.jsonl`）。这是**已知架构边界**，见 §5.1。

## 3. 推断（未经独立实测）

- 三条命令在 1,000 人世界的行为未测；拒绝码路径只由 12 条单测覆盖。
- `treasury_grant` 的“钱只搬运”由单测证明（国库 −、钱包 +、总量不变）；真实世界只验证了接受与国库余额，未逐笔对账。
- Studio 面板只在 jsdom 里测过（RTL + stub）；真实 WebView 手点未跑（本批契约把桌面端到端放到 R32）。

## 4. 未验证

- 跨进程命令幂等：无（会话内幂等，进程重启后同 ID 会再次执行）。
- 权限分级：无（任何调用 `player_command` 的主体都能下命令）。
- 取消/撤销：无。
- 多人/网络：无。

## 5. 偏差与解释

### 5.1 含命令的世界跨进程重放必然分叉（架构边界，非缺陷）

命令是会话内存里的输入：保存下来的快照、归档与 `Narrative.history` 都不含“某个 tick 玩家下过什么命令”。`worldctl replay` 从旧存档重放时没有这份输入，因此一旦跨过命令落地 tick 就分叉。

与 proposal 同口径（提案的 `landed` 也只在会话内）。差异已让 `worldctl replay` 在分叉报告里带 `hint`：

```
"hint": "this world has player commands up to tick 1; command input is in-memory and is not replayed from the save, ..."
```

**限制**：hint 靠实时事件窗口（`narrative.events`）检测；长跑世界的命令事件已归档出窗口时 `hint=null`（`world-28-tax` 的 replay 即如此，因为保留窗口已滚到 11..=8760，`--to 2` 直接以 usage 退出）。这条限制记入 OPEN-48。

### 5.2 市场账本未挂牌

真实世界 14 个地点的市场账本 `chartered_at=None`（从未挂牌），但 `SetMarketTaxRate` 的领域校验只要求账本存在，所以命令可接受。`worldctl info` 因此列出全部 14 个账本并标 `chartered`，而不是只列挂牌市场。

### 5.3 前端工具链

本机没有 `pnpm`（根 `packageManager: pnpm@9.15.0`），`node_modules` 已就绪，改用 `npx tsc` / `npx vitest` 跑同一套检查；`package.json` 未改。

### 5.4 通道号从 1001 改为 1002

初版把 `SYSTEM_PLAYER_COMMAND` 定成 `1001`，与 `world-ai` 的 `SYSTEM_WORLD_AI = 1001` 撞号（`docs/05` 的“作者身份 ≥1000”约定）。系统号只参与 `ApplyContext` 的作者过滤，不进世界状态，所以改号不影响任何 `state_hash`；但两个不同作者共用同一编号正是 `docs/05` 记录过的坑（`SYSTEM_PROPOSAL_INTAKE` 曾与 `agriculture_system` 都选 7），因此最终定为 **1002**（1000 提案 / 1001 AI / 1002 玩家），并重跑了全量与本表全部门禁。早前用 1001 跑出的三份证据世界（`world-28-tax`、`world-28-plain`、`world-28-tax-b`）不重跑，状态读数与哈希仍有效。

## 6. 剩余风险 / 新 OPEN

- **OPEN-48**（新增）：命令输入未持久化——跨进程幂等、跨进程重放、撤销/审计追溯都建立在“输入日志”上；当前只有会话内三件事。
- `SYSTEM_PLAYER_COMMAND` 最终定在 **1002**（撞号与改号见 §5.4）；`SetBeingIntent` 白名单现在有三个写入者（proposal、cognition、player）。若后续再加通道，应收敛成显式的“输入来源”枚举，而不是继续加白名单分支。
- 面板的命令 ID 用 `Date.now()+随机`；同一毫秒内双击可能生成两个 ID（两次真实命令）。UI 只在点击时生成，未做防抖。

## 7. 文档回填

- `docs/05`：输入通道三条（proposal / cognition / player command），`SetBeingIntent` 白名单说明。
- `docs/06`：新增 `CAP-122`；`CAP-043` 补“税率可改、财政可出账”；`CAP-002` 补“命令往返”。
- `docs/09`：新增 OPEN-48。
- `docs/13`：R31 段（实现、证据、边界）。
- `docs/14`：D2 证据包口径补命令通道。
- `docs/15`：`S6-E12`、`S7-E12` 升 D2 并填证据。
- `docs/16`：R31 行状态更新。
- `README.md` / `HANDOVER.md` / `AGENTS.md`：状态行、下一步、坑列表。

## 8. 门禁

见 `jobs/r31-player-command/gates.txt`（2026-11-29 全部 exit 0）：

- 全量 Rust：**201 段 / 3,953 passed / 0 failed / 9 ignored / 0 filtered**（R30 为 3,934 passed，本批 +19：`world-domain` 6 条、`world-sim` 12 条、`worldctl` 1 条）。
- `fmt --check` 0 行 diff；`clippy --workspace --all-targets -D warnings` 0；`check-generated` OK；`check-boundaries` 862 文件 / 0 violation；`check-assets` 15 JSON / 117,280 B / 0；`kernel-vectors` 50；`world-golden` 234 向量 / 33 世界；`repo-map` 159 行字节一致。
- 前端：`npx tsc --noEmit` 0；`npx vitest run` 85 文件 / 1,285 passed（含 `src/command` 5 条）。
- 网格审计：PASS 15 / FAIL 0，分布 D1 75 / D2 25 / N/A 44。
- 不改变既有历史：无命令 28 人一年 `state_hash=e15625d4…`、events 54,839 / mutations 1,856,564、28 alive / 28 being，与 R30 基线逐位相同（`no-command-year.txt`）。

## 9. 提交

- R31 代码/证据/文档：`8d09f3e feat(r31): 玩家命令闭环——三条命令、会话幂等与 Studio 面板`（79 个文件；四个证据世界 `world-28-tax`、`world-28-plain`、`world-28-tax-b`、`world-28-nocmd` 全部入库，合计约 1.7 MB）。
- `docs/15-144-grid-audit.csv` 的 `S6-E12`/`S7-E12` 两行升 D2 随同一条提交；本行与 HEAD 见 `docs/16` 顶部的 HEAD 记录。
