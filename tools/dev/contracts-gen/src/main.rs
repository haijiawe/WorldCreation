//! contracts-gen — generate the TypeScript wire contract from the Rust DTOs.
//!
//! # Generator decision: `ts-rs` 12.0.1, not `specta`
//!
//! `ts-rs` 12.0.1 is a stable release (MIT) that compiles against this
//! workspace's pinned Rust 1.100 / edition 2024, and it derives `TS` from the
//! same `Serialize`/`Deserialize` types that already define the wire shape, with
//! `serde-compat` (on by default) reading the real `#[serde(...)]` attributes —
//! so `rename_all = "SCREAMING_SNAKE_CASE"`, `skip_serializing_if` and `default`
//! produce exactly the JSON the UI receives (`details?: JsonValue | null`,
//! `"INVALID_ARGUMENT" | ...`). Its `TS` trait exposes `decl()`/`docs()` as
//! plain deterministic strings, so this binary — not a test harness and not a
//! `cargo test` side effect — owns filenames, ordering and file contents.
//! The alternative, `specta` 2.0.0-rc.22 + `specta-typescript` 0.0.15, is a
//! release candidate and its export path is built around `tauri-specta` v2,
//! which is not published on the registry (only `tauri-specta` 1.0.2, the old
//! v1 API), so it would have meant a pre-release dependency plus a hand-rolled
//! export step anyway. `ts-rs` stable gave the same result with less risk.
//!
//! # Layout
//!
//! A single `bindings.ts` plus an `index.ts` barrel (chosen over one file per
//! type: the DTOs reference each other — `AppInfoDto::view_mode: ViewMode`,
//! `ApiError::code: ErrorCode` — and one file removes the whole import-graph
//! problem, so the output cannot drift into broken relative imports). Every
//! fieldless enum additionally gets machine-readable value widgets: a
//! PascalCase-keyed `as const` object (`ErrorCode.Backpressure`) and a
//! SCREAMING_SNAKE_CASE readonly tuple (`ERROR_CODES`, `VIEW_MODES`) for
//! iteration and `includes` guards. Both are derived from the Rust enum by
//! `wire_values!`, so they cannot disagree with serde.
//!
//! # Determinism
//!
//! * type declarations are sorted by their TypeScript name
//! * enum value objects keep Rust declaration order (also stable)
//! * LF endings only, UTF-8 without BOM, trailing whitespace stripped (ts-rs
//!   emits one trailing space on multi-line declarations), no timestamps, no
//!   absolute paths, and nothing derived from `--out` is written into a file,
//!   so two runs into two different directories are byte-identical
//! * the out directory is cleared first (this generator only removes `*.ts`
//!   files and dotfiles it could have written) so renamed/deleted Rust types
//!   cannot linger
//!
//! Exit codes: `0` success, `1` generation failure, `2` unusable arguments
//! (including an out directory that holds files this generator did not write).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use app_api::content::{
    ContentPackArchiveReport, ContentPackDetail, ContentPackFile, ContentPackFileContent,
    ContentPackList, ContentPackRejection, ContentPackSummary, ContentPackVerification,
    CreateContentPackRequest, CreatedWorldReport,
};
use app_api::history::{EntityHistoryDto, EntityHistoryRow, HistoryRequest};
use app_api::layer_view::{LayerView, WorldLayerViewDto};
use app_api::projection::{
    BeingRow, BirthRow, CalendarFields, EventRow, HouseholdSummary, ProjectionPage,
    ProjectionRequest, ProjectionRow, ProjectionView, WorldOverviewRow, WorldSummary,
};
use app_api::sky::{CitySkyRow, SkyMoonRow, SkyTermRow, SkyViewDto};
use app_api::state_view::civilization::{CivilizationView, NextTechRow, TechRow};
use app_api::state_view::ecology::{EcologyView, SpeciesRow, TrophicRow};
use app_api::state_view::economy::{EconomyView, GoodDefRow, GoodRow, MarketRow, PurseRow};
use app_api::state_view::geography::{
    CityRow, GeographyView, LocationRow, RegionFlowRow, RegionRow,
};
use app_api::state_view::health::{ClinicRow, HealthAgeBand, HealthView};
use app_api::state_view::material::{
    DepositGoodRow, FieldCropRow, HerdBreedRow, LocationMaterialRow, MaterialEntityRow,
    MaterialView, ParcelKindRow, RegionMaterialRow, StructureWorkRow, VehicleWorkRow,
};
use app_api::state_view::{StateView, WorldStateViewDto};
use app_api::views::coverage::{Coverage, KindCoverage};
use app_api::views::culture::{BuildingRow, CultureView, FestivalRow, WorkRow};
use app_api::views::exploration::{
    ColonyRow, ContactRow, DungeonRow, ExpeditionRow, ExplorationView, QuestCloseRow, QuestRow,
    RouteRow,
};
use app_api::views::industry::{IndustryView, InventionRow, PowerRungRow, WorkshopRow};
use app_api::views::military::{
    ArmyRow, BattleRow, MilitaryView, PeaceRow, RankRow, SiegeRow, WarRow,
};
use app_api::views::politics::{
    AscensionRow, CivilWarRow, CorruptionRow, EnvoyOutcomeRow, EnvoyRow, ExamRow, FactionalismRow,
    FallRow, MandateRow, MarriageRow, OfficeRow, PoliticsView, RelationRow, RemovalRow, ReviewRow,
    StandingRow, SuccessionRow, TreatyRow, TurnRow,
};
use app_api::views::stage::{AmbianceRow, AnchorRow, StageView};
use app_api::{
    AiStatusDto, ApiError, AppInfoDto, AppInfoRequest, ErrorCode, ExportReport, ImportReport,
    ViewMode,
};
use ts_rs::{Config, TS};

/// Name of the single generated declaration file.
const BINDINGS_FILE: &str = "bindings.ts";
/// Name of the generated barrel file.
const BARREL_FILE: &str = "index.ts";

/// Fixed banner. Contains no timestamps, no generator version and no paths, so
/// the generated bytes depend only on the Rust DTOs.
const BANNER: &str = "\
// Generated by contracts-gen from the Rust wire DTOs in crates/app-api.
// DO NOT EDIT — regenerate with:
//   cargo run -p contracts-gen -- --out packages/contracts/src/generated
";

/// Why generation stopped. The variant decides the process exit code.
#[derive(Debug)]
enum Error {
    /// Bad command line or an out directory this tool must not touch.
    Usage(String),
    /// Everything was fine, but generating or writing the files failed.
    Failure(String),
}

impl Error {
    fn exit_code(&self) -> u8 {
        match self {
            Error::Usage(_) => 2,
            Error::Failure(_) => 1,
        }
    }

    fn message(&self) -> &str {
        match self {
            Error::Usage(message) | Error::Failure(message) => message,
        }
    }
}

/// One exported TypeScript type: its JSDoc block, its declaration and — for
/// fieldless enums — the `as const` object of wire values.
struct TsType {
    /// TypeScript type name, used as the sort key and duplicate check.
    name: String,
    /// JSDoc block ending in a newline, or an empty string when the Rust type
    /// has no doc comment.
    docs: String,
    /// `type Name = ...;` as rendered by ts-rs (without the `export` keyword).
    decl: String,
    /// Additional value widgets emitted right after the declaration: the
    /// `as const` object of wire values and the readonly array of them (for
    /// enums), else empty.
    extra: Vec<String>,
}

fn usage() -> &'static str {
    "\
usage: contracts-gen --out <dir>

Generates the TypeScript wire contract for the app-api DTOs into <dir>:
  <dir>/bindings.ts   every exported type, declarations sorted by name
  <dir>/index.ts      barrel re-export

<dir> is cleared first: this generator only deletes the *.ts files and dotfiles
it could have written, and refuses to touch a directory holding anything else
(so removed Rust types cannot linger and user files cannot be lost).

exit codes: 0 = success, 1 = generation failure, 2 = unusable arguments
"
}

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("contracts-gen: {}", error.message());
            if matches!(error, Error::Usage(_)) {
                eprint!("{usage}", usage = usage());
            }
            ExitCode::from(error.exit_code())
        }
    }
}

fn run(args: impl Iterator<Item = OsString>) -> Result<(), Error> {
    let requested_out = parse_args(args)?;

    // Render everything before touching the filesystem: a failing generation
    // must not leave the committed contract directory wiped.
    let bindings = render_bindings()?;
    let barrel = render_barrel();

    let out = prepare_out_dir(&requested_out)?;
    write_text(&out.join(BINDINGS_FILE), &bindings)?;
    write_text(&out.join(BARREL_FILE), &barrel)?;

    println!(
        "contracts-gen: wrote {BINDINGS_FILE} and {BARREL_FILE} to {}",
        out.display()
    );
    Ok(())
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<PathBuf, Error> {
    let mut out: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|bad| Error::Usage(format!("argument is not valid UTF-8: {bad:?}")))?;
        match arg.as_str() {
            "--out" => {
                if out.is_some() {
                    return Err(Error::Usage("--out given more than once".to_owned()));
                }
                let value = args
                    .next()
                    .ok_or_else(|| Error::Usage("--out requires a directory argument".to_owned()))?
                    .into_string()
                    .map_err(|bad| {
                        Error::Usage(format!("--out value is not valid UTF-8: {bad:?}"))
                    })?;
                if value.is_empty() {
                    return Err(Error::Usage("--out must not be empty".to_owned()));
                }
                out = Some(PathBuf::from(value));
            }
            "--help" | "-h" => {
                print!("{usage}", usage = usage());
                std::process::exit(0);
            }
            other => {
                return Err(Error::Usage(format!("unknown argument {other:?}")));
            }
        }
    }
    out.ok_or_else(|| Error::Usage("missing required --out <dir>".to_owned()))
}

/// Resolve `--out` to an absolute path, refusing anything this tool must not
/// recurse into, and return the path to write into.
fn prepare_out_dir(requested: &Path) -> Result<PathBuf, Error> {
    let cwd = std::env::current_dir()
        .map_err(|error| Error::Failure(format!("cannot read the current directory: {error}")))?;
    let cwd = normalize(&cwd);
    let target = if requested.is_absolute() {
        normalize(requested)
    } else {
        normalize(&cwd.join(requested))
    };

    if target.parent().is_none() {
        return Err(Error::Usage(format!(
            "refusing to use the filesystem root as --out ({})",
            target.display()
        )));
    }
    if target == cwd || cwd.starts_with(&target) {
        return Err(Error::Usage(format!(
            "refusing to generate into {}: it is the working directory or one of its parents",
            target.display()
        )));
    }

    if target.exists() {
        if !target.is_dir() {
            return Err(Error::Usage(format!(
                "refusing to generate into {}: it exists and is not a directory",
                target.display()
            )));
        }
        clear_out_dir(&target)?;
    }
    fs::create_dir_all(&target)
        .map_err(|error| Error::Failure(format!("cannot create {}: {error}", target.display())))?;
    Ok(target)
}

/// Delete the previous generation so types renamed or removed in Rust cannot
/// linger in the committed contract. Only `*.ts` files and dotfiles are ever
/// deleted; anything else makes this an unusable `--out` instead of data loss.
fn clear_out_dir(dir: &Path) -> Result<(), Error> {
    let entries = fs::read_dir(dir)
        .map_err(|error| Error::Failure(format!("cannot read {}: {error}", dir.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|error| Error::Failure(format!("cannot read {}: {error}", dir.display())))?;
        let name = entry.file_name();
        let name = name.to_string_lossy().into_owned();
        let file_type = entry.file_type().map_err(|error| {
            Error::Failure(format!(
                "cannot inspect {}: {error}",
                entry.path().display()
            ))
        })?;
        let removable = file_type.is_file() && (name.ends_with(".ts") || name.starts_with('.'));
        if !removable {
            return Err(Error::Usage(format!(
                "refusing to clear {}: it contains {name:?}, which contracts-gen did not write; \
                 pass packages/contracts/src/generated or an empty directory",
                dir.display()
            )));
        }
    }
    fs::remove_dir_all(dir)
        .map_err(|error| Error::Failure(format!("cannot clear {}: {error}", dir.display())))?;
    Ok(())
}

fn write_text(path: &Path, body: &str) -> Result<(), Error> {
    debug_assert!(!body.contains('\r'), "generated text must be LF-only");
    debug_assert!(
        !body.starts_with('\u{feff}'),
        "generated text must not start with a BOM"
    );
    fs::write(path, body.as_bytes())
        .map_err(|error| Error::Failure(format!("cannot write {}: {error}", path.display())))
}

/// Render `bindings.ts`: banner, then every type sorted by TypeScript name.
fn render_bindings() -> Result<String, Error> {
    let config = Config::new();
    let types = exported_types(&config)?;

    let mut out = String::new();
    out.push_str(BANNER);

    for (index, ty) in types.values().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&ty.docs);
        out.push_str("export ");
        out.push_str(&ty.decl);
        out.push('\n');
        for block in &ty.extra {
            out.push('\n');
            out.push_str(block);
        }
    }
    // ts-rs emits a trailing space on multi-line declarations (`= { \n`), which
    // `.editorconfig`'s `trim_trailing_whitespace` forbids; normalizing here keeps
    // the generated file lint-clean without hand edits.
    Ok(trim_trailing_whitespace(&out))
}

/// Drop trailing spaces and tabs from every line, keeping the text LF-only and
/// preserving the final newline.
fn trim_trailing_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(line.trim_end_matches([' ', '\t']));
    }
    out
}

fn render_barrel() -> String {
    // Import without the `.ts` extension: the generated package is consumed by
    // bundlers and `moduleResolution: "bundler"`, not by `tsc`-emitted ESM, and
    // a literal `.ts` specifier needs `allowImportingTsExtensions`.
    let stem = BINDINGS_FILE.trim_end_matches(".ts");
    format!("// Generated by contracts-gen. DO NOT EDIT.\nexport * from \"./{stem}\";\n")
}

/// Build `(variant name, wire value)` pairs straight from the Rust enum, and
/// check that serde's output agrees with `as_str()`.
///
/// The `match` over every variant is what makes this safe to maintain: adding a
/// variant to the Rust enum without adding it here leaves the match
/// non-exhaustive, so this generator stops compiling instead of emitting a
/// stale value object.
macro_rules! wire_values {
    ($ty:ty, [$($variant:ident),* $(,)?]) => {{
        // Compile-time drift guard: a new Rust variant that is not listed here
        // makes this closure's `match` non-exhaustive.
        let exhaustive = |variant: $ty| -> &'static str {
            match variant {
                $(<$ty>::$variant => stringify!($variant),)*
            }
        };
        let mut entries: Vec<(&'static str, String)> = Vec::new();
        $(
            {
                let variant = <$ty>::$variant;
                let wire = serde_json::to_value(variant).map_err(|error| {
                    Error::Failure(format!(
                        "cannot serialize {}::{}: {error}",
                        stringify!($ty),
                        stringify!($variant)
                    ))
                })?;
                let wire = wire
                    .as_str()
                    .ok_or_else(|| {
                        Error::Failure(format!(
                            "{}::{} does not serialize to a string ({wire})",
                            stringify!($ty),
                            stringify!($variant)
                        ))
                    })?
                    .to_owned();
                let as_str = variant.as_str();
                if wire != as_str {
                    return Err(Error::Failure(format!(
                        "{}::{} serializes as {wire:?} but as_str() returns {as_str:?}; \
                         the wire value and the stable-string helper disagree",
                        stringify!($ty),
                        stringify!($variant)
                    )));
                }
                entries.push((stringify!($variant), wire));
            }
        )*
        // Force the guard closure to be used, without affecting output.
        debug_assert!({
            let mut all_used = 0usize;
            $(
                let _ = exhaustive(<$ty>::$variant);
                all_used += 1;
            )*
            all_used == entries.len()
        });
        Ok(entries)
    }};
}

/// Every type exported to TypeScript, keyed by TypeScript name (a `BTreeMap`
/// so the output is sorted by name).
fn exported_types(config: &Config) -> Result<BTreeMap<String, TsType>, Error> {
    let mut types: BTreeMap<String, TsType> = BTreeMap::new();

    // Fieldless enums also get machine-readable widgets: an `as const` object
    // (so the UI can write `ErrorCode.Backpressure` and narrow on it) and a
    // readonly tuple of the same wire values (so the UI can iterate and guard
    // with `ERROR_CODES.includes(value)`), both derived from the Rust enum.
    insert(
        &mut types,
        type_of::<ViewMode>(
            config,
            enum_widgets(
                <ViewMode as TS>::name(config),
                "ViewMode",
                &view_mode_wire_values()?,
            ),
        ),
    )?;
    insert(
        &mut types,
        type_of::<ErrorCode>(
            config,
            enum_widgets(
                <ErrorCode as TS>::name(config),
                "ErrorCode",
                &error_code_wire_values()?,
            ),
        ),
    )?;
    insert(&mut types, type_of::<AppInfoRequest>(config, Vec::new()))?;
    insert(&mut types, type_of::<AppInfoDto>(config, Vec::new()))?;
    // §4.7.1: the AI status record the UI reads. It is exported like any other wire
    // DTO — the four `u64` counters arrive as decimal strings because JSON numbers are
    // doubles on the web side, and `mode` arrives as a `String` whose closed set is
    // enforced by `world_ai::status::AiMode`, not by a TypeScript enum. `AiPumpReport`
    // is deliberately NOT exported: §4.7 ruling B gives it no wire field, so exposing it
    // would invite the UI to display a number the contract does not define.
    insert(&mut types, type_of::<AiStatusDto>(config, Vec::new()))?;
    insert(&mut types, type_of::<ApiError>(config, Vec::new()))?;
    // `ApiError::details` is `serde_json::Value`, which ts-rs renders as this
    // type through its `serde-json-impl` feature; it has to be declared here too.
    insert(&mut types, type_of::<serde_json::Value>(config, Vec::new()))?;

    // The projection wire types of contract §5.3. They live in `app_api` and the
    // UI must not hand-write them: a hand-copied `BeingRow` already drifted once
    // (it kept a `food_total_g` field from an earlier sketch while the contract
    // said `location_count`), and nothing catches that but regeneration.
    insert(
        &mut types,
        type_of::<ProjectionView>(
            config,
            enum_widgets(
                <ProjectionView as TS>::name(config),
                "ProjectionView",
                &projection_view_wire_values()?,
            ),
        ),
    )?;
    insert(&mut types, type_of::<ProjectionRequest>(config, Vec::new()))?;
    insert(&mut types, type_of::<ProjectionPage>(config, Vec::new()))?;
    insert(&mut types, type_of::<ProjectionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<CalendarFields>(config, Vec::new()))?;
    insert(&mut types, type_of::<WorldOverviewRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<BeingRow>(config, Vec::new()))?;
    // R21：`BeingRow` 内嵌的出生台账。必须在显式清单里单独登记：
    // ts-rs 生成单个类型时会解析依赖，但本生成器只收集下面列出的类型。
    insert(&mut types, type_of::<BirthRow>(config, Vec::new()))?;
    // R24：`BirthRow` 内嵌的出生户摘要也必须单独登记，原因同上。
    insert(&mut types, type_of::<HouseholdSummary>(config, Vec::new()))?;
    insert(&mut types, type_of::<EventRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<WorldSummary>(config, Vec::new()))?;

    // The §4.1/§4.2 release interchange reports. They are the return values of the
    // `export_world` and `import_world` commands, so the shell that calls those
    // commands needs them; `ImportReport::json_mismatch` in particular is a wire fact
    // the UI must render rather than re-derive.
    insert(&mut types, type_of::<ExportReport>(config, Vec::new()))?;
    insert(&mut types, type_of::<ImportReport>(config, Vec::new()))?;

    // The content-pack surface of JOB-0105: the custom kernel's directory and
    // archive commands. Every type a command returns or accepts is on the wire, so
    // the shell must not hand-write any of them; the byte counts are decimal
    // strings for the same reason the release reports' counters are.
    insert(
        &mut types,
        type_of::<ContentPackSummary>(config, Vec::new()),
    )?;
    insert(&mut types, type_of::<ContentPackFile>(config, Vec::new()))?;
    insert(
        &mut types,
        type_of::<ContentPackVerification>(config, Vec::new()),
    )?;
    insert(&mut types, type_of::<ContentPackDetail>(config, Vec::new()))?;
    insert(
        &mut types,
        type_of::<ContentPackRejection>(config, Vec::new()),
    )?;
    insert(&mut types, type_of::<ContentPackList>(config, Vec::new()))?;
    insert(
        &mut types,
        type_of::<ContentPackArchiveReport>(config, Vec::new()),
    )?;
    // JOB-0113 的读写文档命令：读命令的返回体是作者正在编辑的那一份字节（内容、字节数
    // 与摘要），写命令回的是整份详情。字节数同样走十进制字符串，与上面几个类型一致。
    insert(
        &mut types,
        type_of::<ContentPackFileContent>(config, Vec::new()),
    )?;
    insert(
        &mut types,
        type_of::<CreateContentPackRequest>(config, Vec::new()),
    )?;
    insert(
        &mut types,
        type_of::<CreatedWorldReport>(config, Vec::new()),
    )?;

    // The layer read models of JOB-0059, surfaced by the `world_layer_view` command
    // (JOB-0061). `ts-rs` renders a declaration for one type and *names* the types it
    // mentions, so every reachable type has to be inserted here or the generated file
    // references a name it never declares: the envelope, then the untagged `view`
    // union, then each layer's view struct, its rows, and the `Coverage` block all five
    // share. The order of the inserts does not matter (the map sorts by TS name); the
    // grouping only says why each name is on the wire.
    insert(&mut types, type_of::<WorldLayerViewDto>(config, Vec::new()))?;
    insert(&mut types, type_of::<LayerView>(config, Vec::new()))?;
    insert(&mut types, type_of::<Coverage>(config, Vec::new()))?;
    insert(&mut types, type_of::<KindCoverage>(config, Vec::new()))?;

    // Politics.
    insert(&mut types, type_of::<PoliticsView>(config, Vec::new()))?;
    insert(&mut types, type_of::<OfficeRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<RemovalRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ExamRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ReviewRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<CorruptionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<FactionalismRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<EnvoyRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<EnvoyOutcomeRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<MarriageRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<TreatyRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<AscensionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<TurnRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<MandateRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<FallRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<SuccessionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<CivilWarRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<StandingRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<RelationRow>(config, Vec::new()))?;

    // Military.
    insert(&mut types, type_of::<MilitaryView>(config, Vec::new()))?;
    insert(&mut types, type_of::<WarRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<BattleRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<PeaceRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<RankRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<SiegeRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ArmyRow>(config, Vec::new()))?;

    // Exploration.
    insert(&mut types, type_of::<ExplorationView>(config, Vec::new()))?;
    insert(&mut types, type_of::<DungeonRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<RouteRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ColonyRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ContactRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ExpeditionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<QuestRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<QuestCloseRow>(config, Vec::new()))?;

    // Stage.
    insert(&mut types, type_of::<StageView>(config, Vec::new()))?;
    insert(&mut types, type_of::<AmbianceRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<AnchorRow>(config, Vec::new()))?;

    // Industry.
    insert(&mut types, type_of::<IndustryView>(config, Vec::new()))?;
    insert(&mut types, type_of::<WorkshopRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<InventionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<PowerRungRow>(config, Vec::new()))?;

    // 文化（第六层，系统 24）。与上面五层同形：信封与 untagged 的 `view` 联合体已登记，
    // 这里补 body 与三类行；`ts-rs` 只为插入过的类型渲染声明。
    insert(&mut types, type_of::<CultureView>(config, Vec::new()))?;
    insert(&mut types, type_of::<BuildingRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<WorkRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<FestivalRow>(config, Vec::new()))?;

    // 四块「当前状态」读模型，由 `world_state_view` 曝光。与上面那族成对但不相干：那族把
    // 事件日志 fold 成记录、因此带 `Coverage`，这族直接读 `WorldState` 的字段、根本没有
    // 裁剪这件事。`ts-rs` 只为一个类型渲染声明、只 *提及* 它引用的类型，所以可达闭包里的
    // 每个名字都得在这里插一次：信封、untagged 的 `view` 联合体，再是每层 body 与行。
    // 插入顺序无关紧要（map 按 TS 名排序），分组只说明每个名字为什么在线上。
    insert(&mut types, type_of::<WorldStateViewDto>(config, Vec::new()))?;
    insert(&mut types, type_of::<StateView>(config, Vec::new()))?;

    // 一屏天空（R37）：`sky_view` 的封套、节气行、月相行与城市日照行。它不在上面那五层
    // 里，也不在四块「当前状态」里——读的是同一份状态的公历与天文投影。
    insert(&mut types, type_of::<SkyViewDto>(config, Vec::new()))?;
    insert(&mut types, type_of::<SkyTermRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<SkyMoonRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<CitySkyRow>(config, Vec::new()))?;

    // 地理。
    insert(&mut types, type_of::<GeographyView>(config, Vec::new()))?;
    insert(&mut types, type_of::<RegionRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<CityRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<LocationRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<RegionFlowRow>(config, Vec::new()))?;

    // 健康（R29，R75 补账本）：只读摘要，不占 `StateView` 第六层。
    insert(&mut types, type_of::<HealthView>(config, Vec::new()))?;
    insert(&mut types, type_of::<ClinicRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<HealthAgeBand>(config, Vec::new()))?;

    // 经济。
    insert(&mut types, type_of::<EconomyView>(config, Vec::new()))?;
    insert(&mut types, type_of::<PurseRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<GoodDefRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<MarketRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<GoodRow>(config, Vec::new()))?;

    // 生态。
    insert(&mut types, type_of::<EcologyView>(config, Vec::new()))?;
    insert(&mut types, type_of::<SpeciesRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<TrophicRow>(config, Vec::new()))?;

    // 文明。
    insert(&mut types, type_of::<CivilizationView>(config, Vec::new()))?;
    insert(&mut types, type_of::<TechRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<NextTechRow>(config, Vec::new()))?;

    // 物质。
    insert(&mut types, type_of::<MaterialView>(config, Vec::new()))?;
    insert(&mut types, type_of::<RegionMaterialRow>(config, Vec::new()))?;
    insert(
        &mut types,
        type_of::<LocationMaterialRow>(config, Vec::new()),
    )?;
    insert(&mut types, type_of::<MaterialEntityRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<ParcelKindRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<StructureWorkRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<FieldCropRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<HerdBreedRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<DepositGoodRow>(config, Vec::new()))?;
    insert(&mut types, type_of::<VehicleWorkRow>(config, Vec::new()))?;

    // 器物履历（JOB-0109）。前四块读的是「现在有什么」，这一块读的是「它经历过什么」：
    // 请求、响应封套与一行履历。三者的字段全是 wire 事实，因此和其它读口一样逐个登记。
    insert(&mut types, type_of::<HistoryRequest>(config, Vec::new()))?;
    insert(&mut types, type_of::<EntityHistoryDto>(config, Vec::new()))?;
    insert(&mut types, type_of::<EntityHistoryRow>(config, Vec::new()))?;

    Ok(types)
}

/// Insert by TS name, refusing duplicates: two Rust types must never silently
/// overwrite one another in the generated file.
fn insert(types: &mut BTreeMap<String, TsType>, ty: TsType) -> Result<(), Error> {
    let name = ty.name.clone();
    if types.insert(name.clone(), ty).is_some() {
        return Err(Error::Failure(format!(
            "duplicate TypeScript type name {name:?}"
        )));
    }
    Ok(())
}

fn type_of<T: TS + ?Sized>(config: &Config, extra: Vec<String>) -> TsType {
    let docs = T::docs().unwrap_or_default();
    TsType {
        name: T::name(config),
        docs: if docs.is_empty() || docs.ends_with('\n') {
            docs
        } else {
            format!("{docs}\n")
        },
        decl: T::decl(config),
        extra,
    }
}

/// The two machine-readable widgets for a fieldless enum: a PascalCase-keyed
/// `as const` object for property access, and a SCREAMING_SNAKE_CASE readonly
/// tuple (`ERROR_CODES`, `VIEW_MODES`) for iteration and `includes` guards.
fn enum_widgets(name: String, enum_name: &str, entries: &[(&'static str, String)]) -> Vec<String> {
    let docs = format!("Wire values of `{enum_name}`; match on these, not on display text.");
    vec![
        render_value_object(name, &docs, entries),
        render_value_list(
            &format!("{}S", screaming_snake(enum_name)),
            &format!("Every wire value of `{enum_name}`, in declaration order."),
            entries,
        ),
    ]
}

fn render_value_object(name: String, docs: &str, entries: &[(&'static str, String)]) -> String {
    let mut out = String::new();
    out.push_str(&format!("/**\n * {docs}\n */\nexport const {name} = {{\n"));
    for (variant, wire) in entries {
        // Re-serialize each entry as a JS string literal so a quote or
        // backslash in a wire value cannot produce invalid TypeScript.
        let literal = serde_json::to_string(wire)
            .unwrap_or_else(|error| panic!("cannot quote {wire:?}: {error}"));
        out.push_str(&format!("  {variant}: {literal},\n"));
    }
    out.push_str("} as const;\n");
    out
}

fn render_value_list(name: &str, docs: &str, entries: &[(&'static str, String)]) -> String {
    let mut out = String::new();
    out.push_str(&format!("/**\n * {docs}\n */\nexport const {name} = [\n"));
    for (_variant, wire) in entries {
        let literal = serde_json::to_string(wire)
            .unwrap_or_else(|error| panic!("cannot quote {wire:?}: {error}"));
        out.push_str(&format!("  {literal},\n"));
    }
    out.push_str("] as const;\n");
    out
}

/// `ViewMode` -> `VIEW_MODE`, used to name the tuple widget `VIEW_MODES`.
fn screaming_snake(name: &str) -> String {
    let mut out = String::new();
    for (index, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && index > 0 {
            out.push('_');
        }
        out.extend(ch.to_uppercase());
    }
    out
}

fn view_mode_wire_values() -> Result<Vec<(&'static str, String)>, Error> {
    wire_values!(ViewMode, [Studio, Headless])
}

/// The view names of contract §5.3, re-derived from the Rust enum so the UI can
/// write `ProjectionView.BeingList` instead of a bare string literal.
fn projection_view_wire_values() -> Result<Vec<(&'static str, String)>, Error> {
    wire_values!(ProjectionView, [WorldOverview, BeingList, EventFeed])
}

fn error_code_wire_values() -> Result<Vec<(&'static str, String)>, Error> {
    wire_values!(
        ErrorCode,
        [
            InvalidArgument,
            PermissionDenied,
            StaleProposal,
            ModelUnavailable,
            Backpressure,
            SnapshotCorrupt,
            StaleRevision,
            SnapshotVersionUnsupported,
            ProjectionPayloadTooLarge,
            Internal,
        ]
    )
}

/// Textual path normalization (`"."` and `".."` removed) for paths that may not
/// exist yet, so the safety checks do not need the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding_names(bindings: &str) -> Vec<String> {
        let mut names = Vec::new();
        for line in bindings.lines() {
            if let Some(rest) = line.strip_prefix("export type ")
                && let Some((name, _)) = rest.split_once(" = ")
            {
                names.push(name.to_owned());
            }
        }
        names
    }

    #[test]
    fn bindings_are_byte_stable_lf_only_and_bom_free() {
        let first = render_bindings().expect("render");
        let second = render_bindings().expect("render");
        assert_eq!(first, second, "two renders must be byte-identical");
        assert!(!first.contains('\r'), "generated text must use LF endings");
        assert!(
            !first.starts_with('\u{feff}'),
            "generated text must not have a BOM"
        );
        assert!(
            first.ends_with('\n'),
            "generated text must end with a newline"
        );
        assert!(
            !first.ends_with("\n\n"),
            "generated text must not end with a blank line"
        );
        assert!(
            !first.contains('\\'),
            "generated text must not contain path separators"
        );
        for (index, line) in first.lines().enumerate() {
            assert_eq!(
                line,
                line.trim_end_matches([' ', '\t']),
                "line {} has trailing whitespace",
                index + 1
            );
        }
    }

    #[test]
    fn declarations_are_sorted_by_typescript_name() {
        let bindings = render_bindings().expect("render");
        let names = binding_names(&bindings);
        // A frozen set, not just a sortedness check: a type that silently appears or
        // disappears from the wire changes this list. Growing the surface means updating
        // this list AND `FROZEN_EXPORTED_TYPES` in
        // `packages/contracts/src/contract.test.ts`, on purpose.
        assert_eq!(
            names,
            vec![
                "AiStatusDto".to_owned(),
                "AmbianceRow".to_owned(),
                "AnchorRow".to_owned(),
                "ApiError".to_owned(),
                "AppInfoDto".to_owned(),
                "AppInfoRequest".to_owned(),
                "ArmyRow".to_owned(),
                "AscensionRow".to_owned(),
                "BattleRow".to_owned(),
                "BeingRow".to_owned(),
                "BirthRow".to_owned(),
                "BuildingRow".to_owned(),
                "CalendarFields".to_owned(),
                "CityRow".to_owned(),
                "CitySkyRow".to_owned(),
                "CivilWarRow".to_owned(),
                "CivilizationView".to_owned(),
                "ClinicRow".to_owned(),
                "ColonyRow".to_owned(),
                "ContactRow".to_owned(),
                "ContentPackArchiveReport".to_owned(),
                "ContentPackDetail".to_owned(),
                "ContentPackFile".to_owned(),
                "ContentPackFileContent".to_owned(),
                "ContentPackList".to_owned(),
                "ContentPackRejection".to_owned(),
                "ContentPackSummary".to_owned(),
                "ContentPackVerification".to_owned(),
                "CorruptionRow".to_owned(),
                "Coverage".to_owned(),
                "CreateContentPackRequest".to_owned(),
                "CreatedWorldReport".to_owned(),
                "CultureView".to_owned(),
                "DepositGoodRow".to_owned(),
                "DungeonRow".to_owned(),
                "EcologyView".to_owned(),
                "EconomyView".to_owned(),
                "EntityHistoryDto".to_owned(),
                "EntityHistoryRow".to_owned(),
                "EnvoyOutcomeRow".to_owned(),
                "EnvoyRow".to_owned(),
                "ErrorCode".to_owned(),
                "EventRow".to_owned(),
                "ExamRow".to_owned(),
                "ExpeditionRow".to_owned(),
                "ExplorationView".to_owned(),
                "ExportReport".to_owned(),
                "FactionalismRow".to_owned(),
                "FallRow".to_owned(),
                "FestivalRow".to_owned(),
                "FieldCropRow".to_owned(),
                "GeographyView".to_owned(),
                "GoodDefRow".to_owned(),
                "GoodRow".to_owned(),
                "HealthAgeBand".to_owned(),
                "HealthView".to_owned(),
                "HerdBreedRow".to_owned(),
                "HistoryRequest".to_owned(),
                "HouseholdSummary".to_owned(),
                "ImportReport".to_owned(),
                "IndustryView".to_owned(),
                "InventionRow".to_owned(),
                "JsonValue".to_owned(),
                "KindCoverage".to_owned(),
                "LayerView".to_owned(),
                "LocationMaterialRow".to_owned(),
                "LocationRow".to_owned(),
                "MandateRow".to_owned(),
                "MarketRow".to_owned(),
                "MarriageRow".to_owned(),
                "MaterialEntityRow".to_owned(),
                "MaterialView".to_owned(),
                "MilitaryView".to_owned(),
                "NextTechRow".to_owned(),
                "OfficeRow".to_owned(),
                "ParcelKindRow".to_owned(),
                "PeaceRow".to_owned(),
                "PoliticsView".to_owned(),
                "PowerRungRow".to_owned(),
                "ProjectionPage".to_owned(),
                "ProjectionRequest".to_owned(),
                "ProjectionRow".to_owned(),
                "ProjectionView".to_owned(),
                "PurseRow".to_owned(),
                "QuestCloseRow".to_owned(),
                "QuestRow".to_owned(),
                "RankRow".to_owned(),
                "RegionFlowRow".to_owned(),
                "RegionMaterialRow".to_owned(),
                "RegionRow".to_owned(),
                "RelationRow".to_owned(),
                "RemovalRow".to_owned(),
                "ReviewRow".to_owned(),
                "RouteRow".to_owned(),
                "SiegeRow".to_owned(),
                "SkyMoonRow".to_owned(),
                "SkyTermRow".to_owned(),
                "SkyViewDto".to_owned(),
                "SpeciesRow".to_owned(),
                "StageView".to_owned(),
                "StandingRow".to_owned(),
                "StateView".to_owned(),
                "StructureWorkRow".to_owned(),
                "SuccessionRow".to_owned(),
                "TechRow".to_owned(),
                "TreatyRow".to_owned(),
                "TrophicRow".to_owned(),
                "TurnRow".to_owned(),
                "VehicleWorkRow".to_owned(),
                "ViewMode".to_owned(),
                "WarRow".to_owned(),
                "WorkRow".to_owned(),
                "WorkshopRow".to_owned(),
                "WorldLayerViewDto".to_owned(),
                "WorldOverviewRow".to_owned(),
                "WorldStateViewDto".to_owned(),
                "WorldSummary".to_owned(),
            ]
        );
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "declarations must be sorted by name");
    }

    #[test]
    fn error_code_values_are_the_wire_strings() {
        let bindings = render_bindings().expect("render");
        // The machine-readable widgets the UI is supposed to match on.
        assert!(
            bindings.contains("export const ErrorCode = {"),
            "value object"
        );
        assert!(
            bindings.contains("export const ERROR_CODES = ["),
            "iteration widget"
        );
        for code in [
            "INVALID_ARGUMENT",
            "PERMISSION_DENIED",
            "STALE_PROPOSAL",
            "MODEL_UNAVAILABLE",
            "BACKPRESSURE",
            "SNAPSHOT_CORRUPT",
            "STALE_REVISION",
            "SNAPSHOT_VERSION_UNSUPPORTED",
            "PROJECTION_PAYLOAD_TOO_LARGE",
            "INTERNAL",
        ] {
            assert!(
                bindings.contains(&format!(": \"{code}\",")),
                "missing wire value {code} in the ErrorCode value object"
            );
            assert!(
                bindings.contains(&format!("  \"{code}\",\n")),
                "missing wire value {code} in the ERROR_CODES tuple"
            );
        }
        assert!(bindings.contains("} as const;"), "value object is const");
        assert!(bindings.contains("] as const;"), "tuple is const");
        assert!(
            bindings.contains("export const VIEW_MODES = ["),
            "ViewMode iteration widget"
        );
        assert!(bindings.contains("  \"studio\",\n"));
    }

    #[test]
    fn screaming_snake_names_enum_widgets() {
        assert_eq!(screaming_snake("ErrorCode"), "ERROR_CODE");
        assert_eq!(screaming_snake("ViewMode"), "VIEW_MODE");
        assert_eq!(screaming_snake("ApiError"), "API_ERROR");
    }

    #[test]
    fn wire_values_agree_with_as_str() {
        // `wire_values!` fails generation when serde and `as_str()` disagree;
        // this asserts the happy path returns one entry per variant, in order.
        let codes = error_code_wire_values().expect("wire values");
        assert_eq!(codes.len(), 10);
        assert_eq!(
            codes[0],
            ("InvalidArgument", "INVALID_ARGUMENT".to_owned()),
            "first ErrorCode entry"
        );
        assert_eq!(
            codes[9],
            ("Internal", "INTERNAL".to_owned()),
            "last ErrorCode entry"
        );
        let modes = view_mode_wire_values().expect("wire values");
        assert_eq!(modes.len(), 2);
        assert_eq!(modes[0], ("Studio", "studio".to_owned()));
    }

    #[test]
    fn normalize_resolves_dot_segments() {
        assert_eq!(normalize(Path::new("a/b/../c/./d")), PathBuf::from("a/c/d"));
        assert_eq!(normalize(Path::new("./a")), PathBuf::from("a"));
    }
}
