//! 宿主 IPC 层对外暴露的卡片操作。
//!
//! 共有七个函数，每个对应一条命令：创建角色卡、读回一张、列出某个世界持有的卡片、
//! 将一张导出到调用方指定的目录、从这样的目录导入一张、写入世界卡、导入世界卡。
//! 它们都以与命盘导出相同的方式加载已提交的世界状态，并且都通过 [`super::artifact`]
//! 写入，因此每次写入之后都会跟一次读回，以证明它刚刚写入的产物可以通过校验。
//!
//! 有两点语义值得明说，因为它们是选择，而非显而易见的结果：
//!
//! * **角色卡是可移植的。** 允许导入一张在别的世界创建的卡片，并以警告
//!   [`super::WARNING_FROM_ANOTHER_WORLD`] 报告；也允许导入一张其绑定的 being 在目标世界中
//!   不存在的卡片，并以 [`super::WARNING_BEING_NOT_IN_WORLD`] 报告。角色卡是创作数据，
//!   因此在世界之间移动它不应是硬错误——但会告知调用方，`being_bound` 会说明绑定是否仍能解析。
//! * **世界卡是身份。** 如果导入的世界卡的 `world_id`、`seed` 或 `generator_version`
//!   与目标世界不一致，则会被*拒绝*，错误为 `card-world-mismatch`。接受它就等于允许
//!   一个世界的身份卡去描述另一个世界，而这正是这张卡存在的意义所在——抓住这种失败。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use world_domain::WorldId;
use world_sim::WorldState;

use super::artifact::{self, CardArtifact, CardManifest};
use super::schema::{
    CharacterCard, CharacterCardDraft, CharacterCardList, CharacterCardReport,
    CharacterCardSummary, CharacterCardView, WorldCard, WorldCardReport,
};
use super::{
    CARD_FILE, CARD_REASONS, CARDS_DIR, CHARACTER_CARD_DIR_PREFIX, CHARACTER_CARD_KIND,
    REASON_BEING_NOT_FOUND, REASON_CARD_ID_INVALID, REASON_CARD_ID_MISMATCH, REASON_CARD_NOT_FOUND,
    REASON_CARD_WORLD_MISMATCH, REASON_NOT_A_DIRECTORY, REASON_WORLD_NOT_FOUND,
    WARNING_BEING_NOT_IN_WORLD, WARNING_FROM_ANOTHER_WORLD, WORLD_CARD_DIR, WORLD_CARD_FILE,
    WORLD_CARD_KIND, is_card_id, reason_error, reason_error_with,
};
use crate::{ApiError, ErrorCode, catalog};

/// 在 `worlds/<world_id>/cards/character-<card_id>/` 中创建一张角色卡。
///
/// 卡片 id 由草稿内容派生，因此重复创建同一张卡是幂等的：第二次调用会发现完全相同的产物，
/// 并报告 `created: false`，而不是写入一个新目录。若草稿指定的 being 是世界上并不存在的，
/// 则会被拒绝（`being-not-found`），而不是被静默存成一张未绑定的卡——解绑本就是
/// `being_id: None` 的用途。
pub fn create_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    draft: &CharacterCardDraft,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let card = CharacterCard::from_draft(draft, correlation_id)?;
    if let Some(being_id) = card.bound_being()
        && !state.society.beings.contains_key(&being_id)
    {
        return Err(reason_error(
            REASON_BEING_NOT_FOUND,
            format!(
                "world {} holds no being {}",
                world_id.to_hex(),
                being_id.to_base32()
            ),
            correlation_id,
        ));
    }

    let payload = card.to_bytes(correlation_id)?;
    let manifest = CardManifest::new(
        CHARACTER_CARD_KIND,
        state.meta.generator_version.to_string().as_str(),
        world_id.to_hex().as_str(),
        card.card_id.as_str(),
        CARD_FILE,
        payload.as_slice(),
    );
    let destination = character_card_dir(data_dir, world_id, card.card_id.as_str());
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        CARD_FILE,
        payload.as_slice(),
        &manifest,
        correlation_id,
    )?;

    Ok(character_report(
        &manifest,
        &card,
        destination.as_path(),
        &state,
        created,
        correlation_id,
    ))
}

/// 读回一张已存储的角色卡，在返回之前先校验其产物。
pub fn get_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    card_id: &str,
    correlation_id: &str,
) -> Result<CharacterCardView, ApiError> {
    let (world_id, state, artifact, card) =
        read_character_card(data_dir, world_id_hex, card_id, correlation_id)?;
    let report = character_report(
        &artifact.manifest,
        &card,
        character_card_dir(data_dir, world_id, card.card_id.as_str()).as_path(),
        &state,
        false,
        correlation_id,
    );
    Ok(CharacterCardView { card, report })
}

/// 列出存储在 `world_id` 中的每一张角色卡，按卡片 id 排序（CAP-079）。
///
/// 这在严格意义上是*读*：它从不创建 `cards/`、从不写入、从不修复。一个从未导出过卡片的
/// 世界根本没有 `cards/` 目录，而这是常态——为了回答一次查询就创建该目录，会让读操作
/// 扰乱世界目录。因此 `cards/` 缺失即空列表，而*位于其位置的*某个并非普通目录的条目
/// 则是一种拒绝（`not-a-directory`）：在卡片根应该出现的位置上放了个文件，说明这是一个
/// 损坏的世界目录，而不是一个没有卡片的世界。
///
/// 一张存在但校验不通过的卡片目录**不会**让这次调用失败。它的条目仍留在列表里，标记
/// `readable: false`，并由 `problem` 说明原因，因为一个损坏的产物绝不能遮蔽它旁边可读的卡片，
/// 而一个会静默丢弃损坏卡片的 UI，会在仅仅只是损坏的卡片之上显示"没有卡片"。该词所处的两个
/// 封闭词表参见 [`CharacterCardSummary::problem`]。
///
/// 排序为 `card_id` 升序——对 ASCII id 的 `str` 序，等同于字节序——因此结果不依赖
/// `read_dir` 碰巧遍历目录的顺序，并且对未变动目录的两次调用会返回相同的序列。
pub fn list_character_cards(
    data_dir: &Path,
    world_id_hex: &str,
    correlation_id: &str,
) -> Result<CharacterCardList, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let cards_root = cards_dir_of(data_dir, world_id);

    let mut card_ids = character_card_ids(cards_root.as_path(), correlation_id)?;
    card_ids.sort_unstable();

    let mut cards = Vec::with_capacity(card_ids.len());
    for card_id in &card_ids {
        cards.push(character_card_summary(
            data_dir,
            world_id,
            card_id,
            &state,
            correlation_id,
        ));
    }
    let unreadable = cards.iter().filter(|card| !card.readable).count() as u64;

    Ok(CharacterCardList {
        world_id: world_id.to_hex(),
        total: cards.len() as u64,
        unreadable,
        cards,
        correlation_id: correlation_id.to_owned(),
    })
}

/// 导出一张已存储的角色卡。
///
/// 给定 `destination` 时，已校验的产物会被复制到该处（并在返回报告之前读回该副本）。
/// 不给定 `destination` 时，会重新校验规范目录并报告——这正是 `export_character_card`
/// 可用作"我的卡片是否仍然完好"检查的原因。
pub fn export_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    card_id: &str,
    destination: Option<&Path>,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let (world_id, state, artifact, card) =
        read_character_card(data_dir, world_id_hex, card_id, correlation_id)?;
    let canonical = character_card_dir(data_dir, world_id, card.card_id.as_str());
    let (report_directory, created) = match destination {
        Some(target) if target != canonical.as_path() => {
            if let Some(parent) = target.parent()
                && !parent.as_os_str().is_empty()
                && !parent.is_dir()
            {
                return Err(reason_error(
                    super::REASON_CARD_DESTINATION_NOT_WRITABLE,
                    format!(
                        "the parent of card destination {} is not an existing directory",
                        target.display()
                    ),
                    correlation_id,
                ));
            }
            let created = artifact::publish(
                target,
                artifact.payload_path(),
                artifact.payload.as_slice(),
                &artifact.manifest,
                correlation_id,
            )?;
            (target.to_path_buf(), created)
        }
        _ => (canonical, false),
    };

    Ok(character_report(
        &artifact.manifest,
        &card,
        report_directory.as_path(),
        &state,
        created,
        correlation_id,
    ))
}

/// 从 `source` 导入一个角色卡产物到此世界的卡片目录中。
///
/// 源会先被完整校验（摘要、文件集合、内容哈希、文档、id），因此损坏或被手工编辑过的卡片
/// 会在写入任何内容之前就被拒绝。安装是逐字节精确的：相同的 `card.json` 与 `manifest.json`
/// 会落入目标世界，这正是重新导入同一张卡会在磁盘上产生相同字节的原因。
pub fn import_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    source: &Path,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let artifact = artifact::read_verified(source, CHARACTER_CARD_KIND, correlation_id)?;
    let card = CharacterCard::from_bytes(artifact.payload.as_slice(), correlation_id)?;
    if card.card_id != artifact.manifest.card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "card.json declares card_id {} but manifest.json names {}",
                card.card_id, artifact.manifest.card_id
            ),
            correlation_id,
        ));
    }

    let destination = character_card_dir(data_dir, world_id, card.card_id.as_str());
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        CARD_FILE,
        artifact.payload.as_slice(),
        &artifact.manifest,
        correlation_id,
    )?;

    Ok(character_report(
        &artifact.manifest,
        &card,
        destination.as_path(),
        &state,
        created,
        correlation_id,
    ))
}

/// 为一个已提交的世界写入世界卡。
///
/// 这张卡是世界的身份（id、seed、生成器版本）再加上可选摘要的纯函数，因此写入它两次——
/// 即便期间世界已经推进——都会产生相同的字节。已存在的*不同的*世界卡会被拒绝而不是替换，
/// 因为一张会静默改变的世界卡会破坏在导入时比对它的意义。
pub fn export_world_card(
    data_dir: &Path,
    world_id_hex: &str,
    summary: Option<&str>,
    correlation_id: &str,
) -> Result<WorldCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let card = WorldCard::from_state(&state, summary, correlation_id)?;
    let payload = card.to_bytes(correlation_id)?;
    let manifest = CardManifest::new(
        WORLD_CARD_KIND,
        card.generator_version.as_str(),
        card.world_id.as_str(),
        card.card_id.as_str(),
        WORLD_CARD_FILE,
        payload.as_slice(),
    );
    let destination = world_card_dir(data_dir, world_id);
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        WORLD_CARD_FILE,
        payload.as_slice(),
        &manifest,
        correlation_id,
    )?;

    Ok(world_report(
        &manifest,
        &card,
        destination.as_path(),
        created,
        correlation_id,
    ))
}

/// 将一个世界卡产物导入此世界，拒绝描述不同世界的那一个。
///
/// 在写入任何内容之前，必须有三处比对取得一致：清单对文档（`card_id`、`world_id`、
/// `generator_version`），以及文档对从存档索引加载的世界（`world_id`、`seed`、
/// `generator_version`）。最后一项最值得注意——正是它把"这不是同一个世界"变成一种
/// 可观察、可测试的拒绝，而不是尽力而为的猜测。
pub fn import_world_card(
    data_dir: &Path,
    world_id_hex: &str,
    source: &Path,
    correlation_id: &str,
) -> Result<WorldCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let artifact = artifact::read_verified(source, WORLD_CARD_KIND, correlation_id)?;
    let card = WorldCard::from_bytes(artifact.payload.as_slice(), correlation_id)?;

    if card.card_id != artifact.manifest.card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "world-card.json declares card_id {} but manifest.json names {}",
                card.card_id, artifact.manifest.card_id
            ),
            correlation_id,
        ));
    }
    if card.world_id != artifact.manifest.world_id
        || card.generator_version != artifact.manifest.generator_version
    {
        return Err(reason_error_with(
            REASON_CARD_WORLD_MISMATCH,
            "manifest.json and world-card.json disagree about which world this card describes",
            serde_json::json!({
                "found": {
                    "world_id": artifact.manifest.world_id,
                    "generator_version": artifact.manifest.generator_version,
                },
                "document": {
                    "world_id": card.world_id,
                    "generator_version": card.generator_version,
                },
            }),
            correlation_id,
        ));
    }
    if !card.describes(&state) {
        return Err(reason_error_with(
            REASON_CARD_WORLD_MISMATCH,
            format!(
                "world card {} describes a different world than {}",
                card.card_id,
                world_id.to_hex()
            ),
            card.mismatch_details(&state),
            correlation_id,
        ));
    }

    let destination = world_card_dir(data_dir, world_id);
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        WORLD_CARD_FILE,
        artifact.payload.as_slice(),
        &artifact.manifest,
        correlation_id,
    )?;

    Ok(world_report(
        &artifact.manifest,
        &card,
        destination.as_path(),
        created,
        correlation_id,
    ))
}

/// 读取并校验已存储的角色卡，连同它所处的世界一起返回。
fn read_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    card_id: &str,
    correlation_id: &str,
) -> Result<(WorldId, WorldState, CardArtifact, CharacterCard), ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    if !is_card_id(card_id) {
        return Err(reason_error(
            REASON_CARD_NOT_FOUND,
            format!("{card_id:?} is not a card identifier"),
            correlation_id,
        ));
    }
    let directory = character_card_dir(data_dir, world_id, card_id);
    let (artifact, card) = read_verified_card(directory.as_path(), card_id, correlation_id)?;
    Ok((world_id, state, artifact, card))
}

/// 读取一个卡片目录，并证明文档既匹配清单，*又*匹配它被发现时所用的名字。
///
/// 必须一致的三个名字——目录后缀、`manifest.json` 的 `card_id` 以及 `card.json` 的
/// `card_id`——都在此处检查，因此 `get` 与 `list` 不会漂移成对"这张卡通过校验"的不同理解。
fn read_verified_card(
    directory: &Path,
    card_id: &str,
    correlation_id: &str,
) -> Result<(CardArtifact, CharacterCard), ApiError> {
    let artifact = artifact::read_verified(directory, CHARACTER_CARD_KIND, correlation_id)?;
    let card = CharacterCard::from_bytes(artifact.payload.as_slice(), correlation_id)?;
    if card.card_id != artifact.manifest.card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "card.json declares card_id {} but manifest.json names {}",
                card.card_id, artifact.manifest.card_id
            ),
            correlation_id,
        ));
    }
    if card.card_id != card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "the directory is named {CHARACTER_CARD_DIR_PREFIX}{card_id} but the card inside it is {}",
                card.card_id
            ),
            correlation_id,
        ));
    }
    Ok((artifact, card))
}

/// `cards/` 下存在的卡片 id，按目录给出的任意顺序返回。
///
/// 排序由调用方负责。`cards/` 缺失即空 vec；其位置上若是别的东西则被拒绝。不以 `character-*`
/// 开头的条目不是角色卡，会被略过——世界卡位于 `world-card/`，通过 `export_world_card` 访问，
/// 而一个散落的文件也不是卡片。不是 UTF-8 的目录名不可能是卡片 id（它们是 ASCII），因此不是
/// 卡片条目；而一个后缀并非卡片 id 的*UTF-8* 名字则会被保留，并报告为一行不可读记录，
/// 因为被手工改名的卡片目录正是静默跳过会掩盖的情形。
fn character_card_ids(cards_root: &Path, correlation_id: &str) -> Result<Vec<String>, ApiError> {
    match fs::symlink_metadata(cards_root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(reason_error(
                REASON_NOT_A_DIRECTORY,
                format!(
                    "card root {} is not a plain directory",
                    cards_root.display()
                ),
                correlation_id,
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ApiError::internal(
                format!("cannot inspect card root {}: {error}", cards_root.display()),
                correlation_id,
            ));
        }
    }

    let entries = fs::read_dir(cards_root).map_err(|error| {
        ApiError::internal(
            format!("cannot list card root {}: {error}", cards_root.display()),
            correlation_id,
        )
    })?;

    let mut card_ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot read an entry of card root {}: {error}",
                    cards_root.display()
                ),
                correlation_id,
            )
        })?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(card_id) = name.strip_prefix(CHARACTER_CARD_DIR_PREFIX) else {
            continue;
        };
        if card_id.is_empty() {
            continue;
        }
        card_ids.push(card_id.to_owned());
    }
    Ok(card_ids)
}

/// 汇总一个卡片目录，把读取失败转成一行不可读记录，而不是一个错误。
fn character_card_summary(
    data_dir: &Path,
    world_id: WorldId,
    card_id: &str,
    state: &WorldState,
    correlation_id: &str,
) -> CharacterCardSummary {
    if !is_card_id(card_id) {
        return unreadable_summary(card_id, REASON_CARD_ID_INVALID);
    }

    let directory = character_card_dir(data_dir, world_id, card_id);
    match read_verified_card(directory.as_path(), card_id, correlation_id) {
        Ok((_artifact, card)) => {
            let being_bound = match card.bound_being() {
                Some(being_id) => state.society.beings.contains_key(&being_id),
                None => false,
            };
            CharacterCardSummary {
                card_id: card.card_id.clone(),
                readable: true,
                name: Some(card.name),
                epithet: card.epithet,
                created_by: Some(card.created_by),
                being_bound,
                problem: None,
            }
        }
        Err(error) => unreadable_summary(card_id, problem_of(&error).as_str()),
    }
}

/// 一张读不出来的卡片的记录：没有文本字段，因为没有可显示的。
fn unreadable_summary(card_id: &str, problem: &str) -> CharacterCardSummary {
    CharacterCardSummary {
        card_id: card_id.to_owned(),
        readable: false,
        name: None,
        epithet: None,
        created_by: None,
        being_bound: false,
        problem: Some(problem.to_owned()),
    }
}

/// 一行不可读记录所标注的词。
///
/// 卡片拒绝会在 `details.reason` 中携带其冻结的 [`CARD_REASONS`] 词。一个完全没有卡片原因的
/// 失败（作为 `INTERNAL` 暴露的 IO 错误）没有这样的词，而凭空编一个会把冻结词表之外的字符串
/// 放到线路上，因此改用它的 [`crate::ErrorCode`] 来命名：两个词表都已是封闭且公开的，
/// 而 UI 能区分它们，因为原因词是小写连字符式，而错误码是大写蛇形式。
fn problem_of(error: &ApiError) -> String {
    error
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(|reason| reason.as_str())
        .filter(|reason| CARD_REASONS.contains(reason))
        .unwrap_or_else(|| error.code.as_str())
        .to_owned()
}

/// 一个世界的 `cards/` 目录。
fn cards_dir_of(data_dir: &Path, world_id: WorldId) -> PathBuf {
    catalog::world_paths(data_dir, world_id)
        .root()
        .join(CARDS_DIR)
}

/// 一张角色卡的规范目录。
fn character_card_dir(data_dir: &Path, world_id: WorldId, card_id: &str) -> PathBuf {
    cards_dir_of(data_dir, world_id).join(format!("{CHARACTER_CARD_DIR_PREFIX}{card_id}"))
}

/// 世界卡的规范目录。
fn world_card_dir(data_dir: &Path, world_id: WorldId) -> PathBuf {
    cards_dir_of(data_dir, world_id).join(WORLD_CARD_DIR)
}

/// 若卡片目录缺失则创建它，拒绝其位置上任何并非普通目录的东西。
///
/// 这是卡片写入唯一创建目录的地方；它之下的所有操作都经过 `write_artifact`，
/// 后者会先暂存再重命名，因此半写入的卡片绝不会被观察到。
fn ensure_cards_root(cards_root: &Path, correlation_id: &str) -> Result<(), ApiError> {
    match fs::symlink_metadata(cards_root) {
        Ok(metadata) => {
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                Ok(())
            } else {
                Err(reason_error(
                    super::REASON_CARD_DESTINATION_NOT_WRITABLE,
                    format!(
                        "card root {} is not a plain directory",
                        cards_root.display()
                    ),
                    correlation_id,
                ))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir_all(cards_root)
            .map_err(|error| {
                ApiError::internal(
                    format!("cannot create card root {}: {error}", cards_root.display()),
                    correlation_id,
                )
            }),
        Err(error) => Err(ApiError::internal(
            format!("cannot inspect card root {}: {error}", cards_root.display()),
            correlation_id,
        )),
    }
}

/// 为一个世界 id 加载已提交的世界状态，与命盘导出完全一致。
fn load_world(
    data_dir: &Path,
    world_id_hex: &str,
    correlation_id: &str,
) -> Result<(WorldId, WorldState), ApiError> {
    let world_id = WorldId::from_hex(world_id_hex).map_err(|_| {
        reason_error(
            REASON_WORLD_NOT_FOUND,
            format!("world id {world_id_hex:?} is not a 32-hex world identifier"),
            correlation_id,
        )
    })?;

    let world_root = catalog::world_paths(data_dir, world_id)
        .root()
        .to_path_buf();
    match fs::symlink_metadata(&world_root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has an entry at {} that is not a directory",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
        Err(error) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has no directory at {}: {error}",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
    }

    let (latest, snapshot_path) =
        super::super::committed_snapshot(data_dir, world_id, correlation_id).map_err(|error| {
            if error.code == ErrorCode::InvalidArgument {
                reason_error(REASON_WORLD_NOT_FOUND, error.message, correlation_id)
            } else {
                error
            }
        })?;
    let snapshot_bytes = fs::read(&snapshot_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the snapshot {} of world {}: {error}",
                snapshot_path.display(),
                world_id.to_hex()
            ),
            correlation_id,
        )
    })?;
    let snapshot = super::super::decode_snapshot(&snapshot_bytes, correlation_id)?;
    let header = snapshot.header();
    if header.payload_hash != latest.snapshot.payload_hash
        || header.payload_len != latest.snapshot.payload_len
        || header.schema_version != latest.snapshot.schema_version.get()
    {
        return Err(ApiError::internal(
            format!(
                "the save index of world {} disagrees with the snapshot header at {}; refusing to build a card from an unfaithful save",
                world_id.to_hex(),
                snapshot_path.display()
            ),
            correlation_id,
        ));
    }
    let state = super::super::decode_world_state(&snapshot, correlation_id)?;
    if state.meta.world_id != world_id {
        return Err(ApiError::internal(
            format!(
                "the committed snapshot of world {} holds world {}",
                world_id.to_hex(),
                state.meta.world_id.to_hex()
            ),
            correlation_id,
        ));
    }
    Ok((world_id, state))
}

/// 构建一份角色卡报告，包含两条可移植卡警告。
fn character_report(
    manifest: &CardManifest,
    card: &CharacterCard,
    directory: &Path,
    state: &WorldState,
    created: bool,
    correlation_id: &str,
) -> CharacterCardReport {
    let (being_bound, warnings) = character_warnings(manifest, card, state);
    CharacterCardReport {
        manifest_schema_version: manifest.schema_version,
        card_schema_version: card.schema_version,
        export_kind: manifest.export_kind.clone(),
        world_id: state.meta.world_id.to_hex(),
        card_id: card.card_id.clone(),
        directory: directory.to_string_lossy().into_owned(),
        content_hash: manifest.content_hash.clone(),
        created,
        being_bound,
        warnings,
        correlation_id: correlation_id.to_owned(),
    }
}

/// 卡片的 being 在此处是否可解析，以及由此而来的警告。
///
/// `card-from-another-world` 由*清单*决定，而不是文档：跨世界导入之后，清单仍会写明卡片
/// 是在哪个世界创建的，而这正是值得浮现的事实。
fn character_warnings(
    manifest: &CardManifest,
    card: &CharacterCard,
    state: &WorldState,
) -> (bool, Vec<String>) {
    let mut warnings = Vec::new();
    if manifest.world_id != state.meta.world_id.to_hex() {
        warnings.push(WARNING_FROM_ANOTHER_WORLD.to_owned());
    }
    let being_bound = match card.bound_being() {
        Some(being_id) => state.society.beings.contains_key(&being_id),
        None => false,
    };
    if card.being_id.is_some() && !being_bound {
        warnings.push(WARNING_BEING_NOT_IN_WORLD.to_owned());
    }
    (being_bound, warnings)
}

/// 构建一份世界卡报告。
fn world_report(
    manifest: &CardManifest,
    card: &WorldCard,
    directory: &Path,
    created: bool,
    correlation_id: &str,
) -> WorldCardReport {
    WorldCardReport {
        manifest_schema_version: manifest.schema_version,
        card_schema_version: card.schema_version,
        export_kind: manifest.export_kind.clone(),
        world_id: card.world_id.clone(),
        card_id: card.card_id.clone(),
        seed: card.seed.clone(),
        generator_version: card.generator_version.clone(),
        directory: directory.to_string_lossy().into_owned(),
        content_hash: manifest.content_hash.clone(),
        created,
        correlation_id: correlation_id.to_owned(),
    }
}
