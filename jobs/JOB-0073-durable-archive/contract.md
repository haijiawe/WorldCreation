# JOB-0073 — durable 事件的有边界归档（G2）

| 项 | 值 |
| --- | --- |
| 状态 | in progress |
| 能力 | **无**——基础设施 job，与 JOB-0048（保留策略）、JOB-0058（长跑预算）同类，不改任何 CAP 的状态（我上一版把它写成 CAP-036，那是错的：CAP-036 是「生态资源同步与动物个体观察」） |
| 起始 HEAD | `89c7ddf` |
| 回滚点 | `89c7ddf` |
| 归属 | `world-store`（归档文件编解码与校验）、`world-sim`（`Narrative` 两个字段 + `retention` 的 plan/commit）、`app-api`（保存路径接线）、`worldctl`（长跑臂） |

## 为什么做这个 job

（能力列更正说明：本条曾经写成「CAP-036（叙事日志与保留策略）」。查 `docs/06` 的能力账，CAP-036 是生态资源同步，而叙事日志的保留策略从 JOB-0048 起就没有对应的 CAP——它是内核基础设施。写下这段是因为本仓的规则是「记账错了要留痕地改」，而不是悄悄改掉。）

`Narrative::events` 的 durable 部分至今没有上限。`crates/world-sim/src/retention.rs` 只裁两个 derived kind（`being.contact`、`narrative.tick_digest`，各留 1,000 条），其余事件一条不丢。实测（seed 1 / 200 beings / `realistic_earth` / `--nature on`）：

| tick | 事件总数 | 保留在活日志里 | 其中 derived | 其中 durable |
| ---: | ---: | ---: | ---: | ---: |
| 2,000 | 11,586 | 3,626 | ~2,080 | **~1,546** |
| 10,000 | **56,139** | **8,219** | ~2,080 | **~6,139** |

（derived 是 `being.contact` 与 `narrative.tick_digest` 两族，各封顶 1,000 条；实测约 2,080 是因为裁剪只在游戏日边界发生，最后一天之内新产生的 derived 事件还没被裁到。所以上表的 durable 一列是「保留总数减掉 derived 实测值」，不是另一个独立计数——而 `events_by_kind` 给的是**发射总数**（56,139），derived 在其中占 50,000。）

派生事件已经被封顶，durable 却在按 tick 线性增长——快照体积跟着涨（JOB-0048 记录：同规模 10,000 tick 的 state 从 702 KB 涨到 6.5 MB）。这不是「日志太长」，是**持久化体积没有上界**。

政策已写在 `docs/09-open-decisions.md` OPEN-25：**不给 durable 设丢弃上限，改成有边界的归档**。裁剪不再是删除，而是把最老的一段搬进文件，并在状态里推进一个水位。

## 做法

plan / commit 两段式，因为「写文件」和「改状态」不能是一个原子动作：

1. `retention::plan_archive(state, durable_keep, derived_keep) -> Option<ArchivePlan>` 纯函数：找到要移走的前缀、算出新的链摘要、返回 durable 记录；不碰 IO、不改状态。
2. 调用方（拥有文件句柄的一方）把记录写进归档文件。
3. `retention::commit_archive(state, plan)` 只做状态变更：移走前缀、推进 `archived_through`、写入 `archive_digest`。

顺序必须是 **plan → 写盘 → commit**。写失败时状态保持不变，下一次重算同一个前缀；若先 commit 再写盘，状态会声称一个文件里不存在的摘要。

## 不变量（后续改动不得违反）

1. **durable 永不删除，只搬走。** 移出活日志的每一条都必须出现在归档文件里；`commit_archive` 必须核对「移走的 durable 条数 == plan.archived.len()」。
2. **水位只前进。** `archived_through` 一旦推进就不能回退；`archive_digest` 全零严格表示「什么都没归档」。
3. **校验失败就是失败。** `replay` 发现摘要不符、水位不符、文件缺失时一律报错，**不允许降级为跳过校验**——降级就是静默地停止检查。
4. **归档不改变世界。** 同 seed 两跑，开与不开归档的最终 `state_hash` 必须相同（这是「只改存放处」，与 JOB-0064 的双因子对照同一个思路）。
5. **边界之后活日志有硬上限，且与 tick 数无关。** 长跑把 tick 乘 5，`events_kept` 不得乘 5。
6. **plan 是纯的。** `plan_archive` 不得读时钟、不得读文件、不得依赖迭代顺序以外的东西；同一状态必须得到同一个 plan。
7. **归档文件归 `world-store` 独占**（OPEN-22）：其它模块不得拼这个文件名，路径只从 `WorldPaths` 取。
8. **写失败不得污染状态**，且不得留下半条记录（头部水位与记录数必须一起更新）。
9. **不许为了绿而放宽断言或删测试**；schema 字面量一律改成从 `SchemaVersion::CURRENT` 派生。

## 本 job 不做

- **不压缩归档文件**（README 级别的取舍：先证明边界正确，再谈体积）。
- **不在 durable 内部做二级分级**（那需要一张重新开始猜的表）。
- **不改 `DERIVED_KEEP` 的语义**（derived 仍然是被丢弃，不是被归档）。
- **不动叙述库 `narrative.sqlite`**（那是正文旁路，D-NARR-1，另一个 job）。

## 判据（先声明，后实现）

1. 归档不改变世界：同 seed 两跑的最终 `state_hash` 相同。
2. `replay` 从（快照 + 归档 + 活日志）重建出的 `state_hash` 与在线跑一致；删掉归档里任一条记录后 replay 必须失败。
3. 边界之后 `events_kept` 与 tick 数无关（tick 乘 5，kept 不乘 5）。
4. 数量对账：写入归档的条数 == 从活日志移走的 durable 条数；任何 durable 事件既不在归档也不在活日志 = 失败。

## 验收命令

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e            # 源码变过，先跑 just test-e2e-rebuild
```
