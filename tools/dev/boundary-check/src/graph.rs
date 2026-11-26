//! The real dependency graph, read from `cargo metadata --no-deps`.
//!
//! Hand-parsing `Cargo.toml` would silently miss `[workspace.dependencies]`
//! inheritance, renames and target-specific tables. `cargo metadata` is the
//! source of truth; `--no-deps` keeps it fast and offline (no registry
//! resolution), which is all this checker needs: the packages and the
//! dependencies they declare.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::error::ToolError;

#[derive(Debug, Clone, Deserialize)]
pub struct Metadata {
    pub packages: Vec<MetaPackage>,
    #[serde(default)]
    pub workspace_members: Vec<String>,
    pub workspace_root: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetaPackage {
    pub name: String,
    pub id: String,
    pub manifest_path: String,
    #[serde(default)]
    pub dependencies: Vec<MetaDependency>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetaDependency {
    /// Name as used by the depending crate (the alias for renamed deps).
    pub name: String,
    /// Original package name when the dependency is renamed.
    #[serde(default)]
    pub rename: Option<String>,
    /// `None` for path (workspace-local) dependencies.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    /// `null` = normal, `"dev"`, `"build"`.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyKind {
    Normal,
    Dev,
    Build,
}

impl DependencyKind {
    fn from_metadata(kind: &Option<String>) -> Self {
        match kind.as_deref() {
            Some("dev") => Self::Dev,
            Some("build") => Self::Build,
            _ => Self::Normal,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Dev => "dev",
            Self::Build => "build",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Dependency {
    /// Name as written by the depending crate.
    pub name: String,
    /// Package name when the dependency is renamed, else same as `name`.
    pub package_name: String,
    pub kind: DependencyKind,
    /// Absolute directory for path dependencies.
    pub path: Option<PathBuf>,
    /// Path dependencies are workspace-local; registry/git ones are external.
    pub workspace_local: bool,
}

#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub manifest_path: PathBuf,
    pub manifest_rel: String,
    pub dir: PathBuf,
    pub dir_rel: String,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Clone)]
pub struct Graph {
    /// Authoritative workspace root, as reported by cargo.
    pub root: PathBuf,
    pub packages: Vec<Package>,
    package_by_dir: BTreeMap<String, usize>,
}

impl Graph {
    pub fn build(meta: &Metadata) -> Result<Self, ToolError> {
        let root = PathBuf::from(&meta.workspace_root);
        let members: std::collections::BTreeSet<&str> =
            meta.workspace_members.iter().map(String::as_str).collect();

        let mut packages = Vec::new();
        for package in &meta.packages {
            if !members.contains(package.id.as_str()) {
                continue;
            }
            let manifest_path = PathBuf::from(&package.manifest_path);
            let dir = manifest_path
                .parent()
                .ok_or_else(|| {
                    ToolError::new(format!(
                        "package {:?} has no manifest directory",
                        package.name
                    ))
                })?
                .to_path_buf();
            let dir_rel = rel_path(&root, &dir).ok_or_else(|| {
                ToolError::new(format!(
                    "workspace member {:?} lives outside the workspace root {}",
                    package.name,
                    root.display()
                ))
            })?;
            let manifest_rel =
                rel_path(&root, &manifest_path).unwrap_or_else(|| format!("{dir_rel}/Cargo.toml"));
            let dependencies = package
                .dependencies
                .iter()
                .map(|dep| Dependency {
                    name: dep.name.clone(),
                    package_name: dep.rename.clone().unwrap_or_else(|| dep.name.clone()),
                    kind: DependencyKind::from_metadata(&dep.kind),
                    path: dep.path.as_ref().map(PathBuf::from),
                    workspace_local: dep.source.is_none() && dep.path.is_some(),
                })
                .collect();
            packages.push(Package {
                name: package.name.clone(),
                manifest_path,
                manifest_rel,
                dir,
                dir_rel,
                dependencies,
            });
        }

        packages.sort_by(|a, b| a.dir_rel.cmp(&b.dir_rel));
        let mut package_by_dir = BTreeMap::new();
        for (index, package) in packages.iter().enumerate() {
            package_by_dir.insert(package.dir_rel.to_ascii_lowercase(), index);
        }

        Ok(Self {
            root,
            packages,
            package_by_dir,
        })
    }

    pub fn index_of_dir(&self, dir: &Path) -> Option<usize> {
        let rel = rel_path(&self.root, dir)?;
        self.package_by_dir.get(&rel.to_ascii_lowercase()).copied()
    }

    pub fn rel_of(&self, path: &Path) -> Option<String> {
        rel_path(&self.root, path)
    }
}

/// Run `cargo metadata --no-deps --format-version 1` in `cargo_dir`.
///
/// Failure is a tool error: without the real graph the checker cannot decide,
/// and must not report success.
pub fn load_metadata(cargo_dir: &Path) -> Result<Metadata, ToolError> {
    let cargo = std::env::var_os("CARGO")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("cargo"));
    let output = Command::new(&cargo)
        .arg("metadata")
        .arg("--no-deps")
        .arg("--format-version")
        .arg("1")
        .current_dir(cargo_dir)
        .output()
        .map_err(|error| {
            ToolError::new(format!(
                "could not run `{} metadata` in {}: {error}",
                cargo.to_string_lossy(),
                cargo_dir.display()
            ))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.lines().take(12).collect::<Vec<_>>().join("\n");
        return Err(ToolError::new(format!(
            "`cargo metadata --no-deps` failed in {} (exit {:?}):\n{detail}",
            cargo_dir.display(),
            output.status.code()
        )));
    }

    serde_json::from_slice(&output.stdout).map_err(|error| {
        ToolError::new(format!("could not parse `cargo metadata` output: {error}"))
    })
}

/// Workspace-relative path with forward slashes.
///
/// `strip_prefix` is lexical and Windows path casing can differ between the
/// metadata and a caller-supplied root, so fall back to a case-insensitive
/// component comparison.
pub fn rel_path(root: &Path, path: &Path) -> Option<String> {
    if let Ok(rel) = path.strip_prefix(root) {
        return Some(join_forward(rel));
    }
    let root_parts = components(root);
    let path_parts = components(path);
    if path_parts.len() < root_parts.len() || root_parts.is_empty() {
        return None;
    }
    for (expected, actual) in root_parts.iter().zip(path_parts.iter()) {
        if !expected.eq_ignore_ascii_case(actual) {
            return None;
        }
    }
    Some(path_parts[root_parts.len()..].join("/"))
}

fn components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            Component::Prefix(prefix) => Some(prefix.as_os_str().to_string_lossy().into_owned()),
            Component::RootDir => Some(String::new()),
            Component::CurDir => None,
            Component::ParentDir => Some("..".to_string()),
        })
        .collect()
}

fn join_forward(rel: &Path) -> String {
    components(rel).join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_path_is_forward_slashed() {
        let root = Path::new("D:/WorldCreation");
        let rel = rel_path(root, Path::new("D:/WorldCreation/crates/world-domain")).unwrap();
        assert_eq!(rel, "crates/world-domain");
    }

    #[test]
    fn rel_path_outside_root_is_none() {
        assert!(rel_path(Path::new("D:/WorldCreation"), Path::new("D:/Elsewhere/x")).is_none());
    }

    #[test]
    fn rel_path_is_case_insensitive_fallback() {
        let root = Path::new("D:/WorldCreation");
        let rel = rel_path(root, Path::new("d:/worldcreation/crates/app-api")).unwrap();
        assert_eq!(rel, "crates/app-api");
    }

    #[test]
    fn dependency_kind_maps_metadata_values() {
        assert_eq!(DependencyKind::from_metadata(&None), DependencyKind::Normal);
        assert_eq!(
            DependencyKind::from_metadata(&Some("dev".to_string())),
            DependencyKind::Dev
        );
        assert_eq!(
            DependencyKind::from_metadata(&Some("build".to_string())),
            DependencyKind::Build
        );
    }
}
