//! 角色卡与世界卡（CAP-079）：可移植、自描述的旁挂产物。
//!
//! 卡片**不是**世界状态。它位于世界旁边的
//! `<data_dir>/worlds/<world_id>/cards/` 目录下，从不进入 [`world_sim::WorldState`]，因此
//! 无法改变 `state_hash` 或 [`crate::SCHEMA_VERSION`]。卡片与世界导出
//! （[`crate::export`]）共享的是*产物形态*：一个目录内含一份 pretty-JSON
//! 文档，外加一个按摘要绑定该文档的 `manifest.json`，清单里没有墙钟时间，
//! 也没有任何 tick。因此创建或导出同一张卡片两次
//! 会写出完全相同的字节，这正是往返测试所锁定的性质。
//!
//! # 布局
//!
//! ```text
//! worlds/<world_id>/cards/
//!   character-<card_id>/
//!     card.json
//!     manifest.json
//!   world-card/
//!     world-card.json
//!     manifest.json
//! ```
//!
//! `create_character_card` 与 `import_character_card` 写出上面的规范目录；
//! `export_character_card` 把同样的两个文件复制到调用方选定的目录（或
//! 在未给目标时重新校验规范目录），因此布局原样传递。
//! `export_world_card` 与 `import_world_card` 对世界卡做同样的事。
//!
//! # 身份即内容
//!
//! 角色卡的 `card_id` 是 `base32(sha256("wccard/1", framed fields)[..20])`——32 个
//! base32 字符，是合法的目录名，只由卡片自身的内容推导而来，别无其他。
//! 其中没有计数器、没有时钟、也没有随机性：两份相同的草稿就是同一张卡，
//! 导入方可通过重算摘要来证明 `card.json` 未被手工编辑。
//!
//! # 拒绝情形
//!
//! 每次拒绝都是 `INVALID_ARGUMENT`，并在 `details.reason` 中携带一个冻结的 [`CARD_REASONS`] 词：
//! 其中五个词（`too-large`、`path-escape`、`symlink`、`case-collision`、
//! `not-a-directory`）字面上就是 [`paths::RejectReason::as_str`] 的取值——直接复用
//! CAP-093 的路径安全词汇，绝不另造拼写。另有两个（`world-not-found`、
//! `being-not-found`）是命途表导出已在用的词，还有两个
//! （[`WARNING_FROM_ANOTHER_WORLD`]、[`WARNING_BEING_NOT_IN_WORLD`]）是*警告*：它们
//! 出现在报告的 `warnings[]` 中，从不让导入失败，因为卡片是可移植数据，
//! 若因一个过时的引用就拒绝它，导入便毫无用处。

mod artifact;
mod ops;
mod schema;

#[cfg(test)]
mod tests;

pub use ops::{
    create_character_card, export_character_card, export_world_card, get_character_card,
    import_character_card, import_world_card, list_character_cards,
};
pub use schema::{
    CREATED_BY_AI, CREATED_BY_MANUAL, CREATED_BY_VALUES, CharacterCard, CharacterCardDraft,
    CharacterCardList, CharacterCardReport, CharacterCardSummary, CharacterCardView, WorldCard,
    WorldCardReport,
};

use serde_json::json;

use crate::ApiError;

use super::paths;

/// 卡片文档的 schema 版本（`card.json` / `world-card.json`）。
pub const CARD_SCHEMA_VERSION: u32 = 1;

/// 卡片 `manifest.json` 的 schema 版本，与文档版本分别跟踪。
pub const CARD_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// 写入角色卡清单的 `export_kind`。
pub const CHARACTER_CARD_KIND: &str = "character-card";

/// 写入世界卡清单的 `export_kind`。
pub const WORLD_CARD_KIND: &str = "world-card";

/// 角色卡的有效载荷文件。
pub const CARD_FILE: &str = "card.json";

/// 世界卡的有效载荷文件。
pub const WORLD_CARD_FILE: &str = "world-card.json";

/// 世界根目录下存放所有卡片的目录。
pub const CARDS_DIR: &str = "cards";

/// 角色卡的目录名前缀：`character-<card_id>`。
pub const CHARACTER_CARD_DIR_PREFIX: &str = "character-";

/// 一个世界所能拥有的那一张世界卡的目录名。
pub const WORLD_CARD_DIR: &str = "world-card";

/// 派生 card id 的字节数（160 位，恰好 32 个 base32 字符）。
pub const CARD_ID_BYTES: usize = 20;

/// card id 规范拼写的文本长度。
pub const CARD_ID_LEN: usize = 32;

/// 卡片名称的最大长度，以 UTF-8 字节计。
pub const MAX_NAME_BYTES: usize = 128;

/// 卡片称号的最大长度，以 UTF-8 字节计。
pub const MAX_EPITHET_BYTES: usize = 128;

/// 角色卡描述的最大长度，以 UTF-8 字节计。
pub const MAX_DESCRIPTION_BYTES: usize = 4096;

/// 世界卡摘要的最大长度，以 UTF-8 字节计。
pub const MAX_SUMMARY_BYTES: usize = 4096;

/// 角色卡标签的最大数量。
pub const MAX_TAGS: usize = 16;

/// 单个标签的最大长度，以 UTF-8 字节计。
pub const MAX_TAG_BYTES: usize = 32;

/// 卡片名称为空（或只有空白字符）。
pub const REASON_CARD_NAME_EMPTY: &str = "card-name-empty";
/// 卡片名称长度超过 [`MAX_NAME_BYTES`]。
pub const REASON_CARD_NAME_TOO_LONG: &str = "card-name-too-long";
/// 卡片称号长度超过 [`MAX_EPITHET_BYTES`]。
pub const REASON_CARD_EPITHET_TOO_LONG: &str = "card-epithet-too-long";
/// 角色卡描述长度超过 [`MAX_DESCRIPTION_BYTES`]。
pub const REASON_CARD_DESCRIPTION_TOO_LONG: &str = "card-description-too-long";
/// 世界卡摘要长度超过 [`MAX_SUMMARY_BYTES`]。
pub const REASON_CARD_SUMMARY_TOO_LONG: &str = "card-summary-too-long";
/// 角色卡携带的标签数量超过 [`MAX_TAGS`]。
pub const REASON_CARD_TOO_MANY_TAGS: &str = "card-too-many-tags";
/// 某个标签为空。
pub const REASON_CARD_TAG_EMPTY: &str = "card-tag-empty";
/// 某个标签长度超过 [`MAX_TAG_BYTES`]。
pub const REASON_CARD_TAG_TOO_LONG: &str = "card-tag-too-long";
/// 同一张卡片上出现重复标签。
pub const REASON_CARD_DUPLICATE_TAG: &str = "card-duplicate-tag";
/// 某字段包含控制字符（在允许散文的字段里出现的版式字符）。
pub const REASON_CARD_CONTROL_CHARACTER: &str = "card-control-character";
/// `created_by` 不是 `manual`/`ai` 之一。
pub const REASON_CARD_CREATED_BY_INVALID: &str = "card-created-by-invalid";
/// `being_id` 不是规范的 26 字符 being 标识符。
pub const REASON_CARD_BEING_ID_INVALID: &str = "card-being-id-invalid";
/// `card_id` 不是规范的 32 字符 base32 拼写。
pub const REASON_CARD_ID_INVALID: &str = "card-id-invalid";
/// `card_id` 不是卡片自身内容的摘要。
pub const REASON_CARD_ID_MISMATCH: &str = "card-id-mismatch";
/// 文档的 `schema_version` 比本构建实现的版本更新。
pub const REASON_CARD_SCHEMA_VERSION_UNSUPPORTED: &str = "card-schema-version-unsupported";
/// 文档不是其自称形态的可解析 JSON。
pub const REASON_CARD_DOCUMENT_INVALID: &str = "card-document-invalid";
/// `manifest.json` 缺少某字段、含未知字段，或持有非规范值。
pub const REASON_CARD_MANIFEST_INVALID: &str = "card-manifest-invalid";
/// 清单的 `content_hash` 未绑定其自身的 `files[]`。
pub const REASON_CARD_CONTENT_HASH_MISMATCH: &str = "card-content-hash-mismatch";
/// 某个有效载荷文件的字节或摘要与清单不符。
pub const REASON_CARD_FILE_DIGEST_MISMATCH: &str = "card-file-digest-mismatch";
/// 产物持有的文件与清单描述不一致，或并非其必须包含的那些。
pub const REASON_CARD_FILE_SET_MISMATCH: &str = "card-file-set-mismatch";
/// 某个世界身份字段（`world_id`、`seed`、`generator_version`）不规范。
pub const REASON_CARD_WORLD_IDENTITY_INVALID: &str = "card-world-identity-invalid";
/// 卡片描述的世界与其被比对的世界不同。
pub const REASON_CARD_WORLD_MISMATCH: &str = "card-world-mismatch";
/// 卡片目标无法写入，或已持有另一张不同的卡片。
pub const REASON_CARD_DESTINATION_NOT_WRITABLE: &str = "card-destination-not-writable";
/// 卡片目录不存在。
pub const REASON_CARD_NOT_FOUND: &str = "card-not-found";
/// 该 world id 未指向任何世界目录（与世界/命途导出共用的词）。
pub const REASON_WORLD_NOT_FOUND: &str = "world-not-found";
/// 引用的 being 在世界中不存在（与命途导出共用的词）。
pub const REASON_BEING_NOT_FOUND: &str = "being-not-found";
/// 产物中的某个路径位于产物根之外（CAP-093 词）。
///
/// 下面五个路径词是逐字写出，而非取自
/// [`paths::RejectReason::as_str`]，因为该函数不是 `const`；`tests.rs` 中的一个测试
/// 断言每个字面量仍等于 CAP-093 的拼写，从而两套词汇不会漂移。
pub const REASON_PATH_ESCAPE: &str = "path-escape";
/// 产物中的某个路径经过链接（CAP-093 词）。
pub const REASON_SYMLINK: &str = "symlink";
/// 产物中的两个路径仅大小写不同（CAP-093 词）。
pub const REASON_CASE_COLLISION: &str = "case-collision";
/// 产物中的某个文件超出字节预算（CAP-093 词）。
pub const REASON_TOO_LARGE: &str = "too-large";
/// 产物中的某个路径存在但不是目录（CAP-093 词）。
pub const REASON_NOT_A_DIRECTORY: &str = "not-a-directory";

/// 卡片操作被拒绝的原因：封闭集合。
///
/// 每个字符串都出现在 `ApiError.details.reason` 中，而且每一个都可达——
/// `tests::every_card_reason_is_reachable` 为每个词驱动一次拒绝，并将观测到的
/// 集合与本数组比对，因此某个不再被产出的词（或新分支新造的词）
/// 都会让测试套件失败。
pub const CARD_REASONS: [&str; 31] = [
    REASON_WORLD_NOT_FOUND,
    REASON_BEING_NOT_FOUND,
    REASON_CARD_NOT_FOUND,
    REASON_CARD_NAME_EMPTY,
    REASON_CARD_NAME_TOO_LONG,
    REASON_CARD_EPITHET_TOO_LONG,
    REASON_CARD_DESCRIPTION_TOO_LONG,
    REASON_CARD_SUMMARY_TOO_LONG,
    REASON_CARD_TOO_MANY_TAGS,
    REASON_CARD_TAG_EMPTY,
    REASON_CARD_TAG_TOO_LONG,
    REASON_CARD_DUPLICATE_TAG,
    REASON_CARD_CONTROL_CHARACTER,
    REASON_CARD_CREATED_BY_INVALID,
    REASON_CARD_BEING_ID_INVALID,
    REASON_CARD_ID_INVALID,
    REASON_CARD_ID_MISMATCH,
    REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
    REASON_CARD_DOCUMENT_INVALID,
    REASON_CARD_MANIFEST_INVALID,
    REASON_CARD_CONTENT_HASH_MISMATCH,
    REASON_CARD_FILE_DIGEST_MISMATCH,
    REASON_CARD_FILE_SET_MISMATCH,
    REASON_CARD_WORLD_IDENTITY_INVALID,
    REASON_CARD_WORLD_MISMATCH,
    REASON_CARD_DESTINATION_NOT_WRITABLE,
    REASON_PATH_ESCAPE,
    REASON_SYMLINK,
    REASON_CASE_COLLISION,
    REASON_TOO_LARGE,
    REASON_NOT_A_DIRECTORY,
];

/// 卡片清单记录的世界与其被导入的世界不同。
pub const WARNING_FROM_ANOTHER_WORLD: &str = "card-from-another-world";

/// 卡片指明的 being 在目标世界中不存在。
pub const WARNING_BEING_NOT_IN_WORLD: &str = "being-not-in-world";

/// 卡片报告可能携带的所有警告。
pub const CARD_WARNINGS: [&str; 2] = [WARNING_FROM_ANOTHER_WORLD, WARNING_BEING_NOT_IN_WORLD];

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// 构造一个在 `details.reason` 中带冻结原因码的拒绝。
///
/// `debug_assert` 在开发期维持封闭集的诚实：若新的拒绝路径
/// 忘记把它的词加入 [`CARD_REASONS`]，每次 debug 测试运行都会触发断言。
pub(crate) fn reason_error(
    reason: &'static str,
    message: impl Into<String>,
    correlation_id: &str,
) -> ApiError {
    debug_assert!(
        CARD_REASONS.contains(&reason),
        "reason {reason:?} is not in the frozen card set"
    );
    ApiError::invalid_argument(message, correlation_id).with_details(json!({ "reason": reason }))
}

/// 构造一个带冻结原因码以及额外机器可读详情的拒绝。
pub(crate) fn reason_error_with(
    reason: &'static str,
    message: impl Into<String>,
    details: serde_json::Value,
    correlation_id: &str,
) -> ApiError {
    debug_assert!(
        CARD_REASONS.contains(&reason),
        "reason {reason:?} is not in the frozen card set"
    );
    let mut details = details;
    if let Some(object) = details.as_object_mut() {
        object.insert("reason".to_owned(), json!(reason));
    }
    ApiError::invalid_argument(message, correlation_id).with_details(details)
}

/// 将路径安全检查失败映射到卡片的错误形态上。
pub(crate) fn audit_error(audit: paths::Audit, correlation_id: &str) -> ApiError {
    super::audit_error(audit, "card artifact", correlation_id)
}

/// 从域标签和卡片的框架化内容推导出 card id。
///
/// 每个部分按 `"<byte length>:<bytes>\n"` 进行框架化，因此不会有两条不同的字段序列框架化为
/// 同一段文本（`["a", "bc"]` 与 `["a, bc"]` 两个序列仍然不同，尽管 `String`
/// 的拼接无法区分它们）。域标签最先被框架化，因此一张角色卡
/// 与一张内容相同的世界卡绝不会碰撞。
pub(crate) fn derive_card_id(domain: &str, fields: &[String]) -> String {
    let mut framed = String::new();
    frame(&mut framed, domain);
    for field in fields {
        frame(&mut framed, field);
    }

    let mut hasher = super::hash::Sha256::new();
    hasher.update(framed.as_bytes());
    let digest = hasher.finish();
    base32_upper(&digest[..CARD_ID_BYTES])
}

fn frame(out: &mut String, part: &str) {
    out.push_str(&part.len().to_string());
    out.push(':');
    out.push_str(part);
    out.push('\n');
}

/// 把字节编码为大写、无填充的 RFC 4648 base32——与域中用于
/// 实体 id 的字母表相同，因此 card id 与实体 id 看起来是同一类名字。
fn base32_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u64 = 0;
    let mut bits: u32 = 0;
    for byte in bytes {
        buffer = (buffer << 8) | u64::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(BASE32_ALPHABET[((buffer >> bits) & 0x1f) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(BASE32_ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

/// 判断 `text` 是否为 card id 的规范拼写。
///
/// 即使 base32 解析会接受小写，也一律拒绝：card id 是目录名，
/// 同一个 id 的两种拼写绝不能在大小写不敏感的
/// 文件系统上指向两个目录。
pub(crate) fn is_card_id(text: &str) -> bool {
    text.len() == CARD_ID_LEN && text.bytes().all(|byte| BASE32_ALPHABET.contains(&byte))
}

/// 判断 `text` 是否恰好是 `width` 个小写十六进制数字。
pub(crate) fn is_lower_hex(text: &str, width: usize) -> bool {
    text.len() == width
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// 判断 `text` 是否为 `u64` 的规范十进制表示（无符号、无前导零）。
pub(crate) fn is_canonical_u64(text: &str) -> bool {
    text.parse::<u64>()
        .is_ok_and(|value| value.to_string() == text)
}

/// 判断 `text` 是否为 `u32` 的规范十进制表示。
pub(crate) fn is_canonical_u32(text: &str) -> bool {
    text.parse::<u32>()
        .is_ok_and(|value| value.to_string() == text)
}
