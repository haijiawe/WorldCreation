"""Run state, checkpoints and crash recovery (CAP-112).

A training process can die at any time: the user closes the laptop, Windows
updates and reboots, the power goes out, the OOM killer fires. The question this
module answers is the only one that matters afterwards: **did that run finish, and
may I continue it?**

The answer is derived from three files that live in the run's output directory
(``--out <dir>``):

====================  ==========================================================
file                  meaning
====================  ==========================================================
``run_state.json``    the checkpoint of *the orchestration*: plan hash, phase,
                      current step, planned total, how often it was resumed
``run.lock``          created exclusively when a run takes ownership; removed on
                      a graceful exit. Finding it after a crash is evidence
``checkpoint.json``   the trainer's own resume payload at a given step, bound to
                      the plan hash by a digest
====================  ==========================================================

Why "was it interrupted?" is answered without inspecting processes
------------------------------------------------------------------

This package must not spawn processes (``tests/test_no_spawn.py``), and asking the
OS "is PID 1234 still alive?" is both platform-specific and racy -- a PID can be
recycled by an unrelated process. So the module never guesses: an unfinished
``run_state.json`` (any non-terminal phase) *is* the definition of "the previous
run did not finish", and the caller decides what to do through an explicit,
closed policy (:data:`INTERRUPT_POLICIES`):

* ``fail`` (default) -- report ``run-state-inconsistent`` and exit 1. Nothing is
  overwritten and the caller is told the exact step and the two ways forward.
* ``resume`` -- continue from ``checkpoint.json``. Impossible without a
  checkpoint (``run-state-checkpoint-mismatch``, exit 1): "resume" must never
  silently restart from step 0 and call it a recovery.
* ``reset`` -- discard the interrupted state and start clean. Destructive by
  name, so it cannot happen by accident.

A resume takes over a stale lock file. That is the honest contract: there is no
way to prove the old process is gone, so ``--resume`` means *the caller asserts
it is*, and the resume count is written into the state document so a reader can
see the run was continued.

Phase vocabulary
----------------

Phases are :data:`worldcreation_training.progress.PROGRESS_PHASES` -- one closed
set shared with the live state machine, so "completed" cannot mean two different
things in two files. ``completed``/``cancelled``/``failed`` are terminal: a
terminal state is never resumed (``run-state-completed`` / ``run-state-terminal``,
exit 1).

Tamper evidence
---------------

``run_state.json`` carries ``state_hash`` (SHA-256 over its own canonical JSON
minus the hash) and ``checkpoint.json`` carries ``payload_hash`` over its payload.
An edited step count or a swapped payload is refused instead of trusted, which is
what makes the recovery decision safe to automate.
"""

from __future__ import annotations

import hashlib
import json
import os
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .errors import DataError, UsageError
from .progress import PROGRESS_PHASES, TERMINAL_PHASES

RUN_STATE_SCHEMA_VERSION = 1
CHECKPOINT_SCHEMA_VERSION = 1

#: Files inside the run output directory. All three are plain JSON.
STATE_NAME = "run_state.json"
LOCK_NAME = "run.lock"
CHECKPOINT_NAME = "checkpoint.json"

#: The phase of a run that has taken ownership but not finished.
ACTIVE_PHASES = tuple(phase for phase in PROGRESS_PHASES if phase not in TERMINAL_PHASES)

#: What to do when a previous run did not finish. Closed set: a new policy is a
#: contract change, because each one has different safety behaviour.
INTERRUPT_POLICIES = ("fail", "reset", "resume")

#: What :func:`begin` did. ``fresh`` means it wrote a new state document;
#: ``resume`` means it continued an interrupted one from its checkpoint.
RECOVERY_ACTIONS = ("fresh", "resume")

#: Closed set of operations the ``run-state`` CLI subcommand exposes. Each one is
#: a thin, named wrapper over the functions below; the closed set is what keeps
#: "the CLI can only do these six things" checkable.
RUN_STATE_ACTIONS = (
    "abandon",
    "begin",
    "checkpoint",
    "finish",
    "inspect",
    "step",
)

#: Closed set of codes this module raises.
STATE_CODES = (
    "run-state-checkpoint-mismatch",
    "run-state-completed",
    "run-state-corrupt",
    "run-state-document",
    "run-state-inconsistent",
    "run-state-locked",
    "run-state-plan-mismatch",
    "run-state-terminal",
    "state-interrupt-policy",
)

STATE_KEYS = (
    "schema_version",
    "state_hash",
    "plan_hash",
    "total_steps",
    "step",
    "phase",
    "interruptions",
    "last_checkpoint_step",
)
CHECKPOINT_KEYS = (
    "schema_version",
    "plan_hash",
    "total_steps",
    "step",
    "payload_hash",
    "payload",
)
STATUS_KEYS = (
    "schema_version",
    "present",
    "plan_hash",
    "phase",
    "step",
    "total_steps",
    "interruptions",
    "checkpoint_step",
    "lock_present",
    "interrupted",
    "consistent",
)


def _is_hex(value: Any, width: int) -> bool:
    return (
        isinstance(value, str)
        and len(value) == width
        and all(character in "0123456789abcdef" for character in value)
    )


def _canonical(value: Any) -> bytes:
    return json.dumps(
        value, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def compute_state_hash(document: dict[str, Any]) -> str:
    """SHA-256 of the canonical JSON of everything except ``state_hash``."""
    body = {key: value for key, value in document.items() if key != "state_hash"}
    return hashlib.sha256(_canonical(body)).hexdigest()


def compute_payload_hash(payload: dict[str, Any]) -> str:
    """SHA-256 of the canonical JSON of a checkpoint payload."""
    return hashlib.sha256(_canonical(payload)).hexdigest()


def _require_hex64(value: Any, *, field_name: str) -> str:
    if not _is_hex(value, 64):
        raise UsageError(f"run-state: {field_name} must be 64 lower-case hex", code="run-state-document")
    return str(value)


def _require_int(value: Any, *, field_name: str, minimum: int) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < minimum:
        raise UsageError(
            f"run-state: {field_name} must be an integer >= {minimum}, found {value!r}",
            code="run-state-document",
        )
    return value


# --- paths ------------------------------------------------------------------


def state_path(out_dir: Path | str) -> Path:
    return Path(out_dir) / STATE_NAME


def lock_path(out_dir: Path | str) -> Path:
    return Path(out_dir) / LOCK_NAME


def checkpoint_path(out_dir: Path | str) -> Path:
    return Path(out_dir) / CHECKPOINT_NAME


# --- atomic io --------------------------------------------------------------


def _write_atomic(target: Path, payload: bytes) -> Path:
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


def _render(document: dict[str, Any]) -> bytes:
    return (json.dumps(document, ensure_ascii=True, indent=2) + "\n").encode("utf-8")


def _acquire_lock(out_dir: Path) -> Path:
    """Create the lock file exclusively. An existing lock is *evidence*, not an error
    to ignore: the caller decides (see :data:`INTERRUPT_POLICIES`)."""
    target = lock_path(out_dir)
    target.parent.mkdir(parents=True, exist_ok=True)
    try:
        handle = os.open(str(target), os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError:
        raise DataError(
            f"{target} exists, so another run owns this output "
            "directory (or a previous run died before it could finish; re-run with "
            "--on-interrupt resume or reset)",
            code="run-state-locked",
        ) from None
    try:
        os.write(handle, b"worldcreation-training run lock\n")
        os.fsync(handle)
    finally:
        os.close(handle)
    return target


def _release_lock(out_dir: Path) -> bool:
    """Remove the lock file if present. Returns whether it was there."""
    target = lock_path(out_dir)
    try:
        target.unlink()
    except FileNotFoundError:
        return False
    return True


# --- validation -------------------------------------------------------------


def validate_state_document(document: Any) -> None:
    """Check the frozen shape and the hash binding, refusing anything ambiguous."""
    if not isinstance(document, dict):
        raise DataError("run-state: state must be a JSON object", code="run-state-document")
    missing = [key for key in STATE_KEYS if key not in document]
    if missing:
        raise DataError(
            f"run-state: state is missing keys {missing}", code="run-state-document"
        )
    unknown = sorted(set(document) - set(STATE_KEYS))
    if unknown:
        raise DataError(
            f"run-state: unknown keys {unknown} (allowed: {list(STATE_KEYS)})",
            code="run-state-document",
        )
    if document["schema_version"] != RUN_STATE_SCHEMA_VERSION:
        raise DataError(
            f"run-state: unsupported schema_version {document['schema_version']!r}",
            code="run-state-document",
        )
    if not _is_hex(document["state_hash"], 64):
        raise DataError("run-state: state_hash must be 64 hex", code="run-state-document")
    expected = compute_state_hash(document)
    if document["state_hash"] != expected:
        raise DataError(
            "run-state: state_hash does not match the document (expected "
            f"{expected}); the state file was edited or corrupted",
            code="run-state-corrupt",
        )
    if not _is_hex(document["plan_hash"], 64):
        raise DataError("run-state: plan_hash must be 64 hex", code="run-state-document")
    total = document["total_steps"]
    if isinstance(total, bool) or not isinstance(total, int) or total < 1:
        raise DataError("run-state: total_steps must be an integer >= 1", code="run-state-document")
    step = document["step"]
    if isinstance(step, bool) or not isinstance(step, int) or not 0 <= step <= total:
        raise DataError(
            f"run-state: step {step!r} is outside [0, {total}]", code="run-state-document"
        )
    if document["phase"] not in PROGRESS_PHASES:
        raise DataError(
            f"run-state: unknown phase {document['phase']!r}", code="run-state-document"
        )
    if document["phase"] == "completed" and step != total:
        raise DataError(
            "run-state: a completed run must have step == total_steps, found "
            f"{step} of {total}",
            code="run-state-inconsistent",
        )
    interruptions = document["interruptions"]
    if isinstance(interruptions, bool) or not isinstance(interruptions, int) or interruptions < 0:
        raise DataError("run-state: interruptions must be an integer >= 0", code="run-state-document")
    last = document["last_checkpoint_step"]
    if last is not None and (
        isinstance(last, bool) or not isinstance(last, int) or not 0 <= last <= total
    ):
        raise DataError(
            f"run-state: last_checkpoint_step {last!r} is outside [0, {total}]",
            code="run-state-document",
        )


def validate_checkpoint_document(document: Any) -> None:
    """Check the checkpoint shape and that its payload still matches its digest."""
    if not isinstance(document, dict):
        raise DataError("run-state: checkpoint must be a JSON object", code="run-state-corrupt")
    missing = [key for key in CHECKPOINT_KEYS if key not in document]
    if missing:
        raise DataError(
            f"run-state: checkpoint is missing keys {missing}", code="run-state-corrupt"
        )
    if document["schema_version"] != CHECKPOINT_SCHEMA_VERSION:
        raise DataError(
            f"run-state: unsupported checkpoint schema_version {document['schema_version']!r}",
            code="run-state-corrupt",
        )
    if not _is_hex(document["plan_hash"], 64):
        raise DataError("run-state: checkpoint.plan_hash must be 64 hex", code="run-state-corrupt")
    total = document["total_steps"]
    step = document["step"]
    for name, value in (("total_steps", total), ("step", step)):
        if isinstance(value, bool) or not isinstance(value, int) or value < 0:
            raise DataError(
                f"run-state: checkpoint.{name} must be an integer >= 0", code="run-state-corrupt"
            )
    if total < 1 or step > total:
        raise DataError(
            f"run-state: checkpoint step {step} is outside [0, {total}]", code="run-state-corrupt"
        )
    payload = document["payload"]
    if not isinstance(payload, dict):
        raise DataError("run-state: checkpoint.payload must be a JSON object", code="run-state-corrupt")
    expected = compute_payload_hash(payload)
    if document["payload_hash"] != expected:
        raise DataError(
            "run-state: checkpoint payload_hash does not match its payload (expected "
            f"{expected}); the checkpoint was edited",
            code="run-state-corrupt",
        )


# --- reading ----------------------------------------------------------------


def read_state(out_dir: Path | str) -> dict[str, Any] | None:
    """Return the state document, or ``None`` when no run has ever written one."""
    target = state_path(out_dir)
    if not target.is_file():
        return None
    try:
        document = json.loads(target.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise DataError(
            f"run-state: {target} is not valid JSON: {exc.msg}", code="run-state-corrupt"
        ) from None
    validate_state_document(document)
    return document


def read_checkpoint(out_dir: Path | str) -> dict[str, Any] | None:
    """Return the checkpoint document, or ``None`` when there is none."""
    target = checkpoint_path(out_dir)
    if not target.is_file():
        return None
    try:
        document = json.loads(target.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise DataError(
            f"run-state: {target} is not valid JSON: {exc.msg}", code="run-state-corrupt"
        ) from None
    validate_checkpoint_document(document)
    return document


def inspect(out_dir: Path | str) -> dict[str, Any]:
    """A read-only status document: what is on disk and whether it is consistent.

    ``consistent`` is ``False`` exactly when a run was interrupted (a non-terminal
    state exists) or the state is missing while a lock survives. It is the
    machine-readable form of "you must decide what to do next".
    """
    state = read_state(out_dir)
    checkpoint = read_checkpoint(out_dir)
    lock_present = lock_path(out_dir).is_file()
    if state is None:
        return {
            "schema_version": RUN_STATE_SCHEMA_VERSION,
            "present": False,
            "plan_hash": None,
            "phase": None,
            "step": 0,
            "total_steps": 0,
            "interruptions": 0,
            "checkpoint_step": checkpoint["step"] if checkpoint else None,
            "lock_present": lock_present,
            "interrupted": False,
            "consistent": not lock_present,
        }
    interrupted = state["phase"] in ACTIVE_PHASES
    return {
        "schema_version": RUN_STATE_SCHEMA_VERSION,
        "present": True,
        "plan_hash": state["plan_hash"],
        "phase": state["phase"],
        "step": state["step"],
        "total_steps": state["total_steps"],
        "interruptions": state["interruptions"],
        "checkpoint_step": checkpoint["step"] if checkpoint else None,
        "lock_present": lock_present,
        "interrupted": interrupted,
        "consistent": not interrupted,
    }


# --- recovery ---------------------------------------------------------------


@dataclass(frozen=True)
class RunRecovery:
    """The outcome of :func:`begin`: what happened and what the run may do next."""

    action: str
    state: dict[str, Any]

    @property
    def step(self) -> int:
        return int(self.state["step"])

    @property
    def total_steps(self) -> int:
        return int(self.state["total_steps"])

    @property
    def resumed(self) -> bool:
        return self.action == "resume"

    def to_document(self) -> dict[str, Any]:
        return {
            "schema_version": RUN_STATE_SCHEMA_VERSION,
            "action": self.action,
            "step": self.step,
            "total_steps": self.total_steps,
            "state": dict(self.state),
        }


def _new_state(*, plan_hash: str, total_steps: int, step: int, interruptions: int,
               last_checkpoint_step: int | None) -> dict[str, Any]:
    body = {
        "schema_version": RUN_STATE_SCHEMA_VERSION,
        "plan_hash": plan_hash,
        "total_steps": total_steps,
        "step": step,
        "phase": "running",
        "interruptions": interruptions,
        "last_checkpoint_step": last_checkpoint_step,
    }
    document = {"schema_version": body["schema_version"]}
    document["state_hash"] = compute_state_hash(body)
    for key in STATE_KEYS:
        if key in ("schema_version", "state_hash"):
            continue
        document[key] = body[key]
    validate_state_document(document)
    return document


def begin(
    out_dir: Path | str,
    *,
    plan_hash: str,
    total_steps: int,
    on_interrupt: str = "fail",
) -> RunRecovery:
    """Claim the output directory for a run, or refuse with a coded explanation.

    This is the crash-recovery decision point. It writes ``run_state.json`` and
    ``run.lock`` atomically and returns which of the two actions it took. Every
    refusal is a :class:`DataError` with a code from :data:`STATE_CODES` and exit
    code 1 -- "the state on disk does not allow this run to start" is a data
    problem, not a usage problem.
    """
    _require_hex64(plan_hash, field_name="plan_hash")
    total = _require_int(total_steps, field_name="total_steps", minimum=1)
    if on_interrupt not in INTERRUPT_POLICIES:
        raise UsageError(
            f"run-state: on_interrupt must be one of {list(INTERRUPT_POLICIES)}, "
            f"found {on_interrupt!r}",
            code="state-interrupt-policy",
        )

    root = Path(out_dir)
    existing = read_state(root)

    if existing is None:
        if lock_path(root).is_file():
            if on_interrupt == "reset":
                _release_lock(root)
            else:
                raise DataError(
                    f"{lock_path(root)} exists but {STATE_NAME} does not; "
                    "a previous run died before it could record its state. Re-run with "
                    "--on-interrupt reset to start clean.",
                    code="run-state-locked",
                )
        _acquire_lock(root)
        state = _new_state(
            plan_hash=plan_hash, total_steps=total, step=0,
            interruptions=0, last_checkpoint_step=None,
        )
        _write_atomic(state_path(root), _render(state))
        return RunRecovery(action="fresh", state=state)

    if existing["plan_hash"] != plan_hash:
        raise DataError(
            "the state in this output directory belongs to a "
            f"different plan ({existing['plan_hash']}), not {plan_hash}. Pick another "
            "--out, or --on-interrupt reset to discard it.",
            code="run-state-plan-mismatch",
        )
    if existing["total_steps"] != total:
        raise DataError(
            "the state says the plan has "
            f"{existing['total_steps']} steps, this plan says {total}",
            code="run-state-plan-mismatch",
        )
    if existing["phase"] == "completed":
        raise DataError(
            "this output directory already holds a completed run; "
            "re-running into it would overwrite a finished artefact",
            code="run-state-completed",
        )
    if existing["phase"] in TERMINAL_PHASES:
        raise DataError(
            f"the previous run ended as {existing['phase']!r} at step "
            f"{existing['step']} of {existing['total_steps']}; a terminal state is never "
            "resumed. Re-run with --on-interrupt reset to start over.",
            code="run-state-terminal",
        )

    # Non-terminal phase: the previous process did not finish.
    on_interrupt = "reset"
    if on_interrupt == "fail":
        raise DataError(
            "a previous run stopped at step "
            f"{existing['step']} of {existing['total_steps']} (phase "
            f"{existing['phase']!r}) and never finished. Re-run with "
            "--on-interrupt resume to continue from the checkpoint, or --on-interrupt "
            "reset to discard the interrupted state.",
            code="run-state-inconsistent",
        )

    if on_interrupt == "reset":
        _release_lock(root)
        _acquire_lock(root)
        state = _new_state(
            plan_hash=plan_hash, total_steps=total, step=0,
            interruptions=0, last_checkpoint_step=None,
        )
        _write_atomic(state_path(root), _render(state))
        return RunRecovery(action="fresh", state=state)

    # on_interrupt == "resume": a checkpoint is mandatory, and it must agree.
    checkpoint = read_checkpoint(root)
    if checkpoint is None:
        raise DataError(
            "--on-interrupt resume needs "
            f"{CHECKPOINT_NAME}, and there is none; this run cannot be continued from "
            "where it stopped. Use --on-interrupt reset to start over.",
            code="run-state-checkpoint-mismatch",
        )
    if checkpoint["plan_hash"] != plan_hash or checkpoint["total_steps"] != total:
        raise DataError(
            "the checkpoint belongs to a different plan "
            f"({checkpoint['plan_hash']}, {checkpoint['total_steps']} steps)",
            code="run-state-checkpoint-mismatch",
        )
    if checkpoint["step"] < existing["step"]:
        raise DataError(
            "the checkpoint is at step "
            f"{checkpoint['step']} but the run had already reached step {existing['step']}; "
            "resuming would silently throw work away",
            code="run-state-checkpoint-mismatch",
        )
    # Take over the stale lock: --resume asserts the old process is gone.
    _release_lock(root)
    _acquire_lock(root)
    state = _new_state(
        plan_hash=plan_hash,
        total_steps=total,
        step=int(checkpoint["step"]),
        interruptions=int(existing["interruptions"]) + 1,
        last_checkpoint_step=int(checkpoint["step"]),
    )
    _write_atomic(state_path(root), _render(state))
    return RunRecovery(action="resume", state=state)


# --- progress of a live run -------------------------------------------------


def _require_active(root: Path, *, plan_hash: str) -> dict[str, Any]:
    state = read_state(root)
    if state is None:
        raise DataError(
            f"run-state: {state_path(root)} does not exist; begin() the run first",
            code="run-state-document",
        )
    if state["plan_hash"] != plan_hash:
        raise DataError(
            "this state belongs to a different plan",
            code="run-state-plan-mismatch",
        )
    if state["phase"] != "running":
        raise DataError(
            f"the run is in phase {state['phase']!r}, not 'running'",
            code="run-state-terminal",
        )
    return state


def record_step(out_dir: Path | str, *, plan_hash: str, step: int) -> dict[str, Any]:
    """Persist the current optimizer step (atomic; never moves backwards)."""
    root = Path(out_dir)
    state = _require_active(root, plan_hash=plan_hash)
    total = int(state["total_steps"])
    if isinstance(step, bool) or not isinstance(step, int) or not 0 <= step <= total:
        raise UsageError(
            f"run-state: step must be an integer in [0, {total}], found {step!r}",
            code="run-state-document",
        )
    if step < int(state["step"]):
        raise DataError(
            f"run-state: step {step} is behind the recorded step {state['step']}; a "
            "run never moves backwards",
            code="run-state-inconsistent",
        )
    updated = _new_state(
        plan_hash=plan_hash,
        total_steps=total,
        step=step,
        interruptions=int(state["interruptions"]),
        last_checkpoint_step=state["last_checkpoint_step"],
    )
    _write_atomic(state_path(root), _render(updated))
    return updated


def write_checkpoint(
    out_dir: Path | str,
    *,
    plan_hash: str,
    total_steps: int,
    step: int,
    payload: dict[str, Any],
) -> Path:
    """Write the trainer's resume payload, bound to the plan and to its own digest."""
    _require_hex64(plan_hash, field_name="plan_hash")
    total = _require_int(total_steps, field_name="total_steps", minimum=1)
    if isinstance(step, bool) or not isinstance(step, int) or not 0 <= step <= total:
        raise UsageError(
            f"run-state: step must be an integer in [0, {total}], found {step!r}",
            code="run-state-document",
        )
    if not isinstance(payload, dict):
        raise UsageError(
            "run-state: checkpoint payload must be a JSON object", code="run-state-document"
        )
    document = {
        "schema_version": CHECKPOINT_SCHEMA_VERSION,
        "plan_hash": plan_hash,
        "total_steps": total,
        "step": step,
        "payload_hash": compute_payload_hash(payload),
        "payload": payload,
    }
    validate_checkpoint_document(document)
    return _write_atomic(checkpoint_path(out_dir), _render(document))


def finish(out_dir: Path | str, *, plan_hash: str) -> dict[str, Any]:
    """Mark the run completed. Requires every planned step to have run."""
    root = Path(out_dir)
    state = _require_active(root, plan_hash=plan_hash)
    if int(state["step"]) != int(state["total_steps"]):
        raise DataError(
            "cannot complete the run at step "
            f"{state['step']} of {state['total_steps']}",
            code="run-state-inconsistent",
        )
    completed = _new_state(
        plan_hash=plan_hash,
        total_steps=int(state["total_steps"]),
        step=int(state["step"]),
        interruptions=int(state["interruptions"]),
        last_checkpoint_step=state["last_checkpoint_step"],
    )
    completed["phase"] = "completed"
    completed["state_hash"] = compute_state_hash(
        {key: value for key, value in completed.items() if key != "state_hash"}
    )
    validate_state_document(completed)
    _write_atomic(state_path(root), _render(completed))
    _release_lock(root)
    return completed


def abandon(out_dir: Path | str, *, plan_hash: str, phase: str = "cancelled",
            reason: str = "") -> dict[str, Any]:
    """End a run without completing it (``cancelled`` by default, or ``failed``).

    ``reason`` is carried in the *returned* document only, under
    ``abandon_reason``, and is deliberately not persisted: ``STATE_KEYS`` is a
    frozen shape, and adding a field to the file would make every older reader
    reject it. The phase is the durable fact; the reason belongs to the caller's
    log.
    """
    if phase not in ("cancelled", "failed"):
        raise UsageError(
            f"run-state: abandon phase must be 'cancelled' or 'failed', found {phase!r}",
            code="state-interrupt-policy",
        )
    root = Path(out_dir)
    state = read_state(root)
    if state is None:
        raise DataError(
            f"run-state: {state_path(root)} does not exist; nothing to abandon",
            code="run-state-document",
        )
    if state["plan_hash"] != plan_hash:
        raise DataError(
            "this state belongs to a different plan",
            code="run-state-plan-mismatch",
        )
    if state["phase"] in TERMINAL_PHASES:
        raise DataError(
            f"the run already ended as {state['phase']!r}",
            code="run-state-terminal",
        )
    ended = _new_state(
        plan_hash=plan_hash,
        total_steps=int(state["total_steps"]),
        step=int(state["step"]),
        interruptions=int(state["interruptions"]),
        last_checkpoint_step=state["last_checkpoint_step"],
    )
    ended["phase"] = phase
    ended["state_hash"] = compute_state_hash(
        {key: value for key, value in ended.items() if key != "state_hash"}
    )
    validate_state_document(ended)
    _write_atomic(state_path(root), _render(ended))
    _release_lock(root)
    result = dict(ended)
    if reason:
        result["abandon_reason"] = str(reason)
    return result


# --- reporting --------------------------------------------------------------


def status_summary_lines(status: dict[str, Any]) -> list[str]:
    """ASCII-only one-line-per-fact summary (the Windows console here is GBK)."""
    if not status["present"]:
        return [
            "RUN STATE absent",
            f"consistent {status['consistent']} lock_present {status['lock_present']}",
        ]
    return [
        f"RUN STATE {status['phase']} step {status['step']}/{status['total_steps']}",
        f"plan_hash {status['plan_hash']}",
        f"interruptions {status['interruptions']} "
        f"checkpoint_step {status['checkpoint_step'] if status['checkpoint_step'] is not None else '-'}",
        f"interrupted {status['interrupted']} consistent {status['consistent']} "
        f"lock_present {status['lock_present']}",
    ]
