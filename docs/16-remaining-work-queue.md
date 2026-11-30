# 剩余设计盘点与执行队列（2026-11-30）

本文件回答“设计文档还有多少没做”，并给出一条**按依赖顺序**的落地队列。数据来源是
`docs/15-144-grid-audit.csv`（2026-11-30，R66 后）与 `docs/09-open-decisions.md`。
它不是新的设计权威：格子的状态仍以 `docs/15` 为准，OPEN 仍以 `docs/09` 为准。

## 1. 总数

144 格里：

| 项目等级 | 数量 | 含义 |
|---|---:|---|
| D1 | 63 | 只有设计，没有代码/参数/失败路径/测试 |
| D2 | 36 | 有代码与测试，有真实世界与回放证据，但没有真实数据校准 |
| D3 | 1 | `S6-E3`：分布级回放 + 机制级可解释（R41，2026-11-30） |
| N/A | 44 | 本产品明确不做，或跨尺度通用项不落到本项目 |

（这张表更新到 R66：2026-11-29 R29 收口时是 D1 75 / D2 24，R41 把 `S6-E3` 升 D3，R46/R47/R48/R49/R50
把 `S7-E3`/`S7-E7`/`S6-E4`/`S7-E4`/`S6-E5`/`S7-E5`/`S6-E16`/`S7-E16` 升 D2，R51 把
`S6-E10`/`S7-E10` 升 D2，R52 把 `S6-E11`/`S7-E11` 升 D2——**A 类 8 格与 B 类 2 格全部完成**；
R53 给 C 类 6 格判终局，R54 把审计收口到 15/0（R57 新增 `1c-subcells` 后为 16/0），R55 修 R51/R52 的折叠窗口失忆、R56 把窗口起点改二分、R57 落地 S6-E7 子格结构、R58 做宇宙层终局台账、R59 让 Studio 写命令日志、R60 补跨进程重复 id 拒绝、R61 补命令日志只读诊断、R62 把日志分段并修保存/日志顺序、R63 持久化原裁决并加进程级角色、R64/R65 改出生性别与年龄别 CFR、R66 跑多 seed 矩阵并修调用边界裁剪，这些批次都不改分布。
格子的状态仍以 `docs/15` 为准。）

所以“完全做完”不是 44 格 N/A，也不是 63 格全部立刻开工；**可继续推进的是 99 格**
（63 D1 + 36 D2，`S6-E3` 已在 R41 升 D3）。其中：

- 区域/局地 18 格 + 文明 18 格 = **36 格世界层主线**；
- 行星 18 + 大尺度结构 8 + 恒星 10 + 星系 9 + 行星系统 11 + 宇宙背景 8 = **64 格宇宙层非 N/A 格**
  （57 D1 + 7 D2；另有 44 个 N/A，合计 108 行）。

宇宙层的 64 个非 N/A 格绝大多数是“有设计、没有产品路径”的天体/星系细节；R7b 已把宇宙目录做成
最小可用版本，本轮不把它们塞进世界层主线。除非用户明确要做宇宙层内容，它们保持 D1。

## 2. 世界层主线队列

顺序按依赖排，不按 R 号凑数。每批都以“能运行、能验证、能回滚”收口，不以“有字段/有卡片”收口。

| 批次 | 目标 | 主要格 / OPEN | 依赖 | 出口判据 |
|---|---|---|---|---|
| R25（passed） | 分年龄生育形状：保持 9‰/年总锚点，按 UN WPP 2024 瑞士 ASFR 选母亲 | S6-E7、S7-E7；OPEN-44 | R19/R22/R23/R24 | 年龄表单测、六臂计数不变、有出生世界母亲年龄分布可解释；D2 |
| R26（passed） | `Household` 实体 v1：户号、成员表、成立日；R24 摘要改读实体 | S6-E7；S7-E7 仍 D1；OPEN-45 | R25 | schema 28、旧快照拒绝、R24 摘要改读实体、真实 28 人 14 户 / 1000 人 462 户不变；D2 |
| R27（passed） | 婚姻、监护与继承 v1：配偶关系、孤儿监护、无遗嘱遗产顺序 | S6-E7、S7-E7；OPEN-45 | R26 | schema 29、50 系统；婚姻/丧偶/监护/继承单测；默认 28 人一年与 1000 人 1,000 tick 真实快照、replay、六臂；D2 |
| R28（passed） | 城市/地区层级：Region→City→Location，城市实体 + 15 个气候参照城市（不是世界坐标） | S6-E1、S7-E1；OPEN-46 | R27 | schema 30；每区域 1 城、默认 7 城/14 地点；`CityRow`/Studio 城市表/`worldctl city_count`；28 人一年与 1000 人 1,000 tick 真实快照、replay 无分叉；D2（城市层），真实地形/行政区仍缺 |
| R29（passed） | 疾病与医疗 v1：免疫 180 天进状态、0.5%/日引入、分年龄 CFR 五档、每地点 1–5 治疗位、暴露降精力；孕产妇/婴儿死亡进账本 | S6-E7、S7-E7；OPEN-44 | R25/R28 | schema 31；`health` 免疫表、`SetImmunity`、`Maternal=8`/`Infant=9`、`HealthView`/`ClinicRow` 与 `worldctl info.health`；28 人一年 `e15625d4…`（28 alive/0 死/health 全零）、1000 人 1,000 tick `645f9d1f…`（41 活跃/98 免疫/1 在治/0 疾病死），两档 replay 无分叉；六臂计数不变、只重钉 hash；D2，不是 D3（无医院/医生、药品/疫苗/接触网络、真实年龄别 CFR/MMR/NMR 校准，28 人年无病例、孕产妇/婴儿只由诊断夹具证明） |
| R30（passed） | 多年回放与档案上限：`Narrative.history` 容量、分块 replay、默认年性能 | S6-E13、S7-E13、S6-E15；OPEN-42/44/47 | R29 | 28 人十年 87,600 tick：10 段跨进程分块与一次进程同 `state_hash=05cc9d7a…`、同 `events=544,485`/`mutations=17,529,356`/`archive_bytes=9,131,407`；分块 replay `first_divergence=null`；`MAX_ARCHIVE_RECORDS=1_000_000` 读取护栏 + 超限测试；性能端到端原始数据（分块 1,175.30 s / 一次进程 2,567.62 s，峰值 48.5 MB / 146.7 MB）；`worldctl info` 报 `archive_records`/`archive_bytes`/`history_records`；D2，不是 D3（不截断 history、不做分层归档、1000 人十年未跑） |
| R31 | 玩家闭环：制度/治理、生产/贸易、可执行命令与 Studio 交互 | S6-E10/E12、S7-E8/E10/E12 | R27/R28/R29 | **已收口（2026-11-29，D2；`S6-E12`/`S7-E12` 升 D2，见 `jobs/r31-player-command/`）**；从 UI 发命令到世界事实、失败路径、审计已通；R63 补进程级角色门禁，多人/认证仍见 OPEN-48 |
| R45（passed） | 千人与桌面端到端（R32 恢复）：1000 人一年、12×730 分块、WebView 推进/命令/重启、故障恢复四条 | S6-E15、S7-E15 等 | R30/R31/R43/R44 | **2026-11-30 收口**：schema 33 下 1000 人一年 `133659c7…`（995 alive / 1,010 being / events 58,564 / mutations 38,027,566 / 归档 12,399 条 / 1,189,588 字节 / 107 秒），与 R32 的 schema 31 读数逐位相同（只换 hash）；12×730 分块同 hash；Studio 真实窗口推进 8761/8764 与 CLI 逐位一致、`set_market_tax` ACCEPTED 且 `command.accepted` 落盘；旧 schema / 截断归档 / 快照篡改 / 保存中断四条拒绝或恢复；见 `jobs/r45-thousand-desktop/` |
| R33–R39（passed） | 公历投影、太阳时间、城市时区、24 节气与月相、Studio 天空条、`Physical.celestial`（schema 33）、水文分布级回放 | S6-E0、S7-E0、S6-E3 | R31 | 各批证据在 `jobs/r33-*` … `jobs/r39-hydro-distribution-replay/`；`S6-E0`/`S7-E0` 仍 D2，`S6-E3` 的回放证据已补、等级待 R41 |
| R40（passed） | 欠账清账：R12/R13 收口复核、`docs/14` 基线、六臂重钉 | — | R39 | 六臂 exit 0 且计数逐位不变、只换六条 hash；R12/R13 状态改 passed 并写明承接者 |
| R46（passed） | 文明层调水：跨子流域调水 v1，只补生活用水缺口、不补贴农业灌溉 | `S7-E3` | R6/R8/R42 | **2026-11-30 收口**：schema 34；`civil_water.rs` 的 `plan_transfers`/`apply_transfers`/`water.transfer` 事件；`WaterNet` 6 个新数组，`closure_error` 新增 T 断言「调出 == 调入 + 路上损失」；真实 28 人一年 `8769b6d3…`（28 alive / treasury 1758）、1000 人 1,000 tick `3a61927c…`（986 alive / 41 活跃病例）且 `water.transfer` 真实发生（tick 984、`oceanic site 1`），两档 replay `first_divergence=null`；六臂只换 hash、计数不变；见 `jobs/r46-civil-water/` |
| R47（passed） | 文明法：婚姻与继承制度从常量抬进世界状态，七字段可配、越界拒绝、改动留事实 | `S7-E7` | R27/R31 | **2026-11-30 收口**：schema 35；`WorldRules.civil: CivilLaw`（成年年龄/婚配年龄差/每日婚配上上限/男女可婚上限/遗产税率/继承顺序第一层），`set_civil_law` 命令 10 字节载荷 + `CIVIL_LAW_OUT_OF_RANGE`，接受时写 `command.accepted` + `civil_law.changed`；继承三档 SpouseFirst/ChildrenFirst/EqualSplit，遗产先扣税再分；默认值逐位等于 R27 常量，真实 28 人一年 `71d64a86…`（28 alive / events 54,839 / treasury 1758）、1000 人 1,000 tick `b851fb86…`（986 alive / 41 活跃病例）与 R46 逐位相同，两档 replay `first_divergence=null`，命令世界 replay 复现两代哈希；六臂只换 hash、计数不变；见 `jobs/r47-civil-law/` |

R32 之后如果还要继续，再按 `docs/15` 的 36 个世界层格逐格补 D3；宇宙层 64 个非 N/A 格单独立项，
不和世界层主线混在一起。

### 2.1 R46+ 18 个世界层 D1 格的终局判定（2026-11-30）

世界层（`S6` 区域/局地 + `S7` 文明）36 格里，`S6-E3` 已 D3、其余 35 格 D2（这是 2026-11-30 判定当天的快照；R46–R50 已把 A 类 8 格全部补到 D2、R51 把 `S6-E10`/`S7-E10` 补到 D2，R52 把 `S6-E11`/`S7-E11` 补到 D2，现在世界层 36 格全部有终局判定，见 §2.2 与 §4）。
逐格按「这一格是不是可执行的模拟系统」分三类，不再把「有字段/有卡片」当升级：

| 类别 | 格 | 判定 | 理由 |
|---|---|---|---|
| A 已完成 D2（10 格，R46–R51 全部 passed） | ~~`S7-E3`~~（R46）、~~`S7-E7`~~（R47）、~~`S6-E4`~~、~~`S7-E4`~~（R48）、~~`S6-E5`~~、~~`S7-E5`~~（R49）、~~`S6-E16`~~、~~`S7-E16`~~（R50）、~~`S6-E10`~~、~~`S7-E10`~~（R51） | 10 格全部到 D2 | 每格都有代码、参数、失败路径、单测与真实入口 |
| B 已完成 D2（2 格，R52） | `S6-E11`、`S7-E11` | 已升 D2 | 区域舆论/审查/失真已状态化并反压合法性；`gap` 写明仍无媒体/出版/教育机构实体、无跨文明传播 |
| C 建议 N/A（6 格） | `S6-E14`、`S7-E14`、`S6-E15`、`S7-E15`、`S6-E17`、`S7-E17` | 建议判 N/A，待用户拍板 | `E14` 是表现层（2.5D/3D/LOD 渲染）、`E15` 是审计元格（不是系统）、`E17` 是合规清单（分级/PII/许可），三者都不是模拟系统；判 D2 只会造出「有代码的假机制」 |

A 类按依赖与成本排序，每批一个 R 号；`S6`/`S7` 同系统的两格同批做，避免同一套机制写两遍：

| 顺序 | 批次 | 格 | 主要改动 | 依赖 |
|---|---|---|---|---|
| 1 | R46（passed） | `S7-E3` | 已实现：`WaterNet` 追加 `transferred_in/out_ml_day`、`transfer_lost_ml_day` 与三者年度累计（schema 34）、`closure_error` 新增 T 断言并把调入/调出/损失并入 C/D、`water.transfer` 审计事件、`plan_transfers` 的储备与最小调水量失败路径；口径是只补生活缺口、不补贴农业 | R6/R8/R42 |
| 2 | R47（passed） | `S7-E7` | 已实现：`WorldRules.civil` 七字段（schema 35）、`set_civil_law` 10 字节命令 + `CIVIL_LAW_OUT_OF_RANGE`、继承三档、遗产税先扣税再分、`civil_law.changed` 审计事件、`worldctl info.civil_law` | R27 |
| 3 | R48（passed） | `S6-E4`、`S7-E4` | 已实现：`crates/world-hydro/src/soil.rs` 的 15 档 `SOIL_BY_CLIMATE`（质地/年降水/`K`/肥力）、`rain_erosivity` 8 节点插值、USLE 简化式 `annual_loss_t_per_ha_x100`、`fertility_after_erosion_bp`、`farming_soil_bp`；`harvest_grams` 追加 `soil_bp` 参数、`farming_system` 按田块所在区域取地力；`worldctl info.soil` + `hydroctl` 15 档表；**不新增世界状态**（schema 仍 35） | R3/R5b |
| 4 | R49（passed） | `S6-E5`、`S7-E5` | 已实现：`Ecology` 追加 `cohorts`（每个物种幼/成/老三档）与 `succession`（每个区域成熟度），schema 36；捕食优先吃幼体（单次最多 60%）、只有成体繁殖、每通路老化（幼→成 300bp/日、成→老 40bp/日、老体 120bp/日死亡离账）、演替系数 `2000 + 8000×maturity/10000` 乘在 `producer_capacity` 上且退化立刻压回、恢复 10bp/日；`SetCohorts`/`SetSuccession` 两个 change、`worldctl info.ecology`、`SpeciesRow` 三档与 `EcologyView.succession` | R13 |
| 5 | R50（passed） | `S6-E16`、`S7-E16` | 已实现：`app-api::content` 新增 `rules.rs`（`RuleOrigin`/`RuleLayer`/`FieldOrigin`/`CompiledRules`/15 个 `COVERED_FIELDS`/严格冲突检测/`digest`，搬运仍只调 `materialise::world_rules_from_sections`）与 `migrate.rs`（`PACK_FORMAT_VERSION=2`、`format_version` 缺省读作 1、`MIGRATIONS` 1→2、`Capability{Content,Rules}`、`check_rules_capability`）；`Manifest` 加两个 `#[serde(default)]` 字段、内置包显式写到 2、`import_pack` 先迁移再校验能力、`worldctl content --action inspect / migrate / rules`；**没有 WASM、没有 mod 代码执行、没有热加载** | R31 |

| 6 | R51（passed） | `S6-E10`、`S7-E10` | 已实现：`Polity` 追加 `legitimacy_bp`/`tax_compliance_bp`/`unrest_bp`/`treasury_at_last_day`（schema 37）、`politics/legitimacy.rs` 纯函数（向 5,000 回归；饥饿率、税负与财政余力三项；clamp）、`PolitySystem`（id 54，日频 `CommitFacts`）写 `SetPolityStanding` + `SetTreasuryAtLastDay`、合法性 <2,000 写 16 字节 `polity.legitimacy_crisis`（一年窗口抑制）、`consumption_system` 抽税乘遵从率、`treasury_grant` +100 合法性；`worldctl info.polity` | R31/R47 |

B 类已由 R52 补到 D2，判据是 `docs/15` 的 `gap` 写明仍无媒体/出版/教育机构实体、无跨文明传播、
无语言与文字状态化；不把 facts-only 的信仰/习俗说成完整机制。C 类改 `N/A` 属
`docs/14` §5.2 的「明确决定不做」，需用户拍板后才改 CSV。

## 3. 明确不做 / 暂不做

- 44 格 N/A：以 `docs/15` 的 `project_level=N/A` 为准，不因为“看起来能补”就开工。
- 64 格宇宙层非 N/A 格：**57 D1 + 7 D2**（6 个 `E13` 运行/存档/网络 + `S5-E9` 行星水账），
  保持设计、不阻塞世界层；逐格终局见 `jobs/r58-universe-grid-ledger/universe-ledger.md` 与
  `universe-ledger.csv`。R7b 的宇宙目录是边界，不把恒星/星系细节做成新的状态写者。
- 任何“只加字段/只加卡片/只加单测”的升级：不算完成；D2 必须有真实入口，D3 必须有参照与回放。

## 4. 当前基线

- 设计文档自洽审计（2026-11-29）：见 `docs/17-design-baseline-audit.md`。
- D3 可行性审计（2026-11-29）：见 `docs/18-d3-feasibility.md`；当时 25 个 D2 中 0 格可直接升，只有 `S6-E3`（逐日回放）与 `S6-E7`（拆子格）存在路径。
- R41 `S6-E3` 升 D3（2026-11-30）：裁定「分布级回放 + 机制级可解释」算 D3 回放；`docs/15` 的 `S6-E3` 已回填 D3、`gap` 写明「单日不可对照真实日期」，144 格变为 **D1 75 / D2 24 / D3 1 / N/A 44**；`S6-E7` 只出拆格方案、CSV 未改。
- R46 `S7-E3` 升 D2（2026-11-30）：跨子流域调水 v1 已实现并回填四列证据，144 格变为 **D1 74 / D2 25 / D3 1 / N/A 44**；A 类 8 格剩 7 格（`S7-E7`、`S6-E4`、`S7-E4`、`S6-E5`、`S7-E5`、`S6-E16`、`S7-E16`）。
- R42 OPEN-34 关闭（2026-11-30）：`watershed_cap_m3`/`watershed_share` 定为**业务约束不是实测**；cap 13,699 有 1:1 量级参照（10 km² × 500 mm ÷ 365），默认世界需求 8,483 m³/日 < cap；顺手修了报表测试里写死的「默认许可 8000」标签（常量自 R9 起是 13,699）。水账仍 D2。
- R33 真实公历投影（2026-11-29）：`crates/world-domain/src/civil.rs`，纪元 1978-01-01，`worldctl info` 输出 `civil_date`；不改 schema/哈希，`S6-E0` 仍 D2。
- R34 太阳时间投影（2026-11-29）：`crates/world-sim/src/astro.rs`，NOAA 简化式日出/日落/太阳正午/昼长/太阳高度，`worldctl astro`；240 条 astral 锚点，极昼/极夜显式返回；不改 schema/哈希，`S6-E0` 仍 D2。
- R35 城市坐标（2026-11-29）：`CityReference` 加 `utc_offset_minutes`，schema 31→32；`astro::city_solar` + `worldctl astro --world-dir --city`，7 城 tick 0 可投影；28 人初始 `d925f981…` / 一年 `6788cdbd…`，1000 人初始 `ff89d713…` / 1,000 tick `0abf9c22…`；六臂计数不变、只重钉六条 hash；`S6-E0` 仍 D2。
- R36 节气月相（2026-11-29）：`fate-engine::almanac` 复用定点太阳黄经求 24 节气（二分到分钟）与平均朔望月相；`world-sim::almanac::sky_watch` + `worldctl almanac`；24 节气对 ephem 最大偏差 18 分钟，月相 8 锚点全过；不改 schema/hash（仍 `6788cdbd…`）；`S6-E0` 仍 D2。
- R37 Studio 天空条（2026-11-30）：`app-api::sky` + Tauri `sky_view` + Studio「此刻的天空」条；桌面 CDP 验证发现天空条被 sticky 世界条覆盖，改挂条内（`skySlot`）并把推进单元移出世界条（921→555px）；不改 schema/hash；`S6-E0`/`S7-E0` 仍 D2。
- R38 天体 v1（2026-11-30）：`Physical.celestial`（黄赤交角 + `Option<MoonOrbit>`），schema 32→33；`Celestial::REAL_EARTH`/`MoonOrbit::REAL_MOON` 是 REAL，`astro`/`almanac`/`worldctl`/`sky_view` 改读世界参数，`moon=null` 显式「没有月亮」；28 人初始 `1b952df4…` / 一年 `5ddcfcc0…`（计数与 R31 逐位相同、payload +30 字节）；六臂与 1000 人档未复跑；`S6-E0` 仍 D2。
- R39 水文分布级回放（2026-11-30）：`rain_on` 纯函数采样 8 seed × 6 年 = 17,520 天，7 组 25 项统计全部落在容差内（湿日率 563.1‰ vs 564.9‰、干段最大 36 vs 36、年雨 2,311.9 vs 2,297.7 mm、12 个月湿日率均在 ±40‰ 内）；实测逐日导出 `tests/hydro-replay/data/alptal_daily.csv`；不改模型/schema/hash；`S6-E3` 仍 D2，只补 `replay_evidence`，D3 口径待裁定。
- R47 文明法（2026-11-30）：`WorldRules.civil: CivilLaw` 七字段（schema 34→35），`family.rs` 的成年/婚配/继承全部改读规则、`heirs` 分三档；`aging_system` 先扣遗产税再分；`set_civil_law` 10 字节命令 + `CIVIL_LAW_OUT_OF_RANGE`，接受时写 `command.accepted` + `civil_law.changed`；`worldctl info.civil_law`；默认值逐位等于 R27 常量，28 人一年 `71d64a86…` / 1000 人 1,000 tick `b851fb86…` 与 R46 逐位相同；`S7-E7` 升 D2。
- R48 土壤与侵蚀（2026-11-30）：`crates/world-hydro/src/soil.rs` 把土壤做成 `Region::climate_code` 的**纯函数**（15 档质地/年降水/可蚀性 `K`/肥力），`rain_erosivity` 用 8 节点插值逼近 `0.0489·P^1.61`、`annual_loss_t_per_ha_x100` 是 USLE 简化式（`LS=0.3`、`P=1`）、`farming_soil_bp` = 肥力按侵蚀折减后给耕地用的地力；`harvest_grams` 追加 `soil_bp` 第 6 参数（`10_000` 等于 R47 旧行为），`farming_system` 按田块所在区域取地力；`worldctl info.soil` 每区域一条、`hydroctl` 打印 15 档表；**schema 仍 35、初始状态字节不变**，28 人一年 `9f40523c…` / 1000 人 1,000 tick `57d2df8d…`（计数与 R47 逐位相同，粮食全线下移）；`S6-E4`/`S7-E4` 升 D2，144 格变为 **D1 71 / D2 28 / D3 1 / N/A 44**，A 类 8 格剩 4 格。
- R49 种群结构与演替（2026-11-30）：`Ecology` 追加 `cohorts`/`succession`（schema 35→36），捕食优先吃幼体、只有成体繁殖、老体自然死亡离开账本、演替成熟度乘承载能力；`worldctl info.ecology` 与 `SpeciesRow` 三档/`EcologyView.succession` 已接；28 人一年 `d21fb3d1…`（128 物种 / 7 区演替 / 最低成熟度 9085）、1000 人 1,000 tick `1fd45014…`（986 alive / 6 区演替），两档 replay `first_divergence=null`；六臂 alive/births/deaths/逐地点/粮食/运输与 R48 逐位相同、只换六条 hash；`S6-E5`/`S7-E5` 升 D2，144 格变为 **D1 69 / D2 30 / D3 1 / N/A 44**，A 类 8 格剩 2 格（`S6-E16`、`S7-E16`）。
- R50 内容包格式与规则集编译（2026-11-30）：`crates/app-api/src/content/rules.rs` 给出 `CompiledRules`（每个字段的来源 + `digest`），严格模式对「两层写了不同值」报 `Conflicting`；`migrate.rs` 给出 `PACK_FORMAT_VERSION=2`、`format_version` 缺省读作 1、`MIGRATIONS` 一条 1→2（幂等、只做加法、不碰被 `content_hash` 覆盖的文件）、`Capability{Content,Rules}` 与 `check_rules_capability`；`Manifest` 加两个 `#[serde(default)]` 字段，内置包显式写到 2（`content_hash` 不变），`import_pack` 先迁移再校验能力；`worldctl content --action inspect / migrate / rules`。真实入口 11 份证据在 `jobs/r50-mod-sandbox/`：内置包 format 2、v1 包 format 1 且 `content_hash`/`rules_digest` 与内置包逐位相同、迁移 from 1→2 且再迁幂等、冲突包 exit 1、只给 `content` 能力的包 `capability_ok=false`；28 人一年 `d21fb3d1…` 与 R49 逐位相同。`S6-E16`/`S7-E16` 升 D2，144 格变为 **D1 67 / D2 32 / D3 1 / N/A 44**。
- R51 政治 v1（2026-11-30）：`Polity` 追加 `legitimacy_bp`/`tax_compliance_bp`/`unrest_bp`/`treasury_at_last_day`（schema 36→37）；`politics/legitimacy.rs` 纯函数（向 5,000 回归 ±20/日、饥饿率每 1% 扣 40bp 封顶 1,500、税负偏离每 100bp 扣 30bp 封顶 ±300、国库撑不到一天 −200 撑过 30 天 +50）；`PolitySystem`（id 54，`Cadence::every(24)`、`CommitFacts`）每日写 `SetPolityStanding` + `SetTreasuryAtLastDay`，合法性 <2,000 且最近一个世界年无危机时写 16 字节 `polity.legitimacy_crisis`（subject 走主行星 → region → location → being 回退）；`consumption_system` 抽税乘 `tax_compliance_bp/10_000`；`treasury_grant` 落地时合法性 +100；`worldctl info.polity`。28 人 seed 1 一年 `de382cf4…`（treasury 1,750，比 R50 少 8 文即 75% 遵从率；polity 5000·7500·3000·1750）、1000 人 1,000 tick `7cc39a97…`（986 alive / polity 5010·7505·2994·2371），两档 replay `first_divergence=null`；危机复现（100 人挤 `ice_cap 2` + 税率 10000）legitimacy 1,869、恰 1 条危机事实（tick 888）。`S6-E10`/`S7-E10` 升 D2，144 格变为 **D1 65 / D2 34 / D3 1 / N/A 44**，B 类剩 2 格（E11）。
- R52 舆论与信息失真 v1（2026-11-30）：`WorldState` 末尾追加 `public_opinion`（每区信任/传言/失真 + 审查等级，schema 37→38）；`opinion.rs` 纯函数（衰减 1/20、审查压制 level/8、失真 level/50、扩散 3‰、信任向合法性 2%/日、传言扣 rumor/200、失真扣 distortion/100、饥饿压力 4/10 封顶 2,000、死亡 200/条封顶 1,000、危机 500）；`OpinionSystem`（id 55，`Cadence::every(24)`、`CommitFacts`）每日写 `SetOpinion`，传言 >7,000 且该区一年内无事实时写 12 字节 `information.rumor_surge`；`apply_trust` 把平均信任以 `(trust−5,000)/100` 单日封顶 ±50 修正进合法性；`set_censorship` 19 字节命令（`UNKNOWN_REGION`/`CENSORSHIP_OUT_OF_RANGE`）写 `command.accepted` + 4 字节 `information.censorship_changed`；`worldctl info.opinion`。28 人一年 `3c35c000…`（七区全中性、treasury 1,750、events 4,106）、1000 人 1,000 tick `d56a88d5…`（986 alive / 传言 77–267），两档 replay `first_divergence=null`；七区满格审查 30 天失真 3,104–3,149、信任 4,508–4,530、合法性 4,980；饥荒+重税世界 1,402 tick 内恰 7 条传言四起（每区一条）、传言 10,000。`S6-E11`/`S7-E11` 升 D2，144 格变为 **D1 63 / D2 36 / D3 1 / N/A 44**，世界层 36 格的 A/B 类全部完成，C 类剩 6 格（E14/E15/E17）。
- R53 世界层台账终局（2026-11-30）：C 类 6 格逐格判完——`S6-E14`/`S7-E14`（内容/素材/表现）与 `S6-E17`/`S7-E17`（伦理/法律/安全）判**不做，保留 D1**：表现层由产品前端负责，内容包只做数据（CAP-127）；运行时安全在 agent-runtime 的审批/ACL/预算（CAP-104），合规清单不是模拟系统。`S6-E15`/`S7-E15`（验证/校准/不确定性）保留 D1，转**横切 backlog**：全仓没有误差预算、参数敏感度扫描、误差传播链与不确定度报表，只有 `world-math` 的定点超越函数冻结向量与 `world-sim` 的确定性测试；`docs/09` 新增 **OPEN-49** 写明触发条件与建议工具。为什么不是 N/A：`docs/15` 的 `design_status` 必须与只读设计包逐行一致（E14/E17 是 D/P），改成 N/A 会让 `3b-matrix-aligned`/`9-na-consistent` 直接红；「不做」写在 `gap` 里，不抹掉设计格。144 格分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。台账卫生：修 R52 的 `S6-E11`/`S7-E11` `design_status` 与千分位逗号；审计 `PASS 13 / FAIL 2`，两条 FAIL 是 `7-d3-zero`（R41 前旧口径）与 `6-evidence-paths`（36 条 R46–R51 裸文件指针旧账），未改校验脚本。
- R54 台账卫生（2026-11-30）：`docs/15` 的 10 行、40 处裸文件名/缺行号/JSON 指针换成真实 `文件:行`；审计脚本第 7 条从 `7-d3-zero`（R41 前旧口径）升级为 `7-d3-evidence`（D3 五列不得为 `none`）；`node jobs/grid-audit-v2/verify-grid-audit.mjs` = **PASS 15 / FAIL 0**（565 处指针全部有效），分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。
- R55 窗口事实改用折叠历史（2026-11-30）：`PolitySystem` 的年危机窗与 `OpinionSystem` 的日死亡窗/年传言窗从只读 `Narrative.events` 改为 `Narrative.folded_events_since`；census 每游戏日归档，trade_off 在 1,000 tick 内归档 2,519 条事实，旧日窗漏掉归档里的 254 个死者，新日窗看见它们，因此该臂 `state_hash` 从 `5a20f502…` 移到 `e5729176…`；alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项与 R52 逐位相同，其余五条哈希不变；`just test-population` 177.1 秒 exit 0，band 一条未改。分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。
- R56 折叠窗口扫描改二分（2026-11-30）：`Narrative::folded_events_since` 对 `history` 与 `events` 各做一次 `partition_point(tick < since)`，只迭代窗口内事件；`retention` 新增边界等价性测试（早于全部 / 跨 history/live 边界 / 窗口中段 / 晚于全部），28 人一年 `3c35c000…` 与 1000 人 `d56a88d5…` 不变，六臂六条哈希与 R55 逐位相同（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`）；`just test-population` 228.1 / 191.9 秒两次 exit 0，全量低并发重跑 4,110 passed / exit 0。分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。
- R57 `S6-E7` 子格结构（2026-11-30）：按 R41 方案 B 给 `docs/15` 加第 16 列 `subcells`，只有 `S6-E7` 非空：`E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2`；整格仍 `D2`（取最低子格），144 行与 8×18 对称性不变。审计新增 `1c-subcells`，**16 PASS / 0 FAIL**；分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。
- R58 宇宙层终局台账（2026-11-30）：`jobs/r58-universe-grid-ledger/universe-ledger.csv` 覆盖 `S0-E0`…`S5-E17` 108 行（16 列，含 44 个 N/A）；统计 **57 D1 + 7 D2 + 44 N/A**。7 个 D2 是六个 `E13` 运行/存档/网络与 `S5-E9` 行星水账；57 个 D1 分四组（目录/参数事实 20、产品层 25、行星机制 9、明确不做 3）。`docs/16` §3 的“64 格宇宙层 D1”改为 **57 D1 + 7 D2**；稳定摘要见 `docs/19-universe-grid-ledger.md`。不升级/不降级/不改 `docs/15` 等级。`node jobs/r58-universe-grid-ledger/verify-ledger.mjs` = **9 PASS / 0 FAIL**。分布不变（**D1 63 / D2 36 / D3 1 / N/A 44**）。
- R59 Studio 命令日志（2026-11-30）：`app-api::command::record_command_history` 在 `workspace::advance_of` 推进前追加 `<world>/inputs/commands.wcin`，读旧日志按 `command_id` 去重，被拒绝命令也记；没有命令的推进不创建文件。真实 `studio-host.exe` + Tauri IPC：tick 0 提交 `order_being` 时日志不存在，推进到 tick 1 后 75 字节；同 id 重试再推进到 tick 2 仍是 75 字节；跨进程 `worldctl replay --to 1` 复现 `6d18cf34…`、`--to 2` 复现 `e6003bc3…`；移走日志后 tick 1 分叉到 `8eea7723…`、exit 1。R62 已把追加顺序改为「日志 → 推进 → 保存」。
- R60 跨进程命令幂等（2026-11-30）：`world-sim::command::DUPLICATE_COMMAND`；`WorldSession::submit_command` 在 `history_injected` 且历史已有同 `command_id` 时返回拒绝，不重新裁决、不排队、不写事实；`app-api::catalog::open_world_session` 与 `worldctl player_command` 打开后读 `inputs/commands.wcin` 并 `attach_command_history`，日志损坏拒绝打开。真实 CLI `.tmp/r60-e2e`：tick 1 `9545cefa…`，同 id 第二次 exit 1 / `DUPLICATE_COMMAND` / 世界仍 tick 1；换新 id 到 tick 2 `61c8e527…`，`replay --to 2` `first_divergence=null`。真实 `studio-host.exe` 重启后同 `e2e-r59-1` 也得到 `DUPLICATE_COMMAND`，日志仍 75 字节，再推进到 tick 3 `a671e951…`。OPEN-48 仍剩日志分段、保存/日志原子性、跨进程不持久化原裁决结果与权限分级。
- R61 命令日志诊断（2026-11-30）：`world-store::input_log` 新增 `CommandLogStatus`/`CommandLogReport` 与 `CommandLog::inspect()`，只读报告 `missing`/`ok`/`truncated`/`invalid`、字节数、有效记录数、唯一/重复 id、首末 tick 与未解析字节；`worldctl info.command_log` 已接。`load()` 的严格拒绝不变，坏日志仍被 `worldctl command`/Studio 拒绝；不修复、不截断、不分段。真实 `.tmp/r61-e2e`：正常日志 75 字节、tick 1 `80a83e23…`；截断副本 `records=1`/`unparsed_bytes=1`/`error=记录长度字段被截断`；坏魔数副本 `header_ok=false`/`records=0`/`error=魔数不匹配`，三者 `info` 都 exit 0，坏日志 `command` 仍 exit 1。全量 **207 段 / 4,122 passed**，六臂六条哈希不变。OPEN-48 剩余项未动。
- R62 命令日志分段与保存原子性（2026-11-30）：`CommandLog` 增加活动段 `commands.wcin` + 归档段 `commands.NNNNNN.wcin`（超过 1 MiB 轮转），`load()`/`inspect()` 按段号聚合；新增 `load_committed(baseline)`，只保留 `issued_at_tick < 快照 tick` 的记录。`app-api::workspace::advance_of` 与 `worldctl command` 改为「日志 → 推进 → 保存」，日志写失败时世界不推进。真实 `.tmp/r62-e2e`：tick 0 `6d332a70…` → `r62-e2e-1` tick 1 `caaa5798…`，活动段 75 字节、`replay --to 1` 匹配；改名成 `commands.000001.wcin` 后 `info` 仍 1 条 75 字节，`r62-e2e-3` 到 tick 2 `7ec96cb6…`，两段 150 字节、`records=2`、`replay --to 2` 匹配；只读日志副本发 `r62-e2e-2` append 失败 exit 1，`info` 仍 tick 1 / generation 2。`world-store` 15 passed、`app-api` 新增 1 条日志失败用例；全量 **207 段 / 4,127 passed**、`just test-population` **181.5 秒 exit 0**、六条哈希不变。OPEN-48 剩余的原裁决与权限由 R63 补。
- R63 命令原裁决与观察者角色（2026-11-30）：`inputs/commands.decisions`（`WCDECSN\0` v1，逐条 `len(u32)+postcard`）按 `command_id` 保存第一次裁决；`WorldSession` 先查持久裁决并还原原 `CommandOutcome`，不重复落地。`WORLD_ACCESS_ROLE=observer` 拒绝命令、推进与建 world，未设仍 operator。真实 `.tmp/r63-e2e`：tick 1 `82dbdd63…`，控制组 tick 2 `f43644c6…`，同 id 重试仍 tick 2 `f43644c6…` 且 `commands_applied=0`，台账 89 字节；observer exit 1 / `PERMISSION_DENIED`，世界仍 tick 2。OPEN-48 只剩多人/认证/每用户角色/审计。
- R64 出生性别比校准（2026-11-30）：R66 v1 真实 59 男 / 7 女、v2 父母中心 27 男 / 40 女，证明真实八字阳数分布不是均匀的；v3 改十八字阳/阴掩码经 SplitMix64 混成 256 桶，阈值 131/256（51.17% 男，约 105:100），祖德每 ±50 移动 8/256，纯阳反女/纯阴反男优先；`birth::tests` 11 条全过；R66 v3 矩阵 68 个出生 34 男 / 34 女（100:100），千人大臂 33 男 / 34 女（97.06:100）。
- R65 年龄别 CFR 与 MMR/NMR 参照（2026-11-30）：CFR 改 CDC 2016–17 有症状病例表 `[1,1,1,5,90]` bp；新增 CDC 与瑞士 MMR/NMR 两份参照 JSON；`health::tests` 6 条全过。
- R66 S6-E7a 多 seed 多年回放（2026-11-30，completed）：28 人 × 3 年 × 8 seed 与 1000 人 × 1 年 × 8 seed，release `worldctl` 并发 8，16/16 世界 ok；两条 `replay --to` 均 `first_divergence=null`。合并 68 出生 / 96 死亡 / 8,672 人年，CBR 7.841‰、CDR 11.070‰（瑞士参照 8.7/7.93）；千人大臂 67 出生 / 86 死亡 / 8,000 人年，CBR 8.375‰、CDR 10.750‰；出生性别 33 男 / 34 女（97.06:100），合并 34/34。同时修 `WorldSession::advance` 的调用边界裁剪（R66 第一轮 tick 10,000 replay 分叉）与 `summarize.mjs` 的 8,760 tick/年除数（原 365 把 8,672 人年放成 208,128）。`S6-E7a` 仍 D2：没有分年龄生育率、真实生命表、家庭户迁移，也未跑 8 seed × 10 年。
- 提交：R55 `2f48303`、R54 `56aedd2`、R53/R52 `f2137e1`、R51 `3cfc5bd`、R50 `cc536d8`、R49 `0f3c80d`、R48 `6c12adf`、R47 `3a8886b`、R46 `039d290`、R45 `31db719`、R44 `df84663`、R43 `4a9cac1`、R42 `5beaa77`、R41 `f4899f0`、R40 `27bad2b`（2026-11-30）。
- `SchemaVersion=38`，`GeneratorVersion=4`，52 个出货系统。
- Rust：**207 段 / 4,138 passed / 9 ignored / 1 filtered**（R66 全量实测，`--no-fail-fast --jobs 1 --test-threads=1`，exit 0；R62 为 4,127，R63–R66 新增 11 条：`decision_log` 3、`access` 2、`app-api` 2、`birth` 1（净增）、`health` 2、`session` 1）。
- `just test-population`：**183.7 秒 exit 0**（R66 最终复跑，`jobs/r66-e7a-multiseed/test-population-v4.txt`）。六臂 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项与 R56 逐位相同，六条 `state_hash` 全部不变（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`），band 宽度一条未改。
- `just verify`（全量门禁，~40 分钟）：R40 收口时跑，见 `jobs/r40-ledger-cleanup/verification.md` §6。
- 十年：28 人 87,600 tick，分块与一次进程同 `state_hash=05cc9d7a…`；归档 100,835 条 / 9,131,407 字节。
- Studio：86 test files / 1,299 passed（R38 实测，`npx tsc --noEmit` + `npx vitest run`，本机无 pnpm）；契约包 30 passed。
- `S6-E10` / `S7-E10`（`CAP-128`）：D2；`S6-E11` / `S7-E11`（`CAP-129`）：D2；`S6-E13` / `S7-E13`：D2；`S6-E14`/`S7-E14`、`S6-E15`/`S7-E15`、`S6-E17`/`S7-E17`：D1（R53 判终局，不做 / OPEN-49）；`S6-E4`/`S7-E4`（`CAP-125`）：D2；`S6-E5`/`S7-E5`（`CAP-126`）：D2；`S6-E16`/`S7-E16`（`CAP-127`）：D2；CAP 总数 **105**；D3=1（`S6-E3`，R41）。
