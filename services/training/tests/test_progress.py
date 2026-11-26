"""Progress and cancellation: a pure state machine, driven by a known step total.

The point of these tests is the refusal. A training loop that keeps stepping after
the user pressed stop is the bug this module exists to make impossible, so the
assertions are mostly about what *cannot* happen.
"""

from __future__ import annotations

import ast
import json
from pathlib import Path

import pytest

from worldcreation_training.cli import main
from worldcreation_training.errors import DataError, UsageError
from worldcreation_training.runstate import begin as begin_run_state
from worldcreation_training.runstate import record_step as record_run_state_step
from worldcreation_training.progress import (
    CANCELLABLE_PHASES,
    PROGRESS_CODES,
    PROGRESS_KEYS,
    PROGRESS_PHASES,
    PROGRESS_SCHEMA_VERSION,
    TERMINAL_PHASES,
    Progress,
    eta_is_unknown,
)

PACKAGE_DIR = Path(__file__).resolve().parent.parent / "worldcreation_training"


def run_cli(*argv: str) -> int:
    return main(list(argv))


# --- construction ----------------------------------------------------------


def test_the_initial_phase_is_pending_with_no_steps():
    progress = Progress(30)
    assert progress.phase == "pending"
    assert progress.step == 0
    assert progress.total_steps == 30
    assert progress.remaining_steps == 30
    assert progress.cancel_requested is False
    assert progress.finished is False


@pytest.mark.parametrize("bad", [0, -1, -100])
def test_a_total_of_zero_or_less_is_refused(bad):
    with pytest.raises(UsageError) as excinfo:
        Progress(bad)
    assert excinfo.value.code == "progress-total-steps"
    assert excinfo.value.exit_code == 2


@pytest.mark.parametrize("bad", [1.5, "30", None, True])
def test_a_non_integer_total_is_refused(bad):
    with pytest.raises(UsageError) as excinfo:
        Progress(bad)  # type: ignore[arg-type]
    assert excinfo.value.code == "progress-total-steps"


# --- the ordinary path -----------------------------------------------------


def test_start_advance_finish_walks_to_completion():
    progress = Progress(3)
    progress.start()
    progress.advance()
    progress.advance()
    assert progress.phase == "running"
    progress.advance()
    assert progress.phase == "completed"
    assert progress.step == 3
    assert progress.remaining_steps == 0
    assert progress.finished is True
    assert progress.fraction_basis_points() == 10_000


def test_reaching_the_total_marks_the_run_completed_without_a_finish_call():
    progress = Progress(2)
    progress.start()
    progress.advance(2)
    assert progress.phase == "completed"


def test_finish_is_the_explicit_way_and_requires_every_step():
    progress = Progress(2)
    progress.start()
    progress.advance(1)
    with pytest.raises(DataError) as excinfo:
        progress.finish()
    assert excinfo.value.code == "progress-steps"
    progress.advance(1)
    progress.finish()
    assert progress.phase == "completed"
    # Idempotent: calling it twice is not an error.
    progress.finish()
    assert progress.phase == "completed"


def test_fraction_basis_points_never_reaches_100_percent_early():
    progress = Progress(3)
    progress.start()
    progress.advance(1)
    assert progress.fraction_basis_points() == 3_333
    progress.advance(1)
    assert progress.fraction_basis_points() == 6_666
    progress.advance(1)
    assert progress.fraction_basis_points() == 10_000


def test_advancing_past_the_total_is_refused():
    progress = Progress(2)
    progress.start()
    progress.advance(2)
    with pytest.raises(DataError) as excinfo:
        progress.advance(1)
    # Already completed, so the phase guard fires first: either way it cannot move.
    assert excinfo.value.code == "progress-phase"


def test_a_single_oversized_jump_is_refused():
    progress = Progress(5)
    progress.start()
    with pytest.raises(DataError) as excinfo:
        progress.advance(6)
    assert excinfo.value.code == "progress-steps"
    assert progress.step == 0


def test_advance_refuses_a_non_positive_step_count():
    progress = Progress(5)
    progress.start()
    for bad in (0, -1):
        with pytest.raises(UsageError) as excinfo:
            progress.advance(bad)
        assert excinfo.value.code == "progress-steps"


@pytest.mark.parametrize("phase", ["pending", "cancelling", "cancelled", "completed", "failed"])
def test_advance_only_works_while_running(phase):
    progress = Progress(4)
    if phase != "pending":
        progress.start()
    if phase == "cancelling":
        progress.request_cancel("stop")
    elif phase == "cancelled":
        progress.request_cancel("stop")
        progress.acknowledge_cancel()
    elif phase == "completed":
        progress.advance(4)
    elif phase == "failed":
        progress.fail("boom")

    with pytest.raises(DataError) as excinfo:
        progress.advance()
    assert excinfo.value.code in ("progress-phase", "progress-cancelled", "progress-steps")


def test_start_only_works_from_pending():
    progress = Progress(2)
    progress.start()
    with pytest.raises(DataError) as excinfo:
        progress.start()
    assert excinfo.value.code == "progress-phase"


# --- ETA -------------------------------------------------------------------


def test_eta_is_unknown_when_no_per_step_cost_was_measured():
    progress = Progress(10)
    progress.start()
    progress.advance(4)
    assert progress.eta_seconds(None) is None
    assert eta_is_unknown(progress.eta_seconds(None)) is True


def test_eta_uses_the_remaining_step_count_not_a_clock():
    progress = Progress(10)
    progress.start()
    progress.advance(4)
    assert progress.eta_seconds(0.9) == pytest.approx(5.4)
    assert progress.eta_seconds(0.0) == 0.0
    assert eta_is_unknown(progress.eta_seconds(0.9)) is False


@pytest.mark.parametrize("bad", [-1.0, float("nan"), float("inf"), "0.9", True])
def test_eta_refuses_a_nonsense_cost(bad):
    progress = Progress(10)
    progress.start()
    with pytest.raises(UsageError) as excinfo:
        progress.eta_seconds(bad)  # type: ignore[arg-type]
    assert excinfo.value.code == "progress-steps"


def test_eta_is_zero_exactly_when_nothing_remains():
    progress = Progress(2)
    progress.start()
    progress.advance(2)
    assert progress.eta_seconds(1.5) == 0.0


# --- cancellation ----------------------------------------------------------


def test_a_cancel_is_accepted_once_and_then_reports_false():
    progress = Progress(10)
    progress.start()
    assert progress.request_cancel("user pressed stop") is True
    assert progress.phase == "cancelling"
    assert progress.cancel_reason == "user pressed stop"
    assert progress.request_cancel("again") is False
    assert progress.cancel_reason == "user pressed stop"
    assert progress.phase == "cancelling"


def test_a_cancel_is_one_way_and_advance_is_refused_after_it():
    progress = Progress(10)
    progress.start()
    progress.advance(2)
    progress.request_cancel("stop")

    with pytest.raises(DataError) as excinfo:
        progress.advance()
    assert excinfo.value.code == "progress-cancelled"
    assert excinfo.value.exit_code == 1
    assert progress.step == 2
    assert progress.cancel_requested is True


def test_acknowledging_a_cancel_moves_to_cancelled_and_is_idempotent():
    progress = Progress(10)
    progress.start()
    progress.request_cancel("stop")
    progress.acknowledge_cancel()
    assert progress.phase == "cancelled"
    progress.acknowledge_cancel()
    assert progress.phase == "cancelled"
    with pytest.raises(DataError) as excinfo:
        progress.advance()
    assert excinfo.value.code == "progress-cancelled"


def test_acknowledging_without_a_request_is_refused():
    progress = Progress(10)
    progress.start()
    with pytest.raises(DataError) as excinfo:
        progress.acknowledge_cancel()
    assert excinfo.value.code == "progress-phase"


def test_a_cancel_before_start_is_honoured_and_start_is_refused():
    progress = Progress(10)
    assert progress.request_cancel("stop before start") is True
    with pytest.raises(DataError) as excinfo:
        progress.start()
    assert excinfo.value.code == "progress-cancelled"


def test_a_cancelled_run_can_never_be_reported_completed():
    progress = Progress(10)
    progress.start()
    progress.advance(10)
    # Already completed by reaching the total; a cancel then arrives too late.
    assert progress.request_cancel("too late") is False
    assert progress.phase == "completed"

    unfinished = Progress(10)
    unfinished.start()
    unfinished.request_cancel("stop")
    with pytest.raises(DataError) as excinfo:
        unfinished.finish()
    assert excinfo.value.code == "progress-cancelled"


def test_cancel_requested_does_not_treat_failed_as_cancelled():
    """A failure may carry a reason; that must not read as a cancel request."""
    progress = Progress(5)
    progress.start()
    progress.fail("oom")
    assert progress.phase == "failed"
    assert progress.cancel_requested is False
    assert progress.cancel_reason == "oom"


def test_failing_a_completed_run_is_refused():
    progress = Progress(2)
    progress.start()
    progress.advance(2)
    with pytest.raises(DataError) as excinfo:
        progress.fail("boom")
    assert excinfo.value.code == "progress-phase"


# --- documents -------------------------------------------------------------


def test_the_document_has_exactly_the_frozen_keys():
    document = Progress(4).to_document()
    assert tuple(document) == PROGRESS_KEYS
    assert document["schema_version"] == PROGRESS_SCHEMA_VERSION
    assert document["phase"] == "pending"
    assert document["cancel_reason"] is None


def test_the_document_carries_no_clock_or_host():
    document = Progress(4).to_document()
    text = json.dumps(document)
    for forbidden in ("time", "clock", "host", "pid", "started_at", "updated_at"):
        assert forbidden not in text


def test_a_document_round_trips():
    progress = Progress(4)
    progress.start()
    progress.advance(2)
    rebuilt = Progress.from_document(progress.to_document())
    assert rebuilt.to_document() == progress.to_document()

    progress.request_cancel("stop")
    rebuilt = Progress.from_document(progress.to_document())
    assert rebuilt.to_document() == progress.to_document()
    assert rebuilt.cancel_requested is True


def test_a_document_that_lost_a_key_is_refused():
    document = Progress(4).to_document()
    broken = {key: value for key, value in document.items() if key != "phase"}
    with pytest.raises(DataError) as excinfo:
        Progress.from_document(broken)
    assert excinfo.value.code == "progress-state-document"


def test_a_document_with_an_unknown_phase_is_refused():
    document = Progress(4).to_document()
    document["phase"] = "started"
    with pytest.raises(DataError) as excinfo:
        Progress.from_document(document)
    assert excinfo.value.code == "progress-state-document"


def test_a_document_with_a_step_outside_the_total_is_refused():
    document = Progress(4).to_document()
    document["step"] = 5
    with pytest.raises(DataError) as excinfo:
        Progress.from_document(document)
    assert excinfo.value.code == "progress-steps"


def test_a_document_with_a_future_schema_is_refused():
    document = Progress(4).to_document()
    document["schema_version"] = 2
    with pytest.raises(DataError) as excinfo:
        Progress.from_document(document)
    assert excinfo.value.code == "progress-state-document"


def test_a_non_object_document_is_refused():
    with pytest.raises(DataError) as excinfo:
        Progress.from_document([1, 2, 3])
    assert excinfo.value.code == "progress-state-document"


# --- closed sets -----------------------------------------------------------


def test_the_phases_are_a_closed_set_with_terminal_and_cancellable_partitions():
    assert PROGRESS_PHASES == ("pending", "running", "cancelling", "cancelled", "completed", "failed")
    assert TERMINAL_PHASES == ("cancelled", "completed", "failed")
    assert CANCELLABLE_PHASES == ("pending", "running")
    assert set(TERMINAL_PHASES) <= set(PROGRESS_PHASES)
    assert set(CANCELLABLE_PHASES) <= set(PROGRESS_PHASES)
    # A phase is never both terminal and still cancellable.
    assert not set(TERMINAL_PHASES) & set(CANCELLABLE_PHASES)


def test_the_progress_codes_are_a_sorted_closed_set():
    assert tuple(sorted(set(PROGRESS_CODES))) == PROGRESS_CODES
    assert "progress-cancelled" in PROGRESS_CODES
    assert "progress-total-steps" in PROGRESS_CODES


# --- the module is pure ----------------------------------------------------


def test_the_module_never_imports_a_clock_thread_or_process():
    """AST proof: progress is arithmetic over integers, nothing else."""
    source = (PACKAGE_DIR / "progress.py").read_text(encoding="utf-8")
    tree = ast.parse(source)
    imported: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            imported.update(alias.name for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.module:
            imported.add(node.module)
    for forbidden in ("time", "datetime", "threading", "subprocess", "multiprocessing", "random"):
        assert forbidden not in imported


# --- CLI -------------------------------------------------------------------


def test_progress_help_exits_zero(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("progress", "--help")
    assert excinfo.value.code == 0
    assert "usage" in capsys.readouterr().out.lower()


def test_progress_without_total_steps_is_a_usage_error():
    with pytest.raises(SystemExit) as excinfo:
        run_cli("progress")
    assert excinfo.value.code == 2


def test_progress_json_reports_the_running_state(exported_dataset, tmp_path, capsys):
    assert run_cli("progress", "--total-steps", "30", "--step", "12",
                   "--seconds-per-step", "0.9", "--json") == 0
    document = json.loads(capsys.readouterr().out)

    assert document["phase"] == "running"
    assert document["step"] == 12
    assert document["remaining_steps"] == 18
    assert document["eta_seconds"] == pytest.approx(16.2)
    assert document["fraction_basis_points"] == 4_000
    assert document["cancel_accepted"] is False
    assert document["cancel_requested"] is False


def test_progress_json_is_byte_identical_across_two_calls(capsys):
    argv = ("progress", "--total-steps", "30", "--step", "7", "--seconds-per-step", "0.5", "--json")
    assert run_cli(*argv) == 0
    first = capsys.readouterr().out
    assert run_cli(*argv) == 0
    assert capsys.readouterr().out == first


def test_progress_without_a_measured_cost_reports_a_null_eta(capsys):
    assert run_cli("progress", "--total-steps", "10", "--step", "4", "--json") == 0
    document = json.loads(capsys.readouterr().out)
    assert document["eta_seconds"] is None


def test_a_cancel_is_not_an_error_and_reports_the_state(capsys):
    assert run_cli("progress", "--total-steps", "10", "--step", "4",
                   "--cancel", "user pressed stop", "--json") == 0
    document = json.loads(capsys.readouterr().out)
    assert document["phase"] == "cancelling"
    assert document["cancel_accepted"] is True
    assert document["cancel_reason"] == "user pressed stop"
    assert document["eta_seconds"] is None


def test_progress_after_cancel_acknowledge_reports_cancelled(capsys):
    assert run_cli("progress", "--total-steps", "10", "--cancel", "stop",
                   "--after-cancel", "acknowledge", "--json") == 0
    document = json.loads(capsys.readouterr().out)
    assert document["phase"] == "cancelled"


def test_progress_after_cancel_advance_exits_1_with_the_refusal(capsys):
    assert run_cli("progress", "--total-steps", "10", "--step", "2",
                   "--cancel", "stop", "--after-cancel", "advance") == 1
    captured = capsys.readouterr()
    assert "ERROR progress-cancelled:" in captured.err
    assert "refusing to advance" in captured.err


def test_the_json_output_is_ascii(capsys):
    assert run_cli("progress", "--total-steps", "10", "--cancel", "停止", "--json") == 0
    captured = capsys.readouterr()
    assert captured.out.encode("ascii")


# --- measurement: the numbers come from artifacts, not from the caller ------

PLAN_HASH = "a" * 64


def test_progress_reads_the_step_from_run_state(exported_dataset, tmp_path, capsys):
    """``--out`` makes the step an observation: it is read, not passed in."""
    run_dir = tmp_path / "run"
    begin_run_state(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_run_state_step(run_dir, plan_hash=PLAN_HASH, step=12)

    assert run_cli("progress", "--out", str(run_dir), "--json") == 0
    document = json.loads(capsys.readouterr().out)

    assert document["step"] == 12
    assert document["total_steps"] == 30
    assert document["phase"] == "running"
    assert document["fraction_basis_points"] == 4_000
    measured = document["measurement"]
    assert isinstance(measured, list) and len(measured) == 1
    assert measured[0]["source"] == "run-state"
    assert measured[0]["step"] == 12
    assert "step 12 of 30" in measured[0]["range"]


def test_progress_without_a_run_state_measures_nothing_and_says_so(tmp_path, capsys):
    code = run_cli("progress", "--out", str(tmp_path / "absent"))
    assert code == 1
    assert "measure-run-state-missing" in capsys.readouterr().err


def test_progress_refuses_a_hand_advanced_step_when_measuring(tmp_path, capsys):
    run_dir = tmp_path / "run"
    begin_run_state(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    assert run_cli("progress", "--out", str(run_dir), "--step", "3") == 2
    assert "progress-steps" in capsys.readouterr().err


def test_progress_counts_the_archive_it_is_pointed_at(exported_dataset, tmp_path, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    run_dir = tmp_path / "run"
    begin_run_state(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_run_state_step(run_dir, plan_hash=PLAN_HASH, step=5)

    assert run_cli("progress", "--out", str(run_dir), "--archive", str(dataset),
                   "--json") == 0
    document = json.loads(capsys.readouterr().out)
    sources = [block["source"] for block in document["measurement"]]
    assert sources == ["run-state", "dataset"]
    assert document["measurement"][1]["samples"] == 30


def test_progress_measures_an_archive_with_no_run_state(exported_dataset, capsys):
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    assert run_cli("progress", "--archive", str(dataset), "--json") == 0
    document = json.loads(capsys.readouterr().out)
    # No denominator was supplied, so no step machine is reported at all.
    assert document["measured_only"] is True
    assert "step" not in document
    assert document["schema_version"] == PROGRESS_SCHEMA_VERSION
    assert document["measurement"][0]["samples"] == 30


def test_progress_with_only_a_step_count_admits_it_measured_nothing(capsys):
    assert run_cli("progress", "--total-steps", "10", "--step", "4") == 0
    printed = capsys.readouterr().out
    assert "measured none" in printed
    assert "--total-steps and --step are the caller's claim" in printed


def test_progress_json_with_a_claim_carries_a_null_measurement(capsys):
    assert run_cli("progress", "--total-steps", "10", "--step", "4", "--json") == 0
    document = json.loads(capsys.readouterr().out)
    assert document["measurement"] is None


def test_a_missing_archive_is_an_error_not_a_zero(tmp_path, capsys):
    code = run_cli("progress", "--archive", str(tmp_path / "absent"))
    assert code == 1
    assert "measure-archive-missing" in capsys.readouterr().err


def test_progress_with_no_source_at_all_is_a_usage_error():
    with pytest.raises(SystemExit) as excinfo:
        run_cli("progress")
    assert excinfo.value.code == 2
