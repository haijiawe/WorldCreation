# JOB-0094 契约：商品目录与配方

## 1 身份与状态

- job_id：JOB-0094
- 状态：进行中
- owner：mobai
- 开始日期：2026-11-22
- 依赖 job：JOB-0093（逐人步进负载与归档成本）
- 是否可并行：否。`world-sim` 的 `GoodId::COUNT`、`economy::GOODS` 与配方表是六臂基线、八大金样与人口门禁的共同上游，必须单线推进。
- 所属阶段：物质层第一阶段（计划第 17 条 / 八阶段中的第一段）

## 2 目标

### 2.1 现状（实测）

世界里的「物」只有两种：`crates/world-sim/src/state.rs:315` 的 `GoodId` 是 `GRAIN = 0`、`MEAL = 1`、`COUNT = 2`；`crates/world-sim/src/economy.rs:114` 的 `GOODS: [GoodSpec; 2]` 只有谷物与口粮；`default_recipes()` 只有一条 `MILLING`（10 g 粮 → 7 g 餐）。人的饥饿由 `MEAL_RELIEF_PER_GRAM = 1000` / `GRAIN_RELIEF_PER_GRAM = 600` 两个写死的常量折算。于是「牛羊肉、面条馒头、衣服家具」这些现实里最基本的物，在这个世界里根本不存在，市场也不可能有它们的价格。

### 2.2 根因

商品身份、价格带、营养、保质期四件事被拆散在两个写死的地方（`GoodId` 的具名常量与 `GoodSpec` 的数组），并且进食顺序写死在 `consumption_system` 的 `PREFERENCE: [GoodId; 2]`。只要再加一种货，这三处就会各自漂移。

### 2.3 三条子目标

1. 把商品目录扩到 26 种内置货，每种都有中文名、分类、价格带、营养与保质期，且 code 顺序即表顺序、`COUNT` 表长度、`spec()` 一一对应。
2. 让配方表成为「可执行的加工链」：磨面、烤馒头、制面条、织布、裁衣、炼铁、打铁、木工、烧炭九条，除磨面外全部惰性（输入尚无生产者），不改变任何既有读数。
3. 让腐坏与进食顺序从规格表推导：`perish_bp_per_tick` / `perish_loss` 由保质期算出，`edible_preference()` 按每克营养降序、同营养按 id 升序，`consumption_system` 缓存这张表。

### 2.4 对应 capability

- CAP-040 资源流、库存、生产、工坊（配方表、多级产业链的第一个可执行台阶）
- CAP-041 农业、收成、饥荒（口粮的营养折算从常量改为查表）
- CAP-042 市场、供需、价格、消费（26 种货的价格带、保质期与腐坏结算）

### 2.5 非目标

- 不做地块、建筑、载具、畜群、田块（JOB-0096 ~ JOB-0098）。
- 不做自定义内容包与编辑器（JOB-0095 / JOB-0099）。
- 不做「物资」页（计划第 16 条把它排进界面收尾 JOB-0100）。
- 不改归档格式、不改 `SchemaVersion`（仍为 9）：本次只是把 `GoodId::COUNT` 从 2 扩到 26 并新增具名常量，状态里的类型没有变。

## 3 范围与所有权

### 3.1 Owned paths

```
crates/world-sim/src/state.rs
crates/world-sim/src/economy.rs
crates/world-sim/src/systems/market_system.rs
crates/world-sim/src/systems/consumption_system.rs
crates/app-api/src/state_view/economy.rs
crates/app-api/src/state_view/mod.rs
crates/app-api/tests/state_view.rs
tools/dev/contracts-gen/src/main.rs
packages/contracts/src/contract.test.ts
packages/contracts/src/generated/bindings.ts
jobs/JOB-0094-goods-and-recipes/
docs/03-implementation-plan.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/11-open-work.md
README.md
```

### 3.2 Forbidden paths

```
crates/world-domain/               # SchemaVersion 不动，枚举与 wire 名不动
crates/world-store/                # 归档格式 v2 不动
crates/world-gen/                  # 生成器与金样的结构不动
tests/population/baseline.json     # 除非证明读数变了，否则不许改
apps/studio/                       # 本次不碰界面
```

### 3.3 共享契约变更

- 契约 DTO 的加法：`EconomyView` 追加 `catalog: Vec<GoodDefRow>`。这是既有 state view 的一个字段，不新增 `StateLayerKind`、不改 `ProjectionRequest`。
- 新增导出类型的四处登记必须齐全（JOB-0092 的教训）：Rust 导出表 `crates/app-api/src/state_view/mod.rs`、`tools/dev/contracts-gen/src/main.rs` 的类型登记与排序清单测试、`packages/contracts/src/contract.test.ts` 的 `FROZEN_EXPORTED_TYPES`、以及重新生成的 `bindings.ts`。

## 4 输入与约束

### 4.1 必读

- `crates/world-sim/src/state.rs:313-342`（`GoodId`）、`:347-366`（`RecipeId`）、`:409-505`（`Market` / `Recipe` / `Economy`）
- `crates/world-sim/src/economy.rs:74-211`（`GoodSpec`、价格带、`next_price`、税）
- `crates/world-sim/src/economy.rs:322-370`（进食阈值、`relief_per_gram`、`default_recipes`）
- `crates/world-sim/src/systems/market_system.rs:99-160`（报价与结算循环）
- `crates/world-sim/src/systems/consumption_system.rs:59`（旧的写死偏好）
- `docs/06-feature-matrix.md` CAP-040 / CAP-041 / CAP-042 行

### 4.2 快照

`SchemaVersion::CURRENT = 9`（`crates/world-domain/src/version.rs:79`）。本次不动它。

### 4.3 不可违反的不变量

1. `economy::GOODS` 的长度必须等于 `GoodId::COUNT`，且表顺序即 code 升序；`spec(GoodId::new(COUNT))` 必须是 `None`。
2. 价格带必须满足 `min <= base <= max`，且 `min > 0`、`target_stock > 0`。
3. 每种 `category == "food"` 的货必须 `nutrition_bp > 0`（反过来允许：谷物是 raw 但生吃有营养）。
4. 保质期 0 表示不腐坏；`perish_loss` 对任何库存都不得为负，且必须向下取整。
5. 市场只为自己账本里存在的货报价：不许因为货表变大就凭空给 26 种货各开一本账。
6. 磨面必须仍是 `default_recipes()` 的第一条，输出仍是 7 g 口粮 —— 历史上的价格与产量曲线靠它保持可比。

## 5 行为提取

| 场景 | 输入 | 期望 | 判据 |
| --- | --- | --- | --- |
| 目录完整性 | 遍历 `0..COUNT` | 每条都能 `spec()` 命中，且 `spec().id.code()` 等于下标 | `the_catalogue_covers_every_builtin_code_in_order` |
| 营养一致性 | 每条规格 | `relief_per_gram(id) == nutrition_bp`；`category=="food"` 必可食 | `every_food_is_edible_and_nothing_else_is` |
| 进食顺序 | `edible_preference()` | 首条 PORK、末条 FRUIT、营养单调不增、不含木材、两次调用相等 | `the_preference_is_dense_first_and_deterministic` |
| 腐坏 | 面包 1000 g / 谷物 1000 g / 面包 10 g | 3 g / 0 / 0 | `bread_rots_and_grain_does_not` |
| 配方合法 | `default_recipes()` | 输入输出都是已知货、id 严格递增、labour 与 per_ticks 为正、首条是磨面 | `every_recipe_names_known_goods_and_unique_ids` |
| 市场报价范围 | 空账本市场 | 一条价格事件都不发 | `a_market_only_quotes_the_goods_it_holds` |
| 缺货信号 | 有账本但零库存 | 报出价格带上限 | `an_empty_ledger_that_exists_still_quotes_the_ceiling` |
| 目录投影 | 一个市场持有 500 g 面包 | `catalog` 26 行、面包 `total_stock_g=500` / `market_count=1`、木材全零 | `the_catalog_lists_every_builtin_good_with_its_totals` |

## 6 验收命令

```
cargo test -p world-sim
cargo test -p app-api --test state_view
cargo test -p contracts-gen
cargo run --quiet -p contracts-gen -- --out packages/contracts/src/generated
just check-generated
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7 交付物

- 26 种商品的规格表与 9 条配方（`economy.rs`）。
- 腐坏结算（`market_system::run` 的 settle 阶段）与查表进食（`consumption_system::preference`）。
- `EconomyView.catalog` 与 `GoodDefRow`，契约登记齐全、`bindings.ts` 重新生成。
- 单测 5 条（economy）+ 市场 2 条（改写）+ 投影 1 条（新增）。
- 本契约、验收记录、docs 与 README 更新。

## 8 风险与回滚

- 回滚点：JOB-0093 的提交 `ce54434`。
- 风险一：货表从 2 扩到 26 会让「价格事件」的扇出变大。已在 `market_system` 把报价与税基都改成遍历账本，实测既有世界读数不变（六臂与人口门禁为准）。
- 风险二：九条配方里只有磨面是活的，其余八条要等 JOB-0096 ~ JOB-0098 才有输入；在那之前它们是「写着但从不会触发」的路径，必须由门禁证明不改变任何读数。
- 风险三：`GoodId::USER_LIMIT = 1000` 已经把自定义货的号段留出来，但 `is_known()` 现在会认 1000 以上的 code；本 job 没有任何代码产生这种 code，JOB-0095 才会真正写入。
