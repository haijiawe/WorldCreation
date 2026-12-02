//! 各自独立的版本号（`docs/05-domain-runtime-contracts.md` §2.2）。
//!
//! 生成器、快照、事件、提案、数据集与模型产物各自独立编号。刻意采用不同的 newtype：
//! 若只有一个含糊的 `version` 参数，就可能把快照版本误传给本该用生成器版本的地方。

u32_version! {
    /// 产生初始状态的世界生成器的版本。
    ///
    /// 改变生成器行为就要提升生成器版本，这样每个快照都能由产生它的代码来解释。
    pub struct GeneratorVersion,
}

u32_version! {
    /// 快照载荷 schema 的版本。
    ///
    /// 这是载荷*内部*的版本。快照文件头有它自己的容器格式版本（`docs/10` §2.3），
    /// 那属于 `world-store`。
    pub struct SnapshotVersion,
}

u32_version! {
    /// 已提交事件 schema 的版本。
    pub struct EventVersion,
}

u32_version! {
    /// 提案 schema 的版本。
    pub struct ProposalVersion,
}

u32_version! {
    /// 导出数据集 schema 的版本。
    pub struct DatasetVersion,
}

u32_version! {
    /// 模型产物（提示词、适配器或权重包）的版本。
    pub struct ModelArtifactVersion,
}

u32_version! {
    /// 跨模块边界的 schema 版本。
    ///
    /// 内核 DTO schema 从 1 开始。语义变化会提升版本并要求迁移；未知版本一律拒绝，
    /// 绝不猜测（见 [`SchemaVersion::is_supported`]）。
    pub struct SchemaVersion,
}

impl SchemaVersion {
    /// 本构建实现的 schema 版本。
    ///
    /// 已多次提升，全部源于 postcard 是按位置编码：旧构建写出的载荷在新布局下
    /// 不会解析失败，而是悄悄解析成不同的值。因此每次布局变化都会提升该数字，
    /// 旧载荷一律拒绝、绝不猜测（目前仍没有迁移器）。
    ///
    /// * `2` — JOB-0005：`world-sim` 的 `Society` 增加了 `intents`，
    ///   所有已存世界的布局因此发生变化。
    /// * `3` — JOB-0007：`Economy` 增加了 `markets`/`recipes`，`Polity` 增加了
    ///   `treasury`，布局再次变化。
    /// * `4` — JOB-0008：`Society` 增加了 `factions`，`Civilization` 增加了
    ///   `stage`/`stage_since`/`discovered`。
    /// * `5` — JOB-0009：`Society` 增加了 `intents_decided_at`，`Narrative` 增加了
    ///   `minds`/`anchors`。
    /// * `6` — JOB-0064：`Physical` 的 `Region` 增加了 `x`/`y`，
    ///   运输网络据此在世界网格上量测距离。
    /// * `7` — JOB-0073：`Narrative` 增加了 `archived_through`/`archive_digest`，
    ///   即叙事归档的水印与链摘要（OPEN-25）。日志本身不再是全部历史，
    ///   因此没有注明归档到何处的载荷，不能再被当作注明过的载荷来读。
    /// * `8` — CAP-044: `Economy` gained `purses`, one wallet per being (工资与购食付款的
    ///   落点)。货币从"只有国库持有"变成"国库 + 每个人的钱包"，这是布局变化，所以升一档。
    /// * `9` — JOB-0087: `EventEnvelope` 追加了 `place`。事件从此自带「发生在哪里」，
    ///   而不是让读侧拿 subject 的当前位置去猜；事件存在 `Narrative` 里，所以又一次布局变化。
    /// * `10` — JOB-0095: `WorldState` 末尾追加了 `material`（世界目录与物质层），且
    ///   `WorldMeta` 追加了 `content_hash`/`content_origin`。定义从此是状态的一部分，
    ///   而不是构建产物，所以布局变了、旧 payload 一律拒绝。
    /// * `15` — JOB-0102: `Material` 末尾追加了 `fields`（田块），`Catalog` 末尾追加了
    ///   `crops`（作物目录）。种什么、长到几成、收了几茬，从此都是世界状态里的记录。
    /// * `16` — JOB-0103: `Material` 末尾追加了 `herds`（畜群），`Catalog` 末尾追加了
    ///   `breeds`（品种目录）。养什么、多少头、几天没吃饱，从此都是世界状态里的记录。
    /// * `17` — JOB-0104: `Material` 末尾追加了 `deposits`（矿脉）与 `vehicles`（载具）。
    ///   地底有多少矿、车停在哪、车上装着什么，从此都是世界状态里的记录。
    /// * `18` — JOB-0114: `WorldState` 末尾追加了 `rules`（`WorldRules`：一天多少 tick、
    ///   饥饿与进食阈值、税率、年长、乡野地块份额、采掘产量与工数、沙漠降雨、修缮阈值）。
    ///   这些数过去是 Rust 常量，现在跟着世界走，所以要能随快照读回来——布局变了，旧
    ///   payload 一律拒绝，理由与上几次相同。默认值逐位等于旧常量，因此读数的行为不变。
    /// * `19` — JOB-0116: `Vehicle` 追加了 `in_transit`（`Option<Transit>`：从哪来、去哪、
    ///   什么时候到）。车不再在同一个 tick 里跨地点瞬移，路开始要时间——载具的布局变了，
    ///   所以又升一档。字段带 `serde(default)`，缺省即「停着」，读得进旧 payload，但新写出的
    ///   字节必然不同，因此按惯例拒绝旧版本。
    /// * `20` — JOB-0120: `WorldRules` 又收进八类规则——生育与育龄、职业权重、
    ///   工资与手艺增长、贸易抽成与损耗、迁徙门槛与规模、贪污概率与额度、赈济阈值、
    ///   畜群承载。同样的理由：这些数过去写死在 Rust 里，现在跟着世界走，布局变了，
    ///   旧 payload 一律拒绝。默认值仍逐位等于旧常量，所以换规则之前的行为一点没变。
    /// * `21` — JOB-0121: `WorldState` 末尾追加了 `world_ruleset`（`Option<String>`：这个
    ///   世界用的是内容包里的哪一套命名预设，`None` 表示「按内容包的 `rules` 段或默认值」）。
    ///   世界从此记得自己是「严酷」还是「标准」生成的；字段带 `serde(default)`，缺省即
    ///   `None`，但新写出的字节必然不同，因此照惯例拒绝旧版本。
    /// * `22` — R4: `WorldState` 末尾追加了 `hydro`（`Hydro`：10 km² 流域的网格定标
    ///   常数、产流系数与 1,000 格土壤含水量）。水从此是**世界状态的一部分**，而不是
    ///   跑完就丢的一次计算：重放要把逐格含水量读回来，换个流域也要换一套容量与系数。
    ///   所以布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `23` — R5a: `WorldMeta` 末尾追加了 `calibration_digest`（[u8; 32]：这个世界用的
    ///   是哪一套水文校准数据）。参数包的五项里，`seed`/`generator_version`/
    ///   `dataset_version`/`content_hash` 早就在 `WorldMeta` 里，只有「校准数据版本」一直
    ///   不存在——不记它，「改一个校准常数再重放」会拿新常数去解释旧世界，给出一条看起来
    ///   对、其实换了参数的结论。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `24` — R6: `WorldState` 末尾追加了 `water`（`WaterNet`：供水账的水源/水厂/
    ///   管网/用户四段，含 25 块子流域的日账与年账、每地点的需求/供给/缺口）。水从此不再
    ///   只是土壤里的深度，而是**取水—供水—漏损—进河道**闭合的一本账；重放要把这本账读
    ///   回来，换一个流域也要换一套份额与取水许可。**只追加账，不追加网形**：管径、压力、
    ///   拓扑仍然不存在（`docs/12` §7）。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `25` — R8: `WaterNet` 末尾追加了 `stored_ml` / `storage_capacity_ml`（25 块子流域的
    ///   蓄水量与蓄水容量）。水从此有了**跨日存量**：取水不再只来自当天产流，旱天可以从库里
    ///   放水；日账的闭合式因此从 `产流 = 取水 + 进河道` 变成
    ///   `产流 − 取水 − 进河道 = 蓄水变化`。存量是随世界变化的 25 个数，重放必须读回来，
    ///   与 `hydro` 段的逐格土壤水同一条判据。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `26` — R19: `Society` 末尾追加了 `births`（`BirthRecord`：出生日、时、分、四柱、
    ///   性别、父母与祖德）。出生从此是世界事实，不再由年龄反推；重放必须把出生台账读回来，
    ///   否则同一个人的八字与性别会在读档后漂移。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `27` — R22: `BirthRecord` 末尾追加了 `household_id`（出生户号；0 表示未立户）。
    ///   它记录出生时所在的户，不是当前住址；重放必须读回，否则同一批新生儿的户号会漂移。
    ///   布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `28` — R26: `Society` 末尾追加了 `households`（`Household` 实体：户号、成立 tick、
    ///   成员表含死者）。户从台账标签变成真实成员事实；重放必须读回成员表，否则同户摘要
    ///   会退回台账分组。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `29` — R27: `Society` 末尾追加了 `marriages`（婚姻）与 `guardians`（监护）。
    ///   婚姻与监护是模拟事实，重放必须读回，否则配偶优先与未成年继承份额会在读档后漂移。
    ///   布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `30` — R28: `Physical` 末尾追加了 `cities`（`City`：区域、地点集合、可选现实参照）。
    ///   城市从名称分组变成真实实体，重放必须读回，否则地点归属与城市投影会在读档后漂移。
    ///   布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `31` — R29: `WorldState` 末尾追加了 `health`（免疫到期日表）。免疫是跨日状态，
    ///   归档折叠后无法从日志重建；重放必须读回，否则同一次暴露会在读档后重新感染。
    ///   布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `32` — R38: `Physical` 末尾追加了 `celestial`（`Celestial`：黄赤交角与可选月球
    ///   轨道）。太阳的倾角与月亮的朔望周期从此属于世界，而不是代码里的常数；换一个世界
    ///   可以换一套天体参数，重放必须读回。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `34` — R46: `WaterNet` 末尾追加六个数组（`transferred_in/out_ml_day`、
    ///   `transfer_lost_ml_day` 与三者的累计）。文明层跨块调水从此是世界事实：调出扣蓄水、
    ///   调入进供给、路上损失单列；重放必须读回，否则同一笔调水在读档后会凭空多出或消失。
    ///   布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `35` — R47: `WorldRules` 末尾追加 `civil`（文明法：成年年龄、婚配年龄差、
    ///   每日婚配上上限、男女可婚上限、遗产税率、继承顺序第一层）。婚姻与继承从
    ///   代码常量变成世界事实，换一套法律就要读回一套法律；布局变了，旧 payload
    ///   一律拒绝，理由与前几次相同。
    /// * `36` — R49: `Ecology` 末尾追加 `cohorts`（三龄级细分）与 `succession`（区域
    ///   演替成熟度）。种群结构与演替从「一个总数 + 一个常数」变成可读回的世界事实，
    ///   因为承载能力会因此改变；布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `37` — R51: `Polity` 末尾追加 `legitimacy_bp`、`tax_compliance_bp`、
    ///   `unrest_bp` 与 `treasury_at_last_day`。政治从「只有一个国库的 facts-only 层」变成
    ///   有状态、有失败路径的机制：合法性决定税收遵从率，遵从率直接乘进市场抽税；
    ///   布局变了，旧 payload 一律拒绝，理由与前几次相同。
    /// * `38` — R52: `WorldState` 末尾追加 `public_opinion`（每个区域的信任、传言、
    ///   失真与审查级别）。舆论从 facts-only 的折叠账本变成可读回的状态：信任会回头
    ///   修合法性，审查会压传言、抬失真；布局变了，旧 payload 一律拒绝，理由与
    ///   前几次相同。
    /// * `39` — R78: `WorldState` 末尾追加 `soil`（每个区域的耕地表土厚度）。侵蚀从
    ///   “只折当年地力”变成有存量的多年过程：厚度跨世界年扣减，薄到 200 mm 以下折产；
    ///   重放必须读回厚度，否则同一块地会在读档后回到 300 mm。布局变了，旧 payload
    ///   一律拒绝，理由与前几次相同。
    /// * `40` — R81: `WorldState` 末尾追加 `parcel_practices`（只登记非 `generic`
    ///   的地块措施；`contour` 按 USDA AH-537 表 13 的坡度分档算 P）。措施是状态，
    ///   不是从改良度猜出来的：同一改良度在 `generic` 与 `contour` 下 P 不同，重放
    ///   必须读回。布局变了，旧 payload 一律拒绝，理由与前几次相同。
    pub const CURRENT: Self = Self::new(40);

    /// 本构建能否解释声明版本为 `self` 的载荷。
    ///
    /// 目前只支持恰好等于 [`Self::CURRENT`]：尚无迁移路径，
    /// 因此更旧或更新的载荷都会被拒绝，而不是被误读。
    pub const fn is_supported(self) -> bool {
        self.get() == Self::CURRENT.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_newtypes_are_distinct_and_monotonic() {
        assert_eq!(GeneratorVersion::ZERO.get(), 0);
        assert_eq!(GeneratorVersion::new(2).get(), 2);
        assert_eq!(
            GeneratorVersion::new(2).checked_next(),
            Some(GeneratorVersion::new(3))
        );
        assert_eq!(GeneratorVersion::new(u32::MAX).checked_next(), None);
        assert_eq!(SnapshotVersion::new(1).to_string(), "1");
        assert_eq!(EventVersion::new(4).get(), 4);
        assert_eq!(ProposalVersion::new(4).get(), 4);
        assert_eq!(DatasetVersion::new(4).get(), 4);
        assert_eq!(ModelArtifactVersion::new(4).get(), 4);
    }

    #[test]
    fn schema_version_rejects_unknown_versions() {
        // 契约不在具体数字，而在于当前版本受支持、其它旧版本都不受支持。
        // 钉死字面值只会在未来每次升版时都要改。
        assert!(SchemaVersion::CURRENT.get() >= 1, "versions are one-based");
        assert!(SchemaVersion::CURRENT.is_supported());
        assert!(!SchemaVersion::ZERO.is_supported());
        for stale in 1..SchemaVersion::CURRENT.get() {
            assert!(
                !SchemaVersion::new(stale).is_supported(),
                "v{stale} payloads have an older layout and must not be read as v{CURRENT}",
                CURRENT = SchemaVersion::CURRENT.get()
            );
        }
        assert!(!SchemaVersion::new(u32::MAX).is_supported());
    }

    #[test]
    fn versions_serialize_as_bare_numbers() {
        let current = SchemaVersion::CURRENT.get().to_string();
        assert_eq!(
            serde_json::to_string(&SchemaVersion::CURRENT).expect("json"),
            current
        );
        assert_eq!(
            serde_json::from_str::<SchemaVersion>(&current).expect("json"),
            SchemaVersion::CURRENT
        );
        assert!(serde_json::from_str::<SchemaVersion>("\"1\"").is_err());
        assert!(serde_json::from_str::<SchemaVersion>("-1").is_err());
    }
}
