# R11c2 验收：默认日雨季节分布 + 极端尾

- 批次：`r11c2-rain-seasonality`
- 日期：2026-11-28
- 设计格：`S6/E3`；能力：`CAP-031`
- 结论：**完成（D2）**。代码、参数、失败路径与测试闭合；没有逐日回放、没有 36 天长旱尾，不判 D3。
- 基线：R11c1 `06776cc`（main；未推送）。

## 1. 本批范围

保留 256 天分块与块内二态 Markov，只改两处天气生成参数：

1. 全年一组湿→湿 / 干→湿，换成 **逐月初始湿日概率 + 逐月转移**；
2. `1..=21 mm` 均匀雨量，换成 **Alptal 湿润日 1 mm 直方图**（160 桶，最高桶 160 mm）。

不升 `SchemaVersion`、不把天气状态写进快照、`rain_on` 公开签名不变；36 天长旱尾、逐日回放、取水许可裁决均不在本批。

## 2. 数据与生成物

数据仍是 EnviDat `10.16904/envidat.380` 的 Alptal 日气象序列：1978–2025、48 个完整年、17,521 天。R11b 派生脚本 `jobs/r11b-rain-calibration/derive_daily_stats.py` 追加：

- `monthly.<1..12>.initial_wet_per_mille`
- `monthly.<1..12>.transitions_per_mille`（wet_to_wet / dry_to_wet）
- `rain_histogram_mm`（160 桶、total_days、mean_mm、max_mm）

派生结果：`crates/world-sim/tests/data/alptal_daily_stats.json`。静态表由 `jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs` 生成到 `crates/world-sim/src/systems/rain_climatology.rs`；生成器在写完后调用 `rustfmt --edition 2024`，因此表与 `cargo fmt --check` 一致，不手改。

派生读数：

```text
湿润日 9,898 天（0.564922），年均 2,297.73 mm，湿润日均 11.1428 mm
P99 59.903 mm，最大 160.356 mm，40+ mm 447 天
月度初始 522/498/538/549/635/681/639/639/582/496/483/514‰
月度湿→湿 731/717/739/732/770/798/765/771/727/684/712/736‰
月度干→湿 296/283/297/338/396/439/412/413/374/295/271/284‰
直方图 total_days=9,898，均值 11.2902 mm，最高非空桶 160 mm
```

## 3. 代码行为

- `hydrology_system::month_index`：把 `clock.days_per_year` 映射到 365 天概念年，按公历月长定位月份；`days_per_year=0` 按 365 兜底。默认世界是 360 天，月份按比例压缩；365 天年用于 Alptal 直比。
- `rain_on_planet`：块首用 `MONTH_INITIAL_WET_PER_MILLE[月]`；块内第 `offset` 天用前一天所在月的转移；湿日按 `RAIN_HISTOGRAM_MM` 累计逆 CDF 抽 1..160 mm。
- `RAIN_HISTOGRAM_TOTAL=9,898` 与 `wet_days` 相等；160 mm 桶是 1 个真实日，概率 1/9,898，不再被“等权分位点”放大。
- 天气状态不落快照：给定 `(world_seed, planet, day)` 从块首重算；`rain_on` 签名不变。
- 删除了旧 `RAIN_CHANCE_PER_MILLE` / `WET_TO_WET_PER_MILLE` / `DRY_TO_WET_PER_MILLE` / `MAX_DAILY_RAIN_MM` 常量；`MAX_DAILY_RAIN_UM=160_000` 与直方图最高桶一致。

## 4. 测试证据

### 4.1 日雨专项

命令与结果：

```text
cargo test -p world-sim --test rain_seasonality
  running 6 tests ... test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 12.74s
cargo test -p world-sim --test rain_persistence
  running 3 tests ... test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.97s
cargo test -p world-sim --test rain_calibration
  running 3 tests ... test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`rain_seasonality` 的 6 条覆盖：

1. `each_month_tracks_the_alptal_wet_fraction`：365 天年，逐月湿日与 JSON 差 ≤3pp；
2. `the_360_day_default_keeps_the_alptal_seasons`：360 天默认年，差 ≤4pp；
3. `the_empirical_intensity_has_the_observed_tail`：P99 / 最大 / 年雨；
4. `monthly_rain_totals_stay_close_to_the_record`：逐月雨量差 ≤20%；
5. `the_same_day_is_bit_identical_and_block_edges_do_not_panic`：同日重算逐位一致，255/256/257 边界不 panic；
6. `a_zero_year_length_falls_back_to_365_without_panicking`：`days_per_year=0` 与显式 365 天结果一致。

`measured/seasonality.json` 由 `measure_seasonality.mjs` 解析 `--nocapture` 读数生成：

```text
monthly_365_max_abs_deviation_pp = 1.16
monthly_360_max_abs_deviation_pp = 0.99
empirical: wet_days=134998, mean_wet_mm=11.30, p99_mm=60.00, max_mm=160, annual_mm=2320.4
persistence: wet_fraction=0.565, mean_dry_days=2.96, mean_wet_days=3.84,
             max_dry_days=28, annual_mm=2328.2, mean_wet_mm=11.29
```

365 天逐月湿日：

```text
52.20 / 50.76 / 53.15 / 55.15 / 62.69 / 67.86 /
62.85 / 63.17 / 57.85 / 48.59 / 49.42 / 50.91%
```

### 4.2 受天气影响的旧测试

```text
cargo test -p world-sim --lib systems::hydrology_system::tests::the_water_ledger_carries_the_runoff_the_basin_produced
  1 passed（日雨改为第 1 个雨天，不再假设第 1 天下雨）
cargo test -p world-sim --lib systems::farming_system::tests::a_full_year_says_how_often_the_sky_pays_for_everything
  1 passed（起动期后零收成 0 天；2 天零收成是库容从空开始的前两天）
```

`farming_system` 的年度读数：零产流 **159 天（43%）**、喝饱 **0 天**、部分供给 **363 天**、一滴没有 **2 天**、平均满足率 **8,169 bp**、水短缺事件 **365 条**、收成合计 **23,950,806 g**、零收成 **2 天（起动后 0 天）**。

### 4.3 全量 / 金样 / 六臂

```text
cargo test --all-targets
  200 段 / 3,839 passed / 0 failed / 9 ignored
cargo run -p world-golden -- --check
  ok: 234 vectors, 33 archetype/seed worlds
cargo test --manifest-path tests/population/Cargo.toml
  baseline 8 passed（58.79s）
  budget 3 passed（206.48s）
  coverage 4 passed（1.11s）
  migration 2 passed（82.27s）
  money / movement / stages 1+1+2 passed
  合计 21 passed / 0 failed
```

六臂实测（`jobs/r11c2-rain-seasonality/measured/*.json`）：

```text
alive / births / deaths、locations/tick、deaths_by_location、grain_by_location、transport
  与 R11c1 基线逐位相同
state_hash
  d129c3ed / d94e35e1 / 1fc66425 / 9b4b514e / 6134db8f / 66958ea9
tolerance 与各臂 bands 一个数未改；tests/population/baseline.json 只重钉哈希与 job/reason
```

六臂 21 项通过是重钉后的实测，不能反推为“天气序列没变”；只有计数矩阵没变，哈希全换。

### 4.4 门禁

```text
cargo fmt --all --check                         exit 0
cargo clippy -p world-sim --tests -- -D warnings exit 0
node jobs/docs-r8-r10-sync/check-docs-sync.mjs   PASS 12 / FAIL 0
node jobs/grid-audit-v2/verify-grid-audit.mjs    PASS 15 / FAIL 0
git diff --check                                exit 0
```

## 5. 偏差与未验证

**已实测**：上述命令、告警、哈希、计数与水账签名。

**推断**：

- 月度表与直方图来自 1978–2025 的同一流域；换流域必须重新派生，不能把这套表当通用天气。
- 360 天默认年最大偏差 0.99pp，说明月份按比例压缩后季节未被抹平；这是测试推断，不是逐日回放验证。
- 六臂计数未动说明当前天气变化尚未跨过人口/粮食/运输的整数判决边界；不等于未来换 seed 不会移动。

**未验证 / 不在本批**：

- `just verify` 未完整跑：本机 ruff 的 `.ruff_cache` 初始化仍拒绝访问（`python -m ruff check --no-cache` 可过，见 AGENTS §4.1）；本批用上列 cargo / node 命令替代，不能写成“just verify 全绿”。
- 没有逐日回放；没有 36 天长旱尾的半 Markov / 重尾；256 天块边界仍会重置状态。
- 没有 UI / 浏览器 E2E；天气不落快照，Studio 仍只能通过事件读天气。
- 雨参数仍未进入 `calibration_digest`；没有真实 GIS 流域边界、水库库容、取水工程数据。
- 1978–2025 只有 48 个完整年；月转移与直方图在这个样本内是实测，跨出样本是外推。

**偏差（全部记录，不静默放宽）**：

1. **测试天数 48,000 → 240,000**：48,000 天子样在 2 月偏 3.8pp，24 万天压到 1.16pp；判据未放宽，测试耗时 12.74s。
2. **新增 360 天默认年测试**：只覆盖实际默认历法压缩，判据 4pp；实测最大 0.99pp。
3. **`farming_system.rs` 只改测试断言**：R11c2 季节化后年初可能连续无产流，库容从空开始的前两天零收成；生产逻辑未改，断言排除前 10 天并钉“起动后零收成 0 天”。这是 test-only owned exception，已写进 `contract.md`。
4. **`rain_calibration.rs` 改写**：旧测试钉的是 R11b 的 21 mm / 572‰ 均匀模型；R11c2 删除这些常量后，改为验证数据、直方图与 160 mm 上限，不再保留旧均匀断言。
5. **`rain_persistence.rs` 改写**：湿润日均断言从“约 11 mm”改成与 JSON 实测 11.1428 ±0.3 mm；块长断言保留；均值实测 11.29 mm。
6. **六条哈希全换**：天气序列变；计数/粮食/运输逐位未变。band 未改，只重钉哈希，不把“哈希变化”说成“人口行为变化”。
7. **水账 2 天零收成**：不是蓄水失效，是库容从空启动的前两天；起动期后 0 天，年度测试已透明记录。

## 6. D 级判断

- **D2 成立**：有代码（`hydrology_system.rs` + `rain_climatology.rs`）、参数（月度表 + 160 桶）、失败路径（零年长兜底、块边界、直方图总数/上限）与测试（6+3+3 条 + 全量/六臂）。
- **D3 不成立**：没有真实逐日序列回放；36 天长旱尾未建模；取水许可 / 流域面积 / 需求仍是默认或业务约束；雨参数不在 `calibration_digest`。D3 需要代码 + 真实数据 + 校准记录 + 回放四件齐全，本批缺回放与长旱尾。
- 设计格 `S6/E3` 从 D1 升 D2；`CAP-031` 仍为“部分”，不写成“已实现完整天气发生器”。

## 7. 回滚

按顺序：

1. `rain_on_planet`/`daily_rain` 恢复 R11c1 的全年 743‰/333‰ 与 `1..=21 mm` 均匀抽样；
2. 删除 `crates/world-sim/src/systems/rain_climatology.rs` 与 `crates/world-sim/tests/rain_seasonality.rs`，移除 `mod.rs` 的声明；
3. `alptal_daily_stats.json` 与 `derive_daily_stats.py` 去掉 `monthly` / `rain_histogram_mm` 新字段；
4. 恢复 `rain_calibration.rs` / `rain_persistence.rs` 的 R11c1 断言与六条基线哈希；
5. 回滚 `farming_system.rs` 的测试断言（只回滚测试，不动生产逻辑）。

回滚后必须重跑 `cargo test --all-targets`、六臂基线、golden 与 docs/grid 门禁；不能只改常量就声称回滚完成。

## 8. 后续

- **R11c3 候选**：36 天长旱尾的半 Markov / 重尾持续；逐日气象回放；把雨参数纳入 `calibration_digest`。
- **OPEN-34**：取水许可 13,699 m³/日 仍是产品决定；本批不裁决。
