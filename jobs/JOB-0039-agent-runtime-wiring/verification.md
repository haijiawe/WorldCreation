# JOB-0039 验收记录 —— `agent-runtime` 接进产品路径（CAP-107 / CAP-119 的第一段）

## 0. 绑定提交

| 字段 | 值 |
|---|---|
| 落地提交 | `fddd733` |
| 前一个绿点 | `6b69d04` |
| 整仓测试 | **164 target / 2848 passed / 0 failed / 8 ignored**（`cargo test --workspace --all-targets --no-fail-fast`，exit 0） |
| `just verify` | exit 0（`D:\WorldCreation\.tmp\verify-wire.log`） |
| `just test-replay` | exit 0（`test every_golden_world_agrees_with_worldctl ... ok`，4 passed） |
| `just test-fault-injection` | exit 0（`summary window-1-mid-snapshot-write=PASS`、`window-2-orphan-window=PASS`、`window-3-post-commit=PASS`、`result=PASS windows=3/3 repeats=1`） |
| `just test-population` | exit 0（84.6 s，四臂 `provenance: measured hash is BIT-IDENTICAL to the recorded hash`，`trade_off 706/18/312`、`trade_on 759/18/259`、`movement_on 725/47/322`、`world_live 859/6/147`） |
| `just test-e2e-rebuild` | exit 0（`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.69s command=list_worlds freshness=ok exit=0`） |
| `SchemaVersion` | 仍 **5**（本 job 不碰 `WorldState`） |
| kernel-vectors / world-golden | `3,418 bytes / 44 vectors` 与 `234 vectors / 33 archetype/seed worlds`，**未重生成** |
| 判定 | **partial**（CAP-107 / CAP-119 均「部分」） |

> 判 **partial**：接进了窄接口，但宿主 IPC、UI 面板、持久化与真实模型 turn 都还没有。

## 1. 判定

| CAP | 判定 | 理由 |
|---|---|---|
| CAP-107 前端 Agent 页面、运行面板、审批 | **部分** | `app-api` 现在真的持有并驱动审批队列（`ApprovalService`），「Agent 侧有产品可达路径」这一条从 0 变成 1；但**宿主没有命令、前端没有面板**，操作者仍然看不到队列 |
| CAP-119 运行时能力、工具、Agent、技能清单 | **部分** | 工具名的编译期白名单（`APPROVAL_TOOL_NAMES`）是「清单」的第一份可执行形态，且它把 `ToolRegistry` 的工具名与世界写的语义连起来了；但**能力/技能清单没有对外 IPC 或视图** |

**不得**据本文件把 JOB-0039 标为 completed：它的契约 §7 明确列出「宿主 IPC / UI / 持久化 /
真实模型 turn / `agent.sqlite`」五项全部未交付。

## 2. 改动清单

| 文件 | 改动 |
|---|---|
| `crates/app-api/Cargo.toml` | 新增 `agent-runtime = { path = "../agent-runtime" }` + 四行 why 注释（OPEN-22） |
| `crates/app-api/src/approval.rs` | **新建** 29,053 字节：4 个 wire 类型 + `ApprovalService` + 5 个 wire 解析函数 + 7 个常量 + 14 条单测 |
| `crates/app-api/src/lib.rs` | `pub mod approval;` + 一行 re-export（30 项） |
| `crates/app-api/tests/approval.rs` | **新建** 8 条集成测试（真实 `AgentRuntime` + 真实 `ToolRegistry` + 真实 ACL） |
| `docs/09-open-decisions.md` | OPEN-22 从「未决」改为「**已决（第一半）**」，并写明 `agent.sqlite` 仍无 owner |

**没有碰**：`crates/agent-runtime/**`（零改动）、`crates/world-sim/**`、`crates/world-domain/**`、
`apps/studio/**`、`packages/contracts/**`、`docs/dependency-rules.json`（这条边早已声明）。

## 3. 门禁（全部我自己跑，原始输出）

```text
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-wire'
cargo test -p app-api --all-targets --no-fail-fast
```

| target | 通过 |
|---|---|
| `src\lib.rs` | 176 |
| `tests\ai_isolation.rs` | 2 |
| `tests\ai_pump.rs` | 12 |
| `tests\approval.rs` | **8** |
| `tests\card_export.rs` | 12 |
| `tests\diagnostics.rs` | 12 |
| `tests\diagnostics_export.rs` | 9 |
| `tests\diagnostics_production.rs` | 9 |
| `tests\export_import_safety.rs` | 11 |
| `tests\export_round_trip.rs` | 8 |
| `tests\fate_chart_export.rs` | 5 |
| `tests\narrative.rs` | 10 |
| `tests\narrative_determinism.rs` | 3 |
| `tests\narrative_read.rs` | 16 |
| `tests\narrative_real_model.rs` | 0（**1 ignored**，需要真模型） |
| `tests\projection.rs` | 19 |
| `tests\universe_map.rs` | 21 |
| **合计** | **333 passed / 0 failed / 1 ignored / 17 target** |

基线（`6b69d04`）是 311 passed / 1 ignored / 16 target → 本 job 净增 **22 条**
（lib +14、`tests/approval.rs` +8）。

```text
cargo fmt -p app-api -- --check          → exit 0
cargo clippy -p app-api --all-targets --all-features -- -D warnings → exit 0
```

第一次 clippy 是**红的**，原文：

```text
error: this call to `map()` will not change the type of the expression, so it is unnecessary
  --> crates\app-api\src\approval.rs:200:5
   = help: for further information visit https://rust-lang.github.io/rust-clippy/rust/1.96.0/index.html#map_clone
```

改成 `.copied()` 后 exit 0。这不是「调门禁」，`map(|c| *c)` 与 `.copied()` 语义相同。

边界扫描（`cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`）：

```text
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=50 npm_edges=0 files_scanned=512 violations=0
note: io-free red line: 8 module(s) declare io_free: true, 253 .rs file(s) scanned, 0 io site(s) found
note: database_ownership scan: 5 database-file reference(s), 10 owned-table reference(s), 0 forbidden_tables hit(s) across 3 owner(s) [agent-runtime, training, world-store]
note: ui-world-state-writes scan: 59 UI source file(s) checked, 0 hit(s)
```

`dependency_edges` 由 **49 → 50**：新增的正是 `app-api → agent-runtime` 这条边——它是
`docs/dependency-rules.json` 早已允许的边，所以规则文件一行未改。

## 4. 行为覆盖（8 条集成测试逐条守什么）

| 测试 | 它守的事实 |
|---|---|
| `a_queue_decision_never_grants_anything_by_itself` | 队列批了之后 `is_approval_registered` **仍是 false**；不带 approval 的 `spawn_entity` 调用被拒并**留下 trace**；调用方显式 `grant_approval` 之后才 true |
| `a_granted_approval_lets_the_world_write_through` | 授权之后同一个调用变成 `Allowed`，`budget.used_writes == 1`（真的花掉一次世界写额度） |
| `a_refusal_is_recorded_as_a_refusal` | 拒绝请求的审计条目 `kind == "denied"`、`denial` 是可读原因码、`granted_approval(id)` 为 `None` |
| `a_full_audit_log_refuses_new_work` | 700 轮 submit/decide 后最终被拒，`details.reason == "approval_queue_audit_full"`，`audit_total == total * 2`（一条都不丢）、`pending == 0`（每个被接受的都能裁决） |
| `every_refusal_keeps_the_frozen_error_surface` | 五类拒绝都带稳定 `details.reason`；表外工具、表外判定词、表外拒绝理由各有 code；队列自己的 8 条 wire code 被逐字复用 |
| `the_batch_never_hides_how_much_waits` | `limit=1` 时 `rows.len()==1` 而 `total==3`、`pending==3`、`truncated==true` |
| `the_wire_shape_round_trips` | 5 个 wire 类型 `serde_json` 往返后逐字段相等 |
| `the_table_covers_the_writing_tool` | `spawn_entity` 在表里，`Approval::new` 能从表解析出 `&'static str` |

单测（`src/approval.rs` 的 14 条）里值得单说的两条：

- `a_world_writing_tool_is_the_one_that_is_worth_approving` —— 断言 `spawn_entity` 必须留在
  白名单里；如果它某天从表里消失，审批流就只能覆盖只读工具了；
- `a_resubmitted_approval_is_idempotent_and_does_not_flood_the_queue` —— 同一个
  （工具、窗口、范围）重复提交返回同一个 id，队列不涨。

## 5. 变异（脚本 `D:\WorldCreation\.tmp\approval-mutations.py`，4 条全部 killed）

驱动器纪律：备份 → 改一处 → 跑 `cargo test -p app-api --test approval` → **`finally` 无条件
写回原文** → 逐字节 SHA-256 核对。结束打印 `final restore byte-identical: True (2f4caff31529)`。

| # | 变异 | 结果 | 原始失败文本 |
|---|---|---|---|
| M1 | `decide` 无视判定词，一律按批准执行 | **KILLED**（2 红） | `a_refusal_is_recorded_as_a_refusal`：`deny: ApiError { code: InvalidArgument, message: "the approval queue refused the request: approval_queue_unexpected_reason", … }`；`every_refusal_keeps_the_frozen_error_surface`：`left: String("approval_queue_not_found")  right: "unknown-decision"` |
| M2 | `granted_approval` 不再检查状态（**决策即授权**） | **KILLED**（1 红） | `a_refusal_is_recorded_as_a_refusal`：`a denied request hands out no approval at all` |
| M3 | 批量查询把 `truncated` 恒置 false（**页面隐藏积压**） | **KILLED**（1 红） | `the_batch_never_hides_how_much_waits`：`assertion failed: page.truncated` |
| M4 | 表外工具名被「猜」成表内第一个名字 | **KILLED**（1 红） | `every_refusal_keeps_the_frozen_error_surface`：`an unknown tool is refused: ApprovalDecisionDto { id: 0, state: "pending", denial: None, total: 1, pending: 1, audit_total: 1, expired: 0 }` |

**M3 的教训（值得记住）**：我第一版 M3 把整个 `ApprovalBatch` 的 `total` 写成 `rows.len()`，
结果**编译不过**（`error[E0382]: borrow of moved value: rows`）——那不是 killed，那是没证。
改成只翻 `truncated: rows.len() < total` → `false` 之后才真红。**「变异体编译失败」与「变异被
抓住」必须区分，否则一次失败的编译会被记成一次成功的证伪。**

## 6. 偏差（相对 `jobs/JOB-0037` 已冻结的队列 API）

1. **不新增 `ErrorCode`**。`decide`/`submit` 的所有新语义走 `INVALID_ARGUMENT` +
   `details.reason`（含 `"unknown-decision"` 这类本层新词）；`QueueFull` 报
   `BACKPRESSURE`，因为它是唯一「稍后重试就是正确处置」的一类。理由：`ErrorCode` 是十元冻结
   闭集，`packages/contracts` 里有孪生 TS 清单，本 job 的写作用域不许改它。
2. **`ApprovalService::decide` 不改 `agent-runtime` 的检查顺序**。队列本体的顺序是
   存在 → 终态 → 形状 → 过期；本层原样透传。因此「已过期的请求再被批准」报
   `approval_queue_already_decided` 而不是 `approval_queue_expired`——这条在
   `expiring_a_window_stops_it_from_being_approvable` 里被显式钉住，免得后人以为是 bug。
3. **工具名白名单是编译期表，不是运行期校验**。`Approval::tool` 是 `&'static str`，为运行期
   字符串造 `'static` 等于把「工具不能改名提权」这条防线拆掉。代价：新工具要同时改
   `APPROVAL_TOOL_NAMES` 与 `ToolRegistry`，编译器会提醒。
4. **`batch` 是按 id 升序的前 N 条，不是「只列待批」**。`total`/`pending` 分开报，正是为了让
   面板能同时显示「历史」与「还等着多少」。若要分状态过滤，是下一片的参数。
5. **`expire_due` 的返回用 `id = 0` 占位**。它的语义是「整批过期了几条」，`expired` 字段才是
   答案；`id` 在这里没有意义，但保留字段避免多一种 wire 形状。
6. **`ApprovalService` 不持有任何 runtime 句柄**。这是不变量 1 的**结构性**保证（而不是纪律
   保证）：类型里没有 runtime，就无从写 ledger。

## 7. 未验证（写清楚，免得被当成已验证）

1. **宿主 IPC 命令不存在**：没有 `approval_submit` / `approval_decide` / `approval_list`，
   所以「前端能点一下批准」在真实应用里**做不到**。
2. **没有 UI 面板**；`apps/studio/src/**` 一行未改。
3. **没有持久化**：队列与 runtime 的 ledger 一样只在内存里，进程退出即丢。
4. **没有真实模型 turn**：`ToolRegistry` 里注册的工具不带 approval 参数，`call_tool` 的
   `ToolRequest::approval` 由调用方给；「模型请求 → 生成待批 → 人批复 → 放行」这条链**只走通
   了后半段**（本 job 的测试是手工把 approval 递给 `grant_approval`）。
5. **没有并发**：`ApprovalService` 不是 `Sync`，多线程宿主需要外部加锁；未测。
6. **没有跨会话/跨世界的隔离**：队列是进程级单例形状，两个世界同时开场时待批项会混在一起。
7. **未跑整仓门禁**：本 job 只跑了 `-p app-api` 与边界扫描；整仓 `cargo test --workspace`
   与 `just verify` 由主理人在收口时跑（结果见提交信息）。
8. **`agent.sqlite` 不存在**：`grep agent.sqlite` 在全仓 `.rs` 里零命中。

## 8. 安全与性能

- **安全**：队列只存「请求」与「答复」，不存任何密钥；`note` 字段由队列本体限制 `MAX_NOTE_BYTES`（512），
  且**不脱敏**——操作者写的备注会原样回到 UI 与审计。它与诊断包（JOB-0030 的 `redact.rs`）
  是两条独立的路径，**诊断包不覆盖这里的 note**；若备注将来允许自由文本，需要接入同一套脱敏。
- **性能**：`submit`/`decide` 是 O(pending) 的线性扫描（队列上限 `MAX_PENDING = 256`），
  `batch` 是 O(limit)。没有基准测试，因为上限本身就是常数级。

## 9. 结论

`agent-runtime` 从「UNREACHABLE LIBRARY」变成了「有一个产品可达入口」，并且这个入口的
第一不变量（**队列授权 ≠ 放行**）有端到端测试与结构性保证。但它距离 CAP-107 的「前端审批
页面」还差宿主命令、面板、持久化三件，距离 CAP-119 的「清单」还差对外视图。判定 **partial**。

## 10. 本批次的两次工具事故（我自己踩的，记下来免得重踩）

1. **PowerShell here-string 把 `@"…"@` 里的内容吃掉字符**：我用 `pwsh -Command` 跑内联
   Python 去改 `crates/app-api/Cargo.toml`，写进去的注释里 `app-api` 变成了 `pp-api`、
   `agent-runtime` 变成了 `gent-runtime`、反引号全部消失，最后 `cargo` 直接报
   `error: invalid comment character, expected printable characters`。
   **纪律（早已写过，这次又犯）**：含反引号或中文标点的补丁必须写成 `.py` 文件再 `python <file>`。
2. **变异驱动器不能用「挑几个环境变量」的子环境**：我第一版 `ENV` 只传
   `CARGO_TARGET_DIR` 与 `PATH`，结果 rustup 拿不到 `CARGO_HOME`/`RUSTUP_HOME`，试图从
   `static.rust-lang.org` 同步 `1.96.0`，离线环境 DNS 失败，屏幕上出现
   `error: could not download file from 'https://static.rust-lang.org/dist/channel-rust-1.96.0.toml.sha256'`
   ——驱动器把「基线红」当成「原始树已经是红的」，拒绝变异。
   **纪律**：变异驱动器用 `dict(os.environ)`，只额外覆盖 target 目录。
