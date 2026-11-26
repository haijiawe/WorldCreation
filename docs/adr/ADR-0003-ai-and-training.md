# ADR-0003：Sidecar 推理、异步提案与独立训练工具

- 状态：Accepted（蓝图决定）
- 日期：2026-11-15
- 范围：世界 AI、Agent Runtime、模型服务、训练和开发 agent

## 决定

1. 文本模型协议集中在 `crates/model-client` 的 Rust `ModelPort`，支持 complete、stream、cancel、usage 和结构化错误。
2. `world-ai` 与 `agent-runtime` 都依赖 `model-client`，但各自拥有业务上下文、队列和存储，不共享会话或可变世界状态。
3. 默认实现连接本机 llama-server sidecar；sidecar 负责上游 llama.cpp 的生命周期、健康检查、日志和崩溃重启。
4. 不维护自定义 C++ N-API 推理 addon。上游 C++ 是第三方实现细节，不是本项目的第四个业务语言层。
5. 世界 tick 不等待模型。模型只返回 schema 约束 proposal，由模拟层在后续 tick 边界裁决；回放使用已保存的 proposal。
6. `world-ai` 负责 being/世界的认知与叙事增强；`agent-runtime` 负责规划、技能、工具、MCP、审批和 trace。两者共享 ModelPort，但不共享隐式会话或可写世界状态。
7. `tools/dev-agent` 只承载开发自动化；它不是产品 Agent Runtime，也不能绕过仓库依赖规则。
8. Python + uv 用于训练、LoRA、评估和离线数据处理。训练通过版本化数据集导入/导出，不直接写世界数据库。

## 官方能力依据

Tauri 官方说明其由 Rust 后端和系统 WebView 构成，并可接入任意编译为 HTML/JS/CSS 的前端。

llama.cpp server 官方文档列出 OpenAI 兼容路由、SSE 流式、parallel decoding、continuous batching、JSON Schema 和 grammar 约束。这里的选型利用的是这些协议能力，不引用未经本机验证的性能数字。

## 代价

- 本机 HTTP 和序列化有开销；但相对模型 token 生成是否显著必须实测。
- sidecar 仍需处理二进制分发、GPU 变体、端口、模型路径和进程退出。
- 某些 tokenize、KV cache、定制采样或训练接口可能需要额外协议，不能假定所有旧 addon 能力天然等价。
- Python 增加一套工具链，因此严格限制在训练/数据边界，避免蔓延到运行时。

## 重估信号

只有在以下条件同时满足时才评审原生推理绑定：

- 同一硬件、模型、上下文和并发下，测量证明 transport 是主要瓶颈，而不是 token 生成或序列化提示词。
- llama-server 已支持的流式、取消、并发、结构化输出仍不能满足明确产品需求。
- 原生绑定能减少的成本大于 ABI、崩溃隔离、打包和退出管理的长期成本。
