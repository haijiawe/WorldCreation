//! 第一批（batch-1）系统集。
//!
//! 53 个出货系统构成了这段模拟切片（`ALL_META` 是唯一权威清单）。每个系统住在自己的模块里，暴露一个稳定的
//! [`META`](SystemMetaDescriptor) 常量（见模块级 `META`），并且是无状态的，因此注册表可以
//! 只持有一个装箱实例，在每个到期的 tick 上运行它。
//!
//! 最后两个是 JOB-0009 的：`15` 为模型没有代为发言的每个 being 裁决一个意图，`16` 写出
//! 结构化的 tick 摘要。两者合在一起，正是让一个世界**在完全没有模型**的情况下也能运行的
//! 原因 —— 离线规则见 [`cognition_system`]，禁散文规则见 [`chronicle_system`]。
//!
//! | id | 系统 | 阶段 | 周期 | 读 | 写 |
//! |----|--------|-------|---------|-------|--------|
//! | 51 | [`HydrologySystem`]     | [`world_domain::Stage::DerivePhysical`] | 1  | Meta, Physical | Physical |
//! | 1  | [`CalendarSystem`]     | [`world_domain::Stage::CommitFacts`]    | 1  | Meta, Physical, Society | Narrative |
//! | 2  | [`NeedsSystem`]        | [`world_domain::Stage::ResolveDomains`] | 1  | Society   | Society   |
//! | 3  | [`MovementSystem`]     | [`world_domain::Stage::DecideLocal`]    | 1  | Physical, Society | Society |
//! | 4  | [`ResourceSystem`]     | [`world_domain::Stage::ResolveDomains`] | 6  | Physical, Society | Physical, Society |
//! | 5  | [`ContactSystem`]      | [`world_domain::Stage::Sense`]          | 1  | Society   | Narrative |
//! | 6  | [`NarrativeSystem`]    | [`world_domain::Stage::CommitFacts`]    | 1  | Physical, Society, Narrative | Narrative |
//! | 7  | [`AgricultureSystem`]  | [`world_domain::Stage::ResolveDomains`] | 12 | Physical, Ecology, Meta | Economy |
//! | 8  | [`ProductionSystem`]   | [`world_domain::Stage::ResolveDomains`] | 12 | Economy, Society | Economy |
//! | 9  | [`ConsumptionSystem`]  | [`world_domain::Stage::ResolveDomains`] | 1  | Economy, Society | Economy, Society |
//! | 10 | [`MarketSystem`]       | [`world_domain::Stage::ResolveDomains`] | 1  | Economy   | Economy, Polity |
//! | 11 | [`PopulationSystem`]   | [`world_domain::Stage::ResolveDomains`] | 24 | Physical, Economy, Society | Society, Economy |
//! | 12 | [`FactionSystem`]      | [`world_domain::Stage::ResolveDomains`] | 12 | Society   | Society   |
//! | 13 | [`TechnologySystem`]   | [`world_domain::Stage::ResolveDomains`] | 24 | Physical, Society, Civilization | Civilization |
//! | 14 | [`CivilizationStageSystem`] | [`world_domain::Stage::ResolveDomains`] | 24 | Society, Civilization | Civilization |
//! | 15 | [`CognitionSystem`]    | [`world_domain::Stage::DecideLocal`]    | 1  | Physical, Society, Economy, Narrative | Society, Narrative |
//! | 16 | [`ChronicleSystem`]    | [`world_domain::Stage::CommitFacts`]    | 1  | Society, Narrative | Narrative |
//! | 17 | [`TradeSystem`]        | [`world_domain::Stage::ResolveDomains`] | 1  | Physical, Economy | Economy, Polity |
//! | 18 | [`NatureWorldSystem`]  | [`world_domain::Stage::DerivePhysical`] | 1  | Meta, Physical, Ecology, Narrative | Physical, Ecology, Narrative |
//! | 19 | [`NatureLifeSystem`]   | [`world_domain::Stage::ResolveDomains`] | 12 | Meta, Physical, Ecology, Society, Narrative | Physical, Ecology, Society, Narrative |
//! | 20 | [`LawSystem`]          | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Economy, Polity, Narrative | Society, Polity, Narrative |
//! | 21 | [`InformationSystem`]  | [`world_domain::Stage::ResolveDomains`] | 1  | Narrative, Society, Economy | Narrative |
//! | 22 | [`LifeCycleSystem`]    | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Physical, Narrative | Narrative |
//! | 23 | [`UnderworldSystem`]   | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Narrative | Narrative |
//! | 24 | [`CultureSystem`]      | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Physical, Narrative | Narrative |
//! | 25 | [`ReligionSystem`]     | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Physical, Narrative | Narrative |
//! | 26 | [`CustomsSystem`]      | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Physical, Narrative | Narrative |
//! | 27 | [`SportsSystem`]       | [`world_domain::Stage::ResolveDomains`] | 1  | Society, Physical, Narrative | Narrative |
//!
//! # 社交-c 切片（id 25 到 27）
//!
//! JOB-0036 的三个系统是宗教、风俗与语言、竞技与英雄这一批。它们延续 id 20 到 24 的
//! facts-only 纪律：教派、皈依、冲突、神化与法轮是 `religion.*` 种类；地域风俗、禁忌
//! 违犯、丧葬礼制与语言变迁是 `customs.*` 与 `language.*` 种类；赛会、加冕、觉醒、功业
//! 与陨落是 `sports.*` 与 `hero.*` 种类。**它们中没有一个给
//! [`crate::state::WorldState`] 增加字段**；schema 仍是版本 5，内核向量与黄金世界
//! （golden 世界）原封未动。
//!
//! 旧引擎是 Godot/TypeScript 的状态机，在渲染循环上维护可变映射（`ReligionEngine.ts`、
//! `CustomsEngine.ts`、`LanguageScriptEngine.ts`、`SportsCompetitionEngine.ts`、
//! `HeroEngine.ts`）。把它们照搬成可变状态意味着改 schema，于是每一个都改为重新推导：
//! 某地某日对某个教派的信仰，是对其创立与皈依事实的一次折叠；一个地域的风俗是**该地域
//! 身份的纯函数**；一场赛会的冠军是对活力与饥饿的**纯评分**。这就是这三个系统只写
//! [`world_domain::StateLens::Narrative`] 的原因。
//!
//! 验收标准由模块而不是由系统的勤勉来保证：
//!
//! * **教派冲突不重复** —— [`crate::religion::ReligionLedger::conflicted`] 从已提交的事实
//!   作答，而 [`crate::religion::Conflict`] 自带年份，因此这条规则跨重启依然成立，无需
//!   记忆任何标志位。
//! * **信仰状态可追溯** —— [`crate::religion::ReligionLedger::belief_in`] 能复现任意一天的
//!   信仰；教派、神化与法轮读整份日志，而皈依与冲突读一个有界窗口。
//! * **区域/族群映射完整** —— [`crate::customs::missing_regions`] 与
//!   [`crate::customs::undescribed_languages`] 就是那个查询，它们为空恰好等价于每个地域
//!   两种记录齐备。
//! * **违反事件有界** —— [`crate::customs::CustomsLedger::violated_in`] 在每 tick 上限
//!   之外，只允许每个 being 每个当地年一次违犯。
//! * **赛果确定** —— [`crate::sports::contest`] 给每个活着的 being 打分，而
//!   [`crate::sports::Tournament::from_event`] 拒绝任何违反评分序或破平规则的记录，因此
//!   一条赛会事实不可能描述一个无法复现的结果。
//! * **英雄状态与死亡一致** —— [`SportsSystem`] 的陨落分支在**每一个** tick 都运行，因此
//!   一位死去的英雄在其死亡可见的那个 tick 就已陨落，永远不会再获得更晚的功业。
//!
//! 阶段内的顺序：三个标识符中 `25` 最小，好让死亡在被埋葬之前先被神化；`26` 居中，好让
//! 礼制在它所框定的竞技之前存在；`27` 最后，好让英雄能在它觉醒那天举行的葬礼赛会上加冕。
//! 三者都在 `24` 之后运行，且三者都是串行的，理由与 id 20 到 24 相同：日志是同一个 lens。
//!
//! # 社会切片（id 22 到 24）
//!
//! JOB-0032 的三个系统延续 id 20 与 21 的 facts-only 设计。教育、创伤、疾病、就医、
//! 羁绊、释奴、暴动、帮派、秘密会社、工程、引证、建筑、节庆与演出一律是**事件** ——
//! `life.*`、`underworld.*` 与 `culture.*` 种类 —— 且没有一个给
//! [`crate::state::WorldState`] 增加字段。schema 仍是版本 5，内核向量与黄金世界原封未动，
//! 三项能力中的每一项都仍可重放：审计方在有界窗口上扫描日志即可重新推导出账本
//! （[`crate::life::ledger`]、[`crate::underworld::ledger`]、[`crate::culture::ledger`]）。
//!
//! 这三项能力的两个判定性质由模块而非系统的善意保证。
//! [`crate::life::LifeLedger::ladder`] 返回一个 being 曾达到的最高层级，而系统只允许写下
//! 不低于它的层级，因此教育史是单调的。[`crate::underworld::transition`] 与
//! [`crate::underworld::identity_transition`] 是（状态 × 动作）上的全函数表；表中没有的
//! 动作没有目标状态，系统在每次写入前都要查表。[`crate::culture::Reference::is_legal`]
//! 拒绝引用一部并非严格更早、且仍然存世的作品，因此引证图不可能含有环。
//!
//! 阶段内的顺序：`22` 在 `23` 之前，因为一次死亡正是解除一段羁绊的东西，而一位丧亲的亲属
//! 又是冥界最容易招募的对象；`23` 在 `24` 之前，因为一个被释奴的 being 是艺术的新赞助人。
//! `24` 最后运行，好让本 tick 的节庆能在同一个 tick 上演。三者都在 `21` 之后运行。
//!
//! id 20 与 21 的那份代价同样适用，也以同样方式支付：这里的每次写入都是
//! [`world_domain::StateLens::Narrative`] 写入，与同阶段中读或写日志的其他每个系统冲突，
//! 因此三者都以 `parallel_safe: false` 到来，而
//! `crates/world-sim/tests/registry_validation.rs` 中钉住的冲突集是重新生成的，不是被放宽
//! 的。
//!
//! # 法律与信息切片（id 20 与 21）
//!
//! [`LawSystem`] 与 [`InformationSystem`] 是 JOB-0026 的两个系统，也是本 crate 中第一对
//! 状态**完全由事实构成**的系统。两者都不给 [`crate::state::WorldState`] 增加字段：一次
//! 判决是一条 `law.verdict` 事件，一条消息是一条 `info.message` 加上每一跳一条
//! `info.spread`。调用方想知道的一切 —— 谁在狱中、一个案子是否已判、谁听到了传闻、
//! 传闻走了多远 —— 都靠在一个有界窗口上扫描叙事日志推导。
//!
//! 这是一次刻意的取舍，而不是疏忽。一个 `prisoners` 或 `messages` 字段会改变每份快照的
//! postcard 布局，并迫使内核向量、黄金世界与人口基线全部重新生成；而事实日志让 schema
//! 停在版本 5，同时仍让两项能力可重放、可审计。
//!
//! 代价是：监禁必须由*那些原本会无视它的系统*来执行：[`production_system`] 与
//! [`movement_system`] 在它们的读取中声明 [`world_domain::StateLens::Narrative`] 并跳过
//! 囚犯，这是一次真实读取，因此在注册表的并行冲突表中是一次真实冲突。
//! `crates/world-sim/tests/registry_validation.rs` 中被钉住的冲突集是重新生成的，不是被
//! 放宽的。
//!
//! 阶段内的顺序很重要。`20` 在 `21` 之前运行，因为一份判决是下一个系统可以拿来传播的
//! 事实，而两者都在 `19` 之后运行，好让它们看到本 tick 的生态与社会写入。`21` 刻意排在
//! 最后：它把本 tick 的事实变成新闻。
//!
//! 同一个 lens 可以同时出现在一个系统的 `reads` 与 `writes` 中：那是一次读-改-写，
//! [`SystemRegistry::new`] 接受它。同阶段两个*不同*系统之间的冲突，只对声明了
//! `parallel_safe: false` 的系统放行 —— 本批中每个系统都是这样；见
//! [`SystemRegistry::parallel_conflicts`]。
//!
//! 执行顺序是 `(stage, SystemId)` 升序，这就是日历摘要落在 `CommitFacts`、排在 tick 中
//! 更早发生的一切之后的原因。在 `ResolveDomains` 内，标识符刻意分配得让食物链在同一个
//! tick 内按因果顺序运行：7 产出谷物，8 把它磨成粉，9 吃掉粉与谷物，10 给剩下的定价并
//! 结清交易。后面的系统能看到前面系统的写入，因此 `MarketSystem` 报的正是食物被吃掉那个
//! tick 的价格。
//!
//! # 社会切片（id 11 到 14）
//!
//! 四个社会系统排在经济之后，同样按因果顺序运行：11 把谷物变成人，12 把这些人组织成
//! 派系，13 把人口及其带来的接触花在下一项技术上，14 把技术花在下一个文明阶段上。每一个
//! 都读取同 tick 内前一个写下的内容，因此一次出生在它发生的那个 tick 就能被派系与阶段
//! 系统统计到。
//!
//! 它们刻意比经济慢：人口、技术与阶段是 24 tick，派系是 12 tick。一次出生或一次发现是
//! 持久事实，而不是每 tick 的流量；而恒等式
//! `initial_alive + births - deaths == population_total` 只有在出生以测试能观察到的步长
//! 到来、而不是每 tick 都来时，才是一条有用不变量。
//!
//! 这四个中没有一个可以杀死一个 being。死亡仍留在原处：当饥饿到达区间顶端时，
//! `NeedsSystem` 把 `Being::alive` 置为 false，本 crate 中没有任何其他东西写这个标志。
//!
//! # 贸易切片（id 17）
//!
//! [`TradeSystem`] 在 `ResolveDomains` 内最后运行，排在市场为本 tick 的产出与消费定价
//! 之后，因此它看到的价格与经济的参与者看到的一样。它把谷物从每座高于目标库存的市场
//! 搬到每座低于目标的市场，为路线的每一跳烧掉一部分货物，并把一笔商会税缴入
//! [`crate::state::Polity::treasury`]。它的跳数是**由地域 id 推导出的伪度量，而不是路网**
//! —— 状态里既没有坐标也没有边；这份声明的能与不能见该模块的文档。
//!
//! # 与 job 表的偏差
//!
//! [`MarketSystem`] 声明 `writes: [Economy, Polity]`，而不是 `[Economy]`：它征收的税必须
//! 抵达 [`crate::state::Polity::treasury`]。运行时规则是：一个系统声明它的 `run` 实际
//! 触及的那些 lens，因此描述符说的是真话，而 job 报告记录这处差别。[`TradeSystem`] 出于
//! 同样的理由声明同一对：那笔税是钱，而钱住在 polity 里。

pub mod aging_system;
pub mod agriculture_system;
pub mod bureaucracy_system;
pub mod calendar_system;
pub mod chronicle_system;
pub mod civilization_stage_system;
pub mod cognition_system;
pub mod construction_system;
pub mod consumption_system;
pub mod contact_system;
pub mod culture_system;
pub mod customs_system;
pub mod diplomacy_system;
pub mod dynasty_system;
pub mod exploration_system;
pub mod extraction_system;
pub mod faction_system;
pub mod family_system;
pub mod farming_system;
pub mod frontier_system;
pub mod husbandry_system;
pub mod hydrology_system;
pub mod industry_system;
pub mod information_system;
pub mod land_system;
pub mod law_system;
pub mod life_cycle_system;
pub mod logistics_system;
pub mod maintenance_system;
pub mod market_system;
pub mod military_system;
pub mod movement_system;
pub mod narrative_system;
pub mod nature_life_system;
pub mod nature_world_system;
pub mod needs_system;
pub mod occupation_system;
pub mod opinion_system;
pub mod polity_system;
pub mod population_system;
pub mod production_system;
pub(crate) mod rain_climatology;
pub mod relief_system;
pub mod religion_system;
pub mod resource_system;
pub mod seir_system;
pub mod soil_system;
pub mod sports_system;
pub mod technology_system;
pub mod trade_system;
pub mod underworld_system;
pub mod war_system;

use world_domain::SystemMetaDescriptor;

use crate::error::RegistryError;
use crate::registry::SystemRegistry;
use crate::system::System;

pub use aging_system::AgingSystem;
pub use agriculture_system::AgricultureSystem;
pub use bureaucracy_system::BureaucracySystem;
pub use calendar_system::CalendarSystem;
pub use chronicle_system::ChronicleSystem;
pub use civilization_stage_system::CivilizationStageSystem;
pub use cognition_system::CognitionSystem;
pub use construction_system::ConstructionSystem;
pub use consumption_system::ConsumptionSystem;
pub use contact_system::ContactSystem;
pub use culture_system::CultureSystem;
pub use customs_system::CustomsSystem;
pub use diplomacy_system::DiplomacySystem;
pub use dynasty_system::DynastySystem;
pub use exploration_system::ExplorationSystem;
pub use extraction_system::ExtractionSystem;
pub use faction_system::FactionSystem;
pub use family_system::FamilySystem;
pub use farming_system::FarmingSystem;
pub use frontier_system::FrontierSystem;
pub use husbandry_system::HusbandrySystem;
pub use hydrology_system::HydrologySystem;
pub use industry_system::IndustrySystem;
pub use information_system::InformationSystem;
pub use land_system::LandSystem;
pub use law_system::LawSystem;
pub use life_cycle_system::LifeCycleSystem;
pub use logistics_system::LogisticsSystem;
pub use maintenance_system::MaintenanceSystem;
pub use market_system::MarketSystem;
pub use military_system::MilitarySystem;
pub use movement_system::MovementSystem;
pub use narrative_system::NarrativeSystem;
pub use nature_life_system::NatureLifeSystem;
pub use nature_world_system::NatureWorldSystem;
pub use needs_system::NeedsSystem;
pub use occupation_system::OccupationSystem;
pub use opinion_system::OpinionSystem;
pub use population_system::PopulationSystem;
pub use production_system::ProductionSystem;
pub use relief_system::ReliefSystem;
pub use religion_system::ReligionSystem;
pub use resource_system::ResourceSystem;
pub use seir_system::SeirSystem;
pub use soil_system::SoilSystem;
pub use sports_system::SportsSystem;
pub use technology_system::TechnologySystem;
pub use trade_system::TradeSystem;
pub use underworld_system::UnderworldSystem;
pub use war_system::WarSystem;

pub use crate::stage::ambiance::StageSystem;
pub use crate::stage::anchor::FateSystem;

/// 本批每个系统的元数据，按 `(stage, SystemId)` 升序排列。
pub const ALL_META: [SystemMetaDescriptor; 53] = [
    nature_world_system::META,
    hydrology_system::META,
    contact_system::META,
    movement_system::META,
    cognition_system::META,
    occupation_system::META,
    aging_system::META,
    needs_system::META,
    resource_system::META,
    agriculture_system::META,
    production_system::META,
    consumption_system::META,
    market_system::META,
    population_system::META,
    faction_system::META,
    technology_system::META,
    civilization_stage_system::META,
    trade_system::META,
    nature_life_system::META,
    law_system::META,
    information_system::META,
    life_cycle_system::META,
    underworld_system::META,
    culture_system::META,
    religion_system::META,
    customs_system::META,
    sports_system::META,
    bureaucracy_system::META,
    diplomacy_system::META,
    dynasty_system::META,
    war_system::META,
    military_system::META,
    exploration_system::META,
    frontier_system::META,
    crate::stage::ambiance::META,
    crate::stage::anchor::META,
    industry_system::META,
    land_system::META,
    construction_system::META,
    extraction_system::META,
    maintenance_system::META,
    farming_system::META,
    husbandry_system::META,
    logistics_system::META,
    relief_system::META,
    seir_system::META,
    family_system::META,
    calendar_system::META,
    narrative_system::META,
    chronicle_system::META,
    polity_system::META,
    // R52：舆论排在政治之后——信任读的是当天合法性，两者同在 CommitFacts。
    opinion_system::META,
    // R78：表土在舆论之后——它只在世界年边界读物理/物质层，不依赖当天的社会状态。
    soil_system::META,
];

/// 建出全部五十三个系统的注册表。
///
/// # Errors
///
/// 只有在描述符无效时才返回 [`RegistryError`]，而那是本
/// crate 的 bug 而不是调用方所能触发的情形：这些元数据是编译期常量。
pub fn default_registry() -> Result<SystemRegistry, RegistryError> {
    default_registry_where(|_| true)
}

/// 从出货系统列表构建注册表，只保留 `keep` 接受的系统。
///
/// 这是唯一点名各系统类型的地方。刻意只运行一个子集的调用方
/// ——测量台架、旧 job 的回放——会过滤这份列表，而不是自己写一份
/// 列表，这样新加入批次的系统无法悄悄到不了它：它要么
/// 通过 `keep`，要么被点名写进调用方的拒绝列表，而调用方可以断言
/// 两者合起来覆盖 [`ALL_META`]。
///
/// # Errors
///
/// 只有在描述符无效时才返回 [`RegistryError`]，而那是本
/// crate 的 bug 而不是调用方所能触发的情形：这些元数据是编译期常量。
pub fn default_registry_where(
    keep: impl Fn(&SystemMetaDescriptor) -> bool,
) -> Result<SystemRegistry, RegistryError> {
    let mut systems: Vec<Box<dyn System>> = vec![
        Box::new(CalendarSystem::new()),
        Box::new(NeedsSystem::new()),
        Box::new(MovementSystem::new()),
        Box::new(OccupationSystem::new()),
        Box::new(AgingSystem::new()),
        Box::new(CognitionSystem::new()),
        Box::new(ResourceSystem::new()),
        Box::new(ContactSystem::new()),
        Box::new(NarrativeSystem::new()),
        Box::new(ChronicleSystem::new()),
        Box::new(AgricultureSystem::new()),
        Box::new(ProductionSystem::new()),
        Box::new(ConsumptionSystem::new()),
        Box::new(MarketSystem::new()),
        Box::new(PopulationSystem::new()),
        Box::new(FactionSystem::new()),
        Box::new(TechnologySystem::new()),
        Box::new(CivilizationStageSystem::new()),
        Box::new(TradeSystem::new()),
        Box::new(NatureWorldSystem::new()),
        Box::new(HydrologySystem::new()),
        Box::new(NatureLifeSystem::new()),
        Box::new(LawSystem::new()),
        Box::new(InformationSystem::new()),
        Box::new(LifeCycleSystem::new()),
        Box::new(UnderworldSystem::new()),
        Box::new(CultureSystem::new()),
        Box::new(ReligionSystem::new()),
        Box::new(CustomsSystem::new()),
        Box::new(SportsSystem::new()),
        Box::new(WarSystem::new()),
        Box::new(MilitarySystem::new()),
        Box::new(BureaucracySystem::new()),
        Box::new(DiplomacySystem::new()),
        Box::new(DynastySystem::new()),
        Box::new(ExplorationSystem::new()),
        Box::new(FrontierSystem::new()),
        Box::new(StageSystem::new()),
        Box::new(FateSystem::new()),
        Box::new(IndustrySystem::new()),
        Box::new(LandSystem::new()),
        Box::new(ConstructionSystem::new()),
        Box::new(ExtractionSystem::new()),
        Box::new(MaintenanceSystem::new()),
        Box::new(FarmingSystem::new()),
        Box::new(HusbandrySystem::new()),
        Box::new(crate::systems::logistics_system::LogisticsSystem::new()),
        Box::new(crate::systems::relief_system::ReliefSystem::new()),
        Box::new(SeirSystem::new()),
        Box::new(FamilySystem::new()),
        Box::new(crate::systems::polity_system::PolitySystem::new()),
        Box::new(crate::systems::opinion_system::OpinionSystem::new()),
        Box::new(crate::systems::soil_system::SoilSystem::new()),
    ];
    systems.retain(|system| keep(system.meta()));
    SystemRegistry::new(systems)
}

#[cfg(test)]
mod tests {
    use world_domain::Stage;

    use super::*;

    #[test]
    fn the_default_registry_holds_every_system() {
        let registry = default_registry().expect("default registry");
        assert_eq!(registry.len(), 53);
        assert_eq!(ALL_META.len(), registry.len());
    }

    #[test]
    fn every_stage_bucket_is_sorted_by_system_id() {
        let registry = default_registry().expect("default registry");
        for stage in Stage::ALL.iter().copied() {
            let ids: Vec<u16> = registry
                .systems_at(stage)
                .map(|system| system.meta().id.get())
                .collect();
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            assert_eq!(ids, sorted, "stage {stage} is not ordered by id");
        }
    }

    #[test]
    fn the_declared_metadata_match_the_live_registry() {
        let registry = default_registry().expect("default registry");
        for (declared, system) in ALL_META.iter().zip(registry.systems()) {
            assert_eq!(declared, system.meta(), "ALL_META is out of order or stale");
        }
    }

    #[test]
    fn the_society_systems_are_all_serial() {
        for meta in [
            population_system::META,
            faction_system::META,
            technology_system::META,
            civilization_stage_system::META,
        ] {
            assert!(
                !meta.parallel_safe,
                "system {} must not claim to be parallel safe",
                meta.id
            );
            assert_eq!(meta.stage, Stage::ResolveDomains);
        }
    }
}
