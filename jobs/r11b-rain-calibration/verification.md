# r11b-rain-calibration 验收：默认日雨按 Alptal 48 年日序列重标

- 状态：done
- 日期：2026-11-28
- 契约：`jobs/r11b-rain-calibration/contract.md`
- 判定：**D2，不判 D3**。日雨只对齐「年均总量 + 湿润日频率」，没有逐日回放，也没有极端尾 / 湿干持续。

## 1. 已实测

### 1.1 先红后绿

`crates/world-sim/tests/rain_calibration.rs` 先写，旧常数下跑：

```text
cargo test -p world-sim --test rain_calibration
EXIT 1
default_rain_parameters_reproduce_the_alptal_mean_and_wet_fraction 在
MAX_DAILY_RAIN_UM 上失败：40,000 ≠ 21,000
```

改常数后：

```text
cargo test -p world-sim --test rain_calibration
EXIT 0
running 3 tests
test daily_stats_are_the_48_complete_alptal_years ... ok
test default_rain_parameters_reproduce_the_alptal_mean_and_wet_fraction ... ok
test the_tail_is_a_recorded_d2_gap_not_a_claim ... ok
test result: ok. 3 passed; 0 failed; 0 ignored
```

### 1.2 数据与参数

`crates/world-sim/tests/data/alptal_daily_stats.json` 由 `jobs/r11b-rain-calibration/derive_daily_stats.py --write` 生成，源数据是只读的 `docs/design/world-engine-20261124/data/real/alptal_met.xlsx`。脚本运行需要 pandas/openpyxl（本机装在 `%LOCALAPPDATA%\wc-test-temp\pandas`，只用于派生，不进入仓库依赖）；Node 不解析 XLSX，这一处是 `AGENTS.md` §4.2「优先 Node」的例外。

- 48 个完整年、1978–2025、17,521 天。
- 湿润日 9,898 天、比例 **0.564922**；干旱日 7,623 天。
- 年均降水 **2,297.73 mm**（1,777.3–2,934.7）。
- 湿润日均 **11.1428 mm**（中位 6.42、P90 28.4754、P99 59.903、最大 160.356）。
- 连续干旱：均值 3.0 天、P90 6 天、最大 36 天。

由数据反解：

- `MAX_DAILY_RAIN_UM = (2 × 11.1428 − 1).round() = 21_000` μm。
- `RAIN_CHANCE_PER_MILLE = round(2,297.73 / (365 × 11) × 1000) = 572`。
- 模型年雨 **2,296.58 mm**（−0.05%）、湿润日 **57.2%**（+0.71 个百分点）、湿润日均 11 mm。

### 1.3 代码落点

- `crates/world-sim/src/systems/hydrology_system.rs:55-71`：`RAIN_CHANCE_PER_MILLE` 350 → 572，`MAX_DAILY_RAIN_UM` 40,000 → 21,000；注释写明来源与 D2 边界。
- `crates/world-sim/src/water.rs:130-135`：把「35% 抓阄」的旧注释改为 572‰；逻辑未动。
- `crates/world-sim/CALIBRATION.md`：新增 §1.6（默认日雨）与 §2 的 R11b 读数；§1.3 取水许可 8,000 → 13,699。
- `tests/population/baseline.json`：六条 `state_hash` 与 `grain_by_location` 重钉；`tolerance` 与各臂 `bands` 一个数未改；`job` 改为 `r11b-rain-calibration`，`reason` 追加本批说明。

### 1.4 六臂人口基线

```text
cargo test --manifest-path tests/population/Cargo.toml
EXIT 0
21 passed; 0 failed
```

六臂逐字段比对（HEAD 基线 vs 本批实测）：

| 臂 | 旧哈希前 8 | 新哈希前 8 | 粮食位移点数 | 最大单点位移 |
|---|---|---|---|---|
| trade_off | c8f06398 | 0fa28a91 | 2 | 30 g（continental_dry site 2） |
| trade_on | 7acf0da1 | 89f9df4f | 1 | 3 g（tropical_rainforest site 1） |
| movement_on | 54f1a1b0 | 4ce52c44 | 5 | 24 g（tropical_savanna site 1） |
| world_live | fb0f1dd1 | 6a727600 | 3 | 8 g（tropical_rainforest site 1） |
| forage_only | 50bdf50c | ba99b124 | 1 | 19 g（tropical_rainforest site 1） |
| nature_live | c922ad3f | f0b66840 | 4 | 10 g（mediterranean site 1） |

- `alive / births / deaths / locations / tick`、`deaths_by_location`、`transport`：**六臂逐位未变**。
- `state_hash`：六条全换（`WorldState.hydro` 的逐格含水量与产流变了）。
- `grain_by_location`：最大单点 −30 g，全部落在原有 `max(5–16%, 40 g)` 带内；21 条 population 测试全过，所以没有靠放宽 band 换绿灯。
- 重钉脚本：`jobs/r11b-rain-calibration/measure_arms.mjs`、`rebaseline.mjs`；原始读数在 `jobs/r11b-rain-calibration/measured/*.json`。

### 1.5 水账签名变化

`cargo test -p world-sim --lib a_full_year_says_how_often -- --nocapture`：

```text
R5b 年度实测（365 天）：
零产流 158 天（43%）、喝饱 0 天、部分供给 365 天、一滴没有 0 天、
平均满足率 8215 bp、water.shortage 365 条、
单日收成 17600…98563 g（合计 24077530 g）
```

对照 R8 的「零产流 238 天、喝饱 365 天、部分供给 0 天、满足率 10,000 bp、收成合计 820,800 g」：

- 降雨频率提高后，产流几乎天天有，**取水许可 13,699 m³/日 成为天天约束**，所以「喝饱 0 天、部分供给 365 天」。
- 这满足了 R8 那条「默认场景出不来部分供给」的判据；同时把 OPEN-34 推到台前：按 Alptal 年雨 2,297.73 mm、产流系数 0.735，10 km² 的物理日均约 46,300 m³/日，许可只占约 29.6%。
- **没有改许可**。这是业务约束，不是本批的实测结论。

### 1.6 其他门禁

```text
cargo test -p world-hydro
EXIT 0
9 + 19 + 3 = 31 passed; 0 failed

cargo run -p world-golden -- --check
EXIT 0
ok: tests/world-golden/golden/world-golden.txt matches the generator
(234 vectors, 33 archetype/seed worlds)

cargo test --all-targets
EXIT 0
198 test segments; 3,830 passed; 0 failed; 9 ignored

cargo clippy -p world-sim --tests -- -D warnings
EXIT 0

cargo fmt --all --check
EXIT 0

node jobs/grid-audit-v2/verify-grid-audit.mjs
EXIT 0
PASS 15 / FAIL 0；D1 81 / D2 19 / D3 0 / N/A 44

node jobs/docs-r8-r10-sync/check-docs-sync.mjs
EXIT 0
PASS 12 / FAIL 0

python -m ruff check --no-cache jobs/r11b-rain-calibration/derive_daily_stats.py
EXIT 0
All checks passed!

git diff --check
EXIT 0
```

`just verify` 没有完整 exit 0：本机 `python -m ruff` 在 `.ruff_cache` 初始化处被拒绝访问（环境问题，`--no-cache` 可通过）；`pytest` 与 `pnpm` 需临时垫片。全仓 cargo 段、population、golden、grid、docs-sync 已按上表实测。

## 2. 推断

- 六臂计数逐位不变，说明这次改雨只改变「水从哪里来、什么时候来」，没有跨过生育 / 死亡 / 迁徙的门槛；粮食锚点的移动方向与「雨天更多、单日雨更小、许可天天卡住」一致。
- 取水许可从「约等于物理日均」变成「约 29.6% 物理日均」，是 OPEN-34 需要重新裁决的核心事实；不一定是 bug，但不能再按 R6 的「许可没有约束力」来引用。
- `calibration_digest` 不覆盖 `world-sim` 的雨参数，所以同 seed 的旧世界不会被 `worldctl explain` 因雨参数变化而拒绝；这是参数包覆盖缺口，不是本批能修的。

## 3. 未验证

- **没有逐日回放**：没有拿 Alptal 的真实日序列逐日驱动 `hydrology_system` 并比对水量；当前只验证了统计量。
- **没有极端尾**：真实 P99 59.9 mm、最大 160.4 mm；模型上限 21 mm，尾部被截平。测试只把差距钉住，没有建模。
- **没有湿干持续**：真实平均连旱 3 天、最大 36 天；模型逐日独立，连续干旱尾部对不上。
- **没有季节分布**：真实月湿润比例 0.48–0.68、5–8 月最湿；模型全年同一概率。
- **没有改取水许可 / 库容锚点**：OPEN-34 仍未裁决。
- **没有把雨参数纳入 `calibration_digest`**：旧世界不会被自动拒绝。
- `just verify` 未完整 exit 0，原因见 §1.6；没有把它说成代码全绿。

## 4. 偏差

- 契约原列 `docs/06-feature-matrix.md` 未写入 owned paths，实际改了 CAP-031 一行补证据；已回填契约。
- 契约原列只写 `docs/15` 的 S6-E3，实际只改 S6-E3（原计划写 S5-E3/S6-E3，S5-E3 是生成器气候层，R11b 不动它）；属缩小范围，不是扩大。
- 对 `jobs/r3-alptal-calibration-readback/contract.md` 与 `verification.md` 只在末尾追加「R11b 后记」，纠正「10,220 mm / 4.45 倍」的错误口径，不改原文事实与判定；已回填契约。
- `crates/world-sim/CALIBRATION.md` 的 §2 旧读数保留，新增 R11b 行并在正文说明「R8 的部分供给 0 天是库容太大、R11b 的部分供给 365 天是许可约束」，避免把两个 0/365 混为一谈。

## 5. 剩余风险

- 真实日雨尾部与持续性未建模，第一世界的水文仍不是 D3；对外只能说「年均总量与湿润日频率已按 Alptal 校准」。
- 取水许可 13,699 m³/日 在 R11b 后天天约束，可能让农业、人口与价格对许可参数过度敏感；OPEN-34 需要产品裁决。
- 雨参数不在 `calibration_digest`，旧快照不会被自动拒绝；若以后把参数塞进摘要，会移动所有世界的哈希，需单独一批。
- `world-hydro` 的 80 mm 暴雨情景与 `world-sim` 的 21 mm 日雨上限仍是两个入口；文档已写清，但代码里没有类型层面的强制，未来可能再被混读。
- 数据源更新时 `alptal_daily_stats.json` 会漂移，需要重跑派生脚本并重新反解参数；本批没有做自动 `--check`。

## 6. 回滚

1. 还原 `crates/world-sim/src/systems/hydrology_system.rs` 的两个常数与注释。
2. 还原 `crates/world-sim/src/water.rs` 的注释。
3. 删除 `crates/world-sim/tests/rain_calibration.rs` 与 `crates/world-sim/tests/data/alptal_daily_stats.json`。
4. 用 `git checkout HEAD -- tests/population/baseline.json` 恢复六条哈希与粮食锚点（本批没有改 band）。
5. 还原 `crates/world-sim/CALIBRATION.md`、`docs/06`、`docs/09`、`docs/11`、`docs/13`、`docs/14`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md` 的对应段落。
6. 不需要回滚 `world-hydro`：本批没有改它。

## 7. R11c1 后记（2026-11-28）

R11b 的算术在本批被发现有一处实现错位，原文保留，不能当作当前代码的读数：

- §1.2 的「模型年雨 2,296.58 mm、湿润日均 11 mm」是按「1..=21 mm 的整毫米均匀」算的；R11b 代码当时用 `world-rng` 的 `i64_in(1, 21_001)`，作用在微米上，实际是 `1..=21_000 µm`，均值 10.5 mm。按独立模型算，年雨约 2,192 mm，不是 2,296.58；R11c1 先以 Markov 实现（仍是微米区间）跑 48,000 天，实测 2,160.2 mm，才定位到这一处。
- R11c1 已把雨量改成「按整毫米抽再乘 1,000」，并由 `crates/world-sim/tests/rain_persistence.rs` 的湿润日均断言钉住。因此 R11b 的年雨公式现在与实际采样一致；但 Markov 稳态湿日比例是 56.43%，不是 R11b 的 57.2%，当前模型年雨是 2,265.7 mm（−1.3%），不是 2,296.58 mm。
- R11b 的水账签名是历史读数：零产流 158 天（43%）、满足率 8,215 bp、收成合计 24,077,530 g。R11c1 换成 Markov 后为 162 天（44%）、8,203 bp、24,044,981 g，见 `jobs/r11c-rain-persistence/verification.md`。
- R11b 的「没有湿干持续」缺口已由 R11c1 补上；极端尾（P99 59.9 / 最大 160.4 mm）、季节分布与 36 天长旱尾仍未做，D 级不变。
