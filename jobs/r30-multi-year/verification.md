# R30 多年回放、档案上限与性能 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（R30 范围；十年回放与档案护栏 D2，不是 D3） |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-29
- 对应 contract：`jobs/r30-multi-year/contract.md`
- 结论：28 人 seed 1 世界第一次跑到 **87,600 tick（十年）**。10 段 × 8,760 tick 的跨进程分块（每段新进程、从磁盘重开、重建归档镜像、校验链、跑一年、保存）得到 `state_hash=05cc9d7a…`；结束时 27 alive / 30 being（2 出生、3 死亡）、7 城 / 14 地点、`narrative-archive.bin` **100,835 条 / 9,131,407 字节**（约 90.6 字节/条），`history_records` 与 `archive_records` 一致。归档读取新增 `MAX_ARCHIVE_RECORDS=1_000_000` 护栏：`read_all_limited` 先看头部计数再决定是否读文件，超限返回 `ArchiveError::TooManyRecords { found, limit }`，不分配、不截断。`worldctl info` 追加 `archive_records`/`archive_bytes`/`history_records`。十年分块总墙钟 **1,175.3 秒**，单段 29.4–177.3 秒（含每段重新加载与重建），没有平方爆炸；一次进程内跑满十年的对照见 §3.2，它比同进程分批保存更慢、内存更高，原因是整段十年的事件都留在活日志里，没有被归档压紧。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-store/src/archive.rs` | 新增 `MAX_ARCHIVE_RECORDS=1_000_000`、`ArchiveError::TooManyRecords { found, limit }`、`ArchiveFile::read_all_limited(limit)`；`read_all()` 改用默认上限；新增测试 `a_reader_limit_refuses_an_oversized_archive_before_allocating_it` | 一份被放大的头部（`records` 是 u64）原来会在 `read_all` 末尾才比对，等于没有防护；上限必须发生在分配之前 |
| `tools/dev/worldctl/src/commands.rs` | `info` 追加 `archive_records`、`archive_bytes`、`history_records` | 让容量在真实命令行入口可观测；文件不存在时报 0 而不是报错 |
| `docs/05-domain-runtime-contracts.md` | §7 归档段追加“归档镜像的读取上限（R30）”，写明 `1_000_000`、实测 90 字节/条与“不截断历史”的理由 | 契约必须写清上界与不做的事 |
| `docs/09-open-decisions.md` | 新增 `OPEN-47`：分层归档与折叠账本物化未决 | 有界内存的前提是账本物化，不是截断 |
| `jobs/r30-multi-year/**` | 契约、设计、十年世界、分段记录、性能数据、replay 输出 | 证据包 |

`Narrative.history` 本身没有改：它仍是 `#[serde(skip)]`、不进快照、不进哈希、不设截断。理由写在 `design.md` §1——30 多个折叠读取者（`culture`/`law`/`life`/`underworld`/`exploration`/`industry`/`military`/`politics`/`stage`/`seir`/`aging` 等）都依赖 `folded_events()` 的全历史，截断会让 one-shot 与分块得到不同人口，正是 R14 关闭 OPEN-43 时修掉的缺陷。

## 3. 实测证据

### 3.1 十年分块（10 个独立进程）

| 段 | 墙钟（秒） | ticks | events | mutations | state_hash |
|---:|---:|---:|---:|---:|---|
| 1 | 29.39 | 8,760 | 54,839 | 1,856,564 | `e15625d4…` |
| 2 | 70.18 | 8,760 | 54,455 | 1,825,713 | `3aec76d4…` |
| 3 | 83.53 | 8,760 | 54,325 | 1,787,515 | `a5660d16…` |
| 4 | 87.01 | 8,760 | 54,372 | 1,744,788 | `c261d8ee…` |
| 5 | 136.01 | 8,760 | 54,490 | 1,733,466 | `71a020c8…` |
| 6 | 127.41 | 8,760 | 54,356 | 1,754,280 | `9725d8c9…` |
| 7 | 126.42 | 8,760 | 54,477 | 1,704,855 | `4e16b18e…` |
| 8 | 177.26 | 8,760 | 54,345 | 1,726,636 | `f1acae6f…` |
| 9 | 161.46 | 8,760 | 54,425 | 1,718,619 | `b15adda1…` |
| 10 | 176.63 | 8,760 | 54,401 | 1,676,920 | `05cc9d7a…` |
| 合计 | **1,175.30** | 87,600 | 544,485 | 17,529,356 | — |

- 每段都是新进程：`worldctl tick --world-dir jobs/r30-multi-year/world-28 --ticks 8760`，退出码全 0。原始数据 `segments.csv`，逐段输出 `tick-year1.txt` … `tick-year10.txt`。
- 第 1 年 `e15625d4…` 与 R29 的一年基线逐位相同（同一初始 `e94e0d14…`），说明 R30 没有改任何 tick 语义。
- 墙钟不是严格单调：第 5 年 136 秒、第 8 年 177 秒，受磁盘与系统负载影响；但十年没有出现平方级爆炸，最慢单段 177 秒。

### 3.2 一次进程内跑满十年（对照）

`worldctl tick --dir world-28-oneshot --ticks 87600` 在**同一会话**里分 9 次 `advance`（内核每次最多 10,000 tick，`backpressure` 提示 deferred），只在最后 `save()` 一次。

- 墙钟 **2,567.62 秒**（42 分 48 秒），是十年分块 1,175.30 秒的 **2.18 倍**。
- 峰值工作集 **146,710,528 字节**（约 140 MiB），是分块峰值（第 7 年 48,521,216 字节，约 46 MiB）的 **3.02 倍**。
- 结果：`state_hash=05cc9d7adde344b9cf2ba36b2a3ba827c749bfd4d6b16ab5422e6144a97f5b9c`，与十年分块**逐位相同**；`events=544,485`、`mutations=17,529,356` 与分块十段合计也**完全相同**。
- 归档：`archive_records=100835`、`archive_bytes=9131407`、`history_records=100835`、`event_count=4069`、`payload_len=487,913`、`alive=27`、`being=30`、`immune=4`，与分块世界逐字段相同；只有 `generation` 不同（2 vs 11），因为一次进程只保存了一次，`generation` 不进状态哈希。
- 逐批变慢：CPU 时间从第 1 个 10,000 tick 的约 100 秒涨到第 8 个的约 290 秒，说明活日志不归档时折叠读取者的成本随事件数上升；分块每年保存一次，把这段成本压在每年 29–177 秒内。

**结论**：`Narrative.history` 的“全历史折叠”在十年尺度上仍给出与一次进程完全相同的结果；而“每年保存”不仅把端到端时间减半，也把峰值内存压到三分之一。这不是把 `history` 截断的理由（截断会改变结果），而是 OPEN-47 里“账本物化/分层归档”值得做的实测依据。

### 3.3 十年世界的最终读数

`worldctl info --world-dir jobs/r30-multi-year/world-28`（`info-10y.txt`）：

- `tick=87600`、`revision=87600`、`state_hash=05cc9d7adde344b9cf2ba36b2a3ba827c749bfd4d6b16ab5422e6144a97f5b9c`、`payload_len=487,913`、`schema_version=31`、`generation=11`
- `alive_count=27`、`being_count=30`、`region_count=7`、`city_count=7`、`location_count=14`、`species_count=128`
- `archive_records=100835`、`archive_bytes=9131407`、`history_records=100835`
- `health`: `immune_count=4`、`active_cases=0`、`exposed=0`、`infectious=0`、`disease_deaths=0`、`maternal_deaths=0`、`infant_deaths=0`；14 个 clinic 全 `capacity=1`、`active=0`
- 30 行 `being_list`（`being-list-10y.txt`）：3 位死者年龄 92 / 94 / 93 岁；2 位有 `mother_id` 的新生儿（即 2 出生）

### 3.4 十年分块世界的 replay

`worldctl replay --world-dir jobs/r30-multi-year/world-28 --to 87600`（`replay-10y-chunked.txt`）：

- `exit=0`、墙钟 **737 秒**
- `first_divergence=null`、`ticks_compared=8760`、`state_hash=05cc9d7a…`、`final_hash=89ee822a…`
- `baseline_generation=10`、`baseline_tick=78840`、`oldest_baseline_tick=70080`
- 只重放最后一年是快照保留策略（`MINIMUM_RETAINED_GENERATIONS=2`）的结果：十年里只有最后两代快照还在，之前的段只能靠“每次加载都校验归档链 + 快照哈希”来证明。十段都通过，等于十次独立加载校验；`ticks_compared=8760` 是逐 tick 比较，不是抽样。

### 3.5 档案读取护栏

`cargo test -p world-store a_reader_limit`：

- `archive::tests::a_reader_limit_refuses_an_oversized_archive_before_allocating_it ... ok`
- 3 条记录 + `read_all_limited(2)` → `TooManyRecords { found: 3, limit: 2 }`；`read_all_limited(3)` 通过；`read_all_limited(MAX_ARCHIVE_RECORDS + 10)` 仍按默认上限执行并通过

## 4. 性能口径

- 机器：本机 `PC-20261125ICGY`（Windows，PowerShell 7.6.4），release 构建（`cargo build --release -p worldctl --bin worldctl`）。
- 输入：`--seed 1 --archetype realistic_earth --beings 28`；初始世界 `e94e0d14…` 与 R29 相同。
- 计时：`[Diagnostics.Stopwatch]` 包住整个 `worldctl` 进程（含启动、加载、保存），不是进程内每 tick 探针；所以这些数字是**端到端**，不能与 `docs/10` §4.1 的进程内每 tick 数字直接比较。
- 内存：`Get-Process worldctl | PeakWorkingSet64`，采样自进程退出前的最后一次读取；不是精确分配器统计。
- 重复次数：分块每段 1 次（10 段）；十年一次进程 1 次。单次测量，没有做多次取中位数，所以墙钟只能看数量级与趋势，不能当 benchmark。

## 5. 已实测 / 推断 / 未验证

**已实测**

- 十年分块 10 段全部 exit 0，最终 `05cc9d7a…`；第 1 年与 R29 基线逐位相同。
- 十年归档 100,835 条 / 9,131,407 字节；`history_records` 与 `archive_records` 相等。
- 十年世界 27 alive / 30 being / 2 出生 / 3 死亡（92、94、93 岁）、`health` 4 免疫 / 0 活跃。
- 分块世界 `replay --to 87600`：`first_divergence=null`、`ticks_compared=8760`。
- `read_all_limited` 的超限、恰好等于、放大上限三种情况都有断言。

**推断**

- 单段墙钟随年份上升的主因是每段都要重新读归档、重建 `history`、逐条校验链；没有做 profile，不能把 136–177 秒拆成“读文件 / 解码 / 校验 / 保存”的占比。
- 十年一次进程的墙钟与内存（§3.2）说明“不保存的长跑”比“每年保存”更贵；原因推断为活日志里保留了全部十年事件，未被归档压紧。

**未验证**

- 1000 人 × 十年没跑；只有 R29 的 1,000 tick 与 R30 的 28 人十年。
- 没有做多次重复与中位数；没有在另一台机器上复测。
- 没有验证 `MAX_ARCHIVE_RECORDS` 在真实超限世界上的行为（只由 3 条记录的夹具证明；构造 100 万条真实世界不现实）。
- 没有改 `Narrative.history` 的容量，也没有做分层归档；这两项在 OPEN-47。

## 6. 偏差与剩余风险

- **十年 replay 只覆盖最后一年**：快照只保留最近两代，`replay` 从 tick 78,840 起算，`ticks_compared=8760`。这不是 R30 引入的限制，是既有保留策略；R30 的证据是“十段各自加载都通过归档链校验”加上“最后一年逐 tick 无分叉”。如果以后要全程 replay，需要保留更多代或做归档级重放。
- **单次测量**：墙钟受系统负载影响明显（第 5 年 136 秒 vs 第 6 年 127 秒），不能当稳定基准。
- **上限是读取护栏，不是内存上限**：`history` 仍随世界年龄线性增长；100 万条约 90 MB 只是拒绝阈值，不是“超过就自动降级”。真正的有界内存要等 OPEN-47 的账本物化。
- **十年世界的 3 位死者死因未逐条取证**：`being_list` 不暴露 `death_cause`，`health` 只覆盖疾病/孕产妇/婴儿三类（均为 0）。92/94/93 岁与命理寿元的量级一致，但没有逐条读 `being.died` 事件，所以本文件不写“3 条都是 Fate”。

## 7. 未运行的门禁

- Studio `tsc --noEmit` / `vitest run`：本批没有改 `apps/studio/**`，按契约不跑。
- `just verify`：本机仍卡在 ruff 缓存与 `pnpm` 缺失（见 `AGENTS.md` §4.1），不用它冒充绿；替代证据是下面的 Rust 全量 + 单 crate 测试。
- 1000 人 × 十年、`tests/performance` 的逐系统 profile：不在本批范围。

## 8. 门禁

见 `gates.txt`。

## 9. 提交

- R30 代码/证据/文档：`479d824 feat(r30): 十年回放、档案读取上限与 worldctl info 三字段`（59 个文件；`world-28-oneshot/` 因与 `world-28/` 归档/快照逐字节相同，按 `.gitignore` 不入库）
