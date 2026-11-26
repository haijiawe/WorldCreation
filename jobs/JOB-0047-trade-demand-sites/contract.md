# JOB-0047 — 跨区贸易的冷区盲点（CAP-044）：需求侧读人，不读账本

> 状态：`completed`（**本批施工已完成**）—— 能力判定仍为 **partial**（见 `verification.md` §10）。
> 本批修的是 CAP-044 判「部分」的**首要理由**（`docs/06` §1.1 第一条缺口），
> 不是把 CAP-044 判成「已交付」。其余三条缺口（伪路网、货币通胀、运力未标定）仍未动。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0047 |
| 能力 | CAP-044 商业公会、贸易、运输、货币通胀 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `996c50a` |
| schema 影响 | **无**。`SchemaVersion` 仍 5；没有加字段、没有加 `Mutation`、没有加系统 |
| 注册表影响 | **无**。系统仍 **37**、冲突集仍 **523** |
| 人口基线 | **重测并更新**（`tests/population/baseline.json` 四臂全部重写，一条 band 降为 0 并写明理由） |

## Owned paths（本次只动这些）

- `crates/world-sim/src/systems/trade_system.rs`（`demand_sites` + 三处调用点 + 六条新单测）
- `tests/population/baseline.json`（四臂重测 + `extended_by` + `tundra` 下限）
- `jobs/JOB-0047-trade-demand-sites/**`

## Forbidden paths（本次没有写）

- `crates/world-sim/src/state.rs`、`change.rs`：没有状态字段、没有新 mutation。
- `crates/world-sim/src/systems/mod.rs`：没有新系统。
- 其他任何系统：本批只改 `trade_system`。
- `docs/**`、`README.md`：由本次收口统一改，不散落。

## 五条不可违反的不变量

1. **供给只来自市场**。`surplus` 仍只从 `market_ledgers` 读：没收上来的粮食运不走。**需求**才读人。
   这条不对称是本批的修法本身；测试 `only_markets_supply_grain` 逐条钉住它。
2. **有活人的地点是需求点**，即使它没有账本。`demand_sites` 把这类地点按**空账本**补进需求图。
3. **没有活人的地点不是需求点**。空地点不该被填——`a_location_with_nobody_on_it_gets_no_delivery` 钉住。
4. **目的地缺账本时写账**。落地时 `ledgers.get(..).copied().unwrap_or_default()`，由 `applier` 的
   `ledger_mut` 创建市场与账本；`a_place_with_people_is_a_demand_site_even_with_no_market` 断言
   货真的到了、且账本守恒式仍成立。
5. **账本守恒不变**。`origin.stock -= shipped`、`destination.stock += delivered`、`burned = shipped - delivered`。
   本批没有改这条身份的任何一个字符。

## 冻结项（施工中不改）

- `MAX_SHIPMENT_PER_ROUTE = 120 g`、`LOSS_PER_HOP_BP = 400`、`LEVY_PER_HOP_BP = 200`、
  `MAX_HOPS = 4`、`MAX_EXTRA_HOPS = 3`、`CLEARING_PAYLOAD_LEN = 32`——全部原样。
- `SchemaVersion` 5；系统 37；冲突集 523；两条金样未重生成。
- `hops_between` 仍是**伪度量**（region 序号差），本批**没有**造路网（那是另一条缺口）。
- 货币通胀仍未建模；本批只保证「收了税」而不是「钱的购买力变了」。

## 为什么这不是调参

改动的是**系统的定义域**，不是任何一个概率或阈值：贸易此前能看见的地点集合是
`markets` 的键，现在是有活人的地点集合。`CLIMATE_YIELD_BP[13] = 0`（ice_cap）使那里
永远没有收成、永远没有 market，因此**此前从不可能是目的地**——这不是概率低，是不可能。

## 验收命令（全部必须 exit 0）

```
cargo test -p world-sim --all-targets --no-fail-fast
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test -p worldctl --test golden
just test-population
```

`just test-population` 是本批的**核心验收**：它是唯一能证明「冷区真的被救到」的入口。

## 变异要求

≥6 条真红。证据放 `_mutations/`，驱动脚本 `finally` 无条件还原 + 逐文件 SHA-256 核对，
`post-restore` 必须绿。

## 回滚点

`996c50a`（JOB-0046 收口）。`git reset --hard 996c50a` 即回到「贸易只看市场」的 37 系统 / 523 冲突 /
904 passed 状态——但**人口基线会随之失配**，因为它已被本批重测。
