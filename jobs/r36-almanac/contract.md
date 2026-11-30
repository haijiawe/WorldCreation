# R36 二十四节气与月相 v1

- 状态：进行中（2026-11-29）
- 上游：R33（真实公历，`civil.rs`）、R34（太阳时间，`astro.rs`）、R35（城市坐标，`city_solar`）
- 依赖 job / 外部决策：用户 2026-11-29 定顺序“1 城市坐标 → 2 节气月相 → 3 Studio”，本批是第 2 步
- 对应 `CAP-*`：`CAP-017`（世界本地历、时区、日长、纪元投影）；设计格 `S6-E0`
- 目标 D 级：**D2**（不升 D3：月相是平均朔望周期，节气是截断黄经，均无逐日星历校准）

## 1. 范围

### 做

1. `world-domain/src/civil.rs` 追加 `CivilTime` 与 `civil_time_at`：本地墙钟的 公历日期 + 时:分:秒，分钟级可读。只读投影，不改状态。
2. `fate-engine` 新增 `pub mod almanac`：
   - `SOLAR_TERM_NAMES`（24 个，春分起序，与 `TERM_LAMBDAS` 同源口径）；
   - `solar_term_at(date, hour, minute, tz_minutes) -> SolarTerm`：当前节气 index/名称、距上次交节与下次交节的分钟数（二分求解，分钟精度）；
   - `moon_phase_at(date, hour, minute, tz_minutes) -> MoonPhase`：月龄（千分之一日）、相位（千分比）、照亮比例（千分比）、八分法月相名。
3. `world-sim` 新增 `pub mod almanac`：`sky_watch(clock, tick) -> SkyWatch`，把 tick 投影成本地时刻 + 节气 + 月相。只读。
4. `worldctl almanac --world-dir <dir> [--tick N]`：输出 JSON，支持查看历史/未来 tick，不修改世界。
5. 测试锚点：以 Python `ephem`（VSOP87 截断）求 2026 年 24 个节气 UTC 时刻，至少取 6 个作为锚点（含春分/夏至/秋分/冬至/立春/大寒），容差 ±3 分钟；月相取 2026 年 4 个朔/望时刻，容差 ±30 分钟。

### 不做

- 不做真实月球星历（ELP/VSOP 月球项）、不做潮汐、不做行星位置、不做星历表下载。
- 不接 `culture_system` 的节日闸门（它仍用硬编码四个节气日；改造会改模拟裁决与全部 `state_hash`，另立批次）。
- 不做南半球/极区节气的本地化命名差异（节气按太阳黄经定义，全球同一时刻交节）。
- 不写 Studio UI（R37）。
- 不改 schema、不改快照、不改 RNG、不改 tick、不改任何 `state_hash`。

## 2. 口径与已知误差

| 项 | 口径 | 误差 |
|---|---|---|
| 节气 | 太阳视黄经跨越 15° 整数倍；黄经用 `fate-engine` 定点式（IAU 1980 简化，与八字共用） | 相对 VSOP87 约 ±1–2 分钟；只到分钟，不报秒 |
| 月相 | 平均朔望周期 `29.530588861` 天，起算 J2000 后首个朔（JD 2451550.26） | 真实月球摄动使朔望时刻偏离均值可达 ±0.6 天；本批标 **SEEDED/近似**，不声称观测 |
| 时区 | 标准时固定偏移，不做夏令时（沿用 R35） | 与 R35 同 |
| 日长 | 只支持 24 小时 `day_length_ticks`；其它日长返回 `NonStandardDay` | 显式拒绝，不静默 |

## 3. 允许修改的路径

- `crates/world-domain/src/civil.rs`（追加 `CivilTime` / `civil_time_at`）
- `crates/fate-engine/src/astro.rs`（把 `us` 构造拆成 `solar_longitude_from_us`、常量 `pub(crate)`）
- `crates/fate-engine/src/almanac.rs`（新增）、`crates/fate-engine/src/lib.rs`（`pub mod almanac`）
- `crates/world-sim/src/almanac.rs`（新增）、`crates/world-sim/src/lib.rs`
- `tools/dev/worldctl/src/cli.rs`、`commands.rs`
- `docs/05`、`docs/09`（OPEN-07）、`docs/13`、`docs/15`（`S6-E0` 证据）、`docs/16`、`AGENTS.md`
- `jobs/r36-almanac/*`

## 4. 明确不改

- `crates/world-sim/src/culture.rs`、`customs.rs`（节日闸门不动）
- `WorldState`、`SchemaVersion`、`GeneratorVersion`、快照编码、`tests/population/baseline.json`
- `apps/studio/*`（R37 才动）

## 5. 验收命令

```powershell
$env:TMP = Join-Path $env:LOCALAPPDATA 'wc-test-temp'; $env:TEMP = $env:TMP
cargo test -p fate-engine --lib almanac
cargo test -p world-sim --lib almanac
cargo test -p world-domain --lib civil
cargo run -q -p worldctl -- almanac --world-dir .tmp\r35-world --tick 0
cargo run -q -p worldctl -- almanac --world-dir .tmp\r35-world --tick 8760
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo fmt --check
cargo clippy -p world-domain -p fate-engine -p world-sim -p worldctl --all-targets -- -D warnings
cargo run -q -p boundary-check -- --rules docs/dependency-rules.json
just check-generated
```

## 6. 回滚

纯增量投影 + CLI 子命令；回滚即删除两个 `almanac.rs`、撤销 `civil.rs` 的追加与 `worldctl` 子命令。无状态迁移、无基线重钉。
