# r36-almanac 验收：二十四节气与月相

## 1. 结论

**通过（D2）**。`fate-engine::almanac` 用八字月柱同一套定点太阳视黄经求 24 节气（交节二分到分钟）与平均朔望周期月相；`world_sim::almanac::sky_watch(clock, tick)` 把「世界 tick」投影成当地公历时刻 + 节气 + 月相；`worldctl almanac --world-dir <dir> [--tick N]` 是真实入口。

- **不改 schema、不改任何 `state_hash`**：28 人 seed 1 一年仍是 `6788cdbd…`（与 R35 逐位相同）。
- 24 个 2026 节气对齐 ephem（VSOP87 截断）最大偏差 **18 分钟**（容差 30）。
- 8 个朔/望锚点全部落在正确一侧。

**不声称 D3**：节气是无章动的定点黄经（不是星历），月相是平均朔望周期的线性外推（真实朔望可偏 ±14 小时），两者都没有逐日星历校准。

## 2. 实现

| 项 | 值 |
|---|---|
| 节气 | `fate_engine::almanac::solar_term_at(year, month, day, hour, minute, tz_minutes) -> SolarTerm { index, name, lambda_deg, entered_minutes_ago, minutes_to_next, next_lambda_deg }` |
| 月相 | `fate_engine::almanac::moon_phase_at(...) -> MoonPhase { age_days_milli, fraction_permille, illumination_permille, name }` |
| 黄经 | 复用 `fate-engine/src/astro.rs` 的定点式：`solar_longitude_from_us`、`us_since_j2000`；常量 `US_PER_DAY`/`J2000_EPOCH` 提为 `pub(crate)` |
| 投影 | `world_sim::almanac::sky_watch(clock, tick) -> SkyWatch { civil_time, tz_minutes, solar_term, moon }` |
| 时刻 | `world_domain::civil::civil_time_at(clock, tick) -> CivilTime { date, hour, minute, second }` |
| CLI | `worldctl almanac --world-dir <dir> [--tick <n>]`，只读，不推进世界 |
| 失败 | 日期非法 → `AlmanacError::InvalidDate`；本地日非 24h → `SkyWatchError::NonStandardDay`；日历/偏移错误各有变体 |
| 状态 | **未改** `WorldState`、`SchemaVersion`（仍 32）、`GeneratorVersion`（仍 4）、RNG、tick |

## 3. 证据

### 3.1 单测（实测）

| 命令 | 结果 |
|---|---|
| `cargo test -p fate-engine --lib almanac` | **6 passed / 0 failed** |
| `cargo test -p world-sim --lib almanac` | **4 passed / 0 failed** |
| `cargo test -p world-domain --lib civil` | **9 passed / 0 failed**（新增 2 条：墙钟投影、纪元前拒绝） |
| `cargo test -p worldctl --lib cli` | **15 passed / 0 failed**（新增 2 条：缺 `--world-dir`、可选 `--tick`） |

fate-engine 的 6 条：

| 用例 | 断言 |
|---|---|
| `equinox_2026_falls_on_the_expected_minute` | 2026-03-20 22:46（北京）→ index 0 春分，偏差 ≤30 分钟 |
| `solstice_2026_switches_at_the_boundary` | 15:20 芒种 / 17:10 夏至（锚点 16:24 两侧各留 30 分钟） |
| `invalid_date_is_refused` | 2026-02-30 → `InvalidDate` |
| `new_moon_2026_january_has_dark_moon` | 2026-01-19 03:52（北京）照亮 <20‰、名「新月」 |
| `full_moon_2026_february_is_bright` | 2026-02-02 06:09（北京）照亮 >980‰、名「满月」 |
| `moon_phase_is_continuous_across_a_synodic_month` | 19 天推进 643‰ ±5 |

world-sim 的 4 条：tick 0 → 1978-01-01 / 冬至；一年后回到同一节气；四个季度四个不同节气；48 小时日被拒。

### 3.2 锚点（实测，2026 全年）

`crates/world-sim/tests/almanac_anchors.rs`：

- 数据：`crates/world-sim/tests/data/almanac_anchors.json`，由 `.tmp/gen_almanac_anchors.py` 用 `ephem 4.2.1`（VSOP87 截断、of-date 视黄经）生成；**24 个节气 + 前 4 个朔/望**。
- 节气：24/24 通过，最大偏差 **18 分钟**（容差 30）。偏差来源：仓内定点式不含章动（最大 17″ ≈ 7 分钟）且中心差只保留三项；ephem 用视黄经（含章动/光行差）。
- 月相：4 朔照亮 ≤40‰、4 望照亮 ≥960‰，8/8 通过。

原始输出：

```text
running 2 tests
test new_and_full_moons_of_2026_are_on_the_right_side ... ok
24 节气最大偏差 18 分钟
test all_2026_solar_terms_match ... ok
```

### 3.3 真实入口（实测，28 人 seed 1）

```text
> worldctl almanac --world-dir .tmp\r35-world --tick 0
{"civil_date":"1978-01-01","civil_time":"1978-01-01 00:00:00","civil_weekday":7,"kind":"almanac",
 "minutes_since_term":14442,"minutes_to_next_term":6753,"moon_age_days_milli":21090,
 "moon_fraction_permille":714,"moon_illumination_permille":612,"moon_phase":"下弦月",
 "next_term_lambda_deg":285,"solar_term":"冬至","solar_term_index":18,
 "solar_term_lambda_deg":270,"tick":"0","tz_minutes":0}

> worldctl almanac --world-dir .tmp\r35-world --tick 8760
{"civil_date":"1979-01-01","civil_time":"1979-01-01 00:00:00","civil_weekday":1,"kind":"almanac",
 "minutes_since_term":14092,"minutes_to_next_term":7103,"moon_age_days_milli":2193,
 "moon_fraction_permille":74,"moon_illumination_permille":53,"moon_phase":"蛾眉月",
 "next_term_lambda_deg":285,"solar_term":"冬至","solar_term_index":18,
 "solar_term_lambda_deg":270,"tick":"8760","tz_minutes":0}
```

tick 0 与 8,760 都是冬至段：1978-01-01 距 1977-12-22 冬至约 10 天，1979-01-01 距 1978-12-22 冬至约 10 天；两者 `tick` 相差正好一年，符合 365 天世界历。

### 3.4 状态未变（实测）

```text
> worldctl info --world-dir .tmp\r35-world
state_hash = 6788cdbde7b6568cef25835cba271e1011238a7fd9620f31b70cdd0231e7f660
tick = 8760
```

与 R35 记录的 28 人一年 `6788cdbd…` 逐位一致。R36 没有新增任何写入路径。

## 4. 偏差与未验证

| 项 | 说明 |
|---|---|
| 节气精度 | 相对 ephem 最大 18 分钟；不含章动，中心差只三项。要更准需换 VSOP87 截断或加章动项（会改八字月柱结果，另立批次） |
| 月相 | 平均朔望周期，真实朔望时刻可偏 ±14 小时；不做月球黄经摄动 |
| 时区 | 固定偏移，不做夏令时（沿用 R35） |
| 日长 | 只有 24 小时日可投影；其它日长显式拒绝，未做 48 小时日的太阳时映射 |
| 节日 | `culture_system` 仍用四个硬编码节气日，**未接**本模块；改造会改模拟裁决与全部 `state_hash` |
| 界内/界外 | 节气按黄经定义，全球同一时刻交节；没有做「当地日界 vs 节气日」的历法拆分 |
| 未验证 | 南半球、极区用户的节气命名习惯未单独验证（不影响交节时刻）；1978 年之前/远未来年份只做了公式外推，无锚点 |

## 5. 剩余风险

- 若未来把 `culture_system` 的节日闸门接到本模块，交节时刻 18 分钟级偏差可能让「节日落在哪一天」在个别年份与真实历书差一天；接之前要按 18 分钟边界重新评估。
- 月相用于叙事（潮汐、夜行生物、节庆）时不能当观测值；若产品需要「今晚月相」，误差 ±14 小时意味着可能显示成前一/后一晚。
- `AlmanacError::InvalidDate` 对 `year < 0` 会经 `u32::try_from` 退化成 0 再报错；公历前 1978 年的世界暂不支持节气投影（纪元前 tick 本来就被 `civil_date_at` 拒绝）。

## 6. 门禁（实测，2026-11-29）

| 检查 | 命令 | 结果 |
|---|---|---|
| 单测 | `cargo test -p fate-engine --lib almanac` | 6 passed / 0 failed |
| 单测 | `cargo test -p world-sim --lib almanac` | 4 passed / 0 failed |
| 锚点 | `cargo test -p world-sim --test almanac_anchors` | 2 passed / 0 failed，节气最大偏差 18 分钟 |
| 全量 | `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | exit 0，**204 段 / 3,986 passed / 0 failed / 9 ignored / 1 filtered**（R35 为 203 / 3,970；本批 +1 段、+16 条） |
| 格式 | `cargo fmt --check` | exit 0 |
| lint | `cargo clippy -p world-domain -p fate-engine -p world-sim -p worldctl --all-targets -- -D warnings` | exit 0 |
| 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | exit 0，io-free 9 模块 / 352 文件 / 0 命中，UI 254 文件 / 0 命中 |
| 生成契约 | `just check-generated` | `check-generated: OK` |
| 网格 | `node .tmp/verify-grid-audit.mjs` | PASS 15 / FAIL 0，D1 75 / D2 25 / N/A 44 |
| 状态 | `worldctl info` | `state_hash=6788cdbd…`，与 R35 逐位相同 |

原始输出：`.tmp/r36-test-all.txt`。
