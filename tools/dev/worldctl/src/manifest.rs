//! The world directory: the layout `world-store` owns, plus one sidecar file of our own.
//!
//! The on-disk layout of a world's save data belongs to exactly one crate.
//! `docs/dependency-rules.json` gives `world-store` the `world_only` database scope, and
//! the boundary checker enforces the strong form of it: no other module may even *name*
//! the database file. So this module does not spell any of that tree — not in code, not in
//! comments, not in tests. Every path comes from [`world_store::WorldPaths`], which is the
//! owning crate's public answer to "where does this world live":
//!
//! * the save index — [`world_store::WorldPaths::index`]
//! * the snapshot directory — [`world_store::WorldPaths::snapshots`]
//! * creating them — [`world_store::WorldPaths::create_save_dirs`]
//!
//! This module adds exactly one file to that layout: [`MANIFEST_FILE`], named by
//! [`MANIFEST_FILE`], which is `worldctl`'s own sidecar and therefore legitimately its to
//! name.
//!
//! # Why a sidecar exists at all
//!
//! [`world_store::SqliteSaveSink`] is opened *for a world id* and deliberately has no
//! "list every world" query, because in the app the id comes from the caller's context. A
//! CLI process has no such context: it is invoked with a directory and must recover the
//! world id, the seed and the archetype from it. Recording them here keeps the save index
//! a pure save index.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use world_store::WorldPaths;

use crate::error::ToolError;

/// The sidecar file name inside a world directory. This one is `worldctl`'s own file, so
/// naming it here duplicates nothing.
pub const MANIFEST_FILE: &str = "worldctl.json";
/// The sidecar's own schema version. A different value is refused, never guessed.
pub const FORMAT_VERSION: u32 = 1;

/// What the CLI remembers about one world directory.
///
/// Everything here is derived from the generated [`world_gen::WorldOutput`] and is
/// therefore reproducible: regenerating the same seed and archetype yields the same
/// `output_blake3` and the same `world_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The sidecar schema version; must equal [`FORMAT_VERSION`].
    pub format_version: u32,
    /// The world id, 32 lowercase hex characters (as `WorldId::to_hex`).
    pub world_id: String,
    /// The generation seed.
    pub world_seed: u64,
    /// The archetype name used to generate the world.
    pub archetype: String,
    /// The world's display name, from the generator.
    pub world_name: String,
    /// The generator version that produced the world.
    pub generator_version: u32,
    /// The content dataset version the world was generated from.
    pub dataset_version: u32,
    /// `blake3(postcard(WorldOutput))`, lowercase hex. The golden cross-check value.
    pub output_blake3: String,
    /// The save generation `new` wrote (always `1`), recorded so a reader can tell a
    /// freshly created world from a populated one without opening the index.
    pub initial_generation: u64,
}

impl Manifest {
    /// Reads the sidecar from `world`.
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `2` when the directory is not a world, the file cannot
    /// be read, the JSON is not a manifest, or the manifest format version is unknown.
    pub fn load(world: &WorldDir) -> Result<Self, ToolError> {
        let path = world.manifest_path();
        let text = std::fs::read_to_string(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolError::usage(format!(
                    "{} is not a worldctl world: {} is missing (run `worldctl new` first)",
                    world.root().display(),
                    path.display()
                ))
            } else {
                ToolError::io(format!("could not read {}", path.display()), &error)
            }
        })?;
        let manifest: Self = serde_json::from_str(&text).map_err(|error| {
            ToolError::usage(format!(
                "{} is not a valid worldctl manifest: {error}",
                path.display()
            ))
        })?;
        if manifest.format_version != FORMAT_VERSION {
            return Err(ToolError::usage(format!(
                "{} declares manifest format {}, this build reads {}",
                path.display(),
                manifest.format_version,
                FORMAT_VERSION
            )));
        }
        Ok(manifest)
    }

    /// Writes the sidecar, creating nothing (the directory must exist).
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `2` when the file cannot be written.
    pub fn write(&self, world: &WorldDir) -> Result<(), ToolError> {
        let path = world.manifest_path();
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| ToolError::usage(format!("could not encode the manifest: {error}")))?;
        std::fs::write(&path, format!("{text}\n"))
            .map_err(|error| ToolError::io(format!("could not write {}", path.display()), &error))
    }
}

/// The paths that make up one world directory.
///
/// A thin wrapper over [`WorldPaths`]: the save layout is `world-store`'s knowledge, the
/// sidecar is ours. Nothing here joins layout components by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldDir {
    paths: WorldPaths,
}

impl WorldDir {
    /// Wraps a directory path without touching the filesystem.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            paths: WorldPaths::new(root),
        }
    }

    /// The directory itself.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.paths.root()
    }

    /// The save layout `world-store` owns.
    #[must_use]
    pub fn paths(&self) -> &WorldPaths {
        &self.paths
    }

    /// The `worldctl` sidecar inside the world directory.
    #[must_use]
    pub fn manifest_path(&self) -> PathBuf {
        self.paths.root().join(MANIFEST_FILE)
    }

    /// The save index, from the crate that owns the layout.
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.paths.index()
    }

    /// The snapshot directory, from the crate that owns the layout.
    #[must_use]
    pub fn snapshot_root(&self) -> PathBuf {
        self.paths.snapshots()
    }

    /// Whether the sidecar exists, i.e. whether this looks like a worldctl world.
    #[must_use]
    pub fn is_world(&self) -> bool {
        self.manifest_path().is_file()
    }

    /// Creates the world directory and the save directories `world-store` writes to.
    ///
    /// # Errors
    ///
    /// [`ToolError`] with exit code `2` when the directories cannot be created.
    pub fn create(&self) -> Result<(), ToolError> {
        self.paths.create_save_dirs().map_err(|error| {
            ToolError::io(
                format!(
                    "could not create the world directory {}",
                    self.paths.root().display()
                ),
                &error,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_save_layout_is_world_stores_answer_not_ours() {
        let world = WorldDir::new("w");
        let paths = WorldPaths::new("w");
        assert_eq!(world.index_path(), paths.index());
        assert_eq!(world.snapshot_root(), paths.snapshots());
        assert_eq!(world.root(), paths.root());
        // The sidecar is the one path this crate owns.
        assert_eq!(
            world.manifest_path(),
            PathBuf::from("w").join(MANIFEST_FILE)
        );
    }

    #[test]
    fn a_missing_manifest_names_the_directory_and_refuses() {
        let world = WorldDir::new("definitely/not/a/world");
        let error = Manifest::load(&world).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(
            error.message().contains("not a worldctl world"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn the_manifest_round_trips_through_json() {
        let manifest = Manifest {
            format_version: FORMAT_VERSION,
            world_id: "0".repeat(32),
            world_seed: 1,
            archetype: "realistic_earth".to_owned(),
            world_name: "Testworld".to_owned(),
            generator_version: 1,
            dataset_version: 1,
            output_blake3: "a".repeat(64),
            initial_generation: 1,
        };
        let text = serde_json::to_string(&manifest).expect("encodes");
        let decoded: Manifest = serde_json::from_str(&text).expect("decodes");
        assert_eq!(decoded, manifest);
    }
}
