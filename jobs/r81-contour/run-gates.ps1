$ErrorActionPreference = 'Continue'
Set-Location 'E:\GitHub\我的项目\WorldCreation-main'
$vs = 'C:\Program Files\Microsoft Visual Studio\18\Enterprise\VC\Tools\MSVC\14.52.37025'
$sdk = 'C:\Program Files (x86)\Windows Kits\10'
$env:PATH = "$vs\bin\Hostx64\x64;$sdk\bin\10.0.26100.0\x64;C:\Windows\System32;C:\Windows;D:\Dev\cargo\bin;D:\Dev\Git\cmd;C:\Users\MSUser\AppData\Local\Microsoft\WinGet\Packages\Casey.Just_Microsoft.Winget.Source_8wekyb3d8bbwe;$env:PATH"
$env:LIB = "$vs\lib\x64;$sdk\Lib\10.0.26100.0\ucrt\x64;$sdk\Lib\10.0.26100.0\um\x64"
$env:INCLUDE = "$vs\include;$sdk\Include\10.0.26100.0\ucrt;$sdk\Include\10.0.26100.0\um;$sdk\Include\10.0.26100.0\shared;$sdk\Include\10.0.26100.0\winrt"
$env:CARGO_TARGET_DIR = 'D:\hearth-target'
$tmp = 'E:\GitHub\我的项目\WorldCreation-main\jobs\r81-contour\tmp'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$env:TEMP = $tmp
$env:TMP = $tmp
$just = 'C:\Users\MSUser\AppData\Local\Microsoft\WinGet\Packages\Casey.Just_Microsoft.Winget.Source_8wekyb3d8bbwe\just.exe'

function Gate([string]$name, [scriptblock]$body) {
    & $body *> "jobs\r81-contour\$name.txt"
    $code = $LASTEXITCODE
    "exit=$code" | Set-Content "jobs\r81-contour\$name-exit.txt"
    Write-Output "$name exit=$code"
}

Gate 'fmt-check' { cargo fmt --all --check }
Gate 'world-golden' { & $just world-golden }
Gate 'kernel-vectors' { & $just kernel-vectors }
Gate 'check-generated' { & $just check-generated }
Gate 'repo-map' { & $just repo-map }
Gate 'check-repo-map' { & $just check-repo-map }
Gate 'check-boundaries' { & $just check-boundaries }
Gate 'check-assets' { & $just check-assets }
Gate 'grid-audit' { & 'C:\Users\MSUser\AppData\Local\Doubao\User Data\sandbox_runtime\bases\fa694f517e5995233c80a9a8db5212c2\node\node.exe' jobs\grid-audit-v2\verify-grid-audit.mjs }
"all done" | Set-Content jobs\r81-contour\gates-done.txt
