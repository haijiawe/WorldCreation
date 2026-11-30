# R46 文明层调水（`S7-E3` D1 → D2）

- 状态：**进行中（2026-11-30 立契）**
- 目标格：`S7-E3` 气候/海洋/水文（文明层）
- 目标 D 级：**D2**（代码 + 参数 + 失败路径 + 单测/金样；不做 D3，没有真实调水调度数据）
- 依赖：R6/R8（`WaterNet`）、R42（许可与份额定业务约束）

## 1. 为什么是这一格

`docs/16` §2.1 把 18 个世界层 D1 格分成 A/B/C 三类，`S7-E3` 是 A 类的第一格：

- 水账、份额、许可、蓄水、缺口都已在 S6 层存在（`WaterNet`、`advance_day`、`water.shortage`）；
- `docs/15` 的 `S7-E3` `gap` 只剩「真实 GIS 流域边界与子流域划分」和文明层的跨区治理，前者是数据、后者是机制；
- 文明层要补的机制是**跨子流域调水**：一个子流域缺水、另一个有余量时，水能不能送过去、送多少、路上损失多少、送不到时怎么报缺。

## 2. 允许改 / 不改

**允许改**

- `crates/world-sim/src/water.rs`：`WaterNet` 追加两块数组、`UtilityTransfer`、`plan_transfers`、`apply_transfers`、C/D 断言补项
- `crates/world-sim/src/state.rs`：`SUPPORTED_SCHEMA_VERSIONS`、`SchemaVersion::CURRENT` 33 → 34
- `crates/world-sim/src/applier.rs`：`SetWaterDay` 的校验补两块数组长度与非负
- `crates/world-sim/src/systems/hydrology_system.rs`：日频里接调水（`advance_day` 之后）
- `crates/world-sim/src/civil_water.rs`（新）：文明层调水的计划与执行，独立成模块，不塞进 `hydrology_system`
- `crates/world-sim/src/lib.rs`：注册新模块
- `docs/15-144-grid-audit.csv`：`S7-E3` 行
- `docs/06-feature-matrix.md`：相关 `CAP-*`
- `docs/13-world-engine-core-rewrite.md`：R46 节
- `docs/16-remaining-work-queue.md`：R46 行与 §4 基线
- `jobs/r46-civil-water/**`

**不改**

- `world-domain`（不新增 `Mutation`，调水只改已有 `SetWaterDay` 的值）
- Studio / Tauri / `app-api`（本批不新增 UI，调水结果通过 `water` 投影与 `water.transfer` 事件可见）
- 取水许可、份额、蓄水容量的默认值（R42 已裁定为业务约束，本批不动）

## 3. 设计

### 3.1 状态

`WaterNet` 末尾追加两块，长度 `SUBCATCHMENTS`：

```text
transferred_in_ml_day:  Vec<i64>   // 当日调入各子流域的水量（毫升，≥ 0）
transferred_out_ml_day: Vec<i64>   // 当日调出各子流域的水量（毫升，≥ 0）
```

语义与守恒：

- `transferred_out[from]` 是**从该子流域蓄水取走**的水，`transferred_in[to]` 是**送到该子流域**的水；
- 两者之差是**输水损失**，记进 `lost_ml_day[from]`（与取水损失同一本账）；
- 全流域 `Σ transferred_in ≤ Σ transferred_out`，差额等于新增的输水损失。

### 3.2 调水规则（`plan_transfers`）

1. 对每个子流域算两个数：**缺口** `shortfall[b] = Σ site.shortfall_ml_day`（`site.subcatchment == b`）、**可调余量** `available[b] = max(0, stored[b] − reserve(b))`，`reserve(b) = storage_capacity[b] × RESERVE_PPM / 1_000_000`；
2. 缺口块按 `shortfall` 降序、余量块按 `available` 降序，稳定贪心配对（同值时按块号升序，遍历序确定）；
3. 每对调水量 `volume = min(shortfall, available)`，低于 `MIN_TRANSFER_ML` 不调（避免每块每块地搬 1 毫升）；
4. 输水损失 `loss = volume × TRANSFER_LOSS_PPM / 1_000_000`，到水 `volume − loss` 记 `transferred_in[to]`、`volume` 记 `transferred_out[from]`、`loss` 记 `lost_ml_day[from]`；
5. 送不到的部分留在 `shortfall` 里，**不抹平**；`unserved_ml` 是计划的一个输出，供测试与 `water.transfer` 事件使用。

### 3.3 参数（全部 SEEDED，设计默认）

| 参数 | 值 | 依据 |
|---|---:|---|
| `TRANSFER_LOSS_PPM` | 50,000（5%） | 明渠/管道长距离输水损失的量级参照；不是实测 |
| `RESERVE_PPM` | 100,000（10%） | 生态/应急预留；设计默认 |
| `MIN_TRANSFER_ML` | 1,000,000（1 m³） | 低于 1 m³ 的调水不值得记账 |

三个参数都写进 `water.rs` 的常量并在 `CALIBRATION.md` 记一笔：这是**业务约束/量级参照**，不是实测。

### 3.4 闭合断言

`closure_error` 的 C 断言从

```text
abstracted[b] == supplied[b] + lost[b]
```

改为

```text
abstracted[b] + transferred_in[b] == supplied[b] + lost[b] + transferred_out[b]
```

`closure_error_against` 的 D 断言从

```text
runoff[b] − abstracted[b] − to_channel[b] == ΔS[b]
```

改为

```text
runoff[b] − abstracted[b] − to_channel[b] − transferred_out[b] + transferred_in[b] == ΔS[b]
```

两条都保持容差 0；调水守恒由这两条一起兜住。

### 3.5 事件

日频里每个实际调水对发一条 `water.transfer`：

```text
payload: from(u8) | to(u8) | volume_ml(i64) | loss_ml(i64) | unserved_ml(i64)
```

`caused_by` 留 `None`（与 `water.shortage` 同口径：调水是规则裁决，不是某条事件引起）。

### 3.6 接入点

`hydrology_system::run` 在 `advance_day` 之后：

```text
let ledger = advance_day(...)?;
let transfers = civil_water::plan_transfers(&ledger.water);
let ledger = civil_water::apply_transfers(ledger, &transfers)?;
emit_shortages(...)?;      // 调水之后再报缺，缺口才是「调完还差多少」
emit_transfers(...)?;
SetWaterDay { value: ledger.water }
```

`emit_shortages` 必须在 `apply_transfers` 之后：否则报的是调水前的缺口。

## 4. 验收

1. **单测**（`water.rs` + `civil_water.rs` 内嵌）：
   - 一块缺水、一块有余量 → 调水量 = `min(缺口, 余量)`、`transferred_in/out` 与 `lost` 对齐；
   - 余量不足 → `unserved_ml > 0`，缺口不抹平；
   - 无余量 → 不调水，`transferred_*` 全零；
   - C/D 断言在调水后仍 `None`；
   - `transferred_in/out` 长度不是 25 → `closure_error` 报错。
2. **真实世界**：
   - 默认 28 人 seed 1 一年：`state_hash` 变、`water` 年度摘要的 `transferred_*` 可读；
   - 1000 人 seed 20261129 1,000 tick：至少有一次真实调水或明确 `unserved=0`（取决于缺口）；
   - 两档 `replay` `first_divergence=null`。
3. **六臂**：`just test-population` 计数/逐地点/粮食/运输逐位不变，只重钉六条 `state_hash`；若不成立，在 `verification.md` 写清哪一项变了、为什么。
4. **门禁**：全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 绿；`just check-generated` / `check-repo-map` / `check-boundaries` / `check-assets` 绿；`npm run typecheck` + `npm run test` 绿。
5. **文档**：`docs/15` 的 `S7-E3` 升 D2 并改四个证据字段；`docs/06` 相关 CAP；`docs/13` R46 节；`docs/16` §2.1 与 §4。

## 5. 回滚

- 删 `crates/world-sim/src/civil_water.rs`、撤销 `lib.rs` 注册；
- `WaterNet` 删两块数组、`SchemaVersion` 回 33、`applier` 校验回退；
- 删 `water.transfer` 事件与 `EVENT_KIND_WATER_TRANSFER`；
- `docs/15` 的 `S7-E3` 回 D1；六条 `state_hash` 回 `jobs/r45-thousand-desktop/verification.md` 的读数。

## 6. 风险

- **schema 34 会让 R45 的 1000 人快照失效**：`SUPPORTED_SCHEMA_VERSIONS` 只支持 34 后，R45 存档被拒；这是既有惯例（R26–R29 每次升 schema 都这样），在 `verification.md` 记明。
- **调水会改全部世界的哈希**：六臂必须重钉；如果某项计数变了，先查是不是「调水把缺口补上 → 粮食/运输变化」，那是机制生效而不是回归。
- **5% 损失率是量级参照**：不许写成实测；`gap` 里保留「真实输水损失率未校准」。
