# quality-gate-cleanup 进度

> 开始：2026-12-02，基线 `39fabf4`，审计开始时工作区干净。
> 本文随每项完成更新；命令的完整退出码、关键输出与环境写在 `verification.md`。

## 当前状态

- 阶段：completed（代码与文档修改已完成；完整 `just verify` 被本机沙箱的 1 条环境白名单测试阻断，已按仓库文档的 4 条跳过参数验证全量 Rust 测试）
- 已完成：只读审计（前端 6 页 / 世界页 7 分区 / 后端 15 crate / 53 系统 / 44 IPC；CAP 5-97-5；D1 63 的构成）
- 已修复红项：`pnpm -r test` 在 `packages/contracts` 冻结类型测试失败（生成 117 / 冻结 109，缺 8 个类型）
- 已修正漂移：IPC 43/40 → 44、系统 48 → 53、世界分区 6 → 7（含地图）、世界页语义组 4 → 5、README 四面板/18 个冻结类型旧表述
- 已删除死代码：`crates/world-sim/src/politics/dynasty.rs` 的 `_being_at`，并移除因此不再使用的 `id_at` 导入
- 本轮不改变世界行为；不实现 Agent 规划、5 个未交付 CAP、E15、57 个宇宙层 D1

## 任务清单

- [x] P0-1 对齐 `FROZEN_EXPORTED_TYPES` 与生成契约，contracts 测试 30/30
- [x] P0-2 统一 IPC 计数：`docs/status.json`/README/AGENTS/HANDOVER/docs/07/宿主注释 = 44
- [x] P0-3 统一系统计数：`systems/mod.rs` 注释 = 53；性能注释同步
- [x] P0-4 校正世界页 IA：文档与代码 = 7 个分区（含地图），语义组注释同步为 5 组
- [x] P0-5 删除 `_being_at` 死函数及其遗留导入
- [x] P1-1 新增 `docs/20-current-implementation-map.md`（前端/后端 as-built 地图 + 目标 IA 映射）
- [x] P1-2 给 `doc-status-check` 增加源码计数交叉校验，防止 43/44、48/53 再漂
- [x] P1-3 标注 `docs/17` 为历史审计并指向当前地图
- [x] P2-1 重跑 contracts/studio 测试、typecheck、doc-status、fmt、world-sim check；运行 `just verify` 并记录宿主环境阻断，按 4 条跳过参数验证全量 Rust 测试
- [x] P2-2 写 `verification.md`，记录实测/未验证/偏差

## 证据日志

### 2026-12-02 开工前

- 审计基线：`39fabf4`；`git status --short` 无输出。
- `pnpm -r test`：exit 1；`packages/contracts` 1 failed / 29 passed（30）；缺 `CityRow`、`CitySkyRow`、`ClinicRow`、`HealthAgeBand`、`HealthView`、`SkyMoonRow`、`SkyTermRow`、`SkyViewDto`。
- `pnpm --filter studio test`：86 files / 1,299 passed，48.5 秒。
- `pnpm -r lint`：exit 0，2.7 秒。
- `cargo fmt --all --check`：exit 0，7.1 秒。
- `python tools/dev/ui-class-check.py`：0 orphans / 0 dead blocks。
- `ruff check services/training`：All checks passed。
- `just check-doc-status`：PASS（52 checks / 7 files），但没抓住上述计数漂移。
- `cargo clippy` / 部分 cargo 测试：受 `ring`/`libsqlite3-sys` 的 cc-rs 构建环境阻塞，未作为代码结论。

### 2026-12-02 修改后

- `pnpm -r test`：exit 0，49.34 秒；contracts 30/30，studio 86 files / 1,299 tests。
- `pnpm -r lint`：exit 0；contracts 与 studio 的 `tsc --noEmit` 均 Done。
- `cargo fmt --all --check`：exit 0。
- `node tools/dev/doc-status-check/main.mjs`：exit 0，`PASS (67 checks across 8 files; baseline R84, updated 2026-12-02)`。
- `just check-generated`：exit 0，47.9 秒；`contracts-gen` 写出 `.tmp/generated` 后与提交物无 diff。
- `just check-boundaries`：exit 0；28 modules / 25 packages / 0 violations。
- `cargo check -p world-sim --lib`：使用仓库内新 target 后 exit 0，6.3 秒，无 warning；默认 `D:\hearth-target` 因 cc-rs 复制/硬链接 `sqlite3.o` 失败曾 exit 101，属构建缓存环境问题。
- `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1`：exit 0，624.4 秒；208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered。
- `just test-python`：exit 0，33.19 秒；704 passed / 1 skipped。
- `just verify`：两次 exit 1（215.7 秒 / 159.9 秒）；都在 `mcp-client` 的 `the_child_receives_only_the_variables_the_spec_names` 失败，子进程环境多出本机沙箱注入的 `SBOX_SHARED_DATA_NAME`。第二次先在启动 `just verify` 的子进程里移除该变量，测试仍收到它，确认是宿主创建进程时重新注入；此前 setup-check、生成物、仓库地图、文档状态、边界、资产、内核向量、世界金样、lint 均通过。该测试是 `AGENTS.md` §4.1 已列出的本机 4 条跳过之一，不是本批回归。

## 后续（不在本批）

- Agent 聊天/规划 IPC：`PlaceholderPlanner` 仍是占位；`AgentDock` 只有 AI 状态与审批。
- 5 个未交付 CAP：`CAP-007`、`CAP-019`、`CAP-045`、`CAP-098`、`CAP-117`。
- 世界层 `S6-E15`/`S7-E15` 的跨尺度不确定性；57 个宇宙层 D1 backlog。
- Training/Settings/Import 独立页面与产品 IA 取舍。
- 大文件维护热点：`apps/studio/src-tauri/src/lib.rs`、`crates/world-sim/src/applier.rs`、`crates/app-api/src/workspace.rs`。
