# JOB-0011 Agent Runtime（第一批切片）验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed（第一批切片）**；第二批 **部分交付**（CAP-094 部分、CAP-095 部分） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

- 状态：**completed（第一批切片）**
- 完成时间：2026-11-16
- 对应 contract：`jobs/JOB-0011-agent-runtime/contract.md`（含 §7 收口裁决）
- 结论：`crates/agent-runtime` 作为「外部 agent 操作本世界的唯一通道」的骨架落地，149 个测试全绿、五道门禁 exit 0。会话、工具注册表、ACL/审批/预算三个只读策略、七个拒绝码、`TraceEvent` + `trace_hash` 全部可用且有负向证明。流式、规划、编排、技能、MCP、记忆、UI、反馈统计**均未交付**。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/agent-runtime/Cargo.toml` | 新增 19 行 | 依赖 `world-domain` + `model-client`（声明但未使用）+ `serde` + `serde_json` + `thiserror` |
| `crates/agent-runtime/src/lib.rs` | 新增 95 行 | crate 文档（六条规则、未交付清单、自实现 BLAKE3 的理由）、lint 门 |
| `crates/agent-runtime/src/error.rs` | 新增 150 行 | `AgentError` 9 变体 + `ToolError` |
| `crates/agent-runtime/src/message.rs` | 新增 124 行 | `AgentRole`、`ToolCall`（原始 JSON 文本）、`AgentMessage`、64 KiB 上限 |
| `crates/agent-runtime/src/session.rs` | 新增 255 行 | `AgentSessionId` 校验、无空洞 `sequence` |
| `crates/agent-runtime/src/acl.rs` | 新增 123 行 | `Acl` 默认拒绝、消费式构建、只读视图 |
| `crates/agent-runtime/src/approval.rs` | 新增 342 行 | `Approval` + `ApprovalScope` + 半开窗口 + 台账 |
| `crates/agent-runtime/src/budget.rs` | 新增 153 行 | 冻结结构 + 纯判定 `would_exceed` + `pub(crate) reserve` |
| `crates/agent-runtime/src/decision.rs` | 新增 173 行 | `Decision`、`DenyCode` 七变体 + 线名 |
| `crates/agent-runtime/src/untrusted.rs` | 新增 309 行 | 总长/字符串/嵌套深度检查（显式栈，不递归） |
| `crates/agent-runtime/src/schema.rs` | 新增 951 行 | 严格 JSON Schema 子集（无外部依赖），注册期校验 + 运行期带路径报错 |
| `crates/agent-runtime/src/tool.rs` | 新增 520 行 | `ToolSpec`、`AgentTool`、`ToolContext`、`ToolRegistry`（注册即校验 schema） |
| `crates/agent-runtime/src/trace.rs` | 新增 383 行 | `TraceKind`(7) + 冻结 `code()` + 手写规范编码 + `trace_hash` |
| `crates/agent-runtime/src/hash.rs` | 新增 334 行 | crate 内无 unsafe 的 BLAKE3（依赖冻结不允许外部 `blake3`） |
| `crates/agent-runtime/src/runtime.rs` | 新增 659 行 | `AgentRuntime`、闸门链、单点 `deny()` 审计 |
| `crates/agent-runtime/tests/**` | 新增 2103 行 / 71 个集成测试 | 七个测试文件 + `common/mod.rs` |
| `Cargo.toml`（根） | members 加 `"crates/agent-runtime",` | 让它进 workspace 与 `check-boundaries` 的图 |
| `docs/03-implementation-plan.md` | JOB-0011 行改「第一批切片」并写证据 | 完成状态只以本文件为准 |

## 3. 实测证据

环境：Windows 11，`rustc 1.96`，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`，从仓库根执行。

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo test -p agent-runtime --all-targets` | 0 | `lib 78` + `dependency_freeze 5` + `frozen_api 6` + `security_rules 27` + `session_lifecycle 8` + `source_hygiene 7` + `tool_dispatch 8` + `trace_audit 10` = **149 passed / 0 failed** |
| `cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings` | 0 | 无 warning |
| `cargo fmt -p agent-runtime -- --check` | 0 | 无 diff |
| `cargo doc -p agent-runtime --no-deps` | 0 | 0 warning |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `boundary-check: OK modules=24 modules_present=24 packages=21 dependency_edges=42 files_scanned=273 violations=0` |
| `cargo check --workspace --all-targets` | 0 | 全 workspace 可编译 |

## 4. 行为覆盖

| 要求（contract） | 结果 | 证据 |
|---|---|---|
| 默认拒绝（ACL 未允许 → `AclDenied`） | 通过 | `rule1_a_tool_outside_the_allow_list_is_refused`、`acl::tests::default_acl_denies_everything` |
| `writes_world` 无有效审批 → `NotApproved` | 通过 | `rule1_a_world_write_without_an_approval_is_refused` |
| 审批 `tick >= expires_at_tick` 即过期 + 追加 `ApprovalExpired` | 通过 | `rule2_an_expired_approval_is_refused_and_leaves_an_expiry_record`、`approval::tests` 的 `>=` 边界用例 |
| 预算耗尽 → `BudgetExceeded` 且 `used_*` 不递增 | 通过 | `rule3_an_exhausted_budget_refuses_the_call_and_spends_nothing`、`rule3_a_zero_budget_refuses_the_very_first_call_and_keeps_the_counters_at_zero` |
| 字符串 >8 KiB 或深度 >16 → `UntrustedInput` | 通过 | `rule4_a_string_over_eight_kib_is_refused_as_untrusted`、`rule4_nesting_deeper_than_sixteen_is_refused_as_untrusted`、`rule4_input_over_the_total_size_limit_is_refused_as_untrusted` |
| 每次拒绝都变 `trace_hash` | 通过 | `every_refusal_changes_the_digest`、`the_digest_depends_on_the_kind`、`trace_audit::the_digest_depends_on_the_kind_of_an_event` |
| 正常路径 sequence 单调无空洞 | 通过 | `the_trace_sequence_is_monotonic_and_gapless_across_a_whole_session`、`session_lifecycle` |
| 会话关闭后所有调用被拒 | 通过 | `a_closed_session_refuses_every_call_and_every_mutation` |
| 未知工具先于 ACL 被拒 | 通过 | `an_unknown_tool_is_refused_before_the_acl_is_consulted` |
| 权限面只读（无 `&mut` 变更器） | 通过 | `rule5_the_permission_surface_is_read_only`、`rule5_a_budget_is_a_copy_on_open_so_one_session_cannot_spend_another` |
| 坏 schema 在注册时被拒 | 通过 | `tool_dispatch` 的注册即拒用例 + 全部 schema 可重解析用例 |
| 七个拒绝码全部可达 | 通过 | `decision::tests` 的穷尽匹配 + 每个码至少一条集成测试 |

## 5. 确定性和恢复

- Golden/hash：`trace_hash` = BLAKE3(版本化规范编码)，`kind`/`tick`/`sequence`/`detail` 全参与；BLAKE3 是 crate 内自实现，7 条已知答案向量覆盖 1024/1025/2048 分块边界。
- 回放：无（本切片不持久化；`agent.sqlite` 未触碰）。
- 存档 round-trip：`AgentSession`/`AgentMessage`/`Budget` 等冻结类型可 serde 往返；权威状态不在本 crate。
- 故障注入：无（无 IO）。
- 未覆盖的边界：见 §7。

## 6. 偏差

1. **`trace_hash` 的 BLAKE3 是自实现的**：契约 §4 要求 blake3，§3 的依赖冻结又禁 `blake3`。裁定接受自实现（`src/hash.rs`，无 unsafe），并有 7 条官方向量。若将来允许外部 crate，只换 `hash::hash` 一处，摘要必须逐字节不变。
2. **`ApprovalScope` 我定义为 `OneShot` / `Repeating`**（有效期与配额语义），不是「工具级/世界级/实体级」的范围语义。
3. **`WorldWriteForbidden` 的触发点由我定义**：ACL 允许工具但未授予世界写能力；`NotApproved` 只留给「能力足够但没有有效审批」。否则七个码不可能同时可达。
4. **会话未知/已关闭映射为 `AclDenied`**（没有 `SessionUnknown` 码），同样写 `ToolDenied`。
5. **闸门顺序由我冻结**：`session → 未知工具 → 文本总长 → JSON 解析 → 不可信输入 → schema → 预算 → ACL → 世界写能力 → 审批 → 调用`。预算在 ACL 与审批之前，有专测钉住。
6. **分派返回 `ToolOutcome{Allowed,Failed,Denied}`**，工具自身报错走 `Failed`（不写 `ToolDenied`），策略拒绝走 `Denied`；`decision()` 返回 `Decision`。
7. **`model-client` 是声明后未使用的依赖**：契约 §3 冻结它「仅类型」，本切片连类型都没用（`Tick` 来自 `world-domain`）。保留并在 `Cargo.toml` 注明理由；后续接模型时删或真用。
8. **传递依赖里会出现 tokio/reqwest**（`model-client` 内部用），而禁用清单点名它们。裁定：清单约束本 crate 自己的声明与使用，不约束传递依赖；`dependency_freeze` + `source_hygiene` 从两侧夹住。
9. **`crates/agent-runtime/Cargo.toml` 由子代理建**（任务书授权，crate 尚不存在），主理人已复核依赖清单。

谁批准：主理人（契约 §7 收口裁决逐条写定）。

## 7. 未验证与风险

- **未交付能力**（契约 §2 与本文件 §1 已列）：流式、规划、编排、技能、MCP、记忆、UI、反馈统计、持久化、具体工具实现、模型调用、自改进。
- **零具体工具**：`AgentTool` 只是 trait，没有任何真实工具；因此「agent 实际操作世界」这条端到端路径**从未跑通**，只有策略层的拒绝路径被覆盖。
- **`agent.sqlite` 未创建**：持久化属后续切片。
- **`model-client` 依赖未使用**：`cargo udeps` 会报它。
- **自实现 BLAKE3 的跨平台一致性**：只在 x86_64-windows-msvc 观测；纯整数实现理应可移植，但无第二平台证据（与全仓 D1 缺口同因：无 WSL 发行版、无 docker）。
- **`TraceKind` 的 `code()` 冻结了 1..=7**：新增 kind 必须追加新码，不许重排；这条由穷尽匹配测试守住。
- **下一切片必须处理**：真实工具（先做只读的 `read_world`/`query_projection`）、`agent.sqlite` 与 `agent-runtime` 的 database_ownership、审批 UI、以及把 `model-client` 真正用起来。

## 8. 安全与性能

- 权限/工具/路径：crate 不做 IO、不读环境变量、不写文件、不联网；`source_hygiene` 用源码文本扫描机器校验这一点。
- 敏感数据：`ToolCall.input_json` 是 agent 提议的原始文本；trace 的 `detail` 会截断并消毒控制字符（防止注入换行伪造审计行）。
- 性能：未测量。策略判定是纯内存集合查表，单次调用的量级是微秒级，但**没有基准数据**，不宣称任何指标。
- 是否达到 contract 目标：contract 对性能无要求。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（骨架与安全边界；后续切片追加能力，不许放松任何一条规则）。
- 标记 completed 的依据：五道门禁 exit 0 + 149 测试，全部在真树（`crates/agent-runtime` 已进 members）复跑；三条变异各自让测试变红（原始文本见契约 §7 与子代理报告）。
- 回滚点：`05a1593`（本批次代码尚未提交，提交后回滚点前移）。
- 需要重新评估的 ADR/未决事项：无新 ADR。OPEN-08（Agent 能力边界）由本切片的七个拒绝码与六条规则给出第一批具体答案；MCP/技能/记忆带来的权限面扩大需要单独评审。

## 10. 第二批切片（规划 / 技能 / 记忆，CAP-101 / CAP-103 / CAP-106，2026-11-16）

契约见 `contract.md` §8。本切片由 `a2-agent-plan` 交付，**§3 的证据是我（主理人）在最终树上亲自重跑的**，不是转述。

### 10.1 结果

通过，但只覆盖 CAP-101/103/106 的**骨架**：有 `Planner` trait 与唯一接受校验点、有技能展开、有有界记忆；**没有**任何 LLM 规划器实现（属 `app-api`，需要 `ModelPort`），所以「agent 会思考」目前仍只有确定性部分。

### 10.2 变更清单

只新增 6 个文件、只改 1 个既有文件的一处文档：

- `crates/agent-runtime/src/plan.rs`（新，245 行）：`MAX_PLAN_STEPS=8`、`MAX_PLAN_INPUT_BYTES`（= `crate::untrusted::MAX_INPUT_TEXT_BYTES`，64 KiB）、`PlanRequest`/`PlanStep`/`Plan`/`Planner` trait、`PlanError`（5 变体）、`accept_plan`、`PlaceholderPlanner`（只返回 `PlanError::Placeholder`）。
- `crates/agent-runtime/src/skill.rs`（新，199 行）：`MAX_SKILL_DESCRIPTION_BYTES=1024`、`SkillSpec`、`SkillRegistry`（`BTreeMap`，`names()` 天然有序）、`SkillError`（5 变体）、`plan_from_skill`。
- `crates/agent-runtime/src/memory.rs`（新，234 行）：`MEMORY_CAP=64`、`MEMORY_TEXT_MAX_BYTES=512`、`MemoryKind`（5 变体 + `ALL`/`code`/`as_str`）、`MemoryRecord`、`MemoryStore`（`VecDeque` + 单调 `next_sequence`）、`digest()`。
- `crates/agent-runtime/src/lib.rs`：加 3 个 `pub mod` 与 re-export；另重写两段 crate 级文档（原文还写「planning/skills/memory 是 later slices」，已与现状矛盾）。
- `crates/agent-runtime/tests/{plan(12),skill(10),memory(10)}.rs`（新，32 个测试）。
- **`Cargo.toml` 一字未改**（依赖冻结仍成立）。

`memory.digest()` 的规范编码严格等于契约 §8.3 的五段：`sequence(u64 LE) | tick(u64 LE) | kind(u8) | text_len(u32 LE) | text bytes`，逐条拼接后走第一批的自实现 BLAKE3（`crate::hash`）。

### 10.3 实测证据（主理人亲自重跑，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`）

```
cargo test -p agent-runtime --all-targets
  lib 78 | dependency_freeze 5 | frozen_api 6 | memory 10 | plan 12 | security_rules 27
  | session_lifecycle 8 | skill 10 | source_hygiene 7 | tool_dispatch 8 | trace_audit 10
  = 181 passed / 0 failed, exit 0
cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings  → exit 0
cargo fmt -p agent-runtime -- --check                                      → exit 0
cargo run -p boundary-check -- --rules docs/dependency-rules.json          → exit 0
  boundary-check: OK modules=24 modules_present=24 packages=21 dependency_edges=45
                   files_scanned=339 violations=0
  note: io-free scan agent-runtime: 28 .rs file(s), 0 io hit(s)
```

基线是第一批的 **149**；第一批八个 target 的计数逐个未变（78/5/6/27/8/7/8/10），新增 32 个全部落在三个新 target 里。`agent-runtime` 的 `.rs` 文件数 22 → 28，io-free 命中仍为 **0**。

### 10.4 变异（3 条，`a2-agent-plan` 在私有副本里做，我采信其原始失败文本）

私有副本 `D:\WorldCreation\.tmp\a2-mut` + 私有 target，每条前后 `cargo clean -p agent-runtime`，还原后 28 个源码文件 SHA-256 与仓库逐字节相等（`FINAL_RESTORE_HASH_MISMATCH_COUNT=0`）。

| 变异 | 原始失败 |
| --- | --- |
| 删 `accept_plan` 的未知工具检查 | `an_unknown_tool_is_refused_when_the_plan_is_accepted_and_no_tool_is_called` FAILED，panic 打印整份计划 `Plan { steps: [counted, not_a_tool], rationale: "one good step, one stranger" }` —— 证明陌生人没被拦住 |
| 去掉 `MemoryStore::push` 的容量裁剪 | `the_oldest_records_are_evicted_at_capacity` FAILED `the store grows to the cap and then stays there / left: 65 right: 64` |
| 去掉 `digest()` 里的 `kind` | `the_digest_is_stable_and_covers_text_kind_and_tick` FAILED `kind must be covered`（两个 32 字节数组逐字节相同） |

### 10.5 主理人裁决的 7 条契约空白（实现按此落地，后续切片不得推翻）

| # | 空白 | 裁定 |
| --- | --- | --- |
| A1 | 计划输入上限没给数字 | 复用 `untrusted::MAX_INPUT_TEXT_BYTES`（64 KiB）。理由：让「被 `accept_plan` 接受」蕴含「不会立刻被派发前的尺寸闸门拒掉」，两个数字不该各自漂移 |
| A2 | `digest()` 没写版本 tag | 按契约 §8.3 的**逐字段枚举**实现，不加 tag。理由：这是内存内的比较值、不是 wire 也不是持久化格式；但实现里写明了「编码一改 digest 全变」，改动必须同步改所有断言 |
| A3 | `accept_plan` 的检查顺序没定 | `Empty → TooManySteps → UnknownTool → InputTooLarge`，镜像派发闸门的顺序；有 `an_unknown_tool_is_reported_before_an_oversized_input` 固化 |
| A4 | 技能描述上限没给数字 | 1024，与工具描述同一个天花板（`MAX_TOOL_DESCRIPTION_BYTES`）。名字只校验 `trim()` 非空——`SkillError` 没有「名字太长/字符集非法」变体，不发明语义 |
| A5 | `SkillRegistry::new` 是否校验工具名 | 不校验（它拿不到 `ToolRegistry`）。工具名校验在 `plan_from_skill → accept_plan`；绕过注册表手工构造 0 步 `SkillSpec` 也被 `PlanError::Empty` 兜住，有测试 |
| A6 | `push` 的 `sequence` 与裁剪先后 | 先 bump 再裁剪，故返回记录就是入库记录，`sequence` 严格递增无洞（`saturating_add`） |
| A7 | `accept_plan` 要不要解析 JSON / 查 ACL | 不解析、不查。那是派发期闸门 4/6 的职责；在验收期复查等于把「已检查」的声明带进执行，正是契约 §8.1 禁止的特权 |

### 10.6 偏差

1. **`MAX_PLAN_STEPS`/`MEMORY_CAP`/`MEMORY_TEXT_MAX_BYTES` 之外的常量都是本切片新引入的**（`MAX_PLAN_INPUT_BYTES`、`MAX_SKILL_DESCRIPTION_BYTES`），契约没给，见 10.5 的 A1/A4。
2. **`SkillRegistry` 多了 `len()`**（契约只列了 `is_empty()`）——`clippy::len_without_is_empty` 的对偶，无害。
3. **`MemoryStore::new()` 与 `Default` 同时存在**（`clippy::new_without_default` 要求）。
4. **`PlaceholderPlanner` 是唯一实现**，且它返回 `Err(PlanError::Placeholder)` 而不是空计划——「默默返回空计划冒充成功」被契约 §8.8 明确禁止。
5. `agent-runtime` 的 crate 级文档被重写了两段（原文与现状矛盾），属文档修正。

### 10.7 未验证与风险

- **没有任何 LLM 规划器**：`Planner` 的真实实现要在 `app-api` 里做（它才有 `ModelPort`），本切片只冻结 trait。所以「规划质量」这件事在本仓库**完全没有取证**。
- **技能与记忆都不持久化**：`SkillRegistry` 与 `MemoryStore` 都是内存对象，进程结束即消失；加载/保存属 `app-api`，未实现。
- **没有端到端**：`Plan` 从未被真实 agent 循环消费；`plan → accept_plan → call_tool × N` 的串联只在测试里手工做过一次。
- **digest 与外部 `blake3` crate 的逐字节一致性未在本切片复验**（靠第一批 `hash.rs` 的 7 条官方向量）。
- 变异只跑对应单测而非全量套件（契约 §8.7 的最小证明范围）。
- 只在 Windows + rustc 1.96.0 上验证；跨平台无取证（与全仓一致）。
- `agent-runtime` 的 `io_free` 仍由文本扫描保证，别名/宏展开的逃逸与 `docs/02` §8.3 列出的盲区相同。

### 10.8 关闭

允许后续切片依赖：`app-api` 可实现 `Planner` 并把 `Plan` 喂给既有闸门链；`agent-runtime` 的 `MemoryStore`/`SkillRegistry` 可被 `app-api` 包一层持久化。回滚点仍为 `05a1593`（本切片未改任何既有语义，可单独回退这 6 个新文件与 1 处文档）。

## 11. 第三批切片（外部工具权限 / 插件能力，CAP-094 / CAP-095，2026-11-17）

> 绑定提交：**未提交**（本轮改动只在工作树，`crates/agent-runtime/**` 内）。若在别的提交上引用本节数字，先重跑同一组门禁。

### 11.1 结果

- 状态：**部分交付** —— CAP-094 **部分**、CAP-095 **部分**（逐条判定见 §11.6）
- 完成时间：2026-11-17
- 结论：`crates/agent-runtime` 仍然是 **IO-free**。新增三个纯数据/纯函数模块（`network` / `capability` / `plugin`），并把能力裁决接进既有闸门链作为**第 10 道闸门**（在 ACL 之后、审批之前），因此"将来有人要联网/起进程时，必须先过这道闸"这件事在代码里有**唯一判定点**，且每次请求/每次拒绝都写审计记录。
- 测试：**181 → 269**（+88），`cargo test -p agent-runtime --all-targets` 全绿；`clippy -D warnings` exit 0；`cargo fmt --check` exit 0。
- **没有做的事**（不是遗漏，是本任务的边界）：没有任何真实网络调用、没有 `webSearch`/`githubTools` 具体工具、没有脚本执行、没有沙箱、没有 manifest 签名、没有审计落盘。

### 11.2 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/agent-runtime/src/network.rs` | 新增（1030 行，含 9 条内联测试） | `NetworkPolicy` 默认拒绝、按 host 的 allowlist（精确/后缀）、端口规则、目标解析、12 个封闭拒绝码 |
| `crates/agent-runtime/src/capability.rs` | 新增（1220 行，含 8 条内联测试） | 能力声明集 `CapabilitySet`、宿主授权 `CapabilityGrant`、裁决 `CapabilityRegistry`、审计 `CapabilityAuditLog` + `capability_audit_hash` |
| `crates/agent-runtime/src/plugin.rs` | 新增（810 行，含 7 条内联测试） | 插件 manifest 的**纯解析**（字节 → `Result`，不读文件系统）、19 个封闭拒绝码、`PluginRegistry` 的权限收缩注册 |
| `crates/agent-runtime/src/lib.rs` | +3 个 `pub mod`、+3 组 re-export | 公开面 |
| `crates/agent-runtime/src/runtime.rs` | +2 字段、+5 方法、+1 道闸门 | `AgentRuntime` 持有授权与审计；`call_tool` 第 10 步做能力裁决 |
| `crates/agent-runtime/tests/network_policy.rs` | 新增 14 个测试 | 公开 API 视角的 allowlist 语义 |
| `crates/agent-runtime/tests/capability.rs` | 新增 17 个测试 | 声明/授权/收缩/隔离 |
| `crates/agent-runtime/tests/plugin.rs` | 新增 21 个测试 | manifest 解析与恶意输入 |
| `crates/agent-runtime/tests/capability_audit.rs` | 新增 13 个测试 | 运行时集成：闸门 + 审计 + trace 双记录 |

不新增依赖：`Cargo.toml` **未改**（`serde`/`serde_json` 已在冻结清单里，审计事件用 `Serialize`，解析用 `serde_json::Value`，哈希用第一批就有的 `crate::hash::hash`）。

### 11.3 实测证据

基线（本切片开工前，同一棵工作树、私有 target）：

```
cargo test -p agent-runtime --all-targets
  lib 78 | dependency_freeze 5 | frozen_api 6 | memory 10 | plan 12 | security_rules 27
  | session_lifecycle 8 | skill 10 | source_hygiene 7 | tool_dispatch 8 | trace_audit 10
  = 181 passed / 0 failed
```

终值（`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-agent`）：

```
running 101 tests  test result: ok. 101 passed   (lib)
running  17 tests  test result: ok.  17 passed   (capability)
running  13 tests  test result: ok.  13 passed   (capability_audit)
running   5 tests  test result: ok.   5 passed   (dependency_freeze)
running   6 tests  test result: ok.   6 passed   (frozen_api)
running  10 tests  test result: ok.  10 passed   (memory)
running  14 tests  test result: ok.  14 passed   (network_policy)
running  12 tests  test result: ok.  12 passed   (plan)
running  21 tests  test result: ok.  21 passed   (plugin)
running  27 tests  test result: ok.  27 passed   (security_rules)
running   8 tests  test result: ok.   8 passed   (session_lifecycle)
running  10 tests  test result: ok.  10 passed   (skill)
running   7 tests  test result: ok.   7 passed   (source_hygiene)
running   8 tests  test result: ok.   8 passed   (tool_dispatch)
running  10 tests  test result: ok.  10 passed   (trace_audit)
= 269 passed / 0 failed, exit 0
```

新增 88 个测试的分布：`lib` +23（三个新模块的内联测试）、`network_policy` +14、`capability` +17、`plugin` +21、`capability_audit` +13。**第一批八个 target 的计数逐个未变**（5/6/10/12/27/8/10/7/8/10 全部原样），说明既有语义没有被这次改动挪动。

```
cargo clippy -p agent-runtime --all-targets -- -D warnings   → Finished (exit 0)
cargo fmt -p agent-runtime -- --check                        → exit 0
```

**io-free 闸门**：

```
$ cargo run -q -p boundary-check -- --rules docs/dependency-rules.json
note: io-free scan agent-runtime: 35 .rs file(s) under [crates/agent-runtime/**], 0 io hit(s)
```

`.rs` 文件数 28 → **35**（+3 源码、+4 测试），IO 命中仍是 **0**。

**关于 `violations=1` 的诚实说明**：本切片运行边界检查时，整仓报告为

```
VIOLATION crates/world-store/src/narrative.rs:558: nondeterministic-clock: ... found 'SystemTime::now()' ...
boundary-check: FAILED ... violations=1
```

这条**不属于本切片的写作用域**（`crates/world-store/**` 明确禁止我改动），且 `git status` 显示该文件是**未跟踪的新文件**（`?? crates/world-store/src/narrative.rs`，落盘时间 00:51，与我的改动并行），HEAD 里根本没有这个文件。所以：`agent-runtime` 对 violations 的贡献是 **0**（唯一一条 VIOLATION 行指名 world-store），而整仓退出码为 1 是并行切片进行中的产物，不是我引入的，也不在我能修的范围内。**收口时必须以 integration owner 的最终整仓跑为准。**

### 11.4 变异（3 条，均在本树上做、每条做完立即反向还原并复跑全绿）

| # | 变异 | 原始失败（逐字） |
|---|---|---|
| ① | `NetworkPolicy::authorize` 的默认改成放行：`if self.rules.is_empty() \|\| self.rules.iter().any(...)` | `crates\agent-runtime\tests\network_policy.rs:28:9: https://example.com/ must be refused by default` → `test result: FAILED. 13 passed; 1 failed` |
| ② | `PluginRegistry::register` 跳过"声明 ⊆ 授权"检查（`&& false` 短路） | `a_manifest_wider_than_the_grant_is_refused_whole`：`crates\agent-runtime\tests\plugin.rs:504:10: evil.example is not granted: ()`；`two_plugins_do_not_change_each_others_permissions`：`crates\agent-runtime\tests\plugin.rs:556:5: assertion failed: registry.register(greedy).is_err()` → `FAILED. 19 passed; 2 failed` |
| ③ | 删掉第 10 道闸门里的 `capability_audit.push(...)`（判定照旧、审计不写） | `FAILED. 6 passed; 7 failed`，其中 `every_requested_capability_leaves_exactly_one_record`：`crates\agent-runtime\tests\capability_audit.rs:232:5: assertion failed: two capabilities per request, two requests / left: 0 right: 4`；`an_undeclared_capability_is_refused_and_audited`：`crates\agent-runtime\tests\capability_audit.rs:195:5: left: 0 right: 1`；`the_audit_hash_tracks_the_records`：`assertion failed: appending a record changes the digest`（两个 32 字节数组逐字节相同） |

变异 ③ 是本切片最重要的一条：它证明"审计可被跳过"这件事会被测试直接钉住 —— 闸门仍然拒绝调用（安全性没破），但**没有记录**，7 条测试立刻红。

### 11.5 有界性证明（不可信输入，原始输出）

一次性探针（跑完即删，未留在仓库里；`cargo test -p agent-runtime --test zz_bounds_probe -- --nocapture`）：

```
PROBE request-too-long: Some(RequestTooLong)          # 2049 字节的 URL
PROBE host-too-long: Some(HostTooLong)                 # host 段 > 253
PROBE label-too-long: Some(HostTooLong)                # 单标签 > 63
PROBE rule-count: Some(RuleTooMany)                    # 第 65 条 allowlist 规则
PROBE rule-too-long: Some(RuleTooLong)                 # 规则文本 > 300
PROBE manifest-too-large: Some(TooLarge)               # 65537 字节
PROBE manifest-too-deep: Some(TooDeep)                 # 嵌套 > 16 层
PROBE manifest-string-too-long: Some(StringTooLong)    # 字符串 > 8192
PROBE manifest-too-many-permissions: Some(TooManyPermissions)  # > 8 条权限
PROBE manifest-too-many-hosts: Some(TooManyHosts)      # > 8 个 host
PROBE manifest-ip-literal: Some(InvalidHost)           # 10.0.0.1
PROBE too-many-capabilities: Some("too_many_capabilities")
PROBE too-many-hosts: Some("too_many_hosts")
PROBE manifest-error-ALL: 19
```

每一条都有对应的**常驻测试**（不是只存在于探针里）：`the_allowlist_is_bounded_in_rule_length_and_rule_count`、`over_long_request_text_is_refused_before_scanning`、`over_long_hosts_are_refused_not_truncated`、`an_oversized_manifest_is_refused_before_decoding`、`deep_nesting_is_refused_with_a_bound`、`an_over_long_string_is_refused_with_a_bound`、`the_permission_list_is_a_bounded_closed_vocabulary`、`declaration_bounds_are_enforced_at_construction` 等。

### 11.6 CAP-094 / CAP-095 逐条判定

注册表的最小验收原文：CAP-094「网络默认拒绝、allowlist、审计」；CAP-095「插件 manifest、权限、隔离」。

**CAP-094 = 部分**

| 验收要素 | 现状 | 证据 |
|---|---|---|
| 网络默认拒绝 | **有**。`NetworkPolicy` 的 `Default`/`deny()` 是空规则表，空表对任何目标都返回 `NotAllowlisted`；`CapabilityGrant::default()` 三维度全拒 | `a_bare_policy_refuses_every_request`、`a_fresh_grant_is_denial_in_every_dimension` |
| allowlist | **有，且只能按 host**。精确与后缀两种模式；规则文本不接受 scheme/路径/userinfo/通配符；端口用 `默认/精确/任意` 三态；**决策不含 path/query** | `only_host_shaped_rules_can_be_parsed`、`a_suffix_rule_covers_subdomains_and_never_the_apex`、`port_rules_are_checked_against_the_effective_port` |
| 审计 | **有**（内存内）。每次"能力被请求"与"被拒绝"各一条可序列化记录（谁/什么工具/要什么/结果/为什么），另写入既有 `TraceEvent`（`ToolCalled`/`ToolDenied`），并给出 `capability_audit_hash` | `every_requested_capability_leaves_exactly_one_record`、`an_undeclared_capability_is_refused_and_audited`、`the_audit_hash_tracks_the_records` |
| 真实联网 | **无** | 见 §11.8 |
| 具体 `webSearch`/`githubTools` 工具 | **无**：只有"工具声明能力 + 闸门"的机制 | 见 §11.8 |
| 审计落盘/导出 | **只有行格式** `to_json_line()` 与哈希，没有落盘、轮转、不可篡改 | 见 §11.8 |
| allowlist 从配置加载 | **无**（读文件是宿主层的事，本 crate 不许 IO） | 见 §11.8 |

**CAP-095 = 部分**

| 验收要素 | 现状 | 证据 |
|---|---|---|
| 插件 manifest | **有**。`PluginManifest::parse(bytes)` / `parse_str` 是**纯函数**，带 `schema_version`，未知字段拒绝，19 个封闭拒绝码，`to_json_string()` 可回读 | `a_well_formed_manifest_parses_and_round_trips`、`unknown_fields_are_refused_not_ignored`、`manifest_error_codes_are_closed_stable_and_bounded` |
| 权限 | **有**。manifest 的 `permissions` 编译成 `CapabilitySet`，注册时**必须 ⊆ 宿主授权**，否则整个插件被拒且不留下部分注册 | `a_manifest_wider_than_the_grant_is_refused_whole`、`a_declared_host_must_be_a_plain_host` |
| 隔离 | **只有权限层**。声明 ⊆ 授权（只能更严）、`intersect` 只减不增、两个插件互不影响、工具之间的声明互不覆盖；**没有**进程/内存/文件系统层面的运行时隔离证据 | `two_plugins_do_not_change_each_others_permissions`、`intersecting_grants_cannot_widen_permission`、`one_tools_declaration_does_not_cover_another` |
| 脚本执行 | **无** | 见 §11.8 |
| manifest 签名 | **无** | 见 §11.8 |
| 生命周期/热加载 | **无** | 见 §11.8 |

### 11.7 偏差（有意，且后续切片不得推翻）

1. **`DenyCode` 冻结在 7 个**（`tests/frozen_api.rs` 钉死），所以能力拒绝映射到 `DenyCode::AclDenied`，把**机器可读的封闭能力码**放进 reason（`capability=<label> code=<code>`）**与审计事件**（`code` 字段）。理由：改冻结枚举是破坏性变更，比"多一个理由字符串"贵得多；上层要区分时读审计事件，而不是解析自由文本。
2. **`TraceKind` 冻结在 7 个**，不新增 kind。能力拒绝复用 `ToolDenied`，得逞复用 `ToolCalled`（detail 里加 `caps=a.example.com|b.example.com`，且**仅当**该工具声明了能力时才加，所以既有 181 个测试的 trace 断言逐字节不变）。
3. **`MAX_MANIFEST_PERMISSIONS = MAX_CAPABILITIES_PER_TOOL = 8`**：让 manifest 报自己的上限，而不是报一个下游模块的下限。
4. **后缀规则不做公共后缀表**：IO-free crate 里没有 `publicsuffix` 数据，`.co.uk` 这样的规则会被接受。这是运维**显式**写下的规则，不是自动放行，但确实是本切片的已知弱点。
5. **空 `hosts: []` 在 manifest 层报 `MissingField`**（"字段在但没有内容"），底层是 `CapabilityError::EmptyNetworkCapability`。
6. **不新增 `AgentError` 变体**：给未注册工具声明能力复用 `InvalidToolSpec`。
7. **授权是构建期的 builder，不是 setter**：`with_capability_grant` 消费 `self`，没有 `set_capability_grant`。收窄授权要构造新 runtime。这是有意的（"已授权"不能被运行中的代码改成更宽），代价是"运行时撤权"没有 API。

### 11.8 未验证与风险

- **没有任何真实网络调用**：本 crate 的 `io_free: true` 是红线，联网属宿主层。所以"能不能真的连上 `api.github.com`"在本仓库**完全没有取证**。
- **`webSearch` / `githubTools` 两个具体工具不存在**：只交付了"它们将来必须声明能力并通过闸门"的机制。
- **审计只在内存**：`CapabilityAuditLog` 上限 1024 条、超出丢弃最旧并计 `dropped`；`to_json_line()` 给出稳定行格式，但没有落盘、没有轮转、没有防篡改（哈希是"事后比对"用的，不是"防写"）。谁把日志写到磁盘、写到哪，属宿主。
- **没有 manifest 签名/来源校验**：谁签的 manifest、可否来自不可信渠道，全未取证。当前唯一保证是"解析有界 + 声明 ⊆ 授权"。
- **没有脚本执行、没有沙箱**：`Capability::Process` 只是**声明**；本 crate 不启动任何进程，也没有把 `Filesystem{scope}` 映射到真实路径（scope 是闭集 `scratch`/`asset_read`，没有具体目录）。
- **"隔离"只到权限集合层面**：两个插件互不影响是靠"声明按 id 分开存放 + 授权只读"证明的，**不是**进程/内存/文件系统隔离的运行时证据。
- **allowlist 的配置加载未做**：从哪个文件/哪个 UI 读 `NetworkPolicy`，属宿主。
- **后缀规则无公共后缀表**（见 §11.7-4）。
- **变异只在对应单 target 上重跑**，没有为每条变异跑全量套件。
- **只在 Windows + rustc 1.96.0 上验证**；跨平台无取证（与全仓一致）。
- 本切片**没有 git commit**，上述数字绑定"当前工作树"，不是绑定某个提交。

### 11.9 关闭

允许后续切片依赖：

- 宿主层（`app-api`）可以"读配置 → 构造 `NetworkPolicy`/`CapabilityGrant` → `AgentRuntime::with_capability_grant`"，并在真正发请求前把 `NetworkTarget::parse` + `NetworkPolicy::authorize` 作为**唯一出口**；绕过它就等于绕过了本切片唯一的判定点。
- 插件加载走 `PluginManifest::parse` + `PluginRegistry::register`（或 `register_bytes`），不要自己解析 JSON —— 有界性、闭集码、权限收缩都在那里。
- 审计导出走 `CapabilityAuditLog::to_json_line()` 与 `capability_audit_hash()`，不要另造一套记录格式。

回滚：删除 `network.rs`/`capability.rs`/`plugin.rs`/四个新测试文件，还原 `lib.rs`/`runtime.rs` 两处 diff 即可回到 181 测试的状态。
