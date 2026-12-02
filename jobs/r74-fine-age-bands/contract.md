# R74 — E7a 细年龄带：22 段投影与 85+ 拆分

> 状态：passed（2026-12-01；22 段投影落地，E7a 升 D3，见 `verification.md`）  
> 日期：2026-12-01  
> 上游：R73 已把默认自然死亡切回 UN WPP 2024 瑞士 22 段年龄别表，16 个 3 年世界的自然死亡为 114、SMR 0.864（0.712–1.038）；但 18 带投影把 `85+` 合成一格，`85+` 为 16 vs 26.32（0.608，0.347–0.987），按 R73 的“六粗带全部含 1”门禁 E7a 仍 D2。  
> 用户裁决：“接受，改吧，细节一些是吧”——接受 `85+` 合并带不适合作为最终口径，要求把年龄带改细后重新取证。  
> 本批回答：只改只读人口投影，把 18 带拆成与 WPP 原始表一致的 22 段，并用 R73 已跑好的 16 个世界重算期望/SMR/Poisson，判定 E7a 能否升 D3。

## 1. 范围

允许改：

- `crates/app-api/src/state_view/demography.rs`：年龄带标签、索引、暴露上下界、期间切带与单测；
- 新增 `jobs/r74-fine-age-bands/` 的契约、采集/汇总脚本、22 段参照与证据；
- 回填 `docs/13`、`docs/14`、`docs/15`、`docs/18`、`docs/06`、`crates/world-sim/CALIBRATION.md`、`README.md`、`HANDOVER.md`、`AGENTS.md` 的 R74 段。

不允许改：

- `SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志格式；
- `WorldState` 字段、`DeathCause` 编码、`Life` 字段；
- `AgingSystem` 的 22 段死亡概率、出生、疾病、战争、饥饿、探险系统；
- Studio/DTO 字段；
- 不重跑世界、不改 R73 的 16 个世界目录；R74 只读它们。

## 2. 语义

- 年龄带固定 22 段，顺序与 `crates/world-sim/src/aging.rs` 的 WPP 表一致：
  `0`、`1-4`、`5-9`、`10-14`、…、`80-84`、`85-89`、`90-94`、`95-99`、`100+`。
- `0` 与 `1-4` 分开：`0` 是 `[0,1)`，`1-4` 是 `[1,5)`；`5-99` 每 5 岁一段；`100+` 无上界。
- 横截面 `age_bands`、期间 `period.age_bands`、死因交叉 `PeriodCauseRow.age_bands` 全部改为 22 维，字段名不变，数组长度从 18 变 22。
- 暴露人年按新的上下界切带：0 岁只计 1 年、1–4 计 4 年，避免把 0 岁并进 5 年带后稀释婴儿段。
- 死亡归带仍读 `Life.years(days_per_year)`（死者不老化，是死亡时年龄），不按 death tick 重算；这是 R70 起既有口径，R74 不改。
- 历史文档里的 R69/R70/R72/R73 数字仍是 18 带，不回写成 22 带；R74 起明确标注“22 带”。

## 3. 参照

- 原始参照：`crates/world-sim/tests/data/demography_switzerland_2024.json` 的 UN WPP 2024 瑞士 `female`/`male` 两列。
- R73 的生产表取男女等权平均并四舍五入到 0.001‰；R74 的 `reference-22.json` 用同一算法生成，逐段等于 `AGE_DEATH_RATE_PER_MILLION_PER_YEAR`。
- 期望死亡 = Σ（该带暴露人年 × 该带年率 / 1000）；SMR = 实测自然死亡 / 期望。
- 95% Poisson 区间用 Byar 近似（与 R73 一致）：低端 `pois_lower(obs)`、高端 `pois_upper(obs)`，再除以期望。
- 自然口径沿用 R72/R73：排除 War/Exploration/Unknown，计入 Hunger/OldAge/Natural/Disease/Fate/Maternal/Infant。

## 4. D3 门禁（在看到 R74 数据前固定）

E7a 升 D3 需要同时满足：

1. 22 段全部出现在 `worldctl info.demography.period.age_bands`，索引与标签一一对应；16/16 世界 `birth_tick_inferred=0`、`death_tick_missing=0`、`unknown_death_causes=0`、`death_age_missing=0`。
2. 16 世界合计自然死亡与瑞士 22 段直接标准化的 SMR 95% CI 含 1。
3. **逐带**：凡 `exposure_years >= 100` 且 `expected_natural_deaths >= 5` 的年龄带，其观测/期望比的 95% Poisson CI 必须含 1；不满足的带即判 E7a 不升 D3。
4. 暴露人年 <100 或期望 <5 的带样本不足，只报告点估计与区间，不作为通过/失败依据；不得把这些带合并回 `85+` 来凑门禁。
5. 两臂 seed 1 的 `worldctl replay --to 26280` 从保存点重放最后 8,760 tick，`first_divergence=null`；不是从创世重放 26,280 tick。
6. 全量测试、clippy/fmt、`just test-population` 六臂、144 格审计全部通过；六条世界状态 hash 不应因只读投影变化而移动。

明确不把“合计自然 CDR 接近瑞士”单独当作 D3 依据；R72 已经证明合计接近但年龄别形状可以完全不成立。也不因 R74 拆细后 `85-89` 样本变多而自动升格：只有第 3 条逐带区间全部含 1 才升。

## 5. 证据

1. `demography.rs` 单测覆盖 22 个标签顺序、0/1/4/5/84/85/90/95/99/100 边界、0–1/1–5/5–6 暴露拆分、死因×细带交叉。
2. `collect-fine.mjs` 用新 release `worldctl info` 只读采集 `.tmp/r73/small-10y-seed-1..8` 与 `.tmp/r73/thousand-10y-seed-1..8`，写 `fine-matrix.json`。
3. `aggregate-fine.mjs` 用 22 段参照算逐带暴露、自然死亡、期望、比值、Poisson 区间与 SMR，写 `fine-aggregate.json`、`fine-bands.csv`、`summary.md`。
4. `replay.mjs` 两臂 seed 1 重放最后一年，写 `replay.json`。
5. 全量测试、六臂、clippy/fmt、144 格审计日志。

## 6. 验收

- 22 带投影单测全绿，旧 18 带索引不再硬编码。
- 16/16 世界读数对账通过，细带暴露总和等于总人年（×100 取整误差 ≤1）。
- D3 判定严格按 §4，不得在看到数据后改门禁；若不通过，E7a 维持 D2 并写明哪个细带、哪个区间。
- 六条世界状态 hash 与 R73 逐位相同；若不同，说明改动越界，必须回退。
- 文档回填 R74 的实际分布与判定，144 格 CSV 的 E7a `gap` 指向 `jobs/r74-fine-age-bands/`。

## 7. 回滚

删除 `jobs/r74-fine-age-bands/`，把 `demography.rs` 的 `AGE_BAND_LABELS`、`band_index`、`band_lower/upper` 与测试还原为 R73 的 18 带。无 schema/快照迁移，旧快照无需处理。
