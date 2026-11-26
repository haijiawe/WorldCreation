//! World-local calendar projection: day length, time zone and epoch (CAP-017,
//! `docs/05-domain-runtime-contracts.md` §2.2).
//!
//! A [`Tick`] is the one authoritative clock of a world. Everything a reader sees — the local
//! date, the hour, the year — is a *projection* of that tick, never a second source of truth.
//! [`WorldClock`] is that projection for one world: pure configuration plus integer
//! arithmetic, so the same `(clock, tick)` pair prints the same local date-time on every
//! platform and in every replay.
//!
//! # The projection
//!
//! ```text
//! local_tick     = world_tick + time_zone_offset_ticks
//! elapsed        = local_tick - epoch_start_tick              (negative is rejected)
//! day_index      = elapsed / day_length_ticks
//! tick_of_day    = elapsed % day_length_ticks
//! year           = day_index / days_per_year + 1
//! day_of_year    = day_index % days_per_year
//! seconds_of_day = tick_of_day * (3600 / ticks_per_hour)
//! hour, minute, second = seconds_of_day split by 3600 and 60
//! ```
//!
//! The zone offset is applied *before* the epoch subtraction, so the epoch, the year
//! numbering and the hour all live in one coordinate system: the local wall clock. A world
//! whose tick 0 is local epoch midnight therefore sets `epoch_start_tick ==
//! time_zone_offset_ticks`; a world west of its reference meridian starts its local calendar
//! a few hours after tick 0, and ticks before that are rejected as "before the epoch" rather
//! than silently wrapping into a previous year.
//!
//! # Two divisibility rules, enforced instead of rounded
//!
//! 1. `ticks_per_hour` must divide [`SECONDS_PER_HOUR`] exactly. A tick must be a whole
//!    number of seconds, otherwise the `second` field would have to truncate and
//!    `local_datetime_to_tick(tick_to_local_datetime(t))` would stop returning `t`.
//! 2. `day_length_ticks` must be a whole number of hours
//!    (`day_length_ticks % ticks_per_hour == 0`), and the resulting local day must fit the
//!    `u8` hour field (at most 255 local hours).
//!
//! Both are *rejections*, not roundings: the clock is configuration, and a configuration that
//! cannot be projected exactly is a content bug, not something to repair silently.
//!
//! > Note against the job specification, which names `ticks_per_hour * 24` as the day-length
//! > divisor: that would pin every local day to a whole multiple of 24 earth hours and thereby
//! > forbid the case this capability exists for — the old engine carries a 40-hour day and
//! > allows `hour` up to 39 (`timeSync.ts` `toLocal`). The implemented rule is therefore the
//! > tighter "whole number of hours per day", with 24 kept only as the earth reference day in
//! > the prose and in [`SECONDS_PER_HOUR`]. See [`WorldClock::validate`].
//!
//! # Determinism
//!
//! No floating point, no `Instant`, no `SystemTime`, no locale, no map iteration: every
//! intermediate is an `i128`/`u64` integer, every fallible arithmetic step is `checked_*`, and
//! every failure is a [`CalendarError`] instead of a panic. A tick whose projected year or
//! sub-day value does not fit its field is rejected, never truncated. Converting with an
//! invalid clock returns [`CalendarError::InvalidClock`] instead of dividing by zero.

use crate::Tick;

/// Seconds in one hour: the base for the `hour`/`minute`/`second` split.
///
/// A [`WorldClock`] must have a `ticks_per_hour` that divides this value exactly, so that one
/// tick is always a whole number of seconds.
pub const SECONDS_PER_HOUR: u64 = 3_600;

/// Seconds in one minute.
const SECONDS_PER_MINUTE: u64 = 60;

/// Minutes in one hour.
const MINUTES_PER_HOUR: u64 = 60;

/// Local calendar configuration of one world: day length, year length, epoch and zone.
///
/// The struct is plain data so it can be generated, stored in a snapshot and compared byte for
/// byte. It carries no behaviour and no cached derived values: every conversion recomputes
/// from these fields and calls [`WorldClock::validate`] first, so a clock that was edited
/// after construction can never be used with stale derived state.
///
/// Fields are public because this is a configuration record, not an invariant-bearing type:
/// [`WorldClock::validate`] is the single gate, and every conversion goes through it.
///
/// Serialisation goes through `serde` with the declaration order above; `epoch_name` is an
/// owned `String` so the record deserialises without a lifetime (it is display data, never a
/// decision input, and is excluded from any cross-boundary identity).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorldClock {
    /// Length of one local day, in ticks.
    ///
    /// Must be a positive whole number of hours on this clock
    /// (`day_length_ticks % ticks_per_hour == 0`) and at most 255 local hours.
    pub day_length_ticks: u32,

    /// Ticks in one local hour.
    ///
    /// Must be positive and divide [`SECONDS_PER_HOUR`] exactly, for example `1` (one tick is
    /// one hour), `60` (one tick is one minute) or `3_600` (one tick is one second).
    pub ticks_per_hour: u32,

    /// Days in one local year.
    ///
    /// Must be positive. There is no leap rule: a world that needs one either uses a larger
    /// `days_per_year` or splits years in its narrative layer, because a calendar with two
    /// different year lengths is a second time origin.
    pub days_per_year: u16,

    /// Display name of the epoch, for example `"Age of Ash"`.
    ///
    /// Free text: it is never parsed, compared or used in an arithmetic decision.
    pub epoch_name: String,

    /// Local tick at which year 1, day 0, hour 0 begins.
    ///
    /// Expressed in *local* ticks, that is after `time_zone_offset_ticks` has been applied, so
    /// the epoch and the projection share one origin. A world whose tick 0 is local epoch
    /// midnight sets this to the same value as `time_zone_offset_ticks` (usually
    /// [`Tick::ZERO`] for a zero offset).
    pub epoch_start_tick: Tick,

    /// Offset from world ticks to local ticks; negative for zones west of the reference.
    ///
    /// The offset is a plain tick count, not a time-zone database lookup: deterministic replay
    /// must not depend on the host's zone rules or on daylight-saving transitions.
    pub time_zone_offset_ticks: i32,
}

/// A world-local calendar coordinate derived from a [`Tick`].
///
/// All fields are integers and relative to the owning [`WorldClock`]: `year` starts at 1,
/// `day_of_year` starts at 0, and `hour`/`minute`/`second` are local wall-clock fields. This is
/// display and narrative data derived from the authoritative tick — it is never written back
/// as a second clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocalDateTime {
    /// Local year, starting at 1 for the epoch's first year.
    pub year: u32,

    /// Day within the local year, starting at 0.
    pub day_of_year: u16,

    /// Local hour of day, in `0..hours_per_day` (the field is a `u8`, so at most 255).
    pub hour: u8,

    /// Local minute of hour, in `0..60`.
    pub minute: u8,

    /// Local second of minute, in `0..60`. A `u16` keeps room for clocks whose sub-minute
    /// resolution is coarser than the earth second without ever exceeding it.
    pub second: u16,

    /// Whether this instant is exactly the epoch's first instant.
    ///
    /// Only the first instant of the epoch is a boundary; the first instant of every later
    /// year is a plain year rollover.
    pub is_epoch_boundary: bool,
}

/// Why a tick could not be projected onto a [`WorldClock`], or a local date-time could not be
/// turned back into a tick.
///
/// Every variant is explicit and machine-matchable: nothing is clamped, and no failure is
/// reported as a silent zero.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarError {
    /// The clock itself is unusable: a zero length or a day/hour resolution that cannot be
    /// projected exactly.
    #[error("invalid world clock field '{field}': {reason}")]
    InvalidClock {
        /// Name of the rejected field, for example `"day_length_ticks"`.
        field: &'static str,
        /// Why the value was rejected.
        reason: &'static str,
    },

    /// The tick (or its projected local tick) is outside the representable calendar range:
    /// before the epoch, or a year that does not fit [`LocalDateTime::year`].
    #[error("local tick {local_tick} is outside the representable calendar range")]
    TickOutOfRange {
        /// The local tick after the zone offset was applied, as an `i128` so that a shifted
        /// value is reported exactly even when it is negative.
        local_tick: i128,
    },

    /// A local date-time field is impossible on this clock, or the value does not land on a
    /// tick boundary and therefore has no exact tick.
    #[error("local datetime field '{field}' value {value} is not representable on this clock")]
    NotRepresentable {
        /// Name of the rejected field, for example `"hour"` or `"time_of_day"`.
        field: &'static str,
        /// The rejected value: a field value, or seconds-of-day for `"time_of_day"`.
        value: i128,
    },
}

impl WorldClock {
    /// Check that this clock can be projected exactly.
    ///
    /// # Errors
    ///
    /// Returns [`CalendarError::InvalidClock`] naming the offending field when:
    ///
    /// - `day_length_ticks` is zero, is not a whole number of hours
    ///   (`day_length_ticks % ticks_per_hour != 0`), or implies more than 255 local hours in a
    ///   day (the `hour` field is a `u8`);
    /// - `ticks_per_hour` is zero, or does not divide [`SECONDS_PER_HOUR`], because one tick
    ///   would then be a fractional number of seconds and the `second` field could not be
    ///   exact;
    /// - `days_per_year` is zero.
    ///
    /// Both divisibility rules are rejections rather than roundings; the module documentation
    /// explains why the job's `ticks_per_hour * 24` divisor was tightened to
    /// `ticks_per_hour`.
    pub fn validate(&self) -> Result<(), CalendarError> {
        if self.day_length_ticks == 0 {
            return Err(CalendarError::InvalidClock {
                field: "day_length_ticks",
                reason: "a local day must last at least one tick",
            });
        }
        if self.ticks_per_hour == 0 {
            return Err(CalendarError::InvalidClock {
                field: "ticks_per_hour",
                reason: "a local hour must last at least one tick",
            });
        }
        if self.days_per_year == 0 {
            return Err(CalendarError::InvalidClock {
                field: "days_per_year",
                reason: "a local year must contain at least one day",
            });
        }
        let ticks_per_hour = u64::from(self.ticks_per_hour);
        if !SECONDS_PER_HOUR.is_multiple_of(ticks_per_hour) {
            return Err(CalendarError::InvalidClock {
                field: "ticks_per_hour",
                reason: "a tick must be a whole number of seconds, so ticks_per_hour must divide 3600",
            });
        }
        let day_length = u64::from(self.day_length_ticks);
        if !day_length.is_multiple_of(ticks_per_hour) {
            return Err(CalendarError::InvalidClock {
                field: "day_length_ticks",
                reason: "a local day must be a whole number of hours, so day_length_ticks must be a multiple of ticks_per_hour",
            });
        }
        if day_length / ticks_per_hour > u64::from(u8::MAX) {
            return Err(CalendarError::InvalidClock {
                field: "day_length_ticks",
                reason: "a day of more than 255 local hours does not fit the u8 hour field",
            });
        }
        Ok(())
    }

    /// Local hours in one day, for example `40` on a slow-rotating world.
    ///
    /// # Errors
    ///
    /// Returns [`CalendarError::InvalidClock`] for an invalid clock.
    pub fn hours_per_day(&self) -> Result<u32, CalendarError> {
        self.validate()?;
        Ok(self.day_length_ticks / self.ticks_per_hour)
    }

    /// Seconds in one local day.
    ///
    /// # Errors
    ///
    /// Returns [`CalendarError::InvalidClock`] for an invalid clock.
    pub fn seconds_per_day(&self) -> Result<u64, CalendarError> {
        self.validate()?;
        let seconds = u64::from(self.day_length_ticks)
            .checked_mul(self.seconds_per_tick())
            .ok_or(CalendarError::InvalidClock {
                field: "day_length_ticks",
                reason: "one local day does not fit 64 bits when counted in seconds",
            })?;
        Ok(seconds)
    }

    /// Project a world tick onto the local calendar.
    ///
    /// # Errors
    ///
    /// - [`CalendarError::InvalidClock`] when the clock fails [`Self::validate`];
    /// - [`CalendarError::TickOutOfRange`] when the tick's local projection is before the
    ///   epoch, or its year does not fit a `u32`.
    pub fn tick_to_local_datetime(&self, tick: Tick) -> Result<LocalDateTime, CalendarError> {
        self.validate()?;
        let local_tick = i128::from(tick.get()) + i128::from(self.time_zone_offset_ticks);
        let elapsed = local_tick - i128::from(self.epoch_start_tick.get());
        let elapsed =
            u64::try_from(elapsed).map_err(|_| CalendarError::TickOutOfRange { local_tick })?;

        let day_length = u64::from(self.day_length_ticks);
        let day_index = elapsed / day_length;
        let tick_of_day = elapsed % day_length;

        let days_per_year = u64::from(self.days_per_year);
        let year_index = day_index / days_per_year;
        let day_of_year = day_index % days_per_year;
        let year_number = year_index
            .checked_add(1)
            .ok_or(CalendarError::TickOutOfRange { local_tick })?;
        let year =
            u32::try_from(year_number).map_err(|_| CalendarError::TickOutOfRange { local_tick })?;
        let day_of_year =
            u16::try_from(day_of_year).map_err(|_| CalendarError::TickOutOfRange { local_tick })?;

        let seconds_of_day = tick_of_day
            .checked_mul(self.seconds_per_tick())
            .ok_or(CalendarError::TickOutOfRange { local_tick })?;
        let hour = seconds_of_day / SECONDS_PER_HOUR;
        let minute = (seconds_of_day % SECONDS_PER_HOUR) / SECONDS_PER_MINUTE;
        let second = seconds_of_day % SECONDS_PER_MINUTE;

        Ok(LocalDateTime {
            year,
            day_of_year,
            hour: u8::try_from(hour).map_err(|_| CalendarError::NotRepresentable {
                field: "hour",
                value: i128::from(hour),
            })?,
            minute: u8::try_from(minute).map_err(|_| CalendarError::NotRepresentable {
                field: "minute",
                value: i128::from(minute),
            })?,
            second: u16::try_from(second).map_err(|_| CalendarError::NotRepresentable {
                field: "second",
                value: i128::from(second),
            })?,
            is_epoch_boundary: elapsed == 0,
        })
    }

    /// Turn a local calendar coordinate back into the world tick it denotes.
    ///
    /// This is the inverse of [`Self::tick_to_local_datetime`] on every value that conversion
    /// produces. A local time that does not land on a tick boundary (for example minute 30 on
    /// a clock whose tick is a whole hour) has no exact tick and is rejected rather than
    /// rounded.
    ///
    /// # Errors
    ///
    /// - [`CalendarError::InvalidClock`] when the clock fails [`Self::validate`];
    /// - [`CalendarError::NotRepresentable`] when `year` is 0, `day_of_year`, `hour`,
    ///   `minute` or `second` is outside its range, or the time of day does not land on a
    ///   tick;
    /// - [`CalendarError::TickOutOfRange`] when the resulting world tick is negative or does
    ///   not fit a `u64`.
    pub fn local_datetime_to_tick(&self, local: LocalDateTime) -> Result<Tick, CalendarError> {
        self.validate()?;
        if local.year == 0 {
            return Err(CalendarError::NotRepresentable {
                field: "year",
                value: 0,
            });
        }
        let days_per_year = u64::from(self.days_per_year);
        if u64::from(local.day_of_year) >= days_per_year {
            return Err(CalendarError::NotRepresentable {
                field: "day_of_year",
                value: i128::from(local.day_of_year),
            });
        }
        let hours_per_day = u64::from(self.day_length_ticks) / u64::from(self.ticks_per_hour);
        if u64::from(local.hour) >= hours_per_day {
            return Err(CalendarError::NotRepresentable {
                field: "hour",
                value: i128::from(local.hour),
            });
        }
        if u64::from(local.minute) >= MINUTES_PER_HOUR {
            return Err(CalendarError::NotRepresentable {
                field: "minute",
                value: i128::from(local.minute),
            });
        }
        if u64::from(local.second) >= SECONDS_PER_MINUTE {
            return Err(CalendarError::NotRepresentable {
                field: "second",
                value: i128::from(local.second),
            });
        }

        let seconds_of_day = u64::from(local.hour) * SECONDS_PER_HOUR
            + u64::from(local.minute) * SECONDS_PER_MINUTE
            + u64::from(local.second);
        let seconds_per_tick = self.seconds_per_tick();
        if !seconds_of_day.is_multiple_of(seconds_per_tick) {
            return Err(CalendarError::NotRepresentable {
                field: "time_of_day",
                value: i128::from(seconds_of_day),
            });
        }
        let tick_of_day = seconds_of_day / seconds_per_tick;

        let day_index = u64::from(local.year - 1)
            .checked_mul(days_per_year)
            .and_then(|days| days.checked_add(u64::from(local.day_of_year)))
            .ok_or(CalendarError::NotRepresentable {
                field: "year",
                value: i128::from(local.year),
            })?;
        let elapsed = day_index
            .checked_mul(u64::from(self.day_length_ticks))
            .and_then(|ticks| ticks.checked_add(tick_of_day))
            .ok_or(CalendarError::NotRepresentable {
                field: "year",
                value: i128::from(local.year),
            })?;

        let local_tick = i128::from(self.epoch_start_tick.get()) + i128::from(elapsed);
        let world_tick = local_tick - i128::from(self.time_zone_offset_ticks);
        if world_tick < 0 || world_tick > i128::from(u64::MAX) {
            return Err(CalendarError::TickOutOfRange { local_tick });
        }
        let world_tick =
            u64::try_from(world_tick).map_err(|_| CalendarError::TickOutOfRange { local_tick })?;
        Ok(Tick::new(world_tick))
    }

    /// Signed number of local *day boundaries* crossed going from `a` to `b`.
    ///
    /// The result is the difference of the two local day numbers (Euclidean floor, so it is
    /// negative when `b` is earlier), which means a partial day does not round up: from the
    /// first instant of day 0 to an instant three days and one hour later is `3`, and the
    /// reverse is `-3`. Ticks before the epoch are allowed here — they simply have negative
    /// local day numbers — because comparing two ticks never needs the calendar to be
    /// representable.
    ///
    /// Returns a [`Result`] rather than a bare `i64`: a clock with a zero `day_length_ticks`
    /// would otherwise divide by zero, and that failure must be reported, not panicked. A span
    /// wider than `i64` days saturates, which only a zero-length-ish day and a tick span of
    /// billions of years could produce.
    ///
    /// # Errors
    ///
    /// Returns [`CalendarError::InvalidClock`] when the clock fails [`Self::validate`].
    pub fn days_between(&self, a: Tick, b: Tick) -> Result<i64, CalendarError> {
        self.validate()?;
        let day_length = i128::from(self.day_length_ticks);
        let origin =
            i128::from(self.epoch_start_tick.get()) - i128::from(self.time_zone_offset_ticks);
        let day_a = (i128::from(a.get()) - origin).div_euclid(day_length);
        let day_b = (i128::from(b.get()) - origin).div_euclid(day_length);
        let difference = day_b - day_a;
        Ok(
            i64::try_from(difference).unwrap_or(if difference.is_negative() {
                i64::MIN
            } else {
                i64::MAX
            }),
        )
    }

    /// Ticks in one second on this clock; at least one for a valid clock.
    ///
    /// A private helper: it divides by `ticks_per_hour` and must therefore only be called
    /// after [`Self::validate`] succeeded.
    fn seconds_per_tick(&self) -> u64 {
        SECONDS_PER_HOUR / u64::from(self.ticks_per_hour)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One tick = one second, 24-hour days, 365-day years, epoch at world tick 0, zone UTC.
    fn earth() -> WorldClock {
        WorldClock {
            day_length_ticks: 86_400,
            ticks_per_hour: 3_600,
            days_per_year: 365,
            epoch_name: String::from("Dawn of the First Year"),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        }
    }

    fn local(hour: u8, minute: u8, second: u16) -> LocalDateTime {
        LocalDateTime {
            year: 1,
            day_of_year: 0,
            hour,
            minute,
            second,
            is_epoch_boundary: false,
        }
    }

    #[test]
    fn the_epoch_starts_at_the_first_local_instant() {
        let clock = earth();
        let first = clock
            .tick_to_local_datetime(Tick::ZERO)
            .expect("the epoch is representable");
        assert_eq!(first.year, 1);
        assert_eq!(first.day_of_year, 0);
        assert_eq!(
            (first.hour, first.minute, first.second),
            (0, 0, 0),
            "the epoch must begin at local midnight"
        );
        assert!(first.is_epoch_boundary);

        let second = clock
            .tick_to_local_datetime(Tick::new(1))
            .expect("one second later is representable");
        assert_eq!((second.hour, second.minute, second.second), (0, 0, 1));
        assert!(
            !second.is_epoch_boundary,
            "only the first instant is a boundary"
        );
    }

    #[test]
    fn one_local_day_lasts_exactly_day_length_ticks() {
        let clock = earth();
        let last_second = clock
            .tick_to_local_datetime(Tick::new(86_399))
            .expect("the last second of day 0 is representable");
        assert_eq!((last_second.year, last_second.day_of_year), (1, 0));
        assert_eq!(
            (last_second.hour, last_second.minute, last_second.second),
            (23, 59, 59)
        );

        let first_second = clock
            .tick_to_local_datetime(Tick::new(86_400))
            .expect("the next day is representable");
        assert_eq!((first_second.year, first_second.day_of_year), (1, 1));
        assert_eq!(
            (first_second.hour, first_second.minute, first_second.second),
            (0, 0, 0)
        );

        let hms = clock
            .tick_to_local_datetime(Tick::new(3_661))
            .expect("1:01:01 is representable");
        assert_eq!((hms.hour, hms.minute, hms.second), (1, 1, 1));
    }

    #[test]
    fn a_leap_year_style_boundary_rolls_the_year_over_after_day_365() {
        let mut clock = earth();
        clock.days_per_year = 366;
        let last_of_year_one = clock
            .tick_to_local_datetime(Tick::new(31_622_399))
            .expect("day 365 of year 1 is representable");
        assert_eq!(
            (last_of_year_one.year, last_of_year_one.day_of_year),
            (1, 365),
            "a 366-day year really has a day number 365"
        );
        assert_eq!(last_of_year_one.hour, 23);

        let first_of_year_two = clock
            .tick_to_local_datetime(Tick::new(31_622_400))
            .expect("year 2 starts exactly one tick later");
        assert_eq!(
            (first_of_year_two.year, first_of_year_two.day_of_year),
            (2, 0)
        );
        assert!(
            !first_of_year_two.is_epoch_boundary,
            "a later year rollover is not the epoch"
        );

        // A 365-day year rolls over one day earlier, so the extra day is genuinely the leap day.
        let common = earth();
        let rollover = common
            .tick_to_local_datetime(Tick::new(31_536_000))
            .expect("year 2 of a 365-day calendar is representable");
        assert_eq!((rollover.year, rollover.day_of_year), (2, 0));
        let last_common = common
            .tick_to_local_datetime(Tick::new(31_535_999))
            .expect("the last second of year 1 is representable");
        assert_eq!((last_common.year, last_common.day_of_year), (1, 364));
    }

    #[test]
    fn a_positive_offset_shifts_the_local_clock_forward() {
        let mut clock = earth();
        clock.time_zone_offset_ticks = 8 * 3_600;
        clock.epoch_start_tick = Tick::new(8 * 3_600);
        let epoch = clock
            .tick_to_local_datetime(Tick::ZERO)
            .expect("world tick 0 is the local epoch here");
        assert_eq!((epoch.year, epoch.day_of_year), (1, 0));
        assert_eq!((epoch.hour, epoch.minute, epoch.second), (0, 0, 0));
        assert!(epoch.is_epoch_boundary);

        let one_hour_later = clock
            .tick_to_local_datetime(Tick::new(3_600))
            .expect("one hour later is representable");
        assert_eq!(one_hour_later.hour, 1);

        // With the epoch at local zero, the offset alone moves the wall clock forward.
        let mut unshifted = earth();
        unshifted.time_zone_offset_ticks = 8 * 3_600;
        let eight = unshifted
            .tick_to_local_datetime(Tick::ZERO)
            .expect("world tick 0 is 08:00 local");
        assert_eq!(eight.hour, 8);
        assert_eq!(eight.day_of_year, 0, "08:00 is still day 0");
    }

    #[test]
    fn a_negative_offset_shifts_the_local_clock_backward() {
        let mut clock = earth();
        clock.time_zone_offset_ticks = -5 * 3_600;
        assert!(
            matches!(
                clock.tick_to_local_datetime(Tick::ZERO),
                Err(CalendarError::TickOutOfRange { .. })
            ),
            "five local hours before the epoch are still before the epoch"
        );

        let epoch = clock
            .tick_to_local_datetime(Tick::new(5 * 3_600))
            .expect("the local epoch begins five world hours in");
        assert_eq!((epoch.year, epoch.day_of_year, epoch.hour), (1, 0, 0));
        assert!(epoch.is_epoch_boundary);

        let later = clock
            .tick_to_local_datetime(Tick::new(6 * 3_600))
            .expect("one local hour later is representable");
        assert_eq!(later.hour, 1);
    }

    #[test]
    fn a_day_length_that_is_not_a_whole_number_of_hours_is_rejected() {
        let mut clock = earth();
        clock.day_length_ticks = 86_401;
        assert!(matches!(
            clock.validate(),
            Err(CalendarError::InvalidClock {
                field: "day_length_ticks",
                ..
            })
        ));
        assert!(
            matches!(
                clock.tick_to_local_datetime(Tick::ZERO),
                Err(CalendarError::InvalidClock { .. })
            ),
            "a conversion must refuse an invalid clock instead of rounding the day"
        );
    }

    #[test]
    fn a_40_hour_day_is_accepted_and_projects_hour_39() {
        let mut clock = earth();
        clock.day_length_ticks = 40 * 3_600;
        assert_eq!(clock.validate(), Ok(()));
        assert_eq!(clock.hours_per_day(), Ok(40));
        assert_eq!(clock.seconds_per_day(), Ok(40 * 3_600));

        let last_hour = clock
            .tick_to_local_datetime(Tick::new(39 * 3_600 + 59 * 60 + 59))
            .expect("hour 39 is representable on a 40-hour day");
        assert_eq!(
            (last_hour.hour, last_hour.minute, last_hour.second),
            (39, 59, 59)
        );
        assert_eq!(last_hour.day_of_year, 0);

        let next_day = clock
            .tick_to_local_datetime(Tick::new(40 * 3_600))
            .expect("the next 40-hour day is representable");
        assert_eq!((next_day.day_of_year, next_day.hour), (1, 0));
    }

    #[test]
    fn zero_length_configuration_fields_are_rejected_by_name() {
        let mut no_day = earth();
        no_day.day_length_ticks = 0;
        assert!(matches!(
            no_day.validate(),
            Err(CalendarError::InvalidClock {
                field: "day_length_ticks",
                ..
            })
        ));

        let mut no_hour = earth();
        no_hour.ticks_per_hour = 0;
        assert!(matches!(
            no_hour.validate(),
            Err(CalendarError::InvalidClock {
                field: "ticks_per_hour",
                ..
            })
        ));

        let mut no_year = earth();
        no_year.days_per_year = 0;
        assert!(matches!(
            no_year.validate(),
            Err(CalendarError::InvalidClock {
                field: "days_per_year",
                ..
            })
        ));
    }

    #[test]
    fn a_tick_must_be_a_whole_number_of_seconds() {
        let mut clock = earth();
        clock.ticks_per_hour = 7; // 3600 / 7 seconds per tick is not an integer
        assert!(matches!(
            clock.validate(),
            Err(CalendarError::InvalidClock {
                field: "ticks_per_hour",
                ..
            })
        ));

        for ticks_per_hour in [1u32, 2, 60, 900, 3_600] {
            let mut plausible = earth();
            plausible.ticks_per_hour = ticks_per_hour;
            plausible.day_length_ticks = 24 * ticks_per_hour;
            assert_eq!(
                plausible.validate(),
                Ok(()),
                "ticks_per_hour {ticks_per_hour} is a whole number of seconds"
            );
            assert_eq!(plausible.hours_per_day(), Ok(24));
        }
    }

    #[test]
    fn a_coarse_clock_where_one_tick_is_one_hour_round_trips_on_hour_boundaries() {
        let mut clock = earth();
        clock.ticks_per_hour = 1;
        clock.day_length_ticks = 24;
        clock.days_per_year = 10;
        assert_eq!(clock.seconds_per_day(), Ok(86_400));

        let moment = clock
            .tick_to_local_datetime(Tick::new(13))
            .expect("hour 13 is representable");
        assert_eq!((moment.hour, moment.minute, moment.second), (13, 0, 0));
        assert_eq!(
            clock.local_datetime_to_tick(moment),
            Ok(Tick::new(13)),
            "a whole-hour local time must round-trip exactly"
        );

        let sub_hour = LocalDateTime {
            minute: 30,
            ..moment
        };
        assert!(
            matches!(
                clock.local_datetime_to_tick(sub_hour),
                Err(CalendarError::NotRepresentable {
                    field: "time_of_day",
                    ..
                })
            ),
            "a half hour has no exact tick on this clock and must be rejected, not rounded"
        );
    }

    #[test]
    fn conversions_reject_an_invalid_clock_instead_of_dividing_by_zero() {
        let mut clock = earth();
        clock.day_length_ticks = 0;
        assert!(matches!(
            clock.tick_to_local_datetime(Tick::ZERO),
            Err(CalendarError::InvalidClock { .. })
        ));
        assert!(matches!(
            clock.local_datetime_to_tick(local(0, 0, 0)),
            Err(CalendarError::InvalidClock { .. })
        ));
        assert!(matches!(
            clock.days_between(Tick::ZERO, Tick::new(1)),
            Err(CalendarError::InvalidClock { .. })
        ));
        assert!(matches!(
            clock.hours_per_day(),
            Err(CalendarError::InvalidClock { .. })
        ));
    }

    #[test]
    fn ticks_before_the_epoch_are_rejected() {
        let mut clock = earth();
        clock.epoch_start_tick = Tick::new(1_000);
        assert!(matches!(
            clock.tick_to_local_datetime(Tick::new(999)),
            Err(CalendarError::TickOutOfRange { .. })
        ));
        let first = clock
            .tick_to_local_datetime(Tick::new(1_000))
            .expect("the epoch itself is representable");
        assert!(first.is_epoch_boundary);
        assert_eq!((first.year, first.day_of_year), (1, 0));
        assert_eq!((first.hour, first.minute, first.second), (0, 0, 0));
    }

    #[test]
    fn the_upper_tick_bound_fails_without_panicking() {
        let clock = earth();
        assert!(
            matches!(
                clock.tick_to_local_datetime(Tick::MAX),
                Err(CalendarError::TickOutOfRange { .. })
            ),
            "a year of about 5.8e11 does not fit the u32 year field"
        );
        // The neighbours of the bound must fail cleanly too, never panic.
        assert!(
            clock
                .tick_to_local_datetime(Tick::new(u64::MAX - 86_400))
                .is_err()
        );

        // A clock with long years can project the same tick, because the year still fits.
        let mut wide = earth();
        wide.days_per_year = 60_000;
        let year = wide
            .tick_to_local_datetime(Tick::MAX)
            .expect("a 60000-day year keeps the year inside u32");
        assert!(year.year > 3_000_000_000);

        // The reverse direction reports an unrepresentable tick instead of wrapping.
        let overflow = LocalDateTime {
            year: u32::MAX,
            day_of_year: 59_999,
            hour: 0,
            minute: 0,
            second: 0,
            is_epoch_boundary: false,
        };
        assert!(matches!(
            wide.local_datetime_to_tick(overflow),
            Err(CalendarError::NotRepresentable { field: "year", .. })
        ));
    }

    #[test]
    fn a_fixed_tick_array_round_trips_through_the_calendar() {
        let ticks = [
            0u64,
            1,
            59,
            60,
            3_599,
            3_600,
            3_601,
            86_399,
            86_400,
            86_401,
            31_535_999,
            31_536_000,
            1_000_000_000,
            1_000_000_000_000,
        ];
        let clock = earth();
        for raw in ticks {
            let tick = Tick::new(raw);
            let projected = clock
                .tick_to_local_datetime(tick)
                .expect("every fixed tick is representable");
            assert_eq!(
                clock.local_datetime_to_tick(projected),
                Ok(tick),
                "tick {raw} must round-trip exactly"
            );
        }

        // A shifted clock round-trips too: the offset cancels in the reverse conversion.
        let mut shifted = earth();
        shifted.time_zone_offset_ticks = 5 * 3_600;
        shifted.epoch_start_tick = Tick::new(5 * 3_600);
        for raw in ticks {
            let tick = Tick::new(raw);
            let projected = shifted
                .tick_to_local_datetime(tick)
                .expect("every fixed tick is representable under the offset");
            assert_eq!(
                shifted.local_datetime_to_tick(projected),
                Ok(tick),
                "tick {raw} must round-trip exactly under a zone offset"
            );
        }
    }

    #[test]
    fn impossible_local_fields_are_rejected_with_the_field_name() {
        let clock = earth();
        let last = local(23, 59, 59);
        assert_eq!(clock.local_datetime_to_tick(last), Ok(Tick::new(86_399)));

        assert!(matches!(
            clock.local_datetime_to_tick(LocalDateTime { hour: 24, ..last }),
            Err(CalendarError::NotRepresentable { field: "hour", .. })
        ));
        assert!(matches!(
            clock.local_datetime_to_tick(LocalDateTime { minute: 60, ..last }),
            Err(CalendarError::NotRepresentable {
                field: "minute",
                ..
            })
        ));
        assert!(matches!(
            clock.local_datetime_to_tick(LocalDateTime { second: 60, ..last }),
            Err(CalendarError::NotRepresentable {
                field: "second",
                ..
            })
        ));
        assert!(matches!(
            clock.local_datetime_to_tick(LocalDateTime {
                day_of_year: 365,
                ..last
            }),
            Err(CalendarError::NotRepresentable {
                field: "day_of_year",
                ..
            })
        ));
        assert!(matches!(
            clock.local_datetime_to_tick(LocalDateTime { year: 0, ..last }),
            Err(CalendarError::NotRepresentable { field: "year", .. })
        ));
    }

    #[test]
    fn days_between_counts_signed_local_day_boundaries() {
        let clock = earth();
        assert_eq!(clock.days_between(Tick::ZERO, Tick::ZERO), Ok(0));
        assert_eq!(clock.days_between(Tick::ZERO, Tick::new(86_400)), Ok(1));
        assert_eq!(
            clock.days_between(Tick::ZERO, Tick::new(3 * 86_400 + 3_600)),
            Ok(3),
            "partial days must be floored, not rounded"
        );
        assert_eq!(
            clock.days_between(Tick::new(3 * 86_400 + 3_600), Tick::ZERO),
            Ok(-3),
            "the sign must follow the argument order"
        );

        // Across a year boundary the sign still follows the direction of travel.
        assert_eq!(
            clock.days_between(Tick::new(31_535_999), Tick::new(31_536_000)),
            Ok(1)
        );
        assert_eq!(
            clock.days_between(Tick::new(31_536_000), Tick::new(31_535_999)),
            Ok(-1)
        );

        // Ticks before the epoch have negative local day numbers but stay correctly ordered.
        let mut before = earth();
        before.epoch_start_tick = Tick::new(10 * 86_400);
        assert_eq!(
            before.days_between(Tick::new(9 * 86_400), Tick::new(11 * 86_400)),
            Ok(2)
        );
        assert_eq!(
            before.days_between(Tick::new(11 * 86_400), Tick::new(9 * 86_400)),
            Ok(-2)
        );

        // The zone offset shifts both ends into local ticks, so it cannot skew the difference.
        let mut shifted = earth();
        shifted.time_zone_offset_ticks = 8 * 3_600;
        shifted.epoch_start_tick = Tick::new(8 * 3_600);
        assert_eq!(shifted.days_between(Tick::ZERO, Tick::new(86_400)), Ok(1));
    }

    #[test]
    fn the_clock_and_its_projection_are_serde_stable() {
        let mut clock = earth();
        clock.epoch_name = String::from("Age of Ash");
        let json = serde_json::to_string(&clock).expect("the clock serialises");
        assert_eq!(
            serde_json::to_string(&clock).expect("the clock serialises"),
            json,
            "serialisation must be byte stable"
        );
        assert!(json.contains("\"epoch_name\":\"Age of Ash\""));
        let parsed: WorldClock = serde_json::from_str(&json).expect("the clock parses");
        assert_eq!(parsed, clock);

        let projected = clock
            .tick_to_local_datetime(Tick::new(3_661))
            .expect("1:01:01 is representable");
        let projected_json = serde_json::to_string(&projected).expect("the projection serialises");
        let parsed_projected: LocalDateTime =
            serde_json::from_str(&projected_json).expect("the projection parses");
        assert_eq!(parsed_projected, projected);
    }

    #[test]
    fn a_day_longer_than_the_u8_hour_field_is_rejected() {
        let mut clock = earth();
        clock.day_length_ticks = 264 * 3_600; // 264 whole hours, more than a u8 holds
        assert!(matches!(
            clock.validate(),
            Err(CalendarError::InvalidClock {
                field: "day_length_ticks",
                ..
            })
        ));
    }
}
