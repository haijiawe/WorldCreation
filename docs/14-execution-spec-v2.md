# 14. 执行规范 v2（Rust 仓当前口径）

> 状态：生效（2026-11-25 起；R0–R4 与 R2 代码那一半已收口，R5a 进行中）
> 上位文件：`docs/13-world-engine-core-rewrite.md`（为什么改、改哪些、R0–R7 顺序）
> 本文件回答：每一批怎么做、怎么证明、什么情况算没做完。
> 历史文件：`docs/03-implementation-plan.md`（JOB-0000–0122 交付记录，不再追加）
> 设计原件：`docs/design/world-engine-20261124/`（只读参照；其中的 Python P0.4 不是本仓运行结果）

## 0. 一句话

**先有格，再有码；先有账，再有数；先有回放，再说完成。**

这三句对应三道门：

1. **格**：新系统必须先有设计格（`S<尺度>/<E系统>`）与目标 D 级，只有 CAP 不允许开工。
2. **账**：新增物理量必须有单位、来源、闭合账；水、货物、钱、能量都要能说清“从哪来、到哪去、损耗多少”。
3. **回放**：同构建 + 同快照 + 同输入日志必须同哈希；声称 D3 还要能回答“第 N 天为什么”。

## 1. 当前状态（2026-11-25）

| 批次 | Job | 状态 | 证据 |
|---|---|---|---|
| R0 设计基线入库 | R0 | 已收口 | 设计包 71 文件 / 5.3 MB；`AGENTS.md` §0 已纠错；入口链接 `Test-Path` 12/12 |
| R1 数据溯源与水量单位 | R1 | 已收口 | `cargo test -p world-domain` 95+5 通过；`fmt --check` 0；`clippy` 0（放行一条既有 lint）；`cargo check -p world-sim` 0 |
| R2 S0–S7 种子链 + provenance + 144 格 CSV | R2 | **已收口** | `GeneratorVersion` 3；金样 234 行里 186 行重钉；出口「改任一层 seed 下游必变」由三条测试证明 |
| R3 10 km² 水文核心 | R3 | **已收口** | 25 条测试；水账误差 0 µm；仅 0.735 一个实测常数 |
| R4 水文接入 world-sim | R4 | **已收口** | 当时 schema 22（后续 R5a→23、R6→24）；365 日水账容差 0；「缺水事件可查」已由 R5a 的 `worldctl explain` 与 R5b 的 `water_chain` 落地 |
| R5 语义回放 | R5a / R5b | **两半都已收口** | R5a：参数包进 schema 23、`caused_by` 三类、归档 v3、`worldctl explain`。R5b：作物接水，六环全通；**但水账无跨日蓄水**（365 天实测零产流 65%、满足率双峰、部分供给 0 天），已立待办见 `docs/11` §3.0 |
| R6 100–1,000 智能体 / 水网 / 市场 | R6 | **已收口** | schema 23→24（`WorldState` 追加 `water`）；产流接住并汇总到 25 块子流域；365 天零容差闭合；市场不做订单簿（需求侧无载体），改做判据加固 |
| R7 SEIR/生境 + S0–S2 宇宙 | R7a / R7b | **SEIR 与 S0–S2 已收口；生境斑块判定不做** | SEIR facts-only A′ 不升 schema；S0–S2 进 `WorldOutput`，`GeneratorVersion` 4；生境四条依据不足，不升 schema 25（见 `docs/13` §R7） |

**2026-11-27 更新**：当前仓是 `SchemaVersion` **24**、`GeneratorVersion` **4**、`crates/` 下 15 个 crate、**49 个出货系统**、**196 段 / 3,820 passed**（`just verify` exit 0）。**上面那张表 R0–R7 全部已收口**（R7 的含意是：SEIR 与 S0–S2 已交付，生境斑块经判定不做）。下一批的唯一已知硬缺口是 **`docs/11` §3.0 的跨日蓄水**。

**环境说明（2026-11-26 复核）**：`rust-toolchain.toml` pin 1.96.0，实测 `cargo 1.96.0` / `rustc 1.96.0` 可用；`just verify` 整链 exit 0。R1 当时那条「本机该工具链安装不完整、用 stable 1.100.0 代跑」的记录已不成立，保留原文在下方作为历史。

> 历史记录（R1 时期）：`rust-toolchain.toml` pin 的是 1.96.0，但本机该工具链本轮安装不完整（缺 `rustc.exe`），R1 的实测使用 stable 1.100.0；`clippy` 全量 `-D warnings` 被 `crates/world-domain/src/envelope.rs:107` 的一条既有 lint（`chunks_exact_to_as_chunks`）阻断，R1 只在命令里放行这一条，没有改那条既有代码。这是环境差异，不是本规范的口径；有完整 1.96.0 的机器应按 `justfile` 原命令跑。

## 2. 运行时对象与模块

| 对象 | 本仓落点 | 当前事实 | 本规范的要求 |
|---|---|---|---|
| WorldState | `crates/world-sim/src/state.rs` | 12 字段（9 基础段 + `material` + `rules` + `world_ruleset`）；postcard 位置编码；单写者 | 新字段一律追加；布局变则 `SchemaVersion` 升档；旧档拒绝，不做猜测式迁移 |
| System | `system.rs` / `registry.rs` / `SystemMetaDescriptor` | 读写集、cadence、parallel_safe；48 个系统 | 新系统必须声明设计格、读写集、失败策略；不得跨段偷写；并发只写自己的 change buffer |
| Scheduler | `tick.rs` / `session.rs` / `Cadence` | 固定 tick；九 stage；不追墙钟 | 多速率只改变“该跑多少 tick”；禁止跳 tick；禁止墙钟进入世界时间 |
| EventLog | `Narrative.events` / `EventEnvelope` / 归档 | `caused_by`（Event/Command/Proposal）、`place`、归档水位与链摘要 | 新事件必须能回答“谁引起、在哪、何时”；因果查询与参数包在 R5 |
| Agent | `cognition.rs` / `world-ai` / `agent-runtime` | 需求、认知、记忆、技能、命理；LLM 只出 proposal | 同步 tick 永不等待 LLM；被接受的 proposal 与生成结果必须持久化；回放不得重问模型 |
| Resolver | `applier.rs` / `change.rs` / `proposal.rs` | 提案校验后提交；change buffer | 先校验后落地；拒绝必须显式；禁止“模型声称已批准” |

**边界纪律**：`world-domain` 无 IO、无网络、无 UI、无 Tokio、无 Tauri、无 DB；`world-sim` 是唯一世界状态写入方；UI 只读投影；Tauri 只做组合、权限和适配；Python 训练只读授权导出。

## 3. 五条硬契约

### 3.1 状态权威

- 只有 `world-sim` 能写 `WorldState`；其他模块提交 command/proposal，由 kernel 校验后落地。
- 生成器 `world-gen` 只产出 `WorldOutput`；物化进 `WorldState` 是 `app-api` 的显式步骤。
- UI 的 Zustand 不得持久化完整世界；页面状态与世界状态分开。
- 投影、存档索引、Agent 库各自有存储，不能借“方便查询”打开 world 表。

### 3.2 确定性

- 固定 tick；整数逻辑时间；墙钟只决定“跑多少 tick”。
- 同构建 + 同初始快照 + 同 command/proposal 输入日志 = 同快照哈希。
- 禁止全局顺序 RNG、裸系统随机数、`HashMap` 遍历顺序影响结果、无说明的浮点误差进入裁决。
- 领域代码不得直接调用平台 `sin/cos/exp/ln/pow`；需要时走 `world-math`。
- 随机值必须由世界种子、系统、实体、tick、draw index 派生；新增一个 draw 不得改变其他 draw。

### 3.3 账本闭合

- 货物、钱、生物量、水、能量（新增时）都必须有“从哪来、到哪去、损耗多少”的账。
- 禁止负库存；禁止凭空生成；禁止用“调整值”抹平差额。
- 约束（`watershed_share` / `watershed_cap_m3`）必须同时报“约束前/约束后”，不能只报结果。
- 水量账的最小单位是毫升（mL），水量闭合按整数毫升；报表再换算到升/立方米。

### 3.4 单位与溯源

- 权威状态不放 `f64`；量化走 `world-domain::units` 的唯一舍入规则（半远离零）。
- 每个新增物理量必须有显式单位；抽象份额（`cell_area_m2 = None`）不得与 m³ 相加。
- 每个新增数据必须有 `Provenance`：REAL / SEEDED / HYBRID、权威、来源、种子、分辨率、版本。
- 只有 REAL 可以写“实测/校准”；SEEDED 必须写清“相对哪个真实参照校准”。
- 权威顺序：实测/官方统计 > 作者设定 > 模拟 > 程序化补值；同权威如何裁决必须由调用方显式写出，不能靠“后写覆盖先写”。

### 3.5 回放可解释

- 快照 + 输入日志是最小恢复集；R5 起再加参数包（seed/生成器/内容包/规则集/校准版本）。
- 回放不得重新请求模型；被接受的 proposal 与生成结果必须持久化。
- 事件因果链只保证“可查”，不保证“全量重算”；查询失败要显式报缺，不猜。
- 归档事件仍要能按 `archived_through` 与 `archive_digest` 找到；归档不是删除。

## 4. 数据与单位登记规程

### 4.1 三类数据

| 类别 | 含义 | 必填 | 禁止 |
|---|---|---|---|
| REAL | 实测、官方统计、作者给定事实 | `source`、`observed_on`、`resolution`、`version` | 不得带 seed；不得让程序化补值冒充 |
| SEEDED | 种子生成，物理自洽但非实测 | `seed`、`resolution`、`version` | 不得带观测日期；不得写“实测” |
| HYBRID | 真实骨架 + 程序化补值 | `source`、`seed`、`resolution`、`version` | 补值部分必须单独标 SEEDED；不得只给一个混合比例就混过去 |

### 4.2 登记表（R2 起每个 REAL 数据集必须有）

```text
dataset_id | class | authority | source | retrieved_on | resolution | version | license | path | sha256 | calibration_ref
```

- `source` 是数据集 id / 文件 / URL / 文献标识；`path` 是仓内相对路径；`sha256` 是原始字节摘要。
- `calibration_ref` 指向校准报告；没有校准报告的 REAL 数据只能进“原始参照”，不能直接进裁决。
- 登记表的位置由 R2 决定（建议 `docs/data-registry.md`），一个数据集一行；禁止把出处只写在代码注释里。

### 4.3 水量单位表

| 量 | 权威单位 | 报表单位 | 换算 |
|---|---|---|---|
| 深度 | `Micrometres`（µm） | `Millimetres`（mm） | `1 mm = 1,000 µm`；58.8 mm = 58,800 µm |
| 面积 | `SquareMetres`（m²） | 公顷 / km² | `1 ha = 10,000 m²`；10 km² = 10,000,000 m² |
| 体积 | `Millilitres`（mL） | `Litres` / `CubicMetres` | `1 µm × 1 m² = 1 mL`；`1 L = 1,000 mL`；`1 m³ = 1,000,000 mL` |

- 80 mm × 10 km² = 800,000,000,000 mL = 800,000 m³；这个等式是 R3 的固定验收点。
- 报表换算统一半远离零舍入；负深度/面积不得产生体积。
- `watershed_share` / `watershed_cap_m3` 是业务约束，不是实测；报表必须给约束前后两行。

### 4.4 校准报告格式

每个校准至少写清：

1. 参照数据集与出处（例如 Alptal/Erlenbach 1978–2025）；
2. 被校准的参数（例如产流系数 0.735）；
3. 采样/聚合方法（中位数、年尺度、排除年份及理由）；
4. 本仓实现值与参照值的偏差；
5. **哪些数是实测、哪些是设计默认**（土壤容量 150 mm、河道宽 8.5 m、坡度 0.002、Manning n 0.030 目前都是设计默认，不是实测）。

没有第 5 条，校准报告不成立。

### 4.5 冲突裁决

1. 高权威赢：`Measured` > `Official` > `AuthorSet` > `Simulated` > `Procedural`。
2. 同权威不得静默覆盖；调用方必须声明规则（例如“新版本赢旧版本”“用户包赢内置包”），并写进 job。
3. 混合数据不得用一个标量比例代替逐部分标注；补值部分按 SEEDED 单独记。
4. 任何“为了让数字好看”而改权威顺序的行为，按伪造证据处理。

## 5. 144 格审计规程

### 5.1 CSV（R2 产出 `docs/15-144-grid-audit.csv`）

```text
cell_id,scale_id,scale,system_id,system,design_status,project_level,code_evidence,test_evidence,data_evidence,calibration_evidence,replay_evidence,gap,next_batch,updated_on
```

- 144 行，`cell_id` = `S0-E0` … `S7-E17`；一行不能少。
- `design_status` 取设计包的 `N/A` / `D`（最小设计）/ `P`（详细设计），不是本仓等级。
- `project_level` 取 `N/A` / `D1` / `D2` / `D3`；没有代码/测试证据的格只能 `D1`，没有设计定义的格在 `gap` 写“缺设计”，不能把 `缺` 塞进等级列。
- 证据字段写文件:行、测试名、数据集 id、校准报告路径、回放命令；没有就写 `none`，不能留空。
- `gap` 必须是一句可执行的话（“无流域边界”“无 SEIR”），不能写“待完善”。

### 5.2 D 级判据

| 级别 | 最低证据 | 允许的句子 | 典型反例 |
|---|---|---|---|
| D1 | 状态/过程/输出已定义；有边界与失败模式 | “已设计，未实现” | 只有一张设计卡 |
| D2 | 代码 + 参数 + 失败路径 + 单测/金样 | “机制成立，未经真实数据校准” | 有字段但没人读；只有 UI |
| D3 | D2 + 真实数据或明确参照 + 校准记录 + 回放证据 | “这一格可被真实世界检验” | 只有单测；只有“旧项目有类似代码” |

`project_level = N/A` 只允许两种情况：设计包该格是 N/A，或本仓明确决定不做并写了理由。后者要在 `gap` 里写“明确不做”与理由，不能空着。

### 5.3 审计节奏

- R2：首版 144 行，允许大量 `D1`，`gap` 写明缺什么；先把“没有证据的格”暴露出来。
- 每个 R 批次收口：只更新本批触及的格，其他格保持原判；不得为了好看批量升级。
- 每次升级必须同时更新 `project_level` 与四个证据字段；只改等级不改证据，视为伪造。

## 6. R0–R7 执行手册

### R0 设计基线（R0，已收口）

- **目标**：把设计包、ADR、13/14、入口文档放进仓库；修正“蓝图阶段、无可运行代码”的过期说法。
- **允许改**：`docs/design/world-engine-20261124/**`、`docs/13`、`docs/14`、ADR-0004、`AGENTS.md`、`README.md`、`HANDOVER.md`、`docs/02/03/06/09/12`。
- **不做**：不改 `.rs`、不升 schema、不重钉金样。
- **验收**：设计包可离线查；入口链接存在；`AGENTS.md` 不含“蓝图阶段/尚无可运行代码”。
- **回滚**：删除新增文件，恢复六处编辑；无存档影响。

### R1 数据溯源与水量单位（R1，已收口）

- **目标**：REAL/SEEDED/HYBRID、权威顺序、来源/日期/分辨率/版本、256 位种子指纹；微米/毫米/平方米/毫升/升/立方米与精确换算。
- **允许改**：`crates/world-domain/src/provenance.rs`、`units.rs`、`lib.rs`。
- **不做**：不接 `WorldOutput`、不改 `WorldState`、不加载真实数据。
- **验收**：`cargo test -p world-domain` 绿；`fmt --check` 绿；`clippy` 绿（既有 lint 放行需在 verification 写明）；`cargo check -p world-sim` 绿。
- **回滚**：删除 `provenance.rs`，撤销 `units.rs` 六个单位与 `round_ratio`，撤销 `lib.rs` 导出；无 schema 影响。

### R2 S0–S7 种子链 + provenance + 144 格（R2）

- **目标**：`root_seed` 按 S0→S7 逐层派生；`WorldOutput` 追加 provenance 段（逐层/逐数据集，不逐值）；`GeneratorVersion` 升档；产出一版 144 格审计 CSV。
- **允许改**：`crates/world-gen/**`、`tests/world-golden/**`、`docs/15-144-grid-audit.csv`、`jobs/R2/**`；必要时 `docs/data-registry.md`。
- **不做**：不生成真实星系图、不做全 N 体、不做 1:1 地球；不改 `world-sim` 状态布局。
- **版本影响**：`WorldOutput` 与 `GeneratorVersion` 变，`SchemaVersion` 不变（`WorldState` 布局未动）；`world-golden` 必须重钉。
- **必须成立**：
  1. 同 `root_seed` + 同 dataset 同世界哈希；改任一层 seed 路径，下游必变；
  2. 旧世界明确拒绝或走显式迁移，不能静默重生成；
  3. provenance 的 REAL/SEEDED/HYBRID 与权威字段逐层可读；
  4. CSV 144 行，N/A 有理由，D3 = 0 或逐格有证据。
- **命令**：`cargo test -p world-gen`；`just world-golden-update` 后 `just world-golden`；`just kernel-vectors`；`just verify`。
- **回滚**：回退 `world-gen` 的 seed/provenance/版本号与金样；旧 `WorldOutput` 按版本拒绝。

### R3 10 km² 水文核心（R3）

- **目标**：新纯 crate `world-hydro`（无 IO/无网络/无时钟）；20×50 单元格、每格 100 m、10 km²；土壤桶 150 mm、初始 60 mm；80 mm 暴雨；25 块子流域；Alptal 0.735；`worldctl hydro` 可运行入口。
- **允许改**：新增 `crates/world-hydro/**`、`Cargo.toml` workspace members、`docs/dependency-rules.json`、`tools/dev/worldctl/**`、`jobs/R3/**`。
- **并行**：R3 只新增 crate、不碰 `world-sim` 状态与金样，可与 R2 并行；R4 必须等 R2、R3 都收口。
- **不做**：不接 `world-sim`（R4）；不做真实 GIS 导入；不做 1:1 流域。
- **必须成立**：
  1. 水量闭合误差为 0（整数 mL）；`rain = runoff + ET + Δsoil + deep percolation`；
  2. 同输入同哈希；25 块覆盖 1,000 个单元格，每块 40 格 / 0.4 km²；
  3. 80 mm × 10 km² = 800,000 m³（允许报表舍入，但底层 mL 精确）；
  4. 58.8 mm 产流深度精确可表示（58,800 µm），不是 59 mm 的近似；
  5. 校准报告写明“只有 0.735 是实测，其余是设计默认”。
- **命令**：`cargo test -p world-hydro`；`cargo run -p worldctl -- hydro ...`；`just check-boundaries`；`just verify`。
- **回滚**：删除 crate、workspace member、CLI 子命令与 dependency-rules 条目；无存档影响。

### R4 水文接入 world-sim（R4）

- **目标**：`WorldState` 末尾追加 `Hydro` 段；`HydrologySystem` 按日/多速率运行；`SchemaVersion` 21 → 22；旧快照拒绝；1 年 365 天跑通。
- **允许改**：`crates/world-sim/**`、`crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs`（`SUPPORTED_SCHEMA_VERSIONS`）、`tests/kernel-vectors/**`、`tests/world-golden/**`、`tests/population/**`、生成的 TypeScript 契约、`jobs/R4/**`。
- **不做**：不做供水网（R6）；不做真实流域边界；不做 UI 新面板（除非契约要求）。
- **必须成立**：
  1. 水账闭合；缺水事件可查；同 seed 同 `state_hash`；
  2. 旧快照（21）明确拒绝，不误读；
  3. 六组人口基线重钉并写明原因（水文改变了产量/迁徙/死亡）；
  4. 前端解码器与生成契约同步，`just check-generated` 绿。
- **命令**：`just kernel-vectors-update`；`just world-golden-update`；`just test-population`；`just test-replay`；`just verify`。
- **回滚**：schema 22 无迁移器，回滚即拒绝 22 快照；保留 21 存档与旧代码。

### R5 语义回放（R5（拆 R5a/R5b））

- **目标**：参数包随快照冻结；事件因果反查（tick/实体/资源）；`worldctl explain` 输出一条因果链；归档兼容。
- **允许改**：`crates/world-store/**`、`crates/world-sim/**` 的事件/归档读侧、`tools/dev/worldctl/**`、`crates/world-sim/tests/**`、`crates/world-store/tests/**`、`jobs/R5（拆 R5a/R5b）/**`。
- **不做**：不做全量事件溯源重算；不把全量父链塞进每条事件；不重新请求模型。
- **必须成立**：
  1. 给定缺水日，输出“降雨→土壤水→产流→取水上限→作物→价格”的链；
  2. 链上每环有事件或状态证据；缺环显式报缺，不猜；
  3. 参数包哈希可复算；参数包变更会让回放拒绝而不是给出错误结论。
- **命令**：`just test-replay`；`cargo test -p world-store`；`cargo run -p worldctl -- explain ...`；`just verify`。

### R6 100–1,000 智能体、水网、市场（R6）

- **目标**：活跃人口 100–1,000；1 张供水网（水源/水厂/管网/用户，容量与压力简化但账本闭合）；1 个市场（价格与库存的可检查性加固；不做订单簿）；`docs/12` 的“管网明确不做”在本批正式反转。
- **允许改**：`crates/world-sim/**`、`crates/world-domain/**`（新单位/类型时）、`assets/content/**`、`tests/population/**`、`tests/performance/**`、UI 投影、`jobs/R6/**`。
- **不做**：不做电力网；不做多人；不做 3D。
- **必须成立**：
  1. 1,000 活人 + 1 市场 + 1 水网跑 1 年；水/钱/货三账闭合；无负库存；
  2. 水网缺水有显式事件与优先级；不得用“调整值”抹平；
  3. 性能按 `docs/10` 给场景、机器、输入规模、预热、重复次数、原始结果；
  4. `just test-population` 与 `just test-seed-scan` 结果写入 verification。
- **命令**：`just test-population`；`just test-seed-scan`；`just test-e2e`；`just verify`。

### R7 SEIR/生境与 S0–S2（R7a / R7b）

- **R7a SEIR/生境**：接触网络、感染/潜伏/恢复/死亡、医疗容量；生境斑块（面积/质量/连通性）。至少一个真实流行病学参照；生境变化能解释物种丰度。
  - **落地情况**：SEIR 已收口（facts-only A′，日级 `seir.census` + 四类转移事件，不升 schema，17 条测试）。**生境斑块判定不做**：8 个消费点没有一处读面积/质量/连通性，`area_m2`/`patch_area` 全仓零命中，`subcatchment` 复用后 `A` 恒为 0.4 使 `S=cA^z` 退化成常数。出口改判为「说清为什么不做 + 替代判据」，详见 `docs/13` §R7。
- **R7b S0–S2**：S0 宇宙背景（年龄/红移/CMB 温度）、S1 大尺度结构（统计代理）、S2 星系目录；只做目录与 LOD，不做全 N 体。
- **不做**：生命起源 ab initio、1:1 地球、多人。
- **命令**：`just verify`；SEIR 校准报告；S0–S2 同 seed 同目录的 golden。

## 7. 收口证据包

每个 job 必须有 `contract.md` 与 `verification.md`，后者至少包含：

```markdown
# <JOB-ID> 验收：<标题>

## 已实测
| 检查 | 命令 | 结果 |
| --- | --- | --- |

## 未验证
- 没跑什么，为什么，何时补

## 偏差
- 与契约不同的实现/命令/范围

## 剩余风险
- 可能出错但本批不解决的

## 设计格与证据
| cell | D | code | test | data | calibration | replay |
| --- | --- | --- | --- | --- | --- | --- |

## 绑定
| 项 | 值 |
| 记录时间 / 代码改动 / 新增文件 / 修改文件 / schema / 回滚 |
```

规则：

- 每条“已实测”必须有命令与退出码/结果摘要；不能只写“通过”。
- 未跑就是未跑；不能用“预计”“应该”代替。
- 设计格证据必须可定位（文件:行、测试名、数据集 id、报告路径、回放命令）。
- 涉及性能时另附原始输出；涉及 UI 时附目标页面与交互结果。
- 回滚点写文件清单；本副本无 `.git` 时不能写 commit 哈希。

## 8. schema / 基线变更检查单

任何 `WorldState` 布局变化，逐项确认：

- [ ] `crates/world-domain/src/version.rs` 的 `SchemaVersion::CURRENT` 升一档，并在注释写清“为什么这次是布局变化”。
- [ ] `crates/world-sim/src/state.rs` 的 `STATE_SCHEMA_VERSION` 自动跟随；`MIN_SUPPORTED_STATE_SCHEMA_VERSION` 仍等于当前（无迁移器）。
- [ ] `crates/world-store/src/snapshot.rs` 的 `SUPPORTED_SCHEMA_VERSIONS` 更新为仅当前版本。
- [ ] `tests/kernel-vectors` 金样更新（`just kernel-vectors-update`），并审查 diff。
- [ ] `tests/world-golden` 234 条向量更新（`just world-golden-update`），并审查 diff。
- [ ] `tests/population/baseline.json` 六组读数重钉；写清哪些数变了、为什么。
- [ ] `packages/contracts/src/generated/bindings.ts` 用 `just generate` 重新生成，`just check-generated` 绿。
- [ ] 前端解码器（如 `apps/studio/src/state/client.ts`）同步；缺字段必须明确报错，不能静默默认。
- [ ] 归档格式若受事件布局影响，更新 `narrative-archive` 版本与拒绝规则。
- [ ] 旧的 21 快照明确拒绝；不写“尽力兼容”的猜测式迁移。

**追加字段的硬规则**：新字段一律加在结构体末尾；不改字段顺序、不改枚举既有编码；`serde(default)` 只用于“旧 payload 读得进”的字段，但新写出的字节仍会让旧版本拒绝。

## 9. 性能与回放门禁

### 9.1 性能

- 场景：世界规模、活跃实体数、系统开关、tick 数、是否冷启动。
- 机器：CPU、内存、磁盘、操作系统；不写“本机很快”。
- 输入：seed、内容包、规则集、初始快照哈希。
- 预热：跑多少 tick 后开始计时；重复次数；取 P50/P95/P99 还是最大值。
- 原始结果：命令、输出、单位；不能只写“达标”。
- 预算以 `docs/10-performance-budgets-and-transport.md` 为准；不够就报告 backpressure，不跳 tick。

### 9.2 回放

- 同构建 + 同快照 + 同输入日志 = 同 `state_hash`；这是确定性，不是容差。
- 人口门禁的“两条臂两次跑必须逐位相同”是同一规则的特例。
- R5 起参数包必须一起冻结；参数包不同，回放必须拒绝并报差异，不能给出“近似结论”。
- 回放不得访问网络、不得请求模型、不得读当前墙钟。

## 10. 禁止项

- 禁止把设计包 Python P0.4 的 0.735、80 mm、5 个居民、25 块地当成本仓结果。
- 禁止把 facts-only 系统说成 D2；禁止在没有真实数据/校准/回放时声称 D3。
- 禁止为赶进度跳 tick、改弱断言、删失败分支、用固定假结果换绿灯。
- 禁止在 `docs/03` 追加新 job；历史账不追改。
- 禁止修改 `docs/design/world-engine-20261124/` 的数字与结论；新版另建目录。
- 禁止把“有字段/有卡片/有 UI/有单测”当成“有机制”。
- 禁止把 `docs/12` 的“管网明确不做”当当前口径；R6 之前只能写“尚未做”。
- 禁止在没有 `contract.md` 时开工；禁止一个文件两个 job 所有。
- 禁止用抽象份额与 m³ 相加；禁止把 cap/share 写成实测值。
- 禁止在权威状态里放 `f64`；禁止直接调用平台 `sin/cos/exp/ln/pow`。

## 11. 接手检查单（复制到每个 job）

```text
[ ] 已读 docs/13 §0/§4/§7 与 docs/14 §2–§6
[ ] 已读本批 contract.md，路径、设计格、目标 D 级明确
[ ] 已确认没有其他 job 拥有同一文件
[ ] 已确认本批是否动 schema/金样/人口基线/生成契约
[ ] 先写了能区分正确/错误的测试
[ ] 跑了契约里的命令，记录了命令/退出码/日期
[ ] schema/基线/契约生成物已同步（如涉及）
[ ] 144 格审计 CSV 已更新本批触及的格（R2 起）
[ ] verification.md 区分已实测/推断/未验证/偏差/剩余风险
[ ] 没有改 docs/03，没有改设计包原件
```

## 12. 与设计包《执行规范》的差异

设计包的《世界引擎-执行规范》是给 Python P0.4 的单机切片写的：5 个居民、25 块抽象地块、365 天、无存档、无 UI、无 47 系统。它不能直接管本仓的 `SchemaVersion`、快照/回放/归档、Tauri/React 边界与人口门禁。

本文件保留它的三条内核：

1. 六个运行时对象与各自的职责；
2. 十条数据铁律（真实优先、种子显式、单位显式、账本闭合、回放可解释等）；
3. M0–M8 的扩展顺序（状态/调度 → 地形/水文 → 生态 → 社会 → 水网 → SEIR → 宇宙 → 多人/模组）。

替换它的交付形态：

| 设计包 | 本仓 |
|---|---|
| Python P0.4 | Rust workspace |
| 5 个居民 | 100–1,000 个智能体 |
| 25 块抽象地块 | 48 个系统 + `WorldState` 13 字段（R4 追加 `hydro`） |
| 无存档 | 快照/回放/归档 + 冲突检测 |
| 无 UI | Tauri + React 只读投影 |
| 单机脚本 | 桌面宿主 + 边界检查 + 全量门禁 |

差异以本文件为准；设计包原件不修改。
