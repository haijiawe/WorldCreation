# R38 天体 v1：世界自己的太阳与月球（schema 33）

- 状态：进行中（2026-11-30）
- 上游：R34（太阳时间）、R35（城市坐标）、R36（节气与月相）、R37（Studio 天空条）
- 依赖 job / 外部决策：用户 2026-11-30“那就搞吧，月球啊，那就是地球了”——第一世界就是地球，天体参数取现实值，但必须是这个世界自己的状态，不是代码里的常数
- 对应 `CAP-*`：`CAP-017`（历法/时区/纪元投影）；设计格 `S6-E0`
- 目标 D 级：**D2**（现实参数 + 回放证据；不做真实星历，不升 D3）

## 1. 范围

### 做

1. `world-sim` 新增 `celestial.rs`：`Celestial { obliquity_micro_deg, moon: Option<MoonOrbit> }`，`MoonOrbit { synodic_us, reference_new_moon_us }`（**微秒**整数，不用毫秒：29.530588861 天在毫秒下会丢 0.0004 秒/月；参考点是 J2000 后首朔，比“纪元相位千分比”少一次取整），默认值即现实地球/月球（23.439291°、29.530588861 天）。
2. `Physical` 末尾追加 `celestial: Celestial`，`SchemaVersion` 32→33，`SUPPORTED_SCHEMA_VERSIONS` 只留 33；`Physical::default()` 给现实地球。
3. `fate-engine::almanac` 的月相改为接受 `MoonOrbit`（朔望周期 + 纪元相位），不再读死常数；`SolarTerm` 不变。
4. `world-sim::astro` 的太阳赤纬接受 `obliquity_micro_deg`；`daylight` / `sun_altitude_deg` / `city_solar` 把黄赤交角从调用方传入。
5. `world-sim::almanac::sky_watch(clock, celestial, tick)`；`app-api::sky`、`worldctl astro/almanac`、`worldctl info` 传 `state.physical.celestial`。
6. 测试：默认世界与 R36 输出逐字段相同；把朔望周期改成 20 天月相变；把倾角改成 0 则昼长恒 12 小时、太阳正午固定；无卫星（`moon: None`）时天空条显式说“这个世界没有月亮”。
7. 重钉所有受 schema 影响的 `state_hash` 与六臂 golden；文档 `docs/13` R38 段、`docs/06` CAP-017、`AGENTS.md` §0。

### 不做

- 不做真实星历（ELP2000/VSOP87）、月球摄动、轨道偏心率、交点退行：月相仍是平均朔望周期，只是周期与相位从世界读。
- 不做潮汐、行星、多卫星、双恒星。
- 不做恒星/卫星的生成（`world-gen` 的 `CelestialSystem` 不接入焦点世界）：v1 只有「现实地球」这一组参数，由 `Celestial::real_earth()` 提供。
- 不改 `WorldClock`、`Narrative`、RNG、tick 语义；不新增系统。
- 不把两个「年」（世界历 vs 公历）统一。

## 2. 口径

| 项 | 口径 | 来源 |
|---|---|---|
| 黄赤交角 | 23.439291°（J2000 平黄赤交角），微度整数 | REAL（IAU 2006） |
| 朔望月 | 29.530588861 天 = 2,551,442,877,184 微秒 | REAL（Meeus, Astronomical Algorithms） |
| 参考朔 | J2000 后首个朔 JD 2451550.26 → 微秒 454,464,000,000 | REAL（同一来源） |
| 纪元年 | 1978-01-01（R33） | 作者设定 |
| 无卫星 | `moon: None` → 天空条 `moon=null` 并说明「这个世界没有月亮」 | 本批新增 |

## 3. 允许修改的路径

- `crates/world-sim/src/celestial.rs`（新增）、`state.rs`、`lib.rs`、`astro.rs`、`almanac.rs`
- `crates/world-domain/src/version.rs`
- `crates/fate-engine/src/almanac.rs`
- `crates/app-api/src/sky.rs`、`workspace.rs`
- `tools/dev/worldctl/src/*`
- `crates/world-sim/tests/astro_anchors.rs`、`almanac_anchors.rs` 及相关 `tests/data/*`
- `docs/06`、`docs/13`、`AGENTS.md`、`jobs/r38-celestial/*`

## 4. 验收命令

- `cargo test -p world-sim --lib celestial`
- `cargo test -p fate-engine --lib almanac`
- `cargo test -p world-sim --test astro_anchors --test almanac_anchors`
- `cargo test -p app-api --lib sky --test sky_view`
- `cargo run -q -p worldctl -- info --world-dir .tmp\r35-world`（schema 33 拒绝旧库，新建后核对）
- 全量：`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`
- `just check-generated`

## 5. 回滚

回退本批全部文件即可；schema 33 的快照不能退回 32（按既有惯例，旧快照拒绝而不是迁移），回滚后旧世界需重建。
