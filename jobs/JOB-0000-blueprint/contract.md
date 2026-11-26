# JOB-0000-blueprint 契约

- 状态：completed
- 所有者：架构/开发 agent
- 日期：2026-11-15

## 目标

仅基于旧项目代码和运行配置，为全功能新工程 WorldCreation 选择技术栈，并交付可指导后续实现的架构、目录、契约、验证和批次蓝图。

## 输入约束

- 旧项目路径：`D:\NPC`，只读。
- 不读取或采信旧 README、docs、dev-jobs、memory、交接文档。
- 旧存档、旧 seed 和旧目录结构均不兼容、不迁移。
- 全功能进入目标范围，但实现分批推进。

## 允许创建

- `D:\WorldCreation\README.md`
- `D:\WorldCreation\AGENTS.md`
- `D:\WorldCreation\docs\**`
- `D:\WorldCreation\jobs\JOB-0000-blueprint\**`

## 明确不做

- 不修改 `D:\NPC`。
- 不创建业务代码、依赖清单、lockfile 或虚拟工程骨架。
- 不安装依赖、不启动桌面应用、不运行全量旧测试。
- 不把性能目标写成已实测结果。

## 验收条件

- 技术栈、全功能模块归属、数据写权限、依赖方向明确。
- 目录规则同时可读且可被机器检查。
- 实施计划覆盖全部能力族，并有逐批出口标准。
- 固定 tick、回放、AI 异步提案、快照恢复和训练边界无歧义。
- ADR 包含备选、代价和重新评估信号。
- `docs/dependency-rules.json` 可解析。
- 本 job 的 `verification.md` 区分实测、静态事实、推断和未验证。
