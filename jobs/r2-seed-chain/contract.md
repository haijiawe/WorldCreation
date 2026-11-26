# r2-seed-chain 契约

> 状态：实现完成（本次为 brief 第 1 次运行）。范围与依据见 `jobs/r2-seed-chain/design.md` §5。

## 1. 范围

R2 的代码那一半：种子链真接线 + `provenance` 段 + `GeneratorVersion` 升档。

| # | 交付 | 落点 |
|---|---|---|
| 1 | S0/S1/S2/S6/S7 五个 level 常量与派生函数、`Scale` 枚举、`LayerSeeds` 链结构 | `crates/world-gen/src/seeds.rs:55-63`、`:124-152`、`:213`、`:310` |
| 2 | `WorldProvenance` / `LayerProvenance` / `DatasetProvenance` / `SeedChain` / `LevelSeed` | `crates/world-gen/src/provenance_section.rs:42/62/75/89/125` |
| 3 | `WorldOutput` 末尾追加 `provenance` | `crates/world-gen/src/output.rs`（`feedback` 之后） |
| 4 | 判别力测试 | `crates/world-gen/tests/provenance_section.rs` |
| 5 | `GeneratorVersion` 2 → 3 | `crates/world-gen/src/version.rs:29` |
| 6 | 七层消费方改用层种子 | `meta.rs` / `celestial.rs` / `geology.rs` / `climate.rs` / `biosphere.rs` / `civilization.rs` |
| 7 | 金样重钉 | `tests/world-golden/golden/world-golden.txt` |

## 2. CAP 与设计格

- CAP：CAP-014（种子派生链），沿用既有登记，不新增 CAP。
- 设计格：S0–S7 的种子层本次由「无」变为「有独立派生 key 且被消费」；`provenance` 段覆盖 L0–L6 七格。
- 目标 D 级：**D2**（有代码、参数、失败路径与测试）。**不是 D3**——S0–S2 仍然只有目录与指纹，没有任何宇宙/星系物理实现。

## 3. 边界

允许修改并已修改：

```text
crates/world-gen/src/**                 （seeds.rs / provenance_section.rs 新建 / output.rs / pipeline.rs / types.rs / config.rs / version.rs / lib.rs / layers/*.rs）
crates/world-gen/tests/**               （provenance_section.rs 新建；celestial / meta / pipeline / layers_l2_l3 / layers_l4_biosphere 重钉）
tests/world-golden/golden/world-golden.txt
docs/15-144-grid-audit.csv              （只改 code_evidence 列）
docs/13-world-engine-core-rewrite.md    （只改 §R2 完成度表）
jobs/r2-seed-chain/contract.md          （新建）
jobs/r2-seed-chain/verification.md      （新建）
```

未修改（本批禁止或无需改）：`crates/world-domain/**`、`crates/world-sim/**`、`crates/world-store/**`、`crates/world-hydro/**`、`crates/app-api/**`、`tools/dev/repo-map/**`、`docs/dependency-rules.json`、`justfile`、`tests/kernel-vectors/golden/kernel-vectors.txt`。

## 4. 回滚

`git revert` 本批提交即可：`GeneratorVersion` 回到 2、`WorldOutput` 去掉末尾字段、七层回到根种子、金样用旧值重钉。没有数据迁移需要撤销——本批不写 migrator，旧版本世界一律被 `require_current` 拒绝。

## 5. 明确的非目标

- 不接 256 位根种子（仍走 `SeedFingerprint::from_u64` 兼容路径）。
- 不把 `provenance` 放进 `WorldState`，因此 `SchemaVersion` 停在 22。
- 不做 S0–S2 的任何物理实现（全 N 体、功率谱、星系目录）。
- 不写 migrator。
