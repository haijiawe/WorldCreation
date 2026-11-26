# JOB-0048 — 事件日志裁剪（`Narrative::events` 保留策略）

> 状态：`completed`（**本批施工已完成**）。这是一条**技术债 job**，不挂在任何 CAP 名下——
> 它修的是「`Narrative::events` 无裁剪机制」这条在 JOB-0044/0045/0046 里被反复记录的风险。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0048 |
| 能力 | 无（基础设施）；服务对象是所有写 `Narrative` 的系统 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `2cfb2d0` |
| schema 影响 | **无**。`SchemaVersion` 仍 5；没有加字段 |
| 注册表影响 | **无**。系统 37、冲突集 523 不变（保留策略不是系统） |

## Owned paths（本次只动这些）

- `crates/world-sim/src/retention.rs`（新建）
- `crates/world-sim/src/lib.rs`（加一行 `pub mod retention;`）
- `crates/world-sim/src/session.rs`（`advance` 末尾 + 失败分支各一次 `prune` 调用）
- `crates/world-sim/tests/retention.rs`（新建，9 条集成测试）
- `jobs/JOB-0048-event-retention/**`

## Forbidden paths（本次没有写）

- `crates/world-sim/src/tick.rs`：**裁剪不在 tick 里**。tick 内的读者必须看得见它这一 tick
  提交的全部事件，否则「丢掉昨天的 `being.contact` 是安全的」就不成立了。
- `crates/world-sim/src/state.rs`、`change.rs`：没有新字段、没有新 mutation。
- `crates/world-sim/src/systems/**`：没有系统知道裁剪存在。
- `tools/dev/worldctl/**`：census 走 `advance_once`（不经 session），所以人口基线**逐字节未变**。

## 六条不可违反的不变量

1. **未分类的 kind 必须保留**。`retention_of` 的默认分支是 `Retention::Durable`。这条默认值是
   「保留策略」与「数据丢失 bug」的分界线，`an_unknown_kind_is_kept_rather_than_dropped`
   用三个真实未分类名与一个近名（`being.contact_attempt`）钉住它。
2. **`Durable` 永不丢弃**，`keep` 参数只约束 `Derived`。`a_durable_fact_survives_any_budget`
   用 `keep = 0` 这个对抗输入验证：王朝、战争、锚点一条不少、序号一条不变。
3. **裁剪是过滤，不是重编号**。幸存事件的 `EventSequence` 原样保留，`next_sequence` 不动。
   `pruning_filters_and_never_renumbers` 逐条比对。
4. **留下的是最新的**。每种 `Derived` kind 保留 newest `keep` 条，
   `the_budget_keeps_the_newest_of_each_derived_kind` 与 `the_plan_predicts_what_prune_does_not_just_how_much`
   双重钉住（后者用独立重算的尾部序列比对）。
5. **幂等**。`prune` 第二次必须是 no-op（`Plan::is_noop`），否则每 tick 调用一次就会付出代价。
6. **必须在真实入口上接线**。`the_session_prunes_and_a_driven_session_stays_bounded` 驱动真实
   `WorldSession`，用「每 tick 恰好一条 `narrative.tick_digest`」这个**身份**判断裁剪是否发生：
   推进 N tick 后 digest 数必须**严格小于** N。

## 为什么按 kind 分级而不是「砍最旧的 N 条」

实测（`_mutations/event-growth.txt`，200 being，默认 37 系统）：

| tick | 事件数 | 事件约占用 | 整个 state 的 postcard |
| --- | --- | --- | --- |
| 1,000 | 5,979 | 574 KB | 702 KB |
| 5,000 | 29,736 | 2.86 MB | 3.30 MB |
| 10,000 | 58,900 | 5.66 MB | 6.51 MB |

**两条 kind 占 71%**：`being.contact` 40,000 条、`narrative.tick_digest` 10,000 条；
其余 46 种 kind 合计 8,900 条。统一上限会把 `politics.dynasty_ascended`（10,000 tick 里只有 1 条）
和一对陌生人的接触一起删掉，而前者恰恰是「世界史」的全部。

## 冻结项

- `DERIVED_KEEP = 1_000`（每种 `Derived` kind 保留的条数）；`Derived` 只有两种：`being.contact`
  与 `narrative.tick_digest`。
- `calendar.day_boundary` **刻意不是** `Derived`：日历是读者给一切事情定日期的依据，
  而且它一天只有一条。
- `SchemaVersion` 5；系统 37；冲突集 523；两条金样未重生成；人口基线未变。

## 验收命令（全部必须 exit 0）

```
cargo test -p world-sim --all-targets --no-fail-fast
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test -p worldctl --test golden
just test-replay
just test-population
```

## 变异要求

≥6 条真红，证据放 `_mutations/`，驱动脚本 `finally` 无条件还原 + 逐文件 SHA-256 核对。

## 回滚点

`2cfb2d0`（JOB-0047 收口）。
