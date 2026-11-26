# JOB-0001A-packaging 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed** |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-16（UTC 2026-11-15 18:36 附近为本批最后一次安装包构建）
- 对应 contract：`jobs/JOB-0001A-packaging/contract.md`
- 结论：**真实 NSIS 安装包已产出并验证**——`tauri build --bundles nsis` 退出码 0，生成 2.19 MiB 安装包；用 `/S` per-user 静默安装到 `.tmp` 后，安装目录出现 `studio-host.exe`（9,532,928 B，与发布二进制同尺寸）与 `uninstall.exe`，`HKCU` 卸载键版本为 0.1.0，**安装后的 exe 通过桌面 smoke**（就绪行、一次真实 `get_app_info` 往返、`WM_CLOSE` 干净退出 0），静默卸载后安装目录与卸载键均消失。CI 五个 job 的命令在本地逐条执行，**17 个步骤全部退出码 0**（`LOCAL CI EQUIVALENCE: PASS`）。
  **但本批没有取得任何“CI 绿”信号**：仓库无 remote，`.github/workflows/ci.yml` 从未在 GitHub 上运行过；本地结果只是本地等价，且**未验证干净机安装、升级回滚、代码签名**。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `tests/packaging/verify-installer.ps1` | 新增 | 打包门：构建 → 定位 → 静态断言 → 可选安装/卸载 → 退出码契约 |
| `tests/packaging/local-ci-equivalence.ps1` | 新增 | 逐条执行 `ci.yml` 五 job 的命令并记录真实退出码 |
| `tests/packaging/README.md` | 新增 | 人工重跑说明、退出码契约、明确“不是 CI 绿”的边界 |
| `jobs/JOB-0001A-packaging/contract.md` | 新增 | 本批契约 |
| `jobs/JOB-0001A-packaging/verification.md` | 新增 | 本文件 |

**未修改任何既有文件**：`tauri.conf.json` 的 `bundle` 段本来就是 `targets: ["nsis"]`、`icon: ["icons/icon.ico"]`、`webviewInstallMode: downloadBootstrapper`，打包一次即通过，无需改动；`icons/**` 未被 bundler 报错，因此按契约“仅当 bundler 证明图标损坏/缺失时”而不改。

## 3. 实测证据

环境：Windows 11 `10.0.26300.0`，pwsh `7.6.10`，rustc/cargo `1.96.0`，node `v24.21.0`，pnpm `9.15.0`，just `1.59.0`，WebView2 `157.0.4341.46`，`@tauri-apps/cli` `2.12.4`（win32-x64-msvc），tauri crate `2.12.5`，NSIS `3.13`，`nsis_tauri_utils` `v0.5.3`。`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-k7`。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `curl.exe -r 0-1023` → `github.com/tauri-apps/binary-releases/.../nsis-3.13.zip` | 0，HTTP 206，1024 B | 重定向到 `release-assets.githubusercontent.com` | 构建时下载源可达 |
| `curl.exe -r 0-1023` → `.../nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll` | 0，HTTP 206 | 同上 | 可达 |
| `curl.exe -r 0-1023` → `go.microsoft.com/fwlink/p/?LinkId=2124703` | 0，HTTP 206 | 重定向到 `msedge.sf.dl.delivery.mp.microsoft.com/.../MicrosoftEdgeWebview2Setup.exe` | WebView2 bootstrapper 下载源可达 |
| `pnpm --dir apps/studio exec tauri build --no-bundle` | **0** | release profile `2m34s`（冷）；`Built ...\.tmp\target-k7\release\studio-host.exe`，**9,532,928 B** | 证明发布二进制可产出（非 `cargo build` dev 二进制） |
| `pnpm --dir apps/studio exec tauri build --bundles nsis` | **0** | 下载并校验 `nsis-3.13.zip`、`nsis_tauri_utils-v0.5.3.dll`，`Running makensis`，`Finished 1 bundle` | 首次打包；下载源实测可用 |
| `pwsh -NoProfile -File tests/packaging/verify-installer.ps1 -InstallCheck -SmokeInstalled` | **0**（48s） | 见下方 A/B/C 三组断言 | 本批最终证据，一次跑完 |
| `pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1` | **0**（17 steps） | `LOCAL CI EQUIVALENCE: PASS jobs=rust,node,contracts,boundaries,desktop steps=17` | 第二次运行（见 §6 偏差 1） |
| 同一脚本首次运行（desktop 用 CI 原文命令） | **1** | `desktop/build-and-e2e-smoke=2`，`reason=ambiguous-artifact` | 见 §6 偏差 1，如实保留 |

### A. 安装包本身（静态断言，`verify-installer.ps1`）

- 路径：`D:\WorldCreation\.tmp\target-k7\release\bundle\nsis\WorldCreation Studio_0.1.0_x64-setup.exe`
- 大小：**2,298,264 B（2.19 MiB）**；mtime `2026-11-15 18:36:03Z`
- SHA256：`2C5FB476779F22D822D82B6949E9327946D9A50C8B797F5A8CCF323860952D6C`
- 结构证明：文件头 `MZ`；`e_lfanew=0xD8` 处 `PE\0\0`（真 PE 映像，非 stub）；含 NSIS 桩标记 ASCII `NullsoftInst`；版本资源 `ProductName='WorldCreation Studio'`、`FileVersion='0.1.0'`，与 `tauri.conf.json` 的 `productName`/`version` 一致。

### B. 安装 → 启动 → 卸载（动态证明）

per-user 静默安装，`installMode` 取 `bundle.windows.nsis` 默认 `currentUser`（无提权、无 all-users 安装）：

| 断言 | 结果 |
|---|---|
| 静默安装 `/S /D=D:\WorldCreation\.tmp\packaging-install` | exit **0**，1.4s |
| 安装目录内宿主 exe | 存在，**9.09 MiB** |
| 安装目录内卸载器 | 存在，**79,236 B** |
| `HKCU\...\Uninstall\WorldCreation Studio` 的 `DisplayVersion` | `0.1.0`（= `tauri.conf.json` version） |
| **安装后的 exe** 跑 `tests/smoke/e2e-smoke.ps1` | **PASS**，`ready_in=0.69s`，`startup_correlation=studio-1a1e07ec7b7-0`，`command_correlation=studio-1a1e07ec804-1`，`exit=0` |
| 静默卸载 `uninstall.exe /S` | exit **0** |
| 卸载后安装目录 | 已删除 |
| 卸载后 HKCU 卸载键 | 已删除 |

另一次人工安装（同配置、装到 `.tmp\k7-install`）观察到：安装 1.3s、创建桌面快捷方式与开始菜单项、`DisplayIcon` 指向 `studio-host.exe`；卸载后目录、卸载键、两处快捷方式均消失。**残留观察**：`%APPDATA%\com.worldcreation.studio` 在卸载后保留（Tauri/NSIS 默认行为，日志/配置目录），本批不清理、不作为失败。

### C. 本地 CI 等价（每个 job 的真实退出码）

`pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1` → 脚本退出码 **0**；报告 `.tmp/packaging/local-ci-equivalence.md`。

| job | 步骤 | 退出码 |
|---|---|---|
| rust | toolchain-pin / no-committed-mirror / rustfmt / clippy / cargo-test | 0 / 0 / 0 / 0 / 0（cargo-test 210.2s，多套测试二进制全 `test result: ok`） |
| node | frozen-install / assert-scripts / typecheck / lint / test | 0 / 0 / 0 / 0 / 0（`Tests 13 passed (13)`） |
| contracts | preflight / check-generated | 0 / 0（`check-generated: OK`） |
| boundaries | preflight / check-boundaries | 0 / 0（扫描记录见日志：35 文件、0 红线命中、UI 世界写入 0 命中） |
| desktop | frozen-install / session-webview2 / build-and-e2e-smoke | 0 / 0 / 0（`E2E SMOKE: PASS ... exit=0`） |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-116「安装」分支（部分） | 安装包产出 + 安装/卸载可观察行为成立 | §3.A / §3.B |
| CAP-116 全量 | **未完成**：干净机、便携包、升级、回滚未做 | §7 |
| CAP-001（安装产物上的启动/诊断） | 通过 | §3.B 的安装后 exe smoke |
| `tests/packaging/verify-installer.ps1` 正向 | 通过（退出码 0） | §3 第 7 行 |
| `tests/packaging/local-ci-equivalence.ps1` | 通过（退出码 0） | §3.C |
| CI 真绿 | **不成立**：从未在 GitHub 运行 | §7 |

## 5. 确定性和恢复

- Golden/hash：不涉及领域快照。
- **安装包字节级不可复现**：同一源码两次构建得到不同 SHA256（`BD36DCA7…` 2,296,870 B → `2C5FB476…` 2,298,264 B），因为 NSIS/makensis 与 PE 时间戳写入构建时刻。因此门禁断言的是**结构性质**（PE 头、NSIS 标记、版本资源、体积下限），不是固定哈希。任何后续 job 不得把安装包哈希写成期望值。
- 回放：不涉及。
- 存档 round-trip：不涉及。
- 故障注入：**未做**（脚本实现了缺件/多件/非 PE/超时分支，但本批只实测了正向路径，见 §7）。
- 未覆盖的边界：安装到含空格/非 ASCII 路径（本次 `.tmp\packaging-install` 与 `.tmp\k7-install` 均无空格）；重复安装覆盖；低磁盘；无 WebView2 的机器。

## 6. 偏差

1. **desktop job 的 smoke 步骤加了 `-ExePath`**。`.github/workflows/ci.yml` 原文是 `e2e-smoke.ps1 -Build -TimeoutSeconds 300`，让脚本自己发现刚构建的 exe。本批把构建隔离到 `-CargoTargetDir=.tmp\target-k7-ci`，而机器上同时存在默认 target 的旧构建 `apps/studio/src-tauri/target/debug/studio-host.exe`，于是**首次按原文执行的退出码是 2（`reason=ambiguous-artifact`，两个候选）**。改为 `-Build -ExePath '<CargoTargetDir>\debug\studio-host.exe'` 后退出码 0。这不是放宽断言：`-Build` 仍构建，`-ExePath` 仍必须存在，断言一字未改；CI 的干净 runner 上只有一个候选，原文命令本应可用。**两次结果都保留在记录里**，不隐藏退 2 的那次。
2. **本地 CI 等价结果反映的是运行时刻的工作树**，其中包含其他并行 job 的改动（`crates/world-store` 等），不是 JOB-0001A 的孤立改动。因此这些退出码不能当作“JOB-0001A 的变更通过了 CI”。
3. 未修改 `tauri.conf.json`/`icons/**`：打包一次通过，无需改动即达成本批目标。
4. 范围偏差：无越界写入。`git status` 中 `Cargo.toml`、`Cargo.lock`、`docs/**`、`crates/world-*`、`jobs/JOB-0002-*`、`tools/dev/**` 的改动属其他并行 job，本批未触碰也未回退。

## 7. 未验证与风险

**未运行项及原因**

- **GitHub Actions 从未执行**（仓库无 remote）：工作流本身（action 版本、`ubuntu-latest` 上的行为、缓存、并发取消、artifact 上传）全部未验证。本批只有本地等价，不能说 CI 绿。
- **干净机安装**：没有无 WebView2 的干净 Windows 机器。`webviewInstallMode=downloadBootstrapper` 意味着安装时需联网取 WebView2；该路径未测。这是 CAP-116 的矩阵验收项，仍归 job 0013。
- **升级与回滚**：未做重装覆盖、版本号递增、回滚到旧版本。
- **代码签名**：未签名（本批明确不引入证书/密钥）。SmartScreen/杀软行为未观察。
- **MSI/WiX**：未尝试，本批只做 NSIS。
- **便携包**：未产出。
- **`verify-installer.ps1` 的失败分支**：缺 `node_modules`、缺 bundle 目录、多安装包、非 PE 文件、构建超时等分支已实现但未逐条注入实测。

**推断项（未实测）**

- CI 的干净 runner 上 `e2e-smoke.ps1 -Build` 只有一个候选项，因此原文命令会通过（依据：该脚本在单候选时正常，且本机唯一失败原因是两个 target 目录并存）。
- 安装包在含空格路径下可安装（未实测；安装器接受 `/D=` 路径）。

**已知风险**

- 首次打包依赖 GitHub releases 可用性；离线或企业代理环境会失败（可用 `TAURI_BUNDLER_TOOLS_GITHUB_MIRROR` 指镜像）。
- 未签名安装包在企业分发时会触发 SmartScreen 警告。
- 构建机负载高时，脚本子进程退出码读取曾瞬时失败；已改为重试 10 次并单列 `reason=exit-code-unavailable`（退出码 1），不会被误报成构建失败。

**下一 job 必须处理的问题**

- 干净机安装、升级/回滚、是否签名 → job 0013（CAP-116）。
- 接入真实 remote 后必须实际跑一次 workflow，并以其结果替换“本地等价”。
- `mainBinaryName` 与产品名不一致（安装目录里的 exe 叫 `studio-host.exe`，`DisplayIcon` 指向它，而 `productName` 是 "WorldCreation Studio"）。该项属顶层配置键，超出本批“仅 bundle 段”范围，**未改**，留作后续 job 的 UX/命名决定。

## 8. 安全与性能

- 权限/工具/路径：未引入任何 secret、证书或私钥。安装验证为 **per-user**，目标目录在 `.tmp` 下，卸载后目录与 `HKCU` 卸载键均删除；无系统级安装、无服务、无计划任务。脚本只读构建产物、写 `.tmp/packaging/**` 日志。
- 敏感数据：无。
- 性能：发布构建 warm ≈42s、冷 `2m34s`；NSIS 打包 ≈数秒（makensis）；安装 1.3–1.4s、卸载同量级；安装包 2.19 MiB；发布 exe 9.53 MB。
- 是否达到 contract 目标：contract 未设性能门禁，仅记录数值。不阻塞后续。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes，但仅限**“`tauri build --bundles nsis` 在本机能产出可通过结构断言、可 per-user 安装/启动/卸载的 NSIS 安装包”这一条。**no** 用于“CI 绿”“干净机可安装”“已签名”。
- 标记 completed 的依据：安装包真实产出（路径/大小/SHA256/PE 与 NSIS 结构断言）、安装→启动→卸载全链路退出码 0、安装后 exe 的 E2E smoke PASS、本地 CI 等价 17 步全部退出码 0 且有日志；未验证项已在 §7 显式列出，未隐藏。
- 回滚点：删除 `tests/packaging/**` 与 `jobs/JOB-0001A-packaging/**`；`tauri.conf.json`/`icons/**` 未改，无需回滚；安装检查已自行卸载（复核：安装目录、HKCU 键、桌面快捷方式均不存在）。
- 需要重新评估的 ADR/未决事项：是否需要代码签名、`mainBinaryName` 与产品名对齐、CAP-116 的干净机验收如何在 CI 之外取得证据。