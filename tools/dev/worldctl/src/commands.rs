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

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use app_api::projection::{ProjectionRequest, ProjectionView, projection_query};
use serde_json::{Value, json};
use world_domain::civil::CivilDate;
use world_domain::{Tick, WorldId};
use world_sim::astro::{self, GeoPoint, PolarState};
use world_sim::session::{SessionError, WorldSession};
use world_sim::state::WorldState;
use world_sim::systems::default_registry;
use world_store::{
    CommandActorLog, CommandLog, DecisionLog, SaveError, SaveMeta, SaveSink, SqliteSaveSink,
};

use app_api::access;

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
            beings,
            regions,
        } => new(
            &world_dir,
            seed,
            &archetype,
            name.as_deref(),
            beings,
            &regions,
        ),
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
        Command::Command {
            world_dir,
            kind,
            command_id,
            location,
            tax_bp,
            being,
            amount,
            intent,
            field,
            value,
            region,
            censorship_bp,
            parcel,
            improved_bp,
            practice,
            ticks,
        } => player_command(
            &world_dir,
            &kind,
            command_id.as_deref(),
            location.as_deref(),
            tax_bp,
            being.as_deref(),
            amount,
            intent.as_deref(),
            field.as_deref(),
            value,
            region.as_deref(),
            censorship_bp,
            parcel.as_deref(),
            improved_bp,
            practice.as_deref(),
            ticks,
        ),
        Command::Almanac { world_dir, tick } => run_almanac(&world_dir, tick),
        Command::Content {
            action,
            pack_dir,
            out_dir,
        } => content(&action, &pack_dir, out_dir.as_deref()),
        Command::Access {
            world_dir,
            action,
            name,
            role,
            token,
        } => access_command(
            &world_dir,
            &action,
            name.as_deref(),
            role.as_deref(),
            token.as_deref(),
        ),
        Command::Astro {
            world_dir,
            city,
            latitude_deg,
            longitude_deg,
            date,
            tz_minutes,
            minute,
        } => match (world_dir, city) {
            (Some(world_dir), Some(city)) => run_astro_city(&world_dir, &city, minute),
            _ => run_astro(
                latitude_deg.ok_or_else(|| ToolError::usage("astro needs --lat"))?,
                longitude_deg.ok_or_else(|| ToolError::usage("astro needs --lon"))?,
                date.as_deref()
                    .ok_or_else(|| ToolError::usage("astro needs --date"))?,
                tz_minutes.unwrap_or(0),
                minute,
            ),
        },
    }
}

/// 世界某个 tick 的节气与月相（R36）。只读；`--tick` 可查历史或未来，不推进世界。
fn run_almanac(world_dir: &Path, tick: Option<u64>) -> Result<Exit, ToolError> {
    let opened = open(world_dir)?;
    let state = opened.session.world();
    let at = tick.unwrap_or_else(|| state.meta.tick.get());
    let watch =
        world_sim::almanac::sky_watch(&state.meta.clock, &state.physical.celestial, Tick::new(at))
            .map_err(|error| ToolError::usage(error.to_string()))?;
    let term = &watch.solar_term;
    let moon = watch.moon.as_ref();
    let out = json!({
        "kind": "almanac",
        "tick": at.to_string(),
        "civil_time": watch.civil_time.iso_string(),
        "civil_date": watch.civil_time.date.iso_string(),
        "civil_weekday": watch.civil_time.date.weekday_iso(),
        "tz_minutes": watch.tz_minutes,
        "solar_term": term.name,
        "solar_term_index": term.index,
        "solar_term_lambda_deg": term.lambda_deg,
        "minutes_since_term": term.entered_minutes_ago,
        "minutes_to_next_term": term.minutes_to_next,
        "next_term_lambda_deg": term.next_lambda_deg,
        // 没有月亮的世界（`Celestial.moon = None`）这四项为 null，而不是编一个月相。
        "moon_phase": moon.map(|moon| moon.name),
        "moon_age_days_milli": moon.map(|moon| moon.age_days_milli),
        "moon_fraction_permille": moon.map(|moon| moon.fraction_permille),
        "moon_illumination_permille": moon.map(|moon| moon.illumination_permille),
    });
    emit(&out)?;
    Ok(Exit::Success)
}

/// 世界当前 tick 在某城市的当地太阳时间（R35）。只读；不解码快照之外的任何文件。
fn run_astro_city(
    world_dir: &Path,
    city_text: &str,
    minute: Option<i32>,
) -> Result<Exit, ToolError> {
    let opened = open(world_dir)?;
    let state = opened.session.world();
    let city = resolve_city(state, city_text)?;
    let solar = astro::city_solar(
        &state.meta.clock,
        &state.physical.celestial,
        state.meta.tick,
        city,
    )
    .map_err(|error| ToolError::usage(error.to_string()))?;
    let reference = city
        .reference
        .as_ref()
        .expect("city_solar requires reference");
    let mut out = json!({
        "kind": "city_solar",
        "city": city.name,
        "city_id": format!("{:032x}", city.id.raw()),
        "tick": state.meta.tick.get().to_string(),
        "civil_date": solar.civil_date.iso_string(),
        "civil_weekday": solar.civil_date.weekday_iso(),
        "reference_city": reference.name,
        "reference_country": reference.country_code,
        "latitude_deg": f64::from(reference.latitude_micro_deg) / 1_000_000.0,
        "longitude_deg": f64::from(reference.longitude_micro_deg) / 1_000_000.0,
        "tz_minutes": solar.utc_offset_minutes,
        "polar": match solar.daylight.polar {
            PolarState::Normal => "normal",
            PolarState::PolarDay => "polar_day",
            PolarState::PolarNight => "polar_night",
        },
        "sunrise_minute": solar.daylight.sunrise_minute,
        "sunset_minute": solar.daylight.sunset_minute,
        "solar_noon_minute": solar.daylight.solar_noon_minute,
        "day_length_minutes": solar.daylight.day_length_minutes,
    });
    if let Some(minute) = minute {
        let point = GeoPoint {
            latitude_deg: f64::from(reference.latitude_micro_deg) / 1_000_000.0,
            longitude_deg: f64::from(reference.longitude_micro_deg) / 1_000_000.0,
        };
        let altitude = astro::sun_altitude_deg(
            solar.civil_date,
            point,
            i32::from(solar.utc_offset_minutes),
            minute,
            state.physical.celestial.obliquity_deg(),
        )
        .map_err(|error| ToolError::usage(error.to_string()))?;
        out["minute"] = json!(minute);
        out["sun_altitude_deg"] = json!(altitude);
    }
    emit(&out)?;
    Ok(Exit::Success)
}

/// 按城市名或 id 计数找城市；找不到时把世界里的城市列出来，不猜。
fn resolve_city<'a>(
    state: &'a WorldState,
    text: &str,
) -> Result<&'a world_sim::state::City, ToolError> {
    if let Some(city) = state
        .physical
        .cities
        .values()
        .find(|city| city.name == text)
    {
        return Ok(city);
    }
    if let Some(city) = text.parse::<u128>().ok().and_then(|counter| {
        state
            .physical
            .cities
            .values()
            .find(|city| city.id.counter() == counter)
    }) {
        return Ok(city);
    }
    let known = state
        .physical
        .cities
        .values()
        .map(|city| format!("{}（{}）", city.name, city.id.counter()))
        .collect::<Vec<_>>()
        .join("、");
    Err(ToolError::usage(format!(
        "no city {text:?} in this world; known: {known}"
    )))
}

/// 打印某地某日的太阳时间（R34）。纯函数投影，不打开世界、不读写任何状态。
fn run_astro(
    latitude_deg: f64,
    longitude_deg: f64,
    date_text: &str,
    tz_minutes: i32,
    minute: Option<i32>,
) -> Result<Exit, ToolError> {
    let date = parse_civil_date(date_text)?;
    let point = GeoPoint {
        latitude_deg,
        longitude_deg,
    };
    // 纯函数投影不打开世界，就没有世界自己的天体参数：按现实地球算，并把用的倾角写进输出。
    // 要查某个世界自己的太阳，走 `astro --world-dir --city`（读 `Physical.celestial`）。
    let obliquity_deg = world_sim::celestial::Celestial::REAL_EARTH.obliquity_deg();
    let day = astro::daylight(date, point, tz_minutes, obliquity_deg)
        .map_err(|error| ToolError::usage(error.to_string()))?;
    let mut out = json!({
        "kind": "astro",
        "civil_date": date.iso_string(),
        "latitude_deg": latitude_deg,
        "longitude_deg": longitude_deg,
        "tz_minutes": tz_minutes,
        "obliquity_deg": obliquity_deg,
        "polar": match day.polar {
            PolarState::Normal => "normal",
            PolarState::PolarDay => "polar_day",
            PolarState::PolarNight => "polar_night",
        },
        "sunrise_minute": day.sunrise_minute,
        "sunset_minute": day.sunset_minute,
        "solar_noon_minute": day.solar_noon_minute,
        "day_length_minutes": day.day_length_minutes,
    });
    if let Some(minute) = minute {
        let altitude = astro::sun_altitude_deg(date, point, tz_minutes, minute, obliquity_deg)
            .map_err(|error| ToolError::usage(error.to_string()))?;
        out["minute"] = json!(minute);
        out["sun_altitude_deg"] = json!(altitude);
    }
    emit(&out)?;
    Ok(Exit::Success)
}

/// 把 `YYYY-MM-DD` 解析成 [`CivilDate`]；月日越界交给 [`CivilDate`] 的校验拒绝。
fn parse_civil_date(text: &str) -> Result<CivilDate, ToolError> {
    let usage = || {
        ToolError::usage(format!(
            "--date must be YYYY-MM-DD (Gregorian), got {text:?}"
        ))
    };
    let mut parts = text.split('-');
    let year = parts
        .next()
        .ok_or_else(usage)?
        .parse::<i32>()
        .map_err(|_| usage())?;
    let month = parts
        .next()
        .ok_or_else(usage)?
        .parse::<u8>()
        .map_err(|_| usage())?;
    let day = parts
        .next()
        .ok_or_else(usage)?
        .parse::<u8>()
        .map_err(|_| usage())?;
    if parts.next().is_some() {
        return Err(usage());
    }
    let date = CivilDate { year, month, day };
    match date.days_in_month() {
        Some(last) if day >= 1 && day <= last => {}
        _ => {
            return Err(ToolError::usage(format!(
                "{text:?} is not a valid Gregorian date"
            )));
        }
    }
    Ok(date)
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
    beings: Option<u32>,
    regions: &[String],
) -> Result<Exit, ToolError> {
    ensure_access_process_operator()?;
    let dir = WorldDir::new(world_dir);
    if dir.is_world() {
        return Err(ToolError::usage(format!(
            "{} already holds a world; use `worldctl info` or pick another --world-dir",
            dir.root().display()
        )));
    }

    let archetype = world::parse_archetype(archetype)?;
    let generated = world::generate(archetype, seed, name)?;
    // R20：只有用户显式给了 --beings 或 --region 才走可配置路径。两个都不给时必须走
    // R19 的固定 28 人路径，否则默认世界的初始哈希会被“新入口”无声改掉。
    let population = if beings.is_none() && regions.is_empty() {
        None
    } else {
        Some(app_api::materialise::StartPopulation {
            total: beings.unwrap_or(app_api::materialise::DEFAULT_START_BEINGS),
            regions: regions.to_vec(),
        })
    };
    let state = match &population {
        None => world::materialise(&generated)?,
        Some(start) => world::materialise_with_population(&generated, start)?,
    };
    let state_hash = world_sim::projection::state_hash(&state);

    // R20：把“这批人落在哪些 Region / Location”直接报出来。没有 City 实体，所以 key 是
    // `Region / Location`；不冒充现实城市名，只让用户看见引擎里的空间层级。必须在
    // `WorldSession::new` 拿走 `state` 之前算完。
    let beings_count = state.society.beings.len() as u64;
    let mut by_region: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_location: BTreeMap<String, u64> = BTreeMap::new();
    for being in state.society.beings.values().filter(|being| being.alive) {
        let Some(location) = state.physical.locations.get(&being.location) else {
            continue;
        };
        let Some(region) = state.physical.regions.get(&location.region) else {
            continue;
        };
        *by_region.entry(region.name.clone()).or_default() += 1;
        *by_location
            .entry(format!("{} / {}", region.name, location.name))
            .or_default() += 1;
    }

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
        "beings": beings_count,
        "beings_by_region": by_region,
        "beings_by_location": by_location,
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
    ensure_world_write(world_dir, "advance a world")?;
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

    // R30：档案容量。`archive_records` 来自归档文件头部，`history_records` 是本次加载
    // 重建出来的内存镜像条数；两者在正常世界应相等，差值是「本进程还没归档的活日志」。
    // 文件不存在时两处都为 0，而不是报错——新世界还没写过任何批次。
    let archive_path = world_dir.join(world_store::archive::ARCHIVE_FILE);
    let archive_bytes = std::fs::metadata(&archive_path).map_or(0, |meta| meta.len());
    let archive_records =
        world_store::archive::ArchiveFile::open(&archive_path, state.meta.world_id)
            .map_or(0, |archive| archive.header().records);

    // R33：真实公历投影。只读，不写状态；纪元 1978-01-01 见 `world_domain::civil`。
    // tick 早于纪元时三项都是 `null`，而不是编一个假日期。
    let civil = world_domain::civil::civil_date_at(&state.meta.clock, state.meta.tick).ok();
    let civil_date = civil.map_or(serde_json::Value::Null, |d| json!(d.iso_string()));
    let civil_weekday = civil.map_or(serde_json::Value::Null, |d| json!(d.weekday_iso()));
    let civil_day_of_year = civil.map_or(serde_json::Value::Null, |d| json!(d.day_of_year()));

    // R61：命令输入日志的只读诊断。`WorldSession::open` 不读日志，所以坏日志不会让
    // `info` 失败；这里把“能不能安全打开”与“日志本身长什么样”分开报告。
    let command_log = CommandLog::new(world_dir).inspect();
    let actor_log = CommandActorLog::new(world_dir).inspect();
    let access_users = access::list_users(world_dir);
    let (access_user_count, access_error) = match &access_users {
        Ok(users) => (users.len(), None),
        Err(error) => (0, Some(error.to_string())),
    };

    emit(&json!({
        "kind": "info",
        "world_id": state.meta.world_id.to_hex(),
        "world_name": state.meta.name,
        "world_seed": state.meta.world_seed.to_string(),
        "archetype": opened.manifest.archetype,
        "output_blake3": opened.manifest.output_blake3,
        "tick": state.meta.tick.get().to_string(),
        "civil_date": civil_date,
        "civil_weekday": civil_weekday,
        "civil_day_of_year": civil_day_of_year,
        "revision": state.meta.revision.get().to_string(),
        "state_hash": hex32(&state_hash),
        "alive_count": alive,
        "being_count": state.society.beings.len(),
        "birth_records": state.society.births.len(),
        "newborns_by_sex": {
            "female": state.society.births.values().filter(|record| !record.has_no_parent_record() && record.sex == world_sim::birth::Sex::Female).count(),
            "male": state.society.births.values().filter(|record| !record.has_no_parent_record() && record.sex == world_sim::birth::Sex::Male).count(),
        },
        "region_count": state.physical.regions.len(),
        "city_count": state.physical.cities.len(),
        "location_count": state.physical.locations.len(),
        "species_count": state.ecology.species_count,
        "event_count": state.narrative.events.len(),
        "archive_records": archive_records,
        "archive_bytes": archive_bytes,
        "history_records": state.narrative.history.len(),
        "command_log": {
            "exists": command_log.exists,
            "bytes": command_log.bytes,
            "records": command_log.records,
            "unique_command_ids": command_log.unique_command_ids,
            "duplicate_command_id_count": command_log.duplicate_command_id_count,
            "duplicate_command_ids": command_log.duplicate_command_ids,
            "first_issued_at_tick": command_log.first_issued_at_tick.map(|tick| tick.to_string()),
            "last_issued_at_tick": command_log.last_issued_at_tick.map(|tick| tick.to_string()),
            "header_ok": command_log.header_ok,
            "version": command_log.version,
            "unparsed_bytes": command_log.unparsed_bytes,
            "status": command_log.status.as_str(),
            "error": command_log.error,
        },
        "command_actors": {
            "exists": actor_log.exists,
            "bytes": actor_log.bytes,
            "records": actor_log.records,
            "users": actor_log.users,
            "last": actor_log.last,
            "status": actor_log.status.as_str(),
            "error": actor_log.error,
        },
        "access": {
            "users_file_exists": access::users_path(world_dir).exists(),
            "user_count": access_user_count,
            "status": if access_error.is_some() {
                "invalid"
            } else if access::users_path(world_dir).exists() {
                "ok"
            } else {
                "missing"
            },
            "error": access_error,
        },
        "treasury": state.polity.treasury.get().to_string(),
        "polity": {
            "legitimacy_bp": state.polity.legitimacy_bp,
            "tax_compliance_bp": state.polity.tax_compliance_bp,
            "unrest_bp": state.polity.unrest_bp,
            "treasury_at_last_day": state.polity.treasury_at_last_day.get().to_string(),
            "crisis_threshold_bp": world_sim::politics::legitimacy::CRISIS_THRESHOLD_BP,
        },
        // R52：每个区域的舆论刻度与审查级别。没有登记过的区域读作中性，所以空段
        // 也会把每个区域列出来（信任 5,000、传言 0、失真 0、审查 0）。
        "opinion": {
            "regions": state
                .physical
                .regions
                .keys()
                .map(|region| {
                    let opinion = state.public_opinion.opinion_of(*region);
                    json!({
                        "region": region.to_base32(),
                        "trust_bp": opinion.trust_bp,
                        "rumor_bp": opinion.rumor_bp,
                        "distortion_bp": opinion.distortion_bp,
                        "censorship_bp": state.public_opinion.censorship_of(*region),
                    })
                })
                .collect::<Vec<_>>(),
            "rumor_surge_threshold_bp": world_sim::opinion::RUMOR_SURGE_BP,
        },
        "markets": state
            .economy
            .markets
            .values()
            .map(|market| {
                json!({
                    "location": market.location.to_base32(),
                    "tax_bp": market.tax_bp.get(),
                    "chartered": market.chartered_at.is_some(),
                })
            })
            .collect::<Vec<_>>(),
        "health": app_api::state_view::health::build(state),
        // R69：只读人口诊断。年龄带与死因全账本不进入 Snapshot/DTO 契约，
        // 只给 CLI 与 E7a/E7e 的证据核对用；缺失年龄/死因单独计数，不猜。
        "demography": app_api::state_view::demography::build(state),
        "civil_law": civil_law_wire(&state.rules.civil),
        "soil": soil_wire(state),
        "terrain": terrain_wire(state),
        "ecology": ecology_wire(state),
        "calendar": calendar_wire(state),
        "latest_save": meta.map(save_wire),
    }))?;
    Ok(Exit::Success)
}

/// `worldctl command` —— 提交一条玩家命令并在同一进程里推进它落地（R31）。
///
/// 命令队列只活在会话内存里：不在这里推进并保存，命令就随进程消失，所以
/// `--ticks` 最小是 1。被拒绝的命令不写状态，进程以退出码 1 结束。
/// 与 CLI 的七个可选参数一一对应；拆结构体只会把同一组参数搬两次。
#[allow(clippy::too_many_arguments)]
fn player_command(
    world_dir: &Path,
    kind: &str,
    command_id: Option<&str>,
    location: Option<&str>,
    tax_bp: Option<u16>,
    being: Option<&str>,
    amount: Option<i64>,
    intent: Option<&str>,
    field: Option<&str>,
    value: Option<i64>,
    region: Option<&str>,
    censorship_bp: Option<u16>,
    parcel: Option<&str>,
    improved_bp: Option<u16>,
    practice: Option<&str>,
    ticks: u32,
) -> Result<Exit, ToolError> {
    if ticks == 0 {
        return Err(ToolError::usage(
            "--ticks must be at least 1: the command queue does not survive this process",
        ));
    }
    let identity = world_identity(world_dir)?;
    let opened = open(world_dir)?;
    let mut session = opened.session;
    // R60/R62：命令日志是输入历史，不是世界状态。先注入再接收新命令，
    // 同一个 command_id 才不会在重启后被重新裁决一次。只注入快照 tick
    // 之前的记录：日志追加在保存之前，崩溃后日志可能领先快照。
    let log = CommandLog::new(world_dir);
    if log.exists() {
        let history = log.load_committed(session.tick()).map_err(|error| {
            ToolError::contradiction(format!("could not read the command log: {error}"))
        })?;
        session.attach_command_history(history);
    }
    // R63：裁决台账与命令日志同一水位；同一 id 重启后返回原裁决。
    let decisions = DecisionLog::new(world_dir);
    if decisions.exists() {
        let committed = decisions.load_committed(session.tick()).map_err(|error| {
            ToolError::contradiction(format!("could not read the command decisions: {error}"))
        })?;
        session.attach_command_decisions(committed);
    }
    session
        .start()
        .map_err(|error| session_error("could not start the world", &error))?;
    let fallback = format!(
        "cli-{}-{}-{}",
        session.tick().get(),
        kind,
        session.world().meta.revision.get()
    );
    let request = app_api::PlayerCommandRequest {
        world_id: session.world().meta.world_id.to_hex(),
        command_id: command_id.map_or(fallback, str::to_owned),
        expected_revision: None,
        kind: kind.to_owned(),
        location: location.map(str::to_owned),
        tax_bp,
        being: being.map(str::to_owned),
        amount,
        intent: intent.map(str::to_owned),
        field: field.map(str::to_owned),
        value,
        region: region.map(str::to_owned),
        censorship_bp,
        parcel: parcel.map(str::to_owned),
        improved_bp,
        practice: practice.map(str::to_owned),
    };
    let outcome = app_api::submit_player_command_authenticated(
        world_dir,
        &identity,
        &mut session,
        &request,
        "worldctl.command",
    )
    .map_err(|error| api_error("could not submit the player command", &error))?;
    emit(&json!({
        "kind": "command",
        "command_id": outcome.command_id,
        "command_kind": outcome.kind,
        "code": outcome.code,
        "accepted": outcome.accepted,
        "detail": outcome.detail,
        "tick": outcome.tick.to_string(),
        "revision": outcome.revision.to_string(),
        "commands_applied": outcome.commands_applied.to_string(),
        "commands_rejected": outcome.commands_rejected.to_string(),
    }))?;
    // 裁决台账先写：拒绝也是同一 command_id 的幂等墓碑，不能因为不推进就丢掉。
    record_command_decisions(world_dir, &session)?;
    if !outcome.accepted {
        return Ok(Exit::Contradiction);
    }

    // 接受后才写命令输入：拒绝不改变世界，不需要重放；最后推进并保存。
    record_command_history(world_dir, &session)?;

    let start_tick = session.tick();
    let mut remaining = ticks;
    let mut applied: u32 = 0;
    while remaining > 0 {
        let before = session.tick();
        session
            .advance(remaining)
            .map_err(|error| session_error("could not advance the world", &error))?;
        let progressed = session.tick().get().saturating_sub(before.get());
        if progressed == 0 {
            return Err(ToolError::contradiction(
                "the kernel accepted no ticks (its tick budget is zero)",
            ));
        }
        let stepped = u32::try_from(progressed).unwrap_or(u32::MAX);
        applied = applied.saturating_add(stepped);
        remaining = remaining.saturating_sub(stepped);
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
        "kind": "command_summary",
        "command_id": request.command_id,
        "from_tick": start_tick.get().to_string(),
        "to_tick": session.tick().get().to_string(),
        "ticks_applied": applied,
        "revision": session.world().meta.revision.get().to_string(),
        "state_hash": hex32(&state_hash),
        "generation": meta.generation.to_string(),
    }))?;
    Ok(Exit::Success)
}

/// 把本会话裁决过的命令信封追加进 `inputs/commands.wcin`，按 `command_id` 去重。
///
/// 日志是「命令世界的输入事实」：另一个进程加载同一份快照后读它，`replay_to`
/// 才能重新裁决出同一份变更（OPEN-48）。重复运行同一条命令不会重复记录。
fn record_command_history(world_dir: &Path, session: &Session) -> Result<(), ToolError> {
    let log = CommandLog::new(world_dir);
    let known: BTreeSet<String> = log
        .load()
        .map_err(|error| {
            ToolError::contradiction(format!("could not read the command log: {error}"))
        })?
        .into_iter()
        .map(|envelope| envelope.command_id().as_str().to_owned())
        .collect();
    let fresh: Vec<_> = session
        .command_history()
        .iter()
        .filter(|envelope| !known.contains(envelope.command_id().as_str()))
        .cloned()
        .collect();
    log.append(&fresh).map_err(|error| {
        ToolError::contradiction(format!("could not append the command log: {error}"))
    })
}

/// 把本进程新裁决写进 `<world>/inputs/commands.decisions`，按 `command_id` 去重。
fn record_command_decisions(world_dir: &Path, session: &Session) -> Result<(), ToolError> {
    DecisionLog::new(world_dir)
        .append(session.fresh_command_decisions())
        .map_err(|error| {
            ToolError::contradiction(format!("could not append the command decisions: {error}"))
        })
}

/// `worldctl save` — commit the current state as a new generation.
fn save(world_dir: &Path) -> Result<Exit, ToolError> {
    ensure_world_write(world_dir, "save a world")?;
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

    let command_hint = command_replay_hint(world_dir, opened.session.world(), oldest.tick);
    // 命令输入日志：R31 时命令队列只在内存，跨进程重放必分叉（OPEN-48）。
    // 现在 `command` 子命令把它写进 `inputs/commands.wcin`，这里读回并注入，
    // `replay_to` 会在每个 tick 的输入阶段重新裁决它。回放从更早的基线开始，
    // 需要所有输入记录（包括基线 tick 上、尚未落地的那一条），因此这里用
    // `load()` 而不是打开会话时的 `load_committed()`。
    let command_history = CommandLog::new(world_dir).load().map_err(|error| {
        ToolError::contradiction(format!("could not read the command log: {error}"))
    })?;
    let mut session = opened.session;
    session
        .load_generation(oldest.generation)
        .map_err(|error| session_error("could not load the baseline save", &error))?;
    session.attach_command_history(command_history.clone());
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
                command_hint.as_deref(),
            );
        }
        verified.push(json!({
            "tick": checkpoint.tick.get().to_string(),
            "generation": checkpoint.generation.to_string(),
            "state_hash": hex32(&actual),
        }));
    }

    // 分块世界里，最旧保留存档（如 tick 7200）之后还有保存；保存时归档会改变
    // 实时日志的规范状态，trace 的逐 tick 指纹记录的却是“已归档后”的状态。
    // 从最旧存档重放整段会因此在中途的保存边界后分叉。所有保存的状态哈希已在上
    // 面逐代校验；这里把 trace 的基线挪到最后一个 target 之前的保存，保证这一段
    // 内不再跨过归档边界。
    let trace_baseline = checkpoints
        .iter()
        .rfind(|checkpoint| checkpoint.tick < target && checkpoint.tick > oldest.tick)
        .cloned()
        .unwrap_or_else(|| oldest.clone());
    let mut trace_session = if trace_baseline.generation != oldest.generation {
        // 新开会话是为了让它的 trace 为空：`load_generation` 会拿已有 trace 校验
        // 同 tick 的载荷，而 7920 的 trace 记录的是归档前的状态，保存载荷是归档后
        // 的状态。上面已经用旧会话逐代验证过所有保存哈希，这里只重建最后一段的
        // 逐 tick 轨迹。
        let mut fresh = open(world_dir)?.session;
        fresh
            .load_generation(trace_baseline.generation)
            .map_err(|error| session_error("could not load the trace baseline save", &error))?;
        fresh.attach_command_history(command_history.clone());
        fresh
            .start()
            .map_err(|error| session_error("could not start the trace replay", &error))?;
        fresh
    } else {
        session
    };

    advance_to(&mut trace_session, target)?;
    // The same reconstruction for the target tick, which may sit beyond the last checkpoint.
    trace_session.settle_archive();
    let final_hash = world_sim::projection::state_hash(trace_session.world());
    match trace_session.replay_to(target) {
        Ok(report) => {
            note(format!(
                "replayed {} ticks from the save at tick {} ({}) and matched the trace",
                report.ticks_compared,
                report.baseline_tick.get(),
                trace_baseline.snapshot.path
            ));
            emit(&json!({
                "kind": "replay",
                "world_id": world_id.to_hex(),
                "baseline_tick": report.baseline_tick.get().to_string(),
                "baseline_generation": trace_baseline.generation.to_string(),
                "oldest_baseline_tick": oldest.tick.get().to_string(),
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
            command_hint.as_deref(),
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
    hint: Option<&str>,
) -> Result<Exit, ToolError> {
    emit(&json!({
        "kind": "replay_divergence",
        "tick": tick.get().to_string(),
        "expected_state_hash": hex32(expected),
        "actual_state_hash": hex32(actual),
        "baseline_tick": baseline.tick.get().to_string(),
        "baseline_generation": baseline.generation.to_string(),
        "target_tick": target.get().to_string(),
        "hint": hint,
    }))?;
    note(format!(
        "replay diverged at tick {}: recorded {} recomputed {}",
        tick.get(),
        hex32(expected),
        hex32(actual)
    ));
    Ok(Exit::Contradiction)
}

/// 玩家命令从 R43 起是持久化的输入日志（`inputs/commands.wcin`）：`replay` 读它、
/// 按 tick 重新裁决。日志缺失时命令历史不可恢复，从早于命令的存档重放必然分叉；
/// 分叉报告带上这条提示，避免把缺失的日志误读成世界损坏（OPEN-48）。
fn command_replay_hint(world_dir: &Path, state: &WorldState, baseline: Tick) -> Option<String> {
    let log = CommandLog::new(world_dir);
    if log.exists() {
        return None;
    }
    let last = state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str().starts_with("command."))
        .map(|event| event.tick())
        .max()?;
    if last <= baseline {
        return None;
    }
    Some(format!(
        "this world has player commands up to tick {} but {} is missing, so the command history cannot be replayed (OPEN-48)",
        last.get(),
        log.path().display()
    ))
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

/// 文明法的投影（R47）：只读，把七个字段原样交给 CLI / UI。
fn civil_law_wire(law: &world_sim::rules::CivilLaw) -> Value {
    json!({
        "adult_from_years": law.adult_from_years,
        "spouse_max_age_gap": law.spouse_max_age_gap,
        "max_marriages_per_day": law.max_marriages_per_day,
        "marry_to_years_male": law.marry_to_years_male,
        "marry_to_years_female": law.marry_to_years_female,
        "inheritance_tax_bp": law.inheritance_tax_bp.get(),
        "inheritance_rule": law.inheritance_rule.name(),
        "inheritance_rule_code": law.inheritance_rule.code(),
    })
}

/// 生态的投影（R49）：名册规模 + 已登记的三龄级/演替数量 + 演替下限。
///
/// 完整的物种行在 `world_overview`/Studio 的 `EcologyView` 里；这里是 `info` 的标量摘要，
/// 只回答「这一年的通路有没有把 R49 的两个新表写起来」。
fn ecology_wire(state: &WorldState) -> Value {
    let mut by_trophic: Vec<(u8, Value)> = Vec::new();
    for record in &state.ecology.species {
        let biomass = state
            .ecology
            .biomass
            .get(&record.id)
            .copied()
            .unwrap_or(world_domain::Grams::ZERO);
        match by_trophic
            .iter_mut()
            .find(|(code, _)| *code == record.trophic_code)
        {
            Some((_, row)) => {
                let species = row["species"].as_u64().unwrap_or(0).saturating_add(1);
                let grams = row["biomass_g"].as_i64().unwrap_or(0) + biomass.get();
                *row = json!({ "trophic_code": record.trophic_code, "species": species, "biomass_g": grams });
            }
            None => by_trophic.push((
                record.trophic_code,
                json!({
                    "trophic_code": record.trophic_code,
                    "species": 1,
                    "biomass_g": biomass.get(),
                }),
            )),
        }
    }
    by_trophic.sort_by_key(|(code, _)| *code);
    let lowest_maturity = state
        .ecology
        .succession
        .values()
        .map(|record| record.maturity_bp)
        .min();
    json!({
        "species_count": state.ecology.species_count,
        "roster": state.ecology.species.len(),
        "biomass_total_g": state
            .ecology
            .biomass
            .values()
            .fold(0_i64, |acc, value| acc.saturating_add(value.get())),
        "biomass_by_trophic": by_trophic.into_iter().map(|(_, row)| row).collect::<Vec<_>>(),
        "cohorts_registered": state.ecology.cohorts.len(),
        "succession_registered": state.ecology.succession.len(),
        "lowest_maturity_bp": lowest_maturity,
    })
}

/// 土壤的投影（R48）：每个区域一条，质地与地力都是气候的纯函数。
fn soil_wire(state: &WorldState) -> Value {
    let mut rows: Vec<(String, Value)> = state
        .physical
        .regions
        .values()
        .map(|region| {
            let code = region.climate_code;
            let profile = world_sim::soil::profile_for_climate(code);
            let slope_bp = world_sim::terrain::region_slope_bp(region);
            let slope_bp_i32 = i32::try_from(slope_bp).unwrap_or(i32::MAX);
            let topsoil_mm_x100 = state.soil.depth_of(region.id);
            let arable_improved_bp =
                world_sim::systems::soil_system::region_arable_improved_bp(state, region.id);
            let support_practice_bp =
                world_sim::systems::soil_system::region_arable_support_practice_bp(
                    state,
                    region.id,
                    slope_bp_i32,
                );
            let arable_contour_area_bp =
                world_sim::systems::soil_system::region_arable_contour_area_bp(state, region.id);
            let row = json!({
                "region": region.name,
                "climate_code": code,
                "texture": profile.map(|p| p.texture.name()).unwrap_or("unknown"),
                "annual_precip_mm": profile.map(|p| p.annual_precip_mm).unwrap_or(0),
                "erodibility_k_x1e4": profile.map(|p| p.erodibility_k_x1e4).unwrap_or(0),
                "fertility_bp": profile.map(|p| p.fertility_bp).unwrap_or(0),
                "slope_bp": slope_bp,
                "ls_bp": world_sim::soil::slope_length_factor_bp(slope_bp_i32),
                "arable_improved_bp": arable_improved_bp,
                "arable_practice_bp": support_practice_bp,
                "arable_contour_area_bp": arable_contour_area_bp,
                "support_practice_bp": support_practice_bp,
                "erosion_t_per_ha_x100": profile
                    .map(|p| {
                        world_sim::soil::annual_loss_t_per_ha_x100_with_slope_and_practice(
                            p,
                            world_sim::soil::ARABLE_COVER_BP,
                            slope_bp_i32,
                            support_practice_bp,
                        )
                    })
                    .unwrap_or(0),
                "topsoil_mm_x100": topsoil_mm_x100,
                "topsoil_loss_t_per_ha_x100": state.soil.cumulative_loss_t_per_ha_x100(region.id),
                "topsoil_depth_factor_bp": state.soil.depth_factor_bp(region.id),
                "farming_soil_bp": world_sim::soil::farming_soil_bp_with_slope_depth_and_practice(
                    code,
                    slope_bp_i32,
                    topsoil_mm_x100,
                    support_practice_bp,
                ),
            });
            (region.name.clone(), row)
        })
        .collect();
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    Value::Array(rows.into_iter().map(|(_, row)| row).collect())
}

/// 地形的投影（R76）：每个区域一条，高程/坡度都是气候码与离海档位的纯函数。
fn terrain_wire(state: &WorldState) -> Value {
    let mut rows: Vec<(String, Value)> = state
        .physical
        .regions
        .values()
        .map(|region| {
            let profile = world_sim::terrain::profile_for_climate(region.climate_code);
            let row = json!({
                "region": region.name,
                "climate_code": region.climate_code,
                "x": region.x,
                "y": region.y,
                "band": world_sim::terrain::band_name(region.y),
                "elevation_m": world_sim::terrain::region_elevation_m(region),
                "slope_bp": world_sim::terrain::region_slope_bp(region),
                "relief_m": profile.map(|p| p.relief_m).unwrap_or(0),
                "reference_city": profile.map(|p| p.city).unwrap_or("unknown"),
                "dataset": profile.map(|p| p.dataset).unwrap_or("unknown"),
            });
            (region.name.clone(), row)
        })
        .collect();
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    Value::Array(rows.into_iter().map(|(_, row)| row).collect())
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

/// `worldctl access` —— 管理 `<world>/access/users.json`（R67）。
///
/// `init` 只建空文件；`add` 在已有用户时要求调用方先以某个 operator 认证，避免
/// 任何本地进程都能往一个已启用的世界里塞新用户；`list` 只读，不需要认证。
fn access_command(
    world_dir: &Path,
    action: &str,
    name: Option<&str>,
    role: Option<&str>,
    token: Option<&str>,
) -> Result<Exit, ToolError> {
    match action {
        "init" => {
            if !access::users_path(world_dir).exists() {
                ensure_access_process_operator()?;
            }
            let path = access::init_users(world_dir)
                .map_err(|error| ToolError::usage(format!("access init: {error}")))?;
            let users = access::list_users(world_dir)
                .map_err(|error| ToolError::usage(format!("access init: {error}")))?;
            emit(&json!({
                "kind": "access",
                "action": "init",
                "path": path.display().to_string().replace('\\', "/"),
                "user_count": users.len(),
                "users": users,
            }))?;
            Ok(Exit::Success)
        }
        "add" => {
            ensure_access_admin(world_dir)?;
            let name = name.ok_or_else(|| ToolError::usage("access add needs --name"))?;
            let role = role.ok_or_else(|| ToolError::usage("access add needs --role"))?;
            let token = token.ok_or_else(|| ToolError::usage("access add needs --token"))?;
            let role = access::Role::parse(role).ok_or_else(|| {
                ToolError::usage(format!(
                    "access --role must be observer or operator; got {role:?}"
                ))
            })?;
            let digest = access::add_user(world_dir, name, role, token)
                .map_err(|error| ToolError::usage(format!("access add: {error}")))?;
            let users = access::list_users(world_dir)
                .map_err(|error| ToolError::usage(format!("access add: {error}")))?;
            emit(&json!({
                "kind": "access",
                "action": "add",
                "name": name,
                "role": role.as_str(),
                "token_blake3": digest,
                "user_count": users.len(),
                "users": users,
            }))?;
            Ok(Exit::Success)
        }
        "list" => {
            let users = access::list_users(world_dir)
                .map_err(|error| ToolError::usage(format!("access list: {error}")))?;
            emit(&json!({
                "kind": "access",
                "action": "list",
                "users_exist": access::users_path(world_dir).exists(),
                "user_count": users.len(),
                "users": users,
            }))?;
            Ok(Exit::Success)
        }
        other => Err(ToolError::usage(format!(
            "unknown access action {other:?}; expected init, add or list"
        ))),
    }
}

fn ensure_access_process_operator() -> Result<(), ToolError> {
    let role = access::current_role();
    if role.can_write() {
        Ok(())
    } else {
        Err(api_error(
            "an observer may not initialise the access directory",
            &access::denied(role, "initialise the access directory", "worldctl.access"),
        ))
    }
}

/// 已启用的用户目录只允许已认证的 operator 继续添加用户；空目录用进程级角色引导。
fn ensure_access_admin(world_dir: &Path) -> Result<(), ToolError> {
    let users = access::list_users(world_dir)
        .map_err(|error| ToolError::usage(format!("access: {error}")))?;
    if users.is_empty() {
        return ensure_access_process_operator();
    }
    let identity = access::resolve_identity(world_dir, "worldctl.access")
        .map_err(|error| api_error("could not authenticate the access administrator", &error))?;
    if !identity.can_write() {
        return Err(api_error(
            "only an operator may add users",
            &access::denied_identity(&identity, "add an access user", "worldctl.access"),
        ));
    }
    Ok(())
}

/// Maps an [`ApiError`] onto the §5.4 exit-code split.
fn api_error(context: &str, error: &app_api::error::ApiError) -> ToolError {
    if error.code.as_str() == "INVALID_ARGUMENT" {
        ToolError::usage(format!("{context}: {error}"))
    } else {
        ToolError::contradiction(format!("{context}: {error}"))
    }
}

/// 解析世界身份并确认它可写；`worldctl tick/save/command` 在打开世界之前调用。
///
/// 用户目录不存在时沿用 R63 的进程级角色；存在时缺 token、错 token、坏文件都拒绝。
fn ensure_world_write(world_dir: &Path, action: &str) -> Result<access::Identity, ToolError> {
    let identity = world_identity(world_dir)?;
    if !identity.can_write() {
        return Err(api_error(
            "this caller may not write this world",
            &access::denied_identity(&identity, action, "worldctl.access"),
        ));
    }
    Ok(identity)
}

/// 只解析身份，不检查写权限；`command` 用它把 observer 的尝试也写进审计。
fn world_identity(world_dir: &Path) -> Result<access::Identity, ToolError> {
    access::resolve_identity(world_dir, "worldctl.access")
        .map_err(|error| api_error("could not authenticate the caller for this world", &error))
}

/// 内容包的格式、能力与规则集编译（R50）。
///
/// 三个动作都不碰世界：`inspect` 读一个目录报格式与编译结果，`rules` 是它的严格版本，
/// `migrate` 把旧格式包写到 `--out`。改的只有内容包目录里的 `manifest.json`。
fn content(action: &str, pack_dir: &Path, out_dir: Option<&Path>) -> Result<Exit, ToolError> {
    match action {
        "inspect" => content_inspect(pack_dir),
        "rules" => content_rules(pack_dir),
        "migrate" => {
            let out_dir = out_dir
                .ok_or_else(|| ToolError::usage("content --action migrate needs --out <dir>"))?;
            content_migrate(pack_dir, out_dir)
        }
        other => Err(ToolError::usage(format!(
            "unknown content action {other:?}; expected inspect, migrate or rules"
        ))),
    }
}

/// 读一个内容包目录的条目表，I/O 与路径问题都算「命令跑不起来」。
fn content_entries(pack_dir: &Path) -> Result<Vec<(String, Vec<u8>)>, ToolError> {
    app_api::content::read_pack_dir(pack_dir).map_err(|message| {
        ToolError::usage(format!(
            "content: {} 不是一个可读的内容包：{message}",
            pack_dir.display()
        ))
    })
}

/// 路径在 wire 上一律用正斜杠：同一份输出在 Windows 与 Linux 上逐字节相同。
fn pack_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// `inspect`：格式版本、能力、是否要迁移、数据集版本，加上宽松编译的结果。
fn content_inspect(pack_dir: &Path) -> Result<Exit, ToolError> {
    let entries = content_entries(pack_dir)?;
    let table = app_api::content::summarise_pack_format(&entries);
    let compilation = app_api::content::compile_pack(pack_dir).map_err(|error| {
        ToolError::usage(format!(
            "content: 编译 {} 的规则失败：{}（{}）",
            pack_path(pack_dir),
            error.name(),
            compile_detail(&error)
        ))
    })?;

    // 层序就是编译顺序：包自己的 rules 段在前，每套预设按文档顺序叠上去。
    let mut layers: Vec<String> = vec!["pack".to_owned()];
    layers.extend(compilation.ruleset_ids.iter().cloned());

    // 「声明了规则」与「被授予 rules 能力」是两件事，这里把结论一并报出来。
    let writes_rules = !compilation.ruleset_ids.is_empty()
        || compilation
            .compiled
            .origins
            .iter()
            .any(|origin| origin.origin == app_api::content::RuleOrigin::PackRules);
    let capability_ok = app_api::content::read_format(&entries)
        .ok()
        .map(|declaration| {
            app_api::content::check_rules_capability(
                &declaration,
                writes_rules,
                compilation.ruleset_ids.len(),
            )
            .is_ok()
        });

    let mut out = json!({
        "kind": "content",
        "action": "inspect",
        "pack_dir": pack_path(pack_dir),
        "entries": entries.len(),
        "content_hash": app_api::content::content_hash_of(&entries),
        "layers": layers,
        "ruleset_ids": compilation.ruleset_ids,
        "overridden_fields": overridden_wire(&compilation.compiled),
        "rules_digest": compilation.compiled.digest,
        "writes_rules": writes_rules,
        "capability_ok": capability_ok,
    });
    // `summarise` 的键是稳定的借用字符串，直接并进顶层，缺项以它自己的 `format_error` 出现。
    if let Some(object) = out.as_object_mut() {
        for (key, value) in table {
            object.insert(key.to_owned(), Value::String(value));
        }
    }
    emit(&out)?;
    Ok(Exit::Success)
}

/// `rules`：同一份编译的严格版本，两层对同一字段写了不同值就失败。
fn content_rules(pack_dir: &Path) -> Result<Exit, ToolError> {
    let entries = content_entries(pack_dir)?;
    let table = app_api::content::summarise_pack_format(&entries);
    let compilation = app_api::content::compile_pack_strict(pack_dir).map_err(|error| {
        // 冲突是「命令跑完了、结果与预期矛盾」；包读不出来才是参数/IO 问题。
        if let app_api::content::CompilePackError::Conflict(_) = error {
            ToolError::contradiction(format!(
                "content: {} 的规则层有冲突：{}",
                pack_path(pack_dir),
                compile_detail(&error)
            ))
        } else {
            ToolError::usage(format!(
                "content: 编译 {} 的规则失败：{}（{}）",
                pack_path(pack_dir),
                error.name(),
                compile_detail(&error)
            ))
        }
    })?;

    let mut out = json!({
        "kind": "content",
        "action": "rules",
        "pack_dir": pack_path(pack_dir),
        "status": "ok",
        "ruleset_ids": compilation.ruleset_ids,
        "overridden_fields": overridden_wire(&compilation.compiled),
        "rules_digest": compilation.compiled.digest,
    });
    if let Some(object) = out.as_object_mut() {
        for (key, value) in table {
            object.insert(key.to_owned(), Value::String(value));
        }
    }
    emit(&out)?;
    Ok(Exit::Success)
}

/// `migrate`：把旧格式包迁到当前格式，写进 `--out`。
///
/// 不覆盖已有目录：`--out` 存在且非空时直接拒绝。已是最新格式时仍写一份逐字节相同的
/// 副本，`steps` 为空——这样调用方不必自己判断「要不要写」。
fn content_migrate(pack_dir: &Path, out_dir: &Path) -> Result<Exit, ToolError> {
    let entries = content_entries(pack_dir)?;
    if out_dir.exists() {
        let empty = std::fs::read_dir(out_dir)
            .map_err(|error| ToolError::io(format!("读 {} 失败", pack_path(out_dir)), &error))?
            .next()
            .is_none();
        if !empty {
            return Err(ToolError::usage(format!(
                "content: --out {} 已存在且非空，不覆盖",
                pack_path(out_dir)
            )));
        }
    }

    let report = app_api::content::migrate_entries(&entries).map_err(|error| {
        ToolError::contradiction(format!(
            "content: {} 迁移失败：{}（{}）",
            pack_path(pack_dir),
            error.name(),
            error
        ))
    })?;
    if !out_dir.exists() {
        std::fs::create_dir_all(out_dir)
            .map_err(|error| ToolError::io(format!("建 {} 失败", pack_path(out_dir)), &error))?;
    }
    app_api::content::write_pack_dir(out_dir, &report.entries).map_err(|message| {
        ToolError::io(
            format!("写 {} 失败", pack_path(out_dir)),
            &std::io::Error::other(message),
        )
    })?;

    let out = json!({
        "kind": "content",
        "action": "migrate",
        "pack_dir": pack_path(pack_dir),
        "out_dir": pack_path(out_dir),
        "from": report.from,
        "to": report.to,
        "steps": report.steps,
        "entries": report.entries.len(),
        // 迁移只改 manifest 的字节，内容身份不变；打出来让调用方自己核对。
        "content_hash": app_api::content::content_hash_of(&report.entries),
    });
    emit(&out)?;
    Ok(Exit::Success)
}

/// 编译结果里被真正写过的字段，按字段名升序。
fn overridden_wire(compiled: &app_api::content::CompiledRules) -> Value {
    Value::Array(
        compiled
            .overridden()
            .into_iter()
            .map(|field| {
                json!({
                    "field": field.field,
                    "origin": field.origin.name(),
                })
            })
            .collect(),
    )
}

/// 把编译错误写成一句人能读的细节；报告里要能看出是哪两层、哪两个值。
fn compile_detail(error: &app_api::content::CompilePackError) -> String {
    match error {
        app_api::content::CompilePackError::Unreadable(message) => message.clone(),
        app_api::content::CompilePackError::Conflict(app_api::content::RuleCompileError::Empty) => {
            "一层都没有".to_owned()
        }
        app_api::content::CompilePackError::Conflict(
            app_api::content::RuleCompileError::Conflicting {
                field,
                first,
                first_value,
                second,
                second_value,
            },
        ) => format!(
            "{field} 被 {} 写成 {first_value}，又被 {} 写成 {second_value}",
            first.name(),
            second.name()
        ),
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
