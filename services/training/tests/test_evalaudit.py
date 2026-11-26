"""The honest eval: count what a file can prove, and refuse to answer the rest.

The rule these tests defend: a metric that no model was run for must never be
printed as a number. A missing adapter is exit 3, not a document full of zeros,
and the words ``loss``/``perplexity``/``accuracy``/``bleu`` do not appear anywhere
in the output because nothing here computes them.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from conftest import make_sample
from worldcreation_training.cli import main
from worldcreation_training.errors import DataError, EnvironmentUnavailable
from worldcreation_training.evalmetrics import (
    AUDIT_CHECKS,
    AUDIT_KEYS,
    DISCLAIMER,
    EVAL_AUDIT_NAME,
    EVAL_AUDIT_SCHEMA_VERSION,
    EVAL_CODES,
    EXPECTED_ADAPTER_FILES,
    FORMAT_VIOLATIONS,
    RESIDUE_RULES,
    adapter_digest,
    audit_dataset,
    audit_summary_lines,
    completion_violations,
    render_eval_audit,
    validate_eval_audit,
    write_eval_audit,
)

PLAN_HASH = "a" * 64
BEING_ID = "0123456789abcdef0123456789abcdef"
WORLD_ID = "f" * 32


def run_cli(*argv: str) -> int:
    return main(list(argv))


def _completion(intent_code: int, counter: int) -> str:
    """One completion in the exact frozen layout ``render_completion`` emits."""
    from conftest import ENTITY_KIND_BEING, payload_hex  # noqa: PLC0415 - fixture module

    return json.dumps(
        {
            "schema_version": 1,
            "being_id": BEING_ID,
            "intent": {0: "idle", 1: "forage", 2: "rest", 3: "move", 4: "socialize"}[intent_code],
            "intent_code": intent_code,
            "payload_hex": payload_hex(
                counter=counter,
                intent_code=intent_code,
                kind=ENTITY_KIND_BEING,
                schema=1,
            ),
        },
        separators=(",", ":"),
    )


def adapter_dir(root: Path, *, files: tuple[str, ...] = EXPECTED_ADAPTER_FILES) -> Path:
    root.mkdir(parents=True, exist_ok=True)
    for name in files:
        (root / name).write_bytes(b"placeholder-bytes")
    return root


def good_dataset(factory, *, eval_count: int = 5, train_count: int = 20):
    samples = [
        make_sample(WORLD_ID, index, split="train", prompt=f"p{index}",
                    completion=_completion(1, index + 1))
        for index in range(train_count)
    ] + [
        make_sample(WORLD_ID, 100 + index, split="eval", prompt=f"e{index}",
                    completion=_completion(1, 100 + index))
        for index in range(eval_count)
    ]
    return factory(samples, name="good")


# --- the honesty core ------------------------------------------------------


def test_a_missing_adapter_is_exit_3_not_a_zero(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    with pytest.raises(EnvironmentUnavailable) as excinfo:
        audit_dataset(dataset, tmp_path / "no-adapter")
    assert excinfo.value.code == "adapter-missing"
    assert excinfo.value.exit_code == 3
    assert "not a zero" in excinfo.value.message


def test_a_missing_adapter_writes_no_audit_file(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    target = tmp_path / "audit.json"
    assert run_cli("eval-audit", "--dataset", str(dataset),
                   "--adapter", str(tmp_path / "no-adapter"), "--out", str(target)) == 3
    assert target.exists() is False


def test_a_missing_dataset_is_exit_1(tmp_path):
    adapter = adapter_dir(tmp_path / "adapter")
    with pytest.raises(DataError) as excinfo:
        audit_dataset(tmp_path / "no-dataset", adapter)
    assert excinfo.value.code == "dataset-missing"
    assert excinfo.value.exit_code == 1


def test_the_output_never_mentions_a_metric_it_cannot_compute(dataset_factory, tmp_path):
    """The words a real evaluation would use must be absent, because nothing ran."""
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    text = render_eval_audit(audit.document) + "\n".join(audit_summary_lines(audit))
    lowered = text.lower()
    for forbidden in ("loss", "perplexity", "accuracy", "bleu", "rouge", "f1", "score="):
        assert forbidden not in lowered, forbidden


def test_the_audit_states_that_no_model_was_run(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    lines = audit_summary_lines(audit)

    assert lines[0] == "EVAL AUDIT (no model is run)"
    assert lines[1] == DISCLAIMER
    assert "cannot say how good an adapter is" in lines[-1]
    assert "no model is run" in DISCLAIMER


def test_the_existing_eval_says_that_no_model_is_run(dataset_factory, tmp_path, capsys):
    dataset = good_dataset(dataset_factory)
    adapter = adapter_dir(tmp_path / "adapter")
    assert run_cli("eval", "--dataset", str(dataset), "--adapter", str(adapter)) == 0
    out = capsys.readouterr().out
    assert "EVAL REPORT (no model is run)" in out
    lowered = out.lower()
    for forbidden in ("loss", "perplexity", "accuracy", "bleu"):
        assert forbidden not in lowered


def test_eval_still_exits_3_when_the_adapter_is_missing(dataset_factory, tmp_path, capsys):
    dataset = good_dataset(dataset_factory)
    assert run_cli("eval", "--dataset", str(dataset),
                   "--adapter", str(tmp_path / "no-adapter")) == 1
    assert "adapter-missing" in capsys.readouterr().err


# --- format compliance -----------------------------------------------------


def test_a_valid_completion_has_no_violation():
    assert completion_violations(_completion(1, 1)) == []


@pytest.mark.parametrize(
    "completion, expected",
    [
        ("", "completion-empty"),
        ("   ", "completion-empty"),
        (None, "completion-empty"),
        ("not json", "completion-json"),
        ("[1, 2]", "completion-json"),
    ],
)
def test_a_broken_completion_is_classified(completion, expected):
    assert completion_violations(completion) == [expected]


def test_a_completion_with_extra_keys_is_a_violation():
    body = json.loads(_completion(1, 1))
    body["extra"] = 1
    assert "completion-keys" in completion_violations(json.dumps(body))


def test_a_completion_with_a_bad_being_id_is_a_violation():
    body = json.loads(_completion(1, 1))
    body["being_id"] = "not-hex"
    assert "being-id-shape" in completion_violations(json.dumps(body))


def test_a_completion_with_a_bad_payload_is_a_violation():
    body = json.loads(_completion(1, 1))
    body["payload_hex"] = "zz" * 18
    assert "payload-hex" in completion_violations(json.dumps(body))


def test_a_completion_whose_intent_does_not_match_its_code_is_a_violation():
    body = json.loads(_completion(1, 1))
    body["intent"] = "move"
    assert "intent-code" in completion_violations(json.dumps(body))


def test_a_dataset_of_valid_completions_passes_format_compliance(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    compliance = audit.document["format_compliance"]

    assert compliance["tested"] == 5
    assert compliance["compliant"] == 5
    assert compliance["basis_points"] == 10_000
    assert audit.document["checks"][1] == {
        "id": "completion-format",
        "status": "pass",
        "detail": "compliant 5/5 (10000 bp)",
    }


def test_a_broken_eval_completion_fails_the_check(dataset_factory, tmp_path):
    samples = [
        make_sample(WORLD_ID, index, split="train", prompt="p", completion=_completion(1, 1))
        for index in range(10)
    ] + [
        make_sample(WORLD_ID, 100, split="eval", prompt="e", completion="not json"),
        make_sample(WORLD_ID, 101, split="eval", prompt="e", completion=_completion(1, 2)),
    ]
    dataset = dataset_factory(samples, name="broken")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))

    assert audit.document["format_compliance"]["compliant"] == 1
    assert audit.document["format_compliance"]["basis_points"] == 5_000
    assert audit.document["format_compliance"]["violations"]["completion-json"] == 1
    assert audit.exit_code == 1
    assert audit.failed == 1


def test_a_missing_prompt_counts_as_a_prompt_violation(dataset_factory, tmp_path):
    samples = (
        [make_sample(WORLD_ID, index, split="train", prompt="", completion=_completion(1, 1))
         for index in range(10)]
        + [make_sample(WORLD_ID, 100, split="eval", prompt="", completion=_completion(1, 1))]
    )
    dataset = dataset_factory(samples, name="no-prompt")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    assert audit.document["format_compliance"]["violations"]["prompt-missing"] == 1


# --- length coverage -------------------------------------------------------


def test_eval_completions_outside_the_train_range_fail_coverage(dataset_factory, tmp_path):
    samples = [
        make_sample(WORLD_ID, index, split="train", prompt="p",
                    completion=_completion(1, index + 1))
        for index in range(10)
    ] + [
        make_sample(WORLD_ID, 100, split="eval", prompt="e", completion="x" * 5),
        make_sample(WORLD_ID, 101, split="eval", prompt="e", completion="x" * 6),
    ]
    dataset = dataset_factory(samples, name="short-eval")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    coverage = audit.document["length_distribution"]

    assert coverage["eval_inside_basis_points"] == 0
    check = next(c for c in audit.document["checks"] if c["id"] == "length-coverage")
    assert check["status"] == "fail"
    assert coverage["train_range"]["min"] > 0


def test_length_percentiles_are_exact_elements_not_interpolations(dataset_factory, tmp_path):
    samples = [
        make_sample(WORLD_ID, index, split="train", prompt="p", completion="x" * length)
        for index, length in enumerate((20, 40))
    ] + [
        make_sample(WORLD_ID, 100 + index, split="eval", prompt="e", completion="x" * length)
        for index, length in enumerate((10, 20, 30, 40))
    ]
    dataset = dataset_factory(samples, name="lengths")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    block = audit.document["length_distribution"]["completion_chars"]["eval"]

    assert block["count"] == 4
    assert block["min"] == 10 and block["max"] == 40
    # p50 by nearest rank is the 2nd of 4 values, an element of the data -- an
    # interpolating percentile would report 25, which no sample has.
    assert block["p50"] == 20
    assert block["p90"] == 40
    assert block["mean"] == 25.0


def test_an_empty_split_reports_null_lengths_never_zero(dataset_factory, tmp_path):
    samples = [
        make_sample(WORLD_ID, index, split="train", prompt="p", completion=_completion(1, 1))
        for index in range(10)
    ]
    dataset = dataset_factory(samples, name="no-eval")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    block = audit.document["length_distribution"]["completion_chars"]["eval"]

    assert block["count"] == 0
    assert block["min"] is None
    assert block["p50"] is None
    assert block["mean"] is None
    # ... and the audit says so by failing, not by reporting a perfect score.
    assert audit.document["format_compliance"]["basis_points"] == 0
    check = next(c for c in audit.document["checks"] if c["id"] == "eval-split-nonempty")
    assert check["status"] == "fail"


def test_a_document_with_a_fabricated_zero_length_is_refused(dataset_factory, tmp_path):
    samples = [
        make_sample(WORLD_ID, index, split="train", prompt="p", completion=_completion(1, 1))
        for index in range(10)
    ]
    dataset = dataset_factory(samples, name="no-eval")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    document = json.loads(json.dumps(audit.document))
    document["length_distribution"]["completion_chars"]["eval"]["min"] = 0

    with pytest.raises(DataError) as excinfo:
        validate_eval_audit(document)
    assert excinfo.value.code == "eval-audit-document"
    assert "must be null" in excinfo.value.message


def test_overlong_completions_are_counted(dataset_factory, tmp_path):
    samples = (
        [make_sample(WORLD_ID, index, split="train", prompt="p", completion="x" * 50)
         for index in range(10)]
        + [make_sample(WORLD_ID, 100, split="eval", prompt="e", completion="x" * 50)]
    )
    dataset = dataset_factory(samples, name="overlong")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"), overlong_chars=10)
    assert audit.document["length_distribution"]["overlong"]["train"] == 10
    assert audit.document["length_distribution"]["overlong"]["eval"] == 1


# --- redaction residue -----------------------------------------------------


def test_an_email_in_an_eval_sample_is_residue(dataset_factory, tmp_path):
    samples = (
        [make_sample(WORLD_ID, index, split="train", prompt="p", completion=_completion(1, 1))
         for index in range(10)]
        + [make_sample(WORLD_ID, 100, split="eval", prompt="mail shen.mobai@example.com",
                       completion=_completion(1, 2))]
    )
    dataset = dataset_factory(samples, name="leaky")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    residue = audit.document["redaction_residue"]

    assert residue["total"] >= 1
    assert residue["counts"]["r3-email"] >= 1
    assert residue["flagged_rows"] == 1
    check = next(c for c in audit.document["checks"] if c["id"] == "redaction-residue")
    assert check["status"] == "fail"
    assert audit.exit_code == 1


def test_a_windows_path_in_an_eval_sample_is_residue(dataset_factory, tmp_path):
    samples = (
        [make_sample(WORLD_ID, index, split="train", prompt="p", completion=_completion(1, 1))
         for index in range(10)]
        + [make_sample(WORLD_ID, 100, split="eval", prompt="path C:\\work\\notes.txt",
                       completion=_completion(1, 2))]
    )
    dataset = dataset_factory(samples, name="leaky-path")
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    assert audit.document["redaction_residue"]["counts"]["r5-filesystem-path"] >= 1


def test_a_clean_dataset_has_no_residue(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    assert audit.document["redaction_residue"]["total"] == 0
    assert audit.document["redaction_residue"]["flagged_rows"] == 0


def test_the_hex_ids_a_dataset_legitimately_carries_are_not_residue(dataset_factory, tmp_path):
    """r6 (opaque id) is deliberately excluded: every completion carries two hex ids."""
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    assert "r6-opaque-id" not in audit.document["redaction_residue"]["counts"]
    assert audit.document["redaction_residue"]["total"] == 0


def test_the_residue_note_states_which_rules_could_not_run(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    note = audit.document["redaction_residue"]["note"]
    assert "r1" in note and "r2" in note
    assert "need inputs this audit does not have" in note


# --- the adapter digest ----------------------------------------------------


def test_the_adapter_digest_ignores_where_the_directory_lives(tmp_path):
    first = adapter_dir(tmp_path / "one" / "adapter")
    second = adapter_dir(tmp_path / "elsewhere" / "adapter")
    assert adapter_digest(first)["digest"] == adapter_digest(second)["digest"]


def test_the_adapter_digest_changes_when_a_byte_changes(tmp_path):
    adapter = adapter_dir(tmp_path / "adapter")
    before = adapter_digest(adapter)["digest"]
    (adapter / EXPECTED_ADAPTER_FILES[0]).write_bytes(b"different")
    assert adapter_digest(adapter)["digest"] != before


def test_the_adapter_digest_reports_what_is_expected_but_missing(tmp_path):
    adapter = adapter_dir(tmp_path / "adapter", files=(EXPECTED_ADAPTER_FILES[0],))
    digest = adapter_digest(adapter)
    assert digest["expected_present"] == [EXPECTED_ADAPTER_FILES[0]]
    assert digest["missing_expected"] == [EXPECTED_ADAPTER_FILES[1]]
    assert digest["file_count"] == 1


def test_an_empty_adapter_directory_fails_the_presence_check(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    empty = tmp_path / "empty-adapter"
    empty.mkdir()
    audit = audit_dataset(dataset, empty)
    check = next(c for c in audit.document["checks"] if c["id"] == "adapter-present")
    assert check["status"] == "fail"
    assert audit.exit_code == 1


# --- document validation ---------------------------------------------------


def test_the_document_has_exactly_the_frozen_keys(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    assert tuple(audit.document) == AUDIT_KEYS
    assert audit.document["schema_version"] == EVAL_AUDIT_SCHEMA_VERSION
    assert [check["id"] for check in audit.document["checks"]] == list(AUDIT_CHECKS)


def test_a_document_with_a_missing_key_is_refused(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    document = audit_dataset(dataset, adapter_dir(tmp_path / "adapter")).document
    broken = {key: value for key, value in document.items() if key != "checks"}
    with pytest.raises(DataError) as excinfo:
        validate_eval_audit(broken)
    assert excinfo.value.code == "eval-audit-document"


def test_a_document_whose_summary_disagrees_with_its_checks_is_refused(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    document = json.loads(json.dumps(audit_dataset(dataset, adapter_dir(tmp_path / "a")).document))
    document["summary"]["failed"] = 4
    with pytest.raises(DataError) as excinfo:
        validate_eval_audit(document)
    assert excinfo.value.code == "eval-audit-document"
    assert "does not match" in excinfo.value.message


def test_a_document_with_a_lying_exit_code_is_refused(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    document = json.loads(json.dumps(audit_dataset(dataset, adapter_dir(tmp_path / "a")).document))
    document["summary"]["exit_code"] = 0
    document["checks"][0]["status"] = "fail"
    with pytest.raises(DataError):
        validate_eval_audit(document)


def test_a_reordered_check_list_is_refused(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    document = json.loads(json.dumps(audit_dataset(dataset, adapter_dir(tmp_path / "a")).document))
    document["checks"] = list(reversed(document["checks"]))
    with pytest.raises(DataError) as excinfo:
        validate_eval_audit(document)
    assert excinfo.value.code == "eval-audit-document"


def test_write_then_read_back_is_stable(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    first = write_eval_audit(tmp_path / "a" / "audit.json", audit.document)
    second = write_eval_audit(tmp_path / "b" / "audit.json", audit.document)
    assert first.read_bytes() == second.read_bytes()
    assert json.loads(first.read_text(encoding="utf-8")) == audit.document


def test_the_rendered_document_is_ascii(dataset_factory, tmp_path):
    dataset = good_dataset(dataset_factory)
    audit = audit_dataset(dataset, adapter_dir(tmp_path / "adapter"))
    assert render_eval_audit(audit.document).encode("ascii")


# --- closed sets -----------------------------------------------------------


def test_the_audit_codes_are_a_sorted_closed_set():
    assert tuple(sorted(set(EVAL_CODES))) == EVAL_CODES
    assert "adapter-missing" in EVAL_CODES
    assert "redaction-residue" in EVAL_CODES


def test_the_checks_and_violations_are_closed_sets():
    assert tuple(sorted(set(AUDIT_CHECKS))) == AUDIT_CHECKS
    assert tuple(sorted(set(FORMAT_VIOLATIONS))) == FORMAT_VIOLATIONS
    assert tuple(sorted(set(RESIDUE_RULES))) == RESIDUE_RULES
    assert set(RESIDUE_RULES) < {
        "r3-email", "r4-url", "r5-filesystem-path", "r7-secret-token", "r6-opaque-id"
    }


# --- CLI -------------------------------------------------------------------


def test_eval_audit_help_exits_zero(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("eval-audit", "--help")
    assert excinfo.value.code == 0
    assert "usage" in capsys.readouterr().out.lower()


def test_eval_audit_needs_both_inputs(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("eval-audit", "--dataset", "x")
    assert excinfo.value.code == 2


def test_eval_audit_writes_the_default_file_name(dataset_factory, tmp_path, capsys, monkeypatch):
    dataset = good_dataset(dataset_factory)
    adapter = adapter_dir(tmp_path / "adapter")
    monkeypatch.chdir(tmp_path)
    assert run_cli("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter)) == 0

    written = tmp_path / EVAL_AUDIT_NAME
    assert written.is_file()
    captured = capsys.readouterr()
    assert "EVAL AUDIT (no model is run)" in captured.out
    assert captured.out.encode("ascii")


def test_eval_audit_json_is_byte_identical_across_two_calls(dataset_factory, tmp_path, capsys):
    dataset = good_dataset(dataset_factory)
    adapter = adapter_dir(tmp_path / "adapter")
    argv = ("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter), "--json")

    assert run_cli(*argv) == 0
    first = capsys.readouterr().out
    assert run_cli(*argv) == 0
    assert capsys.readouterr().out == first
    assert json.loads(first)["summary"]["exit_code"] == 0


def test_eval_audit_json_writes_nothing(dataset_factory, tmp_path, capsys, monkeypatch):
    dataset = good_dataset(dataset_factory)
    adapter = adapter_dir(tmp_path / "adapter")
    monkeypatch.chdir(tmp_path)
    assert run_cli("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter),
                   "--json") == 0
    assert (tmp_path / EVAL_AUDIT_NAME).exists() is False


def test_eval_audit_exits_1_on_a_failed_check(dataset_factory, tmp_path, capsys):
    samples = (
        [make_sample(WORLD_ID, index, split="train", prompt="p", completion=_completion(1, 1))
         for index in range(10)]
        + [make_sample(WORLD_ID, 100, split="eval", prompt="e", completion="broken")]
    )
    dataset = dataset_factory(samples, name="broken")
    adapter = adapter_dir(tmp_path / "adapter")
    assert run_cli("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter),
                   "--json") == 1
    document = json.loads(capsys.readouterr().out)
    assert document["summary"]["failed"] >= 1


def test_eval_audit_of_a_missing_adapter_exits_3_and_prints_no_json(dataset_factory, tmp_path, capsys):
    dataset = good_dataset(dataset_factory)
    assert run_cli("eval-audit", "--dataset", str(dataset),
                   "--adapter", str(tmp_path / "no-adapter"), "--json") == 3
    captured = capsys.readouterr()
    assert captured.out == ""
    assert "adapter-missing" in captured.err


def test_eval_audit_rejects_a_zero_overlong_threshold(dataset_factory, tmp_path, capsys):
    dataset = good_dataset(dataset_factory)
    adapter = adapter_dir(tmp_path / "adapter")
    assert run_cli("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter),
                   "--overlong-chars", "0") == 2
    assert "eval-audit-document" in capsys.readouterr().err
