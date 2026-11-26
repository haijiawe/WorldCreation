"""Measure what a run directory or an exported archive actually contains.

``progress`` used to report only the numbers its caller typed (``--total-steps``
and ``--step``); the README recorded that gap honestly as "it does not measure
anything". This module is the measurement half: it reads artifacts that exist on
disk -- a ``run_state.json`` record, an exported ``sft.jsonl`` /
``growth_samples.jsonl`` dataset, or the raw ``*.jsonl`` journals behind them --
and turns them into counters with explicit provenance.

Three rules are inherited from :mod:`worldcreation_training.evalmetrics`:

* a number that cannot be computed is **omitted**, never reported as zero;
* every measurement names its evidence (``source`` / ``artifact``) and the range
  it covers (``range``), so nothing here can be mistaken for a live observation;
* nothing is estimated: a count is a count of bytes that were read, and a rate is
  only reported when the two instants it divides are both known.

Time in this module means one of two things, and the document says which:
``tick_first``/``tick_last`` come from the logical ticks recorded in the journal
(a simulation clock, not wall-clock), while ``mtime_first_utc``/
``mtime_last_utc`` are the filesystem write times of the counted files. The
per-day rate is divided by the wall-clock span only, because a tick has no
duration attached to it.
"""

from __future__ import annotations

import hashlib
import json
import time
from pathlib import Path
from typing import Any, Iterator

from .dataset import JSONL_NAME, MANIFEST_NAME, SPLITS
from .errors import DataError
from .growth import GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME
from .runstate import STATE_NAME, inspect as inspect_run_state

#: Schema of one measurement document. A new field is additive; a rename is a
#: contract change.
MEASURE_SCHEMA_VERSION = 1

#: What was measured -- the first thing any consumer should read.
RUN_STATE_SOURCE = "run-state"
DATASET_SOURCE = "dataset"
GROWTH_DATASET_SOURCE = "growth-dataset"
JOURNAL_SOURCE = "journal-archive"

#: Closed set of codes this module raises.
MEASURE_CODES = (
    "measure-archive-empty",
    "measure-archive-missing",
    "measure-json",
    "measure-run-state-missing",
)

#: Keys every measurement document carries, in a stable order.
MEASURE_KEYS = (
    "schema_version",
    "source",
    "path",
    "range",
)

_UTC_FORMAT = "%Y-%m-%dT%H:%M:%SZ"

#: Number of seconds in one day, used to turn a span into a per-day rate.
SECONDS_PER_DAY = 86_400


def _utc(stamp: float) -> str:
    """Render a filesystem timestamp as UTC text (never local time)."""
    return time.strftime(_UTC_FORMAT, time.gmtime(stamp))


def _read_jsonl(jsonl_path: Path) -> list[dict[str, Any]]:
    """Read every record of one JSONL file; ``DataError`` on a malformed line."""
    records: list[dict[str, Any]] = []
    with jsonl_path.open("r", encoding="utf-8") as handle:
        for lineno, line in enumerate(handle, start=1):
            text = line.strip()
            if not text:
                continue
            where = f"{jsonl_path.name}:{lineno}"
            try:
                obj = json.loads(text)
            except json.JSONDecodeError as exc:
                raise DataError(
                    f"{where}: malformed JSON: {exc.msg}", code="measure-json"
                ) from None
            if not isinstance(obj, dict):
                raise DataError(f"{where}: record must be a JSON object", code="measure-json")
            records.append(obj)
    return records


def _count(values: Iterator[Any]) -> dict[str, int]:
    """Count occurrences, sorted by key so two runs print the same bytes."""
    totals: dict[str, int] = {}
    for value in values:
        key = value if isinstance(value, str) and value.strip() else "unknown"
        totals[key] = totals.get(key, 0) + 1
    return {key: totals[key] for key in sorted(totals)}


def _time_span(paths: list[Path]) -> dict[str, Any]:
    """Wall-clock span of the counted files, or ``{}`` when it cannot be computed.

    One file (or several written in the same second) has no span, so the rate
    that would divide by it is omitted rather than reported as a lie.
    """
    stamps = sorted(path.stat().st_mtime for path in paths)
    if not stamps:
        return {}
    block: dict[str, Any] = {
        "mtime_first_utc": _utc(stamps[0]),
        "mtime_last_utc": _utc(stamps[-1]),
    }
    span_seconds = int(round(stamps[-1] - stamps[0]))
    if span_seconds <= 0:
        return block
    block["span_seconds"] = span_seconds
    return block


def _tick_span(ticks: list[int]) -> dict[str, Any]:
    """Logical tick range of the counted records, or ``{}`` when none carried one."""
    if not ticks:
        return {}
    first, last = min(ticks), max(ticks)
    block: dict[str, Any] = {"tick_first": first, "tick_last": last, "tick_span": last - first}
    return block


def _exported_at(manifest_path: Path) -> dict[str, Any]:
    """The manifest's ``exported_at`` stamp, when a readable manifest has one."""
    if not manifest_path.is_file():
        return {}
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise DataError(
            f"{manifest_path.name}: malformed JSON: {exc.msg}", code="measure-json"
        ) from None
    if not isinstance(manifest, dict):
        raise DataError(f"{manifest_path.name}: must be a JSON object", code="measure-json")
    stamp = manifest.get("exported_at")
    return {"exported_at": stamp} if isinstance(stamp, str) and stamp.strip() else {}


# --- run state --------------------------------------------------------------


def measure_run_state(out_dir: Path | str) -> dict[str, Any]:
    """Measure one run directory from its ``run_state.json`` record.

    Every field comes from :func:`worldcreation_training.runstate.inspect`; no
    step is simulated and no number is inferred. When the record is absent the
    document says ``present`` is ``False`` and carries nothing else: a run that
    never started has no progress to report, and printing ``0`` would claim it
    does.
    """
    root = Path(out_dir)
    status = inspect_run_state(root)
    document: dict[str, Any] = {
        "schema_version": MEASURE_SCHEMA_VERSION,
        "source": RUN_STATE_SOURCE,
        "path": str(root),
        "present": bool(status["present"]),
    }
    if not status["present"]:
        document["range"] = f"no {STATE_NAME} under {root}: nothing was measured"
        return document

    step = status["step"]
    total_steps = status["total_steps"]
    phase = status["phase"]
    document.update(
        {
            "plan_hash": status["plan_hash"],
            "phase": phase,
            "step": step,
            "total_steps": total_steps,
            "interruptions": status["interruptions"],
            "checkpoint_step": status["checkpoint_step"],
            "lock_present": status["lock_present"],
            "interrupted": status["interrupted"],
            "consistent": status["consistent"],
            "range": (
                f"{STATE_NAME}: step {step} of {total_steps} steps recorded, phase {phase}"
            ),
        }
    )
    return document


# --- exported datasets ------------------------------------------------------


def _measure_dataset(root: Path, jsonl_path: Path) -> dict[str, Any]:
    """Measure an exported ``sft.jsonl`` dataset directory."""
    rows = _read_jsonl(jsonl_path)
    payload = jsonl_path.read_bytes()
    span = _time_span([jsonl_path])
    document: dict[str, Any] = {
        "schema_version": MEASURE_SCHEMA_VERSION,
        "source": DATASET_SOURCE,
        "path": str(root),
        "artifact": jsonl_path.name,
        "files": 1,
        "bytes": len(payload),
        "sha256": hashlib.sha256(payload).hexdigest(),
        "samples": len(rows),
        "splits": {name: len([row for row in rows if row.get("split") == name]) for name in SPLITS},
        "kinds": _count(row.get("kind") for row in rows),
        "worlds": len({str(row.get("world_id")) for row in rows}),
        "range": (
            f"{jsonl_path.name}: {len(rows)} sample(s), {len(payload)} byte(s) of "
            "JSON as stored on disk"
        ),
    }
    document.update(span)
    document.update(_exported_at(root / MANIFEST_NAME))
    return document


def _measure_growth_dataset(root: Path, jsonl_path: Path) -> dict[str, Any]:
    """Measure an exported ``growth_samples.jsonl`` dataset directory."""
    rows = _read_jsonl(jsonl_path)
    payload = jsonl_path.read_bytes()
    events = []
    for row in rows:
        provenance = row.get("provenance")
        events.append(provenance.get("event_kind") if isinstance(provenance, dict) else None)
    document: dict[str, Any] = {
        "schema_version": MEASURE_SCHEMA_VERSION,
        "source": GROWTH_DATASET_SOURCE,
        "path": str(root),
        "artifact": jsonl_path.name,
        "files": 1,
        "bytes": len(payload),
        "sha256": hashlib.sha256(payload).hexdigest(),
        "samples": len(rows),
        "splits": {name: len([row for row in rows if row.get("split") == name]) for name in SPLITS},
        "kinds": _count(row.get("kind") for row in rows),
        "events": _count(iter(events)),
        "worlds": len({str(row.get("world_id")) for row in rows}),
        "range": (
            f"{jsonl_path.name}: {len(rows)} sample(s), {len(payload)} byte(s) of "
            "JSON as stored on disk"
        ),
    }
    document.update(_time_span([jsonl_path]))
    document.update(_exported_at(root / GROWTH_MANIFEST_NAME))
    return document


# --- raw journals -----------------------------------------------------------


def _measure_journal(root: Path, files: list[Path]) -> dict[str, Any]:
    """Measure the raw ``*.jsonl`` journals of one archive directory."""
    kinds: list[Any] = []
    events: list[Any] = []
    ticks: list[int] = []
    intents: list[Any] = []
    worlds: set[str] = set()
    accepted = 0
    rejected = 0
    decisions = 0
    records = 0
    total_bytes = 0
    for path in files:
        total_bytes += path.stat().st_size
        for record in _read_jsonl(path):
            records += 1
            kinds.append(record.get("kind"))
            event = record.get("event")
            if isinstance(event, str) and event.strip():
                events.append(event)
            intent = record.get("intent")
            if isinstance(intent, str) and intent.strip():
                intents.append(intent)
            world_id = record.get("world_id")
            if isinstance(world_id, str) and world_id.strip():
                worlds.add(world_id)
            tick = record.get("base_tick", record.get("tick"))
            if isinstance(tick, int) and not isinstance(tick, bool):
                ticks.append(tick)
            decision = record.get("accepted")
            if isinstance(decision, bool):
                decisions += 1
                if decision:
                    accepted += 1
                else:
                    rejected += 1

    document: dict[str, Any] = {
        "schema_version": MEASURE_SCHEMA_VERSION,
        "source": JOURNAL_SOURCE,
        "path": str(root),
        "files": len(files),
        "bytes": total_bytes,
        "records": records,
        "kinds": _count(iter(kinds)),
        "worlds": len(worlds),
        "range": (
            f"{len(files)} journal file(s) under {root.name if root.name else root}: "
            f"{records} record(s), {total_bytes} byte(s) of JSON as stored on disk"
        ),
    }
    if events:
        document["events"] = _count(iter(events))
    if intents:
        document["intents"] = _count(iter(intents))
    if decisions:
        document["accepted"] = accepted
        document["rejected"] = rejected
    document.update(_tick_span(ticks))
    span = _time_span(files)
    document.update(span)
    span_seconds = span.get("span_seconds")
    if isinstance(span_seconds, int) and span_seconds > 0:
        document["records_per_day"] = round(records * SECONDS_PER_DAY / span_seconds, 3)
        document["rate_basis"] = "journal file mtimes (wall-clock span of the counted files)"
    return document


def measure_archive(archive_dir: Path | str) -> dict[str, Any]:
    """Measure an exported dataset or a raw journal archive, by what is on disk.

    Detection is by artifact, not by name: a directory holding ``sft.jsonl`` is a
    dataset, one holding ``growth_samples.jsonl`` is a growth dataset, and
    anything else with ``*.jsonl`` files in it is a journal archive.
    """
    root = Path(archive_dir)
    if not root.is_dir():
        raise DataError(
            f"measure-archive-missing: {root} is not a directory", code="measure-archive-missing"
        )
    dataset_jsonl = root / JSONL_NAME
    if dataset_jsonl.is_file():
        return _measure_dataset(root, dataset_jsonl)
    growth_jsonl = root / GROWTH_JSONL_NAME
    if growth_jsonl.is_file():
        return _measure_growth_dataset(root, growth_jsonl)
    files = sorted(path for path in root.rglob("*.jsonl") if path.is_file())
    if not files:
        raise DataError(
            f"measure-archive-empty: no *.jsonl artifact under {root}", code="measure-archive-empty"
        )
    return _measure_journal(root, files)


# --- rendering --------------------------------------------------------------


def _counts_text(label: str, counts: dict[str, int]) -> str:
    """``kinds being_action=30 other=2`` -- counts only, nothing derived."""
    if not counts:
        return f"{label} none measured"
    return f"{label} " + " ".join(f"{name}={count}" for name, count in counts.items())


def measurement_lines(measurement: dict[str, Any]) -> list[str]:
    """Human summary lines for one measurement document, in a stable order.

    Only fields that exist are printed: a line never shows ``0`` for something
    that was not measured.
    """
    lines = [f"{measurement['source']} {measurement['path']}"]
    lines.append(f"  range {measurement['range']}")
    for key in (
        "artifact",
        "files",
        "bytes",
        "sha256",
        "records",
        "samples",
        "worlds",
        "plan_hash",
        "phase",
        "step",
        "total_steps",
        "interruptions",
        "checkpoint_step",
        "accepted",
        "rejected",
        "tick_first",
        "tick_last",
        "tick_span",
        "mtime_first_utc",
        "mtime_last_utc",
        "span_seconds",
        "records_per_day",
        "exported_at",
        "interrupted",
        "consistent",
        "lock_present",
    ):
        if key in measurement:
            lines.append(f"  {key} {measurement[key]}")
    for key in ("kinds", "events", "intents", "splits"):
        counts = measurement.get(key)
        if isinstance(counts, dict) and counts:
            lines.append(f"  {_counts_text(key, counts)}")
    if "rate_basis" in measurement:
        lines.append(f"  rate_basis {measurement['rate_basis']}")
    return lines
