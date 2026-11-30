# r11c-rain-persistence 验收：默认日雨湿干持续（R11c1）

- 状态：done
- 日期：2026-11-28
- 契约：`jobs/r11c-rain-persistence/contract.md`
- 判定：**D2，不判 D3**。只把湿日比例、平均连旱、平均湿段与相邻日转移对齐到 Alptal；极端尾、36 天长旱尾与季节分布没有进来。

## 1. 已实测

### 1.1 先红后绿

`crates/world-sim/tests/rain_persistence.rs` 先写，R11b 的独立抓阄实现下跑：

```text
cargo test -p world-sim --test rain_persistence
EXIT 101
the_chain_reproduces_the_wet_dry_run_lengths 失败：
平均连旱 1.76 天，实测 3.0 天
```

改成 256 天分块 Markov 后，第一次 10,000 天跑出的湿日比例是 55.02%，低于 56.49%−1pp；把窗口加长到 48,000 天后稳定在 56.43%。最终：

```text
cargo test -p world-sim --test rain_persistence
EXIT 0
running 3 tests
test the_markov_parameters_are_the_alptal_transitions ... ok
test the_chain_reproduces_the_wet_dry_run_lengths ... ok
test the_same_day_is_bit_identical_and_block_edges_do_not_panic ... ok
test result: ok. 3 passed; 0 failed; 0 ignored
```

### 1.2 数据与参数

`crates/world-sim/tests/data/alptal_daily_stats.json` 由 `jobs/r11b-rain-calibration/derive_daily_stats.py --write` 重新派生，新增：

- `consecutive_wet_days`：均值 3.9、P90 8、最大 30；
- `consecutive_dry_days`：均值 3、P90 6、最大 36；
- `transitions_per_mille`：`wet_to_wet=743`、`dry_to_wet=333`、`wet_to_dry=257`、`dry_to_dry=667`。

源数据仍是只读的 `docs/design/world-engine-20261124/data/real/alptal_met.xlsx`；48 个完整年、1978–2025、17,521 天。脚本运行用 pandas/openpyxl（本机临时环境），Node 不解析 XLSX，这是 `AGENTS.md` §4.2「优先 Node」的例外；脚本第一次跑因循环变量 `wet` 覆盖同名 DataFrame 报 `TypeError`，已把循环变量改名 `is_wet`，重跑成功。

代码参数：

- `WEATHER_BLOCK_DAYS = 256`（`crates/world-sim/src/systems/hydrology_system.rs:90`）；
- `WET_TO_WET_PER_MILLE = 743`（同文件 `:93`）；
- `DRY_TO_WET_PER_MILLE = 333`（同文件 `:96`）；
- 块首仍用 `RAIN_CHANCE_PER_MILLE = 572`；
- 雨量按整毫米抽 `1..=21 mm` 再乘 1,000 换算成微米（`MAX_DAILY_RAIN_MM`），不再在 `1..=21_000 µm` 上直接均匀抽。

### 1.3 48,000 天统计

`rain_on` 逐日重算，窗口 48,000 天：

| 指标 | 模型 | Alptal 实测 | 判据 |
|---|---|---|---|
| 湿日比例 | 56.43% | 56.49% | ±1pp |
| 平均连旱 | 2.99 天 | 3.0 天 | ±0.3 天 |
| 平均湿段 | 3.87 天 | 3.9 天 | ±0.3 天 |
| 最大连旱 | 21 天 | 36 天 | ≥15 天（只证明持续性进来了，不证明尾部） |
| 湿润日均 | 11.06 mm | 11.1428 mm | ±0.1 mm |
| 年均雨量 | 2,265.7 mm | 2,297.73 mm | 差 <2%（实际 −1.3%） |

稳态湿润比例由转移概率算得 `333 / (333 + 257) = 0.5643`，与实测 0.564922 差 0.08pp；块首 572‰ 只影响块首，块内由 743/333 推进。

**R11b 的实现错位**：R11b 的反解公式按「1..=21 mm 整毫米均匀」算，均值 11 mm；但代码当时在 `1..=21_000 µm` 上半开区间抽，均值 10.5 mm。独立模型按 10.5 mm 算，年雨约 2,192 mm；R11c1 先用 Markov 实现（仍是微米区间）跑 48,000 天，实测 2,160.2 mm 才定位到；改为整毫米采样后，湿润日均回到 11.06 mm。R11b 的 verification 已追加 §7 后记，不把旧读数当当前值。

### 1.4 六臂人口基线

```text
cargo test --manifest-path tests/population/Cargo.toml
EXIT 0
8 + 3 + 4 + 2 + 1 + 1 + 2 = 21 passed; 0 failed
```

六臂逐字段比对（R11b 基线 vs 本批实测）：

| 臂 | 旧哈希前 8 | 新哈希前 8 | 计数 / 粮食 / 运输 |
|---|---|---|---|
| trade_off | 0fa28a91 | 4c690399 | 逐位未变 |
| trade_on | 89f9df4f | 9c09eb40 | 逐位未变 |
| movement_on | 4ce52c44 | e89013a1 | 逐位未变 |
| world_live | 6a727600 | fb1013ee | 逐位未变 |
| forage_only | ba99b124 | 10444741 | 逐位未变 |
| nature_live | f0b66840 | 551d7c02 | 逐位未变 |

- `alive / births / deaths / locations / tick`、`deaths_by_location`、`grain_by_location`、`transport`：**六臂逐位未变**。
- `state_hash`：六条全换（`WorldState.hydro` 的逐格含水量与产流随天气序列变化）。
- `tolerance` 与各臂 `bands` 一个数未改；只把哈希锚点重钉到本批运行值。
- 重钉脚本：`jobs/r11c-rain-persistence/measure_arms.mjs`、`rebaseline.mjs`；原始读数在 `jobs/r11c-rain-persistence/measured/*.json`。脚本在写基线前逐字段断言「除 state_hash 外全部不变」，不通过就拒绝写。

### 1.5 水账签名

`cargo test -p world-sim --lib a_full_year_says_how_often -- --nocapture`：

```text
R5b 年度实测（365 天）：零产流 162 天（44%）、喝饱 0 天、部分供给 365 天、一滴没有 0 天、
平均满足率 8203 bp、water.shortage 365 条、
单日收成 17600…98563 g（合计 24044981 g）
```

对照 R11b 的「零产流 158 天（43%）、满足率 8,215 bp、收成合计 24,077,530 g」：Markov 链让雨日分布更成段，零产流天数 +4，满足率 −12 bp，收成 −32,549 g；取水许可 13,699 m³/日 仍天天约束。**没有改许可**；这是 OPEN-34 的既有证据，不是本批的裁决。

### 1.6 其他门禁

```text
cargo test --all-targets
EXIT 0
199 test segments; 3,833 passed; 0 failed; 9 ignored

cargo run -p world-golden -- --check
EXIT 0
234 vectors, 33 archetype/seed worlds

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

git diff --check
EXIT 0
```

`just verify` 没有完整 exit 0：本机 `python -m ruff` 在 `.ruff_cache` 初始化处被拒绝访问（环境问题，`--no-cache` 可通过）；pytest 与 pnpm 需临时垫片。全仓 cargo 段、population、golden、grid、docs-sync 已按上表实测。

## 2. 推断

- 六臂计数、粮食、运输逐位不变，说明 Markov 换天气序列只改变了「哪几天有水」，没有跨过生育 / 死亡 / 迁徙 / 粮食锚点的门槛；哈希变化来自 `hydro` 段逐格含水量，符合预期。
- 平均连旱 / 平均湿段与实测几乎重合，说明 743/333 这组整数转移是当前离散模型里最直接的映射；块首 572‰ 与稳态 564‰ 的 8‰ 差被 256 天块长稀释，没有把湿日比例拉出 1pp 带。
- 年雨 −1.3% 不是新参数错误，而是 Markov 稳态 56.43% 比 R11b 的 57.2% 略低；仍在 2% 带内。若以后要求年雨更贴 2,297.73 mm，应调块首或转移，而不是把雨量上限抬到 22 mm。

## 3. 未验证

- **没有逐日回放**：没有拿 Alptal 真实日序列逐日驱动 `hydrology_system` 并比对水量；只验证了统计量与同一日重算。
- **没有 36 天长旱尾**：48,000 天样本最大连旱 21 天，真实 36 天；常数转移概率 + 256 天块边界重置接不住长旱尾部。
- **没有极端尾**：真实 P99 59.9 mm、最大 160.4 mm；模型上限 21 mm，尾部被截平。
- **没有季节分布**：真实月湿润比例 0.48–0.68、5–8 月最湿；模型全年同一组参数。
- **没有改取水许可 / 库容锚点**：OPEN-34 仍未裁决。
- **没有把雨参数纳入 `calibration_digest`**：旧世界不会因 Markov 参数变化被自动拒绝。
- `just verify` 未完整 exit 0，原因见 §1.6；没有把它说成代码全绿。

## 4. 偏差

- 契约原写 10,000 天统计；实际用 48,000 天。原因：256 天分块链的有效样本少，10,000 天湿日比例偏差可到 1.5pp，加长只为压抽样误差；判据（1pp / 0.3 天 / 2%）没有放宽，契约已回填。
- 契约原写「雨量仍用 1..=21 mm 均匀」，实际新增 `MAX_DAILY_RAIN_MM` 整毫米采样，修正 R11b 在微米区间直接抽导致的 10.5 mm 均值错位；这是实现修正，不改变 21 mm 上限口径。R11b verification 追加 §7 后记。
- 新增 `湿润日均 11 mm±0.1` 断言，防止整毫米采样被改回微米区间；这是契约外的新增保护，不是放宽。
- `docs/15` 的 S6-E3 行补了 `hydrology_system.rs:90` 与 `rain_persistence.rs:72` 证据；第一次写漏行号被 grid 校验判红，已补。
- `jobs/r11b-rain-calibration/measured/*.json` 在测量时被本批脚本临时覆盖，已用 `git checkout` 还原；本批读数单独落在 `jobs/r11c-rain-persistence/measured/`，没有污染 R11b 证据包。

## 5. 剩余风险

- 长旱尾被低估：真实 36 天连旱在模型里只到 21 天；农业与水库调度可能低估极端旱情。
- 取水许可 13,699 m³/日 天天约束，农业、人口与价格对许可参数敏感；OPEN-34 需要产品裁决。
- 雨参数不在 `calibration_digest`，旧快照不会因 Markov 参数变化被自动拒绝；若以后塞进摘要，会移动所有世界哈希，需单独一批。
- `MAX_DAILY_RAIN_UM` 仍是均匀上限，R11c2 若换经验分位表，会再次移动所有天气序列与六条哈希。
- 数据源更新时 `alptal_daily_stats.json` 会漂移，需要重跑派生脚本并重新反解参数；本批没有做自动 `--check`。

## 6. 回滚

1. 还原 `crates/world-sim/src/systems/hydrology_system.rs` 的独立抓阄实现与 `MAX_DAILY_RAIN_MM` 采样。
2. 删除 `crates/world-sim/tests/rain_persistence.rs`。
3. 还原 `crates/world-sim/tests/data/alptal_daily_stats.json` 的 `consecutive_wet_days` / `transitions_per_mille` 字段。
4. 用 `git checkout HEAD -- tests/population/baseline.json` 恢复六条哈希（本批没有改 band / 计数 / 粮食）。
5. 还原 `crates/world-sim/CALIBRATION.md`、`docs/06`、`docs/11`、`docs/13`、`docs/14`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md` 的对应段落。
6. 还原 `jobs/r11b-rain-calibration/verification.md` 的 §7 后记与本 job 目录。
