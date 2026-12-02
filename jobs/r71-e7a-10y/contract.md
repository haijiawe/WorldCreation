# R71 契约：E7a 十年多 seed 矩阵

## 0. 批次

- 批次目录：`jobs/r71-e7a-10y/`
- 上游：R66（E7a 3 年 / 1 年矩阵）、R70（期间账本与暴露人年）
- 设计格：`S6-E7` 的子格 `E7a`（人口率）
- CAP：`CAP-050`
- OPEN：`OPEN-44` 的“多年人口校准缺 8 seed × 10 年”边界
- 目标：用 R70 的 `demography.period` 把 E7a 的矩阵补到 **28 人 × 10 年 × 8 seed** 与
  **1000 人 × 10 年 × 8 seed**，给出每世界与合并的暴露人年、CBR/CDR、18 个年龄带死亡率，
  验证 10 年尺度上 R70 的期间口径仍与 `being.born` / `being.died` 对账，并给 D3 裁定提供完整矩阵。
- D 级：**不自行升 D3**。本批只补证据；`S6-E7a`/`S6-E7e` 仍 D2，是否接受该矩阵为 D3
  由用户裁定。

## 1. 允许修改

- `jobs/r71-e7a-10y/`（契约、运行脚本、汇总、日志与验证）
- `docs/06-feature-matrix.md`（CAP-050 只补 R71 读数）
- `docs/13-world-engine-core-rewrite.md`（R71 段）
- `docs/14-execution-spec-v2.md`（基线只补本批实测）
- `docs/15-144-grid-audit.csv`（`S6-E7` 的 `data_evidence`/`replay_evidence`/`gap`/日期/next_batch）
- `docs/16-remaining-work-queue.md`
- `docs/18-d3-feasibility.md`（只补证据，不改等级）
- `AGENTS.md`、`README.md`、`HANDOVER.md`

## 2. 明确不改

- 任何 Rust 源码、`WorldState`、`SchemaVersion`（仍 38）、快照格式、`Fingerprint`、RNG、tick 语义。
- 系统调度、生育/死亡概率、家庭/城市/经济/政治/舆论规则。
- `worldctl` 参数、Studio 面板、DTO 合同与 `packages/contracts` 生成物。
- 不改弱 R16/R19/R23/R29/R66/R69/R70 的任何断言。

## 3. 设计

### 3.1 两个臂

| 臂 | 开局人口 | tick | seed |
|---|---:|---:|---|
| `small-10y` | 28 | 87,600 | 1–8 |
| `thousand-10y` | 1,000 | 87,600 | 1–8 |

每个世界独立 `worldctl new --archetype realistic_earth --seed S --beings N`，再
`worldctl tick --ticks 87600`，最后 `worldctl info` 读 `demography.period`。世界目录写在
`.tmp/r71/`，不进入仓库。并发 8；16 个世界互不共享状态。

### 3.2 读数口径

- `person_years_x100`、`cbr_per_1000_x100`、`cdr_per_1000_x100` 直接读 R70 的期间账本；
  不在客户端重算率。
- 每世界对账：`period.births == being_count - starting_beings`，
  `period.deaths == starting_beings + period.births - alive_count`；不等即该世界失败。
- 合并率只用合计 `person_years_x100` 与合计事件数重算，不用各世界率的算术平均。
- 年龄带合并按 `exposure_years_x100` 与 `deaths` 相加，再按同一整数公式算死亡率。
- `birth_tick_inferred` / `death_tick_missing` 必须为 0；否则该世界标记为口径失败，不静默接受。

### 3.3 与 R66 / R70 的关系

- R66 是 28 人 × 3 年 × 8 + 1000 人 × 1 年 × 8，分母是“初始人口 × 年数”；
- R70 用同一批 R66 世界换成暴露人年，合计 8,599.93 人年、CBR 7.90‰、CDR 11.16‰；
- R71 把两档都拉到 10 年，检验 28 人小样本的出生/死亡是否仍以老年命理收口为主，
  以及千人档 10 年的 CBR/CDR 是否稳定在瑞士参照量级附近。

### 3.4 失败与降级

- `new` / `tick` / `info` 任一非 0：记录 stage、退出码、stderr，世界标记失败，继续其它世界。
- `info` 缺 `demography.period`：标记 `period_missing`，不伪造。
- 对账不等、`birth_tick_inferred != 0`、`death_tick_missing != 0`：标记口径失败，不进入合并。
- 10 年窗口仍固定 `0..tick`；本批不新增任意区间查询。

## 4. 验收

- 16/16 世界 `new` + `tick` + `info` 成功，`period` 对账通过。
- 合并读数：两档各自的暴露人年、出生、死亡、CBR、CDR；18 个年龄带暴露/死亡/死亡率。
- 至少每臂 seed 1 做一次 `worldctl replay --to 87600`，要求 `first_divergence=null`；
  若单臂重放超时或内存失败，记录实际结果，不写成通过。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 hash 必须与 R70 逐位相同（本批不改代码）。
- clippy/fmt/generated/boundaries/repo-map/assets/diff-check。
- 144 格审计：分布仍 `D1 63 / D2 36 / D3 1 / N/A 44`，`S6-E7` 证据指针指向本批。

## 5. 回滚

本批只新增 `jobs/r71-e7a-10y/` 与文档，不改代码/状态/快照。回滚删除批次目录并还原文档即可；
`.tmp/r71/` 是临时世界，可随时删除。
