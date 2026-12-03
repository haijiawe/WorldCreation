# 发布与签名

## 当前发布边界

- Windows：构建未签名的 MSI。`Get-AuthenticodeSignature` 应为 `NotSigned`；SmartScreen 会提示“未知发布者”。
- macOS/Linux：CI 只做 `tauri build` 构建门禁，产出 `.app` / `.deb`；没有 GUI 运行时 E2E，macOS 也未做 notarization。
- 自动更新：使用 Tauri updater 的 minisign 签名，和 Windows Authenticode 是两套东西。

## 官方更新密钥

`apps/studio/src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 是官方更新公钥。对应私钥只放在发布环境，绝不进仓库；官方构建通过环境变量提供：

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = '<private-key>'
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = '<password>'
```

`WORLDCREATION_UPDATE_ENDPOINT` 指向 HTTPS 的 `latest.json`；代码在未配置时返回显式 `unconfigured`，不会静默回退 localhost。

如果你 fork 后要发布自己的更新，必须同时替换 `plugins.updater.pubkey` 和更新源；否则客户端会拒绝你的签名。

## 构建

```powershell
pnpm -C apps/studio build
pnpm -C apps/studio exec tauri build --bundles msi
pnpm -C apps/studio exec tauri build --debug --bundles deb
pnpm -C apps/studio exec tauri build --debug --bundles app
```

MSI、deb、app 的输出目录由 Tauri 的 bundle 配置决定。构建产物不要提交。

## 为什么没有 Authenticode

2026-12-03 按项目所有者要求移除了 Windows 代码签名测试管线：本机自签名证书不能代表生产可信签名，留着容易误导。将来若需要对外签名，使用 CA Code Signing 证书或 Azure Trusted Signing/SignPath，并加 RFC 3161 时间戳；不要重新引入自签名证书。