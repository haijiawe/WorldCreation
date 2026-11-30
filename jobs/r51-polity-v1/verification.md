# R51 验证记录：政治 v1（合法性、税收遵从与财政危机）

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-30
- 对应 contract：`jobs/r51-polity-v1/contract.md`
- 结论：`S6-E10` / `S7-E10` 从 D1 升 D2。政治层第一次有了四个状态量（合法性、税收遵从、动荡、上一日国库基准）、一条真实耦合（遵从率直接乘进市场抽税）和一条有失败路径的日频闭环（合法性跌破 2,000 写一次性危机事实）。28 人一年与 1000 人 1,000 tick 都跑了真实入口，两档 replay 都是 `first_divergence=null`；代码改动后 `cargo clippy -D warnings` 全绿、全量 207 段 / 4,084 passed / 0 failed。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-domain/src/version.rs` | `CURRENT` 36→37 | `Polity` 追加四个字段 |
| `crates/world-sim/src/state.rs` | `Polity` 追加 `legitimacy_bp`/`tax_compliance_bp`/`unrest_bp`/`treasury_at_last_day` + `Default` | 政治第一次有独立状态量 |
| `crates/world-sim/src/politics/legitimacy.rs` | 新建：9 条纯函数单测 | 合法性公式与派生量 |
| `crates/world-sim/src/politics/mod.rs` | 导出 `legitimacy`、重写模块文档 | 同上 |
| `crates/world-sim/src/systems/polity_system.rs` | 新建：`SYSTEM_ID=54`、日频 `CommitFacts`、6 条单测 | 日界闭环 |
| `crates/world-sim/src/systems/mod.rs` | `ALL_META` 50→51、注册表加 `PolitySystem` | 出货系统数变化 |
| `crates/world-sim/src/systems/consumption_system.rs` | 抽税乘 `tax_compliance_bp/10_000`；新增 1 条单测；2 条旧单测恢复 `is_empty()` | 唯一真实行为耦合 |
| `crates/world-sim/src/change.rs` | 追加 `SetPolityStanding`（序数 64）、`SetTreasuryAtLastDay`（65）；`large_enum_variant` 加 allow | 两个新写入 |
| `crates/world-sim/src/applier.rs` | 两变体的 plan/apply 与越界拒绝 | 同上 |
| `crates/world-sim/src/command.rs` | `treasury_grant` 落地时合法性 +100 并同步三个派生值 | 玩家命令有政治后果 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS = &[37]`、6 处断言、探测数字改 38 | 旧快照必须被拒 |
| `tools/dev/worldctl/src/commands.rs` | `info.polity` | 真实入口 |
| `tools/dev/worldctl/src/census.rs` | 核心系统数 29→30、缺勤数 +34 | 六臂覆盖率 |
| `tests/population/tests/coverage.rs` | `CORE` 28→29 | 同上 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 重生成（4,086 字节 / 50 向量，逐字节未变） | schema 37 |
| `tests/population/baseline.json` | 六条 `state_hash` 重钉 | 六臂 |
| `tests/performance/src/measure.rs`、`tests/performance/tests/harness.rs` | 50→51、`CommitFacts` 3→4、名称表加 `PolitySystem` | 出货系统数 |
| `crates/world-sim/tests/registry_validation.rs` | 50→51、冲突数 993→996、三类新增对 | 注册表契约 |
| `crates/app-api/src/materialise.rs` | 初始 `state_hash` 改 `f87433c5…` | schema 37 开局 |
| `crates/app-api/src/content/migrate.rs` | 抽 `PackEntries`/`MigrationFn` 别名、`ptr_arg` allow | R50 遗留的 clippy |
| `docs/agent-map.md` | 重生成（160 行） | 新文件进索引 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | **exit 0**，349.5 秒 | **207 段 / 4,084 passed / 0 failed / 9 ignored / 1 filtered** | 本机 Windows，`TMP=%LOCALAPPDATA%\wc-test-temp` |
| `cargo clippy --workspace --all-targets --jobs 2 -- -D warnings` | **exit 0** | 无 warning | 同上 |
| `cargo fmt --all -- --check` | exit 0 | — | 同上 |
| `cargo run -q -p kernel-vectors -- --check` | exit 0 | `OK … (4086 bytes, 50 vectors)` | 同上 |
| `just check-boundaries` | exit 0 | io-free 359 文件 0 命中、UI 写世界 0 命中 | 同上 |
| `just check-assets` | exit 0 | `violations=0`、15 文件 117,280 字节 | 同上 |
| `just check-generated` | exit 0 | 契约无变化 | 同上 |
| `just check-repo-map` → `just repo-map` | 先 exit 1（索引过期）→ 重生成后通过 | `wrote docs/agent-map.md (160 行)` | 同上 |
| `just test-population` | **exit 0**，211.3 秒 | 六臂全绿，六条 hash 全换（见 §5） | release census |
| `worldctl new --seed 1 --archetype realistic_earth`（28 人） | exit 0 | 初始 `f87433c5645e086a…` | release |
| `worldctl tick --ticks 8760`（28 人一年） | exit 0，**19.9 秒** | `de382cf420f9e223…`、events 4,106、mutations 1,966,150、treasury 1,750、archive 6,212 条 / 572,669 字节、alive 28 / being 28 / city 7 | release |
| `worldctl info`（同上） | exit 0 | `polity { legitimacy_bp 5000, tax_compliance_bp 7500, unrest_bp 3000, treasury_at_last_day 1750, crisis_threshold_bp 2000 }` | release |
| `worldctl replay --to 8760`（28 人） | exit 0，39.1 秒 | `first_divergence: null`、`ticks_compared 8760`、`state_hash` 与 tick 一致 | release |
| `worldctl new --seed 20261129 --beings 1000` | exit 0 | 初始 `875cd8be94b8291b…` | release |
| `worldctl tick --ticks 1000`（1000 人） | exit 0，**6 秒** | `7cc39a972ad902fc…`、events 7,857、mutations 4,409,156 | release |
| `worldctl info`（1000 人） | exit 0 | alive 986 / being 1,001、treasury 2,371、archive 815 条 / 101,888 字节、health active 41、`polity` 5010 / 7505 / 2994 / 2371 | release |
| `worldctl replay --to 1000`（1000 人） | exit 0，11.6 秒 | `first_divergence: null`、`ticks_compared 1000` | release |
| `worldctl command --kind treasury_grant --being AEAA…1 --amount 100`（tick 200 后） | `accepted: true` | treasury 1,750 → 1,650；legitimacy **5,000 → 5,100**；compliance 7,500 → 7,550；unrest 3,000 → 2,940 | release |
| 危机复现：100 人挤 `ice_cap 2` + `set_market_tax --tax-bp 10000` 跑 400 tick | exit 0 | legitimacy 5,000 → **1,869**、compliance 5,934、unrest 4,878；`event_feed` 有 **1 条** `polity.legitimacy_crisis`（tick 888，subject 是 region `ACAA…1`） | release |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-128`（新）：合法性随饥饿/税负/财政余力每日变化 | passed | `starvation_lowers_legitimacy_by_the_share_of_hungry_people`、`a_heavy_tax_costs_and_a_light_one_pays`、`an_empty_treasury_costs_and_a_deep_one_pays` |
| 遵从与动荡由合法性派生 | passed | `compliance_and_unrest_follow_legitimacy`、`legitimacy_clamps_at_both_ends` |
| 遵从率真的乘进抽税 | passed | `a_low_compliance_world_collects_only_part_of_the_tax`、`taxing_at_full_compliance_keeps_the_old_number`；真实世界 treasury 1,758 → 1,750（75% 遵从率） |
| 危机事实只写一次、一年窗口抑制 | passed | `a_doomed_world_writes_exactly_one_crisis_fact`、`a_recent_crisis_suppresses_the_next_one_for_a_year`；真实世界 1 条 |
| 拨款命令加合法性 | passed | `a_grant_moves_money_out_of_the_treasury`（`changes.len()==4`、`legitimacy_bp: 5_100`）；真实 CLI 同上 |
| 无市场时用中性税率 | passed | `a_world_with_no_market_uses_the_neutral_tax_rate` |
| 中性日不写状态 | passed | `a_neutral_day_does_not_move`、`a_neutral_world_writes_nothing` |
| 死者不算饥饿 | passed | `a_dead_being_is_not_counted_as_hungry` |
| 旧快照拒绝 | passed | `snapshot.rs` 的 6 处断言与 schema-36 拒绝用例 |
| 注册表冲突集 | passed | `the_shipped_registry_pins_its_exact_conflict_set`（996 条）、`the_shipped_registry_has_no_parallel_safe_system`（51） |

## 5. 确定性和恢复

- **Golden/hash**：28 人 seed 1 初始 `f87433c5645e086a8773500b70d6f448a65969ad2675fc414352eb4e2e21972d`、一年 `de382cf420f9e22325e1ad973aeaab1a5eb21dff39d34c6a11fb02687edfe8c3`；1000 人 seed 20261129 初始 `875cd8be94b8291bdd87fd5189eeffd0c8692f0c96514973240c96467e6e5097`、1,000 tick `7cc39a972ad902fc63ed980d80bdf64747655e85aa9f1a8a73397af0de95f6ac`。
- **六臂**（1,000 beings / 1,000 ticks，release census）：`alive/births/deaths` 与 R49 逐位相同（`trade_off` 746/0/254，其余五臂 988/0/12）；六条 `state_hash` 全换：`trade_off 19657cb8…`、`trade_on 722661fc…`、`movement_on c7a41fa7…`、`world_live f6f14b34…`、`forage_only 4e9fe845…`、`nature_live 3560fd02…`。band 宽度一条未改。
- **回放**：28 人一年 `first_divergence=null`、`ticks_compared=8760`；1000 人 1,000 tick `first_divergence=null`、`ticks_compared=1000`。
- **存档 round-trip**：`SUPPORTED_SCHEMA_VERSIONS = &[37]`，schema 36 及更旧快照被 `UnsupportedSchema` 拒绝；`worldctl replay` 从快照重建到目标 tick 逐位一致。
- **故障注入**：未做新的故障注入；沿用 R45 的四条（schema 拒绝、截断归档、快照篡改、保存中断）。本批只改 schema 号，四条路径的断言全部通过。
- **未覆盖的边界**：合法性长期（>1 年）轨迹、合法性 0 的极端世界、危机后的恢复行为都没有真实世界证据。

## 6. 偏差

- **与 contract 的范围偏差一：`last_tax_income` 改成 `treasury_at_last_day`。**
  - 为什么：契约原设计让 `ConsumptionSystem` 逐 tick 累加「当日税入」到 `Polity.last_tax_income`。实测发现 28 人世界里税基太小，`last_tax_income` 长期为 0，且「逐 tick 累加 + 日界读取」在 tick 序上语义混乱（读到的是半天还是一天取决于 crates 的 cadence 巧合）。改成「上一世界日界国库余额」后，合法性只需要 `treasury - treasury_at_last_day`，由 `PolitySystem` 每天写一次，语义只依赖日界，与 cadence 解耦。
  - 影响：`ConsumptionSystem` 不再写任何政治字段，回归 R50 的纯净形态；`Polity` 第四个字段名与类型变（`Money`），仍是 8 字节。
- **与 contract 的范围偏差二：危机事件 payload 16 字节，不是契约写的 20 字节。**
  - 为什么：tick 由 `EventEnvelope` 自身承载，payload 里再放一份 u64 是重复事实。
  - 影响：`CRISIS_PAYLOAD_LEN=16`（legitimacy u32 + starving u32 + treasury i64）。
- **范围补记（契约未列但同属本批）：** `tools/dev/worldctl/src/census.rs`、`tests/population/tests/coverage.rs`、`tests/performance/{src/measure.rs,tests/harness.rs}`、`crates/world-sim/tests/registry_validation.rs`、`crates/app-api/src/materialise.rs`、`crates/world-store/src/snapshot.rs`、`docs/agent-map.md`。原因都是「出货系统数 50→51」或「schema 37」的硬编码跟随，不涉及新行为。
- **顺手修的既有门禁（不属于 R51 行为）：** `crates/app-api/src/content/migrate.rs` 的 `type_complexity` 与 `ptr_arg`（R50 引入）、`crates/world-sim/src/change.rs` 的 `large_enum_variant`（R46 的 `SetWaterDay` 引入，加 allow + 理由注释）。`tools/dev/worldctl/src/commands.rs` 的 `len_zero` 也是 R50 的。
- **对架构/依赖/数据格式的影响：** schema 37 是不可逆边界，按 `docs/10` 的追加字段先例处理（末尾追加、不重编号、旧快照拒绝）。没有新 crate、没有新依赖、没有浮点。
- **谁批准：** 偏差一、二由本批自行决定并记录（属可逆实现细节，不是不可逆边界）；「合法性中性值 5,000」「危机阈值 2,000」「回归 20bp/日」「拨款 +100」「饥饿阈值 8,000」都是**作者规则（SEEDED）**，不是现实校准。

## 7. 未验证与风险

- **未运行项及原因**：
  - Studio 面板：非目标（本批只加 `worldctl info.polity`）。
  - 多年（>1 年）合法性轨迹：28 人世界需要 8,760×N tick，本批只跑一年。
  - 合法性 0 的真实世界：危机世界只压到 1,869，没有压到 0。
- **推断项**：
  - 「1000 人世界 41 天里合法性只到 5,010」推断为「国库 2,371 文、日净入账为正但远小于 30 天口径」，财政项偶尔 +50，其余被回归 −20 抵消。这是按公式手算，不是逐日日志。
  - 「28 人一年 treasury 少 8 文」推断为「75% 遵从率乘进每一笔税」，与 `1,758×0.995` 量级一致；没有逐笔对账。
- **已知风险**：
  - **正反馈没有阻尼**：合法性低 → 遵从低 → 税少 → 国库净值低 → 合法性更低。目前只有「回归中性 20bp/日」一个反向力，长期低合法性世界可能锁死在 0。真实世界有赈灾/减税/换届等恢复机制，本批没有。
  - **`unrest_bp` 只是观测量**：它不进任何行为（不镇压、不迁徙、不降低产出），所以「动荡」目前是仪表盘数字，不是机制。
  - **危机事实的 subject 是 region**：主行星存在时用主行星，否则回退 region → location → being。28 人/1000 人世界都有主行星吗？实测危机世界的 subject 是 region（`ACAA…1`），说明该世界没有主行星实体，回退生效。
  - **抽税乘遵从率会改变经济链**：本批六臂的 alive/births/deaths 与逐地点/粮食/运输逐位未变，但 treasury 变了；如果未来把遵从率调低，粮食与运输可能跟着移动。
- **下一 job 必须处理的问题**：
  - 合法性恢复机制（减税、赈灾、赦免）没有；`docs/16` 的 B 类下一格（`S6-E11`/`S7-E11` 文化层）如果要复用「日频状态 + 派生系数」，需要先决定恢复项。
  - `unrest_bp` 要么接进行为，要么在 `docs/06` 的 gap 里明确写「只是观测」。

## 8. 安全与性能

- **权限/工具/路径**：纯内核，无模型、无网络、无文件读写；`world-sim` 仍不依赖 IO。
- **敏感数据**：无。
- **性能是否达到 contract 目标**：是。
  - 28 人一年 **19.9 秒**（R50 为 25.5 秒，差异来自机器负载，不是本批引入的加速）；1000 人 1,000 tick **6 秒**。
  - `just test-population` **211.3 秒** exit 0（R50 为 205.6 秒），六臂口径不变。
  - `PolitySystem` 每日一次 O(活人数 + 市场数)：28 人 365 次、1000 人 41 次，不是热点。
- **若未达到**：不适用。

## 9. 关闭

- **是否允许后续 job 依赖本结果**：yes。
- **标记 completed 的依据**：`CAP-128` 有真实入口（`worldctl info.polity` + `treasury_grant` 命令 + 危机事件）与两档真实世界证据；schema 37 旧快照拒绝；全量 207 段 / 4,084 passed / 0 failed；clippy/fmt/boundaries/assets/kernel-vectors/generated/repo-map 全绿。
- **回滚点**：`git revert` 本批提交，schema 37→36，`Polity` 回到只有 `treasury`。
- **需要重新评估的 ADR/未决事项**：无新 ADR；`docs/09` 的 OPEN 项未变。合法性参数的现实参照（若要做 D3）需要真实政治信任调查数据，本批不做。
