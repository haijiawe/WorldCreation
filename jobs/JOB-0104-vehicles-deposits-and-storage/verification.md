# JOB-0104 验收记录：载具、矿脉与仓储

记录时间：2026-11-24（会话内实测）。仓库 `D:\WorldCreation`，实现提交见 §8。

## 1. 这一单要证明什么

矿脉是有限的、载具是从作品派生的、物流在有车时换轨、仓容拦得住、燃料与磨损有真实后果。五条缺一条，物质层就还停在「有数据没规矩」的阶段。

## 2. 已实测

### 2.1 交付物

| 文件 | 改动 |
| --- | --- |
| `crates/world-domain/src/id.rs` | `Deposit = 15`、`Vehicle = 16`，冻结测试全部改到 17 种 |
| `crates/world-sim/src/material.rs` | `Deposit`/`Vehicle` + `deposit_reserve_for` + `vehicle_capacity` + `vehicle_fuel_for` |
| `crates/world-sim/src/state.rs` | `Material.deposits`/`vehicles` 两张表与 `deposits_at`/`vehicles_at` |
| `crates/world-sim/src/change.rs` | 四条变异 ordinal 48..=51 |
| `crates/world-sim/src/applier.rs` | 四条校验/落地 + 仓容拦截 + `require_deposit`/`require_vehicle` |
| `crates/world-sim/src/systems/land_system.rs` | 矿地下一轮补登记矿脉 |
| `crates/world-sim/src/systems/extraction_system.rs` | 矿石按剩余量截断并写 `SetDepositMined` |
| `crates/world-sim/src/systems/logistics_system.rs` | 新建，第 49 号系统 |
| `crates/world-sim/src/systems/trade_system.rs` | 有载具时退场 |
| `crates/world-domain/src/version.rs` | `SchemaVersion` 16 → 17 |
| `crates/world-store/src/snapshot.rs` | 支持表 `&[17]`，不支持版本样本挪到 18 |

### 2.2 标定

| 数 | 值 | 依据 |
| --- | --- | --- |
| `DEPOSIT_RESERVE_G_PER_AREA_BP` | 2 | 两千份额矿地埋四千克矿石，满员一天五十克，够挖八十天 |
| `VEHICLE_START_CONDITION_BP` | 10,000 | 新车完好 |
| `VEHICLE_WEAR_BP_PER_TRIP` | 500 | 没炭硬跑一次掉二十分之一寿命 |
| `VEHICLE_FUEL_GOOD` | 25（木炭） | 冶炼链已经在烧炭，物流跟着烧同一件东西 |
| `VEHICLE_FUEL_BP` | 200 | 一趟烧载重的百分之二 |
| 载重 | 作品容量 × 完好度 / 10000 | 板车 200、船 600、飞机 300 |

### 2.3 变异

| 变异 | ordinal | aggregate | 说明 |
| --- | --- | --- | --- |
| `FoundDeposit` | 48 | deposit | 矿地落库后登记矿脉 |
| `SetDepositMined` | 49 | deposit | 累计已采绝对值，只准变大 |
| `CommissionVehicle` | 50 | vehicle | 从落成作品派生载具 |
| `SetVehicleCargo` | 51 | vehicle | 写位置、货舱与完好度 |

### 2.4 单测

material 4 条（`cargo test -p world-sim --lib material` 15 passed）：

- `a_mine_holds_two_grams_of_ore_per_share_point`：两千份额 → 四千克。
- `a_deposit_runs_out_and_then_stays_empty`：剩余量递减到零后 `is_exhausted`。
- `a_cart_carries_its_capacity_times_its_condition`：载重 200 在完好度 10000/5000/0 下分别是 200/100/0。
- `a_trip_needs_a_small_share_of_fuel_in_charcoal`：运 200 克要 4 克炭，运 1 克与运 0 克都要 1 克。

logistics 6 条（`cargo test -p world-sim --lib logistics` 6 passed）：

- `a_built_cart_is_commissioned_once`：一座落成板车棚只派生一辆车，已有车不再派。
- `a_cart_carries_the_surplus_to_the_hungriest_place`：产地 2000 → 1800，目的地 0 → 200。
- `a_trip_burns_charcoal_when_there_is_some`：100 克炭 → 96，完好度仍是 10000。
- `a_cart_without_fuel_loses_condition`：没有炭，完好度 10000 → 9500。
- `a_worn_cart_carries_less`：完好度 5000 只拉 100 克。
- `an_empty_surplus_makes_no_trip`：库存正好等于目标库存时不出车。

extraction 2 条新增（`cargo test -p world-sim --lib extraction` 6 passed）：

- `a_mine_without_a_vein_yields_only_stone`：没有矿脉的矿地只出石头。
- `a_spent_vein_stops_giving_ore`：脉里只剩三克，这一天只挖三克，石料照常。

applier 3 条新增（`cargo test -p world-sim --test applier_validation` 7 passed）：

- `a_granary_refuses_more_than_its_capacity`：存 2001 克拒、2000 克过。
- `a_workshop_has_no_room_for_anything`：工坊容量 0，一律拒。
- `a_cart_refuses_more_than_it_can_carry`：装 201 克进载重 200 的车被拒。

### 2.5 一个必须解释的落地顺序

第一次接入时 `retention` 集成测试报 `DanglingReference { aggregate: "deposit", field: "parcel" }`：applier 按 `(aggregate_kind, subject)` 排序落地，`"deposit"` 排在 `"parcel"` 前面，同一次变更里既开矿地又开矿脉，矿脉就会指向一块还没落库的地。改成**下一轮补登记**：矿地落库的那一轮只出石头，下一轮 `land_system` 巡检时再登记矿脉。代价是矿地晚一天有脉，收益是顺序永远成立。

### 2.6 金样重钉

| 金样 | 旧 | 新 |
| --- | --- | --- |
| 冲突表 | 684 | **715** |
| kernel-vectors | 48 向量 / 3,864 B | **50 向量 / 4,086 B** |
| `domain.entity.kind_15` / `kind_16` | 无 | deposit / vehicle 两条 |
| command blake3 | 4cc96db7… | **b330ae1d816584defc892ec96899aa7abe720c701d9b5dd84166614724aaa0ca** |
| proposal blake3 | abf8d677… | **ba1af1a5010d03c95c09ef87c04d28f102156447c2e2097eb31ceb8b6c6dc278** |
| 物化哈希 | e3441f2e… | **3bc505041ae9d044265bfcb8e9e2c45591118b7be1c565b957ce19915160d65d** |
| world-golden | 234 向量 | 零 diff（内容包没动） |

### 2.7 六组对照

六组的存活、出生、死亡、地点、运输**全部逐位不变**，只有 `state_hash` 全部换新（schema 17 与两张空表）：

| 组 | 存活/出生/死亡 | state_hash |
| --- | --- | --- |
| trade_off | 691/20/329 | 239f6065 → c6e7e8c8 |
| trade_on | 929/65/136 | 71af2653 → e2a3721f |
| movement_on | 932/65/133 | e4d1475e → 6d6ac569 |
| world_live | 980/12/32 | 4d8ed6db → 7cc5ce47 |
| forage_only | 976/36/60 | 40521b8c → 317c1916 |
| nature_live | 913/65/152 | 15977096 → f348152e |

`baseline.json` 的 `job` 改为 `JOB-0104`，`reason` 追加中文段说明「空的表不改变任何一个仿真事实」。

### 2.8 计数点

- census `core.len()` 25 → **26**、`ABSENT_SYSTEM_IDS.len() + 29` → **+30**、清单加 49。
- coverage `CORE` `[u16; 23]` → **`[u16; 24]`**，末尾加 49。
- `registry_validation.rs`：`registry.len()` 45 → **46**，冲突数 **715**。

### 2.9 门禁

四条门禁全部 exit 0，实测（2026-11-24）：

| 门禁 | 结果 | 实测细节 |
| --- | --- | --- |
| `just verify` | exit 0 | 189 段 / **3,549 passed** / 0 failed / 9 ignored（JOB-0103 是 3,534，+15 = material 4 + logistics 6 + extraction 2 + applier 3）；contracts 27；studio 79 文件 / 1,166；python 689 / 21.33 s；ui-class 865 / 743；kernel-vectors **50 向量 / 4,086 B**；world-golden 234 向量零 diff |
| `just test-population` | exit 0 | 9 段 / **21 passed**，各段合计 **84.9 s**（baseline 37.04 + budget 32.32 + coverage 0.79 + migration 11.17 + money 1.63 + movement 1.93） |
| `just test-replay` | exit 0 | **16 + 4**（session_persistence 16、worldctl golden 4，含 `realistic_earth_seed_one_matches_the_golden_digest`） |
| `just test-e2e-rebuild` | exit 0 | `E2E SMOKE: PASS exe=studio-host.exe ready_in=0.68s`，freshness ok、exit 0 |

本轮修掉的两处门禁失败：

1. `cargo clippy -D warnings` 报了六条 `collapsible_if`，全部在 `crates/world-sim/src/systems/logistics_system.rs` 的测试里（502/515/541/551/570/591 行），改成 let-chain 后全绿。
2. 更早一次 `cargo test -p world-sim` 里 `tests/retention.rs:429` 报 `the arm advanced no ticks at all`——真正原因是矿脉落在矿地之前造成的 `DanglingReference`，见 §2.5，不是门禁本身的问题。

## 3. 推断

- 四千克矿石对现有冶炼链够用：一天五克、一炉要十克，八十天能炼四十炉，铁器不会因为矿脉而断供。
- 载具换轨在真实世界里影响很小：板车四百料、一天一趟，而田块与野生采集才是粮食主线。
- 没有在途状态对读数没有可测影响：六组在换轨前后完全相同。

## 4. 未验证

- 没有测过「矿脉采空之后世界怎么走」的长跑：八十天是三十万 tick，超出常规门禁时长。
- 没有测过船与飞机：它们需要更大的工程链（船坞、机场）与更多材料，当前生成器不保证划得出。
- 没有测过多辆载具同时抢同一批货的分配顺序（按货号升序、按目的地缺口取最大，平局取 id 小，代码如此但只有单测覆盖单辆）。
- 没有测过 schema 17 与旧快照的兼容（不支持旧版本是设计如此）。

## 5. 偏差

1. **矿脉晚一天登记**：为了避开 aggregate 排序造成的悬挂引用，见 §2.5。
2. **没有在途状态**：载具一趟运完立刻落在目的地，中间没有「路上」这个事实。地图上看不到车在动。
3. **仓容只是拦截，不产生搬运**：没有人会主动把粮食搬进粮仓；仓容只在有人写超量时拒绝。
4. **载具不报废**：旧车只是拉得少，永远不会消失，因为作品还在。
5. **燃料只有木炭一种**：马与牛不吃饲料拉车，这一单没做畜力运输。

## 6. 剩余风险

- `logistics_system` 与 `trade_system` 双轨：世界拥有第一辆车的那一刻，物流从「只搬粮、肩挑 120 克」变成「搬所有货、按载重」，这是一个突变，六组对照里没有一组跨过这条线。
- 仓容拦截只认 `kind == "granary"`，其余作品的 `capacity` 被当作 0；将来若给工坊加仓储，需要同步改这里。
- 矿脉只登记 ORE，别的矿（煤、铁）还没有脉；`GoodId::COAL` 目前只能靠采集。
- 载具派生依赖「作品已落成」这一事实；若将来允许拆建筑，载具会指向一座不存在的作品。

## 7. 复核入口

- 储量与载重：`crates/world-sim/src/material.rs` 的 `deposit_reserve_for`、`vehicle_capacity`、`vehicle_fuel_for` 与 4 条单测。
- 落地顺序：`crates/world-sim/src/applier.rs` 的 `plan()` 排序键与本文件 §2.5。
- 换轨：`crates/world-sim/src/systems/trade_system.rs` 开头的提前返回与 `logistics_system.rs` 全文。
- 金样：`tests/kernel-vectors/golden/kernel-vectors.txt`、`tests/population/baseline.json`、`crates/app-api/src/materialise.rs` 的常量。

## 8. 绑定

实现提交：`5f9df6ad2df275a0f55af293cf3f53c10cfa8a6d`（JOB-0104：车能拉货了，矿会挖完，28 文件 +2,194/−63）。

上一条提交是 JOB-0103 的绑定提交 `6e2abce`；本单的回滚点因此是 `6e2abce`——`git revert 5f9df6a` 或者 reset 到那个点都能回到「没有矿脉、没有载具、仓容不拦」的状态。

本文件（verification.md）里的数字全部来自上面那条实现提交的工作树：四条门禁在提交前跑完，提交只包含代码、金样与文档，没有再动过任何被门禁断言过的字节。