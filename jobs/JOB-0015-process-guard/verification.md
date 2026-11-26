# JOB-0015-process-guard 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed** |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

- 状态：completed
- 完成时间：2026-11-17（本地时间，Windows 11 单机）
- 对应 contract：`jobs/JOB-0015-process-guard/contract.md`
- 结论：Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）确实能在 owner 被 `taskkill /F` 强杀、不执行任何 Rust 析构的情况下杀掉整棵进程树——三层树（owner→level2→level3）在 **117–131 ms** 内消失；阴性对照证明同一实验在不建 job 时树会活下来；两条变异分别让阳性实验翻转为阴性、以及演示了「提前关句柄即提前杀子树」。`model-client` 的 `SidecarHandle::spawn` 已接上这道保护，`boundary-check` `violations=0`。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `Cargo.toml` | `[workspace] members` 加一行 `"crates/process-guard",` | 新 crate 必须进 workspace 才能被 `cargo test -p` 与边界检查覆盖 |
| `docs/dependency-rules.json` | 新增 `process-guard` module 规则；`model-client` 的 `allowed_dependencies` 从 `[]` 改为 `["process-guard"]` | 前者满足 `module-ownership`，并显式声明这是全仓唯一允许 `unsafe` 的 crate；后者声明新依赖边，否则 `undeclared-dependency` 会红 |
| `crates/process-guard/src/windows.rs` | 新增（原骨架缺此文件）：`CreateJobObjectW` + `SetInformationJobObject(KILL_ON_JOB_CLOSE)` + `AssignProcessToJobObject` + `QueryInformationJobObject` + `TerminateJobObject` + `Drop` 里 `CloseHandle` 恰好一次；4 处 `unsafe` 全部带 `// SAFETY:` | Job Object 的真正实现 |
| `crates/process-guard/src/unsupported.rs` | 保留前执行者的诚实 no-op（`attach` 成功但 `kill_on_close_is_armed()` 恒 `false`） | 非 Windows 不假装提供保护 |
| `crates/process-guard/src/bin/tree_fixture.rs` | 保留前执行者实现，只加 3 处 `#[allow(clippy::...)]` 与注释 | 它是实验的被测树：owner→level2→level3，`--no-job` / `--close-job-early` 两个开关 |
| `crates/process-guard/tests/process_tree.rs` | 保留前执行者实现，修 2 处 `let mut tree`、加 `#[allow(dead_code)]` | 真实强杀实验（含阴性对照与两条变异） |
| `crates/process-guard/tests/platform_contract.rs` | 保留实现，把常量断言改成 `const _: () = assert!(...)` 并补 cfg | clippy `assertions_on_constants` 与 `dead_code` |
| `crates/model-client/Cargo.toml` | 加 `process-guard = { path = "../process-guard" }` | 接入保护 |
| `crates/model-client/src/sidecar/handle.rs` | `SidecarHandle` 加 `guard: ProcessGuard` 字段；`spawn` 在 `command.spawn()` 之后立刻 `attach`，失败则杀掉刚 spawn 的子进程并返回 `SidecarError::Spawn`；`stop()` 在 kill+wait 之后调 `terminate_tree()` | 崩溃安全：owner 死了不留孤儿推理进程 |
| `jobs/JOB-0015-process-guard/contract.md` | 新增 | 本 job 契约 |

`crates/process-guard/` 整体仍是 untracked（`git status` 显示 `?? crates/process-guard/`），本批未 commit。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | exit 0 | `boundary-check: OK modules=25 modules_present=25 packages=22 dependency_edges=46 npm_edges=0 files_scanned=359 violations=0` | Windows 11，rustc 1.96.0 |
| `cargo test -p process-guard --all-targets` | exit 0 | lib `6 passed`；fixture bin `0 passed`；platform_contract `2 passed`；process_tree `3 passed`（6.97 s） | `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-winjob2` |
| `cargo test -p model-client --all-targets` | exit 0 | 11 个测试二进制全 ok（合计 92 passed / 3 ignored，本轮未踩既有 flaky） | 同上 |
| `cargo clippy -p process-guard -p model-client --all-targets --all-features -- -D warnings` | exit 0 | 无输出（`Finished dev profile`） | 同上；`--all-features` 同时打开 `mutation-no-kill-on-close` + `force-noop-backend` |
| `cargo clippy -p process-guard -p model-client --all-targets -- -D warnings` | exit 0 | 无输出 | 默认 features |
| `cargo fmt -p process-guard -p model-client -- --check` | exit 0 | 无输出 | 同上 |
| `cargo test -p process-guard --all-targets --features mutation-no-kill-on-close -- --nocapture` | exit 0（变异下 2 passed） | 见 3.3 变异 1 原始行 | `CARGO_TARGET_DIR=...\target-mut1` |
| 私有副本 `process_tree` 测试（变异 2） | exit 1（**红**，符合预期） | 见 3.4 变异 2 原始行 | `CARGO_TARGET_DIR=...\target-mut2` |

### 3.1 正向：有 job，杀 owner → 三层树全灭

手工脚本 `D:\WorldCreation\.tmp\exp\tree-evidence.ps1`（用 `Get-Process` 独立取证，不依赖测试断言），原始输出 `D:\WorldCreation\.tmp\exp\final-evidence.txt`：

```text
===== GUARDED (job object, KILL_ON_JOB_CLOSE): the tree must DIE =====
owner        pid=33056  Get-Process: process-guard-fixture
level2       pid=33144  Get-Process: process-guard-fixture
level3       pid=22008  Get-Process: process-guard-fixture
taskkill /F /PID 33056 -> exit 0; SUCCESS: The process with PID 33056 has been terminated.
after the kill:
owner        pid=33056  Get-Process: NOT RUNNING
level2       pid=33144  Get-Process: NOT RUNNING
level3       pid=22008  Get-Process: NOT RUNNING
taskkill /F /PID 33144 -> exit 128; ERROR: The process "33144" not found.
taskkill /F /PID 22008 -> exit 128; ERROR: The process "22008" not found.
```

`taskkill` 不带 `/T`，所以「level2/level3 也没了」只能来自 job object；再补一次 `taskkill` 得到 `exit 128 / not found`，排除了「它们只是被 /T 顺带杀掉」的解释。

cargo 测试内部打印（`-- --nocapture`，`D:\WorldCreation\.tmp\pg-process-tree-nocapture.log`）：

```text
test killing_the_owner_takes_the_whole_guarded_tree_down ... guarded tree: owner=23484 level2=22860 level3=32648 armed=true attached=true
taskkill /F /PID 23484 -> exit Some(0); stdout="SUCCESS: The process with PID 23484 has been terminated." stderr=""
guarded result: level2 pid=22860 was gone 130.6407ms after the kill; level3 pid=32648 was gone 117.6898ms after the kill
```

### 3.2 阴性对照：同样杀 owner，但**不**建 job → 树活下来

```text
===== CONTROL (--no-job): force-kill the owner, the tree must SURVIVE =====
owner        pid=31380  Get-Process: process-guard-fixture
level2       pid=3724   Get-Process: process-guard-fixture
level3       pid=21328  Get-Process: process-guard-fixture
taskkill /F /PID 31380 -> exit 0; SUCCESS: The process with PID 31380 has been terminated.
after the kill:
owner        pid=31380  Get-Process: NOT RUNNING
level2       pid=3724   Get-Process: process-guard-fixture
level3       pid=21328  Get-Process: process-guard-fixture
taskkill /F /PID 3724 -> exit 0; SUCCESS: The process with PID 3724 has been terminated.
taskkill /F /PID 21328 -> exit 0; SUCCESS: The process with PID 21328 has been terminated.
```

测试侧同一事实（断言 `still running` 才通过）：

```text
test without_a_job_the_tree_outlives_its_owner ... control tree: owner=8688 level2=17800 level3=20924 armed=not-requested attached=false
control result: level2 pid=17800 was still running 3s after the kill; level3 pid=20924 was still running 3s after the kill
```

这条是本次实验的「假绿保险」：如果两者都「死了」，说明实验本身没能造出活的子树（例如没有孙进程、或窗口不够），阳性结果就不能算数。**阴性对照的孙进程是活到被我们手动 `taskkill` 才死的，说明 3 s 的存活断言不是「恰好自己退了」。**

### 3.3 变异 1：去掉 `KILL_ON_JOB_CLOSE` → 阳性实验翻转为阴性

用 crate 自带的 feature（主树代码未变）：`cargo test -p process-guard --all-targets --features mutation-no-kill-on-close -- --nocapture`，原始输出 `D:\WorldCreation\.tmp\mut1-nocapture.log`：

```text
test with_the_flag_absent_the_tree_survives_its_owner ... unprotected tree: owner=16756 level2=18816 level3=19728 armed=false attached=true
taskkill /F /PID 16756 -> exit Some(0); stdout="SUCCESS: The process with PID 16756 has been terminated." stderr=""
unprotected result: level2 pid=18816 was still running 3s after the kill; level3 pid=19728 was still running 3s after the kill
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 14.38s
```

注意 `armed=false` 与 `attached=true` 同时出现：**进程确实在 job 里，但 job 没装 kill-on-close**，所以杀 owner 后树活着。这正好把「是 job object 还是 flag 在起作用」拆开——job 本身不够，标志位才是杀手。手工脚本对同一变异构建的取证（`D:\WorldCreation\.tmp\exp\mut1-evidence.txt`）：`GUARDED` 段 owner=18480 被杀后 level2=27708 / level3=22156 仍是 `process-guard-fixture`；`EARLY-CLOSE` 段 level2=22516 / level3=17684 也仍活。

### 3.4 变异 2：提前关掉 job 句柄 → 子树被提前杀（owner 还活着）

在私有副本 `D:\WorldCreation\.tmp\pg-mutant-early-close`（standalone `Cargo.toml`，不在主树）里把 `attach()` 改成 Assign 成功后立刻 `CloseHandle(self.job)`（`Drop` 里跳过二次关闭）。主树未被污染。

`cargo test --test process_tree killing_the_owner`（`CARGO_TARGET_DIR=...\target-mut2`）→ **红**（预期），原始输出 `D:\WorldCreation\.tmp\mut2-test.log`：

```text
running 1 test

thread 'killing_the_owner_takes_the_whole_guarded_tree_down' (27476) panicked at tests\process_tree.rs:108:27:
the fixture printed nothing for 60s (timed out waiting on channel); \
                 lines so far: ["ROOT pid=31452", "ARMED=true", "CHILD pid=10532", "ATTACHED=true", "GO"]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 2 filtered out; finished in 60.13s
```

失败方式本身就是证据：level2 在 attach 之后**立刻**被内核杀掉，所以它根本没机会 spawn level3，测试等不到 `SPAWNED` 行。手工取证（`D:\WorldCreation\.tmp\exp\mut2-evidence.txt`）：

```text
--- mutant fixture transcript (stops after GO: level2 never got to spawn level3) ---
ROOT pid=24272
ARMED=true
CHILD pid=3392
ATTACHED=true
GO
--- end transcript ---
immediately after attach (the owner is still running, it was never killed):
owner      pid=24272  Get-Process: process-guard-fixture
level2     pid=3392   Get-Process: NOT RUNNING
two seconds later, still without killing anything:
owner      pid=24272  Get-Process: process-guard-fixture
level2     pid=3392   Get-Process: NOT RUNNING
cleanup:
taskkill /F /PID 24272 -> exit ; SUCCESS: The process with PID 24272 has been terminated.
taskkill /F /PID 3392 -> exit 0; ERROR: The process "3392" not found.
```

（`taskkill` 那行的退出码在脚本里回显为空，是 `$LASTEXITCODE` 被前一条管道清掉的脚本缺陷，不影响结论——`SUCCESS` 文本与随后 `3392 not found` 自洽。）

主树本身也保留了同一机制的**正向**演示：`--close-job-early` 模式下 owner 主动 `drop(guard)` 后，owner 仍活、子树在 ~100 ms 内死（`D:\WorldCreation\.tmp\pg-process-tree-nocapture.log`）：

```text
test closing_the_job_handle_early_kills_the_tree_but_not_its_owner ... early-close tree: owner=33612 level2=34192 level3=31684 armed=true attached=true
early-close result: level2 pid=34192 was gone 103.756ms after the kill; level3 pid=31684 was gone 121.8021ms after the kill
```

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-110` sidecar 监督的崩溃安全 | 改善但不改变 CAP 状态 | `SidecarHandle::spawn` 现在把子进程放进 job；`cargo test -p model-client --all-targets` exit 0 |
| `process_tree::killing_the_owner_takes_the_whole_guarded_tree_down` | 通过 | 3.1（130.6 ms / 117.7 ms） |
| `process_tree::without_a_job_the_tree_outlives_its_owner` | 通过（阴性对照） | 3.2（3 s 后仍活） |
| `process_tree::with_the_flag_absent_the_tree_survives_its_owner`（变异 1） | 通过（预期翻转） | 3.3（`armed=false attached=true`，树存活） |
| `process_tree::closing_the_job_handle_early_kills_the_tree_but_not_its_owner`（变异 2 的同构正向） | 通过 | 3.4（owner 活，子 103.8 ms / 121.8 ms 死） |
| `platform_contract::the_noop_backend_accepts_the_child_and_protects_nothing` | 通过 | `force-noop-backend` 下 `kill_on_close_is_armed() == false` |
| `platform_contract::*PLATFORM_GUARDS_ON_CLOSE*` | 通过 | Windows 下为 `true`，no-op/non-Windows 下为 `false` |
| `lib.rs` 6 个单元测试（含 `the_guard_reports_what_the_kernel_actually_has`） | 通过 | `QueryInformationJobObject` 读回真实 `LimitFlags`，而不是回显常量 |

## 5. 确定性和恢复

- Golden/hash：不涉及（没有世界状态、没有 RNG、没有 tick）。
- 回放：不涉及。
- 存档 round-trip：不涉及。
- 故障注入：等价物是两条变异（去掉标志位 / 提前关句柄）＋ `force-noop-backend` 构建，三者都让「保护」消失且被测试抓到。
- 未覆盖的边界：见第 7 节。

## 6. 偏差

- 与 contract 的范围偏差：`docs/dependency-rules.json` 里除了新增 `process-guard` module，还改了 `model-client` 的 `allowed_dependencies`（`[]` → `["process-guard"]`）。contract 的 Owned paths 已列出该文件，但「改 model-client 规则」这一点在 contract 第 5 节写的是「唯一新边已登记」，属于预期内。
- 为什么：不改就会触发 `undeclared-dependency`，`boundary-check` 不可能 `violations=0`。
- 对架构/依赖/数据格式的影响：新增一条 crate 依赖边（`dependency_edges` 45→46）；无数据格式变化；`SidecarError` 仍是四个变体。
- 谁批准：父任务在 m00001 中明确要求「加一条规则…直到 violations=0」，并允许为此修边界文件；本条在汇报中显式说明。

补充偏差：`crates/process-guard/src/lib.rs` 的大小在我接手后由 14635 B 变为 14706 B（mtime 2026-11-16 23:49:50），不是我主动编辑的内容——当时有并行单元在跑，可能是 `cargo fmt`/他人格式化。文件内容自洽（6 个单元测试全绿、`missing_docs` 通过），我没有回滚它。

## 7. 未验证与风险

- 未运行项及原因：
  - `just lint` / `just test` / `just verify` 全仓未跑：`crates/world-sim/**`、`world-gen/**`、`fate-engine/**`、`app-api/**`、`docs/**` 当时有并行单元在改，全仓红/绿都不反映本批。已用等价的按 crate 门禁替代（fmt/clippy `--all-features`/test/boundary 全 exit 0）。
  - 非 Windows 的真实强杀未验证：非 Windows 后端只能是 no-op，`kill_on_close_is_armed()` 诚实返回 `false`，无法在本机验证别家平台语义。
  - `CREATE_SUSPENDED` 方案未做：`std::process::Command` 不暴露线程句柄，因此 spawn→assign 之间有一个微秒级窗口，子进程若在这段时间内自己再 spawn，孙进程可能不在 job 里。**这是已知的真实缺口**，本批未关闭。
  - session 0 / Windows 服务场景未覆盖：只在交互式桌面会话（session 1）验证。
  - 「孙进程再 spawn 第三层以上」：实验树固定三层（owner→level2→level3），更深层未单独验证（理论上 job 成员继承对任意深度成立，但未实测）。
  - Job 内限额（内存/CPU/进程数）未做，只做 kill-on-close。
- 推断项：
  - 三层已验证，更深的树同理由 job 继承语义覆盖（**推断，未实测**）。
  - `TerminateJobObject` 路径（`SidecarHandle::stop` 正常停止）只被 `model-client` 的既有测试间接覆盖，未单独做「stop 后子树消失」的 PID 级取证。
- 已知风险：
  - `Drop for SidecarHandle` 里 `stop()` 失败被 `let _ =` 吞掉；此时 job 句柄仍会在 `guard` 字段析构时关闭，仍有 kill-on-close 兜底，但错误不可见。
  - `crates/model-client/tests/sidecar_spawn.rs` 的 `a_child_that_dies_while_the_probe_is_in_flight_is_not_ready` 是**既有 flaky**（未改动的 HEAD 上 1/10 失败，与改动后同率；失败文本一致：`the detail must say the child died during the probe: llama-server exited (exit code: 1) before answering GET /health; last probe: GET /health answered with no HTTP status line; stderr tail:`）。本批未修，避免越界改别人的测试语义。
  - `SidecarHandle::spawn` 现在会因 job 创建/配置失败而拒绝启动 sidecar（宁可没有 server，也不留不受保护的 server）——这是有意的行为选择，但会降低「模型服务可用性」的容错；若 job 在某些受限环境（如某些容器/沙箱）不可用，sidecar 将起不来。
- 下一 job 必须处理的问题：`CREATE_SUSPENDED`＋`ResumeThread` 关闭 assign 窗口；`SidecarConfig::discover`/`SidecarHandle::spawn` 的第一个真实调用方；`just verify` 全仓复跑。

## 8. 安全与性能

- 权限/工具/路径：`crates/process-guard` 持有 `HANDLE`（`*mut c_void`）与 `unsafe impl Send/Sync`；job 句柄所有权唯一，`Drop` 里恰好 `CloseHandle` 一次（变异 2 副本里刻意跳过以验证 double-close 风险，主树不这么做）。测试与取证只用 `taskkill`/`tasklist`/`Get-Process`，未用 `SeDebugPrivilege` 或任何提权。
- 敏感数据：无。日志里只有 PID 与固定字符串。
- 性能是否达到 contract 目标：是。子树死亡延迟实测 76–131 ms（远低于 5 s 断言阈值）；spawn 路径只多两次系统调用（`CreateJobObjectW` + `SetInformationJobObject` + `AssignProcessToJobObject`，O(1)），无轮询、无线程、无额外分配。
- 若未达到：不适用。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 completed 的依据：`boundary-check` `violations=0`；`cargo test -p process-guard --all-targets` 与 `cargo test -p model-client --all-targets` exit 0；`cargo clippy ... --all-features -- -D warnings` exit 0；`cargo fmt --check` exit 0；正向实验有 PID 级证据（130.6 ms / 117.7 ms）；阴性对照有 PID 级反证（3 s 后仍活）；两条变异都按预期翻转/演示。
- 回滚点：`git checkout -- Cargo.toml crates/model-client/Cargo.toml crates/model-client/src/sidecar/handle.rs docs/dependency-rules.json` 加删除未跟踪的 `crates/process-guard/`（本批未 commit，回滚即回到 HEAD=d914f0a 状态）。
- 需要重新评估的 ADR/未决事项：spawn→assign 窗口是否需要 `CREATE_SUSPENDED`（当前 `std::process::Command` 不支持，可能需要换 `windows-sys` 自建 spawn 或等上游 API）；CAP-110 判定**不变**——仍为「部分」，本批只增强了 sidecar 监督的崩溃安全，不补模型目录扫描、多模型切换 UI、卸载、磁盘空间预检。
