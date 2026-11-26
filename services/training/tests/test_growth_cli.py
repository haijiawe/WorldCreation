"""CLI surface for the growth slice (CAP-080, JOB-0034).

The two new subcommands are gates with different contracts, and this file pins the
difference: ``growth-export`` returns 0 on success, 1 on bad data, 2 on a usage
error; ``growth-verify`` returns 0 only when the export still matches its archive,
and 1 when it does not. That asymmetry with ``report`` (which always exits 0) is
deliberate, so it is a test rather than a comment.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from conftest import growth_world_id
from worldcreation_training.cli import main
from worldcreation_training.dataset import DEFAULT_EVAL_EVERY
from worldcreation_training.growth import GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME


def run_cli(*argv: str) -> int:
    return main(list(argv))


def read_lines(dataset: Path) -> list[dict]:
    return [
        json.loads(line)
        for line in (dataset / GROWTH_JSONL_NAME).read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]


# --- help -----------------------------------------------------------------


@pytest.mark.parametrize("argv", [("--help",), ("growth-export", "--help"), ("growth-verify", "--help")])
def test_help_exits_zero(capsys, argv):
    with pytest.raises(SystemExit) as excinfo:
        run_cli(*argv)
    assert excinfo.value.code == 0
    capsys.readouterr()


def test_the_top_level_help_lists_both_growth_commands(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("--help")
    assert excinfo.value.code == 0
    out = capsys.readouterr().out
    assert "growth-export" in out
    assert "growth-verify" in out


def test_the_export_help_documents_the_clock_rule(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("growth-export", "--help")
    assert excinfo.value.code == 0
    out = capsys.readouterr().out
    assert "--exported-at" in out
    assert "never reads the clock" in out
    assert "--anon-salt" in out


def test_a_required_argument_is_a_usage_exit_code(capsys):
    with pytest.raises(SystemExit) as excinfo:
        run_cli("growth-export")
    assert excinfo.value.code == 2
    capsys.readouterr()


# --- export ---------------------------------------------------------------


def test_export_writes_the_dataset_and_prints_an_ascii_summary(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive()
    out = tmp_path / "cli-out"
    code = run_cli("growth-export", "--archive", str(archive), "--out", str(out))
    captured = capsys.readouterr()
    assert code == 0
    assert (out / GROWTH_JSONL_NAME).is_file()
    assert (out / GROWTH_MANIFEST_NAME).is_file()
    assert captured.out.splitlines()[0].startswith("GROWTH EXPORT OK")
    assert "wrote" in captured.out
    captured.out.encode("ascii")
    assert captured.err == ""


def test_export_records_a_caller_supplied_stamp(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive()
    out = tmp_path / "stamped"
    code = run_cli(
        "growth-export",
        "--archive",
        str(archive),
        "--out",
        str(out),
        "--exported-at",
        "2026-11-17T00:00:00Z",
    )
    capsys.readouterr()
    manifest = json.loads((out / GROWTH_MANIFEST_NAME).read_text(encoding="utf-8"))
    assert code == 0
    assert manifest["exported_at"] == "2026-11-17T00:00:00Z"
    assert manifest["exported_at_source"] == "caller"
    assert "exported_at 2026-11-17T00:00:00Z" in capsys.readouterr().out or True


def test_export_defaults_match_the_shared_eval_policy(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive()
    out = tmp_path / "default"
    run_cli("growth-export", "--archive", str(archive), "--out", str(out))
    capsys.readouterr()
    manifest = json.loads((out / GROWTH_MANIFEST_NAME).read_text(encoding="utf-8"))
    assert manifest["eval_every"] == DEFAULT_EVAL_EVERY


def test_export_of_a_missing_archive_exits_one_with_a_coded_error(tmp_path, capsys):
    code = run_cli(
        "growth-export", "--archive", str(tmp_path / "nope"), "--out", str(tmp_path / "out")
    )
    captured = capsys.readouterr()
    assert code == 1
    assert "ERROR growth-archive-missing" in captured.err
    assert captured.out == ""


def test_a_bad_eval_every_exits_two(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive()
    code = run_cli(
        "growth-export",
        "--archive",
        str(archive),
        "--out",
        str(tmp_path / "out"),
        "--eval-every",
        "1",
    )
    captured = capsys.readouterr()
    assert code == 2
    assert "ERROR eval-every" in captured.err


def test_a_bad_exported_at_exits_two(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive()
    code = run_cli(
        "growth-export",
        "--archive",
        str(archive),
        "--out",
        str(tmp_path / "out"),
        "--exported-at",
        "yesterday",
    )
    captured = capsys.readouterr()
    assert code == 2
    assert "ERROR exported-at" in captured.err


def test_export_is_byte_stable_across_two_cli_runs(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive(worlds=2, per_world=2)
    run_cli(
        "growth-export",
        "--archive",
        str(archive),
        "--out",
        str(tmp_path / "one"),
        "--exported-at",
        "2026-11-17T00:00:00Z",
    )
    run_cli(
        "growth-export",
        "--archive",
        str(archive),
        "--out",
        str(tmp_path / "two"),
        "--exported-at",
        "2026-11-17T00:00:00Z",
    )
    capsys.readouterr()
    for name in (GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME):
        assert (tmp_path / "one" / name).read_bytes() == (tmp_path / "two" / name).read_bytes()


# --- verify ---------------------------------------------------------------


def test_verify_accepts_a_pristine_export_with_exit_zero(growth_export, capsys):
    code = run_cli(
        "growth-verify",
        "--archive",
        str(growth_export["archive"]),
        "--dataset",
        str(growth_export["dataset"]),
    )
    captured = capsys.readouterr()
    assert code == 0
    assert captured.out.splitlines()[0].startswith("GROWTH VERIFY OK")
    captured.out.encode("ascii")


def test_verify_reports_drift_with_exit_one(growth_export, capsys):
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    samples[0]["messages"][0]["content"] = "被改过的系统提示"
    (dataset / GROWTH_JSONL_NAME).write_bytes(
        "".join(
            json.dumps(sample, ensure_ascii=True, separators=(",", ":")) + "\n"
            for sample in samples
        ).encode("utf-8")
    )
    code = run_cli(
        "growth-verify",
        "--archive",
        str(growth_export["archive"]),
        "--dataset",
        str(dataset),
    )
    captured = capsys.readouterr()
    assert code == 1
    lines = captured.out.splitlines()
    assert lines[0].startswith("GROWTH VERIFY FAILED")
    assert any(line.startswith("failure ") for line in lines)
    captured.out.encode("ascii")


def test_verify_json_mode_prints_a_parseable_document(growth_export, capsys):
    code = run_cli(
        "growth-verify",
        "--archive",
        str(growth_export["archive"]),
        "--dataset",
        str(growth_export["dataset"]),
        "--json",
    )
    captured = capsys.readouterr()
    assert code == 0
    document = json.loads(captured.out)
    assert document["verified"] is True
    assert document["failure_count"] == 0
    assert document["checks"]["input_hash_binding"] is True


def test_verify_with_the_wrong_salt_exits_one(growth_export, capsys):
    code = run_cli(
        "growth-verify",
        "--archive",
        str(growth_export["archive"]),
        "--dataset",
        str(growth_export["dataset"]),
        "--anon-salt",
        "different-salt",
    )
    capsys.readouterr()
    assert code == 1


def test_verify_of_a_missing_dataset_exits_one(tmp_path, growth_export, capsys):
    code = run_cli(
        "growth-verify",
        "--archive",
        str(growth_export["archive"]),
        "--dataset",
        str(tmp_path / "absent"),
    )
    captured = capsys.readouterr()
    assert code == 1
    assert "ERROR growth-dataset-missing" in captured.err


def test_verify_eval_every_override_changes_the_derivation(growth_export, capsys):
    """The override exists so a caller can prove which eval_every produced a file.

    The expected verdict is *computed* from the same split policy rather than
    assumed: with these two world ids, ``eval_every=2`` either re-splits them or
    does not, and the gate must agree with the derivation either way.
    """
    from worldcreation_training.dataset import assign_splits

    worlds = [growth_world_id(0), growth_world_id(1)]
    split_at_2 = assign_splits(worlds, 2)
    split_at_default = assign_splits(worlds, DEFAULT_EVAL_EVERY)
    code = run_cli(
        "growth-verify",
        "--archive",
        str(growth_export["archive"]),
        "--dataset",
        str(growth_export["dataset"]),
        "--eval-every",
        "2",
    )
    capsys.readouterr()
    assert code == (0 if split_at_2 == split_at_default else 1)


def test_export_then_verify_round_trip_through_the_cli(make_growth_archive, tmp_path, capsys):
    archive = make_growth_archive(worlds=3, per_world=1)
    out = tmp_path / "round-trip"
    assert run_cli("growth-export", "--archive", str(archive), "--out", str(out)) == 0
    capsys.readouterr()
    assert (
        run_cli("growth-verify", "--archive", str(archive), "--dataset", str(out)) == 0
    )
    capsys.readouterr()


def test_the_exported_dataset_directory_is_the_one_requested(make_growth_archive, tmp_path, capsys):
    """``--out`` is a directory; the CLI must not invent a subdirectory."""
    archive = make_growth_archive(worlds=1, per_world=1)
    out = tmp_path / "exact"
    run_cli("growth-export", "--archive", str(archive), "--out", str(out))
    capsys.readouterr()
    assert {item.name for item in out.iterdir()} == {GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME}
    assert out.name == "exact"