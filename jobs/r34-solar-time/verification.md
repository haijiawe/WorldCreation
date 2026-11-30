# r34-solar-time 验收：太阳时间投影 v1

## 1. 结论

**通过（D2）**。给定公历日期、经纬度与 UTC 偏移，`world_sim::astro::daylight` 返回日出、日落、太阳正午、昼长与极昼/极夜状态；`worldctl astro` 是真实入口。

- 240 条 astral 参照锚点（15 城市 × 16 日期）全部通过。
- 宿州 2026-11-29（本次交付日）真实入口：日出 417、日落 1024、太阳正午 720、昼长 607 分钟；astral 为 414.7 / 1025.6 / 720 / 610.9，误差 2.3 / 1.6 / 0 / 3.9 分钟。
- 极昼/极夜显式返回 `PolarDay` / `PolarNight`，日出日落为 `null`，不编造时间。
- 不写状态：schema、`WorldClock`、快照、RNG、tick 均未改动。

**不声称 D3**：参照是公开算法库 `astral`，不是观测站实测数据；也没有世界内经纬度接入。

## 2. 实现

| 项 | 值 |
|---|---|
| 模块 | `crates/world-sim/src/astro.rs`（新建，约 400 行含注释与单测） |
| 算法 | NOAA Solar Calculator 简化式：太阳赤纬 + 均时差 + 时角 |
| 日出阈值 | `SUNRISE_ZENITH_DEG = 90.833`（含 34′ 折射 + 16′ 日面半径） |
| 纪元 | `JD_1978_01_01 = 2_443_509.5`，与 R33 的 `CivilDate` 纪元一致 |
| 三角函数 | 走 `world_math`（内部 `libm`），不调用平台 `libm` |
| 公共 API | `GeoPoint`、`Daylight`、`PolarState`、`AstroError`、`daylight()`、`sun_altitude_deg()` |
| CLI | `worldctl astro --lat <deg> --lon <deg> --date <YYYY-MM-DD> [--tz-minutes <n>] [--minute <n>]` |
| 失败路径 | 纬度 `(-90, 90)`、经度 `[-180, 180]`、公历日期非法 → `AstroError`，CLI exit 2 |

`daylight` 对 `cos(时角)` 做三段判定：`>= 1` 极夜、`<= -1` 极昼、其余正常求解；`sun_altitude_deg` 复用同一组太阳赤纬与均时差，按当地分钟求高度角。

## 3. 证据

### 3.1 模块单测（实测）

`cargo test -p world-sim astro`：6 条全过。

| 用例 | 断言 |
|---|---|
| 宿州 2026-11-01（33.63N / 116.98E / +480） | 日出 391、日落 1040、正午 716、昼长 649，与 astral 差 ≤3 分钟 |
| 马瑙斯 2026-03-20（3.1S / 60.02W / -240） | 日出 364、日落 1091、昼长 727 |
| 伊卢利萨特 2026-06-21 | `PolarDay`，日出/日落 `None` |
| 伊卢利萨特 2026-12-21 | `PolarNight`，日出/日落 `None` |
| 纬度 91、经度 181、2026-02-30 | 分别返回三个 `AstroError` 变体 |
| 重复调用 / 正午高度最高 | 逐位相同；正午高度 ≥ 前后各 60 分钟 |

### 3.2 参照锚点（实测）

`python jobs\r34-solar-time\compare_with_astral.py` 生成 `crates/world-sim/tests/data/solar_anchors.json`：**240 条**（15 城市 × 16 日期：每月 1 日 + 春分/夏至/秋分/冬至），229 条 normal、11 条 polar、3 条 edge。

`cargo test -p world-sim --test solar_anchors -- --nocapture`：

```text
worst: mid time 3 min / length 6 min; high time 8 min / length 11 min; polar anchors 11
test result: ok. 1 passed
```

分层容差：`|lat| < 55` 时间 3 分钟、昼长 6 分钟；`>= 55` 时间 10 分钟、昼长 12 分钟。极昼/极夜只断言 `PolarState`，不比时间。

脚本不用 `astral.sun.sunrise()`：拉萨春分等日期它会抛 “Unable to find a sunrise time” 被误判极昼；改为对 `astral.sun.elevation()` 每 5 分钟采样 + 二分，阈值同为 -0.833°。

### 3.3 真实入口（实测）

```text
> target\debug\worldctl.exe astro --lat 33.63 --lon 116.98 --date 2026-11-29 --tz-minutes 480 --minute 720
{"civil_date":"2026-11-29","day_length_minutes":607,"kind":"astro","latitude_deg":33.63,
 "longitude_deg":116.98,"minute":720,"polar":"normal","solar_noon_minute":720,
 "sun_altitude_deg":34.84683115485202,"sunrise_minute":417,"sunset_minute":1024,"tz_minutes":480}

> target\debug\worldctl.exe astro --lat 69.35 --lon 88.2 --date 2026-12-21 --tz-minutes 420
{"civil_date":"2026-12-21","day_length_minutes":null,"kind":"astro","latitude_deg":69.35,
 "longitude_deg":88.2,"polar":"polar_night","solar_noon_minute":785,"sunrise_minute":null,
 "sunset_minute":null,"tz_minutes":420}

> target\debug\worldctl.exe astro --lat 91 --lon 0 --date 2026-01-01
worldctl: latitude 91 is outside (-90, 90)
exit=2
```

astral 单点核对（`jobs/r34-solar-time/` 同法采样二分）：日出 414.7、日落 1025.6、正午 720、高度 34.93°。与 Rust 差 2.3 / 1.6 / 0 分钟、0.08°。

### 3.4 不写状态（实测）

`worldctl astro` 不打开世界目录，不读 manifest、不碰 SQLite；`cargo test --workspace` 全部既有 hash 断言（`e94e0d14…` / `e15625d4…` 等）不变。

## 4. 偏差与未验证

| 类型 | 内容 |
|---|---|
| 已知偏差 | **极昼边缘日**：太阳午夜或正午高度距 -0.833° 不到 2° 时，NOAA 简化式与 astral 的日出/极昼边界判定不一致。本次 3 条：诺里尔斯克 2026-08-01、伊卢利萨特 2026-08-01、伊卢利萨特 2026-12-01。集成测试对这些日期只断言“返回自洽的太阳正午”，不比日出日落与 polar。 |
| 已知误差 | 高纬非边缘日最大 8 分钟（时间）/ 11 分钟（昼长），中纬 3 / 6 分钟。容差按纬度分层写在测试里，不是事后调宽。 |
| 未验证 | 南半球高纬（>55°S）没有锚点城市；城市列表取自 `geo.rs` 的 15 个气候代表城市，最南为马瑙斯（3.1°S）。 |
| 未验证 | 海拔修正、气象能见度、地形遮挡均未做；`90.833°` 是海平面标准折射。 |
| 未验证 | 24 节气、月相、星历、潮汐不在 v1 范围。 |
| 未做 | UI 显示、世界内经纬度、与世界 tick 的联动。 |

## 5. 剩余风险

- **两个“时间源”并存**：`WorldClock`（365 天整数历）与 `CivilDate`+太阳时间（真实公历/天文）。R34 只提供纯函数，未规定世界内“当地时刻”如何由 tick 映射；接 UI 前要先定口径（见 R33 §4 的同一问题）。
- **极区边界**：真实世界极圈附近的极昼首末日以分钟计，v1 在该带不可用；需要更高阶太阳位置公式（v2）。
- **时区**：`--tz-minutes` 由调用方给，没有 IANA 时区库，夏令时需调用方自己换算。
- D 级保持 D2：`docs/15` 的 `S6-E0`/`S7-E0` 只补证据，不升级。

## 6. 门禁（实测，2026-11-29）

| 检查 | 命令 | 结果 |
|---|---|---|
| 模块单测 | `cargo test -p world-sim astro` | 6 passed / 0 failed |
| 锚点集成 | `cargo test -p world-sim --test solar_anchors -- --nocapture` | 1 passed / 0 failed；`worst: mid time 3 min / length 6 min; high time 8 min / length 11 min; polar anchors 11` |
| 构建 | `cargo build -p worldctl` | exit 0 |
| 参照脚本 | `python jobs\r34-solar-time\compare_with_astral.py` | 240 anchors（229 normal / 11 polar / 3 edge） |
| 全量 | `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | exit 0，**203 段 / 3,968 passed / 0 failed / 9 ignored / 1 filtered**（R33 为 202 / 3,962；`--skip` 掉的是 mcp-client 宿主用例） |
| 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | exit 0；io-free 9 模块 / 349 文件 / 0 命中，UI 254 文件 / 0 命中 |
| 生成契约 | `just check-generated` | `check-generated: OK` |
| 内核向量 | `just kernel-vectors` | `OK，50 vectors，4,086 字节` |
| world golden | `just world-golden` | `OK，234 vectors / 33 archetype-seed worlds` |
| 网格审计 | `node .tmp/verify-grid-audit.mjs` | PASS 15 / FAIL 0；D1 75 / D2 25 / N/A 44 |
| 格式 | `cargo fmt --check` | exit 0 |
| lint | `cargo clippy -p world-sim -p worldctl --all-targets -- -D warnings` | exit 0 |

原始输出：`.tmp/r34-test-all-final.txt`。
