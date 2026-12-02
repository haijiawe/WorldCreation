# R75 — E7e 健康账本：分母、观察率与年龄别 CFR

> 状态：passed（2026-12-01）  
> 日期：2026-12-01  
> 上游：R65 已把默认疾病 CFR 换成 CDC 2016–17 五档年龄表，并把瑞士 MMR/NMR 量级写进常量与单测；但 `HealthView` 仍只有当前免疫/活跃病例与三类死亡计数，没有累计感染、康复、出生、观察 CFR/MMR/NMR，也没有年龄别分母。R65 因此明确写 `S6-E7e` 仍 D2：真实参数有了，机制、分母口径与观测回放都不足。  
> 本批回答：只读补齐健康账本，把“感染—康复—病死”“出生—婴儿/孕产妇死亡”的分母摊开，按预注册门禁对照 CDC/WHO/UN IGME，判定 E7e 能否升 D3；不改 schema、不改 SEIR 动力学、不改默认世界。

## 1. 范围

允许改：

- `crates/app-api/src/state_view/health.rs`：累计感染/康复/SEIR 死亡/出生、观察率、CDC 五档年龄别感染与病死、缺失年龄计数与单测；
- 新增 `jobs/r75-e7e-health-ledger/` 的契约、采集/汇总脚本、参照与证据；
- 回填 `docs/13`、`docs/14`、`docs/15`、`docs/18`、`docs/06`、`crates/world-sim/CALIBRATION.md`、`README.md`、`HANDOVER.md`、`AGENTS.md` 的 R75 段。

不允许改：

- `SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志格式；
- `WorldState` 字段、`Health` 字段、`DeathCause` 编码；
- `seir_system.rs` 的引入率、传播率、潜伏/传染期、免疫期、治疗折减、每日转移上限；
- `AgingSystem` 的 22 段自然死亡表、出生、战争、饥饿、探险系统；
- 默认世界的 tick、RNG、系统调度、六臂基线；
- 不把 R71/R73 的旧世界改写成当前默认；R75 只读已有世界，必要时另建 `jobs/r75-e7e-health-ledger/worlds/` 下的新世界，不覆盖 `.tmp/r71`、`.tmp/r73`。

## 2. 语义

### 2.1 账本字段

`HealthView` 追加：

- `infections`：`seir.exposed` 事实数，一次感染记一次；外部引入与传播都算。
- `recoveries`：`seir.recovered` 事实数。
- `seir_deaths`：`seir.died` 事实数，是 SEIR 口径的病死，不等同于已收口的 `disease_deaths`。
- `births`：`being.born` 事实数，只统计窗口内真实出生，不含开局既有居民的出生台账。
- `case_fatality_bp`：`seir_deaths / infections`，基点，整数向下取整；`infections=0` 时为 `null`。
- `maternal_mortality_per_100_000_x100`：`maternal_deaths / births`，每 10 万活产 ×100；`births=0` 时为 `null`。
- `infant_mortality_per_1000_x100`：`infant_deaths / births`，每千活产 ×100；`births=0` 时为 `null`。
- `pending_disease_deaths`：`seir_deaths - disease_deaths`，只表示日界收口延迟，不做负数。
- `age_bands`：CDC 五档 `0-4`、`5-17`、`18-49`、`50-64`、`65+`，每档 `infections`、`deaths`、`case_fatality_bp`。
- `age_missing_infections`、`age_missing_deaths`：找不到出生台账或 `Life` 时单独计数，不猜年龄、不塞进 0 岁。

`disease_deaths`、`maternal_deaths`、`infant_deaths` 保持 R29 语义：只数 `being.death_cause` 的 1 字节原因，坏 payload 不计入任何一类。

### 2.2 年龄口径

- 年龄读 `BirthRecord.birth_day` 优先：`age_days = event_day - birth_day`，`event_day = event.tick / day_length_ticks`，负出生日保留，结果小于 0 时按 0。
- 没有出生台账时回退到 `Life.age_days`：`age_days = life.age_days - (current_tick - event_tick) / day_length_ticks`，下溢按 0，并记 `age_missing_*`；两者都没有也记缺失。
- 年龄岁数 = `age_days / days_per_year`；CDC 五档边界是 `0..=4`、`5..=17`、`18..=49`、`50..=64`、`65+`。
- 这是“感染/死亡发生时的年龄”，不是当前年龄；死者不老化，`Life.age_days` 是死亡时年龄，回退只用于缺台账诊断状态。

### 2.3 分母

- CFR 分母是 `seir.exposed`（模型把一次感染当一例有症状病例，与 R65 的 CDC 有症状病例口径一致）。
- NMR 分母是 `being.born`（活产），分子是 `DeathCause::Infant`。
- MMR 分母是 `being.born`（活产），分子是 `DeathCause::Maternal`。
- 观察率只做只读投影，不参与裁决、不进 `state_hash`、不改变任何系统行为。

## 3. 参照

- CDC 2016–17 有症状病例表：`jobs/r65-age-specific-mortality/` 与 `crates/world-sim/tests/data/influenza_cfr_cdc_2016_2017.json`；总 CFR 13.083 bp，五档 `[1,1,1,5,90]` bp。
- CDC 2016–17 有症状发病率：29,220,522 例 / 美国 2016 年人口 323,127,513 = 90.43/1,000/年（R65 表的总计行；人口分母在本批 `reference.json` 中显式记录）。
- WHO 2020 量级 MMR：5/100,000 活产。
- UN IGME 2023 量级 NMR：2.4/1,000 活产。
- 参照只锁量级与年龄形状，不声称瑞士/美国逐年的同口径时间序列。

## 4. D3 门禁（在看到 R75 账本数据前固定）

`S6-E7e` 升 D3 需要同时满足：

1. **账本闭合**：每个世界 `infections >= recoveries + seir_deaths`；`infections - recoveries - seir_deaths` 等于结束时仍开着的 E+I 病例数 `open_cases`（允许 0；`open_cases` 包含已因非 SEIR 原因死亡、但 SEIR 尚未收口的人）；`active_cases <= open_cases`；`seir_deaths >= disease_deaths` 且 `pending_disease_deaths <= seir_deaths`；`births` 等于 `being.born` 事实数；`age_missing_infections=0`、`age_missing_deaths=0`。
2. **样本量**：合计 `infections >= 1,000`、`seir_deaths >= 5`、`births >= 500`、`infant_deaths >= 1`；不足则判“未观测”，E7e 维持 D2，不用小样本硬判。
3. **发病率**：合计年感染率（`infections / person_years`，每 1,000 人年）与 CDC 90.43 的相对偏差在 ±15% 内；这是分布级校准容差，不是逐日复现。
4. **总 CFR**：`seir_deaths / infections` 的 95% Poisson 区间（Byar 近似）含 CDC 13.083 bp。
5. **年龄别 CFR**：CDC 五档中，凡该档 `infections >= 100` 且按 CDC 率算的期望死亡 `>= 5` 的档，其观察 CFR 的 95% Poisson 区间必须含该档 CDC 率；没有满足条件的档时，五档全部记“未观测”，不参与通过/失败。
6. **NMR**：`infant_deaths / births` 的 95% Poisson 区间含 UN IGME 2.4/1,000。
7. **MMR**：`maternal_deaths >= 1` 时，`maternal_deaths / births` 的 95% Poisson 区间含 WHO 5/100,000；`maternal_deaths=0` 时记“未观测”，不参与通过/失败。
8. **回放**：至少两臂 seed 1 的 `worldctl replay --to` `first_divergence=null`，回放后的账本字段与回放前逐位相同；不是从创世重放，必须写明起始保存点。
9. **不移动世界**：全量测试、clippy/fmt、`just test-population` 六臂、144 格审计、`just world-golden` 通过；六条世界状态 hash 与 R74 逐位相同，若不同说明只读投影越界。

D3 覆盖范围必须写清：通过的是“合计发病率 + 总 CFR + NMR + 可判定年龄档”，未观测的年龄档、MMR 与真实接触网络/无症状比例仍不在 D3 内。不得因为合计通过就把未观测档写成通过。

## 5. 证据

1. `health.rs` 单测覆盖：账本计数、CFR/MMR/NMR 分母、CDC 五档边界、缺失年龄不猜、坏 payload 不计入。
2. `collect-health.mjs` 用新 release `worldctl info` 只读采集世界，写 `health-matrix.json`。
3. `aggregate-health.mjs` 用参照算合计/年龄别观察率、Poisson 区间、发病率偏差与门禁，写 `health-aggregate.json`、`health-bands.csv`、`summary.md`。
4. `replay.mjs` 两臂 seed 1 串行重放，写 `replay.json`。
5. 全量测试、六臂、clippy/fmt、144 格审计、world-golden 日志。

## 6. 验收

- `HealthView` 新字段有单测，旧字段语义不变；`worldctl info.health` 自动输出新字段。
- 账本在世界数据上闭合；缺失年龄为 0；`pending_disease_deaths` 不超过 `seir_deaths`。
- D3 判定严格按 §4，不得在看到数据后改门禁；若不通过，E7e 维持 D2 并写明哪个指标、哪个区间。
- 六条世界状态 hash 与 R74 逐位相同；若不同，说明改动越界，必须回退。
- 文档回填 R75 的实际分布与判定，144 格 CSV 的 E7e `gap` 指向 `jobs/r75-e7e-health-ledger/`。

## 7. 回滚

删除 `jobs/r75-e7e-health-ledger/`，把 `health.rs` 的 `HealthView` 新字段、`HealthAgeBand`、账本扫描与测试还原为 R74 的 `HealthView`。无 schema/快照迁移，旧快照无需处理。
