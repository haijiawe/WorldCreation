//! The six subcommands (contract §5.4), each wired to the crate that owns the work.
//!
//! Nothing in this module re-implements a producer: `new` calls `world_gen::generate`,
//! `tick`/`save`/`replay` drive [`world_sim::session::WorldSession`], persistence goes
//! through [`world_store::SqliteSaveSink`], and `query` calls
//! [`app_api::projection::projection_query`]. The module's job is the glue a desktop app
//! would otherwise provide: recover a world id from a directory, loop while the kernel
//! reports backpressure, and map every failure onto the §5.4 exit-code contract.
//!
//! # Why `tick` and `save` both write a generation
//!
//! Each invocation is a separate process, so an in-memory advance would be lost. `tick`
//! therefore commits the state it advanced to — otherwise the next command would read the
//! previous tick and `info` would contradict `tick`. `save` on the same tick is legal and
//! writes another generation: the index is append-only per generation, and a redundant
//! save is exactly what lets `replay` cross-check two independent writes of one tick.
//!
//! # Replay for real
//!
//! [`WorldSession::replay_to`] only compares ticks **this process** advanced through, so a
//! replay that merely opened the latest save and called `replay_to` would compare nothing
//! and always pass. This module therefore starts from the *oldest retained* save, advances
//! forward, and checks every intermediate save's recomputed `state_hash` against the
//! `payload_hash` the index recorded for it — a comparison across processes, not just
//! within one. Divergence in either check is reported the same way: the first diverging
//! tick plus both hashes, and exit code `1`.

use std::path::Path;

use app_api::projection::{ProjectionRequest, ProjectionView, projection_query};
use serde_json::{Value, json};
use world_domain::{Tick, WorldId};
use world_sim::session::{SessionError, WorldSession};
use world_sim::state::WorldState;
use world_sim::systems::default_registry;
use world_store::{SaveError, SaveMeta, SaveSink, SqliteSaveSink};

use crate::cli::{self, Command};
use crate::error::{Exit, ToolError};
use crate::manifest::{FORMAT_VERSION, Manifest, WorldDir};
use crate::wire::{emit, hex32, note};
use crate::world;

/// The one session type this tool builds: the real kernel over the real SQLite index.
type Session = WorldSession<SqliteSaveSink>;

/// Runs one parsed invocation and reports how the process must exit.
///
/// # Errors
///
/// [`ToolError`] carries both the diagnostic and the exit code ([`Exit::Usage`] or
/// [`Exit::Contradiction`]); successful commands return [`Exit::Success`].
pub fn dispatch(command: Command) -> Result<Exit, ToolError> {
    match command {
        Command::Help => {
            eprintln!("{}", cli::USAGE_TEXT);
            Ok(Exit::Success)
        }
        Command::New {
            world_dir,
            seed,
            archetype,
            name,
        } => new(&world_dir, seed, &archetype, name.as_deref()),
        Command::Tick { world_dir, ticks } => tick(&world_dir, ticks),
        Command::Info { world_dir } => info(&world_dir),
        Command::Save { world_dir } => save(&world_dir),
        Command::Replay { world_dir, to } => replay(&world_dir, to),
        Command::Query {
            world_dir,
            view,
            limit,
            cursor,
        } => query(&world_dir, &view, limit, cursor.as_deref()),
        Command::Explain {
            world_dir,
            tick,
            event,
            depth,
        } => explain(&world_dir, tick, event.as_deref(), depth),
    }
}

/// A world directory plus the session opened on it.
struct Opened {
    /// The sidecar: identity the save index cannot answer on its own.
    manifest: Manifest,
    /// A live session, already adopted the latest saved state.
    session: Session,
}

/// Opens `<world-dir>`: manifest → sink → registry → session (contract §5.4 rule 2).
fn open(world_dir: &Path) -> Result<Opened, ToolError> {
    let dir = WorldDir::new(world_dir);
    let manifest = Manifest::load(&dir)?;
    let world_id = parse_world_id(&dir, &manifest)?;
    let sink = SqliteSaveSink::open(&dir.index_path(), &dir.snapshot_root())
        .map_err(|error| save_error("could not open the save index", &error))?;
    let registry = default_registry().map_err(|error| {
        ToolError::contradiction(format!("could not build the system registry: {error}"))
    })?;
    let session = WorldSession::open(world_id, registry, sink)
        .map_err(|error| session_error("could not open the world", &error))?;
    Ok(Opened { manifest, session })
}

/// Recovers the [`WorldId`] the sidecar recorded.
fn parse_world_id(dir: &WorldDir, manifest: &Manifest) -> Result<WorldId, ToolError> {
    WorldId::from_hex(&manifest.world_id).map_err(|error| {
        ToolError::usage(format!(
            "{} records the unusable world id {:?}: {error}",
            dir.root().display(),
            manifest.world_id
        ))
    })
}

/// `worldctl new` — generate a world, materialise it, persist generation 1.
fn new(
    world_dir: &Path,
    seed: u64,
    archetype: &str,
    name: Option<&str>,
) -> Result<Exit, ToolError> {
    let dir = WorldDir::new(world_dir);
    if dir.is_world() {
        return Err(ToolError::usage(format!(
            "{} already holds a world; use `worldctl info` or pick another --world-dir",
            dir.root().display()
        )));
    }

    let archetype = world::parse_archetype(archetype)?;
    let generated = world::generate(archetype, seed, name)?;
    let state = world::materialise(&generated)?;
    let state_hash = world_sim::projection::state_hash(&state);

    dir.create()?;
    let sink = SqliteSaveSink::open(&dir.index_path(), &dir.snapshot_root())
        .map_err(|error| save_error("could not create the save index", &error))?;
    let registry = default_registry().map_err(|error| {
        ToolError::contradiction(format!("could not build the system registry: {error}"))
    })?;
    let mut session = WorldSession::new(state, registry, sink);
    let meta = session
        .save()
        .map_err(|error| session_error("could not write the first save", &error))?;

    let manifest = Manifest {
        format_version: FORMAT_VERSION,
        world_id: generated.world_id.to_hex(),
        world_seed: seed,
        archetype: archetype.as_str().to_owned(),
        world_name: generated.output.name.clone(),
        generator_version: generated.output.generator_version.get(),
        dataset_version: generated.output.dataset_version.get(),
        output_blake3: world::digest_hex(&generated.digest),
        initial_generation: meta.generation,
    };
    manifest.write(&dir)?;

    note(format!(
        "generated {} (seed {seed}, {}) in {}",
        manifest.world_name,
        archetype.as_str(),
        dir.root().display()
    ));
    emit(&json!({
        "kind": "new",
        "world_id": manifest.world_id,
        "world_name": manifest.world_name,
        "world_seed": seed.to_string(),
        "archetype": manifest.archetype,
        "generator_version": manifest.generator_version,
        "dataset_version": manifest.dataset_version,
        "output_blake3": manifest.output_blake3,
        "tick": meta.tick.get().to_string(),
        "revision": meta.revision.get().to_string(),
        "state_hash": hex32(&state_hash),
        "generation": meta.generation.to_string(),
        "snapshot": meta.snapshot.path,
        "world_dir": dir.root().display().to_string(),
    }))?;
    Ok(Exit::Success)
}

/// `worldctl tick` — advance `ticks` ticks, streaming each outcome, then persist.
fn tick(world_dir: &Path, ticks: u32) -> Result<Exit, ToolError> {
    if ticks == 0 {
        return Err(ToolError::usage(
            "--ticks must be at least 1 (a zero-tick advance persists nothing)",
        ));
    }
    let opened = open(world_dir)?;
    let mut session = opened.session;
    let start_tick = session.tick();
    session
        .start()
        .map_err(|error| session_error("could not start the world", &error))?;

    let mut remaining = ticks;
    let mut applied: u32 = 0;
    let mut events: usize = 0;
    let mut mutations: usize = 0;
    while remaining > 0 {
        let before = session.tick();
        let outcomes = session
            .advance(remaining)
            .map_err(|error| session_error("could not advance the world", &error))?;
        let progressed = session.tick().get().saturating_sub(before.get());
        if progressed == 0 {
            return Err(ToolError::contradiction(
                "the kernel accepted no ticks (its tick budget is zero)",
            ));
        }
        applied = applied.saturating_add(u32::try_from(progressed).unwrap_or(u32::MAX));
        remaining = remaining.saturating_sub(u32::try_from(progressed).unwrap_or(u32::MAX));
        for outcome in &outcomes {
            events = events.saturating_add(outcome.events);
            mutations = mutations.saturating_add(outcome.mutations);
            emit(&json!({
                "kind": "tick",
                "tick": outcome.tick.get().to_string(),
                "revision": outcome.revision.get().to_string(),
                "events": outcome.events,
                "mutations": outcome.mutations,
            }))?;
        }
        if let Some(pressure) = session.backpressure() {
            note(format!(
                "backpressure: applied {} of {} ticks this call (budget {}); {} deferred",
                pressure.applied, pressure.requested, pressure.budget, pressure.deferred
            ));
        }
    }

    let meta = session
        .save()
        .map_err(|error| session_error("could not persist the advanced world", &error))?;
    let state_hash = world_sim::projection::state_hash(session.world());
    if state_hash != meta.snapshot.payload_hash {
        return Err(ToolError::contradiction(format!(
            "the save index recorded {} for generation {} but the live world hashes to {}",
            hex32(&meta.snapshot.payload_hash),
            meta.generation,
            hex32(&state_hash)
        )));
    }
    emit(&json!({
        "kind": "tick_summary",
        "from_tick": start_tick.get().to_string(),
        "to_tick": session.tick().get().to_string(),
        "ticks_applied": applied,
        "ticks_requested": ticks,
        "events": events,
        "mutations": mutations,
        "revision": session.world().meta.revision.get().to_string(),
        "state_hash": hex32(&state_hash),
        "generation": meta.generation.to_string(),
    }))?;
    Ok(Exit::Success)
}

/// `worldctl explain` —— 打印一条因果链，每一环标明有证据还是缺（R5a）。
///
/// 参数包不符时**拒绝并退出 1**：换过校准参数的世界不能拿当前常数解释，这是
/// `docs/14:237` 的硬要求，也是这个子命令唯一一处「不给结论」的路径。
fn explain(
    world_dir: &Path,
    tick: Option<u64>,
    event: Option<&str>,
    depth: Option<u32>,
) -> Result<Exit, ToolError> {
    let opened = open(world_dir)?;
    let target = match (tick, event) {
        (Some(tick), None) => crate::explain::Target::Tick(Tick::new(tick)),
        (None, Some(event)) => crate::explain::Target::Event(event.to_owned()),
        // 参数检查在 cli.rs 里已经做过；走到这里说明有人绕过了那条路径，按用法错误报。
        _ => {
            return Err(ToolError::usage(
                "explain needs exactly one of --tick or --event",
            ));
        }
    };
    let depth = depth.unwrap_or(crate::explain::DEFAULT_DEPTH);
    let line = crate::explain::explain(opened.session.world(), &target, depth)?;
    emit(&line)?;
    Ok(Exit::Success)
}

/// `worldctl info` — identity, clock position, counts and the latest save.
fn info(world_dir: &Path) -> Result<Exit, ToolError> {
    let opened = open(world_dir)?;
    let state = opened.session.world();
    let meta = opened.session.last_save();
    let state_hash = world_sim::projection::state_hash(state);

    let alive = state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count();
    emit(&json!({
        "kind": "info",
        "world_id": state.meta.world_id.to_hex(),
        "world_name": state.meta.name,
        "world_seed": state.meta.world_seed.to_string(),
        "archetype": opened.manifest.archetype,
        "output_blake3": opened.manifest.output_blake3,
        "tick": state.meta.tick.get().to_string(),
        "revision": state.meta.revision.get().to_string(),
        "state_hash": hex32(&state_hash),
        "alive_count": alive,
        "being_count": state.society.beings.len(),
        "region_count": state.physical.regions.len(),
        "location_count": state.physical.locations.len(),
        "species_count": state.ecology.species_count,
        "event_count": state.narrative.events.len(),
        "calendar": calendar_wire(state),
        "latest_save": meta.map(save_wire),
    }))?;
    Ok(Exit::Success)
}

/// `worldctl save` — commit the current state as a new generation.
fn save(world_dir: &Path) -> Result<Exit, ToolError> {
    let opened = open(world_dir)?;
    let mut session = opened.session;
    let meta = session
        .save()
        .map_err(|error| session_error("could not write a save", &error))?;
    let state_hash = world_sim::projection::state_hash(session.world());
    if state_hash != meta.snapshot.payload_hash {
        return Err(ToolError::contradiction(format!(
            "the save index recorded {} for generation {} but the live world hashes to {}",
            hex32(&meta.snapshot.payload_hash),
            meta.generation,
            hex32(&state_hash)
        )));
    }
    emit(&json!({
        "kind": "save",
        "tick": meta.tick.get().to_string(),
        "revision": meta.revision.get().to_string(),
        "state_hash": hex32(&state_hash),
        "latest_save": save_wire(&meta),
    }))?;
    Ok(Exit::Success)
}

/// `worldctl replay` — re-simulate from the oldest retained save and verify the history.
fn replay(world_dir: &Path, to: u64) -> Result<Exit, ToolError> {
    let opened = open(world_dir)?;
    let world_id = opened.session.world_id();
    let target = Tick::new(to);

    // Newest first, as `SaveSink::saves` documents.
    let saves = opened
        .session
        .sink()
        .saves(world_id)
        .map_err(|error| save_error("could not list the world's saves", &error))?;
    let Some(newest) = saves.first() else {
        return Err(ToolError::usage(format!(
            "cannot replay {}: the world has no saves",
            world_dir.display()
        )));
    };
    // Replay *verifies* recorded history; it cannot verify ticks that never ran. Without this
    // guard `replay --to 200` would happily simulate 200 ticks forward and then "replay" the
    // trace it had just recorded, which agrees with itself by construction and proves nothing.
    if target > newest.tick {
        return Err(ToolError::usage(format!(
            "cannot replay to tick {to}: the world was last saved at tick {} \
             (run `worldctl tick --ticks {}` first, or replay a recorded tick)",
            newest.tick.get(),
            target.get().saturating_sub(newest.tick.get()),
        )));
    }
    let Some(oldest) = saves.last() else {
        return Err(ToolError::usage(format!(
            "cannot replay {}: the world has no saves",
            world_dir.display()
        )));
    };
    if oldest.tick > target {
        return Err(ToolError::usage(format!(
            "cannot replay to tick {to}: the oldest retained save is at tick {} \
             (retained history is {}..={})",
            oldest.tick.get(),
            oldest.tick.get(),
            saves.first().map_or(0, |newest| newest.tick.get()),
        )));
    }

    // Every save above the baseline must be reproduced tick by tick, newest generation per
    // tick first (so a re-save of one tick is verified once, against the latest write).
    let mut checkpoints: Vec<SaveMeta> = Vec::new();
    for meta in &saves {
        if meta.tick > oldest.tick && meta.tick <= target {
            match checkpoints.last() {
                Some(previous) if previous.tick == meta.tick => {}
                _ => checkpoints.push(meta.clone()),
            }
        }
    }
    checkpoints.sort_by_key(|meta| meta.tick);

    let mut session = opened.session;
    session
        .load_generation(oldest.generation)
        .map_err(|error| session_error("could not load the baseline save", &error))?;
    session
        .start()
        .map_err(|error| session_error("could not start the replay run", &error))?;

    let mut verified: Vec<Value> = Vec::new();
    for checkpoint in &checkpoints {
        advance_to(&mut session, checkpoint.tick)?;
        // A save archives before it encodes, so the recorded payload hash describes the world
        // with the oldest durable prefix already moved out. Reconstructing that same transaction
        // here (in memory: `replay` writes nothing) is what makes the two states comparable at
        // all; if the reconstructed prefix differed from the recorded one, the hashes below
        // would differ and the replay would fail, which is the check staying strict.
        let archived = session.settle_archive();
        if archived > 0 {
            note(format!(
                "reconstructed the archive boundary at tick {} ({archived} durable events)",
                checkpoint.tick.get()
            ));
        }
        let actual = world_sim::projection::state_hash(session.world());
        if actual != checkpoint.snapshot.payload_hash {
            return divergence(
                checkpoint.tick,
                &checkpoint.snapshot.payload_hash,
                &actual,
                oldest,
                target,
            );
        }
        verified.push(json!({
            "tick": checkpoint.tick.get().to_string(),
            "generation": checkpoint.generation.to_string(),
            "state_hash": hex32(&actual),
        }));
    }

    advance_to(&mut session, target)?;
    // The same reconstruction for the target tick, which may sit beyond the last checkpoint.
    session.settle_archive();
    let final_hash = world_sim::projection::state_hash(session.world());
    match session.replay_to(target) {
        Ok(report) => {
            note(format!(
                "replayed {} ticks from the save at tick {} ({}) and matched the trace",
                report.ticks_compared,
                report.baseline_tick.get(),
                oldest.snapshot.path
            ));
            emit(&json!({
                "kind": "replay",
                "world_id": world_id.to_hex(),
                "baseline_tick": report.baseline_tick.get().to_string(),
                "baseline_generation": oldest.generation.to_string(),
                "target_tick": report.target_tick.get().to_string(),
                "ticks_compared": report.ticks_compared,
                "first_divergence": Value::Null,
                "final_hash": report.final_hash.to_hex(),
                "final_revision": report.final_revision.get().to_string(),
                "state_hash": hex32(&final_hash),
                "saves_verified": verified,
            }))?;
            Ok(Exit::Success)
        }
        Err(SessionError::ReplayDiverged {
            divergence: detected,
        }) => divergence(
            detected.tick,
            &detected.expected.get(),
            &detected.actual.get(),
            oldest,
            target,
        ),
        Err(error) => Err(session_error("could not replay the world", &error)),
    }
}

/// Reports a replay disagreement: both hashes on stdout, exit code `1`.
fn divergence(
    tick: Tick,
    expected: &[u8; 32],
    actual: &[u8; 32],
    baseline: &SaveMeta,
    target: Tick,
) -> Result<Exit, ToolError> {
    emit(&json!({
        "kind": "replay_divergence",
        "tick": tick.get().to_string(),
        "expected_state_hash": hex32(expected),
        "actual_state_hash": hex32(actual),
        "baseline_tick": baseline.tick.get().to_string(),
        "baseline_generation": baseline.generation.to_string(),
        "target_tick": target.get().to_string(),
    }))?;
    note(format!(
        "replay diverged at tick {}: recorded {} recomputed {}",
        tick.get(),
        hex32(expected),
        hex32(actual)
    ));
    Ok(Exit::Contradiction)
}

/// Advances one session to `target`, looping while the kernel reports backpressure.
fn advance_to(session: &mut Session, target: Tick) -> Result<(), ToolError> {
    while session.tick() < target {
        let wanted = target.get().saturating_sub(session.tick().get());
        let requested = u32::try_from(wanted).unwrap_or(u32::MAX);
        let before = session.tick();
        session
            .advance(requested)
            .map_err(|error| session_error("could not advance during replay", &error))?;
        if session.tick() == before {
            return Err(ToolError::contradiction(format!(
                "the kernel stopped advancing at tick {} while replaying to {}",
                before.get(),
                target.get()
            )));
        }
    }
    Ok(())
}

/// `worldctl query` — one §5.3 projection page over the live state.
///
/// The envelope is emitted exactly as `app-api` serialises it: stdout *is* the contract's
/// page object, with `tick`/`revision` already decimal strings.
fn query(
    world_dir: &Path,
    view: &str,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> Result<Exit, ToolError> {
    let view = ProjectionView::parse(view).ok_or_else(|| {
        ToolError::usage(format!(
            "unknown view {view:?}; legal views: {}",
            legal_views()
        ))
    })?;
    let opened = open(world_dir)?;
    let request = ProjectionRequest {
        world_id: opened.manifest.world_id.clone(),
        view: view.as_str().to_owned(),
        cursor: cursor.map(str::to_owned),
        limit,
    };
    let page = projection_query(opened.session.world(), &request)
        .map_err(|error| api_error("projection query rejected", &error))?;
    let value = serde_json::to_value(&page).map_err(|error| {
        ToolError::contradiction(format!("could not encode the projection page: {error}"))
    })?;
    emit(&value)?;
    Ok(Exit::Success)
}

/// Every legal `--view` name, comma separated.
fn legal_views() -> String {
    ProjectionView::ALL
        .iter()
        .map(|view| view.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The one-row projection shape of a save, with `u64` fields as decimal strings.
fn save_wire(meta: &SaveMeta) -> Value {
    json!({
        "generation": meta.generation.to_string(),
        "tick": meta.tick.get().to_string(),
        "revision": meta.revision.get().to_string(),
        "payload_hash": hex32(&meta.snapshot.payload_hash),
        "payload_len": meta.snapshot.payload_len.to_string(),
        "snapshot": meta.snapshot.path,
        "schema_version": meta.snapshot.schema_version.get(),
    })
}

/// The world clock at the current tick, in `app-api`'s `CalendarFields` shape.
///
/// `LocalDateTime`'s fields are public and already `u32`/`u16`/`u8`, so they cross the wire
/// as numbers — the same choice `app-api` makes for the calendar.
fn calendar_wire(state: &WorldState) -> Value {
    match state.meta.clock.tick_to_local_datetime(state.meta.tick) {
        Ok(instant) => json!({
            "year": instant.year,
            "day_of_year": instant.day_of_year,
            "hour": instant.hour,
            "minute": instant.minute,
            "second": instant.second,
        }),
        // An unrepresentable tick is not a command failure: the calendar is derived display
        // data, and the authoritative tick is already on the line above it.
        Err(error) => json!({ "error": error.to_string() }),
    }
}

/// Maps a [`SessionError`] onto the §5.4 exit-code split.
fn session_error(context: &str, error: &SessionError) -> ToolError {
    match error {
        SessionError::Save { source, .. } => save_error(context, source),
        SessionError::ReplayDiverged { divergence } => ToolError::contradiction(format!(
            "{context}: replay diverged at tick {}: recorded {} recomputed {}",
            divergence.tick.get(),
            divergence.expected.to_hex(),
            divergence.actual.to_hex()
        )),
        SessionError::ReplayOutOfRange {
            target,
            earliest,
            latest,
        } => ToolError::usage(format!(
            "{context}: tick {} is outside the replayable window {}..={}",
            target.get(),
            earliest.get(),
            latest.get()
        )),
        other => ToolError::contradiction(format!("{context}: {other}")),
    }
}

/// Maps a [`SaveError`] onto the §5.4 exit-code split.
fn save_error(context: &str, error: &SaveError) -> ToolError {
    match error {
        // The index points at bytes that do not exist or no longer hash to the recorded
        // digest: the world disagreed with itself.
        SaveError::Corrupt { .. }
        | SaveError::Index { .. }
        | SaveError::UnsupportedSchema { .. }
        | SaveError::PointerWithoutBytes { .. }
        // The archive file disagrees with the state that claims it, or cannot be written where
        // the world says it lives. Either way the world and its history no longer agree, which is
        // an inconsistency rather than a bad invocation.
        | SaveError::Archive { .. } => {
            ToolError::contradiction(format!("{context}: {error}"))
        }
        // No save for the world, or an environmental failure: the invocation cannot run.
        SaveError::NotFound { .. } | SaveError::Io { .. } | SaveError::Transient { .. } => {
            ToolError::usage(format!("{context}: {error}"))
        }
    }
}

/// Maps an [`ApiError`] onto the §5.4 exit-code split.
fn api_error(context: &str, error: &app_api::error::ApiError) -> ToolError {
    if error.code.as_str() == "INVALID_ARGUMENT" {
        ToolError::usage(format!("{context}: {error}"))
    } else {
        ToolError::contradiction(format!("{context}: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_projection_view_is_listed_in_the_diagnostic() {
        let listed = legal_views();
        for view in ProjectionView::ALL {
            assert!(
                listed.contains(view.as_str()),
                "{listed} omits {}",
                view.as_str()
            );
        }
    }

    #[test]
    fn a_replay_divergence_maps_to_exit_one() {
        let error = ToolError::contradiction("boom");
        assert_eq!(error.exit(), Exit::Contradiction);
    }
}
