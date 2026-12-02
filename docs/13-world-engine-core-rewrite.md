# 13. 世界引擎核心重写：设计基线、映射与批次

> 状态：执行中（R0–R84 批次链已推进；R10 收口，R11a–R11c3 收口，R12/R13 已由 R40 复核收口，R14–R81 passed，R80 为只读 D3 审计 completed，R82 为敏感度工具 v1 passed，R83 为水文链敏感度 v1 passed，R84 为生态生产者链敏感度 v1 passed；R9 以 partial 记录、红项由 R10 收掉，2026-12-02）
> 权威：本文件定义“为什么改、改哪些、按什么顺序改”；`docs/14-execution-spec-v2.md` 定义“每批怎么验收”；`docs/03-implementation-plan.md` 只保留 JOB-0000–0122 的交付历史，不再追加。
> 设计来源：`docs/design/world-engine-20261124/`（2026-11-24 设计包，只读参照）。

## 0. 一页结论

设计包不是“又一个版本的世界引擎”，而是一把验收尺。它把“世界引擎”拆成 8 个尺度 × 18 个系统 = 144 格，要求每格说清状态、参数、边界、验收与失败模式，并把证据分成 D1（最小设计）/D2（详细设计）/D3（代码 + 真实数据 + 校准 + 回放）。按这把尺，现有仓库的强项在运行时、账本、快照/回放与回归测试；缺的是物理层、真实数据口径、语义回放和逐格证据。

因此核心重写不是推倒现有的 49 个系统，而是按 R0–R18 补四类地基：

1. **设计账**：CAP 账之外增加 144 格账，每格给 D 级与证据。
2. **数据账**：REAL / SEEDED / HYBRID 与权威顺序进入类型，不再让程序化补值冒充实测。
3. **物理账**：10 km² 小流域的水量闭合、单位换算、土壤水、产流、河道峰值与真实数据校准。
4. **解释账**：快照 + 事件因果 + 参数包，能回答“第 N 天为什么缺水”，而不只是“哈希相同”。

**当前判定：按设计包的 D3 定义，144 格中没有一格可以判 D3。** 这不是说仓库没有代码，而是说没有一格同时具备“代码 + 真实数据 + 校准 + 回放”四件证据。下面的系统级表是粗判，逐格判定在 R2 产出 CSV，粗判不替代逐格。

## 1. 权威与边界

| 文件 | 回答什么 | 不回答什么 |
|---|---|---|
| `docs/design/world-engine-20261124/` | 设计意图、144 格、卡片、十条铁律、M0–M8 | 本仓已经跑到哪一步 |
| 本文件 `docs/13` | 设计包与本仓的映射、缺口、R0–R7 批次 | 每批的逐条验收命令 |
| `docs/14-execution-spec-v2.md` | 当前执行规范：对象、契约、门禁、D3 证据包 | 设计取舍的理由 |
| `docs/03-implementation-plan.md` | JOB-0000–0122 已交付什么 | 下一步做什么 |
| `docs/06-feature-matrix.md` | 产品能力 CAP 账 | 机制/数据/校准是否成立 |
| `jobs/<JOB-ID>/contract.md` | 单批范围、路径、验收、回滚 | 跨批排序 |

设计包里的 Python P0.4（`worldsim/`、`data/real/`、`out/`）是**参照实现**：它证明 10 km² 切片、80 mm 暴雨、0.735 产流系数、语义回放这些口径可以算通，不证明本仓已经算通。任何“本仓已通过”的句子必须引用本仓的命令与退出码。

## 2. 设计包到底是什么

- **规模**：144 格（18 系统 × 8 尺度），44 格 N/A、40 格 D2、60 格 D1、0 格 D3（设计包自报）。
- **生成链**：S0 宇宙背景 → S1 大尺度结构 → S2 星系 → S3 恒星 → S4 行星系统 → S5 行星 → S6 区域/局地 → S7 文明。每层只消费上层约束，禁止跨层直接写结果。
- **六个运行时对象**：WorldState（唯一权威状态）、System（读写集 + 不变量 + 失败策略）、Scheduler（整数时钟与多速率）、EventLog（因果链）、Agent（感知→信念→需求→效用→计划→行动）、Resolver（提案校验与提交）。
- **十条数据铁律**：真实优先；种子必须显式；混合必须标出混合点；单位显式；参数可覆盖；缺数据用程序化补值并标注；禁止裸随机；禁止负库存；账本闭合；回放可解释。
- **M0–M8**：状态/事件/账本 → 调度 → 地形/气候/水文 → 生态 → 社会 → 供水网 → SEIR/生境 → 宇宙 → 多人/模组。
- **第一完整切片**：10 km²、1 年、100–1,000 个智能体、1 个市场、1 张供水网、1 个 SEIR、1 个生境。

## 3. 现有仓库基线（重写起点，历史）

> 当前值（R84）见 `docs/14-execution-spec-v2.md` 顶部：15 个 crate / 53 个出货系统 / `SchemaVersion` 40 / 208 段 / 4,241 passed。以下保留 2026-11-25 重写起点，不是当前读数。

以下为仓库内可核对的事实，来自 `README.md`、`HANDOVER.md`、`docs/02`、`docs/05`、`docs/10` 与 `crates/`：

- `crates/` 下 14 个 crate：`world-domain`、`world-gen`、`world-sim`、`world-ai`、`world-store`、`app-api`、`studio` 等；`world-domain` 无 IO、无网络、无 UI、无 Tokio/Tauri/DB 依赖。
- 48 个出货系统；九 stage（ValidateInputs → … → SnapshotBoundary）；`SystemMetaDescriptor` 已有 reads/writes/cadence/parallel_safe。
- 固定 tick；`Cadence` 已有多速率（按 tick 间隔）；并行只改计算方式，不改提交顺序。
- 复式账本：货物、钱、生物量、地块/建筑/田块/畜群/载具/矿脉；`SchemaVersion` 23（R2/R4/R5a 依次升档）。
- 快照：postcard 位置编码、内容哈希、原子保存、回放；事件 `EventEnvelope` 已有 `caused_by`（Event/Command/Proposal）与 `place`。
- 生成：L0–L6、11 个世界原型、1–64 个恒星系 × 0–12 颗行星、三级 LOD；`WorldOutput` 记 `generator_version` / `seed` / `dataset_version`。
- 测试：最近一次全量记录为 189 段 / 3,670 个测试通过（JOB-0120，见 `HANDOVER.md` §4）；本轮未重跑。
- CAP：重写起点 95 条；R19 新增 `CAP-120` 后为 96 条，R22 新增 `CAP-121` 后为 **97 条**；122 个 job 目录（历史起点）。

**以上是重写起点（2026-11-25）。2026-11-29 当时值（2026-11-30 R40 后为 `SchemaVersion` 33、206 段 / 4,004 passed，见 `docs/14` 顶部）：15 个 crate、50 个出货系统、`SchemaVersion` 31、`GeneratorVersion` 4、201 段 / 3,953 passed / 9 ignored、`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 在当前宿主 0 failed（宿主注入 `SBOX_SHARED_DATA_NAME` 的 `mcp-client` 环境白名单用例被跳过；R29 全量 Rust 与静态门禁全过；本机 `just verify` 仍在 ruff/pnpm 环境处未跑）。R23 让 `AgingSystem` 在下一个日界消费 `seir.died`，写 `being.died` + `Disease(6)`；R24 给 `BirthRow` 追加只读出生户摘要；R25 把母亲选择改成 UN WPP 2024 瑞士 7 段年龄别生育率加权；R26 在 `Society` 末尾追加 `Household` 实体；R27 追加 `marriages`/`guardians` 与 `FamilySystem`（id 53）；R28 在 `Physical` 末尾追加 `cities`，每 region 一城、默认 7 城/14 地点。R29 在 `WorldState` 末尾追加 `health`（schema 30→31）：免疫 180 天写入状态，SEIR 只避开活跃病例与未到期免疫者；分年龄 CFR 五档、按地点医疗容量折减、暴露降精力；孕产妇/婴儿死亡进入 `DeathCause::Maternal=8` / `Infant=9`；`HealthView`/`ClinicRow` 与 `worldctl info.health` 已接，不做新 UI。CAP 总数仍 97。**

**一句话：** 运行时和“可回放的状态”已经成形；缺的是“状态里的物理量与真实世界对得上”，以及“逐格证据”。

## 4. 命名映射

### 4.1 尺度：设计包 S0–S7 ↔ 本仓 L0–L6

| 设计包 | 本仓 | 关系 |
|---|---|---|
| S0 宇宙背景 | L0 `MetaPhysics` | 部分：有物理常数，无宇宙时/红移/CMB |
| S1 大尺度结构 | 无 | 缺 |
| S2 星系 | 无 | 缺（`Universe` 从恒星系起步） |
| S3 恒星 | L1 `CelestialSystem.star` | 有 |
| S4 行星系统 | L1 行星/轨道/三级 LOD | 有 |
| S5 行星 | L2 地质 + L3 气候 + L4 生物圈 | 有，但物理简化 |
| S6 区域/局地 | `Region` / `Location` / `Material` 地块 | 有，但空间只有 `x,y` |
| S7 文明 | L5 文明 + `world-sim` 社会/经济/政治 | 有，facts 多于机制 |

**决定：** 内部继续用 L0–L6 命名，不为了对齐设计包做全仓重命名；对外映射用本表。重命名只增加 diff，不增加证据。

### 4.2 六个运行时对象 ↔ 本仓模块

| 设计对象 | 本仓落点 | 状态 |
|---|---|---|
| WorldState | `crates/world-sim/src/state.rs` 14 字段（9 基础段 + `material` + `rules` + `world_ruleset` + `hydro` + `water`） | 有，单写者 |
| System | `system.rs` + `registry.rs` + `SystemMetaDescriptor` | 有，读写集与 cadence |
| Scheduler | `tick.rs` / `session.rs` / `Cadence` | 有，固定 tick；无墙钟追赶 |
| EventLog | `Narrative.events` + `EventEnvelope` + 归档 | 有，含 `caused_by`/`place` |
| Agent | `cognition.rs` + `world-ai` + `agent-runtime` | 有，但感知→计划链未全部落地 |
| Resolver | `applier.rs` + `change.rs` + `proposal.rs` | 有，提案校验后提交 |

**结论：** 六个对象不缺“名字”，缺的是 Agent 的完整决策链、EventLog 的因果查询和 Scheduler 的多速率证据；这些放进 R5/R6，不在 R0 重写。

### 4.3 18 系统 ↔ 本仓能力（系统级粗判）

判定记号：`D2*` = 有机制、参数、失败路径与测试，但没有真实数据校准；`D1+` = 有代码/字段/单点实现，但机制不完整；`D1` = 只有设计或极薄实现；`缺` = 没有。

| 设计系统 | 本仓最强证据 | 覆盖尺度 | 粗判 | 主要缺口 |
|---|---|---|---|---|
| E0 时间 | `WorldClock`、`Tick`、历法、年长 | S0–S7 | D2* | 宇宙时/红移、Gyr 尺度；历法与天文时间未接 |
| E1 空间 | `Region{x,y}`、`Location`、地块、气候参照地形剖面 | S5–S7 | D2 | 无真实经纬度/DEM/GIS；每区按气候+`y` 派生高程/坡度，距离仍是曼哈顿+地形跳数；无流域边界 |
| E2 物质/能量 | 26 种货物、质量账、配方 | S6–S7 | D2* | 无能量/功率流；水、热、燃料未作为守恒量 |
| E3 气候/海洋/水文 | 15 个气候码、季节产量、天气 | S5–S7 | D1 | **无流域、土壤水、产流、河道、峰值、用水许可** |
| E4 地质/地貌 | 矿脉、矿床、气候参照地形剖面、USLE 坡度、表土存量、水土保持改良度 | S4–S6 | D1+ | 无板块、侵蚀形态、DEM 栅格、真实流域坡度；R76 有每区高程/坡度，R77 把坡度接进 USLE，R78 给耕地表土厚度与多年折产，R79 让改良度进 `P` 因子，R80 审计判定整格无 D3 路径（E4 含未建模的地质/地貌；土壤子机制缺真实剖面/DEM/多年实测，且 P 包络与 USDA 表 13 对不上） |
| E5 生态/演化 | 47 个物种模板、生物量账 | S5–S7 | D1+ | 无个体/种群结构、演替、生境斑块、食物网 |
| E6 生命/感知/认知 | 需求、认知、记忆、技能、命理 | S6–S7 | D2* | 感知→信念→效用→计划→行动未全链；LLM 提议未入环 |
| E7 社会/人口/健康 | 人口、年龄、寿命、生育、迁移 | S6–S7 | D1+ | 无家庭/户、SEIR、医疗资源、接触网络 |
| E8 经济/技术 | 市场、贸易、货币、科技树、职业 | S6–S7 | D2* | 无真实价格校准、订单簿、信贷、企业 |
| E9 基础设施/能源/物流 | 载具、仓储、在途运输、道路抽象 | S6–S7 | D1+ | 无供水/排水/电力网、容量、压力、损耗 |
| E10 制度/治理/冲突 | 派系、政体、法律、战争、外交（事实） | S7 | D1+ | 预算/合法性/冲突升级机制多为事实记录 |
| E11 信息/文化/叙事 | 宗教、习俗、体育、叙事、归档 | S7 | D1+ | 无传播网络、舆论、审查、信息失真 |
| E12 交互/玩法 | Studio 只读投影 + 推进 | S0–S7 | D1 | 无玩家指令、建造、政策、多人 |
| E13 运行/存档/网络 | 固定 tick、快照、回放、归档、冲突检测 | 全尺度 | D2* | 无语义回放、因果查询；无多人 |
| E14 内容/素材/表现 | 内容包、JSON 校验、UI、地图 | 全尺度 | D1+ | 无 2.5D/3D、LOD 表现、资产管线 |
| E15 验证/校准/不确定性 | 3,670 测试、金样、变异、浏览器验证 | 全尺度 | D2* | **无真实数据校准、误差带、跨平台数值证明** |
| E16 创作/模组/编辑器 | 内容包编辑、导入导出 | S6–S7 | D1+ | 无模组沙箱、规则集编译、版本迁移 |
| E17 伦理/法律/安全 | capability ACL、审批、诊断 | 全尺度 | D1+ | 内容分级、PII、数据许可未成体系 |

**D3 = 0 的原因：** E13/E15 有代码和回放，但没有真实数据校准；E8 有市场，但没有真实价格校准；E3 连水循环都没有。设计包的 D3 不是“测试通过”，是“这一格能被真实世界检验”。

### 4.4 尺度级覆盖

| 尺度 | 现状 | 判定 |
|---|---|---|
| S0 宇宙背景 | 有物理常数，无宇宙时/红移/CMB | D1 |
| S1 大尺度结构 | 无 | 缺 |
| S2 星系 | 无（`Universe` 直接生成恒星系） | 缺 |
| S3 恒星 | 有光谱、光度、年龄 | D1+ |
| S4 行星系统 | 有轨道、LOD、行星记录 | D1+ |
| S5 行星 | 有地质/气候/生物圈，但物理简化 | D1+ |
| S6 区域/局地 | 有区域/地点/地块/建筑/田块/畜群/载具/矿脉 | D1+ / D2* 混布 |
| S7 文明 | 有社会/经济/政治/军事/文化事实 | D1+ / D2* 混布 |

## 5. 设计包补的四类地基（按优先级）

### 5.1 水的口径（最高优先级）

设计包的判断是：现在的水停留在一个数字 `water_bp`，而“一个数字不是水文”。要补的不是更多水字段，而是：

- **单位**：`cell_area_m2` 为 `None` 时，地块水是抽象份额，禁止与 m³ 相加；新世界默认具体面积。
- **水循环**：降雨 → 截留/蒸散 → 土壤水（容量 150 mm）→ 产流（校准 0.735）→ 深层下渗 → 河道。
- **空间映射**：25 个抽象地块 ↔ 20×50 个 100 m 单元格（每块 40 格 / 0.4 km²）；这是 P0 映射，不是实测流域。
- **峰值**：80 mm 暴雨、6 小时峰值系数 2.5、Manning 正常水深；洪水阈值 1.5 m。
- **取水约束**：`watershed_share` 与 `watershed_cap_m3` 是业务约束，不是实测值；报表必须同时给“约束前/约束后”。
- **校准**：Alptal/Erlenbach 1978–2025 中位产流系数 0.735，以及默认日雨的逐月湿干转移、160 桶经验强度分布与 15–36 天干段风险表（R11c2/R11c3 由同一流域日序列派生）；只有这两组有实测出处，土壤容量、河道宽度、坡度、Manning n、取水许可都是设计默认值或业务约束，必须标注。

**为什么先做水：** 水是空间、气候、农业、人口、疾病、基础设施的共同分母。水没口径，后面的 100 个智能体只是在一个没有水的地方排队。

### 5.2 数据出处

- REAL：实测或官方统计；必须有来源、时间、分辨率、版本。
- SEEDED：由种子程序化生成，物理自洽但不是实测；必须记 seed 路径。
- HYBRID：真实骨架 + 程序化补值；补值部分必须单独标 SEEDED。
- 权威顺序：实测/官方统计 > 作者设定 > 模拟 > 程序化补值；冲突时高权威赢，低权威只能补缺。
- 禁止：把 0.53、0.735、150 mm、8.5 m 这些数混成一个“模型参数”而不说出处。

### 5.3 语义回放

当前回放能证明“同输入同结果”；设计包要的是“能回答为什么”。最小实现：

- 快照 + 事件因果链 + 参数包（seed、版本、内容包、规则集、校准数据版本）三者一起冻结。
- 每条事件已有 `caused_by`，但缺少“按 tick/实体/资源反查因果”的查询与参数包哈希。
- 验收：给定第 N 天缺水，能列出“降雨 → 土壤水 → 产流 → 取水上限 → 作物缺水 → 产量下降 → 价格”的链，且每一环有事件或状态证据。

### 5.4 逐格证据

- 每格必须有：状态字段、参数、边界、验收、失败模式（设计卡片已有格式）。
- 每格必须有 D 级；D2 要能指出代码、参数、失败路径；D3 要再加真实数据、校准记录、回放。
- 新增系统必须登记设计格与 CAP 两边；只登记 CAP 不允许开工。

## 6. 设计包与现有文档的冲突

| 冲突 | 现有写法 | 重写口径 |
|---|---|---|
| 水/管网 | `docs/12` §2 写“电网/管网：明确不做” | R6 把供水网列为 M5 必做；`docs/12` 保留为历史设计，不追改，另加指向本文件的注记 |
| 空间 | 只有 `Region{x,y}`，曼哈顿距离 | R2/R3 引入具体面积与子流域；真实 GIS 另立数据批次 |
| 完成标准 | CAP + 测试数量 | 追加设计格 + D 级；测试数量不再等于完成度 |
| 文档追加 | `docs/03` 已写到 122 个 job | 停止追加；本文件与 `docs/14` 接管后续计划 |
| “已交付” | 多处把 facts-only 系统写成部分交付 | 重写批次完成后逐条重判；本文件不追溯改旧账 |

## 7. R0–R7 批次

排序原则：先口径、后物理、再接入、再解释、最后扩容。每批一个 job，一个 job 一个所有者；并发 job 不得拥有同一文件。

### R0 设计基线入库（JOB-0123，已收口）

- 范围：设计包整包入 `docs/design/world-engine-20261124/`；本文件、`docs/14`、ADR-0004；`AGENTS.md` §0 纠错；README/HANDOVER/docs/02/docs/03/docs/06/docs/09/docs/12 入口。
- 代码：无（`provenance` 与水量单位是下一批 JOB-0124，R1）。
- 出口：设计包可离线查；入口文档不再说“蓝图阶段、无可运行代码”；JOB-0123 `verification.md` 记录实测命令。
- 不做：不改任何系统行为、不升 schema、不重钉基线。

### 7.1 R1 数据溯源与显式水量单位（JOB-0124，已收口）

- 范围：`crates/world-domain/src/provenance.rs`（REAL/SEEDED/HYBRID、权威顺序、来源/分辨率/版本校验）；`units.rs` 增加 `Millimetres` / `SquareMetres` / `CubicMetres` 与“深度×面积→体积”的显式换算。
- 出口：单测覆盖来源缺失、种子缺失、权威冲突、单位换算（80 mm × 10 km² = 800,000 m³）；`cargo test -p world-domain` 通过；不改变任何快照字节。
- 不做：不把 provenance 写进 `WorldOutput`（那是 R2）；不引入 IO。

> **批次索引**：R0（§7）→ R1（§7.1）→ R2（本节）→ R3 → R4 → R5 → R6 → R7 → R8 → R9 → R10 → R11a → R11b → R11c1 → R11c2 → R11c3 → R12 → R13 → R14 → R15。R1 因为要单独讲 provenance 与单位，写在 §7.1 而不是 §7 里，编号没有断。R11c2、R11c3 与 R12 见 §R11/§R12，R13–R15 见 §R13/§R14/§R15。

### R2 S0–S7 种子链与 provenance 接线（JOB-0125）

- 范围：`world-gen` 的 `root_seed` 路径（S0→S7 每层派生 key）、`WorldOutput` 追加 provenance 段（逐层/逐数据集，不逐值）、`GeneratorVersion` 升档；S0–S2 先做“目录 + 统计代理”，不做全 N 体。
- 设计账：产出 `docs/15-144-grid-audit.csv`。**列定义以 `docs/14` §5.1 的那一行 CSV 表头为唯一权威**（原写「第 144 行」，但文档会随批次增删行而漂移，校验脚本已改为按内容定位）（现为 15 列：`cell_id,scale_id,scale,system_id,system,design_status,project_level,code_evidence,test_evidence,data_evidence,calibration_evidence,replay_evidence,gap,next_batch,updated_on`）；本文件不复制那行，避免两处手工同步。
- 出口：同 root_seed + 同 dataset 同世界哈希；改任一层 seed 路径，下游必变；旧世界明确拒绝或迁移；金样重钉；CSV 覆盖 144 行且每行有证据或缺口。

**R2 实际完成度（2026-11-27 更新：代码那一半已交付，验证见 `jobs/r2-seed-chain/verification.md`）**

| R2 范围项 | 状态 |
|---|---|
| 设计账：144 格审计 CSV | **已完成**，15 项校验全过；S0–S2 相关 9 行的 `code_evidence` 已回填新种子层行号 |
| `WorldOutput` 追加 provenance 段 | **已完成**——`crates/world-gen/src/provenance_section.rs`，字段追加在 `feedback` 之后 |
| `world-gen` 的 S0–S7 种子链 | **已完成且真接线**——`seeds.rs` 追加 `COSMOS_LEVEL`/`LARGE_SCALE_LEVEL`/`GALAXY_LEVEL`/`REGION_LEVEL`/`CIVILIZATION_LEVEL` 与 `Scale`/`LayerSeeds`，七层消费方各用自己那层的种子开流 |
| `GeneratorVersion` 升档 | **已完成**——`version.rs:29` 由 2 升到 3 |
| 金样重钉 | **已完成**——234 行两次 diff：先 66 行（只 digest + version），再接种子链后 186 行 |

出口项「改任一层 seed 路径，下游必变」**已由测试证明**：`crates/world-gen/tests/provenance_section.rs` 的 `changing_one_layers_seed_changes_the_output` 同根种子、只改 S0..S7 任一层派生结果，断言 `WorldOutput` 字节必变；`changing_a_downstream_seed_leaves_the_upstream_layers_untouched` 反向证明改写是层内的。

**收尾重钉（2026-11-27）**：`crates/app-api/src/materialise.rs:1090` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 已重钉为 `a4faaafb…`（内容摘要变化，不是布局变化，`SchemaVersion` 仍 22），`cargo test -p app-api` 转绿；`tests/population/baseline.json` 六臂基线与哈希已按新世界内容重钉，带宽数值一条未动。

**R2 的 `outside_frontier_absolute` 已裁决（2026-11-26）：2 → 4。** 不是为了让红灯变绿。新布局下 `tropical_savanna` 两站点在 **forage 关闭的四个臂**上各死 3–4 人（trade_off / trade_on / movement_on 各 4+4，nature_live 3+3），而 **forage 打开的两个臂零死亡**——死亡完全由 forage 开关决定，确定性，不是噪声。这条检查的原意（`tests/population/src/lib.rs:542-544`）是抓「一个错过几十人的萨瓦纳」，4 人占该臂总死亡的 2.6%–6.0%，不是几十。抬到 4 之后它仍抓得住东西：新地点出现任何死亡由 `lib.rs:413` 直接判红，已有地点由 `location_deaths_absolute=4` 逐地点钉住。理由全文写在 `baseline.json` 的 `outside_frontier_reason` 里。

**审计表落地情况**：144 格已按 §5.1 的 15 列产出并通过 15 项校验（表头逐字一致、`cell_id` 全覆盖、证据指针 407 处全部存在、五个证据列无空格子）。分布 **D1 81 / D2 19 / D3 0 / N/A 44**（2026-11-28 当前 CSV；R2 首版为 84/16，R7b 与 R9 回填后变了）。

三条判读要点，后面改这张表时必须守着：

1. **`project_level` 没有「缺」这个值**。§5.1 明文只允许 `N/A`/`D1`/`D2`/`D3`；没有代码证据的格判 `D1` 并在 `gap` 里写清缺什么。首版曾把 14 格判成「缺」，属规程违规，已纠正。
2. **14 个原判「缺」的格其实是两种**，`gap` 措辞必须能区分：
   - **A 类（S5/E6–E11，6 格）**：实现已在，缺的是**行星级聚合口径**——`population_total`(`society.rs:419`)、市场、物流这些都写在唯一那颗行星上，S5 缺的是按月/按文明层的统计口径。
   - **B 类（S2/E5、S3/E3、S3/E5、S4/E3、S4/E4、S4/E5，6 格）**：该尺度**特有理量零实现**——`power_spectrum`/`solar_wind`/`radiation_belt`/`space_weather`/`core_mass` 全仓零命中。
   把两类统一写成「缺」会让表变成 76 个同质 D1，那才是真正失去诊断力。
3. **跨尺度通用的能力（E13 运行/存档、E15 验证/校准）在 8 个尺度共享同一份证据**。判 `D2` 是成立的（该能力本身有代码+测试+失败路径），但 `gap` 必须写明「证据为该能力的全局验证，未在本尺度单独复验」，否则 8 格同证据会被读成 8 份独立验证。
4. **D3 当前是 0 格，这是真的**。全仓没有任何一格同时具备代码、真实数据校准与回放证据；`crates/world-hydro` 的 Alptal 0.735 是唯一实测常数，而且是**年尺度**值，外推到单场暴雨属于外推。
5. **E15（验证/校准）八格判 D1 不判 D2**。设计卡原文要求「Planck 参考→误差→敏感度，输出参数误差表」「关键参数 1σ 内」，而代码里 `planck_constant` 只是 `Fixed::from_whole(1)` 一个常数，全仓 `sensitivity` 的命中全在无关测试里，没有任何误差表或敏感度计算。曾引用的 `frozen_vectors` 证明的是 world-math 数值可复现，那是 E15 的**前置条件**，不是 E15 本身。
- 不做：不生成真实星系图、不做 1:1 地球。

### R3 10 km² 水文物理核心（JOB-0126）

- 范围：新纯 crate `world-hydro`（无 IO/无网络/无时钟）；整数微米/毫米单位；20×50 单元格、每格 100 m、土壤桶 150 mm、初始 60 mm；暴雨 80 mm、6 小时峰值、Manning 正常水深；25 块子流域映射；Alptal 0.735 校准；**可运行入口是 `crates/world-hydro/src/bin/hydroctl.rs`**（`cargo run -p world-hydro --bin hydroctl`）。原计划挂在 `worldctl hydro` 下，但 `tools/dev/worldctl/**` 不在 R3 边界内，故落在 crate 自带的 bin；两者输出同一份报告，若将来要统一到 `worldctl` 子命令，是独立的一批。
- 出口：水量闭合误差 0（整数换算内）；同输入同哈希；80 mm 产流 ≈ 800,000 m³（允许显式舍入）；峰值/水深可复算；校准报告写明“只有 0.735 是实测，其余是设计默认”。
- **落地情况（2026-11-26）**：25 条测试全过，水账误差 **0 µm**；80 mm × 10 km² 产出 **588,000 m³**（= 800,000 × 0.735），报表舍入量 0 mL；6 小时峰值 68.06 m³/s、正常水深 2,741 mm。校准账（R3 当时）：**实测 1 条**（`ALPTAL_RUNOFF_PPM`，来源 EnviDat `10.16904/envidat.380`，48 年年径流系数中位数）、**设计默认 11 条**、**本仓选择 4 条**；R11b 之后另有默认日雨一组实测（`572‰ / 21 mm`），但 R3 的常数表本身未变。判定 **D2，不是 D3**——0.735 是年尺度值，外推到单场 80 mm 暴雨属于外推。
- 不做：不接 `world-sim`（R4）；不做真实 GIS 导入。

### R4 水文接入 world-sim（JOB-0127）

- 范围：`WorldState` 追加 `Hydro` 段；`HydrologySystem` 按日/多速率运行；`SchemaVersion` 22；`SUPPORTED_SCHEMA_VERSIONS`、kernel-vectors、六组人口基线、物化哈希、UI 投影同步。
- 出口：1 年 365 天跑通；水账闭合；同 seed 同 `state_hash`；缺水事件可查；旧快照拒绝。
- 不做：不做供水网（R6）；不做真实流域边界。

**R4 已收口（2026-11-26）。** 证据包：[`jobs/r4-hydro-in-world-sim/`](../jobs/r4-hydro-in-world-sim/)。关键结果与仍缺的项：

| 出口 | 状态 |
|---|---|
| 1 年 365 天跑通 + 水账闭合 | ✅ `a_full_year_of_water_closes_with_zero_error`，365 日逐日账平，年账容差 0，实测 0.29 s |
| 同 seed 同 `state_hash` | ✅ |
| 旧快照拒绝 | ✅ 两条测试（通用探针 + 专钉 schema 21） |
| 缺水事件可查 | ⚠️ **没有落点**。系统按设计不发事件；只能从状态侧数「低于蒸散目标的格数」，没有时间维度。**这条要等 R5 的 `worldctl explain`** |

**R4 之后可以立刻开工的两批**（互相独立，文件不重叠）：

| 批次 | 内容 | 为什么现在能做 |
|---|---|---|
| **R2 代码那一半** | 种子链真接线 + `provenance` 段 + `GeneratorVersion` 2→3 | 设计已出（`jobs/r2-seed-chain/design.md`），边界只在 `crates/world-gen/**` 与金样 |
| **R5a** | 校准数据版本冻结、`caused_by` 贯通、归档 v3、`worldctl explain` 骨架 | 纯加法，不依赖 R6 的任何决策 |

**必须排队的**：R5b（六环全链）等 OPEN-34 + R6；R6 自己会再升一次 `SchemaVersion`；R7b 等 R2 的种子链。

### 一条排期硬约束：`tests/population/baseline.json` 是三批的公共写点

**R2、R5a、R7a 这三批都会让 `tests/population/baseline.json` 的六组 `state_hash` 变**，原因各不相同但都成立：

| 批次 | 为什么会动它 | 链条 |
|---|---|---|
| R2 | `WorldOutput` 字节变 → `world_id` 变 | `materialise.rs:15-17` 取 `blake3(postcard(WorldOutput))` 前 16 字节 → `state.meta.world_id` → `state_hash`（= `blake3(postcard(WorldState))`，`projection.rs:163`） |
| R5a | `WorldMeta` 追加字段 → postcard 布局变 | `state.rs:242` 明写「字段顺序即 wire 格式」 |
| R7a | 新系统写事件 → `narrative.events` 变 | 事件是 `WorldState` 的一部分 |

**结论：这三批不能并行。** 同一时刻只能有一批持有 `baseline.json`，否则两批各自重钉出来的哈希互不承认，而 `just verify` 里没有这条门禁（它在 `just test-population` 里，约 56 秒），冲突会拖到很久之后才暴露。

顺序建议：**R2 → R5a → R7a → R6 → R7b**。R2 先行的理由是它的改动面最不可逆（会让 33 个世界的内容真的变，金样 186 行重钉）；R5a 只动元数据；R7a 是纯加法的新系统；R7b 垫底，因为目录一旦进 `WorldOutput`，`world_id`→`state_hash`→金样与人口基线全要再重钉一遍。

**R2 实测证实了这条约束**（2026-11-26）：种子链真接线之后，`tests/population/baseline.json` 漂了 **76 处、六个臂全中**，世界布局本身也变了——基线里 `oceanic site 1/2`（各 9,366 / 9,359 谷）消失，换成了 `mediterranean site 1/2`。根因是气候层从"根种子"换成 `layer_seeds.planet`，而气候本来就属于行星。六臂的恒等式 `1000 + births − deaths = alive` 全部仍成立，同臂两次运行哈希逐位相同。

这条事实的教训：**「只改元数据不会动内容」是错的直觉**。种子链在语义上是元数据（一个 u64 换了派生路径），在效果上却重排了整颗行星的气候带。

三条必须记住的事实：(a) 水文目前**只写不读**——作物需水与居民供水都没接，所以它对人口/经济/叙事的可见影响是 0，六组人口基线读数一位未动；(b) 雨量 35% 日概率与 1–40 mm 幅度是**设计默认**，本仓唯一实测常数仍是产流系数 0.735 且是年尺度；(c) 生产代码里**产流被丢弃**（`hydrology_system.rs:139-141` 用 `?` 丢掉 `Vec<CellFlux>`），这是 R5/R6 要补的接线。

> R11b 之后，上面 (b) 已不成立：默认日雨改为 `572‰ / 21 mm`，由 Alptal 48 年日序列反解；但 (a) 在 R4 当时是事实，(c) 的接线由 R5b/R6 补上。不要把 R4 的历史描述当成当前口径。


### R5 语义回放（JOB-0128）

- 范围：参数包（seed/生成器版本/内容包/规则集/校准数据版本）随快照冻结；事件因果反查（tick/实体/资源）；`worldctl explain` 输出一条因果链；归档与新事件格式兼容。
- 出口：给定缺水日，输出“降雨→土壤水→产流→取水上限→作物→价格”的链；链上每环有事件或状态证据；回放不重新请求模型。
- 不做：不做全量事件溯源重算；不把因果链塞进每条事件。

**可行性分析已出**：[`jobs/r5-semantic-replay/analysis.md`](../jobs/r5-semantic-replay/analysis.md)（只读分析）。**结论是 R5 不能按上面那个出口一次做完，要拆成 R5a / R5b。** 六环实测判定（逐条有 `文件:行号` 证据）：

| 环 | 判定 | 缺口所在 |
|---|---|---|
| 降雨 | 部分 | `hydrology_system.rs:175-198` 由 RNG 现算，既不写状态也不发事件 |
| 土壤水 | 状态有，事件空 | `basin.rs` 的 `soil_um` 在快照里，但只发 `Mutation`，不是事件 |
| 产流 | **空** | `hydrology_system.rs:139-141` 用 `?` 把 `Vec<CellFlux>` **整个丢了**；`Basin` 无此字段 |
| 取水上限 | **空** | OPEN-34 判给 R6；`grep watershed_cap_m3 crates/` 命中 0 |
| 作物 | 部分 | `farming_system.rs:322-338` 的 `water_supply_bp()` 三分支全是常数，该文件 `hydro` 零命中 |
| 价格 | 存在 | `market_system.rs:97-138` 是库存纯函数，但上游三环断着 |

**六环里 1 环存在、2 环部分、3 环空。**（这是分析当时的判定；R6 与 R5b 之后已改变，见下）

**六环现状（2026-11-27，R6 收口 + R5b 开工后）**：

| 环 | 状态 | 由谁补齐 |
|---|---|---|
| 降雨 | ✅ 有（不进状态，由 RNG 现算） | — |
| 土壤水 | ✅ `state.hydro.basin` | R4 |
| 产流 | ✅ `state.water.runoff_ml_day[25]` | **R6** |
| 取水上限 | ✅ `share_ppm` + `watershed_cap_ml_day`（业务约束，非实测） | **R6** |
| 作物 | ✅ **已通**（`water_supply_bp` = 上限 × 满足率） | **R5b** |
| 价格 | ✅ 库存纯函数 | — |

**六环全部接通（2026-11-27）。**

**但六环接通不等于模型对了。** R5b 的年度实测（365 天）暴露一个结构性缺口：

| 指标 | 实测 |
|---|---|
| 零产流天数 | **238 / 365 = 65%** |
| 满足率分布 | **双峰**：满额 127 天、一滴没有 238 天、**部分供给 0 天** |
| 平均满足率 | 3,479 bp（34.8%） |
| 单日收成 | 0 … 3,360 g |

**65% 不是异常**：`RAIN_CHANCE_PER_MILLE = 350` 决定了 `1 − 0.35 = 65%`，它只是参数本身。

> 这一段是 R5b 的历史读数。R11b 把频率改成 572‰ 之后，同一测试在 2026-11-28 重跑为「零产流 158 天（43%）、部分供给 365 天、平均满足率 8,215 bp、收成合计 24,077,530 g」；「部分供给 0 天」这个 R8 之前的结构缺口已经被真实降雨频率填上，但取水许可 13,699 m³/日 成为天天约束。新读数见 §R11b 与 `crates/world-sim/CALIBRATION.md` §2。


**真正的问题是「部分供给 0 天」。** 供给池只来自当天产流（`water.rs:430-434` 每天整列覆盖 + 清零），所以「下雨就够分、不下就一滴没有」，中间档在结构上不可能出现。**这个 0 就是没有跨日蓄水的指纹**——加了水库它必然非零。

对照之下 `state.hydro.basin` 的土壤水**是有存量的**（1,000 格桶能跨日留住）。同一个世界的两块水，一块能存一块不能，而作物喝的是不能存的那块。

**R8 已补上跨日蓄水（2026-11-27）。** `WaterNet` 末尾追加 `stored_ml` / `storage_capacity_ml`（各 25 块），`SchemaVersion` 24 → 25。取水改成「当天产流 + 昨天库存」，产流溢出容量的才进河道。

| 指标 | R5b（无蓄水） | R8（有蓄水） |
|---|---|---|
| 满额天数 | 127 | **365** |
| 一滴没有 | 238 | **0** |
| 平均满足率 | 3,479 bp | **10,000 bp** |
| 单日收成 min | 0 g | **600 g** |
| 部分供给天数 | 0 | **0（仍未达成）** |

**最硬的一条自洽证据**：R8 重钉后的六臂 48 条 `grain_by_location` **全部上升**，与 R5b 那次**全部下降**方向正好相反；而且与 R6 收口时（既无接水也无蓄水）的基线逐条比对，**84 个值里 72 个逐位相同**，只有 12 条差 4 克左右（水库放水的取整）。这说明蓄水做的正是「把雨天的水搬到旱天」，没有多给也没有少给。

**「部分供给」仍是 0 天**：默认库容按取水许可定（90 天 ≈ 2.9×10¹⁰ mL/块），比日需求大七个数量级，库永远灌满、永远抽不干。那条路径在结构上是通的（压小库容后连旱四天依次走过 满额 → 部分 → 一滴没有），但默认场景出不来。要让默认场景出这一档，得把库容锚点从「许可」改成「需求」——**那是产品决定**，已记入 `docs/11` §3.0。

**（2026-11-28 补记）R9 把农业需水抬到 1:1 之后，取水许可第一次成为约束，默认场景的「部分供给」已不再是 0 天**：`crates/world-sim/src/farming_system.rs:874-877` 用 `full_days < days` 钉住「不该全年喝饱」。这一档不再只能靠改库容锚点出现；现在反过来是许可是否够用的问题（OPEN-34 待裁决）。上面「仍为 0 天」是 R8 当时的事实。

拆批依据（两条硬理由，不是「太难所以缓」）：

1. **产流要落状态就得给 `Hydro` 加字段**（字段顺序即 postcard 编码顺序），也就是升 `SchemaVersion`；而 R6 接供水网自己也要升版。两批各升一次 = 两次「旧快照一律拒绝」，排期必须合并考虑。
2. **取水上限由 OPEN-34 定义**（最晚决策点 R6）。R5 自己发明一个 cap 就是提前替 R6 做了不可逆决定，违反 `AGENTS.md` §2。

| 批次 | 内容 | 现在能做吗 |
|---|---|---|
| **R5a** | 校准数据版本语义冻结、`caused_by` 贯通、归档 v3、`worldctl explain` 骨架（缺环显式报缺） | **能**，纯加法 + 一次升版 |
| **R5b** | 六环全链的最后一环：作物接水 | **已开工**（2026-11-27）。产流与取水上限已由 R6 落地，只剩「水进收成」这一环 |

R5a 不是 R5b 的减配版，是它的前置条件：R6 验证「水/钱/货三账闭合」时，没有因果链就只能靠 diff 猜。

**R5a 代码已落地并全绿（2026-11-27），证据包 [`jobs/r5a-parameter-pack-and-causality/`](../jobs/r5a-parameter-pack-and-causality/)。**

| 交付项 | 状态 |
|---|---|
| 校准数据版本冻结 | ✅ `WorldMeta.calibration_digest: [u8; 32]`，`SchemaVersion` 22 → 23 |
| `caused_by` 贯通 | ✅ 三类事件补了因果边（饿死←出生、收成←出生、载具到站←出发），其余显式报缺 |
| 归档 v3 | ✅ `FORMAT_VERSION` 2 → 3，记录追加 `caused_by` |
| `worldctl explain` | ✅ 第七个子命令，六种 link 状态 |

**lead 独立复跑的关键证据**（不是引用它的自述）：

| 项 | 实测 |
|---|---|
| `just verify` 全链 | **exit 0**，195 段 / 3,761 passed / 0 failed |
| 校准摘要随常数变 | `51cd37f1…` → 改 `GRID_COLUMNS` +1 → `6536018c…` |
| 参数包不符被拒 | 退出码 1，消息里期望值与实际值两个摘要都在 |
| schema 22 快照被拒 | 走 `read_snapshot` **真入口**，断言 `found == 22`、`supported == [23]` |
| 归档 v1/v2 被拒 | 头部即拒，`UnsupportedFormat` |
| `explain` 真实输出 | 缺环（`missing`）与未决（`open` + OPEN-34）两种 link 都实测到 |
| `just test-population` | exit 0；六臂计数**一位未变**，只有六条 `state_hash` 换 |
| **真改常数 → 旧世界被拒**（lead 补做） | 把 `ET_BASE_UM` `2_000`→`2_001` 重新构建，旧世界被 `explain` 以**退出码 1** 拒绝（`51cd37f1…` vs `65ccfc04…`）；改回后又能读。**这条原本是它自己标的推断，现已升级为实测** |

**两条实现时修正了我的方案的地方**（它做得更好）：

1. **摘要落点**：我原建议 blake3 进 `world-hydro`，但 `docs/dependency-rules.json` 给它的允许依赖只有 `world-domain`。改成拆两半——`world-hydro::calibration::catalog_encoding() -> Vec<u8>` 只做规范化编码不含哈希（保持纯 crate），摘要由已有 blake3 的 `world-sim` 算。
2. **`CausedBy::Command` 仍然断**：全仓没有 command 输入日志落盘，`explain` 如实报 `broken` 而不是假装追得到。

**`explain` 的六种 link**（比 `docs/14` 要求的多两种，都是必要的）：`evidence` / `missing`（无因果边）/ `broken`（指向 command 无持久化记录）/ `open`（未决 OPEN-34）/ `dangling`（指向的事实已被裁剪或归档）/ `truncated`（到 `--depth` 上限，**绝不把「没追到」写成「没有因」**）。

四件交付：校准数据版本冻结（`SchemaVersion` 22 → 23）、`caused_by` 贯通、归档 v3、`worldctl explain` 骨架。

**开工前已定的设计点**（由 lead 核实并写进任务书，实现者可否决但须说明理由）：

| 问题 | 依据 | 决定 |
|---|---|---|
| 校准摘要怎么取 | `calibration.rs:158` 的 `CATALOG: &[ConstantNote]`，每条五个字段全部静态可拼 | 取全体规范化 blake3 摘要，32 字节，进 `WorldMeta` 末尾 |
| **摘要落点（实现时修正）** | `docs/dependency-rules.json` 给 `world-hydro` 的允许依赖只有 `world-domain`，blake3 进不去 | **拆两半**：`world-hydro::calibration::catalog_encoding() -> Vec<u8>` 只做规范化编码不含哈希（保持纯 crate），摘要由已有 blake3 的 `world-sim` 算。比原方案干净 |
| 为什么不记手写修订号 | — | 改数不改号就查不出来，那是假门禁 |
| `CausedBy` 够不够用 | `envelope.rs:457` 三个变体 `Event`/`Command`/`Proposal` | 够用，不改定义 |
| 归档版本在哪改 | `archive.rs:126` `FORMAT_VERSION: u16 = 2` | 改该常量 + 编码器；旧字节一律拒绝，不迁移 |

**两条已知的坑，写进任务书防止实现者走偏**：

1. `CausedBy::Command` 指向的 `CommandId` **没有任何持久化实体**，追过去就是断的。要么补一条 command 输入日志落盘，要么在 `explain` 里标为「断」，二选一并写清理由。
2. 取水上限这一环由 OPEN-34 判给 R6，`explain` 遇到它**只能报「未决」**，不许自己发明一个 cap。

另有两处必须记的事实：(a) 归档**根本不存** `caused_by`（`archive.rs` 里该词零命中），归档后是永久丢失而非读不到；(b) 跨进程回放里 `session.landed` 会被 `clear()`，AI 决策的变更集是丢的，回放能通过是因为基线快照已含其结果。

### R6 100–1,000 智能体、供水网、市场订单（JOB-0129）

- 范围：人口基线从现有规模扩到 100–1,000 活跃个体；供水网（水源/水厂/管网/用户，容量与压力简化但账本闭合）；市场机制（价格与库存的可检查性加固；不做订单簿，见下方裁决 8）；`docs/12` 的“管网不做”在本批正式反转。
- 出口：1,000 活人 + 1 个市场 + 1 张水网跑 1 年；无负库存；水/钱/货三账闭合；性能预算见 `docs/10`。
- 不做：不做电力网、不做多人。


**R6 已收口（2026-11-27）。** 证据包 [`jobs/r6-water-grid-market/`](../jobs/r6-water-grid-market/)。`SchemaVersion` 23 → 24（`WorldState` 末尾追加第 14 字段 `water: WaterNet`）；产流从 `hydrology_system` 接住并汇总到 25 块子流域；水账（取水/供水/漏损/缺口/进河道）365 天零容差闭合；`docs/12` 的「管网不做」已按边界反转（供水**账**做了，电网/真实流体/热量传导仍不做）。

**R6 的可行性分析**（收口前）：[`jobs/r6-water-grid-market/design.md`](../jobs/r6-water-grid-market/design.md)（只读分析，679 行）。五条结论：

1. **水网要升 `SchemaVersion` 24，但只追加「水账」段，不建管网实体。** `docs/12:213` 把「电网、管网、真实流体、热量传导」四件事绑在同一句里，R6 只能反转其中第一件。压力、管径、拓扑求解属于「真实流体」；**伪造一个没人能验证的压力场，比不做更糟**。「压力简化」的正确含义是不做。
2. **补产流的成本比想象的贵。** 丢掉 `Vec<CellFlux>` 只是表面（`hydrology_system.rs:137-141`）；真正的缺口是 `Location` 与 20×50 网格、25 块子流域**完全没有映射**——`grep subcatchment crates/world-sim` 只命中 1 处，而且是注释。即使产流写进状态，也送不到任何人手上。
3. **市场不做订单簿。** 不是因为难，是因为现在「同库存同 tick 数就报同一个价」是确定性审计里唯一可检查的性质（`market_system.rs:18-26` 明写放弃了价格记忆）。订单簿引入路径依赖会让这条判据失效。更根本的是需求侧没有载体：`Being` 只有六个字段，没有预算与偏好，挂不了买单。**做一个空转的撮合器，比不做更糟。**
4. **「萨瓦纳有粮而饿死」查清了触发条件但没定论。** 六臂分布是：`forage: false` 的四臂各死 3–4 人，`forage: true` 的两臂零死亡——**死亡完全由 `forage` 开关决定**。原因是 `Forage` 每 tick 只解 20 bp 饥饿（`needs_system.rs:56`），而 `Idle`/`Move` 涨 50 bp（`:50`）；真正喂饱人的只有 `ConsumptionSystem`，而 `forage: false` 恰好清空了它在市场之外的兜底来源（`census.rs:701-710` 把 `food_stock` 与 `regen_per_tick` 都置零）。
5. **1,000 活人 ≠ 1,000 活跃个体。**「活跃」在本仓没有定义。文档给了可计算的定义（非 `Idle` 意图 + 窗口内状态变化，W = 1 世界日），但**没有跑过**，所以现状到底是多少不知道。

**两处由 lead 裁决的冲突**：

| # | 冲突 | 裁决 |
|---|---|---|
| 8 | `docs/13:361` 与 `docs/14:244` 都写「市场订单（供需撮合）」，但分析判断不做订单簿 | **改文档措辞，不做订单簿。** 理由：需求侧没有载体（`Being` 六字段无预算无偏好），做出来是空转撮合器。R6 的市场部分改为「价格与库存机制的可检查性加固」 |
| 9 | R7a 的 SEIR 不升版，但生境斑块要搭 R6 的升版车 | **R6 独占 23 → 24。** 生境斑块若要做，等 R6 落地后另行升 25。理由：一次升版只装一个乘客，出问题好回滚 |

### R7 SEIR/生境与 S0–S2 宇宙（JOB-0130 / JOB-0131）

- R7a：SEIR（接触网络、感染/潜伏/恢复/死亡、医疗容量）、生境斑块（面积/质量/连通性）。

**R7a 的 SEIR 已收口（2026-11-27），生境斑块未做。** 证据包 [`jobs/r7a-seir-habitat/`](../jobs/r7a-seir-habitat/)。

| 项 | 结果 |
|---|---|
| 路线 | **facts-only A′**：四类转移事件 + 每天一条 `seir.census`，**不加 `WorldState` 字段、不升 `SchemaVersion`** |
| A′ 前提 | `the_live_window_holds_a_whole_case` 钉住「最长病程 ×4 < `DURABLE_KEEP`」，谁调长病程它先红 |
| A′ 生效 | `the_fold_survives_archived_transitions`：2000 病例 / 6000 转移（3×保留窗）折叠正确，**且带反证**（删掉 census 折叠出错） |
| 新 id | `SystemId::new(52)`，`ResolveDomains`，读 Meta+Society，写 Narrative |
| 每 tick 上限 | 实测 1000 being 挤一处跑 240 tick，单 tick 最多 **5** 条（上限 9） |
| 不写 `alive` | 960 tick 断言从不发 `SetBeingAlive`——SEIR 病死只作为事实，不翻标志 |
| 校准 | 一手来源核实：WHO 潜伏期 1–4 天、Chowell 2008 R0 1.3(0.9–2.1)、Taubenberger & Morens 2006 CFR >2.5% |

**`seir.census` 是全世界一条，不是按地点一条。** 基线 `locations = 14`，按地点就是每天 14 条，直接冲掉「每类每 tick ≤2」。按地点的流行病学需要面积/连通性/通勤这类空间模型，那是**生境斑块**的活，而它必须升版。

**一条流程规则（R7a 用一次事故换来的）**：凡是「读文件 → 按索引切片 → 写回同一文件」的批量改写，**写回前必须先 `Copy-Item` 一份到 `.tmp/`**。仓库没有 `.git`，这是唯一回滚点。R6 与 R7b 并行开工前，lead 已把 `<code>baseline.json</code>`、<code>world-golden.txt</code>、<code>kernel-vectors.txt</code> 与 <code>registry_validation.rs</code> 各存了一份到 <code>.tmp/backup-*</code>。

**一处必须记住的破坏**：`crates/world-sim/tests/registry_validation.rs` 在重钉冲突集时被整段覆盖（切片结束索引算成 `0`），仓库无 `.git`，从 `target/debug/deps/*.exe` 的测试名重建。**第 431 行之后 9 个测试函数上方的中文注释永久丢失**，断言强度未变（10 个测试名逐字一致、924 条冲突数对）。这条记录在 `verification.md` §6，是仓库里唯一的痕迹。
- R7b：S0 宇宙背景（年龄/红移/CMB 温度）、S1 大尺度结构（统计代理）、S2 星系目录；只做目录与 LOD，不做全 N 体。
- 出口：SEIR 参数与真实流行病学参照对齐（至少一个参照）；生境变化能解释物种丰度；S0–S2 同 seed 同目录。

**生境斑块的判定：不做，不占一次升版（2026-11-27）。** 当时的说法是「不升 `SchemaVersion` 25」；后来 25 被 R8 的水账蓄水用了，这里改成正面的表述，避免与现状冲突。分析见 [`jobs/r7a2-habitat-patch/design.md`](../jobs/r7a2-habitat-patch/design.md)。四条依据都经 lead 核实：

| # | 依据 | 实测 |
|---|---|---|
| 1 | 生境只有 8 个消费点，**没有一处读面积/质量/连通性** | `shares_habitat` 3 处（`race.rs:191`、`predation.rs:113`、`nature_life_system.rs:157`）+ `habitat()` 5 处，全只读一个 region id |
| 2 | `area_m2`/`area_km2`/`patch_area`/`habitat_area` **全仓零命中** | 四个关键词全 0 |
| 3 | **`subcatchment` 可免费复用，但不足以支撑 `S = cA^z`** | 每块 0.4 km² 是**常量**，`A` 恒为 0.4，公式退化成常数 |
| 4 | 升版代价：机械动作少，重钉是真代价 | `world-golden` **不依赖 `world-sim`**（`tests/world-golden/Cargo.toml`），所以金样不动；kernel-vectors 动 4 行；六臂哈希 + 物化哈希 + 144 格 3 行 |

**为什么不硬做**：为**一个用途**（杂交门槛）升第四次 schema，换来的唯一语义是「派生变存量」，而这个用途根本不需要存量。**「有现成的空间事实所以顺手做个 `S=cA^z`」是自欺**——`A` 是常量时那个公式什么也解释不了。

**`z` 未核实**：分析时 `web_search` 返回 HTTP 402（余额不足），没有一手来源。旧分析的四条判据逐条复核后，判据 0/2/4 **三条不可满足**，判据 3（留出集）也因多数世界只有 1–7 个气候区而不达标。

**出口「生境变化能解释物种丰度」怎么结账**：改写为「说清为什么不做 + 替代判据（退化度 → 承载容量 → 生产者 → 消费者的传导链）」，144 格 S5/S6/S7-E5 的 `gap` 照实保留。**不能就这么悬着当已实现。**

**重新评估的信号**（满足任一才重开）：出现第一个真的读面积/质量的消费者；`A` 能随空间变化（例如真实流域边界，OPEN-35）；拿到 `z` 的一手来源；生境要影响的不止杂交门槛。
- 不做：不做生命起源 ab initio、不做 1:1 地球、不做多人。

**可行性分析已出**：[`jobs/r7a-seir-habitat/design.md`](../jobs/r7a-seir-habitat/design.md)（只读分析，409 行）。四条必须先知道的结论：

1. **SEIR 走 facts-only，但必须是「事件 + 每日分舱快照」的 A′ 变体。** 纯 facts-only 有一个致命缺陷：日志实时段受 `DURABLE_KEEP = 2000`（`retention.rs:80`）限制，超出的事件被搬进归档，而 `world-sim` **完全不读归档**（`read_all`/`load_verified`/`ArchiveFile` 在 `crates/world-sim/` 零命中）。一次跨百日流行会产生数千条转移事件，越过 2000 后折叠会「凭空痊愈」。每天一条 `seir.census` 把窗口需求从「全部历史」降到「一天」。不升版的代价：即时查询只能读日粒度的最近一条 census。

> **复核纠错（2026-11-26）**：分析文档写「`world-sim` 与 `app-api` 都不读归档」，**后半句是错的**。`crates/app-api/src/workspace.rs:1360-1402` 会在 `view == "event_feed"` 时打开归档并分页（JOB-0090），`projection.rs:64` 给了 `EventHistory` 的实现。真正的约束只有一条：**`world-sim` 不读归档**，所以模拟内部折叠不了被搬走的事件。A′ 的结论不受影响（模拟侧仍是那个瓶颈），但「`app-api` 也读不到」这个说法不能用来支撑设计。
2. **生境斑块不能走 facts-only，必须升版，要搭 R6 的同一次升版车。** `Ecology::biomass` 的键是**物种 id** 而非地点（`state.rs:345`）；`habitat()` 是取模映射（`ecology.rs:162-176`）；`area_m2`/`area_km2` 全仓零命中。`S = cA^z` 缺 A 也缺按斑点的 S。
3. **仓内没有任何真实流行病学参照。** `infect`/`epidemic`/`serial_interval`/`R0` 在 `crates/` 只有 1 处注释命中；现有 6 个瘟疫常数里 3 个（`PLAGUE_INFECTION_BP`/`SPREAD_BP`/`DEATH_MULTIPLIER_BP`，`hazard.rs:142/145/148`）**定义了从未被引用**。
4. **「生境变化能解释物种丰度」要四条判据才不算自证**：A 的变动来自与物种数无关的独立因；z 事先登记区间、不在区间就是负结果；必须有留出集；必须有「同面积异连通性」的阴性对照。

**R7b 已落地（2026-11-27）。** 证据包 [`jobs/r7b-cosmos-catalog/`](../jobs/r7b-cosmos-catalog/)。

| 项 | 结果 |
|---|---|
| S0 | 78 点冻结锚点表 + 分段线性；`CMB = 2725*(1e6+z)/1e6` 纯 `i64` |
| S1 | 100 Mpc 盒 512 晕；统计代理，**不做引力演化** |
| S2 | 128 星系（本仓选择，设计卡没给数量） |
| 落点 | `WorldOutput` **末尾**追加 `catalog`（`feedback` 与 `provenance` 之后）；**`SchemaVersion` 未动** |
| 版本 | `GeneratorVersion` 3 → 4；`PROVENANCE_SCHEMA` 1 → 2（多三条数据集出处） |

**三条值得记的实测**：

1. **锚点表 78 点不是拍的。** 实测对比：16 点误差 13–25%、等比 1.45（30 点）4.35%、等比 1.2（61 点）1.06%、**等比 1.15 最大 0.699%**。六点验收全 ≤1%，首端与 Planck 13.797 Gyr 差 <1 Myr。
2. **超越函数红线做成了可执行守卫**（`tests/catalog.rs:388`）：`include_str!` 编译期嵌入源码，剥掉注释行后扫 `powf`/`powi`/`exp(`/`ln(`/`sin(`/`cos(`/`tan(`/`sqrt(` 等 10 个 needle。三个细节都对——编译期嵌入而不是运行时读盘（`world-gen` 声明了 `io_free: true`）、先剥注释（否则「解释为什么不用」会被误判）、机械检查而不是人工审阅。
3. **金样 235 行只变 66 个键**：33 个 `output_blake3` + 33 个 `generator_version`；`biosphere`/`civilization`/`narrative`/`feedback` 四类计数器与 `dataset_version` 逐字未变——证明字段只追加没重排。

**S1 的 D 级判定照实写了 D1，而且写得比要求狠**：

> 最核心的那一项没有参照——**空间成团性（纤维/空洞）来自初始功率谱的引力演化，本仓既不存功率谱也不演化**。

它同时点破了一个陷阱：**「能过 `Provenance::validate`」在这里恰好什么都证明不了**——Seeded 分支不要求 `source`（`provenance.rs:472-485`）。所以它把「没有参照」写成了**可断言的形态**：测试 `the_cosmos_datasets_carry_the_right_class_and_seed` 同时钉住类别是 `Seeded`、权威是 `Simulated`、**`source().is_none()`**。

**S1 对焦点行星零影响也照实写了**：「它是目录里的装饰，不是『为将来留的接口』」。类型命名也照办——分组标签叫 `HaloGroup::QuadrantA..D` 而不是「纤维/空洞」，`crates/` 里 `filament`/`void`/`power_spectrum`/`density_field` 仍然零命中。

**S0 的溯源判 HYBRID 而不是 REAL**：骨架是实测常数，但落进目录的 `(t, z, T)` 是由种子在锚点表上取一格的程序化补值。**常数是实测不等于整段是 REAL。** `Ω_Λ` 标为推导值（`omega_lambda_is_derived_from_flatness` 钉住 `Ω_m + Ω_Λ = 1_000_000`）。

---

**R7b 可行性分析已出**：[`jobs/r7b-cosmos-catalog/design.md`](../jobs/r7b-cosmos-catalog/design.md)（只读分析，392 行）。五条结论：

1. **R7b 不升 `SchemaVersion`。** S0–S2 是 `(种子, 常数)` 的纯函数、永不改变、无逐 tick 消费者（`crates/` 里 `redshift`/`CMB` 零命中），所以**不进 `WorldState`**。先例是 `provenance_section.rs:18-21` 用同样理由把整个溯源段挡在快照外。所谓「三次升版」的问题不存在。
2. **CMB 温度不撞超越函数红线，红移↔宇宙时才是真问题。** `T = T₀(1+z)` 存毫开是纯整数乘除，`world-math` 一条新函数都不用加。但红移与宇宙时是一对，而 `interp`/`lookup`/`quadrature` 在 `world-domain` 零命中——答案是**冻结锚点表 + 分段线性**（分段常数违反「年龄与红移一致」，多项式拟合要 `powf`）。
3. **S1 只能判 D1，它最关键的那一项没有参照。** 质量函数的形状能找到文献，但**空间成团性（纤维/空洞）来自引力演化，不做 N 体就没有参照**。而 `Provenance::validate` 的 Seeded 分支连 `source` 都不要求（`provenance.rs:472-485`）——「校验通过」在这里恰好什么都证明不了。
4. **S1 对焦点行星零影响，它是装饰，要照实写。** 下游只消费 `large_scale` 种子本身，不消费目录内容。唯一能辩护的是 `docs/13` §R7 的出口只要求目录「存在且确定」，不要求它「有用」。
5. **R7b 必须排在链条最后。** 只要目录进 `WorldOutput`，`world_id` 就变 → `state_hash` 变 → 金样 33 条 digest 与 `baseline.json` 六组哈希全要重钉。正确排期：**R2 → R5a → R7a → R6 → R7b**。

**已取到一手原文的常数**（本批唯一能拿 REAL 的地方）：T₀ = 2.725 ± 0.002 K（NASA FIRAS 页面原文）、H₀ = 67.4 ± 0.5 km/s/Mpc、Ω_m = 0.315 ± 0.007（Planck 2018 VI 摘要，arXiv:1807.06209）。Ω_Λ = 0.685 是推导值不是独立实测，必须照这个口径登记。

**没查到一手来源的**：晕质量函数与星系质量函数的可引用出处。文档标「参照待定」而不是硬填一个数——这是对的。

**R7a 的三条开工前提**（缺一不许开工）：

| # | 前提 | 现状 |
|---|---|---|
| 1 | SEIR 的每个参数要有一个可引用的真实参照 | **不满足**。仓内零流行病学常数，`hazard.rs:142/145/148` 有三个常数定义了从未被引用 |
| 2 | 生境斑块要升 `SchemaVersion`，必须与 R6 合并成一次升版 | **待排期**。`Ecology::biomass` 的键是物种 id 不是地点，没有 `area_m2` 这个量 |
| 3 | 「只有一个死亡写者」的旧说法已作废 | **已修**。五处生产路径都能杀 being（饥饿、寿终、粗死亡、战死、探险死），SEIR 若再加一条是第六条，不需要新通道；R12 补的粗死亡是第五条 |

**R7a 的 D 级天花板是 D2，除非前提 1 被真满足。** `docs/09` OPEN-38 说的是「只有指明真实参照并留下校准记录时才可以升 D3」；仓内现在没有任何流行病学参数，也没有任何生态丰度的真实观测，所以现在只能做 D2。这与 `crates/world-hydro` 的处境一样：有代码、有参数、有失败路径、有测试，但没有实测数据回填。

**顺带修正的三处错文档**（已改）：`state.rs:681`、`applier.rs:1868`、`nature_life_system.rs:39` 都写着「只有 `NeedsSystem` 能杀死一个 being」。实测生产代码有**四处**：需要（饥饿）、`aging_system.rs:125`（寿终）、`war_system.rs:339`（战死）、`exploration_system.rs:335`（探险）。SEIR 要加第五种死法，照这四处的样子发同一条 `Mutation::SetBeingAlive` 即可，不需要新通道。

### R8 水账跨日蓄水（r8-water-storage，2026-11-27）

- 状态：**hand_back**。证据包 [`jobs/r8-water-storage/`](../jobs/r8-water-storage/)。
- 范围：`WaterNet` 末尾追加 `stored_ml` / `storage_capacity_ml`（各 25 块）；取水改成「当天产流 + 昨天库存」，产流超过库容的部分才进河道；`STORAGE_DAYS = 90`；`SchemaVersion` 24 → 25，`SUPPORTED_SCHEMA_VERSIONS` 只留 25。
- 出口：日账新恒等式 `runoff − abstracted − to_channel == ΔS` 365 天逐日容差 0；`harvest_min` 0 → 600 g；六臂 48 条 `grain_by_location` 全部回升，与 R6 基线 84 个值中 72 个逐位相同、12 条差约 4 g（放水取整）。
- 未达成（R8 当时）：默认场景的「部分供给」天数仍是 0。库容按取水许可定（90 天 ≈ 2.9×10¹⁰ mL/块），比日需求（10³ mL 量级）大七个数量级，库永远灌满、永远抽不干；要出中间档得把库容锚点从「许可」改成「需求」，属产品决定，记在 `docs/11` §3.0。路径本身有专测钉住（压小库容后连旱四天依次走过满额 → 部分 → 一滴没有）。**R9 之后这条被另一条路线改写**：农业需水抬到 1:1 后，取水许可第一次成为约束，默认场景的「部分供给」变成常态（`farming_system.rs:874-877` 钉 `full_days < 365`）；代价是许可本身不够，OPEN-34 待裁决。
- D 级：**D2**，不是 D3。90 天库容是按业务约束推的，不是实测；水账闭合只证明账对，不证明库容对。

### R9 食物与水经济 1:1 重标（r9-food-economy-1to1，2026-11-27）

- 状态：**partial**。证据包 [`jobs/r9-food-economy-1to1/`](../jobs/r9-food-economy-1to1/)；它留下的红项由 R10 收掉。
- 范围：把食物与水两条链上的自洽常数换成按 1:1 空间尺度与农业量级推的值。一块 2,000 份额的地（14.29 公顷）一季 85.7 吨、耗水 71,429 m³、能养 1,428 人；七种作物的产量基数 / 生育期 / 播量逐条重标（单位依次 kg、tick、kg；小麦 4,285 / 2,880 / 2,145，按 2,000 份额 ×20 得 85.7 t；水稻 4,643 / 3,120 / 857，玉米 6,429 / 2,640 / 357，土豆 14,286 / 2,520 / 35,714，蔬菜 17,857 / 1,800 / 71，棉花 571 / 4,320 / 357，亚麻 500 / 2,400 / 857）。
- 连锁公式：`food_capacity_of(zone) = clamp(降水mm, 0, 2400) × 734 / 1000` 公斤；`BASE_CARRYING_CAPACITY` 4,000,000 → 3,500,000,000；`HUNGER_PER_TICK` 50 → 5；`GRAIN_PER_NEW_BEING` 64 → 73 公斤；`MAX_EAT_GRAMS` 5 → 1（库存单位是公斤，比 1 更小的非零值不存在）。
- 未达成 / 遗留：它自己的 `just test-population`（六臂 grain 全面下移）与 `world-golden`（第 24 行 `output_blake3`）未绿，按契约归 lead；R10 已重钉六臂基线与金样并收口。**另一个未决项**：1:1 农业需水放大后，默认取水许可 `DEFAULT_WATERSHED_CAP_M3_PER_DAY = 13,699 m³/日`（R9 从 8,000 改为此值；文档旧行仍写 8,000，以代码为准）对一块 14.29 公顷耕地不够，`water.shortage` 从 0 条变成 365 条；这是 OPEN-34 仍要裁决的参数，不是接线错误。
- 等级：七种作物与承载量都是**量级参照（设计默认）**，没有引 FAO / USDA 具体数据集版本，进不了 REAL，也不能据此升 D3。

### R10 `food_capacity` 语义统一（r10-food-capacity-semantics，2026-11-27）

- 状态：**ready**。证据包 [`jobs/r10-food-capacity-semantics/`](../jobs/r10-food-capacity-semantics/)；本批以 brief 为契约，没有单独的 `contract.md`。
- 问题：`Location::food_capacity` 同时被当「两天产量」与「长期容量」用，造成「粮够养 1,644 人、座位只给 82」的 20 倍矛盾，六臂都撞同一个天花板。
- 修法：字段统一为**「这块地一年的谷物产量」**；新增 `cycle_capacity`（年产 × 4 / 730）让收成节奏与 R9 逐位相同；`GRAIN_CAPACITY_PER_RESIDENT` 8 → 73（一人一年口粮），座位 = 年产 / 73。
- 实测：`just verify` exit 0，196 段 / 3,824 passed / 9 ignored；`world-golden` 234 向量匹配；`just test-population` 9 套 21 测试全过（557 s）。六臂 alive 1,783 / 2,199 / 2,117 / 2,389 / 2,505 / 2,751，贸易对照重新有效（`trade_off` 死 248 vs `trade_on` 死 71）。
- 未变：`SchemaVersion` 仍 25（只换字段语义，不换结构）；1:1 产量锚点（一块地年产约 120 吨、耗水 71,429 m³）一分未动。
- 遗留：现实容量下连 `desert_world` 都养得起 128 人（> 部落线 50），旧「有些世界太小只能当 band」的设定消失；文明阶梯 50/200/400/650 相对现实容量变得容易达到，阶梯稀有性以后可能要重标。`MEASURED_PEAKS` 表是旧 regime 数据，本批未动。

**R8–R10 的共同账**：三批都只动食物 / 水两条链的常数与语义，没有新增系统；R8 独占一次 schema 升版（24 → 25），R9 与 R10 不升版；R10 把 R9 留下的 baseline / golden 红项一起收掉，所以当前以 R10 的全量门禁为准。

### R11 第一世界现实参照基线（R11a/R11b/R11c1/R11c2/R11c3 已收口，2026-11-28）

- 用户决定：**第一世界以现实世界为参照；后续世界是变化轴**（记在 `docs/09` §4）。默认原型 `Archetype::default()` 已是 `RealisticEarth`（`crates/world-gen/src/config.rs:97-101`），“第一个是类地”已经是默认；缺的是“类地”的数值参照。
- **R11a（已收口）**：把设计包里的 Alptal/Erlenbach 48 年派生数据接进 `world-hydro`。`crates/world-hydro/tests/calibration_data.rs` 读 `tests/data/alptal_annual.csv`，断言中位数 = `ALPTAL_RUNOFF_PPM`（0.735）、均值 0.732、P10–P90 0.643–0.815；读 `studibach_event_a.json`，断言事件 A 的 7.8 mm / 5.89 mm / 0.7551 与年中位数差 < 0.05。**仍判 D2，不判 D3**：真实数据只覆盖产流系数；R11b 之后日雨已重标，但面积、取水、需求仍是设计默认 / 业务约束。
- **R11b（已收口，2026-11-28）**：把默认日雨从设计默认改到 Alptal 日序列参照（OPEN-41 取 B）。**先纠正一个旧口径错误**：文档此前写「默认日雨 80 mm × 35% = 10,220 mm/年」，把 `world-hydro` 的 80 mm 暴雨情景当成了 `world-sim` 的日雨；实际旧默认是 `RAIN_CHANCE_PER_MILLE=350`、`MAX_DAILY_RAIN_UM=40_000`（40 mm，均匀 1..40 均值 20.5 mm），年雨 **2,618.875 mm**，只比 Alptal 的 2,297.73 mm 高约 **14.0%**。真正的问题不是总量，是「雨太集中、雨天太少」：旧模型湿润日 35%、湿润日均 20.5 mm；Alptal 是 56.49%、11.14 mm。
- **R11b 的新参数**：`RAIN_CHANCE_PER_MILLE = 572`、`MAX_DAILY_RAIN_UM = 21_000`。反解公式给出年雨 **2,296.58 mm**（−0.05%）、湿润日 **57.2%**（+0.71pp）、湿润日均 11 mm；但 R11b 的实现直接在 `1..=21_000 µm` 上半开区间均匀抽，实际均值是 10.5 mm，独立模型年雨约 **2,192 mm**，换成 Markov 后约 **2,160 mm**。R11c1 已改为按整毫米抽再换算成微米，把 11 mm 均值真正落地；这是实现修正，不是改口径。证据包 [`jobs/r11b-rain-calibration/`](../jobs/r11b-rain-calibration/)；`crates/world-sim/tests/rain_calibration.rs` 从 `tests/data/alptal_daily_stats.json` 反解这两个整数，先以旧常数跑红、再改常数转绿。
- **R11b 的连锁实测**：六臂 alive / births / deaths / locations / tick、`deaths_by_location`、transport **逐位未变**；六条 `state_hash` 全换（`hydro` 段逐格含水量与产流变了）；`grain_by_location` 有少量移动，最大单点 −30 g，全部落在原有 `max(5–16%, 40 g)` 带内。`tolerance` 与各臂 `bands` 一个数未改，只重钉锚点。
- **R11b 的水账签名**：`a_full_year_says_how_often_the_sky_pays_for_everything` 从 R8 的「零产流 238 天、喝饱 365 天、部分供给 0 天、满足率 10,000 bp、收成合计 820,800 g」变成「零产流 **158 天（43%）**、喝饱 **0 天**、部分供给 **365 天**、平均满足率 **8,215 bp**、收成合计 **24,077,530 g**」。**R8 那条「默认场景出不来部分供给」的判据，被 R11b 用降雨频率满足了**；但代价是取水许可 13,699 m³/日 变成天天约束（物理日均约 46,300 m³/日，许可只占约 29.6%）。这是 OPEN-34 的新证据，不是本批擅自改许可的理由。
- **R11b 仍判 D2，不是 D3**：逐日独立抓阄 + 1..21 mm 均匀雨量覆盖不了真实 P99 59.9 mm、最大 160.4 mm 的尾部，也没有湿干持续性（真实平均连旱 3 天、最大 36 天）。这些缺口在 R11c1 补上持续性、R11c2 补上季节与经验强度、R11c3 补上 36 天长旱尾；本行保留 R11b 当时的状态。
- **R11c1（已收口，2026-11-28；读数已被 R11c2 取代）**：把逐日独立抓阄换成 **256 天一块的二态 Markov 链**。块首仍用 `RAIN_CHANCE_PER_MILLE=572` 抽初始湿日，块内 `WET_TO_WET_PER_MILLE=743` / `DRY_TO_WET_PER_MILLE=333`；稳态湿润比例 333/(333+257)=**564‰**，与 Alptal 实测 565‰ 只差 0.08pp。天气状态仍不落快照：给定 `(world_seed, planet, day)` 从块首重算到当天，`rain_on` 可单独解释某一天；不升 `SchemaVersion`。证据包 [`jobs/r11c-rain-persistence/`](../jobs/r11c-rain-persistence/)。
- **R11c1 的统计实测（历史）**：`crates/world-sim/tests/rain_persistence.rs` 跑 48,000 天（不是契约原写的 10,000 天：分块链的有效样本少，10,000 天湿日比例偏差可到 1.5pp，加长只为把抽样误差压住）。湿润日 **56.43%**、平均连旱 **2.99 天**、平均湿段 **3.87 天**（实测 3.9）、湿润日均 **11.06 mm**；最大连旱样本 21 天，真实是 36 天，说明常数转移概率还接不住长旱尾部。年均 **2,265.7 mm**，比实测 2,297.73 mm 低 **1.3%**（Markov 稳态 56.4% 比 R11b 的 57.2% 略低，仍在 2% 带内）。这些数字属于 R11c1；当前默认世界的对应读数是 R11c2，见下。
- **R11c1 的连锁实测（历史）**：六臂 alive / births / deaths / locations / tick、`deaths_by_location`、`grain_by_location`、transport **逐位未变**；只有六条 `state_hash` 因天气序列变化而全换。`tolerance` 与各臂 `bands` 一个数未改，只重钉哈希锚点。水账签名从 R11b 的「零产流 158 天（43%）、满足率 8,215 bp、收成合计 24,077,530 g」变成「零产流 **162 天（44%）**、喝饱 **0 天**、部分供给 **365 天**、平均满足率 **8,203 bp**、收成合计 **24,044,981 g**」；取水许可 13,699 m³/日 仍天天约束，OPEN-34 未裁决。
- **R11c1 当时仍判 D2，不是 D3**：极端尾（P99 59.9 mm / 最大 160.4 mm）与季节分布（月湿润比例 0.48–0.68、5–8 月最湿）都没有进来；常数转移概率 + 256 天块边界重置也解释不了真实 36 天最大连旱。R11c2 继续补极端尾与季节，不能把本批说成逐日回放。
- **R11c2（已收口，2026-11-28）**：保留 256 天分块与块内二态 Markov，把「全年一组转移」换成**逐月初始湿日概率 + 逐月转移**，把「1..=21 mm 均匀」换成 **Alptal 湿润日 1 mm 直方图**（160 桶，最高桶 160 mm，1/9,898 的真实频数）。月份由 `clock.days_per_year` 映射到 365 天概念年；`days_per_year=0` 按 365 兜底；天气仍不落快照，`rain_on` 签名不变。表由 [`jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs`](../jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs) 从同一份 JSON 生成，不手改。
- **R11c2 的统计实测**：`rain_seasonality.rs` 跑 **240,000 天**（48,000 天子样在 2 月偏 3.8pp，加密只为压抽样噪声，不是放宽判据）。365 天年逐月湿日 **52.20 / 50.76 / 53.15 / 55.15 / 62.69 / 67.86 / 62.85 / 63.17 / 57.85 / 48.59 / 49.42 / 50.91%**，全部落在 Alptal 月度值 ±3pp（最大偏差 1.16pp）；360 天默认年另测，最大偏差 0.99pp（判据 4pp，给历法压缩留边界）。湿润日 134,998 天（56.25%）、日均 **11.30 mm**（实测 11.14）、P99 **60.00 mm**（实测 59.90）、最大 **160 mm**、年雨 **2,320.4 mm**（+0.99%）。48,000 天持续测试另给湿日 56.50%、平均连旱 2.96 天、平均湿段 3.84 天、**最大连旱 28 天**（真实 36）；长旱尾由 R11c3 补上，本行保留 R11c2 当时的读数。
- **R11c2 的连锁实测**：六臂 alive / births / deaths / locations / tick、`deaths_by_location`、`grain_by_location`、transport **仍逐位未变**；只有六条 `state_hash` 全换（`d129c3ed` / `d94e35e1` / `1fc66425` / `9b4b514e` / `6134db8f` / `66958ea9`）。`tolerance` 与各臂 `bands` 一个数未改，只重钉哈希锚点。水账签名从 R11c1 的「零产流 162 天（44%）、满足率 8,203 bp、收成合计 24,044,981 g」变成「零产流 **159 天（43%）**、喝饱 **0 天**、部分供给 **363 天**、一滴没有 **2 天**、平均满足率 **8,169 bp**、收成合计 **23,950,806 g**」；那 2 天零收成是库容从空启动的前两天，起动期后为 0 天。取水许可 13,699 m³/日 仍天天约束，OPEN-34 未裁决。
- **R11c2 仍判 D2，不是 D3**：月度季节与经验强度都已用真实日序列派生并有测试，但当时没有逐日回放、没有 36 天长旱尾（R11c3 已补后者）；取水许可 / 流域面积 / 需求仍是设计默认或业务约束。D3 证据不完整，不能越级。
- **R11c3（已收口，2026-11-28）**：保留 R11c2 的 256 天分块、月度转移与经验强度，新增**干段长度跟踪**：前 14 天仍用月度 `dry_to_wet`，从第 15 天起用 Alptal 实测的 15–36 天转湿风险表；变湿清零，继续干加一，36 天桶 1,000‰ 强制结束。风险表由 `derive_daily_stats.py` 从同一条 17,521 天日序列派生，经 `generate_rain_climatology.mjs` 生成 `DRY_RUN_HAZARD_PER_MILLE` / `DRY_RUN_TAIL_START=15` / `DRY_RUN_TAIL_END=36`；天气仍不落快照，`rain_on` 签名不变。
- **R11c3 的统计实测**：`rain_persistence.rs` 跑 **240,000 天**，湿日 56.20%、平均连旱 **3.01 天**、平均湿段 **3.86 天**、**最大连旱 36 天**、年雨 **2,313.6 mm**、湿润日均 **11.28 mm**；长旱尾由 36 天封顶，未越界。季节仍 240,000 天：逐月湿日最大偏差 **1.11pp**（判据 3pp），360 天默认年 **1.00pp**（判据 4pp）；湿润日 **134,974**、日均 11.30 mm、P99 60.00 mm、最大 160 mm、年雨 2,320.1 mm（+0.98%）。
- **R11c3 的连锁实测**：六臂 1,000 tick 的 alive / births / deaths、locations/tick、`deaths_by_location`、`grain_by_location`、transport 与 `state_hash` **全部逐位未变**，六条哈希仍是 `d129c3ed` / `d94e35e1` / `1fc66425` / `9b4b514e` / `6134db8f` / `66958ea9`；原因是首批 1,000 天没有触发 15 天以上的干段。基线未重钉，`tolerance` 与 `bands` 一个数未改。水账签名仍为「零产流 159 天（43%）、喝饱 0 天、部分供给 363 天、一滴没有 2 天、满足率 8,169 bp、收成合计 23,950,806 g」。
- **R11c3 仍判 D2，不是 D3**：36 天尾已由实测风险表与 24 万天测试证明，但仍没有逐日回放；26–35 天风险为 0 是 48 年样本的经验值，可能过拟合；块首 `dry_run=1` 会截断跨块干段。取水许可 / 流域面积 / 需求仍是设计默认或业务约束。D 级不越级。

### R12 人口现实率：28 人开局、出生/死亡参照与命运推动（r12-population-real-rates，2026-11-28）

- 状态：**passed（R12 范围；R40 收口复核）**。人口口径已落地并通过一年实测；性能目标与第 5 条死亡归因当时未达成，已由 R13/R19 承接（见段末复核）。证据包 [`jobs/r12-population-real-rates/`](../jobs/r12-population-real-rates/)。
- 用户决定（2026-11-28）：默认世界先保持 **28 人开局**，后面再调整；出生与死亡**以现实世界为参照**，并叠加**命运推动**。这不是把默认世界改成 1,000 人，也不是把 `census` 的 1,000 人测量世界当默认世界。
- 现实参照：瑞士 2024 年常住人口 **9,048,900**、出生 **78,000**、死亡 **71,800**、粗出生率 **8.7‰**、粗死亡率 **7.93‰**、出生时预期寿命 **84.2 岁**（BFS 2024；World Bank WDI / FRED `SPDYNCBRTINCHE`）。数据在 `crates/world-sim/tests/data/demography_switzerland_2024.json`，整数化口径为 `BIRTHS_PER_MILLE_PER_YEAR=9`、`DEATHS_PER_MILLE_PER_YEAR=8`、`MIN_LIFESPAN_YEARS=70` / `MAX_LIFESPAN_YEARS=98`（均值 84）。
- **出生**：`PopulationSystem` 从「每地点每天最多 4 个」改为每地点每天一次按 `residents × 9‰ × 1e6 / (1000 × days_per_year)` 的抽签，抽中后仍最多 **1 个**；保留育龄、承载容量、73 公斤垫底粮与长辈给新生儿钱包的约束。28 人一年出生期望 **0.252**，不再是 42 天 1,299 人。
- **死亡**：`AgingSystem` 新增 **8‰/年**粗死亡通道（每人每天 22/百万），与寿终共用同一条 `being.died` 和遗产分配；寿命从 50–90 改为 70–98。饥饿、战争、探险、疾病连锁一条未动，所以生产代码的死亡写者从四处变成五处（粗死亡是第五条）。
- **命运推动**：人口/年龄系统只读 `AnchorLedger`，不写锚点。开放锚点使该人跳过粗死亡抽签；地点有育龄者持有 `AnchorCause::Turning` 开放锚点时，当日出生概率翻倍（上限 1,000,000/百万）。命运只挡无名随机死，不挡寿终、饥饿、战争、探险与疾病。
- **测试**：`crates/world-sim/tests/demography_calibration.rs` 7 条通过（整数率与参照四舍五入一致、28 人 0.252 出生/0.22176 粗死亡、边界夹紧、命运分支、默认系统携带正确率）；`cargo test -p world-sim --lib` **859 passed**；`cargo test -p world-sim` 全量 exit 0；`cargo test --all-targets` exit 0；`cargo run -p world-golden -- --check` **234 向量 / 33 世界**通过；`cargo fmt --all --check` exit 0。registry 冲突集从 **924 增到 927**，新增 `(3,46) Narrative WriteWrite`、`(15,46) Narrative WriteWrite`、`(44,46) Narrative WriteRead`，`registry_validation.rs` 10 条通过。
- **默认世界一年（release）**：`worldctl new --seed 1 --archetype realistic_earth` 仍是 **28 being / 28 alive**；跑满 **8,640 tick**（360 天 × 24 tick）exit 0，墙钟 **91.85 秒**，最终 **29 条记录 / 24 存活**，即 **1 出生、5 死亡**；`state_hash=c689145b…97cb1`，`replay --to 8640` 的 `first_divergence=null` 且 `state_hash` 相同。debug 构建同一条路径 **400.45 秒**；两者哈希逐位相同，说明性能差异只是编译优化，不改变历史。
- **420 天补充观测（可选，不判 D2）**：从同一 release 世界续跑 1,440 tick 到 **10,080 tick**，exit 0、5.59 秒，**29 条记录 / 22 存活**（仍是 1 出生、累计 7 死亡），`species_count=1,698`。R12 当时据此推断“除探险外还有别的死亡通道”；**R13 解析完整档案后纠正**：7 条全部是 `system:33` 探险，见 R13 段。人口长期趋势仍不等于现实率通过。
- **5 个死亡的归因（R13 已纠正）**：R12 只能看到 4 条 `system:33`（`exploration_system`）探险死，第 5 条落在事件保留窗口外，当时按“4 条探险 + 1 条人口率/其他”记账。R13 读 `narrative-archive.bin` 的 v3 `caused_by`，确认第 5 条也是 `system:33`；一年 **5 死全部是探险，人口率死亡为 0**。R12 契约把「人口率死亡」与「既有死亡通道」分开的口径保留，但“1 条人口率/其他”的推断作废。
- **六臂**：1,000 tick（42 天）里 1,000 人的出生期望只有约 1，六臂实测出生均为 **0**；旧基线靠“每地点每天 4 个”才把 births 抬到 1,031–1,751。R12 把六臂 alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输总量整体重钉（`trade_off 752/0/248`、`trade_on 1000/0/0`、`movement_on 1000/0/0`、`world_live 1000/0/0`、`forage_only 1000/0/0`、`nature_live 1000/0/0`），band 宽度与理由未改。**代价要写明**：42 天太短，出生带不再能分辨 movement/forage 通道；出生/死亡率由 `demography_calibration.rs` 单独守住，六臂继续守住“贸易是否阻止饥荒死亡”和冷区结构（`trade_off` 248 死 vs `trade_on` 0 死）。
- **D 级**：`CAP-050` / `S6-E7` 从 D1 升 **D2**，不是 D3。代码、参数、失败路径、测试、真实参照与校准记录齐全；但只有一国一年的粗率，没有分年龄生育率、真实生命表、家庭户与迁移，`70–98` 均匀分布只对齐均值 84，不是寿命分布。`S7-E7`（文明尺度）继续 D1，不冒充 D2。
- **未达成 / 遗留**：8,640 tick release **91.85 秒**、debug **400.45 秒**，都超过契约的 `<60 秒`；`species_count` 从 18 涨到 **1,458**、mutations 1.74M 是候选根因，未做 profile，不能写成“人口已优化”。初始年龄仍是 0–60，第一年没有 70 岁以上人口，粗死亡率与年龄结构的关系尚未校准；命运护命是否过强（任意开放锚点都跳过粗死亡）也未经用户验收。这些都记在 `verification.md` 的“未验证/剩余风险”，不在本批冒充完成。
- **收口复核（R40，2026-11-30）**：R12 当时挂 `partial` 的三条理由逐条有了承接者——① 8,640 tick release **91.85 秒**超 `<60 秒`，R13 的会话日裁剪把它降到 24.47 秒，R19 的 365 天默认年 one-shot **23.22 秒**（debug 同路径 R40 复测 8,760 tick **148.96 秒**，与 release 哈希逐位相同，见 R13 段复核；`<60 秒` 门禁只约束 release）；② 第 5 条死亡未逐条归因，R13 读完整 `narrative-archive.bin` 后确认一年 5 死全部是 `system:33` 探险死、人口率死亡为 0；③「没有分年龄生育率、真实生命表、家庭户与迁移」由 R25（UN WPP 2024 瑞士 7 段 ASFR 形状）、R26/R27（户实体、婚姻/监护/继承 v1）、R29（疾病/孕产妇/婴儿死亡）分别补上了形状，但**真实生命表与多年人口校准仍未做**，这部分转 `OPEN-44`，不在 R12 名下。因此 R12 按「人口口径与一年回放」收口为 **passed**；R12 的历史正文与 D 级结论（`CAP-050`/`S6-E7` 当时 D2）不改。

### R13 默认年性能：会话日裁剪与物种名册上限（r13-species-cap-and-default-year，2026-11-28）

- 状态：**passed（R13 范围；R40 收口复核）**。one-shot 8,640 tick release **24.47 秒**（另一轮 29.14 秒）已进 `<60 秒`；分块保存/归档当时会改变人口，已由 R14 关闭 OPEN-43。证据包 [`jobs/r13-species-cap-and-default-year/`](../jobs/r13-species-cap-and-default-year/)。
- **主根因不是物种，是调用边界**：`WorldSession::advance(8_640)` 原实现只在调用结束裁剪 derived 日志；一次调用运行中日志涨到 **54,143 条**，逐 tick 克隆整份状态，所以 R12 91.85 秒。分 12 次 720 tick 每段结束都裁剪，日志约 4,000 条，12 段合计 **21.67 秒**（有物种上限）/ **19.48 秒**（无上限）。同一历史因调用者分不分块而墙钟不同。
- **会话日裁剪**：`advance` 在每个本地日（默认 24 tick）裁一次 `DERIVED_KEEP`，`replay_to` 在相同世界时间边界做同一次裁剪，trace 指纹改为裁剪后的规范状态。durable 事件仍只在保存时归档。`cargo test -p world-sim --lib session` 23 条通过，`replay --to 8640` `first_divergence=null`。
- **物种名册上限**：`MAX_SPECIES_IN_WORLD=128`（生命周期名册，不是实测多样性）。8,640 tick 后 species **1,458→128**；上限满时不再 `AddSpecies`、不发 `nature.species.born`，亲代保留全部生物量，总生物量守恒。新增两条测试：名册满时零出生且质量守恒；127 个物种时只放行 1 个出生。`cargo test -p world-sim --test nature` **11 passed**。
- **实测**：release 8,640 tick **24.47 秒**、**29 条记录 / 24 存活**、species **128**、event_count 4,070、payload **472,911 B**、`state_hash=d3be17a4…`；tick 0 仍 28 being / 28 alive / 18 species。`replay` 50.18 秒、`ticks_compared=8640`、`first_divergence=null`、保存哈希一致。debug 未复测，不写“debug 也过”。
- **死亡归因（完整档案）**：一年 5 条 `being.died` 全是 `system:33`（tick 216/720/816/840/1008）；420 天 7 条全是 `system:33`（后两条 9840/9984）。所以一年人口下降来自探险，不是粗死亡、饥饿、战争、疾病或寿终；**5 死 / 28 人远高于粗死亡期望 0.224**，R13 不把它写成现实率通过，记 OPEN-44。
- **未通过：分块保存改变人口**：12×720 tick（每段保存归档）最终 **8 alive / 20 死**，one-shot **24 alive / 5 死**；20 死仍全 `system:33`。根因是 `DungeonLedger::fold`/`QuestLedger::fold` 只读实时日志，`archive_before_save` 又把旧 `exploration.*` 搬进档案，折叠丢地下城后反复发现/深入。修法要读档案或持久化探索账本（schema），R13 不擅自做，记 OPEN-43；**分块一致性未通过，不能声称“默认年完全稳定”**。
- **D 级**：`CAP-032` / `S6-E5` 保持 **D1**，不升级；本批是运行期名册守卫和会话裁剪，不是演替/食物网/真实生物多样性。`CAP-050` / `S6-E7` 仍是 **D2**，不因“跑得更快”升级；`S7-E7` 仍 D1。
- **六臂 / 金样**：`cargo test --manifest-path tests/population/Cargo.toml` 9 段 21 passed，`tests/population/baseline.json` 未移动、未重钉；`world-golden --check` 234 向量 / 33 世界通过；`cargo test --all-targets` 201 段 / **3,852 passed / 9 ignored**；fmt、clippy、boundary 全 exit 0。
- **未达成 / 遗留**：分块一致（OPEN-43）、探险死亡压缩到现实量级（OPEN-44）、debug 8,640 未复测、`CAP-032` 仍 D1。R13 只把“one-shot 默认年性能”从不通过推进到通过，其他不冒充完成。
- **收口复核（R40，2026-11-30）**：R13 当时挂 `partial` 的两条理由都已关闭——① 12×720 分块与 one-shot 人口不一致（8 alive vs 24 alive）由 R14 的归档折叠镜像修掉，两者同 `state_hash=d3be17a4…`、档案逐条 `mismatches=0`；② 探险死亡远高于现实量级（5/28）由 R15 关闭默认自动下探解决，默认年 0 条 `dungeon_delved`。本批补跑 debug 8,760 tick（R13 唯一未复测项）：**148.96 秒**、`state_hash=5ddcfcc0…` 与 release 逐位相同、28 alive / 28 being、events 4,069、archive 8,674 条、payload 475,386 字节（`jobs/r40-ledger-cleanup/verification.md` §3）；debug 与 release 同哈希顺带证明这 8,760 tick 没有依赖构建模式的差异。因此 R13 按「默认年性能」收口为 **passed**；`CAP-032`/`S6-E5` 仍 D1 不变（那是物种/生态，不在 R13 范围）。

### R14 归档折叠镜像：分块与 one-shot 同史（r14-archive-fold-mirror，2026-11-28）

- 状态：**passed（R14 范围：OPEN-43）**。one-shot 8,640 tick release **27.99 秒**、12×720 分块 **18.63 秒**；两者 `state_hash=d3be17a4…`、24 alive、29 条记录、4,070 事件、8,583 条档案，档案逐条 `mismatches=0`。证据包 [`jobs/r14-archive-fold-mirror/`](../jobs/r14-archive-fold-mirror/)。
- **根因不是探险一处**：R13 只归因 `DungeonLedger`/`QuestLedger`；R14 对照显示 `life.education`、`politics.exam`、`underworld.*` 等在分块世界也反复出现。保存时 `archive_before_save` 把旧 durable 事件搬进档案，**所有从实时日志折叠账本的读取者**都会失忆；只给 `exploration.*` 开“不归档”例外仍得到 23 alive，不够。
- **通用镜像**：`Narrative` 新增 `#[serde(skip)] history: Arc<Vec<EventEnvelope>>`，不序列化、不进状态哈希；`folded_events()` 返回 `history + live`。`commit_archive` 把 `plan.archived` 追加进镜像；23 个折叠读取点改读 `folded_events()`；`nature/hazard` 与 `nature::recent_events` 仍读 512 tick 实时窗口（小于 `DURABLE_KEEP=2000`）。
- **旧保存加载**：`verify_archive` 只校验 `archived_through` 之前的档案前缀并 hydration；否则 tick 7200 的 digest 只覆盖前缀、档案文件却已含后续记录，会报 digest mismatch。
- **回放**：one-shot `replay --to 8640` 逐 8,640 tick 无分叉（51.88 秒）；分块逐代校验 tick 7920/8640 保存，从 7920 重放最后 720 tick 无分叉（6.17 秒）。**分块 `ticks_compared=720` 不是全程逐 tick**，原因与边界写在验证记录 §4/§5。
- **不改**：`SchemaVersion` 仍 25、`CURRENT_GENERATOR_VERSION` 仍 4；出生/死亡/命运语义、探险频率、物种上限、六臂基线均未动。
- **D 级**：`CAP-050` / `S6-E7` 仍 **D2**（补一致性与回放证据，但没有真实多年人口校准，不升 D3）；`CAP-032` / `S6-E5` 仍 **D1**；全仓 D3 仍 0。
- **未达成 / 遗留**：OPEN-44（一年 5/28 死亡，5 条均匹配同 tick 的 `exploration.dungeon_delved` outcome=2、hunger=0；没有寿终/战死/饿死 actor，也没有 `seir.died`；但 `being.died` payload 只有 tick+hunger，actor 不是显式死因）、debug 8,640 未复测、`history` 镜像长期内存无上限、分块 replay 不覆盖全程逐 tick。R14 只修“同一历史不因分块而不同”，不冒充人口率或无限长跑稳定。

### R15 现实死亡：自动下探退出默认世界，死亡改按年龄（r15-real-death，2026-11-28）

- 状态：**passed（R15 范围：OPEN-44 的自动下探部分）**。默认 `ExplorationSystem` 不再自动发现/深入地下城；`AgingSystem` 改用 UN WPP 2024 瑞士年龄别死亡率；开局年龄金字塔从 0–60 扩到 0–85。证据包 [`jobs/r15-real-death/`](../jobs/r15-real-death/)。
- **先回答“他们为什么去地下城”**：旧规则不是人物选择。`write_delves` 直接取区域内 `lowest_living`，没有职业、年龄、意愿、装备或家庭责任；每个有人区域每天 8% 发现地下城，一天一次深入，致命掷骰由 tier 决定。5 条死亡是规则造成的，不是世界因果。
- **默认关闭**：`ExplorationSystem::new()` 的 `automatic_expeditions=false`，默认注册表 `run()` 直接返回；`with_automatic_expeditions(true)` 只给测试或显式地下城玩法。默认世界因此没有 `dungeon_discovered` / `dungeon_delved`，也没有 `system:33` 的 `being.died`。
- **年龄别死亡率**：`AGE_DEATH_RATE_PER_MILLION_PER_YEAR` 22 段，0 段 3,175/百万/年、100+ 段 517,385/百万/年；男女合计由参照 JSON 的 female/male 列取整，测试逐段比对。`AgingSystem::new()` 走年龄表，`with_mortality_rate_per_mille` 只保留固定率给测试。
- **年龄金字塔**：12 桶改为 2 孩子（0–15）+ 7 育龄（16–49）+ 1 成熟（50–64）+ 2 老年（65–84）；65+ 占 16.7%。这不是完整生命表，只是给年龄别死亡率一个老年段。
- **默认年读数（release，seed 1）**：one-shot 8,640 tick **22.38 秒**；12×720 分块单段 1.10–1.51 秒；两者 `state_hash=cd118a8b…`、**28 alive / 28 being / 0 出生 / 0 死亡**、4,069 事件、档案 through 43,746 / 8,536 条、`mismatches=0`。一年 0 死是 28 人小样本的正常结果，不是“死亡逻辑没跑”。
- **跨年证据**：续跑第二年（17,280 tick）为 **25 alive / 28 being / 3 死亡**；3 条 `being.died` 全在 tick 8640、actor **46（aging）**，没有 actor 33（探险）。这是寿终，不是地下城；但三条同一 tick 是初始高龄者寿命上限被夹到 `lifespan-1` 的边界效应，不是独立的现实死因分布。
- **回放**：one-shot `replay --to 8640` **51.09 秒**、`ticks_compared=8640`、无首次分叉；分块从 tick 7920 重放最后 720 tick **5.35 秒**、逐代校验 7920/8640 保存。分块仍不是全程逐 tick。
- **门禁**：`cargo test --all-targets` 201 段 / **3,856 passed / 9 ignored**；clippy、fmt、boundary 847 files / 0 violations、golden 234 向量 / 33 世界、六臂 8+3+4+2+1+1+2 全 exit 0。六臂 alive/births/deaths 逐项未变（trade_off 752/0/248，其余 1000/0/0），只重钉 6 个 `state_hash`；band 一条未动。
- **D 级**：`CAP-050` / `S6-E7` 仍 **D2**（年龄别表是真实参照，但没有分年龄生育率、母婴/婴儿死亡、死因编码与多年回放，不升 D3）；`CAP-032` / `S6-E5` 仍 **D1**；全仓 D3 仍 0。
- **未达成 / 遗留**：`being.died` 仍只有 tick+hunger，**没有显式死因码**；`seir.died` 仍不翻 `alive`、不计入 chronicle deaths；年龄金字塔只到 85，没有婴儿/孕产妇死亡；`ExplorationSystem` 默认关闭使地下城玩法在默认世界不可达，未来要显式规则/命令才能保留；`history` 镜像无上限；分块 replay 只覆盖最后 720 tick。

### R16 死因账本：每条死亡一条 1 字节原因（r16-death-cause，2026-11-28）

- 状态：**passed（R16 范围：OPEN-44 的显式死因部分）**。新增独立事件 `being.death_cause`，四个生产死亡系统、五条通道各追加一个原因码；`being.died` 仍 12 字节，`SchemaVersion` 仍 25。证据包 [`jobs/r16-death-cause/`](../jobs/r16-death-cause/)。
- **为什么不改 `being.died`**：死亡事实的权威仍然是 `being.died`；原因不塞进 12 字节 payload，而是在同一个 `ChangeSet` 里紧跟一条同 subject、同 tick、同 system actor 的 `being.death_cause[cause(1B)]`。旧消费者（chronicle / life / information / sports / app-api）不需要改读法，查询按 `subject + tick` 关联两条事件。`being.died` 的 12 字节布局与 `SchemaVersion` 因此都没有动。
- **原因码**：`Unknown=0`（旧事件/兜底，生产不写）、`Hunger=1`、`OldAge=2`、`Natural=3`、`War=4`、`Exploration=5`、`Disease=6`（SEIR 预留，本批不生产）。`NeedsSystem` 写 `Hunger`，`AgingSystem` 的年龄别抽签写 `Natural`、到寿数写 `OldAge`，`WarSystem` 写 `War`，`ExplorationSystem` 的致命下探写 `Exploration`。
- **默认年（release，seed 1）**：one-shot 8,640 tick **20.86 秒**；12×720 分块单段 0.61–1.62 秒；两者 `state_hash=cd118a8b…`、**28 alive / 28 being / 0 出生 / 0 死亡**、4,069 条实时事件、8,536 条档案、`mismatches=0`；`being.death_cause` 0 条。无死亡世界不因新 kind 移动哈希。
- **跨年证据**：续跑第二年（17,280 tick）**25 alive / 28 being / 3 死亡 / 3 条 `being.death_cause`**；3 条死亡与 3 条原因都在 tick 8640、actor 46，原因 payload 均为 `02`（`OldAge`），subject 逐条配对。实时 `event_count` 只从 4,069 涨到 4,072（+3），因为 `being.died` 与 cause 都是 durable，旧记录已搬进档案；档案从 8,536 涨到 18,284 条（+9,748，含一整年的其他 durable 事件），死亡相关新增为 3 条 death + 3 条 cause。这不是“少写了一条 cause”。
- **回放**：one-shot `replay --to 8640` **41.85 秒**、`ticks_compared=8640`、`first_divergence=null`、`state_hash=cd118a8b…`。第二年未重放。
- **门禁**：`cargo test -p world-sim --lib` **863 passed**；`cargo test -p world-sim --test exploration --test military` **10 + 6 passed**；`cargo test --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names` **201 段 / 3,858 passed / 9 ignored / 1 filtered**；`cargo clippy --workspace --all-targets -- -D warnings` 0；`cargo fmt --all -- --check` 0；boundary **848 files / 0 violations**；world-golden **234 向量 / 33 世界**；grid audit **15/15 PASS**；六臂 8 段全过（`trade_off` 752 alive / 248 死 / `being.died=248` 且 `being.death_cause=248`，其余五臂 1000/0/0 且两类事件各 0；alive/births/deaths 逐项未变，只重钉有死亡的 `trade_off` 哈希）。唯一未绿的是 `mcp-client` 的 `the_child_receives_only_the_variables_the_spec_names`：宿主向子进程注入了 `SBOX_SHARED_DATA_NAME`，不是本批代码；单独运行 6/7，失败项是宿主环境差异，已在 `verification.md` 明写。
- **D 级**：`CAP-050` / `S6-E7` 仍 **D2**（补了显式原因码，但仍无疾病/意外概率通道、分年龄生育、婴儿/孕产妇死亡与多年回放，不升 D3）；`CAP-032` / `S6-E5` 仍 **D1**；全仓 D3 仍 0。
- **未达成 / 遗留**：`DeathCause::Disease` 只是预留，SEIR 不写 cause；年龄别表仍是全因年率，不能从原因码反推疾病/意外构成；R17 已把寿数改为 98 岁硬上限，第二年“同 tick 集中寿终”的边界效应已消除，R16 的 3 条记录保留为历史；`being.death_cause` 还没有 app-api 查询视图，只有事件标签“死亡原因”；`Narrative.history` 仍无长期容量上限。

### R17 寿数硬上限：死亡只由年龄别表驱动（r17-lifespan-cap，2026-11-28）

- 状态：**passed（R17 范围）**。`Life.lifespan_days` 固定为 `MAX_LIFESPAN_YEARS=98` 的生理硬上限，不再从 70–98 均匀抽签；`AgingSystem` 的 `OldAge` 只在 98 岁触发，98 岁前的死亡全部由 UN WPP 2024 瑞士年龄别表抽 `Natural`。证据包 [`jobs/r17-lifespan-cap/`](../jobs/r17-lifespan-cap/)。
- **问题**：R16 第二年 3 条 `OldAge` 全在 tick 8640，不是三个人同一天真实寿终，而是 `initial_life` 把 84 岁初始年龄夹到 `lifespan-1`、满一年一起到期。年龄别表本身算出的 period life expectancy 已是 **84.07 岁**（BFS 84.2，差 0.13），再叠 70–98 均匀寿数等于在年龄别表之外放了第二条死亡过程。
- **方案**：`consume_lifespan_draw` 只消耗一次原随机流位置（保证 `BeingTraits` 后续抽签不移动，同 seed 的 `being_list` 100 条与 R16 逐字节相同），`hard_lifespan_days` 返回 98 年；`initial_life` 不再夹年龄（起始上限 85 < 98），`newborn_life` 寿数同样 98。`being.died` 仍 12B、`being.death_cause` 仍 1B、`SchemaVersion` 仍 25、`DeathCause` 码不变。
- **默认年（release，seed 1）**：one-shot 8,640 tick **26.88 秒**；12×720 分块 **15.11 秒**；两者 `state_hash=0e37f14e…`、**28 alive / 28 being / 0 出生 / 0 死亡**、4,069 条实时事件、8,536 条档案；`being.died` 与 `being.death_cause` 各 0 条。哈希相对 R16 的 `cd118a8b…` 移动，因为所有初始 `lifespan_days` 都从随机值变成 98。
- **跨年证据**：续跑第二年（17,280 tick）**27 alive / 28 being / 1 死亡 / 1 条 `being.death_cause`**；死亡在 tick 9,696、actor 46，原因 payload `03`（`Natural`），不是 tick 8640 的 `OldAge` 群。实时 `event_count` 4,072；档案 18,360 条。28 人一年 0 死、第二年 1 条年龄别死亡是低死亡率小样本的正常结果，不是死亡逻辑没跑。
- **五年探针（契约外补充，不算多年回放）**：从 R17 第二年继续按 8,640 tick 分三段推到 43,200 tick，**26 alive / 2 死亡 / 2 条 `Natural`**，死亡在 tick 9,696 与 24,936，actor 均为 46，`being.death_cause` 逐条配对；无 `OldAge`，档案 47,646 条，`state_hash=265287d0…`。三段共 223.01 秒，未做 one-shot 43,200 tick（避免长调用 backpressure/OOM），因此不能当“多年 replay 已通过”。
- **回放**：one-shot `replay --to 8640` **46.42 秒**、`ticks_compared=8640`、`first_divergence=null`、`state_hash=0e37f14e…`。
- **六臂**：`cargo test --manifest-path tests/population/Cargo.toml` 8+3+4+2+1+1+2 全过；alive/births/deaths、逐地点死亡、粮食与运输四项逐位不变（`trade_off` 752/0/248，其余 1000/0/0），只重钉六条 `state_hash`：`trade_off=72e0884c…`、`trade_on=fd90dcab…`、`movement_on=64e341fb…`、`world_live=6769d917…`、`forage_only=aa9b8dfa…`、`nature_live=18039dd9…`；band 一条未动。计数不动是因为 census 的 1,000 人从 0 岁起跑、1,000 tick 只有 2.7 年，无人走到 98 岁；默认 28 人世界的年龄金字塔含 84 岁老人，才会在 R16 出现同 tick 集中 `OldAge`。
- **门禁**：`cargo test -p world-sim --lib aging` **30 passed**；`cargo test -p world-sim --test demography_calibration` **9 passed**；`cargo test -p world-sim --lib` **863 passed**；`cargo test --all-targets` **201 段 / 3,859 passed / 9 ignored / 0 filtered**（本轮宿主没有注入 `SBOX_SHARED_DATA_NAME`，R16 记录的 `mcp-client` 环境例外不再出现，完整命令 0 失败）；clippy 0、fmt 0、boundary **848 files / 0 violations**、world-golden **234 向量 / 33 世界**、grid audit **15/15 PASS**。
- **D 级**：`CAP-050` / `S6-E7` 仍 **D2**（死亡时点现在只由年龄别表与 98 岁硬上限决定，但仍无疾病/意外概率通道、分年龄生育、婴儿/孕产妇死亡与多年回放，不升 D3）；全仓 D3 仍 0。
- **未达成 / 遗留**：疾病/意外概率、`seir.died` 合并、分年龄生育率、婴儿/孕产妇死亡、多年回放与 `Narrative.history` 容量都未做；98 岁硬上限在 28 人小样本里几乎不触发，这是预期而非缺陷。

### R18 命理寿元：四柱定命基，大运流年修正（r18-fate-lifespan，2026-11-29）

- 状态：**passed（R18 范围）**。默认 `AgingSystem` 不再按 UN WPP 2024 年龄别表抽 `Natural`，改由四柱八字定命基、大运/流年与已兑现锚点修正 `lifespan_days`，到期写 `DeathCause::Fate=7`。98 仍是生理硬上限，不再是所有人的固定寿数。证据包 [`jobs/r18-fate-lifespan/`](../jobs/r18-fate-lifespan/)。
- **为什么改**：用户要求“上限可以看命运，也就是四柱八字、大运流年，看这些的事件影响”。R17 把寿数固定成 98 后，98 岁前的死亡只剩一张与个人无关的年龄表；R18 把死亡时点变成个人命盘，同时保留 98 的生理硬上限。
- **模型 V1**：出生日由 `current_day - age_days` 反推，`civil_year=2000+birth_year_index`，出生时/分由 `(world_id, world_seed, being_id, birth_day, "fate-birth-time")` 的 BLAKE3 派生，经纬度固定 `(0,0)`。日主五行与资源五行决定 `support/drain/balance`；命基公式 **`84 + 2*support - drain - balance`**，夹 `40..=95`。喜忌、大运（固定 10 岁起运、每 10 年一步、只看年干阴阳顺逆）、流年（出生公历年到当前公历年）与锚点（`Disaster/Plague/Conflict -2`、`Migration -1`、`Turning +2`，合计 ±8）共同修正，最终夹 `1..=98`。每个生日重算一次，事件影响在下一个生日生效。
- **命基锚点为什么从 65 改成 84**：首版 `65 + 3*support - 2*drain - balance` 的命基均值约 62 岁，与 R17 年龄别表的 period e0=84.07 相差二十多年；六臂 census（每臂 1,000 人）在 1,000 tick 内出现 **161 条 `Fate` 死亡**（`trade_on`/`movement_on`/`world_live`/`forage_only`/`nature_live` 均 839 alive / 161 deaths，`trade_off` 669 / 331）。把锚点改到 84 后，同一六臂的 `trade_on` 等五臂降到 **988 alive / 12 deaths**（`trade_off` 746 / 254，254 = 242 饥荒 + 12 命理）；这是对“命基压得过低、开局年龄金字塔大量越界”的修正，不是为了让死亡好看而放宽断言。
- **历法**：默认 `days_per_year=365`；`aging` 学年、`life` 学年/创伤、`stage::anchor` 兜底、`underworld::TERM_DAYS`、`diplomacy` 季界按 365；`life::season_of`/`economy::season_of` 用 `day_of_year*4/days_per_year` 取季；`is_season_start` 仍按 `days_per_year/4` 的整数边界，`customs_system` 仍 90 天窗口，`underworld::season_of` 仍 91 天除，三者与 economy 的 floor 在 365 天边界可差一天。这是本批已知残差，见 verification §8.3；365 天世界仍能跑，366 天留给内容包声明；显式 360 天测试世界仍可跑，但 `fate_lifespan` 的排盘历固定 365，360 世界只是投影。
- **默认年（release，seed 1）**：one-shot 8,760 tick **24.37 秒**；12×730 分块 **17.19 秒**；两者 `state_hash=42c79d1a…`、**28 alive / 28 being / 0 出生 / 0 死亡**、4,069 条实时事件、8,680 条档案；one-shot 前 8,680 条与分块逐条比对 `mismatches=0`（`compare-year1.txt`）。`being.died` 与 `being.death_cause` 各 0 条。初始 `state_hash=89a6fc58…`。
- **跨年证据**：续跑越过 tick **17,520** 后，档案出现 1 条 `being.died` 与 1 条 `being.death_cause`（actor 46，payload `07`=`Fate`）；tick 17,520 的 `info` 仍报 28 alive，死亡在下一个 tick 才反映到存活计数。注意：刚跑到第二年快照时，该快照的归档游标尚未包含这条 durable 事件（`deaths-year2.json` 0 条）；继续跑到五年探针后，`deaths-5y.json` 才在 `through=262221` 中看到它。五年探针到 43,800 tick 为 **27 alive / 1 死亡**，档案 49,625 条，`state_hash=90d9a235…`，三段 8,760 共 **250.16 秒**。1/28 在五年内死亡是小样本的正常结果，不是“死亡逻辑没跑”。
- **回放**：one-shot `replay --to 8760` **73.86 秒**、`ticks_compared=8760`、`first_divergence=null`、保存哈希 `42c79d1a…`。输出里的 `final_hash=a0d87581…` 与 `state_hash=42c79d1a…` 不同，不是分叉：`final_hash` 是逐 tick trace 的末态（`settle_archive` 之前），`state_hash` 是 `worldctl` 对 trace 会话再 `settle_archive` 后的快照哈希；`saves_verified` 已复核存档哈希 `42c79d1a…`，与之一致。这一点写在 `tools/dev/worldctl/src/commands.rs` 的归档边界注释里，verification 不再把它记成未解释差异。
- **六臂**：`cargo test --manifest-path tests/population/Cargo.toml` 8+3+4+2+1+1+2 全过；`trade_off=746/0/254`、其余五臂 `988/0/12`；六条哈希为 `trade_off=0afc30c4…`、`trade_on=6014b2d0…`、`movement_on=a89b8af0…`、`world_live=9832bb9f…`、`forage_only=d9d004da…`、`nature_live=60154e1a…`。band 宽度一条未改，只重钉锚点。**唯一结构阈值让步**：`frontier_share_percent` 90→50；12 条 `Fate` 按居住地分布，贸易臂 7/12=58.3% 在冷区，旧 90% 的“饥荒死亡”分母不再适用；饥荒集中度仍由 `frontier_deaths_reduction_percent=10` 守（实测 249→7，−97.2%）。
- **门禁**：`cargo test -p world-sim --lib` **875 passed**；`cargo test -p world-sim --tests` 全绿；`cargo test --all-targets` 见 `gates.txt`；clippy 0、fmt 0、boundary 0、world-golden 见 `gates.txt`、grid audit 见 `gates.txt`。
- **D 级**：`CAP-050` / `S6-E7` 仍 **D2**；`CAP-073` 命理内核也 **D2**。命基/喜忌/大运/流年权重是作者设定（SEEDED），不是命理典籍或现实生命表校准，不能声称 D3；98 是生理硬上限，不是人均寿命。
- **未达成 / 遗留**：真实星历/真太阳时/经纬度、疾病/意外概率、分年龄生育、婴儿/孕产妇死亡、`seir.died` 合并、命盘 UI/导入/批量导出、多年回放与 `Narrative.history` 容量；出生投影是 `fate-world-projection`，不是真实出生时刻；`app-api` 既有命盘导出仍是旧代理生日。**R19 已补上性别、父母与出生台账**；大运顺逆仍只看年干阴阳，不看性别。

### R19 出生即命：四柱、性别、父母与祖德（r19-birth-fate，2026-11-29）

- 状态：**passed（R19 范围）**。每个 `being` 在诞生/入世同一 tick 写一条 `BirthRecord`，把 R18 的“按年龄反推命盘”升级为世界事实。证据包 [`jobs/r19-birth-fate/`](../jobs/r19-birth-fate/)。
- **为什么改**：用户要求“每个人诞生后第一时间就有四柱八字；男女性别看父母八字结合与祖德；子女要闭环”，并明确不要自造算法——“去看命理古书，都是有说法的”。
- **规则来源**：性别主规则照《三命通会·子息引例章》引《五行要论》：“阳多生男，阴多生女；若纯阳则极而反阴生女；纯阴则极而反阳生男。”实现数父母四柱十六字 + 子女出生流年二字共十八字；祖德按 50 分折一点阳势，夹 ±2。九阳九阴古法没有平票规则，用父年干、母年干与祖德奇偶做确定性 XOR，不引入 RNG。祖德只有古籍方向（“积善之家，必有余庆”“年柱为祖业”），数值是作者量化（SEEDED）。
- **状态与写入**：`Society` 末尾追加 `births: BTreeMap<EntityId, BirthRecord>`；`BirthRecord{birth_day,birth_hour,birth_minute,sex,father,mother,ancestral_virtue,bazi}`，`bazi` 为四柱 8 字节 + 五行计数 10 字节。`Mutation::SetBeingBirth` 走 applier：允许同一 change set 的 `AddBeing`，重复登记拒绝，父母必须已有出生台账。`SchemaVersion` 25→26，旧快照拒绝、无迁移器。
- **开局与新生**：`materialise` 用 `aging::initial_life` 抽 28 个开局既有居民的起始年龄，再写 `founder_record`（父母没有进入本世界人口表，但出生时刻与四柱完整，祖德按未知中性记 0，性别按 `world_id/seed/id` 摘要，时/分沿用 R18 `fate_lifespan::birth_time` 的 `fate-birth-time/1` 投影，保证同一人不因有无台账而换命盘）。`PopulationSystem` 按 `BirthRecord.sex` 分父/母，`day_index + slot` 轮转配对，同一 change set 先 `AddBeing` 再 `SetBeingBirth`；祖德 = 父母均值 + 双方已兑现锚点均值（`Turning +2`、`Migration -1`、`Disaster/Plague/Conflict -2`，单方夹 ±20，总夹 ±100）。
- **默认年（release，seed 1）**：初始 `state_hash=8356c413…`；one-shot 8,760 tick **23.22 秒**、`e3d41350…`；12×730 分块同 `e3d41350…`、28 alive / 28 being / 0 出生 / 0 死亡、4,069 条实时事件、8,680 条档案。第二年 17,520 tick `d8fe8d62…`、28 alive；五年 43,800 tick 分三段 **362.53 秒**、`f9a635c1…`、27 alive / 1 死，档案中 tick 17,520 的 `being.died` + `being.death_cause=[7]`，死亡者 `AEAAAAAAAAAAAAAAAAAAAAAAAM`（出生日 `-30660`、时 3 分 51、男、开局既有居民，父母没有进入本世界人口表）。
- **六臂**：`trade_off=746/0/254`，其余五臂 `988/0/12`，与 R18 计数一致；只有六条 `state_hash` 因 schema/空 `births` 换新：`trade_off=1e0dae7f…`、`trade_on=a2ce50ef…`、`movement_on=ce2242c1…`、`world_live=a2bfa562…`、`forage_only=427b2c67…`、`nature_live=730cd703…`。人口门禁按六臂开关重跑后重钉 `tests/population/baseline.json`；`cargo test --manifest-path tests/population/Cargo.toml` exit 0。
- **门禁**：`cargo test --workspace --all-targets` exit 0，**201 段 / 3,887 passed / 9 ignored / 0 filtered**；clippy 0、fmt 0、boundary 0、world-golden 234 向量 / 33 世界、grid audit 15/15；kernel-vectors 已用 `cargo run -p kernel-vectors -- --write` 重生成（schema 26，50 向量 / 4,086 B）。
- **D 级**：`CAP-050` / `S6-E7` 仍 **D2**；`CAP-073` 命理仍部分；新增 `CAP-120` 先天身份账，**部分**。性别规则是典籍方向 + 作者量化，不是现实出生性别比校准；出生时刻仍是 `fate-world-projection` 的民用投影，没有真太阳时/经纬度/真实星历。默认世界一年 0 出生（28 人、9‰/年）是正常小样本结果，新生闭环由单测与高出生率夹具证明，不能声称“默认人口已能繁衍”。
- **未达成 / 遗留**：`BirthRecord` 在 R19 时尚未进 `docs/06` 之外的状态投影/UI（R21 已补 `being_list` 的 `birth` 字段与 Studio 出生列）；`PopulationSystem` 的 `day_index + slot` 配对是临时确定性规则，未写进正式契约；`census` 诊断路径不经过 `materialise`，没有出生台账；父母关系没有家庭/户实体、抚养义务与继承顺序；多年回放与 `Narrative.history` 容量仍未做。

### R20 开局人口：现实参照、可选人数与 Region（r20-start-population，2026-11-29）

- 状态：**passed（R20 范围）**。第一世界不再固定 28 人，也不再讲“外来移民”；开局是“世界一开始就已有的居民”，用户选总人数与 Region，年龄/性别/出生时刻/四柱由引擎按现实参照自动生成。证据包 [`jobs/r20-start-population/`](../jobs/r20-start-population/)。
- **为什么改**：用户连续纠正“没有外来人口了……不是我选人，而是世界的刚开始，我选择多少人，能不能运行，他们在哪个城市在哪个地区”，并强调“先以现实世界为参考”。因此 `StartPopulation` 只接收 `total` 与 `regions`，不接收任何人的八字；四柱是出生时刻的函数，不是人口生成输入。
- **接口**：`app-api::materialise::StartPopulation{total,regions}`；`worldctl new --beings <n> --region <name>[,<name>...]`。`total` 限 `1..=100000`；空 `regions` = 全部 14 个 Location，非空按 `Region.name` 精确匹配。未知 Region、0 人、超上限返回 `INVALID_ARGUMENT`，退出码 2，不创建世界。不传参数仍走 R19 固定 28 人路径。
- **现实参照**：年龄仍用 `aging::initial_life` 的 12 桶金字塔（0–15 约 1/6、16–49 约 7/12、50–64 约 1/12、65–84 约 1/6）；性别仍由 `founder_sex` 的种子/id 摘要约 50/50；出生日由起始年龄反推，时/分沿用 R18 `fate-birth-time/1` 投影，四柱由 `birth::bazi_for_day` 排出。没有新增年龄表、性别比表或八字表。
- **分配**：先按 Region 过滤 Location，再把 N 人连续分配；`base=N/L`，前 `N%L` 个地点各多 1 人。默认 28 人（14 地点）恰好每地点 2 人，ID/hunger/energy/年龄流与 R19 逐位相同；1000 人为 6 个地点 72 人、8 个地点 71 人。
- **实测（release，seed 1）**：
  - 默认 28 人：初始 `8356c4135b7b4da9df658fdf5f6740476e1f002c8d06e750720c3e13943d7894` 不变；`--beings 28` 也回到同一哈希；1,000 tick `066d971c…`，一年 8,760 tick `e3d413501e81fb75b617b4abd49c8ef9039ad14801fdd69a0aac12cd5e82957f`，28 alive；`replay --to 8760` 的 `first_divergence=null`、`ticks_compared=7760`、保存哈希 `e3d41350…`。
  - 3 人：初始 `f408829f…`；1,000 tick `9d7ab061…`，3 alive；一年 8,760 tick `e43258a7…`，3 alive。
  - 3 人 + `--region "tropical_rainforest 1"`：初始 `0e7af74e…`，3 人全在该 Region 的 2 个 Location；1,000 tick `b9615c99…`，3 alive。
  - 1000 人：初始 `73978979…`；1,000 tick `110ce6ad…`，988 alive；一年 8,760 tick `a3f5e817…`，997 alive / 1,009 being（9 出生、12 死），1,000→8,760 用时 **123.07 秒**。这是“能运行”的读数，不是“能繁荣”：1000 人已超过默认地点承载，死亡是预期。
- **门禁**：`cargo test --workspace --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names` exit 0，**201 段 / 3,892 passed / 9 ignored / 1 filtered**；clippy 0、fmt 0、boundary 0、world-golden 234 向量 / 33 世界、kernel-vectors 50 向量 / 4,086 B、grid 15/15、generated/repo-map/assets/UI 类名全过。完整 `cargo test` 在当前宿主仍红 1 条 `mcp-client` 环境白名单用例（宿主注入 `SBOX_SHARED_DATA_NAME`，与 R20 代码无关）。人口六臂 **release 21/21 pass**（六臂哈希与 R19 逐一相同）；**debug `just test-population` 仍是偏差**：`many_worlds_stop_shuttling_too` 在第 8 个世界 `high_fantasy` 前 OOM（`memory allocation of 1310720 bytes failed`，exit `-1073740791`），单跑同测复现，判定为宿主 debug 内存/commit 压力；要消掉需更大内存机器复跑或拆该 8 世界用例。
- **D 级**：`CAP-050` / `CAP-120` 仍 **D2**。新增的是开局参数与三档实测，不是现实城市/地区模型；没有独立 `City` 实体，不能把 `Location` 冒充“宿州”之类真实城市。
- **未达成 / 遗留**：没有真实城市/行政区命名层、家庭/户、婚姻/意愿、抚养义务与继承顺序；1000 人承载、饥荒与长期人口趋势只记录为读数，未调参；`census` 诊断路径仍不经过 `materialise`，没有出生台账；`BirthRecord` 在 R20 时仍未进投影/UI（R21 已补 `being_list`/Studio）；出生时刻仍是民用投影，无真太阳时/经纬度/真实星历。

### R21 出生台账进投影与 Studio 生灵表（r21-birth-projection，2026-11-29）

- 状态：**passed（R21 范围）**。R19 的 `BirthRecord` 不再只存在于状态与测试里：正式开局的 `being_list` 每行都带性别、整岁、四柱、五行与实际出生时分，Studio 生灵表新增“出生”列。证据包 [`jobs/r21-birth-projection/`](../jobs/r21-birth-projection/)。
- **接口**：`BeingRow` 末尾追加 `birth: BirthRow | null`（additive，不改已有字段语义）。`BirthRow` 展开 `birth_day/hour/minute/sex/father_id/mother_id/ancestral_virtue/pillars[4]/element_counts[5]`，并派生 `age_days`/`age_years`；`birth_day` 是 JSON number（世界日远小于 2^53，不用 `BigInt`）。无台账才是 `null`，UI 显示“未登记”，不生成默认八字。
- **只读边界**：投影只读 `WorldState.society.births`，四柱只经 `fate-engine::constants` 转文本；年龄由 `culture::day_of` 与 `state.rules.days_per_year` 算，不硬编码 365。没有改 schema（仍 26）、快照、RNG、tick 或 `PopulationSystem`。
- **实测**：seed `20261129`、`realistic_earth`、28 人的 `worldctl query --view being_list --limit 500` 返回 28 行，28 行 `birth` 非空；首行 `丙子/庚子/癸卯/壬戌`、男、3 岁、出生日 -1095、时 19 分 9、五行 `[1,1,1,1,4]`。无台账分支由单测夹具覆盖（`birth: null`），不是从真实 census 编造。
- **门禁**：`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` exit 0，**201 段 / 3,893 passed / 9 ignored / 1 filtered**；`just check-generated`、`just check-ui-classes`（924 CSS / 803 JSX / 0 orphan）、`pnpm --dir apps/studio typecheck`、Studio 68 条定向测试 + 全量 84 文件 / 1,278 条、契约包 30 条、clippy 0、fmt 0。完整 `cargo test` 无 `--jobs 2` 在本机当前会话曾因宿主页面文件/commit 压力失败（`os error 1455`），低并发复跑全绿；这是本机内存条件，不是 R21 代码回归。
- **D 级**：`CAP-120` 仍 **D2**；`S6-E7` 仍 D2。投影/UI 只让已有出生事实可读，没有新增现实出生登记、真太阳时、经纬度、家庭/户或继承。
- **未达成 / 遗留**：家庭/户、婚姻/意愿、抚养义务与继承顺序未建（OPEN-45 仍部分）；`census` 仍无出生台账；`day_index + slot` 配对仍是临时规则；`app-api` 旧命盘导出仍走代理生日；没有独立 `City`/真实地名（OPEN-46）。

### R22 出生户：户号、同户存活人数与 Studio 出生列（r22-birth-household，2026-11-29）

- 状态：**passed（R22 范围）**。`BirthRecord` 不再只有出生事实，还带一个稳定的**出生户号**；正式开局的 `being_list` 与 Studio 出生列能读出“这个人和谁同一户、同户还有几个活人”。证据包 [`jobs/r22-birth-household/`](../jobs/r22-birth-household/)。
- **数据**：`BirthRecord` 末尾追加 `household_id: u32`（0 = 未立户，字段在 `bazi` 之后），`SchemaVersion` 26 → 27。没有新 `Mutation`；开局既有居民由 `app-api::materialise` 在写完出生台账后调用 `birth::assign_founder_households`，按 `Location` 的 `BTreeMap` 顺序、地点内 being id 升序，以固定尺寸循环 `[2,2,3,2,1,3,2,4,2,1]`（10 户 22 人，平均 2.2 人/户）切户，户号从 1 连续；新生儿 `newborn_household` 优先继承母亲户号，无母亲继承父亲，均无则 0。重复调用不重分已分户居民。
- **投影/UI**：`BirthRow` 末尾追加 `household_id` / `household_size`；户内人数只统计同户号且 `alive` 的 being，0 户不计，投影对每页只扫一次 `society.births`。Studio 出生列显示“男 · 32 岁 · 户 7（2 人）”，无台账仍“未登记”、户号 0 显示“未立户”，`title` 标明“出生户，不是当前住址”。
- **实测**：seed `20261129`、`realistic_earth`、默认世界名“类地世界”。28 人 `world_id=421177be…`、`state_hash=d1f309c9…`、`being_list` 28 行 / 28 条 birth / 14 个不同户号、每户 2 人；3 人 `state_hash=8c64bceb…`、3 行 / 3 户（3 个地点各 1 人）；1000 人 `state_hash=15600c3f…`、`being_list` 两页共 1,000 行 / 1,000 条 birth / 462 户，1–4 人/户分布 `92/244/84/42`。1000 人第二页游标 `p1.421177be….AEAA…PU` 已取完，`next_cursor=null`。
- **门禁**：`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` exit 0，**201 段 / 3,897 passed / 9 ignored / 1 filtered**；clippy 0 warning、fmt 0；`just check-generated`、`just check-boundaries`（339 .rs / 251 UI / 0 violations）、`just check-assets`（15 JSON / 117,280 bytes）、`just kernel-vectors`（50 向量 / 4,086 bytes）、`just world-golden`（234 向量 / 33 世界）、`just check-ui-classes`（924 CSS / 803 JSX / 0 orphan）、`just repo-map`/`check-repo-map`（158 行）、`node jobs/grid-audit-v2/verify-grid-audit.mjs`（PASS 15 / FAIL 0）、`corepack pnpm -r lint`、`packages/contracts` 30 条、Studio 定向 2 文件 / 69 条、Studio 全量 84 文件 / 1,279 条全部 exit 0。`just test-population` exit 0（8 条基线测试，171.0 秒）；六臂 alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输四项逐位不变，只重钉六条 `state_hash`。
- **与 R21 的差异**：28 人首行四柱/性别/出生时刻与 R21 不同，不是 R22 破坏 RNG：R21 世界名是“R21 出生投影”、R22 用默认“类地世界”，`founder_sex` / `projected_birth_time` 都把 `world_id` 纳入 BLAKE3，同一 seed 的 world_id 不同就会得到不同投影。world_id 与 state_hash 已记录，未用 R21 的 schema 26 世界继续查询。
- **D 级**：`CAP-121` **D2**；`S6-E7` 仍 D2。户号是出生事实标签，`[2,2,3,2,1,3,2,4,2,1]` 是作者设定/SEEDED（只对瑞士 2023 约 2.2 人/户做粗对齐），不是住户调查分布校准；不判 D3。
- **未达成 / 遗留**：没有 `Household` 实体、户主、成员表、住址、当前共居地址或搬户；没有婚姻/意愿、抚养义务、继承顺序；`census` 仍不经过 `materialise`，没有出生台账；没有独立 `City`/真实地名（OPEN-46）。

### R23 SEIR 病死并入死亡账本（r23-seir-death-ledger，2026-11-29）

- 状态：**passed（R23 范围）**。`seir.died` 不再是永久悬空的 SEIR 事实：`AgingSystem` 在下一个日界读到它，对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died` 与 `being.death_cause=Disease(6)`；SEIR 本身仍只写事实。证据包 [`jobs/r23-seir-death-ledger/`](../jobs/r23-seir-death-ledger/)。
- **边界**：不新增系统 id，不改 `seir_system.rs`、`SchemaVersion`、快照、RNG、tick 顺序或死亡载荷布局；不改遗产分配规则；`seir.died` 的一天延迟是 `AgingSystem` 日界节奏的已知代价，不是同 tick 即时死亡。
- **实测**：默认 28 人、seed `20261129`、`realistic_earth`、世界名“类地世界”，初始 `state_hash=d1f309c9…`，一年 8,760 tick `state_hash=8e8aa361d7fc3a0b68b7b7722e5b7a908c2239999e5d25bdbd1dde349344125c`，`world_overview` 28 alive / 28 being / 14 location / year 2；`event_feed` 全量 4,102 条、`seir.census` 102 条，实时窗口内 `seir` 转移与 `being.died` 均为 0。**补充档案审计**：`narrative-archive.bin` 5,599 条记录（through 37,421）里有 **6 条 SEIR 转移**——2 条 `seir.exposed`（tick 0/43）、2 条 `seir.infectious`（tick 26/48）、2 条 `seir.recovered`（tick 97/121）、0 条 `seir.died`；所以默认一年有 **2 例轻症、0 例疾病死亡**，`being.died`/`being.death_cause` 仍为 0。不能用实时 `event_feed` 推断“全年无病例”；收口路径仍只由单元夹具证明，不能声称“默认年疾病死亡已发生”。`worldctl replay --to 8760` exit 0、`ticks_compared=8760`、`first_divergence=null`、保存快照 `state_hash=8e8aa361…`。
- **门禁**：全量 **201 段 / 3,899 passed / 9 ignored / 1 filtered**（R22 为 3,897，新增 2 条 `aging_system` 测试）；`cargo test -p world-sim --lib aging` 36 passed、`--lib seir` 20 passed（含 `the_system_never_touches_being_alive`）；clippy 0、fmt 0；`just check-generated`、`check-boundaries`（851 files / 0 violations）、`check-assets`（15 JSON / 117,280 bytes）、`kernel-vectors`（50 向量 / 4,086 bytes）、`world-golden`（234 向量 / 33 世界）、`check-ui-classes`（924 CSS / 803 JSX）、`repo-map`/`check-repo-map`（158 行）、`grid-audit`（PASS 15 / FAIL 0）、`just test-population`（8 条基线 + budget/coverage/migration/money/movement/stages，200.5 秒）全部 exit 0；六臂 `state_hash` 与计数、逐地点死亡、粮食、运输不变。
- **D 级**：`CAP-050` 仍 **D2**；`S6-E7` 仍 D2。收口不是疾病发生率模型，也不提供医疗、接触网络、免疫期或多年回放。
- **未达成 / 遗留**：`seir.died` 只在下一次 `AgingSystem` 日界收口（最长约一天），当日 `PopulationSystem`/需求系统仍可能看到 `alive=true`；没有新增疾病/意外概率模型（SEIR 参数仍是 R7a 的 5% 引入 / 26% 传播 / 0.1% CFR）；默认一年有 2 例 SEIR 轻症但无疾病死亡，真实疾病死亡证据仍只有夹具；婴儿/孕产妇死亡与多年回放仍未做。
- 后续世界：`Archetype::ALL` 的 11 个原型就是变化轴（高魔、低魔、科幻、垂死、海洋、沙漠、冰封、丛林、双星、自定义）；R11/R12 只锁定第一个，不把现实参照外推到全部原型。

### R24 出生户摘要投影（r24-household-summary，2026-11-29）

- 状态：**passed（R24 范围）**。`BirthRow` 末尾追加只读 `household: HouseholdSummary | null`：从同一批 `BirthRecord` 派生同户成员数（含死者）、存活数、推定户主（存活成员中出生日最早，平局取 being id 较小）与存活成员当前最常见地点（平局取 location id 较小）；`alive_count=0` 时 head/location 全 `null`。证据包 [`jobs/r24-household-summary/`](../jobs/r24-household-summary/)。
- **边界**：不是 `Household` 实体；没有户主变更、成员表、住址、婚姻、抚养或继承。`household_size` 仍等于存活人数；户号 0/无台账仍 `null`。不改 schema/快照/RNG/tick/状态写者，不新增 `ProjectionView`。
- **实测**：默认 28 人、seed `20261129`、`realistic_earth`，初始 `d1f309c9…`，一年 8,760 tick `state_hash=8e8aa361d7fc3a0b68b7b7722e5b7a908c2239999e5d25bdbd1dde349344125c`（与 R23 同 seed 逐位一致，证明只读投影未改状态）；`world_overview` 28 alive / 28 being / 14 location；`being_list` 28 行、`next_cursor=null`，**28 行全部有 `birth.household` 摘要，14 个出生户，每户 2 人**，没有缺失；`being_list` 响应 19,826 字节，`headMatches=14`（每户一名推定户主）。`replay --to 8760` 比较 8,760 tick，`first_divergence=null`，`saves_verified[0].state_hash=8e8aa361…`。
- **门禁**：全量 Rust **201 段 / 3,900 passed**（R23 为 201/3,899，新增 1 条 app-api 投影测试，段数不变）；Studio typecheck、69 条定向前端测试、全量 **84 文件 / 1,279 passed**、契约包 **30 passed**、clippy/fmt、`check-generated`、边界（851 files / 0 violations）、UI classes、population（227.3 秒）全部 exit 0，见 `gates.txt`。`CAP-050` 仍 D2、`S6-E7` 仍 D2。

### R25 分年龄生育形状（r25-age-specific-fertility，2026-11-29）

- 状态：**passed（R25 范围）**。`aging::FERTILITY_RATE_PER_MILLION_PER_YEAR` 取 UN WPP 2024 瑞士 7 段年龄别生育率（15–19 1.5‰、20–24 19.7‰、25–29 72.1‰、30–34 111.0‰、35–39 68.0‰、40–44 15.3‰、45–49 1.4‰）；`PopulationSystem` 的母亲从 `(day_index+slot+1) % mothers.len()` 改为按 `fertility_weight` 加权抽签。总出生概率仍由 `birth_chance_per_million(residents, 9‰/年, days_per_year)` 决定，**不把 TFR 1.44/1.29 当成世界总生育率**；父亲仍按 `day_index + slot`。证据包 [`jobs/r25-age-specific-fertility/`](../jobs/r25-age-specific-fertility/)。
- **边界**：无年龄台账用显式回退权重 50,000；只有一个候选不抽签；权重全零退回旧顺序；额外 RNG 只在“真出生且多候选”时消耗。无 schema/快照/线缆/UI 改动；没有婴儿/孕产妇死亡、婚姻、户实体、疾病概率或多年回放。`CAP-050`/`S6-E7` 仍 D2，OPEN-44 只部分解决。
- **门禁**：全量 Rust **201 段 / 3,904 passed**（R24 为 201/3,900；新增 aging 2 条、population 1 条、demography 1 条）；六臂 `just test-population` 179.7 秒，六条 `state_hash`、alive/births/deaths、逐地点死亡、粮食、运输逐位未动（六臂 births 全 0）；默认 28 人 replay 8,760 tick `state_hash=8e8aa361…`、`first_divergence=null`。真实 1000 人一年 8,760 tick **112.36 秒**、`state_hash=4e053372…`、995 alive / 1,010 being / 10 出生 / 15 死；10 位母亲生育时年龄 21–40 岁（20–24 2、25–29 2、30–34 4、35–39 1、40–44 1，15–19 与 45–49 各 0）。R20 同 seed 是 997/1,009/9/12；母亲 id 改变会改子女八字/性别，再改后续配对与死亡，计数移动是下游效应，不是断言放宽。

### R26 户实体 v1（r26-household-entity，2026-11-29）

- 状态：**passed（R26 范围）**。`Society` 末尾追加 `households: BTreeMap<u32, Household>`；`Household{id:u32, founded_tick:Tick, members:BTreeSet<EntityId>}`，成员表含死者，不是住址或完整家庭。`SchemaVersion` 27→28，`world-store` 只支持 28，27 及更旧在容器头拒绝。证据包 [`jobs/r26-household-entity/`](../jobs/r26-household-entity/)。
- **写入点**：开局 `birth::assign_founder_households` 沿用 R22 的切户算法，同时建实体、回写 `BirthRecord.household_id` 并把成员插入 `BTreeSet`；运行期只有 `applier::Mutation::SetBeingBirth` 在插台账后调 `enroll_in_household`，户号 0 不建实体、实体缺失时按当前 tick 建最小户。没有新增 mutation，`change.rs` 未动。
- **投影**：`app-api::projection::household_summaries` 优先按 `Household.members` 分组，只对没有实体户的台账回退旧分组；推定户主/当前最常见地点仍只读派生，`BirthRow.household` 形状不变，不新增 view/UI/线缆字段。
- **门禁**：全量 Rust **201 段 / 3,905 passed**（R25 为 201/3,904；新增 birth 1 条，`app-api` 物化/投影断言扩写但不增段）；kernel 向量因 `schema_version` 27→28 改 2 行并按既有 50 向量重生成；六臂 `just test-population` **165.0 秒**，alive/births/deaths、逐地点死亡、粮食、运输逐位未变，只重钉六条 `state_hash`（trade_off `1193e4f1…`、trade_on `962dfc4c…`、movement_on `791d0af5…`、world_live `42d4807c…`、forage_only `ea2a9a3f…`、nature_live `d000c8ce…`）。`cargo clippy`/`fmt`/`check-generated`/`check-boundaries`/`check-assets`/`world-golden`/`check-repo-map`/grid 全过。
- **真实世界**：28 人 seed 1 初始 `926e947b…`、14 户 1..14 各 2 人、28 行全部有摘要；一年 8,760 tick **23.21 秒**、`9c5e244b…`、28 alive / 28 being / 14 location，`replay --to 8760` `ticks_compared=8760`、`first_divergence=null`。1000 人 seed 20261129 初始 462 户、`18eaa3c8…`；1,000 tick **6.46 秒**、`8f11bf47…`、1001 being / 986 alive / 462 户，1,001 行全部有摘要、无户号 0，说明新生已入籍且未另开新户。
- **未达成 / 遗留**：没有户主、住址、婚姻/配偶、监护/抚养、继承顺序；没有迁出/分家/合并/户主变更命令；每户尺寸是作者设定/SEEDED；`census` 仍无出生台账。`CAP-121`/`S6-E7` 仍 D2，OPEN-45 只解决“实体/成员表”。

### R27 家庭 v1（r27-family-v1，2026-11-29）

- 状态：**passed（R27 范围）**。`Society` 末尾追加 `marriages: BTreeMap<u32, Marriage>` 与 `guardians: BTreeMap<EntityId, EntityId>`；`Marriage{id, first, second, started_tick, ended_tick}`，`ended_tick=None` 才是有效婚姻。`SchemaVersion` 28→29，`world-store` 只支持 29，28 及更旧在容器头拒绝。证据包 [`jobs/r27-family-v1/`](../jobs/r27-family-v1/)。
- **婚姻**：`FamilySystem`（id 53，`ResolveDomains`，日频 24 tick，只读写 `Society`，`parallel_safe=false`）每户每日最多 16 段；候选是成年人、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁；按地点、年龄、id 稳定贪心配对，不用 RNG。`Mutation::AddMarriage`/`EndMarriage`/`SetGuardian` 的 ordinal 57/58/59，applier 校验双方在世、有出生台账、异性、`first<second`、婚姻号未占用、双方无有效配偶；`EndMarriage` 只接受仍有效婚姻；`SetGuardian Some` 必须同户、成年、在世、非本人。`AddMarriage`/`EndMarriage` 的起止 tick 由 applier 从 `state.meta.tick` 写。
- **丧偶**：`AgingSystem` 在死亡收口后结束死者有效婚姻；`needs`/`war`/`exploration` 等直接杀死的配偶由下一日界 `FamilySystem` 兜底，所以有效婚姻不会长期挂死者。
- **监护**：孤儿（父母双方都不在世）优先由同户最年长成年在世成员监护；没有候选人时保持无监护人。`FamilySystem` 每次只写一条 `SetGuardian`，不出现 clear+set 同字段双写。
- **继承**：遗产不再按同地点活人平分，改为 `family::heirs` 第一非空层独占：有效配偶 → 子女 → 同户存活成员 → 同地点存活者 → 国库；未成年继承人的份额若监护人在世且不是同 tick 死者，记到监护人钱包，否则记给本人。
- **生育**：`PopulationSystem` 先选母亲，再 `choose_father`；母亲有有效配偶且配偶仍在 `fathers` 集合时优先配偶，否则退回 `fathers[(day_index+slot)%len]`，不新增 RNG 抽取。
- **门禁**：全量 Rust **201 段 / 3,914 passed / 9 ignored / 1 filtered**（R26 为 201/3,905；新增 `family`/`family_system`/`aging`/`app-api` 定向用例，注册表冲突集 927→964）；`cargo clippy --all-targets --all-features -- -D warnings`、`cargo fmt --check`、`check-generated`、`check-boundaries`（853 files / 0 violations）、`check-assets`（15 JSON / 117,280 bytes）、`kernel-vectors`（50 向量 / schema 29）、`world-golden`（234 向量 / 33 世界）、`check-repo-map`（159 行）、grid（PASS 15 / FAIL 0）全 exit 0。
- **人口六臂**：`just test-population` **170.7 秒** exit 0；alive/births/deaths、逐地点死亡、粮食、运输逐位未变，只重钉六条 `state_hash`（trade_off `f5bf3b13…`、trade_on `f31a4a38…`、movement_on `29c29195…`、world_live `b00ca839…`、forage_only `b55949…`、nature_live `d2661a03…`）。census 夹具没有出生台账，婚姻建不起来，但 `FamilySystem` 每个日界写 `SetLastRun`，所以六条哈希因 schema 29、两张空家庭表与新系统换新。
- **真实世界**：28 人 seed 1 初始 `fe7df288…`；一年 8,760 tick **25.43 秒**、`201b1313…`、28 alive / 28 being / 14 location、1 段有效婚姻、3 个孤儿有监护人、总货币 28,000 文（钱包 26,242 + 国库 1,758）守恒；`replay --to 8760` `ticks_compared=8760`、`first_divergence=null`。1000 人 seed 20261129 初始 `9a902d11…`；1,000 tick **8.00 秒**、`4a7bec7c…`、1001 being / 986 alive / 462 户、247 段有效婚姻、202 个孤儿（163 个有监护人）、总货币 1,000,000 文（钱包 997,345 + 国库 2,655）守恒；`replay --to 1000` `ticks_compared=1000`、`first_divergence=null`。
- **未达成 / 遗留**：没有离婚/再婚/收养/遗嘱/遗产税；没有户主/住址/迁出/分家/合并；婚姻只按同地点与年龄/id 贪心，不是意愿模型；`heirs` 第一非空层独占是作者规则，不是中国/瑞士继承法校准；`census` 仍无出生台账。`CAP-120`/`CAP-121`/`S6-E7` 仍 D2，OPEN-45 只收窄“基础婚姻/监护/继承”。

### R28 城市/地区层级（r28-city-hierarchy，2026-11-29）

- 状态：**passed（R28 范围，城市层 D2；真实地形/行政区仍缺）**。`Physical` 末尾追加 `cities: BTreeMap<EntityId, City>`；`City{id, region, name, founded_tick, locations: BTreeSet<EntityId>, reference: Option<CityReference>}`。`SchemaVersion` 29→30，`world-store` 只支持 30，29 及更旧在容器头拒绝，无迁移器。证据包 [`jobs/r28-city-hierarchy/`](../jobs/r28-city-hierarchy/)。
- **城市是什么**：区域内的地点集合，不是行政区。复用 `EntityKind::Settlement`，`counter=region_counter`；每个 region 一座城，`name="{region_name}城"`，`founded_tick=初始 tick`，覆盖该区全部 2 个 Location。城市不跨区域，地点仍只挂 `region`；没有边界、政府、独立财政、城市人口普查、建城/拆城/迁城命令。
- **现实参照**：`world-sim/src/geo.rs` 给 15 个气候码各配一座现实城市（马瑙斯/孟买/达累斯萨拉姆/利雅得/乌鲁木齐/乌兰巴托/巴塞罗那/宿州/伦敦/芝加哥/丹佛/雅库茨克/诺里尔斯克/伊卢利萨特/拉萨），坐标是整数微度；`CITY_REFERENCE_NOTE` 明写“作者选取的 15 个气候代表城市，坐标为公开城市中心近似值（±0.01°），不是世界坐标”。未知气候码返回 `None`。
- **投影/UI**：`GeographyView.cities` 与 `CityRow{id, region, region_name, name, founded_tick, location_count, alive_beings, reference_*}`；`LocationRow` 追加 `city`/`city_name`。Studio 地理面板加城市指标、城市表、地点“所属城市”列；无参照显示“无现实参照”，无城市显示“未归属城市”。`worldctl info` 追加只读 `city_count`。
- **门禁与真实世界**：全量 Rust 与 `kernel-vectors`/`world-golden`/边界/资产/生成物/网格见 `gates.txt`；`kernel-vectors` 50 向量 4,086 字节、只有 `domain.envelope.command` 因 schema 30 换值；`world-golden` 234 向量不变。28 人 seed 1 初始 `d1698d50…`、一年 8,760 tick `30d50da0…`、28 alive / 28 being / 7 城 / 14 地点；1000 人 seed 20261129 初始 `8d5a0f96…`、1,000 tick `0ca40d8c…`、1001 being / 986 alive / 7 城。两档 `replay` 均 `first_divergence=null`；事件与变更计数和 R27 逐位相同（28 人 54,845 / 1,856,570；1000 人 7,829 / 4,403,465），只有 `state_hash` 因 schema+`cities` 换新。
- **未达成 / 遗留**：没有真实 DEM 栅格/heightmap；跨区域路程仍是曼哈顿距离加 0–2 个地形跳（R76 按高程差派生），不是真实路网；城市无边界/政府/财政/人口普查/建城拆城迁城；现实参照不是世界坐标，也不是全球城市抽样；`--region` 仍只选引擎 Region 名。`S6-E1`/`S7-E1` 保持 D2（R76 深化地形派生），真实地理仍缺；OPEN-46 只收窄“有无 City”，未关闭真实行政区/经纬度。

### R29 疾病与医疗（r29-disease-medical，2026-11-29）

- 状态：**passed（R29 范围；疾病/医疗 D2，不是 D3）**。`WorldState` 末尾追加 `health: Health { immunity_until: BTreeMap<EntityId, u32> }`；`SchemaVersion` 30→31，`world-store` 只支持 31、30 及更旧在容器头拒绝，无迁移器。证据包 [`jobs/r29-disease-medical/`](../jobs/r29-disease-medical/)。
- **免疫进状态**：`u32` 是本地日，`day < until` 免疫、到期当天起可再感染；免疫期 `IMMUNITY_DAYS=180` 是“一个流感季”的设计默认，没有同株血清学数据。SEIR 的易感集合改为“当前 E/I + 未免疫”，不再把全部历史转移当终身免疫；这解决了归档折叠后“失忆”或“永久免疫”的语义问题。
- **引入与传播**：只在没有活跃病例的日界抽 `INTRODUCTION_PROBABILITY_BP=50`（0.5%/日，一年期望约 1.8 次）；传播仍按同地点人口，`INFECTION_PROBABILITY_BP=2600`，目标过滤当前病例、本 tick 刚暴露与免疫期内的人。
- **分年龄 CFR 与医疗容量**：五档 `[10,2,5,15,60]` bp（0–4/5–17/18–49/50–64/65+），总体仍锚 0.1%；治疗容量 = 每地点 `life::medical_level(food_capacity)` 的 1–5 位，当天活跃病例按 being id 排序，序号小于容量者按 `TREATED_CFR_FACTOR_BP=4000`（40%）折减；治疗不是自动全愈。没有医院/医生实体、医疗财政、药品供应链、接触网络或家庭内传播。
- **疾病改精力**：暴露时同一 change set 写 `SetBeingEnergy`，精力减 `DISEASE_ENERGY_COST_BP=1500`（最低 0），恢复不额外补；疾病第一次真的改变行为，而不只是账本。
- **孕产妇/婴儿死亡**：Aging 在日界扫描出生日为昨天的 `BirthRecord`，对仍活母亲按 MMR `5/100000` 抽一次（<18 2×、35–39 2×、40+ 5×），命中 `Maternal=8`；对 `age_days < 365` 的活人每日按 NMR `2.4/1000` 折日风险（6 百万分/日）抽一次，命中 `Infant=9`；两条都走既有 `record_death`，不改死亡载荷。
- **投影与 UI**：新增 `HealthView`/`ClinicRow`，报免疫人数、活跃病例、E/I、每地点容量/活跃/在治/未治与三类死亡计数；只作为 `state_view::health` 模块级投影和 `worldctl info.health` 输出，**没有**加入 `StateLayerKind` 第六层，也没有 Studio 新面板（R29 契约 forbid `apps/studio/**`）。
- **门禁与真实世界**：全量 Rust **201 段 / 3,933 passed / 0 failed / 9 ignored / 1 filtered**，fmt/clippy 0，`check-generated`/边界（856 文件 0 violation）/资产/kernel 50 向量/world-golden 234 向量/repo-map 全过，144 格审计 PASS 15 / FAIL 0（D1 77 / D2 23 / N/A 44）；六臂 `just test-population` **170.4 秒 exit 0**，六组计数/逐地点死亡/粮食/运输逐位未变，只重钉六条哈希。完整门禁见 [`jobs/r29-disease-medical/gates.txt`](../jobs/r29-disease-medical/gates.txt)。28 人 seed 1 初始 `e94e0d14…`、一年 8,760 tick `e15625d4…`、28 alive / 28 being / 0 出生 / 0 死，`health` 全零，归档 8,674 条无 SEIR 记录（R28 同 seed 的 6 条 SEIR 转移在这一年没有出现）；1000 人 seed 20261129 初始 `666e6d89…`、1,000 tick `645f9d1f…`、1001 being / 986 alive，`health` 有 **41 活跃病例（33 暴露 + 8 感染）、98 免疫、1 在治**，全部在 `tropical_savanna site 2`，疾病/孕产妇/婴儿死亡均为 0；两档 replay `first_divergence=null`。Studio 与 `just verify` 未跑（契约 forbid `apps/studio/**`；本机 ruff/pnpm 环境阻塞），原因与替代证据写在 `verification.md` §7。
- **计数变化**：28 人事件 54,839 / 变更 1,856,564，比 R28 少 6/6（R28 的 6 条 SEIR 转移在 R29 没有触发）；1000 人事件 7,843 / 变更 4,402,081，比 R28 多 14 条事件、少 1,384 条变更。后者尚未逐系统归因，记为待解释，不写成“疾病让世界少干活”的结论。
- **未达成 / 遗留**：CFR/MMR/NMR 是公开参照下的 D2 参数，不是年龄别真实校准；没有多种疾病、疫苗/隔离/口罩/行为反应、医院/医生实体、医疗财政、药品供应链、接触网络图或家庭内传播；28 人默认年没有病例，孕产妇/婴儿路径只由诊断夹具证明；多年回放与档案上限留给 R30。`S6-E7`/`CAP-050`/`CAP-053` 仍 D2，`S7-E7` 仍 D1；OPEN-44 只收窄疾病/医疗 v1。

### R30 多年回放、档案上限与性能（r30-multi-year，2026-11-29）

- 状态：**passed（R30 范围；十年回放与档案护栏 D2，不是 D3）**。证据包 [`jobs/r30-multi-year/`](../jobs/r30-multi-year/)。
- **十年同哈希**：28 人 seed 1 世界跑到 **87,600 tick**。10 段 × 8,760 tick 的跨进程分块（每段新进程、重新加载、重建归档镜像、校验链、保存）与一次进程内分 9 批 `advance`（只保存一次）得到**逐位相同**的 `state_hash=05cc9d7a…`，`events=544,485`、`mutations=17,529,356`、`archive_bytes=9,131,407` 也完全相同；只有 `generation` 不同（11 vs 2），因为它不进哈希。十段每段都通过归档链与快照哈希校验，等于十次独立加载校验；分块世界 `replay --to 87600` 为 `first_divergence=null`、`ticks_compared=8760`（只覆盖最后一年，因为快照只保留最近两代）。
- **十年读数**：27 alive / 30 being（2 出生、3 死亡，年龄 92/94/93 岁）、7 城 / 14 地点 / 128 物种、`health` 4 免疫 / 0 活跃 / 0 疾病-孕产妇-婴儿死亡；归档 **100,835 条 / 9,131,407 字节**（约 90.6 字节/条），`history_records` 与 `archive_records` 一致；`payload_len=487,913`（一年为 475,356，十年只涨 2.6%）。
- **性能**：十年分块端到端 **1,175.30 秒**（单段 29.4–177.3 秒），峰值工作集 48.5 MB；一次进程 **2,567.62 秒**（2.18 倍）、峰值 146.7 MB（3.02 倍），逐批 CPU 从约 100 秒/10,000 tick 涨到约 290 秒/10,000 tick。口径是进程端到端，不能与 `docs/10` §4.1 的进程内探针直接比较。见 [`docs/10`](10-performance-budgets-and-transport.md) §4.2。
- **档案读取护栏**：`world_store::archive::MAX_ARCHIVE_RECORDS=1_000_000`、`ArchiveError::TooManyRecords { found, limit }`、`ArchiveFile::read_all_limited`。上限在 `std::fs::read` 之前用头部 `records` 判断，所以被放大的头部不会先吃内存；只收紧不放大；不进快照、不改 `FORMAT_VERSION`。`worldctl info` 追加 `archive_records`/`archive_bytes`/`history_records`。
- **不做的事**：**不截断 `Narrative.history`**。30 多个折叠读取者（`culture`/`law`/`life`/`underworld`/`exploration`/`industry`/`military`/`politics`/`stage`/`seir`/`aging` 等）依赖 `folded_events()` 的全历史；截断会让 one-shot 与分块得到不同人口，正是 R14 关闭 OPEN-43 时修掉的缺陷。有界内存的前提是把折叠结果物化成状态字段，登记为 `OPEN-47`；分层归档同样未做（要动 `FORMAT_VERSION` 与跨段链，需 ADR）。
- **门禁**：全量 Rust **201 段 / 3,934 passed / 0 failed / 9 ignored / 1 filtered**（R30 只加 1 条归档读取上限测试、改 `worldctl info` 三个字段，段数 201 与 R29 相同、passed 多 1 条），fmt/clippy 0，`check-generated`/边界/资产/kernel/world-golden/repo-map 全过，144 格审计 PASS 15 / FAIL 0。完整门禁见 [`jobs/r30-multi-year/gates.txt`](../jobs/r30-multi-year/gates.txt)。Studio 与 `just verify` 未跑，原因同 R29。
- **未达成 / 遗留**：1000 人 × 十年没跑；没有 profile 拆分单段墙钟；`MAX_ARCHIVE_RECORDS` 只由 3 条记录的夹具证明，没有真实超限世界；3 位死者没有逐条读 `being.died`，不写“3 条都是 Fate”。`S6-E13`/`S7-E13` 仍 D2，`S6-E15` 仍 D1。`CAP-005` 仍“部分”。

### R31 玩家命令闭环（r31-player-command，2026-11-29）

- 状态：**passed（R31 范围；命令管道与 Studio 面板 D2，不是 D3）**。证据包 [`jobs/r31-player-command/`](../jobs/r31-player-command/)。
- **三条命令**：`set_market_tax`（19 B）、`treasury_grant`（25 B，只允许正数，国库扣、钱包进，钱只搬运）、`order_being`（18 B）。`world-domain::command` 定长编解码；`world-sim::command` 固定裁决顺序：世界不符 → 会话内重复 → 未来 tick → revision 不符 → 未知 kind → payload 解码失败 → 领域校验；拒绝码 `PERMISSION_DENIED`/`FUTURE_COMMAND`/`STALE_COMMAND`/`UNKNOWN_COMMAND_KIND`/`MALFORMED_COMMAND`/`UNKNOWN_MARKET`/`UNKNOWN_BEING`/`UNKNOWN_INTENT`/`TREASURY_INSUFFICIENT`/`AMOUNT_OVERFLOW`。
- **审计与幂等**：每条决定写 `command.accepted` / `command.rejected`（actor `User`、caused_by `Command`、payload ≤512 B 自编码）；同 ID 重提返回同一结果、只写 1 条事实；命令进 `QueuedCommand`，`advance` 在 `Stage::ValidateInputs` 落地，`replay_to` 注入同一批 changes。
- **入口**：`app-api::command::submit_player_command` → `Workspace::submit_player_command`（常驻世界线程里的同一会话）→ Tauri `player_command`；`worldctl command --kind ... [--ticks N]` 在同进程推进并保存（`info` 追加 `treasury`/`markets`）；Studio `CommandPanel` 挂在推进控件旁。
- **真实世界**：28 人 seed 1 初始 `e94e0d14…`；tick 1 `878a054d…`；税率 800 → tick 2 `d236805e…`；拨款 100 → tick 11 `c13f8a1e…`；forage → tick 12 `a7634dad…`；一年（8,760 tick）`31e0966f…`、28 alive / 28 being / 4,069 事件、`treasury=1708`、14 市场（1×800、13×500）。同 seed 同 tick 10：命令世界 `ac397fab…` ≠ 无命令对照 `fff281b8…`；两个独立世界走同一命令序列得同一 `ac397fab…`。
- **重放边界**：无命令世界 `replay --to 10` 得 `first_divergence=null`；含命令世界从命令前的存档重放必分叉（命令输入只在会话内存，`Narrative.history` 不记输入），`worldctl replay` 在分叉报告带 `hint`（只检测实时事件窗口内的 `command.*`）。跨进程幂等/重放/撤销登记 **OPEN-48**。
- **门禁**：见 `jobs/r31-player-command/gates.txt`；144 格审计 15 PASS / 0 FAIL，`S6-E12`/`S7-E12` 升 D2，分布 **D1 75 / D2 25 / N/A 44**。
- **未达成 / 遗留**：无权限分级、取消/撤销、建造/招募/战争/外交、多人；`SetBeingIntent` 白名单现有三个写入者（proposal、cognition、player），后续应收敛成显式的输入来源枚举。

### R33 真实公历投影（r33-real-calendar，2026-11-29）

- 状态：**passed（R33 范围；公历投影 D2，不是 D3）**。证据包 [`jobs/r33-real-calendar/`](../jobs/r33-real-calendar/)。用户口径：“日历先参考现实世界，现实世界为主”。
- **投影规则**：`crates/world-domain/src/civil.rs`，纪元 **1978-01-01**（Alptal 校准数据起点），Gregorian 闰年 4/100/400（2000 闰、2100 不闰）、月长 28/29/30/31、ISO 星期；Hinnant 整数算法，无浮点、无查表、不依赖平台 `libm`。
- **与 `WorldClock` 的分工**：`WorldClock.year` 仍是世界内固定 365 天的年编号（RNG 与年窗口用），`CivilDate` 是现实参照坐标（展示与校准用）；两者都从 tick 派生，tick 仍是唯一权威。**不改 `WorldClock`、不升 schema、不改任何 `state_hash`**；多世界各自配纪元要动 `WorldMeta`，留给后续。
- **证据**：`civil.rs` 7 条内嵌单测（8 个公历锚点、闰年规则、非法日期、17,897 天 round-trip、时钟投影、纪元前拒绝）；`crates/world-domain/tests/civil_anchors.rs` 对 `tests/data/civil_anchors.json` 的 **112 条 Python `datetime` 锚点**逐条比对（1978–2026 每年首末日 + 每个闰日 + 2100 边界），全过。
- **真实入口**：`worldctl info` 新增 `civil_date`/`civil_weekday`/`civil_day_of_year`。28 人 seed 1：tick 0 → `1978-01-01`（周日，doy 1）、`state_hash=e94e0d14…`；8,760 tick → `1979-01-01`（周一）、`state_hash=e15625d4…`；两条哈希与 R29 记录逐位一致，证明只读投影没有动状态。
- **未达成 / 遗留**：天文时间（日出日落/节气/星历，OPEN-07）、多速率时间轴、Studio 日期列、多世界各自配纪元；`S6-E0`/`S7-E0` 仍 D2，不声称 D3（公历是规范不是观测）。

### R34 太阳时间投影（r34-solar-time，2026-11-29）

- 状态：**passed（R34 范围；太阳时间 D2，不是 D3）**。证据包 [`jobs/r34-solar-time/`](../jobs/r34-solar-time/)。
- **投影规则**：`crates/world-sim/src/astro.rs`，NOAA 简化式（太阳赤纬 + 均时差 + 时角），日出阈值 `90.833°`（34′ 折射 + 16′ 日面半径）；纪元 `JD_1978_01_01 = 2_443_509.5` 与 R33 的 `CivilDate` 对齐。三角函数走 `world_math`（内部 `libm`），不调平台 `libm`；浮点只用于展示投影，不进入裁决、不写状态。
- **输出**：日出、日落、太阳正午、昼长、指定时刻太阳高度；极昼/极夜返回 `PolarState::PolarDay`/`PolarNight`，日出日落 `None`，不编造时间。
- **证据**：6 条模块单测（宿州/马瑙斯/伊卢利萨特极昼极夜/非法坐标/正午最高/重复调用逐位相同）；`crates/world-sim/tests/solar_anchors.rs` 对 `tests/data/solar_anchors.json` 的 **240 条 astral 锚点**（15 城市 × 16 日期）分层容差全过——中纬时间 ≤3 / 昼长 ≤6 分钟，高纬 ≤10 / ≤12 分钟，实测最大 3/6 与 8/11；极昼极夜 11 条只比 `PolarState`。
- **真实入口**：`worldctl astro --lat --lon --date [--tz-minutes] [--minute]`。宿州 2026-11-29：日出 417、日落 1024、正午 720、昼长 607 分钟，astral 为 414.7/1025.6/720/610.9（差 2.3/1.6/0/3.9 分钟）；诺里尔斯克冬至 `polar_night`；非法纬度 exit 2。
- **未达成 / 遗留**：极圈边缘日（太阳午夜/正午高度距阈值 <2°）与 astral 判定不一致，3 条锚点只断言返回自洽正午、不比时间；南半球高纬无锚点；海拔/地形/能见度未做；24 节气、月相、星历、潮汐不在 v1；世界内经纬度与 tick→当地时刻的映射未定（接 UI 前必须定）；`S6-E0`/`S7-E0` 仍 D2。

### R35 城市坐标与当地太阳时间（r35-city-solar，2026-11-29）

- 状态：**passed（R35 范围；D2，不是 D3）**。证据包 [`jobs/r35-city-solar/`](../jobs/r35-city-solar/)。用户 2026-11-29 定顺序“1 城市坐标 → 2 节气月相 → 3 Studio”，本批是第 1 步。
- **schema 31→32**：`CityReference` 末尾追加 `utc_offset_minutes: i16`（标准时固定偏移，不含夏令时）。`City.reference` 从“只展示”升级为“太阳投影的坐标与时区来源”，仍是 SEEDED 的作者参照（15 个气候代表城市）。`SUPPORTED_SCHEMA_VERSIONS` 同步为 `&[32]`，31 及更旧快照拒绝。
- **投影**：`world_sim::astro::city_solar(clock, tick, city)` = `civil_date_at` + `daylight`，返回 `CitySolar { civil_date, utc_offset_minutes, daylight }`；城市无 `reference` 返回 `CitySolarError::NoReference`。入口 `worldctl astro --world-dir <dir> --city <name|id>`。
- **证据**：`astro` 单测 8 条（新增 city_solar 正向 + 无参照拒绝）；28 人 seed 1 世界 7 城 tick 0 全部投影成功（马瑙斯 355/1092/738、孟买 432/1092/660、达累斯萨拉姆 371/1122/750、巴塞罗那 498/1052/555、丹佛 441/1006/565，伊卢利萨特与诺里尔斯克 1978-01-01 为极夜、日出日落 `null`）；未知城市 exit 2 并列出 7 城、`--city` 缺 `--world-dir` exit 2。
- **重钉**：28 人初始 `d925f981…` / 一年 8,760 tick `6788cdbd…`（1979-01-01，debug 158.74 秒）；1000 人 seed 20261129 初始 `ff89d713…` / 1,000 tick `0abf9c22…`（1978-02-11，7 城）；六臂计数逐位不变（trade_off 746/0/254，其余 988/0/12），只有六条 `state_hash` 换新；`world-golden` 234 vectors 不变（生成器未动），`kernel-vectors` 4 条 envelope 的 `schema_version` 31→32。
- **未达成 / 遗留**：夏令时、地形遮挡、海拔修正未做；城市坐标是 15 个代表城市，不是世界网格坐标；运输在 R76 后是曼哈顿距离加 0–2 个地形跳，仍不是真实路程；7 城 tick 0 只有 5 城有正常日出（另 2 城极夜）；`S6-E0`/`S7-E0` 仍 D2。

### R36 二十四节气与月相（r36-almanac，2026-11-29）

- 状态：**passed（R36 范围；D2，不是 D3）**。证据包 [`jobs/r36-almanac/`](../jobs/r36-almanac/)。用户 2026-11-29 定顺序“1 城市坐标 → 2 节气月相 → 3 Studio”，本批是第 2 步。
- **节气**：`fate-engine` 新增 `pub mod almanac`，复用八字月柱的定点太阳视黄经（`astro::solar_longitude_from_us`），交节时刻用整数二分求到**分钟**；24 个节气名春分起序（0°…345°），与 `constants::TERM_LAMBDAS` 同源口径。`solar_term_at` 返回 index/名称/黄经/距上次交节/距下次交节。
- **月相**：同一模块 `moon_phase_at`，平均朔望周期 `29.530588861` 天、J2000 后首个朔（JD 2451550.26）线性外推；输出月龄（千分之一日）、相位（千分比）、照亮比例（千分比）与八分法月相名。这是 **SEEDED/近似**，不是月球星历。
- **投影**：`world-sim` 新增 `pub mod almanac`：`sky_watch(clock, tick) -> SkyWatch { civil_time, tz_minutes, solar_term, moon }`；`world-domain::civil::civil_time_at` 把 tick 展开成公历日期 + 本地时分秒。只读，不改 `WorldState`/schema/RNG/tick。
- **边界**：只支持 24 小时本地日（其它日长返回 `NonStandardDay`）；节气/月相都用本地墙钟 + `tz_minutes` 回推 UTC；不接 `culture_system` 的节日闸门（那会改模拟裁决与全部 `state_hash`）。
- **证据**：`fate-engine` almanac 6 条单测 + `world-sim` almanac 4 条 + `world-domain` civil 2 条 + `worldctl` cli 2 条；`crates/world-sim/tests/almanac_anchors.rs` 对 `tests/data/almanac_anchors.json` 的 **24 个 2026 节气 + 8 个朔望**逐条比对，节气最大偏差 **18 分钟**（容差 30），月相 8 条全过。
- **真实入口**：`worldctl almanac --world-dir <dir> [--tick N]`。28 人 seed 1 世界 tick 0 → `1978-01-01 00:00:00`、冬至（距交节 14,442 分钟）、下弦月；8,760 tick → `1979-01-01 00:00:00`、冬至（14,092）、蛾眉月。
- **未重钉**：R36 不动状态，`state_hash` 与 R35 逐位相同（28 人一年仍 `6788cdbd…`）；六臂、`world-golden`、`kernel-vectors` 未复跑也未变。
- **未达成 / 遗留**：无行星位置、无潮汐、无真实月球摄动（朔望可偏 ±14 小时）、无节气驱动的节日/农事（`culture_system` 仍四个硬编码节气日）、无 UI（R37）；`S6-E0`/`S7-E0` 仍 D2。

### R37 Studio 公历与日照显示（r37-studio-sky，2026-11-29）

- 状态：**passed（R37 范围；D2，不是 D3）**。证据包 [`jobs/r37-studio-sky/`](../jobs/r37-studio-sky/)。用户 2026-11-29 定顺序“1 城市坐标 → 2 节气月相 → 3 Studio”，本批是第 3 步，把 R33–R36 的投影接进 Studio。**代码/契约/测试与真实 Studio 窗口验证全部通过**：CDP 读到真实 DOM 后发现天空条被 sticky 世界条永久覆盖，改挂条内；随后按用户要求把 608px「推进世界」单元整体移出世界条（落「此刻」分区），世界条 921→555px。
- **读模型**：`app-api` 新增 `pub mod sky`：`SkyViewDto { world_id, tick, revision, civil_time, civil_date, civil_weekday, tz_minutes, solar_term, moon, cities[] }`，行类型 `SkyTermRow` / `SkyMoonRow` / `CitySkyRow`。`sky_view_dto(world_id, state)` 复用 `world-sim::almanac::sky_watch`（R36）与 `astro::city_solar`（R35），逐城给出 `polar`、日出/正午/日落/昼长；城市缺参照坐标时该行降级为 `polar="unknown"` 并把原因写进 `note`，不拖垮整屏。四个 DTO 都 `#[serde(deny_unknown_fields)]`。
- **命令层**：`Workspace::sky_view` 走与 `state_view` 同一条 worker 通道（新增 `Command::SkyView`）、同一套 `world_id` 解析与 `REPLY_TIMEOUT`；Tauri 新命令 `sky_view`（`rename_all = "snake_case"`）并进 `generate_handler!`。世界历不是 24 小时本地日时，`sky_watch` 的 `NonStandardDay` 以 `INTERNAL` 失败带原因返回，**不截断成 24 小时**。
- **契约**：`tools/dev/contracts-gen` 登记四个新类型并重生成 `packages/contracts/src/generated`（162 行新增），`just check-generated` OK；`docs/agent-map.md` 重生成后无变化。
- **前端**：`apps/studio/src/sky/client.ts`（`invoke` 只在一处、wire 用 snake_case `world_id`、逐字段解码，缺字段即 `SkyViewDecodeError`）+ `SkyStrip.tsx`（加载/空/就绪/错误/刷新五态，`tick` 来自同一份 `world_overview` 行，tick 变才重取）+ `SkyStrip.test.tsx`；挂在 `WorldBar` 的 `skySlot`（世界条内部、事实行之后，世界条最后一行），与世界条的「日历」（世界历）并列。**初版挂在世界条之后，实测被 sticky 的 921px 世界条永久盖住（落点文档 1189px），桌面验证时发现并改到条内，天空条从 507px 压到 242px。**
- **证据**：`cargo test -p app-api --lib sky` 6 条（默认世界、赤道正常日照、69°N 极夜、无参照降级、48 小时日拒绝、`polar` 映射）；`cargo test -p app-api --test sky_view` 3 条（命令层三城三态 + 会话复用 + `world_id` 拒绝 + wire 形状）；前端 `npx tsc --noEmit` 0、`npx vitest run` **86 文件 / 1,297 passed**（新增 12 条）。
- **不重钉**：R37 只加读口与 UI，不改 `WorldState`/schema/RNG/tick，`state_hash` 与 R35/R36 逐位相同；`world-golden` 与 `kernel-vectors` 未复跑也未变。
- **未达成 / 遗留**：不做月相图形、日出曲线、日照时长历史；不处理夏令时；每城用城中心参照坐标，不是该城覆盖 location 的坐标；世界条的「日历」仍显示世界历（第 N 年第 D 天），公历只在天空条与 `worldctl info` 出现——两个「年」的口径未统一；`S6-E0`/`S7-E0` 仍 D2。

### R38 天体 v1：世界自己的太阳与月球（r38-celestial，2026-11-30）

- 状态：**见 `jobs/r38-celestial/verification.md`**。用户 2026-11-30“那就搞吧，月球啊，那就是地球了”：第一世界就是现实地球，参数取现实值，但必须是**这个世界自己的状态**，不是代码里的常数。
- **schema 32→33**：`Physical` 末尾追加 `celestial`（`Celestial { obliquity_micro_deg, moon: Option<MoonOrbit> }`）。`Celestial::REAL_EARTH` = 23.439291° + 现实月球；`MoonOrbit::REAL_MOON` = 朔望 2,551,442,877,184 微秒 + J2000 后首朔 454,464,000,000 微秒。`Celestial::default()` 即现实地球，所以既有 `Physical::default()` 构造点不改行为。`SUPPORTED_SCHEMA_VERSIONS` 只留 `&[33]`，32 及更旧快照拒绝。
- **改读路径**：`world-sim::astro` 的 `solar_terms`/`daylight`/`sun_altitude_deg`/`city_solar` 从调用方拿倾角；`fate-engine::almanac::moon_phase_at(&MoonOrbit, …)` 不再读死常数；`world-sim::almanac::sky_watch(clock, celestial, tick)` 的 `moon` 变 `Option<MoonPhase>`；`app-api::sky` 的 `SkyViewDto.moon` 变 `Option<SkyMoonRow>`；`worldctl astro/almanac` 传 `state.physical.celestial`。
- **边界**：v1 只有「一颗恒星 + 至多一颗卫星」的参数。不做真实星历（ELP2000/VSOP87）、月球摄动、交点退行、潮汐、行星、多卫星、双恒星；月相仍是平均朔望外推（可偏 ±14 小时），只是周期与参考朔从世界读。`world-gen` 的 `CelestialSystem` 不接入焦点世界——只有现实地球这一组参数。

### R39 水文的分布级回放：多 seed 对齐 Alptal（r39-hydro-distribution-replay，2026-11-30）

- 状态：**passed（回放证据；`S6-E3` 仍 D2，未自行升 D3）**。证据包 [`jobs/r39-hydro-distribution-replay/`](../jobs/r39-hydro-distribution-replay/)。`docs/18` §3.1 已判定值级逐日回放不可行（引擎 `day_index` 不对应真实日历），本批只做分布级。
- **口径**：湿润日 = `rain > 0 mm`（与 `CALIBRATION.md` §1.6 一致，不是 ≥1 mm）；干段是连续干日、每 seed 单独切段；年雨按 365 天世界年切片。
- **样本**：`rain_on(state, tick)` 纯函数采样，8 个 `world_seed`（1..8）× 6 个世界年 = **17,520 天**，与 Alptal 1978–2025 的 17,521 天同量级；不推进世界、不写状态、不改 schema。
- **结果**：7 组 25 项统计全部落在容差内——湿日率 563.1‰ vs 564.9‰、湿日均 11.2 vs 11.1 mm、中位 7.0 vs 6.4 mm、P90 29.0 vs 28.5 mm、P99 59.0 vs 59.9 mm、干段均值 3.1 vs 3.0 天、干段 P90 6.0 vs 6.0、干段最大 36 vs 36、湿段均值 3.9 vs 3.9 天、年雨均值 2,311.9 vs 2,297.7 mm、年雨标准差 240.0 vs 248.3 mm、年雨范围 1,853–3,001 vs 1,777–2,935 mm；12 个月湿日率偏差最大 24.2‰（1 月），全部在 ±40‰ 内。
- **确定性**：同 seed 同一天逐位相同；seed 3 与 seed 4 有 >10% 的天不同，样本真的换了根种子。
- **数据**：`tests/hydro-replay/data/alptal_daily.csv`（17,521 行、284,250 字节）由 `alptal_met.xlsx` 导出，与仓内既有 `alptal_daily_stats.json` 逐项吻合（9,898 湿日 / 564.922‰ / 年均 2,297.73 mm / 湿日均 11.1428 mm / 干段均值 3.0 / 最大 36）。
- **未达成**：仍是分布级，不是值级逐日；26–35 天风险 0‰ 的小样本过拟合风险、真实 GIS 流域边界、月内二阶结构都未覆盖。`S6-E3` 的 `design_status` 仍 D、`project_level` 仍 D2——**D3 需要用户先认「分布级回放」的口径**。
- **R41 追记（2026-11-30）**：口径已裁定并执行，`S6-E3` 已从 D2 升 **D3**（分布级回放 + 机制级可解释），见 `docs/18` §3.1 与 [`jobs/r41-d3-s6e3/`](../jobs/r41-d3-s6e3/)。上面「仍 D2」是 R39 当时的状态。

### R40 欠账清账：R12/R13 收口、schema 33 基线、六臂重钉（r40-ledger-cleanup，2026-11-30）

- 状态：**passed**。零代码改动，只改 `tests/population/baseline.json` 与五份文档。证据包 [`jobs/r40-ledger-cleanup/`](../jobs/r40-ledger-cleanup/)。
- **六臂重钉**：R35（`utc_offset_minutes`，schema 31→32）与 R38（`celestial`，schema 32→33）都改快照字节、都没复跑六臂。本批实测一次：`alive/births/deaths`（`trade_off 746/0/254`、其余五臂 `988/0/12`）、逐地点死亡、逐市场粮食、运输四项与基线**逐位一致**，只换六条 `state_hash`；`bands`/`tolerance`/`transport`/`grain` 一个数未动。`just test-population` **173.1 秒 exit 0**。
- **R12 收口复核**：三条 partial 理由逐条有承接者（性能 R13/R19、第 5 死归因 R13 完整档案、分年龄生育/户/疾病 R25/R26/R27/R29），剩余真实生命表、家庭户迁移、多年人口校准转 `OPEN-44`；状态改 **passed（R12 范围）**，历史正文不动。
- **R13 收口复核**：OPEN-43 已由 R14 关闭、探险死由 R15 关闭，本批补跑 debug 一年——8,760 tick **148.96 秒**、`state_hash=5ddcfcc0…` 与 release **逐位相同**（顺带证明这 8,760 tick 无构建模式依赖差异）；状态改 **passed（R13 范围）**。
- **偏差记录**：`--name` 参与 `world_id` 派生、`world_id` 进 RNG 分流，所以「与 R38 对照」的实测不能带自定义名字（第一次带 `--name r40debug` 得到 `7c04c158…` / 一年 `09ad77bb…` / 27 alive，只作偏差证据）。
- **基线**：`docs/14`/`docs/16`/`AGENTS.md` 改到 schema 33、**206 段 / 4,004 passed / 9 ignored / 1 filtered**（381.2 秒）；fmt / clippy / 全量测试 / check-generated / check-repo-map / check-boundaries 全 exit 0。

### R41 `S6-E3` 升 D3：分布级回放的口径（r41-d3-s6e3，2026-11-30）

- 状态：**passed（仓里第一个 D3）**。零代码改动。证据包 [`jobs/r41-d3-s6e3/`](../jobs/r41-d3-s6e3/)。
- **裁定**：「分布级回放 + 机制级可解释」算 D3 回放。三条理由——① 世界引擎生成新世界，不是历史重演，要求值级对齐等于要求随机模型复现混沌系统；② 引擎 `day_index` 按 365 天/年推进、48 年累计偏移约 12 天，日期本身对不上（架构事实，不是可修缺陷）；③ `docs/14` §5.2 的判据不含值级要求，「第 N 天为什么」由 `rain_on(state, tick)` 纯函数与 `worldctl explain` 满足。
- **CSV**：`S6-E3` 一行 `project_level` D2→D3，`gap` 追加「**D3 边界（R41 裁定）**：回放是分布级 + 机制级——单日不对照真实日期…任意 tick 的降雨可由 rain_on 纯函数重算并解释」，其余 14 列逐字保留。144 格变为 **D1 75 / D2 24 / D3 1 / N/A 44**。
- **同步**：`docs/18` §2 改 24 个 D2（A 类清空）、§3.1 加裁定理由、§5 四条结论改写并保留 2026-11-29 的「当时」判断；`docs/16`/`docs/17`/`docs/06`（`CAP-031`）同步。
- **`S6-E7` 拆格方案**（`jobs/r41-d3-s6e3/s6-e7-split-proposal.md`，未改 CSV）：拆 `E7a` 人口率 / `E7b` 命理寿命 / `E7c` 性别与祖德 / `E7d` 婚姻与家庭 / `E7e` 疾病与健康；只有 `E7a`（差 8 seed × 10 年回放）与 `E7e`（差真实年龄别 CFR / MMR / NMR）有 D3 路径，其余三个是作者规则。CSV 结构三选项推荐「加 `subcells` 列、整格取最低子格等级」，待决策。
- **可退回**：若将来找到能逐日对齐的日历锚，「分布级」口径要重审；退回 D2 只需改 CSV 一行，无代码影响。

### R42 取水许可裁决：OPEN-34 关闭（r42-water-permit，2026-11-30）

- 状态：**passed（裁决完成，D 级不变）**。证据包 [`jobs/r42-water-permit/`](../jobs/r42-water-permit/)。
- **答案**：`watershed_cap_m3` 与 `watershed_share` 都是**业务约束，不是实测**。cap 有 1:1 量级参照的推导链（10 km² × 年径流 500 mm = 5,000,000 m³/年 ÷ 365 = **13,699 m³/日**），share 是 25 块均分的占位（没有真实水权制度）。
- **需求侧核对**：默认世界 1,000 人 × 150 L = 150 m³/日；14 块 2,000 bp 耕地 × 297,619 mL/bp/日 = 14 × 595.24 ≈ 8,333 m³/日；合计 **8,483 m³/日 < 13,699**，所以默认世界 cap 不咬需求，`water.shortage` 只在单日产流不足时出现。耕地常量 `AREA_BP_PER_ML_DAY = 297,619` 也是量级参照（71.43 m²/bp × 0.5 m 灌溉水深 ÷ 120 天），不是实测定额。
- **修一处标签漂移**：`water.rs` 的 OPEN-34 报表测试写死 `"默认许可 8000 m³/日"`，而常量自 R9 起是 13,699；改成 `format!` 读 `DEFAULT_WATERSHED_CAP_M3_PER_DAY`，以后改常量不会再漂。
- **报表**：三档许可（默认 13,699 / 收紧 300 / 极端 1 m³/日）的「约束前 / 约束后」两行都打印；默认档两行相同（cap 不咬），极端档约束后取水 1,754,553,000 → 87,360,000 mL，证明约束**能**起作用。原始输出 `jobs/r42-water-permit/open-34-report.txt`。
- **不升 D3**：需求侧与 cap 都是量级参照，没有真实取水许可或灌区定额数据；水账 D 级天花板仍是 D2，`CAP-016` 不变。

### R43 命令输入日志：OPEN-48 部分关闭（r43-command-log，2026-11-30）

- 状态：**passed（D2；OPEN-48 只收窄不关闭）**。证据包 [`jobs/r43-command-log/`](../jobs/r43-command-log/)。
- **问题**：R31 的命令队列只在会话内存，`landed_commands` 存 `ChangeSet`（不含 `Serialize`、不落盘），所以含命令的世界在新进程加载快照后 `replay_to` 必分叉。
- **做法**：持久化**输入**而不是输出。`WorldSession` 记住每条 `CommandEnvelope`（`command_history()`），新增 `attach_command_history()`；`history_injected` 时 `advance` 与 `replay_to` 都从信封重新裁决（`evaluate` 是纯函数），并跳过 `queued_commands`/`landed_commands`，避免同一条命令应用两次。`issued_at_tick < baseline` 的命令已反映在基线快照里，按基线过滤。
- **存储**：`world-store::input_log`，`<world>/inputs/commands.wcin` = magic `WCINPUT\0` + 版本 `u16` + 逐条 `len(u32) + postcard(CommandEnvelope)`；追加不重写已有记录。`worldctl command` 在保存成功后追加（按 `command_id` 去重），`worldctl replay` 读回并注入。
- **端到端**：`.tmp/r43`（seed 1、28 人）tick 1 `cc4c8f5f…` → `command set_market_tax 800` tick 3 `258b0f12…` → tick 12 `5274ed12…`；`replay --to 12` 的 `saves_verified` 复现 tick 3 / 12 两代哈希、`first_divergence=null`、`ticks_compared=9`、exit 0。把日志改名后同一份快照在 tick 3 分叉到 `952155f2…`、exit 1；恢复日志后再次 exit 0。
- **测试**：`world-store` input_log 5 条（缺失读空 / 往返保序 / 空追加不建文件 / 坏魔数 / 截断记录）；`world-sim` `tests/command_replay.rs` 2 条（注入历史复现记录哈希；不注入时重跑得到不同状态——反证一开始用 `order_being` 被认知系统自然复现而恒真，改用 `treasury_grant` 才成立）。
- **不改**：schema 33、快照格式、`Fingerprint`、`Narrative`、RNG、tick 语义、Studio UI。
- **仍开放**：Studio/Tauri 的 `submit_player_command` 不写日志（Studio 下的命令仍不可跨进程重放）、日志无分段、保存与日志非同事务、跨进程幂等与权限分级未决；`OPEN-48` 因此只收窄。
- **基线**：schema 33 / **207 段 / 4,011 passed / 9 ignored / 1 filtered**（全量 exit 0）。

### R44 长跑内存与分层归档：OPEN-47 关闭（r44-layered-archive，2026-11-30）

- 状态：**passed（裁决完成，D 级不变）**。证据包 [`jobs/r44-layered-archive/`](../jobs/r44-layered-archive/)。用户 2026-11-30 拍板采纳“不做分层归档”。
- **结论**：建议**不做分层归档**，维持 `Narrative.history` 全量镜像 + `MAX_ARCHIVE_RECORDS=1,000,000`，长跑固定用分块 save。
- **归因**：R30 十年实测归档 100,835 条 / 9.13 MB，只占一次进程峰值 146.7 MB 的 **6.2%**；峰值主因是每批 `advance` 的 `WorldState::clone()`（W3 归因 2.6%–19.4%，方案 A 收益上限 30.2% 但字节必变要升 schema，方案 B 约 4%）。分块跑同一十年峰值 48.5 MB，且与一次进程 9 批 advance 哈希逐位一致。
- **成本**：分层归档要改 38 处 `folded_events()` 读取者、跨 `world-sim` 禁 IO 边界、改 `FORMAT_VERSION`，收益上限只有 6.2%；物化账本则要重写折叠层并改 `Fingerprint`。
- **未验证**：1,000 人 × 十年、二十年以上、Studio 长挂内存。
- **OPEN-47 已关闭**：2026-11-30 用户拍板采纳“不做分层归档”，`docs/09` 状态改为“已确认”，本条不再等裁定。

### R45 千人与桌面端到端：R32 恢复收口（r45-thousand-desktop，2026-11-30）

- 状态：**passed**。证据包 [`jobs/r45-thousand-desktop/`](../jobs/r45-thousand-desktop/)。前身 R32（2026-11-29 暂停）由本批在 schema 33 上做完，R32 契约与暂停记录保留不动。
- **1000 人一年**（seed 20261129、`realistic_earth`、schema 33）：`state_hash=133659c7…`、**995 alive / 1,010 being**、events 58,564 / mutations 38,027,566、归档 **12,399 条 / 1,189,588 字节**、treasury 2,655、7 城 / 14 地点、107 秒（release，含 `new`）。与 R32 的 schema 31 读数对照：alive/being/events/mutations/归档条数与字节**逐位相同**，只有 `state_hash` 变（schema 新增城市/时区/天体字节）。初始 `30e0c741…`（旧 `666e6d89…`）。
- **12×730 分块**：12 次独立进程 94 秒，与 one-shot 得到同一 `133659c7…`、同一 alive 995、同一归档 12,399 / 1,189,588。
- **桌面端到端**：真实 `studio-host.exe` + WebView2 + CDP。打开 1000 人世界（tick 8760）→ `+1 tick` 8761 `d4b36396…`（= CLI）→ 提交 `set_market_tax`（税率 850、tropical_rainforest site 1）→ 面板 ACCEPTED → 推进后 `command.accepted by user`（seq 58663、tick 8761）→ 8762 `39df511e…`、8763 `a2e1a8a3…` → 杀进程重启恢复 8763 → 再推进 8764 `f6743084…`（= CLI）。两条路径同 tick 逐位相同，证明 Studio 与 CLI 共用同一条 `advance`。
- **故障恢复四条**：schema 31 快照拒绝（`snapshot schema 31 is not supported (supported: up to 33)`）、截断归档拒绝（`archive is truncated: a record runs past the end of the file`）、快照篡改拒绝（`payload_hash` 头/实不符，两个摘要都打印）、保存中断（`tick --ticks 300` 第 4 秒 `Stop-Process -Force` → 仍读 8764 / gen 6，续跑写 gen 7 / 8765）。
- **观察项（未修）**：第 2 年第一天 13 例 79–84 岁死亡，`info.health` 全零、8762 不再新增，判断为 R18 流年寿元在年界的批量到寿（推断，未逐条读 `death_cause`）；一年读数停在 8760（流年切换前），所以与 R32 一致。
- **仍开放**：1000 人 × 十年未跑；`Narrative.events` 在 1000 人规模是约 60 天滚动窗口（`explain` 只能到 tick 7320）；Studio 的 `submit_player_command` 仍不写 `commands.wcin`（OPEN-48 剩余）；`being_list` 单页 500 行超 256 KB 预算（354,123 字节），Studio 默认分页在预算内但未手点 1000 人世界翻页。
- **基线**：schema 33 / 207 段 / 4,011 passed（本批无代码改动，门禁见 §10）。

### R46 文明层调水：S7-E3 升 D2（r46-civil-water，2026-11-30）

- 状态：**passed**。证据包 [`jobs/r46-civil-water/`](../jobs/r46-civil-water/)。
- **设计**：`S7-E3` 从 D1 到 D2。新建 `crates/world-sim/src/civil_water.rs`（约 470 行 + 5 单测）：`UtilityTransfer{from,to,volume_ml,loss_ml}`、`TransferPlan{transfers,unserved_ml}`、`plan_transfers`、`apply_transfers`、`EVENT_KIND_WATER_TRANSFER="water.transfer"`、`encode_water_transfer`（26 字节：from u8 + to u8 + 3×i64 LE）。
- **口径：只补生活用水缺口、不补贴农业灌溉**。第一版用总缺口做上限，六臂 `grain_by_location` 全面暴涨（`tropical_savanna site 2` 4,461→10,131、`mediterranean site 1` 1,936→9,246、`tropical_rainforest site 2` 34,373→41,648），`every_arm_stays_inside_the_committed_baseline_bands` 失败——调水把 `supply_ratio` 补满、`farming` 产量跟着上来，等于水账变成“无限水”。改成只补生活缺口（28 人 × 150 L = 4.2 m³，对 8,333 m³/日 的农业需求可忽略）后六臂通过，只剩 `state_hash` 漂移。
- **参数**：`TRANSFER_LOSS_PPM=50_000`（5% 路上损失）、`RESERVE_PPM=100_000`（10% 留底）、`MIN_TRANSFER_ML=1_000_000`（1 m³ 下限），三者都是 SEEDED 量级参照，不是真实调水工程参数。
- **账本**：`WaterNet` 追加 6 个数组（`transferred_in/out_ml_day`、`transfer_lost_ml_day` + 三者年度累计），schema 33→34；`closure_error` 新增 **T 断言**「调出 == 调入 + 路上损失」，C 断言加调入、D 断言减调出与损失；`advance_day` 每天清零三个日账数组（不清零会让昨天 `transferred_in` 累积，C 断言差出正好一半）。
- **接线**：`hydrology_system::run` 在 `advance_day` 之后调 `plan_transfers` + `apply_transfers`，重算 `shortage_sites`，`emit_transfers` 发事件（主体取受水块 id 最小站点）。
- **六臂重钉**：`trade_off 6fcf90d4…`、`trade_on 93978679…`、`movement_on 78aa940a…`、`world_live c8f95092…`、`forage_only 0897c90a…`、`nature_live 46cf5632…`；`just test-population` **161.8 秒 exit 0**。
- **真实 28 人**（seed 1）：初始 `cf540bf9…`、一年 `8769b6d3…`、28 alive / 28 being / 0 出生 / 0 死、events 54,839 / mutations 1,856,564、treasury 1758、归档 8,674 条 / 789,080 字节、payload 475,584 字节（R38 是 475,386，+198 字节）、23.94 秒；replay 8,760 tick `first_divergence=null`。
- **真实 1000 人**（seed 20261129、1,000 tick）：`3a61927c…`、986 alive / 1,001 being、events 7,843 / mutations 4,402,081、treasury 2655、7 城、归档 801 条 / 100,654 字节、health 41 活跃病例、6.16 秒；replay 1,000 tick `first_divergence=null`。**调水真的发生**：tick 984 一条 `water.transfer`（受水 `oceanic site 1`），同期 9 条 `water.shortage`（调水后仍有缺口，说明只补了生活部分）。
- **仍开放**：三参数是 SEEDED 量级参照，不是真实调水工程成本/能耗/水质/输水时间；无跨流域工程实体、建设周期、输水能力上限；只补生活不补农业，农业灌溉缺口仍由 `water.shortage` 表达。
- **基线**：schema 34 / 207 段 / 4,016 passed / 9 ignored（门禁见 §10）。

### R47 文明法：S7-E7 升 D2（r47-civil-law，2026-11-30）

- 状态：**passed**。证据包 [`jobs/r47-civil-law/`](../jobs/r47-civil-law/)。
- **设计**：`S7-E7` 从 D1 到 D2。R27 的三件事（成年年龄 18、婚配年龄差 10、每日婚配上限 16、男女可婚上限 59/49、继承顺序「配偶→子女→同户→同地」）原来是 `family.rs` 的常量与硬编码分支，本批抬进 `WorldRules.civil: CivilLaw`（schema 34→35）：`adult_from_years`、`spouse_max_age_gap`、`max_marriages_per_day`、`marry_to_years_male`、`marry_to_years_female`、`inheritance_tax_bp`、`inheritance_rule`。
- **默认零变化**：`CivilLaw::default()` 逐位引用 `family::ADULT_FROM_YEARS` 等常量，`defaults_are_bit_for_bit_the_old_constants` 钉死；六臂的 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 与 R46 逐位相同，只有六条 `state_hash` 因 schema 35 换新。
- **继承三档**：`SpouseFirst`（默认，配偶独占；无配偶才子女；再退同户/同地）、`ChildrenFirst`（子女优先）、`EqualSplit`（配偶与子女同层平分）。`heirs` 拆成 `extend_layer`/`spouse_layer`/`children_layer`/`household_layer`/`location_layer` 五个小函数，按规则决定前两层顺序。
- **遗产税**：`inheritance_tax_bp > 0` 时先抽 `purse * bp / 10000` 进国库，余额再 `heir_shares`。默认 0 → 一枚钱不动；`an_inheritance_tax_lands_in_the_treasury_before_the_heirs` 用 300 文证明国库 30 / 配偶 270。
- **命令**：`set_civil_law` 载荷 10 字节（`[schema u8][field u8][value i64 大端]`），`COMMAND_KINDS` 3→4，`CivilLawField` 七个封闭编号；`evaluate_set_civil_law` 复用 R31 裁决顺序，`CivilLaw::validate()` 顺序固定（成年 14..=30 → 年龄差 ≤40 → 每日婚配 1..=256 → 男女可婚上限 ≤99 且 ≥成年 → 税率 0..=10000），越界 `CIVIL_LAW_OUT_OF_RANGE`。接受时写 `command.accepted` + `civil_law.changed`（51 字节 `[schema][旧法 25][新法 25]`）；法律没有实体，事件主体挂在世界第一个 Region 上，没有 Region 时 `UNKNOWN_REGION` 拒绝。
- **入口**：`worldctl command --kind set_civil_law --field <名> --value <n>`、`worldctl info` 的 `civil_law` 七字段 + `inheritance_rule_code`。
- **六臂重钉**：`trade_off 3daa1004…`、`trade_on 5910a8d7…`、`movement_on 5f8affc9…`、`world_live a59c8659…`、`forage_only 9f3643c2…`、`nature_live 2207c03e…`；`just test-population` **179.3 秒 exit 0**。
- **真实 28 人**（seed 1）：初始 `4814b230…`、一年 `71d64a86…`、28 alive / 28 being / 0 出生 / 0 死、events 54,839 / mutations 1,856,564、treasury 1758、归档 8,674 条 / 789,080 字节、37.2 秒；replay 8,760 tick `first_divergence=null`。
- **真实 1000 人**（seed 20261129、1,000 tick）：初始 `19391dc0…`、`b851fb86…`、986 alive / 1,001 being、events 7,843 / mutations 4,402,081、treasury 2655、7 城、归档 801 条 / 100,654 字节、health 41 活跃病例、6.2 秒；replay 1,000 tick `first_divergence=null`。
- **命令实测**：`adult_from_years=5` → `CIVIL_LAW_OUT_OF_RANGE`（exit 1，法律不变）；`inheritance_tax_bp=10000` 与 `inheritance_rule=2` 接受，`info.civil_law` 读回 `inheritance_tax_bp=10000` / `inheritance_rule=equal_split`，归档里两条 `command.accepted` + 两条 `civil_law.changed`（主体 `tropical_rainforest 1`）；命令世界 replay 到 tick 2 复现两代哈希、`first_divergence=null`。
- **偏差**：`world_id` 全局唯一，同 seed 的第二份世界目录被 save 索引拒绝（`stale generation`），所以「同一段死亡在 0% 与 100% 税下的国库差」做不了真实世界 A/B；遗产税只在单测与命令落地/读回上验证，`verification.md` §6 记了这条偏差与一次 archive 序号冲突的复现（同一目录先 replay 再继续推进会撞 `archive sequence does not continue`）。
- **仍开放**：没有立法程序/议会/法官/判例，命令直接改法；没有离婚、再婚、收养、遗嘱、户主、住址、迁出；七字段范围是业务约束不是法律实证。
- **基线**：schema 35 / 207 段 / 4,030 passed / 9 ignored（门禁见 §10）。

### R48 土壤与侵蚀：S6-E4、S7-E4 升 D2（r48-soil-erosion，2026-11-30）

- **状态**：`passed`。两格 D1 → D2；144 格变为 **D1 71 / D2 28 / D3 1 / N/A 44**。
- **设计**：新建 `crates/world-hydro/src/soil.rs`，把「这块地的土好不好」做成
  `Region::climate_code` 的**纯函数**（不新增状态，`SchemaVersion` 仍是 35）。15 档气候各一套
  `SoilProfile{texture, annual_precip_mm, erodibility_k_x1e4, fertility_bp}`，质地五类
  （sand / loamy_sand / silt_loam / clay_loam / clay），年降水 100–2,400 mm、`K` 300–4,500、
  肥力 0–10,000 bp。侵蚀走 USLE 简化式 `A = R·K·LS·C·P`：`R` 用 8 个节点的分段线性插值逼近
  `0.0489·P^1.61`（禁 `pow`，表下沿过原点、表上沿续最后一段斜率），`LS` 在 R48 固定 0.3（R77 已换成由 R76 `slope_bp` 计算的 USLE 坡度坡长因子，见下文 R77；本段保留 R48 历史读数），
  `P = 1`（没有水保措施），`C = 1 − cover_bp/10_000`（耕地 8000、林地 9950）。
- **接进行为**：`material::harvest_grams` 追加第 6 个参数 `soil_bp`，`farming_system` 按田块
  所在区域的气候取 `farming_soil_bp`（`fertility_bp × (10_000 − min(4_000, loss/5)) / 10_000`）。
  `soil_bp = 10_000` 时与 R47 逐位相同，所以所有不关心土壤的旧调用点（诊断、`material` 的 4 条
  收成测试）显式传 `10_000`，等于把「不折减」写成参数而不是隐式默认。
- **真实入口**：`hydroctl` 打印 15 档土壤表（不读参数、不读文件，同一份代码永远同一张表）；
  `worldctl info.soil` 每区域一条 `{region, climate_code, texture, annual_precip_mm,
  erodibility_k_x1e4, fertility_bp, erosion_t_per_ha_x100, farming_soil_bp}`。
- **六臂**：`just test-population` **193.8 秒 exit 0**。alive/births/deaths（`746/0/254` 与
  `988/0/12` 六组）、逐地点死亡、transport 四项与 R47 **逐位相同**；`grain_by_location` 全线下移
  （savanna 两站点 −600 到 −1,600 g 最明显，它是 1,000 mm 的壤质砂土、耕地地力只有 5,714 bp），
  六条 `state_hash` 与粮食锚点重钉。**band 宽度一条未改**，只把锚点移到这次运行产生的位置。
- **真实两档**：28 人 seed 1 初始 `4814b230…`（**没变**：初始状态没有田，土壤还不进任何字节）、
  一年 `9f40523c…`（28 alive / 28 being / events 4,069 / treasury 1758 / 归档 8,674 条
  789,080 字节，计数与 R47 逐位相同）；1000 人 seed 20261129 初始 `19391dc0…`（没变）、
  1,000 tick `57d2df8d…`（986 alive / 1,001 being / 41 活跃病例）。两档 replay
  `first_divergence=null`（`replay-year1.txt` 8,760 tick、`replay-1000.txt` 1,000 tick）。
- **偏差**：`LS` 是常量，山区与平原的侵蚀一样；侵蚀没有存量（没有表土厚度状态，只折当年地力，
  地不会越种越薄）；表值是生物群区参照不是实测；`agriculture_system` 的容量口径不折地力，
  避免「容量与产量双重打折」。四条都写进 `docs/15` 的 gap 与两份 CALIBRATION。
- **基线**：schema 35 / 207 段 / 4,037 passed / 9 ignored（`world-hydro` +7）。

### R49 种群结构与演替：S6-E5、S7-E5 升 D2（r49-population-structure，2026-11-30）

- **状态**：`passed`（门禁与两档实测在 §7 的 R49 记录与 `jobs/r49-population-structure/verification.md`；
  本节的 `passed` 指「代码 + 单测 + 两档真实世界 + replay + 六臂重钉」都做完）。
  两格 D1 → D2；144 格变为 **D1 69 / D2 30 / D3 1 / N/A 44**。
- **设计**：`Ecology` 末尾追加两张表（schema 35→36）：`cohorts`（每个物种的幼/成/老三档，
  `Cohorts{juvenile,adult,elder}`）与 `succession`（每个区域的演替成熟度，`Succession{maturity_bp}`）。
  **`biomass` 仍是唯一权威总量**，`cohorts` 只是最近一次生命通路写下的细分，允许滞后一次通路；
  没有任何登记时读作「全是成体」（`Cohorts::all_adult`），所以 R48 及以前的世界行为等价。
  `succession` 缺省是 10,000（顶极群落），所以没有登记演替的区域承载能力逐位不变。
- **三条行为**：①捕食优先吃幼体，单次最多取走幼体的 60%（`JUVENILE_TAKE_BP=6_000`），不够再向
  成体、老体要；②只有成体能繁殖（`can_reproduce_cohorts` 只看 `adult`）；③每次通路老化一次
  （`RECRUIT_PER_DAY_BP=300` 幼→成、`SENESCE_PER_DAY_BP=40` 成→老、`ELDER_MORTALITY_PER_DAY_BP=120`
  老体自然死亡离开账本），份额按 `通路时长 / 日长` 折算。稳态形状（解析解）约
  幼 9.1% / 成 68.2% / 老 22.7%，不是实测。
- **演替**：`succession_bp = 2_000 + 8_000 × maturity / 10_000`，乘在 `producer_capacity` 上；
  退化（`output_modifier_bp` 下降）**立刻**把成熟度压回，安静下来按 `SUCCESSION_PER_DAY_BP=10`
  每天爬升，封顶 10,000。一年从 50% 恢复到顶极约 500 天。
- **守恒**：通路末尾的断言从 `before == after + added` 改成
  `before == after + added + elder_deaths`——老体自然死亡是新的质量出口，不承认它第一次有老体
  死亡的通路就会红。
- **真实入口**：`worldctl info.ecology` 给 `species_count`/`roster`/`biomass_total_g`/
  `biomass_by_trophic`/`cohorts_registered`/`succession_registered`/`lowest_maturity_bp`；
  `world_overview` 的 `EcologyView` 里 `SpeciesRow` 多了 `juvenile_g`/`adult_g`/`elder_g`，
  视图多了 `succession: Vec<SuccessionRow>`（区域 id + 成熟度 + 系数）。
- **六臂**：`just test-population` **238.5 秒 exit 0**。alive/births/deaths（`746/0/254` 与
  `988/0/12` 六组）、逐地点死亡、`grain_by_location`、transport 四项与 R48 **逐位相同**——
  六臂只跑 1,000 tick = 83 次生命通路 ≈ 41 个世界日，老化还没把老体份额推到能改变捕食与出生的
  程度；只有六条 `state_hash` 因 schema 36 的两个新空表换新。**band 宽度一条未改**。
- **真实两档**：28 人 seed 1 初始 `51f7f29c…`（**变了**：`Ecology` 多了两个空表的长度前缀）、
  一年 `d21fb3d11b268aa2c04b8f736f9c003c4c8b4408e47508126724e6295755fd51`（28 alive / 28 being /
  events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节 / `cohorts_registered=128` /
  `succession_registered=7` / `lowest_maturity_bp=9085`，25.5 秒）；1000 人 seed 20261129 初始
  `7a1ab5be…`、1,000 tick `1fd45014f2375e35375666b1c60b3d8b23c28060d0d415cfd7f51e01a36f4bc3`
  （986 alive / 1,001 being / 41 活跃病例 / `succession_registered=6`，6.4 秒）。两档 replay
  `first_divergence=null`（41.8 / 13.1 秒）。
- **偏差**：①一年档的归档从 8,674 条降到 6,212 条（−28.4%）、字节 789,080 → 572,669：
  老体死亡让部分物种更早灭绝，事件组合变少，折叠后的记录因此更少；事件总数反而从 4,069 升到
  4,106。②三条日率与演替速度是作者设定，不是真实种群统计；③老体死亡不写事件，只写 mutation，
  观测走 `info`/视图。四条都写进 `jobs/r49-population-structure/verification.md` §7 与
  `crates/world-sim/CALIBRATION.md` §3.7。
- **基线**：schema 36 / 207 段 / **4,047 passed** / 9 ignored（`world-sim` +10）；
  `kernel-vectors` golden 只换了 4 行（两个 `schema_version` 与两个 blake3）。

### R50 内容包格式、能力与规则集编译：S6-E16、S7-E16 升 D2（r50-mod-sandbox，2026-11-30）

- **状态**：`passed`（代码 + 单测 + 真实入口 + 两档行为不变 + 六臂 + 全量门禁，见
  `jobs/r50-mod-sandbox/verification.md`）。两格 D1 → D2；144 格变为
  **D1 67 / D2 32 / D3 1 / N/A 44**。
- **范围**：这两格缺的同一句话是「无模组沙箱、规则集编译、版本迁移」。本批各补一层，
  并且只补到能证明的程度：**没有 WASM、没有 mod 代码执行、没有热加载**。能力只声明
  「这个包被允许声明哪类数据」，不授予代码执行、文件、网络，也不改世界。
- **规则集编译**（`crates/app-api/src/content/rules.rs`，新建）：`RuleOrigin{Builtin,PackRules,
  Ruleset(id)}` + `RuleLayer` + `FieldOrigin` + `CompiledRules{rules,origins,digest}`。搬运
  **只有一份实现**——`compile_rules` 直接调 `materialise::world_rules_from_sections`（本批从私有
  改成 `pub(crate)`），所以「编译结果 == 原搬运结果」是结构保证，另有
  `compiled_rules_matches_the_plain_overlay` 钉住。覆盖集是 15 个主旋钮（`COVERED_FIELDS`，
  从 `ticks_per_day` 到 `migration_pressure_bp`）；`digest` 是「每层 `origin.name()` + 整段
  `RulesSection` 的 `Debug` 文本」的 blake3 前 32 hex——不序列化 `WorldRules`，因为它没有 serde，
  补 serde 会多一条「快照格式」的边。
- **严格编译**：两层对同一字段写了**不同的值**才报冲突，相同值不算（包把默认值抄一遍无害）；
  冲突带 `field`/`first`/`first_value`/`second`/`second_value`，映射 exit `1`。
- **格式版本与能力**（`crates/app-api/src/content/migrate.rs`，新建）：`PACK_FORMAT_VERSION=2`；
  `manifest.json` 的 `format_version` 缺省读作 1、`capabilities` 缺省读作全授予——R50 之前的包
  不改也能读，只是 `needs_migration=true`。`MIGRATIONS` 只有一条 1→2，只做加法：插
  `format_version: 2` 与缺省 `capabilities`，**不碰被 `content_hash` 覆盖的文件**；已是最新时
  `steps` 空、字节不变（幂等）。版本比本 build 新 → `NoMigrationPath`，不猜、不降级。
- **能力是声明不是授权**：`Capability::{Content,Rules}`；`import_pack` 对「声明了规则却没
  `rules` 能力」的包整包拒绝（判据：material 的 `rules` 段非空，或 `rulesets` 非空）。
- **为什么把格式声明放进 manifest**：`content_hash` 只覆盖 `manifest.files` 登记的文件，不含
  manifest 自己。于是加两个键不改 `content_hash`、不改 `dataset_version`、不改任何
  `state_hash`；内置包显式写到 2（`assets/content/manifest.json` +5 行），否则它永远显示
  「需要迁移」。
- **真实入口**：`worldctl content --action inspect / migrate / rules --pack-dir <dir> [--out <dir>]`
  （`Args::from_tokens` 不支持裸布尔开关，所以三个动作做成 `--action` 的三个值，`rules` 恒严格）。
  内置包：format 2、capabilities `content,rules`、18 条、15 个登记文件、
  `layers=[pack,standard,harsh]`、`overridden_fields=[hunger_per_tick_bp←harsh]`、
  `rules_digest=fe9869fb…`。删掉两个键的 v1 包读作 format 1 且 `needs_migration=true`，而
  `content_hash` 与 `rules_digest` 与内置包**逐位相同**；迁移 from 1→2、steps 一条、
  `content_hash` 不变；再迁一次 `steps=[]`；迁移结果与内置包的 `content_hash`、
  `dataset_version`、15 个文件摘要逐位相同（manifest 字节因 `files` 元素 key 排序而不同）；
  冲突包（material 写 4321、harsh 写 100）exit 1；只给 `content` 能力的包 `capability_ok=false`；
  未知能力 → `format_error=manifest-not-json`。
- **行为不变**：28 人 seed 1 初始 `51f7f29c…` / 一年 `d21fb3d1…` / events 4,106 /
  treasury 1758 / 归档 6,212 条 572,669 字节 / replay `first_divergence=null`，与 R49
  **逐位相同**。六臂 `just test-population` **205.6 秒 exit 0**，六条 `state_hash`
  （`28d909ae` / `13ab5416` / `5a27f120` / `3e34e822` / `ac9abdc1` / `27cd35d3`）与
  alive/births/deaths、逐地点死亡、transport 四项与 R49 逐位相同，band 宽度一条未改。
- **偏差**：①迁移会按 key 排序重写 manifest，字节变、内容身份不变（`07-manifest-equivalence.json`
  证明）；②`rules_digest` 用 `Debug` 文本，改字段顺序会换 digest，不是跨版本承诺；
  ③`COVERED_FIELDS` 只覆盖 15 个主旋钮，`RulesSection` 的其余字段不进来源与冲突检查。
- **基线**：schema 36 / 207 段 / **4,067 passed** / 9 ignored（`app-api` +20）；
  `SchemaVersion`、`WorldRules`、`state_hash` 均未改。

### R51 政治 v1：S6-E10、S7-E10 升 D2（r51-polity-v1，2026-11-30）

- **状态**：`passed`（代码 + 17 条新单测 + 两档真实世界 + 两档 replay + 危机复现 + 命令验证
  + 六臂 + 全量门禁，见 `jobs/r51-polity-v1/verification.md`）。两格 D1 → D2；144 格变为
  **D1 65 / D2 34 / D3 1 / N/A 44**；`docs/06` 新增 `CAP-128`，CAP 总数 **104**。
- **范围**：这两格原被判「facts-only，不许说成 D2」——16 种政治事实（任命/考试/复核/外交/
  朝代/官僚）只是日志，没有任何状态量。本批补的是**有状态、有失败路径、能被真实世界观测到**
  的那一层：合法性每日随饥饿率、税负与财政余力变化，合法性派生税收遵从率，遵从率直接乘进
  市场抽税，合法性跌破 2,000 时写一次性危机事实。**不做**选举/党派/政变/革命/政府形式切换、
  立法程序、外交与朝代的状态化、Studio 面板。
- **状态**（`crates/world-sim/src/state.rs`）：`Polity` 末尾追加 4 个标量，schema 36→37：
  `legitimacy_bp`（开局 5,000）、`tax_compliance_bp`（`5_000 + legitimacy/2`，开局 7,500）、
  `unrest_bp`（`(10_000−legitimacy)×3/5`，开局 3,000）、`treasury_at_last_day: Money`（开局 0）。
  第四个字段**原设计叫 `last_tax_income`**（由 `ConsumptionSystem` 逐 tick 累加当日税入），
  实测发现 28 人世界税基太小、它长期为 0，且跨 tick 累加在日界读取时语义混乱，改成
  「上一世界日界国库余额」后，合法性只需要 `treasury − treasury_at_last_day`，由日频系统
  每天写一次，与 cadence 解耦。
- **合法性纯函数**（`crates/world-sim/src/politics/legitimacy.rs`，新建，9 条单测）：向 5,000
  回归 ±20/日；饥饿率每 1% 扣 40bp、单日封顶 1,500；税负偏离 500bp 每 100bp 扣 30bp、封顶
  ±300；`net_income_last_day > 0` 时国库撑不到一天 −200、撑过 30 天 +50；clamp `0..=10_000`。
  `compliance_for` / `unrest_for` / `is_crisis(<2_000)` / `tax_with_compliance` 都是纯函数，
  `tax_with_compliance(10_000)` 与 R50 的 `tax_on` 逐位相同。
- **日频系统**（`crates/world-sim/src/systems/polity_system.rs`，新建）：`SYSTEM_ID=54`、
  `Cadence::every(24)`、`Stage::CommitFacts`（放在这里让它看到当天最终的饥饿分布），读
  Polity/Society/Economy/Narrative、写 Polity/Narrative，`parallel_safe=false`。每日写
  `SetPolityStanding` + `SetTreasuryAtLastDay`，`is_crisis` 且最近一个世界年
  （`ticks_per_day × days_per_year` 窗口）内没有 `polity.legitimacy_crisis` 时写 **16 字节**
  事实（legitimacy u32 + starving u32 + treasury i64）。subject 走 `crisis_subject`：主行星 →
  region → location → being 回退，空世界不写这条事实（政权仍会被写进状态）。
- **耦合点只有两条**：①`consumption_system` 抽税乘 `tax_compliance_bp/10_000`；②`command.rs`
  的 `treasury_grant` 落地时合法性 +100 并同步三个派生值。`unrest_bp` 是观测量，不进任何行为。
- **真实入口**：`worldctl info.polity`（五个字段：legitimacy / compliance / unrest /
  treasury_at_last_day / crisis_threshold）、`worldctl command --kind treasury_grant`、
  `event_feed` 里的 `polity.legitimacy_crisis`。
- **真实证据**：28 人 seed 1 初始 `f87433c5…` / 一年 `de382cf4…`（28 alive / 28 being /
  events 4,106 / mutations 1,966,150 / treasury **1,750**（R50 1,758，少 8 文正是 75% 遵从率）/
  归档 6,212 条 572,669 字节 / polity 5000·7500·3000·1750 / 19.9 秒）；1000 人 seed 20261129
  初始 `875cd8be…` / 1,000 tick `7cc39a97…`（986 alive / 1,001 being / treasury 2,371 /
  polity 5010·7505·2994·2371 / 6 秒）；两档 replay `first_divergence=null`；
  `treasury_grant 100` 让 treasury 1,750→1,650、legitimacy 5,000→5,100；**危机真实复现**：
  100 人挤 `ice_cap 2` + `set_market_tax --tax-bp 10000` 跑 400 tick → legitimacy 1,869、
  `event_feed` 恰 1 条 `polity.legitimacy_crisis`（tick 888，subject 是 region）。
- **六臂**：`just test-population` **211.3 秒 exit 0**；alive/births/deaths、逐地点死亡、
  粮食与运输与 R49 逐位相同，六条 `state_hash` 全换（`19657cb8` / `722661fc` / `c7a41fa7` /
  `f6f14b34` / `4e9fe845` / `3560fd02`），band 宽度一条未改。
- **注册表**：`ALL_META` 50→51；冲突集 993→**996**（`PolitySystem` 与 `CommitFacts` 同阶段的
  1/6/16 三家都写 `Narrative`，各成一对 `WriteWrite`）。
- **偏差**：①`last_tax_income` → `treasury_at_last_day`（见上）；②危机事件 16 字节不是契约
  写的 20 字节（tick 由信封承载）；③`change.rs` 给 `Mutation` 加 `large_enum_variant` allow
  （R46 的 `SetWaterDay` 464 字节引入的既有告警，拆 `Box` 会多一次分配）；④顺手修了 R50 遗留的
  `migrate.rs` clippy（`type_complexity`/`ptr_arg`）与 `commands.rs` 的 `len_zero`。
- **缺口**：没有选举/党派/政变/革命/政府形式切换；没有立法程序（`set_civil_law` 仍是命令）；
  外交/朝代/官僚仍是 facts-only；`unrest_bp` 只是仪表盘数字；**合法性低 → 遵从低 → 税少 →
  国库净值低 → 合法性更低的正反馈没有阻尼**（没有赈灾/减税/赦免/换届）；四个中性值与三个
  系数是**作者规则（SEEDED）**，不是政治信任调查校准；没有 Studio 面板。
- **基线**：schema **37** / 51 个出货系统 / 207 段 / **4,084 passed** / 9 ignored（+17：
  legitimacy 9 + polity_system 6 + consumption 1 + change/command 2）；`cargo clippy
  --workspace --all-targets -D warnings` 全绿。


### R52 舆论与信息失真 v1：S6-E11、S7-E11 升 D2（r52-opinion-v1，2026-11-30）

- **状态**：`passed`（代码 + 21 条新单测 + 两档真实世界 + 两档 replay + 审查命令 + 传言高峰复现
  + 六臂 + 全量门禁，见 `jobs/r52-opinion-v1/verification.md`）。两格 D1 → D2；144 格变为
  **D1 63 / D2 36 / D3 1 / N/A 44**；`docs/06` 新增 `CAP-129`，CAP 总数 **105**。
- **范围**：这两格原被判「只有谁在第几跳知道哪条消息，没有舆论、审查与信息失真」。本批补的是
  一层**有状态、有命令、有失败路径、能反过来影响政治**的机制：每个区域有信任、传言、失真三个
  刻度；饥饿、近期死亡与危机抬高传言；审查压制传言但抬高失真；失真与传言压低信任；信任再经
  `apply_trust` 把合法性往下拖。**不做**媒体/出版/教育机构实体、跨文明传播、语言与文字状态化、
  文化作品与节日的状态化、Studio 面板。
- **状态**（`crates/world-sim/src/state.rs` + `crates/world-sim/src/opinion.rs`，新建）：`WorldState`
  末尾追加 `public_opinion: PublicOpinion`，schema 37→38。`PublicOpinion` 两张按 `EntityId` 排序的
  表：`censorship: BTreeMap<EntityId,u32>` 与 `regions: BTreeMap<EntityId,Opinion>`；`Opinion` 三个
  基点字段 `trust_bp`（开局 5,000）/`rumor_bp`/`distortion_bp`。未登记区域读作中性、审查读作 0
  （`opinion_of`/`censorship_of`），审查归零时删键——**空段与「全部中性」是同一个世界**。
- **纯函数**（`crates/world-sim/src/opinion.rs`，11 条单测）：`next_rumor_bp` = 当前 + 饥饿压力
  （`饥饿率×4/10`，封顶 2,000）+ 死亡 200/条（封顶 1,000）+ 危机 500 + 其它区域扩散 3‰ − 衰减
  1/20 − 审查 level/8，clamp `0..=10_000`；`next_distortion_bp` = 当前 + 审查 level/50 − 衰减 1/20；
  `next_trust_bp` = 向合法性靠拢 2%/日 − `rumor/200` − `distortion/100`；`spread_out_bp` 与
  `is_rumor_surge(>7,000)`。全部整数、无浮点、无超越函数，系数是作者规则（SEEDED）。
- **日频系统**（`crates/world-sim/src/systems/opinion_system.rs`，新建）：`SYSTEM_ID=55`、
  `Cadence::every(24)`、`Stage::CommitFacts`，读 Society/Polity/Narrative、写 Society/Narrative，
  `parallel_safe=false`。每日按地点把活人摊到区域数饥饿（`hunger >= 8,000`）、扫最近一个世界日
  （`ticks_per_day`）的 `being.died`、直接读 `legitimacy::is_crisis(当前合法性)`；每区算
  rumor→distortion→trust 一次写 `SetOpinion`（序数 66）。传言 >7,000 且该区最近一个世界年
  （`ticks_per_day × days_per_year` 窗口）内没有 `information.rumor_surge` 时写 **12 字节**事实
  （trust/rumor/distortion 三个 u32 LE，subject = region）。
- **审查命令**：`set_censorship`，载荷 **19 字节**（schema 1 + region 16 + level 2），
  `SetCensorshipPayload::from_bytes` 只认布局、范围校验在 `evaluate_set_censorship`：区域不存在
  → `UNKNOWN_REGION`，级别 >10,000 → `CENSORSHIP_OUT_OF_RANGE`；接受时写 `Mutation::SetCensorship`
  （序数 67）+ `command.accepted` + **4 字节** `information.censorship_changed`（旧/新 u16）。
  `COMMAND_KINDS` 4→5。`worldctl command --kind set_censorship --region <id> --level <bp>`
  （`--censorship-bp` 是主名、`--level` 是别名）。
- **信任→合法性只有一条链**：`legitimacy::apply_trust(legitimacy, trust)`，
  `delta=(trust−5,000)/100` 单日封顶 ±50；`PolitySystem` 在 `next_legitimacy_bp` 之后、算
  compliance 之前调用 `average_trust(state)`（无区域回落 5,000）。中性信任修正 0，所以没写过
  舆论的世界与 R51 逐位相同。**没有**再动 `consumption_system`，避免与 R51 遵从率重复计税。
- **真实入口**：`worldctl info.opinion`（每区 trust/rumor/distortion/censorship 四个字段 +
  `rumor_surge_threshold_bp=7000`）、`worldctl command --kind set_censorship`、`event_feed` 里的
  `information.rumor_surge` / `information.censorship_changed`。
- **真实证据**：28 人 seed 1 初始 `a5a1d13b…` / 一年 `3c35c000…`（28 alive / 28 being /
  events 4,106 / treasury 1,750 / polity 5000·7500·3000·1750 / 归档 6,212 条 572,669 字节 /
  七区全中性 / payload 488,095 字节 / 19.4 秒），与 R51 所有读数逐项相同，只有 `state_hash`
  因 schema 38、空 `public_opinion` 段与第 52 个系统的 `SetLastRun` 换新；1000 人 seed 20261129
  初始 `7df47d8a…` / 1,000 tick `d56a88d5…`（986 alive / 1,001 being / treasury 2,371 /
  传言 77–267、信任 4,909–5,001 / 6 秒）。两档 replay `first_divergence=null`（8,736 / 1,000
  ticks）；旧 schema 37 世界被 `snapshot schema 37 is not supported (supported: up to 38)` 拒绝。
- **审查真实复现**：在 28 人一年世界 tick 8760 对七个区域逐一 `set_censorship 10000`，命令
  各推进 1 tick，`event_feed` 恰 **7 条** `command.accepted` + **7 条**
  `information.censorship_changed`（tick 8760–8766，每区一条）；再推进到 tick 9480（30 个世界日）
  后失真 3,104–3,149、信任 4,508–4,530、合法性 5,000→**4,980**、遵从 7,500→7,490、动荡
  3,000→3,012；同一 tick 的未审查对照组七区仍全中性（`dd5e727a…` vs `1ac83ca2…`），证明变化
  来自审查而不是时间。
- **传言高峰真实复现**：1000 人挤 `ice_cap 2` + 两个市场税率 10,000，tick 400→1,402；合法性
  跌到 0 后每日危机压力 500 + 死亡压力，传言在 tick 1056（ice_cap 2）与 tick 1080（其余六区）
  越过 7,000，`event_feed` 恰 **7 条** `information.rumor_surge`（每区一条）；最终七区传言
  **10,000**、信任 1,703–1,785。
- **六臂**：`just test-population` **259.3 秒 exit 0**；alive/births/deaths、逐地点死亡、粮食与
  运输与 R51 逐位相同（746/0/254、988/0/12），六条 `state_hash` 全换（`5a20f502` / `ec4eaf57` /
  `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`），band 宽度一条未改。
- **注册表**：`ALL_META` 51→52；冲突集 996→**1005**（`OpinionSystem` 在 `CommitFacts` 与
  1/6/16/54 四家各一条 `Narrative` `WriteWrite`，另加 Society/Polity 的 5 条 `WriteRead`）。
- **偏差**：①契约把传言事实写成 12 字节，实际也是 12 字节（tick 由信封承载）；②`opinion_system`
  的死亡统计只看 `Narrative.events` 实时窗口，长跑折叠后不是全历史；③`schema 38` 的
  `PublicOpinion` 空段仍进快照，所以初始 `state_hash` 与 R51 不同（格式变化，不是行为变化）。
- **缺口**：没有媒体/出版/教育机构实体、没有跨文明传播、没有语言与文字状态化、文化与节日仍是
  折叠账本；传言只影响信任→合法性一条链，不影响迁徙/生产率/犯罪；死亡压力只读实时窗口；
  三个刻度与全部系数是作者规则（SEEDED），不是民调或传播学实验校准；没有 Studio 面板。
- **基线**：schema **38** / 52 个出货系统 / **207 段 / 4,106 passed** / 9 ignored（+22：
  `opinion` 10 + `opinion_system` 9 + `apply_trust` 1 + 载荷 round-trip 1 + 注册表总数断言换钉 1）；`cargo clippy
  --workspace --all-targets -D warnings` 全绿。


### R53 世界层台账终局：C 类 6 格判完（r53-c-grid-ledger，2026-11-30）

- **状态**：`passed`（文档批次，无代码/无 schema/无哈希/无六臂；见 `jobs/r53-c-grid-ledger/verification.md`）。
  144 格分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**。
- **判定**：`S6-E14`/`S7-E14`（内容/素材/表现）与 `S6-E17`/`S7-E17`（伦理/法律/安全）判**不做，
  保留 D1**——表现层由产品前端负责，内容包只做数据（`CAP-127`）；运行时安全在 `agent-runtime`
  的审批/ACL/预算（`CAP-104`），合规清单不是模拟系统。`S6-E15`/`S7-E15`（验证/校准/不确定性）
  保留 D1，转**横切 backlog**：全仓没有误差预算、参数敏感度扫描、误差传播链与不确定度报表，
  只有 `world-math` 的定点超越函数冻结向量与 `world-sim` 的确定性测试。
- **为什么不是 N/A**：`docs/15` 的 `design_status` 必须与只读设计包 `设计矩阵.csv` 逐行一致
  （E14/E17 是 D/P），把 `project_level` 改成 N/A 会让审计脚本的 `3b-matrix-aligned` 与
  `9-na-consistent` 直接红；「不做」是产品范围判断，写在 `gap` 里，不抹掉设计格。
- **新增 OPEN-49**：误差与敏感度预算不按单格立项，触发条件是任一格要声称 D3 且结论依赖数值
  不确定度，或用户明确要求「这个数字有多准」；届时应先做跨尺度 `sensitivity` 工具。
- **台账卫生**：顺手修 R52 的两处 CSV 问题（`S6-E11` `design_status` P、`S7-E11` D 与矩阵对齐；
  「1,000 tick」千分位逗号去掉），并把 E11/E10 的裸证据指针补成 `文件:行`。
- **审计**：`node jobs/grid-audit-v2/verify-grid-audit.mjs` = **PASS 13 / FAIL 2**（`1b`/`3b`/`9`
  已 PASS）。两条 FAIL 是旧口径/旧账：`7-d3-zero` 是 R41 之前「D3=0」的断言（当前 D3=1 是正式
  裁定），`6-evidence-paths` 有 36 条 R46–R51 的裸文件指针。按 `jobs/g1-stale-next-batch/contract.md`
  的纪律，不改校验脚本来迁就数据。

### R54 台账卫生：审计口径升级与证据指针补齐（r54-grid-audit-hygiene，2026-11-30）

- **状态**：`passed`（只改审计脚本与 `docs/15` 的指针字段；无 Rust 代码、无 schema、无哈希、无六臂）。
- **`7-d3-zero` → `7-d3-evidence`**：R41 已正式把 `S6-E3` 判 D3，「D3 格数必须为 0」与现行裁定冲突。
  本批没有删断言，而是把旧检查升级成更严格的证据检查：每个 D3 格的
  `code/test/data/calibration/replay` 五列都不得为 `none`。当前 1 个 D3 格（`S6-E3`）五列齐全。
- **证据指针补齐**：`docs/15` 里 R46–R51 的 10 行、40 处裸文件名/缺行号/JSON 指针，逐条换成真实
  `文件:行`；顺手把字段内的中文分号统一成 ASCII 分号，让审计能逐段检查，而不是只看每段第一个指针。
  审计现在检查 **565 处** 文件:行，全部存在且行号在范围内。
- **审计**：`node jobs/grid-audit-v2/verify-grid-audit.mjs` = **PASS 15 / FAIL 0**，exit 0
  （`jobs/r54-grid-audit-hygiene/grid-audit.txt`）。分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**。
- **没有做的事**：没有升级任何格、没有补任何 D3 校准、没有动 64 格宇宙层、没有改设计包；
  40 处之外的其他证据字段未重写，只补可机械核对的行号。
- **后续**：世界层主线已全部有终局判定，宇宙层 64 格按 `docs/16` §3 保持 D1，除非用户明确立项。


### R55 窗口事实改用折叠历史：R51/R52 的长跑失忆修复（r55-folded-window-facts，2026-11-30）

- **状态**：`passed`（只改两个日频系统读取的事实范围；无 schema/DTO/命令/UI 变更）。
- **问题**：`PolitySystem` 的年危机窗与 `OpinionSystem` 的日死亡窗/年传言窗只读 `Narrative.events`。
  census 每个世界日 `prune` 一次，旧事实被折进 `narrative-archive.bin` 的内存镜像
  `Narrative.history`；只看活日志会让同一年窗里的危机/传言四起“消失”而重复写，也会把归档里的
  昨日死者当成零。
- **修法**：三处窗口统一改读 `Narrative::folded_events_since(Tick)`；`folded_events_since`
  本身不变，`history` 仍不进入 postcard 快照与状态哈希。新增三条失败夹具，先在改实现前红过：
  `a_crisis_in_the_archive_still_suppresses_the_next_one`、
  `a_surge_in_the_archive_still_suppresses_the_next_one`、
  `a_death_in_the_archive_still_raises_rumor`。
- **真实世界**：28 人 seed 1 初始 `a5a1d13b…`、一年 `3c35c000…` 与 R52 逐位相同（events 4,106、
  archive 6,212 / 572,669、treasury 1,750、polity 5000·7500·3000·1750）；1000 人 seed 20261129
  1,000 tick `d56a88d5…` 不变，500+500 分块保存同 `d56a88d5…`、`replay --to 1000`
  `first_divergence=null`（`ticks_compared=500`）；一年 `replay --to 8760` 同样 null。
- **六臂**：只有 `trade_off` 的 `state_hash` 从 `5a20f502…` 移到 `e5729176…`——该臂 1,000 tick
  内归档 2,519 条事实、死 254 人，旧日窗确实漏掉了归档里的死者；alive/births/deaths、逐地点死亡、
  `grain_by_location` 与 transport 四项与 R52 逐位相同（746/0/254、988/0/12），其余五条哈希不变。
  `just test-population` **177.1 秒 exit 0**；没有一条 band 被放宽或收紧。
- **未测**：十年长跑的窗口扫描成本未单独 profile；`folded_events_since` 仍是线性过滤，
  但只在日频系统里调用，1,000 tick 实测未见异常。
- **门禁**：全量 **207 段 / 4,109 passed / 9 ignored / 1 filtered**（R52 4,106 + 本批 3 条），
  `cargo fmt --check`、`git diff --check`、格审计 15/0 与 `cargo clippy -D warnings` 全过。

### R56 折叠窗口扫描改二分（r56-folded-window-index，2026-11-30）

- **状态**：`passed`（纯读取路径优化；无 schema/状态/归档格式变更）。
- **问题**：R55 把 `PolitySystem` 的年危机窗与 `OpinionSystem` 的日死亡窗/年传言窗接到
  `folded_events_since` 后，该方法仍对 `history` + `events` 全量过滤。十年世界有 54 万条事件，
  两个日频系统每天各扫一遍，成本随历史线性增长。
- **修法**：`history` 与 `events` 都按序号升序、序号随 tick 单调，因此对两段各做一次
  `partition_point(event.tick() < since)`，只迭代窗口内事件。返回值、顺序、闭区间边界与 R55
  完全一致；`folded_events()` 与 `remember_archive` 的“按序号追加”契约未动。
- **等价性**：`retention` 新增
  `folded_events_since_bisects_both_slices_and_keeps_order`，覆盖起点早于全部、正好落在
  history/live 边界、窗口中段、晚于全部四档；`retention` 12 passed、`polity_system` 7 passed、
  `opinion_system` 11 passed。
- **真实世界**：28 人 seed 1 初始 `a5a1d13b…` / 一年 `3c35c000…`（events 4,106、archive 6,212、
  28 alive、24.0 秒）；1000 人 seed 20261129 1,000 tick `d56a88d5…`（986 alive、7 秒），
  均与 R55 逐位相同。
- **六臂**：六条 `state_hash` 与 R55 逐位相同（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` /
  `a606e5c0` / `9abc1b6d`），计数 746/0/254 与 988/0/12 不变；`just test-population`
  **228.1 秒 exit 0**（本次机器负载下的墙钟，不据此声明加速）。
- **门禁**：全量 **207 段 / 4,110 passed / 9 ignored / 1 filtered**（`--jobs 1 --test-threads=1`
  重跑，含 bench；`--jobs 2` 首跑测试段全过、bench 并发分配失败，见 verification §6）；fmt、
  diff check、clippy、格审计 16/0（R57 新增 `1c-subcells`）全过。
- **未测**：没有单独的 microbenchmark；正确性由等价性测试与六臂逐位对照保证，复杂度由
  “二分起点 + 窗口切片”保证。十年端到端墙钟未复跑。

### R57 `S6-E7` 子格结构落地（r57-s6e7-subcells，2026-11-30）

- **状态**：`passed`（矩阵结构变更；不动代码、等级、世界状态）。
- **决定**：采用 R41 方案 B——`docs/15` 追加第 16 列 `subcells`，144 行与 8 尺度 × 18 系统不变。
- **内容**：只有 `S6-E7` 非空：
  `E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2`；
  整格 `project_level=D2`，等于五个子格最低等级。`E7a`/`E7e` 有 D3 路径但本批不升级；`E7b`/`E7c`/
  `E7d` 保持作者规则。
- **审计**：`verify-grid-audit.mjs` 新增 `1c-subcells`（只有 `S6-E7` 非空、格式、五个 id/名称、
  整格=最低子格），审计从 15 条变 **16 PASS / 0 FAIL**；分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **未做**：`E7a` 的多年多 seed 回放、`E7e` 的真实年龄别 CFR/MMR/NMR 与性别比对齐仍待后续批次；
  本批只把结构落地，不把任何子格说成已 D3。

### R58 宇宙层 64 格终局台账（r58-universe-grid-ledger，2026-11-30）

- **状态**：`passed`（只读审计；不改等级、代码、世界状态）。
- **口径纠正**：宇宙层 `S0`–`S5` 共 108 行；64 个非 N/A 格是 **57 D1 + 7 D2**，另有 44 个 N/A。
  `docs/16` §3 原写“64 格宇宙层 D1”把 7 个 D2 误算成 D1，已改。
- **7 个 D2**：六个 `E13`（运行/存档/网络，跨尺度通用能力）与 `S5-E9`（行星水账；缺聚合报表与
  电网，管径/压力/节点水头/拓扑明确不做）。
- **57 个 D1**：目录/参数事实 20、产品层 25、行星机制 9、明确不做 3；逐格有 disposition、why、
  trigger、next_action 与证据指针。
- **台账**：`jobs/r58-universe-grid-ledger/universe-ledger.csv`（108 行 × 16 列）与
  `universe-ledger.md`；稳定摘要见 `docs/19-universe-grid-ledger.md`；
  `node jobs/r58-universe-grid-ledger/verify-ledger.mjs` = **9 PASS / 0 FAIL**。
- **未做**：没有实现任何宇宙层系统；`S6`/`S7` 世界层与 144 格分布不变。

### R59 Studio 命令日志持久化（r59-studio-command-log，2026-11-30）

- **状态**：`passed`（补齐 OPEN-48 的 Studio/Tauri 路径；不改 schema、快照格式、命令裁决语义与 RNG）。
- **问题**：R43 只让 `worldctl command` 写 `<world>/inputs/commands.wcin`，Studio 的
  `player_command` 只把命令留在会话内存；下一次 `advance_world` 保存后不写日志，Studio
  产生的命令世界在新进程里仍不可重放。
- **做法**：`app-api::command::record_command_history` 读 `WorldSession::command_history()`，
  用 `world_store::CommandLog` 读旧日志、按 `command_id` 去重建集合后追加新信封；被拒绝的
  命令也记（它们写 `command.rejected`，属于世界事实）。调用点在
  `workspace::advance_of` 的 `advance_requested` **保存成功之后**：日志不得领先于快照。
  没有命令的推进不创建日志文件；日志读/写失败返回 `INTERNAL`，消息说明“世界已推进并保存，
  但日志没落盘”，不回滚已提交的 tick。
- **测试**：`workspace::tests::advance_world_records_submitted_commands_after_the_save`
  （提交后日志仍不存在；推进后 1 条；同 `command_id` 重试不重复；被拒绝命令也进日志；
  第二次无命令推进仍是 1 条）与
  `advancing_a_world_without_commands_does_not_create_a_command_log`；`app-api --all-targets`
  **344 passed / 0 failed**。
- **真实端到端**：`studio-host.exe` + WebView2 在 tick 0 经 Tauri IPC 提交 `order_being`
  （`e2e-r59-1`），`advance_world` 到 tick 1，磁盘 `6d18cf34…`；`commands.wcin` 75 字节；
  同 id 重试再推进到 tick 2，日志仍 75 字节（去重生效）。跨进程
  `worldctl replay --to 1` 复现 `6d18cf34…`、`first_divergence=null`；`--to 2` 复现
  `e6003bc3…`。移走日志后同一份 tick 0 快照重放到 tick 1 分叉到 `8eea7723…`、exit 1。
- **门禁**：全量 **207 段 / 4,112 passed / 9 ignored / 1 filtered**（`--jobs 1 --test-threads=1`，
  exit 0）；`just test-population` **212.9 秒 exit 0**，六臂六条哈希与 R56 逐位相同；
  `cargo fmt --all --check` 与 `cargo clippy -p app-api --all-targets -D warnings` 全绿；
  144 格审计 **16 PASS / 0 FAIL**，分布不变。
- **仍开放**：日志单文件线性增长无分段、保存与日志非同事务、跨进程幂等与权限分级/多人；
  OPEN-48 因此仍只部分关闭。`S6-E7a`/`S6-E7e` 的 D3 证据、`S6-E7c` 性别比、宇宙层是否立项
  均未在本批改变。

### R60 跨进程命令幂等（r60-cross-process-command-idempotence，2026-11-30）

- **状态**：`passed`（补 OPEN-48 的跨进程幂等半边；不改 schema、快照格式、命令 payload、RNG、tick 顺序）。
- **问题**：R43/R59 让 CLI 与 Studio 都写 `inputs/commands.wcin`，但打开世界时没有读回它：
  `app-api::catalog::open_world_session` 与 `worldctl player_command` 都是空会话，
  `decided_commands` 为空；进程重启后客户端用同一个 `command_id` 重试，命令会被重新裁决并
  第二次排队。`record_command_history` 只按日志去重，只能防日志重复，防不住世界被重复改。
- **做法**：`world-sim::command::DUPLICATE_COMMAND` 作为新拒绝码；
  `WorldSession::submit_command` 在 `decided_commands` 短路之后、写入 `command_history` 之前，
  若 `history_injected` 且历史里已有同 `command_id`，返回 `Rejected { code: DUPLICATE_COMMAND }`，
  不 push、不排队、不写事件、`commands_rejected` 不增。打开路径
  `app-api::catalog::open_world_session` 与 `worldctl player_command` 在 `start` 前用
  `CommandLog::load` 读日志并 `attach_command_history`；日志损坏时拒绝打开，不静默当成空历史。
  跨进程重复 id 得到的是拒绝，不是第一次的 `ACCEPTED` 载荷；要再执行同一操作必须换新 id。
- **测试**：`world-sim/tests/command_replay.rs::a_reopened_session_refuses_a_command_id_that_is_already_in_its_history`
  （注入历史后重复 id 被拒、世界指纹不变、历史长度不变、`commands_rejected=0`，推进 1 tick 与
  不提交重复命令的对照逐位同哈希）；`app-api::workspace::tests::reopening_a_world_refuses_a_command_id_already_in_its_log`
  （提交→推进→关闭→新 `Workspace` 同 id，`accepted=false`、`code=DUPLICATE_COMMAND`、`commands_applied=0`）。
- **真实 CLI**：`.tmp/r60-e2e`，世界 `040825d0c5518aeeb521cee09e106ca8`，tick 0 初始
  `f30a5f5c…`；`worldctl command --command-id r60-dup-1 --kind order_being --intent forage`
  accepted、推进到 tick 1 `9545cefa…`，日志 75 字节；同 id 第二次 exit 1、
  `DUPLICATE_COMMAND`、`commands_applied=0`，世界仍 tick 1；`worldctl replay --to 1`
  `first_divergence=null`。换 `r60-dup-2` 仍 accepted 到 tick 2 `61c8e527…`，`replay --to 2`
  `first_divergence=null`。
- **真实 Studio 重启**：用 R59 的 `cd2a6558…` 世界（tick 2、日志 75 字节），重新构建
  `studio-host.exe`，重启后经 Tauri IPC 同 `e2e-r59-1` 提交得到
  `code=DUPLICATE_COMMAND`、`accepted=false`、`commands_applied=0`、tick 2，日志仍 75 字节；
  再 `advance_world(1)` 到 tick 3 `a671e951…`，日志仍 75 字节，`worldctl replay --to 3`
  `first_divergence=null`。
- **门禁**：`world-sim` 定向 3 passed；`app-api --all-targets` **345 passed / 0 failed**；
  全量与六臂结果见 `jobs/r60-cross-process-command-idempotence/verification.md`。
- **仍开放**：日志单文件无分段、保存与日志非同事务（保存成功、日志写失败时世界已前进）、
  跨进程不持久化原裁决结果、权限分级/多人；OPEN-48 仍只部分关闭。

### R61 命令日志诊断（r61-command-log-diagnostics，2026-11-30）

- **状态**：`passed`（只读诊断；不改 schema、快照格式、日志格式、命令 payload、RNG、tick 顺序）。
- **问题**：R60 之后命令日志已经是真实入口，但 `worldctl info` 只报世界状态。日志损坏或末尾截断时，
  `worldctl command` / Studio 会拒绝打开，`info` 却仍正常返回，用户只能从“命令失败”反推日志有问题；
  OPEN-48 要决定是否分段/原子追加，也缺少记录数、字节数、重复 id 与坏尾位置的直接读数。
- **做法**：`world-store::input_log` 新增 `CommandLogStatus` 与 `CommandLogReport`；
  `CommandLog::inspect()` 线性扫描文件，给出 `missing` / `ok` / `truncated` / `invalid` 四种状态、
  `bytes`、`records`、`unique_command_ids`、`duplicate_command_id_count`（重复 id 前 16 个不同值）、
  首末 `issued_at_tick`、`unparsed_bytes` 与可读 `error`。它**不写文件**，也不改变
  `CommandLog::load` 的严格拒绝；`worldctl info` 新增 `command_log` 对象，坏日志仍是 exit 0。
- **边界**：不做修复/截断/轮转/压缩；不把 `truncated` 或 `invalid` 当成“可以安全打开”；
  `worldctl command` 与 Studio 仍走 `load()`，坏日志照样 exit 1。重复 id 列表封顶 16 个，
  计数不封顶，避免坏日志把 `info` 输出撑爆。
- **测试**：`world-store` 新增 6 条（缺失、正常+重复、截断长度字段、截断记录体、短头/坏魔数、
  坏版本/坏记录）；`worldctl` 新增 2 条（缺失→正常日志的 `info` 字段；截断/坏魔数下 `info` 仍
  exit 0 且世界 `tick`/`state_hash` 不变）。全量 **207 段 / 4,122 passed / 9 ignored / 1 filtered**
  （`--jobs 1 --test-threads=1`，exit 0）。
- **真实 CLI**：`.tmp/r61-e2e` 世界 `cd2a6558…`，tick 0 初始 `a5a1d13b…`；`order_being`
  `r61-e2e-1` accepted 到 tick 1 `80a83e23…`，日志 75 字节。`info.command_log` 报
  `status=ok`、`records=1`、`unique_command_ids=1`、首末 tick 0、`bytes=75`。副本追加 1 字节后
  `status=truncated`、`records=1`、`unparsed_bytes=1`、`error=记录长度字段被截断`；坏魔数副本
  `status=invalid`、`header_ok=false`、`records=0`、`error=魔数不匹配`。三种 `info` 都 exit 0，
  截断/坏日志世界仍 tick 1，`worldctl command` 仍 exit 1；正常世界 `replay --to 1`
  `first_divergence=null`。
- **门禁**：`world-store` 11 passed；`worldctl` CLI 16 passed；`cargo fmt --all --check` 0；
  `cargo clippy -p world-store -p worldctl --all-targets -D warnings` 0；
  `just test-population` **166.7 秒 exit 0**，六臂六条哈希与 R60 逐位相同
  （`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`）；
  144 格审计 **16 PASS / 0 FAIL**，分布不变。
- **仍开放**：日志单文件无分段、保存与日志非同事务、跨进程不持久化原裁决结果、权限分级/多人；
  OPEN-48 仍只部分关闭。`inspect` 是观测入口，不是修复工具，也不是新的安全门。

### R62 命令日志分段与保存原子性（r62-command-log-atomic-segments，2026-11-30）

- **状态**：`passed`（日志布局与写入顺序；不改 schema、快照格式、单条记录编码、命令 payload、RNG、tick 顺序）。
- **问题**：R61 的日志仍是单文件线性增长；R43/R59 的追加发生在保存之后，日志写失败只会得到一条
  contradiction，世界已经推进；如果反过来先写日志，崩溃又可能让未保存的命令在重启后进入会话。
- **做法**：`CommandLog` 增加活动段 + 归档段：活动段仍是 `inputs/commands.wcin`，超过
  `COMMAND_LOG_MAX_BYTES = 1 MiB` 时改名为 `commands.NNNNNN.wcin`，再建新活动段；`load()`、
  `inspect()` 都按段号升序聚合，单条记录格式与 `COMMAND_LOG_VERSION=1` 不变。新增
  `CommandLog::load_committed(baseline)`：只保留 `issued_at_tick < baseline` 的记录。
  `app-api::workspace::advance_of` 与 `worldctl command` 的顺序改为「追加日志 → 推进 → 保存」；
  日志写失败时直接返回，世界不推进。打开世界（`app-api::catalog::open_world_session` 与
  `worldctl player_command`）用快照 tick 调 `load_committed`，日志领先快照的尾巴不注入。
  `worldctl replay` 从更早基线开始，仍用 `load()` 读全部段。
- **边界**：`load()` 仍严格拒绝截断/坏格式；`inspect()` 只诊断，不修复、不合并段。日志可以领先快照，
  这不是损坏；只有快照 tick 之前的记录才算提交。单条记录大于 1 MiB 时仍写入空活动段，不拆分记录。
- **测试**：`world-store` 新增 4 条（分段轮转与跨段顺序、只有归档段、`load_committed` 水位、坏段定位）；
  `app-api` 新增 1 条（把日志路径变成目录，`advance_world` 失败且磁盘仍 tick 0）。
- **真实 CLI**：`.tmp/r62-e2e` 世界 `cd2a6558…`，3 人初始 tick 0 `6d332a70…`；`order_being`
  `r62-e2e-1` accepted 到 tick 1 `caaa5798…`，活动段 75 字节，`info.command_log` 报
  `status=ok`、`records=1`、`bytes=75`，`replay --to 1` `first_divergence=null`。把活动段改名成
  `commands.000001.wcin` 后 `info` 仍报 `records=1`、`bytes=75`，`replay --to 1` 仍匹配；
  再发 `r62-e2e-3` 到 tick 2 `7ec96cb6…`，两段合计 150 字节、`records=2`，`replay --to 2`
  `first_divergence=null`。副本把 `commands.wcin` 设为只读后发 `r62-e2e-2`：命令输出先报
  accepted，随后 append 失败 exit 1，`info` 仍是 tick 1 / generation 2，世界没有推进。
- **门禁**：`world-store` 15 passed；`worldctl` CLI 16 passed；`cargo fmt --all --check` 0；
  `cargo clippy -p world-store -p app-api -p worldctl --all-targets -D warnings` 0；
  全量 **207 段 / 4,127 passed / 9 ignored / 1 filtered**（`--jobs 1 --test-threads=1`，exit 0）；
  `just test-population` **181.5 秒 exit 0**，六条 hash 与 R61 逐位相同
  （`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`）；
  144 格审计与分布不变。
- **仍开放**：跨进程不持久化原裁决结果、权限分级/多人；OPEN-48 仍只部分关闭（R63 继续）。

### R63 命令原裁决持久化与观察者角色（r63-command-decisions-permissions，2026-11-30）

- **状态**：`passed`（输入旁证与进程级权限；不改 schema、快照格式、命令编码、RNG、tick 顺序）。
- **问题**：R60/R62 让同一 `command_id` 跨进程不二次落地，但重启后只返回 `DUPLICATE_COMMAND`，
  第一次到底是接受还是拒绝、拒绝码是什么，全部丢失；同时没有任何只读角色，任何进程都能写世界。
- **做法**：新增 `inputs/commands.decisions`（magic `WCDECSN\0`、version 1、逐条
  `len(u32)+postcard(CommandDecisionRecord)`），按 `command_id` 去重，只追加。`WorldSession`
  增加 `persisted_decisions`/`fresh_decisions`：`submit_command` 先查内存裁决，再查持久裁决并
  还原原 `CommandOutcome`，最后才落到历史同 id 的 `DUPLICATE_COMMAND`；还原时不增加
  `commands_applied`、不重复写台账。`app-api` 新增 `Role::{Observer, Operator}`，由
  `WORLD_ACCESS_ROLE` 声明（未设=Operator，显式 observer/readonly=Observer，无法识别=Observer）；
  Observer 在解析请求前拒绝命令，并拒绝 `Workspace::create_world`/`advance_world`。
  `advance_of` 顺序改为「裁决台账 → 命令日志 → 推进 → 保存」；已接受记录用快照 tick 过滤水位，
  拒绝记录不受水位限制（拒绝不改变世界，是同一 `command_id` 的幂等墓碑，`worldctl` 的拒绝也先落账再返回）。
- **边界**：这不是用户数据库、登录或认证；没有每用户身份、密钥、用户目录，也没有“谁提交了
  什么”的审计。台账不是世界状态，不参与 `state_hash`；台账损坏时打开世界拒绝，不静默跳过。
- **测试**：`world-store` 台账 3 条（round-trip 去重、水位、截断拒绝）；`world-sim` 1 条
  （持久裁决还原而不重复落地）；`app-api` 2 条（Observer 拒绝、重开返回原裁决）。
- **真实 CLI**：`.tmp/r63-e2e` 世界 `cd2a6558…`，3 人 seed 1，tick 0 `6d332a70…`；
  `order_being r63-e2e-1` accepted 到 tick 1 `82dbdd63…`，台账 89 字节。复制世界不提交命令推进
  1 tick，得 tick 2 `f43644c6…`；重开原世界同 id 再提交，返回原 `ACCEPTED`、
  `commands_applied=0`、tick 2 仍是 `f43644c6…`（与无命令控制组逐位相同），台账没有新增第二条。
  `WORLD_ACCESS_ROLE=observer` 下提交 `r63-e2e-observer`：exit 1，
  `PERMISSION_DENIED`，世界仍 tick 2 / `f43644c6…`。
  `.tmp/r63-reject` 再补拒绝路径：`order_being` 指向不存在的合法实体 → exit 1
  `UNKNOWN_BEING`，台账 129 字节；重开同 id 仍返回同一拒绝（`commands_rejected=0`），
  台账不增——拒绝记录不受快照水位限制，是幂等墓碑。
- **门禁**：全量 **207 段 / 4,138 passed / 9 ignored / 1 filtered** exit 0（`--jobs 1 --test-threads=1`）；
  `cargo clippy --workspace --all-targets -D warnings` exit 0、`cargo fmt --all --check` exit 0、
  `git diff --check` exit 0；`just test-population` 183.7 秒 exit 0，六条哈希与 R56 逐位相同
  （R63 只改命令旁证与权限，不进人口通路）。
- **仍开放**：多人/认证/每用户角色/审计；OPEN-48 只剩这些。

### R64 出生性别比校准（r64-birth-sex-ratio，2026-11-30）

- **状态**：`passed`（v3：十八字混合桶 + 祖德阈值；不改 schema、快照、RNG）。
- **问题**：R19 的“九阳九阴”平票在均匀输入空间上严格 100:100。R64 v1 改成 32 桶后
  穷举 2^18 得到 104.674:100，但 R66 第一轮 66 个真实出生是 **59 男 / 7 女（89.4% 男）**；
  v2 改成“父母阳数中心 10 + 子女流年”后，R66 第二轮 67 个真实出生又变成
  **27 男 / 40 女（67.5:100）**。两次都证明真实八字阳数分布不是均匀的，任何单一阳数
  阈值都会随父母配对整体漂移。
- **做法**：十八字（父母各八字 + 子女流年二字）的阳/阴位组成 18 位掩码，末尾补标记位，
  经 SplitMix64 终混取高 8 位得 `0..256` 桶；无祖德时阈值 `131/256 = 51.17%` 男，
  祖德 `tone = virtue/50` clamp 到 `-2..=2`，每级把阈值移动 8/256；纯阳反女、纯阴反男
  仍优先于桶。父母八字、子女流年与祖德仍然全部是输入，但不再依赖一个会漂移的阳数中心。
- **证据**：`mixed_bucket_threshold_is_105_to_100` 枚举 256 个桶，131 个男 = 51.17%；
  `hash_bucket_is_deterministic_and_virtue_shifts_it` 证明同一桶稳定、祖德 -100 可把
  桶 120 从男翻女；`birth::tests` 11 条全过。R66 v3 矩阵的 68 个出生是 34 男 / 34 女
  （100:100），千人大臂 33 男 / 34 女（97.06:100）。
- **边界**：这是对 R66 **68 个出生**的描述性校准，不是全国出生登记，也不是统计显著性；
  小样本允许抽样偏差。`S6-E7c` 仍 D2，不是 D3。
- **门禁**：全量与六臂见 R66 收口；性别规则变化会改变所有出生及后续人口事件。

### R65 真实年龄别 CFR 与 MMR/NMR 参照（r65-age-specific-mortality，2026-11-30）

- **状态**：`passed`（参数校准；不改 SEIR 机制、schema、快照、RNG）。
- **问题**：R29 的五档 CFR `[10,2,5,15,60]` 是设计默认，没有年龄别真实参照；MMR/NMR 只有
  注释里的“公开量级”，没有可核对文件。
- **做法**：CFR 改为 CDC 2016–2017 流感季「有症状病例 / 死亡」表的年龄别值，四舍五入到整
  基点、最低 1 bp：0–4 `1`、5–17 `1`、18–49 `1`、50–64 `5`、65+ `90`。新增
  `tests/data/influenza_cfr_cdc_2016_2017.json`（总 CFR 13.083 bp，不是五档平均）与
  `tests/data/maternal_infant_mortality_switzerland.json`（MMR 5/100000、NMR 2.4/1000）。
- **边界**：CDC 表的分母是“有症状病例”，模拟把一次感染当有症状病例，因此这是上界口径；
  治疗折减 40%、孕产妇年龄倍数、婴儿日风险折算仍是作者规则；MMR/NMR 只有国别量级，不是
  逐例临床风险。`S6-E7e` 仍 D2，不是 D3。
- **测试**：`cfr_constants_are_the_rounded_cdc_2016_2017_bands` 与
  `maternal_and_infant_constants_match_the_reference_file` 均通过；`health::tests` 6 条全过。
- **门禁**：全量与六臂见 R66 收口；CFR 变化会改变疾病死亡及六臂哈希。

### R66 S6-E7a 多 seed 多年回放（r66-e7a-multiseed，2026-11-30）

- **状态**：`completed`（只补证据，不改人口机制）。
- **门禁**：全量 **207 段 / 4,138 passed / 9 ignored / 1 filtered**（2026-11-30 最终复跑，`test-all-v5.txt`，exit 0；R62 为 4,127，R63–R66 共新增 11 条）；`retention` 14 passed（含按日边界收口的会话上界）；`boundary-check` 38 passed；`clippy -D warnings`、`fmt --check`、`git diff --check` 全 0；`just check-generated` / `check-boundaries` 通过，`check-repo-map` 由 51→52 个系统重生成后通过。
- **矩阵**：28 人 × 3 年 × 8 seed（26,280 tick/世界）与 1000 人 × 1 年 × 8 seed
  （8,760 tick/世界），release `worldctl` 并发 8；16/16 世界 ok，每臂 seed 1 做一次
  `replay --to`，两条都 `first_divergence=null`。
- **读数**：合并 68 个出生 / 96 个死亡 / 8,672 人年，CBR **7.841‰**、CDR **11.070‰**
  （瑞士 2024 参照 8.7‰ / 7.93‰）；千人大臂 67 出生 / 86 死亡 / 8,000 人年，
  CBR 8.375‰、CDR 10.750‰。出生性别千人大臂 33 男 / 34 女（97.06:100），合并 34 男 /
  34 女（100:100，n=68）。小臂 1 出生 / 10 死亡，只作死亡/寿命描述。
- **修正**：`summarize.mjs` 原按 365 tick/年算人年，把 8,672 写成 208,128；v3 改按
  8,760 tick/年。千人大臂 v2 的 40 女 / 27 男随 R64/R65 变为 34 女 / 33 男，末态 hash
  全部重钉；small seed 6 的 `25675381…` 变为 `b70064e8…`。
- **回放修复**：`WorldSession::advance` 只在日边界裁剪，调用末尾与错误路径不再兜底；
  `replay_to` 去掉 target 边界裁剪。否则一次 `advance(26_280)` 在 tick 10,000 撞预算时
  多裁一次，而 replay 不在同处裁，造成同进程分叉。新增
  `a_call_boundary_is_not_a_retention_boundary`；session 测试 27 passed。
- **边界**：28 人 3 年只有 1 个出生，不能单独支撑粗出生率；1000 人 1 年是主样本。
  这不是 8 seed × 10 年两档，也不含分年龄生育率、真实生命表、家庭户迁移；`S6-E7a` 仍 D2，
  除非用户另行裁定。

### R67 命令身份、认证与提交者审计（r67-command-identity-audit，2026-11-30）

- **状态**：`passed`（输入旁证与本地权限；不改 schema 38、快照格式、`CommandEnvelope`、`commands.wcin`、`commands.decisions`、RNG、tick 顺序）。
- **问题**：R63 只有进程级 `WORLD_ACCESS_ROLE`，不能回答“是谁提交的”，也不能让同一进程里两个用户有不同的角色；`worldctl tick/save/new` 还没有按世界身份门禁；`command.accepted` 事件里的 actor 只有 `User` 一层。
- **做法**：
  - `crates/app-api/src/access.rs` 新增 `<world>/access/users.json`（`schema_version=1`、`users[{name,role,token_blake3}]`）与 `Identity{name,role,authenticated}`；文件不存在时保持 R63 兼容（`WORLD_ACCESS_USER` 缺省 `local` + `WORLD_ACCESS_ROLE`），文件存在时必须 `WORLD_ACCESS_USER` + `WORLD_ACCESS_TOKEN`，未知用户/错 token/坏 JSON/不支持的版本一律 `PERMISSION_DENIED`，**不回退**。
  - token 只存 BLAKE3 摘要；`worldctl access --action init|add|list` 管理用户，`add` 在已有用户时要求已认证 operator，空目录才允许进程级 operator 引导。
  - `crates/world-store/src/actor_log.rs` 新增 `inputs/commands.actors`（magic `WCACTOR\0`、version 1、逐条 `len(u32)+postcard(CommandActorRecord)`），字段 `command_id/user/role/authenticated/accepted/code/kind/issued_at_tick`；按 `command_id` 去重，拒绝也记，坏记录/截断/重复 id 严格报错；不进入 `state_hash`。
  - `submit_player_command_authenticated` 先裁决再写审计；observer 与领域拒绝都留下 `accepted=false`。`Workspace::advance_world`、命令入口、`worldctl tick/save/command` 都按世界身份复核；`worldctl new` 仍用进程级角色（尚无世界用户目录）。`worldctl info` 追加 `command_actors` 与 `access` 只读块。
- **证据**：`jobs/r67-command-identity-audit/e2e/` 与 `verification.md`。3 人 seed 1 世界 `cd2a6558…`，alice operator / bob observer：
  - tick 1 `2ad46ace…`；bob 的 `tick`/`save`/`command` 均 exit 1 `PERMISSION_DENIED`，world hash 仍 `2ad46ace…`；缺凭据与错 token 同样 exit 1。
  - alice 的 `set_market_tax`（tax 900）accepted，tick 2 `d12d678c…`；同 id 重试 `commands_applied=0`、tick 3 `068c77bd…`，`commands.wcin` 仍 1 条 91 字节、actor 台账仍 2 条。
  - alice 的 `order_being` 指向不存在 being → `UNKNOWN_BEING`；actor 台账 3 条（bob 拒绝、alice 接受、alice 领域拒绝），world hash 仍 `068c77bd…`。
  - `replay --to 3` `first_divergence=null`、`ticks_compared=1`；`access/users.json` 不含明文 token；无凭据/observer 不能扩展用户目录。
- **边界**：这不是 OAuth、网络认证、多租户或 SSO；它只保护本机世界目录，能改 `users.json` 的人本来就能改世界文件。没有 token 轮换/吊销/过期、每用户配额、审计导出 UI，也没有把用户身份写进 `CommandEnvelope` 或 `command.accepted` 事件；`commands.actors` 未分段、追加时读全文件去重，命令量很大时是 O(n)；`access add --token` 走命令行参数，未做 stdin/交互式隐藏输入。`S6-E12`/`S7-E12` 仍是 D2：权限分级是软件能力，不是真实世界校准。
- **门禁**：全量 **207 段 / 4,148 passed / 9 ignored / 1 filtered**（exit 0）；`just test-population` **200.6 秒 exit 0**，六臂 alive/births/deaths/逐地点/粮食/运输与 R66 逐位相同，六条 hash 全部不变（`e5729176`/`ec4eaf57`/`014663d3`/`eb9f7123`/`a606e5c0`/`9abc1b6d`）；`clippy -D warnings`、`fmt --check`、`git diff --check`、`check-generated`/`check-boundaries`/`check-repo-map`/`check-assets` 全 0，144 格审计 **16 PASS / 0 FAIL**。见 `jobs/r67-command-identity-audit/verification.md`。

### R68 审计失败回滚（r68-audit-rollback，2026-12-01）

- **状态**：`passed`（软件可靠性补丁；不改 schema 38、快照格式、`CommandEnvelope`、三份输入旁证的字节布局、RNG、tick 顺序）。
- **问题**：R67 的 `submit_player_command_authenticated` 在 `WorldSession::submit_command` 成功之后才写 `inputs/commands.actors`。审计写失败时调用方拿到 `INTERNAL`、不会拿到 `ACCEPTED`，但命令已经进入 `queued_commands` / `fresh_decisions` / `decided_commands` / `command_history`，下一次 `advance` 仍可能把它落地。
- **做法**：
  - `crates/world-sim/src/session.rs` 新增 `WorldSession::withdraw_command(&CommandId) -> bool`：只有 `fresh_decisions` 存在该 id 时才动作，移除队列、待写台账、幂等结果与输入历史，并按原结果回退 `commands_applied`/`commands_rejected`；不写世界状态、不改 `landed_commands`，必须在 `advance` 之前调用。
  - `submit_player_command_authenticated` 在审计追加失败时，只有本次提交确实新增了一条 `fresh_decisions` 才调用 `withdraw_command`，再返回原来的 `INTERNAL`；同一 `command_id` 的重复提交返回缓存裁决、不新增记录，不能把先前已接受且仍在队列里的命令撤掉。修复故障后同 `command_id` 可重新裁决。
- **证据**：`jobs/r68-audit-rollback/`。夹具把 `<world>/inputs/commands.actors` 做成目录，operator 的 `order_being` 先被接受、审计追加失败，断言 `INTERNAL`、`command_history` 为空、`commands_applied=0`、`commands_rejected=0`；删掉故障目录后同 id 重试 `accepted=true`、`commands_applied=1`、历史 1 条。第二条夹具先让同 id 接受并成功审计，再把审计文件换成目录重复提交，断言 `INTERNAL` 后原命令的 `commands_applied`、`fresh_decisions` 与 `command_history` 都仍是 1。
- **边界**：只回滚当前会话内存；`commands.actors` 仍未分段、无上限、追加 O(n)；`access add --token` 仍走命令行参数。`S6-E12`/`S7-E12` 仍 D2。
- **门禁**：全量 **207 段 / 4,150 passed / 9 ignored / 1 filtered**（exit 0）；`just test-population` **145.3 秒 exit 0**，六条 hash 与 R67 逐位相同；`clippy -D warnings`、`fmt --check`、`git diff --check`、`check-generated`/`check-boundaries`/`check-repo-map`/`check-assets` 全 0，144 格审计 **16 PASS / 0 FAIL**。见 `jobs/r68-audit-rollback/verification.md`。

### R69 人口年龄结构与死因全账本（r69-demography-ledger，2026-12-01）

- **状态**：`passed`（只读投影；不改 schema 38、快照格式、RNG、tick、任何系统调度或概率）。
- **问题**：R66 的 16 个世界合计 96 死、CDR 11.070‰，但只有粗率和 `health.disease_deaths/maternal_deaths/infant_deaths` 三个聚合，无法回答“96 个死者分布在哪些年龄、由哪些通道贡献”。E7a/E7e 的 D3 核对缺少这一层。
- **做法**：
  - `crates/app-api/src/state_view/demography.rs` 新增 `DemographyView`：18 个 5 岁年龄带的 `alive/dead`、存活者平均/中位年龄、出生台账条数、`age_missing`、`unknown_death_cause` 与按原因码升序的 `deaths_by_cause`。
  - 年龄读 `Society.lives` 的 `Life.age_days`；死者不再老化，所以死者的 `age_days` 是死亡时年龄。死因读 `being.death_cause` 的 1 字节事件并按 `subject` 关联；坏 payload、未知码、无原因事件都进 `unknown_death_cause`，不猜。
  - `worldctl info` 增加 `demography` 字段；不加入 `StateLayerKind`、不改 `HealthView`、不生成新的 DTO 合同。
- **证据**：`jobs/r69-demography-ledger/`。16 个 R66 世界合计 **8,292 条出生台账 / 8,196 存活 / 96 死亡 / 年龄缺失 0 / 死因未知 0**；死因 **Fate 94、Disease 2**；死亡年龄 **95/96 在 75+**（75–79 16、80–84 76、85+ 3），另 1 人在 60–64。这把 R66 的高 CDR 定位到“命理寿元在老年段集中收口”，而不是疾病或婴儿/孕产妇通道。逐世界与年龄带见 `summary.json` / `summary.md`。
- **边界**：这是**终点状态的横截面**，`alive/dead` 不是期间人年，不能直接重算 CBR/CDR；它只解释死亡构成与年龄位置，不构成 D3 的校准或回放。`S6-E7a`/`S6-E7e` 仍 D2，是否升 D3 仍需用户裁定。
- **门禁**：全量 **207 段 / 4,153 passed / 9 ignored / 1 filtered**（exit 0）；`just test-population` **163.7 秒 exit 0**，六条 hash 与 R68 逐位相同（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`）；`clippy --workspace --all-targets -- -D warnings`、`fmt --check`、`git diff --check`、`check-generated`/`check-boundaries`/`check-repo-map`/`check-assets` 全 0，144 格审计 **16 PASS / 0 FAIL**。见 `jobs/r69-demography-ledger/verification.md`。

### R70 人口期间账本与暴露人年（r70-demography-period，2026-12-01）

- **状态**：`passed`（只读投影；不改 schema 38、快照格式、RNG、tick、任何系统调度或概率）。
- **问题**：R66 的 CBR/CDR 分母是“初始人口 × 年数”，千人一年臂忽略了 86 个死者与 67 个新生儿的中间暴露；R69 又只有终点横截面，不能给出“每个年龄带暴露了多少人年、死亡发生在哪个带”。E7a 要核对年龄别死亡率，缺的是暴露分母。
- **改动**：
  - `DemographyView` 追加 `period`：`from_tick=0`、`to_tick`、`person_years_x100`、`births`、`deaths`、CBR/CDR、`birth_tick_inferred`、`death_tick_missing`，以及 18 个年龄带的 `exposure_years_x100` / `deaths` / `mortality_per_1000_x100`。
  - 出生 tick 从 `being.born` payload `tick(8) ‖ newborn_id(16)` 读，死亡 tick 从 `being.died` 的 subject + tick 读；开局既有居民读 `BirthRecord.birth_day`（权威出生日；出生日早于纪元的保留负 tick，窗口起点才截到 0）。
  - 每个 being 的 `[max(birth_tick,0), min(death_tick,end)]` 累计暴露，再按 0/5/…/85 岁边界切成 18 段；CBR/CDR 与年龄别死亡率都用整数 `events × 10_000_000 / person_years_x100`，不引入浮点。
  - 不新增 `worldctl` 子命令、不新增 Studio 面板、不加入 `StateLayerKind`、不生成 DTO 合同。
- **证据**：`jobs/r70-demography-period/`。16 个 R66 世界合计 **8,599.93 暴露人年 / 68 出生 / 96 死亡**；CBR **7.90‰**、CDR **11.16‰**，与 R66 的 7.841‰ / 11.070‰ 同量级，说明 R66 的粗略分母只差约 0.8%。分臂：28 人 × 3 年 × 8 为 654.16 人年 / 1 出生 / 10 死亡（CBR 1.52‰、CDR 15.28‰，小样本且年龄结构偏老）；1000 人 × 1 年 × 8 为 7,945.77 人年 / 67 出生 / 86 死亡（CBR 8.43‰、CDR 10.82‰）。合并年龄带死亡 **96/96 在 60+**：60–64 1、75–79 16、80–84 76、85+ 3；75–79 死亡率 **45.58‰**、80–84 **290.48‰**、85+ **500.00‰**，0–59 各带为 0。逐世界与年龄带见 `summary.json` / `summary.md`。
- **边界**：仍是“世界一生到当前 tick”的单一窗口，不能按任意区间查询；死亡率是期间横截面，不是真实生命表，也没有分年龄生育率、婴儿/孕产妇死亡的分母或家庭户迁移。16 个世界里 `birth_tick_inferred=0`：出生 tick 全部来自 `being.born` 或 `BirthRecord.birth_day`，没有只能靠年龄回推的人；`death_tick_missing=0`。R66 的 68 出生 / 96 死亡与期间账本逐世界一致。`S6-E7a`/`S6-E7e` 仍 D2，不升 D3。
- **门禁**：见 §R70 verification；全量 **207 段 / 4,158 passed** exit 0，六臂 **227.1 秒** exit 0 且六条 hash 与 R69 逐位相同，clippy/fmt/边界/生成物/144 格审计（16 PASS / 0 FAIL）均 0。

### R71 E7a 十年多 seed 矩阵（r71-e7a-10y，2026-12-01）

- **状态**：`passed`（只补证据；不改任何 Rust 源码、`WorldState`、schema 38、快照格式、RNG、tick、系统调度或 UI/DTO）。
- **问题**：R66 是 28 人 × 3 年 × 8 seed 与 1000 人 × 1 年 × 8 seed，R70 只把 R66 的分母换成暴露人年；E7a 仍缺 8 seed × 10 年两档矩阵，无法回答“十年后 CBR/CDR 是否仍稳定、死亡是否仍以老年命理收口为主”。
- **做法**：两臂各 8 个独立世界——`small-10y` 28 人 × 87,600 tick × seed 1–8，`thousand-10y` 1000 人 × 87,600 tick × seed 1–8；每个世界 `worldctl new --archetype realistic_earth --seed S --beings N`，按 8,760 tick 分 10 段推进并保存（中途因宿主/会话终止用 `resume.mjs` 从快照续跑），最后 `worldctl info` 读 `demography.period`。世界目录在 `.tmp/r71/`，不进入仓库。逐世界对账 `period.births == being_count - starting_beings`、`period.deaths == starting_beings + births - alive`，并要求 `birth_tick_inferred=0`、`death_tick_missing=0`；不等的世界不进入合并。合并率只用合计 `person_years_x100` 与合计事件重算，年龄带按暴露与死亡相加后重算，不做率平均。
- **证据**：`jobs/r71-e7a-10y/`。16/16 世界 ok、逐世界对账通过；合计 **79,953.17 暴露人年 / 742 出生 / 941 死亡 / CBR 9.28‰ / CDR 11.76‰**。分臂：28 人档 2,149.06 人年 / 7 出生 / 20 死亡（CBR 3.25‰、CDR 9.30‰，小样本）；1000 人档 77,804.11 人年 / 735 出生 / 921 死亡（CBR 9.44‰、CDR 11.83‰）。18 个年龄带全因死亡：0–4 22、5–9 14、10–14 19、15–19 18、20–24 31、25–29 38、30–34 37、35–39 20、40–44 26、45–49 32、50–54 18、55–59 5、60–64 10、65–69 14、70–74 24、75–79 150、80–84 265、85+ 198；0–59 的死亡不是自然死亡，主要来自 War。
- **死因与口径**：合计 **Fate 598 / War 334 / Disease 5 / Infant 4**。334 个战死只出现在千人档 seed 6（124，CDR 23.72‰）与 seed 7（210，CDR 34.09‰）；剔除战死后千人档 CDR **7.54‰**、合计 **7.59‰**，与瑞士参照 7.93‰ 同量级。全因 CDR 11.76‰ 不能直接与瑞士 7.93‰ 比；`demography.period` 目前不提供“死因 × 年龄带”交叉，所以 18 个年龄带仍是全因死亡率，0–59 各带不能当自然死亡率。
- **回放**：每臂 seed 1 做 `worldctl replay --to 87600`；两臂都从 tick 78,840 的保存重放到 87,600（`ticks_compared=8,760`），`first_divergence=null`，终点 `state_hash` 等于矩阵行（small `c14e7032…`、thousand `228ed74c…`），耗时 356.75 / 756.47 秒。它证明最后 8,760 tick 与记录历史一致，**不是从创世重放 87,600 tick**；结果见 `jobs/r71-e7a-10y/replay.json`。
- **边界**：窗口仍是 `0..87600` 的单一区间；没有分年龄生育率（ASFR）分母、真实生命表、家庭户迁移、任意区间查询或死因 × 年龄交叉。28 人档 10 年只有 7 个出生 / 20 个死亡，率仍受小样本支配；千人档 8 个 seed 的死亡方差从 60 到 281，不能只报合并率。`S6-E7a`/`E7e` 仍 D2，是否接受该矩阵为 D3 由用户裁定；R71 不自行升格。
- **门禁**：见 `jobs/r71-e7a-10y/verification.md`；全量 **207 段 / 4,158 passed / 9 ignored / 1 filtered** exit 0，六臂 **158.1 秒 exit 0** 且六条 hash 与 R70 逐位相同，clippy/fmt/`git diff --check`/`check-generated`/`check-boundaries`/`check-repo-map`/`check-assets` 全 0，144 格审计 **16 PASS / 0 FAIL**（D1 63 / D2 36 / D3 1 / N/A 44）；R71 不增 Rust 测试，段数/条数等于 R70。

### R72 E7a 死因 × 年龄交叉账本（r72-e7a-cause-age，2026-12-01）

- **状态**：`passed`（只改只读投影与证据；不改 `WorldState`、schema 38、快照、RNG、tick、系统调度、概率或 UI/DTO）。
- **问题**：R71 已给出“全因 CDR 11.76‰、剔除 War 后 7.59‰”，但 `demography.period` 只有“总死亡按年龄带”和“总死亡按原因”两张表，没有“死因 × 年龄带”交叉。0–59 各带的全因死亡含战死，无法判断自然死亡到底落在哪些年龄；也无法回答“7.59‰ 与瑞士 7.93‰ 同量级”是年龄别校准成立，还是年龄结构造成的合计巧合。
- **做法**：`PeriodView` 追加 `natural_deaths`、`natural_cdr_per_1000_x100`、`unknown_death_causes`、`death_age_missing` 与 `deaths_by_cause: Vec<PeriodCauseRow>`；`PeriodAgeBandRow` 追加 `natural_deaths`、`natural_mortality_per_1000_x100`。`natural` 只排除 `War` 与 `Exploration`，`Hunger`/`Fate`/`OldAge`/`Natural`/`Disease`/`Maternal`/`Infant` 计入；`Unknown` 不猜，进未知原因。对账式 `deaths == 死因合计 + 未知原因 + 缺年龄` 与 `natural_deaths == 18 带自然死亡合计` 为硬条件。
- **证据**：对 R71 的 16 个十年世界只跑一次 `worldctl info`，16/16 ok、逐世界两条对账 pass、`unknown_death_causes=0`、`death_age_missing=0`。合计仍是 **79,953.17 暴露人年 / 742 出生 / 941 死亡 / CBR 9.28‰ / 全因 CDR 11.76‰**；自然死亡 **607**、自然 CDR **7.59‰**，War 334 全部在千人档 seed 6/7。自然死亡的年龄分布：0–4 4、5–59 0（60–64 仅 1）、70–74 14、75–79 137、80–84 254、85+ 197；对应自然死亡率 0–4 0.95‰、70–74 4.66‰、75–79 44.50‰、80–84 111.27‰、85+ 263.09‰。
- **现实对照**：用瑞士 2024 的 22 段年龄别率（UN WPP 2024，男女两列取合计；0 与 1–4、85–89…100+ 的合并权重显式写在 `jobs/r72-e7a-cause-age/reference-weights.json`）乘在本世界暴露人年上，期望自然死亡 **413.26** 人，实测 **607**，SMR **1.469**。逐带比值：0–4 1.32、5–69 除 60–64 外全为 0、70–74 0.33、75–79 1.85、80–84 2.36、85+ 1.84。**合计自然 CDR 只差 −0.34‰，但年龄别形状不成立**：模型在 5–69 岁几乎不产生自然死亡，75+ 又显著高于瑞士。E7a 因此**不升 D3**，仍 D2；`S6-E7` 的整格等级与 `subcells` 不变。
- **边界**：本批只做读数与对照，不改 `AgingSystem` 的命理寿元，也不把瑞士年龄别率写进世界状态。`natural` 是“非战争、非探险”的分析口径，不是医学分类；瑞士 CDR 含外部原因但不含战争，两边仍有小口径差。回放仍只有 R71 的最近保存段（tick 78,840 → 87,600），不是从创世重放 87,600 tick；若 E7a 要走 D3，下一步必须先把“真实年龄别死亡路径”做成可回放的机制，而不是继续调合计率。
- **门禁**：见 `jobs/r72-e7a-cause-age/verification.md`；全量 **207 段 / 4,161 passed / 9 ignored / 1 filtered**，六臂 **186.7 秒 exit 0** 且六条 hash 与 R71 逐位相同，clippy/fmt/check-* 全 0，144 格审计 16 PASS / 0 FAIL（分布不变）。

### R73 默认自然死亡切回真实年龄别表（r73-real-age-mortality，2026-12-01）

- **状态**：`passed`（行为变化；不改 `SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志格式、`DeathCause` 编码与 `Life` 字段）。
- **问题**：R72 证明默认自然死亡仍由 R18 的命理寿元主导——5–69 岁几乎不产生自然死亡，75+ 是瑞士 2024 年龄别率的 1.8–2.4 倍。用户要求默认世界“都按照现实世界为参考”，而 `AgingSystem::new()` 的命理默认与这一诉求相反。审计同时发现 UN WPP 2024 瑞士 22 段年龄别表一直保留在 `aging.rs`，只是 R18 让默认路径不用它；原 `daily_death_chance_per_million` 对 5–9 岁的日概率做整数除法会截断为 0。
- **做法**：`AgingSystem::new()` 默认改用 22 段年龄别表；命理寿元保留为 `AgingSystem::with_fate_lifespan()` 的显式模式；固定率仍只给测试/诊断。1 岁及以上按年龄别年率折日抽 `Natural`，0 岁仍由 R29 的 `Infant` 通道负责，98 岁到期写 `OldAge`；命理模式才重写 `lifespan_days` 并只在寿元到点写 `Fate`。新增 `daily_death_chance_per_billion`（年率 × 1,000 ÷ 天数、四舍五入、夹十亿分），5–9 岁 **137/十亿/日**、10–14 **178**、20–24 **726**，不再被截断为 0；旧百万分函数保留并注明只用于粗粒度诊断。
- **证据**：3 年 × 16 世界矩阵（`small-10y` 28 人 / `thousand-10y` 1000 人 × seed 1–8，`TARGET_TICKS=26,280`、`CHUNK_TICKS=8,760`、并发 4）16/16 ok，逐世界 `demography.period` 对账通过。合计 **24,530.66 暴露人年 / 234 出生 / 385 死亡 / CBR 9.53‰ / 全因 CDR 15.69‰**；死因 **自然 114 / War 271 / Disease 4 / Fate 0 / 未知 0 / 缺年龄 0**，自然 CDR **4.64‰**。自然死亡的 18 带分布：0–4 0、5–39 3、40–64 16、65–74 24、75–84 55、85+ 16；5–39 不再是 0，说明年龄别表已在年轻段生效。
- **现实对照**：把瑞士 2024 的 18 段年龄别率乘在本世界暴露人年上，期望自然死亡 **131.99**、实测 **114**，SMR **0.864（95% 0.712–1.038）**。六个粗带中 5 个的 95% Poisson 区间含 1（0–4、5–39、40–64、65–74、75–84）；**85+ 是 16 vs 26.32，比值 0.608（0.347–0.987），不含 1**。按契约六个硬门禁必须全部含 1，所以 **E7a 仍 D2，不升 D3**，144 格分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。85+ 偏低的主因是组内年龄构成：本世界 85+ 只有 183.64 暴露人年、绝大多数是 85–89 岁，而瑞士 85+ 合并率包含 90–99 与 100+ 的高率；98 岁硬上限又切掉了 100+。这是合并带口径与组内构成问题，不是年龄别表没接上；既有门禁不能事后改口径。
- **回放**：两臂 seed 1 各做 `worldctl replay --to 26280`，都从 tick 17,520 的保存重放最后 8,760 tick，`ticks_compared=8,760`、`first_divergence=null`；`small-10y` 终点 `4ebb00fc…`，`thousand-10y` 终点 `c6999b2f…`。这不是从创世重放 26,280 tick。
- **边界**：矩阵是 3 年、不是 10 年；臂名沿用 R71 目录命名（`small-10y` / `thousand-10y`），实际 tick 以 `matrix.json` 的 `target_ticks` 为准，不能与 R71 的十年读数逐位比较。旧快照若已存 R18 命理 `lifespan_days`，新代码不会重写它，仍按已存寿数读；新世界从 98 岁硬上限开始，没有 schema 迁移。“现实地球 / 奇幻世界”的按原型分流本批没做，命理模式只能由 Rust 构造器显式选择。
- **门禁**：见 `jobs/r73-real-age-mortality/verification.md`；全量 **207 段 / 4,163 passed / 9 ignored / 1 filtered** exit 0；六臂按新默认重钉后 `just test-population` **171.4 秒 exit 0**（`trade_off` 752/0/248，其余 1000/0/0；hash `2f635b64` / `451ccda4` / `7971228f` / `2ffa4fb1` / `1ab40180` / `263cd83d`）；clippy/fmt/check-* 与 144 格审计见验证文档。

### R74 E7a 22 段细年龄带与 85+ 拆分（r74-fine-age-bands，2026-12-01）

- **状态**：`passed`（只读投影；不改 `SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志、`WorldState`、`DeathCause`、`Life` 与 `AgingSystem`）。
- **问题**：R73 的 18 带把 `85+` 合成一格，得到 16 vs 26.32（0.608，0.347–0.987），按“六粗带全含 1”判 E7a D2。但该期望用含 90+ 的 85+ 加权率 143.306‰ 乘 183.64 人年，隐含假设 90+ 也有暴露；实际 16 个世界在 90–94、95–99、100+ 的暴露都是 0，8.47 个期望被摊给了不存在的 90+ 人口。用户裁决“接受，改吧，细节一些是吧”，要求改细带后重判。
- **做法**：`AGE_BAND_LABELS` 从 18 段改为 22 段：`0`、`1-4`、`5-9`、…、`80-84`、`85-89`、`90-94`、`95-99`、`100+`。`0` 是 `[0,1)`、`1-4` 是 `[1,5)`、其余 5 岁、`100+` 无上界；横截面、期间暴露、死因×年龄交叉三个数组同步从 18 维变 22 维，字段名不变。暴露按新上下界切带，0 岁只计 1 年，不再把 0 岁并进 5 年带稀释婴儿段。
- **证据**：R73 的 16 个 3 年世界只读重采，16/16 ok，`state_hash` 与 R73 `matrix.json` 逐位相同；合计 **24,530.66 暴露人年 / 234 出生 / 385 死亡 / 自然 114 / War 271 / Disease 4 / Fate 0 / 未知 0 / 缺年龄 0**。自然 CDR 4.64‰。22 段合计期望 **123.48**、SMR **0.923（95% 0.762–1.109）**。五个可判定细带（暴露 ≥100 人年且期望 ≥5）全部含 1：65–69 9 vs 7.98（1.128，0.515–2.141）、70–74 15 vs 13.58（1.105，0.618–1.822）、75–79 19 vs 24.66（0.770，0.464–1.203）、80–84 36 vs 43.31（0.831，0.582–1.151）、85–89 16 vs 17.85（0.896，0.512–1.456）。**E7a 按 R74 §4 预注册门禁升 D3**。
- **85+ 旧口径**：同一批数据用 R73 的 18 带加权率仍是 16 vs 26.32（0.608，0.347–0.987）；差别完全来自 90+ 零暴露，不是“换算法把失败改成通过”。R74 把 85+ 拆开后，实际有暴露的 85–89 用 97.225‰ 得 17.85，区间含 1。
- **缺口**：90–94、95–99、100+ 在本矩阵的暴露为 **0**，三段的 0 死亡不是“率匹配”，是**未观测**；98 岁硬上限仍在。E7a 的 D3 只覆盖有暴露的 0–89 岁，不声称 90+ 已校准；要补 90+ 需更长窗口或更大开局人口，属于后续批次。
- **回放**：两臂 seed 1 各做 `worldctl replay --to 26280`，都从 tick 17,520 重放最后 8,760 tick，`ticks_compared=8,760`、`first_divergence=null`；`small-10y` 终点 `4ebb00fc…`、`thousand-10y` 终点 `c6999b2f…`。不是从创世重放 26,280 tick。
- **门禁**：见 `jobs/r74-fine-age-bands/verification.md`；单测覆盖 22 标签、0/1/4/5/84/85/90/95/99/100 边界与 0–1/1–5/5–6 暴露拆分；全量测试、clippy/fmt、六臂与 144 格审计见验证文档。

### R75 E7e 健康账本、观察率与年龄别 CFR（r75-e7e-health-ledger，2026-12-01）

- **状态**：`passed`（只读投影；不改 `SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志、`WorldState`/`Health` 字段、`DeathCause`、`seir_system.rs` 的引入/传播/潜伏/传染/免疫/治疗/上限、`AgingSystem` 22 段死亡表）。
- **问题**：R65 已把默认疾病 CFR 换成 CDC 2016–17 五档年龄表，并把瑞士 MMR/NMR 量级写进常量与单测；但 `HealthView` 只有当前免疫/活跃病例与三类死亡计数，没有累计感染/康复/出生，也没有观察 CFR/MMR/NMR 和年龄别分母。E7e 因此一直停在 D2。
- **做法**：`HealthView` 追加 `infections`、`recoveries`、`seir_deaths`、`births`、`case_fatality_bp`、`maternal_mortality_per_100_000_x100`、`infant_mortality_per_1000_x100`、`pending_disease_deaths`、`age_bands`、`age_missing_infections`、`age_missing_deaths` 与 `open_cases`；新增 `HealthAgeBand` 五档。账本只扫一次 `folded_events()`，年龄优先读 `BirthRecord.birth_day`，缺台账回退 `Life.age_days`，两者都没有才记缺失；观察率全用 `u64` 整数乘除，无浮点。`open_cases` 是仍开着的 E+I 总数，包含已因非 SEIR 原因死亡、但 SEIR 尚未收口的人，账本闭合式用 `open_cases` 而不是 `active_cases`。
- **证据**：两臂 16 个**当前默认**十年世界（28/1000 人 × seed 1–8、87,600 tick）合计 **80,904.98 暴露人年 / 6,526 感染 / 6,384 康复 / 8 SEIR 病死 / 710 出生 / 8 已收口疾病死 / 2 婴儿死 / 0 孕产妇死**；结束时 `active_cases=125`、`open_cases=134`、`pending_disease_deaths=0`、`age_missing_*=0`，逐世界账本闭合。观察发病率 **80.660/1,000/年**（CDC 90.4303，−10.8%，过 ±15%），总 CFR **12 bp**（95% 5.278–24.156，含 CDC 13.083），NMR **2.810/1,000**（95% 0.316–10.170，含 UN IGME 2.4）；CDC 五档中只有 65+ 同时满足 `infections>=100` 与期望死亡 `>=5`：8/1,021 = **78 bp**（95% 33.738–154.399，含 CDC 90）。MMR 因孕产妇死亡为 0 记未观测；0–64 四档期望死亡 <5，只报告不判定。
- **判定**：按 R75 采数前固定的 §4 门禁，**E7e 升 D3**。D3 只覆盖合计发病率、总 CFR、NMR 与可判定的 65+ 档；0–64 四档、MMR、真实接触网络、无症状比例、治疗折减与外部引入率仍是 gap。整格 `S6-E7` 仍 D2（E7b–E7d 是作者规则），144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**，只有 `subcells` 的 E7a/E7e 为 D3。
- **回放**：两臂 seed 1 各做 `worldctl replay --to 87600`，都从 tick 78,840 的保存重放最后 8,760 tick，`first_divergence=null`；small 终点 `7259f21f…`、thousand 终点 `602ffffd…`，回放后账本字段与回放前逐位相同。不是从创世重放 87,600 tick。
- **边界**：`thousand-10y seed=8` 一次爆发占合计感染 37.8%、全部 125 个 active 病例；合计门禁过，但不能据此声称每个 seed 的发病率都稳定在 CDC 附近。实现阶段用 R71 旧默认十年世界做过临时字段核对（6,764 感染 / 5 SEIR 病死），只用于确认 `open_cases` 与分母语义，不作为最终 D3 证据。`matrix.json.ok=9` 是旧脚本用 `active_cases` 判定的残留，聚合脚本按 `health`/`period` 收满 16 行并逐行复核账本。
- **门禁**：见 `jobs/r75-e7e-health-ledger/verification.md`；`state_view::health` 8 passed / 0 failed / 366 filtered，clippy/fmt/check-generated 全 0，144 格审计 16 PASS / 0 FAIL，全量测试、六臂与 world-golden 见验证文档。

### R76 地形派生与运输阻力：S6-E1 / S7-E1 深化（r76-terrain，2026-12-01）

- **状态**：`passed`（D2 深化，不升 D3；不改 `SchemaVersion` 38、`GeneratorVersion` 4、`WorldState` 布局、快照/归档/命令日志格式）。
- **问题**：`Region{x,y}` 只是 5×5 抽象气候格，`Location` 没有高程/坡度，`logistics_system::route_hops` 与 `trade_system::hops_between` 对「翻 1,500 米」和「走平地」收同样跳数；`WorldState` 没有区域地形（`heightmap` 缺，`elevation_m` 只有一个行星最高点标量），R48 的 USLE `LS` 只能固定 0.3。
- **做法**：对 `geo.rs` 的 15 个气候参照城市各取中心 ±0.25° 的 5×5 网格（步长 0.125°），用 OpenTopoData v1 `srtm90m` 采样；雅库茨克、诺里尔斯克、伊卢利萨特 3 城 SRTM 无覆盖，改用 `aster30m`。每城 25 点、共 375 点、0 空值；p10/p50/p90 作低地/内陆/高地，`relief=p90−p10`，坡度是三分位组内 3×3 中心差分中位数。`terrain.rs` 写死 `TERRAIN_BY_CLIMATE`，`Region.y` 0/1/2+ 选低地/内陆/高地，未知气候码返回 `None` 由调用方降级 0。`extra_hops = min(2, |Δelevation|/250)`，logistics 加在曼哈顿后、`clamp(1,3)` 前，trade 加在曼哈顿后、按 `trade_max_extra_hops` 封顶前。`worldctl info.terrain` 输出每区 `climate_code/x/y/band/elevation_m/slope_bp/relief_m/reference_city/dataset`。
- **证据**：`verify-reference.mjs` 从 375 点复算 15 条剖面，`PASS profiles=15 samples=375 empty=0 lowland<=inland<=highland=15/15`。默认 7 区：丹佛 `continental_dry` 内陆 1,683 m、巴塞罗那 0 m、孟买 0 m、马瑙斯 8 m、达累斯萨拉姆 27 m、诺里尔斯克 18 m、伊卢利萨特 236 m。`continental_dry 6→tropical_savanna 4` 曼哈顿 1、extra 2，贸易跳数 2→4、logistics 2→3；另 3 条短路线也因丹佛高程多跳。新增 logistics 单测 `a_highland_destination_adds_a_hop_to_a_one_step_crossing`（同气候同曼哈顿 1，低地 route_hops=2、高地 312 m=3），新增 trade 高地测试证明同曼哈顿距离高地更贵。
- **真实世界**：8 个 28 人 + 8 个 1000 人世界各 8,760 tick，16/16 成功；合计 8,224 起始 beings / 8,253 alive / 8,284 being / 60 出生 / 31 死亡 / 64,903 events / 323,811,645 mutations；small 8 世界 224 alive / 1 死，thousand 8 世界 8,029 alive / 30 死。逐世界 `tick=8760`、`alive=being_count-deaths`、64 位 hash 全部校验。
- **回放**：两档 seed 1 从 tick 4,380 的保存 `replay --to 8,760`，`ticks_compared=4,380`、`first_divergence=null`；small `0e07be51…`、thousand `d5b841a5…`，终点 `dac8829d…` / `da43f6be…`。不是从创世重放 8,760 tick。
- **六臂**：地形改变贸易路线后，`trade_off`（无贸易）hash/计数逐位不变 `2f635b64…`、752 alive/248 deaths；其余五臂 1000 alive/0 deaths，但 hash 全换（`trade_on b74396c3…`、`movement_on 5225fe38…`、`world_live 0ddfcae1…`、`forage_only 9259f632…`、`nature_live dd9555d7…`）。`trade_on` 运量 37,351/33,476/3,875/802 → 37,805/33,347/4,458/810；粮食从雨林回摆草原（trade_on 雨林 site1 19,132→13,130、草原 site1 817→3,194；world_live 23,892→17,532、848→3,230；nature_live 39,586→35,415、3,487→6,842）。alive/births/deaths 与逐地点死亡未变，只重钉 hash、粮食、运输；band 宽度一条未改。
- **判定**：`S6-E1`/`S7-E1` 保持 **D2**。有 15 个真实参照城市的局部 DEM 统计、有区域高程/坡度与运输阻力，但没有世界真实经纬度、没有 heightmap/DEM 栅格、没有道路网络或真实路程时间；15 条剖面是参照城市中心 ±0.25° 的局部样本，不是气候带全域统计，也不是这个世界的地形测绘。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：见 `jobs/r76-terrain/verification.md` §7；全量 207 段 / 4,175 passed / 9 ignored / 1 filtered、六臂 295.1 秒 exit 0、world-golden 234 向量、144 格审计 16 PASS、clippy 0、fmt 0、`check-*` 与 kernel-vectors 均 0。

### R77 坡度接入 USLE：S6-E4 / S7-E4 深化（r77-slope-usle，2026-12-01）

- **状态**：`passed`（D2 深化，不升 D3；不改 `SchemaVersion` 38、`GeneratorVersion` 4、`WorldState` 布局、快照/归档/命令日志格式）。
- **问题**：R48 的 USLE 把 `LS` 固定 0.3，R76 已能给出每个区域的 `slope_bp`，但坡度只用于运输额外跳数；山区与平原的侵蚀、耕地地力仍一样，这是 R48、R76 与 `docs/15` 三处都写明的缺口。
- **做法**：`crates/world-hydro/src/soil.rs` 新增 `slope_length_factor_bp(slope_bp)`，按 `LS = (100/22.13)^0.5 · (65.41 sin²θ + 4.56 sinθ + 0.065)`、`sinθ = s/sqrt(1+s²)`、`s = slope_bp/10_000` 计算，坡长 `L=100 m`、指数 `m=0.5`、`LS` 夹到 `0…30_000`（0…3.0）。整数实现用 `i64::isqrt` 与 `i128` 中间量，不调 libm；根号内先乘 `1e6`、`sinθ` 用 `1e9` 定点，避免低坡度两次截断（第一版在 `ice_cap` 313 bp 得 5,759，浮点为 5,775，返工后 5,775）。`annual_loss_t_per_ha_x100_with_slope`、`fertility_after_erosion_bp_with_slope`、`farming_soil_bp_with_slope` 是带坡度路径，旧 `annual_loss_t_per_ha_x100` / `fertility_after_erosion_bp` / `farming_soil_bp` 保留固定 `LS=0.3` 作为兼容/诊断。`farming_system` 的田块收成改读 `farming_soil_bp_with_slope(climate, region_slope_bp(state, location))`，`worldctl info.soil` 每区域追加 `slope_bp` / `ls_bp` / `erosion_t_per_ha_x100` / `farming_soil_bp`。坡长、指数、上限写进契约与 CALIBRATION，明确是模型假设。
- **投影**：默认 seed 1 的 `info.soil` 七行 `slope_bp` 2–313、`ls_bp` 1,401–5,775、耕地地力 0–8,745 bp。与 R48 固定 `LS=0.3` 相比，除 `ice_cap`（313 bp、`LS` 0.5775、侵蚀 14→28，但地力仍 0）外，默认区域坡度都低于 4%、`LS` 都低于 0.3，侵蚀下降、地力上升：continental 342→246 / 4,966→4,975、mediterranean 2,817→1,418 / 8,493→8,745、monsoon 14,392→6,721 / 6,409→7,790、rainforest 14,357→7,418 / 5,346→6,387、savanna 2,380→1,294 / 5,714→5,845、tundra 67→45 / 2,996→2,997。`verify-slope-ls.mjs` 用独立浮点复算 7 行，`RESULT PASS rows=7 reference_profiles=15 max_ls_bp=30000`，`ls_bp` 差 0–1 bp、地力逐行相等。
- **真实世界**：16 个一年世界（28/1000 人 × seed 1–8）16/16 成功；合计 8,224 起始 / 8,253 alive / 8,284 being / 60 出生 / 31 死亡 / 64,903 events / 323,811,694 mutations / 187,534 归档条 / 17,387,252 字节；small 8 世界 224 alive / 1 死，thousand 8 世界 8,029 alive / 30 死。与 R76 对照，**alive / births / deaths / events 四项计数逐位相同，16/16 条 `state_hash` 全换**，`mutations` 多 49；`continental_dry` 在 4/8 个 small 与 4/8 个 thousand 世界不存在，所以对应土壤字段为 `null`（不是读取失败）；雨林区在同气候不同 `Region.y` 下出现 `ls_bp` 1,550 / 1,643、地力 6,387 / 6,321 两档，证明坡度不是只在一个 seed 上生效。最终 build 另重跑 small1 / thousand1，终点 `a5bd6bd8…` / `60b2767c…` 与矩阵一致；其余受影响区域只有 tundra 168 bp（侵蚀 76、地力 2,995 不变）与 ice_cap 313 bp（地力 0），不改变状态字节。
- **回放**：两档 seed 1 从 tick 4,380 的保存 `replay --to 8,760`，`ticks_compared=4,380`、`first_divergence=null`，均 exit 0；small 目标 `a5bd6bd8…`、thousand `60b2767c…`，回放后 scratch 终点 `02a4023c…` / `b9fe03d0…`。不是从创世重放 8,760 tick。
- **六臂**：改前 `just test-population` exit 101，7 个测试通过，唯一失败是 `the_market_only_arms_still_produce_their_recorded_hashes`，band 测试已过；重钉只换六条 hash 与粮食锚点，`tolerance`/band 一个数未改。重钉后 **163.7 秒 exit 0，8 passed**：`trade_off` 752/0/248 `b1e4a1b5…`、`trade_on` 1,000/0/0 `ffcc164d…`、`movement_on` 1,000/0/0 `f01e734f…`、`world_live` 1,000/0/0 `2ab7025c…`、`forage_only` 1,000/0/0 `a61ffddf…`、`nature_live` 1,000/0/0 `d11a9d9a…`。alive/births/deaths、逐地点死亡、transport 四项与 R76 逐位不变；粮食小幅上移（`trade_off` 雨林 site1 35,172→35,287 g、季风 site1 12,919→13,074 g，`trade_on` 雨林 site1 13,130→13,245 g）。
- **判定**：`S6-E4`/`S7-E4` 保持 **D2**。有 15 个气候码的土壤参照、R76 的 15 条现实参照坡度剖面、可复算的 USLE 与 16 个真实世界；但没有真实流域坡度分布、没有土壤质地/`K` 实测、没有多年侵蚀量/产量对照；坡长 100 m、`m=0.5`、`LS` 上限 3.0 都是模型假设，R76 的坡度是 15 个参照城市中心 ±0.25° 的局部 SRTM/ASTER 统计，不是这个世界的地形测绘。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：见 `jobs/r77-slope-usle/verification.md` §7；全量 **207 段 / 4,180 passed / 9 ignored / 1 filtered，exit 0**（复跑 `test-all-rerun.txt`；首跑 1 条 `process_tree` 启动顺序竞态由隔离与全量复跑排除），world-golden 234 向量 / 33 世界、clippy、`cargo fmt --all --check`、`check-*`、kernel-vectors 均 0，144 格审计 **16 PASS / 0 FAIL**。

### R78 表土存量与多年侵蚀—产量响应：S6-E4 / S7-E4 深化（r78-topsoil，2026-12-01）

- **状态**：`passed`（D2 深化，不升 D3；`WorldState` 末尾追加第 17 个字段 `soil`，`SchemaVersion` 38→39，旧 38 快照拒绝）。
- **问题**：R48 的 USLE 与 R77 的坡度路径只把侵蚀折进**当年**地力，侵蚀量不累积；一块地今年少收多少、明年仍按同一地力重算，没有“表土被冲走之后越来越薄”的世界状态。这是 R48、R77 与 `docs/15` 都写明的缺口。
- **做法**：`crates/world-sim/src/topsoil.rs` 新增 `SoilBook`/`SoilCell`，只登记被侵蚀过的区域，`topsoil_mm_x100` 以 0.01 mm 存厚度；缺省读 `INITIAL_TOPSOIL_MM_X100=30_000`（300.00 mm），回到初始值时删键。`world-hydro/src/soil.rs` 新增 `annual_topsoil_loss_mm_x100`（`loss_mm_x100 = A / 13`，容重 `BULK_DENSITY_X10=13` 即 1.3 t/m³，1 mm 表土 = 13 t/ha）、`cumulative_topsoil_loss_t_per_ha_x100`（由厚度反算 `(30_000−depth)×13`，不另存累计账）、`topsoil_depth_factor_bp`（≥200 mm 为 10,000；≤50 mm 为 0；中间 `(depth−5_000)×10_000/15_000`）与 `farming_soil_bp_with_slope_and_depth`（R77 地力 × 厚度因子 / 10_000）。`SoilSystem`（id **56**，`Stage::CommitFacts`，`Cadence::every(24)`）在本年最后一个日界运行（`day_index % days_per_year == days_per_year−1`），只处理至少一块 `ParcelKind::ARABLE` 的区域，年边界写一次 `SetSoilDepth`；不写事件、不抽随机数。`farming_system::farming_soil_bp_at` 把区域坡度与表土厚度一起送进收成，`worldctl info.soil` 每区域追加 `topsoil_mm_x100`/`topsoil_loss_t_per_ha_x100`/`topsoil_depth_factor_bp`。
- **为什么是年尾**：`advance_once` 在 tick `T` 跑完系统后才把状态推进到 `T+1`，若写成“下一年第一天”，8,760 tick 的存档要等到 tick 8,760 之后才结算第一年，终点反而不带损失。改在“本年最后一个日界”（首年 tick 8,736 / day 364）后，`--ticks 8760` 的存档已带第一年损失；这是 1 天分辨率内的模型选择，契约 §5 已写明。
- **投影**：28 人 seed 1 首年四个有耕地区域：`mediterranean 5` 29,891 / 累计 1,417 / 因子 10,000 / 地力 8,745；`tropical_monsoon 3` 29,483 / 6,721 / 10,000 / 7,790；`tropical_rainforest 1` 29,430 / 7,410 / 10,000 / 6,387；`tropical_savanna 4` 29,901 / 1,287 / 10,000 / 5,845。其余三区无耕地，仍是 30,000。首年四个区域都在 200 mm 以上，折产因子全 10,000，所以收成与 R77 逐位相同，变化只在表土状态、`state_hash` 与 4 条年末 `SetSoilDepth`。
- **真实世界**：28 人 seed 1 一年 8,760 tick `state_hash=8d7efe63…`、28 alive / 28 being、events 4,106、treasury 1,885、归档 6,211 条 / 572,582 B、payload 488,183、mutations 1,966,859（比 R77 多 369 = 365 条 `SetLastRun` + 4 条 `SetSoilDepth`）。同一世界从 5 年按 `43,800×4 + 35,040 + 8,760` 六段推进到 30 年（tick 262,800）：5 年 `aebf7dfa…`、10 年 `7e45a4b1…`、20 年 `1b17921c…`、25 年 `baefae8a…`、30 年 `a402574a…`；30 年终点 25 alive / 31 being、3 出生 / 6 死（全部自然）、treasury 465、events 4,113、归档 191,918 条 / 17,839,193 B、暴露 787.98 人年、CBR 3.80‰ / CDR 7.61‰。雨林 30 年厚度 **12,900**（129.00 mm）、累计损失 222,300（2,223.00 t/ha）、因子 **5,266**、地力 **3,363 bp**，与 `30,000−30×570=12,900`、`(12,900−5,000)×10,000/15,000=5,266`、`6,387×5,266/10,000=3,363` 逐位一致；季风 14,490 / 6,326 / 4,927，地中海 26,730 / 10,000 / 8,745，萨瓦纳 27,030 / 10,000 / 5,845。高耕作区地力降到初始的 52.7%（雨林）与 63.2%（季风），世界仍能推进、保存、回放；但 30 年只有 3 出生 / 6 死，**不能把人口差异单独归因于表土**，只能声明“产量响应已进入世界”。1000 人 schema 39 世界只跑 1,000 tick（`404e0131…`、1,001 alive / 1,001 being、0 死、events 3,931、treasury 2,976、归档 686 条 / 70,760 B），7 区表土仍 30,000、因子全 10,000，不能据此声明千人多年响应。
- **回放**：30 年世界 `replay --to 262800` exit 0，`ticks_compared=8,760`、`first_divergence=null`、终态 `state_hash=a402574a…` 与保存逐位相同。`baseline_tick=254,040`（gen 7）、`oldest_baseline_tick=219,000`（gen 6），只保留最近 3 代快照，**不是从创世重放 262,800 tick**；`final_hash=2e0a6f01…` 是重建归档边界后的 scratch 终值，不是分叉。
- **六臂**：改前 `just test-population` exit 101，7 passed / 1 failed，唯一失败是 hash；重钉只换六条 `state_hash`，alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项与 R77 逐位相同，`tolerance`/band 一个数未改。重钉后 **183.8 秒 exit 0，8 passed**：`trade_off` 752/0/248 `3a7f1112…`、`trade_on` 1,000/0/0 `7c8e960c…`、`movement_on` 1,000/0/0 `6b0d32f5…`、`world_live` 1,000/0/0 `a0110639…`、`forage_only` 1,000/0/0 `62942935…`、`nature_live` 1,000/0/0 `23efd61f…`。六臂 1,000 tick 只有 41 个世界日，没有跨年边界，所以没有表土损失与折产；哈希位移来自 schema 39 与 `SoilSystem` 的 `SetLastRun`。第一次复跑还暴露 `tests/population/tests/coverage.rs` 的核心系统表仍是 29 个 id，已把 56 登记进去（30 个）后重跑。
- **判定**：`S6-E4`/`S7-E4` 保持 **D2**。已有可复算的 USLE、坡度、每区表土厚度、真实一年与 30 年世界、回放；但没有真实土壤剖面、土壤质地/`K` 实测、多年侵蚀量/产量实测对照，300 mm 初始厚度、1.3 t/m³、200 mm 起折产、50 mm 归零都是模型假设，`P=1`、坡长 100 m、`m=0.5`、`LS` 上限 3.0 也未变。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：见 `jobs/r78-topsoil/verification.md` §7；`world-hydro` 24 passed、`world-sim` 1,031 passed、`applier_validation` 12 passed、clippy 0、`cargo fmt --all --check` 0，六臂 183.8 秒 exit 0，144 格审计 **16 PASS / 0 FAIL**；全量 `cargo test` **207 段 / 4,192 passed / 9 ignored / 1 filtered，exit 0**，`world-golden` 234 向量 / 33 世界、`kernel-vectors` 50 向量、`check-generated`/`check-repo-map`/`check-boundaries`/`check-assets` 均 0（`repo-map` 已由 52 个系统重生成到 53）。全量首跑 4,191 passed / 1 failed 是 `process-guard` 的 stdout 到达顺序竞态，已改为允许孙进程自述行先到再等 `SPAWNED`，复跑全绿。

### R79 水土保持 v1：改良度进 USLE 的 P 因子（r79-conservation，2026-12-02）

- **状态**：`passed`（D2 深化，不升 D3；不新增世界状态，`SchemaVersion` 仍 39、`GeneratorVersion` 4、快照/归档格式不变；复用 `Parcel.improved_bp`）。
- **问题**：R48/R77/R78 的 USLE 一直把 `P` 固定为 1，`Parcel.improved_bp`（“改良度，影响产量”）从 JOB-0102 起没有任何生产者或消费者；`docs/15` 的 `S6-E4`/`S7-E4` gap 明写“没有水土保持措施（P=1）”。但 `agriculture_system` 的容量不能按表土折减——那会与 `farming_system` 的田块产量双重打折，是设计上故意不做的。
- **做法**：`world-domain/src/command.rs` 新增 `COMMAND_KIND_IMPROVE_PARCEL="improve_parcel"`（19 字节 `[schema 1][parcel 16][improved_bp 2]`，大端），`COMMAND_KINDS` 5→6，`MAX_IMPROVED_BP=10_000`；越界/错长度 `MALFORMED_COMMAND`，未知地块 `UNKNOWN_PARCEL`。接受时写 `Mutation::ImproveParcel` + `command.accepted` + 5 字节 `parcel.improved`（`[schema][old u16][new u16]`，大端）。`world-hydro/src/soil.rs` 新增 `support_practice_factor_bp`（`P=10_000−improved/2`，0→1、5,000→0.75、10,000→0.50，夹到 0.5…1）、`annual_loss_t_per_ha_x100_with_slope_and_practice`、`fertility_after_erosion_bp_with_slope_and_practice`、`farming_soil_bp_with_slope_depth_and_practice`，旧函数保留 `practice=10_000` 兼容。`SoilSystem`（id 56）先按**耕地面积加权**求区域改良度再进 `P`；`farming_system::farming_soil_bp_at` 改收地块 id，读该地块自己的改良度；`worldctl info.soil` 追加 `arable_improved_bp`/`support_practice_bp`，命令入口加 `--parcel`/`--improved-bp`。`app-api` 的 `PlayerCommandRequest` 变大后把 `Command::PlayerInput.request` 装箱，修掉 `large_enum_variant`。
- **独立数学**：`verify-conservation.mjs` 不链接 Rust，P 映射/面积加权/USLE/表土/地力 **21/21 PASS**；雨林 `R(2,400)=13,294`、`A(P=1)=7,418`、`A(P=0.75)=5,563`、`A(P=0.50)=3,709`，`A/13` 得 570/285 个 0.01 mm。
- **真实世界**：默认 28 人 seed 1 一年 `8d7efe63…`（与 R78 逐位相同；28 alive / 28 being、events 4,106、treasury 1,885、归档 6,211 条 / 572,582 B、mutations 1,966,859，`info.soil` 七区 `arable_improved_bp=0` / `P=10,000`）。同 seed 改良世界在 tick 1 后对雨林两块耕地各发一次 `improve_parcel 10,000`：只改一块时区域加权 5,000 / `P=7,500` / 侵蚀 5,563 / 地力 6,666；两块都改后 10,000 / `P=5,000` / 侵蚀 3,709 / 地力 6,944。跑到 8,760：`state_hash=6068f47c…`、28 alive / 28 being、events 4,106、treasury 1,885、归档 6,215 条 / 573,022 B；雨林累计损失 3,705（默认 7,410）、表土 29,715（默认 29,430）、地力 6,944（默认 6,387），年损失正好减半。
- **回放**：`replay --to 8760` 从 tick 3（`0ab67b1a…`）重放 8,757 tick，`first_divergence=null`、终态 `6068f47c…` 与保存逐位相同；`final_hash=b61ae70f…` 是重建归档边界后的 scratch 终值，不是分叉；stderr 重建 6,215 条 durable events。
- **六臂**：`just test-population` **187.0 秒 exit 0 / 8 passed**，六条 hash 与 R78 **逐位相同**（`trade_off 3a7f1112…` 752/0/248，其余五臂 1,000/0/0）。1,000 tick 只有 41 个世界日、未跨年，且默认 `P=1`，hash 不动是预期，**不重钉 baseline**。
- **判定**：`S6-E4`/`S7-E4` 保持 **D2**。已有可复算的 `P` 因子、面积加权、真实一年、回放与六臂；但 `10,000→0.50` 是模型假设（接近 RUSLE 梯田/等高耕作量级），没有田间水土保持实测，也没有 `P<0.5` 档；不做梯田/等高耕作实体、造价/维护/报废、轮作/休耕/有机质、每地块独立表土厚度、真实土壤剖面与田间实测。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：见 `jobs/r79-conservation/verification.md` §7；全量 **207 段 / 4,202 passed / 9 ignored / 1 filtered，exit 0**，`cargo fmt --all --check` 0，clippy 0（`large_enum_variant` 已修），`world-golden` 234 向量 / 33 世界、`kernel-vectors` 4,086 B / 50 向量、`check-generated`/`check-repo-map`/`check-boundaries`/`check-assets` 均 0，144 格审计 **16 PASS / 0 FAIL**，分布 **D1 63 / D2 36 / D3 1 / N/A 44**。

### R80 E4 的 D3 可行性审计（r80-e4-d3-audit，2026-12-02）

- **状态**：`completed`（只读；零代码、零 schema、零存档变更，`S6-E4`/`S7-E4` 等级不变）。
- **问题**：R79 刚把 `Parcel.improved_bp` 接成 USLE 的 `P` 因子，`S6-E4`/`S7-E4` 是否可以从 D2 升 D3？`docs/18` 的 2026-11-29 首版审计只覆盖当时的 24 个 D2，E4 到 R48 才升 D2，未被审过。
- **结论**：**整格无 D3 路径，保持 D2**。① E4 是“地质/地貌”，`docs/13` 的 E4 行明确无板块、侵蚀形态、DEM 栅格、真实流域坡度；土壤侵蚀只是子机制，不能冒充整格。② `world-hydro/CALIBRATION.md` §8 已写明 `K`/`LS`/`P`/表土厚度全是参照或模型假设，没有真实土壤剖面、`K` 实测、DEM 坡度分布、多年侵蚀—产量对照。③ R79 的 `P=10_000−improved/2` 不看坡度/措施；与 USDA AH-537 表 13 的等高耕作 `P` 对照，在 1–2%、9–25% 系统偏低（侵蚀 −16.67% 到 −44.44%），默认 7 区中 6 区坡度 0.02–0.73% 落在表 13 的 1–25% 定义域外，唯一在域内的 `ice_cap` 是 3.13% 但 `farming_soil_bp=0`。
- **外部数据**：逐条筛过 USDA AH-537/703（参数表/平均值）、SoilErosionDB（站点尺度、无措施配对）、EUSEDcollab（集水区出口泥沙、登记/限制再分发）、Walnut Gulch（半干旱草地人工降雨）、巴西小区（单一 9% 坡度、无 P 处理），均不能映射到 15 个气候码 × 措施类型 × 坡度。
- **下一步**：若继续 E4，先拆 `E4a 土壤侵蚀/地力` 与 `E4b 地质/地貌`，或做 `P v2` 的 D2 深化（措施类型 + 坡度/土壤组），不能直接写 D3；R80 不建议先改代码，否则会把“缺数据”伪装成“已校准”。
- **证据**：`jobs/r80-e4-d3-audit/feasibility.md`、`source-audit.csv`、`compare-p-factor.mjs/.txt`；`docs/18` §6。
- **门禁**：只跑 144 格审计 **16 PASS / 0 FAIL**，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**；本批不改代码，不重跑 Rust 全量。

### R81 等高耕作 v1：`P` 因子的措施类型与坡度档（r81-contour，2026-12-02）

- **状态**：`passed`（D2 深化，不升 D3；`WorldState` 末尾追加 `parcel_practices`，`SchemaVersion` 39→40，旧 39 快照拒绝）。
- **问题**：R79 的 `P=10_000−improved/2` 不看坡度、不看措施类型，与 USDA AH-537 表 13 的等高耕作包络对不上；R80 判定 E4 整格无 D3 路径，但允许 `P v2` 做 D2 深化。
- **做法**：`crates/world-sim/src/practice.rs` 新增 `ParcelPractice`（`generic=0`、`contour=1`）与 `PracticeBook`（`BTreeMap<EntityId, ParcelPractice>`，只登记非 `generic`，缺省读 `generic`）；`WorldState` 末尾追加 `parcel_practices`。`world-hydro/src/soil.rs` 新增 `contour_p_bp`（表 13：1–2% 6,000、3–8% 5,000、9–12% 6,000、13–16% 7,000、17–20% 8,000、21–25% 9,000；`<1%`/`>25%` 返回 10,000）与 `support_practice_factor_bp_with_practice`：`Contour` 从 `P=1` 线性插到表值，**表外回退 `Generic`**（不是把改良判成无效）；`Generic` 与 R79 逐位相同。`SoilSystem` 按每块耕地自己的 practice + improved + 区域坡度算 `P`，再按 `area_bp` 加权；全 `Generic` 区域仍走旧的“先加权改良度再算 P”以避开整数除法差 1。`farming_system` 读该地块的 practice。新命令 `set_parcel_practice`（18 字节 `[schema][parcel 16][practice 1]`，`COMMAND_KINDS` 6→7）；解码只认布局，未知地块/越界 code 由模拟侧拒绝 `UNKNOWN_PARCEL`/`INVALID_PRACTICE`；接受写 `Mutation::SetParcelPractice`（序数 69）+ `command.accepted` + 3 字节 `parcel.practice_changed`。`worldctl info.soil` 追加 `arable_practice_bp`/`arable_contour_area_bp`；旧 `support_practice_bp` 保留并改为面积加权 `P`。
- **数学复算**：`jobs/r81-contour/verify-contour.mjs` 不链接 Rust，独立复算表 13 边界、插值、表外回退、`Generic` 等价与面积加权 **40/40 PASS**。
- **真实世界（默认）**：28 人 seed 1 一年 8,760 tick `state_hash=09b8f012…`；28 alive / 28 being、`event_count=4,106`、treasury 1,885、归档 6,211 条 / 572,582 B、mutations 1,966,859，与 R79 逐位相同；七区 `arable_practice_bp` 等于 R79 的 `support_practice_bp`（0 或 10,000），`arable_contour_area_bp` 全 0。与 R79 的差别只有 schema 40 的 `parcel_practices` 空表带来的 `state_hash`。
- **等高耕作世界**：默认 7 区中 6 区坡度 <1%，唯一在表 13 定义域的 `ice_cap` 3.13% 没有 ARABLE 地块（`arable_practice_bp=0`、侵蚀 0），所以**默认世界没有“有耕地且坡度 1–25%”的组合**。同 seed 雨林两块耕地（坡度 0.17%，表外）各发 `set_parcel_practice contour` + `improve_parcel 10,000` 后，`arable_contour_area_bp=10,000`、`arable_improved_bp=10,000`，`P=5,000` 来自表外回退 `Generic`；8,760 tick 后雨林侵蚀 7,418→3,709、累计损失 7,410→3,705、表土 29,430→29,715、地力 6,387→6,944，与 R79 的改良雨林逐位相同。这证明命令/状态/聚合/产量链是通的，但不是表 13 数值的实世界证据。
- **表值证据**：`soil_system::tests::contour_practice_is_weighted_per_parcel_not_after_averaging` 用 3% 坡度、2,500 面积 `Contour` 满改良（`P=5,000`）+ 7,500 面积 `Generic` 未改良（`P=10,000`），面积加权 `P=8,750`，`arable_contour_area_bp=2,500`；这是合成夹具，不是默认世界。表 13 的每个边界与插值由 `world-hydro` 单测和 `verify-contour.mjs` 双侧守住。
- **回放**：等高耕作世界 `replay --to 8760` 从 tick 5（`f11b5e5f…`）重放 8,755 tick，`first_divergence=null`，终态 `87055623…` 与保存逐位相同；`final_hash=314ae654…` 是重建归档边界后的 scratch 终值，不是分叉。
- **判定**：`S6-E4`/`S7-E4` 保持 **D2**。只完成 `Generic + Contour`，USDA 表 13 是参照不是实测，没有条带/梯田/土壤水文组/本地小区试验；默认世界没有表内可耕组合，表值只在合成夹具里出现。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：见 `jobs/r81-contour/verification.md` §6；全量 **207 段 / 4,210 passed / 0 failed / 9 ignored / 4 filtered，exit 0**（`model-client --test sidecar_spawn` 的 3 条子进程写盘被当前 Windows 执行环境拒绝，已单独列证据并 `--skip`，不计入 passed），`cargo fmt --all --check` 0、clippy 0，`world-golden` 234 向量 / 33 世界、`kernel-vectors` 4,086 B / 50 向量、`check-generated`/`check-repo-map`/`check-boundaries`/`check-assets` 均 0，144 格审计 **16 PASS / 0 FAIL**。

### R82 敏感度工具 v1：土壤侵蚀链的 OAT 与独立复算（r82-sensitivity，2026-12-02）

- **状态**：`passed`（横切验证/校准/不确定性工具，**不升 D 级**；不改 `WorldState`、`SchemaVersion` 40、快照、RNG、tick 或系统调度）。
- **问题**：`OPEN-49` 记录全仓没有参数敏感度扫描、误差传播链、置信区间与不确定度报表；R80/R81 刚给土壤链加了一层参照与模型假设，但没有工具回答“哪个因子最影响侵蚀、扰动 ±10% 会变多少”。
- **做法**：`crates/world-hydro/src/sensitivity.rs` 新增通用 OAT 引擎 `one_at_a_time` / `one_at_a_time_bounded`：每个参数单独乘 `(1 ± delta_bp/10_000)`，值夹在 `(min, max)`，未夹住时用中心弹性 `E_bp=(y_high−y_low)×50,000,000/(y_base×delta_bp)`；参数在某一侧被界夹住时用未夹住一侧的单边弹性 `E_bp=(y_base−y_low)×100,000,000/(y_base×delta_bp)`（上界夹住换 `y_high−y_base`），避免 `P=10,000` 的弹性被对称差分错误减半。`erosion_sensitivity` 固定 `R/K/LS/C/P` 五参数：`C=10,000−cover`，`P` 走 R81 的 `support_practice_factor_bp_with_practice`，输出年侵蚀 `A`、侵蚀后地力、耕地地力、表土年损失 `A/13`、到 200 mm / 50 mm 的 `ceil` 年数；表外气候返回 `None`。`soil.rs` 抽出 `annual_loss_from_factors` / `fertility_after_loss_bp`，旧包装改为调用它们，公式与旧路径逐位一致。`hydroctl sensitivity` 支持 `--climate/--slope-bp/--cover-bp/--practice/--improved-bp/--topsoil-mm-x100/--delta-bp` 与 `--format table|csv`；无参 `hydroctl` 仍打印 R3 暴雨与 R48 土壤表。
- **测试**：`world-hydro` lib **42 passed / 0 failed**（R81 为 29；新增 13 条），覆盖线性/乘法/饱和模型弹性、参数上界单边弹性、未定义比值、15 档 × 4 坡度 × 3 `P` 的旧路径逐位一致、`R/K/LS/C` 单位弹性、`P=5,000` 半侵蚀、冰盖地力 `None`、表土阈值 18/44 年、表外气候 `None`。
- **独立复算**：`jobs/r82-sensitivity/verify-sensitivity.mjs` 不链接 Rust，用 BigInt 复算 `A=R·K·LS·C·P/1e14`（`C/P` 先夹 0…10,000）、地力、表土年损失、阈值年数、双弹性（含界上单边），检查表头/每气候 5 参数/顺序/行数；对 `sensitivity-all.csv`（15 档 × 5 参数 = 75 行）与 `sensitivity-0/8/13.csv` 得 **`RESULT PASS checks=1142 failures=0 files=4`**。
- **读数**：默认 3% 坡、耕地覆盖、`generic` 时气候 0 `base_loss=26,503`、`fertility=4,500`、年表土损失 2,038（0.01 mm）、到 200 mm 5 年、到 50 mm 13 年；`P` 行基准 10,000，上侧被界夹住，单边弹性 ≈10,000（不是 5,000）。雨林 `climate=0`、坡度 17 bp、`generic`：`base_loss=7,418`、`fertility=6,387`、年表土损失 570、到 200 mm 18 年、到 50 mm 44 年；`R/K/LS/C` 侵蚀弹性 9,995–10,002，地力弹性约 −1,737。冰盖 `climate=13` 的地力弹性为 `None`。
- **判定**：`S6-E15`/`S7-E15` 仍 **D1**。OAT 只覆盖土壤侵蚀一条链，是局部单参数弹性，不是置信区间、先验、蒙特卡洛或全局方差分解；`R/K/LS/C/P` 仍是 §8 的参照/模型假设，敏感度不能把假设变成实测；表土阈值年数是按当前年侵蚀量线性外推的算术，不是世界预测。144 格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：`cargo fmt --all --check` 0、`cargo clippy --workspace --all-targets --jobs 1 -- -D warnings` 0、`world-golden` 234 向量 / 33 世界、`kernel-vectors` 4,086 B / 50 向量、`check-generated`/`check-repo-map`/`check-boundaries`/`check-assets` 均 0、144 格审计 **16 PASS / 0 FAIL**；`just test-population` 六条 hash 与 R81 逐位相同（本批不改世界，不重钉基线）。全量见 `jobs/r82-sensitivity/verification.md` §5。

### R83 水文链敏感度 v1：同一 OAT 引擎的第二条链（r83-hydrology-sensitivity，2026-12-02）

- **状态**：`passed`（横切验证/校准/不确定性工具，**不升 D 级**；不改 `WorldState`、`SchemaVersion` 40、快照、RNG、tick 或系统调度）。
- **问题**：R82 的 OAT 只覆盖土壤侵蚀链 `R/K/LS/C/P`；`OPEN-49` 要求验证同一引擎在另一条链上也能复算，而不是把“一个链条的工具”当成 E15 完成。
- **做法**：在 `crates/world-hydro/src/sensitivity.rs` 追加 `HydrologySensitivityInput` / `HydrologySensitivityRow` / `HydrologySensitivityReport` 与 `hydrology_sensitivity`，固定五参数 `rain, coefficient, capacity, initial, et`，复用 `one_at_a_time_bounded`；`hydrology_outputs` 用 R3/R4 的整数日账（`runoff=floor(rain×coefficient/1e6)`、入渗、蒸散、深层下渗、土壤末值）与 `Millilitres::from_depth_and_area` + `Grid::cell_area()` + `Grid::CELLS` 算 `runoff_ml`，不写第二份面积常数。参数界 `rain/coefficient/et=(0,1_000_000)`、`capacity=(1,1_000_000)`、`initial=(0,capacity)`；`initial×11>capacity×9` 返回 `None`。`hydroctl hydrology-sensitivity` 支持五项输入、`--delta-bp` 与 `--format table|csv`；table 按 `|runoff_elasticity_bp|` 降序，CSV 固定 20 列。
- **测试**：`world-hydro` lib **49 passed / 0 failed**（R82 为 42；新增 7 条），覆盖默认点与 `storm::run_design_storm` 的 `runoff_um/runoff_ml/soil_end/deep` 逐位一致、`rain/coefficient` 单位弹性、`initial` 正/`et` 负、默认 `capacity` 结构性 `None`、溢流时 `capacity` 对 `soil_end` 弹性 10,000 bp、过湿基准 `None`、`delta_bp=0` 全 `None`、3 组参数与 `Basin::apply_day` + `route_subcatchments` 小矩阵逐位一致。
- **独立复算**：`jobs/r83-hydrology-sensitivity/verify-hydrology.mjs` 不链接 Rust，用 BigInt 复算日账、`runoff_ml=runoff_um×10,000×1,000`、界上扰动与两条弹性；对 `hydrology-default.csv`、`hydrology-wet.csv`、`hydrology-dry.csv`、`hydrology-boundary.csv` 得 **`RESULT PASS checks=284 failures=0 files=4`**。
- **读数**：默认 80 mm / 0.735 / 150 mm / 60 mm / 5 mm：`base_runoff_um=58,800`、`base_runoff_ml=588,000,000,000`（588,000 m³）、`base_soil_end_um=76,200`、`base_deep_percolation_um=0`；`rain` 与 `coefficient` 的产流弹性均 10,000 bp，`initial` 对 `soil_end` +7,874 bp、`et` −656 bp；`capacity` 在默认点桶未溢流，对产流与土壤末值均 `None`（结构性 0）。溢流点（200 mm 雨、100 mm 容量、80 mm 前期含水、3 mm 蒸散）：`runoff=147,000 µm`（1,470,000 m³）、`soil_end=100,000`、`deep=30,000`，`capacity` 对 `soil_end` 弹性 10,000 bp。小雨点（10 mm 雨）`runoff=7,350 µm`、`soil_end=57,650`，`rain` 对土壤末值 +459 bp；零值边界全部产流/土壤为 0、弹性全 `None`。
- **判定**：`S6-E15`/`S7-E15` 仍 **D1**。OAT 只覆盖均匀 1,000 格日账，不是完整供水网、水库调度、取水许可、需求覆盖、跨子流域汇流、河道峰值或年际气候序列；它是局部单参数弹性，不是置信区间、先验、蒙特卡洛或全局方差分解；五个参数仍是设计默认/模型参数，`runoff_ml` 不是供水保证。144 格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：`cargo fmt --all --check` 0、`cargo check --workspace --all-targets --jobs 1` 0、`cargo clippy --workspace --all-targets --jobs 1 -- -D warnings` 0；全量 **207 段 / 4,230 passed / 0 failed / 9 ignored / 4 filtered**、`world-golden` 234 向量 / 33 世界、`kernel-vectors` 4,086 B / 50 向量、`check-*` 全 0、144 格审计 **16 PASS / 0 FAIL**；`just test-population` **426.4 秒 exit 0 / 8 passed**，六条 `state_hash` 与 R82 逐位相同（本批不改世界）。见 `jobs/r83-hydrology-sensitivity/verification.md`。


### R84 生态生产者链敏感度 v1：同一 OAT 引擎的第三条链（r84-ecology-sensitivity，2026-12-02）

- **状态**：`passed`（横切验证/校准/不确定性工具，**不升 D 级**；不改 `WorldState`、`SchemaVersion` 40、快照、RNG、tick 或系统调度）。
- **问题**：R82/R83 只覆盖土壤侵蚀与水文两条链；R48/R49 的生态模型有 `producer_capacity` / `growth_grams` / `succession_coefficient_bp` 等纯函数，但没有可复算的敏感度入口。`OPEN-49` 要求继续接生态/人口/政治链，而不是把两条链的工具当成 E15 完成。
- **做法**：新增 `crates/world-sim/src/nature/ecology_sensitivity.rs`，复用 `world_hydro::sensitivity::one_at_a_time_bounded`，固定五参数 `food_capacity, output, maturity, growth, standing_crop`；模型顺序与 `nature::ecology` 一致：`base_capacity=food×2`、`after_output=floor(base_capacity×output/10,000)`、`coefficient=2,000+8,000×maturity/10,000`、`capacity=floor(after_output×coefficient/10,000)`、`growth` 走 `growth_grams` 的剩余空间比例、至少 1 克、钳到 `headroom`。新增独立 bin `crates/world-sim/src/bin/ecoctl.rs`：`ecoctl ecology-sensitivity` 支持五项输入、`--delta-bp` 与 `--format table|csv`；table 按 `|growth_elasticity_bp|` 降序，CSV 固定 19 列。**不并进 `worldctl` 的 JSON 命令面**，避免改 R31–R83 的 CLI 契约。
- **测试**：`world-sim` lib **1,052 passed / 0 failed**（R83 为 1,041；新增 11 条），覆盖默认点与 `ecology::producer_capacity` + `growth_grams` 逐位一致、`food_capacity`/`output` 的单位承载弹性与双倍增长弹性、`maturity=10,000` 的单边弹性（承载 8,000 / 增长 16,000，不是 4,000/8,000）、`growth` 只动增长、`standing_crop` 负增长弹性、退化点、饱和点、零值边界、`delta=0`、3 组参数矩阵与输入夹取。
- **独立复算**：`jobs/r84-ecology-sensitivity/verify-ecology.mjs` 不链接 Rust，用 BigInt 复算承载、增长（含至少 1 克下限与钳制）、界上扰动与两条弹性；对 `ecology-default.csv`、`ecology-degraded.csv`、`ecology-saturated.csv`、`ecology-barren.csv` 得 **`RESULT PASS checks=456 failures=0 files=4`**。
- **读数**：默认 500 g / 10,000 bp / 10,000 bp / 2,000 bp / 500 g：`base_capacity_g=1,000`、`base_growth_g=100`；`food_capacity` 与 `output` 的承载弹性 10,000 bp、增长弹性 20,000 bp；`maturity` 单边承载 8,000 bp、增长 16,000 bp（低值 9,000 → 承载 920 g、增长 84 g，高值被 10,000 夹住）；`growth` 增长弹性 10,000 bp、承载 `None`；`standing_crop` 增长弹性 −10,000 bp、承载 `None`。退化点（`output=6,000`、`maturity=7,000`、`standing=300`）`base_capacity_g=456`、`base_growth_g=31`；饱和点（`standing=1,000`）增长 0、增长弹性全 `None`；零值边界（`food_capacity=0`）承载/增长全 0、弹性全 `None`。
- **判定**：`S6-E15`/`S7-E15` 仍 **D1**。这条链只覆盖**生产者承载与日增长**，不含消费者、捕食、繁殖、三龄级老化、灾害、物种分化或迁移；OAT 是基准点附近的局部单参数弹性，不是置信区间、先验、蒙特卡洛或全局方差分解；`growth_g` 是一天的生产者增量，不是净初级生产力、总生物量或食物供给保证。144 格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- **门禁**：`cargo fmt --all --check` 0、`cargo check --workspace --all-targets --jobs 1` 0、`cargo clippy --workspace --all-targets --jobs 1 -- -D warnings` 0；全量 **208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**、`world-golden` 234 向量 / 33 世界、`kernel-vectors` 4,086 B / 50 向量、`check-*` 全 0、144 格审计 **16 PASS / 0 FAIL**；`just test-population` **414.4 秒 exit 0 / 8 passed**（wall 412.8 s），六条 `state_hash` 与 R83 逐位相同（本批不改世界）。见 `jobs/r84-ecology-sensitivity/verification.md`。


## 8. 执行文档要改什么（结论）

> 2026-11-25 补记：本节 6 条已在 R0（JOB-0123）执行完毕，保留为改动清单与核对表，不是待办。执行规范本身见 `docs/14-execution-spec-v2.md`。

1. **`docs/03-implementation-plan.md` 停止追加**：它已是一份 122 个 job 的流水账，继续追加会把“历史”和“计划”混在一起。新计划进本文件与 `docs/14`。
2. **`docs/06-feature-matrix.md` 保留 CAP 账，增加第二本账的入口**：CAP 回答“能力有没有”，设计矩阵回答“机制/数据/校准/回放是否成立”。两者不互相替代。
3. **`docs/09-open-decisions.md` 增加核心重写决策门**：水的具体面积、取水 cap 的性质、空间映射、provenance 粒度、S0–S2 深度、D3 对 SEEDED 的适用。
4. **`docs/12-material-world-design.md` 不追改，只加注记**：其中“电网/管网明确不做”与 M5 冲突，R6 反转；历史设计保留，避免把旧结论伪装成新结论。
5. **`AGENTS.md` 必须修 §0**：它现在写“蓝图阶段、仓库中尚无可运行代码”，与 47 个系统、3,670 个测试的事实相反。这是最危险的一条过期信息。
6. **`README.md` 顶部加设计基线入口**：读者第一眼要知道“当前设计基线是哪一份、执行计划在哪”。

## 9. 不许声称的事

- 不许说“144 格已经跑通”：当前整格 D3 只有 `S6-E3`，子格 `S6-E7a`/`S6-E7e` 是 D3、`S6-E7` 整格仍是 D2；其余世界层格是 D2，63 格仍是 D1（其中宇宙层 64 格里 57 格 D1），44 格 N/A。也不许把某个 D2 格说成“已校准”——D3 必须有真实数据或明确参照、校准记录与回放；`S6-E7a` 的 D3 只覆盖 0–89 岁有暴露部分。
- 不许把 Python P0.4 的 0.735、80 mm、5 个居民、25 块地当成本仓结果。
- 不许把 `docs/12` 的“管网明确不做”当成当前口径；R6 之前可以说“尚未做”，不能说“决定不做”。
- 不许把 facts-only 的政治/文化/军事系统说成 D2；它们目前最多 D1+。
- 不许把 R8 的 90 天库容说成实测：它是按取水许可推的业务约束。
- 不许把 R9 的七种作物单产、`food_capacity_of` 系数与 3.5×10⁹ 承载量说成 REAL：它们是**量级参照（设计默认）**，没有具体数据集版本，只能判 D1/D2。
- 不许把 R11a 的数据回读说成 D3：它只证明 0.735 来自 Alptal 48 年数据，不证明 80 mm 暴雨或 10 km² 流域。
- 不许把 R11b 的日雨参数说成 D3：它只把「年均总量 + 湿润日频率」对齐到 Alptal，当时的均匀 1..21 mm 模型覆盖不了真实 P99 59.9 mm / 最大 160.4 mm 的尾部，也没有湿干持续性；D 级仍是 D2。
- 不许把 R11c1 的 Markov 链说成 D3：它只把平均连旱 / 平均湿段 / 湿日比例对齐到 Alptal，常数转移概率接不住真实 36 天最大连旱，也还没有极端尾与季节分布；D 级仍是 D2。
- 不许把 R11c3 的连旱尾说成 D3：36 天尾、逐月季节与经验强度都有实测派生与 24 万天测试，但没有逐日回放；26–35 天 0‰ 是样本经验值，块首 `dry_run=1` 会截断跨块干段；取水许可 / 流域面积 / 需求仍是设计默认或业务约束。D 级仍是 D2。
- 不许把 R12 的瑞士 2024 粗率说成 D3：它只有一国一年的粗出生率、粗死亡率与出生时预期寿命均值；没有分年龄生育率、真实生命表、家庭户与迁移，`70–98` 均匀分布只把均值对齐 84。**8,640 tick 跑完也不等于人口率校准通过**：R13 完整档案确认一年 5 个死亡**全部**是既有探险死、人口率死亡为 0，但 5/28 远高于粗死亡期望 0.224；不能把总死亡当人口率死亡。
- 不许把 R13 的 one-shot 24.47 秒说成“默认年已经全面通过”：R14 已让 12×720 分块与 one-shot 得到同一 `state_hash` 与档案（OPEN-43 修复），但探险死亡仍是 5/28（OPEN-44）、debug 8,640 未跑、分块 replay 只覆盖最后 720 tick 逐 tick；不能写“8,640 tick 全部逐 tick 通过”。
- 不许把 R14 的分块一致说成“默认年完全稳定”：它只证明同一 seed 的同一段历史不因保存/归档边界而改变；5/28 探险死亡仍是现实粗死亡期望 0.224 的二十多倍，`history` 镜像也没有长期容量上限。R15 已关闭自动下探并改用年龄别表，但一年 0 死/两年 3 个寿终仍不是 D3，也不能说“人口率校准通过”。
- 不许把 R15 的一年 0 死说成“死亡逻辑没跑”或“默认世界不会死人”：28 人小样本的年龄别期望本来就低；第二年已实测 3 条 actor 46 的寿终。也不许反过来说“R15 证明了真实生命表”——它只有分年龄全因死亡年率，没有分年龄生育、婴儿/孕产妇死亡、显式死因码和多年回放，D 级仍是 D2。
- 不许把 R16 的 1 字节原因码说成“疾病/意外分类已完成”：它只记录生产通道（Hunger/OldAge/Natural/War/Exploration），`Disease` 仍是预留；不改变 `being.died` 的 12 字节，也不把 `seir.died` 并入。R16 第二年 3 条同 tick `OldAge` 是初始高龄者寿命被夹到 `lifespan-1` 的边界效应，R17 已用 98 岁硬上限消除；R17 第二年 1 条 `Natural` 也不是一年的完整死因分布。
- 不许把 R18 的命理寿元说成 D3：命基公式、喜忌、大运顺逆与事件权重都是作者设定（SEEDED），没有真实寿命数据或典籍校准；出生投影是世界历反推，不是真实出生时刻；没有真实星历、经纬度与真太阳时（性别已由 R19 补上）。`CAP-050` / `S6-E7` 仍 D2，`CAP-073` 仍部分。
- 不许把 R19 的出生台账说成“现实出生登记”：出生时刻仍是 `fate-world-projection` 民用投影，没有真太阳时/经纬度/真实星历；性别规则是典籍方向 + 作者量化，没有现实出生性别比校准；`ancestral_virtue` 没有典籍数值公式。
- 不许把开局既有居民说成“没有父母”或“没有四柱”：`father/mother=None` 只表示父母没有进入本世界人口表；他们的出生发生在本世界纪元之前，四柱仍由出生时刻完整排定。也不许把祖德未知说成“没有祖德”——记录 0 是未知中性，不是古籍或现实统计值。
- 不许把 R19 的默认年 0 出生说成“新生闭环没跑”：28 人、9‰/年的期望本来就低；闭环由 `a_birth_carries_a_birth_record_with_both_parents` 与高出生率夹具证明，但默认人口繁衍仍未实测。
- 不许把 R19 的 `day_index + slot` 配对说成已定算法：它是临时确定性规则，没有得到家庭/婚姻/意愿模型；R21 只把 `BirthRecord` 接进 `being_list` 与 Studio 的只读出生列，不等于家庭/婚姻/继承已建，也不等于 `census` 有了出生台账。
- 不许把 R20 的 `--region` 说成“真实城市/地区选择”：它只按引擎生成的 `Region.name` 过滤，没有独立 `City` 实体、行政区划、经纬度或真实地名映射；`Location` 不能直接冒充“宿州”。
- 不许把 R20 的 1000 人一年 997 alive 说成“1000 人规模已经能繁荣”：它只证明能开盘、能 tick、有出生/死亡；1000 人超过默认 14 个地点的现实承载，12 死与 9 出生是这一组参数的读数，不是调参结论。
- 不许把 R20 的 `--beings N` 说成“用户能选命”：用户只选人数与 Region；年龄、性别、出生时刻与四柱仍由引擎自动生成，本批不接收外部八字清单，也不逐人挑命。
- 不许说“98 岁是人均寿命”：98 只是生理硬上限；R18 的命基均值锚在 R17 的 period e0=84.07 附近，但具体分布由命盘决定。
- 不许把 R26/R27 的家庭 v1 说成“家庭法已完成”：R26 只有户号、成立 tick 与成员表（含死者）；R27 只有同地点贪心婚姻、丧偶收口、同户孤儿监护与“第一非空层独占”的无遗嘱继承；没有户主/住址、离婚/再婚/收养/遗嘱/遗产税、迁出/分家/合并，婚姻不是意愿模型，`heirs` 不是中国/瑞士继承法校准。`[2,2,3,2,1,3,2,4,2,1]` 是作者设定/SEEDED，不是住户调查校准。D 级仍是 D2。
- 不许把 R28 的 `City` 说成“真实城市/行政区”：它只是区域内的地点集合，没有边界、政府、财政、人口普查、建城/拆城/迁城与真实经纬度；15 个现实参照城市只是气候带类比标签，不是世界坐标、不是全球城市抽样，也不能用来做现实城市统计。`S6-E1`/`S7-E1` 的 D2 覆盖城市层级与 R76 的气候参照地形剖面（每区高程/坡度、运输额外跳），但 `heightmap`/真实 DEM、世界经纬度与真实路程仍是缺口；不能把 15 个参照城市的局部 SRTM/ASTER 统计说成“这个世界的地形测绘”。
- 不许把 R29 的 `Health` 说成“完整健康系统”：它只存免疫到期日。没有 `health` 标量、慢性病、伤残、营养/心理状态、医院/医生实体、药品、疫苗、隔离、多种疾病并行或接触网络；医疗容量只是按 `food_capacity` 推出的 1–5 个治疗位，不是真实床位/医护。`CFR=[10,2,5,15,60]` bp、MMR 5/100000、NMR 2.4/1000 都是公开参照附近的 D2 参数，不是年龄别真实校准；28 人默认年没有病例，孕产妇/婴儿死亡只由诊断夹具证明，不能说“默认世界跑通了这些路径”。
- 不许把 R18 首版六臂 census 的 161 条 `Fate` 写成“命限已过所以正常”：那暴露的是命基均值 62 岁与开局年龄金字塔 65–84 岁的结构性冲突；锚点改到 84 后同一六臂五臂降到 12 条，记录在 `jobs/r18-fate-lifespan/verification.md`，不是放宽断言。
- 不许说“365 天历的所有季节/季界消费点都已统一”：`customs_system` 仍 90 天窗口、`underworld::season_of` 仍 91 天除、`is_season_start` 仍按 `days_per_year/4` 的整数边界，与 `economy::season_of` 的 floor 在 365 天边界可差一天；这是 R18 已记录的残差，不能当成“日历全部改完”。
- 不许把 R13 的 `MAX_SPECIES_IN_WORLD=128` 说成真实生物多样性或性能主因：它是运行期名册守卫；只加上限的 one-shot 对照是 97.35 秒，提速来自会话日裁剪。
- 不许把 R59 的 Studio 命令日志说成“OPEN-48 已完全解决”：它只让 `advance_world` 在保存成功后写同一份 `commands.wcin`；R62 补了分段与顺序、R63 补了原裁决、R67 补了身份与提交者审计，但仍不是网络多租户。也不许把 28 人 tick 0→2 的 `studio-host.exe` 证据说成 1000 人或长跑场景已覆盖。
- 不许把 R60 说成“跨进程命令完全幂等”：它只做到“打开时注入日志、同一个 `command_id` 再来返回 `DUPLICATE_COMMAND` 且不二次落地”；R63 已补原裁决，R67 已补提交者审计，但 `CommandEnvelope` 仍不含用户身份。
- 不许把 R61 说成“命令日志可修复”或“坏日志可以安全打开”：它只做只读诊断，`truncated`/`invalid` 仍会被 `worldctl command` 与 Studio 拒绝；R62 之后日志可以分段，R63 已能持久化原裁决，R67 已能按世界用户认证，但仍没有日志修复工具。
- 不许把 R67 说成“生产级多租户安全”：它只有本机 `access/users.json` 与 BLAKE3 摘要，没有 OAuth/SSO/网络认证、中心化用户库、token 轮换/吊销/过期、每用户配额或审计导出 UI；能改世界目录的人本来就能改 `users.json`。也不许把用户身份说成已进入世界状态或 `command.accepted` 事件——审计是 `inputs/commands.actors` 旁证。R68 只补了审计写失败时当前会话的回滚，不改变这些边界。
- 不许把 R63 的重复 id 语义说成“命令没生效”：重开世界后同 id 返回原 `ACCEPTED`、`commands_applied=0`，但 CLI 仍会推进请求的 `ticks`；这与 R60 的 `DUPLICATE_COMMAND` 不同，是 R63 的显式语义变化。
- 不许把 R64 的 131/256 说成“出生性别比已按真实登记校准”：它是十八字混合桶的作者规则，256 桶 51.17% 男；R66 v3 的 68 个出生 34 男 / 34 女只是描述统计，不能证明下一年仍 105:100。
- 不许把 R65 的 CDC 表说成“完整感染病死率”：CDC 2016–17 的分母是“有症状病例”，模拟把一次感染当有症状病例，是上界口径；治疗折减 40%、孕产妇年龄倍数、婴儿日风险折算仍是作者规则。
- 不许把 R66 的 16 个世界说成“人口率 D3 或 8 seed × 10 年”：它只跑 28 人 × 3 年 + 1000 人 × 1 年，合计 8,672 人年；CBR 7.841‰ 与瑞士 8.7‰ 接近但 67 个出生的抽样波动约 ±2.4‰，CDR 11.07‰ 高于 7.93‰，不是校准通过。
- 不许把 R69 的 `demography` 横截面说成“人年表”或“CDR 已校准”：它数的是终点状态里的存活者与死者，`dead` 不是期间死亡人数除以人年；94 条 Fate / 95 条 75+ 只解释死因与年龄位置，不改变 `S6-E7a`/`S6-E7e` 的 D2 等级，也不替代 8 seed × 10 年或真实生命表。
- 不许把 R70 的 `period` 说成“D3 或真实生命表”：它只把 R66 的粗略分母换成出生/死亡 tick 的暴露人年，窗口仍是 0..当前 tick；出生 tick 全部来自 `being.born` 或 `BirthRecord.birth_day`（`birth_tick_inferred=0`），年龄带死亡率仍是作者规则下的期间读数，不做 8 seed × 10 年、分年龄生育率或生命表对照。
- 不许把 R73 的默认年龄别表说成“E7a 已升 D3”：R73 当时用 18 带 `85+` 合并口径，16 vs 26.32（0.608，0.347–0.987），按当时六粗带门禁仍 D2；R74 已把 18 带拆成 22 段并重判。
- 不许把 R74 的 E7a D3 说成“90+ 已校准”：D3 只覆盖有暴露的 0–89 岁；90–94、95–99、100+ 在 16 个 3 年世界的暴露都是 0，是未观测，不是通过。也不许把 R74 说成“换算法把 R73 的失败改成通过”：85+ 旧口径的 26.32 期望里有 8.47 个落在 90+，而世界没有 90+ 暴露；85–89 单独用 97.225‰ 得 17.85，区间含 1。90+ 仍需更长窗口或更大开局人口。
- 不许把 R77 的坡度/USLE 说成 D3 或“真实流域侵蚀”：`slope_bp` 来自 R76 的 15 个气候参照城市 ±0.25° 局部 SRTM/ASTER 统计，不是本世界 DEM；坡长 100 m、`m=0.5`、`LS` 上限 3.0 是模型假设，`P=1` 没有水土保持，侵蚀只折当年地力、没有表土存量；`S6-E4`/`S7-E4` 仍是 D2。
- 不许把 R82 的 OAT 说成“E15 升 D2/D3”或“误差传播已完成”：它只对土壤侵蚀链的 `R/K/LS/C/P` 做 ±10% 单参数局部扰动，不是置信区间、先验、蒙特卡洛或全局方差分解；`R/K/LS/C/P` 仍是参照/模型假设，表土阈值年数是线性外推的算术，不是世界预测。`S6-E15`/`S7-E15` 仍 D1。
- 不许把 R83 的水文链 OAT 说成“第二条链已校准”或“E15 完成”：它只对均匀 1,000 格日账的 `rain/coefficient/capacity/initial/et` 做 ±10% 局部扰动，不是完整供水网、水库调度、需求覆盖、跨子流域汇流、河道峰值或年际气候序列；默认点 `capacity` 对产流/土壤末值是结构性 `None`（桶未溢流），不能读成“容量不重要”；`runoff_ml` 不是供水保证。`S6-E15`/`S7-E15` 仍 D1。
- 不许把 R84 的生态生产者链 OAT 说成“生态链已校准”或“E15 完成”：它只覆盖 `food_capacity/output/maturity/growth/standing_crop` 的生产者承载与日增长，不含消费者、捕食、繁殖、三龄级老化、灾害、物种分化或迁移；`growth_g` 不是净初级生产力、总生物量或食物供给保证；`maturity=10,000` 与 `output=10,000` 的高扰动是单边弹性，不能读成对称的 4,000/8,000。`S6-E15`/`S7-E15` 仍 D1。
- 不许在没有跑命令的情况下写“测试通过”；每次引用必须带命令、退出码、日期。

## 10. 风险与回滚

| 风险 | 触发信号 | 回滚/缓解 |
|---|---|---|
| 水文整数化后与 Python 浮点结果差太多 | 80 mm 产流偏差 > 1% | 保留 Python 结果作参照，Rust 侧用显式舍入并记录偏差；不追平浮点 |
| provenance 让快照膨胀 | 快照增量 > 预算 10% | 改为逐数据集 provenance，逐值只在 REAL 数据表保留 |
| schema 22 迁移破坏旧档 | 旧快照无法拒绝/误读 | 按既有规矩拒绝旧版本，不写迁移器；保留上一代快照 |
| 1,000 智能体性能不达标 | 单 tick P99 超预算 | 保留 100 智能体档，报告 backpressure；不跳 tick |
| S0–S2 变成全 N 体泥潭 | 星系目录 2 周无出口 | 缩到“目录 + 统计代理”，矩阵标 D1，不冒充 D2 |
| 1:1 食物重标后旧读数不可比 | 六臂 alive 1,783–2,751，旧基线 600–1,005 | R10 已重钉；跨批读数只与 R10 之后比，不把旧区间当回归判据 |
| R11b 改默认日雨会重钉水 / 粮读数 | 旧默认年雨 2,618.875 mm vs Alptal 2,297.73 mm（+14.0%）；真正差在湿润日频率与强度 | R11b 已按「年均总量 + 湿润日频率」重标；六臂计数未动、粮食与哈希移动，band 未改 |
| R11c1 换 Markov 链会再换同 seed 天气 | 六条 `state_hash` 全换；计数 / 粮食 / 运输理论不变 | 先跑 48,000 天统计测试，再重测六臂；只重钉哈希，band 不动；若计数移动，停在 band 前查模型 |
| R11c2 加月度季节与经验强度会再换天气 | 逐月湿日必须贴近 Alptal；六条哈希再换；水账签名可能移动 | 先跑 240,000 天季节测试与 48,000 天持续测试，再重测六臂；哈希只重钉，计数若移动先查 band，不放宽 |
| R11c3 加长旱尾会触发 36 天干段 | 24 万天最大连旱必须落在 30–36；1,000 tick 六臂可能完全碰不到 | 先跑 240,000 天持续测试与风险表校验；六臂逐位比较，未移动就明写“未触发”，不伪造影响 |
| R12 把出生改成现实率后六臂出生归零 | 42 天 1,000 人出生期望约 1，六臂 births 0；旧基线靠 4/地点/天 | 已整体重钉六臂，并写明出生带失去 movement/forage 分辨力；出生率由 `demography_calibration.rs` 守住；不把六臂 births 0 说成“生育坏了” |
| R12 的 8,640 tick 超 60 秒 | release 91.85 秒、debug 400.45 秒；species 18→1,458 | R13 已把 one-shot release 压到 24.47 秒（另一轮 29.14）；主因是 `advance` 只在调用结束裁剪日志，不是物种；不能把本次提速写成分块也通过 |
| R13 分块保存改变人口 | 12×720 tick 为 8 alive / 20 死，one-shot 为 24 alive / 5 死；死亡全 `system:33` | R14 已用归档折叠镜像修复：两者 24 alive、`d3be17a4…`、档案 `mismatches=0`；OPEN-43 关闭。仍不能声称默认年完全稳定（OPEN-44 未决） |
| R14 归档镜像内存随档案增长 | 多默认年长跑 RSS 持续上涨 | 镜像保留全部 durable 历史；R14 只记录，不冒充有界。下一批评估容量/前缀索引或持久化账本 |
| R15 默认年 5 死全是地下城 | 5 条 `being.died` 全 actor 33；`write_delves` 直接取 `lowest_living` | R15 关闭默认自动下探，改用年龄别表；一年 0 死、第二年 3 条 actor 46 寿终。OPEN-44 的“自动下探”部分关闭，R16 再补显式原因码；疾病/意外概率仍 OPEN |
| R15 关闭自动下探让地下城玩法在默认世界不可达 | 默认世界 0 条 `dungeon_discovered` / `dungeon_delved` | 这是有意的安全默认；需要地下城时用 `with_automatic_expeditions(true)` 或未来显式世界规则/命令，不把“关闭”说成“删除” |
| R15 年龄别表在 28 人小样本里一年 0 死 | 截面像“没有死亡逻辑” | R16 第二年实测 3 条寿终 actor 46；R17 改为 98 硬上限后第二年 1 条 `Natural` actor 46；验收看 actor/年龄与跨年，不为了“看见死亡”抬高死亡率 |
| R17 寿数硬上限让默认 28 人多年 0 死 | 截面像“死亡逻辑没跑” | 98 岁前由年龄别表抽 `Natural`，28 人一年期望本来就低；不把 0 死当缺陷，也不抬死亡率换可见死亡 |
| R17 初始 `lifespan_days` 全变，哈希必移 | 六臂/默认年 `state_hash` 与 R16 不一致 | 只重钉实测值，不放宽 band；R17 六臂计数逐位不变，只换六条哈希 |
| R15 年龄金字塔改变出生期望 | 育龄 8/12→7/12，默认年出生 0–1 | 明确记录为开局结构变化；不接受时只回滚 `STARTING_AGE_YEARS` 与 `draw_starting_age`，保留关闭下探与年龄表 |
| R15 时仍无显式死因码 | `being.died` payload 12 字节，actor 是唯一通道 | R16 已补独立 1B `being.death_cause`，`being.died` 仍 12B；疾病/意外概率通道仍 OPEN，不冒充“死因分类已完成” |
| 分块 replay 只覆盖最后一段 | `ticks_compared=720` 而非 8,640 | 保存哈希仍逐代校验；若要求全程逐 tick，需要让 `replay_to` 在保存边界重建归档，单独立项 |

## 11. 接手检查单

1. 先读本文件 §0、§4、§7。
2. 再读 `docs/14` 的对象与门禁。
3. 找到当前 R 批次对应的 `jobs/<批次名>/contract.md`；没有契约不开工。
4. 确认本批拥有的路径；与其他 job 重叠就停。
5. 先写能区分正确/错误的测试，再改实现。
6. 跑契约里的命令，把命令、退出码、日期写进 `verification.md`。
7. 更新本文件的 R 状态与设计格证据；不要在 `docs/03` 追加。
