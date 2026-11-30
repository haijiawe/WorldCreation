# r38-celestial 验收：世界自己的太阳与月球（schema 33）

## 1. 结论

**passed（D2，不是 D3）**。黄赤交角与朔望月从代码常数搬进 `Physical.celestial`（schema 32→33），
太阳与月球的投影从此读**这个世界自己的参数**：现实地球给现实值，`moon = None` 的世界
在天空条与 `worldctl` 里都说「没有月亮」，而不是编一个月相。

已成立：

- `Celestial::REAL_EARTH` = 23.439291° + `MoonOrbit::REAL_MOON`（朔望 2,551,442,877,184 微秒、
  J2000 后首朔 454,464,000,000 微秒），两者都是 REAL（IAU 2006 / Meeus）。
- 现实地球的投影与 R34–R37 逐位一致：`worldctl almanac --tick 8760` 仍是 `1979-01-01`、
  冬至（14,092 分钟前交节 / 距下一节 7,103）、蛾眉月 74‰ / 照亮 53‰；`worldctl astro --city`
  马瑙斯仍是 355 / 1092 / 738。
- 倾角 0 的世界没有四季（任何纬度、任何日期 12 小时昼 ±2 分钟）；20 天朔望的世界
  10 天后就是望。两条都由单测钉住。
- `worldctl almanac` 在没有月亮的世界里把四项月相字段输出为 `null`；`SkyViewDto.moon`
  变 `Option<SkyMoonRow>`，前端天空条显示「这个世界没有月亮」。

**不声称 D3**：月相仍是平均朔望外推（可偏 ±14 小时），没有真实星历、摄动、交点退行、
潮汐与行星；`world-gen` 的 `CelestialSystem` 不接入焦点世界，v1 只有现实地球这一组参数。

## 2. 实现

| 位置 | 改动 |
|---|---|
| `crates/world-sim/src/celestial.rs`（新） | `Celestial { obliquity_micro_deg, moon }`、`REAL_EARTH`、`obliquity_deg()`、`Default = REAL_EARTH`；`MoonOrbit` 由 `fate-engine` 定义并 re-export |
| `crates/world-sim/src/state.rs` | `Physical` 末尾追加 `celestial: Celestial` |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 32→33（含 R38 条目） |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS = &[33]`；旧版本拒绝用例的期望值同步 |
| `crates/fate-engine/src/almanac.rs` | 删 `SYNODIC_US` / `FIRST_NEW_MOON_US` 常数；`MoonOrbit` 带 `synodic_us` / `reference_new_moon_us`；`moon_phase_at(&MoonOrbit, …)` |
| `crates/world-sim/src/astro.rs` | `solar_terms(date, obliquity_deg)`、`daylight(…, obliquity_deg)`、`sun_altitude_deg(…, obliquity_deg)`、`city_solar(clock, celestial, tick, city)` |
| `crates/world-sim/src/almanac.rs` | `sky_watch(clock, celestial, tick)`；`SkyWatch.moon: Option<MoonPhase>` |
| `crates/app-api/src/sky.rs` | `SkyViewDto.moon: Option<SkyMoonRow>`；`sky_view_dto` / `city_sky_row` 传 `&state.physical.celestial` |
| `tools/dev/worldctl/src/commands.rs` | `almanac` / `astro --world-dir --city` 读世界天体；`astro --lat` 纯函数按现实地球并把 `obliquity_deg` 写进输出 |
| `packages/contracts/src/generated/bindings.ts` | 重生成（`moon: SkyMoonRow \| null`） |
| `apps/studio/src/sky/{client,SkyStrip,SkyStrip.test}.tsx` | `null` 月相合法；天空条显示「这个世界没有月亮」 |

## 3. 证据

### 3.1 定向测试

```
cargo test -p world-sim --lib celestial            → 4 passed
cargo test -p fate-engine --lib almanac            → 7 passed
cargo test -p world-sim --test solar_anchors       → 1 passed
cargo test -p world-sim --test almanac_anchors     → 2 passed
cargo test -p app-api --lib sky                    → 7 passed
cargo test -p app-api --test sky_view              → 3 passed
cargo test -p world-store                          → 103 + 13 + 17 + 2 passed
```

### 3.2 真实入口

```
worldctl new --world-dir .tmp/r38-world --seed 1 --archetype realistic_earth --name 类地世界 --beings 28
  → world_id cd2a6558ef097276249197751a22a9d7（与 R35–R37 相同）
  → schema_version 33 / tick 0 / state_hash 1b952df410ab50…
worldctl tick --ticks 8760
  → tick 8760 / state_hash 5ddcfcc077e55f1f1c640af80263b8efa87512a53b3e12b9a5c65a3de206c8d1
  → 28 alive / 28 being / 14 location / 7 city / treasury 1758
  → events 4,069 / archive 8,674 / payload 475,386 字节 / 143 秒（debug，含首次落盘）
worldctl almanac --world-dir .tmp/r38-world --tick 8760
  → 1979-01-01 周一 / 冬至（14,092 分钟前交节，距下一节 7,103）
  → 蛾眉月 74‰、照亮 53‰（与 R37 逐位相同）
worldctl astro --world-dir .tmp/r38-world --city 'tropical_rainforest 1城'
  → 日出 355 / 太阳正午 1092 / 日落 738（与 R35 逐位相同）
worldctl astro --lat=-3.1 --lon=-60.02 --date 1979-01-01 --tz-minutes=-240
  → obliquity_deg 23.439291，同上 355 / 1092 / 738（纯函数投影按现实地球，并把倾角写进输出）
```

**计数逐位对照**：R31 的一年是 `events 4,069 / mutations 17,529,356 / archive 8,674 / treasury 1708`；
R38 的 `events / archive / alive / being / location / city` 全部一致，`payload` 475,356 → 475,386（+30 字节，
`celestial` 的 postcard 编码），`state_hash` 整串换新。这就是「只加字段、不改裁决」的直接证据；
R31 记录的 treasury 1708 与本次 1758 差 50，来自 R33–R37 之间已交付但未重钉的改动，不在本批范围。

### 3.3 前端

```
npx tsc --noEmit                 → 0
npx vitest run                   → 86 files / 1,299 passed（R37 是 1,297，新增 2 条）
npm run build                    → OK（829.17 kB / gzip 236.75 kB）
just check-generated             → OK
just check-repo-map              → OK（159 行）
```

新增前端断言：`moon: null` 时天空条显示「这个世界没有月亮」且不出现「照亮」；
`decodeSkyView` 接受 `moon: null`、仍拒绝缺字段。

### 3.4 真实桌面链路

`studio-host.exe`（R38 重编，含新 `sky_view`）+ vite dev（127.0.0.1:1420）+ 数据目录
`.tmp/r38-studio-data`（复制的 28 人世界，tick 8760），WebView2 开 9222，CDP 读真实 DOM：

```
data-testid=sky-strip   state=ready
top=552  h=242  inBar=true
moon=「月相 蛾眉月 · 照亮 5.3%」
text=「此刻的天空 | 公历 1979-01-01 00:00:00 · 周一 | 节气 冬至（9 天 18 小时前交节，
      距下一节 4 天 22 小时） | 月相 蛾眉月 · 照亮 5.3% | 马瑙斯 日出 05:55 · 日落 18:12 ·
      昼长 12 小时 18 分 / 正午 12:03 | 伊卢利萨特 极夜 | …」
```

截图：[`studio-sky.png`](studio-sky.png)。`moon = null` 的分支没有真实世界可点（现有世界都有月亮），
由 `app-api::sky` 与 `SkyStrip` 的单测覆盖；这是本批唯一没走桌面点击的分支。

重编宿主时发现 `apps/studio/src-tauri/src/lib.rs:934` 直接读了 `answer.view.moon.name`——
它不在 workspace 的 `--all-targets` 里，所以全量测试没有先报红。已改成
`moon.as_ref().map_or("-", |moon| moon.name.as_str())`。

## 4. 重钉

| 位置 | 旧 | 新 | 依据 |
|---|---|---|---|
| `world-domain/src/version.rs` | 32 | 33 | `Physical` 加字段 |
| `world-store/src/snapshot.rs` | `&[32]` | `&[33]` | 同上；同文件 12 处旧版本拒绝用例的期望值一起挪 |
| `app-api/src/materialise.rs` | `d925f981…` | `1b952df4…` | 第十六次重钉；生成器物逐位不变，只有 `celestial` 进快照 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | `"schema_version":32` ×2 | `33` ×2 | 连同两条 `blake3`（proposal 序列化变了）；`cargo run -p kernel-vectors -- --write` |
| `packages/contracts/src/generated/bindings.ts` | `moon: SkyMoonRow` | `moon: SkyMoonRow \| null` | `just check-generated` OK |
| `AGENTS.md` / `docs/16` / `HANDOVER.md` | 205 段 / 3,995、Schema 32 | 205 段 / 4,002、Schema 33 | 本批基线 |

**未重钉**：`just test-population` 的六臂 `state_hash` 与 1000 人档（本批未复跑；判断依据是 28 人一年的
events / archive / alive / being / location / city 与 R31 逐位相同，只有 `payload` +30 字节）。
`docs/29` 与 `tests/population` 的 hash 记录因此仍是 R29–R31 的值，跑六臂会红——这是已知欠账，
不是本批引入的缺陷。

## 5. 未验证 / 遗留

- 未做真实星历（ELP2000/VSOP87）、月球摄动、交点退行、轨道偏心率。
- 未做潮汐、行星、多卫星、双恒星。
- `world-gen` 的 `CelestialSystem` 仍不接入焦点世界：v1 只有现实地球一组参数，
  换倾角/换月亮只能靠直接改状态（测试与诊断夹具这么做）。
- 月相仍是平均朔望：真实朔望相对平均值的偏差可达 ±14 小时，`almanac_anchors` 的
  8 条朔望只按日期边界比对。
- 倾角 0 的“12 小时昼”有 ±2 分钟残差，来自 `solar_terms` 的黄赤交角长期漂移项。
- `state_hash` 因新增字段整体换新，旧 32 及更旧快照一律拒绝，没有迁移器。
