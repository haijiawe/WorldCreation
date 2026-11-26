# JOB-0022-mcp-client 交付判定（verification）

| 项 | 值 |
| --- | --- |
| 判定 | **CAP-103 部分交付**（不得标为已交付） |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 身份与判定

- job_id：JOB-0022；owner：u-mcp；日期：2026-11-17；仓库：`D:\WorldCreation`
- 对应 capability：**CAP-103 MCP client/launcher**
- CAP-103 判什么（`docs/06-feature-matrix.md:222` 的登记不变量原文）：**「进程隔离、超时、崩溃、权限」**。即：一个 MCP server 被启动时必须被隔离（cwd 不继承、环境白名单、进程树可回收），三种超时必须生效且不留僵尸，任何崩溃必须让连接死掉并拒绝后续调用，任何越权（进程/目录/host）必须被能力判定拒绝且留审计。
- 本批交付的**传输范围**：stdio + 最小 JSON-RPC 子集（`initialize` 握手与版本协商、`tools/list`、`tools/call`、`notifications/*` 忽略）。HTTP/SSE 不在范围内。
- 判定方式：门禁（§3）+ 真实行为证据（§4）+ 变异（§5）。判定结论见 §8，保守：**不标 CAP-103 已交付**。

## 2. 交付物

| # | 路径 | 说明 |
|---|---|---|
| D1 | `crates/mcp-client/Cargo.toml` | 零新外部 crate；`serde_json`/`thiserror`（workspace）+ `process-guard`（path）；`[[bin]] fake-mcp-server` |
| D2 | `crates/mcp-client/src/wire.rs` | 16 个封闭 `WireCode` + `ends_connection` + 稳定性测试 |
| D3 | `crates/mcp-client/src/spec.rs` | `ServerSpec` + 16 个封闭 `SpecError`（可执行/参数/环境白名单/目录/host/三种超时/帧上限） |
| D4 | `crates/mcp-client/src/jsonrpc.rs` | `parse_message`、三个编码器、`ResponseRouter`（`id -> waiter`）、乱序匹配单测 |
| D5 | `crates/mcp-client/src/launcher.rs` | `StdioLauncher`：`env_clear()` + 逐个 `env`、显式 `current_dir`、`stderr(null)`、spawn 后立即 `ProcessGuard::attach` |
| D6 | `crates/mcp-client/src/client.rs` | `McpClient`：握手/协商、`tools/list`、`tools/call`、通知忽略、三种超时 kill+reap、崩溃置 `Dead`、帧上限、`Drop` 杀树 |
| D7 | `crates/mcp-client/src/error.rs` | `McpError`、`Notice` |
| D8 | `crates/mcp-client/src/bin/fake_mcp_server.rs` | 确定性 fixture，15 个模式，仅 `serde_json` |
| D9 | `crates/mcp-client/tests/{support/mod.rs,handshake.rs,timeout.rs,crash.rs,permission.rs}` | 27 个集成测试 + 1 个 `#[ignore]` 真实 server 测试 |
| D10 | `crates/agent-runtime/src/mcp.rs` | `McpServerRegistry`/`McpRegistration`/`McpCallPermit`/`McpCallError`：注册即判定、审计、无半注册、调用闸门 |
| D11 | `crates/agent-runtime/tests/mcp_gate.rs` | 7 个 io-free 闸门测试（记录型 dispatcher，不 spawn） |
| D12 | `docs/dependency-rules.json` | 新增 `mcp-client` 模块条目（含 rationale）；`agent-runtime.allowed_dependencies` += `mcp-client` |
| D13 | `Cargo.toml` | workspace members += `crates/mcp-client` |

## 3. 门禁表（原始结论行）

所有命令在 `D:\WorldCreation` 下执行，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-mcp`。

### G1 `cargo test -p mcp-client --all-targets` —— 通过

```text
test result: ok. 50 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s   (lib)
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s    (bin fake-mcp-server)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s    (tests/crash.rs)
test result: ok. 9 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.07s    (tests/handshake.rs)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s    (tests/permission.rs)
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.53s    (tests/timeout.rs)
```

合计：**77 passed, 0 failed, 1 ignored**（ignored 的那条是「真实第三方 server」，需环境变量，见 §7）。

### G2 `cargo test -p agent-runtime --all-targets` —— 通过（基线 269，不得下降）

```text
115, 17, 13, 5, 6, 7, 10, 14, 12, 21, 27, 8, 10, 7, 8, 10   （16 个 target 的 passed 行）
```

合计：**290 passed, 0 failed**。基线 269 → 290（+21 = `src/mcp.rs` 的 14 个单测 + `tests/mcp_gate.rs` 的 7 个）。无下降。

### G3 `cargo clippy -p mcp-client -p agent-runtime --all-targets --all-features -- -D warnings` —— 0 诊断

```text
    Checking mcp-client v0.1.0 (D:\WorldCreation\crates\mcp-client)
    Checking agent-runtime v0.1.0 (D:\WorldCreation\crates\agent-runtime)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.50s
```

### G4 `cargo fmt -p mcp-client -p agent-runtime -- --check` —— 0

```text
fmt exit: 0
```

### G5 `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` —— 0 violations

```text
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=416 violations=0
note: io-free scan agent-runtime: 37 .rs file(s) under [crates/agent-runtime/**], 0 io hit(s)
```

`modules=26`（原 25 + 新增 `mcp-client` 条目），`io-free scan agent-runtime` 仍是 **0 hit**：`src/mcp.rs` 与 `tests/mcp_gate.rs` 不引入任何 IO。

## 4. 行为覆盖

证据来源：用两个**临时**探针（`mcp-client/examples/wire_probe.rs`、`agent-runtime/examples/mcp_refusal_probe.rs`）驱动真实客户端与真实 fixture，并在 fixture 里临时加了 `FAKE_MCP_LOG` tee 以记录双向原始字节；取证后两个探针与 tee 全部删除/还原，之后重跑 §3 全部门禁（上表数字即还原后的最终值）。

### 4.1 真实握手与调用的双向报文原文（客户端 → 服务端 / 服务端 → 客户端）

```text
in  {"id":1,"jsonrpc":"2.0","method":"initialize","params":{"capabilities":{},"clientInfo":{"name":"worldcreation-mcp-client","version":"0.1.0"},"protocolVersion":"2025-06-18"}}
out {"id":1,"jsonrpc":"2.0","result":{"capabilities":{"tools":{}},"protocolVersion":"2025-06-18","serverInfo":{"name":"fake-mcp-server","version":"0.1.0"}}}
in  {"jsonrpc":"2.0","method":"notifications/initialized","params":{}}
in  {"id":2,"jsonrpc":"2.0","method":"tools/list","params":{}}
out {"id":2,"jsonrpc":"2.0","result":{"tools":[{"description":"returns the text it is given","inputSchema":{"properties":{"text":{"type":"string"}},"required":["text"],"type":"object"},"name":"echo"},{"description":"reports the child's environment names and cwd","inputSchema":{"properties":{},"type":"object"},"name":"whoami"},{"description":"always refuses","inputSchema":{"properties":{},"type":"object"},"name":"fail"},{"description":"answers with the method-not-found code","inputSchema":{"properties":{},"type":"object"},"name":"missing"}]}}
in  {"id":3,"jsonrpc":"2.0","method":"tools/call","params":{"arguments":{"text":"the wire, verbatim"},"name":"echo"}}
out {"id":3,"jsonrpc":"2.0","result":{"content":[{"text":"the wire, verbatim","type":"text"}],"isError":false}}
```

探针同一次运行的结论行：

```text
state after start: ready
pid: 34384
tools: ["echo", "whoami", "fail", "missing"]
echo result: {"content":[{"text":"the wire, verbatim","type":"text"}],"isError":false}
shutdown: None
state after shutdown: dead
```

### 4.2 超时（实测毫秒）

调用超时预算 `250 ms`，对 `mute`（握手后永不作答 `tools/*`）的 server 实测：

```text
timeout: code=Some(CallTimeout) elapsed_ms=262 detail=Some("no reply within 250 ms") state=dead death=Some(CallTimeout) still_running=false
```

- 实测 262 ms ≥ 预算 250 ms（测试本身断言 `elapsed + 5ms >= 预算` 且 `elapsed < 10s`）。
- `state=dead`，`death=CallTimeout`，`still_running=false` —— 进程被杀且已回收，无僵尸。
- 后续调用返回 `already_dead`（`crash::a_server_that_dies_mid_session_leaves_a_dead_client_that_refuses_calls` 与 `timeout` 测试都断言）。
- 启动超时：`slow` fixture（自身 sleep 3s）+ `400 ms` 预算 → `StartTimeout`，且 `elapsed < 3s`（在 fixture 自己的 sleep 结束前就被杀掉）。
- 空闲超时：`300 ms` 无帧 → `IdleTimeout`，`wait_until` 观察到 `Dead` 且进程消失。

### 4.3 崩溃后的状态

`expire`（握手成功后，收到 `tools/list` 就 `exit 11`）：

```text
crash: code=Some(ProcessExited) detail=Some("the server closed its stdout") state=dead same_err=Some(AlreadyDead) still_running=false
```

其余崩溃面的实测码（`tests/crash.rs`，每条都断言 `state == Dead`）：`BrokenFrame`（半行帧，detail 含 "mid-frame"）、`MalformedJson`（detail 引用 `this is not JSON at all`）、`FrameTooLarge`（见下）、`ProcessExited`（握手前 `exit 9`/`exit 7`）。帧上限实测：

```text
frame cap: code=Some(FrameTooLarge) detail=Some("a frame is longer than the 256 byte cap") state=dead
```

### 4.4 越权拒绝原文

`deny_all` 注册一个要「进程 + 目录」的 server：

```text
deny_all refusal: manifest_permission_not_granted: filesystem:scratch code=filesystem_not_granted
deny_all audit: denied=2 events=2
audit line: {"sequence":1,"tick":3,"session":"run_1","tool":"mcp:demo","capability":"filesystem:scratch","verdict":"denied","code":"filesystem_not_granted"}
audit line: {"sequence":2,"tick":3,"session":"run_1","tool":"mcp:demo","capability":"process","verdict":"denied","code":"process_not_granted"}
registered after refusal: 0
```

- 用的是**既有**错误码 `ManifestErrorCode::PermissionNotGranted`（`manifest_permission_not_granted`），没有新造错误词汇。
- 两条能力**都**进了审计（不止被报的那条）；`registered after refusal: 0` = 无半注册。
- 授予后再收窄 grant，调用闸门拒绝且不触达 dispatcher：

```text
narrowed refusal: refused: manifest_permission_not_granted: process code=process_not_granted
narrowed: reached_dispatcher=false still_registered=true denied_events=1
last audit line: {"sequence":6,"tick":10,"session":"run_1","tool":"mcp:demo/echo","capability":"process","verdict":"denied","code":"process_not_granted"}
```

放行路径的审计（同一探针）：

```text
call ok: dispatched=["echo"] result={"content":[]} audit_last={"sequence":4,"tick":9,"session":"run_1","tool":"mcp:demo/echo","capability":"process","verdict":"granted","code":"granted"}
```

### 4.5 进程隔离（环境、cwd、job object）

```text
child env names: ["FAKE_MCP_LOG","PATH","SystemRoot"]
child cwd: "D:\\WorldCreation\\.tmp\\target-mcp\\debug"
```

- 子进程环境**恰好**是白名单三个名字（该规格的 whitelist 就是这三个），证明 `env_clear()` + 逐个 `env` 生效，不是继承。
- `tests/permission.rs::the_child_receives_only_the_variables_the_spec_names` 另用一个父进程里存在、白名单里没有的变量做阴性对照，断言它**没有**出现在子进程里。
- cwd 是 spec 指定的目录，且断言 ≠ 调用者的 `current_dir()`。
- 进程树守卫：`tests/permission.rs::the_server_is_attached_to_its_process_guard` 在 Windows 上断言 `client.tree_guard_armed()`；`dropping_a_live_client_kills_its_server` 与三条超时用例断言 pid 不再存在（`tasklist` 轮询，带上界）。

## 5. 变异表

每条都**真实跑红**、记录原始失败文本、回滚后**复绿**。回滚用备份文件覆盖并 `Touch`（见 §6-9 的坑）。

| # | 变异（改了什么） | 原始失败文本（节选） | 复绿证据 |
|---|---|---|---|
| M1 | 超时路径只报码、置 `Dead`，**不再 kill** 子进程（`client.rs::await_reply` 的 deadline 分支改掉 `self.fail(...)`） | `panicked at crates\mcp-client\tests\timeout.rs:40:24: a recorded death`（`test result: FAILED. 3 passed; 1 failed; …`） | 还原后 `test result: ok. 4 passed; 0 failed; 0 ignored` |
| M2 | 注册的拒绝判定被过滤掉，越权 server 照旧注册（`agent-runtime/src/mcp.rs::register` 的 `refusal` 过滤成永不命中） | `panicked at crates\agent-runtime\tests\mcp_gate.rs:82:10: nothing is granted: ()`（`test result: FAILED. 6 passed; 1 failed; …`） | 还原后 `test result: ok. 7 passed; 0 failed; 0 ignored` |
| M3 | 启动器删掉 `env_clear()`，子进程继承全部环境 | `panicked at crates\mcp-client\tests\permission.rs:62:5: the child inherited more than the whitelist allows: ["ALLUSERSPROFILE", "APPDATA", "BILLION_CONTEXT_NATIVE", "CARGO", … "windir"]`（约 110 个变量，`test result: FAILED. 6 passed; 1 failed; …`） | 还原后 `test result: ok. 7 passed; 0 failed; 0 ignored` |
| M4 | 崩溃后不把 client 置于 `Dead`（`fail()` 与 `refresh()` 两条置 `Dead` 的路径都去掉） | `panicked at crates\mcp-client\tests\crash.rs:22:5: assertion left == right failed left: Ready right: Dead`；`panicked at crates\mcp-client\tests\crash.rs:98:5: … left: Ready right: Dead`（`test result: FAILED. 5 passed; 2 failed; …`） | 还原后 `test result: ok. 7 passed; 0 failed; 0 ignored` |

M4 的一个中间发现值得记录：只改 `fail()` 的置 `Dead` 时全部 crash 测试仍绿——因为致命 notice 还经 `refresh()` 的另一条路径置 `Dead`。两条路径都改掉才红，说明「崩溃即死」确实有两条独立的实现（`fail()` 与 `refresh()` 的 fatal-notice 分支），不是单点。

## 6. 偏差

1. **M1 的变异点与建议不同**：建议是「把 `Duration` 换成极大值」。实测那样会把「红测试」变成「无上界挂起」（`mute` server 永不答复，`call_tool` 会阻塞到进程结束），违反本批的 no-flaky 约束。改为变异超时分支的**后果**（不再杀进程），仍然是同一条「超时不留僵尸」不变量，且红得确定。
2. **`json_rpc_error` 从致命改为消息级**：初版把 server 的 JSON-RPC error 当致命（`fail()` → `Dead`），集成测试暴露「一个只会说 no 的 tool 会把连接弄死」。现在 `ends_connection` 为 `!matches!(self, JsonRpcError | UnknownMethod | UnknownResponseId)`，三个码是消息级；对应测试改名 `only_the_three_message_level_codes_*`。
3. **`ReadError::TooLarge` 携带的是上限而不是字节数**：原先携带「缓冲区里已看到的字节数」，其值取决于管道分块（同一输入可报 9 也可报 11），不可断言。改为携带被超越的 cap，报告与分块无关。
4. **`ServerSpec::new` 的 `allowed_directories` 默认只有 `working_directory`**，可执行文件必须落在某个已声明目录内；exe 在别处时必须显式 `with_allowed_directories`。这是有意的显式性取舍（默认不授权任何目录），代价是调用方多写一行。
5. **子进程 stderr 被丢弃**（`Stdio::null()`）：server 的怨言不会进任何日志；换来的是「无人读 stderr 也不会因管道写满卡死」。若将来要采集，必须配一个有界读线程。
6. **`agent-runtime` 的冻结依赖清单被本批修改**：`crates/agent-runtime/tests/dependency_freeze.rs` 机检清单原本是 5 个依赖，现为 6 个（+`mcp-client`），并把 `mcp-client` 加入 `allowed_dependencies` 的断言集合。这是契约要求的「通过依赖边调用 mcp-client 的抽象」的直接后果；改动在 owned paths 内，且测试本身随之更新（不是删断言绕过）。
7. **注册用「探针 registry」判定**：为了让拒绝「不留声明」，`register` 在 `CapabilityRegistry` 的克隆上 `declare` 并 `adjudicate`，只在全部放行后才对权威 registry `declare` + 插入。代价是多一次 clone，收益是失败路径天然无副作用。
8. **`notifications/*` 只计数不处理**，server→client 请求一律回 `-32601`（并记一条 `unknown_method` notice）。`sampling`/`roots`/`elicitation` 因此是「能拒绝但不支持」。
9. **取证与回滚的两个坑（写入交接）**：①Windows `Copy-Item` 会保留源文件的 `LastWriteTime`，还原备份后 cargo 可能判定「未变更」而继续用变异后的二进制——回滚后必须 `Touch` 目标文件再跑测试，否则会看到假红；②`cargo run --example` 不会重建同包的 `[[bin]]`，取证时若 fixture 是旧二进制，tee 不会生效（表现为「日志文件不存在」），必须先 `cargo build -p mcp-client --bin fake-mcp-server`。
10. **空闲超时的时间基准是「最后一帧到达时刻」**（`Shared::last_activity`），不是独立定时器；因此它是「下一次与客户端交互时才判定」，不是后台轮询——`wait_until` 会驱动 `state()` 触发判定。这一点在 §4.2 的空闲用例里可见（测试轮询 `state()` 才看到 `Dead`）。

## 7. 未验证

- **真实第三方 MCP server**：本机没有，也没有联网下载（任务禁止）。只留了一条 `#[ignore]` 测试 `handshake::a_real_third_party_server_can_be_driven_when_the_environment_names_one`，需要 `WORLDCREATION_MCP_SERVER` + `WORLDCREATION_MCP_CWD`（+可选 `WORLDCREATION_MCP_ARGS`）才跑。因此「与真实 server 的协议细节兼容」**未验证**，只验证了与自建 fixture 的兼容。
- **HTTP/SSE 传输**：未实现。
- **资源订阅（`resources/*`）、`prompts/*`、`sampling`、`roots`、`elicitation`**：未实现，server→client 方向只会 `-32601`。
- **多 server 并发 / 并发调用**：`McpClient` 是单线程串行请求模型；乱序匹配只在「响应层面的 id 对账」被验证（`stale` 模式 + `ResponseRouter` 单测），不是真正的并发 in-flight。
- **进程隔离的内核级证明**：`process-guard` 的 job object 只由 `kill_on_close_is_armed()`、`terminate_tree()` 与「pid 消失」间接证明；没有做「父进程被强杀后子进程树消失」的实验（那是 JOB-0015 的范围，本批只复用它）。
- **`spawn` → `attach` 之间的窗口**：微秒级未受保护，与 JOB-0015 登记的风险同类。
- **长时间运行**：通知计数/丢弃、帧上限、审计环形缓冲（1024）在压力下的行为未做长跑。
- **非 Windows 平台**：只在 Windows 实跑；非 Windows 分支（`kill -0`、`process-guard` no-op）未执行。
- **UI 与 plan/runtime 接入**：没有任何生产调用方；`McpServerRegistry` 目前只有测试调用者。

## 8. 逐条 CAP 判定（保守）

| 不变量 | 判定 | 依据 |
|---|---|---|
| 进程隔离 | **部分达成** | cwd 显式、环境白名单、job object attach 有测试与实测证据（§4.5）；但内核级强杀场景未验证，`spawn→attach` 窗口未关闭，「不给恶意 server 做 sandbox」是明确的非目标 |
| 超时 | **达成（stdio 范围内）** | 三种超时各有测试与实测毫秒（§4.2），超时后 kill + reap + `Dead` + 后续拒绝调用 |
| 崩溃 | **达成（stdio 范围内）** | 退出/半行/非 JSON/超上限/未知 id/未知方法都有封闭码，崩溃后 `Dead` 且拒绝调用（§4.3），有两条独立置死路径（M4 证明） |
| 权限 | **达成（策略层）** | 越权注册与越权调用都返回既有 `permission_not_granted`、留审计、无半注册、不触达 dispatcher（§4.4） |

**CAP-103 总体：部分交付——只做了 stdio 传输与最小 JSON-RPC 子集。** 四条登记不变量在 stdio + 最小子集范围内有可复现证据；HTTP/SSE、资源订阅、sampling/roots、多 server 并发、进程监督、真实第三方 server 兼容性、UI 接入都未交付。因此 **CAP-103 不得标为已交付**。

## 9. 交接

- 复跑门禁（在 `D:\WorldCreation`，建议先设私有 target 目录避免污染）：

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-mcp'
cargo test -p mcp-client --all-targets
cargo test -p agent-runtime --all-targets
cargo clippy -p mcp-client -p agent-runtime --all-targets --all-features -- -D warnings
cargo fmt -p mcp-client -p agent-runtime -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

- 若要在接入方使用：`ServerSpec::new(exe, cwd)` 必须让 exe 落在某个 `allowed_directories` 内（默认只有 cwd）；`McpServerRegistry::new(CapabilityGrant)` 需要 `allow_process()`，server 声明目录时要 `allow_scope(FsScope::Scratch)`，声明 host 时要 `allow_host(..)`；调用必须走 `authorize_tools_call` → `McpCallPermit::dispatch`，不要绕过 permit。
- 新增 server 的流程：先 `spec.validate()`（16 个封闭 `SpecError`），再 `register`；拒绝原因看 `ManifestError::detail()`（形如 `process code=process_not_granted`），审计用 `registry.audit().events()` / `hash()`。
- 后续 job 的候选：HTTP/SSE 传输、`sampling`/`roots` 双向、多 server 并发调度、重启退避与健康探测、把 `McpServerRegistry` 接进 plan/runtime、真实第三方 server 兼容性测试（用 §7 的 `#[ignore]` 通道）。
- 私有产物 `D:\WorldCreation\.tmp\target-mcp` 已在本批收尾删除（删除前核对过 `LastWriteTime`）。

不得据本文件把 CAP-103 标为已交付（只做了 stdio 传输与最小 JSON-RPC 子集）。