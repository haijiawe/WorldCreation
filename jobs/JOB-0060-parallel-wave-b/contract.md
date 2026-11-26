# JOB-0060 · 并行波 B：三个「后端写完了但没有调用者」的缺口

| 项 | 值 |
| --- | --- |
| 状态 | in progress |
| 能力判定 | partial（三条 CAP 各自只补它缺的那一段，见 §5） |
| 起始提交 | `751d3e5`（JOB-0059 绑定） |
| 回滚点 | `751d3e5` |
| 批次 | 2026-11-20 派发，三路并行 |

## 1. 为什么这三件事一批做

`docs/11-open-work.md` 的波 B。三件的共同点不是「都属于某层」，而是**它们要接的东西都已经写完了，只是没人调用**：

- `crates/app-api/src/views/**`（JOB-0059 落地，12 文件、26 条测试）至今**没有任何调用者**——它不是模块私有，是真的没人 import。
- `crates/process-guard` 的 `spawn_with_flags` 是 JOB-0059 新加的 API，而 sidecar 还在用 `Command::spawn`。
- `services/training` 的 `progress` 与 `eval` 是自述的两个占位：`cli.py:570` 印的是 `EVAL PLAN (placeholder: this slice evaluates nothing)`。

**并行的判据是构建依赖，不只是文件不重叠。** 上一轮把 `process-guard` 交给一个单元修改、同时让两个依赖它的单元跑门禁，那两个单元白等了十分钟并报 BLOCKED。这一波三个单元落在互不依赖的树上：`app-api` → `model-client` → `process-guard` 是单向下游链，而 `services/training` 与 Rust 树零交集。

## 2. 单元

| 单元 | 写作用域 | 交付 | 归属 CAP |
| --- | --- | --- | --- |
| B1 `views-ipc` | `crates/app-api/src/{workspace.rs,views/mod.rs}`、`apps/studio/src-tauri/**`、`tools/dev/contracts-gen/**`、`packages/contracts/src/**` | 五层读模型经 `Workspace` 命令与宿主命令可达；契约再生成；两处冻结清单同步 | CAP-028/030/065…071 的可达性 |
| B2 `sidecar-flags` | `crates/model-client/**` | sidecar 进 kill-on-close job；`CREATE_NO_WINDOW` 仍然抵达 creator | CAP-055 |
| B3 `training-progress` | `services/training/**` | `progress` 测真实产物；`eval` 从占位变实测 | CAP-109/110 |

## 3. 不可违反的不变量

1. **`Workspace` 不暴露 `&mut WorldState`。** 世界活在自己的线程里，跨线程只能走 `Command` 变体 + `mpsc` 回复。任何「加个 getter 让宿主直接读状态」的做法都是把 `docs/01` 的线程边界拆掉。
2. **契约是生成物。** `packages/contracts/src/generated/bindings.ts` 由 `contracts-gen` 生成；手写契约类型、或只改生成物不改 `FROZEN_EXPORTED_TYPES`（`tools/dev/contracts-gen/src/main.rs:645`）与 `packages/contracts/src/contract.test.ts` 其中之一，都算未完成。
3. **`CREATE_NO_WINDOW` 不得丢失。** `std::process::CommandExt::creation_flags` 是 `self.flags = flags`（覆盖、无 getter），先设后交就只能靠传参，不能靠再设一次。
4. **guard 必须活过 child。** job object 关掉就等于失去 kill-on-close；如果现在的结构放不下 guard，改结构，不要让它当场被 drop。
5. **不可计算的数字缺席，不写零。** 这条是 `evalmetrics.py:30` 已确立的仓库约定，本轮所有新指标沿用。
6. **不删测试、不放宽断言来换绿。** 旧测试如果断言的是占位行为，改成断言新行为并在报告里点名。

## 4. 本 job 不做的事

- 不做 Studio 面板（B1 只把数据送到宿主命令为止，UI 是波 C 的 C1）。
- 不做 `agent.sqlite` 归属、不做审批面板（波 C 的 C3）。
- 不动 `SchemaVersion`、不动金样、不动 `tests/population/baseline.json`。
- 不改 `crates/process-guard` 的公开 API（它是 JOB-0059 冻结的；缺什么就报，不要加）。
- 不跑整仓门禁（那是我在安静树上做的事），不提交。

## 5. 能力账预期的变化

三条都是 **partial → partial**：本 job 补的是「可达性」，不是能力本身。`docs/06` §1.1 的现状列在这一批**不上调**，只把证据补进对应行的缺口列——真正的上调要等 UI 面板（波 C）与真实端到端取证。

## 6. 验收命令（主理人在安静树上跑）

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e          # 首跑 stale → just test-e2e-rebuild
```

外加：`cap-ledger.py` 与 `docs06-colcheck.py` 的输出与基线一致（除非本 job 有意改了账本）。
