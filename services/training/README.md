# worldcreation_training (JOB-0012 slices 1-2, JOB-0034 growth slice, JOB-0038 orchestration slice)

SFT **dataset export**, **being-growth sample collection with redaction and
provenance**, training-job **feasibility planning**, a **dataset health report**,
a **reproducible training config**, a **deterministic hand-off artefact** for an
external trainer, a **progress/cancel state machine**, **crash-recovery state for
an output directory**, and an **honest eval audit that measures only what a file
can prove**. No slice trains: no path in this package starts a process, and
`tests/test_no_spawn.py` enforces that by scanning every module's AST. Nothing in
this package imports a model runtime, a clock, or a third-party library.

Status: CAP-080 (export; the growth-collection half is **partial** — see
[JOB-0034](../../jobs/JOB-0034-training-growth/verification.md)), CAP-112
(plan / dry-run / **measured eval / plan-export / plan-verify / progress /
run-state / eval-audit** — training-side slice **partial**, see
[JOB-0038](../../jobs/JOB-0038-training-orchestration/verification.md)), CAP-110
(dataset report) and CAP-111 (training config) are implemented. The training loop,
the worker pool, the UI and model download remain out of scope.

## Run it

```powershell
Set-Location D:\WorldCreation\services\training
$env:PYTHONIOENCODING = 'utf-8'     # GBK console; CLI output is ASCII anyway
python -m pytest -q
python -m worldcreation_training --help

python -m worldcreation_training export --archive <dir> --out <dir> [--eval-every N]
python -m worldcreation_training plan   --dataset <dir> --base-model <id> [--json]
python -m worldcreation_training run    --dataset <dir> --base-model <id> --out <dir> --dry-run
python -m worldcreation_training eval   --dataset <dir> --adapter <dir>

python -m worldcreation_training report --dataset <dir> [--out <path>] [--json]
python -m worldcreation_training config --dataset <dir> --base-model <id> [--out <path>] [--json]

python -m worldcreation_training plan-export --dataset <dir> --base-model <id> --out <dir> [--json]
python -m worldcreation_training plan-verify --plan <dir-or-json> [--json]
python -m worldcreation_training eval-audit  --dataset <dir> --adapter <dir> [--out <path>] [--json]
python -m worldcreation_training progress    --total-steps N [--step K] [--seconds-per-step S] `
       [--cancel <reason>] [--after-cancel none|acknowledge|advance] [--json]
python -m worldcreation_training run-state   --out <dir> --action inspect|begin|step|checkpoint|finish|abandon `
       --plan <train_plan.json> [--on-interrupt fail|reset|resume] [--step K] [--json]

python -m worldcreation_training growth-export --archive <dir> --out <dir> `
       [--eval-every N] [--anon-salt <text>] [--exported-at <UTC stamp>]
python -m worldcreation_training growth-verify --archive <dir> --dataset <dir> `
       [--anon-salt <text>] [--eval-every N] [--json]
```

No install step is required: `python -m ...` from this directory puts the package
on `sys.path`. Dependencies are the standard library plus `pytest`; PyTorch is
neither required nor imported for anything other than an optional fallback probe.

## Exit codes (contract 4.2)

| code | meaning |
| --- | --- |
| 0 | success (exported, feasible, `DRY RUN OK`, eval placeholder, report written even when it reports problems, config written with no hard gate triggered, `plan-export` written, every `eval-audit` check passed, progress/cancel state printed, run state consistent, resume accepted) |
| 1 | invalid data or config (bad archive, tampered dataset, unknown config key, too few samples for `plan`/`run`, stale `config_hash`, dataset `path` that is not a logical name, tampered plan, a **failed** `eval-audit` check, an advance **after** a cancel, a run state left behind by a process that did not finish) |
| 2 | usage error (missing flag, `eval-every < 2`, unknown budget value, `run` without `--dry-run`, a hyperparameter guardrail, unknown interrupt policy, `--step` outside the plan) |
| 3 | environment unsatisfied (no CUDA device, insufficient VRAM, missing adapter artefact); for `config`, **any** unmet hard gate — `config` still writes its document |

Two deliberate asymmetries (and likewise `growth-verify` and `eval-audit`, below):
`report` exits **0 even
when it finds problems** (finding a leak is a successful check, and the finding is
the payload), while `config` exits **3** on an unmet hard gate but still writes the
document so the run is reproducible once the environment or the dataset is fixed.
For the data gate the two commands differ on purpose: `plan` exits 1
(`dataset-too-small` is a data problem, contract 4.2), `config` exits 3 because
§5.1.2 says an unmet hard gate means 3 and sends the caller to `plan.reason_codes`
for the detail. `growth-verify` is the second kind of gate: exit **1** means the
dataset drifted from its archive, so any script that treats it as advisory is
absorbing tampering. `growth-export` follows the ordinary 0/1/2 mapping.

`eval-audit` follows the same "a finding is a payload" rule as `report`: exit **1**
means a check failed, and the report says which one and with what counts. Exit
**3** is reserved for the one case that must never be answered with a number: the
adapter directory does not exist, so there is nothing to audit. A missing adapter
returning `0` compliance would be a fabricated metric; `tests/test_evalaudit.py`
fails if that ever happens.

`run-state --action begin` is the crash gate. Re-running `begin` on an output
directory whose previous process died exits **1** (`run-state-inconsistent`) and
names the step it stopped at plus both remedies (`--on-interrupt resume` /
`--on-interrupt reset`). Exit **0** with `"action": "resume"` means the run
continued from its checkpoint. Nothing is auto-restarted silently.

## Archive input format

The real world archives are not written yet, so this slice documents the shape it
reads and consumes it defensively. `--archive <dir>` is a world-archive root
(`docs/05` sec. 9.1); every `*.jsonl` below it is scanned recursively, one JSON
object per line:

```json
{"proposal_id": "p-1", "world_id": "<32 hex>", "kind": "being_action",
 "base_tick": 123, "sequence": 7, "accepted": true,
 "content_hash": "<64 hex>",
 "payload_hex": "<36 hex = the frozen 18-byte payload>"}
```

`payload_hex` may be replaced by `{"schema_version": 1, "being_id": "<32 hex>",
"intent": "forage"}`. Both forms are normalised to the frozen layout of
`crates/world-domain/src/proposal.rs` and decoded by the same validating decoder:
byte 0 is the schema version, bytes 1..17 the `u128` being id big-endian, byte 17
the intent code (`idle`=0, `forage`=1, `rest`=2, `move`=3, `socialize`=4). The
top 8 bits of the being id are the entity kind, which must be `being` (4), and
the 120-bit counter must be non-zero. A record that fails any of those checks is
a data error, never a partially parsed sample.

Records of other kinds are skipped and counted in `manifest.skipped.other_kind`;
`accepted == false` records are skipped and counted in `manifest.skipped.rejected`.

## Dataset output (contract 4.1)

`<out>/sft.jsonl` (one sample per line, field order fixed) and
`<out>/manifest.json`.

* `sample_id` is `<world_id>:<tick>:<sequence>` — unique and stable.
* `split` is a pure function of `world_id`:
  `eval` when `int(sha256(world_id)[:8], 16) % eval_every == 0`, so a world never
  straddles train/eval. Default `eval_every = 10` (90/10-ish). If more than one
  world exists and none qualifies, the world with the smallest full
  `sha256(world_id)` becomes `eval`, deterministically; a single-world corpus
  stays entirely in `train`.
* `dataset_hash` is `sha256` of the **UTF-8 bytes of `sft.jsonl`**; two exports of
  the same archive are byte-identical except `exported_at`.
* `manifest.json` records `dataset_hash`, `dataset_hash_algo`,
  `sample_count`, `split_counts`, `worlds`, `content_hashes`, `eval_every`,
  `split_policy`, `accepted_only`, `skipped` and source file/record counts.

## Planning (contract 4.2)

`plan(dataset_dir, *, base_model, budget=None, probe=None) -> TrainPlan` is
read-only: it does not write, does not touch the network, and does not start a
process.

Hard gates, each appended to `TrainPlan.reasons`:

| reason | condition | exit |
| --- | --- | --- |
| `no-cuda-device` | no CUDA device visible to this process | 3 |
| `insufficient-vram` | device VRAM < the job estimate | 3 |
| `dataset-too-small` | fewer than `Budget.min_samples` (100) accepted samples | 1 |

Two extra budget gates exist on top (`exceeds-vram-budget`, `exceeds-time-budget`)
because a job that fits the card can still exceed the caller's declared budget;
those are data/config failures (exit 1). `Budget.min_samples` is deliberately not
a CLI flag, so the 100-sample floor cannot be lowered from the command line.

### How CUDA is probed

Contract 4.2 forbids `plan` from launching a process, which rules out shelling
out to `nvidia-smi`, and PyTorch is not a dependency. The primary probe therefore
talks to the driver in-process through `ctypes`: `nvcuda.dll` / `libcuda.so.1` →
`cuInit`, `cuDeviceGetCount`, `cuDeviceGet`, `cuDeviceTotalMem_v2`,
`cuDeviceGetName`. These calls need no CUDA context and no torch. PyTorch is only
tried as a fallback, and only when it is already importable. If every probe fails
the answer is "no device" — never an exception. `cuMemGetInfo` requires a live
context (error 201 without one), so *free* VRAM is not reported and the gate
compares the estimate against *total* VRAM.

### Test seam

`WORLDCREATION_TRAINING_CUDA` makes the gates reproducible on a machine that does
have a GPU (this one does):

* `none` / `off` / `0` / `false` / `no` — behave as if no device exists;
* `gib:<float>` — simulate a device with that much VRAM;
* unset / `auto` — real probe;
* anything else — usage error (exit 2).

`plan(..., probe=CudaProbe(...))` is the in-process equivalent for unit tests.

### Estimates (heuristics, not measurements)

* parameters come from the model id (`qwen2.5-7b-instruct` → 7.0 billion); ids
  without a `<n>b` token fall back to 7.0;
* peak VRAM ≈ `params_b * 0.55 * 1.18 + batch * seq_len * params_b * 2.2e-5 + 1.0`
  GiB (7 B ≈ 6.17 GiB, 72 B ≈ 54.2 GiB at batch 2 / seq 2048);
* steps = `ceil(samples / (batch * grad_accum)) * epochs`;
* minutes = `steps * (0.55 + 0.045 * params_b) / 60`.

All four are approximations and must be replaced by measurement once a real run
exists.

## `report` — dataset health (contract 5.1.1, CAP-110)

`report(dataset_dir)` is **read-only**: it never edits `sft.jsonl` or
`manifest.json`, and `--json` writes nothing at all. Without `--json` it writes
`<dataset>/dataset_report.json` by default; `--out` overrides (a path with no
suffix, or an existing directory, gets `dataset_report.json` appended). Exit 0
means "the report was produced", including when it reports problems.

The document is a fixed key order: `schema_version`, `dataset_hash`,
`manifest_hash`, `sample_count`, `split_counts`, `kind_counts`, `source`,
`length`, `fractions`, `duplicates`, `leakage`, `warnings`, `units`.

`schema_version` is **2**. Version 1 reported every length as a bare code-point
count under a key that said `*_chars`, which invited exactly one wrong reading:
that a character is what the model spends out of its context window. Every length
is now reported in three units, each named for what it measures:

| unit | key suffix | what it is |
| --- | --- | --- |
| code points | `*_chars` | `len(text)`; what Python indexes |
| UTF-8 bytes | `*_bytes` | `len(text.encode("utf-8"))`; what the file stores |
| estimated tokens | `*_tokens_estimate` | `ceil(ascii_chars / 4) + non_ascii_codepoints` |

`*_tokens_estimate` is an **estimate, never a tokenizer count**. This service is
standard-library only and carries no vocabulary, so an exact tokenizer count is
not available without a runtime dependency. Rather than smuggle an approximation
in under a name like `tokens`, the formula is published in `units.tokens_estimate`
and the word `estimate` is in the key, the block and the warning text. It
over-counts non-ASCII text on purpose (CJK is usually about one token per glyph,
English about four characters per token), which is the safe direction for a "will
this fit" check.

`units` is the last key so that the v1 keys keep their v1 order and meaning; it
carries four strings: `chars`, `bytes`, `tokens_estimate` (the formula) and
`counters` (which counters are in which unit).

* **`p50`/`p95` use nearest-rank**, not interpolation: `index = ceil(p/100 * n) - 1`
  clamped to `[0, n-1]`. For the values `1..=100` that gives `p50 == 50` and
  `p95 == 95`; linear interpolation would give `50.5` and `95.05`, which are not
  even observed sample lengths. `mean` is rounded to 3 decimals.
* `fractions.completion_chars` is `completion_chars / (prompt_chars + completion_chars)`
  per sample (`0.0` when both are empty), then summarised with min/max/mean at 4
  decimals; `fractions.completion_tokens_estimate` is the same share computed in
  estimated tokens. `over_4096_both` / `over_8192_both` count samples where
  **both** sides individually exceed the threshold in **estimated tokens** — a
  sample with a 9000-token prompt and a 5-token completion is long on one side,
  not "both".
* `source.content_hashes` is the sorted distinct list; `content_hash_count` is its
  length, which is what tells you whether the corpus is one world repeated.
* `duplicates.exact_prompt_count` and `exact_prompt_completion_count` count
  **samples** that participate in a duplicate group (three exports of one prompt →
  3, not 1); `distinct_prompt_count` is the number of distinct prompt strings.
* `leakage.worlds_in_both_splits` lists world ids with samples in both `train` and
  `eval`; `clean` is `not worlds_in_both_splits`.

`warnings` uses a **closed set of 8 codes** and a deterministic order (by `code`
ascending, then `count` descending): `split-leakage`, `duplicate-prompts`,
`duplicate-samples`, `empty-completion`, `completion-too-long`,
`prompt-too-long`, `single-world`, `kind-imbalance`.

Adjudications where the contract left room, so they can be reviewed rather than
guessed:

| question | decision |
| --- | --- |
| where does the default report go? | `<dataset>/dataset_report.json` — §5.1.1 names that path explicitly. §5.2's "don't write into the dataset dir" is honoured in the sense that matters: existing files are never touched, and `--json` writes nothing. |
| `completion-too-long` / `prompt-too-long` threshold | `> 8192` **estimated tokens**, matching the `max_seq_len` ceiling; exactly 8192 does not warn. The ceiling is a token budget, so it is not compared against code points (v1 did that and could not fire on CJK text that a real tokenizer would reject). |
| when does `kind-imbalance` fire? | only when at least two kinds exist and one kind owns more than 90% of samples; `count` is the number of minority samples. A single-kind dataset does not warn. |
| `single-world` | fires when `world_count < 2`; `count` is `world_count`. |
| missing `manifest.json` | `load_dataset` tolerates it, but a health report without a manifest cannot state `manifest_hash` or `split_counts` honestly, so `report` fails with `manifest-missing` (exit 1). |

## `config` — reproducible training config (contract 5.1.2, CAP-111)

`config` merges the dataset summary, the frozen SFT/LoRA hyperparameters and the
feasibility estimate into one document with a content address. `--json` prints it
and writes nothing; without `--json` it writes `train_config.json` (into `--out`,
or the current directory).

Frozen defaults: `method = sft-lora`; LoRA `r=16, alpha=32, dropout=0.05`,
targets `q_proj, k_proj, v_proj, o_proj`; training `epochs=3, micro_batch_size=1,
gradient_accumulation_steps=8, learning_rate=2e-4, warmup_ratio=0.03,
max_seq_len=2048, seed=42, bf16=true, gradient_checkpointing=true`. Changing any
of them is a contract change: it needs a README edit *and* a test edit, because
the defaults are asserted verbatim in `tests/test_config.py`.

`dataset.path` is a **logical name** — the dataset directory's own name — never an
absolute path, a drive letter or a backslash. A config file that travels to
another machine must not leak this machine's filesystem layout.

`config_hash` is `sha256` over the UTF-8 bytes of
`json.dumps(<all keys except config_hash>, sort_keys=True, separators=(",",":"), ensure_ascii=False)`.
The field itself is excluded, which the tests prove by recomputing the digest with
`hashlib` directly and by overwriting `config_hash` with garbage: the recomputed
value does not change.

### Hyperparameter guardrails (exit 2, closed code set)

| code | rule |
| --- | --- |
| `bad-lora-rank` | `r` is a power of two in `[1, 256]` |
| `bad-lora-alpha` | `alpha == 2 * r` exactly |
| `bad-lora-dropout` | `0 < dropout < 1` |
| `bad-epochs` | `epochs >= 1` |
| `bad-batch-accum` | `micro_batch_size * gradient_accumulation_steps <= 64` |
| `bad-learning-rate` | `0 < learning_rate <= 1e-3` |
| `bad-max-seq-len` | multiple of 128 and `<= 8192` |
| `bad-seed` | `seed >= 0` — extension: `--seed` is a real flag and needs an error path |
| `bad-warmup-ratio` | `0 <= warmup_ratio <= 1` — extension, same reason |
| `bad-lora-target-modules` | non-empty, plain module names — extension for future flags |
| `bad-training-flag` | `bf16` / `gradient_checkpointing` must be booleans — extension |

The last four are documented extensions: the contract's seven rules cover the
numerical knobs, but the CLI exposes `--seed` and `--warmup-ratio` too, and a
silent clamp would be worse than a refusal.

### Hard gates

`config` reuses the planning gates. An unmet gate does **not** suppress the
document — it is still written, with `plan.reason_codes` naming the gate, and the
exit code is `3` for every gate (§5.1.2 reads "遇到硬门不满足时…退出码为 3"),
including `dataset-too-small`; `plan` itself keeps §4.2's mapping for that gate
(exit 1). Read `reason_codes` to tell an environment problem from a data problem.

## `run --dry-run`

Generates `train_config.json` (whitelisted keys, range-checked), writes it
atomically (temp file → fsync → `os.replace`), prints `DRY RUN OK` and exits 0.
An infeasible plan prints the plan and writes nothing. `run` without `--dry-run`
is refused with exit 2 — this slice has no code path that trains.

## `eval` — a measurement, not a placeholder

`eval` reads `sft.jsonl` and the adapter directory and reports four families of
**counts**: schema and completion-format conformance, exact duplicates (including
eval rows that repeat a train row), redaction residue, and length distributions.
Every number is a count of bytes that were read, or a ratio of two counts.

It is not a score, and the document says so twice: the first two output lines are
the title and the disclaimer (both pinned by `tests/test_cli.py`), and the
`measured` block splits what was counted from what was **not**:

| key | meaning |
| --- | --- |
| `measured.status` | `measured` — the block is present, not a placeholder |
| `measured.fields` | the exact field paths this document did count (`MEASURED_FIELDS`) |
| `measured.not_measured` | one `{metric, reason}` per metric that was **not** computed — `loss`, `perplexity`, `accuracy`, `bleu`, `adapter-quality` |

Those five need a model runtime, which this package may not import
(`tests/test_no_spawn.py` keeps it that way), so they are reported as absent with
their reason instead of as `0`. `validate_eval_report` refuses a document whose
`not_measured` list was emptied or whose reasons were stripped, so the absence
cannot be quietly edited away.

The metric **names** appear only in the JSON document. The text output reports
the count (`not_measured 5 metrics: ...`) because an older assertion in
`tests/test_cli.py` forbids those words on the console — that assertion was not
weakened to make room for this block.

## `plan-export` — the artefact an external trainer can be handed (CAP-112)

`config` proves a *document* is reproducible; `plan-export` proves a *run* is
reproducible. It writes three files into `--out`:

| file | content |
| --- | --- |
| `train_plan.json` | the whole plan: base model, logical dataset name + `dataset_hash` + split counts, LoRA knobs, the training block, the step schedule, the estimate, and `plan_hash` |
| `trainer_command.json` | an `accelerate launch … train_sft.py --plan train_plan.json …` **draft**, bound to the same `plan_hash`, plus `cwd` and the files the trainer is expected to produce |
| `peft_config.json` | a `LORA`/`CAUSAL_LM` draft mirroring `train_plan.json`'s LoRA block |

Every number in `train_plan.json` is derived from the dataset files and the knobs;
there is **no clock and no absolute path** in any of the three documents, which is
what makes two runs byte-identical. `tests/test_artifact.py` checks both (regex for
a date, AST for a `time`/`datetime`/`calendar`/`zoneinfo` import) and compares the
bytes of two independent runs.

The schedule is arithmetic a reader can redo:

```text
steps_per_epoch = ceil(train_samples / (micro_batch_size * gradient_accumulation_steps))
total_steps     = steps_per_epoch * epochs
warmup_steps    = floor(total_steps * warmup_ratio)
```

It counts the **train split only** — counting all samples (as an early draft did)
inflates the schedule and is caught by
`tests/test_artifact.py::test_a_dataset_without_train_samples_cannot_be_planned`.

`plan_hash` is SHA-256 over the canonical JSON of the document minus `plan_hash`
itself (`sort_keys`, `separators=(",", ":")`, UTF-8). It is not a signature; it
proves the document did not change after it was written, which is exactly what
`plan-verify` needs.

**This command starts nothing.** `trainer_command.json` is a *draft for a host
process to run*; `tests/test_no_spawn.py` proves no path in the package can spawn
anything, and `_cmd_plan_export` writes files only.

## `plan-verify` — attest an artefact directory

Re-reads `train_plan.json`, recomputes `plan_hash`, and checks that
`trainer_command.json` and `peft_config.json` carry the same `plan_hash`. Exit 0
with `PLAN VERIFY OK`; exit 1 with a mismatch list (`peft_config.json:plan-hash-mismatch`,
`trainer_command.json:missing`, …) when the directory is stale or partial. Use it
before handing a directory to a trainer: a stale draft means the trainer would run
a schedule the plan does not describe.

## `progress` — the progress/cancel state machine, as a state machine

Phases: `pending → running → (cancelling → cancelled | completed | failed)`. The
ETA is `remaining_steps * seconds_per_step` where the caller supplies
`--seconds-per-step`; with none, the ETA is `null`, because a clock-derived ETA
written into a document is a lie the moment it is read. There is no `time` import
in `progress.py` and `tests/test_progress.py` proves it by AST.

A cancel is **one-way and idempotent**: `request_cancel()` returns `True` the first
time and `False` afterwards, and `advance()` refuses with exit 1
(`progress-cancelled`) once a cancel is requested. That refusal is the whole point:
a cancel that a later `advance()` can ignore is a hint, not a cancel.
`M2` in `jobs/JOB-0038-training-orchestration/run_mutations.py` is exactly that
regression, and 11 tests catch it.

## `run-state` — crash and interrupt recovery for an output directory

`--out <dir>` holds three files: `run_state.json` (phase, step, `plan_hash`,
`interruptions`, self-hash), `checkpoint.json` (step + payload + `payload_hash`),
and `run.lock` (exclusive-create lock, so two processes cannot both own a run).

`--action begin` is the recovery decision:

| previous state | `--on-interrupt fail` (default) | `--on-interrupt resume` | `--on-interrupt reset` |
| --- | --- | --- | --- |
| none | fresh run (exit 0) | fresh run (exit 0) | fresh run (exit 0) |
| terminal `completed` | exit 1 `run-state-completed` | same | same |
| unfinished (a killed process) | exit 1 `run-state-inconsistent`, naming the step and both remedies | continue from the checkpoint, `interruptions += 1` (exit 0) | discard and start fresh (exit 0) |
| stale lock only | exit 1 `run-state-locked` | same | start fresh (exit 0) |

`resume` without a usable checkpoint is refused (`run-state-checkpoint-mismatch`),
as is a checkpoint from another `plan_hash`. Nothing is silently restarted:
`tests/test_runstate.py` kills a **real child process** (`Popen` + `kill()`), then
asserts the next `begin` is refused, that resume continues from the recorded step,
and that the kill window *between* lock acquisition and state write also surfaces
as an error rather than as a fresh run.

## `eval-audit` — an honest eval: counts, not scores

`eval` says it produces nothing. `eval-audit` produces the numbers a file can
actually prove, and refuses to produce anything else:

| check | what it counts |
| --- | --- |
| `adapter-present` | the adapter directory exists and which expected files are there (digest over path+SHA-256) |
| `completion-format` | eval-split completions that parse as the frozen 18-byte `being_action` shape, exact key tuple, 32-hex being id, 36-hex decodable payload, intent name matching its code |
| `eval-split-nonempty` | eval rows present at all |
| `length-coverage` | eval completion char lengths inside the train split's `[min, max]`, as a ratio of two counts |
| `redaction-residue` | `r3-email` / `r4-url` / `r5-filesystem-path` / `r7-secret-token` matches in prompt+completion |

Every value is a **count or a ratio of two counts**. There is no loss, no
perplexity, no accuracy, no BLEU, because computing those needs a model runtime
this package may not import; `tests/test_evalaudit.py` asserts those words never
appear in the output. An unmeasured distribution reports `null`, never `0`
(`test_an_empty_split_reports_null_lengths_never_zero`), and a document that claims
a measured `0` for an empty split is refused by `validate_eval_audit`.

The one case that must never become a number is a missing adapter: it exits **3**
with `adapter-missing`. `M1` in the job's mutation harness makes that return zeros
instead, and three tests go red.

## `growth-export` — growth records to redacted, traceable samples (CAP-080)

The second half of CAP-080: turning a **being-growth journal** into SFT samples.
It is a separate command and a separate output pair on purpose — `dataset.py`'s
`sft.jsonl`/`manifest.json` shape is frozen by contract 4.1, and widening a frozen
seam is not a decision one job may take alone.

### Input

`--archive <dir>` is scanned recursively for `*.jsonl` plus one optional
`names.json` at its root. Every line is one growth event:

```json
{"event_id":"conv-1","world_id":"<32 hex>","kind":"being_growth","tick":100,
 "sequence":0,"being_id":"<32 hex>","event":"conversation",
 "payload":{"system":"...","user":"...","assistant":"...","quality":0.62}}
```

`names.json` is the redaction dictionary the exporting world owns:

```json
{"schema_version":1,"worlds":{"<world_id>":{"being_names":["..."],
  "place_names":["..."],"world_name":"..."}}}
```

`event` is `conversation` or `reflection` (`level_up`, `trait_evolution` and
`self_summary` are recognised and skipped with a counter, not an error). Both
records and `names.json` are **not yet produced by any Rust crate**; the writer is
the app-api side of CAP-080 and is out of this job's scope. Treat the format as a
proposal until `crates/app-api` emits it.

### Output

`<out>/growth_samples.jsonl` — one sample per line, keys in frozen order
`schema_version, world_id, sample_id, split, kind, messages, provenance`.
`<out>/growth_manifest.json` — counts, hashes, the redaction report, and the split
and anonymity policies. Both are written atomically and are byte-identical across
runs because **nothing in this path reads the clock**.

### Redaction (7 rules, closed set)

`r1-field-allowlist` drops any payload field outside the per-event allowlist;
`r2-name-dictionary` replaces known being/place/world names with `[being]`,
`[place]`, `[world]` (longest match first, being beats place on a tie);
`r3-email`, `r4-url`, `r5-filesystem-path`, `r6-opaque-id` (32/64 hex),
`r7-secret-token` replace their matches with a typed placeholder. Redaction is
**lossy and idempotent**: running it twice gives the same text, and a placeholder
is never re-redacted. There is no reverse map, and `RedactionOutcome` carries only
`(text, applied)` — `tests/test_redact.py` asserts that shape so a mapping cannot
be added later without a deliberate test edit.

### Provenance and tamper evidence

Every sample carries `provenance` with `source`, `event_id`, `event_kind`, `tick`,
`sequence`, `being_anon`, `input_hash`, `input_hash_algo`, `sample_hash`,
`sample_hash_algo`, `source_file`, `source_line`, `redaction`. Two hashes do the
work:

* `input_hash` = SHA-256 over canonical JSON (`sort_keys`, `(",",":")`, UTF-8) of
  the world id, event id/kind, tick, sequence, `being_anon` and the **redacted**
  generation input fields. Hashing the redacted text keeps the digest from being a
  name-guessing oracle.
* `sample_hash` = SHA-256 over canonical JSON of
  `{schema_version, world_id, sample_id, split, kind, messages}` — provenance is
  excluded so the hash can be recomputed from the artifact alone.

`being_anon` is `sha256("wc-growth-1|" + world_id + "|" + being_id + "|" + salt)[:32]`
over the 128-bit being id, never the name; bytes are invariant under a rename, and
changing `--anon-salt` changes them. The salt is caller input and is **never
written** to any artifact.

`growth-verify` re-derives the whole export from the archive and reports
`manifest_present, manifest_schema, dataset_hash, sample_ids_unique, sample_hash,
input_hash_binding, rederived_bytes_equal`. Exit 0 means every check passed; exit 1
means drift, with one `failure <code> <sample_id> :: <detail>` line per finding
(codes are a closed set: `content-mismatch`, `input-hash-mismatch`,
`manifest-count-mismatch`, `manifest-hash-mismatch`, `manifest-missing`,
`manifest-schema`, `missing-sample`, `sample-hash-mismatch`, `unknown-sample`).

Memory is bounded, not proportional to the dataset: `growth_samples.jsonl` is read
in `VERIFY_READ_CHUNK` (64 KiB) pieces, twice (once to hash every byte, once to
compare row by row), and the archive side is indexed into a private SQLite database
in the system temp directory rather than loaded. Peak heap stays at one chunk plus
one index batch whatever the file size; disk costs about one dataset's worth, and
the directory is removed even when verification raises. The index is why a
*reordered* file is still compared row by row: the join is a key lookup, not a
merge over adjacent lines, so no row escapes the checks because of where it sits.
A file whose rows are not in the exporter's `(world_id, tick, event_id)` order is
additionally reported as `content-mismatch`, because the exporter cannot write one
that way.

Reproduce the evidence: `python jobs/JOB-0034-training-growth/demo_growth_export.py`
from the repository root (writes under `jobs/JOB-0034-training-growth/_demo/`).

## Not implemented / unverified

* No training and no adapter: no code path starts a process, so nothing here has
  ever produced a checkpoint or an adapter.
* No real world archive exists yet; the fixtures used for the end-to-end checks are
  synthetic (`.tmp/t1-fixture`, `.tmp/t2-fixture`, not part of the repository).
  The one fixture that **is** in the repository,
  `tests/fixtures/growth_archive_from_api/`, carries a `PROVENANCE.json` with
  `synthetic: true`; both archive readers hand it back on the scan, and both
  exporters (`export_dataset`, `export_growth_dataset`) refuse a synthetic
  archive with `synthetic-input` (exit 1) unless the caller passes an explicit
  `allow_synthetic=True`, which only tests do. A marker that exists but is
  malformed is an error, never a silent accept: a broken label would otherwise
  read as "labelled".
* `train_plan.json` + `trainer_command.json` + `peft_config.json` are **drafts for
  a host process**, not a working integration: `train_sft.py` does not exist in this
  repository, the `accelerate`/`peft` argv has never been executed, and no trainer
  has consumed these files. The estate that runs them is out of this job.
* Site package reachability is by `--out`, `--dataset`, `--adapter` and `--plan`
  only: the dataset path inside the artefact is a **logical name** (a directory
  basename), so a trainer must be told the real root separately. That is the
  docs/02 §4.1 rule 9 boundary, not an omission.
* VRAM/time estimates are unmeasured heuristics — `train_config.json` and
  `train_plan.json` record them so a real run can be compared against them, but
  nothing verifies them.
* Free-VRAM detection needs a CUDA context; only total VRAM is used.
* Sample quality of the exported prompts/completions is unjudged — that needs a
  real archive and a human read.
* `report` cannot count real tokens. It reports code points (`*_chars`), UTF-8
  bytes (`*_bytes`) and a **documented estimate** (`*_tokens_estimate`,
  `ceil(ascii_chars / 4) + non_ascii_codepoints`), and says so in the document's
  `units` block. An exact count needs the model's vocabulary — a runtime
  dependency this service deliberately does not have — so the estimate is not a
  measurement: it over-counts non-ASCII text, and it is the wrong number to use
  for anything but a "will this fit the window" check.
* `config_hash` proves the *document* is unchanged; it says nothing about whether
  the base-model weights are. Weight provenance and model cards are out of scope.
  `plan_hash` has the same limit, plus one more: it covers the dataset *hash* and
  the knobs, so a trainer that ignores the schedule is undetectable from here.
* `progress` is a state machine whose step number is either **measured** (from
  `--out`/`run_state.json`) or a **caller claim** (`--total-steps`), and the
  document says which. Its ETA is `remaining_steps * seconds_per_step` with a
  caller-supplied cost, so with no `--seconds-per-step` it is `null`. What it
  cannot measure is now machine-readable too: `not_measured` lists
  `elapsed-seconds`, `throughput-samples-per-second`, `eta_seconds` and
  `samples-processed`, each with its reason (no instant is recorded anywhere, and
  `progress.py` may not import a wall-clock module).
* `run-state` records what a *host* process reports. Because this package never
  spawns a trainer, nothing here can tell a graceful exit from a crash except by
  the absence of a `finish`; a trainer that dies after `finish` looks completed.
* `eval-audit`'s compliance and coverage numbers say nothing about quality. A
  well-formatted, in-distribution completion can be meaningless, and the audit
  cannot tell. Its `length_distribution` is in **code points**
  (`completion_chars`, `overlong_chars`) like `report`'s v1 output: `length-coverage`
  is unit-free because both sides are measured the same way, but `overlong_chars`
  is a character threshold, not the token budget `report` now checks. `r1`-allow-list
  and `r2`-dictionary redaction are **not** covered
  (they need inputs the audit does not have), so a leaked name in a shape no
  pattern covers is invisible here.
* The growth journal format and `names.json` are **this job's proposal**, not a
  contract: no Rust crate writes them yet, so `growth-export` has never consumed a
  real world's records (CAP-080 is partial for that reason).
* Redaction is pattern-based, so it cannot catch an identifier that appears in a
  shape no rule covers (a nickname, a transliteration, an unlisted dialect). The
  `names.json` dictionary is the primary control; the regexes are a backstop.
  Redaction quality on real prose is unjudged — it needs a human read.
* `input_hash` binds the *redacted* input, so two worlds whose only difference is
  an unlisted name hash the same. That is deliberate (a raw-text digest is a
  guess-verifier) and is also its limit: the hash proves the sample matches its
  archive, not that the archive was complete.
* `growth-verify` proves the file was not edited after export relative to the
  archive it is given. Pointing it at a *different* archive is detected only
  because the re-derivation differs; there is no archive signing key.