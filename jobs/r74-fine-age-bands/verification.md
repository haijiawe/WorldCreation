# R74 验收：E7a 22 段细年龄带与 85+ 拆分

> 状态：passed（2026-12-01）  
> 契约：[`contract.md`](contract.md)  
> 主证据：[`summary.md`](summary.md)、[`fine-aggregate.json`](fine-aggregate.json)、[`fine-bands.csv`](fine-bands.csv)

## 1. 结论

R74 只改只读人口投影，把 `demography` 的 18 个年龄带改为与 UN WPP 2024 原始表一致的 22 段。R73 的 16 个 3 年世界只读重采，16/16 成功、`state_hash` 与 R73 `matrix.json` 逐位相同，说明没有碰到世界状态。

**E7a 按契约 §4 的预注册门禁升 D3**：合计 SMR 0.923（95% 0.762–1.109）含 1；五个可判定细带（65–69、70–74、75–79、80–84、85–89）的 95% Poisson 区间全部含 1。D3 只覆盖有暴露的 0–89 岁；90–94、95–99、100+ 暴露为 0，是未观测，不是通过。

整格 `S6-E7` 仍 D2（E7b–E7e 仍 D2），144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**；只有 `docs/15` 的 `subcells` 把 `E7a` 从 D2 改为 D3。

## 2. 代码

改 `crates/app-api/src/state_view/demography.rs`：

- `AGE_BAND_LABELS` 从 18 段改 22 段：`0`、`1-4`、`5-9`、…、`80-84`、`85-89`、`90-94`、`95-99`、`100+`。
- `band_index`：`0→0`；`1–4→1`；`5–99→age/5+1`；`100+→21`。
- 新增 `band_lower_years` / `band_upper_years`：`0` 档 `[0,1)`、`1-4` 档 `[1,5)`、`5-99` 每 5 岁、`100+` 无上界；`band_lower_days` / `band_upper_days` 按世界天数换算，`100+` 上界 `u64::MAX`。
- `AgeBandRow`、`PeriodAgeBandRow`、`PeriodCauseRow.age_bands` 全部按 `AGE_BAND_LABELS.len()` 分配，字段名不变。
- 期间暴露按新上下界切带：0 岁只计 1 年、1–4 计 4 年；死亡归带仍读 `Life.years(days_per_year)`，与 R70/R72 口径一致。
- 单测：`age_band_labels_are_ordered_and_index_the_same_boundaries` 校验 22 个标签、索引与上下界一致；`age_bands_split...` 覆盖 0/1/4/5/84/85/90/95/99/100；`period_splits...` 断言 0–6 岁窗口按 `0`/`1-4`/`5-9` 切分。`band("label")` 测试辅助替代硬编码索引。

不改 `SchemaVersion` 38、`GeneratorVersion` 4、`WorldState`、快照/归档/命令日志、`DeathCause`、`Life`、`AgingSystem`。

### 2.1 定向测试

命令：

```text
cargo test -p app-api
```

结果：**369 passed / 0 failed**；其中 `state_view::demography` **12 passed**。

`cargo clippy --workspace --all-targets -- -D warnings` exit 0；`cargo fmt --all -- --check` exit 0；`cargo build --release -p worldctl` exit 0。

## 3. 证据采集

脚本 [`collect-fine.mjs`](collect-fine.mjs) 只读调用：

```text
target/release/worldctl.exe info --world-dir <dir>
```

读取 `.tmp/r73/small-10y-seed-1..8` 与 `.tmp/r73/thousand-10y-seed-1..8`，不新建、不推进、不保存。结果 [`fine-matrix.json`](fine-matrix.json)：

- 16/16 世界 ok；
- 每个世界 22 个标签，与 `AGE_BAND_LABELS` 一一对应；
- `birth_tick_inferred=0`、`death_tick_missing=0`、`unknown_death_causes=0`、`death_age_missing=0`；
- 逐世界 `state_hash` 与 R73 `matrix.json` 相同，见 [`hash-compare.json`](hash-compare.json)：`checked=16`、`mismatched=[]`；
- 暴露总和取整差合计 0.39 人年（39×0.01），在契约的 1 人年容差内。

## 4. 22 带对照

聚合脚本 [`aggregate-fine.mjs`](aggregate-fine.mjs) 用 [`reference-22.json`](reference-22.json)（UN WPP 2024 瑞士男女等权平均，逐段等于 `AGE_DEATH_RATE_PER_MILLION_PER_YEAR`）计算期望与 Poisson 区间。

合并读数：

| 指标 | 数值 |
|---|---:|
| 暴露人年 | 24,530.66 |
| 出生 | 234 |
| 全因死亡 | 385 |
| CBR | 9.53‰ |
| 全因 CDR | 15.69‰ |
| 自然死亡 | 114 |
| 自然 CDR | 4.64‰ |
| War / Disease / Fate / 未知 / 缺年龄 | 271 / 4 / 0 / 0 / 0 |
| 22 段期望自然死亡 | 123.48 |
| SMR（95% CI） | **0.923（0.762–1.109）** |

每世界数据在 [`fine-matrix.json`](fine-matrix.json)，逐带表在 [`fine-bands.csv`](fine-bands.csv)。可判定带（`exposure_years >= 100` 且 `expected >= 5`）：

| 年龄带 | 暴露人年 | 自然死亡 | 期望 | 比值 | 95% 区间 | 含 1 |
|---|---:|---:|---:|---:|---:|---|
| 65-69 | 910.22 | 9 | 7.98 | 1.128 | 0.515–2.141 | 是 |
| 70-74 | 961.06 | 15 | 13.58 | 1.105 | 0.618–1.822 | 是 |
| 75-79 | 1,025.96 | 19 | 24.66 | 0.770 | 0.464–1.203 | 是 |
| 80-84 | 917.51 | 36 | 43.31 | 0.831 | 0.582–1.151 | 是 |
| 85-89 | 183.64 | 16 | 17.85 | 0.896 | 0.512–1.456 | 是 |

`90-94`、`95-99`、`100+` 暴露均为 0，只报告不判定；低年龄带期望 <5，只报告不判定。

### 4.1 R73 的 85+ 为什么失败

R73 的 18 带把 85+ 的 183.64 人年全部乘上含 90+ 的加权率 **143.306‰**，期望 26.32、实测 16、比值 0.608（0.347–0.987），所以不过。R74 拆开后，有暴露的只有 85–89，使用 **97.225‰**，期望 17.85、实测 16、比值 0.896（0.512–1.456），含 1。

差值来自旧口径的隐含假设：143.306‰ 假设 85+ 内部按 0.63/0.29/0.075/0.005 分布，其中 90+ 期望约 8.47；本矩阵 90+ 暴露为 0，旧口径把这 8.47 个期望摊给了不存在的人口。对照见 [`fine-r73-method.csv`](fine-r73-method.csv) 与 [`fine-legacy-broad.csv`](fine-legacy-broad.csv)。

## 5. 回放

两臂 seed 1 分别运行 `worldctl replay --to 26280`，都从 tick 17,520 的保存重放最后 8,760 tick：

| 臂 | ticks_compared | first_divergence | 终点 state_hash |
|---|---:|---|---|
| small-10y | 8,760 | null | `4ebb00fc512542ba742cd28307f9a765ebbaee4f05e77a4dfa0fec17f9188809` |
| thousand-10y | 8,760 | null | `c6999b2f75b85006bf186102b5549682e99d71a2c95b0293201e4372efbfa68a` |

这不是从创世重放 26,280 tick。原始 stdout 见 [`replay.json`](replay.json) 与 [`replay.txt`](replay.txt)；`replay.mjs` 并行两臂会超过工具 600 秒预算，实际是串行/手工运行，`seconds=null`。

## 6. 门禁

- 22 段标签与索引：pass（单测 + 16/16 世界标签对齐）。
- 16/16 世界账本干净：pass。
- 合计 SMR 95% CI 含 1：pass（0.762–1.109）。
- 五个可判定细带全部含 1：pass。
- 两臂 replay `first_divergence=null`：pass。
- 六条世界 `state_hash` 不因只读投影移动：pass（16/16 与 R73 逐位相同）。
- 全量测试：见 §7。
- 六臂 `just test-population`：见 §7。
- `check-generated`/`check-boundaries`/`check-assets`/`check-repo-map`、`git diff --check`、144 格审计：见 §7。

## 7. 全量门禁与复跑

2026-12-01 实跑，日志在本目录：

| 门禁 | 结果 | 日志 |
|---|---|---|
| `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1` | exit 0，**207 段 / 4,164 passed / 9 ignored / 1 filtered** | [`test-all.txt`](test-all.txt) |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 | [`clippy.txt`](clippy.txt) |
| `cargo fmt --all -- --check` | exit 0 | [`fmt.txt`](fmt.txt) |
| `just test-population` | exit 0，**167.5 秒**；六臂与 R73 逐位相同 | [`test-population.txt`](test-population.txt) |
| `just check-generated` | exit 0 | [`check-generated.txt`](check-generated.txt) |
| `just check-boundaries` | exit 0 | [`check-boundaries.txt`](check-boundaries.txt) |
| `just check-assets` | exit 0 | [`check-assets.txt`](check-assets.txt) |
| `just check-repo-map` | exit 0 | [`check-repo-map.txt`](check-repo-map.txt) |
| `just world-golden` | exit 0，234 向量 / 33 世界 | [`world-golden.txt`](world-golden.txt) |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | **16 PASS / 0 FAIL**；整格分布 D1 63 / D2 36 / D3 1 / N/A 44 | [`grid-audit.txt`](grid-audit.txt) |
| `git diff --check` | exit 0 | 终端输出 |

六臂读数：`trade_off` 752/0/248（`2f635b64…`）、`trade_on` 1000/0/0（`451ccda4…`）、`movement_on` 1000/0/0（`7971228f…`）、`world_live` 1000/0/0（`2ffa4fb1…`）、`forage_only` 1000/0/0（`1ab40180…`）、`nature_live` 1000/0/0（`263cd83d…`），与 R73 基线逐位相同。R74 只改只读投影，世界状态没有移动。

全量 207 段比 R73 多 1 条：R74 新增 `age_band_labels_are_ordered_and_index_the_same_boundaries`，R73 的 4,163 → 4,164。

## 8. 边界

- **D3 只覆盖 0–89 岁有暴露部分**。90–94、95–99、100+ 在本矩阵暴露为 0，是未观测；98 岁硬上限仍在。不能把 E7a D3 说成 90+ 已校准，也不能把 90+ 的三个 0 死亡说成“率匹配”。
- 本批只改只读投影，不重跑世界；16 个世界是 R73 的 3 年矩阵，不是十年矩阵。
- 整格 `S6-E7` 仍 D2；E7b（命理寿命）、E7c（性别与祖德）、E7d（婚姻与家庭）、E7e（疾病与健康）仍 D2。
- 历史 R69/R70/R72/R73 的 18 带数字不回写；R74 起文档标注 22 带。
