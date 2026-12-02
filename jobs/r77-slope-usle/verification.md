# R77 验收：坡度接入 USLE

> 状态：passed（2026-12-01，全量门禁与静态检查均通过）  
> 契约：[`contract.md`](contract.md)  
> 主证据：[`info-seed1.json`](info-seed1.json)、[`verify-slope-ls.txt`](verify-slope-ls.txt)、[`matrix.json`](matrix.json)、[`summary.json`](summary.json)、[`replay.json`](replay.json)、[`census-six-arms.json`](census-six-arms.json)

## 1. 结论

R77 把 R76 已派生的 `Region` 坡度接进 R48 的 USLE：`LS` 不再固定 0.3，而由 `slope_bp` 按

```text
LS = (100 / 22.13)^0.5 · (65.41 sin²θ + 4.56 sinθ + 0.065)
sinθ = s / sqrt(1 + s²),  s = slope_bp / 10_000
```

计算，再乘回 `A = R · K · LS · C · P`。没有新增世界状态、没有改 `SchemaVersion`（仍是 38）、没有建 DEM 或 heightmap；坡度仍由 `Region::climate_code` + `Region::y` 纯函数给出。

**`S6-E4` / `S7-E4` 保持 D2，不升 D3**。R76 的 15 条现实参照坡度和可复算的 USLE 让这两格从「LS 是常量」推进到「同一气候在陡坡与缓坡上有不同地力」，但没有真实流域坡度分布、土壤质地/`K` 实测和多年侵蚀量/产量对照；坡长 100 m、指数 0.5、LS 上限 3.0 都是模型假设。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 公式与实现

### 2.1 整数 LS

`crates/world-hydro/src/soil.rs`：

- `SLOPE_LENGTH_BP = 3_000` 保留为 R48 固定 `LS=0.3` 的兼容常量；
- `SLOPE_LENGTH_M = 100`、`MAX_SLOPE_LENGTH_BP = 30_000`；
- `LENGTH_FACTOR_BP = 21_257`，即 `(100/22.13)^0.5 ≈ 2.1257`；
- `slope_length_factor_bp(slope_bp)` 把坡度夹到 `0 … 10_000`，根号内先乘 `1e6` 保留分母精度，`sinθ` 用 `1e9` 定点，`i64::isqrt` + `i128` 中间量，不调用 libm；
- `annual_loss_t_per_ha_x100_with_slope`、`fertility_after_erosion_bp_with_slope`、`farming_soil_bp_with_slope` 是带坡度路径；
- `annual_loss_t_per_ha_x100`、`fertility_after_erosion_bp`、`farming_soil_bp` 保持固定 `LS=0.3`，作为旧诊断/兼容路径。

`L = 100 m`、`m = 0.5`、`LS` 上限 3.0 都是模型假设，不是田块实测；R76 的 15 条参照剖面最大坡度 379 bp（3.79%），远低于上限。

### 2.2 接线

- `crates/world-sim/src/systems/farming_system.rs` 的田块收成从 `farming_soil_bp(climate)` 改为 `farming_soil_bp_with_slope(climate, slope_bp)`；`region_slope_bp(state, location)` 从地点所在区域读 `terrain::region_slope_bp(region)`，缺失时返回 `None` 并由调用方按 0 处理。
- `tools/dev/worldctl/src/commands.rs` 的 `info.soil` 每区域追加 `slope_bp`、`ls_bp`、`erosion_t_per_ha_x100`、`farming_soil_bp`，侵蚀与地力都走带坡度函数。
- 未知气候码仍返回 `UNKNOWN_SOIL_BP`；`slope_bp` 缺失/非正按 0 处理，不猜中位数。

## 3. 投影

`worldctl info --world-dir .tmp/r77/small-year-seed1` 的 `soil` 七行（完整输出见 [`info-seed1.json`](info-seed1.json)）：

| 区域 | 气候码 | slope_bp | ls_bp | 侵蚀 0.01 t/(ha·yr) | 耕地地力 bp | R48 固定 LS 地力 |
|---|---:|---:|---:|---:|---:|---:|
| `continental_dry 6` | 10 | 73 | 2,163 | 246 | 4,975 | 4,966 |
| `ice_cap 2` | 13 | 313 | 5,775 | 28 | 0 | 0 |
| `mediterranean 5` | 6 | 13 | 1,510 | 1,418 | 8,745 | 8,493 |
| `tropical_monsoon 3` | 1 | 2 | 1,401 | 6,721 | 7,790 | 6,409 |
| `tropical_rainforest 1` | 0 | 17 | 1,550 | 7,418 | 6,387 | 5,346 |
| `tropical_savanna 4` | 2 | 25 | 1,632 | 1,294 | 5,845 | 5,714 |
| `tundra 7` | 12 | 61 | 2,024 | 45 | 2,997 | 2,996 |

默认区域的坡度都低于 4%，除 `ice_cap` 外 `LS` 都低于 0.3，所以侵蚀量下降、耕地地力上升；`ice_cap` 的 313 bp 让 `LS` 升到 0.5775、侵蚀从 14 升到 28，但它的未侵蚀肥力本来就是 0，耕地地力仍是 0。这一升一降说明 `LS` 确实在随坡度变化，不是给所有区域乘了同一个新常数。

`verify-slope-ls.mjs` 用独立浮点实现复算每一行的 `ls_bp` 与 `farming_soil_bp`，并检查 R76 的 15 条参照剖面坡度非负：

```text
RESULT PASS rows=7 reference_profiles=15 max_ls_bp=30000
```

七行 `ls_bp` 与浮点值差 0–1 bp，地力逐行相等；原始日志 [`verify-slope-ls.txt`](verify-slope-ls.txt)。R48 的旧固定 `LS` 路径由 `the_legacy_fixed_ls_path_is_unchanged` 逐位对照，未被悄悄改语义。

## 4. 真实世界

`run-matrix.mjs` 用 release `worldctl` 新建 8 个 28 人 + 8 个 1000 人世界（`realistic_earth`，seed 1–8），每个 `worldctl tick --ticks 8760` 一次推进，再读 `info`。16/16 成功，无 panic；完整读数见 [`worlds.csv`](worlds.csv) 与 [`matrix.json`](matrix.json)，汇总见 [`summary.json`](summary.json)。

| 指标 | small 8 世界 | thousand 8 世界 | 合计 |
|---|---:|---:|---:|
| 起始 beings | 224 | 8,000 | 8,224 |
| 结束时 alive | 224 | 8,029 | 8,253 |
| 结束时 being | 225 | 8,059 | 8,284 |
| 期间出生 | 1 | 59 | 60 |
| 期间死亡 | 1 | 30 | 31 |
| events | 32,717 | 32,186 | 64,903 |
| mutations | 15,302,912 | 308,508,782 | 323,811,694 |
| archive records | 65,362 | 122,172 | 187,534 |
| archive bytes | 5,929,239 | 11,458,013 | 17,387,252 |

逐世界 `tick=8760`、`alive=being_count−deaths`、`state_hash` 为 64 位十六进制，全部通过；逐世界耗时总和 small 300.6 秒、thousand 882.9 秒（4 并发，含 `new`/`tick`/`info`）。

**与 R76 的对照**：起始/存活/being/出生/死亡与 events 六项计数逐位相同（8,224 / 8,253 / 8,284 / 60 / 31 / 64,903），**16 条 `state_hash` 全部换新（0/16 与 R76 相同）**；`mutations` 从 323,811,645 到 323,811,694（+49），来自粮食收成变化，不是人口变化。这正是「地力改了饭碗里的粮，没有直接改生死」的签名。

**坡度不是只在一个 seed 上生效**：4 个 small + 4 个 thousand 世界没有 `continental_dry` 区域，因此 `soil_continental_dry_farming_bp=null`，这不是读取失败；雨林区在所有 16 个世界都有，但 `Region.y` 不同，`ls_bp` 出现 1,550 与 1,643 两档、耕地地力 6,387 与 6,321 两档。同一气候码在不同地形档得到不同地力，是 R77 要证明的行为。

最终 build 另用 `.tmp/r77/recheck-small1` 与 `.tmp/r77/recheck-thousand1` 各重跑一次 8,760 tick，终点 `a5bd6bd8…` / `60b2767c…` 与矩阵 seed 1 逐位相同，排除「矩阵跑在精度修正前的旧二进制上」这一可能。

## 5. 回放

两档 seed 1 各在 tick 4,380 保存一次、再推进到 8,760 后 `worldctl replay --to 8760`：

| 臂 | baseline tick | target tick | ticks_compared | first_divergence | state_hash（目标） | final_hash（回放后） |
|---|---:|---:|---:|---|---|---|
| small | 4,380 | 8,760 | 4,380 | `null` | `a5bd6bd8…` | `02a4023c…` |
| thousand | 4,380 | 8,760 | 4,380 | `null` | `60b2767c…` | `b9fe03d0…` |

两档 replay 均 exit 0。不是从创世重放 8,760 tick；`final_hash` 是 scratch 副本的终点，与已保存世界的 `state_hash` 不同是 `replay` 的既有语义。原始日志 [`replay.txt`](replay.txt)，摘要 [`replay.json`](replay.json)。

## 6. 六臂

改前的 `just test-population` 是 **exit 101**：7 个测试通过，只有 `the_market_only_arms_still_produce_their_recorded_hashes` 失败，六条 `state_hash` 全部与 R76 锚点不同；`every_arm_stays_inside_the_committed_baseline_bands` 通过，说明计数/粮食/运输都还在窄带内。原始输出 [`test-population-before-repin.txt`](test-population-before-repin.txt)。这不是行为越界，是 hash 作为溯源字段的预期位移。

重钉只替换六臂的 `alive`/`births`/`deaths`/逐地点死亡/粮食/运输/`state_hash` 锚点，`tolerance` 与各臂 `bands` 一个数未改；脚本 [`repin-baseline.mjs`](repin-baseline.mjs)，完整读数 [`census-six-arms.json`](census-six-arms.json)。重钉后 `just test-population` **163.7 秒 exit 0，8 passed / 0 failed**（另有 budget/coverage/migration/money/movement/stages 共 13 条全过），`test-population.txt` 为原始日志。

| 臂 | alive | births | deaths | state_hash |
|---|---:|---:|---:|---|
| `trade_off` | 752 | 0 | 248 | `b1e4a1b5…` |
| `trade_on` | 1,000 | 0 | 0 | `ffcc164d…` |
| `movement_on` | 1,000 | 0 | 0 | `f01e734f…` |
| `world_live` | 1,000 | 0 | 0 | `2ab7025c…` |
| `forage_only` | 1,000 | 0 | 0 | `a61ffddf…` |
| `nature_live` | 1,000 | 0 | 0 | `d11a9d9a…` |

与 R76 相比，六臂人口计数、逐地点死亡全部逐位不变；运输四项也不变（`trade_on` 37,805/33,347/4,458/810、`world_live` 32,047/28,319/3,728/54、`nature_live` 33,902/29,950/3,952/946）。粮食锚点小幅上移：`trade_off` 雨林 site 1 35,172→35,287 g、季风 site 1 12,919→13,074 g；`trade_on` 雨林 site 1 13,130→13,245 g。六条 `state_hash` 全换，band 宽度一条未改。

## 7. 门禁

| 门禁 | 结果 | 日志 |
|---|---|---|
| `cargo test -p world-hydro --lib` | 20 passed / 0 failed | [`test-hydro.txt`](test-hydro.txt) |
| `cargo build --release -p worldctl` | exit 0，34.15 秒 | [`build-release.txt`](build-release.txt) |
| `just test-population`（改前） | exit 101，仅 hash 测试失败，band 全过 | [`test-population-before-repin.txt`](test-population-before-repin.txt) |
| `just test-population`（重钉后） | 163.7 秒 exit 0，8 passed | [`test-population.txt`](test-population.txt) |
| 16 世界矩阵 | 16/16，checks 全 true | [`summary.json`](summary.json) |
| 两档 replay | 均 exit 0，`first_divergence=null` | [`replay.json`](replay.json) |
| 全量测试 | **207 段 / 4,180 passed / 9 ignored / 1 filtered，exit 0**（复跑；首跑 4,179 passed / 1 failed 为 `process_tree` 启动顺序竞态，隔离复跑通过） | [`test-all-rerun.txt`](test-all-rerun.txt)、[`test-all-rerun-exit.txt`](test-all-rerun-exit.txt)、首跑 [`test-all.txt`](test-all.txt) |
| `just world-golden` | exit 0，234 向量 / 33 archetype/seed 世界 | [`world-golden.txt`](world-golden.txt) |
| clippy | `cargo clippy --workspace --all-targets -- -D warnings` exit 0 | [`clippy.txt`](clippy.txt) |
| fmt | `cargo fmt --all --check` exit 0 | [`fmt-check.txt`](fmt-check.txt) |
| `check-generated` / `check-repo-map` / `check-boundaries` / `check-assets` / `kernel-vectors` | 五项全 exit 0 | [`checks.txt`](checks.txt) |
| 144 格审计 | **16 PASS / 0 FAIL**，618 处 `文件:行` 全部存在 | [`grid-audit.txt`](grid-audit.txt) |

首跑 `test-all.txt` 有 1 条失败：`crates/process-guard/tests/process_tree.rs` 的 `closing_the_job_handle_early_kills_the_tree_but_not_its_owner` 在 `Tree::start` 读到 level2 公告时，还没读到 owner 的 `CHILD pid=`，断言得到 `left: None`；这是测试自身的管道行序竞态，不是 R77 代码路径。单独复跑该用例（`process-tree-cargo-rerun.txt`）与全量复跑（`test-all-rerun.txt`）均通过。没有修改该测试，也没有把它从门禁里跳过。

## 8. 判定与边界

**`S6-E4` / `S7-E4` 仍是 D2**：

- 有 15 个气候码的土壤参照、R76 的 15 条现实参照坡度剖面、可复算的 USLE 和 16 个真实世界；
- 但没有真实流域的坡度分布、土壤质地与 `K` 实测，也没有多年侵蚀量/产量对照；
- 坡长 100 m、`m=0.5`、地力折减封顶、LS 上限都是模型假设；
- R76 的坡度是 15 个参照城市中心 ±0.25° 的局部 SRTM/ASTER 统计，不是这个世界的地形测绘；世界仍无经纬度、DEM 栅格与水土保持措施（`P=1`）。

因此本批只把 gap 从「LS 固定 0.3，山区与平原一样」收窄到「坡度已接入 USLE，但坡度本身是气候参照的派生值，不是流域实测」。144 格整格分布不变。
