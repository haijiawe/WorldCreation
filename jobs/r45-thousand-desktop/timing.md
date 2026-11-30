# R45 千人人档耗时（2026-11-30）

机器：PC-20261125ICGY（Windows，PowerShell 7.6.4）。
二进制：`target\release\worldctl.exe`（release，R45 会话里已构建）。
门禁前置：`$env:TMP = %LOCALAPPDATA%\wc-test-temp`。

| 场景 | 命令 | tick | 墙钟 | 说明 |
|---|---|---|---|---|
| one-shot 一年 | `new --beings 1000` + `tick --ticks 8760` | 8,760 | **107 秒** | 含 `new`；单进程 |
| 12×730 分块 | `new` + 12 次 `tick --ticks 730` | 8,760 | **94 秒** | 12 次独立进程；不含 `new` |
| 对照：R32 同档（schema 31） | one-shot 一年 | 8,760 | 114.48 秒 | 旧读数，见 `jobs/r32-thousand-desktop/contract.md` §7 |

分块比 one-shot 略快，原因是每段只加载/保存一次、单次 `advance` 的 `WorldState::clone()` 峰值更低（R44 归因：克隆占 2.6%–19.4%）；这不是「分块更快」的普遍结论，只说明 1000 人一年这个规模下两者同量级。

12 段逐段读数见 `segments.csv`：每段 4,612–6,006 事件、3,155,125–3,225,695 次变更，第 12 段结束 `state_hash=133659c7…` 与 one-shot 逐位相同。
