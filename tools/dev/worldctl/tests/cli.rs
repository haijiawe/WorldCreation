//! End-to-end tests for the six subcommands, through the real binary.
//!
//! These are the tests that make the §5.4 promises checkable rather than aspirational:
//! stdout is a JSON channel with nothing else in it, diagnostics land on stderr, the three
//! exit codes mean what the contract says, `query` really runs `app_api::projection_query`
//! against the live state, and `replay` really re-simulates history rather than echoing a
//! save back.

use world_domain::{
    BasisPoints, CommandEnvelope, CommandId, KindId, Payload, Revision, Source, Tick, WorldId,
};
use world_sim::state::WorldState;
use world_store::{Codec, CommandLog, SaveMeta, SaveSink, SqliteSaveSink};

mod support;

use support::{Sandbox, worldctl};

/// Creates a world in the sandbox and returns it.
fn new_world(sandbox: &Sandbox, seed: &str, archetype: &str) -> support::Run {
    worldctl(&[
        "new",
        "--world-dir",
        &sandbox.world_arg(),
        "--seed",
        seed,
        "--archetype",
        archetype,
    ])
}

#[test]
fn the_whole_lifecycle_runs_and_agrees_with_itself() {
    let sandbox = Sandbox::new("lifecycle");
    let world = sandbox.world_arg();

    // --- new -----------------------------------------------------------------
    let run = new_world(&sandbox, "1", "realistic_earth");
    assert_eq!(run.code, 0, "new failed: {}", run.stderr);
    let created = run.single();
    assert_eq!(created["kind"], "new");
    assert_eq!(created["tick"], "0");
    assert_eq!(created["generation"], "1");
    let world_id = created["world_id"].as_str().expect("world id").to_owned();
    assert_eq!(
        world_id.len(),
        32,
        "a world id is 32 lowercase hex characters"
    );
    assert_eq!(created["state_hash"].as_str().map(str::len), Some(64));

    // --- info ----------------------------------------------------------------
    let run = worldctl(&["info", "--world-dir", &world]);
    assert_eq!(run.code, 0, "info failed: {}", run.stderr);
    let info = run.single();
    assert_eq!(info["kind"], "info");
    assert_eq!(info["world_id"], world_id.as_str());
    assert_eq!(info["tick"], "0");
    assert_eq!(info["revision"], "0");
    assert_eq!(info["state_hash"], created["state_hash"].as_str().unwrap());
    assert_eq!(info["alive_count"], info["being_count"]);
    assert_eq!(info["latest_save"]["generation"], "1");

    // --- tick ----------------------------------------------------------------
    let run = worldctl(&["tick", "--world-dir", &world, "--ticks", "100"]);
    assert_eq!(run.code, 0, "tick failed: {}", run.stderr);
    let lines = run.lines();
    assert_eq!(lines.len(), 101, "100 tick lines plus one summary line");
    for (index, line) in lines.iter().take(100).enumerate() {
        assert_eq!(line["kind"], "tick");
        assert_eq!(line["tick"], (index + 1).to_string());
    }
    let summary = &lines[100];
    assert_eq!(summary["kind"], "tick_summary");
    assert_eq!(summary["from_tick"], "0");
    assert_eq!(summary["to_tick"], "100");
    assert_eq!(summary["ticks_applied"], 100);
    assert_eq!(summary["generation"], "2");
    let after_tick_hash = summary["state_hash"]
        .as_str()
        .expect("state hash")
        .to_owned();

    // --- save ----------------------------------------------------------------
    let run = worldctl(&["save", "--world-dir", &world]);
    assert_eq!(run.code, 0, "save failed: {}", run.stderr);
    let saved = run.single();
    assert_eq!(saved["kind"], "save");
    assert_eq!(saved["tick"], "100");
    assert_eq!(saved["state_hash"], after_tick_hash.as_str());
    assert_eq!(saved["latest_save"]["generation"], "3");

    // --- info again ----------------------------------------------------------
    let run = worldctl(&["info", "--world-dir", &world]);
    assert_eq!(run.code, 0, "info failed: {}", run.stderr);
    let info = run.single();
    assert_eq!(info["tick"], "100");
    assert_eq!(info["latest_save"]["generation"], "3");
    assert_eq!(info["state_hash"], after_tick_hash.as_str());

    // --- replay --------------------------------------------------------------
    let run = worldctl(&["replay", "--world-dir", &world, "--to", "100"]);
    assert_eq!(run.code, 0, "replay failed: {}", run.stderr);
    let replay = run.single();
    assert_eq!(replay["kind"], "replay");
    assert_eq!(replay["baseline_tick"], "0");
    assert_eq!(replay["target_tick"], "100");
    assert_eq!(
        replay["ticks_compared"], 100,
        "replay must actually re-simulate"
    );
    assert_eq!(replay["first_divergence"], serde_json::Value::Null);
    assert_eq!(replay["state_hash"], after_tick_hash.as_str());
    let verified = replay["saves_verified"].as_array().expect("verified saves");
    assert_eq!(verified.len(), 1, "the save at tick 100 is cross-checked");
    assert_eq!(verified[0]["tick"], "100");

    // --- query: world_overview ----------------------------------------------
    let run = worldctl(&["query", "--world-dir", &world, "--view", "world_overview"]);
    assert_eq!(run.code, 0, "query failed: {}", run.stderr);
    let page = run.single();
    assert_eq!(page["world_id"], world_id.as_str());
    assert_eq!(page["view"], "world_overview");
    assert_eq!(page["revision"], "100");
    assert_eq!(page["reset"], false);
    assert_eq!(page["next_cursor"], serde_json::Value::Null);
    assert_eq!(page["projection_hash"], serde_json::Value::Null);
    let rows = page["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "world_overview is a one-row view");
    assert_eq!(
        rows[0]["tick"], "100",
        "u64 fields cross the wire as decimal strings"
    );
    assert_eq!(rows[0]["revision"], "100");
    assert_eq!(rows[0]["world_id"], world_id.as_str());

    // --- query: being_list --limit 5 ----------------------------------------
    let run = worldctl(&[
        "query",
        "--world-dir",
        &world,
        "--view",
        "being_list",
        "--limit",
        "5",
    ]);
    assert_eq!(run.code, 0, "query failed: {}", run.stderr);
    let page = run.single();
    assert_eq!(page["view"], "being_list");
    let rows = page["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 5, "--limit 5 must return five rows");
    let first = &rows[0];
    let being_id = first["being_id"].as_str().expect("being id");
    assert_eq!(being_id.len(), 26, "entity ids are 26-character base32");
    assert!(
        first["hunger_bp"].is_i64() || first["hunger_bp"].is_number(),
        "i32 fields stay numbers on the wire"
    );
    assert!(first["location_id"].is_string());
    // The order is documented as `being_id` ascending, so five sorted ids.
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row["being_id"].as_str().expect("being id"))
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "being_list is ordered by being_id ascending");

    // A second page continues where the first stopped, at the same revision.
    let cursor = page["next_cursor"]
        .as_str()
        .expect("more beings exist, so a cursor must be offered")
        .to_owned();
    let run = worldctl(&[
        "query",
        "--world-dir",
        &world,
        "--view",
        "being_list",
        "--limit",
        "5",
        "--cursor",
        &cursor,
    ]);
    assert_eq!(run.code, 0, "cursor page failed: {}", run.stderr);
    let next = run.single();
    let next_rows = next["rows"].as_array().expect("rows");
    assert!(!next_rows.is_empty());
    assert_eq!(
        next["revision"], "100",
        "a cursor continues at the same revision"
    );
    assert_ne!(
        next_rows[0]["being_id"].as_str(),
        Some(ids[0]),
        "the second page must not repeat the first page's rows"
    );
}

#[test]
fn info_reports_the_contract_fields_for_a_fresh_world() {
    let sandbox = Sandbox::new("fresh-info");
    assert_eq!(new_world(&sandbox, "7", "high_fantasy").code, 0);
    let run = worldctl(&["info", "--world-dir", &sandbox.world_arg()]);
    assert_eq!(run.code, 0, "info failed: {}", run.stderr);
    let info = run.single();
    // Contract §5.4 rule 3: world_id, tick, revision, state_hash, alive_count.
    for field in ["world_id", "tick", "revision", "state_hash", "alive_count"] {
        assert!(!info[field].is_null(), "info must report {field}");
    }
    assert_eq!(info["tick"], "0");
    assert_eq!(info["revision"], "0");
    assert!(info["being_count"].as_u64().unwrap_or(0) > 0);
    assert!(info["city_count"].as_u64().unwrap_or(0) > 0);
    assert!(info["location_count"].as_u64().unwrap_or(0) > 0);
    assert_eq!(info["calendar"]["year"], 1);
}

#[test]
fn the_same_seed_and_archetype_produce_the_same_world() {
    // Contract §5.4 rule 2: same inputs, same world.
    let first = Sandbox::new("same-a");
    let second = Sandbox::new("same-b");
    let left = new_world(&first, "42", "ocean_world").single();
    let right = new_world(&second, "42", "ocean_world").single();
    assert_eq!(left["world_id"], right["world_id"]);
    assert_eq!(left["state_hash"], right["state_hash"]);
    assert_eq!(left["output_blake3"], right["output_blake3"]);

    // A different seed must not collide.
    let other = Sandbox::new("same-c");
    let different = new_world(&other, "43", "ocean_world").single();
    assert_ne!(left["state_hash"], different["state_hash"]);
    assert_ne!(left["world_id"], different["world_id"]);
}

#[test]
fn a_tampered_save_is_reported_as_a_replay_divergence() {
    // The strongest check in this file: a save whose *bytes* disagree with what the kernel
    // reproduces must be caught with both hashes and exit code 1. The tampering happens in
    // the save index, exactly where a silent drift would appear in the field.
    let sandbox = Sandbox::new("divergence");
    let world = sandbox.world_arg();
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    let run = worldctl(&["tick", "--world-dir", &world, "--ticks", "5"]);
    assert_eq!(run.code, 0, "tick failed: {}", run.stderr);

    let dir = worldctl::manifest::WorldDir::new(sandbox.world());
    let manifest = worldctl::manifest::Manifest::load(&dir).expect("manifest");
    let world_id = WorldId::from_hex(&manifest.world_id).expect("world id");
    let mut sink = SqliteSaveSink::open(&dir.index_path(), &dir.snapshot_root()).expect("sink");

    let honest = sink
        .latest_save(world_id)
        .expect("index read")
        .expect("a save");
    let bytes = sink.read_snapshot(&honest).expect("snapshot bytes");
    let mut state: WorldState = Codec::Postcard.deserialize(&bytes).expect("decode state");
    let being_id = *state
        .society
        .beings
        .keys()
        .next()
        .expect("the fixture world has beings");
    let being = state.society.beings.get_mut(&being_id).expect("being");
    being.hunger = BasisPoints::new(being.hunger.get().saturating_add(1));

    let payload = Codec::Postcard
        .serialize(&state)
        .expect("encode tampered state");
    let reference = sink
        .write_snapshot(world_id, honest.tick, honest.revision, &payload)
        .expect("write tampered snapshot");
    let tampered = SaveMeta {
        world_id,
        tick: honest.tick,
        revision: honest.revision,
        snapshot: reference,
        generation: honest.generation + 1,
    };
    sink.commit_pointer(&tampered)
        .expect("commit tampered pointer");

    let run = worldctl(&["replay", "--world-dir", &world, "--to", "5"]);
    assert_eq!(
        run.code, 1,
        "a diverged replay must exit 1 (stdout {:?}, stderr {:?})",
        run.stdout, run.stderr
    );
    let report = run.single();
    assert_eq!(report["kind"], "replay_divergence");
    assert_eq!(report["tick"], "5", "the first diverging tick is reported");
    let expected = report["expected_state_hash"]
        .as_str()
        .expect("expected hash");
    let actual = report["actual_state_hash"].as_str().expect("actual hash");
    assert_eq!(expected.len(), 64);
    assert_eq!(actual.len(), 64);
    assert_ne!(
        expected, actual,
        "both sides of the disagreement are printed"
    );
    // Direction, the same one `world_sim::session::SessionError::ReplayDiverged` uses:
    // `expected` is what the recorded history claims, `actual` is what re-simulation
    // produced. A tampered save therefore shows the tampered digest as `expected` (the
    // index's claim) and the honest digest as `actual` (the kernel's answer).
    assert_eq!(
        expected,
        worldctl::wire::hex32(&tampered.snapshot.payload_hash),
        "the expected hash is the claim recorded in the save index"
    );
    assert_eq!(
        actual,
        worldctl::wire::hex32(&honest.snapshot.payload_hash),
        "the actual hash is what re-simulation produced"
    );
}

/// R5a：`explain` 走真实入口。三件事必须成立：参数包一致时输出一条带缺环的链；
/// 参数包被改动一个字节则**拒绝**并退出 1；目标不存在是用法错误（退出码 2）。
#[test]
fn explain_reports_a_chain_and_refuses_a_different_parameter_pack() {
    let sandbox = Sandbox::new("explain");
    let world = sandbox.world_arg();
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    let run = worldctl(&["tick", "--world-dir", &world, "--ticks", "1"]);
    assert_eq!(run.code, 0, "tick failed: {}", run.stderr);

    // 1. 正常路径：链上有事实，且**缺环显式报缺**。
    let run = worldctl(&["explain", "--world-dir", &world, "--tick", "0"]);
    assert_eq!(run.code, 0, "explain failed: {}", run.stderr);
    let line = run.single();
    assert_eq!(line["kind"], "explain");
    assert_eq!(
        line["parameter_pack"]["calibration_digest"],
        line["parameter_pack"]["calibration_digest_current"],
        "参数包一致时两个摘要必须相同"
    );
    assert_eq!(
        line["withdrawal_cap"]["decision"], "OPEN-34",
        "取水上限是未决项，不许给数值"
    );
    let chain = line["chain"].as_array().expect("chain");
    assert!(!chain.is_empty(), "链不能是空的：{line}");
    assert!(
        chain.iter().any(|ring| ring["link"] == "missing"),
        "tick 0 的第一条事实没有因果边，必须显式报缺：{line}"
    );

    // 2. 目标不存在：用法错误，退出 2。
    let run = worldctl(&["explain", "--world-dir", &world, "--event", "evt_404"]);
    assert_eq!(run.code, 2, "找不到目标必须是用法错误：{}", run.stderr);

    // 3. 参数包不符：把状态里记的摘要改一位再存回去，explain 必须拒绝且退出 1。
    let dir = worldctl::manifest::WorldDir::new(sandbox.world());
    let manifest = worldctl::manifest::Manifest::load(&dir).expect("manifest");
    let world_id = WorldId::from_hex(&manifest.world_id).expect("world id");
    let mut sink = SqliteSaveSink::open(&dir.index_path(), &dir.snapshot_root()).expect("sink");
    let honest = sink
        .latest_save(world_id)
        .expect("index read")
        .expect("a save");
    let bytes = sink.read_snapshot(&honest).expect("snapshot bytes");
    let mut state: WorldState = Codec::Postcard.deserialize(&bytes).expect("decode state");
    state.meta.calibration_digest[0] ^= 0xFF;
    let payload = Codec::Postcard
        .serialize(&state)
        .expect("encode the repacked state");
    let reference = sink
        .write_snapshot(world_id, honest.tick, honest.revision, &payload)
        .expect("write the repacked snapshot");
    let repacked = SaveMeta {
        world_id,
        tick: honest.tick,
        revision: honest.revision,
        snapshot: reference,
        generation: honest.generation + 1,
    };
    sink.commit_pointer(&repacked)
        .expect("commit the repacked pointer");

    let run = worldctl(&["explain", "--world-dir", &world, "--tick", "0"]);
    assert_eq!(
        run.code, 1,
        "参数包不符必须退出 1，实际 {}（stdout {:?}, stderr {:?}）",
        run.code, run.stdout, run.stderr
    );
    run.assert_silent_stdout();
    assert!(
        run.stderr.contains("参数包不符"),
        "诊断要说清是参数包不符：{}",
        run.stderr
    );
    // 证据行：verification 里贴的就是这一句真实诊断（`--nocapture` 才显示）。
    println!("EVIDENCE explain_refusal={}", run.stderr.trim());
}

#[test]
fn an_unknown_archetype_is_a_usage_error_that_names_the_legal_set() {
    let sandbox = Sandbox::new("bad-archetype");
    let run = new_world(&sandbox, "1", "realistic_mars");
    assert_eq!(run.code, 2, "an unknown archetype is unusable input");
    run.assert_silent_stdout();
    assert!(
        run.stderr.contains("unknown archetype"),
        "stderr must explain the refusal: {}",
        run.stderr
    );
    for archetype in world_gen::Archetype::ALL {
        assert!(
            run.stderr.contains(archetype.as_str()),
            "the diagnostic must list {}, stderr: {}",
            archetype.as_str(),
            run.stderr
        );
    }
    assert!(
        !sandbox.world().exists(),
        "a refused new must not create a world"
    );
}

#[test]
fn an_unknown_view_is_a_usage_error_that_names_the_legal_set() {
    let sandbox = Sandbox::new("bad-view");
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    let run = worldctl(&[
        "query",
        "--world-dir",
        &sandbox.world_arg(),
        "--view",
        "nope",
    ]);
    assert_eq!(run.code, 2);
    run.assert_silent_stdout();
    for view in ["world_overview", "being_list", "event_feed"] {
        assert!(
            run.stderr.contains(view),
            "stderr must list {view}: {}",
            run.stderr
        );
    }
}

#[test]
fn unusable_arguments_exit_two_and_print_nothing_on_stdout() {
    let sandbox = Sandbox::new("bad-args");
    let world = sandbox.world_arg();

    let cases: Vec<Vec<&str>> = vec![
        vec!["tick", "--world-dir", &world],
        vec!["replay", "--world-dir", &world],
        vec!["new", "--seed", "1", "--archetype", "realistic_earth"],
        vec!["nope"],
        vec!["tick", "--world-dir", &world, "--ticks", "many"],
        vec![
            "new",
            "--world-dir",
            &world,
            "--dir",
            &world,
            "--seed",
            "1",
            "--archetype",
            "realistic_earth",
        ],
    ];
    for args in cases {
        let run = worldctl(&args);
        assert_eq!(
            run.code, 2,
            "{args:?} should be a usage error: {}",
            run.stderr
        );
        run.assert_silent_stdout();
        assert!(
            !run.stderr.trim().is_empty(),
            "{args:?} must explain itself"
        );
    }

    // A zero seed is refused by the generator's own contract (`WorldSeed::MIN` is 1).
    let run = new_world(&sandbox, "0", "realistic_earth");
    assert_eq!(run.code, 2, "seed 0 is refused: {}", run.stderr);
    run.assert_silent_stdout();

    // `--ticks 0` persists nothing, so it is refused rather than silently succeeding.
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    let run = worldctl(&["tick", "--world-dir", &world, "--ticks", "0"]);
    assert_eq!(run.code, 2);
    run.assert_silent_stdout();
}

#[test]
fn a_directory_that_is_not_a_world_is_a_usage_error() {
    let sandbox = Sandbox::new("not-a-world");
    std::fs::create_dir_all(sandbox.root().join("empty")).expect("create");
    let empty = sandbox.root().join("empty").display().to_string();
    let run = worldctl(&["info", "--world-dir", &empty]);
    assert_eq!(run.code, 2);
    run.assert_silent_stdout();
    assert!(
        run.stderr.contains("not a worldctl world"),
        "stderr must say why: {}",
        run.stderr
    );
}

#[test]
fn creating_a_world_twice_is_refused() {
    let sandbox = Sandbox::new("twice");
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    let run = new_world(&sandbox, "1", "realistic_earth");
    assert_eq!(run.code, 2, "an existing world must not be overwritten");
    run.assert_silent_stdout();
    assert!(run.stderr.contains("already"), "{}", run.stderr);
}

#[test]
fn replay_outside_the_retained_history_is_a_usage_error() {
    let sandbox = Sandbox::new("out-of-range");
    let world = sandbox.world_arg();
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    assert_eq!(
        worldctl(&["tick", "--world-dir", &world, "--ticks", "5"]).code,
        0
    );
    let run = worldctl(&["replay", "--world-dir", &world, "--to", "6"]);
    assert_eq!(
        run.code, 2,
        "tick 6 was never simulated, so it cannot be replayed: {}",
        run.stderr
    );
    run.assert_silent_stdout();
    assert!(run.stderr.contains("cannot replay"), "{}", run.stderr);
}

#[test]
fn help_goes_to_stderr_and_succeeds() {
    let run = worldctl(&["--help"]);
    assert_eq!(run.code, 0);
    run.assert_silent_stdout();
    assert!(run.stderr.contains("USAGE"), "{}", run.stderr);
    for subcommand in ["new", "tick", "info", "save", "replay", "query", "explain"] {
        assert!(run.stderr.contains(subcommand), "usage omits {subcommand}");
    }
}

#[test]
fn the_dash_dir_alias_is_accepted() {
    // The frozen contract spells the flag `--dir`; the task brief spells it `--world-dir`.
    let sandbox = Sandbox::new("alias");
    let world = sandbox.world_arg();
    let run = worldctl(&[
        "new",
        "--dir",
        &world,
        "--seed",
        "3",
        "--archetype",
        "ice_world",
    ]);
    assert_eq!(
        run.code, 0,
        "--dir must behave like --world-dir: {}",
        run.stderr
    );
    let run = worldctl(&["info", "--dir", &world]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.single()["world_seed"], "3");
}

#[test]
fn a_tick_past_the_first_day_advances_the_calendar() {
    let sandbox = Sandbox::new("calendar");
    let world = sandbox.world_arg();
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    assert_eq!(
        worldctl(&["tick", "--world-dir", &world, "--ticks", "25"]).code,
        0
    );
    let run = worldctl(&["info", "--world-dir", &world]);
    let info = run.single();
    // 24 ticks per day, so tick 25 is year 1, day 1, hour 1.
    assert_eq!(info["tick"], "25");
    assert_eq!(info["calendar"]["day_of_year"], 1);
    assert_eq!(info["calendar"]["hour"], 1);
    let _ = Tick::ZERO;
}

fn command_envelope(id: &str, tick: u64) -> CommandEnvelope {
    CommandEnvelope::new(
        CommandId::new(id).expect("命令 id"),
        WorldId::from_bytes([7u8; 16]),
        Revision::new(0),
        Tick::new(tick),
        Source::User,
        KindId::new("order_being").expect("命令种类"),
        Payload::new(vec![1, 2, 3]),
    )
}

#[test]
fn info_reports_missing_and_valid_command_log() {
    let sandbox = Sandbox::new("command-log-valid");
    let world = sandbox.world_arg();
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);

    let before = worldctl(&["info", "--world-dir", &world]);
    assert_eq!(before.code, 0, "{}", before.stderr);
    let before = before.single();
    assert_eq!(before["command_log"]["exists"], false);
    assert_eq!(before["command_log"]["status"], "missing");
    assert_eq!(before["command_log"]["records"], 0);
    assert_eq!(before["command_log"]["bytes"], 0);
    assert_eq!(
        before["command_log"]["first_issued_at_tick"],
        serde_json::Value::Null
    );
    assert_eq!(
        before["command_log"]["last_issued_at_tick"],
        serde_json::Value::Null
    );
    let before_hash = before["state_hash"].as_str().expect("hash").to_owned();
    let before_tick = before["tick"].as_str().expect("tick").to_owned();

    let log = CommandLog::new(std::path::Path::new(&world));
    log.append(&[command_envelope("r61-a", 0), command_envelope("r61-b", 2)])
        .expect("写命令日志");

    let after = worldctl(&["info", "--world-dir", &world]);
    assert_eq!(after.code, 0, "{}", after.stderr);
    let after = after.single();
    assert_eq!(after["tick"], before_tick);
    assert_eq!(after["state_hash"], before_hash);
    assert_eq!(after["command_log"]["exists"], true);
    assert_eq!(after["command_log"]["status"], "ok");
    assert_eq!(after["command_log"]["header_ok"], true);
    assert_eq!(after["command_log"]["version"], 1);
    assert_eq!(after["command_log"]["records"], 2);
    assert_eq!(after["command_log"]["unique_command_ids"], 2);
    assert_eq!(after["command_log"]["duplicate_command_id_count"], 0);
    assert_eq!(
        after["command_log"]["duplicate_command_ids"]
            .as_array()
            .expect("duplicates")
            .len(),
        0
    );
    assert_eq!(after["command_log"]["first_issued_at_tick"], "0");
    assert_eq!(after["command_log"]["last_issued_at_tick"], "2");
    assert_eq!(after["command_log"]["unparsed_bytes"], 0);
    assert_eq!(after["command_log"]["error"], serde_json::Value::Null);
}

#[test]
fn info_reports_truncated_and_invalid_logs_without_failing() {
    let sandbox = Sandbox::new("command-log-broken");
    let world = sandbox.world_arg();
    assert_eq!(new_world(&sandbox, "1", "realistic_earth").code, 0);
    let baseline = worldctl(&["info", "--world-dir", &world]).single();
    let baseline_hash = baseline["state_hash"].as_str().expect("hash").to_owned();
    let baseline_tick = baseline["tick"].as_str().expect("tick").to_owned();

    let log = CommandLog::new(std::path::Path::new(&world));
    log.append(&[command_envelope("r61-truncated", 0)])
        .expect("写命令日志");
    let mut bytes = std::fs::read(log.path()).expect("读日志");
    bytes.extend_from_slice(&[0x10, 0x00]);
    std::fs::write(log.path(), bytes).expect("写截断尾巴");

    let truncated = worldctl(&["info", "--world-dir", &world]);
    assert_eq!(truncated.code, 0, "{}", truncated.stderr);
    let truncated = truncated.single();
    assert_eq!(truncated["tick"], baseline_tick);
    assert_eq!(truncated["state_hash"], baseline_hash);
    assert_eq!(truncated["command_log"]["status"], "truncated");
    assert_eq!(truncated["command_log"]["records"], 1);
    assert_eq!(truncated["command_log"]["unparsed_bytes"], 2);
    assert!(
        truncated["command_log"]["error"]
            .as_str()
            .expect("error")
            .contains("记录长度字段被截断")
    );

    std::fs::write(log.path(), b"NOTMAGI\0\x01\x00").expect("写坏魔数");
    let invalid = worldctl(&["info", "--world-dir", &world]);
    assert_eq!(invalid.code, 0, "{}", invalid.stderr);
    let invalid = invalid.single();
    assert_eq!(invalid["tick"], baseline_tick);
    assert_eq!(invalid["state_hash"], baseline_hash);
    assert_eq!(invalid["command_log"]["status"], "invalid");
    assert_eq!(invalid["command_log"]["header_ok"], false);
    assert_eq!(invalid["command_log"]["records"], 0);
    assert!(
        invalid["command_log"]["error"]
            .as_str()
            .expect("error")
            .contains("魔数不匹配")
    );
}
