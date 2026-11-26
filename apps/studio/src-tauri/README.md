# studio-host — WorldCreation Studio desktop host

Tauri 2 desktop host for Studio. This crate is **composition only**:

- builds the Tauri app and the single window (`label = "main"`),
- declares the minimum capability set (`capabilities/default.json`),
- resolves ambient inputs the domain layer must not know about — OS app data dir,
  app version, correlation id,
- adapts host failures to `app_api::ApiError` with stable `ErrorCode` wire values,
- proves at startup that the window really came up.

Domain rules live in `crates/` and are reachable only through `app_api`'s
contract types. This crate has exactly one workspace-internal dependency,
`app-api` (`docs/dependency-rules.json`, module `studio-host:
allowed_dependencies: ["app-api"]`). Everything world-facing — the save-index
catalog and the single open world session — lives behind that edge, in
`app_api::catalog` and `app_api::workspace`, because `app-api` is the
composition root that owns the `world-*` dependencies itself. Nothing
world-shaped crosses the IPC boundary — see `list_worlds` and `projection_query`
below.

## Why this is its own cargo workspace

`Cargo.toml` contains its own empty `[workspace]` table, so this directory is a
**separate** cargo workspace and is **not** a member of the repository root
workspace (`D:\WorldCreation\Cargo.toml`).

That is deliberate and load-bearing: pulling `tauri`, `tauri-build` and
`tauri-plugin-log` into the root workspace would make `cargo test`,
`cargo clippy` and `cargo fmt --all` at the repo root require a full desktop
toolchain (WebView2/Windows SDK on Windows, GTK/wry deps on Linux). The domain
crates must stay buildable and testable on a machine with no desktop stack — see
`docs/01-architecture.md`, `docs/02-directory-rules.md` and the `studio-host`
entry in `docs/dependency-rules.json`.

Consequences:

- this directory has its own `Cargo.lock` and its own `target/` (both ignored),
  so the desktop dependency tree cannot perturb the root lockfile;
- the host is built and tested with the commands below, not with root `cargo test`;
- `app-api` is consumed as a path dependency (`../../../crates/app-api`); cargo
  resolves its `version.workspace = true` inheritance from the root workspace.
  Its own `world-domain`/`world-sim`/`world-store` edges are resolved from
  `crates/app-api/Cargo.toml`, so this crate's manifest never mentions them.

## Commands

Run from this directory (`apps/studio/src-tauri`):

```pwsh
cargo check --all-targets     # fast type check, no binary
cargo test                    # host unit tests (no window needed)
cargo build                   # dev-mode binary: loads build.devUrl at runtime
cargo build --features custom-protocol   # embeds apps/studio/dist (needs dist first)
cargo build --release         # windowed subsystem; add --features console for stdout
cargo clippy --all-targets -- -D warnings
cargo fmt --all --check
```

Build from the repository root without changing directory:

```pwsh
cargo build --manifest-path apps/studio/src-tauri/Cargo.toml
```

### Front end

`tauri.conf.json` points at the Vite app in `apps/studio`:

| field | value | meaning |
|---|---|---|
| `build.devUrl` | `http://127.0.0.1:1420` | `pnpm dev` in `apps/studio` (fixed port, `strictPort`) |
| `build.frontendDist` | `../dist` | `pnpm build` in `apps/studio` |
| `build.beforeDevCommand` | `pnpm dev` | run by `tauri dev` |
| `build.beforeBuildCommand` | `pnpm build` | run by `tauri build` |

The dev URL must match `apps/studio/vite.config.ts` (`server.host = 127.0.0.1`,
`server.port = 1420`, `strictPort: true`); Tauri cannot guess it. If the Vite port
ever changes, `devUrl` and `app.security.devCsp` (which must allow the HMR
websocket on that origin) change with it.

The build hooks run with `apps/studio` as the working directory.

Which front end a host binary uses is decided by the `custom-protocol` feature
(the name is fixed: the Tauri CLI passes exactly this feature):

- **without** it — a *dev* build. It loads `build.devUrl` at runtime, so a Vite
  dev server must be running (`pnpm dev`, or `pnpm tauri dev` which starts it).
  Needs no `dist/` at build time. The window still appears without a dev server,
  but the WebView shows its own connection error page.
- **with** `--features custom-protocol` — a *production-style* build that embeds
  `apps/studio/dist` into the binary and needs no dev server at runtime. This is
  what `tauri build` produces; `dist/` must exist first (`pnpm build`).

`pnpm tauri dev` / `pnpm tauri build` from `apps/studio` handle both cases for you.

## The commands

Registered commands: three, all in `src/lib.rs`.

### `get_app_info`

```text
invoke("get_app_info", { request: { view_mode: "studio" } })
  -> AppInfoDto {
       app_version, contract_version, schema_version,
       data_dir, correlation_id, view_mode
     }
```

- `request` is optional at the IPC layer: when omitted the API default
  (`view_mode = "studio"`) is used. An **unknown** `view_mode` is passed straight
  to `app_api::get_app_info`, which rejects it with `INVALID_ARGUMENT`. The host
  never re-maps or swallows that error — it is a contract acceptance criterion.
- `data_dir` is resolved from Tauri's path API (`app_data_dir()`, i.e.
  `%APPDATA%\com.worldcreation.studio` on Windows) and created if missing. It is
  never hardcoded.
- `app_version` comes from the app package info (tauri config version + crate).
- `correlation_id` is generated fresh per call at the host boundary
  (`studio-<unix-millis-hex>-<counter-hex>`), so every IPC call and every log
  record can be joined. Wall clock is acceptable *here* because this is the host
  layer; the domain layer must not use it.

### `list_worlds`

```text
invoke("list_worlds") -> [WorldSummary { world_id, name, tick, revision }]
```

- A **world** is one directory `<data_dir>/worlds/<world_id>/` (32 lowercase hex
  id) holding that world's save index. The catalog
  (`app_api::catalog::SaveIndexCatalog`) enumerates the index root, then decodes
  each world's *latest save* through
  `world_store::SqliteSaveSink` + `world_sim::WorldSession`, so `name`/`tick`/
  `revision` are the world's real values, not a file name. Where the index and its
  snapshots live is `world_store::WorldPaths`'s business — the catalog asks it and
  spells nothing itself.
- **Nothing is skipped.** A directory that is not a world id, a world with no
  index, a corrupt index, a latest save that will not decode, and an index record
  that disagrees with its own snapshot all become `INTERNAL` naming the path: a
  world missing from the list would be a bug the user cannot report (§5.3 rule
  11). An absent `worlds/` root is the one non-error case — it means a fresh
  profile and yields `[]`.
- `app_api::list_worlds` re-validates every record and sorts by `world_id`; the
  host stamps its own `correlation_id` onto any error coming back from that seam.

### `projection_query`

```text
invoke("projection_query", {
  world_id, view, cursor?, limit?      // the §5.3 request, sent flat
}) -> ProjectionPage {
       world_id, view, revision, reset, rows, next_cursor, projection_hash
     }

// both of these are accepted; the nested form is the older envelope style,
// the flat form is the frozen contract's literal request shape:
invoke("projection_query", { request: { world_id, view, cursor?, limit? } })
```

- The request is accepted **flat** (what `apps/studio/src/projection/client.ts`
  sends: `invoke('projection_query', request)`) and **nested under `request`**
  (the envelope `get_app_info` uses). The command declares both, so neither
  caller has to change; the nested form wins when both are present. A call with
  neither shape reaches `app_api` as an empty request and is rejected with
  `INVALID_ARGUMENT` (missing `world_id`), never defaulted to a world.
- `#[tauri::command(rename_all = "snake_case")]` is load-bearing: Tauri renames
  declared parameters to camelCase on the JS side by default (`world_id` would
  arrive as `worldId`), while §5.3 names the fields in snake_case. Without it the
  flat shape deserializes to all-`None` and every panel query fails with
  `missing world_id`.
- The frozen §5.3 contract lives in `app_api::projection` and is called through
  `projection_query_with_correlation_id`, so the UI's `ApiError.correlation_id`
  and the host's `studio:` log line are the same string.
- The host keeps **at most one** open `WorldSession` (managed state
  `Mutex<Workspace>`, session confined to a `studio-world-session` thread): a
  request for the open world reuses it, a request for another `world_id` closes
  the old session before opening the new one. An unknown world id is
  `INVALID_ARGUMENT` (stale UI list); a world that exists but cannot load is
  `INTERNAL`.
- Only the DTOs above cross the IPC boundary. `WorldState`, `WorldSession` and
  `SaveMeta` never do: projecting is a read and leaves the world untouched.

Every command emits exactly one `studio:` log line per call, for example:

```text
get_app_info ok correlation_id=studio-19a2f0c1b3e-0 view_mode=studio data_dir=...
list_worlds ok correlation_id=studio-19a2f0c1b40-1 data_dir=... worlds=2
projection_query ok correlation_id=studio-19a2f0c1b41-2 world_id=... view=world_overview revision=7 rows=1 reset=false session=opened
projection_query failed code=INVALID_ARGUMENT correlation_id=... message=...
```

Observed over real IPC against this profile (world page, three panels, one
session):

```text
list_worlds ok correlation_id=studio-1a1e156df8d-1 data_dir=... worlds=1
projection_query ok correlation_id=studio-1a1e156df9d-2 world_id=7a7a... view=world_overview revision=4 rows=1 reset=false session=opened
projection_query ok correlation_id=studio-1a1e156dfa3-3 world_id=7a7a... view=being_list revision=4 rows=0 reset=false session=reused
projection_query ok correlation_id=studio-1a1e156dfa4-4 world_id=7a7a... view=event_feed revision=4 rows=0 reset=false session=reused
```

Errors cross the IPC boundary as the `app_api::ApiError` shape, unchanged:
`{ code: "INVALID_ARGUMENT" | "INTERNAL" | ..., message, correlation_id, details? }`.

No filesystem, shell, opener or HTTP plugin is registered, and
`capabilities/default.json` grants only `core:default` — deliberately no
`fs:*`, `shell:*`, `http:*`, `opener:*`, `dialog:*` permissions. Commands
registered in this app are allowed by default by Tauri 2's ACL; this host exposes
exactly three.

## Startup readiness contract (smoke test)

After the window is shown, the process emits one line to **stdout and the log
file** containing the literal

```text
studio: ready
```

followed by the startup probe's correlation id, plus app version, resolved data
dir and the log file path, e.g.:

```text
studio: ready correlation_id=studio-19a2f0c1b3e-0 app_version=0.1.0 data_dir=C:\Users\<user>\AppData\Roaming\com.worldcreation.studio log_file=C:\Users\<user>\AppData\Local\com.worldcreation.studio\logs\studio.log
```

stdout is written synchronously and flushed before the log record, so a harness
may wait for the literal without depending on log backend buffering. The log
file is `<app_log_dir>\studio.log` (`LogDir` target, explicit file name).

### Failure behaviour (Windows guard)

The process must never sit with no window and no output:

- if Tauri fails to run (e.g. broken/missing WebView2 runtime) `main` prints
  `studio: fatal: ...` with a Windows-specific hint and exits **10**;
- if the main window is not created by config, `setup` returns an error naming the
  missing window label → exits **10**;
- if the window is not shown within the startup budget, a watchdog thread prints
  `studio: fatal: the main window was not shown within <n> ms` and exits **11**;
- if Tauri **panics** while creating the window, a panic hook prints
  `studio: fatal: panicked while creating the main window (...)` to stderr (and the
  log file), keeps the standard panic report for `RUST_BACKTRACE=1`, and exits
  **10**. This is the path actually taken when the WebView2 runtime is missing: a
  bare Tauri build panics with exit code 101, prints nothing on stdout, and in a
  release (windowed-subsystem) build shows the user nothing at all — a harness
  waiting for `studio: ready` would wait forever.

All fatal paths write a line containing `studio: fatal:`, so a smoke harness can
fail fast on either literal (`studio: ready` / `studio: fatal:`).

Environment variables:

| variable | default | effect |
|---|---|---|
| `WORLDCREATION_STARTUP_TIMEOUT_MS` | `20000` | window watchdog budget (minimum 1000) |
| `WORLDCREATION_LOG_LEVEL` | `info` | `trace`/`debug`/`info`/`warn`/`error`/`off` |

## Files

```text
Cargo.toml            package + own [workspace] (see above), pinned tauri deps
build.rs              tauri-build: config, assets, capabilities, Windows resources
tauri.conf.json       Tauri 2 config: one window, Vite hooks, bundle settings
capabilities/default.json  minimum capability set (core:default only)
src/main.rs           entry point: exit codes and fatal message
src/lib.rs            composition, startup probe, logging, the three commands
src/test_support.rs   temp data dir (tests only)
icons/                app icon set (16–256 px ICO + PNGs), generated, checked in
```

The save-index catalog (`app_api::catalog::SaveIndexCatalog`) and the one open
world session (`app_api::workspace::Workspace`, moved to its own
`studio-world-session` thread) live in `crates/app-api`: they are composition, and
`app-api` is the composition root. This crate keeps the command plumbing and the
managed `Mutex<Workspace>` state.

The lib target is named `studio_host_lib`, not `studio_host`: a lib target with
the same name as the `studio-host` binary makes cargo emit the same
`studio_host.pdb` for both and warn about an output filename collision. This
matches the official Tauri template convention.

`build.rs` deliberately does not restrict the command ACL via
`tauri_build::Attributes::app_manifest(...)`. Tauri 2 allows commands registered
with `invoke_handler` by default; with three registered commands the explicit ACL
adds a second source of truth that can drift from `generate_handler!`. The
capability file grants no plugin permission beyond `core:default`.

## Verified locally (observed, not inferred)

Windows 11, rustc/cargo 1.96.0, WebView2 runtime 157.0.4341.46, interactive
desktop session.

| check | command (cwd `apps/studio/src-tauri`) | result |
|---|---|---|
| type/build gate | `cargo check` | exit 0, no warnings |
| unit tests | `cargo test` | 12 passed, 0 failed (the seeded-world tests moved to `app-api`) |
| lint gates | `cargo clippy --all-targets --all-features -- -D warnings`, `cargo fmt --all --check` | exit 0 |
| dev binary | `cargo build` | exit 0 |
| embedded binary | `cargo build --features custom-protocol` | exit 0 (needs `apps/studio/dist`) |
| end-to-end smoke (repo root) | `pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild` | `E2E SMOKE: PASS ... command=list_worlds command_correlation=studio-… freshness=ok exit=0` |

The boundary gate (`cargo run -p boundary-check -- --rules docs/dependency-rules.json`)
is run from the repo root and covers this crate's **sources** (the crate is outside the
root Cargo workspace, so its *Cargo edges* are not part of that graph). Its manifest is
clean too: `app-api` is the only workspace-internal path dependency, so the
`studio-host` rule (`allowed_dependencies: ["app-api"]`) holds — check it with
`cargo tree --depth 1` in this directory. `database_ownership` reserves the per-world
save index for `world-store`, so this crate never spells its name; the save-index paths
are built inside `app_api::catalog` from `world_store::WorldPaths`, which passes
`index()` / `snapshots()` to `SqliteSaveSink::open`. If the layout ever changes, it
changes in `crates/world-store/src/layout.rs` and `app-api` follows without an edit.

Launch evidence (real window, this machine):

- **Dev path** (`cargo build`, then `pnpm dev` in `apps/studio`, then run
  `target\debug\studio-host.exe`): stdout carried
  `studio: ready correlation_id=…`, the window titled `WorldCreation Studio`
  measured 1296x839 (client area 1280x800), and the log showed
  `get_app_info ok correlation_id=… view_mode=studio` — i.e. the page was served
  from `http://127.0.0.1:1420`, `devCsp` allowed React Fast Refresh, and IPC
  worked. Window closed with `WM_CLOSE`, exit code **0**.
- **Embedded path** (`cargo build --features custom-protocol`, no dev server
  running): same ready line, same `get_app_info ok`, window 1296x839 at 312,100,
  UI rendered the ready state with the same correlation id as the log line,
  `WM_CLOSE` → exit code **0**.
- Both paths appended to `%LOCALAPPDATA%\com.worldcreation.studio\logs\studio.log`,
  confirming the explicit `log::logger().flush()` after the ready line.
- **Missing WebView2** (simulated with
  `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER=C:\definitely-not-a-webview2-folder`): a bare
  Tauri build panics and exits **101** with nothing on stdout; with the panic hook
  in `src/lib.rs` the same run exits **10** and prints
  `studio: fatal: panicked while creating the main window (… Could not find the
  webview runtime …)` plus the Windows hint.

Not observed: the watchdog path (exit 11) never fired on this machine — the
window always appeared well inside the budget, so that branch is covered only by
the unit test on the timeout floor; the "window missing from config" error branch
is likewise unexercised. `pnpm tauri dev` / `pnpm tauri build` (the CLI wrappers)
were not run by this workstream; only `cargo` and a manually started Vite were.

### Harness note: a launched window can come up minimized

When the executable is started from an automation host, pass a normal show state
(PowerShell: `Start-Process -WindowStyle Normal`) and locate the window by
enumerating top-level windows owned by the process id. `Get-Process`'s
`MainWindowHandle` picked a hidden 16x16 helper window in one run, and without
`-WindowStyle Normal` the app window arrived minimized at `-32000,-32000`
(160x28), which makes a `PrintWindow` screenshot useless. Wait for the
`studio: ready` line first:

```powershell
$p = Start-Process -WindowStyle Normal -PassThru -FilePath .\target\debug\studio-host.exe `
     -RedirectStandardOutput ready.txt
$deadline = (Get-Date).AddSeconds(45)
while ((Get-Date) -lt $deadline) {
    if (-not $p.HasExited -and (Test-Path ready.txt) -and
        (Select-String -Path ready.txt -Pattern 'studio: ready' -Quiet)) { break }
    Start-Sleep -Milliseconds 300
}
```