# CAP 证据附录

> 从 [`06-feature-matrix.md`](06-feature-matrix.md) 的 §1.1 拆出；每块保留原“证据 / 缺口”列与续行，原文不改。状态表见主文件。锚点格式 `#cap-001-01`（CAP + 出现序号；重复 CAP 各自保留）。

> CAP 与 144 格设计矩阵是两本账；D 级见 `15-144-grid-audit.csv`、`19-universe-grid-ledger.md`，本节不把 CAP 直接映射成 D 级。以下按原表顺序，不重新排序。

<a id="cap-001-01"></a>
## CAP-001 桌面启动、窗口、日志与错误诊断

- **Job**：0001
- **现状**：已交付

真实 WebView2 窗口、`get_app_info` 往返、`WM_CLOSE` 干净退出、`studio: fatal:` panic hook；看门狗退出码 11 仅有单测、未在真机触发。**R45（2026-11-30）**：真实 `studio-host.exe` + WebView2 窗口在 1000 人世界上完成启动、推进、命令、保存、重启续跑——重启后 tick 8763 恢复，再推进到 8764 与 CLI 逐位同 hash（见 `jobs/r45-thousand-desktop/studio-e2e.md`）

<a id="cap-002-01"></a>
## CAP-002 类型安全 IPC、事件、命令取消

- **Job**：0001
- **现状**：部分

生成契约无 diff（篡改即 `check-generated` 变红）、IPC 往返有取证；R31 起玩家命令走 UI→Tauri→会话→审计事实的端到端往返（`player_command`、`worldctl command`）；**事件订阅与命令取消未实现**。**R45（2026-11-30）**：WebView 内点「提交命令」→ `set_market_tax`（税率 850、tropical_rainforest site 1）→ 面板 ACCEPTED → 推进后 `command.accepted by user`（seq 58663、tick 8761）进 `event_feed`，磁盘哈希从 `d4b36396…` 变到 `39df511e…`，端到端链路有真实窗口证据；事件订阅与命令取消仍未实现

<a id="cap-003-01"></a>
## CAP-003 设置、主题、语言、数据目录

- **Job**：0001, 0004
- **现状**：部分

数据目录发现与 `<data_dir>/worlds/` 枚举已交付（`list_worlds` 走 `app-api::catalog`，坏记录报 `INTERNAL` 而非静默跳过）；空值/非法路径有单测。**主题 UI 已由 JOB-0081 交付**：三档意图（自动/亮/暗）、落地只有 `<html data-theme>`、存储键 `worldcreation.studio.theme` 存意图不存解析结果、首帧前 `initTheme()`、23+4 条测试、四种浅底上文字对比度全部 ≥ 4.5:1。**设置页与语言切换未实现**

<a id="cap-004-01"></a>
## CAP-004 多世界/项目目录与切换

- **Job**：0004
- **现状**：部分

`list_worlds` 按 `world_id` 升序枚举、摘要从最新存档解码、索引与 `world.meta` 不一致报 `INTERNAL`；切换 `world_id` 时**先 drop 旧会话再开新**（`a_failed_world_change_leaves_no_session_open` 用变异证明）。**分叉、世界差异（diff）未实现**

<a id="cap-005-01"></a>
## CAP-005 命名存档、自动保存、导出导入

- **Job**：0004, **R30**
- **现状**：部分

保存/装载走 `SaveSink` 两阶段提交（写完快照→事务提交指针，指针在字节前不可恢复）；保留最近 3 代，`MINIMUM_RETAINED_GENERATIONS=2` 有编译期断言；三处崩溃窗口用真实 `Stop-Process -Force` 验证可恢复（`tests/fault-injection`）。**命名存档、自动保存、导出导入未实现**（存档名叫 `latest`/代数）。**R30（2026-11-29）**：补了「长跑 + 归档」的证据与读取护栏——28 人 seed 1 跑到 87,600 tick（十年），10 段跨进程分块与一次进程内跑满十年得到逐位相同的 `state_hash=05cc9d7a…`、`events=544,485`、`mutations=17,529,356` 与 `archive_bytes=9,131,407`，分块世界 `replay --to 87600` 为 `first_divergence=null`、`ticks_compared=8760`；`world_store::archive::MAX_ARCHIVE_RECORDS=1_000_000` 与 `ArchiveError::TooManyRecords` 把超限档案挡在分配之前（不截断历史，理由见 `docs/09` OPEN-47）；`worldctl info` 追加 `archive_records`/`archive_bytes`/`history_records`。仍不判 D3：1000 人 × 十年未跑、没有分层归档、`Narrative.history` 仍无界。**R45（2026-11-30）**：schema 33 下补四条故障恢复真实进程证据——schema 31 快照拒绝（`supported: up to 33`）、截断归档拒绝（`archive is truncated: a record runs past the end of the file`）、快照篡改拒绝（`payload_hash` 头/实不符，两个摘要都打印）、保存中断（`tick --ticks 300` 第 4 秒 `Stop-Process -Force` 后仍读上一代 8764/gen 6，续跑写 gen 7/8765）；1000 人一年归档 12,399 条 / 1,189,588 字节。仍不判 D3

<a id="cap-010-01"></a>
## CAP-010 L0–L6 分层世界生成

- **Job**：0003
- **现状**：部分

六层全实现、同 seed 字节一致、11 原型全通；整份 `WorldOutput` 金样已在 `tests/world-golden` 落地（234 条向量，`just world-golden` 进门禁）。**仍未按层拆 golden**：L0/L1 有各自的钉值（`tests/meta.rs`、`tests/celestial.rs`），L2–L6 只有整份输出金样覆盖

<a id="cap-011-01"></a>
## CAP-011 原型、自定义配方、易经推导世界

- **Job**：0003, 0010
- **现状**：部分

11 原型 + `Archetype::Custom` 已实现；**易经/卦象推导在 `crates/**` 中 0 命中，未实现**（归 JOB-0010）

<a id="cap-012-01"></a>
## CAP-012 天体、地质、气候、生物圈、文明、叙事层

- **Job**：0003
- **现状**：已交付

层间引用与回填不变量有测试：`life_exists` 只由物种表单向回填天体，`generate` 全或无

<a id="cap-013-01"></a>
## CAP-013 物种、食物网、栖息地、智慧种

- **Job**：0003
- **现状**：部分

食物网合法性是**构造性**的（捕食者只在同区已有合法猎物时放入，有“只有食肉动物则留空”的测试）、栖息地/食性/体型门禁有测试；**物种 golden 已在 `tests/world-golden` 落地**（47 个物种模板、11 原型 × 3 seed 的 `Biosphere` 摘要被钉住）。注意 `Biosphere` 里**没有**“谁吃谁”的数据结构，只有 `ZoneRoster` 名单与放置期不变量——被物化的食物网属 JOB-0007 生态域

<a id="cap-014-01"></a>
## CAP-014 行星/星球/宇宙 seed 派生

- **Job**：0003
- **现状**：部分

同 seed 顺序生成字节一致、10000 行星种子无碰撞；**并行派生路径尚不存在**，故“顺序/并行一致”只验了顺序侧

<a id="cap-017-01"></a>
## CAP-017 世界本地历、时区、日长、纪元投影

- **Job**：0003
- **现状**：已交付

该能力在 **JOB-0003** 落地（`crates/world-domain/src/calendar.rs`，`docs/05` §7.1 冻结）：全整数、偏移先于纪元减法、无月概念（属 L6 叙事）、非法历法拒绝。注册表行的 Job 列已由 `0002/0006` 更正为 `0003`。**R33–R38 投影**：`civil.rs` 公历日期/时刻、`astro.rs` 日出日落、`city_solar` 城市坐标、`almanac` 24 节气与月相；`app-api::sky` + Tauri `sky_view` + Studio「此刻的天空」条把它们显示出来。R38 把黄赤交角与朔望月从代码常数搬进 `Physical.celestial`（schema 33），投影读世界自己的天体参数，`moon = None` 时天空条说「这个世界没有月亮」；`WorldClock`/RNG/tick 仍未改

<a id="cap-018-01"></a>
## CAP-018 世界实体实例化与规则集编译

- **Job**：0003, 0004, **0095**, **0105**, **0106**, **0113**, **0114**, **0115**
- **现状**：部分

`WorldOutput → WorldState` 的物化已实现并可测试：物化后能推进、存档、装载、回放到同一 `state_hash`（`worldctl new→tick→save→replay` 端到端 8 步 exit 0，`ticks_compared=100`、`first_divergence=null`）。宿主侧已有 `create_world`（JOB-0105）：用户把内容包放进数据目录、导成 `.wcpack.zip` 再导入回来，或者克隆内置包改成自己的版本，然后用它建世界并把新世界设为当前会话；`create_world` 复用导入世界那条路径上的 `WorldInstall` 落盘守卫，失败时整棵子树回滚。内容包本体由 `app-api::content` 管（JOB-0095 的 13 份文档 + 三条校验链），导入要过路径安全、字节一致、结构可读三关，归档只接受 STORED。**规则集编译仍未做**（内容包能换数据，但不能换规则代码）。前端已有「内容包」页（JOB-0106，2026-11-25）：列出内置包与用户包（目录名/文件数/字节数/来源/摘要/是否可载入），展开能看包内每个文件的路径与 sha256 及三份摘要，能新建（复制内置包或空白最小包）、删除、导入导出归档、重新校验，并用任意一个包建世界。**JOB-0113 补上了「改内容」这一格**（2026-11-25）：内容包详情里每份文档都能打开编辑并保存，保存时要过路径安全 → JSON → 临时副本上的结构三关，再换目录落盘并回读自检，任何一步失败盘上一字节不变；`manifest.json` 只读（摘要由程序重算）。**JOB-0115 补上冲突检测**（2026-11-25）：保存时带上「打开时的 sha256」，与盘上当前摘要不一致就报 `pack-file-changed-since-open`，整次保存取消、盘上一字节不动、草稿留着，界面给「重新读取」；不给摘要仍可保存（兼容脚本与批量导入）。**JOB-0114 把规则的一截搬进了数据**（2026-11-25）：一天几 tick、饥饿涨幅、进食与饱腹阈值、觅食与挪窝阈值、默认税率、一年几天、乡野地块份额、六种货的日采出量、一块地最多几个工人、沙漠降雨、修缮阈值与用料这十五条进 `WorldState.rules`（schema 17 → 18），内容包 `rules/material.json` 可选 `rules` 段，缺省即默认；默认值直接引用旧常量，所以六组对照的读数一位没动。**仍缺**：不能新建/删除/重命名文档、只有纯文本没有八分区表单、没有规则预览、**规则没搬全**（生育率与育龄、职业权重、工资份额、贸易抽成与损耗、迁徙门槛、贪污额度、赈济阈值、畜群承载仍是常量，见 `docs/11` §27.1）、内置包故意不写 `rules` 段（改了要连带重算内容包摘要）、没有规则迁移器（schema 17 的存档读不进 18）。八分区表单与「规则全搬完」是同一个前置条件。

<a id="cap-020-01"></a>
## CAP-020 固定 tick、系统 stage、提交顺序

- **Job**：0002, 0004
- **现状**：已交付

固定整数 tick、九 stage 显式顺序、change buffer 按 `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)` 稳定排序、`advance_once` 在副本上跑、全成功才 swap（整 tick 回滚，有变异证明）；backpressure 同 tick 原位重试、绝不跳 tick。**尚未做多速度与真实并行**（`parallel_safe` 全 `false`）

<a id="cap-021-01"></a>
## CAP-021 世界事件总线、事件契约、sink

- **Job**：0004
- **现状**：已交付

`EventEnvelope` 契约在 0002 冻结；每 tick `sequence` 单调唯一；**唯一 sink 是 `state.narrative.events`**（`TickOutcome` 只带计数，避免两份真相让回放比对分裂）；消费者只读。**订阅/取消侧属 CAP-002，未实现**

<a id="cap-022-01"></a>
## CAP-022 编年史、时间线、世界记忆投影

- **Job**：0004, 0009
- **现状**：部分

只有 `event_feed` 视图（按 `(tick desc, sequence desc)`、游标分页、可从快照重建）。**编年史归档与世界记忆未实现**（属 JOB-0009）

<a id="cap-024-01"></a>
## CAP-024 阶段导演、氛围、困境逻辑、命运锚点

- **Job**：0009, **0044**, **0060**, **0061**
- **现状**：部分

`world-sim` 的事实层 `stage/{mod,ambiance,dilemma,anchor}.rs` + `systems` 接线（id 35 `StageSystem` / 36 `FateSystem`，2,707 行、38 单测）；三种定长事实 `stage.ambiance` 12 B / `fate.anchor_due` 30 B / `fate.anchor_resolved`·`fate.anchor_missed` 各 21 B，`from_event` 拒收 kind/长度/窗口不有序三类。**`Narrative.anchors` 从「有字段没人写」变成有生产者**：新增 `Mutation::TakeAnchor`（变体 24，唯一写 `anchors` 的 mutation），且写了 `require_being_alive` 与 `anchor_tick < ctx.tick` 两条拒绝。氛围是推导出来的展示侧状态（不新增因果事件），心境一天一条且只描述昨天（窗口 `floor = now - ticks_per_day`），三档 `0.9/6`·`0.8/5`·`0.7/3` 与下限 `scale = 6_000 + 4_000 × clamp01(weight)` 原样保留。命运锚点三阶段（逾期 / 因果到达兑现 / 年选），宽限 3 年、一年至多 8 个、`fires_on` 才可兑现。困境做了 10 动作 × 3 风险档的语法与算术（`adjudicate`/`resolve_effect`），数字承诺要么整块消失要么整条选项消失。冲突集 422→**483**，测试 827→**837**（27 target），变异 **9/9 真红**（含三条 relaxation 型）。**四个真缺陷都在本批抓到**：年选锚漏日闸门（`day_of_year == 0` 覆盖 24 tick）、`TakeAnchor { tick: now }` 写进已决策的 tick、`fate.anchor_due` 挂 region 而非 being、未到期就能兑现。**缺口**：无界面/无投影/无 app-api 路由（氛围、心境、锚点一条都看不见）；未接 `world-ai`（困境选项生成与散文都在链路外）；无旧引擎逐字节等价性；皮肤名不进内核；`Narrative::events` 仍无裁剪且本批又加 4 种 kind、过期事实每 tick 可写；单 seed、无 fuzz、无跨平台；JOB-0060 使其经 `world_layer_view`（`LayerKind::Stage`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-025-01"></a>
## CAP-025 题材注册、模块清单、引擎耦合审计

- **Job**：0002, 0004
- **现状**：部分

`SystemRegistry` 校验 `SystemId` 唯一、stage 合法、`StateLens` 已登记、`cadence > 0`；`parallel_conflicts()` 列出同 stage 的 `WriteWrite`/`WriteRead` 冲突并在涉及 `parallel_safe: true` 时拒绝构造（出厂六系统的冲突集被钉死）；`boundary-check` 强制依赖方向与确定性红线。**"规则包编译"未实现**

<a id="cap-026-01"></a>
## CAP-026 世界生命周期与运行状态机

- **Job**：0004
- **现状**：部分

`WorldSession` 七状态（`Loading/Ready/Running/Paused/Saving/Failed/Closed`）、非法转移报 `IllegalTransition`、`Backpressured` 是 `Running` 子态而非第八状态、`Failed` 仍接受 `load_generation`/`load_previous`/`close`、暂停中保存后回到原状态，均有测试。**"UI 关闭不隐式销毁"只有设计约束，没有测试**（Tauri 窗口关闭未接线）

<a id="cap-027-01"></a>
## CAP-027 系统性能画像与 cadence 成本

- **Job**：0004
- **现状**：部分

`TickOutcome.stage_timings` 只带**操作计数**（确定性红线禁读时钟），真实耗时由 `tests/performance` 的外部测量给出：逐系统 mean/p99 µs、逐 stage 预算对照、1,000 being × 1,000 tick 基线。**cadence 成本只测不减，没有地板/空转反证**。**覆盖矩阵（perf-baseline 批次 实测）**：出货系统 47 个，逐系统有数字 47 个，逐阶段有数字的是“真的有系统的阶段”（`ResolveDomains`/`DecideLocal`/`CommitFacts`/`Sense`/`DerivePhysical`），`ValidateInputs`/`ApplyAcceptedProposals`/`BuildProjections`/`SnapshotBoundary` 四个阶段今天没有系统，因此没有阶段行——这是结构事实，不是漏测。**三个目标场景的状态**：C1（10,000 轻量 + 100 高细节）= `not_modeled`（`Being` 没有 LOD/detail 字段，无法表达两档人口）；C2（100,000 星球）= `blocked`（生成器上限 64 × 12 = 768，约为目标的 1/130）；C3（72 小时连续运行）= `not_modeled`（没有对应 harness）。三者都**没有**任何实测数字，禁止在别处引用为已达标

<a id="cap-014-02"></a>
## CAP-014 行星/星球/宇宙 seed 派生

- **Job**：0006
- **现状**：部分

扩到 1..=64 系统 × 0..=12 行星，同 seed 字节一致，第 0 系统与 JOB-0003 单星路径同源（`world_seed_of_single_star(seed) == derive_star_seed(seed, 0)`），边界 seed 有测试。**并行派生路径仍不存在**，只验了顺序侧

<a id="cap-015-01"></a>
## CAP-015 Planet LOD、焦点缓存、非焦点聚合

- **Job**：0006
- **现状**：部分

三层 `PlanetLod` 已实现，`Aggregate` 带 `detail` 会被变异抓到；`Full` 一次最多一个且必须带整份 `WorldOutput`。**没有焦点缓存**：每次调用重新生成宇宙（P95 1.4–3.9 ms），代价明确、无缓存失效面

<a id="cap-016-01"></a>
## CAP-016 星图、聚焦、切换、宇宙索引 UI

- **Job**：0006
- **现状**：部分

`universe_map` + `UniversePage`：游标分页（16/64）、五态、`detail` 永不过 IPC、单页 ≤256 KiB、"切换不在 tick 中"。**星图没有图形化**（表格/列表），没有缩放层级，未测"10 万星"（上限 768 行）

<a id="cap-040-01"></a>
## CAP-040 资源流、库存、生产、工坊

- **Job**：0007, **0094**, **0095**, **0097**, **0100**, **0102**
- **现状**：部分

`GoodLedger{stock, produced_last, consumed_last, price}` 四字段由四条变异分别钉住；配方生产（10 g 粮 → 7 g 餐）。**工坊仍不是实体**（`works.json` 里的 workshop 只是一个作品定义，JOB-0096 只落了地块与建筑，工坊还没接进生产）；多级产业链只到配方表（JOB-0094 把配方从 1 条扩到 9 条，但只有磨面是活的，其余八条要等 JOB-0096~0098 补上畜群、矿脉与林业的输入）；腐坏规则已落地（按保质期折算成基点），但现有世界里没有任何保质期货，所以运行时恒为 0。JOB-0095 起商品与配方不再写死在代码里：内容包 `templates/goods.json` 与 `templates/recipes.json` 是权威，世界把用到的定义编译进 `WorldState.material.catalog` 与 `state.economy.recipes`，系统只读状态。JOB-0096 起有了地块与建筑：林地/矿地/水面由 `extraction_system` 按面积与人力产出木材、石料、矿石、鱼，施工按配方从本地账本扣材料；产出的货仍走市场账本，不是独立仓储；JOB-0097 起生产只由**对上牌的人**驱动：地点一旦分过工，没有对应手艺的配方一条都不跑，工坊（workshop）本身仍只是一个作品定义 JOB-0098 给每种货加了质量量纲（`mass_kg_per_unit`，食物为 0 表示按「份」计），商品从 26 种扩到 28 种（黏土、秆草），采伐按货种各算日产量（木 7 / 石 10 / 矿 5 / 土 8 / 草 6 / 鱼 3）不再摊平，建筑用料按真实配比（一间茅屋两吨半木、一吨土、一吨半草）。 JOB-0100 起建筑维修也要耗料（木/土/草按造价三成摊到每次修理），材料因此多了一个真实的去向。

<a id="cap-041-01"></a>
## CAP-041 农业、收成、饥荒

- **Job**：0007, **0102**, **0103**
- **现状**：部分

`agriculture_system` 按季节 × 气候带 × 生态产出入账，季节依赖有变异证明。**无灾害事件、无显式"饥荒"状态**（死亡是逐 tick 饿死）。JOB-0096 划出了 `ARABLE` 地块，JOB-0102 让 `farming_system`(47) 在耕地上开田：从本地粮食账本扣种子、按作物自己的 `grow_ticks` 生长、本地雇着农夫才收，收成 = 单产 × 面积/100 × 季节 × 供水/需水（两千份额的小麦地一季约 2.4 公斤），七种作物按气候播种。**两处缺口**：野生采集没有关（田块是增量而非替代，见 docs/11 §16.1）、没有轮作休耕与地力、供水只有三档没有灌溉工程、一块地只能种一种作物。JOB-0103 让牧场有了畜群：`husbandry_system`(48) 在 `PASTURE` 地块上开群（要本地有牧民、账本里垫得起 25 天的料），每天按头数扣饲料、按吃饱程度长体况，吃饱的产奶/毛/蛋、超承载量的出栏肉与皮，体况归零整群消失。**缺口**：牧场与田块抢同一本粮账却没有草场产量模型（承载量是几何常数）、没有兽疫与天气、每日产出是标定值

<a id="cap-042-01"></a>
## CAP-042 市场、供需、价格、消费

- **Job**：0007, **0094**, **0095**, **0099**
- **现状**：部分

单市场报价 + ±10% 单 tick 步进 + 按存量反向定价，价格与消费各有变异证明。**无跨市场耦合、无价格预期、无订单簿**、需求只由饥饿度驱动；JOB-0094 起商品目录 26 种（价格带 min=base/2、max=base×10），市场**只为自己账本里存在的货报价**（不再凭空给全部已知货开账），可食物按每克营养降序进食；JOB-0095 起报价与进食顺序都读世界自己的目录（`state.material.catalog`），目录里查不到的货价格原价返回、营养与腐坏为零 JOB-0098 起每种货带 `mass_kg_per_unit`，价格仍是每单位的钱、不是每公斤的钱，质量还没有参与定价。  价格现在能折成「每吨多少钱」（`base_price_per_tonne`）——石头 700、铁 14,000；**JOB-0099 起食物也按公斤计价**（一件 = 1 公斤，谷物 6 钱/公斤即 6,000/吨、馒头 18,000/吨），于是粮、木、石、铁第一次落在同一把尺子上（现实里粮比木材贵约五倍，这里十倍）。货币仍是最小单位一钱，没有分币。

<a id="cap-043-01"></a>
## CAP-043 税收、财政、经济周期

- **Job**：0007
- **现状**：部分

5% 交易税入 `Polity.treasury`（`checked_add`，溢出报错不 saturating），有变异证明。R31 起税率可被玩家改（`set_market_tax`）、财政可出账（`treasury_grant` 转移支付，国库扣、钱包进，钱只搬运）。**无经济周期**

<a id="cap-023-01"></a>
## CAP-023 跨尺度投影、世界尺度、资源账本

- **Job**：0007
- **现状**：部分

本地市场账本成立（守恒、容量钳制、非负价格有测试）。**跨尺度聚合与"世界尺度"视图没有**

<a id="cap-050-01"></a>
## CAP-050 人口动态、聚合人口、承载容量

- **Job**：0008, **0101**, **R12**, **R16**, **R17**, **R18**, **R19**, **R20**, **R23**, **R24**, **R25**
- **现状**：部分

出生有来源（向 `Economy.markets[loc].goods[GRAIN].stock` 付款 + 座位上限 `food_capacity/73`）、死亡有七条生产通道（饥饿 `Hunger`、寿终 `OldAge`（98 岁硬上限）、命理 `Fate`（R73 起仅显式 `with_fate_lifespan()` 模式）、年龄别 `Natural`（R73 起默认自然死亡）、战死 `War`、探险 `Exploration`（默认关闭，只有显式启用 `automatic_expeditions` 才可达）、SEIR 病死 `Disease`（R23 起由 `AgingSystem` 消费 `seir.died`）、守恒恒等式 `initial + births − deaths == population_total` 逐采样点成立、`population_at` 是唯一读数。**R12（2026-11-28）**：默认世界仍是 **28 人开局**；`PopulationSystem` 从「每地点每天最多 4 个」改为 **9‰/年** 的每日一次抽签（每地点每天最多 1 个，28 人一年期望 0.252），`AgingSystem` 新增 **8‰/年** 粗死亡（每人每天 22/百万）并把寿命从 50–90 改为 **70–98（均值 84）**；开放命运锚点跳过粗死亡，`Turning` 锚点使出生概率翻倍。参照数据 `crates/world-sim/tests/data/demography_switzerland_2024.json`（瑞士 2024：9,048,900 人、78,000 出生、71,800 死亡、粗出生率 8.7‰、粗死亡率 7.93‰、预期寿命 84.2 岁）；校准测试 `demography_calibration.rs` 9 条通过。默认世界 8,640 tick（360 天 × 24）R13 日裁剪后 release **24.47 秒**（另一轮 29.14；R14 复测 27.99）、debug 改前 400.45 未复测，29 条记录 / **24 存活**（1 出生、5 死亡；R13 完整档案确认 **5 条全部为既有 `exploration_system` 探险死，人口率死亡 0**），`state_hash=d3be17a4…`，`replay --to 8640` 无分叉；人口爆炸已消除。**仍是「部分」**：R13 one-shot 已进 `<60 秒`，R14 已让 12×720 分块与 one-shot 得到同一 `state_hash=d3be17a4…`、24 alive、8,583 条档案（OPEN-43 关闭），但 5/28 死全是探险（OPEN-44）；R25 前没有分年龄生育率；真实生命表、家庭户与迁移仍没有，`70–98` 均匀分布只对齐均值 84（R17 已撤销），不能判 D3；`S6-E7` 升 D2，`S7-E7` 仍 D1。**R15（2026-11-28）**：默认 `ExplorationSystem` 关闭自动远征，不再由 `lowest_living` 替人决定下探；`AgingSystem` 改用 UN WPP 2024 瑞士年龄别死亡率（22 段、0 段 3,175/百万/年、100+ 段 517,385/百万/年），开局年龄金字塔扩到 0–85（65+ 占 16.7%）。默认年 release one-shot **22.38 秒**、12×720 分块同 `state_hash=cd118a8b…`、**28 alive / 28 being / 0 出生 / 0 死亡**、档案 8,536 条、`mismatches=0`；第二年 **25 alive / 3 死**，全部 actor 46（年龄），无 actor 33。R15 仍不能判 D3（`seir.died` 口径未合并、无分年龄生育/婴儿/孕产妇死亡、无多年回放）；**R16（2026-11-28）**：新增独立 1 字节 `being.death_cause`，四个生产死亡系统、五条通道（Hunger/OldAge/Natural/War/Exploration）都有原因码；`being.died` 仍 12B，`SchemaVersion` 仍 25；默认年哈希 `cd118a8b…` 不变，第二年 3 条 `OldAge`；仍无疾病/意外概率通道、`seir.died` 未合并、无分年龄生育/婴儿/孕产妇死亡与多年回放；见 [R16 验收](../jobs/r16-death-cause/verification.md)；**R17（2026-11-28）**：`MAX_LIFESPAN_YEARS=98` 成为唯一寿数硬上限，`AgingSystem` 的 `OldAge` 只在 98 岁触发，98 岁前死亡全部由 UN WPP 2024 瑞士年龄别表抽 `Natural`；`MIN_LIFESPAN_YEARS=70` 只保留 RNG 抽签位置，`initial_life` 不再把年龄夹到 `lifespan-1`。默认年 one-shot 8,640 tick **26.88 秒**、12×720 **15.11 秒**、两者 `state_hash=0e37f14e…`、28 alive / 0 出生 / 0 死亡 / 4,069 实时事件 / 8,536 档案；第二年 **27 alive / 1 死 / 1 条 `Natural`（tick 9696）**，不再有 R16 的 tick 8640 集中 `OldAge`。年龄别表逐日累加得 period e0=**84.07 岁**（BFS 84.2，差 0.13），98 不是“人均寿命 98”。六臂 alive/births/deaths、逐地点死亡、粮食与运输逐位不变（trade_off 752/0/248，其余 1000/0/0），只重钉六条 `state_hash`，band 未动。仍无疾病/意外概率、`seir.died` 合并、分年龄生育/婴儿/孕产妇死亡与多年回放，D2 不变；见 [R17 验收](../jobs/r17-lifespan-cap/verification.md)。**R18（2026-11-29）**：默认自然死亡改为命理寿元——四柱定命基（`84 + 2*support - drain - balance`，夹 40..=95），大运（10 岁起运、10 年一步、年干阴阳定顺逆）与流年、已兑现锚点修正，最终夹 1..=98，到期写 `DeathCause::Fate=7`；UN WPP 2024 年龄别表退出默认路径，只保留为参照/诊断。默认世界历改为 **365 天**（`DEFAULT_DAYS_PER_YEAR=365`，季节/学年/创伤/外交季界/地下城期限主要按 365；`customs`/`underworld`/`is_season_start` 仍有 90/91 日残差，见 R18 verification §8.3；366 由内容包声明）。默认年 one-shot 8,760 tick **24.37 秒**、12×730 分块 **17.19 秒**、`state_hash=42c79d1a…`、28 alive / 0 出生 / 0 死亡 / 8,680 档案；续跑越过 tick 17,520 后档案出现 1 条 `Fate`，五年探针 27 alive / 1 死 / `state_hash=90d9a235…`。六臂 `trade_off=746/0/254`、其余 `988/0/12`（12 条为 `Fate`），band 宽度未改；`frontier_share_percent` 90→50 并在基线文件写明原因，饥荒削减仍由 `frontier_deaths_reduction_percent=10` 守。命基锚点从 65 调到 84，是因为首版命基均值约 62 岁，六臂 census（每臂 1,000 人、1,000 tick）出现 161 条 `Fate`（五臂 839/161，`trade_off` 669/331）；锚点 84 对回 R17 的 e0=84.07 后，五臂降到 988/12，`trade_off` 746/254。命理规则是作者设定（SEEDED），不是典籍/现实校准，D2 不变；见 [R18 验收](../jobs/r18-fate-lifespan/verification.md)。**R19（2026-11-29）**：每个 being 出生/入世同一 tick 写 `BirthRecord`（出生日/时/分、性别、父母、祖德、四柱），`Society.births`、`SchemaVersion` 25→26；新生儿由 `PopulationSystem` 在同一 change set 先 `AddBeing` 后 `SetBeingBirth`，父母必须已有台账；开局 28 人为开局既有居民（父母没有进入本世界人口表，但出生时刻与四柱完整；祖德按未知中性记 0），性别按种子/id 摘要；性别按父母十六字 + 子女流年二字 + 祖德（纯阳反女/纯阴反男、九阳九阴 XOR）；祖德父母均值 + 已兑现锚点均值，夹 ±100。默认年 one-shot 23.22 秒 / 12×730 同 `state_hash=e3d41350…` / 28 alive / 0 出生 / 0 死 / 8,680 档案，第二年 `d8fe8d62…`，五年 `f9a635c1…` / 27 alive / 1 死；六臂 `trade_off 746/0/254`、其余 `988/0/12`，只重钉六条哈希；默认一年 0 出生，闭环由单测与高出生率夹具证明；D2 不变；见 [R19 验收](../jobs/r19-birth-fate/verification.md)。**R20（2026-11-29）**：开局人口成为世界初始化参数——`worldctl new --beings <n>` 选总人数，`--region <name>[,<name>...]` 选 Region（空=全部 14 个 Location）；`app-api::materialise::StartPopulation` 按现实参照的年龄金字塔（`aging::initial_life`）生成既有居民，四柱仍由出生时刻自动排出，不接受外部八字；不传参数仍走 R19 固定 28 人路径，初始 `8356c413…` 与一年 `e3d41350…` 逐位不变。显式 `--beings 28` 也回到同一哈希；3 人 / 28 人 / 1000 人各跑 1,000 tick 与一年：3 人 3 alive（一年 `e43258a7…`）、28 人 28 alive（一年 `e3d41350…`）、1000 人 1,000 tick 988 alive / 一年 997 alive / 1,009 being（9 出生、12 死，`a3f5e817…`）；1000 人一年 123.07 秒。**仍不能判 D3**：没有真实城市/地区命名层、家庭/婚姻/抚养/继承，1000 人世界只是“能跑”不是“能繁荣”；`census` 诊断路径仍不写出生台账。见 [R20 验收](../jobs/r20-start-population/verification.md)。**R23（2026-11-29）**：SEIR 病死并入死亡账本——`seir_system` 仍只写 `seir.died`，不碰 `Being.alive`；`AgingSystem` 在下一个日界扫描已提交的 `seir.died`，对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died` 与 `being.death_cause=Disease(6)`，同一 subject 只收口一次；因此 `seir.died` 不再永久悬空，但一天延迟是已知代价。默认 28 人一年 8,760 tick 实测 `state_hash=8e8aa361…`、28 alive / 28 being / 0 出生 / 0 死亡，`seir.census` 102 条，实时窗口内无 `seir.exposed/infectious/recovered/died`；补审 `narrative-archive.bin` 5,599 条发现有 6 条 SEIR 转移（2 例轻症，tick 0/43 暴露、26/48 发病、97/121 康复），0 条 `seir.died`，所以疾病的真实默认证据是 **2 例轻症、0 疾病死亡**，收口路径由 `aging_system` 的 `a_seir_death_is_settled...` 夹具证明。`SchemaVersion` 仍 27，不新增系统；全量 **3,899 passed**。D2 不变。见 [R23 验收](../jobs/r23-seir-death-ledger/verification.md)。**R24（2026-11-29）**：`BirthRow` 追加只读 `household: HouseholdSummary | null`，由同一批 `BirthRecord` 派生户内成员数（含死者）、存活数、推定户主（存活成员中出生日最早）与存活成员当前最常见地点；不建 `Household` 实体、不改 schema/快照/RNG/tick。Studio 出生列显示“户 N（A 存活 / M 出生）”与“推定户主 / 当前多住”，明确不是真实户主/住址。真实 28 人同 seed 一年 `state_hash=8e8aa361…`（与 R23 逐位一致）、`being_list` 28 行全部有摘要、14 户各 2 人、响应 19,826 字节；全量 201 段 / 3,900 passed。D2 不变，见 [R24 验收](../jobs/r24-household-summary/verification.md)。**R25（2026-11-29）**：默认出生仍以 9‰/年总锚点抽一次，但母亲不再按 id 轮流，而是按 UN WPP 2024 瑞士 7 段年龄别生育率（15–19 1.5‰、20–24 19.7‰、25–29 72.1‰、30–34 111.0‰、35–39 68.0‰、40–44 15.3‰、45–49 1.4‰）加权；总出生率不变，父亲仍按 `day_index+slot`。新增 `aging::annual_fertility_rate_per_million`、`fertility_weight`、`weighted_index` 与 JSON 参照；六臂 1,000 tick 六条哈希/计数/粮食/运输逐位未动（出生为 0），全量 **201 段 / 3,904 passed**。仍无婴儿/孕产妇死亡、婚姻、户实体与多年回放，D2 不变；见 [R25 验收](../jobs/r25-age-specific-fertility/verification.md)。**R29（2026-11-29）**：`WorldState` 末尾追加 `health`（免疫到期表），schema 30→31；SEIR 免疫改为“当前活跃病例 + 未到期免疫者”，不再用历史转移当终身免疫；分年龄 CFR 五档（0–4 10bp、5–17 2bp、18–49 5bp、50–64 15bp、65+ 60bp），治疗位按地点 `medical_level` 折减 CFR 至 40%；暴露降精力 1,500bp；孕产妇死亡 `Maternal=8`（MMR 5/100000）与婴儿死亡 `Infant=9`（NMR 2.4/1000 折日）进入死亡账本。真实 28 人 seed 1 一年 `e15625d4…`、28 alive / 0 出生 / 0 死、`health` 全零、归档无 SEIR；1000 人 1,000 tick `645f9d1f…`、1001 being / 986 alive、41 活跃病例（33 E + 8 I）、98 免疫、1 在治，疾病/孕产妇/婴儿死亡 0；两档 replay 无分叉。六臂计数/逐地点/粮食/运输逐位未变，只重钉六条 hash；`just test-population` 170.4 秒 exit 0。仍 D2：CFR/MMR/NMR 是 D2 参数，不是年龄别真实校准；无医院/医生、医疗财政、药品、疫苗/隔离、多种疾病或接触网络；28 人默认年无病例，孕产妇/婴儿路径只由诊断夹具证明。见 [R29 验收](../jobs/r29-disease-medical/verification.md)。**R40（2026-11-30）**：上面 R12 段列的三条遗留逐条有了承接者——8,640 tick 超时由 R13 会话日裁剪与 R19 的 365 天默认年解决（23.22 秒 / 8,760 tick）、5/28 探险死由 R15 关闭默认自动下探解决、分年龄生育/户/疾病由 R25/R26/R27/R29 补上形状；R12 与 R13 因此各按自己范围收口为 passed（见 `docs/13` 两段的「收口复核（R40）」）。CAP-050 仍是**部分**，原因只剩真实生命表、家庭户迁移与多年人口校准（OPEN-44），不是 R12/R13 未收口。**R45（2026-11-30）**：schema 33 下 1000 人一年 `133659c7…`、**995 alive / 1,010 being**、events 58,564 / mutations 38,027,566、归档 12,399 条 / 1,189,588 字节、107 秒（release，含 `new`），与 R32 的 schema 31 读数逐位相同（只换 hash）；12×730 分块同 hash；第 2 年第一天 13 例 79–84 岁批量寿终（`info.health` 全零，判断为 R18 流年切换，未逐条读 `death_cause`）。仍是**部分**：1000 人 × 十年、真实生命表、家庭户迁移未做。**R69（2026-12-01）**：新增只读 `app-api::state_view::demography` 与 `worldctl info.demography`——18 个 5 岁年龄带的存活/死亡、存活者平均/中位年龄、出生台账数、`age_missing`、`unknown_death_cause` 与按码升序的全死因计数；死因读 `being.death_cause` 的 1 字节事件、年龄读 `Life.age_days`，缺失/坏 payload 不猜。对 R66 的 16 个世界读得 8,292 条出生台账 / 8,196 存活 / 96 死 / 年龄缺失 0 / 死因未知 0；死因 Fate 94、Disease 2，死亡年龄 95/96 在 75+（75–79 16、80–84 76、85+ 3），另 1 人在 60–64。**这是终点横截面，不是人年**，只解释 R66 的高 CDR 定位到老年命理收口，不升 D3；`S6-E7a`/`E7e` 仍 D2。**R70（2026-12-01）**：`demography.period` 把 R66 的“初始人口 × 年数”分母换成出生/死亡 tick 的暴露人年——`being.born` payload 读新生儿 id 与 tick、`being.died` 读死者与 tick，开局既有居民读 `BirthRecord.birth_day`（权威出生日；负 tick 保留到窗口起点截断），再按 0/5/…/85 岁切 18 段；16 个世界合计 **8,599.93 暴露人年 / 68 出生 / 96 死亡**，CBR **7.90‰**、CDR **11.16‰**（R66 7.841/11.070，粗略分母只差约 0.8%）；28 人 × 3 年 × 8 为 654.16 人年 / CBR 1.52‰ / CDR 15.28‰，1000 人 × 1 年 × 8 为 7,945.77 人年 / CBR 8.43‰ / CDR 10.82‰。96 死全部在 60+：60–64 1、75–79 16、80–84 76、85+ 3；75–79 死亡率 45.58‰、80–84 290.48‰、85+ 500.00‰，0–59 各带 0。**仍是 0..当前 tick 的单一窗口，不是任意区间、真实生命表或 D3**；`S6-E7a`/`E7e` 仍 D2。**R71（2026-12-01）**：用同一 `demography.period` 把 E7a 补到 **28 人 × 10 年 × 8 seed** 与 **1000 人 × 10 年 × 8 seed**，16/16 世界 ok、逐世界 `period.births/deaths` 与 being 计数对账、`birth_tick_inferred=0`/`death_tick_missing=0`；合计 **79,953.17 暴露人年 / 742 出生 / 941 死亡 / CBR 9.28‰ / CDR 11.76‰**。分臂：28 人档 2,149.06 人年 / 7 出生 / 20 死亡（CBR 3.25‰、CDR 9.30‰，小样本）；1000 人档 77,804.11 人年 / 735 出生 / 921 死亡（CBR 9.44‰、CDR 11.83‰）。死亡构成 Fate 598、War 334、Disease 5、Infant 4；战死只出现在千人档 seed 6（124）与 seed 7（210），把全因 CDR 抬到 23.72‰/34.09‰；剔除战死后千人档 CDR **7.54‰**、合计 **7.59‰**，与瑞士 7.93‰ 同量级。18 个年龄带是**全因**，0–59 各带死亡含战死，不能当自然死亡率；E7a/E7e 仍 D2，D3 仍由用户裁定。见 `jobs/r71-e7a-10y/`。**R72（2026-12-01）**：给 `demography.period` 补“死因 × 18 年龄带”交叉账本与 `natural` 口径（只排除 `War`/`Exploration`，`Hunger` 计入），新增 `natural_deaths`/`natural_cdr_per_1000_x100`/`unknown_death_causes`/`death_age_missing`/`deaths_by_cause` 与逐带 `natural_deaths`/`natural_mortality_per_1000_x100`；对账式 `deaths == 死因合计 + 未知原因 + 缺年龄`、`natural_deaths == 18 带自然死亡合计` 逐世界 pass，16/16 世界 `unknown=0`/`missing=0`。合计 **607 自然死亡 / 自然 CDR 7.59‰**；自然死亡年龄分布 0–4 4、5–59 0（60–64 仅 1）、70–74 14、75–79 137、80–84 254、85+ 197，对应自然死亡率 0.95/4.66/44.50/111.27/263.09‰。用瑞士 2024 年龄别率乘本世界暴露人年，期望自然死亡 **413.26**、实测 **607**、SMR **1.469**；0–4 比值 1.32、5–69 除 60–64 外全 0、70–74 0.33、75–79 1.85、80–84 2.36、85+ 1.84。**合计自然 CDR 与瑞士只差 −0.34‰，但年龄别形状不成立**，所以 E7a 仍 D2、不升 D3；本批只做读数，不改 `AgingSystem` 的命理寿元。证据见 `jobs/r72-e7a-cause-age/`。**R73（2026-12-01）**：默认自然死亡从命理寿元切回 UN WPP 2024 瑞士 22 段年龄别表——`AgingSystem::new()` 对 1 岁及以上按十亿分日概率抽 `Natural`，0 岁仍走 `Infant`，98 岁写 `OldAge`；命理 `Fate` 只保留在显式 `with_fate_lifespan()`，新增 `daily_death_chance_per_billion` 修掉 5–9 岁百万分截断（137/十亿/日）。3 年 × 16 世界矩阵 16/16 ok：**24,530.66 人年 / 234 出生 / 385 死亡 / CBR 9.53‰ / 全因 CDR 15.69‰ / 自然 114 / 自然 CDR 4.64‰ / Fate 0**；自然死亡 0–4 0、5–39 3、40–64 16、65–74 24、75–84 55、85+ 16。瑞士 2024 直接标准化期望 131.99、实测 114、SMR **0.864（0.712–1.038）**；六个粗带中 5 个的 Poisson 区间含 1，但 **85+ 为 16 vs 26.32、比值 0.608（0.347–0.987）不含 1**，按契约 **E7a 仍 D2、不升 D3**；85+ 偏低是组内 85–89 为主、瑞士 85+ 含 90–100+ 且 98 岁上限切掉 100+，不是年龄别表未接上。六臂按新默认重钉后 `just test-population` **171.4 秒 exit 0**，全量 **207 段 / 4,163 passed**；证据见 `jobs/r73-real-age-mortality/`。**R74（2026-12-01）**：把 `demography` 的 18 带拆成 22 段（`0`、`1-4`、`5-9`、…、`85-89`、`90-94`、`95-99`、`100+`），只读重采 R73 的 16 个世界：24,530.66 人年 / 自然 114；22 段直接标准化期望 123.48、SMR **0.923（0.762–1.109）**；五个可判定细带（65–69、70–74、75–79、80–84、85–89）全部含 1，85–89 为 16 vs 17.85（0.896，0.512–1.456）。R73 的 85+ 16 vs 26.32 是旧 18 带把含 90+ 的加权率 143.306‰ 乘到 183.64 人年上，隐含 90+ 也有暴露；实际 90+ 暴露为 0，8.47 个期望落在不存在的 90+ 人口。**按 R74 预注册门禁 E7a 升 D3**；D3 只覆盖有暴露的 0–89 岁，90+ 未观测。E7e 仍 D2。**R75（2026-12-01）**：`HealthView` 补累计感染/康复/SEIR 病死/出生、观察 CFR/MMR/NMR 与 CDC 五档年龄别 CFR；当前默认 16 个十年世界合计 80,904.98 人年 / 6,526 感染 / 8 SEIR 病死 / 710 出生 / 2 婴儿死，发病率 80.660‰（CDC 90.4303，−10.8%）、CFR 12 bp（95% 5.278–24.156，含 13.083）、NMR 2.810‰（95% 0.316–10.170，含 2.4）、65+ 档 78 bp（95% 33.738–154.399，含 90）；按 R75 采数前门禁 `S6-E7e` 升 D3，MMR 因孕产妇死 0 未观测，0–64 四档期望死亡 <5 不判定；整格 `S6-E7` 仍 D2。

<a id="cap-051-01"></a>
## CAP-051 派系、势力强度、继承、家族谱系

- **Job**：0008, **0069**
- **现状**：部分

`Faction` 强度由成员数推导（`STRENGTH_PER_MEMBER_BP=250`）、成员按 `being.id.counter() % factions.len()` 确定性划分（不改 `Being`、不加成员表）、上限 8 个、成派门槛 100 人，8 个派系成员数被钉死。**继承与家族谱系未实现**；代价是"派系集合变动会重排全部成员"（`changing_the_faction_set_reshuffles_every_member` 钉住） JOB-0069：自然层（18/19 系统）在测量路径上不再缺席，`--nature on` 是 census 默认。

<a id="cap-057-01"></a>
## CAP-057 社会发展路径、文明阶段

- **Job**：0008, **0072**
- **现状**：部分

五阶段单向阶梯（`Band→Tribe→Chiefdom→State→Empire`，`>` 严格不可逆，有变异证明）、门槛看人口与科技双条件、`stage_since` 记录、`stage_unlocked(Band)` 恒真已写进契约。**只有一条阶梯，没有多条发展路径**；门槛数值已按 16 个实测世界重定为 50/200/400/650（JOB-0072：旧 `State` 5,000 与 `Empire` 50,000 在 16 个世界里一次都没到达；顶阶 650 由 4/16 个世界到达，实测最大峰值 767）；仍缺：生成器规模装不下几千人、多路径发展未做

<a id="cap-062-01"></a>
## CAP-062 科技、发明、传播、学术、编译

- **Job**：0008, **0065**
- **现状**：部分

八级 `TechNode` 前缀阶梯强制（跨级被 `a_technology_cannot_be_discovered_out_of_order` 拒绝）、`discovered` 是 `BTreeSet`。**传播、学术、版本化作品未实现**；后四阶在本切片只进集合、不影响任何门槛（契约 §4.8 已声明是切片边界） |；**JOB-0065**：该阶梯原先在 `world-sim::society::TechNode` 与 `world-gen::layers::civilization::TechId` 各写一份、八级拼写全不一致（`"Fire"` 对 `"fire"`），现收成 `world-domain::tech::TechNode` 一个类型、两侧 re-export、零转换函数

<a id="cap-007-01"></a>
## CAP-007 世界树、平行世界/人生分叉、世界差异

- **Job**：0004/0006
- **现状**：**未交付**

注册表把 Job 列写成 `0004/0006`，但两个批次都没做它：没有 fork 种子、父子节点、diff。0006 做的是"一个宇宙里的多颗行星"

<a id="cap-019-01"></a>
## CAP-019 世界名称/物种描述等 AI 增强

- **Job**：0005/0006
- **现状**：**未交付**

注册表写 `0005/0006`；命名全部走确定性音节生成器，AI 参与为零

<a id="cap-044-01"></a>
## CAP-044 商业公会、贸易、运输、货币通胀

- **Job**：0007/0008/**0014**, **0055**, **0057**, **0064**, **0066**, **0069**, **0071**, **0077**, **0080**, **0091**, **0104**, **0108**, **0111**, **0112**
- **现状**：部分

`TradeSystem`（id 17，`ResolveDomains`，每 tick）把粮食从过剩市场（`stock > target_stock` 600）运到亏空市场：每路线每 tick ≤ 120 g，每跳损耗 `LOSS_PER_HOP_BP=400`（4%，至少 1 g），公会抽成 `LEVY_PER_HOP_BP=200` 进 `Polity.treasury`，整轮汇总成 32 字节 `trade.clearing` 事件；**同时补齐了 `being.born`（`population_system` 发）与 `being.died`（`needs_system` 发）两个生产者**，此前 `chronicle_system` 的 births/deaths 恒 0。1,000 being × 1,000 tick / seed 1 / `realistic_earth`，关掉 movement 与 forage 使市场成为唯一食物通道：**trade off alive 706 / deaths 312 → trade on alive 759（+7.5%）/ deaths 259（−17%）**，shipped 45,206 g、burned 6,797 g、levy 53,299；同 seed 两跑 `state_hash` 相等（on `f1c4521a…e35e`、off `adbbce2f…`）；门禁级对照 `tests/trade.rs`（240 tick / 40 人，两臂只差这一个系统）control alive=1 → trading alive=40。**JOB-0047 修掉了这四条里的第一条**：需求侧改成读**人**而不是账本——凡是有活人的 location 都是需求点，缺的账本按空账本算；**供给仍只读市场**（没被收上来的粮食运不走，这条不对称由 `only_markets_supply_grain` 钉住）。此前 `ice_cap` 因 `CLIMATE_YIELD_BP[13] = 0` 永远没有收成、永远不建市场，所以**在定义域上**从不可能是目的地——不是概率低，是不可能。改后四臂重测（1,000 being × 1,000 tick / seed 1）：`trade_off` **逐字节不变**（706/18/312，同一 `state_hash`），`trade_on` 759 → **874** alive（births 18 → 65，deaths 259 → 191），`movement_on` 725 → **865**，`world_live` 859 → **962**；冷区合计死亡 309 → **188**（−39.2%），ice_cap 144 → **29**。运力探针（120/240/480 g）证明瓶颈不在吞吐（调大反而略差 874 → 873）。**剩下的三条缺口一条没动**：伪路网（`hops_between` 仍是 region 序号差）、货币通胀、运力标定。人口基线 `tests/population/baseline.json` 四臂全部重测，`tundra` 单独比例下限从 25% 降为 **0** 并在 `tundra_reason` 里写明原因（冰原救活后幸存者改在 tundra 之间流动，单点比例不再测同一件事），该主张改由冷区合计承担（39.2% vs 10% 下限）。见 `jobs/JOB-0047-trade-demand-sites/verification.md`。**缺口（判『部分』的四条，第一条是首要理由）**：①**没有市场的地点贸易到不了** —— ice_cap 两地点在两臂里都死 144 人、完全相同，因为 `CLIMATE_YIELD_BP[13]=0` 使那里永无 harvest、永无台账，而贸易只遍历既有 market；②`hops` 是 region 序号差的**伪度量，不是图级路网**（无坐标、无邻接、无车次）；③**货币通胀完全未建模**（只有 levy→treasury，没有钱包、没有价格指数）；④运力常量 120 g 未标定。**JOB-0054 补掉了「单点而非参数扫描」这一半**：新增第五臂 `forage_only` 与跨 seed 扫描（5 臂 × 5 seed），并把结论写实——既有两条断言是 **seed 依赖的**：seed 1/2/3/5 分别削减 39.2%/42.3%/34.2%/30.3%，**seed 4 是 0.0%**（`trade_on` 与 `trade_off` 同为 731 alive、同为 142 个 ice_cap 死亡，而该 seed 下 `forage_only` 781、`world_live` 845 能活）；已排除「贸易没跑」（27,665 g）与「货没送到」（冷区市场 583 g）。**band 未放宽、门禁仍在 seed 1**。剩下的「只测 realistic_earth、只测 5 个 seed」仍是缺口。结构性病根已消除（JOB-0007 的 1.71× 过剩现在能被搬运），但 off 臂 312 死里仍有 309（99%）落在同一批 6 个冷/穷地点，on 臂只把 tundra 117→75、continental_dry 48→37。见 `jobs/JOB-0014-inter-region-trade/verification.md`, **0047**。**JOB-0064 换掉了缺口②的度量**：`hops_between` 不再读 region 序号差，改读 `Region.x`/`Region.y` —— 气候层在生成期给每个气候带的确定性格点（`(纬度带序号, 离海列)`，不取随机点），路距是格点曼哈顿距离，`1 + clamp(距离, 1, MAX_EXTRA_HOPS)`；代价是 `CURRENT_GENERATOR_VERSION` 1→2、`SchemaVersion` 5→6、33 世界金样与 44 kernel 向量重生成、五臂按双因子对照重钉。**归因是双因子对照做出来的**：只加坐标、保留旧序号度量时五臂计数器**逐项不变**（706/874/865/962/907），只换度量才动（trade_on 874→873、movement_on 865→856 且死亡 181→187、world_live 962→961、forage_only 907→906，trade_off 一动不动）。跨 seed 1–6：两个 seed 存活不变、三个 ±1~2、seed 4 多活 4 人（731→735）。**但 `docs/11` §7.2 先定的判据未达成并记为失败**：seed 1–6 上没有一个地点「从无粮变成有粮」，因为两种度量都被 `MAX_EXTRA_HOPS` 封顶，「能不能送到」从来不是路网决定的，被决定的只是成本。**剩下的三条缺口**：①没有市场的地点仍然贸易到不了；③货币通胀仍未建模（JOB-0055 只做了指数与供应量的读数，没有钱包）；④运力 120 g 的标定是在旧度量下做的，未在新度量下重测。见 `jobs/JOB-0064-world-grid-and-roads/verification.md` JOB-0066 补上座位约束：`Forage`/`Move` 与自然层迁徙都按「人均粮 + 空位」选择目的地，最大站点占比 88.9% → 8.99%，`world_live` 死亡回到 106；**`Forage` 无库存仍缓解饥饿未修**。 JOB-0069 把自然层真正注册进 census 的注册表（`--nature on` 成为默认），人口数字第一次来自「有人玩的世界」；自然层的免费食物下限因此暴露为 G5 的前置债。 **JOB-0071 把「食物到底是不是约束」这件事测清楚了**：CensusOnly 臂上两个免费午餐（自然层每 tick 把 `Location.food_stock` 抬到 `target_stock` 的下限语义、以及`REST_HUNGER_RELIEF` 恰等于 `HUNGER_PER_TICK` 造成的「休息即可不饿」循环）都已定价，`nature_live` 的死亡从 **0 → 21**，六臂全部重钉（band 宽度与理由未动）；贸易消融在改后仍成立（关掉 695 alive / 323 dead，打开 863 / 208）。见 `jobs/JOB-0071-priced-free-lunches/verification.md`。 2026-11-21（JOB-0077）：市场开设规则与钱包落地（`crates/world-sim/src/charter.rs`：承载 ≥ 64 g 且居民 ≥ 4 才挂牌，纯函数、只看已提交状态、幂等键是 `Market::chartered_at` 而不是账本；`Economy.purses` 让居民有了第二个钱袋），`SchemaVersion` 7→8。**仍未做**：120 g 运力在新路网下重测；另记一条已知瑕疵——市场按 `consumed_last × price` 无条件抽税，首 tick 无人付钱却仍收税发电，等于平白印钞，修它要动成交语义与人口曲线。 JOB-0080 关掉了「同一笔交易两次进账」：`market_system` 不再按 `consumed_last × price` 二次记国库，只把工资从国库搬进钱包（国库付不起就不发）；界面 576 tick 凭空 +95,040 的暴涨 有门禁钉住（`tests/population/tests/money.rs`，600 tick 实测 6,873、上限 14,000、故障态约 99,000）。剩下的慢速印钞（抽税靠新钱、商队抽成与罚金各自印钱、无回收口）是设计取舍，见 `docs/09` OPEN-26 §2.3。 2026-11-22（JOB-0091）：社交移动不再追人群之后交易更密，同一份代码的货币增长从 12,340 抬到 **18,807**/600 tick（注入双重入账是 109,615），门禁天花板按 35,000 重定并写明理由；人口六臂里 `movement_on` 864/74/210、`world_live` 893/10/117、`nature_live` 790/18/228 已重钉。2026-11-24（JOB-0104）：**运力第一次有载具与燃料**——世界里有落成的载具作品（板车 200 / 船 600 / 飞机 300 载重）时，`logistics_system`（49）接管物流：按「作品容量 × 完好度」装**所有货**（不再只搬粮）、运到缺口加权最大的地点，一趟烧载重 2% 的木炭（至少 1 克），没炭硬跑掉 500 点完好度、车越旧拉得越少；没载具时退回 `trade_system` 的肩挑（120 克、只搬粮）。六组对照的运输读数**逐位不变**（四个对照臂没有载具），所以这条换轨只在有车的世界里生效。**仍缺**：没有在途状态（车一趟立刻到）、没有仓储搬运（仓容只拦超量，不产生搬运动机）、载重 200 克仍比真板车小三个数量级。 2026-11-25（JOB-0108）：**货币层第一次守恒**——饭钱按市场税率抽一份进国库、余额按技能权重发给本地在职者；商队抽成改成向出发地居民钱包真收、扣到见底为止；罚金从当事人钱包扣；贪官未查获的赃款进自己钱包。世界开局给每个居民一笔 1,000 文的钱包（全世界唯一的造币点），此后 600 tick 货币总量增长**恰好为 0**（`tests/population/tests/money.rs`）。六组对照只有 `levy` 一列变（trade_on 6,754→1,373、movement_on 6,695→1,367、forage_only 6,773→206、world_live 6,661→83、nature_live 6,991→1,271），人口与物资读数一位不动——旧数字是「运量×价×税率」算出来的名义额，新数字才是真收得到的。**仍缺**：没有货币回收口、新生儿不带钱包、没有汇率，且 OPEN-27 的「第一个 tick 白吃」原样保留。2026-11-25（JOB-0111）：钱开始在两代人之间转。孩子出生时的钱由同地点育龄长辈出（钱包十分之一、封顶 200 文，长辈太穷就是 0），人死时钱包分给同地点还在世的人、一个继承人也没有才归国库，饿死者的钱包次日补结——全部是转账，一分不印，`tests/population/tests/money.rs` 的「总量增长正好为 0」仍然成立。六组对照里存活/出生/死亡/地点/运量逐位不变，只有抽成上升（`trade_on` 1,373→1,480、`world_live` 83→167）：以前只有开局那一笔钱，花完就断；现在镇上一直有人付得起。**仍缺**：家庭/户实体、抚养义务与遗弃、继承顺序与遗嘱、遗产税、国库的出口在 JOB-0112 补上了：`relief_system`（id 50，`ResolveDomains`，每天一次）从国库拿最多两成，发给「饿度 ≥ 6,000 且钱包 < 30 文」的活人，每人 20 文，钱从国库转进钱包，一分不新印——`tests/population/tests/money.rs` 的「600 tick 内总量增长正好为 0」在救济上线后依然通过。六组对照读数逐位不变（只有 `state_hash` 全换，因为注册表多了一个系统），说明这六组里没有人同时「饿到六成」又「穷到 30 文以下」；这点是**推断**，没逐 tick 统计过发放次数。剩下的缺口：政府采购实物/粮票/限价/价格补贴、地方财政、紧急通道、发放顺序是 id 升序而非最饿优先、四个阈值都是标定值（见 docs/11 §25）。 2026-11-23（JOB-0120）：**剩下八类硬编码规则也进了世界状态**——生育与育龄（育龄存年、天数按 `days_per_year` 现算）、职业权重与五个 `hands_for` 阈值、工资底薪与手艺增长、贸易每跳抽成损耗与额外跳数、迁徙门槛与规模、贪污概率与额度、赈济阈值、畜群承载，全部读 `WorldState.rules`；`SchemaVersion` 19 → 20。六组对照读数**一位没动**（只有六条 `state_hash` 换），因为默认值逐位等于旧常量——这一单证明的是「换规则能改世界」，不是「默认世界变好」。**仍缺**：没有规则集概念（一套世界只能有一套规则）、没有热改通道、校验只挡明显写错的数。

<a id="cap-045-01"></a>
## CAP-045 节庆经济效果

- **Job**：0007/0008
- **现状**：**未交付**

无节庆、无临时增益、无叠加

<a id="cap-046-01"></a>
## CAP-046 蒸汽机械与产业跃迁

- **Job**：0008, **0045**, **0060**, **0061**
- **现状**：部分

`world-sim` 的事实层 `industry/{mod,power,workshop,invention}.rs` + `systems/industry_system.rs`（id 37，1,668 行、20 单测）；四种定长事实 `industry.workshop_founded` 46 B / `workshop_expanded` 29 B / `invention` 32 B / `power_upgrade` 5 B，`from_event` 拒收 kind/长度/闭集码/主体种类/效率越界五类。**没有新增任何 `Mutation` 变体**：四样东西都是「发生在某天的事」，全是 `AppendEvent`，所以 `writes` 只有 `Narrative`——`industry_writes_nothing_but_facts` 逐段比对四个 section 的前后快照。**两道闸门是本批的核心**：科技门槛读既有梯子的 `TechNode::SteamPower`（不另造一套），资源门槛要求 location 同时满足 `food_stock >= 20 g` 与 `population_at >= 3`——旧 `SteamMachineryEngine` **一道门都没有**，建坊只看 50% 骰子。工坊不是实体（`has_entity` 不认识它），所以建坊/扩建挂 location，发明挂 inventor，动力等级挂 `world_subject()`。阶梯只许上行（`climb` 拒收不高于当前的记录、`current()` 取最后一条），升级价钱是旧引擎的 `level.code() * 3`。冲突集 483→**523**，测试 837→**870**（28 target），变异 **9/9 真红**（含五条 relaxation 型）。**取证发现**：旧引擎文件头注释承诺 emit 三个 `steam.*` 事件，全文却没有任何 `emit` 调用（同类死订阅事故已两次）。**缺口**：无界面/无投影/无 app-api 路由；未接 `world-ai`；**发明不改变任何产量**（`efficiency_bp` 是装饰值，`production_system` 不读它）；建坊不花粮食（`MIN_FOOD_FOR_WORKSHOP` 是门槛不是支付）；`train_milestone` 的 30% 分支常量保留了但**没有生产者**（本仓无训练里程碑事件）；无旧引擎等价性；`Economy` 被声明为 reads 但本批实际没读它（过度声明）；单 seed、无 fuzz、无跨平台、`Narrative::events` 仍无裁剪；JOB-0060 使其经 `world_layer_view`（`LayerKind::Industry`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-048-01"></a>
## CAP-048 聚落实体：场所、物资、个体、器物履历

- **Job**：0007, **0096**, **0097**, **0100**, **0102**, **0103**, **0104**, **0107**, **0109**, **0110**, **0116**, **0117**, **0118**, **0119**
- **现状**：部分

场所（`Location`）与物资（市场账本）早就有；JOB-0096 补上了**地块**（`Parcel`：种类/面积/持有人/租金/改良/欠租）与**建筑**（`Structure`：作品号/完好度/施工进度/落成 tick/仓内物资），两者都是带 `EntityId` 的实体、都住在 `WorldState.material` 里，施工只由居民在仿真里完成，生成器一块地一栋房都不摆。**仍缺**：器物的个体履历（一件东西从谁手里到谁手里）、仓容上限的强制（粮仓的 `capacity` 记在作品定义里，尚未拦入库）。JOB-0097 补上了**个体这一段**：每个居民有职业、工作地点与住所（存在 `Society.roles` 同位表里，`Being` 一个字段没加），住所只认 `kind == dwelling` 的建筑、按容量发床位；工资只发给在职者并按技能加权 JOB-0098 让物资第一次有量纲（一个库存单位多少公斤），仓容强制仍等 JOB-0104。 JOB-0100 让建筑有了生命周期：完好度每天折旧（寿命从工期推出来），掉到 7,000 基点以下由泥瓦匠从本地市场扣料修回，床位按完好度打折，掉到零就清出状态——「资产」第一次有持有成本。JOB-0102 补上了**田地**（`Field`：所在 `ARABLE` 地块、作物号、面积、生长进度、收割次数）：田是实体、也住在 `WorldState.material` 里，由 `farming_system` 在仿真里开与收，生成器同样不种地——「地怎么长东西」第一次进入状态而不是一条公式。JOB-0103 补上了**畜群**（`Herd`：所在 `PASTURE` 地块、品种号、头数、体况、吃饱程度、年龄）：畜群也是实体、也住在 `WorldState.material` 里，由 `husbandry_system` 在仿真里开群、喂养、出产与出栏，生成器一头牲畜都不放——「牧场里有多少张嘴」第一次成为状态。JOB-0104 补上了**矿脉**（`Deposit`：所在 `MINE` 地块、货种、储量、已采量）与**载具**（`Vehicle`：派生自哪座作品、停在哪儿、货舱、完好度）：矿脉让「地下有多少矿」第一次成为状态，采空之后那块矿地只剩石头；载具让「有多少运力」从公式变成可以数出来的东西——一座落成的板车棚派生出唯一一辆车，载重随完好度打折。**仓容上限这一次真的拦住了**：`SetStructureStores` 按作品的 `capacity` 拒收超量（粮仓 2,000 克、工坊与磨坊 0），`SetVehicleCargo` 同样按载重拦。**仍缺**：器物履历仍空（一件东西从谁手里到谁手里）、仓储只拦不搬。 JOB-0107 让这些东西**第一次能被看见**：后端多了第五层读口 `StateLayerKind::Material`（`state_view/material.rs` 一遍扫完地块/建筑/田块/畜群/矿脉/载具六张表，给出按 region 与按 location 的计数行，加六类按 code 分组的明细行与十三个全局总量），前端多了「物质」标签页（总览指标、地区与地点计数、六类明细）、经济页的「货物目录」表（基准价与每吨价，`mass_kg_per_unit == 0` 写「质量未知」而不是 0 元）、地图上的物质图层，以及按作品种类分组并附田块与畜群的地点内部面板。**仍缺**：物质层是只读快照不推流。

JOB-0116 让**车要花时间才能到**：`Vehicle` 多了 `in_transit`（从哪来、去哪、哪一 tick 到），出发用 `DepartVehicle`（起点必须是车当前所在地、到站 tick 必须晚于当前、总重不许超载重），到站用 `SetVehicleArrived`——只有到站那一笔才把 `location` 挪过去，所以车在路上时状态里它还在出发地，货已经装上车。一趟路同 region 一天、跨 region 两到三天（`1 + 曼哈顿距离` 钳 1..=3），燃料与磨损在**出发时**一次结清，掉了完好度就按新载重削一遍货。**仍缺**：路上不可见（地图与事件流都不读 `in_transit`，`material.vehicle_moved` 至今没发）、空车不返程、六组对照里一辆车都没有所以这条路径没有端到端门禁。

JOB-0118 让物质实体**第一次真的进编年**：`has_entity` 认了 material 六张表，`place_of` 补了六个分臂（这六种实体自己记着 `location`，事件地点由内核按当时状态记下），施工、维护、耕作、畜牧、开采、运输六个系统开始发事件——落成、修葺、倒塌、收成、添口、出栏、死光、采空、上路、到站共十种。器物履历因此第一次查得到东西，`event_kind_name` 补了十个中文名。**仍缺**：创建那一刻不记（开地、开矿、开田、开群、造车都不发事件），所以刚物化的世界查物质实体仍是空履历；事件没有实体索引，归档只能顺序扫；没有因果链（`caused_by` 仍空）；只有这十种变化被记。

JOB-0119 让**分组能点开、字段错位能被抓住**：每个物质实体行多了 `group_code`（与分组行的键逐字相同），地点面板与地点内部面板的分组列改成可展开按钮，展开后逐个列出个体并可点开查履历；前端解码器新增只对物质层生效的逐行字段核对（这一层是唯一把行拿去下钻的层）。**仍缺**：只到「种类 + 分组码」两层，没有排序与筛选；其余四层仍是浅校验。

JOB-0117 让**点开一个镇子看到的是这个镇子的东西**：`LocationMaterialRow` 追加三份只统计本地点的分组（建筑按作品种类、田块按作物、畜群按品种，都按 code 升序，复用已有的行类型所以没有新增导出类型），地点面板改读行内分组，总览页仍读全世界那一份；另外加了 ≤900px 的媒体查询，把每格压成一列、字号与间距降一档、地图里的 SVG 文字反而抬一档，一个计数都不隐藏。**仍缺**：窄屏只按 CSS 推过没在真实视口看过、行内字段不参与前端解码校验（缺了只会显示「宿主没有提供」而不是报错）、分组只到种类不到个体。
JOB-0109 补上了**器物履历的读口**：给定世界与实体 id，返回它经历过什么——三条来源合并（内存事件标 `live`、已归档的更早事件标 `archive`、状态里自带 tick 的事实标 `state`），一律 tick 倒序，每行带中文种类名、一句摘要与地点。`limit` 默认 100 上限 1000（越界报错不夹边界），实体不存在**报错而不是给空数组**（`unknown-entity`），有一段读不到时 `coverage` 给 `partial` 并在 `notes` 里写明是哪一段。物质读模型同时加了 `LocationMaterialRow.entities`，地点面板里每件器物都能点开看自己的履历。**如实说明**：物质六张表在事件日志里结构上不可能出现（内核 `has_entity` 不认它们、十个物质系统一条事件都不发），所以地块/田块/畜群/矿脉/载具的履历通常 0 行——界面把「查到了但还没记到它做过什么」与「读不出来」写成两句不同的话，没有编造任何一行。

JOB-0110 让**仓不只是拦，还能装**：车到站卸货时先把「有营养且不腐坏」的货放进目的地已落成的粮仓（一 tick 一座仓只写一笔），超出容量的才进市场账本；城镇吃饭时市场不够就吃仓里的，仓粮按货物基准价计价、不许零元白吃。**仍缺**：没人主动往仓里补货（只靠车路过）、仓没有主人分账（货款照旧按税加工钱分）、仓粮在市场上不可见（不计 `consumed_last`）。

<a id="cap-013-02"></a>
## CAP-013 物种、食物网、栖息地、智慧种（生态侧）

- **Job**：0003/0007
- **现状**：部分

JOB-0003 写了「物化食物网属 JOB-0007 生态域」，但 JOB-0007 **没有**物化它：`Economy` 只有商品与配方，没有物种间捕食关系。这条欠账仍挂着

<a id="cap-078-01"></a>
## CAP-078 日常编年、日志、聊天、群聊、Copilot

- **Job**：0011, **0033**
- **现状**：部分

`agent-runtime` 纯逻辑侧（零 IO、零时钟、零随机）：`chronicle.rs`（`ChronicleWindow`/`DailyChronicle`，按 tick 归并、**512 条有界**、每 tick 至多 16 facts、同 tick 内按 `FactKind` 声明序 + `EntityId` + 文本规范排序）、`group_chat.rs`（成员/轮次/发言有界：16 成员 / 64 轮 / 256 消息 / 1024 B 文本，离场与禁言状态机、轮转确定性、校验顺序「房间→成员→状态→回合」被测试钉住）、`copilot.rs`（提案 + 引用来源 + 越权即拒，复用 `CapabilityRegistry::adjudicate` + `CapabilityAuditLog`，**未声明工具直接拒绝且不伪造审计**，「已执行提案」在任何其它检查之前被拒）。21 个新常量、45 条封闭错误码（编年 7 / 群聊 17 / Copilot 13 / 满意度 8，`ALL` 全可达）。缺口：**app-api 路由、studio UI、world-sim tick 接线、模型调用与离线模板降级文案、持久化全未做**（本 crate `io_free: true`，落盘必须由调用方注入）

<a id="cap-080-01"></a>
## CAP-080 成长记录与训练数据收集

- **Job**：0012, **0034**, **0063**, **0067**, **0070**, **0075**, **0079**
- **现状**：部分

`services/training` 训练服务侧：`redact.py`（**7 条封闭脱敏规则**：字段白名单、名称词典→`[being]`/`[place]`/`[world]`、邮箱、URL、文件系统路径、32/64 hex、密钥令牌；`RedactionOutcome` 只有 `(text, applied)`，**没有反向表**，`being_anon` 由 128-bit id 派生、salt 永不落盘），`growth.py`（`growth-export`/`growth-verify` 两个子命令；每条样本 13 个 provenance 字段 + **3 层 SHA-256**：`input_hash` 绑脱敏后的生成输入、`sample_hash` 只覆盖产物可重算部分、`dataset_hash` 绑文件字节；`growth-verify` 退出 1 = 漂移）。测试 266 → **391 passed**（+125）。缺口（2026-11-20 更新）：~~app-api 侧没有成长事件写入方、日志格式未与 `world-store` 布局对齐~~ —— **已由 JOB-0063 关闭**：`app-api::growth` 从 `narrative.sqlite` 投影出 `worlds/<wid>/growth/journal.jsonl` + `names.json`，真实档案喂给 Python 侧得 3 样本、`growth-verify` 七项检查全 true、两侧 `dataset_hash` 相同。**仍缺**：没有 `reflection` 生产者、`quality` 是常量 `0.5`、无 UI 入口、日志随叙述库无界增长；脱敏漏检率无对照集、性能未测、样本训练价值未评估；**JOB-0067**：成长面板上线，四态（written/empty_store/nothing_to_write/no_store）各有测试 JOB-0070：叙事面板能区分「读被截断」「记录被改过」「库读不出来」与「世界确实没写」，并把上限与总数写在屏幕上。 **2026-11-21（JOB-0075）界面这一侧补齐**：成长样本流（`apps/studio/src/growth/**`）、卡片抽屉与导出/导入接线、诊断指标摘要与动作日志；报告 v2 的 `units` 块在模型页可读。缺口不变：无 reflection 回合、`quality` 恒为 `QUALITY_UNASSESSED`。

<a id="cap-098-01"></a>
## CAP-098 AI 世界生成工具：schema 提案、预览、确认后创建

- **Job**：0003, 0011
- **现状**：未交付

内容包是人工整理的 `assets/content/**`，没有 AI 生成工具；归 JOB-0011

<a id="cap-114-01"></a>
## CAP-114 系统资源、服务状态、日志、诊断

- **Job**：0001, 0013
- **现状**：部分

结构化日志与 correlation id 在 0001；**资源采样、脱敏、导出属 JOB-0013**（JOB-0030 补齐：`.wcdiag` 目录包（`diagnostics.json` + `manifest.json`，逐文件 sha256、`content_hash` 绑自身 `files[]`、**无时间戳/无 tick/无 world_id**）、单点脱敏 `scrub()`（逐字段 + 整份序列化字节各过一遍再重新解析）、staging + 单次 `rename` 原子落盘、写后自校验与读回校验；`diagnostics.enabled` 进程级开关（`WORLDCREATION_DIAGNOSTICS` 覆盖，关闭时计数停、导出拒`diagnostics-disabled`，但错误环仍记录）；7 条拒绝码闭集；宿主第 17 条 IPC `export_diagnostics`。**剩余缺口**：`save.commits` 仍恒 0（真实递增点在 `world_sim::WorldSession::save`，不在 app-api 写作用域，已挂待办）；无 zip 形态；GUI 里未真机点按（宿主 33 条测试覆盖适配器与落盘）；非 Windows 采样未验证。）

<a id="cap-115-01"></a>
## CAP-115 遥测/指标、trace 关联、错误面板

- **Job**：0005, 0013, **0055**, **0057**
- **现状**：部分

`app-api::diagnostics::metrics` 的**八个闭集计数器**（快照只含 `name`+`value`，**没有延迟直方图**，这是刻意的：直方图必然读时钟）与**二十条错误环**（512 字节截断、稳定 wire 错误码、`details` 不入环以免把可变内容带进下一次读；`RecentErrorDto` 只读）。**缺口：生产路径里没有任何 `record()` 调用点（计数器目前只有测试在写）；没有日志层承载 `correlation_id`，所以 trace ↔ 日志 ↔ 错误三者还不能关联；没有错误面板的宿主机命令，前端无数据源（按约定不做假面板）**（JOB-0030 补齐：6 条生命周期算子（`world.list/world.open/projection.query/world.export/world.import/narrative.query`）独立闭集，不动 §4.4 的 8 条 `Metric`；六处生产入口真实埋点（`projection_query_with_correlation_id`/`list_worlds`/`narrative_batch`/`export_world`/`import_world`/`Workspace::projection_query`，wrapper + inner 拆分不改语义），`Err` 分支写错误环；Studio 诊断面板（计数两张表、错误环最新在前、四项采样空值显示「不可用」、导出三态、脚注「不联网上报」）。**剩余缺口**：仍无延迟直方图（冻结闭集只有 name+value）；无按时间窗聚合；前端类型手写未进 `packages/contracts`。）

<a id="cap-101-01"></a>
## CAP-101 规划、计划执行、编排、专家/团队

- **Job**：0011
- **现状**：部分

第二批交付：`Plan`/`Planner` trait、`accept_plan` 作唯一接受校验点（顺序 Empty → TooManySteps → UnknownTool → InputTooLarge）、`MAX_PLAN_STEPS=8`。**缺口：没有任何 LLM 规划器实现**（须放 `app-api`，它才有 `ModelPort`）；`Plan` 从未被真实 agent 循环消费；编排/专家/团队（`crew`、`experts`、`workflowEngine`）全未做

<a id="cap-102-01"></a>
## CAP-102 技能加载、worker、工具注册

- **Job**：0011
- **现状**：部分

`ToolRegistry`（注册即校验 schema，坏 schema 注册期拒绝）+ `ToolSpec`/`AgentTool`/`ToolContext`、`SkillRegistry`/`SkillSpec`/`plan_from_skill`、七个拒绝码全部可达，均有负向证明。**缺口：没有 `agents/workers/*` 那类 worker 进程/协程池；技能只能代码注册，没有从文件或目录动态加载；没有 MCP 工具来源（见 CAP-103）**

<a id="cap-103-01"></a>
## CAP-103 MCP client/launcher

- **Job**：0011, **0022**
- **现状**：部分

JOB-0022 交付了 **stdio MCP 客户端**：新 crate `crates/mcp-client`（14 文件，零新外部依赖，`#![forbid(unsafe_code)]`，全仓唯一的 MCP 进程/管道 IO 归属）——`ServerSpec`（可执行/参数/**环境白名单**/允许目录/允许 host/启动·调用·空闲三超时/帧上限，16 个封闭 `SpecError`）、`jsonrpc.rs` 的 `ResponseRouter`（`id -> waiter`，乱序响应对账）、`StdioLauncher`（`env_clear()` 后逐个注入、显式 `current_dir`、spawn 前后 `ProcessGuard` attach 失败即杀子进程）、`McpClient`（`initialize` 握手与版本协商、`tools/list`、`tools/call`、三超时 kill+reap、崩溃置 `Dead`、`Drop` 杀树）、16 个封闭 wire 码（3 个消息级由 `ends_connection()` 标出）；`agent-runtime::mcp`（`McpServerRegistry`/`McpRegistration`/`McpCallPermit`）在**策略层**接入，注册即走 `CapabilityRegistry::adjudicate`、拒绝复用 `PermissionNotGranted`、每次判定都 append `CapabilityAuditLog`、拒绝后 `len()==0`（无半注册），且 `agent-runtime` 仍 `io_free`（37 文件 0 io hit）。实测：超时预算 250 ms → `elapsed_ms=262 code=CallTimeout state=dead still_running=false`；崩溃 → `ProcessExited` 后 `AlreadyDead`；越权 → `manifest_permission_not_granted: filesystem:scratch`、`denied=2`、`registered after refusal: 0`；子进程环境实测恰为 `["FAKE_MCP_LOG","PATH","SystemRoot"]`、cwd = spec 目录。测试 `mcp-client` **77 passed / 1 ignored**、`agent-runtime` **290 passed**（基线 269），四条变异（超时不杀、越权不拒、删 `env_clear`、崩溃不置 Dead）全真红。**缺口**：真实第三方 MCP server 只有 `#[ignore]` 手测（`WORLDCREATION_MCP_SERVER` env）；无 HTTP/SSE 传输；无 resources 订阅/`sampling`/`roots`/`elicitation`；无多 server 并发；job object 的内核级强杀与 `spawn→attach` 窗口未验证；**不对恶意 server 做 sandbox 是明确非目标**；无 UI/plan 接入。

<a id="cap-104-01"></a>
## CAP-104 审批、ACL、预算、不可信输入隔离

- **Job**：0011
- **现状**：部分

四道闸门全部实装且有变异证明：`Acl` 默认拒绝（允许面只读、消费式构建）、`Approval` 半开窗口 `tick >= expires_at_tick` 即过期并留台账、`Budget::would_exceed` 纯判定且耗尽时计数器不递增、`untrusted` 的字符串 >8 KiB / 嵌套 >16 / 总长上限（显式栈，不递归）。**缺口：没有 OS 级沙箱（旧工程 `security/sandbox.ts`）——子进程能做的事没有任何内核约束；没有审批 UI，审批只能由宿主代码构造；没有按工具细分的预算维度**

<a id="cap-106-01"></a>
## CAP-106 关系型/向量记忆、用户画像

- **Job**：0011
- **现状**：部分

第二批交付：`MemoryStore`（容量 64、单条 ≤512 字节、CJK 安全截断、单调 `sequence`）、五种 `MemoryKind`、`digest()` 覆盖 text/kind/tick。**缺口：不持久化**（进程结束即失）、**无向量存储**、**无用户画像**、**无删除/隔离/重建语义**

<a id="cap-073-01"></a>
## CAP-073 八字、紫微、西占、神煞、合婚、三元

- **Job**：0010, **R18**
- **现状**：部分

`fate-engine::bazi`（四柱 + 五行计数；唯一来源是旧工程**开普勒兜底路径** `baziValidators.ts` 的 `computeKeplerFourPillars`，因为首选路径依赖 npm 包 `lunar-typescript` 而本 crate 依赖冻结）与 `fate-engine::ziwei`（十二宫、命宫/身宫、五行局、紫微与天府布星、十四主星）已交付——但**五行局在引擎内算完即弃、没有进 `FateChart`**（`crates/fate-engine/src/ziwei.rs:162`），`命宫` 只有宫位索引没有支序，所以「八字紫微可导出」这句话目前只对四柱与十二宫星曜成立，`astro` 是**纯整数**的公历↔儒略日↔太阳黄经（µ° 定点，`f64` 不进 `FateChart`）。**缺口：西占（旧 `typesWestern.ts` 的行星相位/宫位）没有移植；神煞、合婚（旧 `shenshaSemantics.ts`）、三元（旧 `sanyuan.ts`）三项完全没有；权威历表向量只有盒内 KAT，没有真实历书的时区/闰月交叉验证**。**R18 追加**：`fate-engine::luck` 已交付大运 `LuckTimeline`、`AnnualPillar`、`annual_pillar(year)`、`advance_pillar` 与 `cycle_index`，固定 10 岁起运、每 10 年一步、九步覆盖到 100 岁；顺逆只看年干阴阳，不按性别（世界没有 Sex 字段，这是 V1 简化）。命理寿元的命基/喜忌/锚点权重在 `world-sim::fate_lifespan`，是作者设定（SEEDED），不改本 CAP 的“部分”判断。 **R19 追加**：出生即四柱——`BirthRecord.bazi` 在出生/入世同一 tick 由 `birth::bazi_for_day` 固化，R18 的“按年龄反推”不再是默认路径；性别由父母四柱十六字 + 子女流年二字 + 祖德决定（《三命通会·子息引例章》引《五行要论》方向），祖德为作者量化；大运顺逆仍只看年干阴阳、不按性别。仍无真实星历/经纬度/真太阳时，不改“部分”。

<a id="cap-105-01"></a>
## CAP-105 Trace、指标、历史、反思、自改进

- **Job**：0011
- **现状**：部分

`TraceKind` 七类 + 冻结 `code()` + 手写规范编码 + `trace_hash`（BLAKE3），每次拒绝都改变摘要、`sequence` 单调无空洞，都有证明。**缺口：只有 trace，没有 metrics/指标聚合、没有 history 查询视图、没有 reflection 与 self-improve （旧 `core/{metrics,history,reflection,selfImprove}.ts` 四项全未移植）；trace 也没有 UI 面板**

<a id="cap-074-01"></a>
## CAP-074 易经起卦、世界卦、卦象映射

- **Job**：0010
- **现状**：部分

`fate-engine::yijing` 掷卦（蓍草四档 3/5/7/1 十六分位、铜钱约 1/8·3/8·3/8·1/8、`mulberry32` 与旧 TS 逐位一致）；**变卦**（`change.rs`：`primal_hex_evolution` 按动爻升序累积翻转成纪元链、`era_hexagram_at` 越界夹取、`situation_verdict` 四种裁决）；**梅花易数**（`meihua.rs`：`CastMoment` 时间起卦用先天数表、`cast_by_numbers` 数字起卦、`cast_meihua_from_seed`）；`world-gen::hexagram` 的 `HexagramFacts` 加 `line_changing`，离散字段按**朱熹变占法**（n<4 取本卦、n≥4 取之卦）、连续字段按 n/6 插值。两 crate 仍**无依赖边**（`HexagramFacts` 是纯握手）。**缺口：朱熹变占法的断辞选取未做（需爻辞文本，`assets/content` 里没有）；Q6 超立方体纪元演化（旧 `hexagramSpace`）、共振乘数（旧 `yijingInfluence`）未移植；卦象仍未接进上层 `generate` 生产路径；`MetaPhysics` 只覆写 6 字段（旧代码整体展开 `DEFAULT_META_PHYSICS`）是已记录的语义差异；命盘导出见 CAP-097（仍缺）**

<a id="cap-079-01"></a>
## CAP-079 角色卡/世界卡、创建、导入、导出

- **Job**：0009, 0013, **0021, 0027, 0052**, **0062**, **0070**
- **现状**：部分

JOB-0013 切片 A 交付了**世界**的导出/导入（`<name>.wcexport/`、清单逐文件 sha256、可重导入且 `state_hash` 保持）；JOB-0021 交付了**卡片库与宿主命令**：`app-api::export::cards` 的 `create_character_card`/`get_character_card`/`export_character_card`/`import_character_card`/`export_world_card`/`import_world_card`，`CARD_SCHEMA_VERSION=1`、`CARD_MANIFEST_SCHEMA_VERSION=1`，落盘 `<world>/cards/character-<card_id>/{card.json,manifest.json}` 与 `<world>/cards/world-card/…`；清单键恰好 `card_id/content_hash/export_kind/files/generator_version/schema_version/world_id` 七个、**无时间戳无 tick**（因此同输入两次导出逐字节相同），`content_hash` 绑定自身 `files[]`，`card_id` 按内容寻址（篡改先触 `card-file-digest-mismatch`、绕过还有 `card-id-mismatch`）；世界卡绑世界、跨世界导入被拒；宿主注册了 5 条卡片 IPC（总数 9→14）。JOB-0027 补上了**第 16 条 IPC `list_character_cards`**（纯读、按 `card_id` 升序、目录不存在返空且不建目录、坏卡保留行并标原因）与 **Studio 角色卡面板**（`apps/studio/src/cards/**`：列表 + 详情 + 五态，详情逐字展示卡片文本不截断，面板明写「卡片是导出物，不是世界状态」；变异 M2 证明坏卡不会被静默跳过、M3 证明详情不截断）。**缺口**：无编辑/删除（改卡=新卡）、**无资源引用**（立绘/头像字段缺失，补齐要升 `CARD_SCHEMA_VERSION`→2）、无批量导出、世界卡导入无宿主 IPC、宿主成功路径无端到端 IPC 测试、卡片路径安全无专属测试。 **JOB-0052 接通了建卡**：宿主早有 `create_character_card` 却**零调用点**，所以界面上每一张可读的卡都是外部工具手写 `cards/` 造出来的；新增表单在本地按 **UTF-8 字节**校验（`守`=3 字节，43 字 = 129 字节 > 128 上限，按字符数算会放行），失败用 `explainCardCreateError` 走冻结的 31 条卡片 reason 词而不是读路径的「查询参数无效」，成功后用回执里的内容派生 `card_id` 并触发列表重读。**仍缺**：另 6 条命令零调用、上限是抄的、无端到端、无撤销。 JOB-0070：角色卡批量导出（逐张独立目录、部分失败不得渲染成成功）；命盘导入控件诚实禁用——Rust 侧没有 `import_fate_chart`。

<a id="cap-093-01"></a>
## CAP-093 资产/文件/世界卡导入导出

- **Job**：0013
- **现状**：部分

路径安全全项落地（绝对路径、`..`、盘符、UNC、符号链接、大小写碰撞、单文件 >512 MiB、总量 >2 GiB 全拒绝，原因码闭集 `path-escape|symlink|case-collision|too-large|not-a-directory`）、资源完整性由 `files[]` sha256 保证、失败导出不碰既有目标。**导出包里只有 `world.wcsnap` 与 `world.json` 两个文件**：`chart/`、`cards/`、`assets/` 目录尚未被任何生产者填充，故「打包美术/命盘等附带资源」这条没被真正走过

<a id="cap-094-01"></a>
## CAP-094 Web/GitHub 工具与外部研究

- **Job**：0011
- **现状**：部分

`agent-runtime::network` 的 `NetworkPolicy` **默认 `Deny`**，`NetworkRule` 只接受 host 形状（精确主机、`.suffix` 后缀、`:*`/`:any`/显式端口），拒 scheme、path、userinfo 与通配；`NetworkTarget::parse` 对每种敌意形式给出**各自的封闭拒绝码**（`UserinfoPresent`、`IpLiteralHost`、`RequestTooLong`、`HostTooLong`、`RuleTooMany`…）；`capability` 模块的 `CapabilitySet`/`CapabilityGrant` 只能收缩（`intersect`）不能加宽，`CapabilityAuditLog` 逐次记录裁定并用 BLAKE3 出 `capability_audit_hash`；runtime 的闸门从 9 步增到 **12 步**，新增第 10 步能力闸（拒绝映射为 `AclDenied` 且 reason 内嵌封闭码）。**缺口：没有任何真实网络调用（`webSearch`/`githubTools` 实体工具不存在）；审计只进内存不落盘、无导出格式；allowlist 不能从配置加载（读文件属宿主层，本 crate 保持 IO-free）；GitHub 专属语义（PR/issue/搜索）全无**

<a id="cap-095-01"></a>
## CAP-095 插件和脚本能力

- **Job**：0011
- **现状**：部分

`agent-runtime::plugin` 的 `PluginManifest::parse(bytes)` 是**纯函数**（不碰文件系统），19 个 `manifest_*` 封闭错误码；`PluginRegistry` 注册即校验「声明 ⊆ 宿主授予」，越权时返回 `PermissionNotGranted` 且**不留半注册**（`registry.is_empty()`）。**缺口：没有脚本执行（无 shell/子进程）、没有沙箱或跨进程隔离的运行时证据、manifest 无签名校验、没有插件生命周期与热加载、没有从磁盘发现插件（发现属宿主层）**

<a id="cap-096-01"></a>
## CAP-096 图像/TTS 生成、角色立绘、场景背景与资产 URL

- **Job**：0011, **0076**
- **现状**：部分

旧工程落点 `features/copilot/tools/imageGen.ts`、`shared/services/assetGeneration.ts`、`assets` router。**一条代码都没有**：`app-api` 与 `agent-runtime` 里没有任何图像或 TTS 客户端、没有资产 URL 生成、没有密钥管理（JOB-0011 只交了工具授权骨架）；注册时的验收项「密钥安全、超时/失败、资产路径、离线提示」一条都还没有落点 2026-11-21（JOB-0076）：协议层与资产层落地（`crates/model-client/src/media/**` 四个文件 + `crates/app-api/src/media/{asset,mod}.rs`），宿主新增 `media_status`/`media_generate` 两条命令，界面新增「媒体」页。**仍未做**：真实端点的往返（本机无凭据，全部测试是桩）、`worldmedia://` 的协议处理器（面板不渲染预览、不播放音频）、世界状态里的资产引用（按契约刻意不存）。

<a id="cap-097-01"></a>
## CAP-097 命盘/报告/世界摘要导出

- **Job**：0010, 0013, **0020**
- **现状**：部分

命盘导出已交付（JOB-0020）：`app-api::export::fate::export_fate_chart` 把一张盘写成 `<world>/exports/fate-<being_id>/chart.json` + `manifest.json`，宿主有第 9 条 IPC `export_fate_chart`。**可复现**：同 `(world_id, being_id)` 在同进程两次与跨进程两次的 `chart.json`/`manifest.json` 逐字节相同（`sha256=ef444bff…c93ddf9` 实测两次相等），清单**没有时间戳也没有 tick 字段**，并被 `the_chart_does_not_change_when_the_world_ticks`（tick 5 vs 900）与 `two_exports_are_byte_identical_and_ignore_the_world_tick` 两条护栏钉住；清单 `content_hash` 绑定自身 `files[]`（删掉绑定会让 10 条测试红）。**安全**：8 种路径逃逸（`..`、`../..`、`C:\\Windows`、UNC、`D:\\evil`、`fate-../../etc`、`/absolute`、`....//`）全部 `reason=path-escape` 且导出根目录不被创建；junction 经真建探针判 `reason=symlink`。**错误码闭集** 9 条（`world-not-found`/`being-not-found`/`being-not-alive`/`destination-not-writable`/`too-large`/`path-escape`/`symlink`/`case-collision`/`not-a-directory`），后五条直接复用 CAP-093 的 `RejectReason` 词表。**缺口：① `五行局`（`five_element_bureau`）与 `命宫` 支序在 `FateChart`/`ZiweiChart` 里根本不存在——`crates/fate-engine/src/ziwei.rs:162` 把 `bureau` 算出来又丢弃，`palaces[0].index` 恒 0 使 `destiny_num` 不可恢复；② 无 UI（桌面端没有入口，只有 IPC/库）；③ 无批量导出与命盘导入；④ 出生输入是确定性代理（`sha256("fate-chart-proxy/1" ‖ world_id ‖ world_seed ‖ being_id)`），世界数据里没有经纬度也没有出生字段，`epoch_name="fate-proxy-solar"` 显式标注，不是真实历法/时区/真太阳时**

<a id="cap-110-01"></a>
## CAP-110 模型扫描、选择、切换、卸载、健康

- **Job**：0005, 0012, **0060**
- **现状**：部分

JOB-0005 交付 sidecar 发现（三级：显式 → 环境变量 → `<data_dir>/models/`）、启动/健康/停止监督、`tools/dev/model-probe`（P50/P95 与 P5 布尔）、`ai_status`/`set_ai_enabled`。**没有模型目录树扫描、没有切换多个模型的 UI、没有卸载**——这些登记在 0012，而 0012 两批切片做的是数据集与训练配置。磁盘空间预检已由 JOB-0016 交付（`model-client::integrity::check_disk_space`），但**全仓没有调用点**，所以它目前只是可用的原子能力，不是 sidecar 的行为；JOB-0060 让侧车进 kill-on-close job 且用内核行为证明 `CREATE_NO_WINDOW` 没丢，降级路径未验

<a id="cap-111-01"></a>
## CAP-111 模型下载、校验、更新

- **Job**：0012, 0016, **0024**, **0055**
- **现状**：部分

`model-client::integrity`（JOB-0016）交付了**本地校验**：`verify_model_file` 比对 size 与 sha256（先比长度、不符即短路）、1 MiB 单缓冲流式哈希（508 MiB 实测 10,797 ms，峰值工作集不随文件增长）、`check_disk_space` 写前预检；JOB-0024 交付了**取文件通道** `model-client::fetch`：`ModelFetcher::{new,with_space_probe,fetch}` 流式下载（256 KiB 块、从不 `read_to_end`）、写前磁盘预检、下完校验 size+sha256 才原子改名、`.part` 续传（只认 206）、`decide_update`/`UpdateVerdict` 四码闭集、进度回调、停顿超时与字节上限、16 变体 `FetchError` 各带 `wire_code()` 与 `keeps_partial_file()`；真实 532,517,120 B 模型 e2e（`#[ignore]`）实测一次性 2.1 s 传输 + 8.9 s 校验、续传自 8 MiB 拉 524,128,512 B，两次落盘 sha256 与源一致。**缺口**：**JOB-0055 已补上调用点**：Studio 下载面板 + `app-api::model` 的单槽与工作线程 + 宿主三条命令；轮询而非事件；字节数走十进制字符串、`fraction_milli` 是千分位；取消后再到的进度不能复活 running；一次只允许一个传输（第二次被拒而非排队）——sidecar 启动 `llama-server` 前并不调 `fetch`/`decide_update`；②无自动更新服务器（manifest 拉取/检查频率/状态上报）；③无 UI 进度条 IPC；④无总超时、无代理/认证/多源镜像、无断点元数据持久化、无并发写锁；https 只在生产路径、测试只覆盖回环 http。

<a id="cap-056-01"></a>
## CAP-056 Being 自主行动、需求、晋升活跃集

- **Job**：0009, **0091**, **0092**
- **现状**：部分

`decide_intent` 七级优先级纯函数（死→Idle；命运锚；饥饿有食→Forage / 无食→Move；精力低→Rest；目标 Belong 且同地 ≥2 人→Socialize；否则 Idle），`cognition_system`(id 15) 每 tick 为本 tick 尚无意图的 being 决策——**离线可动、每人每拍决策确定**（200 tick 零 intake 实测 5264 个非 idle 决策、同种子两跑逐 tick `state_hash` 相等）。**缺口：晋升活跃集（`promotionEngine` 那套「谁进入逐拍模拟」的分层）未实现**，全部存活 being 每 tick 都决策；模型在线路径未接。2026-11-22（JOB-0091）：`Socialize` 的目的地从「全世界最热闹」改成「**本 region 内明显更热闹**」——修前 68% 的移动跨 region、`A→B→A` 抖动 7,277 次，修后 5,785 / 1,884；迟滞常数取绝对值 `SOCIALIZE_CROWD_GAP = 1` 而不是两倍，因为 census 世界里每个站点 70–90 人，倍数规则在那里永远够不上、会把 JOB-0023 依赖的步行通道关死（实测 births 71 == 关掉走路的 71）。**JOB-0092 给移动加了记录**：`movement_system` 每 tick 把走法压成一条 `society.beings_moved` 聚合事件（`total` 记全部、最多 8 条 flow），`GeographyView.flows` 再把它与迁徙折成 30 tick 窗口内的 region 对，地图画成带箭头的虚线——「有人走」第一次在画面上有证据。**JOB-0093 把移动记录改到逐人**：`society.beings_moved` 的负载从「每条事件最多 8 条聚合流」换成 `MAX_STEPS_PER_EVENT = 64` 条 `MovedStep{from, to, being}`（48 字节一步），一个 tick 超过 64 步就拆成多条事件而不是截断，所以历史可以按 `being` 过滤重建一个人的路线。归档代价实测：一条记录 96–115 字节，步行负载比旧聚合格式放大 2.3–4.6 倍，但步行事件只占整卷 0–4%，整卷只涨 0.2–2.3%。见 `jobs/JOB-0091-socialise-without-the-carousel/verification.md`、`jobs/JOB-0092-migration-bounce-and-visible-movement/verification.md` 与 `jobs/JOB-0093-per-being-steps-and-archive-cost/verification.md`。

<a id="cap-075-01"></a>
## CAP-075 命运弧、天道、抉择、人生剧情

- **Job**：0009
- **现状**：部分

`FateAnchor`/`AnchorKind`（Doom/Rise/TurningPoint）已有状态、决策优先级与 `Narrative.anchors`。**缺口：没有任何产生锚的机制**——没有 `SetFateAnchor` 生产者、没有命运弧推进、没有天道/抉择/剧情服务；「AI 只提议、过期/重复可拒绝」这条由 JOB-0005 的 `STALE_PROPOSAL` 与 `intents_decided_at` 让位规则覆盖。JOB-0009 第二批（在线叙事）补上了**文字来源**：模型每次返回 `{intent, text}`，`intent` 走既有提案通道、`text` 只在世界 `Accepted` 之后落旁路 `narrative.sqlite`（键 `(world_id,tick,sequence)`、`text_hash=blake3(text)`、`UNIQUE(world_id,proposal_id)`），四种拒绝码 `STALE_PROPOSAL`/`DUPLICATE_NARRATIVE`/`NARRATIVE_TOO_LARGE`/`NARRATIVE_SCHEMA_INVALID` 都有真机原文

<a id="cap-076-01"></a>
## CAP-076 事件提案、律法提案、世界叙事

- **Job**：0009, **0025**
- **现状**：部分

提案通道（`Society.intents`、`SYSTEM_PROPOSAL_INTAKE=1000`、`STALE_PROPOSAL`/`EXPIRED` 拒绝码、落地走 `SetBeingIntent` 且被 `ApplyError::NotAlive` 挡住死者）在 JOB-0005 交付；结构化 schema 由 `world-domain` 的 18 字节载荷固定。JOB-0009 第二批交付**散文旁路**（`narrative.sqlite`，不进 `WorldState`/`state_hash`，见 CAP-075 行）；JOB-0025 交付**读路径**：`app-api` 的 `narrative_batch` + 宿主第 15 条 IPC `narrative_query`（`world_id`/`tick`/`limit` 三参，`limit` 默认 200、上限 1000 越界夹取）+ Studio 的 `narrative/NarrativePanel.tsx` 面板（空态/有数据/`intact=false` 三态），面板上写明「这里的文字是模型嗓音（旁路存储），不是世界状态」；`intact` 来自 `NarrativeRow::is_intact()` 重算，旁路库缺失时**不返回空列表假装成功**（`INTERNAL` + `reason=NARRATIVE_STORE_UNAVAILABLE`）。测试 `app-api` **271 passed / 1 ignored / 14 target**（基线 255，新增 `tests/narrative_read.rs` 16 条）、宿主 **29 passed**、前端 **207 passed / 14 文件**（基线 167）；四条变异真红（`intact` 恒真、`total` 写成 `rows.len()`、`limit` 不夹取、缺 store 返回空批）。**缺口：律法提案、`NarrativeLayer` 图层、保留/清理策略（旁路只增不删）、导出全无**；`chronicle_system` 仍只写 24 字节结构化摘要；面板无分页器、无 tick 选择器；没有在真 Tauri 应用里点过（前端全 mock、宿主成功路径无端到端）；`packages/contracts` 的 TS 绑定未生成（前端手写类型，漂移只能运行时抓）。

<a id="cap-077-01"></a>
## CAP-077 Being 脑、记忆、知识、信念、情绪、目标、关系

- **Job**：0009
- **现状**：部分

`Mind`（`memories` ≤ `MEMORY_CAP=32` 且超限淘汰、`mood`、`goal`）、`Memory{tick,kind,salience}`、`MemoryKind` 7 变体、`Mood{safety,satiety,belonging}`、`Goal` 4 变体；`minds.keys() ⊆ beings.keys()` 恒真（死者心智保留不回收）。**缺口：无长期人格、`mood` 只被记录不被任何决策读、无知识/信念表示、无关系图、无检索（只有「最近 N 条」）**

<a id="cap-030-01"></a>
## CAP-030 地质、地形、地理、领土

- **Job**：0018, **R28**
- **现状**：部分

站点格 8×N 曼哈顿邻接、6 类地形海拔分带、地形产能→区域容量、领土声明的邻接门控（后写覆盖、可追溯）、资源边界不变量。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **R28（2026-11-29）**：新增独立 `City` 实体（`Physical.cities`，schema 30），地理层级从 `Region→Location` 两级变 `Region→City→Location` 三级；每区域一城、默认 7 城/14 地点，城市覆盖该区全部地点但不跨区，地点仍只挂 region。投影 `CityRow`、`GeographyView.cities`、`LocationRow.city/city_name`、Studio 城市表与 `worldctl info city_count` 已接；15 个气候码各配一座现实参照城市（整数微度，明确“不是世界坐标”）。28 人一年 / 1000 人 1,000 tick 真实世界均 7 城、replay 无分叉；事件/变更计数与 R27 逐位相同。**缺口：矿物/矿脉未实现；城市没有边界、政府、独立财政、人口普查、建城/拆城/迁城与真实经纬度/行政区。** **R76（2026-12-01）** 补了 15 个气候码的现实参照地形剖面，每区域按 `y` 派生低地/内陆/高地与 `elevation_m`/`slope_bp`，运输按高程差加 0–2 跳（`worldctl info.terrain`）。**剩余缺口：没有 DEM 栅格/heightmap，剖面是参照城市局部统计不是世界坐标，跨区路程仍是离散跳数（曼哈顿 + 地形额外跳）而不是真实路网。** 见 [R28 验收](../jobs/r28-city-hierarchy/verification.md)、[R76 验收](../jobs/r76-terrain/verification.md)

<a id="cap-031-01"></a>
## CAP-031 气候、天气、环境退化

- **Job**：0018, **R11b/R11c1/R11c2/R11c3**
- **现状**：部分

四季天气权重表（逐 bp 可证伪）、极端天气概率 `[300,200,200,350]` bp、15 个气候码的温度分档、退化值 `0..100`（30 日静默后每日 −2）。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **缺口：长期变暖趋势未实现；天气不落 state（只能读事件）**。R11b（2026-11-28）把默认日雨频率对齐到 Alptal 48 年日序列；R11c1（2026-11-28）换成 256 天分块二态 Markov；R11c2（2026-11-28）加逐月初始/转移与 Alptal 湿润日 160 桶经验强度，240,000 天逐月湿日 48.59–67.86%（±3pp）、湿润日均 11.30 mm、P99 60.00 mm、最大 160 mm、年雨 2,320.4 mm（+0.99%）；R11c3（2026-11-28）在干段第 15 天起改用 Alptal 15–36 天经验转湿风险，240,000 天最大连旱 **36 天**、平均连旱 3.01 天、湿日 56.20%。证据在 `crates/world-sim/tests/rain_seasonality.rs`、`rain_persistence.rs`、`rain_calibration.rs` 与 `crates/world-sim/CALIBRATION.md` §1.6；R39（2026-11-30）补**分布级回放**：`rain_on` 纯函数采样 8 seed × 6 年 = 17,520 天，湿日率 563.1‰ vs 564.9‰、湿日均 11.2 vs 11.1 mm、P99 59.0 vs 59.9 mm、干段均值 3.1 vs 3.0 天、干段最大 36 vs 36、年雨 2,311.9 vs 2,297.7 mm、12 个月湿日率全部在 ±40‰ 内（`crates/world-sim/tests/rain_distribution_replay.rs`、[jobs/r39](../jobs/r39-hydro-distribution-replay/verification.md)）；**R41（2026-11-30）把 `S6-E3` 升 D3**：裁定「分布级回放 + 机制级可解释」算 D3 回放——值级逐日不可行（引擎 `day_index` 按 365 天/年推进、48 年偏移约 12 天，且随机 Markov 不重演历史），而 `rain_on(state, tick)` 纯函数能对任意 tick 重算并解释当天降雨（「第 N 天为什么」）。`docs/15` 已回填 `S6-E3=D3` 并在 `gap` 写明「回放是分布级、单日不可对照真实日期」；剩余 gap（26–35 天 0‰ 过拟合风险、真实 GIS 流域边界）不影响 D3。口径见 `docs/18-d3-feasibility.md` §3.1 与 [jobs/r41](../jobs/r41-d3-s6e3/contract.md)。

<a id="cap-032-01"></a>
## CAP-032 生态系统：生物量、植物、能量、养分、个体、出生

- **Job**：0018
- **现状**：部分

`Ecology.biomass` 账本、每日 2000 bp 增长并夹紧到容量、出生/转移精确守恒（`AddSpecies` 走独立通道并由运行时自检强制对账）、个体观察纯派生不反写种群真源。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **2026-11-28（R13）**：加 `MAX_SPECIES_IN_WORLD=128` 生命周期名册上限；满时不再出生、亲代保留全部生物量，质量守恒；默认一年 species 1,458→128，见 [R13 验收](../jobs/r13-species-cap-and-default-year/verification.md)。R14 以归档折叠镜像保证生态/生命账本在分块保存后仍读到完整历史，12×720 与 one-shot 的物种、事件、档案一致，见 [R14 验收](../jobs/r14-archive-fold-mirror/verification.md)；仍不升级 D 级。**缺口：** 无独立养分库存（只有营养级能量传递）、无分解者层级；128 是运行期守卫，不是真实多样性

<a id="cap-033-01"></a>
## CAP-033 捕食、兽群、生物行为、受伤

- **Job**：0018
- **现状**：部分

栖息地门控（`shares_habitat`）、命中率随昼夜/追逐/兽群稀释/防御变化（逐 bp）、受伤派生与自愈、hunger 由胃内容物派生。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **缺口：`stress`/`loneliness` 行为状态机未实现**

<a id="cap-034-01"></a>
## CAP-034 灾害、灾变、瘟疫

- **Job**：0018
- **现状**：部分

6 类灾害日概率 `[30,50,40,200,300,5]` bp + 地形/季节/沿海门控、等级→时长/退化/编年史级、oldest-first 幂等折叠（重复 start 无效）、瘟疫启停。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **缺口：兽潮/物种入侵未实现；人口损失常量已实现但**不实际减员**（不抢 `needs_system` 的死亡通道）**

<a id="cap-035-01"></a>
## CAP-035 种族生态、迁徙、混血、文明等级

- **Job**：0018, **0092**, **0093**
- **现状**：部分

迁徙压力 4000 bp + 相邻门控，`from/to/count` 可追溯且 count 之和 == 实际移动条数；混血同栖息地 + 双亲各 12.5% 转移守恒 + 可追溯；文明等级 6 档。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **缺口：等级仅由总生物量派生、无升降记录；`HYBRID_APTITUDE_BONUS_BP` 未被消费**。2026-11-22（JOB-0092）：迁徙不再原路返回——目的地人均食物须 ≥ 2 倍才值得走（`MIGRATION_MIN_GAIN`），且同一对 region 4 天内不许反向再迁（`MIGRATION_RETURN_COOLDOWN_DAYS`）；`realistic_earth` seed 3 / 600 tick 的回流 247 → 12、迁徙 279 → 79，代价是存活 618 → 577。**JOB-0093 把这条取证扩到八个世界**：realistic_earth 1/3/7、ocean_world 5、desert_world 11、ice_world 2、jungle_world 9、high_fantasy 4 各跑 600 tick，合计 315 次迁徙、67 次回流（21.3%，修前单世界 89%）；门禁 `many_worlds_stop_shuttling_too` 钉 45% 比例上限，并用「合计 ≥ 150 次迁徙」「至少 4 个世界有得判」两条下限堵住「世界冻住也能过」。

<a id="cap-036-01"></a>
## CAP-036 生态资源同步与动物个体观察

- **Job**：0018, **0080**
- **现状**：部分

绝对目标同步（幂等、不双计、不超容量、不擦农业收成）、濒危物种不同步、个体观察读模型与兽卡标题。（证据见 [JOB-0018 验收](../jobs/JOB-0018-natural-layer/verification.md)） **缺口：兽卡未接 `app-api` projection wire** JOB-0080 让「营养级」真的接上了：`SpeciesRecord::trophic_code` 曾对 690 个物种全写 0，现在由该物种在所属气候带里的 `TrophicCode` 决定（`TrophicCode::level()`：Producer/Decomposer→0、Primary→1、Secondary→2、Apex→3）；判据是捕食与取食事件第一次出现（`nature.predation 34`、`nature.herbivory 2053`），不是字段被填上。

<a id="cap-052-01"></a>
## CAP-052 法律、犯罪、监禁、执法

- **Job**：0009, **0026**
- **现状**：部分

`law_system`（id 20，`ResolveDomains`，每 tick）采集犯罪成因（饥饿偷窃 → 有产袭击 → 逃税，全部由既有状态派生）、按本地确定性规则裁决（罚金/监禁/无罪；饥饿超 `DESPERATION_HUNGER_BP` 的偷窃判无罪）、把判决与监禁写进事实日志；**每个 `(being, tick, crime)` 只裁决一次**，`LawReview` 复核通道遇已裁决案件只回「已裁决」不再处罚——最小验收「本地裁决可用，AI 复核不重复处罚」已满足，并由变异证明（删守卫后 `reviews must not multiply verdicts: with=60 without=1`）。监禁期间 `production_system` 与 `movement_system` 读 `Narrative` 侧事实把在押者摘出生产与迁徙，出狱后恢复（变异 M2 证明：`left: 28 right: 0`）。（证据见 [JOB-0026 验收](../jobs/JOB-0026-law-and-information/verification.md)） **缺口：无法庭/法条/警察实体；无真实 `world-ai` 复核（只有结构化入口 `LawReview` 与测试替身 `ReviewClerk`，本地裁决是唯一权威）；罚款不入个人账户；配给不追踪个人；无保释/假释/越狱/累犯加重/死刑流放；两个新系统未进任何投影，Studio 看不到判决**

<a id="cap-054-01"></a>
## CAP-054 信息传播、谣言、影响力

- **Job**：0008, **0026**
- **现状**：部分

`information_system`（id 21，`ResolveDomains`，每 tick）每 tick 至多产生一条消息（由饥饿、市场缺口、派系张力派生），沿接触与派系关系有界扩散：每跳最多推进一步、`hops` 上限截断、影响力逐跳定点衰减；**同一个 `(message_id, being)` 只记一次**，故事件流里同一条消息不会每 tick 刷屏——最小验收「传播路径有界、重复不刷屏」已满足，并由变异证明（`nobody_hears_the_same_message_twice` 报 `being AEAA…AC heard message 586857767355016009 twice`）。变异同时暴露两件真事：跳数上限是**两处冗余实现**（只删一处行为不可观测），去重**也是传播边界**（拆掉后触达 12→8）。（证据见 [JOB-0026 验收](../jobs/JOB-0026-law-and-information/verification.md)） **缺口：影响力只是衰减数值，不反作用于意图/声誉/派系；无失真/夸大/辟谣；消息只活 5 tick 窗口、无长期记忆；`contact_system` 每地只取前 8 人配 4 对，单点人口 >8 时消息在内部打转；未进投影/UI**

<a id="cap-053-01"></a>
## CAP-053 教育、心理、死亡级联、医疗

- **Job**：0008, **0032**
- **现状**：部分

`life.ts`（1441 行 / 20 单测）+ `life_cycle_system`（id 22，`ResolveDomains`，每 tick，只写 `Narrative`）：教育八档阶梯只升不降、疾病/创伤 1..=4 闭集码 + `family` 字节、医疗 `prev_visit` 链 4000 tick 可追溯、死亡级联只保留哀悼者与丧亲创伤。缺口：`age` 已由 JOB-0101 的同位表提供，`health`/`mood` 仍无字段**（教育门槛用能量 ≥ 2000 bp、健康用 `energy/100`、心情用「有未愈创伤或 energy < 3000」代理）；墓地子地点、继承争夺、弟子传承、势力权力真空未移植（墓地要写 `Location`，facts-only 做不到）；医疗的魔法/西医/巫医治疗差分未移植，医疗等级改由地点 `food_capacity` 推出。**R29（2026-11-29）**：疾病与医疗从 facts-only 事实层推进到有状态的免疫与治疗容量：`health.immunity_until` 记 180 天免疫，SEIR 免疫期内不再暴露；CFR 按年龄五档，治疗位按地点 `life::medical_level` 得 1–5 位、在治病例 CFR ×40%；暴露降精力 1,500bp；孕产妇/婴儿死亡补 `Maternal=8`/`Infant=9`。`HealthView`/`ClinicRow` 与 `worldctl info.health` 已接，没有 Studio 新面板。仍无 `health`/`mood` 标量、医院/医生实体、药品/疫苗/隔离/多种疾病，`CAP-053` 仍部分、D2

<a id="cap-055-01"></a>
## CAP-055 地下社会、秘密组织、奴隶劳动

- **Job**：0008, **0032**
- **现状**：部分

`underworld.ts`（1570 行 / 11 单测）+ `underworld_system`（id 23）：**逐人**自由状态机 4 态 × 4 动作恰 5 条合法边、身份状态机 5 态 × 5 动作恰 8 条合法边且 `Defected` 终态；日志逐条回放过转移表，非法边即 panic，两张表另有 4×4/5×5 穷举单测。缺口：旧引擎 `SlaveryLaborEngine.ts` 的群组级 `slaveCount`/`revoltRisk` 规则（俘获比例 0.3、era 起义/解放概率、`revoltRisk = min(0.9, slaveCount*0.05)`、`MAX_GROUPS=30`）未移植，改由逐人状态机 + 概率闸门替代；`ERA_CHAOS_KEYWORDS` 的 era 暴露加成无法移植（无 `era` 字段）

<a id="cap-058-01"></a>
## CAP-058 Agent 社会发展引擎

- **Job**：0009, **0046**
- **现状**：部分

`world-sim` 的**纯逻辑**模块 `agentfield/{mod,field,choice}.rs`（1,442 行、17 单测）——**没有系统、没有 `Mutation`、没有状态字段**：它不增加系统数、也不进冲突集（该模块落地时 `SchemaVersion` 仍是 5）。核心是一次**有损投影**：旧 `agentModel.ts` 的 15 个 `IntentKey` → 内核的 5 个 `BeingIntent`（`Idle←loyal` / `Rest←hedge,fortify,shelter` / `Forage←amass,seize,hoard,plunder` / `Socialize←ally,relief,petition,critique,collude` / `Move←rebel,defect`），每个被吸收的区别都能用 `lost_intent` 反查、`Σ = 15` 由测试钉死。六张闭集表（驱动 6 / 能力 6 / 可作用性 17 / 对象 7 / 操作 6 / 原语 6）**逐码沿用旧声明序**；`score_of` 是旧 `aff*(appeal+0.3)-(1-aff)*risk*0.5` 的整数化。**旧引擎的两个兜底被明确拒绝**：①无路可走返回 `None` 而不是伪造 `{self, hold, afford: 0.5}`；②**没有 rng**——旧 `chooseAction` 每次打分都加 `noise(rng,...)`，本层同输入必得同输出（复现红线）。测试 870→**900**（29 target），变异 **9/9 真红**（含两条 relaxation 型）。**缺口**：没有任何消费者（不接提案通道、不接认知系统，13 条集成测试是唯一调用方）；没有从世界推导 `Drives`/`Caps` 的构造函数；没有 UI/投影/app-api 路由；没有与 `cognition::decide_intent_with` 的对照，也没规定两者谁优先；17 个标签里有 7 个只能由外部调用方使用（本仓没有 `Thing` 概念）；`Primitive::Read` 没有对应操作（旧表本来就没有）；没有性能取证；单点手写输入、无 fuzz、无跨平台

<a id="cap-060-01"></a>
## CAP-060 文化、艺术、娱乐、建筑、节日

- **Job**：0008, **0032**
- **现状**：部分

`culture.ts`（1744 行 / 20 单测）+ `culture_system`（id 24）：引用恒指向严格更老且未退休的作品（引用图构造上无环）、建筑时间线首项必须 `Planned` 且每步过转移表、退休条件是传播度归零（改成派生量 `spread_at`）、节日由四个节气日驱动。缺口：era 加成（`ERA_BOOST_*`）、`world.calendar.festivals` 配置驱动节日、城市升级 `total>=8 && residence>=3` 阈值、艺术品流行度上限 50、`PERFORMANCE_PROBABILITY` 自发演出概率均依赖缺失字段未移植；旧引擎 free-text 日期解析（阿拉伯 + 中文数字）已丢弃。**2026-11-21（JOB-0086）**：文化层经 `world_layer_view(LayerKind::Culture)` 可达，界面有「文化」页签（建筑 / 作品 / 节日三张表）与地图地点内部的建筑块；但读模型只说模型里有的事——建筑无种类、无名、无住户，作品不记标题，节日只记年 + 年内序号 + 到场人数，**文化层仍未对着活世界渲染过**

<a id="cap-061-01"></a>
## CAP-061 宗教、教派、神化、Dharma 终结

- **Job**：0008, **0036**
- **现状**：部分

`world-sim` 事实层 `religion.rs` + `religion_system`（id 25，`ResolveDomains`，每 tick，`reads = [Society, Physical, Narrative]`、`writes = [Narrative]`，`parallel_safe: false`）：`ReligionLedger` 全部由已提交事实折叠——教派、皈依、冲突、神化、Dharma 阶段没有一个是可变态字段，所以重启与重放都改变不了答案。**教派冲突不重复**：`ReligionLedger::conflicted(a, b, year)` 是折叠查询，变异（让它恒返回 `false`）让 2 条测试红；**信仰状态可追溯**：`belief_in(region, days_per_year, day)` 从 `religion.sect_founded` 起折叠皈依、神化与教派年龄，同一条日志两次答案相同。Dharma 表只有 3 条边且无自环，由 `the_dharma_table_is_exhaustive_and_has_exactly_three_edges` 钉死（变异加自环边即红）。**缺口**：未接进 `app-api` 读模型与投影（Studio 看不到教派）、旧引擎的政治夺权/`revoltRisk` 联动未移植、Dharma 无「终末」阶段（旧引擎多阶段终结未对齐）、神化只有「创立者死亡」一条路径

<a id="cap-063-01"></a>
## CAP-063 语言、文字、习俗、禁忌

- **Job**：0008, **0036**
- **现状**：部分

`world-sim` 事实层 `customs.rs` + `customs_system`（id 26，`ResolveDomains`，每 tick，`reads = [Society, Physical, Narrative]`、`writes = [Narrative]`）：**区域/族群映射完整**由 `missing_regions` 与 `undescribed_languages` 两个查询表达——空集当且仅当每个区域都有记录（`every_region_gets_customs_and_a_language_it_implies`、`every_being_maps_to_the_region_it_stands_in`）；**违反事件有界**由 `violated_in(being, year_start_day, days_per_year)` 回答「每人每本地年至多一条」，变异（让它恒假）让 `the_ledger_bounds_a_being_to_one_violation_a_year` 红；文字阶梯由 `next_script` 单调上行、到 `SCRIPT_CODE_MAX` 夹取（变异让它不升即红）。**缺口**：习俗是区域的**纯函数**（派生量）而非可变状态，所以旧引擎「习俗随时间漂移」没有对应物；文字混合/外来词未移植；葬礼只有「按仪式记录一次」，墓地子地点与继承争夺需写 `Location`，本批按「不升 SchemaVersion」舍弃

<a id="cap-064-01"></a>
## CAP-064 体育竞赛、英雄、传奇

- **Job**：0008, **0036**
- **现状**：部分

`world-sim` 事实层 `sports.rs` + `sports_system`（id 27，`ResolveDomains`，每 tick，`reads = [Society, Physical, Narrative]`、`writes = [Narrative]`）：**赛果确定**——`contest_score(state, being, contest, day)` 是纯函数，`contest` 在不足两名选手时返回 `None`，`the_same_world_holds_the_same_tournaments_twice` 断言同一世界两跑出同一批赛会；**英雄状态与死亡一致**——陨落臂**每 tick 跑且不被概率门控**（它响应一个已提交的死亡，不是随机事件），`no_hero_ever_earns_a_deed_after_its_fall` 与变异（删 `is_fallen` 守卫）双证明。**缺口**：赛会评分权重是自建形状而非旧引擎权重移植；英雄只有 `{Awakened, Fallen}` 两态，旧引擎的退役/封圣未做；传奇是派生量不是记录；无 UI

<a id="cap-065-01"></a>
## CAP-065 官僚、考试、任免、派系

- **Job**：0008, **0041**, **0060**, **0061**
- **现状**：部分

`world-sim` 事实层 `politics/bureaucracy.rs` + `bureaucracy_system`（id 28，`ResolveDomains`，每 tick，`reads = [Society, Physical, Polity, Narrative]`、`writes = [Narrative]`，`parallel_safe: false`）：九品十八阶（`GRADE_MIN=1` / `GRADE_MAX=9`，`promote` 是减法所以 1 阶最高）、科举 `is_exam_year(year) = year.is_multiple_of(3)` 且只在 `year_start_day` 开考（`EXAM_ENTRY_GRADE=GRADE_MAX` 从最低阶入仕、`seats_for` × `MAX_EXAMS_PER_TICK=4` 双限）、考核在年初（`REVIEW_TOP_PER_MILLE=200` 升 / `REVIEW_BOTTOM_PER_MILLE=200` 降 / 中段不动也记）、贪腐「一年一次」用 `embezzled_in(year_start_day, days_per_year) > 0` 短路且**整笔国库只写一笔 `Mutation::AddPolityTreasury`**、党争要求 `FACTIONALISM_MIN_FACTIONS=4`。**没有官职字段**：`grade` 是从 `politics.appointment`/`politics.removal` 折叠的派生量。门禁：`cargo test -p world-sim --all-targets` **702 passed / 24 target**（基线 650）、clippy/fmt 0、`tests/politics.rs` 7 条集成在真 `default_registry` 上驱动。缺口：没有法庭/法条/警察实体、无真实 `world-ai` 复核、罚款不入个人账户、无保释/假释/越狱/累犯、无 UI/app-api/投影；JOB-0060 使其经 `world_layer_view`（`LayerKind::Politics`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-066-01"></a>
## CAP-066 外交、使节、联姻、条约

- **Job**：0008, **0041**, **0060**, **0061**
- **现状**：部分

`world-sim` 事实层 `politics/diplomacy.rs` + `diplomacy_system`（id 29）：六种行动 `Peace/Alliance/Marriage/Aid/Tribute/Coerce`（`relation_delta()` = 8/20/25/12/6/−18）按 `ALL` 均分掷骰，`Accepted/Refused/Lost` 三态里**只有 `Accepted` 升温**（`only_an_acceptance_warms_the_pair`）、关系由 `DiplomacyLedger::relation_between` 折叠 + `NO_CONTACT_THRESHOLD_SEASONS=4` 后向中立漂。**决策在季节边界（`is_season_start`，`SEASON_DAYS=90`）但「一年一次」的刻度从年初算起**（`YearWindow { day, start: year_start_day, days }`），初版传当季当天会让同一对派系一年被派四次——集成层变异 M8 钉住。实测 2,700 tick 里 `diplomacy.envoy_sent`/`envoy_result` 各 2 条，**都在 tick 2160（第二个季节起点之后）**，2000 tick 的窗口看不见它们。缺口：`diplomacy.marriage`/`diplomacy.treaty` **至今零观测**（要 `FRIENDLY=40`/`ALLIANCE=60` 的累积信任）、无阵营实体、无 UI/投影；JOB-0060 使其经 `world_layer_view`（`LayerKind::Politics`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-067-01"></a>
## CAP-067 王朝周期、内战、政体变化

- **Job**：0008, **0041**, **0060**, **0061**
- **现状**：部分

`world-sim` 事实层 `politics/dynasty.rs` + `dynasty_system`（id 30）：四阶段 `Founding/Flourishing/Declining/Extinct`（`DynastyTurn::from_event` 拒绝倒退或重复，已灭的房子 `current()` 永不返回）、天命是**折叠**（每月 +`MANDATE_GROWTH_PER_MONTH=5`、骄奢 −10、`MANDATE_RELIEF_MIN=80` 时耗 30 撑一次、上限 100）、开国门槛 `power>=40 && treasury>=60`。**登基必须写一条天命存底**（`politics.mandate`，`points = MANDATE_FOUNDING = 3 × 月增长`）——不写的话 `mandate_of` 在无事实时返回 `MANDATE_MIN`，而 `should_fall` 第一分支就是「天命 == 最小 ⇒ 天命耗尽」，于是每座新王朝登基次日必亡。这个缺陷是 `tests/politics.rs` 的集成测试抓到的，45 条单元测试全绿也没抓到（它们从不跨 tick 驱动系统）。实测 2,700 tick：`dynasty_ascended` 1 条（tick 336）、`dynasty_extinct` 0 条。缺口：无 UI/投影、旧引擎四阶段门槛是重构不是逐条对齐、继承规则只有「交给最强候选」；JOB-0060 使其经 `world_layer_view`（`LayerKind::Politics`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-068-01"></a>
## CAP-068 战争、战役、围攻、军备、军衔

- **Job**：0008, **0042**, **0060**, **0061**
- **现状**：部分

`world-sim` 事实层 `military/{war,rank,siege}.rs` + `systems/{war,military}_system.rs`（id 31/32）：五种定长事实（`military.war` 37 B / `battle` 48 B / `peace` 38 B / `rank` 22 B / `being.died` 12 B）、`WarLedger` 折叠（宣战去重、停战移除活战但保留历史）、`SiegeOutcome` 沿旧引擎字面量 `attacker_win`/`defender_win` 且 1.5 倍规则**恰好 1.5 不算成功**、六阶军衔（伍长→大将军）。**war_system 是本仓唯一写两个 lens 的系统**（真的把 being 翻成 dead），冲突集因此 288→**352**。战死必须与 `being.died` 成对（`every_casualty_is_a_being_that_is_actually_dead` 断言三数相等）。测试 702→**745**（25 target），变异 **7/7 真红**（含 relaxation 型「直接跳到应得军衔」）。**缺口**：军备只读科技等级（`civilization.discovered.len()` 夹 5）、领地易主未实现（`Location` 无 owner）、无兵种与克制（旧 `COUNTER_BONUS=1.5` 无字段可挂）、无降阶触发路径、无 UI/投影/app-api 路径、旧引擎等价性未验证；JOB-0060 使其经 `world_layer_view`（`LayerKind::Military`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-069-01"></a>
## CAP-069 探险、任务、航海、星际

- **Job**：0008, **0043**, **0060**, **0061**
- **现状**：部分

`world-sim` 的事实层 `exploration/{mod,dungeon,quest,frontier}.rs` + `systems/{exploration,frontier}_system.rs`（id 33/34）；八种定长事实 `exploration.dungeon_discovered` 29 B / `dungeon_delved` 29 B / `quest_posted` 49 B / `quest_closed` 29 B / `route_charted` 46 B / `colony_founded` 33 B / `first_contact` 14 B / `expedition_launched` 44 B，`from_event` 对 kind/长度/值域/subject 种类四类拒绝；标识符是纯函数 `artifact_id(kind, day, subject)`（旧引擎 `generateId()` 不可复现），所以「发现唯一」可断言；`frontier_system` 只写 `Narrative`，`exploration_system` 写 `[Society, Narrative]` 因为致命地牢真的杀探索者并与 `being.died` 成对。冲突集 352→**422**。测试 745→**789**（26 target），变异 **6/6 真红**（含 relaxation 型「任何区域都能出地牢」）。**缺口**：无界面/无投影/无 app-api 路由（地牢、任务、航路、殖民地一条都看不见）；未接 `world-ai`；旧引擎等价性未验证；概率频率从「每季一次」改成「每本地日一次」属语义变化；`Colony.resources` 收成单资源、`AlienRace`/`Expedition` 的名与状态不移植；单 seed、无 fuzz、无跨平台、`Narrative::events` 仍无裁剪；JOB-0060 使其经 `world_layer_view`（`LayerKind::Exploration`）可达，UI 仍无；**2026-11-20（JOB-0061）**：`world_layer_view` + 五层面板已接上读路径，但从未对着活世界渲染过

<a id="cap-070-01"></a>
## CAP-070 修真、境界、功法、宗门、天劫

- **Job**：0010, **0035**
- **现状**：部分

`fate-engine::mystic::cultivation`：8 档封闭阶梯（凡人/练气/筑基/金丹/元婴/化神/渡劫/大乘，门槛 `0/1e3/1e4/1e5/1e6/1e7/1e8/1e9`，每档 9 层）、`realm_of` 单调、`next_realm_cost`、`can_breakthrough`、带显式代价的 `fall()`；突破三轴合计上界 **600 毫**（末档恰好 600）。缺口：world-sim 接线（`world-sim` 里没有 karma/realm/cultivation 类型）、tick 调度、突破概率（旧 0.3 + 修正需角色/时代上下文）、状态布局、UI、持久化（无 serde 派生）

<a id="cap-071-01"></a>
## CAP-071 武术、医药炼丹、预言占卜、因果轮回

- **Job**：0010, **0035**
- **现状**：部分

`mystic::karma` 双分录账本（`sum(debit)==sum(credit)`、256 条有界、满则拒收、单笔 ≤1e6 毫、5 道轮回门槛 ±1e6/3e6）+ `mystic::divination`：`(seed, moment, question)` → **77 字节**规范编码，100 轮逐字节相同。缺口：武术/医药炼丹只有 `KarmaKind` 记账类别、无独立规则表；旧 8 条预言的固定文案未移植；未接 `world-rng` 的 `RngKey`（自足 `splitmix64`）；world-sim 接线/UI/持久化未做

<a id="cap-072-01"></a>
## CAP-072 天谴、历史神化、星象历法

- **Job**：0010, **0035**
- **现状**：部分

`mystic::backlash`（天谴 150 bp、强度 2000 毫上限 3000、冷却 **2_592_000** tick = 30×86_400、冷区内硬拒绝）+ `mystic::history`（append-only 编年史**零 `&mut` 访问器**、`FactEcho` 审计、`from_parts` 唯一重建入口；4096 事实 / 1024 神话 / 512 预言 / 256 B 文本上限）。缺口：旧 `DISTORTION_AGE_THRESHOLD=100`/`MAX_DISTORTIONS_PER_TICK=3` 的调度未做；**星象历法完全未移植**；UI/持久化/world-sim 接线未做

<a id="cap-090-01"></a>
## CAP-090 小说/文本/共享资料导入

- **Job**：0011, **0028**
- **现状**：部分

`agent-runtime::importer`（纯逻辑，收 `&[u8]`）：编码判定（UTF-8 严格/BOM、UTF-16 LE/BE、GB18030 形状启发式，解不了就返 `import_unsupported_encoding` 而不是猜）、`scan` 八类 `ImportFinding` 封闭码（零宽、双向控制符 U+202A..U+202E 与 U+2066..U+2069、超长无空格行、`<script`、data URI、可疑协议等）、按行 `chunk`（200 KiB 样本逐字节守恒，变异 M1 报 `chunks must concatenate byte for byte`）、`ImportReport` 允许部分成功部分失败。（证据见 [JOB-0028 验收](../jobs/JOB-0028-import-session-and-content/verification.md)） **缺口：无真实文件读取/目录监视（需 IO 归属在 app-api）、GB18030 只有形状判定没有真解码（需新依赖单独批准）、无导入页与进度/取消 UI**

<a id="cap-092-01"></a>
## CAP-092 内容生成、连续性检查、研究、前端工具

- **Job**：0011, **0028**
- **现状**：部分

`agent-runtime::content`：四个技能（`content_generation`/`continuity_check`/`research_assistant`/`frontend_tools`）各带 `ToolSpec`，注册即过 schema 校验与 `CapabilityRegistry::adjudicate`，拒绝复用 `ManifestErrorCode::PermissionNotGranted` 并 append `CapabilityAuditLog`；**来源标注** `Sourced { text, sources }` 与 `is_unsourced()`（变异 M3 红）、**坏输出** 22 条封闭 `ContentErrorCode` 含禁用标记检测（变异 M4 红）、确定性连续性检查。（证据见 [JOB-0028 验收](../jobs/JOB-0028-import-session-and-content/verification.md)） **缺口：不产生真实内容（确定性占位 + 转发调用方来源）；无真实检索/网络；无前端产物与渲染；无持久化；质量无从评（只能评契约）**

<a id="cap-100-01"></a>
## CAP-100 会话、消息、流式聊天

- **Job**：0011, **0028**
- **现状**：部分

`agent-runtime::chat`：`Conversation` 六状态机（`cancel()` 幂等且总在有限步到终态）、`append_delta` 拒绝乱序/重复/跳号、`partial_text` 可重建、`resume_from(last_ack_seq)` 给重发区间且重复投递去重（变异 M5 报 `left: Applied right: DuplicateIgnored`）、`ReconnectPolicy` 纯函数指数退避带上限（变异 M6 报 `policy.should_give_up(4)`）。（证据见 [JOB-0028 验收](../jobs/JOB-0028-import-session-and-content/verification.md)） **缺口：无真实 SSE/WebSocket、消息不落库、无聊天 UI、`cancel()` 传不到 sidecar；`Conversation` 非线程安全**

<a id="cap-091-01"></a>
## CAP-091 剧本/情节/场景/角色编辑生成

- **Job**：0011, **0031**
- **现状**：部分

`agent-runtime::scene`（纯逻辑，零 IO）：`Scene`/`SceneStep`（说话/动作/移动/等待/分支/选择/调用工具/结束）/`SceneScript`（多场景 + 起点 + 跳转）/`SceneOutcome`/`SceneState`/`SceneEffect`；`accept_scene`/`accept_script` 封闭校验（标识符 `[a-z0-9_]`、文本 ≤2048 B、跳转图无环、目标必存在）；纯函数 `advance(script, state, event)` 状态机；`SceneGate` 复用 `CapabilityRegistry::adjudicate` + `CapabilityAuditLog`，**未声明工具直接拒绝且不伪造审计**；32 条 `SceneErrorCode` 闭集（全 `scene_` 前缀，测试逐条证明可达，详情截断 160 B）。缺口：**没有落盘/载入/渲染**（`io_free` 红线，留给允许 IO 的上层）；未接 `world-ai`/`world-sim`/UI；整脚本多步回放只有 3 步端到端；`Choice` 是「暂停」不是「产出 effect」；循环检测只认无环跳转图，因此「回到已访问场景再看一次」会被拒

<a id="cap-107-01"></a>
## CAP-107 前端 Agent 页面、运行面板、审批

- **Job**：0011, **0037, 0039**, **0061**, **0067**, **0074**
- **现状**：部分

旧工程落点为 `pages/agent/*`、`features/agent-os`、`app/shell/ApprovalPrompt.tsx`。**部分**：`agent-runtime::approval_queue` 已交付（2026-11-18，992 行 / 47 条测试 / 5 条变异全红）——待批请求可枚举、批准与拒绝都是一等结局、拒绝必须带 6 条封闭词表里的理由、审计只追加（1024 条上限，满了拒绝新提交而不是丢历史）、四态终态机（`Pending`/`Approved`/`Denied`/`Expired`）、提交预留裁决空间故不会造出永远 `Pending` 的僵尸请求；**JOB-0039（2026-11-18）打通了产品可达路径**：`app-api` 现在依赖 `agent-runtime` 并只暴露窄接口 `crates/app-api/src/approval.rs` 的 `ApprovalService`（`submit`/`decide`/`expire_due`/`batch`/`granted_approval`，5 个 wire 类型 + 7 个编译期工具名白名单 + 5 条稳定 `details.reason`），「队列批准 → 交 `grant_approval` → 放行」这条链路**已有端到端测试**（`crates/app-api/tests/approval.rs` 的 `a_queue_decision_never_grants_anything_by_itself` 与 `a_granted_approval_lets_the_world_write_through`），且「队列授权 ≠ 放行」是**结构性**保证（`ApprovalService` 类型里没有 runtime 字段）；缺口：**没有任何界面**（`apps/studio/src/**` 一行未改）、无 `app-api` 路由、无 `agent.sqlite` 持久化、未与 `ApprovalLedger` 端到端联调（「队列批准 → 交 `grant_approval` → 放行」这条链路没有测试）、`note` 不脱敏（操作者手写 512 B 自由文本原样进审计）。根因曾是 `agent-runtime` 没有任何 `Cargo.toml` 依赖者（JOB-0040 已机检取证）；JOB-0039 已把它接上，所以现在剩下的只是「做界面 + 做宿主 IPC + 做持久化」，不再是「做不了」。做界面等于给不存在的数据源造假面板；**2026-11-20（JOB-0061）**：三条宿主命令（`approval_submit`/`approval_list`/`approval_decide`）与 `<data_dir>/agent/agent.sqlite` 已落地；**仍无审批 UI** |；**JOB-0067**：审批面板上线（队列页 + 提交表单 + 两类裁决），「入队 ≠ 放行」由 `data-granted` 与 CSS 强调边同时钉住 JOB-0074 把审批裁决做成了**常驻右栏**（`apps/studio/src/agent/AgentDock.tsx`）：AI 状态、待审批队列、就地入队、就地裁决，切页签不卸载；栏里明写做不到什么（没有对话、没有正在思考）。

<a id="cap-119-01"></a>
## CAP-119 运行时能力、工具、Agent、技能清单

- **Job**：0011, **0037, 0039**, **0074**
- **现状**：部分

旧工程落点为 `api/routers/capabilities.ts`。**部分**：审批队列侧的状态机（待批/已批/已拒/已过期 + 只追加审计 + 8 条封闭错误码）已交付，它是运行面板唯一需要的状态来源；缺口：面板本身未做，运行时能力/工具/技能清单的**展示**（不伪造未知项、风险级别、权限可见）仍无实现，`agent-runtime` 的 `ToolRegistry`/`SkillRegistry`/`CapabilityRegistry` 三者都还没有读模型；JOB-0039 只交了「工具名的编译期白名单」（`app_api::APPROVAL_TOOL_NAMES`，7 个名字），它是清单的第一份可执行形态，**不是**可展示的清单 JOB-0074 把审批裁决做成了**常驻右栏**（`apps/studio/src/agent/AgentDock.tsx`）：AI 状态、待审批队列、就地入队、就地裁决，切页签不卸载；栏里明写做不到什么（没有对话、没有正在思考）。

<a id="cap-120-01"></a>
## CAP-120 先天身份：出生时刻、性别、父母、祖德、四柱八字

- **Job**：**R19**, **R20**, **R21**, **R27**
- **现状**：部分

`crates/world-sim/src/birth.rs`：`Sex`（Female=0/Male=1）、`BirthBazi`（四柱各 2 u8 + 五行计数 5 u16）、`BirthRecord`（出生日/时/分、性别、父母、祖德、八字）；`Society.births` 随 `SchemaVersion` 25→26 持久化。开局 28 人由 `app-api::materialise` 写 `founder_record`（开局既有居民：父母没有进入本世界人口表但出生时刻与四柱完整，祖德按未知中性记 0，性别按种子/id 摘要，时/分沿用 R18 同一 BLAKE3 投影）；新生儿由 `PopulationSystem` 在同一 change set 先 `AddBeing` 后 `SetBeingBirth`，父母必须已有台账。性别规则照《三命通会·子息引例章》引《五行要论》“阳多生男、阴多生女；纯阳反女、纯阴反男”，数父母十六字 + 子女流年二字 + 祖德 ±2，九阳九阴用父/母年干与祖德奇偶 XOR；祖德 = 父母均值 + 双方已兑现锚点均值（夹 ±100）。缺口：R19 时没有家庭/户实体、抚养义务、婚姻/意愿模型（R26 补户实体，R27 补基础婚姻与监护，但仍无离婚/再婚/收养/意愿模型）；`day_index + slot` 配对是临时确定性规则；默认世界一年 0 出生，繁衍未实测；出生时刻是民用投影，无真太阳时/经纬度/真实星历；性别与祖德是作者量化，不是现实校准。D2（有机制、参数、失败路径与测试），不判 D3。**R20（2026-11-29）**：开局既有居民的人数与 Region 可配置，但四柱仍只由出生时刻派生；`StartPopulation{total,regions}` 支持 1..=100000 人、空/多个 Region，未知 Region/0/超上限返回 `INVALID_ARGUMENT`；默认 28 人路径不变，`--beings 3` 的 3 人都有台账与可复算四柱，`--beings 1000` 的 1000 人同样全部有台账；1000 人一年新生 9 人，仍由同一 `PopulationSystem` 写父母与四柱。缺口收窄但仍在：家庭/户实体与基础婚姻/监护/继承已由 R26/R27 建起，离婚/再婚/收养/遗嘱/遗产税/真实婚姻法参照未建，开局居民的父母仍只是“不在本世界人口表”，不是没有父母。**R21（2026-11-29）**：`being_list` 每行追加 `birth: BirthRow | null`，正式开局 28 人的 28 行全部有 `birth`（性别、整岁、四柱、五行、出生时分、父母、祖德），没有台账的 `census`/诊断状态为 `null` 且 UI 显示“未登记”；投影只读展开 `BirthRecord`，不重算四柱；世界 schema/快照/RNG/tick 未改。见 `jobs/r21-birth-projection/verification.md`。

<a id="cap-121-01"></a>
## CAP-121 出生户/户实体：出生户号、成员表与同户存活人数

- **Job**：**R22**, **R26**, **R27**
- **现状**：部分

`BirthRecord` 末尾追加 `household_id: u32`（0 = 未立户，schema 26→27）；开局既有居民由 `app-api::materialise` 调 `birth::assign_founder_households`，按 `Location` 顺序、地点内 being id 升序，以固定 `[2,2,3,2,1,3,2,4,2,1]`（10 户 22 人）切户；真实 28 人 14 户、3 人（全地点）3 户、1000 人 462 户。新生儿 `newborn_household` 优先继承母亲户号，无母亲继承父亲，均无则 0。`BirthRow` 末尾追加 `household_id` / `household_size`，只统计同户且 alive 的 being，投影每页扫描一次；Studio 出生列显示“户 N（M 人）”，无台账“未登记”、户号 0“未立户”，title 标明“出生户，不是当前住址”。**R26（2026-11-29）**：`Society` 末尾追加 `households: BTreeMap<u32, Household>`（`id`、`founded_tick`、`members: BTreeSet<EntityId>`，成员表含死者），`SchemaVersion` 27→28，旧快照拒绝。开局 `assign_founder_households` 同时建实体并回写成员；`SetBeingBirth` 落地时 `enroll_in_household` 把新生儿加入继承户；R24 `household_summaries` 优先读 `Household.members`，没有实体的旧/诊断状态回退台账分组，避免重复计数。真实 28 人初始 `state_hash=926e947b…`、14 户 1..14 各 2 人、28 行全部有摘要；一年 `9c5e244b…`、28 alive / 28 being；1000 人初始 462 户、`18eaa3c8…`；1000 tick 后 `1001 being / 986 alive / 462 户`，全部 1001 行有摘要，说明新生儿已入籍且没有另开新户。**R27（2026-11-29）**：`Society` 末尾追加 `marriages: BTreeMap<u32, Marriage>` 与 `guardians: BTreeMap<EntityId, EntityId>`，`SchemaVersion` 28→29；`FamilySystem`（id 53，日频，`ResolveDomains`）只读写 `Society`，按同地点、成年、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁稳定贪心配对，每户每日最多 16 段；`AgingSystem` 在死亡当 tick 结束婚姻，其它死亡通道由 `FamilySystem` 兜底；孤儿优先指定同户最年长成年在世监护人，遗产按“有效配偶 → 子女 → 同户存活 → 同地点存活 → 国库”第一非空层独占，未成年份额给监护人或本人。真实 28 人一年 `state_hash=201b1313…`、28 alive / 28 being、1 段有效婚姻、3 个孤儿监护人、28,000 文总货币一分不差；1000 人 1,000 tick `4a7bec7c…`、1001 being / 986 alive / 462 户、247 段有效婚姻、202 个孤儿 / 163 个有监护人、1,000,000 文总货币守恒。**仍不是完整家庭法**：离婚/再婚/收养/遗嘱/遗产税/真实婚姻法与继承法参照、户主/住址、迁出/分家/合并仍未做；婚姻是作者规则/SEEDED，不是现实校准。**仍不是完整家庭模型**：没有户主/住址、离婚/再婚/收养/遗嘱/遗产税，成员表不含迁出/分家/合并；`[2,2,3,2,1,3,2,4,2,1]` 是作者设定/SEEDED，不是住户调查校准；`census` 仍无台账。D2。见 `jobs/r22-birth-household/verification.md`、`jobs/r26-household-entity/verification.md`、`jobs/r27-family-v1/verification.md`。

<a id="cap-122-01"></a>
## CAP-122 玩家命令与交互闭环：市场税率、国库拨款、人物指令

- **Job**：**R31**
- **现状**：部分

`crates/world-domain/src/command.rs` 三条定长 payload（19/25/18 B）与 `MAX_TAX_BP=10000`；`crates/world-sim/src/command.rs` 固定裁决顺序（世界不符→重复→未来 tick→revision→未知 kind→解码失败→领域），`command.accepted`/`command.rejected` 审计事实与 10 个拒绝码；`app-api::command` + `player_command` Tauri 命令 + `worldctl command` + Studio `CommandPanel`。真实 28 人：税 800、拨款 100、forage 均 accepted，一年 `state_hash=31e0966f…`，`treasury=1708`，14 市场 1×800/13×500；双世界同序列同 `ac397fab…`。**R63 前无权限分级、取消/撤销、建造/战争/外交；跨进程幂等只做到“拒绝重复 id”，不承诺复现原裁决（OPEN-48）**；R59 已让 Studio/Tauri 的 `advance_world` 在推进前写同一份 `inputs/commands.wcin`（按 `command_id` 去重，被拒绝命令也记），Studio 命令世界可被 `worldctl replay` 重放；R60 让打开世界时读回该日志并注入会话，同一 `command_id` 在新进程返回 `DUPLICATE_COMMAND`、不二次落地。R61 给 `worldctl info.command_log` 补只读诊断：`status=missing/ok/truncated/invalid`、字节数、有效记录数、唯一/重复命令 id、首末 tick 与未解析字节；坏日志仍可 `info`，但 `worldctl command`/Studio 仍拒绝打开。R62 把日志改成活动段 + 归档段（超过 1 MiB 轮转为 `commands.NNNNNN.wcin`，`load()` 按段号聚合），并把顺序固定为「日志 → 推进 → 保存」；日志写失败时世界不推进，日志领先快照时用快照 tick 作提交水位，只注入 `issued_at_tick < 快照 tick` 的记录。R63 补上这两项：`inputs/commands.decisions` 按 `command_id` 保存第一次裁决，重开同 id 返回原 `ACCEPTED`/拒绝码且 `commands_applied=0`；`WORLD_ACCESS_ROLE=observer` 拒绝命令、推进与建世界。R67 把 OPEN-48 的剩余项补到 v1：`<world>/access/users.json` 保存用户名、角色与 token 的 BLAKE3 摘要，`WORLD_ACCESS_USER`/`WORLD_ACCESS_TOKEN` 做本地认证，文件存在时缺凭据/错 token/坏 JSON 一律 `PERMISSION_DENIED` 且不回退；`workspace::advance_world`、命令入口、`worldctl tick/save/command` 都按世界身份复核，`worldctl access --action init|add|list` 管理用户；`inputs/commands.actors`（magic `WCACTOR\0` v1）记录 `command_id/user/role/authenticated/accepted/code/kind/issued_at_tick`，拒绝也记、按 id 去重、不进入 `state_hash`，`worldctl info.command_actors` 只读报告。真实 `.tmp/r67-e2e`：alice operator / bob observer 同世界，bob 的 tick/save/command 均 exit 1 `PERMISSION_DENIED`，无凭据与错 token 同样 exit 1；alice 的 `set_market_tax` accepted，world hash `2ad46ace…`→`d12d678c…`；bob 拒绝后 hash 不变；actor 台账 3 条（bob 拒绝、alice 接受、alice 领域拒绝 `UNKNOWN_BEING`），同 id 重试仍 3 条、`commands.wcin` 仍 1 条；`replay --to 3` `first_divergence=null`。R68 补审计失败回滚：`WorldSession::withdraw_command` 只对本会话刚裁决的命令生效（`fresh_decisions` 有该 id），删队列/待写台账/幂等缓存/输入历史并回退接受与拒绝计数，`submit_player_command_authenticated` 在 `commands.actors` 追加失败时调用它再返回 `INTERNAL`，修复后同 id 可重裁；只有本次提交新增了 `fresh_decisions` 才撤回，重复提交不会误删先前已接受的命令；失效夹具把审计路径做成目录，断言历史空、计数 0，删目录后同 id accepted、计数 1、历史 1；第二条夹具证明重复提交审计失败时原命令仍在。**仍不是 OAuth/网络认证/多租户**：只保护本机世界目录，能改 `users.json` 的人本来就能改世界文件；没有 token 轮换/吊销/过期、没有每用户命令配额、没有把用户身份写进 `CommandEnvelope` 或 `command.accepted` 事件（保持字节布局不变）

<a id="cap-123-01"></a>
## CAP-123 跨子流域调水：缺口画像、路上损失、储备与账本闭合

- **Job**：**R46**
- **现状**：部分

`crates/world-sim/src/civil_water.rs`：`UtilityTransfer{from,to,volume_ml,loss_ml}`、`TransferPlan{transfers,unserved_ml}`、`plan_transfers`（按缺口排序，`TRANSFER_LOSS_PPM=50_000` 即 5% 路上损失、`RESERVE_PPM=100_000` 即 10% 留底、`MIN_TRANSFER_ML=1_000_000` 即 1 m³ 下限）、`apply_transfers`、`EVENT_KIND_WATER_TRANSFER="water.transfer"` 与 26 字节 `encode_water_transfer`（from/to 各 u8 + 3×i64 LE）；`WaterNet` 追加 `transferred_in_ml_day`/`transferred_out_ml_day`/`transfer_lost_ml_day` 与三者年度累计（schema 33→34）；`closure_error` 新增 **T 断言**「调出 == 调入 + 路上损失」，C 断言加调入、D 断言减调出与损失；`hydrology_system` 每天 `plan_transfers`→`apply_transfers`→重算缺口→发事件。**口径：只补生活用水缺口、不补贴农业灌溉**（否则 `supply_ratio` 被补满、粮食产量失真，六臂基线失效）。真实 28 人一年 `8769b6d3…`（28 alive / treasury 1758，与 R38 计数一致）、1000 人 1,000 tick `3a61927c…`（986 alive / 41 活跃病例）且 `water.transfer` 真实发生（tick 984、`oceanic site 1`），两档 replay `first_divergence=null`。**缺口：三参数是 SEEDED 量级参照，不是真实调水工程成本/能耗/水质/输水时间；无跨流域工程实体、建设周期、输水能力上限；只补生活不补农业**

<a id="cap-124-01"></a>
## CAP-124 文明法：婚姻与继承制度的可配置字段、越界拒绝与改动事实

- **Job**：**R47**
- **现状**：部分

`crates/world-sim/src/rules.rs`：`WorldRules` 末尾追加 `civil: CivilLaw`（schema 34→35），七字段 `adult_from_years`/`spouse_max_age_gap`/`max_marriages_per_day`/`marry_to_years_male`/`marry_to_years_female`/`inheritance_tax_bp`/`inheritance_rule`，`CivilLaw::validate` 顺序固定、`InheritanceRule{SpouseFirst=0,ChildrenFirst=1,EqualSplit=2}` 有 `code`/`from_code`/`name`；`family.rs` 的 `is_minor`/`marriage_eligible`/`marriage_candidates`/`heirs` 全部改读规则，`heirs` 按 `inheritance_rule` 分三档（配偶优先 / 子女优先 / 配偶与子女同层平分，再退同户、同地点）；`aging_system.rs` 继承前先按 `inheritance_tax_bp` 抽税进国库、余额再分；`world-domain/src/command.rs` 的 `set_civil_law` 载荷 10 字节（`[schema][field][value i64 大端]`）、`COMMAND_KINDS` 3→4、`CivilLawField` 七字段封闭编号；`world-sim/src/command.rs` 的 `evaluate_set_civil_law` 复用 R31 裁决顺序，新增拒绝码 `CIVIL_LAW_OUT_OF_RANGE` 与 `UNKNOWN_REGION`，接受时写 `command.accepted` 与 `civil_law.changed`（载荷 51 字节：`[schema][旧法 25][新法 25]`）；`worldctl command --kind set_civil_law --field --value` 与 `info.civil_law` 已接。证据：默认值逐位等于 R27 常量，真实 28 人 seed 1 一年 `71d64a86…`（28 alive / events 54,839 / mutations 1,856,564 / treasury 1758）、1000 人 seed 20261129 1,000 tick `b851fb86…`（986 alive / 1,001 being / 41 活跃病例）与 R46 逐位相同；两档 replay `first_divergence=null`；命令世界 replay 复现两代哈希。**缺口**：没有立法程序/议会/法官/判例，命令直接改法；没有离婚、再婚、收养、遗嘱、户主、住址、迁出；七字段范围是业务约束不是法律实证；`world_id` 全局唯一使「同一段死亡在两种税制下」的真实世界 A/B 做不了，遗产税只在单测与命令落地/读回上验证

<a id="cap-125-01"></a>
## CAP-125 土壤质地与侵蚀率：15 档气候的质地、可蚀性与肥力，及耕地单产折减

- **Job**：**R48**
- **现状**：部分

`crates/world-hydro/src/soil.rs`：`SoilTexture{Sand,LoamySand,SiltLoam,ClayLoam,Clay}`（`code`/`name`/`ALL`）、`SoilProfile{texture,annual_precip_mm,erodibility_k_x1e4,fertility_bp}`、`SOIL_BY_CLIMATE: [SoilProfile; 15]`（与 `economy::CLIMATE_YIELD_BP` 同一套气候码顺序）、`profile_for_climate`（表外 `None`）、`rain_erosivity`（8 节点 `(100,81)…(2500,14100)` 线性插值逼近 `0.0489·P^1.61`，表下沿过原点、表上沿续最后一段斜率，不用 `pow`）、`annual_loss_t_per_ha_x100`（USLE 简化 `A=R·K·LS·C·P`，R48 兼容路径 `LS=0.3`、`P=1`，输出 0.01 t/(ha·yr)）、`slope_length_factor_bp`/`annual_loss_t_per_ha_x100_with_slope`/`fertility_after_erosion_bp_with_slope`/`farming_soil_bp_with_slope`（R77：`LS=(100/22.13)^0.5·(65.41 sin²θ+4.56 sinθ+0.065)`，`sinθ=s/√(1+s²)`，整数 `isqrt`，夹到 3.0；旧函数保留为固定 0.3 兼容路径）、`INITIAL_TOPSOIL_MM_X100=30_000`/`SHALLOW_TOPSOIL_MM_X100=20_000`/`MIN_TOPSOIL_MM_X100=5_000`/`BULK_DENSITY_X10=13`、`annual_topsoil_loss_mm_x100`/`cumulative_topsoil_loss_t_per_ha_x100`/`topsoil_depth_factor_bp`/`farming_soil_bp_with_slope_and_depth`（R78：年侵蚀折厚度、厚度低于 200 mm 后分段折产，50 mm 归零）、`support_practice_factor_bp`（R79：`P=10_000−improved/2`，0→1、5,000→0.75、10,000→0.50，夹到 0.5…1）/`annual_loss_t_per_ha_x100_with_slope_and_practice`/`fertility_after_erosion_bp_with_slope_and_practice`/`farming_soil_bp_with_slope_depth_and_practice`（旧函数保留 `practice=10_000` 兼容）、`fertility_after_erosion_bp`（`penalty=min(4000, loss/5)`，封顶 40%）、`farming_soil_bp`（表外 7,000）、`ARABLE_COVER_BP=8000`/`WOODLAND_COVER_BP=9950`；`crates/world-sim/src/material.rs` 的 `harvest_grams` 追加第 6 参数 `soil_bp`（`10_000` 时与 R47 逐位相同）、`farming_system.rs` 按地块所在区域的气候取地力（R79 起同时读该地块自己的 `improved_bp`）、`world-sim/src/lib.rs` 重导出 `world_hydro::soil`、`worldctl info.soil` 每区域一条（R79 追加 `arable_improved_bp`/`support_practice_bp`）、`hydroctl` 打印 15 档表。**不新增世界状态**曾是 R48/R77 的口径；**R78 起 `WorldState.soil` 记每区域表土厚度，`SchemaVersion` 39**，`SoilSystem`（id 56）在本年最后一个日界扣 `A/13`。证据：15 档耕地侵蚀 0.32–143.92 t/(ha·yr)、耕地地力 0–8,493 bp；真实 28 人 seed 1 一年 `8d7efe63…`（28 alive / 28 being / events 4,106 / treasury 1,885 / 归档 6,211 条 572,582 字节 / 四个有耕地地区 29,891–29,430（0.01 mm） / `state_hash` 与 R77 全换，计数逐位相同）、1000 人 seed 20261129 1,000 tick `404e0131…`（1,001 alive / 1,001 being / 0 死、7 区表土仍 30,000、events 3,931 / treasury 2,976 / 归档 686 条 70,760 字节）；30 年世界 `replay --to 262800` 从 gen7（254,040）重放 8,760 tick、`first_divergence=null`（不是创世全量重放）。六臂重钉只换六条 `state_hash`，alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项与 R77 逐位相同（1,000 tick 只有 41 个世界日，没有跨年边界），`tolerance`/band 宽度一条未改。R79 把 `Parcel.improved_bp` 接成 `P` 因子：`improve_parcel` 19 字节命令、`support_practice_factor_bp`（0→1、5,000→0.75、10,000→0.50），区域按耕地面积加权、田块收成读自身改良度；默认 28 人 seed 1 一年 `8d7efe63…` 与 R78 逐位相同，同 seed 雨林两块耕地各写 10,000 后 `6068f47c…`、侵蚀 7,418→3,709、累计损失 7,410→3,705、表土 29,430→29,715、地力 6,387→6,944，`replay --to 8760` 从 tick 3 重放 8,757 tick、`first_divergence=null`；六臂 187.0 秒 exit 0、六条 hash 与 R78 逐位相同；`verify-conservation.mjs` 21/21 PASS。**缺口**：没有数字高程栅格与真实流域坡度分布（R77 已把 R76 的 `Region` 派生 `slope_bp` 接进 USLE，`LS` 不再全图固定 0.3；但坡度来自 15 个气候参照城市 ±0.25° 的局部样本，坡长 100 m、指数 0.5、上限 3.0 是模型假设）、没有板块构造（`docs/13` §9 明确不做）、土壤剖面不是这个世界的实测而是 Whittaker/FAO 生物群区参照、**R78 已有表土厚度存量，但 300 mm/1.3 t/m³/200/50 mm 阈值是模型假设，没有真实土壤剖面与多年侵蚀量/产量实测对照**、R79 已有水土保持改良度与面积加权 `P` 因子，但 `10,000→0.50` 是模型假设、没有田间水土保持实测（`P` 下限 0.5，不做梯田/等高耕作实体、造价与维护）、`agriculture_system` 的容量口径不折地力（只折田块实际收成，避免双重打折）

<a id="cap-126-01"></a>
## CAP-126 种群年龄结构与生态演替：三龄级（幼/成/老）、只有成体繁殖、演替成熟度乘承载能力

- **Job**：**R49**
- **现状**：部分

`crates/world-sim/src/state.rs`：`Ecology` 末尾追加 `cohorts: BTreeMap<EntityId, Cohorts>` 与 `succession: BTreeMap<EntityId, Succession>`（schema 35→36），`Cohorts{juvenile,adult,elder}` 带 `all_adult`/`total`/`rescaled`，`Succession{maturity_bp}` 的 `Default` 是 10_000；`crates/world-sim/src/nature/ecology.rs`：`RECRUIT_PER_DAY_BP=300`（幼→成）、`SENESCE_PER_DAY_BP=40`（成→老）、`ELDER_MORTALITY_PER_DAY_BP=120`（老体自然死亡，离开账本）、`JUVENILE_TAKE_BP=6_000`（单次捕食最多取幼体 60%）、`SUCCESSION_PER_DAY_BP=10`、`SUCCESSION_FLOOR_BP=2_000`；`cohorts_of`（无登记读作全成体）、`succession_of`（无登记读作顶极）、`succession_coefficient_bp`（0→20%、10_000→100%）、`next_maturity`（退化立刻压回、否则按日爬升）、`aging_step`（三档搬运 + 老体死亡克数）、`take_from_cohorts`/`drain_from_cohorts`/`can_reproduce_cohorts`；`producer_capacity` 再乘一次演替系数；`crates/world-sim/src/systems/nature_life_system.rs`：`day_share_bp = 10_000 × 通路时长 / 日长`，捕食优先吃幼体（按实际取到的量记账、捕食者吃到的全记成体）、出生只认成体（出资从三档按顺序扣再 `rescaled` 回账）、每通路末尾演替一次与老化一次，守恒断言改成 `before == after + added + elder_deaths`；`crates/world-sim/src/change.rs` 新增 `SetCohorts`（序数 62）与 `SetSuccession`（63），`applier.rs` 校验「名册上或本批 `AddSpecies` 计划过的物种」「区域存在 + `0..=10_000`」；`crates/app-api/src/state_view/ecology.rs` 的 `SpeciesRow` 追加 `juvenile_g`/`adult_g`/`elder_g`、`EcologyView` 追加 `succession: Vec<SuccessionRow>`，`worldctl info.ecology` 给 `species_count`/`roster`/`biomass_total_g`/`biomass_by_trophic`/`cohorts_registered`/`succession_registered`/`lowest_maturity_bp`。证据：10 条 R49 单测 + `world-sim/tests/nature.rs` 11 条（守恒断言含老体死亡）；真实 28 人 seed 1 初始 `51f7f29c…` / 一年 `d21fb3d1…`（28 alive / 28 being / events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节 / `cohorts_registered=128` / `succession_registered=7` / `lowest_maturity_bp=9085`，25.5 秒），1000 人 seed 20261129 初始 `7a1ab5be…` / 1,000 tick `1fd45014…`（986 alive / 1,001 being / 41 活跃病例 / `succession_registered=6`，6.4 秒），两档 replay `first_divergence=null`（41.8 / 13.1 秒）；六臂 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 与 R48 逐位相同，只有六条 `state_hash` 因 schema 36 换新（1,000 tick 只有 41 个世界日，老化还看不出行为差异），band 宽度一条未改；`just test-population` 238.5 秒 exit 0；全量 207 段 / 4,047 passed。**缺口**：个体仍是生物量的纯投影（CAP-032 明确「个体永不回写种群」）、**生境斑块判定不做**、没有食物网（仍是三级线性链）、三条日率与演替速度是作者设定不是真实种群统计（真实率在 CAP-050 的 `E7a`）、没有年龄别繁殖力差异、没有迁徙对结构的自然选择、演替不进税收/地租/林业牧业产出/生态服务估值

<a id="cap-127-01"></a>
## CAP-127 内容包格式版本、能力清单与规则集编译：manifest 声明、1→2 迁移、严格冲突检测

- **Job**：**R50**
- **现状**：部分

`crates/app-api/src/content/rules.rs`：`RuleOrigin{Builtin,PackRules,Ruleset(id)}`、`RuleLayer{origin,section}`、`FieldOrigin{field,origin}`、`CompiledRules{rules,origins,digest}`（`.overridden()` / `.origin_of(field)`）、`COVERED_FIELDS: [&str; 15]`、`compile_rules`（**复用** `materialise::world_rules_from_sections`，不写第二份搬运）、`compile_rules_strict`（两层不同值 → `RuleCompileError::Conflicting{field,first,first_value,second,second_value}`，相同值不算冲突，空层 → `Empty`）、`rules_digest`（每层 `origin.name()` 加整段 `RulesSection` 的 `Debug` 文本取 blake3 前 32 hex；不序列化 `WorldRules`）、`compile_pack` / `compile_pack_strict` / `PackCompilation{ruleset_ids,compiled}` / `CompilePackError{Unreadable,Conflict}`；`crates/app-api/src/content/migrate.rs`：`PACK_FORMAT_VERSION=2`、`FormatDeclaration{format_version,capabilities}`（`.needs_migration()` / `.allows()`）、`Capability{Content=0,Rules=1}`、`read_format`（**缺 `format_version` 读作 1、缺 `capabilities` 读作全授予**）、`read_capabilities`、`check_rules_capability`（声明了规则却没 `rules` 能力 → `CapabilityError::Refused`；判据是 material 的 `rules` 段非空**或** `rulesets` 非空）、`MIGRATIONS: [Migration; 1]`（1→2，`description="补齐 format_version 与 capabilities"`）、`migrate_entries`（按链走；已最新时 `steps` 空、字节不变）、`MigrationError{ManifestMissing,ManifestNotJson,NoMigrationPath}`（版本比本 build 新就拒绝，不猜）、`summarise` / `content_hash_of` / `dataset_version_of` / `capabilities_text`；`crates/world-content/src/model.rs` 的 `Manifest` 追加 `format_version: Option<u32>` 与 `capabilities: Option<Vec<String>>`（都 `#[serde(default)]`）；`crates/app-api/src/content/store.rs` 的 `import_pack` 先迁移再校验能力，`read_pack_dir` / `write_pack_dir` 与导入导出共用 `read_tree` / `write_tree`；`tools/dev/worldctl/src/{cli.rs,commands.rs}` 的 `content --action inspect / migrate / rules` 三个动作；`assets/content/manifest.json` 显式写 `format_version: 2` 与 `capabilities: ["content","rules"]`（**`content_hash` 不变**：manifest 不在自己的覆盖范围里）。**沙箱语义**：能力只声明「这个包被允许声明哪类数据」，不授予代码执行、文件、网络，也不改世界；没有 WASM 或进程级沙箱、没有 mod 代码执行、没有运行时热加载、没有多包合并。证据：`cargo test -p app-api --lib content::` 63 passed（新增 18 条 rules/migrate 单测 + 2 条 import 集成测试）；真实入口 `jobs/r50-mod-sandbox/01-builtin-inspect.json`（内置包 format 2 / capabilities `content,rules` / 18 条 / 15 个登记文件 / `layers=[pack,standard,harsh]` / `overridden_fields=[hunger_per_tick_bp←harsh]` / `rules_digest=fe9869fb…`）、`03-v1-inspect.json`（删掉两个键的 v1 包读作 format 1 且 `needs_migration=true`，`content_hash` 与 `rules_digest` 与内置包逐位相同）、`04-v1-migrate.json`（from 1 → to 2、steps 一条、`content_hash` 不变）、`06-v1-migrate-again.json`（from 2 → 2、`steps=[]` 幂等）、`07-manifest-equivalence.json`（`content_hash` / `dataset_version` / 15 个文件摘要逐位相同；manifest 字节 2,928 因 `files` 元素 key 排序而不同）、`08-conflict-rules.json`（`hunger_per_tick_bp` 被 pack 写成 4321、被 harsh 写成 100 → exit 1）、`10-nocap-inspect.json`（`capability_ok=false`）、`11-unknown-capability-inspect.json`（未知能力 → `format_error=manifest-not-json`）；行为不变：28 人 seed 1 初始 `51f7f29c…` / 一年 `d21fb3d1…` / events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节 / replay `first_divergence=null` 与 R49 逐位相同。**缺口**：能力只是声明不是可执行沙箱；迁移只有 1→2 一步；manifest 会被迁移重排（内容身份不变但字节变）；`import_pack` 的迁移只在导入时发生，世界目录里已有的包不会自动升级；没有多包合并、没有签名或来源校验；`rules_digest` 只是同一构建里的身份，改字段顺序会换 digest，不是跨版本承诺

<a id="cap-128-01"></a>
## CAP-128 政治 v1：合法性、税收遵从与财政危机

- **Job**：**R51**
- **现状**：部分

`crates/world-sim/src/state.rs` 的 `Polity` 末尾追加 `legitimacy_bp`/`tax_compliance_bp`/`unrest_bp`/`treasury_at_last_day`（schema 36→37，开局 5000/7500/3000/0）；`crates/world-sim/src/politics/legitimacy.rs`：`MAX_BP=10_000`、`NEUTRAL_LEGITIMACY_BP=5_000`、`DAILY_REGRESSION_BP=20`、`CRISIS_THRESHOLD_BP=2_000`、`NEUTRAL_TAX_BP=500`、`STARVING_HUNGER_BP=8_000`、`GRANT_BONUS_BP=100`，`LegitimacyInput{current_bp,starving,population,average_tax_bp,treasury,net_income_last_day}`、`next_legitimacy_bp`（向 5,000 回归 ±20/日；饥饿率每 1% 扣 40bp、单日封顶 1,500；税负偏离 500bp 每 100bp 扣 30bp、封顶 ±300；`net_income_last_day>0` 且国库撑不到一天 −200、撑过 30 天 +50；clamp 0..=10_000）、`compliance_for`（`5_000+legitimacy/2`）、`unrest_for`（`(10_000−legitimacy)×3/5`）、`is_crisis`、`tax_with_compliance`；`crates/world-sim/src/systems/polity_system.rs`：`SYSTEM_ID=54`、`RUN_EVERY_TICKS=24`、`Cadence::every(24)`、`CommitFacts`，每日读 Polity/Society/Economy/Narrative、算 `net_income_last_day = max(0, treasury − treasury_at_last_day)`、写 `SetPolityStanding` + `SetTreasuryAtLastDay`，`is_crisis` 且最近一个世界年（`ticks_per_day × days_per_year`）内无 `polity.legitimacy_crisis` 时写 16 字节事实（legitimacy u32 + starving u32 + treasury i64），subject 走 `crisis_subject`（主行星 → region → location → being 回退，空世界不写）；`crates/world-sim/src/change.rs` 追加 `SetPolityStanding`（序数 64）与 `SetTreasuryAtLastDay`（65），`applier.rs` 强制三值 ≤10_000、金额 ≥0；`crates/world-sim/src/systems/consumption_system.rs` 抽税乘 `tax_compliance_bp/10_000`；`crates/world-sim/src/command.rs` 的 `treasury_grant` 落地时合法性 +100 并同步写 `SetPolityStanding`；`worldctl info.polity` 报五个字段。证据：18 条新单测（legitimacy 9 + polity_system 6 + consumption 1 + change/command 2）；真实 28 人 seed 1 初始 `f87433c5…` / 一年 `de382cf4…`（28 alive / 28 being / events 4,106 / mutations 1,966,150 / treasury **1,750**（R50 1,758，少 8 文正是 75% 遵从率）/ archive 6,212 条 572,669 字节 / polity 5000·7500·3000·1750 / 19.9 秒），1000 人 seed 20261129 初始 `875cd8be…` / 1,000 tick `7cc39a97…`（986 alive / 1,001 being / treasury 2,371 / polity 5010·7505·2994·2371 / 6 秒），两档 replay `first_divergence=null`；命令 `treasury_grant 100`：treasury 1,750→1,650、legitimacy 5,000→5,100；危机真实复现：100 人挤 `ice_cap 2` + `set_market_tax 10000` 400 tick → legitimacy 1,869、`event_feed` 恰 1 条 `polity.legitimacy_crisis`（tick 888、subject region）；六臂 alive/births/deaths 与 R49 逐位相同，六条 hash 全换，`just test-population` 211.3 秒 exit 0；全量 207 段 / 4,084 passed。**缺口**：没有选举/党派/政变/革命/政府形式切换、没有立法程序（`set_civil_law` 仍是命令）、外交/朝代/官僚仍是 facts-only、`unrest_bp` 只是观测量不进任何行为、合法性低到遵从低到税少到国库低的正反馈没有阻尼（无赈灾/减税/赦免）、四个中性值与三个系数是作者规则不是政治信任调查校准、没有 Studio 面板（只 `worldctl info.polity`）

<a id="cap-129-01"></a>
## CAP-129 舆论与信息失真 v1：逐区域信任/传言/失真、审查命令与信任→合法性反馈

- **Job**：**R52**
- **现状**：部分

`crates/world-sim/src/opinion.rs`（新建）：`PublicOpinion{schema_version,censorship,regions}`、`Opinion{trust_bp,rumor_bp,distortion_bp}`（开局 5,000/0/0）、`opinion_of`（未登记读作中性）、`censorship_of`（未登记读作 0）、`next_rumor_bp`（饥饿压力 `share×4/10` 封顶 2,000 + 死亡 200/条封顶 1,000 + 危机 500 + 扩散 3‰ − 衰减 1/20 − 审查 level/8，clamp 0..=10,000）、`next_distortion_bp`（审查 level/50 − 衰减 1/20，满格均衡 4,000）、`next_trust_bp`（向合法性 2%/日 − rumor/200 − distortion/100）、`spread_out_bp`、`is_rumor_surge(>7,000)`；`crates/world-sim/src/systems/opinion_system.rs`（新建）：`SYSTEM_ID=55`、`Cadence::every(24)`、`CommitFacts`，按地点把活人摊到区域数饥饿、扫最近一个世界日的 `being.died`、读 `legitimacy::is_crisis`，每区一次写 `SetOpinion`，传言 >7,000 且该区一年内无 `information.rumor_surge` 时写 12 字节事实（trust/rumor/distortion 三个 u32）；`crates/world-sim/src/state.rs` 的 `WorldState` 末尾追加 `public_opinion`（schema 37→38）；`crates/world-sim/src/change.rs` 追加 `SetOpinion`（序数 66）与 `SetCensorship`（67），`applier.rs` 强制四值 ≤10,000、审查归零删键；`crates/world-sim/src/politics/legitimacy.rs` 的 `apply_trust`：`delta=(trust−5,000)/100` 单日封顶 ±50，`polity_system` 在 `next_legitimacy_bp` 之后、算 compliance 之前用 `average_trust`（无区域回落 5,000）修正；`crates/world-domain/src/command.rs` 的 `SetCensorshipPayload`（19 字节：schema 1 + region 16 + level 2）、`crates/world-sim/src/command.rs` 的 `evaluate_set_censorship`（区域不存在 → `UNKNOWN_REGION`，级别 >10,000 → `CENSORSHIP_OUT_OF_RANGE`；接受时写 `SetCensorship` + `command.accepted` + 4 字节 `information.censorship_changed`）；`worldctl command --kind set_censorship --region <id> --level <bp>` 与 `worldctl info.opinion`（每区五字段 + `rumor_surge_threshold_bp`）。证据：`opinion.rs` 10 条 + `opinion_system.rs` 9 条 + `apply_trust` 1 条 + 载荷 round-trip 1 条；真实 28 人 seed 1 初始 `a5a1d13b…` / 一年 `3c35c000…`（28 alive / 28 being / events 4,106 / treasury 1,750 / polity 5000·7500·3000·1750 / 归档 6,212 条 572,669 字节 / 七区全中性 / 19.4 秒），1000 人 seed 20261129 初始 `7df47d8a…` / 1,000 tick `d56a88d5…`（986 alive / 1,001 being / treasury 2,371 / 传言 77–267、信任 4,909–5,001），两档 replay `first_divergence=null`（8,736 / 1,000 ticks）；七区满格审查 30 天后失真 3,104–3,149、信任 4,508–4,530、合法性 5,000→4,980、遵从 7,500→7,490，`event_feed` 7 条 `command.accepted` + 7 条 `information.censorship_changed`；饥荒+重税世界 1,402 tick 内恰 7 条 `information.rumor_surge`（每区一条，tick 1056/1080）、传言 10,000、信任 1,703–1,785；六臂 alive/births/deaths 与 R51 逐位相同（746/0/254、988/0/12），只有六条 `state_hash` 全换；`just test-population` 259.3 秒 exit 0。**缺口**：没有媒体/出版/教育机构实体、没有跨文明传播、没有语言与文字状态化、文化与节日仍是折叠账本；死亡压力只读 `Narrative.events` 实时窗口（约最近数千条），长跑折叠后不覆盖全历史；传言只影响信任→合法性一条链，不影响迁徙/生产率/犯罪；三个刻度与全部系数是作者规则（SEEDED），不是民调或传播学实验校准；没有 Studio 面板（只 `worldctl info.opinion`）

<a id="cap-112-01"></a>
## CAP-112 LoRA/全量训练、进度、取消、评估

- **Job**：0012, **0038**, **0060**
- **现状**：部分

`services/training` 训练服务侧（纯 stdlib，零新依赖）：`plan-export`/`plan-verify` 产出**逐字节确定**的训练计划与四份制品（`plan_hash 44db3fd9…`，两次独立进程摘要全同）、`progress` 从 jsonl 计算步数/损失曲线且缺数据时报错而不是填 0、`run-state` 是**单向**状态机（`fresh → running → cancelling → cancelled|failed|finished`，取消后 `advance` 必退 1）、`eval-audit` 只做文件级计数并显式声明「不代表模型质量」。测试 391 → **615 passed**，六条变异 6/6 真红。**缺口**：**没有真 GPU、没有真 LoRA/训练循环/optimizer/权重**——`trainer_command.json` 指向的 `train_sft.py` 在仓库里不存在，所以这套代码只能编排别人的训练，自己不会训练；无 worker 池、无 UI、无进度推送、`eval-audit` 无指标质量对照；JOB-0060 把 `eval` 从占位改成实测（schema/重复/跨 split/脱敏残留/长度与预算），`progress` 改从产物测量；模型往返仍未跑

<a id="cap-116-01"></a>
## CAP-116 安装、便携包、升级、回滚

- **Job**：0013, **0049, 0050, 0051**
- **现状**：部分

`tests/packaging/` 三条门禁全绿：真实 NSIS 安装包（3,888,692 B，`verify-installer.ps1` 124 s）、升级 0.1.0→0.1.1 后回滚（`rollback=SNAPSHOT_VERSION_UNSUPPORTED`、数据零改动、`left_behind=0`）、干净机首次启动（`clean-machine.ps1` 7 s，`data_dir` 自动建立、`ai_mode=disabled→no_model`、WebView2 157.0.4341.46）。变异腿 `-Mutation upgrade-deletes-world` 必须退 1（16 条断言红），环境不可用退 3。**回滚腿已由 JOB-0051 变成真实取证**（不再改写 `.wcsnap` 头部字节：一次性 worktree 里编译 `9db8060` 自己的 `world-store`，它对当前 schema-5 快照报 `field schema_version = 5, supported [1]`，同一二进制的对照腿能写并读回自己的快照）；升级仍是声明的版本差（0.1.1 从同一份源码 `tauri build --config`）；**无代码签名、无自动更新服务器**（安装包字节可复现由 JOB-0049 关闭；便携包由 JOB-0050 关闭，见下）。**JOB-0049 关掉了「安装包字节不可复现」这一条**：两次构建的 `studio-host.exe` 同尺寸、只差 **20 字节**——偏移 256 的 COFF `TimeDateStamp` 被抄进三条 `IMAGE_DEBUG_DIRECTORY`，CodeView `RSDS` 的 16 字节 PDB GUID 又是含它的内容哈希；`installer.nsi:13` 的 `SetCompressor /SOLID lzma` 把整包压成一条流、时间戳在流前部 → 20 字节被放大成 1.2 kB，**这才是「同源三次 3,888,165/3,888,490/3,888,692 B」的真因，不是构建系统随机**。修法两条：`apps/studio/src-tauri/build.rs` 在 msvc 下下发 `/Brepro`（两轮重链**逐字节相同** `07F7816D…`，且两轮日志都有 `Compiling studio-host`，不是吃缓存）；makensis 前把 exe 的 mtime 归一化到 epoch 1700000000（两跑安装包**逐字节相同** `41667864…`、4,291,417 B，`verify-installer.ps1 -SkipBuild` 对它 PASS）。**`SOURCE_DATE_EPOCH` 对 NSIS 3.13 实测无效**（同 epoch 两跑仍不同），归一化必须自己写。门禁 `tests/packaging/reproducible-build.ps1`（`just test-reproducible`，~2.5 min，故意不进 `verify`）三条腿：leg 1 二进制两跑相等、leg 2 安装包两跑相等**并且**断言产物是真 NSIS 包（PE `MZ` + ≥1 MiB + `NullsoftInst`，防「两个都空也相等」）、leg 3 同字节换 mtime 必须**不同**（防 leg 2 空转）；变异腿 `-Mutation no-brepro` 退 1 且只红 leg 1。**仍缺**：`tauri build` 自己留在 bundle 目录的安装包**不可复现**（bundler 把刚链接的 exe 直接交给 makensis，mtime 是「此刻」，中间没有钩子），发布件必须走 `-Emit`。见 `jobs/JOB-0049-reproducible-build/verification.md`。 **JOB-0050 关掉了「便携包未做」这一条**：`portable-bundle.ps1` 组装 exe + `portable.marker`，启动真实宿主并等 `list_worlds ok`；`data_dir` 落在 `<portable>\data`，`WORLDCREATION_DATA_DIR` 具有更高优先级，删除 marker 后回到 per-user 目录，且 `%APPDATA%\com.worldcreation.studio` 指纹未变。两个变异分别只红对应腿。**仍缺**：便携 zip（本批只组装目录，不打压缩包）与 sidecar/model 的便携定位（`SidecarConfig::discover` 仍按原规则找模型）。见 `jobs/JOB-0050-portable-package/verification.md`。

<a id="cap-117-01"></a>
## CAP-117 通知/邮件等外围通道

- **Job**：0011
- **现状**：未交付

旧 desktop 依赖里存在 `nodemailer`，但**实际需求未确认**（见 `docs/09-open-decisions.md`）。按登记时写下的验收项「无明确需求不实现」判为未交付，**这是决定，不是遗漏**；若将来确认要做，先补 `docs/09` 的决策行再开工

<a id="cap-118-01"></a>
## CAP-118 用户满意度反馈与统计

- **Job**：0011, **0033**
- **现状**：部分

`agent-runtime::satisfaction`（纯逻辑）：`Rating`（1..=5 必填 + 范围）、`SatisfactionEntry`（封闭拒绝原因）、`SatisfactionLog`（**10 000 条环形有界**，溢出淘汰并计 `dropped`）、`SatisfactionWindow`（半开 `[from, to)`，tick 由调用方给）+ `SatisfactionStats`（`count`/`mean_milli_rating`/`p50`/`p90`/`min`/`max`/`histogram[5]`，单趟直方图、nearest-rank，确定性）。缺口：HTTP 路由 `POST/GET /v1/satisfaction`（含 422 语义与 `hours` 参数校验）、持久化、UI 面板全未做；旧的一位小数 `avg_rating` 改成整数定点 `mean_milli_rating`，展示层格式化未做
