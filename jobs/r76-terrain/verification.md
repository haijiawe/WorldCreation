# R76 验收：地形派生与运输阻力

> 状态：passed（2026-12-01）  
> 契约：[`contract.md`](contract.md)  
> 主证据：[`reference.json`](reference.json)、[`reference-check.txt`](reference-check.txt)、[`route-check.txt`](route-check.txt)、[`matrix.json`](matrix.json)、[`replay.json`](replay.json)、[`census-six-arms.json`](census-six-arms.json)

## 1. 结论

R76 把地形做成 `Region::climate_code` + `Region::y` 的确定函数：15 个气候码各有一套现实参照城市的局部地形剖面，给出低地/内陆/高地高程与坡度；`logistics_system::route_hops` 与 `trade_system::hops_between` 共用 `terrain::extra_hops`，按高程差加 0–2 跳。没有新增世界状态、没有改 schema、没有建 heightmap 或 DEM 栅格。

**`S6-E1` / `S7-E1` 保持 D2**：它填了区域层 `elevation_m`/`slope_bp` 的空白，把 gap 从「区域没有高程、纯曼哈顿」收窄到「有气候派生高程/坡度和运输阻力，但没有世界经纬度、没有真实 DEM、没有路网」。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 参照数据

数据源是 OpenTopoData v1：15 个参照城市中心 ±0.25° 的 5×5 网格，步长 0.125°，每城 25 点。`srtm90m` 覆盖 60°N–56°S；雅库茨克、诺里尔斯克、伊卢利萨特 3 城改用 `aster30m`。合计 375 点、0 空值。

每城取：

- `lowland_elevation_m` = 25 点 p10；
- `inland_elevation_m` = p50；
- `highland_elevation_m` = p90；
- `relief_m` = p90 − p10；
- 三档坡度 = 按高程三分位分组后组内 3×3 中心差分坡度的中位数（bp）。

`verify-reference.mjs` 从 `reference.json` 的 375 个原始采样点复算每条剖面并逐字段对照，输出：

```text
PASS profiles=15 samples=375 empty=0 lowland<=inland<=highland=15/15
```

原始日志 [`reference-check.txt`](reference-check.txt)。15 条完整剖面写在 `crates/world-sim/src/terrain.rs` 的 `TERRAIN_BY_CLIMATE`，`reference_city` 与 `dataset` 一并保留，方便追溯。

## 3. 语义与接线

### 3.1 区域高程

`Region.y` 的语义是 `0 海岸 / 1 内陆 / 2 高地`：

```text
elevation_m(region) = lowland  if y == 0
                      inland   if y == 1
                      highland if y >= 2
```

`y > 2` 不另造第四档，按高地处理；当前生成器只产 0..=2。未知气候码返回 `None`，调用方显式降级为 0，不猜中位数。

### 3.2 运输额外跳数

```text
extra_hops(a, b) = min(2, abs(elevation(a) - elevation(b)) / 250)
```

平坦或同一区域为 0。`logistics_system::route_hops` 把它加在曼哈顿距离之后、`clamp(1, 3)` 之前；`trade_system::hops_between` 把它加在曼哈顿距离之后、按 `trade_max_extra_hops` 封顶之前。两条路径共用同一函数，不各写一份。

### 3.3 投影

`worldctl info` 的 `terrain` 数组每区域一行：`region`、`climate_code`、`x`、`y`、`band`、`elevation_m`、`slope_bp`、`relief_m`、`reference_city`、`dataset`。完整输出见 [`info-seed1.json`](info-seed1.json)。

默认 seed 1 世界 7 区：

| 区域 | 气候码 | x | y | 档 | 高程 m | 坡度 bp | 参照城市 | 数据集 |
|---|---:|---:|---:|---|---:|---:|---|---|
| `continental_dry 6` | 10 | 2 | 1 | inland | 1,683 | 73 | 丹佛 | srtm90m |
| `ice_cap 2` | 13 | 0 | 2 | highland | 236 | 313 | 伊卢利萨特 | aster30m |
| `mediterranean 5` | 6 | 2 | 0 | coast | 0 | 13 | 巴塞罗那 | srtm90m |
| `tropical_monsoon 3` | 1 | 1 | 0 | coast | 0 | 2 | 孟买 | srtm90m |
| `tropical_rainforest 1` | 0 | 0 | 0 | coast | 8 | 17 | 马瑙斯 | srtm90m |
| `tropical_savanna 4` | 2 | 1 | 1 | inland | 27 | 25 | 达累斯萨拉姆 | srtm90m |
| `tundra 7` | 12 | 3 | 0 | coast | 18 | 61 | 诺里尔斯克 | aster30m |

### 3.4 路线证据

`verify-routes.mjs` 从 `info-seed1.json` 复算默认世界的短路线：

```text
PASS regions=7 short_pairs=4 continental_dry->tropical_savanna trade=2->4 logistics=2->3
```

`continental_dry 6 -> tropical_savanna 4` 曼哈顿 1、`extra_hops=2`；贸易跳数从 2 变 4，logistics 从 2 变 3。另 3 条短路线也因丹佛高程多跳。日志 [`route-check.txt`](route-check.txt)。

单元夹具另证同气候、同曼哈顿距离 1 时，低地 `route_hops=2`、高地（0→312 m）`route_hops=3`（`a_highland_destination_adds_a_hop_to_a_one_step_crossing`）；既有 trade 高地测试证明同曼哈顿距离的高地路线更贵。

## 4. 真实世界

`run-matrix.mjs` 用 release `worldctl` 新建 8 个 28 人 + 8 个 1000 人世界（`realistic_earth`，seed 1–8），每个 `worldctl tick --ticks 8760` 一次推进，再读 `info`。16/16 成功，无 panic。

| 指标 | small 8 世界 | thousand 8 世界 | 合计 |
|---|---:|---:|---:|
| 起始 beings | 224 | 8,000 | 8,224 |
| 结束时 alive | 224 | 8,029 | 8,253 |
| 结束时 being | 225 | 8,059 | 8,284 |
| 期间出生 | 1 | 59 | 60 |
| 期间死亡 | 1 | 30 | 31 |
| events | 32,717 | 32,186 | 64,903 |
| mutations | 15,302,912 | 308,508,733 | 323,811,645 |
| 耗时（秒） | 350.8 | 1,032.4 | 1,383.2 |

逐世界 `tick=8760`、`alive=being_count-deaths`、`state_hash` 为 64 位十六进制，全部通过；逐世界读数见 [`worlds.csv`](worlds.csv)，完整 JSON 见 [`matrix.json`](matrix.json)。

seed 1 两档终值：small `alive=28 / being=28 / state_hash=0e07be51…`；thousand `alive=1,002 / being=1,008 / 6 死 / state_hash=d5b841a5…`。这与 16 世界汇总的 224 / 8,029 一致。

## 5. 回放

两档 seed 1 各在 tick 4,380 保存一次，再 `worldctl replay --to 8760`：

| 臂 | baseline tick | target tick | ticks_compared | first_divergence | state_hash（目标） | final_hash（回放后） |
|---|---:|---:|---:|---|---|---|
| small | 4,380 | 8,760 | 4,380 | `null` | `0e07be51…` | `dac8829d…` |
| thousand | 4,380 | 8,760 | 4,380 | `null` | `d5b841a5…` | `da43f6be…` |

两档 replay 均 exit 0。不是从创世重放 8,760 tick。原始日志 [`replay.txt`](replay.txt)，整理摘要 [`replay.json`](replay.json)。

## 6. 六臂

`just test-population` 在最终代码上 **295.1 秒 exit 0，8 passed / 0 failed**。地形改变贸易路线后：

| 臂 | alive | births | deaths | state_hash |
|---|---:|---:|---:|---|
| `trade_off` | 752 | 0 | 248 | `2f635b64…`（未变） |
| `trade_on` | 1,000 | 0 | 0 | `b74396c3…` |
| `movement_on` | 1,000 | 0 | 0 | `5225fe38…` |
| `world_live` | 1,000 | 0 | 0 | `0ddfcae1…` |
| `forage_only` | 1,000 | 0 | 0 | `9259f632…` |
| `nature_live` | 1,000 | 0 | 0 | `dd9555d7…` |

`trade_off` 无贸易，hash、计数与逐地点死亡逐位不变；其余五臂 alive/births/deaths 与逐地点死亡也未变，只有粮食、运输与 hash 移动：

- `trade_on` 运量 37,351/33,476/3,875/802 → 37,805/33,347/4,458/810；
- `trade_on` 雨林 site1 19,132→13,130、草原 site1 817→3,194；
- `world_live` 雨林 site1 23,892→17,532、草原 site1 848→3,230；
- `nature_live` 雨林 site1 39,586→35,415、草原 site1 3,487→6,842。

解释：贸易路线按高程差变贵后，市场从雨林向草原重分配，属于运输成本变化，不是死亡通道或生育通道变化。`tests/population/baseline.json` 只重钉六条 `state_hash` 的读数（`trade_off` 逐位不变，其余五条换新）、`deaths_by_location`、`grain_by_location`、`transport` 与 alive/births/deaths，band 宽度一条未改。完整读数 [`census-six-arms.json`](census-six-arms.json)，重钉前失败日志 [`test-population-before-repin.txt`](test-population-before-repin.txt)，重钉后通过日志 [`test-population.txt`](test-population.txt)。

## 7. 门禁

| 门禁 | 结果 |
|---|---|
| G1 参照数据 | PASS：15 条剖面 / 375 点 / 0 空值 / 单调 15/15 |
| G2 纯函数 | `world-sim` terrain 单测通过；15 个气候码有剖面，未知码降级 0，`y=0/1/2/9` 与 `extra_hops` 边界符合契约 |
| G3 运输 | logistics 与 trade 都引用 `terrain::extra_hops`；默认世界 4 条短路线多跳；高地单测通过 |
| G4 真实世界 | 16/16 世界、各 8,760 tick、无 panic、schema 仍 38 |
| G5 回放 | 两档 `first_divergence=null`、`ticks_compared=4,380` |
| G6 回归 | PASS：全量 207 段 / 4,175 passed、六臂 295.1 秒、world-golden 234 向量、144 格审计 16 PASS、clippy/fmt 0，详见下 |

- 六臂：**295.1 秒 exit 0，8 passed / 0 failed**（[`test-population.txt`](test-population.txt)）。
- 全量：**PASS，207 段 / 4,175 passed / 9 ignored / 1 filtered，exit 0**（[`test-all-final.txt`](test-all-final.txt)，命令见 §9）。
- `just world-golden`：**PASS，234 向量 / 33 archetype/seed 世界，exit 0**（[`world-golden.txt`](world-golden.txt)）。
- 144 格审计：**16 PASS / 0 FAIL**，分布 `D1 63 / D2 36 / D3 1 / N/A 44`（[`grid-audit.txt`](grid-audit.txt)）。
- clippy / fmt：clippy **0**（[`clippy.txt`](clippy.txt)）；fmt **0**（[`fmt.txt`](fmt.txt)）。
- `check-generated` / `check-repo-map` / `check-boundaries` / `check-assets` / `kernel-vectors`：**均 exit 0**（[`checks.txt`](checks.txt)）。

## 8. 边界

- **没有世界经纬度**：`Region.x/y` 仍是 5×5 抽象格，`y` 是离海距离档，不是纬度或世界坐标。
- **没有 DEM 栅格/heightmap**：15 条剖面是参照城市中心 ±0.25° 的局部统计，不是气候带全域统计，也不是这个世界的地形测绘；不能把某区域高程读成「现实某城市海拔」。
- **没有真实路网**：`extra_hops` 只是把「翻 1,500 米」与「走平地」在跳数上分开，没有道路、速度、通行时间或季节封路。
- **没有接 USLE 坡度**：R48 的 `LS` 仍固定 0.3，R76 的 `slope_bp` 尚未进入土壤侵蚀。
- **不升 D3**：没有真实世界位置、道路网络或逐格 DEM，两格只做 D2 深化。

## 9. 复现

```text
# 参照数据复算
node jobs/r76-terrain/verify-reference.mjs

# 默认世界路线复算（需要先有 info-seed1.json）
node jobs/r76-terrain/verify-routes.mjs

# 16 世界矩阵（约 23 分钟，4 并发）
node jobs/r76-terrain/run-matrix.mjs

# 六臂
just test-population

# 全量
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1

# 金样 / 网格
just world-golden
node jobs/grid-audit-v2/verify-grid-audit.mjs

# clippy 与其它检查
cargo clippy --workspace --all-targets -- -D warnings
just check-generated
just check-repo-map
just check-boundaries
just check-assets
just kernel-vectors
```
