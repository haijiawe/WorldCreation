# JOB-0050 — a portable package that keeps its worlds beside itself

Status: completed (this slice). Capability: CAP-116 stays **partial** — see "What this does not
close" at the end.

Starting point: `46d05bd` (the bind of JOB-0049). Rollback point: `46d05bd`.

## Why this slice, and why it is not a packaging detail

CAP-116 has six registered gaps. Three of them cannot be closed on a machine with no signing
certificate, no update server and no CI (signing, auto-update, and — as JOB-0049 recorded — a
genuinely older binary to roll back to). JOB-0049 closed the installer-bytes gap. This closes
the portable-package gap, which is the last one that is genuinely observable here: "unpack and
run" is a claim about **where the product keeps its worlds**, and that can be measured.

The gap was not only missing documentation. `tests/packaging/lib/evidence-common.ps1` has listed
`WORLDCREATION_DATA_DIR` among *"every variable the product reads"* since the clean-machine gate
was written, and that gate strips it so a machine-wide setting cannot leak into a setup that is
supposed to be untouched. The host never read the variable, so stripping it was a no-op and
there was no portable mode at all. The contract existed before the implementation; this job pays
it.

## What the user gets

Unpack the folder anywhere writable, run `studio-host.exe`. The worlds go to `.\data` next to the
executable, and `%APPDATA%\com.worldcreation.studio` is neither created nor written. Delete
`portable.marker` and it behaves like an installed copy again.

## Owned paths

- `apps/studio/src-tauri/src/lib.rs` — only the data-directory resolution and its unit tests.
- `tests/packaging/portable-bundle.ps1` — the gate.
- `justfile` — the `test-portable` recipe and its comment block.
- `tests/packaging/README.md` — one section.
- `jobs/JOB-0050-portable-package/**`, `docs/03`, `docs/05`, `docs/06`, `README.md`.

## Forbidden

- Reordering or extending the precedence. There are exactly three sources and the order is
  environment → marker → Tauri default.
- Changing what `resolve_data_dir` returns when neither override applies: the same Tauri call,
  the same `create_dir_all`, the same `ApiError` message strings.
- A second place that decides a data directory. There is one chokepoint; a second one would let
  `get_app_info` and `list_worlds` disagree about where the worlds are.
- A new `ErrorCode`. The closed set of ten is frozen; a failure to create the directory stays
  `INTERNAL`.
- Touching `identifier` (`com.worldcreation.studio`): the per-user path and the uninstall key
  both come from it.
- Making portable mode depend on "is the install directory writable". A read-only folder must
  fall back to the per-user directory and say so, not silently relocate the data.

## Invariants

1. Precedence is `WORLDCREATION_DATA_DIR` (non-blank) → `portable.marker` beside the executable
   (data in `<exe_dir>\data`) → `app.path().app_data_dir()`.
2. A blank or whitespace-only override is **not** an override; it falls through to the marker.
3. A relative override is resolved against the executable's directory, never the working
   directory: a launcher script that says `data` means the folder it sits in.
4. Every command that touches worlds resolves through `resolve_data_dir`; `get_app_info` and
   `list_worlds` must never report different directories in the same process.
5. In portable mode the per-user directory is not created, not written, and not read.
6. The marker file is named exactly `portable.marker` and the portable data directory exactly
   `data`.
7. The resolution is logged as `studio: data_dir source=<environment|portable|default> path=<dir>`
   so a support log answers "which copy of my worlds is this process using".
8. A mutation run may not leave a mutated executable behind: it is newer than the pristine
   sources, so a freshness check would bless it.

## Frozen

`SchemaVersion` 5; 37 systems; 523 parallel conflicts; `tests/kernel-vectors` 44 vectors and
`tests/world-golden` 234 vectors / 33 worlds unchanged; `app_api::CONTRACT_VERSION`; the ten
`ErrorCode` variants; `identifier`, `productName`, `version`.

## Acceptance

```
cargo test -p studio-host --lib
cargo clippy -p studio-host --lib --all-features -- -D warnings
cargo fmt -p studio-host -- --check
just test-portable
pwsh -NoProfile -File tests/packaging/portable-bundle.ps1 -Mutation drop-environment   # must exit 1
pwsh -NoProfile -File tests/packaging/portable-bundle.ps1 -Mutation drop-marker        # must exit 1
just verify
just test-replay
just test-fault-injection
just test-e2e
```

## What this does not close

Still open on CAP-116 after this job: code signing (needs a certificate), an update server (needs
a server and a signing key), a real older binary to roll back to, and a real version-difference
upgrade. The portable folder is also not a zipped artifact: zipping it would be a second artifact
whose reproducibility this job does not claim.
