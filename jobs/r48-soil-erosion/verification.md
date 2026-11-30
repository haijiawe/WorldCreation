# R48 验收：S6-E4、S7-E4 土壤类型与侵蚀率升 D2

## 1. 结论

`passed`（R48 范围）。`S6-E4` / `S7-E4` 从 D1 升 D2，144 格变为
**D1 71 / D2 28 / D3 1 / N/A 44**。

做成了什么：土壤质地、可蚀性 `K`、肥力、年降水参照按 15 个气候码组成一张**纯函数表**
（`crates/world-hydro/src/soil.rs`，不新增世界状态，`SchemaVersion` 仍是 35）；降雨侵蚀力
用 8 节点分段线性插值逼近 `0.0489·P^1.61`（禁 `pow`）；侵蚀率是 USLE 简化式
`A = R·K·LS·C·P`；折减后的地力经 `material::harvest_grams` 的第 6 个参数进田块收成。
真实 28 人一年、1000 人 1,000 tick 两档都跑完并 replay 无分叉，六臂重钉且 band 一条未改。

没做成什么：没有数字高程与坡度（`LS` 是常量 0.3），没有表土存量（侵蚀只折当年地力），
土壤表是生物群区参照不是实测，`agriculture_system` 的容量口径不折地力。四条都写进
`docs/15` 的 `gap`、`crates/world-hydro/CALIBRATION.md` §8、`crates/world-sim/CALIBRATION.md` §3.6。

## 2. 代码

| 文件 | 改动 |
|---|---|
| `crates/world-hydro/src/soil.rs` | **新建**（约 380 行含测试）：`SoilTexture` 五类（`code`/`name`/`ALL`）、`SoilProfile{texture, annual_precip_mm, erodibility_k_x1e4, fertility_bp}`、`SOIL_BY_CLIMATE: [SoilProfile; 15]`、`profile_for_climate`、`rain_erosivity`、`annual_loss_t_per_ha_x100`、`fertility_after_erosion_bp`、`farming_soil_bp`、常量 `ARABLE_COVER_BP=8000` / `WOODLAND_COVER_BP=9950` / `SLOPE_LENGTH_BP=3000` / `UNKNOWN_SOIL_BP=7000` / `EROSIVITY_NODES`、7 条单测 |
| `crates/world-hydro/src/lib.rs` | `pub mod soil;` + `pub use soil::{SoilProfile, SoilTexture};` |
| `crates/world-hydro/src/bin/hydroctl.rs` | `use world_hydro::soil;`，在 `Ok(())` 前打印 15 档表（**不读参数、不读文件**，同一份代码永远同一张表） |
| `crates/world-sim/src/material.rs` | `harvest_grams` 追加第 6 参数 `soil_bp: i32`，末尾乘 `soil.clamp(0, 10_000) / 10_000`；4 条收成测试显式传 `10_000` |
| `crates/world-sim/src/systems/farming_system.rs` | `run` 里按 `field.location` 找区域、取 `climate_code`、`farming_soil_bp` 后传给收成；两条测试改成从状态同源计算而不是写死 `10_000` |
| `crates/world-sim/src/lib.rs` | `pub use world_hydro::soil;`（让 `worldctl` 不必新增依赖边） |
| `tools/dev/worldctl/src/commands.rs` | `soil_wire(state)` 按 region 名排序，`info` 里 `"soil": soil_wire(state)` |

**为什么是纯函数**：契约 §3 明确「不新增世界状态」。土壤属性由 `Region::climate_code` 唯一
决定，进快照等于把一张常量表抄进每个世界、再为它写一次 schema 迁移与旧快照拒绝——代价全是
格式的，收益是零。副作用是 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 的初始值不必改（实测仍是
`4814b230…`，见 §5.1）。

## 3. 单测（已实测）

`cargo test -p world-hydro --lib`：**16 passed**（原有 9 + 新增 7）。
`cargo test -p world-sim --lib`：**959 passed**。

7 条 `soil` 测试与它们各自守的东西：

| 测试 | 守什么 |
|---|---|
| `every_climate_code_up_to_the_max_has_a_profile` | 0..=14 每一档都有 profile，且 `annual_precip_mm > 0`、`erodibility_k_x1e4 > 0`；`code = 15` 返回 `None` |
| `the_table_covers_all_five_textures` | 五个 `SoilTexture` 至少各出现一次（防「表里只剩两种质地」） |
| `rain_erosivity_rises_with_precipitation` | 100→2500 mm 单调递增；表下沿（1、50、99 mm）非负且严格小于 100 mm 的值（过原点直线，R43 之前的写法在 50 mm 会算出负数） |
| `rain_erosivity_hits_the_table_nodes` | 8 个节点上的返回值逐位等于表值（81 / 475 / 1077 / 2078 / 3306 / 6310 / 10073 / 14100） |
| `a_denser_cover_erodes_less` | 同一 profile 下 `cover=0` > `ARABLE_COVER_BP` > `WOODLAND_COVER_BP` |
| `the_erosion_penalty_is_capped_at_forty_percent` | 构造一个极端侵蚀的 profile，`fertility_after_erosion_bp` 至少保留 60% 肥力 |
| `dry_land_keeps_more_of_its_fertility_than_the_rainforest` | 沙漠的耕地地力折减比例小于热带雨林（方向断言，防「插值把方向插反」） |

`material` 与 `farming_system` 侧的旧断言没有放宽：4 条收成测试传 `10_000` 保留原期望值，
两条 `farming` 测试改成从 `climate_code(...).map(farming_soil_bp)` 同源计算——它们守的是
「进账本 / 清田 / 记事件」，不是某个具体克数。

## 4. 六臂重钉（已实测）

`just test-population` **193.8 秒 exit 0**（`test-population-after.txt`）。
首次跑是**红的**（`test-population-before-repin.txt`），红在两处：六条 `state_hash` 与
粮仓锚点。按 R5b 先例，这是**重钉基线值**，不是放宽 band。

| 臂 | alive / births / deaths | `state_hash`（R48） |
|---|---|---|
| trade_off | 746 / 0 / 254 | `4a0943b3…` |
| trade_on | 988 / 0 / 12 | `6ad39e30…` |
| movement_on | 988 / 0 / 12 | `92a872d0…` |
| world_live | 988 / 0 / 12 | `56b65f00…` |
| forage_only | 988 / 0 / 12 | `7f0be397…` |
| nature_live | 988 / 0 / 12 | `7eecec86…` |

**六个臂的 alive / births / deaths、`deaths_by_location` 与 transport 四项与 R47 逐位相同**，
变的是 `grain_by_location` 与 `state_hash`。这不是巧合：地力只乘在田块收成上，而六臂的
1,000 tick（约 42 个世界日）里没有人因为少收几百克而饿死——这个尺度上粮食变化还没走到人口。

粮仓的位移方向与因果一致（地力 5,000–8,500 bp → 收成减 15%–50%）：

| 臂 / 地点 | R47 | R48 | 差 |
|---|---:|---:|---:|
| trade_off / tropical_savanna site 1 | 4,286 | 2,996 | −1,290 |
| trade_off / tropical_savanna site 2 | 4,043 | 2,853 | −1,190 |
| trade_on / tropical_savanna site 2 | 4,380 | 3,123 | −1,257 |
| movement_on / tropical_savanna site 1 | 1,655 | 1,030 | −625 |
| world_live / tropical_savanna site 2 | 4,461 | 3,156 | −1,305 |
| nature_live / tropical_savanna site 2 | 8,171 | 6,526 | −1,645 |

savanna 掉得最多是可解释的：它是 1,000 mm 的壤质砂土，`K = 0.12` 看着不高，但耕地覆盖度只有
8000 bp（`C = 0.2`），R 约 3,300，`A ≈ 23.8 t/(ha·yr)`，折减 2,380 bp → 地力 5,714 bp。
mediterranean（地力 8,493）与 rainforest（5,346）的跌幅各在 −100 到 −525 之间，与各自地力一致。

六臂耗时：重钉脚本 `repin-baseline.mjs` 跑六次 `census` 共 16 秒；`just test-population`
含全部断言与地基数据核对共 193.8 秒。

## 5. 真实世界（已实测）

### 5.1 28 人 seed 1

| 项 | 值 |
|---|---|
| 初始 `state_hash` | `4814b23050efc963424760f6e11bc300c4004618dc5722b85762bcab22e925e4`（**与 R47 相同**，`materialise.rs` 常量未改） |
| 一年（8,760 tick）`state_hash` | `9f40523c6e954f6ce372085710420882878f70b8635a481237da9681b33df409` |
| alive / being | 28 / 28 |
| events / treasury | 4,069 / 1,758 |
| 归档 | 8,674 条 / 789,080 字节 |
| 地点 / 城 | 14 / 7 |
| 耗时 | 约 23 秒（release） |
| replay | `first_divergence=null`，`saves_verified[0].state_hash = 9f40523c…` tick 8,760（`replay-year1.txt`，47 秒） |

`info.soil` 七条与 15 档表一致（`info-year1.json`）：continental_dry 4,966、ice_cap 0、
mediterranean 8,493、tropical_monsoon 6,409、tropical_rainforest 5,346、tropical_savanna 5,714、
tundra 2,996。注意 **tropical_rainforest 的地力（5,346）低于 savanna（5,714）**：前者 2,400 mm
的年降水把 `R` 抬到 13,000 以上，`A ≈ 143.6 t/(ha·yr)` 把 7,500 bp 的肥力折掉 2,800 bp；
savanna 只有 1,000 mm，`A ≈ 23.8`，6,000 bp 只折 476 bp。这条与
`dry_land_keeps_more_of_its_fertility_than_the_rainforest` 是同一条事实。

### 5.2 1000 人 seed 20261129

| 项 | 值 |
|---|---|
| 初始 `state_hash` | `19391dc0…`（与 R47 相同） |
| 1,000 tick `state_hash` | `57d2df8d4b8e1f8d7a433f9087cf108da474ec28d5150138d9bb18fc3020a3ad` |
| alive / being | 986 / 1,001 |
| events / treasury | 3,867 / 2,655 |
| health | 41 活跃病例（33 暴露 / 8 感染 / 98 免疫 / 1 在治，savanna site 2） |
| 耗时 | 约 6 秒 |
| replay | `first_divergence=null`，`saves_verified[0].state_hash = 57d2df8d…` tick 1,000（`replay-1000.txt`，12 秒） |

两档的计数与 R47 逐位相同（R47 是 28 alive / events 4,069 / treasury 1758 与 986 alive /
1,001 being / 41 活跃病例），只有 `state_hash` 换新。**这不能读成「土壤没生效」**：两档世界
的粮食都进了市场与居民肚子，账面上不留存量差；粮食那条路径由六臂与单测证明（§3、§4）。

## 6. 真实入口（已实测）

`hydroctl`（无参数，`target\debug\hydroctl.exe`）在末尾打印：

```text
土壤与侵蚀（R48；S6-E4 / S7-E4），耕地覆盖度 8000 bp：
  code 质地         年降水mm  K×1e4  肥力bp  侵蚀 0.01t/(ha·yr)  耕地地力bp
     0 clay             2400   1800    7500              14357        5346
     1 clay_loam        1800   2800    9000              14392        6409
     2 loamy_sand       1000   1200    6000               2380        5714
     3 sand              150    300    3500                 32        3497
     4 loamy_sand        120   1200    3500                 86        3494
     5 silt_loam         350   4500    8000               1687        7730
     6 clay_loam         650   2800    9000               2817        8493
     7 clay             1400   1800    8500               6165        7451
     8 silt_loam         900   4500   10000               7597        8481
     9 silt_loam         750   4500    9500               5610        8434
    10 loamy_sand        300   1200    5000                342        4966
    11 loamy_sand        400   1200    5500                558        5438
    12 sand              250    300    3000                 67        2996
    13 sand              100    300       0                 14           0
    14 loamy_sand        600   1200    5500               1063        5383
```

**表下沿有一个坑，已修**：第一版 `rain_erosivity` 在 100 mm 以下沿用第一段斜率
（`(475−81)/200 ≈ 1.97`/mm），50 mm 算出 `81 − 50×1.97 ≈ −17`，负数。改成「过原点的直线」
（`R = 81 × P / 100`）后非负且严格小于 100 mm 的值。这条由
`rain_erosivity_rises_with_precipitation` 的 1 / 50 / 99 mm 三个探针守住。

`worldctl info` 的 `soil` 是每区域一条对象，字段 `region` / `climate_code` / `texture` /
`annual_precip_mm` / `erodibility_k_x1e4` / `fertility_bp` / `erosion_t_per_ha_x100` /
`farming_soil_bp`（见 `info-year1.json`）。

## 7. 偏差（必须读）

### 7.1 `LS` 是常量，山区与平原一样

`SLOPE_LENGTH_BP = 3000`（0.3）对每一块地都成立，因为这个世界没有数字高程（`docs/13` §9 明确
不做真实地形）。后果：highland 气候（code 14）的侵蚀率 10.63 t/(ha·yr) 只来自「600 mm 降水 +
壤质砂土」，不来自「高原陡坡」。真实山地的侵蚀会比这里高一个量级。这条写进 `gap`，
不写成「坡度已建模」。

### 7.2 侵蚀没有存量

没有「表土厚度」状态，所以 `fertility_after_erosion_bp` 只折**当年**地力：同一块地种一百年
还是同一个 5,714 bp，不会越种越薄。这是一个刻意的边界——加存量就要加状态、加 schema、
加「土层耗尽」的失败路径，那是另一个批次；本批的目标是让「这块地的土好不好」第一次进入
收成计算，而不是把土壤学做全。

### 7.3 表值是生物群区参照，不是实测

15 档的年降水、质地、`K`、肥力全部是 Whittaker/FAO 量级的**参照**，不是这个世界的实测；
连「第一世界以现实世界为参照」这条主线也只能到「量级正确、方向正确」。所以这两格是 D2
不是 D3：D3 需要真实土壤剖面数据 + 逐格校准 + 回放，三样都没有。

### 7.4 `agriculture_system` 的容量口径不折地力

`economy::harvest_grams`（4 参数，算「这块地一年能产多少」）没有接 `soil_bp`。理由：
容量与产量如果都乘同一个系数，等于把地力打两次折，而容量还决定座位（能住多少人）。
这是一条**不一致**：同一块地的实际收成折了地力、它的容量口径没折。写在 CALIBRATION 里，
留给「地力进容量」那一批统一处理。

### 7.5 第一次跑六臂是红的，且红得有理由

失败不是 flake（`test-population-before-repin.txt` 同一次运行里两处都红）：

```text
assertion `left == right` failed: trade_off: the recorded hash is 3daa1004… but this harness measured 4a0943b3…
trade_off: grain_by_location[tropical_savanna site 1]: measured 2996, baseline 4286, delta -1290, allowed ±214
```

这是「单产本身被改」的必然结果。按 R5b 的先例，重钉基线值（band 宽度不动），
而不是把 `grain_absolute` 从 40 放宽到 1,300——那会让这条带子失去分辨能力。

## 8. 未验证

- **没有真实土壤数据**：`docs/18` 的 D3 口径要求「真实数据（或明确参照）+ 校准记录 + 回放」，
  本批只满足后两条。要升 D3 得拿到 15 个气候代表城市的真实土壤剖面/质地数据（`geo.rs` 已经
  有 15 个城市，缺的是它们的土）。
- **没有逐格地力**：现在一个 Region 一个地力，Region 内部所有田块同值。真实农业里同一流域内
  的坡脚与坡顶能差一倍。
- **没有长期后果**：从没跑过「同一块地连种十年」的 A/B（因为侵蚀没有存量，跑了也看不出差）。
- **没有坡度敏感性**：`LS` 常量的后果没有量化——不知道把 `LS` 从 0.3 改成 3.0 会让多少个世界
  掉多少粮。
- **Studio**：本批不改 UI，`soil` 只在 CLI 的 `info` 里；Studio 没有土壤面板（也不打算有）。

## 9. 剩余风险

- **地力是乘性折减，会放大其它参数的误差**：地力 5,000 bp 意味着「R5b 判定的收成」再腰斩一次。
  如果将来有人调 R5b 的 `harvest_grams` 锚点，`grain_by_location` 的响应会比以前更剧烈
  （基线本身变小，同样的绝对误差占比更大）。
- **热带雨林比草原贫瘠**这条结论在世界观上可能反直觉：它是 USLE 在「高降水 × 低覆盖」下的
  正确结果（热带雨林土壤本来就贫瘠，养分在植被里不在土里），但如果有人拿它当「热带农业
  不行」的证据就会读错——这个世界里 rainforest 的地力仍是 5,346 bp，比沙漠的 3,497 高。
- **`UNKNOWN_SOIL_BP = 7000` 是保守值**：表外气候（理论上不会出现，因为 `CLIMATE_CODE_MAX=14`）
  给 7,000 而不是中位数，等于「默认这块地还行」。如果将来加第 16 个气候码而忘了加 profile，
  世界会静默地按 7,000 算而不是报错。
- **六臂 1,000 tick 里粮食变化没有传导到人口**：这意味着六臂**没有**证明「地力影响生死」。
  那条因果只在真实 28 人一年（无死亡）与单测里，强度未知。

## 10. 复现

```powershell
# 门禁前置（AGENTS.md §4.1）
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null

# 单测
cargo test -p world-hydro --lib          # 16 passed
cargo test -p world-sim --lib            # 959 passed

# 15 档表
cargo run -p world-hydro --bin hydroctl   # 末尾「土壤与侵蚀（R48…）」15 行

# 六臂（重钉脚本会重写 baseline.json 的六个读数）
just test-population                      # 193.8 秒 exit 0
node jobs/r48-soil-erosion/repin-baseline.mjs

# 真实 28 人一年
target\release\worldctl.exe new --world-dir .tmp\r48-world28 --seed 1 --archetype realistic_earth --beings 28
target\release\worldctl.exe tick --world-dir .tmp\r48-world28 --ticks 8760
target\release\worldctl.exe info --world-dir .tmp\r48-world28          # 9f40523c…
target\release\worldctl.exe replay --world-dir .tmp\r48-world28 --to 8760   # first_divergence=null

# 真实 1000 人 1,000 tick
target\release\worldctl.exe new --world-dir .tmp\r48-world1000 --seed 20261129 --archetype realistic_earth --beings 1000
target\release\worldctl.exe tick --world-dir .tmp\r48-world1000 --ticks 1000
target\release\worldctl.exe info --world-dir .tmp\r48-world1000        # 57d2df8d…

# 全量
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo run -p worldctl --bin check-generated
```

`tick --ticks N` 每 1,000 tick 打一行进度 JSON，取值前先按 `^\{` 过滤并取最后一行
（`jobs/r48-soil-erosion/*.json` 都是这么截的）。全量门禁结果在
`jobs/r48-soil-erosion/test-all-final.txt`：**207 段 / 4,037 passed / 0 failed / 9 ignored / 1 filtered**。
