//! 内容包摘要校验（JOB-0105）。
//!
//! # 算法来源
//!
//! content_hash 的口径与 tools/dev/boundary-check/src/assets.rs 完全一致：把每条
//! 「path \t sha256（小写）\t bytes」按 path 升序拼成若干行（每行以换行结尾），再对这段
//! UTF-8 文本做 sha256。没有时间戳、没有绝对路径、没有文件顺序——这三样任何一个进来，
//! 同一份内容就会因为"在哪台机器上导出"而给出不同的摘要，摘要也就失去了意义。
//!
//! # 为什么要分两层
//!
//! 一层是「清单自洽」：只用 manifest.files 里登记的值重算，验证的是"作者改过清单却忘了
//! 重算 content_hash"。另一层是「字节一致」：用包里真实存在的字节重算，验证的是"内容被
//! 改过而清单没动"。只做第一层会放过改内容，只做第二层会放过改清单。所以两层都算，两个
//! 结果都回报给调用方。
//!
//! # 这个模块的边界
//!
//! 它只接收"名字到字节"的条目表，不碰文件系统，也不知道 zip。目录与归档两条入口在
//! crate::content::store 里各自读成条目表，再走同一份校验——校验逻辑只有一份。

use std::collections::BTreeMap;

use super::{ContentPackFile, ContentPackVerification};
use crate::export::sha256_hex;

/// manifest.json 在包里的固定名字。
pub(crate) const MANIFEST_NAME: &str = "manifest.json";

/// manifest.files 里登记的一条：路径、摘要、字节数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListedFile {
    /// 包内相对路径，斜杠分隔。
    pub path: String,
    /// 清单登记的 sha256，已转小写。
    pub sha256: String,
    /// 清单登记的字节数。
    pub bytes: u64,
}

/// 从 manifest.json 里读出来的、校验需要的那几个字段。
///
/// 这里刻意不定义成一个 deny_unknown_fields 的结构体：内容包 manifest 带着 format、
/// fallback、iconography 之类的附加字段，把它们钉死在 DTO 里会让以后加一个字段就变成
/// "导入失败"。所以只取需要的那几项，其余原样忽略。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManifestListing {
    /// 数据集版本；缺失即视为不可用的内容包。
    pub dataset_version: u64,
    /// 声明的包级摘要。
    pub content_hash: Option<String>,
    /// 声明的总字节数。
    pub total_bytes: Option<u64>,
    /// 摘要覆盖范围，例如 json_data_and_schema。
    pub hash_scope: Option<String>,
    /// 数据集 schema 的路径。
    pub schema_path: Option<String>,
    /// 逐个文件的登记。
    pub files: Vec<ListedFile>,
}

/// 解析 manifest.json 文本。
///
/// 返回的 Err 是给人看的中文说明：清单写错了要让作者知道错在第几个条目的哪个字段，
/// 而不是只说"导入失败"。
pub(crate) fn parse_listing(text: &str) -> Result<ManifestListing, String> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| format!("manifest.json 不是合法的 JSON：{error}"))?;
    let Some(object) = value.as_object() else {
        return Err("manifest.json 的顶层必须是一个 JSON 对象".to_owned());
    };

    let dataset_version = match object.get("dataset_version") {
        Some(serde_json::Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| "manifest.json 的 dataset_version 必须是非负整数".to_owned())?,
        Some(_) => return Err("manifest.json 的 dataset_version 必须是非负整数".to_owned()),
        None => return Err("manifest.json 缺少 dataset_version".to_owned()),
    };

    let content_hash = match object.get("content_hash") {
        Some(serde_json::Value::String(text)) => Some(text.to_ascii_lowercase()),
        Some(_) => return Err("manifest.json 的 content_hash 必须是字符串".to_owned()),
        None => None,
    };

    let total_bytes = match object.get("total_bytes") {
        Some(serde_json::Value::Number(number)) => Some(
            number
                .as_u64()
                .ok_or_else(|| "manifest.json 的 total_bytes 必须是非负整数".to_owned())?,
        ),
        Some(_) => return Err("manifest.json 的 total_bytes 必须是非负整数".to_owned()),
        None => None,
    };

    let hash_scope = optional_string(object.get("hash_scope"), "hash_scope")?;
    let schema_path = optional_string(object.get("schema_path"), "schema_path")?;

    let Some(serde_json::Value::Array(entries)) = object.get("files") else {
        return Err("manifest.json 的 files 必须是数组".to_owned());
    };

    let mut files: Vec<ListedFile> = Vec::with_capacity(entries.len());
    let mut seen: BTreeMap<String, ()> = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(record) = entry.as_object() else {
            return Err(format!("manifest.json 的 files[{index}] 必须是对象"));
        };
        let Some(serde_json::Value::String(path)) = record.get("path") else {
            return Err(format!("manifest.json 的 files[{index}].path 必须是字符串"));
        };
        let Some(serde_json::Value::String(digest)) = record.get("sha256") else {
            return Err(format!(
                "manifest.json 的 files[{index}].sha256 必须是字符串"
            ));
        };
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "manifest.json 的 files[{index}].sha256 必须是 64 个十六进制字符"
            ));
        }
        let Some(serde_json::Value::Number(number)) = record.get("bytes") else {
            return Err(format!(
                "manifest.json 的 files[{index}].bytes 必须是非负整数"
            ));
        };
        let Some(bytes) = number.as_u64() else {
            return Err(format!(
                "manifest.json 的 files[{index}].bytes 必须是非负整数"
            ));
        };

        if seen.insert(path.clone(), ()).is_some() {
            return Err(format!(
                "manifest.json 的 files[{index}] 重复登记了路径 {path:?}；每个文件只能出现一次"
            ));
        }

        files.push(ListedFile {
            path: path.clone(),
            sha256: digest.to_ascii_lowercase(),
            bytes,
        });
    }

    Ok(ManifestListing {
        dataset_version,
        content_hash,
        total_bytes,
        hash_scope,
        schema_path,
        files,
    })
}

/// 读一个可选的字符串字段；存在但不是字符串时拒绝。
fn optional_string(
    value: Option<&serde_json::Value>,
    field: &str,
) -> Result<Option<String>, String> {
    match value {
        Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("manifest.json 的 {field} 必须是字符串")),
        None => Ok(None),
    }
}

/// 按 content_hash 的口径算摘要：path 升序，每行 path、tab、sha256（小写）、tab、bytes。
///
/// 排序在这里做，而不是要求调用方先排好：排序是算法的一部分，让调用方承担就等于允许
/// 一份"没排序的清单"算出另一个摘要。
pub(crate) fn compute_content_hash(files: &[ListedFile]) -> String {
    let mut ordered: Vec<&ListedFile> = files.iter().collect();
    ordered.sort_by(|left, right| left.path.cmp(&right.path));

    let mut listing = String::new();
    for file in ordered {
        listing.push_str(&file.path);
        listing.push('\t');
        listing.push_str(&file.sha256.to_ascii_lowercase());
        listing.push('\t');
        listing.push_str(&file.bytes.to_string());
        listing.push('\n');
    }

    sha256_hex(listing.as_bytes())
}

/// 把一串条目（名字与字节）按摘要口径整理成清单：sha256 与小写路径都从字节现算。
///
/// manifest.json 自己不参与：它是清单本身，不是被登记的内容。让它参与会形成"摘要包含
/// 摘要"的循环，任何一份真实的内容包都不可能满足。
fn listing_of(entries: &[(String, Vec<u8>)]) -> Vec<ListedFile> {
    let mut files: Vec<ListedFile> = entries
        .iter()
        .filter(|(name, _)| name != MANIFEST_NAME)
        .map(|(name, bytes)| ListedFile {
            path: name.clone(),
            sha256: sha256_hex(bytes),
            bytes: bytes.len() as u64,
        })
        .collect();
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

/// 校验一组条目，返回两层摘要与逐条问题。
///
/// 条目表由调用方从目录或归档读出来；这里不重复做路径安全判断（那是
/// crate::export::paths 的事），只关心"清单说的和字节里有的对不对得上"。
pub(crate) fn verify_entries(
    entries: &[(String, Vec<u8>)],
) -> Result<ContentPackVerification, String> {
    let Some((_, manifest_bytes)) = entries.iter().find(|(name, _)| name == MANIFEST_NAME) else {
        return Err("内容包里没有 manifest.json，无法校验".to_owned());
    };
    let manifest_text = std::str::from_utf8(manifest_bytes)
        .map_err(|_| "内容包的 manifest.json 不是 UTF-8 文本".to_owned())?;
    let listing = parse_listing(manifest_text)?;

    let declared = listing.content_hash.clone().unwrap_or_default();
    let listing_hash = compute_content_hash(&listing.files);
    let actual_listing = listing_of(entries);
    let actual_hash = compute_content_hash(&actual_listing);
    let actual_total: u64 = actual_listing.iter().map(|file| file.bytes).sum();

    let mut problems: Vec<String> = Vec::new();

    if listing.content_hash.is_none() {
        problems.push("manifest.json 没有 content_hash，包级摘要无从校验".to_owned());
    } else if !listing_hash.eq_ignore_ascii_case(&declared) {
        problems.push(format!(
            "manifest.json 的 files 清单与它自己声明的 content_hash 不一致：按清单重算得到 \
             {listing_hash}"
        ));
    }

    if let Some(declared_total) = listing.total_bytes {
        let listed_total: u64 = listing.files.iter().map(|file| file.bytes).sum();
        if declared_total != listed_total {
            problems.push(format!(
                "manifest.json 的 total_bytes 是 {declared_total}，但 files 登记的字节数之和是 \
                 {listed_total}"
            ));
        }
    }

    // 清单登记了但包里没有。
    let actual_by_path: BTreeMap<&str, &ListedFile> = actual_listing
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    for file in &listing.files {
        match actual_by_path.get(file.path.as_str()) {
            None => problems.push(format!(
                "manifest.json 登记的文件 {:?} 在包里不存在",
                file.path
            )),
            Some(actual) => {
                if actual.bytes != file.bytes {
                    problems.push(format!(
                        "文件 {:?} 实际是 {} 字节，清单登记的是 {} 字节",
                        file.path, actual.bytes, file.bytes
                    ));
                }
                if !actual.sha256.eq_ignore_ascii_case(&file.sha256) {
                    problems.push(format!(
                        "文件 {:?} 实际的 sha256 是 {}，清单登记的是 {}",
                        file.path, actual.sha256, file.sha256
                    ));
                }
            }
        }
    }

    // 包里有但清单没登记。
    let listed_paths: BTreeMap<&str, ()> = listing
        .files
        .iter()
        .map(|file| (file.path.as_str(), ()))
        .collect();
    for file in &actual_listing {
        if !listed_paths.contains_key(file.path.as_str()) {
            problems.push(format!(
                "包里有清单没有登记的文件 {:?}；请把它加进 manifest.json 的 files",
                file.path
            ));
        }
    }

    Ok(ContentPackVerification {
        declared_content_hash: declared,
        listing_content_hash: listing_hash,
        actual_content_hash: actual_hash,
        matches: problems.is_empty(),
        listed_files: listing.files.len() as u32,
        actual_files: actual_listing.len() as u32,
        declared_total_bytes: listing.total_bytes.unwrap_or(0).to_string(),
        actual_total_bytes: actual_total.to_string(),
        problems,
    })
}

/// 把条目表整理成「路径到字节」的摘要清单，供 ContentPackDetail 逐文件展示。
pub(crate) fn file_facts(entries: &[(String, Vec<u8>)]) -> Vec<ContentPackFile> {
    let mut files: Vec<ContentPackFile> = entries
        .iter()
        .map(|(name, bytes)| ContentPackFile {
            path: name.clone(),
            sha256: sha256_hex(bytes),
            bytes: (bytes.len() as u64).to_string(),
        })
        .collect();
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 仓库里的内置内容包：15 份被登记的文件加 manifest.json。
    fn embedded_entries() -> Vec<(String, Vec<u8>)> {
        crate::content::store::embedded_pack_entries()
    }

    #[test]
    fn the_digest_of_the_real_manifest_reproduces_its_declared_content_hash() {
        let entries = embedded_entries();
        let verification = verify_entries(&entries).expect("内置内容包必须能通过结构校验");

        assert!(
            verification.matches,
            "内置内容包必须完全一致，问题是 {:?}",
            verification.problems
        );
        assert_eq!(
            verification.declared_content_hash,
            "e8df3e69424eff84b7c3aed62bceba5fbfb6d85911f77eb5a5f8b33f703a9fe3",
            "声明的摘要就是仓库里那份 manifest 的值"
        );
        assert_eq!(
            verification.listing_content_hash, verification.declared_content_hash,
            "按清单重算必须得到同一个摘要"
        );
        assert_eq!(
            verification.actual_content_hash, verification.declared_content_hash,
            "按真实字节重算必须得到同一个摘要"
        );
        assert_eq!(verification.listed_files, 15);
        assert_eq!(verification.actual_files, 15);
        assert_eq!(verification.actual_total_bytes, "117280");
    }

    #[test]
    fn a_tampered_file_is_reported_even_though_the_manifest_still_looks_right() {
        let mut entries = embedded_entries();
        let target = entries
            .iter_mut()
            .find(|(name, _)| name == "templates/world.json")
            .expect("内置包里一定有 templates/world.json");
        target.1[0] ^= 0xff;

        let verification = verify_entries(&entries).expect("结构本身仍然可读");
        assert!(!verification.matches);
        assert_eq!(
            verification.listing_content_hash, verification.declared_content_hash,
            "清单自身仍然自洽"
        );
        assert_ne!(
            verification.actual_content_hash, verification.declared_content_hash,
            "真实字节的摘要必须变了"
        );
        assert!(
            verification
                .problems
                .iter()
                .any(|problem| problem.contains("templates/world.json")),
            "问题必须点名被改的文件，实际是 {:?}",
            verification.problems
        );
    }

    #[test]
    fn a_manifest_edited_without_rehashing_is_reported() {
        let mut entries = embedded_entries();
        let target = entries
            .iter_mut()
            .find(|(name, _)| name == MANIFEST_NAME)
            .expect("内置包里一定有 manifest.json");
        let text = String::from_utf8(target.1.clone()).expect("manifest 是 UTF-8");
        // 把某个文件的字节数改掉一位：字节没变，清单却说另一个长度。
        let edited = text.replacen("\"bytes\": 9768", "\"bytes\": 9769", 1);
        assert_ne!(edited, text, "样例里必须有 9768 这个长度");
        target.1 = edited.into_bytes();

        let verification = verify_entries(&entries).expect("清单仍然可以被解析");
        assert!(!verification.matches);
        assert_ne!(
            verification.listing_content_hash, verification.declared_content_hash,
            "清单自洽性必须被打破"
        );
        assert!(
            verification
                .problems
                .iter()
                .any(|problem| problem.contains("content_hash")),
            "问题必须指向 content_hash，实际是 {:?}",
            verification.problems
        );
    }

    #[test]
    fn a_missing_and_an_unlisted_file_are_both_reported() {
        let mut entries = embedded_entries();
        entries.retain(|(name, _)| name != "templates/crops.json");
        entries.push(("templates/extra.json".to_owned(), b"{}\n".to_vec()));

        let verification = verify_entries(&entries).expect("结构本身仍然可读");
        assert!(!verification.matches);
        assert!(
            verification
                .problems
                .iter()
                .any(|problem| problem.contains("templates/crops.json")
                    && problem.contains("不存在")),
            "缺失的文件必须被点名，实际是 {:?}",
            verification.problems
        );
        assert!(
            verification
                .problems
                .iter()
                .any(|problem| problem.contains("templates/extra.json")),
            "没登记的文件必须被点名，实际是 {:?}",
            verification.problems
        );
    }

    #[test]
    fn an_entry_set_without_a_manifest_is_refused() {
        let error = verify_entries(&[("a.json".to_owned(), b"{}".to_vec())])
            .expect_err("没有 manifest 就不能校验");
        assert!(error.contains("manifest.json"), "实际是 {error}");
    }

    #[test]
    fn the_listing_parser_names_the_field_it_rejects() {
        let cases = [
            ("{}", "dataset_version"),
            ("{\"dataset_version\":1}", "files"),
            ("{\"dataset_version\":1,\"files\":[]}", ""),
            (
                "{\"dataset_version\":1,\"files\":[{\"path\":\"a\",\"sha256\":\"zz\",\"bytes\":1}]}",
                "sha256",
            ),
            (
                "{\"dataset_version\":1,\"files\":[{\"path\":\"a\",\"bytes\":1}]}",
                "sha256",
            ),
            (
                "{\"dataset_version\":1,\"files\":[{\"path\":\"a\",\"sha256\":\"0000000000000000000000000000000000000000000000000000000000000000\"}]}",
                "bytes",
            ),
            (
                "{\"dataset_version\":1,\"files\":[{\"path\":\"a\",\"sha256\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"bytes\":1},{\"path\":\"a\",\"sha256\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"bytes\":1}]}",
                "重复",
            ),
        ];

        for (text, expected) in cases {
            match parse_listing(text) {
                Ok(listing) => assert!(
                    expected.is_empty(),
                    "{text} 应该被拒绝并提到 {expected}，实际解析成功：{listing:?}"
                ),
                Err(message) => assert!(
                    message.contains(expected),
                    "{text} 的错误应该提到 {expected}，实际是 {message}"
                ),
            }
        }
    }

    #[test]
    fn the_digest_is_independent_of_the_order_the_files_arrive_in() {
        let entries = embedded_entries();
        let mut reversed = entries.clone();
        reversed.reverse();

        assert_eq!(
            compute_content_hash(&listing_of(&entries)),
            compute_content_hash(&listing_of(&reversed)),
            "摘要只由 path 顺序决定，与输入顺序无关"
        );
    }
}
