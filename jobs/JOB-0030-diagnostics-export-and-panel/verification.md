# JOB-0030-diagnostics-export-and-panel 验证

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（CAP-114 剩余部分与 CAP-115 的 UI 缺口按本契约交付完成；全仓 `cargo fmt` 未闭合，红点在禁改目录） |

> 交付物：`.wcdiag` 诊断包导出、`diagnostics.enabled` 开关、真实 `record()` 埋点、
> 宿主两条诊断 IPC、Studio 诊断面板。契约见同目录 `contract.md`。
> 本文所有输出均为本机原始输出（`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-diagui`），
> 采集时间 2026-11-17 19:15–19:32（Asia/Shanghai）。

> **绑定提交：c83007f**（Ship the diagnostics package, its switch and a real panel）。
>
> **判定：partial**（主理人口径）。本文件 §5 记的缺口全部成立；`save.commits` 恒 0 已作为跨 crate 待办挂出。
>
> **主理人独立复核**（2026-11-17 19:34–19:39）：`cargo test -p app-api --all-targets` → **311 passed / 1 ignored / 16 target**；`cd apps\studio\src-tauri; cargo test --all-targets` → **33 passed / 2 target**；`npx vitest run` → **332 passed / 22 文件**；`npm run typecheck` exit 0；`cargo fmt -p app-api -- --check` 与宿主 `cargo fmt -- --check` exit 0；`boundary-check` → `violations=0 files_scanned=473`，`ui-world-state-writes: 59 file(s), 0 hit(s)`、`database_ownership` 0 forbidden hit。
> 它报的「全仓 `cargo fmt --all -- --check` 红」属实，但红点全在 `crates/agent-runtime/**`——那是并行单元的未完成文件，不是本 job 引入；同理 `cargo clippy -p app-api` 当时被 `world-sim` 的在途代码（`clippy::needless_lifetimes`）挡在编译阶段，我已把原文转给该单元。
> `apps/studio/src/pages/WorldPage.tsx` 的 CRLF→LF 归一化经核对**没有产生实际差异**（`git diff --stat` 只有 +27 行）。
>
## 1. 目标与范围

### 1.1 本 job 的可观察结果

| # | 结果 | 判据 |
| --- | --- | --- |
| R1 | app-api 能把诊断状态落成自校验的 `.wcdiag/` 目录 | `tests/diagnostics_export.rs` 9 条全绿 |
| R2 | 包内不含用户名/绝对路径/密钥 | 污染源注入后逐字节扫描 + 占位符存在 |
| R3 | `enabled = false` 时 `record()` 变 no-op、导出被拒且不落盘 | `a_disabled_switch_freezes_the_counters` / `a_disabled_switch_refuses_the_export_and_writes_nothing` |
| R4 | 真实调用后计数器不为 0 | `every_lifecycle_counter_is_non_zero_after_one_real_session`（变异 c 可证其非假） |
| R5 | 宿主有 17/18 两条诊断 IPC | 宿主 33 条测试，其中 4 条为本 job 新增 |
| R6 | 界面上看得到诊断数据 | `DiagnosticsPanel.test.tsx` 15 条 + 前端全量 332 条绿 |

### 1.2 明确不在范围内

- 延迟直方图（`Metric` 闭集 8 条冻结，见 contract §2 非目标）；
- `world-store` / `world-sim` 侧埋点（`save.commits` 的真实递增点不在作用域）；
- zip 压缩形态的包；
- `packages/contracts` 的 wire 类型同步（见 §6.2 已知偏差）；
- 诊断数据远程上报。

### 1.3 写作用域自查

本 job 改动的文件**全部**落在允许范围内：
`crates/app-api/**`、`apps/studio/src-tauri/**`、`apps/studio/src/**`、
`jobs/JOB-0030-diagnostics-export-and-panel/**`。
未改动 `crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、
`crates/agent-runtime/**`、`packages/contracts/**`、`docs/**`、`tools/**`、`tests/**`、`justfile`。

## 2. 交付物清单（逐文件）

### 2.1 新增

| 文件 | 内容 |
| --- | --- |
| `crates/app-api/src/diagnostics/switch.rs` | 开关：`ENV_VARIABLE`、`enabled()`、`set_enabled(bool)->bool`、`parse_override`、`apply_environment_override`、受门的 `record` / `record_by` / `record_op` |
| `crates/app-api/src/diagnostics/ops.rs` | 6 条生命周期算子闭集 `DiagnosticsOp` + `Operations` + `OperationsSnapshot` + `REASON_DISABLED` |
| `crates/app-api/src/diagnostics/package.rs` | 报告构建、脱敏汇点 `scrub`、`content_hash`、清单读写、`export_diagnostics(_with)`、`read_package`、`package_reasons` |
| `crates/app-api/tests/diagnostics_production.rs` | 9 条「真实调用后计数器 > 0」的证明 |
| `crates/app-api/tests/diagnostics_export.rs` | 9 条包布局/脱敏/拒绝码证明 |
| `apps/studio/src/diagnostics/client.ts` | IPC 传输 + 手写类型 + 严格运行时解析 |
| `apps/studio/src/diagnostics/client.test.ts` | 18 条解析/请求测试 |
| `apps/studio/src/diagnostics/errors.ts` | 稳定码 → 中文文案映射（开关关闭、已存在、路径被拒、过大等） |
| `apps/studio/src/diagnostics/errors.test.ts` | 12 条映射测试 |
| `apps/studio/src/diagnostics/DiagnosticsPanel.tsx` | 面板：两张计数器表、错误环、四项采样、导出三态、脚注 |
| `apps/studio/src/diagnostics/DiagnosticsPanel.test.tsx` | 15 条视图测试 |

### 2.2 追加式修改（共享文件）

| 文件 | 追加内容 | 是否重排既有内容 |
| --- | --- | --- |
| `crates/app-api/src/diagnostics/mod.rs` | 新模块声明与 re-export；可达性测试改为逐类型 `assert_type::<T>()` | 否 |
| `crates/app-api/src/diagnostics/sample.rs` | `session()`（`OnceLock` 稳定会话）、`sample_session()` | 否 |
| `crates/app-api/src/export.rs` | `pub(crate) mod hash/import/manifest/paths`、`write_artifact` 升为 `pub(crate)`、`export_world` 拆成 wrapper + `export_world_inner` | 否 |
| `crates/app-api/src/export/import.rs` | `import_world` 拆成 wrapper + `import_world_inner` | 否 |
| `crates/app-api/src/projection.rs` | `projection_query_with_correlation_id`、`list_worlds` 各拆 wrapper + inner 并埋点 | 否 |
| `crates/app-api/src/narrative.rs` | `narrative_batch` 拆 wrapper + inner 并埋点 | 否 |
| `crates/app-api/src/workspace.rs` | `Workspace::projection_query` 成功后记 `world.open` | 否 |
| `apps/studio/src-tauri/src/lib.rs` | 两条命令 + 两个适配器 + 启动环境覆盖 + 顶部注释 16→18 + 冻结测试同步 + 4 条新测试 | 否 |
| `apps/studio/src/App.tsx` | 可选 `diagnosticsClient?`，模块作用域默认 client，透传 | 否（仅该 JSX 块缩进规范化） |
| `apps/studio/src/App.test.tsx` | 注入 mock 诊断 client（6 处渲染） | 否 |
| `apps/studio/src/pages/WorldPage.tsx` | 可选 `diagnosticsClient?` + `DiagnosticsPanel` 挂载在末尾 | 否（文件由 CRLF 规范化为 LF） |
| `apps/studio/src/styles.css` | `.facts__table` 系列样式 | 否 |

### 2.3 计数语义（实测口径）

- 算子计数 = **尝试次数**（成功与失败都 +1）；唯一例外 `world.open` 只在拿到页面后 +1。
- `Metric::ProjectionPages` 只在成功分支 +1（数「服务出去的页」）。
- `record_error` **不受**开关影响（关掉诊断仍要留下崩溃证据）。

## 3. 关键实现点（供评审）

1. **单一脱敏汇点**：`package.rs` 里 `fn scrub(redactor, text, tally) -> String` 是唯一出口，
   逐字段过一遍 + 整份序列化字节再过一遍，随后**重新解析**证明仍是合法 JSON。
   变异 (a) 只需把这一行改成 `text.to_owned()` 即可整包泄漏——这是刻意的单点设计。
2. **无时间戳的清单**：`content_hash` 文本前缀是 `wcdiag/1`，逐行 `path\tsha256\tbytes`，
   排序后哈希；清单里没有 `exported_at` / `tick` / `world_id`，由单测白名单直接钉住。
3. **原子落盘**：复用 `.wcexport` 的 staging + 单次 `rename`，`manifest.json` **最后**写；
   写完立刻 `verify_package` 重算摘要，`read_package` 读回时再校验一次（篡改测试依赖此点）。
4. **`file_count` 与 `files.len()` 口径不同**：前者 2（载荷 + 清单），后者 1（只列载荷，
   清单不能自引用），两条断言分别钉住。
5. **面板不硬编码 8/6**：`readCounters` 接受任意非空、无重复的名字集合，未来加计数器不需要改 UI；
   数量一致性由 Rust 单测保证。
6. **宿主命令薄适配器**：`diagnostics_report` 不取 `data_dir`、不锁 workspace（它只读进程内计数器），
   `export_diagnostics` 取 `data_dir` 并锁 workspace。两条都走既有 `ApiError` 映射。

## 4. 门禁原始输出（七条）

### 4.1 `cargo test -p app-api --all-targets`

EXIT=0。16 个 target（基线 14，新增 `diagnostics_export` / `diagnostics_production`）：

```
Running unittests src\lib.rs
test result: ok. 162 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.22s
Running tests\ai_isolation.rs
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
Running tests\ai_pump.rs
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
Running tests\card_export.rs
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
Running tests\diagnostics.rs
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.14s
Running tests\diagnostics_export.rs
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.17s
Running tests\diagnostics_production.rs
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
Running tests\export_import_safety.rs
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
Running tests\export_round_trip.rs
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
Running tests\fate_chart_export.rs
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
Running tests\narrative.rs
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
Running tests\narrative_determinism.rs
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
Running tests\narrative_read.rs
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
Running tests\narrative_real_model.rs
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\projection.rs
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
Running tests\universe_map.rs
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

合计 **311 passed / 1 ignored / 0 failed**（基线 278 / 1 / 14 targets；lib 159→162，
新增两个 9 条的 target）。

### 4.2 `cd apps\studio\src-tauri; cargo test --all-targets`

EXIT=0，**33 passed / 0 failed**（基线 29，本 job 新增 4 条）：

```
test tests::the_diagnostics_commands_stay_thin_adapters_over_the_app_api ... ok
test tests::diagnostics_report_reads_the_panel_snapshot ... ok
test tests::export_diagnostics_writes_a_package_into_the_data_directory ... ok
test tests::export_diagnostics_reports_the_disabled_switch_unchanged ... ok

test result: ok. 33 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s

     Running unittests src\main.rs
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

### 4.3 `cd apps\studio; npx vitest run` 与 `npm run typecheck`

```
      Tests  332 passed (332)
   Start at  19:24:31
   Duration  4.11s (environment 68%, setup 22%, tests 6%, transform 2%, import 1%)
```

`Test Files 22 passed (22)`，EXIT=0（基线 287 passed / 19 文件；本 job 新增 45 条，无回归）。

```
> studio@0.1.0 typecheck
> tsc --noEmit
```

EXIT=0（仅 npm 自身的 `Unknown user config "store-dir"` 告警，与本次改动无关）。

### 4.4 `cargo clippy --workspace --all-targets --all-features -- -D warnings`

EXIT=0（首轮曾因我自己的两处 `-D warnings` 错误而红，已修，见 §5.4）：

```
    Checking agent-runtime v0.1.0 (D:\WorldCreation\crates\agent-runtime)
    Checking app-api v0.1.0 (D:\WorldCreation\crates\app-api)
    Checking worldctl v0.1.0 (D:\WorldCreation\tools\dev\worldctl)
    Checking contracts-gen v0.1.0 (D:\WorldCreation\tools\dev\contracts-gen)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.34s
```

### 4.5 `cargo fmt --all -- --check`

**EXIT=1，但不是我的文件。** 采集时刻（19:26）的原始 diff 头部：

```
Diff in \\?\D:\WorldCreation\crates\agent-runtime\src\satisfaction.rs:356:
Diff in \\?\D:\WorldCreation\crates\agent-runtime\src\satisfaction.rs:397:
Diff in \\?\D:\WorldCreation\crates\agent-runtime\src\satisfaction.rs:443:
Diff in \\?\D:\WorldCreation\crates\agent-runtime\src\satisfaction.rs:699:
Diff in \\?\D:\WorldCreation\tools\dev\worldctl\src\census.rs:45:
```

我的两个包**独立复查为绿**：

```
cd D:\WorldCreation; cargo fmt -p app-api -- --check          → EXIT=0
cd apps\studio\src-tauri; cargo fmt -- --check                → EXIT=0
```

19:31 复查时 `census.rs` 已被兄弟单元修好，但 `crates/agent-runtime/` 又多了三处未格式化文件
（`chronicle.rs` 411/576/600/671、`copilot.rs:693`、`group_chat.rs:940`）——说明该 crate 正被
**另一个单元同时编辑**。`crates/agent-runtime/**` 在我的禁改清单里，因此这条门禁我**无权闭合**，
记入 §7 与 §8 的阻塞项，而不是静默修别人的文件。

首轮 fmt 红在我自己的文件上（已用 `cargo fmt -p app-api` 与 `cd apps\studio\src-tauri; cargo fmt` 修好）：
`crates/app-api/src/diagnostics/{mod.rs,ops.rs,package.rs}`、
`crates/app-api/tests/{diagnostics_export.rs,diagnostics_production.rs}`、`apps/studio/src-tauri/src/lib.rs`。
注意：本仓库不能用 `rustfmt --edition 2021 <file>` 单文件格式化，会报
`error: let chains are only allowed in Rust 2024 or later`（`sample.rs:95`），必须用 `cargo fmt -p <crate>`。

### 4.6 `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`

EXIT=0：

```
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=463 violations=0
...
note: database_ownership scan: 5 database-file reference(s), 10 owned-table reference(s), 0 forbidden_tables hit(s) across 3 owner(s) [agent-runtime, training, world-store]
note: ui-world-state-writes scan: 59 UI source file(s) checked, 0 hit(s); UI must reach world state only through app-api commands
```

两条与本次改动直接相关的规则均为 0 命中：
`database-ownership`（宿主未出现 `world.sqlite` 字面量）、
`ui-world-state-writes`（前端 59 个文件 0 处直接写世界状态——诊断面板只读 `diagnostics_report`，
导出走 `export_diagnostics` 命令）。

### 4.7 门禁小结

| # | 门禁 | 结果 |
| --- | --- | --- |
| 1 | `cargo test -p app-api --all-targets` | ✅ EXIT=0，311 passed / 1 ignored |
| 2 | 宿主 `cargo test --all-targets` | ✅ EXIT=0，33 passed |
| 3 | `npx vitest run` + `npm run typecheck` | ✅ EXIT=0，332 passed / 22 文件；tsc 无错 |
| 4 | `cargo clippy ... -D warnings` | ✅ EXIT=0，0 error 0 warning |
| 5 | `cargo fmt --all -- --check` | ❌ EXIT=1，**仅** `crates/agent-runtime/**`（本 job 禁改，兄弟单元在编） |
| 6 | `cargo run -p boundary-check` | ✅ EXIT=0，violations=0 |

## 5. 变异测试（含原始失败文本）

驱动脚本 `.tmp/mutate.py <a|b|c> <apply|revert>`：精确单次文本替换，替换前断言命中次数为 1，
因此每条变异都可复现、可回滚。三条全部**先红后回滚**。

### 5.1 变异 (a)：导出不脱敏

改动：`crates/app-api/src/diagnostics/package.rs` 的 `scrub()` 返回 `text.to_owned()`（即恒等）。

命令：`cargo test -p app-api --test diagnostics_export the_package_carries_no_user_profile_no_absolute_path_and_no_key`

原始失败：

```
---- the_package_carries_no_user_profile_no_absolute_path_and_no_key stdout ----
thread 'the_package_carries_no_user_profile_no_absolute_path_and_no_key' panicked at crates\app-api\tests\diagnostics_export.rs:163:5:
the planted context had to be redacted; nothing was replaced

failures:
    the_package_carries_no_user_profile_no_absolute_path_and_no_key

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

EXIT=101。

**加一层证明**：上面的断言只是「替换次数为 0」，不能直接说明「包里真的出现了用户名」。
为此临时加了 `crates/app-api/tests/mutation_probe.rs`（用后即删），导出包并断言 `alice_dev` /
`hunter2` / `sk-ant-api03` 都不出现。变异 (a) 下它红，且断言消息把整包打印出来：

```
"message": "C:\\Users\\alice_dev\\...\\session.log D:\\Profiles\\alice_dev\\models\\Qwen3-8B.gguf https://alice:hunter2@proxy.example.com/v1 sk-ant-api03-QWERTYUIOPASDFGH12345"
"redaction": {"applied": 0, "rules": []}
```

回滚后同一探针 `test result: ok. 1 passed`。→ **变异 (a) 成立：不脱敏必红，且泄漏内容可肉眼确认。**

### 5.2 变异 (b)：`enabled=false` 仍导出

改动：`export_diagnostics_with` 的守卫 `if !switch::enabled()` → `if false && !switch::enabled()`。

命令：`cargo test -p app-api --test diagnostics_export a_disabled_switch_refuses_the_export_and_writes_nothing`

原始失败：

```
---- a_disabled_switch_refuses_the_export_and_writes_nothing stdout ----
thread 'a_disabled_switch_refuses_the_export_and_writes_nothing' panicked at crates\app-api\tests\diagnostics_export.rs:238:10:
a disabled switch refuses the export: DiagnosticsExportReport { schema_version: 1, package_kind: "diagnostics",
  ..., file_count: 2, bytes_written: "1769", enabled: false, redactions: 0, correlation_id: "diag-export-disabled" }

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

EXIT=101。注意报告里 `enabled: false` 却 `file_count: 2`——正是「关掉了还写包」的证据。
→ **变异 (b) 成立。**

### 5.3 变异 (c)：`record()` 变 no-op（检验我的「计数器 > 0」测试是不是假测试）

改动：`crates/app-api/src/diagnostics/switch.rs` 的 `record` / `record_by` / `record_op` 函数体
全部替换为 `let _ = …;`（即受门的写入静默丢弃）。

命令：`cargo test -p app-api --test diagnostics_production every_lifecycle_counter_is_non_zero_after_one_real_session`

原始失败：

```
---- every_lifecycle_counter_is_non_zero_after_one_real_session stdout ----
thread 'every_lifecycle_counter_is_non_zero_after_one_real_session' panicked at crates\app-api\tests\diagnostics_production.rs:322:9:
narrative.query is still zero after a full session; the counting seam is not wired

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

EXIT=101。→ **变异 (c) 成立：主断言不是结构性的**，它真的依赖埋点在工作。
（这条正是 m00001 需求 6 的第 ③ 项：如果 no-op 之后它还绿，就说明测试是假的。它红了，
所以不需要换更弱的断言，也不需要额外解释为什么绿——记录实际失败文本即可。）

### 5.4 顺带修掉的两处真实缺陷（非变异，是门禁抓到的）

| 位置 | clippy 原文 | 处理 |
| --- | --- | --- |
| `package.rs:419` `scrub_sample` | `error: unnecessary `if let` since only the `Some` variant of the iterator element is used` | 改 `.into_iter().flatten()` |
| `mod.rs:80` 可达性测试 | `error: very complex type used. Consider factoring parts into `type` definitions`（`clippy::type_complexity`，17 元组） | 改为逐类型 `assert_type::<T>()` |

### 5.5 变异表小结

| # | 变异 | 期望 | 实测 | 原始失败首行 |
| --- | --- | --- | --- | --- |
| a | `scrub` 恒等（不脱敏） | 红 | ✅ 红 EXIT=101 | `the planted context had to be redacted; nothing was replaced` |
| b | 禁用开关仍导出 | 红 | ✅ 红 EXIT=101 | `a disabled switch refuses the export: DiagnosticsExportReport { … enabled: false … }` |
| c | `record*` 变 no-op | 红 | ✅ 红 EXIT=101 | `narrative.query is still zero after a full session; the counting seam is not wired` |

三条均已回滚（`git status --porcelain` 复查：`package.rs` / `switch.rs` 无 `if false &&`、
`scrub` 已恢复调用 `redactor.redact`、三个 `record*` 已恢复写入）。

## 6. 偏差、裁决与已知偏差

### 6.1 实现期裁决（在契约冻结后作出，已在 contract.md 校正）

| # | 决定 | 理由 |
| --- | --- | --- |
| D1 | 不动 `Metric` 闭集，新增 `DiagnosticsOp` 6 条 | §4.4 的 8 个计数器冻结，加第 9 个会打破 `packages/contracts` 孪生清单；而需求 3 要的世界打开/导出/导入/叙事读取在 §4.4 里根本没有对应项 |
| D2 | 算子 = 尝试计数（失败也 +1），`world.open` 与 `projection.pages` 例外 | 支持场景里「被拒绝的导出」才是最需要看到的痕迹；这两条例外数的是「真的发生了的事」 |
| D3 | 诊断清单与 `.wcexport` 清单**分类型**，不复用 `Manifest` | 后者字段含 `exported_at_tick` / `world_id` / `snapshot` 块，而诊断包按需求必须无时间戳、不属于任何世界 |
| D4 | 不使用 ts-rs `TS` derive | derive 会往 `packages/contracts` 写文件，该目录禁改 |
| D5 | 宿主 18 条命令（不是 17 条） | 导出与只读快照分开：导出要落盘+锁 workspace，报告只读进程内计数器，合成一条会让 UI 每次刷新都写文件 |
| D6 | 包是目录形态，不是 zip | zip 需要新依赖；`.wcexport/` 已是目录先例 |
| D7 | `diagnostics.json` 结尾补一个 `\n`（在脱敏之后） | 让它像文本文件；测试里 `read_to_string` + `ends_with('\n')` 更自然，且不影响 JSON 解析 |
| D8 | `file_count = 2` 而 `manifest.files.len() = 1` | 清单不能列自己（自引用哈希不可能），但「这个包里几个文件」对用户/支持人员是 2 |
| D9 | 面板不校验恰好 8/6 条 | 未来新增计数器不必改 UI；数量由 Rust 单测钉住，UI 只拒绝重复名与非法值 |
| D10 | `App.tsx` 也加可选 `diagnosticsClient?` | 默认 Tauri client 会在挂载时真发 `diagnostics_report`，否则 `App.test.tsx` 的「无 IPC 调用」断言会红；注入 mock 比放宽断言更诚实 |
| D11 | 新增的宿主命令数从「17」改「18」 | 需求允许 `+diagnostics_status`；本实现用 `diagnostics_report` 承担该职责（状态并入报告 `enabled` 字段） |
| D12 | 临时探针 `tests/mutation_probe.rs` 用完即删 | 它只服务于变异 (a) 的「包里到底有没有用户名」这层证据，留在仓库里会成为无断言价值的死代码 |

### 6.2 已知偏差（需要主理人知道，且**不由我修**）

1. **前端类型手写，未与 `packages/contracts` 同步**（作用域禁改该目录）。
   `apps/studio/src/diagnostics/client.ts` 手写 `DiagnosticsReport` / `DiagnosticsExportReport` /
   `ProcessSample` / `RecentErrorRow` 等接口，并用 `parseDiagnosticsReport` /
   `parseDiagnosticsExportReport` 做**严格运行时校验**（计数必须是十进制字符串、`content_hash` 必须
   64 位小写 hex、`file_count` 必须落在 u32、`applied` 必须是安全整数、重复计数器名直接抛错）。
   Rust 侧 `DiagnosticsReport` 也**没有** derive `TS`。
   ⇒ 后续若要生成契约，需要一次专门的「把诊断 wire 类型搬进 `packages/contracts`」任务，
   并让前端改成 import。**当前两侧靠运行时校验而非编译期契约保证一致。**
2. **`packages/contracts` 的 `FROZEN_ERROR_CODES` 未受影响**：本 job 没有新增 `ErrorCode`，
   全部拒绝都走 `INVALID_ARGUMENT` + `details.reason`，因此不需要动孪生清单。
3. **`WorldPage.tsx` 被规范化 CRLF→LF**：该文件入库时是 CRLF，而仓库 `.gitattributes` 是
   `* text=auto eol=lf`。补丁工具改写时统一成 LF。若 `git diff` 显示整文件变更，原因是这个，
   不是内容重排——已在 §2.2 记录。
4. **`crates/app-api/src/export.rs` 的可见性放宽**（`mod hash/import/manifest/paths` → `pub(crate)`、
   `write_artifact` → `pub(crate)`）：为复用既有落盘与哈希实现。这是 crate 内可见性，不改变外部 API。

## 7. 未验证项与残余风险

| # | 未验证 | 原因 | 风险 / 后续 |
| --- | --- | --- | --- |
| U1 | 真 Tauri 应用里点「导出诊断包」并肉眼看到路径 | 需要启动 GUI 应用并手点；本单元只跑自动化测试（宿主 33 条测试直接调用适配器，覆盖落盘与日志） | 低。IPC 形状、落盘、日志都由宿主测试覆盖；未覆盖的只有 WebView 事件绑定 |
| U2 | zip 形态的诊断包 | 不在范围（contract §2 非目标） | 无 |
| U3 | 延迟直方图（p50/p99） | `Metric` 闭集冻结，且需要新包 schema 版本 | 记录为 CAP-114 后续项 |
| U4 | `save.commits` 在生产中不为 0 | 真实递增点在 `world_sim::WorldSession::save`，禁改 | `save.commits` 会一直是 0；这是**已知的埋点缺口**，不是 bug |
| U5 | 非 Windows 平台的采样 | `sampling_supported()` 是 `cfg!(windows)`；本机只能验 Windows 路径 | `ProcessSample` 字段可空 + `unavailable_reason`，UI 显示「不可用」而不崩；已在 `sample.rs` 单测覆盖空值形状 |
| U6 | 符号链接拒绝在无权限建链接的机器上 | 测试内 `cmd /C mklink /J` 不可创建时打印 `UNAVAILABLE: … skipping the symlink case` 并跳过 | 本机**实测创建成功**且返回 `symlink`；CI 上可能跳过 |
| U7 | `cargo fmt --all -- --check` 全仓绿 | `crates/agent-runtime/**` 正在被兄弟单元编辑且未格式化，我禁改 | 需主理人在合并前统一 `cargo fmt --all`；我的两个包已独立绿 |
| U8 | 诊断包在高并发导出下的行为 | 每次调用用新 correlation id，理论上不会撞路径；未做并发压测 | 低。若两个进程同秒导出，各自 data_dir 不同或 id 不同 |
| U9 | 面板的可访问性（键盘/读屏） | 只做了语义标签与按钮，未做 axe 扫描 | 与仓库其它面板同一水平，非本 job 独有 |

## 8. 需主理人同步的 docs 变更

以下内容**不在我的写作用域**（`docs/**` 禁改），但本次交付使其过时或不完整：

1. **命令总数 16 → 18**：任何写着「16 条 IPC」的文档/表格需加
   `export_diagnostics`（无入参，返回 `DiagnosticsExportReport`）与
   `diagnostics_report`（无入参，返回 `DiagnosticsReport`）。
2. **CAP-114 的计数器口径**：`docs/**` 若列了 §4.4 的 8 个计数器，需要补一句：
   诊断包还带一组**独立**的 6 条生命周期算子（`world.list` / `world.open` / `projection.query` /
   `world.export` / `world.import` / `narrative.query`），它们是**尝试计数**，
   不在 §4.4 闭集内、不参与 `packages/contracts` 的生成。
3. **新增原因码 2 个**：`destination-exists`、`diagnostics-disabled`。
   连同既有路径安全五码，诊断包的拒绝码闭集是 7 条。若 docs 里有「路径安全原因码枚举」的清单，
   需要说明「诊断包额外有两个自有原因码」。
4. **`diagnostics.enabled` 开关的语义**：进程级、默认开、环境变量 `WORLDCREATION_DIAGNOSTICS`
   覆盖、关闭时 `record*` no-op 但**错误环仍然记录**、导出被拒且不落盘。若 docs 描述
   「诊断开关关闭后什么都不记录」，需要改成「计数器与算子停止累加，错误环继续记录」。
5. **`.wcdiag` 包格式**：`diagnostics.json` + `manifest.json`，逐文件 sha256，
   `content_hash` 前缀 `wcdiag/1`，**无时间戳、无 tick、不属于任何世界**。
   若 docs 有「导出产物」总表（`.wcexport` / 卡片 / 命运图），需加 `.wcdiag`。
6. **`save.commits` 仍是 0 的已知缺口**：建议在 CAP-114 的剩余工作里显式记一条
   「`world-store` 侧 `save.commits` 埋点」的待办，否则读者会以为计数器全接通了。
7. **前端诊断类型未进 `packages/contracts`**：若 docs 声称「所有 IPC 类型均由 ts-rs 生成」，
   需要加例外说明（诊断面板的类型是手写 + 运行时校验，见 §6.2）。

## 9. 完成判据清单

- [x] `.wcdiag` 包导出（`diagnostics.json` + `manifest.json`，逐文件 sha256，`content_hash` 绑自身 `files[]`）
- [x] 无时间戳、无 tick、无 world_id（单测白名单钉住）
- [x] 包内无用户名 / 绝对路径 / 密钥（污染源注入 + 逐字节扫描 + 占位符存在 + 变异 a）
- [x] 落盘复用既有路径安全规则与原子写（staging + rename + 写后自校验）
- [x] 原因码闭集 7 条，前 5 条逐字复用 `RejectReason::as_str()`
- [x] `diagnostics.enabled` 开关（默认开、环境变量覆盖、关闭时 `record*` no-op）
- [x] 关闭时导出被拒（`diagnostics-disabled`）且磁盘上什么都不留（变异 b）
- [x] 开关状态进包（`enabled` 字段）+ 报告可见
- [x] 真实 `record()` 埋点：`projection_query` / `list_worlds` / `narrative_batch` / `export_world` / `import_world` / `workspace::projection_query`
- [x] 「跑过用例后计数器 > 0」是真测试（变异 c 使其红）
- [x] 宿主第 17 条 `export_diagnostics` + 第 18 条 `diagnostics_report`，走既有 `ApiError` 映射
- [x] 顶部注释 16→18、snake_case 冻结测试同步（宿主 33 条绿）
- [x] Studio 面板：计数器表格、错误环（最新在前、可读稳定码、最近 5 条 + 总数提示）
- [x] 面板采样四项（rss / handles / threads / cpu），空值显示「不可用」而非 0
- [x] 导出按钮三态（进行中 / 成功显示路径+字节数+content_hash / 失败显示稳定码+correlation）
- [x] 面板脚注写明「本地采样、不含用户正文、不联网上报」
- [x] 空态存在且不造假数据
- [x] 面板挂在 `WorldPage` 末尾，`WorldPage`/`App` 均可注入 client
- [x] 变异 a / b / c 三条全部先红，原始失败文本已记录，全部回滚
- [x] 门禁 1–4、6 全绿；门禁 5（fmt）仅因**禁改目录**红，我的两个包独立绿
- [x] boundary-check violations=0，两条相关规则 0 命中
- [x] `contract.md` / `verification.md`：UTF-8 无 BOM、无 CR、结尾换行

**结论：CAP-114 剩余部分与 CAP-115 的 UI 缺口按本契约交付完成。** 唯一未闭合的门禁是全仓
`cargo fmt`，其红点全部落在 `crates/agent-runtime/**`（本 job 禁改、正被兄弟单元编辑），
需主理人在合并前统一格式化；本 job 的两个 crate 独立复查为绿。
