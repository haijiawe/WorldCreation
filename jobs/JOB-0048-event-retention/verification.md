# JOB-0048 — 事件日志裁剪验收记录

> 判定：**completed**（技术债）。修的是 JOB-0044/0045/0046 三批反复记录的同一风险：
> `Narrative::events` 只增不减，长跑世界无界增长。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`908a53e`**「Land JOB-0048: the narrative log keeps history and bounds the noise」 |
| 前一个绿点 | `2cfb2d0`（JOB-0047 收口，29 target / 904 passed） |
| 起始 HEAD | `2cfb2d0` |
| 变更规模 | ****22 files changed, 7,990 insertions(+), 2 deletions(-)**** |
| 判定 | **completed**（技术债；施工完成：政策落地、9 条集成测试、8/8 变异全红、七条门禁全绿） |

## 1. 交付了什么

| 文件 | 字节 | 行 | `#[test]` | 内容 |
|---|---:|---:|---:|---|
| `crates/world-sim/src/retention.rs` | 9,788 | 224 | 4 | `Retention` 两档、`retention_of` 分类表、`derived_kind`、`Plan`、`plan`、`prune`、`DERIVED_KEEP` |
| `crates/world-sim/tests/retention.rs` | 17,777 | 454 | 9 | 九条集成测试（含真实 `WorldSession` 接线臂） |
| `crates/world-sim/src/session.rs` | — | +2 处 | — | `advance` 末尾与「部分成功」分支各一次 `prune` |

## 2. 政策

| 分级 | 判据 | kind | 处理 |
| --- | --- | --- | --- |
| `Derived` | 内核能从当前状态重算，或只对自己的 tick 有意义 | `being.contact`、`narrative.tick_digest` | 保留 newest 1,000 |
| `Durable` | 没有第二个家 | **其他一切，包括未分类的** | **永不丢弃** |

`retention_of` 的默认分支是 `Durable`。这是全模块最重要的一行。

## 3. 为什么安全：谁读 `being.contact`

`information_system` 用它建接触图（`information::contact_graph`），但喂进去的是
`cx.events`——也就是 [`crate::tick::advance_once`] 交给每个系统的**本 tick 后缀**
（`tick.rs:78-89` 用 `partition_point(|event| event.tick() < tick)` 算出来）。
没有任何内核读者需要昨天的接触。`narrative.tick_digest` 同理：它是对一个 tick 的总结。

这也是为什么裁剪必须放在 `session::advance` 而不是 `tick` 里——tick 内的读者看得见它这一 tick 的全部事件。

## 4. 实测收益

`_mutations/event-growth.txt`（200 being，默认 37 系统，10,000 tick）：

| tick | 事件数 | 事件约占用 | state postcard |
| --- | --- | --- | --- |
| 1,000 | 5,979 | 574 KB | 702 KB |
| 5,000 | 29,736 | 2.86 MB | 3.30 MB |
| 10,000 | 58,900 | 5.66 MB | 6.51 MB |

kind 直方图里 `being.contact` 40,000、`narrative.tick_digest` 10,000，合计 **71%**。
按本政策裁剪后，日志的事件数上界变成
`Durable 总量 + 2 × DERIVED_KEEP`，而 `Durable` 是稀疏的（10,000 tick 里王朝只有 1 条）。

## 5. 门禁（主理人亲手跑，全部 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **30 target / 917 passed / 0 failed**（基线 29 / 904；`retention` 4 单测 + 9 集成） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | **0** |
| `cargo fmt -p world-sim -- --check` | **0** |
| `kernel-vectors -- --check` | `(3418 bytes, 44 vectors)` 未重生成 |
| `world-golden -- --check` | 未重生成 |
| `just test-replay` | 4 passed |
| `just test-population` | **11 passed**，四臂数字**逐字节未变** |

人口基线未变是设计结果：census 走 `advance_once`（不经 session），而裁剪只在 session 里跑。

## 6. 行为证据

### 6.1 未分类的 kind 被保留

`an_unknown_kind_is_kept_rather_than_dropped`：`some.future.kind`、`being.contact_attempt`、
`politics.unknown` 三个都 `Durable`；`prune(keep = 0)` 之后事件数仍是 3，subject 与 tick 都不变。
**`being.contact_attempt` 这条是故意的近名**——用 `starts_with` 匹配就会把它吸进 `being.contact`
的政策里，本模块用精确字符串匹配。

### 6.2 `keep = 0` 也删不掉任何 durable 事实

`a_durable_fact_survives_any_budget`：50 轮接触 + 每 5 轮三种世界级事实；`prune(0)` 之后
durable 的 `(kind, sequence)` 列表与裁剪前**逐项相等**，而所有 derived 一条不剩。

### 6.3 过滤不是重编号

`pruning_filters_and_never_renumbers`：幸存序号是原序号的**子序列**（用游标逐项匹配），
`next_sequence` 不动，且幸存序号严格递增。

### 6.4 留下的是最新的，而且 `plan` 预测得准

`the_budget_keeps_the_newest_of_each_derived_kind` 比对尾部 10 条；
`the_plan_predicts_what_prune_does_not_just_how_much` 独立从后往前重算尾部序列，
再与 `prune` 之后的 derived 序列逐项比对。

### 6.5 真实 session 真的裁剪了

`the_session_prunes_and_a_driven_session_stays_bounded`：先 `session.start()`（`Ready` 状态的
session 拒绝 advance——这条是我第一版漏掉的，测试直接报「advanced no ticks」），再推进 2,000 tick。

判据不是日志总长（那证明不了什么：大部分是必须留下的 durable 历史），而是**身份**：
`narrative_system` 每 tick 恰好写一条 `narrative.tick_digest`，所以未裁剪的日志里 digest 数
**恰好等于** tick 数。断言 `digests < ticks` 且 `digests <= DERIVED_KEEP`。

> 第一版我写的判据是 `log.len() < ticks`，实测 2,000 tick 后日志 3,073 条——因为 durable 事件
> 加 derived 剩余的合法组合可以超过 tick 数。这条断言**看似覆盖、实际无能**，换成 digest 计数后
> 立刻有判别力（变异 M7 也随之从存活变成被杀）。

### 6.6 幂等

`a_second_prune_is_a_noop`：第一次丢 60+，第二次 `Plan::is_noop()`，日志逐项不变。

## 7. 变异

驱动器 `_mutations/driver.py`，pristine `retention=5903a618d754bf7f`、`session=ecc02d204141f679`。

| # | 变异 | 类型 | 结果 | 抓捕者 |
|---:|---|---|---|---|
| M1 | 默认分类变成可丢弃 | relaxation | **KILLED** | `retention::tests::an_unknown_kind_is_kept_rather_than_dropped` |
| M2 | `being.contact` 变成 durable | 语义 | **KILLED** | `retention::tests::the_table_classifies_exactly_the_two_kinds_it_names` |
| M3 | 所有 kind 都当 derived | relaxation | **KILLED** | 五条同时红（含 `a_durable_fact_survives_any_budget`） |
| M4 | 保留最旧而不是最新 | 语义 | **KILLED** | `the_budget_keeps_the_newest_of_each_derived_kind` + `the_plan_predicts_…` |
| M5 | 裁剪后把 `next_sequence` 归零 | 语义 | **KILLED** | `pruning_filters_and_never_renumbers` |
| M6 | 不幂等 | 语义 | **KILLED** | `a_second_prune_is_a_noop` 等三条 |
| M7 | session 从不裁剪 | relaxation | **KILLED**（第二轮） | `the_session_prunes_and_a_driven_session_stays_bounded` |
| M8 | `keep = 0` 仍保留一条 | 语义 | **KILLED** | `a_durable_fact_survives_any_budget` |

**8/8 KILLED、0 SURVIVED、0 BUILD ERROR、0 MISS**，两文件 `byte-identical: True`，`post-restore exit 0`。

### 7.1 两条存活的处理方式不同

- **M7（session 从不裁剪）**：第一轮存活，因为接线臂的判据是 `log.len() < ticks`，而 durable
  事件让这条恰好成立。修法是换成 digest 计数（每 tick 恰好一条），这是**判据本身不会区分**的问题。
- **M3 第一版（`plan` 正向计数）**：存活，因为**正向和反向数出来的总数一样**——`plan` 只报
  「丢多少」，不报「丢哪些」。这类变异等价于「换一种写法算同一个数」，正确的响应是换成有行为的变异
  （把所有 kind 都当 derived），而不是硬造一条测试去测一个不可观测的差别。

### 7.2 三条教训

1. **「总量没变」不等于「行为没变」**。`plan` 的方向性只在 `prune` 的**选择**里可见，
   所以要测选择（逐项比对尾部序列），不能只测计数。
2. **接线臂的判据必须是身份，不是量级**。`log.len() < ticks` 看起来合理，实际是可满足的巧合；
   `digest 数 < tick 数` 才是「每 tick 一条」这个身份的直接否证。
3. **保留策略的安全性靠默认值，不靠枚举**。所有测试里最有价值的一条是「未分类的 kind 会怎样」，
   因为它测的是**未来的代码**。

## 8. 与前序 job 的关系

- **JOB-0044**（舞台层）在 verification §8 第 6 条记下「`Narrative::events` 仍无裁剪机制，
  本批又加了 4 种 kind，且 `FateSystem` 每 tick 可写过期事实」。本批兑现。
- **JOB-0045**（工业层）同样记了这条，并指出每年至多 4 条。本批兑现。
- **JOB-0046**（agent 场）不写事件，未加剧。
- **JOB-0014**（贸易）原本就为「每 tick 一条汇总事件而不是每条路线一条」做了设计，本批与之一致。

## 9. 未验证 / 仍未做

1. **裁剪不进 tick**。如果将来有系统需要读很久之前的 `being.contact`，这条政策就要重审。
   目前没有这样的读者（§3 有取证）。
2. **没有自动触发阈值之外的策略**。`DERIVED_KEEP` 是常量 1,000，没有按世界规模自适应。
3. **没有做「裁剪前后 state_hash 应相同」的证明**。事实上它会不同——日志是状态的一部分——
   所以 census 通路（`advance_once`）刻意不裁剪；这条**分歧**是有意的，但没有写成文档约束。
4. **没有 UI / 投影**展示「被裁掉了多少」。
5. **单 seed、Windows only**。

## 10. 结论

JOB-0048 的施工已完成：政策落地、9 条集成测试、8/8 变异全红、七条门禁全绿
（含人口基线逐字节未变）。日志不再是线性无界增长，而世界级历史一条不丢。
