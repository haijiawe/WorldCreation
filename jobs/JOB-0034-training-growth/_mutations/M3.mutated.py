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
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any, Iterator

from .dataset import (
    DEFAULT_EVAL_EVERY,
    ENTITY_ID_COUNTER_BITS,
    ENTITY_ID_MAX_COUNTER,
    ENTITY_KIND_BEING,
    SPLITS,
    assign_splits,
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
    content = {
        key: sample[key] for key in SAMPLE_HASH_KEYS if key != 'messages'
    }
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


def read_growth_archive(archive_dir: Path | str) -> GrowthScan:
    """Read every growth event of one archive directory (streaming, defensive)."""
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
        "sample_id": f"{record.world_id}:{record.tick}:{record.event_id}",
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
) -> dict[str, Any]:
    """Export ``<out>/growth_samples.jsonl`` + ``<out>/growth_manifest.json``."""
    _validate_eval_every(eval_every)
    salt = validate_anon_salt(anon_salt)
    stamp = validate_exported_at(exported_at)

    scan = read_growth_archive(archive_dir)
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


def _read_export(samples_path: Path) -> list[dict[str, Any]]:
    """Parse an exported samples file, rejecting malformed lines instead of guessing."""
    raw = samples_path.read_bytes()
    samples: list[dict[str, Any]] = []
    for lineno, line in enumerate(raw.decode("utf-8").splitlines(), start=1):
        if not line.strip():
            continue
        where = f"{GROWTH_JSONL_NAME}:{lineno}"
        try:
            sample = json.loads(line)
        except json.JSONDecodeError as exc:
            raise DataError(f"{where}: malformed JSON: {exc.msg}", code="growth-dataset-json") from None
        _validate_exported_sample(sample, where=where)
        samples.append(sample)
    return samples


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
) -> GrowthVerification:
    """Re-derive the export from the archive and check every binding.

    Fails (exit 1) when the export was edited, when a sample has no source event,
    when a source event is missing from the export, or when either digest does not
    match what the archive actually produces. Read-only: nothing is written.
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
    samples = _read_export(samples_path)
    raw = samples_path.read_bytes()
    dataset_hash = hashlib.sha256(raw).hexdigest()

    failures: list[dict[str, str]] = []
    manifest_path = dataset_path / GROWTH_MANIFEST_NAME
    manifest: dict[str, Any] = {}
    if not manifest_path.is_file():
        failures.append(
            {"code": "manifest-missing", "sample_id": "", "detail": f"{GROWTH_MANIFEST_NAME} is missing"}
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
        split_counts = {name: 0 for name in SPLITS}
        for sample in samples:
            split_counts[sample["split"]] += 1
        if manifest.get("sample_count") != len(samples) or manifest.get("split_counts") != split_counts:
            failures.append(
                {
                    "code": "manifest-count-mismatch",
                    "sample_id": "",
                    "detail": "manifest sample_count/split_counts do not match the samples file",
                }
            )

    seen: set[str] = set()
    sample_ids_unique = True
    for sample in samples:
        sample_id = str(sample["sample_id"])
        if sample_id in seen:
            sample_ids_unique = False
            failures.append(
                {"code": "unknown-sample", "sample_id": sample_id, "detail": "duplicate sample_id"}
            )
        seen.add(sample_id)

    scan = read_growth_archive(archive_dir)
    derived_samples, _skipped, _dropped = build_growth_samples(
        scan,
        eval_every=_validate_eval_every(eval_every if eval_every is not None else manifest.get("eval_every", DEFAULT_EVAL_EVERY)),
        anon_salt=salt,
    )
    derived = {str(sample["sample_id"]): sample for sample in derived_samples}

    sample_hash_ok = True
    input_hash_ok = True
    content_ok = True
    for sample in samples:
        sample_id = str(sample["sample_id"])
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
        source = derived.get(sample_id)
        if source is None:
            content_ok = False
            failures.append(
                {
                    "code": "unknown-sample",
                    "sample_id": sample_id,
                    "detail": "no growth event in the archive produces this sample_id",
                }
            )
            continue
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

    for sample_id in sorted(set(derived) - seen):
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
        "sample_count": len(samples),
        "derived_sample_count": len(derived_samples),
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