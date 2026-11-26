# JOB-0098 契约：建筑成本按真实配比，商品第一次有质量量纲

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0098 |
| 状态 | 实施中（本文件随实现一起提交） |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0096（地块与建筑）、JOB-0097（职业与劳动）、JOB-0095（目录进状态） |
| 可并行 | 否：改的是同一张商品表、同一份内容包与同一组门禁 |
| 回滚点 | 7215107（JOB-0097 绑定提交） |

## 2. 目标

用户的原话是「你房子成本能不能真实一些呀？符合真实世界的规则」。查下来根因不在成本表本身，而在**世界里没有声明一个库存单位是多少质量**：食物按「份」计（`EAT_THRESHOLD = 2000`、口粮每克 1000 基点营养，两克顶一天），原料沿用同一套小数字，于是 `WORKS` 里「二十克木材盖一间茅屋」「四十克木材加五克石头盖一间瓦房」。同时 `extraction_system` 用一刀切的 `PER_WORKER_G: i64 = 100` 再按货种数摊平，所以矿地出石料与矿石的比例永远是 1:1。

本 job 让成本可核对：

- **子目标 A**：每种商品声明 `mass_kg_per_unit`（一个库存单位多少公斤，0 表示按「份」计）。食物保持 0，原料与器物按真实质量写。
- **子目标 B**：`WORKS` 与 `assets/content/templates/works.json` 按真实配比重写：茅屋两吨半木料、一吨土、一吨半草；瓦房六吨木、二十吨石、五吨土、八十公斤铁；磨坊四十吨石（磨盘）；板车三百公斤木、二十公斤铁；飞机六百公斤铁、一百五十公斤工具、两百公斤布。
- **子目标 C**：采伐按货种各算各的日产量，不再把同一份力气摊平；耕地出黏土与秆草、牧地出秆草、水面出鱼。新增两种基础料：黏土（26）、秆草（27）。

对应能力：CAP-040（资源流/库存/生产——本 job 交付「库存单位有量纲、采伐按货种计价」这一段）、CAP-048（聚落实体）。

**非目标**：不做田块与作物（顺延到 JOB-0099，田块要读同一张表，先把量纲定下来）、不做仓储容量强制、不做载具、不做价格随质量折算（价格仍是每单位的钱，不是每公斤的钱）。

## 3. 范围与所有权

**Owned paths**

```
crates/world-sim/src/economy.rs
crates/world-sim/src/state.rs
crates/world-sim/src/change.rs
crates/world-sim/src/material.rs
crates/world-sim/src/systems/extraction_system.rs
crates/world-sim/src/systems/construction_system.rs
crates/world-content/src/model.rs
crates/world-content/tests/embedded.rs
crates/app-api/src/materialise.rs
assets/content/templates/goods.json
assets/content/templates/works.json
assets/content/manifest.json
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/world-golden/golden/world-golden.txt
tests/population/baseline.json
```

**Forbidden paths**

```
packages/contracts/
apps/studio/
crates/world-gen/
crates/world-store/src/archive.rs
```

**共享契约变更**：无。`GoodDefRow` 的字段未增，界面不需要知道质量（要展示时走 JOB-0104 的物资页）。schema 12 → 13 只因为 `Catalog` 里的 `GoodDef` 多了一个字段。

## 4. 输入与约束

必读：`docs/12-material-world-design.md` §5–§6、`docs/09-open-decisions.md` OPEN-29（报价跟账本走）、`docs/05-domain-runtime-contracts.md` §5（状态分段）。

不变量：

1. 食物与原料使用同一套 `Grams`，量纲只作为**声明**存在，不改变任何守恒式（货仍然按克守恒）。
2. 建筑用料只能从市场账本里扣，不能凭空产生；材料不够就整步不动（JOB-0096 已定的规则）。
3. 采伐产出按地块种类发放，不允许「任何地块出任何货」。
4. 新增货种的 id 必须追加在末尾（26、27），不重排 0..=25。
5. `WorldState` 顶层不新增段；新字段只进 `material` 与既有结构体。
6. 内容包与 Rust 常量表必须逐字段一致（`world-content` 的 `the_pack_carries_the_material_tables_in_id_order` 与 `manifest` 校验）。

## 5. 行为提取

| 输入 | 期望行为 | 证据 |
| --- | --- | --- |
| 一间茅屋、木 100 + 土 50 + 草 100 在手、六个人干一天 | 进度 +1500 基点，扣木 7、土 3、草 9 | `construction_system` 单测 `a_hut_goes_up_when_the_materials_are_there` |
| 只有木、没有土与草 | 进度不动，材料一点不扣 | `a_site_waits_for_its_materials` |
| 林地 2000 基点、十个人干一天 | 出木材 14（10 × 7 × 2000 / 10000） | `a_woodland_yields_timber_by_the_area_worked` |
| 矿地 10000 基点、十个人 | 出石料 100、矿石 50（各按自己的日产量） | `a_mine_splits_its_yield_between_stone_and_ore` |
| 耕地 5000 基点、十个人 | 出黏土 40、秆草 30，不出木材 | `a_field_yields_clay_and_thatch_but_a_town_yields_nothing` |
| 城镇地块 | 什么都不出 | 同上 |
| 内容包与 Rust 表比对 | 28 条货、id 有序、质量量纲一致 | `world-content` 的 `the_pack_carries_the_material_tables_in_id_order` |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-content
cargo test -p app-api
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
cd tests/population; cargo test --test baseline
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `works.json` 与 `WORKS` 的真实配比表（含把「料」折算成公斤的注释）。
- `mass_kg_per_unit` 量纲字段与 28 条商品目录。
- 按货种日产量的 `extraction_system::daily_yield`。
- 重钉的四处金样/基线，每处都能解释差异来自哪一行。
- `docs/12` 的阶段表与「三处与计划不同」。

## 8. 风险与回滚

- **风险一**：材料变重之后，`realistic_earth` 里的茅屋可能一间也盖不成（JOB-0097 已经踩过一次：石头全靠矿地，而类地世界没有矿地，一百一十七处工地一间没完工）。缓解：茅屋只用木材，黏土与秆草从耕地与牧地来，类地世界两者都有。
- **风险二**：多出来的两种货进市场账本，会照旧计税（OPEN-26 抽税＝印钞），税基略涨。实测六组对照的死亡数因此上涨 1–16 人，已如实重钉。
- **回滚点**：`7215107`。
