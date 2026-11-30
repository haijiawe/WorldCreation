# WorldCreation（创造世界）

## 新人从这里开始（20 分钟）

第一次进这个仓库，按这个顺序走，别先翻 `docs/`：

1. 读 `AGENTS.md`（全文）—— 规矩都在这里：批次固定顺序、架构红线、目录纪律、完成定义。
2. `just verify` 跑一遍，确认环境能用。跑之前**必须先设 `TMP`/`TEMP`**（见下），否则会看到一堆与代码无关的假红。
3. 读 `docs/agent-map.md` —— 任务 → 文件 → 门禁的索引，想改哪里先查这里。
4. 想改什么先查 `docs/11-open-work.md` —— 哪些做了、哪些没做，缺口都挂在 `jobs/*/verification.md` 上。
5. 开工用 `jobs/_templates/contract.md`，收口用 `jobs/_templates/verification.md`；`verification.md` 必须分离已实测 / 推断 / 未验证 / 偏差 / 剩余风险。

**环境陷阱**（`AGENTS.md` §4.1）：本机 `%TEMP%` 下编译出的 exe 跑不起来（退出码 101，不写文件），`just verify` 前必须把 `TMP`/`TEMP` 指到可执行目录：

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null
```

不设会看到 `model-client` 的 `sidecar_spawn` 4 条失败加全部 doctest 失败，**都不是代码问题**。根因未定位（最可能是安全软件策略），规避手段是确定的。

<!-- 本节由 jobs/repo-onboarding 插入；下面的历史状态段保持原样，不改动。 -->

> 历史状态（截至 2026-11-17；当前状态见下一段设计基线）：**蓝图 + 工程骨架 + 生成/模拟/经济/社会/认知/命理/Agent/训练/发布各条链路都已落地并有门禁。**已收口批次：0000、0000A、0000B、0001、0001A、0002、0003、0004、0005、0006、0008、0009；0007、0010、0011、0012、0013 为部分交付；2026-11-17 又落地二十二个 job（0014 跨区贸易、0015 进程树兜底、0016 模型文件校验、0017 人口基线门禁、0018 自然层、0019 默认配置性能、0020 命盘导出、0021 角色卡与世界卡、0022 MCP 客户端、0023 人口承载上限、0024 模型下载与续传、0025 叙事读路径、0026 法律与信息传播、0027 卡片界面、0028 Agent 导入/内容/会话、0029 人口门禁四臂、0030 诊断导出与面板、0031 剧本场景、0032 社会层第二批、0033 Agent 编年与满意度、0034 训练侧成长采集、0035 玄幻层移植、0036 社会层第三批、0037 审批请求队列、0038 训练编排层、0039 Agent 运行时接线），全部记在 `jobs/<id>/verification.md`。按 `docs/06` 的 95 条 CAP 计：§1.1 现在给**每一条**都列了状态行：**95 条能力 / 97 行**（CAP-013、CAP-014 各两行），其中**已交付 5 条、部分交付 85 条、明确未交付 7 条**，**没有一条是「注册了但没账」的**（最后补上的是 CAP-096 图像/TTS 与 CAP-117 通知通道，见 `docs/11-open-work.md`）。完成状态只以 `docs/06` §1.1 与各 `jobs/<id>/verification.md` 为准，不要只看本段。

这是 NPC World 的全新重写工作区。目标范围包含现有代码体现的全部主要能力：宇宙与世界生成、长期模拟、生态与文明、个体认知与叙事、命理体系、运行时 Agent、模型管理、训练、存档和桌面 Studio。

旧项目仅作为代码行为参考；**不迁移旧存档，不承诺旧 seed 复现，不复制旧目录结构。**

> **设计基线（2026-11-30）**：仓库处于核心重写，R0–R66 已按批次推进；R10 已收口，R11a–R11c3、R12（人口现实率）passed（R40 收口复核）、R13（默认年性能）passed（R40 收口复核）、R14（归档折叠镜像）passed、R15（现实死亡）passed、R16（死因账本）passed、R17（寿数硬上限）passed、R18（命理寿元）passed、**R19（出生即命）passed、R20（开局人口）passed、R21（出生台账投影/UI）passed、R22（出生户）passed、R23（SEIR 病死账本）passed、R24（出生户摘要）passed、R25（分年龄生育形状）passed、R26（户实体）passed、R27（婚姻/监护/继承 v1）passed、R28（城市/地区层级）passed、R29（疾病与医疗 v1）passed、R30（多年回放/档案上限/性能）passed**：默认自然死亡改由四柱命基、大运/流年与锚点修正推出，`DeathCause::Fate=7`；UN WPP 2024 年龄别表退出默认路径。R19 在 `Society.births` 为每个 being 固化出生日/时/分、性别、父母、祖德与四柱（`SchemaVersion` 25→26），性别按父母八字十六字 + 子女流年二字 + 祖德定，新生子女带父母闭环。R20 把开局人口变成参数：`worldctl new --beings N --region NAME`，默认仍是 28 人；不传参数初始 `8356c413…` / 一年 `e3d41350…` 逐位不变，3 人一年 3 alive `e43258a7…`，1000 人 1,000 tick 988 alive `110ce6ad…` / 一年 997 alive / 1,009 being `a3f5e817…`；人口 release 六臂 21/21 过，debug `just test-population` 仍有 1 条宿主内存 OOM 偏差（`jobs/r20-start-population/verification.md` §5）；（R20 当时没有独立 `City`；R28 已补城市层，但 `--region` 仍只按引擎 Region 名过滤，不是真实城市选择）。R21 把 `BirthRecord` 接进 `being_list` 与 Studio 出生列：正式 28 人 28 行都有性别、整岁、四柱、五行与出生时分，`census` 等没有台账的状态是 `null` 并显示“未登记”；只读投影，不改 schema/快照/RNG/tick。**R22（2026-11-29）** 给 `BirthRecord` 追加 `household_id`（schema 26→27）：开局既有居民按地点切出生户，新生儿继承母亲户，`BirthRow` 与 Studio 出生列显示“户 N（M 人）”；真实 28 人 14 户、3 人 3 户、1000 人 462 户，每户人数只算存活者。这只是出生事实标签，不是 `Household` 实体、户主/住址、婚姻或继承。**R23（2026-11-29）** 把 `seir.died` 并入死亡账本：SEIR 仍只写事实、不碰 `Being.alive`，`AgingSystem` 在下一个日界对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died` 与 `being.death_cause=Disease(6)`，同一人只收口一次；默认 28 人一年 8,760 tick `state_hash=8e8aa361…`、28 alive / 0 死；`event_feed` 有 102 条 `seir.census`，实时窗口内没有 SEIR 转移；补审 `narrative-archive.bin` 5,599 条发现有 2 例轻症（6 条转移，0 条 `seir.died`），所以默认一年有病例但无疾病死亡，收口路径由夹具证明。**R24（2026-11-29）** 给 `BirthRow` 追加只读 `household: HouseholdSummary | null`：由同一批 `BirthRecord` 派生同户成员数（含死者）、存活数、推定户主（存活成员中出生日最早者）与存活成员当前最常见地点；`alive_count=0` 时 head/location 全 `null`。默认 28 人同 seed 一年仍 `state_hash=8e8aa361…`、28 alive / 28 being / 14 location，`being_list` 28 行全部有摘要、14 户、每户 2 人；只读投影，不改 schema/快照/RNG/tick，不是 `Household` 实体、户主/成员表/住址/婚姻/继承。**R25（2026-11-29）** 把母亲选择从“同地点育龄女性按 id 轮流”改成 UN WPP 2024 瑞士 7 段年龄别生育率加权（15–19 1.5‰、30–34 111.0‰、45–49 1.4‰）；总出生率仍由 9‰/年锚点决定，不把 TFR 1.44/1.29 当成世界总生育率，父亲仍按 `day_index+slot`。六臂 1,000 tick 六条哈希/计数/粮食/运输逐位未动（births 全 0）；默认 28 人 replay 8,760 tick `8e8aa361…`、`first_divergence=null`；真实 1000 人一年 8,760 tick **112.36 秒**、`4e053372…`、995 alive / 1,010 being / 10 出生 / 15 死，10 位母亲 21–40 岁（30–34 段 4 人，15–19 与 45–49 各 0）；全量 201 段 / 3,904 passed。OPEN-44 的分年龄生育只到“形状”，婴儿/孕产妇死亡仍 OPEN。**R26（2026-11-29）** 把出生户升级成 `Household` 实体：`Society.households`（`id`、`founded_tick`、`members` 成员表含死者），schema 27→28、旧快照拒绝；开局 28 人仍 14 户、1000 人仍 462 户，新生儿在 `SetBeingBirth` 落地时入籍，R24 摘要改读实体成员表、旧状态回退台账。真实 28 人初始 `926e947b…` / 一年 `9c5e244b…`（28 alive / 28 being）、replay `ticks_compared=8760`；1000 人 1,000 tick `8f11bf47…`（1001 being / 986 alive / 462 户、1,001 行全部有摘要）。仍然没有户主、住址、婚姻、抚养与继承。**R27（2026-11-29）** 把户实体推进到基础家庭：`Society` 追加 `marriages` 与 `guardians`（schema 28→29），`FamilySystem`（id 53，日频）按同地点、成年、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁稳定贪心配对，每户每日最多 16 段；`AgingSystem` 在死亡当 tick 结束婚姻，其它死亡通道由 `FamilySystem` 兜底；孤儿优先同户最年长成年在世监护人；遗产按“有效配偶 → 子女 → 同户存活 → 同地点存活 → 国库”第一非空层独占。真实 28 人初始 `fe7df288…` / 一年 `201b1313…`（25.43 秒、28 alive / 28 being、1 段有效婚姻、3 个孤儿监护人、28,000 文守恒），replay `ticks_compared=8760`；1000 人 1,000 tick `4a7bec7c…`（8.00 秒、1001 being / 986 alive / 462 户、247 段有效婚姻、202 个孤儿 / 163 个有监护人、1,000,000 文守恒），replay `ticks_compared=1000`。六臂计数/逐地点/粮食/运输不变、只重钉六条 hash；仍无离婚/再婚/收养/遗嘱/遗产税/户主/住址/迁出/分家/合并，婚姻与 `heirs` 是作者规则/SEEDED。**R28（2026-11-29）** 把地理层补成 `Region → City → Location` 三级：`Physical.cities` 新增独立 `City` 实体（区域内的地点集合，不是行政区），schema 29→30、29 及更旧快照拒绝；每 region 一城，默认 28 人与 1000 人世界都是 **7 城 / 14 地点**。`GeographyView.cities`、`CityRow`、`LocationRow.city/city_name`、Studio 城市表与 `worldctl info city_count` 已接；15 个气候码各配一座现实参照城市（整数微度，明确“不是世界坐标”）。真实 28 人初始 `d1698d50…` / 一年 `30d50da0…`（28 alive / 28 being），1000 人初始 `8d5a0f96…` / 1,000 tick `0ca40d8c…`（1001 being / 986 alive），两档 replay `first_divergence=null`；事件/变更计数与 R27 逐位相同，只有 `state_hash` 因 schema+`cities` 换新。城市仍无边界/政府/财政/人口普查/建城拆城迁城，真实高程/地形与路程仍缺。**R29（2026-11-29）** 把疾病与医疗推进到有状态的 v1：`WorldState` 末尾追加 `health`（schema 30→31，30 及更旧快照拒绝），免疫 180 天写本地日、SEIR 只避开活跃病例与未到期免疫者；无活跃病例的日界按 0.5%/日抽引入，分年龄 CFR 五档 `[10,2,5,15,60]` bp，每地点按 `medical_level(food_capacity)` 给 1–5 个治疗位（在治 CFR ×40%），暴露减精力 1,500bp；孕产妇死亡 `Maternal=8`（MMR 5/100000）与婴儿死亡 `Infant=9`（NMR 2.4/1000 折日）由 Aging 进死亡账本。`HealthView`/`ClinicRow` 只走 `state_view::health` 与 `worldctl info.health`，不加入 `StateLayerKind` 第六层、不做 Studio 新面板。真实 28 人 seed 1 初始 `e94e0d14…` / 一年 `e15625d4…`（28 alive / 28 being / 0 出生 / 0 死、`health` 全零、归档无 SEIR），1000 人 seed 20261129 初始 `666e6d89…` / 1,000 tick `645f9d1f…`（1001 being / 986 alive、41 活跃病例 / 98 免疫 / 1 在治、疾病死亡 0），两档 replay `first_divergence=null`；六臂计数/逐地点/粮食/运输逐位未变、只重钉六条 hash（170.4 秒）。仍无医院/医生、医疗财政、药品/疫苗/隔离/多种疾病/接触网络，CFR/MMR/NMR 是 D2 参数不是年龄别真实校准；28 人默认年无病例，孕产妇/婴儿路径只由诊断夹具证明。**R30（2026-11-29）** 第一次把 28 人 seed 1 世界跑到 **87,600 tick（十年）**：10 段 × 8,760 tick 的跨进程分块与一次进程内分 9 批 `advance`（只保存一次）得到逐位相同的 `state_hash=05cc9d7a…`、`events=544,485`、`mutations=17,529,356` 与 `archive_bytes=9,131,407`，只有 `generation` 不同（11 vs 2）；十年世界 27 alive / 30 being（2 出生、3 死亡）、7 城 / 14 地点、`health` 4 免疫 / 0 活跃，归档 100,835 条 / 9.13 MB，`history_records` 与 `archive_records` 一致；分块世界 `replay --to 87600` 为 `first_divergence=null`、`ticks_compared=8760`。`world_store::archive::MAX_ARCHIVE_RECORDS=1_000_000` 与 `ArchiveError::TooManyRecords` 把超限档案挡在分配之前，`worldctl info` 追加 `archive_records`/`archive_bytes`/`history_records`；**不截断 `Narrative.history`**，因为 30 多个折叠读取者依赖全历史。性能：分块端到端 1,175.30 秒（峰值 48.5 MB）、一次进程 2,567.62 秒（峰值 146.7 MB）。仍 D2：1000 人十年未跑、无分层归档、无 profile 拆分。默认世界历 **365 天**（`customs`/`underworld`/`is_season_start` 仍有 90/91 日季界残差，见 `jobs/r18-fate-lifespan/verification.md` §8.3），R19 one-shot 8,760 tick 23.22 秒、12×730 同 `state_hash=e3d41350…`、28 alive / 28 being / 0 出生 / 0 死亡、档案 8,680 条；第二年 `d8fe8d62…`，五年探针 27 alive / 1 死（tick 17,520，`Fate`）。OPEN-43 关闭；OPEN-44 自动下探与同 tick 寿终边界效应已关闭，`seir.died` 已由 Aging 收口（一天延迟），疾病/意外概率、婴儿/孕产妇死亡仍未决（R25 只补分年龄生育形状）；OPEN-45 的 Household 实体 v1 与 R27 基础婚姻/监护/继承已补，离婚/再婚/收养/遗嘱/遗产税/户主/住址/迁出/分家仍 OPEN（R26/R27）；OPEN-46 的城市层已由 R28 建起（`City` 实体、7 城/14 地点、参照城市），城市边界/政府/财政/真实经纬度与建城/拆城/迁城仍 OPEN。R31 把玩家命令接进闭环：`world-domain::command` 三条定长 payload（税率 19 B、拨款 25 B、指令 18 B）、`world-sim::command` 固定裁决顺序与 `command.accepted`/`command.rejected` 审计、`player_command` Tauri 命令 + `worldctl command` + Studio `CommandPanel`；真实 28 人 seed 1：税 800 在 tick 2 落地 `d236805e…`、拨款 100 → tick 11、forage → tick 12、一年 `31e0966f…`（28 alive / 28 being、treasury 1708、14 市场 1×800/13×500），同 seed 同 tick 10 命令世界 `ac397fab…` ≠ 无命令对照 `fff281b8…`、两个世界同命令序列同哈希；R43 已把命令信封写进 `inputs/commands.wcin`（`worldctl` 路径），R59 让 Studio 的 `advance_world` 在推进前写同一份日志并按 `command_id` 去重，Studio 命令世界可跨进程重放；R60 让打开世界时读回日志，同一 `command_id` 跨进程返回 `DUPLICATE_COMMAND`、不二次落地；R62 已补日志分段与保存/日志原子性；跨进程原裁决结果与权限分级仍见 OPEN-48。验收基线是 `docs/design/world-engine-20261124/`（2026-11-24 世界引擎设计包，只读参照）；为什么改、改哪些、R0–R62 批次与状态见 `docs/13-world-engine-core-rewrite.md`；每批怎么验收见 `docs/14-execution-spec-v2.md`；不可逆决定见 `docs/adr/ADR-0004-world-engine-core-rewrite.md`。设计包里的 Python P0.4 是参照实现，不是本仓运行结果；按设计包的 D3 口径，当前 144 格中 **D3 = 1**（`S6-E3` 气候/海洋/水文，R41 按「分布级回放 + 机制级可解释」升格），其余 D1 63 / D2 36 / N/A 44。R33–R38 补公历投影、太阳时间、城市时区、24 节气与月相，并把黄赤交角与朔望月搬进 `Physical.celestial`（schema 33）；R39/R41 把水文做成分布级回放与第一格 D3；R40 清 R12/R13 欠账并在 schema 33 上重钉六臂；R42 关闭 OPEN-34（取水 cap 是业务约束不是实测）；R43 把命令信封写进 `<world>/inputs/commands.wcin`，命令世界可跨进程重放；R44 裁定不做分层归档（OPEN-47 关闭，全量镜像 + 分块 save）；R45 把 R32 在 schema 33 上做完——1000 人一年 `133659c7…`（995 alive / 1,010 being / 归档 12,399 条 / 1,189,588 字节 / 107 秒 release）与 12×730 分块同 hash，真实 `studio-host.exe` + WebView2 完成打开/推进/命令/保存/重启续跑（8761 `d4b36396…` 与 8764 `f6743084…` 与 CLI 逐位一致），故障恢复四条全过（见 `jobs/r45-thousand-desktop/`）。R46 把 `S7-E3` 文明层水治理从 D1 升到 D2：`WaterNet` 追加 6 个调水数组（schema 34），`closure_error` 新增 T 断言「调出 == 调入 + 路上损失」，口径是只补生活用水缺口、不补贴农业灌溉；真实 28 人一年 `8769b6d3…`（28 alive / treasury 1758，计数与 R38 一致）、1000 人 1,000 tick `3a61927c…` 且 `water.transfer` 真实发生（tick 984、`oceanic site 1`），两档 replay 无分叉（见 `jobs/r46-civil-water/`）。 **R47（2026-11-30）** 把 R27 的家庭规则从 Rust 常量抬成世界状态里的文明法：`WorldRules` 末尾追加 `civil: CivilLaw`（`adult_from_years` 18 / `spouse_max_age_gap` 10 / `max_marriages_per_day` 16 / `marry_to_years_male` 59 / `marry_to_years_female` 49 / `inheritance_tax_bp` 0 / `inheritance_rule` SpouseFirst，`SchemaVersion` 34→35），`family.rs` 的成年判定、婚配候选与 `heirs` 全部改读规则，继承分 `SpouseFirst`/`ChildrenFirst`/`EqualSplit` 三档，`aging_system` 先扣遗产税再分；新命令 `set_civil_law` 10 字节载荷 + `CIVIL_LAW_OUT_OF_RANGE` 拒绝码，接受时写 `command.accepted` 与 `civil_law.changed`（旧值/新值各 25 字节），`worldctl info` 报 `civil_law` 七字段。默认值逐位等于 R27 常量，真实 28 人 seed 1 一年 `71d64a86…`（28 alive / events 54,839 / treasury 1758）与 1000 人 1,000 tick `b851fb86…`（986 alive / 41 活跃病例）的计数与 R46 逐位相同，两档 replay `first_divergence=null`；六臂只换六条 hash。`S7-E7` 升 D2，144 格变为 **D1 73 / D2 26 / D3 1 / N/A 44**；仍无立法程序、离婚/再婚/收养/遗嘱/户主/住址/迁出。**R48（2026-11-30）** 把 `S6-E4`/`S7-E4` 从 D1 升到 D2，把「这块地的土好不好」做成 `Region::climate_code` 的**纯函数**（`crates/world-hydro/src/soil.rs`，**不新增世界状态，`SchemaVersion` 仍是 35**）：15 档气候各一套 `SoilProfile`（质地五类、年降水 100–2,400 mm、可蚀性 `K` 300–4,500、肥力 0–10,000 bp），`rain_erosivity` 用 8 个节点分段线性插值逼近 `0.0489·P^1.61`（禁 `pow`），`annual_loss_t_per_ha_x100` 是 USLE 简化式 `A=R·K·LS·C·P`（`LS` 固定 0.3、`P=1`、`C=1−cover/10000`），`farming_soil_bp` 把肥力按侵蚀折减成耕地地力（侵蚀封顶扣 40% 肥力）。`material::harvest_grams` 追加第 6 个参数 `soil_bp`（传 `10_000` 等于 R47 旧行为），`farming_system` 按田块所在区域的气候取地力；`hydroctl` 打印 15 档土壤表、`worldctl info.soil` 每区域一条。真实 28 人 seed 1 初始 `4814b230…`（**没变**，初始状态没有田）与一年 `9f40523c…`（events 4,069 / treasury 1758 / 归档 8,674 条 789,080 字节，计数与 R47 逐位相同）、1000 人 1,000 tick `57d2df8d…`（986 alive / 1,001 being / 41 活跃病例）两档 replay `first_divergence=null`；六臂 `just test-population` 193.8 秒 exit 0，alive/births/deaths/逐地点/运输逐位未变、`grain_by_location` 全线下移（savanna 两站点 −600 到 −1,600 g），只重钉六条 hash 与粮食锚点、band 宽度一条未改。144 格变为 **D1 71 / D2 28 / D3 1 / N/A 44**；仍无数字高程与坡度、侵蚀没有表土存量、土壤表是生物群区参照不是实测（见 `jobs/r48-soil-erosion/`）。**R49（2026-11-30）** 把 `S6-E5`/`S7-E5` 从 D1 升到 D2：`Ecology` 末尾追加 `cohorts`（每个物种幼/成/老三档）与 `succession`（每个区域演替成熟度），`SchemaVersion` 35→36；**`biomass` 仍是唯一权威总量**，`cohorts` 只是最近一次生命通路写下的细分，没登记时读作全成体，`succession` 缺省 10,000（顶极）所以没登记演替的世界承载能力逐位不变。三条行为：捕食优先吃幼体（单次最多取走幼体 60%，不够再向成体/老体要）、只有成体能繁殖、每次通路老化一次（幼→成 300bp/日、成→老 40bp/日、老体 120bp/日自然死亡离开账本），份额按通路时长/日长折算，稳态形状约 幼 9.1% / 成 68.2% / 老 22.7%（解析解）；演替系数 `2000 + 8000×maturity/10000` 乘在 `producer_capacity` 上，退化（`output_modifier_bp` 下降）立刻压回、安静下来按 10bp/日爬升。守恒断言改成 `before == after + added + elder_deaths`——老体死亡是新的质量出口，不承认它第一次有老体死亡的通路就会红。`worldctl info.ecology` 报 `species_count`/`roster`/`biomass_total_g`/`biomass_by_trophic`/`cohorts_registered`/`succession_registered`/`lowest_maturity_bp`，`SpeciesRow` 多了 `juvenile_g`/`adult_g`/`elder_g`、视图多了 `succession`。真实 28 人 seed 1 初始 `51f7f29c…`（变了：`Ecology` 多了两个空表的长度前缀）与一年 `d21fb3d1…`（28 alive / 28 being / events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节 / 128 物种 / 7 区演替 / 最低成熟度 9,085，25.5 秒）、1000 人 seed 20261129 初始 `7a1ab5be…` 与 1,000 tick `1fd45014…`（986 alive / 1,001 being / 41 活跃病例 / 6 区演替，6.4 秒），两档 replay `first_divergence=null`；六臂 `just test-population` 238.5 秒 exit 0，alive/births/deaths/逐地点/粮食/运输与 R48 逐位相同（1,000 tick 只有 41 个世界日，老化还看不出行为差异），只换六条 hash、band 宽度一条未改；全量 207 段 / **4,047 passed**。144 格变为 **D1 69 / D2 30 / D3 1 / N/A 44**；仍有个体只是生物量的纯投影（生境斑块判定不做）、没有食物网、三条日率是作者设定不是真实种群统计（见 `jobs/r49-population-structure/`）。**R50（2026-11-30）** 把 `S6-E16`/`S7-E16` 从 D1 升到 D2，也就是把「外挂内容包能不能安全进这个仓」说清楚：`crates/app-api/src/content/rules.rs` 把内置规则、包内 `rules` 与 `templates/rulesets.json` 的规则集编成一份 `CompiledRules`——15 个受控字段（`ticks_per_day`/`days_per_year`/`hunger_per_tick_bp`/`eat_threshold_bp`/`satiation_bp`/`max_eat_grams`/`default_tax_bp`/`repair_threshold_bp`/`repair_share_bp`/`breeding_residents`/`fertile_from_years`/`fertile_to_years`/`wage_base_weight`/`skill_gain_per_day_bp`/`migration_pressure_bp`）各自带 `RuleOrigin{Builtin,PackRules,Ruleset(id)}`，搬运只调 `materialise::world_rules_from_sections`（不写第二份），严格模式对「两层写了不同值」报 `Conflicting`，`rules_digest` 是来源名 + 整段规则文本的 blake3 前 32 hex；`migrate.rs` 把包格式定到 2，`format_version` 缺省读作 1，`MIGRATIONS` 一条 1→2（幂等、只做加法、不碰被 `content_hash` 覆盖的文件），`Capability{Content,Rules}` 决定包能写什么——声明了规则却没 `rules` 能力的包整包拒绝（内置包 `material.rules` 空但 `templates/rulesets.json` 有 2 套，所以内置包授 `content,rules`）。`Manifest` 加 `format_version`/`capabilities` 两个可选字段，内置 `assets/content/manifest.json` 显式写到 2（`content_hash` 仍 `e8df3e69…`），`import_pack` 先迁移再校验能力，`worldctl content --action inspect / migrate / rules` 三个动作进 CLI。真实入口 11 份证据（内置包 format 2、v1 包迁移前后 `content_hash`/`rules_digest` 逐位相同、再迁幂等、冲突包 exit 1、只给 `content` 能力的包被拒）；**世界一位没动**：28 人一年 `d21fb3d1…`、六臂六条 hash 与 R49 逐位相同、`just test-population` 205.6 秒 exit 0，全量 **207 段 / 4,067 passed**。没有 WASM、没有 mod 代码执行、没有热加载、没有多包合并；能力是声明不是授权。**R51（2026-11-30）** 把 `S6-E10`/`S7-E10`（政治层）从 D1 升到 D2：`Polity` 末尾追加 `legitimacy_bp`（5000）/`tax_compliance_bp`（5000+legitimacy/2）/`unrest_bp`（(10000−legitimacy)×3/5）/`treasury_at_last_day`（上一世界日界国库），`SchemaVersion` 36→37；`politics/legitimacy.rs` 是纯函数（向 5000 回归 ±20/日、饥饿率每 1% 扣 40bp 单日封顶 1500、税负偏离每 100bp 扣 30bp 封顶 ±300、国库撑不到一天 −200 撑过 30 天 +50），`compliance_for`/`unrest_for`/`is_crisis(<2000)`/`tax_with_compliance`（满格与 R50 的 `tax_on` 逐位相同）；新 `PolitySystem`（id 54，日频 `CommitFacts`）每日写 `SetPolityStanding` + `SetTreasuryAtLastDay`，合法性 <2000 且最近一个世界年窗口内无危机时写 16 字节 `polity.legitimacy_crisis`（subject 回退链：主行星 → region → location → being）；`consumption_system` 抽税乘遵从率（28 人一年 treasury 1,758 → 1,750）、`treasury_grant` 落地时合法性 +100；`worldctl info.polity`。真实 28 人一年 `de382cf4…`（polity 5000·7500·3000·1750）、1000 人 1,000 tick `7cc39a97…`（986 alive / polity 5010·7505·2994·2371），两档 replay `first_divergence=null`；危机真实复现（100 人挤 `ice_cap 2` + 税率 10000 跑 400 tick）legitimacy 1,869、恰 1 条 `polity.legitimacy_crisis`（tick 888）；六臂 alive/births/deaths 与 R49 逐位相同、六条 hash 全换，`just test-population` 211.3 秒 exit 0，全量 **207 段 / 4,084 passed**，`cargo clippy --workspace --all-targets -D warnings` 全绿。144 格变为 **D1 65 / D2 34 / D3 1 / N/A 44**；仍无选举/党派/政变/立法程序/外交朝代状态化，`unrest_bp` 只是观测量，低合法性正反馈无阻尼。**R52–R66（2026-11-30）** 追加舆论与信息失真（R52）、C 类 6 格终局（R53）、审计升级（R54）、折叠窗口（R55/R56）、S6-E7 子格（R57）、宇宙层台账（R58）、Studio 命令日志（R59）、跨进程重复 id（R60）、命令日志诊断（R61）、日志分段与保存/日志原子性（R62）、原裁决持久化与进程级 Observer（R63）、出生性别混合桶（R64）、CDC 年龄别 CFR 与 MMR/NMR 参照（R65）、多 seed 多年矩阵（R66，16/16、两条 replay 无分叉、CBR 7.841‰ / CDR 11.070‰）。当前 144 格仍 **D1 63 / D2 36 / D3 1 / N/A 44**，`S6-E7a/E7c/E7e` 仍 D2；全量 **207 段 / 4,138 passed / 9 ignored / 1 filtered**。

**R52（2026-11-30）** 把 `S6-E11`/`S7-E11`（信息/文化/叙事）从 D1 升到 D2：`WorldState` 末尾追加 `public_opinion`（每区信任/传言/失真 + 审查等级，`SchemaVersion` 37→38），`opinion.rs` 纯函数（衰减 1/20、审查压制 level/8、失真 level/50、扩散 3‰、信任向合法性 2%/日、传言扣 rumor/200、失真扣 distortion/100、饥饿压力 4/10 封顶 2,000、死亡 200/条封顶 1,000、危机 500），`OpinionSystem`（id 55，日频 `CommitFacts`）每日写 `SetOpinion`，传言 >7,000 且该区一年内无事实时写 12 字节 `information.rumor_surge`；`apply_trust` 把平均信任以 `(trust−5,000)/100` 单日封顶 ±50 修正进合法性；`set_censorship` 19 字节命令（`UNKNOWN_REGION`/`CENSORSHIP_OUT_OF_RANGE`）写 `command.accepted` + 4 字节 `information.censorship_changed`；`worldctl info.opinion`。真实 28 人一年 `3c35c000…`（七区全中性、treasury 1,750、events 4,106）、1000 人 1,000 tick `d56a88d5…`（986 alive / 传言 77–267），两档 replay `first_divergence=null`；七区满格审查 30 天失真 3,104–3,149、信任 4,508–4,530、合法性 5,000→4,980；饥荒+重税世界 1,402 tick 内恰 7 条传言四起（每区一条）、传言 10,000；六臂 alive/births/deaths 与 R51 逐位相同，`just test-population` 259.3 秒 exit 0。144 格变为 **D1 63 / D2 36 / D3 1 / N/A 44**。**R53（2026-11-30）** 给世界层 C 类 6 格判终局：`S6-E14`/`S7-E14`（内容/素材/表现）与 `S6-E17`/`S7-E17`（伦理/法律/安全）判**不做，保留 D1**——表现层由产品前端负责，内容包只做数据（CAP-127）；运行时安全在 agent-runtime（CAP-104）。`S6-E15`/`S7-E15`（验证/校准/不确定性）保留 D1，转**横切 backlog**，`docs/09` 新增 **OPEN-49**。分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**；世界层 36 格的 A/B/C 类至此都有终局判定。当前基线：**52 个出货系统**、`SchemaVersion` **38**、注册表冲突 **1005**、CAP **105**；全量测试与 `just test-population` 读数见 `jobs/r52-opinion-v1/verification.md`。

**R54（2026-11-30）** 清台账欠账：`docs/15` 的 10 行、40 处裸文件名/缺行号/JSON 证据指针换成真实 `文件:行`；审计脚本把 R41 前的 `7-d3-zero`（要求 D3 格数必须为 0）升级为 `7-d3-evidence`（每个 D3 格的 code/test/data/calibration/replay 五列都不得为 `none`），不是删断言。`node jobs/grid-audit-v2/verify-grid-audit.mjs` 从 13 PASS / 2 FAIL 收口到 **15 PASS / 0 FAIL**，565 处指针全部存在且行号在范围内；144 格分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。

**R55（2026-11-30）** 修 R51/R52 的长跑失忆：`PolitySystem` 的“最近一个世界年有没有危机”和 `OpinionSystem` 的“最近一个世界日死了几个人 / 最近一个世界年有没有传言四起”从只读 `Narrative.events` 改为读 `Narrative.folded_events_since`。census 每游戏日归档一次，trade_off 在 1,000 tick 内把 2,519 条事实折进 `narrative-archive.bin`，旧日窗漏掉归档里的 254 个死者；新日窗看见它们，所以该臂 `state_hash` 从 `5a20f502…` 移到 `e5729176…`，alive/births/deaths、逐地点死亡、粮食与运输四项与 R52 逐位相同，其余五条哈希不变。28 人一年 `3c35c000…`、1000 人 1,000 tick `d56a88d5…` 不变，两档 replay `first_divergence=null`；`just test-population` 177.1 秒 exit 0，band 一条未改。没有 schema/命令/UI 变更，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。

**R56（2026-11-30）** 把 `Narrative::folded_events_since` 从全量过滤改成二分起点：`history` 与 `events` 都按序号升序、序号随 tick 单调，`partition_point(event.tick() < since)` 后只迭代窗口内事件。`retention` 新增边界等价性测试，28 人一年 `3c35c000…`、1000 人 1,000 tick `d56a88d5…` 与 R55 逐位相同，六臂六条哈希全部不变（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`）；`just test-population` 228.1 / 191.9 秒两次 exit 0（R55 为 177.1 秒，机器负载差异，不据此声明加速），全量低并发重跑 4,110 passed / exit 0（R61 后为 4,122）。分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。

## 已选技术线

| 层 | 选择 | 只负责什么 |
|---|---|---|
| 世界与模拟 | Rust workspace | 确定性生成、固定 tick、实体状态、规则裁决、回放 |
| 桌面宿主 | Tauri 2 + Rust | 窗口、能力权限、进程监督、命令/事件桥 |
| Studio UI | React + TypeScript + Vite | 页面、交互、可视化、临时 UI 状态 |
| 运行时 AI | Rust + llama-server sidecar | 模型调用、结构化提案、队列、预算、降级 |
| 模型协议 | `model-client` crate | 统一 ModelPort、流式/取消/usage/健康，避免各业务自建 HTTP |
| Agent Runtime | Rust | 规划、工具、技能、MCP、审批、trace、记忆、独立 agent 存储 |
| 训练与数据 | Python + uv | LoRA/训练、评估、离线数据处理；不进同步模拟热路径 |
| 持久化 | SQLite + 不可变快照文件 + 事件段 | 世界目录、提交指针、查询投影、回放与恢复 |
| 上游推理 | llama.cpp | 由 sidecar 使用；不在本仓维护定制 C++ addon |

这里的“最强”不是语言排行榜，而是：**可回放、可并行、可恢复、UI 不卡、边界能被工具检查。**

## 当前设计与执行入口（2026-11-25）

1. [核心重写](docs/13-world-engine-core-rewrite.md)：设计包与现有仓的映射、144 格粗判、R0–R18 批次、执行文档要改什么。
2. [执行规范 v2](docs/14-execution-spec-v2.md)：六个运行时对象、五条硬契约、批次门禁、D1/D2/D3 证据包。
3. [ADR-0004](docs/adr/ADR-0004-world-engine-core-rewrite.md)：核心重写的不可逆边界、被拒方案、重估信号。
4. [设计包原件](docs/design/world-engine-20261124/世界引擎-先看这个.md)：2026-11-24 的入口、交接、技术说明、执行规范、设计矩阵与卡片；只读参照。

以下“蓝图阅读顺序”保留为建仓期的历史入口，不再是当前执行顺序。

## 蓝图阅读顺序

1. [代码基线](docs/00-code-derived-baseline.md)：为什么重写，哪些资产保留语义而不复制结构。
2. [总体架构](docs/01-architecture.md)：进程、模块、数据写权限、时钟、AI 与存储。
3. [领域与运行时契约](docs/05-domain-runtime-contracts.md)：ID、单位、System、tick、proposal、快照、回放的实现语义。
4. [全功能能力矩阵](docs/06-feature-matrix.md)：所有代码入口的 CAP 编号、归属、批次与验收；§1.1 是已交付/部分交付的现状。
5. [目录规则](docs/02-directory-rules.md)：人与 agent 共用的目录、命名和依赖规则。
6. [Studio 与投影](docs/07-studio-ui-and-projection.md)：页面、查询、增量、缓存和 UI 验收。
7. [安全与能力](docs/08-security-capabilities.md)：不可信输入、工具授权、审批和审计。
8. [实施计划](docs/03-implementation-plan.md)：全功能分批路线与每批出口标准。
9. [契约与验证](docs/04-contracts-and-verification.md)：DTO、金样、回放、性能、故障注入和 CI。
10. [性能预算与传输](docs/10-performance-budgets-and-transport.md)：算力预算、快照/投影编码、确定性数学、Windows I/O。
11. [未决事项](docs/09-open-decisions.md)：默认值、最晚决策点和影响。
12. [未落地工作盘点](docs/11-open-work.md)：哪些做完了、哪些还没做、下一批能切成哪几个互不重叠的单元。
12. [ADR](docs/adr/)：难以回退的技术决定及退出条件。
13. [AGENTS.md](AGENTS.md)：开发 agent 的执行约束；人类贡献者同样适用。

具体的开发批次还必须使用 [contract 模板](jobs/_templates/contract.md) 和 [verification 模板](jobs/_templates/verification.md)。

## 根目录

```text
apps/        用户可运行的 Studio 桌面应用
crates/      Rust 领域、模拟、AI 模型客户端、Agent、存储与应用 API
packages/    自动生成的 TypeScript 契约
services/    独立的 Python 训练与评估工具（`services/training`，615 个 pytest 用例）
sidecars/    第三方进程的配置与监督，不放世界规则（llama-server 配置与监督）
tools/       开发自动化和开发 agent 工具
tests/       跨模块金样、回放、性能、故障注入、跨 crate 确定性基线与打包验证
jobs/        一个开发批次一个独立契约与验收记录
docs/        稳定架构、目录规则与 ADR
assets/      内容资产：名称库、文本模板、图标、地图底图、规则包（带 schema 与版本）
```

## 当前边界

**已经可以真跑的部分**

- Rust workspace（24 个成员）：`world-domain`（ID/tick/单位/信封/System 描述符/本地历）、`world-rng`（Philox4x32-10 + 键派生，188 条 Random123 KAT）、`world-math`（libm 包装与 Q20 量化）、`world-content`（内容包清单与原型/生物圈/命名的只读视图）、`world-gen`（L0–L6 世界生成，11 原型 × 6 层；宇宙 1..=64 系统 × 0..=12 行星的三层 LOD；易经卦象 → 配方）、`world-sim`（12 字段 `WorldState`（9 基础段 + `material` + `rules` + `world_ruleset`）、固定 tick、**47 个出货系统**（id 1–39 与 43–50；id 40–42 从未分配，权威清单是 `crates/world-sim/src/systems/mod.rs` 的 `ALL_META`）、另有 `agentfield` 纯逻辑层（不注册为系统）、注册表与 **887 条**预期冲突（`crates/world-sim/tests/registry_validation.rs` 把它们逐条钉死；523 是 JOB-0118 之前的历史值）、applier、`WorldSession` 状态机、存档与回放、经济市场、派系/文明/科技、认知与编年摘要）、`world-store`（快照容器、SQLite 存档索引、目录布局）、`fate-engine`（八字/紫微/易经掷卦/变卦梅花、玄幻层纯逻辑：境界阶梯、因果账本、占卜规范编码、天谴冷却、append-only 编年史，零 IO 零依赖）、`model-client`（llama OpenAI 兼容 + Anthropic Messages 两个 adapter、sidecar 监督）、`world-ai`（同步确定性提案整形，零 IO）、`agent-runtime`（会话/工具/ACL/预算/审批/trace/规划/技能/记忆/网络策略/能力审计/插件清单/MCP 策略）、`mcp-client`（stdio MCP 客户端：环境白名单、三超时、崩溃即死、零新外部依赖）、`process-guard`（Windows Job Object，全仓唯一允许 `unsafe` 的 crate）、`app-api`（用例、存档目录索引、会话持有、投影与 AI 与导出导入）。
- 开发工具：`contracts-gen`（Rust DTO → TS 契约，18 个冻结导出类型）、`boundary-check`（依赖方向、确定性 IO 红线 423 文件 0 命中、内容包校验、UI 不得写世界状态）、`new-system`（系统骨架生成）、`worldctl`（无头 CLI：`new/tick/info/save/replay/query`，外加可复现的 `census` 人口对照与四臂消融）、`model-probe`（P50/P95 与 P5 布尔基准）。
- 跨 crate 基线：`tests/kernel-vectors`（50 条内核向量 / 4086 B）、`tests/world-golden`（33 个世界 × 7 条 = 234 条 `WorldOutput` 金样）、`tests/performance`（C1 基线记录器）、`tests/fault-injection`（三处崩溃窗口真杀进程）、`tests/model`（真实模型端到端）、`tests/release`（跨进程导出导入 round-trip）、`tests/packaging`（真实 NSIS 安装包、升级回滚、干净机首启）。
- Tauri 2 宿主 + React/TS 前端：真实窗口、**四十二条已注册 IPC**（下表只列 JOB-0052/0053 当时接通调用点的十八条历史子集，全量清单以 `apps/studio/src-tauri/src/lib.rs` 的 `generate_handler!` 为权威）（`get_app_info` / `list_worlds` / `projection_query` / `narrative_query` / `universe_map` / `ai_status` / `set_ai_enabled` / `export_world` / `import_world` / `export_fate_chart` / `create_character_card` / `get_character_card` / `list_character_cards` / `export_character_card` / `import_character_card` / `export_world_card` / `export_diagnostics` / `diagnostics_report`）、世界页四面板五态、世界选择器、星图页（游标分页）、AI 副面板（五态 + 降级横幅）、叙事面板（标注「模型嗓音（旁路存储），不是世界状态」）；TypeScript 契约由 Rust 生成并由 `just check-generated` 防止手改；例外是叙事/卡片/诊断三个面板的接线类型（`apps/studio/src/{narrative,cards,diagnostics}/`）为手写 + 运行时严格解析——`packages/contracts` 的生成管线没有覆盖它们，这是已知偏差，不是「全部生成」。
- 门禁命令：`just verify`（工具链、生成物、依赖边界、内容包、内核向量、世界金样、fmt/clippy、**ruff（Python 侧 E4/E7/E9/F）**、全部单测）、`just test-e2e`（真实窗口 smoke，含二进制新鲜度门禁）、`just test-replay`（会话持久化 + worldctl 金样）、`just test-fault-injection`（三窗口杀进程）、`just test-population`（**六条**人口臂对基线，见 `tests/population/src/lib.rs` 的 `ARMS`：`trade_off`/`trade_on`/`movement_on`/`world_live`/`forage_only`（JOB-0054 的第五臂）/`nature_live`（第六臂），漂移要有带理由的容差，旧两臂的 `state_hash` 逐位不变）、`tests/packaging/*`（安装包与本地 CI 等价）、`just test-python`（**659** 个训练侧测试，必须从 `services/training` 内跑——从仓库根跑会 13 个 import 全部失败）、`just lint-python`（只跑 Python 静态检查；规则集**故意收窄**到抓正确性错误的那四组，理由见 `docs/04` §9.1）。
- 构建体积（JOB-0056）：`[profile.dev]`/`[profile.test]` 设 `debug = 1`（保留 panic 的 `file:line`，丢掉每份 `.pdb` 平均 34 MB 的类型/变量信息）与 `incremental = false`，`target-main` **61.95 → 2.9 GB**；`release` profile 未动，JOB-0049 的逐字节可复现不受影响。`.tmp/` 是可丢弃的构建与取证目录，删掉只损失重建时间。

**已收口的批次**

JOB-0000 蓝图 / 0000A readiness / 0000B 文档补口 / 0001 workspace / 0001A 打包 / 0002 确定性内核 / 0003 世界与宇宙生成 / 0004 首个模拟垂直切片 / 0005 模型 sidecar 与 AI 闭环 / 0006 宇宙与星图 / 0008 社会与文明 / 0009 心智与叙事。

**部分交付**：0007 自然与经济（第一批切片）、0010 命理域（两批）、0011 Agent Runtime（两批骨架）、0012 训练与模型管理（两批）、0013 全量验收（切片 A 导入导出 + 切片 B 诊断 + 切片 C 打包升级回滚，三条都有门禁，但诊断没有 UI 与 host 接线）。

**2026-11-17 追加的十二个 job（判定全部为部分交付，各有一节写清缺口）**：0014 跨区贸易（`trade_system` id 17）、0015 Windows Job Object（`process-guard`）、0016 模型文件校验、0017 人口基线门禁（`just test-population`，JOB-0029 已扩到四臂）、0018 自然层（id 18/19，7 条 CAP）、0019 默认配置性能（三处 O(beings²)）、0020 命盘导出（CAP-097）、0021 角色卡与世界卡（CAP-079）、0022 MCP 客户端（CAP-103）、0023 人口承载上限、0024 模型下载与续传（CAP-111）、0025 叙事读路径（CAP-076 读侧）、0033 Agent 层第三批（CAP-078 编年/群聊/Copilot 与 CAP-118 满意度，纯逻辑侧）、0034 训练数据采集（CAP-080 训练服务侧：脱敏与 provenance）、0030 诊断包与面板（CAP-114/115：`.wcdiag` 导出、`diagnostics.enabled` 开关、六条真实 `record()` 埋点、两条 IPC），以及 2026-11-17 晚些落地的 0029 人口门禁四臂（`just test-population` 现在跑 `movement_on`/`world_live`，并证明 census 注册表不含 18/19/20/21）、0031 剧本/场景编辑（CAP-091 的纯逻辑侧，`agent-runtime::scene`）、0036 社会层第三批（CAP-061/063/064 的纯逻辑侧：`world-sim` 系统扩到 27 个，宗教/习俗/体育全部落在事实日志里，`SchemaVersion` 仍 5）、0037 审批请求队列（`agent-runtime::approval_queue`，四态终态机 + 只追加审计）、0038 训练编排层（CAP-112 服务侧：`plan-export`/`progress`/`run-state`/`eval-audit`）、0039 Agent 运行时接线（`app-api` 依赖 `agent-runtime` 并只暴露窄接口 `ApprovalService`；「队列授权 ≠ 放行」是结构性保证）、0041 政治层（CAP-065 官僚科举 / CAP-066 外交使节 / CAP-067 王朝天命：`world-sim` 系统扩到 **30 个**、冲突集 **288**、`SchemaVersion` 仍 5、十六种事实 kind，全部落在 `Narrative` 事实日志里）、0042 军事层（CAP-068 战争/战役/围攻/军衔：系统扩到 **32 个**、冲突集 **352**、五种定长事实、`war_system` 是本仓唯一写两个 lens 的系统、7/7 变异真红）、0043 探索层（CAP-069 探险/任务/航海/星际：系统扩到 **34 个**、冲突集 **422**、八种定长事实、`artifact_id` 纯函数替代不可复现的 `generateId()`、6/6 变异真红）、0044 舞台层（CAP-024 氛围/心境/困境/命运锚点：系统扩到 **36 个**、冲突集 **483**、`Narrative.anchors` 的第一个写入者 `Mutation::TakeAnchor`、9/9 变异真红）、0045 工业层（CAP-046 蒸汽机械：系统扩到 **37 个**、冲突集 **523**、四种定长事实、**没有新增任何 mutation**、9/9 变异真红）、0046 Agent 场（CAP-058：**纯逻辑模块不注册系统**，15 个旧意图有损投影到内核 5 个、9/9 变异真红）、0047 跨区贸易冷区盲点（CAP-044 首要缺口：需求侧读人不读账本，`trade_on` 759 → **874**、`world_live` 859 → **962**、冷区死亡 −39.2%、8/8 变异真红）。

逐条证据与未验证项在各 `jobs/<id>/verification.md`，不要只看本段。

**尚未实现**

明显的功能缺口（每条都在对应 `verification.md` 的「未验证与风险」或 `docs/06` §1.1 里点名）：

- **95 条注册能力里 2 条一条代码都没动**：CAP-096（图像/TTS 生成，需要密钥与网络，验收条件「密钥安全、超时/失败、资产路径、离线提示」在纯内核里无从取证）与 CAP-117（通知/邮件通道，**需求本身未确认**，登记在 OPEN-DECISIONS 里）。注：CAP-024 已由 JOB-0044 落下事实层与纯逻辑侧、CAP-046 已由 JOB-0045 落下事实层与纯逻辑侧、CAP-058 已由 JOB-0046 落下纯逻辑侧、CAP-069 已由 JOB-0043 落下事实层与纯逻辑侧（与 CAP-065/066/067 由 JOB-0041 落下、CAP-068 由 JOB-0042 落下同一形态）。注：社会层第二批（CAP-053/055/060）与玄幻层三条（CAP-070/071/072）已由 JOB-0032/0035 落下纯逻辑切片，社会层第三批（CAP-061/063/064）由 JOB-0036 落下纯逻辑切片；CAP-052/054、CAP-090/092/100、CAP-091、CAP-078/118、CAP-080 分别由 JOB-0026/0028/0031/0033/0034 落下第一批切片；CAP-107/119 由 JOB-0037 落下审批队列这一侧、由 JOB-0039 接进产品路径（`app-api` 自此真的依赖 `agent-runtime`），CAP-112 由 JOB-0038 落下训练服务侧。
- **跨区贸易**（CAP-044）**的首要缺口已由 JOB-0047 修掉**：需求侧改为读**人**而不是账本——有活人的地点都是需求点，缺的账本按空账本算，**供给仍只读市场**（没被收上来的粮食运不走）。病根是定义域缺口而非概率：`ice_cap` 的 `CLIMATE_YIELD_BP[13]=0` 使它永远没有收成 ⇒ 永远不建市场 ⇒ **在定义域上**从不可能是目的地，旧基线里两臂的 ice_cap 死亡因此完全相同（72+72=144）。改后四臂重测：`trade_off` **逐字节不变**，`trade_on` 759 → **874**、`world_live` 859 → **962**；冷区合计死亡 309 → **188**（−39.2%），ice_cap 144 → **29**。**仍未做的三条**：`hops` 是 region 序号差的伪度量不是图论路网、货币通胀未建模、120 g/路线/拍 未标定（运力探针证明它不是当前瓶颈：调大反而略差）。
- **模型在线叙事**（CAP-075/076/077）：离线决策与编年摘要、散文**落盘**与**读路径**（第 15 条 IPC + Studio 面板）都已通，但模型提案进认知循环、**律法提案**、`NarrativeLayer` 图层、旁路的保留/清理策略与导出全无；页面没在真 Tauri 应用里点过。
- **诊断与指标**（CAP-114/115）库已交付，但**没有 `.wcdiag` 导出、没有开关、没有 host 接线、没有面板**，8 个计数器只有 name+value 无延迟直方图，生产路径没有 `record()` 调用点。
- **有库无 UI**：命盘导出（CAP-097）、角色卡与世界卡（CAP-079）、模型下载（CAP-111）、MCP（CAP-103）、审批队列（CAP-107/119，JOB-0039 已接进 `app-api` 但**宿主没有命令、前端没有面板**）都只有 Rust 侧接口；卡片还缺编辑/删除/资源引用（补要升 `CARD_SCHEMA_VERSION`→2）与批量导出。
- **政治层三条只有事实与纯逻辑**（CAP-065/066/067，JOB-0041）：`world-sim` 的 `politics` 四个模块只往 `Narrative` 事件日志写十六种结构化事实（`politics.appointment`/`exam`/`review`/`removal`/`corruption`/`factionalism`/`dynasty_ascended`/`dynasty_turn`/`mandate`/`dynasty_extinct`/`successor`/`civil_war` 与 `diplomacy.envoy_sent`/`envoy_result`/`marriage`/`treasury`），官职、天命、关系全是从事实折叠出来的派生量（没有强类型字段，因此 `SchemaVersion` 仍 5、金样未动）。缺口：**没有 UI、没有 app-api 命令、没有投影**，所以 Studio 里一分钱看不到；**未接 `world-ai`**（旧引擎的「AI 复核」在本地裁决里缺席）；外交的 `diplomacy.marriage`/`diplomacy.treaty` **至今零观测**（要 `FRIENDLY=40`/`ALLIANCE=60` 的累积信任，2,700 tick 不够）；旧引擎的四阶段门槛与九品十八阶是**重构**不是逐条对齐。
- **政治层抓到两个真缺陷，值得记住**（`jobs/JOB-0041-politics-layer/verification.md` §5.2）：①`DynastyLedger::mandate_of` 在没有 mandate 事实时返回 `MANDATE_MIN`，而 `should_fall` 的第一分支就是「天命 == 最小 ⇒ 天命耗尽」，于是**每座新王朝登基次日必亡**（先前记的「王朝更替 3 次」实为同一座房子死了三次），修法是登基时写一条天命存底（`MANDATE_FOUNDING = 3 × 月增长`）；②外交「一年一次」的窗口把当季当天当刻度，于是每次季节起点都是新窗口、同一对派系一年被派四次，修法是把 `(day, year_start_day, days_per_year)` 打包成 `YearWindow` 从年初算起。**45 条单元测试全绿、6 条单元变异全杀都没抓到这两个**——它们只在 `tests/politics.rs` 的 7 条集成测试（真 `default_registry` + `advance_once`）里暴露。单元测试证明算得对，集成测试证明接得对。
**agent 场是纯逻辑模块，不是系统**（CAP-058，JOB-0046）：`world-sim` 的 `agentfield` 三个模块没有 `System` 实现、没有 `META`、没有 `SystemId`，**不注册**——它不增加系统数、也不进冲突集。它存在的理由只有一条，也就是 CAP-058 的验收本身：**主体的自由在「对什么、做什么」上，不在「能做哪些动作」上**。旧 `agentModel.ts` 有 15 个 `IntentKey`，内核的 `BeingIntent` 只有 5 个，所以 `derive_intent(tags, op)` 是一次**有损投影**（`Idle←1 / Rest←3 / Forage←4 / Socialize←5 / Move←2`），每一个被吸收的区别都能用 `lost_intent` 反查回来。**旧引擎的两个兜底被明确拒绝**：无路可走时返回 `None` 而不是伪造 `{self, hold, afford: 0.5}`；以及**没有 rng**——旧 `chooseAction` 每次打分都加 `noise(rng, ...)`，本层同输入必得同输出。**缺口**：没有任何消费者（13 条集成测试是唯一调用方）、没有从世界推导 `Drives`/`Caps` 的构造函数、没有与 `cognition::decide_intent_with` 的对照也没规定谁优先、没有 UI、没有旧引擎等价性。
**工业层只有事实与纯逻辑，而且旧引擎承诺的三个事件从未发出**（CAP-046，JOB-0045）：`world-sim` 的 `industry` 四个模块只往 `Narrative` 事件日志写四种定长事实（`industry.workshop_founded` 46 B / `workshop_expanded` 29 B / `invention` 32 B / `power_upgrade` 5 B），**没有新增任何 `Mutation` 变体**，所以 `writes` 只有 `Narrative`——`industry_writes_nothing_but_facts` 逐段比对 `physical`/`society`/`economy`/`civilization` 的前后快照来钉住这一点。**两道闸门是本批的核心**：科技门槛读既有梯子的 `TechNode::SteamPower`，资源门槛要求 location 同时有 20 g 余粮与 3 个活人——旧 `SteamMachineryEngine` **一道门都没有**，建坊只看 50% 骰子、扩坊只看 10%。**取证发现**：该引擎文件头注释承诺 emit `steam.invention` / `steam.workshop_expanded` / `steam.power_upgrade`，但全文**没有任何 `emit` 调用**，产出全走 `recordNarrative()`——照注释订阅必得死订阅（同类事故已两次：`construction.city_built`、`tech.breakthrough`）。**缺口**：无界面/无投影/无 app-api 路由；未接 `world-ai`；**发明不改变任何产量**（`efficiency_bp` 是装饰值）；建坊不花粮食（门槛不是支付）；单 seed、无 fuzz、无跨平台。
**舞台层只有事实与纯逻辑，且它是 `Narrative.anchors` 的第一个写入者**（CAP-024，JOB-0044）：`world-sim` 的 `stage` 四个模块只往 `Narrative` 事件日志写三种定长事实（`stage.ambiance` 12 B / `fate.anchor_due` 30 B / `fate.anchor_resolved`·`missed` 各 21 B）；新增 `Mutation::TakeAnchor`（变体 24）让 `Narrative.anchors` 从「有字段没人写」变成「有生产者、有消费者」（`anchor_for` 在饥饿/困倦判定之前读，所以锚点能压过本能），冲突集因此 422 → 483。**四个真缺陷都是这一批抓到的**：年选锚漏日闸门（`day_of_year == 0` 覆盖 24 个 tick，20 人世界发 20 个锚）、`TakeAnchor { tick: now }` 写进当 tick 已无人再读的槽位（`DecideLocal` 在 `ResolveDomains` 之前跑完）、`fate.anchor_due` 挂 region 而非 being、只查 `resolved || missed` 会让因果早到就把三年后的事提前兑现。**缺口**：无界面/无投影/无 app-api 路由，氛围、心境、锚点一条都看不见；未接 `world-ai`（困境选项生成与散文都在链路外）；无旧引擎逐字节等价性；皮肤名（猩红/幽蓝/暖金）不进内核；单 seed、无 fuzz、无跨平台。
- **军事层只有事实与纯逻辑，而且丢掉三件旧引擎有的东西**（CAP-068，JOB-0042）：`world-sim` 的 `military` 四个模块只往 `Narrative` 事件日志写五种定长事实（`military.war` 37 B / `battle` 48 B / `peace` 38 B / `rank` 22 B / `being.died` 12 B）；`war_system`(31) 真的把 being 翻成 dead，所以它是本仓**唯一写两个 lens 的系统**，冲突集因此 288 → 352。旧引擎有而这里没有的三件：①`TroopType` 与 `COUNTER_BONUS=1.5`（`WorldState` 没有兵种字段）；②`controlledByFaction` 的领地易主（`Location` 没有 owner 字段，故 `TERRITORY_CHANGE_PROB=0.3` 无处可写）；③`loc.population` 的战损百分比（改为杀具名 being，因为 `Location` 没有人口字段）。军备也只是 `civilization.discovered.len()` 夹到 5，没有独立的铸炮/造船路径。没有 UI、没有投影、没有 `app-api` 路径。
- **CAP-097 的字段缺口**：`五行局` 在 `fate-engine::ziwei` 里算完即弃、`命宫` 只有宫位索引没有支序，两者都**没进 `FateChart`**，所以导出的命盘拿不到它们。
- **CAP-111 的接线缺口**：`fetch`/`decide_update` 已实现且对真实 532 MiB 模型取证，但**零生产调用点**，没有更新服务器、没有进度 UI。
- **CAP-103 的边界**：`mcp-client` 只支持 stdio、只对手测的真实第三方 server 取证（`#[ignore]`）、无 HTTP/SSE、无 resources/sampling/roots/elicitation、无多 server 并发；**不对恶意 server 做 sandbox 是明确非目标**。
- **社会层三条是 facts-only 近似**（CAP-053/055/060）：`world-sim` 的 `life`/`underworld`/`culture` 只往 `Narrative` 事实日志写可从既有状态重新推出的事实，`writes` 里没有 `Society`/`Physical`，所以 `SchemaVersion` 仍是 5、金样未动；代价是教育等级、创伤集合、自由状态都是派生量而非强类型字段。**没有 `age`/`health`/`mood` 字段**：教育门槛用能量 ≥ 2000 bp 代理、健康用 `energy/100` 代理、心情用「有未愈创伤或 energy < 3000」代理（旧引擎按 16..25 岁判教育）；墓地子地点、继承争夺、弟子传承、era 加成、`calendar.festivals` 配置节日、城市规模阈值升级均未移植。
- **玄幻层只有纯逻辑**（CAP-070/071/072）：`fate-engine::mystic` 的六模块（境界阶梯/因果账本/占卜/天谴/编年史）零 IO 零时钟、无 serde 派生，`world-sim` 里**没有** karma/realm/cultivation 类型，所以 tick 调度、状态布局、UI、持久化全无；突破概率（旧 0.3 + 修正）、武术/医药炼丹的独立规则表、旧 8 条预言文案、星象历法都未移植。
- **CAP-074 的剩余部分**：变卦与梅花易数已交付（`change.rs`/`meihua.rs`，88 passed），但朱熹变占法的断辞选取（需爻辞文本，内容包里没有）、Q6 超立方体纪元演化、共振乘数未移植，卦象仍未接进上层 `generate` 生产路径；`low_fantasy` 与 `custom` 两个原型经易经**不可达**（旧算法的真实形态，不是 bug）。
- **人口模型仍有一侧不受约束**：座位只约束**出生**，生存侧（每人 1 g/6 tick 与 5 g/拍的消耗）不看该点人数；`ice_cap` 仍死 146 人。人口门禁现在是**六臂**（`tests/population/src/lib.rs` 的 `ARMS`：`trade_off`/`trade_on`/`movement_on`/`world_live`/`forage_only`/`nature_live`），**已经盖到 JOB-0023 改动的 movement 路径**（JOB-0029 扩到四臂，JOB-0054 与自然层再各加一臂）；剩下的缺口是生存侧仍不受座位约束。
- **物化桥收口**：「新建世界」仍只在 `worldctl` 里，宿主侧没有对应命令。

**纪律**

- 不把蓝图里的性能目标写成已经实测的结果：`docs/10` 的预算是目标值。已实测的是快照容器体积、内核微基准（Philox 7.5 ns/op）与 C1 的 1,000 being × 1,000 tick 基线，且后者有一条重要限定——那时的出货系统下人口从 1000 衰到 88（首死 tick 234），所以那组延迟不是“1,000 个活跃 being 的稳态成本”。该问题后来被三轮修复推到 **859 alive / 6 births / 147 deaths**（全开、1,000 tick，JOB-0023 后我复跑；`state_hash df44b123…6b5e354`），最大聚居点从 99.96% 降到 **11.5%**；那 147 例死亡里有 146 例在 `ice_cap`，就是「无市场的地点贸易到不了」这一条。**JOB-0047 修掉它之后同一臂是 962 alive / 9 births / 47 deaths**（`state_hash eb099949…614f05`），ice_cap 死亡 146 → 25（`movement_on` 臂 9+15，`trade_on` 臂 14+15）。据 JOB-0023 数字作出的任何结论，都要按 JOB-0047 重读。见 `jobs/JOB-0004-simulation-slice/verification.md` §8、`jobs/JOB-0008-society-and-civilization/verification.md` §3.1、`jobs/JOB-0023-population-carrying-capacity/verification.md` §10、`jobs/JOB-0047-trade-demand-sites/verification.md` §3。
- **2026-11-17 的性能重测（JOB-0019）**：`census` 在 19 系统时代的真实成本是 release 下 **2.4 ms/tick**（1,000 being × 1,000 tick、`--movement off --forage off`）与 **4.1 ms/tick**（全开），对应 2.35 s 与 4.10 s 端到端。修前全开臂在 debug 下 >12 分钟跑不完，修后同一命令 1000 tick 用时 27.6 s（我复跑，`state_hash cab8487b…a649cf3d` 与修前逐位相同）。这次修的是三处真实的 O(beings²)：`movement_system::busiest_location` 被放进每个 being 的循环（14,000 次比较 × 每个 Socialize 的 being，实测 41.0 ms/次调用）、`cognition::alive_count_at`/`neighbours_alive` 每个 being 各扫一遍全部活体、`applier::plan` 的重复写检测用 `Vec::contains`（O(k²)）。修后 `MovementSystem` 占比 70.5% → 3.6%，四个 canonical 臂的 `state_hash` 逐位不变。**但注意 profile**：根 `Cargo.toml` **没有** `[profile.dev]`，所以 `cargo run -q` 是 opt-level 0；`tests/population` 那个独立 workspace 才设了 `opt-level = 2`。拿 debug 的 census 数字与 JOB-0004/0014 的 release 数字相减会得出假的“回归”——我犯过这个错并已撤回。**仍未测**：自然层 18/19 的性能（`census` 的 registry 不含它们）、稳态人口下的 C1、规模扩展曲线。见 `jobs/JOB-0019-default-config-performance/verification.md`。
- 不在 `apps/studio/src` 写世界规则，不让 React/Zustand 成为世界数据库。
- 不在同步 tick 中调用 LLM、文件系统、SQLite 或网络。
- 不为了“全功能”一次性开一个大爆炸批次；所有能力按实施计划逐项收口。
- 本仓库没有 git remote，GitHub Actions 工作流从未真实执行过。**发布件现在可复现**（JOB-0049），便携包数据目录也可取证（JOB-0050）：`just test-reproducible` 断言**哈希相等**——两轮重链的 `studio-host.exe`（`/Brepro` 去掉 COFF 时间戳与由它派生的 PDB GUID）与两轮归一化 mtime 的 makensis 安装包逐字节相同；leg 3 用「同字节换 mtime 必须变」证明安装包那条腿不是空转。但 `tauri build` 自己留在 bundle 目录的那份**不可复现**（bundler 把刚链接的 exe 直接交给 makensis，mtime 是「此刻」），发布件必须用 `-Emit` 产出。
- 跨平台确定性（Linux/macOS 与 Windows 同 hash）**至今没有取证**：本机没有 WSL 发行版、没有 docker。

**`Narrative::events` 有了按 kind 分级的保留策略**（JOB-0048）：`Derived`（只有 `being.contact` 与 `narrative.tick_digest`——内核能重算或只对自己 tick 有意义）保留 newest 1,000 条，**其他一切（含任何未分类的 kind）永不丢弃**。默认 `Durable` 是「保留策略」与「数据丢失 bug」的分界线。裁剪在 `session::advance` 末尾而不在 tick 里——tick 内读者必须看得见它这一 tick 的全部事件，这正是「丢掉昨天的接触是安全的」的前提。实测 10,000 tick 的日志 58,900 条 / 5.66 MB，两条 kind 占 71%；由于 census 走 `advance_once` 不经 session，**人口基线逐字节未变**。
JOB-0063（成长日志）过了：训练侧那张成长档案表第一次有了真写入方。`app-api::growth` 从世界的 `narrative.sqlite` 投影出 `worlds/<wid>/growth/journal.jsonl` 与 `names.json`，散文逐字进 `assistant`，非 being 主体只计数不写；宿主第 27 条命令 `growth_export`。取证是跨语言的：Rust 写出的真实档案交给 Python 侧 `growth-export` 得 3 样本、`growth-verify` 七项检查全 true、两侧 `dataset_hash` 逐字相同。变异 5/5 KILLED（第一轮 3/5：一条因为驱动只跑了一个测试 target，一条因为**根本没人钉排序**）。仍在的缺口：没有 `reflection` 生产者、`quality` 是常量 `0.5`、无 UI 入口、日志随叙述库无界增长。

**JOB-0064（G1 世界格点与贸易路网）** 把 `hops_between` 从「region 序号差」换成「世界格点曼哈顿距离」：每个气候带在生成期拿到确定性格点 `(纬度带序号, 离海列)`（**不取随机点**），`Region` 带上 `x`/`y`，`1 + clamp(距离, 1, MAX_EXTRA_HOPS)`。代价全部付清：`CURRENT_GENERATOR_VERSION` 1→2、`SchemaVersion` 5→6、`SUPPORTED_SCHEMA_VERSIONS = &[6]`、33 世界金样与 44 kernel 向量重生成、61 处 `Region` 字面量补点、五臂重钉。**归因是双因子对照做出来的，不是「改完测试绿了」**：只加坐标、保留旧序号度量时五臂计数器**逐项不变**（706/874/865/962/907，`trade_off` 连一个数都没动），只换度量才动（trade_on 874→873、movement_on 865→856 且死亡 181→187、world_live 962→961、forage_only 907→906）；跨 seed 1–6，两个 seed 存活不变、三个 ±1~2、seed 4 多活 4 人。**`docs/11` §7.2 先写下的判据未达成，按规则记成失败**：seed 1–6 上没有一个地点「从无粮变成有粮」，因为两种度量都被 `MAX_EXTRA_HOPS` 封顶，「能不能送到」从来不是路网决定的、被决定的只是成本 —— 判据的前提是我写错了。CAP-044 仍判 partial：农业才是人口瓶颈，运力 120 g 的标定也是旧度量下做的。

**科技阶梯现在只有一个声明（JOB-0065）**：`world-sim::society::TechNode` 与
`world-gen::layers::civilization::TechId` 曾是同一份阶梯的两个副本，八个 rung 的拼写
**全不一致**（`"Fire"` 对 `"fire"`）。收成 `world-domain::tech::TechNode` 一个类型、
两侧各一句 `pub use`、零转换函数——依赖边没增加，金样字节没移动。
顺带更正两处文档谎话：旧契约描述的 `as_str()` 对照代码从未存在过。

**审批队列与成长日志有了面板（JOB-0067）**：三条审批命令与 `growth_export` 此前后端写完、前端零调用。现在审批队列是独立页面（它不接 `world_id`，行存在 `<data_dir>/agent/agent.sqlite`，比任何存档活得长，没有选中世界时也必须可达），成长导出在世界面板内。两条最容易被 UI 抹平的语义各有会在被抹平时变红的测试：「入队 ≠ 放行」与「队列是空的 ≠ 读不出来」。studio 36 文件 / 485 测试。

**JOB-0066 把「世界会自己挤成一团」这件事修掉了**：开启自然层后的人口臂里，1,929 个活人中有
1,715 个（88.9%）挤在同一个 `ice_cap site 1`，而那里的粮食末态只剩 599 g。根因不是粮食守恒
（`resource_system` 一直在按人按克借记），而是三条移动路径只看「有没有粮」不看「有没有座位」：
`Forage`/`Move` 完全不查容量、自然层迁徙取「第一个有粮邻居的第一个地点」并每 tick 灌满。修完最大
站点占比 **88.9% → 8.99%**，`world_live` 的存活 961 → 901、死亡 46 → 106，其余四臂逐字段未变，
`baseline.json` 一条 band 都没动。第三条（`Forage` 在没有库存的空地上也能缓解饥饿）**尚未修**，
它需要一条政策：真实采集要么借记 `Ecology::biomass`，要么按地点余粮打折。自然层因此仍不进默认注册表
（G4 待这一条定案），G5 阶段门槛标定排在它之后。

**JOB-0068 关掉了「在空地上也能采到食物」**：`Forage` 原本无条件把饥饿降 20 bp，而地点粮仓
是另一套账（`resource_system` 每 6 tick 每人借记 1 g）。现在采集只在 `has_food` 为真时缓解饥饿，
空地上按 `Idle` 的 `+50` 涨饥饿、但仍付同样的能量。刻意**不**让 `needs_system` 去写 `Physical`
lens——谁拿走那一克仍是 `resource_system` 的账，否则冲突集要为一件已经定过的事重排。实测五条人口
臂与 `--nature on` 臂**逐字段未变**（含 `state_hash`），`baseline.json` 一个字节没动：白吃在模型里
是真的，在这几个配置里是惰性的，因为 JOB-0066 之后觅食者本来就站在有粮的地上。这条是注册自然层
（G4）前的最后一个前置。

- **JOB-0069 把自然层真正注册进测量路径**（G4）。此前 `crates/app-api` 开世界用的是
  `world_sim::default_registry()`（含 `NatureWorldSystem` 18 / `NatureLifeSystem` 19），而人口
  harness 手写了一个 17 系统的注册表 —— 所以 0008/0014/0017 以来的**每一个人口数字都是在没人
  玩的世界上测出来的**。现在 `default_registry_where(keep)` 让生产与测量共用一个构造函数，
  census 用 `ABSENT_SYSTEM_IDS`（16 个 id）减法派生，`--nature on` 成为默认，`all` 也不再是
  不可达的死代码。五条历史臂**保持 `CensusOnly`**（哈希与旧基线逐位相同），新增第六臂
  `nature_live` 钉住真正发布的注册表：**alive 1004 / births 4 / deaths 0**。
  那个 0 是结论不是遗漏：`nature_world_system.rs:251-265` 会把每个地点的粮食抬到
  `target_stock(...)` 的**下限**（注释自称 "a floor, not an assignment"，而它确实只升不降），
  配上 `resource_system` 每 6 tick 每人 1 g + 400 bp 缓解，于是没有任何地点会空，饥饿到不了
  死亡阈值。自然层下四个开关只值 0.3%（JOB-0014 的 +53 变 +3），**这就是为什么我没有把五条臂
  整体重钉**：那样 band 再宽也抓不到设计变更，只会得到一条永远不会红的人口门禁。这条免费
  午餐已记为 G5 的前置债。
- **JOB-0070 补了两处 studio 缺口**：角色卡批量导出（顺序执行、每张独立目录 —— 因为宿主
  `export_character_card` 拒绝覆盖同名目录，一个共享目标位置第二张就撞）与叙事面板的诚实层
  （读被截断 / 记录被改过 / 库读不出来 / 世界确实没写，是四件不同的事，屏幕上都写数字）。
  命盘导入控件**诚实禁用**：Rust 侧没有 `import_fate_chart`，而命盘是从世界状态派生的
  （`crates/app-api/src/export/fate.rs:513`），重新导出就能复现同样的字节。
  studio 36 文件 / 485 测试 → **38 / 511**。

**JOB-0071 给两个「免费午餐」定了价**——在此之前，发布了自然层的世界**根本饿不死人**（`nature_live` 跑 1,000 tick，死亡 **0**）。两处病灶：①`NatureWorldSystem` 每 tick 把`Location.food_stock` 抬到 `resource_sync::target_stock(...)`，把「这片地能养多少」当成**下限**而不是上限，于是 `Location::regen_per_tick`（唯一的增长通道，唯一读者是 `resource_system`）永远轮不到生效；②`REST_HUNGER_RELIEF` 恰好等于 `HUNGER_PER_TICK`（都是 50 bp），休息时饥饿持平而能量 +100，配合 `decide_intent` 的 2,000 bp 阈值构成一个永不进食的 Forage/Rest 循环。改法是让上限真的是上限（生态只能压低存量，增长归 `resource_system`），并让休息只回能量（`REST_HUNGER_RELIEF = 0`）。实测：`nature_live` **1004/4/0 → 982/3/21**，其余五臂死亡 +11~+22（两处改动都在它们注册的系统里），贸易消融仍然成立（关 695 alive / 323 dead，开 863 / 208）；六臂全部重钉、**一条 band 都没放宽**，两个变异都被「写在旧行为上必红」的测试杀掉。这也让 G5 第一次有意义：只有会饿死的世界，人口门槛才是个门槛。

**JOB-0072 把文明阶段门槛按实测定标了。** 旧阶梯 `50 / 500 / 5000 / 50000` 从 JOB-0008 起就没被测量过——它是照真实历史形状写下来的，而这个仓库生成的世界最多装 767 人。实测 16 个世界（11 个 archetype 各 seed 1，加 `realistic_earth` seed 1–6，各 3,000 tick，**当时**生产 37 系统——今天出货 47 个）后：`State 5,000` 差 8 倍、`Empire 50,000` 差 65 倍，**16 个世界一次都没到达**；`Tribe 50` 已经淘汰 4 个小行星（座位 14–38），它们永远停在 `band`。

新阶梯是 `50 / 200 / 400 / 650`。`realistic_earth` seed 3 在 day 34 登上 `empire`（那一刻人口恰好 650），seed 1 停在 `state`（621 人）——顶阶既可达又稀有（4/16 个世界）。两条闸门各有盲区：单测挡住「超过世界容量」，`tests/population/tests/stages.rs` 的 16 世界峰值表挡住「被挪到没人到得了的地方」；变异 4/4 被杀，其中「顶阶 700」只有那张表抓得住。六臂人口基线这次是**纯哈希迁移**（计数器逐字段核对未变），没有一条 band 被放宽。

这些数字与世界规模绑定，不是历史常数：若生成器将来给出上百 location 的世界，必须重新推导而不是继承（已写进常量 doc 与 `docs/11` §3.6）。

**JOB-0073——durable 事件不再删除，改成归档**（2026-11-21，判定 completed）

`Narrative::events` 的 durable 部分本来没有上限：`retention::prune` 只丢两个 `Derived` kind，其余一条不丢，日志随 tick 线性增长（JOB-0048 记录过 10,000 tick 约 5.66 MB）。政策写在 `docs/09` OPEN-25——**不给 durable 设一个无证据的丢弃上限，改成有边界的归档**，这一批把它实现了：

- `retention::plan_archive` 是**纯函数**：挑出「第 overflow 个 durable 事件」为止的前缀、算出新的 blake3 链摘要、返回要搬走的记录；不碰 IO、不改状态。
- 调用方（`WorldSession::save`，唯一在持久化前的位置）先写 `<worlds>/<wid>/narrative-archive.bin`，拿文件返回的摘要与计划摘要比对，**然后**才 `commit_archive` 移走前缀、推进 `archived_through` 与 `archive_digest`。顺序反过来会得到一个「声称文件里不存在摘要」的世界，而那条路不可恢复。
- `replay` 用 `world_store::archive::verify` 从零重算整条链并核对水位，**没有降级为跳过校验的分支**。`verify` 不假设序号连续——derived 本来就被裁掉，序号天然有洞。
- `SchemaVersion` 6→7（`Narrative` 加两个字段），kernel-vectors 重生成（3,418 B / 44 向量不变），world-golden 重生成后与旧版**逐字节相同**（本批一行生成器都没碰）。

判据是**先声明后实现**的四条，全部有实测：①六臂逐字段复现（`alive`/`births`/`deaths` 与 JOB-0072 完全相同，只有 `state_hash` 因两个新字段而变——「只改存放处」）；②`worldctl replay` 真实运行重建水位并 matched the trace，移走归档文件即 exit 1；③tick ×5 而 `events_kept` 只 ×1.13（3,626 → 4,091），`events_archived` 0 → 4,128；④`commit_archive` 三条对账断言（比对的是「同一条」而不是「同数量」）。

变异 **3/3 KILLED**，每条都被本该抓它的测试抓住：跳过校验（`a_lost_archived_record_stops_replay`）、先提交后写盘（`a_failed_archive_write_leaves_the_world_untouched`）、水位不前进（`the_session_archives_the_oldest_durable_events_before_saving`）。八条门禁全 0。

**波 D 的五项结构性缺口（G1 路网、G2 归档、G3 科技单一真相、G4 自然层注册、G5 阶段门槛）至此全部关闭。**


**JOB-0074（2026-11-21，右侧常驻的 Agent 栏）**：界面此前只有四个页签，审批队列只能在「审批队列」页里看，切到世界页就不知道有没有待裁决。现在右侧常驻一栏：AI 状态、待审批队列（最多摊开 3 条）、就地入队与就地裁决，切页签不卸载。栏里**明写它做不到什么**（没有对话、没有「正在思考」），因为宿主确实没有那条命令。studio 从 38 文件 / 511 测试到 39 / 524。另外查清一件环境事实：**debug 宿主不嵌前端产物**，它连 `apps/studio/src-tauri/tauri.conf.json` 里的 `devUrl`（127.0.0.1:1420），没有 vite dev server 时窗口里就是一片黑。
### 界面铺开与推进通路（JOB-0075，2026-11-21）

八个并行单元加一次集成接线：七个纯前端单元各占一个目录铺开界面，一个 Rust 单元做出
`advance_world` ——宿主唯一一条**写**世界的命令。

- 界面从「能读到数」推进到「能看出重点」：令牌单一来源（`apps/studio/src/theme/tokens.css`）、
  表驱动导航与顶栏、世界页三层结构（世界条 / 概览指标卡 / 页签区）、五层视图的判定阶梯、
  审批页三区与 j/k/Enter 漫游、派生星图、成长样本流、诊断摘要。
- 推进有明确边界：`ADVANCE_MAX_TICKS = 1000`、`ADVANCE_DEADLINE = 20 s`、`ADVANCE_SLICE_TICKS = 64`；
  0 与超限在**开会话之前**就被拒（零副作用），超时给**真实的部分报告**而不是假装成功。
- 三处既有的诚实禁用没有被「做全」掉：命盘导入（宿主无该命令，命盘由状态派生）、
  卡片删除（Rust 侧不存在，给三步手工做法）、叙事事件类型（DTO 故意丢弃 `kind`）。
- 集成抓到三个真缺陷，全在「谁的写作用域都不覆盖」的接缝里：路由转接层丢弃槽位、
  槽位拿到的 `worldId` 是「偏好」不是「选中」（按钮永远禁用）、顶栏在概览为空时丢掉推进报告给的 tick。
  这是本批最有价值的一条教训：**并行单元各自绿，不等于拼起来能跑**。
- 数字：studio 39 文件 / 524 测试 → **55 文件 / 758 测试**；`app-api` 222 + 8、宿主 41 全绿。

### 图像与语音（JOB-0076，2026-11-21）

CAP-096 落地为一条通路：`crates/model-client/src/media/`（纯函数 wire、socket 半边、凭据只从环境变量读、超时按种类分开 180 s / 60 s）+ `crates/app-api/src/media/`（资产落盘与 URL）。宿主新增 `media_status`/`media_generate`，界面新增「媒体」页。

两条边界写死在契约里：**世界状态不存 URL/字节/路径**（快照与两条金样因此不动），**没有凭据就显示未配置并禁用按钮**（不用占位图冒充）。`worldmedia://` 没有协议处理器，所以面板不渲染预览、不播放音频，文案里明写。

### 市场开设规则与钱包（JOB-0077，2026-11-21）

CAP-044 补上制度那一半：在此之前「有没有市场」是投递的副作用——某地第一次收到流量时 `applier` 顺手 `or_insert_with` 出一个 `Market`，于是有粮的地方自动有市场、没粮的地方永远没有，也没有任何记录说明「这里为什么有市场」。现在由 `charter::should_charter` 判定（承载 ≥ 64 g、居民 ≥ 4，纯函数、只看已提交状态），幂等键是 `Market::chartered_at` 而不是账本，事件载荷 20 字节定长可反解。

同时补上钱包：`Economy.purses`，工资与货款都走 `Mutation`，所以 `polity.treasury + Σ purses` 只因抽税而增加。六臂计数器逐字段未变、六条 band 一条未放宽，只有哈希因两个新字段进 postcard 布局而移动（`SchemaVersion` 7→8）。

**仍然没做**：120 g 运力在新路网下的重测。**新记下没修的瑕疵**：市场按 `consumed_last × price` 无条件抽税，首 tick 无人付钱却仍收税并发出其中一半当工资，等于平白印钞。

### 「现状」四层读口与界面类名门禁（JOB-0078，2026-11-21）

世界状态有九组同构视图，界面此前只露出五组（`world_layer_view`）。JOB-0078 把剩下四组
搬上界面：**地理**（`Region.x/y` 的栅格、地点承载与存粮）、**经济**（国库、货币总量、
钱包、市场与它们的挂牌 tick）、**生态**（物种、生物量、按营养级分组）、**文明**（阶段、
已发现科技、下一项科技的两条门槛）。

后端是一族**新的只读投影**，宿主第 31 条命令 `world_state_view`，契约类型 63 → 78。
它和事实日志那一族**故意分家**：没有 `coverage` 字段——`coverage` 回答「这一段窗口里的
事实读不读得出来」，而这四层读的是当前状态，没有窗口。

界面上是一个容器 + 四个**纯展示**面板，挂成世界页第 8 个页签「现状」。
面板守四条硬纪律：没有名字表的编号只显示编号（`climate_code`、`trophic_code`）、
字段名撒谎时列头要纠正（`regen_per_tick` 实际每 6 tick 才跑，列头写「每 6 tick 再生」）、
百分比不进位（1999/2000 进位会先宣布 100% 却仍卡在门外）、截断的窗口必须写明
（钱包只取前 50 行，且明说「明细之和不等于居民手中的钱」）。价格列头写「内部刻度」——
模型里没有货币单位。

同时把**界面这一侧编译器抓不到的错误**变成了门禁：`tools/dev/ui-class-check.py` 查
「JSX 用了但 CSS 没定义的类名」与「CSS 定义了但没人用的死样式」，BEM 感知，
已并入 `just lint`。它当场抓出两个真孤儿（`economy-market__chartered` 真漏、
`world-page` 是多余钩子）。

**它的盲区必须记住**：静态文本比对看不到运行期拼出来的类名，也看不到「类名存在但被后
加载的同特异性规则覆盖」——后者正是这一轮主题打磨自己撞上的真 bug（`.world-overview`
一度被 `.panel` 压成死规则，提权成 `.panel.world-overview` 才生效）。绿是必要条件，
不是完备性保证。

设计系统这一轮也做了统一：七档字号阶、五档行距（正文 **1.45 → 1.6**，中文行距太挤的
根因）、等宽数字、两级阴影、焦点环（2px + 2px，并对两个裁剪容器内缩以免被切）、
细滚动条、`prefers-reduced-motion` 全关。

**最值得记的是接缝缺陷连续犯了六次**，这一轮两次（`WorldFrame` 内层没解构、
`App` 压根没有这个 prop）。一个 prop 要在「声明 → 解构 → 转发 → 造节点」四环全部出现
才算通，而这类错误不落在任何单元的作用域里：编译器看不到，静态检查看不到，
只有「断言了什么都不该发生」的测试能看到。

### 界面信息架构与视觉打磨（JOB-0079，2026-11-21）

世界页从 **12 个平铺页签**收成 **6 个分区**：此刻 / 生灵 / 事件 / 分层 / 产出 / 运维，
清单的唯一权威是 `apps/studio/src/pages/world/sections.ts`（页签条与首屏地图都从它派生）。
「分层」里用 `role="radiogroup"` 的家族切换器把两类**不是同一种东西**的数据分开：

- **此刻的账本（4 层）**：地理 / 经济 / 生态 / 文明，读 `world_state_view`，是内存里的权威状态，
  没有窗口、没有「日志不全」这回事；
- **事实日志（5 层）**：政治 / 军事 / 探索 / 舞台 / 产业，读 `world_layer_view`，有窗口、有裁剪、有缺口。

首屏「此刻」第一次能在 1600×1000 一屏里同时给出判词、数字与最近发生，实测读数是
「世界在推进 · 第 1 年 · 第 190 天 16:00 / tick 4576 · 771 个生灵（767 存活）· 18 个地点 /
投影 revision 4576 不小于 tick」。判词读 `world_overview`、事件读 `event_feed`，
两者都是页面已持有的查询——**这一屏不额外发任何请求**。

设计系统收敛到 `theme/tokens.css` 一处 `:root`：字号七档、行距五档、密度令牌、
`--color-warn-ink`（正文压在警告实心底上原本只有 1.59:1）。`just lint` 里新增的
`ui-class-check`（`tools/dev/ui-class-check.py`）静态比对 JSX 与 CSS，抓**孤儿类**与**死样式块**：
它当场抓到两个真孤儿（`world-pulse__events`、`world-pulse__verdict-panel`），
也在写这一批时抓到我自己写错的 `.event-feed__row`（真实行类是共享的 `.rows__item`）。
**它的盲区写在门禁的注释里：静态文本比对看不到运行期拼出来的类名，也看不出规则是否被级联覆盖**——
本批就有一处 `.world-overview` 因同特异度排在 `.panel` 之前而长期失效。

四个真缺陷在这一批修掉：空态与提示同形（`.panel__state` 摘出分组、给虚线外壳）、
星图 8 个 `g[role=button]` 全无焦点环（改成 accent 3px + `paint-order: stroke` + 外发光）、
栅格占位符 `·` 只有 1.70:1（改走 `--color-muted`，6.84:1）、
以及 **id 截断撞车**——base32 的 `EntityId` 把实体种类放在高 8 位，截前 6 位等于把唯一能区分的
计数器丢掉（9 个区域全是 `AIAAAA…`），改成截尾部。**测试夹具当时也把方向弄反了**
（`padEnd` 让尾部恒为 `AAAAAA`），一并纠正。

十二条视觉验收问题里**修 7 条、判为不该改 1 条、未修 4 条**（数值列右对齐、字号余项、
两套错误态外壳、常驻外壳吃掉 59% Tab 停靠点、概览 5 卡布局），另有一个密度问题在案：
「分层」分区在面板之前有约 250px 解释文字，首屏看不到地图本身。

### 货币守恒、营养级与界面余项（JOB-0080，2026-11-21）

这一批关掉四个在自己界面读数里被抓到的真缺陷：

1. **同一笔交易两次进账**。`consumption_system` 把买家全额货款记进国库，`market_system` 又按
   「已成交量 × 价格 × 税率」再记一次。界面上点「+1000 tick」，576 个 tick 货币总量 +95,040
   （约 165/tick），居民手里只多 1,061。现在市场侧只做「把工资从国库搬进钱包」（国库减、钱包加、
   总量不变），国库付不起就这一 tick 不发。修后同规模世界 600 tick 只涨 6,873，门禁在
   `tests/population/tests/money.rs`。**剩下的慢速印钞是设计取舍**：抽税仍是「新钱进国库」，
   商队抽成、罚金、官僚征税各自印钱，货币没有回收口——`docs/09` OPEN-26 §2.3 记了为什么不在这
   一批里改成「从纳税人扣」。
2. **贪污能把国库偷成负数**。这是同一批读数里「钱凭空变化」的另一个方向：`bureaucracy_system`
   的 `write_corruption` 从不看国库还剩多少，默认注册表世界里第 1 个 tick 国库就被贪成 −42。
   现在先按余额设预算（`treasury.max(0)`），每笔不超过余额，余额为 0 就停；`tests/economy.rs`
   的默认世界长跑断言国库不得为负。
3. **690 个物种的营养级全是 0**。生成器一直有 `TrophicCode`，是物化桥只导出了模板名字。现在
   `ZoneRoster::roles` 与 `species` 平行等长、`TrophicCode::level()` 给出 0–3、`SpeciesRecord`
   按所属气候带取角色；判据是捕食与取食事件第一次出现（`nature.predation 34`、
   `nature.herbivory 2053`）。六臂里只有 `nature_live` 的计数器真的变了
   （`982/3/21`、shipped 62,555 → `824/5/181`、shipped 25,735），五个 `CensusOnly` 臂一字未变。
4. **界面余项**：P6 数值列（35 张层表 / 166 列 / 67 个数值列全右对齐，顺带修掉
   `.economy-table__num` 被同特异度规则覆盖的真 bug）、P7 字号（94 处 font-size 收进七档令牌，
   补上「控件字体基线」这条从未存在的根规则）、P8 统一错误外壳、P9 skip link + 导航 roving
   tabindex（到主内容从 5 次 Tab 变 1 次）、P11 概览卡与分层密度（首表从 352px 上移到 269px）。

门禁自己也被修了两处：census 的归档暂存目录原先只靠时钟去重，Windows 时钟粒度粗，并发同参数
时两个 run 会共用一个归档文件（表现是 `archive sequence 4 does not continue from 34`），改成
进程内原子计数器 + `create_dir`；`tests/population/tests/budget.rs` 的两条判据随事件率重标定，
「峰值只高一天」改成从报告自身速率现算，免得世界一变忙就失效。

### 暖纸皮肤与明暗双主题（JOB-0081，2026-11-21）

界面此前只有一套深色。这一批把它拆成「一份令牌、两套皮肤、三档意图」：`theme/tokens.css`
的 `:root` 是暖纸亮色，`:root[data-theme='dark']` 把整份色板覆盖成暖黑，其余令牌两套共用；
用户选「自动 / 亮 / 暗」，落地只有一个 `<html data-theme>` 属性，存储里存的是**意图**而不是
解析结果——存结果会让换过系统主题的应用不再跟随。`initTheme()` 在 `createRoot` 之前跑，
暗色用户不会先看到一帧白底。

外壳顺带理了一次层级：应用名从顶栏下沉到侧栏品牌块（顶栏改成「驾驶舱 / 页面名」面包屑，
免得一屏两个同权重标题），字号阶抬到 15px 基准、h1 22.4 → 28px，选中页签改用 `accent-soft`
配左缘强调条——原先用面板色，在暖黑上与页面底只差几档，看不出选中。十二个组件样式文件里
19 处硬编码十六进制（四条进度条、徽标、星图底、覆盖度四步色）收进令牌。

**换皮同时实测出六个旧皮肤就有的对比度缺陷**：白字压强调实心橙只有 2.97:1、白字压警告实心
3.34:1（`tokens.css` 原注释写的 4.7:1 是错的）、`muted` 在表头与代码块上 4.31/4.20、
`accent`/`warn` 压在页面底色上 4.40/4.25。现在四种浅底上的文字全部 ≥ 4.5:1，实心块改压深墨
（5.92/5.26）；暗色皮肤本来就全部合格。

判据是真实页面而不是「构建成功」：用 CDP 驱动 headless Edge 打开 vite 入口，钉住
`prefers-color-scheme`、量 `document.documentElement.dataset.theme`、再截图——世界 / 星图 /
审批队列 / 应用信息四个页面各两套皮肤，外加 1000 px 宽的折叠轨道（主题开关在 3.5 rem 轨道里
改竖排，否则三格图标会粘在一起）。studio 从 67 文件 / 955 测试到 **68 / 982**，`ui-class-check`
688 类 / 579 token / 0 孤儿 / 0 死样式。**Rust 门禁本轮没跑**：`.rs` 一字未改，`git diff`
里只有 `tsx/ts/css`。

**仍未做**：设置页与语言切换（CAP-003 的另一半）；真实 Tauri 窗口里的截图（本机没有可用宿主）。
**新记下没修的**：审批页「页面 h1 与面板 h2 同名、副标题重复」——IA 缺陷，属 JOB-0079 的范围。

### 界面节奏：一个读数档、一条页头小标、两档时长（JOB-0082，2026-11-21）

参考项目 Mino 的颜色早就搬完了（JOB-0081 的暖纸色就是从它取的），剩下的差距全在尺寸与节奏层：
Mino 没有字号阶、没有间距阶、圆角一物一值、反馈全靠 toast。这一批只搬能量化的三样，**搬手感不搬
系统**。

字号阶补了一个 `--text-2xl` 22px，落在 `--text-lg` 与 `--text-xl` 之间——Mino 的 34px 读数
直接搬过来会与 h1 抢第一眼，22px 正好给读数卡的主读数用：世界页五张卡再也不是一屏同字号，首行
16px / 600（`--text-md`）、其余行 15px / 400。读数卡底色同时从就地手搓的
`color-mix(panel 88%, bg)` 改回 `--color-inset`——同一个颜色不该有两个来源。

五个页头补了「小标 + h1 + 副标题」的第一段：世界与星图「观测」、媒体「生成」、审批队列「治理」、
应用信息「宿主」。元素是 `<p>` 不是 heading，屏幕阅读器不该把它们读成章节；字号 12px、字重 600、
字距 0.12em、颜色 `--color-muted`。Mino 的 eyebrow 是 11px / 800 / 0.18em 且染成橙色——中文 800
会糊、0.18em 会把词拆散，橙色还要留给判词。

动效原来只有时长没有曲线（一个 `--duration-fast: 120ms`，组件里还散着 `ease` 字面量）。现在两档
时长（120 / 180ms）加一条 `--ease-out`，判词换态不再瞬切；`prefers-reduced-motion: reduce` 那段
`!important` 兜底继续把新过渡一起关掉。

判据仍然是真实页面：CDP 驱动 headless Edge 打开 vite 入口，探针在真实样式表上读到 16px / 600、
12px / 1.44px 与 `--color-inset` 的解析值，两套皮肤加 1000px 折叠轨道各截一张。`tsc` 0 错、
`vitest` 68 文件 982 条（与上一批逐项相同）、`ui-class-check` 689 类 0 孤儿 0 死样式。
**Rust 门禁没跑**：`.rs` 一字未改。

**仍未做**：`world.css` 里还散着几个间距数字（`10px` 不在阶上）、可点击卡的 hover 微位移、
`.ds-stat` 的 `--hero` 修饰（前两件已由 JOB-0083 收掉，hover 位移判定为没有落点）。**更显眼了**：审批页的小标让「治理 / 审批队列 / 副标题」与面板里的
同两句重复变成三份——IA 缺陷，仍属 JOB-0079 的范围。

### 一屏一个标题，以及把间距真正收进台阶（JOB-0083，2026-11-21）

JOB-0082 收尾时留了两件事：审批页一屏两个「审批队列」，以及 `.ds-stat--hero` 这个修饰没做。这一批都做掉，顺手把 `world.css` 的间距从散数收进台阶。

审批页的重复不是错字，是所有权没定：页面把名字写成 `h1`，面板又想自洽，于是同一句话出现两遍（JOB-0082 加的小标让它看着像三份）。修法不是删面板标题——面板在测试里、在别处嵌入时都要能单独站住——而是给容器一个 `titled` 开关，默认 `true`，页面挂载时传 `false`。测试数的不是类名而是文本次数：页面里「审批队列」必须恰好一次、`h2` 必须零个；另一条钉住默认值，防止「为了让页面干净」把面板变成没有名字的表单。

顶栏的 tick 成了全屏唯一的主读数（22px / 600），世界名仍是 16px。仪表盘与「一堆等重小卡片」的区别就在这里：一屏该有且只有一个数字比别的重，给两个等于没给。对照探针把两个读数块的底、边框、圆角、阴影逐字段量了一遍（两块都是 `bg rgb(18,17,16)`、`border rgba(255,230,200,0.09)`、`shadow none`），确认 `--hero` 只改字，没有悄悄加一层底。

`world.css` 里 46 处 10 / 12 / 14 / 16 / 18 / 20px 的 `margin` / `padding` / `gap` 改成 `var(--space-1..8)`，`minmax()` 的 220px / 120px / 168px 改成 rem——字号被用户放大时轨道要跟着长。发丝级 1 / 2 / 3 / 6px 保持 px，它们是视觉修正，本来就不该在阶上。`--elev-1` 也从 `0 1px 2px` 换成 `0 2px 10px -6px`：细描边式投影在暖纸底上是一圈灰脏边，大模糊负扩散才是「离开纸面」。

判据仍是真实页面：CDP 驱动 headless Edge 打开 vite 入口，明暗各截审批页与世界页，探针在真实样式表上读到 22px / 600 / -0.22px。`tsc` 0 错、`vitest` **69 文件 / 984 条**（+1 文件 +2 条）、`ui-class-check` **690 类 / 581 token / 0 孤儿 / 0 死样式**。**Rust 门禁没跑**：`.rs` 一字未改。

**仍未做**：Mino 的 `hover translateY(-1px)` 在本仓没有落点——可点的东西都是 `button`，没有「可点击的卡片」，给按钮做卡片位移是假手感；媒体 / 星图 / 应用信息 / 状态页的散数各自需要一批；审批页的筛选、裁决、错误仍混在同一张面板里。

### 审批面板先分块，再谈好不好看（JOB-0084，2026-11-21）

JOB-0083 让审批页只剩一个标题之后，面板本身还是「一屏连排」：一条三行规则、每页条数、重新读取、总量统计、裁决用的 tick 与驳回理由、待批队列、已决审计、提交表单，八件东西没有一个分界。读者第一眼不知道该先看哪，键盘用户从页面顶端 Tab 到队列要穿过整张参数表。

这一批把它拆成四块：**读取与分页**（每页条数 + 重新读取 + 总量，以及 loading 与读失败的错误卡）、**筛选**、**裁决**（参数 + 待批队列 + 已决审计）、**提交一条审批请求**。分界只用两样东西——一个静音小标题和一条上边框；不给块加卡片底、不加阴影，否则一屏里会出现「卡中卡」。块的次序也有测试钉住：用 `compareDocumentPosition` 逐对断言 读 → 筛 → 参数 → 队列 → 表单，不靠肉眼看截图。

顺手修掉一处自己造出来的冗余：读失败时工具栏有一颗「重新读取队列」，错误卡里还有一颗一模一样的，两颗并排在一屏里。现在错误态下工具栏那颗不渲染，只留贴着错误信息的那颗——重试按在错误旁边，比按在右上角更像话。另一处是「没有行可裁决就不画参数表」：整个「裁决」块只在 `ready` 时渲染，读失败时读者看到的是「没读到」，而不是一张可以填 tick 与驳回理由的空表。

四份页面样式表（`universe` / `layers` / `narrative` / `ai`）的 36 行间距也收进 `--space-1..8`，与 JOB-0083 收过的 `world.css` 对齐。台阶上没有 14px，落到 `--space-3` 是刻意的；6px 这类发丝值保留 px。收敛脚本自己踩过一次坑：合并 `margin: 10px 0 0` 这类值时把 `var()` 写丢，生成 `margin: --space-3 0 0`，tsc 与 vitest 都看不见 CSS 值，只有复查「不在 `var()` 里的 `--space-N`」才抓得住——已修并写进验收记录的偏差节。

判据仍是真实页面：CDP 驱动 headless Edge 打开 vite 入口，明暗两套皮肤各截审批页。`tsc` 0 错、`vitest` **69 文件 / 986 条**（+2 条）、`ui-class-check` **692 类 / 583 token / 0 孤儿 / 0 死样式**。**Rust 门禁没跑**：`.rs` 一字未改。

**仍未做**：同一张审批表单在 `AgentDock` 与审批页各挂了一份，两份草稿互不可见——这是 IA 决策（谁才是唯一入口），不是样式问题；星图暗色那一次截图被参数顺序坑成亮色，未真正复核；`transfer.css` 还留着 22px 与 7px 两处散数。

### 一张能缩放的窗口地图，以及把审批提交收到一处（JOB-0085，2026-11-21）

JOB-0084 收尾时记下两件事：审批提交表单在窄栏与审批页各挂一份，两份草稿互不可见；星图那套「窗口」手感只长在宇宙页。这一批都做掉，顺带把用户要的「地图」做成世界页的第 2 分区。

地图不是把星图搬过来——星图是宇宙里的世界列表，地图是世界内部的区域。数据早就有了：`world_state_view` 的 `geography` 层里有每个 region 的 `(x, y)`、气候编号、食物容量与地点库存，只是界面上一直没有形状。现在它是一张纯 SVG 画布（不引图形库）：滚轮/按钮/按键缩放 0.5×–8×、拖动与方向键平移、点格选中、悬停读地址，每格深浅按「这一区活人数量相对全场最大值」分四档。三层坐标（栅格／内容／屏幕）与变换全在 `mapView.ts` 的纯函数里，只有 `screen = user * zoom + pan` 这一条式子——拖动时格子与光标错半格，看上去像地图数据错了，所以这部分必须有测试。

**一处必须说清的诚实性**：`EventRow` 只有 `sequence / tick / kind / subject_id / summary`，**没有地点字段**，事件日志也不记「当时在哪」。所以地图上的「本区事件」是按 subject 的**当前**所在地推算的（location ⇒ 它所在的区；活着的 being ⇒ 它此刻所在 location 的区；其余计入「未定位」），界面上把推算方式和「只含已加载这一页」都写了出来。要让事件真带地点，得改世界状态的事件载荷并升 `SchemaVersion`，那是另一轮的事。

**审批提交收到一处**：窄栏里再挂一份表单，用户填了一半切页就看到空表，提交失败时错误还出现在栏里、人在看主区。现在表单只在审批队列页，窄栏留的是「读」与「裁决」——它们每次点击立刻写库、没有草稿可丢，放在窄栏里反而是它存在的理由。跳转按钮在没有目标时明说，而不是画一颗按不动的按钮。

顺手修掉一处一直没报错的重复：`AgentDock.tsx` 的 `export interface DockSnapshot` 被声明了两遍，成员完全相同，TS 的声明合并把它当合法，所以 `tsc` 一直是绿的。

门禁自己抓出四件事：一条测试把 `client` 建在 `render` 里，`useGeographyView` 的 effect 依赖它 ⇒ 每次渲染都 `setPhase` ⇒ 无限循环，vitest 报 `Worker exited unexpectedly with exit code 134`（堆 4082 MB）；容器侧的空数组字面量每次渲染都是新引用，喂给三个 `useMemo` 等于白算；错误卡用了 `StateViewFailure` 上不存在的 `message` / `correlationId`；`map.css` 里三个类名一个孤儿一个死样式。还有一处是我自己留的死常量 `REGION_B`，`tsc` 报 `TS6133` 抓住。

判据是真实页面：CDP 驱动 headless Edge 打开 vite 入口，亮/暗两套皮肤加一张放大到 ×1.95 的图。`tsc` 0 错、`vitest` **72 文件 / 1046 条**（+3 文件 +60 条）、`ui-class-check` **748 类 / 630 token / 0 孤儿 / 0 死样式**。**Rust 门禁没跑**：`.rs` 一字未改。

**仍未做**：让事件真带地点（要改事件载荷 + 升 SchemaVersion）；气候编号没有名字表，所以图例只能写「气候是编号、不参与着色」；小世界（4×3）铺在宽窗口里居中留白偏大；星图暗色仍未真正复核。**本轮取证的边界**：本机没有 `studio-host.exe`，四页在浏览器里只剩 IPC 错误态，地图的真实样式是借一个一次性假数据壳截的（截完已删），所以证明的是布局与样式，不是真实宿主下的数据通路。

### 地图开始能往下钻，文化层第一次有了读口（JOB-0086，2026-11-21）

用户的问题很具体：点了地图上的一块之后呢？——「能不能看这一块里有哪几个地方，再看那个地方里有什么」。JOB-0085 的地图只有一级，点到区域就到底了。这一批把地图做成三级：**世界 → 区域 → 地点**。

区域这一级有个必须先承认的事实：`LocationRow` 里没有坐标，只有 `region` 归属。所以区级图不是缩小的地图，而是**把地点按名字排成一圈**，界面上直接写「两地的远近不表示距离，连线只表示这两地之间有一条已探明的路线」。地点这一级是六块明细：居民（来自 `being_list` 里 `location_id` 指向这里且 `alive` 的人）、市场（经济层的 `market` 记录，含货架与上一 tick 的产消）、作坊（工业层的 `workshop`）、路线（作为任一端出现过的 `route`）、建筑、事件。经济、工业、文化三层**只在地点级才发请求**——地图在世界级还挂着的分区里，不该为了一次点击后台空跑三次 IPC。

**路线叠线是一次自摆的乌龙**：世界图上把「已探明路线」画在区域格子**之下**，而区域格子是不透明底——首张截图里图例明明写着「已探明路线」，画面上一条线都没有。改成画在区域之后（整组 `pointer-events: none`，点击照落下面的格子），并补一条 DOM 顺序断言：routes 节点必须排在最后一个区域之后。这种「看的顺序就是画的顺序」的坑，肉眼看代码看不出来，只有截图能抓。

**第六层「文化」**：`layer_view` 原本只有政治 / 军事 / 探索 / 舞台 / 工业五层，文化事实（建筑、作品、节日）一直写在事实日志里，界面却没有任何入口——所以地图上「这栋房子几级、建到哪一相」根本无从读起。现在 `LayerKind::Culture` 追加在末尾（`NAMES` 是只追加的上行词汇，新层不许插队），`CultureView` 给出三张表，分层页签多一个「文化」。契约由生成器重新产（冻结导出 +4），**world-sim 一个字没改**：SchemaVersion 仍是 8，kernel-vectors 与 world-golden 一条都没重生成。

这一层最容易说过头。`Building` 只有 `{ building_id, location, level(1..=5), day }`：**没有种类、没有名字、没有住户**，`Being` 只挂 `location`。所以界面只写「2 级 · 已建成 · 定址于第 83 天」，并在块下面明说「房子里面的」在这个模型里读不到。节日也是同理——只有「年 + 年内序号（从 0 起）+ 到场人数」，界面照实印 0 起，不替模型编一个「第 1 场」。

门禁与两处自己的错：`cargo test -p app-api` **30 二进制 / 485 passed**（+6 条文化视图测试）、工作区 `just verify` **189 二进制 / 3,429 passed / 9 ignored**、studio **75 文件 / 1109 条**、`ui-class-check` **832 类 / 708 token / 0 孤儿**。`just lint` 首跑在 `cargo fmt --check` 处红——子代理写的 Rust 不是 rustfmt 干净的，`cargo fmt --all` 修完 `git status` 确认只动了本轮那三个 `.rs`。另一处是区级图原本想断言「名字超长截断」，实测根本不截断，于是改成钉真实行为「名字为空退回 id 前六位」，而不是为了绿灯把实现改成断言里的样子。

**仍未做**：真实 Tauri 宿主里对着活世界跑一遍（三级下钻的证据全部来自一次性假数据壳 + 真实组件与样式表）；文化层从未对着活世界渲染过；叠线会从区域名上穿过去（只靠线宽与透明度压干扰）；建筑的种类、名字与住户在模型层面不存在；区级图不画方向，只给条数与「区外 N 条」的计数。

### 事件从此自己记着发生在哪，星图从导航里下来（JOB-0087，2026-11-22）

JOB-0085 的地图和 JOB-0086 的事件页共享同一个将就：`EventRow` 里没有地点，所以「这条事件发生在哪个区」只能拿 subject 的**当前**所在地去倒推。人一走动，昨天在渡口成交的事就被记成今天在这座城——数据没错，说法错了。这一批把这件事从根上修掉：`EventEnvelope` 追加 `place: Option<EntityId>`，由内核在**事件提交那一刻**从世界状态里读出来、随事件永久落盘。读侧不再推算，界面也不再需要用「这是推算」来免责。

规则只有三条，按 subject 的 kind 分：关于地点的事件带它自己，关于活人的带他当时所在的地点，关于区域的带该区域；派系政令、整场战争这类本来就不落在某个位置上的 subject 一律 `None`。**62 个 `EventEnvelope::new` 调用点一个都没改**——place 走 `with_place` builder，绝大多数构造点根本不关心地点，这也正是选择 builder 而不是给 `new` 加参数的理由。唯一的写入口是 `event::append`，函数文档里写死了「系统不再各自传递位置，读侧也不许倒推」。

加字段就要升版本：postcard 是定位编码，给旧字节配一个默认值不会报错，只会让它静默解析成别的东西，所以 `SchemaVersion` 8 → 9、`SUPPORTED_SCHEMA_VERSIONS` 跟着从 `[8]` 改 `[9]`。这里踩到的三处钉子都值得记下来，因为它们全是「测试写死了会变的数字」：envelope 的 wire 形状断言、`world-store` 里两处把 9 当作「将来的版本」的用例。后者在版本升到 9 之后变成了「拒绝自己刚写的快照」——修法不是把 9 改成 10，而是让它从 `SUPPORTED_SCHEMA_VERSIONS` 的最大值派生（`+1`），下次升版本不用再来改。前一处改的是「新的正确形状」，不是放宽检查：字段数从 10 变 11，并且显式钉住没地点时写 `place: null` 而不是省略键。

金样与基线的变化正好检验了这件事的影响面：`world-golden` **234 向量 / 33 个世界零变化**（行为没动），`kernel-vectors` 只动了 `domain.envelope.command.json` 与 `domain.envelope.proposal.json` 的版本号与两个 blake3，而人口六臂的 `state_hash` 全动、**计数器逐项相同**（695/18/323、863/71/208、846/51/205、888/9/121、885/37/152、824/5/181）。`place` 只进信封、不参与任何分支，这六个「数字没动、哈希动了」的组合就是它的证据。

界面上因此多了一件可以直说的事：事件流的每一行现在有「地点 渡口」这样的字段，没有地点就写「与地点无关」——不写「未知」。「未知」暗示我们该知道而没查，实际是这条事实本来就不落在某个位置上。地图那边把两种「不在图上」分开：`placeless`（信封里是 `None`）与 `unplaced`（地点不在这页地理里，比如发生在别的星球切片），文案也分开写，因为它们对读者的含义完全不同。

**星图从主导航下来了**：用户的原话是「感觉现在没啥用了，除非以后开发星图的话，差不多也是在地图上选择星球了」。所以这一批不是删代码，而是把「页面存在」与「页面可达」分成两件事：`PAGES` 里保留条目并标 `parked: true`，导航、roving tabindex、方向键首尾、折叠态宽度全部改读 `NAV_PAGES`（`PAGES` 过滤掉 `parked`）。这不是洁癖——只要有一处还在按 `PAGES` 算下标，End 键就会把焦点送到一个不存在的按钮上。重新启用只需删掉那一行 `parked: true`。

门禁：`just verify` 里工作区 **189 测试段 / 3,435 passed / 0 failed / 9 ignored**、contracts **27 passed**、studio **75 文件 / 1,113 条**、python **689 passed**；`test-replay` / `test-fault-injection` / `test-population` / `test-e2e` 全 exit 0（版本升高后仍然逐位可重放、故障窗仍然只回滚窗口）。亮暗两套皮肤各截一张导航（四个页签，星图不在）与一张事件流（「地点 渡口」/「地点 与地点无关」）。

**仍未做**：真实 Tauri 宿主里对着活世界跑一遍（地点证据来自真实组件 + 一次性预览壳）；快照迁移器（既有政策是拒绝旧版本，v8 的世界读不了）；星图的重新设计（将来「在地图上选星球」是另一件事，本批只把入口摘下）；`place` 的区域级历史追溯与跨星球解析。

### 事件能按时间窗翻、按地点筛，星球就在地图上换（JOB-0088，2026-11-22）

JOB-0087 把地点写进了信封，但那一批只做到「能看见」：事件流的每一行印出「地点 渡口」，读者却不能用它。世界页的事件分区仍然是一个只能往下翻的长列表——想知道「这段时间发生了什么」「这个区发生过什么」，只能自己一页页找。这一批把 `place` 真正用起来，同时把 JOB-0087 摘下去的星图挂回导航，因为「在地图上选星球」那条路补上了。

地图分区的 head 现在有三行东西：星球、时间窗、说明。**星球行**列出 `worlds`，当前那颗 `aria-pressed` 且不可再点，点别的颗走既有的 `onSelectWorld`——`WorldFrame` 按 `key` 重建，地图、事件、人口全部按新世界重读。这不是新机制，只是把顶栏下拉里已有的能力搬到最需要它的地方：看地图的时候想换个世界，不该先回顶栏。**时间窗**是一张 32 桶的直方图加两根滑块，可以拖出起止 tick，也可以按 420ms 一步播放推着走；`prefers-reduced-motion: reduce` 下不自动播，并写明原因。

这里有一件必须说清楚的事：**`event_feed` 只支持 `cursor` + `limit`，没有 tick 范围，也没有地点过滤**。所以这两个功能都只能是前端筛选，作用域是「已经加载的那些行」。界面因此永远写成「命中 X / 已加载 Y 条」，不写「这一段共 N 条」——后者会让读者以为看完了全部历史。同理，`world_state_view(geography)` 与 `being_list` 读的都是**当前**状态，没有历史快照，所以时间窗筛的只有事件与活跃度，地图本身不会回到当时的形状；文案里写明了这一点，而不是留给人自己误会。

tick 一律走十进制度字符串 + `BigInt`，不经 `number`：u64 过了 2^53 就开始丢精度，而重放场景里「差一个 tick」是会被当成 bug 查半天的。直方图的分桶与每段的上界共用同一套整数除法，否则拖到的柱子与柱子里数出来的事件会差一格——这是写的时候最容易分叉的地方，两条纯函数放在同一个文件里就是为了这个。

窗口有一个刻意的选择：**越界不 reset，而是在渲染时算一个 `effectiveWindow`**。窗口落在已加载范围之外、或换世界之后旧窗口失效时，直接按「全部时间」处理。用 effect 去 setState 清窗口的做法会与渲染赛跑，用户拖到一半换世界会闪一帧旧值；而「state 里留着一个用不上的窗口、界面按全部处理」没有任何可见代价。

地点筛选是从地图跳过来的：区域详情底部两颗按钮「只看这一区的事件」与「在事件分区看全部」，地点内部也有一颗带本地点的版本。跳过去之后事件分区顶部出现一条「只看 渡口 · 命中 4 / 已加载 34 · 清除筛选」，筛完为空时写「这是筛选结果为空，不是事件流为空」——这两件事的含义相反，复用同一句话会让人以为这个世界没有事件。`place_id` 为 `null` 的事件在任何地点筛选下都不出现：「与地点无关」不是任何区域的事。

星图这边只改了一行：撤掉 `parked: true`，主导航回到五项。`parked` 与 `NAV_PAGES` 的机制保留（当前没有任何条目带它），因为「页面存在」与「页面可达」仍然应该分开——将来再有搁置项，还是只改一行，而不是删代码。星图自身仍是「按种子看星系」，与地图的星球行并存，这是下一批要收拾的重叠。

门禁：studio `tsc --noEmit` 0、**79 文件 / 1,161 条**全绿（JOB-0087 为 75 / 1,113；+4 文件 +48 条）、`ui-class-check` **857 类 / 735 token / 0 孤儿 / 0 死样式**。本批零 Rust、零契约、零 `bindings.ts` 改动，金样与六臂基线不需要重钉。亮暗两套皮肤下截了地图（星球行 + 直方图）、选中区域后的区详情（两颗按钮并排）、以及事件分区的筛选条（「只看 渡口 命中 4 / 已加载 34」）。

**仍未做**：真实 Tauri 宿主里对着活世界跑一遍（证据全部来自一次性假数据壳 + 真实组件与样式表）；事件的时间/地点过滤下沉到 `app-api`（要动契约，做了之后筛选才不受「已加载」限制）；地形与人口的历史回放（需要历史快照，模型里没有）；直方图在均匀数据下读起来像一排等宽色块，读数也被推到面板最右端；星图与地图星球行的功能重叠还没合并。



### 性能不是语言问题，是「每页排一遍全语料」和「一次画几千个 DOM 节点」（JOB-0089，2026-11-22）

这一批从一句提问开始：「地图和事件这块还挺吃性能的，需要换编程语言吗？」答案是不用，但**证据得先摆出来**，否则「不用换」只是信念。

先把三件事分开量。**前端筛选**（时间窗、地点过滤）在 20 万条事件上分别是 10.78 / 9.83 / 3.46 ms，线性，最贵的一项也在 60fps 的 16.7 ms 边界内；成本的大头是每行把 tick 从十进制字符串解析成 `BigInt`，换任何语言都得做这一步。**浏览器渲染**才是真天花板：让真实 `WorldMap` 挂 12×12 / 24×24 / 40×40 网格，DOM 节点 1,606 / 6,358 / 17,622，首帧 80.4 / 118.7 / 274.3 ms——区域数翻三倍，节点数与耗时跟着翻。**后端**确实有一处真的贵，而且是算法问题：`event_page` 每取一页都把整条语料 `collect` 进 `Vec` 再全量排序，20 万条语料一页 97 ms。

所以修的是那处算法。正常世界的叙事语料本来就是追加序（`(tick, sequence)` 单调上升），升序时反向迭代就能拿到「最新一页」，一页 97 → 5.63 ms（17×）；只有导入/重放的样本可能交错，那时 `is_ascending_by_key` 一次 O(n) 检查会失败，退回原来的全量排序——**猜错不改变行为，只损失性能**，这是这条快路径能安全存在的前提。等价性用一条测试钉住：先把 fixture 的语料复制成升序，断言两边行序确实不同（否则测试是空转），再对 `limit` 1/2/3/10 逐档比对两条路径的全页序列。

界面上收了 JOB-0088 记下的三条。`.button:disabled` 之前全站**一条样式都没有**——禁用按钮和可用的长得一样，悬停还变强调色，等于告诉用户「点得动」；现在降到 0.5 透明度、`cursor: not-allowed`，`.button:hover` 收成 `:hover:not(:disabled)`。时间窗的读数原来被 `space-between` 推到面板最右，又被 `flex` + `gap` 拆成七八截，现在改行内流、紧贴「时间窗」标签。直方图里 0 条的桶原本还留一根 2px 短横，均匀数据下满高柱挤成一条色块——现在空桶不画（`--empty` 把 `min-height` 归零并透明），柱间缝 1px 改 2px。取证用的是一次性预览壳挂真实 `MapTimeline`（34 条聚簇 + 200 条均匀 + 可用/禁用两颗按钮），CDP 量到空桶 `h:0 w:31`、非空柱 `h:33`，亮暗两版都截了图。

**如果将来还要更快，方向不是换语言**：地图要的是虚拟滚动或 Canvas 重绘（把 17,622 个 SVG 节点降到几十个），事件要的是服务端过滤（`ProjectionRequest` 加 tick 范围与 `place_id`，但那要解冻 `docs/05` §5.3 的请求形状）与把 tick 比较换成等长十进制字符串比较。这三条都记在案未做。

门禁：工作区 **189 段 / 3,436 passed / 0 failed / 9 ignored**（+1 就是那条等价性）、contracts 27、studio **79 文件 / 1,161**、`tsc --noEmit` 0、`cargo test -p app-api --test projection` 21、`ui-class-check` **858 类 / 736 token / 0 孤儿 / 0 死样式**、`kernel-vectors` 44 向量与 `world-golden` 234 向量零 diff、`just verify` exit 0（第一次 exit 1 是我新增的测试没 `cargo fmt`，格式化后重跑）。**仍未做**：真实 Tauri 宿主里对着活世界跑一遍；事件的时间/地点过滤下沉到 `app-api`；审批页的 h1 与面板 h2 同名重复（属 JOB-0079 的 IA 范围）。

### 编年史现在翻得到世界的第一条：归档有索引了（JOB-0090，2026-11-22）

上一批算出「一页 5.6 ms」之后，剩下的问题不再是速度，而是**边界**：`event_feed` 能翻到的最老一条，是活日志的第一条。更早的事件并没有消失——保留策略把它们裁进了 `narrative-archive.bin`——但它们写进去之后再也没有被读出来过：归档只有 `read_all`（整文件读进来线性解码）这一种读法，没有任何人调用它。

要让历史可查询，先得让归档**记得事情是谁做的**。原来的 `ArchivedEvent` 只有 `sequence / kind / payload / tick`——够算 digest、够验链，但读回来拼不出一行事件（没有 actor，`summary` 是空的；没有 place，地图上标不出位置）。所以记录补上身份三元组：`actor`（system / entity / user 三态）、`subject`（16 字节 `EntityId`）、`place`（标志位 + 可选 16 字节）。这是格式从 v1 到 v2 的实质变化。

第二件是**怎么往前翻**。归档是追加写、按 `(tick, sequence)` 单调的，所以每 256 条记一个块入口（`first_sequence / first_tick / byte_offset`，20 字节）写进旁挂的 `narrative-archive.idx`。索引刻意做成派生数据：缺失、损坏、条数与头不符，都扫一遍归档重建再写回——它没有资格成为第二份真相。`page_before(before, limit)` 从 `before` 所在的块往回走，块内解码后过滤，产出降序切片，正好与活日志拼接。

第三件最不显眼但最要紧：**v1 文件一律拒绝**。新错误变体 `UnsupportedFormat{found, supported}`，不猜。理由不是洁癖——要给旧记录补身份，只能猜，而猜出来的身份会永久留在历史里。代价是真实的：v1 归档的世界升级后一查 `event_feed` 就报 `INTERNAL`。全盘扫过，只有 `.tmp` 下两个开发产物是 v1（一个演示世界、一次货币排查留下的），可删可重建，没有真实用户存档。要真迁移，得先回答「没有身份的旧历史显示成什么」，那是另一个问题，记在 `docs/09` OPEN-28。

接线上有一处值得说的取舍：投影是纯函数、不碰文件（`projection_query_with_correlation_id` 的注释一直这么写）。所以没在投影里 `std::fs`，而是加了一个 `EventHistory` trait，由宿主 `workspace::project` 在 `event_feed` 视图时打开归档、按 `&mut dyn EventHistory` 递进去；归档不存在就是 `Ok(None)`——没有更老的历史，不是错误；归档存在但读坏则是 `INTERNAL`，**因为少给几行就是骗人**。`ProjectionRequest` 一个字都没改：游标 `Continuation::Event{tick, sequence}` 本来就表达得了「从哪一条往下翻」，`docs/07` §4.1 记的是语义扩展（下界延到世界第一条），不是形状变更。界面也不用改——`useProjectionPanel` 的「继续翻」早就跟着 `next_cursor` 走，后端一通它就一路翻到起点。

门禁：整仓 `just verify` **exit 0**——**189 段 / 3,443 passed / 0 failed / 9 ignored**（比 JOB-0089 多 7 条：归档 +4、投影 +3），contracts 27、studio 79 文件 / 1,161 条零变化、python 689、`kernel-vectors` 44 向量与 `world-golden` 234 向量零 diff、`ui-class-check` 858 类 / 736 token / 0 孤儿 / 0 死样式；单测 `cargo test -p world-store archive` **12 passed**（v2 往返含三种 actor/place 形状、v1 被拒、跨块翻页、索引删掉或写坏都能重建）、`cargo test -p app-api --test projection` **24 passed**（新增 3 条：活日志翻进归档的 9 条全序列逐条对齐、归档行与活日志行字段一致、归档读坏是错误而不是提前收尾）、`cargo clippy -p world-store -p world-sim -p app-api --all-targets` 0、`just test-replay` exit 0。**仍未做**：v1 → v2 迁移；归档压缩（现在一条记录没压缩，60–100 B 一条，万亿条就是 60–100 TB）；万亿条的分层存储（那要换存储引擎，不换语言栈）；真实 Tauri 宿主里对着活世界翻一遍最老的历史。

### 社交不再追着人群跑（JOB-0091，2026-11-22）

上一批把「人在动」这件事查清之后，冒出来一个更难看的读数：**人确实在动，但是在打转**。参考世界（`realistic_earth` seed 3）跑 600 tick，36 个人走出了 15,115 次位移，其中 `A→B→A` 的抖动占了 7,277 次，最热的一条流向是「热带雨林 1 ⇄ 大洋 2」——2,662 次和 2,647 次，两个地点互相抽人。

根因在社交规则上。`Goal::Belong` 的人只要所在地点人数够了，就会去「社交」，而社交的目的地是**全世界**人最多且有座位的那个地点。于是全体 Belong 者同时搬向同一点，那点满员被排除、目标跳下一个，队伍再搬；等座位腾出来，原地点又成了「最热闹」的那一个，人再搬回去。这条规则从 JOB-0023 起就在，JOB-0066 只补了座位检查，没人拦「追最热闹」本身。

修法是两条，都落在 `movement_system`：目的地只在**本 region 内**挑，并且必须比脚下这一点**明显更热闹**（`SOCIALIZE_CROWD_GAP = 1`，即人数至少多一个）。迟滞一开始试的是两倍，测下来在 census 世界里直接等于关掉走路——那里每个 site 70–90 人，两倍永远够不上，`movement_on` 臂的出生数掉回与「关掉走路」一模一样（71 / 71）。改成绝对差 1 之后，通道活着（74 出生），抖动也降下来了。

读数：参考世界 600 tick 的总移动 **15,115 → 7,655**、跨 region **10,323 → 5,785**、`A→B→A` 抖动 **7,277 → 1,884**；另有一个新的门禁 `tests/population/tests/movement.rs` 直接钉住抖动上限 3,500 与总移动上限 10,000，并要求移动、跨区、迁徙都大于零，防止「世界冻住」也能过。

代价也是实的：自然层那一臂从 824 生存 / 5 出生 / 181 死亡变成 **790 / 18 / 228**——人不再被成批搬到食物旁边，自然层的死亡就多了。这条记在验收记录里，不粉饰。

顺带把货币门禁重新钉了一次：同一份代码的正常读数从 JOB-0080 的 6,873 涨到 **18,807**（人口与交易量都上去了），注入「同一笔税再记一次国库」的故障态是 **109,615**，所以天花板从 14,000 抬到 **35,000**——比实测高 1.9 倍、比故障态低 3.1 倍。慢速印钞本身是 OPEN-26 记过的设计取舍，不是重复入账回来了。

还剩两件事记在案没做：一是 600 tick 内仍有 4,418 次「离开后很快又回原 region」的迁徙对冲，它的写者是自然层的 `nature_life_system` 而不是本批动的 `movement_system`；二是逐人微移动仍然没有事件，所以地图上看不到人走动，只有跨区迁徙有事件。

### 人不再白搬一场，地图上第一次看得见谁在走（JOB-0092，2026-11-22）

上一批把社交的传送带拆了，剩下两件事记在案：迁徙的人有 89% 会在 60 tick 内原路搬回来，以及逐人走路根本没有事件，所以地图上看不见人动。这一批把两件都做掉了。

迁徙回流的根因不是「挑错了目的地」，而是**人均食物会随人一起变**：把人送到富的地方，那边立刻变穷、这边立刻变富，下一次压力评估就指向反方向。所以单加一条「目的地人均食物至少两倍才值得走」（`worth_migrating`，用 i128 交叉相乘避免除法误差）几乎没用——回流只从 247 降到 159。真正起作用的是第二道：**同一对 region 四天内不许反向再迁**（`moved_into_recently`）。两道一起上，参考世界 600 tick 的迁徙 **279 → 79**、回流 **247 → 12**（89% → 15%）。

代价照旧不粉饰：存活从 **618 掉到 577**。冷却让「隔壁真的很富」也去不了，这是拿一点人口换掉一整条来回搬运。试过在迁徙压力极高时绕过冷却，两次都把回流放回 68% 以上，那条逃生阀已经删掉，代码里不留死常量。

第二件事是给移动留记录。`movement_system` 现在每 tick 把这一 tick 的所有走法压成**一条** `society.beings_moved` 事件——`total` 记全部人数，最多保留 8 条「从哪到哪、几个人」的流向。按 tick 聚合而不是按人，否则 700 个活人每 tick 就是几百条事件。跨区迁徙本来就有事件（`nature.population.migration`），投影层把两者按 30 tick 窗口折成 region 对，去重、排序、最多 12 条，交给 `GeographyView.flows`。

地图上于是有两组线，容易混，得说清：**路线**（`exploration.routes`）是实线、带路线条数，回答「有路可走」；**流动**（`geography.flows`）是带箭头的虚线、与路线错开 7 个单位、人数大于 1 才画角标，回答「刚才真的有人走」。图例里写了这句话，`docs/07` 也记了这条区分。

基线这次**不用重钉**：六臂在基线参数下整场只迁徙过 1 次、回流 0 次，改动碰不到它；六次读数与 `state_hash` 逐位相同。上一批留下的「自然层出现两套读数」也一起结案了——默认 target 连跑两遍加一个独立 target 目录跑一遍，三次都与已提交基线一致，那套 173 的读数是陈旧构建产物。

门禁：`just verify` exit 0（189 段 / 3,453 passed，比上批多 7 条），`test-population` 90.4 s exit 0、`test-replay` 16+4、`test-e2e-rebuild` `E2E SMOKE: PASS`。新增的 `tests/population/tests/migration.rs` 钉住回流上限 60（实测 12），并要求迁徙非空，防止「世界冻住」也能过。

还剩三件记在案没做：迁徙回流只在一个世界上取过证；聚合事件让事件日志每 tick 多一条，长期归档体积没量过；逐人轨迹仍然不可重建——事件只留「这一 tick 从 A 到 B 有几个人」，丢了「谁」。

### 走动的人第一次留下名字，归档涨价两成不到（JOB-0093，2026-11-22）

上一批留了三条欠账，这一批全结掉。

**回流取证扩到八个世界**。`realistic_earth` 的 seed 1/3/7、`ocean_world` 5、`desert_world` 11、`ice_world` 2、`jungle_world` 9、`high_fantasy` 4，各跑 600 tick：合计 **315 次迁徙、67 次回流**，比例 21.3%（修前单世界是 89%）。门禁钉 45% 上限，另加两条下限——「八个世界合计至少 150 次迁徙」「至少 4 个世界有得判」——否则把世界冻住也能过；`ice_world` 这类本来无处可迁的世界被显式容忍（它 0 次迁徙，不参与比例判定）。

**归档体积第一次用真实文件量**。`worldctl` 建世界跑 600 tick，再按归档自己的记录格式逐条解码：一条事件 **96–115 字节**（46 字节节头 + kind + actor + subject + place + payload）。类地世界 45,664 字节 / 421 条 / 73 个 tick，约 625 字节每 tick。

**逐人走路终于有名字了**。原来的 `society.beings_moved` 只记「这一 tick 从 A 到 B 有几个人」，谁走了没人知道；现在负载是 `MovedStep{from, to, being}`，一步 48 字节，一条事件最多 64 步，一个 tick 超过 64 步就拆成**多条事件而不是截断**——步数加总永远等于走动人数，这条由单测用 65 个人压实。

代价是清楚的：逐人记名把步行事件的负载放大到旧聚合格式的 **2.3–4.6 倍**（类地 1,368 vs 300 字节），但步行事件在三卷里只占归档的 0–4%，所以**整卷只涨 0.2–2.3%**。按 625 字节每 tick 线性外推，百万 tick 约 0.6 GB——这是估算，不是测量。

顺带查清一件旧账：JOB-0092 把负载换成聚合格式时，三个「真的有人走动」的臂的 `state_hash` 就该重钉，可门禁只把哈希当 provenance、不判红，所以一直没人发现。这一批对齐了——**六个臂的计数器一条没变**，只有三个走动臂的哈希更新。

门禁：`just verify` exit 0（**189 段 / 3,455 passed**，比上批多 2 条），studio 79 文件 1,166、contracts 27、python 689、`world-golden` 234 向量零 diff；`test-population` exit 0（88.8 s）、`test-replay` 16+4、`test-e2e-rebuild` `E2E SMOKE: PASS`。

还剩两件记在案：记录能按人重建，但**还没有「按人查历史」的投影视图**；归档仍然不压缩。

### 世界里的物从两种变成二十六种（JOB-0094，2026-11-22）

在这之前，这个世界只认识两样东西：谷物和口粮。人有饥饿，一天吃掉几克粮，市场上的价格也只为这两种货跳动。牛羊肉、馒头面条、奶和蛋、羊毛和布、木材石料矿石、铁和工具、家具和衣物——这些现实里最基本的东西，世界里根本没有位置放。

现在目录里有二十六种，每一种都带着自己的中文名、分类、价格带、每克营养与保质期。价格带的规矩是「基准价的一半到十倍」，所以一斤猪肉比一斤谷物贵十三倍，一件衣服比一匹布贵两倍多。保质期是可腐坏的东西才有的：面包放二十四天会坏，肉只能放十二天，奶六天，鱼八天。谷物、木材、矿石这些不会坏，保质期写零。

腐坏不是画在界面上的一个数字，而是每 tick 从库存里真的扣掉一点：面包一天掉万分之三十四，一千克放一天掉三克。扣不满一克的零头向下取整丢掉，免得把库存算成负数。只不过现在世界里还没有任何会坏的东西在流通——没有人养牛、没有麦田、没有渔场——所以这条规则眼下是睡着的。

配方从一条变成九条。原来只有磨面（十克谷物出七克口粮），现在还有烤馒头（八克口粮加两克奶出六克馒头）、制面、织布、裁衣、炼铁、打铁、木工、烧炭。听着像产业链，但其中八条现在一条都不会触发：它们的输入（奶、毛、矿石、木材）还没有任何系统在生产。只有磨面是活的，读数与以前逐位相同。这是有意的：先把「配方」这个概念铺开，再等畜群、矿脉与林业把输入接上。

还有一件必须说清楚的事：屠宰、挤奶、剪毛、捕鱼这七条没能做成配方。因为配方只接受「若干克某种货」作输入、只产出一件东西，而「把一头活牛变成九十克牛肉加十二张皮」既不是克，也不是单产出。它们本质上是畜牧系统的规则，留给 JOB-0097。RecipeId 里那七个号码空着等它们。

最后是一处不太显眼但必要的改动：市场不再给「全部已知货」报价，只给自己账本里真正出现过的货报价。这条规则在货表只有两种时看不出区别，在二十六种时会救下很多空账——否则一个只卖谷物的市场会在第一个 tick 就凭空给二十四样货各开一本账、各写一串没人会看的价格事件。代价是从没人交易过的货不出现在价格流里，界面要看它的理论价就得读新的目录（经济层视图里那一栏 `catalog`，二十六行，带基准价与价格带）。

门禁上，六条人口臂的存活、出生、死亡逐项没变，只有状态哈希换了一轮——因为配方表与商品目录本来就是状态的一部分，装的东西变了，哈希自然就变。全仓 `just verify` 与人口、回放、端到端三条门禁见验收记录。

### 定义从代码搬进世界，快照带上自己用了哪份内容（JOB-0095，2026-11-22）

JOB-0094 把商品从两种扩到二十六种，但那些数字还是写死在 `economy.rs` 的常量表里。这一轮把它们
搬了出来：内容包从七份文档扩到十三份，新增商品、配方、建筑与载具、家畜、作物五张模板表和一份
物质规则表，全部带交叉引用校验 —— 配方引用了不存在的货、作物写了不存在的气候、配方自己吃自己
（货由自己产出），都会在加载时失败。

然后世界不再读代码里的表。创建世界时，用到的定义被编译进 `WorldState.material.catalog` 与
`state.economy.recipes`；之后市场报价、进食顺序、贸易目标库存全都读这份状态。`WorldMeta` 记下
`content_hash` 与 `content_origin`，于是一个存档能回答「我出自哪份内容包、是内置的还是用户写的」。

代价是快照版本从 9 跳到 10，旧快照一律拒绝、不做迁移；目录本身也让每次快照大约多 30 KB。换来的
是确定性：同一个 seed 重放时，世界不再受「用户今天有没有改过包」影响 —— 定义是快照的一部分。

这一轮只做到「定义从哪来」。用户内容包的增删改、导入导出、创建世界的入口和编辑器界面排在
JOB-0099；地块、建筑、载具、家畜、田块的状态实体排在 JOB-0096 到 0098。在那之前，建筑、载具、
家畜、作物四张表是「校验通过但还没有系统读」的。

### 地是发出来的，房子是人盖起来的（JOB-0096，2026-11-22）

物质层的第一段落地了：世界开局一块地都没有、一栋房都没有，全部由仿真里的人挣出来。

**地**由 `land_system`（系统号 38）按每个地点的气候发：温带给耕地与林地，草原给耕地与牧场，沙漠与苔原给牧场，冰原一种乡野地都不给、只发宅地。宅地按在场人头算，每人一百份额（一万分之一整块地点），一块宅地五百份额，发到一万份额的整块上限就停。所以同一个地点，人多的时候会看到一排小宅地。

**房子**由 `construction_system`（39）盖：在场人数超过已有房子容量才起一间工地，工地按在场工人数推进进度（`min(工人数 × 10_000 / 作品所需人力, 2_500)` 份额一个节拍），材料按进度切片从本地市场账本里扣——不是一次性扣完，也不是先欠账。`need = grams × after / 10_000 − grams × before / 10_000`，走完整条进度累计正好等于配方量，所以重放不会多扣。任一材料不够就整步不动，房子就停在那儿等。

**材料**由 `extraction_system`（43）出：林地出木材，矿地出石料与矿石（对半分），水面出鱼。产量是 `min(活人, 20) × 100 克 × 地块面积 / 10_000`。这些货进的是市场账本，于是它自然被抽税、被运输、被定价、被消费——没有为材料另开一套物流。

这一段的边界很清楚：`Parcel` 与 `Structure` 都是带 `EntityId` 的实体，住在 `WorldState.material` 里（顶层不新增段）；`EntityKind` 追加 `Parcel = 11`、`Structure = 12`，`StateLens` 追加 `Material = 9`，schema 10 → 11。新增 10 个变异（`FoundParcel`…`SetStructureStores`），存取合并成「写绝对值」一条，取货就是写一张更小的表。

代价写清楚：采伐把木材、石料、矿石、鱼送进了同一批市场账本，这些货的成交照旧计税，而 OPEN-26 的取舍是「抽税＝新钱进国库」。于是税基涨、工资涨，六个对照组里三个各多活了三个人（trade_off 695 → 698、trade_on 863 → 866、movement_on 864 → 867），`world_live` 的边地粮仓从 205 克掉到 102 克——唯一超出带宽的读数，判定为设计后果而不是回归，已重钉并写进验收记录。

四类金样按实际差异重钉：内核向量 44 → 46（多了 parcel 与 structure 两个种类），物化哈希换一轮，world-golden 二百三十四条**零 diff**（内容包没改，只动了状态布局）。

还没做的：产权只写不读（有 `holder`/`rent_bp`/`arrears_days`，没有收租）、仓储只有字段没有系统（`granary` 的两千容量不拦入库）、耕地还没有接管收成（粮食仍按气候整体算）、田块与家畜与载具与矿脉储量都排在后三个 job。

### 谁在磨面，谁在盖房，谁住在哪（JOB-0097，2026-11-22）

上一段让世界有了地和房，但干活的人没有身份：生产系统把每个地点的所有活人当成一个数字，于是磨面的、打铁的、盖房的、种地的是同一批人，任何配方只要「这个地点有活人」就跑。这一段把人—劳动—生产接上了。

**职业**由 `occupation_system`（系统号 44，每 24 个 tick 一次）派：有耕地的出农夫、有林地的出林工、有矿地的出矿工、有工地的出泥瓦匠，有谷物/口粮/羊毛/矿石/木材的出磨坊工/烘焙/织工/铁匠/木工。手艺人的人数跟着摊子大小走——`hands_for(库存, 每份活的量, 上限)`：一份活至少一个人，库存每多一档加一个人。十个职业码写在 `crates/world-sim/src/labour.rs`。

**生产**只由对上牌的人驱动：地点一旦分过工，没有对应手艺的配方一条都不跑。没分过工的地点仍退回「人人都是万用工人」——这是为了不让既有夹具失效，也是「世界还没学会分工」的退化分支。

**工资**只发给在职者，份额按技能加权（`1000 + skill`）。技能每天涨 200 个基点、封顶 100%，**只影响分钱、不影响产量**——产量已经有配方/人力/库存三道闸，再乘技能会让「为什么这批少两成」变成三变量联立的谜。

**住所**：只有 `kind == dwelling` 的建筑才算床位。这一条修掉了一个真缺陷——原来 `shelter_capacity` 把粮仓的两千容量当成了两千张床。

一个设计上的取舍写清楚：**`Being` 一个字段都没加**。职业、工作地点、住所、技能放在同位表 `Society.roles` 里，缺席即无业。全仓约一百五十处 `Being { .. }` 字面量，加必填字段等于把所有夹具、探针与投影测试翻一遍，风险远大于收益；仓库自己也有先例（JOB-0002 加 `Society.intents` 时就是同位表）。

两件事是这一段意外照出来的：

- **房子原本一间也盖不成**：茅屋要木材 20 + 石料 5，而这类世界没有矿地，石料永远是零。改成只用木材后，一百一十七处工地里六十三处完工，人真的住进去了（石料留给瓦房）。
- **人变得更能吃饱了**：以前「人人都是万用工人」，农业余量全被磨成口粮，市场账本只停在六百克级；现在只有磨坊工能磨，余粮以谷物堆在市场上（实测一个世界跑六百个 tick 堆到八万克），粮价被压到价格带下沿，能买得起饭的人反而更多。六个对照组的存活因此明显上升、死亡大幅下降（`world_live` 894/10/116 → 985/12/27）。带宽宽度一条没改，只把锚点挪到新读数上。

还没做的：工资仍从公帑出（雇主实体要等 JOB-0100）、馒头与面条因为缺奶缺蛋仍是死配方（畜群在 JOB-0099）、职业码表还不能自定义（等 JOB-0105 搬进内容包）、余粮已由田块接管一半（JOB-0102），剩下的等仓储（JOB-0104）。
### 一间茅屋现在要两吨半木料，一吨土，一吨半草（JOB-0098，2026-11-22）

上一段交付之后，房子的成本是一笔糊涂账：茅屋要「木材 20 + 石料 5」。谁也没法判断这到底是二十公斤还是二十吨——因为**世界从来没有声明过一个库存单位是多少质量**。食物按「份」计（口粮每克一千基点营养，两克顶一天），原料就沿用同一套小数字，于是「二十克木头盖一间房」看起来居然成立。

这一版把量纲补上：每种商品声明 `mass_kg_per_unit`，一个库存单位多少公斤（0 表示按「份」计）。食物仍是 0；木材、石料、矿石、煤、黏土都是五十公斤一件，铁十公斤，布五公斤，家具四十公斤。商品目录从二十六种扩到二十八种，新增黏土（砌墙）与秆草（苫顶）。

建筑用料按真实配比重写：

| 建筑 | 木 | 石 | 土 | 草 | 其他 | 折算 |
| --- | --- | --- | --- | --- | --- | --- |
| 茅屋 | 50 | — | 20 | 60 | — | 木 2.5 t、土 1 t、草 1.5 t |
| 瓦房 | 120 | 400 | 100 | — | 铁 8 | 木 6 t、石 20 t、土 5 t、铁 80 kg |
| 粮仓 | 160 | 160 | — | 40 | — | 木 8 t、石 8 t、草 1 t |
| 磨坊 | 240 | 800 | — | — | 铁 20、工具 12 | 木 12 t、石 40 t（磨盘） |
| 板车 | 6 | — | — | — | 铁 2 | 木 300 kg、铁 20 kg |
| 小船 | 30 | — | — | — | 布 12、铁 1 | 木 1.5 t、帆布 60 kg |
| 飞机 | — | — | — | — | 铁 60、工具 30、布 40、家具 2 | 铁 600 kg、工具 150 kg、布 200 kg |

同时修掉另一个糊涂账：采伐原来用一刀切的一百克，再按货种数摊平，所以矿地出石料与矿石的比例永远是 1:1，林地与矿地的产量也永远相等。现在每种货有自己的日产量（木材 7、石料 10、矿石 5、黏土 8、秆草 6、鱼 3，单位是「每地块份额每人日」），并且地块种类决定能采什么：林地出木材，矿地出石料与矿石，水面出鱼，耕地出黏土与秆草，牧地出秆草，城镇什么都不出。

一个来自上一次交付的教训在这次被沿用：JOB-0097 里茅屋要石料，而类地世界没有矿地，一百一十七处工地一间也没盖成。所以茅屋只用木材，黏土与秆草从耕地与牧地来——这两个类地世界都有。

代价照例记录：材料变重之后房子盖得更慢，六个对照组里死亡数普遍上涨一到十六人（`trade_on` 116 → 132、`movement_on` 115 → 128、`nature_live` 196 → 208），带宽宽度一条没放宽，只把锚点挪到新读数；四处金样与基线全部重钉，每一处差异都能指到具体那一行（内核向量只动 schema 号、world-golden 只动内容哈希、物化哈希随目录变、六组对照随税基变）。

还没做的：质量还不参与定价与运力（一吨石头与一吨铁在贸易里等价）、采伐日产量是凭感觉定的常数、建筑没有维护只有成本、黏土与秆草还没有下游配方。
### 真实世界的第一把尺子：每吨价（JOB-0099 第 0 步，2026-11-22）

用户问「都是按照真实世界来的吗」，于是把关键数字逐条摊开对了一遍，写进 `docs/12-material-world-design.md` 的第 13 节。

对下来，材料和建筑已经站得住：木材 50 公斤一件、基准价 30，折 0.6 钱/公斤；石料 0.7；铁 14；一间茅屋 2.5 吨木料、1 吨土、1.5 吨草，与真实棚屋同量级。

只有食物是断的，而且断在两条互相自洽的数字上：一件食物就是 1 克，一个人一天只吃 2 克，于是粮价 20 钱/克 = **20,000 钱/公斤**，比石料贵 14,000 倍（现实约 40 倍）。这两条不能只改一头——只改食量，一天吃饭要 20,000 钱；只改价格，抽税归零，六个对照组的死亡曲线全变。

所以这一批分两步。第 0 步今天落了地，不改任何仿真逻辑：物资目录里每种货现在带 `mass_kg_per_unit` 与 `base_price_per_tonne`，界面上第一次能把两个价签放在同一把尺子上比较（石头 700 / 吨、木 600 / 吨、铁 14,000 / 吨）。食物留 0，注明「质量未知，不是免费」。

第 1 步（`jobs/JOB-0099-money-and-food-units/contract.md`）是这一轮唯一一次穿透式重标定：货币内部 ×100 分币、食物一件改 1 公斤、营养按真实热量重排、食物基准价改成每公斤几钱，然后把四类金样与六个对照组整批重钉。代价写在契约里：所有历史读数不再可比。

同一份文档还加了第 14 节，把四层分工定下来：**规则是库**（14 个 Rust crate，改它要重钉金样）、**定义是模板**（`assets/content` 的 15 份 JSON，用户将来可改）、**世界是实例**（`WorldState`，快照自带目录）、**界面是组件**（React）。并解释了这个项目为什么不用 ECS：逐位可重放与「每条写入都要被拒绝得了」这两条硬要求，与「执行顺序和写入集合运行期才知道」直接冲突。

### 一公斤粮终于和一吨石在同一个价签上（JOB-0099 第 1 步，2026-11-22）

上一步只把「价签不可比」摆到界面上，这一步把食物那半边的尺子换了。

做法比原计划小：**只换食物的单位，不动货币**。十三种食物的一件从「一克」正名为「一公斤」（`mass_kg_per_unit = 1`），基准价按现实每公斤价重写——谷物 6、口粮 12、面条 16、馒头 18、奶 12、蛋 24、蔬菜 8、水果 9、鱼 20、禽肉 40、猪肉 60、羊肉 70、牛肉 90。价格带（半价到十倍）、目标库存、每吨价全部由基准价派生，所以只改一处就全都对上了。

有个意外的好消息：`nutrition_bp` 一个数都不用改。核对下来它本来就自洽——饥饿每 tick 涨 50 基点、一天 12 tick 涨 600 基点，而谷物每公斤 600 基点营养，所以**一人一天正好一公斤粮**。原计划里「营养除以 1000」这一步，是基于「一份 = 一克」这个命名误读；数值一直是对的，错的是名字。

原计划的另一半——给货币加个更小的单位（1 钱 = 100 文）——放弃了。分币要把全仓的金额字面量、上百条断言、快照格式与界面显示一起乘 100，而它换来的只是「最小单位更细」，不解决「价签不可比」。后者由「一件是多少公斤」解决。代价照实记着：货币最小单位还是一钱，小地点一天的工资池可能被取整成 0，这事留给以后。

重标定的代价与前几次一样，全在读数上：内核向量 46 条一条没动（schema 号没变），world-golden 只换了内容哈希那一行，物化哈希换一次，六个对照组的存活/出生/死亡逐位未变但 `state_hash` 全换、运输税额从 32,914 掉到 8,807（价格降了、税按成交额抽）。货币门禁的天花板从 35,000 收到 **15,000**：实测的货币增长从 18,807 掉到 **4,011**，而把「同一笔交易再记一次国库」注入回去的故障态仍然是 **112,767**，所以这条门禁还抓得住它。

现在粮、木、石、铁第一次落在同一把尺子上：谷物 6,000 钱/吨、馒头 18,000 钱/吨、木料 600 钱/吨、石料 700 钱/吨、铁 14,000 钱/吨。现实里粮比木材贵约五倍，这里十倍——还偏贵，但终于能比了。
### 房子会旧，修要料也要人（JOB-0100，2026-11-22）

在这之前，房子盖好就永远完好：`Structure.condition_bp` 一直是一万，既不会旧，也不需要修。
一个不会坏的东西不是资产，是常数。

现在每「天」每座落成的建筑都会掉一点完好度。掉多少不是拍脑袋定的，是从建造工期推出来的：
一间茅屋工期 6 tick，折 1,800 天（约 5 年）寿命，每天掉 5 基点；一座瓦房工期 20 tick，折 6,000 天
（约 16 年），每天掉 1 基点。工期本身就是「这栋房子有多结实」的代理变量，所以自定义作品不必再
声明一个寿命字段。

掉到七成以下，本地会派泥瓦匠来修。修要料：把一栋房子从零修回完好，要花掉造价的三成——
一间茅屋大约是 15 料木材、6 料黏土、18 料秆草。料从本地市场的账本里扣，账上没有就整步不动，
不欠着账把房子修好。这和施工是同一条纪律。

房子旧了，能住的人也就少了：床位按完好度打折。掉到零，房子塌掉，从状态里清出去，地块重新空出来。

这一步没有改任何金样：kernel-vectors 46 条、world-golden 234 向量都逐一未动，物化哈希也没变——
折旧要跑 tick 才发生。六个对照组的 `state_hash` 全换了一轮，但存活、出生、死亡、逐地点死亡、粮仓
与运输四项逐位相同，因为这些数字里没有一个人的去留被床位变化改变过。

门禁：`just verify` exit 0（189 段 / 3,492 passed / 0 failed / 9 ignored；contracts 27、studio 79 文件 /
1,166、python 689 in 17.76s、ui-class 865/743），`just test-population`、`just test-replay`、
`just test-e2e-rebuild` 见验收记录。

### 人会老，孩子不上工，老人不生育（JOB-0101，2026-11-22）

在这之前，世界里的「人」不会老。`Being` 只有六个字段，死亡完全由饥饿驱动——没有年龄，所以没有
老少之分，也没有继承。这一批让年龄存在，并让它有后果。

做法和职业那次一样：**不往 `Being` 加字段**。全仓约一百五十处 `Being { .. }` 字面量，加一个必填字段
等于全部翻改，而且把一个纯记录变成了一堆系统抢着写的共享可变状态。年龄住在一张同位表里——
`Society.lives: BTreeMap<EntityId, Life>`，`Life` 只有两个数：活了多少天、能活多少天。

两个数字都来自抽签，而且**与 tick 无关**：用 `(world_seed, 46, Tick::ZERO)` 作用域，所以一个人无论是
第一 tick 还是第五百 tick 第一次被看见，拿到的都是同一条命。寿数当年是五十年到九十年，R12 改成
70–98 随机；R17 一度统一为 **98 岁生理硬上限**，死亡时点由年龄别表驱动；R18 改为四柱命基、大运/流年与锚点修正，98 仍是生理硬上限但不再是所有人的固定寿数。起始年龄走一条
十二桶的金字塔：六分之一是十六岁以下的孩子，六分之四是十六到五十岁的育龄成年人，六分之一是五十岁
以上的老人。生成期的人不是零岁——否则前十六年没有人能生育，也没有人能上工，世界直接停摆。

于是「孩子」这个词第一次有了含义：十岁的人不派职业、不领工资；而「生育」也不再是「这屋里有两个
活人」这么粗：`population_system` 现在数的是**育龄成年人**。98 岁到顶就走，发一条 `being.died`；
R18 起，命理寿元到点写 `being.death_cause=07`（`Fate`），同样发 `being.died`。负载与饿死逐字节一致——编年史、丧亲、法律、
体育这些下游不需要知道这个人是怎么死的。

这一步动了金样，因为 `Society` 多了一张表：`SchemaVersion` 13 → 14、物化哈希换了一轮、kernel-vectors
有四行跟着变（两个 schema 号与两个 blake3）。六组对照的计数器也变了——不是寿终（一千 tick 才四十二天，
没人活到五十年），而是那些孩子退出了劳动力：trade_on 的存活 933 → 939、死亡 132 → 126，运输量各臂
降了约百分之八，因为不再给不干活的人发工资。

门禁：`just verify` exit 0（189 段 / 3,507 passed / 0 failed / 9 ignored；contracts 27、studio 79 文件 /
1,166、python 689 in 16.19s、ui-class 865/743），`just test-population`、`just test-replay`、
`just test-e2e-rebuild` 见验收记录。
### 田里种上了东西（JOB-0102，2026-11-22）

在 JOB-0102 之前，粮食只有一条来路：`agriculture_system` 按「气候 × 季节 × 生态」给每个地点算一个数，
写进市场账本。它不知道那块地有多大，也不知道种的是什么。JOB-0096 已经把耕地（`ARABLE` 地块）划出来了，
但地是空的。

这一批让地长出东西。`EntityKind::Field` = 13，`Field` 记五件事：落在哪块地块、种的是哪种作物、多大面积、
长了多少、收过几次。像地块与建筑一样，田是 `WorldState.material` 里带 `EntityId` 的实体，由
`farming_system`(47) 在仿真里开、长、收——生成器不种地，这一点和 JOB-0096 立的规矩一致。

七种作物（小麦、水稻、玉米、马铃薯、蔬菜、棉花、亚麻）不是写死在代码里的表，而是 `Catalog.crops`，
物化时从内容包的 `crops.json` 抄进世界。所以它们和商品、配方、建筑一样，将来可以被用户内容包换掉。
每种作物有三样自己的东西：多久熟（`grow_ticks`，小麦 180 tick ≈ 七个半游戏日）、一单位面积打多少粮、
以及要多少水（棉花要 9,500 基点，小麦只要 6,000）。

一条田的生命周期是这样的：本地有没人种的耕地、目录里又有一种作物在那里的气候里长、本地粮食账本里的
种子还够，就开一块田（同一块地只能有一块田）。田按自己的 `grow_ticks` 一天长一截。长满了不会自己掉进
粮仓——**得本地真雇着农夫才收**。没有人的田只能荒着等人，这是「地要靠人种」第一次成为规则而不是常识。
收成 = 单产 × 面积 / 100 × 季节 × 供水 / 需水，写进本地粮食账本，进度归零重新长。供水看本地有没有水面
地块与气候：有水面按灌溉算（9,000），沙漠只有三成雨水（3,000），其余是雨水（6,000）。两千份额的小麦地
一季两千四百克。

**有一件事故意没做**：野生采集没有关。`agriculture_system` 还在按老公式放粮，一个地点可以同时有田和
野生采集。真实世界里开垦是把野地改成农田、总产不会相加。为什么不改：野生采集一天能给几千公斤，田块
一季才两公斤多，一旦让有田的地点停掉采集，开局就饿死，六组对照与金样全崩——这是「粮食总量重标定」，
要同时改编牲畜、消耗、价格与人口承载力，是下一段的事。现在的田块在经济上是一个增量。这条写进了
`docs/11` §16.1，是已知偏差而不是遗漏。

门禁与金样：`SchemaVersion` 14 → 15、kernel-vectors 多一条 `domain.entity.kind_13`（46 → 47 向量）、
冲突集 628 → 655、物化哈希再换一次。六组对照的存活数几乎没动（trade_off 691/20/329 一位不差，最大的
nature_live 从 895/70/175 到 915/65/150），但**粮食账本动得很厉害**：贸易臂里每个市场都被补到 600 克
的目标库存（`economy::GoodSpec::target_stock`），所以曾经是 0 或 5 的冰原与冻原现在读 599——那是贸易
在做它一直该做的事，只是以前没有余粮可运。

四条门禁全部 exit 0：`just verify`（189 段 / 3,521 passed / 9 ignored，比 JOB-0101 多 14 条单测）、
`just test-population`（69.0 秒）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.68s`）。

### 牧场里也养上了东西（JOB-0103，2026-11-23）

田块之后紧接着是牲畜。内容包里早就有五种品种（牛、羊、猪、鸡、马），参数也齐，但 `yields` 是空数组，
世界里没有任何东西认得它们——文件摆在那儿没人读。这一批让牧场真的有畜群：`EntityKind::Herd` = 14。

一头畜群记六件事：在哪块牧场、哪种品种、几头、体况多少、今天吃饱了多少、活了多久。和地块、建筑、田
一样，它是 `WorldState.material` 里带 `EntityId` 的实体，由 `husbandry_system`(48) 在仿真里开群、喂养、
出产与出栏——生成器一头牲畜都不放。品种也不是写死的表，而是 `Catalog.breeds`，物化时从内容包的
`breeds.json` 抄进世界，所以用户包能换掉它们。为了表达「每天产奶」这件事，模板新增了 `daily_yields`
字段（`#[serde(default)]`，老包不写也读得进），屠宰出肉仍然走原来的 `yields`。

一群牲畜怎么来的：本地得有一块空牧场、本地得真有牧民（新增职业 `herder`，职业码 10）、账本里还垫得起
「每头每天口粮 × 头数 × 25 天」的料。三条都满足才开群，三千头猪不会凭空出现。开群时按目录 id 升序
取第一种买得起垫底料的品种，所以粮少的地方先养羊（900 克），粮多才养牛（1,500 克）。

此后每「天」按「每头口粮 × 头数」从市场账本扣粮——**注意，扣的是人吃的粮**。扣到多少算吃饱度，体况按
`(吃饱 − 5,000)/10` 每天升降。吃饱的产奶、产毛、产蛋（牛 800 克奶、羊 5 克毛加 60 克奶、鸡 60 克蛋），
超出牧场承载量的部分（两千份额的牧场养四头）按品种的肉与皮出栏，体况掉到零就整群消失。所以畜群唯一的
死法是饿——没有兽疫、没有寒潮、没有被抢。

这件事的代价直接写在六组对照里：牧场与人抢同一本粮账，于是开贸易的五组死亡都往干冷地方挪了几个
（trade_on 从 939/65/126 到 929/65/136、world_live 987/12/25 到 980/12/32），`trade_off` 的
`continental_dry` 两个点从 439/448 克粮掉到 27/30 克——那点粮被牧场吃掉了。计数上 `trade_off` 仍然是
691/20/329，一位不差。

门禁与金样：`SchemaVersion` 15 → 16、kernel-vectors 多一条 `domain.entity.kind_14`（47 → 48 向量）、
冲突集 655 → 684、内容包哈希换一次、物化哈希再换一次。
四条门禁全部 exit 0：`just verify`（189 段 / 3,534 passed / 9 ignored，比 JOB-0102 多 13 条单测）、
`just test-population`（9 段 / 21 passed，约 76 秒）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.66s`）。

### 车能拉货了，矿会挖完（JOB-0104，2026-11-24）

田和牧场之后，物质层剩下的两件事是「东西怎么运」与「矿从哪来」。以前贸易每路线每 tick 只搬 120 克粮，
而且只搬粮——石头、木头、矿石永远在原地堆着，`ore→iron→tools` 那条链在同一个市场里根本凑不齐原料。
矿地也是无限的：一块矿地每天出多少矿石只看人头与面积，采一万年也采不完。

这一批把两件事都换掉了。矿地底下现在真的埋着东西：`EntityKind::Deposit` = 15，储量 = 地块面积份额 × 2 克，
两千份额的矿地埋四千克矿石，满员一天五十克，够挖八十天。四千克挖完，那块地只剩石头。
一处小坑：矿地划出来的**那一轮不能同时登记矿脉**——applier 按 `(aggregate_kind, subject)` 排序落地，
`"deposit"` 排在 `"parcel"` 前面，矿脉会指向一块还没落库的地（`tests/retention.rs` 就是这么炸出来的）。
改成下一轮巡检补登记，晚一天有脉，但顺序永远成立。

运力也换成了真的东西。`EntityKind::Vehicle` = 16，一辆车派生自一座**已落成**的载具作品：板车 200、船 600、
飞机 300，载重再乘以完好度。新系统 `logistics_system`(49) 每「天」把本地超出目标库存的货按货号升序装车，
装到载重为止，运到缺口加权最大的地点——而且搬**所有货**，不再只搬粮。一趟烧载重 2% 的木炭（至少 1 克），
本地没炭就硬跑，掉 500 点完好度，车越旧拉得越少。世界里有车之后 `trade_system` 自动退场，没有车才回到
肩挑那套 120 克的老路（四个对照臂没有载具，所以六组读数逐位不变）。

仓容这一次也真的拦得住了：`SetStructureStores` 按作品的 `capacity` 拒收超量（粮仓 2,000 克，工坊与磨坊容量 0，
一律拒），`SetVehicleCargo` 同样按载重拦。以前 `stores` 只是记在数据里，写多少都收。

金样与门禁：`SchemaVersion` 16 → 17、`EntityKind` 加两种、kernel-vectors 47 → 50 条（多了 `kind_15` 与 `kind_16`）、
冲突集 684 → 715、物化哈希 `e3441f2e…` → `3bc50504…`、world-golden 零 diff（内容包没动）。
六组对照的存活/出生/死亡/运输**一位不差**，只有 `state_hash` 换新——两张空表把字段摆进字节里，但没有改变任何一个仿真事实。
四条门禁全部 exit 0：`just verify`（189 段 / 3,549 passed / 9 ignored）、`just test-population`（9 段 / 21 passed，约 85 秒）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.68s`）。

### 钱终于能算清了（JOB-0108，2026-11-25）

物质层做完，钱的问题就露出来了：世界里有一套完整的账——市场报价、工资、税收、抽成、罚金——但**这些账一条都不守恒**。
国库能靠「抽税」凭空变出钱来，因为抽的是「成交量 × 税率」这个名义额；工资从国库发，于是国库既是印钞机又是发薪处；
罚金直接加进国库，好像犯人的钱是从天上掉下来的；贪官偷走的钱扣了国库，却哪也没去，等于销毁。

最要命的是**世界开局一分钱都没有**。`materialise` 从来不给人发钱包，所以 1,000 个居民里没有一个付得起饭钱——
吃饭不付钱、国库收不到税、工资发不出去、商队抽不到成。整条货币链在真实世界里是空转的，而账面上「levy 6,754」这种数字
其实是「运量 × 价 × 税率」算出来的名义额，从来没有人真的付过。

这一批把四条路全部改成**钱从某个人手里出去**：吃饭付的钱按税率抽一份进国库、其余按技能权重发给本地在职者；
商队抽成向**出发地居民的 wallet** 真收，扣到见底为止，收多少记多少；罚金从当事人钱包扣；贪官没被查获的赃款进自己钱包。
同时给每个居民发一笔 1,000 文的开局钱包——这是全世界**唯一**的造币点，此后所有钱只在人与人、人与国库之间转。

于是守恒真的成立了：1,000 人的 `realistic_earth` 开局 36,000 文，跑 600 tick 总量**一位不变**。
查这最后 80 文花了一轮探针：逐 tick 打总量，发现 tick 24 掉到 35,920，根因是 `bureaucracy_system::write_corruption`
只扣国库、不给赃款去处。修好之后，`tests/population/tests/money.rs` 的判据从「涨得慢」换成「增长恰好为 0」。

金样与门禁：冲突集 715 → 726（官僚系统写面多了 `Economy` 与 `Polity`）、物化哈希 `3bc50504…` → `a41e05b6…`（钱包从空表变满）、
kernel-vectors 与 world-golden **零 diff**（schema 仍是 17，没加实体、没动内容包）。六组对照只有 `levy` 一列变：
trade_on 6,754 → 1,373、movement_on 6,695 → 1,367、forage_only 6,773 → 206、world_live 6,661 → 83、nature_live 6,991 → 1,271，
存活/出生/死亡与粮食读数**一位不差**。旧数字是编出来的，新数字才是真收得到的。
四条门禁全部 exit 0：`just verify`（189 段 / 3,549 passed / 9 ignored）、`just test-population`（9 段 / 21 passed，约 109 秒）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.67s`）。
### 内容包能装进口袋了（JOB-0105，2026-11-25）

前面几单一直在往世界里加东西：货、配方、建筑、作物、畜种。这些定义都在 `assets/content/` 的 13 份 JSON 里，
物化时抄进世界自己的 `WorldState.material.catalog`——也就是说「世界的定义」早就不在代码里了。差的是最后一步：用户能不能改它、能不能拿走。
这一单把这一步补上：数据目录下多了一个 `content-packs/`，一个包就是一个目录，和仓库里的 `assets/content/` 一模一样，
所以内核的 `load_from_dir` 直接读它，不需要第二套解析器。宿主命令从 31 条涨到 39 条，八条新的覆盖「列出 / 读详情 / 新建 / 删除 / 导入 / 导出 / 只校验 / 用它建世界」。

打包格式是 zip，但**只接受 STORED（不压缩）**。这是刻意的：解压要引入 inflate 实现和一个新的攻击面（解压炸弹、滑动窗口越界），
而内容包是几百 KB 的 JSON，不压缩完全够用。用 WinRAR 默认压缩出来的包会被明确拒绝，报 `unsupported-compression`，而不是去尝试解压它。

安全靠三关，顺序就是这三关的意义：**①路径安全**——每条相对路径必须落在包目录之内，绝对路径、反斜杠、点段、Windows 设备名、
只差大小写的重名、包内符号链接全部拒绝（挡的是 zip-slip，以及在大小写不敏感文件系统上互相覆盖的解包）；**②字节一致**——
按 `manifest.files` 重算一遍包级摘要，再用真实字节重算一遍，两层都对上；**③结构可读**——13 份必需文档齐备、`dataset_version` 与当前二进制一致、模板互引得通。
三关全过才落盘，任一关失败整包拒绝，不留半个包。

包的身份只有一个来源：目录名。内置 manifest 本来就没有 id 或 name 字段，凭空造一个「显示名」只会让两处都要维护、两处都可能是假的。
于是 `pack_id` 就是名字，限 ASCII 字母数字与 `-` `_`、不超过 64 字节、拒 Windows 设备名。

`create_world` 把「包 → 世界」接上：取包目录、调 `materialise_with_pack`、按 `worldctl` 同一套顺序落盘，
失败时靠 `WorldInstall` 守卫把整棵子树删掉——这段守卫已经在导入世界的路径上被崩溃注入验证过，复用比新写一套回滚可靠。

这一单最值得记的一点是它**零重钉**：不动 `assets/content/`、不动 `SchemaVersion`（仍 17）、不加系统（仍 46），
于是 kernel-vectors 50 向量、world-golden 234 向量、冲突表 726、物化哈希 `a41e05b6…`、六组对照全部一位不动。
内容包机制长在规则代码之外——零重钉就是这句话的证据，不是偷懒。

顺手修掉一个一直没人看见的红：`crates/world-store/src/archive.rs` 的模块文档里两段 4 空格缩进的布局表被 rustdoc 当成了 Rust 代码块，
于是 `cargo test -p world-store` 在 HEAD 上本来就 2 failed（CI 跑 `--all-targets` 不跑 doctest，所以一直没暴露）。

四条门禁全部 exit 0：`just verify`（189 段 / 3,583 passed / 9 ignored；contracts 27、studio 79 文件 1,166、python 689、ui-class 865/743）、
`just test-population`（9 段 / 21 passed，约 38 秒的主测量加 29 秒的预算测量）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.68s`）。
### 内容包在界面里能看能管了（JOB-0106，2026-11-25）

上一单把内容包做进了宿主：39 条命令，能列、能读、能建、能删、能导入导出、能用它建世界。但只有命令，没有人能按到它。
这一单在 studio 里加了第 6 页「内容包」，排在「世界」之后。页面上每一行是一个包：目录名、几个文件、多大、内置还是用户包、内容摘要、以及摘要对不对得上。
点开一个包能看到里面每个文件的路径与 sha256，还有三份摘要（清单声明的、按清单重算的、按真实字节重算的）和问题清单。新建可以复制内置包，也可以造一个最小可用包；删除要点两次；导入导出让包离开这台机器再回来。
还有一条现在不再需要开命令行：选中一个包、填档案与种子，直接用它建世界——`create_world` 复用导入世界那条路径上的落盘守卫，失败时整棵子树删干净。
八类失败原因码都翻了中文：不是显示 `content-pack-exists`，而是「同名的包已经存在 / 换一个包名」。原始码仍然作为一行元数据摆在那里，方便对照日志。
有一条要说清楚：**这页管的是包的生命周期，不是包的内容**。`goods.json` 里加一条商品、`recipes.json` 里改一条配方，仍然要在文件系统里改。
docs/12 原本给这单定的范围是「八个分区表单 + 校验预览」，实际交付的是生命周期那一半：表单要一套可导出的字段元数据，预览要规则集编译，两样都还没有。缺口写进了 `docs/11` 第 21 节，没有假装做完。
这一单同样**零重钉**：不动 `crates/**`、不动 `assets/content/**`、不动 schema，于是冲突表 726、物化哈希 `a41e05b6…`、kernel-vectors 50 向量、world-golden 234 向量、六组对照全部一位不动。
三条专项门禁全绿：`tsc --noEmit` 0 错误、`vitest run` **1,186 passed**（新增 20 条：面板 8 条 + 传输层 12 条）、`ui-class-check` 0 孤立 0 死块。四条仓库门禁见下。
四条仓库门禁全部 exit 0：`just verify`（189 段 / 3,583 passed / 9 ignored；contracts 27、studio 81 文件 / 1,186、python 689、ui-class 867/746）、`just test-population`（9 段 / 21 passed）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.69s`）。

### 物质层第一次能被看见（JOB-0107，2026-11-25）

到 0106 为止，地块、建筑、田块、畜群、矿脉、载具这六类东西已经能被仿真生成、被规则维护、被写进快照——但人在界面上**看不见它们**。世界页只有地理、经济、生态、文明四层，地图上一个地点就是一颗点，货物只有「账本里有多少」没有「这东西是什么」。

这一单补的是一整条「看得见」的链路，前端四块、后端一块：

- **后端第五层读口**：`StateLayerKind` 从四层变五层，新增 `crates/app-api/src/state_view/material.rs`，一遍扫完六张表，给出按 region 与按 location 的计数行、六类按 code 分组的明细行、以及十三个全局合计。九个新 DTO 全部 `deny_unknown_fields`，契约导出类型 93 → 102。
- **「物质」页签**：总览指标、地区与地点计数、地块用途、建筑作品、作物、品种、矿种、载具六张分组表。空世界说「这是空，不是读不出来」，并照样把十三个零合计列出来，不装成加载失败。
- **经济页的「货物目录」**：28 种货按类别分组，七列（基准价、每吨价、营养、保质、单位质量…）。这里有个细节值得记：`mass_kg_per_unit` 是 0 的货（按「份」计），每吨价写「质量未知」而**不是 0 元**——未知不等于免费。
- **地图的物质图层**：一个 region 格子塞六类计数，建筑实心点、田块方块、矿脉三角，其余三项「地/畜/车 + 数字」。读不出来时地图照画，只在图例里写「这是缺数据，不是没有实体」。

有一处**做不到**，写在明面上：地点面板里的建筑分组是**全世界按作品种类聚合**的，不是「这个地点有哪几种建筑」。后端的 `structure_groups` 的 key 里没有地点，地点粒度只有计数。界面把三张表标成「（全世界）」并另加口径说明，没有把聚合冒充成本地清单。契约里原本还有一项「器物履历」，因为读模型没有实体选中态、也没有按实体反查事件的接口，这次没做，记进 `docs/11` 第 22 节。

这一单**零重钉**——只加读口与界面，不动 `WorldState`、不动系统、不动内容包。于是冲突表 726、schema 17、系统 46、物化哈希 `a41e05b6…`、内容包摘要 `0fa3e99a…`、kernel-vectors 50 向量、world-golden 234 向量、六组对照全部一位不动。**只加一层读口就能让物质层被看见，而仿真逐位不变**，这就是「读模型与仿真解耦」最直接的证据。

四条仓库门禁全部 exit 0：`just verify`（189 段 / 3,586 passed / 9 ignored；contracts 27、studio 82 文件 / 1,215、python 689、ui-class 885/764）、`just test-population`（9 段 / 21 passed，约 78 秒）、`just test-replay`（2 段 / 20 passed）、`just test-e2e-rebuild`（`ready_in=0.67s`）。

这次 e2e 抓到一处别的门禁抓不到的漏改：`apps/studio/src-tauri` 是个独立 workspace，`just verify` 不编译它，于是 `state_view_sizes()` 里那个穷尽的 `match` 缺了 `StateView::Material` 一臂，直到打包才报 `E0074 non-exhaustive patterns`。补上之后四条门禁才全绿——「新加一个枚举变体，光跑仓库门禁不够」这条，写进验收记录了。
### 一件东西也记得自己做过什么（JOB-0109，2026-11-25）

0107 让物质层能被看见，但看见的是数字。问「这块地、这间房、这群牛经历过什么」，界面上没有答案——器物在图上是几个计数字段，点不开。0109 补的是这条回溯线：给定世界与实体 id，返回它经历过什么。

- **三条来源，行上标清**：内存里还留着的事件标 `live`；更早、已经归档的标 `archive`；状态里自带 tick 的事实标 `state`（目前只有建筑落成）。一律 tick 倒序，同一 tick 内按序号倒序，状态行排在事件之后。
- **取不到就说取不到**：实体 id 不存在，报 `unknown-entity` 原因码，**不返回空数组冒充「它没做过事」**；有一段读不到（归档缺失、或扫描撞到 4096 条上限）时 `coverage` 给 `partial`，`notes` 里用中文写明是哪一段没读到。
- **器物可以点开**：物质读模型多了 `entities`，地点面板里每件器物都有自己的入口。界面上「查到了但还没记到它做过什么」与「读不出来」是两句不同的话。

有一件事必须如实说：**物质层的履历现在大多是空的**。内核写事件时会检查主体是不是「世界里已知的实体」，而那个判断不认地块、建筑、田块、畜群、矿脉、载具这六张表；十个物质系统也一条事件都不发。所以看到「还没记到它做过什么」不是读口坏了，是这一层确实还没有时间线——要补得先让内核认这些主体、再让系统发事件，那是另一单。这一单没有为凑数编造任何一行。

这一单只加只读读口：`SchemaVersion` 仍是 17、系统仍是 46、冲突表仍是 726（0110 才把它变成 733）、kernel-vectors 50 向量、world-golden 234 向量、物化哈希 `a41e05b6…`、六组对照全部一位不动。
### 仓里的粮终于能吃到了（JOB-0110，2026-11-25）

0104 让车能拉货、让仓容能拒收，但那条链是断的：车把货卸到**市场账本**，粮仓只是个「写超量会被拒绝」的空壳，仓里的粮谁也吃不到——等于把粮锁进保险柜。0110 把这一小段接上：

- **卸货先入仓**：车到站，能放住的吃食（有营养、不腐坏）先进目的地已落成的粮仓，仓装满了剩下的才进市场账本。工地的仓不算，会腐坏的肉菜也不进（仓里没有腐坏记账，进去就再也不掉）。
- **仓粮能吃**：饿的人市场没粮时，去本地已落成的粮仓取；取出来的粮照样按市场报价付钱，货款照旧按「税 + 工钱」拆开。付不起仍然照吃（CAP-044 的规矩：钱包是记账，不是配给许可证）。
- **仓容只有一处判据**：`material::store_capacity_in` 同时被 applier 的 `SetStructureStores` 校验和物流系统的入仓计划调用。以前两处各写一遍「只有粮仓按克算容量」，走散一次就会变成「系统算着还装得下、applier 报超容量」的运行时错误。
- **一座仓一 tick 只写一笔**：同一天两辆车卸到同一座仓、几个人从同一座仓取粮，都先在内存里合并，最后补一笔。这条是 applier 的 `DuplicateWrite` 逼出来的，也顺手让结果与遍历顺序无关。

这一单动了 `crates/world-sim` 里两个系统加一个共用函数，`SchemaVersion` 没动（仍是 17）、系统数没动（仍是 46）、内容包没动，所以 kernel-vectors 50 向量、world-golden 234 向量、物化哈希 `a41e05b6…`、六组对照数字全部一位不动——**消费系统多声明了 `Material` 镜头的读写，只有冲突表从 726 变成 733**。

四条仓库门禁全部 exit 0（0109 与 0110 同树合跑）：`just verify`（189 段 / 3,605 passed / 9 ignored；contracts 27、studio 83 文件 / 1,224、python 689、ui-class 904/783）、`just test-population`（9 段 / 21 passed，约 86 秒）、`just test-replay`（2 段 / 20 passed）、`just test-e2e-rebuild`（`ready_in=0.66s`）。
### 孩子生下来就有钱，因为大人们给了（JOB-0111，2026-11-25）

JOB-0108 把印钞口关上之后，留下一个说不通的地方：开局的一千文是造世界时发的，可**后来出生的人一分钱都没有**。上一轮我甚至把它当成「已知缺口」写进了 `docs/11`。这是设计错——孩子当然有钱，是长辈给的。

现在这个世界里：出生时，同一块地方**育龄**的活人各出一份，每人出「自己钱包的十分之一、封顶 200 文」，钱包太薄就出 0；死亡的另一个方向也补上了，寿终（或饿死）的人把钱分给同地方还在世的人，一个继承人都没有才归国库，死者户头清零。两处都只是**转账**，一分钱不新印，`tests/population/tests/money.rs` 那条「600 tick 内货币总量增长正好为 0」照旧通过。

一个顺带发现：饿死的人不经过年龄系统（是 `needs_system` 翻的 `alive`），所以遗产结算改成每天扫一遍「已经死了但钱包还没结」的人补结，最多晚一天。实测六组对照里饿死的人钱包本来就是空的，读数一位没动。

六组对照重钉后：存活、出生、死亡、地点、运量逐位不变，六个 `state_hash` 全换，只有**抽成**变了——`trade_on` 1,373→1,480、`movement_on` 1,367→1,410、`forage_only` 206→328、`world_live` 83→167、`nature_live` 1,271→1,354（`trade_off` 不跑贸易仍是 0）。这不是贸易规则改了，而是抽成终于收得到：抽成是从出发地居民钱包里扣的，以前只有开局那一笔，花完就断。

冲突集因为年龄系统多声明了经济层与政体层，从 733 变成 **735**；`SchemaVersion` 仍是 17、系统仍是 46、`Mutation` 变体一个没加，kernel-vectors（50 向量 / 4,086 B）与 world-golden（234 向量 / 33 世界）零 diff，物化哈希 `a41e05b6…` 不变。

四条仓库门禁全部 exit 0：`just verify`（189 段 / 3,616 passed / 9 ignored；contracts 27、studio 83 文件 / 1,224、python 689、ui-class 904/783）、`just test-population`（9 段 / 21 passed）、`just test-replay`（16 + 4）、`just test-e2e-rebuild`（`ready_in=0.67s`）。

### 国库也会花钱了（JOB-0112，2026-11-25）

`docs/11` §19.2 记着一件事：国库只收不支，抽税、罚金、绝户的钱一路进去，再也出不来。货币总量因此守恒，但活人手里的钱只会越来越少——引擎里没有任何东西能把钱从国库送回人群。这一单补的就是这个对侧。

新增 `relief_system`（第 47 个系统，`SystemId 50`，一天一次）：国库里拿出最多两成，按 `EntityId` 升序找「饿度到六成以上、钱包不足 30 文」的活人，每人发 20 文，钱从国库转进钱包。国库不足即停，绝不透支；一分钱不新印，所以 `tests/population/tests/money.rs` 那条「600 tick 内货币总量增长正好为 0」在救济上线后照样通过。

六组对照的存活、出生、死亡、粮食、运量、抽成一**位**没动，只有 `state_hash` 六条全换——注册表多了一个系统，它每个 tick 都写自己的 `SetLastRun`。救济为什么没改读数：触发条件要求「又饿又穷」，而六组世界每人开局一千文、工资与货款在人与人之间流动，饿到六成的人手里通常还有钱。**这是推断**，我们没有逐 tick 统计过发放次数，这条写在 verification 的「未验证」里。

这一单还顺手补了六行测试注释（`logistics_system` 的入仓测试），以及修掉 `docs/03` 里一行重复的表头。

四条门禁全部 exit 0（与 JOB-0113 同树合跑）：`just verify`（189 段 / **3,631 passed** / 9 ignored；contracts 29、studio 83 文件 / 1,234、python 689、ui-class 909 css / 788 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量）、`just test-population`（9 段 / 21 passed，约 94 秒）、`just test-replay`（2 段 / 20 passed）、`just test-e2e-rebuild`（`ready_in=0.68s`）。

### 内容包里的文档也能改了（JOB-0113，2026-11-25）

上一单让内容包能看能管，但包里那 13 份 JSON 还是得用外部编辑器改。这一单补上最后一格：内容包详情里每份文档都能点开、改、保存。

保存不是直接写盘。它按固定顺序过五关：路径必须留在包内（`..` 与绝对路径都拒）→ `manifest.json` 不许手改（摘要由程序算）→ 文件必须已经存在（只改不建）→ 必须是合法 JSON → 在**临时副本**上跑一遍内容包的三关结构校验（结构、物质引用、配方图有没有环）。全过了才把临时目录换上去，换完还要回读核对摘要。任何一关失败，盘上一字节都不变——这比「写完再报错」重要得多。

改完一份文档，`manifest.json` 里那一行的 sha256 与字节数、以及整个包的 `content_hash` 都会重算。也就是说：改包是能骗过校验的唯一办法，而校验正是用来挡住「手改了文件忘了改摘要」的。

这一单**零重钉**：没有动 `crates/world-sim/**`，系统仍是 47 个、schema 仍是 17、内置包摘要仍是 `0fa3e99a…`、kernel-vectors 与 world-golden 零 diff、六组基线一位未变。它改的是数据通路，不是规则。

做不到的也照实说：只能改既有文档，不能新建、删除、重命名；保存不比对打开时的 sha256，所以外部编辑器同时改会静默覆盖；只有纯文本，没有八分区表单。

四条门禁同样全绿（与 JOB-0112 同树合跑，数字见上一节）。

### 规则也能写进世界了（JOB-0114，2026-11-25）

从 JOB-0095 起，货、配方、作品、作物、畜种都是从内容包编进世界的——数据能换。但「一天几 tick」「饥饿涨多快」「一年几天」这些**规则**还是写死在 Rust 常量里，内容包碰不到。这一单把其中十五条搬进 `WorldState.rules`，随存档一起走（schema 17 → 18）。

搬的是：一天几 tick、饥饿涨幅、进食与饱腹阈值、觅食与挪窝阈值、默认税率、一年几天、乡野地块份额、六种货的日采出量、一块地最多几个工人、沙漠降雨、修缮阈值与用料。`WorldRules::default()` **直接引用旧常量**而不是重写字面量——这样「默认规则的世界」与之前是同一个世界，不是我抄错一位数就悄悄变了。

证据就是六组对照：存活、出生、死亡、地点、分地点粮食、运量、抽成一**位**没动，只有六条 `state_hash` 全换（状态里多了一个字段，哈希当然变）。kernel-vectors 的向量数与体积也没变，只有两条信封的 schema 号与两个 blake3 换。

内容包这边加了可选的 `rules` 段，缺省即默认；明显错误的数字会被拒（tick 为 0、份额超 10000、日产量为负、`max_eat_grams` 不为正）。**内置包故意不写 `rules` 段**：内置包字节一变，`manifest.json` 与 `verify.rs` 里硬钉的三个数都得重算，而这一单想证明的是「规则能走数据」，不是「已经换了默认规则」。

没搬完的照实说：生育率与育龄、职业权重、工资份额、贸易抽成与损耗、迁徙门槛、贪污额度、赈济阈值、畜群承载量还是常量（见 `docs/11` §27.1）。也没有规则迁移器——schema 17 的存档读不进 18，跨版本只能新建世界。

### 改文件之前先问一句「有人动过吗」（JOB-0115，2026-11-25）

JOB-0113 让内容包里的文档能改了，但保存时不比对：如果你在外部编辑器里也改了同一份，后保存的会**静默覆盖**先保存的。这不是体验问题，是数据丢失。

这一单让保存带上「打开时的 sha256」。给了摘要就必须与盘上当前摘要一致，否则报 `pack-file-changed-since-open`：整次保存取消、盘上一字节不动、草稿留着，界面给一个「重新读取」把文本与摘要一起刷新。不给摘要仍然能保存——脚本与批量导入需要这条路，但它是兼容路径不是默认路径；空串等同没给，避免上层把「不知道」发成一个永远对不上的摘要。

这一单零仿真影响：不动 `crates/world-sim/**`，不升 schema，不新增导出 DTO，kernel-vectors 与 world-golden 零 diff。

四条门禁全部 exit 0（两单同树合跑）：`just verify`（189 段 / **3,644 passed** / 9 ignored；contracts 29、studio 83 文件 / 1,236、python 689、ui-class 909 css / 788 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量）、`just test-population`（9 段 / 21 passed，约 90 秒）、`just test-replay`（2 段 / 20 passed）、`just test-e2e-rebuild`（`ready_in=0.66s`）。

### 车终于要花时间才能到（JOB-0116，2026-11-25）

以前车一趟运完直接落在目的地：出发地和目的地之间没有「路上」这个事实，一 tick 之内穿过半个世界。JOB-0116 把一趟路拆成两笔：出发那一刻把货装上车、登记「从哪来、去哪、第几天到」，车仍停在出发地；到站那一笔才把它挪过去、卸空、卸进仓或市场。同 region 一天，跨 region 两到三天（按曼哈顿距离算，钳在三天以内）。

燃料与磨损在出发时结算：本地有木炭就烧掉 2%，车况不掉；没炭硬跑就掉 500 点完好度，而完好度低了载重就小，所以掉完好度之后还得把超载那部分货卸下来——这一处是 applier 逼出来的，不是设计出来的。

`SchemaVersion` 18 → 19。物化哈希换到 `d8688a06…`，原因跟以前几次一样：状态里两个 `schema_version` 字段与 `Vehicle` 的字段声明换了字节，而物化出来的世界里一辆车都没有——世界没变，格式变了。六组对照的存活、出生、死亡、分地点死亡与粮食、运量、抽成**一位都没动**，只有六条 `state_hash` 换，因为六组世界里也没有落成的载具，出发与到站两条路径一次都没进。

### 点开一个镇子，看到的是这个镇子的东西（JOB-0117，2026-11-25）

物质页的地点行以前只报「这块地方有几栋建筑」，点进地点面板看到的却是全世界的建筑分组——数字是本地点的，明细是全世界的，两处对不上。JOB-0117 让地点行自带三份只统计自己的分组（建筑按作品种类、田块按作物、畜群按品种），地点面板改读这一份，总览页仍读全世界那一份。孤儿记录（指向不存在的地点）照旧进总量与明细、不进行，所以合计不会因为口径变了两边不等。

顺手补了窄屏：900px 以下每格压成一列、字号与间距降一档，地图里的地名反而放大到 14px，一个计数都不隐藏。这一单零重钉，没有新增导出类型。

四条门禁全部 exit 0（0116 与 0117 同树合跑）：`just verify`（189 段 / 3,652 passed / 9 ignored；contracts 29、studio 83 文件 / 1,239、python 689、ui-class 909 css / 788 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量）、`just test-population`（9 段 / 21 passed）、`just test-replay`（exit 0）、`just test-e2e-rebuild`（exit 0）。

### 东西开始记得自己经历过什么了（JOB-0118 / JOB-0119，2026-11-23）

器物履历这个读口在 JOB-0109 就做好了，但查一个地块、一座建筑、一条矿脉，永远是空数组——不是读口漏读，是物质层根本没往编年里写任何东西：内核的事件校验只认人物、地点、区域、生态与行星，物质六张表里的东西连「是本世界的实体」都不算，六个物质系统也一条事件都不发。

JOB-0118 把这条路打通：`has_entity` 认了物质六张表，`place_of` 补了六个分臂（地块、建筑、田块、畜群、矿脉、载具自己就记着 `location`，事件地点由内核在写入那一刻记下，不事后倒推），施工与维护、耕作、畜牧、开采、运输六个系统开始发事件：落成、修葺、倒塌、收成、添口、出栏、死光、采空、上路、到站，一共十种。payload 只带这件事必需的几个字节（收了多少克、还剩几头、第几天到）。

**创建那一刻仍然不记**：开一块地、开一条矿、开一块田、开一群畜、造一辆车都不发事件。所以一个刚物化出来的世界，查物质实体还是空的——这次是如实写在 `notes` 里的（`coverage` 是 `partial`），不是假装查得到。理由很实在：创建事件一物一次、数量最大，挤的是事件预算，而它几乎不回答「它经历过什么」。

JOB-0119 收拾界面那一半：每个实体行多了一个 `group_code`，和分组行的键逐字对应，于是「作品 3 号」和「作物 3 号」不会再串在一起；地点面板的分组列变成可展开按钮，展开就能看到具体是哪几栋、哪几块，点一个还能查它的履历。顺手给物质层加了逐行解码校验——这一层是唯一会把行拿去下钻的层，少一个字段就会在界面上印出关于世界的假话，所以只有它严格，另外四层仍是浅校验。

零重钉清单：`SchemaVersion` 当时是 19（现已 21）、系统仍 47、物化哈希不变、kernel-vectors 与 world-golden 零 diff。变的只有冲突集（767 → 887，六个系统各多一个 `Narrative` 写面，与已有写者及彼此两两成对）与六条 `state_hash`——六组对照的存活、出生、死亡、地点、粮食、运量**一位都没动**，因为事件只写说明、不改任何计数。

四条门禁全部 exit 0（0118 与 0119 同树合跑）：`just verify`（189 段 / **3,657 passed** / 9 ignored；contracts 29、studio 83 文件 / 1,257 条、python 689 in 19.35s、ui-class 919 css / 798 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量）、`just test-population`（9 段 / 21 passed）、`just test-replay`（2 段 / 20 passed）、`just test-e2e-rebuild`（`ready_in=0.73s`）。

### 世界怎么运转，也开始从内容包里来（JOB-0120，2026-11-23）

JOB-0114 把一天几个 tick、饿得多快、税率多少这类数字搬进了 `WorldState.rules`。这一单把剩下的八类也搬完——**生育与育龄、职业权重、工资份额、贸易抽成与损耗、迁徙门槛、贪污额度、赈济阈值、畜群承载**。三十个字段、两张嵌套表（职业权重与 `hands_for` 阈值），八个系统改成读 `state.rules`，一批纯函数（`wage_weight`、`gain_skill`、`herd_capacity_heads`、迁徙四个、贸易四个）改成必须传规则。

默认值全部**直接引用**被它取代的旧常量，一个数字都没有重写。所以「默认规则的世界」与上一版逐位相同：六组对照的存活、出生、死亡、分地点死亡与粮食、运输四项**一位没动**，变的只有六条 `state_hash`——`rules` 是 `WorldState` 的线格式字段，多三十个整数，字节当然变。`SchemaVersion` 跟着从 19 升到 20，物化哈希与 kernel-vectors 的两条 blake3 重钉，world-golden 的 234 向量零 diff（内置内容包一个字节没动）。

一个设计细节值得单独说：**育龄存年、不存天**。JOB-0114 之后「一年几天」是可配的，如果育龄存成天数，换日历之后十六岁会变成十六年零若干天。所以规则里存 16 与 50 两个年，算的时候用 `days_per_year` 现算，单测用 `days_per_year = 100` 钉住这一点。

每条规则都有「改了就变」的测试：把手艺增长调 0 就不涨、把贪污概率调 0 就一桩也没有、把赈济预算调 0 就不发钱、把畜群承载分母从 500 调到 250 同一块牧场就多养一倍。内容包一侧也补了两条：写错的数在装载期被拒（七种，报错里点名），写了什么就能读出什么。

`四条仓库门禁全部 exit 0：`just verify`（189 段 / **3,670 passed** / 9 ignored；contracts 29、studio 83 文件 / 1,257 条、python 689 in 24.15s、ui-class 919 css / 798 jsx、kernel-vectors 50 向量 / 4,086 B、world-golden 234 向量零 diff）、`just test-population`（9 段 / 21 passed）、`just test-replay`（2 段 / 20 passed，16 + 4）、`just test-e2e-rebuild`（`E2E SMOKE: PASS`）。`
下一批优先级：**①CAP-116 发布链剩下的三条**（无代码签名、无自动更新服务器、真实版本差升级；**安装包字节可复现由 JOB-0049 关闭、便携包由 JOB-0050 关闭、真实旧二进制回滚由 JOB-0051 关闭**——后者不再改写快照头字节，而是编译 `9db8060` 自己的代码去拒绝当前世界）；**③给已有库补 UI 与接线**（**当年那 18 条已注册 IPC 现已全部有调用点**（宿主当前注册 42 条）：JOB-0052 接通建卡、JOB-0053 接通世界导入导出 / 命盘导出 / 卡片导出导入 / 世界卡导出；剩下的是**真实 IPC 端到端测试**（面板都只对着桩测）、原生文件选择器、删除制品，以及诊断面板与 `.wcdiag` 导出、模型下载 UI、物化桥进 `app-api` 这些更深的接线）；**④人口扫描**：第四种开关组合（`forage_only`）与跨 seed 扫描已由 JOB-0054 补齐，并发现既有贸易断言是 seed 依赖的（seed 4 上贸易救不了任何人）；剩下的缺口是**只测 `realistic_earth`、只测 5 个 seed、seed 4 的死因是推断而非仪器化**。已交付的部分能力（跨区贸易、Job Object、命盘导出、MCP、模型下载、叙事读路径）不在此列——它们只等 UI 与调用点。**JOB-0055 已把「后端完备、零调用点」这一类收掉三条**（模型下载面板、诊断资源采样、货币通胀纯 fold），并记录集成时抓到的 6 个缺陷，其中两个是架构级的。**CAP-096 与 CAP-117 不在优先级里**：前者要真实图像/TTS 端点才能取证「密钥安全、超时、离线提示」，后者需求本身未确认。（JOB-0056/0057 修的三处不算能力推进：`.tmp` 与构建体积已收口；CAP-115 的字段改名为 `window_seconds`，真实进程年龄需要 `unsafe` 而全仓只有 `process-guard` 可碰；CAP-044 的运力常量已按真实入口标定，**瓶颈是农业不是运输**——92% 的 tick 根本没有余粮，需求是供给的 2.6×。）**JOB-0058 给长跑臂补上了它一直缺的日志预算**：`census` 循环现在每个游戏日调一次 `retention::prune(DERIVED_KEEP)`（不是每 tick——`retention::plan` 要遍历整个日志，每 tick 会让 census 变成 tick 的平方），报告新增 `events_kept` / `events_peak`；五条臂的 `state_hash` 随之重钉，而**计数器逐项未变**（未裁剪对照跑的哈希与旧基线逐位相同），所以一条 band 都没动。**JOB-0059 是第一次把八个单元真并行**：`app-api` 新增五层读模型（`views/`，缺口信号分五态、每层用该 crate 自己的解码器只做计数）、`process-guard` 关掉 assign 窗口并钉住 `creation_flags` **覆盖不累加**这条地雷、训练侧流式校验把 100,000 行峰值工作集从 119.5 MB 压到 40.8 MB、`census` 新增默认关闭的 `--nature on` 臂。**两条旧结论被推翻**：变卦与梅花易数其实早已实现（我在 `docs/11` 写错了，本批用真跑旧 TS 引擎逐位验证过），自然层的 1.63× **不是每 tick 变贵**，是它让两倍的人活着（按每活人每 tick 折算 2.20 vs 2.01 µs，都在噪声内）。**JOB-0060 把 `views/` 从「写完没人调用」推到「有 IPC 可达」**：新增宿主命令 `world_layer_view`（第 19 条），契约由生成器扩面到 63 个 `export type`（旧 18 个逐字节未变）；`apps/studio/src` 里仍没有 `invoke` 调用点，所以这一步证明的是**可达**不是**可见**。侧车同时进了 kill-on-close 的 job 对象，而 `CREATE_NO_WINDOW` 用「子进程必须不继承我们的 437 代码页」这条内核行为钉住——`creation_flags` 是覆盖不累加的，换 API 时一次 `flags=0` 就会让每次启动弹控制台。训练侧 `eval` 从 placeholder 改成真测量（schema 一致性、重复、跨 split 重叠、脱敏残留、长度与 token 预算），`progress` 改从档案与数据集测量。波 C 第一批已落地（JOB-0061）：五层的读模型终于有了消费者——`apps/studio/src/views/` 十三个文件、十五个面板把 `world_layer_view` 接上了界面，契约类型从 `packages/contracts` 的生成物导入而不手写，覆盖判定逐字复刻后端的优先级（“日志被裁剪掉”与“什么都没发生”在界面上是两种不同的东西）；同一批里审批队列也有了自己的文件（`<data_dir>/agent/agent.sqlite`）与三条宿主命令。**边界检查在这一步捕到了一个真错**：`agent.sqlite` 原先被登记在 `agent-runtime` 名下，而那个模块是 `io_free`、且规则禁止 `rusqlite`——于是归属迁到全仓唯一允许持 SQLite 句柄的 `world-store`，而不是把检查弄松。

**波 C 第二批（JOB-0062）** 把两条"写完没人能按"的路接上了：世界卡的导入补进宿主第 26 条命令（`import_world_card`，`source` 是**目录**不是文件——导出写 `…/cards/world-card/`，导入吃同一个目录；跨世界的卡在写任何东西之前就按 `card-world-mismatch` 拒掉），物化桥从 `tools/dev/worldctl` 收口进 `crates/app-api::materialise`，CLI 只留退出码映射与错误文本剥离这两件属于 CLI 的事。搬家用三个真实入口取证：`census` 的 `34dd030b…`、`worldctl new --seed 1` 的 `7001141b…`、`--seed 7 --name Vespera` 的 `144948d0…` 前后逐字节相同。同一批还修掉一个 C3 报过两次却叫不出名字的宿主 flake：诊断开关是**进程级** `AtomicBool`，两个测试并行时一个关它、另一个断言它开着——现在两测试共用一把锁并在 `Drop` 里恢复原值（断言 panic 也不会把诊断留在关闭态），变异取证是"去掉锁第一次运行即复现同一条红"，修后连跑 30 次全绿。

### 开局可以选规则集了（JOB-0121，2026-11-23）

前两单把「世界怎么运转」搬进了内容包，但一个包只有一套规则。这一单给内容包加了 `templates/rulesets.json`：包作者写若干套命名预设（`id` / `name_zh` / `rules`），建世界时点名一套，规则按「默认值 → 包的 `rules` 段 → 预设的 `rules` 段」三层叠加。内置包给了两套——`standard`（空段，等于不选）与 `harsh`（饿得快一倍、赈济只给十块）。

不点名预设时生成的世界与上一版逐位相同（除了 `WorldState` 末尾多一个 `world_ruleset: None` 与升到 21 的 `SchemaVersion`）；点名的预设不存在就报错并列出可用的 id，不悄悄退回默认。预设 id 只允许小写字母、数字与连字符，重复与空白 `name_zh` 在装载期就被拒。

界面这一半是子代理交回之后补做的：打开一个内容包时，建世界表单会读它的 `templates/rulesets.json`，
把可点的预设列成下拉框（首项「不选」= 按包自己的 `rules` 段）；老包没有这份文档时下拉框只剩「不选」，
建世界照常。解析器 `apps/studio/src/content/rulesets.ts` 是纯函数，六条用例钉住「宁可少列、不可瞎列」；
面板与传输层另有四条，钉住「选了 `harsh` 就带 `ruleset: 'harsh'`」与「读失败不影响建世界」。

**R57（2026-11-30）** 按 R41 方案 B 给 `docs/15-144-grid-audit.csv` 加第 16 列 `subcells`：只有 `S6-E7` 非空，写成 `E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2`；整格 `project_level` 仍取最低子格 D2，144 行与 8×18 对称性不变。审计脚本新增 `1c-subcells`，`node jobs/grid-audit-v2/verify-grid-audit.mjs` 到 **16 PASS / 0 FAIL**；分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。

**R58（2026-11-30）** 给宇宙层 `S0`–`S5` 做终局台账：`jobs/r58-universe-grid-ledger/universe-ledger.csv` 覆盖 108 行（16 列，含 44 个 N/A），统计 **57 D1 + 7 D2 + 44 N/A**；7 个 D2 是六个 `E13` 运行/存档/网络与 `S5-E9` 行星水账，57 个 D1 分目录/参数事实 20、产品层 25、行星机制 9、明确不做 3。`docs/16` §3 的“64 格宇宙层 D1”改为 **57 D1 + 7 D2**；不升级/不降级/不改 `docs/15` 等级，`node jobs/r58-universe-grid-ledger/verify-ledger.mjs` = **9 PASS / 0 FAIL**。

**R59（2026-11-30）** 补 OPEN-48 的 Studio/Tauri 半边：`app-api::command::record_command_history` 在 `workspace::advance_of` 的 `advance_requested` 保存成功之后读 `WorldSession::command_history()`，用 `world_store::CommandLog` 读旧日志、按 `command_id` 去重建集合后追加 `<world>/inputs/commands.wcin`；被拒绝命令也记，没有命令的推进不创建文件，日志读/写失败返回 `INTERNAL` 且不回滚已保存的 tick。真实 `studio-host.exe` + WebView2 经 Tauri IPC 在 tick 0 提交 `order_being` 时日志不存在，推进到 tick 1 后 75 字节、`6d18cf34…`；同 id 重试再推进到 tick 2 仍是 75 字节、`e6003bc3…`；跨进程 `worldctl replay --to 1 / --to 2` 均 `first_divergence=null`，移走日志后 tick 1 分叉到 `8eea7723…`、exit 1。不改 schema/快照/RNG/命令裁决；OPEN-48 仍剩日志分段、保存/日志原子性、跨进程幂等与权限分级。**R60（2026-11-30）** 补 OPEN-48 的跨进程幂等：`world-sim::command::DUPLICATE_COMMAND`；`WorldSession::submit_command` 在 `history_injected` 且历史已有同 `command_id` 时返回拒绝，不重新裁决、不排队、不写事实；`app-api::catalog::open_world_session` 与 `worldctl player_command` 打开后读 `inputs/commands.wcin` 并 `attach_command_history`，日志损坏拒绝打开。真实 CLI `.tmp/r60-e2e`：tick 1 `9545cefa…`，同 id 第二次 exit 1 / `DUPLICATE_COMMAND` / 世界仍 tick 1；换新 id 到 tick 2 `61c8e527…`，`replay --to 2` `first_divergence=null`；全量 4,127 passed、六臂不变。OPEN-48 仍剩日志分段、保存/日志原子性、跨进程不持久化原裁决结果与权限分级。

**R61（2026-11-30）** 补命令日志的只读诊断：`world-store::input_log` 新增 `CommandLogStatus`/`CommandLogReport` 与 `CommandLog::inspect()`，`worldctl info.command_log` 报 `missing`/`ok`/`truncated`/`invalid`、`bytes`、`records`、唯一/重复 `command_id`、首末 `issued_at_tick`、`unparsed_bytes` 与可读 `error`；`duplicate_command_ids` 最多列 16 个不同值，计数不封顶。`load()` 的严格拒绝完全不变，坏日志仍被 `worldctl command` 与 Studio 拒绝；只观测、不修复、不截断；R62 已把日志改成分段，但诊断本身仍不合并段。真实 `.tmp/r61-e2e`：正常日志 75 字节、tick 1 `80a83e23…`；追加 1 字节后 `status=truncated`、`records=1`、`unparsed_bytes=1`、错误“记录长度字段被截断”；10 字节坏魔数副本 `status=invalid`、`header_ok=false`、`records=0`、错误“魔数不匹配”，三种 `info` 都 exit 0 且世界 tick/hash 不变，坏日志 `worldctl command` 仍 exit 1。全量 **207 段 / 4,127 passed**，六臂六条哈希与 R60 逐位相同。**R62（2026-11-30）** 把命令日志改成活动段 + 归档段（超过 1 MiB 轮转为 `commands.NNNNNN.wcin`，`load()`/`inspect()` 按段号聚合），并把顺序固定为「日志 → 推进 → 保存」；日志写失败时世界不推进，日志领先快照时只注入 `issued_at_tick < 快照 tick` 的记录。真实 `.tmp/r62-e2e`：tick 0 `6d332a70…` → tick 1 `caaa5798…`、活动段 75 字节、`replay --to 1` 匹配；改名成 `commands.000001.wcin` 后 `info` 仍 1 条，再发命令到 tick 2 `7ec96cb6…`、两段 150 字节 / `records=2`、`replay --to 2` 匹配；只读日志副本 append 失败 exit 1、世界仍 tick 1。OPEN-48 仍剩跨进程原裁决结果与权限分级。