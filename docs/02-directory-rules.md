# 目录与依赖规则：人和 Agent 共用一份地图

## 1. 目标结构

以下结构是 JOB-0001 起逐步创建的目标；`crates/`、`apps/`、`tools/`、`tests/`、`assets/`、`sidecars/`、`services/training/` 与根配置文件均已存在：

```text
WorldCreation/
├─ AGENTS.md                       # 开发规则唯一入口，人类也读
├─ README.md                       # 项目状态与文档导航
├─ Cargo.toml                      # Rust workspace
├─ rust-toolchain.toml             # 固定 Rust 工具链
├─ package.json                    # 只放 workspace 级脚本
├─ pnpm-workspace.yaml             # UI 与生成契约
├─ justfile                        # 人类/agent 共用命令入口
│
├─ apps/
│  └─ studio/                      # 唯一桌面部署单元
│     ├─ src/                      # React 页面、组件、hooks、临时 UI store
│     ├─ e2e/                      # 真实桌面/WebView 交互验收
│     └─ src-tauri/                # (studio-host) 薄宿主：权限、组合、命令、事件、sidecar
│
├─ crates/
│  ├─ world-domain/                # ID、值对象、schema、单位、不变量；无 IO
│  ├─ world-rng/                   # 计数器 RNG（Philox/Threefry）、派生键、purpose 登记；JOB-0002
│  ├─ world-math/                  # 确定性超越函数与量化；禁平台 libm（D-MATH-1）
│  ├─ world-gen/                   # L0–L6、宇宙种子、LOD、初始世界
│  ├─ world-sim/                   # 唯一写 WorldState 的模拟内核；不碰时钟/IO/网络/DB
│  │  ├─ src/state/                # WorldState 12 字段与聚合类型；字段 append-only，postcard 顺序即声明顺序
│  │  ├─ src/systems/              # 每个系统一个文件：SystemMetaDescriptor + run()；用 `just new-system` 生成
│  │  ├─ src/registry.rs           # SystemRegistry：ID/stage/reads∩writes/cadence 校验，stage 内按 SystemId 升序
│  │  ├─ src/applier.rs            # ChangeSet 先全量校验再按稳定键落地；失败整 tick 不落地
│  │  ├─ src/tick.rs               # advance_once、TickOutcome；stage_timings 只装操作计数，真实耗时只在 benches
│  │  ├─ src/session.rs            # WorldSession 状态机（Loading/Ready/Running/Paused/...）
│  │  └─ src/persist/              # 存档编排：state → postcard 字节 → world-store；装载与回放
│  ├─ world-ai/                    # being 认知、AI 上下文、proposal、降级
│  ├─ model-client/                # 通用 ModelPort、llama-server adapter、健康/usage
│  ├─ fate-engine/                 # 八字/紫微/西占/易经起卦与卦表；天文端口隔离（卦→Recipe 映射在 world-gen）
│  ├─ agent-runtime/               # plan/run/skill/tool/MCP/approval/trace（io_free；agent.sqlite 的 owner 是 world-store）
│  ├─ world-store/                 # SQLite、快照容器、输入段、迁移、恢复；只出原语，不依赖 world-sim
│  └─ app-api/                     # 用例与组合：session/command/query/projection
│     └─ src/                       # catalog.rs = 存档目录索引（唯一的 WorldCatalog 实现）
│                                   # workspace.rs = 唯一打开的 WorldSession 及其专用线程
│                                   # projection.rs = 三个视图的 DTO 与分页游标
│
├─ packages/
│  └─ contracts/                   # 由 Rust DTO 生成的 TS 类型和客户端；禁止手改
│
├─ services/
│  └─ training/                    # Python + uv：训练、评估、数据集；独立环境
│
├─ sidecars/
│  └─ llama/                       # (llama-sidecar) 配置、版本清单、健康协议
│                                   # 上游二进制/源码不复制进领域 crate
│
├─ tools/
│  ├─ dev/                         # (dev-tools) 一键检查、契约生成、构建编排
│  │  ├─ new-system/               # 系统模块脚手架：在领域 crate 生成 system skeleton
│  │  ├─ worldctl/                 # 无头 CLI：new/tick/info/save/replay/query，证明产品不依赖 Tauri
│  │  └─ model-probe/              # 模型基准：P50/P95 + 空响应计数，给 docs/10 的 P5 分档
│  └─ dev-agent/                   # 开发自动化，不是产品 Agent Runtime
│
├─ tests/
│  ├─ kernel-vectors/              # 跨 crate 确定性基线（workspace 成员，publish=false，不随产品发布）
│  │  └─ golden/kernel-vectors.txt # 一次性钉住 RNG/math/id/快照字节的金样
│  ├─ world-golden/                # 世界生成输出基线（workspace 成员，publish=false）
│  │  └─ golden/world-golden.txt   # 11 archetype × 3 seed 的 WorldOutput 字节与摘要
│  ├─ golden/                      # 人类可审阅的 canonical JSON/字节金样
│  ├─ replay/                      # 快照 + 输入日志 + 期望 hash
│  ├─ performance/                 # 固定场景、原始结果、比较脚本
│  └─ fault-injection/             # 杀进程、坏快照、sidecar 崩溃、队列满
│
├─ docs/
│  ├─ 00-code-derived-baseline.md
│  ├─ 01-architecture.md
│  ├─ 02-directory-rules.md
│  ├─ 03-implementation-plan.md
│  ├─ 04-contracts-and-verification.md
│  ├─ 05-domain-runtime-contracts.md
│  ├─ 06-feature-matrix.md
│  ├─ 07-studio-ui-and-projection.md
│  ├─ 08-security-capabilities.md
│  ├─ 09-open-decisions.md
│  ├─ 13-world-engine-core-rewrite.md   # 核心重写基线、映射与 R0–R7
│  ├─ 14-execution-spec-v2.md           # 当前执行规范与 D1/D2/D3 证据包
│  ├─ design/                          # 只读设计快照；不改原件
│  ├─ dependency-rules.json        # 机器可读依赖唯一真源
│  └─ adr/                         # 一页一个难回退决定
│
└─ jobs/
   ├─ _templates/                  # contract / verification 模板
   └─ <JOB-ID>-<short-name>/
      ├─ contract.md               # 开工前：范围/文件/不变量/验收/回滚
      └─ verification.md           # 收口前：命令/退出码/证据/偏差/未验证
```

## 2. 一眼判断“代码该放哪”

| 你要写的内容 | 放置位置 | 禁止放置 |
|---|---|---|
| 新实体、单位、ID、值对象 | `crates/world-domain` | UI types、app-api |
| 随机数与派生键 | `crates/world-rng` | world-domain（保持领域层无算法）、各调用点的本地 `rand` |
| 三角函数/指数/对数/量化 | `crates/world-math` | 直接调用平台 `libm`、`f64::sin` 等 |
| 同 seed 创建星球/物种/文明 | `crates/world-gen` | React、Tauri command |
| 每 tick 改变世界 | `crates/world-sim` | Zustand、AI 回调、SQLite trigger |
| 新增一个模拟系统（stage、reads/writes、cadence） | `crates/world-sim/src/systems/`（用 `just new-system` 生成骨架） | 手写复制 system 样板、把系统逻辑塞进 app-api 或 world-store |
| LLM 提示词、上下文裁剪、proposal | `crates/world-ai` | world-domain、React component |
| ModelPort、模型 HTTP/adapter、健康/usage | `crates/model-client` | 世界规则、页面、训练脚本 |
| 规划器、工具调用、MCP、审批、agent 自有存储 | `crates/agent-runtime` | world-ai、dev-agent、world 表 |
| 八字/西占/紫微/易经算法（掷卦、卦象、卦表、命盘） | `crates/fate-engine` | world-gen 大杂包 |
| 卦象 → `Recipe` 的映射 | `crates/world-gen`（`hexagram.rs`；`Recipe` 是它的类型，故映射住这里，输入是纯数据 `HexagramFacts`，**`fate-engine` 与 `world-gen` 之间没有依赖边**） | 在 `fate-engine` 里反向依赖生成器 |
| 快照容器、SQL migration、持久化原语 | `crates/world-store` | world-sim 自造第二套快照格式、浏览器 IndexedDB |
| 存档/装载/回放编排（`WorldState` → postcard 字节 → 容器） | `crates/world-sim/src/persist/` | 在 world-sim 里解析快照头、开 SQLite 或直接写文件 |
| 跨模块用例、查询、会话 | `crates/app-api` | domain 的反向 facade |
| 页面、按钮、图表、临时 tab 状态 | `apps/studio/src`（`studio-ui`） | crates |
| 窗口、权限、进程、Tauri 适配 | `apps/studio/src-tauri`（`studio-host`） | 业务规则 |
| LoRA、训练、模型评估 | `services/training` | world-sim、Tauri host |
| 开发脚本、repo 检查 | `tools/dev`（`dev-tools`） | 产品 Agent Runtime |
| 新增系统模块骨架 | `tools/dev/new-system` | 手写复制粘贴 system 样板 |
| 模型延迟基准、P5 分档判定 | `tools/dev/model-probe` | 页面里的临时计时、`cargo bench` 里的 ad-hoc 脚本 |
| 跨模块行为基线 | `tests/<对应类型>` | 任意源码目录的 probes 堆 |
| 跨 crate 确定性基线、kernel 金样 | `tests/kernel-vectors`（workspace 成员，`publish = false`，不随产品发布） | 各 crate 内散落的 probe、产品 crate 的测试数据目录 |
| 世界生成输出金样 | `tests/world-golden`（workspace 成员，`publish = false`，不随产品发布） | 把生成结果手工贴进 docs 或测试文件 |

### 2.1 先问三个问题

1. **它写 `WorldState` 吗？** 是 → `crates/world-sim`，且只有它能写；不是 → 继续。
2. **它碰外部世界吗？** 快照/持久化 → `world-store`；模型/HTTP/子进程 → `model-client`；内容包读盘 → `world-content`；目录/会话/跨模块编排 → `app-api`；都不碰 → 优先放进已声明 `io_free` 的 crate，新 crate 先改 `docs/dependency-rules.json`。
3. **它是产品、证据还是工具？** 产品 → `crates/` 或 `apps/`；可复用测试 → `tests/`；开发工具 → `tools/dev/`；批次证据 → `jobs/<batch>/`；稳定知识 → `docs/`。

新增系统最短路径：`just new-system world-sim <name> <stage>` → 把 `META` 加进 `crates/world-sim/src/systems/mod.rs::ALL_META` → `cargo test -p world-sim` → `just repo-map` + `just check-repo-map`。**不要复制 system 样板**；stage 决定提交顺序，填错不会立刻报错，只会让回放分叉。

## 3. 命名规则

### 3.1 领域名词

- 智慧人物统一 `being`；非智慧生物统一 `creature`。
- 产品内自主规划实体用 `agent`；开发助手只出现在 `tools/dev-agent` 和 jobs。
- `world` 是可推进世界；`universe` 是星球集合；`snapshot` 是权威状态点；`projection` 是可重建读模型。
- 不使用 `new`、`final`、`temp`、`legacy`、`compat` 作为新模块名称。
- 新项目无旧兼容层，因此禁止把旧项目名词复制成永久双命名。

### 3.2 文件与 crate

- Rust：目录/ crate 用 kebab-case，模块/文件用 snake_case，类型用 UpperCamelCase。
- TypeScript：组件用 PascalCase，hooks 用 `useXxx`，普通模块用 camelCase；页面按能力分组。
- 测试以被验证行为命名，例如 `proposal_expires_on_context_change`，不用 `test_final_2`。
- 快照/事件 schema 必须带独立版本，不使用文件名日期代替版本。
- 一个文件一个主要内聚职责；禁止以 `utils.rs`、`helpers.ts`、`common.ts` 作为长期停靠点。

## 4. 依赖规则

### 4.1 核心规则

1. 依赖只能指向更稳定模块；`app-api` 是组合根，任何领域 crate 不得依赖它。
2. `world-domain` 不依赖本仓任何 crate。
3. `world-gen`、`world-sim`、`world-ai`、`fate-engine` 可依赖 domain，不得互相为了少写 DTO 而任意横穿。
4. `world-sim` 可依赖 `world-domain`、`world-rng`、`world-math`、`world-store`；不得依赖 `world-gen`、`world-content`、`world-ai`、Tauri、Tokio 或 reqwest。异步结果由 app-api 在 tick 边界注入。
5. `world-store` 只依赖 `world-domain`、`world-rng`、`world-math`，**不反向依赖 `world-sim`**；sim 不解析 SQLite，但会自己把 `WorldState` 序列化成 postcard 字节，再交给 `world-store::write_snapshot`。
6. `agent-runtime` 通过端口调用应用用例，不能获得 WorldState 可变引用；它是 `io_free` 的，不持有任何 SQLite 句柄——`agent.sqlite` 的 owner 是 `world-store`，runtime 不能打开 world 表。
7. `world-ai` 与 `agent-runtime` 只能通过 `model-client` 共用模型协议，不能共享会话或提示词业务状态。
8. React 只能依赖 `@worldcreation/contracts` 与自身 UI 包。
9. Python 与 Rust 通过数据集/模型制品契约通信，不跨语言 import 源码。

准确 allowed edges 由 `docs/dependency-rules.json` 定义；本文件解释原因，JSON 是机器检查源。

`world-store` 与 `world-sim` 之间修过一次依赖环：`world-store` 的 allowed 曾含 `world-sim`，与 `world-sim → world-store` 构成 cargo 不允许的循环依赖，现已从 `world-store` 的 allowed 移除（现为 `world-domain`、`world-rng`、`world-math`）。理由是 `world-store` 只负责快照容器与持久化原语（写文件、55 字节头、hash 校验、指针提交），不应反向依赖模拟器；`world-sim` 使用它时，自己把 `WorldState` postcard 序列化成字节，再交给 `world-store::write_snapshot`。以后要加持久化能力，加在 `world-store` 的字节层，而不是把 `world-sim` 拉回它的依赖表。

### 4.2 禁止的快捷方式

- `../../../crates/...` 绕过包公开 API。
- 把 domain 类型改成 `pub` 全部字段，方便 UI/存储直接改。
- 在 sim 里发起 async task 并指望它稍后直接修改世界。
- 为了共享两个函数新建 common crate；第三次真实重复后再抽象，并明确所有者。
- UI 自己拼装 SQL/JSON 字段，绕过生成的契约。
- 训练脚本打开运行中 SQLite 并“只改一点”。

## 5. 测试与生成物位置

| 类型 | 位置 |
|---|---|
| Rust 纯函数单元测试 | 对应 crate 模块内或该 crate `tests/` |
| Rust crate 间契约测试 | 调用方 crate `tests/` |
| React 组件测试 | 组件附近，按页面能力分组 |
| Studio 真实交互 | `apps/studio/e2e` |
| 跨版本 golden | `tests/golden/<schema-or-system>/` |
| 回放 | `tests/replay/<scenario>/` |
| 性能场景与原始输出 | `tests/performance/<scenario>/` |
| 故障注入 | `tests/fault-injection/<scenario>/` |
| 跨 crate 确定性金样 | `tests/kernel-vectors/golden/kernel-vectors.txt` |
| 世界生成输出金样 | `tests/world-golden/golden/world-golden.txt` |
| 真实模型端到端 | `tests/model/run-model-e2e.ps1`（起真 sidecar 或 attach；缺二进制时 exit 3，不是通过） |
| 自动生成的 TS | `packages/contracts/src/generated/` |

生成文件必须带生成源和命令；CI 重新生成后 diff 必须为空。金样是人工审阅的行为契约，不等同于普通生成物，更新必须有变更说明。

`tests/kernel-vectors/golden/` 下的金样只能有意重建（`just kernel-vectors-update`）并人工审阅 diff，因为它一次性钉住 RNG、math、id 布局与快照字节，绝不能因为实现变了就顺手覆盖。

`tests/world-golden/golden/` 同理（`just world-golden-update`）：它钉住 11 个 archetype × 3 个 seed 的 `WorldOutput` 字节。**内容数据包一改，这个金样就会红**——那是对的，`--write` 之前必须先确认是数据有意变更，并在 diff 里逐条解释。第 2 行 `world.dataset.content_hash` 就是用来区分「内容变了」还是「代码变了」的。

## 6. Job 并行规则

每个 `contract.md` 必须包含：

```text
job_id / goal / non_goals / owned_paths / forbidden_paths
contracts_changed / invariants / acceptance_commands
rollback / dependencies / status
```

- 两个并行 job 的 `owned_paths` 不得重叠。
- 修改 `world-domain` 公共类型、snapshot schema、RNG、tick 提交顺序、共享 DTO 的 job 默认是串行批次。
- 跨域功能优先纵向切片，但每批必须有关闭条件，不能长期留下“临时旁路”。
- `verification.md` 不得只写“全部通过”；要贴实际命令和结果摘要。

## 7. 文档更新规则

- 改技术栈/状态所有权/进程边界：更新或新增 ADR。
- 改模块路径/依赖：更新本文件、`dependency-rules.json` 和边界检查。
- 改公共 DTO/schema：更新契约文档、版本和 golden。
- 改实施顺序：只更新 `docs/13` 的 R 表与 `docs/14`，不在 `docs/03` 追加；`docs/03` 是 JOB-0000–0122 的历史账。
- `docs/design/` 是只读设计快照：不改原件的数字与结论；上游出新版另建目录，不覆盖旧目录。
- 稳定文档不放临时进度；临时信息只留在 jobs。

## 8. 内容资产、并行开关与批次粒度

### 8.1 内容资产目录

```text
assets/
├─ content/names/          # 人名、地名、族名、星系名；按语言与文化圈分目录
├─ content/templates/      # 叙事、事件、对话文本模板
├─ content/rules/          # 声明式规则包，版本化，不与代码混放
├─ content/iconography/    # 图标、符号、UI 贴图
└─ maps/base/              # 地图底图与高程，按 LOD 分档
```

- 资产必须带 `dataset_version`（整数，首版 1）与 `content_hash`；世界快照记录所用资产版本，回放不联网取新版。
- **不要叫它 `schema_version`**：`schema_version` 是快照/领域类型的版本，`dataset_version` 是内容数据包的版本，两者独立演进。`assets/content/manifest.json` 是唯一清单入口，禁止目录扫描。
- 资产不进 Rust 源码常量，也不由 UI 目录扫描决定加载顺序。`crates/world-content` 用 `include_str!` 把清单列出的文件编译进二进制（这是编译期内联，不是跨 crate 相对导入，边界检查器会跳过这三类宏内部的路径匹配）；改完 `assets/content/**` 必须重新编译该 crate 才生效。
- 资产缺失时显式报错并回落到内置最小集，不静默使用旧版本。
- **资产校验独立成 `just check-assets`**（实现为 `boundary-check --check-assets`，已并入 `just verify`）。它检查：清单形状、逐文件 sha256 与 bytes、`files[]` 与实际 `.json` 的双向完整性、每个数据文件的 `dataset_version` 与清单一致、`templates/` 与 `rules/` 禁浮点。它**不做** JSON Schema 校验，也**不检查跨文件语义一致性**——例如「每个原型 × 每个命名通道都必须有可用 pattern」这条，由 `crates/world-content/tests/embedded.rs` 的 `every_archetype_can_name_every_channel` 负责；这类交叉约束必须落在能跑测试的地方，不能只靠清单哈希。
- 改 `assets/content/**` 的纪律：只改数据、同步重算 `manifest.json` 的 `sha256`/`bytes`/`total_bytes`/`content_hash`，然后跑 `just check-assets`。清单是防篡改的锚，不是可以顺手覆盖的缓存。

### 8.2 并行开关

`rayon` 规则自 JOB-0001 起已写入 `dependency-rules.json`（`world-domain`、`world-ai`、`fate-engine` 的 `forbidden_technologies` 含 `rayon`），由 `just check-boundaries` 机器执行。语义以本节为准：

- 默认串行。系统要并行，必须在 `SystemMetaDescriptor` 标 `parallel_safe` 并通过“顺序执行与并行执行产出同一 change buffer hash”的测试。
- `world-sim` 允许 `rayon`，但禁止跨 aggregate 写；每个系统只写自己的 change buffer。
- `world-domain`、`world-ai`、`fate-engine` 不得引入 `rayon`（纯函数或单线程契约）。
- 上述三条已是 `dependency-rules.json` 的一部分，不再是纯文档约定；`world-sim` 的 `rayon` 许可则是靠“不在其 forbidden 列表里”表达的，边界检查只保证它没被误禁。

### 8.3 IO 红线（`io_free`，JOB-0005 起机器强制）

`docs/dependency-rules.json` 的每个 module 可选 `"io_free": true|false`，缺省 `false` 表示**不扫描、不主张**。只有声明 `true` 的模块，`just check-boundaries` 才会扫它 `paths` 下的全部 `.rs`（含 `tests/`、`benches/`、`examples/`、crate 根），命中下面任一 needle 即 `deterministic-io` 违规：

`std::fs::`、`std::net::`、`std::process::`、`std::env::var`、`reqwest::`、`tokio::net`、`tokio::fs`、`tokio::process`、`rusqlite::`、`TcpStream`、`TcpListener`、`UdpSocket`。

`std::io::` **故意不在表内**：写 `Vec<u8>`/`Cursor` 是纯内存操作，把它算进来会让这条规则失去信噪比。注释、字符串/字符字面量、以及 `include!`/`include_str!`/`include_bytes!` 行会被剥离，所以「把 `TcpStream` 当字符串写进 denylist」不会误报。

当前声明：`world-domain`、`world-rng`、`world-math`、`world-gen`、`world-sim`、`world-ai`、`fate-engine`、`agent-runtime` 为 `io_free: true`（144 个 `.rs`，实测 0 命中）；`world-content`、`world-store`、`model-client`、`app-api` 显式 `false`。

四条裁定的理由，避免后来者「顺手改成 true」：

- **`world-content` 是装载器，不是纯数据**：`src/pack.rs` 的 `load_from_dir` 真读盘（`embedded()` 才是编译期内嵌）。IO 是它的职责之一，故 `false`。要让它是 `true`，得先把读盘上移到调用方——那是接口变更，不是勾一个布尔。
- **`world-store`、`model-client` 是适配器**：SQLite、文件系统、HTTP、子进程本来就是它们存在的理由。
- **`app-api` 是组合根**：`catalog.rs`/`workspace.rs` 枚举存档目录，IO 集中在这里正是为了让下游 `io_free`。
- **`world-ai` 的 `io_free: true` 是 AI 闭环的关键不变量**：它是唯一在 tick 路径上跑 AI 决策的 crate，若它偷偷读盘，确定性就没了。这条此前只是注释主张，现在可机器证明。

豁免机制与时钟红线同一套：`deterministic_scan.io_allow: [{path, reason, max_sites}]`，`max_sites` 必填（缺则工具错误 exit 2），`reason` 缺失或条目 stale 都是违规。当前不需要任何条目。

**已知盲区**（写进 `--explain` 与 checker 的 `LIMITATIONS`）：别名（`use std::fs as f; f::read(..)`）、重导出改名、宏展开产生的 IO、运行时拼路径都不命中；这是文本层红线，不是类型系统。

### 8.4 批次粒度

- 单个 batch 最多 4 个 CAP；`JOB-0007`/`0008`/`0011` 必须先出子批次表（详见 `03` §7.1）。
- 每批必须有领域数据验收（分布、频率、极值），不以“代码存在”收口（详见 `03` §7.2）。
