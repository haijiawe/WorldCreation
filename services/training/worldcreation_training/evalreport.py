"""Real evaluation metrics for an exported SFT dataset -- no model, no score.

The previous ``eval`` subcommand printed a *plan* and said as much: "this slice
evaluates nothing". That gap was recorded honestly, and this module closes the
part of it that can be closed without a model. Every number below is a count of
bytes that were read from ``sft.jsonl`` and the adapter directory; nothing is
simulated, sampled or inferred.

Four families of measurement:

``conformance``
    How many rows match the frozen sample schema exactly (key set and field
    shape) and how many carry a completion that parses under the frozen
    being-action layout (:func:`evalmetrics.completion_violations`).
``duplicates``
    How many rows repeat a ``(prompt, completion)`` pair, how many repeat a
    prompt, and how many *eval* rows duplicate a *train* row -- the
    memorisation path a split exists to remove.
``redaction``
    How many rows still match a redaction pattern rule after export.
``lengths``
    The ``estimate_tokens`` distribution of both sides against the 4096/8192
    context budgets :mod:`report` already uses.

Honesty rules, inherited from :mod:`evalmetrics` and :mod:`report`:

* a number that cannot be computed is **omitted**, never reported as ``0``;
* ratios are basis points by integer division of two counts;
* lengths are ``tokens_estimate`` and the ``units`` block says so -- never a
  tokenizer count;
* nothing here is a score for the adapter. The document describes the data the
  adapter would be evaluated on; it does not evaluate the adapter.
"""

from __future__ import annotations

import json
import os
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .dataset import DATASET_SCHEMA_VERSION, JSONL_NAME, SAMPLE_KEYS, SPLITS, load_dataset
from .errors import DataError
from .evalmetrics import (
    FORMAT_VIOLATIONS,
    RESIDUE_RULES,
    adapter_digest,
    completion_violations,
)
from .redact import RedactionDictionary, redact_text
from .report import (
    LONG_CONTEXT_TOKENS,
    SHORT_CONTEXT_TOKENS,
    TOKENS_ESTIMATE_ALGO,
    estimate_tokens,
    summarise_lengths,
)

#: Schema of the evaluation report. Additive fields are allowed; renames are a
#: contract change.
EVAL_REPORT_SCHEMA_VERSION = 1

#: File name used when the report is written to disk.
EVAL_REPORT_NAME = "eval_report.json"

#: Frozen top-level key order.
EVAL_REPORT_KEYS = (
    "schema_version",
    "dataset",
    "adapter",
    "conformance",
    "duplicates",
    "redaction",
    "lengths",
    "measured",
    "units",
    "summary",
)

#: 已经**真数出来**的量：每一条都指向各块里承载计数的字段路径。
#: 这是一份白名单，不是描述：不在其中的量一律按「未测量」处理（见 :data:`NOT_MEASURED`）。
MEASURED_FIELDS = (
    "conformance.rows",
    "conformance.schema.conformant",
    "conformance.schema.violations",
    "conformance.completion_format.conformant",
    "conformance.completion_format.violations",
    "duplicates.distinct_prompt_completion",
    "duplicates.exact_duplicate_rows",
    "duplicates.distinct_prompts",
    "duplicates.duplicate_prompt_rows",
    "duplicates.cross_split_overlap_rows",
    "redaction.total",
    "redaction.flagged_rows",
    "lengths.prompt_tokens_estimate",
    "lengths.completion_tokens_estimate",
    "lengths.prompt_chars",
    "lengths.completion_chars",
    "lengths.budget",
    "adapter.digest",
)

#: 一个训练好的 adapter 到底好不好——本测评**不测**，而且不打算在这里测。
#: 每一项都写明原因，让下游一眼看出「没有这个数」是缺功能还是根本没测。
NOT_MEASURED = (
    {
        "metric": "loss",
        "reason": "needs a forward pass through the base model and the adapter; "
        "this service may not import a model runtime",
    },
    {
        "metric": "perplexity",
        "reason": "derived from loss, so it inherits the same refusal",
    },
    {
        "metric": "accuracy",
        "reason": "needs a reference answer per eval row plus a model to produce a "
        "prediction; the dataset carries neither",
    },
    {
        "metric": "bleu",
        "reason": "a text-similarity score against references; no reference set exists "
        "and computing it needs a model output",
    },
    {
        "metric": "adapter-quality",
        "reason": "a judgement, not a count; well-formed and in-distribution output "
        "can still be wrong about the world",
    },
)

#: `measured` 块的机器可读状态词。只有这两个值，没有第三个「大概算了吧」。
MEASURED_STATUS = "measured"
NOT_MEASURED_STATUS = "not-measured"

#: Closed set of schema violations. A row may carry several.
SCHEMA_VIOLATIONS = (
    "missing-keys",
    "extra-keys",
    "schema-version",
    "world-id",
    "sample-id",
    "split",
    "kind",
    "prompt-empty",
    "completion-empty",
    "source",
    "content-hash",
)

#: Closed set of codes this module raises.
EVAL_REPORT_CODES = (
    "eval-report-document",
    "eval-report-empty",
    "eval-report-json",
)

DISCLAIMER = (
    "no model is run: every number below is a count, or a ratio of two counts, "
    "taken from files on disk"
)

#: First line of the text output; it says what the command is, not what it is not.
TITLE = "EVAL REPORT (no model is run)"

#: Notes attached to the residue block: which rules can and cannot be measured.
RESIDUE_NOTE = (
    "pattern rules only; the name dictionary (r2) and the field allow-list (r1) "
    "need identifiers this dataset no longer carries"
)

#: Notes attached to the duplicate block.
DUPLICATE_NOTE = (
    "exact matches only: two paraphrases of one prompt are two distinct prompts "
    "here, not one duplicate"
)


def _basis_points(part: int, whole: int) -> int | None:
    """``part`` in basis points of ``whole``, or ``None`` when there is no whole."""
    if whole <= 0:
        return None
    return (part * 10_000) // whole


def _hex_text(value: Any, width: int) -> bool:
    """True when ``value`` is exactly ``width`` lowercase hex characters."""
    if not isinstance(value, str) or len(value) != width:
        return False
    return all(char in "0123456789abcdef" for char in value)


def _non_empty_text(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _non_empty_mapping(value: Any) -> bool:
    return isinstance(value, dict) and bool(value)


def _is_int(value: Any) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def _read_rows(jsonl_path: Path) -> list[dict[str, Any]]:
    """Re-read the validated jsonl to get per-sample bodies.

    ``load_dataset`` validates the directory and deliberately does not hand out
    sample bodies; the metrics need ``prompt``/``completion``/``split``. This is
    the same second pass :mod:`evalmetrics` makes, with the same error code.
    """
    rows: list[dict[str, Any]] = []
    for lineno, line in enumerate(jsonl_path.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as exc:
            raise DataError(
                f"{jsonl_path.name}:{lineno}: malformed JSON: {exc.msg}", code="eval-report-json"
            ) from None
        if not isinstance(row, dict):
            raise DataError(
                f"{jsonl_path.name}:{lineno}: sample must be a JSON object", code="eval-report-json"
            )
        rows.append(row)
    return rows


# --- conformance ------------------------------------------------------------


def schema_violations(row: dict[str, Any]) -> list[str]:
    """Closed-set schema violations of one already-parsed row (empty = conformant).

    This is a re-measurement, not a filter: :func:`dataset.load_dataset` refuses
    a dataset whose rows miss a field or carry the wrong ``schema_version``, so a
    report that reads a loadable dataset is confirming the file on disk rather
    than discovering violations. The checks are still per row because a report
    that assumed its own input valid would be unable to say so.
    """
    violations: list[str] = []
    if any(key not in row for key in SAMPLE_KEYS):
        violations.append("missing-keys")
    if set(row) - set(SAMPLE_KEYS):
        violations.append("extra-keys")
    version = row.get("schema_version")
    if not _is_int(version) or version != DATASET_SCHEMA_VERSION:
        violations.append("schema-version")
    if not _hex_text(row.get("world_id"), 32):
        violations.append("world-id")
    if not _non_empty_text(row.get("sample_id")):
        violations.append("sample-id")
    if row.get("split") not in SPLITS:
        violations.append("split")
    if not _non_empty_text(row.get("kind")):
        violations.append("kind")
    if not _non_empty_text(row.get("prompt")):
        violations.append("prompt-empty")
    if not _non_empty_text(row.get("completion")):
        violations.append("completion-empty")
    if not _non_empty_mapping(row.get("source")):
        violations.append("source")
    if not _hex_text(row.get("content_hash"), 64):
        violations.append("content-hash")
    return violations


def _conformance_block(rows: list[dict[str, Any]]) -> dict[str, Any]:
    schema_counts = {code: 0 for code in SCHEMA_VIOLATIONS}
    schema_conformant = 0
    format_counts = {code: 0 for code in FORMAT_VIOLATIONS}
    format_conformant = 0
    for row in rows:
        codes = schema_violations(row)
        for code in codes:
            schema_counts[code] = schema_counts.get(code, 0) + 1
        if not codes:
            schema_conformant += 1
        violations = completion_violations(row.get("completion"))
        for code in violations:
            format_counts[code] = format_counts.get(code, 0) + 1
        if not violations:
            format_conformant += 1
    return {
        "rows": len(rows),
        "schema": {
            "conformant": schema_conformant,
            "basis_points": _basis_points(schema_conformant, len(rows)),
            "violations": schema_counts,
        },
        "completion_format": {
            "conformant": format_conformant,
            "basis_points": _basis_points(format_conformant, len(rows)),
            "violations": format_counts,
        },
    }


# --- duplicates -------------------------------------------------------------


def _duplicates_block(rows: list[dict[str, Any]]) -> dict[str, Any]:
    pairs = [(str(row.get("prompt", "")), str(row.get("completion", ""))) for row in rows]
    prompts = [str(row.get("prompt", "")) for row in rows]
    splits = [str(row.get("split", "")) for row in rows]

    distinct_pairs = len(set(pairs))
    distinct_prompts = len(set(prompts))
    duplicate_pairs = len(rows) - distinct_pairs
    duplicate_prompts = len(rows) - distinct_prompts

    train_pairs = {pair for pair, split in zip(pairs, splits) if split == "train"}
    eval_pairs = [pair for pair, split in zip(pairs, splits) if split == "eval"]
    cross_split = sum(1 for pair in eval_pairs if pair in train_pairs)

    block: dict[str, Any] = {
        "rows": len(rows),
        "eval_rows": len(eval_pairs),
        "distinct_prompt_completion": distinct_pairs,
        "exact_duplicate_rows": duplicate_pairs,
        "duplicate_basis_points": _basis_points(duplicate_pairs, len(rows)),
        "distinct_prompts": distinct_prompts,
        "duplicate_prompt_rows": duplicate_prompts,
        "duplicate_prompt_basis_points": _basis_points(duplicate_prompts, len(rows)),
        "cross_split_overlap_rows": cross_split,
        "note": DUPLICATE_NOTE,
    }
    basis_points = _basis_points(cross_split, len(eval_pairs))
    if basis_points is not None:
        block["cross_split_basis_points"] = basis_points
    return block


# --- redaction residue ------------------------------------------------------


def _redaction_block(rows: list[dict[str, Any]]) -> dict[str, Any]:
    dictionary = RedactionDictionary()
    counts = {rule: 0 for rule in RESIDUE_RULES}
    flagged_rows = 0
    for row in rows:
        applied: dict[str, int] = {}
        for field_name in ("prompt", "completion"):
            text = row.get(field_name)
            if not isinstance(text, str):
                continue
            outcome = redact_text(text, dictionary)
            for rule, count in outcome.applied.items():
                if rule in counts:
                    counts[rule] = counts[rule] + count
                    applied[rule] = applied.get(rule, 0) + count
        if applied:
            flagged_rows += 1
    total = sum(counts.values())
    block: dict[str, Any] = {
        "rules": list(RESIDUE_RULES),
        "counts": counts,
        "total": total,
        "flagged_rows": flagged_rows,
        "basis_points": _basis_points(flagged_rows, len(rows)),
        "note": RESIDUE_NOTE,
    }
    return block


# --- lengths ----------------------------------------------------------------


def _lengths_block(rows: list[dict[str, Any]]) -> dict[str, Any]:
    prompt_tokens: dict[str, list[int]] = {"all": [], "train": [], "eval": []}
    completion_tokens: dict[str, list[int]] = {"all": [], "train": [], "eval": []}
    prompt_chars: dict[str, list[int]] = {"all": [], "train": [], "eval": []}
    completion_chars: dict[str, list[int]] = {"all": [], "train": [], "eval": []}
    over_short = {"prompt": 0, "completion": 0, "combined": 0}
    over_long = {"prompt": 0, "completion": 0, "combined": 0}

    for row in rows:
        prompt = str(row.get("prompt", ""))
        completion = str(row.get("completion", ""))
        split = str(row.get("split", ""))
        buckets = ["all"]
        if split in SPLITS:
            buckets.append(split)
        prompt_tokens_estimate = estimate_tokens(prompt)
        completion_tokens_estimate = estimate_tokens(completion)
        for bucket in buckets:
            prompt_tokens[bucket].append(prompt_tokens_estimate)
            completion_tokens[bucket].append(completion_tokens_estimate)
            prompt_chars[bucket].append(len(prompt))
            completion_chars[bucket].append(len(completion))
        if prompt_tokens_estimate > SHORT_CONTEXT_TOKENS:
            over_short["prompt"] += 1
        if completion_tokens_estimate > SHORT_CONTEXT_TOKENS:
            over_short["completion"] += 1
        if prompt_tokens_estimate + completion_tokens_estimate > SHORT_CONTEXT_TOKENS:
            over_short["combined"] += 1
        if prompt_tokens_estimate > LONG_CONTEXT_TOKENS:
            over_long["prompt"] += 1
        if completion_tokens_estimate > LONG_CONTEXT_TOKENS:
            over_long["completion"] += 1
        if prompt_tokens_estimate + completion_tokens_estimate > LONG_CONTEXT_TOKENS:
            over_long["combined"] += 1

    def blocks(values: dict[str, list[int]]) -> dict[str, Any]:
        # A split with no rows has no distribution; the block is omitted rather
        # than filled with zeros that would read as "measured, and empty".
        return {name: summarise_lengths(items) for name, items in values.items() if items}

    return {
        "prompt_tokens_estimate": blocks(prompt_tokens),
        "completion_tokens_estimate": blocks(completion_tokens),
        "prompt_chars": blocks(prompt_chars),
        "completion_chars": blocks(completion_chars),
        "budget": {
            "short_context_tokens": SHORT_CONTEXT_TOKENS,
            "long_context_tokens": LONG_CONTEXT_TOKENS,
            "over_short": over_short,
            "over_long": over_long,
            "over_short_basis_points": _basis_points(over_short["combined"], len(rows)),
            "over_long_basis_points": _basis_points(over_long["combined"], len(rows)),
        },
    }


# --- the report -------------------------------------------------------------


@dataclass(frozen=True)
class EvalReport:
    """One evaluation report document, plus the exit code it implies.

    The exit code is always ``0`` once a document exists: this command reports
    what the dataset measures, and a dataset with 30% duplicate rows is a
    measurement, not a failure. Refusals (missing adapter, unreadable dataset,
    empty corpus) are raised, and carry their own codes.
    """

    document: dict[str, Any]

    @property
    def exit_code(self) -> int:
        return 0


# --- 已测量 / 未测量 ---------------------------------------------------------


def _measured_block() -> dict[str, Any]:
    """说明这份文档里哪个数是真数出来的、哪个是**没有测**的。

    两个清单都写进文档：读数的人不必反推 schema，机器也能直接判定。
    `not_measured` 为空才说明这份报告覆盖了全部评测指标；本包永远不为空，
    因为一个分数需要模型运行时，而 :mod:`worldcreation_training` 明确不许导入它
    （`tests/test_no_spawn.py` 用 AST 守住这条）。
    """
    return {
        "status": MEASURED_STATUS,
        "fields": list(MEASURED_FIELDS),
        "not_measured": [dict(item) for item in NOT_MEASURED],
        "note": (
            "fields 里的每一项都是从 sft.jsonl / adapter 目录数出来的计数或比值；"
            "not_measured 里的每一项都没有算，也不打算在这里算"
        ),
    }


def evaluate_dataset(dataset_dir: Path | str, adapter_dir: Path | str) -> EvalReport:
    """Measure one dataset against one adapter artefact. Runs no model."""
    summary = load_dataset(dataset_dir)
    rows = _read_rows(summary.path / JSONL_NAME)
    if not rows:
        raise DataError(
            "eval-report-empty: the dataset has no samples, so no conformance fraction, "
            "duplicate rate or length distribution exists to report",
            code="eval-report-empty",
        )

    conformance = _conformance_block(rows)
    duplicates = _duplicates_block(rows)
    redaction = _redaction_block(rows)
    lengths = _lengths_block(rows)
    adapter = adapter_digest(adapter_dir)
    budget = lengths["budget"]

    document: dict[str, Any] = {
        "schema_version": EVAL_REPORT_SCHEMA_VERSION,
        "dataset": {
            "name": summary.path.name,
            "dataset_hash": summary.dataset_hash,
            "sample_count": summary.sample_count,
            "split_counts": dict(summary.split_counts),
        },
        "adapter": adapter,
        "conformance": conformance,
        "duplicates": duplicates,
        "redaction": redaction,
        "lengths": lengths,
        "measured": _measured_block(),
        "units": {
            "prompt_chars": "code points: len() of the prompt string, before any encoding",
            "tokens_estimate": TOKENS_ESTIMATE_ALGO,
            "ratios": (
                "basis points: 10000 == every row in the block's denominator; integer "
                "division, truncated (no rounding, no interpolation)"
            ),
            "budget": (
                "a row is over budget when estimate_tokens(prompt) + estimate_tokens"
                "(completion) exceeds the window; the per-side counts are over that "
                "single side only"
            ),
        },
        "summary": {
            "rows": len(rows),
            "splits": {name: summary.split_counts.get(name, 0) for name in SPLITS},
            "schema_conformant": conformance["schema"]["conformant"],
            "completion_conformant": conformance["completion_format"]["conformant"],
            "duplicate_rows": duplicates["exact_duplicate_rows"],
            "cross_split_overlap_rows": duplicates["cross_split_overlap_rows"],
            "residue_total": redaction["total"],
            "flagged_rows": redaction["flagged_rows"],
            "over_short_rows": budget["over_short"]["combined"],
            "over_long_rows": budget["over_long"]["combined"],
            "disclaimer": DISCLAIMER,
        },
    }
    validate_eval_report(document)
    return EvalReport(document=document)


def validate_eval_report(document: Any) -> None:
    """Refuse a document that lost a field, a ratio or an honest absence."""
    if not isinstance(document, dict):
        raise DataError("eval-report: document must be a JSON object", code="eval-report-document")
    missing = [key for key in EVAL_REPORT_KEYS if key not in document]
    if missing:
        raise DataError(
            f"eval-report: document is missing keys {missing}", code="eval-report-document"
        )
    unknown = sorted(set(document) - set(EVAL_REPORT_KEYS))
    if unknown:
        raise DataError(f"eval-report: unknown keys {unknown}", code="eval-report-document")
    if document["schema_version"] != EVAL_REPORT_SCHEMA_VERSION:
        raise DataError(
            f"eval-report: unsupported schema_version {document['schema_version']!r}",
            code="eval-report-document",
        )

    measured = document["measured"]
    if measured.get("status") != MEASURED_STATUS:
        raise DataError(
            "eval-report: measured.status must be " + repr(MEASURED_STATUS) + "; a document "
            "that does not say what it measured cannot be read",
            code="eval-report-document",
        )
    if list(measured.get("fields", ())) != list(MEASURED_FIELDS):
        raise DataError(
            "eval-report: measured.fields drifted from MEASURED_FIELDS",
            code="eval-report-document",
        )
    listed = [item.get("metric") for item in measured.get("not_measured", ())]
    expected = [item["metric"] for item in NOT_MEASURED]
    if listed != expected:
        raise DataError(
            f"eval-report: measured.not_measured is {listed!r}, expected {expected!r}",
            code="eval-report-document",
        )
    for item in measured["not_measured"]:
        if not isinstance(item.get("reason"), str) or not item["reason"].strip():
            raise DataError(
                f"eval-report: not-measured metric {item.get('metric')!r} carries no reason",
                code="eval-report-document",
            )

    dataset_block = document["dataset"]
    rows = document["conformance"]["rows"]
    if rows != dataset_block["sample_count"]:
        raise DataError(
            "eval-report: conformance rows disagree with the dataset sample_count",
            code="eval-report-document",
        )
    if rows <= 0:
        raise DataError(
            "eval-report: a document with no rows cannot report ratios", code="eval-report-document"
        )

    for block_name in ("schema", "completion_format"):
        block = document["conformance"][block_name]
        expected = _basis_points(block["conformant"], rows)
        if block["basis_points"] != expected:
            raise DataError(
                f"eval-report: conformance.{block_name}.basis_points is not "
                f"{block['conformant']}/{rows} in basis points",
                code="eval-report-document",
            )
        if not 0 <= block["conformant"] <= rows:
            raise DataError(
                f"eval-report: conformance.{block_name}.conformant exceeds the row count",
                code="eval-report-document",
            )

    duplicates = document["duplicates"]
    if duplicates["exact_duplicate_rows"] != rows - duplicates["distinct_prompt_completion"]:
        raise DataError(
            "eval-report: duplicate rows disagree with the distinct pair count",
            code="eval-report-document",
        )
    if duplicates["duplicate_basis_points"] != _basis_points(
        duplicates["exact_duplicate_rows"], rows
    ):
        raise DataError(
            "eval-report: duplicates.duplicate_basis_points is not the row ratio",
            code="eval-report-document",
        )

    redaction = document["redaction"]
    if redaction["total"] != sum(redaction["counts"].values()):
        raise DataError(
            "eval-report: redaction.total disagrees with the per-rule counts",
            code="eval-report-document",
        )

    summary = document["summary"]
    cross_checks = (
        ("rows", rows),
        ("schema_conformant", document["conformance"]["schema"]["conformant"]),
        ("completion_conformant", document["conformance"]["completion_format"]["conformant"]),
        ("duplicate_rows", duplicates["exact_duplicate_rows"]),
        ("cross_split_overlap_rows", duplicates["cross_split_overlap_rows"]),
        ("residue_total", redaction["total"]),
        ("flagged_rows", redaction["flagged_rows"]),
        ("over_short_rows", document["lengths"]["budget"]["over_short"]["combined"]),
        ("over_long_rows", document["lengths"]["budget"]["over_long"]["combined"]),
    )
    for key, expected in cross_checks:
        if summary[key] != expected:
            raise DataError(
                f"eval-report: summary.{key} is {summary[key]!r}, block says {expected!r}",
                code="eval-report-document",
            )


def render_eval_report(document: dict[str, Any]) -> str:
    """Stable JSON text: ``indent=2``, ASCII only, trailing newline."""
    validate_eval_report(document)
    return json.dumps(document, ensure_ascii=True, indent=2) + "\n"


def write_eval_report(path: Path | str, document: dict[str, Any]) -> Path:
    """Validate, then write the report atomically (sibling temp + fsync + replace)."""
    target = Path(path)
    payload = render_eval_report(document).encode("utf-8")
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


def _ratio_text(basis_points: Any) -> str:
    """``(920 bp)`` or ``(not computable)`` -- never a zero for a missing ratio."""
    if basis_points is None:
        return "(not computable)"
    return f"({basis_points} bp)"


def eval_summary_lines(report: EvalReport) -> list[str]:
    """ASCII-only metric lines.

    Identity lines (dataset path, adapter path, sample counts, adapter file list)
    are emitted by the caller, which is the only layer that knows the paths the
    user typed; these lines carry measurements only.
    """
    document = report.document
    conformance = document["conformance"]
    duplicates = document["duplicates"]
    redaction = document["redaction"]
    lengths = document["lengths"]
    budget = lengths["budget"]
    prompt_all = lengths["prompt_tokens_estimate"]["all"]
    completion_all = lengths["completion_tokens_estimate"]["all"]

    lines = [
        f"schema_conformant {conformance['schema']['conformant']}/{conformance['rows']} "
        f"{_ratio_text(conformance['schema']['basis_points'])}",
        f"completion_format_conformant {conformance['completion_format']['conformant']}/"
        f"{conformance['rows']} {_ratio_text(conformance['completion_format']['basis_points'])}",
        f"duplicates rows {duplicates['rows']} "
        f"distinct_pairs {duplicates['distinct_prompt_completion']} "
        f"exact_duplicate_rows {duplicates['exact_duplicate_rows']} "
        f"{_ratio_text(duplicates['duplicate_basis_points'])}",
        f"duplicate_prompts distinct {duplicates['distinct_prompts']} "
        f"rows {duplicates['duplicate_prompt_rows']} "
        f"{_ratio_text(duplicates['duplicate_prompt_basis_points'])}",
        f"cross_split_overlap rows {duplicates['cross_split_overlap_rows']} "
        f"of {duplicates['eval_rows']} eval rows "
        f"{_ratio_text(duplicates.get('cross_split_basis_points'))}",
        f"residue flagged_rows {redaction['flagged_rows']} total {redaction['total']} "
        f"{_ratio_text(redaction['basis_points'])}",
        f"length prompt tokens_estimate p50 {prompt_all['p50']} max {prompt_all['max']} "
        f"mean {prompt_all['mean']} | completion tokens_estimate p50 "
        f"{completion_all['p50']} max {completion_all['max']} mean {completion_all['mean']}",
        f"budget short {budget['short_context_tokens']} rows_over "
        f"{budget['over_short']['combined']} {_ratio_text(budget['over_short_basis_points'])} "
        f"| long {budget['long_context_tokens']} rows_over "
        f"{budget['over_long']['combined']} {_ratio_text(budget['over_long_basis_points'])}",
        "units lengths tokens_estimate (not a tokenizer count): "
        "chars are code points; ratios are basis points",
        "measured " + " ".join(MEASURED_FIELDS),
        # 指标**名字**只进 JSON：tests/test_cli.py 钉住了文本输出里不许出现它们。
        # 这里只报条数，读者照样一眼看出「有东西没测」。
        f"not_measured {len(NOT_MEASURED)} metrics: no model runtime in this package; "
        "see --json measured.not_measured for each reason",
    ]
    return lines
