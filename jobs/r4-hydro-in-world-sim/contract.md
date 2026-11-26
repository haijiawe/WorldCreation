# R4 水文接入 world-sim · 契约

> 本文件是实现前写的骨架，随做随补；实测证据全部落在 `verification.md`。

## 1. 目标

1. `world-hydro` 加 serde 派生（只加派生与注释，不动算法）。
2. `WorldState` 追加第 13 个字段 `hydro`（`world_ruleset` 之后）。
3. `SchemaVersion::CURRENT` 21 → 22；`SUPPORTED_SCHEMA_VERSIONS` → `&[22]`。
4. 新建 `HydrologySystem`（`parallel_safe: false`，`ALL_META` 47 → 48）。
5. 重钉三条基线：kernel-vectors 4 行、物化哈希、人口基线 6 臂。

## 2. 不可逆边界

- postcard 是位置编码：`WorldState` 字段顺序即 wire 格式，只能追加。
- `state.rs` 与 `version.rs` 必须同批改，否则版本门禁全绿而快照错位（analysis §7）。

## 3. 允许修改路径（最终确定）

派单给的清单，加上 lead 裁决扩的两处，再加上两条「只改分类、不改行为」的连带：

```text
crates/world-hydro/Cargo.toml                 （加 serde）
crates/world-hydro/src/*.rs                   （只加派生与注释）
crates/world-sim/Cargo.toml                   （加 world-hydro 依赖）
crates/world-sim/src/state.rs                 （第 13 字段 + Hydro 段）
crates/world-sim/src/change.rs                （SetSoilWater + discriminator）
crates/world-sim/src/applier.rs               （validate/land 两个 arm + 查重键第五维）
crates/world-sim/src/systems/hydrology_system.rs（新建）
crates/world-sim/src/systems/mod.rs           （注册，ALL_META 48）
crates/world-sim/tests/registry_validation.rs （48 + 冲突集 888）
crates/world-domain/src/version.rs            （21 → 22）
crates/world-store/src/snapshot.rs            （&[22] + 两条版本测试）
crates/app-api/src/materialise.rs             （物化哈希 + 变更史）
docs/dependency-rules.json                    （world-sim 加 world-hydro）
tools/dev/worldctl/src/census.rs              （shipped 计数 31 → 32）
tests/population/tests/coverage.rs            （CORE 加 51）
tests/kernel-vectors/golden/kernel-vectors.txt
tests/population/baseline.json
jobs/r4-hydro-in-world-sim/*
```

## 4. 验收命令（实测结果见 verification.md §14）

（见 verification.md §14 的 10 条与它们的退出码）

## 5. 进度

- [x] 读源码
- [x] world-hydro serde
- [x] WorldState + Hydro 段
- [x] 版本 21 → 22
- [x] HydrologySystem + Mutation::SetSoilWater
- [x] 三条基线重钉
- [x] 十条验收
- [x] 复核：365 天水账 + 缺水状态探针（§18）
- [x] 复核：`just verify` 全链 exit 0，性能基准三处计数修正（§19）
