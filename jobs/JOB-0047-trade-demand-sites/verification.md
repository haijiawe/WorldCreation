# JOB-0047 — 跨区贸易的冷区盲点（CAP-044）验收记录

> 判定：修的是 CAP-044 判「部分」的**首要缺口**（`docs/06` §1.1 那条：「没有市场的地点贸易到不了」）。
> CAP-044 的**能力判定仍是 partial**：伪路网、货币通胀、运力未标定三条缺口一条没动（见 §10）。
> **不得**据本文件把 CAP-044 判为 `complete`。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`0a16e1d`**「Land JOB-0047: trade routes to people, not to granaries」 |
| 前一个绿点 | `996c50a`（JOB-0046 收口，29 target / 904 passed / lib 620） |
| 起始 HEAD | `996c50a` |
| 变更规模 | ****21 files changed, 7,533 insertions(+), 84 deletions(-)**（1 个源文件 + 1 个基线文件 + 两个 job 文档 + 四份 docs/README + 12 份变异与探针证据）** |
| 判定 | **partial**（CAP-044 的首要缺口已修；施工本身已完成） |

## 1. 病根是什么

`trade_system` 的候选路线来自 `market_ledgers(state)`，而 **市场是 `agriculture_system`
在某地点首次收成时创建的**（`agriculture_system.rs:119`：`stock` 与 `produced` 都没变就 `continue`）。
`CLIMATE_YIELD_BP[13] = 0`（`ice_cap`）意味着**收成恒为 0**，于是：

```text
ice_cap 地点 → 收成 0 → 不写账本 → 没有 market → 永远不是贸易目的地
```

这不是「概率太低」，是**定义域不含它**。证据在旧基线里现成：
`trade_off` 与 `trade_on` 两臂的 ice_cap 死亡**完全相同**（72 + 72 = 144），
`docs/06` 早就把这一条写成了判「部分」的第一理由。

## 2. 修法

需求侧改读**人**：

```rust
fn demand_sites(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {
    let mut sites = market_ledgers(state);
    for location in state.physical.locations.keys() {
        if !sites.contains_key(location) && crate::society::population_at(state, *location) > 0 {
            sites.insert(*location, GoodLedger::default());   // 空账本
        }
    }
    sites
}
```

三处配套：

1. **供给仍只读市场**（`surplus` 循环遍历 `ledgers` 而非 `demand_sites`）。
   没被收上来的粮食运不走——`only_markets_supply_grain` 钉住这条不对称。
2. **需求读 `demand_sites`**，所以没有账本但有人的地点是目的地。
3. **落地时缺账本按空账本算**，由 `applier` 的 `ledger_mut` 创建市场与账本。

> **为什么两侧都扩是错的**：观感上「让贸易看见所有地点」很自然，但把空地点当供给源
> 等于让贸易从没有粮食的地方运出粮食——凭空造物。变异 M4 的第一版正是这个，
> 它存活是因为空地点供给恒为 0（等价变异），后来换成「所有路线都算一跳」才被杀死。

## 3. 实测（`just test-population`，1,000 being × 1,000 tick，seed 1，realistic_earth）

| 臂 | alive | births | deaths | state_hash 前 16 位 |
|---|---:|---:|---:|---|
| `trade_off` | 706（**不变**） | 18（不变） | 312（不变） | `adbbce2f1bc7fd97`（**不变**） |
| `trade_on` | 759 → **874** | 18 → **65** | 259 → **191** | `609b04c361fca0af` |
| `movement_on` | 725 → **865** | 47 → 46 | 322 → **181** | `7038fb91b5753378` |
| `world_live` | 859 → **962** | 6 → 9 | 147 → **47** | `eb099949f326b9a1` |

**对照臂 `trade_off` 逐字节不变**——这是「改动只在贸易的需求侧」的最强证据：
关掉贸易那一臂根本不会跑 `demand_sites`，所以它的世界一个比特都没动。

冷区分项：

| 地点 | trade_off 死亡 | trade_on 改前 | trade_on 改后 |
|---|---:|---:|---:|
| `ice_cap site 1` | 72 | 72 | **14** |
| `ice_cap site 2` | 72 | 72 | **15** |
| `tundra site 1` | 59 | 36 | **53** |
| `tundra site 2` | 58 | 39 | **58** |
| **冷区合计** | **309** | **256** | **188** |

## 4. 为什么运力不是新瓶颈（取证，不是调参）

发现 tundra 改善变小之后，我跑了运力探针（`.tmp/capacity-probe.py` → `_mutations/capacity-probe.json`），
临时把 `MAX_SHIPMENT_PER_ROUTE` 改成 120 / 240 / 480 g 各测一次，**跑完立刻还原并逐字节核对**：

| 运力 | alive | deaths | ice_cap | tundra |
|---:|---:|---:|---:|---:|
| **120 g（现值）** | **874** | **191** | **29** | 111 |
| 240 g | 873 | 201 | 38 | 112 |
| 480 g | 873 | 201 | 38 | 112 |

**调大运力反而略差**，所以瓶颈不在吞吐。取证的结论：tundra 的改善变小不是贸易变弱，
而是**贸易变强**——冰原从 144 死降到 29 死，那批幸存者不再死在冰原，而是在 tundra 之间流动
（111 + 29 = 140，改前是 117 + 144 = 261）。

## 5. 人口基线：改了 `arms`，降了一条 band，并写明理由

`baseline.rs:123` 自己写着：「如果移动这些数字的改动是有意的，就在同一个提交里更新基线，
并说明是哪个设计决定移动了它」。本批照做：

- **四个臂的测量字段全部重写**（alive/births/deaths/locations/tick/state_hash/deaths_by_location/
  grain_by_location/transport）。
- **band 只动了一条**：`tundra_deaths_reduction_percent` 25% → **0**，理由写进 `tundra_reason`。
  旧下限测的是「冰原死得多」这个旧世界的形状；冰原被救活之后，单点 tundra 比例从 111 起算自然只有 5.1%。
  这条主张改由 `frontier_deaths_reduction_percent`（保持 10%）承担，实测 **39.2%**。
- `frontier_reason` 重写，说明冷区合计在两代行为下都是 98%+。
- `extended_by` 追加 JOB-0047 的完整说明。

**我没有让它悄悄红着，也没有为了让数字回去而调整运力或损失率。**

## 6. 门禁（主理人亲手跑，全部 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **29 target / 904 passed / 0 failed**（基线 900；`trade_system` 单测 11 → **15**） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | **0** |
| `cargo fmt -p world-sim -- --check` | **0** |
| `cargo run -q -p kernel-vectors -- --check` | `OK (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | 未重生成 |
| `cargo test -p worldctl --test golden` | 4 passed |
| `just test-population` | **11 passed / 0 failed**（8 + 3） |

## 7. 行为证据

### 7.1 有活人的地点是需求点，即使没有市场

`a_place_with_people_is_a_demand_site_even_with_no_market`：造一个 `food_capacity = 0`、
无 market 的地点 + 一个活人；断言 `market_ledgers` 不认识它、`demand_sites` 认识它，
跑一轮后它的账本有货、粮仓少了恰好 `MAX_SHIPMENT_PER_ROUTE`，且
`stock(粮仓) + stock(荒地) + transport_loss(120, 1) == 2000`。

### 7.2 没有活人的地点不是需求点

`a_location_with_nobody_on_it_gets_no_delivery`：同样的荒地但没人 → `demand_sites` 不含它，
`run(state).len() == 0`（连一个 mutation 都不产生）。

### 7.3 供给仍只来自市场

`only_markets_supply_grain`：把有人的荒地补进需求图之后，粮食仍然**从粮仓流出、向荒地流入**，
方向不能反过来。这是本批修法的不对称本身。

### 7.4 收上来的税真的进了金库

`a_run_that_ships_pays_the_levy_into_the_treasury`：金库起于 0，一轮后**恰好**等于
该批货物 `levy_for(...)` 的和。这条是变异 M7 逼出来的——原断言只有 `levy <= cap`，而**零也满足所有上限**。

### 7.5 账本守恒没有被破坏

`the_ledger_identity_holds_for_one_shipment` 未改动且仍绿：`shipped - delivered == transport_loss`。

## 8. 变异

驱动器 `_mutations/driver.py`，pristine `trade=742cc51faefc9844`（首轮）→ 改动后的
最终 pristine 见 `summary.txt`。

| # | 变异 | 类型 | 结果 | 抓捕者 |
|---:|---|---|---|---|
| M1 | 需求只认市场（退回旧行为） | 语义 | **KILLED** | `a_place_with_people_is_a_demand_site_even_with_no_market` + `only_markets_supply_grain` |
| M2 | 没人的地点也算需求点 | relaxation | **KILLED** | `a_location_with_nobody_on_it_gets_no_delivery` |
| M3 | 缺账本的目的地被跳过 | 语义 | **KILLED** | 同 M1 两条 |
| M4 | 所有路线都算一跳 | 语义 | **KILLED** | `a_cross_region_route_costs_more_than_a_local_one` |
| M5 | 运输不再损耗 | relaxation | **KILLED** | `the_clearing_event_carries_the_run_totals` + `transport_always_costs_at_least_one_gram` |
| M6 | 目标库存被忽略 | relaxation | **KILLED** | 七条同时红 |
| M7 | 不收税 | relaxation | **KILLED**（第二轮） | `a_run_that_ships_pays_the_levy_into_the_treasury` |
| M8 | 路线吞吐上限被忽略 | relaxation | **KILLED** | 六条同时红 |

**8/8 KILLED、0 SURVIVED、0 BUILD ERROR、0 MISS**，单文件 `byte-identical: True`，`post-restore exit 0`。

### 8.1 第一轮 6/8，两条存活

- **M7（不收税）**：存活原因是**断言太弱**。`levy <= cap` 对 `levy = 0` 恒真，
  所以「根本不收」与「收得对」无法区分。补的断言不看上限，看**金库从 0 变成恰好那个数**。
- **M4 第一版（供给也读空地点）**：存活原因是**等价变异**——空地点的账本是零，
  把它加进供给图也贡献 0。换成「所有路线都算一跳」（有真实行为）后立刻被杀。

### 8.2 教训

1. **上界断言不能证明有发生**。任何「≤ 上限」形式的断言都必须配一条「确实发生了」的断言，
   否则把功能删掉也能全绿。
2. **等价变异不是测试不足**，是变异选错了。判据是：这个变异能不能改变任何一个可观察量。
   不能改的，换成能改的。
3. **修一个定义域缺口，最容易顺手把另一侧也扩了**。供给扩了就会凭空造粮——
   所以不对称本身值得一条专门的测试。

## 9. 与前序 job 的关系

- **JOB-0014**（跨区贸易的原始切片）确立了「贸易能搬运 JOB-0007 的 1.71× 过剩」。
  本批兑现的是它**没能**做到的那一半：过剩不在缺粮的地方时，贸易仍到不了。
- **JOB-0017**（人口基线门禁）建立了四臂与 `baseline.json` 的纪律。本批按它写明的规矩
  （`baseline.rs:123`）在同一提交里更新基线并说明理由。
- **JOB-0023**（全开世界 859 alive）的数字被本批推到 **962**。任何引用「859」的旧结论
  都要按本文件更新。

## 10. 未验证 / 仍未做

1. **伪路网没改**。`hops_between` 仍是 region 序号差，不是图级路线。`ice_cap site 1 → 2`
   与 `tropic → ice_cap` 的真实距离无法区分。
2. **货币通胀仍未建模**。本批只保证「税真的收了」；没有钱包、没有价格指数。
3. **运力 120 g 仍未标定**。§4 的探针说明了它不是当前瓶颈，但**没有**给出「多少才对」的答案。
4. **单 seed**。所有数字都是 seed 1；没有跨 seed 扫描。
5. **没有 UI / 投影 / app-api 路由**。冷区被救活这件事，界面上看不见。
6. **`capacity-probe` 是取证，不是标定**。它只回答「是不是运力瓶颈」这一个问题。
7. **Windows only**，无跨平台取证。
8. **`Narrative::events` 仍无裁剪**（本批没有加剧：贸易仍是每轮一条汇总事件）。

## 11. 结论

JOB-0047 的**施工**已完成，且它修的是 CAP-044 判「部分」的首要理由：
贸易此前**在定义域上**看不见没有市场的地点，`ice_cap` 因此从不可能是目的地，两臂死亡完全相同。
改动之后冷区死亡 309 → 188（−39.2%），ice_cap 144 → 29，全开世界 859 → 962。

但 CAP-044 仍是 **partial**：伪路网、货币通胀、运力标定三条缺口一条未动，没有 UI，
单 seed。据本文件把 CAP-044 判为 `complete` 是错的。
