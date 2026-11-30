# r23-seir-death-ledger 设计

## 1. 问题

R7a 的 `seir`（system 52）是刻意的 facts-only 系统：它写 `seir.exposed/infectious/recovered/died/census`，不读也不写 `Being::alive`。这保住了“SEIR 不直接杀人”的边界，也留下 OPEN-44 的一条真实缺口：

- 日志里已经有 `seir.died`，但 `Being.alive` 仍为 true；
- chronicle 的死亡数、人口守恒、`population_at`/`census` 与 `seir.died` 不一致；
- `DeathCause::Disease=6` 只预留，没有任何生产路径。

本批不把 SEIR 改成死亡写者，而是让已有的死亡写者 `AgingSystem` 消费这条事实。

## 2. 方案

### 2.1 收口点

`AgingSystem` 的 `run` 在每天（`Cadence::every(RUN_EVERY_TICKS)`）执行一次：

1. 先读 `AnchorLedger`（既有）；
2. 新增 `reconcile_seir_deaths`：扫 `state.narrative.folded_events()`，取 `event.tick() < cx.tick` 的 `seir.died`；
3. 对每个 `TransitionKind::Died` 的 `to` being：
   - `beings.get` 存在、`alive == true`、`deaths` 中还没有它；
   - 调用 `record_death(out, cx, id, being.hunger.get(), DeathCause::Disease, &mut deaths)`；
4. 进入既有自然/寿终循环，遇到 `deaths.contains(&being.id)` 的 being 直接跳过；
5. 既有遗产结算扫“所有已死且钱包未结”的人，SEIR 死者自然进入，本批不改分配规则。

### 2.2 为什么是一天延迟

`AgingSystem` 是日界系统，SEIR 是每 tick 系统。`seir.died` 在 tick t 产生，`AgingSystem` 最早在下一个日界（t 之后的下一个 24 倍数）收口。这个延迟是日界节奏的直接代价，本批不为了“即时”把 Aging 改成每 tick：

- 改每 tick 会改变所有世界的 age/自然死亡/遗产节拍，代价远大于本缺口；
- 同 tick 收口需要新系统（id 53）或让 SEIR 写 `Society`，两者都会破坏 R7a 的 facts-only 边界；
- 一天延迟仍保证 `seir.died` 不会永久悬空，且人口/编年史在下一个日界一致。

### 2.3 不改的边界

- `seir_system.rs` 一字不改，`StateLens::Society` 不进入它的 writes；
- `being.died` 仍 12 字节，`being.death_cause` 仍 1 字节，`SchemaVersion` 仍 27；
- 不新增系统 id，不改注册表，不改 `tests/population/baseline.json`；
- 不新增 RNG 流；收口只读既有事件，不掷骰。

## 3. 失败路径

- `Transition::from_event` 返回 `None`：坏 kind/长度，跳过，不 panic。
- `seir.died` 的 `to` 不在 `Society.beings`：跳过（世界被外部编辑/旧档不一致时不能凭事件凭空造人）。
- `to` 已死：跳过，不重复写死亡。
- 同一次 `AgingSystem` 里已被自然/寿终收口：`deaths` 去重，不写第二份。
- `seir.died` 在归档里：`folded_events()` 包含 `history + live`，仍能读到；不依赖实时窗口。

## 4. 验证策略

- 单元夹具：一条 `seir.died` 在 tick 0，being 活到 tick 24；断言 `SetBeingAlive(false)`、`being.died` 12B、`being.death_cause=[6]`。
- 去重夹具：同一 subject 两条 `seir.died`；只允许一对死亡事件。
- SEIR 原测试 `the_system_never_touches_being_alive` 继续跑，证明边界未被本批打破。
- 默认真实世界：实时 `event_feed` 只覆盖保留窗口，必须再读 `narrative-archive.bin` 才能判断全年病例；若整年没有 `seir.died`，不得声称“疾病死亡已在默认世界发生”，只能记录“消费路径由夹具证明，默认世界没有疾病死亡”。R23 补审发现默认一年有 2 例轻症、6 条 SEIR 转移，0 条 `seir.died`。
- 若默认世界出现 `seir.died`，比较收口前后 `state_hash`、`alive`、`being.died` 数量，解释差异来源。

## 5. 回滚

删除 `reconcile_seir_deaths` 及调用即可；`seir.died` 事实仍在，回滚后只是重新悬空。无 schema/迁移/数据修复需求。
