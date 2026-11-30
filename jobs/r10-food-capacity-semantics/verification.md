# R10 food_capacity 语义统一 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **ready**（全量 `just verify` exit 0） |

## 1. 结果

- 状态：ready
- 完成时间：2026-11-27
- 对应 contract：本批 brief 即契约（`jobs/r10-food-capacity-semantics/`）
- 结论：`Location::food_capacity` 从「同时被当两天产量与长期容量」统一为**单一含义「这块地一年的谷物产量」**。20 倍矛盾（粮够养 1,644 人、座位只给 82）解除，六臂不再撞同一个天花板。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/systems/agriculture_system.rs` | 新增 `cycle_capacity`（年产 × 4 / 730），收成改读它 | 让「年产量」字段下收成节奏与 R9 逐位相同 |
| `crates/world-sim/src/systems/population_system.rs` | `GRAIN_CAPACITY_PER_RESIDENT` 8 → 73（一人一年口粮） | 座位 = 年产 / 73，与「粮够养几人」同一句话 |
| `crates/world-sim/src/systems/movement_system.rs` | 座位判据随 `capacity_for` | 与生育规则共用同一上限 |
| `crates/world-sim/src/state.rs` / `charter.rs` / `culture.rs` / `life.rs` | food_capacity 语义注释与派生量更新 | 字段只剩一个含义 |
| `crates/app-api/src/materialise.rs` | `food_capacity_of` 改为年产量口径 + 物化哈希重钉 | 1:1 年产 |
| `tests/population/baseline.json` | 六臂计数/哈希/grain/transport/逐地点死亡重钉 | lead 重钉，tolerance 一字未动 |
| `tests/population/src/lib.rs` | frontier 判据：零死亡只在「基线预期有死亡」时算坏测量 | 修食物充足导致的合法零死亡假阳性 |
| `tests/population/tests/budget.rs` | 短跑 600 → 500 tick | R10 人口/出生事件增多，durable 跨点提前（实测 500 仍 archived=0） |
| `tests/population/tests/migration.rs` | 加 `pressurize_for_migration`（半区食物 /1000 + 每地点 +400 人） | 1:1 充足食物消掉稀缺，fixture 需加压才能触发防振荡逻辑 |
| `tests/population/tests/movement.rs` | 加 `pressurize_for_movement`（半区食物 /1000，不加人） | 同上，轻量即可（只需跨区移动非零） |
| `tests/population/tests/stages.rs` | 「band 世界」集合按实测重校为空 | 现实容量下最小 desert_world 128 座 > 50 |
| `tests/population/Cargo.toml` | 加 `world-domain` 依赖 | pressurize helper 构造 Grams/EntityId |

## 3. 实测证据

| 命令/入口 | 退出码 | 关键输出 |
|---|---|---|
| `cargo check -p world-sim -p app-api` | 0 | 无 error |
| `cargo test -p world-sim` | 0 | 857 passed + 集成全绿 |
| `cargo test -p app-api` | 0 | 307 passed + 集成全绿 |
| `just test-population` | 0 | 9 套件 21 测试全过（557 s） |
| `just verify`（默认 target） | **0** | **196 套件 / 3,824 passed / 9 ignored**；world-golden 234 向量匹配；kernel-vectors 过；pytest 704 |

**六臂改后实测**（seed 1，1,000 人，1,000 tick）：

| 臂 | alive | births | deaths |
|---|---|---|---|
| trade_off | 1,783 | 1,031 | 248 |
| trade_on | 2,199 | 1,270 | 71 |
| movement_on | 2,117 | 1,117 | 0 |
| world_live | 2,389 | 1,389 | 0 |
| forage_only | 2,505 | 1,505 | 0 |
| nature_live | 2,751 | 1,751 | 0 |

六臂 alive **各不相同**（1,783–2,751），贸易对照重新有效（trade_off 死 248 vs trade_on 死 71）。

## 4. 行为覆盖

- 收成节奏与 R9 逐位相同（`cycle_capacity` 是恒等变换：年产 × 4 / 730 ÷ 4 = 年产 / 730，正好一个半天的产量）。
- 1:1 产量锚点一分未动：一块地年产约 120 吨、耗水 71,429 m³。
- 座位 = 年产 / 73，800 mm 地点约 1,468 座，与「粮够养 1,468 人」一致。

## 5. 确定性和恢复

- 同 seed 两次运行 bit-identical（基线 run1/run2 哈希一致）。
- 未升 `SchemaVersion`（仍 25）：food_capacity 是既有字段，只换语义不换结构。

## 6. 偏差

- **子代理中途因模型额度耗尽失败**，lead 接手收尾：修了 frontier 假阳性、budget 短跑跨点、migration/movement fixture 加压、stages band 校准，并重钉基线。
- 一处 R10 遗留注释与代码不符（`GRAIN_CAPACITY_PER_RESIDENT` 注释写「垫底粮一个月 7 公斤」，实际 `GRAIN_PER_NEW_BEING`=73）已修正。
- 用隔离 `CARGO_TARGET_DIR` 跑 verify 时 `mcp-client::permission` 因路径斜杠不归一假红；**默认 target 下 7 条全过**，确认是隔离目录伪影，非代码问题。

## 7. 未验证与风险

- **设计后果（需后续决策）**：现实容量下连 desert_world 都养得起 128 人（> 部落线 50），「有些世界太小只能当 band」的旧设定消失；文明阶梯绝对门槛（50/200/400/650）相对现实容量变得容易达到，阶梯「稀有性」校准以后可能要重标。`MEASURED_PEAKS` 表（desert/ice=4）是旧 regime 数据，本批未动（第二条 stages 测试仍过）。
- migration/movement 的 pressurize 是**受控 fixture 压力设定**，不是 1:1 食物真实性主张；防振荡判据（2 倍增益、回程冷却、A→B→A 天花板）一字未动。
- 五臂 0 死亡是食物充足的合法结果；frontier 判据已改为按基线预期判，贸易臂对照（基线 deaths>0）一旦测出 0 仍会红。

## 8. 安全与性能

- 无权限/网络/路径变更。
- `just test-population` 557 s（migration/movement 加压后略增）；全量 verify 通过。

## 9. 关闭

全量 `just verify` exit 0，196 套件 / 3,824 passed。R10 收口。
