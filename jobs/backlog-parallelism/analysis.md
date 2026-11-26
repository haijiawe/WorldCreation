# 剩余待办的并行可行性分析

> 只读分析。基线 `docs/11-open-work.md`（988 行，2026-11-27 R5b 收口后）。
> 分析期间 `r8-water-storage` 正在改 `crates/world-sim/src/water.rs`、`state.rs`、`world-domain/src/version.rs`、`world-store/src/snapshot.rs`（`SchemaVersion` 24 → 25），本文件未触碰这些路径。
> 本文件不改任何 `crates/**`、`tests/**`、`docs/**`、`apps/**`、`services/**`、`Cargo.toml`、`justfile`；未运行 `cargo` / `just` / 任何测试。

## 0. 结论摘要

1. **「不碰 schema」不等于「可以并行」，但这个新约束比 `docs/11:155` 写的还宽一层。** 六臂读数漂移只是后果之一；真正的公共写点是三个：`tests/population/baseline.json`、`tests/world-golden` 的 33 个世界金样、`packages/contracts/src/generated/**`（任何 DTO 变更都要跑 `just generate`）。
2. **`docs/11:175` 那条「同 crate 会被 cargo 锁互相等」写得偏窄。** 实测判据是 **target 目录**，不是 crate：根 workspace 里 22 个成员共用一个 target dir（`Cargo.toml:3-29`），`app-api` 与 `fate-engine` 不同 crate 也一样排队。真正能同时跑的是**不同的 target dir / 不同的工具链**（Rust 一路、pnpm 一路、pytest 一路、`apps/studio/src-tauri` 与 `tests/population` 各自独立）。
3. **`crates/app-api` 是唯一的结构性瓶颈**：12 件接线里至少 8 件落在它身上，而它又依赖几乎全部上游 crate（`crates/app-api/Cargo.toml`）。这一波只能给它**一路**，其余并行必须在 Rust 之外。
4. **发现 7 条过期待办**（详见 §6），其中 4 条是「`docs/11` §3.2/`docs/06` 说没做、其实 JOB-0062/0063 已交付」，2 条是数值债已标定，1 条是钱包。
5. **下一波建议三路并行 + 一路串行**（§7）：Rust 读模型一路、纯前端一路、纯 Python 一路；`baseline.json` / 金样 / schema 相关的全部留在串行队。

## 1. 判据：什么叫「改模拟行为」

本文件统一用这条判据，不用标题猜：

| 判据 | 取证方式 |
| --- | --- |
| **会改模拟行为** | 改动会让 `blake3(postcard(WorldState))` 变（`crates/world-sim/src/projection.rs:163-176`），或让某系统在每个 tick 写出的 `Mutation` 序列变 |
| **不会改模拟行为** | 只读 `WorldState` / 事件日志，不产生 `Mutation`；或落在 `WorldState` 之外（`narrative.sqlite`、`agent.sqlite`、训练日志、内容包文件、门禁脚本） |

两条支撑事实：

- `state_hash` 是**整份 `WorldState` 的 postcard 摘要**，不是计数器摘要。所以「只加一个字段但不读它」也会让六个 `state_hash` 全换——`docs/11:67`（G2 加归档水位）与 `docs/11:369`（内容包搬进状态）都记着这个代价。
- `Narrative.events` 在 `WorldState` 里（`crates/world-sim/src/state.rs:955-957`），所以**任何多发或改发一条事件**的系统改动都会动 `state_hash`，哪怕计数器一位不变。
- 反过来，六臂门禁里 `state_hash` **不是硬门禁**（`tests/population/src/lib.rs:29` 明写「deliberately not a hard gate」），`baseline.json` 里它只当 provenance（`tests/population/tests/baseline.rs:106-111`）。**这是隐患**：哈希漂移不会变红，只有计数器越 band 才红——所以「改行为」的判据必须是代码读出来的，不能靠门禁替我们发现。

## 2. 逐项分类

### 2.1 §3.2 后端写完没人调用（12 件）

出处 `docs/11-open-work.md:74-93`。

| # | 待办 | 写作用域 | 改模拟行为 | 需大模型 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 1 | 政治 28/29/30 缺活世界渲染证据、载荷上限、缓存 | `crates/app-api/src/views/politics.rs`、`layer_view.rs` | 不会 | 不需要 | `views/politics.rs` 已存在且只读事件账本；`layer_view.rs:17-23` 明写「不重实现折叠」 |
| 2 | 军事 31/32 同上 | `crates/app-api/src/views/military.rs` | 不会 | 不需要 | 同上；`views/military.rs:283` 已有唯一一处缓存 |
| 3 | 探索 33/34 同上 | `crates/app-api/src/views/exploration.rs` | 不会 | 不需要 | 同上 |
| 4 | 舞台 35/36 同上 | `crates/app-api/src/views/stage.rs` | 不会 | 不需要 | 同上 |
| 5 | 工业 37 同上 | `crates/app-api/src/views/industry.rs` | 不会 | 不需要 | 同上；`views/industry.rs:62,92` 已读 `efficiency_bp` 的**装饰值**，读它不改它 |
| 6 | 宗教/习俗/体育（25/26/27）Studio 看不见 | `crates/app-api/src/views/{religion,customs,sports}.rs`（新建）、`layer_view.rs:53,73` | 不会 | 不需要 | 事实已有且有成体系测试：`crates/world-sim/src/religion.rs`、`customs.rs`、`sports.rs`，`crates/world-sim/tests/{religion,customs,sports}.rs`；`crates/app-api` 只有 `history.rs` 提到这三个词，**零读模型** |
| 7 | 玄学 `CultivationState`/`KarmaLedger`/`Chronicle` 无 system 读、无 serde | `crates/fate-engine/src/mystic/**` | 不会 | 不需要 | 结构体在 `mystic/cultivation.rs:367`、`karma.rs:128`、`history.rs:200`；`mystic` 下 `Serialize` **零命中**；`fate-engine` 只依赖 `world-domain`（`crates/fate-engine/Cargo.toml`），不在 tick 路径上，所以加 serde 不可能动 `state_hash` |
| 8 | agentfield 只有 13 条集成测试消费，且与 `cognition::decide_intent_with` 可能给出不同答案 | `crates/world-sim/src/agentfield/**`、`cognition.rs` | **会** | 不需要 | `crates/world-sim/src/lib.rs:39` 已导出；`agentfield/choice.rs:9-15` 自述「没有 rng 参数」是**与旧引擎的有意分歧**。要让它成为裁决路径，就得改 `cognition::decide_intent`（`cognition.rs:425,489,624`）→ 每个人的意图换算法 → 六臂全动 |
| 9 | agent-runtime 宿主 IPC + `agent.sqlite` 归属 | — | — | — | **已交付**：`docs/11:88` 自己写了 JOB-0061/0067/0074 落地；`apps/studio/src-tauri/src/lib.rs` 有 45 条 `#[tauri::command]`。见 §6 |
| 10 | 满意度 `POST/GET /v1/satisfaction` | `crates/app-api/src/`（新模块）、`apps/studio/src-tauri/src/lib.rs` | 不会 | 不需要 | 纯逻辑在 `crates/agent-runtime/src/satisfaction.rs:1-24`（io-free、时间与存储都是参数）；`crates/app-api` 里 `satisfaction` **全仓零命中**。它写的是用户反馈，不进 `WorldState` |
| 11 | 成长日志「app-api 侧没有任何代码」 | — | — | — | **过期**：`crates/app-api/src/growth.rs`（609 行）+ 宿主 `growth_export`（`lib.rs:221`），JOB-0063 交付 |
| 12 | 物化桥没从 `worldctl` 收口进 `app-api` | — | — | — | **过期**：`crates/app-api/src/materialise.rs` + `crates/app-api/src/lib.rs:80`，JOB-0062 交付 |
| 13 | 模型下载：sidecar 不发现已下载文件、无更新清单、无自动更新 | `crates/app-api/src/model/download.rs`、`crates/model-client/src/sidecar.rs` | 不会 | 不需要 | 下载本体已有调用方（`model/download.rs:1-23`，JOB-0055）。「不发现已下载文件」这半句**存疑**：`sidecar.rs:149-156` 的 `discover` 已分三层，第三层就是 `discover_data_dir`。真正没做的是**更新清单与自动更新**——`crates/model-client/src` 里 `update_manifest`/`channel` 零命中 |
| 14 | 叙事：散文 UI 无入口、`narrative.sqlite` 只增不删 | `crates/world-store/src/narrative.rs`、`apps/studio/src-tauri/src/lib.rs` | 不会 | 不需要 | **前半句过期、后半句属实**。UI 已有：`apps/studio/src/narrative/NarrativePanel.tsx`（530 行，含编年史分组）+ `chronicle.ts` + 两份测试，并挂在 `apps/studio/src/pages/WorldPage.tsx:534`；宿主命令 `narrative_query` 在 `apps/studio/src-tauri/src/lib.rs:1340`，读口 `crates/app-api/src/narrative.rs:340`。**只删不增仍属实**：`crates/world-store/src/narrative.rs` 里 `delete|prune|vacuum|retention` **零命中**，`NarrativeStore`（`:160`）只有 `open`(`:180`)/`append`(`:231`)。**关键**：散文不在 `WorldState` 里，剪枝不可能动 `state_hash` |

> 注意第 6 条：`LayerKind::NAMES` 现在是 `[&'static str; 6]`（`layer_view.rs:73`）。加宗教/习俗/体育如果不是「加层」而是「加视图」，就只动 `views/`；如果加成第 7–9 层，会连带 `packages/contracts` 再生成与前端 `STATE_LAYERS`（`docs/11:768-770` 记过「每加一层的固定成本」）。**建议按加视图做，不按加层做。**

### 2.2 §3.4 算法与内容深度（7 件）

出处 `docs/11-open-work.md:109-117`。

| # | 待办 | 写作用域 | 改模拟行为 | 需大模型 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 1 | 卦表是否等于传世文王序（只抽查 6 卦）；梅花「无时刻」路径与旧引擎有意分歧；无均时差、无真实农历表；紫微是代理值且精度未对照 | `crates/fate-engine/**` | 不会 | 不需要 | `fate-engine` 只依赖 `world-domain`+`serde`+`thiserror`；`app-api` 单向依赖它做命盘导出（`crates/app-api/Cargo.toml` 注释「fate-engine stays IO-free and clock-free」）。它**不在任何 tick 路径上** |
| 2 | 发明不改任何产量：`efficiency_bp` 是装饰值 | `crates/world-sim/src/systems/production_system.rs`、`world-sim/src/industry/**` | **会** | 不需要 | `production_system.rs` 里 `efficiency_bp` **零命中**（全仓 26 处命中只在 `app-api/views/industry.rs` 与测试里读）。让它进产量 = 直接改六臂 `grain` |
| 3 | 经济没有钱包 | — | — | — | **过期**：`Economy.purses` 存在（`crates/world-domain/src/version.rs:75`「`8` — CAP-044: `Economy` gained `purses`」），且已进读模型（`crates/app-api/tests/state_view.rs:407-422`）。§3.4 后半句「没有价格指数」仍成立，但那是**读模型**缺口，归 §3.2 |
| 4 | 灾害只算常量不杀人 | `crates/world-sim/src/nature/environment.rs`、`systems/nature_world_system.rs` | **会** | 不需要 | `nature/environment.rs` 里 `SetBeingAlive|alive.*false` **零命中**；真让人死等于新增死亡通路 → 六臂 `deaths` 直接动 |
| 5 | 训练侧没有真训练器（`eval` 占位、`progress` 不测量、fixture 全是构造数据） | `services/training/**` | 不会 | **需要**（真训练要模型/GPU） | 纯 Python，`just test-python`（`justfile:133-134`）自成一树。真训练器部分卡环境，见 §5 |
| 6 | 内容包只证「文件=清单」，不做数据自洽与分布验收；物种目录规模不足 | `crates/app-api/src/content/verify.rs`、`crates/world-content/**`、`assets/content/**` | **分两半**：只加校验=不会；改物种数量=**会** | 不需要 | 校验器是只读的（`verify.rs` 硬钉 `content_hash`/`total_bytes`/`listed_files`）。但**改内容包字节会换掉所有世界的 `content_hash` 与 `state_hash`**（`docs/11:366-370`） |
| 7 | 卡片不能删除（`delete_character_card` 全仓不存在） | `crates/app-api/src/export/cards/**`、`apps/studio/src/**` | 不会 | 不需要 | `delete_character_card|DeleteCharacterCard` **全仓零命中**。卡片在 `<worlds>/cards`，不在 `WorldState` |
| 8 | `import_world_card` 有实现但未注册 | — | — | — | **过期**：已注册为宿主命令，`apps/studio/src-tauri/src/lib.rs:2205-2222`（JOB-0062） |

### 2.3 §3.5 零代码 / 零调用 CAP（8 件）

出处 `docs/11-open-work.md:119-130`。

| # | CAP | 写作用域 | 改模拟行为 | 需大模型 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 1 | CAP-007 世界树、平行世界/人生分叉 | `crates/world-sim/src/state.rs` + 新存储 | **会**（且要升 schema） | 不需要 | `fork|parent_world|parallel_world` 在 `crates/world-sim/src` **零命中**。真要做得往 `WorldState` 里加父子节点，`state_hash` 必换 |
| 2 | CAP-019 世界名称/物种描述的 AI 增强 | `crates/world-gen/src/naming.rs`、`crates/app-api/src/ai/**` | **会** | **需要** | 现有命名是纯确定性音节（`naming.rs:14`「`rules/naming.json` — per-channel syllable」）。让 AI 参与就要走 proposal 落地，名字进状态 → `content_hash`/`state_hash` 都动 |
| 3 | CAP-045 节庆经济效果 | `crates/world-sim/src/systems/culture_system.rs`、`consumption_system.rs`、`market_system.rs` | **会** | 不需要 | 节庆**已存在**：`culture.rs:53` `EVENT_KIND_FESTIVAL`、`culture.rs:595` `struct Festival`（只有 `festival_id/index/year/attendance/day` 五个字段）、`culture_system.rs:87` `FESTIVAL_GLOW_DAYS`、`:191` `write_festivals`。但 `consumption_system.rs` 里 `festival` **零命中** → 节庆只影响文化创作概率，不影响经济。见 §6 |
| 4 | CAP-048 聚落实体：场所、物资、个体、器物履历 | `crates/world-sim/src/material.rs`、`app-api/src/state_view/material.rs` | **会**（新状态） | 不需要 | `Parcel`（`material.rs:238`）与 `Structure`（`:265`）已有；缺的是「场所」与「履历」。履历还卡在 `docs/11:746` 的读模型缺「实体选中态」 |
| 5 | CAP-098 AI 世界生成工具（schema 提案、预览、确认后创建） | `crates/world-ai/**`、`crates/app-api/src/ai/**`、`apps/studio/src/**` | **会**（生成新世界） | **需要** | `propose_schema|schema_proposal` **全仓零命中**。它产出的是新世界初值，不动既有六臂 |
| 6 | CAP-096 图像/TTS（剩余三项：真实端点往返、协议处理器、世界状态引用） | `crates/app-api/src/media/**`、`apps/studio/src-tauri/**` | 不会 | **需要**（图像/TTS 是模型） | JOB-0076 已交付协议层+资产层+两条宿主命令（`lib.rs:222-223` `media_status`/`media_generate`）。资产不进世界状态（`docs/11:230`）。「真实端点往返」卡凭据，见 §5 |
| 7 | CAP-117 通知/邮件 | `crates/app-api/**`（新）、`apps/studio/src-tauri/**` | 不会 | 不需要 | `docs/11:129` 与 `docs/09`：**实际需求未确认**。这不是技术活，是决策活 → 不该进任何波次 |
| 8 | CAP-078/080/118：编年聊天群聊、成长记录收集、满意度反馈 | 见 2.1 #10 | 不会 | 078 需要、080/118 不需要 | 080 **已交付**（`app-api/src/growth.rs`）；078 有 `crates/agent-runtime/src/group_chat.rs`；118 是 2.1 #10 |

### 2.4 §3.6 数值债（8 件）

出处 `docs/11-open-work.md:132-143`。这一节的特点是：**每条都是「一次标定 + 一条钉住测试」，而标定几乎必然改行为**。

| # | 常量 | 写作用域 | 改模拟行为 | 需大模型 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 1 | `MAX_SHIPMENT_PER_ROUTE` = 120 g | `crates/world-sim/src/systems/trade_system.rs` | **会**（若改值） | 不需要 | §3.6 标「已标定（JOB-0057）」，但 `docs/11:236` 同期又写「**仍未做**：120 g 运力在新路网下重测」。**文档自相矛盾**，见 §6 |
| 2 | `DERIVED_KEEP` = 1,000 不自适应 | `crates/world-sim/src/retention.rs` | **会** | 不需要 | 它是一个**留存预算**：剪枝剪掉的是 `Narrative.events` 里的条目，而 `events` 在 `WorldState` 里（`state.rs:955`）→ 自适应后每 tick 保留的事件集变，`state_hash` 变。`tests/retention.rs` 全篇以它为预算 |
| 3 | 阶段门槛 50/500/5000/50000「未标定」 | — | — | — | **过期**：G5 ✅（`docs/11:70`），JOB-0072 标定为 50/200/400/650，`crates/world-sim/src/systems/civilization_stage_system.rs` 与 `tests/population/tests/stages.rs` 都已按新值钉住 |
| 4 | 自然层免费食物下限 | — | — | — | **已定价**：JOB-0071（`docs/11:139`），`resource_sync::target_stock` 已改为只压上限 |
| 5 | 阶梯与世界规模绑定 | `crates/world-sim/src/systems/civilization_stage_system.rs` | **会** | 不需要 | §3.6 自己写「已写入常量 doc」，性质是**约束**不是待办：生成器若给出上百 location 的世界，四个数要重新推导 |
| 6 | 物理五常数未拟合 | `crates/world-gen/src/layers/celestial.rs`（`SOLAR_LUMINOSITY_W` `:58`、`EARTH_GRAVITY_MS2` `:64` 等） | **会**（连带 33 金样） | 不需要 | 改生成器输出 = 换掉所有世界，`just world-golden-update`（`justfile:76-77`） |
| 7 | 人口 band 单 seed 不成立（seed 4 贸易收益 0.0%） | `tests/population/tests/baseline.rs`、`baseline.json` | 不会（**改门禁**） | 不需要 | `just test-seed-scan` 已存在且**故意不是门禁**（`justfile:174-176`：「it exits 0 whatever it finds」）。把它升成门禁 = 改 `justfile` + `baseline.json` |
| 8 | 内容包物种 47 模板，规模不足 | `assets/content/templates/species.json` | **会**（连带所有世界哈希） | 不需要 | 内容包任一字节变动 → `content_hash` 变 → `state_hash` 全换（`docs/11:366-370` 用 JOB-0095 证明过一次：六个 `state_hash` 全换而计数器一个没动） |

### 2.5 §3.7 测试与门禁盲区（5 件）

出处 `docs/11-open-work.md:145-151`。

| # | 盲区 | 写作用域 | 改模拟行为 | 需大模型 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 1 | `boundary-check` 是文本近似（别名导入/宏展开/运行期拼路径/改名再导出抓不到） | `tools/dev/boundary-check/**` | 不会 | 不需要 | 独立 crate（`Cargo.toml:19`），`justfile:54-55`；它只读源码不编译产物。**但它守的是整仓依赖方向**，改动属于「整仓门禁」 |
| 2 | 前端 lint 只有 `tsc --noEmit`，无 ESLint/Prettier，无 a11y 专项 | `apps/studio/**`、`package.json` | 不会 | 不需要 | `apps/studio/package.json:11` `"lint": "tsc --noEmit"`；`.eslintrc*`/`.prettierrc*` **全仓零文件**。加 ESLint 会碰 `just lint`（`justfile:85-90`）→ 整仓门禁 |
| 3 | Python 侧无类型检查（只有 `ruff --select E4,E7,E9,F`） | `services/training/**`、`justfile:92-99` | 不会 | 不需要 | `justfile:92-99` 的注释直接写了为什么现在不放开（63 findings / 28 files）。改它同样是改门禁 |
| 4 | 变异盲区四处：`law_system` 配给钳制、谣言来源分支、`crowd` 缓存失效、per-region 缓存塌陷 | `crates/world-sim/tests/**`（`law.rs`/`information.rs`/`movement.rs` 或新文件） | **不会**（只加测试） | 不需要 | `law_system.rs:26,103` 的 `PRISON_RATION`/`ration_kind`；`movement_system.rs:18` 的 crowd 注释。加测试不改系统代码，但**编译 world-sim 会锁住整条 Rust 路** |
| 5 | 长跑只到 10 个本地学年（86,400 tick），没有真老化 | `tests/population/**`、`tests/performance/**` | 不会 | 不需要 | `tests/population/tests/budget.rs` 的参数是 tick 数。`docs/11:510` 已指出「要取证得跑 18,000 tick 以上，那是另一次性能与带宽调查」 |

### 2.6 §3.3 真机 / 真实环境取证（8 件，本机做不到）

逐条见 §5。

## 3. 真正的并行组

### 3.1 先修判据：并行的粒度是 target dir，不是 crate

`docs/11:175` 记的是「U1 与 U4 都会碰 `crates/app-api`，文件级不重叠但同 crate，cargo 锁会让他们互相等」。这句话对，但**把原因归错了**：

| 事实 | 证据 |
| --- | --- |
| 根 workspace **22 个成员共用一个 target dir** | `Cargo.toml:3-29`；`just verify` 跑的是同一个 `cargo test --all-targets`（`justfile:114-117`） |
| `apps/studio/src-tauri` **是独立 workspace**（空 `[workspace]` 表），有自己的 `Cargo.lock` 与 `target/` | `apps/studio/src-tauri/Cargo.toml` 注释「Standalone cargo workspace (deliberate, load-bearing)」 |
| `tests/population` **是独立 workspace**，自己带 `CARGO_TARGET_DIR` | `justfile:160-162` |
| pnpm 树与 pytest 树与 cargo 树完全不共享任何锁 | `justfile:114-117, 133-134` |

**结论**：`app-api` 与 `fate-engine` 是两个不同 crate，但同时改它们仍然会排在同一个 cargo 锁后面。反过来，`apps/studio/src-tauri`（Rust）与根 workspace（Rust）是两个 target dir，**理论上可以同时编译**。

所以下面按「**互不共享 target dir 与工具链**」分组，而不是按 crate。

### 3.2 可并行的组

前提：**所有组都不碰 `baseline.json`、不碰金样、不升 `SchemaVersion`、不改 `packages/contracts/src/generated/**`**。任何一组若需要改 DTO，就必须先在前台跑一次 `just generate`（`justfile:29-36`），那一步是全局串行的。

| 组 | 成员 | 为什么互不干扰 |
| --- | --- | --- |
| **P1 · Rust 读模型（唯一一路 Rust）** | §3.2 #1–#5（五层视图补齐：载荷上限/缓存/活世界证据）、§3.2 #6（宗教/习俗/体育三个新视图）、§3.2 #10（满意度读口）。**不含** §2.4 #7：那要动 `tests/population/**`，属串行队 | 全部落在 `crates/app-api/src/{views,state_view}/**`。它们**共享 target dir**，所以只能合成一路。合并它们不会互相挡，因为都只读 `WorldState`/`events`，不改任何 `Mutation` |
| **P2 · 前端（纯 TS，零 Rust）** | §3.2 #14 的**读侧补完**（叙事面板已于 JOB-0025 落地并挂在 `pages/WorldPage.tsx:534`，剩下的可做项是「按实体查散文」这类下钻，不是「建面板」）、§2.2 #7 的 UI 半边（卡片删除按钮，后端 `delete_character_card` 全仓不存在，所以**只能做禁用态文案**）、§3.7 #2 的 ESLint 引入（**仅限 `apps/studio` 自己的配置**，不改 `justfile` 的 `lint`） | 只在 `apps/studio/src/**` 与 `apps/studio/package.json`，走 pnpm/vitest，与 cargo 零交集。**但**：读叙事要调用已有宿主命令 `narrative_query`，前端只需要 `packages/contracts` 里已生成的类型（`narrative.rs:31` `Workspace::narrative_query` 已存在）→ **不需要再生成契约** |
| **P3 · Python（`services/training/**`）** | §2.4 #5 的可做半边（`eval` 从占位变实测、`progress` 测真东西、把 fixture 换成真档案）、§2.5 #3 的**度量**半边（先量出 type-check 的实际 finding 数，不改门禁） | 纯 Python，`just test-python`（`justfile:133-134`）自带 `--basetemp`，与 Rust/TS 零交集。P2 与 P3 也可以同时跑 |
| **P4 · `fate-engine`（可选，与 P2/P3 可同时）** | §2.2 #1（卦表核对、均时差、农历表、紫微精度）、§3.2 #7（`mystic` 加 serde） | `fate-engine` 只依赖 `world-domain`+`serde`+`thiserror`（`crates/fate-engine/Cargo.toml`），**不依赖 `app-api`**，所以 P1 改 app-api 不会让它重编译。**但它与 P1 仍在同一个 target dir**（根 workspace，`Cargo.toml:3-29`）：同时跑就是排队，不是死锁。建议 P4 与 P2/P3 同波，与 P1 错开 |

**明确不能并行的组合**：

- P1 + 任何改 `crates/world-sim/**` 的项 → `app-api` 依赖 `world-sim`，world-sim 一变 P1 全部重编译，白等。
- P2 + 任何改 DTO 的项 → 契约再生成会重写 `packages/contracts/src/generated/**`，P2 的 `tsc` 会读到半新半旧的类型。
- 任何 + `r8-water-storage`（进行中）→ 它改 `world-sim/src/state.rs` 与 `world-domain/src/version.rs`，是 P1/P4 的**上游**。

### 3.3 关于「同 crate 可接受」的说明

`crates/app-api` 有 65 个源文件、12 件待办里有 8 件落在它身上。理论上可以让两个子代理改不同文件（如 A 改 `views/religion.rs`，B 改 `growth.rs`），文件级不重叠。**不建议这么做**，理由有三条，都可验证：

1. **cargo 锁**：两者共享 target dir，`cargo test -p app-api` 会互相排队（`Cargo.toml:3-29` 的单一 workspace）。
2. **`lib.rs` 是单一写点**：每个新模块都要在 `crates/app-api/src/lib.rs:14-36` 加一行 `pub mod`，并在 `:41-116` 的 `pub use` 段加导出。两个子代理必然在这个文件上撞。同样地 `crates/app-api/src/layer_view.rs` 的 `LayerKind::NAMES`（`:73`）是加视图的单一写点。
3. **契约再生成**：`just generate`（`justfile:29-36`）从 `#[derive(TS)]` 全量重写 `packages/contracts/src/generated/**`。两个子代理各加一个 DTO，谁后跑谁覆盖前者的产物——除非串行跑生成。`justfile:837-839`（`contracts-gen` 的 `FROZEN_EXPORTED_TYPES`）还有一份手维护的冻结表要同步。

**结论**：`app-api` 一波只给一路。这是本仓最贵的结构性约束，也是 §7 建议里只派一路 Rust 的原因。

## 4. 串行队

### 4.1 必须独占的（一动全树静默）

| 序 | 项 | 为什么独占 | 证据 |
| --- | --- | --- | --- |
| **S0** | `r8-water-storage`（进行中）：`state.water` 加蓄水、`SchemaVersion` 24→25 | 改 `world-sim/src/state.rs` + `world-domain/src/version.rs` + `world-store/src/snapshot.rs`，是所有 Rust 路的上游 | 任务背景；`docs/11:49-59` 记着它会让 R5b 钉的 `harvest_min == 0` 变红 |
| **S1** | 六臂重钉（`baseline.json`） | S0 之后 `state_hash` 必换、`water` 相关读数会动。`docs/11:155`：「凡是要动 `SchemaVersion`、金样、`baseline.json`、整仓门禁的，都不进并行波次」 | `tests/population/baseline.json`；`justfile:165-166` |
| **S2** | 内容包 / 物种规模 / 规则表变更（§2.4 #8、#6，§2.2 #6 的后半） | `docs/11:366-370` 用 JOB-0095 证明：只要 `WorldState.material.catalog` 变一个字节，六个 `state_hash` 全换。而且 `assets/content/manifest.json` 与 `crates/app-api/src/content/verify.rs` 里硬钉三个值（`content_hash`/`total_bytes`/`listed_files`）要一起重算 | `docs/11:888`、`docs/11:980` |
| **S3** | 33 个世界金样（`just world-golden-update`） | 只在生成器输出变化时需要，但一旦需要就是整包重写 | `justfile:71-77` |
| **S4** | 整仓门禁变更（§2.5 #1 的 `boundary-check` 加强、#2 的 ESLint 进 `just lint`、#3 的 mypy 进 `just lint`） | 三条都会改 `justfile` 的 `lint`/`verify` 配方，是全仓唯一入口 | `justfile:84-99` |

### 4.2 有数据依赖的串行链

| 链 | 顺序 | 依赖内容 |
| --- | --- | --- |
| **A** | §2.5 #4（变异盲区补测）→ §2.4 #2（`DERIVED_KEEP` 自适应） | 后者会改留存预算，前者的变异测试必须先钉住现状，否则「自适应后哪些变异还活着」分不清 |
| **B** | §2.1 #6（宗教/习俗/体育读模型）→ §2.3 #3（CAP-045 节庆经济） | 节庆经济要经济系统读节庆事实，而「节庆事实怎么读出世界」正是 #6 建立的读模型。**但两者不同波**：#6 不改行为，#3 改行为 |
| **C** | §2.3 #4（CAP-048 聚落实体/器物履历）→ §2.2 #4（灾害杀人） | 灾害要「杀谁」需要聚落与个体粒度，CAP-048 提供它 |
| **D** | `r8`（S0）→ §2.2 #2（`efficiency_bp` 进产量）→ §2.1 #5（工业视图读新产量） | 产量一变，工业视图的读数含义就变；先改行为再改读模型，否则视图测的是旧口径 |
| **E** | §2.3 #2（AI 命名）→ §2.3 #5（CAP-098 AI 生成工具） | 两者都要走 `world-ai` 的 proposal 落地路径，命名是更小的一步，先做能验证「AI 产出的文本进状态」这条链路通不通 |

### 4.3 一条容易被忽略的串行点

**任何改 `#[derive(TS)]` DTO 的项都要串行跑一次 `just generate`，而 `just check-generated`（`justfile:33-37`）会 diff 全量生成产物。** 所以「P1 加满意度 DTO」与「P2 读新类型」之间有一个隐式顺序：先 P1 出 Rust DTO → 跑 `generate` → 再 P2。这不是并行违规，是**交接顺序**，contract 里必须写明。

## 5. 本机做不了的（§3.3 八条）

出处 `docs/11-open-work.md:95-107`。逐条给「需要什么外部条件」与「没有条件时能做出什么部分证据」。

| # | 缺口 | 外部条件 | 没有条件时能做什么部分证据 | 现成先例 |
| --- | --- | --- | --- | --- |
| 1 | 真实 Tauri IPC 端到端（一处都没有） | 可运行的桌面会话（WebView2 + 编译好的 host） | **能**：`just test-e2e`（`justfile:195-196`）已经是「启动真实 Studio 并断言到达 ready」；缺的是「点一个按钮走一次 IPC」。可以写成 `#[ignore]` 的 PowerShell 脚本 + 说明 | `justfile:191-196` 的 `test-e2e` |
| 2 | 真实模型往返（P5a 本地 CPU 1B 不达标，只有 P5b 云端达标） | `WORLDCREATION_MODEL_API_KEY` + 网络；或够强的本地推理 | **已经做了**：`crates/model-client/tests/anthropic_real.rs:49` `#[ignore = "requires WORLDCREATION_MODEL_API_KEY ..."]`、`real_model.rs:103`、`sidecar_spawn.rs:584` 都是这个形态。剩余的是「真跑一次」 | 三处 `#[ignore]` 测试已在位 |
| 3 | 打包链：`pnpm tauri build`、干净机安装/升级/回滚、代码签名、MSI、自动更新 | 第二台干净机器 + 签名证书 | **部分能**：`pnpm tauri build` 本机可跑（只是没跑过）；干净机、签名、MSI 真的做不了。建议拆成「本机能跑 build」与「打包产物验收」两条，前者可进波次 | `tests/packaging/harness`、`tests/packaging/old-probe` 已存在 |
| 4 | CI（`git remote -v` 为空，从未真跑） | 一个 remote | **不能假装**。能做到的是把 `just verify` 的**全部子命令列成清单**并逐条本机跑绿，作为「CI 一旦接上就能跑」的证据 | `justfile:84-99` 的 `lint`/`test` |
| 5 | 跨平台确定性 D1 | WSL 发行版 / docker | **不能**。可做的部分证据：`crates/world-math` 的 `frozen_vectors.rs` 已经钉了跨 libm 的确定性（`tests/frozen_vectors.rs:265` 有 `#[ignore]` 的再生成工具） | `justfile:42-44` 的 libm 精确 pin |
| 6 | `process-guard` 未覆盖：session 0、Job 内限额、三层以上进程树 | Windows 专业版 + 一个能造 Job 对象的环境 | **部分能**：三层进程树的继承语义是纯 Windows API 行为，可以写「造 N 层子进程再断言都在 Job 里」的测试；session 0 需要服务上下文，本机做不了 | `crates/process-guard/tests/suspended_spawn.rs`（`ResumeThread` 顺序已被 JOB-0059 钉住） |
| 7 | 采样语义：`window_seconds` 是采样窗口不是进程真实年龄 | 需要 FFI 拿真实创建时间 | **部分能**：可以先把常量改名/加注释说清「这是采样窗口」，并把「要真年龄需 FFI」写进 `process-guard` 的 README。这是文档活，可进波次 | `docs/11:105` |
| 8 | 第三方 MCP server | `WORLDCREATION_MCP_SERVER` 环境变量指向一个真 server | **已经做了**：`crates/mcp-client/tests/handshake.rs:165` `#[ignore = "needs a real MCP server: set WORLDCREATION_MCP_SERVER ..."]` | 同上 |
| 9 | HTTP 真实行为：https/TLS 未覆盖 | 真实 TLS 端点或本地 TLS 服务 | `docs/11:107` 说 chunked/206/multipart 已由 JOB-0059 对着假服务器覆盖。**剩下的只有 TLS**，可以本机起一个自签证书的本地 server 覆盖 | — |

**汇总**：8 条里 **2 条（#2、#8）已经以 `#[ignore]` 形态做完了部分证据**，**3 条（#1、#3 的一半、#6 的一半）本机能做出可交付的部分证据**，**3 条（#4、#5、#3 的另一半）真的做不了**——那三条必须等用户给环境。


## 6. 过期待办（比没做的待办更危险）

这一节按 lead 的要求单列。判据是「`docs/11` 或 `docs/06` 说没做，但代码里已经做完了」。

| # | 出现在 | 原文 | 实际情况 | 证据 |
| --- | --- | --- | --- | --- |
| 1 | `docs/11:88` | agent-runtime「宿主 IPC（`approval_submit`/`decide`/`list`）、`agent.sqlite` 归属」列为未做 | **已交付**（JOB-0061/0067/0074）。同一行后半句自己写了「2026-11-20 已落地」——**同一格同时写未做与已落地** | `apps/studio/src-tauri/src/lib.rs` 共 45 条 `#[tauri::command]` |
| 2 | `docs/11:90` | 成长日志「app-api 侧没有任何代码把真实成长事件写进训练日志」 | **已交付**（JOB-0063）：`crates/app-api/src/growth.rs` 609 行 + 宿主 `growth_export` 命令 | `crates/app-api/src/growth.rs:1-36`；`apps/studio/src-tauri/src/lib.rs:221` |
| 3 | `docs/11:91` | 物化桥「`tools/dev/worldctl` 里的物化逻辑没有收口进 `app-api`」 | **已交付**（JOB-0062）：`crates/app-api/src/materialise.rs` 已在 `lib.rs:28` 导出 | `crates/app-api/src/lib.rs:28,80` |
| 4 | `docs/11:93` | 叙事「散文 UI 无入口」 | **已交付**（JOB-0025）：`NarrativePanel.tsx` 530 行、编年史分组、挂载在 `WorldPage.tsx:534`。**同一行后半句「`narrative.sqlite` 只增不删」仍属实** | `apps/studio/src/narrative/NarrativePanel.tsx:164`；`apps/studio/src/pages/WorldPage.tsx:534` |
| 5 | `docs/11:117` | 「`import_world_card` 在 `crates/app-api/src/export/cards/ops.rs:317` 有实现但**未注册**进宿主 handler 列表」 | **已注册**（JOB-0062） | `apps/studio/src-tauri/src/lib.rs:2205-2222` |
| 6 | `docs/11:113` | 「经济没有钱包：`Being` 无 money 字段」 | **钱包已存在**：`Economy.purses`（schema 8，CAP-044）。`Being` 确实没有 money 字段，但钱挂在 `Economy` 上而不是 `Being` 上——原文把「`Being` 无字段」当成「没有钱包」 | `crates/world-domain/src/version.rs:75`；`crates/app-api/tests/state_view.rs:407-422` |
| 7 | `docs/11:138` vs `docs/11:70` | §3.6 表里「阶段门槛 50/500/5000/50000 **未标定**」，而 §3.1 的 G5 标 ✅（JOB-0072 已标定为 50/200/400/650） | **同一文件内自相矛盾**，§3.6 那行漏改 | `docs/11:70` vs `docs/11:138` |
| 8 | `docs/11:136` vs `docs/11:236` | §3.6 说 `MAX_SHIPMENT_PER_ROUTE` 120 g「**已标定**（JOB-0057）」，§「市场开设规则与钱包」又说「**仍未做**：120 g 运力在新路网下重测」 | **同一文件内自相矛盾**。新路网是 JOB-0064，晚于 JOB-0057，两句不可能同时为真 | `docs/11:136` vs `docs/11:236` |
| 9 | `docs/11:92` | 模型下载「sidecar **不发现已下载的文件**、无更新清单、无自动更新」 | **前半句存疑**：`SidecarConfig::discover` 已分三层，第三层就是扫 data dir。「无更新清单/无自动更新」属实 | `crates/model-client/src/sidecar.rs:149-156,159,173` |

### 6.1 `docs/06-feature-matrix.md` 的「未交付」列

我按 lead 的指示把这一列整体核了一遍。**结论是：它没有大面积过时，只有 CAP-045 一行的理由写错了。**

| CAP | 矩阵原文 | 核实结果 |
| --- | --- | --- |
| CAP-007 | `docs/06:44`「没有 fork 种子、父子节点、diff」 | ✅ **准确**：`fork|parent_world|parallel_world` 在 `crates/world-sim/src` 零命中 |
| CAP-019 | `docs/06:45`「命名全部走确定性音节生成器，AI 参与为零」 | ✅ **准确**：`crates/world-gen/src/naming.rs:14` 自述 `rules/naming.json` 的音节表；AI 命名相关标识符在 `crates` 零命中 |
| CAP-045 | `docs/06:47`「**无节庆**、无临时增益、无叠加」 | ❌ **理由错**：「无节庆」是错的——节庆已存在（`culture.rs:53,595`；`culture_system.rs:87,191`）。「无临时增益」「无叠加」若指经济侧则属实。**结论（未交付）对，理由错** |
| CAP-098 | `docs/06:64`「没有 AI 生成工具」 | ✅ **准确**：schema 提案相关标识符全仓零命中 |
| CAP-096 | `docs/06:79`「一条代码都没有」 | ⚠️ **行内已过时但已被自身更正**：该行判「部分」并带 `0076`，末尾却留着「一条代码都没有」。JOB-0076 已交付协议层+资产层+两条宿主命令（`apps/studio/src-tauri/src/lib.rs:222-223`） |
| CAP-117 | `docs/06:119`「实际需求未确认…这是决定，不是遗漏」 | ✅ **准确**，且写得好——它明确标注了「不改需求就不实现」 |

**可执行建议**：`docs/06:47` 的 CAP-045 理由与 `docs/06:79` 末尾那一句需要各改一行。这不是重写矩阵，是两处勘误。

### 6.2 为什么这类过期比没做更危险

`docs/11` §3.2 的 12 行里有 4 行已经做完（第 9–12 条），§3.4 的 8 条里有 2 条已做完（钱包、`import_world_card`）。也就是说 **§3.2 这块「未做项最大的一块」里有三分之一是空的**。任何按这份清单直接切波次的计划会派四路去做已经做完的事，而这四路都会卡在「找不到该改的代码」上——最坏情况是有人重新实现一遍。

## 7. 下一波建议

### 7.1 前置：先等 `r8-water-storage` 收口

它是 `world-sim/src/state.rs` + `world-domain/src/version.rs` 的写者，是所有 Rust 路的上游。在它合并前，下面三路里**只有 P2（前端）与 P3（Python）能真正开工**，P1 只能做设计不能动代码。

### 7.2 建议三路并行 + 一个串行收尾

| 路 | 名字（可直接当 job 目录名） | 写作用域（可直接写进 contract 的 Boundary） | 明确不改 | 为什么是这一路 |
| --- | --- | --- | --- | --- |
| **P1** | `views-religion-customs-sports` | `crates/app-api/src/views/religion.rs`、`views/customs.rs`、`views/sports.rs`（三个新文件）、`crates/app-api/src/views/mod.rs`、`crates/app-api/src/layer_view.rs`、三个新测试文件 | `crates/world-sim/**`、`crates/world-store/**`、`tests/population/**`、`apps/studio/**` | §3.2 里**唯一一个纯新增、无删除、无修改既有视图**的活：三个后端都有成体系测试（`crates/world-sim/tests/{religion,customs,sports}.rs`），缺的只是读模型；`views/mod.rs` 与 `layer_view.rs` 的改动是纯加法 |
| **P2** | `studio-narrative-and-lint` | `apps/studio/src/**`、`apps/studio/package.json` | `crates/**`、`packages/contracts/**`（**不需要**：`NarrativeBatch` 与新增视图的 TS 类型都已生成）、`justfile` | 纯 TS/vitest，与 cargo 零交集。可做：叙事面板补完、以及只进 `apps/studio/package.json` 的 ESLint。**注意**：ESLint 不能进 `just lint`（那会碰 `justfile`，属整仓门禁） |
| **P3** | `training-real-corpus` | `services/training/**` | `crates/**`、`justfile`（除非单独批准） | 纯 Python，`just test-python` 自带 `--basetemp`。可做：把 fixture 换成真实成长档案（`app-api::growth` 已能产出 `growth/journal.jsonl`）、`eval` 从占位变实测、`progress` 测真东西 |
| **S*** | 串行收尾 | — | — | 见 7.3 |

**建议同时开 P2 与 P3**（无任何共享树）。P1 等 `r8` 合并后单独开一轮——它是唯一会碰 `app-api` 的，按 §3.3 的结论只能独占。

### 7.3 串行队（不进并行波次）

按 §4 的结论，下面这些各自单独一轮，且每一轮期间整树静默：

1. **六臂重钉**（`r8` 之后第一件）：`tests/population/baseline.json` + `just test-population`。
2. **`efficiency_bp` 进产量**（§2.2 #2）：改 `production_system.rs`，六臂 `grain` 会动，必须与第 1 项合批。
3. **CAP-045 节庆经济**（§2.3 #3）：改 `consumption_system.rs`/`market_system.rs`，同样与第 1 项合批。
4. **`DERIVED_KEEP` 自适应**（§2.4 #2）：改留存预算，`state_hash` 会动。
5. **内容包 / 物种规模**（§2.4 #8）：连带 `content_hash` + 33 金样 + 六臂。
6. **整仓门禁**（§2.5 的门禁半边）：`justfile` + `tools/dev/boundary-check/**`。
7. **CAP-007 世界树**（§2.3 #1）：加状态字段 + 升 schema，是下一个 `r8` 量级的活。

### 7.4 不建议现在派的

| 项 | 为什么 |
| --- | --- |
| CAP-117 通知/邮件 | `docs/11:129` 与 `docs/09` 都说**需求未确认**。这是决策活，不是技术活 |
| CAP-098 / CAP-019（AI 生成 / AI 命名） | 都要先有「AI 产出的文本进状态且可回放」的链路证据；顺序上排在 §2.1 #8 的分歧之后 |
| §2.1 #8 agentfield 与 cognition 对齐 | 它**会改每个人的意图算法**，是六臂全动级别的改动，必须独占一轮 |
| §2.2 #4 灾害杀人 | 直接新增死亡通路，六臂 `deaths` 立刻动 |
| §3.3 的 #4/#5 与 #3 的另一半 | 没有 remote / 没有 WSL / 没有干净机，写代码解决不了 |

### 7.5 一句话的派发口径

> **下一波派两路（P2 前端 + P3 Python）；`r8` 收口后加派 P1（`app-api` 三个新视图）一路；凡是碰 `baseline.json`、金样、`content_hash`、`SchemaVersion`、`justfile` 的，全部留在串行队，一轮一件。**

## 8. 我没做的事

- 没有运行 `cargo`、`just`、`pnpm`、`pytest` 中的任何一个。所有结论来自读代码与读文档，**没有一条来自实测**。
- 没有改任何 `crates/**`、`tests/**`、`docs/**`、`apps/**`、`services/**`、`Cargo.toml`、`justfile`。唯一写入的文件是本文件。
- 没有碰 `r8-water-storage` 正在改的四个文件（`world-sim/src/water.rs`、`world-sim/src/state.rs`、`world-domain/src/version.rs`、`world-store/src/snapshot.rs`）——只读过 `state.rs` 的 `Narrative` 定义与 `version.rs` 的注释。
- 没有验证 `baseline.json` 里六臂读数的当前值是否仍能复现（那需要跑门禁）。
- 没有对 §3.6 的每一条做「改这个数会动多少」的定量估计——那需要跑 `just test-population`。
- 没有读 `services/training/**` 的源码，§2.4 #5 的分类只依据 `docs/11:115` 与 `justfile:133-134` 的配方。
