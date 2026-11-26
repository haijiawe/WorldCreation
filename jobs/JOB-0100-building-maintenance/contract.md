# JOB-0100 契约：房子会旧，修要料也要人

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0100 |
| 状态 | 已交付 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0096（地块与建筑）、JOB-0097（职业与劳动）、JOB-0098（材料量纲） |
| 可并行 | 否：改的是注册表、六组对照与人口门禁 |
| 回滚点 | ff8af27（JOB-0099 绑定提交） |

## 2. 目标

JOB-0096 落下的 `Structure.condition_bp` 一直是满值：房子盖好就永远完好，既不会旧，也不需要修。
于是「资产」在这个世界里没有持有成本，「建筑」也就没有生命周期。本 job 让完好度动起来：

- **子目标 A（折旧）**：每「天」每座已落成的建筑按自己的工期掉一点完好度。
- **子目标 B（维修）**：掉到阈值以下的房子，由本地泥瓦匠从本地市场的料把它修回去。
- **子目标 C（容量打折）**：房子旧了住的人就少——床位、仓容按完好度折算。
- **子目标 D（塌）**：完好度掉到零的房子清出状态，从此不占地块、不提供床位。
- **子目标 E（重钉）**：六组对照的 `state_hash`。

对应能力：CAP-048（聚落实体与器物履历）、CAP-040（资源流）、CAP-048 的「资产」语义。

**非目标**：不做年龄与寿命（JOB-0101）、不做田块与作物（0102）、不引入「维护工」这一独立职业（沿用 BUILDER）、
不做仓容强制（等 JOB-0104）。

## 3. 范围与所有权

**Owned paths**

```
crates/world-sim/src/material.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/systems/maintenance_system.rs
crates/world-sim/src/systems/mod.rs
crates/world-sim/src/systems/construction_system.rs
crates/world-sim/src/systems/occupation_system.rs
crates/world-sim/tests/registry_validation.rs
tests/population/baseline.json
tests/population/tests/coverage.rs
tools/dev/worldctl/src/census.rs
```

**Forbidden paths**

```
assets/content/            （本 job 不加任何内容文档字段，折旧率从工期推）
packages/contracts/        （不加投影类型）
apps/studio/               （界面留到 JOB-0107）
crates/world-content/      （同上）
crates/world-domain/src/version.rs（状态布局没变，schema 不动）
```

## 4. 输入与约束

必读：`docs/12-material-world-design.md` §5（阶段表）、§6（D4 劳动是唯一把人接到生产的桥）、
`crates/world-sim/src/material.rs` 的 `WORKS` 表注释（成本为什么长这样）。

不可违反的不变量：

1. **钱不凭空多**：维修只从市场账本里扣料（`SetGoodStock`），不发钱、不记账外收入。
2. **同一 tick 同一字段只写一次**：折旧与维修都改 `condition_bp`，必须合成一条变异。
3. **维修只能往上**，往下走 `DamageStructure`；工地（未落成）不能修。
4. **没料就不修**，不许欠着账把房子修好（与施工同一条纪律）。
5. **塌掉的房子要清出状态**，不能留一个完好度为零的壳继续占床位。
6. **每个阶段要能在没有该实体的世界空转**（D7）：没有房子时这个系统什么都不写。

## 5. 行为提取

| 输入 | 期望行为 |
| --- | --- |
| 一座落成、完好度满的茅屋，地点没人 | 每「天」掉 5 基点（工期 6 tick → 1,800 天寿命） |
| 一座完好度 6,000 的茅屋，地点八个人、市场有木/土/草 | 扣 3 木 1 土 3 草，完好度修到 7,995 |
| 同上但市场没料 | 只折旧，不扣料、不修 |
| 一座完好度 3 的茅屋 | 当天折旧到 0，发 `RemoveStructure` |
| 一座完好度 5,000、容量 4 的茅屋 | 床位只剩 2 张 |
| 一座完好度 6,000 的茅屋，地点没人 | 只折旧，没人修 |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-sim --lib systems::maintenance_system
cargo test -p worldctl --lib
cd tests/population; cargo test --test coverage
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-sim/src/material.rs`：`REPAIR_THRESHOLD_BP`、`REPAIR_SHARE_BP`、`wear_bp_per_day`、`scaled_capacity`、`repair_materials`。
- `crates/world-sim/src/change.rs`：`Mutation::RepairStructure { id, condition_bp }`（ordinal 41）。
- `crates/world-sim/src/applier.rs`：两条臂（校「已落成、只往上」；落状态）。
- `crates/world-sim/src/systems/maintenance_system.rs`：`maintenance_system`(45)、6 条单测。
- 六组对照 `state_hash` 重钉与登记表重生成（600 → 625）。
- 验收记录与 docs 更新。

## 8. 风险与回滚点

- 风险：折旧率与维修成本是「从工期推出来」的估算，不是实测的经济参数；一间茅屋 5 年、一座瓦房 16 年，
  数量级合理但没有史料支撑。
- 风险：维修要料，料从市场账本扣，这会放大 OPEN-26 的「抽税＝印钞」（税基按成交额算）。六组对照的
  计数器这一步没动，但世界跑得更久之后可能会动。
- 回滚点：`ff8af27`（JOB-0099 绑定提交）。
