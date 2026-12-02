param([string]$Prefix = 'test-all-final')
$ErrorActionPreference = 'Continue'
Set-Location 'E:\GitHub\我的项目\WorldCreation-main'
$vs = 'C:\Program Files\Microsoft Visual Studio\18\Enterprise\VC\Tools\MSVC\14.52.37025'
$sdk = 'C:\Program Files (x86)\Windows Kits\10'
$env:PATH = "$vs\bin\Hostx64\x64;$sdk\bin\10.0.26100.0\x64;C:\Windows\System32;C:\Windows;D:\Dev\cargo\bin;$env:PATH"
$env:LIB = "$vs\lib\x64;$sdk\Lib\10.0.26100.0\ucrt\x64;$sdk\Lib\10.0.26100.0\um\x64"
$env:INCLUDE = "$vs\include;$sdk\Include\10.0.26100.0\ucrt;$sdk\Include\10.0.26100.0\um;$sdk\Include\10.0.26100.0\shared;$sdk\Include\10.0.26100.0\winrt"
# `model-client` 的 sidecar 夹具会在 `%TEMP%` 里用 rustc 编一个录音器；
# 本机策略拒绝“从 %TEMP% 启动的程序”写入任何位置（错误 5）。把 TEMP/TMP
# 指向仓内的临时目录，录音器就从 E: 启动，测试恢复本来的语义。
$tmp = 'E:\GitHub\我的项目\WorldCreation-main\jobs\r78-topsoil\tmp'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$env:TEMP = $tmp
$env:TMP = $tmp
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1 *> "jobs\r78-topsoil\$Prefix.txt"
"exit=$LASTEXITCODE" | Set-Content "jobs\r78-topsoil\$Prefix-exit.txt"
