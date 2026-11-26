//! Path safety for `.wcexport/` artifacts (JOB-0013 §4.2).
//!
//! Import never scans a directory: it reads `manifest.json`, then opens exactly the paths
//! `files[]` names, one by one. That is only safe if every named path is provably inside the
//! artifact, which is what this module establishes *before* any payload file is opened:
//!
//! * the source root must be a real directory, not a link (`not-a-directory` / `symlink`);
//! * every manifest path must be relative, `/`-separated, free of `..`, `.`, drive letters,
//!   UNC prefixes, reserved device names, control characters, and Windows-normalised
//!   trailing dots/spaces (`path-escape`);
//! * no two entries may differ only by ASCII case, including directory prefixes
//!   (`case-collision`) — on Windows `chart/A.json` and `chart/a.json` are one file;
//! * every component of a listed path is re-checked with `symlink_metadata`, so a symlink or
//!   junction cannot redirect a listed file outside the artifact (`symlink`). As a second
//!   line of defence the resolved path must canonicalise under the resolved root.
//!
//! Each rejection carries a [`RejectReason`] whose string form is the exact
//! `details.reason` value the contract freezes.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Largest single payload file the importer will accept: 512 MiB.
pub(crate) const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Largest total payload the importer will accept: 2 GiB.
pub(crate) const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Maximum length of one path component on Windows.
const MAX_COMPONENT_BYTES: usize = 255;

/// The closed set of `details.reason` strings from §4.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RejectReason {
    /// Absolute path, `..`, drive letter, UNC prefix, or other Windows path trickery.
    PathEscape,
    /// A symlink or junction inside the artifact, or a path resolving outside it.
    Symlink,
    /// Two entries that Windows would treat as the same file.
    CaseCollision,
    /// A declared size above the per-file or total budget.
    TooLarge,
    /// The artifact root is absent or not a directory.
    NotADirectory,
}

impl RejectReason {
    /// The frozen `details.reason` string.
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

/// A path-safety rejection: the frozen reason plus a human-readable explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rejection {
    /// The frozen reason category.
    pub(crate) reason: RejectReason,
    /// What exactly was rejected and why.
    pub(crate) message: String,
}

impl Rejection {
    /// Builds a rejection with the given reason.
    pub(crate) fn new(reason: RejectReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }
}

/// Outcome of a filesystem-facing path check.
///
/// A [`Audit::Rejected`] maps to `INVALID_ARGUMENT` with `details.reason`; an [`Audit::Io`]
/// is a genuine environment problem (missing file, permission denied) that maps to
/// `INVALID_ARGUMENT` with a plain message — it is not one of the frozen reasons.
#[derive(Debug)]
pub(crate) enum Audit {
    /// A frozen path-safety rejection.
    Rejected(Rejection),
    /// An IO failure while inspecting the artifact.
    Io(io::Error),
}

impl From<Rejection> for Audit {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

/// Validates one artifact-relative path from `files[]` or the `snapshot` block.
///
/// The accepted grammar is intentionally narrow: `/`-separated components, each 1..=255
/// bytes, none of which is `.`, `..`, empty, a Windows reserved device name, or normalised
/// away by Windows (trailing dot or space). Anything outside that grammar is rejected as
/// `path-escape` because there is no portable meaning for it.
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

/// Rejects two entries that differ only by ASCII case, including shared directory prefixes.
///
/// `files[]` is compared as a single namespace: an entry `chart/x.json` and an entry
/// `Chart/y.json` collide at the directory `chart`, and so does a file `chart` next to a
/// directory `chart/…`, because NTFS cannot hold those pairs distinctly.
pub(crate) fn check_case_collisions<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<(), Rejection> {
    // One entry each for names claimed as a file and names claimed as a directory. A name
    // cannot appear in both: if `chart` is a file then `chart/x.json` cannot exist.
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
                // Identical spelling in the same role is a duplicate path, which the manifest
                // reports separately; it is not a case collision.
                continue;
            }
            namespace.insert(key.latin, claim);
        }
    }
    Ok(())
}

/// Rejects a file whose declared length exceeds [`MAX_FILE_BYTES`].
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

/// Rejects a payload set whose declared total exceeds [`MAX_TOTAL_BYTES`].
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

/// Requires `root` to be an existing real directory.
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

/// Resolves one validated, listed artifact path, refusing links and escapes.
///
/// Each component is inspected with `symlink_metadata` (which does not follow links), so an
/// entry cannot be routed through a symlink or junction. The final path must exist as a
/// regular file and must canonicalise inside the canonical artifact root.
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
        // Only reachable through a reparse point: plain components cannot escape because
        // `validate_relative` already refused `..` and absolute paths.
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

/// One case-insensitive key: the lowercased path plus the original spelling that produced it,
/// and whether the path that produced it names the key as its last component.
struct CaseKey {
    latin: String,
    original: String,
    is_leaf: bool,
}

/// One claim on a case-insensitive name, kept so a rejection can quote both offending entries.
struct Claim {
    spelling: String,
    path: String,
}

/// Every case-insensitive namespace name a path claims: itself and each directory prefix.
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

/// True when `component` names a Windows character device (also with an extension, as in
/// `CON.txt`), which cannot be created as an ordinary file.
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

/// A `path-escape` rejection with a fixed prefix for the offending path.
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
        // Same file, different case.
        let error = check_case_collisions(["world.json", "World.json"])
            .expect_err("file-level case collision accepted");
        assert_eq!(error.reason, RejectReason::CaseCollision);

        // Same directory, different case.
        let error = check_case_collisions(["chart/a.json", "Chart/b.json"])
            .expect_err("directory-level case collision accepted");
        assert_eq!(error.reason, RejectReason::CaseCollision);

        // A file that would become a directory.
        let error = check_case_collisions(["chart", "chart/a.json"])
            .expect_err("file/directory collision accepted");
        assert_eq!(error.reason, RejectReason::CaseCollision);

        // Distinct names sharing a prefix are fine.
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

    /// A scratch directory that removes itself; every test here owns its own root so the
    /// audits run against the real filesystem rather than a mock.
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
            // Junctions need an NTFS volume but no elevation; a non-NTFS temp dir cannot host
            // the malicious package this test exists to build, so state that instead of
            // silently passing as if the check had run.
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
