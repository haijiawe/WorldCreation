# toolchain-upgrade 契约

## 1. 身份与状态

- job_id：`toolchain-upgrade`
- 状态：completed
- 开始日期：2026-12-02
- 依赖 job：`quality-gate-cleanup`（已提交 `1ab3199`）
- 是否可与其他 job 并行：no；工具链影响全仓门禁

## 2. 目标

把仓库声明的语言运行时/工具链从旧版本升到当前本机可用的稳定版本，并验证现有世界行为、生成物和门禁不被改变：

- Rust：`1.96.0` → `1.100.1`（`rust-toolchain.toml`、workspace `rust-version`）
- Node：`>=22 <25` → `>=26 <27`（`package.json` engines；本机 Node 26.14.0）
- Python：`>=3.11` → `>=3.15`（`services/training/pyproject.toml`；本机 Python 3.15.2）

### 非目标

- 不升级 Rust/Node/Python 之外的依赖大版本；`pnpm@9.15.0`、TypeScript `7.0.2` 保持现有 pin。
- 不改世界行为、schema、快照、RNG、tick 顺序、命令裁决。
- 不改生成物；若生成物因工具链变化而变，停止并单独评估。
- 不修改 `jobs/JOB-*`、`docs/archive` 里的历史测量数字；那些是当时工具链的真实记录。

## 3. 范围与所有权

### Owned paths

```text
rust-toolchain.toml
Cargo.toml
apps/studio/src-tauri/Cargo.toml
package.json
services/training/pyproject.toml
justfile
AGENTS.md
HANDOVER.md
docs/14-execution-spec-v2.md
tools/dev/contracts-gen/src/main.rs
jobs/toolchain-upgrade/**
```

### Forbidden paths

```text
crates/** 的领域行为与测试断言
apps/studio/src/** 的页面行为
packages/contracts/src/generated/**
tests/world-golden/**、tests/kernel-vectors/**
```

## 4. 验收

- `rustc --version` / `cargo --version` = `1.100.1`；`node --version` = `26.14.0`；`python --version` = `3.15.2`（测试时显式把对应目录放到 PATH 前）。
- `cargo fmt --all --check`、`cargo check -p world-sim --lib` 通过。
- `cargo clippy --all-targets --all-features -- -D warnings` 通过；新工具链新增 lint 若合理，按原因修代码，不改弱断言。
- 全量 Rust 测试按 `AGENTS.md` §4.1 的 4 条宿主环境跳过参数运行，结果不低于 `208 段 / 4,241 passed / 0 failed`。
- `pnpm -r test`、`pnpm -r lint` 在 Node 26 下通过。
- `just test-python` 在 Python 3.15 下通过。
- `just check-generated`、`just check-boundaries`、`just check-doc-status` 通过；`git diff --check` 无空白错误。
- 不改世界 golden/内核向量；若它们的输出变化，记录为阻断，不直接重钉。

## 5. 回滚

按本契约 owned paths 逐项回退到提交 `1ab3199`；不涉及存档/世界数据迁移。Rust 工具链可回退 `rust-toolchain.toml` 的 channel，Node/Python 只改声明文件，回退不需要重装。

## 6. 风险

- Rust 1.100 的 clippy 可能新增 lint；以真实报错为准修，不关规则。
- Node 26 与 `pnpm@9.15.0` 可能存在兼容性警告；先验证，必要时只升级 pnpm 的兼容版本，不扩大范围。
- Python 3.15 可能改变 pytest/ruff 行为；训练侧测试必须实跑。
- 本机沙箱的 `SBOX_SHARED_DATA_NAME` 仍会让裸 `just verify` 在 `mcp-client` 环境测试处失败；按既有 §4.1 记录，不修改测试断言。
