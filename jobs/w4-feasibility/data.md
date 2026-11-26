# W4 可行性批次 — W4 可行性分析：原始表格

> 数据来源：`.tmp/w2-*.jsonl`（6 次运行：release ×3 = `w2-release-{1,2,3}`，release-perf ×3 = `w2-releaseperf-{1,2,3}`），
> 每个文件 1000 tick 为 combined 序列、200 tick 为逐系统/逐 stage 序列，世界 1,000 beings / seed 1 / realistic_earth。
> 全部数字由本文件生成脚本从 jsonl 直接读出，未手工抄写。

## A. 每次运行的头条数字

| 文件 | combined mean (µs) | combined p50 | combined p99 | kernel_baseline mean (µs) | kernel_baseline p50 | 47 个单系统 mean 之和 Σsolo (µs) | 5 个 stage 单跑之和 (µs) |
|---|---|---|---|---|---|---|---|
| w2-release-1 | 4633 | 3735 | 9599 | 81.0 | 74.0 | 6340 | 5479 |
| w2-release-2 | 4871 | 3897 | 12290 | 48.0 | 43.0 | 3994 | 3209 |
| w2-release-3 | 3956 | 3712 | 7363 | 47.0 | 43.0 | 3978 | 3321 |
| w2-releaseperf-1 | 3774 | 3655 | 6648 | 43.0 | 39.0 | 3584 | 3092 |
| w2-releaseperf-2 | 3883 | 3634 | 6885 | 41.0 | 39.0 | 3670 | 3129 |
| w2-releaseperf-3 | 3915 | 3646 | 7673 | 44.0 | 41.0 | 3684 | 3100 |
| 中位数 | **3936** | — | — | **45.5** | **42.0** | **3831** | **3169** |

## B. 三条线索的 clone 固定成本估计

线索一口径：`tick.kernel_baseline` = 空 registry（`SystemRegistry::new(Vec::new())`）跑同一条 `run_series`，
所以它每个 tick 只做一件事：`tick.rs:65` 的 `state.clone()`。

| 线索 | 每次运行的值 | 中位数 |
|---|---|---|
| ① kernel_baseline mean | 81.0 / 48.0 / 47.0 / 43.0 / 41.0 / 44.0 | 45.5 |
| ① kernel_baseline p50 | 74.0 / 43.0 / 43.0 / 39.0 / 39.0 / 41.0 | 42.0 |
| ② 全部 47 条逐系统 mean 的最小值 | 73.6 / 43.7 / 44.0 / 40.1 / 38.9 / 39.1 | 41.9 |
| ② 最便宜的 10 条均值 | 75.1 / 45.0 / 46.0 / 41.0 / 40.4 / 40.4 | 43.0 |
| ③ 逐 stage 差分（n−1 个 clone）ResolveDomains | 16.1 / 13.2 / 14.1 / 11.5 / 10.3 / 10.9 | 12.4 |
| ③ 逐 stage 差分 CommitFacts | 88.2 / 46.4 / 52.6 / 48.3 / 47.9 / 45.0 | 48.1 |
| ③ 逐 stage 差分 DecideLocal | 26.4 / 66.4 / 13.9 / -7.2 / 23.4 / 31.0 | 24.9 |
| ③ 全 47 条差分 (Σsolo − combined)/46 | 37.1 / -19.1 / 0.5 / -4.1 / -4.6 / -5.0 | -4.4 |

## C. 47 个系统的净 CPU 时间（C = 45 µs）

Σnet（47 条）= **2093.1 µs**；作为占比分母的 combined 中位数 = **3936 µs**。

| # | 系统 | id | stage | cadence | mean_us（6 次均值） | net_us = mean − 45 | 占 Σnet | 占 combined | p99_us | mut/200 tick |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | CognitionSystem | 15 | DecideLocal | 1 | 1163.8 | 1118.8 | 53.5% | 28.43% | 1822 | 401186 |
| 2 | NeedsSystem | 2 | ResolveDomains | 1 | 494.8 | 449.8 | 21.5% | 11.43% | 842 | 367640 |
| 3 | ContactSystem | 5 | Sense | 1 | 106.2 | 61.2 | 2.9% | 1.55% | 190 | 1000 |
| 4 | OccupationSystem | 44 | DecideLocal | 24 | 77.1 | 32.1 | 1.5% | 0.82% | 421 | 10009 |
| 5 | AgingSystem | 46 | DecideLocal | 24 | 70.9 | 25.9 | 1.2% | 0.66% | 349 | 9009 |
| 6 | TradeSystem | 17 | ResolveDomains | 1 | 69.5 | 24.5 | 1.2% | 0.62% | 95 | 200 |
| 7 | NatureLifeSystem | 19 | ResolveDomains | 12 | 68.5 | 23.5 | 1.1% | 0.60% | 253 | 125 |
| 8 | NarrativeSystem | 6 | CommitFacts | 1 | 64.8 | 19.8 | 0.9% | 0.50% | 124 | 400 |
| 9 | UnderworldSystem | 23 | ResolveDomains | 1 | 64.7 | 19.7 | 0.9% | 0.50% | 170 | 254 |
| 10 | FrontierSystem | 34 | ResolveDomains | 1 | 64.2 | 19.2 | 0.9% | 0.49% | 324 | 212 |
| 11 | ExplorationSystem | 33 | ResolveDomains | 1 | 63.1 | 18.1 | 0.9% | 0.46% | 335 | 209 |
| 12 | ChronicleSystem | 16 | CommitFacts | 1 | 62.0 | 17.0 | 0.8% | 0.43% | 95 | 400 |
| 13 | ResourceSystem | 4 | ResolveDomains | 6 | 58.7 | 13.7 | 0.7% | 0.35% | 335 | 5437 |
| 14 | BureaucracySystem | 28 | ResolveDomains | 1 | 57.2 | 12.2 | 0.6% | 0.31% | 154 | 276 |
| 15 | LifeCycleSystem | 22 | ResolveDomains | 1 | 57.0 | 12.0 | 0.6% | 0.31% | 109 | 218 |
| 16 | MovementSystem | 3 | DecideLocal | 1 | 57.0 | 12.0 | 0.6% | 0.30% | 104 | 200 |
| 17 | LawSystem | 20 | ResolveDomains | 1 | 56.6 | 11.6 | 0.6% | 0.30% | 77 | 200 |
| 18 | DiplomacySystem | 29 | ResolveDomains | 1 | 55.9 | 10.9 | 0.5% | 0.28% | 147 | 200 |
| 19 | CultureSystem | 24 | ResolveDomains | 1 | 54.5 | 9.5 | 0.5% | 0.24% | 116 | 202 |
| 20 | LandSystem | 38 | ResolveDomains | 24 | 54.3 | 9.3 | 0.4% | 0.24% | 113 | 203 |
| 21 | ReligionSystem | 25 | ResolveDomains | 1 | 54.3 | 9.3 | 0.4% | 0.24% | 98 | 202 |
| 22 | InformationSystem | 21 | ResolveDomains | 1 | 53.9 | 8.9 | 0.4% | 0.23% | 108 | 200 |
| 23 | WarSystem | 31 | ResolveDomains | 1 | 53.9 | 8.9 | 0.4% | 0.23% | 110 | 200 |
| 24 | FactionSystem | 12 | ResolveDomains | 12 | 53.4 | 8.4 | 0.4% | 0.21% | 106 | 25 |
| 25 | ConsumptionSystem | 9 | ResolveDomains | 1 | 53.1 | 8.1 | 0.4% | 0.21% | 91 | 200 |
| 26 | TechnologySystem | 13 | ResolveDomains | 24 | 52.9 | 7.9 | 0.4% | 0.20% | 102 | 13 |
| 27 | CustomsSystem | 26 | ResolveDomains | 1 | 52.9 | 7.9 | 0.4% | 0.20% | 93 | 218 |
| 28 | HusbandrySystem | 48 | ResolveDomains | 24 | 52.3 | 7.3 | 0.4% | 0.19% | 86 | 9 |
| 29 | LogisticsSystem | 49 | ResolveDomains | 24 | 52.3 | 7.3 | 0.3% | 0.18% | 106 | 9 |
| 30 | MarketSystem | 10 | ResolveDomains | 1 | 52.0 | 7.0 | 0.3% | 0.18% | 99 | 228 |
| 31 | MilitarySystem | 32 | ResolveDomains | 1 | 51.8 | 6.8 | 0.3% | 0.17% | 100 | 200 |
| 32 | SportsSystem | 27 | ResolveDomains | 1 | 51.8 | 6.8 | 0.3% | 0.17% | 101 | 225 |
| 33 | FateSystem | 36 | ResolveDomains | 1 | 51.8 | 6.8 | 0.3% | 0.17% | 90 | 216 |
| 34 | CivilizationStageSystem | 14 | ResolveDomains | 24 | 51.7 | 6.7 | 0.3% | 0.17% | 104 | 10 |
| 35 | ConstructionSystem | 39 | ResolveDomains | 12 | 51.4 | 6.4 | 0.3% | 0.16% | 88 | 17 |
| 36 | FarmingSystem | 47 | ResolveDomains | 24 | 51.3 | 6.3 | 0.3% | 0.16% | 95 | 9 |
| 37 | PopulationSystem | 11 | ResolveDomains | 24 | 51.0 | 6.0 | 0.3% | 0.15% | 103 | 9 |
| 38 | AgricultureSystem | 7 | ResolveDomains | 12 | 50.9 | 5.9 | 0.3% | 0.15% | 86 | 221 |
| 39 | NatureWorldSystem | 18 | DerivePhysical | 1 | 50.3 | 5.3 | 0.3% | 0.14% | 93 | 402 |
| 40 | IndustrySystem | 37 | ResolveDomains | 1 | 50.1 | 5.1 | 0.2% | 0.13% | 99 | 200 |
| 41 | StageSystem | 35 | ResolveDomains | 1 | 50.0 | 5.0 | 0.2% | 0.13% | 77 | 200 |
| 42 | CalendarSystem | 1 | CommitFacts | 1 | 49.5 | 4.5 | 0.2% | 0.11% | 89 | 209 |
| 43 | MaintenanceSystem | 45 | ResolveDomains | 12 | 49.5 | 4.5 | 0.2% | 0.11% | 89 | 17 |
| 44 | ExtractionSystem | 43 | ResolveDomains | 12 | 49.4 | 4.4 | 0.2% | 0.11% | 83 | 17 |
| 45 | ProductionSystem | 8 | ResolveDomains | 12 | 49.0 | 4.0 | 0.2% | 0.10% | 72 | 17 |
| 46 | DynastySystem | 30 | ResolveDomains | 1 | 48.9 | 3.9 | 0.2% | 0.10% | 69 | 200 |
| 47 | ReliefSystem | 50 | ResolveDomains | 24 | 47.5 | 2.5 | 0.1% | 0.06% | 71 | 9 |

分档计数：net ≤ 5 µs 有 6 个；≤ 10 µs 有 29 个；≤ 20 µs 有 40 个；net > 50 µs 只有 3 个。
前 10 名合计 **1794.6 µs**（85.7% of Σnet，45.6% of combined）；
前 2 名合计 **1568.6 µs**（74.9% of Σnet，39.9% of combined）。

## D. 逐 stage：单系统均值之和 vs 该 stage 单跑 vs 隐含 clone

| stage | 系统数 | Σ mean_us | Σ net_us | max net_us | 该 stage 一起跑（µs，中位数） | 隐含 clone = (Σmean − stage)/(n−1) |
|---|---|---|---|---|---|---|
| DerivePhysical | 1 | 50.3 | 5.3 | 5.3 | 49 | n/a（单系统 stage，该 stage 数字≈clone+系统本身） |
| Sense | 1 | 106.2 | 61.2 | 61.2 | 95 | n/a（单系统 stage，该 stage 数字≈clone+系统本身） |
| DecideLocal | 4 | 1368.8 | 1188.8 | 1118.8 | 1188 | 60.3 |
| ResolveDomains | 38 | 2506.5 | 796.5 | 449.8 | 1810 | 18.8 |
| CommitFacts | 3 | 176.3 | 41.3 | 19.8 | 59 | 58.7 |

## E. 完全并行（不现实的上限）与按声明冲突可达（现实上限）

| stage | 系统数 | Σnet | max net | 理想并行节省 = Σnet − max net |
|---|---|---|---|---|
| DerivePhysical | 1 | 5.3 | 5.3 | 0.0 |
| Sense | 1 | 61.2 | 61.2 | 0.0 |
| DecideLocal | 4 | 1188.8 | 1118.8 | 70.0 |
| ResolveDomains | 38 | 796.5 | 449.8 | 346.7 |
| CommitFacts | 3 | 41.3 | 19.8 | 21.5 |
| **合计** | 47 | 2093.1 | — | **438.2 µs = 11.14% of tick（加速 1.125×）** | |

按 `parallel_conflicts()` 声明的镜头冲突精确求解「最大权无冲突组」（branch-and-bound）：

| stage | 最大权无冲突组 | 组内 Σnet | 该 stage 最大单项 | 并行实际节省 |
|---|---|---|---|---|
| DecideLocal | CognitionSystem（1 个，4 个系统两两冲突，0 对无冲突） | 1118.8 | 1118.8 | **0** |
| ResolveDomains | NeedsSystem + TradeSystem（2 个，38 系统 703 对中 135 对无冲突） | 474.3 | 449.8 | **24.5 µs** |
| CommitFacts | NarrativeSystem（1 个，3 系统两两 WriteWrite Narrative） | 19.8 | 19.8 | **0** |
| **合计** | — | — | — | **24.5 µs = 0.62% of tick（加速 1.0063×）** |

（同一算法换 C=50 µs 重算：无冲突组仍是 NeedsSystem + TradeSystem，节省 19.6 µs。结论对 C 不敏感。）

## F. W3 先做之后

| 项 | 现在 | W3 之后（clone 45 µs 归零） |
|---|---|---|
| combined tick | 3936 µs | 3891 µs（−1.14%） |
| CognitionSystem 占 tick | 28.43% | 28.76% |
| NeedsSystem 占 tick | 11.43% | 11.56% |
| 前 2 名合计占 tick | 39.86% | 40.32% |
| W4 理想上限 | 438 µs（11.14%） | 438 µs（11.26%） |
| W4 现实上限 | 24.5 µs（0.62%） | 24.5 µs（0.63%） |

Cognition 与 Needs 的绝对微秒数一分不变（它们不是 clone 成本，是系统自己的 CPU 时间）。
