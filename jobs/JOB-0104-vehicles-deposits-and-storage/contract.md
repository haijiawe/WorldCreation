# JOB-0104 契约：载具、矿脉与仓储

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0104 |
| 名称 | 载具、矿脉与仓储 |
| 阶段 | 物质层第一阶段（docs/12 阶段表第 5 项） |
| 依赖 | JOB-0096 地块与建筑、JOB-0098 成本真实化、JOB-0103 畜群 |
| 回滚点 | JOB-0103 的绑定提交 `6e2abce` |

## 2. 目标

- A. 矿脉有限：一块矿地埋多少矿石是定数，采空之后只剩石头，采矿不再是无限资源。
- B. 载具派生：落成的板车、船、飞机各自派生出唯一一辆载具，载重由作品的容量与完好度决定。
- C. 物流换轨：世界里有载具时由 `logistics_system` 运**所有货**，没有载具时退回 `trade_system` 的肩挑（只搬粮）。
- D. 仓容真拦：写 `SetStructureStores` 与 `SetVehicleCargo` 都按容量/载重拒收，仓容从「记在数据里」变成「拦得住」。
- E. 燃料与磨损：一趟运货烧百分之二的木炭；没炭硬跑掉五百点完好度，车越旧拉得越少。

## 3. 范围与所有权

### Owned（本工单直接改）

- `crates/world-domain/src/id.rs`：新增 `EntityKind::Deposit = 15`、`EntityKind::Vehicle = 16`。
- `crates/world-sim/src/material.rs`：`Deposit`、`Vehicle` 两个聚合与它们的标定常量、辅助函数。
- `crates/world-sim/src/state.rs`：`Material.deposits`、`Material.vehicles` 两张表与 `deposits_at`/`vehicles_at`。
- `crates/world-sim/src/change.rs`：`FoundDeposit`、`SetDepositMined`、`CommissionVehicle`、`SetVehicleCargo` 四条变异（ordinal 48..=51）。
- `crates/world-sim/src/applier.rs`：四条变异的校验与落地、`SetStructureStores` 的仓容拦截、`require_deposit`/`require_vehicle`。
- `crates/world-sim/src/systems/land_system.rs`：矿地落库后的下一轮补登记矿脉。
- `crates/world-sim/src/systems/extraction_system.rs`：矿石按矿脉剩余量截断，写 `SetDepositMined`。
- `crates/world-sim/src/systems/logistics_system.rs`（新建）：造车、装货、选目的地、烧炭、卸货。
- `crates/world-sim/src/systems/trade_system.rs`：有载具时提前退场。
- `crates/world-sim/src/systems/mod.rs`：注册第 46 个系统。

### Forbidden（本工单不碰）

- 不做在途状态：载具一趟运完立刻落在目的地，没有「路上」这个事实（写进 docs/11 的已知偏差）。
- 不做仓储系统：没有人往粮仓里搬货，仓容只是拦得住超量写入，不产生搬运行为。
- 不做载具报废：载具不会消失，旧车只是拉得少。
- 不改界面与投影：载具、矿脉不进 `state_view`，留给 JOB-0107。

## 4. 输入与约束

1. 矿脉储量 = 地块面积份额 × 2 克；两千份额的矿地埋四千克。
2. 一块矿地只登记一条矿脉；`SetDepositMined` 只准变大，且不超过储量。
3. 载具必须由一座**已落成**的、作品种类为 `vehicle` 的建筑派生，一座建筑只派生一辆。
4. 载具位置必须与作品位置一致；载重 = 作品容量 × 完好度 / 10000。
5. 燃料 = `max(载重×2%, 1)` 克木炭；不够就扣五百点完好度，完好度钳 0..10000。
6. 有载具时 `trade_system` 不再搬货，避免同一趟货被两条路搬两次。
7. 所有新代码的注释与提交说明用中文（用户 m10599）。

## 5. 行为提取

| 场景 | 期望 |
| --- | --- |
| 矿地刚划出 | 这一轮只出石头；下一轮 `land_system` 补登记矿脉 |
| 矿脉还有余量 | 采矿量 = min(人头×5×面积/10000, 剩余量) |
| 矿脉采空 | 该地只剩石头 |
| 板车落成 | 下一轮派生出唯一一辆载具 |
| 产地有超目标库存的货 | 装到载重上限，运到缺口最大的地点 |
| 本地有足够的木炭 | 扣 2% 木炭，完好度不变 |
| 本地没有木炭 | 完好度 -500，仍然出车 |
| 车旧了 | 载重按完好度打折 |
| 粮仓超容量 | 拒绝写入 |
| 工坊/磨坊存货 | 容量 0，一律拒绝 |

## 6. 验收命令

```
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

四条都必须 exit 0；金样与六组对照按 verification.md 里记的新值重钉。

## 7. 交付物

- 代码：上表 Owned 全部文件。
- 单测：material 4 条、logistics 6 条、extraction 2 条、applier_validation 3 条。
- 文档：`docs/05` 系统表、`docs/12` 阶段表、`docs/03` 设计与门禁行、`docs/06` CAP、`docs/11` 已知缺口、`README` 段落。
- 本目录的 `contract.md` 与 `verification.md`。

## 8. 风险与回滚

- 风险：`logistics_system` 与 `trade_system` 双轨，载具出现的那一刻物流行为突变。缓解：两条路都有单测，且六组对照里四个臂没有载具，读数不变。
- 风险：矿脉让矿石变有限，铁器链可能更难跑起来。缓解：四千克矿石够挖几十天，且这是刻意要的稀缺。
- 回滚：`git revert` 本工单的实现提交即可回到 `6e2abce` 的世界；schema 17 的旧快照将不再可用（文档已写明）。