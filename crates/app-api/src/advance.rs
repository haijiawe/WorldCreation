//! `advance_world`: the one host command that moves a world's clock.
//!
//! Every other command in this crate reads a world that already exists. This one writes: it asks
//! the open [`WorldSession`] to run ticks and then reports where the world stands. That makes it
//! the only place in the product where the logical clock moves, so the whole file is about the
//! three things that can go wrong with a write the UI cannot see: it can run for longer than the
//! caller is willing to wait, it can be refused after it already moved something, and it can
//! report a state it did not persist.
//!
//! # The cap is a tick count, and the deadline is what actually bounds the wait
//!
//! [`WorldSession::advance`] clamps its argument to the session's own budget and **still answers
//! `Ok`**, recording a backpressure receipt instead of failing. A caller that trusted that would
//! ask for a thousand ticks, be told "done", and find the world a hundred ticks further along. So
//! the cap is enforced here, before the session is touched: more than [`ADVANCE_MAX_TICKS`] is
//! refused with `INVALID_ARGUMENT`, never silently shortened.
//!
//! A cap alone does not bound the wait, though, because the cost of a tick is a property of the
//! world, not of the request. Measured on this machine with the marginal method from
//! `docs/10-performance-budgets-and-transport.md` §4.1 (`(t250 − t50) / 200`, 20 ticks of
//! warm-up), a 1,000-being world costs **5.2 ms/tick in release** and **29.5 ms/tick in debug** —
//! and `pnpm tauri dev` ships the debug profile. A full [`ADVANCE_MAX_TICKS`] request is therefore
//! ~29.5 s against a 30 s `REPLY_TIMEOUT`: a cap-only design would race the transport and lose on
//! a slightly bigger world or a loaded machine. Losing that race is not a clean failure — the
//! world thread keeps ticking, the caller's receiver is dropped, and the user is told the command
//! failed while the world moved anyway.
//!
//! So the tick loop runs in slices of [`ADVANCE_SLICE_TICKS`] and stops at [`ADVANCE_DEADLINE`],
//! which is 20 s: one slice at the measured 29.5 ms/tick is ~1.9 s, so the loop returns by ~21.9 s,
//! and the save that follows (≤3 s for a 1 GB world per
//! `docs/10-performance-budgets-and-transport.md` P1) still lands inside the 30 s timeout with
//! ~5 s to spare. A world too slow to finish in the deadline gets a **truthful partial report** —
//! `from_tick`/`to_tick` say exactly what ran — instead of a failure that hides completed work.
//! No tick is ever skipped to meet the deadline (`AGENTS.md` §3.1).
//!
//! # Refusal never leaves half a state
//!
//! The cap and the zero check happen before the session is opened or resumed, so a refused request
//! has not read the disk, has not changed the session state, and has not run a tick. The tests in
//! `crates/app-api/tests/advance.rs` assert that by comparing the tick before and after.
//!
//! A tick that *fails* is different and is the kernel's contract, not this module's: the session
//! keeps the ticks that completed before the failure and the world stands at the tick that failed
//! ([`WorldSession::advance`]'s own docs). That is reported as an `INTERNAL` error naming both
//! ticks — never as a report — and nothing is saved, so the durable world stays at the last
//! successful command.
//!
//! # Durability
//!
//! One save per command, after the last tick and never per tick: `docs/05-domain-runtime-contracts.md`
//! puts an automatic save at a tick boundary, and one generation per command keeps a 1,000-tick
//! request from writing 1,000 snapshots. If the save fails the command reports `INTERNAL` and says
//! the ticks ran but are not durable, because a report that claimed progress the disk does not have
//! would be worse than an error.
//!
//! # Why the report carries a hash
//!
//! `state_hash` is [`Fingerprint`]'s hex form, the same digest `replay` compares. A caller that
//! advances the same world twice from the same save and reaches the same tick must see the same
//! hash; that is the cheapest end-to-end check that the deterministic kernel is still
//! deterministic, and it is what `crates/app-api/tests/advance.rs` pins.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use world_sim::{Fingerprint, SessionState, WorldSession};
use world_store::saves::SaveSink;

use crate::error::ApiError;

/// The most ticks one `advance_world` call will run.
///
/// Chosen to match the largest single step the Studio control offers (1,000), so "the biggest
/// thing a user can ask for" and "the most this command accepts" are the same number. A caller
/// that wants more advances in several calls; the report's `from_tick`/`to_tick` make each one
/// checkable, and no tick is skipped between them.
pub const ADVANCE_MAX_TICKS: u32 = 1_000;

/// How many ticks one slice of the loop runs before the deadline is checked again.
///
/// This is the granularity of the deadline, not a limit on the request: at the measured
/// 29.5 ms/tick it overshoots by at most ~1.9 s, which is what keeps the loop's real bound near
/// [`ADVANCE_DEADLINE`] rather than up to one slice past it.
pub const ADVANCE_SLICE_TICKS: u32 = 64;

/// How long the tick loop may run before it answers with what it has.
///
/// Strictly below [`crate::workspace::REPLY_TIMEOUT`] (30 s) so that this command always answers
/// first: the 20 s here plus the worst overshoot (~1.9 s) plus a 1 GB save (≤3 s) still fits, and
/// the transport timeout stays a symptom of a broken driver rather than a normal outcome.
pub const ADVANCE_DEADLINE: Duration = Duration::from_secs(20);

/// `details.reason` when the request asked for more ticks than [`ADVANCE_MAX_TICKS`].
pub const REASON_ADVANCE_TOO_MANY_TICKS: &str = "advance_too_many_ticks";

/// `details.reason` when the request asked for zero ticks.
///
/// A zero-tick request cannot advance anything, so answering `Ok` would report a successful
/// advance that did not happen — the same class of lie as an empty export reading as an empty
/// story. The control never sends it; a caller that does has an empty input, and saying so is more
/// useful than a report with `from_tick == to_tick`.
pub const REASON_ADVANCE_NOTHING_TO_DO: &str = "advance_zero_ticks";

/// What one `advance_world` call did.
///
/// Field names are the wire names. The two ticks are decimal strings, matching every other tick on
/// the wire (`WorldOverviewRow::tick`): a `u64` tick above 2^53 would lose precision as a JSON
/// number, and "the world is at 9007199254740993" is exactly the sort of value a UI must not round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvanceReport {
    /// The world that moved, 32-digit lowercase hex.
    pub world_id: String,
    /// The tick the world stood at before this call, as a decimal string.
    pub from_tick: String,
    /// The tick the world stands at now, as a decimal string.
    ///
    /// `to_tick - from_tick` is the number of ticks this call actually ran. It equals the request
    /// unless the deadline stopped the loop early, which the caller can detect from exactly this
    /// difference.
    pub to_tick: String,
    /// Events appended by the ticks this call ran, summed over all of them.
    pub events: u64,
    /// Wall-clock time this call spent moving the clock, **including** the one save.
    pub elapsed_ms: u64,
    /// The world's state hash after the advance, as 64 lowercase hex digits.
    ///
    /// The same digest `replay` compares, so two runs from the same save to the same tick must
    /// agree here.
    pub state_hash: String,
}

/// Refuses a `ticks` argument the command cannot honour, before anything is touched.
///
/// # Errors
///
/// [`ApiError`] with [`crate::ErrorCode::InvalidArgument`] and, in `details.reason`,
/// [`REASON_ADVANCE_NOTHING_TO_DO`] for zero ticks, or [`REASON_ADVANCE_TOO_MANY_TICKS`] plus
/// `max_ticks` and `requested_ticks` for an oversized one.
pub fn check_ticks(ticks: u32, correlation_id: &str) -> Result<(), ApiError> {
    if ticks == 0 {
        return Err(ApiError::invalid_argument(
            "advance_world needs at least one tick; 0 would move nothing",
            correlation_id,
        )
        .with_details(serde_json::json!({ "reason": REASON_ADVANCE_NOTHING_TO_DO })));
    }
    if ticks > ADVANCE_MAX_TICKS {
        return Err(ApiError::invalid_argument(
            format!(
                "advance_world accepts at most {ADVANCE_MAX_TICKS} ticks per call, but {ticks} \
                 were requested; advance in several calls to move further"
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "reason": REASON_ADVANCE_TOO_MANY_TICKS,
            "max_ticks": ADVANCE_MAX_TICKS,
            "requested_ticks": ticks,
        })));
    }
    Ok(())
}

/// Runs `ticks` ticks on `session`, then saves once, and reports what happened.
///
/// The session is left `Running`: a world this command has moved is a world that ticks, and the
/// next call should not have to re-open it.
///
/// # Errors
///
/// [`check_ticks`]'s refusals happen before the session is read. After that:
/// [`crate::ErrorCode::Internal`] when the session cannot be resumed (it is `Closed`, `Failed` or
/// `Saving`), when the kernel refuses a tick (the message names the ticks the world did reach), or
/// when the save that makes the progress durable fails.
pub fn advance_requested<S: SaveSink>(
    session: &mut WorldSession<S>,
    ticks: u32,
    correlation_id: &str,
) -> Result<AdvanceReport, ApiError> {
    advance_within(session, ticks, correlation_id, ADVANCE_DEADLINE)
}

/// [`advance_requested`] with an explicit deadline.
///
/// The deadline is an argument rather than a constant read inside the loop so a test can prove
/// what a truncated advance reports without waiting twenty seconds. With [`Duration::ZERO`] the
/// post-slice check always fires, so the loop runs exactly one slice: the partial report is then
/// an exact expectation instead of an observed timing.
fn advance_within<S: SaveSink>(
    session: &mut WorldSession<S>,
    ticks: u32,
    correlation_id: &str,
    deadline: Duration,
) -> Result<AdvanceReport, ApiError> {
    check_ticks(ticks, correlation_id)?;

    let started = Instant::now();
    let from_tick = session.tick();

    match session.state() {
        SessionState::Running => {}
        // `Ready` is what a freshly opened world is; `Paused` is a world a previous caller
        // stopped. Both mean "not accepting ticks", and `resume` is the only transition that
        // takes either to `Running`.
        SessionState::Ready | SessionState::Paused => session.resume().map_err(|error| {
            ApiError::internal(
                format!("cannot resume the world session to advance it: {error}"),
                correlation_id,
            )
        })?,
        other => {
            return Err(ApiError::internal(
                format!(
                    "cannot advance a world whose session is {other}; it must be Ready, Running \
                     or Paused"
                ),
                correlation_id,
            ));
        }
    }

    // The session's budget is a runaway guard *below* this command's cap, and it would silently
    // apply fewer ticks than asked. Widen it to exactly this request so `advance` runs all of
    // them; the caller-facing cap above is what decides how large a request may be.
    if session.tick_budget().get() < ticks {
        let budget = NonZeroU32::new(ticks).ok_or_else(|| {
            ApiError::internal(
                format!("cannot raise the tick budget to {ticks}, which is not a positive count"),
                correlation_id,
            )
        })?;
        session.set_tick_budget(budget);
    }

    let mut events = 0u64;
    let mut remaining = ticks;
    while remaining > 0 {
        let slice = remaining.min(ADVANCE_SLICE_TICKS);
        let outcomes = session.advance(slice).map_err(|error| {
            ApiError::internal(
                format!(
                    "the world advanced from tick {} to {}, then a tick was refused: {error}",
                    from_tick.get(),
                    session.tick().get()
                ),
                correlation_id,
            )
        })?;
        for outcome in &outcomes {
            events = events.saturating_add(u64::try_from(outcome.events).unwrap_or(u64::MAX));
        }
        remaining -= slice;
        // The deadline is checked between slices, never inside one: a half-run tick is not a
        // thing the kernel offers, and stopping mid-tick would skip the tick's own atomicity.
        if remaining > 0 && started.elapsed() >= deadline {
            break;
        }
    }

    let to_tick = session.tick();
    session.save().map_err(|error| {
        ApiError::internal(
            format!(
                "the world advanced from tick {} to {} but the save that would make that durable \
                 failed, so the durable world is unchanged: {error}",
                from_tick.get(),
                to_tick.get()
            ),
            correlation_id,
        )
    })?;

    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(AdvanceReport {
        world_id: session.world_id().to_hex(),
        from_tick: from_tick.get().to_string(),
        to_tick: to_tick.get().to_string(),
        events,
        elapsed_ms,
        state_hash: Fingerprint::of(session.world()).to_hex(),
    })
}

#[cfg(test)]
mod tests {
    //! What only a unit test can pin: that a truncated advance reports exactly what ran.
    //!
    //! The deadline is the one path a contract test in `tests/advance.rs` cannot reach without
    //! making a machine slow on purpose, so it is exercised here with an explicit deadline. The
    //! world is the same shape the integration tests seed: one region, one place with food, two
    //! beings — small enough that the only thing stopping the loop is the deadline itself.

    use std::time::Duration;

    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Tick, WorldId};
    use world_sim::state::{Being, Location, Region, WorldState};

    use super::{ADVANCE_SLICE_TICKS, advance_within};
    use crate::test_support::{TempDataDir, load_world, seed_world_with};

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x5b; 16])
    }

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
    }

    /// `WorldState::default()` has no inhabitants and no places, and a tick against that fails
    /// with `Apply(UnknownEntity)`; the fixture therefore has to add a region, a place and beings.
    fn populate(state: &mut WorldState) {
        let region = entity(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "Lowlands".to_string(),
                climate_code: 3,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        );
        let at = entity(EntityKind::Location, 1);
        state.physical.locations.insert(
            at,
            Location {
                id: at,
                region,
                name: "Greywater Mill".to_string(),
                food_stock: Grams::new(500_000),
                food_capacity: Grams::new(1_000_000),
                regen_per_tick: Grams::new(10),
            },
        );
        for counter in 1..=2u128 {
            let id = entity(EntityKind::Being, counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("B{counter}"),
                    location: at,
                    hunger: BasisPoints::new(200),
                    energy: BasisPoints::new(800),
                    alive: true,
                },
            );
        }
    }

    #[test]
    fn a_deadline_that_expires_early_reports_the_slice_it_ran_and_saves_it() {
        let dir = TempDataDir::new("advance-deadline");
        seed_world_with(dir.path(), world_id(), "Advance Basin", 0, 1, populate);
        let mut session = load_world(dir.path(), world_id());

        // A zero deadline: the check after the first slice always fires, so exactly one slice
        // runs. 1000 is asked for and 64 is what a truthful report may claim.
        let report = advance_within(&mut session, 1_000, "corr-deadline", Duration::ZERO)
            .expect("a truncated advance is still a success");

        assert_eq!(report.from_tick, "0", "the seed world starts at tick 0");
        assert_eq!(
            report.to_tick,
            ADVANCE_SLICE_TICKS.to_string(),
            "a truncated advance must report the ticks it ran, not the ticks it was asked for"
        );
        assert_eq!(
            session.tick(),
            Tick::new(u64::from(ADVANCE_SLICE_TICKS)),
            "the session stands where the report says it does"
        );

        // The decisive durability claim: a partial report describes ticks that are on disk, so a
        // caller that stops listening (or a process that dies) cannot make them regress.
        let reopened = load_world(dir.path(), world_id());
        assert_eq!(
            reopened.tick(),
            Tick::new(u64::from(ADVANCE_SLICE_TICKS)),
            "the ticks a truncated advance ran were saved, so a reopen starts at them"
        );
    }

    #[test]
    fn a_deadline_that_does_not_expire_runs_every_requested_tick() {
        let dir = TempDataDir::new("advance-complete");
        seed_world_with(dir.path(), world_id(), "Advance Basin", 0, 1, populate);
        let mut session = load_world(dir.path(), world_id());

        let report = advance_within(&mut session, 8, "corr-complete", Duration::from_secs(60))
            .expect("a small complete advance succeeds");

        assert_eq!(report.from_tick, "0");
        assert_eq!(report.to_tick, "8");
        assert_eq!(
            report.state_hash.len(),
            64,
            "a state hash is 32 bytes of hex"
        );
    }
}
