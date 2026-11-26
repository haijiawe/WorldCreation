# AGENTS.md — 人与开发 Agent 的共同工作规则

本文件是开发入口。稳定架构见 `docs/01-architecture.md`，目录归属见 `docs/02-directory-rules.md`，具体改动以当前 `jobs/<JOB-ID>/contract.md` 为范围边界。不确定改哪里时先看 `docs/agent-map.md`（自动生成的任务 → 文件索引，改系统/状态/门禁都能直接定位）。

开工前必须按顺序读：

1. `docs/13-world-engine-core-rewrite.md`（当前设计基线与 R0–R7 批次）
2. `docs/14-execution-spec-v2.md`（当前执行规范与 D1/D2/D3 证据包）
3. `docs/05-domain-runtime-contracts.md`
4. `docs/06-feature-matrix.md` 中本批 CAP
5. `docs/07-studio-ui-and-projection.md`（涉及 UI 时）
6. `docs/08-security-capabilities.md`（涉及模型、工具、导入、导出时）
7. `docs/09-open-decisions.md` 中相关 OPEN 项
8. `docs/10-performance-budgets-and-transport.md`（涉及快照、IPC、性能门禁或数值确定性时）
9. 当前 job 的 `contract.md`

设计包原件在 `docs/design/world-engine-20261124/`，只读参照，不修改其中的数字与结论。

## 0. 当前阶段

仓库已是可运行工程：`crates/` 下 **15 个 crate**（含 `world-hydro`）、**49 个出货系统**（R7a 接入 SEIR）、`SchemaVersion` **25**（R8 追加水库存量）、`GeneratorVersion` **4**（R7b 追加宇宙目录）、**196 段 / 3,823 passed / 9 ignored**（2026-11-27 R8 收口后实测，`just verify` exit 0）。2026-11-25 起进入**核心重写**（ADR-0004、`docs/13`），按 R0–R7 分批补齐物理层、数据溯源、语义回放与逐格证据。

重写期间：

- 不得把设计包的 Python P0.4 结果（10 km²、0.735、5 个居民）当成本仓已跑通的结果。
- 不得把 facts-only 系统说成 D2；不得在没有真实数据校准时声称 D3。
- 不得在 `docs/03-implementation-plan.md` 追加新 job；它只保留 JOB-0000–0122 的交付历史。
- `docs/12-material-world-design.md` 的“电网/管网明确不做”**已由 R6 反转**（2026-11-27）：供水网（水源/水厂/管网/用户四段的**账**）已做，落在 `WorldState.water`；**电网、真实流体（管径/压力/节点水头/拓扑）、热量传导仍然不做**。反转的边界写在 `docs/12` §2 表格与 §7 第 1 条，引用前先读那两处，不要概括成“管网做了”。

## 1. 名词必须统一

| 名词 | 含义 | 禁止混用 |
|---|---|---|
| `world` | 一个可持久化、可推进的模拟世界 | 不用 `project` 替代领域状态 |
| `universe` | 多个星球及其 LOD 索引 | 不与当前焦点世界混为一份状态 |
| `being` | 有智慧、可认知和叙事的人物 | 不再新旧混用 `npc` / `being` |
| `creature` | 非智慧生物及个体/种群 | 不继承 `being` 的全部认知字段 |
| `agent` | 产品运行时中做规划的自主执行体 | 不表示写代码的助手 |
| `dev-agent` | 修改本仓库的开发 Agent | 不进入产品运行时目录 |
| `proposal` | AI 或规则提出但尚未裁决的意图 | 不能直接当世界事实 |
| `command` | 已验证、可改变世界状态的输入 | 与 UI 点击事件区分 |
| `event` | 已提交的世界事实 | 不能被后续消费者改写 |

## 2. 每批工作的固定顺序

1. 阅读本文件、领域运行时契约、能力矩阵、目录规则、相关安全/UI 文档和当前 job 的 `contract.md`。
2. 确认本批允许修改的路径、明确不改的路径、对应 `CAP-*`、设计格（`S<尺度>/<E系统>`）与目标 D 级、验收命令和回滚方式。
3. 先补能区分正确与错误的测试或基线，再改实现。
4. 只修改本批拥有的文件；发现越界依赖时停止并更新设计，不顺手扩大范围。
5. 运行契约中列出的检查，保留命令、退出码和关键输出。
6. 在 `verification.md` 分别记录：已实测、推断、未验证、偏差、剩余风险。
7. 未通过检查不得关闭 job；不得改弱断言、删除失败分支或用固定假结果换绿灯。

并发 job 不得拥有同一文件。契约生成物只有一个来源，禁止手改生成结果。

**设计格与 D 级**：只登记 CAP 不登记设计格，不允许开工。D1 只表示“已设计”；D2 要有代码、参数、失败路径与测试；D3 还要有真实数据（或明确参照）、校准记录与回放证据。只有字段、卡片、UI、单测或“旧项目有类似代码”，都不能升级。

### 可逆细节与不可逆决定

- 可逆实现细节（如类型生成器具体选择、内部命名、局部数据结构）可在 job 中决定并记录，不要为每个小选择写 ADR。
- 不可逆边界（栈、状态写者、tick/RNG 语义、快照格式、权限模型、外部协议）不得由单个 job 自行改动。
- 未决事项必须查 `docs/09-open-decisions.md`：有默认按默认，无默认或会改变不可逆边界时停止并取得决策。
- 不得把 OPEN 项的默认值写成“用户已确认”。

## 3. 不可破坏的架构红线

### 3.1 确定性与状态

- `world-domain` 不依赖 IO、网络、UI、Tokio、Tauri 或数据库。
- `world-sim` 是唯一世界状态写入方；其他模块只能提交 command/proposal。
- tick 使用整数逻辑时间。墙钟只驱动“该跑多少 tick”，绝不直接成为世界时间。
- 同一构建、同一初始快照、同一 command/proposal 输入日志必须得到同一快照哈希。
- 禁止全局顺序 RNG、裸系统随机数、`HashMap` 遍历顺序影响结果、无说明的浮点误差进入裁决。
- 禁止跳过 tick 来追赶墙钟。性能不足时落后并报告 backpressure，不暗中改变历史。
- 并行系统只能写自己的 change buffer；提交顺序必须显式且稳定。
- 快照与投影的编码格式以 `docs/10-performance-budgets-and-transport.md` 为准，属于不可逆边界，单个 job 不得自行更换。
- 领域代码不得调用依赖平台 libm 的超越函数（`sin`/`cos`/`exp`/`ln`/`pow`）；需要时走统一的确定性数学模块。
- 新增物理量必须有显式单位；抽象份额（如 `cell_area_m2 = None`）不得与 m³ 相加。水量换算走 `world-domain` 的唯一换算函数，不在系统里各写一份。
- 新增数据必须带 `Provenance`（REAL / SEEDED / HYBRID、权威、来源、种子、分辨率、版本）。只有 REAL 可以写“实测/校准”；SEEDED 必须写清相对哪个真实参照校准。权威顺序：实测/官方统计 > 作者设定 > 模拟 > 程序化补值。

### 3.2 AI

- 所有模型调用只经 `model-client` 的 ModelPort；业务模块不得各自实现 HTTP 客户端。
- 同步 tick 永不等待 LLM。
- LLM 只能生成带 schema 的 proposal；`world-sim` 校验上下文、预算、不变量后才可落地。
- 被接受的 proposal 和生成结果必须作为输入事实持久化。回放不得重新请求模型。
- 模型不可用必须产生显式状态和确定性降级，不得静默冒充 AI 成功。
- 所有队列必须有容量、超时、取消、过期和幂等规则。

### 3.3 Agent

- `world-ai`、`agent-runtime`、`tools/dev-agent` 是三套职责，不能互相导入业务实现。
- Agent Runtime 使用自己的 `agent.sqlite`/run 存储，不能打开或写 world 表。
- Agent 工具只获得显式 capability；文件、网络、世界写入默认拒绝。
- 高风险动作和 prompt 注入不得绕过审批；模型声称“已批准”无效。

### 3.4 UI 与系统边界

- React 只持有页面状态和世界只读投影；Zustand 不得持久化完整世界。
- UI 只能依赖生成的 TypeScript 契约，不直接访问 SQLite、文件系统、模型进程或 Rust 内部类型。
- Tauri 层只做组合、权限和适配，不复制领域规则。
- Python 训练工具只读经过授权的数据导出，不连接运行中世界的写库。
- 第三方 sidecar 默认仅监听 loopback；不得为方便调试改成 `0.0.0.0`。

## 4. 目录纪律

- 禁止新增 `utils/`、`common/`、`misc/`、无明确所有者的 `shared/` 杂物目录。
- 禁止跨 crate 使用相对路径绕过公开 API。
- 禁止 UI 反向导入 Rust 源码、训练脚本导入桌面宿主、领域层导入适配器。
- 新文件按职责命名，不按“最终版”“新版”“临时”命名。
- 大文件先按职责拆分，不以行数机械切碎；超过 600 行的新实现必须在 job 中说明内聚理由。
- 单元测试靠近模块，跨模块测试放 `tests/`，不得再形成一个无归属的超级测试堆。

机器可读依赖方向见 `docs/dependency-rules.json`。修改目录或依赖时必须同步修改该文件和边界检查。

### 4.1 本机跑门禁前必须设 `TMP`/`TEMP`

2026-11-27 实测：这台机器上 **`%TEMP%` 下编译出的可执行文件跑不起来**（退出码 101，不写文件），而 `%LOCALAPPDATA%`、`%USERPROFILE%` 与仓库目录下都正常。同一份源码、同一条 `rustc` 命令，只改输出目录就能复现：

```text
TEMP:              exit=101  wrote=False
LOCALAPPDATA\Temp: exit=101  wrote=False
LOCALAPPDATA:      exit=0    wrote=True
USERPROFILE:       exit=0    wrote=True
```

后果是**一堆与代码无关的假红**：`model-client` 的 `sidecar_spawn`（4 条用 `std::env::temp_dir()` 建 scratch 再 spawn）、全部 doctest（在 `%TEMP%\rustdoctest*` 里编译并执行）。

跑门禁前先指到可执行目录：

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null
```

设了之后 `just verify` 全绿（196 段 / 3,823 passed）；不设会看到 `sidecar_spawn` 4 failed + doctest 2 failed，而**这两处都不是代码问题**。根因未定位（最可能是安全软件策略），但现象与规避手段是确定的。

## 5. 文档纪律

- ADR 记录难以回退的决定，一页一个决定，包含代价与重新评估信号。
- job 记录具体改动；架构文档只保留稳定事实，不写流水账。
- 一个规则只能有一个权威来源，其余位置引用，不复制多份后手工同步。
- 不读旧项目的历史设计文档作为新架构依据；旧代码可以只读核对行为。
- 文档中的目标、推断、实测必须分开写。未运行就是未运行。
- 新能力先登记 `CAP-*` 与设计格（`S<尺度>/<E系统>`），实现后回填真实证据；禁止实现矩阵外功能。
- job 开工使用 `jobs/_templates/contract.md`，收口使用 `_templates/verification.md`。
- **批次目录命名**：`JOB-0000`–`JOB-0131` 是历史，保留原样不动（`docs/03` 也只引用它们）。**新批次不再用 `JOB-` 前缀**，直接用可读的名字，例如 `jobs/r2-144-grid-audit/`、`jobs/perf-baseline-w0-w1-w2/`——编号对读的人没有信息量，名字有。
- `docs/03-implementation-plan.md` 只保留 JOB-0000–0122 的交付历史；新批次写进 `docs/13` 的 R 表与各自 `jobs/`，不再追加流水账。
- **注释语言**：代码注释、文档正文、job 记录、门禁输出一律中文。改到某个文件时**顺手**把其中的英文注释改成中文——不必专门去找，但碰到就别放过；同一段里已有的英文注释也不留半英文半中文。专有名词（crate 名、API 名、类型名、命令名）保留原文。


## 6. 完成定义

一个批次只有同时满足以下条件才算完成：

- 契约内功能通过真实入口验证，而不只是静态检查。
- 能力矩阵中对应 `CAP-*` 与设计格已登记实际证据，且 D 级有依据（D1/D2/D3 不得越级）。
- 边界、格式、lint、类型和单元测试通过。
- 涉及模拟时通过 golden/replay；涉及存档时通过 round-trip、故障恢复和版本迁移测试。
- 涉及 AI 时覆盖离线、超时、取消、结构化坏输出、重复提交和回放。
- 涉及 UI 时到达目标页面并验证交互；构建成功不等于交互成功。
- 性能声明有场景、机器、输入规模、预热、重复次数和原始结果。
- 声称 D3 时，证据包同时包含代码、真实数据（或明确参照）、校准记录、回放；缺一降回 D2/D1。
- `verification.md` 完整，且无未说明的范围偏差。
