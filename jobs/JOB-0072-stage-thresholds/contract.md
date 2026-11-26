# JOB-0072 — 文明阶段门槛标定（G5）

| 项 | 值 |
| --- | --- |
| 状态 | completed |
| 能力 | CAP-057（社会发展路径、文明阶段）——仍 `部分`，本 job 只关掉「门槛未标定」这一个缺口 |
| 起始 HEAD | `86fda9b` |
| 回滚点 | `86fda9b` |
| 归属 | `world-sim`（`society.rs`）、`tests/population` |

## 为什么做这个 job

`Tribe 50 / Chiefdom 500 / State 5,000 / Empire 50,000` 这组数字从 JOB-0008 起就没被测量过：它们照着真实历史阶梯的形状（几十、几百、几千、几万）写下来，而这个仓库生成的世界根本装不下那么多人。JOB-0008 自己的记录里已经写了「C1 基线 691 人只能走到 `chiefdom`」，也就是**上面两级从来没有到达过**。

一个永远到不了的阶段不是设计，是装饰品——它让 UI 上永远灰着两级、让 `SetCivilizationStage` 的顶两级永远没有生产者、让「阶梯」这句话在最后两级上是假的。

## 做法

先测量，再动数字，最后用真实运行证明每一级都能爬。

1. 写一个临时探针（`worldctl` 的 `g5probe` bin，落地前删除），跑 16 个世界：11 个 archetype × seed 1，加 `realistic_earth` seed 1–6，每个 3,000 tick，用**生产注册表**（37 系统）。
2. 记录每个世界的峰值人口与每一次阶段跃迁（`census` 不报阶段，所以只能自己跑循环）。
3. 按实测重钉四个门槛：只动坏掉的两级。
4. 用真实入口证明：`realistic_earth` seed 3 爬到 `empire`，seed 1 停在 `state`。

## 不变量（后续改动不得违反）

1. **每一级都必须至少有一个实测世界到达**——没有世界到达的门槛就是装饰品，测试会红。
2. **顶阶必须稀有但不能不可达**：16 个实测世界里命中它的世界数落在 2–8 之间。
3. **阶梯严格递增**，且每一级至少比下一级高三分之一——挨在一起的两个门槛等于没有门槛。
4. **顶阶不得超过生成器能装下的人口**（最大 archetype 的座位数与最大实测峰值两个上界都要满足）。
5. **改门槛必须同批重钉人口基线**：`Civilization.stage` 是世界状态的一部分，阶段在哪个 tick 到达会改 `state_hash`。
6. **重钉基线前必须逐字段确认计数器未变**；计数变了就说明这次改动不是「纯状态表示」变化，理由要重新查，不许直接覆盖。
7. **不许为了让测试变绿而放宽 band 或删测试**。
8. **临时探针不进仓库**：证据留在 `_measurements/`，二进制与源码删掉。

## 本 job 不做

- **不改生成器规模**。要真正支持几千上万人的「国家/帝国」，需要更多 location 或更大容量，那是生成器与世界规模的事，会把 33 个世界金样、全部人口基线与 C1 性能基线一起推平，属于另一个决策（`docs/09`）。
- **不改阶梯形状**（仍是五级单向、`Band` 起、不可逆）。
- **不做多路径发展**（CAP-057 的另一半缺口）。
- **不动科技门**（`Agriculture`/`Writing`/`Metallurgy` 与阶段的关系不变）。

## 验收命令

```powershell
cargo test -p world-sim --lib society::
cargo test --manifest-path tests/population/Cargo.toml
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e            # 源码变过，先跑 just test-e2e-rebuild
```
