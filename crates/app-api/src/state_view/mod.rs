//! 当前状态读模型（state views）：五块直接读 [`WorldState`] 字段的世界状态，外加一个人口诊断视图。
//!
//! `demography` 是 R69 追加的只读诊断，不是 `StateLayerKind` 的第六层，也不进入
//! 产品契约生成物；它只服务 `worldctl info` 与 E7a/E7e 的证据核对。R70 在同一个视图里
//! 追加 `period`，用出生/死亡事件 tick 累计暴露人年；R72 再追加死因 × 年龄带交叉计数与
//! 排除战争/探险的自然口径，仍然只读、不写状态、不升 D3。
//!
//! # 为什么和 [`crate::views`] 分家
//!
//! [`crate::views`] 那一族覆盖的是**只写事实日志、不写派生状态**的五层
//! （politics/military/exploration/stage/industry）：它们的全部可观察结果都是事件日志
//! 的一次 fold，所以读模型的正确性问题等于「这段日志我读全了吗」，于是它们必须带
//! [`crate::views::coverage::Coverage`]。
//!
//! 这一族不一样。地理、经济、生态、文明、物质五块是**当前状态**：region/location 名册、市场账本、
//! 钱包、物种生物量、已解锁科技、地块与建筑，全都已经是 [`WorldState`] 里的字段，读模型只做三件事——
//!
//! * 把它们摊平成前端好画的形状（按 id 升序的行、聚合总量、网格尺寸）；
//! * 换成统一的 wire 表示（[`EntityId`] 走 base32、枚举走稳定 wire 名、`Grams`/`Money`
//!   走十进制数字、`Tick` 走十进制字符串）；
//! * 补上 id 旁边的人名/地名（[`crate::views::display_name`]），查不到就留空，绝不编造。
//!
//! 因此这一族**没有 coverage，也不该有**：它不是从可裁剪的日志里重建事实，而是直接读内存里
//! 的权威状态。硬塞一个 coverage 会暗示「这次读取可能不完整」，那是假的——状态字段要么在
//! 要么不在，没有任何中间态。两个族分开还有第二个理由：这一个族的读路径完全不碰
//! [`crate::views`] 的五个 ledger，改动它不会搅动那五层的金样与覆盖判据。
//!
//! # 信封与错误
//!
//! 五条命令共用同一个封套 [`WorldStateViewDto`]，只有 [`StateView`] 变体不同，与
//! `world_layer_view` 的 `layer`/`world_id`/`tick` 约定逐字节一致。未知层名不是 `internal`
//! 而是 `INVALID_ARGUMENT` + `details.reason = "unknown-layer"`：请求写错了，重试也一样错。
//!
//! [`EntityId`]: world_domain::EntityId

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::WorldId;
use world_sim::state::WorldState;

use crate::error::ApiError;

pub mod civilization;
pub mod demography;
pub mod ecology;
pub mod economy;
pub mod geography;
pub mod health;
pub mod material;

pub use civilization::{CivilizationView, NextTechRow, TechRow};
pub use ecology::{EcologyView, SpeciesRow, TrophicRow};
pub use economy::{EconomyView, GoodDefRow, GoodRow, MAX_PURSE_ROWS, MarketRow, PurseRow};
pub use geography::{
    CityRow, FLOW_WINDOW_TICKS, GeographyView, LocationRow, MAX_FLOWS, RegionFlowRow, RegionRow,
};
pub use health::{ClinicRow, HealthAgeBand, HealthView};
pub use material::{
    DepositGoodRow, FieldCropRow, HerdBreedRow, LocationMaterialRow, MaterialEntityRow,
    MaterialView, ParcelKindRow, RegionMaterialRow, StructureWorkRow, VehicleWorkRow,
};

/// [`StateLayerKind::unknown_layer`] 写进 `details.reason` 的取值。
///
/// 与 [`crate::layer_view::REASON_UNKNOWN_LAYER`] 是同一个字符串：两条命令的失败原因同构，
/// 前端可以用一个分支同时处理。常量故意分开声明，免得两个族的错误契约被一次重命名绑死。
pub const REASON_UNKNOWN_STATE_LAYER: &str = "unknown-layer";

/// 请求的是哪一层当前状态。
///
/// 变体名与 wire 名一一对应，wire 名见 [`StateLayerKind::NAMES`]。解析是**精确匹配**：
/// 不折叠大小写，也不接受别名，因为 wire 名就是契约。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateLayerKind {
    /// 地理：region/location 名册、食物容量与库存。
    Geography,
    /// 经济：国库、钱包、市场账本。
    Economy,
    /// 生态：物种名册与生物量。
    Ecology,
    /// 文明：阶段与科技梯。
    Civilization,
    /// 物质：地块、建筑、田块、畜群、矿脉与载具。
    Material,
}

impl StateLayerKind {
    /// 五个 wire 名，顺序与 [`StateLayerKind::ALL`] 一致。
    ///
    /// 顺序是契约的一部分：前端页签按这个顺序排，既有四层不能被挤位，所以物质层排在最后。
    pub const NAMES: [&'static str; 5] = [
        "geography",
        "economy",
        "ecology",
        "civilization",
        "material",
    ];

    /// 每一层，按 wire 名顺序。
    pub const ALL: [Self; 5] = [
        Self::Geography,
        Self::Economy,
        Self::Ecology,
        Self::Civilization,
        Self::Material,
    ];

    /// 稳定 wire 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Geography => "geography",
            Self::Economy => "economy",
            Self::Ecology => "ecology",
            Self::Civilization => "civilization",
            Self::Material => "material",
        }
    }

    /// 解析 wire 名；未知名字返回 `None`，由调用方转成 `INVALID_ARGUMENT`。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// 未知层名的错误：`INVALID_ARGUMENT`，`details.reason` 固定，`details.accepted` 给出全部合法名字。
    ///
    /// `accepted` 是给前端「拼错了该填什么」用的：消息在日志里给人看，`accepted` 在代码里给
    /// 程序看，两者不互相替代。
    #[must_use]
    pub fn unknown_layer(text: &str, correlation_id: &str) -> ApiError {
        ApiError::invalid_argument(
            format!(
                "unknown state layer {text:?}; expected one of {}",
                Self::NAMES.join(", ")
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_UNKNOWN_STATE_LAYER,
            "accepted": Self::NAMES,
        }))
    }

    /// 按这一层构造视图。
    fn view(self, state: &WorldState) -> StateView {
        match self {
            Self::Geography => StateView::Geography(geography::build(state)),
            Self::Economy => StateView::Economy(economy::build(state)),
            Self::Ecology => StateView::Ecology(ecology::build(state)),
            Self::Civilization => StateView::Civilization(civilization::build(state)),
            Self::Material => StateView::Material(material::build(state)),
        }
    }
}

/// 一条 `world_state_view` 请求，已经过宿主形态校验（缺失的 `world_id` 会在这里变成空串，
/// 由 [`crate::workspace`] 用既有错误路径拒绝）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateViewRequest {
    /// 世界 id 的十六进制文本；空串表示「没打开任何世界」。
    pub world_id: String,
    /// 层名，取值见 [`StateLayerKind::NAMES`]；空串与任何未知名一样被拒。
    pub layer: String,
}

/// 五层当前状态的联合体。
///
/// 用 `#[serde(untagged)]`：JSON 里 `view` 直接就是该层 body 对象，不再套一层变体名标签，
/// 这样前端 `data.view.regions` 之类可以直接写，不必先按标签分派。与
/// [`crate::layer_view::LayerView`] 同一套写法。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum StateView {
    /// 地理层。
    Geography(GeographyView),
    /// 经济层。
    Economy(EconomyView),
    /// 生态层。
    Ecology(EcologyView),
    /// 文明层。
    Civilization(CivilizationView),
    /// 物质层。
    Material(MaterialView),
}

/// `world_state_view` 的响应封套：五层共用，只有 [`StateView`] 变体不同。
///
/// 与 [`crate::layer_view::WorldLayerViewDto`] 的差别只有一个：这里**没有** `coverage` 字段。
/// 那一族读的是可能被裁剪的事件日志，这一族读的是内存里的权威状态，没有「日志不全」这回事。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldStateViewDto {
    /// 回显层名，取值见 [`StateLayerKind::NAMES`]。
    pub layer: String,
    /// 世界 id，与既有 projection/layer DTO 同一种表示（小写十六进制 [`WorldId::to_hex`]）。
    pub world_id: String,
    /// 构造这份视图时世界的 tick，十进制字符串（与既有 DTO 的 `u64` 表示法一致）。
    pub tick: String,
    /// 构造这份视图时世界的 revision，十进制字符串。
    ///
    /// 这是**版本戳**（JOB-0122）：每推进一次世界 `WorldState::meta.revision` 就 +1，
    /// 所以前端把这一份读数的 `revision` 记下来，之后只用一条极便宜的单行投影
    /// （`projection_query` 的 `world_overview`，封套自带同一个 `revision`）做比较，
    /// 就知道手上这一层数据有没有过期，不必为了「变没变」整层重拉。
    ///
    /// 它与 `tick` 不是一回事：同一 tick 内也可能有多次提交（例如批处理里连续几次写入），
    /// `revision` 是单调的提交序号，`tick` 是模拟时钟。只用 `tick` 会漏掉那种情况。
    pub revision: String,
    /// 这一层的 body。
    pub view: StateView,
}

/// 把当前状态摊平成 wire DTO。
///
/// 读取本身是纯函数：不推进 tick、不改任何字段，也不写日志——与
/// [`crate::layer_view::layer_view_dto`] 一样，读模型不该有副作用。
#[must_use]
pub fn state_view_dto(
    kind: StateLayerKind,
    world_id: WorldId,
    state: &WorldState,
) -> WorldStateViewDto {
    let now = state.meta.tick;
    WorldStateViewDto {
        layer: kind.as_str().to_string(),
        world_id: world_id.to_hex(),
        tick: now.to_string(),
        // 版本戳直接从权威状态抄，不另设计数器：多一份计数就多一处会和 `meta` 走散的地方。
        revision: state.meta.revision.get().to_string(),
        view: kind.view(state),
    }
}
