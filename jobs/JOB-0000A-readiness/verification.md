# JOB-0000A-readiness 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed** |

- 状态：completed
- 日期：2026-11-15
- 结论：原蓝图足以表达方向，但不足以让多个 agent 无歧义开工。本轮已补齐实现级契约、全功能追踪、UI/安全/未决事项和 job 模板；仍未创建或运行任何业务代码。

## 1. 新增交付

| 文件 | 解决的问题 |
|---|---|
| `docs/05-domain-runtime-contracts.md` | ID、单位、WorldState、System/stage、tick/RNG、command/proposal/event、ModelPort、快照/回放的具体语义 |
| `docs/06-feature-matrix.md` | 95 个 CAP、目标归属、job、验收；旧代码入口覆盖审计 |
| `docs/07-studio-ui-and-projection.md` | 页面路由、投影协议、缓存、E2E、UI 性能 |
| `docs/08-security-capabilities.md` | 能力权限、不可信输入、工具审批、密钥和审计 |
| `docs/09-open-decisions.md` | 18 个未决项及默认、最晚决策点、影响 |
| `jobs/_templates/contract.md` | 开工契约，含 owned paths、行为提取、验收、回滚 |
| `jobs/_templates/verification.md` | 收口证据、偏差、未验证、性能和风险 |
| `jobs/JOB-0001-workspace/contract.md` | 最小工作区的明确范围、禁止项和验收 |
| `jobs/JOB-0000A-readiness/` | 本次审查契约与验证 |

## 2. 更新的稳定文档

- `README.md`：阅读顺序、当前状态、模型协议层、JOB-0001 状态。
- `AGENTS.md`：开工前必读、可逆/不可逆决定、ModelPort、Agent 自有数据库、CAP 追踪。
- `docs/01-architecture.md`：新增 `model-client`，修正依赖图、Agent 存储和模块 ID。
- `docs/02-directory-rules.md`：新增 `model-client`、模板目录、模块 ID 和依赖规则。
- `docs/03-implementation-plan.md`：加入 readiness gate、CAP 入口、JOB-0001 正式契约。
- `docs/04-contracts-and-verification.md`：ModelPort 契约和 UI 生成器 spike。
- `docs/adr/ADR-0003-ai-and-training.md`：模型协议独立 crate、Agent 独立存储。
- `docs/dependency-rules.json`：15 个模块、数据库所有权、model-client 边和 Agent 表隔离。

## 3. 发现并修复的缺口

| 缺口 | 原先风险 | 修复 |
|---|---|---|
| `ModelPort` 无明确归属 | world-ai 和 agent-runtime 都需要但互不依赖 | 新增 `crates/model-client`，两者只依赖该协议 |
| Agent Runtime 存储边界含糊 | 可能打开 world 表，破坏单一写者 | 明确自有 `agent.sqlite` 和禁写 world 表 |
| 只有原则，无类型/tick/快照细节 | 每个 agent 会自造 ID、时间、提交和回放语义 | 新增 05 号实现契约 |
| 没有全功能验收追踪 | “全功能”无法判断是否漏项 | 新增 95 个 CAP 和旧代码入口覆盖附录 |
| UI/投影契约缺失 | 容易回到全量 Zustand/全量 IPC | 新增 07 号页面、query/delta、缓存和 E2E 设计 |
| 安全权限缺失 | 模型/导入/工具可能越权 | 新增 08 号 capability、审批和 prompt injection 边界 |
| 未决事项无语义 | agent 会自行猜平台、模型、许可证 | 新增 09 号默认、决策点和 owner gate |
| 旧 job 无标准行为提取 | 容易照着旧代码抄或漏掉边界 | 模板新增“来源证据/行为/新规则/测试”表 |
| `factionWar` 事件 payload 未点名 | 静态覆盖检查失败 | 加入引擎覆盖附录 |
| `capabilities` / `satisfaction` 路由漏项 | 用户可见能力没有归属 | 新增 CAP-118/119 |
| 世界树分叉、聚落实体、图像/TTS 漏项 | 重要功能藏在 feature helper 中 | 新增 CAP-007/048/096/097 |
| 旧 C++ 推理路径归属模糊 | 可能重新引入 N-API addon | 明确由 CAP-110/112 承接，代码路径列非目标 |
| 旧兼容与内嵌推理条目 | 和“旧档不要、sidecar 优先”冲突 | 删除 CAP-006/CAP-113 |

## 4. 实际执行的静态检查

| 检查 | 结果 |
|---|---|
| `dependency-rules.json` JSON 解析与依赖引用 | PASS，15 模块 |
| 依赖图环检查 | PASS，无环 |
| 模块 ID 在架构/目录文档中存在 | PASS，15/15 |
| Markdown 本地链接 | PASS，16 个链接 |
| CAP 定义唯一性 | PASS，95 个 CAP，无重复 |
| 旧引擎文件覆盖 | PASS，117 个 `.ts` 功能文件全部在矩阵点名 |
| 页面/feature 顶层目录覆盖 | PASS，9 页面、16 feature 组 |
| skills 目录、workers、IPC、Agent routers、C++ 源 | PASS，10/9/13/26/4 |
| 工作区文件类型 | PASS，只有 Markdown 和 JSON；无代码、依赖或 lockfile |
| 蓝图规模 | 检查时 21 个 Markdown + 1 个 JSON，共 2,576 行；本记录为新增第 22 个 Markdown |

检查命令使用 Python 只读脚本和 Grep/Glob；没有安装依赖、没有启动应用、没有运行领域测试。

## 5. 未验证

- Tauri 2 最小壳、WebView2、`tauri-specta` v2 生成器和 Windows 打包尚未运行。
- 文档中的 C1/C2/C3 性能目标仍是目标，不是实测。
- 95 个 CAP 只完成“有归属、有验收摘要”，没有逐函数行为提取；这必须由每个领域 job 的 contract 继续完成。
- UI 视觉、默认模型、天文许可证、安全实现等仍是 OPEN 项。
- 未实现/未审计正式边界检查器；JOB-0001 必须先交付它。

## 6. 可开工判断

可以开工的部分：

- **JOB-0001 workspace**：范围、路径、技术 spike、命令和回滚已明确。
- JOB-0002 之后的基础类型/tick/RNG/快照可实现，但需先完成 JOB-0001 的契约生成与边界工具。

尚不能直接开工的部分：

- 单个领域大 job 若没有先补“行为提取表”、CAP 子集、golden 与 failure fixtures，不算 ready。
- OPEN-05/06/07/10/11/12/14 在对应 job 前需要确认或采用保守默认；不能由 agent 写成已确认。

## 7. 阻塞与交接

- blocker：无。
- unblock_condition：无。
- resume_trigger：用户明确说“开始 JOB-0001”。
- owner_gate：安装工具链、创建代码和启动桌面应用前由用户发起。
- 下一入口：`jobs/JOB-0001-workspace/contract.md`。
