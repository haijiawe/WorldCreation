# JOB-0098 验收记录：建筑成本按真实配比，商品第一次有质量量纲

## 1. 结论

建筑成本从「象征性数字」改成「可折算成公斤的真实配比」，商品第一次声明质量量纲，采伐按货种各算各的日产量。四处金样/基线与六组对照全部按新读数重钉，带宽宽度一条没有放宽。四条门禁 exit 0。

## 2. 交付的是什么

### 2.1 量纲

`GoodSpec` 新增 `mass_kg_per_unit: u32`（0 = 按「份」计），逐字段抄进 `GoodDef` 与内容包的 `GoodTemplate`（`#[serde(default)]`，老包缺这个键仍是 0）。

| 货 | 单位质量 | 依据 |
| --- | --- | --- |
| 木材、石料、矿石、煤、黏土 | 50 kg | 一件原木/一方石料/一筐矿的车载单位 |
| 铁 | 10 kg | 一块铁锭 |
| 炭 | 20 kg | 一包炭 |
| 金属制品（工具） | 5 kg | 一套工具 |
| 布、毛、皮 | 5 kg | 一匹布 |
| 衣物 | 2 kg | 一套衣服 |
| 家具 | 40 kg | 一套桌椅 |
| 盐 | 25 kg | 一袋盐 |
| 秆草 | 25 kg | 一捆 |
| 全部食物 | 0（按份） | 食物仍按克计、按营养进食；改它等于推翻 `EAT_THRESHOLD` 与全部人口读数 |

### 2.2 商品目录 26 → 28

新增黏土（26，base 18）与秆草（27，base 12），追加在末尾，0..=25 一个都没动。`GoodId::COUNT = 28`，`STOCK_FIELDS`/`PRICE_FIELDS` 同步扩到 28 项。

### 2.3 真实配比

| id | 作品 | kind | 人日 | 建造 tick | 容量 | 用料（料） | 折算 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 茅屋 hut | dwelling | 40 | 6 | 4 | 木 50 + 土 20 + 草 60 | 木 2.5 t、土 1 t、草 1.5 t |
| 1 | 瓦房 house | dwelling | 250 | 20 | 8 | 木 120 + 石 400 + 土 100 + 铁 8 | 木 6 t、石 20 t、土 5 t、铁 80 kg |
| 2 | 粮仓 granary | building | 150 | 12 | 2000 | 木 160 + 石 160 + 草 40 | 木 8 t、石 8 t、草 1 t |
| 3 | 工坊 workshop | building | 300 | 15 | 0 | 木 200 + 石 200 + 铁 6 + 工具 4 | 木 10 t、石 10 t |
| 4 | 马厩 stable | building | 120 | 9 | 20 | 木 80 + 石 40 + 草 80 | 木 4 t、石 2 t、草 2 t |
| 5 | 磨坊 mill | building | 500 | 24 | 0 | 木 240 + 石 800 + 铁 20 + 工具 12 | 木 12 t、石 40 t（磨盘） |
| 6 | 板车 cart | vehicle | 8 | 3 | 200 | 木 6 + 铁 2 | 木 300 kg、铁 20 kg |
| 7 | 小船 boat | vehicle | 100 | 8 | 600 | 木 30 + 布 12 + 铁 1 | 木 1.5 t、帆布 60 kg |
| 8 | 飞机 aeroplane | vehicle | 3000 | 60 | 300 | 铁 60 + 工具 30 + 布 40 + 家具 2 | 铁 600 kg、工具 150 kg、布 200 kg |

`Works.json` 与 `material.rs` 的 `WORKS` 常量逐字段一致，由 `world-content` 的 `load_from_dir_agrees_with_the_embedded_pack` 与 `the_pack_carries_the_material_tables_in_id_order` 两条钉住。

### 2.4 采伐按货种

删掉 `PER_WORKER_G: i64 = 100`（原来把一百克按货种数摊平，所以矿地石料:矿石永远 1:1、林地与矿地产量永远相等），改成 `daily_yield(good)`：木材 7、石料 10、矿石 5、黏土 8、秆草 6、鱼 3（单位「每地块份额每人日」）。地块决定能采什么：

| 地块 | 产出 |
| --- | --- |
| 林地 WOODLAND | 木材 |
| 矿地 MINE | 石料、矿石 |
| 水面 WATER | 鱼 |
| 耕地 ARABLE | 黏土、秆草 |
| 牧地 PASTURE | 秆草 |
| 城镇 URBAN | 什么都不出 |

## 3. 单测

| 用例 | 钉住什么 |
| --- | --- |
| `a_hut_goes_up_when_the_materials_are_there` | 六个人一天推进 1500 基点，扣木 7、土 3、草 9 |
| `a_site_waits_for_its_materials` | 缺料时进度与库存都不动 |
| `nobody_starts_a_building` | 没人不起房 |
| `a_finished_house_raises_the_shelter_capacity` | 落成后床位增加，且仍按 `dwelling` 计 |
| `a_woodland_yields_timber_by_the_area_worked` | 10 人 × 7 × 2000/10000 = 14 克木材 |
| `a_mine_splits_its_yield_between_stone_and_ore` | 石 100 / 矿 50，不再是 1:1 |
| `a_field_yields_clay_and_thatch_but_a_town_yields_nothing` | 耕地出土 40 / 草 30；城镇零 |
| `nobody_works_the_land` | 没人无产出 |
| `the_pack_carries_the_material_tables_in_id_order` | 内容包 28 条货、id 有序、质量量纲与 Rust 表一致 |

## 4. 金样与基线重钉

### 4.1 四处差异逐条解释

| 金样 | 变化 | 来自哪一行 |
| --- | --- | --- |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 8 行变（46 向量不变） | `schema_version` 12 → 13，command/proposal 两个摘要连带变 |
| `tests/world-golden/golden/world-golden.txt` | 1 行变（234 向量不变） | 内容包 `content_hash` `c8a75bd6…` → `b9c420dd…` |
| `crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | `befc5e79…` → `4ff6f84c…` | 目录多两条货、每条多一个质量字段 |
| `tests/population/baseline.json` | 六组全重钉 | 见 4.2 |

`assets/content/manifest.json` 同步重算：14 份文件、`total_bytes` 116,120、`content_hash` `b9c420dd26525aca7772663e295741e4d0e176a73211ecd841c454980e0c96fc`。

### 4.2 六组对照（seed 1 / 1000 人 / 1000 tick）

| 组 | 旧 alive/births/deaths | 新 | 变化 |
| --- | --- | --- | --- |
| trade_off | 692/20/328 | **691/20/329** | 死 +1 |
| trade_on | 949/65/116 | **933/65/132** | 死 +16 |
| movement_on | 950/65/115 | **937/65/128** | 死 +13 |
| world_live | 985/12/27 | **984/12/28** | 死 +1 |
| forage_only | 981/36/55 | **980/36/56** | 死 +1 |
| nature_live | 879/75/196 | **867/75/208** | 死 +12 |

机制：黏土与秆草两种新货进同一批市场账本，照旧计税（OPEN-26：抽税＝印钞）；同时茅屋要三种料，凑齐更慢，住处更晚到位。两条叠加，死亡小幅上升。**带宽宽度一条没改**，只把锚点挪到新读数，`cargo test --test baseline` 8 passed。

四组没有带宽的（`trade_off`/`trade_on`）由逐位哈希校验，也已重钉。

## 5. 门禁

| 命令 | 结果 |
| --- | --- |
| `cargo test -p world-sim` | 通过（lib 704 passed，全部集成段 ok） |
| `cargo test -p world-content` | 18 passed |
| `cargo test -p app-api` | 243 passed（lib）+ 全部集成段 |
| `cargo test -p world-store --lib` | 93 passed |
| `cargo run -p kernel-vectors -- --check` | 46 向量 |
| `cargo run -p world-golden -- --check` | 234 向量 |
| `cd tests/population; cargo test --test baseline` | 8 passed |
| `just verify` | **exit 0**：189 段 / 3,486 passed / 0 failed / 9 ignored；`check-generated: OK`；kernel-vectors 46；world-golden 234 零 diff；contracts 1 文件 / 27；studio 79 文件 / 1,166；python 689 passed in 14.96s；ui-class-check 865 类 / 743 token |
| `just test-population` | **exit 0**，185.9 s wall：baseline 8、coverage 4、budget 3、money 1、stages 2、migration 2、movement 1 |
| `just test-replay` | **exit 0**：`session_persistence` 16 + `worldctl golden` 4 |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.67s … freshness=ok exit=0` |

## 6. 偏差

1. **田块与作物顺延**。契约原定本 job 就是第三段「田块与作物」，实现时改成「建筑真实成本与材料量纲」，田块顺延到 JOB-0099。理由：田块与作物要读同一张作物/材料表，先把量纲定下来省一次重钉。
2. **新增两种货而不是复用**。黏土与秆草是真实建筑配比里不可省的两样，不复用石料/木材，因为「土墙」与「木墙」在现实里就是两种材料，而 `food_capacity` 与采伐产出都要按地块种类分。
3. **价格不按质量折算**。仍然是「每单位多少钱」，所以一吨石料与一吨铁在贸易里等价。要改得先决定运力按重量还是按件数，属 JOB-0101。
4. **`mass_kg_per_unit` 不进投影**。`GoodDefRow` 字段未变，界面暂时看不到质量；要做物资页（JOB-0104）时再加。

## 7. 剩余风险

1. **采伐日产量是凭感觉定的常数**。六个数字只是让「一间茅屋两吨半木」在合理天数里凑得齐，没有经过校准；`area_bp` 只是份额、不是面积，所以这些数没有独立物理意义。
2. **质量不参与定价与运力**。一吨石与一吨铁的贸易成本相同；载具运力也还是按克。
3. **建筑只有成本没有维护**。`condition_bp` 落成即满值，没有系统让它下降。
4. **新料的堆积会继续放大 OPEN-26**。抽税＝印钞这条设计取舍在材料交易变多之后更明显，六组对照的税基与工资都涨了；这不是新缺陷，但读数漂移会随材料种类增加而变大。

## 8. 交付物

- `crates/world-sim/src/economy.rs`：`mass_kg_per_unit`、28 条 `GOODS`。
- `crates/world-sim/src/material.rs`：真实配比的 `WORKS`。
- `crates/world-sim/src/systems/extraction_system.rs`：`daily_yield` 与按地块种类发放。
- `assets/content/templates/{goods,works}.json` 与重算的 `manifest.json`。
- `crates/world-sim/src/systems/construction_system.rs` 与 `crates/world-content/tests/embedded.rs` 的用例改写。
- 重钉的四处金样/基线与 `tests/population/baseline.json`。
- 文档：`docs/12` 阶段表与第三处偏差、`docs/06` 三行、`docs/11` §12、`docs/03` 两行、`README.md` 一节。

## 9. 复核命令

```
cargo test -p world-sim
cargo test -p world-content
cargo test -p app-api
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
cd tests/population; cargo test --test baseline
just verify
```

## 10. 落地提交

13887b8（25 个文件，+767 / −223（25 files changed, 767 insertions(+), 223 deletions(-)））
