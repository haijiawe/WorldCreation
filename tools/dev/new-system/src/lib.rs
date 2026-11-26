//! `new-system` — scaffold a deterministic simulation System skeleton.
//!
//! A human adding a system to a crate has to get four things exactly right: the module
//! declaration (twice), the stage (which decides commit order and therefore simulation
//! history), the descriptor shape, and a test. Getting any of them subtly wrong is invisible
//! until replay diverges, so this tool generates them instead of asking for a copy-paste.
//!
//! The work is split into two phases so `--dry-run` is honest:
//!
//! 1. [`plan`] reads the crate, renders every file to its final bytes, and decides the exact
//!    set of changes — no writes at all,
//! 2. [`apply`] writes those exact bytes, each path re-validated against the canonicalised
//!    crate root first (see [`paths`]).
//!
//! Exit codes: `0` scaffold written (or `--dry-run` printed), `2` refused input (bad flag, bad
//! name, duplicate system, stage outside `crates/`), `1` unexpected I/O failure.

pub mod cli;
pub mod diff;
pub mod error;
pub mod modfile;
pub mod paths;
pub mod render;
pub mod stage;

use std::path::{Path, PathBuf};

use crate::cli::{Args, Invocation};
use crate::error::{Kind, ToolError};
use crate::modfile::Placement;
use crate::paths::Layout;
use crate::stage::Stage;

/// What a planned file would do to the crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The file does not exist yet.
    Created,
    /// The file exists and would gain bytes.
    Modified,
    /// The file is already correct; nothing to write.
    Unchanged,
}

/// One file the generator would touch, with both sides of the change.
#[derive(Debug, Clone)]
pub struct PlannedFile {
    pub path: PathBuf,
    pub action: Action,
    /// `None` for a file that does not exist.
    pub old: Option<String>,
    pub new: String,
}

impl PlannedFile {
    /// Unified diff of what [`apply`] would write; empty when nothing changes.
    pub fn diff(&self) -> String {
        diff::unified(self.old.as_deref().unwrap_or(""), &self.new)
    }
}

/// The complete, already-rendered plan for one invocation.
#[derive(Debug, Clone)]
pub struct Report {
    pub layout: Layout,
    pub module: String,
    pub stage: Stage,
    pub dry_run: bool,
    /// In write order: the new module, `src/systems/mod.rs`, then `src/lib.rs`.
    pub files: Vec<PlannedFile>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn changed(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.action != Action::Unchanged)
            .count()
    }
}

/// Resolve the crate, render every file, and describe the changes — without writing anything.
pub fn plan(args: &Args, cwd: &Path) -> Result<Report, ToolError> {
    let layout = paths::resolve_layout(&args.crate_dir, cwd)?;
    let module_path = layout.systems.join(format!("{}.rs", args.name));

    match std::fs::symlink_metadata(&module_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ToolError::usage(format!(
                "{} is a symlink; refusing to write a module through it",
                paths::display(&module_path)
            )));
        }
        Ok(_) => {
            return Err(ToolError::usage(format!(
                "{} already exists: `{}` is already a system in crate {}. Pick another name; a \
                 duplicate is refused, never overwritten",
                paths::display(&module_path),
                args.name,
                paths::display(&layout.root)
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(ToolError::io(
                format!("could not inspect {}", paths::display(&module_path)),
                error,
            ));
        }
    }

    let lib_source = read_text(&layout.lib_rs)?;
    let systems_existing = read_optional(&layout.systems_mod_rs)?;

    let support = render::detect_canonical(&lib_source);
    let rendered = render::render_system_module(&render::RenderInput {
        module: &args.name,
        stage: args.stage,
        support: &support,
    });

    let (systems_content, systems_old, systems_action) = match systems_existing {
        None => (
            modfile::new_systems_module(modfile::SYSTEMS_MODULE_HEADER, &args.name),
            None,
            Action::Created,
        ),
        Some(existing) => {
            let merged = modfile::insert_module_decl(&existing, &args.name, Placement::Sorted);
            let action = if merged.inserted {
                Action::Modified
            } else {
                Action::Unchanged
            };
            (merged.content, Some(existing), action)
        }
    };

    let lib_merged = modfile::insert_module_decl(&lib_source, "systems", Placement::BeforeCfgTest);
    let lib_action = if lib_merged.inserted {
        Action::Modified
    } else {
        Action::Unchanged
    };

    let mut notes = support.notes.clone();
    if support.full() {
        notes.push(format!(
            "crate {} exposes the canonical SystemMetaDescriptor vocabulary, so the skeleton \
             references `crate::...` directly",
            paths::display(&layout.root)
        ));
    } else if support.present().is_empty() {
        notes.push(format!(
            "crate {} does not export `SystemMetaDescriptor`/`Stage` yet, so the skeleton \
             carries local stand-ins and a TODO(JOB-0002) to re-point them",
            paths::display(&layout.root)
        ));
    }
    if systems_action == Action::Unchanged {
        notes.push(format!(
            "src/systems/mod.rs already declares `{}`; no declaration was added",
            args.name
        ));
    }
    if lib_action == Action::Unchanged {
        notes.push(
            "src/lib.rs already declares `pub mod systems;`; no declaration was added".into(),
        );
    }

    let files = vec![
        PlannedFile {
            path: module_path,
            action: Action::Created,
            old: None,
            new: rendered,
        },
        PlannedFile {
            path: layout.systems_mod_rs.clone(),
            action: systems_action,
            old: systems_old,
            new: systems_content,
        },
        PlannedFile {
            path: layout.lib_rs.clone(),
            action: lib_action,
            old: Some(lib_source),
            new: lib_merged.content,
        },
    ];

    Ok(Report {
        layout,
        module: args.name.clone(),
        stage: args.stage,
        dry_run: args.dry_run,
        files,
        notes,
    })
}

/// Write exactly the bytes [`plan`] rendered. Returns the paths actually written.
pub fn apply(report: &Report) -> Result<Vec<PathBuf>, ToolError> {
    let mut written = Vec::new();
    for file in &report.files {
        if file.action == Action::Unchanged {
            continue;
        }
        paths::write_inside(&report.layout.root, &file.path, &file.new)?;
        written.push(file.path.clone());
    }
    Ok(written)
}

/// Entry point used by the binary and by the tests.
pub fn run(argv: &[String]) -> i32 {
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            let error = ToolError::io("could not read the current directory", error);
            print_error(&error);
            return error.exit_code();
        }
    };
    run_from(argv, &cwd)
}

/// [`run`] with an explicit working directory, so tests never depend on the process cwd.
pub fn run_from(argv: &[String], cwd: &Path) -> i32 {
    match cli::parse(argv) {
        Ok(Invocation::Help) => {
            print!("{}", cli::USAGE);
            0
        }
        Ok(Invocation::Run(args)) => match execute(&args, cwd) {
            Ok(()) => 0,
            Err(error) => {
                print_error(&error);
                error.exit_code()
            }
        },
        Err(error) => {
            print_error(&error);
            error.exit_code()
        }
    }
}

fn execute(args: &Args, cwd: &Path) -> Result<(), ToolError> {
    let report = plan(args, cwd)?;
    print_report(&report);

    if args.dry_run {
        println!(
            "\nnew-system: dry run — {} file(s) would change, nothing was written",
            report.changed()
        );
        return Ok(());
    }

    let written = apply(&report)?;
    println!("\nnew-system: wrote {} file(s):", written.len());
    for path in &written {
        println!("  {}", relative_to(&report.layout.root, path));
    }
    print_next_steps(&report);
    Ok(())
}

fn print_report(report: &Report) {
    let root = &report.layout.root;
    println!(
        "new-system: crate {} — module `{}`, stage {} ({}/9)",
        paths::display(root),
        report.module,
        report.stage.as_str(),
        report.stage.ordinal()
    );

    for file in &report.files {
        let name = relative_to(root, &file.path);
        match file.action {
            Action::Unchanged => {
                println!("\n{name}: unchanged");
                continue;
            }
            Action::Created => println!("\n{name}: new file"),
            Action::Modified => println!("\n{name}: modified"),
        }
        println!("--- a/{name}");
        println!("+++ b/{name}");
        print!("{}", file.diff());
    }

    if !report.notes.is_empty() {
        println!();
        for note in &report.notes {
            println!("note: {note}");
        }
    }
}

fn print_next_steps(report: &Report) {
    println!("\nnext steps:");
    println!(
        "  * fill in `META.reads` / `META.writes` for `{}`, then delete the placeholder test's \
         empty-collection assertions",
        report.module
    );
    println!("  * keep the declared stage: it is the leading key of the commit order");
    if !report
        .notes
        .iter()
        .any(|note| note.contains("stand-ins") || note.contains("carries local"))
    {
        println!("  * re-run `cargo test` to prove the module compiles inside the crate");
    } else {
        println!(
            "  * TODO(JOB-0002): re-point the stand-in `SystemMetaDescriptor`/`Stage` at the \
             canonical types once world-domain exports them"
        );
    }
}

fn print_error(error: &ToolError) {
    eprintln!("new-system: error: {}", error.message());
    match error.kind() {
        Kind::Usage => {
            eprintln!("new-system: nothing was written; run `new-system --help` for usage")
        }
        Kind::Failure => {
            eprintln!("new-system: stopped; inspect the message above before re-running")
        }
    }
}

fn read_text(path: &Path) -> Result<String, ToolError> {
    std::fs::read_to_string(path)
        .map_err(|error| ToolError::io(format!("could not read {}", paths::display(path)), error))
}

fn read_optional(path: &Path) -> Result<Option<String>, ToolError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(ToolError::usage(format!(
            "{} is a symlink; refusing to edit a module file through it",
            paths::display(path)
        ))),
        Ok(_) => read_text(path).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(ToolError::io(
            format!("could not inspect {}", paths::display(path)),
            error,
        )),
    }
}

/// Crate-relative path for messages, with forward slashes on every platform.
fn relative_to(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => paths::display(path),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// A throwaway `.../crates/demo-crate` tree, so the parent name passes the path guard.
    struct Scratch {
        root: PathBuf,
        crate_dir: PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            let unique = format!(
                "new-system-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            );
            let root = std::env::temp_dir().join(unique);
            let crate_dir = root.join("crates").join("demo-crate");
            std::fs::create_dir_all(crate_dir.join("src")).expect("create scratch crate");
            std::fs::write(
                crate_dir.join("Cargo.toml"),
                "[package]\nname = \"demo-crate\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
            )
            .expect("write Cargo.toml");
            Scratch { root, crate_dir }
        }

        fn lib_rs(&self, contents: &str) -> &Self {
            std::fs::write(self.crate_dir.join("src").join("lib.rs"), contents)
                .expect("write lib.rs");
            self
        }

        fn systems_mod(&self, contents: &str) -> &Self {
            let systems = self.crate_dir.join("src").join("systems");
            std::fs::create_dir_all(&systems).expect("create systems dir");
            std::fs::write(systems.join("mod.rs"), contents).expect("write systems/mod.rs");
            self
        }

        fn read(&self, relative: &str) -> String {
            std::fs::read_to_string(self.crate_dir.join(relative)).expect("read generated file")
        }

        fn exists(&self, relative: &str) -> bool {
            self.crate_dir.join(relative).exists()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const DEFAULT_LIB: &str =
        "//! demo crate.\n\npub struct Tick(u64);\n\n#[cfg(test)]\nmod tests {\n}\n";

    fn args(crate_dir: &Path, name: &str, stage: Stage, dry_run: bool) -> Args {
        Args {
            crate_dir: crate_dir.to_path_buf(),
            name: name.to_string(),
            stage,
            dry_run,
        }
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn plan_renders_three_files_without_writing_anything() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");

        assert_eq!(report.files.len(), 3);
        assert_eq!(
            report.changed(),
            3,
            "module, systems/mod.rs and lib.rs all change"
        );
        assert_eq!(report.files[0].action, Action::Created);
        assert_eq!(report.files[1].action, Action::Created);
        assert_eq!(
            report.files[2].action,
            Action::Modified,
            "lib.rs gains `pub mod systems;`"
        );

        assert!(
            !scratch.exists("src/systems/sample_system.rs"),
            "plan must not write"
        );
        assert!(!scratch.exists("src/systems/mod.rs"), "plan must not write");
    }

    #[test]
    fn a_fresh_crate_gets_the_module_and_both_declarations() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");

        assert_eq!(
            report.files[2].action,
            Action::Modified,
            "lib.rs needs `pub mod systems;`"
        );

        let module = &report.files[0].new;
        assert!(module.contains("stage: Stage::Sense,"), "{module}");
        assert!(module.contains("pub const META: SystemMetaDescriptor"));
        assert!(module.contains("parallel_safe: false,"));

        let systems = &report.files[1].new;
        assert!(systems.contains("pub mod sample_system;"));

        let lib = &report.files[2].new;
        assert!(lib.contains("pub mod systems;"));
        let declaration = lib.find("pub mod systems;").expect("declaration");
        let test_block = lib.find("#[cfg(test)]").expect("test block");
        assert!(
            declaration < test_block,
            "the declaration goes before the test block"
        );

        assert!(
            !report.files[0].diff().is_empty(),
            "a created file still needs a reviewable diff"
        );
    }

    #[test]
    fn apply_writes_exactly_the_planned_bytes() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");
        let written = apply(&report).expect("apply must succeed");

        assert_eq!(written.len(), 3, "module file, systems/mod.rs and lib.rs");
        assert_eq!(
            scratch.read("src/systems/sample_system.rs"),
            report.files[0].new
        );
        assert_eq!(scratch.read("src/systems/mod.rs"), report.files[1].new);
        assert_eq!(scratch.read("src/lib.rs"), report.files[2].new);
        assert!(scratch.read("src/lib.rs").contains("pub mod systems;"));
    }

    #[test]
    fn a_second_system_is_added_without_duplicating_declarations() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        for name in ["sample_system", "other_system"] {
            let report = plan(
                &args(&scratch.crate_dir, name, Stage::Sense, false),
                &scratch.root,
            )
            .expect("plan must succeed");
            apply(&report).expect("apply must succeed");
        }

        let systems = scratch.read("src/systems/mod.rs");
        assert_eq!(
            systems.matches("pub mod sample_system;").count(),
            1,
            "{systems}"
        );
        assert_eq!(
            systems.matches("pub mod other_system;").count(),
            1,
            "{systems}"
        );
        let lib = scratch.read("src/lib.rs");
        assert_eq!(lib.matches("pub mod systems;").count(), 1, "{lib}");
    }

    #[test]
    fn a_duplicate_system_name_is_refused_before_writing() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");
        apply(&report).expect("apply must succeed");

        let error = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect_err("a duplicate name must be refused");
        assert_eq!(error.exit_code(), 2);
        assert!(error.message().contains("already exists"), "{error}");
        assert_eq!(
            scratch.read("src/systems/sample_system.rs"),
            report.files[0].new,
            "the existing module must not be overwritten"
        );
    }

    #[test]
    fn an_existing_systems_module_gets_one_sorted_declaration() {
        let scratch = Scratch::new();
        scratch
            .lib_rs(DEFAULT_LIB)
            .systems_mod("pub mod alpha;\npub mod zulu;\n");
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");

        assert_eq!(report.files[1].action, Action::Modified);
        let systems = &report.files[1].new;
        let alpha = systems.find("pub mod alpha;").expect("alpha");
        let sample = systems.find("pub mod sample_system;").expect("sample");
        let zulu = systems.find("pub mod zulu;").expect("zulu");
        assert!(
            alpha < sample && sample < zulu,
            "declarations stay sorted: {systems}"
        );
    }

    #[test]
    fn a_preexisting_declaration_without_its_file_is_reported_as_unchanged() {
        let scratch = Scratch::new();
        scratch
            .lib_rs(DEFAULT_LIB)
            .systems_mod("pub mod sample_system;\n");
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");

        assert_eq!(
            report.files[0].action,
            Action::Created,
            "the module file is still missing"
        );
        assert_eq!(report.files[1].action, Action::Unchanged);
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("already declares"))
        );
    }

    #[test]
    fn the_canonical_descriptor_is_preferred_when_the_crate_exports_it() {
        let scratch = Scratch::new();
        scratch.lib_rs(
            "//! demo crate.\n\n\
             pub use crate::meta::{Cadence, Stage, SystemId, SystemMetaDescriptor};\n\
             pub use crate::version::SchemaVersion;\n",
        );
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");

        let module = &report.files[0].new;
        assert!(
            module.contains("pub const META: crate::SystemMetaDescriptor"),
            "{module}"
        );
        assert!(module.contains("stage: crate::Stage::Sense,"));
        assert!(module.contains("id: crate::SystemId::new(1),"));
        assert!(module.contains("version: crate::SchemaVersion::new(1),"));
        assert!(!module.contains("pub struct SystemMetaDescriptor {"));
        assert!(!module.contains("pub enum Stage {"));
    }

    #[test]
    fn a_partial_canonical_exposure_keeps_the_skeleton_compilable() {
        let scratch = Scratch::new();
        scratch.lib_rs(
            "//! demo crate.\n\n\
             pub use crate::meta::SystemMetaDescriptor;\npub use crate::meta::Stage;\n",
        );
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");

        let module = &report.files[0].new;
        assert!(
            module.contains("pub const META: SystemMetaDescriptor"),
            "{module}"
        );
        assert!(module.contains("pub struct SystemMetaDescriptor {"));
        assert!(!module.contains("= crate::SystemMetaDescriptor"));
        assert!(
            report.notes.iter().any(|note| note.contains("stand-ins")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn the_stand_in_mode_is_announced_in_the_notes() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let report = plan(
            &args(&scratch.crate_dir, "sample_system", Stage::Sense, false),
            &scratch.root,
        )
        .expect("plan must succeed");
        assert!(
            report.notes.iter().any(|note| note.contains("stand-ins")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn dry_run_prints_and_writes_nothing() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let code = run_from(
            &strings(&[
                "--crate",
                &scratch.crate_dir.to_string_lossy(),
                "--name",
                "sample_system",
                "--stage",
                "Sense",
                "--dry-run",
            ]),
            &scratch.root,
        );
        assert_eq!(code, 0);
        assert!(!scratch.exists("src/systems/sample_system.rs"));
        assert!(!scratch.exists("src/systems/mod.rs"));
    }

    #[test]
    fn a_real_run_reports_success_and_writes() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let code = run_from(
            &strings(&[
                "--crate",
                &scratch.crate_dir.to_string_lossy(),
                "--name",
                "sample_system",
                "--stage",
                "Sense",
            ]),
            &scratch.root,
        );
        assert_eq!(code, 0);
        assert!(scratch.exists("src/systems/sample_system.rs"));
        assert!(scratch.read("src/lib.rs").contains("pub mod systems;"));
    }

    #[test]
    fn guardrails_return_exit_code_2() {
        let scratch = Scratch::new();
        scratch.lib_rs(DEFAULT_LIB);
        let crate_arg = scratch.crate_dir.to_string_lossy().to_string();

        // missing --name
        assert_eq!(
            run_from(&strings(&["--crate", &crate_arg]), &scratch.root),
            2
        );

        // bad name
        assert_eq!(
            run_from(
                &strings(&["--crate", &crate_arg, "--name", "Bad-Name"]),
                &scratch.root
            ),
            2
        );

        // crate outside a `crates/` directory
        let outside = scratch.root.join("elsewhere").join("crate-a");
        std::fs::create_dir_all(outside.join("src")).expect("create outside crate");
        std::fs::write(outside.join("Cargo.toml"), "[package]\nname = \"a\"\n").expect("toml");
        std::fs::write(outside.join("src").join("lib.rs"), "//! a\n").expect("lib");
        assert_eq!(
            run_from(
                &strings(&[
                    "--crate",
                    &outside.to_string_lossy(),
                    "--name",
                    "sample_system",
                ]),
                &scratch.root
            ),
            2
        );
        assert!(
            !outside.join("src").join("systems").exists(),
            "a refused crate must stay untouched"
        );

        // duplicate
        let run = strings(&["--crate", &crate_arg, "--name", "sample_system"]);
        assert_eq!(run_from(&run, &scratch.root), 0);
        assert_eq!(run_from(&run, &scratch.root), 2);
    }

    #[test]
    fn help_prints_usage_and_exits_zero() {
        assert_eq!(run_from(&strings(&["--help"]), &std::env::temp_dir()), 0);
    }
}
