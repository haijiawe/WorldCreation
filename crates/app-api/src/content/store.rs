//! 内容包的磁盘与归档读写（JOB-0105）。
//!
//! 目录入口与归档入口在这里汇合：两者都先读成「路径到字节」的条目表，再走
//! crate::content::verify 的同一份校验，最后才落到盘上。校验逻辑只有一份，所以"从 zip
//! 导入"和"从目录复制"不会各自漂移。
//!
//! 写盘顺序是刻意的：先在临时状态里把条目全部检查完，再 create_dir_all 建目录，再逐条
//! 写文件，写完用 world_content::load_from_dir 重读一遍；任何一步失败，Drop 守卫
//! 把整棵子树删掉。半装好的内容包比没有内容包更糟——它会让下一次导入以为"已经存在"。

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use world_content::{ContentOrigin, ContentPack, REQUIRED_DOCUMENTS};
use world_store::CONTENT_PACKS_DIR;

use super::migrate;
use super::verify::{self, ListedFile, MANIFEST_NAME};
use super::zip;
use super::{
    ContentPackArchiveReport, ContentPackDetail, ContentPackFile, ContentPackList,
    ContentPackRejection, ContentPackSummary, ContentPackVerification, CreateContentPackRequest,
    PACK_ID_MAX_BYTES, REASON_CONTENT_HASH_MISMATCH, REASON_CONTENT_PACK_CAPABILITY,
    REASON_CONTENT_PACK_EXISTS, REASON_CONTENT_PACK_FORMAT, REASON_CONTENT_PACK_ID,
    REASON_CONTENT_PACK_SOURCE, REASON_CONTENT_PACK_UNKNOWN, REASON_CONTENT_PACK_UNREADABLE,
    REASON_DATASET_VERSION_INCOMPATIBLE, REASON_DESTINATION_EXISTS,
};
use crate::error::ApiError;
use crate::export::paths::{self, MAX_TOTAL_BYTES};
use crate::export::sha256_hex;

/// 一个内容包在内存里的形态：结构体加「路径到字节」的条目表。
///
/// 两者总是同时需要（校验要字节，建世界要结构体），所以打包成一个类型，免得每个
/// 读包函数都重复写一遍元组。
type LoadedPack = (ContentPack, Vec<(String, Vec<u8>)>);

/// 归档文件的体量上限：接受的最大载荷加上 zip 头部的余量。
///
/// 头部每条约 76 字节，900 条也才 70 KB，16 MiB 的余量足够任何真实内容包，同时让
/// "先读进内存"这一步不会因为一个指错的文件吃掉整个进程。
const ARCHIVE_HEADROOM: u64 = 16 * 1024 * 1024;

/// 内置内容包的文件表：路径与字节。
///
/// 这里用 include_str! 复刻 assets/content 的 16 份文件，而不是调用 world-content 的内部
/// 读取函数：那个函数是私有的，而把它改成公开等于让内容包内核替 app-api 记住"哪些文件
/// 被嵌入了"。派生一份表，代价是二进制里多约 114 KB 同样的 JSON，换来的是这条边界不动。
const EMBEDDED_FILES: [(&str, &str); 16] = [
    (
        "manifest.json",
        include_str!("../../../../assets/content/manifest.json"),
    ),
    (
        "iconography/map.json",
        include_str!("../../../../assets/content/iconography/map.json"),
    ),
    (
        "names/patterns.json",
        include_str!("../../../../assets/content/names/patterns.json"),
    ),
    (
        "names/syllables.json",
        include_str!("../../../../assets/content/names/syllables.json"),
    ),
    (
        "rules/biosphere.json",
        include_str!("../../../../assets/content/rules/biosphere.json"),
    ),
    (
        "rules/material.json",
        include_str!("../../../../assets/content/rules/material.json"),
    ),
    (
        "rules/naming.json",
        include_str!("../../../../assets/content/rules/naming.json"),
    ),
    (
        "schema/dataset.schema.json",
        include_str!("../../../../assets/content/schema/dataset.schema.json"),
    ),
    (
        "templates/breeds.json",
        include_str!("../../../../assets/content/templates/breeds.json"),
    ),
    (
        "templates/crops.json",
        include_str!("../../../../assets/content/templates/crops.json"),
    ),
    (
        "templates/goods.json",
        include_str!("../../../../assets/content/templates/goods.json"),
    ),
    (
        "templates/recipes.json",
        include_str!("../../../../assets/content/templates/recipes.json"),
    ),
    // 命名预设是可选的（JOB-0121），但内置包写了它，所以克隆内置包时这份文档也要跟着过去，
    // 否则新包的 manifest 会登记一份没被写出来的文件，读回来直接报「读不到」。
    (
        "templates/rulesets.json",
        include_str!("../../../../assets/content/templates/rulesets.json"),
    ),
    (
        "templates/species.json",
        include_str!("../../../../assets/content/templates/species.json"),
    ),
    (
        "templates/works.json",
        include_str!("../../../../assets/content/templates/works.json"),
    ),
    (
        "templates/world.json",
        include_str!("../../../../assets/content/templates/world.json"),
    ),
];

/// 内置内容包的条目表，按路径升序。
///
/// 校验与"复制内置包"都用它；它是本模块唯一知道内置包有哪些文件的地方。
pub(crate) fn embedded_pack_entries() -> Vec<(String, Vec<u8>)> {
    let mut entries: Vec<(String, Vec<u8>)> = EMBEDDED_FILES
        .iter()
        .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()))
        .collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries
}

/// 内容包根目录：应用数据目录下的 content-packs。
pub(crate) fn packs_root(data_dir: &Path) -> PathBuf {
    data_dir.join(CONTENT_PACKS_DIR)
}

/// 一个内容包的目录：content-packs/<pack_id>。
pub(crate) fn pack_root(data_dir: &Path, pack_id: &str) -> PathBuf {
    packs_root(data_dir).join(pack_id)
}

/// 校验 pack_id。
///
/// 字符集窄到只允许 ASCII 字母、数字、连字符与下划线，是为了让"目录名"这一件事同时满足
/// 三处要求：跨平台都能建（没有 Windows 保留字符）、不会和上级目录构成相对路径（连点都
/// 不允许）、在任何排序下都稳定（没有大小写折叠的语言学差异）。代价是作者不能给包起中文
/// 名字——这个代价明说出来，比让一个中文目录名在某个平台上解不出来要好。
fn validate_pack_id(pack_id: &str) -> Result<(), String> {
    if pack_id.is_empty() {
        return Err("内容包名不能为空".to_owned());
    }
    if pack_id.len() > PACK_ID_MAX_BYTES {
        return Err(format!(
            "内容包名 {} 有 {} 字节，超过 {} 字节的上限",
            pack_id,
            pack_id.len(),
            PACK_ID_MAX_BYTES
        ));
    }
    if !pack_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(format!(
            "内容包名 {} 只能包含 ASCII 字母、数字、连字符与下划线",
            pack_id
        ));
    }
    if is_reserved_device_name(pack_id) {
        return Err(format!(
            "内容包名 {} 是 Windows 保留的设备名，无法作为目录名",
            pack_id
        ));
    }
    Ok(())
}

/// 是否是 Windows 保留的设备名（含 COM1 到 COM9、LPT1 到 LPT9）。
fn is_reserved_device_name(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    if matches!(
        lowered.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
    ) {
        return true;
    }
    [("com", 1..=9_u32), ("lpt", 1..=9_u32)]
        .into_iter()
        .any(|(prefix, range)| {
            lowered
                .strip_prefix(prefix)
                .and_then(|rest| rest.parse::<u32>().ok())
                .is_some_and(|number| range.contains(&number))
        })
}

/// 把 pack_id 校验成 ApiError。
pub(crate) fn check_pack_id(pack_id: &str, correlation_id: &str) -> Result<(), ApiError> {
    validate_pack_id(pack_id).map_err(|message| {
        ApiError::invalid_argument(message, correlation_id)
            .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_ID }))
    })
}

/// 从 manifest.json 的模板重写一份清单：文件登记、content_hash、total_bytes 从字节现算。
///
/// 模板提供 format、fallback 这类"作者偏好"字段，调用方只覆盖与内容相关的几项。让一次
/// 重写同时决定 format，就会在"复制内置包"时悄悄改掉内置包的书写约定。
pub(crate) fn rewrite_manifest(
    template: &Value,
    entries: &[(String, Vec<u8>)],
    hash_scope: &str,
    schema_path: &str,
    dataset_version: Option<u32>,
) -> Result<String, String> {
    let Some(object) = template.as_object() else {
        return Err("内置的 manifest.json 模板不是 JSON 对象".to_owned());
    };

    let mut listed: Vec<ListedFile> = entries
        .iter()
        .filter(|(name, _)| name != MANIFEST_NAME)
        .map(|(name, bytes)| ListedFile {
            path: name.clone(),
            sha256: sha256_hex(bytes),
            bytes: bytes.len() as u64,
        })
        .collect();
    listed.sort_by(|left, right| left.path.cmp(&right.path));

    let content_hash = verify::compute_content_hash(&listed);
    let total_bytes: u64 = listed.iter().map(|file| file.bytes).sum();
    let files: Vec<Value> = listed
        .iter()
        .map(|file| {
            serde_json::json!({
                "path": file.path,
                "sha256": file.sha256,
                "bytes": file.bytes,
            })
        })
        .collect();

    let mut rewritten = object.clone();
    rewritten.insert("files".to_owned(), Value::Array(files));
    rewritten.insert("content_hash".to_owned(), Value::String(content_hash));
    rewritten.insert(
        "hash_scope".to_owned(),
        Value::String(hash_scope.to_owned()),
    );
    rewritten.insert(
        "schema_path".to_owned(),
        Value::String(schema_path.to_owned()),
    );
    rewritten.insert("total_bytes".to_owned(), Value::from(total_bytes));
    if let Some(version) = dataset_version {
        rewritten.insert("dataset_version".to_owned(), Value::from(version));
    }

    let mut text = serde_json::to_string_pretty(&Value::Object(rewritten))
        .map_err(|error| format!("重写 manifest.json 失败：{error}"))?;
    text.push('\n');
    Ok(text)
}

/// 空白内容包：只需要 13 份必需文档，不带 schema 与 iconography。
///
/// "空白"在这里不是空目录：world_content::load_from_dir 要求 13 份必需文档齐备，
/// 一个空目录根本不是一个内容包。所以空白包是最小可用包——必需文档取自内置包的字节，
/// 清单按这些字节重算，schema_path 留空，hash_scope 记成 listed_files（摘要覆盖的就是
/// 这份清单）。作者从这里开始改，改完重算摘要即可。
pub(crate) fn blank_pack_entries() -> Result<Vec<(String, Vec<u8>)>, String> {
    let embedded = embedded_pack_entries();
    let manifest_text = manifest_text(&embedded)?;
    let template: Value = serde_json::from_str(manifest_text)
        .map_err(|error| format!("内置的 manifest.json 不是合法 JSON：{error}"))?;

    let required: BTreeMap<&str, ()> = REQUIRED_DOCUMENTS.iter().map(|path| (*path, ())).collect();
    let mut kept: Vec<(String, Vec<u8>)> = embedded
        .into_iter()
        .filter(|(name, _)| name == MANIFEST_NAME || required.contains_key(name.as_str()))
        .collect();
    // REQUIRED_DOCUMENTS 把 manifest.json 也算在内，而 kept 里同样带着它，所以两边的
    // 数目可以直接对齐；只有非 manifest 的文档才需要逐个点名。
    let missing: Vec<&&str> = REQUIRED_DOCUMENTS
        .iter()
        .filter(|path| **path != MANIFEST_NAME)
        .filter(|path| !kept.iter().any(|(name, _)| name == *path))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "内置内容包缺少必需的文档：需要 {} 份，找不到的是 {:?}",
            REQUIRED_DOCUMENTS.len(),
            missing
        ));
    }

    let manifest = rewrite_manifest(&template, &kept, "listed_files", "", None)?;
    for (name, bytes) in &mut kept {
        if name == MANIFEST_NAME {
            *bytes = manifest.as_bytes().to_vec();
        }
    }
    kept.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(kept)
}

/// 取出 manifest.json 的文本；缺失或不是 UTF-8 都算读不出来。
fn manifest_text(entries: &[(String, Vec<u8>)]) -> Result<&str, String> {
    let Some((_, bytes)) = entries.iter().find(|(name, _)| name == MANIFEST_NAME) else {
        return Err("内容包里没有 manifest.json".to_owned());
    };
    std::str::from_utf8(bytes).map_err(|_| "内容包的 manifest.json 不是 UTF-8 文本".to_owned())
}

/// 读一个内容包声明的 dataset_version。
fn declared_dataset_version(entries: &[(String, Vec<u8>)]) -> Result<u32, String> {
    let listing = verify::parse_listing(manifest_text(entries)?)?;
    u32::try_from(listing.dataset_version).map_err(|_| {
        format!(
            "manifest.json 的 dataset_version 是 {}，超出 32 位整数范围",
            listing.dataset_version
        )
    })
}

/// 校验一个内容包的数据集版本是否与本 build 内置的数据集兼容。
///
/// 只比版本号、不做"接近就接受"的判断：内容模板的字段集合在不同 dataset_version 之间
/// 会增减，accepting 一个旧版本的包等于用一个缺字段的世界跑新代码，错误会推迟到几十个
/// tick 之后才以另一种形状暴露出来。
pub(crate) fn check_dataset_compatibility(
    dataset_version: u32,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let embedded = ContentPack::embedded().map_err(|error| {
        ApiError::internal(
            format!("内置内容包读不出来，无法判断数据集版本是否兼容：{error}"),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_UNREADABLE }))
    })?;
    let builtin = embedded.dataset_version().get();
    if dataset_version == builtin {
        return Ok(());
    }
    Err(ApiError::invalid_argument(
        format!(
            "内容包的 dataset_version 是 {dataset_version}，本 build 只接受 {builtin}；\
                 请在 {} 上重新导出这份包",
            builtin
        ),
        correlation_id,
    )
    .with_details(serde_json::json!({
        "reason": REASON_DATASET_VERSION_INCOMPATIBLE,
        "expected": builtin,
        "found": dataset_version,
    })))
}

/// 从一个内容包目录读条目表，逐条做路径安全与体量检查。
pub(crate) fn read_tree(root: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pending: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];

    while let Some((directory, prefix)) = pending.pop() {
        let listing = std::fs::read_dir(&directory)
            .map_err(|error| format!("目录 {} 读不出来：{error}", directory.display()))?;
        for entry in listing {
            let entry = entry
                .map_err(|error| format!("目录 {} 列不出条目：{error}", directory.display()))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(format!(
                    "目录 {} 里有不是 UTF-8 的文件名，内容包不接受这种名字",
                    directory.display()
                ));
            };
            let relative = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let metadata = std::fs::symlink_metadata(entry.path())
                .map_err(|error| format!("{} 的状态读不出来：{error}", relative))?;
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "内容包里不允许符号链接，{relative} 是链接；请换成真实文件"
                ));
            }
            if metadata.is_dir() {
                pending.push((entry.path(), relative));
                continue;
            }
            if !metadata.is_file() {
                return Err(format!("{relative} 既不是普通文件也不是目录，内容包不接受"));
            }
            paths::validate_relative(&relative).map_err(|rejection| rejection.message)?;
            paths::check_file_size(&relative, metadata.len())
                .map_err(|rejection| rejection.message)?;
            let bytes = std::fs::read(entry.path())
                .map_err(|error| format!("{relative} 读不出来：{error}"))?;
            entries.push((relative, bytes));
        }
    }

    paths::check_case_collisions(entries.iter().map(|(name, _)| name.as_str()))
        .map_err(|rejection| rejection.message)?;
    let total: u64 = entries.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    paths::check_total_size(total).map_err(|rejection| rejection.message)?;

    entries.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(entries)
}

/// 把一个内容包目录读成「路径 → 字节」（R50）。
///
/// 与导入走同一份 [`read_tree`]：路径安全、符号链接、大小写重名、总量上限都在那里判过。
/// 工具层（`worldctl content`）要的是条目表而不是解析后的结构，因为它要原样迁移 manifest，
/// 而不是把整包重写一遍。
pub fn read_pack_dir(directory: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    read_tree(directory)
}

/// 把条目表写进一个新目录（R50）。
///
/// 与导入导出共用 [`write_tree`]：每条相对路径都重新过一遍 `paths::validate_relative`。
pub fn write_pack_dir(directory: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), String> {
    write_tree(directory, entries)
}

/// 把条目表写进一个新目录。
///
/// 每条相对路径在这里再校验一次：调用方已经校验过了，但写盘是唯一会让"名字"变成"位置"
/// 的地方，让这一个函数自己保证不越界，就不必信任调用方的顺序。
pub(crate) fn write_tree(root: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), String> {
    std::fs::create_dir_all(root)
        .map_err(|error| format!("目录 {} 建不出来：{error}", root.display()))?;
    for (relative, bytes) in entries {
        paths::validate_relative(relative).map_err(|rejection| rejection.message)?;
        let destination = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("目录 {} 建不出来：{error}", parent.display()))?;
        }
        std::fs::write(&destination, bytes)
            .map_err(|error| format!("{relative} 写不进去：{error}"))?;
    }
    Ok(())
}

/// 一个正在安装的内容包目录：失败时整棵子树删掉。
pub(crate) struct PackInstall {
    root: PathBuf,
    armed: bool,
}

impl PackInstall {
    pub(crate) fn arm(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            armed: true,
        }
    }

    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PackInstall {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// 用 load_from_dir 读一个内容包目录，失败时给出中文说明。
fn pack_from_dir(root: &Path) -> Result<ContentPack, String> {
    ContentPack::load_from_dir(root).map_err(|error| format!("内容包结构不合法：{error}"))
}

/// 概要：清单说了什么。
fn summarize(pack_id: &str, pack: &ContentPack) -> ContentPackSummary {
    let manifest = pack.manifest();
    let total: u64 = manifest.files.iter().map(|file| file.bytes).sum();
    ContentPackSummary {
        pack_id: pack_id.to_owned(),
        dataset_version: pack.dataset_version().get(),
        content_hash: pack.content_hash().to_owned(),
        origin: match pack.content_origin() {
            ContentOrigin::User => "user".to_owned(),
            ContentOrigin::Builtin => "builtin".to_owned(),
        },
        file_count: manifest.files.len() as u32,
        total_bytes: total.to_string(),
    }
}

/// 详情：概要加上逐个文件的事实与刚刚做过的校验。
fn detail_from(
    pack_id: &str,
    pack: &ContentPack,
    entries: &[(String, Vec<u8>)],
) -> Result<ContentPackDetail, String> {
    let verification = verify::verify_entries(entries)?;
    let files: Vec<ContentPackFile> = verify::file_facts(entries);
    Ok(ContentPackDetail {
        summary: summarize(pack_id, pack),
        files,
        verification,
    })
}

/// 把一个目录条目表交给 zip 层写成归档。
fn archive_of(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    zip::write(entries)
}

/// 归档读入失败：中文说明加稳定原因码。
///
/// 两层原因要一起带出去：zip 层的原因码（deflate、zip64、CRC 不符）与路径层的原因码
/// （路径逃逸、大小写冲突、超出体量上限）是调用方唯一能机器判断的东西，而说明文字
/// 是给人看的。只留文字会把"这个包被恶意改过"和"这个包版本太新"混成同一个错误。
struct ArchiveRejection {
    message: String,
    reason: &'static str,
}

impl ArchiveRejection {
    fn new(message: impl Into<String>, reason: &'static str) -> Self {
        Self {
            message: message.into(),
            reason,
        }
    }
}

/// 读一个归档并逐条做路径安全与体量检查。
///
/// 顺序即安全属性：先确认整串字节是结构完整的 STORED 归档，再逐条拒绝不安全的名字，
/// 最后才让字节进入内存里的条目表。反过来的话，一条 "../x" 就已经在写盘路径上了。
fn entries_of_archive(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ArchiveRejection> {
    let archive = zip::read(bytes)
        .map_err(|error| ArchiveRejection::new(error.to_string(), error.reason()))?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(archive.len());
    for entry in archive {
        paths::validate_relative(&entry.name).map_err(|rejection| {
            ArchiveRejection::new(rejection.message, rejection.reason.as_str())
        })?;
        paths::check_file_size(&entry.name, entry.data.len() as u64).map_err(|rejection| {
            ArchiveRejection::new(rejection.message, rejection.reason.as_str())
        })?;
        entries.push((entry.name, entry.data));
    }
    paths::check_case_collisions(entries.iter().map(|(name, _)| name.as_str()))
        .map_err(|rejection| ArchiveRejection::new(rejection.message, rejection.reason.as_str()))?;
    let total: u64 = entries.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    paths::check_total_size(total)
        .map_err(|rejection| ArchiveRejection::new(rejection.message, rejection.reason.as_str()))?;
    if entries.is_empty() {
        return Err(ArchiveRejection::new(
            "归档里一个文件都没有，不是内容包",
            "malformed-archive",
        ));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(entries)
}

/// 列出内容包。
///
/// 读不出来的目录进 rejected，而不是让整次调用失败：一个坏包不该让 UI 看不到其余的好包。
pub fn list_packs(data_dir: &Path, correlation_id: &str) -> Result<ContentPackList, ApiError> {
    let root = packs_root(data_dir);
    let listing = match std::fs::read_dir(&root) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ContentPackList {
                packs: Vec::new(),
                rejected: Vec::new(),
            });
        }
        Err(error) => {
            return Err(ApiError::internal(
                format!("内容包目录 {} 读不出来：{error}", root.display()),
                correlation_id,
            ));
        }
    };

    let mut candidates: Vec<String> = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|error| {
            ApiError::internal(
                format!("内容包目录 {} 列不出条目：{error}", root.display()),
                correlation_id,
            )
        })?;
        let metadata = std::fs::symlink_metadata(entry.path()).map_err(|error| {
            ApiError::internal(
                format!("{} 的状态读不出来：{error}", entry.path().display()),
                correlation_id,
            )
        })?;
        if !metadata.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        candidates.push(name);
    }
    candidates.sort();

    let mut packs: Vec<ContentPackSummary> = Vec::with_capacity(candidates.len());
    let mut rejected: Vec<ContentPackRejection> = Vec::new();
    for pack_id in candidates {
        if let Err(message) = validate_pack_id(&pack_id) {
            rejected.push(ContentPackRejection { pack_id, message });
            continue;
        }
        let directory = pack_root(data_dir, &pack_id);
        // 先把目录读一遍再判：路径不安全、文件读不出来的包不该进列表，而 read_tree 正是
        // 那道闸门；条目本身这里用不上，列表只说「这个包是什么」。
        let outcome = read_tree(&directory)
            .and_then(|_| pack_from_dir(&directory).map(|pack| summarize(&pack_id, &pack)));
        match outcome {
            Ok(summary) => packs.push(summary),
            Err(message) => rejected.push(ContentPackRejection { pack_id, message }),
        }
    }

    Ok(ContentPackList { packs, rejected })
}

/// 读一个内容包的详情。
pub fn read_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let (pack, entries) = load_with_entries(data_dir, pack_id, correlation_id)?;
    detail_from(pack_id, &pack, &entries).map_err(|message| {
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

/// 只做摘要校验，不返回文件清单。
pub fn verify_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPackVerification, ApiError> {
    let (_, entries) = load_with_entries(data_dir, pack_id, correlation_id)?;
    verify::verify_entries(&entries).map_err(|message| {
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

/// 加载一个内容包，只做结构校验（dataset_version 的兼容判断留给调用方）。
pub(crate) fn load_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPack, ApiError> {
    let (pack, _) = load_with_entries(data_dir, pack_id, correlation_id)?;
    Ok(pack)
}

/// 加载一个内容包连同它的条目表。
fn load_with_entries(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<LoadedPack, ApiError> {
    check_pack_id(pack_id, correlation_id)?;
    let directory = pack_root(data_dir, pack_id);
    match std::fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(ApiError::invalid_argument(
                format!(
                    "{} 不是一个内容包目录；内容包必须是一个目录",
                    directory.display()
                ),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_UNREADABLE,
                "pack_id": pack_id,
            })));
        }
        Err(_) => {
            return Err(ApiError::invalid_argument(
                format!("内容包 {pack_id} 不存在"),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_UNKNOWN,
                "pack_id": pack_id,
            })));
        }
    }

    let entries = read_tree(&directory).map_err(|message| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 不可用：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })?;
    let pack = pack_from_dir(&directory).map_err(|message| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 不可用：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })?;
    Ok((pack, entries))
}

/// 创建一个内容包：复制内置包，或生成最小可用包。
pub fn create_pack(
    data_dir: &Path,
    request: &CreateContentPackRequest,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let pack_id = request.pack_id.as_str();
    check_pack_id(pack_id, correlation_id)?;

    let entries = match request.source.as_str() {
        "builtin" => embedded_pack_entries(),
        "blank" => blank_pack_entries().map_err(|message| {
            ApiError::internal(format!("最小可用内容包生成失败：{message}"), correlation_id)
                .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_UNREADABLE }))
        })?,
        other => {
            return Err(ApiError::invalid_argument(
                format!("未知的内容包来源 {other:?}；只接受 builtin 或 blank"),
                correlation_id,
            )
            .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_SOURCE })));
        }
    };

    let directory = pack_root(data_dir, pack_id);
    if directory.exists() {
        return Err(ApiError::invalid_argument(
            format!("内容包 {pack_id} 已经存在；要重建请先删除它"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_EXISTS,
            "pack_id": pack_id,
        })));
    }

    let mut install = PackInstall::arm(&directory);
    write_tree(&directory, &entries).map_err(|message| {
        ApiError::internal(
            format!("内容包 {pack_id} 写不进去：{message}"),
            correlation_id,
        )
    })?;
    let pack = pack_from_dir(&directory).map_err(|message| {
        ApiError::invalid_argument(
            format!("刚写出的内容包 {pack_id} 读不回来：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })?;
    let detail = detail_from(pack_id, &pack, &entries).map_err(|message| {
        ApiError::invalid_argument(
            format!("刚写出的内容包 {pack_id} 校验不通过：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })?;
    install.disarm();
    Ok(detail)
}

/// 删除一个内容包。
///
/// 删除不做结构校验：一个坏包正是最该被删掉的那种。概要尽量给出——读得出来就给真值，
/// 读不出来就留下空摘要（content_hash 为空、dataset_version 为 0），并照样删掉。
pub fn delete_pack(
    data_dir: &Path,
    pack_id: &str,
    correlation_id: &str,
) -> Result<ContentPackSummary, ApiError> {
    check_pack_id(pack_id, correlation_id)?;
    let directory = pack_root(data_dir, pack_id);
    match std::fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(ApiError::invalid_argument(
                format!(
                    "{} 不是一个内容包目录，拒绝删除；内容包只以目录形式存在",
                    directory.display()
                ),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_UNKNOWN,
                "pack_id": pack_id,
            })));
        }
        Err(_) => {
            return Err(ApiError::invalid_argument(
                format!("内容包 {pack_id} 不存在"),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_UNKNOWN,
                "pack_id": pack_id,
            })));
        }
    }

    // 同上：删除只看目录结构可不可读，摘要只是顺手给出来的信息。
    let summary = match read_tree(&directory)
        .and_then(|_| pack_from_dir(&directory).map(|pack| summarize(pack_id, &pack)))
    {
        Ok(summary) => summary,
        Err(_) => ContentPackSummary {
            pack_id: pack_id.to_owned(),
            dataset_version: 0,
            content_hash: String::new(),
            origin: "user".to_owned(),
            file_count: 0,
            total_bytes: "0".to_owned(),
        },
    };

    std::fs::remove_dir_all(&directory).map_err(|error| {
        ApiError::internal(format!("内容包 {pack_id} 删不掉：{error}"), correlation_id)
    })?;
    Ok(summary)
}

/// 从一个归档导入内容包。
///
/// pack_id 缺省时取归档文件名去掉扩展名：导出再导入一份包不需要作者重新起名字。
pub fn import_pack(
    data_dir: &Path,
    archive: &Path,
    pack_id: Option<&str>,
    correlation_id: &str,
) -> Result<ContentPackDetail, ApiError> {
    let derived = match pack_id {
        Some(text) => text.to_owned(),
        None => archive
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned)
            .ok_or_else(|| {
                ApiError::invalid_argument(
                    format!(
                        "归档 {} 的文件名推不出内容包名，请显式给出 pack_id",
                        archive.display()
                    ),
                    correlation_id,
                )
                .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_ID }))
            })?,
    };
    check_pack_id(&derived, correlation_id)?;

    let directory = pack_root(data_dir, &derived);
    if directory.exists() {
        return Err(ApiError::invalid_argument(
            format!("内容包 {derived} 已经存在；要重建请先删除它"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_EXISTS,
            "pack_id": derived,
        })));
    }

    let metadata = std::fs::metadata(archive).map_err(|error| {
        ApiError::invalid_argument(
            format!("归档 {} 读不出来：{error}", archive.display()),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_UNREADABLE }))
    })?;
    let limit = MAX_TOTAL_BYTES.saturating_add(ARCHIVE_HEADROOM);
    if metadata.len() > limit {
        return Err(ApiError::invalid_argument(
            format!(
                "归档 {} 有 {} 字节，超过 {} 字节的上限",
                archive.display(),
                metadata.len(),
                limit
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": "too-large" })));
    }

    let bytes = std::fs::read(archive).map_err(|error| {
        ApiError::invalid_argument(
            format!("归档 {} 读不出来：{error}", archive.display()),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_UNREADABLE }))
    })?;

    let entries = entries_of_archive(&bytes).map_err(|rejection| {
        ApiError::invalid_argument(
            format!(
                "归档 {} 不是可用的内容包：{}",
                archive.display(),
                rejection.message
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": rejection.reason }))
    })?;

    let verification = verify::verify_entries(&entries).map_err(|message| {
        ApiError::invalid_argument(
            format!("归档 {} 不是可用的内容包：{message}", archive.display()),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_UNREADABLE }))
    })?;
    if !verification.matches {
        return Err(ApiError::invalid_argument(
            format!(
                "归档 {} 的内容与它自己的 manifest.json 对不上：{}",
                archive.display(),
                verification.problems.join("；")
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_HASH_MISMATCH,
            "problems": verification.problems,
        })));
    }

    let dataset_version = declared_dataset_version(&entries).map_err(|message| {
        ApiError::invalid_argument(
            format!("归档 {} 不是可用的内容包：{message}", archive.display()),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_CONTENT_PACK_UNREADABLE }))
    })?;
    check_dataset_compatibility(dataset_version, correlation_id)?;

    // R50：格式版本比本构建旧时先迁移，再落盘。迁移只动 manifest.json 的两个键，
    // `content_hash` 覆盖的是被登记的文件、不含 manifest 自己，所以迁移后摘要仍成立；
    // 仍重算一遍是因为「不假设」比「推理正确」便宜。
    let entries = match migrate::migrate_entries(&entries) {
        Ok(report) if !report.steps.is_empty() => {
            let verification = verify::verify_entries(&report.entries).map_err(|message| {
                ApiError::invalid_argument(
                    format!(
                        "归档 {} 迁移到格式 {} 之后与自己的 manifest.json 对不上：{message}",
                        archive.display(),
                        report.to
                    ),
                    correlation_id,
                )
                .with_details(serde_json::json!({ "reason": REASON_CONTENT_HASH_MISMATCH }))
            })?;
            if !verification.matches {
                return Err(ApiError::invalid_argument(
                    format!(
                        "归档 {} 迁移到格式 {} 之后校验不通过：{}",
                        archive.display(),
                        report.to,
                        verification.problems.join("；")
                    ),
                    correlation_id,
                )
                .with_details(serde_json::json!({
                    "reason": REASON_CONTENT_HASH_MISMATCH,
                    "problems": verification.problems,
                })));
            }
            report.entries
        }
        Ok(_) => entries,
        Err(error) => {
            return Err(ApiError::invalid_argument(
                format!(
                    "归档 {} 的格式版本没法迁移到本 build 支持的 {}：{}",
                    archive.display(),
                    migrate::PACK_FORMAT_VERSION,
                    error.name()
                ),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_FORMAT,
                "code": error.code(),
            })));
        }
    };

    let mut install = PackInstall::arm(&directory);
    write_tree(&directory, &entries).map_err(|message| {
        ApiError::internal(
            format!("内容包 {derived} 写不进去：{message}"),
            correlation_id,
        )
    })?;
    let pack = pack_from_dir(&directory).map_err(|message| {
        ApiError::invalid_argument(
            format!("刚导入的内容包 {derived} 读不回来：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": derived,
        }))
    })?;

    // R50：能力是声明不是授权。这个包写了自己的规则却没被授予 `rules`，就整包拒绝——
    // 否则「能力清单」只是注释，作者以为写不写都一样。
    let declaration = migrate::read_format(&entries).map_err(|error| {
        ApiError::invalid_argument(
            format!(
                "刚导入的内容包 {derived} 的格式声明读不出来：{}",
                error.name()
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_FORMAT,
            "pack_id": derived,
        }))
    })?;
    let material_rules_present =
        pack.material_rules().rules != world_content::RulesSection::default();
    migrate::check_rules_capability(&declaration, material_rules_present, pack.rulesets().len())
        .map_err(|error| {
            ApiError::invalid_argument(
                format!(
                    "内容包 {derived} 声明了世界规则，但没有被授予 rules 能力；\
                 在 manifest.json 的 capabilities 里加上 \"rules\" 再导入"
                ),
                correlation_id,
            )
            .with_details(serde_json::json!({
                "reason": REASON_CONTENT_PACK_CAPABILITY,
                "code": error.code(),
                "pack_id": derived,
            }))
        })?;
    let detail = detail_from(&derived, &pack, &entries).map_err(|message| {
        ApiError::invalid_argument(
            format!("刚导入的内容包 {derived} 校验不通过：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": derived,
        }))
    })?;
    install.disarm();
    Ok(detail)
}

/// 把一个内容包导出成归档。
///
/// 导出前必须自己先校验一遍：导出一份摘要对不上的包，等于把"已经坏了"这件事复制到
/// 另一台机器上，而且到时候没人知道是谁弄坏的。
pub fn export_pack(
    data_dir: &Path,
    pack_id: &str,
    destination: &Path,
    correlation_id: &str,
) -> Result<ContentPackArchiveReport, ApiError> {
    let (pack, entries) = load_with_entries(data_dir, pack_id, correlation_id)?;
    let verification = verify::verify_entries(&entries).map_err(|message| {
        ApiError::invalid_argument(
            format!("内容包 {pack_id} 不可用：{message}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_PACK_UNREADABLE,
            "pack_id": pack_id,
        }))
    })?;
    if !verification.matches {
        return Err(ApiError::invalid_argument(
            format!(
                "内容包 {pack_id} 的内容与它的 manifest.json 对不上，拒绝导出：{}",
                verification.problems.join("；")
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_CONTENT_HASH_MISMATCH,
            "problems": verification.problems,
        })));
    }

    if destination.exists() {
        return Err(ApiError::invalid_argument(
            format!(
                "导出目标 {} 已经存在；覆盖会毁掉上一个文件，请换一个名字",
                destination.display()
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_DESTINATION_EXISTS })));
    }
    if let Some(parent) = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            ApiError::invalid_argument(
                format!("目录 {} 建不出来：{error}", parent.display()),
                correlation_id,
            )
        })?;
    }

    let archive = archive_of(&entries);
    std::fs::write(destination, &archive).map_err(|error| {
        ApiError::internal(
            format!("归档 {} 写不进去：{error}", destination.display()),
            correlation_id,
        )
    })?;

    Ok(ContentPackArchiveReport {
        pack_id: pack_id.to_owned(),
        archive_path: destination.display().to_string(),
        file_count: entries.len() as u32,
        bytes_written: archive.len().to_string(),
        content_hash: pack.content_hash().to_owned(),
        correlation_id: correlation_id.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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

    /// 把一组条目打成归档并写到临时目录里。
    fn write_archive(path: &Path, entries: &[(String, Vec<u8>)]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建导出目录");
        }
        std::fs::write(path, zip::write(entries)).expect("写归档");
    }

    /// 从内置包出发，把每个文档与清单的 dataset_version 都改成指定值。
    ///
    /// 只改清单会先被"文档与清单版本不一致"挡下来，那样测不到兼容性判断本身。
    fn clone_with_dataset_version(version: u32) -> Vec<(String, Vec<u8>)> {
        let base = embedded_pack_entries();
        let template_text = manifest_text(&base).expect("内置包有 manifest");
        let template: Value = serde_json::from_str(template_text).expect("内置 manifest 是 JSON");

        let mut documents: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, bytes) in &base {
            if name == MANIFEST_NAME {
                continue;
            }
            let mut value: Value = serde_json::from_slice(bytes).expect("文档是 JSON");
            if value.get("dataset_version").is_some() {
                value["dataset_version"] = Value::from(version);
            }
            documents.push((
                name.clone(),
                serde_json::to_vec_pretty(&value).expect("序列化文档"),
            ));
        }

        let manifest = rewrite_manifest(
            &template,
            &documents,
            "json_data_and_schema",
            "schema/dataset.schema.json",
            Some(version),
        )
        .expect("重写清单");
        documents.push((MANIFEST_NAME.to_owned(), manifest.into_bytes()));
        documents.sort_by(|left, right| left.0.cmp(&right.0));
        documents
    }

    #[test]
    fn cloning_the_builtin_pack_reproduces_the_embedded_content_hash() {
        let data = TempDataDir::new("content-clone");
        let request = CreateContentPackRequest {
            pack_id: "studio-builtin".to_owned(),
            source: "builtin".to_owned(),
        };
        let detail = create_pack(data.path(), &request, "corr-clone").expect("复制内置包");

        let embedded = ContentPack::embedded().expect("内置包可读");
        assert_eq!(
            detail.summary.content_hash,
            embedded.content_hash(),
            "复制出来的包必须与内置包同摘要"
        );
        assert_eq!(detail.summary.file_count, 15, "内置包登记 15 个文件");
        assert_eq!(detail.summary.dataset_version, 1);
        assert_eq!(detail.summary.origin, "user", "从目录读出来的包来源是 user");
        assert!(
            detail.verification.matches,
            "复制出来的包必须自洽，问题是 {:?}",
            detail.verification.problems
        );
        assert_eq!(
            detail.verification.declared_content_hash,
            detail.verification.actual_content_hash
        );
        assert_eq!(detail.files.len(), 16, "15 个登记文件加 manifest.json 本身");

        // 目录真的能过 load_from_dir，而不只是我们自己的校验。
        let loaded = ContentPack::load_from_dir(&pack_root(data.path(), "studio-builtin"))
            .expect("目录能过内容包内核的结构校验");
        assert_eq!(loaded.content_hash(), embedded.content_hash());
        assert_eq!(loaded.content_origin(), ContentOrigin::User);
    }

    #[test]
    fn a_blank_pack_is_the_minimal_pack_that_the_kernel_can_load() {
        let data = TempDataDir::new("content-blank");
        let request = CreateContentPackRequest {
            pack_id: "blank".to_owned(),
            source: "blank".to_owned(),
        };
        let detail = create_pack(data.path(), &request, "corr-blank").expect("生成最小包");

        assert_eq!(
            detail.summary.file_count, 12,
            "最小包只登记 12 份必需文档：13 份 REQUIRED_DOCUMENTS 里有 1 份就是 manifest.json              自己，它不登记自己"
        );
        assert_eq!(detail.summary.dataset_version, 1, "版本沿用内置包");
        assert!(
            detail.verification.matches,
            "最小包必须自洽，问题是 {:?}",
            detail.verification.problems
        );
        assert_eq!(
            detail.verification.listing_content_hash,
            detail.verification.declared_content_hash
        );

        let directory = pack_root(data.path(), "blank");
        let loaded = ContentPack::load_from_dir(&directory).expect("最小包能被内核读进来");
        assert_eq!(loaded.manifest().schema_path, "", "最小包不带 schema");
        assert_eq!(loaded.manifest().hash_scope, "listed_files");
        assert!(
            !directory.join("schema/dataset.schema.json").exists(),
            "最小包不该带 schema 文件"
        );
        assert_ne!(
            loaded.content_hash(),
            ContentPack::embedded().expect("内置包").content_hash(),
            "最小包的摘要与内置包不同"
        );
    }

    #[test]
    fn an_exported_pack_imports_back_with_the_same_digest() {
        let data = TempDataDir::new("content-roundtrip");
        let created = create_pack(
            data.path(),
            &CreateContentPackRequest {
                pack_id: "source".to_owned(),
                source: "builtin".to_owned(),
            },
            "corr-export",
        )
        .expect("先建一个包");

        let archive = data.path().join("out").join("source.zip");
        let report = export_pack(data.path(), "source", &archive, "corr-export").expect("导出");
        assert_eq!(
            report.file_count, 16,
            "归档里是 15 个登记文件加 manifest.json"
        );
        assert_eq!(report.content_hash, created.summary.content_hash);
        assert!(archive.exists());
        assert_eq!(
            std::fs::metadata(&archive)
                .expect("归档存在")
                .len()
                .to_string(),
            report.bytes_written,
            "报告里的字节数就是盘上的字节数"
        );

        let imported = import_pack(data.path(), &archive, Some("restored"), "corr-import")
            .expect("再导入回来");
        assert_eq!(imported.summary.content_hash, created.summary.content_hash);
        assert!(imported.verification.matches);
        assert_eq!(imported.summary.file_count, 15);
        assert!(
            ContentPack::load_from_dir(&pack_root(data.path(), "restored")).is_ok(),
            "导入的包同样要能过内核的结构校验"
        );

        // 缺省 pack_id 时取归档文件名。
        let renamed = data.path().join("out").join("from-stem.zip");
        std::fs::copy(&archive, &renamed).expect("复制归档");
        let derived = import_pack(data.path(), &renamed, None, "corr-stem").expect("按文件名导入");
        assert_eq!(derived.summary.pack_id, "from-stem");
    }

    #[test]
    fn a_deflated_entry_is_refused_instead_of_being_inflated() {
        let data = TempDataDir::new("content-deflate");
        let entries = embedded_pack_entries();

        // 把每个条目的 method 字段改成 8（deflate），模拟"别人压过再发过来的包"。
        let mut archive = zip::write(&entries);
        let mut index = 0;
        while index + 4 <= archive.len() {
            let signature =
                u32::from_le_bytes(archive[index..index + 4].try_into().expect("四字节签名"));
            match signature {
                0x0403_4b50 => {
                    archive[index + 8..index + 10].copy_from_slice(&8u16.to_le_bytes());
                    index += 30;
                }
                0x0201_4b50 => {
                    archive[index + 10..index + 12].copy_from_slice(&8u16.to_le_bytes());
                    index += 46;
                }
                0x0605_4b50 => break,
                _ => index += 1,
            }
        }

        let path = data.path().join("deflated.zip");
        std::fs::write(&path, &archive).expect("写归档");
        let error = import_pack(data.path(), &path, Some("deflated"), "corr-deflate")
            .expect_err("deflate 条目必须被拒绝");
        assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
        assert!(
            error.message.contains("unsupported-compression") || error.message.contains("压缩"),
            "错误文案要点明是压缩方式不受支持，实际是 {}",
            error.message
        );
        assert!(
            !pack_root(data.path(), "deflated").exists(),
            "被拒绝的导入不能留下目录"
        );
    }

    #[test]
    fn an_entry_that_escapes_the_pack_directory_is_refused() {
        let data = TempDataDir::new("content-slip");
        let mut entries = embedded_pack_entries();
        entries.push(("../escaped.json".to_owned(), b"{}".to_vec()));

        let path = data.path().join("slip.zip");
        write_archive(&path, &entries);

        let error = import_pack(data.path(), &path, Some("slip"), "corr-slip")
            .expect_err("越界条目必须被拒绝");
        assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
        assert_eq!(reason_of(&error), "path-escape", "拒绝原因是路径逃逸");
        assert!(
            !pack_root(data.path(), "slip").exists(),
            "被拒绝的导入不能建目录"
        );
        assert!(
            !data.path().join("escaped.json").exists(),
            "更不能把文件写到包目录之外"
        );
    }

    #[test]
    fn an_incompatible_dataset_version_is_refused_before_the_pack_is_written() {
        let data = TempDataDir::new("content-version");
        let entries = clone_with_dataset_version(999);

        // 先证明这份包在结构上是合法的：唯一的问题是版本号。
        let probe = data.path().join("probe");
        write_tree(&probe, &entries).expect("写探针目录");
        assert!(
            ContentPack::load_from_dir(&probe).is_ok(),
            "结构本身合法，兼容性判断才是这次要测的那一关"
        );

        let path = data.path().join("bumped.zip");
        write_archive(&path, &entries);
        let error = import_pack(data.path(), &path, Some("bumped"), "corr-version")
            .expect_err("不兼容的数据集版本必须被拒绝");
        assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
        assert_eq!(reason_of(&error), REASON_DATASET_VERSION_INCOMPATIBLE);
        assert!(
            !pack_root(data.path(), "bumped").exists(),
            "版本不兼容时不能落盘"
        );
    }

    #[test]
    fn a_pack_whose_bytes_do_not_match_its_manifest_is_refused() {
        let data = TempDataDir::new("content-mismatch");
        let mut entries = embedded_pack_entries();
        let position = entries
            .iter()
            .position(|(name, _)| name == "names/syllables.json")
            .expect("内置包有音节表");
        entries[position].1.push(b' ');

        let path = data.path().join("tampered.zip");
        write_archive(&path, &entries);
        let error = import_pack(data.path(), &path, Some("tampered"), "corr-mismatch")
            .expect_err("字节与清单对不上必须被拒绝");
        assert_eq!(reason_of(&error), REASON_CONTENT_HASH_MISMATCH);
        assert!(
            !pack_root(data.path(), "tampered").exists(),
            "摘要不一致时不能落盘"
        );
    }

    #[test]
    fn listing_reports_a_broken_pack_instead_of_failing_the_call() {
        let data = TempDataDir::new("content-list");
        create_pack(
            data.path(),
            &CreateContentPackRequest {
                pack_id: "good".to_owned(),
                source: "blank".to_owned(),
            },
            "corr-list",
        )
        .expect("建一个好包");
        create_pack(
            data.path(),
            &CreateContentPackRequest {
                pack_id: "broken".to_owned(),
                source: "blank".to_owned(),
            },
            "corr-list",
        )
        .expect("再建一个包");
        std::fs::remove_file(pack_root(data.path(), "broken").join(MANIFEST_NAME))
            .expect("删掉坏包的清单");

        let listing = list_packs(data.path(), "corr-list").expect("列表本身不能失败");
        assert_eq!(listing.packs.len(), 1);
        assert_eq!(listing.packs[0].pack_id, "good");
        assert_eq!(listing.rejected.len(), 1);
        assert_eq!(listing.rejected[0].pack_id, "broken");
        assert!(
            !listing.rejected[0].message.is_empty(),
            "拒绝理由要写给人看，不能是空的"
        );
    }

    #[test]
    fn pack_ids_must_stay_single_safe_components() {
        let data = TempDataDir::new("content-ids");
        for pack_id in ["../escape", "with/slash", "", "CON", "com1", "a b"] {
            let request = CreateContentPackRequest {
                pack_id: pack_id.to_owned(),
                source: "blank".to_owned(),
            };
            let error =
                create_pack(data.path(), &request, "corr-id").expect_err("不合规的包名必须被拒绝");
            assert_eq!(
                reason_of(&error),
                REASON_CONTENT_PACK_ID,
                "包名 {pack_id:?} 的拒绝原因应该是 invalid-pack-id"
            );
        }
        assert!(
            !packs_root(data.path()).exists(),
            "全部被拒绝时一个目录都不该建"
        );
    }

    #[test]
    fn exporting_refuses_to_overwrite_an_existing_archive() {
        let data = TempDataDir::new("content-overwrite");
        create_pack(
            data.path(),
            &CreateContentPackRequest {
                pack_id: "source".to_owned(),
                source: "blank".to_owned(),
            },
            "corr-overwrite",
        )
        .expect("建包");
        let archive = data.path().join("taken.zip");
        std::fs::write(&archive, b"not a pack").expect("先占住目标文件");

        let error = export_pack(data.path(), "source", &archive, "corr-overwrite")
            .expect_err("目标已存在时必须拒绝");
        assert_eq!(reason_of(&error), REASON_DESTINATION_EXISTS);
        assert_eq!(
            std::fs::read(&archive).expect("目标文件还在"),
            b"not a pack",
            "拒绝之后原文件一个字节都不能变"
        );
    }

    #[test]
    fn deleting_a_pack_removes_its_directory_and_describes_what_was_there() {
        let data = TempDataDir::new("content-delete");
        let created = create_pack(
            data.path(),
            &CreateContentPackRequest {
                pack_id: "gone".to_owned(),
                source: "blank".to_owned(),
            },
            "corr-delete",
        )
        .expect("建包");

        let summary = delete_pack(data.path(), "gone", "corr-delete").expect("删包");
        assert_eq!(summary.pack_id, "gone");
        assert_eq!(summary.content_hash, created.summary.content_hash);
        assert_eq!(summary.file_count, 12);
        assert!(!pack_root(data.path(), "gone").exists());
        assert!(
            list_packs(data.path(), "corr-delete")
                .expect("列表")
                .packs
                .is_empty()
        );

        let error = delete_pack(data.path(), "gone", "corr-delete").expect_err("删第二次要报错");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_UNKNOWN);
    }

    #[test]
    fn a_symlink_inside_a_pack_is_refused() {
        let data = TempDataDir::new("content-symlink");
        let directory = pack_root(data.path(), "linked");
        write_tree(&directory, &blank_pack_entries().expect("最小包条目")).expect("写包");
        let target = data.path().join("outside.json");
        std::fs::write(&target, b"{}").expect("写外部文件");

        // Windows 上建符号链接要么要开发者模式、要么要管理员权限；建不出来就跳过，
        // 而不是让测试假装通过。
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&target, directory.join("linked.json"));
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&target, directory.join("linked.json"));
        if linked.is_err() {
            return;
        }

        let error =
            read_pack(data.path(), "linked", "corr-symlink").expect_err("包里的符号链接必须被拒绝");
        assert!(
            error.message.contains("符号链接"),
            "错误文案要说清是链接的问题，实际是 {}",
            error.message
        );
    }

    /// 从内置包出发，改 manifest 的顶层对象，再按新的清单重算摘要。
    fn clone_with_manifest_edit(
        edit: impl FnOnce(&mut serde_json::Map<String, Value>),
    ) -> Vec<(String, Vec<u8>)> {
        let base = embedded_pack_entries();
        let text = manifest_text(&base).expect("内置包有 manifest");
        let mut template: Value = serde_json::from_str(text).expect("内置 manifest 是 JSON");
        edit(template.as_object_mut().expect("manifest 是对象"));

        let documents: Vec<(String, Vec<u8>)> = base
            .into_iter()
            .filter(|(name, _)| name != MANIFEST_NAME)
            .collect();
        let manifest = rewrite_manifest(
            &template,
            &documents,
            "json_data_and_schema",
            "schema/dataset.schema.json",
            Some(1),
        )
        .expect("重写清单");
        let mut out = documents;
        out.push((MANIFEST_NAME.to_owned(), manifest.into_bytes()));
        out.sort_by(|left, right| left.0.cmp(&right.0));
        out
    }

    /// R50：没有 format_version 的旧包在导入时被迁移到当前格式，而不是被拒绝。
    #[test]
    fn an_old_format_pack_is_migrated_on_import() {
        let data = TempDataDir::new("content-migrate");
        let entries = clone_with_manifest_edit(|object| {
            object.remove("format_version");
            object.remove("capabilities");
        });
        let declared = migrate::read_format(&entries).expect("旧包读得出格式");
        assert_eq!(declared.format_version, 1);
        assert!(declared.needs_migration());

        let archive = data.path().join("old.zip");
        write_archive(&archive, &entries);
        let detail = import_pack(data.path(), &archive, Some("old"), "corr-migrate")
            .expect("旧格式包迁移后应当导入成功");
        assert_eq!(detail.summary.pack_id, "old");

        // 落盘的是迁移后的 manifest：格式 2、能力齐全、内容摘要没变。
        let directory = pack_root(data.path(), "old");
        let written = std::fs::read_to_string(directory.join(MANIFEST_NAME)).expect("读 manifest");
        let object: Value = serde_json::from_str(&written).expect("manifest 是 JSON");
        assert_eq!(object.get("format_version"), Some(&Value::from(2)));
        assert_eq!(
            object.get("capabilities"),
            Some(&serde_json::json!(["content", "rules"]))
        );
        assert_eq!(
            object.get("content_hash").and_then(Value::as_str),
            Some(detail.summary.content_hash.as_str())
        );
    }

    /// R50：声明了规则却没被授予 `rules` 的包整包拒绝。
    #[test]
    fn a_pack_that_declares_rules_without_the_rules_capability_is_refused() {
        let data = TempDataDir::new("content-capability");
        let entries = clone_with_manifest_edit(|object| {
            object.insert("capabilities".to_owned(), serde_json::json!(["content"]));
        });
        let archive = data.path().join("content-only.zip");
        write_archive(&archive, &entries);

        let error = import_pack(
            data.path(),
            &archive,
            Some("content-only"),
            "corr-capability",
        )
        .expect_err("写了规则却没有 rules 能力，必须拒绝");
        assert_eq!(reason_of(&error), REASON_CONTENT_PACK_CAPABILITY);
        assert!(
            !pack_root(data.path(), "content-only").exists(),
            "拒绝之后不能留下半个包"
        );
    }
}
