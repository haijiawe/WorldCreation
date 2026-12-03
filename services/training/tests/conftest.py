"""Shared fixtures: a synthetic world archive whose payloads follow the frozen layout.

Nothing here touches the real repository archives -- they do not exist yet in this
stage of the project, so every test builds its own archive under ``tmp_path``.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

import pytest

INTENT_CODES = {"idle": 0, "forage": 1, "rest": 2, "move": 3, "socialize": 4}
ENTITY_KIND_BEING = 4
ENTITY_ID_COUNTER_BITS = 120


def world_id_for(index: int) -> str:
    """Deterministic 32-hex world id with a well-spread hash bucket."""
    return hashlib.sha256(f"world-{index}".encode("utf-8")).hexdigest()[:32]


def payload_hex(
    counter: int = 1,
    intent_code: int = INTENT_CODES["forage"],
    *,
    kind: int = ENTITY_KIND_BEING,
    schema: int = 1,
) -> str:
    """Encode the frozen 18-byte being_action payload (proposal.rs)."""
    raw = (kind << ENTITY_ID_COUNTER_BITS) | counter
    data = bytes([schema]) + raw.to_bytes(16, "big") + bytes([intent_code])
    return data.hex()


def make_record(
    world_id: str,
    *,
    tick: int = 100,
    sequence: int = 0,
    intent_code: int = INTENT_CODES["forage"],
    accepted: bool = True,
    proposal_id: str | None = None,
    content_hash: str | None = None,
    counter: int = 1,
) -> dict:
    """One proposal journal line, in the shape ``dataset.read_archive`` accepts."""
    return {
        "proposal_id": proposal_id or f"{world_id[:8]}-{tick}-{sequence}",
        "world_id": world_id,
        "kind": "being_action",
        "base_tick": tick,
        "sequence": sequence,
        "accepted": accepted,
        "content_hash": content_hash or hashlib.sha256(world_id.encode("utf-8")).hexdigest(),
        "payload_hex": payload_hex(counter=counter, intent_code=intent_code),
    }


def write_archive(root: Path, records_by_world: dict[str, list[dict]]) -> Path:
    """Write ``<root>/worlds/<world_id>/proposals.jsonl`` for each world."""
    for world_id, records in records_by_world.items():
        world_dir = root / "worlds" / world_id
        world_dir.mkdir(parents=True, exist_ok=True)
        with (world_dir / "proposals.jsonl").open("w", encoding="utf-8") as handle:
            for record in records:
                handle.write(json.dumps(record, ensure_ascii=True) + "\n")
    return root


@pytest.fixture
def make_archive(tmp_path: Path):
    """Factory: build a synthetic archive directory.

    ``worlds * per_world`` accepted records, plus ``rejected`` rejected ones per
    world, plus optional ``extra_records`` (a dict world_id -> list of records).
    """

    def _make(
        *,
        worlds: int = 3,
        per_world: int = 10,
        rejected: int = 0,
        extra_records: dict[str, list[dict]] | None = None,
        other_kind: int = 0,
        name: str = "archive",
    ) -> Path:
        root = tmp_path / name
        records_by_world: dict[str, list[dict]] = {}
        for world_index in range(worlds):
            world_id = world_id_for(world_index)
            records = [
                make_record(
                    world_id,
                    tick=100 + sample,
                    sequence=sample,
                    intent_code=sample % 5,
                )
                for sample in range(per_world)
            ]
            for rejected_index in range(rejected):
                records.append(
                    make_record(
                        world_id,
                        tick=900 + rejected_index,
                        sequence=rejected_index,
                        accepted=False,
                    )
                )
            for _ in range(other_kind):
                records.append(
                    {
                        "proposal_id": f"other-{world_id[:8]}",
                        "world_id": world_id,
                        "kind": "world_event",
                        "payload_hex": payload_hex(),
                    }
                )
            if extra_records and world_id in extra_records:
                records.extend(extra_records[world_id])
            records_by_world[world_id] = records
        return write_archive(root, records_by_world)

    return _make


@pytest.fixture
def exported_dataset(tmp_path: Path, make_archive):
    """Factory: build an archive, export it, return ``(dataset_dir, manifest)``."""

    def _make(*, worlds: int = 3, per_world: int = 40, rejected: int = 0, name: str = "dataset"):
        archive = make_archive(worlds=worlds, per_world=per_world, rejected=rejected)
        from worldcreation_training.dataset import export_dataset

        dataset_dir = tmp_path / name
        manifest = export_dataset(archive, dataset_dir)
        return dataset_dir, manifest

    return _make


# --- hand-built datasets (report/config slice) ------------------------------
#
# ``export_dataset`` cannot express the pathologies the report must measure --
# one world in both splits, one prompt repeated three times, a 9000-character
# completion. These helpers write a dataset directory directly, hashing
# ``sft.jsonl`` exactly the way ``export_dataset`` does, so ``load_dataset``
# accepts it and the fixtures stay honest.


def make_sample(
    world_id: str,
    index: int = 0,
    *,
    split: str = "train",
    prompt: str = "prompt",
    completion: str = "completion",
    kind: str = "being_action",
    content_hash: str | None = None,
    sample_id: str | None = None,
) -> dict:
    """One ``sft.jsonl`` line with every field ``SAMPLE_KEYS`` requires."""
    return {
        "schema_version": 1,
        "world_id": world_id,
        "sample_id": sample_id or f"{world_id[:8]}-{split}-{index}",
        "split": split,
        "kind": kind,
        "prompt": prompt,
        "completion": completion,
        "source": "proposal_journal",
        "content_hash": content_hash
        or hashlib.sha256(f"{world_id}-{index}".encode("utf-8")).hexdigest(),
    }


def write_dataset(
    root: Path,
    samples: list[dict],
    *,
    manifest: bool = True,
    extra_manifest: dict | None = None,
) -> Path:
    """Write ``<root>/sft.jsonl`` (+ ``manifest.json``) matching ``export_dataset``."""
    import json as _json

    root.mkdir(parents=True, exist_ok=True)
    lines = "".join(
        _json.dumps(sample, ensure_ascii=True, separators=(",", ":")) + "\n" for sample in samples
    )
    raw = lines.encode("utf-8")
    (root / "sft.jsonl").write_bytes(raw)

    split_counts = {"train": 0, "eval": 0}
    for sample in samples:
        split_counts[sample["split"]] += 1
    kind_counts: dict[str, int] = {}
    for sample in samples:
        kind_counts[sample["kind"]] = kind_counts.get(sample["kind"], 0) + 1
    document = {
        "schema_version": 1,
        "exported_at": "2026-11-16T00:00:00Z",
        "dataset_hash": hashlib.sha256(raw).hexdigest(),
        "dataset_hash_algo": "sha256:utf8-bytes(sft.jsonl)",
        "jsonl": "sft.jsonl",
        "sample_count": len(samples),
        "split_counts": split_counts,
        "kind_counts": kind_counts,
        "worlds": sorted({sample["world_id"] for sample in samples}),
        "content_hashes": sorted({sample["content_hash"] for sample in samples}),
        "eval_every": 10,
        "split_policy": "hand-built fixture",
        "accepted_only": True,
        "skipped": {"rejected": 0, "other_kind": 0},
        "source_files": 1,
        "source_records": len(samples),
    }
    if extra_manifest:
        document.update(extra_manifest)
    if manifest:
        (root / "manifest.json").write_text(
            _json.dumps(document, ensure_ascii=True, indent=2) + "\n", encoding="utf-8"
        )
    return root


@pytest.fixture
def dataset_factory(tmp_path: Path):
    """Factory: ``dataset_factory(samples, name=..., manifest=..., extra_manifest=...)``."""

    def _make(
        samples: list[dict],
        *,
        name: str = "dataset",
        manifest: bool = True,
        extra_manifest: dict | None = None,
    ) -> Path:
        return write_dataset(
            tmp_path / name, samples, manifest=manifest, extra_manifest=extra_manifest
        )

    return _make


# --- growth journal fixtures (JOB-0034, CAP-080) -----------------------------
#
# The growth journal format is *this slice's* definition (no world-store spec
# exists yet); the fixtures build it exactly the way ``growth.read_growth_archive``
# reads it, so a reader can diff the shape against the module docstring.

GROWTH_BEING_NAME = "沈墨白"
GROWTH_PLACE_NAME = "青石镇"
GROWTH_WORLD_NAME = "苍梧界"
GROWTH_EMAIL = "shen.mobai@example.com"
GROWTH_URL = "https://example.com/beings/shenmobai"
GROWTH_PATH = "D:\\workspace\\notes\\secret.txt"
GROWTH_SECRET = "sk-live-ABCDEFGH12345678"
GROWTH_HEX_ID = "0123456789abcdef0123456789abcdef"


def growth_being_id(counter: int) -> str:
    """Well-formed 128-bit being id: entity kind 4 in the high bits."""
    return f"{((ENTITY_KIND_BEING << ENTITY_ID_COUNTER_BITS) | counter):032x}"


def growth_world_id(index: int) -> str:
    """Deterministic 32-hex world id, distinct from ``world_id_for``."""
    return hashlib.sha256(f"growth-world-{index}".encode("utf-8")).hexdigest()[:32]


def leaky_conversation(
    *,
    event_id: str = "g-conv-1",
    world_id: str | None = None,
    tick: int = 100,
    sequence: int = 0,
    being_id: str | None = None,
    quality: float = 0.62,
    system: str | None = None,
    user: str | None = None,
    assistant: str | None = None,
    extra: dict | None = None,
) -> dict:
    """One conversation growth event whose text carries every redaction target."""
    payload = {
        "system": (
            f"你是{GROWTH_BEING_NAME}，性格沉静。你住在{GROWTH_PLACE_NAME}。"
            if system is None
            else system
        ),
        "user": (
            f"{GROWTH_BEING_NAME}，你还记得{GROWTH_PLACE_NAME}的北门吗？写信到 {GROWTH_EMAIL}"
            if user is None
            else user
        ),
        "assistant": (
            f"记得。{GROWTH_PLACE_NAME}的北门三年前塌过。见 {GROWTH_URL} 或 {GROWTH_PATH}"
            if assistant is None
            else assistant
        ),
        "quality": quality,
    }
    if extra:
        payload.update(extra)
    return {
        "event_id": event_id,
        "world_id": growth_world_id(0) if world_id is None else world_id,
        "kind": "being_growth",
        "tick": tick,
        "sequence": sequence,
        "being_id": growth_being_id(1) if being_id is None else being_id,
        "event": "conversation",
        "payload": payload,
    }


def leaky_reflection(
    *,
    event_id: str = "g-refl-1",
    world_id: str | None = None,
    tick: int = 100,
    sequence: int = 1,
    being_id: str | None = None,
    level: int = 3,
    experience: int = 1200,
    summary: str | None = None,
    trigger: str | None = None,
) -> dict:
    """One reflection growth event (also leaky, but with a different allowlist)."""
    return {
        "event_id": event_id,
        "world_id": growth_world_id(0) if world_id is None else world_id,
        "kind": "being_growth",
        "tick": tick,
        "sequence": sequence,
        "being_id": growth_being_id(1) if being_id is None else being_id,
        "event": "reflection",
        "payload": {
            "summary": (
                f"{GROWTH_BEING_NAME}觉得自己在{GROWTH_PLACE_NAME}的这些年，"
                f"已经不再害怕{GROWTH_HEX_ID}。联系 {GROWTH_EMAIL}"
                if summary is None
                else summary
            ),
            "trigger": (
                f"{GROWTH_BEING_NAME}独自站在{GROWTH_PLACE_NAME}的城墙上"
                if trigger is None
                else trigger
            ),
            "level": level,
            "experience": experience,
        },
    }


def growth_names_document(
    world_ids: list[str],
    *,
    being_names: tuple[str, ...] = (GROWTH_BEING_NAME,),
    place_names: tuple[str, ...] = (GROWTH_PLACE_NAME,),
    world_name: str = GROWTH_WORLD_NAME,
) -> dict:
    """``names.json``: the identifier dictionary redaction needs (and nothing else)."""
    return {
        "schema_version": 1,
        "worlds": {
            world_id: {
                "being_names": list(being_names),
                "place_names": list(place_names),
                "world_name": world_name,
            }
            for world_id in world_ids
        },
    }


def write_growth_archive(
    root: Path,
    records_by_world: dict[str, list[dict]],
    *,
    names: dict | None = None,
) -> Path:
    """Write ``<root>/worlds/<world_id>/growth.jsonl`` (+ optional ``names.json``)."""
    root.mkdir(parents=True, exist_ok=True)
    for world_id, records in records_by_world.items():
        directory = root / "worlds" / world_id
        directory.mkdir(parents=True, exist_ok=True)
        body = "".join(
            json.dumps(record, ensure_ascii=True, separators=(",", ":")) + "\n"
            for record in records
        )
        (directory / "growth.jsonl").write_text(body, encoding="utf-8")
    if names is not None:
        (root / "names.json").write_text(
            json.dumps(names, ensure_ascii=True, indent=2) + "\n", encoding="utf-8"
        )
    return root


@pytest.fixture
def make_growth_archive(tmp_path: Path):
    """Factory: a two-world growth journal with one conversation + reflection each."""

    def _make(
        *,
        worlds: int = 2,
        per_world: int = 1,
        name: str = "growth",
        identifiers: bool = True,
        extra_records: dict[str, list[dict]] | None = None,
        with_reflection: bool = True,
    ) -> Path:
        records_by_world: dict[str, list[dict]] = {}
        for index in range(worlds):
            world_id = growth_world_id(index)
            records: list[dict] = []
            for step in range(per_world):
                records.append(
                    leaky_conversation(
                        event_id=f"conv-{index}-{step}",
                        world_id=world_id,
                        tick=100 + step,
                        being_id=growth_being_id(index + 1),
                    )
                )
                if with_reflection:
                    records.append(
                        leaky_reflection(
                            event_id=f"refl-{index}-{step}",
                            world_id=world_id,
                            tick=100 + step,
                            being_id=growth_being_id(index + 1),
                        )
                    )
            records_by_world[world_id] = records
        if extra_records:
            for world_id, records in extra_records.items():
                records_by_world.setdefault(world_id, []).extend(records)
        names = (
            growth_names_document(list(records_by_world)) if identifiers else None
        )
        return write_growth_archive(tmp_path / name, records_by_world, names=names)

    return _make


@pytest.fixture
def growth_export(tmp_path: Path, make_growth_archive):
    """Export the default growth journal once and hand back archive/dataset/manifest."""
    from worldcreation_training.growth import export_growth_dataset

    archive = make_growth_archive()
    dataset = tmp_path / "growth-dataset"
    manifest = export_growth_dataset(archive, dataset)
    return {"archive": archive, "dataset": dataset, "manifest": manifest}
