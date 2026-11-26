"""Typed errors shared by every entry point.

The CLI contract (JOB-0012 contract 4.2) freezes four exit codes:

======  ==========================================================
code    meaning
======  ==========================================================
0       success
1       invalid data or configuration
2       usage error
3       environment does not satisfy the training preconditions
======  ==========================================================

Every error raised on purpose by this package derives from
:class:`TrainingError` and carries its own ``exit_code`` and stable ``code``
string. ``cli.main`` is the only place that turns them into process exit
codes, so library callers can tell the four cases apart without parsing text.
"""

from __future__ import annotations

EXIT_OK = 0
EXIT_DATA = 1
EXIT_USAGE = 2
EXIT_ENVIRONMENT = 3


class TrainingError(Exception):
    """Base class for every deliberate failure of this package."""

    exit_code: int = EXIT_DATA
    code: str = "training-error"

    def __init__(self, message: str, *, code: str | None = None) -> None:
        super().__init__(message)
        self.message = message
        if code is not None:
            self.code = code

    def __str__(self) -> str:  # pragma: no cover - trivial formatting
        return f"{self.code}: {self.message}"


class DataError(TrainingError):
    """Dataset, archive or generated-configuration content is invalid (exit 1)."""

    exit_code = EXIT_DATA
    code = "data-invalid"


class UsageError(TrainingError):
    """The caller asked for something that is not a supported invocation (exit 2)."""

    exit_code = EXIT_USAGE
    code = "usage"


class EnvironmentUnavailable(TrainingError):
    """The machine cannot satisfy the request: no CUDA, too little VRAM (exit 3)."""

    exit_code = EXIT_ENVIRONMENT
    code = "environment-unavailable"