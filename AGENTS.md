# AGENTS.md — 人与开发 Agent 的共同工作规则

本文件是开发入口。稳定架构见 `docs/01-architecture.md`，目录归属见 `docs/02-directory-rules.md`，具体改动以当前 `jobs/<JOB-ID>/contract.md` 为范围边界。不确定改哪里时先看 `docs/agent-map.md`（自动生成的任务 → 文件索引，改系统/状态/门禁都能直接定位）。

> **当前基线（2026-12-02，R84 后）**：`SchemaVersion` 40 / `GeneratorVersion` 4 / 53 个出货系统；**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；`just test-population` **414.4 秒 / 8 passed**；144 格 **D1 63 / D2 36 / D3 1 / N/A 44**。历史批次见 §0 与 `docs/13`，接续见 `HANDOVER.md` §4.1/§5。

> **Git 历史（2026-12-03）**：`main` 已压缩为 5 个里程碑，最早提交 `febd17c` 保留；`jobs/`、`docs/archive/` 与本文件 §0 里的旧提交号是压缩前快照，新 clone 不保证可解析。当前里程碑与处理约定见 `docs/22-history-rewrite.md`。

开工前必须按顺序读：

> 大体量文件（`docs/13` 约 328KB、`docs/06` 约 197KB、`README.md` 约 213KB）只查与本批相关的章节，不要从第一行读到尾；任务→文件先看 `docs/agent-map.md` §1。

1. `docs/13-world-engine-core-rewrite.md`（当前设计基线与 R0–R84 批次）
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

仓库已是可运行工程：`crates/` 下 **15 个 crate**（含 `world-hydro`）、**53 个出货系统**（权威清单 `crates/world-sim/src/systems/mod.rs::ALL_META`）、`SchemaVersion` **40**、`GeneratorVersion` **4**；`WorldState` 当前 **18 字段**（基础 9 段 + `material`/`rules`/`world_ruleset` + `hydro`/`water`/`health`/`public_opinion`/`soil`/`parcel_practices`）。全量 **208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；`just test-population` **414.4 秒 / 8 passed**；注册表 **1007 条**预期冲突；Tauri IPC **46 条**；CAP **105 条**。144 格 **D1 63 / D2 36 / D3 1 / N/A 44**。

世界层 36 格：D3 1 / D2 29 / D1 6；可推进 **31 格**（29 D2 + 2 E15），`E14`/`E17` 4 格已判不做。宇宙层 108 格：44 N/A，非 N/A 64（57 D1 + 7 D2），是 backlog，不阻塞世界层主线。整格 D3 只有 `S6-E3`；`S6-E7` 仍是 D2，只有 `E7a`/`E7e` 子格 D3。

当前默认：自然死亡走 R73 的 UN WPP 2024 瑞士 22 段年龄别表，命理 `Fate` 只在显式 `with_fate_lifespan()`；`demography` 用 R74 的 22 段（0、1-4、5-9、…、100+）。E7a 的 D3 只覆盖有暴露的 0–89 岁，90–94/95–99/100+ 是未观测；E7e 的 D3 只覆盖合计发病率、总 CFR、NMR 与可判定 65+ 档，MMR 因 0 孕产妇死亡未观测。R81 的 `parcel_practices` 已进 schema 40，但默认世界没有“有耕地且坡度 1–25%”的组合。R82–R84 的 OAT 只给单参数 ±10% 局部弹性，不是置信区间/误差传播/全局方差分解；`S6-E15`/`S7-E15` 仍 D1。

2026-11-25 起进入核心重写（ADR-0004、`docs/13`），按 R0–R84 分批补齐物理层、数据溯源、语义回放与逐格证据；逐批细节、哈希和旧读数只看 `docs/13` 的对应 R 节，不在本文件重复。接续盘点看 `HANDOVER.md` §4.1/§5 与 `docs/16`。

本机全量复跑命令、4 条跳过与 `ERROR_ACCESS_DENIED` 的原因见 §4.1；不要因为跳过就改断言。

**第一世界以现实世界为参照，后续世界是变化轴**（2026-11-28 用户确认，见 `docs/09` §4）。默认 `Archetype::default()` 是 `realistic_earth`；现实参照已覆盖产流系数 0.735、默认日雨逐月湿干转移、160 桶经验强度、15–36 天长旱风险表、粗出生率 8.7‰、粗死亡率 7.93‰、出生预期寿命 84.2 岁；取水许可 13,699 m³/日、流域 10 km²、人均需求仍是设计默认/业务约束。

重写期间：

- 不得把设计包的 Python P0.4 结果（10 km²、0.735、5 个居民）当成本仓已跑通的结果。
- 不得把 facts-only 系统说成 D2；不得在没有真实数据校准时声称 D3。
- 不得在 `docs/03-implementation-plan.md` 追加新 job；它只保留 JOB-0000–0122 的交付历史。
- 不得把 8,640/8,760 tick 跑完说成“人口率校准通过”或 D3：R12 只有一国一年粗率；R13 复核后 5 个死亡全是既有探险死；28 人一年 0 死是小样本正常结果，不是“死亡逻辑没跑”。当前自然死亡已有 R73/R74/R75 的 22 段表与账本，但真实生命表、家庭户迁移、多年全因校准仍未完成；90+ 未观测、MMR 未观测。详见 `docs/13` 的 R12–R19、R73–R75 与 `jobs/r12-population-real-rates/verification.md`、`jobs/r73-real-age-mortality/`、`jobs/r74-fine-age-bands/`、`jobs/r75-e7e-health-ledger/`。
- `docs/12-material-world-design.md` 的“电网/管网明确不做”**已由 R6 反转**（2026-11-27）：供水网（水源/水厂/管网/用户四段的账）已做，落在 `WorldState.water`；**电网、真实流体（管径/压力/节点水头/拓扑）、热量传导仍然不做**。反转的边界写在 `docs/12` §2 表格与 §7 第 1 条，引用前先读那两处，不要概括成“管网做了”。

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

编辑循环可用 `just verify-fast`（文档/边界/生成物检查 + `cargo check --workspace --all-targets`）；它不跑全量测试与 clippy，**不能替代**收口的 `just verify`。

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

设了之后 `just verify` 全绿（2026-11-27 记录：196 段 / 3,824 passed）；不设会看到 `sidecar_spawn` 4 failed + doctest 2 failed，而**这两处都不是代码问题**。根因未定位（最可能是安全软件策略），但现象与规避手段是确定的。

2026-12-02 R84 后全量低并发复跑：

```powershell
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1
```

4 条跳过 = `mcp-client` 宿主环境白名单 1 条 + `model-client --test sidecar_spawn` 3 条；后者是测试自编译的录制器在当前 Windows 执行环境 `File::create` 收到 `ERROR_ACCESS_DENIED`，证据见 `jobs/r81-contour/sidecar-spawn-env-block.txt`，不是 R84 回归。`--jobs 2` 首跑测试段全过，bench 在并发下曾分配失败，见 R56 verification §6；本机 vm 内存吃紧，`--jobs 1 --test-threads=1` 是最终低并发复跑参数；`just test-population` 见 `jobs/r46-civil-water/verification.md` §3.1 与 `jobs/r84-ecology-sensitivity/test-all.txt`。

2026-11-28 补充：本机 `just verify` 还会卡在 `python -m ruff` 的 `.ruff_cache` 初始化（拒绝访问），同一份 lint 用 `python -m ruff check --no-cache ...` 可通过；`just test-python` 若报缺 pytest，可临时 `pip install --target <临时目录> pytest` 并设 `PYTHONPATH`。两处都是环境问题，不改 `justfile`，也不要为此改断言。

### 4.2 终端脚本优先用 Node（2026-11-28）

需要写临时脚本、批量处理文本 / CSV / JSON 或做校验时，**优先用 Node**（本机 Node 26，`C:\Program Files\nodejs`；沙箱默认 PATH 可能仍是 22，跑门禁前把 26 放到 PATH 前），写 `.mjs` 或 `node --input-type=module -e`，不要用 PowerShell 复杂内联管道与多层引号——本机实测后者易错且难排。`cargo`、`just`、`git` 等原生命令仍照常通过 shell 调用；这条只约束「自己写脚本」的场合。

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
- **注释语言**：代码注释、文档正文、job 记录、门禁输出一律中文。**不再写英文注释，也不再单开「英文注释中文化」批次**（2026-11-28 用户决定）；改到某个文件时碰到残留英文注释可顺手改，但不为它立项。专有名词（crate 名、API 名、类型名、命令名）保留原文。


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

**R57（2026-11-30）** 按 R41 方案 B 给 `docs/15-144-grid-audit.csv` 加第 16 列 `subcells`：只有 `S6-E7` 非空，写成 `E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2`；整格 `project_level` 仍取最低子格 D2，144 行与 8×18 对称性不变。审计脚本新增 `1c-subcells`，`node jobs/grid-audit-v2/verify-grid-audit.mjs` 到 **16 PASS / 0 FAIL**；分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。

**R58（2026-11-30）** 给宇宙层 `S0`–`S5` 做终局台账：`jobs/r58-universe-grid-ledger/universe-ledger.csv` 覆盖 108 行（16 列，含 44 个 N/A），统计 **57 D1 + 7 D2 + 44 N/A**；7 个 D2 是六个 `E13` 运行/存档/网络与 `S5-E9` 行星水账，57 个 D1 分目录/参数事实 20、产品层 25、行星机制 9、明确不做 3。`docs/16` §3 的“64 格宇宙层 D1”改为 **57 D1 + 7 D2**；不升级/不降级/不改 `docs/15` 等级，`node jobs/r58-universe-grid-ledger/verify-ledger.mjs` = **9 PASS / 0 FAIL**。

**R59（2026-11-30）** 补 OPEN-48 的 Studio/Tauri 半边：`app-api::command::record_command_history` 在 `workspace::advance_of` 的 `advance_requested` **保存成功之后**读 `WorldSession::command_history()`，用 `world_store::CommandLog` 读旧日志、按 `command_id` 去重建集合后追加 `<world>/inputs/commands.wcin`；被拒绝命令也记（它们写 `command.rejected`），没有命令的推进不创建文件，日志读/写失败返回 `INTERNAL` 且不回滚已保存的 tick。真实 `studio-host.exe` + WebView2 经 Tauri IPC 在 tick 0 提交 `order_being` 时日志不存在，推进到 tick 1 后 75 字节、`6d18cf34…`；同 id 重试再推进到 tick 2 仍是 75 字节、`e6003bc3…`；跨进程 `worldctl replay --to 1 / --to 2` 均 `first_divergence=null`，移走日志后 tick 1 分叉到 `8eea7723…`、exit 1。不改 schema/快照/RNG/命令裁决；OPEN-48 仍剩日志分段、保存/日志原子性、跨进程幂等与权限分级。**R60（2026-11-30）** 补 OPEN-48 的跨进程幂等：`world-sim::command::DUPLICATE_COMMAND`；`WorldSession::submit_command` 在 `history_injected` 且历史已有同 `command_id` 时返回拒绝，不重新裁决、不排队、不写事实；`app-api::catalog::open_world_session` 与 `worldctl player_command` 打开后读 `inputs/commands.wcin` 并 `attach_command_history`，日志损坏拒绝打开。真实 CLI `.tmp/r60-e2e`：tick 1 `9545cefa…`，同 id 第二次 exit 1 / `DUPLICATE_COMMAND` / 世界仍 tick 1；换新 id 到 tick 2 `61c8e527…`，`replay --to 2` `first_divergence=null`；全量 4,114 passed、六臂不变。OPEN-48 仍剩日志分段、保存/日志原子性、跨进程不持久化原裁决结果与权限分级。**R61（2026-11-30）** 补命令日志只读诊断：`world-store::input_log` 新增 `CommandLogStatus`/`CommandLogReport` 与 `inspect()`，`worldctl info.command_log` 报 `missing`/`ok`/`truncated`/`invalid`、字节数、有效记录数、唯一/重复 id、首末 tick 与未解析字节；`load()` 的严格拒绝不变，坏日志仍被 `worldctl command`/Studio 拒绝，不修复、不截断、不分段；全量 4,127 passed，六臂六条哈希与 R60 逐位相同。**R62（2026-11-30）** 把命令日志改成活动段 + 归档段（活动段超过 1 MiB 轮转为 `commands.NNNNNN.wcin`，`load()`/`inspect()` 按段号聚合），并把 `app-api::workspace::advance_of` 与 `worldctl command` 的顺序改成「日志 → 推进 → 保存」；日志写失败时世界不推进，日志领先快照时用快照 tick 作提交水位，只注入 `issued_at_tick < 快照 tick` 的记录（`CommandLog::load_committed`）。真实 `.tmp/r62-e2e`：tick 0 `6d332a70…` → tick 1 `caaa5798…`、活动段 75 字节、`replay --to 1` 匹配；改名成 `commands.000001.wcin` 后 `info` 仍 1 条 75 字节，再发命令到 tick 2 `7ec96cb6…`、两段 150 字节 / `records=2`、`replay --to 2` 匹配；只读日志副本 append 失败 exit 1、世界仍 tick 1 / generation 2。全量 4,127 passed；OPEN-48 仍剩跨进程原裁决结果与权限分级。
