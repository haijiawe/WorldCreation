"""The hand-off artefact: determinism, hash binding, and "never starts anything".

The artefact is the only part of this slice another process consumes, so the
tests here are about the two properties an external trainer depends on: *the same
inputs give the same bytes* and *the bytes cannot be silently edited*.
"""

from __future__ import annotations

import ast
import hashlib
import json
import re
from pathlib import Path

import pytest

from worldcreation_training.artifact import (
    ARTIFACT_CODES,
    ARTIFACT_NAMES,
    ARTIFACT_SCHEMA_VERSION,
    DATASET_KEYS,
    ESTIMATE_KEYS,
    INVOCATION_KEYS,
    INVOCATION_NAME,
    PEFT_KEYS,
    PEFT_NAME,
    PLAN_KEYS,
    PLAN_NAME,
    SCHEDULE_KEYS,
    WORLD_SIZE,
    build_plan,
    compute_plan_hash,
    load_plan,
    plan_summary_lines,
    steps_per_epoch,
    validate_plan_document,
    warmup_steps_for,
    write_plan,
)
from worldcreation_training.cli import main
from worldcreation_training.errors import DataError, UsageError

PACKAGE_DIR = Path(__file__).resolve().parent.parent / "worldcreation_training"


def run_cli(*argv: str) -> int:
    return main(list(argv))


def fake_adapter(root: Path) -> Path:
    """A directory shaped like a finished LoRA run (never read as a model)."""
    root.mkdir(parents=True, exist_ok=True)
    (root / "adapter_config.json").write_text('{"peft_type": "LORA"}\n', encoding="utf-8")
    (root / "adapter_model.safetensors").write_bytes(b"not-a-real-tensor")
    return root


# --- determinism -----------------------------------------------------------


def test_two_builds_produce_byte_identical_files(exported_dataset, tmp_path):
    dataset, _ = exported_dataset()
    first = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    second = build_plan(dataset, base_model="qwen2.5-7b-instruct")

    assert first.plan_hash == second.plan_hash
    for name in ARTIFACT_NAMES:
        assert first.files[name] == second.files[name]


def test_written_files_are_byte_identical_across_directories(exported_dataset, tmp_path):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    left = write_plan(tmp_path / "left" / "nested", artifact)
    right = write_plan(tmp_path / "right", build_plan(dataset, base_model="qwen2.5-7b-instruct"))

    assert [path.name for path in left] == list(ARTIFACT_NAMES)
    for left_path, right_path in zip(left, right):
        assert left_path.read_bytes() == right_path.read_bytes()
        assert hashlib.sha256(left_path.read_bytes()).hexdigest() == hashlib.sha256(
            right_path.read_bytes()
        ).hexdigest()


def test_the_artefact_has_no_timestamp_anywhere(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    for name, payload in artifact.files.items():
        text = payload.decode("utf-8")
        # An ISO-8601 instant, a date, or a clock time would make two runs differ.
        assert not re.search(r"\d{4}-\d{2}-\d{2}", text), name
        assert "exported_at" not in text, name
        assert "created_at" not in text, name
        assert "timestamp" not in text, name


def test_the_artefact_carries_no_absolute_path(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    for name, payload in artifact.files.items():
        text = payload.decode("utf-8")
        assert str(dataset) not in text, name
        assert str(dataset.parent) not in text, name
        assert dataset.name == artifact.document["dataset"]["name"]


def test_the_module_never_reads_a_clock():
    """AST proof: the artefact may not import a clock, so it cannot record one."""
    source = (PACKAGE_DIR / "artifact.py").read_text(encoding="utf-8")
    tree = ast.parse(source)
    imported: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            imported.update(alias.name for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.module:
            imported.add(node.module)
    for forbidden in ("time", "datetime", "zoneinfo", "calendar"):
        assert forbidden not in imported


def test_the_same_dataset_under_another_parent_hashes_the_same(exported_dataset, tmp_path):
    """Only the *name* enters the plan, so relocating the dataset changes nothing.

    A rename does change the hash (see the next test): the trainer is handed the
    logical name, and two different names are two different jobs.
    """
    dataset, _ = exported_dataset(name="first")
    moved = tmp_path / "elsewhere" / "first"
    moved.mkdir(parents=True)
    for item in dataset.iterdir():
        (moved / item.name).write_bytes(item.read_bytes())

    assert build_plan(dataset, base_model="m-7b").plan_hash == build_plan(
        moved, base_model="m-7b"
    ).plan_hash


def test_renaming_the_dataset_changes_the_hash(exported_dataset, tmp_path):
    dataset, _ = exported_dataset(name="first")
    renamed = tmp_path / "renamed"
    renamed.mkdir()
    for item in dataset.iterdir():
        (renamed / item.name).write_bytes(item.read_bytes())

    assert build_plan(dataset, base_model="m-7b").plan_hash != build_plan(
        renamed, base_model="m-7b"
    ).plan_hash


# --- shape and hashing -----------------------------------------------------


def test_the_plan_document_has_exactly_the_frozen_keys(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    document = artifact.document

    assert tuple(document) == PLAN_KEYS
    assert tuple(document["dataset"]) == DATASET_KEYS
    assert tuple(document["schedule"]) == SCHEDULE_KEYS
    assert tuple(document["estimate"]) == ESTIMATE_KEYS
    assert document["schema_version"] == ARTIFACT_SCHEMA_VERSION
    assert document["schedule"]["world_size"] == WORLD_SIZE


def test_the_three_files_are_produced_and_the_drafts_share_the_hash(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")

    assert set(artifact.files) == set(ARTIFACT_NAMES)
    invocation = json.loads(artifact.files[INVOCATION_NAME])
    peft = json.loads(artifact.files[PEFT_NAME])
    assert tuple(invocation) == INVOCATION_KEYS
    assert tuple(peft) == PEFT_KEYS
    assert invocation["plan_hash"] == artifact.plan_hash
    assert peft["plan_hash"] == artifact.plan_hash


def test_plan_hash_is_the_canonical_digest_of_the_document(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")

    expected = compute_plan_hash(artifact.document)
    assert artifact.plan_hash == expected
    assert len(artifact.plan_hash) == 64
    # Excluding the field is what makes it well defined: hashing the document
    # without the exclusion could never match, because the field is part of it.
    assert compute_plan_hash({**artifact.document, "plan_hash": "0" * 64}) == expected


def test_the_same_document_hashes_differently_when_one_field_changes(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    changed = json.loads(json.dumps(artifact.document))
    changed["base_model"] = "another-7b"
    assert compute_plan_hash(changed) != artifact.plan_hash


def test_the_invocation_draft_never_claims_to_have_run(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="qwen2.5-7b-instruct")
    invocation = json.loads(artifact.files[INVOCATION_NAME])

    assert invocation["argv"][0] == "accelerate"
    assert invocation["argv"][1] == "launch"
    assert "--plan" in invocation["argv"]
    assert "never executes it" in invocation["note"]
    assert invocation["cwd"] == "."


def test_the_peft_draft_mirrors_the_knobs(exported_dataset):
    dataset, _ = exported_dataset()
    from worldcreation_training.config import TrainKnobs

    knobs = TrainKnobs(r=8, alpha=16)
    artifact = build_plan(dataset, base_model="m-7b", knobs=knobs)
    peft = json.loads(artifact.files[PEFT_NAME])

    assert peft["r"] == 8 and peft["lora_alpha"] == 16
    assert peft["peft_type"] == "LORA"
    assert peft["task_type"] == "CAUSAL_LM"
    assert list(peft["target_modules"]) == list(knobs.target_modules)
    assert peft["base_model"] == "m-7b"


# --- schedule arithmetic ---------------------------------------------------


def test_steps_per_epoch_rounds_up_and_counts_train_samples_only(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="m-7b")
    schedule = artifact.document["schedule"]
    train = artifact.document["dataset"]["split_counts"]["train"]

    expected = -(-train // schedule["effective_batch_size"])
    assert schedule["steps_per_epoch"] == expected
    assert schedule["total_steps"] == expected * artifact.document["training"]["epochs"]


def test_steps_per_epoch_of_zero_samples_is_zero_not_an_error():
    assert steps_per_epoch(0, micro_batch_size=1, gradient_accumulation_steps=8) == 0


def test_a_degenerate_effective_batch_is_refused():
    with pytest.raises(UsageError) as excinfo:
        steps_per_epoch(10, micro_batch_size=0, gradient_accumulation_steps=0)
    assert excinfo.value.code == "base-model"
    assert excinfo.value.exit_code == 2


def test_warmup_may_legitimately_be_zero():
    assert warmup_steps_for(3, 0.03) == 0
    assert warmup_steps_for(0, 0.03) == 0
    assert warmup_steps_for(100, 0.03) == 3


def test_eval_and_checkpoint_cadence_is_one_per_epoch(exported_dataset):
    dataset, _ = exported_dataset()
    schedule = build_plan(dataset, base_model="m-7b").document["schedule"]
    assert schedule["eval_every_steps"] == schedule["steps_per_epoch"]
    assert schedule["checkpoint_every_steps"] == schedule["steps_per_epoch"]


def test_total_steps_is_positive_so_progress_has_a_denominator(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="m-7b")
    assert artifact.total_steps >= 1
    assert artifact.document["schedule"]["warmup_steps"] <= artifact.total_steps


# --- refusals --------------------------------------------------------------


def test_an_empty_base_model_is_a_usage_error(exported_dataset):
    dataset, _ = exported_dataset()
    for bad in ("", "   ", None, 7):
        with pytest.raises(UsageError) as excinfo:
            build_plan(dataset, base_model=bad)  # type: ignore[arg-type]
        assert excinfo.value.code == "base-model"
        assert excinfo.value.exit_code == 2


def test_a_dataset_without_train_samples_cannot_be_planned(dataset_factory):
    from conftest import make_sample

    eval_only = dataset_factory(
        [make_sample("a" * 32, index, split="eval") for index in range(3)],
        name="eval-only",
    )
    with pytest.raises(DataError) as excinfo:
        build_plan(eval_only, base_model="m-7b")
    assert excinfo.value.code == "no-train-samples"
    assert excinfo.value.exit_code == 1


def test_a_missing_dataset_is_a_data_error(tmp_path):
    with pytest.raises(DataError) as excinfo:
        build_plan(tmp_path / "nope", base_model="m-7b")
    assert excinfo.value.code == "dataset-missing"
    assert excinfo.value.exit_code == 1


# --- validation ------------------------------------------------------------


def test_a_tampered_document_is_refused_by_its_own_hash(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="m-7b")
    tampered = json.loads(json.dumps(artifact.document))
    tampered["schedule"]["total_steps"] = tampered["schedule"]["total_steps"] + 1

    with pytest.raises(DataError) as excinfo:
        validate_plan_document(tampered)
    assert excinfo.value.code == "plan-hash-mismatch"
    assert excinfo.value.exit_code == 1


def test_an_unknown_key_is_refused(exported_dataset):
    dataset, _ = exported_dataset()
    document = build_plan(dataset, base_model="m-7b").document
    broken = dict(document)
    broken["extra"] = 1
    with pytest.raises(DataError) as excinfo:
        validate_plan_document(broken)
    assert excinfo.value.code == "plan-document"


def test_a_missing_key_is_refused(exported_dataset):
    dataset, _ = exported_dataset()
    document = build_plan(dataset, base_model="m-7b").document
    broken = {key: value for key, value in document.items() if key != "schedule"}
    with pytest.raises(DataError) as excinfo:
        validate_plan_document(broken)
    assert excinfo.value.code == "plan-document-missing"


def test_an_absolute_dataset_path_is_refused(exported_dataset):
    """Even with a *valid* hash: the name check is not redundant with the digest."""
    dataset, _ = exported_dataset()
    document = build_plan(dataset, base_model="m-7b").document
    broken = json.loads(json.dumps(document))
    broken["dataset"]["name"] = "C:\\data\\sft"
    broken["plan_hash"] = compute_plan_hash(broken)

    with pytest.raises(DataError) as excinfo:
        validate_plan_document(broken)
    assert excinfo.value.code == "plan-path-not-logical"
    assert excinfo.value.exit_code == 1


def test_a_path_like_name_never_reaches_the_document(exported_dataset):
    """The artefacts of a real build never contain a separator in dataset.name."""
    dataset, _ = exported_dataset(name="plain-name")
    document = build_plan(dataset, base_model="m-7b").document
    name = document["dataset"]["name"]
    assert name == "plain-name"
    for character in (":", "/", "\\"):
        assert character not in name


def test_a_zero_step_plan_is_refused(exported_dataset):
    dataset, _ = exported_dataset()
    document = build_plan(dataset, base_model="m-7b").document
    broken = json.loads(json.dumps(document))
    broken["schedule"]["total_steps"] = 0
    broken["plan_hash"] = compute_plan_hash(broken)
    with pytest.raises(DataError) as excinfo:
        validate_plan_document(broken)
    assert excinfo.value.code == "plan-document"


def test_a_wrong_method_is_refused(exported_dataset):
    dataset, _ = exported_dataset()
    document = build_plan(dataset, base_model="m-7b").document
    broken = json.loads(json.dumps(document))
    broken["method"] = "full"
    broken["plan_hash"] = compute_plan_hash(broken)
    with pytest.raises(DataError) as excinfo:
        validate_plan_document(broken)
    assert excinfo.value.code == "plan-document"


# --- closed sets -----------------------------------------------------------


def test_the_artifact_codes_are_a_sorted_closed_set():
    assert tuple(sorted(set(ARTIFACT_CODES))) == ARTIFACT_CODES
    assert "plan-hash-mismatch" in ARTIFACT_CODES
    assert "no-train-samples" in ARTIFACT_CODES


def test_load_plan_round_trips_and_refuses_a_missing_file(exported_dataset, tmp_path):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="m-7b")
    written = write_plan(tmp_path / "artefact", artifact)

    reloaded = load_plan(written[0])
    assert reloaded["plan_hash"] == artifact.plan_hash
    with pytest.raises(DataError) as excinfo:
        load_plan(tmp_path / "nope" / PLAN_NAME)
    assert excinfo.value.code == "plan-document-missing"


def test_summary_lines_are_ascii_and_name_the_hash(exported_dataset):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="m-7b")
    lines = plan_summary_lines(artifact)
    joined = "\n".join(lines).encode("ascii")
    assert artifact.plan_hash in joined.decode("ascii")
    assert lines[0].startswith("PLAN OK hash ")


# --- CLI -------------------------------------------------------------------


def test_plan_export_cli_writes_all_three_files(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    out = tmp_path / "artefact"
    assert run_cli("plan-export", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out)) == 0

    for name in ARTIFACT_NAMES:
        assert (out / name).is_file()
    captured = capsys.readouterr()
    assert captured.out.encode("ascii")
    assert "PLAN OK hash" in captured.out


def test_plan_export_json_is_byte_identical_across_two_calls(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    first = _json_output(capsys, dataset, tmp_path / "one")
    second = _json_output(capsys, dataset, tmp_path / "two")
    assert first == second


def _json_output(capsys, dataset, out: Path) -> str:
    """``--json`` prints the document; the files are a side effect, not the output."""
    assert run_cli(
        "plan-export", "--dataset", str(dataset), "--base-model", "m-7b",
        "--out", str(out), "--json",
    ) == 0
    return capsys.readouterr().out


def test_plan_export_json_matches_the_programmatic_document(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    artifact = build_plan(dataset, base_model="m-7b")
    printed = json.loads(_json_output(capsys, dataset, tmp_path / "out"))
    assert printed == artifact.document


def test_plan_export_without_dataset_is_a_usage_error(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("plan-export", "--base-model", "m-7b", "--out", "x")
    assert excinfo.value.code == 2


def test_plan_export_of_a_missing_dataset_exits_1(tmp_path):
    assert run_cli("plan-export", "--dataset", str(tmp_path / "nope"), "--base-model", "m-7b",
                   "--out", str(tmp_path / "out")) == 1


def test_plan_verify_accepts_a_fresh_artefact(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    out = tmp_path / "artefact"
    assert run_cli("plan-export", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out)) == 0
    capsys.readouterr()

    assert run_cli("plan-verify", "--plan", str(out)) == 0
    captured = capsys.readouterr()
    assert "PLAN VERIFY OK" in captured.out


def test_plan_verify_reports_a_stale_draft(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    out = tmp_path / "artefact"
    assert run_cli("plan-export", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out)) == 0
    peft_path = out / PEFT_NAME
    body = json.loads(peft_path.read_text(encoding="utf-8"))
    body["plan_hash"] = "0" * 64
    peft_path.write_text(json.dumps(body), encoding="utf-8")
    capsys.readouterr()

    assert run_cli("plan-verify", "--plan", str(out)) == 1
    captured = capsys.readouterr()
    assert "PLAN VERIFY FAILED" in captured.out
    assert f"{PEFT_NAME}:plan-hash-mismatch" in captured.out


def test_plan_verify_reports_a_missing_draft(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    out = tmp_path / "artefact"
    assert run_cli("plan-export", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out)) == 0
    (out / INVOCATION_NAME).unlink()
    capsys.readouterr()

    assert run_cli("plan-verify", "--plan", str(out)) == 1
    assert f"{INVOCATION_NAME}:missing" in capsys.readouterr().out


def test_plan_verify_json_is_byte_identical_across_two_calls(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset()
    out = tmp_path / "artefact"
    assert run_cli("plan-export", "--dataset", str(dataset), "--base-model", "m-7b", "--out", str(out)) == 0
    capsys.readouterr()

    assert run_cli("plan-verify", "--plan", str(out), "--json") == 0
    first = capsys.readouterr().out
    assert run_cli("plan-verify", "--plan", str(out), "--json") == 0
    assert capsys.readouterr().out == first


def test_plan_verify_of_a_missing_plan_exits_1(tmp_path, capsys):
    assert run_cli("plan-verify", "--plan", str(tmp_path / "nope" / PLAN_NAME)) == 1
    captured = capsys.readouterr()
    assert "plan-document-missing" in captured.err


def test_help_lists_the_new_commands(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("--help")
    assert excinfo.value.code == 0
    out = capsys.readouterr().out
    for command in ("plan-export", "plan-verify", "progress", "run-state", "eval-audit"):
        assert command in out
