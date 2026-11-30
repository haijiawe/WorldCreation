# r35-city-solar 验收：城市坐标与当地太阳时间

## 1. 结论

**通过（D2）**。`CityReference` 带经纬度与标准时偏移，`world_sim::astro::city_solar` 能把「世界当前 tick + 某个城市」投影成当地公历日期与日出/日落/昼长；`worldctl astro --world-dir <dir> --city <name|id>` 是真实入口。

- schema **31→32**（`CityReference` 末尾追加 `utc_offset_minutes`）；31 及更旧快照拒绝。
- 28 人 seed 1 世界 7 城 tick 0 全部投影成功，5 城有正常日出，伊卢利萨特与诺里尔斯克是极夜（日出日落 `null`）。
- 六臂计数逐位不变（trade_off 746 / 0 / 254，其余 988 / 0 / 12），只有六条 `state_hash` 换新；`world-golden` 234 vectors 不变。

**不声称 D3**：坐标是 15 个气候代表城市的公开中心点，不是观测/导航数据。

## 2. 实现

| 项 | 值 |
|---|---|
| schema | `SchemaVersion::CURRENT` 31→32；`SUPPORTED_SCHEMA_VERSIONS = &[32]` |
| 字段 | `CityReference.utc_offset_minutes: i16`（标准时固定偏移，不含夏令时） |
| 投影 | `world_sim::astro::city_solar(clock, tick, city) -> CitySolar { civil_date, utc_offset_minutes, daylight }` |
| 失败 | 城市无 `reference` → `CitySolarError::NoReference`；tick 不可投影 → `Calendar`；坐标越界 → `Astro` |
| CLI | `worldctl astro --world-dir <dir> --city <name\|id> [--minute <n>]`，与 `--lat/--lon/--date` 互斥 |
| 生成器 | 不变：`materialise` 仍用 `reference_city_for_climate(climate_code)`，只是字段多一个 |

## 3. 证据

### 3.1 单测（实测）

`cargo test -p world-sim --lib astro`：**8 passed / 0 failed**。新增两条：

| 用例 | 断言 |
|---|---|
| `city_solar_projects_the_reference_city` | 默认世界 tick 0 → `1978-01-01`、`utc_offset_minutes=480`、`PolarState::Normal`、正午 690..=750、日出 < 正午 < 日落 |
| `city_without_reference_is_refused` | `reference=None` → `CitySolarError::NoReference` |

`geo.rs` 的 15 城测试增加时区范围断言（`-720..=840`），宿州断言 `utc_offset_minutes == 480`。

`cargo test -p world-store`：**98 passed / 0 failed**（含 6 条旧 schema 拒绝、`schema 33` 未知版本拒绝）。

### 3.2 真实入口（实测，28 人 seed 1）

```text
> worldctl astro --world-dir .tmp\r35-world --city 1
{"city":"tropical_rainforest 1城","city_id":"06000000000000000000000000000001","civil_date":"1978-01-01",
 "civil_weekday":7,"day_length_minutes":738,"kind":"city_solar","latitude_deg":-3.1,
 "longitude_deg":-60.02,"polar":"normal","reference_city":"马瑙斯","reference_country":"BR",
 "solar_noon_minute":724,"sunrise_minute":355,"sunset_minute":1092,"tick":"0","tz_minutes":-240}
```

7 城 tick 0：

| 城市 | 参照 | 日出 | 日落 | 昼长 |
|---|---|---|---|---|
| tropical_rainforest 1城 | 马瑙斯 | 355 | 1092 | 738 |
| ice_cap 2城 | 伊卢利萨特 | — | — | —（极夜） |
| tropical_monsoon 3城 | 孟买 | 432 | 1092 | 660 |
| tropical_savanna 4城 | 达累斯萨拉姆 | 371 | 1122 | 750 |
| mediterranean 5城 | 巴塞罗那 | 498 | 1052 | 555 |
| continental_dry 6城 | 丹佛 | 441 | 1006 | 565 |
| tundra 7城 | 诺里尔斯克 | — | — | —（极夜） |

一年后同一城市：`tick=8760`、`civil_date=1979-01-01`（周一）、日出 355 / 日落 1092 / 昼长 738——南半球同一公历日的昼长稳定。

失败路径：

```text
> worldctl astro --world-dir .tmp\r35-world --city 99
worldctl: no city "99" in this world; known: tropical_rainforest 1城（1）、…、tundra 7城（7）
exit=2

> worldctl astro --city 1
worldctl: astro --city needs --world-dir: the city id only exists inside a world
exit=2
```

### 3.3 重钉（实测）

| 项 | R34 / 之前 | R35 |
|---|---|---|
| 28 人 seed 1 初始 | `e94e0d14…`（R29） | `d925f981…` |
| 28 人 seed 1 一年 8,760 tick | `e15625d4…`（R29） | `6788cdbd…`，1979-01-01，debug **158.74 秒** |
| 1000 人 seed 20261129 初始 | `666e6d89…`（R29） | `ff89d713…` |
| 1000 人 1,000 tick | `645f9d1f…`（R29） | `0abf9c22…`，1978-02-11，7 城，**81.75 秒** |
| 六臂 trade_off | `77f32634…` | `968d8fc4…`，746 / 0 / 254 不变 |
| 六臂 trade_on | `6a2a89f9…` | `e0b9ee69…`，988 / 0 / 12 不变 |
| 六臂 movement_on | `7e547771…` | `f465d32f…` |
| 六臂 world_live | `9a969551…` | `c3a76527…` |
| 六臂 forage_only | `5b4ad68d…` | `fa0ebe85…` |
| 六臂 nature_live | `451df5d2…` | `43babede…` |
| world-golden | 234 vectors | **234 vectors 不变**（生成器未动） |
| kernel-vectors | 50 vectors | 50 vectors；4 条 envelope 的 `schema_version` 31→32 |

`tests/population/baseline.json` 由 `jobs/r35-city-solar/repin-baseline.mjs` 重钉，`extended_by` 追加 R35 行；`just test-population` 复跑 exit 0。

### 3.4 一年耗时说明

R19 记录的一年 23.22 秒与本批的 158.74 秒不可直接比：本批是 debug 构建、本机当前负载下的一次 `tick --ticks 8760`，且 R34 之后又跑过多次全量测试。verification 只登记本批实测值，不重写 R19 的性能声明。

## 4. 偏差与未验证

| 类型 | 内容 |
|---|---|
| 已知边界 | 时区是**标准时固定偏移**，不含夏令时；巴塞罗那/伦敦/芝加哥/丹佛/伊卢利萨特的夏季当地时刻会偏 1 小时 |
| 已知边界 | 城市坐标是 15 个气候代表城市的公开中心点（±0.01°），不是世界网格坐标；运输仍是 5×5 网格上的曼哈顿距离 |
| 未验证 | 城市无 `reference` 的路径只有单测，没有真实世界（生成器总是填 `Some`） |
| 未验证 | 南半球高纬、极圈边缘日的行为沿用 R34 的已知偏差 |
| 未做 | 地形遮挡、海拔修正、城市间距离/路程改算 |
| 破坏性 | schema 32 后，31 及更旧的快照与 `worldctl` 世界都不可读；本地 `.tmp` 旧世界已重建 |

## 5. 剩余风险

- `City.reference` 从“展示标签”变成“投影坐标”，语义变宽；若后续要给城市独立坐标，应新增字段而不是继续复用 `reference`。
- 7 城里有 2 城在 1978-01-01 是极夜，UI 若直接显示“无日出”需要能解释极昼/极夜（R37 的范围）。
- schema 升版使所有旧世界失效；若需要迁移，得另立批次写 31→32 迁移器。

## 6. 门禁（实测，2026-11-29）

| 检查 | 命令 | 结果 |
|---|---|---|
| 单测 | `cargo test -p world-sim --lib astro` | 8 passed / 0 failed |
| 存档 | `cargo test -p world-store` | 98 passed / 0 failed |
| 全量 | `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | exit 0，**203 段 / 3,970 passed / 0 failed / 9 ignored / 1 filtered**（R34 为 203 / 3,968；本批 +2 条单测） |
| 六臂 | `just test-population` | exit 0，计数不变、六条 hash 重钉 |
| world golden | `just world-golden` | OK，234 vectors / 33 worlds |
| 内核向量 | `just kernel-vectors` | OK，50 vectors（4 条 schema 32） |
| 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | exit 0，io-free 9 模块 / 349 文件 / 0 命中，UI 254 文件 / 0 命中 |
| 生成契约 | `just check-generated` | `check-generated: OK` |
| 网格 | `node .tmp/verify-grid-audit.mjs` | PASS 15 / FAIL 0 |
| 格式 | `cargo fmt --check` | exit 0 |
| lint | `cargo clippy -p world-sim -p world-store -p app-api -p worldctl --all-targets -- -D warnings` | exit 0 |

原始输出：`.tmp/r35-test-all-final2.txt`（fmt 后复跑）、`.tmp/r35-population-final.txt`。
