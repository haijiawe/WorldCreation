//! Generation of the System skeleton and detection of canonical types in the target crate.
//!
//! JOB-0002 is where `world-domain` grows `System`/`Stage`/`SystemMetaDescriptor`; the tooling
//! job must not race that work. So the generated file is rendered in one of two modes:
//!
//! * **canonical** — `src/lib.rs` already re-exports the whole vocabulary the skeleton needs
//!   (`SystemMetaDescriptor`, `Stage`, `SystemId`, `Cadence`, `SchemaVersion`), so the skeleton
//!   references `crate::...` directly,
//! * **stand-in** — anything less than that, because the crate exposes nothing yet or only part
//!   of it. The skeleton then carries a local `SystemMetaDescriptor`/`Stage` that is
//!   structurally valid, references no missing type, and says in a TODO that it must be
//!   re-pointed at the canonical types.
//!
//! Generation follows the crate that exists at the moment it runs: a partial exposure must not
//! produce half a canonical declaration, because that is exactly how skeletons stop compiling.
//!
//! Detection is textual and deliberately conservative: only a `pub use`/`pub struct`/`pub enum`
//! /`pub type` line in `src/lib.rs` counts, and a renamed re-export is treated as "not
//! available" rather than guessed at.

use crate::stage::{ALL, Stage};

pub const DESCRIPTOR: &str = "SystemMetaDescriptor";
pub const STAGE: &str = "Stage";
pub const SYSTEM_ID: &str = "SystemId";
pub const CADENCE: &str = "Cadence";
pub const SCHEMA_VERSION: &str = "SchemaVersion";

/// What the target crate exposes at its root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CanonicalSupport {
    pub descriptor: bool,
    pub stage: bool,
    pub system_id: bool,
    pub cadence: bool,
    pub schema_version: bool,
    /// Human-readable explanations of anything the generator chose not to trust.
    pub notes: Vec<String>,
}

impl CanonicalSupport {
    /// Whether the crate exposes enough canonical vocabulary to build a descriptor without
    /// local stand-ins. A partial exposure still falls back to stand-ins: generating half a
    /// canonical declaration is how skeletons stop compiling.
    pub fn full(&self) -> bool {
        self.descriptor && self.stage && self.system_id && self.cadence && self.schema_version
    }

    /// Names the crate root does export, in declaration order.
    pub fn present(&self) -> Vec<&'static str> {
        self.names(true)
    }

    /// Names the skeleton needs but the crate root does not export.
    pub fn missing(&self) -> Vec<&'static str> {
        self.names(false)
    }

    fn names(&self, is_present: bool) -> Vec<&'static str> {
        [
            (DESCRIPTOR, self.descriptor),
            (STAGE, self.stage),
            (SYSTEM_ID, self.system_id),
            (CADENCE, self.cadence),
            (SCHEMA_VERSION, self.schema_version),
        ]
        .into_iter()
        .filter(|(_, present)| *present == is_present)
        .map(|(name, _)| name)
        .collect()
    }

    fn descriptor_path(&self) -> &'static str {
        if self.full() {
            "crate::SystemMetaDescriptor"
        } else {
            "SystemMetaDescriptor"
        }
    }

    fn stage_path(&self) -> &'static str {
        if self.full() { "crate::Stage" } else { "Stage" }
    }
}

/// Inspect `src/lib.rs` for canonical type exposure at the crate root.
pub fn detect_canonical(lib_source: &str) -> CanonicalSupport {
    let mut notes = Vec::new();
    let mut support = CanonicalSupport {
        descriptor: detect_type(lib_source, DESCRIPTOR, &mut notes),
        stage: detect_type(lib_source, STAGE, &mut notes),
        system_id: detect_type(lib_source, SYSTEM_ID, &mut notes),
        cadence: detect_type(lib_source, CADENCE, &mut notes),
        schema_version: detect_type(lib_source, SCHEMA_VERSION, &mut notes),
        notes: Vec::new(),
    };
    if !support.full() && !support.present().is_empty() {
        notes.push(format!(
            "the crate root exposes {} but not {}; the skeleton uses local stand-ins so it \
             compiles today — re-point it at the canonical types once the rest lands",
            support.present().join(", "),
            support.missing().join(", ")
        ));
    }
    support.notes = notes;
    support
}

fn detect_type(lib_source: &str, type_name: &str, notes: &mut Vec<String>) -> bool {
    for declaration in root_declarations(lib_source) {
        let is_use = is_use_start(&declaration);
        if !is_use && !is_root_item_start(&declaration) {
            continue;
        }
        if !contains_word(&declaration, type_name) {
            continue;
        }
        if is_use && declaration.contains(" as ") {
            notes.push(format!(
                "{type_name} is re-exported under a different name; generated code uses a \
                 local stand-in instead of guessing the alias"
            ));
            continue;
        }
        return true;
    }
    false
}

fn is_use_start(code: &str) -> bool {
    code.starts_with("pub use ")
        || code.starts_with("pub(crate) use ")
        || code.starts_with("pub(self) use ")
        || code.starts_with("pub(super) use ")
}

fn is_root_item_start(code: &str) -> bool {
    code.starts_with("pub struct ")
        || code.starts_with("pub enum ")
        || code.starts_with("pub union ")
        || code.starts_with("pub type ")
}

/// Join each root-level declaration into one line, so `pub use version::{\n    SchemaVersion,\n};`
/// is inspected as a single statement. Comment-only lines are dropped; a declaration that spans
/// lines is accumulated until it closes with `;` or `}`.
fn root_declarations(lib_source: &str) -> Vec<String> {
    let mut declarations = Vec::new();
    let mut pending: Option<String> = None;
    for line in lib_source.lines() {
        let code = line.split("//").next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        if let Some(buffer) = pending.as_mut() {
            buffer.push(' ');
            buffer.push_str(code);
            if code.ends_with(';') || code.ends_with('}') {
                declarations.push(buffer.clone());
                pending = None;
            }
            continue;
        }
        let spans_lines = !code.ends_with(';') && !code.ends_with('}');
        if spans_lines && (is_use_start(code) || is_root_item_start(code)) {
            pending = Some(code.to_string());
        } else {
            declarations.push(code.to_string());
        }
    }
    if let Some(buffer) = pending {
        declarations.push(buffer);
    }
    declarations
}

/// Word-boundary `contains`, so `Stage` does not match `StateLens` or `Stages`.
fn contains_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(offset) = text[from..].find(word) {
        let start = from + offset;
        let end = start + word.len();
        let before_ok = start == 0 || !is_word_byte(bytes[start - 1]);
        let after_ok = end == bytes.len() || !is_word_byte(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[derive(Debug, Clone)]
pub struct RenderInput<'a> {
    pub module: &'a str,
    pub stage: Stage,
    pub support: &'a CanonicalSupport,
}

/// Render `<crate>/src/systems/<module>.rs`. Always ends with a newline.
pub fn render_system_module(input: &RenderInput<'_>) -> String {
    let module = input.module;
    let stage = input.stage;
    let stage_path = input.support.stage_path();
    let descriptor_path = input.support.descriptor_path();
    let pascal = pascal_case(module);
    let ordinal = stage.ordinal();
    let stage_name = stage.as_str();
    let order = ALL
        .iter()
        .map(|item| item.as_str())
        .collect::<Vec<_>>()
        .join(" -> ");

    let mut out = String::with_capacity(7000);

    out.push_str(&format!(
        "//! `{module}` — simulation System skeleton, generated by `new-system`.\n\
         //!\n\
         //! # Determinism contract (docs/05-domain-runtime-contracts.md §4.1)\n\
         //!\n\
         //! A system must be pure and deterministic:\n\
         //!\n\
         //! * it reads the world only through the read-only `SystemContext`; it never touches\n\
         //!   the filesystem, the network, a model, or the wall clock;\n\
         //! * it writes only `ChangeSet` mutations — the single applier validates scope,\n\
         //!   version and invariants before committing, so this module must never mutate\n\
         //!   `WorldState` directly;\n\
         //! * the same snapshot + command/proposal log + tick must produce the same change\n\
         //!   buffer on every run and on every platform: no ambient RNG, no `HashMap`\n\
         //!   iteration order leaking into results, no unquantised floats in decisions.\n\
         //!\n\
         //! # Stage and ordering (docs/05 §4.2, §4.3)\n\
         //!\n\
         //! Stage order is fixed ({order}).\n\
         //!\n\
         //! `{module}` declares stage `{stage_name}` (position {ordinal}/9). Commit order is\n\
         //! keyed by stage first, so moving this system to another stage changes simulation\n\
         //! history: treat that as a deterministic-version change — bump `version` and add a\n\
         //! golden/replay note.\n\
         //!\n"
    ));

    if input.support.full() {
        out.push_str(
            "//! # Declaration status\n\
             //!\n\
             //! This crate already exposes canonical type(s) at its root, so the declarations\n\
             //! below use `crate::...`. TODO: confirm the canonical field names/order; the\n\
             //! skeleton encodes the required values, not a second source of truth.\n\n",
        );
    } else {
        out.push_str(
            "//! # Declaration status\n\
             //!\n\
             //! TODO(JOB-0002): this crate does not export the canonical `SystemMetaDescriptor`\n\
             //! or `Stage` yet, so the definitions below are local stand-ins. Once\n\
             //! `world-domain` lands them, re-point this file at\n\
             //! `crate::SystemMetaDescriptor` / `crate::Stage` and delete the stand-ins — keep\n\
             //! the field values.\n\n",
        );
    }

    out.push_str("#![allow(dead_code)] // skeleton: not wired into a system registry yet.\n\n");

    if !input.support.full() {
        // A partial canonical exposure still gets both stand-ins: emitting one canonical and one
        // local type would make the skeleton reference a name it never defines.
        out.push_str(
            "/// Fixed stage order, lowest to highest (docs/05 §4.2).\n\
             ///\n\
             /// Local stand-in for the canonical `Stage`; see the TODO above.\n\
             #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]\n\
             pub enum Stage {\n",
        );
        for item in ALL {
            out.push_str(&format!("    {},\n", item.as_str()));
        }
        out.push_str(
            "}\n\
             \n\
             impl Stage {\n\
             \x20   /// 1-based position in the fixed stage order.\n\
             \x20   pub const fn ordinal(self) -> u8 {\n\
             \x20       match self {\n",
        );
        for item in ALL {
            out.push_str(&format!(
                "            Stage::{} => {},\n",
                item.as_str(),
                item.ordinal()
            ));
        }
        out.push_str(
            "        }\n\
             \x20   }\n\
             }\n\n",
        );
    }

    if !input.support.full() {
        out.push_str(&format!(
            "/// Deterministic declaration of one simulation system.\n\
             ///\n\
             /// Local stand-in for the canonical `SystemMetaDescriptor`; see the TODO above.\n\
             #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
             pub struct SystemMetaDescriptor {{\n\
             \x20   /// Stable registry id: unique in the registry, never renamed casually.\n\
             \x20   pub id: &'static str,\n\
             \x20   /// Stage this system runs in; the leading key of the commit order.\n\
             \x20   pub stage: {stage_path},\n\
             \x20   /// Read lenses this system depends on. TODO: fill in real `StateLens` values.\n\
             \x20   pub reads: &'static [&'static str],\n\
             \x20   /// Write lenses this system may touch. TODO: fill in real `StateLens` values.\n\
             \x20   pub writes: &'static [&'static str],\n\
             \x20   /// Run when `tick - last_run_tick >= cadence`; ticks, never wall-clock seconds.\n\
             \x20   pub cadence: u32,\n\
             \x20   /// Bump whenever behaviour changes; pair the bump with a golden/replay update.\n\
             \x20   pub version: u32,\n\
             \x20   /// `true` only with a test proving sequential and parallel runs hash identically\n\
             \x20   /// (docs/02 §8.2, docs/10 §6). New systems start serial.\n\
             \x20   pub parallel_safe: bool,\n\
             }}\n\n"
        ));
    }

    // Canonical types have newtype fields, so the values differ per mode; stand-ins are plain
    // `&str`/`u32` so that the skeleton stays self-contained and obviously TODO-marked.
    let (id_value, cadence_value, version_value, id_assert, cadence_assert, version_assert) =
        if input.support.full() {
            (
                "crate::SystemId::new(1), // TODO: claim a unique SystemId in the registry"
                    .to_string(),
                "crate::Cadence::EVERY_TICK,".to_string(),
                "crate::SchemaVersion::new(1),".to_string(),
                "        assert_eq!(META.id.get(), 1);\n".to_string(),
                "        assert_eq!(META.cadence.ticks(), 1);\n".to_string(),
                "        assert_eq!(META.version.get(), 1);\n".to_string(),
            )
        } else {
            (
                format!("\"{module}\","),
                "1,".to_string(),
                "1,".to_string(),
                format!("        assert_eq!(META.id, \"{module}\");\n"),
                "        assert_eq!(META.cadence, 1);\n".to_string(),
                "        assert_eq!(META.version, 1);\n".to_string(),
            )
        };

    out.push_str(&format!(
        "/// Position of this system in the fixed stage order, for reviewers and the test below.\n\
         pub const STAGE_ORDINAL: u8 = {ordinal};\n\
         \n\
         /// Static declaration consumed by the system registry.\n\
         pub const META: {descriptor_path} = {descriptor_path} {{\n\
         \x20   id: {id_value}\n\
         \x20   stage: {stage_path}::{stage_name},\n\
         \x20   reads: &[], // TODO: real read lenses — a system may only read what it declares\n\
         \x20   writes: &[], // TODO: real write lenses — a system may only write what it declares\n\
         \x20   cadence: {cadence_value}\n\
         \x20   version: {version_value}\n\
         \x20   parallel_safe: false,\n\
         }};\n\
         \n\
         // TODO: implement `System` once `world-domain` exposes `System`, `SystemContext`,\n\
         // `ChangeSet` and `SystemError`:\n\
         //\n\
         // pub struct {pascal};\n\
         //\n\
         // impl System for {pascal} {{\n\
         //     fn meta(&self) -> SystemMeta {{ META }}\n\
         //     fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {{\n\
         //         todo!(\"{module}\")\n\
         //     }}\n\
         // }}\n\
         \n\
         #[cfg(test)]\n\
         mod tests {{\n\
         \x20   use super::*;\n\
         \n\
         \x20   /// Placeholder test: pins the declaration so review sees a wrong stage/version.\n\
         \x20   #[test]\n\
         \x20   fn {module}_declares_expected_stage_and_starts_serial() {{\n\
         {id_assert}\
         \x20       assert_eq!(META.stage, {stage_path}::{stage_name});\n\
         {ordinal_assert}\
         {version_assert}\
         {cadence_assert}\
         \x20       assert!(!META.parallel_safe, \"a new system is serial until proven parallel-safe\");\n\
         \x20       assert!(META.reads.is_empty(), \"TODO: declare real read lenses\");\n\
         \x20       assert!(META.writes.is_empty(), \"TODO: declare real write lenses\");\n\
         \x20   }}\n\
         }}\n",
        ordinal_assert = if input.support.full() {
            String::new()
        } else {
            "        assert_eq!(META.stage.ordinal(), STAGE_ORDINAL);\n".to_string()
        }
    ));

    out
}

/// `sample_system` → `SampleSystem`, for the commented-out `System` impl.
fn pascal_case(module: &str) -> String {
    module
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            match characters.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), characters.as_str()),
                None => String::new(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn support() -> CanonicalSupport {
        CanonicalSupport::default()
    }

    fn render(module: &str, stage: Stage, support: &CanonicalSupport) -> String {
        render_system_module(&RenderInput {
            module,
            stage,
            support,
        })
    }

    #[test]
    fn renders_a_stand_in_descriptor_when_the_crate_exposes_nothing() {
        let support = support();
        assert!(!support.full());
        let rendered = render("sample_system", Stage::Sense, &support);

        assert!(rendered.contains("pub struct SystemMetaDescriptor {"));
        assert!(rendered.contains("pub enum Stage {"));
        assert!(rendered.contains("pub const META: SystemMetaDescriptor = SystemMetaDescriptor {"));
        assert!(rendered.contains("stage: Stage::Sense,"));
        assert!(rendered.contains("pub const STAGE_ORDINAL: u8 = 3;"));
        assert!(rendered.contains("reads: &[],"));
        assert!(rendered.contains("writes: &[],"));
        assert!(rendered.contains("parallel_safe: false,"));
        assert!(rendered.contains("cadence: 1,"));
        assert!(rendered.contains("version: 1,"));
        assert!(rendered.contains("TODO(JOB-0002)"));
        assert!(rendered.contains("mod tests {"));
        assert!(rendered.contains("fn sample_system_declares_expected_stage_and_starts_serial"));
        assert!(rendered.ends_with("}\n"));
    }

    #[test]
    fn documents_purity_and_determinism() {
        let rendered = render("x", Stage::Sense, &support());
        assert!(rendered.contains("pure and deterministic"));
        assert!(rendered.contains("SystemContext"));
        assert!(rendered.contains("wall clock"));
        assert!(rendered.contains("ChangeSet"));
        assert!(rendered.contains("no unquantised floats in decisions"));
    }

    #[test]
    fn records_the_stage_position_and_full_order() {
        let rendered = render("x", Stage::ResolveDomains, &support());
        assert!(rendered.contains("position 6/9"), "{rendered}");
        assert!(
            rendered.contains("ValidateInputs -> DerivePhysical -> Sense"),
            "{rendered}"
        );
        assert!(rendered.contains("stage: Stage::ResolveDomains,"));
        assert!(rendered.contains("pub const STAGE_ORDINAL: u8 = 6;"));
    }

    #[test]
    fn uses_crate_paths_when_the_crate_reexports_the_canonical_types() {
        let support = CanonicalSupport {
            descriptor: true,
            stage: true,
            system_id: true,
            cadence: true,
            schema_version: true,
            notes: Vec::new(),
        };
        assert!(support.full());
        let rendered = render("sample_system", Stage::Sense, &support);
        assert!(!rendered.contains("pub struct SystemMetaDescriptor {"));
        assert!(!rendered.contains("pub enum Stage {"));
        assert!(rendered.contains(
            "pub const META: crate::SystemMetaDescriptor = crate::SystemMetaDescriptor {"
        ));
        assert!(rendered.contains("id: crate::SystemId::new(1),"));
        assert!(rendered.contains("stage: crate::Stage::Sense,"));
        assert!(rendered.contains("cadence: crate::Cadence::EVERY_TICK,"));
        assert!(rendered.contains("version: crate::SchemaVersion::new(1),"));
        assert!(rendered.contains("assert_eq!(META.stage, crate::Stage::Sense);"));
        assert!(rendered.contains("assert_eq!(META.id.get(), 1);"));
        assert!(rendered.contains("assert_eq!(META.cadence.ticks(), 1);"));
        assert!(rendered.contains("assert_eq!(META.version.get(), 1);"));
        assert!(!rendered.contains("assert_eq!(META.id, \"sample_system\");"));
    }

    #[test]
    fn a_partial_canonical_exposure_falls_back_to_both_stand_ins() {
        // `SystemMetaDescriptor` and `Stage` exist, but the newtypes the descriptor is built
        // from do not: emitting a canonical literal here would not compile.
        let detected = detect_canonical("pub use crate::stage::{Stage, SystemMetaDescriptor};\n");
        assert!(detected.descriptor && detected.stage);
        assert!(!detected.full());
        assert!(detected.notes.iter().any(|note| note.contains("stand-ins")));

        let rendered = render("sample_system", Stage::Sense, &detected);
        assert!(rendered.contains("pub struct SystemMetaDescriptor {"));
        assert!(rendered.contains("pub enum Stage {"));
        assert!(rendered.contains("pub const META: SystemMetaDescriptor = SystemMetaDescriptor {"));
        assert!(!rendered.contains("= crate::SystemMetaDescriptor"));
        assert!(!rendered.contains("stage: crate::Stage::Sense,"));
    }

    #[test]
    fn detects_root_reexports_but_not_submodule_paths() {
        let detected = detect_canonical("pub use crate::systems::meta::SystemMetaDescriptor;\n");
        assert!(detected.descriptor);
        assert!(!detected.stage);
        assert!(!detected.full());
        assert!(
            detected.notes.iter().any(|note| note.contains("not")),
            "a partial exposure is explained: {:?}",
            detected.notes
        );

        let detected = detect_canonical("pub mod meta;\npub struct SystemMetaDescriptor {}\n");
        assert!(detected.descriptor);

        let detected = detect_canonical("pub(crate) use crate::meta::Stage;\n");
        assert!(detected.stage);

        let none = detect_canonical("mod meta;\nuse crate::meta::Stage;\n");
        assert!(!none.stage, "a private import is not a re-export");
        assert!(
            none.notes.is_empty(),
            "nothing was detected, so nothing to explain"
        );
    }

    #[test]
    fn stage_word_matching_does_not_fire_on_state_lens() {
        let detected = detect_canonical("pub use crate::lens::{StateLens, StateLensSet};\n");
        assert!(!detected.stage);
    }

    #[test]
    fn a_multiline_reexport_block_is_detected() {
        // This is the house style in `world-domain`: one `pub use` per module, several names
        // per block, wrapped across lines.
        let detected = detect_canonical(
            "pub use stage::{Cadence, Stage, StateLens, SystemMetaDescriptor};\n\
             pub use time::{Revision, SystemId, Tick};\n\
             pub use version::{\n    DatasetVersion, SchemaVersion, SnapshotVersion,\n};\n",
        );
        assert!(detected.schema_version, "{detected:?}");
        assert!(detected.full(), "all five names are visible: {detected:?}");
    }

    #[test]
    fn a_renamed_reexport_falls_back_to_the_local_stand_in() {
        let detected =
            detect_canonical("pub use crate::meta::SystemMetaDescriptor as Descriptor;\n");
        assert!(!detected.descriptor);
        assert!(!detected.notes.is_empty());
        assert!(
            detected.notes[0].contains("different name"),
            "{:?}",
            detected.notes
        );
    }

    #[test]
    fn pascal_case_converts_snake_case() {
        assert_eq!(pascal_case("sample_system"), "SampleSystem");
        assert_eq!(pascal_case("a"), "A");
        assert_eq!(pascal_case("x1_y2"), "X1Y2");
    }

    #[test]
    fn rendered_code_contains_no_missing_type_references_in_stand_in_mode() {
        let rendered = render("sample_system", Stage::Sense, &support());
        // Every type the skeleton *uses* must be defined in the skeleton itself; the future
        // `System`/`SystemContext`/`ChangeSet` mentions are comments only.
        assert!(!rendered.contains("world_domain::"));
        for line in rendered.lines() {
            if line.contains("SystemContext") || line.contains("ChangeSet") {
                assert!(
                    line.trim_start().starts_with("//"),
                    "no live reference to a type that does not exist yet: {line}"
                );
            }
        }
    }
}
