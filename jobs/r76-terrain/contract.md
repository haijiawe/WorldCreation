# R76 地形派生与运输阻力：S6-E1 / S7-E1 深化（不升 D3）

> 状态：passed（2026-12-01）  
> 验收：[`verification.md`](verification.md)

| 项 | 值 |
| --- | --- |
| 批次 | R76 |
| 设计格 | `S6-E1`（区域层 空间/地理）、`S7-E1`（文明层 空间/地理） |
| 目标 D 级 | D2 深化，**不升 D3**；两格保持 D2 |
| 依赖 | R28（Region/Location/City 三级）、R35（参照城市坐标）、R48（气候纯函数剖面）、R64/R73/R75（真实参照批次的校准写法） |

## 1. 问题

`S6-E1` / `S7-E1` 的 gap 是：`Region{x,y}` 只是 5×5 抽象气候格，`Location` 没有高程/坡度，
跨区域路程仍是曼哈顿距离加一跳，`elevation_m` / `heightmap` 全仓零命中。

R28 已经补了城市层级，但城市层只有「哪个区域里有哪几个地点」，没有地形。结果是：

- `logistics_system::route_hops` 与 `trade_system::hops_between` 对「翻一座 5,000 米的高原」和
  「走过一片三角洲」收同样的跳数；
- 世界没有任何可读的高程投影，Studio 与 `worldctl info` 都无法回答「这块地多高、多陡」；
- R48 的土壤/侵蚀只能把 `LS` 固定为 0.3，因为它没有坡度可用。

本批把地形做成**气候码的确定函数**，不新增世界状态、不改 schema、不建 heightmap。它填的是
「每个区域有一个可复算的高程/坡度」这一层，不是「世界有真实经纬度或 DEM」。

## 2. 允许改

- 新建 `crates/world-sim/src/terrain.rs`：15 档 `TerrainProfile`、`elevation_m`、`slope_bp`、
  `region_elevation_m`、`region_slope_bp`、`extra_hops`；
- `crates/world-sim/src/lib.rs`：导出 `terrain`；
- `crates/world-sim/src/systems/logistics_system.rs`：`route_hops` 加地形额外跳数；
- `crates/world-sim/src/systems/trade_system.rs`：`hops_between` 加同一份地形额外跳数；
- `tools/dev/worldctl/src/commands.rs`：`info` 加 `terrain` 数组（每区域一行）；
- `crates/world-sim/CALIBRATION.md`：§3.8 地形派生；
- `tests/population/baseline.json`：行为变化后的六臂锚点重钉；
- 文档：`docs/06`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`docs/18`、`README.md`、
  `HANDOVER.md`、`AGENTS.md`。

## 3. 明确不改

- **不新增世界状态**：高程与坡度是 `Region::climate_code` + `Region::y` 的纯函数，不进快照，
  `SchemaVersion` 仍是 **38**；
- **不建 heightmap、不加经纬度、不做真实 DEM 栅格**：世界仍是 5×5 抽象格，`Region.x/y` 仍是
  纬度带与离海距离，不是世界坐标；
- **不升 D3**：没有真实世界位置、没有道路网络、没有逐格 DEM，也没有真实路程时间；
  15 个参照城市只是气候带的局部地形锚点，不是全球抽样；
- 不做板块构造、河流侵蚀地貌、城市选址或建筑坡度约束；
- 不改 Studio UI、不改契约生成物、不改命令/权限/日志格式；
- 不放宽任何既有 population band；六臂若因地形改变计数，只重钉锚点并逐项解释。

## 4. 设计

### 4.1 15 档地形剖面

对 `geo.rs` 的 15 个气候参照城市，各取城市中心 ±0.25° 的 5×5 网格（步长 0.125°），
用 OpenTopoData v1 的 `srtm90m` 采样；纬度 60° 以北的 3 个城市（雅库茨克、诺里尔斯克、
伊卢利萨特）SRTM 无覆盖，改用 `aster30m`。每个城市 25 个点，共 375 个点；所有点都有值。

每个城市从 25 个点取：

- `lowland_elevation_m` = p10；
- `inland_elevation_m` = p50；
- `highland_elevation_m` = p90；
- `relief_m` = p90 − p10；
- `lowland_slope_bp` / `inland_slope_bp` / `highland_slope_bp` = 按高程三分位分组后，
  每组内 3×3 邻域中心差分坡度的中位数（m/m × 10,000）。

表值写死在 `terrain.rs` 的 `TERRAIN_BY_CLIMATE`，来源与采样快照在
`jobs/r76-terrain/reference.json`；`reference_city` 与 `dataset` 也写进剖面，便于报表追溯。

### 4.2 区域高程

`Region.y` 的语义是 `0 海岸 / 1 内陆 / 2 高地`：

```text
elevation_m(region) = lowland  if y == 0
                      inland   if y == 1
                      highland if y >= 2
```

`y > 2` 不另造第四档，按高地处理（当前生成器只产 0..=2）。`slope_bp` 同规则。
未知气候码返回 `None`，调用方显式降级为 0，不猜中位数。

### 4.3 运输额外跳数

```text
extra_hops(a, b) = min(2, abs(elevation(a) - elevation(b)) / 250)
```

250 米一档，最多 2 跳；平坦或同一区域为 0。它是**地形阻力**，不是路程：没有道路、没有
通行速度、没有季节封路。`logistics_system::route_hops` 把它加在曼哈顿距离之后、
`clamp(1, 3)` 之前；`trade_system::hops_between` 把它加在曼哈顿距离之后、按
`trade_max_extra_hops` 封顶之前。两条路径共用 `terrain::extra_hops`，不各写一份。

## 5. 验收门禁

- **G1 数据**：`reference.json` 15 条剖面、375 个采样点、0 个空值；
  `lowland <= inland <= highland` 15/15；3 个高纬城市标注 `aster30m`，其余 `srtm90m`。
- **G2 纯函数**：15 个气候码都有剖面，未知码 `None`；`y=0/1/2/9` 的高程与坡度符合
  4.2；`extra_hops` 在 0..=2，平坦 0，跨 500 米 2。
- **G3 运输**：logistics 与 trade 都引用 `terrain::extra_hops`；route 跳数仍在
  `1..=3`（logistics）与 `1..=1+max_extra`（trade）内；至少一条默认世界跨区路线因地形
  多一跳（用单测夹具证明，不靠真实世界碰运气）。
- **G4 真实世界**：8 个 28 人 + 8 个 1000 人世界，各 8,760 tick，16/16 成功；
  记录 alive/births/deaths/locations/events 与 `state_hash`；无 panic、无 schema 变化。
- **G5 回放**：28 人与 1000 人各一个世界，从 tick 4,380 保存点 `replay --to 8,760`，
  `first_divergence=null`。
- **G6 回归**：全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 1`、
  `just test-population` 六臂、`just world-golden`、144 格审计、clippy、fmt 全部通过；
  六臂计数若移动，逐项记录原因，band 宽度不动。

## 6. D 级判定

本批完成后 `S6-E1` / `S7-E1` 仍是 **D2**。理由：

- 有 15 个真实参照城市的局部 DEM 统计，但没有世界的真实经纬度；
- 有区域高程/坡度与运输阻力，但没有 heightmap、道路网络或真实路程时间；
- 5×5 抽象格上的「高地」仍是气候生成器的变体，不是现实地形。

它能做的是把 gap 从「完全没有高程、纯曼哈顿」收窄到「有气候派生的高程/坡度、运输带地形
阻力，但无真实地理」。144 格整格分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**。
