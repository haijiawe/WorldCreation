# R71 E7a 十年多 seed 矩阵 — 验证

> 契约：`jobs/r71-e7a-10y/contract.md`  
> 日期：2026-12-01  
> 状态：`passed`（矩阵、汇总、回放与全部门禁已实测）  
> 变更边界：只新增 `jobs/r71-e7a-10y/`，不改任何 Rust 源码、`WorldState`、schema 38、快照格式、`Fingerprint`、RNG、tick、系统调度、`worldctl` 参数、Studio/DTO。

## 1. 结论

R71 把 E7a 的“多年、多 seed、两档人口”矩阵补上了：28 人 × 87,600 tick × seed 1–8 与 1000 人 × 87,600 tick × seed 1–8，共 16 个世界，全部跑到 tick 87,600，逐世界 `demography.period` 与 being 计数对账通过，`birth_tick_inferred=0`、`death_tick_missing=0`。

合并读数：**79,953.17 暴露人年 / 742 出生 / 941 死亡 / CBR 9.28‰ / CDR 11.76‰**。28 人档 2,149.06 人年 / 7 出生 / 20 死亡（CBR 3.25‰、CDR 9.30‰），1000 人档 77,804.11 人年 / 735 出生 / 921 死亡（CBR 9.44‰、CDR 11.83‰）。

死因全账本为 **Fate 598 / War 334 / Disease 5 / Infant 4**。334 个战死只出现在千人档 seed 6（124）与 seed 7（210），把这两个世界的全因 CDR 抬到 23.72‰ / 34.09‰；剔除战死后千人档 CDR **7.54‰**、合计 **7.59‰**，与瑞士 2024 参照 7.93‰ 同量级。18 个年龄带是**全因**，0–59 各带死亡含战死，且 `DemographyView` 没有“死因 × 年龄带”交叉，因此这些带不能当自然年龄别死亡率。

**这只补 E7a 的证据，不自行升 D3。** `S6-E7a`/`E7e` 仍 D2；是否接受该矩阵为 D3、E7a 用全因还是自然率、War 是否归 E7a，均待用户裁定。

## 2. 契约与实现

R71 没有 Rust 实现，只有三个 Node 脚本和矩阵产物：

- `run-matrix.mjs`：两臂 × 8 seed，先 `new` 再分块 `tick`，最后 `info`；首版用一次 `tick --ticks 87600`，已改为 `CHUNK_TICKS=8_760`。脚本开头会删除 `.tmp/r71`，**不能在已有 16/16 结果上重跑**。
- `resume.mjs`：从 `.tmp/r71` 已有快照续跑，不删除目录；已完成的 28 人世界只读 `info`，未完成的千人世界从当前 tick 继续，每段最多 8,760 tick，写 `resume-progress.json` 并以覆盖方式写 `summary.json`。
- `summarize.mjs`：读 `summary.json`，按臂与合计重算 CBR/CDR 与年龄带；率只用整数人年 `person_years_x100` 与事件数重算，不做率平均；写出 `aggregate.json`、`summary.md`、`summarize.txt`。
- `replay.mjs`：每臂 seed 1 执行 `worldctl replay --to 87600`，要求 `first_divergence=null` 且 `state_hash` 等于矩阵行；写 `replay.json` 与 `replay.txt`。

`summarize.mjs` 第一版在 `rate()` 里把 `BigInt` 直接传给 `Math.trunc`，Node 报 `TypeError: Cannot convert a BigInt value to a number`。已改为 `Number((BigInt(events) * 10_000_000n) / BigInt(person_years_x100))`，重跑 exit 0。该修复只影响 job 脚本，不改 Rust/世界状态。

## 3. 矩阵执行

### 3.1 第一次长跑失败

首版 `run-matrix.mjs` 对每个世界直接 `tick --ticks 87600`、并发 8。8 个 28 人世界在约 67 分钟后被宿主/后台任务终止，`run-matrix.txt` 只有 `START`，世界目录只有初始快照，没有可用的 `info`。失败没有改动仓库，也没有把半成品当结果。

### 3.2 分块与续跑

改为 `CHUNK_TICKS=8_760` 后仍由 `run-matrix.mjs` 执行；宿主再次中断后新增 `resume.mjs`，从已有快照继续，不删 `.tmp/r71`。多轮续跑后 `resume-2.txt` 最终显示：

```text
16/16 thousand-10y seed=8
{"ok":16,"total":16}
EXIT_CODE=0
```

`summary.json` 读回 `ok=16`、`total=16`、`resumed=true`，`generated_at=2026-12-01T04:44:26.141Z`，16 行全部 `ticks=87600`。每行都有 `ok=true`、`reconciled=true`、`period_clean=true`、`birth_tick_inferred=0`、`death_tick_missing=0`。

`seconds` 字段是最后一次续跑分段的耗时或 0（已完成的 28 人世界只读 `info`），**不是**整批总运行时间；不能把它当十年 one-shot 性能。

### 3.3 逐世界对账

对每个世界检查：

- `period.births == beings - starting_beings`
- `period.deaths == starting_beings + births - alive`
- `ticks == 87,600`
- `birth_tick_inferred == 0`
- `death_tick_missing == 0`
- `period_clean == true`

16/16 全部成立；没有世界因对账失败被排除。`starting_beings` 为 28（small 臂）或 1000（thousand 臂）。

## 4. 合并读数

### 4.1 分臂与合计

| 臂 | 世界 | 暴露人年 | 出生 | 死亡 | CBR | CDR |
|---|---:|---:|---:|---:|---:|---:|
| small-10y | 8 | 2,149.06 | 7 | 20 | 3.25‰ | 9.30‰ |
| thousand-10y | 8 | 77,804.11 | 735 | 921 | 9.44‰ | 11.83‰ |
| 合计 | 16 | 79,953.17 | 742 | 941 | 9.28‰ | 11.76‰ |

整数读数（`aggregate.json`）：small `person_years_x100=214906`、births 7、deaths 20、CBR 325、CDR 930；thousand `7780411`、735、921、CBR 944、CDR 1183；combined `7995317`、742、941、CBR 928、CDR 1176。

### 4.2 逐世界

| 臂 | seed | alive | beings | 出生 | 死亡 | 人年 | CBR | CDR | state_hash 前 8 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| small | 1 | 27 | 30 | 2 | 3 | 267.08 | 7.48‰ | 11.23‰ | `c14e7032` |
| small | 2 | 28 | 28 | 0 | 0 | 280.00 | 0 | 0 | `0bcef237` |
| small | 3 | 24 | 28 | 0 | 4 | 249.00 | 0 | 16.06‰ | `1e37b16f` |
| small | 4 | 27 | 31 | 3 | 4 | 269.10 | 11.14‰ | 14.86‰ | `4d3e2a8f` |
| small | 5 | 24 | 28 | 0 | 4 | 256.00 | 0 | 15.62‰ | `8a6ee2dd` |
| small | 6 | 29 | 30 | 2 | 1 | 288.88 | 6.92‰ | 3.46‰ | `9e3fa664` |
| small | 7 | 25 | 28 | 0 | 3 | 260.00 | 0 | 11.53‰ | `cb40ce8a` |
| small | 8 | 27 | 28 | 0 | 1 | 279.00 | 0 | 3.58‰ | `48b85575` |
| thousand | 1 | 1009 | 1087 | 87 | 78 | 10004.34 | 8.69‰ | 7.79‰ | `228ed74c` |
| thousand | 2 | 1024 | 1093 | 93 | 69 | 10031.90 | 9.27‰ | 6.87‰ | `6b7f97c0` |
| thousand | 3 | 1032 | 1093 | 93 | 61 | 10180.61 | 9.13‰ | 5.99‰ | `d7eaf00f` |
| thousand | 4 | 1031 | 1104 | 104 | 73 | 10047.47 | 10.35‰ | 7.26‰ | `b0f49b90` |
| thousand | 5 | 1004 | 1086 | 86 | 82 | 9974.72 | 8.62‰ | 8.22‰ | `12f4f348` |
| thousand | 6 | 871 | 1088 | 88 | 217 | 9147.40 | 9.62‰ | 23.72‰ | `18c1ec5e` |
| thousand | 7 | 804 | 1085 | 85 | 281 | 8241.94 | 10.31‰ | 34.09‰ | `04b1363a` |
| thousand | 8 | 1039 | 1099 | 99 | 60 | 10175.73 | 9.72‰ | 5.89‰ | `15711fa7` |

### 4.3 合并年龄带（全因）

| 年龄带 | 暴露人年 | 死亡 | 死亡率 |
|---|---:|---:|---:|
| 0–4 | 4,200.87 | 22 | 5.23‰ |
| 5–9 | 4,397.53 | 14 | 3.18‰ |
| 10–14 | 4,197.93 | 19 | 4.52‰ |
| 15–19 | 4,724.93 | 18 | 3.80‰ |
| 20–24 | 6,084.58 | 31 | 5.09‰ |
| 25–29 | 6,978.08 | 38 | 5.44‰ |
| 30–34 | 6,999.07 | 37 | 5.28‰ |
| 35–39 | 6,805.41 | 20 | 2.93‰ |
| 40–44 | 6,702.17 | 26 | 3.87‰ |
| 45–49 | 6,628.63 | 32 | 4.82‰ |
| 50–54 | 5,179.25 | 18 | 3.47‰ |
| 55–59 | 3,046.56 | 5 | 1.64‰ |
| 60–64 | 2,300.94 | 10 | 4.34‰ |
| 65–69 | 2,594.78 | 14 | 5.39‰ |
| 70–74 | 3,002.13 | 24 | 7.99‰ |
| 75–79 | 3,078.58 | 150 | 48.72‰ |
| 80–84 | 2,282.69 | 265 | 116.09‰ |
| 85+ | 748.79 | 198 | 264.42‰ |

合计死亡数 941，与 4.1 一致。0–59 各带不是 0：这些带里既有 Fate/Disease/Infant，也有 War；本表不能拆成自然死亡。

## 5. 死因与口径

### 5.1 全账本

| 死因 | 计数 |
|---|---:|
| Fate | 598 |
| War | 334 |
| Disease | 5 |
| Infant | 4 |
| Maternal | 0 |
| 合计 | 941 |

逐世界死因：

| 臂 | seed | 死亡 | War | Fate | Disease | Infant |
|---|---:|---:|---:|---:|---:|---:|
| small | 1 | 3 | 0 | 3 | 0 | 0 |
| small | 2 | 0 | 0 | 0 | 0 | 0 |
| small | 3 | 4 | 0 | 4 | 0 | 0 |
| small | 4 | 4 | 0 | 4 | 0 | 0 |
| small | 5 | 4 | 0 | 4 | 0 | 0 |
| small | 6 | 1 | 0 | 1 | 0 | 0 |
| small | 7 | 3 | 0 | 3 | 0 | 0 |
| small | 8 | 1 | 0 | 1 | 0 | 0 |
| thousand | 1 | 78 | 0 | 77 | 1 | 0 |
| thousand | 2 | 69 | 0 | 67 | 1 | 1 |
| thousand | 3 | 61 | 0 | 61 | 0 | 0 |
| thousand | 4 | 73 | 0 | 72 | 1 | 0 |
| thousand | 5 | 82 | 0 | 81 | 1 | 0 |
| thousand | 6 | 217 | 124 | 92 | 0 | 1 |
| thousand | 7 | 281 | 210 | 69 | 0 | 2 |
| thousand | 8 | 60 | 0 | 59 | 1 | 0 |

### 5.2 War 对 CDR 的影响

War 只出现在 `thousand-10y` seed 6（124）与 seed 7（210）。这两个世界的全因 CDR 为 23.72‰ / 34.09‰；其余千人世界为 5.89–8.22‰。

剔除 War 后：

- 千人档死亡 `921 − 334 = 587`，人年 77,804.11，自然 CDR **754**（7.54‰）；CBR 仍 944（9.44‰）。
- 合计死亡 `941 − 334 = 607`，人年 79,953.17，自然 CDR **759**（7.59‰）；CBR 仍 928（9.28‰）。
- 千人 seed 6 自然 CDR `93 / 9,147.40 = 1,016`（10.16‰）；seed 7 `71 / 8,241.94 = 861`（8.61‰）；其余千人世界为 599–822。

瑞士 2024 参照是 CBR 8.7‰、CDR 7.93‰。因此“剔除 War 后的自然死亡”与参照同量级；**全因 CDR 11.76‰ 不能直接与 7.93‰ 比**。

### 5.3 口径缺口

`DemographyView` 目前只给：

- 总死亡按年龄带（18 带）；
- 总死亡按原因（全账本）。

它**没有**“死因 × 年龄带”交叉表，也没有“自然死亡口径”的开关。因此：

- 0–59 的全因死亡率包含 War，不能当自然年龄别死亡率；
- 无法从现有 `info` 直接算“自然死亡的年龄别死亡率”；
- 若要 E7a 走 D3，必须先裁定 E7a 的分母/分子是全因还是自然率，以及 War 是否属于 E7a；若要求自然率，还需要新增只读交叉投影（另立批次），不能在 R71 里假装已有。

## 6. 回放

`replay.mjs` 对每臂 seed 1 执行 `worldctl replay --to 87600`。`worldctl replay` 的实际语义是“从最近可用保存重放记录历史”，本次两臂都从 tick 78,840 的保存重放到 87,600，`ticks_compared=8,760`；它不是从创世重放 87,600 tick。

| 臂 | code | ok | 重放区间 | ticks_compared | first_divergence | state_hash | 期望 hash | 秒 |
|---|---:|---|---|---:|---|---|---|---:|
| small-10y seed=1 | 0 | true | 78,840 → 87,600 | 8,760 | `null` | `c14e7032…` | `c14e7032…` | 356.75 |
| thousand-10y seed=1 | 0 | true | 78,840 → 87,600 | 8,760 | `null` | `228ed74c…` | `228ed74c…` | 756.47 |

两臂的 `saves_verified` 都包含 tick 78,840（`3470154b…` / `765824ff…`）与 tick 87,600（`c14e7032…` / `228ed74c…`）；`oldest_baseline_tick=70,080`，但本次 replay 用的基线是 78,840。`replay.txt` 的 stderr 明确写“replayed 8760 ticks from the save at tick 78840 … and matched the trace”。

因此回放证明的是：

- 最后一段 8,760 tick 从保存快照重放，`first_divergence=null`；
- 重放终点 `state_hash` 与矩阵行逐位相同；
- 不证明从 tick 0 到 87,600 的 87,600 tick 全段逐 tick 一致。

`replay.json` 的 `final_hash` 是 trace 哈希，和 `state_hash` 不是同一个字段；本文件只把 `state_hash` 与矩阵行比较，不把 `final_hash` 当快照哈希。

## 7. 门禁

### 7.1 全量测试

`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1` 在 R71 上 exit 0：

- **207 段 / 4,158 passed / 0 failed / 9 ignored / 1 filtered**；
- `test-all.txt` 末尾 `EXIT_CODE=0`；
- 与 R70 的 207 段 / 4,158 passed 完全相同；R71 没有新增或修改 Rust 测试。

### 7.2 静态检查

| 检查 | 结果 | 文件 |
|---|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 | `clippy.txt` |
| `cargo fmt --all -- --check` | exit 0 | `fmt-check.txt` |
| `git diff --check` | exit 0；只有 CRLF/LF 提示，无空白错误 | `diff-check.txt` |
| `just check-generated` | exit 0 | `check-generated.txt` |
| `just check-boundaries` | exit 0 | `check-boundaries.txt` |
| `just check-repo-map` | exit 0 | `check-repo-map.txt` |
| `just check-assets` | exit 0 | `check-assets.txt` |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | **16 PASS / 0 FAIL**；分布 D1 63 / D2 36 / D3 1 / N/A 44 | `grid-audit.txt` |

### 7.3 六臂

`just test-population` **158.1 秒 exit 0**，六条 `state_hash` 与 R70 逐位相同：

| 臂 | alive / births / deaths | state_hash |
|---|---|---|
| trade_off | 746 / 0 / 254 | `e5729176af81fdaa8a15fee9abb2b7114fd9fd7537d7b9b980dce52aabc0bcbc` |
| trade_on | 988 / 0 / 12 | `ec4eaf579be457df9eb76256dd0832b6b006287d6499fa1410ee1808593c5c24` |
| movement_on | 988 / 0 / 12 | `014663d3c740e509e8f789916a12bfca67b7fbdbc793731bb25fcff2e962cff2` |
| world_live | 988 / 0 / 12 | `eb9f7123ffc89d06ae2e891eaba20d4107dcc05005b700ab2bcdda87c8016910` |
| forage_only | 988 / 0 / 12 | `a606e5c062aeba9906a93ddde9ee09c2b2a4e42af4fca5e79e085f47bde2b035` |
| nature_live | 988 / 0 / 12 | `9abc1b6d8c36166655f4178b21a34a3200e23a07bd747fc44113e030b4c569f3` |

`test-population.txt` 末尾为 `test-population: 158.1 s wall, exit 0` 与 `EXIT_CODE=0`。

## 8. 记录

### 8.1 已实测

- 16/16 世界 `new`/`tick`/`info` 成功，全部 tick 87,600。
- 16/16 逐世界 `period` 对账通过，`birth_tick_inferred=0`、`death_tick_missing=0`。
- 合并与分臂 CBR/CDR、18 个年龄带、逐世界死因均由 `info` 原始 JSON 重算，整数读数与 `aggregate.json` 一致。
- `summarize.mjs` 的 BigInt 修复后 exit 0，`aggregate.json`/`summary.md`/`summarize.txt` 已生成。
- `death-causes.json` 由 16 个世界的 `info.demography.deaths_by_cause` 直接导出，不是手填。

### 8.2 推断

- “自然 CDR 7.54‰/7.59‰”是把 War 从总死亡中剔除后的算术结果；它不是引擎内置口径，也没有改任何状态。
- 战死集中在 seed 6/7 是这两个世界的实际事件账本结果；本批没有把 War 归因到具体年龄、地点或战斗，只按死因码汇总。

### 8.3 未验证

- 未做“死因 × 年龄带”交叉；未验证 0–59 各带的自然死亡率。
- 未做分年龄生育率（ASFR）分母、真实生命表、家庭户迁移、任意区间查询。
- 未把 16 个世界跑到 87,600 之后的第二年；窗口终点就是 tick 87,600。
- 未做十年 one-shot 性能；`seconds` 不是总耗时。

### 8.4 偏差

- 首版 one-shot 长跑被宿主/后台任务终止，未产生可用结果；改用分块 + `resume.mjs` 续跑。失败日志保留在 `run-matrix.txt`，最终续跑日志在 `resume-2.txt`。
- `summary.json` 的 `seconds` 字段混合了“最后一段耗时”和“只读 info 的 0”，不能当性能数据；这是字段语义偏差，已在 §3.2 标明。
- 千人档 seed 6/7 的全因 CDR 显著高于其他 seed；原因是 War，不是疾病或报告错误。已单列，不与自然 CDR 混报。

### 8.5 剩余风险

- 28 人档十年只有 7 个出生 / 20 个死亡，CBR/CDR 受小样本支配；不能用它单独证明人口率稳定。
- 千人档 8 个 seed 的死亡数从 60 到 281，方差很大；合并率不能替代逐世界分布。
- War 是现有战斗/探险机制的产物，不是现实战争校准；把 War 剔除后的“自然率”仍不是完整生命表。
- `S6-E7a`/`E7e` 仍 D2；D3 需要用户裁定，且若要求自然年龄别死亡率，还需要新的只读投影。

### 8.6 复现命令

```powershell
# 不要重跑 run-matrix.mjs：它会删除 .tmp/r71
node jobs/r71-e7a-10y/resume.mjs
node jobs/r71-e7a-10y/summarize.mjs
node jobs/r71-e7a-10y/replay.mjs
```
