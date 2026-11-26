# r5b-water-to-crop 契约：把作物这一环接到水账上

> 按照 `jobs/_templates/contract.md` 填；本批是 R5b 的第 1 次运行（上限 3 次）。

## 1. 身份与状态

- job_id：`r5b-water-to-crop`
- 状态：in_progress
- owner：`r5b-water-to-crop`（R5b 子代理）
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R4（`state.hydro.basin`）、R6（`state.water`）、R5a（`explain` 的因果追查）
- 是否可与其他 job 并行：no；原因：改 `farming_system` 的收成会改人口轨迹，`tests/population/baseline.json` 只能有一个持有者
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

给定一个缺水日，六环（降雨 → 土壤水 → 产流 → 取水上限 → 供水/缺口 → 作物 → 价格）里**作物
这一环不再是断的**：`state.water.sites[loc]` 的供给真的折减收成；`worldctl explain` 能逐环
打印那一天的六个数值并标明每一环的证据类型。

### 对应 capability

- `CAP-044`（世界仿真主链：物质/人口/经济随水变化）
- S<流域>/E<农业>：作物供水从「地块 + 气候常数」升级为「气候/地块上限 × 水账满足率」

### 非目标

- **不改价格**：`market_system` 是库存纯函数，本批一行不动。价格环以「库存 + 报价」只读旁证的形式出现。
- **不发新事件**：降雨、产流、供水都不是事件，本批不伪造它们的 `caused_by`。
- **不动 schema、不动生成物**：`world-domain` / `world-store` / `world-gen` / `world-hydro` 一行不改，`SchemaVersion` 仍 24。
- **不重钉基线**：`tests/population/baseline.json` 一个字不改（属主是 lead）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/systems/farming_system.rs
crates/world-sim/src/systems/hydrology_system.rs
tools/dev/worldctl/src/explain.rs
tools/dev/worldctl/src/cli.rs
tools/dev/worldctl/src/commands.rs
jobs/r5b-water-to-crop/contract.md
jobs/r5b-water-to-crop/verification.md
```

实际只改了前六个中的五个（`commands.rs` 无改动），见 `verification.md` §2。

### Forbidden paths（即使相关也不改）

```text
crates/world-gen/**       crates/world-domain/**   crates/world-store/**
crates/world-hydro/**     tests/world-golden/**    tests/population/baseline.json
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**。
  - `WaterNet` 结构一字不动（因此不升 schema）；
  - 不改任何 RNG 抽取顺序（`daily_rain` 两次抽取保持原样）；
  - 不改 tick 顺序与阶段（`farming_system` 仍 `Stage::ResolveDomains`，读 lens 不变）。
- 改变的是**数值语义**：`state.water.sites[*].demand_ml_day` 从「只有生活用水」变成
  「生活 + 农业」。这是 README 口径之外的隐性口径变更，必须写进文档，不得含糊。

## 4. 输入与约束

- 必读文档：`docs/13` §R5、`docs/14:236`（缺环显式报缺）、`AGENTS.md` §3.1 / §5
- 相关 ADR：ADR-0004（核心重写）
- 当前数据/快照版本：`SchemaVersion` 24、`GeneratorVersion` 4
- 不可违反的不变量：
  1. `supplied ≤ demand`（R6 的 E 断言语义）
  2. `harvest_grams` 的 clamp 不许放松（`supply ≤ water_bp`）
  3. 整数运算，无浮点
  4. 干旱气候与`WATER` 地块两条历史语义不丢
- 未决事项及采用的默认：OPEN-34（取水上限）仍按 R6 的默认 8,000 m³/日，本批不改
- 安全能力：无
- 禁止引入的依赖/技术：浮点、新的 crate 依赖

## 5. 设计摘要

### 5.1 需求口径：采用「A 加农业需求」

`site_demands` 现在只看 alive 人数 × 人均。本批把**地块需水**加进去：

```text
agricultural_ml = Σ_{parcel ∈ location, kind ∈ {WATER, CROPLAND}} area_bp × AREA_BP_PER_ML
demand_ml = 生活 + 农业
```

- `AREA_BP_PER_ML = 1`：`area_bp`（千分之一块）直接当毫升用。理由：**量级匹配**——一块 2,000
  份额的田在一季正好喝掉约 2,000 mL 水，与它的收成（约 2.4 公斤）同量级。这个数是**设计默认
  （SEEDED）**，不是任何一份农业用水统计；仓里没有那样的数据，不得写成实测。
- 覆盖 `WATER` 与 `CROPLAND` 两种地块：`farming_system` 只在 `CROPLAND` 上开田，但
  `WATER` 地块同样占水（渠道蒸发），一起计。
- `ParcelKind` 是 `world-sim` 自己的类型（`material.rs:246` 所在类型），可在
  `hydrology_system` 里直接用，不动 `world-domain`。

**代价（必须量化进 verification）**：所有站点的需求变大 → 缺口变大 → `water.shortage` 事件的
判据更早触发；人口基线读数可能真的动。

### 5.2 作物这一环怎么接

`farming_system::water_supply_bp` 改成两步：

```text
上限（历史语义，原样保留）：
  climate ∈ DESERT_CLIMATES(3,4) → rules.desert_rain_bp        （默认 3,000）
  否则有 WATER 地块                → IRRIGATED_WATER_BP (9,000)
  否则                            → RAIN_WATER_BP      (6,000)
系数（水账）：
  site = state.water.sites.get(location)
  site 不存在（这一地点没人住 → 没有水账）→ 系数 = 10,000（不折减）
  demand ≤ 0                              → 系数 = 10,000（没有需求就没有稀缺）
  否则                                    → 系数 = clamp(supplied × 10_000 / demand, 0, 10_000)
结果：
  supply_bp = 上限 × 系数 / 10,000      （i64 中间精度，最后转 i32）
```

- 满足率是**比例**，乘在**绝对供水**上；不把比例当绝对量传给 `harvest_grams`
  （后者的分母是 `crop.water_bp`，`material.rs:624`）。
- 0…10,000 的钳位是显式的，不是靠下游 clamp 兜底。
- 干旱气候的上限只有 3,000，所以沙漠里即使水账足额也只有 30% 的作物需水被满足——这是
  JOB-0114 的历史决定，本批不推翻。

### 5.3 `explain` 的六环状态侧旁证

新字段 `water_chain`，七个环（比 brief 的六环多一个「土壤水」，因为它是链上的真一环）：

| 环 | 证据类型 | 来源 |
|---|---|---|
| 降雨 | `state_recompute` | 用状态的 `world_seed` / `SystemId(51)` / tick / `Purpose::Hydrology` **重抽同一条 RNG 流** |
| 土壤水 | `state` | `state.hydro.basin` 总含水量（微米） |
| 产流 | `state` | `state.water.runoff_ml_day`（25 块合计） |
| 取水上限 | `state` | `state.water.share_ppm × cap_ml_day` 与 `abstracted_ml_day` |
| 供水/缺口 | `state` + `event` | `state.water.sites` 与 `water.shortage` 事件（有则 `evidence`，无则 `missing`） |
| 作物满足率 | `state_recompute` | `state.water.sites` 的满足率（`farming_system` 用的就是它） |
| 价格 | `state` | 各市场行情（库存 + 报价），并注明「价格是库存的纯函数，不是水的函数」 |

**证据类型只有两种口径**，不做第三种：

- `event`：叙事日志里真有那条事实；
- `state` / `state_recompute`：只有状态或可从状态重算的旁证，**没有事件**。

降雨这一环特别说明：它是**重抽**，依赖同一条 RNG 流与同一份 `world_seed`。语料里没有保存任何
一天的 RNG 输出，所以「重抽值」只能与 `state.water.runoff_ml_day` 之间做**量级一致性**核对，
不能当成「那天真的下了这么多」的实测。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `farming_system.rs:328-344` | 沙漠 → `desert_rain_bp`；有水面 → 9,000；否则 6,000 | 作为**上限**保留，再乘满足率 | `desert_and_dry_plots_keep_their_old_supply` |
| `material.rs:615-629` | `supply ≤ water_bp` 被 clamp | 不改；新值只会更小 | `harvest_grams` 既有单测不动 |
| `hydrology_system.rs:230-262` | 需求 = alive × 人均 | 需求 = 生活 + 地块面积份额 | `the_demand_now_covers_the_land_not_only_the_people` |
| `explain.rs` 只追事件链 | 六环里三环不是事件 → 会被误读成「没有」 | 新增 `water_chain`，逐环标 `event` / `state` / `state_recompute`，缺环 `missing` | `explain.rs` 单测 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：有田有水账的世界里，满足率 100% 收成 = 上限收成；50% 时减半
- 边界/失败：`demand = 0`、站点不存在、`supplied = 0`（完全断水 → 收成 0）
- 确定性/golden：不改 RNG 顺序，`kernel-vectors --check` 必须仍然无 diff
- 回放/存档：`state.water` 结构未变，快照格式不变
- 权限/安全：无
- UI/E2E：无（CLI 输出，无界面）
- 性能（如有）：需求表每天多算一遍地块，规模 1e2 时无感

### 验收命令（从仓库根运行，先设 `TMP`/`TEMP`）

```text
cargo check --workspace
cargo test -p world-sim
cargo test -p worldctl
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo run --quiet -p repo-map -- --out docs/agent-map.md
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
just test-population        （预期红：作物产量变 → 人口轨迹变，不重钉）
```

### 完成定义

- 六环里作物这一环有可执行证据（三行情景收成）。
- `explain` 打印得出那一天的六环数值，逐环标证据类型。
- 干旱气候与无水地块的既有语义仍有测试。
- `verification.md` 写清实测/推断/未验证/偏差/风险。

## 7. 风险与恢复

- 主要风险：农业需求让缺口普遍变大 → `water.shortage` 事件变多 → 日志量上升
  （R6 曾因事件洪泛让 `budget.rs` 红）。缓解：`water.shortage` 本来就挂日门，一天一站一条。
- 失败检测：`cargo test -p world-sim` 的 R6 闭合断言（B/C/D/E）与事件计数测试
- 回滚步骤：`water_supply_bp` 回到只读地块/气候；`site_demands` 去掉地块项
- 备份/数据恢复：本批未做整段重写，无备份需求；若需批量改写先 `Copy-Item` 到 `.tmp/`
- 需要人工确认的门：`tests/population/baseline.json` 的重钉（属主是 lead）

## 8. 交接

- 完成后哪些路径供下一 job 使用：`farming_system::water_supply_bp`（唯一供水折减点）、
  `hydrology_system::site_demands`（唯一需求口径）、`explain::water_chain`（六环旁证）
- 下一 job 入口：人口基线重钉、`docs/13` §R5 的出口表格更新
- 若阻塞：见 `verification.md` §7
