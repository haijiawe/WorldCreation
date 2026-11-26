# JOB-0097 契约：职业与劳动

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0097 |
| 状态 | 实施中（本文件随实现一起提交） |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0096（地块与建筑）、JOB-0095（目录进状态） |
| 可并行 | 否：改的是同一个 world-sim 内核与同一份门禁 |
| 回滚点 | 104253c（JOB-0096 绑定提交） |

## 2. 目标

JOB-0096 让世界有了地块和建筑，但**干活的人没有身份**：`production_system` 把每个地点的所有活人都当成同一个数字 `workers`，因此磨面的、打铁的、盖房的、种地的全是同一批人，任何配方都只要「这个地点有活人」就跑。于是出现了两个可测的后果：

1. **没有分工**：一个只有四个人的村子能同时磨面、织布、炼铁，只要有原料。
2. **工资不问职业**：`market_system` 把税基的一半按人头平均分给所有活人，失业者与工匠同酬。

本 job 把「人—劳动—生产」这条线接上：

- **子目标 A**：每个居民有一个职业（`Trade`），职业由所在地点的产出条件决定（有耕地就有人种地，有林地就有人伐木，有原料就有人磨面/烤制/织布/炼铁/木工，有工地就有人当泥瓦匠）。
- **子目标 B**：配方只由**对上牌的人**驱动；地点一旦分过工，没有对应手艺的配方一条都不跑。
- **子目标 C**：工资只发给有职业的人，份额按技能加权；技能随工龄增长，只影响分钱权重，不影响产量。
- **子目标 D**：住宅与工作地点成为可指认的实体：`SetBeingHome` / `SetBeingWorkplace` 指向已落成的建筑，住所容量决定谁能住进去。

对应能力：CAP-048（聚落实体：场所、物资、个体、器物履历——本 job 交付「个体有职业有住所」这一段）、CAP-040（资源流/库存/生产）。

**非目标**：不做雇主实体（工资仍从公帑出）、不做职业培训与转行成本、不做配方自带手艺（等 JOB-0101 把职业搬进内容包）、不做失业救济。

## 3. 范围与所有权

**Owned paths**

```
crates/world-sim/src/labour.rs
crates/world-sim/src/systems/occupation_system.rs
crates/world-sim/src/systems/production_system.rs
crates/world-sim/src/systems/market_system.rs
crates/world-sim/src/systems/construction_system.rs
crates/world-sim/src/systems/mod.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/state.rs
crates/world-sim/src/material.rs
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-content/src/pack.rs
assets/content/templates/works.json
assets/content/manifest.json
crates/world-sim/tests/registry_validation.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/world-golden/golden/world-golden.txt
crates/app-api/src/materialise.rs
tests/population/baseline.json
tests/population/src/lib.rs
tests/population/tests/baseline.rs
tests/population/tests/coverage.rs
tools/dev/worldctl/src/census.rs
```

**Forbidden paths**

```
packages/contracts/**            （本 job 不改投影 DTO）
apps/studio/**                   （界面留到 JOB-0103）
crates/world-store/src/archive.rs（归档格式 v2 不动）
```

**共享契约变更**：`SchemaVersion` 11 → 12（`Society` 末尾追加 `roles`）；`works.json` 的 `kind` 白名单扩出 `dwelling`；茅屋材料去掉石料。

## 4. 输入与约束

必读：`docs/12-material-world-design.md` §4（数据模型草案）、§5（阶段表第 2 段）、§8 决策 D4（劳动是唯一把人接到生产的桥）；`docs/05-domain-runtime-contracts.md` 的系统表；`docs/06-feature-matrix.md` 的 CAP-048 / CAP-040。

不变量：

1. `WorldState` 的字段顺序即 wire 格式，只能在末尾追加；`Society.roles` 追加在 `intents_decided_at` 之后。
2. `Being` 一条字段都不加：全仓约 150 处 `Being { .. }` 字面量。角色走同位表，缺席即 `Role::default()`。
3. 钱只有一个来源：抽税。本 job 不新增铸币路径，只改**分给谁**。
4. 产量不得由技能缩放：技能只影响工资权重，否则「为什么这批少两成」会是三变量联立的谜。
5. 没有分过工的地点必须退回「人人都是万用工人」，否则 JOB-0094 之前的单测夹具全部失效。
6. 新系统必须按「阶段 + 系统号」登记进 `ALL_META`，否则 `the_declared_metadata_match_the_live_registry` 会红。
7. 已落成的判定只有一处：`Structure::is_built()`（`progress_bp >= 10000`）。

## 5. 行为提取

| 给定 | 当 | 则 |
| --- | --- | --- |
| 一个有 2 块 ARABLE、1 块 WOODLAND、8 个居民的村子 | 职业系统跑一遍 | 5 个农夫、3 个林工，没有磨坊工（没有谷物） |
| 一个有工地（未落成）的村子 | 职业系统跑一遍 | 至少 2 个泥瓦匠 |
| 一间容量 4 的茅屋、6 个居民 | 职业系统跑一遍 | 恰好 4 人拿到 home，其余为空 |
| 4 个 FARMER、800 克口粮、200 克奶 | 生产系统跑一遍 | 一个馒头都不出（没有厨师） |
| 4 个 BAKER、同样的原料 | 生产系统跑一遍 | 12 个馒头 |
| 一个没分过工的地点 | 生产系统跑一遍 | 仍然「人人都是万用工人」，配方照旧跑 |
| 国库 100、税基一半是 50、两个在职者技能 0 与 10000 | 市场系统跑一遍 | 两人分别拿到 25 与 25（权重 1000 与 11000 归一） |

## 6. 验收命令

```
cargo test -p world-sim --lib systems::occupation_system
cargo test -p world-sim --lib systems::production_system
cargo test -p world-sim
cargo test -p world-store --lib
cargo test -p worldctl --lib
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-sim/src/labour.rs`（职业码表、`Role`、`trade_for_recipe`、技能增长与工资权重）
- `crates/world-sim/src/systems/occupation_system.rs`（系统 44，每 24 tick 一次）
- 分工生产、按职业发薪、住所容量只算 `dwelling`
- 四个新变异与 applier 校验
- schema 12、冲突表重生成、四类金样重钉、六个对照组重钉
- `jobs/JOB-0097-trades-and-labour/{contract.md,verification.md}`

## 8. 风险与回滚点

- 风险：`hands_for` 的权重上限可能仍不够磨完全部农业余量，谷物会继续堆在市场上；这是设计可见的后果，写进验收记录的剩余风险。
- 风险：`bread` 需要奶，而奶要等 JOB-0099 的畜群，所以它现在是死配方。
- 风险：工资仍从公帑出，「雇主实体」要等 JOB-0100，这半个设计没交付。
- 回滚点：`104253c`（JOB-0096 绑定提交）。
