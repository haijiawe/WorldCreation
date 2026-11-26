"""Feasibility planning tests: the three hard gates, the seam, and read-only behaviour."""

from __future__ import annotations

import json
import math

import pytest

from worldcreation_training.dataset import JSONL_NAME
from worldcreation_training.errors import DataError, UsageError
from worldcreation_training.plan import (
    ALLOWED_CONFIG_KEYS,
    CUDA_ENV_VAR,
    DEFAULT_PARAMS_BILLIONS,
    TRAIN_CONFIG_NAME,
    Budget,
    CudaProbe,
    estimate_minutes,
    estimate_params_billions,
    estimate_steps,
    estimate_vram_gib,
    exit_code_for_plan,
    plan,
    probe_cuda,
    validate_train_config,
    write_train_config,
)


def cuda(*, gib: float = 16.0, available: bool = True, devices: int = 1) -> CudaProbe:
    """A simulated device, so the gates are exercised without touching hardware."""
    return CudaProbe(
        available=available,
        device_count=devices if available else 0,
        total_vram_gib=gib if available else 0.0,
        name="simulated",
        source="test",
    )


# --- hard gate 1: no CUDA device -------------------------------------------


def test_no_cuda_device_is_reported(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    train_plan = plan(dataset, base_model="qwen2.5-7b-instruct", probe=cuda(available=False))

    assert train_plan.feasible is False
    assert "no-cuda-device" in train_plan.reasons
    assert train_plan.config == {} or train_plan.config["base_model"] == "qwen2.5-7b-instruct"
    assert train_plan.cuda.available is False
    assert exit_code_for_plan(train_plan) == 3


def test_zero_devices_also_counts_as_no_device(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    train_plan = plan(dataset, base_model="m", probe=cuda(gib=16.0, devices=0))
    assert "no-cuda-device" in train_plan.reasons


# --- hard gate 2: insufficient VRAM ----------------------------------------


def test_insufficient_vram_is_reported(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    train_plan = plan(dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=4.0))

    assert train_plan.feasible is False
    assert "insufficient-vram" in train_plan.reasons
    assert train_plan.estimated["vram_gib"] > 4.0
    assert exit_code_for_plan(train_plan) == 3


def test_a_larger_model_needs_more_vram_and_can_fail_on_the_same_card(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    fits = plan(dataset, base_model="tiny-7b", probe=cuda(gib=8.0))
    fails = plan(dataset, base_model="huge-72b", probe=cuda(gib=8.0))
    assert "insufficient-vram" not in fits.reasons
    assert "insufficient-vram" in fails.reasons
    assert fails.estimated["vram_gib"] > fits.estimated["vram_gib"]


# --- hard gate 3: dataset too small ----------------------------------------


def test_dataset_too_small_is_reported(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    train_plan = plan(dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=16.0))

    assert train_plan.feasible is False
    assert "dataset-too-small" in train_plan.reasons
    assert train_plan.dataset.sample_count == 30
    assert exit_code_for_plan(train_plan) == 1, "a data gate is exit 1, not an environment gate"


def test_dataset_too_small_is_the_only_reason_when_the_hardware_fits(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    train_plan = plan(dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=16.0))
    assert train_plan.reasons == ["dataset-too-small"]


def test_the_minimum_sample_count_is_fixed_at_one_hundred():
    assert Budget().min_samples == 100


# --- feasible path ---------------------------------------------------------


def test_a_fitting_job_is_feasible(exported_dataset):
    dataset, manifest = exported_dataset(worlds=3, per_world=40)
    train_plan = plan(dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=16.0))

    assert train_plan.feasible is True
    assert train_plan.reasons == []
    assert exit_code_for_plan(train_plan) == 0
    assert train_plan.dataset.sample_count == 120
    assert train_plan.estimated["steps"] == 24
    assert train_plan.estimated["vram_gib"] == pytest.approx(6.17, abs=0.01)
    assert train_plan.estimated["minutes"] > 0
    assert train_plan.config["dataset_hash"] == manifest["dataset_hash"]
    assert train_plan.config["eval_every"] == manifest["eval_every"]
    validate_train_config(train_plan.config)


# --- budget gates ----------------------------------------------------------


def test_the_declared_vram_budget_can_fail_a_job_that_fits_the_card(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    train_plan = plan(
        dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=16.0), budget=Budget(max_vram_gib=4.0)
    )
    assert train_plan.feasible is False
    assert "exceeds-vram-budget" in train_plan.reasons
    assert "insufficient-vram" not in train_plan.reasons
    assert exit_code_for_plan(train_plan) == 1


def test_the_declared_time_budget_can_fail_a_job_that_fits_the_card(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    train_plan = plan(
        dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=16.0), budget=Budget(max_minutes=0.0)
    )
    assert "exceeds-time-budget" in train_plan.reasons
    assert exit_code_for_plan(train_plan) == 1


# --- plan is read-only -----------------------------------------------------


def test_plan_does_not_touch_the_dataset_directory(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=60)

    def snapshot() -> dict[str, tuple[int, int]]:
        return {
            path.name: (path.stat().st_size, path.stat().st_mtime_ns)
            for path in sorted(dataset.iterdir())
        }

    before = snapshot()
    plan(dataset, base_model="qwen2.5-7b-instruct", probe=cuda(gib=16.0))
    assert snapshot() == before


def test_plan_does_not_create_a_train_config(exported_dataset, tmp_path):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    plan(dataset, base_model="m-7b", probe=cuda(gib=16.0))
    assert not (dataset / TRAIN_CONFIG_NAME).exists()
    assert not list(tmp_path.rglob(TRAIN_CONFIG_NAME))


# --- estimates -------------------------------------------------------------


def test_estimate_params_billions_reads_the_model_id():
    assert estimate_params_billions("qwen2.5-7b-instruct") == 7.0
    assert estimate_params_billions("meta-llama/Llama-3.1-8B") == 8.0
    assert estimate_params_billions("x-72b") == 72.0
    assert estimate_params_billions("tiny-0.5b") == 0.5
    assert estimate_params_billions("no-size-here") == DEFAULT_PARAMS_BILLIONS
    assert estimate_params_billions("") == DEFAULT_PARAMS_BILLIONS
    assert estimate_params_billions("absurd-9000b") == DEFAULT_PARAMS_BILLIONS


def test_estimate_vram_grows_with_model_and_sequence_length():
    small = estimate_vram_gib(7.0, Budget())
    large = estimate_vram_gib(13.0, Budget())
    longer = estimate_vram_gib(7.0, Budget(max_seq_len=4096))
    assert small < large
    assert small < longer
    assert small == pytest.approx(6.17, abs=0.01)


def test_estimate_steps_rounds_up_per_epoch():
    assert estimate_steps(120, Budget()) == 24
    assert estimate_steps(1, Budget()) == 3
    assert estimate_steps(0, Budget()) == 0
    assert estimate_steps(120, Budget(epochs=1)) == 8


def test_estimate_minutes_is_positive_and_grows_with_size():
    assert estimate_minutes(24, 7.0) == pytest.approx(0.346, abs=0.001)
    assert estimate_minutes(24, 72.0) > estimate_minutes(24, 7.0)
    assert estimate_minutes(0, 7.0) == 0.0


# --- budget validation -----------------------------------------------------


@pytest.mark.parametrize(
    "overrides",
    [
        {"epochs": 0},
        {"epochs": 21},
        {"batch_size": 0},
        {"batch_size": 65},
        {"grad_accum": 0},
        {"max_seq_len": 64},
        {"learning_rate": 1.0},
        {"lora_rank": 0},
        {"lora_dropout": 0.9},
        {"method": "magic"},
        {"max_vram_gib": -1.0},
        {"max_minutes": -1.0},
        {"epochs": True},
        {"max_vram_gib": "8"},
    ],
)
def test_invalid_budgets_are_usage_errors(overrides):
    with pytest.raises(UsageError) as excinfo:
        Budget(**overrides).validate()
    assert excinfo.value.exit_code == 2
    assert excinfo.value.code == "budget"


def test_plan_rejects_an_empty_base_model(exported_dataset):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    with pytest.raises(UsageError) as excinfo:
        plan(dataset, base_model="   ", probe=cuda(gib=16.0))
    assert excinfo.value.code == "base-model"


def test_plan_rejects_a_missing_dataset(tmp_path):
    with pytest.raises(DataError) as excinfo:
        plan(tmp_path / "absent", base_model="m-7b", probe=cuda(gib=16.0))
    assert excinfo.value.code == "dataset-missing"


def test_plan_rejects_a_tampered_dataset(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=10)
    jsonl = dataset / JSONL_NAME
    jsonl.write_text(jsonl.read_text(encoding="utf-8").replace("forage", "rest"), encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        plan(dataset, base_model="m-7b", probe=cuda(gib=16.0))
    assert excinfo.value.code == "manifest-hash-mismatch"


# --- train config ----------------------------------------------------------


def test_generated_config_has_only_whitelisted_keys(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    train_plan = plan(dataset, base_model="m-7b", probe=cuda(gib=16.0))
    assert set(train_plan.config) <= set(ALLOWED_CONFIG_KEYS)


def test_config_rejects_unknown_keys(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    config = dict(plan(dataset, base_model="m-7b", probe=cuda(gib=16.0)).config)
    config["train_forever"] = True
    with pytest.raises(DataError) as excinfo:
        validate_train_config(config)
    assert excinfo.value.code == "train-config-unknown-key"


def test_config_rejects_missing_keys(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    config = dict(plan(dataset, base_model="m-7b", probe=cuda(gib=16.0)).config)
    del config["seed"]
    with pytest.raises(DataError) as excinfo:
        validate_train_config(config)
    assert excinfo.value.code == "train-config-missing-key"


@pytest.mark.parametrize(
    "key, value",
    [
        ("epochs", 0),
        ("epochs", 99),
        ("batch_size", 0),
        ("max_seq_len", 4),
        ("learning_rate", 1.0),
        ("lora_dropout", 2.0),
        ("seed", -1),
        ("eval_every", 1),
        ("dataset_hash", "not-a-hash"),
        ("method", "magic"),
        ("base_model", ""),
        ("epochs", True),
        ("epochs", "3"),
        ("estimated", {"steps": -1, "minutes": 1.0, "vram_gib": 1.0}),
        ("estimated", {"steps": 1, "minutes": -1.0, "vram_gib": 1.0}),
        ("estimated", {"steps": 1, "minutes": 1.0}),
        ("estimated", "nope"),
    ],
)
def test_config_rejects_out_of_range_values(exported_dataset, key, value):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    config = dict(plan(dataset, base_model="m-7b", probe=cuda(gib=16.0)).config)
    config[key] = value
    with pytest.raises(DataError):
        validate_train_config(config)


def test_config_accepts_an_optional_output_dir(exported_dataset, tmp_path):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    config = dict(plan(dataset, base_model="m-7b", probe=cuda(gib=16.0)).config)
    with pytest.raises(DataError) as excinfo:
        validate_train_config(config, require_output_dir=True)
    assert excinfo.value.code == "train-config-missing-key"

    config["output_dir"] = str(tmp_path / "run")
    validate_train_config(config, require_output_dir=True)


def test_write_train_config_writes_json_atomically(exported_dataset, tmp_path):
    dataset, _ = exported_dataset(worlds=2, per_world=60)
    config = dict(plan(dataset, base_model="m-7b", probe=cuda(gib=16.0)).config)
    out = tmp_path / "run"
    config["output_dir"] = str(out)
    written = write_train_config(out, config)

    assert written == out / TRAIN_CONFIG_NAME
    assert json.loads(written.read_text(encoding="utf-8")) == config
    assert not list(out.glob("*.tmp")), "the temp file must be replaced, not left behind"


def test_write_train_config_refuses_an_invalid_config(tmp_path):
    with pytest.raises(DataError):
        write_train_config(tmp_path / "run", {"schema_version": 1})


# --- CUDA probe seam -------------------------------------------------------


def test_probe_env_none_reports_no_device(monkeypatch):
    monkeypatch.setenv(CUDA_ENV_VAR, "none")
    probe = probe_cuda()
    assert probe.available is False
    assert probe.device_count == 0
    assert probe.source == "env:none"


def test_probe_env_gib_simulates_a_device(monkeypatch):
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:12.5")
    probe = probe_cuda()
    assert probe.available is True
    assert probe.device_count == 1
    assert probe.total_vram_gib == 12.5
    assert probe.source == "env:gib"


@pytest.mark.parametrize("value", ["gib:not-a-number", "gib:-1", "banana"])
def test_probe_env_rejects_bad_values(monkeypatch, value):
    monkeypatch.setenv(CUDA_ENV_VAR, value)
    with pytest.raises(UsageError) as excinfo:
        probe_cuda()
    assert excinfo.value.code == "cuda-env"


def test_probe_real_environment_never_raises():
    """Whatever this machine has, the probe returns a probe object, not an exception."""
    probe = probe_cuda()
    assert isinstance(probe, CudaProbe)
    assert probe.source in {"ctypes-cuda", "torch", "none", "env:none"}
    assert probe.device_count >= 0
    assert probe.total_vram_gib >= 0.0
    assert math.isfinite(probe.total_vram_gib)


def test_probe_survives_a_broken_driver(monkeypatch):
    """A driver query that explodes degrades to "no device", never to an exception."""
    import ctypes
    import importlib

    plan_module = importlib.import_module("worldcreation_training.plan")

    def boom(*_args, **_kwargs):
        raise OSError("simulated driver failure")

    monkeypatch.setattr(ctypes, "WinDLL", boom, raising=False)
    monkeypatch.setattr(ctypes, "CDLL", boom, raising=False)
    monkeypatch.delenv(CUDA_ENV_VAR, raising=False)
    monkeypatch.setattr(plan_module, "_probe_via_torch", lambda: None)

    probe = probe_cuda()
    assert probe.available is False
    assert probe.source == "none"