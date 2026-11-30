//! 世界本地日历投影：日长、时区与纪元（CAP-017，
//! `docs/05-domain-runtime-contracts.md` §2.2）。
//!
//! [`Tick`] 是世界唯一的权威时钟。读者看到的一切——本地日期、小时、年份——都是该 tick 的
//! *投影*，绝不是第二个真相来源。[`WorldClock`] 就是一个世界的这种投影：纯配置加整数运算，
//! 因此同一对 `(clock, tick)` 在每个平台、每次重放中都会打印出相同的本地日期时间。
//!
//! # 投影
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
//! 时区偏移在*减去纪元之前*应用，因此纪元、年份编号与小时都处于同一个坐标系：本地墙钟。
//! 一个 tick 0 就是本地纪元午夜的世界，会设置 `epoch_start_tick ==
//! time_zone_offset_ticks`；位于参考经线以西的世界，其本地日历从 tick 0 之后几小时才开始，
//! 之前的 tick 会被当作“纪元之前”拒绝，而不是静默回绕到上一年。
//!
//! # 两条整除规则：拒绝而不是舍入
//!
//! 1. `ticks_per_hour` 必须整除 [`SECONDS_PER_HOUR`]。一个 tick 必须是整数秒，
//!    否则 `second` 字段只能截断，`local_datetime_to_tick(tick_to_local_datetime(t))`
//!    也就不再返回 `t`。
//! 2. `day_length_ticks` 必须是整小时数（`day_length_ticks % ticks_per_hour == 0`），
//!    且得到的本地日长必须放得进 `u8` 的 `hour` 字段（最多 255 本地小时）。
//!
//! 两条规则都是*拒绝*而非舍入：时钟是配置，无法精确投影的配置属于内容缺陷，
//! 不是可以静默修复的东西。
//!
//! > 对照 job 规范：规范把 `ticks_per_hour * 24` 命名为日长除数，这会把每个本地日
//! > 钉死为 24 个地球小时的整数倍，从而禁止本能力要支持的情形——旧引擎有 40 小时的一天，
//! > 允许 `hour` 最大到 39（`timeSync.ts` 的 `toLocal`）。因此实现的规则更严格：
//! > “每天必须是整小时数”，24 只在叙述文字和 [`SECONDS_PER_HOUR`] 中作为地球参考日保留。
//! > 见 [`WorldClock::validate`]。
//!
//! # 确定性
//!
//! 不用浮点、不用 `Instant`、不用 `SystemTime`、不用区域设置、不用映射遍历：
//! 每个中间量都是 `i128`/`u64` 整数，每个可能失败的算术步骤都是 `checked_*`，
//! 每个失败都返回 [`CalendarError`] 而不是 panic。某 tick 投影出的年份或日内值放不进字段时，
//! 会被拒绝而非截断。用无效时钟转换会返回 [`CalendarError::InvalidClock`]，而不是除以零。

use crate::Tick;

/// 一小时中的秒数：`hour`/`minute`/`second` 拆分的基础。
///
/// [`WorldClock`] 的 `ticks_per_hour` 必须整除该值，以保证一个 tick 总是整数秒。
pub const SECONDS_PER_HOUR: u64 = 3_600;

/// 一分钟中的秒数。
const SECONDS_PER_MINUTE: u64 = 60;

/// 一小时中的分钟数。
const MINUTES_PER_HOUR: u64 = 60;

/// 一个世界的本地日历配置：日长、年长、纪元与时区。
///
/// 该结构体是纯数据，可生成、可存入快照、可逐字节比较。它不带行为，也不缓存派生值：
/// 每次转换都从这些字段重新计算，并先调用 [`WorldClock::validate`]，
/// 因此构造后被改动的时钟绝不可能带着过期的派生状态被使用。
///
/// 字段是公有的，因为这是一份配置记录，而不是承载不变量的类型：
/// [`WorldClock::validate`] 是唯一的关口，每次转换都经过它。
///
/// 序列化通过 `serde` 按上述声明顺序进行；`epoch_name` 是自有 `String`，
/// 因此该记录无需生命周期即可反序列化（它只是展示数据，绝不作为决策输入，
/// 也被排除在任何跨边界身份之外）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorldClock {
    /// 一个本地日的长度，以 tick 计。
    ///
    /// 在该时钟上必须是正的整小时数（`day_length_ticks % ticks_per_hour == 0`），
    /// 且最多 255 个本地小时。
    pub day_length_ticks: u32,

    /// 一个本地小时中的 tick 数。
    ///
    /// 必须为正且整除 [`SECONDS_PER_HOUR`]，例如 `1`（一个 tick 是一小时）、
    /// `60`（一个 tick 是一分钟）或 `3_600`（一个 tick 是一秒）。
    pub ticks_per_hour: u32,

    /// 一个本地年中的天数。
    ///
    /// 必须为正。没有闰年规则：需要闰年的世界要么增大 `days_per_year`，
    /// 要么在叙事层拆分年份，因为具有两种年长的日历就是第二个时间原点。
    pub days_per_year: u16,

    /// 纪元的显示名称，例如 `"Age of Ash"`。
    ///
    /// 自由文本：永不解析、永不比较，也不参与任何算术决策。
    pub epoch_name: String,

    /// 第 1 年第 0 天第 0 小时开始的本地 tick。
    ///
    /// 以*本地* tick 表示，即已应用 `time_zone_offset_ticks` 之后的值，
    /// 这样纪元与投影共享同一个原点。tick 0 即本地纪元午夜的世界，
    /// 把该值设为与 `time_zone_offset_ticks` 相同（零偏移时通常是 [`Tick::ZERO`]）。
    pub epoch_start_tick: Tick,

    /// 从世界 tick 到本地 tick 的偏移；位于参考经线以西的时区为负数。
    ///
    /// 偏移是普通的 tick 计数，而非时区数据库查询：确定性重放不得依赖宿主的时区规则
    /// 或夏令时切换。
    pub time_zone_offset_ticks: i32,
}

/// 从 [`Tick`] 推导出的世界本地日历坐标。
///
/// 所有字段都是整数，且相对于所属的 [`WorldClock`]：`year` 从 1 开始，`day_of_year` 从 0 开始，
/// `hour`/`minute`/`second` 是本地墙钟字段。这是从权威 tick 推导出的展示与叙事数据——
/// 绝不会被写回为第二个时钟。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocalDateTime {
    /// 本地年份，纪元第一年为 1。
    pub year: u32,

    /// 本地年内的第几天，从 0 开始。
    pub day_of_year: u16,

    /// 本地一天中的小时，范围 `0..hours_per_day`（字段是 `u8`，所以最多 255）。
    pub hour: u8,

    /// 本地一小时中的分钟，范围 `0..60`。
    pub minute: u8,

    /// 本地一分钟中的秒，范围 `0..60`。用 `u16` 为亚分钟分辨率粗于地球秒的时钟留出空间，
    /// 同时不会超过该范围。
    pub second: u16,

    /// 该时刻是否恰好是纪元的第一个瞬间。
    ///
    /// 只有纪元的第一个瞬间是边界；之后每一年的第一瞬间只是普通的年份翻转。
    pub is_epoch_boundary: bool,
}

/// 某个 tick 为何无法投影到 [`WorldClock`] 上，或某个本地日期时间为何无法转回 tick。
///
/// 每个变体都显式且可机器匹配：不做裁剪，也没有任何失败被静默报告为零。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarError {
    /// 时钟本身不可用：长度为零，或日/小时分辨率无法精确投影。
    #[error("invalid world clock field '{field}': {reason}")]
    InvalidClock {
        /// 被拒绝字段的名称，例如 `"day_length_ticks"`。
        field: &'static str,
        /// 该值被拒绝的原因。
        reason: &'static str,
    },

    /// 该 tick（或其投影出的本地 tick）超出可表示的日历范围：早于纪元，
    /// 或年份放不进 [`LocalDateTime::year`]。
    #[error("local tick {local_tick} is outside the representable calendar range")]
    TickOutOfRange {
        /// 应用时区偏移后的本地 tick，用 `i128` 表示，以便即使为负数也能精确上报。
        local_tick: i128,
    },

    /// 某个本地日期时间字段在该时钟上不可能出现，或该值不落在 tick 边界上，
    /// 因此没有精确的 tick。
    #[error("local datetime field '{field}' value {value} is not representable on this clock")]
    NotRepresentable {
        /// 被拒绝字段的名称，例如 `"hour"` 或 `"time_of_day"`。
        field: &'static str,
        /// 被拒绝的值：字段值，或对 `"time_of_day"` 而言是一天中的秒数。
        value: i128,
    },
}

impl WorldClock {
    /// 检查该时钟能否被精确投影。
    ///
    /// # Errors
    ///
    /// 在以下情况返回 [`CalendarError::InvalidClock`] 并指出出错字段：
    ///
    /// - `day_length_ticks` 为零、不是整小时数（`day_length_ticks % ticks_per_hour != 0`），
    ///   或意味着一天超过 255 个本地小时（`hour` 字段是 `u8`）；
    /// - `ticks_per_hour` 为零，或不整除 [`SECONDS_PER_HOUR`]，因为那样一个 tick
    ///   将是小数秒，`second` 字段无法精确；
    /// - `days_per_year` 为零。
    ///
    /// 两条整除规则都是拒绝而非舍入；模块文档解释了为何把 job 中的 `ticks_per_hour * 24`
    /// 除数收紧为 `ticks_per_hour`。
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

    /// 一天中的本地小时数，例如慢自转世界上的 `40`。
    ///
    /// # Errors
    ///
    /// 时钟无效时返回 [`CalendarError::InvalidClock`]。
    pub fn hours_per_day(&self) -> Result<u32, CalendarError> {
        self.validate()?;
        Ok(self.day_length_ticks / self.ticks_per_hour)
    }

    /// 一个本地日中的秒数。
    ///
    /// # Errors
    ///
    /// 时钟无效时返回 [`CalendarError::InvalidClock`]。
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

    /// 把一个世界 tick 投影到本地日历上。
    ///
    /// # Errors
    ///
    /// - 时钟未通过 [`Self::validate`] 时返回 [`CalendarError::InvalidClock`]；
    /// - 该 tick 的本地投影早于纪元，或其年份放不进 `u32` 时，返回
    ///   [`CalendarError::TickOutOfRange`]。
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

    /// 把一个本地日历坐标转回它所表示的世界 tick。
    ///
    /// 对 [`Self::tick_to_local_datetime`] 产生的每个值，这都是其逆操作。
    /// 不落在 tick 边界上的本地时间（例如一个 tick 为整小时的时钟上的 30 分）没有精确 tick，
    /// 会被拒绝而不是舍入。
    ///
    /// # Errors
    ///
    /// - 时钟未通过 [`Self::validate`] 时返回 [`CalendarError::InvalidClock`]；
    /// - `year` 为 0，`day_of_year`、`hour`、`minute` 或 `second` 越界，
    ///   或该时刻不落在 tick 上时，返回 [`CalendarError::NotRepresentable`]；
    /// - 得到的世界 tick 为负数或放不进 `u64` 时，返回 [`CalendarError::TickOutOfRange`]。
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

    /// 从 `a` 到 `b` 跨过的本地*日边界*的有符号数量。
    ///
    /// 结果是两个本地日号之差（欧几里得向下取整，因此 `b` 更早时为负数），
    /// 这意味着不完整的天数不会进位：从第 0 天的第一瞬间到三天零一小时之后是 `3`，
    /// 反向则是 `-3`。这里允许纪元之前的 tick——它们的本地日号只是负数——
    /// 因为比较两个 tick 从不需要日历可表示。
    ///
    /// 返回 [`Result`] 而非裸 `i64`：否则 `day_length_ticks` 为零的时钟会除以零，
    /// 而该失败必须被报告而不是 panic。超过 `i64` 天范围的跨度会饱和，
    /// 只有近乎零长的天加上数十亿年的 tick 跨度才可能产生这种情况。
    ///
    /// # Errors
    ///
    /// 时钟未通过 [`Self::validate`] 时返回 [`CalendarError::InvalidClock`]。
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

    /// 该时钟上一秒中的 tick 数；有效时钟至少为 1。
    ///
    /// 私有辅助函数：它用 `ticks_per_hour` 做除数，因此只能在 [`Self::validate`]
    /// 成功之后调用。
    fn seconds_per_tick(&self) -> u64 {
        SECONDS_PER_HOUR / u64::from(self.ticks_per_hour)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一个 tick 等于一秒，一天 24 小时，一年 365 天，纪元在世界 tick 0，时区 UTC。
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

        // 365 天的年提前一天翻转，因此多出来的那一天确实是闰日。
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

        // 纪元在本地零点时，仅靠偏移就能把墙钟往前推。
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
        // 边界邻近值也必须干净地失败，绝不能 panic。
        assert!(
            clock
                .tick_to_local_datetime(Tick::new(u64::MAX - 86_400))
                .is_err()
        );

        // 年长的时钟仍能投影同一个 tick，因为年份仍然放得下。
        let mut wide = earth();
        wide.days_per_year = 60_000;
        let year = wide
            .tick_to_local_datetime(Tick::MAX)
            .expect("a 60000-day year keeps the year inside u32");
        assert!(year.year > 3_000_000_000);

        // 反方向会报告无法表示的 tick，而不是回绕。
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

        // 带偏移的时钟同样能往返：偏移在反向转换中相互抵消。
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

        // 跨越年边界时，符号依然遵循行进方向。
        assert_eq!(
            clock.days_between(Tick::new(31_535_999), Tick::new(31_536_000)),
            Ok(1)
        );
        assert_eq!(
            clock.days_between(Tick::new(31_536_000), Tick::new(31_535_999)),
            Ok(-1)
        );

        // 纪元之前的 tick 本地日号为负，但仍保持正确顺序。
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

        // 时区偏移把两端都平移为本地 tick，因此不会使差值失真。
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
