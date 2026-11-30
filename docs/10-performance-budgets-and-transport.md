# 性能预算、编码与传输契约

> 本文件补充 `01-architecture.md` §9 的数值门禁、`04-contracts-and-verification.md` §7 的测量协议、`05-domain-runtime-contracts.md` §9 的存储契约和 `07-studio-ui-and-projection.md` §4 的投影协议。它只把原先留白的三个高频返工点定死：**世界状态快照编码**、**UI 投影传输编码**、**每游戏小时算力预算**，并补上数值确定性、Windows I/O 和运行时参数。
>
> 状态：**蓝图决定，不是实测结果**。文中数字是待 JOB-0002 / JOB-0004 校准的验收目标；校准结果写入对应 `verification.md`，不回写本文，也不得把目标写成“已达到”。

## 1. 为什么需要单独一份

`01` 给出了质量属性目标，`04` 给出了如何测量，但三件事没有归属：

1. 1 GB 级世界状态用什么编码落盘、hash 到底算什么字节；
2. 10 万行级的星图和列表用什么编码过 IPC；
3. 一个游戏小时（= 一个 tick）里各阶段允许花多少时间。

这三件事都属于 `AGENTS.md` §2 定义的**不可逆边界**：定错的代价是重写存储格式或重做 UI 数据层，而不是改一个常量。因此单独立契约，而不是留给各 job 临时决定。

## 2. 快照编码（D-SNAP-1）

**决定：权威状态快照使用确定性二进制编码，v1 的 codec 冻结为 `postcard`；canonical JSON 只用于 debug、导出和人工 diff。**

估算依据（非实测，量级估算，JOB-0002 校准）：

| 步骤 | 1 GB 状态 + canonical JSON | 确定性二进制（v1） |
|---|---|---|
| 序列化 | 3–8 s | 0.3–0.8 s |
| 压缩 | 0.7–1.5 s | **v1 不压缩：0** |
| blake3 | 0.2–1 s | 0.2–1 s |

合计 4–10 s 的保存窗口与 C1（10 tick/s）直接冲突；而 JSON 的可读性对 GB 级状态没有实际价值——真正需要人读的是导出摘要和小世界。二进制路径省掉的正是最大的一项（序列化），v1 再省掉压缩，剩下的 blake3 与 fsync 是必须付的。

### 2.1 编码器选择

- **已冻结（JOB-0002）：`postcard`**，`schema_version` 当前为 `31`（R29 在 `WorldState` 末尾追加 `health`；完整升级链见 `crates/world-domain/src/version.rs`；§2.4 只记录到第 5 档，是历史片段）。这是决定，不再是“待定”。
- 体积实测（三次运行，每次字节完全相同）：bincode/postcard 比值为 **1.057x**（1 KiB 对象，1176 个）、**1.117x**（单个 1 MiB 对象）、**1.129x**（84 个 1 MiB 对象：66.59 MiB 对 75.20 MiB payload）。postcard 更小是确定性事实。
- 计时**不能**作为证据：区间互相重叠且赢家在不同轮次之间翻转（机器同时在编译），此前宣称的 **27% / 74%** 速度优势已撤回；计时结论按“中性”处理。
- 选择理由：payload 更小、计时中性、配置面更小；`bincode 3.0.0` 上游是 tombstone 发布，只剩 `compile_error!` 且没有 serde feature，因此只有 **2.0.1** 可用且必须精确 pin。未选中的 `bincode` 只保留 debug/测量路径。
- 禁止 `serde_json` 进入提交路径；不采用自描述格式（MessagePack/CBOR）作为快照格式，因为它缺少 schema 演化纪律。

### 2.2 字节级确定性要求

1. 结构体按声明顺序编码；禁止直接序列化 `HashMap`/`HashSet`，先转 `BTreeMap` 或排序后的 `Vec`。
2. 枚举 tag 宽度、整数 varint 规则显式声明，不依赖实现默认值。
3. `f32`/`f64` 只用 `to_bits()` 编码，禁止十进制文本往返。
4. `Option` 用显式 tag，不用“缺省即默认”的隐式约定。
5. 文件头版本与 payload 内 `schema_version` 分开，两者都要校验。

### 2.3 hash 与文件头

```text
magic("WCSNAP\0\0") | format_version(u16) | codec(u8) | schema_version(u32)
| payload_hash(32) | payload_len(u64) | payload
```

- 文件头恰好 **55 字节**（8 + 2 + 1 + 4 + 32 + 8）；`payload_hash = blake3(未压缩 payload 字节)`。
- **v1 不压缩**：文件 = 55 字节头 + 未压缩 payload。以后增加压缩必须使用新的 codec/tag，且不改变 payload 身份（hash 仍算未压缩字节）。
- codec 字节值：`1 = postcard`（v1 冻结默认）、`2 = bincode`（仅 debug/测量基线，永不进入提交路径）。
- 写入流程：写临时文件 → fsync → 重新读取并校验 hash → 原子替换 → 事务提交 SQLite 指针 → 发出 `SaveCommitted`。原子替换的实现走 §7 的 `std::fs::rename` fallback（`ReplaceFileW` 需要 `unsafe`，本 crate 禁止），见 `05` §9.2。
- 读入时 hash 或 `payload_len` 不符 → `SNAPSHOT_CORRUPT`，回到上一代已验证提交，不“尽力修复”。

### 2.4 版本与迁移

- `schema_version` 单调递增；未知版本返回 `SNAPSHOT_VERSION_UNSUPPORTED`，不猜测字段。
- **早期四条升级记录（不是全部：当前已到 `31`，见 `crates/world-domain/src/version.rs`）**：JOB-0005 给 `world-sim` 的 `Society` 加了 `intents` 映射（`1 → 2`）；JOB-0007 给 `Economy` 加了 `markets`/`recipes`、给 `Polity` 加了 `treasury`（`2 → 3`）；JOB-0008 给 `Society` 加了 `factions`、给 `Civilization` 加了 `stage`/`stage_since`/`discovered`（`3 → 4`）；JOB-0009 给 `Society` 加了 `intents_decided_at`、给 `Narrative` 加了 `minds`/`anchors`（`4 → 5`）。四次都是 postcard 布局变化，故 `schema_version` 必须升。**R28 第 30 档**：`Physical` 末尾追加 `cities`（城市实体），29 及更旧被拒绝；**R29 第 31 档**：`WorldState` 末尾追加 `health`（空的免疫到期表），30 及更旧被拒绝。**旧版本被拒绝而不是尝试读**——新读者会把旧字节解成貌似合法但错位的数据，那是静默错误，比拒绝更糟。没有 migrator；这些存档在本仓从未发布过，不需要迁移。表结构版本（SQLite `schema_migrations`）是另一个数字，仍是 `1`，两者不可混用。
- **写测试时不要钉死版本字面量**：`crates/world-store/src/snapshot.rs` 的测试用 `fn schema() -> u32 { SUPPORTED_SCHEMA_VERSIONS[0] }`，"拒绝不认识的版本"的用例用 `schema() + 1`。只有**故意冻结 wire 字节**的测试（`crates/world-domain` 的信封 JSON、`tests/kernel-vectors`）才允许写数字，而且它们红了必须当决策看，不能当噪声改。
- 迁移器 `N → N+1` 必须有往返测试：旧快照 → 新格式 → 关键字段等价，且迁移后 hash 稳定。
- canonical JSON 导出由 `worldctl dump --format json` 提供，永不作为输入路径。

## 3. 投影与 IPC 传输（D-IPC-1）

**决定：按载荷规模分三档编码，不搞“统一 JSON”。**

| 档 | 典型 view | 编码 | 单次上限 |
|---|---|---|---|
| 小 DTO | `being_detail`、`world_summary`、`agent_run` | JSON | 256 KB |
| 批量表格 | `being_list` 分页、`market_board`、`timeline_page` | 列式二进制（postcard/MessagePack + 定长数组） | 8 MB，单页 ≤2,000 行 |
| 几何 / LOD | `planet_lod`、银河视图、地图 | 结构化二进制 + `Float32Array`/`Uint32Array` 直传 | 32 MB |

- 依据：10 万星球按 JSON 估算 15–25 MB，`JSON.parse` 加对象分配约 200–400 ms，直接击穿 U1（P95 <100 ms）。
- Tauri 侧用 `tauri::ipc::Response` 发送 `Vec<u8>`，避免二次 JSON 包装；TS 侧使用生成的分片解码器建 typed array 视图，不手写字节偏移。
- `ProjectionEvent` 保持 JSON（小、低频、可读）；大数组只发 `invalidate`，由 `query` 按需拉取。
- 载荷字节按 view 分桶计入 `metrics.ipc_payload_bytes`；超限记 `PROJECTION_PAYLOAD_TOO_LARGE` 并降级为分页请求。
- 禁止：每 tick 推送全量、把 `WorldState` 序列化给 UI、UI 侧反序列化后再做深拷贝。

## 4. 每游戏小时算力预算（D-BUDGET-1）

前提：tick quantum = 1 游戏小时，目标 10 tick/s ⇒ **每 tick 墙钟预算 100 ms**，但门禁是 P99 ≤40 ms，余量留给调度抖动、GC 与投影突发。

| 阶段 | 预算 | 说明 |
|---|---|---|
| `ValidateInputs` | ≤2 ms | command/proposal 校验、`context_hash` |
| `DerivePhysical` | ≤5 ms | 天气、光照、季节派生量，按区域聚合 |
| `Sense` | ≤10 ms | 局部感知，按 LOD 稀释 |
| `DecideLocal` | ≤20 ms | 简单 being ≤20 µs/个；高细节 ≤500 µs/个 |
| `ApplyAcceptedProposals` | ≤5 ms | 只应用已接受事实 |
| `ResolveDomains` | ≤30 ms | 经济/关系/生态聚合，按系统切分预算 |
| `CommitFacts` | ≤5 ms | change buffer 提交与事件生成 |
| `BuildProjections` | ≤15 ms | 只计算脏页 |
| **P99 合计** | **≤40 ms** | 剩余 60 ms 为余量 |

超预算时的降级顺序（固定，不得跳过规则）：

1. 降低非焦点区域 cadence（1/2、1/4）；
2. 提高 LOD 阈值，减少高细节个体数量；
3. 稀释 AI/叙事细节；
4. 发 `BACKPRESSURE` 并降低推进速度。

**不允许**为追赶 tick 跳过规则、跳过校验或丢弃已接受 proposal（`AGENTS.md` §3.1）。降级必须有状态与统计，不能只写一条 debug 日志。

每个系统在 `SystemMetaDescriptor` 上必须有 `cadence`；**实测耗时不得出现在 tick 路径上**（确定性红线禁读时钟）：分阶段耗时由 profiler 在 `benches/` 或诊断构建里采集，经 `diagnostics.*` capability 暴露给 debug 面板，而 `TickOutcome.stage_timings` 只携带操作计数。

### 4.1 已实测的每 tick 成本（JOB-0019，2026-11-17）

> **本小节是 2026-11-17 的历史测量，不是 47 个系统的现状，也不是 C1。** 当时出货系统 19 个、census 入口注册 17 个；今天出货 48 个，`tests/performance` 的逐系统覆盖也已从 6/47 补齐到 47/47（perf-baseline 批次，见 `tests/performance/README.md` 与报告的 `coverage` 行）。**但下表仍是那天的 17/19 测量，不要拿它当今天 47 系统的数字**；下面所有数字只在下述条件下成立。

上面的表是**预算**，不是结果。已实测到的只有「当时全部 19 个出货系统里 census 入口注册的那 17 个」这一段，
而且**不是** C1 的场景（C1 要 10,000 轻量 + 100 高细节；这里只有 1,000 being）。

| 场景（1,000 being，seed 1，release） | 每 tick 成本 | 端到端 |
| --- | --- | --- |
| `--movement off --forage off`（市场供粮） | **2.4 ms** | 1,000 tick 2.35 s |
| `--movement on --forage on`（全开） | **4.1 ms** | 1,000 tick 4.10 s |

- 口径：JOB-0019 用**进程内探针**（`Instant` 只包住 `system.run` / `applier.apply` / `state.clone`），
  世界生成在计时循环之外；交叉验证用 census 的边际法 `(t250−t50)/200`。**不许**用「端到端墙钟 ÷ tick 数」
  当每 tick 成本——那会把 `materialise` 的固定开销摊进每 tick，我本人在这上面误诊过一次（见
  `jobs/JOB-0019-default-config-performance/verification.md` §10.1）。
- 修复前 `MovementSystem` 占 70.5%，修后 3.6%；修的是三处 O(beings²)（`busiest_location` 被塞进
  per-being 循环、`cognition::alive_count_at`/`neighbours_alive` 每人扫全部活体、`applier::plan` 的
  `Vec::contains` 查重写）。四个 canonical 臂的 `state_hash` 逐位不变。
- **profile 警告**：根 `Cargo.toml` 现在有 `[profile.dev]` / `[profile.test]`（`Cargo.toml:68-74`），但两者都只设
  `debug`/`incremental`、不设 `opt-level`，所以 `cargo run -q` 仍是 opt-level 0；同一棵树 opt0 与
  opt2 实测差 8.1×（hash 相同）。跨批次比时间必须先对齐 profile 与入口。
- **上表仍然缺三块**：①分阶段归因（上表那张阶段预算表没有任何一列被单独测过）；②自然层 18/19
  （`census` 的注册表是手写的 15 系统列表，不含它们，所以今天全仓没有一条自然层的性能证据）；
  ③C1 的真实场景与稳态人口（1,000 being 且全开臂会挤到 2,318 人一个点，见 JOB-0023 的缺陷）。

### 4.2 十年端到端与归档成本（R30，2026-11-29）

R30 第一次跑满十年，口径是**端到端进程墙钟**（含启动、加载、归档重建、保存），与 §4.1 的进程内每 tick 探针不可直接比较。

| 场景（28 being，seed 1，release） | 墙钟 | 峰值工作集 | 归档 | 结果 |
| --- | ---: | ---: | --- | --- |
| 10 段 × 8,760 tick（每段新进程） | **1,175.30 s** | 48.5 MB（第 7 年） | 100,835 条 / 9,131,407 B | `05cc9d7a…` |
| 1 次进程 × 87,600 tick（只保存一次） | **2,567.62 s** | 146.7 MB | 同上 | `05cc9d7a…` |

- 两档 `state_hash`、`events=544,485`、`mutations=17,529,356` 与归档字节**逐位相同**；只有 `generation` 不同（11 vs 2）。
- 分块的单段墙钟 29.4–177.3 秒，随年份上升但无平方爆炸；主因是每段都要重读归档、重建 `Narrative.history`、逐条校验链（未做 profile，不拆占比）。
- 一次进程的逐批 CPU 从约 100 秒/10,000 tick 涨到约 290 秒/10,000 tick：不保存时全部事件留在活日志，折叠读取者的成本随事件数上升。**每年保存一次**是当前规模下最省时的跑法。
- 归档读取有显式护栏：`MAX_ARCHIVE_RECORDS=1_000_000`（约 90 MB），超限在分配前返回 `ArchiveError::TooManyRecords`，不截断历史。分层归档与账本物化见 `docs/09` OPEN-47。

## 5. 指标修订与新增
数值口径：所有百分位报样本量、分位数算法（nearest-rank 或 t-digest）与预热轮数；只报 P99 不报样本量视为无效声明。

| 指标 | 场景 | 门禁 | 样本量 |
|---|---|---|---|
| C1 | 10,000 轻量 + 100 高细节，10 tick/s | 单 tick P99 ≤40 ms、P99.9 ≤80 ms，10 分钟内 backpressure 事件 0 | ≥6,000 tick |
| C2 | 100,000 星球 L0 | 索引常驻 ≤1 GB；星图平移/缩放 P95 ≤100 ms、首帧 ≤300 ms；聚焦切换 ≤200 ms | ≥200 次交互 |
| C2' | 1,000,000 星球（压力） | 生成 ≥5,000 星球/s；索引 ≤6 GB 或显式声明降级为流式 | 1 次全量 + 3 次重跑 |
| C3 | 72 小时长稳 | RSS 增长率 ≤0.5 %/h 且无单调上升；WebView2 与 sidecar 内存单列 | 1 次 72 h |
| D1 | 确定性 | 20 次重跑 hash 一致；Windows/Linux CI 一致 | 20 次 + 双平台 |
| P1 | 快照吞吐 | 1 GB 保存（v1：序列化+fsync，不含压缩）≤3 s；保存可后台不阻塞 tick | ≥10 次 |
| P2 | 加载 | 1 GB `load_world` ≤5 s 到 Ready；冷启动 ≤8 s | ≥10 次 |
| P3 | 回放 | 无 UI 投影时 ≥100 tick/s | ≥3 个场景 |
| P4 | 内存 | 轻量 being ≤2 KB/个；高细节 ≤200 KB/个 | 1 次全量 |
| P5a | 模型（本地 CPU 档） | 默认 GGUF 可在 CPU 上加载；上下文 ≤8k token；单 proposal P95 ≤2 s | ≥100 次调用 |
| P5b | 模型（云端档） | 单 proposal P95 ≤2 s（实测 p50 754 ms / min 657 / max 911，2026-11-16 探针） | ≥30 次调用 |
| P6 | 事件日志 | 单世界 ≤20 MB/游戏年，或给出 per-tick 均值与保留窗口 | 1 次 72 h |

## 6. 确定性数学（D-MATH-1）

- 领域代码**禁止**调用依赖平台 libm 的超越函数：`sin`、`cos`、`tan`、`exp`、`ln`、`log`、`powf`、`powi`（大指数）等，`std` 不保证跨平台 bit 一致。
- 允许：`+ - * /`、`sqrt`（IEEE 754 正确舍入）、整数运算、`to_bits`/`from_bits`。
- 需要超越函数时统一走 `world-math` 模块（`libm` crate 或定点近似），版本锁定，测试向量覆盖边界、极值与非规格化数。
- 结果进入状态前按固定规则量化（例如 1e-6 定点，或 `f32` 后取 bits），量化位置不得随调用点变化。
- CI 在 Windows + Linux 双平台跑同一 golden，任一位不一致即失败（对应 D1）。
- 天文/历法（JOB-0010）：若精度要求超出量化误差，整体标记为“仅展示、不进 hash”，不参与确定性链。

## 7. Windows I/O（D-WINIO-1）

- 不假设 POSIX `rename` 语义：`std::fs::rename` 在同卷可替换，目标被占用会失败，跨卷是复制。
- 提交协议：临时文件 → fsync → hash 校验 → `ReplaceFileW`（回退 `MoveFileExW` + `MOVEFILE_REPLACE_EXISTING`）→ 重新打开校验 → 提交指针。
- 当前实现走的是回退路径 `std::fs::rename`：`ReplaceFileW` 需要 `unsafe`，而 crate 禁止 `unsafe`。这是**已记录的已知偏差**，不是疏漏；若将来允许 `unsafe` 或引入封装，再切回主路径。
- 错误要分类，不能统一成“保存失败”：`SHARING_VIOLATION`（可重试）、`ACCESS_DENIED`（不可重试）、磁盘满、`PATH_TOO_LONG`。
- Defender/杀软扫描大文件会让写入暂停数秒：保存必须后台执行、可取消、进度可见，UI 线程不得等待。
- 路径形态：`\\?\` 长路径、UNC、OneDrive 同步目录，在 `just setup-check` 中显式探测并记录结果。
- 故障注入矩阵必须包含 Windows 行（见 `04` §8）。

## 8. 运行时参数（默认值，可调）

- SQLite：`journal_mode=WAL`、`synchronous=NORMAL`（提交指针时 `FULL`）、`page_size=8192`、`mmap_size=256MB`、`busy_timeout=5000`、`foreign_keys=ON`。
- 分配器：JOB-0004 基准后决定是否引入 mimalloc，决定写入 ADR。
- 并行：默认串行；开启 rayon 的系统必须在 `SystemMetaDescriptor` 标 `parallel_safe` 并通过“顺序/并行 hash 一致”测试；`world-sim` 允许 rayon，但禁止跨 aggregate 写。
- 线程：模拟线程独占；序列化与投影在独立线程；模型调用只在 `model-client`/`app-api` 的 tokio runtime。
- 日志：`tracing` 字段化；事件日志与 trace 分离，trace 可整体关闭。

## 9. 决策登记

| ID | 决定 | 最晚决策点 | 影响 |
|---|---|---|---|
| D-SNAP-1 | 快照 v1 用确定性二进制 + `postcard`，JSON 仅导出 | JOB-0002（已定） | 存储格式、迁移、跨平台 hash |
| D-IPC-1 | 投影按三档编码，几何走 typed array | JOB-0004 | UI 数据层、边界契约生成 |
| D-BUDGET-1 | 阶段预算表 + 固定降级顺序 | JOB-0004 | 容量规划、backpressure 语义 |
| D-MATH-1 | 统一 `world-math`，禁平台 libm | JOB-0002 | 确定性、天文精度 |
| D-WINIO-1 | 保存协议按 Windows 替换语义 | JOB-0004 | 存档可靠性、错误码 |

## 10. 在 job 里怎么验收

- **JOB-0002**：编码器已冻结为 `postcard`（见 §2.1/§2.3）；`world-math` 测试向量、双平台 hash CI、迁移往返测试按该 job 的 verification 收口。
- **JOB-0004**：预算表实测（分阶段计时）、投影三档与载荷指标、1 GB 保存/加载、Windows 故障注入行。
- **JOB-0006**：星图 typed array 路径、10 万 LOD 常驻内存。
- **JOB-0013**：全部指标复核，并把实测值与本文目标并列写入发布记录；偏差必须说明原因，不得改写目标。
