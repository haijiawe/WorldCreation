# R30 设计：十年回放、档案读取上限与性能证据

## 1. 问题

R29 结束时，仓库能证明的只有「28 人一年 one-shot」与「1000 人 1,000 tick」。`Narrative` 有两个内存结构会随世界年龄线性增长：

- `events`（活日志）：由 `retention::plan_archive` 在每次保存时按 `DURABLE_KEEP` / `DERIVED_KEEP` 移入归档，本身有界。
- `history`（归档镜像）：`#[serde(skip)]`，不进快照、不进状态哈希，加载时从 `narrative-archive.bin` 全量重建，之后每次 `commit_archive` 追加。

`history` 是 30 多个折叠读取者的数据源（`culture`、`customs`、`law`、`life`、`religion`、`sports`、`underworld`、`exploration/*`、`industry/*`、`military/*`、`politics/*`、`stage/*`、`seir_system`、`aging_system`、`information`）。它们用 `folded_events()` 从头扫到当前 tick，折叠出「当前还有效的事实」——已发生的死亡、已建立的制度、仍在传播的病例。

因此 R30 的第一个结论是**否证式的**：不能给 `history` 设截断上限。截断会让同一个种子在不同跑法（one-shot 与分块）下得到不同的折叠结果，而这正是 R14 关闭 OPEN-43 时修掉的缺陷。要做有界内存，前提是把这些折叠结果物化成状态字段（每加一个都要过 schema、快照、回放），那是 R30 之后的一批。

R30 能且应该做的是：

1. 把「十年」变成可复验的事实：one-shot 与跨进程分块同哈希、两档 replay 无分叉。
2. 给档案读取一条**显式护栏**：记录数超过 `MAX_ARCHIVE_RECORDS` 时在分配之前拒绝，而不是让一份被放大的头部把机器拖进 OOM。
3. 给出增长曲线：每一年分段的墙钟、活日志事件数、归档字节、峰值工作集，让「多少年需要分层」有数字依据。

## 2. 为什么上限放在读取侧

`ArchiveHeader.records` 是 `u64`，由文件头声明。`read_all` 原来的顺序是：

```text
std::fs::read(整个文件) → decode 每条记录 → 比对 header.records
```

一份损坏或人为构造的头部可以先声明 10^12 条记录，然后让 `std::fs::read` 把文件读进来——实际分配由文件大小决定，但 `records` 校验发生在最后，等于没有任何防护。

`read_all_limited(limit)` 把检查提前到头部的 `records` 字段（`ArchiveFile::open` 已经读过头部，不需要额外 IO），超限直接返回 `ArchiveError::TooManyRecords { found, limit }`。上限只收紧不放大：传入大于 `MAX_ARCHIVE_RECORDS` 的值仍按默认上限执行，避免调用方绕过。

选 `4_000_000` 的理由是实测：当前每条归档记录平均约 26 字节（5 年 4.50 MB / 约 173k 条），4M 条约 104 MB，是 28 人世界约 44 年的量。这不是格式常量，改它不需要升 schema 或 `FORMAT_VERSION`。

## 3. 为什么不做分层归档

分层（热/温/冷）需要：按 tick 范围切文件、跨文件链式摘要、加载时按需取段、`page_before` 跨段合并、归档水位从单值变成区间。这会动 `FORMAT_VERSION` 与 `narrative-archive.idx` 的布局，是不可逆边界，必须先有 ADR。R30 只记录需求与实测阈值，登记 `OPEN-47`。

## 4. 测量方法

- 机器：本机 Windows（`PC-20261125ICGY`），release 构建，`--jobs 2` 不适用（单进程）。
- 世界：`--seed 1 --archetype realistic_earth --beings 28`，与 R29 基线同一初始世界（`e94e0d14…`）。
- 分块：每年一个**独立进程** `worldctl tick --ticks 8760`，共 10 段；每段都要重新打开世界、重建归档镜像、校验链、跑一年、保存。
- one-shot：同一初始世界，一次 `worldctl tick --ticks 87600`。
- 记录：每段墙钟（`Stopwatch`）、`tick_summary` 的 events/mutations/state_hash、`narrative-archive.bin` 字节、进程峰值工作集（跑完后取 `PeakWorkingSet64`）。
- 回放：`worldctl replay --to 87600` 两档，比较 `first_divergence` 与 `final_hash`。

## 5. 预期与判据

- 两档 `state_hash` 必须逐位相同；不同则说明归档重建或 `history` 折叠在跨进程时丢了事实，属于阻塞缺陷。
- 墙钟应随年份单调上升（每段都要重读更长的归档），但不应出现平方级爆炸；若出现，记录到 `OPEN-47` 作为分层归档的触发条件。
- `archive_records` 与归档文件实读条数一致；`history_records` 在加载后应等于 `archive_records`。
