# toolchain-upgrade 进度

## 2026-12-02

### 1. 版本盘点与落盘

| 项 | 升级前 | 升级后 | 落点 |
|---|---|---|---|
| Rust | `1.96.0` | `1.100.1` | `rust-toolchain.toml`、根 `Cargo.toml` 与 `apps/studio/src-tauri/Cargo.toml` 的 `rust-version = "1.100"` |
| Node | `>=22 <25` | `>=26 <27` | `package.json` `engines.node` |
| Python | `>=3.11` | `>=3.15` | `services/training/pyproject.toml` `requires-python` |

`pnpm@9.15.0`、TypeScript `7.0.2`、React `19.3.1` 保持现有 pin：它们已是当前可用的主版本或不属于语言运行时。`justfile` 的 Rust pin 断言同步到 `1.100.1`，`HANDOVER.md` 工具链行、`AGENTS.md` §4.2 的本机 Node 说明、`docs/14` 的环境说明同步更新。

### 2. 新工具链暴露的 lint 与依赖修正

Rust 1.100 的 clippy 新增了 `chunks_exact_to_as_chunks` 与若干 `needless_range_loop` 命中；按真实报错逐条修，不改弱断言：

- `world-domain/src/envelope.rs`：`chunks_exact(2)` → `as_chunks::<2>()`。
- `world-store/src/archive.rs`：`chunks_exact(20)` → `as_chunks::<20>()`。
- `agent-runtime/src/hash.rs`：`chunks_exact_mut(4)` → `as_chunks_mut::<4>()`。
- `agent-runtime/src/importer.rs`：UTF-16 双字节切分改 `as_chunks::<2>()`。
- `app-api/src/export/hash.rs`：SHA-256 的 64/4 字节切分改 `as_chunks`，保留原 remainder 语义。
- `fate-engine/src/yijing/change.rs`、`fate-engine/tests/ziwei.rs`、`world-sim/src/civil_water.rs`：按迭代器改写 `needless_range_loop`。

Cargo 1.100 的 `unused_dependencies` 暴露三处陈旧声明：

- `world-domain` 的 `serde_json` 只在测试里用，移到 `[dev-dependencies]`。
- `mcp-client` 的 `thiserror` 已无调用点，删除；对应注释同步删除。
- `world-ai` 的 `world-math` 无调用点，删除；`Cargo.lock` 与 `tests/population/Cargo.lock` 同步少一条边。
- `agent-runtime` 的 `model-client` 是 `dependency_freeze` 契约冻结的边界声明，不能删；在该 manifest 加 `[lints.cargo] unused_dependencies = "allow"` 并在注释说明原因。

`docs/agent-map.md` 因 `world-ai` 依赖边变化由 `just repo-map` 重新生成。

### 3. 本机环境绕行

- `<target-dir>` 上 Rust 1.100.1 的 `proc-macro2 1.0.107` / `thiserror 2.0.21` 构建脚本在清理 `out\probe` 时反复报 `os error 145 目录不是空的`，新建 `<target-dir>-1100` 与串行构建都复现；换到 `%USERPROFILE%\AppData\Local\wc-target-1100` 后构建正常。这是文件系统/沙箱环境问题，不是代码问题；本批 Rust 门禁均用 C 盘 target。
- 本机默认 `node` 仍是沙箱 22，默认 `python` 是 uv 3.13.18；跑 26/3.15 门禁时用 `cmd /c "set PATH=C:\Program Files\nodejs;...& ..."` 与显式 `C:\Tools\Python315\python.exe`，不把这两个旧默认值写进项目声明。
- `just verify` 的裸跑仍会在 `mcp-client` 的 `the_child_receives_only_the_variables_the_spec_names` 处被本机沙箱注入的 `SBOX_SHARED_DATA_NAME` 阻断；该测试是 `AGENTS.md` §4.1 已列的 4 条宿主环境跳过之一，本批按同一组 4 条跳过参数跑全量 Rust 测试。

### 4. 门禁结果

- Rust 全量测试：**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**，与升级前基线逐项相同。
- `just test-population`：exit 0，10 个测试段合计 **21 passed / 0 failed**（基线段 8 passed），六条臂的 `state_hash` 全部与记录逐位相同。
- 前端 Node 26：contracts 30/30、studio 86 files / 1,299 tests，`pnpm -r lint` 通过。
- Python 3.15：pytest **704 passed / 1 skipped**，ruff 通过。
- `cargo fmt --check`、`cargo clippy --all-targets --all-features -- -D warnings`、`setup-check`、`check-generated`、`check-repo-map`、`check-doc-status`、`check-boundaries`、`check-assets`、`kernel-vectors`、`world-golden` 均通过。

详细证据、环境偏差与未验证项见 `verification.md`。
