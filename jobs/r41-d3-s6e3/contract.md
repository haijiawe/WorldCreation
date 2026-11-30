# R41 `S6-E3` 升 D3：分布级回放的口径裁定，兼 `S6-E7` 拆格方案

- 状态：进行中（2026-11-30）
- 上游：R39（分布级回放脚本与 25 项对照）、R40（基线收口）
- 依赖 job / 外部决策：用户 2026-11-30 口头授权「按已读定义自行裁定 D3 口径」
- 对应 `CAP-*`：`CAP-031`（气候、天气、环境退化）
- 目标 D 级：`S6-E3` **D2 → D3**；`S6-E7` **不变**（只出拆格方案）

## 1. 范围

### 做

1. **裁定「分布级回放算 D3 回放」**：逐条对 `docs/14` §5.2 的四件证据，并把「第 N 天为什么」这条要求落到 `rain_on` 纯函数与 `worldctl explain` 上。
2. **改 `docs/15-144-grid-audit.csv` 的 `S6-E3` 一行**：`project_level` `D2`→`D3`；`gap` 改写，把「回放是分布级、单日不可对照真实日期」写成**格子的边界**而不是待办；`design_status` 保持 `D` 不动（那是设计包状态）。
3. **同步 `docs/18`**：§2 的 25 个 D2 改 24 个、§3.1 结论改「已升 D3（R41）」、§5 结论改写并保留 2026-11-29 的历史判断。
4. **同步 `docs/16` 与 `docs/06`**：总数表 D2 25→24、D3 0→1，可推进 100→99；`CAP-031` 单元格补 R41。
5. **出 `S6-E7` 拆子格方案**（`jobs/r41-d3-s6e3/s6-e7-split-proposal.md`），**不改 CSV**：拆格是矩阵结构变更，要有独立决策。

### 不做

- 不改任何 `crates/**` 代码；本批零代码。
- 不动其他 143 格的等级。
- 不把 `S6-E3` 的「26–35 天 0‰ 过拟合风险」「真实 GIS 流域边界」写成已解决。
- 不因为 D3 从 0 变 1 而放宽任何别的格的定义。

## 2. 口径（裁定理由）

D3 判据（`docs/14` §5.2）= D2 + 真实数据或明确参照 + 校准记录 + 回放证据。逐条对 `S6-E3`：

| 要件 | 证据 | 位置 |
|---|---|---|
| 真实数据 | Alptal 1978–2025 逐日降水 17,521 天（EnviDat `10.16904/envidat.380`） | `docs/design/.../data/real/alptal_met.xlsx`、`tests/hydro-replay/data/alptal_daily.csv` |
| 明确参照 | 年雨 2,297.73 mm、湿日率 564.9‰、湿日均 11.1 mm、P99 59.9 mm、干段最大 36 天等 25 项 | `crates/world-sim/tests/data/alptal_daily_stats.json` |
| 校准记录 | 逐月湿日率、160 桶经验强度、15–36 天长旱风险表均由实测反解 | `crates/world-sim/CALIBRATION.md` §1.6 |
| 回放证据 | 8 seed × 6 年 = 17,520 天，7 组 25 项统计全部落在容差内；同 seed 逐位可重放 | `jobs/r39-hydro-distribution-replay/verification.md` §3 |
| 「第 N 天为什么」 | `rain_on(state, tick)` 是纯函数，任意 tick 可重算当天量、湿干状态、连旱天数与桶号；`worldctl explain` 走同一路径 | `crates/world-sim/src/nature/climate.rs`、`tools/dev/worldctl` |

**为什么「分布级」够了**：世界引擎生成的是**新世界**，不是历史重演。要求值级逐日对齐 Alptal，等于要求随机天气模型复现 1978–2025 的每一天——这在物理上是混沌系统的不可预测性，不是代码缺陷。而且引擎的 `day_index` 从 1978-01-01 起按 365 天/年推进，48 年累计偏移 12 天，日期本身就对不上。若把「值级」写进 D3 门槛，**任何随机天气模型都不可能 D3**，这会把 D3 变成「只能做历史重演」，与世界引擎的产品定位冲突。

所以 `S6-E3` 的 D3 含义限定为：**分布级回放通过 + 机制级可解释**。这条限定必须写进 `gap`，不能只在 job 里说。

## 3. 允许修改的路径

- `docs/15-144-grid-audit.csv`（只改 `S6-E3` 一行）
- `docs/18-d3-feasibility.md`
- `docs/16-remaining-work-queue.md`
- `docs/06-feature-matrix.md`（`CAP-031` 一处）
- `jobs/r41-d3-s6e3/**`

## 4. 验收命令

- `node -e` 校验 CSV 每行 15 字段、`S6-E3` 的 `project_level` 为 `D3`
- 统计 `project_level`：D1 75 / D2 24 / D3 1 / N/A 44，合计 144
- `just check-generated`、`just check-repo-map`（不改 schema 与契约，应无变化）

## 5. 回滚

`git revert` 本批文件；CSV 只动一行，回滚无副作用。

## 6. 判定

`S6-E3` 的 D3 是「分布级回放 + 机制级可解释」的 D3，不是「值级复现历史」。文档里任何地方出现「S6-E3 已可复现真实每一天」都是错的，必须改写。
