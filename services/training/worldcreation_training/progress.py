"""Progress and cancellation as a pure state machine (CAP-112).

A training UI needs to say "step 120 of 360, 2m left" and needs a cancel button
that actually stops the run. Both are *logic*, not I/O, and both are where the
honest bugs live: an ETA computed by reading the clock is a guess dressed as a
measurement, and a cancel that only sets a flag is a suggestion the training loop
can ignore.

This module is that logic and nothing else:

* no clock, no randomness, no environment lookup, no process, no thread -- a test
  asserts that ``time``/``datetime``/``threading`` are not imported here;
* progress is counted in **optimizer steps** with a known denominator
  (``plan.schedule.total_steps``), so a percentage is exact integer arithmetic,
  never a wall-clock extrapolation;
* the ETA is ``remaining_steps * seconds_per_step``, i.e. it uses a per-step
  cost the caller *measured* plus a step count we *know*. With no measured rate
  the ETA is ``None`` ("unknown"), which is the honest answer -- printing ``0``
  or ``inf`` would be a fabricated number;
* cancellation is one-way and idempotent: :meth:`Progress.request_cancel` returns
  ``True`` the first time it is accepted and ``False`` afterwards without
  changing anything, and every state-advancing method **refuses** to run once a
  cancel was requested (:class:`~worldcreation_training.errors.DataError` with
  code ``progress-cancelled``). "Cancelled" is not a flag a loop may ignore.

Phases (closed set, :data:`PROGRESS_PHASES`)
-------------------------------------------

``pending`` -> ``running`` -> ``completed`` is the happy path.
``running`` -> ``cancelling`` -> ``cancelled`` is the cancel path.
``running`` -> ``failed`` is an error path. ``completed`` and ``cancelled`` are
terminal: no transition leaves them, which is what makes the cancel irreversible.

Cross-process note
------------------

A state machine cannot stop a process that has already died; that is
:mod:`worldcreation_training.runstate`'s job (lock file + checkpoint, with an
explicit "state was interrupted" answer). This module describes a live run.
"""

from __future__ import annotations

from typing import Any

from .errors import DataError, UsageError

#: Closed set of phases. A new phase is a contract change, not a code change.
PROGRESS_PHASES = (
    "pending",
    "running",
    "cancelling",
    "cancelled",
    "completed",
    "failed",
)

#: Phases from which no further step may be taken.
TERMINAL_PHASES = ("cancelled", "completed", "failed")
#: Phases in which a cancel request is accepted (and turns into ``cancelling``).
CANCELLABLE_PHASES = ("pending", "running")

#: Closed set of codes this module raises.
PROGRESS_CODES = (
    "progress-cancelled",
    "progress-complete",
    "progress-phase",
    "progress-state-document",
    "progress-steps",
    "progress-total-steps",
)

PROGRESS_SCHEMA_VERSION = 1

PROGRESS_KEYS = (
    "schema_version",
    "total_steps",
    "step",
    "phase",
    "cancel_requested",
    "cancel_reason",
    "remaining_steps",
    "not_measured",
)

#: 进度文档里**明说测不到**的量，逐条带原因。
#: 这不是免责声明：`to_document()` 里就带着它，读文档的机器不必读文档说明。
#: 这些量不是「暂时没好」——本模块按设计不导入 `time`/`datetime`，
#: 且 `run_state.json` 的 `STATE_KEYS` 里没有任何时间戳，
#: 所以墙钟耗时和吞吐在现有数据上**不可能**被测出来。
NOT_MEASURED = (
    {
        "metric": "elapsed-seconds",
        "reason": "no instant is recorded anywhere: run_state.json has no date field and "
        "this module may not import the stdlib module that reads one",
    },
    {
        "metric": "throughput-samples-per-second",
        "reason": "a rate needs two instants; neither the run state nor the archive "
        "records a pair for the same run",
    },
    {
        "metric": "eta_seconds",
        "reason": "computed only from a caller-supplied --seconds-per-step; with none it "
        "is null rather than derived from a guess",
    },
    {
        "metric": "samples-processed",
        "reason": "a trainer would have to report it; this package never starts one, so "
        "sample counts here are counts of files on disk, never of work done",
    },
)


def not_measured_block() -> list[dict[str, str]]:
    """进度文档固定携带的「未测量」清单（深拷贝，调用方改不动模块常量）。"""
    return [dict(item) for item in NOT_MEASURED]


def _require_int(value: Any, *, name: str, minimum: int) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise UsageError(f"progress: {name} must be an integer", code="progress-total-steps")
    if value < minimum:
        raise UsageError(
            f"progress: {name} must be >= {minimum}, found {value}", code="progress-total-steps"
        )
    return value


class Progress:
    """One run's step counter, phase and cancel flag. Pure, synchronous, boring.

    Construct with the total number of optimizer steps the plan announced; that
    number is the denominator of every percentage this object reports, which is
    why a plan with ``total_steps == 0`` is refused upstream.
    """

    __slots__ = ("_total_steps", "_step", "_phase", "_cancel_reason")

    def __init__(self, total_steps: int) -> None:
        self._total_steps = _require_int(total_steps, name="total_steps", minimum=1)
        self._step = 0
        self._phase = "pending"
        self._cancel_reason: str | None = None

    # --- read-only state ---------------------------------------------------

    @property
    def total_steps(self) -> int:
        return self._total_steps

    @property
    def step(self) -> int:
        return self._step

    @property
    def phase(self) -> str:
        return self._phase

    @property
    def cancel_reason(self) -> str | None:
        return self._cancel_reason

    @property
    def cancel_requested(self) -> bool:
        """True from the moment a cancel is accepted, and for ever after.

        Derived from the phase only, so ``failed`` (which may carry a reason) is
        not mistaken for "cancelled", and a cancel cannot be un-requested by
        clearing the reason.
        """
        return self._phase in ("cancelling", "cancelled")

    @property
    def remaining_steps(self) -> int:
        return max(0, self._total_steps - self._step)

    @property
    def finished(self) -> bool:
        return self._phase in TERMINAL_PHASES

    def fraction_basis_points(self) -> int:
        """Completion in basis points (0..10000) by integer division.

        Basis points rather than a float percentage so ``100.00%`` is reached
        exactly when ``step == total_steps`` and never one rounding step early.
        """
        return (self._step * 10_000) // self._total_steps

    def eta_seconds(self, seconds_per_step: float | None) -> float | None:
        """``remaining_steps * seconds_per_step``, or ``None`` when unknown.

        The only inputs are a step count we know and a per-step cost the caller
        measured. Passing ``None`` (no measurement yet) returns ``None``: an
        unknown ETA is reported as unknown instead of as zero.
        """
        if seconds_per_step is None:
            return None
        if isinstance(seconds_per_step, bool) or not isinstance(seconds_per_step, (int, float)):
            raise UsageError(
                "progress: seconds_per_step must be a number or None", code="progress-steps"
            )
        cost = float(seconds_per_step)
        if not 0.0 <= cost < float("inf"):
            raise UsageError(
                f"progress: seconds_per_step must be finite and >= 0, found {cost!r}",
                code="progress-steps",
            )
        return round(self.remaining_steps * cost, 6)

    # --- transitions -------------------------------------------------------

    def start(self) -> None:
        """``pending`` -> ``running``. Refuses if already started or cancelled."""
        if self.cancel_requested:
            raise DataError(
                "progress: this run was cancelled before it started; refusing to start it",
                code="progress-cancelled",
            )
        if self._phase != "pending":
            raise DataError(
                f"progress: start() needs phase 'pending', found {self._phase!r}",
                code="progress-phase",
            )
        self._phase = "running"

    def advance(self, steps: int = 1) -> int:
        """Add ``steps`` and return the new step count.

        Refuses after a cancel (:class:`DataError` ``progress-cancelled``): that
        refusal is the whole point of the module, because a training loop that
        keeps stepping after a cancel is the bug this state machine exists to
        make impossible. The counter never exceeds ``total_steps``; reaching it
        moves the phase to ``completed``.
        """
        if self.cancel_requested:
            raise DataError(
                "progress: cancelled; refusing to advance (cancel is one-way)",
                code="progress-cancelled",
            )
        if self._phase != "running":
            raise DataError(
                f"progress: advance() needs phase 'running', found {self._phase!r}",
                code="progress-phase",
            )
        if isinstance(steps, bool) or not isinstance(steps, int) or steps < 1:
            raise UsageError(
                f"progress: steps must be an integer >= 1, found {steps!r}", code="progress-steps"
            )
        if self._step + steps > self._total_steps:
            raise DataError(
                f"progress: advancing {steps} step(s) from {self._step} would exceed the "
                f"planned {self._total_steps}",
                code="progress-steps",
            )
        self._step += steps
        if self._step == self._total_steps:
            self._phase = "completed"
        return self._step

    def request_cancel(self, reason: str = "") -> bool:
        """Ask to stop. Returns ``True`` on the first accepted request, else ``False``.

        Idempotent: a second request changes nothing and reports ``False``, so a
        UI that fires the callback twice cannot corrupt the state. A request
        against a terminal phase is refused by returning ``False`` (the run is
        already over; pretending to cancel it would be a lie).
        """
        if self._phase in ("cancelling", "cancelled"):
            return False
        if self._phase not in CANCELLABLE_PHASES:
            return False
        self._cancel_reason = str(reason or "")
        self._phase = "cancelling"
        return True

    def acknowledge_cancel(self) -> None:
        """``cancelling`` -> ``cancelled``: the loop observed the cancel and stopped."""
        if self._phase == "cancelled":
            return
        if self._phase != "cancelling":
            raise DataError(
                f"progress: acknowledge_cancel() needs phase 'cancelling', found {self._phase!r}",
                code="progress-phase",
            )
        self._phase = "cancelled"

    def finish(self) -> None:
        """``running`` -> ``completed`` only when every planned step ran."""
        if self._phase == "completed":
            return
        if self.cancel_requested:
            raise DataError(
                "progress: cancelled; a cancelled run cannot be reported as completed",
                code="progress-cancelled",
            )
        if self._phase != "running":
            raise DataError(
                f"progress: finish() needs phase 'running', found {self._phase!r}",
                code="progress-phase",
            )
        if self._step != self._total_steps:
            raise DataError(
                f"progress: finish() at step {self._step} of {self._total_steps}; a run is "
                "complete only after every planned step",
                code="progress-steps",
            )
        self._phase = "completed"

    def fail(self, reason: str = "") -> None:
        """``running``/``cancelling`` -> ``failed``. Cancelled stays cancelled."""
        if self._phase in ("completed", "cancelled"):
            raise DataError(
                f"progress: cannot fail a run in phase {self._phase!r}", code="progress-phase"
            )
        self._cancel_reason = self._cancel_reason or (str(reason or "") or None)
        self._phase = "failed"

    # --- documents ---------------------------------------------------------

    def to_document(self) -> dict[str, Any]:
        """The frozen JSON shape of this state (no clock, no host, no id).

        `not_measured` 是文档的一部分而不是注释：一份进度报告同时说明它测到了什么
        （`step`/`total_steps`）和它测不到什么，读者不必去读 README 才知道。
        """
        return {
            "schema_version": PROGRESS_SCHEMA_VERSION,
            "total_steps": self._total_steps,
            "step": self._step,
            "phase": self._phase,
            "cancel_requested": self.cancel_requested,
            "cancel_reason": self._cancel_reason,
            "remaining_steps": self.remaining_steps,
            "not_measured": not_measured_block(),
        }

    @classmethod
    def from_document(cls, document: Any) -> "Progress":
        """Rebuild a state document, refusing anything that cannot be honest."""
        if not isinstance(document, dict):
            raise DataError(
                "progress: state document must be a JSON object", code="progress-state-document"
            )
        # not_measured 是说明而不是状态：缺了它不影响重建，而重建出来的文档会自己补上，
        # 所以一份旧的状态文件不会因为这次改动变成不可读。
        required = [key for key in PROGRESS_KEYS if key != "not_measured"]
        missing = [key for key in required if key not in document]
        if missing:
            raise DataError(
                f"progress: state document is missing {missing}", code="progress-state-document"
            )
        if document["schema_version"] != PROGRESS_SCHEMA_VERSION:
            raise DataError(
                "progress: unsupported state schema_version "
                f"{document['schema_version']!r}",
                code="progress-state-document",
            )
        if document["phase"] not in PROGRESS_PHASES:
            raise DataError(
                f"progress: unknown phase {document['phase']!r}", code="progress-state-document"
            )
        progress = cls(document["total_steps"])
        step = document["step"]
        if isinstance(step, bool) or not isinstance(step, int) or not 0 <= step <= progress.total_steps:
            raise DataError(
                f"progress: step {step!r} is outside [0, {progress.total_steps}]",
                code="progress-steps",
            )
        progress._step = step
        progress._phase = document["phase"]
        reason = document["cancel_reason"]
        progress._cancel_reason = None if reason is None else str(reason)
        return progress


def eta_is_unknown(eta_seconds: float | None) -> bool:
    """Helper for UIs: ``True`` when no honest ETA can be given yet."""
    return eta_seconds is None
