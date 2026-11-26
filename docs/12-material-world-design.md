# 12. 物质世界层设计

> 状态：已定稿，按本文件实施。JOB-0096 已交付第一段（地块、建筑、采伐），JOB-0097 已交付第二段（职业与劳动），JOB-0098 已交付第三段（建筑真实成本与材料量纲），JOB-0099 已交付第四段（食物按公斤计价，价格回到现实量级），JOB-0100 已交付建筑维护，JOB-0101 已交付年龄与寿命（schema 14），JOB-0102 已交付田块与作物（schema 15），JOB-0103 已交付畜群（schema 16）；JOB-0104 已交付载具、矿脉与仓储（schema 17）。JOB-0108 已交付钱的闭环（经济层，不动 schema）：税、工资、抽成、罚金、贪污五条路都改成「钱从某个人手里出去」，世界开局给每个居民一笔钱包，货币总量从此守恒。JOB-0105 已交付自定义内核二期（内容包与建世界入口）：用户可以把内容包放进数据目录、导成 `.wcpack.zip` 再导入回来，并能用它建世界——本单零重钉，因为内容包机制长在规则代码之外。JOB-0109 已交付器物履历（按实体查它做过什么，三条来源合并；如实记录物质层当前没有落盘时间线，器物履历通常 0 行且 `coverage` 为 `partial`）。JOB-0110 已交付仓储搬运（车到站先入仓、仓粮能被吃到，冲突集 726 → 733）。JOB-0111 已交付代际转账（出生由同地点育龄长辈出「十分之一、封顶 200 文」，寿终由同地点活人继承、无人继承归国库、饿死的钱包次日补结；一分钱不新印，货币总量仍守恒；冲突集 733 → 735）。JOB-0112 已交付国库赈济（国库每天拿最多两成发给「又饿又穷」的活人，钱只在人与人之间转；冲突集 735 → 767，系统 47 个）。JOB-0113 已交付内容包文档编辑（改一份文档要过路径安全、JSON、结构三关，再换目录落盘并回读自检，失败时盘上一字节不变）。JOB-0114 已交付「世界规则变成数据」（十五条规则进 `WorldState.rules`，默认值直接引用旧常量，六组读数一位没动，schema 17 → 18）。JOB-0115 已交付保存冲突检测（带摘要保存，不一致就拒绝）。JOB-0116 已交付在途运输（车在路上，抵达才挪地点，schema 18 → 19）。JOB-0117 已交付地点面板按地点分组与窄屏密度。JOB-0118 已交付「物质实体进事件流」（`has_entity` 与 `place_of` 认了物质六张表，施工、维护、耕作、畜牧、开采、运输六个系统开始发物质事件，器物履历第一次查得到东西；`Narrative` 写面让冲突集 767 → 887，六组读数一位没动、只六条 `state_hash` 换）。JOB-0119 已交付面板分组可展开与物质层逐行解码校验（每个实体行带 `group_code`，地点面板的分组能点开看个体；前端只对物质层逐行严格核对）。JOB-0120 已交付「规则再搬八项」：生育与育龄、职业权重、工资份额、贸易抽成与损耗、迁徙门槛、贪污额度、赈济阈值、畜群承载都进了 `WorldState.rules`，`SchemaVersion` 19 → 20；默认值逐位等于旧常量，六组读数一位没动、只六条 `state_hash` 换。2026-11-22 按用户「按真实世界来」的要求加了两节：§13 真实性审计（逐条对现实，指出食物是唯一必须穿透式重标定的地方）与 §14 四层分工（规则/模板/实例/界面）。设计目标是让世界里的
> 「地、房子、车、田、牛马、矿、仓」变成有身份、有归属、有耗损的实体，而不是内容包里几张没人读的表。
>
> 三处已确认的取向（2026-11-22）：范围由实现者定，先做产权与分工（地、房、仓、劳动）；粒度要完整，
> 不合并阶段；生成器保留「原始世界」形态作为对照，即没有物质层的世界也要能跑。
>
> **2026-11-25 口径变更：** 核心重写（`docs/13` R6）把“供水网”重新纳入 M5 必做；本文件 §2 的“电网/管网：明确不做”只代表 JOB-0096–0122 的历史范围，不再是当前口径。R6 之前只能写“尚未做”，不能写“决定不做”。
> **2026-11-27 口径变更（R6 落地）：** §2 表格「电网/管网」行与 §7 第 1 条已按 R6 实际范围改写：供水网（水源/水厂/管网/用户四段的账）已做，落在 `WorldState.water`，`SchemaVersion` 23 → 24；电网、真实流体、热量传导仍未做。

## 1. 现在到底有什么

| 层 | 已有的东西 | 是什么形态 |
| --- | --- | --- |
| 空间 | `Region{x,y,climate_code,food_capacity}`、`Location{region,name,food_stock,food_capacity,regen_per_tick}` | 9 个区域 × 若干地点；`x,y` 是唯一空间信息（曼哈顿距离） |
| 人 | `Being{id,name,location,hunger,energy,alive}` | 六个字段，没有年龄、职业、住所、技能、家庭 |
| 生态 | `Ecology.species`（47 个模板、trophic_code）、生物量账本 | 只有聚合生物量，没有个体牲畜 |
| 经济 | `Market{goods: BTreeMap<GoodId, GoodLedger>}`、`purses`、`treasury`、`recipes` | 26 种货、价格与库存；钱在国库与钱包之间搬 |
| 物质 | `Material.catalog`（26 条 `GoodDef`） | 目录有定义，**没有任何实体** |
| 内容 | `works.json` 9 条（房/仓/坊/厩/磨/板车/船/飞机）、`breeds.json` 5 条、`crops.json` 7 条、`material.json` | 校验通过，**没有任何系统读它们** |

一句话：**定义齐了，实体一个都没有。** 所以世界里没有一块属于谁的地、没有一间能住人的房、没有一辆
能装货的车、没有一群有主人的牛、没有一块能播种的田。人靠「克」吃饭，产出靠每 tick 的抽象公式，
钱靠抽税印出来。

## 2. 完备性清单：现实要素 → 现状 → 缺口

| 现实要素 | 现状 | 覆盖 | 缺口 | 归属 |
| --- | --- | --- | --- | --- |
| 土地与地权 | 只有 `Location` 点，无面积、无归属 | ✗ | 地块、面积份额、持有人、租金、欠租收回 | 阶段 1 |
| 住房 | 无 | ✗ | 建筑实体、居住者、容量、损毁 | 阶段 2 |
| 仓储 | 只有市场账本库存，无上限 | ✗ | 仓容、超限损耗、仓在谁手里 | 阶段 2 |
| 劳动与职业 | `production_system` 只数「地点上有几个人」 | △ | 职业、工作地点、技能、工资来源 | 阶段 3 |
| 种地与田块 | `agriculture_system` 按容量×季节×生态直接加粮 | △ | 田块、播种、生长、灌溉、收割 | 阶段 4 |
| 家畜 | 只有物种生物量 | ✗ | 畜群、品种、头数、饲养、产奶/毛/蛋、屠宰 | 阶段 5 |
| 载具与运输 | `trade_system` 抽象运货（每路线每 tick ≤120 g） | △ | 载具实体、载货量、油耗、路线占用 | 阶段 6 |
| 矿脉与燃料 | `ore/coal/charcoal` 是货，但无人生产 | ✗ | 矿脉实体、储量、品位、开采 | 阶段 7 |
| 伐木与林地 | 无 | ✗ | 林地地块、树蓄积、再生 | 阶段 7 |
| 器物履历 | `Artifact` 实体类型存在但无人创建 | ✗ | 器物是载具/工具，带 owner 与历史 | 阶段 2/6 |
| 水与灌溉 | `Location` 没有水；`crops.water_bp` 有字段无人读 | ✗ | 水体/水井、灌溉强度 | 阶段 4 |
| 钱与信用 | 只有 `treasury` + `purses`，无借贷 | △ | 地租、工资、货款三条真实流转 | 阶段 1/3 |
| 天气与灾害 | 已有天气概率与灾害事件 | ✓ | （够用，灾害对建筑的破坏在阶段 2 接上） | — |
| 医疗/治安/教育 | `life_cycle_system` 有疾病/创伤码；法律有裁决 | △ | 机构实体（医院/衙门/学堂）不做 | 明确不做 |
| 供水网 | 四段的账已进 `WorldState.water`（R6） | △ | 真实流体（管径/压力/拓扑）不做 | R6 已交付 |
| 电网 | 无 | ✗ | 明确不做 | — |
| 热量传导 | 无 | ✗ | 明确不做 | — |

## 3. 设计总览

全部新实体都挂在 `WorldState.material` 段里（该段由 JOB-0095 建立，append-only），共用一条主线：

```
人 ──劳动──> 地块/建筑/田块/畜群/矿脉 ──产出──> 货物 ──载具──> 市场 ──钱──> 地租/工资/货款
```

四条铁律（每一阶段都必须满足）：

1. **产出要有人**：没有职业、没有在场的人，就不产出。
2. **货物守恒**：从某个仓库出去多少，另一个仓库就进来多少（扣损耗），任何环节不许凭空生成。
3. **钱守恒**：工资、租金、货款只在 `purses` 与 `treasury` 之间搬；唯一的「铸币」仍是抽税（OPEN-26）。
4. **实体有身份**：每块地、每间房、每辆车、每群畜、每块田、每条矿脉都是 `EntityId`，可追溯、可引用、能进器物履历。

## 4. 数据模型草案

### 4.1 实体类型（`EntityKind` 追加，codes 11..=16）

`crates/world-domain/src/id.rs` 的 `closed_enum!` 明确写着「新种类按下一个未用 code 追加，到 255」。
实际追加顺序（以代码为准）：`Parcel = 11`、`Structure = 12`、`Field = 13`、`Herd = 14`、
`Deposit = 15`、`Vehicle = 16`。JOB-0096 先加了地块与建筑，JOB-0102 加田块、JOB-0103 加畜群、
JOB-0104 加矿脉与载具；中间没有插队，也没有复用。

### 4.2 结构与字段

```rust
pub struct Parcel {            // 地块：一个 location 内的一份土地份额
    pub id: EntityId,
    pub location: EntityId,
    pub kind: ParcelKind,      // Arable | Woodland | Pasture | Urban | Mine | Water
    pub area_bp: u32,          // 千分之一 land share，同一 location 合计 ≤ 10_000
    pub holder: Option<EntityId>,   // Being | Faction | 空（无主）
    pub rent_bp: u32,          // 产出分成（厘）
    pub improved_bp: u32,      // 改良度，影响产量
    pub arrears_days: u32,
}

pub struct Structure {         // 建筑：房、仓、坊、厩、磨
    pub id: EntityId,
    pub location: EntityId,
    pub parcel: EntityId,
    pub work: u16,             // works.json 的 id（0..=8）
    pub owner: Option<EntityId>,
    pub condition_bp: u32,     // 0 塌 … 10_000 好
    pub progress_bp: u32,      // 施工进度；=10_000 才可用
    pub built_at: Option<Tick>,
    pub stores: BTreeMap<GoodId, Grams>,  // 只对仓/坊有意义
}

pub struct Field {             // 田块
    pub id: EntityId,
    pub parcel: EntityId,
    pub crop: u16,             // crops.json 的 id
    pub sown_at: Tick,
    pub growth_bp: u32,        // 0..=10_000
    pub water_bp: u32,         // 灌溉充足度
    pub owner: Option<EntityId>,
}

pub struct Herd {              // 畜群
    pub id: EntityId,
    pub breed: u16,            // breeds.json 的 id
    pub parcel: EntityId,
    pub head_count: u32,
    pub condition_bp: u32,
    pub owner: Option<EntityId>,
    pub fed_bp: u32,
}

pub struct Vehicle {           // 载具
    pub id: EntityId,
    pub work: u16,             // cart / boat / aeroplane
    pub at: VehiclePlace,      // At(location) | EnRoute{from,to,arrives_at}
    pub cargo: BTreeMap<GoodId, Grams>,
    pub condition_bp: u32,
    pub owner: Option<EntityId>,
}

pub struct Deposit {           // 矿脉
    pub id: EntityId,
    pub location: EntityId,
    pub good: GoodId,          // ORE | COAL | STONE
    pub reserve_g: Grams,
    pub grade_bp: u32,
}
```

`Being` 追加（append-only）：`home: Option<EntityId>`（`Structure`）、`occupation: Occupation`（u8 闭集：
`None/ Farmer/ Herder/ Artisan/ Trader/ Official`）、`workplace: Option<EntityId>`、`skill_bp: u32`。

`Location` 追加 `water_bp: u32`（水源充足度，灌溉与饮用）；`SpeciesRecord` 追加 `domestic_role: u8`
（`None/ Meat/ Milk/ Wool/ Egg/ Draught`），把 47 个模板里可驯化的几类标出来。

### 4.3 变异（新增，全部走 applier 校验）

```
FoundParcel / TransferParcel / SetParcelRent / ImproveParcel / SeizeParcel
FoundStructure / AdvanceConstruction / DamageStructure / RemoveStructure
StoreGoods / WithdrawGoods
SowField / GrowField / HarvestField / Irrigate
FoundHerd / MoveHerd / SetHerdSize / FeedHerd / SetHerdCondition
CommissionVehicle / BoardCargo / DisembarkCargo / MoveVehicle / SetVehicleCondition
MineDeposit
AssignOccupation / SetHome / PayRent / PayWage
```

事件 kind（进编年史与归档）：`material.parcel_found/parcel_transferred/rent_paid`、
`material.structure_built/structure_removed`、`material.field_sown/field_harvested`、
`material.herd_founded/herd_sized`、`material.vehicle_commissioned/vehicle_moved`、`material.ore_mined`。

## 5. 阶段划分（每个阶段一个 job）

十一个阶段压成十个 job：合并是为了让每次重钉金样都能覆盖一组互为前提的改动，而不是为了省事。JOB-0099 起先做三轮「真实化」（食物量纲、建筑维护、年龄与寿命），再做田块、畜群、载具与自定义。

| job | 名称 | 主要交付 | 状态 |
| --- | --- | --- | --- |
| JOB-0096 | 地块、建筑与仓储 | `Parcel` + `Structure` + `WORKS`；`land_system`(38) 按气候与人头**发**地（生成器一块地都不摆）、`construction_system`(39) 由居民攒材料推进施工、`extraction_system`(43) 林地出木材/矿地出石料与矿石/水面出鱼；schema 11 | **已交付** |
| JOB-0097 | 职业与劳动 | 职业与住所**不挂在 `Being` 上**，而是同位表 `Society.roles`（`Role { trade, workplace, home, skill_bp }`，缺席即无业）——全仓约 150 处 `Being { .. }` 字面量，加必填字段等于全部翻改。`occupation_system`(44) 每 24 tick 按本地产出条件派职业（农夫/林工/矿工/磨坊工/烘焙/织工/铁匠/木工/泥瓦匠）、按住所容量发床位、给在职者加技能；`production_system` 只数**对上牌的人**；`market_system` 只给在职者发工资并按技能加权。**偏差**：工资仍从公帑出，雇主实体要等 JOB-0100 | **已交付** |
| JOB-0098 | 建筑真实成本与材料量纲 | 商品目录 26 → 28（黏土、秆草），每种货带 `mass_kg_per_unit`（0 = 按「份」计）；`WORKS` 按真实配比重写（茅屋 木 2.5 t + 土 1 t + 草 1.5 t；瓦房 木 6 t + 石 20 t + 铁 80 kg；磨坊 石 40 t）；`extraction_system` 删掉一刀切 `PER_WORKER_G = 100` 改成按货种各算日产量（木 7 / 石 10 / 矿 5 / 土 8 / 草 6 / 鱼 3），林地出木、矿地出石与矿、水面出鱼、耕地出土与草、牧地出草 | **已交付** |
| JOB-0099 | 食物按公斤计价 | 13 种食物 `mass_kg_per_unit = 1`，基准价按现实每公斤价重写（谷 6、口粮 12、面包 18、猪肉 60、牛肉 90、奶 12…），价格带与目标库存全派生；`nutrition_bp` 一个数都没改——它本来就自洽（饥饿 600 基点/天、谷物 600 基点/公斤 = 一天一公斤）。**偏差**：原计划的「货币 ×100 分币」没有做，见 §13.1 的理由表。穿透式重标定，金样与六对照组全部重钉 | **已交付** |
| JOB-0100 | 建筑维护 | `maintenance_system`(45) 每「天」按 `wear_bp_per_day(build_ticks)` 折旧（寿命 = 工期 × 300 天），掉到 `REPAIR_THRESHOLD_BP`(7,000) 以下由本地 `Trade::BUILDER` 从市场账本扣料按 `repair_materials` 修回，料不够整步不动；床位与容量按 `scaled_capacity` 打折；完好度归零 `RemoveStructure`；折旧与维修合成一条变异（`RepairStructure` ordinal 41），免得同 tick 同字段写两次 | **已交付** |
| JOB-0101 | 年龄与寿命 | 同位表 `Society.lives`（`Life { age_days, lifespan_days }`，缺席按成年人算）——不碰 `Being` 的约 150 处字面量。`aging_system`(46) 每 24 tick 首次见到一个人时按 `RngScope::new(world_seed, 46, Tick::ZERO)` 抽签（起始年龄走 12 桶金字塔：1/6 孩子、4/6 育龄、1/6 老人；寿数 50–90 岁），之后每「日」长一天，到达寿数就 `SetBeingAlive false` 并落 `being.died`（12 B 负载与饿死逐字节一致）；年龄与寿数合成一条 `SetBeingLife`（ordinal 42）写绝对值。读者系统各管一头：`occupation_system` 用 `aging::can_work` 排除童工、`population_system` 用 `aging::fertile_at` 只数育龄成年人。schema 13 → 14 | **已交付** |
| JOB-0102 | 田块与作物 | `Field`（`EntityKind::Field` = 13）+ `Catalog.crops` 七种作物 + `farming_system`(47)：有耕地、有能长的作物、账本里有种子就开田（一块地只能一块田）；田按作物自己的 `grow_ticks` 一天长一截，满了以后本地真雇着农夫才收，收成 = 单产 × 面积/100 × 季节 × 供水/需水写进本地粮食账本，进度归零重长。供水看本地有没有水面地块与气候（沙漠三成雨水）。**与野生采集并存**：没有按耕地比例扣掉采集量，否则开局即饥荒（见 `docs/11` 偏差） | **已交付**（2026-11-22） |
| JOB-0103 | 畜群 | `Herd`（`EntityKind::Herd` = 14）+ `Catalog.breeds` 五种品种 + `husbandry_system`(48)：牧场有 `PASTURE` 地块、本地有牧民（`Trade::HERDER`）、账本里垫得起「每头每天口粮 × 头数 × 25 天」的料就开群（一块地只能一群，3 头起）；此后每「天」按头数从本地市场账本扣料，扣到多少算 `fed_bp`，体况按 `(fed_bp − 5,000)/10` 每天升降，吃饱的产奶/毛/蛋（牛 800 克奶、羊 5 克毛 + 60 克奶、鸡 60 克蛋）、超承载量的（每 500 份额养一头）按品种的 `yields` 一次性出栏肉与皮，体况归零整群消失。`breeds.json` 新增 `daily_yields` 字段（`#[serde(default)]`，老包不写也读得进），内容哈希变。**与田块抢同一本粮账**：干冷地方的粮会被牧场吃掉（见 `docs/11` §17） | **已交付**（2026-11-23） |
| JOB-0104 | 载具、矿脉与仓储 | `Vehicle` + `Deposit` + `logistics_system`（第 49 号系统）；有载具时按**载重**把**所有货**运到缺口最大的地点并烧木炭，无载具退回 `trade_system` 的肩挑（只搬粮）；矿脉储量按地块面积发、采空只剩石头；`SetStructureStores` 与 `SetVehicleCargo` 都按容量拦超量；`SchemaVersion` 16 → 17；`EntityKind` 加 `Deposit = 15`、`Vehicle = 16` | 已交付（2026-11-24） |
| JOB-0105 | 自定义内核二期 | 用户包 CRUD、`create_world` IPC、导入导出 `.wcpack.zip`、`content_hash` 校验：包目录 `<data>/content-packs/<pack_id>/` 与 `assets/content/` 同构，`load_from_dir` 直接读；导入过三关（路径安全 → 字节一致 → 结构可读），归档只接受 STORED；宿主命令 31 → 39；`create_world` 把「用户包 → 世界」接上 | **已交付**（2026-11-25） |
| JOB-0106 | 自定义编辑器 UI | studio 第 6 页「内容包」（id `content`，插在「世界」之后）：列目录名/文件数/字节数/来源/content_hash/是否可载入，详情列包内每个文件的路径与 sha256，六个操作（新建＝复制内置包或空白最小包、删除、导入、导出、重新校验、用它建世界），八类原因码翻中文。**不做**：包内文件内容编辑（八分区表单/文本编辑器）——规则集编译仍未做，界面里没有可编辑的规则字段。`tsc` / `vitest`（1,186 passed）/ `ui-class-check` 三条专项门禁全绿，四条仓库门禁全绿且零重钉 | **已交付（2026-11-25）** |
| JOB-0107 | 物质层界面 | 后端新增 `StateLayerKind::Material`（第五层）与 `state_view/material.rs`（九个只读行类型：region/location 计数行 + 地块种类/作品种类/作物/品种/矿种/载具种类明细行，十三个全局 `total_*`），契约导出类型 93 → 102；前端加「物质」标签页（总览指标 + 按地区/地点计数 + 六类明细）、经济页新增「货物目录」表（基准价/每吨价/营养/保质/单位质量，`mass_kg_per_unit == 0` 显示「质量未知」而不是 0 元）、地图物质图层与图例、`LocationInterior` 按作品种类分组并附田块与畜群。**不做**：编辑、推流、器物履历抽屉（缺选中态与历史链，见 `docs/11` §22） | **已交付（2026-11-25）** |
| JOB-0108 | 钱的闭环 | 不在物质层计划内，但物质层一旦有价格与工资就必须先把它做对：税、工资、抽成、罚金、贪污五条路全部改成「钱从某个人手里出去」，`materialise` 给每个居民发一笔开局钱包（唯一造币点），`MoneySupply` 只数国库与钱包；600 tick 货币总量增长恰好为 0 | **已交付**（2026-11-25） |
| JOB-0109 | 器物履历 | 新增按实体查履历的读口（`crates/app-api/src/history.rs`）：三条来源（内存事件 / 归档 / 状态事实）合并、tick 倒序、行上标 `source`；`limit` 默认 100 上限 1000，越界报错不夹边界；三个原因码（`invalid-entity-id` / `unknown-entity` / `limit-out-of-range`）——实体不存在**报错而不是返回空数组**；物质读模型新增 `LocationMaterialRow.entities` 让每件器物可点；前端新增履历面板与两处入口，把「查到了但还没记到」与「读不出来」分成两句不同的话。**如实说明**：物质六张表在事件日志里结构上不可能出现（内核 `has_entity` 不认它们、十个物质系统不发事件），所以器物履历通常 0 行、`coverage` 恒 `partial`。导出类型 102 → 106 | **已交付（2026-11-25）** |
| JOB-0110 | 仓储搬运 | `logistics_system` 卸货时先把能放的吃食放进目的地已落成的粮仓（判据 `nutrition_bp > 0 && perish_ticks == 0`），超出容量的才进市场账本；`consumption_system` 进食时市场不够就吃仓里的（仓粮按 `GoodDef::base` 计价，不许零元）。容量判据收成一个函数 `store_capacity_in`，仍然只有粮仓按克算。**不做**：没人主动补货、仓没有主人分账、仓粮在市场上不可见。冲突集 726 → 733 | **已交付（2026-11-25）** |
| JOB-0111 | 代际转账 | 钱在人与人之间转，不新印一分：`crates/world-sim/src/inheritance.rs` 提供 `newborn_gift(parent_purse)`（钱包十分之一、封顶 `NEWBORN_PURSE_CAP = 200`，太薄就是 0）与 `heir_shares(total, heirs)`（均分、余数给第一个）；`population_system` 出生时从同地点育龄长辈扣钱给孩子（一 tick 一个长辈只写一次钱包）、`aging_system` 第二趟结遗产（同地点活人平分、无人继承进国库、死者钱包清零，并每天补结饿死者的钱包）；`applier` 新增 `require_being_or_planned_birth` 让「同一 change set 里先造人再写钱包」通过校验。**不做**：家庭/户、抚养义务与遗弃、继承顺序与遗嘱、遗产税。冲突集 733 → 735 | **已交付（2026-11-25）** |
| JOB-0112 | 国库赈济（回收口的对侧） | 国库只收不支，钱往一处沉。新建 `crates/world-sim/src/systems/relief_system.rs`（`SYSTEM_ID = 50`、`RUN_EVERY_TICKS = 24`、`Stage::ResolveDomains`）：每天从国库里拿最多两成（`RELIEF_BUDGET_BP = 2_000`），按 `EntityId` 升序找「饿度 ≥ `RELIEF_HUNGER_BP = 6_000` 且钱包 < `RELIEF_PURSE_FLOOR = 30` 文」的活人，每人发 `RELIEF_GRANT = 20` 文，钱从国库转进钱包。国库不足即停，绝不透支；一分钱不新印，`tests/population/tests/money.rs` 的「总量增长为 0」继续成立。冲突集 735→767，系统 46→47，census 26→27，coverage `CORE` 24→25。**已交付（2026-11-25）**。 |
| JOB-0113 | 内容包文档编辑 | 内容包机制补上「能改内容」：`crates/app-api/src/content/documents.rs`（新建）提供 `read_pack_file` / `write_pack_file`，宿主 IPC 是 `read_content_pack_file` / `write_content_pack_file`。写入口顺序固定：`check_pack_id` → 路径安全（`crate::export::paths` 挡 `..` 与绝对路径）→ 拒 `manifest.json`（摘要由程序算）→ 文件必须已存在 → 体量上限 → 合法 JSON → 在**临时副本**上跑 `world_content::load_from_dir` 的结构、物质、配方图三关 → 把新树写进 `%data%/.content-edit-{pack}-{correlation}` 再两次同卷 `rename` 换目录（第二次失败换回旧包）→ 回读核对包级摘要与那一行的 `bytes`/`sha256`。失败的每一次都保证「盘上一字节未变」。新增 7 个原因码（`invalid-pack-path` / `unknown-pack-file` / `pack-file-too-large` / `pack-file-not-utf8` / `invalid-pack-json` / `pack-content-rejected` / `pack-manifest-read-only`）与 DTO `ContentPackFileContent`（u64 走十进制字符串、`deny_unknown_fields`）。界面在内容包详情里给每份文档一个文本框：编辑、保存、还原、重新读取。**不新建/不删除/不重命名文档**，只改既有文档内容；不做字段级表单。**已交付（2026-11-25）**。 |
| JOB-0114 | 世界规则变成数据 | 把「一天 24 tick、饥饿涨幅、进食与饱腹阈值、觅食与挪窝阈值、默认税率、一年 360 天、乡野地块份额、六种货的日采出量、一块地最多 20 个工人、沙漠降雨、修缮阈值与用料」十五条规则从 Rust 常量搬进新建的 `crates/world-sim/src/rules.rs` 的 `WorldRules`，随 `WorldState` 一起存进快照（schema 17 → 18）。默认值**直接引用**旧常量而不重写字面量，所以默认规则的世界与之前逐位相同：六组对照的 alive/births/deaths/粮食/运量/抽成一**位**没动，只有六条 `state_hash` 全换。内容包 `rules/material.json` 增加可选的 `rules` 段（缺省＝默认），载入时拒绝明显错误的数字（tick 为 0、份额超 10000、日产量为负等）。**内置包故意不写 rules 段**，否则要连带重算 manifest 与 `verify.rs` 里硬钉的三个值。**已交付（2026-11-25）**。 |
| JOB-0115 | 保存冲突检测 | 内容包文档保存时带上「打开时的 sha256」，与盘上当前摘要不一致就报 `pack-file-changed-since-open`，整次保存取消、盘上一字节不动、草稿留着，界面给「重新读取」。不给摘要仍可保存（兼容脚本与批量导入），空串等同没给。零仿真影响。**已交付（2026-11-25）**。 |
| JOB-0116 | 在途运输 | 载具不再在同一个 tick 里跨地点瞬移。`Vehicle` 追加 `in_transit: Option<Transit>`（`origin`/`destination`/`arrive_tick`），两条新变异 `DepartVehicle`（ordinal 52，validate 要求车不在途、起点等于当前位置、`arrive_tick > 当前 tick`、总重不超载重）与 `SetVehicleArrived`（ordinal 53，只有到站才把 `location` 挪过去）。跳数同 region 为 1、跨 region 为 `1 + 曼哈顿距离` 钳 1..=3，一趟路 = 跳数 × 24 tick。燃料与磨损在**出发时**结算，掉完好度后按新载重削一遍货。`SchemaVersion` 18 → 19。六组对照读数一位未动（六组世界里没有落成的载具，两条新路径一次没进），只有六条 `state_hash` 换。冲突表仍 767、系统仍 47。**已交付（2026-11-25）**。 |
| JOB-0117 | 地点面板按地点分组 + 窄屏密度 | `LocationMaterialRow` 追加三份只统计本地点的分组（`structure_groups`/`field_groups`/`herd_groups`，复用既有行类型，无新增导出类型），地点面板改读行内分组、总览仍读顶层；窄屏（≤900px）媒体查询把每格压成一列、字号与间距缩一档、SVG 文字反而抬一档，不隐藏任何计数。零重钉。**已交付（2026-11-25）**。 |
| JOB-0118 | 物质实体进事件流 | 物质层的六个系统（施工 39、维护 45、耕作 47、畜牧 48、开采 43、运输 49）开始往编年写事件：落成、修葺、倒塌、收成、添口、出栏、死光、采空、上路、到站，共十种，payload 只带这一件事必需的字节（收成的克数、剩余头数、抵达 tick）。`WorldState::has_entity` 补上 material 六张表，`place_of` 补六个分臂——物质实体自己记着 `location`，所以事件地点是内核按当时的状态记下的，不是事后倒推。**创建那一刻仍然不发事件**（开地、开矿、开田、开群、造车），所以刚物化出来的世界查物质实体仍是空履历，`coverage` 是 `partial` 且 `notes` 用中文写明这一段没记。冲突集 767 → 887（六个系统各多一个 `Narrative` 写面，与已有写者及彼此两两成对），系统仍 47、`SchemaVersion` 仍 19。六组读数一位未动，只有六条 `state_hash` 换。**已交付（2026-11-23）**。 |
| JOB-0119 | 面板分组可展开 + 物质层逐行解码校验 | `MaterialEntityRow` 追加 `group_code: u16`（地块取 `parcel.kind.code()`、建筑与载具取 `work`、田块取 `crop`、畜群取 `breed`、矿脉取 `good.code()`），与分组行的键逐字相同，前端据此把「作品 3 号」与「作物 3 号」分开。前端解码器新增 `MATERIAL_TABLES` 与 `assertMaterialRows`，只在 `layer === material` 时逐行核对字段（这一层是唯一把行拿去下钻的层，缺字段会印出关于世界的假话），其余四层仍只校验 body 顶层。地点面板与地点内部面板的分组列改成可展开的 `button aria-expanded`，展开后逐个列出个体并可点开查履历。导出类型数不变，契约生成物只多一个字段。零重钉。**已交付（2026-11-23）**。 |
| JOB-0120 | 世界规则再搬八项 | `WorldRules` 追加三十个字段与 `OccupationRules`/`HandsRule` 两张嵌套表：生育与育龄（育龄**存年**，天数按 `days_per_year` 现算）、职业权重与五个 `hands_for` 阈值、工资底薪与手艺增长、贸易每跳抽成与损耗及额外跳数、迁徙压力门槛与富裕倍数与回流冷却与规模上下限、贪污概率与查获率与单笔额度与每 tick 上限、赈济饥饿线与钱包下限与额度与预算份额、畜群承载分母与开群头数口粮体况。八个系统改读 `state.rules`，纯函数（`wage_weight`、`gain_skill`、`herd_capacity_heads`、`should_migrate`、`worth_migrating`、`moved_into_recently`、`migration_size`、贸易四函数）改签名传 `&WorldRules`。内容包 `rules` 段新增对应可选字段与七类拒绝条件；`SchemaVersion` 19 → 20 | **已交付（2026-11-23）** |

三个与计划不同的地方，都是实现时改的：

1. **地不是生成器切的，是系统发的**。用户要求「建筑都是生物造起来的」，同一句话也适用到地上：世界开局一块地都没有，`land_system` 按当时的人口与气候发出去。收益是「原始世界」不需要另写一条生成路径——同一个生成器，只要把三个物质层系统关掉就是原始世界。
2. **仓储提前到第一段，但只做了壳**。`Structure.stores` 与 `SetStructureStores` 已落地（写绝对值，重放不双倍入账），但没有入库/出库系统，`granary` 的容量也不拦。真正让仓有意义要等职业与劳动（JOB-0097）之后。
3. **成本改成真实配比，而且商品第一次有了质量量纲**（JOB-0098）。原计划把这一条放在「田块与作物」之后，实现时提前了：田块要读同一张作物与材料表，先把量纲定下来更省事。世界原来只有「份」，食物两克顶一天，原料沿用同一套小数字，于是「二十克木材盖一间房」。现在每种货声明一个单位多少公斤，建筑用料按真实配比写（一间茅屋两吨半木料、一吨土、一吨半草），采伐按货种各算各的日产量而不是把一百克摊平。

「原始世界」对照组的落地方式随之改变：不再新增一个 archetype（那会让内容包、`the_pack_declares_the_eleven_archetypes`、world-golden 向量数一起变），而是**用系统开关表达**——census 的 `--nature`/`--trade`/`--movement` 已经是这个形状，物质层沿用同一套做法。

## 6. 关键设计决策

| 编号 | 决策 | 理由 |
| --- | --- | --- |
| D1 | 地块挂在 `Location` 上，`area_bp` 表示该地点的土地份额，不新增空间维度 | 世界目前只有 9×N 的区域格；引入连续坐标会同时推翻贸易距离、地图渲染与全部金样，收益不匹配 |
| D2 | 每类实体都用 `EntityId`（新增 6 个 kind） | 器物履历、转移、追溯都要求「有身份」；用下标会随重排失效 |
|   D2.1 | kind 按 11..=16 追加，不改已有 0..=10 的数值 | `id.rs` 的注释把「code 是冻结 id 布局的一部分」写成不变量；改号等于换所有金样 |
| D3 | 新实体全部进 `WorldState.material`，字段 append-only | 与 JOB-0095 已经定下的规矩一致；顶层字段只追加、不重排（今天共 12 个：9 基础段 + `material` + `rules` + `world_ruleset`） |
| D4 | 劳动是唯一把人接到生产上的桥 | 现在 `production_system` 只数地点上的人数，任何人都是万用工人；不修这条，「种地」「做工」都只是换个名字的公式 |
| D5 | 保留旧路径作为退化分支 | 没有田块的地点仍走 `agriculture_system`，没有载具的世界仍走 `trade_system`。这样六臂里 `trade_off`/`forage_only` 的行为可以被解释，也避免一次改动同时推翻所有读数 |
| D6 | 钱的唯一来源仍是抽税 | OPEN-26 已定；新加的工资/地租/货款全部在两个既有账户之间搬，绝不让 `AddPolityTreasury` 出现在新系统里 |
| D7 | 每个阶段都要能在「不引入该实体」的世界里空转 | 生成器要能造出「原始世界」（无地块无建筑）与「定居世界」两种，否则六臂基线没有对照组 |
| D8 | 自定义只改「定义」，不改「规则代码」 | 用户能改商品价格、配方、作物周期、建筑成本；不能改守恒律、不能改货币来源。否则确定性审计没法做 |

## 7. 明确不做

- 电网、真实流体、热量传导：世界是 tick 级离散模型，这些会把它变成另一个项目。**供水网不在其列——R6 只做水源/水厂/管网/用户四段的账（取水上限 + 份额 + 损失 + 缺口），不做流体：没有管径、没有节点水头、没有拓扑求解，也没有压力场。**
- 天气物理与灾害机制的细化（已有 6 类灾害日概率，够用）。
- 医院/衙门/学堂这类「机构实体」：先有房，再有机构；本轮只做房。
- 个体动物的逐只追踪（CAP-036 已有「个体观察」的派生视图，不建实体）。
- 连续空间坐标（见 D1）。

## 8. 门禁与重钉成本

每个阶段都会撞到同一批门禁，必须提前认账：

| 项 | 为什么会变 |
| --- | --- |
| `tests/world-golden`（234 向量） | 生成器一旦切地块/造建筑，L0–L6 输出就变 |
| `tests/kernel-vectors`（50 向量） | `EntityKind` 新增 6 个 code 会进 id 布局向量 |
| 六臂基线（`tests/population/baseline.json`） | 新系统进注册表，六臂行为与 `state_hash` 全变 |
| `registry_validation.rs` 的 887 条冲突表 | 每个新系统都新增读/写集，必须整表重生成（JOB-0092 的做法：临时 dumper 打印字面量 → 按行替换 → 删临时文件） |
| `SchemaVersion` | 每阶段至少 +1（当前 21，见 `crates/world-domain/src/version.rs`） |
| `ui-class-check` | 界面阶段每个新组件都会加类名与 token |
| 归档体积 | 新事件种类会增长（JOB-0093 实测约 625 B/tick） |

## 9. 三个问题的结论

1. **范围**：先做「地 + 房 + 仓 + 劳动」。产权是所有权的底座，没有它，田与畜产出的东西不知道归谁。
2. **阶段粒度**：不合并，按 §5 的八个 job 走。合并会让单个 job 一次撞上四五类重钉，差异更难解释。
3. **原始世界对照组**：要，但用系统开关表达，不新增 archetype（理由见 §5 末段）。

## 13. 真实性审计：每个数字从哪来，离现实多远

「按真实世界来」不能靠感觉，得把关键数字摊开逐条对。下面每一行都是当前代码里的值，不是设想。

| 量 | 现在的值 | 单位 | 现实里 | 差距 | 结论 |
| --- | --- | --- | --- | --- | --- |
| 一件木材 | 50 kg，基准价 30 | 钱/件 | 原木约 0.5–1 元/kg | 0.6 钱/kg，比值合理 | **真实** |
| 一件石料 | 50 kg，基准价 35 | 钱/件 | 碎石约 0.05 元/kg | 0.7 钱/kg，偏贵但同量级 | 基本真实 |
| 一件铁 | 10 kg，基准价 140 | 钱/件 | 生铁约 4–6 元/kg | 14 钱/kg，偏贵约 3 倍 | 基本真实 |
| 一间茅屋 | 木 2.5 t + 土 1 t + 草 1.5 t | 吨 | 简易棚屋 2–3 t 木料 | 同量级 | **真实** |
| 一间瓦房 | 木 6 t + 石 20 t + 铁 80 kg | 吨 | 石木民居 20–40 t 石 | 同量级 | **真实** |
| **一件谷物** | 基准价 6，**一件 = 1 公斤**（JOB-0099 之后） | 钱/件 | 谷物约 2–3 元/kg | **6 钱/公斤** | 基本真实（仍偏贵 2–3 倍） |
| **一人一天吃多少** | 饥饿每 tick 涨 50 基点、一天 12 tick 涨 600 基点；谷物 600 基点/公斤 | 公斤 | 1–1.5 公斤 | **0.6 公斤/天** | 基本真实（偏低：吃到「不饿」才停，攒到 2000 基点才吃） |
| 食物的「件」与材料不同 | 食一件 = 1 公斤，石一件 = 50 公斤（JOB-0099 之后） | — | 不同货本来就按不同包装计价 | 差 50 倍但都有声明 | 可接受（`mass_kg_per_unit` 说清每一件多少公斤） |
| 贸易运力 | 无载具时每路线每 tick 120「克」且只运粮；有载具时按载重（板车 200、船 600、飞机 300）运所有货，一趟烧 2% 木炭 | 克 | 一辆板车 200–500 kg | 板车 200 克，仍比真车小三个数量级 | 半真实（JOB-0104 已接上载具，量纲仍偏小） |
| 运输损耗 | 每跳 400 基点（4%），至少 1 克 | — | 短途 1–5% | 合理 | 基本真实 |
| 抽税 | 交易额的 10%（`tax_bp` 默认） | — | 商税 5–10% | 合理 | 基本真实 |
| 工资 | 抽税的 50% 发给在职者，按技能加权 | — | 工资来自雇主收入 | 没有雇主 | 半真实 |
| 货币来源 | 只有抽税（OPEN-26） | — | 中央银行 | 单一 | 有意的简化 |
| 一格地块 | `area_bp` 是「份额」，0–10000 | 基点 | 亩/公顷 | 没有面积单位 | 不真实（JOB-0102 会碰） |
| 采伐日产量 | 木 7 / 石 10 / 矿 5 / 土 8 / 草 6 / 鱼 3 件/人日 | 件 | 伐木工 2–5 m³/日 ≈ 1.5–4 t | 木 350 kg/人日 | 偏保守但同量级 |
| 建筑寿命 | 按工期折旧，茅屋 5 年 / 瓦房 16 年，低于 70% 由泥瓦匠修（JOB-0100） | 天 | 木屋 30–80 年 | 有折旧与维修 | 偏短但同量级（`build_ticks × 300` 天） |
| 人的寿命 | `Society.lives` 记年龄：育龄 16–50 岁、寿数 50–90 岁（JOB-0101） | 年 | 30–70 岁 | 寿终自然死亡 | 基本真实（偏长寿，婴儿死亡率没建模） |

### 13.1 结论：要重标定的是食物，不是货币（已按此实施）

材料侧一直站得住：按公斤折算后，木 0.6、石 0.7、铁 14 钱/公斤，与现实的相对关系同量级；建筑用料按吨计，也对得上。

食物侧原本是断的，断在「一件食物 = 1 克」而「一人一天只吃 2 克」这两个互相自洽的数字上：粮价 20/份 折算成 20,000 钱/公斤，比石料贵 14,000 倍（现实约 40 倍）。

原来打算同时做「货币 ×100 分币」与「食物按公斤」。实际实施时放弃了分币这一步，只做食物：

| 原计划 | 实际做法 | 为什么不照原计划 |
| --- | --- | --- |
| ① 货币加更小单位（1 钱 = 100 文） | **不做**。`Money` 仍是整数「钱」 | 分币要把全仓金额字面量、上百条断言、所有 UI 格式一起乘 100，改动面远大于收益；真正让价签可比的是「一件是多少公斤」，不是「最小单位有多小」 |
| ② 食物的「件」改成 1 公斤 | **做了**：13 种食物 `mass_kg_per_unit = 1` | 与计划一致 |
| ③ 营养按公斤重标定 | **不用改**：`nutrition_bp` 本来就自洽（饥饿 600 基点/天、谷物 600 基点/公斤 = 一天一公斤） | 原计划以为要除以 1000，核对后发现「一份 = 一克」只是命名错，数值本身已经是对的 |
| ④ 食物基准价改成每公斤几钱 | **做了**：谷 6、口粮 12、面包 18、猪 60、牛 90、奶 12、蛋 24、菜 8、果 9、鱼 20、羊 70、禽 40、面 16 | 价格带（半价到十倍）、目标库存全按基准价派生，一处改到位 |
| ⑤ 重钉四类指纹 | **做了**：kernel-vectors 46 条零变化、world-golden 只换 `content_hash`、物化哈希换一次、六对照组哈希全换且 transport 的 levy 降到约四分之一、`money.rs` 天花板重算 | 与计划一致 |

代价说清楚：这一步之后，历史读数（存活 867、出生 75、死亡 208 之类）不再可比；`money.rs` 的货币增长从 18,807 掉到 **4,011**（价格降了、税基小了），天花板随之从 35,000 收到 **15,000**，而注入「同一笔交易再记一次国库」的故障态仍是 112,767，所以这条门禁依然抓得住它。

剩下的不真实（记在 `docs/11`）：食物价仍比现实贵 2–3 倍；货币最小单位是一钱，小地方一天的工资可能被向下取整成 0。

### 13.2 已经落地的一半（JOB-0099 第 0 步，无动力学影响）

`GoodDefRow` 现在带 `mass_kg_per_unit` 与 `base_price_per_tonne`：石头 700/吨、铁 14,000/吨、木 600/吨；食物在 JOB-0099 之后也有这两个数（谷物 6,000/吨、馒头 18,000/吨）。第 0 步只把「价签不可比」摆到界面上，不改仿真；第 1 步（本节上面那张表）才动价格。

## 14. 规则、模板、实例、界面：四层怎么分

### 14.1 分工

| 层 | 是什么 | 住在哪 | 谁能改 | 判据 |
| --- | --- | --- | --- | --- |
| **规则（库）** | 不变量与演化：守恒、校验、系统推进、确定性 | `crates/`（14 个 crate，核心是 `world-domain` / `world-sim` / `world-gen` / `world-content` / `world-store` / `app-api`） | 只有开发者，改它要重钉全部金样 | 改动会不会让某条不变量失效 |
| **模板（数据）** | 商品、配方、建筑、作物、畜种、命名、气候表 | `assets/content/` 的 15 份 JSON（`include_str!` 进二进制），用户包同构 | 用户（JOB-0105 起） | 改动只让读数变、不让守恒破 |
| **实例（状态）** | 这个世界实际有什么：目录快照、地块、建筑、职业、钱包 | `WorldState`（快照与归档序列化的就是它） | 只能由仿真写入，走变异层 | 是不是「这个世界自己的」数据 |
| **界面（组件）** | React 组件与投影 DTO | `apps/studio/src/`（19 个目录）、`crates/app-api/src/state_view/` | 用户可见，只读投影 | 去掉它，世界照跑 |

### 14.2 为什么模拟里没有 ECS，也没把规则做成「组件」

ECS 的卖点是「组件自由拼装」，代价是**执行顺序与写入集合变成运行期才知道的东西**。这个项目有两条硬要求与之冲突：

1. **逐位可重放**。同一 seed 必须得到同一个 `state_hash`。ECS 里实体遍历顺序、组件插入顺序、并行调度都要额外钉死才等价于现在的固定管线。
2. **每条写入都要被拒绝得了**。现在所有修改都是一条 `Mutation`，`applier::validate` 在落盘前逐条校验（引用存在、范围合法、进度不倒退、货必须已知）。组件直接改字段就没有这个收窄点。

所以本项目的「组件化」落在另外两处：**数据上是「定义 + 实例」**（目录冻结进状态），**代码上是「系统 + 变异」**（41 个系统按阶段排序，只产出变异）。要加一个新玩法，加的是一个系统与几条变异，不是拼一个组件。

### 14.3 什么该进模板、什么必须留在代码里

一条实用判据：**如果改错了会让世界不自洽（钱凭空多、货凭空少、重放不一致），它必须留在代码里；如果改错了只是让世界「换了个口味」，它就该进模板。**

按这条判据，下一步该往模板里搬的是：职业表（现在十个职业硬编码在 `labour.rs`）、采伐日产量（现在在 `extraction_system` 里）、作品容量与建造工日（已在 `works.json`，但 `WORKS` 常量还有一份副本需要收敛）。不该搬的是：守恒律、变异校验、系统的阶段与读写集。
