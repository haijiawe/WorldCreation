# JOB-0033-agent-layer-c 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（两条 CAP 都只交付纯逻辑侧） |

> 绑定：开工时 HEAD `93e8573e291a728b59eaef6095e6b267550241cc`。本 job 的改动**未提交**，工作树状态见 §2。
> 环境：Windows 10.0.26200、`rustc 1.96.0` / `cargo 1.96.0`、`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-agentc`（私有 target，未删任何他人 target）、cwd `D:\WorldCreation`。
> 判定：**partial**（两条 CAP 都只交付纯逻辑侧）。


> **绑定提交：`6bfd759`**。
>
> **判定：partial**（主理人口径）。CAP-078 与 CAP-118 都只落纯逻辑侧。
>
> **主理人独立复核**（2026-11-17 20:01）：`cargo test -p agent-runtime --all-targets` → **468 passed / 0 failed / 24 targets**（逐 target 求和，与 §3 一致）。
>
> **我记下的技术债**：`app-api` 的满意度路由、studio 群聊/编年 UI、world-sim 的 tick 接线都没有写入方——所以这四条模块此刻在生产路径上是**惰性**的。下次动 agent-runtime 之前，先把其中一个接上，否则「有模块无调用者」的名单会继续变长（`fetch`、`mcp-client`、`SceneGate` 已经在名单上）。
>
## 1. 结果

- 状态：partial
- 完成时间：2026-11-17
- 对应 contract：`jobs/JOB-0033-agent-layer-c/contract.md`
- 结论：CAP-078 与 CAP-118 的**纯逻辑侧**已完成并全部通过门禁 —— `agent-runtime` 24 targets / 468 passed（起点 20 / 424，+4 targets +44 tests）、`cargo test --workspace` 退出码 0、clippy `-D warnings` 0、`fmt --check` 0、boundary-check 0 violation 且 `io-free scan agent-runtime: 53 .rs file(s), 0 io hit(s)`。但两条 CAP 的路由（app-api）、持久化、UI/studio 与世界接线均未做，故判定 **partial**，缺口逐条写在 §7。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/agent-runtime/src/chronicle.rs` | 新增 675 行 | CAP-078 日常编年：`Fact`/`FactKind`/`ChronicleEntry`/`ChronicleWindow`/`DailyChronicle`/`ChronicleSummary` + 封闭 `ChronicleErrorCode`(7) |
| `crates/agent-runtime/src/group_chat.rs` | 新增 939 行 | CAP-078 群聊状态机：`GroupId`/`GroupMember`/`MemberState`/`GroupState`/`GroupMessage`/`GroupChat` + 封闭 `GroupErrorCode`(17) |
| `crates/agent-runtime/src/copilot.rs` | 新增 727 行 | CAP-078 提案准入：`CopilotProposal`/`ProposalId`/`ProposalKind`/`CopilotGate`/`CopilotPermit` + 封闭 `CopilotErrorCode`(13)，复用 `capability` 与 `content::Source` |
| `crates/agent-runtime/src/satisfaction.rs` | 新增 695 行 | CAP-118 满意度：`Rating`/`SatisfactionEntry`/`SatisfactionWindow`/`SatisfactionStats`/`SatisfactionLog` + 封闭 `SatisfactionErrorCode`(8) |
| `crates/agent-runtime/src/lib.rs` | +24 行（4 条 `pub mod` + 4 条 `pub use`） | 手写注册新模块；未改动他人条目 |
| `crates/agent-runtime/tests/chronicle.rs` | 新增（9 个 `#[test]`） | 编年行为、有界、确定性、错误码可达 |
| `crates/agent-runtime/tests/group_chat.rs` | 新增（12 个 `#[test]`） | 状态机、轮次、有界消息、校验顺序、错误码可达 |
| `crates/agent-runtime/tests/copilot.rs` | 新增（11 个 `#[test]`） | 提案校验、审计、越权拒绝顺序、错误码可达 |
| `crates/agent-runtime/tests/satisfaction.rs` | 新增（12 个 `#[test]`） | 必填/范围、环形溢出、半开窗口、分位数、serde、错误码可达 |
| `jobs/JOB-0033-agent-layer-c/contract.md` | 新增 | 本 job 契约 |
| `jobs/JOB-0033-agent-layer-c/verification.md` | 新增 | 本文件 |

作用域核对（`git status --porcelain -- crates/agent-runtime`，本 job 结束时的真实输出）：

```text
 M crates/agent-runtime/src/lib.rs
?? crates/agent-runtime/src/chronicle.rs
?? crates/agent-runtime/src/copilot.rs
?? crates/agent-runtime/src/group_chat.rs
?? crates/agent-runtime/src/satisfaction.rs
?? crates/agent-runtime/tests/chronicle.rs
?? crates/agent-runtime/tests/copilot.rs
?? crates/agent-runtime/tests/group_chat.rs
?? crates/agent-runtime/tests/satisfaction.rs
```

除上表与 `jobs/JOB-0033-agent-layer-c/**` 外没有写入任何路径；`crates/app-api/**`、`apps/**`、`crates/world-sim/**`、`crates/world-domain/**`、`crates/mcp-client/**`、`crates/model-client/**`、`tools/**`、`tests/**`、`docs/**`、`README.md`、`justfile`、`assets/**` 全部未触碰。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p agent-runtime --all-targets` | 0 | TARGETS=24、PASSED_SUM=468、0 failed | 私有 target，cwd `D:\WorldCreation` |
| `cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings` | 0 | `Finished dev profile`，无 warning | 同上 |
| `cargo fmt -p agent-runtime -- --check` | 0 | 无 diff | 同上 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `violations=0`；`io-free scan agent-runtime: 53 .rs file(s) ... 0 io hit(s)` | 同上 |
| `cargo test --workspace` | 0 | 全 target `test result: ok`，无 failed | 同上 |

### G1 逐 target 求和（原始行）

```text
Running tests\chronicle.rs (...\chronicle-31db8d6cb1dcf85f.exe)
Running tests\copilot.rs (...\copilot-2d1b84471ac2626c.exe)
Running tests\group_chat.rs (...\group_chat-7e632e46148ad7df.exe)
Running tests\satisfaction.rs (...\satisfaction-ab2ea554e98124e7.exe)
FINAL TARGETS=24 PASSED_SUM=468
failed lines: 0
G1_TEST_EXIT=0
```

起点基线（本 job 开工前，同一 target）：`TARGETS=20 PASSED_SUM=424`。差值 +4 targets / +44 tests。

### G2 clippy

```text
    Checking agent-runtime v0.1.0 (D:\WorldCreation\crates\agent-runtime)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.62s
G2_CLIPPY_EXIT=0
```

### G3 fmt

```text
G3_FMT_EXIT=0
```

### G4 boundary-check

```text
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=475 violations=0
note: io-free scan agent-runtime: 53 .rs file(s) under [crates/agent-runtime/**], 0 io hit(s)
G4_BOUNDARY_EXIT=0
```

`53 .rs` = 原有 45 + 本 job 新增的 4 个 src + 4 个 tests。

### G5 workspace

```text
WS_EXIT=0
```

（全部 target 均为 `test result: ok. N passed; 0 failed`。）

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-078 编年按 tick 归并 + 稳定排序 | pass | `facts_are_merged_per_tick_in_canonical_order`（同 tick 4 facts → kind 声明序 + subject + 文本序）、`recording_order_does_not_change_the_bytes`（正/逆/旋转三种插入 → `serde_json` 字符串相等） |
| CAP-078 编年条目有界（512） | pass | `entries_are_bounded_and_evict_the_oldest`（513 tick → len 512、dropped 1、`entry(0)` 为 `None`） |
| CAP-078 每 tick facts 有界（16）且拒绝不静默 | pass | `a_tick_holds_at_most_sixteen_facts`（第 17 条 → `TooManyFacts`，entry 仍 16 条、dropped 0） |
| CAP-078 单个 subject 的编年拒绝他者 | pass | `a_subject_scoped_chronicle_refuses_another_subject` |
| CAP-078 群聊开局至少 2 个活跃成员 | pass | `start_requires_two_active_members_and_only_from_the_lobby` |
| CAP-078 轮次按加入顺序轮转 | pass | `turns_rotate_over_the_active_members_in_join_order`（rounds `[1,1,1,2,2]`、seq `[0,1,2,3,4]`） |
| CAP-078 轮次预算终止 | pass | `the_room_finishes_after_the_round_budget`（2 成员 × 3 轮 → 6 条后 `Finished`） |
| CAP-078 离场/禁言成员不能发言且回合让出 | pass | `a_muted_or_departed_member_cannot_speak_and_the_turn_moves_on` |
| CAP-078 发言有界（256 环形） | pass | `the_message_log_is_bounded`（320 条 → len 256、dropped 64、`messages[0].seq()==64`） |
| CAP-078 校验顺序（房间→成员→状态→回合→文本） | pass | `posting_validates_the_room_the_member_the_state_then_the_turn`（muted + 超长文本 → `MemberMuted`） |
| CAP-078 Copilot 提案必须带来源（≤8） | pass | `a_proposal_requires_sources_and_bounds_them` |
| CAP-078 Copilot Answer 不写审计 | pass | `an_answer_is_admitted_without_an_audit_event` |
| CAP-078 Copilot 已执行提案先拒（先于 session/tool/grant） | pass | `an_applied_proposal_is_refused_before_anything_else`（audit 为空） |
| CAP-078 Copilot 未声明工具拒绝且不伪造审计 | pass | `an_undeclared_tool_is_refused_without_fabricating_an_audit_event`（audit 空） |
| CAP-078 Copilot 越权即拒 + 每条 outcome 入审计 | pass | `a_denied_capability_is_audited_and_maps_to_the_manifest_code`、`a_granted_capability_issues_a_permit_and_audits_every_outcome`、`a_multi_capability_tool_reports_the_first_denial_and_audits_all_of_them` |
| CAP-118 rating 必填且在 1..=5 | pass | `rating_accepts_exactly_one_through_five`、`entry_checks_the_rating_before_the_session` |
| CAP-118 session/comment 边界（恰好到限接受） | pass | `entry_validates_session_and_comment_bounds` |
| CAP-118 有界存储 10_000 + 淘汰最旧 | pass | `store_evicts_the_oldest_entry_when_full`（10001 条 → len 10000、dropped 1、首条被淘汰） |
| CAP-118 拒绝不改状态 | pass | `a_refused_submission_leaves_the_store_untouched` |
| CAP-118 时间窗半开 + 相邻窗不重复计 | pass | `windows_are_half_open`、`adjacent_windows_tile_without_double_counting` |
| CAP-118 统计确定性 + 精确均值 + 直方图 | pass | `statistics_are_exact_and_order_independent`（正/逆序同结果；mean 3000 milli；histogram 求和 == count） |
| CAP-118 nearest-rank 分位数 | pass | `percentile_uses_nearest_rank`（8×1 + 2×5 → p50=1、p90=5、mean=1800） |
| CAP-118 存档 round-trip 与重新校验 | pass | `serde_round_trips_and_revalidates`、`a_persisted_log_larger_than_the_bound_is_refused` |
| 四个错误码集合全部可达 | pass | `every_error_code_is_reachable` × 4（`BTreeSet` 收齐 `ALL`：7/17/13/8，共 45 条） |

## 5. 确定性和恢复

- Golden/hash：四个新模块的 SHA-256（变异前后一致，见下表）：

```text
981d0ef42d6810cb7cf3b0b0e72935dbbcef7fd62c0d59782156874bef8a7be9  src/satisfaction.rs
14b88610e2add7201e2a2bddbe1703e07eaedb0bee1dbe78daf02be2c654f021  src/chronicle.rs
527f5a523ef7cb468e27a1e6f36ee6d2739a6587c0208324ca6c62828a2ed423  src/group_chat.rs
d8eddbb514385911004f20ddb63a6efc1667a47019c26dd3ad996f8d935ea9fe  src/copilot.rs
b011205323aacbc7b46adbdf2b50c5a1070faf9e3e65ea097a1a02ecba275b55  src/lib.rs
```

- 回放：编年与群聊的输入顺序不影响输出 —— `recording_order_does_not_change_the_bytes` 用三种插入顺序比对 `serde_json::to_string` 的**字符串相等**；`statistics_are_exact_and_order_independent` 用正序/逆序提交比对 `SatisfactionStats` 全字段相等。
- 存档 round-trip：`SatisfactionLog` 与 `SatisfactionEntry` 走 `#[serde(try_from = "...Wire")]`，序列化 → 反序列化 → 再序列化字节稳定，且非法值（rating 0/6、201 字节 comment）在反序列化时被重新拒绝；超过上限的持久化 JSON 被 `TooManyEntries` 拒绝。
- 故障注入（5 条变异，每条独立编译 + 独立跑 + 留原文 + 按字节还原）：

| 编号 | 改了什么（故意注入的缺陷） | 退出码 | 抓到它的测试 | 原始失败文本 |
|---|---|---|---|---|
| M1 | `satisfaction.rs` 删掉 `SatisfactionLog::record` 的环形上限（有界变无界） | 101 | `store_evicts_the_oldest_entry_when_full` | `tests\satisfaction.rs:116:5: assertion left == right failed; left: 10001; right: 10000` |
| M2 | `group_chat.rs` 删掉 `GroupChat::post` 的消息环形上限（有界变无界） | 101 | `the_message_log_is_bounded` | `tests\group_chat.rs:303:5: assertion left == right failed: the log is capped; left: 320; right: 256` |
| M3 | `copilot.rs` 把「已执行提案」检查挪到 session/tool/adjudicate 之后（校验顺序错） | 101 | `an_applied_proposal_is_refused_before_anything_else` | `tests\copilot.rs:224:5: assertion left == right failed; left: InvalidSession; right: AlreadyApplied` |
| M4 | `chronicle.rs` 删掉每 tick 的 `MAX_FACTS_PER_ENTRY` 判断（有界变无界） | 101 | `a_tick_holds_at_most_sixteen_facts`、`every_error_code_is_reachable` | `tests\chronicle.rs:154:10: the seventeenth fact is refused: ()`；`tests\chronicle.rs:334:10: the seventeenth fact is refused: ()` |
| M5 | `group_chat.rs` 把文本校验挪到成员状态/回合检查之前（校验顺序错） | 101 | `posting_validates_the_room_the_member_the_state_then_the_turn` | `tests\group_chat.rs:242:5: assertion left == right failed; left: FieldTooLong; right: MemberMuted` |

  还原核对（原始 SHA-256 与还原后 SHA-256 完全一致，由脚本 `D:\WorldCreation\.tmp\agentc-mutations\run_mutations.py` 打印 `identical=True`，逐条原始日志在同目录 `M1-*.txt` … `M5-*.txt`）：

```text
M1 restored sha256=981d0ef42d6810cb7cf3b0b0e72935dbbcef7fd62c0d59782156874bef8a7be9 identical=True
M2 restored sha256=527f5a523ef7cb468e27a1e6f36ee6d2739a6587c0208324ca6c62828a2ed423 identical=True
M3 restored sha256=d8eddbb514385911004f20ddb63a6efc1667a47019c26dd3ad996f8d935ea9fe identical=True
M4 restored sha256=14b88610e2add7201e2a2bddbe1703e07eaedb0bee1dbe78daf02be2c654f021 identical=True
M5 restored sha256=527f5a523ef7cb468e27a1e6f36ee6d2739a6587c0208324ca6c62828a2ed423 identical=True
```

  时间线：全部变异与还原先于 §3 的最终门禁运行，最终门禁即为还原后的状态（G1..G5 全 0）。
- 未覆盖的边界：见 §7（无 UI/路由/持久化/并发/性能基准）。

## 6. 偏差

- 与 contract 的范围偏差：无（scope 与 contract §3 完全一致；两条 CAP 只做纯逻辑侧是 contract §2 明确声明的范围，不是越界）。
- 与旧 TS 行为的偏差（均为有意决定，逐条给理由）：
  1. **rating 越界：旧夹取 → 新拒绝**。旧 `rating = Math.max(1, Math.min(5, rating))` 静默改写；新 `Rating::new` 返回 `RatingOutOfRange`。理由：静默夹取会让统计与审计看到用户没投过的分数。
  2. **comment 超长：旧截断 → 新拒绝**。旧 `.slice(0,200)`；新 >200 字节返回 `FieldTooLong`。理由同上，且拒绝比静默丢字符更可解释。
  3. **时间窗语义**：旧 GET 用 `timestamp > cutoff`（相对 `now` 的开区间，且需要服务端时钟）；新 `SatisfactionWindow` 是半开 `[from, to)`，`from`/`to` 由调用方给 tick（因为本 crate `io_free`，不能读时钟）。
  4. **均值表示**：旧 `Math.round(sum/count*10)/10`（一位小数）；新 `mean_milli_rating = sum*1000/count`（整数定点，无浮点误差），下游展示层自行除 1000。
  5. **编年上限口径**：旧「每个 NPC 每天 200 条」；新「每个 `DailyChronicle` 512 条 entry」。旧 `gameDay = year*360 + month*30 + day` 属于世界日历侧，本 job 只按 tick 归并且不引入游戏日概念。
  6. **群聊轮次预算**：旧 UI 默认 `max_turns: 10`；新 `max_rounds` 必须由调用方给（1..=64），无默认，避免把 UI 默认值写进领域层。
  7. **Copilot 能力**：旧有工具执行器（`toolExecutors.ts`）；新只有「提案 + 引用来源 + 准入凭证」(`CopilotPermit`)，真正执行留给调用方，权限判定复用 `CapabilityRegistry::adjudicate` + `CapabilityAuditLog`，不另造权限模型。
- 实现内部偏差：`copilot::admit` 的 session 校验原先复用 `check_text(blank_code=InvalidSession)`，会让「session 过长」返回 `FieldTooLong`，与模块文档「InvalidSession when blank, too long or carrying a hard finding」不一致。**改实现**：新增 `fn check_session(&str) -> Result<(), CopilotError>`，三种情况统一 `InvalidSession`（`FieldTooLong`/`ControlCharacter` 仍经 summary/tool name 可达，封闭码集不丢项）。
- 对架构/依赖/数据格式的影响：无新依赖、无 schema 变更、无迁移。
- 谁批准：范围与判定由 lead 指派的任务书（JOB-0033）确定；行为偏差 1–6 属本单元设计决定，需主理人在 `docs/06` 复核。

## 7. 未验证与风险

- 未运行项及原因：
  1. **CAP-078 的路由 / studio UI / Tauri 命令**：不在写作用域（`apps/**`、`crates/app-api/**` 属他人），本 job 只交纯逻辑。
  2. **CAP-118 的 HTTP 路由（POST/GET `/v1/satisfaction`）与持久化**：同上；且本 crate `io_free`，落盘必须由调用方注入。
  3. **世界接线（world-sim tick 驱动编年/群聊）**：`crates/world-sim/**` 属并行单元。
  4. **模型调用与离线模板降级文案**：CAP-078 的「离线兜底」文案属表现层，本 job 只交确定性数据结构。
  5. **性能基准**：未做基准测量；只有规模上限论证（§8）。
  6. **并发**：全部类型为单线程值语义，未做 `Send`/`Sync` 之外的并发压测（也未声明 `unsafe impl`）。
  7. **旧 TS 的实际线上行为抽样**：只读取代码取证，未运行旧工程做差分对比。
- 推断项：`Vec::remove(0)` 在 10_000 上限下的 O(n) 成本可接受（推断，未基准）。
- 已知风险：
  1. boundary-check 的 io-free 扫描是**文本近似**（别名 `use std::fs as f`、运行期拼接路径、宏展开的 IO 都抓不到）；本 job 的人工约束靠 review。
  2. 错误码集合封闭性靠 `const ALL` + `every_error_code_is_reachable`；若未来新增码而忘了加 `ALL`，测试不会红（只能靠 review）。
  3. `TooManyEntries` 只能经反序列化到达（运行期 `record` 是按条淘汰），这是有意的：反序列化是唯一能绕过单条插入路径的入口。
- 下一 job 必须处理的问题：app-api 满意度路由（含 422 语义与 `hours` 参数校验）与 studio/群聊 UI 的调用方接入；`docs/06` 与 `docs/03` 的落地表补行。

## 8. 安全与性能

- 权限/工具/路径：copilot 不声明新能力，只读 `CapabilityRegistry` 并写 `CapabilityAuditLog`；未声明工具不写审计（不伪造）；拒绝路径返回 `ManifestErrorCode::PermissionNotGranted` 供上层 manifest 映射。所有文本入参过 `importer::scan` 硬发现（控制符 / 双向控制符 / 脚本注入 / data URI / 可疑 scheme）。
- 敏感数据：无。满意度 session 只是调用方给的会话标签（≤64 字节），不做身份声明。
- 性能是否达到 contract 目标：contract 未给量化目标；上限为 chronicle 512×16、satisfaction 10_000、group 256 消息 / 16 成员 / 64 轮。插入与统计均为单趟线性；唯一非线性点是环形淘汰的 `Vec::remove(0)`（O(n)），在最坏 10_000 条时是 10k 元素搬移，量级可接受。
- 若未达到：无测量值，故不阻塞后续。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes（仅纯逻辑 API，见 contract §9 冻结签名）**。
- 标记 completed 的依据：**不标记 completed**——两条 CAP 只有逻辑侧，路由/UI/持久化/世界接线缺失，故本 job 为 **partial**。
- 回滚点：`HEAD 93e8573e291a728b59eaef6095e6b267550241cc`；回滚即 revert 本 job 的 9 个文件（4 src + 4 tests + lib.rs 的 24 行）。
- 需要重新评估的 ADR/未决事项：`docs/06-feature-matrix.md` 第 203 行 CAP-078 与第 233 行 CAP-118 的「证据/落地」需要主理人补本 job 的路径与 partial 判定；`docs/03` 落地表需要写「agent-runtime 纯逻辑落地、app-api/studio 待接」。
