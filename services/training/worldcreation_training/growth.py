"""Growth records -> redacted SFT samples with verifiable provenance (CAP-080).

The registry row for CAP-080 is ``成长记录与训练数据收集`` and the two acceptance
facts it names are *导出脱敏* (the export is redacted) and *样本来源可追溯* (a
sample's origin is traceable). This module implements the training-service half of
that row: a growth journal produced by the simulation becomes a samples file plus
a manifest, and a second command re-derives the export from the journal to prove
nothing was swapped in after the fact.

Input: a growth archive directory
---------------------------------

Every ``*.jsonl`` below ``--archive`` is scanned recursively; one JSON object per
line is one growth event::

    {"event_id": "g-0001", "world_id": "<32 hex>", "kind": "being_growth",
     "tick": 120, "sequence": 4, "being_id": "<32 hex>",
     "event": "conversation",
     "payload": {"system": "...", "user": "...", "assistant": "...", "quality": 0.62}}

``event`` is one of :data:`GROWTH_EVENTS`. A ``reflection`` payload carries
``{"summary", "trigger", "level", "experience"}`` instead. An optional
``<archive>/names.json`` (and an optional per-record ``identifiers`` object)
supplies the redaction dictionary::

    {"schema_version": 1,
     "worlds": {"<32 hex>": {"being_names": ["…"], "place_names": ["…"],
                             "world_name": "…"}}}

Records whose ``kind`` is not ``being_growth`` are counted in
``manifest.skipped.other_kind``. Events this slice cannot honestly turn into
supervised text (``level_up``, ``trait_evolution``: they carry numbers, not
language) are counted in ``skipped.unsupported_event`` instead of being padded
with invented completions.

Output: ``<out>/growth_samples.jsonl`` + ``<out>/growth_manifest.json``
-----------------------------------------------------------------------

This is deliberately a **separate** dataset directory from ``dataset.py``'s
``sft.jsonl``: contract 4.1 froze that line shape and this slice must not widen a
frozen seam. Every line has the fixed key order of :data:`SAMPLE_KEYS`; the
``provenance`` block is what makes a sample traceable:

* ``world_id`` -- which world the event belongs to;
* ``being_anon`` -- ``sha256("wc-growth-1|<world_id>|<being_id>|<salt>")[:32]``:
  a stable pseudonym of the 128-bit being id, computed from the **id**, never from
  the name, so it is not a guess-verifier for a name;
* ``tick`` and ``sequence`` -- where in the world's logical time it happened;
* ``event_id``/``event_kind`` -- which growth event produced it;
* ``source_file``/``source_line`` -- where that event sits in the journal;
* ``input_hash`` -- SHA-256 over the canonical JSON of the *redacted generation
  input* (event identity + the exact text that was fed to the sample builder);
* ``sample_hash`` -- SHA-256 over the canonical JSON of the sample's own content
  (``schema_version``/``world_id``/``sample_id``/``split``/``kind``/``messages``).

Why the input digest is over the redacted input: hashing the raw text (name
included) would turn the digest into a dictionary-attack verifier -- enumerate
names, recompute, compare. Hashing what was actually fed to the builder keeps
"proves the sample matches its source" true without smuggling identity back in.

Memory
------

Verification streams both sides. The exported file is read in fixed-size binary
chunks and hashed byte for byte as it goes; the re-derived samples are not held in
memory at all. They are written into a scratch SQLite index (standard library,
``sqlite3``) keyed by ``sample_id``, because a world's split is only known once
every world has been seen and because an index is what makes the join independent
of row order. Peak memory is one chunk, one raw line, one index batch and the set
of world ids -- never the size of either file -- so a 2 GiB journal verifies on a
machine that could not hold it. The cost is paid in disk (under one dataset's
worth, in a private directory under the system temp dir, removed afterwards, also
when verification raises) and in two passes over the inputs.

Tamper evidence
---------------

``verify_growth_dataset`` re-derives the entire samples file from the archive and
compares it byte for byte, and independently recomputes both digests from the
exported line. Replacing a message, a tick or an input digest therefore fails for
two independent reasons. The honest limit is stated in the README: an attacker who
can rewrite the archive *and* the export consistently is outside this check --
that needs signed exports, which this slice does not do.

Determinism
-----------

No clock (``exported_at`` is a caller value and is ``null`` when the caller did
not assert one), no randomness, no environment lookup. Two exports of the same
archive with the same salt are byte-identical, manifest included.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import sqlite3
import tempfile
from contextlib import closing
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import IO, Any, Iterator

from .dataset import (
    DEFAULT_EVAL_EVERY,
    ENTITY_ID_COUNTER_BITS,
    ENTITY_ID_MAX_COUNTER,
    ENTITY_KIND_BEING,
    SPLITS,
    assign_splits,
    assert_not_synthetic,
    read_fixture_provenance,
)
from .errors import EXIT_DATA, EXIT_OK, DataError, UsageError
from .redact import REDACTION_RULES, RedactionDictionary, redact_fields

# --- input format (design decision; see README "Growth archive input") ------

GROWTH_KIND = "being_growth"
GROWTH_SCHEMA_VERSION = 1
GROWTH_NAMES_NAME = "names.json"
GROWTH_EVENT_CONVERSATION = "conversation"
GROWTH_EVENT_REFLECTION = "reflection"
GROWTH_EVENTS: tuple[str, ...] = (GROWTH_EVENT_CONVERSATION, GROWTH_EVENT_REFLECTION)

SAMPLE_KIND_BY_EVENT: dict[str, str] = {
    GROWTH_EVENT_CONVERSATION: "growth_conversation",
    GROWTH_EVENT_REFLECTION: "growth_reflection",
}
GROWTH_SAMPLE_KINDS: tuple[str, ...] = tuple(sorted(SAMPLE_KIND_BY_EVENT.values()))

#: Payload field allowlist (redaction rule R1). Any other key -- a name, an
#: address, a phone number -- is never read, so it can never reach the export.
PAYLOAD_ALLOWLIST: dict[str, tuple[str, ...]] = {
    GROWTH_EVENT_CONVERSATION: ("system", "user", "assistant", "quality"),
    GROWTH_EVENT_REFLECTION: ("summary", "trigger", "level", "experience"),
}

#: Same floor as the old ``TrainingDataCollector.exportTrainingData`` (quality >=
#: 0.3). Kept as integer milli-units so the comparison cannot drift in a float.
QUALITY_FLOOR_MILLI = 300

#: Events the exporter must count and skip rather than fabricate text for.
UNSUPPORTED_EVENTS: tuple[str, ...] = ("level_up", "trait_evolution", "self_summary")

#: Closed set of skip counters, in the frozen order they are reported.
SKIP_REASONS: tuple[str, ...] = (
    "other_kind",
    "unsupported_event",
    "low_quality",
    "empty_field",
)

# --- output format (this slice's frozen seam) -------------------------------

GROWTH_JSONL_NAME = "growth_samples.jsonl"
GROWTH_MANIFEST_NAME = "growth_manifest.json"
GROWTH_SAMPLE_SCHEMA_VERSION = 1
GROWTH_MANIFEST_SCHEMA_VERSION = 1

INPUT_HASH_ALGO = "sha256:canonical-json(growth-input)"
SAMPLE_HASH_ALGO = (
    "sha256:canonical-json({schema_version,world_id,sample_id,split,kind,messages})"
)
DATASET_HASH_ALGO = "sha256:utf8-bytes(growth_samples.jsonl)"

#: Default pseudonym salt. It is *domain separation, not a secret*: the
#: irreversibility of the export rests on names being dropped, not on this value.
DEFAULT_ANON_SALT = "worldcreation-growth-pseudonym-v1"
ANON_SCHEME = (
    "sha256('wc-growth-1|' + world_id + '|' + being_id + '|' + salt)[:32]; "
    "salt is caller input, never written to any artifact"
)

SPLIT_POLICY = (
    "eval when int(sha256(world_id)[:8],16) % eval_every == 0; deterministic "
    "fallback: smallest full sha256 world becomes eval when no world qualifies "
    "and more than one world exists (same policy as dataset.py)"
)

#: Keys whose values the sample hash covers, in the order used for hashing.
SAMPLE_HASH_KEYS: tuple[str, ...] = (
    "schema_version",
    "world_id",
    "sample_id",
    "split",
    "kind",
    "messages",
)

#: Frozen key order of one ``growth_samples.jsonl`` line.
SAMPLE_KEYS: tuple[str, ...] = (
    "schema_version",
    "world_id",
    "sample_id",
    "split",
    "kind",
    "messages",
    "provenance",
)

#: Frozen key order of a sample's ``provenance`` block.
PROVENANCE_KEYS: tuple[str, ...] = (
    "source",
    "event_id",
    "event_kind",
    "tick",
    "sequence",
    "being_anon",
    "input_hash",
    "input_hash_algo",
    "sample_hash",
    "sample_hash_algo",
    "source_file",
    "source_line",
    "redaction",
)

#: Manifest key order is frozen by tests, exactly like ``dataset.py``'s manifest.
MANIFEST_KEYS: tuple[str, ...] = (
    "schema_version",
    "exported_at",
    "exported_at_source",
    "clock",
    "dataset_hash",
    "dataset_hash_algo",
    "jsonl",
    "sample_count",
    "split_counts",
    "kind_counts",
    "worlds",
    "eval_every",
    "split_policy",
    "anon_scheme",
    "source_files",
    "source_records",
    "skipped",
    "redaction",
)

#: Closed set of verification failure codes.
VERIFY_FAILURE_CODES: tuple[str, ...] = (
    "content-mismatch",
    "input-hash-mismatch",
    "manifest-count-mismatch",
    "manifest-hash-mismatch",
    "manifest-missing",
    "manifest-schema",
    "missing-sample",
    "sample-hash-mismatch",
    "unknown-sample",
)

#: Bytes a verifying reader asks for at once.
VERIFY_READ_CHUNK = 1 << 16

#: Rows written to the index per round trip, and the largest list of ids held at
#: once. Together with one raw line, :data:`VERIFY_READ_CHUNK` and
#: :data:`VERIFY_INDEX_CACHE_KIB` this is the whole memory profile of
#: ``growth-verify``: the archive side lives on disk, never in a dict.
VERIFY_INDEX_BATCH = 2048

#: Page cache the scratch index may use, in KiB.
VERIFY_INDEX_CACHE_KIB = 8192

#: Temp-directory prefix; also what the "verify leaves nothing behind" test looks for.
VERIFY_WORK_PREFIX = "wc-growth-verify-"

#: File name of the scratch index inside that directory.
VERIFY_INDEX_NAME = "index.sqlite3"

_EVENT_ID_RE = re.compile(r"^[A-Za-z0-9._\-]{1,128}$")
_TIMESTAMP_RE = "%Y-%m-%dT%H:%M:%SZ"
_MAX_SALT_LEN = 256
_REFLECTION_SYSTEM_TEMPLATE = (
    "[growth] being_reflection\nbeing=[being]\nlevel={level}\nexperience={experience}\n"
)
_REFLECTION_DEFAULT_TRIGGER = "summarise the growth recorded at tick {tick}"


# --- small validators -------------------------------------------------------


def canonical_json(value: Any) -> bytes:
    """The one canonical form used by ``input_hash`` and ``sample_hash``.

    ``sort_keys`` makes the digest independent of dict insertion order;
    ``separators`` removes optional whitespace; UTF-8 (``ensure_ascii=False``)
    keeps CJK text as itself so the hash is over characters, not escapes.
    """
    return json.dumps(
        value, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def input_digest(provenance_input: dict[str, Any]) -> str:
    """SHA-256 of the redacted generation input (see module docstring)."""
    return hashlib.sha256(canonical_json(provenance_input)).hexdigest()


def sample_content_hash(sample: dict[str, Any]) -> str:
    """SHA-256 of the sample's own content, excluding the provenance block."""
    content = {key: sample[key] for key in SAMPLE_HASH_KEYS}
    return hashlib.sha256(canonical_json(content)).hexdigest()


def being_anon(world_id: str, being_id: str, *, salt: str = DEFAULT_ANON_SALT) -> str:
    """Stable pseudonym of a being: a digest of the **id**, never of a name."""
    material = f"wc-growth-1|{world_id}|{being_id}|{salt}".encode("utf-8")
    return hashlib.sha256(material).hexdigest()[:32]


def _hex_text(value: Any, *, width: int, field_name: str, where: str) -> str:
    """Lower-case hex of exactly ``width`` characters, or a data error."""
    if not isinstance(value, str):
        raise DataError(f"{where}: {field_name} must be a string", code="growth-field")
    text = value.strip().lower()
    if len(text) != width:
        raise DataError(
            f"{where}: {field_name} must be {width} hex characters, found {len(text)}",
            code="growth-field",
        )
    try:
        int(text, 16)
    except ValueError:
        raise DataError(f"{where}: {field_name} is not hexadecimal", code="growth-field") from None
    return text


def _being_id(value: Any, *, where: str) -> str:
    """A 128-bit entity id that really is a ``being`` with a non-zero counter."""
    text = _hex_text(value, width=32, field_name="being_id", where=where)
    raw = int(text, 16)
    if raw >> ENTITY_ID_COUNTER_BITS != ENTITY_KIND_BEING:
        raise DataError(
            f"{where}: being_id kind code is not a being ({ENTITY_KIND_BEING})",
            code="growth-being-id",
        )
    if raw & ENTITY_ID_MAX_COUNTER == 0:
        raise DataError(f"{where}: being_id has a zero counter", code="growth-being-id")
    return text


def _int_field(
    obj: dict[str, Any], key: str, *, where: str, minimum: int = 0, default: int | None = None
) -> int:
    if key not in obj:
        if default is not None:
            return default
        raise DataError(f"{where}: {key} is required", code="growth-field")
    value = obj[key]
    if isinstance(value, bool) or not isinstance(value, int):
        raise DataError(f"{where}: {key} must be an integer", code="growth-field")
    if value < minimum:
        raise DataError(f"{where}: {key} must be >= {minimum}", code="growth-field")
    return value


def _text_field(obj: dict[str, Any], key: str, *, where: str, default: str | None = None) -> str:
    if key not in obj:
        if default is not None:
            return default
        raise DataError(f"{where}: {key} is required", code="growth-field")
    value = obj[key]
    if not isinstance(value, str):
        raise DataError(f"{where}: {key} must be a string", code="growth-field")
    return value


def _quality_milli(obj: dict[str, Any], *, where: str) -> int:
    value = obj.get("quality")
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise DataError(f"{where}: quality must be a number", code="growth-field")
    if not 0.0 <= float(value) <= 1.0:
        raise DataError(f"{where}: quality must be within [0, 1]", code="growth-field")
    return int(round(float(value) * 1000))


def validate_anon_salt(salt: Any) -> str:
    """The salt is caller input: a non-empty string without control characters."""
    if not isinstance(salt, str) or not salt or not salt.strip():
        raise UsageError("anon-salt: must be a non-empty string", code="anon-salt")
    if len(salt) > _MAX_SALT_LEN:
        raise UsageError(
            f"anon-salt: must be at most {_MAX_SALT_LEN} characters", code="anon-salt"
        )
    if any(ord(char) < 32 for char in salt):
        raise UsageError(
            "anon-salt: must not contain control characters", code="anon-salt"
        )
    return salt


def validate_exported_at(value: Any) -> str | None:
    """``None`` or an explicit UTC stamp; the tool never reads the clock."""
    if value is None:
        return None
    if not isinstance(value, str):
        raise UsageError(
            "exported-at: must be a UTC timestamp like 2026-11-17T00:00:00Z",
            code="exported-at",
        )
    try:
        moment = datetime.strptime(value, _TIMESTAMP_RE)
    except ValueError:
        raise UsageError(
            f"exported-at: {value!r} is not YYYY-MM-DDTHH:MM:SSZ", code="exported-at"
        ) from None
    if moment.strftime(_TIMESTAMP_RE) != value:
        raise UsageError(
            f"exported-at: {value!r} is not YYYY-MM-DDTHH:MM:SSZ", code="exported-at"
        )
    return value


# --- archive reading --------------------------------------------------------


@dataclass(frozen=True)
class GrowthRecord:
    """One growth event as read from a journal, payload still unredacted."""

    event_id: str
    world_id: str
    tick: int
    sequence: int
    being_id: str
    event: str
    payload: dict[str, Any]
    source_file: str
    source_line: int


@dataclass(frozen=True)
class GrowthScan:
    """Everything the exporter needs to know about one growth archive."""

    records: tuple[GrowthRecord, ...]
    dictionary: RedactionDictionary
    other_kind: int
    unsupported_event: int
    file_count: int
    record_count: int
    provenance: dict[str, Any] | None = None


@dataclass
class _IdentifierBuckets:
    """Accumulates the dictionary while records are being scanned."""

    being_names: list[str] = field(default_factory=list)
    place_names: list[str] = field(default_factory=list)
    world_names: list[str] = field(default_factory=list)

    def add(self, obj: Any, *, where: str) -> None:
        if obj is None:
            return
        if not isinstance(obj, dict):
            raise DataError(f"{where}: identifiers must be a JSON object", code="growth-identifiers")
        for key, bucket in (
            ("being_names", self.being_names),
            ("place_names", self.place_names),
        ):
            values = obj.get(key, [])
            if isinstance(values, str) or not isinstance(values, list):
                raise DataError(
                    f"{where}: identifiers.{key} must be a list of strings",
                    code="growth-identifiers",
                )
            for value in values:
                if not isinstance(value, str):
                    raise DataError(
                        f"{where}: identifiers.{key} entries must be strings",
                        code="growth-identifiers",
                    )
                bucket.append(value)
        world_name = obj.get("world_name")
        if world_name is not None:
            if not isinstance(world_name, str):
                raise DataError(
                    f"{where}: identifiers.world_name must be a string",
                    code="growth-identifiers",
                )
            self.world_names.append(world_name)


def _read_names_index(archive_dir: Path, buckets: _IdentifierBuckets) -> None:
    """Merge the optional ``<archive>/names.json`` dictionary into ``buckets``."""
    path = archive_dir / GROWTH_NAMES_NAME
    if not path.is_file():
        return
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise DataError(
            f"{GROWTH_NAMES_NAME}: malformed JSON: {exc.msg}", code="growth-names-json"
        ) from None
    if not isinstance(document, dict):
        raise DataError(f"{GROWTH_NAMES_NAME}: must be a JSON object", code="growth-names-json")
    if document.get("schema_version") != GROWTH_SCHEMA_VERSION:
        raise DataError(
            f"{GROWTH_NAMES_NAME}: unsupported schema_version "
            f"{document.get('schema_version')!r}",
            code="growth-names-schema",
        )
    worlds = document.get("worlds", {})
    if not isinstance(worlds, dict):
        raise DataError(f"{GROWTH_NAMES_NAME}: worlds must be a JSON object", code="growth-names-field")
    for world_id, entry in worlds.items():
        where = f"{GROWTH_NAMES_NAME}:{world_id}"
        _hex_text(world_id, width=32, field_name="world_id", where=where)
        if not isinstance(entry, dict):
            raise DataError(f"{where}: entry must be a JSON object", code="growth-names-field")
        buckets.add(entry, where=where)


def _parse_record(
    obj: dict[str, Any], *, where: str, source_file: str, source_line: int,
    buckets: _IdentifierBuckets,
) -> tuple[GrowthRecord | None, bool]:
    """Return ``(record, supported)``; ``record`` is None for an unsupported event."""
    event_id = obj.get("event_id")
    if not isinstance(event_id, str) or not _EVENT_ID_RE.match(event_id):
        raise DataError(
            f"{where}: event_id must match {_EVENT_ID_RE.pattern}",
            code="growth-event-id",
        )
    world_id = _hex_text(obj.get("world_id"), width=32, field_name="world_id", where=where)
    tick = _int_field(obj, "tick", where=where)
    sequence = _int_field(obj, "sequence", where=where, default=0)
    being_id = _being_id(obj.get("being_id"), where=where)
    event = obj.get("event")
    if not isinstance(event, str):
        raise DataError(f"{where}: event must be a string", code="growth-field")
    payload = obj.get("payload")
    if not isinstance(payload, dict):
        raise DataError(f"{where}: payload must be a JSON object", code="growth-field")
    buckets.add(obj.get("identifiers"), where=where)

    record = GrowthRecord(
        event_id=event_id,
        world_id=world_id,
        tick=tick,
        sequence=sequence,
        being_id=being_id,
        event=event,
        payload=payload,
        source_file=source_file,
        source_line=source_line,
    )
    return record, event in GROWTH_EVENTS


def iter_growth_records(
    archive_dir: Path, buckets: _IdentifierBuckets
) -> Iterator[tuple[GrowthRecord | None, bool, str]]:
    """Stream ``(record, supported, where)`` for every journal line."""
    for path in sorted(path for path in archive_dir.rglob("*.jsonl") if path.is_file()):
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
                        f"{where}: malformed JSON: {exc.msg}", code="growth-json"
                    ) from None
                if not isinstance(obj, dict):
                    raise DataError(f"{where}: record must be a JSON object", code="growth-field")
                if obj.get("kind") != GROWTH_KIND:
                    yield None, False, where
                    continue
                yield (*_parse_record(
                    obj, where=where, source_file=path.name, source_line=lineno, buckets=buckets
                ), where)


def _archive_jsonl_files(archive_dir: Path | str) -> list[Path]:
    """The journal files of one archive, with the two known precondition errors."""
    path = Path(archive_dir)
    if not path.is_dir():
        raise DataError(
            f"growth-archive-missing: {path} is not a directory", code="growth-archive-missing"
        )
    files = [item for item in path.rglob("*.jsonl") if item.is_file()]
    if not files:
        raise DataError(
            f"growth-archive-empty: no *.jsonl growth journal under {path}",
            code="growth-archive-empty",
        )
    return files


def read_growth_archive(archive_dir: Path | str) -> GrowthScan:
    """Read every growth event of one archive directory (streaming, defensive)."""
    path = Path(archive_dir)
    files = _archive_jsonl_files(path)

    buckets = _IdentifierBuckets()
    _read_names_index(path, buckets)
    records: list[GrowthRecord] = []
    other_kind = 0
    unsupported = 0
    total = 0
    for record, supported, _where in iter_growth_records(path, buckets):
        total += 1
        if record is None:
            other_kind += 1
        elif not supported:
            unsupported += 1
        else:
            records.append(record)

    try:
        dictionary = RedactionDictionary(
            being_names=buckets.being_names,
            place_names=buckets.place_names,
            world_names=buckets.world_names,
        )
    except ValueError as exc:
        raise DataError(f"growth-identifiers: {exc}", code="growth-identifiers") from None

    return GrowthScan(
        records=tuple(records),
        dictionary=dictionary,
        other_kind=other_kind,
        unsupported_event=unsupported,
        file_count=len(files),
        record_count=total,
        provenance=read_fixture_provenance(path),
    )


# --- sample construction ----------------------------------------------------


@dataclass(frozen=True)
class _Draft:
    """A built sample body before the split (and therefore the hash) is known."""

    kind: str
    messages: list[dict[str, str]]
    input_fields: dict[str, Any]
    applied: dict[str, int]
    dropped_fields: int


def _draft_sample(
    record: GrowthRecord, dictionary: RedactionDictionary
) -> tuple[_Draft | None, str | None]:
    """Turn one growth event into a sample body, or a skip reason."""
    allowlist = PAYLOAD_ALLOWLIST[record.event]
    payload = record.payload
    dropped = sum(1 for key in payload if key not in allowlist)
    where = f"{record.source_file}:{record.source_line}"

    if record.event == GROWTH_EVENT_CONVERSATION:
        system = _text_field(payload, "system", where=where)
        user = _text_field(payload, "user", where=where)
        assistant = _text_field(payload, "assistant", where=where)
        quality_milli = _quality_milli(payload, where=where)
        if quality_milli < QUALITY_FLOOR_MILLI:
            return None, "low_quality"
        redacted, applied = redact_fields(
            {"system": system, "user": user, "assistant": assistant}, dictionary
        )
        if not redacted["system"].strip() or not redacted["user"].strip():
            return None, "empty_field"
        if not redacted["assistant"].strip():
            return None, "empty_field"
        messages = [
            {"role": "system", "content": redacted["system"]},
            {"role": "user", "content": redacted["user"]},
            {"role": "assistant", "content": redacted["assistant"]},
        ]
        input_fields = {
            "assistant": redacted["assistant"],
            "quality_milli": quality_milli,
            "system": redacted["system"],
            "user": redacted["user"],
        }
        return _Draft(
            kind=SAMPLE_KIND_BY_EVENT[record.event],
            messages=messages,
            input_fields=input_fields,
            applied=applied,
            dropped_fields=dropped,
        ), None

    # GROWTH_EVENT_REFLECTION
    summary = _text_field(payload, "summary", where=where)
    trigger = _text_field(payload, "trigger", where=where, default="")
    level = _int_field(payload, "level", where=where, minimum=1)
    experience = _int_field(payload, "experience", where=where, minimum=0)
    redacted, applied = redact_fields({"summary": summary, "trigger": trigger}, dictionary)
    if not redacted["summary"].strip():
        return None, "empty_field"
    system = _REFLECTION_SYSTEM_TEMPLATE.format(level=level, experience=experience)
    user = redacted["trigger"].strip() or _REFLECTION_DEFAULT_TRIGGER.format(tick=record.tick)
    messages = [
        {"role": "system", "content": system},
        {"role": "user", "content": user},
        {"role": "assistant", "content": redacted["summary"]},
    ]
    input_fields = {
        "experience": experience,
        "level": level,
        "summary": redacted["summary"],
        "trigger": redacted["trigger"],
    }
    return _Draft(
        kind=SAMPLE_KIND_BY_EVENT[record.event],
        messages=messages,
        input_fields=input_fields,
        applied=applied,
        dropped_fields=dropped,
    ), None


def _sample_id(record: GrowthRecord) -> str:
    """``sample_id``: world, tick and event. Unique and stable by construction."""
    return f"{record.world_id}:{record.tick}:{record.event_id}"


def _assemble_sample(
    record: GrowthRecord,
    draft: _Draft,
    *,
    split: str,
    salt: str,
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Assemble the frozen line shape; return ``(sample, provenance_input)``."""
    anon = being_anon(record.world_id, record.being_id, salt=salt)
    provenance_input = {
        "world_id": record.world_id,
        "event_id": record.event_id,
        "event_kind": record.event,
        "tick": record.tick,
        "sequence": record.sequence,
        "being_anon": anon,
        "fields": draft.input_fields,
    }
    sample: dict[str, Any] = {
        "schema_version": GROWTH_SAMPLE_SCHEMA_VERSION,
        "world_id": record.world_id,
        "sample_id": _sample_id(record),
        "split": split,
        "kind": draft.kind,
        "messages": draft.messages,
        "provenance": {
            "source": "growth_journal",
            "event_id": record.event_id,
            "event_kind": record.event,
            "tick": record.tick,
            "sequence": record.sequence,
            "being_anon": anon,
            "input_hash": input_digest(provenance_input),
            "input_hash_algo": INPUT_HASH_ALGO,
            "sample_hash": "",
            "sample_hash_algo": SAMPLE_HASH_ALGO,
            "source_file": record.source_file,
            "source_line": record.source_line,
            "redaction": {
                "rules": sorted(draft.applied),
                "dictionary_entries": 0,
                "applied_counts": {
                    rule: draft.applied.get(rule, 0) for rule in sorted(draft.applied)
                },
            },
        },
    }
    return sample, provenance_input


def render_sample_line(sample: dict[str, Any]) -> str:
    """One JSONL line: ASCII escapes, no whitespace, frozen key order."""
    return json.dumps(sample, ensure_ascii=True, separators=(",", ":")) + "\n"


def _write_atomic(path: Path, data: bytes) -> None:
    """Temp file -> fsync -> ``os.replace`` (same rule as ``dataset.py``)."""
    tmp = path.with_name(path.name + ".tmp")
    with tmp.open("wb") as handle:
        handle.write(data)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp, path)


# --- export -----------------------------------------------------------------


def _validate_eval_every(eval_every: Any) -> int:
    if isinstance(eval_every, bool) or not isinstance(eval_every, int) or eval_every < 2:
        raise UsageError("eval-every: must be an integer >= 2", code="eval-every")
    return eval_every


def build_growth_samples(
    scan: GrowthScan,
    *,
    eval_every: int = DEFAULT_EVAL_EVERY,
    anon_salt: str = DEFAULT_ANON_SALT,
) -> tuple[list[dict[str, Any]], dict[str, int], dict[str, int]]:
    """Derive every sample from a scan; return ``(samples, skipped, dropped_fields)``.

    Pure: no writes, no clock. ``export`` and ``verify`` both call this, which is
    what makes "re-derive and compare" a real check rather than a second opinion.
    """
    dictionary = scan.dictionary
    drafts: list[tuple[GrowthRecord, _Draft]] = []
    skipped = {reason: 0 for reason in SKIP_REASONS}
    skipped["other_kind"] = scan.other_kind
    skipped["unsupported_event"] = scan.unsupported_event
    dropped_fields: dict[str, int] = {}

    for record in scan.records:
        draft, reason = _draft_sample(record, dictionary)
        if draft is None:
            skipped[reason] = skipped.get(reason, 0) + 1
            continue
        drafts.append((record, draft))
        for rule, count in draft.applied.items():
            dropped_fields[rule] = dropped_fields.get(rule, 0) + count
        if draft.dropped_fields:
            key = "r1-field-allowlist"
            dropped_fields[key] = dropped_fields.get(key, 0) + draft.dropped_fields

    splits = assign_splits([record.world_id for record, _draft in drafts], eval_every)
    ordered = sorted(drafts, key=lambda item: (item[0].world_id, item[0].tick, item[0].event_id))

    samples: list[dict[str, Any]] = []
    seen: set[str] = set()
    for record, draft in ordered:
        sample, _provenance_input = _assemble_sample(
            record, draft, split=splits[record.world_id], salt=anon_salt
        )
        sample["provenance"]["redaction"]["dictionary_entries"] = dictionary.entries
        sample["provenance"]["sample_hash"] = sample_content_hash(sample)
        sample_id = sample["sample_id"]
        if sample_id in seen:
            raise DataError(
                f"growth-sample-duplicate: {sample_id} appears more than once; "
                "sample_id must be unique and stable",
                code="growth-sample-duplicate",
            )
        seen.add(sample_id)
        samples.append(sample)
    return samples, skipped, dict(sorted(dropped_fields.items()))


def export_growth_dataset(
    archive_dir: Path | str,
    out_dir: Path | str,
    *,
    eval_every: int = DEFAULT_EVAL_EVERY,
    anon_salt: str = DEFAULT_ANON_SALT,
    exported_at: str | None = None,
    allow_synthetic: bool = False,
) -> dict[str, Any]:
    """Export ``<out>/growth_samples.jsonl`` + ``<out>/growth_manifest.json``.

    ``allow_synthetic=True`` 只给测试用（显式承认「这是构造数据」）。默认拒绝带
    ``PROVENANCE.json`` 且 ``synthetic=true`` 的归档。
    """
    _validate_eval_every(eval_every)
    salt = validate_anon_salt(anon_salt)
    stamp = validate_exported_at(exported_at)

    scan = read_growth_archive(archive_dir)
    # 被标成构造数据的归档**不能**被导出成数据集：一份带 synthetic: true 的 fixture
    # 一旦流进 dataset，下游就再也分不清哪个样本是真的。宁可报错也不静默接受。
    assert_not_synthetic(
        scan.provenance,
        where=str(archive_dir),
        purpose="导出成长数据集",
        allow_synthetic=allow_synthetic,
    )
    samples, skipped, dropped = build_growth_samples(
        scan, eval_every=eval_every, anon_salt=salt
    )
    if not samples:
        raise DataError(
            "growth-dataset-empty: the archive produced no redacted growth sample",
            code="growth-dataset-empty",
        )

    jsonl_bytes = "".join(render_sample_line(sample) for sample in samples).encode("utf-8")
    dataset_hash = hashlib.sha256(jsonl_bytes).hexdigest()

    split_counts = {name: 0 for name in SPLITS}
    kind_counts: dict[str, int] = {}
    for sample in samples:
        split_counts[sample["split"]] += 1
        kind = sample["kind"]
        kind_counts[kind] = kind_counts.get(kind, 0) + 1

    applied_counts = {rule: 0 for rule in REDACTION_RULES}
    for rule, count in dropped.items():
        applied_counts[rule] = applied_counts.get(rule, 0) + count

    manifest: dict[str, Any] = {
        "schema_version": GROWTH_MANIFEST_SCHEMA_VERSION,
        "exported_at": stamp,
        "exported_at_source": "caller" if stamp else "unset",
        "clock": "the tool never reads the system clock; exported_at is the caller's value",
        "dataset_hash": dataset_hash,
        "dataset_hash_algo": DATASET_HASH_ALGO,
        "jsonl": GROWTH_JSONL_NAME,
        "sample_count": len(samples),
        "split_counts": split_counts,
        "kind_counts": {kind: kind_counts[kind] for kind in sorted(kind_counts)},
        "worlds": sorted({sample["world_id"] for sample in samples}),
        "eval_every": eval_every,
        "split_policy": SPLIT_POLICY,
        "anon_scheme": ANON_SCHEME,
        "source_files": scan.file_count,
        "source_records": scan.record_count,
        "skipped": {reason: skipped.get(reason, 0) for reason in SKIP_REASONS},
        "redaction": {
            "rules": list(REDACTION_RULES),
            "rule_count": len(REDACTION_RULES),
            "dictionary_entries": scan.dictionary.entries,
            "placeholder_style": "[type]",
            "identifiers_dropped": ["being_name", "place_name", "world_name"],
            "applied_counts": applied_counts,
        },
    }

    out_path = Path(out_dir)
    out_path.mkdir(parents=True, exist_ok=True)
    _write_atomic(out_path / GROWTH_JSONL_NAME, jsonl_bytes)
    manifest_bytes = (json.dumps(manifest, ensure_ascii=True, indent=2) + "\n").encode("utf-8")
    _write_atomic(out_path / GROWTH_MANIFEST_NAME, manifest_bytes)
    return manifest


# --- verification -----------------------------------------------------------


@dataclass(frozen=True)
class GrowthVerification:
    """A verification report plus the exit code it implies."""

    document: dict[str, Any]

    @property
    def verified(self) -> bool:
        return bool(self.document["verified"])

    @property
    def exit_code(self) -> int:
        return EXIT_OK if self.verified else EXIT_DATA


def _open_binary(path: Path) -> IO[bytes]:
    """Open the samples file for chunked reading (the seam tests instrument)."""
    return path.open("rb")


def _iter_raw_lines(handle: IO[bytes], *, chunk_size: int) -> Iterator[bytes]:
    """Yield byte lines *including* their terminator, reading ``chunk_size`` at a time.

    The only buffer that outgrows one chunk is a single line, and a verifier
    cannot hash a line it has not seen whole.
    """
    pending = b""
    while True:
        chunk = handle.read(chunk_size)
        if not chunk:
            break
        parts = (pending + chunk).split(b"\n")
        pending = parts.pop()
        for part in parts:
            yield part + b"\n"
    if pending:
        yield pending


def _decode_export_line(raw: bytes, *, where: str) -> str:
    """Decode one raw line without its terminator; bad UTF-8 is a data error."""
    body = raw[:-1] if raw.endswith(b"\n") else raw
    if body.endswith(b"\r"):
        body = body[:-1]
    try:
        return body.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise DataError(
            f"{where}: not valid UTF-8 ({exc.reason} at byte {exc.start})",
            code="growth-dataset-json",
        ) from None


def _iter_export_lines(
    samples_path: Path, *, chunk_size: int = VERIFY_READ_CHUNK
) -> Iterator[tuple[int, bytes, dict[str, Any] | None]]:
    """Stream ``(line number, raw bytes, sample or None)`` over an exported file.

    ``raw`` keeps its terminator and a blank line is yielded with ``None``, so the
    caller hashes exactly the bytes on disk: ``dataset_hash`` keeps covering the
    whitespace of the file, not merely its parsed meaning. Malformed JSON and a
    schema violation are rejected here, with the codes and messages the whole-file
    reader used.
    """
    with closing(_open_binary(samples_path)) as handle:
        for lineno, raw in enumerate(_iter_raw_lines(handle, chunk_size=chunk_size), start=1):
            where = f"{GROWTH_JSONL_NAME}:{lineno}"
            text = _decode_export_line(raw, where=where)
            if not text.strip():
                yield lineno, raw, None
                continue
            try:
                sample = json.loads(text)
            except json.JSONDecodeError as exc:
                raise DataError(
                    f"{where}: malformed JSON: {exc.msg}", code="growth-dataset-json"
                ) from None
            _validate_exported_sample(sample, where=where)
            yield lineno, raw, sample


def _sample_order(sample: dict[str, Any]) -> tuple[str, int, str]:
    """The row order the exporter writes: ``(world_id, tick, event_id)``.

    ``sample_id`` is ``world_id:tick:event_id``, so this is also the order of the
    ids. Verification does not *depend* on it -- lookups go through the index --
    but a file that steps backwards in it cannot have come out of this exporter,
    so the disorder is named explicitly instead of being left to the digest.
    """
    provenance = sample["provenance"]
    return (sample["world_id"], provenance["tick"], provenance["event_id"])


@dataclass(frozen=True)
class _DraftEntry:
    """One drafted record: the row the verification index stores."""

    record: GrowthRecord
    draft: _Draft


def _draft_entry_line(entry: _DraftEntry) -> str:
    record = entry.record
    draft = entry.draft
    payload = {
        "r": [
            record.world_id,
            record.event_id,
            record.tick,
            record.sequence,
            record.being_id,
            record.event,
            record.source_file,
            record.source_line,
        ],
        "d": [
            draft.kind,
            draft.messages,
            draft.input_fields,
            draft.applied,
            draft.dropped_fields,
        ],
    }
    return json.dumps(payload, ensure_ascii=True, separators=(",", ":"))


def _draft_entry_from_line(line: str) -> _DraftEntry:
    payload = json.loads(line)
    world_id, event_id, tick, sequence, being_id, event, source_file, source_line = payload["r"]
    kind, messages, input_fields, applied, dropped_fields = payload["d"]
    record = GrowthRecord(
        event_id=event_id,
        world_id=world_id,
        tick=tick,
        sequence=sequence,
        being_id=being_id,
        event=event,
        payload={},
        source_file=source_file,
        source_line=source_line,
    )
    draft = _Draft(
        kind=kind,
        messages=messages,
        input_fields=input_fields,
        applied=applied,
        dropped_fields=dropped_fields,
    )
    return _DraftEntry(record=record, draft=draft)


#: The scratch index. ``exported`` answers "was this id already in the file";
#: ``derived`` answers "what does the archive produce for this id". Both are
#: keyed by ``sample_id``, so neither is ever scanned linearly.
_INDEX_SCHEMA = """
CREATE TABLE exported (
    sample_id TEXT PRIMARY KEY
) WITHOUT ROWID;
CREATE TABLE derived (
    sample_id TEXT PRIMARY KEY,
    matched INTEGER NOT NULL DEFAULT 0,
    payload TEXT NOT NULL
) WITHOUT ROWID;
"""


@dataclass(frozen=True)
class _DerivedIndex:
    """What the archive produced, as far as the join needs to know it."""

    splits: dict[str, str]
    dictionary_entries: int
    sample_count: int


def _open_index(work_dir: Path) -> sqlite3.Connection:
    """Open the scratch index.

    ``journal_mode=OFF`` and ``synchronous=OFF`` are safe because this database is
    scratch: it is rebuilt on every run, it lives in a private directory under the
    system temp dir, and it is deleted even when the call raises. A crash mid-build
    leaves a file nobody reads -- not a damaged artifact.
    """
    connection = sqlite3.connect(str(work_dir / VERIFY_INDEX_NAME))
    connection.execute("PRAGMA journal_mode = OFF")
    connection.execute("PRAGMA synchronous = OFF")
    connection.execute(f"PRAGMA cache_size = -{VERIFY_INDEX_CACHE_KIB}")
    connection.executescript(_INDEX_SCHEMA)
    return connection


def _record_exported_ids(connection: sqlite3.Connection, batch: list[str]) -> list[str]:
    """Insert exported ids and return the ones that were already there.

    A repeated ``sample_id`` is corruption -- the exporter cannot write one -- and
    it is detected here rather than by comparing neighbouring lines, so a copy
    appended far from its twin is still caught, and so is a file that was
    reordered. Both the ``IN`` query and the local set stay inside one batch.
    """
    placeholders = ",".join("?" for _ in batch)
    existing = {
        row[0]
        for row in connection.execute(
            f"SELECT sample_id FROM exported WHERE sample_id IN ({placeholders})", batch
        )
    }
    seen_locally: set[str] = set()
    duplicates: list[str] = []
    for sample_id in batch:
        if sample_id in existing or sample_id in seen_locally:
            duplicates.append(sample_id)
        seen_locally.add(sample_id)
    connection.executemany(
        "INSERT OR IGNORE INTO exported (sample_id) VALUES (?)",
        [(sample_id,) for sample_id in batch],
    )
    return duplicates


def _insert_derived(connection: sqlite3.Connection, batch: list[tuple[str, str]]) -> None:
    """Store one batch of drafts; a repeated id is the exporter's own data error."""
    placeholders = ",".join("?" for _ in batch)
    clash = connection.execute(
        f"SELECT sample_id FROM derived WHERE sample_id IN ({placeholders})",
        [sample_id for sample_id, _payload in batch],
    ).fetchone()
    seen_locally: set[str] = set()
    for sample_id, _payload in batch:
        if sample_id in seen_locally:
            clash = (sample_id,)
            break
        seen_locally.add(sample_id)
    if clash is not None:
        raise DataError(
            f"growth-sample-duplicate: {clash[0]} appears more than once; "
            "sample_id must be unique and stable",
            code="growth-sample-duplicate",
        )
    connection.executemany("INSERT INTO derived (sample_id, payload) VALUES (?, ?)", batch)


def _build_derived_index(
    connection: sqlite3.Connection,
    archive_dir: Path | str,
    *,
    eval_every: int,
    batch_rows: int,
) -> _DerivedIndex:
    """Index every sample the archive produces, keyed by ``sample_id``.

    Two passes over the archive, and no sample held in memory. Pass one collects
    the identifiers the redactor needs. Pass two drafts each supported record and
    stores the *draft* -- not the finished line, because a world's split is only
    known once every world has been seen (``assign_splits`` needs the distinct
    world ids, not the records). The expensive part, the frozen line, is built
    when a row is looked up.

    Duplicate ids come out of the index's primary key rather than from adjacency,
    so the same rule the exporter enforces is enforced no matter how the journal
    is ordered.
    """
    path = Path(archive_dir)
    buckets = _IdentifierBuckets()
    _read_names_index(path, buckets)
    for _record, _supported, _where in iter_growth_records(path, buckets):
        pass
    try:
        dictionary = RedactionDictionary(
            being_names=buckets.being_names,
            place_names=buckets.place_names,
            world_names=buckets.world_names,
        )
    except ValueError as exc:
        raise DataError(f"growth-identifiers: {exc}", code="growth-identifiers") from None

    worlds: set[str] = set()
    batch: list[tuple[str, str]] = []
    count = 0
    for record, supported, _where in iter_growth_records(path, _IdentifierBuckets()):
        if record is None or not supported:
            continue
        draft, _reason = _draft_sample(record, dictionary)
        if draft is None:
            continue
        worlds.add(record.world_id)
        entry = _DraftEntry(record=record, draft=draft)
        batch.append((_sample_id(record), _draft_entry_line(entry)))
        count += 1
        if len(batch) >= batch_rows:
            _insert_derived(connection, batch)
            batch = []
    if batch:
        _insert_derived(connection, batch)
    return _DerivedIndex(
        splits=assign_splits(sorted(worlds), eval_every),
        dictionary_entries=dictionary.entries,
        sample_count=count,
    )


def _finish_derived_sample(
    entry: _DraftEntry, index: _DerivedIndex, *, salt: str
) -> dict[str, Any]:
    """Turn one indexed draft into the line the exporter would have written."""
    record = entry.record
    sample, _provenance_input = _assemble_sample(
        record, entry.draft, split=index.splits[record.world_id], salt=salt
    )
    sample["provenance"]["redaction"]["dictionary_entries"] = index.dictionary_entries
    sample["provenance"]["sample_hash"] = sample_content_hash(sample)
    return sample


def _validate_exported_sample(sample: Any, *, where: str) -> None:
    if not isinstance(sample, dict):
        raise DataError(f"{where}: sample must be a JSON object", code="growth-sample-schema")
    missing = [key for key in SAMPLE_KEYS if key not in sample]
    if missing:
        raise DataError(f"{where}: missing fields {missing}", code="growth-sample-schema")
    if sample["schema_version"] != GROWTH_SAMPLE_SCHEMA_VERSION:
        raise DataError(f"{where}: unsupported schema_version", code="growth-sample-schema")
    if sample["split"] not in SPLITS:
        raise DataError(f"{where}: split must be one of {SPLITS}", code="growth-sample-schema")
    if sample["kind"] not in GROWTH_SAMPLE_KINDS:
        raise DataError(f"{where}: unknown kind {sample['kind']!r}", code="growth-sample-schema")
    messages = sample["messages"]
    if not isinstance(messages, list) or not messages:
        raise DataError(f"{where}: messages must be a non-empty list", code="growth-sample-schema")
    for message in messages:
        if not isinstance(message, dict) or set(message) != {"role", "content"}:
            raise DataError(
                f"{where}: each message must be {{role, content}}", code="growth-sample-schema"
            )
    provenance = sample["provenance"]
    if not isinstance(provenance, dict):
        raise DataError(f"{where}: provenance must be a JSON object", code="growth-sample-schema")
    missing = [key for key in PROVENANCE_KEYS if key not in provenance]
    if missing:
        raise DataError(
            f"{where}: provenance is missing fields {missing}", code="growth-sample-schema"
        )
    # Types matter to the verifier for two reasons: ``sample_id`` is the index key
    # and the order diagnostic compares ``(world_id, tick, event_id)`` tuples, and
    # an untyped field would otherwise raise a TypeError deep in a comparison
    # instead of failing the check it belongs to.
    for key in ("world_id", "sample_id"):
        if not isinstance(sample[key], str):
            raise DataError(f"{where}: {key} must be a string", code="growth-sample-schema")
    if not isinstance(provenance["event_id"], str):
        raise DataError(
            f"{where}: provenance.event_id must be a string", code="growth-sample-schema"
        )
    if isinstance(provenance["tick"], bool) or not isinstance(provenance["tick"], int):
        raise DataError(
            f"{where}: provenance.tick must be an integer", code="growth-sample-schema"
        )
    for key in ("input_hash", "sample_hash"):
        value = provenance[key]
        if not isinstance(value, str) or len(value) != 64 or not re.fullmatch(r"[0-9a-f]{64}", value):
            raise DataError(
                f"{where}: provenance.{key} must be 64 lower-case hex characters",
                code="growth-sample-schema",
            )


def verify_growth_dataset(
    archive_dir: Path | str,
    dataset_dir: Path | str,
    *,
    anon_salt: str = DEFAULT_ANON_SALT,
    eval_every: int | None = None,
    index_batch: int | None = None,
) -> GrowthVerification:
    """Re-derive the export from the archive and check every binding.

    Fails (exit 1) when the export was edited, when a sample has no source event,
    when a source event is missing from the export, when a ``sample_id`` repeats,
    or when the file is not in the exporter's own row order. Every digest is
    recomputed from what is on disk before it is compared.

    Read-only: nothing is written to the dataset or to the archive. The index the
    join needs is created under the system temp directory, is private to this call,
    and is removed even when the call raises -- ``test_verify_is_read_only`` holds
    the dataset to that.

    The archive side is indexed, not loaded (see the module docstring "Memory"), so
    the verdict does not depend on the order rows happen to appear in, and a
    reordered file is still compared row by row. ``index_batch`` is a tuning seam:
    it bounds how many ids are held at once, and tests set it small to force many
    index round trips.
    """
    salt = validate_anon_salt(anon_salt)
    dataset_path = Path(dataset_dir)
    if not dataset_path.is_dir():
        raise DataError(
            f"growth-dataset-missing: {dataset_path} is not a directory",
            code="growth-dataset-missing",
        )
    samples_path = dataset_path / GROWTH_JSONL_NAME
    if not samples_path.is_file():
        raise DataError(
            f"growth-dataset-missing: {samples_path} does not exist",
            code="growth-dataset-missing",
        )
    batch_rows = VERIFY_INDEX_BATCH if index_batch is None else index_batch
    if isinstance(batch_rows, bool) or not isinstance(batch_rows, int) or batch_rows < 1:
        raise UsageError(
            f"growth-verify: index_batch must be a positive integer, got {batch_rows!r}"
        )
    work_dir = Path(tempfile.mkdtemp(prefix=VERIFY_WORK_PREFIX))
    try:
        connection = _open_index(work_dir)
        try:
            return _verify_with_index(
                connection,
                samples_path,
                dataset_path,
                archive_dir,
                salt=salt,
                eval_every=eval_every,
                batch_rows=batch_rows,
            )
        finally:
            connection.close()
    finally:
        shutil.rmtree(work_dir, ignore_errors=True)


def _verify_with_index(
    connection: sqlite3.Connection,
    samples_path: Path,
    dataset_path: Path,
    archive_dir: Path | str,
    *,
    salt: str,
    eval_every: int | None,
    batch_rows: int,
) -> GrowthVerification:
    """The body of :func:`verify_growth_dataset`, with the index already open."""
    # Pass one over the export: hash the file byte for byte as it is read, and keep
    # only what the manifest is checked against (counts, split counts, repeats, and
    # where the row order first steps backwards).
    digest = hashlib.sha256()
    sample_count = 0
    split_counts = {name: 0 for name in SPLITS}
    duplicate_ids: list[str] = []
    disorder: tuple[int, str] | None = None
    previous_key: tuple[str, int, str] | None = None
    seen_ids: list[str] = []
    for lineno, raw, sample in _iter_export_lines(samples_path):
        digest.update(raw)
        if sample is None:
            continue
        sample_count += 1
        split_counts[sample["split"]] += 1
        key = _sample_order(sample)
        if disorder is None and previous_key is not None and key < previous_key:
            disorder = (lineno, sample["sample_id"])
        previous_key = key
        seen_ids.append(sample["sample_id"])
        if len(seen_ids) >= batch_rows:
            duplicate_ids.extend(_record_exported_ids(connection, seen_ids))
            seen_ids = []
    if seen_ids:
        duplicate_ids.extend(_record_exported_ids(connection, seen_ids))
    dataset_hash = digest.hexdigest()

    failures: list[dict[str, str]] = []
    manifest_path = dataset_path / GROWTH_MANIFEST_NAME
    manifest: dict[str, Any] = {}
    if not manifest_path.is_file():
        failures.append(
            {
                "code": "manifest-missing",
                "sample_id": "",
                "detail": f"{GROWTH_MANIFEST_NAME} is missing",
            }
        )
    else:
        try:
            loaded = json.loads(manifest_path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            raise DataError(
                f"{GROWTH_MANIFEST_NAME}: malformed JSON: {exc.msg}", code="growth-manifest-json"
            ) from None
        if not isinstance(loaded, dict):
            raise DataError(
                f"{GROWTH_MANIFEST_NAME}: must be a JSON object", code="growth-manifest-json"
            )
        manifest = loaded
        if manifest.get("schema_version") != GROWTH_MANIFEST_SCHEMA_VERSION:
            failures.append(
                {
                    "code": "manifest-schema",
                    "sample_id": "",
                    "detail": f"unsupported schema_version {manifest.get('schema_version')!r}",
                }
            )
        if manifest.get("dataset_hash") != dataset_hash:
            failures.append(
                {
                    "code": "manifest-hash-mismatch",
                    "sample_id": "",
                    "detail": (
                        "manifest dataset_hash does not match growth_samples.jsonl; "
                        "the samples file was edited after export"
                    ),
                }
            )
        if manifest.get("sample_count") != sample_count or manifest.get("split_counts") != split_counts:
            failures.append(
                {
                    "code": "manifest-count-mismatch",
                    "sample_id": "",
                    "detail": "manifest sample_count/split_counts do not match the samples file",
                }
            )

    sample_ids_unique = not duplicate_ids
    for sample_id in duplicate_ids:
        failures.append(
            {"code": "unknown-sample", "sample_id": sample_id, "detail": "duplicate sample_id"}
        )

    _archive_jsonl_files(archive_dir)
    derived_eval_every = _validate_eval_every(
        eval_every
        if eval_every is not None
        else manifest.get("eval_every", DEFAULT_EVAL_EVERY)
    )
    index = _build_derived_index(
        connection,
        archive_dir,
        eval_every=derived_eval_every,
        batch_rows=batch_rows,
    )

    sample_hash_ok = True
    input_hash_ok = True
    content_ok = True
    if disorder is not None:
        lineno, disorder_id = disorder
        content_ok = False
        failures.append(
            {
                "code": "content-mismatch",
                "sample_id": disorder_id,
                "detail": (
                    f"{GROWTH_JSONL_NAME}:{lineno} is not in the dataset's canonical "
                    "(world_id, tick, event_id) order; the exporter cannot write it that "
                    "way, so the file was reordered after export"
                ),
            }
        )
    # Pass two: every remaining check is a lookup by ``sample_id``, so a row is
    # compared against its own source however the file is arranged.
    for _lineno, _raw, sample in _iter_export_lines(samples_path):
        if sample is None:
            continue
        sample_id = sample["sample_id"]
        provenance = sample["provenance"]
        recomputed = sample_content_hash(sample)
        if recomputed != provenance.get("sample_hash"):
            sample_hash_ok = False
            failures.append(
                {
                    "code": "sample-hash-mismatch",
                    "sample_id": sample_id,
                    "detail": (
                        f"sample_hash {provenance.get('sample_hash')!r} does not match "
                        f"the recomputed {recomputed}"
                    ),
                }
            )
        row = connection.execute(
            "SELECT payload, matched FROM derived WHERE sample_id = ?", (sample_id,)
        ).fetchone()
        if row is None:
            content_ok = False
            failures.append(
                {
                    "code": "unknown-sample",
                    "sample_id": sample_id,
                    "detail": "no growth event in the archive produces this sample_id",
                }
            )
            continue
        payload, matched = row
        if matched:
            # The index has already answered for this id: pass one reported the
            # repeat, and comparing the same source twice would only duplicate that
            # report with different wording.
            continue
        source = _finish_derived_sample(_draft_entry_from_line(payload), index, salt=salt)
        connection.execute("UPDATE derived SET matched = 1 WHERE sample_id = ?", (sample_id,))
        if provenance.get("input_hash") != source["provenance"]["input_hash"]:
            input_hash_ok = False
            failures.append(
                {
                    "code": "input-hash-mismatch",
                    "sample_id": sample_id,
                    "detail": (
                        f"input_hash {provenance.get('input_hash')!r} does not match the "
                        f"archive-derived {source['provenance']['input_hash']}"
                    ),
                }
            )
        if render_sample_line(sample) != render_sample_line(source):
            content_ok = False
            failures.append(
                {
                    "code": "content-mismatch",
                    "sample_id": sample_id,
                    "detail": "the exported line differs from the line re-derived from the archive",
                }
            )

    for (sample_id,) in connection.execute("SELECT sample_id FROM derived WHERE matched = 0"):
        content_ok = False
        failures.append(
            {
                "code": "missing-sample",
                "sample_id": sample_id,
                "detail": "the archive produces this sample but the export does not contain it",
            }
        )

    failures.sort(key=lambda failure: (failure["code"], failure["sample_id"], failure["detail"]))
    checks = {
        "manifest_present": bool(manifest),
        "manifest_schema": all(failure["code"] != "manifest-schema" for failure in failures),
        "dataset_hash": all(failure["code"] != "manifest-hash-mismatch" for failure in failures),
        "sample_ids_unique": sample_ids_unique,
        "sample_hash": sample_hash_ok,
        "input_hash_binding": input_hash_ok,
        "rederived_bytes_equal": content_ok,
    }
    document = {
        "schema_version": GROWTH_MANIFEST_SCHEMA_VERSION,
        "verified": not failures,
        "archive": Path(archive_dir).name,
        "dataset": dataset_path.name,
        "sample_count": sample_count,
        "derived_sample_count": index.sample_count,
        "dataset_hash": dataset_hash,
        "manifest_dataset_hash": manifest.get("dataset_hash"),
        "checks": checks,
        "failure_count": len(failures),
        "failures": failures,
    }
    return GrowthVerification(document=document)


# --- human-readable summaries -----------------------------------------------


def growth_summary_lines(manifest: dict[str, Any]) -> list[str]:
    """ASCII-only summary for the console (the Windows console here is GBK)."""
    skipped = manifest["skipped"]
    redaction = manifest["redaction"]
    counts = " ".join(
        f"{rule} {count}" for rule, count in redaction["applied_counts"].items() if count
    )
    lines = [
        f"GROWTH EXPORT OK {manifest['sample_count']} samples",
        "kinds "
        + " ".join(f"{kind} {count}" for kind, count in manifest["kind_counts"].items()),
        f"split train {manifest['split_counts']['train']} "
        f"eval {manifest['split_counts']['eval']}",
        f"worlds {len(manifest['worlds'])} source_records {manifest['source_records']}",
        "skipped "
        + " ".join(f"{reason} {skipped[reason]}" for reason in SKIP_REASONS),
        f"redaction rules {redaction['rule_count']} dictionary_entries "
        f"{redaction['dictionary_entries']} replacements {counts or '-'}",
        f"dataset_hash {manifest['dataset_hash']}",
        f"exported_at {manifest['exported_at'] or 'unset'}",
    ]
    return lines


def verify_summary_lines(verification: GrowthVerification) -> list[str]:
    """ASCII-only summary of a verification report."""
    document = verification.document
    if verification.verified:
        header = f"GROWTH VERIFY OK samples {document['sample_count']}"
    else:
        header = (
            f"GROWTH VERIFY FAILED samples {document['sample_count']} "
            f"failures {document['failure_count']}"
        )
    lines = [header, f"dataset_hash {document['dataset_hash']}"]
    lines.append(
        "checks "
        + " ".join(
            f"{name} {str(value).lower()}" for name, value in document["checks"].items()
        )
    )
    for failure in document["failures"]:
        lines.append(
            f"failure {failure['code']} {failure['sample_id'] or '-'} :: {failure['detail']}"
        )
    return lines