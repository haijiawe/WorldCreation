# JOB-0031-scene-editing 验证记录（CAP-091 剧本/场景编辑 · Agent 层纯逻辑侧）

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（判定 **partial**：CAP-091 只做了纯逻辑侧） |

> **绑定提交：`995ddcb`**（`Add the scene/script layer to agent-runtime (CAP-091, logic side
> only)`）。主理人在这棵树上独立复核：`cargo test -p agent-runtime --all-targets` → 424 passed /
> 0 failed / **20 targets**（逐 target 求和，与本文 §3 一致）；`cargo fmt -p agent-runtime --
> --check` exit 0；`cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings`
> exit 0；`boundary-check` → `violations=0 files_scanned=456`，`io-free scan agent-runtime: 45 .rs
> file(s), 0 io hit(s)`。`SceneErrorCode::ALL` 实测为 `[Self; 32]`。判定按主理人口径记为
> **partial**（CAP-091 的落盘/载入/渲染侧需要 IO，不在本 crate 红线内）。
>
## 1. 结果

- 状态：completed（判定 **partial**：CAP-091 只做了纯逻辑侧，落盘/载入/渲染、世界接线与 UI 未做）
- 完成时间：2026-11-17 19:05 (+08:00)
- 对应 contract：`jobs/JOB-0031-scene-editing/contract.md`
- 结论：`agent-runtime` 新增 `scene` 模块（`src/scene.rs` 1871 行 + `tests/scene.rs` 1287 行 / 26 集成测试 + 3 单元测试），
  只做数据模型、校验、纯函数状态机与能力闸门，**零 IO、零时钟、零随机**。错误码是 32 条闭集且每一条都被测试证明可达；
  执行器同输入同输出（3 条测试钉住）；能力闸门只走既有 `CapabilityRegistry::adjudicate` + `CapabilityAuditLog`，
  拒绝路径必留审计事件。五个变异全部让测试变红。五道门禁 G1–G5 全绿。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/agent-runtime/src/scene.rs` | 新增，1871 行 | 场景/剧本数据模型、封闭校验、纯函数执行器、能力闸门（CAP-091 主体） |
| `crates/agent-runtime/src/lib.rs` | +9 行（`pub mod scene;`、`pub use scene::{…}`） | 把新模块挂进 crate 公共面 |
| `crates/agent-runtime/tests/scene.rs` | 新增，1287 行 / 26 测试 | 行为、确定性、闸门、错误码可达性 |
| `jobs/JOB-0031-scene-editing/contract.md` | 新增 | 先写的冻结契约（含 §9 冻结契约） |
| `jobs/JOB-0031-scene-editing/verification.md` | 新增 | 本文件 |
| `jobs/JOB-0031-scene-editing/evidence/G1-test.txt` | 新增 | G1 原始输出 |
| `jobs/JOB-0031-scene-editing/evidence/G2-clippy.txt` | 新增 | G2 原始输出 |
| `jobs/JOB-0031-scene-editing/evidence/G3-fmt.txt`、`G3-fmt-before.txt` | 新增 | G3 修复后 / 修复前原始输出 |
| `jobs/JOB-0031-scene-editing/evidence/G4-boundary.txt` | 新增 | G4 原始输出 |
| `jobs/JOB-0031-scene-editing/evidence/G5-workspace.txt`、`G5-workspace-attempt1.txt` | 新增 | G5 复跑绿 / 首轮红原文（他人作用域） |
| `jobs/JOB-0031-scene-editing/evidence/M1..M5-*.txt` | 新增 | 五个变异的原始失败文本 |
| `jobs/JOB-0031-scene-editing/evidence/mutate.py`、`panics.py` | 新增 | 变异驱动与原始失败抽取脚本 |

作用域核对：`git status --porcelain -- crates/agent-runtime` 只有 `M crates/agent-runtime/src/lib.rs` 与两个新增未跟踪的 scene 文件；
其余 `M` 条目（`crates/app-api/**`、`tests/population/**`、`tools/dev/worldctl/src/census.rs`）都属于并行单元，本单元未触碰。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| G1 `cargo test -p agent-runtime --all-targets` | 0（424 passed / 0 failed / 20 targets） | 基线 395/19 → 424/20（+26 集成 +3 单元） | Windows 10, rust 1.96.0, `CARGO_TARGET_DIR=.tmp\target-scene` |
| G2 `cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings` | 0 | `Finished dev profile … in 5.42s`，零 warning | 同上 |
| G3 `cargo fmt -p agent-runtime -- --check` | 0 | 无 diff 输出 | 同上 |
| G4 `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `violations=0`；**`io-free scan agent-runtime: 45 .rs file(s) …, 0 io hit(s)`** | 同上 |
| G5 `cargo test --workspace --all-targets --no-fail-fast` | 0（2532 passed / 0 failed / 8 ignored / 149 targets） | 首轮曾红于他人 `app-api`，复跑绿 | 同上 |

### G1 `cargo test -p agent-runtime --all-targets`

原始汇总行（`evidence/G1-test.txt`，共 20 个测试目标）：

```
test result: ok. 118 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 34 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 36 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 35 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 27 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

合计 424 passed / 0 failed。其中第 14 行 `26 passed` 就是新增的 `tests/scene.rs`；`118` 那一行（lib 单元测试）比基线多 3 条，即 `src/scene.rs` 内联的 3 条单元测试：
`every_error_code_has_a_distinct_scene_name`、`ids_reject_what_is_not_an_identifier`、`error_detail_is_bounded_and_does_not_panic_on_a_char_boundary`。

`G1_EXIT=0`。

### G2 `cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings`

```
    Checking agent-runtime v0.1.0 (D:\WorldCreation\crates\agent-runtime)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.42s
CLIPPY_EXIT=0
```

首轮曾红（`-D clippy::collapsible-if`），原文：

```
error: this `if` statement can be collapsed
    --> crates\agent-runtime\src\scene.rs:1072:5
     |
1072 | /     if let Some(location) = scene.location {
1073 | |         if !is_place_kind(location.kind()) {
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.96.0/index.html#collapsible_if
     = note: `-D clippy::collapsible-if` implied by `-D warnings`
error: could not compile `agent-runtime` (lib) due to 1 previous error
CLIPPY_EXIT=101
```

已按 clippy 建议改成 let-chain（`if let Some(location) = scene.location` + `&& !is_place_kind(...)`），复跑即上面那段绿输出。

### G3 `cargo fmt -p agent-runtime -- --check`

```
$ cargo fmt -p agent-runtime -- --check
FMT_EXIT=0
（无 diff 输出，共 0 行）
```

`cargo fmt` 首轮确实红过，只涉及本单元的文件（`src/lib.rs` 的 mod/`pub use` 字母序、`src/scene.rs` 的 use 排序与若干换行、`tests/scene.rs`）。
原文片段（`evidence/G3-fmt-before.txt`）：

```
Diff in \\?\D:\WorldCreation\crates\agent-runtime\src\lib.rs:84:
 pub mod plan;
 pub mod plugin;
 pub mod runtime;
-pub mod schema;
 pub mod scene;
+pub mod schema;
 pub mod session;
Diff in \\?\D:\WorldCreation\crates\agent-runtime\src\lib.rs:147:
-pub use schema::{JsonType, Schema, SchemaError, SchemaViolation};
 pub use scene::{
+    FlagId, MAX_SCENE_CHOICES, …
 };
+pub use schema::{JsonType, Schema, SchemaError, SchemaViolation};
```

跑了一次 `cargo fmt -p agent-runtime` 后 `git status --porcelain -- crates/agent-runtime` 仍只有 `M src/lib.rs` + 两个新增文件，
说明格式化没有波及本 crate 的既有文件。

### G4 `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`

```
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=453 violations=0
note: io-free scan agent-runtime: 45 .rs file(s) under [crates/agent-runtime/**], 0 io hit(s)
BOUNDARY_EXIT=0
```

关键点：`agent-runtime` 的扫描文件数从 43 涨到 **45**（新增 `src/scene.rs` 与 `tests/scene.rs`），
命中数仍然是 **0**。`io_free: true` 的红线没有被破坏。

### G5 `cargo test --workspace --all-targets --no-fail-fast`

```
test result: ok. 118 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
…
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s

（149 个 `test result:` 行，合计 2532 passed / 0 failed / 8 ignored）
WORKSPACE_EXIT=0
```

该门禁首轮是红的，但失败在 `crates\app-api\src\diagnostics\ops.rs:191`（并行单元的文件，本单元禁改），
原文见 `evidence/G5-workspace-attempt1.txt`，摘要：

```
error[E0382]: borrow of moved value: `names`
   --> crates\app-api\src\diagnostics\ops.rs:191:9
189 |         let mut sorted = names;
    |                          ----- value moved here
191 |         assert_eq!(sorted, names, "ALL must stay sorted by name");
    |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ value borrowed here after move
error: could not compile `app-api` (lib test) due to 1 previous error
WORKSPACE_EXIT=101
```

按纪律记录原文、等 8 分钟后复跑，对方已修好，复跑即上面的绿结果。本单元没有动 `crates/app-api/**` 的任何字节。

## 4. 行为覆盖

CAP-091（`剧本/情节/场景/角色编辑生成`，要求「schema 输出、审批、可回滚」）的验收点逐条落点：

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 场景数据模型（id/标题/参与者/地点/前置条件/步骤/终止条件） | pass | `src/scene.rs` 的 `Scene`/`SceneStep`/`SceneScript`/`SceneOutcome`；`a_script_round_trips_through_json_byte_for_byte` |
| 多场景 + 场景间跳转 | pass | `SceneScript{scenes,start}`；`a_true_branch_is_a_jump_and_a_jump_is_one_step`、`a_choice_pauses_and_choosing_sets_flags_before_jumping` |
| 结构校验：悬空引用（说话人非参与者 / 地点非地点 / 移动目标非地点） | pass | `UnknownParticipant`、`InvalidLocation`、`MoveTargetNotLocation` 三例 |
| 结构校验：跳转目标不存在 | pass | `UnknownJumpTarget` 三例（branch / choice / condition） |
| 结构校验：步骤数上限、场景数上限、条件数、选项数 | pass | `TooManySteps`、`TooManyScenes`、`TooManyConditions`、`TooManyChoices` |
| 结构校验：循环跳转（含自环） | pass | `CyclicScript` 两例；三色 DFS `check_acyclic` |
| 内容安全：控制符 / 双向控制符 / 注入标记 / 超长字段 | pass | 复用 `importer::scan` 的硬发现；`ControlCharacter`、`ForbiddenMarkup`、`FieldTooLong` |
| 错误码封闭集（照 `content.rs` 风格） | pass | `SceneErrorCode::ALL` 32 条，`every_error_code_is_reachable` 断言 `seen == ALL`；`every_spelling_is_prefixed_and_distinct` 断言全部 `scene_` 前缀且互异 |
| 纯函数状态机：一事件一步、可重入、确定性 | pass | `advance(script,state,event) -> SceneAdvance`；`the_same_inputs_produce_the_same_advance_and_leave_the_input_untouched`、`a_whole_run_replays_to_the_same_effects` |
| 产出形状 `SceneEffect`（说话/动作/移动/等待/调用/跳转/结束） | pass | 6 个变体都有对应断言 |
| 能力闸门复用 `CapabilityRegistry::adjudicate` | pass | `SceneGate::admit`；`a_permitted_tool_is_granted_and_audited`、`a_denied_tool_uses_the_existing_deny_code_and_is_still_audited` |
| 拒绝复用既有码并 append `CapabilityAuditLog` | pass | 详情形如 `capability=network:api.example.com code=network_not_allowlisted`；审计长度 +1、`count_denied()==1`、`hash()` 变化 |
| 无旁路：拒绝的一步不得推进状态 | pass | `a_refused_invocation_does_not_advance_the_scene` |
| 未声明工具不得静默放行 | pass | `an_undeclared_tool_is_refused_without_inventing_an_audit_event`（`adjudicate` 对未声明工具返回空表，故本层显式拒绝且不伪造审计事件） |
| 权限失败复用 manifest 码 | pass | `a_permission_failure_reuses_the_manifest_code_and_others_do_not`（`Some(PermissionNotGranted)` vs `None`） |
| 可回滚：状态可存档并继续 | pass | `a_state_survives_a_json_round_trip_and_continues_identically` |
| 越界状态不 panic | pass | `a_state_pointing_past_the_last_step_is_refused_not_panicked` |

## 5. 确定性和恢复

- Golden/hash：`CapabilityAuditLog::hash()` 在拒绝事件写入前后必须不同（`a_denied_tool_uses_the_existing_deny_code_and_is_still_audited` 里 `assert_ne!`）。
  场景本身不引入任何哈希量；`SceneScript` 序列化两次必须逐字节相同（`serde_json::to_string` 两次比较）。
- 回放：`a_whole_run_replays_to_the_same_effects` 把同一脚本跑两遍，`Vec<SceneAdvance>` 逐字段相等，**连 tick 也相等**。
- 存档 round-trip：`a_state_survives_a_json_round_trip_and_continues_identically` —— 状态序列化→反序列化后继续推进，
  得到与原件完全相同的 `SceneAdvance`；BTreeSet 保证 `flags`/`visited` 的输出顺序恒定（`flags_and_visited_serialise_in_sorted_order`）。
- 故障注入：五个变异（见下表），每个都独立编译、独立跑 `tests/scene.rs`、独立留原文，然后按字节还原。
  `mutate.py` 在 `finally` 里还原；还原后重跑 G1 仍是 424 passed / 0 failed。
- 未覆盖的边界：整脚本 32×64 步的极端组合只做了结构性上界校验，没有穷举跑完；每秒 tick 的真实时间语义不在本层（`Tick` 只是计数器）。

### 变异（mutation）表

| 编号 | 变异 | 期望被谁抓住 | 实测退出码 | 结果 |
|---|---|---|---|---|
| M1 | 拆掉循环跳转检测（`check_acyclic` 直接 `return Ok(())`） | `validation_reports_the_documented_code` / `every_error_code_is_reachable` | 101 | 红，2 failed |
| M2 | 跳转目标不校验（`require_target` 恒 `Ok`） | 同上 | 101 | 红，2 failed |
| M3 | 破坏确定性（把进程级 `AtomicU64` 计数叠进 scene tick） | 确定性三条 + 步进语义 | 101 | 红，6 failed |
| M4 | 拒绝路径不审计（只在 granted 时 `push`） | 闸门两条 | 101 | 红，2 failed |
| M5 | 控制符与注入标记不再区分（`check_text` 一律 `ForbiddenMarkup`） | `validation_reports_the_documented_code` / `every_error_code_is_reachable` | 101 | 红，2 failed |

**M1 原始失败文本**（`evidence/M1-cycle-detection-removed.txt`）：

```
thread 'every_error_code_is_reachable' (24940) panicked at crates\agent-runtime\tests\scene.rs:658:47:
two scenes jumping to each other: ()
thread 'validation_reports_the_documented_code' (12176) panicked at crates\agent-runtime\tests\scene.rs:645:47:
two scenes jumping to each other: ()
test result: FAILED. 24 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p agent-runtime --test scene`
```

**M2 原始失败文本**（`evidence/M2-jump-target-unchecked.txt`）：

```
thread 'every_error_code_is_reachable' (25164) panicked at crates\agent-runtime\tests\scene.rs:658:47:
branch to a scene that does not exist: ()
thread 'validation_reports_the_documented_code' (17484) panicked at crates\agent-runtime\tests\scene.rs:645:47:
branch to a scene that does not exist: ()
test result: FAILED. 24 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p agent-runtime --test scene`
```

**M3 原始失败文本**（`evidence/M3-determinism-broken.txt`，节选最关键两条）：

```
thread 'the_same_inputs_produce_the_same_advance_and_leave_the_input_untouched' (3640) panicked at crates\agent-runtime\tests\scene.rs:1068:5:
assertion `left == right` failed: advance is a pure function
  left: SceneAdvance { state: SceneState { scene: SceneId("a"), step: 1, tick: Tick(20), status: Running, flags: {}, visited: {SceneId("a")} }, effects: [Speak { speaker: EntityId(5316911983139663491615228241121378305), line: "Hello there" }] }
 right: SceneAdvance { state: SceneState { scene: SceneId("a"), step: 1, tick: Tick(21), status: Running, flags: {}, visited: {SceneId("a")} }, effects: [Speak { speaker: EntityId(5316911983139663491615228241121378305), line: "Hello there" }] }
thread 'a_whole_run_replays_to_the_same_effects' (19992) panicked at crates\agent-runtime\tests\scene.rs:1085:5:
assertion `left == right` failed: a replay is identical, ticks included
test result: FAILED. 20 passed; 6 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p agent-runtime --test scene`
```

**M4 原始失败文本**（`evidence/M4-denial-not-audited.txt`）：

```
thread 'a_denied_tool_uses_the_existing_deny_code_and_is_still_audited' (12060) panicked at crates\agent-runtime\tests\scene.rs:1174:5:
assertion `left == right` failed: a refusal is an audited event
  left: 0
 right: 1
thread 'a_refused_invocation_does_not_advance_the_scene' (8436) panicked at crates\agent-runtime\tests\scene.rs:1216:5:
assertion `left == right` failed: but it is audited
  left: 0
 right: 1
test result: FAILED. 24 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p agent-runtime --test scene`
```

**M5 原始失败文本**（`evidence/M5-control-char-flattened.txt`）：

```
thread 'every_error_code_is_reachable' (26348) panicked at crates\agent-runtime\tests\scene.rs:660:9:
assertion `left == right` failed: control character in a line: scene_forbidden_markup: scene=a step=0 field=line carries import_control_character x1
  left: ForbiddenMarkup
 right: ControlCharacter
thread 'validation_reports_the_documented_code' (22360) panicked at crates\agent-runtime\tests\scene.rs:646:9:
assertion `left == right` failed: control character in a line: scene_forbidden_markup: scene=a step=0 field=line carries import_control_character x1
  left: ForbiddenMarkup
 right: ControlCharacter
test result: FAILED. 24 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p agent-runtime --test scene`
```

## 6. 偏差

- 与 contract 的范围偏差：无（作用域严格限于 `crates/agent-runtime/**`）。但 **contract.md 多了模板之外的 §9「冻结契约」**，
  把常量、字段顺序、签名、8 条执行语义、32 条错误码、校验顺序全部冻结，便于后续单元按字节对齐。
- 为什么：CAP-091 的产物要跨单元复用（渲染、落盘、UI 都在别的 crate），不冻结顺序就只能靠口头约定。
- 对架构/依赖/数据格式的影响：没有新增 crate、没有新增依赖（`agent-runtime` 的依赖向量仍被 `tests/dependency_freeze.rs` 钉死且未变）；
  新增的是 serde 形状，属于新增而非破坏。
- 设计取舍（都在 contract 里写明）：①`Choice` 步骤**不产出 effect**，它是「暂停等选择」，因此 `Advance` 落在 Choice 上按 `IllegalEvent` 处理；
  ②`SceneGate::admit` 对**未声明**工具直接拒绝（`adjudicate` 对未声明工具返回空表，若不额外拦就等于放行），且这种情况不伪造审计事件；
  ③`MAX_SCENE_TEXT_BYTES = 2048`，比 `untrusted::MAX_STRING_BYTES = 8192` 更紧，因为场景台词要进渲染与记忆，宽进窄出会放大攻击面。
- 谁批准：主理人（本单元按 contract 自定并记录；无外部审批需求）。

## 7. 未验证与风险

- 未运行项及原因：真实文件读写、渲染、UI 联调**不在本单元**——`agent-runtime` 是 `io_free: true`，
  任何 `std::fs::`/`std::net::`/`std::process::`/`reqwest::`/`tokio::fs` 都会让 G4 变红。因此「把剧本存成文件 / 从文件载入 / 渲染成画面」留给上层单元，
  本单元只提供可序列化形状（`serde_json` 往返已被测试钉住）。
- 未验证项：整脚本 32 场景 × 64 步的端到端跑完（只验证了单步语义与 3 步回放）；与 `world-sim`/`world-ai` 的真实接线；性能基准。
- 推断项：`SceneRuntime::step` 在拒绝时不推进状态，意味着调用方可以修正授权后用同一状态重试——这与「闸门是纯判定」一致，但没有写重试循环测试。
- 已知风险：
  1. 内容安全依赖 `importer::scan` 的硬发现清单（控制符/Bidi/脚本注入/DataURI/可疑 scheme），软发现（零宽字符、超长行、替换字符）**不**拦截场景文本；
     若上层要把场景原文直接喂给模型，需自行再过一遍 `untrusted::check_text`。
  2. 循环检测是「跳转图无环」，因此**合法**的「回到访客场景再看一次」写法会被拒绝；如果产品要这种结构，需要改成带上界的状态机而不是拒绝。
  3. 整仓 G5 的绿具有时效性：并行单元仍在改 `crates/app-api/**` 与 `apps/**`，本单元交付时点为绿（见 §3 G5）。
- 下一 job 必须处理的问题：把 `SceneScript` 的落盘/载入与渲染接上（在允许 IO 的 crate 里），并把 `SceneGate` 的声明表从代码常量搬到 manifest。

## 8. 安全与性能

- 权限/工具/路径：场景需要外部能力时只有三个声明式工具（`scene.generate_image`/`scene.send_message`/`scene.synthesize_speech`），
  全部经 `CapabilityRegistry::adjudicate` 判定，拒绝码复用 `CapabilityDenyCode`（`network_not_allowlisted` 等）；
  每次判定（含拒绝）都 append 一条 `CapabilityAuditEvent`，无旁路。未声明工具先拒。
- 敏感数据：场景文本不做明文落盘（本层不落盘）；错误详情统一截断到 160 字节且按字符边界截断，避免把整段用户文本回显到日志/UI；
  标识符只允许 `[a-z0-9_]` 且不得以数字开头、长度 ≤64，杜绝路径/注入型 id。
- 性能是否达到 contract 目标：本层无 IO、无分配热点中的 IO；单步成本 = O(场景数) 线性查找（≤32）+ O(步数) 索引访问（≤64），
  外加已在校验期算完的图检查。没有引入基准测试，属于「按规模上界判断」而非实测——这点已在 §7 记为未验证项。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 completed 的依据：G1（424/0，20 目标）、G2（clippy 零 warning）、G3（fmt 无 diff）、G4（`agent-runtime` 45 文件 0 IO 命中）、
  G5（2532/0，149 目标）全部退出码 0，且 5 个变异全部变红并留原文。
- 回滚点：`git` HEAD `973d2c8`；回滚只需删除 `crates/agent-runtime/src/scene.rs`、`crates/agent-runtime/tests/scene.rs`，
  并撤销 `crates/agent-runtime/src/lib.rs` 里那 9 行（`pub mod scene;` + `pub use scene::{…}`）。没有数据迁移、没有依赖变更。
- 需要重新评估的 ADR/未决事项：场景文本是否允许「回到已访问场景」（当前按无环处理）、以及 `SceneScript` 的持久化归属（哪个 crate 允许落盘）。
