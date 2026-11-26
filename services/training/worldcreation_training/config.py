"""Reproducible training configuration (contract 5.1.2).

``config`` is ``plan`` plus a decision: the hyperparameters that a training
script would receive, in one frozen document, with a hash that changes when any
of them changes and stays identical when nothing does. It still never starts a
training process -- it writes a JSON file and returns an exit code.

Why a hash instead of a timestamp
---------------------------------

A run log can say "trained with this config". Evidence needs more: the same
dataset and the same choices must produce the same identifier, and a changed
learning rate must produce a different one. So::

    config_hash = sha256(
        json.dumps(<every key except config_hash>,
                   sort_keys=True, separators=(",", ":"), ensure_ascii=False)
        .encode("utf-8")
    ).hexdigest()

``config_hash`` is inserted **after** the digest is computed. A test recomputes
it from the written file with plain :mod:`hashlib` -- that is what proves the
value does not include itself.

The ``dataset.path`` is a **logical** name (the dataset directory's own name),
never an absolute path: an absolute path leaks a user name and a drive letter
into every config, and makes the file unportable between machines.

Guardrails
----------

Seven guardrails from the contract, each with a closed-set error code and exit 2
(usage error)::

    bad-lora-rank        r is not a power of two (or not a positive integer)
    bad-lora-alpha       alpha != 2 * r
    bad-lora-dropout     not 0 < dropout < 1
    bad-epochs           epochs < 1
    bad-batch-accum      micro_batch_size * gradient_accumulation_steps > 64
    bad-learning-rate    not 0 < learning_rate <= 1e-3
    bad-max-seq-len      not a multiple of 128, or > 8192

Two more codes exist because ``--seed`` and ``--warmup-ratio`` are real flags
whose type/range has to fail *somewhere*, and silently clamping them would make
the config lie about what was asked: ``bad-seed``, ``bad-warmup-ratio``. Two
further codes guard fields that no CLI flag currently sets but that a future
edit could pass wrongly -- ``bad-lora-target-modules``, ``bad-training-flag``.
All eleven are in :data:`GUARDRAIL_CODES`; the closed set stays closed.

Hard gates
----------

``config`` reuses :mod:`worldcreation_training.plan`'s hard gates but does not
refuse to write: the config is for a future run, and a future machine may have
the GPU this one lacks. The document is always produced; the exit code reports
the state (contract 5.1.2)::

    0  no hard gate failed
    3  environment gate (``no-cuda-device`` / ``insufficient-vram``)
    1  data gate (``dataset-too-small``) -- the same split of codes as plan
"""

from __future__ import annotations

import hashlib
import json
import os
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .dataset import DatasetSummary, load_dataset
from .errors import DataError, UsageError
from .plan import (
    TRAIN_CONFIG_NAME,
    Budget,
    CudaProbe,
    arithmetic_check,
    estimate_minutes,
    estimate_params_billions,
    estimate_steps,
    estimate_vram_gib,
    probe_cuda,
)

CONFIG_SCHEMA_VERSION = 1
#: Same filename ``run --dry-run`` uses: one name for "the training config".
CONFIG_NAME = TRAIN_CONFIG_NAME
#: The only method this slice can describe (a LoRA SFT run).
METHOD = "sft-lora"
CREATED_BY = {"tool": "worldcreation-training", "schema_version": CONFIG_SCHEMA_VERSION}

DEFAULT_TARGET_MODULES = ("q_proj", "k_proj", "v_proj", "o_proj")

#: Top-level keys, in the frozen order (contract 5.1.2). ``config_hash`` sits
#: second so a human scanning the file sees the identity immediately.
CONFIG_KEYS = (
    "schema_version",
    "config_hash",
    "base_model",
    "dataset",
    "method",
    "lora",
    "training",
    "plan",
    "created_by",
)
#: Keys that participate in the hash: everything except ``config_hash``.
HASHED_KEYS = tuple(key for key in CONFIG_KEYS if key != "config_hash")

DATASET_KEYS = ("path", "dataset_hash", "sample_count", "split_counts", "content_hashes")
LORA_KEYS = ("r", "alpha", "dropout", "target_modules")
TRAINING_KEYS = (
    "epochs",
    "micro_batch_size",
    "gradient_accumulation_steps",
    "learning_rate",
    "warmup_ratio",
    "max_seq_len",
    "seed",
    "bf16",
    "gradient_checkpointing",
)
PLAN_KEYS = ("estimated_vram_gib", "estimated_step_hours", "reason_codes")
CREATED_BY_KEYS = ("tool", "schema_version")

#: Closed set of guardrail codes (contract 5.1.2 lists the seven below ``bad-lora-rank``;
#: ``bad-seed``/``bad-warmup-ratio`` are documented extensions).
GUARDRAIL_CODES = (
    "bad-batch-accum",
    "bad-epochs",
    "bad-learning-rate",
    "bad-lora-alpha",
    "bad-lora-dropout",
    "bad-lora-rank",
    "bad-lora-target-modules",
    "bad-max-seq-len",
    "bad-seed",
    "bad-training-flag",
    "bad-warmup-ratio",
)

#: Closed set of reason codes: the three hard gates of ``plan``. Which of them
#: is a data gate and which is an environment gate is ``plan``'s business; this
#: module only needs "any reason -> exit 3" (contract 5.1.2).
REASON_CODES = ("dataset-too-small", "insufficient-vram", "no-cuda-device")

MAX_SEED = 2**32 - 1
MAX_SEQ_LEN = 8192
SEQ_LEN_ALIGNMENT = 128
MAX_TOKENS_PER_STEP = 64
MAX_LORA_RANK = 256
MAX_LEARNING_RATE = 1e-3


# --- knobs ------------------------------------------------------------------


@dataclass(frozen=True)
class TrainKnobs:
    """The tunables of one config, with the contract's defaults as defaults.

    Changing any default requires changing ``README.md`` and at least one test
    (contract 5.1.2) -- the defaults *are* the frozen decision.
    """

    r: int = 16
    alpha: int = 32
    dropout: float = 0.05
    target_modules: tuple[str, ...] = DEFAULT_TARGET_MODULES
    epochs: int = 3
    micro_batch_size: int = 1
    gradient_accumulation_steps: int = 8
    learning_rate: float = 0.0002
    warmup_ratio: float = 0.03
    max_seq_len: int = 2048
    seed: int = 42
    bf16: bool = True
    gradient_checkpointing: bool = True

    def validate(self) -> None:
        """Apply the seven contract guardrails; raise ``UsageError`` (exit 2).

        Order matters only for which code a multiply-broken knob reports first;
        the rank is checked first because ``alpha == 2 * r`` builds on it.
        """
        if isinstance(self.r, bool) or not isinstance(self.r, int) or not _is_power_of_two(self.r):
            raise UsageError(
                f"config: lora.r must be a power of two in [1, {MAX_LORA_RANK}], found {self.r!r}",
                code="bad-lora-rank",
            )
        if self.r > MAX_LORA_RANK:
            raise UsageError(
                f"config: lora.r must be <= {MAX_LORA_RANK}, found {self.r}", code="bad-lora-rank"
            )
        if (
            isinstance(self.alpha, bool)
            or not isinstance(self.alpha, int)
            or self.alpha != 2 * self.r
        ):
            raise UsageError(
                f"config: lora.alpha must be exactly 2 * r ({2 * self.r}), found {self.alpha!r}",
                code="bad-lora-alpha",
            )
        if (
            isinstance(self.dropout, bool)
            or not isinstance(self.dropout, (int, float))
            or not 0 < float(self.dropout) < 1
        ):
            raise UsageError(
                f"config: lora.dropout must satisfy 0 < dropout < 1, found {self.dropout!r}",
                code="bad-lora-dropout",
            )
        if isinstance(self.epochs, bool) or not isinstance(self.epochs, int) or self.epochs < 1:
            raise UsageError(
                f"config: training.epochs must be an integer >= 1, found {self.epochs!r}",
                code="bad-epochs",
            )
        for name, value in (
            ("micro_batch_size", self.micro_batch_size),
            ("gradient_accumulation_steps", self.gradient_accumulation_steps),
        ):
            if isinstance(value, bool) or not isinstance(value, int) or value < 1:
                raise UsageError(
                    f"config: training.{name} must be an integer >= 1, found {value!r}",
                    code="bad-batch-accum",
                )
        if self.micro_batch_size * self.gradient_accumulation_steps > MAX_TOKENS_PER_STEP:
            raise UsageError(
                "config: micro_batch_size * gradient_accumulation_steps must be <= "
                f"{MAX_TOKENS_PER_STEP}, found "
                f"{self.micro_batch_size * self.gradient_accumulation_steps}",
                code="bad-batch-accum",
            )
        if (
            isinstance(self.learning_rate, bool)
            or not isinstance(self.learning_rate, (int, float))
            or not 0 < float(self.learning_rate) <= MAX_LEARNING_RATE
        ):
            raise UsageError(
                f"config: training.learning_rate must satisfy 0 < lr <= {MAX_LEARNING_RATE}, "
                f"found {self.learning_rate!r}",
                code="bad-learning-rate",
            )
        if (
            isinstance(self.max_seq_len, bool)
            or not isinstance(self.max_seq_len, int)
            or self.max_seq_len < SEQ_LEN_ALIGNMENT
            or self.max_seq_len % SEQ_LEN_ALIGNMENT != 0
            or self.max_seq_len > MAX_SEQ_LEN
        ):
            raise UsageError(
                f"config: training.max_seq_len must be a multiple of {SEQ_LEN_ALIGNMENT} "
                f"in [{SEQ_LEN_ALIGNMENT}, {MAX_SEQ_LEN}], found {self.max_seq_len!r}",
                code="bad-max-seq-len",
            )
        if isinstance(self.seed, bool) or not isinstance(self.seed, int) or not 0 <= self.seed <= MAX_SEED:
            raise UsageError(
                f"config: training.seed must be an integer in [0, {MAX_SEED}], found {self.seed!r}",
                code="bad-seed",
            )
        if (
            isinstance(self.warmup_ratio, bool)
            or not isinstance(self.warmup_ratio, (int, float))
            or not 0 <= float(self.warmup_ratio) < 1
        ):
            raise UsageError(
                f"config: training.warmup_ratio must satisfy 0 <= ratio < 1, "
                f"found {self.warmup_ratio!r}",
                code="bad-warmup-ratio",
            )
        if not self.target_modules or any(
            not isinstance(module, str) or not module.strip() for module in self.target_modules
        ):
            raise UsageError(
                "config: lora.target_modules must be a non-empty list of names",
                code="bad-lora-target-modules",
            )
        if not isinstance(self.bf16, bool) or not isinstance(self.gradient_checkpointing, bool):
            raise UsageError(
                "config: training.bf16 and training.gradient_checkpointing must be booleans",
                code="bad-training-flag",
            )


def _is_power_of_two(value: int) -> bool:
    return value >= 1 and value & (value - 1) == 0


# --- hash and document rules ------------------------------------------------


def compute_config_hash(document: dict[str, Any]) -> str:
    """SHA-256 of the canonical JSON of every key except ``config_hash``.

    Canonical form: ``sort_keys=True``, ``separators=(",", ":")``,
    ``ensure_ascii=False``, UTF-8 bytes. Excluding the key before dumping is what
    makes the digest well-defined; the exclusion is also applied if the caller
    passes a finished document.
    """
    body = {key: value for key, value in document.items() if key != "config_hash"}
    encoded = json.dumps(
        body, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


def logical_dataset_name(dataset_dir: Path | str) -> str:
    """The dataset directory's own name, refusing anything path-like.

    ``D:\\data\\my-dataset`` -> ``my-dataset``. A name containing ``:``, ``/`` or
    ``\\`` (or an empty name, e.g. a drive root) is refused with exit 2 rather
    than silently shipping the absolute path.
    """
    path = Path(dataset_dir)
    try:
        name = path.expanduser().resolve().name
    except OSError:  # pragma: no cover - resolve is non-strict; kept for safety
        name = path.name
    if (
        not name
        or name in {".", ".."}
        or any(character in name for character in (":", "/", "\\"))
        or name.startswith("/")
    ):
        raise UsageError(
            f"config: cannot derive a logical dataset name from {str(dataset_dir)!r}; "
            "pass a dataset directory with a normal name",
            code="dataset-path-not-logical",
        )
    return name


def validate_config_document(document: Any) -> None:
    """Check the frozen shape, the hash's self-consistency and the path rule.

    This is the safety net for *our own* output: if the builder ever emitted an
    absolute ``dataset.path`` or a stale hash, writing the file must fail loudly
    instead of shipping a config nobody can reproduce.
    """
    if not isinstance(document, dict):
        raise DataError("train-config: document must be a JSON object", code="config-document")
    missing = [key for key in CONFIG_KEYS if key not in document]
    if missing:
        raise DataError(f"train-config: missing keys {missing}", code="config-document-missing")
    unknown = sorted(set(document) - set(CONFIG_KEYS))
    if unknown:
        raise DataError(
            f"train-config: unknown keys {unknown} (allowed: {list(CONFIG_KEYS)})",
            code="config-document-unknown-key",
        )

    dataset = document["dataset"]
    if not isinstance(dataset, dict):
        raise DataError("train-config: dataset must be an object", code="config-document")
    missing = [key for key in DATASET_KEYS if key not in dataset]
    if missing:
        raise DataError(
            f"train-config: missing dataset keys {missing}", code="config-document-missing"
        )
    path = dataset["path"]
    if (
        not isinstance(path, str)
        or not path
        or "\\" in path
        or ":" in path
        or path.startswith("/")
    ):
        raise DataError(
            "train-config: dataset.path must be a logical name (no drive, no "
            f"separator, not absolute), found {path!r}",
            code="config-path-not-logical",
        )
    if not isinstance(dataset["dataset_hash"], str) or not _is_hex(dataset["dataset_hash"], 64):
        raise DataError("train-config: dataset.dataset_hash must be 64 hex", code="config-document")

    if document["method"] != METHOD:
        raise DataError(f"train-config: method must be {METHOD!r}", code="config-document")
    for name, keys in (("lora", LORA_KEYS), ("training", TRAINING_KEYS), ("plan", PLAN_KEYS)):
        block = document[name]
        if not isinstance(block, dict):
            raise DataError(f"train-config: {name} must be an object", code="config-document")
        missing = [key for key in keys if key not in block]
        if missing:
            raise DataError(
                f"train-config: {name} is missing {missing}", code="config-document-missing"
            )
    created_by = document["created_by"]
    if not isinstance(created_by, dict) or tuple(created_by) != CREATED_BY_KEYS:
        raise DataError(
            f"train-config: created_by must be exactly {list(CREATED_BY_KEYS)}",
            code="config-document",
        )
    reason_codes = document["plan"]["reason_codes"]
    if not isinstance(reason_codes, list) or any(
        code not in REASON_CODES for code in reason_codes
    ):
        raise DataError(
            f"train-config: plan.reason_codes must be a subset of {list(REASON_CODES)}",
            code="config-reason-code",
        )
    expected = compute_config_hash(document)
    if document["config_hash"] != expected:
        raise DataError(
            "train-config: config_hash does not match the document "
            f"(expected {expected}); the file was edited after it was produced",
            code="config-hash-mismatch",
        )


def _is_hex(value: str, width: int) -> bool:
    return len(value) == width and all(character in "0123456789abcdef" for character in value)


# --- building ---------------------------------------------------------------


@dataclass(frozen=True)
class ConfigBundle:
    """A produced config plus everything the caller needs to report on it."""

    config: dict[str, Any]
    reason_codes: tuple[str, ...]
    exit_code: int
    dataset: DatasetSummary
    cuda: CudaProbe
    params_billions: float
    estimated_vram_gib: float
    estimated_step_hours: float

    def to_dict(self) -> dict[str, Any]:
        return {
            "config": dict(self.config),
            "config_hash": self.config["config_hash"],
            "reason_codes": list(self.reason_codes),
            "exit_code": self.exit_code,
            "sample_count": self.dataset.sample_count,
            "dataset_hash": self.dataset.dataset_hash,
            "params_billions": self.params_billions,
            "cuda": self.cuda.to_dict(),
        }


def exit_code_for_reasons(reason_codes: tuple[str, ...] | list[str]) -> int:
    """``3`` when a hard gate is unmet, ``0`` otherwise (contract 5.1.2).

    Adjudication: §5.1.2 says "config 遇到硬门不满足时仍然产出配置，但退出码为
    ``3``（环境不可用）". Read literally, *any* unmet hard gate exits 3, and that
    is what this does — including the data gate ``dataset-too-small``, where
    ``plan`` (contract 4.2, pinned by the slice-1 tests) exits 1 instead.
    The parenthetical "(环境不可用)" is the reason 3 exists, not a filter on which
    gates qualify; a caller that needs to tell a data gate from an environment
    gate reads ``plan.reason_codes``.
    """
    return 3 if tuple(reason_codes) else 0


def build_config(
    dataset_dir: Path | str,
    *,
    base_model: str,
    knobs: TrainKnobs | None = None,
    probe: CudaProbe | None = None,
) -> ConfigBundle:
    """Build the frozen config document (contract 5.1.2). Never starts anything.

    Read-only with respect to the dataset; the caller decides where (or whether)
    to write the document. ``probe`` is the same test seam ``plan`` has.
    """
    if not isinstance(base_model, str) or not base_model.strip():
        raise UsageError("config: base_model must be a non-empty string", code="base-model")
    if len(base_model.strip()) > 160:
        raise UsageError("config: base_model is too long (max 160)", code="base-model")

    effective = knobs or TrainKnobs()
    effective.validate()
    summary = load_dataset(dataset_dir)
    environment = probe if probe is not None else probe_cuda()
    name = logical_dataset_name(dataset_dir)

    params_billions = estimate_params_billions(base_model)
    # Only read for its fields: the guardrails above are the authority on what a
    # sane knob is, so Budget.validate() (which is tuned for the 4.2 slice) is
    # deliberately not called here.
    estimate_budget = Budget(
        epochs=effective.epochs,
        batch_size=effective.micro_batch_size,
        grad_accum=effective.gradient_accumulation_steps,
        max_seq_len=effective.max_seq_len,
        learning_rate=float(effective.learning_rate),
        lora_rank=effective.r,
        lora_alpha=effective.alpha,
        lora_dropout=float(effective.dropout),
        seed=effective.seed,
    )
    vram_gib = arithmetic_check(estimate_vram_gib(params_billions, estimate_budget))
    steps = estimate_steps(summary.sample_count, estimate_budget)
    minutes = arithmetic_check(estimate_minutes(steps, params_billions))
    step_hours = minutes / 60.0

    reason_codes: list[str] = []
    if not environment.available or environment.device_count < 1:
        reason_codes.append("no-cuda-device")
    elif environment.total_vram_gib < vram_gib:
        reason_codes.append("insufficient-vram")
    if summary.sample_count < Budget().min_samples:
        reason_codes.append("dataset-too-small")

    hashed_part: dict[str, Any] = {
        "schema_version": CONFIG_SCHEMA_VERSION,
        "base_model": base_model.strip(),
        "dataset": {
            "path": name,
            "dataset_hash": summary.dataset_hash,
            "sample_count": summary.sample_count,
            "split_counts": {
                "train": summary.split_counts.get("train", 0),
                "eval": summary.split_counts.get("eval", 0),
            },
            "content_hashes": list(summary.content_hashes),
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
        "plan": {
            "estimated_vram_gib": round(vram_gib, 2),
            "estimated_step_hours": round(step_hours, 6),
            "reason_codes": reason_codes,
        },
        "created_by": dict(CREATED_BY),
    }

    # Build in the frozen key order, hashing everything except config_hash.
    digest = compute_config_hash(hashed_part)
    config: dict[str, Any] = {"schema_version": hashed_part["schema_version"]}
    config["config_hash"] = digest
    for key in HASHED_KEYS:
        if key in ("schema_version",):
            continue
        config[key] = hashed_part[key]

    codes = tuple(reason_codes)
    return ConfigBundle(
        config=config,
        reason_codes=codes,
        exit_code=exit_code_for_reasons(codes),
        dataset=summary,
        cuda=environment,
        params_billions=params_billions,
        estimated_vram_gib=round(vram_gib, 2),
        estimated_step_hours=round(step_hours, 6),
    )


def render_config(config: dict[str, Any]) -> str:
    """Stable JSON text: ``indent=2``, ASCII, trailing newline, frozen key order."""
    return json.dumps(config, ensure_ascii=True, indent=2) + "\n"


def write_config(path: Path | str, config: dict[str, Any]) -> Path:
    """Validate, then write the config atomically. Never starts anything."""
    validate_config_document(config)
    target = Path(path)
    target.parent.mkdir(parents=True, exist_ok=True)
    payload = render_config(config).encode("utf-8")
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


def config_summary_lines(bundle: ConfigBundle) -> list[str]:
    """Human-readable summary (ASCII only: the Windows console here is GBK)."""
    reasons = ",".join(bundle.reason_codes) if bundle.reason_codes else "-"
    lines = [
        f"CONFIG OK hash {bundle.config['config_hash']}",
        f"base_model {bundle.config['base_model']} method {bundle.config['method']}",
        f"dataset {bundle.config['dataset']['path']} "
        f"samples {bundle.dataset.sample_count} "
        f"train {bundle.dataset.split_counts.get('train', 0)} "
        f"eval {bundle.dataset.split_counts.get('eval', 0)}",
        f"dataset_hash {bundle.dataset.dataset_hash}",
        f"estimate vram_gib {bundle.estimated_vram_gib} "
        f"step_hours {bundle.estimated_step_hours} steps "
        f"{estimate_steps(bundle.dataset.sample_count, Budget(epochs=bundle.config['training']['epochs'], batch_size=bundle.config['training']['micro_batch_size'], grad_accum=bundle.config['training']['gradient_accumulation_steps']))}",
        f"hard_gates {reasons}",
    ]
    if bundle.reason_codes:
        lines.append(
            "config written anyway: a future machine may satisfy the gates "
            "(exit code reports the state, not a refusal)"
        )
    return lines