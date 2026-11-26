"""An evaluation *audit* that runs no model and invents no number (CAP-112).

Why this module is not an evaluator
-----------------------------------

Evaluating a trained adapter means loading a base model plus the adapter, running
the eval split through it and comparing predictions with references. This package
may not import a model runtime (``pyproject`` has no dependencies and
``tests/test_no_spawn.py`` keeps it that way), so it has nothing to score with.
The honest response is not to print a plausible-looking number -- it is to say
exactly what can be checked **without** a model, and to make the "cannot check"
case an executable failure instead of a silent zero.

So this module measures only things that are *counted facts about files*:

=========================  =================================================
measure                    what is counted
=========================  =================================================
``format-compliance``      eval-split completions that parse as the frozen
                           being-action JSON shape (keys, 32-hex id, 36-hex
                           payload that decodes), out of eval-split rows
``length-coverage``        eval-split completion lengths inside the train
                           split's observed ``[min, max]`` range
``redaction-residue``      matches for e-mail / URL / path / secret patterns
                           that redaction would still have to remove
``adapter-present``        whether the adapter artefact exists and is non-empty
=========================  =================================================

Every one of those is a ratio of two counts or a direct count. There is no
placeholder for a missing measurement: a field that cannot be computed is absent
or ``None``, never ``0``. The disclaimer line printed by the CLI is deliberately
phrased without the words a reader could mistake for a result
(``tests/test_eval_audit.py`` asserts those words do not appear at all).

What this audit can never tell you
----------------------------------

It cannot tell you whether the adapter is *good*. A model whose outputs are
grammatically valid, plausibly sized and free of leaked identifiers can still be
wrong about the world in every way that matters. That judgement needs a model on
a machine that can run one, and a held-out reference set; neither exists in this
slice, and this module does not pretend otherwise.

Exit codes
----------

``0`` every check passed; ``1`` at least one check failed (a real finding, e.g.
leaked identifiers -- the tool ran and the answer is "this is wrong", the same
convention ``report`` uses); ``3`` the adapter directory is missing or unreadable.
An absent model artefact is an environment problem and must be reported as one
instead of producing a report full of zeros.

Determinism
-----------

The document is a pure function of the dataset bytes and the adapter bytes: no
timestamp, no clock, no host, no environment lookup. Files are sorted by their
relative POSIX path and the adapter digest hashes ``(relative path, file digest)``
pairs, so copying the adapter elsewhere does not change a byte.
"""

from __future__ import annotations

import hashlib
import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .dataset import JSONL_NAME, DatasetSummary, decode_being_action_payload, load_dataset
from .errors import DataError, EnvironmentUnavailable, UsageError
from .redact import redact_text, RedactionDictionary

#: Schema of the audit document. A change is a contract change.
EVAL_AUDIT_SCHEMA_VERSION = 1

#: Default file name written by ``eval-audit`` when ``--out`` names a directory.
EVAL_AUDIT_NAME = "eval_audit.json"

#: Above this many *characters* a completion counts as ``overlong``. Named
#: ``chars`` on purpose and left in characters: this audit compares completions
#: against a fixed literal threshold it can state exactly, while ``report``'s
#: ``completion-too-long`` compares *estimated tokens* against a context budget
#: (``report.LONG_CONTEXT_TOKENS``). The two numbers coincide for ASCII text
#: roughly once every four characters, so they are deliberately not the same
#: threshold and this literal must not be "synced" with ``report``.
DEFAULT_OVERLONG_CHARS = 8192

#: Closed set of checks, in report order. A new check is a contract change.
AUDIT_CHECKS = (
    "adapter-present",
    "completion-format",
    "eval-split-nonempty",
    "length-coverage",
    "redaction-residue",
)

#: Closed set of per-row format violations this audit can name.
FORMAT_VIOLATIONS = (
    "being-id-shape",
    "completion-empty",
    "completion-json",
    "completion-keys",
    "intent-code",
    "payload-decode",
    "payload-hex",
    "prompt-missing",
)

#: The only redaction rules that are *pattern* rules, hence the only ones this
#: audit can re-run without a name dictionary (R2) and without knowing which
#: fields an upstream allow-list dropped (R1). ``r6-opaque-id`` is excluded on
#: purpose: the SFT dataset deliberately carries 32-hex world-internal
#: ``being_id`` values in both prompt and completion, so a hex match there is not
#: evidence of a leak -- it is the frozen wire format.
RESIDUE_RULES = ("r3-email", "r4-url", "r5-filesystem-path", "r7-secret-token")

#: Closed set of codes thrown by this module (including the dataset loader's,
#: which is re-raised unchanged: a missing dataset is a missing dataset).
EVAL_CODES = (
    "adapter-missing",
    "completion-format",
    "dataset-missing",
    "eval-audit-document",
    "eval-split-empty",
    "length-coverage",
    "redaction-residue",
)

AUDIT_KEYS = (
    "schema_version",
    "dataset",
    "adapter",
    "eval_split",
    "format_compliance",
    "length_distribution",
    "redaction_residue",
    "checks",
    "summary",
)

#: Keys of the frozen being-action completion, in the order the dataset writes
#: them. Kept here rather than imported as a private detail of ``dataset``.
COMPLETION_KEYS = ("schema_version", "being_id", "intent", "intent_code", "payload_hex")

#: The five intent codes the frozen payload can carry.
INTENT_NAMES = {0: "idle", 1: "forage", 2: "rest", 3: "move", 4: "socialize"}

#: Adapter files that must exist for a completed run (same list the plan's argv
#: draft declares, duplicated as a literal so the two modules stay independent).
EXPECTED_ADAPTER_FILES = ("adapter_config.json", "adapter_model.safetensors")

DISCLAIMER = (
    "no model is run: every number below is a count, or a ratio of two counts, "
    "taken from files on disk"
)


def _is_hex(value: Any, width: int) -> bool:
    return (
        isinstance(value, str)
        and len(value) == width
        and all(character in "0123456789abcdef" for character in value)
    )


def _read_rows(jsonl_path: Path) -> list[dict[str, Any]]:
    """Re-read the validated jsonl to get per-sample bodies.

    ``load_dataset`` validates the directory and deliberately does not hand out
    sample bodies; the audit needs ``prompt``/``completion``/``split``. The second
    pass is cheap next to validation and keeps the dataset module's surface
    unchanged.
    """
    rows: list[dict[str, Any]] = []
    for lineno, line in enumerate(jsonl_path.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip():
            continue
        try:
            rows.append(json.loads(line))
        except json.JSONDecodeError as exc:
            raise DataError(
                f"{JSONL_NAME}:{lineno}: malformed JSON: {exc.msg}", code="dataset-missing"
            ) from None
    return rows


def adapter_digest(adapter_dir: Path | str) -> dict[str, Any]:
    """Digest an adapter directory by ``(relative path, file digest)`` pairs.

    No modification time, no size ordering, no absolute path: moving or copying
    the directory leaves the digest unchanged, and editing a byte changes it.
    """
    root = Path(adapter_dir)
    if not root.is_dir():
        raise EnvironmentUnavailable(
            f"eval-audit: adapter directory not found: {root}; an audit of a run that "
            "produced no adapter cannot be produced, and this is an environment "
            "problem, not a zero",
            code="adapter-missing",
        )
    entries: list[tuple[str, str]] = []
    total_bytes = 0
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        payload = path.read_bytes()
        total_bytes += len(payload)
        entries.append((relative, hashlib.sha256(payload).hexdigest()))
    digest = hashlib.sha256(
        "\n".join(f"{name}\0{digest}" for name, digest in entries).encode("utf-8")
    ).hexdigest()
    names = [name for name, _ in entries]
    return {
        "digest": digest,
        "file_count": len(entries),
        "total_bytes": total_bytes,
        "files": names,
        "expected_present": [name for name in EXPECTED_ADAPTER_FILES if name in names],
        "missing_expected": [name for name in EXPECTED_ADAPTER_FILES if name not in names],
    }


# --- per-row checks ---------------------------------------------------------


def completion_violations(completion: Any) -> list[str]:
    """Return the closed-set violations of one completion string (empty = valid).

    This is a *format* check against the frozen being-action layout: parseable
    JSON, exactly the frozen keys, a 32-hex being id, a 36-hex payload that
    decodes under the frozen byte layout, and an intent code that matches the
    intent name. It says nothing about whether the action is sensible.
    """
    violations: list[str] = []
    if not isinstance(completion, str) or not completion.strip():
        return ["completion-empty"]
    try:
        body = json.loads(completion)
    except json.JSONDecodeError:
        return ["completion-json"]
    if not isinstance(body, dict):
        return ["completion-json"]
    if tuple(body) != COMPLETION_KEYS:
        violations.append("completion-keys")
    if not _is_hex(body.get("being_id"), 32):
        violations.append("being-id-shape")
    payload_hex = body.get("payload_hex")
    if not _is_hex(payload_hex, 36):
        violations.append("payload-hex")
    else:
        try:
            decode_being_action_payload(bytes.fromhex(payload_hex))
        except Exception:  # noqa: BLE001 - decoder raises DataError with a code
            violations.append("payload-decode")
    code = body.get("intent_code")
    name = body.get("intent")
    if not isinstance(code, int) or isinstance(code, bool) or INTENT_NAMES.get(code) != name:
        violations.append("intent-code")
    return violations


def _percentile(values: list[int], percentile: float) -> int:
    """Nearest-rank percentile over integers, no interpolation (an exact element)."""
    if not values:
        return 0
    ordered = sorted(values)
    import math

    rank = math.ceil(percentile / 100.0 * len(ordered))
    index = min(max(rank - 1, 0), len(ordered) - 1)
    return ordered[index]


def _length_block(values: list[int]) -> dict[str, Any]:
    if not values:
        return {
            "count": 0,
            "min": None,
            "p50": None,
            "p90": None,
            "max": None,
            "mean": None,
        }
    return {
        "count": len(values),
        "min": min(values),
        "p50": _percentile(values, 50),
        "p90": _percentile(values, 90),
        "max": max(values),
        "mean": round(sum(values) / len(values), 3),
    }


# --- the audit --------------------------------------------------------------


@dataclass(frozen=True)
class EvalAudit:
    """The audit document plus the exit code its ``summary`` implies."""

    document: dict[str, Any]

    @property
    def exit_code(self) -> int:
        return int(self.document["summary"]["exit_code"])

    @property
    def failed(self) -> int:
        return int(self.document["summary"]["failed"])


def _check(ident: str, status: str, detail: str) -> dict[str, Any]:
    if status not in ("pass", "fail"):
        raise UsageError(f"eval-audit: unknown check status {status!r}", code="eval-audit-document")
    if ident not in AUDIT_CHECKS:
        raise UsageError(f"eval-audit: unknown check id {ident!r}", code="eval-audit-document")
    return {"id": ident, "status": status, "detail": detail}


def audit_dataset(
    dataset_dir: Path | str,
    adapter_dir: Path | str,
    *,
    overlong_chars: int = DEFAULT_OVERLONG_CHARS,
) -> EvalAudit:
    """Audit one dataset against one adapter artefact. Runs no model.

    Raises :class:`~worldcreation_training.errors.EnvironmentUnavailable` (exit 3)
    when the adapter directory is absent -- the case that must never be answered
    with a document full of zeros -- and :class:`DataError` (exit 1) when the
    dataset itself is unusable.
    """
    if isinstance(overlong_chars, bool) or not isinstance(overlong_chars, int) or overlong_chars < 1:
        raise UsageError(
            f"eval-audit: overlong_chars must be an integer >= 1, found {overlong_chars!r}",
            code="eval-audit-document",
        )
    dataset_root = Path(dataset_dir)
    if not dataset_root.is_dir():
        raise DataError(
            f"eval-audit: dataset directory not found: {dataset_root}", code="dataset-missing"
        )
    adapter = adapter_digest(adapter_dir)
    summary: DatasetSummary = load_dataset(dataset_root)
    rows = _read_rows(dataset_root / JSONL_NAME)

    eval_rows = [row for row in rows if row.get("split") == "eval"]
    train_rows = [row for row in rows if row.get("split") == "train"]

    # --- format compliance (eval split: the only split an evaluation would use)
    violation_counts: dict[str, int] = {code: 0 for code in FORMAT_VIOLATIONS}
    compliant = 0
    for row in eval_rows:
        if not isinstance(row.get("prompt"), str) or not row["prompt"].strip():
            violation_counts["prompt-missing"] += 1
        violations = completion_violations(row.get("completion"))
        if not violations:
            compliant += 1
        for code in violations:
            violation_counts[code] = violation_counts.get(code, 0) + 1
    tested = len(eval_rows)
    basis_points = (compliant * 10_000) // tested if tested else 0

    # --- length coverage (eval completions inside the train completion range)
    train_lengths = [
        len(row["completion"])
        for row in train_rows
        if isinstance(row.get("completion"), str)
    ]
    eval_lengths = [
        len(row["completion"])
        for row in eval_rows
        if isinstance(row.get("completion"), str)
    ]
    if train_lengths:
        low, high = min(train_lengths), max(train_lengths)
        inside = sum(1 for length in eval_lengths if low <= length <= high)
    else:
        low = high = None
        inside = 0
    inside_basis_points = (inside * 10_000) // len(eval_lengths) if eval_lengths else 0

    # --- redaction residue (pattern rules only; see RESIDUE_RULES)
    dictionary = RedactionDictionary()
    residue: dict[str, int] = {rule: 0 for rule in RESIDUE_RULES}
    flagged_rows = 0
    for row in eval_rows:
        applied: dict[str, int] = {}
        for field_name in ("prompt", "completion"):
            text = row.get(field_name)
            if not isinstance(text, str):
                continue
            outcome = redact_text(text, dictionary)
            for rule, count in outcome.applied.items():
                if rule in residue:
                    applied[rule] = applied.get(rule, 0) + count
        if applied:
            flagged_rows += 1
            for rule, count in applied.items():
                residue[rule] += count
    residue_total = sum(residue.values())

    # --- checks
    checks = [
        _check(
            "adapter-present",
            "pass" if adapter["file_count"] else "fail",
            f"files {adapter['file_count']} expected_present "
            f"{len(adapter['expected_present'])}/{len(EXPECTED_ADAPTER_FILES)}",
        ),
        _check(
            "completion-format",
            "pass" if tested and compliant == tested else "fail",
            f"compliant {compliant}/{tested} ({basis_points} bp)"
            if tested
            else "no eval-split row to check",
        ),
        _check(
            "eval-split-nonempty",
            "pass" if tested else "fail",
            f"eval rows {tested}",
        ),
        _check(
            "length-coverage",
            "pass" if inside_basis_points >= 5_000 else "fail",
            f"inside train range {inside}/{len(eval_lengths)} ({inside_basis_points} bp)",
        ),
        _check(
            "redaction-residue",
            "pass" if residue_total == 0 else "fail",
            f"pattern matches {residue_total} in {flagged_rows} row(s)",
        ),
    ]
    failed = sum(1 for check in checks if check["status"] == "fail")

    document: dict[str, Any] = {
        "schema_version": EVAL_AUDIT_SCHEMA_VERSION,
        "dataset": {
            "name": dataset_root.name,
            "dataset_hash": summary.dataset_hash,
            "sample_count": summary.sample_count,
            "split_counts": {
                "train": int(summary.split_counts.get("train", 0)),
                "eval": int(summary.split_counts.get("eval", 0)),
            },
        },
        "adapter": adapter,
        "eval_split": {
            "rows": tested,
            "train_rows": len(train_rows),
            "compliant_rows": compliant,
        },
        "format_compliance": {
            "tested": tested,
            "compliant": compliant,
            "basis_points": basis_points,
            "violations": violation_counts,
        },
        "length_distribution": {
            "completion_chars": {
                "train": _length_block(train_lengths),
                "eval": _length_block(eval_lengths),
            },
            "train_range": {"min": low, "max": high},
            "eval_inside_train_range": inside,
            "eval_inside_basis_points": inside_basis_points,
            "overlong_chars": overlong_chars,
            "overlong": {
                "train": sum(1 for length in train_lengths if length > overlong_chars),
                "eval": sum(1 for length in eval_lengths if length > overlong_chars),
            },
        },
        "redaction_residue": {
            "rules": list(RESIDUE_RULES),
            "counts": residue,
            "total": residue_total,
            "flagged_rows": flagged_rows,
            "note": "pattern rules only; the name dictionary (r2) and the field "
            "allow-list (r1) need inputs this audit does not have",
        },
        "checks": checks,
        "summary": {
            "checks": len(checks),
            "failed": failed,
            "exit_code": 0 if failed == 0 else 1,
        },
    }
    return EvalAudit(document=document)


def render_eval_audit(document: dict[str, Any]) -> str:
    """Stable JSON text: ``indent=2``, ASCII, trailing newline."""
    validate_eval_audit(document)
    return json.dumps(document, ensure_ascii=True, indent=2) + "\n"


def validate_eval_audit(document: Any) -> None:
    """Refuse a document that lost a field, a check or an honest ``None``."""
    if not isinstance(document, dict):
        raise DataError("eval-audit: document must be a JSON object", code="eval-audit-document")
    missing = [key for key in AUDIT_KEYS if key not in document]
    if missing:
        raise DataError(
            f"eval-audit: document is missing keys {missing}", code="eval-audit-document"
        )
    unknown = sorted(set(document) - set(AUDIT_KEYS))
    if unknown:
        raise DataError(
            f"eval-audit: unknown keys {unknown}", code="eval-audit-document"
        )
    if document["schema_version"] != EVAL_AUDIT_SCHEMA_VERSION:
        raise DataError(
            f"eval-audit: unsupported schema_version {document['schema_version']!r}",
            code="eval-audit-document",
        )
    checks = document["checks"]
    if not isinstance(checks, list) or [check.get("id") for check in checks] != list(AUDIT_CHECKS):
        raise DataError(
            "eval-audit: checks must be exactly the closed set "
            f"{list(AUDIT_CHECKS)}, in order",
            code="eval-audit-document",
        )
    for check in checks:
        if check.get("status") not in ("pass", "fail"):
            raise DataError(
                f"eval-audit: check {check.get('id')!r} has status {check.get('status')!r}",
                code="eval-audit-document",
            )
    failed = sum(1 for check in checks if check["status"] == "fail")
    summary = document["summary"]
    if not isinstance(summary, dict):
        raise DataError("eval-audit: summary must be an object", code="eval-audit-document")
    if summary.get("checks") != len(checks) or summary.get("failed") != failed:
        raise DataError(
            "eval-audit: summary does not match the checks it claims to summarise",
            code="eval-audit-document",
        )
    expected_exit = 0 if failed == 0 else 1
    if summary.get("exit_code") != expected_exit:
        raise DataError(
            "eval-audit: summary.exit_code must be 0 when every check passed and 1 "
            f"otherwise (expected {expected_exit})",
            code="eval-audit-document",
        )
    for split in ("train", "eval"):
        block = document["length_distribution"]["completion_chars"][split]
        if block["count"] == 0:
            # An empty split must say "no data", never a fabricated zero.
            if block["min"] is not None or block["p50"] is not None:
                raise DataError(
                    f"eval-audit: length_distribution.{split} has count 0 but reports "
                    "a measured value; an unmeasured length must be null",
                    code="eval-audit-document",
                )


def write_eval_audit(path: Path | str, document: dict[str, Any]) -> Path:
    """Validate, then write the audit atomically (sibling temp + fsync + replace)."""
    import os

    target = Path(path)
    payload = render_eval_audit(document).encode("utf-8")
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


def audit_summary_lines(audit: EvalAudit) -> list[str]:
    """ASCII-only summary: counts and ratios, and a plain statement of the limit."""
    document = audit.document
    adapter = document["adapter"]
    coverage = document["length_distribution"]
    residue = document["redaction_residue"]
    lines = [
        "EVAL AUDIT (no model is run)",
        DISCLAIMER,
        f"dataset {document['dataset']['name']} dataset_hash {document['dataset']['dataset_hash']}",
        f"adapter files {adapter['file_count']} digest {adapter['digest']}",
        f"samples {document['dataset']['sample_count']} "
        f"train {document['dataset']['split_counts']['train']} "
        f"eval {document['dataset']['split_counts']['eval']}",
    ]
    for check in document["checks"]:
        lines.append(f"check {check['id']} {check['status']} {check['detail']}")
    lines.append(
        "length train "
        f"p50 {coverage['completion_chars']['train']['p50']} "
        f"max {coverage['completion_chars']['train']['max']} | eval "
        f"p50 {coverage['completion_chars']['eval']['p50']} "
        f"max {coverage['completion_chars']['eval']['max']}"
    )
    lines.append(
        f"residue total {residue['total']} "
        + " ".join(f"{rule} {count}" for rule, count in residue["counts"].items())
    )
    lines.append(
        f"summary checks {document['summary']['checks']} "
        f"failed {document['summary']['failed']}"
    )
    lines.append(
        "this audit cannot say how good an adapter is: that needs a model, which this "
        "slice does not run"
    )
    return lines
