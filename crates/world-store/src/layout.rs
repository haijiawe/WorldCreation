//! Canonical on-disk layout of one world's save data (`docs/05` §9.1).
//!
//! ```text
//! <app_data>/worlds/<world_id>/
//! ├─ world.sqlite
//! ├─ narrative.sqlite        (side channel, see [`NARRATIVE_FILE`])
//! ├─ growth/journal.jsonl    (growth export, see [`GROWTH_DIR`])
//! ├─ growth/names.json
//! ├─ snapshots/<blake3>.wcsnap
//! ├─ inputs/<first>-<last>.wcin
//! ├─ exports/
//! ├─ logs/
//! └─ artifacts/
//! ```
//!
//! Deviation: neither `narrative.sqlite` nor `narrative-archive.bin` appears in the tree
//! above, because both landed after `docs/05` 9.1 was written. The first is the prose side
//! channel (JOB-0009); the second is the archived prefix of the narrative log (JOB-0073,
//! OPEN-25). The contract test below asserts only the names `docs/05` guarantees, so it pins
//! neither literal; each file has its own test instead.
//!
//! # Why this module exists
//!
//! The names in that tree belong to exactly one crate: this one. `docs/dependency-rules.json`
//! gives `world-store` `database_scope: world_only`, which means no other module may open the
//! world database — and `just check-boundaries` enforces the stronger form of that: no other
//! module may even *name* the database file.
//!
//! That rule is right, but it used to leave callers with no legal way to construct the paths they
//! must pass to [`crate::SqliteSaveSink::open`]. The result was predictable: `studio-host` and
//! `worldctl` each declared their own `const INDEX_FILE: &str = "world.sqlite"`, duplicating
//! knowledge the owning crate already had, and the boundary checker flagged both. Repeating the
//! literal is the actual defect; the checker only discovered it.
//!
//! So the layout lives here, once, and callers take [`WorldPaths`]. If the layout ever changes,
//! it changes in one place and every caller follows.

use std::path::{Path, PathBuf};

/// Directory under the app data root that holds one directory per world.
pub const WORLDS_DIR: &str = "worlds";

/// The per-world SQLite save index, relative to the world directory.
///
/// This is the only place in the workspace where this name is written down. See the module
/// documentation for why that matters.
pub const WORLD_INDEX_FILE: &str = "world.sqlite";

/// The per-world side channel for model-authored prose, relative to the world directory.
///
/// Unlike [`WORLD_INDEX_FILE`], this file is **additive**: it holds nothing the simulation reads,
/// so a world directory without it is a complete world, and deleting it loses prose but no save.
/// See [`crate::narrative`] for why prose cannot live inside `WorldState`.
///
/// Deviation: `docs/05` §9.1 draws the tree above without this file, because the side channel
/// landed after that document; the note is recorded in
/// `jobs/JOB-0009-being-and-narrative/verification.md` §11. The contract test below asserts only
/// the names `docs/05` guarantees, which is why this one is not in it.
pub const NARRATIVE_FILE: &str = "narrative.sqlite";

/// Directory under the app data root that holds the agent runtime's own files.
///
/// Deliberately not below `worlds/`: the agent database belongs to the application, not to one
/// world, and `docs/05` §9.3 gives it its own file so that losing the agent side channel can
/// never take a world save down with it.
pub const AGENT_DIR: &str = "agent";

/// The agent runtime's own SQLite database, relative to [`AGENT_DIR`].
///
/// This is the only place in the workspace where this name is written down, for the same reason
/// [`WORLD_INDEX_FILE`] is: a second literal in a caller is the defect the boundary checker
/// exists to find. Callers take [`AgentPaths::database`].
///
/// Deviation: `docs/05` §9.3 only promises that the agent owns *a* database outside the world
/// directory, and `docs/09` OPEN-22 leaves this slice to declare the owner. The owner recorded
/// here is `world-store` — the only module allowed to open SQLite at all
/// (`docs/dependency-rules.json`: `world-store` is the sole `world_only` scope, and
/// `agent-runtime` is `io_free`). See [`crate::agent`] for what that means for the runtime.
pub const AGENT_DB_FILE: &str = "agent.sqlite";

/// 应用数据根下存放用户自定义内容包的目录名（JOB-0105）。
///
/// 和 [`WORLDS_DIR`]、[`AGENT_DIR`] 平级，**不**放在某个世界目录里面：一个内容包可以
/// 被多个世界共用，而一个世界目录只能表达"这个世界的存档"，把包塞进去会让"删掉一个世界"
/// 顺带删掉别人正在用的定义。
///
/// 这里只写目录名，不决定目录里怎么排布：内容包自身的文件清单由 `world-content` 的
/// `manifest.json` 说了算，本 crate 不解析它，也不碰它。
pub const CONTENT_PACKS_DIR: &str = "content-packs";

/// Subdirectory holding content-addressed snapshot files, relative to the world directory.
pub const SNAPSHOT_DIR: &str = "snapshots";

/// Subdirectory holding replay input segments, relative to the world directory.
pub const INPUT_DIR: &str = "inputs";

/// Subdirectory for user-facing exports, relative to the world directory.
pub const EXPORT_DIR: &str = "exports";

/// Subdirectory for per-world logs, relative to the world directory.
pub const LOG_DIR: &str = "logs";

/// Subdirectory for derived artifacts, relative to the world directory.
pub const ARTIFACT_DIR: &str = "artifacts";

/// Subdirectory holding the growth journal export, relative to the world directory.
///
/// Like [`EXPORT_DIR`], this directory holds nothing the simulation reads: it is written for a
/// reader outside the app (the training pipeline's `growth.py`), so a world directory without it
/// is a complete world and deleting it loses no save. It is a directory rather than a bare file
/// because the journal never travels alone — it is meaningless without its name index, and the
/// consumer reads the two as one archive (`read_growth_archive`).
pub const GROWTH_DIR: &str = "growth";

/// The growth journal, one JSON record per line, relative to [`GROWTH_DIR`].
///
/// The name is not free: the consumer globs `*.jsonl` recursively under the archive directory it
/// is handed, and `names.json` is read from the same directory by that exact name.
pub const GROWTH_JOURNAL_FILE: &str = "journal.jsonl";

/// The identifier index beside the growth journal, relative to [`GROWTH_DIR`].
///
/// It carries the real names the journal's records must not spell twice: the consumer builds one
/// redaction dictionary from the whole archive, and a per-record copy would be both larger and a
/// second source of truth.
pub const GROWTH_NAMES_FILE: &str = "names.json";

/// Extension of a snapshot file (the container described in `docs/10` §2.3).
pub const SNAPSHOT_SUFFIX: &str = ".wcsnap";

/// Extension of a replay input segment.
pub const INPUT_SUFFIX: &str = ".wcin";

/// The resolved paths of one world's save data.
///
/// Construct it once from the world directory ([`WorldPaths::new`]) or from the app data root plus
/// a world id ([`WorldPaths::under_data_dir`]), then hand `index()` / `snapshots()` to
/// [`crate::SqliteSaveSink::open`]. Nothing here touches the filesystem: creating directories is the
/// caller's job, because a caller that only wants to *read* an existing world should not create one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldPaths {
    root: PathBuf,
}

impl WorldPaths {
    /// Point at an existing world directory.
    ///
    /// The directory is not created and is not required to exist yet.
    #[must_use]
    pub fn new(world_dir: impl Into<PathBuf>) -> Self {
        Self {
            root: world_dir.into(),
        }
    }

    /// Point at `<data_dir>/worlds/<world_id>`.
    ///
    /// `world_id` is the hex form used on disk (`world_domain::WorldId::to_hex`), not the raw
    /// bytes: the directory name is the stable, human-diffable form.
    #[must_use]
    pub fn under_data_dir(data_dir: impl AsRef<Path>, world_id: &str) -> Self {
        Self::new(data_dir.as_ref().join(WORLDS_DIR).join(world_id))
    }

    /// The world's own directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/world.sqlite` — the save index. Pass to [`crate::SqliteSaveSink::open`].
    #[must_use]
    pub fn index(&self) -> PathBuf {
        self.root.join(WORLD_INDEX_FILE)
    }

    /// `<root>/snapshots` — the snapshot directory. Pass to [`crate::SqliteSaveSink::open`].
    #[must_use]
    pub fn snapshots(&self) -> PathBuf {
        self.root.join(SNAPSHOT_DIR)
    }

    /// `<root>/narrative.sqlite` — the side channel for model-authored prose.
    ///
    /// Pass to [`crate::NarrativeStore::open`]. Kept out of [`Self::index`] on purpose: the save
    /// index is a durability protocol with its own schema history, and prose must never be able to
    /// take a save down with it.
    #[must_use]
    pub fn narratives(&self) -> PathBuf {
        self.root.join(NARRATIVE_FILE)
    }

    /// `<root>/narrative-archive.bin` — the archived prefix of the narrative log.
    ///
    /// Pass to [`crate::ArchiveFile::open_or_create`]. The name lives in
    /// [`crate::archive::ARCHIVE_FILE`], so this method and the reader that opens it cannot drift
    /// apart; no other module spells it, exactly like [`Self::index`].
    ///
    /// The archive is not a snapshot and not a side channel: it holds events the world still owns
    /// but no longer keeps in memory. Losing it loses replayable history, so it lives beside the
    /// save index rather than in `artifacts/` or `exports/`.
    #[must_use]
    pub fn archive(&self) -> PathBuf {
        self.root.join(crate::archive::ARCHIVE_FILE)
    }

    /// `<root>/narrative-archive.idx` — the block index beside the archive.
    ///
    /// Derived data: it can be deleted at any time and the next reader rebuilds it from the
    /// archive itself with one scan. It exists so a page of history does not have to be.
    #[must_use]
    pub fn archive_index(&self) -> PathBuf {
        self.root.join(crate::archive::INDEX_FILE)
    }

    /// `<root>/inputs` — replay input segments.
    #[must_use]
    pub fn inputs(&self) -> PathBuf {
        self.root.join(INPUT_DIR)
    }

    /// `<root>/exports` — user-facing exports.
    #[must_use]
    pub fn exports(&self) -> PathBuf {
        self.root.join(EXPORT_DIR)
    }

    /// `<root>/logs` — per-world logs.
    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join(LOG_DIR)
    }

    /// `<root>/artifacts` — derived artifacts.
    #[must_use]
    pub fn artifacts(&self) -> PathBuf {
        self.root.join(ARTIFACT_DIR)
    }

    /// `<root>/growth` — the growth journal export and its name index.
    ///
    /// The directory is where the journal and its names file sit, so the two names are joined by
    /// the crate that owns the layout rather than by the exporter. Nothing is created here: a
    /// world that was never exported has no such directory, exactly like `exports/`.
    #[must_use]
    pub fn growth_dir(&self) -> PathBuf {
        self.root.join(GROWTH_DIR)
    }

    /// Create every directory in the layout that this crate writes to (root, `snapshots`).
    ///
    /// `inputs/`, `exports/`, `logs/` and `artifacts/` belong to other writers, so they are not
    /// created here; a crate that never runs must not leave directories that suggest it did.
    ///
    /// # Errors
    ///
    /// Returns the underlying [`std::io::Error`] if a directory cannot be created.
    pub fn create_save_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(self.snapshots())?;
        Ok(())
    }
}

/// The resolved paths of the agent runtime's own data (`<app_data>/agent/`).
///
/// The counterpart of [`WorldPaths`] for the one database that is not a world: the approval
/// queue's file. Nothing here touches the filesystem, for the same reason [`WorldPaths`] does not:
/// a caller that only wants to report where the file *would* be must not create it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPaths {
    root: PathBuf,
}

impl AgentPaths {
    /// Point at `<data_dir>/agent`.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::{Path, PathBuf};
    ///
    /// use world_store::layout::AgentPaths;
    ///
    /// let paths = AgentPaths::under_data_dir(Path::new("data"));
    /// assert_eq!(paths.database(), PathBuf::from("data/agent/agent.sqlite"));
    /// ```
    #[must_use]
    pub fn under_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            root: data_dir.as_ref().join(AGENT_DIR),
        }
    }

    /// The directory itself.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/agent.sqlite` — pass to [`crate::AgentStore::open`].
    #[must_use]
    pub fn database(&self) -> PathBuf {
        self.root.join(AGENT_DB_FILE)
    }

    /// Create the directory the database lives in.
    ///
    /// # Errors
    ///
    /// Returns the underlying [`std::io::Error`] if a directory cannot be created.
    pub fn create_dir(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_matches_the_documented_tree() {
        // `docs/05` §9.1. These literals are the contract; if the document changes, this test is
        // the thing that notices, because nothing else in the workspace may spell them.
        assert_eq!(WORLDS_DIR, "worlds");
        assert_eq!(WORLD_INDEX_FILE, "world.sqlite");
        assert_eq!(SNAPSHOT_DIR, "snapshots");
        assert_eq!(INPUT_DIR, "inputs");
        assert_eq!(EXPORT_DIR, "exports");
        assert_eq!(LOG_DIR, "logs");
        assert_eq!(ARTIFACT_DIR, "artifacts");
        assert_eq!(SNAPSHOT_SUFFIX, ".wcsnap");
        assert_eq!(INPUT_SUFFIX, ".wcin");
    }

    #[test]
    fn under_data_dir_puts_the_world_where_the_document_says() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(paths.root(), Path::new("data/worlds/0123456789abcdef"));
        assert_eq!(
            paths.index(),
            PathBuf::from("data/worlds/0123456789abcdef/world.sqlite")
        );
        assert_eq!(
            paths.snapshots(),
            PathBuf::from("data/worlds/0123456789abcdef/snapshots")
        );
        assert_eq!(
            paths.inputs(),
            PathBuf::from("data/worlds/0123456789abcdef/inputs")
        );
    }

    #[test]
    fn the_side_channel_is_its_own_file_beside_the_save_index() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(NARRATIVE_FILE, "narrative.sqlite");
        assert_eq!(
            paths.narratives(),
            PathBuf::from("data/worlds/0123456789abcdef/narrative.sqlite")
        );
        assert_ne!(
            paths.narratives(),
            paths.index(),
            "prose must not share a file with the save index"
        );
    }

    #[test]
    fn the_archive_sits_beside_the_save_index_and_never_in_it() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(
            paths.archive(),
            PathBuf::from("data/worlds/0123456789abcdef/narrative-archive.bin")
        );
        assert_ne!(
            paths.archive(),
            paths.index(),
            "archived history must not share a file with the save index"
        );
        assert_ne!(
            paths.archive(),
            paths.narratives(),
            "archived history must not share a file with the prose side channel"
        );
        assert_eq!(
            paths.archive().parent(),
            Some(paths.root()),
            "the archive is a sibling of world.sqlite, not a nested directory"
        );
    }

    #[test]
    fn create_save_dirs_creates_only_what_this_crate_writes() {
        let root = std::env::temp_dir().join(format!(
            "world-store-layout-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let paths = WorldPaths::new(&root);
        paths.create_save_dirs().expect("create layout dirs");
        assert!(paths.root().is_dir());
        assert!(paths.snapshots().is_dir());
        // Owned by other writers: this crate must not create them.
        assert!(!paths.inputs().exists());
        assert!(!paths.exports().exists());
        assert!(!paths.logs().exists());
        assert!(!paths.artifacts().exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_growth_export_is_a_directory_beside_the_save_index() {
        let paths = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert_eq!(GROWTH_DIR, "growth");
        assert_eq!(GROWTH_JOURNAL_FILE, "journal.jsonl");
        assert_eq!(GROWTH_NAMES_FILE, "names.json");
        assert_eq!(
            paths.growth_dir(),
            PathBuf::from("data/worlds/0123456789abcdef/growth")
        );
        assert_ne!(
            paths.growth_dir(),
            paths.index(),
            "an export must never be able to take the save down with it"
        );

        // The exporter creates this directory; the crate's own save layout must not, for the
        // same reason it does not create `exports/`.
        let root = std::env::temp_dir().join(format!(
            "world-store-growth-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let scratch = WorldPaths::new(&root);
        scratch.create_save_dirs().expect("create layout dirs");
        assert!(
            !scratch.growth_dir().exists(),
            "a world that was never exported has no growth directory"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_agent_database_lives_beside_the_worlds_and_never_inside_one() {
        let agent = AgentPaths::under_data_dir(Path::new("data"));
        assert_eq!(AGENT_DIR, "agent");
        assert_eq!(AGENT_DB_FILE, "agent.sqlite");
        assert_eq!(agent.root(), Path::new("data/agent"));
        assert_eq!(
            agent.database(),
            PathBuf::from("data/agent/agent.sqlite"),
            "the approval queue's file is named in exactly one place"
        );

        let world = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert!(!agent.database().starts_with(world.root()));
        assert_ne!(agent.database(), world.index());
    }

    /// 用户自定义内容包放在应用数据根下，和 `worlds/`、`agent/` 平级。
    ///
    /// 断言三件事：字面量只在这里写一次、它不在任何世界目录里面、它和存档目录不重名。
    #[test]
    fn content_packs_live_beside_the_worlds_and_never_inside_one() {
        assert_eq!(CONTENT_PACKS_DIR, "content-packs");

        let packs = Path::new("data").join(CONTENT_PACKS_DIR);
        assert_eq!(packs, Path::new("data/content-packs"));

        // 一个包可以被多个世界共用，所以它不能挂在某一个世界目录下面：删掉那个世界
        // 就会连带删掉别的世界正在用的定义。
        let world = WorldPaths::under_data_dir(Path::new("data"), "0123456789abcdef");
        assert!(!packs.starts_with(world.root()));

        // 也不能和 worlds/ 撞名，否则"包"和"存档"在盘上就无法区分。
        assert_ne!(packs, Path::new("data").join(WORLDS_DIR));
    }
}
