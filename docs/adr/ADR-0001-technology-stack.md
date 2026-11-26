# ADR-0001：Rust 核心 + Tauri 桌面 + React UI

- 状态：Accepted（蓝图决定）
- 日期：2026-11-15
- 范围：新工程全部桌面与模拟能力；不包含训练语言决定

## 背景

新工程需要高实体规模、长时间运行、精确回放、本地模型、复杂桌面 UI，并且要让多个开发 agent 能在不共享隐式状态的情况下并行工作。旧工程不迁移存档和旧 seed，因此可以选择新的核心表示与宿主协议。

## 决定

1. Rust 作为世界生成、模拟、存储、应用 API、运行时 AI 和 Agent Runtime 的主语言。
2. Tauri 2 作为桌面宿主，Rust 负责后端和系统能力。
3. React + TypeScript + Vite 作为 Studio UI；浏览器平台只承担展示与交互。
4. 使用 Cargo workspace + pnpm workspace，仓库按部署单元和领域模块划分，不按语言建立杂物层。
5. 采用模块化单体，不引入微服务、消息队列集群或独立数据库服务。

## 为什么不是其他方案

| 方案 | 不选原因 | 何时反而合理 |
|---|---|---|
| 全 TypeScript + Electron | 可以继续做，但核心并发、内存布局和单一后端所有权不如新 Rust 边界直接；Electron 也不解决模拟在 renderer 的问题 | 不重写核心，只做渐进优化 |
| Rust 核心 + Electron | 保留现有 Electron 能力更省事，但仍要治理 Node/Electron ABI、额外进程和包体 | 必须复用大量 Electron 专有模块 |
| C++ 核心 + Tauri | 同时维护 Rust 宿主与 C++ 核心，增加 FFI、构建和内存安全纪律，agent 协作面更差 | 已有成熟高质量 C++ 模拟库必须复用 |
| Unity/Unreal | 本项目主要是数据密集型世界模拟、文本 AI 与复杂工具 UI，不是以实时 3D 游戏场景为中心 | 产品目标转为高保真 3D 实时交互 |
| Go/Java/C# 核心 | 能完成，但又引入一套与 Tauri 不同的运行时和服务边界 | 团队已有对应成熟技术资产 |

## 代价

- 领域规则需要重新实现和验证，不能按 TS 文件直译。
- Rust 学习、编译时间和所有权设计会增加早期成本。
- Tauri 使用系统 WebView；必须验证目标 Windows WebView2 的 UI、视频/图形和自动化兼容性。
- Electron 的 safeStorage、Node API、原生 addon 和进程行为不会自动等价迁移。
- Tauri 不会自动加速模拟；加速来自独立核心、数据布局、减少传输和可测并行。

## 退出与重估信号

出现以下任一情况时，可以只替换桌面壳为 Electron，而不改变 Rust 领域核心：

- 关键 UI 在目标 WebView 上无法达到兼容要求，且 workaround 超过一个独立批次。
- 必需系统能力无法通过安全、可维护的 Rust/Tauri 插件实现。
- 实测 Tauri IPC 在契约化分页/增量投影后仍成为主要瓶颈。
- 发布和自动更新链路无法满足目标平台要求。

重估必须写新的 ADR，并保留 `world-domain/world-sim` 不变。
