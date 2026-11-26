# JOB-0118 物质实体进事件流 — 验收记录

## 1. 交付身份

- 工单：JOB-0118
- 实现提交：`542bc5126b5133fcda6cdfff9eb4d56a232c7145`
- 绑定提交：紧接着的下一笔提交「JOB-0118：把验收记录绑定到 542bc51」，只改验收记录与文档，不改代码
- 回滚点：JOB-0117 绑定提交 `03985d55eb6bba5f7888e261b9c2b50a4738c865`

## 2. 交付物

| # | 文件 / 位置 | 内容 |
| --- | --- | --- |
| 1 | `crates/world-sim/src/material.rs` | 十个事件常量（落成/修葺/倒塌/收成/添口/出栏/死光/采空/上路/到站）与 `material_event` 帮手 |
| 2 | `crates/world-sim/src/state.rs` | `has_entity` 补 material 六张表 |
| 3 | `crates/world-sim/src/event.rs` | `place_of` 六个分臂 + 两条单测 |
| 4 | `construction_system.rs`（39） | 落成事件（进度首次到满）与 `Narrative` 写面；新单测 `finishing_the_house_leaves_a_record` |
| 5 | `maintenance_system.rs`（45） | 倒塌（磨损归零）与修葺（完好度上升）事件 |
| 6 | `farming_system.rs`（47） | 收成事件（payload 为进账克数） |
| 7 | `husbandry_system.rs`（48） | 死光、添口、出栏三个事件（payload 为剩余/新头数） |
| 8 | `extraction_system.rs`（43） | 采空事件（已采量达到储量） |
| 9 | `logistics_system.rs`（49） | 上路（payload 为抵达 tick）与到站事件 |
| 10 | `crates/world-sim/tests/registry_validation.rs` | 冲突集 767 → 887，文档链补 JOB-0118 段 |
| 11 | `crates/app-api/src/history.rs` | 十个中文名、模块文档与 `notes` 改写、新增 1 条单测 |
| 12 | `tests/population/baseline.json` | 六条 `state_hash` 重钉与中文说明（`job` 改 JOB-0118） |

## 3. 十个事件的触发条件与载荷（实测口径）

| 事件 | 触发条件 | payload |
| --- | --- | --- |
| `material.structure_built` | 施工进度 `before < 100%` 且 `after >= 100%` | 空 |
| `material.structure_repaired` | 修葺后完好度上升 | 新完好度 i32 小端 4 字节 |
| `material.structure_collapsed` | 磨损归零，结构被清出状态 | 空 |
| `material.field_harvested` | 一季收成克数 > 0 | 克数 i64 小端 8 字节 |
| `material.herd_calved` | 繁殖抽签成功，头数 +1 | 新头数 u32 小端 4 字节 |
| `material.herd_slaughtered` | 头数超过牧场承载，出栏 | 剩余头数 u32 小端 4 字节 |
| `material.herd_lost` | 体况 ≤ 0，整群移除 | 空 |
| `material.deposit_exhausted` | 已采量达到储量 | 空 |
| `material.vehicle_departed` | 车出发（`DepartVehicle`） | 抵达 tick u64 小端 8 字节 |
| `material.vehicle_arrived` | 车到站（`SetVehicleArrived`） | 空 |

## 4. 单测

| 位置 | 测试 | 断言 |
| --- | --- | --- |
| `event.rs` | `a_parcel_is_an_entity_that_knows_where_it_is` | `has_entity(parcel)` 为真、`place_of` 返回该地块的 `location` |
| `event.rs` | `a_vehicle_event_is_pinned_to_the_place_the_vehicle_stands` | 事件落库后 `place()` 等于车所在地、`subject()` 是车 |
| `construction_system.rs` | `finishing_the_house_leaves_a_record` | 进度 9,000 跑一次 → 变更里恰有 `material.structure_built` |
| `farming_system.rs` | `a_farmer_harvests_into_the_ledger_and_clears_the_field` | 收成事件的 payload 解成 i64 等于预期克数 |
| `husbandry_system.rs` | `a_herd_that_starves_to_zero_disappears` | 变更里含 `material.herd_lost` |
| `husbandry_system.rs` | `a_pasture_over_capacity_slaughters_the_excess` | 出栏事件 payload 解成 u32 == 4 |
| `extraction_system.rs` | `a_spent_vein_stops_giving_ore` | 变更里含 `material.deposit_exhausted` |
| `logistics_system.rs` | `a_departure_leaves_the_cart_where_it_was` | 变更里含 `material.vehicle_departed` |
| `logistics_system.rs` | `a_cart_moves_only_when_it_arrives` | 到站那一批含 `material.vehicle_arrived` |
| `history.rs` | `a_material_event_shows_up_in_the_subject_history` | 以地块为主体的收成事件出现在履历里、中文名「田块收成」 |
| `history.rs` | `a_parcel_with_no_recorded_past_says_so_in_chinese` | 空履历给出 `coverage = partial` 且 `notes` 说明创建不记 |

实测：`cargo test -p world-sim --lib` **801 passed**（JOB-0117 时 798，+3 = event 2 + construction 1）；`cargo test -p app-api --lib history` **10 passed**。

## 5. 金样与计数点

| 项 | 旧 | 新 |
| --- | --- | --- |
| 冲突集 | 767 | **887**（+120） |
| 系统数 | 47 | 47（未新增） |
| `SchemaVersion` | 19 | 19（未升） |
| 物化哈希 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | `d8688a06…` | 不变 |
| kernel-vectors | 4,086 B / 50 向量 | 零 diff |
| world-golden | 234 向量 / 33 世界 | 零 diff |
| 内容包 `content_hash` | `0fa3e99a…` | 不变 |

冲突集 +120 的机制：六个系统各自多了一个 `Narrative` 写面，与同阶段已有的 `Narrative` 写者（迁徙、人口、贸易等）两两成 `WriteWrite` 对，六个系统彼此之间也两两成对，再加上它们与其他系统原有的读写对不变——实测总数从 767 到 887。

## 6. 六组对照

| 对照组 | 存活 | 出生 | 死亡 | 抽成 | state_hash 前八位 |
| --- | --- | --- | --- | --- | --- |
| trade_off | 691 | 20 | 329 | 0 | `b3e0f995 → c6b1e166` |
| trade_on | 929 | 65 | 136 | 1,480 | `5edf935c → ccef0f4b` |
| movement_on | 932 | 65 | 133 | 1,410 | `aba9e0e7 → 8a8ae731` |
| world_live | 980 | 12 | 32 | 167 | `5c5d1319 → 522343c3` |
| forage_only | 976 | 36 | 60 | 328 | `cfb0ced0 → 562391ab` |
| nature_live | 913 | 65 | 152 | 1,354 | `8c795f3a → aba7a793` |

存活、出生、死亡、地点数、分地点死亡与粮食、运量四项**逐位不变**；只换六条 `state_hash`——编年里的新事件本身就是状态的一部分。`--test baseline` **8 passed / 32.67 s**。

## 7. 门禁

四条门禁同树合跑（与 JOB-0119），全部 exit 0：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | 189 段 / **3,657 passed** / 0 failed / 9 ignored；contracts 29；studio 83 文件 / 1,257 条；python 689 in 19.35s；ui-class 919 css / 798 jsx；kernel-vectors 4,086 B / 50 向量；world-golden 234 向量 |
| `just test-population` | 9 段 / 21 passed（baseline 26.79 s、budget 24.03 s、coverage 0.79 s、migration 8.89 s、money 1.48 s、movement 1.36 s） |
| `just test-replay` | 2 段 / 20 passed（16 + 4） |
| `just test-e2e-rebuild` | `E2E SMOKE: PASS ready_in=0.73s` |

日志：`.tmp/verify-0118b.log`、`.tmp/pop-0118.log`、`.tmp/replay-0118.log`、`.tmp/e2e-0118.log`。

## 8. 推断

1. 六组读数不变，是因为这些事件只写说明、不改任何计数——这是推断（只验证了六组这一组参数），不是定理。
2. 事件密度在 1,000 tick 里没有顶到预算（`--test budget` 3 passed），但更长世界没有测。
3. 物质履历「通常仍为空」是从「创建类不记」推出来的，六组世界物化后没有跑过逐实体查询。

## 9. 未验证

1. 没有在真实 GUI 里点开一个建筑的履历看它是否列出行（只有组件测试与读口单测）。
2. 没有把归档扫到 `ARCHIVE_SCAN_LIMIT` 上限去验证 `coverage = partial` 的那段中文提示。
3. 没有验证同一天同一实体发两条事件（例如既修葺又倒塌）时的顺序语义。
4. 没有测物质事件在归档里的还原（归档格式未改，理应照旧）。
5. 没有测长世界（> 10,000 tick）里的事件密度。

## 10. 偏差

1. 创建类动作不发事件（刻意，见 §2 与 docs/11 §30.1）。
2. 事件没有 `caused_by` 因果链。
3. 只有十种变化被记；地块换手、租金、入库、载货变化都不记。
4. `material.vehicle_moved` 仍没有发送点（用的是 `vehicle_departed` / `vehicle_arrived`）。
5. 物质事件地点取「写入那一刻」的 `location`；在途车辆的出发事件记在出发地，到站记在目的地（符合直觉，但没有文档明文规定）。

## 11. 剩余风险

1. 事件预算在长世界里可能被物质事件挤占，尚无门禁覆盖。
2. 冲突集会随每个新增 `Narrative` 写者继续膨胀，重钉成本线性上升。
3. 归档没有实体索引，冷门实体的早期履历可能永远扫不到。
4. `history.rs` 的中文名表是手写 match，新事件种类漏加就会回退成机器码（不报错）。

## 12. 复核入口

- 事件常量与帮手：`crates/world-sim/src/material.rs` 的 `EVENT_*` 与 `material_event`
- 地点解析：`crates/world-sim/src/event.rs` 的 `place_of`
- 实体口径：`crates/world-sim/src/state.rs` 的 `has_entity`
- 读口：`crates/app-api/src/history.rs` 的 `event_kind_name` 与 `is_material_kind`
- 冲突集：`cargo test -p world-sim --test registry_validation`
