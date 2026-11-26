"""SFT dataset export from *accepted* world proposals.

Input (``export --archive <dir>``) is a world-archive directory following the
layout owned by ``world-store`` (``docs/05`` sec. 9.1): one directory per world,
``<world_id>/``, holding at least one ``*.jsonl`` file of proposal records. This
package only *reads* that directory; it never writes into it.

Every JSON object on a line is one proposal record:

.. code-block:: json

    {"proposal_id": "...", "world_id": "<32 hex>", "kind": "being_action",
     "base_tick": 123, "sequence": 7, "accepted": true,
     "content_hash": "<64 hex>",
     "payload_hex": "<36 hex of the frozen 18-byte payload>"}

``payload_hex`` may be replaced by a structured ``payload`` object
(``{"schema_version": 1, "being_id": "<32 hex>", "intent": "forage"}``); both
forms are normalised to the frozen 18-byte ``BeingActionPayload`` layout from
``crates/world-domain/src/proposal.rs`` and decoded by the same validator, so a
record can never sneak in a payload the simulation could not replay.

Output is ``<out>/sft.jsonl`` plus ``<out>/manifest.json`` (contract 4.1).

Design rules that are load bearing:

* only ``accepted == true`` proposals become samples -- a rejected proposal is
  the negative example we explicitly do **not** want to teach;
* ``sample_id`` is ``<world_id>:<tick>:<sequence>``, so exporting the same
  archive twice produces byte-identical files apart from ``exported_at``;
* ``split`` is a pure function of ``world_id``, so one world never straddles
  train/eval (no leakage);
* ``content_hash`` is copied from the proposal, never invented, because it is
  the provenance link back to the content pack that produced the sample.
"""

from __future__ import annotations

import hashlib
import json
import os
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterator

from .errors import DataError, UsageError

# --- frozen wire constants (crates/world-domain/src/proposal.rs) -------------

BEING_ACTION_KIND = "being_action"
BEING_ACTION_SCHEMA_VERSION = 1
BEING_ACTION_PAYLOAD_LEN = 18

ENTITY_ID_COUNTER_BITS = 120
ENTITY_ID_MAX_COUNTER = (1 << ENTITY_ID_COUNTER_BITS) - 1
ENTITY_KIND_COUNT = 11
ENTITY_KIND_BEING = 4

INTENT_BY_CODE = {0: "idle", 1: "forage", 2: "rest", 3: "move", 4: "socialize"}
CODE_BY_INTENT = {name: code for code, name in INTENT_BY_CODE.items()}

# --- dataset file constants -------------------------------------------------

DATASET_SCHEMA_VERSION = 1
MANIFEST_SCHEMA_VERSION = 1
JSONL_NAME = "sft.jsonl"
MANIFEST_NAME = "manifest.json"

DEFAULT_EVAL_EVERY = 10
SPLITS = ("train", "eval")

PROMPT_TEMPLATE = "[request] world_action\nworld_id={world_id}\ntick={tick}\nbeing={being_id}\n"

SAMPLE_KEYS = (
    "schema_version",
    "world_id",
    "sample_id",
    "split",
    "kind",
    "prompt",
    "completion",
    "source",
    "content_hash",
)


# --- payload decoding -------------------------------------------------------


def _hex_text(value: str, *, width: int, field: str, where: str) -> str:
    """Return ``value`` as lowercase hex of exactly ``width`` characters."""
    if not isinstance(value, str):
        raise DataError(f"{where}: {field} must be a string", code="archive-field")
    text = value.strip().lower()
    if len(text) != width:
        raise DataError(
            f"{where}: {field} must be {width} hex characters, found {len(text)}",
            code="archive-field",
        )
    try:
        int(text, 16)
    except ValueError:
        raise DataError(f"{where}: {field} is not hexadecimal", code="archive-field") from None
    return text


def being_id_text(raw: int) -> str:
    """Render a 128-bit entity id the way ``EntityId`` debug/hex form does."""
    return f"{raw:032x}"


def encode_being_action_payload(being_id_hex: str, intent: str | int) -> bytes:
    """Encode the frozen 18-byte payload so records may use the structured form."""
    text = _hex_text(being_id_hex, width=32, field="payload.being_id", where="archive")
    raw = int(text, 16)
    kind_code = raw >> ENTITY_ID_COUNTER_BITS
    counter = raw & ENTITY_ID_MAX_COUNTER
    if counter == 0:
        raise DataError("archive: payload.being_id has a zero counter", code="payload-entity-id")
    if kind_code >= ENTITY_KIND_COUNT:
        raise DataError(
            f"archive: payload.being_id has unknown kind code {kind_code}",
            code="payload-entity-id",
        )
    if kind_code != ENTITY_KIND_BEING:
        raise DataError(
            f"archive: payload.being_id kind code {kind_code} is not a being ({ENTITY_KIND_BEING})",
            code="payload-entity-id",
        )
    if isinstance(intent, str):
        code = CODE_BY_INTENT.get(intent)
        if code is None:
            raise DataError(f"archive: unknown intent {intent!r}", code="payload-intent")
    elif isinstance(intent, bool) or not isinstance(intent, int):
        raise DataError("archive: intent must be a name or a wire code", code="payload-intent")
    else:
        code = intent
        if code not in INTENT_BY_CODE:
            raise DataError(f"archive: unknown intent code {code}", code="payload-intent")
    payload = bytearray(BEING_ACTION_PAYLOAD_LEN)
    payload[0] = BEING_ACTION_SCHEMA_VERSION
    payload[1:17] = raw.to_bytes(16, "big")
    payload[17] = code
    return bytes(payload)


def decode_being_action_payload(payload: bytes) -> dict[str, Any]:
    """Decode the frozen layout, rejecting every deviation instead of guessing.

    Mirrors ``BeingActionPayload::from_bytes``: wrong length, unknown schema
    version, zero counter, unknown kind code and unregistered intent code are
    all refused -- a partially parsed payload is how archives become unreadable.
    """
    if not isinstance(payload, (bytes, bytearray)):
        raise DataError("payload must be bytes", code="payload-length")
    if len(payload) != BEING_ACTION_PAYLOAD_LEN:
        raise DataError(
            f"payload-length: expected {BEING_ACTION_PAYLOAD_LEN} bytes, found {len(payload)}",
            code="payload-length",
        )
    schema_version = payload[0]
    if schema_version != BEING_ACTION_SCHEMA_VERSION:
        raise DataError(
            f"payload-schema: unsupported version {schema_version}, "
            f"expected {BEING_ACTION_SCHEMA_VERSION}",
            code="payload-schema",
        )
    raw = int.from_bytes(payload[1:17], "big")
    kind_code = raw >> ENTITY_ID_COUNTER_BITS
    counter = raw & ENTITY_ID_MAX_COUNTER
    if counter == 0:
        raise DataError("payload-entity-id: zero counter", code="payload-entity-id")
    if kind_code >= ENTITY_KIND_COUNT:
        raise DataError(
            f"payload-entity-id: unknown kind code {kind_code}", code="payload-entity-id"
        )
    if kind_code != ENTITY_KIND_BEING:
        raise DataError(
            f"payload-entity-id: subject kind code {kind_code} is not a being "
            f"({ENTITY_KIND_BEING})",
            code="payload-entity-id",
        )
    intent_code = payload[17]
    intent = INTENT_BY_CODE.get(intent_code)
    if intent is None:
        raise DataError(f"payload-intent: unknown code {intent_code}", code="payload-intent")
    return {
        "schema_version": schema_version,
        "being_id": being_id_text(raw),
        "being_kind": kind_code,
        "intent": intent,
        "intent_code": intent_code,
        "payload_hex": bytes(payload).hex(),
    }


# --- archive reading --------------------------------------------------------


@dataclass(frozen=True)
class ArchiveProposal:
    """One proposal record as read from an archive, already payload-decoded."""

    proposal_id: str
    world_id: str
    tick: int
    sequence: int
    accepted: bool
    content_hash: str
    payload: dict[str, Any]


@dataclass(frozen=True)
class ArchiveScan:
    """Everything the exporter needs to know about one archive directory."""

    proposals: tuple[ArchiveProposal, ...]
    other_kind: int
    file_count: int
    record_count: int
    provenance: dict[str, Any] | None = None


def _require_int(obj: dict[str, Any], key: str, *, where: str, minimum: int = 0) -> int:
    value = obj.get(key)
    if isinstance(value, bool) or not isinstance(value, int):
        raise DataError(f"{where}: {key} must be an integer", code="archive-field")
    if value < minimum:
        raise DataError(f"{where}: {key} must be >= {minimum}", code="archive-field")
    return value


def _parse_record(obj: dict[str, Any], *, where: str) -> ArchiveProposal:
    world_id = _hex_text(obj.get("world_id"), width=32, field="world_id", where=where)
    proposal_id = obj.get("proposal_id")
    if not isinstance(proposal_id, str) or not proposal_id.strip():
        raise DataError(f"{where}: proposal_id must be a non-empty string", code="archive-field")
    accepted = obj.get("accepted")
    if not isinstance(accepted, bool):
        raise DataError(f"{where}: accepted must be a boolean", code="archive-field")
    content_hash = _hex_text(obj.get("content_hash"), width=64, field="content_hash", where=where)
    tick_key = "base_tick" if "base_tick" in obj else "tick"
    tick = _require_int(obj, tick_key, where=where)
    sequence = _require_int(obj, "sequence", where=where)

    if "payload_hex" in obj:
        payload_hex = _hex_text(
            obj.get("payload_hex"), width=BEING_ACTION_PAYLOAD_LEN * 2, field="payload_hex", where=where
        )
        payload = decode_being_action_payload(bytes.fromhex(payload_hex))
    elif isinstance(obj.get("payload"), dict):
        raw_payload = obj["payload"]
        being_hex = raw_payload.get("being_id")
        intent: Any = raw_payload.get("intent", raw_payload.get("intent_code"))
        payload = decode_being_action_payload(encode_being_action_payload(being_hex, intent))
    else:
        raise DataError(f"{where}: payload_hex or payload is required", code="archive-field")

    return ArchiveProposal(
        proposal_id=proposal_id.strip(),
        world_id=world_id,
        tick=tick,
        sequence=sequence,
        accepted=accepted,
        content_hash=content_hash,
        payload=payload,
    )


def iter_archive_proposals(archive_dir: Path) -> Iterator[tuple[ArchiveProposal | None, str]]:
    """Yield ``(proposal_or_None, where)`` for every record; ``None`` = other kind.

    Reading is streaming so a large archive is never held twice in memory.
    """
    files = sorted(path for path in archive_dir.rglob("*.jsonl") if path.is_file())
    for path in files:
        with path.open("r", encoding="utf-8") as handle:
            for lineno, line in enumerate(handle, start=1):
                text = line.strip()
                if not text:
                    continue
                where = f"{path.name}:{lineno}"
                try:
                    obj = json.loads(text)
                except json.JSONDecodeError as exc:
                    raise DataError(
                        f"{where}: malformed JSON: {exc.msg}", code="archive-json"
                    ) from None
                if not isinstance(obj, dict):
                    raise DataError(f"{where}: record must be a JSON object", code="archive-field")
                if obj.get("kind") != BEING_ACTION_KIND:
                    yield None, where
                    continue
                yield _parse_record(obj, where=where), where


# --- 构造数据的机器可读标记 ---------------------------------------------------

#: fixture 目录里的来源标记文件。**没有它**的目录一律被当成「声称自己是真的」。
FIXTURE_PROVENANCE_NAME = "PROVENANCE.json"

#: 标记文件必须逐字携带的键。少一个就是不完整，不完整就当没写。
FIXTURE_PROVENANCE_KEYS = ("synthetic", "reason", "generated_by")


def read_fixture_provenance(directory: Path) -> dict[str, Any] | None:
    """读 `PROVENANCE.json`；没有这个文件时返回 `None`（= 声称是真数据）。

    这个函数**故意不做宽容解析**：一个写了却写坏的标记比没有标记更危险，
    因为它会被当成「已标注」。所以 JSON 坏了、缺键、`synthetic` 不是布尔值，
    三种情况一律抛 :class:`DataError`，而不是退回 `None`。
    """
    path = Path(directory) / FIXTURE_PROVENANCE_NAME
    if not path.is_file():
        return None
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise DataError(
            f"{FIXTURE_PROVENANCE_NAME}: malformed JSON: {exc.msg}", code="fixture-provenance"
        ) from None
    if not isinstance(document, dict):
        raise DataError(
            f"{FIXTURE_PROVENANCE_NAME}: must be a JSON object", code="fixture-provenance"
        )
    missing = [key for key in FIXTURE_PROVENANCE_KEYS if key not in document]
    if missing:
        raise DataError(
            f"{FIXTURE_PROVENANCE_NAME}: missing keys {missing}", code="fixture-provenance"
        )
    if not isinstance(document["synthetic"], bool):
        raise DataError(
            f"{FIXTURE_PROVENANCE_NAME}: synthetic must be true or false, found "
            f"{document['synthetic']!r}",
            code="fixture-provenance",
        )
    return document


def assert_not_synthetic(
    provenance: dict[str, Any] | None,
    *,
    where: str,
    purpose: str,
    allow_synthetic: bool = False,
) -> None:
    """把一个被标成构造数据的输入**挡在门外**，而不是静默接受。

    `purpose` 说明调用方拿这份数据要干什么（导出数据集 / 做计划 / 出测评）。
    报错信息里带上它，读者才知道是哪条路径拒绝的。

    `allow_synthetic=True` 是**显式**放行，只给测试用：测试要拿 fixture 打读取端，
    却又不想让 fixture 流进任何真实产物。调用方必须自己写下这个参数，
    所以它不是「静默接受」——默认路径永远拒绝。
    """
    if allow_synthetic or provenance is None or not provenance.get("synthetic"):
        return
    raise DataError(
        f"{where}: 这是构造数据（{FIXTURE_PROVENANCE_NAME} 里 synthetic=true，"
        f" 原因：{provenance.get('reason')}），不能用来{purpose}；"
        "要跑真数据请指向真实世界归档，而不是 fixture",
        code="synthetic-input",
    )


def read_archive(archive_dir: Path) -> ArchiveScan:
    """Read every proposal record of one archive directory."""
    archive_dir = Path(archive_dir)
    if not archive_dir.is_dir():
        raise DataError(f"archive-missing: {archive_dir} is not a directory", code="archive-missing")
    files = [path for path in archive_dir.rglob("*.jsonl") if path.is_file()]
    if not files:
        raise DataError(
            f"archive-empty: no *.jsonl proposal journal under {archive_dir}",
            code="archive-empty",
        )
    proposals: list[ArchiveProposal] = []
    other_kind = 0
    records = 0
    for proposal, _where in iter_archive_proposals(archive_dir):
        records += 1
        if proposal is None:
            other_kind += 1
        else:
            proposals.append(proposal)
    return ArchiveScan(
        proposals=tuple(proposals),
        other_kind=other_kind,
        file_count=len(files),
        record_count=records,
        provenance=read_fixture_provenance(archive_dir),
    )


# --- split policy -----------------------------------------------------------


def world_split_bucket(world_id: str) -> str:
    """First 8 hex characters of ``sha256(world_id)``; the split is a pure function."""
    return hashlib.sha256(world_id.encode("utf-8")).hexdigest()[:8]


def split_for_world(world_id: str, eval_every: int = DEFAULT_EVAL_EVERY) -> str:
    """``eval`` when the world hash lands on bucket 0 modulo ``eval_every``."""
    if eval_every < 2:
        raise UsageError("eval-every: must be an integer >= 2", code="eval-every")
    return "eval" if int(world_split_bucket(world_id), 16) % eval_every == 0 else "train"


def assign_splits(world_ids: list[str] | tuple[str, ...], eval_every: int = DEFAULT_EVAL_EVERY) -> dict[str, str]:
    """Assign every world to exactly one split.

    The hash decides; the fallback is only there so a two-world corpus does not
    silently ship an empty eval split. It is deterministic (smallest full hash
    wins), which keeps "same archive -> same dataset" true.
    """
    if eval_every < 2:
        raise UsageError("eval-every: must be an integer >= 2", code="eval-every")
    worlds = sorted(set(world_ids))
    splits = {world: split_for_world(world, eval_every) for world in worlds}
    if len(worlds) > 1 and all(split == "train" for split in splits.values()):
        chosen = min(worlds, key=lambda world: hashlib.sha256(world.encode("utf-8")).hexdigest())
        splits[chosen] = "eval"
    return splits


# --- sample construction ----------------------------------------------------


def render_prompt(proposal: ArchiveProposal) -> str:
    """Deterministic ASCII prompt describing the request the model must answer."""
    return PROMPT_TEMPLATE.format(
        world_id=proposal.world_id,
        tick=proposal.tick,
        being_id=proposal.payload["being_id"],
    )


def render_completion(proposal: ArchiveProposal) -> str:
    """Deterministic completion: the frozen payload, both structured and on the wire.

    Keeping ``payload_hex`` in the completion is deliberate -- the frozen
    contract is byte layout, so the model learns the bytes rather than a
    serializer's opinion of them.
    """
    payload = proposal.payload
    body = {
        "schema_version": payload["schema_version"],
        "being_id": payload["being_id"],
        "intent": payload["intent"],
        "intent_code": payload["intent_code"],
        "payload_hex": payload["payload_hex"],
    }
    return json.dumps(body, ensure_ascii=True, separators=(",", ":"))


def build_sample(proposal: ArchiveProposal, split: str) -> dict[str, Any]:
    """Build one jsonl record in the exact field order frozen by contract 4.1."""
    return {
        "schema_version": DATASET_SCHEMA_VERSION,
        "world_id": proposal.world_id,
        "sample_id": f"{proposal.world_id}:{proposal.tick}:{proposal.sequence}",
        "split": split,
        "kind": BEING_ACTION_KIND,
        "prompt": render_prompt(proposal),
        "completion": render_completion(proposal),
        "source": {
            "tick": proposal.tick,
            "sequence": proposal.sequence,
            "proposal_id": proposal.proposal_id,
            "accepted": True,
        },
        "content_hash": proposal.content_hash,
    }


# --- export -----------------------------------------------------------------


def _utc_stamp(now: datetime | None) -> str:
    moment = now or datetime.now(timezone.utc)
    return moment.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _write_atomic(path: Path, data: bytes) -> None:
    """Write through a sibling temp file, then replace.

    ``docs/10`` sec. 7: never assume POSIX rename semantics; ``os.replace`` is
    atomic on one volume on Windows too, which is why the temp file is a sibling.
    """
    tmp = path.with_name(path.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(data)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, path)


def export_dataset(
    archive_dir: Path | str,
    out_dir: Path | str,
    *,
    eval_every: int = DEFAULT_EVAL_EVERY,
    now: datetime | None = None,
    allow_synthetic: bool = False,
) -> dict[str, Any]:
    """Export ``<out>/sft.jsonl`` + ``<out>/manifest.json``; return the manifest.

    ``allow_synthetic=True`` 只给测试用：它显式承认「我知道这是构造数据」。
    默认 False 时，带 ``PROVENANCE.json`` 且 ``synthetic=true`` 的归档会被拒绝。
    """
    if isinstance(eval_every, bool) or not isinstance(eval_every, int):
        raise UsageError("eval-every: must be an integer >= 2", code="eval-every")
    if eval_every < 2:
        raise UsageError("eval-every: must be an integer >= 2", code="eval-every")

    archive_path = Path(archive_dir)
    out_path = Path(out_dir)
    archive = read_archive(archive_path)
    # 构造数据只能用来测代码路径，不能被当成训练语料导出。
    assert_not_synthetic(
        archive.provenance,
        where=str(archive_path),
        purpose="导出 SFT 数据集",
        allow_synthetic=allow_synthetic,
    )

    accepted = [proposal for proposal in archive.proposals if proposal.accepted]
    rejected = len(archive.proposals) - len(accepted)
    if not accepted:
        raise DataError(
            "dataset-empty: the archive has no accepted being_action proposal",
            code="dataset-empty",
        )

    splits = assign_splits([proposal.world_id for proposal in accepted], eval_every)
    ordered = sorted(
        accepted,
        key=lambda proposal: (proposal.world_id, proposal.tick, proposal.sequence, proposal.proposal_id),
    )

    samples: list[dict[str, Any]] = []
    seen: set[str] = set()
    for proposal in ordered:
        sample = build_sample(proposal, splits[proposal.world_id])
        sample_id = sample["sample_id"]
        if sample_id in seen:
            raise DataError(
                f"sample-id-duplicate: {sample_id} appears more than once; "
                "sample_id must be unique and stable",
                code="sample-id-duplicate",
            )
        seen.add(sample_id)
        samples.append(sample)

    lines = "".join(
        json.dumps(sample, ensure_ascii=True, separators=(",", ":")) + "\n" for sample in samples
    )
    jsonl_bytes = lines.encode("utf-8")
    dataset_hash = hashlib.sha256(jsonl_bytes).hexdigest()

    split_counts = {name: 0 for name in SPLITS}
    for sample in samples:
        split_counts[sample["split"]] += 1

    manifest: dict[str, Any] = {
        "schema_version": MANIFEST_SCHEMA_VERSION,
        "exported_at": _utc_stamp(now),
        "dataset_hash": dataset_hash,
        "dataset_hash_algo": "sha256:utf8-bytes(sft.jsonl)",
        "jsonl": JSONL_NAME,
        "sample_count": len(samples),
        "split_counts": split_counts,
        "kind_counts": {BEING_ACTION_KIND: len(samples)},
        "worlds": sorted({sample["world_id"] for sample in samples}),
        "content_hashes": sorted({sample["content_hash"] for sample in samples}),
        "eval_every": eval_every,
        "split_policy": (
            "eval when int(sha256(world_id)[:8],16) % eval_every == 0; "
            "deterministic fallback: smallest full sha256 world becomes eval when "
            "no world qualifies and more than one world exists"
        ),
        "accepted_only": True,
        "skipped": {"rejected": rejected, "other_kind": archive.other_kind},
        "source_files": archive.file_count,
        "source_records": archive.record_count,
    }

    out_path.mkdir(parents=True, exist_ok=True)
    _write_atomic(out_path / JSONL_NAME, jsonl_bytes)
    manifest_bytes = (json.dumps(manifest, ensure_ascii=True, indent=2) + "\n").encode("utf-8")
    _write_atomic(out_path / MANIFEST_NAME, manifest_bytes)
    return manifest


# --- dataset loading (read-only, used by plan) ------------------------------


@dataclass(frozen=True)
class DatasetSummary:
    """What ``plan`` is allowed to know about a dataset directory."""

    path: Path
    sample_count: int
    split_counts: dict[str, int]
    dataset_hash: str
    worlds: tuple[str, ...]
    content_hashes: tuple[str, ...]
    manifest: dict[str, Any]


def _validate_sample_record(sample: Any, *, where: str) -> str:
    if not isinstance(sample, dict):
        raise DataError(f"{where}: sample must be a JSON object", code="dataset-field")
    missing = [key for key in SAMPLE_KEYS if key not in sample]
    if missing:
        raise DataError(f"{where}: missing fields {missing}", code="dataset-field")
    if sample["schema_version"] != DATASET_SCHEMA_VERSION:
        raise DataError(f"{where}: unsupported schema_version", code="dataset-schema")
    if sample["split"] not in SPLITS:
        raise DataError(f"{where}: split must be one of {SPLITS}", code="dataset-field")
    return str(sample["sample_id"])


def load_dataset(dataset_dir: Path | str) -> DatasetSummary:
    """Read and cross-check a dataset directory without writing anything."""
    path = Path(dataset_dir)
    if not path.is_dir():
        raise DataError(f"dataset-missing: {path} is not a directory", code="dataset-missing")
    jsonl_path = path / JSONL_NAME
    if not jsonl_path.is_file():
        raise DataError(f"dataset-missing: {jsonl_path} does not exist", code="dataset-missing")

    raw = jsonl_path.read_bytes()
    dataset_hash = hashlib.sha256(raw).hexdigest()
    samples: list[dict[str, Any]] = []
    seen: set[str] = set()
    for lineno, line in enumerate(raw.decode("utf-8").splitlines(), start=1):
        if not line.strip():
            continue
        where = f"{JSONL_NAME}:{lineno}"
        try:
            sample = json.loads(line)
        except json.JSONDecodeError as exc:
            raise DataError(f"{where}: malformed JSON: {exc.msg}", code="dataset-json") from None
        sample_id = _validate_sample_record(sample, where=where)
        if sample_id in seen:
            raise DataError(f"{where}: duplicate sample_id {sample_id}", code="sample-id-duplicate")
        seen.add(sample_id)
        samples.append(sample)

    split_counts = {name: 0 for name in SPLITS}
    for sample in samples:
        split_counts[sample["split"]] += 1

    manifest_path = path / MANIFEST_NAME
    manifest: dict[str, Any] = {}
    if manifest_path.is_file():
        try:
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            raise DataError(f"{MANIFEST_NAME}: malformed JSON: {exc.msg}", code="manifest-json") from None
        if not isinstance(manifest, dict):
            raise DataError(f"{MANIFEST_NAME}: must be a JSON object", code="manifest-json")
        if manifest.get("dataset_hash") != dataset_hash:
            raise DataError(
                "manifest-hash-mismatch: manifest dataset_hash does not match sft.jsonl; "
                "the file was edited after export",
                code="manifest-hash-mismatch",
            )
        if manifest.get("sample_count") != len(samples):
            raise DataError(
                "manifest-count-mismatch: manifest sample_count does not match sft.jsonl",
                code="manifest-count-mismatch",
            )
        if manifest.get("split_counts") != split_counts:
            raise DataError(
                "manifest-count-mismatch: manifest split_counts does not match sft.jsonl",
                code="manifest-count-mismatch",
            )

    return DatasetSummary(
        path=path,
        sample_count=len(samples),
        split_counts=split_counts,
        dataset_hash=dataset_hash,
        worlds=tuple(sorted({str(sample["world_id"]) for sample in samples})),
        content_hashes=tuple(sorted({str(sample["content_hash"]) for sample in samples})),
        manifest=manifest,
    )