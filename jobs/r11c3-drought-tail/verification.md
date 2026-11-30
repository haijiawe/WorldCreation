# R11c3 验收：36 天长期连旱尾

- 批次：`r11c3-drought-tail`
- 日期：2026-11-28
- 设计格：`S6/E3`；能力：`CAP-031`
- 结论：**完成（D2）**。代码、数据、生成器、失败路径与测试闭合；36 天长旱尾可由 24 万天测试复现；没有逐日回放，不判 D3。
- 基线：R11c2 `f5a89a0`（main；未推送）。

## 1. 本批范围

保留 R11c2 的 256 天分块、逐月湿干转移与 Alptal 160 桶经验强度，只改**干段持续**：

1. `rain_on_planet` 维护 `dry_run`：块首若为干日按第 1 天起算，变湿清零，继续干加一；
2. 干段前 14 天仍用月度 `dry_to_wet`，第 15 天起改用 `DRY_RUN_HAZARD_PER_MILLE`；
3. 36 天桶为 1,000‰，强制在 36 天结束，作为实测最长连旱的硬上限。

不升 `SchemaVersion`、不把天气状态写进快照、`rain_on` 公开签名不变；逐日回放、26–35 天风险平滑、跨块干段继承均不在本批。

## 2. 数据与生成物

数据仍是 EnviDat `10.16904/envidat.380` 的 Alptal 日气象序列：1978–2025、48 个完整年、17,521 天。`derive_daily_stats.py` 追加：

- 干段计数：`Counter(runs)`；
- `dry_run_hazard_per_mille`：`tail_start`、`max_run`、`per_mille`（第 `d` 天转湿风险 = 在长度 `d` 结束的干段数 / 长度 ≥ `d` 的干段数）。

派生读数：

```text
干段 2,541 段，最大 36 天
15–36 天风险（‰）：
[308, 222, 143, 167, 100, 333, 0, 333, 250, 333, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]
```

派生结果：`crates/world-sim/tests/data/alptal_daily_stats.json`。静态表由 `jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs` 生成到 `crates/world-sim/src/systems/rain_climatology.rs`；生成器读取并校验 `tail_start/max_run/per_mille` 长度，写完后调用 `rustfmt --edition 2024`，不手改。

生成的新常量：

```text
DRY_RUN_HAZARD_PER_MILLE = [308, 222, 143, 167, 100, 333, 0, 333, 250, 333, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]
DRY_RUN_TAIL_START = 15
DRY_RUN_TAIL_END = 36
```

## 3. 代码行为

- `hydrology_system::dry_to_wet_per_mille(dry_run, month)`：`dry_run` 在 15–36 时读风险表，否则读月度 `MONTH_DRY_TO_WET_PER_MILLE[month]`。风险表索引是 `dry_run - 15`。
- `rain_on_planet`：块首 `wet` 由当月初始湿日概率决定；`dry_run` 初始为 `1`（干）或 `0`（湿）。块内每步只消费一次转移骰子；湿→干时 `dry_run=1`，干→湿时 `dry_run=0`，继续干时 `dry_run+=1` 但不超过 36。
- 天气状态仍不落快照：给定 `(world_seed, planet, day, clock.days_per_year)` 从块首重算；`rain_on` 签名不变。
- 36 天硬上限由风险表末项 `1,000‰` 保证；代码同时把 `dry_run` 夹在 `DRY_RUN_TAIL_END`，两层防止越界。

## 4. 测试证据

### 4.1 日雨专项

命令与结果：

```text
cargo test -p world-sim --test rain_calibration
  running 4 tests ... test result: ok. 4 passed; 0 failed; 0 ignored; finished in 0.00s
cargo test -p world-sim --test rain_persistence
  running 3 tests ... test result: ok. 3 passed; 0 failed; 0 ignored; finished in 10.06s
cargo test -p world-sim --test rain_seasonality
  running 6 tests ... test result: ok. 6 passed; 0 failed; 0 ignored; finished in 12.40s
```

新增/更新的断言：

1. `rain_calibration::dry_tail_hazard_covers_only_the_15_to_36_day_run`：`tail_start=15`、`max_run=36`、22 个桶、每项 ≤1,000‰、末项必须 1,000‰。
2. `rain_persistence::the_chain_reproduces_the_wet_dry_run_lengths`：测试天数 48,000 → **240,000**，最大连旱必须落在 **30–36 天**；实测 36。
3. `rain_persistence` 的均值容差未放宽：湿日比例 ±1pp、平均连旱 3.0±0.3、平均湿段 3.9±0.3、湿润日均 ±0.3 mm、年雨 ±2%。

`measured/seasonality.json` 由 `measure_seasonality.mjs` 解析 `--nocapture` 读数生成：

```text
monthly_365_max_abs_deviation_pp = 1.11
monthly_360_max_abs_deviation_pp = 1.00
empirical: wet_days=134974, mean_wet_mm=11.30, p99_mm=60.00, max_mm=160, annual_mm=2320.1
persistence: wet_fraction=0.562, mean_dry_days=3.01, mean_wet_days=3.86,
             max_dry_days=36, annual_mm=2313.6, mean_wet_mm=11.28
```

### 4.2 六臂与基线

`measure_arms.mjs` 驱动 `census.exe`（seed 1、1,000 beings、1,000 ticks、realistic_earth）生成六臂 JSON；`compare_arms.mjs` 与 `tests/population/baseline.json` 逐位比较：

```text
trade_off   1783 1031 248 d129c3ed
trade_on    2199 1270  71 d94e35e1
movement_on 2117 1117   0 1fc66425
world_live  2389 1389   0 9b4b514e
forage_only 2505 1505   0 6134db8f
nature_live 2751 1751   0 66958ea9

六臂 6/6 与 baseline 逐位相同（含 state_hash），未触发 36 天尾
```

**这不是“人口没受影响”的证明**：首批 1,000 天没有触发 15 天以上干段，所以六臂输入与 R11c2 逐位相同；基线未重钉，`tolerance` 与 `bands` 一个数未改。

### 4.3 水账签名

```text
cargo test -p world-sim --lib systems::farming_system::tests::a_full_year_says_how_often_the_sky_pays_for_everything
  1 passed
R5b 年度实测（365 天）：零产流 159 天（43%）、喝饱 0 天、部分供给 363 天、
一滴没有 2 天、平均满足率 8169 bp、water.shortage 365 条、
单日收成 0…98563 g（合计 23950806 g）、零收成 2 天（起动后 0 天）
```

与 R11c2 逐位相同；同样因为 1,000 tick 年度场景未触发长旱尾。

### 4.4 全量、金样与门禁

```text
cargo test -p world-sim
  36 段 / 1,181 passed / 0 failed / 0 ignored（exit 0）
cargo test --all-targets
  200 段 / 3,840 passed / 0 failed / 9 ignored（exit 0）
cargo test --manifest-path tests/population/Cargo.toml
  21 passed（baseline 8 + budget 3 + coverage 4 + migration 2 + money 1 + movement 1 + stages 2，exit 0）
  baseline 63.61s；budget 222.35s；coverage 1.26s；migration 93.68s；money 1.25s；movement 1.03s；stages 0.00s
cargo run -p world-golden -- --check
  234 vectors, 33 archetype/seed worlds（exit 0）
cargo clippy -p world-sim --tests -- -D warnings
  exit 0（首轮 manual_range_contains 红，改 `(30..=36).contains(&max_dry)` 后转绿）
cargo fmt --all --check
  exit 0
just check-generated
  check-generated: OK（exit 0）
just check-repo-map
  OK (158 行，与生成器字节一致)（exit 0）
just check-boundaries
  modules=28 modules_present=28 packages=25 dependency_edges=55 violations=0（exit 0）
node jobs/docs-r8-r10-sync/check-docs-sync.mjs
  合计：PASS 12 / FAIL 0（exit 0）
node jobs/grid-audit-v2/verify-grid-audit.mjs
  合计：PASS 15 / FAIL 0；分布 D1 80 / D2 20 / D3 0 / N/A 44（exit 0）
git diff --check
  exit 0（仅 `alptal_daily_stats.json` 的 CRLF 提示，不是空白错误）
```

`just verify` 仍未整链跑：本机 `python -m ruff` 的 `.ruff_cache` 初始化拒绝访问（见 `AGENTS.md` §4.1），属环境阻塞；上述各分项已单独跑过。`just test-python` 未在本批运行，本批不碰 Python 生产逻辑。

## 5. 偏差与未验证

**已实测**：上述数据、代码、测试、六臂、水账、金样与门禁。

**推断**：

- 240,000 天最大连旱 36 天说明风险表确实把长旱尾带进来了；1,000 tick 六臂没有变化，是因为干段还没走到 15 天，不是模型未生效。
- 26–35 天 0‰ 使“到达 26 天的干段”几乎必然走到 36 天；这与 48 年样本里 26–35 天结束数为 0、36 天桶为 1,000‰ 相符，但样本太小，不能当成稳定频率。

**未验证**：

- 逐日回放：没有用 1978–2025 的逐日序列原样驱动并核对每一天。
- 跨块干段继承：块首 `dry_run=1` 的近似没有与“继承上一块”做 A/B。
- 26–35 天风险平滑：没有另跑一套加下限或加伪计数的敏感性分析。
- 长时间人口/经济影响：1,000 tick 未触发长旱尾；没有跑跨越多次 36 天旱的十年人口场景。
- `just verify` 整链与 Python 测试：受本机 ruff 缓存阻塞，未整链跑。

**偏差**：

1. **测试天数 48,000 → 240,000**：48,000 天里最大连旱只有 25 天，无法证明 36 天尾；24 万天才观测到 36，属于为罕见尾增加样本，不是放宽判据。
2. **`rain_calibration.rs` 新增 1 条测试**：原 3 条保留，新增风险表结构校验；全量从 3,839 变 3,840。
3. **六臂未重钉**：R11c2 的哈希与本节逐位相同，`baseline.json` 没有修改；这不是遗漏，而是 1,000 tick 场景未触及长旱尾。
4. **26–35 天 0‰ 保留原值**：没有平滑，理由写在契约“非目标”和 `CALIBRATION.md` §1.6；这是本批最明确的风险。

## 6. D 级判断

仍判 **D2**：代码、参数、失败路径、数据派生与测试齐全；36 天尾由真实日序列风险表与 24 万天测试支撑。但没有逐日回放，26–35 天 0‰ 有过拟合风险，块首重置是近似，取水许可 / 流域面积 / 需求仍是设计默认或业务约束，因此不满足 D3 的“回放”要件。

## 7. 复现

```text
# 数据
python jobs/r11b-rain-calibration/derive_daily_stats.py --write crates/world-sim/tests/data/alptal_daily_stats.json

# 静态表
node jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs

# 日雨测试
cargo test -p world-sim --test rain_calibration
cargo test -p world-sim --test rain_persistence
cargo test -p world-sim --test rain_seasonality

# 六臂
cargo build -p worldctl --bin census
node jobs/r11c3-drought-tail/measure_arms.mjs
node jobs/r11c3-drought-tail/compare_arms.mjs

# 读数
node jobs/r11c3-drought-tail/measure_seasonality.mjs
```

## 8. 回滚

删除 `dry_run` 跟踪与 `dry_to_wet_per_mille`，把 `rain_on_planet` 还原为 R11c2 的二态月度转移；删除 `DRY_RUN_*` 常量与生成器校验；还原 JSON 新字段、`rain_calibration` 新增测试与 `rain_persistence` 的 24 万天/30–36 断言。`tests/population/baseline.json` 未改，无需恢复哈希；生成物可由生成器重跑。
