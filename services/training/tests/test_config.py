"""Tests for the reproducible training config (contract 5.1.2 / proofs 6-10).

Two properties carry the whole feature:

* the *document* is frozen -- defaults, key order, logical dataset path;
* the *hash* is honest -- an independent ``hashlib`` recompute matches, and it
  cannot include itself.

Everything here is arithmetic and JSON: no GPU, no training, no network.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

import pytest

from worldcreation_training.cli import main
from worldcreation_training.config import (
    CONFIG_KEYS,
    CONFIG_NAME,
    CONFIG_SCHEMA_VERSION,
    CREATED_BY,
    DEFAULT_TARGET_MODULES,
    GUARDRAIL_CODES,
    HASHED_KEYS,
    METHOD,
    REASON_CODES,
    TrainKnobs,
    build_config,
    compute_config_hash,
    config_summary_lines,
    exit_code_for_reasons,
    logical_dataset_name,
    render_config,
    validate_config_document,
    write_config,
)
from worldcreation_training.errors import DataError, UsageError
from worldcreation_training.plan import CUDA_ENV_VAR, CudaProbe
from conftest import make_sample, world_id_for


def run_cli(*argv: str) -> int:
    return main(list(argv))


def big_dataset(dataset_factory, name: str = "dataset"):
    """120 samples over 3 worlds: above the 100-sample hard gate."""
    samples = []
    for world_index in range(3):
        world = world_id_for(world_index)
        content_hash = hashlib.sha256(world.encode("utf-8")).hexdigest()
        for n in range(40):
            samples.append(
                make_sample(
                    world,
                    n,
                    split="eval" if (world_index == 0 and n < 12) else "train",
                    prompt=f"prompt {world_index}-{n}",
                    completion=f"completion {world_index}-{n}",
                    content_hash=content_hash,
                )
            )
    return dataset_factory(samples, name=name)


def cuda(*, gib: float = 16.0, available: bool = True, devices: int = 1) -> CudaProbe:
    return CudaProbe(
        available=available, device_count=devices, total_vram_gib=gib, source="test"
    )


#: The frozen training/lora blocks (contract 5.1.2). Changing one of these
#: requires a README change and a test change -- that is the point of this test.
FROZEN_LORA = {"r": 16, "alpha": 32, "dropout": 0.05, "target_modules": list(DEFAULT_TARGET_MODULES)}
FROZEN_TRAINING = {
    "epochs": 3,
    "micro_batch_size": 1,
    "gradient_accumulation_steps": 8,
    "learning_rate": 0.0002,
    "warmup_ratio": 0.03,
    "max_seq_len": 2048,
    "seed": 42,
    "bf16": True,
    "gradient_checkpointing": True,
}


# --- the document -----------------------------------------------------------


def test_config_keys_are_the_frozen_list_in_order(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    assert list(config) == list(CONFIG_KEYS)
    assert CONFIG_KEYS == (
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
    assert HASHED_KEYS == tuple(key for key in CONFIG_KEYS if key != "config_hash")


def test_defaults_match_the_contract_exactly(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    assert config["schema_version"] == CONFIG_SCHEMA_VERSION == 1
    assert config["method"] == METHOD == "sft-lora"
    assert config["lora"] == FROZEN_LORA
    assert config["training"] == FROZEN_TRAINING
    assert config["created_by"] == CREATED_BY == {
        "tool": "worldcreation-training",
        "schema_version": 1,
    }
    assert list(config["lora"]) == ["r", "alpha", "dropout", "target_modules"]
    assert list(config["training"]) == list(FROZEN_TRAINING)
    assert list(config["dataset"]) == [
        "path",
        "dataset_hash",
        "sample_count",
        "split_counts",
        "content_hashes",
    ]
    assert list(config["plan"]) == ["estimated_vram_gib", "estimated_step_hours", "reason_codes"]


def test_dataset_block_copies_the_dataset_summary(dataset_factory):
    dataset = big_dataset(dataset_factory)
    config = build_config(dataset, base_model="m", probe=cuda()).config
    assert config["dataset"]["path"] == dataset.name
    assert config["dataset"]["sample_count"] == 120
    assert config["dataset"]["split_counts"] == {"train": 108, "eval": 12}
    assert config["dataset"]["dataset_hash"] == hashlib.sha256(
        (dataset / "sft.jsonl").read_bytes()
    ).hexdigest()
    assert len(config["dataset"]["content_hashes"]) == 3


def test_plan_block_carries_positive_estimates_and_no_reasons(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    plan = config["plan"]
    assert plan["reason_codes"] == []
    assert plan["estimated_vram_gib"] > 0
    assert plan["estimated_step_hours"] > 0
    assert round(plan["estimated_vram_gib"], 2) == plan["estimated_vram_gib"]
    assert round(plan["estimated_step_hours"], 6) == plan["estimated_step_hours"]


def test_render_is_ascii_json_that_round_trips(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    text = render_config(config)
    assert text.endswith("\n")
    assert json.loads(text) == config
    text.encode("ascii")  # GBK console: non-ASCII would be an encode error later
    assert list(json.loads(text)) == list(CONFIG_KEYS)


# --- the hash (proofs 6 and 7) ----------------------------------------------


def test_hash_is_recomputed_independently_with_hashlib(dataset_factory):
    """The only proof that ``config_hash`` does not include itself."""
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    body = {key: value for key, value in config.items() if key != "config_hash"}
    encoded = json.dumps(
        body, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")
    assert hashlib.sha256(encoded).hexdigest() == config["config_hash"]
    assert len(config["config_hash"]) == 64
    assert config["config_hash"] == config["config_hash"].lower()


def test_hash_of_a_document_is_independent_of_its_own_hash_field(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    digest = config["config_hash"]
    for replacement in ("0" * 64, "", "not-a-hash"):
        tampered = dict(config)
        tampered["config_hash"] = replacement
        assert compute_config_hash(tampered) == digest


def test_same_input_produces_byte_identical_output(dataset_factory):
    dataset = big_dataset(dataset_factory)
    first = build_config(dataset, base_model="m", probe=cuda())
    second = build_config(dataset, base_model="m", probe=cuda())
    assert first.config == second.config
    assert render_config(first.config) == render_config(second.config)
    assert first.config["config_hash"] == second.config["config_hash"]


@pytest.mark.parametrize(
    "knobs",
    [
        {"epochs": 4},
        {"micro_batch_size": 2},
        {"gradient_accumulation_steps": 4},
        {"learning_rate": 0.0001},
        {"warmup_ratio": 0.05},
        {"max_seq_len": 1024},
        {"seed": 43},
        {"r": 8, "alpha": 16},
        {"dropout": 0.1},
        {"target_modules": ("q_proj", "v_proj")},
        {"bf16": False},
        {"gradient_checkpointing": False},
    ],
)
def test_any_hyperparameter_change_changes_the_hash(dataset_factory, knobs):
    dataset = big_dataset(dataset_factory)
    baseline = build_config(dataset, base_model="m", probe=cuda()).config["config_hash"]
    changed = build_config(
        dataset, base_model="m", probe=cuda(), knobs=TrainKnobs(**knobs)
    ).config["config_hash"]
    assert changed != baseline


def test_a_different_base_model_changes_the_hash(dataset_factory):
    dataset = big_dataset(dataset_factory)
    a = build_config(dataset, base_model="model-a", probe=cuda()).config["config_hash"]
    b = build_config(dataset, base_model="model-b", probe=cuda()).config["config_hash"]
    assert a != b


def test_a_different_dataset_changes_the_hash(dataset_factory):
    first = big_dataset(dataset_factory, name="one")
    second = big_dataset(dataset_factory, name="two")
    # Same sample bytes but a different directory name -> different logical path.
    a = build_config(first, base_model="m", probe=cuda()).config["config_hash"]
    b = build_config(second, base_model="m", probe=cuda()).config["config_hash"]
    assert a != b


# --- logical dataset path (proof 9) -----------------------------------------


def test_dataset_path_is_the_directory_name_not_the_absolute_path(dataset_factory):
    dataset = big_dataset(dataset_factory)
    config = build_config(dataset, base_model="m", probe=cuda()).config
    path = config["dataset"]["path"]
    assert path == dataset.name == "dataset"
    assert ":" not in path
    assert "\\" not in path
    assert "/" not in path
    assert not Path(path).is_absolute()
    assert str(dataset) not in render_config(config)


def test_logical_name_of_an_absolute_dataset_path_is_its_basename(tmp_path):
    assert logical_dataset_name(tmp_path / "my-run") == "my-run"


def test_document_with_an_absolute_dataset_path_is_rejected(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    for bad in ("D:\\data\\set", "/abs/set", "C:set", ""):
        document = json.loads(json.dumps(config))
        document["dataset"]["path"] = bad
        document["config_hash"] = compute_config_hash(document)
        with pytest.raises(DataError) as excinfo:
            validate_config_document(document)
        assert excinfo.value.code == "config-path-not-logical"


# --- guardrails (proof 10) --------------------------------------------------


@pytest.mark.parametrize(
    ("knobs", "code"),
    [
        ({"r": 12, "alpha": 24}, "bad-lora-rank"),
        ({"r": 0, "alpha": 0}, "bad-lora-rank"),
        ({"r": 512, "alpha": 1024}, "bad-lora-rank"),
        ({"alpha": 33}, "bad-lora-alpha"),
        ({"alpha": 16}, "bad-lora-alpha"),
        ({"dropout": 0.0}, "bad-lora-dropout"),
        ({"dropout": 1.0}, "bad-lora-dropout"),
        ({"epochs": 0}, "bad-epochs"),
        ({"epochs": -1}, "bad-epochs"),
        ({"micro_batch_size": 8, "gradient_accumulation_steps": 16}, "bad-batch-accum"),
        ({"micro_batch_size": 65}, "bad-batch-accum"),
        ({"learning_rate": 0.0}, "bad-learning-rate"),
        ({"learning_rate": 0.002}, "bad-learning-rate"),
        ({"max_seq_len": 2000}, "bad-max-seq-len"),
        ({"max_seq_len": 8192 + 128}, "bad-max-seq-len"),
        ({"max_seq_len": 64}, "bad-max-seq-len"),
        ({"seed": -1}, "bad-seed"),
        ({"warmup_ratio": 1.0}, "bad-warmup-ratio"),
        ({"warmup_ratio": -0.1}, "bad-warmup-ratio"),
        ({"target_modules": ()}, "bad-lora-target-modules"),
    ],
)
def test_guardrails_raise_usage_errors_with_closed_codes(dataset_factory, knobs, code):
    dataset = big_dataset(dataset_factory)
    with pytest.raises(UsageError) as excinfo:
        build_config(dataset, base_model="m", probe=cuda(), knobs=TrainKnobs(**knobs))
    assert excinfo.value.code == code
    assert excinfo.value.exit_code == 2
    assert code in GUARDRAIL_CODES


def test_guardrail_codes_are_a_sorted_closed_set():
    assert isinstance(GUARDRAIL_CODES, tuple)
    assert list(GUARDRAIL_CODES) == sorted(GUARDRAIL_CODES)
    assert len(set(GUARDRAIL_CODES)) == len(GUARDRAIL_CODES)
    # The seven contract codes are all present.
    assert {
        "bad-lora-rank",
        "bad-lora-alpha",
        "bad-lora-dropout",
        "bad-epochs",
        "bad-batch-accum",
        "bad-learning-rate",
        "bad-max-seq-len",
    } <= set(GUARDRAIL_CODES)


def test_guardrail_failure_via_cli_exits_two_and_writes_nothing(
    dataset_factory, tmp_path, monkeypatch, capsys
):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    out = tmp_path / CONFIG_NAME
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--lora-rank", "12", "--out", str(out)) == 2
    assert not out.exists()
    assert "ERROR bad-lora-rank" in capsys.readouterr().err


@pytest.mark.parametrize(
    ("flag", "value", "code"),
    [
        ("--lora-rank", "12", "bad-lora-rank"),
        ("--lora-alpha", "33", "bad-lora-alpha"),
        ("--lora-dropout", "1.0", "bad-lora-dropout"),
        ("--epochs", "0", "bad-epochs"),
        ("--micro-batch-size", "65", "bad-batch-accum"),
        ("--learning-rate", "0.002", "bad-learning-rate"),
        ("--max-seq-len", "2000", "bad-max-seq-len"),
        ("--seed", "-1", "bad-seed"),
        ("--warmup-ratio", "1.0", "bad-warmup-ratio"),
    ],
)
def test_every_guardrail_has_a_cli_error_path(
    dataset_factory, monkeypatch, capsys, flag, value, code
):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", flag, value, "--json") == 2
    assert f"ERROR {code}" in capsys.readouterr().err


# --- hard gates -------------------------------------------------------------


def test_exit_code_for_reasons_is_three_for_any_unmet_hard_gate():
    """Contract 5.1.2: an unmet hard gate means exit 3, whatever the gate.

    ``plan`` keeps contract 4.2's split (``dataset-too-small`` -> 1, pinned by
    the slice-1 tests); ``config`` is specified separately and exits 3 for every
    gate, which is why this function does not look at which code it got.
    """
    assert exit_code_for_reasons([]) == 0
    assert exit_code_for_reasons(["no-cuda-device"]) == 3
    assert exit_code_for_reasons(["insufficient-vram"]) == 3
    assert exit_code_for_reasons(["dataset-too-small"]) == 3
    assert exit_code_for_reasons(["dataset-too-small", "no-cuda-device"]) == 3
    assert set(REASON_CODES) == {"no-cuda-device", "insufficient-vram", "dataset-too-small"}


def test_no_cuda_still_produces_a_config_and_exits_three(dataset_factory):
    bundle = build_config(
        big_dataset(dataset_factory),
        base_model="m",
        probe=cuda(gib=0.0, available=False, devices=0),
    )
    assert bundle.exit_code == 3
    assert bundle.reason_codes == ("no-cuda-device",)
    assert bundle.config["plan"]["reason_codes"] == ["no-cuda-device"]
    assert bundle.config["config_hash"]  # the document exists and is hashed


def test_insufficient_vram_exits_three_and_names_the_gate(dataset_factory):
    bundle = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda(gib=0.5))
    assert bundle.exit_code == 3
    assert bundle.reason_codes == ("insufficient-vram",)
    assert bundle.config["plan"]["estimated_vram_gib"] > 0.5


def test_too_small_dataset_exits_three_and_still_produces_a_config(dataset_factory):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(5)])
    bundle = build_config(dataset, base_model="m", probe=cuda())
    assert bundle.exit_code == 3
    assert bundle.reason_codes == ("dataset-too-small",)
    assert bundle.config["dataset"]["sample_count"] == 5


def test_all_gates_satisfied_exits_zero(dataset_factory):
    bundle = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda())
    assert bundle.exit_code == 0
    assert bundle.reason_codes == ()


def test_cli_exit_codes_follow_the_gates(dataset_factory, monkeypatch, tmp_path):
    dataset = big_dataset(dataset_factory)
    out = tmp_path / "cfg.json"

    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--out", str(out)) == 0

    monkeypatch.setenv(CUDA_ENV_VAR, "none")
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--json") == 3

    monkeypatch.setenv(CUDA_ENV_VAR, "gib:0.5")
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--json") == 3


def test_cli_writes_the_config_even_when_the_gate_fails(dataset_factory, monkeypatch, tmp_path):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "none")
    out = tmp_path / "cfg.json"
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--out", str(out)) == 3
    document = json.loads(out.read_text(encoding="utf-8"))
    assert document["plan"]["reason_codes"] == ["no-cuda-device"]
    validate_config_document(document)


# --- writing ----------------------------------------------------------------


def test_write_then_reload_recomputes_the_same_hash(dataset_factory, tmp_path):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    path = write_config(tmp_path / CONFIG_NAME, config)
    document = json.loads(path.read_text(encoding="utf-8"))
    assert document == config
    assert compute_config_hash(document) == document["config_hash"]
    validate_config_document(document)


def test_write_is_atomic_and_leaves_no_temp_file(dataset_factory, tmp_path):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    out_dir = tmp_path / "runs"
    write_config(out_dir / CONFIG_NAME, config)
    assert [path.name for path in out_dir.iterdir()] == [CONFIG_NAME]


def test_json_mode_writes_nothing_unless_out_is_given(dataset_factory, monkeypatch, tmp_path, capsys):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    monkeypatch.chdir(tmp_path)
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--json") == 0
    printed = capsys.readouterr().out
    assert list(json.loads(printed)) == list(CONFIG_KEYS)
    assert not (tmp_path / CONFIG_NAME).exists()

    target = tmp_path / "explicit.json"
    assert (
        run_cli(
            "config",
            "--dataset",
            str(dataset),
            "--base-model",
            "m",
            "--json",
            "--out",
            str(target),
        )
        == 0
    )
    assert json.loads(target.read_text(encoding="utf-8")) ["config_hash"] == json.loads(printed)["config_hash"]


def test_default_mode_writes_train_config_json_into_the_cwd(dataset_factory, monkeypatch, tmp_path, capsys):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    monkeypatch.chdir(tmp_path)
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m") == 0
    written = tmp_path / CONFIG_NAME
    assert written.is_file()
    assert CONFIG_NAME == "train_config.json"
    out = capsys.readouterr().out
    assert "CONFIG OK" in out
    assert "wrote" in out


def test_out_directory_gets_the_standard_filename(dataset_factory, monkeypatch, tmp_path):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    out_dir = tmp_path / "runs"
    out_dir.mkdir()
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--out", str(out_dir)) == 0
    assert (out_dir / CONFIG_NAME).is_file()


def test_two_cli_json_runs_are_byte_identical(dataset_factory, monkeypatch, capsys):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--json") == 0
    first = capsys.readouterr().out
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--json") == 0
    second = capsys.readouterr().out
    assert first == second


def test_epochs_flag_changes_the_written_hash(dataset_factory, monkeypatch, tmp_path):
    dataset = big_dataset(dataset_factory)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    default_path = tmp_path / "a.json"
    epochs_path = tmp_path / "b.json"
    assert run_cli("config", "--dataset", str(dataset), "--base-model", "m", "--out", str(default_path)) == 0
    assert (
        run_cli(
            "config", "--dataset", str(dataset), "--base-model", "m", "--epochs", "4", "--out", str(epochs_path)
        )
        == 0
    )
    a = json.loads(default_path.read_text(encoding="utf-8"))
    b = json.loads(epochs_path.read_text(encoding="utf-8"))
    assert a["training"]["epochs"] == 3
    assert b["training"]["epochs"] == 4
    assert a["config_hash"] != b["config_hash"]


# --- document validation ----------------------------------------------------


def test_stale_hash_after_an_edit_is_rejected(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    document = json.loads(json.dumps(config))
    document["training"]["learning_rate"] = 0.001
    with pytest.raises(DataError) as excinfo:
        validate_config_document(document)
    assert excinfo.value.code == "config-hash-mismatch"
    assert excinfo.value.exit_code == 1


def test_unknown_and_missing_keys_are_rejected(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config

    extra = json.loads(json.dumps(config))
    extra["surprise"] = 1
    with pytest.raises(DataError) as excinfo:
        validate_config_document(extra)
    assert excinfo.value.code == "config-document-unknown-key"

    missing = json.loads(json.dumps(config))
    del missing["lora"]
    with pytest.raises(DataError) as excinfo:
        validate_config_document(missing)
    assert excinfo.value.code == "config-document-missing"


def test_unknown_reason_code_is_rejected(dataset_factory):
    config = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda()).config
    document = json.loads(json.dumps(config))
    document["plan"]["reason_codes"] = ["made-up"]
    document["config_hash"] = compute_config_hash(document)
    with pytest.raises(DataError) as excinfo:
        validate_config_document(document)
    assert excinfo.value.code == "config-reason-code"


def test_non_object_document_is_rejected():
    with pytest.raises(DataError) as excinfo:
        validate_config_document(["not", "an", "object"])
    assert excinfo.value.code == "config-document"


def test_empty_base_model_is_a_usage_error(dataset_factory):
    with pytest.raises(UsageError) as excinfo:
        build_config(big_dataset(dataset_factory), base_model="   ", probe=cuda())
    assert excinfo.value.code == "base-model"
    assert excinfo.value.exit_code == 2


def test_summary_lines_are_ascii_and_mention_the_hash(dataset_factory):
    bundle = build_config(big_dataset(dataset_factory), base_model="m", probe=cuda())
    lines = config_summary_lines(bundle)
    text = "\n".join(lines)
    text.encode("ascii")
    assert bundle.config["config_hash"] in text
    assert "hard_gates -" in text
    assert any("train 108 eval 12" in line for line in lines)