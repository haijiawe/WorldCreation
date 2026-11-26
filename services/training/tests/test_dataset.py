"""Dataset export tests: acceptance filter, stability, split policy, provenance."""

from __future__ import annotations

import hashlib
import json
from datetime import datetime, timezone
from pathlib import Path

import pytest

from worldcreation_training.dataset import (
    BEING_ACTION_PAYLOAD_LEN,
    INTENT_BY_CODE,
    JSONL_NAME,
    MANIFEST_NAME,
    assign_splits,
    decode_being_action_payload,
    encode_being_action_payload,
    export_dataset,
    load_dataset,
    split_for_world,
)
from worldcreation_training.errors import DataError, UsageError

from conftest import ENTITY_ID_COUNTER_BITS, INTENT_CODES, make_record, payload_hex, world_id_for


def read_jsonl(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


# --- export shape -----------------------------------------------------------


def test_export_writes_jsonl_and_manifest(make_archive, tmp_path):
    archive = make_archive(worlds=3, per_world=10)
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)

    assert (out / JSONL_NAME).is_file()
    assert (out / MANIFEST_NAME).is_file()
    samples = read_jsonl(out / JSONL_NAME)
    assert len(samples) == 30
    assert manifest["sample_count"] == 30
    assert manifest["split_counts"] == {"train": 30 - manifest["split_counts"]["eval"], "eval": manifest["split_counts"]["eval"]}
    on_disk = json.loads((out / MANIFEST_NAME).read_text(encoding="utf-8"))
    assert on_disk["dataset_hash"] == hashlib.sha256((out / JSONL_NAME).read_bytes()).hexdigest()


def test_sample_fields_match_the_frozen_contract(make_archive, tmp_path):
    archive = make_archive(worlds=2, per_world=3)
    out = tmp_path / "out"
    export_dataset(archive, out)
    samples = read_jsonl(out / JSONL_NAME)

    expected_keys = [
        "schema_version",
        "world_id",
        "sample_id",
        "split",
        "kind",
        "prompt",
        "completion",
        "source",
        "content_hash",
    ]
    for sample in samples:
        assert list(sample) == expected_keys
        assert sample["schema_version"] == 1
        assert sample["kind"] == "being_action"
        assert sample["split"] in {"train", "eval"}
        assert sample["sample_id"] == (
            f"{sample['world_id']}:{sample['source']['tick']}:{sample['source']['sequence']}"
        )
        assert len(sample["world_id"]) == 32
        int(sample["world_id"], 16)
        assert len(sample["content_hash"]) == 64
        int(sample["content_hash"], 16)
        assert sample["source"]["accepted"] is True
        assert sample["source"]["proposal_id"]
        assert sample["prompt"].startswith("[request] world_action")
        assert sample["prompt"].isascii()


def test_completion_carries_the_frozen_payload_bytes(make_archive, tmp_path):
    archive = make_archive(worlds=1, per_world=1)
    out = tmp_path / "out"
    export_dataset(archive, out)
    sample = read_jsonl(out / JSONL_NAME)[0]
    completion = json.loads(sample["completion"])

    assert completion["schema_version"] == 1
    assert completion["intent"] in INTENT_BY_CODE.values()
    assert completion["intent_code"] == INTENT_CODES[completion["intent"]]
    assert len(completion["payload_hex"]) == BEING_ACTION_PAYLOAD_LEN * 2
    decoded = decode_being_action_payload(bytes.fromhex(completion["payload_hex"]))
    assert decoded["being_id"] == completion["being_id"]
    assert decoded["intent"] == completion["intent"]


# --- acceptance filter ------------------------------------------------------


def test_only_accepted_proposals_become_samples(make_archive, tmp_path):
    archive = make_archive(worlds=2, per_world=5, rejected=4)
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)
    samples = read_jsonl(out / JSONL_NAME)

    assert len(samples) == 10, "rejected proposals must not reach the dataset"
    assert all(sample["source"]["accepted"] is True for sample in samples)
    assert manifest["skipped"]["rejected"] == 8
    rejected_ticks = {900, 901, 902, 903}
    assert all(sample["source"]["tick"] not in rejected_ticks for sample in samples)


def test_other_proposal_kinds_are_skipped_and_counted(make_archive, tmp_path):
    archive = make_archive(worlds=1, per_world=4, other_kind=3)
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)
    assert manifest["sample_count"] == 4
    assert manifest["skipped"]["other_kind"] == 3
    assert all(sample["kind"] == "being_action" for sample in read_jsonl(out / JSONL_NAME))


def test_archive_without_accepted_proposals_is_a_data_error(make_archive, tmp_path):
    archive = make_archive(worlds=1, per_world=0, rejected=3)
    with pytest.raises(DataError) as excinfo:
        export_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == "dataset-empty"
    assert excinfo.value.exit_code == 1


def test_missing_archive_is_a_data_error(tmp_path):
    with pytest.raises(DataError) as excinfo:
        export_dataset(tmp_path / "nope", tmp_path / "out")
    assert excinfo.value.code == "archive-missing"


def test_duplicate_sample_id_is_rejected(make_archive, tmp_path):
    world_id = world_id_for(0)
    duplicate = make_record(world_id, tick=100, sequence=0, proposal_id="duplicate")
    archive = make_archive(worlds=1, per_world=1, extra_records={world_id: [duplicate]})
    with pytest.raises(DataError) as excinfo:
        export_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == "sample-id-duplicate"


# --- stability --------------------------------------------------------------


def test_sample_ids_are_unique(make_archive, tmp_path):
    archive = make_archive(worlds=4, per_world=25)
    out = tmp_path / "out"
    export_dataset(archive, out)
    sample_ids = [sample["sample_id"] for sample in read_jsonl(out / JSONL_NAME)]
    assert len(sample_ids) == len(set(sample_ids)) == 100


def test_two_exports_differ_only_in_exported_at(make_archive, tmp_path):
    archive = make_archive(worlds=3, per_world=10)
    first = tmp_path / "first"
    second = tmp_path / "second"
    manifest_a = export_dataset(archive, first)
    manifest_b = export_dataset(archive, second)

    assert (first / JSONL_NAME).read_bytes() == (second / JSONL_NAME).read_bytes()
    assert manifest_a["dataset_hash"] == manifest_b["dataset_hash"]
    manifest_a.pop("exported_at")
    manifest_b.pop("exported_at")
    assert manifest_a == manifest_b


def test_explicit_export_time_makes_the_manifest_reproducible(make_archive, tmp_path):
    archive = make_archive(worlds=2, per_world=5)
    moment = datetime(2026, 11, 16, 8, 30, 37, tzinfo=timezone.utc)
    first = tmp_path / "a"
    second = tmp_path / "b"
    export_dataset(archive, first, now=moment)
    export_dataset(archive, second, now=moment)
    assert (first / MANIFEST_NAME).read_bytes() == (second / MANIFEST_NAME).read_bytes()
    assert json.loads((first / MANIFEST_NAME).read_text(encoding="utf-8"))["exported_at"] == (
        "2026-11-16T08:30:37Z"
    )


def test_dataset_hash_is_sha256_of_the_jsonl(make_archive, tmp_path):
    archive = make_archive(worlds=2, per_world=6)
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)
    assert manifest["dataset_hash"] == hashlib.sha256((out / JSONL_NAME).read_bytes()).hexdigest()
    assert manifest["dataset_hash_algo"] == "sha256:utf8-bytes(sft.jsonl)"


def test_dataset_hash_changes_when_one_sample_changes(make_archive, tmp_path):
    baseline_archive = make_archive(worlds=1, per_world=3, name="baseline-archive")
    baseline = export_dataset(baseline_archive, tmp_path / "baseline")

    world_id = world_id_for(0)
    changed = make_record(
        world_id, tick=777, sequence=7, intent_code=INTENT_CODES["rest"], proposal_id="changed"
    )
    mutated_archive = make_archive(
        worlds=1, per_world=3, extra_records={world_id: [changed]}, name="mutated-archive"
    )
    mutated = export_dataset(mutated_archive, tmp_path / "mutated")

    assert baseline["dataset_hash"] != mutated["dataset_hash"]


# --- split policy -----------------------------------------------------------


def test_split_does_not_cross_worlds(make_archive, tmp_path):
    archive = make_archive(worlds=12, per_world=7)
    out = tmp_path / "out"
    export_dataset(archive, out, eval_every=4)

    by_world: dict[str, set[str]] = {}
    for sample in read_jsonl(out / JSONL_NAME):
        by_world.setdefault(sample["world_id"], set()).add(sample["split"])
    for world_id, splits in by_world.items():
        assert len(splits) == 1, f"world {world_id} straddles train/eval: {splits}"


def test_split_disagrees_with_a_random_split(make_archive, tmp_path):
    """The split is a pure function of the world id, so it is reproducible."""
    archive = make_archive(worlds=8, per_world=2)
    first = tmp_path / "first"
    second = tmp_path / "second"
    export_dataset(archive, first, eval_every=3)
    export_dataset(archive, second, eval_every=3)
    assert (first / JSONL_NAME).read_bytes() == (second / JSONL_NAME).read_bytes()


def test_split_puts_a_minority_of_worlds_in_eval(make_archive, tmp_path):
    archive = make_archive(worlds=40, per_world=2)
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)
    eval_worlds = {
        sample["world_id"] for sample in read_jsonl(out / JSONL_NAME) if sample["split"] == "eval"
    }
    assert 0 < len(eval_worlds) < 40
    assert manifest["eval_every"] == 10


def test_split_falls_back_to_one_eval_world_when_no_hash_qualifies():
    worlds = [world_id_for(index) for index in range(200)]
    quiet = [world for world in worlds if int(hashlib.sha256(world.encode()).hexdigest()[:8], 16) % 9973 != 0]
    selected = quiet[:2]
    splits = assign_splits(selected, eval_every=9973)
    assert sorted(splits.values()) == ["eval", "train"], "an empty eval split must be avoided deterministically"


def test_single_world_corpus_stays_in_train():
    assert assign_splits([world_id_for(0)], eval_every=10) == {world_id_for(0): "train"}


def test_split_for_world_is_stable_and_bucketed():
    world_id = world_id_for(3)
    assert split_for_world(world_id, 10) == split_for_world(world_id, 10)
    assert split_for_world(world_id, 10) in {"train", "eval"}


def test_eval_every_below_two_is_a_usage_error(make_archive, tmp_path):
    archive = make_archive(worlds=1, per_world=1)
    for value in (0, 1, -3):
        with pytest.raises(UsageError) as excinfo:
            export_dataset(archive, tmp_path / f"out{value}", eval_every=value)
        assert excinfo.value.exit_code == 2


# --- manifest provenance ----------------------------------------------------


def test_manifest_records_worlds_and_content_hashes(make_archive, tmp_path):
    world_id = world_id_for(0)
    shared_hash = "ab" * 32
    records = [
        make_record(world_id, tick=500 + index, sequence=index, content_hash=shared_hash)
        for index in range(3)
    ]
    archive = make_archive(worlds=2, per_world=2, extra_records={world_id: records})
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)

    default_world_hashes = {
        hashlib.sha256(world_id.encode("utf-8")).hexdigest(),
        hashlib.sha256(world_id_for(1).encode("utf-8")).hexdigest(),
    }
    assert manifest["worlds"] == sorted([world_id_for(0), world_id_for(1)])
    assert manifest["content_hashes"] == sorted({shared_hash, *default_world_hashes})
    assert manifest["accepted_only"] is True
    assert manifest["kind_counts"] == {"being_action": manifest["sample_count"]}
    assert "sha256(world_id)" in manifest["split_policy"]


# --- payload decoding (frozen layout) ---------------------------------------


def test_payload_decodes_per_the_frozen_layout():
    decoded = decode_being_action_payload(bytes.fromhex(payload_hex(counter=7, intent_code=4)))
    assert decoded["schema_version"] == 1
    assert decoded["intent"] == "socialize"
    assert decoded["intent_code"] == 4
    assert decoded["being_kind"] == 4
    assert int(decoded["being_id"], 16) == (4 << ENTITY_ID_COUNTER_BITS) | 7
    assert decoded["payload_hex"] == payload_hex(counter=7, intent_code=4)


def test_payload_round_trip_matches_itself():
    payload = encode_being_action_payload(f"{((4 << ENTITY_ID_COUNTER_BITS) | 9):032x}", "rest")
    decoded = decode_being_action_payload(payload)
    assert decoded["intent"] == "rest"
    assert decoded["payload_hex"] == payload.hex()


@pytest.mark.parametrize(
    "payload, code",
    [
        (b"", "payload-length"),
        (b"\x01" * 17, "payload-length"),
        (b"\x01" * 19, "payload-length"),
        (bytes([2]) + bytes.fromhex(payload_hex())[1:], "payload-schema"),
        (bytes.fromhex(payload_hex(intent_code=0))[:-1] + b"\x63", "payload-intent"),
        (bytes([1]) + b"\x00" * 16 + bytes([1]), "payload-entity-id"),
        (bytes([1]) + ((4 << ENTITY_ID_COUNTER_BITS) | 1).to_bytes(16, "big") + bytes([11]), "payload-intent"),
        (bytes.fromhex(payload_hex(kind=3, counter=5)), "payload-entity-id"),
        (bytes.fromhex(payload_hex(kind=99, counter=5)), "payload-entity-id"),
    ],
)
def test_payload_decoder_rejects_every_deviation(payload, code):
    with pytest.raises(DataError) as excinfo:
        decode_being_action_payload(payload)
    assert excinfo.value.code == code


def test_encoder_rejects_unknown_intent():
    with pytest.raises(DataError) as excinfo:
        encode_being_action_payload(f"{((4 << ENTITY_ID_COUNTER_BITS) | 1):032x}", "dance")
    assert excinfo.value.code == "payload-intent"


# --- loading a dataset back (used by plan) ----------------------------------


def test_load_dataset_cross_checks_the_manifest(make_archive, tmp_path):
    archive = make_archive(worlds=2, per_world=5)
    out = tmp_path / "out"
    manifest = export_dataset(archive, out)
    summary = load_dataset(out)
    assert summary.sample_count == manifest["sample_count"] == 10
    assert summary.dataset_hash == manifest["dataset_hash"]
    assert summary.split_counts == manifest["split_counts"]
    assert summary.worlds == tuple(manifest["worlds"])


def test_load_dataset_detects_a_tampered_jsonl(make_archive, tmp_path):
    archive = make_archive(worlds=1, per_world=2)
    out = tmp_path / "out"
    export_dataset(archive, out)
    jsonl = out / JSONL_NAME
    rows = jsonl.read_text(encoding="utf-8").splitlines()
    rows[0] = rows[0].replace("forage", "rest")
    jsonl.write_text("\n".join(rows) + "\n", encoding="utf-8")

    with pytest.raises(DataError) as excinfo:
        load_dataset(out)
    assert excinfo.value.code == "manifest-hash-mismatch"


def test_load_dataset_rejects_a_missing_directory(tmp_path):
    with pytest.raises(DataError) as excinfo:
        load_dataset(tmp_path / "absent")
    assert excinfo.value.code == "dataset-missing"


def test_load_dataset_rejects_a_missing_jsonl(tmp_path):
    (tmp_path / "empty").mkdir()
    with pytest.raises(DataError) as excinfo:
        load_dataset(tmp_path / "empty")
    assert excinfo.value.code == "dataset-missing"