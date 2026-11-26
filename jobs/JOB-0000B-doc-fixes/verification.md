# JOB-0000B-doc-fixes — 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **全部通过**（静态检查；文档批次，无构建或运行验收） |

> 本批是文档批次：验收证据是静态检查与逐条改动清单，不是构建或运行。凡未实测的数字都在 §3 显式列出。
>
> 静态检查结论：**全部通过**（`2026-11-18 14:05:03` 复跑）。
>

## 1. 变更清单

| # | 文件 | 位置 | 改动 | 依据（评审发现） |
|---|---|---|---|---|
| 1 | `docs/00-code-derived-baseline.md` | §1 | 补“复现与第二口径”：三根实测 1,900 文件 / 438,647 行，`src/test` 154,279 行；说明与 1,828 / 434,771 的差异来源；给出含第四个根的总量 2,606 / 630,310 | 统计口径不可复现 |
| 2 | `docs/00-code-derived-baseline.md` | §2.4（新增） | `packages/fate-legacy` 取证：706 文件 / 191,663 行、8 处桌面端 import 路径、`core/western` 与 `core/ziwei` 文件清单、归属 CAP-070..080 | P0-1 取证缺口 |
| 3 | `docs/00-code-derived-baseline.md` | §3.4 | `engineClock.register` 由“62 处”改为“62–64，复核实测 64” | 数字校准 |
| 4 | `docs/00-code-derived-baseline.md` | §4 表 | 命理行补语义来源路径 | P0-1 |
| 5 | `docs/01-architecture.md` | §9 表 | C1 改为 P99 ≤40 ms / P99.9 ≤80 ms、≥6,000 tick 样本、backpressure 事件 0；C2 加内存/交互/1,000,000 判据；C3 加增长率与进程分列 | P0-C、数字校准 |
| 6 | `docs/01-architecture.md` | §9 表（新增） | P1–P6：快照吞吐、加载、回放、每 being 内存、模型预算、事件日志 | 缺项补齐 |
| 7 | `docs/01-architecture.md` | §9.1（新增） | 明确预算/编码/传输的权威来源是本批新增的 `10` 号文档 | 单一权威来源 |
| 8 | `docs/01-architecture.md` | §11、§12 | 契约入口补 `10`；演进规则声明编码是不可逆边界 | 文档纪律 |
| 9 | `docs/02-directory-rules.md` | §8（新增） | 内容资产目录 `assets/content`、并行开关（rayon + `parallel_safe`）、批次粒度（单 batch ≤4 CAP） | P2 内容资产缺失、P1 并行未定义 |
| 10 | `docs/03-implementation-plan.md` | §6（新增） | 里程碑 M1–M5 与每阶段出口 | P0-3 无里程碑 |
| 11 | `docs/03-implementation-plan.md` | §7（新增） | 子批次规则（≤4 CAP、子批次表）、领域数据验收、内容资产、`just new-system`、`worldctl`、与旧引擎的差分统计测试 | P0-2 粒度过大、P2 工具/验收缺失 |
| 12 | `docs/04-contracts-and-verification.md` | §7 口径 | JSON/binary 对比基准固定在 JOB-0002 出口交付，之后不以“先 JSON 后改”为默认 | P0-A |
| 13 | `docs/04-contracts-and-verification.md` | §8 故障矩阵 | 新增 Windows 行：文件占用、跨卷/长路径/OneDrive、Defender 扫描 | P1 Windows I/O |
| 14 | `docs/05-domain-runtime-contracts.md` | §9.2 | payload 改为确定性二进制；hash 为未压缩二进制字节；编码器在 JOB-0002 冻结；JSON 仅导出 | P0-A |
| 15 | `docs/05-domain-runtime-contracts.md` | §9.4 | 回放结束校验改为 payload hash | P0-A |
| 16 | `docs/06-feature-matrix.md` | §13.0 | 补四个取证根口径 | P0-1 |
| 17 | `docs/06-feature-matrix.md` | §13.4 | 重复编号：`尚未确认的行为` 改为 13.6 | P2 重号 |
| 18 | `docs/06-feature-matrix.md` | §13.7（新增） | fate-legacy 文件清单与 CAP 归属表 | P0-1 |
| 19 | `docs/07-studio-ui-and-projection.md` | §4.4（新增） | 投影三档编码、上限、typed array、`PROJECTION_PAYLOAD_TOO_LARGE` | P0-B |
| 20 | `docs/07-studio-ui-and-projection.md` | §6 | UI 性能门禁补载荷超限降级 | P0-B |
| 21 | `docs/09-open-decisions.md` | §2 表 | 新增 OPEN-19（快照编码器）、OPEN-20（提案过期时钟语义）、OPEN-21（自动保存节奏） | P0-A / P1 墙钟耦合 |
| 22 | `docs/10-performance-budgets-and-transport.md` | 全文（新增） | 算力预算表、编码与传输决定、指标修订、确定性数学、Windows I/O、运行时参数 | P0-A/B/C 的落地载体 |
| 23 | `README.md` | 阅读顺序、根目录 | 加入 `10` 号文档；根目录树补 `assets/` | 导航一致性 |
| 24 | `AGENTS.md` | 开工必读、§3.1 | 必读列表加 `10`；确定性红线补编码与 libm 两条 | 文档纪律 |
| 25 | `docs/01-architecture.md` | §3.1（新增） | 异步执行器与时钟归属：领域层全同步、运行时只有组合根持有、`ClockPort` 注入、deadline 用 tick 数、禁止 `tokio::spawn`/`Runtime::new`/`Instant::now` | P1 执行器归属（原缺口：全仓 0 处定义） |

## 2. 实测

执行时间：2026-11-18 14:05:03　备份目录：`N/A`

可复跑脚本（本批留档在 `jobs/JOB-0000B-doc-fixes/tools/`）：

- `apply-patches.py`：一次性应用脚本，含 29 条文本补丁、原文件备份、静态检查与结果注入。**已执行**；重跑时每条补丁报 `SKIPPED(count=0)` 并列出，不会重复写入。
- `rerun-checks.py`：只重算静态检查并重写本节，幂等；退出码 0 表示全绿。

### 2.1 逐条补丁结果

| # | 文件 | 结果 |
|---|---|---|
| 1 | `docs/05-domain-runtime-contracts.md` | APPLIED |
| 2 | `docs/05-domain-runtime-contracts.md` | APPLIED |
| 3 | `docs/05-domain-runtime-contracts.md` | APPLIED |
| 4 | `docs/05-domain-runtime-contracts.md` | APPLIED |
| 5 | `docs/06-feature-matrix.md` | APPLIED |
| 6 | `docs/06-feature-matrix.md` | APPLIED |
| 7 | `docs/06-feature-matrix.md` | APPLIED |
| 8 | `docs/00-code-derived-baseline.md` | APPLIED |
| 9 | `docs/00-code-derived-baseline.md` | APPLIED |
| 10 | `docs/00-code-derived-baseline.md` | APPLIED |
| 11 | `docs/00-code-derived-baseline.md` | APPLIED |
| 12 | `docs/01-architecture.md` | APPLIED |
| 13 | `docs/01-architecture.md` | APPLIED |
| 14 | `docs/01-architecture.md` | APPLIED |
| 15 | `docs/01-architecture.md` | APPLIED |
| 16 | `docs/01-architecture.md` | APPLIED |
| 17 | `docs/01-architecture.md` | APPLIED |
| 18 | `docs/01-architecture.md` | APPLIED |
| 19 | `docs/03-implementation-plan.md` | APPLIED |
| 20 | `docs/04-contracts-and-verification.md` | APPLIED |
| 21 | `docs/04-contracts-and-verification.md` | APPLIED |
| 22 | `docs/07-studio-ui-and-projection.md` | APPLIED |
| 23 | `docs/07-studio-ui-and-projection.md` | APPLIED |
| 24 | `docs/09-open-decisions.md` | APPLIED |
| 25 | `docs/02-directory-rules.md` | APPLIED |
| 26 | `README.md` | APPLIED |
| 27 | `README.md` | APPLIED |
| 28 | `AGENTS.md` | APPLIED |
| 29 | `AGENTS.md` | APPLIED |

- `docs/dependency-rules.json` 解析通过：schema_version=1.1，rules=10，modules=26。
- CAP 检查通过：注册表 95 行、编号唯一、无重复；§1.1 的 90 条引用全部落在注册表内。
- 标题检查通过：`docs/*.md` 内无重复标题编号。
- `06` 附录编号顺序：13.0, 13.1, 13.2, 13.3, 13.4, 13.5, 13.6, 13.7，无重复无乱序。
- 链接检查通过：`docs/*.md` 内相对链接全部可解析。
- 关键标记检查通过：17 项全部存在。

### 2.2 变更后文件规模

| 文件 | 行数 | 字节 |
|---|---|---|
| `docs/00-code-derived-baseline.md` | 119 | 8472 |
| `docs/01-architecture.md` | 296 | 21422 |
| `docs/02-directory-rules.md` | 266 | 21094 |
| `docs/03-implementation-plan.md` | 364 | 72921 |
| `docs/04-contracts-and-verification.md` | 231 | 16257 |
| `docs/05-domain-runtime-contracts.md` | 618 | 65496 |
| `docs/06-feature-matrix.md` | 376 | 95556 |
| `docs/07-studio-ui-and-projection.md` | 171 | 10715 |
| `docs/09-open-decisions.md` | 47 | 5258 |
| `docs/10-performance-budgets-and-transport.md` | 195 | 16450 |
| `README.md` | 109 | 24175 |
| `AGENTS.md` | 122 | 7761 |

## 3. 未验证与推迟

| 项 | 状态 | 归属 |
|---|---|---|
| 1 GB 快照的序列化/压缩/blake3 耗时（4–10 s 估算） | 估算，未实测 | JOB-0002 |
| 10 万星球 JSON 体积（15–25 MB）与 parse（200–400 ms） | 按字段规模估算，未实测 | JOB-0006 |
| `postcard` vs `bincode 2` 的体积/速度对比 | 未做 | JOB-0002 |
| `fate-legacy` → CAP-070..080 的逐文件映射 | 按目录/文件名语义推断 | JOB-0010 |
| 阶段预算表各格数值 | 设计目标，未压测 | JOB-0004 |
| 1,000,000 星球判据（5,000 星球/s、≤6 GB） | 初值，未压测 | JOB-0013 |
| mimalloc、rayon 默认态 | 未决策 | JOB-0004 |
| `dependency-rules.json` 的 rayon 规则 | 未写入 JSON（本批 forbidden），仅记录于 `docs/02` §8 | JOB-0001 / 边界检查落地 |
| 旧 VS 新引擎差分统计测试的具体指标 | 未定义 | JOB-0007 起 |
| “禁止领域 crate 自建运行时”的自定义边界检查（`tokio::spawn`/`Runtime::new`） | 仅文档约束，`dependency-rules.json` 无法表达；未写检查脚本 | JOB-0001 |

## 4. 偏差与风险

- 本批把“快照用二进制”从“以后再说”改为 v1 决定，属于对 `05` 已有条文的实质修改；理由与替代方案已写入 `docs/10` §2 与 OPEN-19，避免下一轮又被当成新提案重开。
- 未改 `docs/adr/*`：若评审认为快照格式属于架构级不可逆决定，需补 ADR-0004，本批只记录 `docs/10` §9 的 D-SNAP-1。
- `06` 号新增 13.7 不改变任何 CAP 编号与归属，只补取证来源；CAP 总数仍为 95。
- 里程碑 M1–M5 是交付节奏建议，未改动 `03` §2 的 job 依赖图；两者冲突时以 §4 可并行工作流为准。