# JOB-0025 — 叙事读路径（CAP-076/CAP-077 剩余：把旁路散文读出来并能上界面）

- 状态：completed（2026-11-17 交付；CAP-076 判定维持**部分**——律法提案与保留策略仍未做，见 `verification.md` §8）
- 归属能力：CAP-076（事件提案、律法提案、世界叙事）的「可读」缺口；CAP-077 不因本 job 改变判定
- 上游依赖（已交付，不要改）：JOB-0009 第一批（心智/编年）、JOB-0009 第二批（`narrative.sqlite` 旁路）
- 上游契约文本：`docs/05-domain-runtime-contracts.md` §9.6「叙事两层契约（D-NARR-1）」

## 1. 目标

今天模型散文写进了 `narrative.sqlite`，但**全仓没有一条读它的通道**：`world-store::NarrativeStore`
有 `rows_for_tick`/`rows_for_world`/`count`/`contains_proposal`，`app-api` 的 workspace 持有
`Option<NarrativeStore>` 并负责落文，然而宿主没有 IPC 命令、`apps/studio/src/**` 没有界面。
本 job 把这条链路补齐：

```
NarrativeStore  →  app-api 查询入口  →  宿主 IPC 命令  →  Studio 面板
   (已有)            (本 job 新增)        (本 job 新增)      (本 job 新增)
```

**这不是新能力，是把已交付的东西变得可见。** 不得顺手改确定性规则、不得改旁路表结构、
不得让读路径参与 tick。

## 2. 写作用域（严格）

可写：

- `crates/app-api/src/**`（新增查询入口与 wire 类型）
- `crates/app-api/tests/**`
- `apps/studio/src-tauri/src/**`
- `apps/studio/src/**`（前端）
- `jobs/JOB-0025-narrative-read-path/**`

禁止：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`（**只读它的公开 API**）、
`crates/world-ai/**`、`crates/model-client/**`、`crates/agent-runtime/**`、`crates/process-guard/**`、
`crates/fate-engine/**`、`crates/world-gen/**`、`tools/**`、`tests/**`、`docs/**`、`justfile`、
`packages/contracts/**`（如果要动 contracts，写成阻塞项并给最小 diff 建议）、`assets/**`、`sidecars/**`。

## 3. 冻结的对外形状（施工必须逐字对齐，不许自行改名）

### 3.1 宿主 IPC 命令

```rust
#[tauri::command(rename_all = "snake_case")]
fn narrative_query(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: Option<String>,
    tick: Option<u64>,
    limit: Option<u32>,
) -> Result<NarrativeBatch, ApiError>
```

- 命令名固定 `narrative_query`；返回 `Result<_, ApiError>`，与既有 8 条命令同一套错误信封。
- `world_id` 省略时取当前打开的世界；`tick` 省略时按「整个世界」读（带 `limit`，默认 200，上限 1000）。
- `limit` 为 0 或大于 1000 一律夹到上限，不许报错（与 `projection_query` 的宽容风格一致）。
- **只读**：不得推进 tick、不得写快照、不得触发模型、不得改变旁路表内容。

### 3.2 `NarrativeBatch`（serde，字段名 snake_case，与既有 wire 一致）

```json
{
  "world_id": "0f2c…",
  "tick": 4200,
  "rows": [
    {
      "tick": 4200,
      "sequence": 0,
      "proposal_id": "…",
      "text": "I am simply waiting for the hunger to drop.",
      "text_hash": "53bd200e…aed9ed",
      "intact": true
    }
  ],
  "total": 1,
  "truncated": false
}
```

- `tick` 为 `null` 表示「整个世界」读取；否则回显被请求的 tick。
- `total` 是该世界（或该 tick）在库里的**真实行数**，不受 `limit` 影响；`truncated = total > rows.len()`。
- `intact` 必须来自 `NarrativeRow::is_intact()`（读时重算 `blake3(text)` 与 `text_hash` 比对），
  **不许**无条件写 `true`。这是界面唯一能看出旁路被篡改的信号。
- `text` 原样返回，不截断、不转义、不替换控制符（写入时已禁止控制符）。

### 3.3 错误码闭集（`ApiError.code`，复用既有码，不许新造）

| 情形 | code |
| --- | --- |
| 没有打开的世界 / `world_id` 不存在 | 既有 `WORLD_NOT_FOUND` |
| 旁路库没有打开（`Option<NarrativeStore>` 为 `None`） | `NARRATIVE_STORE_UNAVAILABLE`（JOB-0009 第二批已冻结此码） |
| 库读失败 | 既有 `INTERNAL`，message 里带底层错误 |

### 3.4 前端模块

- 新增 `apps/studio/src/narrative/client.ts`：`queryNarrative({ worldId?, tick?, limit? })`，走 `invoke('narrative_query', …)`，
  返回判别型结果（`ok` / `error`），错误码映射成用户可读文案（照抄 `src/projection/errors.ts` 的形状与风格）。
- 新增 `apps/studio/src/narrative/NarrativePanel.tsx`：挂在 `WorldPage` 里的一个面板，展示
  当前 tick 的散文（`intact=false` 的行必须有明显标记，例如「可能已被修改」）。空列表要有空态文案，
  **不允许**显示假数据或占位散文。
- 面板必须显式标注：这段文字是**模型嗓音（旁路存储）**，不是世界状态。这是 `docs/05` §9.6 的要求，
  也是防止用户以为改几句话就能改世界。

## 4. 硬约束

1. `crates/world-store` 的表结构与键**零改动**；本 job 只消费它的公开 API。
2. 不升 `SchemaVersion`（仍是 5）。不重生成 `tests/kernel-vectors` / `tests/world-golden`。
3. 读路径不允许出现 `SystemTime::now()`、`rand`、网络、模型调用；`cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` 必须 `violations=0`。
4. 基线不得下降：`cargo test -p app-api --all-targets` 当前 **255 passed / 1 ignored / 13 target**（2026-11-17 04:19 主理人复跑）；
   `cd apps\studio\src-tauri; cargo test --all-targets` 当前 **26 passed**（2 target）；
   `cd apps\studio; npm test`（`vitest run`）当前 **167 passed**；另需 `npm run typecheck`（`tsc --noEmit`）exit 0。
   三者任何一项变红都算失败。
5. 宿主命令数量断言：`apps/studio/src-tauri/src/lib.rs` 里有一条**冻结的命令清单断言**（顶部注释 + `generate_handler!`），
   当前注册 **14 条**（8 条世界/投影/AI + 5 条卡片 + 1 条 `export_fate_chart`）。加 `narrative_query` 成为第 **15** 条，
   必须同步那处注释与 `commands_with_multi_word_arguments_are_registered_under_snake_case_names`。
6. 前端不得引入新依赖（现有 React + Vite + Vitest 足够）；不得改 `apps/studio/src/styles.css` 的设计令牌体系，
   只在既有风格内新增面板样式。
7. 私有 target：`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-narr'`（**不要用 `.tmp\target-main`**），
   前端 `node_modules` 已在，不要重装。收尾删 target 并报告释放空间。

## 5. 验收（每条都要有可复核的证据）

1. **空库**：世界里没有任何叙事行 → `rows: []`、`total: 0`、`truncated: false`、**exit 0**（不是错误）。
2. **按 tick 读**：JOB-0009 第二批的真机往返留下的形态能被读出来——`tick=4200`、`sequence=0`、
   `text_hash=53bd200e…aed9ed`、`intact=true`。**如果没有真库，就用 `NarrativeStore::open_in_memory()`
   造一条同样形状的行**，并在文档里说明是造的。
3. **limit 与 truncated**：库里 3 行、`limit=2` → `rows.len()==2`、`total==3`、`truncated==true`。
4. **篡改可检出**：直接改库里某行的 `text` 而不改 `text_hash`，读出来 `intact==false`。
   这条必须是真改库（SQL UPDATE），不许 mock。
5. **错误码**：`world_id` 不存在 → `WORLD_NOT_FOUND`；旁路未打开 → `NARRATIVE_STORE_UNAVAILABLE`。
6. **宿主层**：至少一条测试证明命令把参数正确转给 app-api（照抄既有命令测试的风格）。
7. **前端**：`NarrativePanel` 的空态、有数据、`intact=false` 三种渲染各有一条断言；
   `client.ts` 的错误映射有一条断言。命令不存在/后端报错时界面必须显示错误，不许静默。
8. **≥3 条真变异**，每条要真让测试变红，附原始失败文本。必须包含：
   - 一条把 `intact` 硬编码成 `true` 的（应被第 4 条验收抓住）；
   - 一条把 `total` 写成 `rows.len()` 的（应被第 3 条验收抓住）。
9. 文档：`jobs/JOB-0025-narrative-read-path/verification.md`，9 节格式（身份与判定 / 交付物 / 门禁表 /
   行为覆盖（贴真实输出）/ 变异表 / 偏差 / 未验证 / 判定 / 结论）。CAP-076 判定**保守**：
   除非律法提案与保留策略也做了，否则仍是「部分」。

## 6. 已知的坑

- 前端 `invoke` 在测试里必须 mock（`src/test/setup.ts` 已有先例），不要连真宿主。
- 宿主是**独立 workspace**：必须 `cd apps\studio\src-tauri` 再跑 cargo，根目录跑会 `did not match any packages`。
- 后端没有旁路库时**不要**返回空列表假装成功（那是假绿）；必须 `NARRATIVE_STORE_UNAVAILABLE`。
- 不许在面板里显示「模拟的散文」来把界面填满。