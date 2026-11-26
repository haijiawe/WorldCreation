# JOB-0123 验收：世界引擎设计基线入库（R0）

## 已实测

| 检查 | 命令 | 结果 |
|---|---|---|
| 设计包入库 | `robocopy <Downloads>\worldsim-p0 docs\design\world-engine-20261124 /E /XD .ruff_cache __pycache__` | 70 个文件 / 5.28 MB（不含缓存）；加 `README.md` 后 71 个 |
| 入口文件存在 | PowerShell `Test-Path` 逐条检查 12 个新增/引用路径 | 12/12 为 `True`（2026-11-25） |
| §0 过期说法清除 | `Select-String AGENTS.md -Pattern '蓝图阶段\|尚无可运行代码'` | 0 命中 |
| docs/03 停止追加 | `Select-String docs\03-implementation-plan.md -Pattern '停止追加'` | 1 命中 |
| docs/13 口径 | `Select-String docs\13-world-engine-core-rewrite.md -Pattern 'D3 = 0'` | 2 命中 |
| 设计包文件数 | `Get-ChildItem docs\design\world-engine-20261124 -Recurse -File` | 71（含新增 README） |

## 未验证

- 没有渲染/链接爬虫检查：Markdown 里的相对链接（尤其带中文文件名）只做了 `Test-Path` 的目标存在性，没有逐条解析每个链接。
- 没有跑 `cargo test`：本单按契约不改 `.rs`；代码测试属于 JOB-0124。
- 没有在真机浏览器打开 README；入口可读性只按 Markdown 结构检查。

## 偏差

- 本副本没有 `.git`，不能像 JOB-0122 那样绑定提交哈希与 `git revert` 回滚点；回滚以 `contract.md` §回滚 的文件清单为准。
- 设计包整包入库包含 `旧资料/`（旧版本设计）。这是“整包”的一部分，没有删除；由 `docs/design/world-engine-20261124/README.md` 说明“只读、旧版本不是当前口径”，避免读者误读。
- `docs/06` 顶部新增第二本账口径，但没有改 95 条 CAP 的任何一行；CAP 的“部分交付”判定留到 R 批次完成后再重判。

## 剩余风险

- `docs/03` 停止追加后，仍可能有旧文档链接指向它作为“当前计划”；README 与 AGENTS 已改为指向 13/14，但旧链接没有全仓清理。
- 设计包 5.28 MB（含 `data/real` 与 `out`）会增大仓库；这是“整包入库”的明确选择，不是遗漏。
- `AGENTS.md` 的“`crates/` 下 14 个 crate / 47 系统 / 3,670 测试”来自 `HANDOVER.md` 的最近记录与 `crates/world-sim` 的 `SYSTEM_ID` 计数（47 个），本轮未重跑；若后续测试数变化，需要更新 §0，不能让它变成新的过期信息。

## 绑定

| 项 | 值 |
|---|---|
| 记录时间 | 2026-11-25 |
| 代码改动 | 无（本单只改文档） |
| 新增文件 | `docs/design/world-engine-20261124/**`、`docs/13`、`docs/14`、`docs/adr/ADR-0004-*.md`、本 job 两文件 |
| 修改文件 | `AGENTS.md`、`README.md`、`HANDOVER.md`、`docs/02`、`docs/03`、`docs/06`、`docs/09`、`docs/12` |
| 回滚 | 按 `contract.md` §回滚 删除新增、恢复六处编辑；无 schema/存档影响 |
