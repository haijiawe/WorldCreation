# JOB-0023 — 人口承载上限（`census` 全开臂不死 + 挤在一点）契约

状态：completed（2026-11-17 交付；判定**部分**——只覆盖生育与社会迁移两条路径，生存侧仍不受座位约束，见 `verification.md` §8）。
施工契约先于修复写下，证据由 `verification.md` 给出。
施工单元：`u-population`。本单元**要改变可观察行为**：全开臂（`--movement on --forage on`）的 `alive/births/deaths/分布` 必须变，
而**没有觅食的两条已提交基线必须逐位不变**（§4.1）。

## 1. 目标与待证伪的假设

主理人与另一单元各自独立复现，数字逐位一致（dev profile，`cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks N --trade on --movement on --forage on`）：

| ticks | alive | births | deaths | tropical_rainforest site 1 | state_hash |
| --- | --- | --- | --- | --- | --- |
| 50 | 1052 | 52 | **0** | 1026/1052 = 97.5% | `0ad2d069994727a9735c66faf4b501615d251995650d1ab0d65bdb709ea77622` |
| 200 | 1225 | 225 | **0** | 1221/1225 = 99.7% | `b062ef1e02d6ea8ddeb0955de154b8d1c43a733ab010121d7720669368c0098f` |
| 1000 | 2318 | 1318 | **0** | 2317/2318 = 99.96% | `cab8487b81e5d0e5c5e8d6bb6e04a9a3cfa146168fc059231bc8e6e8a649cf3d` |

对照臂（`--movement off --forage off`，只有市场供粮）：50 tick 935/16/81、200 tick 815/18/203、1000 tick 759/18/259——有死亡、有平衡。

主理人的未证实判断：**「无承载上限 + 迁移全往最肥点送」两项叠加**。契约把这句话列为待证伪假设：
若探针显示真实机制不同，必须在 `verification.md` 用数字反驳并写清真实机制，**不得顺着错误假设修**。

三个要回答的问题：

1. **谁在给这些人食物**？在 `grain = 0` 的站点上，1000+ 人的饥饿为什么能一直降回 0？
2. **为什么 2318 人能活在同一个点**？座位上限 `food_capacity / 16` 为什么没有 binding？
3. **为什么 grain = 0 却不饿**？逐层核对 `needs_system` 的饥饿判定、`Forage` 分支、`ecology`/`resource` 的取粮路径、
   `population_system` 的座位上限、`movement_system` 的目的地选择。

## 2. Owned paths（本单元可写）

- `crates/world-sim/**`（本次只动 `src/systems/population_system.rs`、`src/systems/movement_system.rs`）
- `crates/world-domain/**`
- `tools/dev/worldctl/**`（仅临时探针，收尾删除）
- `jobs/JOB-0023-population-carrying-capacity/**`

## 3. Forbidden paths（本单元不写）

`crates/app-api/**`（有另一单元在写）、`apps/**`（尤其 `apps/studio/**`）、`crates/world-store/**`、
`crates/world-ai/**`、`crates/model-client/**`、`crates/process-guard/**`、`crates/agent-runtime/**`、
`crates/fate-engine/**`、`crates/world-gen/**`、`packages/**`、`docs/**`、`justfile`、`assets/**`。

`tests/population/**`：**默认逐字节不变**，只有证明基线必须变动时才改，且必须在 `verification.md` 单列新旧数字与理由。

## 4. 不变量（可单独证伪）

1. **可观察行为**：全开臂必须不再出现「deaths = 0 且 1000 tick 单调涨到 2000+」，且人群不得聚集在单点
   （判据：任一 location 的存活占比 < 50%，且人口量级回到与「土地座位总量」同阶）。
2. **已提交基线逐位不变**（两条护栏，都是没有觅食的路径）：
   - `tests/population/baseline.json` 的 `trade_off` ⇒ `706 alive / 18 births / 312 deaths`、`state_hash = adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404`
   - `trade_on` ⇒ `759 / 18 / 259`、`state_hash = f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e`
   - 以及 `--beings 1000 --ticks 200 --trade on --movement off --forage off` ⇒ `815 / 18 / 203`
3. **确定性红线**：不放 `std::time`、`SystemTime::now`、`rand`/`thread_rng`、`HashMap` 迭代序、浮点进 `WorldState`。
   整数定点（Q20 / basis points）优先。`boundary-check` 必须 `violations=0`。
4. **不升 `SchemaVersion`**（当前 5）。若必须新增 `WorldState` 字段，停下写阻塞项。
5. **不许为好看硬编码阈值**：承载上限必须由 `Location::food_capacity`（状态）派生；死亡通道（`needs_system` 的饥饿致死）不得改动。
6. **不许把自然层（18/19）加进 `census`**：那会一次改掉 JOB-0008 / JOB-0014 / JOB-0017 三份已绑定证据；
   而且 `tools/dev/worldctl/src/census.rs:492` 的 `registry(trade, movement)` 本来就手写 15 个系统 + 按 flag push
   `MovementSystem`(3)/`TradeSystem`(17)，**从不包含** `NatureWorldSystem`(18) / `NatureLifeSystem`(19)——所以本缺陷与自然层无关。

### 4.1 为什么这两条基线是护栏

`trade_off` / `trade_on` 两臂都是 `movement = false, forage = false`：`census::run` 在 `forage = false` 时把每个
location 的 `food_stock` 与 `regen_per_tick` 清零，只剩市场 GRAIN。本单元的修复只碰「觅食选择」与「生育前置居民数」，
两者都不能改变无觅食路径的 tick 序列——除非修复越界。

## 5. 验收门禁

| # | 门禁 | 命令 |
| --- | --- | --- |
| 1 | 编译 | `cargo check -p world-sim --all-targets` |
| 2 | 测试 | `cargo test -p world-sim --all-targets`（基线 **436 passed / 0 failed / 17 target**） |
| 3 | clippy | `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` |
| 4 | fmt | `cargo fmt -p world-sim -- --check` |
| 5 | 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` ⇒ `violations=0` |
| 6 | 基线 | `just test-population` ⇒ `trade_off`/`trade_on` 的 hash 逐位不变 |
| 7 | 行为 | `census` 全开臂 50/200/1000 新三行表 + 四臂 `state_hash` |
| 8 | 变异 | ≥3 条真变异实跑红灯（含一条「关死亡通道」或「承载上限写常数」），附原始失败文本 |

## 6. 交付物

1. 机制证明：谁在给食物 / 为什么同一点能活 2318 人 / 为什么 grain=0 不饿；含逐层调试记录与探针输出。
2. 最小语义修复（每处一句话理由 + 阈值的物理/经济理由）。
3. 修后三行表（50/200/1000 的 alive/births/deaths/最大站点占比/hash）+ 四臂 hash。
4. ≥3 条变异与原始失败文本（断言名 + `left`/`right`）。
5. 偏差与未验证清单（诚实，判定保守）。
6. 收尾：删 `D:\WorldCreation\.tmp\target-pop23` 与临时探针，报告释放的 MiB，记录被改文件 SHA-256。