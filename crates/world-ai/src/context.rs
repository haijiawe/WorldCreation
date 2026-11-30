//! 模型被允许看到的最小世界视图。
//!
//! # 本模块为何存在
//!
//! 模型对每个 being 只被问一个问题：*这个 being 现在想做什么？*
//! 回答它只需要少量事实，而不是整个世界。本模块是决定
//! 这些事实是哪些的唯一场所，于是「整个世界绝不发给模型」
//! 成为一个小组件的性质，而不是在每个调用点重复承诺的
//! 口号。
//!
//! # 边界
//!
//! * 这里没有任何东西读取状态：调用方（模拟宿主，经 `app-api`）
//!   填入一个 [`ContextView`]。本 crate 无法提及 `WorldState`，因为
//!   依赖规则禁止 `world-ai -> world-sim`。
//! * 这里没有任何东西阻塞在 future 上、开线程或触碰时钟。[`ContextView::to_request`]
//!   *描述*一个请求；执行它是 `app-api` 经 `model-client` 的职责。
//! * 只暴露名字、计数器与逻辑 tick。实体的内部
//!   标识留在进程内部：一个叫不出实体名字的模型，不会被要求
//!   对一个它从未见过的实体采取行动。
//!
//! # 两个指纹，两种职责
//!
//! [`ContextBeingView::fingerprint`] 哈希的是**模型看到的摘要**。它是一次
//! 诊断：只改个名字就会让它变化，因此它无法回答「这还是同一个
//! 物理对象吗？」。
//!
//! 因此信封里的 `context_hash` 从不来自它，而是来自
//! [`ContextView::subject_state_hash`]：对象物理记录的因果
//! 指纹，由模拟计算（其 `subject_fingerprint`）并由调用方
//! 传入。模拟在 proposal 落地时重算该指纹，
//! 字节不一致就以「过期」为由拒绝该 proposal，因此
//! 从本 crate 自身视图派生的值永远不可能被接受。本 crate
//! 设计上对状态无感知，也不得凭空发明一个。

use std::collections::BTreeMap;

use model_client::{ChatMessage, ChatRole, ModelRequest, Sampling};
use serde::Serialize;
use world_domain::{BeingIntent, EntityId, PROPOSAL_KIND_BEING_ACTION, Tick, WorldId};

/// 一次 proposal 应答所能生成的 token 数硬上限。
///
/// 一个 proposal 就是带单个字段的单个 JSON 对象，因此需要超过这个数的应答
/// 就不是在回答该问题。刻意保持很小：该应答只被解析并丢弃，
/// 从不展示给玩家。
pub const PROPOSAL_MAX_TOKENS: u32 = 64;

/// 关于一个 being、模型被允许看到的事实。
///
/// 字段顺序就是 [`Self::fingerprint`] 的哈希输入：只允许追加。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextBeingView {
    /// 本上下文所描述的 being。
    ///
    /// 绝不渲染进 prompt；它在这里是为了让调用方给自己的
    /// 记账打键，并让指纹能识别该对象。
    pub being_id: EntityId,
    /// 该 being 的显示名，即世界展示给玩家的样子。
    pub name: String,
    /// 该 being 所处地点的显示名。
    pub location_name: String,
    /// 饥饿度，单位为基点（`0` = 吃饱，`10_000` = 濒临饿死）。
    pub hunger_bp: i32,
    /// 精力，单位为基点（`0` = 精疲力竭，`10_000` = 饱满）。
    pub energy_bp: i32,
    /// 该 being 是否活着。死掉的 being 根本不会收到请求；这个字段
    /// 的存在，是为了让过期的上下文不会被误当成活着的。
    pub alive: bool,
    /// 当地时刻，`0..=23`。
    pub hour: u8,
    /// 一年中的第几天，`1..=366`。
    pub day_of_year: u16,
    /// 同一地点还有多少个 being，饱和计数。
    pub nearby_beings: u8,
}

impl ContextBeingView {
    /// 恰好是展示给模型的、关于该对象的摘要的哈希。
    ///
    /// `blake3(postcard(self))`，是对*决策所依据的输入*的一次诊断：
    /// 改个名字或邻居数一变，它就变。它**不是**存进
    /// `ProposalEnvelope::context_hash` 的那个值，也绝不能被当作那个值使用：
    /// 那个值是 [`ContextView::subject_state_hash`]，即模拟对该对象物理
    /// 记录的因果指纹。模拟在 proposal 落地时会重算它
    /// 自己的指纹，并把其它一切当作过期拒绝；
    /// 见模块文档。
    ///
    /// 两个视图只要在显示名、地点名、饥饿度、
    /// 精力、生死、时刻、日期或邻居数上不同，哈希就不同。[`ContextView`] 周边的一切
    /// —— 它的合法意图、它的 revision 或
    /// 它的世界 —— 都不在这个哈希里：这是*对象*的摘要，不是
    /// prompt 的摘要。
    #[must_use]
    pub fn fingerprint(&self) -> [u8; 32] {
        let bytes =
            postcard::to_allocvec(self).expect("a context being view is always postcard-encodable");
        *blake3::hash(&bytes).as_bytes()
    }
}

/// 用作哈希输入的 [`ContextView`] 序列化形式。
///
/// `BeingIntent` 是一个没有 `serde` 实现的 `world-domain` 封闭枚举
/// （那个 crate 刻意不为它携带除冻结载荷之外的任何序列化器）。
/// 这个镜像类型让哈希保持稳定且显式：世界、tick、revision、对象
/// 摘要，然后是合法意图，**按调用方给出的顺序**，因为
/// 该顺序是模型所看到的 prompt 的一部分。
#[derive(Serialize)]
struct ContextViewWire<'a> {
    world_id: WorldId,
    tick: Tick,
    revision: u64,
    subject: &'a ContextBeingView,
    legal_intents: Vec<u8>,
}

/// 一次模型请求所依据的全部内容。
///
/// 由调用方构造；由 [`Self::to_request`] 消耗，回退
/// 决策则另由 [`crate::fallback`] 消耗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextView {
    /// 该请求所涉及的世界。
    pub world_id: WorldId,
    /// 该上下文的快照逻辑 tick。
    pub tick: Tick,
    /// 该快照来自的世界 revision，用于日志与关联。
    pub revision: u64,
    /// 该对象物理记录的因果指纹，由模拟计算
    /// （其 `subject_fingerprint`）并由调用方传入。
    ///
    /// 本 crate 绝不得从自己的视图派生它，因为模拟会在
    /// 落地时重算它，并在字节不一致时拒绝该 proposal。
    /// 因此视图派生的哈希永远不可能被接受。
    pub subject_state_hash: [u8; 32],
    /// 对象 being 的摘要。
    pub subject: ContextBeingView,
    /// 本 tick 模型唯一可以用来作答的那些意图。
    ///
    /// 契约把它留给调用方，以便后续版本可以按状态收窄该
    /// 集合（例如：睡着的 being 不得 `move`），而无需
    /// 改动本 crate。命名了该列表之外意图的应答会被
    /// 拒绝，绝不被强转。
    pub legal_intents: Vec<BeingIntent>,
}

impl ContextView {
    /// 整个视图的哈希，包含合法意图列表。
    ///
    /// `blake3(postcard(mirror(self)))`。用于把一次 prompt 与其审计
    /// 日志关联起来。[`Self::subject_state_hash`] 被刻意不混入其中：它不是
    /// prompt 的一部分。proposal 信封携带的是那个字段，因为它是
    /// 模拟的因果指纹；两者为何不是同一个值，见模块文档。
    #[must_use]
    pub fn context_hash(&self) -> [u8; 32] {
        let wire = ContextViewWire {
            world_id: self.world_id,
            tick: self.tick,
            revision: self.revision,
            subject: &self.subject,
            legal_intents: self
                .legal_intents
                .iter()
                .map(|intent| intent.code())
                .collect(),
        };
        let bytes =
            postcard::to_allocvec(&wire).expect("a context view is always postcard-encodable");
        *blake3::hash(&bytes).as_bytes()
    }

    /// `intent` 是否属于此处的模型被允许作答的集合。
    #[must_use]
    pub fn allows_intent(&self, intent: BeingIntent) -> bool {
        self.legal_intents.contains(&intent)
    }

    /// 允许的意图，以它们的传输拼写、按调用方给出的顺序、且不含
    /// 重复地给出。
    ///
    /// 这就是进入 prompt 的内容，因此模型被告知它可以从中选择的
    /// 确切封闭集合，而不必去猜。
    #[must_use]
    pub fn allowed_intent_names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = Vec::with_capacity(self.legal_intents.len());
        for intent in &self.legal_intents {
            let name = intent.as_str();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// 要发送的对话：一条固定指令，一段状态描述。
    ///
    /// 确定性：同一个视图总是产生逐字节相同的 prompt。字符串
    /// 字段经过 JSON 转义，因此含引号的名字无法逃逸进
    /// 指令文本。
    #[must_use]
    pub fn to_messages(&self) -> Vec<ChatMessage> {
        vec![
            ChatMessage {
                role: ChatRole::System,
                content: self.system_prompt(),
            },
            ChatMessage {
                role: ChatRole::User,
                content: self.user_prompt(),
            },
        ]
    }

    /// 该视图的推理请求。
    ///
    /// `request_id` 是调用方的关联键，由后端原样回显，
    /// 正是它让 [`crate::proposal`] 能把一条应答归到某个计划上。
    /// 不设置结构化输出字段：第二个受支持的后端无法
    /// 遵守响应格式，因此应答是在事后校验，而不是在
    /// 解码时施加约束。
    #[must_use]
    pub fn to_request(
        &self,
        request_id: &str,
        model: &str,
        timeout_ms: u64,
        priority: u8,
    ) -> ModelRequest {
        let mut metadata = BTreeMap::new();
        metadata.insert("world_id".to_owned(), self.world_id.to_hex());
        metadata.insert("tick".to_owned(), self.tick.get().to_string());
        metadata.insert("subject_id".to_owned(), self.subject.being_id.to_base32());
        metadata.insert(
            "context_hash".to_owned(),
            blake3::Hash::from(self.context_hash()).to_hex().to_string(),
        );
        metadata.insert(
            "proposal_kind".to_owned(),
            PROPOSAL_KIND_BEING_ACTION.to_owned(),
        );

        ModelRequest {
            request_id: request_id.to_owned(),
            model: model.to_owned(),
            messages: self.to_messages(),
            sampling: Sampling::greedy(PROPOSAL_MAX_TOKENS),
            json_schema: None,
            timeout_ms,
            priority,
            metadata,
        }
    }

    /// 固定指令，包含确切的合法意图拼写。
    fn system_prompt(&self) -> String {
        let names = self.allowed_intent_names();
        let allowed = if names.is_empty() {
            "none (no action is currently allowed)".to_owned()
        } else {
            names.join(", ")
        };
        format!(
            "You are the mind of a being in a simulated world. Decide what the being tries to do \
             this tick.\n\
             Reply with exactly one JSON object and nothing else: {{\"intent\": \"<intent>\"}}.\n\
             Allowed intents, spelled exactly: {allowed}.\n\
             Do not add other fields, explanations, code fences or trailing text."
        )
    }

    /// 状态描述。不含任何实体内部标识。
    fn user_prompt(&self) -> String {
        let state = serde_json::json!({
            "tick": self.tick.get(),
            "hour": self.subject.hour,
            "day_of_year": self.subject.day_of_year,
            "nearby_beings": self.subject.nearby_beings,
            "allowed_intents": self.allowed_intent_names(),
            "being": {
                "name": self.subject.name,
                "location": self.subject.location_name,
                "hunger_bp": self.subject.hunger_bp,
                "energy_bp": self.subject.energy_bp,
                "alive": self.subject.alive,
            },
        });
        format!(
            "The world around the being right now:\n{state}\n\
             Answer with one JSON object holding a single \"intent\" field."
        )
    }
}
