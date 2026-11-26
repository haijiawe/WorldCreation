# JOB-0094 验收记录：商品目录与配方

## 1 结论

26 种内置商品与 9 条配方已落进内核，腐坏与进食顺序改为从规格表推导，经济层视图新增 `catalog`。既有世界的读数没有变化，全仓门禁见 §3。

## 2 已实测

### 2.1 商品目录（`crates/world-sim/src/economy.rs`）

`GOODS: [GoodSpec; 26]` 的每一项都带 `code / name_zh / category / base / min / max / target_stock / nutrition_bp / perish_ticks`。价格带 min = base/2（整数向下取整）、max = base*10。

| code | 名 | 中文 | 分类 | base | 营养 bp | 保质（天） |
| --- | --- | --- | --- | --- | --- | --- |
| 0 | grain | 谷物 | raw | 20 | 600 | 0 |
| 1 | meal | 口粮 | food | 50 | 1000 | 0 |
| 2 | bread | 馒头 | food | 90 | 1200 | 24 |
| 3 | noodles | 面条 | food | 85 | 1150 | 24 |
| 4 | pork | 猪肉 | food | 260 | 2500 | 12 |
| 5 | beef | 牛肉 | food | 300 | 2400 | 12 |
| 6 | mutton | 羊肉 | food | 240 | 2300 | 12 |
| 7 | poultry | 禽肉 | food | 200 | 2000 | 12 |
| 8 | milk | 奶 | food | 60 | 800 | 6 |
| 9 | egg | 蛋 | food | 120 | 2000 | 48 |
| 10 | wool | 羊毛 | material | 180 | 0 | 0 |
| 11 | hide | 皮 | material | 150 | 0 | 0 |
| 12 | cloth | 布 | material | 420 | 0 | 0 |
| 13 | clothes | 衣物 | good | 900 | 0 | 0 |
| 14 | timber | 木材 | material | 30 | 0 | 0 |
| 15 | stone | 石料 | material | 35 | 0 | 0 |
| 16 | ore | 矿石 | raw | 45 | 0 | 0 |
| 17 | iron | 铁 | material | 140 | 0 | 0 |
| 18 | tools | 工具 | good | 300 | 0 | 0 |
| 19 | furniture | 家具 | good | 500 | 0 | 0 |
| 20 | vegetables | 蔬菜 | food | 40 | 700 | 18 |
| 21 | fruit | 水果 | food | 45 | 600 | 18 |
| 22 | fish | 鱼 | food | 70 | 900 | 8 |
| 23 | salt | 盐 | material | 55 | 0 | 0 |
| 24 | coal | 煤 | material | 40 | 0 | 0 |
| 25 | charcoal | 木炭 | material | 60 | 0 | 0 |

### 2.2 配方（`default_recipes()`，9 条）

| id | 名 | 输入 | 输出 | labour | per_ticks |
| --- | --- | --- | --- | --- | --- |
| 0 | MILLING 磨面 | 10 谷 | 7 口粮 | 2 | 1 |
| 1 | BAKING 烤制 | 8 口粮 + 2 奶 | 6 馒头 | 2 | 1 |
| 2 | NOODLE_MAKING 制面 | 8 口粮 + 1 蛋 | 6 面条 | 2 | 1 |
| 9 | WEAVING 织布 | 6 毛 | 4 布 | 2 | 2 |
| 10 | TAILORING 裁衣 | 4 布 | 3 衣 | 3 | 3 |
| 11 | SMELTING 炼铁 | 10 矿 + 4 炭 | 5 铁 | 3 | 2 |
| 12 | BLACKSMITHING 打铁 | 5 铁 + 2 炭 | 3 工具 | 3 | 2 |
| 13 | CARPENTRY 木工 | 12 木 | 2 家具 | 3 | 3 |
| 15 | CHARCOAL_BURNING 烧炭 | 6 木 | 3 炭 | 1 | 2 |

只有磨面是活的：其余八条的输入需要畜群（肉/奶/蛋/毛/皮）或矿脉（矿）或林业（木/炭），分别属于 JOB-0096 ~ JOB-0098。它们现在只会出现在配方表里，永远不会被触发，因此不改变任何读数。

### 2.3 腐坏与进食

- `perish_bp_per_tick(BREAD) == 34`（10000 / (24 × 12) → 34）；`perish_loss(BREAD, 1000 g) == 3 g`；`perish_loss(BREAD, 10 g) == 0`（向下取整，不会把库存算负）；`perish_bp_per_tick(GRAIN) == 0`。
- `edible_preference()` 首条 PORK（2500 bp）、末条 FRUIT（600 bp），长度 ≥ 10，不含木材，两次调用逐位相同。
- `consumption_system::preference()` 用 `OnceLock` 缓存这张表，主循环改成 `for &good in preference()`。现有世界只有 grain / meal 两本账，进食仍是口粮先、谷物后。

### 2.4 市场报价改成跟账本走

旧实现遍历 `economy::GOODS` 给每个市场报全部已知货的价；货表从 2 变 26 之后，这会让每个市场凭空给 26 种货各开一本账。改成遍历 `market.goods` 之后：没有账本的货不报价，有账本但零库存的货仍报价格带上限（真实的缺货信号）。两条单测分别钉住这两种情形。

### 2.5 投影

`EconomyView.catalog: Vec<GoodDefRow>`（`crates/app-api/src/state_view/economy.rs`）。`GoodDefRow` 字段：`code / name / name_zh / category / base_price / min_price / max_price / nutrition_bp / perish_ticks / total_stock_g / market_count`。`catalog` 按 code 升序、共 26 行；`total_stock_g` 与 `market_count` 由遍历全部市场账本累加。

`crates/app-api/tests/state_view.rs` 新增 `the_catalog_lists_every_builtin_good_with_its_totals`：一个市场持有 500 g 面包 → `catalog.len() == 26`、面包 `total_stock_g == 500` / `market_count == 1` / `perish_ticks > 0` / `nutrition_bp > 0`，木材全零且 `perish_ticks == 0`。

## 3 门禁（实测）

| 门禁 | 结果 |
| --- | --- |
| `cargo test -p world-sim` | **679 passed / 0 failed**（lib），全部集成段 ok |
| `cargo test -p world-sim --lib economy` | 22 passed |
| `cargo test -p app-api --test state_view` | 19 passed |
| `cargo test -p contracts-gen` | 6 passed |
| 生成契约 `check-generated` | OK（bindings.ts 57 insertions / 1 deletion，`GoodDefRow` 与 `catalog` 字段） |
| `just verify` | **exit 0** |
| `just test-population` | **exit 0**，88.5 s wall；baseline 8 passed（六条臂的 `provenance` 全部 BIT-IDENTICAL 到重钉后的哈希）、budget 3 / coverage 4 / money 1 / stages 2 / migration 2 全绿 |
| `just test-replay` | **exit 0**（`session_persistence` 16 passed、`worldctl golden` 4 passed） |
| `just test-e2e-rebuild` | **exit 0**（`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.47s … freshness=ok`） |

`just verify` 的全仓读数：**189 段 / 3,462 passed / 0 failed / 9 ignored**（JOB-0093 是 3,455，+7 = economy +5、state_view +1、market 改写后净 +1）；`check-generated: OK`、contracts 1 文件 / 27 passed、studio 79 文件 / 1,166 passed、python 689 passed in 17.18s、`kernel-vectors: OK (3418 bytes, 44 vectors)`、`world-golden` 234 向量零 diff、`ui-class-check: OK (865 css classes, 743 jsx tokens, 0 orphans, 0 dead blocks)`。

## 4 未验证 / 推断

- **推断**：既有世界读数不变。依据是现有世界里只有 grain / meal 两本账，报价循环改成遍历账本后给出同样的价格；八条惰性配方没有输入生产者。这一点由 §3 的六臂基线与人口门禁间接证明，但没有逐条比对每个事件。
- **未验证**：26 种货在真实运行里同时流通时的价格联动。目前没有任何系统生产猪肉、布料或家具，所以「26 种货的价格是否互相挤压」在运行时无从观察，只能由单元测试覆盖静态规则。
- **未验证**：腐坏对经济总量的长期影响。现有世界没有保质期货，`perish_loss` 在运行时恒为 0；「面包过期会不会让世界饿死」要等 JOB-0096 ~ JOB-0098 有真正的食物链之后才能量。

## 5 偏差

1. **配方从计划的 16 条降为 9 条。** 计划里的屠宰猪 / 牛 / 羊 / 家禽、挤奶、剪毛、捕鱼七条做不成 `Recipe`：`Recipe.inputs` 是 `Vec<(GoodId, Grams)>`、`output` 只有一种货，既表达不了「一头活畜」这种输入，也表达不了「屠宰同时出肉和皮」这种多输出。它们本质上是 `husbandry_system` 的规则（JOB-0097）与水域规则。`RecipeId` 的 3~6、7、8、14 七个号码保留作预留。
2. **市场报价不再给「没有账本的货」报价。** 这是计划里没有写、但被 2→26 的货表规模逼出来的取舍：不改会让每个市场凭空多 24 本账。代价是「从未有人交易过的货」在价格事件里不出现，界面要靠 `catalog` 的 `base_price` 显示它的理论价。
3. **`category` 与 `nutrition_bp` 不自洽是故意的**：谷物标 `raw`，但生吃也有 600 bp 营养。测试因此只断言「标成 food 的必可食」，不断言双向等价。

## 6 剩余风险

- 九条配方里八条是死路，直到 JOB-0096 ~ JOB-0098 补上输入。若那些 job 延期，这会变成「文档里有产业链、世界里没有」的空壳。已在 `docs/06` CAP-040 行明确写「多级产业链只到配方表」。
- `GoodId::is_known()` 现在接受 1000 以上的 code（为自定义货留号），但本 job 没有任何代码能产生这种 code。若有读取路径按 `is_known()` 做了假设，会在 JOB-0095 写入自定义货时暴露。本 job 的门禁覆盖不到这一点。
- `GoodDefRow` 的名字来自规格表而非世界目录。等到 JOB-0095 把目录编译进 `WorldState`，投影需要改成读世界目录，否则用户自定义的货在界面上没有名字。

## 7 复现步骤

```
cargo test -p world-sim --lib economy
cargo test -p world-sim
cargo test -p app-api --test state_view
cargo run --quiet -p contracts-gen -- --out packages/contracts/src/generated
just verify
```

## 8 提交绑定

8d444f0（20 个文件，+1,222 / −58（20 files changed, 1222 insertions(+), 58 deletions(-)））
