"""Materialise a training plan as a deterministic, hand-off artefact (CAP-112).

``config`` and ``plan`` answer two questions: *what would run* and *can this
machine run it*. Neither of them produces something an external trainer can be
handed. This module does: one JSON plan plus two drafts (a PEFT/LoRA
configuration and an ``accelerate launch`` argv array) that a **host** process may
execute. Nothing here executes anything -- ``tests/test_no_spawn.py`` keeps that
true by scanning the AST of every module in this package.

Determinism
-----------

The artefact is a pure function of ``(dataset directory, base model, knobs)``:

* no timestamp, no host name, no absolute path, no environment probe;
* ``dataset.name`` is the directory's logical name (the same rule
  :func:`worldcreation_training.config.logical_dataset_name` applies), so moving
  the dataset does not change a byte;
* every float is rounded by a frozen rule and every ordering is explicit;
* ``plan_hash`` is the SHA-256 of the canonical JSON of the document without the
  ``plan_hash`` field (sorted keys, ``(",", ":")`` separators, UTF-8), the same
  construction ``config_hash`` uses.

Two invocations on the same inputs therefore produce byte-identical files. That
is a test (``tests/test_artifact.py``), not an aspiration.

Machine state is deliberately **absent** from the artefact
-----------------------------------------------------------

``config`` records the hard gates it observed (``no-cuda-device`` and friends)
because it is about *this* machine. The artefact is about *the run*: if it
carried the probe result, the same dataset and model would hash differently on a
laptop and a workstation, and "same input -> same bytes" would be false across
machines. The split is intentional:

======  ==========================================  ==========================
command what it answers                             machine-dependent?
======  ==========================================  ==========================
plan    can this machine run the job?               yes (probe, gates)
config  what exactly would run, with a config_hash  yes (gates in ``plan``)
plan-export / this module: hand this to a trainer   **no**
======  ==========================================  ==========================

Schedule arithmetic
-------------------

``steps_per_epoch`` counts **train-split** samples only: eval-split rows are not
optimised on, and counting them would overstate the step count by the eval share.
``total_steps = steps_per_epoch * epochs``. ``warmup_steps`` and the two "every N
steps" values are derived from ``total_steps`` with stated rules rather than
rounded by hand:

* ``warmup_steps = floor(total_steps * warmup_ratio)`` -- it may legitimately be
  ``0`` for a short run, and writing ``0`` is honest where bumping it to ``1``
  would misreport the schedule that will actually be executed;
* ``eval_every_steps = checkpoint_every_steps = max(1, steps_per_epoch)`` -- one
  eval sweep and one checkpoint per epoch.

A plan with zero trainable samples is refused (``no-train-samples``): it cannot
be handed to a trainer, and emitting ``total_steps: 0`` would invite a caller to
"train" on nothing.
"""

from __future__ import annotations

import hashlib
import json
import math
import os
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .config import METHOD, TrainKnobs, logical_dataset_name
from .dataset import DatasetSummary, load_dataset
from .errors import DataError, UsageError
from .plan import (
    Budget,
    arithmetic_check,
    estimate_minutes,
    estimate_params_billions,
    estimate_vram_gib,
)

#: Schema of every file this module writes. A change is a contract change.
ARTIFACT_SCHEMA_VERSION = 1

#: The three files, in the order they are written and reported.
PLAN_NAME = "train_plan.json"
INVOCATION_NAME = "trainer_command.json"
PEFT_NAME = "peft_config.json"
ARTIFACT_NAMES = (PLAN_NAME, INVOCATION_NAME, PEFT_NAME)

#: The entry point the argv draft runs. It lives in the host, not in this
#: package: ``worldcreation_training`` ships plans, never a trainer.
TRAINER_ENTRYPOINT = "train_sft.py"

#: Single-process by default. Distributed launch is a later slice; writing it as
#: a constant keeps the artefact independent of the machine's device count.
WORLD_SIZE = 1

CREATED_BY = {"tool": "worldcreation-training", "schema_version": ARTIFACT_SCHEMA_VERSION}

PLAN_KEYS = (
    "schema_version",
    "plan_hash",
    "base_model",
    "dataset",
    "method",
    "lora",
    "training",
    "schedule",
    "estimate",
    "created_by",
)
DATASET_KEYS = ("name", "dataset_hash", "sample_count", "split_counts")
SCHEDULE_KEYS = (
    "micro_batch_size",
    "gradient_accumulation_steps",
    "effective_batch_size",
    "world_size",
    "steps_per_epoch",
    "total_steps",
    "warmup_steps",
    "eval_every_steps",
    "checkpoint_every_steps",
)
ESTIMATE_KEYS = (
    "params_billions",
    "estimated_vram_gib",
    "estimated_step_seconds",
    "estimated_total_hours",
)
INVOCATION_KEYS = (
    "schema_version",
    "plan_hash",
    "argv",
    "cwd",
    "entrypoint",
    "produces",
    "note",
)
PEFT_KEYS = (
    "schema_version",
    "plan_hash",
    "peft_type",
    "task_type",
    "base_model",
    "r",
    "lora_alpha",
    "lora_dropout",
    "target_modules",
    "bias",
)

#: Closed set of codes this module can raise (or re-raise from its validators).
ARTIFACT_CODES = (
    "base-model",
    "dataset-path-not-logical",
    "no-train-samples",
    "plan-document",
    "plan-document-missing",
    "plan-hash-mismatch",
    "plan-path-not-logical",
)

#: What a completed run is expected to leave behind. Copied into the argv draft
#: so the host knows what to look for instead of guessing a filename.
PRODUCES = ("adapter_config.json", "adapter_model.safetensors")

#: The invocation note is printed into the artefact, not just the docstring: a
#: reader of ``trainer_command.json`` must not think this package ran it.
INVOCATION_NOTE = (
    "draft only: worldcreation-training writes this argv and never executes it; "
    "the host is responsible for spawning a trainer"
)


def _is_hex(value: Any, width: int) -> bool:
    return (
        isinstance(value, str)
        and len(value) == width
        and all(character in "0123456789abcdef" for character in value)
    )


def _logical_name(value: Any, *, field_name: str) -> None:
    """Reject anything path-like in a field that must be a logical name."""
    if (
        not isinstance(value, str)
        or not value
        or value in {".", ".."}
        or any(character in value for character in (":", "/", "\\"))
        or value.startswith("/")
    ):
        raise DataError(
            f"train-plan: {field_name} must be a logical name (no drive, no "
            f"separator, not absolute), found {value!r}",
            code="plan-path-not-logical",
        )


# --- hashing ----------------------------------------------------------------


def compute_plan_hash(document: dict[str, Any]) -> str:
    """SHA-256 of the canonical JSON of every key except ``plan_hash``.

    Same construction as ``config_hash``: excluding the digest before dumping is
    what makes it well defined, and the exclusion also applies when the caller
    passes a finished document.
    """
    body = {key: value for key, value in document.items() if key != "plan_hash"}
    encoded = json.dumps(
        body, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


# --- schedule ---------------------------------------------------------------


def steps_per_epoch(train_samples: int, *, micro_batch_size: int, gradient_accumulation_steps: int) -> int:
    """Optimizer steps in one epoch: ``ceil(train_samples / effective_batch)``.

    Only train-split samples count (see the module docstring). Zero samples give
    zero steps rather than a division error; the caller refuses such a plan.
    """
    effective = micro_batch_size * gradient_accumulation_steps
    if effective < 1:
        raise UsageError("train-plan: effective batch size must be >= 1", code="base-model")
    if train_samples <= 0:
        return 0
    return -(-train_samples // effective)


def warmup_steps_for(total_steps: int, warmup_ratio: float) -> int:
    """``floor(total_steps * warmup_ratio)`` -- may be 0, and 0 is written as 0."""
    if total_steps <= 0:
        return 0
    return int(math.floor(total_steps * float(warmup_ratio)))


def _estimate_budget(knobs: TrainKnobs) -> Budget:
    """A :class:`Budget` carrying only the fields the estimators read."""
    return Budget(
        epochs=knobs.epochs,
        batch_size=knobs.micro_batch_size,
        grad_accum=knobs.gradient_accumulation_steps,
        max_seq_len=knobs.max_seq_len,
        learning_rate=float(knobs.learning_rate),
        lora_rank=knobs.r,
        lora_alpha=knobs.alpha,
        lora_dropout=float(knobs.dropout),
        seed=knobs.seed,
    )


# --- building ---------------------------------------------------------------


@dataclass(frozen=True)
class PlanArtifact:
    """A produced plan plus everything a caller needs to report on it.

    ``files`` holds the rendered bytes of all three artefacts keyed by filename,
    so writing and hashing share one source of truth: what was hashed is exactly
    what is written.
    """

    document: dict[str, Any]
    files: dict[str, bytes]
    dataset: DatasetSummary
    knobs: TrainKnobs

    @property
    def plan_hash(self) -> str:
        return str(self.document["plan_hash"])

    @property
    def total_steps(self) -> int:
        return int(self.document["schedule"]["total_steps"])


def _render(document: dict[str, Any]) -> bytes:
    """Stable JSON text: ``indent=2``, ASCII, trailing newline, frozen key order."""
    return (json.dumps(document, ensure_ascii=True, indent=2) + "\n").encode("utf-8")


def build_plan(
    dataset_dir: Path | str,
    *,
    base_model: str,
    knobs: TrainKnobs | None = None,
) -> PlanArtifact:
    """Build the plan document and its two drafts. Never starts anything.

    Read-only with respect to the dataset. Raises :class:`UsageError` (exit 2) for
    a bad invocation and :class:`DataError` (exit 1) when the dataset cannot
    describe a runnable job.
    """
    if not isinstance(base_model, str) or not base_model.strip():
        raise UsageError("train-plan: base_model must be a non-empty string", code="base-model")
    if len(base_model.strip()) > 160:
        raise UsageError("train-plan: base_model is too long (max 160)", code="base-model")

    effective = knobs or TrainKnobs()
    effective.validate()
    summary = load_dataset(dataset_dir)
    name = logical_dataset_name(dataset_dir)

    train_samples = int(summary.split_counts.get("train", 0))
    per_epoch = steps_per_epoch(
        train_samples,
        micro_batch_size=effective.micro_batch_size,
        gradient_accumulation_steps=effective.gradient_accumulation_steps,
    )
    if per_epoch < 1:
        raise DataError(
            "train-plan: no train-samples: the dataset has no train-split sample, so "
            "there is nothing an optimizer could step on",
            code="no-train-samples",
        )
    total_steps = per_epoch * effective.epochs
    warmup = warmup_steps_for(total_steps, effective.warmup_ratio)

    params_billions = estimate_params_billions(base_model.strip())
    budget = _estimate_budget(effective)
    vram_gib = arithmetic_check(estimate_vram_gib(params_billions, budget))
    minutes = arithmetic_check(estimate_minutes(total_steps, params_billions))
    step_seconds = arithmetic_check(minutes * 60.0 / total_steps)

    hashed_part: dict[str, Any] = {
        "schema_version": ARTIFACT_SCHEMA_VERSION,
        "base_model": base_model.strip(),
        "dataset": {
            "name": name,
            "dataset_hash": summary.dataset_hash,
            "sample_count": summary.sample_count,
            "split_counts": {
                "train": train_samples,
                "eval": int(summary.split_counts.get("eval", 0)),
            },
        },
        "method": METHOD,
        "lora": {
            "r": effective.r,
            "alpha": effective.alpha,
            "dropout": effective.dropout,
            "target_modules": list(effective.target_modules),
        },
        "training": {
            "epochs": effective.epochs,
            "micro_batch_size": effective.micro_batch_size,
            "gradient_accumulation_steps": effective.gradient_accumulation_steps,
            "learning_rate": effective.learning_rate,
            "warmup_ratio": effective.warmup_ratio,
            "max_seq_len": effective.max_seq_len,
            "seed": effective.seed,
            "bf16": effective.bf16,
            "gradient_checkpointing": effective.gradient_checkpointing,
        },
        "schedule": {
            "micro_batch_size": effective.micro_batch_size,
            "gradient_accumulation_steps": effective.gradient_accumulation_steps,
            "effective_batch_size": (
                effective.micro_batch_size * effective.gradient_accumulation_steps
            ),
            "world_size": WORLD_SIZE,
            "steps_per_epoch": per_epoch,
            "total_steps": total_steps,
            "warmup_steps": warmup,
            "eval_every_steps": max(1, per_epoch),
            "checkpoint_every_steps": max(1, per_epoch),
        },
        "estimate": {
            "params_billions": params_billions,
            "estimated_vram_gib": round(vram_gib, 2),
            "estimated_step_seconds": round(step_seconds, 6),
            "estimated_total_hours": round(minutes / 60.0, 6),
        },
        "created_by": dict(CREATED_BY),
    }

    document: dict[str, Any] = {"schema_version": hashed_part["schema_version"]}
    document["plan_hash"] = compute_plan_hash(hashed_part)
    for key in PLAN_KEYS:
        if key in ("schema_version", "plan_hash"):
            continue
        document[key] = hashed_part[key]

    validate_plan_document(document)

    invocation = _build_invocation(document)
    peft = _build_peft(document)
    files = {
        PLAN_NAME: _render(document),
        INVOCATION_NAME: _render(invocation),
        PEFT_NAME: _render(peft),
    }
    return PlanArtifact(document=document, files=files, dataset=summary, knobs=effective)


def _build_invocation(plan: dict[str, Any]) -> dict[str, Any]:
    """An ``accelerate launch`` argv draft bound to this plan's hash."""
    schedule = plan["schedule"]
    argv = [
        "accelerate",
        "launch",
        "--num_processes",
        str(schedule["world_size"]),
        "--mixed_precision",
        "bf16" if plan["training"]["bf16"] else "no",
        TRAINER_ENTRYPOINT,
        "--plan",
        PLAN_NAME,
        "--dataset",
        plan["dataset"]["name"],
        "--output-dir",
        "output",
        "--seed",
        str(plan["training"]["seed"]),
    ]
    return {
        "schema_version": ARTIFACT_SCHEMA_VERSION,
        "plan_hash": plan["plan_hash"],
        "argv": argv,
        "cwd": ".",
        "entrypoint": TRAINER_ENTRYPOINT,
        "produces": list(PRODUCES),
        "note": INVOCATION_NOTE,
    }


def _build_peft(plan: dict[str, Any]) -> dict[str, Any]:
    """A ``peft.LoraConfig``-shaped draft (field names follow ``peft``)."""
    lora = plan["lora"]
    return {
        "schema_version": ARTIFACT_SCHEMA_VERSION,
        "plan_hash": plan["plan_hash"],
        "peft_type": "LORA",
        "task_type": "CAUSAL_LM",
        "base_model": plan["base_model"],
        "r": lora["r"],
        "lora_alpha": lora["alpha"],
        "lora_dropout": lora["dropout"],
        "target_modules": list(lora["target_modules"]),
        "bias": "none",
    }


# --- validation -------------------------------------------------------------


def validate_plan_document(document: Any) -> None:
    """Check the frozen shape, the hash's self-consistency and every logical name.

    This is the safety net for *our own* output: a document that lost its hash
    binding, shipped an absolute path or carried a timestamp must fail loudly at
    write time instead of being handed to a trainer.
    """
    if not isinstance(document, dict):
        raise DataError("train-plan: document must be a JSON object", code="plan-document")
    missing = [key for key in PLAN_KEYS if key not in document]
    if missing:
        raise DataError(f"train-plan: missing keys {missing}", code="plan-document-missing")
    unknown = sorted(set(document) - set(PLAN_KEYS))
    if unknown:
        raise DataError(
            f"train-plan: unknown keys {unknown} (allowed: {list(PLAN_KEYS)})",
            code="plan-document",
        )

    if not _is_hex(document["plan_hash"], 64):
        raise DataError("train-plan: plan_hash must be 64 lower-case hex", code="plan-document")
    expected = compute_plan_hash(document)
    if document["plan_hash"] != expected:
        raise DataError(
            "train-plan: plan_hash does not match the document "
            f"(expected {expected}); the artefact was edited after it was produced",
            code="plan-hash-mismatch",
        )

    dataset = document["dataset"]
    if not isinstance(dataset, dict):
        raise DataError("train-plan: dataset must be an object", code="plan-document")
    missing = [key for key in DATASET_KEYS if key not in dataset]
    if missing:
        raise DataError(f"train-plan: dataset is missing {missing}", code="plan-document-missing")
    _logical_name(dataset["name"], field_name="dataset.name")
    if not _is_hex(dataset["dataset_hash"], 64):
        raise DataError("train-plan: dataset.dataset_hash must be 64 hex", code="plan-document")

    schedule = document["schedule"]
    if not isinstance(schedule, dict):
        raise DataError("train-plan: schedule must be an object", code="plan-document")
    missing = [key for key in SCHEDULE_KEYS if key not in schedule]
    if missing:
        raise DataError(f"train-plan: schedule is missing {missing}", code="plan-document-missing")
    total = schedule["total_steps"]
    if not isinstance(total, int) or isinstance(total, bool) or total < 1:
        raise DataError(
            "train-plan: schedule.total_steps must be an integer >= 1, so a progress "
            f"state machine has a known denominator, found {total!r}",
            code="plan-document",
        )
    if schedule["warmup_steps"] > total:
        raise DataError("train-plan: warmup_steps exceeds total_steps", code="plan-document")

    estimate = document["estimate"]
    if not isinstance(estimate, dict):
        raise DataError("train-plan: estimate must be an object", code="plan-document")
    missing = [key for key in ESTIMATE_KEYS if key not in estimate]
    if missing:
        raise DataError(f"train-plan: estimate is missing {missing}", code="plan-document-missing")

    if document["method"] != METHOD:
        raise DataError(f"train-plan: method must be {METHOD!r}", code="plan-document")
    created_by = document["created_by"]
    if not isinstance(created_by, dict) or tuple(created_by) != ("tool", "schema_version"):
        raise DataError(
            "train-plan: created_by must be exactly ['tool', 'schema_version']",
            code="plan-document",
        )


# --- writing ----------------------------------------------------------------


def _write_atomic(target: Path, payload: bytes) -> Path:
    """Write ``payload`` atomically: sibling temp file, fsync, ``os.replace``."""
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


def write_plan(out_dir: Path | str, artifact: PlanArtifact) -> list[Path]:
    """Validate, then write all three files atomically. Never starts anything."""
    validate_plan_document(artifact.document)
    root = Path(out_dir)
    written: list[Path] = []
    for name in ARTIFACT_NAMES:
        written.append(_write_atomic(root / name, artifact.files[name]))
    return written


def load_plan(path: Path | str) -> dict[str, Any]:
    """Read and validate an artefact previously written by :func:`write_plan`."""
    target = Path(path)
    if not target.is_file():
        raise DataError(f"train-plan: {target} does not exist", code="plan-document-missing")
    try:
        document = json.loads(target.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise DataError(
            f"train-plan: {target} is not valid JSON: {exc.msg}", code="plan-document"
        ) from None
    validate_plan_document(document)
    return document


def plan_summary_lines(artifact: PlanArtifact) -> list[str]:
    """ASCII-only summary (the Windows console here is GBK)."""
    plan = artifact.document
    schedule = plan["schedule"]
    return [
        f"PLAN OK hash {plan['plan_hash']}",
        f"base_model {plan['base_model']} method {plan['method']}",
        f"dataset {plan['dataset']['name']} samples {plan['dataset']['sample_count']} "
        f"train {plan['dataset']['split_counts']['train']} "
        f"eval {plan['dataset']['split_counts']['eval']}",
        f"dataset_hash {plan['dataset']['dataset_hash']}",
        f"schedule steps_per_epoch {schedule['steps_per_epoch']} "
        f"total_steps {schedule['total_steps']} warmup_steps {schedule['warmup_steps']} "
        f"eval_every_steps {schedule['eval_every_steps']}",
        f"estimate params_billions {plan['estimate']['params_billions']} "
        f"vram_gib {plan['estimate']['estimated_vram_gib']} "
        f"step_seconds {plan['estimate']['estimated_step_seconds']} "
        f"total_hours {plan['estimate']['estimated_total_hours']}",
        f"artifacts {' '.join(ARTIFACT_NAMES)}",
    ]
