# AGENTS.md — 人与开发 Agent 的共同工作规则

本文件是开发入口。稳定架构见 `docs/01-architecture.md`，目录归属见 `docs/02-directory-rules.md`，具体改动以当前 `jobs/<JOB-ID>/contract.md` 为范围边界。不确定改哪里时先看 `docs/agent-map.md`（自动生成的任务 → 文件索引，改系统/状态/门禁都能直接定位）。

开工前必须按顺序读：

1. `docs/13-world-engine-core-rewrite.md`（当前设计基线与 R0–R31 批次）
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

仓库已是可运行工程：`crates/` 下 **15 个 crate**（含 `world-hydro`）、**52 个出货系统**（R7a 接入 SEIR，R27 接入 FamilySystem，R51 接入 PolitySystem，R52 接入 OpinionSystem）、`SchemaVersion` **38**（R8 追加水库存量；R19 在 `Society` 末尾追加 `births` 出生台账；R22 在 `BirthRecord` 末尾追加出生户号；R26 在 `Society` 末尾追加 `households` 户实体；R27 在 `Society` 末尾追加 `marriages` 婚姻与 `guardians` 监护；R28 在 `Physical` 末尾追加 `cities` 城市；R29 在 `WorldState` 末尾追加 `health` 免疫表；R35 在 `CityReference` 末尾追加 `utc_offset_minutes` 时区；R38 在 `Physical` 末尾追加 `celestial` 天体参数——黄赤交角与可选月球轨道；R46 在 `WaterNet` 末尾追加 `transferred_in/out_ml_day`、`transfer_lost_ml_day` 与三者年度累计共 6 个调水数组；R47 在 `WorldRules` 末尾追加 `civil` 文明法七字段；R49 在 `Ecology` 末尾追加 `cohorts` 三龄级与 `succession` 演替成熟度两张表；R51 在 `Polity` 末尾追加合法性、税收遵从、动荡与上一日国库四个标量）、`GeneratorVersion` **4**（R7b 追加宇宙目录）、**207 段 / 4,138 passed / 9 ignored / 1 filtered**（2026-11-30 R66 后，`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1` exit 0；`--jobs 2` 首跑测试段全过、bench 在并发下曾分配失败，见 R56 verification §6；跳过的是 `mcp-client` 宿主环境白名单用例；本机 vm 内存吃紧，`--jobs 1 --test-threads=1` 是最终低并发复跑参数；见 `jobs/r46-civil-water/verification.md` §3.1 与 `jobs/r30-multi-year/test-all-final.txt`；本机 `just verify` 仍在 ruff 模块缺失处受环境阻塞，见 §4.1）。2026-11-25 起进入**核心重写**（ADR-0004、`docs/13`），按 R0–R66 分批补齐物理层、数据溯源、语义回放与逐格证据；R10 已收口，R11a–R11c3、R12（人口现实率）passed、R13（默认年性能）passed、R14（归档折叠镜像）passed、**R15（现实死亡）passed、R16（死因账本）passed、R17（寿数硬上限）passed、R18（命理寿元）passed、R19（出生即命）passed、R20（开局人口）passed、R21（出生台账投影/UI）passed、R22（出生户）passed、R23（SEIR 病死账本）passed、R24（出生户摘要）passed、R25（分年龄生育形状）passed、R26（户实体）passed、R27（婚姻/监护/继承 v1）passed、R28（城市/地区层级）passed、R29（疾病与医疗 v1）passed、R31（玩家命令闭环）passed**：默认 `ExplorationSystem` 关闭自动地下城远征，`AgingSystem` 改用四柱命基 + 大运/流年/锚点修正，`DeathCause::Fate=7`；UN WPP 2024 年龄别表退出默认路径。R19 让每个 being 在诞生/入世同一 tick 拥有 `BirthRecord`（出生日/时/分、性别、父母、祖德、四柱），性别按父母八字十六字 + 子女流年二字 + 祖德定，新生子女带父母闭环；R18 的“按年龄反推命盘”升级为真实出生台账。R20 把开局人口变成参数：`worldctl new --beings N --region NAME`，默认仍 28 人且初始 `8356c413…` / 一年 `e3d41350…` 逐位不变；3 人一年 3 alive `e43258a7…`，1000 人 1,000 tick 988 alive `110ce6ad…` / 一年 997 alive / 1,009 being `a3f5e817…`；人口 release 六臂 21/21 过，debug `just test-population` 仍有 1 条宿主内存 OOM 偏差（`jobs/r20-start-population/verification.md` §5）；（R20 当时没有独立 `City`；R28 已补城市层，但 `--region` 仍只按引擎 Region 名过滤，不是现实城市选择）。R21 把出生台账接进 `being_list` 与 Studio 生灵表的“出生”列：正式 28 人 28 行都有性别/整岁/四柱/五行，`census` 等没有台账的状态为 `null` 并显示“未登记”；只读投影，不改 schema/快照/RNG/tick。R22 给 `BirthRecord` 追加 `household_id`（schema 26→27）：开局既有居民按地点切出生户，新生儿优先继承母亲户，`BirthRow`/Studio 出生列显示“户 N（M 人）”；真实 28 人 14 户、3 人 3 户、1000 人 462 户，1–4 人/户。这只是出生事实标签，不是 `Household` 实体、户主/住址、婚姻或继承。R23 把 `seir.died` 交给 `AgingSystem` 在下一个日界收口：SEIR 仍只写事实、不碰 `Being.alive`，`AgingSystem` 对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died` 与 `being.death_cause=Disease(6)`，同一人只收口一次；默认 28 人一年 8,760 tick `state_hash=8e8aa361…`、28 alive / 0 死，`event_feed` 有 102 条 `seir.census`，实时窗口内无 SEIR 转移；补审 `narrative-archive.bin` 5,599 条有 6 条 SEIR 转移（2 例轻症，0 条 `seir.died`），所以有病例但无疾病死亡，收口由夹具证明。R24 给 `BirthRow` 追加只读 `household` 摘要：同户成员数（含死者）、存活数、推定户主（存活成员中出生日最早）与存活成员当前最常见地点；默认 28 人同 seed 一年仍 `state_hash=8e8aa361…`、28 alive / 28 being / 14 location，`being_list` 28 行全部有摘要、14 户各 2 人；只读投影，不改 schema/快照/RNG/tick，仍不是 `Household` 实体、户主表、住址、婚姻或继承。R26 把出生户号升级成真正的 `Household` 实体（`id`/`founded_tick`/`members`，成员表含死者），`Society.households`、schema 27→28；开局 28 人仍 14 户、1000 人仍 462 户，新生儿在 `SetBeingBirth` 落地时入籍，R24 摘要改为实体成员表优先、旧状态回退台账；真实 28 人初始 `926e947b…` / 一年 `9c5e244b…`（28 alive/28 being）、1000 人 1,000 tick `8f11bf47…`（1001 being/986 alive/462 户），仍无户主/住址/婚姻/抚养/继承。默认世界历 **365 天**（`customs`/`underworld`/`is_season_start` 仍有 90/91 日季界残差，见 `jobs/r18-fate-lifespan/verification.md` §8.3），R19 默认年 one-shot **23.22 秒**、12×730 同 `state_hash=e3d41350…`、**28 alive / 28 being / 0 出生 / 0 死亡**、档案 8,680 条；续跑第二年 `d8fe8d62…`，五年 `f9a635c1…` / 27 alive / 1 死（tick 17,520，`Fate`）。OPEN-43 已关，R15 关闭 OPEN-44 的“自动下探”部分，R17 关闭同 tick 寿终边界效应；R16 已为四个生产死亡系统、五条通道补 1 字节 `being.death_cause`（`being.died` 仍 12B）；`seir.died` 已由 Aging 在下一个日界收口（一天延迟，SEIR 仍不翻 `alive`）；R29 已补疾病/医疗 v1 与婴儿/孕产妇死亡，疾病/意外概率与多年回放仍 OPEN；OPEN-45 的 Household 实体 v1 已补，户主/住址/婚姻/继承仍 OPEN（R26）。R27 再把户实体推进到基础家庭：`Society` 追加 `marriages`/`guardians`（schema 28→29），`FamilySystem`（id 53，日频，`ResolveDomains`）按同地点、成年、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁稳定贪心配对，每户每日最多 16 段；`AgingSystem` 在死亡当 tick 结束婚姻，其它死亡通道由 `FamilySystem` 兜底；孤儿优先同户最年长成年在世监护人；遗产按“有效配偶 → 子女 → 同户存活 → 同地点存活 → 国库”第一非空层独占，未成年份额给监护人或本人。真实 28 人一年 `201b1313…`、28 alive / 28 being、1 段有效婚姻、3 个孤儿监护人、28,000 文守恒；1000 人 1,000 tick `4a7bec7c…`、1001 being / 986 alive / 462 户、247 段有效婚姻、202 个孤儿 / 163 个有监护人、1,000,000 文守恒；两档 replay `first_divergence=null`。六臂 170.7 秒，计数/逐地点/粮食/运输不变、只重钉六条 hash；注册表冲突集 927→964。仍无离婚/再婚/收养/遗嘱/遗产税/户主/住址/迁出/分家/合并，婚姻与 `heirs` 是作者规则/SEEDED，不是法律校准；`CAP-120`/`CAP-121`/`S6-E7` 仍 D2，OPEN-45 收窄到这些剩余项。R28 把地理层补成 `Region → City → Location` 三级：`Physical` 追加 `cities`（schema 29→30），`City` 是区域内的地点集合、复用 `EntityKind::Settlement`，每 region 一城、覆盖该区全部地点；默认 28 人与 1000 人世界均 7 城/14 地点，`GeographyView.cities`/`CityRow`/`LocationRow.city`/Studio 城市表/`worldctl info city_count` 已接。现实参照是 `geo.rs` 的 15 个气候代表城市（整数微度、明确“不是世界坐标”）。真实 28 人初始 `d1698d50…` / 一年 `30d50da0…`（28 alive/28 being），1000 人初始 `8d5a0f96…` / 1,000 tick `0ca40d8c…`（1001 being/986 alive），两档 replay `first_divergence=null`；事件/变更计数与 R27 逐位相同，只换 `state_hash`。城市仍无边界/政府/财政/人口普查/建城拆城迁城，真实高程/地形与路程仍缺；`S6-E1`/`S7-E1` 升 D2（城市层），OPEN-46 只收窄“有无 City”。R29 把疾病与医疗推进到有状态的 v1：`WorldState` 末尾追加 `health`（schema 30→31，30 及更旧快照拒绝），免疫 180 天写本地日、SEIR 只避开活跃病例与未到期免疫者；无活跃病例的日界按 0.5%/日抽引入，分年龄 CFR 五档 `[10,2,5,15,60]` bp，每地点按 `medical_level(food_capacity)` 给 1–5 个治疗位（在治 CFR ×40%），暴露减精力 1,500bp；孕产妇死亡 `Maternal=8`（MMR 5/100000）与婴儿死亡 `Infant=9`（NMR 2.4/1000 折日）由 Aging 进死亡账本。`HealthView`/`ClinicRow` 只走 `state_view::health` 与 `worldctl info.health`，不加入 `StateLayerKind` 第六层、不做 Studio 新面板。真实 28 人 seed 1 初始 `e94e0d14…` / 一年 `e15625d4…`（28 alive / 28 being / 0 出生 / 0 死、`health` 全零、归档无 SEIR），1000 人 seed 20261129 初始 `666e6d89…` / 1,000 tick `645f9d1f…`（1001 being / 986 alive、41 活跃病例 / 98 免疫 / 1 在治、疾病死亡 0），两档 replay `first_divergence=null`；六臂计数/逐地点/粮食/运输逐位未变、只重钉六条 hash（170.4 秒）。仍无医院/医生、医疗财政、药品/疫苗/隔离/多种疾病/接触网络，CFR/MMR/NMR 是 D2 参数不是年龄别真实校准；28 人默认年无病例，孕产妇/婴儿路径只由诊断夹具证明。 **R30（2026-11-29）** 把 28 人 seed 1 世界跑到 87,600 tick（十年）：10 段跨进程分块与一次进程内 9 批 `advance`（只保存一次）得到逐位相同的 `state_hash=05cc9d7a…`、`events=544,485`、`mutations=17,529,356` 与 `archive_bytes=9,131,407`，只有 `generation` 不同（11 vs 2）；十年 27 alive / 30 being（2 出生、3 死，92/94/93 岁）、归档 100,835 条 / 9.13 MB，`history_records` 与 `archive_records` 一致。`world_store::archive::MAX_ARCHIVE_RECORDS=1_000_000` 与 `ArchiveError::TooManyRecords` 在分配前拒绝超限档案，`worldctl info` 追加 `archive_records`/`archive_bytes`/`history_records`；**不截断 `Narrative.history`**（30 多个折叠读取者依赖全历史），分层归档/账本物化登记 `OPEN-47`。端到端：分块 1,175.30 秒 / 峰值 48.5 MB，一次进程 2,567.62 秒 / 峰值 146.7 MB。 R31 把玩家命令接进闭环：`world-domain/src/command.rs` 三条定长 payload（税率 19 B / 拨款 25 B / 指令 18 B），`world-sim/src/command.rs` 固定裁决顺序 + `command.accepted`/`command.rejected` 审计（actor User、caused_by Command、≤512 B）+ 会话内幂等，入口 `app-api::command`、`player_command`（Tauri）、`worldctl command`、Studio `CommandPanel`；`SYSTEM_PLAYER_COMMAND=1002`（1000 提案 / 1001 AI / 1002 玩家）。真实 28 人 seed 1：税 800 → tick 2 `d236805e…`、拨款 100 → tick 11、forage → tick 12、一年 `31e0966f…`（28 alive/28 being、treasury 1708、14 市场），无命令 tick 10 `fff281b8…` ≠ 命令 `ac397fab…`。R43 已把命令信封写进 `inputs/commands.wcin`（`worldctl` 路径），R59 让 Studio 的 `advance_world` 在推进前写同一份日志并按 `command_id` 去重，Studio 命令世界可跨进程重放；R60 让打开世界时读回日志，同一 `command_id` 跨进程返回 `DUPLICATE_COMMAND`、不二次落地；R62 已补日志分段与保存/日志原子性；R63 已补原裁决持久化与进程级角色门禁；多人/认证/每用户身份仍见 OPEN-48。 R33 补真实公历投影（`crates/world-domain/src/civil.rs`，纪元 1978-01-01，Gregorian 闰年/月长/ISO 星期，`worldctl info` 输出 `civil_date`），不改 `WorldClock`/schema/哈希；R34 补太阳时间投影（`crates/world-sim/src/astro.rs`，NOAA 简化式日出/日落/太阳正午/昼长/太阳高度，240 条 astral 锚点，`worldctl astro`），同样不改 schema/哈希；R35 给 `CityReference` 加 `utc_offset_minutes`（schema 31→32），`astro::city_solar` 把「tick + 城市」投影成当地公历日期与日出日落，入口 `worldctl astro --world-dir --city`，28 人初始 `d925f981…` / 一年 `6788cdbd…`、1000 人初始 `ff89d713…` / 1,000 tick `0abf9c22…`，六臂计数不变；R36 用同一套定点黄经求 24 节气（交节二分到分钟）与平均朔望月相，入口 `worldctl almanac --world-dir --tick`，24 节气对 ephem 最大偏差 18 分钟，不改 schema/hash；R37 把两套投影接进 Studio：`app-api::sky` 的 `sky_view_dto` 复用 `sky_watch` + `city_solar`，Tauri `sky_view`，`apps/studio/src/sky/` 的「此刻的天空」条（公历/星期/节气/月相 + 每城日出/正午/日落/昼长，缺参照的城市降级 `unknown`），契约重生成，不改 schema/hash；R37 的桌面验证（CDP 读真实 DOM）发现天空条被 sticky 世界条永久覆盖，改挂条内并把 608px 推进单元移出世界条（921→555px），R37 因此收口为 passed。R38 把黄赤交角与朔望月搬进 `Physical.celestial`（schema 33）：`Celestial::REAL_EARTH` = 23.439291° + 现实月球（朔望 2,551,442,877,184 微秒、J2000 后首朔 454,464,000,000 微秒），`astro`/`almanac`/`worldctl`/`sky_view` 全部改读世界自己的参数，`moon: None` 的世界在天空条与 `worldctl almanac` 里都说「没有月亮」；28 人 seed 1 初始 `1b952df4…` / 一年 `5ddcfcc0…`（28 alive / 28 being / 14 地点 / 7 城 / treasury 1758，计数与 R31 逐位相同，payload 475,386 字节），六臂与 1000 人档未复跑。`S6-E0`/`S7-E0` 仍 D2，行星/潮汐/星历与多速率仍未做。R39 补水文的分布级回放（`S6-E3` 仍 D2）：`rain_on` 纯函数采样 8 seed × 6 年 = 17,520 天，7 组 25 项统计全部落在容差内（湿日率 563.1‰ vs 564.9‰、干段最大 36 vs 36、年雨 2,311.9 vs 2,297.7 mm、12 个月湿日率均在 ±40‰ 内），实测逐日导出 `tests/hydro-replay/data/alptal_daily.csv`；不改模型/schema/hash，D3 是否接受「分布级回放」待用户裁定。R40 清三笔欠账：R12/R13 收口复核（R12 的三条 partial 理由分别由 R13/R19、R13 完整档案、R25/R26/R27/R29 承接，剩余真实生命表/家庭户迁移/多年校准转 OPEN-44；R13 的 OPEN-43 由 R14 关闭、探险死由 R15 关闭，两批状态改 passed）、`docs/14`/`docs/16` 基线改到 schema 33 与 206 段 / 4,004 passed、六臂在 schema 33 上重钉（计数/逐地点/粮食/运输逐位不变，只换六条 `state_hash`，`just test-population` **173.1 秒 exit 0**）；同时补跑 R13 遗留的 debug 一年：8,760 tick **148.96 秒**、`state_hash=5ddcfcc0…` 与 release 逐位一致（顺带证明这 8,760 tick 无构建模式依赖差异）。另记一条偏差：`--name` 进 `world_id` 再进 RNG 分流，任何「与 R38 对照」的实测都不能带自定义名字。R41（2026-11-30）做出仓里第一个 **D3**：`S6-E3`（气候/海洋/水文）按「**分布级回放 + 机制级可解释**」从 D2 升 D3——Alptal 17,521 天真实序列 + `CALIBRATION.md` §1.6 校准记录 + R39 的 8 seed × 6 年 25 项统计全过；值级逐日不可行（引擎 `day_index` 按 365 天/年推进、48 年偏移约 12 天，且随机 Markov 不重演历史），任意 tick 可由 `rain_on` 纯函数重算并解释「第 N 天为什么」。`docs/15` 的 `gap` 写明「回放是分布级、单日不可对照真实日期」，144 格变为 **D1 75 / D2 24 / D3 1 / N/A 44**；`docs/18` §2/§3.1/§5 已按裁定改写。`S6-E7` 只出拆格方案（`E7a` 人口率 / `E7b` 命理寿命 / `E7c` 性别与祖德 / `E7d` 婚姻与家庭 / `E7e` 疾病与健康；只有 `E7a`/`E7e` 有 D3 路径，其余是作者规则），**CSV 未改**，等结构决策（推荐加 `subcells` 列、整格取最低子格等级）。R42（2026-11-30）关闭 OPEN-34：`watershed_cap_m3` 与 `watershed_share` 都是**业务约束不是实测**——cap 13,699 m³/日 有 1:1 量级参照（10 km² × 年径流 500 mm ÷ 365），share 是 25 块均分占位；默认世界需求 8,483 m³/日（1,000 人 × 150 L + 14 块 × 595.24 m³）< cap，所以 cap 不咬需求，`water.shortage` 只在单日产流不足时出现；顺手修了报表测试里写死的「默认许可 8000」标签（常量自 R9 起是 13,699），水账仍 D2，要升 D3 需真实取水许可或灌区定额。R43（2026-11-30）把 OPEN-48 从「命令世界不可跨进程重放」收窄为「Studio 路径与日志分段未做」：命令信封写进 `<world>/inputs/commands.wcin`（`world-store::input_log`，magic + 版本 + 逐条 `len(u32)+postcard`），`WorldSession` 记住 `command_history` 并提供 `attach_command_history`，注入后 `advance` 与 `replay_to` 都从信封重新裁决（跳过 `queued_commands`/`landed_commands`，`issued_at_tick < baseline` 的命令按基线过滤）；`worldctl command` 保存成功后追加（按 `command_id` 去重）、`worldctl replay` 读回注入。证据：`.tmp/r43` tick 1 `cc4c8f5f…` → 命令 tick 3 `258b0f12…` → tick 12 `5274ed12…`，`replay --to 12` 复现两代哈希、`first_divergence=null`、`ticks_compared=9`；移走日志后同一份快照在 tick 3 分叉到 `952155f2…`。不改 schema 33/快照格式/`Fingerprint`/RNG/Studio UI。R45（2026-11-30）把 R32 在 schema 33 上做完（`jobs/r45-thousand-desktop/`）：1000 人一年 `133659c7…`（995 alive / 1,010 being / events 58,564 / mutations 38,027,566 / 归档 12,399 条 / 1,189,588 字节 / 107 秒 release 含 `new`），与 R32 的 schema 31 读数逐位相同（只换 hash）；12×730 分块 94 秒同 hash；真实 `studio-host.exe` + WebView2 完成打开/推进/命令/保存/重启续跑——8761 `d4b36396…` 与 8764 `f6743084…` 与 CLI 逐位一致，`set_market_tax`（税率 850、tropical_rainforest site 1）面板 ACCEPTED 且 `command.accepted by user`（seq 58663、tick 8761）落盘；故障恢复四条（schema 31 拒绝、截断归档、快照篡改、`Stop-Process -Force` 保存中断后回到上一代 8764/gen 6 并续跑 8765）；不改代码/schema，`docs/15` 未动。观察项：第 2 年第一天 13 例 79–84 岁批量寿终（`health` 全零，判断为 R18 流年切换，未逐条读 `death_cause`）。R46（2026-11-30）把 `S7-E3` 升 D2：`WaterNet` 末尾追加 `transferred_in_ml_day`/`transferred_out_ml_day`/`transfer_lost_ml_day` 与三者年度累计（schema 33→34），`crates/world-sim/src/civil_water.rs` 的 `plan_transfers` 按缺口排序、只补生活用水缺口、不补贴农业灌溉，`apply_transfers` 写 `water.transfer` 审计事件，`closure_error` 新增 T 断言把调入/调出/损失并入闭合式。R47（2026-11-30）把 `S7-E7` 升 D2：`WorldRules` 末尾追加 `civil: CivilLaw` 七字段（成年年龄/婚配年龄差/每日婚配上上限/男女可婚上限/遗产税率/继承顺序，schema 34→35），`family.rs` 的成年、婚配、继承全部改读规则、`heirs` 按 `SpouseFirst`/`ChildrenFirst`/`EqualSplit` 分三档，`aging_system` 先扣遗产税进国库再分，命令 `set_civil_law`（10 字节载荷 + `CivilLawField` 七个封闭编号 + `CIVIL_LAW_OUT_OF_RANGE`）与 `worldctl info.civil_law` 已接；默认值逐位等于 R27 常量，28 人一年 `71d64a86…`、1000 人 1,000 tick `b851fb86…` 与 R46 逐位相同。R48（2026-11-30）把 `S6-E4`/`S7-E4` 升 D2，144 格变为 **D1 71 / D2 28 / D3 1 / N/A 44**：`crates/world-hydro/src/soil.rs` 把土壤做成 `Region::climate_code` 的**纯函数**（15 档质地/年降水/可蚀性 `K`/肥力），`rain_erosivity` 用 8 节点分段线性插值逼近 `0.0489·P^1.61`（禁 `pow`），`annual_loss_t_per_ha_x100` 是 USLE 简化式（`LS` 固定 0.3、`P=1`、`C=1−cover/10000`），`farming_soil_bp` 把肥力按侵蚀折减给耕地用；`material::harvest_grams` 追加 `soil_bp` 第 6 参数（`10_000` 等于 R47 旧行为），`farming_system` 按田块所在区域的地力算收成；`worldctl info.soil` 每区域一条、`hydroctl` 打印 15 档表；**不新增世界状态、schema 仍是 35、初始状态字节不变**，28 人一年 `9f40523c…`（events 4,069 / treasury 1758 / 归档 8,674 条）与 1000 人 1,000 tick `57d2df8d…`（986 alive / 1,001 being）计数与 R47 逐位相同、粮食全线下移，两档 replay `first_divergence=null`；`just test-population` 193.8 秒 exit 0（只重钉六条 hash 与粮食锚点，band 宽度未改）。R49（2026-11-30）把 `S6-E5`/`S7-E5` 升 D2，144 格变为 **D1 69 / D2 30 / D3 1 / N/A 44**：`Ecology` 末尾追加 `cohorts: BTreeMap<EntityId, Cohorts>`（每个物种幼/成/老三档）与 `succession: BTreeMap<EntityId, Succession>`（每个区域成熟度，schema 35→36），**`biomass` 仍是唯一权威总量**、`cohorts` 只是最近一次生命通路写下的细分（缺省读作全成体），`succession` 缺省 10_000 所以没登记演替的世界承载能力逐位不变；三条行为是「捕食优先吃幼体（单次最多取幼体 60%）、只有成体能繁殖、每通路老化一次（幼→成 300bp/日、成→老 40bp/日、老体 120bp/日自然死亡离开账本）」；演替系数 `2000 + 8000×maturity/10000` 乘在 `producer_capacity` 上，退化（`output_modifier_bp` 下降）立刻压回、安静下来按 10bp/日爬升；守恒断言改成 `before == after + added + elder_deaths`，`SetCohorts`/`SetSuccession` 两个 change（序数 62/63）带「名册上或本批 `AddSpecies` 计划过的物种」放行，`worldctl info.ecology` 与 `SpeciesRow` 三档/`EcologyView.succession` 已接；真实 28 人 seed 1 初始 `51f7f29c…` / 一年 `d21fb3d1…`（28 alive / 28 being / events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节 / 128 物种 / 7 区演替 / 最低成熟度 9085，25.5 秒）、1000 人 seed 20261129 初始 `7a1ab5be…` / 1,000 tick `1fd45014…`（986 alive / 1,001 being / 41 活跃病例 / 6 区演替，6.4 秒），两档 replay `first_divergence=null`；六臂 alive/births/deaths/逐地点/粮食/运输与 R48 逐位相同（1,000 tick 只有 41 个世界日，老化还看不出行为差异），只换六条 hash，band 宽度一条未改，`just test-population` 238.5 秒 exit 0；全量 4,047 passed。R50（2026-11-30）把 `S6-E16`/`S7-E16` 升 D2，144 格变为 **D1 67 / D2 32 / D3 1 / N/A 44**（世界层 A 类 8 格全部完成）：`crates/app-api/src/content/rules.rs` 给出 `CompiledRules`（`RuleOrigin{Builtin,PackRules,Ruleset(id)}`、`FieldOrigin`、15 个 `COVERED_FIELDS` 的来源表、`rules_digest`），`compile_rules` **只调** `materialise::world_rules_from_sections`（不写第二份搬运），`compile_rules_strict` 对「两层写了不同值」报 `Conflicting{field,first,first_value,second,second_value}`；`crates/app-api/src/content/migrate.rs` 给出 `PACK_FORMAT_VERSION=2`、`format_version` 缺省读作 1、`MIGRATIONS` 一条 1→2（幂等、只做加法、不碰被 `content_hash` 覆盖的文件）、`Capability{Content,Rules}` 与 `check_rules_capability`（声明了规则却没 `rules` 能力 → 整包拒绝）；`world_content::Manifest` 加 `format_version`/`capabilities` 两个 `#[serde(default)]` 字段，`assets/content/manifest.json` 显式写到 2（`content_hash` 仍 `e8df3e69…`），`import_pack` 先迁移再校验能力，`worldctl content --action inspect / migrate / rules`。真实入口证据在 `jobs/r50-mod-sandbox/`（内置包 format 2、v1 包 format 1 且 `content_hash`/`rules_digest` 与内置包逐位相同、迁移 1→2 后再迁幂等、冲突包 exit 1、只给 `content` 能力的包 `capability_ok=false`）；**不改世界**：28 人一年 `d21fb3d1…`、六臂六条 hash 与 R49 逐位相同（`just test-population` 205.6 秒 exit 0）；全量 **207 段 / 4,067 passed / 9 ignored / 1 filtered**。没有 WASM、没有 mod 代码执行、没有热加载、没有多包合并；能力只是声明不是授权。 **R51（2026-11-30）把 `S6-E10`/`S7-E10` 升 D2**：`Polity` 末尾追加 `legitimacy_bp`（5000）/`tax_compliance_bp`（5000+legitimacy/2）/`unrest_bp`（(10000−legitimacy)×3/5）/`treasury_at_last_day`（上一世界日界国库，Money），schema 36→37；`crates/world-sim/src/politics/legitimacy.rs` 是纯函数（向 5000 回归 ±20/日、饥饿率每 1% 扣 40bp 单日封顶 1500、税负偏离 500bp 每 100bp 扣 30bp 封顶 ±300、`net_income_last_day>0` 时国库撑不到一天 −200 撑过 30 天 +50、clamp 0..=10000），`compliance_for`/`unrest_for`/`is_crisis(<2000)`/`tax_with_compliance`（满格与 R50 的 `tax_on` 逐位相同）；新 `PolitySystem`（id 54，`Cadence::every(24)`、`CommitFacts`，读 Polity/Society/Economy/Narrative）每日写 `SetPolityStanding` + `SetTreasuryAtLastDay`，合法性 <2000 且最近一个世界年（`ticks_per_day×days_per_year` 窗口）内无危机时写 16 字节 `polity.legitimacy_crisis`（subject 走主行星 → region → location → being 回退）；`consumption_system` 抽税乘 `tax_compliance_bp/10_000`；`treasury_grant` 落地时合法性 +100；`worldctl info.polity`。真实 28 人 seed 1 初始 `f87433c5…` / 一年 `de382cf4…`（28 alive / 28 being / events 4,106 / mutations 1,966,150 / treasury **1,750**（R50 1,758，少 8 文正是 75% 遵从率）/ 归档 6,212 条 572,669 字节 / polity 5000·7500·3000·1750 / 19.9 秒），1000 人 seed 20261129 初始 `875cd8be…` / 1,000 tick `7cc39a97…`（986 alive / 1,001 being / treasury 2,371 / polity 5010·7505·2994·2371 / 6 秒），两档 replay `first_divergence=null`；`treasury_grant 100` 让 treasury 1,750→1,650、legitimacy 5,000→5,100；危机真实复现（100 人挤 `ice_cap 2` + `set_market_tax 10000` 跑 400 tick）legitimacy 1,869、`event_feed` 恰 1 条危机事实（tick 888）；六臂 alive/births/deaths 与 R49 逐位相同、六条 hash 全换（`19657cb8`/`722661fc`/`c7a41fa7`/`f6f14b34`/`4e9fe845`/`3560fd02`），`just test-population` 211.3 秒 exit 0；全量 **207 段 / 4,084 passed / 9 ignored / 1 filtered**，`cargo clippy --workspace --all-targets -D warnings` 全绿；注册表 51 系统 / 996 条冲突。**仍无**选举/党派/政变/立法程序/外交朝代状态化，`unrest_bp` 只是观测量，低合法性正反馈无阻尼；四个中性值与三个系数是作者规则（SEEDED）。**R52（2026-11-30）把 `S6-E11`/`S7-E11` 升 D2**：`WorldState` 末尾追加 `public_opinion`（每区信任/传言/失真 + 审查等级，schema 37→38），`opinion.rs` 纯函数（衰减 1/20、审查压制 level/8、失真 level/50、扩散 3‰、信任向合法性 2%/日、传言扣 rumor/200、失真扣 distortion/100、饥饿压力 4/10 封顶 2,000、死亡 200/条封顶 1,000、危机 500），`OpinionSystem`（id 55，`Cadence::every(24)`、`CommitFacts`）每日写 `SetOpinion`，传言 >7,000 且该区一年内无事实时写 12 字节 `information.rumor_surge`；`apply_trust` 把平均信任以 `(trust−5,000)/100` 单日封顶 ±50 修正进合法性；`set_censorship` 19 字节命令（`UNKNOWN_REGION`/`CENSORSHIP_OUT_OF_RANGE`）写 `command.accepted` + 4 字节 `information.censorship_changed`；`worldctl info.opinion`。真实 28 人一年 `3c35c000…`（七区全中性 / treasury 1,750 / events 4,106）、1000 人 1,000 tick `d56a88d5…`（986 alive / 传言 77–267），两档 replay `first_divergence=null`；七区满格审查 30 天失真 3,104–3,149、信任 4,508–4,530、合法性 5,000→4,980；饥荒+重税世界 1,402 tick 内恰 7 条传言四起（每区一条）、传言 10,000；六臂 alive/births/deaths 与 R51 逐位相同、六条 hash 全换，`just test-population` 259.3 秒 exit 0；全量 **207 段 / 4,106 passed / 9 ignored / 1 filtered**；注册表 52 系统 / **1005** 条冲突。**R53（2026-11-30）给世界层 C 类 6 格判终局**：`S6-E14`/`S7-E14`（内容/素材/表现）与 `S6-E17`/`S7-E17`（伦理/法律/安全）判不做、保留 D1，`S6-E15`/`S7-E15` 保留 D1 转横切 backlog（`docs/09` 新增 OPEN-49）；144 格分布不变（D1 63 / D2 36 / D3 1 / N/A 44）。**R54（2026-11-30）** 把 144 格审计脚本的 `7-d3-zero`（R41 前旧口径）升级为 `7-d3-evidence`、补齐 40 处证据指针，`node jobs/grid-audit-v2/verify-grid-audit.mjs` 到 **15 PASS / 0 FAIL**；分布不变。**R55（2026-11-30）** 把 R51/R52 的窗口事实从活日志改为折叠历史：`PolitySystem` 的年危机窗与 `OpinionSystem` 的日死亡窗/年传言窗统一走 `Narrative::folded_events_since`，分块保存把旧事实折进 `narrative-archive.bin` 后仍记得它们；28 人一年 `3c35c000…`、1000 人 1,000 tick `d56a88d5…` 与 R52 逐位相同，六臂只有 `trade_off` 的 `state_hash` 因 1,000 tick 内归档 2,519 条事实、死 254 人而从 `5a20f502…` 移到 `e5729176…`，其余五项计数/逐地点/粮食/运输与五条哈希不变，`just test-population` 177.1 秒 exit 0；没有 schema/命令/UI 变更，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。**R56（2026-11-30）** 把 `Narrative::folded_events_since` 从全量过滤改为对 `history` 与 `events` 各做一次二分起点：两段都按序号升序、序号随 tick 单调，所以 `partition_point(event.tick() < since)` 后只迭代窗口内事件；`retention` 新增边界等价性测试（早于全部 / 跨 history/live 边界 / 窗口中段 / 晚于全部），28 人一年 `3c35c000…`、1000 人 1,000 tick `d56a88d5…` 不变，六臂六条哈希与 R55 逐位相同（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`），`just test-population` 228.1 / 191.9 秒两次 exit 0（R55 为 177.1 秒，机器负载差异，不据此声明加速），全量低并发重跑 4,110 passed / exit 0；没有 schema/命令/UI 变更，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。**R63（2026-11-30）** 把命令裁决持久化：`inputs/commands.decisions`（`WCDECSN\0` v1，`len(u32)+postcard(CommandDecisionRecord)`）按 `command_id` 保存第一次 `Accepted{kind, decided_at_tick}`/`Rejected{code, detail}`；`WorldSession` 先查持久裁决并还原原 `CommandOutcome`，重开同 id 返回原 `ACCEPTED`/拒绝码且 `commands_applied=0`，不二次落地；`WORLD_ACCESS_ROLE=observer` 拒绝命令、推进与建 world，未设仍 operator。真实 `.tmp/r63-e2e` tick 1 `82dbdd63…`、控制组/重复组 tick 2 `f43644c6…`、台账 89 字节、observer exit 1 `PERMISSION_DENIED`。**R64（2026-11-30）** 把出生性别从平票规则改成十八字阳/阴掩码经 SplitMix64 混成 256 桶，阈值 131/256（51.17% 男，约 105:100），祖德每 ±50 移动 8/256，纯阳反女/纯阴反男优先；`birth::tests` 11 条全过。**R65（2026-11-30）** 把疾病 CFR 换成 CDC 2016–17 有症状病例表 `[1,1,1,5,90]` bp，新增 CDC 与瑞士 MMR/NMR 两份参照 JSON；`health::tests` 6 条全过。**R66（2026-11-30）** 跑 28 人 × 3 年 × 8 seed 与 1000 人 × 1 年 × 8 seed，16/16 世界 ok、两条 `replay --to` 均 `first_divergence=null`；合并 68 出生 / 96 死亡 / 8,672 人年，CBR 7.841‰、CDR 11.070‰（瑞士参照 8.7/7.93），出生性别 34 男 / 34 女；`S6-E7a` 仍 D2，没有分年龄生育率、真实生命表与家庭户迁移。**R66 同时修 `WorldSession::advance` 的调用边界裁剪**（一次 `advance(26_280)` 撞 tick 10,000 预算后多裁一次导致 replay 分叉，现只在日边界裁）与 `summarize.mjs` 的 8,760 tick/年除数。

**第一世界以现实世界为参照，后续世界是变化轴**（2026-11-28 用户确认，见 `docs/09` §4）。默认原型 `Archetype::default()` 已是 `realistic_earth`；现实参照已覆盖产流系数 0.735、默认日雨的逐月湿干转移、160 桶经验强度、R11c3 的 15–36 天长旱风险表，以及 R12 的粗出生率 8.7‰、粗死亡率 7.93‰、出生时预期寿命 84.2 岁；取水许可 13,699 m³/日、流域面积 10 km²、人均需求仍是设计默认 / 业务约束。

重写期间：

- 不得把设计包的 Python P0.4 结果（10 km²、0.735、5 个居民）当成本仓已跑通的结果。
- 不得把 facts-only 系统说成 D2；不得在没有真实数据校准时声称 D3。
- 不得在 `docs/03-implementation-plan.md` 追加新 job；它只保留 JOB-0000–0122 的交付历史。
- 不得把 8,640/8,760 tick 跑完说成“人口率校准通过”或 D3：R12 只有一国一年的粗率；R13 复核后 5 个死亡**全部**是既有探险死，人口率死亡为 0，但 5/28 远高于粗死亡期望 0.224。R14 已把 12×720 分块与 one-shot 对齐到同一 `state_hash=d3be17a4…`、24 alive、8,583 条档案，OPEN-43 关闭。R15 关闭默认自动下探并把全年龄 8‰ 换成 UN WPP 2024 瑞士年龄别表，默认年 one-shot/12×720 同 `state_hash=cd118a8b…`、28 alive / 28 being / 0 出生 / 0 死亡、8,536 条档案；第二年 3 条 `being.died` 全 actor 46。R16 补 1 字节 `being.death_cause`，默认年哈希不变，第二年 3 条 `OldAge`。R17 把寿数固定为 98 岁硬上限，默认年 `state_hash=0e37f14e…`，第二年 27 alive / 1 条 `Natural`（tick 9696），不再有 tick 8640 集中寿终。R18 把默认自然死亡换成命理寿元、世界历改 365 天：默认年 8,760 tick `state_hash=42c79d1a…`、28 alive / 0 死 / 8,680 档案，第二年档案 1 条 `Fate`（tick 17,520），五年探针 27 alive / 1 死；六臂 `trade_off=746/0/254`、其余 `988/0/12`，`frontier_share_percent` 90→50 已单独说明。R19 加出生台账（`Society.births`、schema 26）：默认年 8,760 tick one-shot / 12×730 同 `state_hash=e3d41350…`、28 alive / 0 出生 / 0 死 / 8,680 档案；第二年 `d8fe8d62…`，五年 `f9a635c1…` / 27 alive / 1 死（tick 17,520，`Fate`，出生日 `-30660`、时 3 分 51、男、开局既有居民）；六臂 `trade_off=746/0/254`、其余 `988/0/12`，只有六条哈希换新。R20 把开局人口变成参数：`worldctl new --beings N --region NAME`，默认 28 人路径不变；`--beings 28` 仍初始 `8356c413…` / 一年 `e3d41350…`；3 人一年 3 alive `e43258a7…`；1000 人 1,000 tick 988 alive `110ce6ad…`、一年 997 alive / 1,009 being / 9 出生 / 12 死 `a3f5e817…`；3 人指定 Region 1,000 tick 3 alive `b9615c99…`。R21 给 `being_list` 每行追加 `birth: BirthRow | null`：正式 28 人 28 行全部有性别、整岁、四柱与出生时分；没有台账的 `census`/诊断状态是 `null` 且 UI 显示“未登记”；四柱只由 `fate-engine` 常量表转文本，不重算，schema/快照/RNG/tick 未动。**仍不能声称“默认年完全稳定”或 D3**：R16–R19 只有 1 字节原因码、没有疾病/意外概率模型、`seir.died` 口径未合、无分年龄生育/婴儿/孕产妇死亡、`Narrative.history` 无长期容量上限、分块 replay 只覆盖最后 720 tick 逐 tick、多年回放未做；一年 0 死只是 28 人小样本的正常结果，不是“死亡逻辑没跑”，R17 的 98 岁上限与 R18/R19 的命理寿元在 28 人里都可能多年不触发。详见 `docs/13` §R12/§R13/§R14/§R15/§R16/§R17/§R18/§R19 与 `jobs/r12-population-real-rates/verification.md`、`jobs/r13-species-cap-and-default-year/verification.md`、`jobs/r14-archive-fold-mirror/verification.md`、`jobs/r15-real-death/verification.md`、`jobs/r16-death-cause/verification.md`、`jobs/r17-lifespan-cap/verification.md`、`jobs/r18-fate-lifespan/verification.md`、`jobs/r19-birth-fate/verification.md`。
- `docs/12-material-world-design.md` 的“电网/管网明确不做”**已由 R6 反转**（2026-11-27）：供水网（水源/水厂/管网/用户四段的**账**）已做，落在 `WorldState.water`；**电网、真实流体（管径/压力/节点水头/拓扑）、热量传导仍然不做**。反转的边界写在 `docs/12` §2 表格与 §7 第 1 条，引用前先读那两处，不要概括成“管网做了”。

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

2026-11-28 补充：本机 `just verify` 还会卡在 `python -m ruff` 的 `.ruff_cache` 初始化（拒绝访问），同一份 lint 用 `python -m ruff check --no-cache ...` 可通过；`just test-python` 若报缺 pytest，可临时 `pip install --target <临时目录> pytest` 并设 `PYTHONPATH`。两处都是环境问题，不改 `justfile`，也不要为此改断言。

### 4.2 终端脚本优先用 Node（2026-11-28）

需要写临时脚本、批量处理文本 / CSV / JSON 或做校验时，**优先用 Node**（本机 `node` v22，写 `.mjs` 或 `node --input-type=module -e`），不要用 PowerShell 复杂内联管道与多层引号——本机实测后者易错且难排。`cargo`、`just`、`git` 等原生命令仍照常通过 shell 调用；这条只约束「自己写脚本」的场合。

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
