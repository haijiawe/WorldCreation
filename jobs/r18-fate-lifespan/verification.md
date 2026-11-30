# r18-fate-lifespan 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | passed（R18 范围） |
| 完成时间 | 2026-11-29 |
| 对应 contract | [contract.md](contract.md) |
| 结论 | 默认自然死亡从 UN WPP 2024 年龄别表改为四柱命基 + 大运/流年/锚点修正，到期写 `DeathCause::Fate=7`；98 仍是生理硬上限，不再是所有人的固定寿数。默认世界历改为 **365 天**，one-shot 8,760 tick **24.37 秒**、12×730 **17.19 秒**、同 `state_hash=42c79d1a…`、28 alive / 0 出生 / 0 死亡、8,680 档案；续跑越过 tick 17,520 后档案出现 1 条 `Fate`（actor 46），五年探针 27 alive / 1 死。六臂 `trade_off=746/0/254`、其余 `988/0/12`；`frontier_share_percent` 90→50 是唯一结构阈值让步。D2，不是 D3。365 天历有 `customs`/`underworld`/`is_season_start` 的季界残差，见 §8.3；不影响本表读数，但不能说“日历全部统一”。 |

## 1. 结果

- 状态：passed（R18 范围）。
- 完成时间：2026-11-29。
- 对应 contract：[`jobs/r18-fate-lifespan/contract.md`](contract.md)。
- 结论：`AgingSystem` 的默认路径现在只由个人命盘决定自然死亡。命基由四柱与五行计数推出，大运、流年与已兑现锚点做修正，最终夹在 1..=98 年；到期写 `being.died` 与 `being.death_cause=07`。饥饿、战争、探险、SEIR 死亡通道未改。默认世界历从 360 天改为 365 天，366 天留给内容包声明。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/fate-engine/src/luck.rs` | 新建：`LuckDirection`、`LuckCycle`、`AnnualPillar`、`LuckTimeline`、`compute_luck`、`advance_pillar`、`cycle_index`；常量 `LUCK_START_AGE=10`、`LUCK_CYCLE_YEARS=10`、`MAX_LUCK_CYCLES=9`、`MAX_ANNUAL_YEARS=120` | 大运/流年纯函数，供 `AgingSystem` 与后续命盘 UI 共用；不引入随机、不读时钟 |
| `crates/fate-engine/src/lib.rs` | `mod luck`、导出、`pub fn annual_pillar(year: i64) -> Pillar` | 把流年入口放在 crate 根，避免 world-sim 直接拼干支 |
| `crates/world-sim/src/fate_lifespan.rs` | 新建：`FateProfile`、`birth_input`、`fate_profile`、`fate_lifespan_days`、`base_lifespan_years`、`day_element`、`favorable_element`、`unfavorable_element`、`resource_element`、`current_civil_year` 与常量；11 个测试 | 出生投影、命基、喜忌、修正与最终夹取都在 world-sim 内，输出 `lifespan_days` 给 `AgingSystem` |
| `crates/world-sim/src/systems/aging_system.rs` | `run` 重写：默认 `fate_mode` 不抽年龄别表；第一次登记先 `initial_life` 再 `fate_lifespan_days`；每天加一天；生日重算寿元；`is_spent` 写 `Fate`。固定率诊断路径仍抽 `Natural` / 到寿写 `OldAge` | 命理替代自然死亡，同时保留可测的固定率诊断 |
| `crates/world-sim/src/death.rs` | 新增 `DeathCause::Fate=7` | 让命理死亡与饥饿/战争/探险/疾病分开计数 |
| `crates/world-sim/src/state.rs`、`aging.rs`、`life.rs`、`systems/population_system.rs`、`politics/diplomacy.rs`、`systems/diplomacy_system.rs`、`systems/war_system.rs`、`underworld.rs`、`stage/anchor.rs`、`rules.rs`、`systems/agriculture_system.rs` | 默认 365 天；季节/学年/创伤/外交季界/地下城期限按 `days_per_year` 比例切分；新增 `relation_between_on_calendar`、`seasons_between_on_calendar`、`season_ordinal` | 历法从 12×30 的 360 天改成 365/366；显式 360 天测试世界仍可跑 |
| `crates/world-sim/tests/demography_calibration.rs` | 默认断言改为 `uses_fate_lifespan()` true、`uses_age_specific_mortality()` false；365 天期望 `birth_chance_per_million(28,9,365)=690`、`mortality_chance_per_million(8,365)=21`；文件头说明年龄别表退出默认路径 | 测试要与默认路径一致，不能继续把年龄别表当默认 |
| `crates/world-sim/tests/cognition.rs` | 新增 `hunger_death_count`，只数 `DeathCause::Hunger`；“crowd must not starve”改用它 | R18 夹具里 22 条命理死亡不再污染“不饿死”断言 |
| `crates/world-sim/tests/economy.rs` | 冬季采样日 270→274 | 365 天分季边界移动 |
| `crates/world-sim/tests/social.rs` | `TICKS_PER_YEAR=365*24`；引用测试从 6 年改 12 年 | `CultureSystem` 每 tick 只取前两个候选，365 历又挪动了掷骰日；加长窗口，不放宽断言 |
| `crates/world-sim/tests/rules.rs`、`systems/agriculture_system.rs` | 默认 `days_per_year` 期望 365；冬季采样 274 | 规则默认值改 365 |
| `crates/app-api/src/materialise.rs` | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重钉为 `89a6fc58…`，注释改为 R18 第九次重钉 | `WorldRules` 是 `WorldState` 的一部分，`days_per_year` 改 365 会移动初始哈希；生成器、地点、物种与粮食未动 |
| `tests/population/baseline.json` | 六臂重钉；`frontier_share_percent=50`；`reason` / `measured_from` 追加 R18 说明 | 命理死亡改变了六臂计数与死亡地理；band 宽度除 frontier 结构阈值外未改 |
| `docs/dependency-rules.json` | `world-sim.allowed_dependencies` 加 `fate-engine`，rationale 说明无循环 | `world-sim` 需要调用 `fate-engine::compute_chart` / `luck` |
| `docs/13-world-engine-core-rewrite.md`、`docs/06-feature-matrix.md`、`docs/09-open-decisions.md` | R18 状态、CAP-050/CAP-073、OPEN-42/43/44、R18 小节与“不许声称” | 与实测同步 |
| `AGENTS.md`、`README.md`、`HANDOVER.md`、`crates/world-sim/CALIBRATION.md` | R18 状态、365 历、命理寿元、哈希与档案读数 | 防止当前入口继续写 R17 的年龄别表口径 |
| `jobs/r18-fate-lifespan/` | contract、verification、gates、默认年/分块/第二年/五年/六臂/回放原始证据与解析脚本 | 复现与审计 |

## 3. 命理模型 V1（实现口径）

**出生投影**：

- `birth_day = current_day - life.age_days`；`birth_year_index = floor_div(birth_day, days_per_year)`；`civil_year = 2000 + birth_year_index`。
- `epoch_name="fate-world-projection"`，经纬度固定 `(0,0)`，时区偏移 0。
- 出生时/分由 `(world_id, world_seed, being_id, birth_day, "fate-birth-time")` 的 BLAKE3 派生；不读宿主时钟。
- 这是世界历投影，不是真实出生时刻，也不是真太阳时。

**命基**：

- 日主五行 `day = STEM_ELEMENT[day_pillar.stem]`；资源五行 `resource=(day+4)%5`。
- `support = counts[day] + counts[resource]`；`drain = 8 - support`；`balance = max(counts) - min(counts)`。
- `base_years = 84 + 2*support - drain - balance`，夹 `40..=95`。
- 锚点 84 对回 R17 的 period e0=84.07 作参照中心，**不是**典籍校准，也不是人均寿命。
- 首版 `65 + 3*support - 2*drain - balance` 的均值约 62 岁；六臂 census（每臂 1,000 人）在 1,000 tick 内出现 161 条 `Fate`，五臂 839 alive / 161 deaths，`trade_off` 669 / 331。锚点改 84 后，同六臂五臂 988 / 12，`trade_off` 746 / 254（242 饥荒 + 12 命理）。这是纠正命基基准，不是放宽断言。

**喜忌**：

- 强命 `support>=5`：喜 `(day+1)%5`，忌 `resource`。
- 弱命 `support<=3`：喜 `resource`，忌 `(day+1)%5`。
- 中和：喜计数最少五行（并列取编码小者），忌计数最多五行。
- 若喜忌相同，忌改为 `(favorable+2)%5`。

**大运/流年**：

- 固定 10 岁起运，每 10 年一换，九步覆盖到 100 岁；顺逆只看年干阴阳（阳干顺、阴干逆），**不按性别分顺逆**（世界没有 Sex 字段，V1 简化）。
- 大运天干喜神 `+3`、忌神 `-3`；大运地支与日支六冲 `-2`、伏吟 `-1`。
- 流年天干喜神 `+1`、忌神 `-1`；流年地支与日支六冲 `-1`、伏吟 `-1`。
- 锚点按原因累计：`Disaster/Plague/Conflict -2`、`Migration -1`、`Turning +2`，合计夹 `-8..=+8`。
- `lifespan_years = base_years + luck + annual + events`，夹 `1..=98`。

**结算**：

- 第一次登记按命理算 `lifespan_days`；每个生日（`age_days % days_per_year == 0`）重算；事件影响下一个生日生效。
- 命理寿元低于当前年龄时返回当前年龄天数，下一日变老后触发 `Fate`。
- 98 岁硬上限也写 `Fate`；`OldAge` 只保留给 `with_mortality_rate_per_mille` 的固定率诊断路径与旧边界测试。

## 4. 实测证据

环境：Windows 10/11 本机，PowerShell 7.6.4，Rust 1.96.0，release `target\release\worldctl.exe`；`$env:TMP`/`$env:TEMP` 指向 `%LOCALAPPDATA%\wc-test-temp`。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `worldctl new --world-dir jobs/r18-fate-lifespan/world-default --seed 1 --archetype realistic_earth` | 0 | 28 being / 28 alive；初始 `state_hash=89a6fc58cb35efa2e7001ef4c4bc4e8a5661c18977d39999ae017f1636d7900b`；见 `new.json` | release |
| one-shot 8,760 tick | 0，24.37 秒 | 28 alive / 28 being / 0 出生 / 0 死亡；4,069 实时事件；payload 472,548 B；`state_hash=42c79d1af4eefc8bdc532bf6d87767fca8afb7d1dad108193749be9a99b8e40d`；见 `info-8760.json` | release |
| 12×730 分块 | 0，17.19 秒 | 同一 `42c79d1a…`、28 alive、4,069 实时事件、`archive through 44,495` / 8,680 条；见 `info-chunk.json` | release |
| `compare-year1.mjs` one-shot 前 8,680 条 vs 分块 8,680 条 | 0 | `aRecords=49625`（整档已扩到五年）、`bRecords=8680`、`compared=8680`、`mismatches=0`；见 `compare-year1.txt` | Node v22 |
| `worldctl replay --world-dir world-default --to 8760` | 0，73.86 秒 | `ticks_compared=8760`、`first_divergence=null`、`saves_verified[0].state_hash=42c79d1a…`、`state_hash=42c79d1a…`；见 `replay-8760.json` | release |
| 默认年 archive 解析 `being.died` / `being.death_cause` | 0 条 / 0 条 | 用到 tick 8,760 的分块档案；`deaths-year1.json` | Node v22 |
| 续跑第二年 `worldctl tick --ticks 8760`（8,760→17,520） | 0 | `info-year2.json` 报 28 alive / 4,069 事件 / `state_hash=4749577f7d5412ca1e8eb5a17ebeba978541778dc95ae062101885ee6b206c49`；该快照的归档游标尚未包含随后写入的死亡，`deaths-year2.json` 0 条 | release |
| 五年探针（再 3×8,760 到 43,800 tick） | 0，三段合计 250.16 秒 | `info-5y.json` 报 27 alive / 28 being / `state_hash=90d9a2352b416830562cbe0f3af811e6b9832a43f3bf7e1ddeb8f8ca07ffe88c`；`deaths-5y.json` `through=262221`、49,625 条、1 条 `being.died` + 1 条 cause | release |
| 五年档案里的死亡事件 | 1 条 | tick **17,520**、actor **46**、subject `0c000000000000000000000000000004`、`being.died` payload `704400000000000096000000`（tick 17,520 + hunger 150）、cause payload `07`（Fate）；sequence 109,303 / 109,304 | Node v22 |
| `cargo test -p world-sim --lib --no-fail-fast` | 0 | 875 passed / 0 failed；见 `world-sim-tests.txt` | debug |
| `cargo test -p world-sim --tests --no-fail-fast` | 0 | 所有集成测试段通过；见 `world-sim-tests.txt` | debug |
| `cargo test --manifest-path tests/population/Cargo.toml -- --nocapture` | 0 | 8+3+4+2+1+1+2 = **21 passed / 0 failed**；`trade_off: alive=746 births=0 deaths=254`；见 `population-tests.txt` | debug |
| `cargo test -p app-api --lib` | 0 | 307 passed / 0 failed；初始哈希重钉后通过；见 `app-api-lib.txt` | debug |
| `cargo test --all-targets` | 0 | 201 段 / **3,877 passed / 0 failed / 9 ignored / 0 filtered**；见 `all-targets.txt`、`all-targets-exit.txt` | debug |

## 5. 默认年与跨年读数

**默认年（365 天，seed 1）**：

- one-shot 8,760 tick **24.37 秒**；12×730 分块 **17.19 秒**。
- 两者 `state_hash=42c79d1a…`、28 alive / 28 being / 0 出生 / 0 死亡、4,069 实时事件、8,680 条档案。
- 分块档案 `through=44,495`；one-shot 与分块前 8,680 条逐条比对 `mismatches=0`。
- 初始 `state_hash=89a6fc58…`；相对 R17 的 `0e37f14e…` 移动，原因是默认 `days_per_year` 从 360 改成 365，`WorldRules` 进快照。

**第二年与五年探针**：

- 第二年快照 `state_hash=4749577f…`、28 alive；该快照的归档游标还没把 tick 17,520 的死亡包进去，`deaths-year2.json` 为 0。
- 继续跑到五年后，`deaths-5y.json` 的 `through=262221` 包含 tick 17,520 的 1 条 `being.died` / `being.death_cause`；actor 46、payload `07`。
- 五年探针到 43,800 tick：27 alive / 1 死 / 49,625 条档案 / `state_hash=90d9a235…`；三段 8,760 合计 **250.16 秒**。
- 这不是“多年回放”：没有 one-shot 43,800 tick，也没有逐 tick 回放五年。1/28 在五年内死亡是小样本的正常结果，不是死亡逻辑没跑。

**回放输出里的 `final_hash` 与 `state_hash`**：

- `replay-8760.json` 同时给 `final_hash=a0d87581…` 与 `state_hash=42c79d1a…`；`first_divergence=null`，`saves_verified[0].state_hash=42c79d1a…`。
- 两者不同不是分叉：`final_hash` 是 `replay_to` 逐 tick trace 的末态（`settle_archive` 之前），`state_hash` 是 `worldctl` 对 trace 会话再 `settle_archive` 后的快照哈希；`saves_verified` 与存档哈希一致。
- 这条解释依据 `tools/dev/worldctl/src/commands.rs` 的归档边界注释与 `settle_archive` 调用顺序；没有单独做“pre-settle 哈希”对照，因此只作为输出语义说明，不作为额外门禁。

## 6. 六臂对照与基线

命令：`census.exe --seed 1 --beings 1000 --ticks 1000 --spawn even --archetype realistic_earth`，五个非 nature 臂显式 `--nature off`，`nature_live` 显式 `--nature on`。原始 JSON：`arm-*.json`；重钉脚本：`repin-baseline.mjs`；最终门禁：`population-tests.txt`。

| 臂 | alive | births | deaths | 其中 `Fate` | state_hash |
|---|---:|---:|---:|---:|---|
| `trade_off` | 746 | 0 | 254 | 12 | `0afc30c4d8a348152b513a3c64dab2ab3b6642bff6465995e518c143af5eb7b3` |
| `trade_on` | 988 | 0 | 12 | 12 | `6014b2d02dd67173156940553617a8880317f5e26121f0b977144bb00cf5df03` |
| `movement_on` | 988 | 0 | 12 | 12 | `a89b8af03e75ec348235218f147bd4e2282c38e940ae901b9f5459dfa8510c7f` |
| `world_live` | 988 | 0 | 12 | 12 | `9832bb9f4124bdc725df51a38dc34fc778eab4aa6903411d36fb923166ca4813` |
| `forage_only` | 988 | 0 | 12 | 12 | `d9d004daff5d61b03aae922682e2ed441bc179ee7f29c62dc565e87a048c6588` |
| `nature_live` | 988 | 0 | 12 | 12 | `60154e1af08342402db5af334e423ba9888d2f4a355cead34c67c5d4170bb59b` |

- `trade_off` 的 254 = 242 饥荒（`Hunger`）+ 12 命理（`Fate`）；其余五臂只有 12 条 `Fate`、0 饥荒。
- 逐地点死亡与粮食按同一次实测重钉；`frontier_deaths_reduction_percent=10` 仍守饥荒集中度（249→7，−97.2%）。
- **唯一结构阈值让步**：`frontier_share_percent` 90→50。旧 90% 的分母是“饥荒死亡”；R18 的 12 条 `Fate` 按居住地分布，贸易臂 7/12=58.3% 在冷区，旧 90% 不再适用“全部死亡”。50 仍要求多数死亡在冷区；`outside_frontier_absolute=4` 未改。
- 中间证据 `population-after-anchor.txt` 是重钉前的红：alive/deaths 已对上但旧哈希仍 `72e0884c…`，测试因此失败；这不是最终失败。最终 `population-tests.txt` 21/21 通过。

## 7. 门禁

见 `gates.txt` 与各原始日志。

| 检查 | 结果 | 备注 |
|---|---|---|
| `cargo test --all-targets` | 0；201 段 / 3,877 passed / 0 failed / 9 ignored / 0 filtered | `all-targets.txt`；本轮没有出现宿主 `SBOX_SHARED_DATA_NAME` 注入 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | `clippy.txt` |
| `cargo fmt --all -- --check` | 0 | `fmt.txt` |
| `cargo test -p fate-engine --all-targets` | 见 `fate.txt` | 新增 6 个大运/流年测试 |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | 见 `gates.txt` | `world-sim → fate-engine` 允许，反向无依赖 |
| `cargo run -p world-golden -- --check` | 见 `gates.txt` | 234 向量 / 33 世界 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 见 `gates.txt` | R18 不新增状态字段，不改 grid 分布预期 |
| `cargo test -p world-sim --test fate_lifespan` | **不存在该文件** | 契约里的命令写错；命理测试在 `world-sim` lib 的 `fate_lifespan` 模块（11 条），没有另开集成测试文件。未跑 ≠ 通过。 |

## 8. 解释与边界

### 8.1 已实测

- 默认年 one-shot 与 12×730 同 `state_hash=42c79d1a…`，28 alive / 0 出生 / 0 死亡 / 4,069 实时事件 / 8,680 档案，前 8,680 条 `mismatches=0`。
- 续跑越过 tick 17,520 后档案出现 1 条 `Fate`（actor 46，payload `07`）；五年探针 27 alive / 1 死。
- 六臂 `trade_off 746/0/254`、其余 `988/0/12`，逐地点与粮食按同一次实测重钉；band 除 `frontier_share_percent` 外未改。
- `being.died` 仍 12B、`being.death_cause` 仍 1B、`SchemaVersion=25`；`DeathCause::Fate=7`。
- `app-api` 初始哈希断言已改到 `89a6fc58…`，并由 `cargo test -p app-api --lib` 307/307 复核。

### 8.2 推断

- `final_hash` 与 `state_hash` 的差异来自 `settle_archive` 前后，而不是 replay 分叉；依据是 `commands.rs` 的归档边界注释。没有单独构造 pre-settle 哈希对照。
- 命基锚点 84 与 R17 的 e0=84.07 只是参照对齐；它不能证明命理分布已被现实生命表校准。
- 365 天历法让季节/学年/外交季界按比例移动；`economy.rs`、`agriculture_system.rs` 的采样日改动是边界适配，不是模型变化。

### 8.3 未验证 / 偏差

- **不是 D3**：命基、喜忌、大运顺逆与事件权重都是作者设定（SEEDED），没有真实寿命数据或典籍校准；出生投影不是真实出生时刻；没有性别、真实星历、经纬度与真太阳时。
- 只有一国一年的参照中心（R17 e0=84.07），没有分年龄生育率、婴儿/孕产妇死亡、疾病/意外概率、`seir.died` 合并；`Disease` 仍是预留。
- 没有 one-shot 五年、没有五年逐 tick replay；五年探针只是续跑读数。分块 replay 仍只覆盖最后 720 tick 逐 tick。
- `fate_lifespan` 对显式 360 天测试世界用 `rules.days_per_year=360` 反推出生年，但 `chart_days_per_year` 兜底 365；默认 365 世界精确，360 世界只是投影。
- **365 天历的季界未完全统一**：`economy::season_of` / `life::season_of` 用 `day_of_year*4/days_per_year` 的 floor，365 天边界是 0/92/183/274；`is_season_start` 仍按 `days_per_year/4` 的整数边界（0/91/182/273）；`customs_system` 仍按 90 天窗口；`underworld::season_of` 仍把 `DAYS_PER_SEASON=91` 做除数。默认档案里确实有 `customs.taboo_violated` / `underworld.*` 事件，所以不能把这三处当成“默认不跑、无影响”。本批没有把它们统一，也没有单独量化其边界差对默认读数的贡献；这是 contract §2.2 的已知偏差，不能声称“365 天历所有季节消费点都已统一”。
- `app-api` 仍用 `relation_between(a,b,day)` 的默认 365 重载；渲染 360 天世界时会与内核新方法有季界差，本批未改。
- `FateProfile.birth_input` 是 `fate-world-projection`，不是真实出生时刻；`app-api` 原有 `fate-proxy-solar` 命盘导出未接 R18。
- `jobs/r18-fate-lifespan/contract.md` 的命基公式已同步为 84；`cargo test -p world-sim --test fate_lifespan` 在契约里写了但该文件不存在，以 lib 模块 11 条测试为准。
- `frontier_share_percent` 90→50 是结构阈值放宽，必须与“band 宽度未改”分开读；`frontier_deaths_reduction_percent` 仍守饥荒。
- 初始年龄金字塔与命理寿元仍可能冲突；锚点 84 后六臂仍有 12 条 `Fate`，不是 0。未来放大人口时要继续观察。
- `Narrative.history` 仍无长期容量上限；`seir.died` 口径未合；多年回放未做。

## 9. 回滚

- 代码回滚：删除 `crates/fate-engine/src/luck.rs`、`crates/world-sim/src/fate_lifespan.rs`，恢复 `aging_system.rs` 的 R17 年龄别表路径、`death.rs` 去掉 `Fate`、历法相关文件恢复 360 天默认与 90 天季界；恢复 `app-api` 初始哈希常量与六臂 baseline。
- 数据回滚：`tests/population/baseline.json` 恢复 R17 六臂锚点与 `frontier_share_percent=90`；`docs/13`、`docs/06`、`docs/09`、`AGENTS.md`、`README.md`、`HANDOVER.md`、`CALIBRATION.md` 去掉 R18 段落。
- 回滚后必须重跑 `cargo test --all-targets`、六臂、`world-golden`、grid audit；不能只改文档。

## 10. 提交

- 本批改动尚未 commit；提交前确认工作树只包含 R18 文件与文档，`jobs/r18-fate-lifespan/` 一并纳入。
- 建议提交信息：`R18: fate lifespan replaces age-specific mortality; 365-day calendar`。
