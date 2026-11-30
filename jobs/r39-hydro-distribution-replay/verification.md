# R39 验收：水文的分布级回放（`S6-E3`）

- 收口日期：2026-11-30
- 契约：[`contract.md`](contract.md)
- 结论：**回放证据通过；`S6-E3` 仍记 D2，未自行升 D3**。分布级口径是否算 D3 的回放证据，待用户拍板（`docs/18-d3-feasibility.md` §3.1）。

## 1. 做了什么

引擎的降雨是「分块 Markov + 经验强度 + 长旱尾」天气发生器，`day_index` 不对应真实日历，所以 1978–2025 的 17,521 天无法逐日原样驱动。本批做的是**分布级回放**：同一套 `rain_on(state, tick)` 纯函数入口，8 个世界种子各 6 个世界年，共 17,520 天，把 7 组统计量与 Alptal 实测逐项对照。

| 项 | 内容 |
|---|---|
| 采样入口 | `world_sim::systems::hydrology_system::rain_on(state, tick)` |
| 种子 | `world_seed = 1..=8` |
| 年长 | 365 天（`state.meta.clock.days_per_year`） |
| 样本 | 8 × 6 × 365 = **17,520 天**（实测 48 年 17,521 天） |
| 是否推进世界 | 否。只重算日雨，不写任何状态、不落快照 |
| 新增文件 | `crates/world-sim/tests/rain_distribution_replay.rs`、`tests/hydro-replay/data/alptal_daily.csv` |
| 未改 | 降雨模型参数、`WEATHER_BLOCK_DAYS`、schema、快照、RNG、tick |

## 2. 口径

- 湿润日 = `rain > 0 mm`，与 `crates/world-sim/CALIBRATION.md` §1.6 一致。**不是** ≥1 mm：按 ≥1 mm 统计会得到 441.5‰，与既有校准口径不可比。
- 干段 = 连续干日长度；每个种子单独切段，首尾不完整段不计（不跨种子拼接）。
- 年雨 = 每个「种子 × 世界年」365 天求和，共 48 个年值。
- 月度湿日率 = `(day - 1) % 365` 按公历月长映射，与 `rain_seasonality.rs` 的映射同源。

## 3. 对照表（`cargo test -p world-sim --test rain_distribution_replay -- --nocapture` 原样输出）

| 指标 | 引擎（8 seed × 6 年） | Alptal 1978–2025 | 容差 | 结论 |
|---|---|---|---|---|
| 湿润日比例 | 563.1 ‰ | 564.9 ‰ | ±10.0 | 通过 |
| 湿润日平均雨量 | 11.2 mm | 11.1 mm | ±0.3 | 通过 |
| 湿润日中位 | 7.0 mm | 6.4 mm | ±1.5 | 通过 |
| 湿润日 P90 | 29.0 mm | 28.5 mm | ±4.0 | 通过 |
| 湿润日 P99 | 59.0 mm | 59.9 mm | ±8.0 | 通过 |
| 干段均值 | 3.1 天 | 3.0 天 | ±0.4 | 通过 |
| 干段 P90 | 6.0 天 | 6.0 天 | ±1.5 | 通过 |
| 干段最大 | 36.0 天 | 36.0 天 | ±4.0 | 通过 |
| 湿段均值 | 3.9 天 | 3.9 天 | ±0.5 | 通过 |
| 年雨量均值 | 2311.9 mm | 2297.7 mm | ±80.0 | 通过 |
| 年雨量标准差 | 240.0 mm | 248.3 mm | ±80.0 | 通过 |
| 年雨量最小 | 1853.0 mm | 1777.3 mm | ±200.0 | 通过 |
| 年雨量最大 | 3001.0 mm | 2934.7 mm | ±300.0 | 通过 |
| 月度湿日比例（1 月） | 497.3 ‰ | 521.5 ‰ | ±40.0 | 通过 |
| 月度湿日比例（2 月） | 522.3 ‰ | 497.8 ‰ | ±40.0 | 通过 |
| 月度湿日比例（3 月） | 561.8 ‰ | 538.3 ‰ | ±40.0 | 通过 |
| 月度湿日比例（4 月） | 555.6 ‰ | 548.6 ‰ | ±40.0 | 通过 |
| 月度湿日比例（5 月） | 612.9 ‰ | 635.1 ‰ | ±40.0 | 通过 |
| 月度湿日比例（6 月） | 678.5 ‰ | 680.6 ‰ | ±40.0 | 通过 |
| 月度湿日比例（7 月） | 614.9 ‰ | 638.8 ‰ | ±40.0 | 通过 |
| 月度湿日比例（8 月） | 645.8 ‰ | 639.5 ‰ | ±40.0 | 通过 |
| 月度湿日比例（9 月） | 567.4 ‰ | 581.9 ‰ | ±40.0 | 通过 |
| 月度湿日比例（10 月） | 483.9 ‰ | 496.0 ‰ | ±40.0 | 通过 |
| 月度湿日比例（11 月） | 483.3 ‰ | 482.6 ‰ | ±40.0 | 通过 |
| 月度湿日比例（12 月） | 530.9 ‰ | 514.1 ‰ | ±40.0 | 通过 |

样本：17,520 天，湿日 9,866 天，干段 2,498 段。

**最大偏差**：月度湿日率 1 月 −24.2‰（容差 ±40‰）；年雨均值 +14.2 mm（容差 ±80）；干段最大 0 天差。25 项全部通过。

## 4. 确定性

- `the_same_seed_is_reproducible_and_other_seeds_differ`：同 seed（3）两次采样 2,190 天逐位相同；seed 3 与 seed 4 有 >10% 的天不同——样本确实换了根种子，不是同一条序列复读。
- 整批不改 RNG、不落快照，所以既有 `state_hash` / golden 全部不动。

## 5. 实测数据导出核对

`tests/hydro-replay/data/alptal_daily.csv` 由 `alptal_met.xlsx` 的 `Meteo Alptal` 表（header=14）导出，过滤 `-999`、限定 1978–2025，共 17,521 行、284,250 字节。与仓内既有 `crates/world-sim/tests/data/alptal_daily_stats.json` 逐项吻合：

| 项 | 导出 CSV 现算 | 既有 JSON | 一致 |
|---|---|---|---|
| 天数 | 17,521 | 17,521 | 是 |
| 湿日数 | 9,898 | 9,898 | 是 |
| 湿日比例 | 564.922‰ | 0.564922 | 是 |
| 年雨均值 | 2,297.73 mm | 2,297.73 mm | 是 |
| 湿日均 | 11.1428 mm | 11.1428 mm | 是 |
| 湿日 P90 / P99 | 28.4754 / 59.903 mm | 同 | 是 |
| 干段均值 / P90 / 最大 | 3.0 / 6 / 36 | 3.0 / 6 / 36 | 是 |
| 分月湿日率 | [521.5, 497.8, 538.3, 548.6, 635.1, 680.6, 638.8, 639.5, 581.9, 496.0, 482.6, 514.1] | 与 `MONTH_INITIAL_WET_PER_MILLE` 同源 | 是 |

导出脚本是临时脚本（`.tmp/export-alptal.py`，不入仓），只读原始 xlsx，不改 `docs/design` 下的设计包原件。

## 6. 未验证 / 遗留

1. **不是值级回放**：引擎 `day_index` 不对应 1978–2025 的真实日期，逐日序列级比对不成立。本批只证明分布形状。
2. **小样本过拟合风险仍在**：`DRY_RUN_HAZARD_PER_MILLE` 第 26–35 天为 0‰ 是 48 年样本里没有观测，不是物理结论；17,520 天的新样本也无法证伪它（干段最大只到 36 天）。
3. **月内二阶结构未测**：只对月度湿日率，没对月内转移矩阵做逐月卡方检验。
4. **空间与流域未接**：仍是单点发生器，没有真实 GIS 流域边界、高程、海洋。
5. **`S6-E3` 的 D 级不变**：`docs/15-144-grid-audit.csv` 只把 `replay_evidence` 从 `none` 补成证据，`design_status` 仍 D、`project_level` 仍 D2。要升 D3 需用户先认「分布级回放」这一口径（`docs/18` §3.1）。
6. 容差不是拟合出来的：沿用 R11b/R11c 既有测试的量级（湿日率 ±10‰、湿日均 ±0.3 mm、年雨 ±3.5%），新增项按 48 年样本的抽样波动取整。**没有为了变绿放宽**；一次通过。

## 7. 门禁记录

```text
cargo test -p world-sim --test rain_distribution_replay -- --nocapture
running 2 tests
test the_same_seed_is_reproducible_and_other_seeds_differ ... ok
test the_distribution_matches_the_alptal_record_across_seeds ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.77s
```

与既有单 seed 测试同跑：`rain_persistence`（3 条）+ `rain_seasonality`（6 条）+ `rain_distribution_replay`（2 条）= **11 条全绿**，见 §8。

## 8. 定向复跑

```text
cargo test -p world-sim --test rain_persistence --test rain_seasonality --test rain_distribution_replay
rain_distribution_replay: 2 passed; 0 failed; finished in 1.25s
rain_persistence:        3 passed; 0 failed; finished in 15.18s
rain_seasonality:        6 passed; 0 failed; finished in 12.36s
```

`cargo fmt --all -- --check` 无输出（干净）。
