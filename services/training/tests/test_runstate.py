"""Run state and crash recovery: what a killed process leaves behind, and what may follow.

The crash tests use a **real** child process and kill it for real. A mocked exit
would prove nothing here: the whole question is what survives when nothing gets a
chance to run a cleanup handler.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from pathlib import Path

import pytest

from worldcreation_training.artifact import build_plan, write_plan
from worldcreation_training.cli import main
from worldcreation_training.errors import DataError, UsageError
from worldcreation_training.runstate import (
    CHECKPOINT_KEYS,
    INTERRUPT_POLICIES,
    RECOVERY_ACTIONS,
    RUN_STATE_ACTIONS,
    RUN_STATE_SCHEMA_VERSION,
    STATE_CODES,
    STATE_KEYS,
    STATE_NAME,
    STATUS_KEYS,
    abandon,
    begin,
    checkpoint_path,
    compute_payload_hash,
    compute_state_hash,
    finish,
    inspect,
    lock_path,
    read_checkpoint,
    read_state,
    record_step,
    state_path,
    status_summary_lines,
    validate_state_document,
    write_checkpoint,
)

PACKAGE_DIR = Path(__file__).resolve().parent.parent / "worldcreation_training"
PROJECT_DIR = PACKAGE_DIR.parent

PLAN_HASH = "a" * 64
OTHER_PLAN_HASH = "b" * 64


def run_cli(*argv: str) -> int:
    return main(list(argv))


@pytest.fixture
def run_dir(tmp_path: Path) -> Path:
    return tmp_path / "run"


# --- fresh begin -----------------------------------------------------------


def test_begin_on_an_empty_directory_is_fresh(run_dir):
    recovery = begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    assert recovery.action == "fresh"
    assert recovery.step == 0
    assert recovery.total_steps == 30
    assert recovery.resumed is False

    state = read_state(run_dir)
    assert state is not None
    assert tuple(state) == STATE_KEYS
    assert state["phase"] == "running"
    assert state["interruptions"] == 0
    assert state["last_checkpoint_step"] is None
    assert lock_path(run_dir).is_file()


def test_a_fresh_state_is_self_hashed(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    state = read_state(run_dir)
    assert state["state_hash"] == compute_state_hash(state)
    validate_state_document(state)


def test_the_state_document_carries_no_clock_or_pid(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    text = state_path(run_dir).read_text(encoding="utf-8")
    for forbidden in ("pid", "started_at", "updated_at", "hostname", "time"):
        assert forbidden not in text


def test_the_same_state_task_twice_produces_identical_bytes(tmp_path):
    """A begin on two empty directories writes byte-identical state."""
    begin(tmp_path / "one", plan_hash=PLAN_HASH, total_steps=30)
    begin(tmp_path / "two", plan_hash=PLAN_HASH, total_steps=30)
    assert (tmp_path / "one" / STATE_NAME).read_bytes() == (tmp_path / "two" / STATE_NAME).read_bytes()


@pytest.mark.parametrize("bad", ["g" * 64, "A" * 64, "a" * 63, "", None])
def test_a_bad_plan_hash_is_refused(run_dir, bad):
    with pytest.raises(UsageError) as excinfo:
        begin(run_dir, plan_hash=bad, total_steps=30)  # type: ignore[arg-type]
    assert excinfo.value.code == "run-state-document"
    assert excinfo.value.exit_code == 2


@pytest.mark.parametrize("bad", [0, -1])
def test_a_zero_total_is_refused(run_dir, bad):
    with pytest.raises(UsageError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=bad)
    assert excinfo.value.code == "run-state-document"


def test_an_unknown_interrupt_policy_is_refused(run_dir):
    with pytest.raises(UsageError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="ignore")
    assert excinfo.value.code == "state-interrupt-policy"
    assert excinfo.value.exit_code == 2


# --- inspect ---------------------------------------------------------------


def test_inspect_on_an_empty_directory_reports_absent(run_dir):
    status = inspect(run_dir)
    assert tuple(status) == STATUS_KEYS
    assert status["present"] is False
    assert status["consistent"] is True
    assert status["lock_present"] is False
    assert status["interrupted"] is False
    assert status["schema_version"] == RUN_STATE_SCHEMA_VERSION


def test_inspect_after_a_begin_reports_an_unfinished_run(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    status = inspect(run_dir)
    assert status["present"] is True
    assert status["phase"] == "running"
    assert status["interrupted"] is True
    assert status["consistent"] is False
    assert status["lock_present"] is True


def test_inspect_after_finish_reports_consistent(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=2)
    record_step(run_dir, plan_hash=PLAN_HASH, step=2)
    finish(run_dir, plan_hash=PLAN_HASH)
    status = inspect(run_dir)
    assert status["phase"] == "completed"
    assert status["interrupted"] is False
    assert status["consistent"] is True
    assert status["lock_present"] is False


def test_a_stale_lock_without_state_is_inconsistent(tmp_path):
    run_dir = tmp_path / "run"
    run_dir.mkdir()
    lock_path(run_dir).write_text("stale\n", encoding="utf-8")
    status = inspect(run_dir)
    assert status["present"] is False
    assert status["lock_present"] is True
    assert status["consistent"] is False


def test_status_lines_are_ascii_and_say_absent(run_dir):
    lines = status_summary_lines(inspect(run_dir))
    assert "\n".join(lines).encode("ascii")
    assert lines[0] == "RUN STATE absent"


# --- the refusal: a second begin on an unfinished run -----------------------


def test_a_second_begin_on_an_unfinished_run_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    assert excinfo.value.code == "run-state-inconsistent"
    assert excinfo.value.exit_code == 1
    # The message must name the step and both ways forward, or the operator is stuck.
    assert "step 0 of 30" in excinfo.value.message
    assert "--on-interrupt resume" in excinfo.value.message
    assert "--on-interrupt reset" in excinfo.value.message


def test_reset_discards_the_interrupted_state(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_step(run_dir, plan_hash=PLAN_HASH, step=7)
    recovery = begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="reset")
    assert recovery.action == "fresh"
    assert recovery.step == 0
    assert read_state(run_dir)["interruptions"] == 0


def test_resume_without_a_checkpoint_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    assert excinfo.value.code == "run-state-checkpoint-mismatch"
    # Resuming must never silently restart from step 0 and call that a recovery.
    assert "cannot be continued" in excinfo.value.message
    assert read_state(run_dir)["step"] == 0


def test_resume_continues_from_the_checkpoint_and_counts_the_interruption(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_step(run_dir, plan_hash=PLAN_HASH, step=12)
    write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=30, step=12,
                     payload={"step": 12})
    recovery = begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")

    assert recovery.action == "resume"
    assert recovery.resumed is True
    assert recovery.step == 12
    state = read_state(run_dir)
    assert state["interruptions"] == 1
    assert state["last_checkpoint_step"] == 12
    assert lock_path(run_dir).is_file()


def test_a_second_resume_counts_a_second_interruption(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=30, step=5, payload={"s": 5})
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    assert read_state(run_dir)["interruptions"] == 2


def test_a_checkpoint_behind_the_recorded_step_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_step(run_dir, plan_hash=PLAN_HASH, step=20)
    write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=30, step=5, payload={"s": 5})
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    assert excinfo.value.code == "run-state-checkpoint-mismatch"
    assert "throw work away" in excinfo.value.message


def test_a_checkpoint_from_another_plan_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    write_checkpoint(run_dir, plan_hash=OTHER_PLAN_HASH, total_steps=30, step=5, payload={"s": 5})
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    assert excinfo.value.code == "run-state-checkpoint-mismatch"


def test_a_state_from_another_plan_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=OTHER_PLAN_HASH, total_steps=30)
    assert excinfo.value.code == "run-state-plan-mismatch"


def test_a_state_with_another_total_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=31)
    assert excinfo.value.code == "run-state-plan-mismatch"


def test_a_completed_run_is_never_restarted(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=2)
    record_step(run_dir, plan_hash=PLAN_HASH, step=2)
    finish(run_dir, plan_hash=PLAN_HASH)
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=2)
    assert excinfo.value.code == "run-state-completed"


def test_a_cancelled_run_is_never_resumed(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    abandon(run_dir, plan_hash=PLAN_HASH, reason="user pressed stop")
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    assert excinfo.value.code == "run-state-terminal"


def test_a_stale_lock_without_state_is_refused_unless_reset(run_dir):
    run_dir.mkdir(parents=True)
    lock_path(run_dir).write_text("stale\n", encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    assert excinfo.value.code == "run-state-locked"
    assert "reset" in excinfo.value.message

    recovery = begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="reset")
    assert recovery.action == "fresh"


# --- steps -----------------------------------------------------------------


def test_a_step_never_moves_backwards(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_step(run_dir, plan_hash=PLAN_HASH, step=10)
    with pytest.raises(DataError) as excinfo:
        record_step(run_dir, plan_hash=PLAN_HASH, step=9)
    assert excinfo.value.code == "run-state-inconsistent"
    assert read_state(run_dir)["step"] == 10


@pytest.mark.parametrize("bad", [31, -1, 1.5, "3", None, True])
def test_a_step_outside_the_plan_is_refused(run_dir, bad):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    with pytest.raises(UsageError) as excinfo:
        record_step(run_dir, plan_hash=PLAN_HASH, step=bad)  # type: ignore[arg-type]
    assert excinfo.value.code == "run-state-document"


def test_a_step_after_finish_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=2)
    record_step(run_dir, plan_hash=PLAN_HASH, step=2)
    finish(run_dir, plan_hash=PLAN_HASH)
    with pytest.raises(DataError) as excinfo:
        record_step(run_dir, plan_hash=PLAN_HASH, step=2)
    assert excinfo.value.code == "run-state-terminal"


def test_finishing_early_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_step(run_dir, plan_hash=PLAN_HASH, step=5)
    with pytest.raises(DataError) as excinfo:
        finish(run_dir, plan_hash=PLAN_HASH)
    assert excinfo.value.code == "run-state-inconsistent"
    assert "step 5 of 30" in excinfo.value.message


def test_abandon_writes_a_terminal_phase_and_releases_the_lock(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    ended = abandon(run_dir, plan_hash=PLAN_HASH, reason="user pressed stop")
    assert ended["phase"] == "cancelled"
    assert ended["abandon_reason"] == "user pressed stop"
    # The reason is reported, never persisted: STATE_KEYS is a frozen shape.
    assert "abandon_reason" not in read_state(run_dir)
    assert lock_path(run_dir).is_file() is False


def test_abandon_without_a_reason_has_no_extra_key(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    ended = abandon(run_dir, plan_hash=PLAN_HASH)
    assert "abandon_reason" not in ended


def test_abandoning_a_terminal_run_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    abandon(run_dir, plan_hash=PLAN_HASH)
    with pytest.raises(DataError) as excinfo:
        abandon(run_dir, plan_hash=PLAN_HASH)
    assert excinfo.value.code == "run-state-terminal"


def test_abandon_with_a_bad_phase_is_a_usage_error(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    with pytest.raises(UsageError) as excinfo:
        abandon(run_dir, plan_hash=PLAN_HASH, phase="completed")
    assert excinfo.value.code == "state-interrupt-policy"


# --- checkpoints -----------------------------------------------------------


def test_a_checkpoint_binds_its_payload_by_digest(run_dir):
    written = write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=30, step=7,
                               payload={"loss": 0.5, "step": 7})
    assert written == checkpoint_path(run_dir)
    document = read_checkpoint(run_dir)
    assert tuple(document) == CHECKPOINT_KEYS
    assert document["payload_hash"] == compute_payload_hash({"loss": 0.5, "step": 7})


def test_a_tampered_checkpoint_payload_is_refused(run_dir):
    write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=30, step=7, payload={"step": 7})
    document = json.loads(checkpoint_path(run_dir).read_text(encoding="utf-8"))
    document["payload"]["step"] = 8
    checkpoint_path(run_dir).write_text(json.dumps(document), encoding="utf-8")

    with pytest.raises(DataError) as excinfo:
        read_checkpoint(run_dir)
    assert excinfo.value.code == "run-state-corrupt"


def test_a_tampered_state_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    document = json.loads(state_path(run_dir).read_text(encoding="utf-8"))
    document["step"] = 29
    state_path(run_dir).write_text(json.dumps(document), encoding="utf-8")

    with pytest.raises(DataError) as excinfo:
        read_state(run_dir)
    assert excinfo.value.code == "run-state-corrupt"
    assert "edited or corrupted" in excinfo.value.message


def test_a_checkpoint_with_a_non_object_payload_is_refused(run_dir):
    with pytest.raises(UsageError) as excinfo:
        write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=30, step=1,
                         payload=[1, 2, 3])  # type: ignore[arg-type]
    assert excinfo.value.code == "run-state-document"


def test_a_checkpoint_with_an_out_of_range_step_is_refused(run_dir):
    with pytest.raises(UsageError) as excinfo:
        write_checkpoint(run_dir, plan_hash=PLAN_HASH, total_steps=10, step=11, payload={})
    assert excinfo.value.code == "run-state-document"


def test_a_corrupt_state_file_is_refused(run_dir):
    run_dir.mkdir(parents=True)
    state_path(run_dir).write_text("{not json", encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        read_state(run_dir)
    assert excinfo.value.code == "run-state-corrupt"


def test_a_state_with_an_unknown_key_is_refused(run_dir):
    begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    document = json.loads(state_path(run_dir).read_text(encoding="utf-8"))
    document["extra"] = 1
    document["state_hash"] = compute_state_hash(document)
    state_path(run_dir).write_text(json.dumps(document), encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        read_state(run_dir)
    assert excinfo.value.code == "run-state-document"


# --- closed sets -----------------------------------------------------------


def test_the_state_codes_are_a_sorted_closed_set():
    assert tuple(sorted(set(STATE_CODES))) == STATE_CODES
    assert "run-state-inconsistent" in STATE_CODES
    assert "state-interrupt-policy" in STATE_CODES


def test_the_policies_and_actions_are_closed_sets():
    assert INTERRUPT_POLICIES == ("fail", "reset", "resume")
    assert RECOVERY_ACTIONS == ("fresh", "resume")
    assert RUN_STATE_ACTIONS == ("abandon", "begin", "checkpoint", "finish", "inspect", "step")


# --- real crash: kill a real child process ---------------------------------

CHILD = """\
import sys
from pathlib import Path

from worldcreation_training.runstate import begin, finish, record_step, write_checkpoint

out = Path(sys.argv[1])
plan_hash = sys.argv[2]
total = int(sys.argv[3])
step = int(sys.argv[4])

begin(out, plan_hash=plan_hash, total_steps=total)
record_step(out, plan_hash=plan_hash, step=step)
write_checkpoint(out, plan_hash=plan_hash, total_steps=total, step=step, payload={"step": step})
print("READY", flush=True)
import time
while True:          # deliberately no cleanup: the kill must catch us here
    time.sleep(0.05)
"""

COMPLETE_CHILD = """\
import sys
from pathlib import Path

from worldcreation_training.runstate import begin, finish, record_step

out = Path(sys.argv[1])
plan_hash = sys.argv[2]
total = int(sys.argv[3])

begin(out, plan_hash=plan_hash, total_steps=total)
for step in range(1, total + 1):
    record_step(out, plan_hash=plan_hash, step=step)
finish(out, plan_hash=plan_hash)
print("DONE", flush=True)
"""


def _spawn(script: str, tmp_path: Path, *args: str) -> subprocess.Popen:
    """Start a real Python child that imports the real package.

    ``sys.path[0]`` is the *script's* directory when Python runs a file by path, so
    the package directory goes on ``PYTHONPATH`` explicitly: the child must import
    the same code under test, not a copy sitting next to the script.
    """
    path = tmp_path / "child.py"
    path.write_text(script, encoding="utf-8")
    environment = dict(os.environ)
    existing = environment.get("PYTHONPATH")
    environment["PYTHONPATH"] = (
        f"{PROJECT_DIR}{os.pathsep}{existing}" if existing else str(PROJECT_DIR)
    )
    return subprocess.Popen(
        [sys.executable, str(path), *args],
        cwd=str(PROJECT_DIR),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=environment,
    )


def _wait_for_ready(process: subprocess.Popen, marker: str = "READY") -> None:
    deadline = time.time() + 30.0
    while time.time() < deadline:
        line = process.stdout.readline()
        if marker in line:
            return
        if process.poll() is not None:
            raise AssertionError(
                "child exited before signalling readiness: "
                + (process.stderr.read() if process.stderr else "")
            )
    raise AssertionError("child did not signal readiness in time")


def _kill(process: subprocess.Popen) -> int:
    """Hard-kill a real, still-running process; on Windows ``kill`` is TerminateProcess."""
    assert process.poll() is None, "the child had already exited: nothing was killed"
    process.kill()
    code = process.wait(timeout=30)
    # A killed process does not report success. If it did, the test proved nothing.
    assert code != 0
    return code


def test_a_real_kill_leaves_an_interrupted_state(tmp_path, run_dir):
    process = _spawn(CHILD, tmp_path, str(run_dir), PLAN_HASH, "30", "12")
    try:
        _wait_for_ready(process)
        assert process.poll() is None
        _kill(process)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=30)

    # Nothing ran a cleanup handler: the state and the lock are still there.
    assert lock_path(run_dir).is_file()
    state = read_state(run_dir)
    assert state["phase"] == "running"
    assert state["step"] == 12
    status = inspect(run_dir)
    assert status["interrupted"] is True
    assert status["consistent"] is False

    # ... and the next process refuses to guess.
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    assert excinfo.value.code == "run-state-inconsistent"

    # ... but it can continue from the checkpoint the child had written.
    recovery = begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="resume")
    assert recovery.action == "resume"
    assert recovery.step == 12
    assert read_state(run_dir)["interruptions"] == 1


def test_a_real_kill_can_also_be_reset(tmp_path, run_dir):
    process = _spawn(CHILD, tmp_path, str(run_dir), PLAN_HASH, "30", "9")
    try:
        _wait_for_ready(process)
        _kill(process)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=30)

    recovery = begin(run_dir, plan_hash=PLAN_HASH, total_steps=30, on_interrupt="reset")
    assert recovery.action == "fresh"
    assert recovery.step == 0
    assert read_state(run_dir)["interruptions"] == 0


def test_a_real_kill_before_the_state_is_written_leaves_only_a_lock(tmp_path, run_dir):
    """The narrow window between taking the lock and writing the state."""
    script = """\
import sys
from pathlib import Path
from worldcreation_training.runstate import lock_path, _acquire_lock

lock_path(Path(sys.argv[1])).parent.mkdir(parents=True, exist_ok=True)
_acquire_lock(Path(sys.argv[1]))
print("READY", flush=True)
import time
while True:
    time.sleep(0.05)
"""
    process = _spawn(script, tmp_path, str(run_dir))
    try:
        _wait_for_ready(process)
        _kill(process)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=30)

    assert lock_path(run_dir).is_file()
    assert read_state(run_dir) is None
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    assert excinfo.value.code == "run-state-locked"
    assert "died before it could record its state" in excinfo.value.message


def test_a_child_that_finishes_leaves_a_consistent_state(tmp_path, run_dir):
    process = _spawn(COMPLETE_CHILD, tmp_path, str(run_dir), PLAN_HASH, "3")
    try:
        _wait_for_ready(process, marker="DONE")
        assert process.wait(timeout=30) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=30)

    status = inspect(run_dir)
    assert status["phase"] == "completed"
    assert status["consistent"] is True
    assert status["lock_present"] is False
    with pytest.raises(DataError) as excinfo:
        begin(run_dir, plan_hash=PLAN_HASH, total_steps=3)
    assert excinfo.value.code == "run-state-completed"


# --- CLI -------------------------------------------------------------------


@pytest.fixture
def artefact(exported_dataset, tmp_path):
    dataset, _ = exported_dataset()
    out = tmp_path / "artefact"
    write_plan(out, build_plan(dataset, base_model="qwen2.5-7b-instruct"))
    return out


def test_run_state_help_exits_zero(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("run-state", "--help")
    assert excinfo.value.code == 0
    assert "usage" in capsys.readouterr().out.lower()


def test_run_state_inspect_on_empty_dir_exits_zero(run_dir, capsys):
    assert run_cli("run-state", "--out", str(run_dir), "--action", "inspect") == 0
    assert "RUN STATE absent" in capsys.readouterr().out


def test_run_state_begin_needs_a_plan(run_dir, capsys):
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin") == 2
    assert "run-state-document" in capsys.readouterr().err


def test_run_state_begin_then_inspect_then_refusal(artefact, run_dir, capsys):
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin",
                   "--plan", str(artefact / "train_plan.json")) == 0
    captured = capsys.readouterr()
    assert "RUN STATE begin fresh" in captured.out
    assert captured.out.encode("ascii")

    assert run_cli("run-state", "--out", str(run_dir), "--action", "inspect") == 1
    captured = capsys.readouterr()
    assert "interrupted True" in captured.out

    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin",
                   "--plan", str(artefact / "train_plan.json")) == 1
    captured = capsys.readouterr()
    assert "run-state-inconsistent" in captured.err


def test_run_state_json_is_byte_identical_across_two_inspects(artefact, run_dir, capsys):
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin",
                   "--plan", str(artefact / "train_plan.json")) == 0
    capsys.readouterr()

    assert run_cli("run-state", "--out", str(run_dir), "--action", "inspect", "--json") == 1
    first = capsys.readouterr().out
    assert run_cli("run-state", "--out", str(run_dir), "--action", "inspect", "--json") == 1
    assert capsys.readouterr().out == first
    document = json.loads(first)
    assert tuple(document) == STATUS_KEYS


def test_run_state_full_cycle_reaches_completed(artefact, run_dir, capsys):
    plan = str(artefact / "train_plan.json")
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin", "--plan", plan) == 0
    document = json.loads((artefact / "train_plan.json").read_text(encoding="utf-8"))
    total = document["schedule"]["total_steps"]

    assert run_cli("run-state", "--out", str(run_dir), "--action", "checkpoint",
                   "--plan", plan, "--step", str(total)) == 0
    assert run_cli("run-state", "--out", str(run_dir), "--action", "step",
                   "--plan", plan, "--step", str(total)) == 0
    assert run_cli("run-state", "--out", str(run_dir), "--action", "finish",
                   "--plan", plan) == 0
    capsys.readouterr()

    assert run_cli("run-state", "--out", str(run_dir), "--action", "inspect") == 0
    captured = capsys.readouterr()
    assert "RUN STATE completed" in captured.out
    assert "lock_present False" in captured.out


def test_run_state_rejects_a_conflicting_total(artefact, run_dir, capsys):
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin",
                   "--plan", str(artefact / "train_plan.json"),
                   "--total-steps", "999") == 2
    assert "disagrees with the plan" in capsys.readouterr().err


def test_run_state_abandon_marks_cancelled(artefact, run_dir, capsys):
    plan = str(artefact / "train_plan.json")
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin", "--plan", plan) == 0
    assert run_cli("run-state", "--out", str(run_dir), "--action", "abandon",
                   "--plan", plan, "--cancel-reason", "user pressed stop") == 0
    captured = capsys.readouterr()
    assert "RUN STATE abandon cancelled" in captured.out

    assert run_cli("run-state", "--out", str(run_dir), "--action", "inspect") == 0
    assert "RUN STATE cancelled" in capsys.readouterr().out


def test_run_state_step_needs_a_step(artefact, run_dir, capsys):
    plan = str(artefact / "train_plan.json")
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin", "--plan", plan) == 0
    assert run_cli("run-state", "--out", str(run_dir), "--action", "step", "--plan", plan) == 2
    assert "needs --step" in capsys.readouterr().err


def test_run_state_with_an_unreadable_plan_exits_1(run_dir, capsys):
    assert run_cli("run-state", "--out", str(run_dir), "--action", "begin",
                   "--plan", str(run_dir.parent / "nope.json")) == 1
    assert "plan-document-missing" in capsys.readouterr().err
