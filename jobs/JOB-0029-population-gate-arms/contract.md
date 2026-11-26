# JOB-0029 人口门禁补臂（movement / forage 两臂）

> 状态：**completed（判定 partial）** 2026-11-17。契约由主理人冻结；本 job 由 `u-pop-arms` 交付 census 库那一半、主理人接续补齐四臂与门禁测试。验收记录见 `verification.md`（§7 列了八条未验证）。

## 1. 为什么必须做

`just test-population` 现在只钉两条臂，`tests/population/baseline.json` 的 `world` 段写死：

```json
{ "archetype": "realistic_earth", "seed": 1, "beings": 1000, "ticks": 1000,
  "spawn": "even", "movement": false, "forage": false }
```

**两条臂都是 `movement:false / forage:false`。** 而 JOB-0023（人口承载上限）修的正是
`crates/world-sim/src/systems/movement_system.rs` 里的 `Forage` 与 `Socialize` 目的地选择。
也就是说：**门禁守的那条代码路径，和导致 99.96% 人口挤在一个点的代码路径，不是同一条。**
JOB-0023 的 verification §10.2 已把它记为覆盖缺口，本 job 就是补这个缺口。

## 2. 范围（只准做这些）

1. `tests/population/**`：让 harness 能跑参数化的四臂而不是写死两臂。
2. `tools/dev/worldctl/src/census.rs`：只准改**为了能表达新臂所必需**的地方
   （例如把 `registry(trade, movement)` 的 flag 扩成能同时表达 `forage`，
   或让 `run(&Parameters)` 接受 `forage`）。**不许改变既有臂的任何可观察输出。**
3. `justfile`：只准改 `test-population` 这一条 recipe（如果确实需要）。
4. `jobs/JOB-0029-population-gate-arms/**`：本 job 的两份文档。

**禁改**：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、
`crates/app-api/**`、`apps/**`、`docs/**`、`README.md`、`tools/dev/worldctl/src/` 下除
`census.rs` 之外的任何文件。

## 3. 必须新增的两条臂

在保留现有两条 `market-only` 臂**逐位不变**的前提下，新增：

| 臂名 | `trade` | `movement` | `forage` | 它要回答的问题 |
| --- | --- | --- | --- | --- |
| `trade_off`（既有，不动） | off | off | off | 市场作为唯一食物通道时的生存率 |
| `trade_on`（既有，不动） | on | off | off | 跨区贸易把它改善了多少 |
| **`movement_on`** | on | **on** | off | 迁徙会不会把人口堆到一个点（JOB-0023 的病灶） |
| **`world_live`** | on | **on** | **on** | 全开时的人口曲线（对外宣称的那一组数字） |

`world_live` 必须能复现主理人在 JOB-0023 后亲手跑出的那一组（用于交叉验证，不是硬编码）：
`census --seed 1 --beings 1000 --ticks 1000 --trade on --movement on --forage on`
→ `alive 859 / births 6 / deaths 147`、
`state_hash df44b12398ae3a23821415f0e8331130b303df4bcadd2cab174ac15df6b5e354`、
最大聚居点 `tropical_rainforest site 1 = 99`（**11.5%**，不得回到 99.96%）。

## 4. 每一条臂都必须带的三样东西

1. **数值**：`alive` / `births` / `deaths` / `deaths_by_location` / 最大聚居点及其占比 / `state_hash`。
2. **容差与理由**：每条容差都要有 >40 字符的理由，写清「这个带宽为什么是这个宽度」
   （继承 JOB-0017 的既有写法，见 `tests/population/baseline.json` 的 `tolerance` 段）。
   不允许出现「为了让它过」而放开的容差。
3. **守恒断言**：`identity_holds()` 必须成立（`beings + births - deaths = alive`）。

## 5. 两条硬护栏（这是本 job 的核心风险）

- **既有两条臂的 `state_hash` 必须逐位不变**。改了 `census.rs` 而让 `trade_off`/`trade_on`
  的输出变化 = 你把测量工具改坏了，不是修好了门禁。这一条要用测试或显式断言守住。
- **新增臂的基线必须由本仓库的门禁复现**，不许继承「某个 agent 在某个私有 target 里跑出来的数」。
  基线文件的 `measured_from` 段必须写清楚是哪个入口、哪个提交。

## 6. 判定标准

- `just test-population` exit 0，四臂全绿。
- 四条臂的 `state_hash` 至少在两次连续运行中相等（确定性）。
- `tests/population/baseline.json` 的 `world` 段结构要能表达四条臂（可以改成 `arms: [{name, flags, …}]`，
  但**不许**丢掉任何既有的容差理由）。
- 若新增臂暴露出**产品缺陷**（例如 `movement_on` 又挤回 99%），**不许**把容差放宽掩盖它：
  如实记录、判定本 job 为「部分」，并把缺陷写进 verification 的「发现的产品缺陷」一节。

## 7. 交付物

- `jobs/JOB-0029-population-gate-arms/contract.md`（本文的施工副本，状态改为 in progress）
- `jobs/JOB-0029-population-gate-arms/verification.md`：基线提交、四臂原始 JSON 输出、
  既有两臂 hash 不变的证据、变异测试（至少 3 条：例如「把 movement 臂的 flag 写回 false」
  「去掉最大聚居点占比断言」「容差放宽到必然通过」）、判定、未验证项。

## 8. 派发前置条件

**必须等 `crates/world-sim/**` 上的一切在飞工作落地并静默后再派发**，否则基线会
在一个半改的树上测量，数字无法由提交复现。派发时主理人告诉施工单元当前 HEAD。
