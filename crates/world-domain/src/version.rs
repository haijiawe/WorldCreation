//! Distinct version numbers (`docs/05-domain-runtime-contracts.md` §2.2).
//!
//! Generators, snapshots, events, proposals, datasets and model artifacts version
//! independently. They are separate newtypes on purpose: a single vague `version`
//! parameter would let a snapshot version be passed where a generator version belongs.

u32_version! {
    /// Version of the world generator that produced an initial state.
    ///
    /// Changing generator behaviour is a new generator version, so that a snapshot can
    /// be explained by the code that produced it.
    pub struct GeneratorVersion,
}

u32_version! {
    /// Version of the snapshot payload schema.
    ///
    /// This is the version *inside* the payload. The snapshot file header carries its own
    /// container format version (`docs/10` §2.3), which belongs to `world-store`.
    pub struct SnapshotVersion,
}

u32_version! {
    /// Version of a committed event schema.
    pub struct EventVersion,
}

u32_version! {
    /// Version of a proposal schema.
    pub struct ProposalVersion,
}

u32_version! {
    /// Version of an exported dataset schema.
    pub struct DatasetVersion,
}

u32_version! {
    /// Version of a model artifact (prompt, adapter or weights bundle).
    pub struct ModelArtifactVersion,
}

u32_version! {
    /// Version of a schema crossing a module boundary.
    ///
    /// The kernel DTO schema starts at 1. Semantic changes raise it and require a
    /// migration; unknown versions are rejected, never guessed
    /// ([`SchemaVersion::is_supported`]).
    pub struct SchemaVersion,
}

impl SchemaVersion {
    /// The schema version this build implements.
    ///
    /// Bumped four times, all of them because postcard is a positional encoding: a
    /// payload written by an older build does not fail to parse under a newer
    /// layout, it silently parses into different values. So every layout change
    /// raises this number and older payloads are refused, never guessed (there is
    /// still no migrator).
    ///
    /// * `2` — JOB-0005: `world-sim`'s `Society` gained `intents`, moving the
    ///   layout of every saved world.
    /// * `3` — JOB-0007: `Economy` gained `markets`/`recipes` and `Polity` gained
    ///   `treasury`, moving the layout again.
    /// * `4` — JOB-0008: `Society` gained `factions`, and `Civilization` gained
    ///   `stage`/`stage_since`/`discovered`.
    /// * `5` — JOB-0009: `Society` gained `intents_decided_at`, and `Narrative` gained
    ///   `minds`/`anchors`.
    /// * `6` — JOB-0064: `Physical`'s `Region` gained `x`/`y`, the world grid the
    ///   transport network measures distance over.
    /// * `7` — JOB-0073: `Narrative` gained `archived_through`/`archive_digest`, the
    ///   watermark and chain digest of the narrative archive (OPEN-25). The log itself
    ///   is no longer the whole history, so a payload that does not say how far it
    ///   archived cannot be read as one that does.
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
    pub const CURRENT: Self = Self::new(25);

    /// Whether this build can interpret a payload declaring version `self`.
    ///
    /// Today only exactly [`Self::CURRENT`] is supported: there is no migration path yet,
    /// so an older or newer payload is refused rather than misread.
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
        // The number is not the contract; that it is supported while every
        // older version is not, is. Pinning the literal would only have to be
        // edited by every future bump.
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
