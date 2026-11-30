# R49 种群结构 v1：年龄结构与演替，S6-E5、S7-E5 升 D2

| 项 | 值 |
|---|---|
| 批次 | R49 |
| 设计格 | `S6-E5`（区域/局地 生态/演化）、`S7-E5`（文明 生态/演化） |
| 目标 D 级 | D1 → D2 |
| 依赖 | R13（物种名册上限与守恒）、R29（退化与承载能力的既有路径）、R48（地力折减） |
| 新增 CAP | `CAP-126` 种群年龄结构与生态演替 |

## 1. 问题

`S6-E5` / `S7-E5` 的 `gap` 是「无个体/种群结构、演替、食物网；生境斑块判定不做」。三件里
「个体」已由 `nature::individuals` 做成纯投影（不回写），「生境斑块」明确不做（`docs/13` §9），
剩两件是这一层该有的模拟量：

- **种群结构**：现在一个物种只有一个生物量总数。捕食、繁殖、死亡都把这堆克数当成一群
  同龄个体，于是「幼体先被吃掉」「只有成体繁殖」「老体会自然死」这些最基本的种群事实
  全都不存在。
- **演替**：`producer_capacity` 是 `Region::food_capacity × 2`，只被退化（`output_modifier_bp`）
  乘一次。退化之后没有「慢慢长回来」的过程，一次灾害把区域的承载能力永久打折。

本批把这两件做成**可派生的细分与一个慢变量**：年龄结构是生物量的三龄级细分，总量仍以
`Ecology.biomass` 为准；演替是每个区域的成熟度（0–10,000 bp），承载能力乘它。

## 2. 允许改

- `crates/world-sim/src/state.rs`：`Ecology` 末尾追加 `cohorts` 与 `succession`（schema 35→36）；
- `crates/world-domain/src/version.rs`：`SchemaVersion::CURRENT` 35→36；
- `crates/world-sim/src/change.rs`：新增 `Mutation::SetCohorts`、`Mutation::SetSuccession`；
- `crates/world-sim/src/applier.rs`：两条新变更的应用与校验；
- `crates/world-sim/src/nature/ecology.rs`：三龄级的纯函数（拆分、老化、捕食扣减）+ 演替系数；
- `crates/world-sim/src/systems/nature_life_system.rs`：每次通路维护 cohorts 与 succession；
- `crates/app-api/src/state_view/ecology.rs`：物种行加三龄级，视图加演替行；
- `tools/dev/worldctl/src/commands.rs`：`info.ecology` 摘要（物种数 / 各龄级总量 / 演替均值）；
- `crates/world-sim/CALIBRATION.md`：§3.7 种群结构与演替；
- `tests/population/baseline.json`、`crates/app-api/src/materialise.rs`：真实世界与六臂哈希重钉；
- 文档：`docs/06`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`AGENTS.md`、`README.md`、`HANDOVER.md`。

## 3. 明确不改

- **`Ecology.biomass` 仍是唯一权威总量**：`cohorts` 是最近一次通路写的细分，允许滞后；
  一切守恒断言仍只对 `biomass` 成立；
- 不做个体（`individuals` 已是纯投影）、不做生境斑块判定、不做食物网（营养级仍是三层直线）；
- 不改 `predation` 的捕获率公式，只改「从哪个龄级扣」；
- 不改 `Region.food_capacity`（土地潜力），演替只乘在 `producer_capacity` 上；
- 不改 Studio UI（本批只到 CLI 投影）。

## 4. 设计

### 4.1 三龄级

```rust
pub struct Cohorts {
    pub juvenile: Grams,
    pub adult: Grams,
    pub elder: Grams,
}
```

`Ecology.cohorts: BTreeMap<EntityId, Cohorts>`，键是物种 id。

**缺省语义**：没有登记的物种，三龄级全部按「成体」读——即
`Cohorts::all_adult(biomass)`。这样旧状态、生成期物种与新生物种都不需要初始化，且
「登记前」与「全成体」在世界行为上等价。

**不变量（弱）**：三项非负；`juvenile + adult + elder` 与 `biomass` 的差允许存在，但每次
通路都会用当次账本重写三条，所以差只可能是一次通路的残留。`verification.md` 记录这条
并给出实测的最大偏差。

三条行为：

1. **捕食优先吃幼体**：`hunt_amount` 不变（仍是 `predation::hunt_amount`），但扣减顺序是
   `juvenile → adult → elder`，且幼体单次可被吃掉的份额受 `JUVENILE_TAKE_BP = 6_000`（60%）
   限制——一窝幼体不会被一口吃光。剩余量按顺序向下一龄级要。
2. **只有成体繁殖**：`can_reproduce` 的输入从「总生物量」改成「成体生物量」。
3. **老化与老体死亡**：每次通路把
   `juvenile × RECRUIT_PER_DAY_BP` 搬进 `adult`、`adult × SENESCE_PER_DAY_BP` 搬进 `elder`，
   并让 `elder × ELDER_MORTALITY_PER_DAY_BP` 离开账本（自然死亡）。份额按
   `ticks_elapsed / day_length_ticks` 折算，所以世界历变长时老化不会加速。

参数（SEEDED，作者设定，`CALIBRATION.md` §3.7 记理由）：

| 常量 | 值 | 含义 |
|---|---:|---|
| `RECRUIT_PER_DAY_BP` | 300 | 幼体每天 3% 长成成体（约 33 天成熟） |
| `SENESCE_PER_DAY_BP` | 40 | 成体每天 0.4% 进入老年（约 250 天） |
| `ELDER_MORTALITY_PER_DAY_BP` | 120 | 老体每天 1.2% 自然死亡（约 83 天） |
| `JUVENILE_TAKE_BP` | 6_000 | 单次捕食最多吃掉幼体的 60% |

稳态检查：`juvenile : adult : elder` 在 3%、0.4%、1.2% 的转移率下收敛到约
`1 : 7.5 : 2.5`（幼体 9%、成体 68%、老体 23%）。这是形状断言，不是实测。

### 4.2 演替

```rust
pub struct Succession {
    pub maturity_bp: i32,   // 0..=10_000
}
```

`Ecology.succession: BTreeMap<EntityId /* region */, Succession>`。

**缺省语义**：没有登记的区域按 `10_000`（顶极群落）读——这个世界是成熟的，演替只在退化后
才看得见。这条让默认世界的 `producer_capacity` 逐位不变。

承载能力：

```text
succession_bp = SUCCESSION_FLOOR_BP + (10_000 − SUCCESSION_FLOOR_BP) × maturity_bp / 10_000
producer_capacity = base × output_bp / 10_000 × succession_bp / 10_000
```

`SUCCESSION_FLOOR_BP = 2_000`：成熟度归零的区域只剩 20% 的承载能力（先锋群落）。

每次通路：

```text
let target = output_bp.clamp(0, 10_000);          // 退化程度就是当前能支持的成熟度上限
let grown  = maturity + SUCCESSION_PER_DAY_BP × days;   // 每天 10 bp
let next   = grown.min(10_000).min(target.max(maturity));  // 退化立即压回，恢复按日推进
```

写成人话：退化（`output_bp` 下降）**立刻**把成熟度压到退化允许的上限；没有退化时成熟度
每天涨 10 bp，一年 3,650 bp，从 50% 恢复到顶极约 1.4 年。

### 4.3 谁写、谁读

- **写**：`NatureLifeSystem`（id 19，每 12 tick）。它已经在读 `Ecology`、已经在写
  `SetBiomass`，本批让它在同一通路里按账本重算三条 cohorts 与每个区域的 maturity，用
  `SetCohorts` / `SetSuccession` 写出绝对值。
- **读**：`ecology::producer_capacity`（生产者增长上限）、`predation` 的扣减顺序、
  `ecology::can_reproduce`（成体闸）。三个读者都是既有路径，没有只为投影而存在的字段。

### 4.4 失败路径

- `SetCohorts` 的物种不在名册、任一龄级为负 → applier 拒绝（`InvalidChange`）；
- `SetSuccession` 的区域不存在、`maturity_bp` 越出 `0..=10_000` → applier 拒绝；
- 通路末尾仍保留 R13 的守恒断言：`before_total == after_total + added`，其中
  `after_total` 现在包含「老体自然死亡」扣掉的质量，所以断言改成
  `before_total == after_total + added + elder_deaths`。

## 5. 验收

1. `cargo test -p world-sim -p app-api --all-targets` 全绿；
2. 单测覆盖：缺省读成全成体、老化守恒（三龄级之和不变）、老体死亡减少总量、
   捕食优先幼体且不越过 60%、只有成体能繁殖、演替系数端点（0 → 20%、10,000 → 100%）、
   退化立即压回而恢复按日推进、applier 拒绝越界；
3. 真实 28 人 seed 1 一年与 1000 人 seed 20261129 1,000 tick：schema 36 新哈希，
   `info.ecology` 有龄级与演替读数；
4. 两档 `replay` `first_divergence=null`；
5. 六臂 `just test-population` exit 0：哈希重钉，`alive/births/deaths` 若动必须逐条解释；
6. 全量 `cargo test --workspace` exit 0；`check-generated` / `check-repo-map` / `check-boundaries` exit 0。

## 6. 回滚

`git revert` 后 schema 回到 35，旧快照可读（本批之后写的 36 快照会被拒绝，这是预期）。
行为回滚是干净的：cohorts 与 succession 都只是 `Ecology` 的两个新表，删掉即回到 R48 的
「单一生物量 + 常数承载能力」。

## 7. 风险

- **三龄级会改捕食与繁殖的行为**：繁殖从「总生物量 ≥ 400 g」变成「成体 ≥ 400 g」，等于
  抬高出生门槛；捕食优先吃幼体会让幼体被压得更低。六臂的 `alive/deaths` 可能移动。
  若移动，按实测如实重钉并逐条解释，不放宽 band。
- **演替默认不显现**：初始成熟度 10,000，没有退化就不写任何可见差异；这条要靠单测与
  退化夹具证明，不靠默认年。
- **老体死亡是新的质量出口**：它是生物量的真实减少（不是搬走），所以守恒断言必须显式
  带上它；漏掉就会在第一次有老体死亡的通路上红。
- **`cohorts` 是弱不变量**：它与 `biomass` 之间允许一次通路的滞后，所以任何「用 cohorts
  求和代替 biomass」的读取都是错的。这条写进类型文档。
