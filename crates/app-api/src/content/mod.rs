//! 自定义内容包（JOB-0105）。
//!
//! # 内容包放在哪里
//!
//! 用户导入的内容包住在应用数据目录下的 content-packs/<pack_id>/，与 worlds/、agent/
//! 平级（见 world_store::layout::CONTENT_PACKS_DIR）。一个包就是一个目录，目录里是
//! manifest.json 加它登记的那些文件，与仓库里的 assets/content/ 同构——所以
//! world_content::load_from_dir 能直接读它，不需要第二套解析器。
//!
//! 内容包的身份只有一个来源：目录名。内置 manifest 没有 id 或 name 字段，凭空造一个
//! 「显示名」只会让目录名和显示名两处都要维护、两处都可能是假的，所以 pack_id 就是
//! 目录名，也就是唯一标识。
//!
//! # 三层校验
//!
//! 导入一份包要过三关，顺序即安全属性：
//!
//! 1. 路径安全（crate::export::paths）：每条相对路径必须落在包目录之内，不允许绝对路径、
//!    反斜杠、点段、Windows 设备名，也不允许只差大小写的重名——这一关挡的是 zip-slip 与
//!    在大小写不敏感的文件系统上互相覆盖的解包。
//! 2. 清单自洽与字节一致（crate::content::verify）：按 manifest.files 重算一遍包级摘要，
//!    再用真实字节重算一遍，两层都对上才算一致。
//! 3. 结构可读（world_content::load_from_dir）：13 份必需文档齐备、每个文档的
//!    dataset_version 与 manifest 一致、模板之间引用得通。
//!
//! 三关都过了才落到盘上；任何一关失败都整包拒绝，不留半个包。
//!
//! # 只支持 STORED
//!
//! 归档格式是 zip，但只接受 method 0（STORED，不压缩）的条目，遇到 deflate 明确报错。
//! 这是本单的刻意选择：解压要引入 deflate 实现和一个新的攻击面（解压炸弹、滑动窗口越界），
//! 而内容包是几百 KB 的 JSON，不压缩也完全够用。写入侧同理，只写 STORED，于是同一份代码
//! 读自己写的包不需要任何协商。

mod documents;
mod migrate;
mod rules;
mod store;
mod verify;
mod zip;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use documents::{read_pack_file, write_pack_file};
pub(crate) use store::{check_dataset_compatibility, load_pack};
pub use store::{
    create_pack, delete_pack, export_pack, import_pack, list_packs, read_pack, read_pack_dir,
    verify_pack, write_pack_dir,
};
// R50：内容包格式版本、迁移链与能力清单。
pub use migrate::{
    CAPABILITIES_KEY, Capability, CapabilityError, FORMAT_VERSION_KEY, FormatDeclaration,
    MIGRATIONS, Migration, MigrationError, MigrationReport, PACK_FORMAT_VERSION, capabilities_text,
    check_rules_capability, content_hash_of, dataset_version_of, migrate_entries,
    read_capabilities, read_format, summarise as summarise_pack_format,
};
// R50：规则集编译。搬运仍只有 `materialise::world_rules_from_sections` 一份实现。
pub use rules::{
    COVERED_FIELDS, CompilePackError, CompiledRules, FieldOrigin, PackCompilation,
    RuleCompileError, RuleLayer, RuleOrigin, compile_pack, compile_pack_strict, compile_rules,
    compile_rules_strict,
};

/// 导入或创建时 pack_id 允许的最大字节数。
///
/// 一个目录名 64 字节足够表达作者想表达的一切，同时让「路径太长」这种平台错误不可能出现。
pub(crate) const PACK_ID_MAX_BYTES: usize = 64;

/// 包级校验不通过。
pub(crate) const REASON_CONTENT_HASH_MISMATCH: &str = "content-hash-mismatch";
/// 包里的 dataset_version 与本 build 内置的数据集不兼容。
pub(crate) const REASON_DATASET_VERSION_INCOMPATIBLE: &str = "dataset-version-incompatible";
/// 内容包目录存在但读不出来（目录缺失、结构不合法、文件缺失）。
pub(crate) const REASON_CONTENT_PACK_UNREADABLE: &str = "content-pack-unreadable";
/// 同名内容包已经存在。
pub(crate) const REASON_CONTENT_PACK_EXISTS: &str = "content-pack-exists";
/// 要读、要删的内容包不存在。
pub(crate) const REASON_CONTENT_PACK_UNKNOWN: &str = "unknown-content-pack";
/// pack_id 不合规（空、太长、含不允许的字符、Windows 设备名）。
pub(crate) const REASON_CONTENT_PACK_ID: &str = "invalid-pack-id";
/// create_pack 的 source 不是内置包也不是空白。
pub(crate) const REASON_CONTENT_PACK_SOURCE: &str = "unknown-pack-source";
/// 目标文件或目录已经存在，不覆盖。
pub(crate) const REASON_DESTINATION_EXISTS: &str = "destination-exists";
/// 文档路径不是包内的合法相对路径（绝对路径、反斜杠、点段、设备名、越界）。
pub(crate) const REASON_CONTENT_PACK_PATH: &str = "invalid-pack-path";
/// 包内没有这份文档；只改已经存在、且已经登记在清单里的文件。
pub(crate) const REASON_CONTENT_PACK_FILE_UNKNOWN: &str = "unknown-pack-file";
/// 文档超过单个文件的体量上限。
pub(crate) const REASON_CONTENT_PACK_FILE_TOO_LARGE: &str = "pack-file-too-large";
/// 这份文档不是 UTF-8 文本，不能当文本编辑。
pub(crate) const REASON_CONTENT_PACK_FILE_NOT_TEXT: &str = "pack-file-not-utf8";
/// 提交的内容不是合法 JSON。
pub(crate) const REASON_CONTENT_PACK_FILE_JSON: &str = "invalid-pack-json";
/// 提交的内容过不了 world-content 的结构 / 物质 / 配方图校验。
pub(crate) const REASON_CONTENT_PACK_FILE_REJECTED: &str = "pack-content-rejected";
/// manifest.json 由工具重算，不接受直接编辑。
pub(crate) const REASON_CONTENT_PACK_MANIFEST_READ_ONLY: &str = "pack-manifest-read-only";
/// 保存时带了「打开时的摘要」，但与盘上现在的摘要对不上：这份文档在打开之后被别处改过，
/// 这次保存整体取消，盘上一个字节都没动。
pub(crate) const REASON_CONTENT_PACK_FILE_CHANGED_SINCE_OPEN: &str = "pack-file-changed-since-open";
/// 内容包的格式版本比本构建新，且没有可用的迁移链（R50）。
pub(crate) const REASON_CONTENT_PACK_FORMAT: &str = "pack-format-incompatible";
/// 内容包声明了规则，却没有被授予 `rules` 能力（R50）。
pub(crate) const REASON_CONTENT_PACK_CAPABILITY: &str = "pack-capability-refused";

/// 一个内容包的概要。
///
/// 这是列表、详情、删除三处共用的外壳：只讲「这个包是什么」，不讲「它里面有什么」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackSummary {
    /// 内容包标识，等于它在 content-packs 下的目录名。
    pub pack_id: String,
    /// 数据集版本，取自包里的 manifest.json。
    pub dataset_version: u32,
    /// 包级内容摘要，取自包里的 manifest.json。
    pub content_hash: String,
    /// 内容来源：builtin 表示内置包，user 表示用户目录里的包。
    pub origin: String,
    /// 包里被登记的文件数（不含 manifest.json 本身）。
    pub file_count: u32,
    /// 所有被登记文件的字节数之和。u64 不出现在 wire 上，一律用十进制字符串。
    pub total_bytes: String,
}

/// 内容包里一个文件的摘要事实。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackFile {
    /// 包内相对路径，斜杠分隔。
    pub path: String,
    /// 文件字节的 sha256，小写十六进制。
    pub sha256: String,
    /// 文件字节数，十进制字符串。
    pub bytes: String,
}

/// 一份内容包文档的文本。
///
/// 编辑器的读入口：给的是原始 UTF-8 文本，不做任何格式化或裁剪——作者看到的必须是磁盘上
/// 那一份字节的解码结果，否则"改一个字段"会顺手把整份文档重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackFileContent {
    /// 内容包标识，等于它在 content-packs 下的目录名。
    pub pack_id: String,
    /// 包内相对路径，斜杠分隔。
    pub path: String,
    /// 文件的原始 UTF-8 文本。
    pub content: String,
    /// 文本的字节数（content 的 UTF-8 字节长度），十进制字符串。
    pub bytes: String,
    /// 这些字节的 sha256，小写十六进制；与详情里同一行的摘要一致。
    pub sha256: String,
}

/// 一次内容包摘要校验的结果。
///
/// 三个摘要并列给出，而不是只给一个真假值：作者改了清单或改了内容时，"哪一层对不上"
/// 决定了该修清单还是该重算摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackVerification {
    /// manifest.json 自己声明的包级摘要。
    pub declared_content_hash: String,
    /// 只用 manifest.files 登记的值重算出来的摘要。
    pub listing_content_hash: String,
    /// 用包里真实字节重算出来的摘要。
    pub actual_content_hash: String,
    /// 两层摘要都与声明值一致，且清单与文件一一对应。
    pub matches: bool,
    /// 清单登记的文件数。
    pub listed_files: u32,
    /// 包里实际存在的文件数。
    pub actual_files: u32,
    /// 清单声明的总字节数，十进制字符串。
    pub declared_total_bytes: String,
    /// 实际字节总数，十进制字符串。
    pub actual_total_bytes: String,
    /// 逐条问题说明；空数组表示没有问题。
    pub problems: Vec<String>,
}

/// 内容包列表。
///
/// 读不出来的包不从这里消失，而是进 rejected：悄悄跳过一个目录名，会让作者以为自己的包
/// 被吞了；把原因说出来，作者才知道该修什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackList {
    /// 可读的内容包，按 pack_id 升序。
    pub packs: Vec<ContentPackSummary>,
    /// 目录存在但读不出来的内容包。
    pub rejected: Vec<ContentPackRejection>,
}

/// 一个读不出来的内容包及其原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackRejection {
    /// 目录名。
    pub pack_id: String,
    /// 中文说明：哪里不对、怎么改。
    pub message: String,
}

/// 一个内容包的详情。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackDetail {
    /// 概要。
    pub summary: ContentPackSummary,
    /// 逐个文件的摘要事实，按路径升序；含 manifest.json 本身，它不在包级摘要的
    /// 覆盖范围内（清单不能包含清单自己）。
    pub files: Vec<ContentPackFile>,
    /// 刚刚做过的摘要校验。
    pub verification: ContentPackVerification,
}

/// 导出内容包为归档的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ContentPackArchiveReport {
    /// 导出的是哪个包。
    pub pack_id: String,
    /// 归档落到哪里（绝对路径）。
    pub archive_path: String,
    /// 归档里的文件数，含 manifest.json。
    pub file_count: u32,
    /// 归档字节数，十进制字符串。
    pub bytes_written: String,
    /// 包的 content_hash，方便导入端核对收到的是不是同一份内容。
    pub content_hash: String,
    /// 本次调用的关联标识。
    pub correlation_id: String,
}

/// 创建内容包的请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateContentPackRequest {
    /// 新包的名字，也就是目录名。只允许 ASCII 字母、数字、连字符与下划线。
    pub pack_id: String,
    /// 来源：builtin 复制内置包，blank 生成最小可用包。
    pub source: String,
}

/// 用指定内容包建出一个世界的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreatedWorldReport {
    /// 新世界的标识，十六进制。
    pub world_id: String,
    /// 世界名。
    pub name: String,
    /// 初始 tick，十进制字符串。
    pub tick: String,
    /// 初始 revision，十进制字符串。
    pub revision: String,
    /// 世界落盘的目录。
    pub directory: String,
    /// 建这个世界时用的内容包，builtin 表示内置包。
    pub content_pack: String,
    /// 内容来源：builtin 或 user。
    pub content_origin: String,
    /// 世界的初始状态哈希，十六进制。
    pub state_hash: String,
    /// 本次调用的关联标识。
    pub correlation_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_counts_travel_as_decimal_strings() {
        let file = ContentPackFile {
            path: "templates/world.json".to_owned(),
            sha256: "0".repeat(64),
            bytes: "117003".to_owned(),
        };
        let json = serde_json::to_value(&file).expect("序列化");
        assert_eq!(
            json["bytes"],
            serde_json::json!("117003"),
            "字节数在 wire 上必须是字符串：JavaScript 的数字装不下 u64"
        );
    }

    #[test]
    fn pack_summaries_refuse_unknown_fields() {
        let payload = serde_json::json!({
            "pack_id": "demo",
            "dataset_version": 1,
            "content_hash": "0".repeat(64),
            "origin": "user",
            "file_count": 15,
            "total_bytes": "117003",
            "surprise": true,
        });
        let error = serde_json::from_value::<ContentPackSummary>(payload)
            .expect_err("多出来的字段必须被拒绝");
        assert!(
            error.to_string().contains("surprise"),
            "错误要点名多出来的字段，实际是 {error}"
        );
    }

    #[test]
    fn file_contents_travel_as_text_with_decimal_byte_counts() {
        let file = ContentPackFileContent {
            pack_id: "demo".to_owned(),
            path: "names/patterns.json".to_owned(),
            content: "{\n  \"dataset_version\": 1\n}\n".to_owned(),
            bytes: "28".to_owned(),
            sha256: "0".repeat(64),
        };
        let json = serde_json::to_value(&file).expect("序列化");
        assert_eq!(
            json["bytes"],
            serde_json::json!("28"),
            "字节数在 wire 上必须是字符串：JavaScript 的数字装不下 u64"
        );
        assert_eq!(
            json["content"],
            serde_json::json!("{\n  \"dataset_version\": 1\n}\n"),
            "原文要原样过线：换行与缩进不能被序列化改掉"
        );
    }

    #[test]
    fn file_contents_refuse_unknown_fields() {
        let payload = serde_json::json!({
            "pack_id": "demo",
            "path": "names/patterns.json",
            "content": "{}",
            "bytes": "2",
            "sha256": "0".repeat(64),
            "surprise": true,
        });
        let error = serde_json::from_value::<ContentPackFileContent>(payload)
            .expect_err("多出来的字段必须被拒绝");
        assert!(
            error.to_string().contains("surprise"),
            "错误要点名多出来的字段，实际是 {error}"
        );
    }

    #[test]
    fn a_created_world_report_round_trips() {
        let report = CreatedWorldReport {
            world_id: "00112233445566778899aabbccddeeff".to_owned(),
            name: "测试世界".to_owned(),
            tick: "0".to_owned(),
            revision: "0".to_owned(),
            directory: "/data/worlds/0011".to_owned(),
            content_pack: "demo".to_owned(),
            content_origin: "user".to_owned(),
            state_hash: "0".repeat(64),
            correlation_id: "corr-1".to_owned(),
        };
        let json = serde_json::to_string(&report).expect("序列化");
        let back: CreatedWorldReport = serde_json::from_str(&json).expect("反序列化");
        assert_eq!(back, report);
    }
}
