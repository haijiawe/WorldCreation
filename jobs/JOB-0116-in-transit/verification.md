# JOB-0116 在途运输：验收记录

## 1. 交付物

| 项 | 文件 | 说明 |
| --- | --- | --- |
| 在途状态 | `crates/world-sim/src/material.rs` | `Transit { origin, destination, arrive_tick }`，`Vehicle.in_transit: Option<Transit>` |
| 出发变异 | `crates/world-sim/src/change.rs` | `DepartVehicle`，ordinal 52 |
| 到站变异 | `crates/world-sim/src/change.rs` | `SetVehicleArrived`，ordinal 53 |
| 校验与应用 | `crates/world-sim/src/applier.rs` | 出发四道关、到站一道关；出发不动位置 |
| 流程重排 | `crates/world-sim/src/systems/logistics_system.rs` | 造车 → 到站 → 出发 → 落库仓 → 落库账 |
| 路由 | 同上 | `route_hops`：同 region 1，跨 region `1 + 曼哈顿` 钳 1..=3 |
| 削货 | 同上 | `trim_to_capacity`：按货物 id 升序削到不超载 |
| 状态格式 | `crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs` | 18 → 19；支持表 &[19]；不支持样本挪到 20 |
| 物化哈希 | `crates/app-api/src/materialise.rs` | `d8688a0676c15968411278958dbb375ce7ce5aab8a3a3693f6ad8b1d32fd97c2` |
| 内核向量 | `tests/kernel-vectors/golden/kernel-vectors.txt` | 4,086 B / 50 向量，恰 4 行变 |
| 六组基线 | `tests/population/baseline.json` | job 改 JOB-0116，六条 state_hash 换，其余一位未动 |
| 单测 | `logistics_system.rs`、`applier_validation.rs` | 物流 17 条、出发校验 3 条 |

## 2. 标定

| 常量 | 值 | 出处 |
| --- | --- | --- |
| 一天 | 24 tick | `RUN_EVERY_TICKS` |
| 同 region 跳数 | 1 | `route_hops` |
| 跨 region 跳数 | `1 + 曼哈顿距离`，钳 1..=3 | `route_hops` |
| 到达 tick | `当前 tick + 跳数 × 24` | `logistics_system` |
| 燃料 | 运量的 2%（至少 1 克木炭） | `vehicle_fuel_for` |
| 无燃料磨损 | 500 点完好度 | `VEHICLE_WEAR_BP_PER_TRIP` |
| 载重 | `作品容量 × 完好度 / 10000` | `vehicle_capacity` |

## 3. 单测

物流 17 条（含按新语义改写的 12 条与新增 5 条）：造车幂等、把富余送到最缺的地方、烧炭不掉车况、没炭掉车况、旧车拉得少、没富余不出车、入仓与溢出进市场、没粮仓全进市场、工地不存货、易腐货不入仓、两车同 tick 只写一次仓、出发后位置不动、同 region 一天到、跨 region 三天到、到站才卸货、到站前不能到、在途车不再出发。

出发校验 3 条：`applier_validation.rs` 里「到达 tick 不晚于当前被拒」「总重超载重被拒」「合法出发后位置不动且货在车上」。

## 4. 金样

| 金样 | 旧 | 新 | 说明 |
| --- | --- | --- | --- |
| 冲突表 | 767 | 767 | 只加变异、不改镜头声明，所以不增不减 |
| 注册表大小 | 47 | 47 | 没加系统 |
| schema | 18 | 19 | `Vehicle` 多一个字段 |
| 物化哈希 | 4b901303… | **d8688a06…** | 状态里两个 `schema_version` 与 `Vehicle` 字段声明换了字节；车在物化时一辆都没有 |
| kernel-vectors | 4,086 B / 50 | 4,086 B / 50 | 恰 4 行：两条信封 schema 号、command blake3 `0492303c…`、proposal blake3 `efce9f95…` |
| world-golden | 234 / 33 | 234 / 33 | 零 diff，内容包没动 |

## 5. 六组对照

| 对照 | 存活 | 出生 | 死亡 | 抽成 | state_hash 前 8 位 |
| --- | --- | --- | --- | --- | --- |
| trade_off | 691 | 20 | 329 | 0 | b3e0f995 |
| trade_on | 929 | 65 | 136 | 1,480 | 5edf935c |
| movement_on | 932 | 65 | 133 | 1,410 | aba9e0e7 |
| world_live | 980 | 12 | 32 | 167 | 5c5d1319 |
| forage_only | 976 | 36 | 60 | 328 | cfb0ced0 |
| nature_live | 913 | 65 | 152 | 1,354 | 8c795f3a |

存活、出生、死亡、分地点死亡与粮食、运量四项与 JOB-0115 逐位相同，只有六条 `state_hash` 换。原因是六组世界里没有一座落成的载具作品，出发与到站两条路径一次都没进；哈希位移来自状态里的两个 `schema_version` 字段与 `Vehicle` 的字段声明。

## 6. 四条门禁

| 门禁 | 结果 |
| --- | --- |
| `just verify` | exit 0：189 段 / 3,652 passed / 0 failed / 9 ignored；contracts 29、studio 83 文件 / 1,239 条、python 689 in 20.83s、ui-class 909 css / 788 jsx（0 orphans / 0 dead）、kernel-vectors 4,086 B / 50 向量零 diff、world-golden 234 向量 / 33 世界零 diff |
| `just test-population` | exit 0：9 段 / 21 passed（baseline 28.95 s、budget 19.44 s、coverage 0.80 s、migration 7.89 s、money 1.39 s、movement 1.39 s） |
| `just test-replay` | exit 0 |
| `just test-e2e-rebuild` | exit 0 |

第一次 `just verify` 倒在 `cargo fmt --check`（新增的出发校验测试有三处该折的行），`cargo fmt --all` 后重跑即绿。

## 7. 推断、未验证与偏差

**推断**：

1. 「六组没变」归因于六组没有载具——这是读代码得出的，不是逐 tick 统计出来的。
2. 削货按 id 升序——代码如此，但没有一条测试同时装两种货并触发削货。
3. 跨 region 三天到——按公式算出来的，没有真实地点对验证过。

**未验证**：

1. 长世界（十万 tick 以上）里大量车同时在途时的状态体积。
2. 车在途时保存再读出能否无缝续跑（快照测试只覆盖了空表）。
3. schema 18 的旧快照读不进 19（没有迁移器，docs/11 §27.3 已记）。
4. 界面读 `location` 时对在途车的解释（本单不动界面）。
5. 一趟路中途世界把出发地摧毁会怎样（没有这个机制）。

**偏差**：

1. 路上不可见：地图与事件流都不读 `in_transit`，`material.vehicle_moved` 没发（docs/11 §28.1）。
2. 空车不返程（§28.2）。
3. 时长只有 1/2/3 三档（§28.3）。
4. 燃料与磨损在出发时结清，路途中世界变化不影响这一趟（§28.4）。
5. 六组没有端到端覆盖，换轨突变仍无门禁（§28.5、§18.6）。

## 8. 绑定

实现提交：`31b9eb6d86ea8c7bc4d65fd89407b59aa6d9ad83`

绑定提交：本文件所在的那一笔。回滚点 `3270dd49fa013e7f94717ded7d45599ee1472a30`。
