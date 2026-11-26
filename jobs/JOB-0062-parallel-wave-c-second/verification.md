# JOB-0062 verification — wave C, second slice

| Field | Value |
| --- | --- |
| Verdict | **completed** (with one capability-level gap recorded below) |
| Landed in | `83b0584` |
| Started from | `3158f17` |
| Scale | `18 files changed, 1261 insertions(+), 273 deletions(-)` |
| Environment | Windows, `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`, rust 1.96.0, node 24.21.0 |

## 1. What was delivered

### 1.1 C2 — the world card importer

| File | Bytes | Change |
| --- | ---: | --- |
| `apps/studio/src-tauri/src/lib.rs` | 138,072 | command registered, module doc count, three tests extended |
| `apps/studio/src/transfer/WorldTransferPanel.tsx` | 23,678 | `importWorldCard` on the client + the import form |
| `apps/studio/src/cards/errors.ts` | 17,836 | `explainWorldCardImportError`, `REASON_CARD_WORLD_MISMATCH` |
| `apps/studio/src/transfer/WorldTransferPanel.test.tsx` | 14,621 | +3 `it` |
| `apps/studio/src/cards/errors.test.ts` | 9,614 | +3 `it` |

Registered command count: 25 → **26**. The test that pins the handler list (`commands_with_multi_word_arguments_are_registered_under_snake_case_names`) was extended on both ends: the tail string and the per-command loop.

### 1.2 C4 — the materialisation bridge

| File | Bytes | Change |
| --- | ---: | --- |
| `crates/app-api/src/materialise.rs` | 22,008 / 528 lines (new) | the bridge itself, 11 unit tests |
| `crates/app-api/src/lib.rs` | 3,595 (+7) | `pub mod materialise;` and re-exports |
| `crates/app-api/Cargo.toml` | 2,808 (+4) | `blake3 = { workspace = true }` |
| `tools/dev/worldctl/src/world.rs` | 15,110 → 7,219 / 181 lines | implementation deleted, forwarder kept |
| `Cargo.lock` | +1 line | `blake3` added to app-api's dependency list |

`dependency_edges` is unchanged at 50: `blake3` is a workspace dependency already used by `world-ai`, `world-sim` and `world-store`, and it is not a module edge.

### 1.3 The host test defect

`crates/app-api/src/diagnostics/switch.rs:29` holds the switch in a `static ENABLED: AtomicBool`. Two host tests act on it:

- `export_diagnostics_reports_the_disabled_switch_unchanged` turns it off, runs an export, turns it back on;
- `export_diagnostics_writes_a_package_into_the_data_directory` asserts the exported package reports `enabled = true`.

Under the default parallel runner the second test can read the switch inside the first one's off window. The gate caught it once:

```
tests::export_diagnostics_writes_a_package_into_the_data_directory ... FAILED
panicked at src\lib.rs:3293:14: an enabled process exports a diagnostics package:
ApiError { code: InvalidArgument, message: "diagnostics are disabled (diagnostics.enabled = false); nothing was exported",
correlation_id: "studio-1a1f6ed92f8-13", details: Some(Object {"reason": String("diagnostics-disabled")}) }
test result: FAILED. 40 passed; 1 failed
```

Fix, entirely inside `apps/studio/src-tauri/src/lib.rs`'s test module:

- `fn diagnostics_switch_guard() -> std::sync::MutexGuard<'static, ()>` over a `static LOCK: Mutex<()>`, recovering from poisoning rather than panicking a second time;
- `struct SwitchOff { _lock, was_on }` — `turn_off()` takes the lock and turns the switch off, `Drop` restores `was_on`;
- both diagnostics tests take the lock, so neither can observe the other's window.

Restoring in `Drop` rather than at the end of the test body is the point: a failed assertion must not leave diagnostics disabled for the rest of the run.

## 2. Behaviour evidence

### 2.1 The importer consumes the directory the exporter writes

`export_world_card` returns a directory (`…/cards/world-card/`), and `import_world_card` takes `source: &Path`. `crates/app-api/tests/card_export.rs:787-799` exports and then feeds that exact directory back, so the round trip is exercised at the API level; the panel test does the same through the client with the wire types.

### 2.2 A refused import writes nothing

A card that describes a different world is rejected by `card.describes(&state)` before any write, as `card-world-mismatch` inside `INVALID_ARGUMENT`. The panel maps it to a sentence that names the mismatch instead of showing a code, and the test asserts the refusal path leaves the data directory as it found it.

### 2.3 The bridge move is behaviour-preserving

Three real entry points, run before and after the move, same machine, same seed:

| Command | Before | After |
| --- | --- | --- |
| `census` (seed 1, realistic_earth, 1000 beings, 1000 ticks) | `34dd030b974dfa913134570d62ed9048626969c7682f7cfcd4777c069480a83a` | identical |
| `worldctl new --seed 1 --archetype realistic_earth` | `7001141b78ec4c6147b7b5f1a04673b03ebe6535b743eb1b0419b3df8ec94c8b` | identical |
| `worldctl new --seed 7 --archetype high_fantasy --name Vespera` | `144948d020dd66e969d61e5a5c9478476ee68c1fd703de386cc8b2e1087236b1` | identical |

Also identical across the move: `alive 962`, `births 9`, `deaths 47`, `locations 14`, `systems 17`, `events_total 5179`, `world_id e530242e490438db19ffc7edec4a6720`, `schema_version 5`, `payload_len 4793`.

### 2.4 `worldctl` keeps its CLI semantics

The forwarder deliberately keeps ~70 lines that do not belong to world logic: the exit-code mapping (`InvalidArgument` → 2, everything else → 1) and the stripping of the `ApiError` display prefix. Without them the CLI's stderr text changes for every caller, which is a user-visible break for a refactor that claims to be a move.

### 2.5 The flake is gone, and the proof is a mutation

| Round | What changed | Result |
| --- | --- | --- |
| mutated | the enabled test's `let _serial = diagnostics_switch_guard();` → `let _serial = ();` | **fails on the first run**: `40 passed; 1 failed`, same asserting test, same `diagnostics-disabled` message |
| pristine | restored byte-for-byte (`restored identical: True`) | **30 consecutive runs, 0 failures** |

The mutated round is what makes the fix a fix rather than a coincidence: without the lock the failure reproduces immediately, with it thirty runs are clean.

## 3. Test counts

| Suite | Count in this run | Note |
| --- | ---: | --- |
| workspace (`cargo test --workspace --all-targets`) | **180 binaries / 3,246 passed / 0 failed / 8 ignored** | every suite in the workspace; no `test result: FAILED` line in the log |
| host (`--manifest-path apps/studio/src-tauri`) | **41 passed** | the two diagnostics tests are the same two, now serialised |
| studio (vitest) | **31 files / 428 passed** | +6 over the 422 that entered this job |
| training (pytest) | **688 passed** | unchanged by this job; run by `just verify` |
| contracts | **27 passed** | unchanged |

The per-crate split of the workspace number is deliberately not asserted here: the sum is what the gate produces, and a hand-added per-crate breakdown is how a stale figure gets into a record.

## 4. Gates

```
cargo fmt --all -- --check                                            exit 0
cargo fmt --manifest-path apps/studio/src-tauri/Cargo.toml -- --check exit 0
cargo clippy --workspace --all-targets --all-features -- -D warnings   exit 0
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings  exit 0
cargo test --workspace --all-targets --no-fail-fast                   180 binaries / 3,246 passed / 0 failed / 8 ignored
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml           PASS (41)
pnpm -C apps/studio exec tsc --noEmit                                 exit 0
pnpm -C apps/studio exec vitest run                                   428 passed
pnpm -C packages/contracts test                                       PASS
just verify                                                           PASS
just test-replay                                                      PASS
just test-fault-injection                                             PASS
just test-population                                                  PASS
just test-e2e                                                         PASS (after test-e2e-rebuild)
```

`world-golden` and `kernel-vectors` are not regenerated: nothing in this job touches `WorldState` layout, the RNG, or world generation's arithmetic — the bridge move is a relocation of the same code.

## 5. Deviations

1. **C4 edited `crates/app-api/Cargo.toml` and `Cargo.lock`.** The contract gave it `crates/app-api/src/**`. `output_digest` needs a hash, and `app-api` had none; `blake3` is already a workspace dependency, so no new crate enters the tree. Recorded rather than smuggled.
2. **`world.rs` keeps ~70 lines instead of becoming a one-line alias.** They are CLI semantics (`§5.4` exit codes and error text), not bridge logic. Deleting them would change behaviour.
3. **`worldctl::world::output_digest` is no longer exported.** Nothing in the tree referenced it; the digest is now `app_api::materialise::output_digest`.
4. **New `details.reason` vocabulary**: `unknown-archetype`, `unusable-seed`, `generation-failed`, `unencodable-world`, `entity-id-exhausted`. No `ErrorCode` was added.
5. **C2 reuses a local `WorldCardReport` interface** rather than a generated one: `packages/contracts` has no wire type for the world card yet, and hand-writing a frozen contract type would have been worse than reusing the panel's existing shape.
6. **I changed a test-only file that no unit owned** (`apps/studio/src-tauri/src/lib.rs`'s test module) to fix the flake. It is the same file C2 edited; the two changes do not overlap.

## 6. Not verified

- **The importer never ran against a real file dialog.** There is still no dialog plugin, so the panel takes a typed path; the round trip is proven at the API level and through the client stub, not by a human picking a folder.
- **No live IPC end-to-end.** The panel is tested against stubs; `invoke('import_world_card', …)` has the right name and argument shape (pinned by the host test), but no test drives a real WebView.
- **The flake fix is proven for this pair only.** Other tests still share process-global state (log sinks, the diagnostics counter); the lock is scoped to the switch.
- **C4's `--name` path** is covered by one digest (`Vespera`); naming has no other consumers.
- **`world-golden` unchanged is an assertion, not a measurement of archetype coverage**: the three digests cover `realistic_earth` and `high_fantasy` only.

## 7. Capabilities

| CAP | Status | Note |
| --- | --- | --- |
| CAP-079 (character/world cards) | **partial** (unchanged) | the world card now has both directions reachable from the UI; character card import/export still lives only in the cards panel, and delete still has no backend |

No capability moves to delivered in this job. The gates changed, not the products.

## 8. Conclusion

Both units landed with their own tests and their own evidence; the flake C3 could not name is diagnosed, fixed, mutation-proven and stability-proven. The bridge move is verified by three identical digests, which is the only claim a relocation is allowed to make.