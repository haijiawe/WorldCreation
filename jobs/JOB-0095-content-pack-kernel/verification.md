# JOB-0095 验收记录 — 内容包内核

## 1. 结论

内容包从 7 份文档扩到 13 份，世界的定义搬进了状态，快照版本 9 → 10。四条门禁全绿：`just verify`
**exit 0**（189 段 / 3,466 passed / 0 failed / 9 ignored）、`just test-population` **exit 0**（87.0 s）、
`just test-replay` **exit 0**、`just test-e2e-rebuild` **exit 0**。

## 2. 已实测

### 2.1 内容包扩容（`cargo test -p world-content` → 18 passed）

| 文档 | 条数 | 说明 |
| --- | ---: | --- |
| `templates/goods.json` | 26 | 与 JOB-0094 的 `GOODS` 表逐字段一致（id / code / name_zh / category / base / target_stock / nutrition_bp / perish_ticks） |
| `templates/recipes.json` | 9 | 只有磨面是活的，其余八条等原料 |
| `templates/works.json` | 9 | 6 建筑（茅屋/瓦房/粮仓/工坊/马厩/磨坊）+ 3 载具（板车/小船/飞机） |
| `templates/breeds.json` | 5 | 牛/羊/猪/鸡/马；鸡没有 `species` 键（`#[serde(default)]` 已验证） |
| `templates/crops.json` | 7 | 麦/稻/玉米/土豆/蔬菜/棉/亚麻，气候标签全部取自 biosphere 的 15 个 climate_code |
| `rules/material.json` | 1 | 地块面积上限、租金、仓储容量与损耗、矿脉产出与储量、收成劳动、四季产量基点 |

`manifest.json` 重算到 **14 files / 114,498 B**，`content_hash = fc2a415e3b3fee7ef259b78cba9aa46cefa6b59ffc982acb401be50f30635b25`；
`cargo run -q -p boundary-check -- --check-assets` → `listed_files=14 json_files=14 bytes_verified=114498 violations=0`。

### 2.2 校验真的会拒（新增四条 `embedded.rs` 用例，world-content 14 → 18）

- `the_pack_carries_the_material_tables_in_id_order`：六张表的条数与 id 顺序/唯一性，`field_yield_bp_by_season` 四条，`parcel_area_cap_bp <= 10000`。
- `crops_only_name_climates_the_biosphere_knows`：七个作物的气候标签全在 `biosphere_rules().climate_codes` 里。
- 既有 `the_pack_rejects_an_unknown_key` 仍然通过：新表也都是 `deny_unknown_fields`。
- `a_recipe_that_names_a_missing_good_is_refused` 与 `a_recipe_that_feeds_itself_is_refused`：用 `parse_with(path, edit)` 从盘上读一份、改一处、再喂给加载器，断言 `ContentError::Structure` 且 reason 含 `unknown good` / `produced from itself`。

### 2.3 目录进状态（`cargo test -p world-sim` → lib 684 passed，全 crate exit 0）

- `WorldState` 末尾追加 `material: Material`，`Material { catalog: Catalog }`，`Catalog { goods: Vec<GoodDef> }`。
- `WorldMeta` 末尾追加 `content_hash: [u8; 32]` 与 `content_origin: u8`（`CONTENT_ORIGIN_BUILTIN = 0` / `CONTENT_ORIGIN_USER = 1`）。
- `Material::default()` 手写成带内置目录（不能 derive：空目录会让所有既有单测找不到货）。
- `economy.rs` 抽出 `price_at` / `clamp_price_to` 两份共用数学，新增 `next_price_in` / `relief_in` / `perish_bp_in` / `perish_loss_in` / `edible_preference_in` / `grams_to_satiate_in`，旧签名全部委托给带目录的版本。
- 三个系统改读状态：`market_system`（报价与腐坏）、`consumption_system`（进食顺序与饱腹换算）、`trade_system`（目标库存）。

### 2.4 schema 与生成通路（`cargo test -p app-api` 全绿）

- `SchemaVersion::CURRENT = 10`；`world-store` 的 `SUPPORTED_SCHEMA_VERSIONS = &[10]`。
- `generate_with_pack(input, pack)` / `materialise_with_pack(generated, pack, correlation_id)`；旧的 `generate` / `materialise` 内部用内置包调用它们。
- app-api 新增 `world-content` 依赖（已登记 `docs/dependency-rules.json`），`catalog_from_pack` / `recipes_from_pack` / `content_hash_bytes` 三个编译函数带 `Internal` + `content-unavailable` / `content-hash-malformed` 原因码。
- 物化哈希重钉：`REALISTIC_EARTH_SEED_ONE_STATE_HASH` `c3302c81…` → `64000c38…`。

### 2.5 重钉的四类金样/基线

| 项 | 变化 |
| --- | --- |
| `kernel-vectors/golden/kernel-vectors.txt` | 8 行变（`schema_version` 9 → 10），3,418 → 3,420 B，44 向量 |
| `world-golden/golden/world-golden.txt` | 1 行变（`world.dataset.content_hash`），234 向量零结构变化 |
| 物化哈希 | `c3302c81…` → `64000c38fccd…`（实际 `64000c3835f37a1bdb9d4fdd67c753e104048fc6f7927dab32b32198bdb1c677`） |
| `tests/population/baseline.json` | 六臂 `state_hash` 全换，计数器与 band 一个未动 |

六臂（`Baseline::measure`，seed 1 / 1000 beings / 1000 ticks）：

| arm | alive/births/deaths | 新 hash（前 16） | JOB-0094 hash（前 16） |
| --- | --- | --- | --- |
| trade_off | 695/18/323 | `41145405…` | `7813e4de…` |
| trade_on | 863/71/208 | `af47272e…` | `7098c914…` |
| movement_on | 864/74/210 | `d4c2af2b…` | `6474b56c…` |
| world_live | 893/10/117 | `f3d8b92d…` | `3465d47e…` |
| forage_only | 885/37/152 | `2ad3f7b0…` | `9513971666…` |
| nature_live | 790/18/228 | `79d467d3…` | `46e933b4…` |

`just test-population` 里六条 provenance 全部 `BIT-IDENTICAL`，说明重钉与实测一致。

### 2.6 门禁读数

| 命令 | 结果 |
| --- | --- |
| `just verify` | **exit 0**，189 段 / 3,466 passed / 0 failed / 9 ignored（JOB-0094 是 3,462，+4 = 四条新 embedded 用例） |
| `check-generated` | OK |
| `kernel-vectors` | OK（3,420 B，44 向量） |
| `world-golden` | OK（234 向量，33 archetype/seed 世界） |
| `packages/contracts` | Test Files 1 / Tests 27 |
| `apps/studio` | 79 文件 / 1,166 passed |
| `python` | 689 passed in 15.67s |
| `ui-class-check` | OK（865 css classes / 743 jsx tokens / 0 orphans / 0 dead blocks） |
| `just test-population` | **exit 0**，87.0 s wall；baseline 8 / migration 2 / budget 3 / coverage 4 / money 1 / stages 2 |
| `just test-replay` | **exit 0**，session_persistence 16 + worldctl golden 4 |
| `just test-e2e-rebuild` | **exit 0**，`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.44s … freshness=ok` |

## 3. 推断（未直接测量）

- 目录让快照大约多 30 KB：这是按 26 条 `GoodDef` × 每个字段的 postcard 编码估的，没有单独量一份快照的字节差。
- 「同一个 seed 重放不受用户改包影响」是从「目录在状态里」推的，没有用两份不同内容包对跑同一个 seed 做对照实验（用户包通路本身也还没有入口，见 §5）。

## 4. 未验证

- 用户内容包（`ContentOrigin::User`）只有 `load_from_dir` 这一条代码路径被单测覆盖（`load_from_dir_agrees_with_the_embedded_pack` 断言 origin 为 User、其余内容与内置包逐字段相同），没有一份「真的改过数值的用户包」跑过世界。
- 建筑、载具、家畜、作物四张表没有任何系统读它们，所以它们的运行时行为是零 —— 只验证了「能加载、能被校验」。
- 没有实测过任何真实存档的 schema 10 兼容性（没有真实用户存档；`.tmp` 下的开发产物都是 9 的，必然被拒）。

## 5. 偏差

1. **用户包 CRUD 与 `create_world` IPC 移出本 job**：计划原文的 JOB-0095 含「create_world 与包 CRUD」，实际移到 JOB-0099（与自定义编辑器同一批）。理由：CRUD 只有编辑器看得见，单独做等于写一堆没有界面的 IPC；内核只负责「能读一份包并把定义固化进世界」。
2. **`Recipe.inputs` 的限制沿用到内容包**：JOB-0094 时发现的「屠宰/挤奶/剪毛/捕鱼做不成配方」问题在内容包里同样成立 —— `GoodAmount` 只能表达「多少克某种货」，表达不了「一头活畜」。`recipes.json` 因此只有 9 条，`RecipeId` 3–6、7、8、14 号仍空着，归 JOB-0097。
3. **`kernel-vectors` 的 8 行变化来自 schema 号**，不是随机数或 ID 布局变动 —— 已逐行核对，只有 `schema_version` 字段 9 → 10。
4. **金样 `world-golden.txt` 只换了内容哈希那一行**：生成器的 L0–L6 输出结构没有变，变的是「这份内容包是哪一版」。

## 6. 剩余风险

1. **内容改动会换掉所有世界的哈希**：本 job 只是把定义搬进状态，六个基线臂的 `state_hash` 就全换了一轮而计数器一个未动。以后每次改内容包数值都要重走「重钉金样 + 重钉六臂 + 解释哈希为什么变」，成本随内容复杂度上升。
2. **`GoodId::is_known()` 接受 `USER_LIMIT` 以上的 code，但没有任何写入路径**：`catalog_from_pack` 用 `is_known()` 放行用户货号，用户包一旦写 1000 以上的 id 就能进目录；目前没有界面能写，也没有系统会引用它们。若将来出现「目录里有货但配方引用不到」的情况，症状会是静默无生产。
3. **`read` 工具截断事故的同类风险还在**：本 job 期间没有复现，但大 JSON（`baseline.json`、`manifest.json`）依然只能用 `node:fs` 读写，不能用 `read` 的结果回写。

## 7. 交付物

- `assets/content/`：五张新模板表、一份新规则表、重算的 `manifest.json`。
- `crates/world-content/`：六张表的类型、五个 id 索引、`validate_material`、`validate_recipe_graph`、`ContentOrigin`、四条新用例。
- `crates/world-sim/`：`Material` / `Catalog` / `GoodDef`、`Material::default()` 带内置目录、六个 `*_in(catalog, …)` 函数、三个系统改读状态。
- `crates/world-domain` + `crates/world-store`：schema 10。
- `crates/world-gen` + `crates/app-api`：`generate_with_pack` / `materialise_with_pack` 与目录编译。
- 重钉：kernel-vectors、world-golden、物化哈希、六臂哈希。
- 文档：`docs/05`（十段状态与 schema 10）、`docs/06`（CAP-040/042）、`docs/09`（OPEN-30）、`docs/11`（§9）、`docs/03`（两行）、`README.md` 新节。

## 8. 复核方式

```
cargo test -p world-content
cargo test -p world-sim
cargo test -p app-api
cargo run -q -p boundary-check -- --check-assets
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
just test-population
```

## 9. 提交

20ecd9c（36 个文件，+2598 / −116（36 files changed, 2598 insertions(+), 116 deletions(-)））
