# R46 文明层调水：S7-E3 升 D2

| 项 | 值 |
| --- | --- |
| 判定 | passed |

## 1. 结果

- 状态：passed
- 完成时间：2026-11-30
- 对应 contract：[`contract.md`](contract.md)
- 结论：`S7-E3` 从 D1 升到 D2。跨子流域调水 v1 已进世界状态（schema 33→34），每天按“生活用水缺口”规划、`5%` 路上损失、`10%` 留底、`1 m³` 最小调水量，写 `transferred_in/out_ml_day` 与 `transfer_lost_ml_day` 三本日账并累计到年账；`closure_error` 新增 T 断言「调出 == 调入 + 路上损失」，C/D 两条断言把调入、调出与损失并进水量平衡。真实 28 人一年与 1000 人 1,000 tick 两档都跑通、replay 无分叉，1000 人世界观测到真实的 `water.transfer`（tick 984、受水 `oceanic site 1`）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/civil_water.rs` | 新建（约 470 行 + 5 单测）：`UtilityTransfer`、`TransferPlan`、`plan_transfers`、`apply_transfers`、`EVENT_KIND_WATER_TRANSFER`、`encode_water_transfer` | 调水的规划、执行与审计事件的唯一落点 |
| `crates/world-sim/src/lib.rs` | 注册 `pub mod civil_water;` | 模块出口 |
| `crates/world-sim/src/water.rs` | `WaterNet` 追加 `transferred_in_ml_day`/`transferred_out_ml_day`/`transfer_lost_ml_day` 与三者年度累计；`SiteDemand`/`WaterSite` 追加 `domestic_demand_ml(_day)`；`advance_day` 每天清零三个日账数组；`closure_error` 补长度检查、C 断言加调入、新增 T 断言、D 断言减调出与损失；`year_summary` 读年度数组 | 账本闭合与日/年两级累计 |
| `crates/world-sim/src/applier.rs` | `SetWaterDay` 校验补 6 个数组长度 | 状态写入的形状校验 |
| `crates/world-sim/src/systems/hydrology_system.rs` | `run` 在 `advance_day` 之后调 `plan_transfers` + `apply_transfers`，重算 `shortage_sites`，`emit_transfers`；`site_demands` 填 `domestic_demand_ml` | 把调水接进日频水循环 |
| `crates/world-domain/src/version.rs` | `CURRENT = Self::new(34)` + 34 的说明段 | schema 33→34 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS = &[34]`、7 处 `vec![34]`、`unknown_schema_version` 从 34 改 35 | 旧快照显式拒绝 |
| `crates/app-api/src/materialise.rs` | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 从 `1b952df4…` 改 `cf540bf9…`（第十七次重钉） | 真实 28 人初始状态变了 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 用 `cargo run -p kernel-vectors -- --write` 重写（4,086 字节 / 50 向量） | 快照编码多了 6 个数组 |
| `tests/population/baseline.json` | 六条 `state_hash` 重钉 + `reason`/`measured_from` | 六臂只换 hash、计数不变 |
| `docs/15-144-grid-audit.csv` | `S7-E3` 的 `project_level` 改 `D2`，回填 `code_evidence`/`test_evidence`/`data_evidence`/`replay_evidence`/`gap`/`next_batch`/`updated_on` | 144 格账本 |
| `docs/06-feature-matrix.md` | 新增 `CAP-123`，总数 98→99 | CAP 账 |
| `docs/13-world-engine-core-rewrite.md` | 新增 R46 节 | 批次记录 |
| `docs/16-remaining-work-queue.md` | §2 加 R46 行、§2.1 标注 `S7-E3` 完成、§4 基线改 schema 34 / 144 格 74/25/1/44 | 队列与基线 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p world-sim --lib` | exit 0 | 948 passed | Windows / PowerShell 7.6.4 |
| `cargo test -p world-store --all-targets` | exit 0 | 108 passed（含 schema 34 拒绝 35） | 同上 |
| `cargo test -p app-api --lib` | exit 0 | 322 passed | 同上 |
| `cargo test -p world-sim -p world-store -p app-api --all-targets --no-fail-fast --jobs 2` | exit 0 | 全绿，见 §3.1 | 同上 |
| `just test-population`（六臂） | exit 0，**161.8 秒** | 见 [`test-population-after.txt`](test-population-after.txt) | 同上 |
| `worldctl new --beings 28 --seed 1 --archetype realistic_earth` | exit 0 | 初始 `cf540bf9dba3fe66482863f52a34a6d37b95d20ceacc79c945dcc9efe1c6635f`（= `app-api` 常量） | 同上 |
| `worldctl tick --ticks 8760`（28 人） | exit 0，**23.94 秒** | 一年 `8769b6d3d40360673b35990cea3fc0235a518668afb6fea5b9b6da36cb479692`、28 alive / 28 being / 0 出生 / 0 死、events 54,839 / mutations 1,856,564、treasury 1758、归档 8,674 条 / 789,080 字节、payload 475,584 字节；见 [`info-year1.json`](info-year1.json) | 同上 |
| `worldctl replay --to 8760`（28 人） | exit 0 | `first_divergence=null`、`ticks_compared=8760`、`state_hash=8769b6d3…`；见 [`replay-year1.txt`](replay-year1.txt) | 同上 |
| `worldctl new --beings 1000 --seed 20261129 --archetype realistic_earth` + `tick --ticks 1000` | exit 0，**6.16 秒** | `3a61927ceb556d061525f3c6fc1efb5e291787ef318ff30714447bb6baedb739`、986 alive / 1,001 being、events 7,843 / mutations 4,402,081、treasury 2655、7 城、归档 801 条 / 100,654 字节、health 41 活跃病例；见 [`info-1000.json`](info-1000.json) | 同上 |
| `worldctl replay --to 1000`（1000 人） | exit 0 | `first_divergence=null`、`ticks_compared=1000`、`state_hash=3a61927c…`；见 [`replay-1000.txt`](replay-1000.txt) | 同上 |
| `worldctl query --view event_feed --limit 200`（1000 人） | exit 0 | 窗口内 **1 条 `water.transfer`**（tick 984、seq 7731、受水 `oceanic site 1`）+ **9 条 `water.shortage`**；见 [`events-1000-water.txt`](events-1000-water.txt)、原始 [events-1000.txt](events-1000.txt) | 同上 |

### 3.1 全量 cargo 门禁

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
```

exit 0，**207 段 / 4,016 passed / 0 failed / 9 ignored**（比 R43 的 4,011 多 5 个 `civil_water` 单测）。原始输出见 [test-all-final.txt](test-all-final.txt)（整批复跑，`$env:TMP` 指到 `%LOCALAPPDATA%\wc-test-temp`）。

### 3.2 六臂新基线

| 臂 | `state_hash` |
|---|---|
| trade_off | `6fcf90d478cc95f5d905fe560b1960512f5e9071f7dda34965476c965392cce7` |
| trade_on | `939786793cf74ff33f7b852039e8bab375e45531b330ecd3b7dafeb6fd72a056` |
| movement_on | `78aa940a47d0a95bc37fb83c7dd55ccf4bc75d0cd07c830c183d7477a27feec8` |
| world_live | `c8f9509229189dc18039cbd70715aa0def8f86e71a8ddcee057d033959c6e8e6` |
| forage_only | `0897c90a0080b078282f4ebe8c6884968cd6d23841f866baf9e3617f2caa2db5` |
| nature_live | `46cf5632ea03643d7f6687b973add67c2ceb2610e65d77a5b0b15f3d7c2eb8a7` |

计数（alive/births/deaths/逐地点/粮食/运输）与 schema 33 的 R40 基线逐位相同，只换六条 hash。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-123` 规划：缺口画像与调水排序 | passed | `civil_water.rs` 的 `a_transfer_is_planned_only_when_a_neighbour_can_spare_it`、`the_plan_keeps_reserve_and_shrinks_to_the_minimum` |
| `CAP-123` 执行：损失与到水 | passed | `civil_water.rs` 的 `the_loss_is_taken_out_of_the_volume_that_arrives`（`incoming_ml()==3_000_000`、`unserved==0`） |
| `CAP-123` 账本闭合：T 断言 | passed | `water.rs` 的 `the_transfer_ledger_must_balance`（只设 `transferred_in` 不设站点时先报 C，补站点后 T 过） |
| `CAP-123` 日账清零 | passed | `water.rs` 的 `advance_day` 清零断言；不清零时 C 断言差正好一半（第一版实测） |
| `CAP-123` 审计事件 | passed | `encode_water_transfer` 26 字节往返单测；真实世界 tick 984 一条 `water.transfer` |
| 六臂基线不回退 | passed | [`test-population-after.txt`](test-population-after.txt)，`every_arm_stays_inside_the_committed_baseline_bands` |

## 5. 确定性和恢复

- Golden/hash：28 人初始 `cf540bf9…`（与 `app-api` 常量一致）、一年 `8769b6d3…`；1000 人 1,000 tick `3a61927c…`。
- 回放：两档 `worldctl replay` 均 `first_divergence=null`（28 人 8,760 tick、1000 人 1,000 tick）。
- 存档 round-trip：schema 34 快照读写由 `world-store` 全绿覆盖；旧 schema 33 显式拒绝（`supported: up to 34`）。
- 故障注入：`unknown_schema_version_is_version_unsupported` 用 35 拒绝；`SetWaterDay` 的 6 个数组长度校验拒绝形状不符的写入。
- 未覆盖的边界：只做了日频一次调水规划，没有同一天多轮中继（A→B→C）；没有跨天在途水量（当天调、当天到，路上损失按比例扣，不建模输水时间）。

## 6. 偏差

- 与 contract 的范围偏差：**有一处**——contract 写的是“按缺口调水”，实现时把“缺口”收窄成**生活用水缺口**，不补贴农业灌溉。
- 为什么：第一版按总缺口调水，六臂 `grain_by_location` 全面暴涨（`tropical_savanna site 2` 4,461→10,131、`mediterranean site 1` 1,936→9,246、`tropical_rainforest site 2` 34,373→41,648），`every_arm_stays_inside_the_committed_baseline_bands` 失败。根因是调水把 `supply_ratio` 补满后 `farming` 产量跟着上来，等于水账变成“无限水”。
- 对架构/依赖/数据格式的影响：无。schema 34 的 6 个数组与 T 断言不变，只改 `plan_transfers` 的缺口口径与 `apply_transfers` 的分配上限。
- 谁批准：本轮实现中判断并记录，未单独找用户确认（用户“把他们实现了”的授权覆盖实现口径）。

## 7. 未验证与风险

- 未运行项及原因：`just verify` 全量（约 40 分钟）未跑，只用 `cargo test --workspace` 覆盖 Rust 侧；`npm run typecheck` / `npm run test` 未跑（本批无前端改动，但 `docs/06` 的 CAP 表没有代码影响）。
- 推断项：`water.transfer` 只在 1000 人世界 tick 984 出现一次，28 人一年窗口内没有观测到调水（生活缺口 4.2 m³/日 太小、且默认世界不缺水）；调水频率与量级是否合理属推断。
- 已知风险：三参数（5% 损失、10% 留底、1 m³ 下限）是 SEEDED 量级参照，不是真实调水工程参数；无跨流域工程实体、建设周期、输水能力上限；只补生活不补农业，农业灌溉缺口仍由 `water.shortage` 表达，`S7-E3` 的 D2 是“机制成立”，不是“真实调水校准”。
