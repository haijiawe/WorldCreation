# JOB-0022-mcp-client 契约

## 1. 身份与状态

- job_id：JOB-0022
- 状态：**已完成（受 §11 最后一行约束，不等于 CAP-103 已交付）**
- owner：u-mcp（2026-11-17 起独占本批 owned paths）
- 开始日期：2026-11-17
- 对应 capability：CAP-103（MCP client/launcher）。登记不变量（`docs/06-feature-matrix.md:222`）：**进程隔离、超时、崩溃、权限**
- 依赖 job / 外部决策：无新增 ADR；复用 JOB-0011 的能力模型（`Capability`/`CapabilityGrant`/`CapabilityRegistry`/`CapabilityAuditLog`、`ManifestError{Code}`）与 JOB-0015 的 `process-guard`（全仓唯一 `unsafe` 归属）
- 是否可与其他 job 并行：yes。本批只碰 `crates/mcp-client/**`（新建）、`crates/agent-runtime/**`（新增 `src/mcp.rs` + 注册接入 + 依赖清单/冻结测试）、workspace `Cargo.toml` 一行、`docs/dependency-rules.json` 两条记录、`jobs/JOB-0022-mcp-client/**`；与并行单元的文件集合不相交
- 并行时不会触碰的 owned paths：`crates/world-sim/**`、`crates/app-api/**`、`apps/**`、`crates/model-client/**`、`crates/process-guard/**`、`crates/fate-engine/**`、`docs/**`（除 `dependency-rules.json`）、`tools/**`、`tests/**`、`justfile`

## 2. 目标

从零建立一个 **MCP（Model Context Protocol）stdio 客户端与进程启动器**，并把它接进 `agent-runtime` 已有的能力策略：一个 MCP server 想执行进程、想联网、想读写目录，都必须经过与插件同一套 `Capability` 判定；越权即拒绝、拒绝留审计、拒绝后不留半注册。MCP 的进程与管道 IO 全部关在新 crate `mcp-client` 里，`agent-runtime` 只持有策略与登记，因此它仍然 `io_free: true`。

### 对应 capability

- **CAP-103**：MCP client/launcher。本批交付其中 **stdio 传输 + 最小 JSON-RPC 子集 + 启动器策略**，并证明四条不变量：进程隔离（job object）、超时（启动/调用/空闲）、崩溃（帧断/非 JSON/非零退出/未知方法 → `Dead` 且不再接受调用）、权限（能力判定 + 审计 + 无半注册）。
- 不涉及其他 capability；CAP-110/CAP-111 的 sidecar 与模型下载路径完全未触碰。

### 非目标

- 不做 HTTP/SSE 传输、不做资源订阅（`resources/*`）、不做 `sampling` / `roots` / `elicitation` 的**服务端**方向（收到即按 `-32601` 拒绝并记一条 notice）。
- 不做进程监督（自动重启、健康探测、退避重连）、不做多 server 并发调度、不做 UI 接入。
- 不做 sandbox：一个恶意 server 仍能打开它账号能打开的任何路径。本批只保证「启动时只给它白名单环境变量、显式 cwd、声明的目录与 host」，不保证内核级隔离。
- 不给 MCP server 增加任何调用方（`McpServerRegistry::call_tool` 目前只有测试调用者）；接入 plan/runtime 属于后续 job。
- 不做非 Windows 的真实 job object（`process-guard` 在非 Windows 是诚实 no-op，沿用 JOB-0015 的结论）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/mcp-client/**            # 新 crate：Cargo.toml、src/**、tests/**、fixture bin
crates/agent-runtime/src/mcp.rs # 新增：策略与登记
crates/agent-runtime/src/lib.rs # 仅 mod 声明 + re-export
crates/agent-runtime/Cargo.toml # 仅 mcp-client 依赖一行 + 冻结清单注释
crates/agent-runtime/tests/dependency_freeze.rs # 仅把 mcp-client 列入冻结清单与允许集
crates/agent-runtime/tests/mcp_gate.rs          # 新增：策略闸门集成测试
Cargo.toml                      # 仅 [workspace] members 一行
docs/dependency-rules.json      # 仅 mcp-client 条目 + agent-runtime.allowed_dependencies
jobs/JOB-0022-mcp-client/**     # 本契约与交付判定
```

### 明确不触碰（触碰即为越界，只能写成阻塞项）

`crates/world-sim/**`、`crates/app-api/**`、`apps/**`、`crates/model-client/**`、`crates/process-guard/**`、`crates/fate-engine/**`、`docs/**`（除 `docs/dependency-rules.json`）、`tools/**`、`tests/**`、`justfile`。

## 4. 交付物

| # | 路径 | 说明 |
|---|---|---|
| D1 | `crates/mcp-client/Cargo.toml` | 零新外部 crate：`serde_json`、`thiserror`（workspace 依赖）+ `process-guard`（path）；`[[bin]] fake-mcp-server`（`doc = false`）作为测试 fixture |
| D2 | `crates/mcp-client/src/wire.rs` | 16 个封闭 wire 码 + `as_str` + `ends_connection` + `the_wire_codes_are_stable` |
| D3 | `crates/mcp-client/src/spec.rs` | `ServerSpec`（可执行、参数、环境白名单、允许目录、允许 host、三种超时、报文上限）+ 16 个封闭 `SpecError` |
| D4 | `crates/mcp-client/src/jsonrpc.rs` | 最小 JSON-RPC：`parse_message`、`encode_request`/`encode_notification`/`encode_error_response`、`ResponseRouter`（`id -> waiter`） |
| D5 | `crates/mcp-client/src/launcher.rs` | `StdioLauncher`：`env_clear()` 后逐个 `env`、显式 `current_dir`、stdin/stdout 管道、stderr 丢弃、spawn 后立即 `ProcessGuard::attach` |
| D6 | `crates/mcp-client/src/client.rs` | `McpClient`：`initialize` 握手与版本协商、`tools/list`、`tools/call`、通知忽略、乱序响应匹配、三种超时 kill+reap、崩溃置 `Dead`、帧上限、`Drop` 杀树 |
| D7 | `crates/mcp-client/src/error.rs` | `McpError{InvalidSpec, Wire{code,detail}}` + `Notice` |
| D8 | `crates/mcp-client/src/bin/fake_mcp_server.rs` | 确定性 fixture（15 个模式），只用 `serde_json` |
| D9 | `crates/mcp-client/tests/{support/mod.rs,handshake.rs,timeout.rs,crash.rs,permission.rs}` | 27 个集成测试（9+4+7+7），另 1 个 `#[ignore]` 真实 server 测试 |
| D10 | `crates/agent-runtime/src/mcp.rs` | `McpServerRegistry`、`McpRegistration`、`McpCallPermit`、`McpCallError`：注册即校验、能力判定、审计、无半注册 |
| D11 | `crates/agent-runtime/tests/mcp_gate.rs` | 7 个 io-free 的闸门集成测试（记录型 dispatcher） |
| D12 | `docs/dependency-rules.json` | 新增 `mcp-client` 模块条目；`agent-runtime.allowed_dependencies` 增加 `mcp-client` |
| D13 | `Cargo.toml` | workspace members 增加 `crates/mcp-client` |

## 5. 契约不变量

- **IV-1 进程隔离**：子进程的 cwd 恒为 `spec.working_directory()`（不继承调用者 cwd）；`ProcessGuard` 在 `spawn` **之前**创建，`spawn` 之后立即 `attach`；attach 失败即杀子进程并返回 `spawn_failed`（不留可能脱离的进程）。`McpClient::drop` 与任何 `fail()` 都 `terminate_tree`。
- **IV-2 环境白名单**：只经 `env_clear()` + 白名单逐个 `env` 传递；子进程看不到任何未具名变量。
- **IV-3 超时**：启动超时（握手）、单次调用超时、空闲超时三者独立；超时必须以 `start_timeout`/`call_timeout`/`idle_timeout` 结束连接、杀掉进程并回收（无僵尸），且进入 `Dead`。
- **IV-4 崩溃**：子进程退出、半行帧、非 JSON、非 UTF-8、超上限帧、未知响应 `id`、未知方法，各有封闭码；致命码之后 `state()` 必须是 `Dead` 且后续调用返回 `already_dead`（不是 panic）。`json_rpc_error`/`unknown_method`/`unknown_response_id` 是**消息级**失败，不断连接。
- **IV-5 权限**：`McpServerRegistry::register` 必须把 server 声明的能力（`Process`，以及 `Network{hosts}`/`Filesystem{scope}`）送进 `CapabilityRegistry::adjudicate`；任一被拒即整体拒绝，返回**既有** `ManifestErrorCode::PermissionNotGranted`，且不留注册、不留声明；每次判定（含被拒）都 append `CapabilityAuditLog`。
- **IV-6 调用闸门**：`authorize_tools_call` 在**当前** grant 上重新判定并逐条审计；`McpCallPermit` 是唯一能把调用送到 `McpDispatch` 的凭据（`dispatch` 消费 `self`）。
- **IV-7 封闭码**：`WireCode`（16）、`SpecError`（16）都有 `ALL` 与稳定性测试；不新增错误词汇，越权复用 `manifest_*`。
- **IV-8 IO 红线**：`agent-runtime` 仍 `io_free: true`，`crates/agent-runtime/src/mcp.rs` 与 `tests/mcp_gate.rs` 无任何进程/管道/文件/网络调用（证据见 verification §3 的 `0 io hit(s)`）。
- **IV-9 依赖**：`mcp-client` 不依赖 `agent-runtime`（无环），只用 workspace 已有依赖 + `process-guard`；`mcp-client` 内无 `unsafe`（`#![forbid(unsafe_code)]`）。

## 6. 封闭码表

`WireCode`（16，`wire.rs`，`ends_connection` 标 † 为致命）：`spawn_failed`†、`start_timeout`†、`call_timeout`†、`idle_timeout`†、`process_exited`†、`broken_frame`†、`frame_too_large`†、`malformed_json`†、`unexpected_payload`†、`handshake_refused`†、`protocol_version_mismatch`†、`json_rpc_error`、`unknown_method`、`unknown_response_id`、`already_dead`†、`io_error`†。

`SpecError`（16，`spec.rs`）：`empty_executable`、`path_not_absolute`、`path_too_long`、`path_contains_nul`、`executable_outside_allowed_directories`、`working_directory_outside_allowed_directories`、`too_many_arguments`、`argument_too_long`、`argument_contains_nul`、`too_many_environment_names`、`invalid_environment_name`、`too_many_allowed_directories`、`too_many_allowed_hosts`、`invalid_host`、`timeout_out_of_range`、`frame_limit_out_of_range`。

权限拒绝**复用**既有 `ManifestErrorCode`：`permission_not_granted`（越权）、`duplicate_plugin_id`（重名 server）、`invalid_id`/`invalid_name`/`malformed`/`too_large`/`missing_field`（形状问题）。

## 7. 接口

```rust
// mcp-client
pub struct ServerSpec;                       // new(executable, working_directory) + with_* builders + validate()
pub struct StdioLauncher;                    // launch(&ServerSpec) -> LaunchedProcess
pub struct McpClient;                        // start(spec), state, pid, tree_guard_armed, list_tools,
                                             // list_tools_raw, call_tool, notices, death, shutdown
pub trait McpDispatch { fn dispatch_tool_call(&mut self, &McpToolCall) -> Result<ToolCallResult, McpError>; }
pub enum WireCode;  pub enum SpecError;  pub enum McpError;  pub struct Notice;

// agent-runtime
pub struct McpServerRegistry;                // new(grant), register(tick, session, id, spec), set_grant,
                                             // authorize_tools_call(tick, session, id, tool),
                                             // call_tool(tick, session, id, tool, arguments, &mut dyn McpDispatch)
pub struct McpCallPermit;                    // dispatch(self, &mut dyn McpDispatch, arguments)
pub enum McpCallError { Refused(ManifestError), Dispatch(McpError) }
```

## 8. 门禁

| # | 命令 | 通过条件 |
|---|---|---|
| G1 | `cargo test -p mcp-client --all-targets` | 全绿；本批实测 77 passed / 1 ignored |
| G2 | `cargo test -p agent-runtime --all-targets` | 基线 269 passed 不得下降；本批实测 290 passed |
| G3 | `cargo clippy -p mcp-client -p agent-runtime --all-targets --all-features -- -D warnings` | 0 诊断 |
| G4 | `cargo fmt -p mcp-client -p agent-runtime -- --check` | 退出码 0 |
| G5 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | `violations=0`，且 `io-free scan agent-runtime ... 0 io hit(s)` |

全部 cargo 调用使用私有 `CARGO_TARGET_DIR = D:\WorldCreation\.tmp\target-mcp`，收尾删除。

## 9. 变异计划（≥3，每条必须真跑红 + 回滚复绿）

| # | 变异 | 预期红的测试 |
|---|---|---|
| M1 | 超时路径不再 kill 进程（只报码、置 `Dead`） | `timeout::a_call_that_is_never_answered_times_out_and_takes_the_process_with_it` |
| M2 | `register` 不再因能力被拒而返回 `PermissionNotGranted` | `mcp_gate::a_server_that_wants_more_than_it_is_granted_is_refused_with_the_existing_code` |
| M3 | 启动器删掉 `env_clear()`（继承全部环境） | `permission::the_child_receives_only_the_variables_the_spec_names` |
| M4 | 崩溃后不把 client 置于 `Dead` | `crash::a_server_that_dies_mid_session_leaves_a_dead_client_that_refuses_calls`、`crash::a_frame_past_the_cap_is_refused_and_kills_the_server` |

## 10. 顺序纪律与风险

顺序：编译过 → 测试绿 → 变异 → 文档；每次落盘保持可编译。已知风险与处置：

- 启动到 attach 之间的窗口（`spawn` 后、`attach` 前，微秒级）与 JOB-0015 登记的同一风险同类，未在本批关闭（`std::process::Command` 不暴露挂起启动）；登记为未验证项。
- 子进程 stderr 被丢弃（`Stdio::null()`），因此 server 的抱怨不会出现在任何日志里；这是为了避免「无人读 stderr 导致管道写满卡死」的有意取舍。
- 帧读取线程是 detached 的：不 join，避免孙进程占住管道导致 join 永久阻塞；进程回收靠 `child.try_wait()`/`Child::wait()`。

## 11. 交付判定

本契约只覆盖 **stdio 传输与最小 JSON-RPC 子集**；HTTP/SSE、资源订阅、sampling/roots/elicitation、多 server 并发、进程监督与 UI 均未交付。判定见 `jobs/JOB-0022-mcp-client/verification.md`。

不得据本文件把 CAP-103 标为已交付（只做了 stdio 传输与最小 JSON-RPC 子集）。