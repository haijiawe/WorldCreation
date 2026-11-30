# R54 台账卫生：审计口径升级与 36 条证据指针补齐（r54-grid-audit-hygiene）

## 1. 身份与状态

- job_id：`r54-grid-audit-hygiene`
- 状态：completed（2026-11-30 收口：审计 15 PASS / 0 FAIL，565 处指针全部有效；负数测试 14/1 证明新 D3 检查会拦缺证据）
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R53（`jobs/r53-c-grid-ledger/` 记录了两条 FAIL：`7-d3-zero` 旧口径、`6-evidence-paths` 36 条旧指针）；R41（`S6-E3` 正式判 D3 的裁定）；无外部决策
- 是否可与其他 job 并行：no；本批只改审计脚本与 `docs/15` 的指针字段，但两条 FAIL 的收口必须一次完成
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

把 `node jobs/grid-audit-v2/verify-grid-audit.mjs` 从 **PASS 13 / FAIL 2** 收口到 **PASS 15 / FAIL 0**，且不是靠删断言：

1. **`7-d3-zero` 旧口径升级为 `7-d3-evidence`**：R41 已正式把 `S6-E3` 判 D3，要求 D3=0 与现行裁定冲突。新断言改为「每个 D3 格的 code/test/data/calibration/replay 五列都不得为 `none`」，把旧断言从“数量必须为 0”升级成“D3 必须带全证据包”，比旧断言更严格。
2. **`6-evidence-paths` 36 条旧指针补齐**：`docs/15-144-grid-audit.csv` 中 R46–R51 回填的 code/test 证据里，裸文件名、缺行号、JSON 文件指针共 36 处；逐条换成真实存在的 `文件:行`，不改等级、不改 `gap`、不改设计包。

## 3. 允许修改 / 明确不改

**允许修改**

- `jobs/grid-audit-v2/verify-grid-audit.mjs`（只改第 7 条检查，并补注释说明 R41 后的口径）
- `docs/15-144-grid-audit.csv`（只改 10 行的 `code_evidence`/`test_evidence`，以及这些行的 `updated_on`）
- `jobs/r54-grid-audit-hygiene/{contract.md,verification.md,grid-audit.txt}`
- `docs/13`（R54 小节）、`docs/16`（队列与基线）、`docs/17`（审计追记）、`README.md`（一段）、`AGENTS.md`（只改与 R54 相关的一句，若需要）

**明确不改**

- `docs/design/world-engine-20261124/` 设计包（只读）
- 任何 `crates/`、`tests/`、`tools/` 代码；不改 schema、快照、哈希、六臂
- 不改任何 `project_level` 与 `design_status`
- 不修 44 格 N/A 的判断，不新增/删除设计格
- 不改 `docs/14` 的 CSV 列定义（15 列不变）

## 4. 验收命令

```powershell
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

出口：`PASS 15 / FAIL 0`，exit 0；`project_level` 分布仍为 **D1 63 / D2 36 / D3 1 / N/A 44**；D3 格 `S6-E3` 的五列证据均非 `none`。

辅助检查：

```powershell
git diff --stat
git diff -- docs/15-144-grid-audit.csv
```

确认只改证据指针与 `updated_on`，不出现等级变化。

## 5. 失败路径

- 若某条指针找不到真实文件或行号，必须回到代码/证据文件确认，不允许用 `:1` 充数；找不到就保留 FAIL 并在 `verification.md` 记录，不得改弱断言。
- 若新 `7-d3-evidence` 让 `S6-E3` 失败，说明 `docs/15` 的 D3 证据包本身不完整，应回填 `S6-E3` 的证据，而不是把 D3 降级。
- 若审计脚本升级后其他 13 条检查出现新 FAIL，先停下核对是否本批引入；本批不扩大修范围。

## 6. 回滚

只回滚 `jobs/grid-audit-v2/verify-grid-audit.mjs` 与 `docs/15-144-grid-audit.csv` 两个文件到本批提交前版本；无状态、无 schema、无数据迁移。

## 7. 非目标

- 不做宇宙层 64 格、不做世界层 D3 校准、不新增模拟系统。
- 不修 `docs/15` 里除这 10 行以外的任何行。
- 不把 `7-d3-zero` 简单删掉，也不把 `6-evidence-paths` 的严格程度降低（例如允许裸文件名）。
