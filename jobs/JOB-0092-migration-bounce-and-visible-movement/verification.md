# JOB-0092-migration-bounce-and-visible-movement 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-22
- 对应 contract：`jobs/JOB-0092-migration-bounce-and-visible-movement/contract.md`
- 结论：三件事都落地。① 迁徙不再原路返回：目的地人均食物须 ≥ 2 倍（`MIGRATION_MIN_GAIN`），同一对 region 4 天内不许反向（`MIGRATION_RETURN_COOLDOWN_DAYS`）；参考世界 600 tick 的迁徙 279 → **79**、回流 247 → **12**（89% → 15%），代价是存活 618 → **577**。② JOB-0091 记下的「`nature_live` 两套读数」查清：早先那套 173 是陈旧构建产物，基线参数下六臂逐位可复现，`baseline.json` **无需重钉**。③ 移动第一次有记录：`movement_system` 每 tick 一条 `society.beings_moved` 聚合事件，`GeographyView.flows` 把它与迁徙折成 30 tick 窗口内的 region 对，世界地图画成带箭头的虚线。整仓 `just verify` exit 0。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/nature/race.rs` | 新增 `MIGRATION_MIN_GAIN = 2`、`worth_migrating`（i128 交叉相乘比较人均食物）、`MIGRATION_RETURN_COOLDOWN_DAYS = 4`、`moved_into_recently`；两条单测 | 回流根因是人均食物在两边来回摆动，没有滞回 |
| `crates/world-sim/src/systems/nature_life_system.rs` | 每 pass 扫一次迁徙记录；`best_neighbour_with_room` 增加 `recent_migrations` 与 `day` 参数，候选循环先判「值得走」再判「不是刚回来」 | 判据要在挑目的地时用上 |
| `crates/world-sim/src/systems/movement_system.rs` | 写集加 `Narrative`；新增 `EVENT_KIND_MOVES = "society.beings_moved"`、`MAX_FLOWS_PER_EVENT = 8`、`MovedFlow`、`movement_payload` / `read_movement_payload`；每 tick 把 `(from, to) → 人数` 压成一条事件；三条新单测 | 「有人走」第一次要有事件来源 |
| `crates/world-sim/tests/registry_validation.rs` | pinned 冲突表按 `parallel_conflicts()` 重新生成 | 写集变了，`(3,15)` 的 `Narrative` 从 `WriteRead` 变 `WriteWrite`；条数仍 541 |
| `crates/app-api/src/state_view/geography.rs` | `GeographyView.flows` + `RegionFlowRow`；`FLOW_WINDOW_TICKS = 30`、`MAX_FLOWS = 12`；`recent_flows` 把走法与迁徙折成 region 对 | 投影要给地图一个「刚才谁往哪走」 |
| `crates/app-api/src/state_view/mod.rs` | 导出新类型与常量 | 同上 |
| `crates/app-api/tests/state_view.rs` | 新增 `push_event` helper 与三条流动测试 | 窗口边界、同区丢弃、未知端点都要钉 |
| `tools/dev/contracts-gen/src/main.rs` | 登记 `RegionFlowRow`（导出表 + 清单测试） | 不登记就只有引用没有声明，`tsc` 会红 |
| `packages/contracts/src/generated/{bindings,index}.ts` | 重生成 | 只新增 `RegionFlowRow` 与 `GeographyView.flows` |
| `apps/studio/src/map/WorldMap.tsx` | 新增 `flowPairs`：带箭头的虚线、与路线错开 7 个单位、人数 > 1 画角标、图例 | 地图要能看见人往哪走 |
| `apps/studio/src/map/MapSection.tsx` | 把 `geography.flows` 交给 `WorldMap` | 同上 |
| `apps/studio/src/map/map.css` | `.map__flows` / `.map__flow-line` / `.map__flow-arrow` / 角标 / 图例色块 | 同上 |
| `apps/studio/src/map/{WorldMap,MapSection}.test.tsx` | 四条叠线单测 + 一条集成测试；夹具补 `flows: []` | 不补夹具会 `undefined.map` |
| `tests/population/tests/migration.rs` | 新建：`regions_stop_shuttling_the_same_band_back_and_forth`，钉回流上限 60、并要求迁徙非空 | 修完要有门禁 |
| `docs/03`、`docs/05`、`docs/06`、`docs/07`、`docs/11`、`README.md` | 见下 | 惯例 |
| `jobs/JOB-0092-…/{contract,verification}.md` | 新建 | 惯例 |

## 3. 实测证据

### 迁徙回流：修前 / 修后（`realistic_earth` seed 3，600 tick，36 人起步）

| 读数 | 修前 | 只加「值得走」 | 只加回流冷却 | 两个都加（最终） |
|---|---|---|---|---|
| migrations | 279 | 184 | 79 | **79** |
| bounce_within_60_ticks | 247（89%） | 159（86%） | 12（15%） | **12** |
| alive | 618 | 656 | 577 | **577** |

- 只加「值得走」几乎没用（247 → 159）：目的地与原地的人均食物在两次事件之间会变，单看比值不构成滞回。
- 试过「迁徙压力 ≥ 9,000 bp 时绕过冷却」的逃生阀：无条件下 141 / 102、仅在找不到目的地时重试 128 / 87，两种都把回流放回 68%+，已删除，代码里不留死常量。

### 六臂基线：未变（不需要重钉）

| arm | alive / births / deaths | state_hash[:16] | 与 JOB-0091 基线 |
|---|---|---|---|
| trade_off | 695 / 18 / 323 | `1ae44f77…` | 逐位相同 |
| trade_on | 863 / 71 / 208 | `bc8891c5…` | 逐位相同 |
| movement_on | 864 / 74 / 210 | `f76ec671…` | 逐位相同 |
| world_live | 893 / 10 / 117 | `be37e5ed…` | 逐位相同 |
| forage_only | 885 / 37 / 152 | `ca535f83…` | 逐位相同 |
| nature_live | 790 / 18 / 228 | `4d7e181f…` | 逐位相同 |

- 原因：基线参数（`realistic_earth`、seed 1、1000 人、1000 tick、`Spawn::Even`）里整套跑下来**只有 1 次迁徙、0 次回流**，改判据碰不到它。
- JOB-0091 记下的另一套 173 读数：默认 target 连跑两遍 + `CARGO_TARGET_DIR=.tmp/target-population` 跑一遍，三次都与已提交基线一致，**判定为陈旧构建产物**，剩余风险关闭。
- `tests/population/tests/baseline.rs` 的 `two_runs_of_the_same_seed_are_bit_identical` 也仍在每次进程内比两遍 `state_hash`。

### 门禁读数（全部实测）

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo test -p world-sim` | 0 | 各段全 ok，含 `movement_system` 20 passed、`nature::race` 12 passed、`registry_validation` 的 pinned 541 条 |
| `cargo test -p app-api --test state_view` | 0 | **17 passed** |
| `cargo test -p contracts-gen` | 0 | **6 passed**（含类型清单测试） |
| `cd tests/population; cargo test --test migration` | 0 | `regions_stop_shuttling_the_same_band_back_and_forth` 绿，实测 `migrations=79 bounce=12` |
| `cd apps/studio; npx tsc --noEmit` | 0 | 无输出 |
| `cd apps/studio; npx vitest run` | 0 | **79 文件 / 1,166 passed**（JOB-0091 是 1,161，+5） |
| `python tools/dev/ui-class-check.py` | 0 | `OK (865 css classes, 743 jsx tokens, 0 orphans, 0 dead blocks)` |
| `just verify` | 0 | **189 段 / 3,453 passed / 0 failed / 9 ignored**（JOB-0091 是 3,446，+7 = app-api 三条、race 两条、movement 两条）；contracts **27**；studio **79 文件 / 1,166**；python **689 passed in 20.01s**；`kernel-vectors` 44 向量；`world-golden` 234 向量零 diff；`check-generated: OK`；`ui-class-check` 865 类 / 743 token |
| `just test-population` | 0 | baseline **8 passed**（六臂全在带内）、budget 3、coverage 4、`migration` **1 passed**（实测 `migrations=79 bounce=12`）、money 1、stages 2；`test-population: 90.4 s wall, exit 0` |
| `just test-replay` | 0 | `session_persistence` **16 passed**、`worldctl golden` **4 passed** |
| `just test-e2e-rebuild` | 0 | `E2E SMOKE: PASS exe=studio-host.exe ready_in=0.45s … freshness=ok exit=0` |

## 4. 行为覆盖

| 契约条款 | 证据 |
|---|---|
| 目的地人均食物 ≥ 2 倍才值得走 | `a_move_has_to_buy_something`（2,000/10 vs 1,000/10 走；1,500/10 不走；1,200/10 vs 1,000/20 走；900/10 vs 1,000/20 不走；空 region 有食物才走） |
| 4 天内不许原路返回 | `a_region_cannot_send_people_back_the_way_they_came`（同日在窗口内、第 4 天仍在、第 5 天开放、方向性、时间倒退不 panic） |
| 回流上限 | `tests/population/tests/migration.rs`：600 tick 内 < 60，且迁徙非空 |
| 每 tick 一条聚合事件、total 记全部 | `a_tick_of_walking_is_recorded_as_one_aggregate_event` |
| payload 往返 | `a_movement_payload_survives_the_round_trip` |
| 30 tick 窗口、同区丢弃、未知端点丢弃 | `recent_moves_are_folded_into_region_flows` / `movement_outside_the_window_is_not_a_flow` / `a_move_with_an_unknown_endpoint_is_dropped` |
| 地图画带箭头虚线、人数角标、图例 | `WorldMap / 流动叠线` 四条 + `MapSection` 集成一条 |

## 5. 确定性和恢复

- `kernel-vectors` 44 向量零 diff（域层未动）。
- `world-golden` 234 向量零 diff：它只覆盖生成/物化、不跑 tick，本批改动碰不到，**无需重生成**。
- 新增事件 kind 是追加到 `state.narrative.events`，不回写历史；`SchemaVersion` 仍 9，快照格式不变。
- 回滚：`git revert` 单条提交即可，`baseline.json` 未动所以没有读数要跟着回滚。

## 6. 偏差

1. **存活代价**：参考世界 618 → 577（−41）。回流冷却让「隔壁真的很富」也去不了，这是本 job 承认的代价，门禁只钉回流上限、不钉迁徙下限。
2. **只加「值得走」不够**：原计划以为一条比值判据就够，实测只把回流从 247 降到 159，所以补了冷却；契约里写的「2 倍」保留，冷却作为第二道。
3. **世界地图的流动只有一个窗口**：30 tick、最多 12 条，不给累计值、不给时间轴。契约里写的是「先看见」，时间轴留给下一个 job。
4. **`contracts-gen` 需要手工登记**：`ts-rs` 只为被引用的类型渲染声明，`RegionFlowRow` 必须在导出表与清单测试里各登记一次，否则 `tsc` 报「Cannot find name」。

## 7. 未验证与风险

- 迁徙回流门禁只跑一个世界（`realistic_earth` seed 3）。别的 seed / archetype 是否也有 89% 的回流没有测；判据是纯函数，行为上应当一致，但没有仪器化证据。
- 聚合事件让事件日志每 tick 多一条（长期归档体积变大）。已按 tick 聚合而不是按人，最坏 1 条/tick，但没有量过十万 tick 的实际归档大小。
- 地图叠线没有真实宿主截图：`just test-e2e-rebuild` 只验证宿主启动与命令往返，不覆盖画布。视觉效果靠单测与手工核对 CSS。
- 逐人轨迹仍不可重建：聚合事件只留「这一 tick 从 A 到 B 有几个人」，丢了「谁」。要逐人回放得新增逐人事件，代价是事件量。

## 8. 安全与性能

- 无权限面变更、无新依赖、无网络调用。
- 性能：`recent_flows` 每次投影扫最近 30 tick 的事件（事件量按 tick 有界）；`MovedFlow` 排序开销是每 tick 边数的 O(n log n)，n ≤ 地点数。
- `just test-population` 墙钟见 §3。

## 9. 关闭

- 关闭条件：七条验收命令 exit 0、迁徙回流与流动展示都有实测证据、`baseline.json` 不需要动、docs 与 README 已更新、提交与绑定完成。
- 遗留：迁徙回流只在一个世界上取证；地图叠线没有真实宿主截图；逐人轨迹不可重建。

提交 `77409b7`（24 个文件，+1388 / −27（24 files changed, 1388 insertions(+), 27 deletions(-)））
