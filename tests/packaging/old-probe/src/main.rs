//! The historical-build probe, as a checked-in source file.
//!
//! `tests/packaging/version-skew.ps1` copies this into a throwaway Git worktree of an OLD commit
//! and builds it there, so the refusal it reports comes from that commit's own `world-store`
//! rather than from the current tree pretending to be old.
//!
//! Why a separate binary inside the old tree instead of a command in this tree: the question is
//! "what does the old code do", and the only honest way to ask it is to run the old code. The
//! probe has its own `[workspace]` table for the same reason `apps/studio/src-tauri` does — it
//! must not become a member of that commit's frozen workspace.
//!
//! Two modes, and the gate needs both:
//!
//! * `read <file>` — the old build meets a snapshot the current build wrote. Expected: refused,
//!   with the version named.
//! * `write <file>` — the old build writes and reads back its own snapshot. This is the control:
//!   without it, "refused" would also be consistent with a build that can read nothing at all.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: old-probe <read|write> <snapshot.wcsnap>");
        std::process::exit(2);
    }
    let mode = args[0].as_str();
    let path = PathBuf::from(&args[1]);
    println!(
        "probe_supported_schema_versions={:?}",
        world_store::SUPPORTED_SCHEMA_VERSIONS
    );

    match mode {
        "read" => read(&path),
        "write" => write(&path),
        other => {
            eprintln!("unknown mode {other:?}");
            std::process::exit(2);
        }
    }
}

fn read(path: &PathBuf) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("read_failed={error}");
            std::process::exit(3);
        }
    };

    match world_store::decode_header(&bytes) {
        Ok(header) => println!("header_schema_version={:?}", header.schema_version),
        Err(error) => {
            println!("header_failed={error}");
            std::process::exit(3);
        }
    }

    match world_store::read_snapshot(path) {
        Ok(snapshot) => {
            println!("read=ok payload_len={}", snapshot.payload().len());
            println!("VERDICT=accepted");
        }
        Err(error) => {
            println!("read=refused");
            println!("error={error}");
            println!("VERDICT=refused");
        }
    }
}

fn write(path: &PathBuf) {
    let payload = b"old-build-own-schema-payload".to_vec();
    // The version comes from the build under test, never from a literal. Hard-coding `1` made the
    // control leg fail against a build that supports `[5]` — which is exactly what the
    // `same-commit` mutation does — and a control that only passes on one commit is not a control.
    let schema = match world_store::SUPPORTED_SCHEMA_VERSIONS.first() {
        Some(version) => *version,
        None => {
            println!("write=refused error=this build supports no schema version at all");
            println!("VERDICT=write-failed");
            std::process::exit(4);
        }
    };
    match world_store::write_snapshot(path, &payload, schema, world_store::Codec::DEFAULT) {
        Ok(commit) => println!(
            "write=ok schema_version={} bytes={}",
            commit.schema_version, commit.payload_len
        ),
        Err(error) => {
            println!("write=refused error={error}");
            println!("VERDICT=write-failed");
            std::process::exit(4);
        }
    }

    match world_store::read_snapshot(path) {
        Ok(snapshot) => {
            println!("readback=ok payload_len={}", snapshot.payload().len());
            println!("VERDICT=accepted");
        }
        Err(error) => {
            println!("readback=refused error={error}");
            println!("VERDICT=refused");
        }
    }
}
