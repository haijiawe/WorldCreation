# 契约与验证蓝图

详细的基础类型、System、tick、proposal、快照和回放语义见 `05-domain-runtime-contracts.md`；UI 投影见 `07-studio-ui-and-projection.md`；安全/工具权限见 `08-security-capabilities.md`。本文件定义横切契约和验证方法。

## 1. 契约分层

| 契约 | 权威来源 | 消费方 | 变更规则 |
|---|---|---|---|
| 领域值对象/不变量 | `world-domain` | 所有 Rust 领域 crate | 编译 + 性质测试 |
| command/proposal/event | Rust DTO | app-api、AI、Agent、回放 | 版本化 + golden |
| UI DTO/client | Rust DTO 经 tauri-specta/选定生成器产出的 TS | React | 只能生成，禁止手改 |
| snapshot | 版本化 Rust persistence DTO | world-store、回放 | 迁移 + round-trip + hash |
| ModelPort | `model-client` | world-ai、agent-runtime、app-api | 兼容性测试 + 崩溃/取消 |
| 数据集/模型制品 | versioned manifest | Python 训练、模型登记 | 来源 hash + 评估报告 |
| sidecar health/config | versioned config schema | Tauri host、llama-server | 真实进程验收 |

公共契约不依赖 Tauri/React，保证换壳时核心不变。

## 2. 最小公共 Envelope（示意，不是已实现代码）

```json
{
  "schema_version": 2,
  "world_id": "world_01...",
  "command_id": "cmd_01...",
  "expected_revision": 42,
  "issued_at_tick": 100,
  "kind": "set_simulation_speed",
  "payload": {
    "ticks_per_second": 10
  }
}
```

```json
{
  "schema_version": 2,
  "proposal_id": "prp_01...",
  "world_id": "world_01...",
  "subject_id": "being_01...",
  "base_tick": 100,
  "expires_at_tick": 104,
  "context_hash": "blake3:...",
  "kind": "being.pivot",
  "payload": {}
}
```

约束：

- `command_id/proposal_id` 用于幂等，不用模型生成文本作为身份。
- `expected_revision` 防止 UI/Agent 基于过期状态覆盖新状态。
- AI proposal 在 tick 边界验证 `context_hash`；回放直接注入已接受 proposal。
- 所有时间字段使用整数 tick；墙钟时间只用于日志和模型耗时。
- `payload` 由 `kind` 对应的严格 schema 校验，未知字段默认拒绝，除非契约明确允许扩展。

## 3. 事件、错误与操作

- event envelope 至少包含 `event_id/world_id/tick/sequence/kind/payload/schema_version`。
- 同一 tick 的 sequence 唯一且稳定；事件顺序不能依赖异步任务完成顺序。
- 长任务统一 `operation_id`：`queued/running/succeeded/failed/cancelled`，并支持取消与崩溃恢复。
- 错误 code 稳定且可机器判断；message 只用于展示，不能成为业务分支依据。
- 保存成功使用独立 `SaveCommitted` 结果，包含 snapshot hash 和 revision；普通 command accepted 不代表已落盘。

## 4. Golden：什么必须冻结

### 4.1 生成器

- 每类世界原型的 canonical JSON、seed 派生向量、LOD bytes/hash。
- 极端环境、无文明、非法输入、边界日期、食物网/栖息地、科技资源映射。
- 并行/顺序、不同 chunk size、取消重入的结果一致。

### 4.2 模拟

- 固定初始快照 + command/proposal 输入段 + 每 N tick 的 state hash。
- 系统 stage/cadence、change buffer 排序、不同速度档、暂停恢复、backpressure。
- AI 离线/超时/stale/重复、LOD 切换、保存后恢复继续跑。

### 4.3 命理与历法

- 权威测试向量、时区/闰月/节气/日期边界、天文精度。
- 计算结果与 LLM 解释分开冻结；解释文本不是数值算法的判据。

### 4.4 金样更新纪律

- 金样不是 `cargo test -- --update-golden` 后无说明提交。
- 更新必须列出语义变化、影响范围、系统/生成器版本变化和人工审阅 diff。
- 不允许用“新实现输出”直接覆盖“旧实现未知是否正确的输出”。

## 5. 测试金字塔

| 层级 | 验证什么 | 不能替代什么 |
|---|---|---|
| Rust unit/property | 纯算法、不变量、序列化、随机向量 | 真实跨模块链路 |
| crate contract | 端口、错误、迁移、系统 reads/writes | UI 和真实 sidecar |
| replay/golden | 确定性、跨版本、跨速度、并行一致 | 性能和交互 |
| Studio component | 页面状态、投影渲染、可访问性 | Rust 规则 |
| Studio E2E | 真实窗口、命令、保存、加载、取消 | 高规模性能 |
| sidecar integration | 流式、取消、模型切换、崩溃重启 | token 质量与全场景成本 |
| fault injection | 快照/DB/进程各阶段恢复 | 正常路径功能覆盖 |
| benchmark | 明确场景的耗时、内存、字节和趋势 | 功能正确性 |

## 6. 反假绿要求

1. 每个关键探针都要做变异测试：故意破坏 RNG、排序、版本检查、提案过期、快照指针等，确认对应测试各自变红。
2. 断言必须针对故障的真实特征。例如不能只用“文件存在”证明保存成功，也不能只用“返回 200”证明 proposal 已落地。
3. 测量性能时必须确认被测路径真的执行：记录实体数、实际 tick 数、系统调用计数和派发地板，避免测到空转。
4. 被验证路径不能自己提供唯一成功证据；结果要由独立 golden、hash、下游状态或真实接口核对。
5. 不以注释、类型存在、构建通过或截图代替行为验收。

## 7. 性能测量协议

### 场景

- **C1：**10,000 轻量 being + 100 高细节 being，记录每系统耗时、tick P50/P95/P99、分配与 RSS。
- **C2：**100,000 星球 L0，记录生成吞吐、消息字节、索引内存、UI 响应；1,000,000 做压力测试。
- **C3：**72 小时长稳，记录 RSS、句柄、队列、缓存、事件/日志体积和保存耗时。
- **A1：**固定模型/上下文/并发，拆分 transport、prompt processing、generation、schema validation 和排队耗时。
- **S1：**大快照保存，拆分 freeze/copy、serialize、write、fsync、rename、DB commit。

### 口径

- 固定参考机器、release profile、seed、输入规模、线程数和模型版本。
- 先预热，再多轮；保留原始结果和分布，不只挑最小值。
- 同场景比较同步/并行、JSON/binary、全量/delta；优化不得改变 snapshot hash。JSON 与二进制的对比基准固定在 JOB-0002 出口交付（见 `10-performance-budgets-and-transport.md` §2），结果写入该 job 的 verification；JOB-0004 之后不再以“先 JSON 后改二进制”为默认路径。
- 绝对耗时门禁只在固定环境；共享 CI 做正确性，不用易抖动阈值制造假红。
- 报告中明确区分常驻内存、分配峰值、序列化缓冲和磁盘体积。

## 8. 故障注入矩阵

| 故障点 | 期望 |
|---|---|
| snapshot 临时文件写入中断 | 当前提交指针不变，可恢复旧快照 |
| rename 前/后中断 | checksum 检测半状态；不会混用新指针与旧对象 |
| SQLite commit 前/后中断 | 保存确认与真实提交一致；孤儿对象可安全清理 |
| AI 超时/离线/坏 JSON/重复 ID | tick 继续，错误可见，proposal 不重复落地 |
| sidecar 崩溃 | pending 请求有终态，监督器按策略重启，世界不崩 |
| Agent 工具越权 | 默认拒绝并记录审批/拒绝原因 |
| 训练进程崩溃/磁盘满 | 不影响在线世界，训练 run 可恢复或明确失败 |
| UI 关闭 | 后台会话按用户语义继续或显式停止，不由组件卸载隐式决定 |
| Windows 目标文件被占用（`SHARING_VIOLATION`） | 保存失败可重试且有明确错误码，不产生“成功但没写” |
| Windows 跨卷保存 / 长路径 / OneDrive 目录 | 明确拒绝或显式复制并告警，不静默降级 |
| Defender 扫描导致写入暂停数秒 | 保存可后台、可取消、进度可见，tick 不受阻 |

前三条（快照写一半 / rename 前 / 指针提交前）自 JOB-0004 起由 `tests/fault-injection` 用**真实 `Stop-Process -Force` 杀活进程**覆盖，`just test-fault-injection` 是其入口。它刻意把验证放在一个新进程里重开索引与快照，因为同进程内的 mocks 无法证明「崩溃后磁盘上仍是一个可解释的状态」。它的诚实边界写在 `tests/fault-injection/README.md`：**不证明掉电持久性**（杀进程不是撕裂盘写），也**不证明**窗口 1 的临时文件是撕裂字节流（写入未完成时文件通常已是完整尺寸）。

## 9. CI 与命令契约

JOB-0001 后应提供统一命令（具体实现以 `justfile` 为准）：

```text
just setup-check        # 工具链和路径检查，不隐式安装
just generate           # 生成 TS 契约
just check-generated    # 重新生成并检查无 diff
just check-boundaries   # 依赖和目录适应度
just check-assets       # 内容数据包：清单形状、逐文件 sha256/bytes、files[] 完整性、templates/+rules/ 禁浮点
just kernel-vectors     # 跨 crate 确定性基线（等价于生成器的 --check；不要写 `just kernel-vectors --check`）
just kernel-vectors-update  # 有意重写金样，必须人工审阅 diff
just world-golden       # 世界生成输出金样：11 archetype × 3 seed 的 WorldOutput 字节
just world-golden-update   # 有意重写世界金样；内容包变更后必须审 diff 并说明
just new-system         # 在领域 crate 里生成 system 骨架
just lint               # Rust（fmt + clippy -D warnings）、TS（tsc --noEmit + pnpm lint）
                        #   与 Python（ruff check --select E4,E7,E9,F，见 §9.1 末条）
just lint-python        # 单独的 Python 静态检查（与 lint 里跑的是同一条命令）
just test               # 单元/契约/组件测试，单进程或受控并发
just test-e2e           # 真实 Studio 入口；二进制比源码旧时 exit 4（stale-artifact）
just test-e2e-rebuild   # 用 Tauri CLI 重建 debug 宿主再跑上面那条
just test-replay        # 确定性回放门禁：session 库路径 + worldctl 无头路径两条独立入口
just test-fault-injection   # S1 三个崩溃窗口，真实 Stop-Process -Force；Windows only，不进 verify
just test-model-e2e     # 真实 llama-server sidecar：schema 约束补全 + 空补全判定；缺二进制/GGUF 时 exit 3，不进 verify
just bench              # 固定场景，不把结果当功能测试（JOB-0004 交付前不存在，缺命令即视为未实现）
just verify-fast        # 编辑循环：setup-check + 生成物/仓库地图/文档状态/边界/资产 + fmt + cargo check
                        #   不跑全量测试、clippy、前端/Python 套件；不是收口门禁
just verify             # 普通提交必需门禁汇总 = setup-check + check-generated + check-repo-map
                        #   + check-doc-status + check-boundaries + check-assets
                        #   + kernel-vectors + world-golden + lint + test
```

**批次收口的完整门禁不是 `verify`**，而是 `just verify` + `just test-replay` + `just test-fault-injection`（Windows）+ `just test-e2e`。`verify` 刻意保持无副作用、可脱离桌面会话运行，所以杀进程与起真实窗口的两条留在外面；`verification.md` 必须逐条贴这四条的输出，缺一条就不能声明完成。`just verify-fast` 只用于编辑循环，不能拿来代替上述任何一条。

需要真实模型的批次（JOB-0005 起）在这四条之外再加 `just test-model-e2e`。它**不把「没有模型」当成通过**：二进制或 GGUF 缺失时打印 `MODEL E2E: SKIPPED … exit=3` 并返回 3，与「跑了但断言失败」的 1、「缺产物」的 2 明确区分。这一条与 `cargo test --all-targets` 的分工是：单测里那些需要真端点的用例是 `#[ignore]`（普通跑不计入），显式跑又缺变量时 `process::exit(3)`——两者都不允许把「什么都没验证」显示成绿色。

要求：

- 命令从仓库根执行，输出真实退出码；不能用管道末端退出码掩盖失败。**尤其注意**：`justfile` 用 `set shell := ["pwsh","-NoProfile","-Command"]`，而 `pwsh -Command` 会把原生命令的失败折叠成退出码 1，因此转发脚本的 recipe 必须写成 `pwsh -NoProfile -File …; exit $LASTEXITCODE`，否则脚本精心区分的 2/3/4 会被压成 1（`test-e2e` 曾因此把 stale-artifact 报成普通失败；`test-fault-injection` 的 0/1/2 同理）。
- `verify` 里每一条都必须能独立失败并指出原因；`check-assets` 与 `check-boundaries` 分离，是为了让「内容数据坏了」和「依赖越界了」不被混成同一条红。
- 测试并发和性能测量分开，性能探针判红前必须单进程复跑。
- `verify` 不包含需要 GPU/大模型的测试；这些有独立显式命令和条件标记。
- 失败时修复实现或有契约证据的错误预期，不放宽断言。

### 9.1 边界扫描能证明什么、不能证明什么

`just check-boundaries`（`tools` 下的 `boundary-check`）是**文本近似**检查：它逐文件读源码，用词表与路径规则匹配 IO 名称、crate 依赖边、UI 对世界状态的写入、数据库表归属。

**它能证明的**：没有明显的越界——`io_free: true` 的 8 个模块里没有出现 `std::fs` / `std::net` / `SystemTime` / `env::var` 这类字面量；没有出现 `docs/dependency-rules.json` 未声明的依赖边；UI 里没有直接写世界状态；确定性红线词（`SystemTime`、随机源直用等）没有命中。当前基线：`modules=26 packages=23 dependency_edges=49 violations=0`，`io-free` 236 个 `.rs` 0 命中，`ui-world-state-writes` 59 文件 0 命中，`database_ownership` 0 `forbidden_tables`。

**它不能证明的**（工具自己会印这四条，但过去只出现在命令输出里，很容易被误读成「绿灯 = 架构正确」）：

- **别名导入**：`use std::fs as f; f::read(..)`；
- **词表改名再导出**：针被 `pub use` 成另一个名字后使用；
- **宏展开出 IO**：宏体里藏 `fs::read`；
- **运行期拼路径**：`format!` 拼出 `world.sqlite` 再打开。

另外它默认**排除**注释、字符串/字符字面量与 `include!` / `include_str!` / `include_bytes!` 行——把 IO 名字放进字符串不会触发（这是刻意设计，否则反例测试会自己撞线）。

`deterministic_scan` 的 `io_allow` 条目同理：每一条都必须是**评审过的例外**，必须带 repo 相对路径、理由与 `max_sites` 上限；空转的条目（什么都没豁免）算违规，没有理由算违规，超上限算违规。

**所以：边界绿是必要条件，不是证明。** 对行为敏感的护栏是四条硬门禁——整仓 `cargo test --workspace --all-targets`、`just kernel-vectors`（RNG/math/id/快照字节）、`just world-golden`（世界生成输出字节）、`just test-population`（四条臂，旧两臂 `state_hash` 必须逐位不变）。一条依赖被偷偷加进来、一次状态布局被悄悄改动，会在这四条里见红，但不一定让边界扫描见红。反过来，边界扫描变红通常意味着依赖表本身要更新：新 crate 或新依赖边必须**先**写进 `docs/dependency-rules.json`（带 rationale），不允许「先加代码再补表」。

**Python 侧的门禁范围（有意收窄）**：`just lint` 现在也跑 `python -m ruff check
services/training --select E4,E7,E9,F`。选这四组是因为它们只报**正确性**问题
（未使用/未定义的名字、真语法错误）；`ruff` 默认规则集在本仓会报 **63 条**、
`ruff format --check` 会说 **28 个文件需要重排**，全都在既有代码里。一条生下来就是
红的门禁只会训练人忽略它，所以**故意不启用**，要放宽只能与「一次性修完整棵树」同
一次改动里做。

这意味着两件事：
1. Python 侧**没有**类型检查（没启用 mypy），也没有格式门禁——评审要自己看。
2. 这条门禁只覆盖 `services/training/`。`jobs/*/evidence/` 里的变异驱动器与证据脚本
   是**取证工具**不是产品代码，不进任何门禁；`.tmp/` 下的临时脚本被 `.gitignore`
   排除，同样不进。

## 10. 全功能验收矩阵

每个能力族必须同时具备：

1. 一个真实用户入口或明确 headless 用例。
2. 一个正向行为测试和至少一个边界/失败测试。
3. 涉及世界状态时，一个 replay 和一个保存恢复验证。
4. 涉及 AI 时，一个离线和结构化坏输出验证。
5. 涉及高规模时，一个记录输入规模的性能场景。
6. 对应模块、job 和 verification 交叉引用。

只有“代码文件存在”“类型检查通过”“文档写了”均不能勾掉能力。
