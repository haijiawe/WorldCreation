# 13. 世界引擎核心重写：设计基线、映射与批次

> 状态：执行中（R0、R1 已收口；下一步 R2，2026-11-25）
> 权威：本文件定义“为什么改、改哪些、按什么顺序改”；`docs/14-execution-spec-v2.md` 定义“每批怎么验收”；`docs/03-implementation-plan.md` 只保留 JOB-0000–0122 的交付历史，不再追加。
> 设计来源：`docs/design/world-engine-20261124/`（2026-11-24 设计包，只读参照）。

## 0. 一页结论

设计包不是“又一个版本的世界引擎”，而是一把验收尺。它把“世界引擎”拆成 8 个尺度 × 18 个系统 = 144 格，要求每格说清状态、参数、边界、验收与失败模式，并把证据分成 D1（最小设计）/D2（详细设计）/D3（代码 + 真实数据 + 校准 + 回放）。按这把尺，现有仓库的强项在运行时、账本、快照/回放与回归测试；缺的是物理层、真实数据口径、语义回放和逐格证据。

因此核心重写不是推倒 48 个系统，而是按 R0–R7 补四类地基：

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

## 3. 现有仓库基线（重写起点）

以下为仓库内可核对的事实，来自 `README.md`、`HANDOVER.md`、`docs/02`、`docs/05`、`docs/10` 与 `crates/`：

- `crates/` 下 14 个 crate：`world-domain`、`world-gen`、`world-sim`、`world-ai`、`world-store`、`app-api`、`studio` 等；`world-domain` 无 IO、无网络、无 UI、无 Tokio/Tauri/DB 依赖。
- 48 个出货系统；九 stage（ValidateInputs → … → SnapshotBoundary）；`SystemMetaDescriptor` 已有 reads/writes/cadence/parallel_safe。
- 固定 tick；`Cadence` 已有多速率（按 tick 间隔）；并行只改计算方式，不改提交顺序。
- 复式账本：货物、钱、生物量、地块/建筑/田块/畜群/载具/矿脉；`SchemaVersion` 23（R2/R4/R5a 依次升档）。
- 快照：postcard 位置编码、内容哈希、原子保存、回放；事件 `EventEnvelope` 已有 `caused_by`（Event/Command/Proposal）与 `place`。
- 生成：L0–L6、11 个世界原型、1–64 个恒星系 × 0–12 颗行星、三级 LOD；`WorldOutput` 记 `generator_version` / `seed` / `dataset_version`。
- 测试：最近一次全量记录为 189 段 / 3,670 个测试通过（JOB-0120，见 `HANDOVER.md` §4）；本轮未重跑。
- CAP：95 条，5 条已交付 / 85 条部分交付 / 7 条未交付；122 个 job 目录。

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
| WorldState | `crates/world-sim/src/state.rs` 12 字段（9 基础段 + `material` + `rules` + `world_ruleset`） | 有，单写者 |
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
| E1 空间 | `Region{x,y}`、`Location`、地块 | S5–S7 | D1+ | 无经纬度/高程/GIS；距离是曼哈顿；无流域边界 |
| E2 物质/能量 | 26 种货物、质量账、配方 | S6–S7 | D2* | 无能量/功率流；水、热、燃料未作为守恒量 |
| E3 气候/海洋/水文 | 15 个气候码、季节产量、天气 | S5–S7 | D1 | **无流域、土壤水、产流、河道、峰值、用水许可** |
| E4 地质/地貌 | 矿脉、矿床、地形由气候间接表达 | S4–S6 | D1+ | 无板块、侵蚀、土壤类型、数字高程 |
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
- **校准**：Alptal/Erlenbach 1978–2025 中位产流系数 0.735；只有这个数有实测出处，土壤容量、河道宽度、坡度、Manning n 都是设计默认值，必须标注。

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

> **批次索引**：R0（§7）→ R1（§7.1）→ R2（本节）→ R3 → R4 → R5 → R6 → R7。R1 因为要单独讲 provenance 与单位，写在 §7.1 而不是 §7 里，编号没有断。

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

**审计表落地情况**：144 格已按 §5.1 的 15 列产出并通过 15 项校验（表头逐字一致、`cell_id` 全覆盖、证据指针 379 处全部存在、五个证据列无空格子）。分布 **D1 84 / D2 16 / D3 0 / N/A 44**。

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
- **落地情况（2026-11-26）**：25 条测试全过，水账误差 **0 µm**；80 mm × 10 km² 产出 **588,000 m³**（= 800,000 × 0.735），报表舍入量 0 mL；6 小时峰值 68.06 m³/s、正常水深 2,741 mm。校准账：**实测 1 条**（`ALPTAL_RUNOFF_PPM`，来源 EnviDat `10.16904/envidat.380`，48 年年径流系数中位数）、**设计默认 11 条**、**本仓选择 4 条**。判定 **D2，不是 D3**——0.735 是年尺度值，外推到单场 80 mm 暴雨属于外推。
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

**生境斑块的判定：不做，不升 `SchemaVersion` 25（2026-11-27）。** 分析见 [`jobs/r7a2-habitat-patch/design.md`](../jobs/r7a2-habitat-patch/design.md)。四条依据都经 lead 核实：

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
| 3 | 「只有一个死亡写者」的旧说法已作废 | **已修**。四处生产路径都能杀 being，SEIR 加第五种不需要新通道 |

**R7a 的 D 级天花板是 D2，除非前提 1 被真满足。** `docs/09` OPEN-38 说的是「只有指明真实参照并留下校准记录时才可以升 D3」；仓内现在没有任何流行病学参数，也没有任何生态丰度的真实观测，所以现在只能做 D2。这与 `docs/hydro` 的处境一样：有代码、有参数、有失败路径、有测试，但没有实测数据回填。

**顺带修正的三处错文档**（已改）：`state.rs:681`、`applier.rs:1868`、`nature_life_system.rs:39` 都写着「只有 `NeedsSystem` 能杀死一个 being」。实测生产代码有**四处**：需要（饥饿）、`aging_system.rs:125`（寿终）、`war_system.rs:339`（战死）、`exploration_system.rs:335`（探险）。SEIR 要加第五种死法，照这四处的样子发同一条 `Mutation::SetBeingAlive` 即可，不需要新通道。

## 8. 执行文档要改什么（结论）

> 2026-11-25 补记：本节 6 条已在 R0（JOB-0123）执行完毕，保留为改动清单与核对表，不是待办。执行规范本身见 `docs/14-execution-spec-v2.md`。

1. **`docs/03-implementation-plan.md` 停止追加**：它已是一份 122 个 job 的流水账，继续追加会把“历史”和“计划”混在一起。新计划进本文件与 `docs/14`。
2. **`docs/06-feature-matrix.md` 保留 CAP 账，增加第二本账的入口**：CAP 回答“能力有没有”，设计矩阵回答“机制/数据/校准/回放是否成立”。两者不互相替代。
3. **`docs/09-open-decisions.md` 增加核心重写决策门**：水的具体面积、取水 cap 的性质、空间映射、provenance 粒度、S0–S2 深度、D3 对 SEEDED 的适用。
4. **`docs/12-material-world-design.md` 不追改，只加注记**：其中“电网/管网明确不做”与 M5 冲突，R6 反转；历史设计保留，避免把旧结论伪装成新结论。
5. **`AGENTS.md` 必须修 §0**：它现在写“蓝图阶段、仓库中尚无可运行代码”，与 47 个系统、3,670 个测试的事实相反。这是最危险的一条过期信息。
6. **`README.md` 顶部加设计基线入口**：读者第一眼要知道“当前设计基线是哪一份、执行计划在哪”。

## 9. 不许声称的事

- 不许说“144 格已经跑通”“D3 已经有 N 格”——按本文件口径，当前 D3 = 0。
- 不许把 Python P0.4 的 0.735、80 mm、5 个居民、25 块地当成本仓结果。
- 不许把 `docs/12` 的“管网明确不做”当成当前口径；R6 之前可以说“尚未做”，不能说“决定不做”。
- 不许把 facts-only 的政治/文化/军事系统说成 D2；它们目前最多 D1+。
- 不许在没有跑命令的情况下写“测试通过”；每次引用必须带命令、退出码、日期。

## 10. 风险与回滚

| 风险 | 触发信号 | 回滚/缓解 |
|---|---|---|
| 水文整数化后与 Python 浮点结果差太多 | 80 mm 产流偏差 > 1% | 保留 Python 结果作参照，Rust 侧用显式舍入并记录偏差；不追平浮点 |
| provenance 让快照膨胀 | 快照增量 > 预算 10% | 改为逐数据集 provenance，逐值只在 REAL 数据表保留 |
| schema 22 迁移破坏旧档 | 旧快照无法拒绝/误读 | 按既有规矩拒绝旧版本，不写迁移器；保留上一代快照 |
| 1,000 智能体性能不达标 | 单 tick P99 超预算 | 保留 100 智能体档，报告 backpressure；不跳 tick |
| S0–S2 变成全 N 体泥潭 | 星系目录 2 周无出口 | 缩到“目录 + 统计代理”，矩阵标 D1，不冒充 D2 |

## 11. 接手检查单

1. 先读本文件 §0、§4、§7。
2. 再读 `docs/14` 的对象与门禁。
3. 找到当前 R 批次对应的 `jobs/<JOB-ID>/contract.md`；没有契约不开工。
4. 确认本批拥有的路径；与其他 job 重叠就停。
5. 先写能区分正确/错误的测试，再改实现。
6. 跑契约里的命令，把命令、退出码、日期写进 `verification.md`。
7. 更新本文件的 R 状态与设计格证据；不要在 `docs/03` 追加。
