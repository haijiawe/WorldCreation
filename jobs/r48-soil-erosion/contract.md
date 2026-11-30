# R48 土壤类型与侵蚀率：S6-E4、S7-E4 升 D2

| 项 | 值 |
| --- | --- |
| 批次 | R48 |
| 设计格 | `S6-E4`（区域层 地质/地貌）、`S7-E4`（文明层 地质/地貌） |
| 目标 D 级 | D1 → D2 |
| 依赖 | R3（10 km² 流域网格）、R5b（作物接水与单产）、R11c3（逐月雨量）、R29（气候码 15 档） |

## 1. 问题

`S6-E4` / `S7-E4` 的 `gap` 是「无板块、侵蚀、土壤类型、数字高程」。四件里两件明确不做
（板块构造、数字高程，属 `docs/13` §9 的红线：不做真实的板块与地形高程），剩两件才是这一层
该有的模拟量：

- **土壤类型**：同一场雨落在砂土与粉砂壤土上，产流与地力完全不同。现在 `hydro.runoff_ppm`
  是一个全世界统一的 735,000，`farming` 也不认识「这块地的土好不好」。
- **侵蚀率**：耕地年年掉表土，掉多少取决于雨多猛、土多松、地面盖了多少。现在没有这个量，
  也没有任何一条行为读它。

本批把这两件事做成**纯函数**：土壤是气候的确定函数（不新增状态、不改 schema），侵蚀是土壤、
降水与覆盖的确定函数，两者一起进 `farming` 的单产。

## 2. 允许改

- 新建 `crates/world-hydro/src/soil.rs`；
- `crates/world-hydro/src/lib.rs`：导出 `soil`；
- `crates/world-hydro/src/bin/hydroctl.rs`：加 `soil` 子命令（纯函数可复算入口）；
- `crates/world-sim/src/material.rs`：`harvest_grams` 加第 6 个参数 `soil_bp`；
- `crates/world-sim/src/systems/farming_system.rs`：按地块所在区域的气候取土壤，传给收成；
- `crates/world-sim/CALIBRATION.md`：§3.6 土壤与侵蚀；
- `tools/dev/worldctl/src/commands.rs`：`info` 加 `soil` 数组；
- `crates/app-api/src/materialise.rs`、`tests/population/baseline.json`：真实世界与六臂哈希重钉；
- 文档：`docs/06`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`AGENTS.md`、`README.md`、`HANDOVER.md`。

## 3. 明确不改

- **不新增世界状态**：土壤属性是 `Region::climate_code` 的确定函数，不进快照，`SchemaVersion`
  仍是 35；
- 不做板块构造、数字高程、坡度（LS 用常量 0.3，写进 CALIBRATION 并标明未做）；
- 不做侵蚀的**存量**：没有「表土厚度」状态，所以侵蚀只折当年地力，不会让一块地越种越薄；
- 不改 `hydro.runoff_ppm` 的全局语义（逐格产流系数不在本批）；
- 不改 Studio UI。

## 4. 设计

### 4.1 土壤质地

```rust
pub enum SoilTexture { Sand = 0, LoamySand = 1, SiltLoam = 2, ClayLoam = 3, Clay = 4 }

pub struct SoilProfile {
    pub texture: SoilTexture,
    pub annual_precip_mm: i64,      // 该气候的年均降水参照
    pub erodibility_k_x1e4: i64,    // USLE K × 1e4
    pub fertility_bp: i32,          // 未侵蚀地力，10,000 = 1.0
}

pub fn profile_for_climate(climate_code: u8) -> Option<SoilProfile>;
```

15 档气候码（`CLIMATE_CODE_MAX = 14`，从热带雨林到冰盖加高原）各对应一套：

| code | 气候 | 年降水 mm | 质地 | K ×1e4 | 肥力 bp |
|---|---|---|---|---|---|
| 0 | tropical_rainforest | 2400 | Clay | 1800 | 7500 |
| 1 | tropical_monsoon | 1800 | ClayLoam | 2800 | 9000 |
| 2 | tropical_savanna | 1000 | LoamySand | 1200 | 6000 |
| 3 | desert_hot | 150 | Sand | 300 | 3500 |
| 4 | desert_cold | 120 | LoamySand | 1200 | 3500 |
| 5 | steppe | 350 | SiltLoam | 4500 | 8000 |
| 6 | mediterranean | 650 | ClayLoam | 2800 | 9000 |
| 7 | humid_subtropical | 1400 | Clay | 1800 | 8500 |
| 8 | oceanic | 900 | SiltLoam | 4500 | 10000 |
| 9 | continental_humid | 750 | SiltLoam | 4500 | 9500 |
| 10 | continental_dry | 300 | LoamySand | 1200 | 5000 |
| 11 | subarctic | 400 | LoamySand | 1200 | 5500 |
| 12 | tundra | 250 | Sand | 300 | 3000 |
| 13 | ice_cap | 100 | Sand | 300 | 0 |
| 14 | highland | 600 | LoamySand | 1200 | 5500 |

表外 code 返回 `None`（与 `economy::climate_factor_bp` 的 `UNKNOWN_CLIMATE_YIELD_BP` 同口径，
但这里选择让调用方显式处理，而不是悄悄给一个中位数）。

### 4.2 降雨侵蚀力

`R = 0.0489 · P^1.61`（Renard & Freimund 简化式，P 为年降水 mm）。**不用 `pow`**
（`docs/13` §9 禁 libm 超越函数）：改成 8 个节点的分段线性插值，表值由该式在节点上算出后取整：

| P mm | 100 | 300 | 500 | 750 | 1000 | 1500 | 2000 | 2500 |
|---|---|---|---|---|---|---|---|---|
| R | 81 | 475 | 1077 | 2078 | 3306 | 6310 | 10073 | 14100 |

表外按端点延长（< 100 用 100 的斜率，> 2500 用 2500 的斜率），保证任何正整数都有定义。

### 4.3 侵蚀率

USLE 的简化形式，**全部定点整数**：

```
A[t/(ha·yr)×100] = R × K × LS × C × P
K  = erodibility_k_x1e4 / 1e4
LS = 3000 / 1e4   （0.3，缓坡基准；坡度未做）
C  = (10000 - cover_bp) / 1e4
P  = 1
```

`cover_bp` 是「地面保护度」：耕地 8000（C=0.2）、林地 9950（C=0.005）。

```rust
pub const ARABLE_COVER_BP: i32 = 8000;
pub const WOODLAND_COVER_BP: i32 = 9950;
pub fn rain_erosivity(annual_precip_mm: i64) -> i64;
pub fn annual_loss_t_per_ha_x100(profile: SoilProfile, cover_bp: i32) -> i64;
```

### 4.4 地力折减

```
penalty_bp = min(4000, loss_x100 / 5)          // 每 1 t/(ha·yr) 折 0.2%，封顶 40%
soil_bp    = fertility_bp × (10000 − penalty_bp) / 10000
```

量级检查（耕地、C=0.2、LS=0.3）：

| 气候 | R | K | A t/(ha·yr) | penalty | soil_bp |
|---|---|---|---|---|---|
| oceanic 900mm SiltLoam | ~2900 | 0.45 | 78 | 1560 | 8440 |
| desert_hot 150mm Sand | ~200 | 0.03 | 0.36 | 7 | 3498 |
| tropical_rainforest 2400mm Clay | ~13000 | 0.18 | 140 | 2800 | 5400 |
| mediterranean 650mm ClayLoam | ~1600 | 0.28 | 27 | 540 | 8514 |

### 4.5 接进单产

`material::harvest_grams` 尾部乘 `soil_bp / 10000`：

```rust
pub fn harvest_grams(
    crop_grams: i64, area_bp: BasisPoints, season_bp: i32,
    water_bp: i32, supply_bp: i32, soil_bp: i32,
) -> Grams
```

`farming_system` 按 `field.location` 找到区域，取 `climate_code`，用
`world_hydro::soil::farming_soil_bp(climate_code)`；表外气候返回 `UNKNOWN_SOIL_BP = 7000`
（比 `fertility_bp` 的中位数保守，理由写在 CALIBRATION）。

`agriculture_system` 的 `economy::harvest_grams`（4 参数）**不接**：它算的是「这块地一年能产多少」
的容量口径，与田块的实际收成不是同一条路径；把它一起折会让容量与产量双重打折。这条写进
CALIBRATION，不进代码。

### 4.6 真实入口

- `hydroctl soil --climate 8`：打印该气候的质地、年降水、K、肥力、耕地侵蚀率与折减后地力；
- `worldctl info`：`soil` 数组，每 region 一条 `{region, climate_code, texture, fertility_bp,
  erosion_t_per_ha_x100, farming_soil_bp}`。

## 5. 验收

1. `cargo test -p world-hydro -p world-sim -p app-api --all-targets` 全绿；
2. 单测覆盖：15 档质地表全覆盖、表外返回 `None`、降雨侵蚀力单调且端点外延、侵蚀率随覆盖度下降、
   地力折减封顶 40%、`harvest_grams` 的 `soil_bp=10000` 与旧行为逐位相同；
3. `hydroctl soil` 对 15 档都能跑，输出与表一致；
4. 六臂 `just test-population` exit 0：粮食锚点与哈希重钉，`alive/births/deaths` 若变必须逐条说明；
5. 真实 28 人 seed 1 一年与 1000 人 seed 20261129 1,000 tick：`state_hash` 重钉，`info.soil` 七条；
6. 两档 `replay` `first_divergence=null`；
7. 全量 `cargo test --workspace` exit 0；`check-generated`/`check-repo-map`/`check-boundaries` exit 0。

## 6. 回滚

纯函数 + 一处乘法，`git revert` 后世界回到 R47 行为；没有 schema 变化，所以旧快照仍可读。
唯一不可逆的是「同一 seed 的哈希变了」，重钉回 R47 的值即可。

## 7. 风险

- **粮食会掉**：`soil_bp` 在 3,500–10,000 之间，耕地普遍 5,000–8,500，等于全场减产 15%–65%；
  六臂的 `grain_*` 与 `alive/deaths` 可能移动，甚至破坏「贸易救冷区」的相对断言。应对：先跑
  六臂看实测，若相对断言破了，优先**调小折减幅度**（penalty 除以更大常数），而不是放宽 band；
- **表值是参照不是实测**：年降水与质地是生物群区的量级参照（Whittaker/FAO），不是这个世界的实测；
- **LS 是常量**：没有坡度，山区与平原的侵蚀一样，这条必须写在 gap 里。
