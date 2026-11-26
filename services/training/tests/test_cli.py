"""CLI behaviour: exit codes, help, the dry-run contract, and "never spawn"."""

from __future__ import annotations

import json
import os
import subprocess
import sys

import pytest

from worldcreation_training.cli import main
from worldcreation_training.dataset import MANIFEST_NAME
from worldcreation_training.evalreport import (
    DISCLAIMER as EVAL_REPORT_DISCLAIMER,
    EVAL_REPORT_KEYS,
    EVAL_REPORT_NAME,
    EVAL_REPORT_SCHEMA_VERSION,
)
from worldcreation_training.plan import CUDA_ENV_VAR, TRAIN_CONFIG_NAME

from conftest import make_sample, world_id_for


def run_cli(*argv: str) -> int:
    return main(list(argv))


# --- help ------------------------------------------------------------------


@pytest.mark.parametrize("argv", [("--help",), ("export", "--help"), ("plan", "--help"), ("run", "--help"), ("eval", "--help")])
def test_help_exits_zero(argv, capsys):
    with pytest.raises(SystemExit) as excinfo:
        main(list(argv))
    assert excinfo.value.code == 0
    assert "usage" in capsys.readouterr().out.lower()


def test_version_exits_zero(capsys):
    with pytest.raises(SystemExit) as excinfo:
        main(["--version"])
    assert excinfo.value.code == 0
    assert "worldcreation_training" in capsys.readouterr().out


def test_a_missing_subcommand_is_a_usage_error():
    with pytest.raises(SystemExit) as excinfo:
        main([])
    assert excinfo.value.code == 2


# --- export ----------------------------------------------------------------


def test_export_reports_success(make_archive, tmp_path, capsys):
    archive = make_archive(worlds=3, per_world=10)
    out = tmp_path / "dataset"
    code = run_cli("export", "--archive", str(archive), "--out", str(out))

    printed = capsys.readouterr().out
    assert code == 0
    assert "EXPORT OK 30 samples" in printed
    assert "split train" in printed
    assert "dataset_hash" in printed
    assert (out / "sft.jsonl").is_file()
    assert (out / MANIFEST_NAME).is_file()


def test_export_on_a_missing_archive_exits_one(tmp_path, capsys):
    code = run_cli("export", "--archive", str(tmp_path / "gone"), "--out", str(tmp_path / "out"))
    assert code == 1
    assert "ERROR archive-missing" in capsys.readouterr().err


def test_export_with_a_bad_eval_every_exits_two(make_archive, tmp_path, capsys):
    archive = make_archive(worlds=2, per_world=5)
    code = run_cli("export", "--archive", str(archive), "--out", str(tmp_path / "out"), "--eval-every", "1")
    assert code == 2
    assert "eval-every" in capsys.readouterr().err


# --- plan ------------------------------------------------------------------


def test_plan_is_feasible_on_a_simulated_big_card(exported_dataset, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    code = run_cli("plan", "--dataset", str(dataset), "--base-model", "qwen2.5-7b-instruct")

    printed = capsys.readouterr().out
    assert code == 0
    assert "feasible True" in printed
    assert "reasons -" in printed
    assert "samples 120" in printed


def test_plan_without_a_cuda_device_exits_three(exported_dataset, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "none")
    code = run_cli("plan", "--dataset", str(dataset), "--base-model", "qwen2.5-7b-instruct")

    printed = capsys.readouterr().out
    assert code == 3
    assert "no-cuda-device" in printed
    assert "feasible False" in printed


def test_plan_with_a_small_dataset_exits_one(exported_dataset, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    code = run_cli("plan", "--dataset", str(dataset), "--base-model", "qwen2.5-7b-instruct")
    assert code == 1
    assert "dataset-too-small" in capsys.readouterr().out


def test_plan_with_too_little_vram_exits_three(exported_dataset, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:4")
    code = run_cli("plan", "--dataset", str(dataset), "--base-model", "qwen2.5-7b-instruct")
    assert code == 3
    assert "insufficient-vram" in capsys.readouterr().out


def test_plan_json_output_parses(exported_dataset, monkeypatch, capsys):
    dataset, manifest = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    code = run_cli("plan", "--dataset", str(dataset), "--base-model", "m-7b", "--json")

    payload = json.loads(capsys.readouterr().out)
    assert code == 0
    assert payload["feasible"] is True
    assert payload["reasons"] == []
    assert payload["sample_count"] == 120
    assert payload["dataset_hash"] == manifest["dataset_hash"]
    assert payload["cuda"]["total_vram_gib"] == 16.0


def test_plan_on_a_missing_dataset_exits_one(tmp_path, monkeypatch, capsys):
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    code = run_cli("plan", "--dataset", str(tmp_path / "absent"), "--base-model", "m-7b")
    assert code == 1
    assert "dataset-missing" in capsys.readouterr().err


def test_plan_rejects_an_unknown_cuda_env_value(exported_dataset, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "banana")
    code = run_cli("plan", "--dataset", str(dataset), "--base-model", "m-7b")
    assert code == 2
    assert "cuda-env" in capsys.readouterr().err


# --- run --dry-run ---------------------------------------------------------


def test_run_requires_dry_run(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    code = run_cli(
        "run", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(tmp_path / "run")
    )
    assert code == 2
    assert "dry-run-required" in capsys.readouterr().err
    assert not (tmp_path / "run").exists(), "a refused run must not create anything"


def test_run_dry_run_writes_and_validates_the_config(exported_dataset, tmp_path, monkeypatch, capsys):
    dataset, manifest = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    out = tmp_path / "run"
    code = run_cli(
        "run",
        "--dataset",
        str(dataset),
        "--base-model",
        "qwen2.5-7b-instruct",
        "--out",
        str(out),
        "--dry-run",
    )

    printed = capsys.readouterr().out
    assert code == 0
    assert "DRY RUN OK" in printed
    config = json.loads((out / TRAIN_CONFIG_NAME).read_text(encoding="utf-8"))
    assert config["base_model"] == "qwen2.5-7b-instruct"
    assert config["dataset_hash"] == manifest["dataset_hash"]
    assert config["output_dir"] == str(out.resolve())


def test_run_dry_run_refuses_an_infeasible_plan(exported_dataset, tmp_path, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    out = tmp_path / "run"
    code = run_cli(
        "run", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out), "--dry-run"
    )

    printed = capsys.readouterr().out
    assert code == 1
    assert "not writing train_config.json" in printed
    assert not (out / TRAIN_CONFIG_NAME).exists()


def test_run_dry_run_without_a_device_exits_three(exported_dataset, tmp_path, monkeypatch, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "none")
    code = run_cli(
        "run", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(tmp_path / "run"), "--dry-run"
    )
    assert code == 3
    assert not (tmp_path / "run" / TRAIN_CONFIG_NAME).exists()


def test_run_dry_run_is_deterministic(exported_dataset, tmp_path, monkeypatch):
    dataset, _ = exported_dataset(worlds=3, per_world=40)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")
    first = tmp_path / "a"
    second = tmp_path / "b"
    for out in (first, second):
        assert (
            run_cli(
                "run", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out), "--dry-run"
            )
            == 0
        )
    left = json.loads((first / TRAIN_CONFIG_NAME).read_text(encoding="utf-8"))
    right = json.loads((second / TRAIN_CONFIG_NAME).read_text(encoding="utf-8"))
    left.pop("output_dir")
    right.pop("output_dir")
    assert left == right


# --- eval reports measured metrics -----------------------------------------


def test_eval_reports_measured_metrics(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    code = run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter))
    printed = capsys.readouterr().out
    assert code == 0
    assert "EVAL REPORT (no model is run)" in printed
    assert "adapter_files 1" in printed
    # Counts that come from the files on disk, not from a plan.
    assert "schema_conformant 30/30 (10000 bp)" in printed
    assert "completion_format_conformant 30/30 (10000 bp)" in printed
    assert "exact_duplicate_rows 0 (0 bp)" in printed


def test_eval_json_is_ascii_and_carries_the_frozen_keys(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    assert run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter), "--json") == 0
    out = capsys.readouterr().out
    document = json.loads(out)
    assert tuple(document) == EVAL_REPORT_KEYS
    assert document["dataset"]["sample_count"] == 30
    assert document["schema_version"] == EVAL_REPORT_SCHEMA_VERSION
    out.encode("ascii")  # the console is GBK: the document must stay ASCII


def test_eval_writes_a_report_only_when_asked(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    assert run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter)) == 0
    capsys.readouterr()
    assert not list(tmp_path.glob(f"**/{EVAL_REPORT_NAME}"))

    target = tmp_path / "reports"
    assert run_cli(
        "eval", "--dataset", str(dataset), "--adapter", str(adapter), "--out", str(target)
    ) == 0
    written_path = target / EVAL_REPORT_NAME
    assert written_path.is_file()
    written = json.loads(written_path.read_text(encoding="utf-8"))
    assert tuple(written) == EVAL_REPORT_KEYS


def test_eval_duplicate_fraction_is_measured_not_assumed(dataset_factory, tmp_path, capsys):
    """Two identical (prompt, completion) pairs: the duplicate count must say so."""

    samples = [
        make_sample(world_id_for(0), 0, prompt="p0", completion="c0"),
        make_sample(world_id_for(0), 1, prompt="p0", completion="c0"),  # byte-identical pair
        make_sample(world_id_for(0), 2, prompt="p1", completion="c1"),
        make_sample(world_id_for(0), 3, prompt="p2", completion="c2"),
    ]
    for index, sample in enumerate(samples):
        sample["sample_id"] = f"s{index}"
    dataset = dataset_factory(samples)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    assert run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter), "--json") == 0
    document = json.loads(capsys.readouterr().out)
    duplicates = document["duplicates"]
    assert duplicates["rows"] == 4
    assert duplicates["duplicate_basis_points"] == 2500  # 1 of 4



def test_eval_counts_redaction_residue_instead_of_asserting_none(dataset_factory, tmp_path, capsys):
    """A row that still carries an address must be *counted*, not silently forgiven."""

    samples = [
        make_sample(world_id_for(0), 0, prompt="write to mobai@example.com", completion="c0"),
        make_sample(world_id_for(0), 1, prompt="p1", completion="c1"),
        make_sample(world_id_for(0), 2, prompt="p2", completion="c2"),
        make_sample(world_id_for(0), 3, prompt="p3", completion="c3"),
    ]
    for index, sample in enumerate(samples):
        sample["sample_id"] = f"s{index}"
    dataset = dataset_factory(samples)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    assert run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter), "--json") == 0
    residue = json.loads(capsys.readouterr().out)["redaction"]
    assert residue["flagged_rows"] == 1
    assert residue["total"] >= 1
    assert residue["counts"]["r3-email"] >= 1
    assert residue["basis_points"] == 2500  # 1 of 4 rows


def test_eval_without_an_adapter_exits_one(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    code = run_cli("eval", "--dataset", str(dataset), "--adapter", str(tmp_path / "absent"))
    assert code == 1
    assert "adapter-missing" in capsys.readouterr().err


def test_eval_still_declares_that_it_runs_no_model(exported_dataset, tmp_path, capsys):
    """Honesty is a feature: the disclaimer is load-bearing.

    ``eval`` now computes real counters, so a reader could mistake the output for
    an evaluation result -- so this test treats the disclaimer as load-bearing and
    fails when it is dropped, reworded or moved behind a flag.
    """
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    assert run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter)) == 0
    lines = capsys.readouterr().out.splitlines()
    assert lines[0] == "EVAL REPORT (no model is run)"
    assert lines[1] == EVAL_REPORT_DISCLAIMER

    printed = "\n".join(lines)
    for score_word in ("loss", "perplexity", "accuracy", "bleu", "score="):
        assert score_word not in printed, f"eval must not report {score_word!r}"


# --- the promise: nothing starts a training process ------------------------


@pytest.mark.parametrize("name", ["Popen", "run", "call", "check_call", "check_output"])
def test_no_spawn_survives_a_booby_trapped_subprocess(
    exported_dataset, tmp_path, monkeypatch, capsys, name
):
    """Every subprocess entry point raises; the dry run must still succeed."""

    def trap(*_args, **_kwargs):
        raise AssertionError("this slice must never start a process")

    monkeypatch.setattr(subprocess, name, trap)
    monkeypatch.setattr(os, "system", trap)
    monkeypatch.setattr(os, "popen", trap)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")

    dataset, _ = exported_dataset(worlds=3, per_world=40)
    out = tmp_path / "run"
    code = run_cli(
        "run", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out), "--dry-run"
    )

    assert code == 0
    assert "DRY RUN OK" in capsys.readouterr().out
    assert (out / TRAIN_CONFIG_NAME).is_file()


def test_export_and_plan_survive_the_same_trap(make_archive, tmp_path, monkeypatch, capsys):
    def trap(*_args, **_kwargs):
        raise AssertionError("this slice must never start a process")

    monkeypatch.setattr(subprocess, "Popen", trap)
    monkeypatch.setattr(subprocess, "run", trap)
    monkeypatch.setattr(os, "system", trap)
    monkeypatch.setenv(CUDA_ENV_VAR, "gib:16")

    archive = make_archive(worlds=3, per_world=40)
    out = tmp_path / "dataset"
    assert run_cli("export", "--archive", str(archive), "--out", str(out)) == 0
    assert run_cli("plan", "--dataset", str(out), "--base-model", "m-7b") == 0


# --- module entry point ----------------------------------------------------


def test_python_dash_m_invocation_works(tmp_path):
    """`python -m worldcreation_training --help` is a contract 5 acceptance item."""
    import worldcreation_training

    package_dir = os.path.dirname(worldcreation_training.__file__)
    root = os.path.dirname(package_dir)
    completed = subprocess.run(
        [sys.executable, "-m", "worldcreation_training", "--help"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 0
    assert "usage" in completed.stdout.lower()