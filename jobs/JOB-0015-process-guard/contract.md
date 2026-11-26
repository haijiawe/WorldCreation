# JOB-0015-process-guard 契约

## 1. 身份与状态

- job_id：JOB-0015
- 状态：completed
- owner：u-winjob2（接续此前未完成的执行者；`crates/process-guard/**`、`crates/model-client/**`、`docs/dependency-rules.json` 在 2026-11-16 23:46 后由本单元独占）
- 开始日期：2026-11-16
- 依赖 job / 外部决策：JOB-0005（model-sidecar 的 `SidecarConfig::discover` / `SidecarHandle::spawn` 是本批唯一接入点）；ADR 层没有新的未决事项
- 是否可与其他 job 并行：yes；原因：本批只碰 `crates/process-guard/**`、`crates/model-client/**`（两个文件）、workspace `members` 一行、`docs/dependency-rules.json` 两条规则，全部与并行单元的文件集合不相交
- 并行时不会触碰的其他 owned paths：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-gen/**`、`crates/fate-engine/**`、`crates/app-api/**`、`apps/studio/**`、`assets/**`

## 2. 目标

让「自己的进程被杀掉时，它启动的子进程树不会活下来」成为**可证明**的系统性质：一个 Windows Job Object（`KILL_ON_JOB_CLOSE`）兜住 sidecar 的子进程树，owner 进程哪怕被 `taskkill /F` 强杀（不执行任何 Rust 析构），内核也会替它关闭 job 句柄并杀光成员进程；同时用阴性对照证明「树活着」不是巧合，用两条变异证明这条性质真的来自 job object 与那个标志位。

### 对应 capability

- `CAP-110`：模型扫描、选择、切换、卸载、健康 —— 本批只增强其中「sidecar 监督」的失败面（owner 崩溃不再留下孤儿推理进程），不新增扫描/切换/卸载/磁盘预检能力。
- `CAP-111`：模型下载、校验、更新 —— 不涉及。

### 非目标

- 本批明确不做什么：
  - 不给 `SidecarConfig::discover` / `SidecarHandle::spawn` 增加调用方（已知当前无调用方，接入 UI/命令属于后续 job）。
  - 不做 `CREATE_SUSPENDED` + assign + resume 来彻底关闭「spawn 到 assign 之间孙进程逃逸」的窗口（`std::process::Command` 不暴露线程句柄）；该窗口登记为未验证项。
  - 不覆盖非 Windows 平台的真实强杀（非 Windows 后端只能是诚实的 no-op）。
  - 不做 job 内的限额（内存/CPU/进程数），只做 kill-on-close。
- 不属于本批但发现的问题记录位置：`jobs/JOB-0015-process-guard/verification.md` 第 7 节（未验证与风险）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/process-guard/**
crates/model-client/Cargo.toml
crates/model-client/src/sidecar/handle.rs
Cargo.toml                      # 仅 [workspace] members 一行
docs/dependency-rules.json      # 仅本模块条目与 model-client 的 allowed_dependencies
jobs/JOB-0015-process-guard/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/**
crates/world-domain/**
crates/world-gen/**
crates/fate-engine/**
crates/app-api/**
apps/studio/**
assets/**
docs/**                          # 除 dependency-rules.json 外一律不动（含 06-feature-matrix.md）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 说明：`SidecarHandle::stop` 的**行为**扩大为「先杀子进程，再清空它所在的 job」，即停止 sidecar 时它启动的进程树一并结束；这不改变任何线上格式、不改变枚举变体（`SidecarError` 仍为四个变体），没有迁移与串行要求。

## 4. 输入与约束

- 必读文档：`docs/06-feature-matrix.md`（CAP-110）、`jobs/JOB-0005-model-sidecar/**`、`lib.rs` 顶部模块文档（含「为什么 unsafe 集中在一个 crate」与「spawn→assign 窗口」）
- 相关 ADR：无新增
- 当前数据/快照版本：不涉及
- 不可违反的不变量：
  - `model-client` 的 `#![forbid(unsafe_code)]` 必须保持——FFI 全部留在 `process-guard`。
  - `process-guard` 必须是全仓唯一允许 `unsafe` 的 crate，且每个 `unsafe` 块带 `// SAFETY:`。
  - 非 Windows / `force-noop-backend` 下不得假装提供保护（`kill_on_close_is_armed()` 必须回答 `false`）。
  - 不得为「让测试变绿」而放宽断言；阴性对照（无 job 时树必须存活）不能省。
- 未决事项及采用的默认：spawn→assign 之间的逃逸窗口——默认接受并登记为未验证项，而不是假装没有。
- 安全能力：`unsafe` 仅 4 处，全部 Windows FFI；无网络、无文件写入、无 `unsafe impl` 之外的所有权技巧（`Send`/`Sync` 由 HANDLE 独占所有权支撑）。
- 禁止引入的依赖/技术：`process-guard` 不引入 `tokio`/`reqwest`/`tauri`/`rusqlite`/`react`（边界规则已声明），只依赖 `windows-sys`（target 限定）

## 5. 设计摘要

- 模块与依赖边：新增 workspace member `crates/process-guard`；`model-client → process-guard`（唯一新边，边界规则已登记 46 条边）。
- 状态写者：无世界状态。job 句柄的生命周期 = `SidecarHandle` 的生命周期。
- 新命令/事件/proposal：无
- 失败与降级：
  - `ProcessGuard::new()` / `attach()` 失败 → `SidecarHandle::spawn` 把刚 spawn 的子进程杀掉并返回 `SidecarError::Spawn`，**不留一个不受保护的 server**。
  - `stop()` 清空 job 失败 → 也是 `SidecarError::Spawn`（枚举冻结在四变体，注释写明这是契约决定）。
  - 非 Windows：一切 `Ok`，但 `kill_on_close_is_armed()` 恒 `false`，`PLATFORM_GUARDS_ON_CLOSE` 恒 `false`。
- 性能规模与最坏输入：OpenProcess/CreateJobObject 各一次 O(1)；没有轮询、没有线程、没有额外内存分配；总代价是 spawn 路径上两次系统调用。
- 回滚方案：删掉 `members` 一行 + `docs/dependency-rules.json` 两条规则 + `crates/process-guard/`，并把 `handle.rs` 的 `guard` 字段与 `terminate_tree()` 调用还原；与 `git checkout -- crates/model-client Cargo.toml docs/dependency-rules.json` 等价（本批无 commit）。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `tests/process_tree.rs::killing_the_owner_takes_the_whole_guarded_tree_down` | 三层树（owner→level2→level3）在 job 内；`taskkill /F /PID owner`（不带 `/T`）后 level2/level3 在 **5 s 内**消失（实测 130.6 ms / 117.7 ms） | owner 被强杀 = 内核关闭 job → 子树必死 | 通过（实测见 verification 第 3 节） |
| `tests/process_tree.rs::without_a_job_the_tree_outlives_its_owner` | 同一实验**不**建 job：杀 owner 后 level2/level3 3 s 后仍 `RUNNING` | 阴性对照：树存活证明上面的「必死」不是巧合 | 通过（level2/level3 均 still running） |
| `tests/process_tree.rs::with_the_flag_absent_the_tree_survives_its_owner`（`--features mutation-no-kill-on-close`） | `ARMED=false` + `ATTACHED=true`；杀 owner 后 level2/level3 仍活 | 去掉 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` → 阳性实验翻转为阴性 | 通过（变异 1：`armed=false attached=true`，level2/level3 still running 3 s） |
| `tests/process_tree.rs::closing_the_job_handle_early_kills_the_tree_but_not_its_owner` | 提前关句柄：owner 仍 `RUNNING`，level2/level3 在 ~100 ms 内消失 | 关句柄这件事本身就是杀子树的原因 | 通过（变异 2 用私有副本复现同一机制） |
| `tests/platform_contract.rs::the_noop_backend_accepts_the_child_and_protects_nothing` | no-op 后端：`attach` 成功但 `kill_on_close_is_armed() == false`，杀 owner 后子树存活 | 不得假装保护 | 通过（`force-noop-backend` 构建下 2 个测试通过） |
| `crates/model-client/src/sidecar/handle.rs`（spawn） | spawn 成功后立刻 assign；assign 失败 → 杀子进程 + `SidecarError::Spawn` | 不接受「不受保护的 server」 | `cargo test -p model-client --all-targets` 通过 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`killing_the_owner_takes_the_whole_guarded_tree_down`（三层树，5 s 内死）
- 边界/失败：无 job 的阴性对照；`--close-job-early`；`force-noop-backend` 下不假装；`mutation-no-kill-on-close` 下必须翻转
- 确定性/golden：不涉及世界确定性；同一实验重复多次结果一致（3 次基线实验 + 多轮 A/B 运行）
- 回放/存档：不涉及
- 权限/安全：`kill_on_close_is_armed()` 反映内核真实状态（`QueryInformationJobObject` 读回 LimitFlags，而不是回显常量）
- UI/E2E：不涉及
- 性能（如有）：子树死亡延迟（实测 76–131 ms 量级），无退化为 5 s 超时

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just lint
just test
（本批额外命令：cargo test -p process-guard --all-targets --features mutation-no-kill-on-close）
```

每项必须记录真实退出码；不能只写「全绿」。

### 完成定义

- 对应 CAP 有真实入口和证据：CAP-110 的 sidecar 监督多了一条可证明的崩溃安全性质；CAP-110 仍为「部分」（本批不补扫描/切换/卸载/磁盘预检）。
- 无越界依赖，生成物无 diff：`boundary-check` → `violations=0`（`dependency_edges=46`）。
- 涉及状态时 golden/replay/round-trip 通过：不涉及。
- 涉及 AI 时离线和坏输出不会阻塞 tick：`SidecarHandle` 无调用方，本批不改变 tick 路径。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job：spawn→assign 窗口、session 0、第三层以上、非 Windows。

## 7. 风险与恢复

- 主要风险：job 句柄若在 spawn 之后被提前关闭，会立刻杀掉整个子树（变异 2 已演示）——这就是为什么 `guard` 字段与 `SidecarHandle` 同寿命，`stop()` 里 `terminate_tree()` 排在子进程被 reap 之后。
- 失败检测：`kill_on_close_is_armed()` 用 `QueryInformationJobObject` 读回 `JOBOBJECT_BASIC_LIMIT_INFORMATION.LimitFlags`，能暴露「配置没生效」；变异 1 的失败消息同时打印 `armed=false`，不会把「恰好自己退了」误读成通过。
- 回滚步骤：见第 5 节回滚方案。
- 备份/数据恢复：无数据写入。
- 需要人工确认的门：无（不触碰用户可见行为；`SidecarHandle` 当前无调用方）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crates/process-guard` 的 `ProcessGuard::{new, attach, terminate_tree, kill_on_close_is_armed}` 与 `PLATFORM_GUARDS_ON_CLOSE`（供任何「必须随 owner 一起死」的外部件复用）；`SidecarHandle` 已经自动受保护，接入方不需要额外调用。
- 下一 job 入口：给 `SidecarConfig::discover` / `SidecarHandle::spawn` 接第一个调用方（CAP-110 的扫描/切换/卸载），以及 `CREATE_SUSPENDED` 版本的 spawn 以关闭 assign 窗口。
- 若阻塞：不适用（completed）。
