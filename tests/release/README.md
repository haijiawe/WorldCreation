# Release harnesses

Manual or CI-run proofs for the release-facing JOB-0013 slices. Each harness is a
PowerShell script with the same exit-code contract, so a pipeline can call it
without parsing English.

| Exit code | Meaning |
| --- | --- |
| `0` | Every assertion passed. |
| `1` | An assertion failed; the `FAIL:` line names it. |
| `2` | Usage error: an unknown argument, or a `-WorkDir` that is not an existing directory. |
| `3` | Environment unavailable; the `UNAVAILABLE:` line says what is missing. Never a pass. |

Because the harnesses print `SKIPPED:`/`UNAVAILABLE:` instead of succeeding quietly,
an exit code `3` in CI must stay red: a release gate that cannot run has not passed.

## `round-trip.ps1` — world export/import (§4.1, §4.2)

```
pwsh -NoProfile -File tests/release/round-trip.ps1 [-Keep] [-WorkDir <path>]
```

The proof is a single sequence, in the order a user performs it:

1. Create a small world with one committed save.
2. Export it to `<name>.wcexport/`.
3. Delete the original world directory.
4. Import the artifact back.
5. Assert the restored world has the same `state_hash` as the world that was exported.

The sequence runs as **two processes**, so step 4 cannot reuse anything step 2 held in
memory: `staged_proof_export_phase` (in `crates/app-api/tests/export_round_trip.rs`)
does steps 1–2, this script does step 3 by deleting `<data>/worlds/<world_id>` itself,
and `staged_proof_import_phase` does step 4 in a *fresh* `cargo test` process that
refuses to run while that world directory still exists. Step 5 is asserted twice: the
import phase hashes the world it reloaded from disk, and this script compares that hash
against the export report's.

Both phases are gated on `WCEXPORT_ROUNDTRIP_PHASE` (`export` / `import`) plus
`WCEXPORT_ROUNDTRIP_DIR` (artifact and reports) and `WCEXPORT_ROUNDTRIP_DATA` (the data
directory the script owns and empties between phases). Without those variables each
phase prints `SKIPPED:` and returns, which keeps a plain `cargo test` fast. Between the
phases the script re-verifies the artifact **from its bytes**, without trusting the JSON
reports the test wrote:

* `manifest.json`, `world.json`, `world.wcsnap` exist, and `world.json` is LF-only JSON;
* `manifest.json`'s frozen fields hold their frozen values (`schema_version` 1,
  `export_kind` `world`, `content_dataset_version` 1, a 32-hex `world_id`, a 64-hex
  `content_hash`) and `exported_at_tick` is a decimal world tick — never a timestamp;
* `files[]` covers every file in the artifact except `manifest.json`, lists nothing
  else, and lists no name twice case-insensitively;
* every declared `sha256` and `bytes` matches the file on disk;
* the 55-byte `world.wcsnap` header agrees with the manifest's `snapshot` block on
  `payload_hash`, `payload_len` and `schema_version`, and the file is exactly
  `55 + payload_len` bytes;
* `content_hash` recomputes from `files[]` under the rule below;
* the two reports agree with the manifest and with each other, `json_mismatch` is
  `false`, and `state_hash` is identical on both sides.

### `content_hash` (the contract leaves the rule open)

§4.1 freezes the field but not what it hashes. The implemented rule is deterministic
and order-independent, and it is the one the harness recomputes:

```
content_hash = sha256(
    "wcexport/1\n" + export_kind + "\n" + world_id + "\n" +
    concat(for each files[] entry, sorted by path with ordinal byte order:
        path + "\t" + sha256 + "\t" + bytes + "\n")
)
```

`export_kind` and `world_id` are inside the digest, so a manifest cannot be relabelled
or repointed at another world without breaking the hash. `files[]` order in the file
does not matter, which is what lets the writer emit a sorted list while a reader still
accepts another order.

### Environment

* `cargo` must be on `PATH`; otherwise the script exits `3`.
* `CARGO_TARGET_DIR`, if set, is honoured (it is inherited by the `cargo test` call).
  Set it when the repository's own `target/` is short on space.
* The scratch directory is a fresh `wc-roundtrip-*` directory under the system temp
  directory, removed on success unless `-Keep` is passed.

## What these harnesses do **not** cover

* **Cross-machine determinism.** The artifact is byte-identical for an unchanged world
  on one machine (asserted in `export_covers_every_file_and_is_deterministic`), but a
  different OS, floating-point mode or `world-gen` build is out of scope here — it is
  tracked as the open question in the job contract, not silently claimed.
* **The desktop shell.** The harness exercises `app_api`, not the Tauri commands or the
  React UI. Command registration and the `snake_case` argument names are asserted by
  unit tests in `apps/studio/src-tauri/src/lib.rs` instead.
* **Malicious packages.** Refusals (path escape, junction, case collision, oversized
  entries) are asserted by `crates/app-api/tests/export_import_safety.rs`, which builds
  real malformed packages; this harness only round-trips a well-formed one.