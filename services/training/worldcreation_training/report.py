"""Dataset health report (contract 5.1.1). **Read-only statistics, no training.**

An exported dataset can be structurally valid and still be worthless to train on:
one world leaking into both splits, the same prompt repeated a thousand times,
completions that are empty or longer than any context window. ``report`` measures
those things and writes them down; it does not judge whether the samples are
*good*, and it never edits the dataset.

Read-only promise
-----------------

:func:`build_dataset_report` opens files for reading only. The CLI handler is the
only writer, and it writes one report file -- to ``--out`` when given, otherwise
to ``<dataset>/dataset_report.json`` in human mode, and to stdout in ``--json``
mode (contract 5.1.1). ``sft.jsonl`` and ``manifest.json`` are never rewritten.

Conventions frozen by the contract
----------------------------------

* ``p50``/``p95`` use **nearest-rank** (``index = ceil(p/100 * n) - 1``, clamped
  to ``[0, n-1]``), the same convention as ``tools/dev/model-probe``. For the
  sequence ``1..=100`` that gives ``p50 == 50`` and ``p95 == 95`` exactly -- an
  interpolating implementation would give ``50.5``/``95.05`` and is wrong here.
* ``mean`` values are rounded to 3 decimals; ``fractions`` values to 4.
* ``warnings[].code`` is a closed set (:data:`WARNING_CODES`); a new code needs a
  contract change, not a code change.
* ``warnings`` are sorted by ``code`` ascending, then ``count`` descending.
* Finding a problem is *not* a tool failure: the CLI still exits 0. Only
  unreadable data (missing dataset, missing/inconsistent manifest) exits 1.

Units
-----

No length in this report is a bare number. Every length appears in three units,
each named for what it actually measures:

* ``*_chars`` -- Unicode code points (``len(str)``). Fast, and what Python
  indexes; it is *not* what the file stores and *not* what the model consumes.
* ``*_bytes`` -- UTF-8 bytes on disk (``len(text.encode("utf-8"))``). This is the
  size that matters for storage, I/O and transfer.
* ``*_tokens_estimate`` -- a deterministic *estimate* from
  :func:`estimate_tokens`, computed from the documented formula in
  :data:`TOKENS_ESTIMATE_ALGO`. It is never a tokenizer count: this service is
  standard-library only and carries no vocabulary, so an exact count is out of
  reach here. It is therefore labelled ``estimate`` everywhere -- in the key
  name, in the ``units`` block, and in the warning text -- rather than passed off
  as a measurement.

The reported ceilings are token budgets (``docs/01`` P5: context <= 8k token), so
``prompt-too-long``/``completion-too-long`` and the ``over_4096_both``/
``over_8192_both`` counters compare **estimated tokens**. They used to compare
code points, which made a CJK prompt cost one unit per glyph and so never tripped
a limit it could not satisfy under a real tokenizer.
"""

from __future__ import annotations

import hashlib
import json
import math
import os
from pathlib import Path
from typing import Any, Sequence

from .dataset import JSONL_NAME, MANIFEST_NAME, load_dataset
from .errors import DataError

REPORT_SCHEMA_VERSION = 2
REPORT_NAME = "dataset_report.json"

#: A prompt or completion whose *estimated* token count exceeds this would not fit
#: ``Budget.max_seq_len``, so the trainer would have to truncate it. The ceiling
#: is a token budget, so it is compared against :func:`estimate_tokens`; comparing
#: it against code points was the bug this constant fixes.
LONG_CONTEXT_TOKENS = 8192
#: Threshold of the ``over_4096_both`` counter (a 4096-token context window).
SHORT_CONTEXT_TOKENS = 4096

#: How ``*_tokens_estimate`` is computed. Stated in the report itself so a reader
#: never has to guess, and so nobody mistakes it for a tokenizer count.
TOKENS_ESTIMATE_ALGO = (
    "estimate, not a tokenizer count: ceil(ascii_chars / 4) + non_ascii_codepoints; "
    "an exact count needs the model's vocabulary, which this service deliberately "
    "does not carry"
)

#: Closed set of warning codes (contract 5.1.1). Sorted on purpose: the report
#: emits warnings in this order, and a test pins the ordering rule.
WARNING_CODES = (
    "completion-too-long",
    "duplicate-prompts",
    "duplicate-samples",
    "empty-completion",
    "kind-imbalance",
    "prompt-too-long",
    "single-world",
    "split-leakage",
)

#: ``kind-imbalance`` fires only when at least two kinds exist and one of them
#: owns more than this share of the dataset. (A single-kind dataset is normal in
#: this slice -- ``being_action`` is the only kind the exporter emits -- so a
#: warning there would be pure noise.)
KIND_IMBALANCE_SHARE = 0.9


# --- pure helpers -----------------------------------------------------------


def percentile_nearest_rank(values: Sequence[float], percentile: float) -> float:
    """Nearest-rank percentile: no interpolation, index clamped to ``[0, n-1]``.

    ``rank = ceil(percentile/100 * n)`` with ``rank`` 1-based, so the returned
    value is always an element of ``values``. An empty sequence returns ``0``
    (the report then says ``0`` rather than inventing a ``None``).
    """
    if not 0 < float(percentile) <= 100:
        raise ValueError(f"percentile must be in (0, 100], found {percentile!r}")
    ordered = sorted(values)
    n = len(ordered)
    if n == 0:
        return 0
    rank = math.ceil(float(percentile) / 100.0 * n)
    index = min(max(rank - 1, 0), n - 1)
    return ordered[index]


def _mean(values: Sequence[float]) -> float:
    if not values:
        return 0.0
    return round(sum(values) / len(values), 3)


def summarise_lengths(values: Sequence[int]) -> dict[str, Any]:
    """The ``length.*`` block: ints for min/max/percentiles, a float mean.

    Unit-agnostic on purpose: the same block shape carries code points, UTF-8
    bytes and estimated tokens, and the caller names which one it is.
    """
    if not values:
        return {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0}
    return {
        "min": int(min(values)),
        "max": int(max(values)),
        "p50": int(percentile_nearest_rank(values, 50)),
        "p95": int(percentile_nearest_rank(values, 95)),
        "mean": _mean(values),
    }


def summarise_fractions(values: Sequence[float]) -> dict[str, Any]:
    """min/max/mean of a 0..1 fraction, rounded to 4 decimals."""
    if not values:
        return {"min": 0.0, "max": 0.0, "mean": 0.0}
    return {
        "min": round(float(min(values)), 4),
        "max": round(float(max(values)), 4),
        "mean": round(sum(values) / len(values), 4),
    }


def estimate_tokens(text: str) -> int:
    """A deterministic, documented *estimate* of a tokenizer's count.

    Formula (also published in the report's ``units`` block as
    :data:`TOKENS_ESTIMATE_ALGO`): ``ceil(ascii_chars / 4) + non_ascii_codepoints``
    for a non-empty string, ``0`` for the empty string.

    Why this shape: on English text BPE vocabularies average roughly four
    characters per token, while scripts without an ASCII alphabet (CJK above all)
    are usually split close to one token per character. The estimate therefore
    errs towards *over*-counting non-ASCII text, which is the safe direction for a
    "will this fit the context window" check.

    Why not a real count: that needs the model's merge table or vocabulary -- a
    runtime dependency, or a model file this service does not have. The function
    is deliberately not named ``count_tokens`` and its callers label the result
    ``tokens_estimate``: an estimate presented as a measurement is worse than no
    number at all.

    The formula is pure and total: same string, same number, on every platform, in
    every process, with no clock, environment or filesystem input.
    """
    if not text:
        return 0
    # ``encode("ascii", "ignore")`` drops every non-ASCII code point, so its length
    # is the ASCII count and ``len(text) - ascii_chars`` the rest.
    ascii_chars = len(text.encode("ascii", "ignore"))
    non_ascii = len(text) - ascii_chars
    return (ascii_chars + 3) // 4 + non_ascii


def utf8_length(text: str) -> int:
    """Bytes the text occupies in the UTF-8 file the dataset is written as."""
    return len(text.encode("utf-8"))


def completion_fraction(prompt_units: int, completion_units: int) -> float:
    """Share of the sample's measured units that belong to the completion.

    Adjudication (contract 5.1.1 leaves ``fractions.completion_chars`` undefined):
    ``completion / (prompt + completion)``, ``0.0`` when the sample is empty. It
    answers "how much of this sample is the thing we train on?" in a
    length-independent way, which is what a fraction is for. The formula is
    unit-agnostic: callers pass code points, bytes or estimated tokens as long as
    both arguments are in the same unit.
    """
    total = prompt_units + completion_units
    if total <= 0:
        return 0.0
    return completion_units / total


# --- reading ----------------------------------------------------------------


def _read_samples(jsonl_path: Path) -> list[dict[str, Any]]:
    """Re-read the (already validated) jsonl to get at the fields we measure.

    :func:`~worldcreation_training.dataset.load_dataset` validates and
    cross-checks the directory but deliberately does not hand out per-sample
    bodies; the report needs ``prompt``/``completion``/``world_id``/``kind``. The
    second parse is cheap next to the validation pass and keeps the dataset
    module's surface unchanged.
    """
    samples: list[dict[str, Any]] = []
    text = jsonl_path.read_text(encoding="utf-8")
    for lineno, line in enumerate(text.splitlines(), start=1):
        if not line.strip():
            continue
        try:
            sample = json.loads(line)
        except json.JSONDecodeError as exc:
            raise DataError(
                f"{JSONL_NAME}:{lineno}: malformed JSON: {exc.msg}", code="dataset-json"
            ) from None
        samples.append(sample)
    return samples


# --- report -----------------------------------------------------------------


def build_dataset_report(dataset_dir: Path | str) -> dict[str, Any]:
    """Compute the frozen report structure for one dataset directory.

    Pure read: nothing under ``dataset_dir`` is created or modified. Raises
    :class:`DataError` (exit 1) when the dataset or its manifest is unusable.
    """
    path = Path(dataset_dir)
    # Validates sft.jsonl and, when present, cross-checks the manifest.
    summary = load_dataset(path)

    manifest_path = path / MANIFEST_NAME
    if not manifest_path.is_file():
        raise DataError(
            f"manifest-missing: {manifest_path} does not exist; a report needs the "
            "manifest to state where the dataset came from",
            code="manifest-missing",
        )
    manifest_hash = hashlib.sha256(manifest_path.read_bytes()).hexdigest()
    samples = _read_samples(path / JSONL_NAME)

    prompt_chars: list[int] = []
    prompt_bytes: list[int] = []
    prompt_tokens: list[int] = []
    completion_chars: list[int] = []
    completion_bytes: list[int] = []
    completion_tokens: list[int] = []
    char_fractions: list[float] = []
    token_fractions: list[float] = []
    over_4096_both = 0
    over_8192_both = 0
    prompts: list[str] = []
    prompt_completions: list[tuple[str, str]] = []
    empty_completions = 0
    worlds_by_split: dict[str, set[str]] = {"train": set(), "eval": set()}
    kind_counts: dict[str, int] = {}

    for sample in samples:
        prompt = str(sample["prompt"])
        completion = str(sample["completion"])
        # Three units per side, each measured once and never converted into
        # something it is not: code points are what Python indexes, bytes are what
        # the file stores, and the token count is an estimate (see
        # ``estimate_tokens``) -- never a tokenizer count.
        prompt_chars.append(len(prompt))
        prompt_bytes.append(utf8_length(prompt))
        prompt_tokens.append(estimate_tokens(prompt))
        completion_chars.append(len(completion))
        completion_bytes.append(utf8_length(completion))
        completion_tokens.append(estimate_tokens(completion))

        char_fractions.append(completion_fraction(len(prompt), len(completion)))
        token_fractions.append(
            completion_fraction(estimate_tokens(prompt), estimate_tokens(completion))
        )
        if prompt_tokens[-1] > SHORT_CONTEXT_TOKENS and completion_tokens[-1] > SHORT_CONTEXT_TOKENS:
            over_4096_both += 1
        if prompt_tokens[-1] > LONG_CONTEXT_TOKENS and completion_tokens[-1] > LONG_CONTEXT_TOKENS:
            over_8192_both += 1
        if not completion.strip():
            empty_completions += 1
        prompts.append(prompt)
        prompt_completions.append((prompt, completion))
        worlds_by_split.setdefault(str(sample.get("split", "train")), set()).add(
            str(sample["world_id"])
        )
        kind = str(sample.get("kind", ""))
        kind_counts[kind] = kind_counts.get(kind, 0) + 1

    trained_worlds = worlds_by_split.get("train", set())
    evaluated_worlds = worlds_by_split.get("eval", set())
    leaked_worlds = sorted(trained_worlds & evaluated_worlds)

    unique_prompts = sorted(set(prompts))
    prompt_totals: dict[str, int] = {}
    for prompt in prompts:
        prompt_totals[prompt] = prompt_totals.get(prompt, 0) + 1
    #: Samples whose prompt appears more than once (contract 5.3 item 4: one
    #: prompt exported three times yields ``exact_prompt_count == 3``).
    exact_prompt_count = sum(count for count in prompt_totals.values() if count > 1)

    pair_totals: dict[tuple[str, str], int] = {}
    for pair in prompt_completions:
        pair_totals[pair] = pair_totals.get(pair, 0) + 1
    exact_prompt_completion_count = sum(count for count in pair_totals.values() if count > 1)

    source_worlds = sorted(trained_worlds | evaluated_worlds)
    content_hashes = sorted(summary.content_hashes)

    warnings: list[dict[str, Any]] = []
    if leaked_worlds:
        warnings.append(
            {
                "code": "split-leakage",
                "detail": (
                    f"{len(leaked_worlds)} world(s) have samples in both train and eval: "
                    + ", ".join(leaked_worlds[:5])
                    + (" ..." if len(leaked_worlds) > 5 else "")
                ),
                "count": len(leaked_worlds),
            }
        )
    if exact_prompt_count > 1:
        duplicates = sum(1 for count in prompt_totals.values() if count > 1)
        warnings.append(
            {
                "code": "duplicate-prompts",
                "detail": (
                    f"{exact_prompt_count} samples share {duplicates} prompt(s); "
                    "these rows teach one continuation repeatedly"
                ),
                "count": exact_prompt_count,
            }
        )
    if exact_prompt_completion_count > 1:
        duplicate_pairs = sum(1 for count in pair_totals.values() if count > 1)
        warnings.append(
            {
                "code": "duplicate-samples",
                "detail": (
                    f"{exact_prompt_completion_count} samples repeat "
                    f"{duplicate_pairs} exact (prompt, completion) pair(s)"
                ),
                "count": exact_prompt_completion_count,
            }
        )
    if empty_completions:
        warnings.append(
            {
                "code": "empty-completion",
                "detail": f"{empty_completions} sample(s) have a blank completion",
                "count": empty_completions,
            }
        )
    too_long_completions = sum(1 for value in completion_tokens if value > LONG_CONTEXT_TOKENS)
    if too_long_completions:
        warnings.append(
            {
                "code": "completion-too-long",
                "detail": (
                    f"{too_long_completions} completion(s) exceed {LONG_CONTEXT_TOKENS} "
                    "estimated tokens and would be truncated (an estimate, not a "
                    "tokenizer count; see units.tokens_estimate)"
                ),
                "count": too_long_completions,
            }
        )
    too_long_prompts = sum(1 for value in prompt_tokens if value > LONG_CONTEXT_TOKENS)
    if too_long_prompts:
        warnings.append(
            {
                "code": "prompt-too-long",
                "detail": (
                    f"{too_long_prompts} prompt(s) exceed {LONG_CONTEXT_TOKENS} estimated "
                    "tokens and would be truncated (an estimate, not a tokenizer count; "
                    "see units.tokens_estimate)"
                ),
                "count": too_long_prompts,
            }
        )
    if len(source_worlds) < 2:
        warnings.append(
            {
                "code": "single-world",
                "detail": (
                    f"the dataset covers {len(source_worlds)} world(s); a model trained on "
                    "one world learns that world, not the simulation"
                ),
                "count": len(source_worlds),
            }
        )
    if len(kind_counts) >= 2 and samples:
        majority_kind, majority_count = max(kind_counts.items(), key=lambda item: item[1])
        if majority_count / len(samples) > KIND_IMBALANCE_SHARE:
            minority = len(samples) - majority_count
            warnings.append(
                {
                    "code": "kind-imbalance",
                    "detail": (
                        f"{majority_kind!r} owns {majority_count}/{len(samples)} samples "
                        f"(> {KIND_IMBALANCE_SHARE:.0%}); other kinds total {minority}"
                    ),
                    "count": minority,
                }
            )

    warnings.sort(key=lambda warning: (warning["code"], -warning["count"]))

    return {
        "schema_version": REPORT_SCHEMA_VERSION,
        "dataset_hash": summary.dataset_hash,
        "manifest_hash": manifest_hash,
        "sample_count": summary.sample_count,
        "split_counts": {
            "train": summary.split_counts.get("train", 0),
            "eval": summary.split_counts.get("eval", 0),
        },
        "kind_counts": {kind: kind_counts[kind] for kind in sorted(kind_counts)},
        "source": {
            "world_count": len(source_worlds),
            "content_hashes": content_hashes,
            "content_hash_count": len(content_hashes),
        },
        "length": {
            "prompt_chars": summarise_lengths(prompt_chars),
            "prompt_bytes": summarise_lengths(prompt_bytes),
            "prompt_tokens_estimate": summarise_lengths(prompt_tokens),
            "completion_chars": summarise_lengths(completion_chars),
            "completion_bytes": summarise_lengths(completion_bytes),
            "completion_tokens_estimate": summarise_lengths(completion_tokens),
        },
        "fractions": {
            "completion_chars": summarise_fractions(char_fractions),
            "completion_tokens_estimate": summarise_fractions(token_fractions),
            "over_4096_both": over_4096_both,
            "over_8192_both": over_8192_both,
        },
        "duplicates": {
            "exact_prompt_count": exact_prompt_count,
            "exact_prompt_completion_count": exact_prompt_completion_count,
            "distinct_prompt_count": len(unique_prompts),
        },
        "leakage": {
            "worlds_in_both_splits": leaked_worlds,
            "clean": not leaked_worlds,
        },
        "warnings": warnings,
        # Last on purpose: the keys above keep their v1 order and meaning, so a
        # reader that only knows v1 still finds everything it expects, and the new
        # block is what tells it (and everyone else) what the numbers mean.
        "units": {
            "chars": (
                "Unicode code points (len(str)): what Python indexes, not what the "
                "file stores and not what the model consumes"
            ),
            "bytes": (
                "UTF-8 bytes on disk (len(text.encode('utf-8'))); a CJK glyph costs "
                "3 bytes and 1 code point"
            ),
            "tokens_estimate": TOKENS_ESTIMATE_ALGO,
            "counters": (
                f"prompt-too-long, completion-too-long, over_4096_both and "
                f"over_8192_both count estimated tokens against {LONG_CONTEXT_TOKENS} "
                f"and {SHORT_CONTEXT_TOKENS}; they never count characters"
            ),
        },
    }


def render_report(report: dict[str, Any]) -> str:
    """Stable JSON text: ``indent=2``, ASCII, trailing newline.

    ``sort_keys`` is deliberately **not** used: the key order is the frozen
    contract order, and two runs on the same dataset must be byte-identical.
    """
    return json.dumps(report, ensure_ascii=True, indent=2) + "\n"


def write_dataset_report(path: Path | str, report: dict[str, Any]) -> Path:
    """Write the report atomically (temp file -> fsync -> ``os.replace``)."""
    target = Path(path)
    target.parent.mkdir(parents=True, exist_ok=True)
    payload = render_report(report).encode("utf-8")
    tmp = target.with_name(target.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(payload)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, target)
    return target


def report_summary_lines(report: dict[str, Any]) -> list[str]:
    """Human-readable summary (ASCII only: the Windows console here is GBK)."""
    length = report["length"]
    prompt = length["prompt_chars"]
    completion = length["completion_chars"]
    lines = [
        f"REPORT OK samples {report['sample_count']} "
        f"train {report['split_counts']['train']} eval {report['split_counts']['eval']}",
        f"dataset_hash {report['dataset_hash']}",
        f"manifest_hash {report['manifest_hash']}",
        f"worlds {report['source']['world_count']} "
        f"content_hashes {report['source']['content_hash_count']}",
        f"prompt_chars min {prompt['min']} p50 {prompt['p50']} p95 {prompt['p95']} "
        f"max {prompt['max']} mean {prompt['mean']}",
        f"completion_chars min {completion['min']} p50 {completion['p50']} "
        f"p95 {completion['p95']} max {completion['max']} mean {completion['mean']}",
    ]
    # Every length in every unit it is reported in, so the summary cannot be read
    # as if "prompt_chars" were the same thing as "what the model sees".
    for side in ("prompt", "completion"):
        for key in ("bytes", "tokens_estimate"):
            block = length[f"{side}_{key}"]
            lines.append(
                f"{side}_{key} min {block['min']} p50 {block['p50']} "
                f"p95 {block['p95']} max {block['max']} mean {block['mean']}"
            )
    lines.extend(
        [
            f"duplicates exact_prompt {report['duplicates']['exact_prompt_count']} "
            f"exact_pair {report['duplicates']['exact_prompt_completion_count']} "
            f"distinct_prompts {report['duplicates']['distinct_prompt_count']}",
            f"leakage clean {report['leakage']['clean']} "
            f"worlds_in_both_splits {len(report['leakage']['worlds_in_both_splits'])}",
            "units chars codepoints bytes utf8 tokens_estimate estimate; "
            "the too-long warnings count estimated tokens",
            f"warnings {len(report['warnings'])}",
        ]
    )
    for warning in report["warnings"]:
        lines.append(f"warning {warning['code']} count {warning['count']} :: {warning['detail']}")
    return lines