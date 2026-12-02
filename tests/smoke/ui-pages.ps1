#requires -Version 7.0
<#
.SYNOPSIS
  逐页 UI 点击回归：启动真实的 Tauri/WebView2 宿主，按页面与分区逐个点击并断言。

.DESCRIPTION
  这个脚本不 mock IPC，也不只做静态检查：
  1. 用 worldctl 造两个真实世界；
  2. 启动 studio-host.exe，并只给本次进程打开 WebView2 的 CDP 端口；
  3. 由 ui-pages.mjs 依次点击六个主导航、切换一次世界、点完世界页七个分区；
  4. 每一步等待页面根节点/面板 active，并保存截图和 JSON 报告。

  失败退出码：0 通过；1 断言/启动失败；2 缺少前置产物。
#>
[CmdletBinding()]
param(
  [string]$ExePath = $env:STUDIO_EXE,
  [string]$WorldctlPath = $env:WORLDCTL_EXE,
  [string]$DataDir,
  [string]$OutDir,
  [int]$Port = 9333,
  [int]$TimeoutSeconds = 90,
  [switch]$SkipSeed
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $OutDir) { $OutDir = Join-Path $repoRoot '.tmp\ui-pages' }
if (-not $DataDir) { $DataDir = Join-Path $OutDir 'data' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

function Resolve-FirstFile {
  param([string[]]$Candidates, [string]$Label)
  foreach ($candidate in $Candidates) {
    if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
      return (Resolve-Path -LiteralPath $candidate).Path
    }
  }
  throw "找不到 $Label；已查找：$($Candidates -join ', ')"
}

function Invoke-Worldctl {
  param([string]$Worldctl, [string]$WorldDir, [int]$Seed, [string]$Name)
  $output = & $Worldctl new --world-dir $WorldDir --seed $Seed --archetype realistic_earth --name $Name 2>&1
  $code = $LASTEXITCODE
  $output | ForEach-Object { Write-Host $_ }
  if ($code -ne 0) { throw "worldctl new 退出码 $code（$WorldDir）" }
  $jsonLine = $output | Where-Object { $_ -match '^\{"' } | Select-Object -Last 1
  if (-not $jsonLine) { throw "worldctl new 没有输出 JSON（$WorldDir）" }
  $world = $jsonLine | ConvertFrom-Json
  if (-not $world.world_id) { throw "worldctl new 输出缺少 world_id（$WorldDir）" }
  # Studio 的 list_worlds 把 worlds/ 下的目录名当成 WorldId：
  # 先用临时目录生成，再按真实 id 改名，否则索引会以 INTERNAL 拒绝。
  $finalDir = Join-Path (Split-Path -Parent $WorldDir) $world.world_id
  Move-Item -LiteralPath $WorldDir -Destination $finalDir
  Write-Host "worldctl: $($world.world_name) -> $finalDir"
}

if (-not $ExePath) {
  $cargoCandidates = @()
  if ($env:CARGO_TARGET_DIR) {
    $cargoCandidates = @(
      (Join-Path $env:CARGO_TARGET_DIR 'debug\studio-host.exe'),
      (Join-Path $env:CARGO_TARGET_DIR 'release\studio-host.exe')
    )
  }
  $ExePath = Resolve-FirstFile -Label 'studio-host.exe' -Candidates (@(
    (Join-Path $repoRoot 'apps\studio\src-tauri\target\debug\studio-host.exe'),
    (Join-Path $repoRoot 'apps\studio\src-tauri\target\release\studio-host.exe'),
    (Join-Path $repoRoot 'target\debug\studio-host.exe'),
    (Join-Path $repoRoot 'target\release\studio-host.exe')
  ) + $cargoCandidates)
}
if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
  throw "studio-host.exe 不存在：$ExePath"
}

$nodeExe = (Get-Command node -ErrorAction SilentlyContinue).Source
if (-not $nodeExe) {
  $nodeExe = 'D:\Dev\nodejs\node.exe'
}
if (-not (Test-Path -LiteralPath $nodeExe -PathType Leaf)) {
  throw '找不到 node.exe；请把 Node 26 放到 PATH，或设置 NODE_EXE。'
}

if (-not $SkipSeed) {
  if (-not $WorldctlPath) {
    $cargoWorldctl = @()
    if ($env:CARGO_TARGET_DIR) {
      $cargoWorldctl = @(
        (Join-Path $env:CARGO_TARGET_DIR 'release\worldctl.exe'),
        (Join-Path $env:CARGO_TARGET_DIR 'debug\worldctl.exe')
      )
    }
    $WorldctlPath = Resolve-FirstFile -Label 'worldctl.exe' -Candidates (@(
      (Join-Path $repoRoot 'target\release\worldctl.exe'),
      (Join-Path $repoRoot 'target\debug\worldctl.exe')
    ) + $cargoWorldctl)
  }
  if (Test-Path -LiteralPath $DataDir) {
    $resolvedData = (Resolve-Path -LiteralPath $DataDir).Path
    $resolvedTmp = (Resolve-Path -LiteralPath (Join-Path $repoRoot '.tmp')).Path
    if (-not $resolvedData.StartsWith($resolvedTmp, [StringComparison]::OrdinalIgnoreCase)) {
      throw "拒绝删除不在 .tmp 下的数据目录：$resolvedData"
    }
    Remove-Item -LiteralPath $resolvedData -Recurse -Force
  }
  New-Item -ItemType Directory -Path (Join-Path $DataDir 'worlds') -Force | Out-Null
  Invoke-Worldctl -Worldctl $WorldctlPath -WorldDir (Join-Path $DataDir 'worlds\.seed-a') -Seed 7 -Name 'UI Regression A'
  Invoke-Worldctl -Worldctl $WorldctlPath -WorldDir (Join-Path $DataDir 'worlds\.seed-b') -Seed 11 -Name 'UI Regression B'
}

$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Port)
try {
  $listener.Start()
  $listener.Stop()
} catch {
  throw "端口 $Port 已被占用；先停止旧的 studio-host 进程。"
}

$stdoutLog = Join-Path $OutDir 'host.stdout.log'
$stderrLog = Join-Path $OutDir 'host.stderr.log'
$oldData = $env:WORLDCREATION_DATA_DIR
$oldCdp = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$process = $null
$exitCode = 1

try {
  $env:WORLDCREATION_DATA_DIR = $DataDir
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port"
  $process = Start-Process -FilePath $ExePath -WorkingDirectory $repoRoot -PassThru `
    -RedirectStandardOutput $stdoutLog -RedirectStandardError $stderrLog

  $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
  $ready = $false
  while ((Get-Date) -lt $deadline) {
    if ($process.HasExited) {
      throw "studio-host 提前退出，退出码 $($process.ExitCode)；stderr：`n$(Get-Content -LiteralPath $stderrLog -Tail 40 -ErrorAction SilentlyContinue | Out-String)"
    }
    try {
      $targets = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/json/list" -TimeoutSec 1
      if ($targets | Where-Object { $_.type -eq 'page' }) {
        $ready = $true
        break
      }
    } catch {
      # WebView2 还在启动，继续等。
    }
    Start-Sleep -Milliseconds 250
  }
  if (-not $ready) {
    throw "等待 WebView2 CDP 端口 $Port 超时（$TimeoutSeconds 秒）"
  }

  & $nodeExe (Join-Path $PSScriptRoot 'ui-pages.mjs') --port $Port --out $OutDir 2>&1 |
    Tee-Object -FilePath (Join-Path $OutDir 'node.log') |
    ForEach-Object { Write-Host $_ }
  $exitCode = $LASTEXITCODE
} catch {
  Write-Host "ERROR: $($_.Exception.Message)"
  $exitCode = 2
} finally {
  if ($process -and -not $process.HasExited) {
    $null = $process.CloseMainWindow()
    if (-not $process.WaitForExit(5000)) {
      Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    }
  }
  $env:WORLDCREATION_DATA_DIR = $oldData
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $oldCdp
}

if ($exitCode -ne 0) {
  Write-Host '--- host.stderr.log ---'
  Get-Content -LiteralPath $stderrLog -Tail 60 -ErrorAction SilentlyContinue | ForEach-Object { Write-Host $_ }
  Write-Host "UI PAGES: FAIL (exit $exitCode)"
  exit $exitCode
}

Write-Host "UI PAGES: PASS（报告：$(Join-Path $OutDir 'ui-pages.json')）"
exit 0
