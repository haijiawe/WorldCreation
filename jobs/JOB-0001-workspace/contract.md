# JOB-0001-workspace 契约

- 状态：completed（2026-11-16，见 `verification.md`）
- owner：主理人 + 5 个并行子代理（contracts / studio-ui / studio-host / dev-tools / ci-smoke）
- 日期：2026-11-15（开工）、2026-11-16（关闭）
- 依赖：JOB-0000 blueprint、JOB-0000A readiness
- 并行：不建议与修改契约/目录的 job 并行

## 1. 目标

建立一个最小、可运行、可检查的 Rust + Tauri 2 + React 工作区：能启动空 Studio，调用一个版本化 Rust command，并让类型契约、依赖边界、lint 和测试在 CI 中真实执行。此批不实现世界模拟。

## 2. 对应 capability

- CAP-001：桌面启动、窗口、日志与错误诊断的最小骨架。
- CAP-002：类型安全 IPC、事件、命令取消的最小骨架。
- CAP-003：设置/数据目录的最小只读展示（可只显示路径，不实现偏好持久化）。

## 3. 非目标

- 不实现世界生成、tick、being、AI、数据库业务表、Agent Runtime、训练。
- 不迁移旧项目任何源码或存档。
- 不设计最终视觉；只提供可替换的 AppShell。
- 不为未来猜测引入大而全依赖。

## 3.1 输入与约束

- 必读：`AGENTS.md`、`docs/01-architecture.md`、`docs/05-domain-runtime-contracts.md`、`docs/06-feature-matrix.md`、`docs/07-studio-ui-and-projection.md`、`docs/08-security-capabilities.md`、`docs/09-open-decisions.md`。
- 本批采用 OPEN-01/02/08/17 的默认，并在 verification 明确记录，不宣称用户已确认。
- 不引入世界业务依赖；工具版本锁定，生成物不手改。

## 4. Owned paths

```text
D:\WorldCreation\Cargo.toml
D:\WorldCreation\rust-toolchain.toml
D:\WorldCreation\package.json
D:\WorldCreation\pnpm-workspace.yaml
D:\WorldCreation\justfile
D:\WorldCreation\.gitignore
D:\WorldCreation\.editorconfig
D:\WorldCreation\.github\**
D:\WorldCreation\apps\studio\**
D:\WorldCreation\crates\world-domain\**
D:\WorldCreation\crates\app-api\**
D:\WorldCreation\packages\contracts\**
D:\WorldCreation\tools\dev\**
D:\WorldCreation\tests\smoke\**
D:\WorldCreation\jobs\JOB-0001-workspace\**
```

## 5. Forbidden paths

```text
D:\WorldCreation\docs\        # 除 job 发现必须变更的稳定契约；变更需先说明并保留来源
D:\WorldCreation\jobs\JOB-0000-blueprint\**
D:\WorldCreation\jobs\JOB-0000A-readiness\**
D:\NPC\**
```

禁止在 `apps/studio/src` 放世界规则；禁止 `world-domain` 依赖 Tauri/Tokio/DB；禁止直接手改生成的 `packages/contracts`。

## 6. 必须实现

1. Rust workspace 与最小 `world-domain`（只放版本/ID 占位，不实现模拟规则）、`app-api`。
2. Tauri 2 最小窗口 + React AppShell 路由占位（Overview 可用空状态）。
3. 一个 `get_app_info` command 返回版本化 DTO（app version、contract version、data dir）。
4. Rust DTO → TypeScript 类型生成，命令/事件有类型安全 wrapper。
5. `just` 命令：setup-check、generate、check-generated、check-boundaries、lint、test、test-e2e、verify。
6. 机器检查 `docs/dependency-rules.json`；不能只靠人工 review。
7. 结构化错误示例与日志关联 ID，不用任意字符串当逻辑错误。
8. CI：Rust fmt/clippy/test、TS typecheck/lint/test、生成物 diff、边界检查。
9. 记录实际工具链版本、安装前置条件、Windows/WebView2 验证结果。

## 7. 契约生成 spike

默认尝试 `tauri-specta` v2（官方当前面向 Tauri 2，支持 command/event 类型生成）。验收必须包含：

- 版本锁定、许可和构建可用性记录。
- 生成命令可重复，CI diff 为空。
- 失败时允许在一个工作日内切换到 `ts-rs`/等价生成器 + 薄 typed invoke wrapper，并在 verification 记录原因；无论选哪个，`packages/contracts` 仍是唯一 UI 契约源。

此选择是可逆实现细节，不改变 ADR-0001 的模块边界。

## 8. 测试与验收

### 正向

- 启动 Studio，Overview 显示 app/contract 版本和数据目录。
- 点击刷新命令，DTO 更新；日志有 correlation ID。

### 边界/失败

- 未知 command 参数被拒绝并显示稳定错误 code。
- 生成物被手工修改时 `check-generated` 失败。
- 在临时 fixture 中加入从 `world-domain` 到 Tauri 的非法依赖时，边界检查失败；恢复后通过。
- 无 Tauri 环境时 Rust 单元测试仍可独立运行。

### 命令

```text
just setup-check
just check-generated
just check-boundaries
just lint
just test
just test-e2e
just verify
```

每条记录真实退出码。`just verify` 必须在干净 clone 可复现。

## 9. 完成定义

- 上述命令全部通过，E2E 真实启动 Studio。
- `docs/dependency-rules.json` 与实际 workspace 一致。
- 依赖和工具版本锁定；无未说明的全局安装。
- `verification.md` 记录 Windows 版本、WebView2、Rust/Node/pnpm 版本、生成器选择、构建与启动证据。
- 没有业务规则进入 UI，也没有模拟进入 renderer。
- 下一批 JOB-0002 可直接使用版本/determinism 接口，无需推倒本批结构。

## 10. 回滚

本批全部是新增骨架。回滚 = 删除/还原本批新增文件并撤销 lockfile；不影响旧项目。若 Tauri 在目标环境无法运行，停止在 verification 记录 blocker，并按 ADR-0001 重估壳；不得暗中改回 Electron 继续扩张范围。

## 11. 已知风险

- Tauri/Specta 版本兼容和 WebView2 自动化。
- pnpm/Cargo 与 Windows 路径空格、编码。
- 生成器对事件类型的支持不足。
- CI 无显示环境时 E2E 需要真实桌面或受控虚拟显示；不能用组件测试冒充桌面 E2E。
