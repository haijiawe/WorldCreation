//! `.wcexport/` 产物的路径安全（JOB-0013 §4.2）。
//!
//! 导入过程从不扫描目录：它先读取 `manifest.json`，然后逐个打开 `files[]` 指定的路径。
//! 只有当每个列出的路径都能证明位于产物内部时，这样做才安全；本模块正是在打开任何
//! 载荷文件*之前*建立这一保证：
//!
//! * 源根目录必须是真实目录，而非链接（`not-a-directory` / `symlink`）；
//! * 每个清单路径必须是相对路径、以 `/` 分隔、不含 `..`、`.`、盘符、
//!   UNC 前缀、保留设备名、控制字符，以及被 Windows 归一化掉的尾部点/空格
//!   （`path-escape`）；
//! * 任意两项不得仅因 ASCII 大小写不同而冲突，包括目录前缀
//!   （`case-collision`）——在 Windows 上 `chart/A.json` 与 `chart/a.json` 是同一个文件；
//! * 列出路径的每个组成部分都用 `symlink_metadata` 重新检查，因此符号链接或目录联接
//!   无法把列出的文件重定向到产物之外（`symlink`）。作为第二道防线，解析后的路径
//!   必须在解析后的根目录之下规范化。
//!
//! 每次拒绝都带有一个 [`RejectReason`]，其字符串形式正是契约所冻结的
//! `details.reason` 值。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// 导入器接受的单个载荷文件上限：512 MiB。
pub(crate) const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// 导入器接受的载荷总量上限：2 GiB。
pub(crate) const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Windows 上单个路径组成部分的最大长度。
const MAX_COMPONENT_BYTES: usize = 255;

/// §4.2 中 `details.reason` 字符串的封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RejectReason {
    /// 绝对路径、`..`、盘符、UNC 前缀，或其他 Windows 路径花招。
    PathEscape,
    /// 产物内部的符号链接或目录联接，或解析到其外部的路径。
    Symlink,
    /// Windows 会视为同一个文件的两个条目。
    CaseCollision,
    /// 声明的尺寸超过单文件或总量预算。
    TooLarge,
    /// 产物根目录不存在或不是目录。
    NotADirectory,
}

impl RejectReason {
    /// 冻结的 `details.reason` 字符串。
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::PathEscape => "path-escape",
            Self::Symlink => "symlink",
            Self::CaseCollision => "case-collision",
            Self::TooLarge => "too-large",
            Self::NotADirectory => "not-a-directory",
        }
    }
}

/// 一次路径安全拒绝：冻结的原因加上一段人类可读的说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rejection {
    /// 冻结的原因类别。
    pub(crate) reason: RejectReason,
    /// 具体被拒绝的内容及原因。
    pub(crate) message: String,
}

impl Rejection {
    /// 按给定原因构造一次拒绝。
    pub(crate) fn new(reason: RejectReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }
}

/// 面向文件系统的路径检查结果。
///
/// [`Audit::Rejected`] 映射为 `INVALID_ARGUMENT` 并附带 `details.reason`；[`Audit::Io`]
/// 是真正的环境问题（文件缺失、权限不足），会映射为带普通消息的
/// `INVALID_ARGUMENT`——它不属于任何冻结原因。
#[derive(Debug)]
pub(crate) enum Audit {
    /// 一次冻结的路径安全拒绝。
    Rejected(Rejection),
    /// 检查产物时发生的 IO 失败。
    Io(io::Error),
}

impl From<Rejection> for Audit {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

/// 校验 `files[]` 或 `snapshot` 块中一个相对于产物的路径。
///
/// 可接受的文法刻意收窄：以 `/` 分隔的组成部分，每个 1..=255 字节，且都不是
/// `.`、`..`、空串、Windows 保留设备名，也不会被 Windows 归一化掉
/// （尾部点或空格）。不在此文法之内的一律以 `path-escape` 拒绝，
/// 因为它们没有可移植的含义。
pub(crate) fn validate_relative(path: &str) -> Result<(), Rejection> {
    if path.is_empty() {
        return Err(escape("is empty"));
    }
    if path.contains('\0') || path.chars().any(|ch| ch.is_control()) {
        return Err(escape("contains a NUL or control character"));
    }
    if path.len() > 1024 {
        return Err(escape("is longer than 1024 bytes"));
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return Err(escape("is absolute"));
    }
    if path.contains('\\') {
        return Err(escape("uses a backslash separator; artifacts use '/'"));
    }
    if path.chars().nth(1) == Some(':') {
        return Err(escape("starts with a drive letter"));
    }
    if path.contains(':') {
        return Err(escape("contains ':' (drive or alternate data stream)"));
    }
    if path.ends_with('/') {
        return Err(escape("ends with a separator"));
    }

    let components: Vec<&str> = path.split('/').collect();
    for component in &components {
        if component.is_empty() {
            return Err(escape("contains an empty path component"));
        }
        if *component == "." || *component == ".." {
            return Err(escape("contains a '.' or '..' component"));
        }
        if component.len() > MAX_COMPONENT_BYTES {
            return Err(escape("has a component longer than 255 bytes"));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(escape("has a component with a trailing dot or space"));
        }
        if is_reserved_device_name(component) {
            return Err(escape("names a reserved Windows device"));
        }
    }
    Ok(())
}

/// 拒绝两个仅因 ASCII 大小写不同而相异的条目，包括共享的目录前缀。
///
/// `files[]` 作为单一命名空间比较：条目 `chart/x.json` 与条目
/// `Chart/y.json` 在目录 `chart` 处冲突，文件 `chart` 与目录 `chart/…`
/// 相邻时亦然，因为 NTFS 无法将这类成对条目区分开。
pub(crate) fn check_case_collisions<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<(), Rejection> {
    // 一个映射记录声明为文件的名称，另一个记录声明为目录的名称。同一个名称
    // 不能同时出现在两者中：若 `chart` 是文件，则 `chart/x.json` 不能存在。
    let mut leaves: HashMap<String, Claim> = HashMap::new();
    let mut prefixes: HashMap<String, Claim> = HashMap::new();

    for path in paths {
        for key in case_keys(path) {
            let claim = Claim {
                spelling: key.original,
                path: path.to_owned(),
            };
            let (namespace, other, role) = if key.is_leaf {
                (&mut leaves, &prefixes, "a file")
            } else {
                (&mut prefixes, &leaves, "a directory")
            };

            if let Some(existing) = other.get(&key.latin) {
                return Err(Rejection::new(
                    RejectReason::CaseCollision,
                    format!(
                        "artifact entries {:?} and {:?} use {:?} as both a file and a directory",
                        existing.path, claim.path, claim.spelling
                    ),
                ));
            }
            if let Some(existing) = namespace.get(&key.latin) {
                if existing.spelling != claim.spelling {
                    return Err(Rejection::new(
                        RejectReason::CaseCollision,
                        format!(
                            "artifact entries {:?} and {:?} name the same {role} as {:?} and {:?}, which differ only by case",
                            existing.path, claim.path, existing.spelling, claim.spelling
                        ),
                    ));
                }
                // 同一角色下拼写完全相同是重复路径，由清单另行报告；
                // 它不属于大小写冲突。
                continue;
            }
            namespace.insert(key.latin, claim);
        }
    }
    Ok(())
}

/// 拒绝声明长度超过 [`MAX_FILE_BYTES`] 的文件。
pub(crate) fn check_file_size(path: &str, bytes: u64) -> Result<(), Rejection> {
    if bytes > MAX_FILE_BYTES {
        return Err(Rejection::new(
            RejectReason::TooLarge,
            format!(
                "artifact entry {path:?} declares {bytes} bytes, more than the {MAX_FILE_BYTES}-byte limit"
            ),
        ));
    }
    Ok(())
}

/// 拒绝声明总量超过 [`MAX_TOTAL_BYTES`] 的载荷集合。
pub(crate) fn check_total_size(total: u64) -> Result<(), Rejection> {
    if total > MAX_TOTAL_BYTES {
        return Err(Rejection::new(
            RejectReason::TooLarge,
            format!(
                "artifact declares {total} bytes in total, more than the {MAX_TOTAL_BYTES}-byte limit"
            ),
        ));
    }
    Ok(())
}

/// 要求 `root` 是一个存在的真实目录。
pub(crate) fn ensure_artifact_directory(root: &Path) -> Result<(), Audit> {
    let metadata = match std::fs::symlink_metadata(root) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(Rejection::new(
                RejectReason::NotADirectory,
                format!("export artifact {:?} does not exist", root.display()),
            )
            .into());
        }
        Err(error) => return Err(Audit::Io(error)),
    };
    if metadata.file_type().is_symlink() {
        return Err(Rejection::new(
            RejectReason::Symlink,
            format!(
                "export artifact {:?} is a symlink or junction; import the real directory",
                root.display()
            ),
        )
        .into());
    }
    if !metadata.is_dir() {
        return Err(Rejection::new(
            RejectReason::NotADirectory,
            format!("export artifact {:?} is not a directory", root.display()),
        )
        .into());
    }
    Ok(())
}

/// 解析一个已校验、已列出的产物路径，拒绝链接与逃逸。
///
/// 每个组成部分都用 `symlink_metadata` 检查（它不跟随链接），因此条目无法
/// 经由符号链接或目录联接被路由。最终路径必须作为一个普通文件存在，
/// 并且必须在规范化的产物根目录之内完成规范化。
pub(crate) fn audit_relative_file(root: &Path, relative: &str) -> Result<PathBuf, Audit> {
    validate_relative(relative).map_err(Audit::Rejected)?;

    let canonical_root = root.canonicalize().map_err(Audit::Io)?;
    let components: Vec<&str> = relative.split('/').collect();
    let mut current = root.to_path_buf();

    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = std::fs::symlink_metadata(&current).map_err(Audit::Io)?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(Rejection::new(
                RejectReason::Symlink,
                format!(
                    "artifact entry {relative:?} traverses a symlink or junction at {:?}",
                    current.display()
                ),
            )
            .into());
        }
        let is_last = index + 1 == components.len();
        if is_last {
            if !file_type.is_file() {
                return Err(Audit::Io(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "artifact entry {relative:?} is not a regular file ({:?})",
                        current.display()
                    ),
                )));
            }
        } else if !file_type.is_dir() {
            return Err(Audit::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "artifact entry {relative:?} traverses {:?}, which is not a directory",
                    current.display()
                ),
            )));
        }
    }

    let canonical = current.canonicalize().map_err(Audit::Io)?;
    if !canonical.starts_with(&canonical_root) {
        // 只能通过重解析点到达：普通组成部分无法逃逸，因为
        // `validate_relative` 已拒绝 `..` 和绝对路径。
        return Err(Rejection::new(
            RejectReason::Symlink,
            format!(
                "artifact entry {relative:?} resolves outside the artifact directory ({:?})",
                canonical.display()
            ),
        )
        .into());
    }
    Ok(current)
}

/// 一个大小写不敏感的键：小写化的路径，加上产生它的原始拼写，
/// 以及产生它的路径是否把该键作为最后一个组成部分。
struct CaseKey {
    latin: String,
    original: String,
    is_leaf: bool,
}

/// 对一个大小写不敏感名称的一次声明，保留它以便拒绝时能引用两个涉事条目。
struct Claim {
    spelling: String,
    path: String,
}

/// 一个路径声明的所有大小写不敏感命名空间名称：它自身以及每个目录前缀。
fn case_keys(path: &str) -> Vec<CaseKey> {
    let mut keys = Vec::new();
    let mut prefix = String::new();
    let components: Vec<&str> = path.split('/').collect();
    let last = components.len().saturating_sub(1);
    for (index, component) in components.iter().enumerate() {
        if index > 0 {
            prefix.push('/');
        }
        prefix.push_str(component);
        keys.push(CaseKey {
            latin: prefix.to_lowercase(),
            original: prefix.clone(),
            is_leaf: index == last,
        });
    }
    keys
}

/// 当 `component` 命名的是一个 Windows 字符设备（带扩展名也算，如
/// `CON.txt`）时返回 true，这类名称无法作为普通文件创建。
fn is_reserved_device_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    RESERVED.contains(&stem.as_str()) || stem == "CONIN$" || stem == "CONOUT$"
}

/// 一次 `path-escape` 拒绝，为涉事路径带上固定前缀。
fn escape(reason: &str) -> Rejection {
    Rejection::new(RejectReason::PathEscape, format!("artifact path {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_artifact_paths() {
        for path in [
            "world.json",
            "world.wcsnap",
            "chart/calendar.json",
            "assets/art/beings/ada.png",
            "cards/card-0001.json",
        ] {
            validate_relative(path).unwrap_or_else(|error| panic!("{path}: {error:?}"));
        }
    }

    #[test]
    fn rejects_every_escape_shape_with_path_escape() {
        let cases = [
            "",
            "../outside.json",
            "chart/../../outside.json",
            "a/./b.json",
            "/etc/passwd",
            "\\server\\share\\x.json",
            "//server/share/x.json",
            "C:\\temp\\x.json",
            "C:/temp/x.json",
            "c:x.json",
            "chart\\x.json",
            "chart//x.json",
            "chart/",
            ".",
            "..",
            "x.json:stream",
            "con",
            "CON.json",
            "aux.bin",
            "lpt1.json",
            "chart/trailing.",
            "chart/trailing ",
            "chart/tab\tname.json",
        ];
        for path in cases {
            match validate_relative(path) {
                Err(rejection) => assert_eq!(
                    rejection.reason,
                    RejectReason::PathEscape,
                    "path {path:?} produced {rejection:?}"
                ),
                Ok(()) => panic!("path {path:?} was accepted but must be rejected"),
            }
        }
    }

    #[test]
    fn detects_case_collisions_in_names_and_directories() {
        // 同一个文件，大小写不同。
        let error = check_case_collisions(["world.json", "World.json"])
            .expect_err("file-level case collision accepted");
        assert_eq!(error.reason, RejectReason::CaseCollision);

        // 同一个目录，大小写不同。
        let error = check_case_collisions(["chart/a.json", "Chart/b.json"])
            .expect_err("directory-level case collision accepted");
        assert_eq!(error.reason, RejectReason::CaseCollision);

        // 一个会变成目录的文件。
        let error = check_case_collisions(["chart", "chart/a.json"])
            .expect_err("file/directory collision accepted");
        assert_eq!(error.reason, RejectReason::CaseCollision);

        // 共享前缀但彼此相异的名称没有问题。
        check_case_collisions(["chart/a.json", "chart/b.json", "cards/a.json"])
            .expect("distinct entries rejected");
    }

    #[test]
    fn enforces_the_size_budgets() {
        check_file_size("world.wcsnap", MAX_FILE_BYTES).expect("limit is inclusive");
        let error = check_file_size("world.wcsnap", MAX_FILE_BYTES + 1)
            .expect_err("oversized file accepted");
        assert_eq!(error.reason, RejectReason::TooLarge);

        check_total_size(MAX_TOTAL_BYTES).expect("limit is inclusive");
        let error = check_total_size(MAX_TOTAL_BYTES + 1).expect_err("oversized total accepted");
        assert_eq!(error.reason, RejectReason::TooLarge);
    }

    /// 一个会自行清理的临时目录；这里的每个测试都拥有自己的根目录，因此
    /// 审计是针对真实文件系统运行，而非模拟对象。
    struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "app-api-export-paths-{label}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("create scratch root");
            Self { root }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn requires_a_real_directory_as_the_artifact_root() {
        let scratch = Scratch::new("root");
        ensure_artifact_directory(&scratch.root).expect("plain directory rejected");

        let file = scratch.root.join("world.json");
        std::fs::write(&file, b"{}").expect("write probe file");
        let error =
            ensure_artifact_directory(&file).expect_err("a file was accepted as an artifact");
        match error {
            Audit::Rejected(rejection) => assert_eq!(rejection.reason, RejectReason::NotADirectory),
            Audit::Io(error) => panic!("expected a rejection, got IO error {error}"),
        }

        let missing = scratch.root.join("absent.wcexport");
        let error = ensure_artifact_directory(&missing).expect_err("missing root accepted");
        match error {
            Audit::Rejected(rejection) => assert_eq!(rejection.reason, RejectReason::NotADirectory),
            Audit::Io(error) => panic!("expected a rejection, got IO error {error}"),
        }
    }

    #[test]
    fn resolves_listed_files_and_rejects_missing_ones() {
        let scratch = Scratch::new("listed");
        std::fs::create_dir_all(scratch.root.join("chart")).expect("create chart dir");
        std::fs::write(scratch.root.join("chart/calendar.json"), b"{}").expect("write chart");

        let resolved = audit_relative_file(&scratch.root, "chart/calendar.json")
            .expect("listed file was not resolved");
        assert_eq!(resolved, scratch.root.join("chart/calendar.json"));

        let error = audit_relative_file(&scratch.root, "chart/absent.json")
            .expect_err("missing listed file resolved");
        assert!(matches!(error, Audit::Io(_)), "got {error:?}");
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_junction_that_redirects_a_listed_path_outside_the_artifact() {
        let scratch = Scratch::new("junction");
        let outside = scratch.root.join("..").join(format!(
            "app-api-export-paths-outside-{}-junction",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).expect("create outside dir");
        std::fs::write(outside.join("escape.json"), b"{}").expect("write outside payload");

        let artifact = scratch.root.join("victim.wcexport");
        std::fs::create_dir_all(&artifact).expect("create artifact root");
        let link = artifact.join("chart");
        let created = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output();

        let ready = matches!(&created, Ok(output) if output.status.success());
        if !ready {
            // 目录联接需要 NTFS 卷但不需要提权；非 NTFS 的临时目录无法放置
            // 本测试旨在构造的恶意包，因此如实说明，而不是
            // 在并未真正执行检查时悄悄当作通过。
            eprintln!(
                "UNAVAILABLE: could not create a junction in {:?}: {created:?}",
                scratch.root
            );
            let _ = std::fs::remove_dir_all(&outside);
            return;
        }

        let error = audit_relative_file(&artifact, "chart/escape.json")
            .expect_err("a junction redirected a listed path");
        let _ = std::fs::remove_dir_all(&outside);
        match error {
            Audit::Rejected(rejection) => assert_eq!(rejection.reason, RejectReason::Symlink),
            Audit::Io(error) => panic!("expected a symlink rejection, got IO error {error}"),
        }
    }
}
