# r23-seir-death-ledger 验收

状态：**passed（R23 范围）**。截止 2026-11-29，代码、定向/全量门禁、真实 28 人一年世界、回放与证据文件均已落地；本地提交以 `git log` 为准。

## 1. 本批做了什么

`seir_system` 仍只写 `seir.exposed/infectious/recovered/died/census`，不写 `Being.alive`（R7a 的 facts-only 边界未破）。`AgingSystem` 在日界 `run` 开始时增加 `reconcile_seir_deaths`：

- 扫 `state.narrative.folded_events()`，只看 `event.tick() < cx.tick` 的 `seir.died`；
- 解 `Transition::from_event`，只认 `TransitionKind::Died`；
- subject 必须仍在 `Society.beings` 里且 `alive == true`，且不在本次 `deaths` 列表；
- 调既有 `record_death(..., DeathCause::Disease, ...)`：写 `SetBeingAlive(false)`、`being.died` 12B、`being.death_cause=[6]`；
- 自然/寿终循环跳过 `deaths` 中的人；遗产仍由既有“所有已死且钱包未结”路径处理，本批未改分配规则。

不改 `SchemaVersion`（仍 27）、不改 `seir_system.rs`、不改 `change.rs`/`applier.rs`、不新增系统、不改 RNG/tick、不改 `tests/population/baseline.json`。

## 2. 已实测

### 2.1 定向与全量

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --lib aging` | **36 passed**，0 failed（新增 2 条 R23 测试；原 34 条仍过） |
| `cargo test -p world-sim --lib seir` | **20 passed**，0 failed；`the_system_never_touches_being_alive` 仍过 |
| 全量 `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | exit 0，**201 段 / 3,899 passed / 9 ignored / 1 filtered**（R22 为 3,897，+2） |
| `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings` | exit 0，0 warning |
| `cargo fmt --all --check` | exit 0 |

新增测试：

- `a_seir_death_is_settled_by_aging_on_the_next_day`：`seir.died` at tick 0，`AgingSystem` at tick 24；断言 `SetBeingAlive(false)`、`being.died` 长度 12、`being.death_cause` 为 `Disease(6)`。
- `a_seir_death_is_not_double_counted`：同一 subject 两条 `seir.died`，只写 1 条 alive 翻转、1 条 `being.died`。

### 2.2 真实 28 人世界

- `worldctl new --world-dir jobs/r23-seir-death-ledger/world-28 --seed 20261129 --archetype realistic_earth`：初始 `world_id=421177beb0fec07906f9ee0d66527956`、`state_hash=d1f309c97bf072d2bbad2a215e30d4d4e9b473f9357a99c63b00ed9fbe0171f9`，与 R22 同种子默认世界一致（R23 的 tick 0 状态未变）。
- `worldctl tick --ticks 8760`：`state_hash=8e8aa361d7fc3a0b68b7b7722e5b7a908c2239999e5d25bdbd1dde349344125c`，`tick_summary` 51,764 events / 1,866,402 mutations。
- `world_overview`：28 alive / 28 being / 14 location / `calendar={day_of_year:0,hour:0,minute:0,year:2}`。
- `event_feed` 全分页（`scan-events.mjs`）：**9 页 / 4,102 条保留事件**；`seir.census` 102 条；`seir.exposed` / `seir.infectious` / `seir.recovered` / `seir.died` 均 **0**；`being.died` / `being.death_cause` 均 **0**。
- `narrative-archive.bin`（`scan-archive.mjs`）：**5,599 条归档记录**（`format=3`、`through=37421`）；`seir` 转移 **6 条**——`seir.exposed` 2（tick 0、43）、`seir.infectious` 2（tick 26、48）、`seir.recovered` 2（tick 97、121）、`seir.died` **0**；`being.died` / `being.death_cause` 均 **0**。所以默认一年**确实有 2 例 SEIR 轻症**，但两例都康复，没有疾病死亡；`event_feed` 看不到它们，因为已进入归档，不能用“实时窗口为 0”推断“全年无病例”。
- `worldctl replay --to 8760`：exit 0，`ticks_compared=8760`、`first_divergence=null`、`saves_verified[0].state_hash=8e8aa361…`；日志另报 `final_hash=d240600e…`（重建归档边界后的回放终值），与保存快照的 `state_hash` 不同但 trace 匹配，见 `replay-8760.log`。

### 2.3 其他门禁

| 命令/检查 | 结果 |
|---|---|
| `just generate` + `just check-generated` | exit 0，契约生成无漂移 |
| `just check-boundaries` | 851 files / 28 modules / 25 packages / 0 violations |
| `just check-assets` | 15 JSON / 117,280 bytes / 0 violations |
| `just kernel-vectors` | 50 向量 / 4,086 bytes，`--check` 通过 |
| `just world-golden` | 234 向量 / 33 世界，`--check` 通过 |
| `just check-ui-classes` | 924 CSS / 803 JSX / 0 orphan / 0 dead blocks |
| `just repo-map` + `just check-repo-map` | 158 行，与生成器字节一致 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | PASS 15 / FAIL 0；`project_level={D1:79,D2:21,N/A:44}` |
| `just test-population` | 8 条基线 + budget/coverage/migration/money/movement/stages，exit 0，200.5 秒；六臂 `alive/births/deaths`、逐地点死亡、粮食与运输逐位不变，六条 `state_hash` 全部未动 |

## 3. 推断

- `seir.died` 的 subject 在同一日界被收口后，下一次 `AgingSystem` 遗产结算会把它当作“已死且钱包未结”处理；这是既有代码逻辑，本批没有新增/修改遗产规则，也没有单独构造 SEIR 死者的钱包夹具。该推断不影响“死亡已记入账本”，但“遗产在 SEIR 死亡后的下一次日界结清”未被单独断言。
- `event_feed` 只显示保留窗口内的 4,102 条，`tick_summary` 的 51,764 events 包含已归档部分；因此**实时窗口里没有 `seir` 转移不等于全年没有病例**。R23 提交后的补审用 `scan-archive.mjs` 读了 `narrative-archive.bin`，确认另有 2 例轻症（2 条 exposed、2 条 infectious、2 条 recovered，0 条 died）；默认一年仍无疾病死亡（`alive` 28 / `being.died` 0 / `death_cause` 0）。

## 4. 偏差与未验证

- **一天延迟**：`AgingSystem` 是日界系统，`seir.died` 在 tick t 产生，最早在下一个日界（t 之后的下一个 24 倍数）收口；当日 `PopulationSystem`/需求系统仍可能看到 `alive=true`。本批契约明确不追求同 tick 收口，避免改 SEIR facts-only 边界或新增系统。
- **默认一年有 2 例轻症、0 病死，不是 0 病例**：`narrative-archive.bin` 里 6 条 SEIR 转移是两例轻症（tick 0/43 暴露，tick 26/48 发病，tick 97/121 康复）；没有 `seir.died`，所以收口路径仍只由单元夹具证明。不能把“默认世界无疾病死亡”解释为“疾病死亡路径没跑”，也不能再写“该 seed 未引入病例”。
- **未跑真实桌面 WebView e2e**：本批不改 Studio/TS 契约，UI 门禁沿用 R22；没有新的 UI 行为。
- **未跑 1000 人一年、`census` 诊断、schema 26→27 迁移**：这些与本批代码无关；R23 默认 28 人一年已覆盖真实入口与 replay，1000 人/多年 replay 仍是全局未验证项。
- **未验证 SEIR 死者遗产**：如上，只有既有遗产路径的推断，没有独立断言。
- **未运行完整 `just verify`**：本机 `just setup-check` 仍受 `pnpm` 不在 PATH 阻塞；R23 没有改前端，`corepack pnpm` 的 R22 结果沿用，`just verify` 整链未重跑。

## 5. 回滚

删除 `aging_system.rs` 中的 `reconcile_seir_deaths` 函数与调用，并把自然循环的 `deaths.contains` 守卫去掉即可回到 R22 行为。`seir.died` 事实仍在，回滚后只是重新悬空；无 schema、迁移或数据修复需求。

## 6. 证据文件

- `contract.md`、`design.md`、`gates.txt`
- `test-aging.txt`、`test-seir.txt`、`test-all.txt`、`clippy.txt`、`fmt.txt`
- `new-28.log`、`tick-8760.log`、`replay-8760.log`
- `overview-28.json`、`beings-28.json`、`event-kinds.json`、`scan-events.txt`、`scan-events.mjs`
- `archive-seir.txt`、`scan-archive.mjs`（归档补审：5,599 条记录、2 例轻症、0 病死）
- `world-28/`（schema 27 真实世界）
- `generate.txt`、`check-generated.txt`、`check-boundaries.txt`、`check-assets.txt`、`kernel-vectors.txt`、`world-golden.txt`、`check-ui-classes.txt`、`repo-map.txt`、`check-repo-map.txt`、`grid-audit.txt`、`test-population.txt`
