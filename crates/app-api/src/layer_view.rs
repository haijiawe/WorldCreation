//! 六个层级读模型合并进一个线上传输的信封。
//!
//! [`crate::views`] 把事件日志折叠成六个按层级划分的读模型——政治、军事、
//! 探索、舞台、工业与文化——在本模块出现之前，`app-api` 之外无法访问它们。
//! 本模块是它们传输时所处的信封：层级名、世界、折叠所运行的 tick、
//! [`Coverage`] 判定，以及该层级自身的视图结构体。
//!
//! # 为什么用一个信封加联合体主体
//!
//! 六个视图主体各不相同，但它们周围的四个字段一致，因此信封只承载共享部分一次，
//! 由 [`LayerView`] 承载主体。该主体是一个无标签联合体，与
//! [`crate::projection::ProjectionRow`] 完全一样：线上传输的是裸视图对象，而不是
//! 额外套一层 `{"politics": …}` 嵌套，而 [`WorldLayerViewDto::layer`]——即请求所携带的
//! 同一个字符串——告知客户端收到的是哪一个成员。
//!
//! # 本模块不做什么
//!
//! 这里不重新实现任何折叠：每个主体都来自其 [`crate::views`] 入口
//! （[`politics_view`]、[`military_view`]、[`exploration_view`]、[`stage_view`]、
//! [`industry_view`]、[`culture_view`]）。这是有意为之——JOB-0059 冻结了那些折叠
//! 及其测试，culture 的折叠另由其自身的测试冻结，而在此处对账本再做一次读取，
//! 正是两者会产生漂移的方式。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use world_domain::{Tick, WorldId};
use world_sim::state::WorldState;

use crate::error::ApiError;
use crate::views::coverage::Coverage;
use crate::views::culture::{CultureView, culture_view};
use crate::views::exploration::{ExplorationView, exploration_view};
use crate::views::industry::{IndustryView, industry_view};
use crate::views::military::{MilitaryView, military_view};
use crate::views::politics::{PoliticsView, politics_view};
use crate::views::stage::{StageView, stage_view};

/// 当 `layer` 不在 [`LayerKind::NAMES`] 中时稳定的 `details.reason`。
///
/// 十个 [`crate::ErrorCode`] 变体是冻结的封闭集合，因此“那不是层级”
/// 无法拥有自己的错误码：它与其他任何坏参数属于同一种结构性错误，
/// 而该字符串正是 UI 用来分支的依据（[`crate::approval`] 已确立的约定）。
pub const REASON_UNKNOWN_LAYER: &str = "unknown-layer";

/// 拥有读模型的六个模拟层级。
///
/// 线上名称（[`LayerKind::as_str`]）是调用方唯一发送的名称。该枚举的存在，
/// 使得未知层级在一开始就被一次性拒绝，而不会到达折叠层、让折叠返回空账本，
/// 从而让 UI 把“你什么都没请求”误画成“什么都没发生”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerKind {
    /// 系统 28/29/30：官职、王朝、条约、继承。
    Politics,
    /// 系统 31/32：战争、战役、围城、军阶、军队。
    Military,
    /// 系统 33/34：地牢、路线、殖民地、接触、任务。
    Exploration,
    /// 系统 35/36：当日的舞台、其氛围与锚点。
    Stage,
    /// 系统 37：工坊、发明、权力层级。
    Industry,
    /// 系统 24：作品、建筑与节庆。
    ///
    /// 有意声明在最后：[`Self::NAMES`] 是只追加的线上词汇表，因此一个层级
    /// 即便其系统 id 比此处所有其他层级都更早，也仍追加在末尾。
    Culture,
}

impl LayerKind {
    /// 每个线上名称，按声明顺序。
    pub const NAMES: [&'static str; 6] = [
        "politics",
        "military",
        "exploration",
        "stage",
        "industry",
        "culture",
    ];

    /// 每个类别，按声明顺序。
    pub const ALL: [LayerKind; 6] = [
        LayerKind::Politics,
        LayerKind::Military,
        LayerKind::Exploration,
        LayerKind::Stage,
        LayerKind::Industry,
        LayerKind::Culture,
    ];

    /// 调用方发送、响应回显的名称。
    pub const fn as_str(self) -> &'static str {
        match self {
            LayerKind::Politics => "politics",
            LayerKind::Military => "military",
            LayerKind::Exploration => "exploration",
            LayerKind::Stage => "stage",
            LayerKind::Industry => "industry",
            LayerKind::Culture => "culture",
        }
    }

    /// 解析线上名称；其它一律为 `None`（参见 [`Self::unknown_layer`]）。
    ///
    /// 匹配是精确的，不折叠大小写：该名称是 UI 发送的线上值，
    /// 在此接受 `Politics` 会往词汇表里放入它的第二种拼写。
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// 未知 `layer` 产生的 [`crate::ErrorCode::InvalidArgument`]。
    ///
    /// `text` 原样回显，使消息点名调用方实际发送的内容；有效名称也会被列出，
    /// 因为补救方式是“发送其中之一”，而不是“发送别的什么”。
    pub fn unknown_layer(text: &str, correlation_id: &str) -> ApiError {
        ApiError::invalid_argument(
            format!(
                "unknown layer {text:?}; expected one of {}",
                Self::NAMES.join(", ")
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_UNKNOWN_LAYER }))
    }

    /// 在 `now` 处把 `state` 折叠成本层级的视图。
    ///
    /// 六个折叠中有三个观察时钟：politics 与 stage 从 `now` 取账本窗口，
    /// culture 则从 `state.meta.tick` 取自身窗口——两者是同一个值，因为
    /// [`layer_view_dto`] 把 `state.meta.tick` 作为 `now` 传入。另外三个按日志原样读取。
    #[must_use]
    pub fn view(self, state: &WorldState, now: Tick) -> LayerView {
        match self {
            LayerKind::Politics => LayerView::Politics(Box::new(politics_view(state, now))),
            LayerKind::Military => LayerView::Military(Box::new(military_view(state))),
            LayerKind::Exploration => LayerView::Exploration(Box::new(exploration_view(state))),
            LayerKind::Stage => LayerView::Stage(Box::new(stage_view(state, now))),
            LayerKind::Industry => LayerView::Industry(Box::new(industry_view(state))),
            LayerKind::Culture => LayerView::Culture(Box::new(culture_view(state))),
        }
    }
}

/// 一个层级读模型请求：哪个世界，以及六个层级中的哪一个。
///
/// 两个字段都按调用方发送的原样传输；层级在世界线程上校验，
/// 与 [`crate::workspace::Workspace::projection_query`] 校验 `world_id` 是同一处，
/// 因此坏的层级名与坏的世界 id 走同一次往返失败，而不是另一条规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerViewRequest {
    /// 要折叠的世界，32 位小写十六进制。
    pub world_id: String,
    /// 层级名，取自 [`LayerKind::NAMES`] 之一。
    pub layer: String,
}

/// 一个 [`WorldLayerViewDto`] 的主体：某一层级的读模型。
///
/// 线上形状是裸视图对象——无标签、无包装——与
/// [`crate::projection::ProjectionRow`] 完全一样：信封的 `layer` 选定成员，
/// 因此客户端用它请求时所用的层级来解码主体。Rust 枚举的存在，
/// 只是为了让六个视图类型共享同一个字段，而无需 `serde_json::Value`。
///
/// 每个变体都装箱。六个视图的体量相差一个数量级（politics 携带十八个行向量，
/// stage 三个），若内联持有，会让每个响应都和大者一样大，且每次移动它都是一次该尺寸的
/// memcpy。`Box` 对 `serde` 与 `ts_rs` 都是透明的：其 JSON 以及生成的 TypeScript，
/// 与未装箱时相同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum LayerView {
    /// 一个 `politics` 主体（系统 28/29/30 的账本）。
    Politics(Box<PoliticsView>),
    /// 一个 `military` 主体（系统 31/32 的账本）。
    Military(Box<MilitaryView>),
    /// 一个 `exploration` 主体（系统 33/34 的账本）。
    Exploration(Box<ExplorationView>),
    /// 一个 `stage` 主体（系统 35/36 的账本）。
    Stage(Box<StageView>),
    /// 一个 `industry` 主体（系统 37 的账本）。
    Industry(Box<IndustryView>),
    /// 一个 `culture` 主体（系统 24 的账本）。
    Culture(Box<CultureView>),
}

impl LayerView {
    /// 该主体携带的覆盖判定。
    ///
    /// 每个视图都报告自身的覆盖情况，因此 [`WorldLayerViewDto::coverage`] 就是这个值的
    /// 重复：这样无论主体是什么，六个回答都在同一路径上回答“此读模型可信吗？”。
    #[must_use]
    pub fn coverage(&self) -> &Coverage {
        match self {
            LayerView::Politics(view) => &view.coverage,
            LayerView::Military(view) => &view.coverage,
            LayerView::Exploration(view) => &view.coverage,
            LayerView::Stage(view) => &view.coverage,
            LayerView::Industry(view) => &view.coverage,
            LayerView::Culture(view) => &view.coverage,
        }
    }

    /// 该主体是否属于 `kind`。
    ///
    /// 这是客户端对 `layer` 所做之事在 Rust 中的实现，使答案与主体
    /// 不会在“某个折叠产生了哪个层级”上产生分歧。
    #[must_use]
    pub const fn is_kind(&self, kind: LayerKind) -> bool {
        matches!(
            (self, kind),
            (LayerView::Politics(_), LayerKind::Politics)
                | (LayerView::Military(_), LayerKind::Military)
                | (LayerView::Exploration(_), LayerKind::Exploration)
                | (LayerView::Stage(_), LayerKind::Stage)
                | (LayerView::Industry(_), LayerKind::Industry)
                | (LayerView::Culture(_), LayerKind::Culture)
        )
    }
}

/// 某一层级在某一 tick 的读模型：即 `world_layer_view` 的答案。
///
/// 六个层级的信封完全相同；只有 [`WorldLayerViewDto::view`] 不同。
/// 这里没有任何内容是针对世界自身类型的快照：`WorldState`、账本与事件日志
/// 都留在世界线程上，真正跨到调用方的是这个 DTO。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorldLayerViewDto {
    /// 该主体所属的层级，与请求完全一致：`politics`、`military`、
    /// `exploration`、`stage`、`industry` 或 `culture`。
    pub layer: String,

    /// 读模型折叠自的世界，32 位小写十六进制。
    pub world_id: String,

    /// 折叠所运行的 tick，以十进制字符串（u64）表示。
    ///
    /// 用十进制字符串而非 JSON 数字：JS 的 `number` 在超过 2^53 时会丢失精度。
    pub tick: String,

    /// 折叠运行时事实日志为这层级各类别所持有的内容。
    ///
    /// 与主体自身的 `coverage` 字段是同一个值，被提升到此处，使客户端无需知道
    /// 收到的是 [`LayerView`] 的哪个成员就能问“此视图完整吗？”。五种状态及各自含义
    /// 参见 [`Coverage::verdict`]。
    pub coverage: Coverage,

    /// 该层级自身的读模型。
    pub view: LayerView,
}

/// 从打开世界的状态构建某一层级的答案。
///
/// tick 从 `state` 读取一次，同时用于折叠与 [`WorldLayerViewDto::tick`]，
/// 因此报告的 tick 与折叠所应用的窗口不会互相矛盾。`world_id` 是传入的，
/// 而不是从 `state` 反读出来：会话才是“哪个世界打开着”的权威
/// （这也是 `projection_query` 以页面的 `world_id` 作为答案的原因）。
#[must_use]
pub fn layer_view_dto(kind: LayerKind, world_id: WorldId, state: &WorldState) -> WorldLayerViewDto {
    let now = state.meta.tick;
    let view = kind.view(state, now);
    WorldLayerViewDto {
        layer: kind.as_str().to_string(),
        world_id: world_id.to_hex(),
        tick: now.to_string(),
        coverage: view.coverage().clone(),
        view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(byte: u8) -> WorldId {
        WorldId::from_bytes([byte; 16])
    }

    #[test]
    fn an_unknown_layer_is_invalid_argument_with_a_stable_reason() {
        // 错误码冻结在十个变体，因此可据以分支的是 reason 字符串；展示 "unknown layer" 的
        // UI 需要它，而消息会列出有效集合。
        let error = LayerKind::unknown_layer("politix", "corr-layer");
        assert_eq!(error.code, crate::ErrorCode::InvalidArgument);
        assert_eq!(error.correlation_id, "corr-layer");
        assert_eq!(
            error.details.expect("details")["reason"],
            REASON_UNKNOWN_LAYER
        );
        for name in LayerKind::NAMES {
            assert!(
                error.message.contains(name),
                "the message must list {name}: {}",
                error.message
            );
        }
        assert!(
            error.message.contains("politix"),
            "the message must echo what was sent: {}",
            error.message
        );
    }

    #[test]
    fn the_six_names_round_trip_and_nothing_else_parses() {
        for kind in LayerKind::ALL {
            assert_eq!(LayerKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(LayerKind::ALL.len(), LayerKind::NAMES.len());
        // 六个层级：JOB-0059 的五个折叠加上 culture；新增的层级必须追加，不能插入中间，
        // 否则客户端展示的列表与它能发送的列表会不一致。
        assert_eq!(
            LayerKind::NAMES,
            [
                "politics",
                "military",
                "exploration",
                "stage",
                "industry",
                "culture"
            ]
        );
        // 恰好六个，没有别名：`Politics` 与 `politics ` 都不是线上值。
        assert_eq!(LayerKind::parse("Politics"), None);
        assert_eq!(LayerKind::parse("politics "), None);
        assert_eq!(LayerKind::parse(""), None);
    }

    #[test]
    fn every_layer_answers_in_the_same_envelope_and_round_trips() {
        // 空世界足以验证信封：这里锁定的是形状（一个标签、一个 coverage、一个主体），
        // 以及每个主体都能解码回自己的变体，而不是解码回同级的另一个变体。
        let world_id = world(0x7A);
        let state = WorldState::default();

        for kind in LayerKind::ALL {
            let dto = layer_view_dto(kind, world_id, &state);
            assert_eq!(dto.layer, kind.as_str());
            assert_eq!(dto.world_id, world_id.to_hex());
            assert_eq!(dto.tick, state.meta.tick.to_string());
            assert!(dto.view.is_kind(kind), "the body must match the tag");
            assert_eq!(
                &dto.coverage,
                dto.view.coverage(),
                "the envelope repeats the body's coverage"
            );
            assert_eq!(
                dto.coverage.verdict(),
                "no_facts_written",
                "an empty log is the empty verdict, not an error"
            );

            let wire = serde_json::to_value(&dto).expect("the DTO serializes");
            assert_eq!(wire["layer"], serde_json::json!(kind.as_str()));
            assert_eq!(wire["tick"], serde_json::json!("0"));
            assert_eq!(wire["world_id"], serde_json::json!(world_id.to_hex()));
            assert!(
                wire["view"].is_object(),
                "the body is the bare view object, with no tag wrapper: {}",
                wire["view"]
            );
            assert!(
                wire["view"].get("coverage").is_some(),
                "the body keeps its own coverage field"
            );

            let back: WorldLayerViewDto =
                serde_json::from_value(wire).expect("the DTO round-trips");
            assert_eq!(back, dto);
        }
    }

    #[test]
    fn the_tick_is_a_decimal_string_on_the_wire() {
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(42);
        let dto = layer_view_dto(LayerKind::Stage, world(0x01), &state);
        assert_eq!(dto.tick, "42");
        let wire = serde_json::to_value(&dto).expect("serialize");
        assert_eq!(
            wire["tick"],
            serde_json::json!("42"),
            "a JSON number here would be a different wire shape"
        );
        assert!(
            wire["tick"].is_string(),
            "u64 ids and ticks travel as strings"
        );
    }
}
