# R75 验收：E7e 健康账本、观察率与年龄别 CFR

> 状态：passed（2026-12-01）  
> 契约：[`contract.md`](contract.md)  
> 主证据：[`health-summary.md`](health-summary.md)、[`health-aggregate.json`](health-aggregate.json)、[`health-bands.csv`](health-bands.csv)

## 1. 结论

R75 只补只读健康账本：把 `seir.exposed`、`seir.recovered`、`seir.died`、`being.born` 与 `being.death_cause` 摊成累计分母，按 CDC 2016–17 五档年龄表输出观察 CFR，并给出观察 MMR/NMR。没有改 schema、快照、归档、命令日志、SEIR 动力学或默认世界。

**`S6-E7e` 按契约 §4 的预注册门禁升 D3**：当前默认 16 个十年世界合计 80,904.98 暴露人年、6,526 次感染、8 个 SEIR 病死、710 个出生、2 个婴儿死亡；观察发病率 80.660/1,000/年（CDC 90.4303，偏差 −10.8%），总 CFR 12 bp（95% 5.278–24.156，含 CDC 13.083），NMR 2.810/1,000（95% 0.316–10.170，含 UN IGME 2.4），唯一可判定的 65+ 年龄档 78 bp（95% 33.738–154.399，含 CDC 90）。孕产妇死亡为 0，MMR 记“未观测”，不参与 D3。

整格 `S6-E7` 仍 D2：E7b 命理寿命、E7c 性别与祖德、E7d 婚姻与家庭仍是作者规则；144 格整格分布不变，只有 `docs/15` 的 `subcells` 把 `E7e` 从 D2 改为 D3。

## 2. 代码与语义

改 `crates/app-api/src/state_view/health.rs`：

- `HealthView` 追加 `infections`、`recoveries`、`seir_deaths`、`births`、`case_fatality_bp`、`maternal_mortality_per_100_000_x100`、`infant_mortality_per_1000_x100`、`pending_disease_deaths`、`age_bands`、`age_missing_infections`、`age_missing_deaths`、`open_cases`。
- 新增 `HealthAgeBand { label, infections, deaths, case_fatality_bp }`，标签固定 `0-4`、`5-17`、`18-49`、`50-64`、`65+`，与 `world_sim::health::case_fatality_bp_for_age` 同边界。
- 账本扫描只走一次 `state.narrative.folded_events()`，匹配 `seir.exposed`、`seir.recovered`、`seir.died`、`being.born`、`being.death_cause`；坏 payload 不计入任何死亡类。
- 年龄归带优先读 `BirthRecord.birth_day`，`age_days = event_day - birth_day`，负出生日保留、下溢按 0；缺台账回退 `Life.age_days - (current_tick - event_tick)/day_length_ticks`；两者都没有才记 `age_missing_*`，不塞进 0 岁。
- 观察率全用 `u64` 整数乘除，无浮点：CFR `*10_000/den`，MMR `*10_000_000/den`（每 10 万 ×100），NMR `*100_000/den`（每千 ×100）。
- `open_cases` 是仍开着的 E+I 总数，包含已因 War/Fate 等非 SEIR 原因死亡、但 SEIR 尚未收口的人；`active_cases` 只数仍活着的 E+I。账本闭合式因此用 `open_cases`，不能用 `active_cases`。

不改 `SchemaVersion` 38、`GeneratorVersion` 4、`WorldState`/`Health` 字段、`DeathCause` 编码、`seir_system.rs` 的引入率/传播率/潜伏/传染/免疫/治疗折减/每日上限、`AgingSystem` 22 段死亡表。

### 2.1 定向测试

命令：

```text
cargo test -p app-api state_view::health -- --test-threads=1
```

结果：**8 passed / 0 failed / 366 filtered**；新增 `open_cases_include_cases_closed_by_a_non_seir_death` 覆盖“病例已因非 SEIR 原因死亡但 SEIR 未收口”的分支，另有账本计数、CFR/MMR/NMR 分母、CDC 五档边界、缺失年龄不猜、坏 payload 不计入等用例。日志 [`test-health.txt`](test-health.txt)。

## 3. 十年矩阵

脚本 [`run-matrix.mjs`](run-matrix.mjs) 新建两臂：

- `small-10y`：28 人 × 10 年 × seed 1–8；
- `thousand-10y`：1,000 人 × 10 年 × seed 1–8；
- 每世界 87,600 tick，按 8,760 tick 一段推进，目录 `.tmp/r75/`。

最终 [`matrix.json`](matrix.json) 有 16 行。注意：运行中的脚本加载的是旧 `ok` 判定（用 `active_cases`，会把有 `open_cases` 的世界标 false），所以 `matrix.json.ok=9`；聚合脚本 [`aggregate-health.mjs`](aggregate-health.mjs) 不依赖 `row.ok`，按 `row.health && periodOf(row)` 收满 16 行并逐行复核账本。逐世界读数见 [`worlds.csv`](worlds.csv)，事件/人年合计见 [`health-aggregate.json`](health-aggregate.json)。

两臂合计：

| 指标 | small-10y | thousand-10y | 合计 |
|---|---:|---:|---:|
| 世界数 | 8 | 8 | 16 |
| 暴露人年 | 2,174.60 | 78,730.38 | 80,904.98 |
| 感染 | 308 | 6,218 | 6,526 |
| 康复 | 308 | 6,076 | 6,384 |
| SEIR 病死 | 0 | 8 | 8 |
| 出生 | 6 | 704 | 710 |
| 已收口疾病死亡 | 0 | 8 | 8 |
| 婴儿死亡 | 0 | 2 | 2 |
| 孕产妇死亡 | 0 | 0 | 0 |
| 结束时 active / open | 0 / 0 | 125 / 134 | 125 / 134 |
| 观察发病率 /1,000/年 | — | — | **80.660** |
| 观察 CFR bp | — | — | **12** |
| 观察 NMR /1,000 | — | — | **2.810** |

逐世界账本：

| 臂 | seed | 感染 | 康复 | SEIR 病死 | 出生 | 婴儿死 | open | state_hash 前 8 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| small | 1 | 26 | 26 | 0 | 1 | 0 | 0 | `7259f21f` |
| small | 2 | 43 | 43 | 0 | 0 | 0 | 0 | `e94fd935` |
| small | 3 | 36 | 36 | 0 | 0 | 0 | 0 | `fb4dddf4` |
| small | 4 | 34 | 34 | 0 | 3 | 0 | 0 | `d8241f19` |
| small | 5 | 46 | 46 | 0 | 0 | 0 | 0 | `de749e0a` |
| small | 6 | 48 | 48 | 0 | 2 | 0 | 0 | `7da27d76` |
| small | 7 | 24 | 24 | 0 | 0 | 0 | 0 | `d77d381f` |
| small | 8 | 51 | 51 | 0 | 0 | 0 | 0 | `ba34b773` |
| thousand | 1 | 437 | 433 | 2 | 91 | 0 | 2 | `602ffffd` |
| thousand | 2 | 422 | 420 | 1 | 89 | 1 | 1 | `64225f92` |
| thousand | 3 | 512 | 510 | 1 | 97 | 0 | 1 | `3cdf0fea` |
| thousand | 4 | 610 | 609 | 0 | 88 | 1 | 1 | `1722fcca` |
| thousand | 5 | 302 | 298 | 2 | 87 | 0 | 2 | `369e9457` |
| thousand | 6 | 343 | 341 | 1 | 85 | 0 | 1 | `63d5393c` |
| thousand | 7 | 1,122 | 1,120 | 1 | 72 | 0 | 1 | `3fdb3a34` |
| thousand | 8 | 2,470 | 2,345 | 0 | 95 | 0 | 125 | `d3b5d5dd` |

`thousand-10y seed=8` 是明显的一次大爆发（2,470 感染、125 个仍在开的病例），其余千人世界 302–1,122 感染；合计发病率仍落在 CDC ±15% 内，但 D3 是分布级校准，不声称每个 seed 都同率。

## 4. 观察率与门禁

| 门禁 | 结果 | 证据 |
|---|---|---|
| 账本闭合 | PASS | 16/16 `infections - recoveries - seir_deaths == open_cases`；`active_cases <= open_cases`；`seir_deaths >= disease_deaths`；`pending_disease_deaths=0 <= 8`；`births == period.births`；`age_missing_*=0` |
| 样本量 | PASS | 6,526 感染 ≥ 1,000；8 SEIR 病死 ≥ 5；710 出生 ≥ 500；2 婴儿死 ≥ 1 |
| 发病率 | PASS | 80.660 vs CDC 90.4303，偏差 **−10.8%**，在 ±15% 内 |
| 总 CFR | PASS | 12 bp，95% Byar **5.2783–24.1559 bp**，含 CDC 13.0829 bp |
| 年龄别 CFR | PASS | 只有 65+ 档可判定；8/1,021 = 78 bp，95% **33.738–154.399 bp**，含 CDC 90 bp |
| NMR | PASS | 2/710 = 2.810/1,000，95% **0.316–10.170/1,000**，含 UN IGME 2.4 |
| MMR | 未观测 | 孕产妇死亡 0；不参与 D3 |
| 回放 | PASS | 两臂 seed 1 `first_divergence=null`、账本逐位相同，见 §5 |

发病率、CFR、NMR 的 95% 区间按 Byar 近似；分母是合计事件/人年，不是各世界率的算术平均。聚合脚本输出 [`health-aggregate.json`](health-aggregate.json)、[`health-bands.csv`](health-bands.csv)、[`health-summary.md`](health-summary.md)。

### 4.1 年龄别

| 档 | 感染 | SEIR 病死 | 观察 bp | CDC bp | 期望死亡 | 95% bp | 可判定 | 含 CDC |
|---|---:|---:|---:|---:|---:|---|---|---|
| 0-4 | 375 | 0 | 0 | 1 | 0.0375 | 0–98.373 | 否 | — |
| 5-17 | 919 | 0 | 0 | 1 | 0.0919 | 0–40.142 | 否 | — |
| 18-49 | 3,412 | 0 | 0 | 1 | 0.3412 | 0–10.812 | 否 | — |
| 50-64 | 799 | 0 | 0 | 5 | 0.3995 | 0–46.170 | 否 | — |
| 65+ | 1,021 | 8 | 78 | 90 | 9.189 | 33.738–154.399 | 是 | 是 |

五档感染合计 6,526、病死合计 8，与总账本对账一致。0–64 四档的期望死亡都 <5，按预注册门禁只报告、不判定；不能把“观察 0”写成通过。

## 5. 回放

两臂 seed 1 分别运行：

```text
worldctl replay --world-dir <dir> --to 87600
```

都从 tick 78,840 的保存重放最后 8,760 tick，不是从创世重放 87,600 tick：

| 臂 | baseline | ticks_compared | first_divergence | 终点 state_hash | 回放后账本 |
|---|---:|---:|---|---|---|
| small-10y | 78,840 | 8,760 | null | `7259f21f68e6fd87c8cf26c5eb6d4ca7bbda0acc4fe701ee6b292bd76536c40b` | 与回放前逐位相同 |
| thousand-10y | 78,840 | 8,760 | null | `602ffffd4c7e5764435015eee0833ca4e5f6e91b7ac58cfd3728263e83e9eaae` | 与回放前逐位相同 |

原始结果 [`replay.json`](replay.json)、[`replay.txt`](replay.txt)。`replay.mjs` 串行跑两臂，small 230.67 秒、thousand 641.18 秒；`first_divergence` 的 `null` 是 `worldctl replay` 成功输出，脚本曾把 null 显示成 `unparsed`，已修正显示表达式并把已生成证据改写为 null，`ok=true` 与哈希比较未受影响。

## 6. 全量门禁

2026-12-01 实跑，日志在本目录：

| 门禁 | 结果 | 日志 |
|---|---|---|
| 全量测试 | PASS（207 段 / **4,169 passed / 0 failed / 9 ignored / 1 filtered**，复跑 exit 0；首跑 [`test-all.txt`](test-all.txt)，带退出码复跑 [`test-all-final.txt`](test-all-final.txt)） | [`test-all-final.txt`](test-all-final.txt) |
| clippy `-- -D warnings` | PASS（17.35 秒） | [`clippy.txt`](clippy.txt) |
| `cargo fmt --all` | PASS | [`fmt-final.txt`](fmt-final.txt) |
| 六臂 `just test-population` | PASS（314.0 秒 exit 0；六条 `state_hash` 与 R74 逐位相同：`2f635b64` / `451ccda4` / `7971228f` / `2ffa4fb1` / `1ab40180` / `263cd83d`） | [`test-population.txt`](test-population.txt) |
| 144 格审计 | PASS 16 / FAIL 0；整格分布仍 `{"D1":63,"D2":36,"D3":1,"N/A":44}` | [`grid-audit.txt`](grid-audit.txt) |
| `just world-golden` | PASS（234 向量 / 33 archetype/seed 世界） | [`world-golden.txt`](world-golden.txt) |
| `just check-generated` | PASS | [`check-generated.txt`](check-generated.txt) |

六臂逐条（全部与 R74 逐位相同，证明 `HealthView` 只读、没有进入 `state_hash`）：

- `trade_off`：`2f635b64ad882324cb3864b3d927ffa8f92aacacecde55ef7dfbb331bd567eef`（752 alive / 248 deaths）
- `trade_on`：`451ccda4110452f0c1cc6d064a71c74ddd1257e7f69f6fe696cce4c2e28a3266`
- `movement_on`：`7971228fe3ea3e16c908f9dbea4f6057c4e4708c7482630e35f8c0ce49558cc7`
- `world_live`：`2ffa4fb1a8adf260f36405a702ca681a01f8930e09f8f3ee5ffff0d034d40775`
- `forage_only`：`1ab40180723899eba080da9f3319caafbeea4f0d713d3d11b37b8f6af27bb749`
- `nature_live`：`263cd83d77dd06a2f12a83d0ea79306e25c97070ae05791ed7008d214565c7b1`

## 7. 诚实边界

- **D3 覆盖**：合计发病率、总 CFR、NMR 与唯一可判定的 65+ 年龄档。0–64 岁四档、MMR、真实接触网络、无症状比例、治疗折减与外部引入率仍是 gap，不在 D3 内。
- **不是逐日复现**：发病率是分布级校准；模拟把一次 `seir.exposed` 当一例有症状病例，CDC 29,220,522 是同口径有症状估计，不声称美国/瑞士逐年的同口径时间序列。
- **旧世界只作临时核对**：实现阶段曾用 R71 的 16 个十年旧默认世界做字段/口径核对（6,764 感染 / 5 SEIR 病死），只用于确认 `open_cases` 与分母语义；R71 是 R73 前旧默认（Fate 598 / War 334），不作为最终 D3 证据。最终判定全部用当前默认的 `.tmp/r75` 16 个世界。
- **`matrix.json.ok=9`**：旧脚本的 `ok` 用 `active_cases` 判定，不能作为世界失败证据；`aggregate-health.mjs` 按 `health` 与 `period` 收 16 行并重新校验账本，逐行 `ledger_ok=true`。
- **单世界异质性**：`thousand-10y seed=8` 一次爆发占合计感染的 37.8%、全部 125 个 active 病例；合计门禁过，但不能据此声称每个 seed 的发病率都稳定在 CDC 附近。
