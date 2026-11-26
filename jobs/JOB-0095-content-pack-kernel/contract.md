# JOB-0095 — 内容包内核：十三个文档、目录进状态、schema 10

## 1. 身份与状态

| 项 | 值 |
| --- | --- |
| job_id | JOB-0095 |
| 状态 | 已实现，待验收 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 | JOB-0094（26 种商品、9 条配方） |
| 可并行 | 否（改 schema 与状态布局，所有后续 job 都要跟） |
| 回滚点 | 8d444f0（JOB-0094 提交） |

## 2. 目标

JOB-0094 把商品从两种扩到二十六种，但那些定义写死在 `crates/world-sim/src/economy.rs` 的 `GOODS` 常量表里。用户要「自定义一切」，第一步是让定义成为数据而不是代码：内容包从七份文档扩到十三份，世界把自己用到的定义编译进状态，之后一切以状态为准。

三条子目标：

1. **内容包能表达物质层**：新增 `templates/goods.json`、`templates/recipes.json`、`templates/works.json`、`templates/breeds.json`、`templates/crops.json`、`rules/material.json` 六份文档，全部 `deny_unknown_fields`，并做交叉引用校验（引用了不存在的货、作物写了不存在的气候、配方自指）。
2. **目录进状态**：`WorldState` 末尾追加 `material.catalog`（`Vec<GoodDef>`），`WorldMeta` 追加 `content_hash` 与 `content_origin`；市场报价、消费偏好、贸易目标库存都改读这份目录，不再读编译期常量表。
3. **schema 9 → 10**：旧 payload 一律拒绝、不迁移；`generate_with_pack` / `materialise_with_pack` 让生成器与物化接受显式传入的内容包。

对应 capability：CAP-040（资源流与生产）、CAP-042（市场）。

非目标：

- 用户内容包的 CRUD、导入导出与 `create_world` IPC 移到 JOB-0099（与自定义编辑器同一 job 才有意义）。
- 地块、建筑、载具、家畜、田块的状态实体属 JOB-0096~0098。
- 不改归档格式（仍是 v2）。

## 3. 范围与所有权

Owned paths：

```
assets/content/manifest.json
assets/content/rules/material.json
assets/content/templates/{goods,recipes,works,breeds,crops}.json
crates/world-content/src/{lib,model,pack}.rs
crates/world-content/tests/embedded.rs
crates/world-sim/src/{state,economy}.rs
crates/world-sim/src/systems/{market,consumption,trade}_system.rs
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-gen/src/pipeline.rs
crates/app-api/{Cargo.toml,src/materialise.rs}
crates/app-api/src/state_view/economy.rs
docs/dependency-rules.json
tests/kernel-vectors/golden/kernel-vectors.txt
tests/world-golden/golden/world-golden.txt
tests/population/baseline.json
```

Forbidden paths：

```
apps/studio/**
packages/contracts/**
crates/world-store/src/archive.rs
crates/world-domain/src/{envelope,ids}.rs
```

共享契约变更：`world-content` 新增六个表的类型与 `ContentOrigin`；`app-api` 新增对 `world-content` 的依赖（已登记 `docs/dependency-rules.json`）。`ProjectionRequest` / 冻结投影一字未改。

## 4. 输入与约束

必读：`crates/world-content/src/pack.rs`（`REQUIRED_DOCUMENTS`、`parse`）、`crates/world-content/src/model.rs`（`Manifest` 的 `deny_unknown_fields` 惯例）、`crates/world-sim/src/state.rs`（`WorldState` 字段顺序即 wire 格式，只能追加）、`crates/world-gen/src/pipeline.rs:53`、`crates/app-api/src/materialise.rs:161/203`、`docs/05-domain-runtime-contracts.md` §5。

快照：`SchemaVersion::CURRENT = 10`。

不可违反的不变量：

1. `WorldState` 字段只能末尾追加，不许重排 —— 重排等于换 wire 格式。
2. `manifest.json` 的 `content_hash` 必须与 `boundary-check --check-assets` 的算法逐位一致（真制表符拼 `path<TAB>sha<TAB>bytes<LF>`）。
3. 内置货号 `0..=25` 的语义永不变；用户货号从 `GoodId::USER_LIMIT = 1000` 起。
4. 目录里查不到的货，价格原价返回、营养为零、腐坏为零 —— 不许 panic。
5. 配方图不许有环（货不能由自己产出）。
6. 新增导出类型要同时登记四处：Rust 导出表、`contracts-gen` 登记与排序清单、`packages/contracts` 冻结清单、重新生成的 `bindings.ts`。

## 5. 行为提取

| 场景 | 修前 | 修后 |
| --- | --- | --- |
| 内容包文档数 | 7 | 13 |
| 商品定义来源 | `economy.rs` 常量表 | `WorldState.material.catalog`（由包编译） |
| 配方表来源 | `economy::default_recipes()` | 包 → `state.economy.recipes` |
| 快照版本 | 9 | 10 |
| 旧快照 | 接受 | 拒绝 |
| 世界元数据 | 无内容来源 | `content_hash` + `content_origin` |
| 生成器入参 | 隐式内置包 | `generate_with_pack(input, pack)` |

## 6. 验收命令

```
cargo test -p world-content
cargo test -p world-sim
cargo test -p app-api
cargo run --quiet -p boundary-check -- --check-assets
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- 六份新内容文档与重算的 `manifest.json`（14 files / 114,498 B）。
- `ContentPack` 的六个新表、五个索引、`validate_material`、`validate_recipe_graph`。
- `WorldState.material.catalog` / `WorldMeta.content_hash` / `content_origin`。
- `generate_with_pack` / `materialise_with_pack` 与 app-api 的目录编译。
- 重钉的金样、kernel-vectors、物化哈希、六臂哈希。
- 本文件、`verification.md`、docs 同步与 README 新节。

## 8. 风险与回滚

- 目录编译进状态让快照变大（约 +30 KB postcard），且任何内容改动都会换所有世界的 state_hash。已接受：这是确定性重放与审计的前提。
- 内核改了 schema，所以 0095 之后所有快照都不再兼容；0095 之前的开发产物直接作废。
- 回滚点 `8d444f0`：`git checkout 8d444f0 -- <owned paths>` 可回到 JOB-0094 的两种商品世界。
