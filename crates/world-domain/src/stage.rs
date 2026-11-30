//! 调度词汇：阶段、状态透镜、节拍与系统描述符
//! (`docs/05-domain-runtime-contracts.md` §3、§4.1、§4.2)。
//!
//! 本模块只*声明*系统。`System` trait、变更缓冲与提交流水线属于确定性内核（JOB-0004）；这里没有任何运行时行为。

use crate::{DomainError, SchemaVersion, SystemId, Tick};

closed_enum! {
    /// 一个 tick 内系统运行的固定顺序。
    ///
    /// 该顺序是确定性契约的一部分：改变顺序会改变结果，因此变体只能追加，绝不重排或重新编号。
    pub enum Stage {
        /// 校验并规范化输入的命令与已接受的提案。
        ValidateInputs = 0 => "ValidateInputs",
        /// 从慢变量推导物理状态（气候、地质、水文）。
        DerivePhysical = 1 => "DerivePhysical",
        /// 为决策代理感知局部情况。
        Sense = 2 => "Sense",
        /// 运行尚未触及世界事实的局部决策。
        DecideLocal = 3 => "DecideLocal",
        /// 应用裁决器已接受的提案。
        ApplyAcceptedProposals = 4 => "ApplyAcceptedProposals",
        /// 解析聚合体之间的领域交互。
        ResolveDomains = 5 => "ResolveDomains",
        /// 将接受的变更提交为世界事实。
        CommitFacts = 6 => "CommitFacts",
        /// 从已提交的事实构建读模型。
        BuildProjections = 7 => "BuildProjections",
        /// 在快照边界处关闭该 tick。
        SnapshotBoundary = 8 => "SnapshotBoundary",
    }
}

closed_enum! {
    /// 世界状态的一个粗粒度分段（`docs/05` §3）。
    ///
    /// 系统声明它们读写哪些透镜，以便内核排序、审阅者查看跨领域耦合。透镜刻意保持粗粒度：
    /// 它们是调度与审阅工具，不是细粒度的借用检查器。
    pub enum StateLens {
        /// 世界元数据：身份、tick、修订号、版本。
        Meta = 0 => "meta",
        /// 气候、地形、地质、水文。
        Physical = 1 => "physical",
        /// 物种、种群、生物量、栖息地。
        Ecology = 2 => "ecology",
        /// 生产、贸易、价格、库存。
        Economy = 3 => "economy",
        /// 人物、家庭、群体、文化。
        Society = 4 => "society",
        /// 聚落、基础设施、技术。
        Civilization = 5 => "civilization",
        /// 派系、政体、外交、冲突。
        Polity = 6 => "polity",
        /// 叙事、主张、记忆、声望。
        Narrative = 7 => "narrative",
        /// 存储在世界状态中的各系统记账数据。
        SystemState = 8 => "system_state",
        /// 土地、工程、工具及其持有的存量——物质层（JOB-0096）。
        Material = 9 => "material",
    }
}

/// 系统运行频率，以 tick 表示。
///
/// 内核为每个系统保存 `last_run_tick`；当 `now >= last_run_tick + interval` 时系统到期。
/// 默认值是 [`Cadence::EVERY_TICK`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cadence(u32);

impl Cadence {
    /// 每个 tick 都运行。
    pub const EVERY_TICK: Self = Self(1);

    /// 用 tick 间隔构造节拍。
    ///
    /// # Errors
    ///
    /// 传入 `0` 时返回 [`DomainError::ZeroCadenceInterval`]：零间隔没有意义，且会让调度依赖求值顺序。
    pub const fn every(ticks: u32) -> Result<Self, DomainError> {
        if ticks == 0 {
            return Err(DomainError::ZeroCadenceInterval);
        }
        Ok(Self(ticks))
    }

    /// 以 tick 为单位的间隔。
    pub const fn ticks(self) -> u32 {
        self.0
    }

    /// 判断上次在 `last_run` 运行的系统在 `now` 是否到期。
    ///
    /// 使用饱和加法，避免极大间隔回绕成“总是到期”；饱和后的和永远不会到期，这是诚实的答案。
    pub const fn is_due(self, last_run: Tick, now: Tick) -> bool {
        now.get() >= last_run.get().saturating_add(self.0 as u64)
    }
}

impl Default for Cadence {
    fn default() -> Self {
        Self::EVERY_TICK
    }
}

impl serde::Serialize for Cadence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Cadence {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ticks = <u32 as serde::Deserialize<'de>>::deserialize(deserializer)?;
        Self::every(ticks).map_err(<D::Error as serde::de::Error>::custom)
    }
}

/// 模拟系统的纯声明性描述。
///
/// 这是注册系统的元数据部分：它读什么、写什么、何时运行、使用哪个 schema 版本。
/// 可运行部分（`System` trait）由内核 job 定义，因此本 crate 保持无行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct SystemMetaDescriptor {
    /// 稳定的系统标识符，在整个注册表中唯一。
    pub id: SystemId,
    /// 该系统运行的流水线阶段。
    pub stage: Stage,
    /// 该系统读取的状态透镜。
    pub reads: &'static [StateLens],
    /// 该系统写入的状态透镜。
    pub writes: &'static [StateLens],
    /// 系统运行频率。
    pub cadence: Cadence,
    /// 该系统拥有的状态的 schema 版本。
    pub version: SchemaVersion,
    /// 内核是否允许该系统与同阶段的其他系统并发运行。
    pub parallel_safe: bool,
}

impl SystemMetaDescriptor {
    /// 构造描述符。
    pub const fn new(
        id: SystemId,
        stage: Stage,
        reads: &'static [StateLens],
        writes: &'static [StateLens],
        cadence: Cadence,
        version: SchemaVersion,
        parallel_safe: bool,
    ) -> Self {
        Self {
            id,
            stage,
            reads,
            writes,
            cadence,
            version,
            parallel_safe,
        }
    }

    /// 检查描述符是否自相矛盾。
    ///
    /// # Errors
    ///
    /// 当 `reads` 或 `writes` 重复列出同一透镜时返回 [`DomainError::DuplicateLens`]。
    /// 同一透镜同时出现在两个列表中是刻意允许的：系统可以读写同一分段（读-改-写），
    /// 但这样的系统不得与该分段的另一个写入者并行调度——内核依据这两个列表而非重复声明来强制此约束。
    pub fn validate(&self) -> Result<(), DomainError> {
        check_duplicate_lenses(self.reads, "reads")?;
        check_duplicate_lenses(self.writes, "writes")?;
        Ok(())
    }
}

fn check_duplicate_lenses(
    lenses: &'static [StateLens],
    list: &'static str,
) -> Result<(), DomainError> {
    for (index, lens) in lenses.iter().enumerate() {
        if lenses[..index].contains(lens) {
            return Err(DomainError::DuplicateLens { lens: *lens, list });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_LENSES: &[StateLens] = &[];

    #[test]
    fn stage_order_matches_the_documented_pipeline() {
        let expected = [
            Stage::ValidateInputs,
            Stage::DerivePhysical,
            Stage::Sense,
            Stage::DecideLocal,
            Stage::ApplyAcceptedProposals,
            Stage::ResolveDomains,
            Stage::CommitFacts,
            Stage::BuildProjections,
            Stage::SnapshotBoundary,
        ];
        assert_eq!(Stage::ALL, expected);
        assert_eq!(Stage::COUNT, 9);
        for (index, stage) in expected.iter().copied().enumerate() {
            assert_eq!(stage.code() as usize, index, "stage code drifted");
            assert_eq!(Stage::from_code(index as u8), Some(stage));
        }
        assert_eq!(Stage::ValidateInputs.as_str(), "ValidateInputs");
        assert_eq!(Stage::SnapshotBoundary.as_str(), "SnapshotBoundary");
        assert_eq!(Stage::from_text("DecideLocal"), Some(Stage::DecideLocal));
        assert_eq!(Stage::from_text("decide_local"), None);
        assert_eq!(Stage::from_code(9), None);
    }

    #[test]
    fn stages_compare_in_pipeline_order() {
        assert!(Stage::ValidateInputs < Stage::DerivePhysical);
        assert!(Stage::DerivePhysical < Stage::Sense);
        assert!(Stage::Sense < Stage::DecideLocal);
        assert!(Stage::DecideLocal < Stage::ApplyAcceptedProposals);
        assert!(Stage::ApplyAcceptedProposals < Stage::ResolveDomains);
        assert!(Stage::ResolveDomains < Stage::CommitFacts);
        assert!(Stage::CommitFacts < Stage::BuildProjections);
        assert!(Stage::BuildProjections < Stage::SnapshotBoundary);
        let mut stages = vec![Stage::SnapshotBoundary, Stage::Sense, Stage::CommitFacts];
        stages.sort();
        assert_eq!(
            stages,
            vec![Stage::Sense, Stage::CommitFacts, Stage::SnapshotBoundary]
        );
    }

    #[test]
    fn stage_uses_stable_text_and_codes() {
        assert_eq!(
            serde_json::to_string(&Stage::CommitFacts).expect("json"),
            "\"CommitFacts\""
        );
        assert!(serde_json::from_str::<Stage>("\"commit_facts\"").is_err());
        assert!(serde_json::from_str::<Stage>("\"Unknown\"").is_err());
        assert_eq!(StateLens::ALL.len(), 10);
        assert_eq!(StateLens::Meta.as_str(), "meta");
        assert_eq!(StateLens::SystemState.as_str(), "system_state");
        assert_eq!(
            serde_json::to_string(&StateLens::Physical).expect("json"),
            "\"physical\""
        );
    }

    #[test]
    fn cadence_requires_a_positive_interval_and_is_due_on_schedule() {
        assert_eq!(Cadence::EVERY_TICK.ticks(), 1);
        assert!(matches!(
            Cadence::every(0),
            Err(DomainError::ZeroCadenceInterval)
        ));
        let cadence = Cadence::every(5).expect("valid cadence");
        assert_eq!(cadence.ticks(), 5);
        assert!(!cadence.is_due(Tick::ZERO, Tick::new(4)));
        assert!(cadence.is_due(Tick::ZERO, Tick::new(5)));
        assert!(cadence.is_due(Tick::ZERO, Tick::new(6)));
        assert!(!cadence.is_due(Tick::new(10), Tick::new(14)));
        assert!(cadence.is_due(Tick::new(10), Tick::new(15)));
        // 很大的间隔仍能放进 u64 tick：到期检查既不能回绕成提前运行，也不能饱和成永久“从不到期”。
        let huge = Cadence::every(u32::MAX).expect("valid cadence");
        assert!(!huge.is_due(Tick::ZERO, Tick::new(u64::from(u32::MAX) - 1)));
        assert!(huge.is_due(Tick::ZERO, Tick::new(u64::from(u32::MAX))));

        assert_eq!(serde_json::to_string(&cadence).expect("json"), "5");
        assert_eq!(serde_json::from_str::<Cadence>("5").expect("json"), cadence);
        assert!(serde_json::from_str::<Cadence>("0").is_err());
        assert_eq!(Cadence::default(), Cadence::EVERY_TICK);
    }

    #[test]
    fn system_descriptor_validates_duplicate_lenses() {
        const READS: &[StateLens] = &[StateLens::Physical, StateLens::Economy];
        const WRITES: &[StateLens] = &[StateLens::Economy, StateLens::Economy];
        let descriptor = SystemMetaDescriptor::new(
            SystemId::new(7),
            Stage::DerivePhysical,
            READS,
            WRITES,
            Cadence::every(3).expect("valid"),
            SchemaVersion::CURRENT,
            true,
        );
        assert_eq!(descriptor.id.get(), 7);
        assert_eq!(descriptor.stage, Stage::DerivePhysical);
        assert!(descriptor.parallel_safe);
        assert!(matches!(
            descriptor.validate(),
            Err(DomainError::DuplicateLens { list: "writes", .. })
        ));

        let clean = SystemMetaDescriptor::new(
            SystemId::new(8),
            Stage::Sense,
            READS,
            &[StateLens::Economy],
            Cadence::EVERY_TICK,
            SchemaVersion::CURRENT,
            false,
        );
        assert_eq!(clean.validate(), Ok(()));
        assert_eq!(clean.reads, READS);

        let empty = SystemMetaDescriptor::new(
            SystemId::ZERO,
            Stage::ValidateInputs,
            NO_LENSES,
            NO_LENSES,
            Cadence::EVERY_TICK,
            SchemaVersion::CURRENT,
            false,
        );
        assert_eq!(empty.validate(), Ok(()));

        let json = serde_json::to_string(&clean).expect("json");
        assert!(json.contains("\"stage\":\"Sense\""));
        assert_eq!(
            serde_json::to_string(&clean).expect("json"),
            json,
            "serialization must be byte stable"
        );
    }
}
