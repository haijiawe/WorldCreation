# toolchain-upgrade 验证

- 日期：2026-12-02
- 环境：Windows 11（NT 10.0），PowerShell 7.6.4，`x86_64-pc-windows-msvc`
- 实际工具链：Rust `1.100.1`（`20ddd0171 2026-11-25` / cargo `3acc79c0c 2026-11-05`）、Node `26.14.0`、Python `3.15.2`
- Rust target：`C:\Users\MSUser\AppData\Local\wc-target-1100`（原因见 §4.1）
- 起始提交：`1ab3199 quality-gate-cleanup: 修复契约门禁并统一实现计数`

## 1. 实测

### 1.1 版本与编译

| 检查 | 结果 | 证据 |
|---|---|---|
| `rustc --version` / `cargo --version` | exit 0；`rustc 1.100.1`、`cargo 1.100.1` | 由 `rust-toolchain.toml` 覆盖；`rustup show active-toolchain` 为 `1.100.1-x86_64-pc-windows-msvc` |
| `cargo fmt --all --check` | exit 0，无 diff | Rust 1.100.1 |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0，无 warning | 修完 §4.2 的 9 条新 lint 与 4 处依赖声明后；最终复跑 49.86 s |
| `cargo check -p world-domain` | exit 0 | 首次在 C 盘 target 上验证 proc-macro2 / thiserror 构建脚本可执行 |

### 1.2 Rust 全量测试

命令（按 `AGENTS.md` §4.1 跳过 4 条本机宿主环境测试）：

```powershell
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- `
  --skip the_child_receives_only_the_variables_the_spec_names `
  --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours `
  --skip spawn_passes_a_model_path_with_a_space_as_one_argument `
  --skip drop_stops_the_child_without_a_panic --test-threads=1
```

结果：**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**，exit 0；与升级前基线逐项相同。日志 `.tmp/test-1100-final.log`（最终代码状态复跑）。

### 1.3 人口门禁

`just test-population`：exit 0，`test-population: 1,671.4 s wall`；10 个测试段合计 **21 passed / 0 failed**，其中基线段 **8 passed**。六条臂的 `state_hash` 均输出 `provenance: measured hash is BIT-IDENTICAL to the recorded hash`，没有重钉基线。日志 `.tmp/test-population-1100.log`。

### 1.4 前端（Node 26.14.0）

| 检查 | 结果 |
|---|---|
| `pnpm -r test` | exit 0；contracts `30 passed`（1 文件）；studio `86 files / 1,299 tests passed` |
| `pnpm -r lint` | exit 0；contracts / studio 的 `tsc --noEmit` 均 Done |
| `pnpm exec node -v` | `v26.14.0`，确认 pnpm 脚本跑在新 Node 上 |

日志 `.tmp/pnpm-test-26.log`、`.tmp/pnpm-lint-26.log`。

### 1.5 Python（3.15.2）

| 检查 | 结果 |
|---|---|
| `D:\Dev\Python315\python.exe -m pytest tests -q --basetemp=../../.tmp/pytest-base-315` | exit 0；**704 passed / 1 skipped**（22.61 s） |
| `D:\Dev\Python315\python.exe -m ruff check services/training --select E4,E7,E9,F` | exit 0；`All checks passed!` |

### 1.6 其余门禁

| 命令 | 结果 |
|---|---|
| `just setup-check`（PATH 前置换 Node 26 / Python 3.15） | `setup-check: OK`，打印 cargo 1.100.1 / node 26.14.0 / python 3.15.2 / ruff 0.16.10 |
| `just check-generated` | `check-generated: OK` |
| `just check-repo-map` | `check-repo-map: OK (164 行, 与生成器字节一致)`；`docs/agent-map.md` 因 `world-ai` 依赖边变化重新生成 |
| `just check-doc-status` | `PASS (67 checks across 8 files; baseline R84, updated 2026-12-02)` |
| `just check-boundaries` | `OK modules=28 ... dependency_edges=55 ... violations=0` |
| `just check-assets` | `OK ... dataset_version=1 listed_files=15 ... violations=0` |
| `just kernel-vectors` | `OK ... 50 vectors` |
| `just world-golden` | `OK ... 234 vectors, 33 archetype/seed worlds` |
| `git diff --check` | exit 0，无空白错误 |

## 2. 版本落点

| 文件 | 变更 |
|---|---|
| `rust-toolchain.toml` | `1.96.0` → `1.100.1` |
| `Cargo.toml` | `rust-version = "1.96"` → `"1.100"` |
| `apps/studio/src-tauri/Cargo.toml` | `rust-version = "1.96"` → `"1.100"` |
| `package.json` | `engines.node: ">=22 <25"` → `">=26 <27"` |
| `services/training/pyproject.toml` | `requires-python: ">=3.11"` → `">=3.15"` |
| `justfile` | `setup-check` 的 Rust pin 断言同步到 `1.100.1` |
| `HANDOVER.md` | 工具链行同步 Rust / Node / Python 声明 |
| `AGENTS.md` §4.2 | 本机 Node 说明改为 26（并保留“沙箱默认 PATH 可能是 22”的提醒） |
| `docs/14-execution-spec-v2.md` | 环境说明改为 1.100.1 + Node 26 + Python 3.15，并写明 `SBOX_SHARED_DATA_NAME` 仍阻断裸 `just verify` |
| `tools/dev/contracts-gen/src/main.rs` | 注释中的 pinned Rust 版本同步 1.100 |

## 3. 推断

- Rust 1.100.1 与 1.96.0 在本仓的确定性行为一致：全量测试计数、kernel vectors、world golden、六条人口臂的 `state_hash` 全部逐位相同。这是实测覆盖范围内的结论，不是对所有输入的形式证明。
- Node 26.14.0 运行现有 pnpm 9.15.0 工作区未发现兼容性问题；只证明本机 Windows 的现有脚本与测试，不证明其他 pnpm 版本或平台。
- Python 3.15.2 下 pytest/ruff 行为与升级前一致；只覆盖 `services/training` 的现有测试与收窄 lint 集。

## 4. 偏差、未验证与剩余风险

### 4.1 `D:\hearth-target` 的构建脚本清理失败（环境）

Rust 1.100.1 下，`proc-macro2 1.0.107` / `thiserror 2.0.21` 的构建脚本在 `D:\hearth-target`（以及新建的 `D:\hearth-target-1100`）清理 `out\probe` 时稳定报 `os error 145 目录不是空的`；`--jobs 1` 仍复现。换到 `C:\Users\MSUser\AppData\Local\wc-target-1100` 后同一份源码、同一工具链构建正常。已确认不是本批代码问题，所有 Rust 门禁改用 C 盘 target。未定位根因（最可能是该盘的文件系统/安全软件过滤），因此**不能声称 D 盘 target 可用**。

### 4.2 为通过新 lint 修改的代码与依赖

Rust 1.100 的 `clippy::chunks_exact_to_as_chunks` / `clippy::needless_range_loop` 与 Cargo 1.100 的 `unused_dependencies` 暴露了旧代码/旧声明；本批按原因修了 9 处切片/索引写法和 4 处依赖声明（`world-domain` 的 `serde_json` 移 dev、`mcp-client` 删 `thiserror`、`world-ai` 删 `world-math`、`agent-runtime` 保留冻结的 `model-client` 并 allow）。这些修改改变的是实现形态与 manifest，不改变世界行为；全量测试与人口 hashes 已证明现有行为未变。

### 4.3 裸 `just verify` 仍不可用

裸 `just verify` 会在 `mcp-client` 的 `the_child_receives_only_the_variables_the_spec_names` 处被本机沙箱注入的 `SBOX_SHARED_DATA_NAME` 阻断；该测试是 `AGENTS.md` §4.1 已列的 4 条宿主环境跳过之一。本批没有改弱该断言，而是按同一组 4 条跳过参数跑全量 Rust 测试。其余 `just verify` 子门禁已逐项单独跑过并通过。

### 4.4 未验证

- 未在 macOS / Linux 上验证任何工具链或测试。
- 未跑 `just test-e2e`（真实窗口 smoke）与安装包构建；本批未改 UI/Tauri 运行时，但 Node/Rust 工具链变化对真实窗口的端到端影响未实测。
- 未验证 Node 26 + `pnpm@9.15.0` 在其他机器/CI 上的行为；`packageManager` 仍钉 9.15.0，未升级 pnpm。
- 未验证 Rust 1.100.1 在 D 盘 target 上的一般可用性（见 §4.1）。

## 5. 结论

`toolchain-upgrade` 的版本落点、lint 适配、Rust 全量测试、人口门禁、前端测试与 lint、Python 测试与 lint、生成物/边界/资产/内核向量/世界金样/文档状态检查均通过。剩余阻断只有 `AGENTS.md` §4.1 已记录的本机沙箱环境问题，不是本批回归；D 盘 target 的构建脚本失败已用 C 盘 target 规避并记录为环境风险。
