# R72 契约：E7a 死因 × 年龄交叉账本与自然口径

## 0. 批次

- 批次目录：`jobs/r72-e7a-cause-age/`
- 上游：R69（全死因横截面）、R70（期间暴露人年）、R71（8 seed × 10 年两档矩阵）
- 设计格：`S6-E7` 的子格 `E7a`（人口率）
- CAP：`CAP-050`
- OPEN：`OPEN-44` 的“多年人口校准”边界
- 目标：给 R70 的 `DemographyView.period` 补上**死因 × 18 个年龄带**的只读交叉账本，并把
  “自然口径”（非战争、非探险）从一句手工剔除变成视图里的可核对字段；用同一批 R71 十年世界
  重读，不用改世界、不重跑 tick。
- 现实参照：`crates/world-sim/tests/data/demography_switzerland_2024.json`（BFS 2024：
  CBR 8.7‰、CDR 7.93‰、出生预期寿命 84.2 岁；年龄别率来自 UN WPP 2024 瑞士 2024）。
  本批只拿它做对照与校准记录，不把瑞士参数写进世界状态。
- D 级：**不自行升 D3**。R72 只回答“自然口径和年龄别结构到底长什么样”；`S6-E7a`/`E7e`
  仍 D2，是否升格由用户按证据裁定。

## 1. 允许修改

- `crates/app-api/src/state_view/demography.rs`
- `crates/app-api/src/state_view/mod.rs`（只改模块说明里的批次注记）
- `jobs/r72-e7a-cause-age/`
- `docs/06-feature-matrix.md`（只补 CAP-050 的 R72 读数）
- `docs/13-world-engine-core-rewrite.md`（R72 段）
- `docs/14-execution-spec-v2.md`（基线只补本批实测）
- `docs/15-144-grid-audit.csv`（只补 `S6-E7` 的证据指针与 gap）
- `docs/16-remaining-work-queue.md`
- `docs/18-d3-feasibility.md`（只补证据，不改等级）
- `AGENTS.md`、`README.md`、`HANDOVER.md`

## 2. 明确不改

- 任何 `WorldState` 字段、`SchemaVersion`（仍 38）、快照格式、`Fingerprint`、RNG、tick 语义。
- 出生/死亡概率、`AgingSystem`、`Fate`、`War`、SEIR、家庭/城市/经济/政治/舆论规则。
- `worldctl` 参数、Studio 面板、DTO 合同与 `packages/contracts` 生成物。
- `S6-E7` 的等级列与 `subcells`；本批不写 D3。
- 不改弱 R16/R19/R23/R29/R66/R69/R70/R71 的任何断言。

## 3. 设计

### 3.1 交叉账本

`PeriodView` 追加：

- `natural_deaths`：窗口内死因不是 `War`、也不是 `Exploration` 的死亡数。
- `natural_cdr_per_1000_x100`：`natural_deaths / person_years_x100`，同一整数公式。
- `deaths_by_cause: Vec<PeriodCauseRow>`：每个非零死因一行，含 `cause`、`code`、`deaths`
  与长度固定为 18 的 `age_bands`。
- `unknown_death_causes`：窗口内有 `being.died`、但没有可用 `being.death_cause` 的死亡数。
- `death_age_missing`：有可用死因、但没有 `Life` 因而无法归入年龄带的死亡数。

`PeriodAgeBandRow` 追加：

- `natural_deaths`：本带非战争、非探险死亡数。
- `natural_mortality_per_1000_x100`：本带自然死亡率。

对账恒等式：

```text
period.deaths
  == sum(period.deaths_by_cause[*].deaths)
   + period.unknown_death_causes
   + period.death_age_missing

period.natural_deaths
  == sum(period.age_bands[*].natural_deaths)
```

第一条不成立时，该世界标记 `cause_reconciled=false`，不进入合并；第二条不成立时标记
`natural_reconciled=false`。

### 3.2 “自然”的边界

本视图的 `natural` 是**口径标签，不是医学死因分类**：

- 计入：`Fate`、`Disease`、`Infant`、`Maternal`、`OldAge`、`Natural`、`Hunger`。
- 不计入：`War`、`Exploration`。
- `Unknown` 不猜，进 `unknown_death_causes`。

这样做的理由：瑞士 2024 的 CDR 7.93‰ 不含战争死亡；R71 的 334 个 `War` 只出现在千人档
seed 6/7，若直接拿全因 CDR 11.76‰ 对比 7.93‰，比的是两个不同口径。剔除战争与探险后，
E7a 的合并自然 CDR 才能和瑞士参照放在同一张表上。Hunger 保留在自然口径内，因为饥荒死亡
在人口学上不是外因；但本批会单独报 `War` 与 `Exploration`，不把它们藏进合计。

### 3.3 现实对照

用视图读出的 18 个年龄带自然死亡率，与瑞士 2024 年龄别率逐带对照。瑞士 22 段与视图 18 段
不完全对齐：`0` 与 `1-4` 合成 `0-4`、`85-89`…`100+` 合成 `85+`。合并时在 job 脚本里显式
写权重，不把不同宽度的率直接平均；权重与来源写进 `reference-weights.json`。

对照输出三类：

1. 合并 CBR / 全因 CDR / 自然 CDR；
2. 18 带自然死亡率 vs 瑞士同带率；
3. 用瑞士年龄别率乘本世界暴露人年得到的“期望自然死亡数”与实测自然死亡数。

第 3 项是直接标准化，不要求世界年龄结构与瑞士相同；它回答“如果这套人按瑞士年龄别风险
死亡，应该死多少”。若实测与期望接近，但逐带形状差很多，只能说明合计巧合，不能说明年龄别
校准成立。

### 3.4 取证方式

`.tmp/r71/` 的 16 个世界已经全部 tick 87,600，本批只对每个世界跑一次 `worldctl info`，
不 `tick`、不 `new`、不删除目录。每世界保存 `period` 与 `demography.deaths_by_cause` 的
原始读数；合并只在 job 脚本里做。若某个世界打不开或字段缺失，记录失败，不伪造。

## 4. 验收

- `cargo test -p app-api state_view::demography` 全过；新增交叉表、自然口径、未知/缺年龄
  对账至少 3 条测试。
- 16/16 世界 `worldctl info` 成功；逐世界 `cause_reconciled` 与 `natural_reconciled` 为真。
- 输出合并 CBR、全因 CDR、自然 CDR、18 带自然死亡率、死因 × 年龄矩阵。
- 输出与瑞士 2024 的逐带对照与期望死亡数；结论必须区分“合计接近”与“年龄别形状成立”。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 hash 必须与 R71 逐位相同（本批只改只读视图）。
- clippy/fmt/generated/boundaries/repo-map/assets/diff-check。
- 144 格审计：分布仍 `D1 63 / D2 36 / D3 1 / N/A 44`，`S6-E7` 证据指针指向本批。

## 5. 回滚

删除 `jobs/r72-e7a-cause-age/`、还原 `demography.rs` 与文档即可。本批不改世界状态与快照，
`.tmp/r71/` 不受影响。
