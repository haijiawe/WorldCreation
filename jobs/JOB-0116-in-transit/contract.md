# JOB-0116 在途运输：契约

## 1. 身份

- 工单号：JOB-0116
- 名称：在途运输（车在路上，抵达才挪地点）
- 回滚点：JOB-0115 的绑定提交 `3270dd49fa013e7f94717ded7d45599ee1472a30`
- 归属层：world-sim 的物质层 + 状态格式

## 2. 目标

A. 载具不再在同一个 tick 里跨地点瞬移。出发与抵达必须是两个不同的 tick。
B. 车在路上时，状态里它仍停在出发地，但货已经装上车、目的地与到达 tick 已经确定。
C. 一趟路的时长由两地距离决定：同 region 一天，跨 region 按曼哈顿距离取 1 到 3 天。
D. 燃料与磨损在出发时一次结清；掉了完好度就按新的载重上限削货，不许出现「车到站时超载」。
E. 校验必须挡住四类假出发：车不在起点、目的地就是起点、到达 tick 不晚于当前、总重超过载重。

## 3. 范围

Owning：

- `crates/world-sim/src/material.rs`（`Transit`、`Vehicle.in_transit`）
- `crates/world-sim/src/change.rs`（两条变异）
- `crates/world-sim/src/applier.rs`（两条校验与两条应用）
- `crates/world-sim/src/systems/logistics_system.rs`（流程重排）
- `crates/world-sim/tests/applier_validation.rs`（出发校验三条）
- 状态格式相关：`crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs`、`crates/app-api/src/materialise.rs`（物化哈希）、`tests/kernel-vectors/golden/`、`tests/population/baseline.json`

Forbidden：

- 不新增系统（`logistics_system` 仍是 SystemId 49，注册表仍是 47）。
- 不发事件（`material.vehicle_moved` 不在本单范围）。
- 不改地图与界面（路上不可见是已知缺口，记在 docs/11 §28.1）。
- 不做空车返程、不做道路质量与季节封路。

## 4. 输入与约束

1. `DepartVehicle` 的 ordinal 是 52，`SetVehicleArrived` 是 53，两者 aggregate 都是 `vehicle`。
2. `DepartVehicle` 的 apply 只写 `cargo` 与 `in_transit`，**不动 `location`**。
3. `SetVehicleArrived` 的 apply 才把 `location` 设成 `transit.destination`，并把 `in_transit` 清空。
4. 到达 tick 必须严格大于当前 tick（允许提前很多天，但必须晚于现在）。
5. 载重校验用 `vehicle_capacity(work.capacity, condition_bp)`，用的是**出发时**的完好度。
6. 削货按货物 id 升序，削到刚好不超载。
7. 六组对照世界里没有落成载具，所以两条新路径在基线里一次都不会触发。

## 5. 行为提取

| 情形 | 旧行为 | 新行为 |
| --- | --- | --- |
| 有富余货物要运 | 一 tick 内货物从 A 到 B，车也到 B | 出发：货上车、登记行程、车留在 A；到站那天车才到 B 并卸货 |
| 同 region 两地 | 立刻到 | 一天到 |
| 跨 region 两地 | 立刻到 | `1 + 曼哈顿距离` 天，钳在 3 天以内 |
| 本地有木炭 | 无代价 | 扣 2% 木炭（至少 1 克） |
| 本地没木炭 | 无代价 | 掉 500 点完好度，并按新载重削货 |
| 车已在下一次行程中 | 可能重复派车 | 出发校验拒（不在途才许出发） |

## 6. 验收命令

- `cargo test -p world-sim --lib logistics`（17 条）
- `cargo test -p world-sim --test applier_validation`（10 条）
- `cargo test -p world-sim --test registry_validation`（10 条）
- `cargo run -q -p kernel-vectors -- --check`
- `cargo run -q -p world-golden -- --check`
- `just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

1. `Transit` 与 `Vehicle.in_transit`。
2. 两条新变异及其校验与应用。
3. `logistics_system` 的新流程。
4. 17 条物流单测 + 3 条出发校验。
5. 重钉后的物化哈希、kernel-vectors、六组基线。
6. `jobs/JOB-0116-in-transit/verification.md`。

## 8. 风险与回滚

- 风险一：状态格式升到 19，旧快照读不进来。回滚点是 `3270dd49`（schema 18）。
- 风险二：车停在出发地但装着货，界面读 `location` 会以为货还在本地。缓解：本单不动界面，缺口写进 docs/11 §28.1。
- 风险三：燃料在出发时扣，路途中世界变化不影响这一趟。写进 §28.4。
- 回滚：`git revert` 本单实现提交即可，schema 随之退回 18。
