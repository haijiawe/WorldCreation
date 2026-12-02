#requires -Version 7.0
<#
.SYNOPSIS
  对 Windows MSI 做 Authenticode 签名，再生成 Tauri updater 签名。

.DESCRIPTION
  顺序不能反：Authenticode 会改变 MSI 字节，先由 Tauri 生成 `.sig` 再签名会让
  updater 的 minisign 校验立即失效。这个脚本把顺序固化为：
  1. signtool 对 MSI 做 SHA-256 Authenticode 签名；
  2. 用 Get-AuthenticodeSignature 验证签名状态；
  3. 删除旧 `.sig`，用 `tauri signer sign` 对签名后的 MSI 重新生成 `.sig`。

  私钥、密码只从参数或环境变量读取，不写进仓库。生产环境应使用 CA 签发的
  Code Signing 证书或 Azure Trusted Signing / SignPath；本机自签名证书只用于
  验证管线，不应作为对外发布凭证。

.PARAMETER MsiPath
  要签名的 MSI 路径。

.PARAMETER Version
  写入 updater 签名 trusted comment 的版本号，必须与 MSI 版本一致。

.PARAMETER PfxPath
  Authenticode 证书 PFX 路径。

.PARAMETER PfxPassword
  PFX 密码；不传时读 `WC_CODESIGN_PFX_PASSWORD`。

.PARAMETER UpdaterKeyPath
  Tauri updater 私钥路径。

.PARAMETER UpdaterKeyPassword
  updater 私钥密码；不传时读 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。

.PARAMETER TimestampUrl
  可选 RFC 3161 时间戳服务。生产签名应传，例如 DigiCert 的
  `http://timestamp.digicert.com`；本机离线验收可省略并接受 `NotTimestamped`。

.EXAMPLE
  ./tools/release/sign-windows-msi.ps1 `
    -MsiPath '.tmp/bundle/WorldCreation Studio_0.2.0_x64_en-US.msi' `
    -Version 0.2.0 `
    -PfxPath E:\wc-codesign\wc-local-test.pfx `
    -UpdaterKeyPath E:\wc-updater.key
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string]$MsiPath,
  [Parameter(Mandatory)] [string]$Version,
  [Parameter(Mandatory)] [string]$PfxPath,
  [string]$PfxPassword = $env:WC_CODESIGN_PFX_PASSWORD,
  [Parameter(Mandatory)] [string]$UpdaterKeyPath,
  [string]$UpdaterKeyPassword = $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
  [string]$TimestampUrl,
  [string]$SigntoolPath = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\signtool.exe'
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if (-not (Test-Path -LiteralPath $MsiPath -PathType Leaf)) {
  throw "MSI 不存在：$MsiPath"
}
if (-not (Test-Path -LiteralPath $PfxPath -PathType Leaf)) {
  throw "PFX 不存在：$PfxPath"
}
if (-not (Test-Path -LiteralPath $UpdaterKeyPath -PathType Leaf)) {
  throw "updater 私钥不存在：$UpdaterKeyPath"
}
if (-not (Test-Path -LiteralPath $SigntoolPath -PathType Leaf)) {
  throw "signtool 不存在：$SigntoolPath"
}
if (-not $PfxPassword) {
  throw '缺少 Authenticode 证书密码：传 -PfxPassword 或设置 WC_CODESIGN_PFX_PASSWORD。'
}
if (-not $UpdaterKeyPassword) {
  throw '缺少 updater 私钥密码：传 -UpdaterKeyPassword 或设置 TAURI_SIGNING_PRIVATE_KEY_PASSWORD。'
}

$msi = (Resolve-Path -LiteralPath $MsiPath).Path
$sigPath = "$msi.sig"

Write-Host "MSI=$msi"
Write-Host "SHA256_BEFORE=$((Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash)"

$signArguments = @(
  'sign', '/fd', 'SHA256',
  '/f', $PfxPath,
  '/p', $PfxPassword,
  '/d', 'WorldCreation Studio'
)
if ($TimestampUrl) {
  $signArguments += @('/tr', $TimestampUrl, '/td', 'SHA256')
}
$signArguments += $msi
& $SigntoolPath @signArguments
if ($LASTEXITCODE -ne 0) {
  throw "signtool sign 退出码 $LASTEXITCODE"
}

$signature = Get-AuthenticodeSignature -LiteralPath $msi
if ($signature.Status -ne 'Valid') {
  throw "Authenticode 状态不是 Valid：$($signature.Status) / $($signature.StatusMessage)"
}
Write-Host "AUTHENTICODE_STATUS=$($signature.Status)"
Write-Host "AUTHENTICODE_SIGNER=$($signature.SignerCertificate.Subject)"
Write-Host "SHA256_SIGNED=$((Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash)"

# `tauri build` 会自动带上 --app-version；手动签名必须显式传，否则 trusted
# comment 里的版本为空，开启 requireSignedVersion 的更新器会拒绝。
if (Test-Path -LiteralPath $sigPath) {
  Remove-Item -LiteralPath $sigPath -Force
}

$pnpm = Join-Path $env:LOCALAPPDATA 'wc-pnpm-shim\pnpm.cmd'
if (-not (Test-Path -LiteralPath $pnpm -PathType Leaf)) {
  $pnpm = (Get-Command pnpm.cmd -ErrorAction Stop).Source
}
Push-Location $repoRoot
try {
  & $pnpm -C apps/studio exec tauri signer sign `
    --private-key-path $UpdaterKeyPath `
    --password $UpdaterKeyPassword `
    --app-version $Version `
    $msi
  if ($LASTEXITCODE -ne 0) {
    throw "tauri signer sign 退出码 $LASTEXITCODE"
  }
} finally {
  Pop-Location
}

if (-not (Test-Path -LiteralPath $sigPath -PathType Leaf)) {
  throw "updater 签名未生成：$sigPath"
}
$sigLength = (Get-Item -LiteralPath $sigPath).Length
if ($sigLength -le 0) {
  throw "updater 签名为空：$sigPath"
}
Write-Host "UPDATER_SIG=$sigPath"
Write-Host "UPDATER_SIG_BYTES=$sigLength"
Write-Host 'SIGN_PIPELINE=OK'
