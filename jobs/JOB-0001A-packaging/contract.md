# JOB-0001A-packaging 契约

> 打包收口批：JOB-0001-workspace 交付了可运行的 Tauri 2 应用与通过的桌面 smoke，但 NSIS 打包从未验证、GitHub CI 从未运行。本批只补这两件事的证据。

## 1. 身份与状态

- job_id：JOB-0001A-packaging
- 状态：completed（证据见 `verification.md`）
- owner：dev-agent `k7-packaging`（由 lead 委派的 subagent；不进入产品运行时目录）
- 开始日期：2026-11-16
- 依赖 job / 外部决策：JOB-0001-workspace（其 `verification.md` §7 明确记录“NSIS 打包未验证、GitHub CI 从未运行、仓库无 remote”）。无外部决策依赖；不涉及 `docs/09-open-decisions.md` 的 OPEN 项。
- 是否可与其他 job 并行：yes。原因：只写 `tests/packaging/**` 与 `jobs/JOB-0001A-packaging/**`；`tauri.conf.json` 只读未改；构建使用独立 `CARGO_TARGET_DIR=.tmp/target-k7`，不与其他 job 争用默认 target 与构建锁。
- 并行时不会触碰的其他 owned paths：见 §3 forbidden 列表（`crates/**`、`apps/studio/src-tauri/src/**`、`docs/**`、`packages/**`、`.github/**` 等当时正被其他 job 修改）。

## 2. 目标

一句话：用真实的 `tauri build --bundles nsis` 产出可安装的 NSIS 安装包并证明它可安装/可启动/可卸载，同时把 `.github/workflows/ci.yml` 五个 job 的命令在本地逐条执行并记录真实退出码，明确区分“本地等价”与“CI 绿灯”。

### 对应 capability

- `CAP-116`（安装、便携包、升级、回滚）：**本批只推进“安装”分支的 Tauri/NSIS 证据，不完成 CAP-116**。CAP-116 的矩阵验收要求是“干净机安装、sidecar/模型路径”，且归属 job 0013；本批未覆盖干净机（无干净机可用）、便携包、升级回滚、sidecar/模型路径（当前产品里还没有 sidecar 与模型）。
- `CAP-001`（桌面启动、窗口、日志与错误诊断）：以**安装后的 exe** 复核冷启动、一次真实命令往返、干净退出，作为 CAP-001 在“安装产物”上的旁证。

### 非目标

- 本批明确不做：MSI/WiX 打包、代码签名、发布/上传 artifact、升级与回滚验证、便携包、系统级（all-users）安装。
- 不改 `mainBinaryName`、不改前端或 Rust 源码、不改 CI workflow 定义、不新增依赖。
- 不把本地等价跑通表述为“CI 绿”或“CI 通过”。
- 不属于本批但发现的问题记录位置：安装产物 exe 名与 `productName` 不一致（属 `mainBinaryName`，顶层配置键，超出本批“仅 bundle 段”范围）→ 记录在 `verification.md` §7 与 §9，留给后续 job。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
apps/studio/src-tauri/tauri.conf.json     仅 bundle 段（本批实际未修改）
apps/studio/src-tauri/icons/**            仅当 bundler 证明图标损坏/缺失时（本批未修改：图标可用）
tests/packaging/**                        新增（测试与脚本）
jobs/JOB-0001A-packaging/**               新增（本契约与 verification.md）
```

### Forbidden paths（即使相关也不改）

```text
apps/studio/src-tauri/src/**
crates/**                          （其他 job 正在改，且整仓 cargo 构建会锁共享 target）
docs/**
Cargo.toml / Cargo.lock（仓库根）
justfile
packages/**
apps/studio/src/**
.github/**                        （CI 定义只读，不改 workflow 来“适配”本地结果）
D:\NPC                             （旧项目，禁止触碰）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**。
- 若 yes：不适用。本批不产出任何领域契约、不写任何生成物，`just check-generated` 在本地等价中退出码 0（无 diff）。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`jobs/JOB-0001-workspace/contract.md` 与 `verification.md` §7、`apps/studio/src-tauri/README.md`、`apps/studio/src-tauri/tauri.conf.json`、`.github/workflows/ci.yml`、`tests/smoke/e2e-smoke.ps1`、`docs/06-feature-matrix.md`（CAP-001 / CAP-116）、`jobs/_templates/{contract,verification}.md`。
- 相关 ADR：无（本批不引入不可逆决定；未新增 ADR）。
- 当前数据/快照版本：不涉及。
- 不可违反的不变量：
  - 不得改弱任何既有检查以换取通过；不得删除失败分支或用固定假结果换绿灯。
  - 不得引入签名证书、私钥或任何 secret。
  - 不得用 `cargo build` 的 dev 二进制冒充发布产物（dev 二进制加载 `devUrl` → `ERR_CONNECTION_REFUSED`，该陷阱在 `apps/studio/src-tauri/README.md` 已有记录）。
  - 验证安装时必须 **per-user** 安装并卸载清理，不得静默系统级安装。
  - 不得把本地等价结果表述为 CI 通过。
- 未决事项及采用的默认：无新增 OPEN。CAP-116 的“干净机安装/升级回滚”仍属 job 0013 范围，本批不做默认假设。
- 安全能力：不新增 capability；脚本只读构建产物、写 `.tmp/` 日志、装/卸 per-user 包。
- 禁止引入的依赖/技术：不新增 npm/cargo 依赖；不引入 WiX/MSI 工具链；不引入签名工具。

## 5. 设计摘要

- 模块与依赖边：不进入产品依赖图。只读 `tauri.conf.json`；新增两个独立 pwsh 脚本（`verify-installer.ps1`、`local-ci-equivalence.ps1`），仅依赖 pwsh 7 + 仓库既有 CLI（pnpm/tauri/cargo/just/git）。
- 状态写者：无领域状态写者。脚本读构建产物，写 `.tmp/packaging/**` 日志与报告；安装检查写 `HKCU` 卸载键并在结束时移除。
- 新命令/事件/proposal：无产品命令、无事件、无 proposal。
- 失败与降级：退出码与 `tests/smoke/e2e-smoke.ps1` 对齐（0 pass / 1 assertion / 2 missing artifact / 3 timeout / 4 build failure）。`ExitCode` 读取失败单列为 `reason=exit-code-unavailable`（退出码 1），不伪装成 `build-failed`（退出码 4）。
- 性能规模与最坏输入：发布构建 warm ≈42s、冷 ≈2m34s；NSIS 包 ≈2.19 MiB；本地 CI 等价全量 ≈6–7 分钟（cargo test 单项 ≈220s 为最大项）。
- 回滚方案：删除 `tests/packaging/**` 与 `jobs/JOB-0001A-packaging/**` 即回到 JOB-0001 状态；`tauri.conf.json` 未改，无需回滚；安装检查已自行卸载，无系统残留。

### 行为提取表

非领域 job，不适用（无旧实现行为需要提取）。安装/启动/卸载的可观察行为以“实测证据”为准，见 `verification.md` §3–§4。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`verify-installer.ps1` 全量（build → 定位 → 静态断言 → 可选安装 → smoke → 卸载）。
- 边界/失败：脚本实现 2（缺 `node_modules` / 缺 bundle 目录 / 无 `*-setup.exe` / 图标条目缺失）、1（非 PE、体积过小、版本资源不匹配、安装/卸载断言不符）、3（构建超时）、4（构建非零退出）；**本批实测覆盖了正向与部分断言路径，失败分支未逐条注入验证**（见 `verification.md` §7）。
- 确定性/golden：不涉及。
- 回放/存档：不涉及。
- 权限/安全：per-user 静默安装、断言 `HKCU` 卸载键版本、静默卸载后断言安装目录与卸载键消失。
- UI/E2E：`tests/smoke/e2e-smoke.ps1` 对**安装后的 exe** 执行（就绪行、`get_app_info` 往返、`WM_CLOSE` 干净退出）。
- 性能（如有）：记录 warm/冷构建耗时与包体积，不设门禁。

### 验收命令（从仓库根运行）

每项真实退出码见 `verification.md` §3（本批实测，非“全绿”表述）：

```text
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-k7'
pnpm --dir apps/studio exec tauri build --no-bundle
pnpm --dir apps/studio exec tauri build --bundles nsis
pwsh -NoProfile -File tests/packaging/verify-installer.ps1 -InstallCheck -SmokeInstalled
pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1
```

### 完成定义

- 对应 CAP 有真实入口和证据：CAP-116 安装分支有安装包 + 安装/启动/卸载证据；**未完成 CAP-116 全量**，已在 §2 与 `verification.md` §7 声明。
- 无越界依赖，生成物无 diff：`just check-generated` 本地退出码 0。
- 涉及状态时 golden/replay/round-trip：不涉及。
- 涉及 AI 时：不涉及。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job（干净机安装、升级回滚、签名、真实 remote CI），不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：
  1. 首次打包需联网下载 NSIS 3.13 与 `nsis_tauri_utils.dll`（GitHub releases）；企业网络/代理会阻断 → 表现为下载失败。可用 `TAURI_BUNDLER_TOOLS_GITHUB_MIRROR` 覆盖镜像。
  2. `bundle.windows.webviewInstallMode=downloadBootstrapper` 意味着 WebView2 在**安装时**联网获取；无 WebView2 且无网络的机器上安装会失败。本批未验证该路径。
  3. 安装包未签名 → SmartScreen/杀软告警；企业分发需后续签名决策。
  4. 本地 CI 等价受共享机器负载与其他 job 并发构建影响（出现过 `ExitCode` 瞬时读取失败，已改为重试并单列原因）。
- 失败检测：脚本退出码 + 单行 `PACKAGING: PASS|FAIL` / `LOCAL CI EQUIVALENCE: PASS|FAIL` 摘要 + `.tmp/packaging/**` 日志。
- 回滚步骤：删除本批新增的两个目录；如已安装，运行安装目录下的 `uninstall.exe /S`（本批验证流程已自动卸载）。
- 备份/数据恢复：无用户数据；安装检查只用 `.tmp` 目录。
- 需要人工确认的门：系统级安装、代码签名、接入真实 remote 并推送 → 均需 owner 批准，本批不做。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`tests/packaging/README.md`（人工重跑说明）、`tests/packaging/verify-installer.ps1`（可作为 job 0013 的前置门）、`tests/packaging/local-ci-equivalence.ps1`（接 remote 前每次收口的本地记录工具）。
- 下一 job 入口：JOB-0013（CAP-116：干净机安装、升级、回滚、sidecar/模型路径）；以及接入真实 remote 后的首次 GitHub Actions run。
- 若阻塞：本批**无 blocker**（安装包已真实产出并验证）。仍需外部条件的项：真实 remote CI run、干净机安装、签名——记录为“未验证”，不是本批阻塞。
  - blocker：无
  - evidence：`verification.md` §3（安装包路径、大小、SHA256、安装/启动/卸载退出码）
  - unblock_condition：若将来需要干净机证据 → 一台无 WebView2 的干净 Windows 机器 + 联网
  - resume_trigger：job 0013 开工，或仓库接入 remote 后首次 push
  - owner_gate：签名/系统级安装/推送 remote 需 owner 批准