//! Evidence harness for JOB-0013 slice C (packaging / upgrade / rollback).
//!
//! Every subcommand drives the **real** production code the installed application uses;
//! nothing here is re-implemented and nothing is mocked:
//!
//! * `list-worlds`   → `app_api::SaveIndexCatalog::open` + `app_api::list_worlds`
//!                     (the exact path behind the host's `list_worlds` IPC command);
//! * `export-world`  → `app_api::export_world`, which decodes the committed snapshot and
//!                     is therefore the place `SNAPSHOT_VERSION_UNSUPPORTED` is produced;
//! * `snapshot-info` → `world_store::Snapshot::inspect_header` over a `.wcsnap` file, so a
//!                     hand-patched header is reported by the real deserializer;
//! * `ai-probe`      → `app_api::Workspace::{ai_status,set_ai_enabled}` (§4.7.1 status);
//! * `sidecar-probe` → `model_client::sidecar::{SidecarConfig::discover, SidecarHandle::spawn}`,
//!                     the typed error path for a missing/lame `llama-server` or GGUF.
//!
//! Output contract: exactly one line of JSON on stdout (the gate scripts parse it);
//! diagnostics may go to stderr. Exit codes: 0 = the command's expected state was
//! observed (`"ok": true`), 1 = the production code reported an error (`"ok": false`),
//! 2 = usage error.
//!
//! This crate is its own workspace on purpose — see `Cargo.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Value};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
        return ExitCode::from(2);
    }

    let command = args[0].as_str();
    let flags = match parse_flags(&args[1..]) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("usage error: {message}");
            usage();
            return ExitCode::from(2);
        }
    };

    let result = match command {
        "list-worlds" => list_worlds(&flags),
        "export-world" => export_world(&flags),
        "snapshot-info" => snapshot_info(&flags),
        "ai-probe" => ai_probe(&flags),
        "sidecar-probe" => sidecar_probe(&flags),
        "help" | "--help" | "-h" => {
            usage();
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("usage error: unknown command {other:?}");
            usage();
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(value) => {
            let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
            println!("{value}");
            if ok { ExitCode::SUCCESS } else { ExitCode::from(1) }
        }
        Err(UsageError(message)) => {
            eprintln!("usage error: {message}");
            usage();
            ExitCode::from(2)
        }
    }
}

struct UsageError(String);

/// `--key value` pairs; a `--flag` with no following value becomes the empty string.
fn parse_flags(args: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut flags = BTreeMap::new();
    let mut index = 0;
    while index < args.len() {
        let raw = &args[index];
        let Some(key) = raw.strip_prefix("--") else {
            return Err(format!("unexpected positional argument {raw:?}"));
        };
        let key = key.to_owned();
        match args.get(index + 1) {
            Some(value) if !value.starts_with("--") => {
                flags.insert(key, value.clone());
                index += 2;
            }
            _ => {
                flags.insert(key, String::new());
                index += 1;
            }
        }
    }
    Ok(flags)
}

fn required(flags: &BTreeMap<String, String>, key: &str) -> Result<String, UsageError> {
    match flags.get(key) {
        Some(value) if !value.is_empty() => Ok(value.clone()),
        _ => Err(UsageError(format!("--{key} is required"))),
    }
}

fn optional(flags: &BTreeMap<String, String>, key: &str, fallback: &str) -> String {
    match flags.get(key) {
        Some(value) if !value.is_empty() => value.clone(),
        _ => fallback.to_owned(),
    }
}

fn api_error_json(error: &app_api::ApiError) -> Value {
    json!({
        "ok": false,
        "code": error.code.as_str(),
        "message": error.message,
        "correlation_id": error.correlation_id,
        "error": serde_json::to_value(error).unwrap_or(Value::Null),
    })
}

fn list_worlds(flags: &BTreeMap<String, String>) -> Result<Value, UsageError> {
    let data_dir = PathBuf::from(required(flags, "data-dir")?);
    let correlation_id = optional(flags, "correlation-id", "x3c-list-worlds");

    let catalog = match app_api::SaveIndexCatalog::open(&data_dir, &correlation_id) {
        Ok(catalog) => catalog,
        Err(error) => return Ok(api_error_json(&error)),
    };
    match app_api::list_worlds(&catalog) {
        Ok(worlds) => Ok(json!({
            "ok": true,
            "worlds": serde_json::to_value(&worlds).unwrap_or(Value::Null),
            "count": worlds.len(),
        })),
        Err(error) => Ok(api_error_json(&error)),
    }
}

fn export_world(flags: &BTreeMap<String, String>) -> Result<Value, UsageError> {
    let data_dir = PathBuf::from(required(flags, "data-dir")?);
    let world_id = required(flags, "world-id")?;
    let destination = PathBuf::from(required(flags, "dest")?);
    let app_version = optional(flags, "app-version", "0.0.0-harness");
    let correlation_id = optional(flags, "correlation-id", "x3c-export-world");

    match app_api::export_world(
        &data_dir,
        &destination,
        &world_id,
        &app_version,
        &correlation_id,
    ) {
        Ok(report) => Ok(json!({
            "ok": true,
            "report": serde_json::to_value(&report).unwrap_or(Value::Null),
            "report_debug": format!("{report:?}"),
        })),
        Err(error) => Ok(api_error_json(&error)),
    }
}

fn snapshot_info(flags: &BTreeMap<String, String>) -> Result<Value, UsageError> {
    let path = PathBuf::from(required(flags, "path")?);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return Ok(json!({
                "ok": false,
                "code": "IO",
                "message": format!("cannot read {}: {error}", path.display()),
            }));
        }
    };
    match world_store::Snapshot::inspect_header(&bytes) {
        Ok(header) => Ok(json!({
            "ok": true,
            "schema_version": header.schema_version,
            "format_version": header.format_version,
            "codec": format!("{:?}", header.codec),
            "payload_len": header.payload_len,
            "header_debug": format!("{header:?}"),
            "supported_schema_versions": world_store::SUPPORTED_SCHEMA_VERSIONS,
        })),
        Err(error) => Ok(json!({
            "ok": false,
            "code": "SNAPSHOT_HEADER",
            "message": error.to_string(),
            "error_debug": format!("{error:?}"),
        })),
    }
}

fn ai_probe(_flags: &BTreeMap<String, String>) -> Result<Value, UsageError> {
    let mut workspace = app_api::Workspace::new();
    let before = workspace.ai_status();
    let set_enabled = match workspace.set_ai_enabled(true) {
        Ok(status) => json!({
            "ok": true,
            "status": serde_json::to_value(&status).unwrap_or(Value::Null),
        }),
        Err(error) => json!({
            "ok": false,
            "code": error.code.as_str(),
            "message": error.message,
        }),
    };
    let after = workspace.ai_status();
    Ok(json!({
        "ok": true,
        "status_before": serde_json::to_value(&before).unwrap_or(Value::Null),
        "set_enabled": set_enabled,
        "status_after": serde_json::to_value(&after).unwrap_or(Value::Null),
    }))
}

fn sidecar_variant(error: &model_client::sidecar::SidecarError) -> &'static str {
    use model_client::sidecar::SidecarError;
    #[allow(unreachable_patterns)]
    match error {
        SidecarError::NotFound { .. } => "NotFound",
        SidecarError::Spawn { .. } => "Spawn",
        SidecarError::NotReady { .. } => "NotReady",
        SidecarError::AlreadyStopped => "AlreadyStopped",
        _ => "Unknown",
    }
}

fn sidecar_probe(flags: &BTreeMap<String, String>) -> Result<Value, UsageError> {
    use model_client::sidecar::{SidecarConfig, SidecarHandle};

    let data_dir = PathBuf::from(required(flags, "data-dir")?);
    let env_server = std::env::var(model_client::sidecar::ENV_SERVER_PATH).ok();
    let env_model = std::env::var(model_client::sidecar::ENV_MODEL_PATH).ok();

    // Tier 2 of the documented resolution order: the environment variables. A stale or
    // nonexistent pair must never win, and `discover` must report `None` rather than a
    // config that cannot work.
    let discovered = SidecarConfig::discover(None, None, &data_dir);
    let data_dir_server = data_dir
        .join("models")
        .join("llama-server")
        .join(model_client::sidecar::server_binary_name());
    let data_dir_model = data_dir.join("models").join("model.gguf");

    // Now the failure path, with the exact paths a poisoned environment supplies: the
    // spawn attempt must produce a typed `SidecarError` naming what was missing.
    let server = env_server
        .as_deref()
        .map(Path::new)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| data_dir_server.clone());
    let model = env_model
        .as_deref()
        .map(Path::new)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| data_dir_model.clone());
    let config = SidecarConfig::new(server.clone(), model.clone());
    let log_dir = data_dir.join("logs");
    let spawn = match SidecarHandle::spawn(&config, &log_dir) {
        Ok(mut handle) => {
            // Never leave a real llama-server running behind a probe.
            let stopped = handle.stop().is_ok();
            json!({ "ok": true, "stopped": stopped })
        }
        Err(error) => json!({
            "ok": false,
            "variant": sidecar_variant(&error),
            "message": error.to_string(),
        }),
    };

    Ok(json!({
        "ok": true,
        "env": { "server": env_server, "model": env_model },
        "tiers": {
            "env_server_var": model_client::sidecar::ENV_SERVER_PATH,
            "env_model_var": model_client::sidecar::ENV_MODEL_PATH,
            "data_dir_server": data_dir_server.to_string_lossy(),
            "data_dir_model": data_dir_model.to_string_lossy(),
        },
        "discovered": match &discovered {
            Some(config) => json!({
                "found": true,
                "server_path": config.server_path.to_string_lossy(),
                "model_path": config.model_path.to_string_lossy(),
                "base_url": config.base_url(),
            }),
            None => json!({ "found": false }),
        },
        "spawn": spawn,
    }))
}

fn usage() {
    eprintln!(
        "packaging-harness — JOB-0013 slice C evidence harness (real app-api/model-client/world-store)\n\
         \n\
         commands:\n\
         \x20 list-worlds   --data-dir <path> [--correlation-id <id>]\n\
         \x20 export-world  --data-dir <path> --world-id <32-hex> --dest <path> --app-version <v> [--correlation-id <id>]\n\
         \x20 snapshot-info --path <file.wcsnap>\n\
         \x20 ai-probe\n\
         \x20 sidecar-probe --data-dir <path>\n\
         \n\
         stdout: one JSON line. exit: 0 = ok, 1 = production code reported an error, 2 = usage."
    );
}