# JOB-0002-deterministic-kernel 契约

## 1. 身份与状态

- job_id：JOB-0002-deterministic-kernel
- 状态：completed（2026-11-16，见 verification.md）
- owner：主理人 + 7 个并行子代理（K1 domain / K2 rng / K3 math / K4 store / K5 wire / K6 tooling / K7 packaging）
- 开始日期：2026-11-16
- 依赖 job / 外部决策：JOB-0001-workspace（completed，`9448c2c`）
- 是否可与其他 job 并行：no；原因：本批冻结 ID/RNG/tick/快照格式/单位/信封，是所有后续 job 的公共契约，任何并行 job 都会与之冲突
- 并行时不会触碰的其他 owned paths：`apps/**`、`docs/0[3-9]*`、`tools/dev/contracts-gen`（除本批指定的一处）、`tools/dev/boundary-check`

## 2. 目标

一句话：让「同输入 → 同字节 → 同 hash」在 Windows 与 Linux 上可执行地成立——用测试向量、变异测试和双平台 CI 证明它，而不是用文档声明它。

可观察结果：仓库里存在一组可运行的确定性内核（ID、tick/revision、单位、计数器 RNG、确定性数学、快照容器与内容 hash、三类信封、stage 词汇），`just test` 跑出 RNG KAT、编码往返、hash 稳定、非法输入拒绝；`just kernel-vectors` 校验金样（双平台应产出同一份向量文件——本机只有 Windows，Linux 未跑）；把任意一条 RNG/排序/量化实现有意改坏，对应断言必须变红。

### 对应 capability

- `CAP-004`：确定性模拟内核（固定 tick、RNG 可复现、同输入同 hash）
- `CAP-001`（部分）：世界身份与 schema 版本进入快照后可被读回

### 非目标

- 不实现 `WorldState` 的真实分段内容、不实现任何 System 的 `run`（属 JOB-0004）。
- 不实现 SQLite（属 JOB-0004；本批只做快照容器与 hash）。
- 不实现世界生成（属 JOB-0003）、不做命理算法（JOB-0010）。
- 不实现投影/传输（D-IPC-1 属 JOB-0004）。
- 不做性能压测（本批只做编码器三向对比的小规模基准，用于冻结格式选择）。
- 不属于本批但发现的问题：记入 `jobs/JOB-0002-deterministic-kernel/verification.md` §7。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
Cargo.toml                                  # 主理人独占：只加 members 与 workspace.dependencies
Cargo.lock
justfile                                    # 主理人独占：新增向量/基准 recipe
crates/world-domain/**                      # 子代理 K1
crates/world-rng/**                         # 子代理 K2（新 crate）
crates/world-math/**                        # 子代理 K3（新 crate，docs/10 §6 指定）
crates/world-store/**                       # 子代理 K4（新建目录；本批只含快照容器与编解码）
crates/app-api/**                           # 子代理 K5（只改 wire 错误码与映射）
packages/contracts/**                       # 生成物由 `just generate` 产出，禁止手改
tools/dev/new-system/**                     # 子代理 K6（新工具）
tests/kernel-vectors/**                     # 向量与 golden（K1–K4 共同产物，按子目录分权）
docs/dependency-rules.json                  # 主理人独占
docs/02-directory-rules.md                  # 主理人独占（目录树与依赖说明）
docs/05-domain-runtime-contracts.md         # 主理人独占（只在实现与文档冲突处最小修正）
docs/10-performance-budgets-and-transport.md# 主理人独占（冻结选择与实测数字）
jobs/JOB-0002-deterministic-kernel/**       # 契约与验证记录
```

### Forbidden paths（即使相关也不改）

```text
apps/**                                     # 前端与 Tauri 宿主本批不动
docs/00*、docs/01*、docs/04*、docs/06*–docs/09*
docs/adr/**                                 # 需要改 ADR 时先报告，不自行修改
jobs/JOB-0000*、jobs/JOB-0001*/**           # 已关闭批次的历史记录
tools/dev/boundary-check/**                 # 检查器逻辑不在本批；只允许主理人按需加规则
<legacy-repo>\**                                   # 旧工程只读
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**yes**
- 具体：新增 `world-rng`、`world-math` 两个 crate 与 `world-store` 的最小实现；`docs/dependency-rules.json` 新增 3 个模块条目并调整 `world-gen`/`world-sim`/`world-ai` 的允许依赖；`app-api` 的 `ErrorCode` 增加 3 个 wire 码；固定 `schema_version = 1` 的内核 DTO 集合。
- 版本号与兼容策略：内核 DTO 首版即 `schema_version = 1`；只有增量字段可保持 1，任何语义变化升 2 并写迁移器（本批不做迁移，只留 `SNAPSHOT_VERSION_UNSUPPORTED` 路径）。
- 需要串行的其他 job：JOB-0003 及之后全部（本批未完成前不得开工改动 `WorldState` 形状的批次）。

## 4. 输入与约束

- 必读文档：`docs/05-domain-runtime-contracts.md` §2、§4.2、§5、§6、§9.2、§11、§12；`docs/10-performance-budgets-and-transport.md` §2、§6、§9；`docs/04-contracts-and-verification.md` §5、§7；`docs/02-directory-rules.md` §2、§8；`docs/01-architecture.md` §3.1、§9.1。
- 相关 ADR：ADR-0001（技术栈：Rust workspace、SQLite、Tauri 2）、ADR-0002（模拟与状态：单写者、固定 tick、counter RNG、stage）、ADR-0003（AI 与训练：本批不涉及，只保证 proposal 信封字段与其一致）。
- 当前数据/快照版本：无。`schema_version` 从 1 开始。
- 不可违反的不变量（`docs/05` §11）：实体 ID 只由稳定计数器 + kind 分配；任何跨边界时间只用 `Tick`；`WorldState` 之外的随机性不存在；进入权威状态的浮点必须量化；快照 hash 覆盖未压缩 payload；未知 schema 版本拒绝而非猜测。
- 未决事项及采用的默认：
  - RNG 算法（Philox vs Threefry）→ 本批决定并冻结，要求带官方 KAT 向量（Random123 规范）。
  - 编码器（postcard vs bincode 2）→ 本批三向实测后冻结，未选中的只保留 debug 路径。
  - `world-math` 的实现基线（`libm` crate vs 定点近似）→ 本批选 `libm` 并用测试向量锁定，理由与限制写入 verification。
- 安全能力：本批不引入任何 capability、不读写用户数据目录、不做网络。
- 禁止引入的依赖/技术：`tauri`、`tokio`、`reqwest`、`rusqlite`、`react`、`rayon`（`world-domain`/`world-rng`/`world-math`/`world-store` 全部禁用）；`serde_json` 只允许出现在 debug/导出路径与测试断言中，禁止进入提交路径；禁止自描述格式（MessagePack/CBOR/JSON）作为快照格式；禁止平台 libm 超越函数直接调用（`docs/10` §6）。

## 5. 设计摘要

- 模块与依赖边：`world-domain`（零依赖，纯类型/校验）← `world-rng`（Philox/Threefry + 键派生，依赖无或仅 domain）← `world-math`（确定性数学与量化，依赖无或仅 domain）← `world-store`（快照容器、codec、blake3；依赖 domain + rng? 否，只 domain）← `app-api`（wire 错误码与映射）。
- 状态写者：本批无 `WorldState`；`world-store` 只写临时文件与最终快照文件（无 SQLite）。
- 新命令/事件/proposal：无新增 Tauri command；`ErrorCode` 增 `STALE_REVISION`、`SNAPSHOT_VERSION_UNSUPPORTED`、`PROJECTION_PAYLOAD_TOO_LARGE`。
- 失败与降级：非法 tick/NaN/未知 schema 版本/长度不符全部返回显式错误，不静默修正；hash 不符 → `SNAPSHOT_CORRUPT`。
- 性能规模与最坏输入：编码基准用 1 MB、64 MB 两档合成载荷；不承诺 1 GB（属 JOB-0004）。
- 回滚方案：本批全部为新增 crate 与新增文件，`git revert` 回到 `9448c2c`。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `<legacy-repo>` 旧引擎用墙钟驱动（`engineClock.ts:35-37,120-130,180-215`） | 同一份存档重跑得到不同结果 | 时间只用 `Tick`；`Revision` 单调递增；禁止墙钟进入领域 | `Tick` 单调/溢出测试；`wall_clock_in_domain_or_sim` 边界规则 |
| 旧工程全局随机源按调用顺序取数 | 调用顺序变化改变世界 | `key = (world_seed, system_id, entity_id, tick, purpose_id, draw_index)`，禁止全局流 | KAT 向量 + 「不同调用顺序同键同值」测试 |
| 旧工程 `Uuid::new_v4` / 系统时间参与 ID | 同分类两次生成的 ID 不可复现 | 实体 ID 由稳定计数器 + kind 分配；`WorldId` 可 UUID 但创建后固化 | ID 分配顺序测试；`rand::thread_rng`/`Uuid::new_v4` 边界规则 |
| 旧工程跨平台浮点差异导致统计漂移 | Windows/Linux 结果不同 | 超越函数走 `world-math`；量化位置固定 | 双平台 CI 同 golden；量化边界性质测试 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：RNG KAT（官方参考向量至少各 4 组）、键派生隔离（同 world_seed 不同 purpose 不相关）、`Tick` 单调与 `checked_add` 溢出、单位量化往返、信封 serde 往返、快照写出→读回→hash 一致。
- 边界/失败：非法 tick（超上限）、NaN/Infinity 进权威类型、未知 `schema_version`、payload 长度不符、hash 不符、空 payload、截断文件、`EntityKind` 未知 tag。
- 确定性/golden：`tests/kernel-vectors/` 下的向量文件由生成器写出并在 `--check` 模式下比对；两次运行字节一致；不同调用顺序同键同值。
- 回放/存档：本批无回放；只做快照容器 round-trip（写入→读回→再写→字节一致）。
- 权限/安全：无新增；确认未引入 `tokio`/`reqwest`/`rusqlite`/`rayon`/`tauri`。
- UI/E2E：不改 UI；确认 `just test-e2e` 仍 PASS（回归）。
- 性能（如有）：postcard vs bincode 2 的体积/序列化/反序列化三向对比，1 MB 与 64 MB 两档，记录真实数字。

### 验收命令（从仓库根运行）

```text
just check-generated          # 生成物零 diff
just check-boundaries         # 新模块在规则表内，无越界依赖
just lint                     # fmt + clippy -D warnings + pnpm -r lint
just test                     # 全部 Rust + TS 测试
just kernel-vectors           # 向量可复现（recipe 内置 --check；不要写 `just kernel-vectors --check`，just 会把 --check 当成自己的参数并报 "does not contain recipe --check"）
just test-e2e                 # 桌面 smoke 回归
just verify                   # 以上聚合（已含 kernel-vectors）
```

每项必须记录真实退出码。

### 完成定义

- `CAP-004` 有真实入口（向量文件 + 测试）和证据（双平台同 hash 或明确记录「Linux 未跑」）。
- 无越界依赖，生成物无 diff。
- 变异测试至少 3 处：改坏 RNG 轮数、改坏排序、改坏量化 → 对应断言变红，记录现象。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏。

## 7. 风险与恢复

- 主要风险：① 编码器选择错误导致后续迁移代价巨大；② RNG 实现与规范不符（KAT 通过但键派生错误）；③ `world-math` 引入 `libm` 后仍与平台 libm 混用；④ 新 crate 让 `just check-boundaries` 报未声明模块，导致假红。
- 失败检测：向量 `--check` 失败、干净 clone 上 `just verify` 失败、跨平台 CI（若有远端）失败。
- 回滚步骤：`git revert` 到 `9448c2c`；新增 crate 为独立目录，删除不影响既有代码。
- 备份/数据恢复：本批不写用户数据目录，无存档风险。
- 需要人工确认的门：RNG 算法与编码器一旦冻结即视为 ADR 级决定；若证据不足以二选一，报告并保留两个实现，不做默认猜测。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crates/world-domain`（ID/单位/信封/stage 词汇）、`crates/world-rng`、`crates/world-math`、`crates/world-store`（快照容器）、`tests/kernel-vectors/`、`just kernel-vectors`。
- 下一 job 入口：JOB-0003-world-generation（L0–L6 生成，使用 `world-rng` 派生键与 `world-math` 量化）。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate 五段式写入 verification §7。