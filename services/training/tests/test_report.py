"""Tests for the dataset health report (contract 5.1.1 / proofs 1-5).

The report is where "the dataset parses" turns into "the dataset is worth
training on". These tests pin the two things that would silently rot: the
*conventions* (nearest-rank percentiles, rounded means, closed warning set) and
the *promise* (read-only, deterministic, findings do not fail the command).
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

import pytest

from worldcreation_training.cli import main
from worldcreation_training.dataset import MANIFEST_NAME
from worldcreation_training.errors import DataError
from worldcreation_training.report import (
    KIND_IMBALANCE_SHARE,
    LONG_CONTEXT_TOKENS,
    REPORT_NAME,
    REPORT_SCHEMA_VERSION,
    SHORT_CONTEXT_TOKENS,
    TOKENS_ESTIMATE_ALGO,
    WARNING_CODES,
    build_dataset_report,
    completion_fraction,
    estimate_tokens,
    percentile_nearest_rank,
    render_report,
    summarise_fractions,
    summarise_lengths,
    utf8_length,
    write_dataset_report,
)
from conftest import make_sample, world_id_for


def run_cli(*argv: str) -> int:
    return main(list(argv))


def snapshot(directory: Path) -> dict[str, tuple[str, int, int]]:
    """Every file: sha256, size, mtime_ns. The read-only proof compares these."""
    out = {}
    for path in sorted(directory.rglob("*")):
        if path.is_file():
            data = path.read_bytes()
            stat = path.stat()
            out[path.relative_to(directory).as_posix()] = (
                hashlib.sha256(data).hexdigest(),
                stat.st_size,
                stat.st_mtime_ns,
            )
    return out


#: The frozen report key order (contract 5.1.1). Renaming or reordering is a
#: contract change, so this list is asserted verbatim.
REPORT_KEYS = [
    "schema_version",
    "dataset_hash",
    "manifest_hash",
    "sample_count",
    "split_counts",
    "kind_counts",
    "source",
    "length",
    "fractions",
    "duplicates",
    "leakage",
    "warnings",
    "units",
]


# --- percentiles (proof 5) --------------------------------------------------


def test_p50_and_p95_on_1_to_100_are_50_and_95():
    """Nearest-rank, not interpolation: interpolation would give 50.5 / 95.05."""
    values = list(range(1, 101))
    assert percentile_nearest_rank(values, 50) == 50
    assert percentile_nearest_rank(values, 95) == 95
    assert percentile_nearest_rank(values, 100) == 100
    assert percentile_nearest_rank(values, 1) == 1


def test_nearest_rank_returns_an_observed_value():
    values = [1, 2, 3, 4]
    # Interpolated percentiles would be 2.5 and 3.85; nearest rank stays on data.
    assert percentile_nearest_rank(values, 50) == 2
    assert percentile_nearest_rank(values, 95) == 4
    for percentile in range(1, 101):
        assert percentile_nearest_rank(values, percentile) in values


def test_nearest_rank_handles_empty_and_single_and_is_order_independent():
    assert percentile_nearest_rank([], 50) == 0
    assert percentile_nearest_rank([7], 95) == 7
    assert percentile_nearest_rank([3, 1, 2], 50) == 2


def test_percentile_out_of_range_is_a_programming_error():
    with pytest.raises(ValueError):
        percentile_nearest_rank([1, 2, 3], 0)
    with pytest.raises(ValueError):
        percentile_nearest_rank([1, 2, 3], 101)


def test_summarise_lengths_rounds_mean_to_three_decimals():
    block = summarise_lengths([1, 2, 2])
    assert block == {"min": 1, "max": 2, "p50": 2, "p95": 2, "mean": 1.667}


def test_summarise_lengths_of_nothing_is_all_zero():
    assert summarise_lengths([]) == {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0}


def test_summarise_fractions_rounds_to_four_decimals():
    block = summarise_fractions([1 / 3, 2 / 3])
    assert block["min"] == 0.3333
    assert block["max"] == 0.6667
    assert block["mean"] == 0.5


def test_completion_fraction_is_share_of_total_and_zero_for_empty():
    assert completion_fraction(100, 100) == pytest.approx(0.5)
    assert completion_fraction(0, 0) == 0.0
    assert completion_fraction(0, 10) == 1.0


# --- shape ------------------------------------------------------------------


def test_report_keys_are_exactly_the_frozen_list_in_order(dataset_factory):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(3)])
    report = build_dataset_report(dataset)
    assert list(report) == REPORT_KEYS
    assert report["schema_version"] == REPORT_SCHEMA_VERSION
    assert list(report["split_counts"]) == ["train", "eval"]
    assert list(report["source"]) == ["world_count", "content_hashes", "content_hash_count"]
    assert list(report["length"]) == [
        "prompt_chars",
        "prompt_bytes",
        "prompt_tokens_estimate",
        "completion_chars",
        "completion_bytes",
        "completion_tokens_estimate",
    ]
    assert list(report["length"]["prompt_chars"]) == ["min", "max", "p50", "p95", "mean"]
    assert list(report["fractions"]) == [
        "completion_chars",
        "completion_tokens_estimate",
        "over_4096_both",
        "over_8192_both",
    ]
    assert list(report["fractions"]["completion_chars"]) == ["min", "max", "mean"]
    assert list(report["units"]) == ["chars", "bytes", "tokens_estimate", "counters"]
    assert list(report["duplicates"]) == [
        "exact_prompt_count",
        "exact_prompt_completion_count",
        "distinct_prompt_count",
    ]
    assert list(report["leakage"]) == ["worlds_in_both_splits", "clean"]
    for warning in report["warnings"]:
        assert list(warning) == ["code", "detail", "count"]


def test_warning_codes_are_the_closed_contract_set():
    assert WARNING_CODES == (
        "completion-too-long",
        "duplicate-prompts",
        "duplicate-samples",
        "empty-completion",
        "kind-imbalance",
        "prompt-too-long",
        "single-world",
        "split-leakage",
    )
    assert list(WARNING_CODES) == sorted(WARNING_CODES)


def test_report_counts_and_hashes_agree_with_the_dataset(dataset_factory):
    samples = [
        make_sample(world_id_for(0), n, split="train" if n % 2 else "eval") for n in range(6)
    ]
    dataset = dataset_factory(samples)
    report = build_dataset_report(dataset)
    assert report["sample_count"] == 6
    assert report["split_counts"] == {"train": 3, "eval": 3}
    assert report["dataset_hash"] == hashlib.sha256((dataset / "sft.jsonl").read_bytes()).hexdigest()
    assert report["manifest_hash"] == hashlib.sha256(
        (dataset / MANIFEST_NAME).read_bytes()
    ).hexdigest()
    assert report["source"]["world_count"] == 1
    assert report["kind_counts"] == {"being_action": 6}


def test_kind_counts_are_sorted_and_source_counts_distinct_content_hashes(dataset_factory):
    samples = [
        make_sample(world_id_for(0), 0, kind="being_action", content_hash="a" * 64),
        make_sample(world_id_for(1), 1, kind="world_event", content_hash="b" * 64),
        make_sample(world_id_for(2), 2, kind="being_action", content_hash="a" * 64),
    ]
    report = build_dataset_report(dataset_factory(samples))
    assert list(report["kind_counts"]) == ["being_action", "world_event"]
    assert report["source"]["content_hashes"] == ["a" * 64, "b" * 64]
    assert report["source"]["content_hash_count"] == 2


# --- read-only (proof 1) ----------------------------------------------------


def test_build_report_does_not_touch_the_dataset(dataset_factory):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(5)])
    before = snapshot(dataset)
    report = build_dataset_report(dataset)
    assert report["sample_count"] == 5
    assert snapshot(dataset) == before


def test_report_json_mode_writes_nothing_at_all(dataset_factory, capsys):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(5)])
    before = snapshot(dataset)
    assert run_cli("report", "--dataset", str(dataset), "--json") == 0
    printed = capsys.readouterr().out
    assert snapshot(dataset) == before
    assert json.loads(printed)["sample_count"] == 5


def test_report_default_writes_only_the_report_file(dataset_factory, capsys):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(5)])
    before = snapshot(dataset)
    assert run_cli("report", "--dataset", str(dataset)) == 0
    after = snapshot(dataset)
    assert set(after) - set(before) == {REPORT_NAME}
    for name, fingerprint in before.items():
        assert after[name] == fingerprint
    written = json.loads((dataset / REPORT_NAME).read_text(encoding="utf-8"))
    assert written["sample_count"] == 5
    assert "wrote" in capsys.readouterr().out


def test_report_out_overrides_the_destination(dataset_factory, tmp_path, capsys):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(3)])
    target = tmp_path / "elsewhere" / "custom_report.json"
    assert run_cli("report", "--dataset", str(dataset), "--out", str(target)) == 0
    assert target.is_file()
    assert not (dataset / REPORT_NAME).exists()
    assert json.loads(target.read_text(encoding="utf-8"))["sample_count"] == 3


def test_report_out_directory_gets_the_standard_filename(dataset_factory, tmp_path):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(3)])
    out_dir = tmp_path / "reports"
    out_dir.mkdir()
    assert run_cli("report", "--dataset", str(dataset), "--out", str(out_dir)) == 0
    assert (out_dir / REPORT_NAME).is_file()


def test_write_dataset_report_is_atomic_and_leaves_no_temp_file(tmp_path):
    report = {"schema_version": 1}
    target = write_dataset_report(tmp_path / "r.json", report)
    assert target.is_file()
    assert [path.name for path in tmp_path.iterdir()] == ["r.json"]
    assert render_report(report) == target.read_text(encoding="utf-8")


# --- determinism (proof 2) --------------------------------------------------


def test_two_reports_and_two_renders_are_byte_identical(dataset_factory):
    dataset = dataset_factory(
        [
            make_sample(world_id_for(0), n, prompt=f"p{n}", completion=f"c{n}") for n in range(7)
        ]
    )
    first = build_dataset_report(dataset)
    second = build_dataset_report(dataset)
    assert first == second
    assert render_report(first).encode("utf-8") == render_report(second).encode("utf-8")


def test_two_cli_runs_print_identical_bytes(dataset_factory, capsys):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(4)])
    assert run_cli("report", "--dataset", str(dataset), "--json") == 0
    first = capsys.readouterr().out
    assert run_cli("report", "--dataset", str(dataset), "--json") == 0
    second = capsys.readouterr().out
    assert first == second


# --- leakage (proof 3) ------------------------------------------------------


def test_world_in_both_splits_is_reported_and_still_exits_zero(dataset_factory, capsys):
    shared = world_id_for(0)
    other = world_id_for(1)
    dataset = dataset_factory(
        [
            make_sample(shared, 0, split="train"),
            make_sample(shared, 1, split="eval"),
            make_sample(other, 2, split="train"),
        ]
    )
    report = build_dataset_report(dataset)
    assert report["leakage"]["clean"] is False
    assert report["leakage"]["worlds_in_both_splits"] == [shared]
    codes = [warning["code"] for warning in report["warnings"]]
    assert "split-leakage" in codes
    warning = next(w for w in report["warnings"] if w["code"] == "split-leakage")
    assert warning["count"] == 1
    assert shared in warning["detail"]
    # Finding a problem is a finding, not a failure.
    assert run_cli("report", "--dataset", str(dataset), "--json") == 0
    assert "split-leakage" in capsys.readouterr().out


def test_clean_dataset_reports_clean_leakage(dataset_factory):
    dataset = dataset_factory(
        [
            make_sample(world_id_for(0), 0, split="train"),
            make_sample(world_id_for(1), 1, split="eval"),
        ]
    )
    report = build_dataset_report(dataset)
    assert report["leakage"] == {"worlds_in_both_splits": [], "clean": True}


# --- duplicates (proof 4) ---------------------------------------------------


def test_prompt_exported_three_times_counts_three_samples(dataset_factory):
    world = world_id_for(0)
    dataset = dataset_factory(
        [make_sample(world, n, prompt="same prompt", completion="same answer") for n in range(3)]
    )
    report = build_dataset_report(dataset)
    assert report["duplicates"]["exact_prompt_count"] == 3
    assert report["duplicates"]["exact_prompt_completion_count"] == 3
    assert report["duplicates"]["distinct_prompt_count"] == 1
    codes = [warning["code"] for warning in report["warnings"]]
    assert "duplicate-prompts" in codes
    assert "duplicate-samples" in codes
    by_code = {warning["code"]: warning for warning in report["warnings"]}
    assert by_code["duplicate-prompts"]["count"] == 3


def test_same_prompt_with_different_answers_is_not_a_duplicate_sample(dataset_factory):
    world = world_id_for(0)
    dataset = dataset_factory(
        [
            make_sample(world, 0, prompt="same", completion="a"),
            make_sample(world, 1, prompt="same", completion="b"),
        ]
    )
    report = build_dataset_report(dataset)
    assert report["duplicates"]["exact_prompt_count"] == 2
    assert report["duplicates"]["exact_prompt_completion_count"] == 0
    codes = [warning["code"] for warning in report["warnings"]]
    assert "duplicate-prompts" in codes
    assert "duplicate-samples" not in codes


def test_unique_prompts_do_not_warn_about_duplicates(dataset_factory):
    dataset = dataset_factory(
        [make_sample(world_id_for(0), n, prompt=f"prompt {n}") for n in range(5)]
    )
    report = build_dataset_report(dataset)
    assert report["duplicates"] == {
        "exact_prompt_count": 0,
        "exact_prompt_completion_count": 0,
        "distinct_prompt_count": 5,
    }
    codes = [warning["code"] for warning in report["warnings"]]
    assert "duplicate-prompts" not in codes


# --- length warnings --------------------------------------------------------


def test_empty_completion_warns(dataset_factory):
    dataset = dataset_factory(
        [
            make_sample(world_id_for(0), 0, completion=""),
            make_sample(world_id_for(0), 1, completion="   "),
            make_sample(world_id_for(0), 2, completion="real"),
        ]
    )
    report = build_dataset_report(dataset)
    warning = next(w for w in report["warnings"] if w["code"] == "empty-completion")
    assert warning["count"] == 2


def test_over_long_prompt_and_completion_warn_at_the_context_ceiling(dataset_factory):
    """The ceiling is a token budget, so it is compared in estimated tokens.

    ``4 * n`` ASCII characters estimate to exactly ``n`` tokens, which is how this
    test pins the boundary: at the limit must not warn, one token over must.
    """
    at_limit = "p" * (4 * LONG_CONTEXT_TOKENS)
    over_limit = "p" * (4 * LONG_CONTEXT_TOKENS + 4)
    dataset = dataset_factory(
        [
            make_sample(world_id_for(0), 0, prompt=at_limit),
            make_sample(world_id_for(0), 1, prompt=over_limit),
            make_sample(world_id_for(0), 2, completion=over_limit),
        ]
    )
    report = build_dataset_report(dataset)
    assert report["length"]["prompt_tokens_estimate"]["max"] == LONG_CONTEXT_TOKENS + 1
    # The same string is four times as long in code points: the two units really
    # are different numbers, and the character count would have called it fine for
    # a context window it cannot fit.
    assert report["length"]["prompt_chars"]["max"] == 4 * LONG_CONTEXT_TOKENS + 4
    by_code = {warning["code"]: warning for warning in report["warnings"]}
    assert by_code["prompt-too-long"]["count"] == 1  # exactly-at-limit does not warn
    assert by_code["completion-too-long"]["count"] == 1


def test_a_cjk_prompt_is_counted_in_tokens_not_glyphs(dataset_factory):
    """8192 CJK glyphs are 8192 code points, 24576 bytes and 8192 estimated tokens."""
    prompt = "\u6c49" * LONG_CONTEXT_TOKENS
    dataset = dataset_factory([make_sample(world_id_for(0), 0, prompt=prompt, completion="ok")])
    report = build_dataset_report(dataset)
    assert report["length"]["prompt_chars"]["max"] == LONG_CONTEXT_TOKENS
    assert report["length"]["prompt_bytes"]["max"] == 3 * LONG_CONTEXT_TOKENS
    assert report["length"]["prompt_tokens_estimate"]["max"] == LONG_CONTEXT_TOKENS
    assert "prompt-too-long" not in [w["code"] for w in report["warnings"]]

    over = "\u6c49" * (LONG_CONTEXT_TOKENS + 1)
    dataset = dataset_factory([make_sample(world_id_for(0), 0, prompt=over, completion="ok")])
    report = build_dataset_report(dataset)
    by_code = {warning["code"]: warning for warning in report["warnings"]}
    assert by_code["prompt-too-long"]["count"] == 1


def test_estimate_tokens_is_ascii_quarters_plus_one_per_non_ascii_glyph():
    assert estimate_tokens("") == 0
    assert estimate_tokens("abcd") == 1
    assert estimate_tokens("abcde") == 2  # ceil(5 / 4), never a floor
    assert estimate_tokens("a" * 8000) == 2000
    assert estimate_tokens("\u6c49") == 1
    assert estimate_tokens("\u6c49" * 10) == 10
    assert estimate_tokens("ab\u6c49") == 1 + 1
    # Deterministic: the same text always estimates the same, no state involved.
    assert estimate_tokens("\u6c49ab") == estimate_tokens("\u6c49ab")


def test_utf8_length_is_the_encoded_byte_count():
    assert utf8_length("") == 0
    assert utf8_length("abc") == 3
    assert utf8_length("\u6c49") == 3
    assert utf8_length("\u6c49a") == 4
    for text in ("", "abc", "\u6c49\u5b57", "mixed \u00e9\u00e8"):
        assert utf8_length(text) == len(text.encode("utf-8"))


def test_the_report_reports_both_units_and_says_the_token_count_is_an_estimate(dataset_factory):
    prompt = "\u6c49\u5b57 ok"
    dataset = dataset_factory(
        [make_sample(world_id_for(0), 0, prompt=prompt, completion="done")]
    )
    report = build_dataset_report(dataset)
    length = report["length"]
    assert length["prompt_chars"]["min"] == len(prompt)
    assert length["prompt_bytes"]["min"] == len(prompt.encode("utf-8"))
    assert length["prompt_tokens_estimate"]["min"] == estimate_tokens(prompt)
    # chars < bytes < tokens for this string, so the three cannot be confused for
    # one another by an accidental shared value.
    assert length["prompt_chars"]["min"] < length["prompt_bytes"]["min"]
    assert length["prompt_tokens_estimate"]["min"] < length["prompt_chars"]["min"]

    units = report["units"]
    assert units["tokens_estimate"] == TOKENS_ESTIMATE_ALGO
    assert "estimate" in units["tokens_estimate"]
    assert "not a tokenizer count" in units["tokens_estimate"]
    assert "never count characters" in units["counters"]
    assert "code point" in units["chars"]
    assert "UTF-8 bytes" in units["bytes"]
    # The service prints ASCII only (the Windows console is GBK); the report body
    # is JSON-escaped, so the unit prose must be ASCII by construction.
    assert all(value.isascii() for value in units.values())


def test_the_too_long_detail_says_estimate_not_measurement(dataset_factory):
    dataset = dataset_factory(
        [make_sample(world_id_for(0), 0, prompt="p" * (4 * (LONG_CONTEXT_TOKENS + 1)))]
    )
    report = build_dataset_report(dataset)
    detail = next(w["detail"] for w in report["warnings"] if w["code"] == "prompt-too-long")
    assert "estimated tokens" in detail
    assert "not a tokenizer count" in detail


def test_over_both_counters_require_both_sides_to_be_long(dataset_factory):
    # 4 ASCII characters per estimated token: ``long`` is SHORT+100 tokens.
    long = "p" * (4 * (SHORT_CONTEXT_TOKENS + 100))
    samples = [
        # both sides long -> counts towards over_4096_both
        make_sample(world_id_for(0), 0, prompt=long, completion=long),
        # only the prompt is long -> does not count
        make_sample(world_id_for(0), 1, prompt=long, completion="short"),
        # only the completion is long -> does not count
        make_sample(world_id_for(0), 2, prompt="short", completion=long),
        make_sample(world_id_for(0), 3, prompt="short", completion="short"),
    ]
    report = build_dataset_report(dataset_factory(samples))
    assert report["fractions"]["over_4096_both"] == 1
    assert report["fractions"]["over_8192_both"] == 0


# --- structural warnings ----------------------------------------------------


def test_single_world_warns(dataset_factory):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(4)])
    report = build_dataset_report(dataset)
    warning = next(w for w in report["warnings"] if w["code"] == "single-world")
    assert warning["count"] == 1


def test_two_worlds_do_not_warn_about_single_world(dataset_factory):
    dataset = dataset_factory(
        [make_sample(world_id_for(0), 0), make_sample(world_id_for(1), 1)]
    )
    report = build_dataset_report(dataset)
    codes = [warning["code"] for warning in report["warnings"]]
    assert "single-world" not in codes


def test_kind_imbalance_warns_when_one_kind_dominates(dataset_factory):
    samples = [make_sample(world_id_for(0), n) for n in range(10)]
    samples.append(
        make_sample(world_id_for(0), 10, kind="world_event", sample_id="other-1")
    )
    report = build_dataset_report(dataset_factory(samples))
    warning = next(w for w in report["warnings"] if w["code"] == "kind-imbalance")
    assert warning["count"] == 1  # the minority samples
    assert "being_action" in warning["detail"]
    assert KIND_IMBALANCE_SHARE == 0.9


def test_single_kind_dataset_does_not_warn_about_imbalance(dataset_factory):
    dataset = dataset_factory([make_sample(world_id_for(0), n) for n in range(11)])
    report = build_dataset_report(dataset)
    codes = [warning["code"] for warning in report["warnings"]]
    assert "kind-imbalance" not in codes


def test_warnings_are_sorted_by_code_then_count_descending(dataset_factory):
    samples = [
        make_sample(world_id_for(0), n, completion="") for n in range(3)
    ]
    samples += [
        make_sample(world_id_for(0), 100 + n, prompt="dup", completion="x") for n in range(2)
    ]
    samples.append(
        make_sample(world_id_for(0), 200, completion="c" * (4 * (LONG_CONTEXT_TOKENS + 1)))
    )
    report = build_dataset_report(dataset_factory(samples))
    codes = [warning["code"] for warning in report["warnings"]]
    assert codes == sorted(codes)
    assert set(codes) <= set(WARNING_CODES)
    for warning in report["warnings"]:
        assert isinstance(warning["count"], int) and warning["count"] > 0
        assert warning["detail"]


# --- data errors (exit 1) ---------------------------------------------------


def test_missing_manifest_is_a_data_error(dataset_factory):
    dataset = dataset_factory([make_sample(world_id_for(0), 0)], manifest=False)
    with pytest.raises(DataError) as excinfo:
        build_dataset_report(dataset)
    assert excinfo.value.code == "manifest-missing"
    assert excinfo.value.exit_code == 1


def test_missing_dataset_is_a_data_error(tmp_path):
    with pytest.raises(DataError) as excinfo:
        build_dataset_report(tmp_path / "nope")
    assert excinfo.value.code == "dataset-missing"
    assert excinfo.value.exit_code == 1


def test_manifest_disagreeing_with_jsonl_is_a_data_error(dataset_factory):
    dataset = dataset_factory(
        [make_sample(world_id_for(0), 0)], extra_manifest={"sample_count": 99}
    )
    with pytest.raises(DataError) as excinfo:
        build_dataset_report(dataset)
    assert excinfo.value.code == "manifest-count-mismatch"


def test_cli_reports_data_errors_on_stderr_with_exit_one(dataset_factory, capsys):
    dataset = dataset_factory([make_sample(world_id_for(0), 0)], manifest=False)
    assert run_cli("report", "--dataset", str(dataset), "--json") == 1
    captured = capsys.readouterr()
    assert "ERROR manifest-missing" in captured.err
    assert captured.out == ""


# --- human mode -------------------------------------------------------------


def test_human_summary_mentions_the_findings(dataset_factory, capsys):
    world = world_id_for(0)
    dataset = dataset_factory(
        [make_sample(world, n, prompt="same", completion="same") for n in range(3)]
    )
    assert run_cli("report", "--dataset", str(dataset)) == 0
    out = capsys.readouterr().out
    assert "REPORT OK" in out
    assert "warning duplicate-prompts" in out
    assert "leakage clean True" in out