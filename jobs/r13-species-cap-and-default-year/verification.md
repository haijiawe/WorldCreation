# R13 验证记录

- 批次：`r13-species-cap-and-default-year`
- 日期：2026-11-28
- 结论：**partial**
  - 通过：one-shot 8,640 tick release **24.47 秒**（另一轮 29.14 秒），低于 `<60 秒`；species **1,458→128**；默认年 replay 无分叉。
  - 未通过：12×720 tick 分块保存/归档最终 **8 alive / 20 死**，one-shot 是 **24 alive / 5 死**，见 OPEN-43。
  - 未达成：一年 5/28 死全是探险，远高于粗死亡期望 0.224，见 OPEN-44；debug 8,640 未复测。

## 1. 改了什么

### 1.1 `crates/world-sim/src/session.rs`

`WorldSession::advance` 原来只在**调用结束**裁剪 derived 日志。一次 `advance(8_640)` 期间日志涨到 54,143 条，每 tick 克隆整份状态，是 91.85 秒的主因。改为：

- 在每个本地日边界（`retention_period`，默认 24 tick，至少 `DEFAULT_DAY_LENGTH_TICKS`）裁一次 `DERIVED_KEEP`；
- `replay_to` 在相同世界时间边界执行同一次裁剪；
- trace 的逐 tick 指纹改为**裁剪后的规范状态**；若调用末尾的最终裁剪改变了状态，同步更新最后一条 trace；
- durable 事件仍只在保存时由 `archive_before_save` 搬入档案，日裁剪只丢 derived。

### 1.2 `crates/world-sim/src/systems/nature_life_system.rs`

新增 `MAX_SPECIES_IN_WORLD: u64 = 128`（生命周期名册上限）：

- 每次通路先算 `species_slots = 128 − 当前名册长度`，`birth_budget = min(MAX_BIRTHS_PER_PASS, species_slots)`；
- `birth_budget=0` 时在写 `AddSpecies` 之前 break；
- 名册满时不再 `AddSpecies`、不发 `nature.species.born`；亲代不 `birth_split`，生物量留在亲代，总量守恒；
- 杂交也受同一个 `birth_budget` 约束；
- 127 个物种时只允许 1 个新物种，防止“最后一次通路写两个”越界。

### 1.3 测试

- `crates/world-sim/tests/nature.rs` 新增：
  - `a_full_species_roster_stops_budding_without_creating_mass`：128 个物种时零出生、无 birth 事件、总生物量不变；
  - `the_last_free_species_slot_is_used_by_at_most_one_birth`：127 个物种时恰好 1 个出生、1 条 birth 事件、质量守恒。
- `crates/world-sim/src/session.rs` 新增 `a_long_run_replays_across_daily_retention_boundaries`：2,400 tick 长跑跨过 1,000 条 derived 保留上限，`replay_to(2400)` 逐 tick 无分叉。
- 未新增文件系统/归档相关测试；分块差异靠默认世界实测，见 §4。

## 2. 默认世界实测

环境：Windows / PowerShell 7.6.4，release `worldctl`，`world_seed=1`，`archetype=realistic_earth`，默认 28 人开局。

```powershell
worldctl new --world-dir <temp>\r13-final-world --seed 1 --archetype realistic_earth
worldctl tick --world-dir <temp>\r13-final-world --ticks 8640
worldctl info  --world-dir <temp>\r13-final-world
worldctl replay --world-dir <temp>\r13-final-world --to 8640
```

| 项 | R12 改前 | 只加物种上限 | R13 最终 |
|---|---|---|---|
| 8,640 tick release | 91.85 秒 | 97.35 秒 | **24.47 秒**（另一轮 29.14） |
| species_count | 1,458 | 128 | **128** |
| being / alive | 29 / 24 | 29 / 24 | **29 / 24** |
| event_count | 4,070 | 4,070 | **4,070** |
| payload_len | 550,427 | 472,911 | **472,911** |
| state_hash | `c689145b…` | — | `d3be17a4…` |

- tick 0：28 being / 28 alive / 18 species。
- 最终 `state_hash=d3be17a47dcf40558ef4bd8130e6c200973e41b9f721886bff2e242e238b7b98`；`output_blake3=cd2a6558…`；calendar year 2 day 0。
- `replay --to 8640`：exit 0、`ticks_compared=8640`、`first_divergence=null`、`saves_verified[0].state_hash=d3be17a4…`，与 info 相同；重放墙钟 **50.18 秒**（逐 tick 指纹，另计，不是 tick 目标）。
- **性能归因**：只加 128 上限的 one-shot 是 97.35 秒，反而在 91.85 的噪声内偏慢；真正提速来自会话日裁剪。不能把 128 写成性能主因。

## 3. 死亡归因（纠正 R12）

用 `parse_archive.mjs` 解析 `narrative-archive.bin` v3 的 `caused_by`，避免只看实时窗口：

- 一年 8,640 tick：**5 条 `being.died`，actor 全部 `system:33`（exploration）**，tick 216 / 720 / 816 / 840 / 1008；没有粗死亡、饥饿、战争、疾病、寿终记录。人口率死亡 **0**。
- 420 天 10,080 tick：档案 5 条 + 实时窗口 2 条（tick 9840 / 9984），**7 条全部 `system:33`**。
- 因此 R12 的“4 条探险 + 1 条人口率/其他”推断作废；第 5 条也是探险。**但 5 死 / 28 人 = 178.6‰ 的年死亡比例，远高于瑞士参照粗死亡率 7.93‰**；这不是现实率通过，是探险通道过强，记 OPEN-44。
- 420 天后 22 alive，不是“人口率稳定下降”，是探险还在杀人；不能声称长期稳定。

## 4. 未通过：分块保存/归档改变人口

同一 seed、同一初始世界：

| 跑法 | 最终 alive | 死亡 | species | 总墙钟 |
|---|---|---|---|---|
| one-shot 8,640 | **24** | 5（全 system:33） | 128 | 24.47 秒 |
| 12×720（有上限） | **8** | 20（全 system:33） | 128 | 21.67 秒 |
| 12×720（无上限） | **8** | 20（全 system:33） | 1,458 | 19.48 秒 |

- 分块每段 `tick` 结束都会保存；`archive_before_save` 把较旧的 durable `exploration.*` 搬进档案。
- `DungeonLedger::fold` / `QuestLedger::fold` 只扫 `state.narrative.events` 的实时窗口，看不到档案里的地下城；`is_full()` 变 false，反复发现新地下城，同一个人被反复派去深入，20 条探险死。
- 这不是 R13 两个改动造成的：无物种上限的分块同样是 8 alive / 20 死。R12 的 one-shot 24 alive 也是“日志没被归档”下的读数。
- 修法需要让折叠读档案，或把探索账本持久化进状态（schema），不能在 R13 里静默改；记 **OPEN-43**。**本批不声称分块一致或“默认年完全稳定”。**

## 5. 门禁

全部先设置：

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA 'wc-test-temp'
$env:TEMP = $env:TMP
```

| 命令 | 结果 | 日志 |
|---|---|---|
| `cargo test -p world-sim --test nature` | 11 passed | `nature-test.log` |
| `cargo test -p world-sim --lib session` | 23 passed | `session-test-final.log` |
| `cargo test -p world-sim` | exit 0（日志汇总见下） | `world-sim-test-final.log` |
| `cargo test --all-targets` | exit 0，201 段 / **3,852 passed / 9 ignored** | `all-targets-final.log` |
| `cargo run -p world-golden -- --check` | 234 向量 / 33 世界 | `golden-check.log` |
| `cargo test --manifest-path tests/population/Cargo.toml` | 9 段 / 21 passed，baseline 未移动 | `population-six-arm.log` |
| `cargo fmt --all --check` | exit 0 | `fmt.log` |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0 | `clippy.log` |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | exit 0，violations=0 | `boundary-check.log` |

`world-sim` 全量日志的 37 个 suite 合计 1,193 passed（新增 1 条长程 replay 测试后从 1,192 增到 1,193）。

## 6. 六臂与金样

- `tests/population/baseline.json` **未重钉**：`trade_off 752/0/248`、`trade_on 1000/0/0`、`movement_on 1000/0/0`、`world_live 1000/0/0`、`forage_only 1000/0/0`、`nature_live 1000/0/0` 六臂计数与哈希仍通过。
- `world-golden --check` 234 向量 / 33 世界通过；物种上限与日裁剪都不改生成器输出。
- `SchemaVersion` 仍 25，`CURRENT_GENERATOR_VERSION` 仍 4；无新状态字段。

## 7. D 级

- `CAP-032` / `S6-E5`：仍 **D1**。名册上限是运行期守卫，不是演替/食物网/真实生物多样性；没有真实物种多样性数据，不升 D2。
- `CAP-050` / `S6-E7`：仍 **D2**。性能变快不等于人口率校准；5/28 死全是探险，粗死亡率没有在默认世界被验证。
- `S7-E7`：仍 D1。

## 8. 偏差、未验证、剩余风险

- **未验证**：debug 8,640 tick 墙钟；128 上限对各营养级物种数、捕食事件、粮食/人口的长期影响；`MAX_SPECIES_IN_WORLD` 取 128 还是 256 未做多值对照。
- **未验证**：日裁剪只影响 derived 的假设，只靠默认年 replay 与既有 session 测试覆盖；没有专门的“裁剪前后状态差”逐项对账。
- **偏差**：R13 契约最初把物种上限当主根因；实测只加上限 97.35 秒，主因是会话调用边界，已在契约与文档改正。
- **偏差**：R12 的“1 条人口率/其他”死亡归因被完整档案推翻；一年和 420 天全部是探险死。
- **风险**：OPEN-43 不修，自动保存/分块跑会得到不同人口；OPEN-44 不修，探险死亡压过现实粗死亡率，默认年不是现实人口率。
- **风险**：物种名册上限是 128 个**生命周期记录**，不是“当前存活 128 种”；灭绝物种仍占名额。若未来需要“存活物种上限”，要另立批次。
- **未推送**：本地提交待做。

## 9. 证据文件

- `jobs/r13-species-cap-and-default-year/contract.md`
- `perf-final-8640.txt`（24.47 秒）、`perf-release-8640-prune.txt`（29.14）、`perf-release-8640.txt`（只加物种上限 97.35）
- `info-final-8640.json`、`info-final-10080.json`、`info-final-0.json`
- `replay-final-8640.json`、`perf-final-replay-8640.txt`
- `deaths-final-10080-archive.json`、`deaths-final-10080-live.json`、`deaths-oneshot-cap.json`
- `chunk-timings.csv`、`nocap-chunk-timings.csv`、`perf-release-10080-prune.txt`
- `all-targets-final.log`、`world-sim-test-final.log`、`nature-test.log`、`session-test-final.log`、`population-six-arm.log`、`golden-check.log`、`clippy.log`、`boundary-check.log`、`fmt.log`
- 解析脚本：`parse_archive.mjs`、`collect_kind.mjs`
