# JOB-0005-model-sidecar 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed** |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

> 本文数字绑定本文件写入时的静默工作树。任何后续改动都必须重跑并贴新输出，不得沿用本文数字。
> 收口顺序固定为：静默树 → 跑门禁 → 贴数字 → 立刻提交（JOB-0003 §10.4 的教训）。

## 1. 结果

- 状态：**completed**
- 完成时间：2026-11-16
- 对应 contract：`jobs/JOB-0005-model-sidecar/contract.md`（§4.1–§4.9，含施工中追加的 §4.7.1、§4.8、§4.9 与 §4.5.1）
- 结论：模型端口、本地 sidecar 托管、Anthropic Messages 第二提供方、确定性提案整形、非阻塞 AI 泵、宿主两条命令与 AI 面板全部落地并有变异证明。**一个真 P0 被审计抓出并修掉**：`world-ai` 与 `world-sim` 曾各自算一个 `context_hash`，凑在一起会让每条提案被判 `STALE_PROPOSAL`（AI 永远影响不了世界，而两边单元测试各自全绿）。CAP-019（AI 增强命名）**未交付**，注册表也未给本批次登记独立的 CAP 行（见 §4）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/model-client/src/{types,port}.rs` | 新增 `EmptyCompletion`/`Unknown` 两个 `ModelError`/`FinishReason` 变体与文档化谓词 | 空补全必须响亮失败；网关每条回复都缺 `stop_reason` |
| `crates/model-client/src/{llama,mock,error}.rs` | OpenAI 兼容传输、可注入 mock、错误映射 | 契约 §4.1 |
| `crates/model-client/src/sidecar.rs`、`src/sidecar/handle.rs` | 发现/启动/健康探测/回收；端口预绑 + post-probe 复查 | 审计 P0-1/2/3/4 的处置 |
| `crates/model-client/src/anthropic.rs` | Anthropic Messages 传输（`thinking:disabled` 唯一落点） | 契约 §4.8 |
| `crates/world-domain/src/{proposal,error,lib}.rs` | `BeingActionPayload` 固定 18 字节布局；`PayloadDefect`（`Copy`） | 提案载荷要有唯一 wire 形状，且 `DomainError` 不得带析构器 |
| `crates/world-ai/src/{context,queue,proposal,fallback,status,hygiene}.rs` | 同步/确定/无 IO 的 AI 整形层；`subject_state_hash` 由调用方给 | 闭环的因果指纹只有一个家 |
| `crates/app-api/src/{ai.rs,ai/runtime.rs,ai/pump.rs,workspace.rs,lib.rs}` | `ai_status`/`set_ai_enabled`/`pump_ai`；专用线程 + `new_current_thread` runtime | 唯一允许持有异步运行时的地方 |
| `apps/studio/src-tauri/src/lib.rs` | `ai_status`/`set_ai_enabled` 两条命令（`rename_all="snake_case"`） | 契约 §4.6 |
| `apps/studio/src/ai/**` | AI 副面板（五态 + 降级横幅 + 乐观开关 + 最近 5 条拒绝） | 契约 §4.7 |
| `tools/dev/model-probe/**` | 模型延迟基准 CLI（P50/P95、空补全计数、P5 判定） | 契约 §4.9 |
| `sidecars/llama/{manifest.json,README.md}` | sidecar 清单与运维说明 | 可复现的本地模型启动 |
| `tests/model/{run-model-e2e.ps1,README.md}` | 真模型端到端（缺失时 exit 3，不是通过） | 审计 P1-9 |
| `packages/contracts/src/{generated/bindings.ts,contract.test.ts}`、`tools/dev/contracts-gen/src/main.rs` | `AiStatusDto` 进入生成物（导出类型 16 个） | 前端不再手写副本 |
| `docs/{02,03,04,05,10}`、`docs/dependency-rules.json` | 接缝冻结、IO 红线、P5 分档、命令表 | 见 §6 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p model-client --all-targets` | 0 | 92 passed / 3 ignored | Windows 11，`.tmp\target-main` |
| `cargo test -p world-ai --all-targets` | 0 | 98 passed（16+15+6+26+25+10） | 同上 |
| `cargo test -p model-probe --all-targets` | 0 | 75 passed（连跑 20 次全绿） | 同上 |
| `cargo test -p app-api --all-targets` | 0 | 51 + 2 + 12 + 19 + 21 = 105 passed | 同上 |
| `cargo test --manifest-path apps\studio\src-tauri\Cargo.toml` | 0 | 22 passed，连跑 5 次全绿 | 独立 workspace |
| `pnpm -C packages/contracts test` | 0 | 27 passed | Node/Vite |
| `pnpm -C apps/studio test` | 0 | 167 passed（Test Files 11） | 同上 |
| `just check-generated` | 0 | `check-generated: OK` | 生成物无漂移 |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `modules=24 modules_present=24 packages=21 dependency_edges=45 files_scanned=309 violations=0` | 含 8 个 `io_free` 模块 0 命中 |
| `just test-model-e2e`（设两个环境变量） | 0 | `MODEL E2E: PASS exe=llama-server.exe health_ms=3578 completion_ms=16643 tokens=19 mode=spawn port=57520 empty_completion=200+empty+0-rejected cleanup=port-released=True` | 真 llama-server 0.4.1-dev(b49650a) + Llama-3.2-1B-Instruct-Q8_0，`-ngl 0` |
| `just test-model-e2e`（不设环境变量） | 3 | `SKIPPED: WORLDCREATION_LLAMA_SERVER and WORLDCREATION_MODEL_GGUF must both be set` | 缺环境不等于通过 |
| `cargo test -p world-domain --lib` | 0 | 78 passed（+5 集成） | 含 `proposal` 13 个 |
| `cargo run -p kernel-vectors -- --check` | 0 | `(3418 bytes, 44 vectors)` | 两次幂等 |
| `just world-golden` | 0 | `(234 vectors, 33 archetype/seed worlds)` | `WorldOutput` 不含 schema 版本 |

### 3.1 变异证明（每条都记录原始失败文本，还原均由 SHA-256 相等证明）

| 单元 | 变异 | 原始失败输出 |
|---|---|---|
| m4-sidecar | 删端口预绑 | `spawn_refuses_a_port_that_somebody_else_already_serves` FAILED（mutant 采纳了 `port: 63849` 的他人端口） |
| m4-sidecar | 删 post-probe 复查 | `a_child_that_dies_while_the_probe_is_in_flight_is_not_ready` FAILED：`a 200 answered while the child was dying is not readiness` |
| m4-sidecar | 删 remaining 上限 | `waited_ms 563 ms`（复现审计的「配 400 ms 实际 570 ms」） |
| m4-sidecar | 关 loopback 校验 | `spawn_refuses_a_non_loopback_host` FAILED：`host: "0.0.0.0"` |
| m7-anthropic | 删 `thinking:disabled` | `thinking must be disabled on the wire` |
| m7-anthropic | 删空补全判定 | 4 红，含 `output_tokens == 0 must be EmptyCompletion`、`whitespace-only text must be EmptyCompletion` |
| m7-anthropic | `stop_reason` 缺失时 panic | `response_without_stop_reason_does_not_panic` |
| m3-app-api | `try_recv` → `recv` | `64 non-blocking pumps must finish even though the model never answers: Timeout`（整个 binary 挂住，必须 `-- --exact` 才拿到干净红） |
| m3-app-api | 删 fallback 分支 | `an unavailable model must still produce a decided proposal` |
| m3-app-api | `#[ts(type = "number \| null")]` → `"number"` | contracts 测试：`- "number \| null", + "number"` |
| m3-app-api | latency 走字符串序列化 | `last_latency_ms must be a JSON number, got "2138"`（**这个缺口原本没人守，是 m3b 指出后补的测试**） |
| 我（m2 现场） | 关 legal_intents 闸门 | `intent_outside_the_legal_set_is_rejected` FAILED at `crates\world-ai\tests\proposal.rs:35` |
| 我（m2 现场） | 关队列去重 | `duplicate_in_flight_is_dropped` + `duplicate_queued_but_not_yet_started_is_also_dropped` |
| 我（m2 现场） | fallback 恒定取第一个合法意图 | `fallback_varies_with_the_tick` + `fallback_varies_with_the_seed` |
| 我（m2 现场） | expiry 强制 +1 tick | 4 红：`expiry_can_be_overridden`、`late_reply_is_rejected_as_expired`、`envelope_fields_are_correct`、`reply_on_the_expiry_tick_is_still_accepted` |
| c4-ai-hash | 信封改用视图指纹 | `the envelope must carry the caller's fingerprint instead of ignoring it` |

## 4. 行为覆盖

| 接缝 | 结果 | 证据 |
|---|---|---|
| §4.1 模型端口（`ModelPort`/`CancelToken`/取消） | 覆盖 | `model-client` 92 passed；取消语义有假服务器实测（2000 ms 延迟下 120 ms fire → 128.7 ms 返回 `Err(Cancelled)`，假服务收到连接数 0） |
| §4.2 sidecar 托管（发现/启动/健康/回收） | 覆盖 | `sidecar` 15 passed；真机 `ready in 4.42s`；审计 P0-1/2/3 已修并有红测试，**P0-2 无红测试（只做代码论证）** |
| §4.3 提案载荷（18 字节 + 三缺陷） | 覆盖 | `world-domain` 78 passed；`WrongLength`/`UnsupportedSchema`/`UnknownIntent` 各有精确断言 |
| §4.4 world-sim 落地（过期/指纹/kind/payload/接受） | 覆盖 | `world-sim` `proposals` 10 passed；三条变异红（过期、指纹、通道） |
| §4.5 world-ai 整形（同步/确定/无 IO） | 覆盖 | 98 passed；`io_free=true` 机器强制 0 命中；无 `FinishReason` 命中 |
| §4.6 app-api（非阻塞泵 + Tauri 命令） | 覆盖 | `app-api` 105 passed；非阻塞有「永不 resolve 的端口」证明 |
| §4.7 AI 面板（五态 + 降级 + 回滚） | 覆盖 | `apps/studio` 167 passed |
| §4.7.1 `AiStatusDto` 11 字段 | 覆盖 | 生成物 16 个导出类型；contracts 27 passed 含逐字段锁定 |
| §4.8 Anthropic Messages | 覆盖（真实端点测试 `#[ignore]`） | 20 wire + 10 transport 全绿；`thinking` 全 `src/` 仅 1 处 |
| §4.9 model-probe | 覆盖 | 75 passed；P5 判定与「能否宣称」分离（样本不足时首句明确不作结论） |
| CAP-019（AI 增强命名/物种描述） | **未交付** | 命名全部走确定性音节生成器；注册表需重指派 |

**注册表缺口（必须记录）**：`docs/06` 的 95 行里**没有一行把"模型管道 + AI 闭环"登记为 JOB-0005 的能力**。CAP-019 是唯一带 `0005` 的行，而它指的不是本批次做的工作。本批次交付的是 CAP-024/075/076（登记在 0009）的**基础设施**。要么补一行 CAP，要么在 0009 的验收里明确这些接缝已就绪——不补就等于这批工作在任何能力账本上都不存在。

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors` 44 向量（3418 字节）；`world-golden` 234 向量；`world-ai` 无 hash 冻结（它是提案整形层，结果进输入段）。
- 回放：AI 参与只在「提案被接受」时落进输入段；`saving_loading_and_replaying_never_asks_the_model` 证明存/取/回放零模型调用。
- 存档 round-trip：本批次改动使 `Society.intents` 进入 postcard 布局 → `SchemaVersion` 1→2（后由 JOB-0007 升 3）；v1 存档被**拒绝**而不是误读。
- 故障注入：`tests/fault-injection` 三窗口仍全 PASS（不含模型侧；模型侧故障用 `MockModelPort` 的 error/pending 注入）。
- 未覆盖的边界：`AiThread::shutdown` 中途取消；模型端口在真实 IO driver 下可用性（见 §7）。

## 6. 偏差

1. **`Being` 结构体一个字未改**，意图落在 `world-sim::state::Society.intents`（契约 §4.2 的草图写 `Being.intent`）。理由：`Being` 有 22 处字面量构造点，加字段会污染无关测试；批准人：主理人。
2. **提案载荷用手写 18 字节布局，不是 postcard**。理由：自描述格式会把「序列化器版本」塞进「同一份提案」的定义，而该载荷要按哈希比较并从输入段回放；`world-domain` 刻意无序列化依赖。
3. **追加 §4.8/§4.9 两节**（Anthropic 传输、model-probe 工具）：原契约没有，因用户给了测试端点并发现「200 + 空文本」缺陷而追加。
4. **新增 `FinishReason::Unknown`**：网关每条回复都缺 `stop_reason`，把缺失映射成 `Error` 会让每个成功回复被当失败。同时冻结「上层不得用 `FinishReason` 判可用性」。
5. **`ModelError::Io` 改为可重试**：原「不可用 + 不可重试」会把调用方状态机钉死在 Failing。
6. **`AiPumpReport` 全 `u32` 且不导出 TS**：单 tick 内不可能超 u32；导出会多一个无人消费的契约面。
7. **`pump_ai` 保留一次 `recv_timeout(30s)`** 到 `studio-world-session` 线程：`WorldSession` 是 `!Send`，且 `AiPumpReport` 必须同 tick 可读；模型侧仍是纯 `try_recv`。
8. **`SYSTEM_PROPOSAL_INTAKE` 从 7 改成 1000**：7 曾与经济系统 `agriculture_system` 静默撞号（同一 RNG 派生命名空间）。新约定：注册系统 1..=999，非注册作者 ≥1000。
9. **`context_hash` 归 `world-sim`**：`world-ai` 只接收 `subject_state_hash`；`ContextBeingView::fingerprint()` 降级为诊断用。这是本批次最重要的一处接口纠正（见 §1）。
10. **`last_latency_ms` 过线为 JSON 数字**，四个计数器仍为十进制字符串：计数器会超 2^53，延迟不会。原契约「u64 一律字符串」自相矛盾（§4.7.1 与已交付 UI 都要求数字）。
11. **`mode` 在 wire 上是 `String`**，不是 `AiModeDto` 枚举：已交付 UI 的 `modes.ts` 按字符串解码，收窄为联合类型即可。
12. **`#[ts(type = "number | null")]`**：否则 ts-rs 把 `Option<u64>` 渲染成 `bigint | null`，前端解码器崩。Rust 类型与 serde 未变，wire 仍是数字（有测试钉住）。
13. **app-api 公开面比冻结的三个方法多**（`set_ai_model`/`set_ai_queue_settings`/`ai_model_id`）：宿主需要安装端口、测试需要设置钩子；均为追加，未改冻结名。
14. **`studio:` 日志前缀未逐字加**：既有命令一律输出 `{command} ok correlation_id=…`，一致性优先于字面要求。
15. **`SchemaVersion` 1→2 由本批次触发**：`Society.intents` 改变 postcard 布局。`INDEX_SCHEMA_VERSION`（SQLite 表结构）是另一个数字，未动。

## 7. 未验证与风险

- **没有真实模型往返进 AI 泵**：`app-api` 的 AI 测试全部走 `MockModelPort`/手写端口；契约 §8 的 2138 ms CPU 数字未在泵里复测。
- **IO driver 是推断**：`app-api` 只声明 `tokio` 的 `rt/sync/time`，靠 `reqwest` 的 feature unification 拿到 IO driver（读 `tokio-1.54.1/src/runtime/builder.rs:398` 确认 `enable_all` 未被 cfg 门控）。真实 HTTP 端口能否在该 runtime 内工作**未实测**。
- **无 Tauri IPC 端到端**：两条命令只作为适配器被测试，没有 `tauri::test` mock app，UI 侧未真跑 IPC。
- **`AiThread::shutdown` 中途取消无测试**。
- **P5a（本地 CPU 档 P95 ≤ 2 s）不达标**：真机 e2e 实测 1812–16643 ms（`-ngl 0`，机器负载），与 JOB-0005 开工前「45 in/16 out = 2138 ms」一致。P5b（云端档）实测 p50 754 / min 657 / max 911 ms，满足。**OPEN-05 应由基准决定硬件档，本批次只提供数字，不替它决定。**
- **Anthropic 真实端点测试是 `#[ignore]`**：需要 `WORLDCREATION_MODEL_API_KEY`；CI 从未真跑（无 remote）。
- **P0-4（Windows Job Object）未做**：父进程被强杀后 llama-server 会成孤儿。Job Object 需要 `CreateJobObjectW` 等 unsafe FFI，与 crate 级 `#![forbid(unsafe_code)]` 冲突；需要另建一个允许 unsafe 的小 crate 暴露安全 `attach(&Child)`。
- **`catalog.rs` 的「索引与快照不一致」分支**仍无测试（属 JOB-0004 遗留）。
- **跨平台确定性**：无 WSL 发行版、无 docker，仍无法取证。

## 8. 安全与性能

- 密钥：只从 `WORLDCREATION_MODEL_API_KEY`/`WORLDCREATION_LLAMA_*` 读；`Debug` 手写 `<redacted>`；URL 构造剥 userinfo 与 query；错误详情取 `error.message` 或截断 240 字符；**不进 fixture、日志、错误消息**（全树 grep 测试密钥 0 命中）。
- 路径/权限：`apps/studio/src-tauri/capabilities/default.json` 仍只有 `core:default`；sidecar 只允许 loopback host（`127.0.0.1`/`::1`/`localhost`）。
- 红线：`world-ai` 声明 `io_free: true`，`boundary-check` 机器强制 144 个 `.rs` 中 0 个 IO needle；tick 路径零时钟（`SystemTime|Instant|now()|elapsed()` 在相关文件零命中）。
- 性能：P5b 满足（云端 p50 754 ms）；P5a 不满足（见 §7）；`model-probe` 的判定与「能否宣称」分离，样本 < 100 时不作 P5 结论。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（JOB-0009 的 `decide_intent` 与 JOB-0011 的 Agent 工具可依赖 `world-ai`/`app-api::ai` 的接缝）。
- 标记 completed 的依据：§3 全部命令 exit 0、§3.1 每条变异都能让具体测试变红、§1 的 P0 已修并有测试。
- 回滚点：`fb5b622`（JOB-0002/0003/0004 收口提交）。
- 需要重新评估的 ADR/未决事项：**OPEN-05**（P5 硬件档由基准决定——本批次给了 CPU 与云端两组数字）；`docs/10` 的 P5a 是否应下调或标注「不适用 CPU 档」；Windows Job Object 是否值得为一个允许 unsafe 的小 crate 破例。
