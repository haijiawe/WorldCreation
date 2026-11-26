# JOB-0110 契约：仓储搬运与仓粮可食

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0110 |
| 名称 | 仓储搬运与仓粮可食 |
| 依赖 | JOB-0104（载具与仓储壳）、JOB-0107（物质层可以看见）、JOB-0108（钱的闭环） |
| 回滚点 | `a03251c`（JOB-0107 的绑定提交） |
| 动到的代码 | `crates/world-sim/**` 一处 applier 校验、一处 material 辅助函数、两个系统 |
| 不动的东西 | schema 版本、系统数量、内容包、app-api、studio、契约生成物 |

## 2. 目标

- **A｜卸货先入仓**：车把货拉到目的地后，能放住的吃食先进目的地已落成的粮仓，仓装满之后剩下的才进目的地市场账本。
- **B｜仓容只有一处判据**：applier 的 `SetStructureStores` 校验与物流系统的入仓计划读同一个函数（`material::store_capacity_in`），不再各写一遍「只有粮仓按克算容量」。
- **C｜仓粮能吃**：饿的人在市场取不到粮时，去本地已落成的粮仓取；取出来的粮按同一报价付钱，货款照旧按税与工钱拆开。
- **D｜写入不撞车**：一座仓一个 tick 最多写一笔 `SetStructureStores`，同一 tick 里多个人、多辆车动同一座仓时先在内存里合并。

## 3. 范围与所有权

**Owned**

- `crates/world-sim/src/material.rs`：新增 `store_capacity_in`。
- `crates/world-sim/src/applier.rs`：`SetStructureStores` 的容量校验改为调用该函数。
- `crates/world-sim/src/systems/logistics_system.rs`：入仓、仓写入计划、6 条新单测。
- `crates/world-sim/src/systems/consumption_system.rs`：仓粮兜底、取仓计划、3 条新单测、META 的读写镜头补 `Material`。
- `crates/world-sim/tests/registry_validation.rs`：冲突集重钉。

**Forbidden**

- 不新增系统、不改 `SchemaVersion`、不加新 `Mutation` 变体、不加 `EntityKind`。
- 不碰 `assets/content/**`（内容包摘要不变）。
- 不碰 `crates/app-api/**`、`apps/studio/**`、`packages/contracts/**`（本单没有新读口）。
- 不让腐坏货进仓：仓里没有腐坏记账，进去就再也不掉。

## 4. 输入与约束

1. 只有 `code == "granary"` 的作品按克算仓容，其它作品容量视为 0（workshop、mill 不许存货）。
2. 只有能吃的货（`nutrition_bp > 0`）且不会腐坏的货（`perish_ticks == 0`）才进仓。
3. 只有目的地**已落成**（`is_built()`，判据是 `progress_bp`）的仓才能存、才能取；工地两头都不算。
4. 遍历一律 `BTreeMap` 的 id 升序：同 tick 内谁先装、谁先取只由状态决定，与哈希顺序无关。
5. 仓粮付钱：市场有该书账本时用账本报价，没有时退到目录里的基准价，不允许出现零元仓粮。
6. 付不起照旧照吃（沿用 CAP-044 的规矩：钱包是记账，不是配给许可证）。
7. 仓里的粮不计进市场账本的 `consumed_last`：它不是市场供给，也不该在市场账本上留下痕迹。

## 5. 行为提取

| 情形 | 结果 |
| --- | --- |
| 目的地有落成粮仓、仓里有空位，卸的是谷物 | 先入仓，入完还有剩的才进市场账本 |
| 仓装满了 | 全部进市场账本，`produced_last` 按进市场的克数记 |
| 目的地没有粮仓 | 和 0104 完全一样，全部进市场 |
| 目的地只有工地 | 工地存不了货，全部进市场 |
| 卸的是会腐坏的货（肉、菜） | 不进仓，全部进市场 |
| 同一 tick 两辆车卸到同一座仓 | 内存里合并，最后只写一笔 `SetStructureStores` |
| 市场没粮、本地仓里有粮、人饿了 | 从仓里取，饿度照降，粮照样付钱 |
| 市场有粮 | 先吃市场，不动仓（仓是兜底，不是首选） |
| 本地仓在工地里 | 取不到，什么都不发生 |
| 同 tick 多个人从同一座仓取粮 | 都从计划里扣，最后只写一笔 |

## 6. 验收命令

- `cargo test -p world-sim --all-targets`
- `cargo test --manifest-path tests/population/Cargo.toml --test baseline`（六组对照必须逐位不变）
- `cargo run -q -p kernel-vectors -- --check`（必须零 diff）
- `cargo run -q -p world-golden -- --check`（必须零 diff）
- `just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

- `material::store_capacity_in`（applier 与物流系统共用的唯一仓容判据）。
- `logistics_system` 的入仓路径与仓写入计划。
- `consumption_system` 的仓粮兜底与取仓计划。
- 9 条新单测（物流 6 条、进食 3 条）。
- 冲突集重钉（726 → 733，消费系统多声明了 `Material` 的读写）。
- 本契约、同目录的 `verification.md`、docs 与 README 的相关段落。

## 8. 风险与回滚点

- **风险一**：仓成了无底洞。仓里的粮不腐坏、也不在市场上流通，如果没人吃就永远躺在那儿。本轮靠「人能吃到仓粮」缓解，但**没有人往仓里补货**（除了路过的车），也没有仓的维护成本。
- **风险二**：仓粮定价是简化。真实世界里仓有主人，仓粮出售的货款该进主人的口袋；本轮按「市场报价、货款进本地在职者与国库」处理，与市场售粮同一条路。
- **风险三**：只对粮仓开放。stable（20）、cart（200）、boat（600）、aeroplane（300）的容量字段仍在，但按现在的判据一律视为 0——将来做「材料棚 / 货栈」要另立作品种类，不能直接复用粮仓判据。
- **风险四**：入仓判据挂在货的属性上，自定义包里只要填了营养且不腐坏就会入仓；这符合「判据读目录不读 id」的设计，但用户可能没想到自己定义的「药剂」也会进粮仓。
- 回滚点：`a03251c`（JOB-0107 的绑定提交）。回滚即恢复「卸货全部进市场、仓只拦不搬、仓粮吃不到」的旧行为。