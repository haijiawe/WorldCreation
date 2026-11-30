# R53 世界层台账终局（C 类 6 格）

## 1. 目标

把世界层 36 格里剩下的 C 类 6 格（`S6-E14`/`S7-E14` 内容/素材/表现、`S6-E15`/`S7-E15` 验证/校准/不确定性、`S6-E17`/`S7-E17` 伦理/法律/安全）逐格判终局，不再留在「后续」队列里。

`docs/15-144-grid-audit.csv` 是设计矩阵的审计表，`design_status` 与设计包 `docs/design/world-engine-20261124/设计矩阵.csv` 逐行对齐，**设计包只读，不改数字与结论**。因此本批只改 `project_level` 之外的叙事列（`gap`/`next_batch`/`updated_on`），不改 `design_status`；E14/E17 保留 D1，不判 N/A——「不做」是产品决定，不是把设计格抹掉。

## 2. 判定

| 格 | 判定 | 理由 |
|---|---|---|
| `S6-E14` / `S7-E14` | **不做，保留 D1** | 表现层（2.5D/3D、LOD、资产管线、渲染）由产品前端负责，不是模拟系统；内容包只做数据与规则（`CAP-127`），不做画面。 |
| `S6-E17` / `S7-E17` | **不做，保留 D1** | 合规清单不是模拟系统；运行时安全在 `agent-runtime` 的审批/ACL/预算/不可信输入隔离（`CAP-104`），内容分级、PII、数据许可尚未成体系，留作横切 backlog。 |
| `S6-E15` / `S7-E15` | **保留 D1，转横切 backlog（OPEN-49）** | 误差预算、参数敏感度扫描、误差传播链、不确定度报表都不存在；只有 `world-math` 的定点超越函数冻结向量与 `world-sim` 的确定性测试。不按单格立项，触发条件写进 OPEN-49。 |

## 3. 允许修改的路径

- `docs/15-144-grid-audit.csv`（只改上述 6 行的 `gap`/`next_batch`/`updated_on`；顺手修 R52 两行的 `design_status` 与千分位逗号）
- `docs/09-open-decisions.md`（新增 OPEN-49）
- `docs/13-world-engine-core-rewrite.md`（R53 小节）
- `docs/16-remaining-work-queue.md`（队列与总数说明）
- `docs/17-design-baseline-audit.md`（追记当前分布，如需要）
- `jobs/r53-c-grid-ledger/**`

## 4. 明确不做

- 不改 `docs/design/world-engine-20261124/**` 的任何数字与结论。
- 不改 `jobs/grid-audit-v2/verify-grid-audit.mjs`；它的 `7-d3-zero` 是 R41 之前的旧口径（当前 D3=1 是 R41 的正式裁定），`6-evidence-paths` 的 36 条裸文件指针是 R46–R51 累积的旧账，均不在本批范围内。
- 不写代码、不改 schema、不改 `state_hash`、不重跑六臂。

## 5. 验收

- 6 行的 `gap` 都能独立回答「为什么不做/为什么保留 D1」。
- `docs/15` 仍是 15 列、144 行、`cell_id` 全覆盖；`project_level` 分布不变（D1 63 / D2 36 / D3 1 / N/A 44）。
- `node jobs/grid-audit-v2/verify-grid-audit.mjs`：`1b-field-count`、`3b-matrix-aligned`、`9-na-consistent` 必须 PASS；`7-d3-zero` 与 `6-evidence-paths` 的失败必须逐条解释为旧口径/旧账，不得新增失败项。
- 144 格审计的 6 格改动可用 `git diff docs/15-144-grid-audit.csv` 逐行复核。
