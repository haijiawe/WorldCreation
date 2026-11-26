# JOB-0030-diagnostics-export-and-panel 契约

> 开工前冻结：`.wcdiag` 包布局、`diagnostics.enabled` 开关语义、计数器/算子闭集、宿主 IPC 形状、
> Studio 面板的三态与测试锚点。任何与本文的偏差记入 `verification.md` 第 6 节。
>
> 本文件在实现完成后按实际交付校正过一次（第 3.2、3.4、5.2、5.3、6、7、8 节）；凡与「开工时冻结」
> 不一致之处，差异原因写在 `verification.md` 第 6 节，不在此处静默改写。

## 1. 身份与状态

- job_id：`JOB-0030-diagnostics-export-and-panel`
- 状态：completed
- owner：`u-diag-ui`（单单元；职责：app-api 的 `.wcdiag` 导出与开关、真实埋点、宿主两条 IPC、
  Studio 诊断面板、≥3 条变异证明、本目录两份文档）
- 开始日期：2026-11-17
- 依赖 job / 外部决策：
  - `JOB-0013-release-and-diagnostics` 切片 B：`crates/app-api/src/diagnostics/{mod,errors,metrics,redact,sample}.rs`
    已存在（8 个闭集计数器、20 条错误环、脱敏器、进程采样）。本 job **复用**，不改它们的语义。
  - `JOB-0020-fate-chart-export` / `JOB-0021-character-and-world-cards`：清单形态先例（逐文件 sha256、
    `content_hash` 绑自身 `files[]`、**无时间戳无 tick**、`content_hash` 算法文本化）。
  - `JOB-0013` 切片 A（CAP-093）：`.wcexport/` 的路径安全规则、`RejectReason` 闭集、staging + rename 原子落盘。
    本 job **复用** `export::paths` / `export::write_artifact`，不另造一套。
- 是否可与其他 job 并行：yes。只新增 `crates/app-api/src/diagnostics/{switch,ops,package}.rs`、
  `crates/app-api/tests/{diagnostics_production,diagnostics_export}.rs`、`apps/studio/src/diagnostics/**`、
  `jobs/JOB-0030-diagnostics-export-and-panel/**`；对共享文件
  （`crates/app-api/src/diagnostics/mod.rs`、`crates/app-api/src/diagnostics/sample.rs`、
  `crates/app-api/src/export.rs`、`crates/app-api/src/export/import.rs`、`crates/app-api/src/projection.rs`、
  `crates/app-api/src/narrative.rs`、`crates/app-api/src/workspace.rs`、`crates/app-api/src/lib.rs`、
  `apps/studio/src-tauri/src/lib.rs`、`apps/studio/src/App.tsx`、`apps/studio/src/pages/WorldPage.tsx`、
  `apps/studio/src/styles.css`）只做**追加式**改动：不重排既有条目、不改既有导出顺序、不改既有原因码字符串。
- 并行时不会触碰的其他 owned paths：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、
  `crates/world-ai/**`、`crates/model-client/**`、`crates/agent-runtime/**`、`crates/mcp-client/**`、
  `crates/fate-engine/**`、`crates/world-gen/**`、`crates/process-guard/**`、`packages/contracts/**`、
  `tools/**`、`tests/**`、`justfile`、`docs/**`。

## 2. 目标

用一句话写可观察结果：**在 `diagnostics.enabled = true` 时，app-api 能把当前诊断状态
（8 个 §4.4 计数器 + 6 个生命周期算子 + 最近 20 条错误环 + 一次进程采样 + 版本 + 平台 + 开关状态）
落成一个自校验的 `.wcdiag/` 目录（`diagnostics.json` + `manifest.json`，逐文件 sha256，无时间戳无 tick），
包内**不含**用户名、绝对路径、密钥；`enabled = false` 时 `record()` 变 no-op 且导出被拒（稳定原因码
`diagnostics-disabled`）；真实调用 `projection_query` / `narrative_batch` / `list_worlds` / `export_world` /
`import_world` 之后对应计数器 **> 0**；桌面宿主多出 2 条 IPC（`export_diagnostics` / `diagnostics_report`）；
Studio 的「诊断」面板能在界面上看到计数器表格、错误环、三项采样、导出按钮的三态。**

### 对应 capability

- `CAP-114`（可观测性/诊断）：剩余部分——诊断包导出、开关、真实埋点。
- `CAP-115`（UI 可见性）：剩余缺口——用户明确要求「文字要上 UI」，本 job 是唯一把诊断数据渲染到界面上的切片。
- `CAP-093`：路径安全规则与原因码词汇（复用，不改）。
- `CAP-097` / `CAP-079`：清单形态先例（复用，不改）。

### 非目标

- **不做延迟直方图**：`metrics.rs` 的注释与 `Metric` 闭集已冻结（8 个变体，`EXPECTED: [&str; 8]`）；
  加第 9 个变体会打破 `packages/contracts` 的孪生清单（不在本 job 作用域）。延迟直方图需要独立的
  `histograms.json` 与新的包 schema 版本，属独立决策。
- **不做 `record()` 的 `world-store` / `world-sim` 埋点**：`save.commits` 的真实递增点在
  `world_sim::WorldSession::save`（不在作用域）。本 job 只在 `app-api` 的公开入口埋点，
  `save.commits` 仍可能为 0——这一点在 `verification.md` 第 7 节如实列为未验证项。
- **不做 zip 压缩**：包是目录形态（与 `.wcexport/` 一致）。zip 需要新 crate 依赖。
- **不改 `packages/contracts`**：新增的 wire 类型**不** derive `TS`，前端手写类型 + 运行时校验。
  这是已声明的已知偏差（`verification.md` 第 6 节）。
- **不做诊断数据的远程上报**：包只在本地落盘，不外发。

## 3. `.wcdiag` 包布局（冻结）

```
<data_dir>/diagnostics-<correlation-id>.wcdiag/
├── diagnostics.json
└── manifest.json
```

### 3.1 `diagnostics.json`

UTF-8、`serde_json::to_vec_pretty`，脱敏后再补一个结尾 `\n`。字段（`deny_unknown_fields`）：

```jsonc
{
  "schema_version": 1,              // u32，本结构的版本
  "package_kind": "diagnostics",    // 常量
  "app_version": "0.1.0",           // app_api::diagnostics::app_version()（CARGO_PKG_VERSION）
  "diagnostics_schema_version": 1,  // u32，counters/errors/sample 的 wire 版本
  "enabled": true,                  // 导出时刻的开关状态
  "platform": "windows",            // ProcessSample.platform
  "metrics":    [{ "name": "model.calls", "value": "0" }],        // 恒 8 条，按 name 升序
  "operations": [{ "name": "projection.query", "value": "3" }],   // 恒 6 条，按 name 升序
  "sample":     { "platform": "windows", "rss_bytes": "…", "handle_count": "…",
                  "thread_count": "…", "cpu_time_ms": "…", "cpu_percent_milli": "…",
                  "unavailable_reason": null },
  "errors":     [{ "code": "INVALID_ARGUMENT", "correlation_id": "studio-7",
                   "source": "projection_query", "message": "…" }],  // 时间顺序（旧→新），≤20 条
  "redaction":  { "applied": 2, "rules": ["user-profile"] }
}
```

规则：
- 所有计数都是**十进制字符串**（`value`），不是数字——与既有 `MetricCount` 一致，避免 JS 精度问题。
- `metrics` 由 `global_metrics().snapshot()` 生成，恒为 `Metric::ALL` 的 8 条；`operations` 由
  `operations_snapshot()` 生成，恒为 `DiagnosticsOp::ALL` 的 6 条。**Rust 侧不做「有什么写什么」**，
  因为那会让 UI 无法区分「没埋点」与「没数据」。
- **前端不硬编码 8/6**：`readCounters` 接受任意非空名字集合（未来的新计数器不需要改 UI 就能显示），
  只拒绝重复名字与非法值。数量一致性由 Rust 侧单测钉住（见第 8 节），UI 侧不重复钉。
- `errors` 是**最旧在前**的顺序（与 `recent_errors()` 一致），UI 反向渲染。
- **脱敏**：`package_kind`、`app_version`、`sample` 的六个可空字段、每个 `metrics[]/operations[]` 的
  `name` 与 `value`、每个 `errors[]` 的 `{code,correlation_id,source,message}` 逐个过
  `Redactor::redact`；序列化后的整份字节再整体过一遍同一 `Redactor`；然后**重新解析**证明仍是合法 JSON。
  两条路径共用一个 `scrub()` 汇点（单点可被变异验证）。包里不得出现：用户名（`%USERPROFILE%` 占位）、
  盘符绝对路径（`%MODEL_DIR%/` 占位）、`sk-…` 密钥（`%REDACTED%` 占位）、URL userinfo（`%USERINFO%` 占位）。
- `redaction` 块记录**累计替换次数**与命中的规则名（不含替换前文本），便于支持人员判断「这个包有没有被脱敏过」。

### 3.2 `manifest.json`

复刻 `JOB-0020/0021` 的清单形态，但**去掉了时间戳、tick、world_id**（诊断包不属于任何世界）：

```jsonc
{
  "schema_version": 1,
  "package_kind": "diagnostics",
  "app_version": "0.1.0",
  "diagnostics_schema_version": 1,
  "content_hash": "…64 hex…",
  "files": [
    { "path": "diagnostics.json", "sha256": "…", "bytes": 1234 }
  ]
}
```

- `files` 只覆盖**载荷文件**（`diagnostics.json`），不含 `manifest.json` 自身（自引用哈希不可能）。
  因此 `DiagnosticsExportReport.file_count = 2`（载荷 + 清单），而 `manifest.files.len() = 1`——
  两个数字口径不同，测试分别钉住。
- `content_hash` 绑的是自身 `files[]`，算法与 `wcexport/1` 同构、前缀不同：

  ```
  wcdiag/1
  <package_kind>
  <app_version>
  <diagnostics_schema_version>
  <path>\t<sha256>\t<bytes>\n     // 按 path 升序
  ```

  然后 `sha256_hex`。**没有**任何时间、tick、机器名、用户名参与。
- `content_hash` 是「清单内容的纯函数」：`compute_content_hash` 与 `expected_content_hash` 必须一致，
  文件顺序不影响结果，篡改任一 `sha256`/`bytes` 都会被 `validate()` 拒绝。
  **不**断言「两次真实导出逐字节相同」：每次导出都会重新采样进程（rss/线程数/CPU 会变），
  载荷因此不同——这是设计要求，不是缺陷。无时间戳/无 tick 由
  `a_manifest_never_carries_a_timestamp_or_a_tick` 与字段白名单直接钉住。

### 3.3 落盘规则（复用）

- 目标目录必须**不存在**（存在 ⇒ 拒绝，不覆盖）；父目录必须存在。
- staging 目录 `.<name>.tmp-<pid>-<seq>` → 写载荷 → **最后**写 `manifest.json` → 单次 `fs::rename`
  （复用 `export::write_artifact`）。
- 写完后自校验：重读每个文件、重算 sha256、与清单比对（`verify_package`）；`read_package` 读回时再校验一次，
  并把「摘要不符」「长度不符」分成两条不同的错误文本。
- 路径成分过 `paths::validate_relative`、大小过 `check_file_size` / `check_total_size`。

### 3.4 原因码闭集（`ApiError.details.reason`）

`ErrorCode` 闭集（10 个）**不动**；所有拒绝都走 `INVALID_ARGUMENT` + `details.reason`。
判定顺序（先命中先返回，实际实现顺序）：

1. `diagnostics-disabled` — 开关关闭，且在**任何落盘动作之前**判定；
2. `symlink` — 目标路径是符号链接或目录联接（`fs::symlink_metadata`）；
3. `destination-exists` — 目标已存在且不是链接；
4. `not-a-directory` — 父目录不存在/不是目录；
5. `path-escape` / `case-collision` / `too-large` — 载荷文件名与大小检查。

| reason | 触发 |
| --- | --- |
| `path-escape` | 文件名含 `..` / 绝对路径 / 分隔符（复用 `RejectReason::PathEscape`） |
| `symlink` | 目标是符号链接（复用 `RejectReason::Symlink`） |
| `case-collision` | 载荷文件名大小写不唯一（复用 `RejectReason::CaseCollision`） |
| `too-large` | 单文件 > 512 MiB 或总量 > 2 GiB（复用 `RejectReason::TooLarge`） |
| `not-a-directory` | 父目录不存在 / 目标不是目录（复用 `RejectReason::NotADirectory`） |
| `destination-exists` | 目标已存在（判定在 `not-a-directory` **之前**，见上面的顺序） |
| `diagnostics-disabled` | `enabled = false` 时请求导出（判定最先） |

前五个字符串**逐字复用** `RejectReason::as_str()`；`package_reasons()` 返回排序后的 7 条并集，
由 `the_reason_code_closed_set_is_exactly_the_frozen_seven`（集成）与
`the_reason_code_closed_set_is_exactly_the_frozen_list`（单测）各钉一次。

### 3.5 已知限制（记录，不修）

- 脱敏是**包过滤器，不是安全边界**：`redact.rs` 的模型路径规则遇到含空格的路径会停止扫描，
  因此「模型文件名」（如 `Qwen3-8B.gguf`）会保留，只有用户自选的模型**目录**被替换成 `%MODEL_DIR%/`。
  目录才是可识别信息，文件名不是——但必须记录，否则读者会以为整条路径都消失了。
- `sk-ant-…` 会被替换成 `sk-%REDACTED%`（api-key 规则保留前缀，便于人工判断密钥类型）。

## 4. `diagnostics.enabled` 开关（冻结）

- 进程级 `static AtomicBool`，**默认 `true`**（不打开就看不到任何诊断，等于回到现状）。
- `switch::enabled() -> bool`；`switch::set_enabled(bool) -> bool`（返回**旧值**，便于测试恢复现场）。
- 启动时可用环境变量覆盖：`WORLDCREATION_DIAGNOSTICS=0|false|off` → 关；
  `1|true|on` → 开；其他值/未设置 → 不动（值会 `trim` 并转小写）。解析函数纯函数
  `switch::parse_override(&str) -> Option<bool>`，宿主在 `run()` 里调用一次并记一条日志。
- 关闭时：
  - `diagnostics::record(metric)` / `record_by` 是 **no-op**（分母/分子都不动；不 panic）；
  - `diagnostics::record_op(op)` 是 **no-op**；
  - `record_error(...)` 仍然写环（错误环是故障证据，不能被开关关掉——否则用户关掉诊断就再也看不到崩溃原因）；
  - `export_diagnostics(...)` 返回 `INVALID_ARGUMENT` + `details.reason = "diagnostics-disabled"`，
    **不创建任何目录**（连 staging 目录都不建）；
  - `diagnostics_report(...)` 仍可读（UI 显示「诊断已关闭」与「数据停在关闭时刻」），报告里 `enabled = false`。
- `Metric` 的 §4.4 闭集不变；开关是**门**，不是新的计数器。
- 开关是进程级而非每世界级：诊断面板读的是整个进程的计数器，没有 `world_id` 维度。

## 5. 计数器与生命周期算子（冻结）

### 5.1 §4.4 计数器（不改）

`Metric` 仍是 8 个：`model.calls`、`model.empty_completions`、`model.failures`、`projection.pages`、
`proposal.accepted`、`proposal.expired`、`proposal.rejected`、`save.commits`。

### 5.2 新增 `DiagnosticsOp`（改包布局的加性扩展）

§4.4 里没有「世界打开 / 导出 / 导入 / 叙事读取」这四类，但需求 3 要求埋点。裁决：**不动 `Metric`**，
新增独立闭集 `DiagnosticsOp`（6 条，按 name 升序）：

| name | 递增点 | 语义 |
| --- | --- | --- |
| `world.list` | `projection::list_worlds` 返回前 | 尝试次数（成功与失败都计） |
| `world.open` | `workspace::Workspace::projection_query` 成功返回前 | 成功打开的世界数 |
| `projection.query` | `projection::projection_query_with_correlation_id` 返回前 | 尝试次数（失败也计） |
| `world.export` | `export::export_world` 返回前 | 尝试次数 |
| `world.import` | `export::import_world` 返回前 | 尝试次数 |
| `narrative.query` | `narrative::narrative_batch` 返回前 | 尝试次数 |

- 「尝试」而不是「成功」是刻意的：支持场景里「用户点了导出但被拒绝」同样要留下痕迹，且**失败路径**
  正是最需要计数的路径。唯一的例外是 `world.open`（只有拿到页面才算「打开了一个世界」）。
- `Metric::ProjectionPages` 仍在**成功**分支递增（它数的是「服务出去的页」），与尝试计数分开。
- `DiagnosticsOp::ALL` 顺序 = 上表（按 name 升序）；`name()` / `parse()` 对称。
- 单独的 `static` 注册表（6 个 `AtomicU64`），`snapshot() -> OperationsSnapshot { operations: Vec<MetricCount> }`。
- 这是**包布局的加性扩展**，对 `docs/**` 的 §4.4 无冲突（§4.4 只规定了 `metrics`）；但需要在
  `verification.md` 第 8 节列为「需主理人同步的 docs 变更」。

### 5.3 错误环的真实来源

`record_error` 在以下 seam 被调用（此前生产路径一次都没有）：

- `projection_query_with_correlation_id` 的 `Err` 分支，source = `"projection_query"`；
- `list_worlds` 的 `Err` 分支，source = `"list_worlds"`；
- `narrative_batch` 的 `Err` 分支，source = `"narrative_query"`；
- `export_world` 的 `Err` 分支，source = `"export_world"`；
- `import_world` 的 `Err` 分支，source = `"import_world"`。

`record_error` 内部已截断到 512 字符、稳定 wire 码、`details` 不入环、且**不受开关影响**——不改。

## 6. 宿主 IPC（冻结）

17、18 两条，追加在既有 16 条之后（顺序即 `generate_handler!` 顺序）：

| # | command | 入参 | 出参 |
| --- | --- | --- | --- |
| 17 | `export_diagnostics` | 无（宿主自取 `data_dir` 与版本） | `DiagnosticsExportReport` |
| 18 | `diagnostics_report` | 无 | `DiagnosticsReport` |

- 两条都走既有命令惯例：`#[tauri::command(rename_all = "snake_case")]`、`next_correlation_id()`、
  `data_dir_for_command(...)`、thin `call_*` 适配器、`log::info!` / `log_failure`。
- `diagnostics_report` 不取 `data_dir`、不锁 workspace（它读的是进程内计数器，不碰存档）；
  `export_diagnostics` 取 `data_dir` 并锁 workspace（与其它写命令一致，避免导出时另一条命令在移动目录）。
- 错误：直接返回 `ApiError`（既有映射，前端 `errors.ts` 读 `details.reason`）。
- 导出目标：`<data_dir>/diagnostics-<correlation_id>.wcdiag`（**完整** correlation id，含 `studio-` 前缀）；
  父目录就是 `data_dir`（`data_dir_for_command` 已保证存在）。每次调用新 id，因此不会撞 `destination-exists`
  ——但重复导出会在 `data_dir` 下累积多个包，这是刻意行为（包是证据，不该被覆盖）。
- 顶部注释从 "Sixteen commands are registered:" 改成 "Eighteen commands are registered:"，
  并把两条新命令写进枚举；冻结测试
  `commands_with_multi_word_arguments_are_registered_under_snake_case_names` 的 handler 尾巴字面量与
  命令循环同步（新增两条：`export_diagnostics`、`diagnostics_report`）。
- 宿主**不得**出现字面量 `world.sqlite`（`database-ownership` 规则）；诊断命令不碰存档文件名。

## 7. Studio 面板（冻结）

位置：`apps/studio/src/diagnostics/`：`client.ts`（传输 + 严格解析）、`errors.ts`（失败文案映射）、
`DiagnosticsPanel.tsx`（视图）。挂在 `WorldPage` 面板列表**末尾**（`AiPanel` 之后）；
`WorldPageProps` 新增可选 `diagnosticsClient?`，`DEFAULT_DIAGNOSTICS_CLIENT` 在模块作用域创建一次
（与既有五个 client 同一惯例：每次渲染新 client 会让读效应无限重跑）；
`App.tsx` 同样新增可选 `diagnosticsClient?` 并透传，否则 `App.test.tsx` 里「没有 IPC 调用」的断言
会因为默认 Tauri client 真的发 `diagnostics_report` 而失效。

面板结构：

1. `<section className="panel" data-testid="panel-diagnostics">`、`<h2>诊断</h2>`。
2. 说明段落 `data-testid="diagnostics-scope-note"`：**数据是本地采样的，不含用户正文**；
   说明包只在本地落盘、不上报。
3. 状态：`loading` / `empty` / `error` 复用 `PanelStatus`（testid `diagnostics-loading` /
   `diagnostics-empty` / `diagnostics-error`）；只有 `ready` 渲染表格。头部另有
   `data-testid="diagnostics-reload"`（「重新读取」）。
4. `ready` 时：
   - **计数器表格** `data-testid="diagnostics-metrics"`：8 行 `name/value`，
     行 `data-testid="diagnostics-metric-<name>"`；全 0 时**仍显示表格**并追加
     `data-testid="diagnostics-metrics-zero"` 的提示「计数器全为 0：本进程还没有走真实调用路径。」
   - **算子表格** `data-testid="diagnostics-operations"`：6 行，行 `diagnostics-operation-<name>`；
     全 0 时追加 `data-testid="diagnostics-operations-zero"`。
   - **错误环** `data-testid="diagnostics-errors"`：**最新在前**（UI 反向），只渲染最近
     `VISIBLE_ERRORS = 5` 条；行 `diagnostics-error-<i>`，内含
     `-code` / `-source` / `-message` / `-correlation` 四个子节点；
     超过 5 条时 `data-testid="diagnostics-errors-truncated"` 说明「共保留 N 条」；
     空环显示 `data-testid="diagnostics-errors-empty"`（「最近没有记录到错误」）。
   - **采样** `data-testid="diagnostics-sample"` 表格：`rss` / `handles` / `threads` / `cpu` 四行
     （行 testid `diagnostics-sample-rss|handles|threads|cpu`）；`null` 显示「不可用」而不是 0，
     并存 `data-value="unavailable"`；`unavailable_reason` 存在时
     `data-testid="diagnostics-sample-reason"` 给出平台与原因；采样平台与应用平台不一致时
     `data-testid="diagnostics-sample-platform"` 明确提示。
   - **开关**：`data-testid="diagnostics-enabled"` 显示「已开启 / 已关闭」；关闭时不阻止读，
     因为「关掉之后数据停在什么值」本身就是诊断信息。
5. **导出按钮** `data-testid="diagnostics-export"`，文案「导出诊断包」，三态
   （外层 `data-testid="diagnostics-export-block"`）：
   - 进行中：`data-testid="diagnostics-export-pending"`，按钮 disabled，文案「正在导出…」；
   - 成功：`data-testid="diagnostics-export-success"`，显示包路径
     （`data-testid="diagnostics-export-path"`）、字节数（`diagnostics-export-bytes`）
     与 `content_hash` 前若干位（`diagnostics-export-hash`）；
   - 失败：`data-testid="diagnostics-export-error"`，显示稳定码
     （`diagnostics-export-error-code`）与 correlation id（`diagnostics-export-error-correlation`）；
     新一次导出开始即清空上一次的成功/失败态。
   - 报告尚未读到（`loading`/`empty`/`error`）或导出进行中时按钮 disabled。
6. 脚注 `<p className="panel__footer" data-testid="diagnostics-footer">`：数据来源 = 本机进程采样 +
   app-api 进程内计数器，采样时刻为读取时刻，**不含用户正文**、不含绝对路径（已脱敏）、**不会联网上报**。
7. **空态**：报告里 8+6 个计数全 0 **且**错误环为空 ⇒ `data-testid="diagnostics-empty"`
   （「还没有任何诊断数据」），表格隐藏。有环但计数全 0 属于「有数据」，不算空态。
   **不造假数据**：任何数字都必须来自 IPC 返回值。
8. 前端类型手写（`client.ts` 内 `interface` + `readXxx` 严格解析，非法即 `DiagnosticsDecodeError`），
   不 import `packages/contracts`（那里没有这些类型，且不在作用域）。

wire 形状（前端解析的固有限制）：计数一律十进制字符串、`content_hash` 必须 64 位小写 hex、
`file_count` 必须落在 u32 内、`redaction.applied` 必须是安全整数、`errors` 旧→新、`sample` 字段可空。

## 8. 验收测试锚点（冻结）

| 测试 | 位置 | 钉住什么 |
| --- | --- | --- |
| `a_projection_query_moves_both_projection_counters` | `tests/diagnostics_production.rs` | 真实查询后 `projection.query` 与 `projection.pages` 都涨 |
| `a_refused_projection_query_counts_an_attempt_but_no_page` | 同上 | 失败的查询只涨尝试、不涨页数，且环里留下稳定码与 correlation id |
| `a_narrative_query_moves_the_narrative_counter` | 同上 | `narrative.query > 0` |
| `a_world_open_moves_the_world_open_counter` | 同上 | `world.open > 0` |
| `a_list_worlds_call_moves_the_list_counter` | 同上 | `world.list > 0` |
| `export_and_import_move_their_counters` | 同上 | `world.export > 0`、`world.import > 0` |
| `every_lifecycle_counter_is_non_zero_after_one_real_session` | 同上 | **一次真实会话后 6 个算子全部 > 0**（反「结构性假测试」的主断言） |
| `a_disabled_switch_freezes_the_counters` | 同上 | 关闭后计数器不涨，重开后继续涨 |
| `the_default_switch_is_on_when_nothing_turned_it_off` | 同上 | 默认开 |
| `a_package_holds_one_payload_and_a_self_describing_manifest` | `tests/diagnostics_export.rs` | 包布局、`file_count=2` 对 `files.len()=1`、字节数对账 |
| `the_package_carries_no_user_profile_no_absolute_path_and_no_key` | 同上 | 污染源注入后逐字节扫描禁止串 + 占位符存在 + `redactions > 0` |
| `a_second_export_to_the_same_path_is_refused` | 同上 | `destination-exists` |
| `a_destination_whose_parent_does_not_exist_is_refused` | 同上 | `not-a-directory` |
| `a_directory_junction_at_the_destination_is_refused_as_a_symlink` | 同上 | `symlink`（不可创建时跳过并打印原因） |
| `a_disabled_switch_refuses_the_export_and_writes_nothing` | 同上 | `diagnostics-disabled` 且磁盘上什么都不留 |
| `a_report_built_while_disabled_says_so` | 同上 | 报告里 `enabled = false` |
| `the_reason_code_closed_set_is_the_frozen_seven` | 同上 | 7 个原因码 |
| `a_tampered_payload_is_caught_when_the_package_is_read_back` | 同上 | 读回时的摘要/长度校验 |
| `content_hash_is_a_pure_function_of_its_inputs` | `src/diagnostics/package.rs` 单测 | 纯函数 |
| `file_order_does_not_change_the_content_hash` | 同上 | 排序无关 |
| `a_manifest_never_carries_a_timestamp_or_a_tick` | 同上 | 无时间/无 tick/字段白名单 |
| `the_diagnostics_commands_stay_thin_adapters_over_the_app_api` | `apps/studio/src-tauri/src/lib.rs` | 两条命令的薄适配器形状 |
| `export_diagnostics_writes_a_package_into_the_data_directory` | 同上 | 真落盘 + 一条成功日志 |
| `export_diagnostics_reports_the_disabled_switch_unchanged` | 同上 | 宿主侧拒绝码透传 |
| `diagnostics_report_reads_the_panel_snapshot` | 同上 | 8+6 条、平台、schema |
| `DiagnosticsPanel.test.tsx`（15 条） | `src/diagnostics/DiagnosticsPanel.test.tsx` | 两张表、零值提示、环反向与截断、四项采样与「不可用」、脚注文案、空态、读失败卡片、导出三态、重读 |

## 9. 门禁

`cargo test -p app-api --all-targets`、`cd apps\studio\src-tauri; cargo test --all-targets`、
`cd apps\studio; npx vitest run; npm run typecheck`、
`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo fmt --all -- --check`、
`cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`。
七条全绿为完成判据；原始输出贴进 `verification.md`。第 5 条（fmt）在本机因**本 job 作用域之外**的
文件而红，见 `verification.md` 第 4、7 节。
