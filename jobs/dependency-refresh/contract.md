# dependency-refresh 契约

## 1. 身份与状态

- job_id：`dependency-refresh`
- 状态：completed
- owner：dev-agent
- 开始日期：2026-12-02
- 依赖 job / 外部决策：`jobs/toolchain-upgrade`（Rust 1.100.1 / Node 26 / Python 3.15，提交 `284263b`）
- 是否可与其他 job 并行：no；本批改根 manifest、锁文件与 Tauri 宿主，任何并行 job 都可能撞锁文件。
- 并行时不会触碰的其他 owned paths：无。

## 2. 目标

把剩余的语言周边依赖升到当前稳定版：pnpm `9.15.0 → 12.25.1`、前端 patch/minor、Tauri `2.12.5 → 2.13.0` 与 `tauri-build 2.7.4 → 2.8.0`，并让前端、Tauri 宿主、Rust 工作区与全部门禁保持通过。

### 对应 capability

- 无业务 `CAP-*`；本批只改工具链与依赖版本，不改产品能力、设计格或 D 级。

### 非目标

- 不升级到 Tauri 3 alpha。
- 不改 DTO、schema、RNG、tick 顺序、快照格式或 IPC 命令面。
- 不重写前端页面或 Tauri 命令行为。
- 不升级 Python 依赖：本机 pytest `9.2.0`、ruff `0.16.10` 已在 `pyproject.toml` 约束内且为当前可用版本。
- 既有历史 job 记录中的 pnpm/Tauri 版本是当时实测，不回改。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
package.json
pnpm-lock.yaml
pnpm-workspace.yaml
apps/studio/package.json
packages/contracts/package.json
apps/studio/src-tauri/Cargo.toml
apps/studio/src-tauri/Cargo.lock
apps/studio/src-tauri/src/lib.rs
Cargo.lock
tests/packaging/harness/Cargo.lock
HANDOVER.md
.github/workflows/ci.yml
docs/11-open-work.md
jobs/dependency-refresh/
```

### Forbidden paths（即使相关也不改）

```text
crates/**/src/**            # 业务实现不在本批范围
packages/contracts/src/**   # 生成契约不改
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
assets/content/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- Tauri IPC 命令仍为 44 条；`CreateWorldParams` 是宿主内部参数结构，不是 IPC 请求类型。

## 4. 输入与约束

- 必读文档：`AGENTS.md` §2/§3/§4、`jobs/toolchain-upgrade/verification.md`、`docs/14-execution-spec-v2.md` 环境段。
- 相关 ADR：无新增；依赖版本升级不触发不可逆边界。
- 当前数据/快照版本：`SchemaVersion` 40、`GeneratorVersion` 4，本批不变。
- 不可违反的不变量：世界状态写者、确定性、快照哈希、IPC 命令面、前端只依赖生成契约。
- 未决事项及采用的默认：pnpm 12 的 `minimumReleaseAge` 供应链策略保留默认，仅为本次两个新版本写入 `minimumReleaseAgeExclude`。
- 安全能力：无新增权限、路径或网络能力。
- 禁止引入的依赖/技术：Tauri 3 alpha、未审计的新运行时、绕过 `pnpm-lock.yaml` 的全局安装。

## 5. 设计摘要

- 模块与依赖边：pnpm 12 只改包管理与锁文件；Tauri 2.13 只影响 `apps/studio/src-tauri` 这个独立 workspace。
- 状态写者：不变。
- 新命令/事件/proposal：无。
- 失败与降级：前端测试、Tauri 单测、clippy、kernel/world golden 任一失败即回滚版本声明与锁文件。
- 性能规模与最坏输入：不涉及模拟规模变化；只记录构建与测试是否仍可完成。
- 回滚方案：`git revert` 本批提交，重新执行 `pnpm install --frozen-lockfile`；Tauri 恢复 `2.12.5/2.7.4` 后 `cargo update -p tauri --precise 2.12.5`。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| 不适用（工具链 job） | 依赖版本变化不改变业务行为 | 仅版本与锁文件变化 | 前端 1,299 + 30、Tauri 42、Rust 全量、kernel/world golden |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：前端 contracts 30、studio 1,299；Tauri 宿主 42。
- 边界/失败：`cargo clippy -D warnings`；`pnpm -r lint`；`pip` 侧 ruff。
- 确定性/golden：`kernel-vectors --check`、`world-golden --check`。
- 回放/存档：不在本批范围，沿用既有证据。
- 权限/安全：不改权限模型；`pnpm install --frozen-lockfile` 验证锁文件可复现。
- UI/E2E：`pnpm -r build` 通过；已做真实桌面启动、首个 IPC 与窗口关闭冒烟，未做逐页点击回归，原因写入 verification。
- 性能（如有）：不适用。

### 验收命令（从仓库根运行）

```text
corepack pnpm install --frozen-lockfile
corepack pnpm -r lint
corepack pnpm -r test
corepack pnpm -r build
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo run -p kernel-vectors -- --check
cargo run -p world-golden -- --check
（Tauri 独立 workspace）cargo clippy --all-targets -- -D warnings
（Tauri 独立 workspace）cargo test --all-targets -- --test-threads=1
```

### 完成定义

- 对应 CAP 有真实入口和证据：不适用（无 CAP）。
- 无越界依赖，生成物无 diff：`check-generated` 通过。
- 涉及状态时 golden/replay/round-trip 通过：kernel/world golden 通过；业务状态未改。
- 涉及 AI 时离线和坏输出不会阻塞 tick：不适用。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：Tauri 2.13 的传递依赖变化；pnpm 12 的锁文件与供应链策略变化；Rust patch 升级影响哈希实现。
- 失败检测：前端测试/构建、Tauri 单测/clippy、kernel/world golden、全量 Rust 测试。
- 回滚步骤：`git revert <commit>`；删 `node_modules` 后按旧锁重装；Tauri 锁回退到 `2.12.5/2.7.4`。
- 备份/数据恢复：无世界数据写入；不需要备份。
- 需要人工确认的门：无（用户已授权升级并在兼容问题出现时重构）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：根 `package.json`、`pnpm-lock.yaml`、`apps/studio/src-tauri/Cargo.lock`。
- 下一 job 入口：正常业务 job 可直接从本批提交后开始。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
