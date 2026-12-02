//! 系统在运行时填充的变更缓冲区。
//!
//! 系统从不修改 [`crate::state::WorldState`]。它观察一份不可变的
//! [`crate::system::SystemContext`]，并把 [`Mutation`] 值追加到 [`ChangeSet`]；
//! [`crate::applier::apply`] 校验整个集合，然后按固定顺序落地。
//!
//! 每个 mutation 都是自描述的，因此被拒绝的 tick 可以仅凭错误
//! 诊断：[`Mutation::kind`] 指明变体，[`Mutation::aggregate_kind`] 指明聚合
//! 族，[`Mutation::subject`] 指明实体，[`Mutation::field`] 指明字段，
//! [`Mutation::after_text`] 指明目标值。

use std::collections::BTreeMap;

use world_domain::units::Micrometres;
use world_domain::{
    BasisPoints, BeingIntent, CausedBy, EntityId, EntityKind, EventActor, Grams, KindId, Money,
    Payload, SystemId, Tick,
};

use crate::cognition::{FateAnchor, Goal, Memory};
use crate::society::{CivilizationStage, TechNode};
use crate::state::GoodId;

/// 一次针对世界状态的预期写入。
///
/// 这些变体是本切片允许的全部写入。后续 job 会追加
/// 变体；已有的变体永不重命名或重排，因为变体的序数
/// 是提交顺序的一部分。
#[derive(Clone, Debug, PartialEq, Eq)]
// `SetWaterDay` 带整张 25 块水账（约 464 字节），其余变体都小得多。这些 mutation
// 由系统逐个构造、由 applier 逐个消费，从不装进容器或被复制到热点路径上，
// 所以不为压缩变体大小把水账拆成 `Box`（那会引入一次分配，反而更慢）。
#[allow(clippy::large_enum_variant)]
pub enum Mutation {
    /// 设置 being 的饥饿度，单位为基点。
    SetBeingHunger {
        /// 要写入的 being。
        id: EntityId,
        /// 新的饥饿度值，`0..=10_000`。
        value: BasisPoints,
    },
    /// 设置 being 的能量，单位为基点。
    SetBeingEnergy {
        /// 要写入的 being。
        id: EntityId,
        /// 新的能量值，`0..=10_000`。
        value: BasisPoints,
    },
    /// 把 being 移动到另一个地点。
    SetBeingLocation {
        /// 要写入的 being。
        id: EntityId,
        /// being 要迁往的地点。
        location: EntityId,
    },
    /// 标记 being 的存活或死亡。
    SetBeingAlive {
        /// 要写入的 being。
        id: EntityId,
        /// 新的存活标志。
        value: bool,
    },
    /// 设置某地点可用的食物储备。
    SetFoodStock {
        /// 要写入的地点。
        id: EntityId,
        /// 新的储备量，`0..=(capacity of the location)`。
        value: Grams,
    },
    /// 记录某个系统在某个 tick 运行过。
    SetLastRun {
        /// 运行的系统；必须就是这份变更集所属的系统。
        system: SystemId,
        /// 运行所在的 tick；必须就是正在应用的 tick。
        tick: Tick,
    },
    /// 向叙事追加一条已提交的 event。
    AppendEvent {
        /// event 主体；id 与序号由内核分配。
        draft: EventDraft,
    },
    /// 设置 being 正试图做什么。
    ///
    /// 这个 mutation 很特殊：它是 *模拟系统* 唯一不得产生的写入。
    /// intent 是 tick 的输入，等同于 command，因此由
    /// proposal 接入通道
    /// ([`crate::proposal::SYSTEM_PROPOSAL_INTAKE`]) 在 `Stage::ValidateInputs` 阶段撰写，位于
    /// 任何系统运行之前。[`crate::applier::apply`] 会拒绝该变体并返回
    /// [`crate::error::ApplyError::UnexpectedSystem`]（当其他任何系统发出它时），从而
    /// 让“系统读取 intent、只有输入通道写入 intent”成为可检查的性质，
    /// 而不只是一句注释。
    SetBeingIntent {
        /// 要写入的 being。
        id: EntityId,
        /// 新的 intent。
        intent: BeingIntent,
    },
    /// 设置某个市场上一种 good 的账目条目。
    ///
    /// 这四个数字一起传递，因为它们构成一个记账恒等式：一次
    /// 只提高 `produced_last` 却不提高 `stock` 的生产运行是谎言，而
    /// 把它们拆到多个 mutation 会让变更集只落地其中一半。
    SetGoodStock {
        /// 其市场持有该 good 的地点。
        location: EntityId,
        /// 哪一种 good。
        good: GoodId,
        /// 新的存量，`>= 0`。
        stock: Grams,
        /// 自上次记账以来生产的克数，`>= 0`。
        produced_last: Grams,
        /// 自上次记账以来消耗的克数，`>= 0`。
        consumed_last: Grams,
    },
    /// 设置某个市场上一种 good 的报价。
    SetGoodPrice {
        /// 其市场持有该 good 的地点。
        location: EntityId,
        /// 哪一种 good。
        good: GoodId,
        /// 新的每克价格，`>= 0`。
        price: Money,
    },
    /// 设置市场对交易额征收的税率。
    SetMarketTaxRate {
        /// 其市场正被征税的地点。
        location: EntityId,
        /// 税率，`0..=10_000` 基点。
        tax_bp: BasisPoints,
    },
    /// 向某个政体的国库加钱（delta 为负时则从中取钱）。
    ///
    /// 与所有其他变体不同，这个变体是 **累加** 而非赋值。两个系统
    /// 在同一 tick 征收两种不同税时必须都落地，因此 applier 把
    /// delta 累加上去，而不是覆盖余额。
    AddPolityTreasury {
        /// 要加上的金额；可以为负。
        delta: Money,
    },
    /// 设定某个人的钱包余额（CAP-044）。
    ///
    /// 语义是**赋值**而不是累加，和 [`Mutation::AddPolityTreasury`] 相反：钱包只有一个写者
    /// 会同时改它（收工资的 [`crate::systems::market_system`] 与付货款的
    /// [`crate::systems::consumption_system`]），而两者在同一条 tick 里的先后是有序的
    /// （见 [`Mutation::ordinal`]），所以后写的那条必须能看到前一条的结果——这就是为什么
    /// 系统读的是 [`crate::state::Economy::purses`] 的当前值再加自己的增减，而不是发一条
    /// 相对的 delta 让 applier 去猜。
    ///
    /// 不接受负数：欠债在这个切片里没有建模，负余额会让"钱从哪来"多出一条印钞路径。
    SetBeingPurse {
        /// 钱包的主人；必须已经存在。
        id: EntityId,
        /// 新的余额，`>= 0`。
        value: Money,
    },
    /// 给一个地点挂牌，让它正式成为一个市场（CAP-044）。
    ///
    /// 在它之前，市场是"某条流量第一次写这个地点的账本"的副作用；现在挂牌是唯一由规则
    /// 决定的事实。判定在 [`crate::charter::should_charter`]，纯函数，阈值是常量。
    ///
    /// 幂等性由 [`crate::state::Market::chartered_at`] 承担：已经有牌的地点再挂牌会被
    /// applier 拒绝，所以一个地点一生只有一条挂牌事件。
    OpenMarket {
        /// 要挂牌的地点；必须是已存在的 location。
        location: EntityId,
    },
    /// 向世界添加一个派系。
    ///
    /// 派系在这里被 *创建*、永不移除：[`crate::society::MAX_FACTIONS`] 限定了
    /// 最多能存在多少，而成员关系不是一张表——being 所属的派系由这两个
    /// id 经 [`crate::society::partition_members`] 推导，因此没有连接表要写。
    AddFaction {
        /// 派系的新 id；其 kind 必须是 [`EntityKind::Faction`]。
        id: EntityId,
        /// 派系的显示名，`1..=64` 字节。
        name: String,
        /// 派系诞生的 tick。
        founded_tick: Tick,
        /// 力量值，单位为基点，`0..=10_000`；由成员数量推导。
        strength: BasisPoints,
    },
    /// 设置派系的力量。
    ///
    /// 力量是一个 *派生* 数字：[`crate::society::strength_for_members`] 把成员
    /// 数量折算成基点，[`crate::systems::faction_system`] 会在成员关系变化
    /// 时重写该字段。它用 mutation 而非读取时计算，是为了让这个
    /// 值成为状态的一部分，存档无需重新推导即可查看。
    SetFactionStrength {
        /// 要写入的派系；它必须已经存在。
        id: EntityId,
        /// 力量值，单位为基点，`0..=10_000`。
        strength: BasisPoints,
    },
    /// 提升世界的文明阶段。
    ///
    /// 单调：[`crate::applier::apply`] 会拒绝等于或低于当前阶段的
    /// 阶段。空操作会与成功晋升无法区分，而静默
    /// 回退会让门禁被“写入过去”绕过。
    SetCivilizationStage {
        /// 要迁往的阶段；必须严格晚于当前阶段。
        stage: CivilizationStage,
    },
    /// 发现一项技术。
    ///
    /// 技术阶梯是一个严格前缀 ([`TechNode::prerequisites`])：某一级只有在
    /// 所有更早的级别都已在
    /// [`crate::state::Civilization::discovered`] 中时才能被发现，而发现一个已发现的级别
    /// 会被拒绝而不是忽略——两者都不是幂等的。
    DiscoverTech {
        /// 要发现的技术。
        tech: TechNode,
    },
    /// 向世界添加一个 being——这是人口增长的唯一途径。
    ///
    /// `id` 不是自由的：它必须恰好是
    /// [`crate::society::being_id_after`]`(state, k)`，对应这份变更集中的第 k 个 `AddBeing`
    /// ——第一个就是 [`crate::society::next_being_id`]——因为已有的
    /// being 是新 id 唯一允许的来源。applier 会拒绝其他任何值，因此
    /// 系统即使意外也无法从时钟、哈希或运行时分配器铸造 id。
    ///
    /// 这里刻意没有“减少侧”的变体：死亡仍然归
    /// [`crate::systems::needs_system`]，它是唯一被允许写入
    /// [`crate::change::Mutation::SetBeingAlive`].
    AddBeing {
        /// 新 being 的 id；必须是下一个未发放的 being id。
        id: EntityId,
        /// being 的显示名，`1..=64` 字节。
        name: String,
        /// being 出生的地点；必须存在。
        location: EntityId,
        /// 初始饥饿度，单位为基点，`0..=10_000`。
        hunger: BasisPoints,
        /// 初始能量，单位为基点，`0..=10_000`。
        energy: BasisPoints,
    },
    /// 替换某个 being 的 goal——它在一段 tick 内试图达成的事。
    ///
    /// goal 比 [`crate::state::Society::intents`] 更粗粒度、更持久：intent
    /// 是一个 tick 的动作，goal 则解释一连串动作。目标 being 必须已经
    /// 存在；缺失时返回 [`crate::error::ApplyError::UnknownEntity`]，而不是
    /// 静默创建一个心智，因为心智绝不能比其 being 活得更久。
    ///
    /// 写入该变体还会从当前状态刷新 [`crate::cognition::Mind::mood`]：
    /// mood 是派生的，从不被撰写（参见 [`crate::cognition`]）。
    SetMindGoal {
        /// goal 发生变化的 being；必须存在。
        id: EntityId,
        /// 新的 goal。
        goal: Goal,
    },
    /// 在某个 being 的心智中记住一件事。
    ///
    /// being 必须已经存在。`memory.salience` 必须位于 `0..=10_000` 基点
    /// 范围内，并且一个心智最多保留 [`crate::cognition::MEMORY_CAP`] 条回忆：超出
    /// 后最旧的会被丢弃，这正是长期运行世界的有界之处。
    ///
    /// 与 [`Mutation::SetMindGoal`] 一样，落地它会刷新该 being 的 mood。
    PushMemory {
        /// 记住此事的 being；必须存在。
        id: EntityId,
        /// 要追加的回忆。
        memory: Memory,
    },
    /// 在生态账本中替换某个物种的生物量。
    ///
    /// 账本是某物种存在多少的唯一事实来源：每一个更细的
    /// 视图——个体、兽群、卡片——都由它派生，且没有任何东西反向派生回它。
    /// 该值是绝对总量、绝不是 delta，因此写入是幂等的，两个系统
    /// 不会意外地把同一份增长加两次。
    ///
    /// 物种必须在生态名册上，且 `value` 不得为负；写入零
    /// 就是物种灭绝的方式，而灭绝是合法状态而非错误。
    SetBiomass {
        /// 生物量发生变化的物种；必须在名册上。
        species: EntityId,
        /// 新的绝对生物量，`>= 0`。
        value: Grams,
    },
    /// 替换某个物种的三龄级细分（R49）。
    ///
    /// **不是权威**：总量仍由 [`Mutation::SetBiomass`] 决定，这里写的是最近一次生命通路的
    /// 拆分。没有这条变更也没有旧值时读作「全部是成体」（[`crate::state::Cohorts::all_adult`]）。
    SetCohorts {
        /// 发生细分的物种；必须在名册上。
        species: EntityId,
        /// 幼体生物量，`>= 0`。
        juvenile: Grams,
        /// 成体生物量，`>= 0`。
        adult: Grams,
        /// 老体生物量，`>= 0`。
        elder: Grams,
    },
    /// 替换某个区域的演替成熟度（R49）。
    ///
    /// 绝对值，`0..=10_000`。成熟度乘在 `producer_capacity` 上，所以它是承载能力的
    /// 慢变量：退化把它**立刻**压回，恢复按日推进。
    SetSuccession {
        /// 成熟度发生变化的区域；必须存在。
        region: EntityId,
        /// 新的成熟度，`0..=10_000`。
        maturity_bp: i32,
    },
    /// 一次写齐政权的合法性、税收遵从与动荡度（R51）。
    ///
    /// 三者必须来自 `PolitySystem` 的同一次判断：拆成三条独立变更，就给了「只写合法性、
    /// 忘了改遵从」的机会。没有这条变更时读作中性（合法性 5,000、遵从 7,500、动荡 3,000）。
    SetPolityStanding {
        /// 新的合法性，`0..=10_000`。
        legitimacy_bp: u32,
        /// 新的税收遵从率，`0..=10_000`。
        tax_compliance_bp: u32,
        /// 新的动荡度，`0..=10_000`。
        unrest_bp: u32,
    },
    /// 把「上一个世界日界的国库余额」推进到今天（R51）。
    ///
    /// 只由 `PolitySystem` 在每个世界日写；它用「当前 `treasury` − 这条基准」算昨天国库的
    /// 净变化，再拿净值判断「还能撑几天」。它不是第二个账本：钱的流动仍只经
    /// [`Mutation::AddPolityTreasury`]，这里只留一个日界快照。
    SetTreasuryAtLastDay {
        /// 日界时的国库余额，`>= 0`。
        amount: Money,
    },
    /// 替换某个区域的食物容量——其生态系统能支撑的上限。
    ///
    /// 容量是慢变量：它按地理一次性设定，随后被退化侵蚀
    /// 或被恢复提升。它刻意与任何地点的 `food_capacity` 分开，
    /// 后者描述的是仓储而非土地的潜力。
    SetRegionCapacity {
        /// 容量发生变化的区域；必须存在。
        id: EntityId,
        /// 新的绝对容量，`>= 0`。
        food_capacity: Grams,
    },
    /// 替换某个地点的仓储容量与每 tick 再生量。
    ///
    /// 两者都是绝对值，原因同生物量：写 delta 的同步
    /// 在第二次运行时会重复计数。
    SetLocationCapacity {
        /// 容量发生变化的地点；必须存在。
        id: EntityId,
        /// 新的绝对仓储容量，`>= 0`。
        food_capacity: Grams,
        /// 新的每 tick 再生量，`>= 0`。
        regen_per_tick: Grams,
    },
    /// 向生态名册追加一个新物种。
    ///
    /// `id` 不是自由的：它必须恰好是 [`crate::nature::ecology::species_id_after`]`(state, k)`
    /// 对应这份变更集中的第 k 个 `AddSpecies`。applier 会拒绝其他任何值，因此一次出生
    /// 无法从时钟、哈希或运行时分配器铸造 id。
    ///
    /// 新物种在同一份变更集中通过
    /// [`Mutation::SetBiomass`] 连同其生物量一起诞生：名册条目与账本条目是两次写入，而
    /// 没有账本条目的物种与已灭绝物种无法区分。
    AddSpecies {
        /// 新物种的 id；必须是下一个未发放的物种 id。
        id: EntityId,
        /// 物种的显示名，`1..=64` 字节。
        name: String,
        /// 营养级：0 生产者，1 食草动物，2 食肉动物。
        trophic_code: u8,
        /// 初始生物量，`>= 0`。
        biomass: Grams,
    },
    /// 针对某个未来裁决 tick 归档一个故事级锚点。
    ///
    /// 锚点存放在 [`crate::state::Narrative::anchors`]，以 being 将行动的 tick 为键，
    /// 因为 [`crate::cognition::anchor_for`] 只做一次 map
    /// 访问即可查出。这是唯一写该 map 的 mutation：命运引擎拥有
    /// 写入权，认知层拥有读取权，其他模拟系统不得为其自身
    /// 凭空发明锚点。
    TakeAnchor {
        /// 故事发生转折的 being。
        being: EntityId,
        /// 锚点。其 label 是解码时驻留的 `&'static str`，绝不是散文。
        anchor: FateAnchor,
        /// 锚点适用的 tick；绝不早于归档它的 tick。
        tick: Tick,
    },
    /// 划出一块地（JOB-0096）。
    ///
    /// id 不是调用者能挑的：它必须是 `crate::material::parcel_id_after` 给出的下一个号，
    /// 与 AddBeing 同一规矩。同一个地点里全部地块的面积合计不得超过 10_000。
    FoundParcel {
        /// 新地块的 id，必须是下一个未发的号。
        id: EntityId,
        /// 所在地点；必须存在。
        location: EntityId,
        /// 用途。
        kind: crate::material::ParcelKind,
        /// 面积份额，千分之一，必须大于零。
        area_bp: BasisPoints,
        /// 初始持有人；None 表示无主，等人来领。
        holder: Option<EntityId>,
        /// 地租，千分之一。
        rent_bp: BasisPoints,
    },
    /// 换一个持有人；None 表示收归无主（欠租收回，或持有人没了）。
    TransferParcel {
        /// 地块。
        id: EntityId,
        /// 新持有人。
        holder: Option<EntityId>,
    },
    /// 改地租。
    SetParcelRent {
        /// 地块。
        id: EntityId,
        /// 新地租，千分之一。
        rent_bp: BasisPoints,
    },
    /// 改改良度。
    ImproveParcel {
        /// 地块。
        id: EntityId,
        /// 新改良度，0 到 10_000。
        improved_bp: BasisPoints,
    },
    /// 改水土保持措施（R81）。
    SetParcelPractice {
        /// 地块。
        id: EntityId,
        /// 新措施；只允许 `generic` / `contour`。
        practice: crate::practice::ParcelPractice,
    },
    /// 记欠租天数；清零即还清。
    SetParcelArrears {
        /// 地块。
        id: EntityId,
        /// 连欠天数。
        arrears_days: u32,
    },
    /// 在一块地上放线动工。落成前它只是工地：不能存东西，也不能住人。
    FoundStructure {
        /// 新建筑的 id，必须是下一个未发的号。
        id: EntityId,
        /// 所在地点；必须与地块所在地点一致。
        location: EntityId,
        /// 所占地块；必须存在。
        parcel: EntityId,
        /// 作品 id，必须在本世界的作品目录里。
        work: u16,
        /// 主人；None 表示公共工程。
        owner: Option<EntityId>,
    },
    /// 推进施工进度；推到满值的那一 tick 记为落成。
    AdvanceConstruction {
        /// 建筑。
        id: EntityId,
        /// 新进度，0 到 10_000，不许倒退。
        progress_bp: BasisPoints,
    },
    /// 记完好度（灾损、失修）。
    DamageStructure {
        /// 建筑。
        id: EntityId,
        /// 新完好度，0 到 10_000。
        condition_bp: BasisPoints,
    },
    /// 把塌掉的建筑清出状态。
    RemoveStructure {
        /// 建筑。
        id: EntityId,
    },
    /// 整体替换一座仓库里的存货。
    ///
    /// 与 SetBiomass 同一哲学：写的是绝对值，不是增量，所以重放两次不会双倍入库。
    /// 取出就是「写一个更小的表」，因此不需要单独的 WithdrawGoods。
    SetStructureStores {
        /// 建筑。
        id: EntityId,
        /// 新的存货表，克数不得为负。
        stores: BTreeMap<GoodId, Grams>,
    },
    /// 给一个人发职业工牌。
    SetBeingTrade {
        /// 人。
        id: EntityId,
        /// 新职业。
        trade: crate::labour::Trade,
    },
    /// 记一个人在哪座建筑上工。
    SetBeingWorkplace {
        /// 人。
        id: EntityId,
        /// 工作地点，`None` 表示没上工。
        workplace: Option<EntityId>,
    },
    /// 记一个人住在哪座建筑里。
    SetBeingHome {
        /// 人。
        id: EntityId,
        /// 住所，`None` 表示露宿。
        home: Option<EntityId>,
    },
    /// 记一个人的手艺。
    SetBeingSkill {
        /// 人。
        id: EntityId,
        /// 新手艺，0 到 10_000。
        skill_bp: BasisPoints,
    },
    /// 维修：把完好度往回修。
    ///
    /// 与 DamageStructure 分开是因为语义不同：一个是灾损（外部原因），一个是维护（有料、
    /// 有人、按天推进）。分开记，编年史里才分得出「房子塌了」和「房子修好了」。
    RepairStructure {
        /// 建筑。
        id: EntityId,
        /// 修完之后的完好度，0 到 10_000，只能往上。
        condition_bp: BasisPoints,
    },
    /// 记一个人的年龄与寿数（JOB-0101）。
    ///
    /// 年龄与寿数写成一条事实而不是两条：它们永远是同一个人的同一件事，分开写就可能出现
    /// 「长了一岁但寿数还是旧的」这种半条记录。写绝对值，不写增量，重放不会把年龄加两遍。
    SetBeingLife {
        /// 人。
        id: EntityId,
        /// 活了多少天。
        age_days: u32,
        /// 寿数，到了就自然死亡。
        lifespan_days: u32,
    },
    /// 在一块耕地上播种，开出一块田（JOB-0102）。
    ///
    /// 田是「这块地上种了什么」，不是地本身：地块由土地系统划出来，田由农业系统开。
    /// 一块耕地同时只能有一块田，所以这个变异在 applier 里会被拒第二次。
    FoundField {
        /// 新田块的 id，必须正好是下一个。
        id: EntityId,
        /// 地块所在地点。
        location: EntityId,
        /// 播种的地块，必须是耕地。
        parcel: EntityId,
        /// 种什么（`crops.json` 的 id）。
        crop: u16,
    },
    /// 记一块田的成长进度（JOB-0102）。
    ///
    /// 写绝对值而不是「长了一天」：重放两条一样的成长事实只有一条会生效，不会把作物催熟。
    SetFieldGrowth {
        /// 田块。
        id: EntityId,
        /// 新进度，0 到 10_000。
        growth_bp: BasisPoints,
    },
    /// 在牧场上开一群家畜（JOB-0103）。
    ///
    /// 一块牧场同时只养一群，所以这个变异在 applier 里会被拒第二次。
    FoundHerd {
        /// 新畜群的 id，必须正好是下一个。
        id: EntityId,
        /// 地块所在地点。
        location: EntityId,
        /// 放牧的地块，必须是牧场。
        parcel: EntityId,
        /// 养什么（`breeds.json` 的 id）。
        breed: u16,
        /// 开群时几头。
        head_count: u32,
    },
    /// 记一群家畜的头数、体况与年龄（JOB-0103）。
    ///
    /// 写成一条事实而不是三条：三件事每次都是同一群一起变，分开写就可能出现「长了一岁
    /// 但头数还是旧的」这种半条记录。写绝对值，重放不会把日子加两遍。
    SetHerdVitals {
        /// 畜群。
        id: EntityId,
        /// 存栏头数。
        head_count: u32,
        /// 体况，0 到 10_000。
        condition_bp: BasisPoints,
        /// 昨天吃到几分饱，0 到 10_000。
        fed_bp: BasisPoints,
        /// 最高一头多少天大。
        age_ticks: u32,
    },
    /// 把全群死光的畜群清出状态（JOB-0103）。
    RemoveHerd {
        /// 畜群。
        id: EntityId,
    },
    /// 在矿地上发现一条矿脉（JOB-0104）。
    ///
    /// 一块矿地只有一条脉；储量这时候定下来，之后只会被采走，不会再长。
    FoundDeposit {
        /// 新矿脉的 id，必须正好是下一个。
        id: EntityId,
        /// 地块所在地点。
        location: EntityId,
        /// 压着矿脉的矿地。
        parcel: EntityId,
        /// 挖出来是什么货。
        good: u16,
        /// 起初埋了多少克。
        reserve_g: i64,
    },
    /// 记一条矿脉至今挖走多少克（JOB-0104）。
    ///
    /// 写累计绝对值而不是「今天挖了多少」：重放同一条事实不会多挖一遍，也不会把
    /// 储量算成负数——applier 只准这个数变大。
    SetDepositMined {
        /// 矿脉。
        id: EntityId,
        /// 累计挖走多少克。
        mined_g: i64,
    },
    /// 一座落成的载具作品造出一辆车（JOB-0104）。
    ///
    /// 车记着自己是从哪座作品造出来的，所以同一座作品只派生一辆车，重放不会造出车队。
    CommissionVehicle {
        /// 新载具的 id，必须正好是下一个。
        id: EntityId,
        /// 造出它的那座作品。
        structure: EntityId,
        /// 停在哪个地点。
        location: EntityId,
        /// 作品 id（works.json）。
        work: u16,
    },
    /// 记一辆车上的货与完好度（JOB-0104）。
    ///
    /// 写绝对值：一趟出车会把货卸空、把完好度往下调，两件事同一趟一起变，分开写就会
    /// 出现「货卸了但车还是旧的」这种半条记录。
    SetVehicleCargo {
        /// 载具。
        id: EntityId,
        /// 这一趟卸在哪：车停在哪儿本身就是事实，跟着货一起写。
        location: EntityId,
        /// 车里装的货。
        cargo: BTreeMap<GoodId, Grams>,
        /// 完好度，0 到 10_000。
        condition_bp: BasisPoints,
    },
    /// 一辆车装上货出发（在途运输）。
    ///
    /// 只写「出发」这件事：货装上车、从哪儿走、去哪儿、几 tick 后到。地点**不动**——
    /// 车在到站之前还算停在出发地，`Vehicle::location` 只在 `SetVehicleArrived` 里挪。
    /// 这样「按地点找车」看到的一直是「车还没走」，货也不会在两头同时被算上。
    DepartVehicle {
        /// 载具。
        id: EntityId,
        /// 从哪儿出发，必须正好是车此刻停的地方。
        origin: EntityId,
        /// 要去哪儿。
        destination: EntityId,
        /// 哪一 tick 到站，必须晚于当前 tick。
        arrive_tick: Tick,
        /// 车上装着的货。
        cargo: BTreeMap<GoodId, Grams>,
    },
    /// 一辆车到站：位置挪到行程的目的地，行程清空（在途运输）。
    ///
    /// 卸下来的货进哪本账由系统另写 `SetGoodStock`；车里那一份由 `SetVehicleCargo`
    /// 清空。三笔写三个不同的字段，所以同一辆车在同一条 change set 里也不会撞上
    /// applier 的重复写拒绝。
    SetVehicleArrived {
        /// 载具。
        id: EntityId,
        /// 到站时的完好度，0 到 10_000。
        condition_bp: BasisPoints,
    },
    /// 写一格土壤含水量（R4）。
    ///
    /// 逐格写而不是整段覆盖 `WorldState.hydro`：applier 的 plan 阶段要能逐条校验
    /// 「这一格在不在网格里、这个值超没超容量」，一个整段赋值的变体会让那道校验
    /// 形同虚设。写满 1,000 格就是 1,000 条变体，贵一点，但每一条都过同一道门。
    ///
    /// 一格一天最多写一次：同一条 change set 里同一格的第二笔是
    /// [`crate::error::ApplyError::DuplicateWrite`]。
    SetSoilWater {
        /// 行主序的格号（`row * 列数 + column`），必须小于网格格数。
        cell: u32,
        /// 新含水量（微米），必须在 `0 … 土壤桶容量` 之内。
        value: Micrometres,
    },
    /// 写一天的供水账（R6）。
    ///
    /// 整天一次写，而不是逐块写 25 条：这 13 个数组是**一本账**，拆开落库会让「取水 = 供水 +
    /// 漏损」这类闭合断言在中途有一瞬不成立，而 applier 的 plan 阶段只能逐条看见它们。整段
    /// 赋值牺牲了「逐块校验」，换回来的是「要么整天成立、要么整天被拒」。
    ///
    /// 校验仍然在 applier 里做（块数、非负、供给 ≤ 需求、缺口 = 需求 − 供给），系统自己
    /// 不用 `.max(0)` 抹平（`docs/14` §71）。
    SetWaterDay {
        /// 这一天的账：25 块的日账与年账，加上每地点的需求/供给/缺口。
        value: crate::water::WaterNet,
    },
    /// 写一个人的出生台账（R19）。
    ///
    /// 出生日、时、分、四柱、性别、父母与祖德是一件事，整条写；拆开写会出现
    /// “有八字但没性别”或“有父母但没出生日”的半条记录。写入后不可改：同一个
    /// being 的第二条出生记录会被 applier 拒绝。
    SetBeingBirth {
        /// 新生儿。
        id: EntityId,
        /// 出生事实。
        record: crate::birth::BirthRecord,
    },
    /// 形成一段婚姻（R27）。
    ///
    /// 只由 [`crate::systems::family_system`] 发出；双方必须在世、异性、无有效配偶，
    /// 且 `first < second`。开始 tick 由 applier 取当前 tick，不让系统自带时间。
    AddMarriage {
        /// 婚姻号；必须是下一个未使用的号。
        id: u32,
        /// 较小的一方。
        first: EntityId,
        /// 较大的一方。
        second: EntityId,
    },
    /// 结束一段婚姻（R27）。
    ///
    /// 只由 [`crate::systems::aging_system`] 在配偶死亡时发出；不动双方的地点、户或钱包。
    EndMarriage {
        /// 婚姻号。
        id: u32,
    },
    /// 指定或清除未成年人的监护人（R27）。
    ///
    /// `Some` 必须是同户、在世、成年人；`None` 表示清除。只由
    /// [`crate::systems::family_system`] 发出。
    SetGuardian {
        /// 被监护人。
        ward: EntityId,
        /// 监护人；`None` 清除。
        guardian: Option<EntityId>,
    },
    /// 写入或清除一个人的免疫到期日（R29）。
    ///
    /// 只由 [`crate::systems::seir_system`] 在康复时发出；`Some(day)` 表示本地日
    /// `day` 起可再次感染，`None` 表示清除。免疫是跨日状态，必须进快照。
    SetImmunity {
        /// 要写入的 being。
        id: EntityId,
        /// 免疫到期日；`None` 清除。
        until_day: Option<u32>,
    },
    /// 整体替换文明法（R47）。
    ///
    /// 只由玩家命令 `set_civil_law` 发出。整条替换而不是逐字段写：一次裁决要么
    /// 全过要么全拒，不会留下「成年年龄改了、婚龄上限还是旧值」的半套法律。
    SetCivilLaw {
        /// 新的文明法；applier 会再跑一次 `validate`。
        law: crate::rules::CivilLaw,
    },
    /// 写一个区域的舆论三个刻度（R52）。
    ///
    /// 只由 [`crate::systems::opinion_system`] 发出。三个刻度必须一次写齐：拆开写会
    /// 出现「传言涨了、信任没跟上」的半条记录。没有这条变更时读作中性
    /// （信任 5,000、传言 0、失真 0）。
    SetOpinion {
        /// 区域。
        region: EntityId,
        /// 新的信任，`0..=10_000`。
        trust_bp: u32,
        /// 新的传言，`0..=10_000`。
        rumor_bp: u32,
        /// 新的失真，`0..=10_000`。
        distortion_bp: u32,
    },
    /// 写一个区域的审查级别（R52）。
    ///
    /// 只由玩家命令 `set_censorship` 发出；`0` 表示不审查，`10_000` 表示满格审查。
    SetCensorship {
        /// 区域。
        region: EntityId,
        /// 新的审查级别，`0..=10_000`。
        level_bp: u32,
    },
    /// 写一个区域的耕地表土厚度（R78）。
    ///
    /// 只由 [`crate::systems::soil_system`] 在世界年边界发出。绝对值，单位
    /// `0.01 mm`；`30_000` 表示回到初始厚度，applier 会删键而不是留一条等于初始值的记录。
    /// 厚度不能为负，也不能超过初始值——侵蚀只能让土变薄，不能凭空造土。
    SetSoilDepth {
        /// 区域。
        region: EntityId,
        /// 新的表土厚度，`0..=30_000`，单位 `0.01 mm`。
        topsoil_mm_x100: i32,
    },
}

/// event 中允许系统决定的部分。
///
/// 内核会填入 [`world_domain::EventId`]、[`world_domain::EventSequence`]、
/// 世界 id 与 tick，因为那些是提交的属性，而非意图的属性。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventDraft {
    /// event 类型，例如 `being.contact`。
    pub kind: KindId,
    /// 谁导致了该 event。
    pub actor: EventActor,
    /// 该 event 所涉及的实体。
    pub subject: EntityId,
    /// 不透明的 payload 字节；编码由产生它的系统负责。
    pub payload: Payload,
    /// 指向更早事实的可选因果链接。
    pub caused_by: Option<CausedBy>,
}

impl EventDraft {
    /// 创建一个 payload 为空、无因果链接的草稿。
    #[must_use]
    pub fn new(kind: KindId, actor: EventActor, subject: EntityId) -> Self {
        Self {
            kind,
            actor,
            subject,
            payload: Payload::new(Vec::new()),
            caused_by: None,
        }
    }

    /// 替换 payload。
    #[must_use]
    pub fn with_payload(mut self, payload: Payload) -> Self {
        self.payload = payload;
        self
    }

    /// 添加指向更早事实的因果链接。
    #[must_use]
    pub fn with_caused_by(mut self, caused_by: CausedBy) -> Self {
        self.caused_by = Some(caused_by);
        self
    }
}

/// 按 good 区分的账目条目字段名。
///
/// applier 通过 `(ordinal, aggregate, subject, field)` 检测重复写入，而某个市场的每个
/// good 共享同一 subject，因此 field 必须指明 good：否则
/// 在同一变更集中写谷物和面包的一次生产运行，会被判为对同一字段的
/// 重复写入，尽管它只写了一次。
///
/// 每个内置 good 都有自己的键。用户定义的 good（code 达到或超过
/// `GoodId::USER_LIMIT`）落到一个共享名称；applier 在报告重复之前
/// 就会拒绝未知 good，而自定义目录尚未接入经济系统，
/// 因此该共享名称在实践中不可达。
const STOCK_FIELDS: [&str; 28] = [
    "good_stock.grain",
    "good_stock.meal",
    "good_stock.bread",
    "good_stock.noodles",
    "good_stock.pork",
    "good_stock.beef",
    "good_stock.mutton",
    "good_stock.poultry",
    "good_stock.milk",
    "good_stock.egg",
    "good_stock.wool",
    "good_stock.hide",
    "good_stock.cloth",
    "good_stock.clothes",
    "good_stock.timber",
    "good_stock.stone",
    "good_stock.ore",
    "good_stock.iron",
    "good_stock.tools",
    "good_stock.furniture",
    "good_stock.vegetables",
    "good_stock.fruit",
    "good_stock.fish",
    "good_stock.salt",
    "good_stock.coal",
    "good_stock.charcoal",
    "good_stock.clay",
    "good_stock.thatch",
];

/// 按 good 区分的价格字段名。参见 [`STOCK_FIELDS`]。
const PRICE_FIELDS: [&str; 28] = [
    "good_price.grain",
    "good_price.meal",
    "good_price.bread",
    "good_price.noodles",
    "good_price.pork",
    "good_price.beef",
    "good_price.mutton",
    "good_price.poultry",
    "good_price.milk",
    "good_price.egg",
    "good_price.wool",
    "good_price.hide",
    "good_price.cloth",
    "good_price.clothes",
    "good_price.timber",
    "good_price.stone",
    "good_price.ore",
    "good_price.iron",
    "good_price.tools",
    "good_price.furniture",
    "good_price.vegetables",
    "good_price.fruit",
    "good_price.fish",
    "good_price.salt",
    "good_price.coal",
    "good_price.charcoal",
    "good_price.clay",
    "good_price.thatch",
];

/// 按 good 区分的账目条目字段名。参见 [`STOCK_FIELDS`]。
fn stock_field(good: GoodId) -> &'static str {
    STOCK_FIELDS
        .get(usize::from(good.code()))
        .copied()
        .unwrap_or("good_stock.other")
}

/// 按 good 区分的价格字段名。参见 [`STOCK_FIELDS`]。
fn price_field(good: GoodId) -> &'static str {
    PRICE_FIELDS
        .get(usize::from(good.code()))
        .copied()
        .unwrap_or("good_price.other")
}

/// 全世界的区段所据以报告的实体。
///
/// [`Mutation::SetCivilizationStage`] 与 [`Mutation::DiscoverTech`] 写入唯一的
/// [`crate::state::Civilization`] 区段，该区段在本切片中没有自己的实体 id。
/// 从 [`Mutation::subject`] 返回 universe 聚合——[`world_domain::EntityKind`] 的“凌驾于任何单个
/// 世界之上的根聚合”——让它们保留在 applier 的重复写入
/// 检测内，而不是被静默豁免：同一变更集里两次发现是 bug，
/// 而不是幂等空操作。applier 在诊断中使用同一个 id，
/// 而 [`Mutation::subject`] 记录这一个 id 使两种解读保持一致。
pub(crate) fn world_aggregate() -> EntityId {
    EntityId::from_parts(EntityKind::Universe, 1)
        .expect("(Universe, 1) is always a representable entity id")
}

impl Mutation {
    /// 变体名，对日志与诊断保持稳定。
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::SetBeingHunger { .. } => "SetBeingHunger",
            Self::SetBeingEnergy { .. } => "SetBeingEnergy",
            Self::SetBeingLocation { .. } => "SetBeingLocation",
            Self::SetBeingAlive { .. } => "SetBeingAlive",
            Self::SetFoodStock { .. } => "SetFoodStock",
            Self::SetLastRun { .. } => "SetLastRun",
            Self::AppendEvent { .. } => "AppendEvent",
            Self::SetBeingIntent { .. } => "SetBeingIntent",
            Self::SetGoodStock { .. } => "SetGoodStock",
            Self::SetGoodPrice { .. } => "SetGoodPrice",
            Self::SetMarketTaxRate { .. } => "SetMarketTaxRate",
            Self::AddPolityTreasury { .. } => "AddPolityTreasury",
            Self::SetBeingPurse { .. } => "SetBeingPurse",
            Self::OpenMarket { .. } => "OpenMarket",
            Self::AddFaction { .. } => "AddFaction",
            Self::SetFactionStrength { .. } => "SetFactionStrength",
            Self::SetCivilizationStage { .. } => "SetCivilizationStage",
            Self::DiscoverTech { .. } => "DiscoverTech",
            Self::AddBeing { .. } => "AddBeing",
            Self::SetMindGoal { .. } => "SetMindGoal",
            Self::PushMemory { .. } => "PushMemory",
            Self::SetBiomass { .. } => "SetBiomass",
            Self::SetCohorts { .. } => "SetCohorts",
            Self::SetSuccession { .. } => "SetSuccession",
            Self::SetPolityStanding { .. } => "SetPolityStanding",
            Self::SetTreasuryAtLastDay { .. } => "SetTreasuryAtLastDay",
            Self::SetRegionCapacity { .. } => "SetRegionCapacity",
            Self::SetLocationCapacity { .. } => "SetLocationCapacity",
            Self::AddSpecies { .. } => "AddSpecies",
            Self::TakeAnchor { .. } => "TakeAnchor",
            Self::FoundParcel { .. } => "FoundParcel",
            Self::TransferParcel { .. } => "TransferParcel",
            Self::SetParcelRent { .. } => "SetParcelRent",
            Self::ImproveParcel { .. } => "ImproveParcel",
            Self::SetParcelPractice { .. } => "SetParcelPractice",
            Self::SetParcelArrears { .. } => "SetParcelArrears",
            Self::FoundStructure { .. } => "FoundStructure",
            Self::AdvanceConstruction { .. } => "AdvanceConstruction",
            Self::DamageStructure { .. } => "DamageStructure",
            Self::RemoveStructure { .. } => "RemoveStructure",
            Self::SetStructureStores { .. } => "SetStructureStores",
            Self::RepairStructure { .. } => "RepairStructure",
            Self::SetBeingLife { .. } => "SetBeingLife",
            Self::FoundField { .. } => "FoundField",
            Self::SetFieldGrowth { .. } => "SetFieldGrowth",
            Self::FoundHerd { .. } => "FoundHerd",
            Self::SetHerdVitals { .. } => "SetHerdVitals",
            Self::RemoveHerd { .. } => "RemoveHerd",
            Self::FoundDeposit { .. } => "FoundDeposit",
            Self::SetDepositMined { .. } => "SetDepositMined",
            Self::CommissionVehicle { .. } => "CommissionVehicle",
            Self::SetVehicleCargo { .. } => "SetVehicleCargo",
            Self::DepartVehicle { .. } => "DepartVehicle",
            Self::SetVehicleArrived { .. } => "SetVehicleArrived",
            Self::SetSoilWater { .. } => "SetSoilWater",
            Self::SetWaterDay { .. } => "SetWaterDay",
            Self::SetBeingBirth { .. } => "SetBeingBirth",
            Self::AddMarriage { .. } => "AddMarriage",
            Self::EndMarriage { .. } => "EndMarriage",
            Self::SetGuardian { .. } => "SetGuardian",
            Self::SetImmunity { .. } => "SetImmunity",
            Self::SetCivilLaw { .. } => "SetCivilLaw",
            Self::SetOpinion { .. } => "SetOpinion",
            Self::SetCensorship { .. } => "SetCensorship",
            Self::SetSoilDepth { .. } => "SetSoilDepth",
            Self::SetBeingTrade { .. } => "SetBeingTrade",
            Self::SetBeingWorkplace { .. } => "SetBeingWorkplace",
            Self::SetBeingHome { .. } => "SetBeingHome",
            Self::SetBeingSkill { .. } => "SetBeingSkill",
        }
    }

    /// mutation 所写入的聚合族，用作提交顺序的第三个键。
    #[must_use]
    pub fn aggregate_kind(&self) -> &'static str {
        match self {
            Self::SetBeingHunger { .. }
            | Self::SetBeingEnergy { .. }
            | Self::SetBeingLocation { .. }
            | Self::SetBeingAlive { .. }
            | Self::SetBeingIntent { .. }
            | Self::AddBeing { .. }
            | Self::SetMindGoal { .. }
            | Self::PushMemory { .. } => "being",
            Self::TakeAnchor { .. } => "being",
            // 钱包记在 `Economy.purses`，但归的是 being——同 `TakeAnchor`/`SetMindGoal`：
            // 记录放哪儿是存储细节，写的是谁的账才是分类依据。
            Self::SetBeingPurse { .. } => "being",
            // 工牌记在 `Society.roles`，但归的是 being，理由同 `SetBeingPurse`。
            Self::SetBeingTrade { .. }
            | Self::SetBeingWorkplace { .. }
            | Self::SetBeingHome { .. }
            | Self::SetBeingSkill { .. } => "being",
            Self::SetFoodStock { .. } => "location",
            Self::SetLastRun { .. } => "system",
            Self::AppendEvent { .. } => "event",
            Self::SetGoodStock { .. }
            | Self::SetGoodPrice { .. }
            | Self::SetMarketTaxRate { .. }
            | Self::OpenMarket { .. } => "market",
            Self::AddPolityTreasury { .. } => "polity",
            Self::AddFaction { .. } | Self::SetFactionStrength { .. } => "faction",
            Self::SetCivilizationStage { .. } | Self::DiscoverTech { .. } => "civilization",
            Self::SetBiomass { .. } | Self::AddSpecies { .. } => "ecology",
            Self::SetCohorts { .. } => "ecology",
            Self::SetSuccession { .. } => "region",
            Self::SetPolityStanding { .. } | Self::SetTreasuryAtLastDay { .. } => "polity",
            Self::SetRegionCapacity { .. } => "region",
            Self::SetLocationCapacity { .. } => "location",
            Self::FoundParcel { .. }
            | Self::TransferParcel { .. }
            | Self::SetParcelRent { .. }
            | Self::ImproveParcel { .. }
            | Self::SetParcelPractice { .. }
            | Self::SetParcelArrears { .. } => "parcel",
            Self::FoundStructure { .. }
            | Self::AdvanceConstruction { .. }
            | Self::DamageStructure { .. }
            | Self::RemoveStructure { .. }
            | Self::SetStructureStores { .. } => "structure",
            Self::RepairStructure { .. } => "structure",
            Self::SetBeingLife { .. } => "being",
            Self::SetBeingBirth { .. } => "being",
            Self::SetImmunity { .. } => "being",
            Self::SetCivilLaw { .. } => "society",
            // 舆论与审查记在 `WorldState.public_opinion`，归的是区域；`Society` 透镜的
            // 定义本来就含「文化」，不为它新开第六个状态段名。
            Self::SetOpinion { .. } | Self::SetCensorship { .. } => "region",
            Self::SetSoilDepth { .. } => "region",
            Self::AddMarriage { .. } | Self::EndMarriage { .. } | Self::SetGuardian { .. } => {
                "society"
            }
            Self::FoundField { .. } | Self::SetFieldGrowth { .. } => "field",
            Self::FoundHerd { .. } | Self::SetHerdVitals { .. } | Self::RemoveHerd { .. } => "herd",
            Self::FoundDeposit { .. } | Self::SetDepositMined { .. } => "deposit",
            Self::CommissionVehicle { .. }
            | Self::SetVehicleCargo { .. }
            | Self::DepartVehicle { .. }
            | Self::SetVehicleArrived { .. } => "vehicle",
            // 水文是单例段：它不对应某个实体，report 里按它自己的聚合名归类。
            Self::SetSoilWater { .. } => "hydro",
            // 水账与水文是两段，聚合名必须分开：同一条 change set 里两段各写各的字段。
            Self::SetWaterDay { .. } => "water",
        }
    }

    /// mutation 所涉及的实体（当其指明时）。
    #[must_use]
    pub fn subject(&self) -> Option<EntityId> {
        match self {
            Self::SetBeingHunger { id, .. }
            | Self::SetBeingEnergy { id, .. }
            | Self::SetBeingLocation { id, .. }
            | Self::SetBeingAlive { id, .. }
            | Self::SetBeingIntent { id, .. }
            | Self::SetFoodStock { id, .. }
            | Self::AddFaction { id, .. }
            | Self::SetFactionStrength { id, .. }
            | Self::AddBeing { id, .. } => Some(*id),
            // 心智属于 being，因此这两者与其他一样都是 being 写入；它们
            // 落地的状态是 `Narrative.minds` 而非 `Society.beings`，这只是记录
            // 存放位置的细节，而不改变其归属。
            Self::SetMindGoal { id, .. } | Self::PushMemory { id, .. } => Some(*id),
            // 锚点也关于 being，原因与心智写入相同：记录
            // 存放的位置并不决定它的归属。
            Self::TakeAnchor { being, .. } => Some(*being),
            // 钱包也属于 being，原因与心智写入相同：它落在
            // `Economy.purses` 而非 `Society.beings`，而记录存放的位置并不
            // 决定其归属。
            Self::SetBeingPurse { id, .. } => Some(*id),
            Self::SetGoodStock { location, .. }
            | Self::SetGoodPrice { location, .. }
            | Self::SetMarketTaxRate { location, .. }
            | Self::OpenMarket { location } => Some(*location),
            Self::AppendEvent { draft } => Some(draft.subject),
            // 这两个文明写入针对的是单例区段，而非某个实体。指明
            // universe 聚合让它们始终可被检测为重复写入；参见
            // [`world_aggregate`].
            Self::SetCivilizationStage { .. } | Self::DiscoverTech { .. } => {
                Some(world_aggregate())
            }
            Self::SetLastRun { .. } | Self::AddPolityTreasury { .. } => None,
            Self::SetBiomass { species, .. } | Self::AddSpecies { id: species, .. } => {
                Some(*species)
            }
            Self::SetCohorts { species, .. } => Some(*species),
            Self::SetSuccession { region, .. } => Some(*region),
            Self::SetPolityStanding { .. } | Self::SetTreasuryAtLastDay { .. } => None,
            Self::SetRegionCapacity { id, .. } | Self::SetLocationCapacity { id, .. } => Some(*id),
            Self::FoundParcel { id, .. }
            | Self::TransferParcel { id, .. }
            | Self::SetParcelRent { id, .. }
            | Self::ImproveParcel { id, .. }
            | Self::SetParcelPractice { id, .. }
            | Self::SetParcelArrears { id, .. } => Some(*id),
            Self::FoundStructure { id, .. }
            | Self::AdvanceConstruction { id, .. }
            | Self::DamageStructure { id, .. }
            | Self::RemoveStructure { id, .. }
            | Self::SetStructureStores { id, .. } => Some(*id),
            Self::RepairStructure { id, .. } => Some(*id),
            Self::SetBeingLife { id, .. } => Some(*id),
            Self::SetBeingBirth { id, .. } => Some(*id),
            Self::SetImmunity { id, .. } => Some(*id),
            Self::SetCivilLaw { .. } => None,
            Self::SetOpinion { region, .. } | Self::SetCensorship { region, .. } => Some(*region),
            Self::SetSoilDepth { region, .. } => Some(*region),
            Self::FoundField { id, .. } | Self::SetFieldGrowth { id, .. } => Some(*id),
            Self::FoundHerd { id, .. }
            | Self::SetHerdVitals { id, .. }
            | Self::RemoveHerd { id } => Some(*id),
            Self::FoundDeposit { id, .. } | Self::SetDepositMined { id, .. } => Some(*id),
            Self::CommissionVehicle { id, .. }
            | Self::SetVehicleCargo { id, .. }
            | Self::DepartVehicle { id, .. }
            | Self::SetVehicleArrived { id, .. } => Some(*id),
            // 水文段没有实体 subject，用 universe 聚合占位：这样它仍然进得了 applier 的
            // 重复写检测（同一格写两次会被拒），而不是被悄悄豁免。
            Self::SetSoilWater { .. } => Some(world_aggregate()),
            // 水账同样是单例段，用同一个 universe 聚合占位：这样它仍然进得了重复写检测。
            Self::SetWaterDay { .. } => Some(world_aggregate()),
            Self::SetBeingTrade { id, .. }
            | Self::SetBeingWorkplace { id, .. }
            | Self::SetBeingHome { id, .. }
            | Self::SetBeingSkill { id, .. } => Some(*id),
            Self::AddMarriage { first, .. } => Some(*first),
            Self::EndMarriage { .. } => None,
            Self::SetGuardian { ward, .. } => Some(*ward),
        }
    }

    /// 同一实体同一字段内的再细分键，只有 `SetSoilWater` 用到。
    ///
    /// applier 的重复写检测键是 `(ordinal, aggregate, subject, field)`。水文是单例段：
    /// 它没有实体 subject（用 universe 聚合占位），1,000 格又共用一个字段名 `soil_water`，
    /// 于是「同一 tick 写 1,000 格」会被误判成「同一个字段写了 1,000 次」。
    ///
    /// 加这一维而不是给字段名拼格号（`field()` 返回静态字符串，拼不出来），也不是把
    /// `SetSoilWater` 排除在查重之外：**同一格写两次仍然被拒**，只是不同的格不再互相误伤。
    /// 对既有 66 个变体一律返回 `None`，所以它们的查重键与以前逐位相同。
    #[must_use]
    pub fn discriminator(&self) -> Option<u32> {
        match self {
            Self::SetSoilWater { cell, .. } => Some(*cell),
            _ => None,
        }
    }

    /// mutation 所写入的字段。
    #[must_use]
    pub fn field(&self) -> &'static str {
        match self {
            Self::SetBeingHunger { .. } => "hunger",
            Self::SetBeingEnergy { .. } => "energy",
            Self::SetBeingLocation { .. } => "location",
            Self::SetBeingAlive { .. } => "alive",
            Self::SetFoodStock { .. } => "food_stock",
            Self::SetLastRun { .. } => "last_run",
            Self::AppendEvent { .. } => "events",
            Self::SetBeingIntent { .. } => "intent",
            Self::SetGoodStock { good, .. } => stock_field(*good),
            Self::SetGoodPrice { good, .. } => price_field(*good),
            Self::SetMarketTaxRate { .. } => "tax_bp",
            Self::AddPolityTreasury { .. } => "treasury",
            Self::SetBeingPurse { .. } => "purse",
            Self::OpenMarket { .. } => "charter",
            Self::AddFaction { .. } => "faction",
            Self::SetFactionStrength { .. } => "strength",
            Self::SetCivilizationStage { .. } => "stage",
            Self::DiscoverTech { .. } => "tech",
            Self::AddBeing { .. } => "being",
            Self::SetMindGoal { .. } => "mind_goal",
            Self::PushMemory { .. } => "memory",
            Self::SetBiomass { .. } => "biomass",
            Self::SetCohorts { .. } => "cohorts",
            Self::SetSuccession { .. } => "succession",
            Self::SetPolityStanding { .. } => "legitimacy_bp",
            Self::SetTreasuryAtLastDay { .. } => "treasury_at_last_day",
            Self::SetRegionCapacity { .. } => "region_food_capacity",
            Self::SetLocationCapacity { .. } => "location_capacity",
            Self::AddSpecies { .. } => "species",
            Self::TakeAnchor { .. } => "anchor",
            Self::FoundParcel { .. } => "parcel",
            Self::TransferParcel { .. } => "holder",
            Self::SetParcelRent { .. } => "rent_bp",
            Self::ImproveParcel { .. } => "improved_bp",
            Self::SetParcelPractice { .. } => "practice",
            Self::SetParcelArrears { .. } => "arrears_days",
            Self::FoundStructure { .. } => "structure",
            Self::AdvanceConstruction { .. } => "progress_bp",
            Self::DamageStructure { .. } => "condition_bp",
            Self::RemoveStructure { .. } => "structure_removed",
            Self::SetStructureStores { .. } => "stores",
            Self::RepairStructure { .. } => "condition_bp",
            Self::SetBeingLife { .. } => "life",
            Self::SetBeingBirth { .. } => "birth",
            Self::SetImmunity { .. } => "immunity_until",
            Self::SetCivilLaw { .. } => "civil_law",
            Self::SetOpinion { .. } => "opinion",
            Self::SetCensorship { .. } => "censorship",
            Self::SetSoilDepth { .. } => "topsoil_mm_x100",
            Self::FoundField { .. } => "field",
            Self::SetFieldGrowth { .. } => "growth_bp",
            Self::FoundHerd { .. } => "field",
            Self::SetHerdVitals { .. } => "vitals",
            Self::RemoveHerd { .. } => "removed",
            Self::FoundDeposit { .. } => "deposit",
            Self::SetDepositMined { .. } => "mined_g",
            Self::CommissionVehicle { .. } => "vehicle",
            Self::SetVehicleCargo { .. } => "load",
            // 出发与到站各写各的字段：同一辆车在同一条 change set 里既要装货出发、
            // 又要到站时，两笔写不是重复写（applier 按字段查重）。
            Self::DepartVehicle { .. } => "depart",
            Self::SetVehicleArrived { .. } => "arrive",
            // 1000 格共用一个字段名，靠 `discriminator` 区分是哪一格；见 `discriminator` 的说明。
            Self::SetSoilWater { .. } => "soil_water",
            Self::SetWaterDay { .. } => "water_day",
            Self::SetBeingTrade { .. } => "trade",
            Self::SetBeingWorkplace { .. } => "workplace",
            Self::SetBeingHome { .. } => "home",
            Self::SetBeingSkill { .. } => "skill_bp",
            Self::AddMarriage { .. } => "marriage",
            Self::EndMarriage { .. } => "marriage_end",
            Self::SetGuardian { .. } => "guardian",
        }
    }

    /// 一个稳定序数，用于在单个聚合内为不同种类的 mutation 排序。
    ///
    /// 这些数字是提交顺序的一部分；绝不重新编号已有变体。
    #[must_use]
    pub fn ordinal(&self) -> u8 {
        match self {
            Self::SetBeingHunger { .. } => 1,
            Self::SetBeingEnergy { .. } => 2,
            Self::SetBeingLocation { .. } => 3,
            Self::SetBeingAlive { .. } => 4,
            Self::SetFoodStock { .. } => 5,
            Self::SetLastRun { .. } => 6,
            Self::AppendEvent { .. } => 7,
            Self::SetBeingIntent { .. } => 8,
            Self::SetGoodStock { .. } => 9,
            Self::SetGoodPrice { .. } => 10,
            Self::SetMarketTaxRate { .. } => 11,
            Self::AddPolityTreasury { .. } => 12,
            Self::AddFaction { .. } => 13,
            Self::SetFactionStrength { .. } => 14,
            Self::SetCivilizationStage { .. } => 15,
            Self::DiscoverTech { .. } => 16,
            Self::AddBeing { .. } => 17,
            Self::SetMindGoal { .. } => 18,
            Self::PushMemory { .. } => 19,
            Self::SetBiomass { .. } => 20,
            Self::SetRegionCapacity { .. } => 21,
            Self::SetLocationCapacity { .. } => 22,
            Self::AddSpecies { .. } => 23,
            // 24：追加而来，绝不重编号，因为序数是提交顺序的一部分。
            Self::TakeAnchor { .. } => 24,
            // 25/26: 同样追加在末尾（CAP-044）。
            //
            // 钱包排在账本与国库之后（9/12），因为同一条 tick 里工资要读到已经落库的税：
            // 市场先收税进国库（12），再把它的一部分发进钱包（25）。挂牌排在最后（26）没有
            // 语义依赖——它只写 `chartered_at`，账本在不在都不影响它落库。
            Self::SetBeingPurse { .. } => 25,
            Self::OpenMarket { .. } => 26,
            // 27..=36：物质层追加（JOB-0096）。地块整套排在建筑之前：同一条 change set 里
            // 要先有地，才谈得上在地上放线。
            Self::FoundParcel { .. } => 27,
            Self::TransferParcel { .. } => 28,
            Self::SetParcelRent { .. } => 29,
            Self::ImproveParcel { .. } => 30,
            Self::SetParcelArrears { .. } => 31,
            Self::FoundStructure { .. } => 32,
            Self::AdvanceConstruction { .. } => 33,
            Self::DamageStructure { .. } => 34,
            Self::RemoveStructure { .. } => 35,
            Self::SetStructureStores { .. } => 36,
            Self::RepairStructure { .. } => 41,
            Self::SetBeingLife { .. } => 42,
            Self::SetBeingTrade { .. } => 37,
            Self::SetBeingWorkplace { .. } => 38,
            Self::SetBeingHome { .. } => 39,
            Self::SetBeingSkill { .. } => 40,
            // 43/44：田块追加（JOB-0102）。田排在地块（27）之后：同一条 change set 里要先有
            // 地，才谈得上在地上播种。
            Self::FoundField { .. } => 43,
            Self::SetFieldGrowth { .. } => 44,
            // 45~47：畜群追加（JOB-0103）。畜群排在牧场（地块）之后：先有牧场才谈得上放牧。
            Self::FoundHerd { .. } => 45,
            Self::SetHerdVitals { .. } => 46,
            Self::RemoveHerd { .. } => 47,
            // 48~51：矿脉与载具追加（JOB-0104）。矿脉排在矿地（地块）之后，载具排在其
            // 作品（建筑）之后：先后关系与既有的田块/畜群同一条道理。
            Self::FoundDeposit { .. } => 48,
            Self::SetDepositMined { .. } => 49,
            Self::CommissionVehicle { .. } => 50,
            Self::SetVehicleCargo { .. } => 51,
            // 52/53：在途运输追加。出发排在装货（51）之后，因为出发写的是「这一趟的
            // 行程」，得先有车上的货；到站排在最末尾，它只挪位置、清行程，不碰账本。
            // 追加在最末尾，不重编号：序号是提交顺序的一部分。
            Self::DepartVehicle { .. } => 52,
            Self::SetVehicleArrived { .. } => 53,
            // 54：R4 追加。水文排在物质层之后，因为它不依赖任何一块地、一栋房。
            Self::SetSoilWater { .. } => 54,
            // 55：R6 追加。水账排在水文（54）之后，因为它读的就是那天水文算出来的产流。
            Self::SetWaterDay { .. } => 55,
            // 56：R19 追加。出生台账排在年龄（42）之后：先有人，才有出生事实。
            Self::SetBeingBirth { .. } => 56,
            // 57~59：R27 家庭关系追加。先结束旧婚姻，再结新婚姻，最后落监护；
            // 不重编号：序数是提交顺序的一部分。
            Self::EndMarriage { .. } => 57,
            Self::AddMarriage { .. } => 58,
            Self::SetGuardian { .. } => 59,
            // 60：R29 追加。免疫到期日排在出生/家庭之后，不重编号。
            Self::SetImmunity { .. } => 60,
            // 61：R47 追加。文明法排在免疫之后，不重编号。
            Self::SetCivilLaw { .. } => 61,
            // 62/63：R49 追加。三龄级排在生物量（20）之后：细分读的是同一份总量；
            // 演替排在其后，它只影响承载能力，不依赖任何物种。
            Self::SetCohorts { .. } => 62,
            Self::SetSuccession { .. } => 63,
            // 64/65：R51 追加。政治状态排在生态（62/63）之后：合法性读的是当天的饥饿与
            // 税收，跟物种没有关系；当日税收排在它后面，政治系统读的是昨天那一笔。
            Self::SetPolityStanding { .. } => 64,
            Self::SetTreasuryAtLastDay { .. } => 65,
            // 66/67：R52 追加。舆论排在政治（64/65）之后：信任读的是当天合法性；
            // 审查排在它后面，因为它只由命令写，不参与日频结算。
            Self::SetOpinion { .. } => 66,
            Self::SetCensorship { .. } => 67,
            // 68：R78 追加。表土厚度排在舆论/审查之后：它只由年边界结算，不参与日频，
            // 也不依赖任何社会状态。
            Self::SetSoilDepth { .. } => 68,
            // 69：R81 追加。地块措施排在同一组地块写入之后（27..31），不重编号。
            Self::SetParcelPractice { .. } => 69,
        }
    }

    /// 目标值，为诊断而渲染。
    ///
    /// 这仅用于人类与日志；它绝不会被解析回去，也绝不会参与哈希。
    #[must_use]
    pub fn after_text(&self) -> String {
        match self {
            Self::SetBeingHunger { value, .. } => format!("hunger={}", value.get()),
            Self::SetBeingEnergy { value, .. } => format!("energy={}", value.get()),
            Self::SetBeingLocation { location, .. } => format!("location={location}"),
            Self::SetBeingAlive { value, .. } => format!("alive={value}"),
            Self::SetFoodStock { value, .. } => format!("food_stock={}", value.get()),
            Self::SetLastRun { system, tick } => format!("system={system} tick={tick}"),
            Self::AppendEvent { draft } => {
                format!("event kind={} subject={}", draft.kind, draft.subject)
            }
            Self::SetBeingIntent { intent, .. } => format!("intent={}", intent.as_str()),
            Self::SetGoodStock {
                stock,
                produced_last,
                consumed_last,
                ..
            } => format!(
                "stock={} produced_last={} consumed_last={}",
                stock.get(),
                produced_last.get(),
                consumed_last.get()
            ),
            Self::SetGoodPrice { price, .. } => format!("price={}", price.get()),
            Self::SetMarketTaxRate { tax_bp, .. } => format!("tax_bp={}", tax_bp.get()),
            Self::AddPolityTreasury { delta } => format!("treasury_delta={}", delta.get()),
            Self::SetBeingPurse { value, .. } => format!("purse={}", value.get()),
            Self::OpenMarket { location } => format!("chartered_market={location}"),
            Self::AddFaction {
                name,
                founded_tick,
                strength,
                ..
            } => format!(
                "name={name} founded_tick={founded_tick} strength={}",
                strength.get()
            ),
            Self::SetFactionStrength { strength, .. } => {
                format!("strength={}", strength.get())
            }
            Self::SetCivilizationStage { stage } => format!("stage={}", stage.as_str()),
            Self::DiscoverTech { tech } => format!("tech={}", tech.as_str()),
            Self::AddBeing {
                name,
                location,
                hunger,
                energy,
                ..
            } => format!(
                "name={name} location={location} hunger={} energy={}",
                hunger.get(),
                energy.get()
            ),
            Self::SetMindGoal { goal, .. } => format!("goal={}", goal.as_str()),
            Self::PushMemory { memory, .. } => format!(
                "memory kind={} tick={} salience={}",
                memory.kind.as_str(),
                memory.tick,
                memory.salience.get()
            ),
            Self::SetBiomass { value, .. } => format!("biomass={}", value.get()),
            Self::SetCohorts {
                juvenile,
                adult,
                elder,
                ..
            } => format!(
                "juvenile={} adult={} elder={}",
                juvenile.get(),
                adult.get(),
                elder.get()
            ),
            Self::SetSuccession { maturity_bp, .. } => format!("maturity_bp={maturity_bp}"),
            Self::SetPolityStanding {
                legitimacy_bp,
                tax_compliance_bp,
                unrest_bp,
            } => format!(
                "legitimacy_bp={legitimacy_bp} tax_compliance_bp={tax_compliance_bp} unrest_bp={unrest_bp}"
            ),
            Self::SetTreasuryAtLastDay { amount } => {
                format!("treasury_at_last_day={}", amount.get())
            }
            Self::SetRegionCapacity { food_capacity, .. } => {
                format!("region_food_capacity={}", food_capacity.get())
            }
            Self::SetLocationCapacity {
                food_capacity,
                regen_per_tick,
                ..
            } => format!(
                "food_capacity={} regen_per_tick={}",
                food_capacity.get(),
                regen_per_tick.get()
            ),
            Self::AddSpecies {
                name,
                trophic_code,
                biomass,
                ..
            } => format!(
                "name={name} trophic={trophic_code} biomass={}",
                biomass.get()
            ),
            Self::TakeAnchor {
                being,
                anchor,
                tick,
            } => {
                format!("anchor={} of={being} at={tick}", anchor.kind.as_str())
            }
            Self::FoundParcel {
                location,
                kind,
                area_bp,
                holder,
                rent_bp,
                ..
            } => format!(
                "location={location} kind={} area_bp={} holder={:?} rent_bp={}",
                kind.as_str(),
                area_bp.get(),
                holder,
                rent_bp.get()
            ),
            Self::TransferParcel { holder, .. } => format!("holder={holder:?}"),
            Self::SetParcelRent { rent_bp, .. } => format!("rent_bp={}", rent_bp.get()),
            Self::ImproveParcel { improved_bp, .. } => {
                format!("improved_bp={}", improved_bp.get())
            }
            Self::SetParcelPractice { practice, .. } => {
                format!("practice={}", practice.as_str())
            }
            Self::SetParcelArrears { arrears_days, .. } => {
                format!("arrears_days={arrears_days}")
            }
            Self::FoundStructure {
                location,
                parcel,
                work,
                owner,
                ..
            } => format!("location={location} parcel={parcel} work={work} owner={owner:?}"),
            Self::AdvanceConstruction { progress_bp, .. } => {
                format!("progress_bp={}", progress_bp.get())
            }
            Self::DamageStructure { condition_bp, .. } => {
                format!("condition_bp={}", condition_bp.get())
            }
            Self::RemoveStructure { .. } => "removed".to_owned(),
            Self::SetStructureStores { stores, .. } => format!("stores={}", stores.len()),
            Self::RepairStructure { condition_bp, .. } => {
                format!("condition_bp={}", condition_bp.get())
            }
            Self::SetBeingLife {
                age_days,
                lifespan_days,
                ..
            } => format!("age_days={age_days} lifespan_days={lifespan_days}"),
            Self::SetBeingBirth { record, .. } => format!(
                "birth_day={} sex={} virtue={} father={:?} mother={:?}",
                record.birth_day,
                record.sex.as_str(),
                record.ancestral_virtue,
                record.father,
                record.mother
            ),
            Self::AddMarriage { id, first, second } => {
                format!("marriage={id} first={first} second={second}")
            }
            Self::EndMarriage { id } => format!("marriage_end={id}"),
            Self::SetGuardian { ward, guardian } => {
                format!("guardian of {ward}={guardian:?}")
            }
            Self::SetBeingTrade { trade, .. } => format!("trade={}", trade.as_str()),
            Self::SetBeingWorkplace { workplace, .. } => match workplace {
                Some(id) => format!("workplace={id}"),
                None => "workplace=none".to_owned(),
            },
            Self::SetBeingHome { home, .. } => match home {
                Some(id) => format!("home={id}"),
                None => "home=none".to_owned(),
            },
            Self::SetBeingSkill { skill_bp, .. } => format!("skill_bp={}", skill_bp.get()),
            Self::FoundField {
                location,
                parcel,
                crop,
                ..
            } => format!("location={location} parcel={parcel} crop={crop}"),
            Self::SetFieldGrowth { growth_bp, .. } => format!("growth_bp={}", growth_bp.get()),
            Self::FoundHerd {
                location,
                parcel,
                breed,
                head_count,
                ..
            } => {
                format!("location={location} parcel={parcel} breed={breed} head_count={head_count}")
            }
            Self::SetHerdVitals {
                head_count,
                condition_bp,
                fed_bp,
                age_ticks,
                ..
            } => format!(
                "head_count={head_count} condition_bp={} fed_bp={} age_ticks={age_ticks}",
                condition_bp.get(),
                fed_bp.get()
            ),
            Self::RemoveHerd { .. } => "removed".to_owned(),
            Self::FoundDeposit {
                parcel,
                good,
                reserve_g,
                ..
            } => format!("parcel={parcel} good={good} reserve_g={reserve_g}"),
            Self::SetDepositMined { mined_g, .. } => format!("mined_g={mined_g}"),
            Self::CommissionVehicle {
                structure, work, ..
            } => format!("structure={structure} work={work}"),
            Self::SetVehicleCargo {
                location,
                cargo,
                condition_bp,
                ..
            } => format!(
                "location={location} cargo={} condition_bp={}",
                cargo.len(),
                condition_bp.get()
            ),
            Self::DepartVehicle {
                origin,
                destination,
                arrive_tick,
                cargo,
                ..
            } => format!(
                "origin={origin} destination={destination} arrive_tick={arrive_tick} cargo={}",
                cargo.len()
            ),
            Self::SetVehicleArrived { condition_bp, .. } => {
                format!("condition_bp={}", condition_bp.get())
            }
            Self::SetSoilWater { cell, value } => format!("cell={cell} soil_um={}", value.get()),
            Self::SetWaterDay { value } => {
                let summary = value.year_summary();
                format!(
                    "runoff_ml_year={} abstracted_ml_year={} to_channel_ml_year={} lost_ml_year={}",
                    summary.runoff_ml,
                    summary.abstracted_ml,
                    summary.to_channel_ml,
                    summary.lost_ml
                )
            }
            Self::SetImmunity { until_day, .. } => match until_day {
                Some(day) => format!("immunity_until={day}"),
                None => "immunity_until=none".to_owned(),
            },
            Self::SetCivilLaw { law, .. } => format!("civil_law={law:?}"),
            Self::SetOpinion {
                trust_bp,
                rumor_bp,
                distortion_bp,
                ..
            } => format!("trust_bp={trust_bp} rumor_bp={rumor_bp} distortion_bp={distortion_bp}"),
            Self::SetCensorship { level_bp, .. } => format!("censorship_bp={level_bp}"),
            Self::SetSoilDepth {
                topsoil_mm_x100, ..
            } => format!("topsoil_mm_x100={topsoil_mm_x100}"),
        }
    }
}

/// 一个系统在单个 tick 内产生的有序 mutation 缓冲区。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    mutations: Vec<Mutation>,
}

impl ChangeSet {
    /// 创建一个空变更集。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mutations: Vec::new(),
        }
    }

    /// 追加一个 mutation。
    pub fn push(&mut self, mutation: Mutation) {
        self.mutations.push(mutation);
    }

    /// 已缓冲的 mutation 数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.mutations.len()
    }

    /// 未缓冲任何 mutation 时返回 `true`。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mutations.is_empty()
    }

    /// 按压入顺序迭代已缓冲的 mutation。
    pub fn iter(&self) -> core::slice::Iter<'_, Mutation> {
        self.mutations.iter()
    }

    /// 按压入顺序借用已缓冲的 mutation。
    #[must_use]
    pub fn as_slice(&self) -> &[Mutation] {
        &self.mutations
    }
}

impl<'a> IntoIterator for &'a ChangeSet {
    type Item = &'a Mutation;
    type IntoIter = core::slice::Iter<'a, Mutation>;

    fn into_iter(self) -> Self::IntoIter {
        self.mutations.iter()
    }
}
