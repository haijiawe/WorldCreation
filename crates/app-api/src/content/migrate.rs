//! 内容包格式版本、迁移链与能力清单（R50）。
//!
//! # 为什么格式版本不在 `manifest.files` 里
//!
//! `content_hash` 覆盖的是 `manifest.files` 登记的那些文档，**manifest.json 自己不在其中**
//! （清单不能包含清单自己）。所以给 manifest 加 `format_version` / `capabilities` 只改
//! manifest 的字节，不改 `content_hash`、不改 `dataset_version`、不改任何 `state_hash` ——
//! 这正是把格式声明放在 manifest 里的理由。
//!
//! # 版本语义
//!
//! * 缺 `format_version` —— 格式 **1**：R50 之前的包没有这一项。
//! * `format_version: 2` —— 带 `capabilities`，能力清单显式。
//!
//! 内置包在 R50 已写到 2，于是「内置包不需要迁移」是事实而不是特例：
//! `worldctl content inspect` 对内置包读到的就是 `needs_migration = false`。
//!
//! # 迁移只做加法
//!
//! 1 → 2 只插入两个键，不改任何已有值、不改任何被 `content_hash` 覆盖的文件。所以迁移后
//! 的包与原包在「内容」上是同一份，只有 manifest 的字节变了。迁移写 `--out`，不覆盖源目录。
//!
//! # 能力是声明，不是授权
//!
//! `capabilities` 说明这个包被允许声明哪几类数据（`content` = 模板与资产，`rules` = 世界
//! 规则覆盖）。它**不授予**代码执行、文件读写、网络访问，也不改世界——本仓没有 mod 代码
//! 执行这条路（`docs/13` §9、`docs/08`）。v1 的沙箱语义就是这一句：包只能声明数据。

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::verify::{MANIFEST_NAME, parse_listing};

/// 本构建的内容包格式版本。
pub const PACK_FORMAT_VERSION: u32 = 2;

/// 格式版本在 manifest.json 里的键名。
pub const FORMAT_VERSION_KEY: &str = "format_version";

/// 能力清单在 manifest.json 里的键名。
pub const CAPABILITIES_KEY: &str = "capabilities";

/// 一个内容包被允许声明的数据类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capability {
    /// 模板与资产：物种、货物、配方、作品、命名、图案、地理参照。
    Content = 0,
    /// 世界规则覆盖：`rules/material.json` 的 `rules` 段与 `templates/rulesets.json`。
    Rules = 1,
}

impl Capability {
    /// 全部能力，按编号升序。缺省授予的就是这一组。
    pub const ALL: [Self; 2] = [Self::Content, Self::Rules];

    /// manifest 里写的名字。
    pub fn name(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Rules => "rules",
        }
    }

    /// 从 manifest 的名字解析；未知名字返回 `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "content" => Some(Self::Content),
            "rules" => Some(Self::Rules),
            _ => None,
        }
    }
}

/// 一个包的格式声明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatDeclaration {
    /// 读到或推导出的格式版本。
    pub format_version: u32,
    /// 授予的能力，按编号升序。
    pub capabilities: Vec<Capability>,
}

impl FormatDeclaration {
    /// 是否需要迁移到本构建的格式。
    pub fn needs_migration(&self) -> bool {
        self.format_version < PACK_FORMAT_VERSION
    }

    /// 这个包是否被允许声明某类数据。
    pub fn allows(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

/// 能力声明不合法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityError {
    /// 出现了本构建不认识的能力名。
    Unknown {
        /// 那个名字。
        name: String,
    },
    /// 能力清单是空数组：一个什么都不许声明的包没有意义，也一定是写错了。
    Empty,
    /// 包声明了规则，但没被授予 `rules`。
    Refused {
        /// 缺的能力。
        capability: Capability,
    },
}

impl CapabilityError {
    /// 封闭的原因编号，进 wire 用。
    pub fn code(&self) -> u8 {
        match self {
            Self::Unknown { .. } => 0,
            Self::Empty => 1,
            Self::Refused { .. } => 2,
        }
    }

    /// 稳定的短名。
    pub fn name(&self) -> &'static str {
        match self {
            Self::Unknown { .. } => "unknown-capability",
            Self::Empty => "empty-capabilities",
            Self::Refused { .. } => "capability-refused",
        }
    }
}

/// 迁移失败的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationError {
    /// 包里没有 manifest.json。
    ManifestMissing,
    /// manifest.json 不是合法的 JSON 对象。
    ManifestNotJson(String),
    /// 包的格式版本比本构建新，没有可用的迁移链。
    NoMigrationPath {
        /// 包的版本。
        from: u32,
        /// 本构建支持的版本。
        supported: u32,
    },
}

impl MigrationError {
    /// 封闭的原因编号，进 wire 用。
    pub fn code(&self) -> u8 {
        match self {
            Self::ManifestMissing => 0,
            Self::ManifestNotJson(_) => 1,
            Self::NoMigrationPath { .. } => 2,
        }
    }

    /// 稳定的短名。
    pub fn name(&self) -> &'static str {
        match self {
            Self::ManifestMissing => "manifest-missing",
            Self::ManifestNotJson(_) => "manifest-not-json",
            Self::NoMigrationPath { .. } => "no-migration-path",
        }
    }

    /// 一句人话，进命令行的 stderr。
    pub fn message(&self) -> String {
        match self {
            Self::ManifestMissing => "包里没有 manifest.json".to_owned(),
            Self::ManifestNotJson(reason) => reason.clone(),
            Self::NoMigrationPath { from, supported } => {
                format!("包的格式版本是 {from}，本构建支持到 {supported}，没有可用的迁移链")
            }
        }
    }
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message())
    }
}

/// 一次迁移的报告。
#[derive(Debug, Clone)]
pub struct MigrationReport {
    /// 迁移前的格式版本。
    pub from: u32,
    /// 迁移后的格式版本（等于本构建支持的版本）。
    pub to: u32,
    /// 实际走过的每一步，按顺序；已是最新时为空。
    pub steps: Vec<&'static str>,
    /// 迁移后的条目；已是最新时与原条目逐字节相同。
    pub entries: Vec<(String, Vec<u8>)>,
}

/// 包内容：一张 `(包内相对路径, 字节)` 表，迁移按需增删。
pub type PackEntries = Vec<(String, Vec<u8>)>;

/// 一条迁移要做的事。
pub type MigrationFn = fn(&mut PackEntries) -> Result<(), MigrationError>;

/// 一条迁移。
pub struct Migration {
    /// 从哪个版本出发。
    pub from: u32,
    /// 到哪个版本。
    pub to: u32,
    /// 一句人话，进报告。
    pub description: &'static str,
    /// 改动 `entries` 里的 manifest 字节。
    pub apply: MigrationFn,
}

/// 全部迁移，按 `from` 升序。目前只有 1 → 2。
pub const MIGRATIONS: [Migration; 1] = [Migration {
    from: 1,
    to: 2,
    description: "补齐 format_version 与 capabilities",
    apply: migrate_v1_to_v2,
}];

/// 取出 manifest.json 的文本。
fn manifest_text(entries: &[(String, Vec<u8>)]) -> Result<&str, MigrationError> {
    let Some((_, bytes)) = entries.iter().find(|(name, _)| name == MANIFEST_NAME) else {
        return Err(MigrationError::ManifestMissing);
    };
    std::str::from_utf8(bytes).map_err(|error| {
        MigrationError::ManifestNotJson(format!("manifest.json 不是 UTF-8：{error}"))
    })
}

/// 读 manifest.json 的顶层对象。
fn manifest_object(
    entries: &[(String, Vec<u8>)],
) -> Result<serde_json::Map<String, Value>, MigrationError> {
    let text = manifest_text(entries)?;
    let value: Value = serde_json::from_str(text).map_err(|error| {
        MigrationError::ManifestNotJson(format!("manifest.json 不是合法 JSON：{error}"))
    })?;
    match value {
        Value::Object(object) => Ok(object),
        _ => Err(MigrationError::ManifestNotJson(
            "manifest.json 的顶层必须是 JSON 对象".to_owned(),
        )),
    }
}

/// 读一个包的格式声明。缺 `format_version` 读作 1，缺 `capabilities` 读作全部授予。
pub fn read_format(entries: &[(String, Vec<u8>)]) -> Result<FormatDeclaration, MigrationError> {
    let object = manifest_object(entries)?;
    let format_version = match object.get(FORMAT_VERSION_KEY) {
        None => 1,
        Some(Value::Number(number)) => number
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| {
                MigrationError::ManifestNotJson(format!(
                    "manifest.json 的 {FORMAT_VERSION_KEY} 必须是 32 位非负整数"
                ))
            })?,
        Some(_) => {
            return Err(MigrationError::ManifestNotJson(format!(
                "manifest.json 的 {FORMAT_VERSION_KEY} 必须是 32 位非负整数"
            )));
        }
    };

    let capabilities = match object.get(CAPABILITIES_KEY) {
        None => Capability::ALL.to_vec(),
        Some(Value::Array(items)) => {
            let mut granted: Vec<Capability> = Vec::with_capacity(items.len());
            for item in items {
                let Some(name) = item.as_str() else {
                    return Err(MigrationError::ManifestNotJson(format!(
                        "manifest.json 的 {CAPABILITIES_KEY} 必须全是字符串"
                    )));
                };
                let capability = Capability::from_name(name).ok_or_else(|| {
                    MigrationError::ManifestNotJson(format!(
                        "manifest.json 的 {CAPABILITIES_KEY} 里有不认识的能力 {name:?}；\
                         只认识 content 与 rules"
                    ))
                })?;
                granted.push(capability);
            }
            granted.sort();
            granted.dedup();
            granted
        }
        Some(_) => {
            return Err(MigrationError::ManifestNotJson(format!(
                "manifest.json 的 {CAPABILITIES_KEY} 必须是字符串数组"
            )));
        }
    };

    Ok(FormatDeclaration {
        format_version,
        capabilities,
    })
}

/// 迁移 1 → 2：只插入 `format_version` 与缺省能力清单。
///
/// 插入后按 key 排序重新序列化（`serde_json` 的 `Map` 默认就是有序的），缩进 2 空格、
/// 末尾一个换行——与内置包的落盘约定一致（`manifest.format`）。
///
/// 参数保留 `&mut PackEntries` 而不是切片：这一条只改字节，但迁移的契约允许后续步骤
/// 增删包内文件，那时切片就不够用了。
#[allow(clippy::ptr_arg)]
fn migrate_v1_to_v2(entries: &mut PackEntries) -> Result<(), MigrationError> {
    let mut object = manifest_object(entries)?;
    object.insert(FORMAT_VERSION_KEY.to_owned(), json!(2));
    if !object.contains_key(CAPABILITIES_KEY) {
        let names: Vec<&str> = Capability::ALL
            .iter()
            .map(|capability| capability.name())
            .collect();
        object.insert(CAPABILITIES_KEY.to_owned(), json!(names));
    }

    let mut text = serde_json::to_string_pretty(&Value::Object(object)).map_err(|error| {
        MigrationError::ManifestNotJson(format!("manifest.json 序列化失败：{error}"))
    })?;
    text.push('\n');

    match entries.iter_mut().find(|(name, _)| name == MANIFEST_NAME) {
        Some((_, bytes)) => {
            *bytes = text.into_bytes();
            Ok(())
        }
        None => Err(MigrationError::ManifestMissing),
    }
}

/// 把 entries 迁移到本构建的格式版本。
///
/// 已是最新时：`steps` 为空、`entries` 原样克隆（逐字节相同，幂等）。
/// 版本比本构建新时：`NoMigrationPath`，绝不猜。
pub fn migrate_entries(entries: &[(String, Vec<u8>)]) -> Result<MigrationReport, MigrationError> {
    let declaration = read_format(entries)?;
    let from = declaration.format_version;
    if from > PACK_FORMAT_VERSION {
        return Err(MigrationError::NoMigrationPath {
            from,
            supported: PACK_FORMAT_VERSION,
        });
    }

    let mut migrated = entries.to_vec();
    let mut version = from;
    let mut steps: Vec<&'static str> = Vec::new();
    while version < PACK_FORMAT_VERSION {
        let Some(migration) = MIGRATIONS
            .iter()
            .find(|migration| migration.from == version)
        else {
            return Err(MigrationError::NoMigrationPath {
                from: version,
                supported: PACK_FORMAT_VERSION,
            });
        };
        (migration.apply)(&mut migrated)?;
        steps.push(migration.description);
        version = migration.to;
    }

    Ok(MigrationReport {
        from,
        to: version,
        steps,
        entries: migrated,
    })
}

/// 一个包声明了规则却没有 `rules` 能力时拒绝。
///
/// 「声明了规则」的判据是**文档非空**：`rules/material.json` 的 `rules` 段有任意字段，
/// 或 `templates/rulesets.json` 里有任意一套预设。两个都空等于这个包没有碰规则，不需要能力。
pub fn check_rules_capability(
    declaration: &FormatDeclaration,
    material_rules_present: bool,
    ruleset_count: usize,
) -> Result<(), CapabilityError> {
    if declaration.allows(Capability::Rules) {
        return Ok(());
    }
    if material_rules_present || ruleset_count > 0 {
        return Err(CapabilityError::Refused {
            capability: Capability::Rules,
        });
    }
    Ok(())
}

/// 从一个包的 manifest 文本里读出能力集合，未知名字或空数组报错。
///
/// 与 [`read_format`] 的区别：这个函数把 `MigrationError` 折成 `CapabilityError`，因为调用方
/// 关心的只是「能力对不对」，manifest 本身读不读得出来是上游已经判过的事。
pub fn read_capabilities(manifest: &str) -> Result<Vec<Capability>, CapabilityError> {
    let value: Value =
        serde_json::from_str(manifest).map_err(|error| CapabilityError::Unknown {
            name: format!("<manifest 不是 JSON：{error}>"),
        })?;
    let Some(object) = value.as_object() else {
        return Err(CapabilityError::Unknown {
            name: "<manifest 的顶层不是对象>".to_owned(),
        });
    };
    let Some(Value::Array(items)) = object.get(CAPABILITIES_KEY) else {
        return Ok(Capability::ALL.to_vec());
    };
    if items.is_empty() {
        return Err(CapabilityError::Empty);
    }
    let mut granted: Vec<Capability> = Vec::with_capacity(items.len());
    for item in items {
        let Some(name) = item.as_str() else {
            return Err(CapabilityError::Unknown {
                name: "<能力名不是字符串>".to_owned(),
            });
        };
        let capability = Capability::from_name(name).ok_or_else(|| CapabilityError::Unknown {
            name: name.to_owned(),
        })?;
        granted.push(capability);
    }
    granted.sort();
    granted.dedup();
    Ok(granted)
}

/// 读一个包的 `dataset_version`；读不出来返回 `None`。
///
/// 这是给 `worldctl content` 的便利函数：它要在同一次输出里同时报格式版本与数据集版本，
/// 而两者来自同一份 manifest。
pub fn dataset_version_of(entries: &[(String, Vec<u8>)]) -> Option<u32> {
    let text = manifest_text(entries).ok()?;
    let listing = parse_listing(text).ok()?;
    u32::try_from(listing.dataset_version).ok()
}

/// 读一个包的 `content_hash`；读不出来返回 `None`。
///
/// 迁移**不改**这个值（它只覆盖 `manifest.files` 登记的文件）。打印它就是为了让调用方
/// 自己看见这一点：格式换了，内容身份没换。
pub fn content_hash_of(entries: &[(String, Vec<u8>)]) -> Option<String> {
    let text = manifest_text(entries).ok()?;
    let listing = parse_listing(text).ok()?;
    listing.content_hash
}

/// 把能力集合折成 manifest 里那份文本，便于诊断输出。
pub fn capabilities_text(capabilities: &[Capability]) -> String {
    capabilities
        .iter()
        .map(|capability| capability.name())
        .collect::<Vec<&str>>()
        .join(",")
}

/// 把 `format_version` 与能力映射成一张表，便于 `worldctl` 打印。
pub fn summarise(entries: &[(String, Vec<u8>)]) -> BTreeMap<&'static str, String> {
    let mut out: BTreeMap<&'static str, String> = BTreeMap::new();
    match read_format(entries) {
        Ok(declaration) => {
            out.insert("format_version", declaration.format_version.to_string());
            out.insert("capabilities", capabilities_text(&declaration.capabilities));
            out.insert("needs_migration", declaration.needs_migration().to_string());
        }
        Err(error) => {
            out.insert("format_error", error.name().to_owned());
        }
    }
    if let Some(version) = dataset_version_of(entries) {
        out.insert("dataset_version", version.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST_V1: &str = r#"{
  "content_hash": "aa",
  "dataset_version": 1,
  "fallback": {"builtin_minimal_dataset_version": 1, "flag_key": "k", "on_missing_file": "warn_and_fallback"},
  "files": [],
  "format": {"bom": false, "encoding": "utf-8", "indent": 2, "key_order": "sorted", "line_endings": "lf"},
  "hash_scope": "listed_files",
  "schema_path": "",
  "total_bytes": 0
}
"#;

    fn entries_of(manifest: &str) -> Vec<(String, Vec<u8>)> {
        vec![(MANIFEST_NAME.to_owned(), manifest.as_bytes().to_vec())]
    }

    /// 没有 format_version 就是格式 1，缺省能力是两项都有。
    #[test]
    fn a_manifest_without_a_format_version_reads_as_version_one() {
        let entries = entries_of(MANIFEST_V1);
        let declaration = read_format(&entries).expect("v1 manifest 读得出来");
        assert_eq!(declaration.format_version, 1);
        assert!(declaration.needs_migration());
        assert_eq!(declaration.capabilities, Capability::ALL.to_vec());
    }

    /// 迁移后格式是 2、能力显式、内容不变。
    #[test]
    fn migrating_a_version_one_pack_writes_the_two_keys_and_keeps_everything_else() {
        let entries = entries_of(MANIFEST_V1);
        let before = read_format(&entries).expect("迁移前读得出来");
        let report = migrate_entries(&entries).expect("v1 可以迁移");
        assert_eq!(report.from, 1);
        assert_eq!(report.to, 2);
        assert_eq!(report.steps, vec!["补齐 format_version 与 capabilities"]);
        let after = read_format(&report.entries).expect("迁移后读得出来");
        assert_eq!(after.format_version, 2);
        assert!(!after.needs_migration());
        assert_eq!(after.capabilities, Capability::ALL.to_vec());

        // 除 manifest 外的条目逐字节不变（这里只有 manifest，直接比它的其他键）。
        let object = manifest_object(&report.entries).expect("迁移后还是对象");
        assert_eq!(object.get("content_hash"), Some(&json!("aa")));
        assert_eq!(object.get("dataset_version"), Some(&json!(1)));
        assert_eq!(object.get("total_bytes"), Some(&json!(0)));
        assert_eq!(before.capabilities, after.capabilities);
    }

    /// 已经是 2 的包再迁移：不动字节。
    #[test]
    fn migrating_twice_is_a_no_op() {
        let entries = entries_of(MANIFEST_V1);
        let once = migrate_entries(&entries).expect("第一次迁移成功");
        let twice = migrate_entries(&once.entries).expect("第二次迁移成功");
        assert!(twice.steps.is_empty());
        assert_eq!(once.entries, twice.entries);
        assert_eq!(twice.from, 2);
        assert_eq!(twice.to, 2);
    }

    /// 版本比本构建新：不猜，直接报没路。
    #[test]
    fn a_newer_format_is_refused_instead_of_being_downgraded() {
        let mut entries = entries_of(MANIFEST_V1);
        let mut object = manifest_object(&entries).expect("读对象");
        object.insert(FORMAT_VERSION_KEY.to_owned(), json!(3));
        let text = serde_json::to_string_pretty(&Value::Object(object)).expect("序列化");
        entries[0].1 = text.into_bytes();

        let error = migrate_entries(&entries).expect_err("格式 3 没有迁移路径");
        assert_eq!(error.code(), 2);
        assert_eq!(error.name(), "no-migration-path");
        match error {
            MigrationError::NoMigrationPath { from, supported } => {
                assert_eq!(from, 3);
                assert_eq!(supported, PACK_FORMAT_VERSION);
            }
            other => panic!("期望 NoMigrationPath，得到 {other:?}"),
        }
    }

    /// 缺少 manifest 与坏 JSON 各有原因码。
    #[test]
    fn a_pack_without_a_manifest_or_with_bad_json_is_named() {
        let empty: Vec<(String, Vec<u8>)> = Vec::new();
        let error = migrate_entries(&empty).expect_err("没有 manifest");
        assert_eq!(error.code(), 0);
        assert_eq!(error.name(), "manifest-missing");

        let broken = entries_of("{ 这不是 JSON");
        let error = migrate_entries(&broken).expect_err("坏 JSON");
        assert_eq!(error.code(), 1);
        assert_eq!(error.name(), "manifest-not-json");
    }

    /// 不认识的能力名拒绝；空数组也拒绝。
    #[test]
    fn unknown_or_empty_capabilities_are_refused() {
        let manifest = r#"{"capabilities": ["content", "sandbox"]}"#;
        let error = read_capabilities(manifest).expect_err("sandbox 不认识");
        assert_eq!(error.code(), 0);
        assert_eq!(error.name(), "unknown-capability");
        match error {
            CapabilityError::Unknown { name } => assert_eq!(name, "sandbox"),
            other => panic!("期望 Unknown，得到 {other:?}"),
        }

        let error = read_capabilities(r#"{"capabilities": []}"#).expect_err("空清单");
        assert_eq!(error.code(), 1);
        assert_eq!(error.name(), "empty-capabilities");
    }

    /// 没有 capabilities 键读作全部授予。
    #[test]
    fn a_manifest_without_capabilities_grants_both() {
        let granted = read_capabilities("{}").expect("缺省全部授予");
        assert_eq!(granted, Capability::ALL.to_vec());
    }

    /// 包声明了规则但没被授予 rules：拒绝；没碰规则就放行。
    #[test]
    fn a_pack_that_declares_rules_needs_the_rules_capability() {
        let content_only = FormatDeclaration {
            format_version: 2,
            capabilities: vec![Capability::Content],
        };
        let error =
            check_rules_capability(&content_only, true, 0).expect_err("写了规则却没 rules 能力");
        assert_eq!(error.code(), 2);
        assert_eq!(error.name(), "capability-refused");

        check_rules_capability(&content_only, false, 0).expect("没碰规则就放行");
        check_rules_capability(&content_only, false, 0).expect("没碰预设就放行");

        let both = FormatDeclaration {
            format_version: 2,
            capabilities: Capability::ALL.to_vec(),
        };
        check_rules_capability(&both, true, 3).expect("有 rules 能力就放行");
    }

    /// 内置包读出来不需要迁移（R50 已把它写到 2）。
    #[test]
    fn the_embedded_pack_is_already_at_the_current_format() {
        let embedded = world_content::ContentPack::embedded().expect("内置包读得出来");
        assert_eq!(embedded.manifest().format_version, Some(2));
        assert!(embedded.manifest().capabilities.is_some());
    }
}
