"""Training-job feasibility planning. **Plan only: nothing here starts training.**

``plan`` answers one question -- "could this machine train this dataset with
this budget?" -- and answers it with explicit gates instead of optimism. It is
read-only by contract (contract 4.2): no writes, no network, no child process.

Three hard gates, in this order, produce a reason string each:

``no-cuda-device``   no CUDA device is visible to this process
``insufficient-vram`` the device has less VRAM than the job estimate
``dataset-too-small`` fewer than ``Budget.min_samples`` accepted samples

Two budget gates exist on top of them (``exceeds-vram-budget``,
``exceeds-time-budget``) because a job that fits the card can still exceed the
caller's declared budget.

How CUDA is probed (this is the part worth reading)
---------------------------------------------------

``docs/02`` and contract 4.2 forbid ``plan`` from launching a process, which
rules out shelling out to ``nvidia-smi``. It also must not crash when PyTorch is
absent (it is not a dependency of this slice). So the primary probe talks to the
driver through :mod:`ctypes`: ``nvcuda.dll`` / ``libcuda.so.1`` ->
``cuInit``/``cuDeviceGetCount``/``cuDeviceGet``/``cuDeviceTotalMem_v2``. These
are in-process, read-only calls that work without a CUDA context and without
torch. PyTorch is only tried as a fallback, and only when it is already
importable. If every probe fails the answer is "no device", never an exception.

``cuMemGetInfo`` needs a live context (it returns error 201 without one), so
*free* VRAM is deliberately not reported: the gate compares the estimate with
*total* VRAM. That is a known approximation, listed under unverified items.

``WORLDCREATION_TRAINING_CUDA`` is a documented test seam for black-box CLI
runs: ``none``/``off``/``0`` forces "no device", ``gib:<float>`` simulates a
device with that much VRAM, and unset/``auto`` uses the real probe.
"""

from __future__ import annotations

import json
import math
import os
import re
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .dataset import DEFAULT_EVAL_EVERY, DatasetSummary, load_dataset
from .errors import DataError, UsageError

CUDA_ENV_VAR = "WORLDCREATION_TRAINING_CUDA"
GIB = float(1024**3)

CONFIG_SCHEMA_VERSION = 1
TRAIN_CONFIG_NAME = "train_config.json"
TRAIN_METHODS = ("lora", "full")

DEFAULT_PARAMS_BILLIONS = 7.0
PARAMS_RANGE_BILLIONS = (0.1, 1000.0)

#: 4-bit (QLoRA-style) weight bytes per parameter, in GiB.
WEIGHT_GIB_PER_BILLION = 0.55
#: Optimizer/gradient/fragmentation allowance on top of the weights.
WEIGHT_OVERHEAD = 1.18
#: Activation coefficient: batch * seq_len * params_billions * this, in GiB.
ACTIVATION_COEFF = 2.2e-5
#: CUDA context, cuBLAS workspaces, allocator slack.
FIXED_OVERHEAD_GIB = 1.0

SEC_PER_STEP_BASE = 0.55
SEC_PER_STEP_PER_BILLION = 0.045

_PARAM_RE = re.compile(r"(?<![0-9.])([0-9]+(?:\.[0-9]+)?)\s*[bB](?![A-Za-z])")


# --- budget -----------------------------------------------------------------


@dataclass(frozen=True)
class Budget:
    """Caller-declared limits for one training job.

    Defaults are deliberately conservative: this slice must be able to say "no"
    without a human tuning knobs.
    """

    max_vram_gib: float = 7.5
    max_minutes: float = 180.0
    epochs: int = 3
    batch_size: int = 2
    grad_accum: int = 8
    max_seq_len: int = 2048
    learning_rate: float = 1e-4
    lora_rank: int = 16
    lora_alpha: int = 32
    lora_dropout: float = 0.05
    seed: int = 20261116
    method: str = "lora"
    #: Hard gate from contract 4.2; not exposed as a CLI flag on purpose.
    min_samples: int = 100

    def validate(self) -> None:
        """Reject a nonsensical budget with a usage error (exit 2)."""
        ints = {
            "epochs": (self.epochs, 1, 20),
            "batch_size": (self.batch_size, 1, 64),
            "grad_accum": (self.grad_accum, 1, 256),
            "max_seq_len": (self.max_seq_len, 128, 8192),
            "lora_rank": (self.lora_rank, 1, 256),
            "lora_alpha": (self.lora_alpha, 1, 512),
            "seed": (self.seed, 0, 2**32 - 1),
            "min_samples": (self.min_samples, 0, 10_000_000),
        }
        for name, (value, low, high) in ints.items():
            if isinstance(value, bool) or not isinstance(value, int):
                raise UsageError(f"budget: {name} must be an integer", code="budget")
            if not low <= value <= high:
                raise UsageError(
                    f"budget: {name} must be in [{low}, {high}], found {value}", code="budget"
                )
        floats = {
            "max_vram_gib": (self.max_vram_gib, 0.0, 1024.0),
            "max_minutes": (self.max_minutes, 0.0, 100_000.0),
            "learning_rate": (self.learning_rate, 1e-6, 1e-2),
            "lora_dropout": (self.lora_dropout, 0.0, 0.5),
        }
        for name, (value, low, high) in floats.items():
            if isinstance(value, bool) or not isinstance(value, (int, float)):
                raise UsageError(f"budget: {name} must be a number", code="budget")
            if not low <= float(value) <= high:
                raise UsageError(
                    f"budget: {name} must be in [{low}, {high}], found {value}", code="budget"
                )
        if self.method not in TRAIN_METHODS:
            raise UsageError(
                f"budget: method must be one of {TRAIN_METHODS}", code="budget"
            )


# --- CUDA probing -----------------------------------------------------------


@dataclass(frozen=True)
class CudaProbe:
    """What the environment looks like to this process."""

    available: bool
    device_count: int
    total_vram_gib: float
    name: str = ""
    source: str = "none"
    #: Free VRAM needs a CUDA context; ``None`` means "not measurable here".
    free_vram_gib: float | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "available": self.available,
            "device_count": self.device_count,
            "total_vram_gib": self.total_vram_gib,
            "free_vram_gib": self.free_vram_gib,
            "name": self.name,
            "source": self.source,
        }


def _probe_via_ctypes() -> CudaProbe | None:
    """Read-only driver query through ctypes; ``None`` when CUDA is unusable."""
    try:
        import ctypes
    except Exception:  # pragma: no cover - ctypes is stdlib everywhere we run
        return None
    try:
        if os.name == "nt":
            library = ctypes.WinDLL("nvcuda.dll")
        else:
            library = ctypes.CDLL("libcuda.so.1")
    except OSError:
        return None
    try:
        if library.cuInit(0) != 0:
            return None
        count = ctypes.c_int(0)
        if library.cuDeviceGetCount(ctypes.byref(count)) != 0 or count.value <= 0:
            return None
        device = ctypes.c_int(0)
        if library.cuDeviceGet(ctypes.byref(device), 0) != 0:
            return None
        total = ctypes.c_size_t(0)
        if library.cuDeviceTotalMem_v2(ctypes.byref(total), device) != 0:
            return None
        buffer = ctypes.create_string_buffer(256)
        name = ""
        if library.cuDeviceGetName(buffer, ctypes.sizeof(buffer), device) == 0:
            name = buffer.value.decode("ascii", "replace")
        return CudaProbe(
            available=True,
            device_count=int(count.value),
            total_vram_gib=round(total.value / GIB, 3),
            name=name,
            source="ctypes-cuda",
        )
    except Exception:  # pragma: no cover - a broken driver must not crash plan
        return None


def _probe_via_torch() -> CudaProbe | None:
    """Fallback used only when torch is already installed; never required."""
    try:
        import importlib.util

        if importlib.util.find_spec("torch") is None:
            return None
        import torch  # type: ignore[import-not-found]

        if not torch.cuda.is_available():
            return CudaProbe(available=False, device_count=0, total_vram_gib=0.0, source="torch")
        count = int(torch.cuda.device_count())
        total = float(torch.cuda.get_device_properties(0).total_memory) / GIB
        name = str(torch.cuda.get_device_name(0))
        return CudaProbe(
            available=True,
            device_count=count,
            total_vram_gib=round(total, 3),
            name=name,
            source="torch",
        )
    except Exception:  # pragma: no cover - optional dependency
        return None


def probe_cuda() -> CudaProbe:
    """Probe the environment without spawning a process and without requiring torch."""
    raw = os.environ.get(CUDA_ENV_VAR, "").strip().lower()
    if raw in {"none", "off", "0", "false", "no"}:
        return CudaProbe(available=False, device_count=0, total_vram_gib=0.0, source="env:none")
    if raw.startswith("gib:"):
        try:
            amount = float(raw[4:])
        except ValueError:
            raise UsageError(
                f"{CUDA_ENV_VAR}: gib:<float> expected, found {raw!r}", code="cuda-env"
            ) from None
        if amount < 0:
            raise UsageError(f"{CUDA_ENV_VAR}: negative VRAM amount", code="cuda-env")
        return CudaProbe(
            available=True,
            device_count=1,
            total_vram_gib=amount,
            name="simulated",
            source="env:gib",
        )
    if raw not in {"", "auto"}:
        raise UsageError(f"{CUDA_ENV_VAR}: unknown value {raw!r}", code="cuda-env")

    probe = _probe_via_ctypes()
    if probe is not None:
        return probe
    probe = _probe_via_torch()
    if probe is not None:
        return probe
    return CudaProbe(available=False, device_count=0, total_vram_gib=0.0, source="none")


# --- estimates --------------------------------------------------------------


def estimate_params_billions(base_model: str) -> float:
    """Read the parameter count out of a model id (``qwen2.5-7b-instruct`` -> 7.0).

    A heuristic, and openly so: without a model registry the id is the only
    signal available. Unknown ids fall back to :data:`DEFAULT_PARAMS_BILLIONS`.
    """
    matches = _PARAM_RE.findall(base_model or "")
    if not matches:
        return DEFAULT_PARAMS_BILLIONS
    value = float(matches[-1])
    low, high = PARAMS_RANGE_BILLIONS
    if not low <= value <= high:
        return DEFAULT_PARAMS_BILLIONS
    return value


def estimate_vram_gib(params_billions: float, budget: Budget) -> float:
    """Rough peak-VRAM estimate for a 4-bit LoRA run (heuristic, not measured)."""
    weights = params_billions * WEIGHT_GIB_PER_BILLION * WEIGHT_OVERHEAD
    activations = budget.batch_size * budget.max_seq_len * params_billions * ACTIVATION_COEFF
    return weights + activations + FIXED_OVERHEAD_GIB


def estimate_steps(sample_count: int, budget: Budget) -> int:
    """Optimizer steps: ceil(samples / (batch * accum)) per epoch, times epochs."""
    effective_batch = budget.batch_size * budget.grad_accum
    per_epoch = -(-sample_count // effective_batch) if sample_count else 0
    return per_epoch * budget.epochs


def estimate_minutes(steps: int, params_billions: float) -> float:
    """Wall-clock estimate from a per-step cost that grows with model size."""
    seconds = steps * (SEC_PER_STEP_BASE + SEC_PER_STEP_PER_BILLION * params_billions)
    return seconds / 60.0


# --- train configuration ----------------------------------------------------

REQUIRED_CONFIG_KEYS = (
    "schema_version",
    "base_model",
    "dataset_dir",
    "dataset_hash",
    "method",
    "epochs",
    "learning_rate",
    "batch_size",
    "grad_accum",
    "max_seq_len",
    "lora_rank",
    "lora_alpha",
    "lora_dropout",
    "seed",
    "eval_every",
    "estimated",
)
OPTIONAL_CONFIG_KEYS = ("output_dir",)
ALLOWED_CONFIG_KEYS = REQUIRED_CONFIG_KEYS + OPTIONAL_CONFIG_KEYS

_INT_RANGES = {
    "epochs": (1, 20),
    "batch_size": (1, 64),
    "grad_accum": (1, 256),
    "max_seq_len": (128, 8192),
    "lora_rank": (1, 256),
    "lora_alpha": (1, 512),
    "seed": (0, 2**32 - 1),
    "eval_every": (2, 10_000),
}
_FLOAT_RANGES = {
    "learning_rate": (1e-6, 1e-2),
    "lora_dropout": (0.0, 0.5),
}


def build_train_config(
    *,
    base_model: str,
    dataset_dir: str,
    dataset_hash: str,
    eval_every: int,
    budget: Budget,
    estimated: dict[str, Any],
    output_dir: str | None = None,
) -> dict[str, Any]:
    """Build the config dict in a fixed key order (deterministic output)."""
    config: dict[str, Any] = {
        "schema_version": CONFIG_SCHEMA_VERSION,
        "base_model": base_model,
        "dataset_dir": dataset_dir,
        "dataset_hash": dataset_hash,
        "method": budget.method,
        "epochs": budget.epochs,
        "learning_rate": budget.learning_rate,
        "batch_size": budget.batch_size,
        "grad_accum": budget.grad_accum,
        "max_seq_len": budget.max_seq_len,
        "lora_rank": budget.lora_rank,
        "lora_alpha": budget.lora_alpha,
        "lora_dropout": budget.lora_dropout,
        "seed": budget.seed,
        "eval_every": eval_every,
        "estimated": dict(estimated),
    }
    if output_dir is not None:
        config["output_dir"] = output_dir
    return config


def validate_train_config(config: Any, *, require_output_dir: bool = False) -> None:
    """Whitelist + range check a generated config; raises :class:`DataError`.

    Unknown keys are rejected rather than ignored: a config that carries a key
    nobody validates is a config whose effect nobody can predict.
    """
    if not isinstance(config, dict):
        raise DataError("train-config: must be a JSON object", code="train-config")
    unknown = sorted(set(config) - set(ALLOWED_CONFIG_KEYS))
    if unknown:
        raise DataError(
            f"train-config: unknown keys {unknown} (allowed: {list(ALLOWED_CONFIG_KEYS)})",
            code="train-config-unknown-key",
        )
    missing = [key for key in REQUIRED_CONFIG_KEYS if key not in config]
    if require_output_dir and "output_dir" not in config:
        missing.append("output_dir")
    if missing:
        raise DataError(f"train-config: missing keys {missing}", code="train-config-missing-key")
    if config["schema_version"] != CONFIG_SCHEMA_VERSION:
        raise DataError("train-config: unsupported schema_version", code="train-config")
    if not isinstance(config["base_model"], str) or not config["base_model"].strip():
        raise DataError("train-config: base_model must be a non-empty string", code="train-config")
    if len(config["base_model"]) > 160:
        raise DataError("train-config: base_model is too long", code="train-config")
    for key in ("dataset_dir", "dataset_hash"):
        if not isinstance(config[key], str) or not config[key]:
            raise DataError(f"train-config: {key} must be a non-empty string", code="train-config")
    if not re.fullmatch(r"[0-9a-f]{64}", config["dataset_hash"]):
        raise DataError("train-config: dataset_hash must be 64 lowercase hex", code="train-config")
    if config["method"] not in TRAIN_METHODS:
        raise DataError(
            f"train-config: method must be one of {TRAIN_METHODS}", code="train-config"
        )
    for key, (low, high) in _INT_RANGES.items():
        value = config[key]
        if isinstance(value, bool) or not isinstance(value, int):
            raise DataError(f"train-config: {key} must be an integer", code="train-config")
        if not low <= value <= high:
            raise DataError(
                f"train-config: {key} must be in [{low}, {high}], found {value}",
                code="train-config",
            )
    for key, (low, high) in _FLOAT_RANGES.items():
        value = config[key]
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            raise DataError(f"train-config: {key} must be a number", code="train-config")
        if not low <= float(value) <= high:
            raise DataError(
                f"train-config: {key} must be in [{low}, {high}], found {value}",
                code="train-config",
            )
    estimated = config["estimated"]
    if not isinstance(estimated, dict):
        raise DataError("train-config: estimated must be an object", code="train-config")
    for key in ("steps", "minutes", "vram_gib"):
        if key not in estimated:
            raise DataError(f"train-config: estimated.{key} is required", code="train-config")
    steps = estimated["steps"]
    if isinstance(steps, bool) or not isinstance(steps, int) or steps < 0:
        raise DataError("train-config: estimated.steps must be a non-negative integer", code="train-config")
    for key in ("minutes", "vram_gib"):
        value = estimated[key]
        if isinstance(value, bool) or not isinstance(value, (int, float)) or value < 0:
            raise DataError(f"train-config: estimated.{key} must be a non-negative number", code="train-config")
    if "output_dir" in config and (
        not isinstance(config["output_dir"], str) or not config["output_dir"].strip()
    ):
        raise DataError("train-config: output_dir must be a non-empty string", code="train-config")


def write_train_config(out_dir: Path | str, config: dict[str, Any]) -> Path:
    """Validate, then write ``train_config.json`` atomically. Never starts anything."""
    validate_train_config(config, require_output_dir=True)
    path = Path(out_dir)
    path.mkdir(parents=True, exist_ok=True)
    target = path / TRAIN_CONFIG_NAME
    payload = (json.dumps(config, ensure_ascii=True, indent=2) + "\n").encode("utf-8")
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


# --- the plan ---------------------------------------------------------------


@dataclass(frozen=True)
class TrainPlan:
    """Outcome of a feasibility judgement. ``feasible`` is only true with no reasons."""

    feasible: bool
    reasons: list[str] = field(default_factory=list)
    config: dict[str, Any] = field(default_factory=dict)
    estimated: dict[str, Any] = field(default_factory=dict)
    dataset: DatasetSummary | None = None
    cuda: CudaProbe | None = None
    params_billions: float = 0.0

    def to_dict(self) -> dict[str, Any]:
        return {
            "feasible": self.feasible,
            "reasons": list(self.reasons),
            "estimated": dict(self.estimated),
            "params_billions": self.params_billions,
            "sample_count": self.dataset.sample_count if self.dataset else 0,
            "split_counts": dict(self.dataset.split_counts) if self.dataset else {},
            "dataset_hash": self.dataset.dataset_hash if self.dataset else "",
            "cuda": self.cuda.to_dict() if self.cuda else {},
            "config": dict(self.config),
        }


ENVIRONMENT_REASONS = frozenset({"no-cuda-device", "insufficient-vram"})


def exit_code_for_plan(train_plan: TrainPlan) -> int:
    """0 feasible, 3 environment gate, 1 data gate (contract 4.2 exit codes)."""
    if train_plan.feasible:
        return 0
    if ENVIRONMENT_REASONS.intersection(train_plan.reasons):
        return 3
    return 1


def plan(
    dataset_dir: Path | str,
    *,
    base_model: str,
    budget: Budget | None = None,
    probe: CudaProbe | None = None,
) -> TrainPlan:
    """Judge feasibility. Read-only: no writes, no network, no child process.

    ``probe`` is an optional seam for tests (``probe=`` a fake :class:`CudaProbe`);
    leaving it ``None`` uses :func:`probe_cuda`, which is what production and the
    CLI do.
    """
    if not isinstance(base_model, str) or not base_model.strip():
        raise UsageError("plan: base_model must be a non-empty string", code="base-model")
    effective_budget = budget or Budget()
    effective_budget.validate()

    summary = load_dataset(dataset_dir)
    environment = probe if probe is not None else probe_cuda()

    params_billions = estimate_params_billions(base_model)
    vram_gib = arithmetic_check(estimate_vram_gib(params_billions, effective_budget))
    steps = estimate_steps(summary.sample_count, effective_budget)
    minutes = arithmetic_check(estimate_minutes(steps, params_billions))

    reasons: list[str] = []
    if not environment.available or environment.device_count < 1:
        reasons.append("no-cuda-device")
    elif environment.total_vram_gib < vram_gib:
        reasons.append("insufficient-vram")
    if summary.sample_count < effective_budget.min_samples:
        reasons.append("dataset-too-small")
    if vram_gib > effective_budget.max_vram_gib:
        reasons.append("exceeds-vram-budget")
    if minutes > effective_budget.max_minutes:
        reasons.append("exceeds-time-budget")

    estimated = {
        "steps": steps,
        "minutes": round(minutes, 2),
        "vram_gib": round(vram_gib, 2),
    }
    config = build_train_config(
        base_model=base_model.strip(),
        dataset_dir=str(summary.path),
        dataset_hash=summary.dataset_hash,
        eval_every=int(summary.manifest.get("eval_every", DEFAULT_EVAL_EVERY)),
        budget=effective_budget,
        estimated=estimated,
    )
    return TrainPlan(
        feasible=not reasons,
        reasons=reasons,
        config=config,
        estimated=estimated,
        dataset=summary,
        cuda=environment,
        params_billions=params_billions,
    )


def arithmetic_check(value: float) -> float:
    """Guard against NaN/inf sneaking into an estimate (kept tiny on purpose)."""
    if math.isnan(value) or math.isinf(value):
        raise DataError("estimate: non-finite value", code="estimate")
    return value