# JOB-0063 verification — the growth journal has a producer, and the training side reads it

| Field | Value |
| --- | --- |
| Verdict | completed |
| Started from | `bca7560` |
| Landed in | `49458a5` |
| Scale | 29 files, +2,368/-15 |
| Units | C5 `growth-writer` (sub-agent), `growth-consumer-proof` (sub-agent), plus my own wiring |

## 1. What changed

| File | Before | After | Owner |
| --- | ---: | ---: | --- |
| `crates/app-api/src/growth.rs` | — | 25,603 B / 610 lines | sub-agent `growth-writer`, reviewed and completed by me |
| `crates/app-api/src/workspace.rs` | 59,605 B | 64,737 B | me (`growth_export` method, `Command` variant, worker arm) |
| `crates/app-api/src/lib.rs` | 3,595 B | 3,611 B | me (`pub mod growth;`) |
| `crates/app-api/tests/growth.rs` | — | 17,776 B / 514 lines | me (10 integration tests) |
| `crates/world-store/src/layout.rs` | 12,598 B | 15,666 B | sub-agent `growth-writer` |
| `crates/world-store/src/lib.rs` | 3,803 B | 3,855 B | sub-agent `growth-writer` |
| `apps/studio/src-tauri/src/lib.rs` | 139,616 B | 142,335 B | me (27th command) |
| `justfile` | 14,305 B | 14,824 B | me (`--basetemp` for the Python gate) |
| `services/training/tests/test_growth_archive_from_api.py` | — | 7,089 B / 163 lines | sub-agent `growth-consumer-proof` |

`crates/world-store/src/narrative.rs` (22,661 B) is **not** edited: its `subject` field doc says
"hex-encoded", which is wrong (the value is base32), and the producer decodes base32 through
`EntityId::from_base32`. The wrong doc is recorded in §7 rather than fixed here, because the field
comment belongs to the store's own record and this job does not own that file.

## 2. The seam, proven in both directions

The whole point of the job is that one side's output is the other side's input. The proof ran the
real entry points, not the unit-test doubles.

### 2.1 Rust writes a real archive

A temporary test (deleted after the run) seeded a world through the product's own save path,
appended four narrative rows through `NarrativeStore`, and called
`Workspace::growth_export`:

```
E2E records_written=3 narrative_rows=4 skipped=1 reason=None
E2E journal=D:\WorldCreation\.tmp\growth-e2e\data\worlds\7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c\growth\journal.jsonl
E2E names=D:\WorldCreation\.tmp\growth-e2e\data\worlds\7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c\growth\names.json
```

Four stored rows, three records: the fourth row's subject was a **location**, and invariant 2 says
that is counted, not written.

### 2.2 Python reads that archive

```
GROWTH EXPORT OK 3 samples
kinds growth_conversation 3
split train 0 eval 3
worlds 1 source_records 3
skipped other_kind 0 unsupported_event 0 low_quality 0 empty_field 0
redaction rules 7 dictionary_entries 2 replacements r2-name-dictionary 6
dataset_hash 9da489423d76606eafa7745550d2a87650c1c5e54c42d2b4c7c8d061d017fbda
```

`dictionary_entries 2` and `replacements r2-name-dictionary 6` are the proof that `names.json` was
**used**, not merely present: `Mira`, `Corin` and `Greywater Mill` were replaced with `[being]` /
`[place]` in six places across three samples.

### 2.3 Python verifies what it just read

```
GROWTH VERIFY OK samples 3
dataset_hash 9da489423d76606eafa7745550d2a87650c1c5e54c42d2b4c7c8d061d017fbda
checks manifest_present true manifest_schema true dataset_hash true sample_ids_unique true
       sample_hash true input_hash_binding true rederived_bytes_equal true
```

Same hash on both sides. `rederived_bytes_equal true` means the verifier rebuilt the sample bytes
from the journal and got the dataset it was given, so the two halves agree on the encoding.

### 2.4 The records the consumer saw

```json
{"schema_version":1,"world_id":"7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c",
 "sample_id":"7c7c…:48:growth-48-0","split":"eval","kind":"growth_conversation",
 "messages":[
   {"role":"system","content":"Narrate one moment of this being's life in a simulated world."},
   {"role":"user","content":"At tick 48, [being] acted with the intent \"being_action\". Narrate that moment."},
   {"role":"assistant","content":"[being] traded the last of the barley for a place by the fire."}],
 "provenance":{"source":"growth_journal","event_id":"growth-48-0","event_kind":"conversation",
   "tick":48,"sequence":0,"being_anon":"42bc18cf…","input_hash":"45d5b8e2…","sample_hash":"d0b00db0…",
   "source_file":"journal.jsonl","source_line":1,
   "redaction":{"rules":["r2-name-dictionary"],"dictionary_entries":2,
                "applied_counts":{"r2-name-dictionary":2}}}}
```

The assistant turn is the stored prose with only the name dictionary applied — the prompt template
never touches it.

## 3. Behaviour evidence (integration tests)

`crates/app-api/tests/growth.rs`, 10 tests, all through `Workspace::growth_export`:

| Test | What it pins |
| --- | --- |
| `the_journal_holds_one_line_per_being_row_and_skips_the_rest` | 3 rows → 2 records, `narrative_rows = 3`, `skipped.subject_is_not_a_being = 1` |
| `a_line_has_the_shape_the_training_side_validates` | every field the consumer's validator reads, with the consumer's own key names |
| `the_prose_reaches_the_trainer_verbatim_under_a_deterministic_prompt` | assistant bytes == stored bytes; user line is a pure function of `(tick, name, kind)` |
| `a_world_that_never_narrated_gets_an_empty_journal_and_no_new_database` | `reason = narrative-store-missing` and `narrative.sqlite` still absent (invariant 5) |
| `two_exports_of_one_world_are_byte_identical` | idempotence, both files |
| `the_names_document_carries_every_name_the_journal_could_mention` | the dictionary is a superset of the names in the records |
| `an_unknown_world_is_refused_before_a_directory_is_created` | refusal order: no `growth/` appears |
| `a_request_with_no_world_id_fails_when_nothing_is_on_screen` | single-session rule holds for this command too |
| `the_export_writes_only_under_the_growth_directory` | save index, snapshots and side channel byte-identical; only `growth/` is new (invariant 6) |
| `the_journal_is_ordered_by_tick_then_sequence` | rows appended out of order produce `(48,1),(48,5),(60,0)` (invariant 4) |

## 4. Mutation round — 5/5 KILLED

Driver: `.tmp/growth-mutations.py` (copied into `_mutations/driver.py`). Pristine
`crates/app-api/src/growth.rs` sha256[:16] `fdfa16a96dc17cd1`. Every round restores from the
pristine bytes and verifies them.

| # | Mutation | Verdict | Captured by |
| --- | --- | --- | --- |
| M1 | drop the being filter (`unwrap_or("unknown")`) | KILLED | `the_journal_holds_one_line_per_being_row_and_skips_the_rest` |
| M2 | reverse the journal order | KILLED | `the_journal_is_ordered_by_tick_then_sequence` |
| M3 | replace the verbatim prose with the row's kind | KILLED | `growth::tests::journal_line_escapes_quotes_and_newlines_instead_of_breaking_the_line`, `…writes_the_record_the_consumer_parses` |
| M4 | truncate `being_id` to 16 hex digits | KILLED | `growth::tests::journal_line_writes_the_record_the_consumer_parses` |
| M5 | claim `quality: 1.0` | KILLED | `growth::tests::journal_line_writes_the_record_the_consumer_parses` |

Restore: `M1..M5 restore identical: True`, `post-restore exit = 0`.

### 4.1 The first round was 3/5, and both survivors were real gaps

- **M1 survived** because the driver ran `cargo test -p app-api --lib growth:: --test growth`,
  which makes cargo run only **one** of the two targets. The mutation was caught by the
  integration test, which never executed. Fixed by running the two targets as two invocations.
  Lesson: a mutation round must run the same set of targets the gate runs.
- **M2 survived** because **nothing pinned the order**. Reversing the journal produced a
  byte-identical-repeatable file that the consumer would still accept — and would diff badly. The
  fix was a new test (`narrate_at`, out-of-order rows), not a weaker assertion.

## 5. Gates

All run on a quiet tree, in this order:

```
cargo fmt --all -- --check                                    exit 0
cargo clippy --workspace --all-targets --all-features -D warnings   exit 0
cargo test --workspace --all-targets --no-fail-fast           181 test-result lines / 3265 passed / 0 failed / 8 ignored
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml   41 passed
pnpm -C apps/studio exec tsc --noEmit                         exit 0
pnpm -C apps/studio exec vitest run                           31 files / 428 passed
just verify                                                   exit 0 (python 689 passed, contracts 27, studio 428)
just test-replay                                              exit 0 (16 + 4 passed)
just test-fault-injection                                     exit 0 (result=PASS windows=3/3 repeats=1)
just test-population                                          exit 0 (8 + 3 + 3 passed)
just test-e2e                                                  exit 0 (freshness: ok, ready_in=0.65s)
```

Baselines before this job: 180 test-result lines / 3,246 passed in the workspace, 688 Python tests.

## 6. Deviations

1. **The sub-agent died mid-task.** `growth-writer` delivered `growth.rs`, `layout.rs` and
   `world-store/src/lib.rs`, then ended without a closing message and without `pub mod growth;`, the
   workspace method or the tests. I finished those three pieces. Recorded because "a sub-agent
   delivered this file" is not the same statement as "a sub-agent delivered this job".
2. **I fixed a test the sub-agent left red.** `journal_line_keeps_the_frozen_key_order` asserted
   the needle `{"payload":{"system":`, which can only match if `payload` is the record's first key —
   it never is. Changed to `"payload":{"system":` with a comment saying why the brace was wrong. The
   test had never run: nothing in this job had executed `cargo test -p app-api --lib` before I did.
3. **`just test-python` gained `--basetemp=../../.tmp/pytest-base`.** Not a JOB-0063 change in
   substance, but it sits in the same commit because it blocked the gate. The system temp directory
   held a `pytest-current` junction that could not be read or removed (`Get-Acl` → "Attempted to
   perform an unauthorized operation", `rmdir` → "Access is denied"), and pytest's session teardown
   rotates that junction, so `just verify` exited 1 **after all 689 tests passed** with
   `PermissionError: [WinError 5]`. A gate that fails for reasons outside the tree teaches people to
   ignore it, so the suite now carries its own base. The comment in `justfile` states the reason.
4. **A stale host build was deleted.** `apps/studio/src-tauri/target/debug/studio-host.exe` from
   11:21 (32,557,056 B) sat beside `.tmp/target-main/debug/studio-host.exe` (32,710,656 B) and
   `just test-e2e` refused with `ambiguous-artifact`. The stale directory is a build artifact, not
   source.
5. **`growth.rs` gained the ordering test after the first mutation round**, not before. The gap was
   found by the mutation that survived, which is the point of running them.

## 7. Not verified / known gaps

1. **The `narrative.rs` doc is wrong and stays wrong here.** `crates/world-store/src/narrative.rs:79`
   documents `subject` as hex-encoded; it is base32. The producer decodes base32 correctly, so only
   the comment is wrong — but a comment that lies about a wire format is how the next writer gets it
   wrong.
2. **No `reflection` records.** The consumer accepts `event: "reflection"`; the kernel has no
   producer for one, and this job does not invent a kind to fill the enum.
3. **`quality` is a constant.** `QUALITY_UNASSESSED = 0.5` is an honest placeholder, not a
   measurement. The training side's `0.3` floor and any quality-weighted sampling are therefore
   operating on a constant until some component can score prose.
4. **No UI.** `growth_export` is registered and tested; no studio panel calls it. A user cannot
   export a journal from the app yet.
5. **Journal growth is unbounded relative to the side channel.** The file is rewritten wholesale
   from whatever `narrative.sqlite` holds, and `retention::prune` does not touch the narrative store
   (D-NARR-1 puts prose outside the state). Long runs with a large narrative store will produce a
   correspondingly large journal.
6. **The export is a full re-render every time.** No incremental append, no dirty tracking; the cost
   is proportional to the row count on every call.
7. **Single seed, single small world for the end-to-end proof.** The cross-language run used one
   world with four rows. Nothing exercised a multi-world archive through this producer.

## 8. Capability

CAP-080 (成长记录与训练数据收集) was `部分` with the gap "app-api 侧没有成长事件写入方". That gap is
now closed by `crates/app-api/src/growth.rs` plus a real cross-language proof, but the capability
stays **partial**, because what remains is not cosmetic: no `reflection` producer, a constant
quality, no UI entry, and no bounded journal. The `docs/06` row records `**0063**` in the job column
and the narrowed gap text; the status word does not move.

## 9. Conclusion

The training side had a reader, a validator and a fixture; it now has a producer that writes from a
real world, and the two halves were run against each other in one sitting with matching hashes.
Five mutations are killed by named tests, two of them only after the round exposed a missing test
and a missing test *target*. The remaining gaps are listed above rather than smoothed over.
