//! The tick driver: run every due system, apply its changes, then advance time.
//!
//! [`advance_once`] is the only function that moves a world forward. It runs the
//! registered systems in execution order (stage, then system id), honouring each system's
//! cadence, and applies each change set through [`crate::applier::apply`] so validation
//! precedes every write.
//!
//! ## Whole-tick rollback
//!
//! The driver advances a clone of the state and swaps it in only after every system has
//! run and every change set has been applied. If anything fails — a system error or a
//! rejected mutation — the function returns the error and the caller's [`WorldState`] is
//! untouched, so a failed tick leaves no half-applied facts.
//!
//! The cost is one full [`WorldState`] clone per tick (`O(state size)` bytes copied). That
//! is the simple, obviously-correct option for this slice; a later job can replace it with
//! an undo log or a copy-on-write arena once the performance budget demands it, without
//! changing any seam in this module.
//!
//! ## No clock
//!
//! Nothing here reads a clock: the tick is logical time. [`TickOutcome::stage_timings`]
//! therefore carries **operation counts** (mutations applied per stage), not elapsed
//! microseconds; real timing belongs in `benches/`, where a monotonic clock is allowed.

use world_domain::{Cadence, Revision, Stage, SystemId, Tick};

use crate::applier::{self, ApplyContext};
use crate::change::{ChangeSet, Mutation};
use crate::error::SimError;
use crate::registry::SystemRegistry;
use crate::state::WorldState;
use crate::system::{RngScope, SystemContext};

/// What one successful tick did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickOutcome {
    /// The tick the world now stands at: the tick that was simulated plus one.
    pub tick: Tick,
    /// The revision the world now stands at.
    pub revision: Revision,
    /// Events appended during the tick.
    pub events: usize,
    /// Mutations landed during the tick, including each system's `SetLastRun`.
    pub mutations: usize,
    /// Per-stage operation counts, in the order the stages first ran.
    ///
    /// The `u64` is a count of landed mutations, never elapsed time: the tick path is
    /// forbidden to read a clock.
    pub stage_timings: Vec<(Stage, u64)>,
}

/// Advances the world by exactly one tick.
///
/// # Errors
///
/// Returns [`SimError`] when a system fails, when a change set is rejected, or when the
/// logical clock or the revision counter is exhausted. In every case the caller's state is
/// left unmodified.
pub fn advance_once(
    state: &mut WorldState,
    registry: &SystemRegistry,
) -> Result<TickOutcome, SimError> {
    let tick = state.meta.tick;
    let mut working = state.clone();
    let mut mutations = 0usize;
    let mut events = 0usize;
    let mut stage_ops: Vec<(Stage, u64)> = Vec::new();

    for system in registry.systems() {
        let meta = *system.meta();
        if !is_due(&working, meta.id, meta.cadence, tick) {
            continue;
        }

        // Events already committed in this tick form a suffix of the log, because ticks
        // only ever increase.
        let first_event = working
            .narrative
            .events
            .partition_point(|event| event.tick() < tick);

        let mut changes = ChangeSet::new();
        {
            let cx = SystemContext {
                state: &working,
                tick,
                rng: RngScope::new(working.meta.world_seed, meta.id, tick),
                events: &working.narrative.events[first_event..],
            };
            system.run(&cx, &mut changes)?;
        }

        // The driver, not the system, records that the system ran: bookkeeping about the
        // scheduler must not be something a system can forge.
        changes.push(Mutation::SetLastRun {
            system: meta.id,
            tick,
        });

        let ctx = ApplyContext::new(tick, meta.id, meta.stage);
        let report = applier::apply(&mut working, &changes, &ctx)?;
        mutations += report.applied;
        events += report.events_appended;

        match stage_ops.iter_mut().find(|(stage, _)| *stage == meta.stage) {
            Some(entry) => entry.1 += report.applied as u64,
            None => stage_ops.push((meta.stage, report.applied as u64)),
        }
    }

    let next_tick = tick.checked_next().ok_or(SimError::TickOverflow { tick })?;
    let next_revision = working
        .meta
        .revision
        .checked_next()
        .ok_or(SimError::RevisionOverflow {
            revision: working.meta.revision,
        })?;

    working.meta.tick = next_tick;
    working.meta.revision = next_revision;
    *state = working;

    Ok(TickOutcome {
        tick: next_tick,
        revision: next_revision,
        events,
        mutations,
        stage_timings: stage_ops,
    })
}

/// Returns `true` when `system` is due at `tick`.
///
/// A system that never ran is due immediately; otherwise the cadence decides, which makes
/// a cadence of `n` produce runs at ticks `0, n, 2n, …`.
fn is_due(state: &WorldState, system: SystemId, cadence: Cadence, tick: Tick) -> bool {
    match state.system_state.last_run(system) {
        Some(last) => cadence.is_due(last, tick),
        None => true,
    }
}

/// Returns `true` when `tick` is the first tick of a local day.
///
/// Several systems quote their probabilities per local *day* or per local *year* while the
/// scheduler runs them every tick. Rolling such a probability on every tick would turn, say,
/// "thirty per cent a year" into a certainty inside the first hour of the world, and a
/// seasonal rule gated on "day of year is a multiple of ninety" would fire on all
/// twenty-four ticks of that day. Those systems therefore do their rolling work only on the
/// first tick of a local day and leave the rest of the day to the arms that must observe
/// every tick (a death, for instance, is visible in the change window of exactly one tick).
///
/// The clock is read from the world, never from the host, so this stays deterministic.
pub fn is_first_tick_of_day(state: &WorldState, tick: Tick) -> bool {
    let day = u64::from(state.meta.clock.day_length_ticks);
    let day = if day == 0 {
        // 时钟坏掉时用这一世界自己的规则（JOB-0114），而不是编译期常量。
        u64::from(state.rules.ticks_per_day)
    } else {
        day
    };
    tick.get().is_multiple_of(day)
}
