//! 两份卡片文档（`card.json`、`world-card.json`）及其校验器。
//!
//! 二者都是普通 serde 结构体，其 *声明顺序即 JSON 顺序*：卡片文档只写一次，再逐字节读回，
//! 因此字段顺序是格式的一部分。派生的 `card_id` 由显式框定的字段列表
//! （`super::derive_card_id`）计算，绝不来自序列化后的文档，因此哈希一份文档与哈希一份
//! 文档的 id 不会因美化输出而出现分歧。
//!
//! 校验刻意分为两层：
//!
//! * [`CharacterCard::from_draft`] / [`WorldCard::from_state`] 校验调用方的 *草稿*，然后派生 id。
//! * [`CharacterCard::validate`] / [`WorldCard::validate`] 重新校验 *从磁盘读回的文档*，
//!   包括 id 与内容是否一致的检查。正是这一点让导入能够证明 `card.json` 未被手工改动，
//!   而不是盲目信任交给它的任何 JSON。

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, EntityKind, WorldId};
use world_sim::WorldState;

use super::{
    CARD_ID_LEN, CARD_SCHEMA_VERSION, CHARACTER_CARD_KIND, MAX_DESCRIPTION_BYTES,
    MAX_EPITHET_BYTES, MAX_NAME_BYTES, MAX_SUMMARY_BYTES, MAX_TAG_BYTES, MAX_TAGS,
    REASON_CARD_BEING_ID_INVALID, REASON_CARD_CONTROL_CHARACTER, REASON_CARD_CREATED_BY_INVALID,
    REASON_CARD_DESCRIPTION_TOO_LONG, REASON_CARD_DUPLICATE_TAG, REASON_CARD_EPITHET_TOO_LONG,
    REASON_CARD_ID_INVALID, REASON_CARD_ID_MISMATCH, REASON_CARD_NAME_EMPTY,
    REASON_CARD_NAME_TOO_LONG, REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
    REASON_CARD_SUMMARY_TOO_LONG, REASON_CARD_TAG_EMPTY, REASON_CARD_TAG_TOO_LONG,
    REASON_CARD_TOO_MANY_TAGS, REASON_CARD_WORLD_IDENTITY_INVALID, WORLD_CARD_KIND, derive_card_id,
    is_canonical_u32, is_canonical_u64, is_card_id, reason_error,
};
use crate::ApiError;

/// 人类编写的卡片所用的 `created_by` 值。
pub const CREATED_BY_MANUAL: &str = "manual";

/// AI 层提议的卡片所用的 `created_by` 值。
pub const CREATED_BY_AI: &str = "ai";

/// 所有可接受的 `created_by` 取值。
pub const CREATED_BY_VALUES: [&str; 2] = [CREATED_BY_MANUAL, CREATED_BY_AI];

/// 调用方交给 `create_character_card` 的内容。
///
/// 可选字段在传输层同样可选：调用方可以省略 `epithet`、`tags` 与 `being_id`，而
/// `created_by` 是必填的，因为它是来源声明而非默认值。穷举式的 `deny_unknown_fields`
/// 可防止拼错的键被静默丢弃。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardDraft {
    /// 显示名，最多 [`MAX_NAME_BYTES`] 字节，且不可为空。
    pub name: String,
    /// 可选短称号，最多 [`MAX_EPITHET_BYTES`] 字节。
    #[serde(default)]
    pub epithet: Option<String>,
    /// 散文式描述，最多 [`MAX_DESCRIPTION_BYTES`] 字节。允许换行与制表符。
    pub description: String,
    /// 最多 [`MAX_TAGS`] 个标签，每个最多 [`MAX_TAG_BYTES`] 字节，且不可重复。
    #[serde(default)]
    pub tags: Vec<String>,
    /// 可选地绑定到卡片创建所在世界中的一个 being。
    #[serde(default)]
    pub being_id: Option<String>,
    /// 卡片作者：[`CREATED_BY_MANUAL`] 或 [`CREATED_BY_AI`]。
    pub created_by: String,
}

/// 一张角色卡：即 `card.json` 文档。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCard {
    /// 写入的文档 schema 版本（当前为 `1`）。
    pub schema_version: u32,
    /// 由内容派生的身份；也是目录名后缀。
    pub card_id: String,
    /// 显示名。
    pub name: String,
    /// 可选短称号。
    pub epithet: Option<String>,
    /// 散文式描述。
    pub description: String,
    /// 标签，按作者书写顺序排列。
    pub tags: Vec<String>,
    /// 可选地绑定到卡片创建所在世界中的一个 being。
    pub being_id: Option<String>,
    /// 卡片作者：`manual` 或 `ai`。
    pub created_by: String,
}

impl CharacterCard {
    /// 校验草稿，并据其内容派生卡片 id。
    pub fn from_draft(draft: &CharacterCardDraft, correlation_id: &str) -> Result<Self, ApiError> {
        validate_character_fields(
            draft.name.as_str(),
            draft.epithet.as_deref(),
            draft.description.as_str(),
            &draft.tags,
            draft.being_id.as_deref(),
            draft.created_by.as_str(),
            correlation_id,
        )?;
        let card_id = character_card_id(
            draft.name.as_str(),
            draft.epithet.as_deref(),
            draft.description.as_str(),
            &draft.tags,
            draft.being_id.as_deref(),
            draft.created_by.as_str(),
        );
        Ok(Self {
            schema_version: CARD_SCHEMA_VERSION,
            card_id,
            name: draft.name.clone(),
            epithet: draft.epithet.clone(),
            description: draft.description.clone(),
            tags: draft.tags.clone(),
            being_id: draft.being_id.clone(),
            created_by: draft.created_by.clone(),
        })
    }

    /// 解析并完整重新校验从磁盘读回的 `card.json`。
    pub fn from_bytes(bytes: &[u8], correlation_id: &str) -> Result<Self, ApiError> {
        let card: Self = serde_json::from_slice(bytes).map_err(|error| {
            reason_error(
                super::REASON_CARD_DOCUMENT_INVALID,
                format!("card.json is not a character card: {error}"),
                correlation_id,
            )
        })?;
        card.validate(correlation_id)?;
        Ok(card)
    }

    /// 写入 `card.json` 的确切字节：美化后的 JSON，末尾带一个换行。
    pub fn to_bytes(&self, correlation_id: &str) -> Result<Vec<u8>, ApiError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| {
            ApiError::internal(
                format!("cannot serialise card.json: {error}"),
                correlation_id,
            )
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// 重新检查从磁盘读回的文档：schema 版本、字段规则与 id。
    ///
    /// 最后一项检查最有意思——它依据卡片自身字段重算 id，并拒绝 `card_id` 不匹配的文档，
    /// 因此手工编辑 `card.json` 无法把内容偷带过一个只比对摘要的导入。
    pub fn validate(&self, correlation_id: &str) -> Result<(), ApiError> {
        if self.schema_version != CARD_SCHEMA_VERSION {
            return Err(reason_error(
                REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
                format!(
                    "card.json declares schema_version {}; this build supports up to {CARD_SCHEMA_VERSION}",
                    self.schema_version
                ),
                correlation_id,
            ));
        }
        validate_character_fields(
            self.name.as_str(),
            self.epithet.as_deref(),
            self.description.as_str(),
            &self.tags,
            self.being_id.as_deref(),
            self.created_by.as_str(),
            correlation_id,
        )?;
        if !is_card_id(&self.card_id) {
            return Err(reason_error(
                REASON_CARD_ID_INVALID,
                format!(
                    "card_id {:?} is not a {CARD_ID_LEN}-character base32 identifier",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        let derived = character_card_id(
            self.name.as_str(),
            self.epithet.as_deref(),
            self.description.as_str(),
            &self.tags,
            self.being_id.as_deref(),
            self.created_by.as_str(),
        );
        if derived != self.card_id {
            return Err(reason_error(
                REASON_CARD_ID_MISMATCH,
                format!(
                    "card_id {} is not the digest of this card's content (expected {derived})",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        Ok(())
    }

    /// 本卡绑定的 being，前提是 `being_id` 是规范化的 being id。
    ///
    /// 校验已证明它可解析，因此在已校验的文档上，它不会与 [`Self::being_id`] 不一致。
    pub fn bound_being(&self) -> Option<EntityId> {
        self.being_id
            .as_deref()
            .and_then(|text| EntityId::from_base32(text).ok())
    }
}

/// 一张世界卡：即 `world-card.json` 文档。
///
/// 世界卡是一个世界被写下来的 *身份*：它是哪个世界、由什么种子生成、由哪个 generator 版本
/// 产出，以及人类可读的标题/摘要。它存在的目的是让日后找到的卡片能与它所声称描述的世界
/// 对比——把一张世界卡导入到另一个世界会被拒绝，而不是静默接受。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldCard {
    /// 写入的文档 schema 版本（当前为 `1`）。
    pub schema_version: u32,
    /// 由内容派生的身份；也是目录名（`world-card`）。
    pub card_id: String,
    /// 世界的显示名。
    pub name: String,
    /// 世界的人类可读摘要。
    pub summary: String,
    /// 本卡所描述的世界，32 位小写十六进制数字。
    pub world_id: String,
    /// 世界的根种子，以规范化十进制字符串表示（`u64`）。
    pub seed: String,
    /// 产出该世界的 generator 版本，以规范化十进制字符串表示。
    pub generator_version: String,
    /// 卡片作者：`manual` 或 `ai`。
    pub created_by: String,
}

impl WorldCard {
    /// 依据已提交的世界状态构建一张世界卡。
    ///
    /// `summary` 是调用方的散文；当它缺席时，卡片会得到一个由两个不可变事实（种子与
    /// generator 版本）构建的确定性摘要，因此摘要绝不依赖 tick、时钟或世界里已发生多少事。
    pub fn from_state(
        state: &WorldState,
        summary: Option<&str>,
        correlation_id: &str,
    ) -> Result<Self, ApiError> {
        let seed = state.meta.world_seed.to_string();
        let generator_version = state.meta.generator_version.to_string();
        let summary = match summary {
            Some(text) => text.to_owned(),
            None => default_world_summary(seed.as_str(), generator_version.as_str()),
        };
        let name = state.meta.name.clone();
        let world_id = state.meta.world_id.to_hex();
        validate_world_fields(
            name.as_str(),
            summary.as_str(),
            world_id.as_str(),
            seed.as_str(),
            generator_version.as_str(),
            CREATED_BY_MANUAL,
            correlation_id,
        )?;
        let card_id = world_card_id(
            name.as_str(),
            summary.as_str(),
            world_id.as_str(),
            seed.as_str(),
            generator_version.as_str(),
            CREATED_BY_MANUAL,
        );
        Ok(Self {
            schema_version: CARD_SCHEMA_VERSION,
            card_id,
            name,
            summary,
            world_id,
            seed,
            generator_version,
            created_by: CREATED_BY_MANUAL.to_owned(),
        })
    }

    /// 解析并完整重新校验从磁盘读回的 `world-card.json`。
    pub fn from_bytes(bytes: &[u8], correlation_id: &str) -> Result<Self, ApiError> {
        let card: Self = serde_json::from_slice(bytes).map_err(|error| {
            reason_error(
                super::REASON_CARD_DOCUMENT_INVALID,
                format!("world-card.json is not a world card: {error}"),
                correlation_id,
            )
        })?;
        card.validate(correlation_id)?;
        Ok(card)
    }

    /// 写入 `world-card.json` 的确切字节。
    pub fn to_bytes(&self, correlation_id: &str) -> Result<Vec<u8>, ApiError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| {
            ApiError::internal(
                format!("cannot serialise world-card.json: {error}"),
                correlation_id,
            )
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// 重新检查从磁盘读回的文档：schema 版本、字段规则与 id。
    pub fn validate(&self, correlation_id: &str) -> Result<(), ApiError> {
        if self.schema_version != CARD_SCHEMA_VERSION {
            return Err(reason_error(
                REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
                format!(
                    "world-card.json declares schema_version {}; this build supports up to {CARD_SCHEMA_VERSION}",
                    self.schema_version
                ),
                correlation_id,
            ));
        }
        validate_world_fields(
            self.name.as_str(),
            self.summary.as_str(),
            self.world_id.as_str(),
            self.seed.as_str(),
            self.generator_version.as_str(),
            self.created_by.as_str(),
            correlation_id,
        )?;
        if !is_card_id(&self.card_id) {
            return Err(reason_error(
                REASON_CARD_ID_INVALID,
                format!(
                    "card_id {:?} is not a {CARD_ID_LEN}-character base32 identifier",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        let derived = world_card_id(
            self.name.as_str(),
            self.summary.as_str(),
            self.world_id.as_str(),
            self.seed.as_str(),
            self.generator_version.as_str(),
            self.created_by.as_str(),
        );
        if derived != self.card_id {
            return Err(reason_error(
                REASON_CARD_ID_MISMATCH,
                format!(
                    "card_id {} is not the digest of this card's content (expected {derived})",
                    self.card_id
                ),
                correlation_id,
            ));
        }
        Ok(())
    }

    /// 本卡是否恰好描述 `state`：同一世界、同一种子、同一 generator 版本。
    ///
    /// 对比这三者才能让“不是同一个世界”变得可观测：种子或 generator 版本不一致，意味着
    /// 卡片与世界无法描述同一次运行，即便这些 id 是从别处复制来的。
    pub fn describes(&self, state: &WorldState) -> bool {
        self.world_id == state.meta.world_id.to_hex()
            && self.seed == state.meta.world_seed.to_string()
            && self.generator_version == state.meta.generator_version.to_string()
    }

    /// 记录本卡落败的机器可读对比，用于 `card-world-mismatch` 详情。
    pub fn mismatch_details(&self, state: &WorldState) -> serde_json::Value {
        serde_json::json!({
            "found": {
                "world_id": self.world_id,
                "seed": self.seed,
                "generator_version": self.generator_version,
            },
            "expected": {
                "world_id": state.meta.world_id.to_hex(),
                "seed": state.meta.world_seed.to_string(),
                "generator_version": state.meta.generator_version.to_string(),
            },
        })
    }
}

/// `create_character_card` / `get_character_card` / `import_character_card` /
/// `export_character_card` 产出的内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardReport {
    /// 写入或读取的 manifest schema 版本（当前为 `1`）。
    pub manifest_schema_version: u32,
    /// 写入或读取的卡片文档 schema 版本（当前为 `1`）。
    pub card_schema_version: u32,
    /// 产物的导出类型（`character-card`）。
    pub export_kind: String,
    /// 卡片所在的世界，32 位十六进制数字。
    pub world_id: String,
    /// 由内容派生的卡片 id。
    pub card_id: String,
    /// 本次调用涉及的卡片目录的绝对路径。
    pub directory: String,
    /// `manifest.json` 的 `content_hash`。
    pub content_hash: String,
    /// 本次调用是否写入了卡片（已存在相同卡片时为 false）。
    pub created: bool,
    /// 卡片是否指名了本世界中存在的 being。
    pub being_bound: bool,
    /// 冻结的警告词（[`super::CARD_WARNINGS`]）；绝非失败。
    pub warnings: Vec<String>,
    /// 产出本报告的 command 的 correlation id。
    pub correlation_id: String,
}

/// `get_character_card` 返回的内容：文档，外加描述其所在位置的报告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardView {
    /// 经校验的卡片文档，与存储内容完全一致。
    pub card: CharacterCard,
    /// 卡片所在位置，以及是否适用便携卡片警告。
    pub report: CharacterCardReport,
}

/// [`CharacterCardList`] 中的一行：一个 `character-<card_id>/` 目录的摘要。
///
/// 这是一个 *读视图*，而非文档：它在每次调用时从产物派生，绝不写入任何地方。它刻意不是
/// `Vec<CharacterCard>`，因为一个卡片目录可能还在、却无法通过校验——截断的 `card.json`、
/// 手工改过的 manifest、符号链接的目录。一个跳过此类条目的列表会让损坏的卡片在 UI 中与
/// 缺失的卡片无从区分，因此该行保留下来，并写明 `readable: false` 以及原因词。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardSummary {
    /// 卡片 id，取自目录名（`character-<card_id>`），32 个 base32 字符。
    pub card_id: String,
    /// 存储的产物是否通过校验、其文档是否解析成功。
    pub readable: bool,
    /// 显示名，与存储内容完全一致；当且仅当 `readable` 为 false 时为 `None`。
    #[serde(default)]
    pub name: Option<String>,
    /// 可选短称号，与存储内容完全一致。
    #[serde(default)]
    pub epithet: Option<String>,
    /// 存储的来源词（`manual` 或 `ai`），从不改写。
    #[serde(default)]
    pub created_by: Option<String>,
    /// 卡片是否指名了本世界中存在的 being（不可读时为 `false`）。
    pub being_bound: bool,
    /// 卡片为何读不出来。
    ///
    /// 卡片拒绝会在此携带其冻结的 [`super::CARD_REASONS`] 词；没有卡片原因的失败
    /// （例如以 `INTERNAL` 报告的 IO 错误）则携带其 [`crate::ErrorCode`] 的线上拼写，
    /// 因此该值始终属于两种封闭词表之一，绝不会冒出第三种。当且仅当 `readable` 为 true 时为 `None`。
    #[serde(default)]
    pub problem: Option<String>,
}

/// `list_character_cards` 返回的内容：一个世界的每个角色卡目录。
///
/// `cards` 按 `card_id` 升序排列（ASCII id 的字节序），因此对一个未变的世界目录调用两次，
/// 无论 `read_dir` 以何种顺序遍历，都会返回相同的序列。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCardList {
    /// 本列表取自的世界，32 位十六进制数字。
    pub world_id: String,
    /// 找到的角色卡目录数量，无论是否可读（`cards.len()`）。
    pub total: u64,
    /// 其中有多少读不出来（恰好这些条目的 `problem` 为 `Some`）。
    pub unreadable: u64,
    /// 各行，按卡片 id 排列。
    pub cards: Vec<CharacterCardSummary>,
    /// 产出本列表的 command 的 correlation id。
    pub correlation_id: String,
}

/// `export_world_card` / `import_world_card` 产出的内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldCardReport {
    /// 写入或读取的 manifest schema 版本（当前为 `1`）。
    pub manifest_schema_version: u32,
    /// 写入或读取的卡片文档 schema 版本（当前为 `1`）。
    pub card_schema_version: u32,
    /// 产物的导出类型（`world-card`）。
    pub export_kind: String,
    /// 本卡所描述的世界，32 位十六进制数字。
    pub world_id: String,
    /// 由内容派生的卡片 id。
    pub card_id: String,
    /// 世界的根种子，十进制字符串。
    pub seed: String,
    /// 产出该世界的 generator 版本，十进制字符串。
    pub generator_version: String,
    /// 本次调用涉及的 world-card 目录的绝对路径。
    pub directory: String,
    /// `manifest.json` 的 `content_hash`。
    pub content_hash: String,
    /// 本次调用是否写入了卡片（已存在相同卡片时为 false）。
    pub created: bool,
    /// 产出本报告的 command 的 correlation id。
    pub correlation_id: String,
}

/// 一张角色卡的 id，仅由其内容派生，别无其他来源。
fn character_card_id(
    name: &str,
    epithet: Option<&str>,
    description: &str,
    tags: &[String],
    being_id: Option<&str>,
    created_by: &str,
) -> String {
    let mut fields: Vec<String> = Vec::with_capacity(6 + tags.len() * 2);
    fields.push(name.to_owned());
    fields.push(epithet.unwrap_or_default().to_owned());
    fields.push(description.to_owned());
    fields.push(tags.len().to_string());
    for tag in tags {
        fields.push(tag.clone());
    }
    // 存在标志让“没有 being”与“id 为空字符串的 being”区分开来。
    fields.push(if being_id.is_some() { "1" } else { "0" }.to_owned());
    fields.push(being_id.unwrap_or_default().to_owned());
    fields.push(created_by.to_owned());
    derive_card_id(CHARACTER_CARD_KIND, &fields)
}

/// 一张世界卡的 id，仅由其内容派生，别无其他来源。
fn world_card_id(
    name: &str,
    summary: &str,
    world_id: &str,
    seed: &str,
    generator_version: &str,
    created_by: &str,
) -> String {
    let fields = vec![
        name.to_owned(),
        summary.to_owned(),
        world_id.to_owned(),
        seed.to_owned(),
        generator_version.to_owned(),
        created_by.to_owned(),
    ];
    derive_card_id(WORLD_CARD_KIND, &fields)
}

/// 世界卡的确定性默认摘要。
fn default_world_summary(seed: &str, generator_version: &str) -> String {
    format!("Generated from seed {seed} by generator version {generator_version}.")
}

/// 角色卡各字段必须满足的每一条规则。
fn validate_character_fields(
    name: &str,
    epithet: Option<&str>,
    description: &str,
    tags: &[String],
    being_id: Option<&str>,
    created_by: &str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    // 先检查空值再检查控制字符，这样纯空白名称会被报告为它本来的错误（“你没给名字”），
    // 而不是被当作字符层面的抱怨。
    if name.trim().is_empty() {
        return Err(reason_error(
            REASON_CARD_NAME_EMPTY,
            "name is empty or only whitespace",
            correlation_id,
        ));
    }
    reject_control("name", name, false, correlation_id)?;
    reject_over_long(
        "name",
        name,
        MAX_NAME_BYTES,
        REASON_CARD_NAME_TOO_LONG,
        correlation_id,
    )?;

    if let Some(text) = epithet {
        reject_control("epithet", text, false, correlation_id)?;
        reject_over_long(
            "epithet",
            text,
            MAX_EPITHET_BYTES,
            REASON_CARD_EPITHET_TOO_LONG,
            correlation_id,
        )?;
    }

    reject_control("description", description, true, correlation_id)?;
    reject_over_long(
        "description",
        description,
        MAX_DESCRIPTION_BYTES,
        REASON_CARD_DESCRIPTION_TOO_LONG,
        correlation_id,
    )?;

    if tags.len() > MAX_TAGS {
        return Err(reason_error(
            REASON_CARD_TOO_MANY_TAGS,
            format!("{} tags, more than the {MAX_TAGS}-tag limit", tags.len()),
            correlation_id,
        ));
    }
    for (index, tag) in tags.iter().enumerate() {
        let field = format!("tags[{index}]");
        reject_control(field.as_str(), tag, false, correlation_id)?;
        if tag.is_empty() {
            return Err(reason_error(
                REASON_CARD_TAG_EMPTY,
                format!("tags[{index}] is empty"),
                correlation_id,
            ));
        }
        reject_over_long(
            field.as_str(),
            tag,
            MAX_TAG_BYTES,
            REASON_CARD_TAG_TOO_LONG,
            correlation_id,
        )?;
        if tags[..index].contains(tag) {
            return Err(reason_error(
                REASON_CARD_DUPLICATE_TAG,
                format!("tags[{index}] repeats the tag {tag:?}"),
                correlation_id,
            ));
        }
    }

    if let Some(text) = being_id {
        let parsed = EntityId::from_base32(text)
            .ok()
            .filter(|id| id.kind() == EntityKind::Being);
        if parsed.is_none() {
            return Err(reason_error(
                REASON_CARD_BEING_ID_INVALID,
                format!("being_id {text:?} is not a 26-character being identifier"),
                correlation_id,
            ));
        }
    }

    if !CREATED_BY_VALUES.contains(&created_by) {
        return Err(reason_error(
            REASON_CARD_CREATED_BY_INVALID,
            format!("created_by {created_by:?} is not one of {CREATED_BY_VALUES:?}"),
            correlation_id,
        ));
    }
    Ok(())
}

/// 世界卡各字段必须满足的每一条规则。
fn validate_world_fields(
    name: &str,
    summary: &str,
    world_id: &str,
    seed: &str,
    generator_version: &str,
    created_by: &str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    if name.trim().is_empty() {
        return Err(reason_error(
            REASON_CARD_NAME_EMPTY,
            "name is empty or only whitespace",
            correlation_id,
        ));
    }
    reject_control("name", name, false, correlation_id)?;
    reject_over_long(
        "name",
        name,
        MAX_NAME_BYTES,
        REASON_CARD_NAME_TOO_LONG,
        correlation_id,
    )?;

    reject_control("summary", summary, true, correlation_id)?;
    reject_over_long(
        "summary",
        summary,
        MAX_SUMMARY_BYTES,
        REASON_CARD_SUMMARY_TOO_LONG,
        correlation_id,
    )?;

    if !CREATED_BY_VALUES.contains(&created_by) {
        return Err(reason_error(
            REASON_CARD_CREATED_BY_INVALID,
            format!("created_by {created_by:?} is not one of {CREATED_BY_VALUES:?}"),
            correlation_id,
        ));
    }

    match WorldId::from_hex(world_id) {
        Ok(parsed) if parsed.to_hex() == world_id => {}
        _ => {
            return Err(reason_error(
                REASON_CARD_WORLD_IDENTITY_INVALID,
                format!("world_id {world_id:?} is not a canonical 32-hex world identifier"),
                correlation_id,
            ));
        }
    }
    if !is_canonical_u64(seed) {
        return Err(reason_error(
            REASON_CARD_WORLD_IDENTITY_INVALID,
            format!("seed {seed:?} is not a canonical decimal u64"),
            correlation_id,
        ));
    }
    if !is_canonical_u32(generator_version) {
        return Err(reason_error(
            REASON_CARD_WORLD_IDENTITY_INVALID,
            format!("generator_version {generator_version:?} is not a canonical decimal u32"),
            correlation_id,
        ));
    }
    Ok(())
}

/// 拒绝 `text` 中的控制字符。
///
/// `layout_allowed` 在散文类字段（`description`、`summary`）中为 true，其中换行与制表符
/// 是普通文本；其余卡片字段都是单行，因此那里的任何控制字符都会让该值在后续显示它的 UI 中
/// 变得不可读。
fn reject_control(
    field: &str,
    text: &str,
    layout_allowed: bool,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let offender = text.chars().find(|character| {
        let layout = *character == '\n' || *character == '\t';
        character.is_control() && !(layout_allowed && layout)
    });
    match offender {
        Some(character) => Err(reason_error(
            REASON_CARD_CONTROL_CHARACTER,
            format!(
                "{field} contains the control character U+{:04X}",
                u32::from(character)
            ),
            correlation_id,
        )),
        None => Ok(()),
    }
}

/// 拒绝超过 `max` 的 UTF-8 字节长度，并使用该字段自身的原因词。
fn reject_over_long(
    field: &str,
    text: &str,
    max: usize,
    reason: &'static str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    if text.len() > max {
        return Err(reason_error(
            reason,
            format!(
                "{field} is {} bytes, more than the {max}-byte limit",
                text.len()
            ),
            correlation_id,
        ));
    }
    Ok(())
}
