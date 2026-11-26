# JOB-0109 契约：器物履历（按实体查做过什么）

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0109 |
| 名称 | 器物履历读口与界面 |
| 依赖 | JOB-0107（物质层读模型与界面）、JOB-0090（归档 v2 与块索引） |
| 回滚点 | `a03251c`（JOB-0107 的绑定提交） |
| 动到的代码 | `crates/app-api`（读口 + 工作区命令）、`apps/studio`（宿主命令 + 界面）、`packages/contracts`（生成物） |
| 不动的东西 | `crates/world-sim/**`、`SchemaVersion`、`assets/content/**` |

## 2. 目标

- **A｜按实体查履历**：给定世界与实体 id，返回「它经历过什么」，按 tick 倒序，行上标清来源（内存事件 / 归档 / 状态事实）。
- **B｜取不到就说取不到**：实体不存在时给原因码而不是空数组；有一段读不到时 `coverage` 给 `partial` 并在 `notes` 里写明是哪一段。**不许编造历史。**
- **C｜器物可点**：地点的物质面板里，每一件器物（地块/建筑/田块/畜群/矿脉/载具）都要有 id 可以直接拿去查履历，并按固定顺序排列。
- **D｜界面分得清两种空**：「查到了但还没记到它做过什么」与「读不出来」必须是两句不同的话。

## 3. 范围与所有权

**Owned**

- `crates/app-api/src/history.rs`（新建）：DTO、原因码、三条来源的合并与排序。
- `crates/app-api/src/workspace.rs`：`Command::EntityHistory` 与 `Workspace::entity_history`。
- `crates/app-api/src/state_view/material.rs`：`MaterialEntityRow` 与 `LocationMaterialRow.entities`。
- `crates/app-api/src/projection.rs`：`validate_world_id` 提为 `pub(crate)`。
- `apps/studio/src-tauri/src/lib.rs`：`entity_history` 命令与注册表。
- `apps/studio/src/state/history/client.ts`、`apps/studio/src/map/EntityHistoryPanel.tsx`、`LocationInterior.tsx`（器物区 + 看履历入口）、`MapSection.tsx`、`map.css`。
- `tools/dev/contracts-gen/src/main.rs`、`packages/contracts/src/contract.test.ts`、`packages/contracts/src/generated/bindings.ts`：契约登记与生成物。

**Forbidden**

- 不改 `crates/world-sim/**` 的仿真行为；不升 `SchemaVersion`（保持 17）；不动 `assets/content/**`。
- 不给物质实体补发事件（那要改内核的 `has_entity` 与十个系统，属于另一单）。
- 不返回编造的行、不拿 id 冒充地名、不把机器码硬翻成中文。

## 4. 输入与约束

1. `limit` 省略 = 100，上限 1000；`0` 与越界都是 `INVALID_ARGUMENT`（原因码 `limit-out-of-range`），不静默夹边界。
2. 实体 id 不合法 → `invalid-entity-id`；实体合法但世界里没有 → `unknown-entity`（不是空履历）。
3. 全部 DTO `deny_unknown_fields`；u64 一律十进制字符串。
4. 排序一律 tick 倒序；同 tick 内按 `sequence` 倒序，状态推导行（无序号）排在同 tick 事件之后。
5. 归档只按 `(tick, sequence)` 索引，没有实体索引，所以按实体查是顺序扫，单次最多扫 4096 条；撞上限写 `coverage = partial`。
6. 地名先查地点再查区域，取不到给 `null`，不拿 id 当名字。
7. 中文种类名是手写映射表（101 个事件种类全覆盖）；表里没有的机器码原样返回。

## 5. 行为提取

| 情形 | 结果 |
| --- | --- |
| 实体有内存事件 | 一行一条，带 tick/序号/种类/中文名/摘要/地点，`source = live` |
| 更早的事件在归档里 | 继续从归档扫出来，`source = archive` |
| 建筑已落成 | 补一行 `state.structure_built`，`sequence = null`，`source = state` |
| 地块/田块/畜群/矿脉/载具 | 0 行，`coverage = partial`，`notes` 说明物质层没有落盘时间线 |
| 实体不存在 | `INVALID_ARGUMENT` + `unknown-entity`，不返回空 rows |
| `limit = 1` 且还有更多 | `returned = 1`、`truncated = true` |
| 归档打不开 | `coverage = partial`，`notes` 说明那一段读不到 |
| 界面读到 0 行 | 写「还没记到它做过什么事」 |
| 界面读失败 | 写原因码，不画成空历史 |

## 6. 验收命令

- `cargo test -p app-api`
- `cd apps/studio && pnpm exec tsc --noEmit && pnpm exec vitest run`
- `cd packages/contracts && pnpm exec vitest run`
- `cargo test -p contracts-gen`
- `cd apps/studio/src-tauri && cargo check --all-targets && cargo test --lib`
- `python tools/dev/ui-class-check.py`
- `cargo run -q -p kernel-vectors -- --check`、`cargo run -q -p world-golden -- --check`（必须零 diff）
- `just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

- `crates/app-api/src/history.rs`（9 条单测）。
- `LocationMaterialRow.entities` 与逐件器物测试（2 条）。
- 宿主 `entity_history` 命令（42 条宿主单测覆盖注册表）。
- 前端履历面板与入口（`EntityHistoryPanel` 5 条 + `LocationInterior` 新增 4 条）。
- 契约导出类型 102 → 106。
- 本契约与同目录的 `verification.md`。

## 8. 风险与回滚点

- **风险一**：物质实体的履历天然是空的。内核 `has_entity` 不含物质六张表、十个物质系统一条事件都不发，所以「看履历」点开大半是「还没记到」。界面已把这句话写清楚，但用户期待落差是真实存在的。
- **风险二**：归档扫描是 O(扫过的条数)，单次最多 4096 条。一个从不出现的实体每次查询都要扫到上限。
- **风险三**：没有分页游标，只有 `limit` 与 `truncated`；想看更早的行只能换更小的 limit 重查。
- **回滚点**：`a03251c`（JOB-0107 的绑定提交）。回滚即撤销履历读口与界面入口，器物仍只到地点粒度。