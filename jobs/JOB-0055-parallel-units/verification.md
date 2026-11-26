# JOB-0055 — three parallel units, one integration

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；CAP-111 / CAP-115 / CAP-044 仍 **partial** |

Status: completed (this slice). Capabilities CAP-111, CAP-115, CAP-044 all stay **partial**.

Starting commit `5bf3e11`. Rollback point `5bf3e11`.

**Verdict, one line:** three gaps that each had a complete backend and no product path now have one,
and the integration found six defects — two of them architectural — that none of the three units
could have found alone.

## 1. What each unit was actually missing

| unit | the gap in the repository's own words | what existed |
|---|---|---|
| A CAP-111 | "还没有任何生产调用点" | chunked fetch, resume, space check, size+sha256 verify, 16 typed codes, 532 MB e2e |
| B CAP-115 | counters exist, "生产路径里没有任何 `record()` 调用点" | eight `Metric`, six `DiagnosticsOp`, a 20-entry error ring, `scrub()`, `.wcdiag` |
| C CAP-044 | "货币通胀完全未建模（只有 levy→treasury，没有钱包、没有价格指数）" | `Polity.treasury`, `trade.clearing` with a levy field, `Money` |

None of the three needed new simulation logic. All three needed a **caller**.

## 2. Files

| file | bytes | lines | nature |
|---|---:|---:|---|
| `apps/studio/src/models/ModelDownloadPanel.tsx` | 38,278 | 832 | new: the download UI |
| `apps/studio/src/models/ModelDownloadPanel.test.tsx` | 12,138 | 265 | new: six tests |
| `crates/app-api/src/model/download.rs` | 18,115 | 438 | new: the slot, the status, the worker |
| `crates/app-api/src/model/mod.rs` | 856 | 16 | new: re-exports |
| `crates/app-api/src/diagnostics/sampling.rs` | 20,590 | 482 | new: bounded resource ring |
| `crates/world-sim/src/inflation.rs` | 14,520 | 324 | new: supply, index, inflation |
| `crates/world-sim/tests/inflation.rs` | 9,201 | 242 | new: five integration tests |

Plus edits to `diagnostics/{mod,package}.rs`, `app-api/src/lib.rs`, `world-sim/src/lib.rs`,
`apps/studio/src-tauri/src/lib.rs`, `apps/studio/src/pages/WorldPage.tsx`.

## 3. The six defects the integration found

Each one is a case where a unit's own gate was green and the assembled tree was wrong.

### 3.1 The download adapter was in the wrong crate (architectural)

The first draft lived in `apps/studio/src-tauri/src/model_download.rs` and failed to compile with
`cannot find module or crate model_client`. `docs/dependency-rules.json` says
`studio-host -> ["app-api"]`; `model-client` is `app-api`'s dependency, not the host's. The adapter
moved to `crates/app-api/src/model/`, and the host kept three thin commands.

### 3.2 The module landed under `#[cfg(test)]` (architectural)

`mod model_download;` was inserted immediately after `#[cfg(test)]`, so the module compiled **only in
test builds**. Nothing would have failed: the tests pass, `cargo build` passes, and the three
commands simply do not exist in the shipped binary. Only a real launch would have shown it.

### 3.3 Three wrong API assumptions

* `fetch` is a method on `ModelFetcher`, not a free function (it owns the client and the space probe).
* `ExpectedModelFile` builds with `of_size_and_sha256`, not a `with_*` chain.
* `UpdateVerdict` answers `needs_download()`, not `reuses_existing_file()` — the latter does not
  exist. The negation is deliberate and commented: a future variant must decide for itself.

### 3.4 A `MutexGuard` dropped inside `let ... else` (E0716)

`let Some(status) = self.status.lock().expect(..).as_mut() else { return }` drops the temporary guard
at the end of the statement while the borrow inside it lives on. The guard has to be bound first.

### 3.5 `DownloadStatus` was not `Serialize`

`tauri::generate_handler!` reported it as *"the method `blocking_kind` exists for reference
`&Result<DownloadStatus, ApiError>`, but its trait bounds were not satisfied"* — an error message that
names neither serialisation nor the type at fault. The fix is a derive; the lesson is that this
macro's diagnostics are not a place to look for the cause.

### 3.6 A control character shipped into a doc comment

`crates/app-api/src/model/mod.rs` contained a BEL (`0x07`) where the text meant to say "app-api": the
string had passed through a shell that interpreted `\a`. It is invisible in an editor and would have
gone into the rustdoc page. A scan for `ord(ch) < 0x20` now runs as part of the job's checks.

## 4. The inflation index (unit C), and why it needs a purse to go further

`inflation.rs` computes three things as **pure folds over existing facts**:

* `supply_of(state)` — the treasury plus every levy the log records;
* `goods_in_markets(state)` — every market ledger's stock;
* `index_bp(money, goods)` — money per kilogram of goods, in basis points of
  `REFERENCE_MONEY_PER_KG`.

The asymmetry is stated rather than hidden: money has exactly one home in this world (the treasury)
and one creation channel (tax and levy), while goods have one entry (harvest). A **purse** per being
would need a new field, a new mutation and a conservation proof — that is a different job, and this
one says so in its module docs instead of inventing a wallet-shaped number.

A ratio with no denominator returns `None`. "This world has no goods" is not "money is worthless
here", and an index of `0` would be a number downstream arithmetic would happily consume.

## 5. Tests

| suite | before | after |
|---|---|---|
| `cargo test --workspace --all-targets` | 3,115 passed / 171 targets | **3,138 passed / 171 targets** |
| `apps/studio` vitest | 341 passed / 24 files | **360 passed / 26 files** |
| `world-sim --lib inflation` | — | 10 passed |
| `world-sim --test inflation` | — | **5 passed** |
| `app-api --lib model` | — | 15 passed |
| `app-api --lib diagnostics` | 43 passed | 47 passed |

### 5.1 The integration tests caught what the unit tests could not

The five `world-sim/tests/inflation.rs` arms run the real `TradeSystem`/`MarketSystem` for days and
then:

* parse every `trade.clearing` payload at bytes 24..32 **by hand** and compare with the module's fold
  — a unit test that builds its own payload can never catch a wrong offset;
* assert `supply.treasury == state.polity.treasury` **and** `> 0` — a unit test can pass any `Money`;
* assert the index does not fall while the supply grows — a mis-signed levy would make it fall;
* with `TradeSystem` removed, assert the fold is exactly `Money::ZERO` rather than a guess;
* with no markets, assert the ratio is `None` rather than `0`.

Five mutations were run against them and **5/5 were killed**:

| mutation | killed by |
|---|---|
| `LEVY_OFFSET` 24 → 16 | the hand-parsed comparison |
| treasury read as `Money::ZERO` | the treasury assertion |
| a zero-or-negative levy guard loosened to `== 0` | the supply total |
| the index divides by grams instead of kilograms | the direction arm |
| an unknown index returned as `Some(0)` | the no-markets arm |

## 6. Gates

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | 0 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 0 |
| `cargo test --workspace --all-targets` | **3,138 passed / 171 targets / 0 failed** |
| `apps/studio` `tsc --noEmit` | 0 |
| `apps/studio` `vitest run` | **360 passed / 26 files** |
| `just check-boundaries` | **0** — `io-free` 8 modules / 293 files / 0 hits, `ui-world-state-writes` 67 files / 0 hits, `database_ownership` 0 violations |
| `just check-generated` | OK |
| `just verify` | **exit 0** (after the fmt fix below) |
| `just test-replay` | exit 0 |
| `just test-fault-injection` | exit 0, `windows=3/3 repeats=1` |
| `just test-population` | exit 0 (five arms, 11 tests) |
| `just test-e2e` | exit 0 after `test-e2e-rebuild` |

### 6.1 `verify` went red once, and the cause was mine

`just lint` runs `cargo fmt --all --check`, and I had only run `cargo fmt -p world-sim` and
`cargo fmt -p app-api` while iterating. `inflation.rs` was unformatted in five places, so the whole
gate failed on a file that compiled and passed its tests. Recorded because "I formatted the crate I
was working on" is not the same claim as "the workspace is formatted".

## 7. Deviations

1. **The model panel polls rather than subscribing to events.** Three reasons are in its header: one
   test seam, a poll returns state so a reload repairs itself, and no call blocks.
2. **One download per process.** No queue, no download id; a second start is refused.
3. **`DEFAULT_MODEL_FILE_NAME = "model.gguf"`** when no target path is given. This is a landing place,
   **not** a promise the sidecar will find it — `SidecarConfig::discover` is unchanged.
4. **The inflation index is not a consumer price index.** It is money per kilogram of stock, which is
   what this world's facts can support; a CPI needs prices a household actually paid.
5. **The resource window starts at the first sample this process took**, not at process start.

## 8. Not verified

1. **No panel is tested through the real IPC.** The model panel runs against a stub client; the three
   host commands are compiled and pinned in the handler list but never invoked by a test.
2. **No real model was downloaded by the UI.** `model-client`'s own e2e fetched 532 MB in a previous
   job; this job did not repeat it through the new command.
3. **The resource reading's accuracy is unmeasured.** It reads what `sample_session` provides; the
   numbers were not compared against Task Manager.
4. **The inflation index was never compared against a known-inflation scenario**, because this world
   has no prices a household pays.
5. **`fraction_milli` and the decimal-string byte counts are agreed between panel and host by
   inspection**, not by a contract test: the host commands return the struct and the panel parses it
   from `invoke`, and no test crosses that boundary.

## 9. Conclusion

Three capabilities gained the caller they were missing. The work is worth recording mostly for §3:
six defects appeared only when the units were assembled, two of them (wrong crate, module behind
`cfg(test)`) would have shipped a feature that does not exist, and none of the three units' own gates
could see any of them.

All three capabilities stay partial, and each for a stated reason: CAP-111 has no update manifest and
the sidecar does not discover a downloaded file; CAP-115's window is not the process's age; CAP-044
still has a pseudo-metric hop count and a seed-dependent trade effect.

## 10. Commit

- Commit: bd93c49
- Scale: **27 files changed, 8,152 insertions(+), 9 deletions(-)**
