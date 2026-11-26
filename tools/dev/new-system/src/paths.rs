//! Path resolution and the "never write outside the crate" guard.
//!
//! The tool is allowed to touch exactly one tree: the canonicalised crate directory and
//! nothing else. That is enforced in three layers:
//!
//! 1. [`resolve_layout`] canonicalises `--crate` (resolving `.`/`..` and any symlinks) and
//!    refuses anything whose parent is not a `crates/` directory,
//! 2. symlinked crate / `src` / `src/systems` directories are refused instead of followed,
//! 3. [`ensure_inside`] re-checks every path right before a write, so a future bug elsewhere
//!    cannot silently escape the crate.

use std::path::{Component, Path, PathBuf};

use crate::error::ToolError;

/// Everything the generator needs to know about a target crate, resolved once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// Canonical crate root (symlinks resolved, absolute).
    pub root: PathBuf,
    /// Canonical `src/` directory; always inside `root`.
    pub src: PathBuf,
    /// `<root>/src/systems` (may not exist yet; validated against `root` if it does).
    pub systems: PathBuf,
    /// `<root>/src/lib.rs`.
    pub lib_rs: PathBuf,
    /// `<root>/src/systems/mod.rs` (may not exist yet).
    pub systems_mod_rs: PathBuf,
}

/// Resolve and validate `--crate`, or refuse with a clear message (exit code 2).
pub fn resolve_layout(raw: &Path, cwd: &Path) -> Result<Layout, ToolError> {
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        cwd.join(raw)
    };

    let metadata = match std::fs::symlink_metadata(&candidate) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ToolError::usage(format!(
                "--crate {} does not exist; it must be an existing crate directory directly \
                 under a `crates/` directory",
                display(&candidate)
            )));
        }
        Err(error) => {
            return Err(ToolError::io(
                format!("could not inspect --crate {}", display(&candidate)),
                error,
            ));
        }
    };

    if metadata.file_type().is_symlink() {
        return Err(ToolError::usage(format!(
            "--crate {} is a symlink; refuse to scaffold through a symlinked crate directory",
            display(&candidate)
        )));
    }
    if !metadata.is_dir() {
        return Err(ToolError::usage(format!(
            "--crate {} is not a directory",
            display(&candidate)
        )));
    }

    let root = std::fs::canonicalize(&candidate).map_err(|error| {
        ToolError::io(
            format!("could not canonicalise --crate {}", display(&candidate)),
            error,
        )
    })?;

    let parent = root.parent().ok_or_else(|| {
        ToolError::usage(format!(
            "--crate {} has no parent directory, so it cannot be checked against `crates/`",
            display(&root)
        ))
    })?;
    let parent_name = parent
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !parent_name.eq_ignore_ascii_case("crates") {
        return Err(ToolError::usage(format!(
            "--crate {} resolves to {}, whose parent is {:?}; the crate must live directly \
             under a directory named `crates/` (nothing is ever created outside it)",
            display(&candidate),
            display(&root),
            parent_name
        )));
    }

    if !root.join("Cargo.toml").is_file() {
        return Err(ToolError::usage(format!(
            "--crate {} has no Cargo.toml; it is not a Rust crate",
            display(&root)
        )));
    }

    let src = root.join("src");
    let src = confine(&root, &src, "src")?;
    if !src.is_dir() {
        return Err(ToolError::usage(format!(
            "crate {} has no src/ directory; create the crate entry point first",
            display(&root)
        )));
    }

    let lib_rs = src.join("lib.rs");
    require_plain_file(&root, &lib_rs, "crate entry point")?;

    // `src/systems.rs` would win over `src/systems/mod.rs` in Rust's module resolution, so a
    // generator that wrote into the directory would silently be ignored.
    let single_file_systems = src.join("systems.rs");
    if single_file_systems.exists() {
        return Err(ToolError::usage(format!(
            "crate {} already declares systems in {}; new-system only maintains \
             src/systems/mod.rs — migrate the module into a directory first",
            display(&root),
            display(&single_file_systems)
        )));
    }

    let systems = src.join("systems");
    match std::fs::symlink_metadata(&systems) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(ToolError::usage(format!(
                    "{} is a symlink; refuse to write through a symlinked systems directory",
                    display(&systems)
                )));
            }
            if !metadata.is_dir() {
                return Err(ToolError::usage(format!(
                    "{} exists but is not a directory",
                    display(&systems)
                )));
            }
            confine(&root, &systems, "src/systems")?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(ToolError::io(
                format!("could not inspect {}", display(&systems)),
                error,
            ));
        }
    }

    let systems_mod_rs = systems.join("mod.rs");
    if systems_mod_rs.exists() {
        require_plain_file(&root, &systems_mod_rs, "systems module file")?;
    }

    Ok(Layout {
        root,
        src,
        systems,
        lib_rs,
        systems_mod_rs,
    })
}

/// Canonicalise an existing directory and require it to stay inside `root`.
fn confine(root: &Path, dir: &Path, label: &str) -> Result<PathBuf, ToolError> {
    let canonical = std::fs::canonicalize(dir).map_err(|error| {
        ToolError::io(
            format!("could not canonicalise {label} {}", display(dir)),
            error,
        )
    })?;
    if !canonical.starts_with(root) {
        return Err(ToolError::usage(format!(
            "{label} {} resolves to {}, which is outside the crate {}",
            display(dir),
            display(&canonical),
            display(root)
        )));
    }
    Ok(canonical)
}

/// Require an existing regular file that does not escape the crate through a symlink.
fn require_plain_file(root: &Path, path: &Path, label: &str) -> Result<(), ToolError> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ToolError::usage(format!(
                "crate {} has no {label} at {}; create it first",
                display(root),
                display(path)
            )));
        }
        Err(error) => {
            return Err(ToolError::io(
                format!("could not inspect {}", display(path)),
                error,
            ));
        }
    };
    if metadata.file_type().is_symlink() {
        return Err(ToolError::usage(format!(
            "{} is a symlink; refuse to write through it",
            display(path)
        )));
    }
    if !metadata.is_file() {
        return Err(ToolError::usage(format!(
            "{} is not a regular file",
            display(path)
        )));
    }
    Ok(())
}

/// Last-line-of-defence check before a write: `path` must be a plain descendant of `root`.
pub fn ensure_inside(root: &Path, path: &Path) -> Result<(), ToolError> {
    if path
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(ToolError::usage(format!(
            "refusing to write {}: the path contains a `..` component",
            display(path)
        )));
    }
    if !path.is_absolute() {
        return Err(ToolError::usage(format!(
            "refusing to write {}: the path is not absolute, so it cannot be proven to stay \
             inside {}",
            display(path),
            display(root)
        )));
    }
    if !path.starts_with(root) {
        return Err(ToolError::usage(format!(
            "refusing to write {}: it is outside the crate {}",
            display(path),
            display(root)
        )));
    }
    Ok(())
}

/// Human-readable path: Windows canonicalisation produces `\\?\D:\...`, which is correct but
/// noisy in error messages.
pub fn display(path: &Path) -> String {
    let rendered = path.display().to_string();
    if let Some(rest) = rendered.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = rendered.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    rendered
}

/// Write `contents` to `path` after proving the real target directory is inside `root`.
pub fn write_inside(root: &Path, path: &Path, contents: &str) -> Result<(), ToolError> {
    ensure_inside(root, path)?;
    let parent = path
        .parent()
        .ok_or_else(|| ToolError::usage(format!("{} has no parent directory", display(path))))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| ToolError::io(format!("could not create {}", display(parent)), error))?;
    let canonical_parent = std::fs::canonicalize(parent).map_err(|error| {
        ToolError::io(format!("could not canonicalise {}", display(parent)), error)
    })?;
    if !canonical_parent.starts_with(root) {
        return Err(ToolError::usage(format!(
            "refusing to write {}: its directory resolves to {}, outside the crate {}",
            display(path),
            display(&canonical_parent),
            display(root)
        )));
    }

    let target = canonical_parent.join(
        path.file_name()
            .ok_or_else(|| ToolError::usage(format!("{} has no file name", display(path))))?,
    );
    ensure_inside(root, &target)?;
    if let Ok(metadata) = std::fs::symlink_metadata(&target)
        && metadata.file_type().is_symlink()
    {
        return Err(ToolError::usage(format!(
            "refusing to write {}: it is a symlink",
            display(&target)
        )));
    }
    std::fs::write(&target, contents)
        .map_err(|error| ToolError::io(format!("could not write {}", display(&target)), error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn scratch(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "new-system-paths-{}-{tag}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    /// `tmp/crates/<name>` with a Cargo.toml and a src/lib.rs, i.e. a minimal crate.
    fn fake_crate(parent: &Path, name: &str) -> PathBuf {
        let root = parent.join("crates").join(name);
        std::fs::create_dir_all(root.join("src")).expect("create crate src");
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"x\"\n")
            .expect("write manifest");
        std::fs::write(root.join("src/lib.rs"), "pub fn f() {}\n").expect("write lib.rs");
        root
    }

    #[test]
    fn accepts_a_crate_directly_under_crates() {
        let base = scratch("accept");
        fake_crate(&base, "demo");
        let layout = resolve_layout(Path::new("crates/demo"), &base).expect("layout");
        assert!(layout.root.is_absolute());
        assert!(
            layout.root.ends_with(Path::new("crates/demo").as_os_str())
                || layout.root.ends_with("demo")
        );
        assert_eq!(layout.systems, layout.src.join("systems"));
        assert!(layout.lib_rs.is_file());
    }

    #[test]
    fn rejects_a_directory_not_under_crates() {
        let base = scratch("outside");
        let root = base.join("notcrates").join("demo");
        std::fs::create_dir_all(root.join("src")).expect("create");
        std::fs::write(root.join("Cargo.toml"), "[package]\n").expect("write");
        std::fs::write(root.join("src/lib.rs"), "").expect("write");
        let error = resolve_layout(&root, &base).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("crates/"), "{error}");
    }

    #[test]
    fn rejects_a_nonexistent_crate_path() {
        let base = scratch("missing");
        let error = resolve_layout(Path::new("crates/nope"), &base).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("does not exist"), "{error}");
    }

    #[test]
    fn rejects_a_crate_without_manifest_or_entry_point() {
        let base = scratch("incomplete");
        let root = base.join("crates").join("demo");
        std::fs::create_dir_all(root.join("src")).expect("create");
        let error = resolve_layout(&root, &base).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("Cargo.toml"), "{error}");

        std::fs::write(root.join("Cargo.toml"), "[package]\n").expect("write manifest");
        let error = resolve_layout(&root, &base).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("lib.rs"), "{error}");
    }

    #[test]
    fn rejects_a_crate_that_already_uses_src_systems_rs() {
        let base = scratch("systemrs");
        let root = fake_crate(&base, "demo");
        std::fs::write(root.join("src/systems.rs"), "pub mod a;\n").expect("write systems.rs");
        let error = resolve_layout(&root, &base).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("systems.rs"), "{error}");
    }

    #[test]
    fn ensure_inside_refuses_escapes() {
        let base = scratch("guard");
        let root = fake_crate(&base, "demo");
        let root = std::fs::canonicalize(&root).expect("canonicalise");
        let inside = root.join("src/systems/a.rs");
        assert!(ensure_inside(&root, &inside).is_ok());

        let escape = root.join("..").join("outside.txt");
        let error = ensure_inside(&root, &escape).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        // Exact wording depends on whether the platform resolved `..` lexically; both
        // messages name the reason (parent component or the crate root).
        assert!(
            error.message().contains("..") || error.message().contains("outside the crate"),
            "{error}"
        );

        let outside = base.join("elsewhere.txt");
        assert_eq!(ensure_inside(&root, &outside).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn write_inside_creates_directories_and_writes() {
        let base = scratch("write");
        let root = std::fs::canonicalize(fake_crate(&base, "demo")).expect("canonicalise");
        let path = root.join("src/systems/deep/sample.rs");
        write_inside(&root, &path, "// hi\n").expect("write");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "// hi\n");
    }

    #[test]
    fn write_inside_refuses_a_path_outside_the_crate() {
        let base = scratch("write-outside");
        let root = std::fs::canonicalize(fake_crate(&base, "demo")).expect("canonicalise");
        let outside = base.join("sneaky.txt");
        let error = write_inside(&root, &outside, "nope").unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(
            !outside.exists(),
            "nothing may be written outside the crate"
        );
    }

    #[test]
    fn display_strips_the_windows_verbatim_prefix() {
        assert_eq!(
            display(Path::new(r"\\?\D:\repo\crates\x")),
            r"D:\repo\crates\x"
        );
        assert_eq!(
            display(Path::new(r"\\?\UNC\server\share\x")),
            r"\\server\share\x"
        );
        assert_eq!(display(Path::new("relative/x")), "relative/x");
    }

    /// Symlink creation needs privileges on Windows; when the platform refuses to create the
    /// link the test would prove nothing, so it is skipped rather than faked.
    #[test]
    fn refuses_a_symlinked_src_directory_when_the_platform_allows_links() {
        let base = scratch("symlink");
        let root = fake_crate(&base, "demo");
        let link = root.join("src-link");
        if !try_symlink_dir(&root.join("src"), &link) {
            eprintln!("skipping: this environment does not allow creating directory symlinks");
            return;
        }
        let error = resolve_layout(&link, &base).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(
            error.message().contains("symlink"),
            "expected a symlink refusal, got: {error}"
        );
    }

    #[cfg(windows)]
    fn try_symlink_dir(target: &Path, link: &Path) -> bool {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
    }

    #[cfg(unix)]
    fn try_symlink_dir(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}
