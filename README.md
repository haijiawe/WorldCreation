# WorldCreation（创造世界）

## 新人从这里开始（20 分钟）

第一次进这个仓库，按这个顺序走，别先翻 `docs/`：

1. 读 `AGENTS.md`（全文）—— 规矩都在这里：批次固定顺序、架构红线、目录纪律、完成定义。
2. `just verify` 跑一遍，确认环境能用。跑之前**必须先设 `TMP`/`TEMP`**（见下），否则会看到一堆与代码无关的假红。
3. 读 `docs/agent-map.md` —— 任务 → 文件 → 门禁的索引，想改哪里先查这里。
4. 想改什么先查 `docs/11-open-work.md` —— 哪些做了、哪些没做，缺口都挂在 `jobs/*/verification.md` 上。
5. 开工用 `jobs/_templates/contract.md`，收口用 `jobs/_templates/verification.md`；`verification.md` 必须分离已实测 / 推断 / 未验证 / 偏差 / 剩余风险。

**环境陷阱**（`AGENTS.md` §4.1）：本机 `%TEMP%` 下编译出的 exe 跑不起来（退出码 101，不写文件），`just verify` 前必须把 `TMP`/`TEMP` 指到可执行目录：

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null
```

不设会看到 `model-client` 的 `sidecar_spawn` 4 条失败加全部 doctest 失败，**都不是代码问题**。根因未定位（最可能是安全软件策略），规避手段是确定的。

> **当前状态（2026-12-02，R84 后）**：R0–R84 已推进，R84 收口里程碑为 `82a7419`；`SchemaVersion` 40 / `GeneratorVersion` 4 / 53 个出货系统；全量 **208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；`just test-population` **414.4 秒 / 8 passed**；144 格 **D1 63 / D2 36 / D3 1 / N/A 44**。世界层主线还开着 **31 格**（29 D2 + 2 E15），宇宙层 64 个非 N/A 格是 backlog。接续读 `HANDOVER.md` §4.1/§5、`docs/16-remaining-work-queue.md`、`jobs/r84-ecology-sensitivity/verification.md`；历史状态/设计基线已归档到 `docs/archive/README-job-history.md`，不代表当前。

> **历史压缩（2026-12-03）**：`main` 已压缩为 5 个里程碑，最早提交 `febd17c`（2026-11-27）保留；`jobs/` 与归档里的旧提交号是压缩前快照，新 clone 不保证可解析。当前里程碑与处理约定见 `docs/22-history-rewrite.md`。

> **给开发 Agent 的阅读顺序**：先看本块；接续看 `HANDOVER.md` §4.1/§5；任务→文件看 `docs/agent-map.md` §1；目录归属看 `docs/02-directory-rules.md` §2/§2.1；批次历史只查 `docs/13` 的相关 R 节；队列看 `docs/16`。历史归档不要顺序读。

> **历史叙述**：2026-11-17 前的状态、R0–R79 设计基线、R52–R62 批次记录与 JOB-0000–0121 的详细叙述已归档到 `docs/archive/README-job-history.md`；当前批次索引见 `docs/13-world-engine-core-rewrite.md`，实施计划见 `docs/03-implementation-plan.md`。

这是 NPC World 的全新重写工作区。目标范围包含现有代码体现的全部主要能力：宇宙与世界生成、长期模拟、生态与文明、个体认知与叙事、命理体系、运行时 Agent、模型管理、训练、存档和桌面 Studio。

旧项目仅作为代码行为参考；**不迁移旧存档，不承诺旧 seed 复现，不复制旧目录结构。**

贡献流程见 [CONTRIBUTING.md](CONTRIBUTING.md)；发布与签名边界见 [docs/21-release-and-signing.md](docs/21-release-and-signing.md)。

> **R80–R84（2026-12-02，最新）**：R80 只读判定 `S6-E4`/`S7-E4` 整格无 D3 路径、保持 D2；R81 把 `P` 子机制推进到 `Generic + Contour`，`WorldState` 末尾追加 `parcel_practices`（schema 39→40），新增 `set_parcel_practice` 18 字节命令，默认世界没有“有耕地且坡度 1–25%”的组合；R82–R84 用同一 OAT 引擎分别接土壤侵蚀、水文与生态生产者链，只给单参数 ±10% 局部弹性，`S6-E15`/`S7-E15` 仍 D1。R84 收口：`SchemaVersion` 40 / 53 个出货系统 / **208 段 / 4,241 passed** / `just test-population` **414.4 秒**；144 格仍 **D1 63 / D2 36 / D3 1 / N/A 44**。详见 `HANDOVER.md` §4.1 与 `jobs/r84-ecology-sensitivity/`。

## 已选技术线

| 层 | 选择 | 只负责什么 |
|---|---|---|
| 世界与模拟 | Rust workspace | 确定性生成、固定 tick、实体状态、规则裁决、回放 |
| 桌面宿主 | Tauri 2 + Rust | 窗口、能力权限、进程监督、命令/事件桥 |
| Studio UI | React + TypeScript + Vite | 页面、交互、可视化、临时 UI 状态 |
| 运行时 AI | Rust + llama-server sidecar | 模型调用、结构化提案、队列、预算、降级 |
| 模型协议 | `model-client` crate | 统一 ModelPort、流式/取消/usage/健康，避免各业务自建 HTTP |
| Agent Runtime | Rust | 规划、工具、技能、MCP、审批、trace、记忆、独立 agent 存储 |
| 训练与数据 | Python + uv | LoRA/训练、评估、离线数据处理；不进同步模拟热路径 |
| 持久化 | SQLite + 不可变快照文件 + 事件段 | 世界目录、提交指针、查询投影、回放与恢复 |
| 上游推理 | llama.cpp | 由 sidecar 使用；不在本仓维护定制 C++ addon |

这里的“最强”不是语言排行榜，而是：**可回放、可并行、可恢复、UI 不卡、边界能被工具检查。**

## 设计与执行入口（长期入口）

1. [核心重写](docs/13-world-engine-core-rewrite.md)：设计包与现有仓的映射、144 格粗判、R0–R84 批次、执行文档要改什么。
2. [执行规范 v2](docs/14-execution-spec-v2.md)：六个运行时对象、五条硬契约、批次门禁、D1/D2/D3 证据包。
3. [ADR-0004](docs/adr/ADR-0004-world-engine-core-rewrite.md)：核心重写的不可逆边界、被拒方案、重估信号。
4. [设计包原件](docs/design/world-engine-20261124/世界引擎-先看这个.md)：2026-11-24 的入口、交接、技术说明、执行规范、设计矩阵与卡片；只读参照。

以下“蓝图阅读顺序”保留为建仓期的历史入口，不再是当前执行顺序。

## 蓝图阅读顺序

1. [代码基线](docs/00-code-derived-baseline.md)：为什么重写，哪些资产保留语义而不复制结构。
2. [总体架构](docs/01-architecture.md)：进程、模块、数据写权限、时钟、AI 与存储。
3. [领域与运行时契约](docs/05-domain-runtime-contracts.md)：ID、单位、System、tick、proposal、快照、回放的实现语义。
4. [全功能能力矩阵](docs/06-feature-matrix.md)：所有代码入口的 CAP 编号、归属、批次与验收；§1.1 是紧凑状态表，完整证据/缺口在 [CAP 证据附录](docs/06-cap-evidence.md)。
5. [目录规则](docs/02-directory-rules.md)：人与 agent 共用的目录、命名和依赖规则。
6. [Studio 与投影](docs/07-studio-ui-and-projection.md)：页面、查询、增量、缓存和 UI 验收。
7. [安全与能力](docs/08-security-capabilities.md)：不可信输入、工具授权、审批和审计。
8. [实施计划](docs/03-implementation-plan.md)：全功能分批路线与每批出口标准。
9. [契约与验证](docs/04-contracts-and-verification.md)：DTO、金样、回放、性能、故障注入和 CI。
10. [性能预算与传输](docs/10-performance-budgets-and-transport.md)：算力预算、快照/投影编码、确定性数学、Windows I/O。
11. [未决事项](docs/09-open-decisions.md)：默认值、最晚决策点和影响。
12. [未落地工作盘点](docs/11-open-work.md)：哪些做完了、哪些还没做、下一批能切成哪几个互不重叠的单元。
13. [ADR](docs/adr/)：难以回退的技术决定及退出条件。
14. [AGENTS.md](AGENTS.md)：开发 agent 的执行约束；人类贡献者同样适用。
15. [状态真源](docs/status.json)：当前基线数字；`just check-doc-status` 校验活跃文档是否与它一致。
16. [当前实现地图](docs/20-current-implementation-map.md)：前端 6 个一级页/世界页 7 个分区、后端 15 个 crate/53 个系统/46 条 IPC，以及目标 IA 到实际入口的映射；这是 as-built 索引，不是设计目标。
17. [前端/后端实现任务](docs/23-implementation-task-backlog.md)：把 `docs/07`/`docs/05`/`docs/20` 的缺口拆成可派发给开发 agent 的任务，含依赖、写作用域、验收和三个垂直切片。

具体的开发批次还必须使用 [contract 模板](jobs/_templates/contract.md) 和 [verification 模板](jobs/_templates/verification.md)。

## 根目录

```text
apps/        用户可运行的 Studio 桌面应用
crates/      Rust 领域、模拟、AI 模型客户端、Agent、存储与应用 API
packages/    自动生成的 TypeScript 契约
services/    独立的 Python 训练与评估工具（`services/training`，705 个 pytest 用例）
sidecars/    第三方进程的配置与监督，不放世界规则（llama-server 配置与监督）
tools/       开发自动化和开发 agent 工具
tests/       跨模块金样、回放、性能、故障注入、跨 crate 确定性基线与打包验证
jobs/        一个开发批次一个独立契约与验收记录
docs/        稳定架构、目录规则与 ADR
assets/      内容资产：名称库、文本模板、图标、地图底图、规则包（带 schema 与版本）
```

## 当前边界

**已经可以真跑的部分**

- Rust workspace（25 个成员）：`world-domain`（ID/tick/单位/信封/System 描述符/本地历）、`world-rng`（Philox4x32-10 + 键派生，188 条 Random123 KAT）、`world-math`（libm 包装与 Q20 量化）、`world-content`（内容包清单与原型/生物圈/命名的只读视图）、`world-gen`（L0–L6 世界生成，11 原型 × 6 层；宇宙 1..=64 系统 × 0..=12 行星的三层 LOD；易经卦象 → 配方）、`world-sim`（18 字段 `WorldState`（基础 9 段 + `material`/`rules`/`world_ruleset` + `hydro`/`water`/`health`/`public_opinion`/`soil`/`parcel_practices`）、固定 tick、**53 个出货系统**（权威清单是 `crates/world-sim/src/systems/mod.rs` 的 `ALL_META`；id 40–42 从未分配）、另有 `agentfield` 纯逻辑层（不注册为系统）、注册表与 **1007 条**预期冲突（`crates/world-sim/tests/registry_validation.rs` 把它们逐条钉死；523 是 JOB-0118 之前的历史值）、applier、`WorldSession` 状态机、存档与回放、经济市场、派系/文明/科技、认知与编年摘要）、`world-store`（快照容器、SQLite 存档索引、目录布局）、`fate-engine`（八字/紫微/易经掷卦/变卦梅花、玄幻层纯逻辑：境界阶梯、因果账本、占卜规范编码、天谴冷却、append-only 编年史，零 IO 零依赖）、`model-client`（llama OpenAI 兼容 + Anthropic Messages 两个 adapter、sidecar 监督）、`world-ai`（同步确定性提案整形，零 IO）、`agent-runtime`（会话/工具/ACL/预算/审批/trace/规划/技能/记忆/网络策略/能力审计/插件清单/MCP 策略）、`mcp-client`（stdio MCP 客户端：环境白名单、三超时、崩溃即死、零新外部依赖）、`process-guard`（Windows Job Object，全仓唯一允许 `unsafe` 的 crate）、`app-api`（用例、存档目录索引、会话持有、投影与 AI 与导出导入）。
- 开发工具：`contracts-gen`（Rust DTO → TS 契约；导出类型以 `packages/contracts/src/generated/bindings.ts` 为准，`contract.test.ts` 校验冻结集合）、`boundary-check`（依赖方向、确定性 IO 红线 423 文件 0 命中、内容包校验、UI 不得写世界状态）、`new-system`（系统骨架生成）、`worldctl`（无头 CLI：`new/tick/info/save/replay/query`，以及 `command/access/content/astro/almanac` 等入口；另有可复现的 `census` 人口对照与四臂消融）、`model-probe`（P50/P95 与 P5 布尔基准）。
- 跨 crate 基线：`tests/kernel-vectors`（50 条内核向量 / 4086 B）、`tests/world-golden`（33 个世界 × 7 条 = 234 条 `WorldOutput` 金样）、`tests/performance`（C1 基线记录器）、`tests/fault-injection`（三处崩溃窗口真杀进程）、`tests/model`（真实模型端到端）、`tests/release`（跨进程导出导入 round-trip）、`tests/packaging`（真实 NSIS 安装包、升级回滚、干净机首启）。
- Tauri 2 宿主 + React/TS 前端：真实窗口、**46 条已注册 IPC**（括号里只列 JOB-0052/0053 当时接通调用点的十八条历史子集，全量清单以 `apps/studio/src-tauri/src/lib.rs` 的 `generate_handler!` 为权威）（`get_app_info` / `list_worlds` / `projection_query` / `narrative_query` / `universe_map` / `ai_status` / `set_ai_enabled` / `export_world` / `import_world` / `export_fate_chart` / `create_character_card` / `get_character_card` / `list_character_cards` / `export_character_card` / `import_character_card` / `export_world_card` / `export_diagnostics` / `diagnostics_report`）、世界页 **7 个分区**（此刻/地图/生灵/事件/分层/产出/运维）与面板五态、世界选择器、星图页（游标分页）、AI 副面板（五态 + 降级横幅）、叙事面板（标注「模型嗓音（旁路存储），不是世界状态」）；TypeScript 契约由 Rust 生成并由 `just check-generated` 防止手改；例外是叙事/卡片/诊断三个面板的接线类型（`apps/studio/src/{narrative,cards,diagnostics}/`）为手写 + 运行时严格解析——`packages/contracts` 的生成管线没有覆盖它们，这是已知偏差，不是「全部生成」。
- 门禁命令：`just verify`（工具链、生成物、仓库地图、文档状态、依赖边界、内容包、内核向量、世界金样、fmt/clippy、**ruff（Python 侧 E4/E7/E9/F）**、全部单测）、`just test-e2e`（真实窗口 smoke，含二进制新鲜度门禁）、`just test-replay`（会话持久化 + worldctl 金样）、`just test-fault-injection`（三窗口杀进程）、`just test-population`（**六条**人口臂对基线，见 `tests/population/src/lib.rs` 的 `ARMS`：`trade_off`/`trade_on`/`movement_on`/`world_live`/`forage_only`（JOB-0054 的第五臂）/`nature_live`（第六臂），漂移要有带理由的容差，旧两臂的 `state_hash` 逐位不变）、`tests/packaging/*`（安装包与本地 CI 等价）、`just test-python`（**705** 个训练侧测试，本机 704 passed / 1 skipped，必须从 `services/training` 内跑——从仓库根跑会 13 个 import 全部失败）、`just lint-python`（只跑 Python 静态检查；规则集**故意收窄**到抓正确性错误的那四组，理由见 `docs/04` §9.1）。
- 快速迭代用 `just verify-fast`（文档/边界/生成物检查 + `cargo check --workspace --all-targets`，不跑全量测试与 clippy）；它只缩短编辑循环，**不能替代**收口的 `just verify`。
- 构建体积（JOB-0056）：`[profile.dev]`/`[profile.test]` 设 `debug = 1`（保留 panic 的 `file:line`，丢掉每份 `.pdb` 平均 34 MB 的类型/变量信息）与 `incremental = false`，`target-main` **61.95 → 2.9 GB**；`release` profile 未动，JOB-0049 的逐字节可复现不受影响。`.tmp/` 是可丢弃的构建与取证目录，删掉只损失重建时间。

### 当前缺口

- 世界层 36 格：D3 1 / D2 29 / D1 6；可推进 **31 格**（29 D2 + 2 E15），`E14`/`E17` 已判不做。
- 宇宙层 108 格：44 N/A，非 N/A 64（57 D1 + 7 D2），是 backlog，不阻塞世界层主线。
- D3 整格仍只有 `S6-E3`；`S6-E7` 的 `E7a`/`E7e` 是子格 D3，整格仍 D2。
- 未收口项、OPEN 项与每批剩余风险：`docs/16-remaining-work-queue.md`、`docs/09-open-decisions.md`、`docs/11-open-work.md`。
- 本机 `just verify` 仍在 ruff 模块缺失处受环境阻塞；跑门禁前先设 `TMP`/`TEMP`，见 `AGENTS.md` §4.1 与 `HANDOVER.md` §6。

### 纪律

- 不在 `apps/studio/src` 写世界规则，不让 React/Zustand 成为世界数据库。
- 不在同步 tick 中调用 LLM、文件系统、SQLite 或网络。
- 不为了“全功能”一次性开一个大爆炸批次；所有能力按实施计划逐项收口。
- 跨平台确定性（Linux/macOS 与 Windows 同 hash）至今没有取证；不要把本机 Windows 结果外推。

### 历史记录

- README 原来的 JOB-0000–0121、R52–R62 叙述与旧批次数字已归档到 `docs/archive/README-job-history.md`，只读、不再更新。
- JOB 索引与交付表：`docs/03-implementation-plan.md`；批次设计与证据：`docs/13-world-engine-core-rewrite.md`。

## 许可证

Copyright 2026 haijiawe。

本项目以 [Apache License 2.0](LICENSE) 发布。你可以使用、修改、分发和商用，但必须保留许可证与版权声明；分发修改后的文件需标注改动。第三方依赖仍遵循各自许可证。
