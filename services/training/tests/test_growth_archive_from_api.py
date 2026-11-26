"""The consumer side of the cross-language growth archive (CAP-080).

``services/training`` is only half of the growth pipeline: a Rust producer writes
``journal.jsonl`` + ``names.json`` and this service must turn exactly that into
redacted samples whose provenance resolves back into the file. The rest of
``tests/`` builds archives with the ``conftest`` helpers, which proves the reader
against a shape *this repository* chose; this test pins the same reader against a
frozen, hand-written archive in the shape the producer emits -- compact JSON, one
event per line, an escaped double quote in the prose, and one non-growth line.

The fixture is static on purpose. If the producer's line shape drifts, the diff
shows up here instead of in a file that is regenerated on every run.
"""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any

from worldcreation_training.growth import (
    GROWTH_JSONL_NAME,
    being_anon,
    export_growth_dataset,
    sample_content_hash,
    verify_growth_dataset,
)

FIXTURE_DIR = Path(__file__).resolve().parent / "fixtures" / "growth_archive_from_api"
JOURNAL_NAME = "journal.jsonl"
NAMES_NAME = "names.json"

WORLD_ID = "a1b2c3d4e5f60718293a4b5c6d7e8f90"
BEING_A = "04000000000000000000000000000101"
BEING_B = "04000000000000000000000000000202"

HEX32 = re.compile(r"[0-9a-f]{32}")
HEX64 = re.compile(r"[0-9a-f]{64}")


def read_samples(dataset: Path) -> list[dict[str, Any]]:
    raw = (dataset / GROWTH_JSONL_NAME).read_text(encoding="utf-8")
    return [json.loads(line) for line in raw.splitlines() if line.strip()]


def sample_text(sample: dict[str, Any]) -> str:
    return "\n".join(message["content"] for message in sample["messages"])


def digests(samples: list[dict[str, Any]]) -> dict[str, tuple[str, str]]:
    return {
        sample["provenance"]["event_id"]: (
            sample["provenance"]["input_hash"],
            sample["provenance"]["sample_hash"],
        )
        for sample in samples
    }


def pseudonyms(samples: list[dict[str, Any]]) -> dict[str, str]:
    return {
        sample["provenance"]["event_id"]: sample["provenance"]["being_anon"]
        for sample in samples
    }


def test_the_training_service_consumes_the_producer_archive(tmp_path):
    journal_bytes = (FIXTURE_DIR / JOURNAL_NAME).read_bytes()
    assert journal_bytes.endswith(b"\n")
    assert b"\r" not in journal_bytes
    journal_lines = journal_bytes.decode("utf-8").splitlines()
    assert len(journal_lines) == 4
    names = json.loads((FIXTURE_DIR / NAMES_NAME).read_text(encoding="utf-8"))

    first_dir = tmp_path / "first"
    second_dir = tmp_path / "second"
    # 这份 fixture 带 PROVENANCE.json（synthetic=true）。这个测试要钉的是**读取端**
    # 的行格式，不是导出策略，所以显式放行；默认路径仍然拒绝它，见
    # test_the_fixture_cannot_be_exported_as_if_it_were_real_data。
    first_manifest = export_growth_dataset(FIXTURE_DIR, first_dir, allow_synthetic=True)
    second_manifest = export_growth_dataset(FIXTURE_DIR, second_dir, allow_synthetic=True)

    samples = read_samples(first_dir)
    assert samples, "the producer archive produced no samples at all"

    # -- the manifest counts what the journal contains -------------------------
    assert first_manifest["sample_count"] == len(samples) == 3
    assert first_manifest["source_files"] == 1
    assert first_manifest["source_records"] == 4
    assert first_manifest["worlds"] == [WORLD_ID]
    assert sum(first_manifest["split_counts"].values()) == 3
    assert first_manifest["kind_counts"] == {"growth_conversation": 3}
    assert first_manifest["skipped"]["other_kind"] == 1
    assert first_manifest["skipped"]["unsupported_event"] == 0
    assert first_manifest["redaction"]["dictionary_entries"] == 5
    assert first_manifest["exported_at"] is None
    assert first_manifest["exported_at_source"] == "unset"

    # -- every sample resolves back to its line in journal.jsonl --------------
    by_event = {sample["provenance"]["event_id"]: sample for sample in samples}
    assert set(by_event) == {"growth-120-0", "growth-120-1", "growth-240-0"}
    for sample in samples:
        provenance = sample["provenance"]
        assert sample["world_id"] == WORLD_ID
        assert sample["kind"] == "growth_conversation"
        assert provenance["source"] == "growth_journal"
        assert provenance["source_file"] == JOURNAL_NAME
        line_number = provenance["source_line"]
        assert 1 <= line_number <= len(journal_lines)
        event = json.loads(journal_lines[line_number - 1])
        assert event["kind"] == "being_growth"
        assert event["event_id"] == provenance["event_id"]
        assert event["event"] == provenance["event_kind"] == "conversation"
        assert (event["tick"], event["sequence"]) == (
            provenance["tick"],
            provenance["sequence"],
        )
        assert sample["sample_id"] == f"{WORLD_ID}:{event['tick']}:{event['event_id']}"
        assert HEX64.fullmatch(provenance["input_hash"])
        assert HEX64.fullmatch(provenance["sample_hash"])
        assert provenance["sample_hash"] == sample_content_hash(sample)

    # -- the export is deterministic: two runs are byte-identical ------------
    assert first_manifest == second_manifest
    assert (first_dir / GROWTH_JSONL_NAME).read_bytes() == (
        second_dir / GROWTH_JSONL_NAME
    ).read_bytes()
    assert digests(samples) == digests(read_samples(second_dir))

    # -- the pseudonym is a stable function of the id, never of the name -----
    anon = pseudonyms(samples)
    assert anon["growth-120-0"] == being_anon(WORLD_ID, BEING_A)
    assert anon["growth-240-0"] == being_anon(WORLD_ID, BEING_A)
    assert anon["growth-120-1"] == being_anon(WORLD_ID, BEING_B)
    assert anon["growth-120-0"] != anon["growth-120-1"]
    assert anon == pseudonyms(read_samples(second_dir))
    for value in anon.values():
        assert HEX32.fullmatch(value)

    # -- redaction: the names in the journal do not survive the export -------
    text = "\n".join(sample_text(sample) for sample in samples)
    journal_text = journal_bytes.decode("utf-8")
    entry = names["worlds"][WORLD_ID]
    listed = entry["being_names"] + entry["place_names"] + [entry["world_name"]]
    assert listed, "a dictionary that lists nothing would make the next loop vacuous"
    for name in listed:
        assert name not in text
    # ... and that is not vacuous: the names really are in the journal, and what
    # replaced them is a typed placeholder rather than an empty string.
    for name in entry["being_names"] + entry["place_names"]:
        assert name in journal_text
    assert "[being]" in text
    assert "[place]" in text
    assert "r2-name-dictionary" in by_event["growth-120-0"]["provenance"]["redaction"]["rules"]
    assert "r2-name-dictionary" in by_event["growth-120-1"]["provenance"]["redaction"]["rules"]
    # the escaped quote and the comma in the fixture survived the round trip
    assert 'He said, "the grain is mine", and walked off.' in sample_text(
        by_event["growth-120-1"]
    )

    # -- and the consumer's own verifier accepts the export ------------------
    verification = verify_growth_dataset(FIXTURE_DIR, first_dir)
    assert verification.verified is True
    assert verification.document["failure_count"] == 0
