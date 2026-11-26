# JOB-0025 验收报告：叙事读路径（JOB-0025 narrative read path）


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

施工单元：`u-narrative-read`　时间：2026-11-17　契约：`jobs/JOB-0025-narrative-read-path/contract.md`（已逐字对齐）
上游契约文本：`docs/05-domain-runtime-contracts.md` §9.6「叙事两层契约（D-NARR-1）」

---

## 1. 身份与判定

| 项 | 值 |
| --- | --- |
| 任务 | JOB-0025 叙事读路径（CAP-076 / CAP-077 的「可读」缺口） |
| 起点 | 散文已落进 `narrative.sqlite`（JOB-0009 第二批），但全仓没有一条读它的通道 |
| 现状 | 写进去了、界面上能读到：app-api 只读查询 → 宿主 IPC 第 15 条 → Studio 面板 |
| 判定 | **CAP-076 仍判「部分」**（保守，见 §8）；CAP-077 读路径缺口已闭合 |
| 是否升 SchemaVersion | 否，仍 5 |
| 是否改 `tests/kernel-vectors` / `tests/world-golden` | 否 |

判定理由（为什么仍是「部分」）：CAP-076 包含「律法提案」与「保留策略（retention）」两件事，本任务只做读路径，
这两项没做，所以**不因为读路径通了就升成「已交付」**。

---

## 2. 交付物

### 2.1 app-api（`crates/app-api/src/**`、`crates/app-api/tests/**`）

| 文件 | 内容 |
| --- | --- |
| `crates/app-api/src/narrative.rs:220` | `DEFAULT_NARRATIVE_LIMIT: u32 = 200` |
| `crates/app-api/src/narrative.rs:226` | `MAX_NARRATIVE_LIMIT: u32 = 1000` |
| `crates/app-api/src/narrative.rs:231` | `REASON_WORLD_NOT_FOUND = crate::export::cards::REASON_WORLD_NOT_FOUND`（复用既有常量，不自造字符串） |
| `crates/app-api/src/narrative.rs:237` | `REASON_STORE_UNAVAILABLE: &str = "NARRATIVE_STORE_UNAVAILABLE"`（逐字沿用 JOB-0009 的 `NarrativeError::code()`） |
| `crates/app-api/src/narrative.rs:244` | `pub struct NarrativeRequest { world_id: Option<String>, tick: Option<u64>, limit: Option<u32> }` |
| `crates/app-api/src/narrative.rs:260` | `pub struct NarrativeRowDto { tick, sequence, proposal_id, text, text_hash, intact }` |
| `crates/app-api/src/narrative.rs:277` | `pub struct NarrativeBatch { world_id, tick: Option<u64>, rows, total: u64, truncated }` |
| `crates/app-api/src/narrative.rs:290` | `impl From<NarrativeRow> for NarrativeRowDto`——`intact` 来自 `row.is_intact()`（**不是**硬编码） |
| `crates/app-api/src/narrative.rs:307` | `pub fn narrative_limit(Option<u32>) -> u32`（`None`→200、`0`/`>1000`→1000、夹取不报错） |
| `crates/app-api/src/narrative.rs:317` | `pub fn empty_narrative_batch(WorldId, Option<Tick>) -> NarrativeBatch` |
| `crates/app-api/src/narrative.rs:340` | `pub fn narrative_batch(world_id, tick, limit, store: Option<&NarrativeStore>, corr) -> Result<NarrativeBatch, ApiError>` |
| `crates/app-api/src/narrative.rs:393` | `pub fn world_not_found(msg, corr) -> ApiError` = `INVALID_ARGUMENT` + `details.reason="world-not-found"` |
| `crates/app-api/src/narrative.rs:400` | `pub fn store_unavailable(msg, corr) -> ApiError` = `INTERNAL` + `details.reason="NARRATIVE_STORE_UNAVAILABLE"` |
| `crates/app-api/src/workspace.rs:196` | `pub fn narrative_query(&mut self, data_dir: &Path, &NarrativeRequest, corr) -> Result<NarrativeBatch, ApiError>` |
| `crates/app-api/src/workspace.rs:245` | `fn narrative_world(&self, Option<&str>, corr) -> Result<WorldId, ApiError>`（省略 `world_id` 时用 `current_world`） |
| `crates/app-api/src/workspace.rs:96,168,285` | 新增 `current_world: Option<WorldId>`：成功投影后记录、`stop()` 清空 |
| `crates/app-api/src/lib.rs` | 导出上面全部新类型/函数 |
| `crates/app-api/tests/narrative_read.rs` | **新增 16 条集成测试**（见 §4） |

`total` 的算法（关键）：整世界读 → `store.count(world_id)` 的真实行数；tick 读 → `rows_for_tick` 的完整长度
（world-store 没有 per-tick count，`store` 一行未改）。`truncated` 在截断**之后**算：`total > rows.len()`。

### 2.2 宿主（`apps/studio/src-tauri/src/**`）

| 位置 | 内容 |
| --- | --- |
| `apps/studio/src-tauri/src/lib.rs:12` | 顶部注释改为 `Fifteen commands are registered: …` 并列出 `narrative_query` |
| `apps/studio/src-tauri/src/lib.rs:104` | `generate_handler![…]` 插入 `narrative_query,`（注册总数 **15**） |
| `apps/studio/src-tauri/src/lib.rs:560` | `#[tauri::command(rename_all = "snake_case")] fn narrative_query(app, workspace, world_id: Option<String>, tick: Option<u64>, limit: Option<u32>) -> Result<NarrativeBatch, ApiError>`——薄壳：`next_correlation_id` → `data_dir_for_command` → `lock_workspace` → 转 app-api，**无 panic/unwrap** |
| `apps/studio/src-tauri/src/lib.rs:588` | `fn narrative_request(world_id, tick, limit) -> NarrativeRequest`（纯转交，不二次解释） |
| `apps/studio/src-tauri/src/lib.rs:607` | `fn call_narrative_query(...)`：成功一条 `log::info!("narrative_query ok correlation_id={} world_id={} tick={:?} rows={} total={} truncated={}")`，失败 `log_failure` |

新增命令名：**`narrative_query`**（第 15 条；前 14 条不变）。冻结断言
`commands_with_multi_word_arguments_are_registered_under_snake_case_names` 已同步（期望串加 `narrative_query`，循环 12 条命令）。

宿主新增 3 条测试：`narrative_query_refuses_a_world_that_does_not_exist`、
`narrative_query_forwards_the_three_parameters_to_app_api`、`narrative_request_carries_the_three_optional_parameters`。

### 2.3 前端（`apps/studio/src/**`）

| 文件 | 大小 | 说明 |
| --- | --- | --- |
| `apps/studio/src/narrative/client.ts` | 12670 B | `NarrativeClient` 接口 + `createTauriNarrativeClient()` + `createMockNarrativeClient()`；严格解码（`tick`/`sequence`/`total` 必须是 JSON number 且安全整数；`text_hash` 必须 64 位小写 hex；`text` 非空；`total >= rows.length`） |
| `apps/studio/src/narrative/errors.ts` | 7489 B | `explainNarrativeError()`：从原始 rejection 的 `details.reason` 读 `world-not-found` / `NARRATIVE_STORE_UNAVAILABLE`；其余交给 `projection/errors.ts` 的共用目录（不重复造文案） |
| `apps/studio/src/narrative/NarrativePanel.tsx` | 7242 B | 三态渲染 + `intact=false` 的「可能已被修改」标记；标题与说明**显式标注「模型嗓音（旁路存储），不是世界状态」** |
| `apps/studio/src/narrative/client.test.ts` | 8272 B | 17 条（`vi.mock('@tauri-apps/api/core')`，不连真宿主） |
| `apps/studio/src/narrative/errors.test.ts` | 5894 B | 10 条错误映射 |
| `apps/studio/src/narrative/NarrativePanel.test.tsx` | 9271 B | 10 条渲染/交互 |
| `apps/studio/src/pages/WorldPage.tsx` | 改动 | 新增可选 `narrativeClient`，在 `EventFeedPanel` 与 `AiPanel` 之间挂 `<NarrativePanel>` |
| `apps/studio/src/App.tsx` | 改动 | 注入默认叙事 client |
| `apps/studio/src/App.test.tsx` / `pages/WorldPage.test.tsx` | 改动 | 既有 `expect(invokeMock).not.toHaveBeenCalled()` 不被新面板打破；新增 3 条 WorldPage 叙事测试 |

「模型嗓音」标注的用户可见原文（`NarrativePanel.tsx`）：标题 `模型嗓音（旁路存储）`，脚注
`这里的文字是模型嗓音（旁路存储），不是世界状态。`，并说明真状态在 `WorldState`（`state_hash = blake3(postcard(WorldState))`）
而本面板读的是 `narrative.sqlite`。空态文案明确写「这不是查询失败」，避免把「没散文」误报成故障。

---

## 3. 门禁表

私有 target：`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-narr'`（宿主用 `.tmp\target-narr-host`）。
原始日志落盘在 `jobs/JOB-0025-narrative-read-path/gates/`。

| # | 门禁 | 命令 | 结果 |
| --- | --- | --- | --- |
| 1 | app-api 测试 | `cargo test -p app-api --all-targets` | **271 passed / 1 ignored / 0 failed**，14 个 target，exit 0 |
| 2 | app-api clippy | `cargo clippy -p app-api --all-targets --all-features -- -D warnings` | `Finished \`dev\` profile`，exit 0 |
| 3 | app-api fmt | `cargo fmt -p app-api -- --check` | exit 0（无输出） |
| 4 | 宿主测试 | `cd apps\studio\src-tauri; cargo test --all-targets` | **29 passed / 0 failed**，2 个 target，exit 0 |
| 5 | 宿主 clippy | `cargo clippy --all-targets --all-features -- -D warnings` | `Finished \`dev\` profile`，exit 0 |
| 6 | 宿主 fmt | `cargo fmt -- --check` | exit 0（无输出） |
| 7 | 前端测试 | `cd apps\studio; npx vitest run` | `Test Files 14 passed (14)` / `Tests 207 passed (207)`，exit 0 |
| 8 | 前端类型 | `npm run typecheck`（`tsc --noEmit`） | exit 0，无输出 |
| 9 | 边界 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | `boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=423 violations=0`，exit 0 |

### 测试数字：旧 → 新

| 套件 | 施工前 | 施工后 | 增量 |
| --- | --- | --- | --- |
| `cargo test -p app-api --all-targets` | 255 passed / 1 ignored / **13** target | **271** passed / 1 ignored / **14** target | +16 测试，+1 target |
| `cargo test`（apps\studio\src-tauri） | 26 passed / 2 target | **29** passed / 2 target | +3 |
| `npm test`（vitest run） | 167 passed | **207** passed（14 文件） | +40（叙事 37 + WorldPage 3） |

收尾清理：删除私有 target `D:\WorldCreation\.tmp\target-narr`（3.01 GiB / 5611 文件）与
`D:\WorldCreation\.tmp\target-narr-host`（4.49 GiB / 8363 文件），合计释放 **7.50 GiB**（D 盘可用空间实测增加 6.85 GiB，
差额为簇/元数据开销）。未触碰 `.tmp` 下其他人留下的 target 与临时文件。

app-api 每 target 明细：lib 140、ai_isolation 2、ai_pump 12、card_export 12、diagnostics 12、export_import_safety 11、
export_round_trip 8、fate_chart_export 5、narrative 10、narrative_determinism 3、**narrative_read 16**、
narrative_real_model 0（1 ignored）、projection 19、universe_map 21。

---

## 4. 行为覆盖（贴真实命令输出）

### 4.1 覆盖清单

| 契约验收项 | 承载测试 |
| --- | --- |
| §5.1 空库 → `rows: []` / `total: 0` / `truncated: false` / 成功 | `empty_side_channel_reads_as_zero_rows_without_creating_the_file`、`empty_side_channel_reads_as_zero_rows_for_one_tick` |
| §5.2 按 tick 读回 JOB-0009 的形态（`tick=4200`、`sequence=0`、`intact=true`） | `by_tick_read_returns_the_stored_sentence` |
| §5.3 3 行 + `limit=2` → len 2 / total 3 / truncated true | `whole_world_limit_truncates_but_keeps_the_real_total`、`tick_scoped_limit_reports_the_tick_total` |
| §5.4 篡改可检出 → `intact=false` | `tampered_text_is_read_back_as_not_intact` |
| §5.5 两个错误码 | `unknown_world_is_world_not_found`、`malformed_world_id_is_world_not_found`、`unreadable_side_channel_is_store_unavailable`、`a_store_less_read_never_fakes_an_empty_page`、`omitted_world_id_with_no_open_world_is_world_not_found` |
| §5.6 宿主参数转交 | `narrative_query_forwards_the_three_parameters_to_app_api`、`narrative_query_refuses_a_world_that_does_not_exist`、`narrative_request_carries_the_three_optional_parameters` |
| §5.7 前端三态 + 错误映射 | `narrative/NarrativePanel.test.tsx`（空态 / 有数据 / `intact=false`）、`narrative/errors.test.ts`（10 条）、`narrative/client.test.ts`（17 条）、`WorldPage.test.tsx` 3 条 |
| 只读性 / 不写库 | `reading_does_not_change_the_side_channel` |
| wire 形状 | `wire_shape_matches_the_contract`（键集合与类型逐字比对） |
| `limit` 夹取 | `narrative_limit_clamps_instead_of_refusing` |

### 4.2 真实命令输出

```
$ cargo test -p app-api --test narrative_read -- --list
a_store_less_read_never_fakes_an_empty_page: test
by_tick_read_returns_the_stored_sentence: test
empty_side_channel_reads_as_zero_rows_for_one_tick: test
empty_side_channel_reads_as_zero_rows_without_creating_the_file: test
malformed_world_id_is_world_not_found: test
narrative_limit_clamps_instead_of_refusing: test
omitted_world_id_reads_the_open_world: test
omitted_world_id_with_no_open_world_is_world_not_found: test
reading_does_not_change_the_side_channel: test
tampered_text_is_read_back_as_not_intact: test
tick_scoped_limit_reports_the_tick_total: test
unknown_world_is_world_not_found: test
unreadable_side_channel_is_store_unavailable: test
whole_world_limit_truncates_but_keeps_the_real_total: test
whole_world_read_returns_every_tick: test
wire_shape_matches_the_contract: test
```

```
$ cargo test -p app-api --test narrative_read
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
```

宿主：

```
$ cd apps\studio\src-tauri; cargo test narrative
test tests::narrative_request_carries_the_three_optional_parameters ... ok
test tests::narrative_query_refuses_a_world_that_does_not_exist ... ok
test tests::narrative_query_forwards_the_three_parameters_to_app_api ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 26 filtered out; finished in 0.00s
```

doc 注释里的注册表（第 15 条）：

```
//! Fifteen commands are registered: [`get_app_info`], [`list_worlds`],
//! [`projection_query`], [`narrative_query`], [`universe_map`], [`ai_status`], …
```

### 4.3 关键断言的真实语义（不是「跑绿了就算」）

- `by_tick_read_returns_the_stored_sentence` 断言读出的 `text` 与写入的句子**逐字节相同**、`tick==4200`、
  `sequence==0`、`text_hash` 是 64 位小写 hex 且等于该行自身的 `text_hash`、`intact==true`。
- `whole_world_limit_truncates_but_keeps_the_real_total`：3 行 + `limit=2` → `rows.len()==2`、`total==3`、
  `truncated==true`；无 `limit` → `len==3`、`truncated==false`。
- `tampered_text_is_read_back_as_not_intact`：写一条合法行后，把 `row.text` 换成另一句再 `append`（落盘等价于
  `UPDATE narrative SET text=?`，见 §6 偏差 4），读回来 `intact==false` 且 `text` 是**被改后的**那句。
- `unreadable_side_channel_is_store_unavailable`：往 `narrative.sqlite` 写入非 SQLite 字节 → `INTERNAL` +
  `details.reason == "NARRATIVE_STORE_UNAVAILABLE"`（不是空列表）。
- `a_store_less_read_never_fakes_an_empty_page`：`store: None` 必须报错——这条就是「不许拿空列表假装成功」的守门人。
- `wire_shape_matches_the_contract`：JSON 键集合精确等于 `{world_id, tick, rows, total, truncated}`，
  行键集合精确等于 `{tick, sequence, proposal_id, text, text_hash, intact}`；整世界读时 `tick` 是 `null`。
- `reading_does_not_change_the_side_channel`：读前后 `count(world_id)` 不变。

前端三态（真实断言目标，非快照）：

```
empty   → narrative-empty 存在，且不含任何示例散文
data    → narrative-row-4200-0 的 textContent 等于写入的句子
intact=false → narrative-tampered-4200-0 徽标文案「可能已被修改」，行文本仍逐字渲染
```

---

## 5. 变异表

4 条真变异，全部真跑、全部变红、全部逐字节还原并核对 SHA-256。
基线：`jobs/JOB-0025-narrative-read-path/mutations/narrative.rs.baseline`；
`D:\WorldCreation\crates\app-api\src\narrative.rs` 的 SHA-256 =
`1697E8B282845B042008A67DDB27FE8106ADA82B423C0B1D0E0B269534802C92`（16901 B）。
每次还原后该文件哈希与基线一致，且 `Select-String "MUTATION"` 命中数为 0；每次还原后 `cargo clean -p app-api`
再重跑，避免链到过期 rlib 造成假红/假绿。

| # | 变异 | 位置 | 被抓的测试 | 原始失败文本（节选） |
| --- | --- | --- | --- | --- |
| M1 | `intact` 硬编码 `true` | `narrative.rs:293` `let intact = row.is_intact();` → `let intact = true; // MUTATION-1` | `tampered_text_is_read_back_as_not_intact` | `test result: FAILED. 15 passed; 1 failed` / `panicked at crates\app-api\tests\narrative_read.rs:447:5:` / `intact must come from NarrativeRow::is_intact(): the text no longer hashes to the stored digest` |
| M2 | `total` 写成 `rows.len()`（整世界分支不再调 `store.count()`，shadow 定义插在 `rows.truncate(...)` 之后） | 基线 `narrative.rs:377` 之后插入 `let total = u64::try_from(rows.len()).unwrap_or(u64::MAX); // MUTATION-2`（变异后位于 :376） | `whole_world_limit_truncates_but_keeps_the_real_total`、`tick_scoped_limit_reports_the_tick_total`、`wire_shape_matches_the_contract` | `test result: FAILED. 13 passed; 3 failed` / `:335 assertion \`left == right\` failed: total is the real row count, not rows.len()` `left: 2` `right: 3` / `:366` `left: 2` `right: 3` / `:627` `left: Number(2)` `right: Number(3)` |
| M3 | `limit` 上限不夹取 | `narrative.rs:311` `Some(limit) => limit.min(MAX_NARRATIVE_LIMIT),` → `Some(limit) => limit, // MUTATION-3: no cap` | `narrative_limit_clamps_instead_of_refusing` | `test result: FAILED. 15 passed; 1 failed` / `:400 assertion \`left == right\` failed` `left: 1001` `right: 1000` |
| M4 | 旁路库关闭时返回空列表假装成功 | `narrative.rs:348` `let Some(store) = store else { … }` 分支改为 `// MUTATION-4: a closed store answers like an empty one.` + `let _ = correlation_id;` + `return Ok(empty_narrative_batch(world_id, tick));` | `a_store_less_read_never_fakes_an_empty_page` | `test result: FAILED. 15 passed; 1 failed` / `:531:10` `no store means no prose is reachable: NarrativeBatch { world_id: "7272…7272", tick: None, rows: [], total: 0, truncated: false }` |

原始日志：`mutations/m1-intact-true.log`、`mutations/m2-total-rows-len.log`、`mutations/m3-limit-no-cap.log`、
`mutations/m4-store-empty.log`。

覆盖契约点名要的两条：M1 对应 §5.4「篡改可检出」，M2 对应 §5.3「limit/truncated」。M3、M4 是自选的第三、第四条，
分别守「limit 夹取」与「不许用空列表假装成功」。

还原后复核：

```
$ cargo clean -p app-api          → Removed 3844 files, 2.2GiB total
$ cargo test -p app-api --test narrative_read
test result: ok. 16 passed; 0 failed; …
```

---

## 6. 偏差（每条都是我自己裁定的，理由在右）

1. **u64 用 JSON number，而非本仓其他 wire 的十进制字符串。**
   理由：契约 §3.2 的 `NarrativeBatch` 样张写的就是 number（`"tick": 4200`、`"sequence": 0`、`"total": 1`），
   契约是冻结的、优先于仓内习惯。前端因此把「超出 `Number.isSafeInteger`」判为解码失败（而不是静默取整）。
   若将来要与 projection 的 string 风格统一，需要契约改版，不能施工单方面改。

2. **没有新增 `ErrorCode` 变体；`WORLD_NOT_FOUND` / `NARRATIVE_STORE_UNAVAILABLE` 走 `details.reason`。**
   理由：`ErrorCode` 是 10 个冻结变体（`crates/app-api/src/error.rs` 有断言、`packages/contracts/src/contract.test.ts:32`
   与生成的 `bindings.ts:161` 是同一份孪生清单，而 `packages/contracts/**` 不在我的写作用域）。
   仓内既有惯例正是「码 + `details.reason`」（`REASON_WORLD_NOT_FOUND` 已在 `export/fate.rs:95`、
   `export/cards/mod.rs:168` 使用）。所以我**复用**既有码，并把上游字符串逐字放进 `details.reason`：
   - 世界不存在 → `code=INVALID_ARGUMENT`，`details.reason="world-not-found"`（复用 `crate::export::cards::REASON_WORLD_NOT_FOUND`，不新造字面量）
   - 旁路库不可用 → `code=INTERNAL`，`details.reason="NARRATIVE_STORE_UNAVAILABLE"`（逐字等于 world-store 的 `NarrativeError::code()`）
   **阻塞项（给主理人）**：若希望这两者在 wire 上是独立 code，需要改 `packages/contracts` 的冻结清单并重生成 bindings，
   最小 diff 是 `contract.test.ts` 的 `FROZEN_WIRE_CODES` 加两项 + `bindings.ts` 同步 + `ErrorCode` 加两个变体，
   但这超出本任务写作用域，我没有做。

3. **新 wire 类型没有 `ts_rs::TS` derive。** 理由：TS 绑定由 `packages/contracts` 生成，而该目录禁止我改；
   加了 derive 却无法重生成绑定，会留下「看起来有 TS 类型其实没生成」的假象。前端因此**手写**类型并在运行时严格校验。
   阻塞项：后续跑 `just generate` 时把 `NarrativeBatch`/`NarrativeRowDto` 纳入生成物即可。

4. **篡改用例不是字面 SQL `UPDATE`，而是通过 world-store 公开 API 落盘。**
   理由：`docs/dependency-rules.json` 把 `rusqlite` 列进 app-api 的 `forbidden_technologies`，在 app-api 测试里直接发 SQL
   会让 `boundary-check` 变红（那是硬红线，`violations=0` 优先）；`crates/app-api/Cargo.toml` 也不在我的写作用域。
   等价性：`NarrativeRow::new(...)` 构造行 → 改公开字段 `row.text` → `store.append(&row)`，落盘效果与
   `UPDATE narrative SET text=? WHERE world_id=? AND tick=? AND sequence=?` 相同（`text` 变了、`text_hash` 仍描述旧句），
   因此 `is_intact()` 必然为假。测试是真的读写磁盘上的 SQLite 文件，不是 mock。
   **注意**：这是真库真改，但改法是「经 store 的公开 API」，不是「手写 SQL」。若验收要求必须是字面 SQL，这一条要重做，
   并把 `rusqlite` 从该模块的禁止技术里开例外。

5. **缺 `narrative.sqlite` 时按空成功返回，而不是 `NARRATIVE_STORE_UNAVAILABLE`。**
   理由：JOB-0009 第二批的写路径只在**真的有散文要落**时才建文件（`workspace.rs:471-473` 的惰性打开）。
   如果读路径把「文件不存在」判成故障，那么一个从未产生散文的世界每次打开界面都会报错，而真实语义是「还没有散文」。
   因此：**文件不存在 → 空成功**（且读操作绝不创建该文件，有测试 `!db.exists()` 断言）；
   **文件存在但打不开/读不了 → `NARRATIVE_STORE_UNAVAILABLE`**。
   契约里「没有旁路库不要返回空列表假装成功」的红线由 `narrative_batch(..., store: None)` 分支守住：
   那才是「该有 store 却没有」的情形，它**必报错**（M4 就是打它的变异）。

6. **`Workspace` 新增 `current_world` 字段**以支持「省略 `world_id` = 当前打开的世界」。
   理由：契约 §3.1 要求省略即当前世界，而 `Workspace` 原本不记录「当前世界」。实现为：成功 `projection_query` 后记录、
   `stop()` 清空；没有当前世界且请求也没给 → `world-not-found`（`omitted_world_id_with_no_open_world_is_world_not_found`）。
   这是读路径的最小状态，不参与任何世界计算，不影响确定性。

7. **宿主成功路径无法端到端测试。** 理由：`boundary-check` 的 `database-ownership` 规则禁止 studio-host 源码出现
   `world.sqlite` 字面量（我第一次就撞上，详见 §7）。宿主测试因此只能：(a) 证明拒绝路径（未知世界 → `world-not-found` +
   一条失败日志）；(b) 证明三个参数确实转交给 app-api（用 app-api 自己回显的消息文本作证据，宿主不加任何本地校验）。
   「真实成功返回 batch」这条由 app-api 的 16 条集成测试覆盖，宿主只做薄壳。

8. **`text_hash` 在 wire 上是 64 位小写 hex 字符串**（不是字节数组）。理由：契约 §3.2 样张是
   `"text_hash": "53bd200e…"` 形态的字符串；前端据此校验 `/^[0-9a-f]{64}$/`。

9. **验收 §5.2 的 `text_hash=53bd200e…aed9ed` 不是逐字复现的那个哈希。** 理由：那是 JOB-0009 真机往返留下的具体哈希，
   依赖当时的提问/回答内容。我的 fixture 用同样的**形状**（`tick=4200`、`sequence=0`、`intact=true`、64 位 hex），
   哈希是 store 对 fixture 句子算出来的真实值（测试断言「读出的 hash == 该行自己的 hash」）。
   契约 §5.2 允许「如果没有真库就用 `open_in_memory()` 造一条同样形状的行并说明是造的」——我用了更好的方式：
   **真**磁盘世界 + `SqliteSaveSink` + `WorldSession::new(...).save()` 建库，再经 `NarrativeStore` 落散文，
   所以是真实路径，只是句子是 fixture 句子，哈希因此不同。

---

## 7. 未验证 / 已知缺口

1. **没有在真 Tauri 应用里点过这个面板。** 前端全部用注入的 mock client 测（契约 §6 要求 `invoke` 必须 mock）；
   宿主命令与 app-api 之间是 Rust 层测试。**「打包后的 Tauri 应用里点一下 `narrative_query` 能出数据」没有做端到端验证。**
   这是本任务最大的未验证项。
2. **没有用 JOB-0009 真机往返留下的真实 `narrative.sqlite` 做过读取验证。** 我用的是 fixture 世界（真库、真 store），
   不是用户数据目录里的真世界（也刻意没碰用户数据）。
3. **`packages/contracts` 的 TS 绑定未生成**（§6 偏差 3），前端类型是手写的；两边一旦漂移，只有运行时校验能抓到，
   编译期抓不到。
4. **`WORLD_NOT_FOUND` / `NARRATIVE_STORE_UNAVAILABLE` 在 wire 上不是独立 code**（§6 偏差 2）。
   契约 §3.3 的标题要求「复用既有码，不许新造」，我按此执行；但如果验收方的本意是「这两个必须是独立 code」，
   那这条没做到，需要改 `packages/contracts`。
5. **没有任何保留策略（retention）与律法提案（law proposal）的实现**——本来就不在本任务范围，这也是 CAP-076 仍判「部分」的原因。
6. **面板没有分页器**，只有 `limit`（默认 200、上限 1000）与 `truncated` 提示。超过 1000 条时要看更早的散文，
   目前只能靠 `tick` 收窄。契约没要求分页，我按最小实现处理。
7. **面板没有「按 tick 筛选」的 UI 控件**：`tick` 是 props（`NarrativePanel` 支持），但 `WorldPage` 只传 `worldId`，
   界面上看到的是整世界视图。契约 §3.4 没要求 tick 选择器。
8. **`narrative_real_model` 仍是 0 passed / 1 ignored**（真模型集成测试，需要外部模型，一直 ignored，与本任务无关）。
9. **宿主的 `current_world` 只在 `projection_query` 成功后设置。** 若用户直接进叙事面板而没先查过投影，
   省略 `world_id` 会得到 `world-not-found`。当前 UI 总是先跑投影，所以没暴露；但这是设计上的耦合，不是我测出来的缺陷。
10. **`cargo test` 的 `--all-features` 只对 clippy 跑过**，测试是用默认 feature 跑的（与仓内既有做法一致）。

（施工过程中我自己撞红的 3 条 `boundary-check` 违规已修：`narrative/errors.test.ts` 的 fixture 文案里出现 `world.sqlite`
字面量 → 改成 `/index`；宿主测试里伪造 `world.sqlite` → 改为完全不建世界索引，靠 app-api 回显消息证明参数转交。
修完后 `violations=0`。）

---

## 8. 判定

| 能力 | 施工前 | 施工后 | 判定 |
| --- | --- | --- | --- |
| CAP-076 叙事两层契约 | 写层已交付（JOB-0009 B2），**读层缺失** | 写层不变 + **读层已通**（app-api → IPC → UI） | **部分**（律法提案、保留策略未做，故不升「已交付」） |
| CAP-077 世界 UI 可读性 | 叙事不可读 | 面板可读，三态齐全，带「模型嗓音」标注 | 读路径缺口闭合 |

**保守判定：CAP-076 = 部分。** 读路径是必要条件但不是充分条件；把 CAP-076 标成「已交付」会掩盖律法提案与
保留策略两个真实缺口。

---

## 9. 结论

「写进去了、谁也拿不到」已经变成「界面上能读到」：

- app-api 新增只读查询（`narrative_batch` / `Workspace::narrative_query`），`intact` 来自 `NarrativeRow::is_intact()`，
  `total` 是库里真实行数，`truncated = total > rows.len()`，`limit` 默认 200 / 上限 1000 / 越界夹取不报错；
  旁路库没打开必报 `NARRATIVE_STORE_UNAVAILABLE` 而不是空列表，世界不存在报 `world-not-found`，读失败报 `INTERNAL`。
- 宿主第 15 条 IPC `narrative_query` 是薄壳（无 panic/unwrap），冻结的命令注册断言已同步。
- Studio 面板挂在世界页上，空态/有数据/篡改三态各有测试，**显式标注「这里的文字是模型嗓音（旁路存储），不是世界状态」**，
  没有假散文占位。
- 9 项门禁全绿；4 条真变异全部变红并逐字节还原（SHA-256 一致）；边界 `violations=0`。

未做到的三件事（诚实清单）：真 Tauri 应用端到端点击未验证、`packages/contracts` TS 绑定未生成（前端手写类型）、
两个错误在 wire 上不是独立 `code`（受 10 码闭集限制，走 `details.reason`）。这三项都需要越过本任务写作用域才能补齐。