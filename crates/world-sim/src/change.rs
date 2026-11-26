//! The change buffer a system fills while it runs.
//!
//! A system never mutates [`crate::state::WorldState`]. It observes an immutable
//! [`crate::system::SystemContext`] and appends [`Mutation`] values to a [`ChangeSet`];
//! [`crate::applier::apply`] validates the whole set and then lands it in a fixed order.
//!
//! Each mutation is self-describing so a rejected tick can be diagnosed from the error
//! alone: [`Mutation::kind`] names the variant, [`Mutation::aggregate_kind`] the aggregate
//! family, [`Mutation::subject`] the entity, [`Mutation::field`] the field, and
//! [`Mutation::after_text`] the intended value.

use std::collections::BTreeMap;

use world_domain::units::Micrometres;
use world_domain::{
    BasisPoints, BeingIntent, CausedBy, EntityId, EntityKind, EventActor, Grams, KindId, Money,
    Payload, SystemId, Tick,
};

use crate::cognition::{FateAnchor, Goal, Memory};
use crate::society::{CivilizationStage, TechNode};
use crate::state::GoodId;

/// One intended write against the world state.
///
/// The variants are the complete set of writes this slice allows. Later jobs append
/// variants; existing ones are never renamed or reordered, because the ordinal of a
/// variant is part of the commit order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mutation {
    /// Set a being's hunger, in basis points.
    SetBeingHunger {
        /// The being to write.
        id: EntityId,
        /// The new hunger value, `0..=10_000`.
        value: BasisPoints,
    },
    /// Set a being's energy, in basis points.
    SetBeingEnergy {
        /// The being to write.
        id: EntityId,
        /// The new energy value, `0..=10_000`.
        value: BasisPoints,
    },
    /// Move a being to another location.
    SetBeingLocation {
        /// The being to write.
        id: EntityId,
        /// The location the being moves to.
        location: EntityId,
    },
    /// Mark a being alive or dead.
    SetBeingAlive {
        /// The being to write.
        id: EntityId,
        /// The new alive flag.
        value: bool,
    },
    /// Set a location's available food stock.
    SetFoodStock {
        /// The location to write.
        id: EntityId,
        /// The new stock, `0..=(capacity of the location)`.
        value: Grams,
    },
    /// Record that a system ran at a tick.
    SetLastRun {
        /// The system that ran; must be the system whose change set this is.
        system: SystemId,
        /// The tick it ran at; must be the tick being applied.
        tick: Tick,
    },
    /// Append one committed event to the narrative.
    AppendEvent {
        /// The event body; the kernel assigns the id and sequence number.
        draft: EventDraft,
    },
    /// Set what a being is trying to do.
    ///
    /// This mutation is special: it is the only write a *simulation system* may not produce.
    /// Intent is an input to the tick, equivalent to a command, so it is authored by the
    /// proposal intake channel
    /// ([`crate::proposal::SYSTEM_PROPOSAL_INTAKE`]) during `Stage::ValidateInputs`, before
    /// any system runs. [`crate::applier::apply`] rejects this variant with
    /// [`crate::error::ApplyError::UnexpectedSystem`] when any other system emits it, which
    /// keeps "systems read intent, only the input channel writes it" a checkable property
    /// instead of a comment.
    SetBeingIntent {
        /// The being to write.
        id: EntityId,
        /// The new intent.
        intent: BeingIntent,
    },
    /// Set one good's ledger entry at one market.
    ///
    /// The four figures travel together because they are one accounting identity: a
    /// production run that raises `produced_last` without raising `stock` would be a lie, and
    /// splitting them across mutations would let a change set land half of one.
    SetGoodStock {
        /// The location whose market holds the good.
        location: EntityId,
        /// Which good.
        good: GoodId,
        /// The new stock, `>= 0`.
        stock: Grams,
        /// Grams produced since the last accounting, `>= 0`.
        produced_last: Grams,
        /// Grams consumed since the last accounting, `>= 0`.
        consumed_last: Grams,
    },
    /// Set one good's quoted price at one market.
    SetGoodPrice {
        /// The location whose market holds the good.
        location: EntityId,
        /// Which good.
        good: GoodId,
        /// The new price per gram, `>= 0`.
        price: Money,
    },
    /// Set the tax rate a market levies on traded value.
    SetMarketTaxRate {
        /// The location whose market is being taxed.
        location: EntityId,
        /// The rate, `0..=10_000` basis points.
        tax_bp: BasisPoints,
    },
    /// Add money to (or, with a negative delta, take it from) a polity's treasury.
    ///
    /// Unlike every other variant this one **accumulates** rather than assigns. Two systems
    /// collecting two different taxes in one tick must both land, so the applier adds the
    /// delta instead of overwriting the balance.
    AddPolityTreasury {
        /// The amount to add; may be negative.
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
    /// Add one faction to the world.
    ///
    /// A faction is *created* here and never removed: [`crate::society::MAX_FACTIONS`] caps how
    /// many may exist, and membership is not a table — a being's faction is derived from the
    /// two ids by [`crate::society::partition_members`], so there is no join to write.
    AddFaction {
        /// The faction's new id; its kind must be [`EntityKind::Faction`].
        id: EntityId,
        /// The faction's display name, `1..=64` bytes.
        name: String,
        /// The tick the faction came into being.
        founded_tick: Tick,
        /// Strength in basis points, `0..=10_000`; derived from member count.
        strength: BasisPoints,
    },
    /// Set a faction's strength.
    ///
    /// Strength is a *derived* figure: [`crate::society::strength_for_members`] turns a member
    /// count into basis points, and [`crate::systems::faction_system`] rewrites this field when
    /// the membership changed. It is a mutation rather than a read-time computation so that the
    /// value is part of the state and a save file can be inspected without re-deriving it.
    SetFactionStrength {
        /// The faction to write; it must already exist.
        id: EntityId,
        /// Strength in basis points, `0..=10_000`.
        strength: BasisPoints,
    },
    /// Raise the world's civilization stage.
    ///
    /// Monotone: [`crate::applier::apply`] rejects a stage that is equal to or lower than the
    /// current one. A no-op would be indistinguishable from a successful promotion, and a
    /// silent regression would let a gate be by-passed by writing the past.
    SetCivilizationStage {
        /// The stage to move to; must be strictly later than the current one.
        stage: CivilizationStage,
    },
    /// Discover one technology.
    ///
    /// The ladder is a strict prefix ([`TechNode::prerequisites`]): a rung may only be
    /// discovered when every earlier rung is already in
    /// [`crate::state::Civilization::discovered`], and discovering an already-discovered rung is
    /// refused rather than ignored — neither is idempotent.
    DiscoverTech {
        /// The technology to discover.
        tech: TechNode,
    },
    /// Add one being to the world — the only way a population ever grows.
    ///
    /// `id` is not free: it must be exactly
    /// [`crate::society::being_id_after`]`(state, k)` for the k-th `AddBeing` of this change
    /// set — that is [`crate::society::next_being_id`] for the first one — because the existing
    /// beings are the only permitted source of a new id. The applier refuses anything else, so
    /// a system cannot mint an id from a clock, a hash or a runtime allocator even by accident.
    ///
    /// There is deliberately no deficit-side variant: death stays with
    /// [`crate::systems::needs_system`], which is the only system allowed to write
    /// [`crate::change::Mutation::SetBeingAlive`].
    AddBeing {
        /// The new being's id; must be the next unissued being id.
        id: EntityId,
        /// The being's display name, `1..=64` bytes.
        name: String,
        /// The location the being is born at; must exist.
        location: EntityId,
        /// Initial hunger in basis points, `0..=10_000`.
        hunger: BasisPoints,
        /// Initial energy in basis points, `0..=10_000`.
        energy: BasisPoints,
    },
    /// Replace one being's goal — what it is trying to achieve over a run of ticks.
    ///
    /// A goal is coarser and longer-lived than [`crate::state::Society::intents`]: an intent
    /// is one tick's action, a goal explains a run of them. The target being must already
    /// exist; a missing one is [`crate::error::ApplyError::UnknownEntity`] rather than a
    /// silently created mind, because a mind may never outlive its being.
    ///
    /// Writing this variant also refreshes [`crate::cognition::Mind::mood`] from the
    /// current state: mood is derived, never authored (see [`crate::cognition`]).
    SetMindGoal {
        /// The being whose goal changes; must exist.
        id: EntityId,
        /// The new goal.
        goal: Goal,
    },
    /// Remember one thing on one being's mind.
    ///
    /// The being must already exist. `memory.salience` must be within `0..=10_000` basis
    /// points, and a mind keeps at most [`crate::cognition::MEMORY_CAP`] recollections: past
    /// that the oldest is dropped, which is what bounds a long-running world.
    ///
    /// Like [`Mutation::SetMindGoal`], landing this refreshes the being's mood.
    PushMemory {
        /// The being who remembers; must exist.
        id: EntityId,
        /// The recollection to append.
        memory: Memory,
    },
    /// Replace one species' biomass in the ecology ledger.
    ///
    /// The ledger is the single source of truth for how much of a species exists: every finer
    /// view — individuals, herds, cards — is derived from it, and nothing derives back into it.
    /// The value is an absolute total, never a delta, so a write is idempotent and two systems
    /// cannot accidentally add the same growth twice.
    ///
    /// The species must be on the ecology roster and `value` must not be negative; writing zero
    /// is how a species goes extinct, and extinction is a legal state rather than an error.
    SetBiomass {
        /// The species whose biomass changes; must be on the roster.
        species: EntityId,
        /// The new absolute biomass, `>= 0`.
        value: Grams,
    },
    /// Replace a region's food capacity — the ceiling its ecosystem can support.
    ///
    /// Capacity is the slow variable: it is set once from geography and then eroded by degradation
    /// or raised by recovery. It is deliberately separate from any location's `food_capacity`,
    /// which describes storage rather than the land's potential.
    SetRegionCapacity {
        /// The region whose capacity changes; must exist.
        id: EntityId,
        /// The new absolute capacity, `>= 0`.
        food_capacity: Grams,
    },
    /// Replace a location's storage capacity and per-tick regeneration.
    ///
    /// Both are absolute values for the same reason biomass is: a sync that wrote a delta would
    /// double-count on its second run.
    SetLocationCapacity {
        /// The location whose capacity changes; must exist.
        id: EntityId,
        /// The new absolute storage capacity, `>= 0`.
        food_capacity: Grams,
        /// The new per-tick regeneration, `>= 0`.
        regen_per_tick: Grams,
    },
    /// Append a new species to the ecology roster.
    ///
    /// `id` is not free: it must be exactly [`crate::nature::ecology::species_id_after`]`(state, k)`
    /// for the k-th `AddSpecies` of this change set. The applier refuses anything else, so a birth
    /// cannot mint an id from a clock, a hash or a runtime allocator.
    ///
    /// A new species is born with its biomass in the same change set through
    /// [`Mutation::SetBiomass`]: the roster entry and the ledger entry are two writes, and a
    /// species with no ledger entry is indistinguishable from an extinct one.
    AddSpecies {
        /// The new species' id; must be the next unissued species id.
        id: EntityId,
        /// The species' display name, `1..=64` bytes.
        name: String,
        /// The trophic level: 0 producer, 1 herbivore, 2 carnivore.
        trophic_code: u8,
        /// The initial biomass, `>= 0`.
        biomass: Grams,
    },
    /// File a story-level anchor against a future decision tick.
    ///
    /// Anchors live in [`crate::state::Narrative::anchors`], keyed by the tick a being will
    /// act on, because [`crate::cognition::anchor_for`] looks one up with a single map
    /// access. This is the only mutation that writes that map: the fate engine owns the
    /// write, the cognition layer owns the read, and no other simulation system may invent
    /// an anchor for itself.
    TakeAnchor {
        /// The being whose story turns.
        being: EntityId,
        /// The anchor. Its label is a `&'static str` interned at decode time, never prose.
        anchor: FateAnchor,
        /// The tick the anchor applies to; never earlier than the tick that files it.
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
}

/// The part of an event a system is allowed to decide.
///
/// The kernel fills in [`world_domain::EventId`], [`world_domain::EventSequence`], the
/// world id and the tick, because those are properties of the commit, not of the intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventDraft {
    /// Event kind, for example `being.contact`.
    pub kind: KindId,
    /// Who caused the event.
    pub actor: EventActor,
    /// The entity the event is about.
    pub subject: EntityId,
    /// Opaque payload bytes; the producing system owns the encoding.
    pub payload: Payload,
    /// Optional causal link to an earlier fact.
    pub caused_by: Option<CausedBy>,
}

impl EventDraft {
    /// Creates a draft with an empty payload and no causal link.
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

    /// Replaces the payload.
    #[must_use]
    pub fn with_payload(mut self, payload: Payload) -> Self {
        self.payload = payload;
        self
    }

    /// Adds a causal link to an earlier fact.
    #[must_use]
    pub fn with_caused_by(mut self, caused_by: CausedBy) -> Self {
        self.caused_by = Some(caused_by);
        self
    }
}

/// The field name of a good's ledger entry, per good.
///
/// The applier detects duplicate writes by `(ordinal, aggregate, subject, field)`, and every
/// good of a market shares the same subject, so the field has to name the good: without this,
/// a production run that writes grain and bread in one change set would be rejected as a
/// duplicate write of a field it only wrote once.
///
/// Every builtin good gets its own key. A user-defined good (code at or above
/// `GoodId::USER_LIMIT`) falls through to one shared name; the applier rejects unknown goods
/// before a duplicate can be reported, and the custom catalogue is not wired into the economy
/// yet, so that shared name is unreachable in practice.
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

/// The field name of a good's price, per good. See [`STOCK_FIELDS`].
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

/// The field name of a good's ledger entry. See [`STOCK_FIELDS`].
fn stock_field(good: GoodId) -> &'static str {
    STOCK_FIELDS
        .get(usize::from(good.code()))
        .copied()
        .unwrap_or("good_stock.other")
}

/// The field name of a good's price. See [`STOCK_FIELDS`].
fn price_field(good: GoodId) -> &'static str {
    PRICE_FIELDS
        .get(usize::from(good.code()))
        .copied()
        .unwrap_or("good_price.other")
}

/// The entity a world-wide section is reported against.
///
/// [`Mutation::SetCivilizationStage`] and [`Mutation::DiscoverTech`] write the single
/// [`crate::state::Civilization`] section, which has no entity id of its own in this slice.
/// Returning the universe aggregate — [`world_domain::EntityKind`]'s "root aggregate above any
/// single world" — from [`Mutation::subject`] keeps them inside the applier's duplicate-write
/// detection instead of silently exempting them: two discoveries in one change set is a bug,
/// not an idempotent no-op. The applier uses the same id for diagnostics, and
/// [`Mutation::subject`] documenting this one id keeps both readings identical.
pub(crate) fn world_aggregate() -> EntityId {
    EntityId::from_parts(EntityKind::Universe, 1)
        .expect("(Universe, 1) is always a representable entity id")
}

impl Mutation {
    /// The variant name, stable for logs and diagnostics.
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
            Self::SetRegionCapacity { .. } => "SetRegionCapacity",
            Self::SetLocationCapacity { .. } => "SetLocationCapacity",
            Self::AddSpecies { .. } => "AddSpecies",
            Self::TakeAnchor { .. } => "TakeAnchor",
            Self::FoundParcel { .. } => "FoundParcel",
            Self::TransferParcel { .. } => "TransferParcel",
            Self::SetParcelRent { .. } => "SetParcelRent",
            Self::ImproveParcel { .. } => "ImproveParcel",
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
            Self::SetBeingTrade { .. } => "SetBeingTrade",
            Self::SetBeingWorkplace { .. } => "SetBeingWorkplace",
            Self::SetBeingHome { .. } => "SetBeingHome",
            Self::SetBeingSkill { .. } => "SetBeingSkill",
        }
    }

    /// The aggregate family the mutation writes, used as the third commit-order key.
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
            Self::SetRegionCapacity { .. } => "region",
            Self::SetLocationCapacity { .. } => "location",
            Self::FoundParcel { .. }
            | Self::TransferParcel { .. }
            | Self::SetParcelRent { .. }
            | Self::ImproveParcel { .. }
            | Self::SetParcelArrears { .. } => "parcel",
            Self::FoundStructure { .. }
            | Self::AdvanceConstruction { .. }
            | Self::DamageStructure { .. }
            | Self::RemoveStructure { .. }
            | Self::SetStructureStores { .. } => "structure",
            Self::RepairStructure { .. } => "structure",
            Self::SetBeingLife { .. } => "being",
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

    /// The entity the mutation is about, when it names one.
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
            // A mind belongs to a being, so these two are being writes like the rest; the
            // state they land in is `Narrative.minds` rather than `Society.beings`, which is
            // a detail of where the record is kept, not of whose it is.
            Self::SetMindGoal { id, .. } | Self::PushMemory { id, .. } => Some(*id),
            // An anchor is about a being too, for the same reason the mind writes are: where
            // the record is kept is not whose it is.
            Self::TakeAnchor { being, .. } => Some(*being),
            // A purse belongs to a being too, for the same reason the mind writes do: it lands in
            // `Economy.purses` rather than `Society.beings`, and where the record is kept is not
            // whose it is.
            Self::SetBeingPurse { id, .. } => Some(*id),
            Self::SetGoodStock { location, .. }
            | Self::SetGoodPrice { location, .. }
            | Self::SetMarketTaxRate { location, .. }
            | Self::OpenMarket { location } => Some(*location),
            Self::AppendEvent { draft } => Some(draft.subject),
            // The two civilization writes target a singleton section, not an entity. Naming the
            // universe aggregate keeps them detectable as duplicate writes; see
            // [`world_aggregate`].
            Self::SetCivilizationStage { .. } | Self::DiscoverTech { .. } => {
                Some(world_aggregate())
            }
            Self::SetLastRun { .. } | Self::AddPolityTreasury { .. } => None,
            Self::SetBiomass { species, .. } | Self::AddSpecies { id: species, .. } => {
                Some(*species)
            }
            Self::SetRegionCapacity { id, .. } | Self::SetLocationCapacity { id, .. } => Some(*id),
            Self::FoundParcel { id, .. }
            | Self::TransferParcel { id, .. }
            | Self::SetParcelRent { id, .. }
            | Self::ImproveParcel { id, .. }
            | Self::SetParcelArrears { id, .. } => Some(*id),
            Self::FoundStructure { id, .. }
            | Self::AdvanceConstruction { id, .. }
            | Self::DamageStructure { id, .. }
            | Self::RemoveStructure { id, .. }
            | Self::SetStructureStores { id, .. } => Some(*id),
            Self::RepairStructure { id, .. } => Some(*id),
            Self::SetBeingLife { id, .. } => Some(*id),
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

    /// The field the mutation writes.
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
            Self::SetRegionCapacity { .. } => "region_food_capacity",
            Self::SetLocationCapacity { .. } => "location_capacity",
            Self::AddSpecies { .. } => "species",
            Self::TakeAnchor { .. } => "anchor",
            Self::FoundParcel { .. } => "parcel",
            Self::TransferParcel { .. } => "holder",
            Self::SetParcelRent { .. } => "rent_bp",
            Self::ImproveParcel { .. } => "improved_bp",
            Self::SetParcelArrears { .. } => "arrears_days",
            Self::FoundStructure { .. } => "structure",
            Self::AdvanceConstruction { .. } => "progress_bp",
            Self::DamageStructure { .. } => "condition_bp",
            Self::RemoveStructure { .. } => "structure_removed",
            Self::SetStructureStores { .. } => "stores",
            Self::RepairStructure { .. } => "condition_bp",
            Self::SetBeingLife { .. } => "life",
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
        }
    }

    /// A stable ordinal that orders mutations of different kinds inside one aggregate.
    ///
    /// The numbers are part of the commit order; never renumber an existing variant.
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
            // 24: appended, never renumbered, because the ordinal is part of the commit order.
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
        }
    }

    /// The intended value, rendered for diagnostics.
    ///
    /// This is for humans and logs only; it is never parsed back and never hashed.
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
        }
    }
}

/// An ordered buffer of mutations produced by one system during one tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    mutations: Vec<Mutation>,
}

impl ChangeSet {
    /// Creates an empty change set.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mutations: Vec::new(),
        }
    }

    /// Appends one mutation.
    pub fn push(&mut self, mutation: Mutation) {
        self.mutations.push(mutation);
    }

    /// Number of buffered mutations.
    #[must_use]
    pub fn len(&self) -> usize {
        self.mutations.len()
    }

    /// Returns `true` when no mutation is buffered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mutations.is_empty()
    }

    /// Iterates the buffered mutations in push order.
    pub fn iter(&self) -> core::slice::Iter<'_, Mutation> {
        self.mutations.iter()
    }

    /// Borrows the buffered mutations in push order.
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
