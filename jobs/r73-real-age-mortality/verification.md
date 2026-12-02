# R73 验证 — 默认自然死亡切回真实年龄别路径

> 状态：passed（E7a 仍 D2，不升 D3）  
> 契约：`contract.md`  
> 基线：R72 `73e1cc0` / `3773899`，schema 38，generator 4。

## 1. 结论

R73 把 `AgingSystem::new()` 的默认自然死亡从 R18 的四柱命理寿元切回 UN WPP 2024 瑞士 22 段年龄别表；命理寿元保留为 `AgingSystem::with_fate_lifespan()` 的显式模式，固定率仍只给测试/诊断。`SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志格式、`DeathCause` 编码与 `Life` 字段均未改。

直接后果：

- 默认世界不再产生 `DeathCause::Fate`；年龄别抽中写 `Natural`，98 岁硬上限仍写 `OldAge`。
- 0 岁不抽年龄别表，继续由 R29 `Infant` 通道负责；1 岁及以上按年龄别表抽签。
- 低年龄年率折日从百万分改成十亿分，5–9 岁 137/十亿/日、10–14 岁 178、20–24 岁 726，不再被整数截断为 0。

**D3 判定：不升。** 3 年 × 16 世界矩阵的六个硬门禁粗带中，5 个的 95% Poisson 区间含 1；`85+` 是 16 vs 26.32、比值 0.608、区间 0.347–0.987，不含 1。按契约“六组全含 1”才算通过，E7a 仍是 D2，144 格分布不变（D1 63 / D2 36 / D3 1 / N/A 44）。

## 2. 实现

| 文件 | 改动 |
|---|---|
| `crates/world-sim/src/aging.rs` | 新增 `daily_death_chance_per_billion`（年率 × 1,000 ÷ 天数、四舍五入、夹十亿分）；保留 `daily_death_chance_per_million` 但注明它对低年龄会截断；年龄别表说明改到 R73 默认路径；新增 `low_age_daily_rates_are_not_truncated_to_zero`。 |
| `crates/world-sim/src/systems/aging_system.rs` | `AgingSystem` 增加 `fate_lifespan: bool`；`new()` 默认年龄别表；新增 `with_fate_lifespan()`；`with_maternal_and_infant_chance` 默认年龄别表；`uses_age_specific_mortality()` 改为真实判断；日抽签按十亿分粒度，年龄用已登记的 `age_days` 现算；命理路径只在显式模式重写 `lifespan_days`；单测改为显式命理/默认硬上限/结构断言。 |
| `crates/world-sim/tests/demography_calibration.rs` | 默认断言改为 `!uses_fate_lifespan && uses_age_specific_mortality`；低年龄日概率改测十亿分；文档注记 R73。 |
| `crates/world-sim/CALIBRATION.md` | §3.4 表与 R12/R15/R18 叙述改到 R73；新增 R73 矩阵读数。 |

没有改 `world-domain`、`world-store`、`app-api` DTO、Studio、内容包字段或 `WorldRules`。因此“现实地球 / 奇幻世界”的按原型分流本批**没有**做；R73 只把默认世界切到现实表，命理模式只能由 Rust 构造器显式选择。未来若要内容包可选，需要另开 schema/规则批次。

## 3. 测试

- `cargo test -p world-sim --lib aging -- --test-threads=1`：47 passed（含新增低年龄粒度测试）。
- `cargo test -p world-sim --test demography_calibration -- --test-threads=1`：10 passed。
- 全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`：**207 段 / 4,163 passed / 9 ignored / 1 filtered / 0 failed，exit 0**（`test-all.txt`、`test-all-summary.txt`）。

## 4. 三年多 seed 矩阵

原计划 10 年 × 16 世界；本机 4 并发下保存锁/杀毒扫描把墙钟拖得不可接受，改为 **3 年 × 16 世界**：`TARGET_TICKS=26_280`、`CHUNK_TICKS=8_760`、`CONCURRENCY=4`。4 个已跑满 26,280 tick 的 28 人世界复用，其余续跑，不删除目录。臂名仍叫 `small-10y` / `thousand-10y`（沿用 R71 目录命名），实际 tick 是 3 年；以 `matrix.json` 的 `target_ticks` 为准。

| 臂 | seed | alive | 出生 | 死亡 | 暴露人年 | 自然死亡 | hash 前 8 |
|---|---:|---:|---:|---:|---:|---:|---|
| small-10y | 1 | 28 | 0 | 0 | 84.00 | 0 | `4ebb00fc` |
| small-10y | 2 | 28 | 0 | 0 | 84.00 | 0 | `c0a28bf8` |
| small-10y | 3 | 27 | 0 | 1 | 83.33 | 1 | `f884748e` |
| small-10y | 4 | 27 | 0 | 1 | 81.74 | 1 | `7956df87` |
| small-10y | 5 | 26 | 0 | 2 | 81.61 | 2 | `4d911edc` |
| small-10y | 6 | 29 | 1 | 0 | 86.16 | 0 | `df37a023` |
| small-10y | 7 | 27 | 0 | 1 | 83.20 | 1 | `a0ee2f02` |
| small-10y | 8 | 28 | 0 | 0 | 84.00 | 0 | `51ef9cbe` |
| thousand-10y | 1 | 1,018 | 30 | 12 | 3,026.75 | 12 | `c6999b2f` |
| thousand-10y | 2 | 1,025 | 36 | 11 | 3,034.68 | 11 | `26cf228a` |
| thousand-10y | 3 | 1,026 | 38 | 12 | 3,042.28 | 12 | `38f2ec9f` |
| thousand-10y | 4 | 1,009 | 24 | 15 | 3,009.06 | 15 | `d2a1f5ac` |
| thousand-10y | 5 | 1,008 | 26 | 18 | 3,008.27 | 18 | `80c1f092` |
| thousand-10y | 6 | 957 | 36 | 79 | 3,021.67 | 18 | `1f333f48` |
| thousand-10y | 7 | 797 | 19 | 222 | 2,702.63 | 12 | `23afbe05` |
| thousand-10y | 8 | 1,013 | 24 | 11 | 3,017.28 | 11 | `16018d4b` |

合并读数：

| 指标 | 值 |
|---|---:|
| 暴露人年 | 24,530.66 |
| 出生 | 234 |
| 全因死亡 | 385 |
| CBR | 9.53‰ |
| 全因 CDR | 15.69‰ |
| 自然死亡 | 114 |
| 自然 CDR | 4.64‰ |
| War | 271 |
| Disease | 4 |
| Fate | 0 |
| 未知原因 / 缺年龄 | 0 / 0 |

自然死亡年龄带：0–4 0、5–39 3、40–64 16、65–74 24、75–84 55、85+ 16。18 带中 45–49 6 例、60–64 2、65–69 9、70–74 15、75–79 19、80–84 36、85+ 16。5–39 不再是 0，说明年龄别表已在年轻段生效。逐世界 `period.births == being_count - starting_beings` 与 `period.deaths == starting_beings + births - alive` 全部对账，`birth_tick_inferred=0`、`death_tick_missing=0`。

## 5. 瑞士 2024 对照

参照与 R72 相同：UN WPP 2024 瑞士 2024 年龄别率，经 PopulationPyramid.net 读出，22 段合并到 18 个 5 岁带。直接标准化期望自然死亡 **131.99**，实测 **114**，**SMR 0.864（95% 0.712–1.038）**。

| 粗带 | 实测 | 期望 | 比值 | 95% 区间 | 含 1 |
|---|---:|---:|---:|---:|---|
| 0–4 | 0 | 1.02 | 0 | 0–3.617 | 是 |
| 5–39 | 3 | 3.24 | 0.926 | 0.186–2.705 | 是 |
| 40–64 | 16 | 11.86 | 1.349 | 0.771–2.191 | 是 |
| 65–74 | 24 | 21.57 | 1.113 | 0.713–1.656 | 是 |
| 75–84 | 55 | 67.98 | 0.809 | 0.609–1.053 | 是 |
| 85+ | 16 | 26.32 | 0.608 | 0.347–0.987 | **否** |

`85+` 未过门禁，所以按契约 E7a **不能升 D3**。85+ 暴露只有 183.64 人年、世界 85+ 多为 85–89 岁，而瑞士 85+ 合并率含 90–99/100+ 的高率；98 岁硬上限也切掉了 100+。这是组内年龄构成与合并带口径问题，不是表没接上；但既有门禁是 18 带合并值，不能事后改口径。E7a 维持 D2，需在验证文档中写清“5/6 粗带通过、85+ 因组内构成/98 上限偏低”。

18 个年龄带的暴露、实测自然死亡、自然死亡率、瑞士参照与比值见 `age-bands.csv` / `summary.md` §3；粗带表见 `broad-bands.csv`。

## 6. 回放

`replay.mjs` 对两臂 seed 1 跑 `worldctl replay --to 26280`，从 tick 17,520 的保存重放最后 8,760 tick：

| 臂 | `first_divergence` | 终点 `state_hash` | 比较 tick | 耗时 |
|---|---|---:|---:|---:|
| `small-10y` seed 1 | `null` | `4ebb00fc512542ba742cd28307f9a765ebbaee4f05e77a4dfa0fec17f9188809` | 8,760 | 221.97 秒 |
| `thousand-10y` seed 1 | `null` | `c6999b2f75b85006bf186102b5549682e99d71a2c95b0293201e4372efbfa68a` | 8,760 | 465.54 秒 |

两臂均 `ok=true`。这是“最后 8,760 tick 一致”，不是从创世重放 26,280 tick。

## 7. 门禁

| 门禁 | 结果 |
|---|---|
| 全量测试 | 207 段 / **4,163 passed** / 9 ignored / 1 filtered / 0 failed，exit 0 |
| `just test-population` | **171.4 秒 exit 0**（六臂按新默认死亡路径重钉） |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0（`clippy.txt`） |
| `cargo clippy --manifest-path tests/population/Cargo.toml --all-targets -- -D warnings` | 0（`clippy-population.txt`） |
| `cargo fmt --all -- --check` | 0（`fmt-check-after.txt`） |
| `just check-generated` / `check-boundaries` / `check-repo-map` / `check-assets` | 0 / 0 / 0 / 0 |
| `git diff --check` | 0 |
| 144 格审计 | **16 PASS / 0 FAIL**，分布 D1 63 / D2 36 / D3 1 / N/A 44 |

六臂重钉的读数是：`trade_off` 752 alive / 0 出生 / 248 死亡，hash `2f635b64…`；`trade_on`、`movement_on`、`world_live`、`forage_only`、`nature_live` 均 1,000 / 0 / 0，hash 分别为 `451ccda4…`、`7971228f…`、`2ffa4fb1…`、`1ab40180…`、`263cd83d…`。旧基线的五臂 988 / 0 / 12 来自 R18 命理寿元在寿元到点时集中收口；1,000 tick 只有约 42 个世界日，年龄别表对 1,000 人的自然死亡期望不到 1 人，0 死亡是合理结果，不是 aging 逻辑失效。`trade_off` 的 248 条仍是饥饿死亡，全部落在六个冷区地点（`frontier_share_percent=50` 仍成立）。band 宽度一条未改，只把锚点移到这次运行产生的位置。

## 8. 边界

- 3 年矩阵不是 10 年矩阵；R71 的 10 年命理基线仍是历史对照，不能把 R73 的 3 年读数与 R71 的 10 年读数逐位比较。
- 矩阵臂名仍叫 `small-10y` / `thousand-10y`（沿用 R71 目录与脚本命名），实际 tick 是 26,280；文档与 `matrix.json` 的 `target_ticks` 为准。
- 回放只覆盖最近 8,760 tick（17,520 → 26,280），不是从创世重放 26,280 tick。
- 瑞士表是 2024 年一国男女合计，不是本世界人口的生命表；年龄结构内生，SMR 是直接标准化，不是“世界人口等于瑞士”。
- 0–4 的参照率含婴儿，世界侧 0 岁由 Infant 通道、1–4 由年龄别表；口径不完全同源，0–4 只作粗带参考。
- 85+ 未过门禁是真实的 D3 阻塞，不把“组内构成解释”当作已经通过。若要升格，需用户裁定接受“合并带口径不适用”并改用更细的 85–89/90–94/95–99/100+ 带，或补更长时间让 90+ 样本足够；不能在当前批次事后改门禁。
- 旧快照若已存 R18 命理 `lifespan_days`，新默认代码不会重写它；新世界从 98 岁硬上限开始。没有 schema 迁移，旧世界的“命理寿数”会保留到该人到期。
- “现实地球 / 奇幻世界”的按原型分流未做；本批只改默认路径，命理模式只能由 Rust 构造器显式选择。
