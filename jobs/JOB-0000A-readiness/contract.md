# JOB-0000A-readiness 契约

- 状态：completed
- 所有者：架构/开发 agent
- 日期：2026-11-15
- 依赖：JOB-0000-blueprint

## 目标

审查蓝图是否足以让多个 agent 无歧义地实施全功能新工程；补齐实现契约、能力追踪、UI/安全/未决事项、模板和依赖归属。

## 对应能力

- 全 CAP 的追踪基础设施。
- 不实现任何 CAP。

## 允许修改

```text
D:\WorldCreation\README.md
D:\WorldCreation\AGENTS.md
D:\WorldCreation\docs\**
D:\WorldCreation\jobs\_templates\**
D:\WorldCreation\jobs\JOB-0000A-readiness\**
D:\WorldCreation\jobs\JOB-0001-workspace\contract.md
```

## 明确不做

- 不创建 Rust/TS/Python 业务代码、lockfile、依赖目录。
- 不安装工具、不启动 Tauri、不运行旧项目全量测试。
- 不实现 JOB-0001。
- 不修改旧项目 `D:\NPC`。

## 验收

- `ModelPort` 有独立归属，world-ai/agent-runtime 依赖不再悬空。
- Agent Runtime 自有存储边界明确，不得写 world 表。
- 全功能代码入口有 CAP 追踪：世界引擎、页面、skills/workers、Agent Runtime、训练、存档。
- UI 页面、投影、缓存和 IPC 契约明确。
- 安全能力、不可信输入和高风险审批明确。
- 未决事项有默认、最晚决策点和影响，agent 不得自行猜测。
- 每 job 有可复制模板，JOB-0001 有明确 owned paths 和验收。
- JSON、Markdown 链接、能力 ID 引用通过静态检查。
