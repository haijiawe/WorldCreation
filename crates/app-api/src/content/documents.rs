//! 内容包文档的文本读写（JOB-0113）。
//!
//! 编辑器只做一件事：把包里的某份文档当文本取出来，改完再放回去。放回去比取出来危险得多
//! ——一份改坏的文档会让整个包读不出来——所以写入口的顺序是固定的：
//!
//! 1. 路径安全（crate::export::paths）：只接受包内的相对路径，这一关挡目录穿越。
//! 2. 合法 JSON：整份文档必须能解析，半截 JSON 不进临时副本。
//! 3. 临时副本上跑 world_content::load_from_dir：结构、物质、配方图三关都在里面。
//! 4. 换目录落盘：新树先写成应用数据目录下的临时目录，校验通过才用它替换包目录；
//!    任何一步失败都把旧目录换回来。半写的包比没有包更糟。
//! 5. 回读自检：从盘上重新读一遍包，确认包级摘要与刚写的那一行都对得上。
//!
//! 临时目录放在应用数据目录下、content-packs/ 之外：换目录要求同一个卷（rename 跨卷会
//! 直接失败），而放进 content-packs/ 又会让列包把半成品当成一个坏包报出来。

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use world_content::ContentPack;

use super::store;
use super::verify::{self, MANIFEST_NAME};
use super::{
    ContentPackDetail, ContentPackFileContent, REASON_CONTENT_HASH_MISMATCH,
    REASON_CONTENT_PACK_FILE_CHANGED_SINCE_OPEN, REASON_CONTENT_PACK_FILE_JSON,
    REASON_CONTENT_PACK_FILE_NOT_TEXT, REASON_CONTENT_PACK_FILE_REJECTED,
    REASON_CONTENT_PACK_FILE_TOO_LARGE, REASON_CONTENT_PACK_FILE_UNKNOWN,
    REASON_CONTENT_PACK_MANIFEST_READ_ONLY, REASON_CONTENT_PACK_PATH, REASON_CONTENT_PACK_UNKNOWN,
    REASON_CONTENT_PACK_UNREADABLE,
};
use crate::error::ApiError;
use crate::export::paths;
use crate::export::sha256_hex;

/// 读一份文档的原始文本。
///
/// 返回的 content 就是磁盘上那些字节的 UTF-8 解码结果：不裁剪、不补换行、不重排缩进。
/// 编辑器里看到的缩进如果和文件不一样，作者改一个字段就会把整份文档重排，评审看到的 diff
/// 会淹没真正的改动。
pub fn read_pack_file(
    data_dir: &Path,
    pack_id: &str,
    path: &str,
    correlation_id: &str,
) -> Result<ContentPackFileContent, ApiError> {
    let directory = locate_pack_dir(data_dir, pack_id, correlation_id)?;
    let relative = safe_relative(path, correlation_id)?;
    let entries = entries_of(&directory, pack_id, correlation_id)?;

    let Some((_, bytes)) = entries.iter().find(|(name, _)| name == &relative) else {
        return Err(unknown_file(pack_id, &relative, correlation_id));
    };
    let content = std::str::from_utf8(bytes).map_err(|_| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 里的 {relative} 不是 UTF-8 文本，文本编辑器打不开它"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_FILE_NOT_TEXT,
            "pack_id": pack_id,
            "path": relative,
        }))
    })?;

    Ok(ContentPackFileContent {
        pack_id: pack_id.to_owned(),
        path: relative,
        content: content.to_owned(),
        bytes: bytes.len().to_string(),
        sha256: sha256_hex(bytes),
    })
}

/// 校验后写回一份文档，并重算整个包的清单摘要。
///
/// 返回的是写完并回读成功之后的详情：调用方拿到的摘要与文件表就是盘上的样子，不需要再
/// 读一次。失败时盘上的包一个字节都不动（校验全部发生在临时副本里）。
///
/// `expected_sha256` 是可选的「我打开时看到的是哪一份」：给了就必须与盘上现在的摘要一致，
/// 否则说明这份文档在打开之后被别处改过，本次保存整体取消，盘上一个字节都不改，
/// 由调用方重新读取之后再来。不给（或给空串）则维持后写覆盖的老行为。
pub fn write_pack_file(
    data_dir: &Path,
    pack_id: &str,
    path: &str,
    content: &str,
    expected_sha256: Option<&str>,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let directory = locate_pack_dir(data_dir, pack_id, correlation_id)?;
    let relative = safe_relative(path, correlation_id)?;
    if relative == MANIFEST_NAME {
        return Err(ApiError::invalid_argument(
            "manifest.json 由工具按文件字节重算，不接受直接编辑；改完文档保存即可",
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_MANIFEST_READ_ONLY,
            "pack_id": pack_id,
            "path": relative,
        })));
    }

    let entries = entries_of(&directory, pack_id, correlation_id)?;
    let Some((_, current_bytes)) = entries.iter().find(|(name, _)| name == &relative) else {
        return Err(unknown_file(pack_id, &relative, correlation_id));
    };

    // 「打开之后被别处改过」必须在任何落盘之前发现：此刻照写会把别人的改动静默盖掉，
    // 而作者以为自己改的还是打开时那一份。空串视同没给，免得上层把「不知道」写成空值。
    if let Some(expected) = expected_sha256.filter(|value| !value.is_empty()) {
        let actual = sha256_hex(current_bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(ApiError::invalid_argument(
                format!("{relative} 在打开之后被别处改过，保存已取消；请重新读取之后再改。（打开时的摘要 {expected}，盘上现在是 {actual}）"),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_FILE_CHANGED_SINCE_OPEN,
                "pack_id": pack_id,
                "path": relative,
                "expected_sha256": expected,
                "actual_sha256": actual,
            })));
        }
    }

    paths::check_file_size(&relative, content.len() as u64).map_err(|rejection| {
        ApiError::invalid_argument(
            format!("{relative} 写不进去：{}", rejection.message),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_FILE_TOO_LARGE,
            "pack_id": pack_id,
            "path": relative,
        }))
    })?;

    // 第二关：内容必须是合法 JSON。放在结构校验之前，是因为"这不是 JSON"能给出比
    // 结构错误精确得多的定位，而结构校验要先跑完整个解析。
    serde_json::from_str::<Value>(content).map_err(|error| {
        ApiError::invalid_argument(
            format!("{relative} 不是合法的 JSON：{error}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_FILE_JSON,
            "pack_id": pack_id,
            "path": relative,
        }))
    })?;

    let template = manifest_template(&entries, pack_id, correlation_id)?;
    // 保留作者原来的书写约定：只看模板里已经写着的那两个值，不替作者决定。
    let hash_scope = template
        .get("hash_scope")
        .and_then(Value::as_str)
        .unwrap_or("");
    let schema_path = template
        .get("schema_path")
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut next: Vec<(String, Vec<u8>)> = entries
        .iter()
        .filter(|(name, _)| name != MANIFEST_NAME)
        .map(|(name, bytes)| {
            if name == &relative {
                (name.clone(), content.as_bytes().to_vec())
            } else {
                (name.clone(), bytes.clone())
            }
        })
        .collect();
    let manifest = store::rewrite_manifest(&template, &next, hash_scope, schema_path, None)
        .map_err(|message| {
            ApiError::internal(
                format!("内容包 {pack_id} 的清单重写失败：{message}"),
                correlation_id,
            )
        })?;
    next.push((MANIFEST_NAME.to_owned(), manifest.into_bytes()));
    next.sort_by(|left, right| left.0.cmp(&right.0));

    // 新清单与新字节先自己对齐一次：换目录是唯一不可回退的落盘动作，能在这里发现的
    // 问题不留给盘。
    let listing_check = verify::verify_entries(&next).map_err(|message| {
        ApiError::internal(
            format!("新的内容包 {pack_id} 清单算不出来：{message}"),
            correlation_id,
        )
    })?;
    if !listing_check.matches {
        return Err(ApiError::internal(
            format!(
                "新的内容包 {pack_id} 清单与文件对不上，拒绝落盘：{:?}",
                listing_check.problems
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_HASH_MISMATCH,
            "pack_id": pack_id,
        })));
    }

    let stage = stage_root(data_dir, pack_id, correlation_id);
    if stage.exists() {
        std::fs::remove_dir_all(&stage).map_err(|error| {
            ApiError::internal(
                format!("遗留的临时目录 {} 删不掉：{error}", stage.display()),
                correlation_id,
            )
        })?;
    }
    let mut install = store::PackInstall::arm(&stage);
    store::write_tree(&stage, &next).map_err(|message| {
        ApiError::internal(
            format!("临时内容包 {pack_id} 写不出来：{message}"),
            correlation_id,
        )
    })?;

    // 第三关：结构、物质、配方图。三关都藏在 load_from_dir 的 parse 里（结构校验内部
    // 会接着跑物质与配方图），所以这里只有一次调用，也不会漏掉其中一关。
    ContentPack::load_from_dir(&stage).map_err(|error| {
        ApiError::invalid_argument(
            format!("{relative} 的新内容过不了内容包校验：{error}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_FILE_REJECTED,
            "pack_id": pack_id,
            "path": relative,
        }))
    })?;

    swap_in(&stage, &directory, pack_id, correlation_id)?;
    install.disarm();

    // 最后一关是回读：盘上的事实才是事实。这里同时确认新文件那一行的摘要与包级摘要，
    // 任何一项对不上都说明换目录换出了别的东西。
    let detail = store::read_pack(data_dir, pack_id, correlation_id)?;
    let expected_bytes = content.len().to_string();
    let expected_sha256 = sha256_hex(content.as_bytes());
    let saved = detail.files.iter().find(|file| file.path == relative);
    let saved_matches = matches!(
        saved,
        Some(file) if file.bytes == expected_bytes && file.sha256 == expected_sha256
    );
    if !detail.verification.matches || !saved_matches {
        return Err(ApiError::internal(
            format!("内容包 {pack_id} 写完回读对不上：{relative} 的摘要或包级摘要不一致"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_HASH_MISMATCH,
            "pack_id": pack_id,
            "path": relative,
        })));
    }
    Ok(detail)
}

/// 定位一个内容包目录；只检查目录本身，不要求包现在就能读出来。
///
/// 不在这里顺手 load 一次是刻意的：作者往往正是因为包读不出来才来改文档，若读入口要求
/// 包先能加载，编辑器就永远救不回一个坏包。
fn locate_pack_dir(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<PathBuf, ApiError> {
    store::check_pack_id(pack_id, correlation_id)?;
    let directory = store::pack_root(data_dir, pack_id);
    match std::fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.is_dir() => Ok(directory),
        Ok(_) => Err(ApiError::invalid_argument(
            format!(
                "{} 不是一个内容包目录；内容包必须是一个目录",
                directory.display()
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(ApiError::invalid_argument(
            format!("内容包 {pack_id} 不存在"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNKNOWN,
            "pack_id": pack_id,
        }))),
        Err(error) => Err(ApiError::internal(
            format!("{} 的状态读不出来：{error}", directory.display()),
            correlation_id,
        )),
    }
}

/// 读一个内容包目录的条目表；失败时按"包读不出来"报。
fn entries_of(
    directory: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<Vec<(String, Vec<u8>)>, ApiError> {
    store::read_tree(directory).map_err(|message| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 不可用：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })
}

/// 路径安全：只接受包内的合法相对路径。
fn safe_relative(path: &str, correlation_id: &str) -> Result<String, ApiError> {
    paths::validate_relative(path).map_err(|rejection| {
        ApiError::invalid_argument(
            format!("{:?} 不能当包内相对路径：{}", path, rejection.message),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_PATH }))
    })?;
    Ok(path.to_owned())
}

/// 包内没有这份文档。
fn unknown_file(pack_id: &str, path: &str, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(
        format!("内容包 {pack_id} 里没有 {path}；能编辑的是 read_content_pack 列出的文件"),
        correlation_id,
    )
    .with_details(serde_json::json!({
        "reason": REASON_CONTENT_PACK_FILE_UNKNOWN,
        "pack_id": pack_id,
        "path": path,
    }))
}

/// 取出 manifest.json 的模板对象。
fn manifest_template(
    entries: &[(String, Vec<u8>)],
    pack_id: &str,
    correlation_id: &str,
) -> Result<Value, ApiError> {
    let Some((_, bytes)) = entries.iter().find(|(name, _)| name == MANIFEST_NAME) else {
        return Err(ApiError::invalid_argument(
            format!("内容包 {pack_id} 里没有 manifest.json，无法重算摘要"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        })));
    };
    let text = std::str::from_utf8(bytes).map_err(|_| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 的 manifest.json 不是 UTF-8 文本"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })?;
    serde_json::from_str(text).map_err(|error| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 的 manifest.json 不是合法 JSON：{error}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })
}

/// 新树先落在应用数据目录下：content-packs/ 之外，但和它同一个卷。
fn stage_root(data_dir: &Path, pack_id: &str, correlation_id: &str) -> PathBuf {
    data_dir.join(format!(".content-edit-{pack_id}-{correlation_id}"))
}

/// 旧目录换出去时用的名字，与临时目录同卷、同前缀，出问题时一眼能看出是同一批。
fn backup_root(stage: &Path) -> PathBuf {
    let mut name = stage
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".old");
    stage.with_file_name(name)
}

/// 用临时目录替换包目录。
///
/// 两次 rename 都是同卷操作：读者要么看到完整的旧包，要么看到完整的新包，看不到写了一半
/// 的包。第二次 rename 失败时把旧目录换回去再报错——报错的前提是盘上还是原来那个包。
fn swap_in(
    stage: &Path,
    directory: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let backup = backup_root(stage);
    std::fs::rename(directory, &backup).map_err(|error| {
        ApiError::internal(
            format!("内容包 {pack_id} 的旧目录换不出去：{error}；包里一个文件都没动"),
            correlation_id,
        )
    })?;
    if let Err(error) = std::fs::rename(stage, directory) {
        let _ = std::fs::rename(&backup, directory);
        return Err(ApiError::internal(
            format!("内容包 {pack_id} 的新目录换不进来：{error}；已尝试换回旧目录"),
            correlation_id,
        ));
    }
    // 旧目录已经没用了；删不掉也不影响新包，留一个 .old 目录比让保存失败好。
    let _ = std::fs::remove_dir_all(&backup);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::CreateContentPackRequest;
    use crate::test_support::TempDataDir;

    /// 出错时 details 里的 reason，方便断言"是哪一类拒绝"。
    fn reason_of(error: &ApiError) -> String {
        error
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_owned()
    }

    /// 从内置包复制一份可编辑的包。
    fn ready_pack(data: &TempDataDir, pack_id: &str) {
        let request = CreateContentPackRequest {
            pack_id: pack_id.to_owned(),
            source: "builtin".to_owned(),
        };
        store::create_pack(data.path(), &request, "corr-create").expect("从内置包复制一份");
    }

    /// 直接读盘上的文件，用来证明"被拒的写没有动过这个包"。
    fn on_disk(data: &TempDataDir, pack_id: &str, path: &str) -> Vec<u8> {
        let relative = path.replace("/", std::path::MAIN_SEPARATOR_STR);
        std::fs::read(store::pack_root(data.path(), pack_id).join(relative)).expect("读盘上的文件")
    }

    #[test]
    fn reading_a_document_returns_the_exact_text_and_digest() {
        let data = TempDataDir::new("content-doc-read");
        ready_pack(&data, "edit-pack");

        let read = read_pack_file(data.path(), "edit-pack", "names/patterns.json", "corr-read")
            .expect("读一份合法文档");
        let bytes = on_disk(&data, "edit-pack", "names/patterns.json");

        assert_eq!(read.pack_id, "edit-pack");
        assert_eq!(read.path, "names/patterns.json");
        assert_eq!(
            read.content.as_bytes(),
            bytes.as_slice(),
            "文本必须与盘上的字节一致"
        );
        assert_eq!(read.bytes, bytes.len().to_string());
        assert_eq!(read.sha256, sha256_hex(&bytes));

        // 同一行的摘要要与详情里的那一行对得上，否则编辑器显示的和保存的会是两个东西。
        let detail = store::read_pack(data.path(), "edit-pack", "corr-detail").expect("读详情");
        let listed = detail
            .files
            .iter()
            .find(|file| file.path == "names/patterns.json")
            .expect("详情里有这一行");
        assert_eq!(listed.sha256, read.sha256);
        assert_eq!(listed.bytes, read.bytes);
    }

    #[test]
    fn reading_a_missing_document_reports_unknown_pack_file() {
        let data = TempDataDir::new("content-doc-missing");
        ready_pack(&data, "edit-pack");

        let error = read_pack_file(data.path(), "edit-pack", "names/missing.json", "corr-read")
            .expect_err("不存在的文档读不出来");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_FILE_UNKNOWN);
        assert!(
            error.message.contains("names/missing.json"),
            "文案要点名是哪一份"
        );
    }

    #[test]
    fn a_path_that_escapes_the_pack_is_rejected() {
        let data = TempDataDir::new("content-doc-escape");
        ready_pack(&data, "edit-pack");

        for path in [
            "../manifest.json",
            "/etc/passwd",
            "names\\patterns.json",
            "names/../../x.json",
        ] {
            let error = read_pack_file(data.path(), "edit-pack", path, "corr-read")
                .expect_err("越界路径必须被拒");
            assert_eq!(
                reason_of(&error),
                REASON_CONTENT_PACK_PATH,
                "{path} 应当被路径安全挡下来"
            );
        }
    }

    #[test]
    fn writing_a_valid_document_rewrites_the_manifest_digest() {
        let data = TempDataDir::new("content-doc-write");
        ready_pack(&data, "edit-pack");

        let before = store::read_pack(data.path(), "edit-pack", "corr-before").expect("读旧详情");
        let original = read_pack_file(data.path(), "edit-pack", "names/patterns.json", "corr-read")
            .expect("读原文档");
        // 内容等价、字节不同：紧凑序列化足以让摘要变，而结构校验仍然通过。
        let value: Value = serde_json::from_str(&original.content).expect("原文档是 JSON");
        let compact = serde_json::to_string(&value).expect("紧凑序列化");
        assert_ne!(
            compact, original.content,
            "紧凑序列化必须改变字节，否则证明不了摘要会动"
        );

        let after = write_pack_file(
            data.path(),
            "edit-pack",
            "names/patterns.json",
            &compact,
            None,
            "corr-write",
        )
        .expect("写回合法 JSON");

        assert_ne!(
            after.summary.content_hash, before.summary.content_hash,
            "改一个字节就必须换包级摘要"
        );
        assert!(
            after.verification.matches,
            "写完必须自洽，问题是 {:?}",
            after.verification.problems
        );
        let saved = after
            .files
            .iter()
            .find(|file| file.path == "names/patterns.json")
            .expect("清单里有这一行");
        assert_eq!(saved.bytes, compact.len().to_string());
        assert_eq!(saved.sha256, sha256_hex(compact.as_bytes()));
        assert_eq!(
            on_disk(&data, "edit-pack", "names/patterns.json"),
            compact.as_bytes(),
            "盘上的字节就是提交的字节"
        );

        // 盘上的包还能被内容包内核读进来，且它认的摘要就是回读出来的那个。
        let loaded = ContentPack::load_from_dir(&store::pack_root(data.path(), "edit-pack"))
            .expect("盘上的包仍能被内核读进来");
        assert_eq!(loaded.content_hash(), after.summary.content_hash);
    }

    #[test]
    fn writing_invalid_json_is_rejected_and_leaves_the_file_alone() {
        let data = TempDataDir::new("content-doc-json");
        ready_pack(&data, "edit-pack");
        let before = store::read_pack(data.path(), "edit-pack", "corr-before").expect("读旧详情");
        let original = on_disk(&data, "edit-pack", "names/patterns.json");

        let error = write_pack_file(
            data.path(),
            "edit-pack",
            "names/patterns.json",
            "{ 这不是 JSON",
            None,
            "corr-write",
        )
        .expect_err("非法 JSON 必须被拒");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_FILE_JSON);
        assert_eq!(
            on_disk(&data, "edit-pack", "names/patterns.json"),
            original,
            "被拒的写不能改动文件"
        );
        let after = store::read_pack(data.path(), "edit-pack", "corr-after").expect("读新详情");
        assert_eq!(after.summary.content_hash, before.summary.content_hash);
        assert!(after.verification.matches);
    }

    #[test]
    fn writing_content_that_fails_structure_validation_is_rejected() {
        let data = TempDataDir::new("content-doc-structure");
        ready_pack(&data, "edit-pack");
        let before = store::read_pack(data.path(), "edit-pack", "corr-before").expect("读旧详情");
        let original = on_disk(&data, "edit-pack", "rules/biosphere.json");

        // 合法 JSON，但缺了这个世界必需的所有字段：第二关能过，第三关不能。
        let error = write_pack_file(
            data.path(),
            "edit-pack",
            "rules/biosphere.json",
            "{\"dataset_version\": 1}",
            None,
            "corr-write",
        )
        .expect_err("结构校验失败必须被拒");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_FILE_REJECTED);
        assert!(error.message.contains("rules/biosphere.json"));
        assert_eq!(
            on_disk(&data, "edit-pack", "rules/biosphere.json"),
            original,
            "被拒的写不能改动文件"
        );
        let after = store::read_pack(data.path(), "edit-pack", "corr-after").expect("读新详情");
        assert_eq!(after.summary.content_hash, before.summary.content_hash);
        assert!(after.verification.matches);
    }

    #[test]
    fn editing_the_manifest_directly_is_rejected() {
        let data = TempDataDir::new("content-doc-manifest");
        ready_pack(&data, "edit-pack");

        let manifest = read_pack_file(data.path(), "edit-pack", "manifest.json", "corr-read")
            .expect("manifest.json 可以读，作者需要看它");
        assert!(
            manifest.content.starts_with("{"),
            "manifest.json 是一份 JSON 对象"
        );
        assert_eq!(manifest.sha256, sha256_hex(manifest.content.as_bytes()));

        let original = on_disk(&data, "edit-pack", "manifest.json");
        let error = write_pack_file(
            data.path(),
            "edit-pack",
            "manifest.json",
            &manifest.content,
            None,
            "corr-write",
        )
        .expect_err("manifest.json 不能直接编辑");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_MANIFEST_READ_ONLY);
        assert_eq!(on_disk(&data, "edit-pack", "manifest.json"), original);
    }

    #[test]
    fn writing_with_the_matching_digest_still_succeeds() {
        let data = TempDataDir::new("content-doc-expected-ok");
        ready_pack(&data, "edit-pack");

        // 打开时拿到的摘要：保存时原样带上，对得上就该照写。
        let opened = read_pack_file(data.path(), "edit-pack", "names/patterns.json", "corr-read")
            .expect("读原文档");
        let value: Value = serde_json::from_str(&opened.content).expect("原文档是 JSON");
        let compact = serde_json::to_string(&value).expect("紧凑序列化");

        let after = write_pack_file(
            data.path(),
            "edit-pack",
            "names/patterns.json",
            &compact,
            Some(&opened.sha256),
            "corr-write",
        )
        .expect("摘要对得上就照写");

        let saved = after
            .files
            .iter()
            .find(|file| file.path == "names/patterns.json")
            .expect("清单里有这一行");
        assert_eq!(saved.sha256, sha256_hex(compact.as_bytes()));
        assert_eq!(
            on_disk(&data, "edit-pack", "names/patterns.json"),
            compact.as_bytes(),
            "摘要对得上时盘上的字节就是提交的字节"
        );
    }

    #[test]
    fn writing_with_the_digest_from_open_is_rejected_after_someone_else_edits() {
        let data = TempDataDir::new("content-doc-stale");
        ready_pack(&data, "edit-pack");

        // 作者打开文档时看到的那一份（含它的摘要）。
        let opened = read_pack_file(data.path(), "edit-pack", "names/patterns.json", "corr-read")
            .expect("读原文档");

        // 作者编辑期间，别处（外部编辑器、另一个窗口）改了同一份文件。
        let absolute = store::pack_root(data.path(), "edit-pack")
            .join("names")
            .join("patterns.json");
        std::fs::write(&absolute, b"{\"changed\":\"elsewhere\"}").expect("模拟别处的改动");
        let elsewhere = std::fs::read(&absolute).expect("读别处写下的字节");
        assert_ne!(
            sha256_hex(&elsewhere),
            opened.sha256,
            "别处的改动必须让摘要变，否则这个用例证明不了冲突"
        );

        let error = write_pack_file(
            data.path(),
            "edit-pack",
            "names/patterns.json",
            &opened.content,
            Some(&opened.sha256),
            "corr-write",
        )
        .expect_err("打开之后被别处改过，保存必须取消");
        assert_eq!(
            reason_of(&error),
            REASON_CONTENT_PACK_FILE_CHANGED_SINCE_OPEN
        );
        assert!(
            error.message.contains("names/patterns.json"),
            "文案要点名是哪一份：{}",
            error.message
        );
        assert!(
            error.message.contains("打开之后"),
            "文案要说清是哪一类冲突：{}",
            error.message
        );

        // 详情里同时给出「打开时的摘要」与「盘上现在」，前端据此提示重新读取。
        let details = error.details.as_ref().expect("冲突要带详情");
        assert_eq!(details["pack_id"], serde_json::json!("edit-pack"));
        assert_eq!(details["path"], serde_json::json!("names/patterns.json"));
        assert_eq!(
            details["expected_sha256"],
            serde_json::json!(opened.sha256.clone())
        );
        assert_eq!(
            details["actual_sha256"],
            serde_json::json!(sha256_hex(&elsewhere))
        );

        // 盘上一字节不改：别人的改动还在，没有被静默盖掉。
        assert_eq!(
            on_disk(&data, "edit-pack", "names/patterns.json"),
            elsewhere,
            "被取消的保存不能动文件"
        );
    }

    #[test]
    fn writing_a_missing_document_is_rejected() {
        let data = TempDataDir::new("content-doc-new-file");
        ready_pack(&data, "edit-pack");

        let error = write_pack_file(
            data.path(),
            "edit-pack",
            "names/brand-new.json",
            "{\"dataset_version\": 1}",
            None,
            "corr-write",
        )
        .expect_err("只改已有文档，不借编辑器造新文件");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_FILE_UNKNOWN);
        assert!(
            !store::pack_root(data.path(), "edit-pack")
                .join("names/brand-new.json")
                .exists()
        );
    }

    #[test]
    fn reading_a_binary_file_reports_not_text() {
        let data = TempDataDir::new("content-doc-binary");
        ready_pack(&data, "edit-pack");
        let directory = store::pack_root(data.path(), "edit-pack");
        std::fs::write(directory.join("notes.bin"), [0xff_u8, 0xfe, 0x00, 0x80])
            .expect("放一个非 UTF-8 文件进包");

        let error = read_pack_file(data.path(), "edit-pack", "notes.bin", "corr-read")
            .expect_err("非 UTF-8 不能当文本读");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_FILE_NOT_TEXT);
    }
}
