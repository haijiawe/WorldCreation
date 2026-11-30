# 14. 执行规范 v2（Rust 仓当前口径）

> 状态：生效（2026-11-25 起；R0–R66 主线批次已收口，最近一批为 2026-11-30 的 R66 多 seed 矩阵；R32 已由 R45 恢复收口）
> 当前基线：`SchemaVersion` **38**、`GeneratorVersion` **4**、15 个 crate、52 个出货系统、**207 段 / 4,138 passed / 9 ignored / 1 filtered**（2026-11-30 R66 全量实测，exit 0；R40 为 206 段 / 4,004，R43 新增 `command_replay` 2 条与 `input_log` 5 条，R46 新增 `civil_water` 5 条，R47 新增文明法 9 条，R48 新增 `soil` 7 条，R49 新增 `ecology` 10 条，R50 新增规则集编译 9 条、格式迁移 9 条与导入集成 2 条，R51 新增合法性 9 条、政治系统 6 条、遵从抽税 1 条与变更/命令 2 条，R52 新增舆论 10 条、舆论系统 9 条、信任修正 1 条、审查载荷 1 条与注册表/金样换钉，R55 新增折叠窗口失败夹具 3 条，R56 新增二分等价性 1 条，R59 新增 Studio 命令日志 2 条，R60 新增跨进程重复 id 2 条，R61 新增 `input_log` 6 条与 `worldctl` 2 条，R62 新增 `input_log` 4 条与 `app-api` 日志失败 1 条，R63 新增 `decision_log` 3 条、`access` 2 条与 `app-api` 原裁决/角色 2 条，R64 改出生性别桶（净增 1 条），R65 新增 CFR/MMR-NMR 2 条，R66 新增 session 调用边界 1 条；R57/R58 只改矩阵/台账，不增测试）
> 上位文件：`docs/13-world-engine-core-rewrite.md`（为什么改、改哪些、R0–R66 批次与状态）
> 本文件回答：每一批怎么做、怎么证明、什么情况算没做完。
> 历史文件：`docs/03-implementation-plan.md`（JOB-0000–0122 交付记录，不再追加）
> 设计原件：`docs/design/world-engine-20261124/`（只读参照；其中的 Python P0.4 不是本仓运行结果）

## 0. 一句话

**先有格，再有码；先有账，再有数；先有回放，再说完成。**

这三句对应三道门：

1. **格**：新系统必须先有设计格（`S<尺度>/<E系统>`）与目标 D 级，只有 CAP 不允许开工。
2. **账**：新增物理量必须有单位、来源、闭合账；水、货物、钱、能量都要能说清“从哪来、到哪去、损耗多少”。
3. **回放**：同构建 + 同快照 + 同输入日志必须同哈希；声称 D3 还要能回答“第 N 天为什么”。

## 1. 当前状态（2026-11-29）

| 批次 | Job | 状态 | 证据 |
|---|---|---|---|
| R0 设计基线入库 | R0 | 已收口 | 设计包 71 文件 / 5.3 MB；`AGENTS.md` §0 已纠错；入口链接 `Test-Path` 12/12 |
| R1 数据溯源与水量单位 | R1 | 已收口 | `cargo test -p world-domain` 95+5 通过；`fmt --check` 0；`clippy` 0（放行一条既有 lint）；`cargo check -p world-sim` 0 |
| R2 S0–S7 种子链 + provenance + 144 格 CSV | R2 | **已收口** | `GeneratorVersion` 3；金样 234 行里 186 行重钉；出口「改任一层 seed 下游必变」由三条测试证明 |
| R3 10 km² 水文核心 | R3 | **已收口** | 25 条测试；水账误差 0 µm；仅 0.735 一个实测常数 |
| R4 水文接入 world-sim | R4 | **已收口** | 当时 schema 22（后续 R5a→23、R6→24）；365 日水账容差 0；「缺水事件可查」已由 R5a 的 `worldctl explain` 与 R5b 的 `water_chain` 落地 |
| R5 语义回放 | R5a / R5b | **两半都已收口** | R5a：参数包进 schema 23、`caused_by` 三类、归档 v3、`worldctl explain`。R5b：作物接水，六环全通；**当时水账无跨日蓄水**（365 天实测零产流 65%、满足率双峰、部分供给 0 天），已由 R8 蓄水与 R9 的 1:1 重标处理（见下） |
| R6 100–1,000 智能体 / 水网 / 市场 | R6 | **已收口** | schema 23→24（`WorldState` 追加 `water`）；产流接住并汇总到 25 块子流域；365 天零容差闭合；市场不做订单簿（需求侧无载体），改做判据加固 |
| R7 SEIR/生境 + S0–S2 宇宙 | R7a / R7b | **SEIR 与 S0–S2 已收口；生境斑块判定不做** | SEIR facts-only A′ 不升 schema；S0–S2 进 `WorldOutput`，`GeneratorVersion` 4；生境四条依据不足，不占一次升版（`SchemaVersion` 25 后来给了 R8，见 `docs/13` §R7） |
| R8 水账跨日蓄水 | r8-water-storage | **hand_back**（物理账已落地；R8 时默认场景「部分供给」仍 0 天，R9 后许可成为约束才出现） | `SchemaVersion` 25；日账 `runoff − abstracted − to_channel == ΔS` 365 天容差 0；零水日 238→0、单日收成下限 0→600 g；库容锚点与 OPEN-34 待裁决（`docs/11` §3.0） |
| R9 食物与水 1:1 重标 | r9-food-economy-1to1 | **partial**（红项由 R10 收掉） | 一块 2,000 份额地（14.29 公顷）一季 85.7 吨、71,429 m³ 水、养 1,428 人；`food_capacity_of` 改为 `降水mm × 734 / 1000`；承载量 4×10⁶ → 3.5×10⁹；`world-golden` 与六臂基线当时红，R10 已重钉 |
| R10 `food_capacity` 语义统一 | r10-food-capacity-semantics | **ready** | 20 倍矛盾解除；`GRAIN_CAPACITY_PER_RESIDENT` 8→73；`just verify` exit 0，196 段 / 3,824 passed；六臂 alive 1,783–2,751 |
| R11a Alptal 数据回读 | r3-alptal-calibration-readback | **已收口** | 48 年 CSV + 事件 A 进测试；中位数 = 0.735、事件 A 0.7551；仍 D2，不是 D3 |
| R11b 默认日雨现实标定 | r11b-rain-calibration | **已收口** | 572‰ / 21 mm；反解公式年雨 2,296.58 mm（−0.05%）、湿润日 57.2%；R11b 实现曾在微米区间抽，R11c1 修正；六臂计数未动、哈希与粮食重钉；仍 D2，不是 D3 |
| R11c1 默认日雨湿干持续 | r11c-rain-persistence | **已收口** | 256 天分块二态 Markov，743‰/333‰；湿日 56.43%、平均连旱 2.99 天、平均湿段 3.87 天；六臂计数/粮食/运输未动，只换哈希；仍 D2 |
| R11c2 季节分布 + 极端尾 | r11c2-rain-seasonality | **已收口** | 逐月初始/转移 + 160 桶经验强度；240,000 天逐月湿日 48.59–67.86%（±3pp）、P99 60.00 mm、最大 160 mm、年雨 2,320.4 mm（+0.99%）；六臂计数未动、只换哈希；仍 D2 |
| R11c3 36 天长旱尾 | r11c3-drought-tail | **已收口** | 15–36 天经验风险表；240,000 天最大连旱 36 天、平均连旱 3.01 天、湿日 56.20%；六臂 1,000 tick 未触发，哈希与计数逐位未变；仍 D2 |

**2026-11-29 更新（R23）**：当前仓 `SchemaVersion` **27**、`GeneratorVersion` **4**、15 个 crate、49 个出货系统，`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 实测 exit 0，**201 段 / 3,899 passed / 9 ignored / 1 filtered**。R23 把 `seir.died` 并入死亡账本：SEIR 仍只写事实、不碰 `Being.alive`；`AgingSystem` 在下一个日界扫描已提交的 `seir.died`，对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died` 与 `being.death_cause=Disease(6)`，同一 subject 只收口一次。默认 28 人 8,760 tick `state_hash=8e8aa361…`、28 alive / 28 being / 0 出生 / 0 死亡；`event_feed` 4,102 条、`seir.census` 102 条，实时窗口内 `seir` 转移与 `being.died` 均为 0；补审 `narrative-archive.bin` 5,599 条里有 6 条 SEIR 转移（2 例轻症，0 条 `seir.died`），所以默认一年有 2 例轻症、0 疾病死亡，收口路径由 `aging_system` 单元夹具证明，不能声称默认年已发生疾病死亡；`replay --to 8760` `ticks_compared=8760`、`first_divergence=null`。不改 schema/快照/RNG/tick/死亡载荷；不新增系统。`CAP-050` 仍 D2、`S6-E7` 仍 D2；一天延迟、疾病概率/医疗/接触网络仍未做。完整门禁见 `jobs/r23-seir-death-ledger/gates.txt`。

**2026-11-29 更新（R31）**：当前仓 `SchemaVersion` **31**、`GeneratorVersion` **4**、15 个 crate、**50 个出货系统**（本批不升 schema、不加系统）。R31 新增玩家命令通道 `SYSTEM_PLAYER_COMMAND=1002`（1000 提案 / 1001 AI / 1002 玩家），三条定长 payload（`set_market_tax` 19 B、`treasury_grant` 25 B、`order_being` 18 B），固定裁决顺序与 10 个拒绝码，`command.accepted`/`command.rejected` 审计事实（actor `User`、caused_by `Command`、≤512 B），会话内幂等；入口 `app-api::command`、`player_command`（Tauri）、`worldctl command`、Studio `CommandPanel`。真实 28 人 seed 1：税 800 → tick 2 `d236805e…`、拨款 100 → tick 11 `c13f8a1e…`、forage → tick 12 `a7634dad…`、一年 `31e0966f…`（28 alive/28 being、treasury 1708、14 市场 1×800/13×500）；无命令一年 `e15625d4…` 与 R30 逐位相同。`cargo test --workspace --all-targets --jobs 2 -- --skip ... --test-threads=2` **201 段 / 3,953 passed / 9 ignored / 0 filtered**；`docs/15` 的 `S6-E12`/`S7-E12` 升 D2（D1 75 / D2 25 / N/A 44）。

**2026-11-29 更新（R30）**：当前仓 `SchemaVersion` **31**、`GeneratorVersion` **4**、15 个 crate、**50 个出货系统**（本批不加系统、不升 schema）。R30 第一次把 28 人 seed 1 世界跑到 **87,600 tick（十年）**：10 段 × 8,760 tick 的跨进程分块（每段新进程、重新加载、重建 `Narrative.history`、校验归档链、保存）与一次进程内分 9 批 `advance`（只保存一次）得到**逐位相同**的 `state_hash=05cc9d7a…`、`events=544,485`、`mutations=17,529,356`、`archive_bytes=9,131,407`，只有 `generation` 不同（11 vs 2）。十年世界 27 alive / 30 being（2 出生、3 死亡，年龄 92/94/93）、7 城 / 14 地点、`health` 4 免疫 / 0 活跃 / 0 疾病-孕产妇-婴儿死亡；归档 100,835 条 / 9.13 MB（约 90.6 字节/条），`history_records` 与 `archive_records` 一致。分块世界 `replay --to 87600` 为 `first_divergence=null`、`ticks_compared=8760`（只覆盖最后一年，因为快照只保留最近两代）。档案读取新增 `world_store::archive::MAX_ARCHIVE_RECORDS=1_000_000` 与 `ArchiveError::TooManyRecords { found, limit }`：`read_all_limited` 在 `std::fs::read` 之前用头部计数判断，超限不分配；只收紧不放大；不改 `FORMAT_VERSION`、不进快照、**不截断 `Narrative.history`**（30 多个折叠读取者依赖全历史，截断会破坏 one-shot 与分块的哈希一致，见 `docs/09` OPEN-47）。`worldctl info` 追加 `archive_records`/`archive_bytes`/`history_records`。性能：十年分块端到端 **1,175.30 秒**（单段 29.4–177.3 秒，峰值 48.5 MB），一次进程 **2,567.62 秒**（2.18 倍，峰值 146.7 MB），逐批 CPU 从约 100 秒/10,000 tick 涨到约 290 秒/10,000 tick；口径是进程端到端，见 `docs/10` §4.2。全量 201 段 / 3,934 passed / 9 ignored / 1 filtered；网格 PASS 15 / FAIL 0（D1 77 / D2 23 / N/A 44，`S6-E13`/`S7-E13` 仍 D2、`S6-E15` 仍 D1）。完整门禁见 `jobs/r30-multi-year/gates.txt`。

**2026-11-29 更新（R29）**：当前仓 `SchemaVersion` **31**、`GeneratorVersion` **4**、15 个 crate、**50 个出货系统**（本批不加系统）。`WorldState` 末尾追加 `health: Health { immunity_until: BTreeMap<EntityId,u32> }`；schema 30→31，`world-store` 只支持 31、30 及更旧拒绝，无 migrator。免疫 180 天写入状态，SEIR 只避开当前活跃病例与未到期免疫者；无活跃病例的日界按 0.5%/日抽引入；分年龄 CFR 五档 `[10,2,5,15,60]` bp，每地点医疗容量 1–5 位（按 `life::medical_level(food_capacity)`），在治病例 CFR ×40%；暴露同一 change set 减精力 1,500bp；孕产妇死亡 `Maternal=8`（MMR 5/100000、年龄乘数）与婴儿死亡 `Infant=9`（NMR 2.4/1000 折日）进 `AgingSystem` 死亡账本。`HealthView`/`ClinicRow` 只作为 `app_api::state_view::health` 模块级投影与 `worldctl info.health` 输出，不加入 `StateLayerKind` 第六层、不做 Studio 新面板。真实 28 人 seed 1 初始 `e94e0d14…`、一年 8,760 tick `e15625d4…`、28 alive / 28 being / 0 出生 / 0 死，`health` 全零，归档 8,674 条无 SEIR 记录；1000 人 seed 20261129 初始 `666e6d89…`、1,000 tick `645f9d1f…`、1001 being / 986 alive，`health` 41 活跃病例（33 暴露 + 8 感染）、98 免疫、1 在治，疾病/孕产妇/婴儿死亡 0；两档 replay `first_divergence=null`。事件/变更计数：28 人 54,839 / 1,856,564（R28 54,845 / 1,856,570，−6/−6），1000 人 7,843 / 4,402,081（R28 7,829 / 4,403,465，+14/−1,384，后者未逐系统归因）。`just test-population` **170.4 秒** exit 0，六组计数、逐地点死亡、粮食、运输逐位未变，只重钉六条 `state_hash`；全量 201 段 / 3,933 passed / 9 ignored / 1 filtered。`S6-E7`/`CAP-050`/`CAP-053` 仍 D2、`S7-E7` 仍 D1；OPEN-44 只收窄疾病/医疗 v1。完整门禁见 `jobs/r29-disease-medical/gates.txt`。

**2026-11-29 更新（R28）**：当前仓 `SchemaVersion` **30**、`GeneratorVersion` **4**、15 个 crate、**50 个出货系统**（本批不加系统）。`Physical` 末尾追加 `cities`，`City{id, region, name, founded_tick, locations, reference}`；schema 29→30，`world-store` 只支持 30、29 及更旧拒绝。每 region 一城、城市覆盖该区全部地点；默认 28 人与 1000 人世界都是 **7 城 / 14 地点**。`GeographyView.cities`、`CityRow`、`LocationRow.city/city_name`、Studio 城市表与 `worldctl info city_count` 已接。现实参照只有 `geo.rs` 的 15 个气候代表城市（整数微度、明确“不是世界坐标”），没有真实行政区/高程/城市政府/边界/财政。真实 28 人初始 `d1698d50…`、一年 `30d50da0…`（28 alive / 28 being），1000 人初始 `8d5a0f96…`、1,000 tick `0ca40d8c…`（1001 being / 986 alive），两档 replay `first_divergence=null`；事件/变更计数与 R27 逐位相同（28 人 54,845 / 1,856,570；1000 人 7,829 / 4,403,465），只有 `state_hash` 因 schema+`cities` 换新。`S6-E1`/`S7-E1` 升 D2（城市层），真实地形/路程仍缺；OPEN-46 只收窄“有无 City”。完整门禁见 `jobs/r28-city-hierarchy/gates.txt`。

**2026-11-29 更新（R27）**：当前仓 `SchemaVersion` **29**、`GeneratorVersion` **4**、15 个 crate、**50 个出货系统**，`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 实测 exit 0，**201 段 / 3,914 passed / 9 ignored / 1 filtered**。`Society` 末尾追加 `marriages` 与 `guardians`，schema 28→29，`world-store` 只支持 29、28 及更旧拒绝；`FamilySystem`（id 53，`ResolveDomains`，日频）注册为第 50 个系统，按同地点、成年、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁稳定贪心配对，每户每日最多 16 段；`AgingSystem` 在死亡当 tick 结束婚姻，其它死亡通道由 `FamilySystem` 兜底；孤儿优先同户最年长成年在世监护人；遗产按“有效配偶 → 子女 → 同户存活 → 同地点存活 → 国库”第一非空层独占。真实 28 人初始 `fe7df288…`、一年 `201b1313…`（25.43 秒、28 alive / 28 being、1 段有效婚姻、3 个孤儿监护人、28,000 文守恒），replay `ticks_compared=8760` / `first_divergence=null`；1000 人初始 `9a902d11…`、1,000 tick `4a7bec7c…`（8.00 秒、1001 being / 986 alive / 462 户、247 段有效婚姻、202 个孤儿 / 163 个有监护人、1,000,000 文守恒），replay `ticks_compared=1000` / `first_divergence=null`。六臂 `just test-population` **170.7 秒** exit 0，alive/births/deaths、逐地点死亡、粮食、运输逐位未变，只重钉六条 `state_hash`；注册表冲突集 927→964。`CAP-120`/`CAP-121`/`S6-E7` 仍 D2；OPEN-45 只收窄基础婚姻/监护/继承，离婚/再婚/收养/遗嘱/遗产税/户主/住址/迁出/分家仍 OPEN。完整门禁见 `jobs/r27-family-v1/gates.txt`。

**2026-11-29 更新（R26）**：当前仓 `SchemaVersion` **28**、`GeneratorVersion` **4**、15 个 crate、49 个出货系统，`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 实测 exit 0，**201 段 / 3,905 passed / 9 ignored / 1 filtered**。`Society` 末尾追加 `households: BTreeMap<u32, Household>`（户号、成立 tick、成员表含死者），schema 27→28，`world-store` 只支持 28、旧快照拒绝；开局 28 人 14 户/1000 人 462 户与 R22 一致，新生儿在 `SetBeingBirth` 落地时入籍，R24 摘要优先读实体成员表、旧状态回退台账。真实 28 人初始 `926e947b…`、一年 `9c5e244b…`、28 alive / 28 being、replay `ticks_compared=8760` / `first_divergence=null`；1000 人初始 `18eaa3c8…`、1,000 tick `8f11bf47…`、1001 being / 986 alive / 462 户、1,001 行全部有摘要。六臂计数/逐地点死亡/粮食/运输逐位未变，只重钉六条 `state_hash`；`just test-population` 165.0 秒 exit 0。`CAP-121`/`S6-E7` 仍 D2；OPEN-45 只解决实体/成员表，户主/住址/婚姻/抚养/继承仍 OPEN。完整门禁见 `jobs/r26-household-entity/gates.txt`。

**2026-11-29 历史记录（R25 口径）**：分年龄生育形状落地。`aging::FERTILITY_RATE_PER_MILLION_PER_YEAR` 取 UN WPP 2024 瑞士 7 段年龄别生育率（15–19 1.5‰、20–24 19.7‰、25–29 72.1‰、30–34 111.0‰、35–39 68.0‰、40–44 15.3‰、45–49 1.4‰），母亲从“同地点育龄女性按 id 轮流”改为按权重抽签；**总出生率仍由 9‰/年锚点决定**，不把 TFR 1.44/1.29 替换世界总生育率。父亲仍按 `day_index+slot`，无婚姻/户实体。无年龄台账用显式回退权重 50,000；只有一个候选直接选；权重全零退回旧顺序；多候选时复用“本地点本 tick 已出生”的条件抽签，不新增 RNG 抽取。无 schema/快照/线缆/UI 改动。六臂 1,000 tick 六条哈希、alive/births/deaths、逐地点死亡、粮食、运输逐位未动（births 全 0）；全量 Rust **201 段 / 3,904 passed**。默认 28 人 replay 8,760 tick `8e8aa361…`、`first_divergence=null`；真实 1000 人一年 8,760 tick **112.36 秒**、`4e053372…`、995 alive / 1,010 being / 10 出生 / 15 死（10 位母亲 21–40 岁，30–34 段 4 人，15–19 与 45–49 各 0）。`CAP-050`/`S6-E7` 仍 D2，OPEN-44 只部分解决。

**2026-11-29 历史记录（R24 口径）**：`BirthRow` 追加只读 `household: HouseholdSummary | null`，由同一批 `BirthRecord` 派生同户成员数（含死者）、存活数、推定户主（存活成员中出生日最早）与存活成员当前最常见地点；`alive_count=0` 时 head/location 全 `null`。不改 schema/快照/RNG/tick/状态写者，不新增 `ProjectionView`；不是 `Household` 实体、户主/成员表/住址/婚姻/继承。默认 28 人同 seed 一年 `state_hash=8e8aa361…`（与 R23 逐位一致）、28 alive / 28 being / 14 location；`being_list` 28 行全部有摘要、14 户、每户 2 人，响应 19,826 字节。全量 Rust **201 段 / 3,900 passed**；Studio typecheck、69 条定向测试、全量前端 84 文件 / 1,279 条、契约包 30 条见 `jobs/r24-household-summary/gates.txt`。`CAP-050` 仍 D2、`S6-E7` 仍 D2；OPEN-45 只标“户摘要投影已补，实体/婚姻/继承仍 OPEN”。

**2026-11-29 历史记录（R22 口径）**：当前仓 `SchemaVersion` **27**、`GeneratorVersion` **4**、15 个 crate、49 个出货系统，`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 实测 exit 0，**201 段 / 3,897 passed / 9 ignored / 1 filtered**。R22 在 `BirthRecord` 末尾追加 `household_id`（0 = 未立户），开局既有居民按地点切固定尺寸出生户，新生儿优先继承母亲户；`BirthRow` 与 Studio 出生列显示“户 N（M 人）”，只统计同户存活者。真实 28 人 14 户、3 人 3 户、1000 人 462 户，1–4 人/户。`CAP-121` 登记 D2、`S6-E7` 仍 D2；这不是 `Household` 实体、户主/住址、婚姻或继承。`just test-population` exit 0，六臂计数/逐地点死亡/粮食/运输逐位不变，只重钉六条 `state_hash`。完整门禁见 `jobs/r22-birth-household/gates.txt`。

**2026-11-29 历史记录（R21 口径）**：当前仓仍是 `SchemaVersion` **26**、`GeneratorVersion` **4**、15 个 crate、49 个出货系统，`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` 实测 exit 0，**201 段 / 3,893 passed / 9 ignored / 1 filtered**（本机当前会话无 `--jobs 2` 时曾因宿主页面文件/commit 压力报 `os error 1455`，低并发复跑全绿；见 `jobs/r21-birth-projection/test-all.txt`）。R21 把 R19 的 `BirthRecord` 接进 `being_list`：`BeingRow` 末尾追加 `birth: BirthRow | null`，正式 28 人 28 行全部有性别、整岁、四柱、五行与出生时分；没有台账的 `census`/诊断状态为 `null`，Studio 显示“未登记”。只读投影，不改 schema/快照/RNG/tick。`CAP-120`/`S6-E7` 仍 D2；家庭/户、婚姻、继承与真实城市/地区仍未建。

**2026-11-29 历史记录（R20 口径）**：当前仓是 `SchemaVersion` **26**、`GeneratorVersion` **4**、`crates/` 下 15 个 crate、**49 个出货系统**、**201 段 / 3,892 passed / 9 ignored / 1 filtered**（`cargo test --workspace --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names` 实测 exit 0；跳过项是宿主注入 `SBOX_SHARED_DATA_NAME` 的 `mcp-client` 环境白名单用例，与 R20 代码无关；clippy/fmt/boundary/golden/grid 见 `jobs/r20-start-population/gates.txt`；人口六臂 release 21/21 pass，debug `just test-population` 仍有 1 条宿主 OOM 偏差，见 `jobs/r20-start-population/verification.md` §5）。R19 在 `Society` 末尾追加 `births: BTreeMap<EntityId, BirthRecord>`，每个 being 出生/入世即固化四柱、性别、父母与祖德；R20 把开局人口变成参数：`StartPopulation{total,regions}` + `worldctl new --beings N --region NAME`，不传参数仍 28 人且初始 `8356c413…` / 一年 `e3d41350…` 逐位不变；3 人一年 3 alive `e43258a7…`，1000 人 1,000 tick 988 alive `110ce6ad…` / 一年 997 alive / 1,009 being `a3f5e817…`。设计格 `S6-E7` 仍 D2，`CAP-050`/`CAP-073`/`CAP-120` 仍部分；没有独立 `City` 实体，`--region` 不是真实城市选择。

**2026-11-28 历史记录（R11c3 口径）**：当前仓是 `SchemaVersion` **25**、`GeneratorVersion` **4**、`crates/` 下 15 个 crate、**49 个出货系统**、**200 段 / 3,840 passed / 9 ignored**（R11c3 后 `cargo test --all-targets` 实测；本机 `just verify` 在 ruff 缓存初始化处受环境阻塞，其余检查全过）。**R0–R11c3 批次链已收口**（R7 的含意是：SEIR 与 S0–S2 已交付，生境斑块经判定不做；R8 物理账已落地，R8 时默认「部分供给」仍 0 天、R9 后许可成为约束才出现；R9 自身记录 partial，其 baseline / golden 红项由 R10 收掉）。**R11a 已收口**：Alptal 48 年数据已进 `world-hydro` 测试，0.735 可由数据复算。**R11b 已收口**：默认日雨改为 `572‰ / 21 mm`；反解公式的年雨 2,296.58 mm、湿润日 57.2% 成立，但 R11b 实现直接在 `1..=21_000 µm` 上抽，实际湿润日均 10.5 mm，R11c1 已改为整毫米采样修正。**R11c1 已收口**：256 天一块的二态 Markov（743‰/333‰）把湿日比例 56.43%、平均连旱 2.99 天、平均湿段 3.87 天带进默认世界；六臂计数/粮食/运输逐位未变，只有六条哈希全换。**R11c2 已收口**：月度初始/转移 + 160 桶经验强度把逐月湿日 48.59–67.86%（±3pp）、P99 60.00 mm、最大 160 mm、年雨 2,320.4 mm（+0.99%）带进默认世界；六臂计数/粮食/运输仍逐位未变，只有六条哈希全换；48,000 天样本最大连旱 28 天（真实 36），长旱尾仍未解决。**R11c3 已收口**：干段第 15 天起改用 Alptal 15–36 天经验转湿风险，240,000 天最大连旱 **36 天**、平均连旱 3.01 天、湿日 56.20%；六臂 1,000 tick 未触发长旱尾，计数与哈希逐位未变。OPEN-34 的取水许可 13,699 m³/日 仍天天约束。已知待决项见 `docs/11` §3.0 与 OPEN-34。

**环境说明（2026-11-26 复核）**：`rust-toolchain.toml` pin 1.96.0，实测 `cargo 1.96.0` / `rustc 1.96.0` 可用；`just verify` 整链 exit 0。R1 当时那条「本机该工具链安装不完整、用 stable 1.100.0 代跑」的记录已不成立，保留原文在下方作为历史。

> 历史记录（R1 时期）：`rust-toolchain.toml` pin 的是 1.96.0，但本机该工具链本轮安装不完整（缺 `rustc.exe`），R1 的实测使用 stable 1.100.0；`clippy` 全量 `-D warnings` 被 `crates/world-domain/src/envelope.rs:107` 的一条既有 lint（`chunks_exact_to_as_chunks`）阻断，R1 只在命令里放行这一条，没有改那条既有代码。这是环境差异，不是本规范的口径；有完整 1.96.0 的机器应按 `justfile` 原命令跑。

## 2. 运行时对象与模块

| 对象 | 本仓落点 | 当前事实 | 本规范的要求 |
|---|---|---|---|
| WorldState | `crates/world-sim/src/state.rs` | 15 字段（9 基础段 + `material` + `rules` + `world_ruleset` + `hydro` + `water` + `health`）；postcard 位置编码；单写者 | 新字段一律追加；布局变则 `SchemaVersion` 升档；旧档拒绝，不做猜测式迁移 |
| System | `system.rs` / `registry.rs` / `SystemMetaDescriptor` | 读写集、cadence、parallel_safe；50 个系统 | 新系统必须声明设计格、读写集、失败策略；不得跨段偷写；并发只写自己的 change buffer |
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
- 登记表的位置由 R2 决定（建议 `docs/data-registry.md`，尚未创建），一个数据集一行；禁止把出处只写在代码注释里。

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
cell_id,scale_id,scale,system_id,system,design_status,project_level,code_evidence,test_evidence,data_evidence,calibration_evidence,replay_evidence,gap,next_batch,updated_on,subcells
```

- 144 行，`cell_id` = `S0-E0` … `S7-E17`；一行不能少。
- `subcells` 是第 16 列（2026-11-30 R57 起）：默认空；只有 `S6-E7` 拆成
  `E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2`。
  格式是 `子格id 名称:等级`，用 `;` 分隔；整格 `project_level` 必须等于所有子格等级的**最低**值，
  防止用子格 D3 冒充整格 D3。子格等级只能取 `D1`/`D2`/`D3`，不能写 `N/A`。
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
- 审计脚本的 D3 检查是**证据包检查**，不是「D3 格数必须为 0」：R41 起允许 D3 > 0，但每个 D3 格的
  `code/test/data/calibration/replay` 五列都不得为 `none`；`6-evidence-paths` 要求所有 code/test
  指针都是真实存在的 `文件:行`。2026-11-30 R54 起为 15 条检查全过（`jobs/r54-grid-audit-hygiene/`）；
  R57 新增 `1c-subcells` 后为 **16 PASS / 0 FAIL**（`jobs/r57-s6e7-subcells/grid-audit.txt`）。
- 2026-11-30 R55 起，任何「最近 N tick 有没有某类事实」的裁决窗口必须走
  `Narrative::folded_events_since`；只读 `Narrative.events` 只允许用于实时 UI/诊断，不得作为
  年窗/日窗的唯一依据。census 每个游戏日归档一次，活日志在长跑里必然不完整；证据见
  `jobs/r55-folded-window-facts/`。R56 起该方法对 `history` 与 `events` 各做一次二分起点，
  只迭代窗口内事件；不要把窗口读取改回全量 `.filter(...)`，否则十年长跑会退化为按历史线性扫描。

## 6. R0–R11c3 执行手册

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
  4. CSV 144 行，N/A 有理由，D3 逐格有证据（2026-11-30 R41 起 D3 = 1：`S6-E3`，判据见 `docs/18` §3.1）。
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

### R8 水账跨日蓄水（r8-water-storage，hand_back）

- **目标**：`WaterNet` 追加库存与库容（各 25 块）；取水 = 当天产流 + 昨天库存；只有超过库容的产流才进河道；`SchemaVersion` 24 → 25。
- **允许改**：`crates/world-sim/src/water.rs`、`systems/hydrology_system.rs`、`crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs`、`crates/app-api/src/materialise.rs`、`crates/world-sim/CALIBRATION.md`、`tests/kernel-vectors/**`、`jobs/r8-water-storage/**`。
- **不做**：不做水库工程、不做地下水、不把库容写成实测。
- **必须成立**：`runoff − abstracted − to_channel == ΔS` 365 天容差 0；旧 schema 24 快照被拒；`harvest_min` 从 0 变正；库容与需求同量级时能走过「满额 → 部分 → 一滴没有」三档（专测）。
- **已知未达成**：R8 时默认库容按 90 天取水许可定，比日需求大七个数量级，「部分供给」天数仍为 0；R9 把农业需水抬到 1:1 后，许可成为约束，这一档已出现（`farming_system.rs:874-877` 钉 `full_days < 365`）。把库容锚点改成「需求」仍是可做的产品决定，但不再是唯一路径；OPEN-34 仍待裁决。
- **命令**：`cargo test -p world-sim`、`cargo test -p world-store`、`just kernel-vectors`、`just test-population`、`just verify`。
- **回滚**：schema 25 无迁移器，回滚即拒绝 25 快照；保留 24 存档与旧代码。

### R9 食物与水经济 1:1 重标（r9-food-economy-1to1，partial）

- **目标**：把食物与水两条链上的四个自洽常数换成按 1:1 空间尺度与农业量级推的值；七种作物单产 / 生育期 / 播量重标；`food_capacity_of` 与 `carrying_capacity` 同步重算。
- **允许改**：`crates/world-sim/src/material.rs`、`economy.rs`、`systems/hydrology_system.rs`、`crates/app-api/src/materialise.rs`、`crates/world-gen/src/layers/civilization.rs`、受影响的既有断言、`crates/world-sim/CALIBRATION.md`、`docs/15-144-grid-audit.csv`、`jobs/r9-food-economy-1to1/**`。
- **不做**：不改 `tests/population/baseline.json` 与 `tests/world-golden/**`（归 lead）；不引 FAO / USDA 具体数据集（没有版本就进不了 REAL）。
- **必须成立**：一块 2,000 份额地（14.29 公顷）一季 85.7 吨、耗水 71,429 m³、养 1,428 人三条锚点 1.00 倍；`cargo test -p world-sim` / `world-gen` / `app-api` 绿；`kernel-vectors` 50 条不变。
- **已知未达成**：`just test-population`（六臂 grain 下移）与 `world-golden`（第 24 行 digest）当时红；R10 已重钉。1:1 农业需水让默认取水许可不够，`water.shortage` 365 天，OPEN-34 仍待裁决。
- **命令**：`cargo test -p world-sim`、`cargo test -p world-gen`、`cargo test -p app-api`、`just kernel-vectors`、`just test-population`、`just verify`。

### R10 `food_capacity` 语义统一（r10-food-capacity-semantics，ready）

- **目标**：把 `Location::food_capacity` 从「两天产量 + 长期容量」两个含义统一为「这块地一年的谷物产量」，解除 20 倍矛盾；收成节奏与 R9 逐位不变。
- **允许改**：`crates/world-sim/src/systems/agriculture_system.rs`、`population_system.rs`、`movement_system.rs`、`state.rs`、`charter.rs`、`culture.rs`、`life.rs`、`crates/app-api/src/materialise.rs`、`tests/population/**`、`jobs/r10-food-capacity-semantics/**`。
- **不做**：不升 `SchemaVersion`（只换语义）；不改 1:1 产量锚点；不为让读数落回旧区间而调整死亡。
- **必须成立**：`cycle_capacity` 是恒等变换（年产 × 4 / 730 ÷ 4 = 年产 / 730）；座位 = 年产 / 73；`just verify` exit 0；六臂 alive 各不相同（1,783–2,751），贸易对照有效。
- **命令**：`cargo check -p world-sim -p app-api`、`cargo test -p world-sim`、`cargo test -p app-api`、`just test-population`、`just verify`。
- **回滚**：回退语义与 `GRAIN_CAPACITY_PER_RESIDENT`，重钉 `materialise` 哈希与六臂基线；无 schema 影响。

### R11a Alptal 数据回读（r3-alptal-calibration-readback，已收口）

- **目标**：把设计包里唯一一份真实校准数据接进 `world-hydro`，证明 `ALPTAL_RUNOFF_PPM = 0.735` 是从 48 年数据算出来的，不是手抄。
- **允许改**：`crates/world-hydro/tests/**`、`crates/world-hydro/Cargo.toml`（只加 `serde_json` dev-dependency）、`crates/world-hydro/CALIBRATION.md`、`docs/09`、`docs/13`、`docs/14`、`jobs/r3-alptal-calibration-readback/**`。
- **不做**：不改 `RAIN_MM` / `RAIN_CHANCE_PER_MILLE`，不改水账 / 食物 / 人口 / 金样，不判 D3。
- **必须成立**：48 个完整年、1978–2025、每年 ≥300 天；中位数 = 0.735（±0.001）；均值 0.7316、P10–P90 0.6432–0.8148；事件 A 7.8 mm / 5.89 mm / 0.7551 与年中位数差 < 0.05；事件 A 落在年尺度 P10–P90 内。
- **命令**：`cargo test -p world-hydro --test calibration_data`、`cargo test -p world-hydro`、`cargo fmt --check`、`node jobs/grid-audit-v2/verify-grid-audit.mjs`。
- **回滚**：删 `tests/calibration_data.rs` 与 `tests/data/`，还原 `Cargo.toml`、`CALIBRATION.md`、`docs/09`、`docs/13`、`docs/14`。
- **已知缺口**：R11b 已关闭「默认日雨」这一项；R11a 本身仍只覆盖产流系数，仍判 D2。

### R11b 默认日雨现实标定（r11b-rain-calibration，已收口）

- **目标**：把 `hydrology_system` 的两个默认日雨参数从设计默认改成 Alptal 48 年日序列反解的整数解；六臂基线只重钉实测锚点，不放宽 band。
- **允许改**：`crates/world-sim/src/systems/hydrology_system.rs`、`crates/world-sim/src/water.rs`（只改注释）、`crates/world-sim/tests/rain_calibration.rs`、`crates/world-sim/tests/data/alptal_daily_stats.json`、`tests/population/baseline.json`、`jobs/r11b-rain-calibration/**`、`docs/09`、`docs/11`、`docs/13`、`docs/14`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md`。
- **不做**：不改 `world-hydro` 的 80 mm 暴雨情景；不改 `DEFAULT_WATERSHED_CAP_M3_PER_DAY`；不把雨参数塞进 `calibration_digest`；不建模极端尾或湿干持续；不判 D3。
- **必须成立**：`RAIN_CHANCE_PER_MILLE = 572`、`MAX_DAILY_RAIN_UM = 21_000` 由 `tests/data/alptal_daily_stats.json` 反解；48 年、17,521 天、年均 2,297.73 mm、湿润日比例 0.564922；模型年雨 2,296.58 mm（公式值；R11b 实现曾在微米区间抽成 10.5 mm 日均，R11c1 已修正）、湿润日 57.2%（<2pp）；真实 P99 59.9 mm / 最大 160.4 mm 高于模型上限，作为 D2 缺口被测试钉住。
- **命令**：`cargo test -p world-sim --test rain_calibration`（旧常数先红、新常数 3 passed）、`cargo test -p world-sim`、`cargo test -p world-hydro`、`cargo test --manifest-path tests/population/Cargo.toml`（21 passed）、`cargo run -p world-golden -- --check`（234 向量）、`cargo clippy -p world-sim --tests -- -D warnings`、`cargo fmt --all --check`。
- **回滚**：还原两个常数与 `water.rs` 注释，删除新测试与派生 JSON，恢复 `tests/population/baseline.json` 的六条 `state_hash` 与 `grain_by_location`。
- **已知缺口**：均匀 `1..=21 mm` 不覆盖极端尾；逐日独立抓阄没有湿干持续性（已由 R11c1 补上）；取水许可 13,699 m³/日 成为天天约束（OPEN-34）；雨参数不在 `calibration_digest` 里。

### R11c1 默认日雨湿干持续（r11c-rain-persistence，已收口）

- **目标**：把「每天独立抓阄」改成按 256 天分块的二态 Markov 链，让湿日比例仍约 56.4%，同时把真实平均连旱 3 天、平均湿段 3.9 天带进默认世界；不升 schema、不把天气状态写进快照。
- **允许改**：`crates/world-sim/src/systems/hydrology_system.rs`、`crates/world-sim/tests/rain_persistence.rs`（新增）、`crates/world-sim/tests/data/alptal_daily_stats.json`（追加连续段 / 转移字段）、`tests/population/baseline.json`（只重钉哈希）、`jobs/r11c-rain-persistence/**`、`docs/06`、`docs/11`、`docs/13`、`docs/14`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md`。
- **不做**：不做极端尾分布；不做季节分布；不改取水许可 13,699 m³/日；不升 `SchemaVersion`；不改 `calibration_digest`；不判 D3。
- **必须成立**：块首 572‰、块内 743‰/333‰；48,000 天统计湿日比例 56.4%±1pp、平均连旱 3.0±0.3 天、平均湿段 3.9±0.3 天、最大连旱 ≥15 天、湿润日均 11 mm±0.1、年雨与实测差 <2%；同一天两次 `rain_on` 逐位相同；块边界不 panic。
- **实测**：湿日 56.43%、平均连旱 2.99 天、平均湿段 3.87 天、最大连旱 21 天、湿润日均 11.06 mm、年雨 2,265.7 mm（−1.3%）；六臂计数/粮食/运输逐位未变，只有六条 `state_hash` 全换；水账签名「零产流 162 天（44%）、喝饱 0 天、部分供给 365 天、满足率 8,203 bp、收成合计 24,044,981 g」。
- **命令**：`cargo test -p world-sim --test rain_persistence`、`cargo test -p world-sim`、`cargo test --manifest-path tests/population/Cargo.toml`、`cargo test --all-targets`、`cargo run -p world-golden -- --check`、`cargo clippy -p world-sim --tests -- -D warnings`、`cargo fmt --all --check`、`node jobs/grid-audit-v2/verify-grid-audit.mjs`、`node jobs/docs-r8-r10-sync/check-docs-sync.mjs`。
- **回滚**：还原 `rain_on_planet` 的独立抓阄实现与 `MAX_DAILY_RAIN_MM` 采样，删除 `rain_persistence.rs` 与派生 JSON 的新字段，恢复六条基线哈希。
- **已知缺口**：最大连旱样本 21 天 vs 真实 36 天；常数转移概率与 256 天块边界重置接不住长旱尾（后由 R11c3 补）；极端尾（P99 59.9 / 最大 160.4 mm）与季节分布已由 R11c2 补上。

### R11c2 默认日雨季节分布 + 极端尾（r11c2-rain-seasonality，已收口）

- **目标**：保留 256 天分块二态 Markov，把「全年一组转移」换成逐月初始 / 转移，把「1..=21 mm 均匀」换成 Alptal 湿润日 1 mm 直方图；不升 schema、不把天气状态写进快照、`rain_on` 签名不变。
- **允许改**：`hydrology_system.rs`、新增 `rain_climatology.rs`、`systems/mod.rs`（只加模块声明）、`rain_seasonality.rs`（新增）、`rain_persistence.rs` / `rain_calibration.rs`（只更新受强度模型影响的断言）、`farming_system.rs`（只改年度读数测试的起动期断言）、`alptal_daily_stats.json`、`derive_daily_stats.py`（追加月度转移与强度直方图）、`jobs/r11c2-rain-seasonality/**`、`tests/population/baseline.json`（只重钉哈希）、`docs/06`、`docs/11`、`docs/13`、`docs/14`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md`。
- **不做**：不做 36 天长旱尾的半 Markov / 重尾；不做逐日回放；不改取水许可、流域面积、人均需求与库容锚点；不改 `SchemaVersion`、`calibration_digest`、RNG 算法；不判 D3。
- **必须成立**：240,000 天逐月湿日与 JSON 差 ≤3pp；360 天默认年差 ≤4pp；湿润日均 11.14±0.3 mm、P99 与实测差 ≤10%、最大 ≥150 mm、年雨 ±3%；同一天两次 `rain_on` 逐位相同；`days_per_year=0` 与块边界不 panic；直方图总数等于湿润日数。
- **实测**：365 天年逐月湿日 52.20/50.76/53.15/55.15/62.69/67.86/62.85/63.17/57.85/48.59/49.42/50.91%（最大偏差 1.16pp）；360 天年最大偏差 0.99pp；湿润日 134,998/240,000（56.25%）、日均 11.30 mm、P99 60.00 mm、最大 160 mm、年雨 2,320.4 mm（+0.99%）；48,000 天持续测试湿日 56.50%、平均连旱 2.96 天、平均湿段 3.84 天、最大连旱 28 天。
- **连锁**：六臂 alive/births/deaths、locations/tick、deaths_by_location、grain_by_location、transport 逐位未变；只有六条 `state_hash` 全换（`d129c3ed` / `d94e35e1` / `1fc66425` / `9b4b514e` / `6134db8f` / `66958ea9`）；`tolerance` 与 `bands` 未改。水账签名「零产流 159 天（43%）、喝饱 0 天、部分供给 363 天、一滴没有 2 天、满足率 8,169 bp、收成合计 23,950,806 g」；2 天零收成是库容从空启动的前两天，起动期后 0 天（年度测试只把前 10 天排除，理由写在断言旁）。
- **命令**：`cargo test -p world-sim --test rain_seasonality`、`--test rain_persistence`、`--test rain_calibration`、`cargo test -p world-sim`、`cargo test --manifest-path tests/population/Cargo.toml`、`cargo test --all-targets`、`cargo run -p world-golden -- --check`、`cargo clippy -p world-sim --tests -- -D warnings`、`cargo fmt --all --check`、`node jobs/grid-audit-v2/verify-grid-audit.mjs`、`node jobs/docs-r8-r10-sync/check-docs-sync.mjs`、`git diff --check`。
- **回滚**：还原 `rain_on_planet` 的全年单一转移与 1..=21 mm 均匀抽样，删除 `rain_climatology.rs` 与 `rain_seasonality.rs`，还原 JSON 新字段、六条基线哈希与两条受影响的旧测试。
- **已知缺口**：最大连旱 28 天 vs 真实 36 天（后由 R11c3 补）；没有逐日回放；取水许可 / 流域面积 / 需求仍是设计默认或业务约束；雨参数仍不在 `calibration_digest` 里。

### R11c3 36 天长旱尾（r11c3-drought-tail，已收口）

- **目标**：保留 R11c2 的月度转移与经验强度，在干段第 15 天以后改用 Alptal 实测转湿风险，让默认日雨出现 36 天长旱尾；天气仍不落快照、`rain_on` 签名不变。
- **允许改**：`hydrology_system.rs`、`rain_climatology.rs`（生成物）、`rain_calibration.rs` / `rain_persistence.rs`、`alptal_daily_stats.json`、`derive_daily_stats.py`（追加 `dry_run_hazard_per_mille`）、`generate_rain_climatology.mjs`（生成风险表常量）、`jobs/r11c3-drought-tail/**`、`docs/06`、`docs/11`、`docs/13`、`docs/14`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md`。
- **不做**：不做逐日回放；不平滑 26–35 天 0‰；不做跨块干段继承；不改取水许可、流域面积、人均需求与库容锚点；不改 `SchemaVersion`、`calibration_digest`、RNG 算法；不判 D3。
- **必须成立**：240,000 天最大连旱落在 30–36 天；风险表 `tail_start=15`、`max_run=36`、22 桶、末项 1,000‰；逐月湿日 ≤3pp；360 天默认年 ≤4pp；湿润日均 ±0.3 mm；年雨 ±3%；同一天两次 `rain_on` 逐位相同；`days_per_year=0` 与块边界不 panic。
- **实测**：240,000 天湿日 56.20%、平均连旱 3.01 天、平均湿段 3.86 天、最大连旱 **36 天**、年雨 2,313.6 mm、湿润日均 11.28 mm；季节最大偏差 1.11pp（360 天 1.00pp）；湿润日 134,974、日均 11.30 mm、P99 60.00 mm、最大 160 mm、年雨 2,320.1 mm（+0.98%）。
- **连锁**：六臂 1,000 tick 的计数、地点、粮食、运输与六条 `state_hash` 全部逐位未变（`d129c3ed` / `d94e35e1` / `1fc66425` / `9b4b514e` / `6134db8f` / `66958ea9`）；原因是首批 1,000 天没有触发 15 天以上干段。baseline 未重钉，`tolerance` 与 `bands` 未改。水账签名不变：零产流 159 天（43%）、喝饱 0 天、部分供给 363 天、一滴没有 2 天、满足率 8,169 bp、收成合计 23,950,806 g。
- **命令**：`cargo test -p world-sim --test rain_seasonality`、`--test rain_persistence`、`--test rain_calibration`、`cargo test -p world-sim`、`cargo test --manifest-path tests/population/Cargo.toml`、`cargo test --all-targets`、`cargo run -p world-golden -- --check`、`cargo clippy -p world-sim --tests -- -D warnings`、`cargo fmt --all --check`、`node jobs/grid-audit-v2/verify-grid-audit.mjs`、`node jobs/docs-r8-r10-sync/check-docs-sync.mjs`、`git diff --check`。
- **回滚**：删除 `dry_run` 跟踪与 `dry_to_wet_per_mille`，还原 `rain_on_planet` 的 R11c2 二态转移，删除风险表常量与生成器校验，还原 JSON 新字段、测试断言；基线未改，无需回滚哈希。
- **已知缺口**：没有逐日回放；26–35 天 0‰ 是 48 年样本经验值，可能过拟合；块首 `dry_run=1` 截断跨块干段；取水许可 / 流域面积 / 需求仍是设计默认或业务约束。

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
- 涉及新的输入通道（提案、AI、玩家命令）时，写清通道编号（`SYSTEM_*`）、幂等键，以及“输入是否持久化”；不持久化的必须写明跨进程重放会在哪个 tick 分叉。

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
| 25 块抽象地块 | 50 个系统 + `WorldState` 15 字段（R4 追加 `hydro`、R6 追加 `water`、R29 追加 `health`） |
| 无存档 | 快照/回放/归档 + 冲突检测 |
| 无 UI | Tauri + React 只读投影 |
| 单机脚本 | 桌面宿主 + 边界检查 + 全量门禁 |

差异以本文件为准；设计包原件不修改。
