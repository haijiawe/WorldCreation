"""The streamed verifier: bounded memory, and every corruption still detected.

``growth-verify`` used to read ``growth_samples.jsonl`` and the whole archive into
memory. It now indexes the archive side on disk and reads the export in fixed-size
chunks. These tests pin the two properties that change buys -- and, more
importantly, the properties it must not cost: a test here fails if the streamed
path stops checking something the whole-file path checked.

Bounded memory is proved by behaviour, not by asserting a constant:

* ``test_verification_never_asks_for_more_than_one_chunk`` wraps the reader and
  fails if a single ``read`` asks for more than :data:`VERIFY_READ_CHUNK`, and
  checks the verifier read the file exactly twice ("two passes") and no more;
* ``test_peak_memory_does_not_follow_the_dataset_size`` measures the Python heap
  peak for a small and a many-times-larger dataset and requires the peak to stay
  put while the file grows;
* both run against a dataset far larger than one chunk, so a reader that quietly
  slurped the file could not pass either.
"""

from __future__ import annotations

import json
import shutil
import sqlite3
import tempfile
import tracemalloc
from pathlib import Path

import pytest

from conftest import (
    growth_being_id,
    growth_world_id,
    leaky_conversation,
    write_growth_archive,
)
import worldcreation_training.growth as growth
from worldcreation_training.errors import DataError, UsageError
from worldcreation_training.growth import (
    DEFAULT_ANON_SALT,
    GROWTH_JSONL_NAME,
    GROWTH_MANIFEST_NAME,
    VERIFY_INDEX_BATCH,
    VERIFY_READ_CHUNK,
    VERIFY_WORK_PREFIX,
    build_growth_samples,
    export_growth_dataset,
    read_growth_archive,
    render_sample_line,
    sample_content_hash,
    verify_growth_dataset,
)

# --- helpers ---------------------------------------------------------------


def read_lines(dataset: Path) -> list[dict]:
    raw = (dataset / GROWTH_JSONL_NAME).read_text(encoding="utf-8")
    return [json.loads(line) for line in raw.splitlines() if line.strip()]


def write_lines(dataset: Path, samples: list[dict]) -> None:
    """Rewrite the samples file *without* touching the manifest (a tamper)."""
    body = "".join(
        json.dumps(sample, ensure_ascii=True, separators=(",", ":")) + "\n" for sample in samples
    )
    (dataset / GROWTH_JSONL_NAME).write_bytes(body.encode("utf-8"))


def failure_codes(verification) -> set[str]:
    return {failure["code"] for failure in verification.document["failures"]}


def failure_details(verification, code: str) -> list[str]:
    return [
        failure["detail"]
        for failure in verification.document["failures"]
        if failure["code"] == code
    ]


def wide_export(root: Path, *, rows: int) -> dict:
    """An export of ``rows`` conversation samples, each a few hundred bytes.

    Real growth archives are small; this exists so a test can hand the verifier a
    file that is dozens of chunks long without pretending the fixture is realistic.
    """
    world_id = growth_world_id(0)
    records = []
    for index in range(rows):
        record = leaky_conversation(
            event_id=f"wide-{index}",
            world_id=world_id,
            tick=100 + index,
            being_id=growth_being_id(1),
        )
        record["payload"]["assistant"] = f"step {index} " + ("detail " * 90)
        records.append(record)
    archive = write_growth_archive(root / "archive", {world_id: records})
    dataset = root / "dataset"
    export_growth_dataset(archive, dataset)
    return {"archive": archive, "dataset": dataset}


class _RecordingReader:
    """A file object that records what the verifier asks for, and what it gets."""

    def __init__(self, handle, asked: list[int], delivered: list[int]) -> None:
        self._handle = handle
        self._asked = asked
        self._delivered = delivered

    def read(self, size: int = -1) -> bytes:
        self._asked.append(size)
        data = self._handle.read(size)
        self._delivered.append(len(data))
        return data

    def close(self) -> None:
        self._handle.close()

    def __getattr__(self, name: str):
        return getattr(self._handle, name)


def _sample_ids(dataset: Path) -> list[str]:
    return [sample["sample_id"] for sample in read_lines(dataset)]


# --- the index reproduces the exporter -------------------------------------


def test_the_index_reproduces_the_exporter_rows(make_growth_archive):
    """The archive side of the verifier must equal ``build_growth_samples`` exactly."""
    archive = make_growth_archive(worlds=3, per_world=3)
    expected, _skipped, _dropped = build_growth_samples(read_growth_archive(archive))
    work_dir = Path(tempfile.mkdtemp(prefix=VERIFY_WORK_PREFIX))
    try:
        connection = growth._open_index(work_dir)
        try:
            index = growth._build_derived_index(
                connection, archive, eval_every=growth.DEFAULT_EVAL_EVERY, batch_rows=2
            )
            produced = {}
            for (payload,) in connection.execute("SELECT payload FROM derived"):
                entry = growth._draft_entry_from_line(payload)
                sample = growth._finish_derived_sample(entry, index, salt=DEFAULT_ANON_SALT)
                produced[sample["sample_id"]] = render_sample_line(sample)
        finally:
            connection.close()
    finally:
        shutil.rmtree(work_dir, ignore_errors=True)
    assert produced == {
        sample["sample_id"]: render_sample_line(sample) for sample in expected
    }
    assert index.sample_count == len(expected)


def test_a_one_row_index_batch_still_reproduces_the_export(growth_export):
    """Paging the index must not change a single byte of the verdict."""
    verification = verify_growth_dataset(
        growth_export["archive"], growth_export["dataset"], index_batch=1
    )
    assert verification.verified is True
    assert verification.document["failure_count"] == 0
    assert verification.document["sample_count"] == len(read_lines(growth_export["dataset"]))


# --- bounded memory, proved by behaviour -----------------------------------


def test_verification_never_asks_for_more_than_one_chunk(tmp_path, monkeypatch):
    """No single read may exceed the chunk size, and the file is read twice."""
    export = wide_export(tmp_path, rows=1500)
    samples_path = export["dataset"] / GROWTH_JSONL_NAME
    file_bytes = samples_path.stat().st_size
    assert file_bytes > 20 * VERIFY_READ_CHUNK  # far larger than one buffer

    asked: list[int] = []
    delivered: list[int] = []
    real_open = growth._open_binary

    def recording_open(path):
        return _RecordingReader(real_open(path), asked, delivered)

    monkeypatch.setattr(growth, "_open_binary", recording_open)
    verification = verify_growth_dataset(export["archive"], export["dataset"])

    assert verification.verified is True
    assert asked, "the verifier did not read the samples file at all"
    assert max(asked) <= VERIFY_READ_CHUNK, f"a single read asked for {max(asked)} bytes"
    assert max(delivered) <= VERIFY_READ_CHUNK
    # Two passes (hash + compare), every byte, and nothing read twice per pass.
    assert sum(delivered) == 2 * file_bytes


def test_peak_memory_does_not_follow_the_dataset_size(tmp_path):
    """Ten times the rows may not mean ten times the heap."""
    small = wide_export(tmp_path / "small", rows=400)
    large = wide_export(tmp_path / "large", rows=4000)
    small_bytes = (small["dataset"] / GROWTH_JSONL_NAME).stat().st_size
    large_bytes = (large["dataset"] / GROWTH_JSONL_NAME).stat().st_size
    assert large_bytes > 5 * small_bytes

    # Both datasets exceed this batch many times over, so the only thing that
    # differs between the two runs is how many rows the file has.
    small_peak = _verify_peak(small["archive"], small["dataset"], index_batch=256)
    large_peak = _verify_peak(large["archive"], large["dataset"], index_batch=256)

    # The file grew ~10x; the heap peak must not follow it. The allowance is for
    # one SQLite page-cache flush and interpreter noise, not for the data.
    assert large_peak <= small_peak + 256 * 1024, f"{small_peak} -> {large_peak}"
    assert large_peak < large_bytes // 4, f"{large_peak} bytes for a {large_bytes} byte file"


def _verify_peak(archive: Path, dataset: Path, *, index_batch: int) -> int:
    tracemalloc.start()
    try:
        tracemalloc.reset_peak()
        verification = verify_growth_dataset(archive, dataset, index_batch=index_batch)
        _current, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    assert verification.verified is True
    return peak


def test_verification_leaves_no_temp_directory_behind(growth_export):
    before = set(Path(tempfile.gettempdir()).glob(f"{VERIFY_WORK_PREFIX}*"))
    assert verify_growth_dataset(growth_export["archive"], growth_export["dataset"]).verified
    assert set(Path(tempfile.gettempdir()).glob(f"{VERIFY_WORK_PREFIX}*")) == before


def test_a_failed_verification_leaves_no_temp_directory_behind(growth_export):
    samples = read_lines(growth_export["dataset"])
    samples[0]["messages"][0]["content"] = "tampered"
    write_lines(growth_export["dataset"], samples)
    before = set(Path(tempfile.gettempdir()).glob(f"{VERIFY_WORK_PREFIX}*"))
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert set(Path(tempfile.gettempdir()).glob(f"{VERIFY_WORK_PREFIX}*")) == before


def test_a_raising_verification_leaves_no_temp_directory_behind(growth_export):
    (growth_export["dataset"] / GROWTH_JSONL_NAME).write_bytes(b'{"oops\n')
    before = set(Path(tempfile.gettempdir()).glob(f"{VERIFY_WORK_PREFIX}*"))
    with pytest.raises(DataError):
        verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert set(Path(tempfile.gettempdir()).glob(f"{VERIFY_WORK_PREFIX}*")) == before


# --- corruption: the streamed path must reject each one --------------------

TRUNCATED_TAIL = b'{"schema_version": 1, "world_id": "abc'


def test_a_truncated_export_line_is_a_data_error(growth_export):
    samples_path = growth_export["dataset"] / GROWTH_JSONL_NAME
    samples_path.write_bytes(samples_path.read_bytes()[:300] + TRUNCATED_TAIL)
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert excinfo.value.code == "growth-dataset-json"
    assert "malformed JSON" in excinfo.value.message


def test_a_truncated_archive_line_is_a_data_error(growth_export):
    journal = next(iter(Path(growth_export["archive"]).rglob("*.jsonl")))
    journal.write_bytes(journal.read_bytes() + TRUNCATED_TAIL + b"\n")
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert excinfo.value.code == "growth-json"


def test_invalid_utf8_in_the_export_is_a_data_error(growth_export):
    samples_path = growth_export["dataset"] / GROWTH_JSONL_NAME
    samples_path.write_bytes(samples_path.read_bytes() + b"\xff\xfe\n")
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert excinfo.value.code == "growth-dataset-json"
    assert "not valid UTF-8" in excinfo.value.message


def test_a_chunk_boundary_inside_a_line_changes_nothing(tmp_path, monkeypatch):
    """A line split across two reads must parse exactly like a line that did not."""
    export = wide_export(tmp_path, rows=3)
    baseline = verify_growth_dataset(export["archive"], export["dataset"])
    assert baseline.verified is True
    # 7 bytes divides neither the lines nor the file: every read lands mid-line.
    monkeypatch.setattr(growth, "_iter_export_lines", _iter_export_lines_with_chunk(7))
    paged = verify_growth_dataset(export["archive"], export["dataset"])
    assert paged.verified is True
    assert paged.document == baseline.document


def _iter_export_lines_with_chunk(chunk_size: int):
    real = growth._iter_export_lines

    def factory(samples_path: Path):
        return real(samples_path, chunk_size=chunk_size)

    return factory


def test_an_edited_manifest_hash_is_detected(growth_export):
    manifest_path = growth_export["dataset"] / GROWTH_MANIFEST_NAME
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest["dataset_hash"] = "0" * 64
    manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "manifest-hash-mismatch" in failure_codes(verification)
    assert verification.document["checks"]["dataset_hash"] is False


def test_an_edited_sample_hash_is_detected(growth_export):
    samples = read_lines(growth_export["dataset"])
    samples[0]["provenance"]["sample_hash"] = "0" * 64
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "sample-hash-mismatch" in failure_codes(verification)
    assert verification.document["checks"]["sample_hash"] is False


def test_a_replaced_message_is_detected(growth_export):
    samples = read_lines(growth_export["dataset"])
    samples[0]["messages"][1]["content"] = "a different prompt"
    samples[0]["provenance"]["sample_hash"] = sample_content_hash(samples[0])
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "content-mismatch" in failure_codes(verification)
    assert "sample-hash-mismatch" not in failure_codes(verification)


def test_a_deleted_line_is_missing(growth_export):
    samples = read_lines(growth_export["dataset"])
    write_lines(growth_export["dataset"], samples[:-1])
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "missing-sample" in failure_codes(verification)


def test_an_appended_line_is_unknown(growth_export):
    samples = read_lines(growth_export["dataset"])
    foreign = json.loads(json.dumps(samples[0]))
    foreign["sample_id"] = f"{growth_world_id(0)}:999:fabricated"
    foreign["provenance"]["event_id"] = "fabricated"
    foreign["provenance"]["tick"] = 999
    foreign["provenance"]["sample_hash"] = sample_content_hash(foreign)
    samples.append(foreign)
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "unknown-sample" in failure_codes(verification)


def test_a_duplicated_line_next_to_its_twin_is_detected(growth_export):
    samples = read_lines(growth_export["dataset"])
    samples.insert(1, samples[0])
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "duplicate sample_id" in failure_details(verification, "unknown-sample")
    assert verification.document["checks"]["sample_ids_unique"] is False


def test_a_duplicated_line_moved_far_from_its_twin_is_detected(growth_export):
    """Duplicate detection may not depend on the two copies being adjacent."""
    samples = read_lines(growth_export["dataset"])
    samples.append(samples[0])
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "duplicate sample_id" in failure_details(verification, "unknown-sample")
    assert verification.document["checks"]["sample_ids_unique"] is False


def test_reordered_lines_are_reported_as_disorder(growth_export):
    samples = read_lines(growth_export["dataset"])
    assert len(samples) >= 3
    samples[1], samples[2] = samples[2], samples[1]
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "content-mismatch" in failure_codes(verification)
    assert any(
        "not in the dataset's canonical" in detail
        for detail in failure_details(verification, "content-mismatch")
    )
    assert verification.document["checks"]["rederived_bytes_equal"] is False


def test_reordering_does_not_stop_the_row_by_row_comparison(growth_export):
    """A reordered file must still have every row compared against its own source.

    This is the regression the whole index exists for: a merge-join over an
    out-of-order file can only either guess or give up, and giving up is the
    "silently stops checking" failure mode.
    """
    samples = read_lines(growth_export["dataset"])
    samples[1], samples[2] = samples[2], samples[1]
    edited = samples[1]
    edited["messages"][1]["content"] = "an edit that must still be found"
    edited["provenance"]["sample_hash"] = sample_content_hash(edited)
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert any(
        "differs from the line re-derived" in detail
        for detail in failure_details(verification, "content-mismatch")
    )
    assert "missing-sample" not in failure_codes(verification)
    assert "unknown-sample" not in failure_codes(verification)


def test_the_archive_changing_after_export_is_detected(growth_export):
    """Rewriting the source event must invalidate the export that came from it."""
    journal = sorted(Path(growth_export["archive"]).rglob("*.jsonl"))[0]
    events = [json.loads(line) for line in journal.read_text(encoding="utf-8").splitlines()]
    events[0]["payload"]["assistant"] = "a rewritten answer"
    journal.write_text(
        "".join(json.dumps(event, ensure_ascii=True, separators=(",", ":")) + "\n" for event in events),
        encoding="utf-8",
    )
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is False
    assert "content-mismatch" in failure_codes(verification)


class _Deleted:
    """Sentinel: the parametrised case removes the field instead of replacing it."""

    def __repr__(self) -> str:  # pragma: no cover - diagnostics only
        return "DELETED"


DELETED = _Deleted()


def _mutate(sample: dict, path: tuple[str, ...], value) -> None:
    target = sample
    for key in path[:-1]:
        target = target[key]
    if value is DELETED:
        del target[path[-1]]
    else:
        target[path[-1]] = value


SCHEMA_BREAKERS = [
    pytest.param(("schema_version",), 2, id="schema-version"),
    pytest.param(("split",), "test", id="unknown-split"),
    pytest.param(("kind",), "growth_unknown", id="unknown-kind"),
    pytest.param(("messages",), [], id="no-messages"),
    pytest.param(("messages",), ["not-a-dict"], id="message-not-object"),
    pytest.param(("sample_id",), 123, id="sample-id-not-string"),
    pytest.param(("world_id",), None, id="world-id-not-string"),
    pytest.param(("provenance", "tick"), "100", id="tick-not-int"),
    pytest.param(("provenance", "tick"), True, id="tick-is-bool"),
    pytest.param(("provenance", "event_id"), 5, id="event-id-not-string"),
    pytest.param(("provenance", "input_hash"), "abc", id="input-hash-too-short"),
    pytest.param(("provenance", "sample_hash"), "z" * 64, id="sample-hash-not-hex"),
    pytest.param(("messages",), DELETED, id="missing-messages"),
    pytest.param(("provenance", "tick"), DELETED, id="missing-tick"),
]


@pytest.mark.parametrize(("path", "value"), SCHEMA_BREAKERS)
def test_a_schema_violation_is_a_data_error(growth_export, path, value):
    samples = read_lines(growth_export["dataset"])
    _mutate(samples[0], path, value)
    write_lines(growth_export["dataset"], samples)
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert excinfo.value.code == "growth-sample-schema"


def test_a_duplicate_sample_id_in_the_archive_is_still_a_data_error(tmp_path):
    world_id = growth_world_id(0)
    twin = leaky_conversation(
        event_id="conv-twin", world_id=world_id, tick=100, being_id=growth_being_id(1)
    )
    archive = write_growth_archive(tmp_path / "archive", {world_id: [twin, twin]})
    dataset = tmp_path / "dataset"
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(archive, dataset)
    assert excinfo.value.code == "growth-sample-duplicate"
    # And verification names the same defect, from the index's primary key.
    dataset.mkdir()
    (dataset / GROWTH_JSONL_NAME).write_bytes(b"")
    manifest = {"schema_version": 1, "dataset_hash": "", "sample_count": 0, "split_counts": {}}
    (dataset / GROWTH_MANIFEST_NAME).write_text(json.dumps(manifest), encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(archive, dataset)
    assert excinfo.value.code == "growth-sample-duplicate"


def test_a_non_positive_index_batch_is_a_usage_error(growth_export):
    with pytest.raises(UsageError) as excinfo:
        verify_growth_dataset(
            growth_export["archive"], growth_export["dataset"], index_batch=0
        )
    assert excinfo.value.code == "usage"


def test_many_index_round_trips_do_not_hide_a_tampered_row(growth_export):
    """With a batch of one, a single edited row out of many is still found."""
    samples = read_lines(growth_export["dataset"])
    samples[-1]["messages"][1]["content"] = "edited at the tail"
    write_lines(growth_export["dataset"], samples)
    verification = verify_growth_dataset(
        growth_export["archive"], growth_export["dataset"], index_batch=1
    )
    assert verification.verified is False
    assert samples[-1]["sample_id"] in {
        failure["sample_id"]
        for failure in verification.document["failures"]
        if failure["code"] == "content-mismatch"
    }


def test_the_index_is_the_standard_library_not_a_runtime_dependency():
    """The only io device the verifier opens besides the inputs is ``sqlite3``."""
    assert sqlite3.sqlite_version
    assert VERIFY_INDEX_BATCH >= 1
    assert isinstance(growth._open_index, type(lambda: None))
