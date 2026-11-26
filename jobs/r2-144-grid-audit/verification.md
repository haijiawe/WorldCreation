# 验收：R2 · 144 格审计矩阵

日期：2026-11-25（本机 Windows，无 .git，无 PowerShell 7，未运行 `just`）
产出：`docs/15-144-grid-audit.csv`（144 数据行 + 1 表头）
生产代码改动：**零**（本批只新增 `docs/15-*.csv` 与 `jobs/r2-144-grid-audit/`）

## 1. 实测（脚本原文输出）

验证脚本：`.tmp/verify-grid.mjs`（临时，不入库），运行命令：

```powershell
node .tmp/verify-grid.mjs "E:/GitHub/我的项目/WorldCreation-main"
```

**退出码 0。** 原始输出保存在 `jobs/r2-144-grid-audit/evidence/grid-audit-verify.txt`：

```text
CHECK 1 表头（10 列，列名与列序）: PASS
CHECK 2 行数: 审计=144 设计包=144 PASS
CHECK 3 逐格比对（scale_id/scale/system_id/system/status_code 逐列且顺序一致）: PASS 144/144 一致，0 处不符
CHECK 4 d_level 取值域 {D1,D2,D3,缺,N/A}: PASS
  d_level 分布: {"D1":62,"N/A":44,"D2":24,"缺":14}
CHECK 5 D3 格数（必须为 0）: 0 PASS
CHECK 6 data_evidence 无空格子: PASS
CHECK 7 等级与证据一致性: PASS
CHECK 8 code_evidence 指针存在性（文件存在 + 行号在范围内 + 非空行）: 共验证 160 条，失败 0 条 PASS
CHECK 9 N/A 格的不适用理由非空: PASS
CHECK 10 next_batch 取值域 {R3,R4,R5,R6,R7,后续,-}: PASS
CHECK 11 每尺度 18 格: PASS {"S0":18,"S1":18,"S2":18,"S3":18,"S4":18,"S5":18,"S6":18,"S7":18}

SUMMARY 检查项=11 失败=0 退出码=0
```

## 2. d_level 分布

| d_level | 格数 | 说明 |
|---|---|---|
| D1 | 62 | 有字段/单测/单点实现或机制不完整 |
| D2 | 24 | 有代码 + 参数 + 失败路径 + 测试 |
| D3 | 0 | 全仓无"代码 + 真实数据校准 + 回放"三件套 |
| 缺 | 14 | 该尺度下这一格没有实现 |
| N/A | 44 | 设计包标 N/A 且理由成立，照抄原 note |
| 合计 | 144 | |

与设计包计划值的迁移关系（`设计包状态 -> 实判`）：

| 迁移 | 格数 | 解读 |
|---|---|---|
| D → D1 | 38 | 设计包写"最小设计"，代码侧确实只有薄实现 |
| D → D2 | 20 | 代码已超出"最小设计" |
| D → 缺 | 2 | 见 §5 第 1 项 |
| P → D1 | 24 | 设计包写"详细设计"，但代码侧没到 D2 |
| P → D2 | 4 | S6/S7 的 E6、E8 |
| P → 缺 | 12 | S2/S3/S5 的 E5、S5 的 E6–E11，见 §5 第 2 项 |
| N/A → N/A | 44 | 理由成立 |

结论：**设计包 40 格 `P` 中只有 4 格在代码里真到 D2**，其余 36 格是"设计了但没实现到 D2"。这正是设计包 `P` 不能直接当 `d_level` 的理由。

## 3. D2 的支撑（判 D2 必须能指出测试）

24 格 D2 中，20 格在 `code_evidence` 里直接带了测试文件指针；另 4 格（S6/E0、S7/E0、S6/E2、S7/E2）的测试是**内联** `#[cfg(test)]` 块，证据列中已指向该块起始行（`crates/world-domain/src/calendar.rs:464`、`crates/world-sim/src/material.rs:1059`）。

D2 的系统分布：E13 运行/存档 8 格、E15 验证/校准 8 格、E0 时间 2 格、E2 物质 2 格、E6 认知 2 格、E8 经济 2 格。E13/E15 的 D2 与 `docs/13` §4.3 的 `D2*` 一致（有机制、参数、失败路径与测试，但没有真实数据校准）。

## 4. D3 = 0 的理由

`docs/13` §4.3 已给出口径：E13/E15 有代码和回放但没有真实数据校准；E8 有市场但没有真实价格校准；E3 连水循环都没有。本批独立复核：`redshift`/`cmb`/`watershed`/`soil_water`/`infiltration`/`manning`/`plate_tectonic`/`seir`/`order_book`/`power_grid`/`water_network` 在 `crates/` 下全部 0 命中，没有任何一格同时具备代码、真实数据校准和回放证据。**判 D3 = 0 格。**

## 5. 拿不准的格（不藏）

1. **S0/E16 创作/模组、S0/E12 交互——判 D1。** 这两格的"实现"是通用内容包（`world-content`）和只读投影，不是宇宙背景专用的。若严格要求"该尺度专属实现"，它们应判 `缺`。我判 D1 的理由是它们确实为该尺度提供入口，只是不专属。
2. **`缺` 的 14 格逐格列出**：S1/E1、S1/E2（设计包 D）、S2/E5、S3/E3、S3/E5、S4/E3、S4/E4、S4/E5、S5/E6、S5/E7、S5/E8、S5/E9、S5/E10、S5/E11（设计包 P，共 12 格）。判缺的共性理由：这些尺度下没有该系统的**尺度专属实现**——社会/经济/制度系统全部跑在 S6/S7 的 `WorldState` 上，星系/恒星/行星系统尺度没有任何实体承载它们。但"行星尺度的社会能否由 S6/S7 的实现来表达"属于**设计口径问题**，本批按下限判 `缺`，宁可低判不高判。

3. **S4/E3、S4/E4、S4/E5（行星系统尺度的气候/地质/生态）判 `缺`。** 这三格在代码里由 L2/L3/L4 生成层产出、但挂在行星（S5）实体上，不挂在行星系统（S4）实体上。判 `缺` 是尺度归属判断，不是"没有气候代码"。
4. **`data_evidence` 全列 44+100 格全部写 `无`。** 这**不是**偷懒：`crates/world-domain/src/units.rs:143` 的注释提到"calibrated 58.8 mm runoff depth"，但那是 R3 水文核心要引入的单位口径，当前**没有任何真实数据被代码消费**。全仓没有任何格具备 REAL 权威的数据校准记录，所以没有任何一格能写具体数据。
5. **E15 验证/校准在 S0–S4 判 D2。** 依据是 `crates/world-math/tests/frozen_vectors.rs` 与 `crates/world-sim/tests/determinism.rs` 覆盖全尺度确定性；但"验证"是横切能力，把它分摊到每一个尺度格本身是一种归账约定，不是每格都有独立的验证器。

## 6. 推断（未经命令验证）

- `next_batch` 的取值按 `docs/13` §7 的批次职责分配（水→R3、接 `world-sim`→R4、语义回放→R5、供水网/市场订单/千智能体→R6、S0–S2 宇宙与 SEIR→R7），属**推断**，不是实测。
- `缺` 与 `D1` 的边界依赖 `docs/13` §4.3 的 18 系统粗判作交叉校验，属**文档依据 + 代码抽查**，未做逐文件全量语义审计。

## 7. 未验证

- 未运行任何 `cargo` 命令（本批只读代码，不做编译验证，契约允许上限 2 次，实际 0 次）。
- 未验证 `code_evidence` 指向的行**内容**是否恰好是该格的实现（脚本只验证文件存在、行号在范围内、非空行）。行内容靠人工阅读确认。
- 未做逐文件全量语义审计：18 个系统 × 160 条指针是抽样阅读 + 关键词存在性探测（见 §4），不是穷举。

## 8. 偏差与剩余风险

- **偏差**：`docs/13` §7.1 写的列名是 `scale_id,system_id,status,d_level,code_evidence,data_evidence,gap,next_batch`（8 列），本批按任务书给定的 10 列（多了 `scale`、`system`，`status` 改名 `status_code`）执行。两者语义一致，10 列版可与设计包 CSV 直接对齐。需要回填 `docs/13` 时以本表的列定义为准。
- **剩余风险**：`d_level` 的 D1/D2 边界有主观成分；若后续批次把某格做到 D2，需要重判该行而不是沿用本表。

## 9. 改动文件

| 文件 | 类型 |
|---|---|
| `docs/15-144-grid-audit.csv` | 新建（144 数据行 + 表头） |
| `jobs/r2-144-grid-audit/contract.md` | 新建 |
| `jobs/r2-144-grid-audit/verification.md` | 新建（本文件） |
| `jobs/r2-144-grid-audit/evidence/grid-audit-verify.txt` | 新建（脚本原始输出） |

临时产物（不入库）：`.tmp/verify-grid.mjs`、`.tmp/grid-table.json`。