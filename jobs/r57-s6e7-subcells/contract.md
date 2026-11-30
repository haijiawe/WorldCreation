# R57 S6-E7 拆子格：矩阵结构落地

- job_id: `r57-s6e7-subcells`
- 状态: passed
- owner: dev-agent
- 开始: 2026-11-30
- 设计格: `S6-E7`（以及它的子格 `S6-E7a`…`S6-E7e`）
- CAP: 不新增；沿用 `CAP-050`/`CAP-120`/`CAP-121` 等既有能力

## 目标

按 R41 方案 B 给 `docs/15-144-grid-audit.csv` 加第 16 列 `subcells`，只填 `S6-E7`：

```text
E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2
```

整格 `project_level` 仍取子格最低等级，所以 `S6-E7` 仍是 D2。144 行与 8 尺度 × 18 系统的对称性
不变；子格等级可被审计脚本与统计脚本机器读取。

## 非目标

- 不把任何子格升 D3；`E7a` 的多年多 seed 回放、`E7e` 的真实年龄别 CFR/MMR/NMR 是后续批次。
- 不改 `S7-E7`（文明层文明法），不改其他 143 行等级。
- 不改代码、schema、命令、UI。
- 不改 `docs/15` 的 `gap` 事实，只加子格结构与一行说明。

## Owned paths

- `docs/15-144-grid-audit.csv`
- `docs/14-execution-spec-v2.md`（§5.1 列定义与子格规则）
- `docs/13-world-engine-core-rewrite.md`、`docs/16-remaining-work-queue.md`、`docs/18-d3-feasibility.md`
- `jobs/grid-audit-v2/verify-grid-audit.mjs`（只加 `subcells` 结构检查）
- `jobs/r41-d3-s6e3/s6-e7-split-proposal.md`（只加“已被 R57 采纳”的指针，不改方案正文）
- `jobs/r57-s6e7-subcells/**`

## 验收

1. CSV 145 行（表头 + 144 格）全部 16 列；只有 `S6-E7` 的 `subcells` 非空，其余为空。
2. `S6-E7` 的 `project_level=D2`，等于五个子格最低等级；五个子格 id/名称/等级可被脚本解析。
3. `node jobs/grid-audit-v2/verify-grid-audit.mjs` 仍 15 PASS / 0 FAIL（或新增 1 条
   `subcells` 检查后 16 PASS / 0 FAIL），分布不变 `D1 63 / D2 36 / D3 1 / N/A 44`。
4. `docs/14` §5.1 的列数与“整格取最低子格”规则同步；`docs/18` §3.2 指向 R57。
5. 不跑世界、不改代码；`verification.md` 记录实测与偏差。
