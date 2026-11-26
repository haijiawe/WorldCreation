"""Measurement: every number comes from a file, and a missing number is absent.

The module under test exists so that ``progress`` can report counters instead of
echoing its own arguments. The tests therefore pin three things: which artifact
each field comes from, that the range is stated, and that a counter which cannot
be computed is *absent* rather than reported as zero.
"""

from __future__ import annotations

import json

import pytest

from worldcreation_training.errors import DataError
from worldcreation_training.measure import (
    DATASET_SOURCE,
    GROWTH_DATASET_SOURCE,
    JOURNAL_SOURCE,
    MEASURE_KEYS,
    MEASURE_SCHEMA_VERSION,
    RUN_STATE_SOURCE,
    measure_archive,
    measure_run_state,
    measurement_lines,
)
from worldcreation_training.runstate import begin as begin_run_state
from worldcreation_training.runstate import record_step as record_run_state_step

PLAN_HASH = "a" * 64


# --- run state -------------------------------------------------------------


def test_the_run_state_measurement_reads_the_recorded_step(tmp_path):
    run_dir = tmp_path / "run"
    begin_run_state(run_dir, plan_hash=PLAN_HASH, total_steps=30)
    record_run_state_step(run_dir, plan_hash=PLAN_HASH, step=7)

    measured = measure_run_state(run_dir)

    assert measured["schema_version"] == MEASURE_SCHEMA_VERSION
    assert measured["source"] == RUN_STATE_SOURCE
    assert measured["present"] is True
    assert measured["step"] == 7
    assert measured["total_steps"] == 30
    assert measured["phase"] == "running"
    assert measured["interruptions"] == 0
    assert measured["lock_present"] is True
    assert measured["range"] == "run_state.json: step 7 of 30 steps recorded, phase running"
    for key in MEASURE_KEYS:
        assert key in measured


def test_an_absent_run_state_reports_absence_and_carries_no_numbers(tmp_path):
    measured = measure_run_state(tmp_path / "nothing-here")

    assert measured["present"] is False
    assert "step" not in measured
    assert "total_steps" not in measured
    assert "phase" not in measured
    assert "nothing was measured" in measured["range"]


# --- dataset archives ------------------------------------------------------


def test_a_dataset_measurement_counts_samples_bytes_and_splits(exported_dataset):
    dataset, manifest = exported_dataset(worlds=3, per_world=10)

    measured = measure_archive(dataset)

    assert measured["source"] == DATASET_SOURCE
    assert measured["artifact"] == "sft.jsonl"
    assert measured["files"] == 1
    assert measured["samples"] == manifest["sample_count"] == 30
    assert measured["splits"] == manifest["split_counts"]
    assert sum(measured["splits"].values()) == measured["samples"]
    assert measured["kinds"] == manifest["kind_counts"]
    assert measured["worlds"] == len(manifest["worlds"])
    assert measured["bytes"] > 0
    assert measured["bytes"] == (dataset / "sft.jsonl").stat().st_size
    assert len(measured["sha256"]) == 64
    assert measured["exported_at"] == manifest["exported_at"]
    assert "sample(s)" in measured["range"]
    assert measured["mtime_first_utc"].endswith("Z")


def test_a_dataset_measurement_does_not_invent_a_rate(exported_dataset):
    """No span is computable from one file, so there is no per-day growth field."""
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    measured = measure_archive(dataset)
    assert "records_per_day" not in measured
    assert "samples_per_day" not in measured


# --- journal archives ------------------------------------------------------


def test_a_journal_measurement_counts_records_kinds_and_ticks(make_archive):
    archive = make_archive(worlds=2, per_world=5)

    measured = measure_archive(archive)

    assert measured["source"] == JOURNAL_SOURCE
    assert measured["files"] == 2
    assert measured["records"] == 10
    assert measured["kinds"] == {"being_action": 10}
    assert measured["worlds"] == 2
    assert "events" not in measured  # no growth events: absent, not zero
    assert measured["accepted"] == 10
    assert measured["rejected"] == 0
    # the fixture stamps tick = 100 + sample, so five samples per world span 100..=104.
    assert measured["tick_first"] == 100
    assert measured["tick_last"] == 104
    assert measured["tick_span"] == 4
    assert measured["bytes"] > 0


def test_journal_ticks_come_from_the_records_not_the_clock(make_archive):
    import conftest

    records = {
        conftest.world_id_for(0): [
            conftest.make_record(conftest.world_id_for(0), tick=10, sequence=0),
            conftest.make_record(conftest.world_id_for(0), tick=40, sequence=1),
        ]
    }
    root = make_archive(worlds=1, per_world=1)
    conftest.write_archive(root, records)

    measured = measure_archive(root)

    assert measured["tick_first"] == 10
    assert measured["tick_last"] == 40
    assert measured["tick_span"] == 30


# --- growth archives -------------------------------------------------------


def test_a_growth_dataset_measurement_counts_event_kinds(growth_export):
    measured = measure_archive(growth_export["dataset"])

    assert measured["source"] == GROWTH_DATASET_SOURCE
    assert measured["artifact"] == "growth_samples.jsonl"
    assert measured["samples"] == sum(measured["events"].values())
    assert set(measured["events"]) <= {"conversation", "reflection"}
    assert measured["samples"] > 0


# --- errors and output -----------------------------------------------------


def test_a_missing_archive_is_an_error(tmp_path):
    with pytest.raises(DataError) as excinfo:
        measure_archive(tmp_path / "absent")
    assert excinfo.value.code == "measure-archive-missing"
    assert excinfo.value.exit_code == 1


def test_an_archive_with_no_journal_is_an_error(tmp_path):
    empty = tmp_path / "empty"
    empty.mkdir()
    with pytest.raises(DataError) as excinfo:
        measure_archive(empty)
    assert excinfo.value.code == "measure-archive-empty"


def test_malformed_json_is_an_error_not_a_silent_zero(tmp_path):
    archive = tmp_path / "bad"
    (archive / "worlds" / "w").mkdir(parents=True)
    (archive / "worlds" / "w" / "proposals.jsonl").write_text("{not json\n", encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        measure_archive(archive)
    assert excinfo.value.code == "measure-json"


def test_the_measurement_lines_are_ascii_and_state_the_range(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=5)
    lines = measurement_lines(measure_archive(dataset))
    joined = "\n".join(lines)
    # 这些行是给人读的表格，逐字段拼一行，第一个字段就是数据集的**路径**（见
    # measure.measure_archive 里的 "path": str(root)）。因此"整行是 ASCII"这条断言只在
    # 数据集路径本身是 ASCII 时才成立——仓库放在中文目录下时 tmp_path 会带上中文，这时
    # 失败说明的是路径，不是输出格式。
    #
    # 不改成改写生产代码：把非 ASCII 字符从路径里剔掉或转义，会让这行表格少显示信息，
    # 而这条断言的用意正是"别在表格里塞控制字符或悄悄换掉内容的编码"。所以这里显式
    # 声明前提，前提不成立就跳过并说明原因——跳过比假绿诚实。
    if not str(dataset).isascii():
        pytest.skip(f"数据集路径含非 ASCII 字符，无法检验 ASCII 输出：{dataset!s}")
    assert joined.encode("ascii")
    assert any(line.strip().startswith("range") for line in lines)
    assert lines[0].startswith(DATASET_SOURCE)


def test_a_measurement_is_json_serialisable(exported_dataset):
    dataset, _ = exported_dataset(worlds=2, per_world=5)
    text = json.dumps(measure_archive(dataset), ensure_ascii=True)
    assert json.loads(text)["samples"] == 10
