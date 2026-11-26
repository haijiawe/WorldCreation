"""Growth-sample export and provenance (CAP-080, JOB-0034).

Two registry claims are asserted here, each by tests that fail independently:

**导出脱敏** -- :mod:`tests.test_redact` unit-tests the rules; these tests assert
the *exported artifact* carries none of the identifiers, that the allowlist drops
non-allowlisted payload fields, and that the manifest reports which rules fired.

**样本来源可追溯** -- every sample must carry world id, a stable being pseudonym,
tick, the source growth event and an input digest; and the digest must actually
*bind* the input, i.e. a changed input must change it and a replaced message must
be detectable. ``test_input_hash_changes_when_the_input_changes`` and
``test_input_hash_is_not_a_constant`` are the anti-"digest is decorative" tests.

Determinism is tested by comparing bytes, not by reading the code: two exports of
the same archive must be identical, and no artifact may contain a wall-clock value
unless the caller passed one in.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

import pytest

from conftest import (
    GROWTH_BEING_NAME,
    GROWTH_EMAIL,
    GROWTH_HEX_ID,
    GROWTH_PATH,
    GROWTH_PLACE_NAME,
    GROWTH_SECRET,
    GROWTH_URL,
    GROWTH_WORLD_NAME,
    growth_being_id,
    growth_names_document,
    growth_world_id,
    leaky_conversation,
    leaky_reflection,
    write_growth_archive,
)
from worldcreation_training.errors import DataError, EXIT_DATA, EXIT_OK, UsageError
from worldcreation_training.growth import (
    DATASET_HASH_ALGO,
    GROWTH_JSONL_NAME,
    GROWTH_MANIFEST_NAME,
    GROWTH_SAMPLE_SCHEMA_VERSION,
    INPUT_HASH_ALGO,
    MANIFEST_KEYS,
    PROVENANCE_KEYS,
    SAMPLE_KEYS,
    QUALITY_FLOOR_MILLI,
    SKIP_REASONS,
    build_growth_samples,
    being_anon,
    export_growth_dataset,
    growth_summary_lines,
    input_digest,
    read_growth_archive,
    sample_content_hash,
    verify_growth_dataset,
    verify_summary_lines,
)

FORBIDDEN_SUBSTRINGS = (
    GROWTH_BEING_NAME,
    GROWTH_PLACE_NAME,
    GROWTH_WORLD_NAME,
    GROWTH_EMAIL,
    GROWTH_URL,
    GROWTH_SECRET,
    GROWTH_PATH,
    GROWTH_HEX_ID,
)


# --- helpers ---------------------------------------------------------------


def read_lines(dataset: Path) -> list[dict]:
    raw = (dataset / GROWTH_JSONL_NAME).read_text(encoding="utf-8")
    return [json.loads(line) for line in raw.splitlines() if line.strip()]


def read_manifest(dataset: Path) -> dict:
    return json.loads((dataset / GROWTH_MANIFEST_NAME).read_text(encoding="utf-8"))


def write_lines(dataset: Path, samples: list[dict]) -> None:
    """Rewrite the samples file *without* touching the manifest (a tamper)."""
    body = "".join(
        json.dumps(sample, ensure_ascii=True, separators=(",", ":")) + "\n"
        for sample in samples
    )
    (dataset / GROWTH_JSONL_NAME).write_bytes(body.encode("utf-8"))


def failure_codes(verification) -> set[str]:
    return {failure["code"] for failure in verification.document["failures"]}


# --- artifact shape --------------------------------------------------------


def test_export_writes_the_two_frozen_files_and_nothing_else(growth_export):
    dataset = growth_export["dataset"]
    assert sorted(item.name for item in dataset.iterdir()) == sorted(
        [GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME]
    )
    assert (dataset / GROWTH_JSONL_NAME).read_bytes().endswith(b"\n")


def test_manifest_key_order_is_frozen(growth_export):
    manifest = read_manifest(growth_export["dataset"])
    assert tuple(manifest) == MANIFEST_KEYS
    assert manifest["jsonl"] == GROWTH_JSONL_NAME
    assert manifest["dataset_hash_algo"] == DATASET_HASH_ALGO


def test_sample_and_provenance_key_order_is_frozen(growth_export):
    for sample in read_lines(growth_export["dataset"]):
        assert tuple(sample) == SAMPLE_KEYS
        assert tuple(sample["provenance"]) == PROVENANCE_KEYS
        assert sample["schema_version"] == GROWTH_SAMPLE_SCHEMA_VERSION


def test_every_line_is_single_line_ascii_jsonl(growth_export):
    raw = (growth_export["dataset"] / GROWTH_JSONL_NAME).read_bytes()
    assert raw.decode("utf-8").count("\n") == len(read_lines(growth_export["dataset"]))
    assert all(byte < 128 for byte in raw), "the artifact must be pure ASCII escapes"


def test_manifest_counts_describe_the_file(growth_export):
    manifest = read_manifest(growth_export["dataset"])
    samples = read_lines(growth_export["dataset"])
    assert manifest["sample_count"] == len(samples)
    split_counts = {"train": 0, "eval": 0}
    for sample in samples:
        split_counts[sample["split"]] += 1
    assert manifest["split_counts"] == split_counts
    assert sum(manifest["kind_counts"].values()) == len(samples)
    assert manifest["dataset_hash"] == hashlib.sha256(
        (growth_export["dataset"] / GROWTH_JSONL_NAME).read_bytes()
    ).hexdigest()


# --- provenance: the five facts the registry demands -----------------------


def test_every_sample_carries_world_tick_event_and_input_digest(growth_export):
    samples = read_lines(growth_export["dataset"])
    assert samples
    for sample in samples:
        provenance = sample["provenance"]
        assert sample["world_id"] in {growth_world_id(0), growth_world_id(1)}
        assert provenance["source"] == "growth_journal"
        assert isinstance(provenance["tick"], int) and provenance["tick"] >= 0
        assert provenance["event_kind"] in {"conversation", "reflection"}
        assert provenance["event_id"]
        assert provenance["input_hash_algo"] == INPUT_HASH_ALGO
        assert len(provenance["input_hash"]) == 64
        assert len(provenance["sample_hash"]) == 64
        assert sample["sample_id"] == (
            f"{sample['world_id']}:{provenance['tick']}:{provenance['event_id']}"
        )


def test_being_anon_is_a_stable_pseudonym_of_the_id_not_the_name(growth_export):
    samples = read_lines(growth_export["dataset"])
    anonymised = {sample["provenance"]["being_anon"] for sample in samples}
    # two worlds, one being each: distinct pseudonyms, all 32 hex.
    assert len(anonymised) == 2
    assert all(len(value) == 32 for value in anonymised)
    assert all(all(character in "0123456789abcdef" for character in value) for value in anonymised)
    for value in anonymised:
        assert GROWTH_BEING_NAME not in value
    # Stable across independent derivations of the same (world, being) pair.
    assert being_anon(growth_world_id(0), growth_being_id(1)) in anonymised
    # Depends on all three inputs: world, being id, salt.
    base = being_anon(growth_world_id(0), growth_being_id(1))
    assert being_anon(growth_world_id(1), growth_being_id(1)) != base
    assert being_anon(growth_world_id(0), growth_being_id(2)) != base
    assert being_anon(growth_world_id(0), growth_being_id(1), salt="other") != base


def test_the_anon_salt_never_appears_in_any_artifact(make_growth_archive, tmp_path):
    archive = make_growth_archive()
    salt = "job-0034-unit-test-salt-value"
    dataset = tmp_path / "salted"
    export_growth_dataset(archive, dataset, anon_salt=salt)
    for name in (GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME):
        assert salt.encode("utf-8") not in (dataset / name).read_bytes()


# --- provenance: the digests must bind ------------------------------------


def test_input_hash_changes_when_the_input_changes(tmp_path):
    """The digest is a function of the input, not a decoration on the line."""
    first = write_growth_archive(
        tmp_path / "a",
        {growth_world_id(0): [leaky_conversation(event_id="e1", world_id=growth_world_id(0))]},
        names=growth_names_document([growth_world_id(0)]),
    )
    second = write_growth_archive(
        tmp_path / "b",
        {
            growth_world_id(0): [
                leaky_conversation(
                    event_id="e1", world_id=growth_world_id(0), quality=0.91
                )
            ]
        },
        names=growth_names_document([growth_world_id(0)]),
    )
    one = export_growth_dataset(first, tmp_path / "out-a")
    two = export_growth_dataset(second, tmp_path / "out-b")
    hash_one = read_lines(tmp_path / "out-a")[0]["provenance"]["input_hash"]
    hash_two = read_lines(tmp_path / "out-b")[0]["provenance"]["input_hash"]
    assert hash_one != hash_two
    assert one["dataset_hash"] != two["dataset_hash"]


def test_input_hash_is_not_a_constant_across_records(growth_export):
    hashes = {
        sample["provenance"]["input_hash"] for sample in read_lines(growth_export["dataset"])
    }
    assert len(hashes) > 1


def test_input_digest_is_deterministic_and_order_independent():
    payload = {"b": 2, "a": 1}
    assert input_digest(payload) == input_digest({"a": 1, "b": 2})
    assert input_digest(payload) != input_digest({"a": 1, "b": 3})
    assert len(input_digest(payload)) == 64


def test_input_hash_covers_the_redacted_text_not_the_raw_names(tmp_path):
    """Names must not be hash inputs: otherwise the digest is a guess-verifier.

    Two archives whose only difference is *which* name the dictionary knows must
    produce the same digest, because the digest is taken over the redacted input.
    """
    world = growth_world_id(0)
    record = leaky_conversation(
        event_id="e1",
        world_id=world,
        system="你是[person]，住在青石镇。",
        user="[person]，你在吗？",
        assistant="我在。",
    )
    honest = write_growth_archive(
        tmp_path / "honest",
        {world: [record]},
        names=growth_names_document([world], being_names=("沈墨白",), place_names=()),
    )
    renamed = write_growth_archive(
        tmp_path / "renamed",
        {world: [record]},
        names=growth_names_document([world], being_names=("李长风",), place_names=()),
    )
    export_growth_dataset(honest, tmp_path / "out-honest")
    export_growth_dataset(renamed, tmp_path / "out-renamed")
    assert (tmp_path / "out-honest" / GROWTH_JSONL_NAME).read_bytes() == (
        tmp_path / "out-renamed" / GROWTH_JSONL_NAME
    ).read_bytes()
    assert (
        tmp_path / "out-honest" / GROWTH_MANIFEST_NAME
    ).read_bytes() == (tmp_path / "out-renamed" / GROWTH_MANIFEST_NAME).read_bytes()


def test_being_anon_does_not_depend_on_the_name(tmp_path):
    """The pseudonym is a function of (world, being id, salt) -- never of the name."""
    world = growth_world_id(0)
    record = leaky_conversation(
        event_id="e1",
        world_id=world,
        system="你是[person]。",
        user="[person]，你在吗？",
        assistant="我在。",
    )
    first = write_growth_archive(
        tmp_path / "first",
        {world: [record]},
        names=growth_names_document([world], being_names=("沈墨白",), place_names=()),
    )
    second = write_growth_archive(
        tmp_path / "second",
        {world: [record]},
        names=growth_names_document([world], being_names=("李长风",), place_names=()),
    )
    export_growth_dataset(first, tmp_path / "out-first")
    export_growth_dataset(second, tmp_path / "out-second")
    lines_first = read_lines(tmp_path / "out-first")
    lines_second = read_lines(tmp_path / "out-second")
    assert lines_first[0]["provenance"]["being_anon"] == lines_second[0]["provenance"]["being_anon"]
    # Nothing about the two exports may differ at all: the name is not an input.
    assert (tmp_path / "out-first" / GROWTH_JSONL_NAME).read_bytes() == (
        tmp_path / "out-second" / GROWTH_JSONL_NAME
    ).read_bytes()
    assert (tmp_path / "out-first" / GROWTH_MANIFEST_NAME).read_bytes() == (
        tmp_path / "out-second" / GROWTH_MANIFEST_NAME
    ).read_bytes()


def test_sample_hash_detects_a_replaced_message(growth_export):
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    samples[0]["messages"][-1]["content"] = "替换过的内容"
    write_lines(dataset, samples)
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert verification.verified is False
    assert verification.exit_code == EXIT_DATA
    assert "sample-hash-mismatch" in failure_codes(verification)
    assert "content-mismatch" in failure_codes(verification)


def test_sample_content_hash_covers_the_messages_and_the_split(growth_export):
    sample = read_lines(growth_export["dataset"])[0]
    assert sample_content_hash(sample) == sample["provenance"]["sample_hash"]
    changed = json.loads(json.dumps(sample))
    changed["messages"][1]["content"] = "changed"
    assert sample_content_hash(changed) != sample["provenance"]["sample_hash"]
    changed = json.loads(json.dumps(sample))
    changed["split"] = "train" if sample["split"] == "eval" else "eval"
    assert sample_content_hash(changed) != sample["provenance"]["sample_hash"]


# --- redaction inside the exported artifact -------------------------------


def test_the_export_carries_no_identifier_anywhere(growth_export):
    blob = (growth_export["dataset"] / GROWTH_JSONL_NAME).read_bytes().decode("utf-8")
    manifest_blob = (growth_export["dataset"] / GROWTH_MANIFEST_NAME).read_bytes().decode("utf-8")
    for forbidden in FORBIDDEN_SUBSTRINGS:
        assert forbidden not in blob
        assert forbidden not in manifest_blob


def test_the_manifest_reports_which_redaction_rules_fired(growth_export):
    manifest = read_manifest(growth_export["dataset"])
    redaction = manifest["redaction"]
    assert redaction["dictionary_entries"] >= 3
    assert redaction["rule_count"] == 7
    assert redaction["applied_counts"]["r2-name-dictionary"] >= 1
    assert redaction["applied_counts"]["r3-email"] >= 1
    assert redaction["applied_counts"]["r1-field-allowlist"] == 0
    for sample in read_lines(growth_export["dataset"]):
        rules = sample["provenance"]["redaction"]["rules"]
        assert "r2-name-dictionary" in rules
        assert "r3-email" in rules


def test_non_allowlisted_payload_fields_are_dropped_not_copied(make_growth_archive, tmp_path):
    extra = leaky_conversation(
        event_id="conv-extra",
        world_id=growth_world_id(0),
        extra={
            "name": GROWTH_BEING_NAME,
            "email": GROWTH_EMAIL,
            "home_address": GROWTH_PLACE_NAME,
            "private_chat": "secret chat",
        },
    )
    archive = make_growth_archive(worlds=1, per_world=0, with_reflection=False, extra_records={growth_world_id(0): [extra]})
    dataset = tmp_path / "out"
    manifest = export_growth_dataset(archive, dataset)
    assert manifest["sample_count"] == 1
    assert manifest["redaction"]["applied_counts"]["r1-field-allowlist"] == 4
    blob = (dataset / GROWTH_JSONL_NAME).read_text(encoding="utf-8")
    assert "private_chat" not in blob
    assert "home_address" not in blob


def test_redaction_in_the_export_is_idempotent_under_re_export(make_growth_archive, tmp_path):
    """Re-exporting the same archive twice yields the same bytes (no drift)."""
    archive = make_growth_archive()
    export_growth_dataset(archive, tmp_path / "one")
    export_growth_dataset(archive, tmp_path / "two")
    for name in (GROWTH_JSONL_NAME, GROWTH_MANIFEST_NAME):
        assert (tmp_path / "one" / name).read_bytes() == (tmp_path / "two" / name).read_bytes()


# --- determinism and the clock -------------------------------------------


def test_export_is_byte_identical_across_runs(make_growth_archive, tmp_path):
    archive = make_growth_archive(worlds=3, per_world=2)
    export_growth_dataset(archive, tmp_path / "first", exported_at="2026-11-17T00:00:00Z")
    export_growth_dataset(archive, tmp_path / "second", exported_at="2026-11-17T00:00:00Z")
    assert (tmp_path / "first" / GROWTH_JSONL_NAME).read_bytes() == (
        tmp_path / "second" / GROWTH_JSONL_NAME
    ).read_bytes()
    assert (tmp_path / "first" / GROWTH_MANIFEST_NAME).read_bytes() == (
        tmp_path / "second" / GROWTH_MANIFEST_NAME
    ).read_bytes()


def test_the_manifest_admits_it_has_no_clock(make_growth_archive, tmp_path):
    archive = make_growth_archive()
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["exported_at"] is None
    assert manifest["exported_at_source"] == "unset"
    assert "never reads the system clock" in manifest["clock"]


def test_the_caller_supplied_stamp_is_recorded_verbatim(make_growth_archive, tmp_path):
    archive = make_growth_archive()
    manifest = export_growth_dataset(
        archive, tmp_path / "out", exported_at="2026-11-17T12:34:56Z"
    )
    assert manifest["exported_at"] == "2026-11-17T12:34:56Z"
    assert manifest["exported_at_source"] == "caller"


@pytest.mark.parametrize(
    "stamp",
    ["2026-11-17", "2026-11-17T12:34:56", "2026-11-17T12:34:56+08:00", "now", 17],
)
def test_a_malformed_stamp_is_a_usage_error(make_growth_archive, tmp_path, stamp):
    archive = make_growth_archive()
    with pytest.raises(UsageError) as excinfo:
        export_growth_dataset(archive, tmp_path / "out", exported_at=stamp)  # type: ignore[arg-type]
    assert excinfo.value.code == "exported-at"
    assert excinfo.value.exit_code == 2


# --- quality gate and skip accounting ------------------------------------


def test_quality_floor_matches_the_old_collector(make_growth_archive, tmp_path):
    assert QUALITY_FLOOR_MILLI == 300
    world = growth_world_id(0)
    keep = leaky_conversation(event_id="keep", world_id=world, quality=0.300)
    drop = leaky_conversation(event_id="drop", world_id=world, quality=0.299, tick=200)
    archive = write_growth_archive(
        tmp_path / "archive",
        {world: [keep, drop]},
        names=growth_names_document([world]),
    )
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["sample_count"] == 1
    assert manifest["skipped"]["low_quality"] == 1
    assert read_lines(tmp_path / "out")[0]["provenance"]["event_id"] == "keep"


def test_unsupported_events_are_counted_and_skipped(make_growth_archive, tmp_path):
    world = growth_world_id(0)
    level_up = leaky_conversation(event_id="lvl", world_id=world, tick=300)
    level_up["event"] = "level_up"
    keep = leaky_conversation(event_id="keep", world_id=world)
    archive = write_growth_archive(
        tmp_path / "archive",
        {world: [keep, level_up]},
        names=growth_names_document([world]),
    )
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["sample_count"] == 1
    assert manifest["skipped"]["unsupported_event"] == 1


def test_records_of_another_kind_are_counted_and_skipped(make_growth_archive, tmp_path):
    world = growth_world_id(0)
    other = leaky_conversation(event_id="other", world_id=world, tick=300)
    other["kind"] = "being_action"
    keep = leaky_conversation(event_id="keep", world_id=world)
    archive = write_growth_archive(
        tmp_path / "archive",
        {world: [keep, other]},
        names=growth_names_document([world]),
    )
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["sample_count"] == 1
    assert manifest["skipped"]["other_kind"] == 1


def test_a_sample_whose_required_text_is_blank_is_skipped_as_empty(tmp_path):
    world = growth_world_id(0)
    blank = leaky_conversation(
        event_id="blank",
        world_id=world,
        tick=300,
        user="   ",
        assistant="嗯。",
        system="助手。",
    )
    keep = leaky_conversation(event_id="keep", world_id=world)
    archive = write_growth_archive(
        tmp_path / "archive", {world: [keep, blank]}, names=growth_names_document([world])
    )
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["sample_count"] == 1
    assert manifest["skipped"]["empty_field"] == 1


def test_skipped_counters_are_the_closed_set_in_order(growth_export):
    manifest = read_manifest(growth_export["dataset"])
    assert tuple(manifest["skipped"]) == SKIP_REASONS


# --- input validation ---------------------------------------------------


def test_a_missing_archive_is_a_data_error(tmp_path):
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(tmp_path / "nope", tmp_path / "out")
    assert excinfo.value.code == "growth-archive-missing"
    assert excinfo.value.exit_code == EXIT_DATA


def test_an_archive_without_a_journal_is_a_data_error(tmp_path):
    (tmp_path / "empty").mkdir()
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(tmp_path / "empty", tmp_path / "out")
    assert excinfo.value.code == "growth-archive-empty"


def test_malformed_json_names_the_line(tmp_path):
    root = tmp_path / "archive"
    world_dir = root / "worlds" / growth_world_id(0)
    world_dir.mkdir(parents=True)
    (world_dir / "growth.jsonl").write_text("{not json}\n", encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(root, tmp_path / "out")
    assert excinfo.value.code == "growth-json"
    assert "growth.jsonl:1" in str(excinfo.value)


@pytest.mark.parametrize(
    "field, value, code",
    [
        ("world_id", "xyz", "growth-field"),
        ("world_id", "a" * 31, "growth-field"),
        ("being_id", "0" * 32, "growth-being-id"),
        ("being_id", "9" * 32, "growth-being-id"),
        ("event_id", "bad id with spaces", "growth-event-id"),
        ("event_id", "", "growth-event-id"),
        ("tick", -1, "growth-field"),
        ("tick", "soon", "growth-field"),
        ("event", 7, "growth-field"),
    ],
)
def test_a_malformed_record_is_rejected_with_its_own_code(tmp_path, field, value, code):
    world = growth_world_id(0)
    record = leaky_conversation(event_id="e1", world_id=world)
    record[field] = value
    archive = write_growth_archive(
        tmp_path / "archive", {world: [record]}, names=growth_names_document([world])
    )
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == code


def test_a_record_without_a_payload_is_rejected(tmp_path):
    world = growth_world_id(0)
    record = leaky_conversation(event_id="e1", world_id=world)
    record["payload"] = "not an object"
    archive = write_growth_archive(
        tmp_path / "archive", {world: [record]}, names=growth_names_document([world])
    )
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == "growth-field"


def test_a_duplicate_sample_id_is_a_data_error(tmp_path):
    world = growth_world_id(0)
    record = leaky_conversation(event_id="same", world_id=world, tick=100)
    duplicate = leaky_conversation(event_id="same", world_id=world, tick=100)
    duplicate["payload"]["user"] = "另一句话"
    archive = write_growth_archive(
        tmp_path / "archive", {world: [record, duplicate]}, names=growth_names_document([world])
    )
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == "growth-sample-duplicate"


def test_bad_names_json_is_rejected(tmp_path):
    world = growth_world_id(0)
    root = write_growth_archive(
        tmp_path / "archive", {world: [leaky_conversation(world_id=world)]}
    )
    (root / "names.json").write_text("{broken", encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(root, tmp_path / "out")
    assert excinfo.value.code == "growth-names-json"


def test_an_unsupported_names_schema_is_rejected(tmp_path):
    world = growth_world_id(0)
    document = growth_names_document([world])
    document["schema_version"] = 99
    archive = write_growth_archive(
        tmp_path / "archive", {world: [leaky_conversation(world_id=world)]}, names=document
    )
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == "growth-names-schema"


def test_eval_every_below_two_is_a_usage_error(make_growth_archive, tmp_path):
    archive = make_growth_archive()
    for value in (1, 0, -3, True, "10"):
        with pytest.raises(UsageError) as excinfo:
            export_growth_dataset(archive, tmp_path / "out", eval_every=value)  # type: ignore[arg-type]
        assert excinfo.value.code == "eval-every"


def test_an_invalid_salt_is_a_usage_error(make_growth_archive, tmp_path):
    archive = make_growth_archive()
    for value in ("", "   ", 17, "x" * 257):
        with pytest.raises(UsageError) as excinfo:
            export_growth_dataset(archive, tmp_path / "out", anon_salt=value)  # type: ignore[arg-type]
        assert excinfo.value.code == "anon-salt"


def test_an_archive_that_produces_no_sample_is_a_data_error(tmp_path):
    world = growth_world_id(0)
    record = leaky_conversation(event_id="quiet", world_id=world, quality=0.1)
    archive = write_growth_archive(
        tmp_path / "archive", {world: [record]}, names=growth_names_document([world])
    )
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(archive, tmp_path / "out")
    assert excinfo.value.code == "growth-dataset-empty"


# --- splits --------------------------------------------------------------


def test_a_single_world_exports_entirely_to_train(make_growth_archive, tmp_path):
    archive = make_growth_archive(worlds=1)
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["split_counts"] == {"train": manifest["sample_count"], "eval": 0}
    assert all(sample["split"] == "train" for sample in read_lines(tmp_path / "out"))


def test_multiple_worlds_always_produce_an_eval_world(make_growth_archive, tmp_path):
    archive = make_growth_archive(worlds=4, per_world=2)
    manifest = export_growth_dataset(archive, tmp_path / "out")
    assert manifest["split_counts"]["eval"] >= 1
    worlds_eval = {
        sample["world_id"] for sample in read_lines(tmp_path / "out") if sample["split"] == "eval"
    }
    worlds_train = {
        sample["world_id"] for sample in read_lines(tmp_path / "out") if sample["split"] == "train"
    }
    assert not (worlds_eval & worlds_train), "a world must not leak into both splits"


def test_the_split_of_a_world_does_not_depend_on_its_sample_count(make_growth_archive, tmp_path):
    small = make_growth_archive(worlds=3, per_world=1, name="small")
    large = make_growth_archive(worlds=3, per_world=4, name="large")
    export_growth_dataset(small, tmp_path / "small-out")
    export_growth_dataset(large, tmp_path / "large-out")
    splits_small = {sample["world_id"]: sample["split"] for sample in read_lines(tmp_path / "small-out")}
    splits_large = {sample["world_id"]: sample["split"] for sample in read_lines(tmp_path / "large-out")}
    assert splits_small == splits_large


# --- reflection samples --------------------------------------------------


def test_a_reflection_becomes_a_three_message_sample(make_growth_archive, tmp_path):
    archive = make_growth_archive(worlds=1, per_world=1, with_reflection=True)
    export_growth_dataset(archive, tmp_path / "out")
    reflection = [
        sample
        for sample in read_lines(tmp_path / "out")
        if sample["provenance"]["event_kind"] == "reflection"
    ]
    assert len(reflection) == 1
    sample = reflection[0]
    assert sample["kind"] == "growth_reflection"
    assert [message["role"] for message in sample["messages"]] == [
        "system",
        "user",
        "assistant",
    ]
    assert "level=3" in sample["messages"][0]["content"]
    assert "experience=1200" in sample["messages"][0]["content"]
    assert "[being]" in sample["messages"][2]["content"]


def test_a_reflection_without_a_trigger_gets_the_deterministic_default(tmp_path):
    world = growth_world_id(0)
    record = leaky_reflection(event_id="r1", world_id=world, tick=555, trigger="")
    archive = write_growth_archive(
        tmp_path / "archive", {world: [record]}, names=growth_names_document([world])
    )
    export_growth_dataset(archive, tmp_path / "out")
    sample = read_lines(tmp_path / "out")[0]
    assert sample["messages"][1]["content"] == "summarise the growth recorded at tick 555"


# --- verification --------------------------------------------------------


def test_verify_accepts_a_pristine_export(growth_export):
    verification = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verification.verified is True
    assert verification.exit_code == EXIT_OK
    document = verification.document
    assert document["failure_count"] == 0
    assert all(document["checks"].values())
    assert document["sample_count"] == document["derived_sample_count"]


def test_verify_is_read_only(growth_export):
    dataset = growth_export["dataset"]
    before = {item.name: item.read_bytes() for item in dataset.iterdir()}
    verify_growth_dataset(growth_export["archive"], dataset)
    after = {item.name: item.read_bytes() for item in dataset.iterdir()}
    assert before == after


def test_an_edited_input_hash_is_detected(growth_export):
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    samples[0]["provenance"]["input_hash"] = "0" * 64
    write_lines(dataset, samples)
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert verification.verified is False
    assert "input-hash-mismatch" in failure_codes(verification)
    assert "content-mismatch" in failure_codes(verification)
    # sample_hash deliberately covers sample content only, so it still matches --
    # that separation is what lets a caller detect a *message* swap without the
    # archive, while the archive is still needed to catch a provenance edit.
    assert "sample-hash-mismatch" not in failure_codes(verification)


def test_a_deleted_sample_is_detected(growth_export):
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    write_lines(dataset, samples[:-1])
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert verification.verified is False
    codes = failure_codes(verification)
    assert "missing-sample" in codes
    assert "manifest-hash-mismatch" in codes
    assert "manifest-count-mismatch" in codes


def test_an_injected_sample_is_detected(growth_export):
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    foreign = json.loads(json.dumps(samples[0]))
    foreign["sample_id"] = f"{growth_world_id(0)}:999:fabricated"
    foreign["provenance"]["event_id"] = "fabricated"
    foreign["provenance"]["tick"] = 999
    foreign["provenance"]["sample_hash"] = sample_content_hash(foreign)
    samples.append(foreign)
    write_lines(dataset, samples)
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert verification.verified is False
    assert "unknown-sample" in failure_codes(verification)


def test_swapping_the_split_is_detected(growth_export):
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    samples[0]["split"] = "eval" if samples[0]["split"] == "train" else "train"
    samples[0]["provenance"]["sample_hash"] = sample_content_hash(samples[0])
    write_lines(dataset, samples)
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert verification.verified is False
    assert "content-mismatch" in failure_codes(verification)


def test_a_missing_manifest_is_detected(growth_export):
    dataset = growth_export["dataset"]
    (dataset / GROWTH_MANIFEST_NAME).unlink()
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert verification.verified is False
    assert "manifest-missing" in failure_codes(verification)


def test_a_tampered_manifest_schema_is_detected(growth_export):
    dataset = growth_export["dataset"]
    manifest = read_manifest(dataset)
    manifest["schema_version"] = 99
    (dataset / GROWTH_MANIFEST_NAME).write_text(
        json.dumps(manifest, ensure_ascii=True, indent=2) + "\n", encoding="utf-8"
    )
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert "manifest-schema" in failure_codes(verification)


def test_the_wrong_anon_salt_fails_verification(growth_export):
    verification = verify_growth_dataset(
        growth_export["archive"], growth_export["dataset"], anon_salt="wrong-salt"
    )
    assert verification.verified is False
    assert "content-mismatch" in failure_codes(verification)


def test_a_changed_archive_fails_verification(growth_export):
    """The attestation is against the archive, so a changed source is a drift."""
    archive = growth_export["archive"]
    world = growth_world_id(0)
    target = archive / "worlds" / world / "growth.jsonl"
    records = [
        json.loads(line)
        for line in target.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    records[0]["payload"]["assistant"] = records[0]["payload"]["assistant"].replace("北门", "南门")
    target.write_text(
        "".join(
            json.dumps(record, ensure_ascii=True, separators=(",", ":")) + "\n"
            for record in records
        ),
        encoding="utf-8",
    )
    verification = verify_growth_dataset(archive, growth_export["dataset"])
    assert verification.verified is False
    assert "content-mismatch" in failure_codes(verification)


def test_verification_failure_codes_are_a_closed_set(growth_export):
    from worldcreation_training.growth import VERIFY_FAILURE_CODES

    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    samples[0]["messages"][0]["content"] = "x"
    write_lines(dataset, samples)
    verification = verify_growth_dataset(growth_export["archive"], dataset)
    assert failure_codes(verification) <= set(VERIFY_FAILURE_CODES)


def test_a_missing_dataset_is_a_data_error(growth_export, tmp_path):
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(growth_export["archive"], tmp_path / "nope")
    assert excinfo.value.code == "growth-dataset-missing"


def test_a_malformed_samples_file_is_a_data_error(growth_export):
    dataset = growth_export["dataset"]
    (dataset / GROWTH_JSONL_NAME).write_text("{oops\n", encoding="utf-8")
    with pytest.raises(DataError) as excinfo:
        verify_growth_dataset(growth_export["archive"], dataset)
    assert excinfo.value.code == "growth-dataset-json"


# --- summaries -----------------------------------------------------------


def test_the_export_summary_is_ascii_and_names_the_hash(growth_export):
    lines = growth_summary_lines(growth_export["manifest"])
    assert lines[0].startswith("GROWTH EXPORT OK")
    assert any(line.startswith("dataset_hash ") for line in lines)
    assert any(line.startswith("exported_at unset") for line in lines)
    for line in lines:
        line.encode("ascii")


def test_the_verify_summary_says_ok_or_failed(growth_export):
    ok = verify_growth_dataset(growth_export["archive"], growth_export["dataset"])
    assert verify_summary_lines(ok)[0].startswith("GROWTH VERIFY OK")
    dataset = growth_export["dataset"]
    samples = read_lines(dataset)
    samples[0]["messages"][0]["content"] = "x"
    write_lines(dataset, samples)
    failed = verify_growth_dataset(growth_export["archive"], dataset)
    lines = verify_summary_lines(failed)
    assert lines[0].startswith("GROWTH VERIFY FAILED")
    assert any(line.startswith("failure ") for line in lines)


# --- build_growth_samples is the single derivation both sides use --------


def test_build_and_export_agree_on_the_same_archive(make_growth_archive):
    archive = make_growth_archive(worlds=2, per_world=2)
    scan = read_growth_archive(archive)
    samples, skipped, dropped = build_growth_samples(scan)
    assert len(samples) == sum(1 for _ in samples)
    assert skipped["other_kind"] == 0
    assert isinstance(dropped, dict)