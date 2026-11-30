# R53 世界层台账终局验证（r53-c-grid-ledger）

## 1. 结论

- `S6-E14`/`S7-E14`、`S6-E17`/`S7-E17` 判**不做，保留 D1**；`S6-E15`/`S7-E15` 保留 D1，转**横切 backlog（OPEN-49）**。世界层 36 格里 A 类 8 格、B 类 2 格已全部 D2，C 类 6 格至此都有终局判定，不再挂「后续」。
- `project_level` 分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**。E14/E17 不判 N/A，因为 `docs/15` 的 `design_status` 必须与只读设计包 `设计矩阵.csv` 逐行一致（D/P），「不做」写在 `gap` 里；把设计格改成 N/A 会篡改设计包结论。
- 本批无代码、无 schema、无状态哈希、无六臂改动。

## 2. 逐格判定

| 格 | 原 gap | 新 gap（摘要） | next_batch |
|---|---|---|---|
| `S6-E14` | 无 2.5D/3D、LOD 表现、资产管线 | 表现层不是模拟系统，由产品前端负责；内容包只做数据（CAP-127），不做画面；明确不推进 | `-` |
| `S7-E14` | 同上 | 文明尺度的外观/资产/渲染同样归前端；不推进 | `-` |
| `S6-E17` | 内容分级、PII、数据许可未成体系 | 合规清单不是模拟系统；运行时安全在 agent-runtime（CAP-104）；不按模拟格推进 | `-` |
| `S7-E17` | 同上 | 文明尺度没有独立伦理/法律运行时代码；安全能力仍在 agent-runtime；不推进 | `-` |
| `S6-E15` | 无误差预算/敏感度链 | 横切 backlog（OPEN-49）：无误差预算、参数敏感度扫描、误差传播链、不确定度报表；触发条件与建议工具写在 gap 与 OPEN-49 | `OPEN-49` |
| `S7-E15` | 同上 | 同上 | `OPEN-49` |

## 3. 校验

`node jobs/grid-audit-v2/verify-grid-audit.mjs`：**PASS 13 / FAIL 2**，原始输出 `jobs/r53-c-grid-ledger/grid-audit.txt`。

- 本批修的：`1b-field-count` 从 15/16 变为全 15（R52 的「1,000 tick」千分位逗号已去掉）；`3b-matrix-aligned` 从 5 处不一致变为 0（R52 的 `S6-E11`/`S7-E11` `design_status` 已对齐矩阵的 P/D）；`9-na-consistent` 保持 PASS（44/44）。
- 仍然 FAIL 的 2 条，都是**旧口径/旧账，不是本批引入**：
  - `7-d3-zero`：脚本要求 D3=0，这是 R41 之前的口径；R41 已正式把 `S6-E3` 判 D3，当前 D3=1 是预期状态。改脚本才能消红，但 `jobs/g1-stale-next-batch/contract.md` 明确禁止「改校验脚本去迁就数据」，故保留并在 `docs/09`/`docs/13` 记录口径差。
  - `6-evidence-paths`：36 条裸文件指针（只有路径、没有 `:行号`）来自 R46–R51 的 CSV 回填，本批只修了 R52 自己的 E11/E10 行；其余 36 条属于旧账，不在 R53 的 6 格范围内。逐条清单可用 `.tmp/r53-badrefs.mjs` 复现（输出 36 行）。

## 4. 改动文件

- `docs/15-144-grid-audit.csv`：6 行 `gap`/`next_batch`/`updated_on`；R52 的 E10/E11 四行顺手修 `design_status` 与千分位逗号。
- `docs/09-open-decisions.md`：新增 OPEN-49。
- `docs/13-world-engine-core-rewrite.md`：R53 小节。
- `docs/16-remaining-work-queue.md`：C 类终局与计数说明。
- `jobs/r53-c-grid-ledger/{contract.md,verification.md,grid-audit.txt}`。

## 5. 未验证 / 风险

- 没有逐条修 36 个旧证据指针；它们不影响格子的 D 级判断，但会让 `6-evidence-paths` 长期红。建议单开一个文档卫生批次，不要混进 R52/R53。
- `7-d3-zero` 需要一次「校验脚本口径升级」才能消红；升级时要把「D3 必须有 data/calibration/replay 三列非 none」写成新断言，而不是简单删掉旧断言。
- E14/E17 的「不做」是产品范围判断，不是设计包结论；未来若产品要做 3D 表现或合规运行时，应新开批次并改设计包，不在本表里把 D1 偷改成 D2/N/A。
