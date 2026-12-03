# release-hardening 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（构建/安装/更新/UI）；Windows 安装包未签名 |
| 代码提交 | 本地 `da05f415850f3dbf7e1058a850e990e8d158ee44`；远端 `8813d3f7ef993611701f343e4ae39017f5ccd548` |
| 文档提交 | 本地 `3b81ac630a1d10a83527f3a5ab0869ee4d3cef4a`；远端 `a1bbf7328f007eeb61cecf1863c9e5668d1452a2`；2026-12-03 的证书/签名清理提交见 `git log` |
| 对应 contract | 无独立 contract；范围由 2026-12-02 用户当轮五项发布边界固定 |

## 1. 结果

云端 GitHub Actions 七个 job 全绿；Windows 本机完成 MSI 构建、安装/卸载/升级，HTTPS 自动更新从 0.1.0 真实升到 0.2.0，0.2.0 再次检查返回 `current`；逐页 UI 回归在本机与云端都是 17/17。macOS/Linux 只证明编译与打包，不声称运行时 GUI 已验证。

**代码签名已按用户 2026-12-03 的要求撤销**：本机测试证书已从证书存储移除，`<signing-workdir>`、`<tls-workdir>` 与自签名 MSI 已删除，仓库不再包含 `tools/release/sign-windows-msi.ps1`。当前发布件是未签名 MSI。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `.github/workflows/ci.yml` | 新增 `desktop-linux`、`desktop-macos`，Windows `desktop` 增加 UI 回归与失败 artifact | 云端真实构建三平台，并让 Windows 跑真实 WebView2 交互 |
| `apps/studio/src-tauri/src/lib.rs` | 注册 updater/process；新增 `update_check` / `update_install`；主窗口改为从配置显式创建，调试构建以程序化 `AdditionalBrowserArguments` 打开 CDP | 自动更新与可复现的 UI 回归 |
| `apps/studio/src-tauri/tauri.conf.json` | `msi` target、多平台图标、updater 公钥、`installMode=passive`、主窗口 `create=false` | 打包与程序化 CDP |
| `apps/studio/src/updater.ts`、`App.tsx`、`styles.css` | 更新检查/安装 UI 与 camelCase DTO | 真实点击链路 |
| `crates/world-store/src/saves/sqlite.rs`、`snapshot.rs` | 盘符/反斜杠拒绝；重试错误码按平台注入 | Linux CI 测试修复 |
| `tests/smoke/ui-pages.mjs`、`ui-pages.ps1` | 逐页 CDP 点击、独立 WebView2 数据目录、进程清理、失败诊断 | 真实 UI 回归 |
| `tests/smoke/updater-e2e.mjs` | `mode=current` 断言 | 升级后验证 `state=current` |
| `tests/smoke/updater_https_server.py` | 本地 HTTPS 更新 fixture | 不关闭 HTTPS 策略 |
| `apps/studio/src-tauri/icons/*` | `.icns` 与多尺寸 PNG | macOS/Linux 打包图标 |
| `tools/release/sign-windows-msi.ps1` | **已删除** | 用户决定不保留 Windows 代码签名管线 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| GitHub Actions run `47000599481` | **success** | `rust`、`node`、`contracts`、`boundaries`、`desktop`、`desktop-linux`、`desktop-macos` 全 success | GitHub 云端 |
| GitHub Actions run `47002606423` | **success** | 文档提交 `a1bbf73` 后七个 job 再次全 success | GitHub 云端 |
| `desktop` job `143891852331` | success | `UI PAGES: PASS 17/17`；WebView2 命令行含 `--remote-debugging-port=9333`，数据目录为 `.tmp/ui-pages/data/webview2-cdp/EBWebView` | windows-latest |
| `desktop-linux` job | success | artifact `desktop-linux-deb`，16,917,955 bytes；解包 `WorldCreation Studio_0.1.0_amd64.deb` 17,089,748 bytes | ubuntu-latest |
| `desktop-macos` job | success | artifact `desktop-macos-app`，19,408,498 bytes；`Contents/MacOS/studio-host` 78,480,368 bytes | macos-latest |
| 本机 UI 回归 | `UI_EXIT=0` | `CHECKS=17 FAILED=0`；报告 `.tmp/ui-pages-programmatic-cdp/ui-pages.json` | Windows 本机 |
| 未签名 0.1.0 MSI | 构建退出 0；`STATUS=NotSigned` | 9,805,824 bytes；SHA256 `7900787ACA4984E9383EED053E608405B8A61E718C5374D830007FBBA2A3D45D`；路径 `.tmp/cargo-target-unsigned-010/...` | Windows 本机 |
| 0.1.0 → 0.2.0 HTTPS 更新 | 真实安装（签名版历史证据） | `UPDATE_STATE=available`、`UPDATE_VERSION=0.2.0`、`UPDATE_INSTALL_CLICKED`；安装目录在 E 盘，`studio-host.exe` 0.2.0 | Windows 本机 |
| 0.2.0 再次检查 | `UPDATER_EXIT=0` | `APP_VERSION_BEFORE=0.2.0`、`UPDATE_STATE=current`、`UPDATE_CURRENT_VERSION=0.2.0`、`UPDATE_ENDPOINT=https://127.0.0.1:9443/latest.json` | Windows 本机 |
| 0.2.0 卸载/重装 | 0 | 卸载后产品计数 0、安装目录删除；重装后 `InstallLocation` 为 E 盘 | Windows 本机 |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 桌面构建与真实窗口 | 通过 | 云端 `desktop` 的 `E2E SMOKE: PASS`；本机同脚本退出 0 |
| 六主导航 + 世界切换 + 七分区 | 通过 17/17 | 本机 JSON 全 `ok:true`；云端日志逐项 `PASS` |
| MSI 安装/卸载/升级 | 通过（签名版上完成） | 安装日志、卸载日志、产品注册表；未签名 MSI 未重跑安装 |
| HTTPS 自动更新 | 通过（签名版历史证据） | `available → install → 0.2.0 → current` |
| Linux deb 构建 | 通过 | artifact `desktop-linux-deb` |
| macOS app 构建 | 通过 | artifact `desktop-macos-app` |

## 5. 确定性和恢复

- Golden/hash：未签名 0.1.0 MSI 的 SHA256 已记录；仓库不保存 updater `.sig`，发布时用本机私钥重新生成。
- 回放：不涉及世界状态回放。
- 存档 round-trip：不涉及。
- 故障注入：更新源缺失/HTTP 被 HTTPS 策略拒绝均已显式失败，未静默回退。
- 未覆盖的边界：macOS/Linux 运行时启动；NSIS 与 MSI 同时产出的单次构建；未签名 MSI 的重新安装。

## 6. 偏差

- 与 contract 的范围偏差：无独立 contract；按用户五项要求执行。
- 为什么：这是发布边界修复，不是新的模拟系统批次。
- 对架构/依赖/数据格式的影响：新增 Tauri updater/process 依赖与 `create=false` 的窗口创建路径；不改世界 schema、快照格式或 RNG。
- 谁批准：用户在当轮明确要求五条边界全部做通；2026-12-03 又明确要求移除代码签名，已按后者执行。

## 7. 未验证与风险

- **Windows 安装包未签名**：`Get-AuthenticodeSignature` 为 `NotSigned`，SmartScreen 会显示“未知发布者”。如未来需要对外签名，应使用 CA Code Signing 证书或 Azure Trusted Signing/SignPath，并加时间戳；不要使用自签名证书冒充生产签名。
- **macOS/Linux 只验证构建**：`desktop-linux`/`desktop-macos` 是 build gate，没有 GUI 运行时 E2E；macOS `.app` 未做 notarization。
- **安装/更新证据的来源**：0.2.0 的安装/升级/更新证据来自已删除的签名版 MSI；未签名 0.1.0 MSI 只验证了构建，没有重新安装。
- **本机信任变更已撤销**：`WorldCreation Local Test CA` 与 `WorldCreation Studio (Local Test)` 已从证书存储移除；`<signing-workdir>`、`<tls-workdir>` 已删除。
- **本地 HTTPS server**：测试进程已停止；重跑更新 E2E 需要重新生成本地证书与 fixture。
- **updater 私钥**：`<updater-key>` 仍在本机，未提交；开源后维护者必须使用自己的 `TAURI_SIGNING_PRIVATE_KEY`，或替换 `tauri.conf.json` 的 updater 公钥。

## 8. 安全与性能

- 权限/工具/路径：不再保留代码签名证书、PFX 或密码；本机仅保留 updater 私钥，未进仓库。
- 敏感数据：仓库未跟踪 `*.pfx`、`*.p12`、`*.key`、`*.pem`、`*.cer`、`*.crt`、`*.sig`。
- 性能是否达到 contract 目标：UI 回归云端 8 秒、本机十余秒；MSI 构建为分钟级。无发布性能门槛。
- 若未达到：不适用。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（仅限已列的构建/安装/更新/UI 证据；不得把 macOS/Linux 构建说成运行时验证，也不得把未签名 MSI 说成已安装验证）。
- 标记 completed 的依据：云端 run `47000599481` 全绿；本机 17 页 UI、HTTPS 更新、MSI 安装/卸载/升级均有真实退出码与日志；代码签名已按用户要求移除。
- 回滚点：`e567a21`（发布功能提交）；其后测试入口改动可单独回退。
- 需要重新评估的 ADR/未决事项：是否购买可信 Windows 签名；macOS notarization；NSIS+MSI 单次构建。
