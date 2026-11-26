"""Deterministic de-identification for growth-record exports (CAP-080).

The registry row for CAP-080 names two acceptance facts, and this module exists
for the first of them: **the export is redacted**. A growth journal is written by
the world simulation, so it is full of exactly the things a training export must
not carry: being names, place names, world names, and free text in which a player
may have typed an e-mail address, a path or a token.

Rules (closed set, :data:`REDACTION_RULES`)
-------------------------------------------

======  ==========================  ==========================================
id      rule                        effect
======  ==========================  ==========================================
R1      ``r1-field-allowlist``      only allow-listed payload fields are read;
                                    ``name``/``email``/``address``-style keys are
                                    never copied. Enforced by the sample builder
                                    in ``growth.py``; recorded here so the manifest
                                    can list every rule that shaped a sample.
R2      ``r2-name-dictionary``      every dictionary identifier becomes a typed
                                    placeholder (``[being]``/``[place]``/``[world]``)
R3      ``r3-email``                ``[email]``
R4      ``r4-url``                  ``[url]``
R5      ``r5-filesystem-path``      ``[path]`` (drive letters, UNC, POSIX trees)
R6      ``r6-opaque-id``            32/64-character hex tokens become ``[id]``
R7      ``r7-secret-token``         API-key / ``Bearer`` shapes become ``[secret]``
======  ==========================  ==========================================

Why the output cannot be reversed
---------------------------------

Redaction here is **lossy, not a pseudonymisation of the name**: a name is
replaced by the string ``[being]``, so the name is not present in the artifact in
any encoded form -- not plaintext, not a hash, not a truncated digest. The
pseudonymous ``being_anon`` token in the provenance block is computed from the
128-bit ``being_id`` (see :func:`worldcreation_training.growth.being_anon`), never
from the name, so it cannot be used as a guess-verifier either: two records that
differ only in the being's name export to identical bytes. ``tests/test_redact.py``
asserts exactly that invariance, which is the falsifiable form of "irreversible".

Idempotence
-----------

Redaction is idempotent *by construction*: the text is split on existing
``[type]`` placeholders and only the segments between them are rewritten. A
second pass therefore finds nothing to replace, even when a dictionary entry
happens to be spelled ``email``. "Redact the same sample twice, get the same
bytes" is a test, not a hope.

Determinism
-----------

No clock, no randomness, no environment lookup. The same ``(text, dictionary)``
pair always produces the same bytes; dictionary matching is longest-first so
``青石镇北门`` is not clipped to ``青石镇`` plus a stray ``北门``.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from typing import Iterable

#: Closed set of rule ids, in execution order. A new rule is a contract change.
REDACTION_RULES: tuple[str, ...] = (
    "r1-field-allowlist",
    "r2-name-dictionary",
    "r3-email",
    "r4-url",
    "r5-filesystem-path",
    "r6-opaque-id",
    "r7-secret-token",
)

#: Placeholder written for each rule. ``R1`` has no placeholder: it *drops* the
#: field instead of rewriting it, which is why it never appears in ``applied``.
PLACEHOLDERS: dict[str, str] = {
    "r2-name-dictionary": "[being]",  # category-dependent, see RedactionDictionary
    "r3-email": "[email]",
    "r4-url": "[url]",
    "r5-filesystem-path": "[path]",
    "r6-opaque-id": "[id]",
    "r7-secret-token": "[secret]",
}

#: Every placeholder shape this module can emit. Existing placeholders are
#: preserved verbatim, which is what makes a second pass a no-op.
_PLACEHOLDER_RE = re.compile(r"(\[(?:being|place|world|email|url|path|id|secret)\])")

_EMAIL_RE = re.compile(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}")
_URL_RE = re.compile(r"(?i)\b(?:https?|ftp|file)://[^\s<>\"']+")
_DRIVE_PATH_RE = re.compile(r"(?i)\b[a-z]:(?:[\\/][^\s<>\"'|,;]*)+")
_UNC_PATH_RE = re.compile(r"\\\\[^\s<>\"'|,;]+")
_POSIX_PATH_RE = re.compile(r"(?<![\w.:/\-])/(?:[^\s<>\"'|,;/]+/)+[^\s<>\"'|,;]*")
_OPAQUE_ID_RE = re.compile(r"(?<![0-9a-fA-F])[0-9a-fA-F]{64}(?![0-9a-fA-F])|(?<![0-9a-fA-F])[0-9a-fA-F]{32}(?![0-9a-fA-F])")
_SECRET_RE = re.compile(
    r"(?i)\b(?:"
    r"(?:sk|rk|pk|ak|ghp|gho|ghs|ghu|xox[baprs])[-_][a-z0-9_-]{8,}"
    r"|bearer\s+[a-z0-9._~+/=\-]{8,}"
    r")\b"
)


@dataclass(frozen=True)
class RedactionOutcome:
    """The redacted text plus the rules that actually fired and how often."""

    text: str
    applied: dict[str, int] = field(default_factory=dict)

    @property
    def rules(self) -> tuple[str, ...]:
        """Fired rule ids, sorted: the sample-level ``redaction.rules`` list."""
        return tuple(sorted(self.applied))


def _normalise(values: Iterable[str], *, field_name: str) -> tuple[str, ...]:
    """Strip, drop empties, de-duplicate and sort so the dictionary is stable."""
    names: set[str] = set()
    for value in values:
        if not isinstance(value, str):
            raise ValueError(f"{field_name} entries must be strings")
        name = value.strip()
        if name:
            names.add(name)
    return tuple(sorted(names))


class RedactionDictionary:
    """The identifiers this export must never leak: being, place and world names.

    Matching is case-insensitive and longest-first. When one string is registered
    in two categories, ``being`` wins over ``place``, which wins over ``world``;
    that precedence is fixed so a dictionary can be rebuilt byte-for-byte.
    """

    __slots__ = ("being_names", "place_names", "world_names", "_pattern", "_by_lower")

    def __init__(
        self,
        *,
        being_names: Iterable[str] = (),
        place_names: Iterable[str] = (),
        world_names: Iterable[str] = (),
    ) -> None:
        self.being_names = _normalise(being_names, field_name="being_names")
        self.place_names = _normalise(place_names, field_name="place_names")
        self.world_names = _normalise(world_names, field_name="world_names")

        by_lower: dict[str, str] = {}
        for name in self.world_names:
            by_lower[name.lower()] = "[world]"
        for name in self.place_names:
            by_lower[name.lower()] = "[place]"
        for name in self.being_names:
            by_lower[name.lower()] = "[being]"
        self._by_lower = by_lower

        if by_lower:
            ordered = sorted(by_lower, key=lambda name: (-len(name), name))
            self._pattern: re.Pattern[str] | None = re.compile(
                "|".join(re.escape(name) for name in ordered),
                re.IGNORECASE | re.UNICODE,
            )
        else:
            self._pattern = None

    @property
    def entries(self) -> int:
        """How many identifiers the dictionary holds (the manifest's count)."""
        return len(self.being_names) + len(self.place_names) + len(self.world_names)

    def is_empty(self) -> bool:
        return self.entries == 0

    def scrub(self, text: str, applied: dict[str, int]) -> str:
        """Replace every dictionary identifier, counting replacements."""
        if self._pattern is None:
            return text
        by_lower = self._by_lower

        def replace(match: re.Match[str]) -> str:
            return by_lower[match.group(0).lower()]

        redacted, count = self._pattern.subn(replace, text)
        if count:
            applied["r2-name-dictionary"] = applied.get("r2-name-dictionary", 0) + count
        return redacted


def _apply_patterns(text: str, applied: dict[str, int]) -> str:
    """Run R3..R7 in the frozen order, counting what each one replaced."""
    stages = (
        ("r3-email", _EMAIL_RE, "[email]"),
        ("r4-url", _URL_RE, "[url]"),
        ("r5-filesystem-path", _DRIVE_PATH_RE, "[path]"),
        ("r5-filesystem-path", _UNC_PATH_RE, "[path]"),
        ("r5-filesystem-path", _POSIX_PATH_RE, "[path]"),
        ("r6-opaque-id", _OPAQUE_ID_RE, "[id]"),
        ("r7-secret-token", _SECRET_RE, "[secret]"),
    )
    for rule, pattern, placeholder in stages:
        text, count = pattern.subn(placeholder, text)
        if count:
            applied[rule] = applied.get(rule, 0) + count
    return text


def redact_text(text: str, dictionary: RedactionDictionary) -> RedactionOutcome:
    """Return ``text`` with every identifiable token replaced by a placeholder.

    Existing placeholders are left alone (idempotence), and every rule that fired
    is reported so a sample can carry the exact list in its provenance block.
    """
    applied: dict[str, int] = {}
    # re.split with one capture group: even indices are text, odd ones are
    # already-redacted placeholders and are copied through untouched.
    pieces = _PLACEHOLDER_RE.split(text)
    out: list[str] = []
    for index, piece in enumerate(pieces):
        if index % 2 == 1:
            out.append(piece)
            continue
        if piece:
            piece = dictionary.scrub(piece, applied)
            piece = _apply_patterns(piece, applied)
        out.append(piece)
    return RedactionOutcome(text="".join(out), applied=applied)


def redact_fields(
    values: dict[str, str], dictionary: RedactionDictionary
) -> tuple[dict[str, str], dict[str, int]]:
    """Redact every value of a field map; return ``(redacted, applied)``.

    Counting is summed across fields, so the caller gets one honest record of
    what redaction changed inside this sample.
    """
    applied: dict[str, int] = {}
    redacted: dict[str, str] = {}
    for key in values:
        outcome = redact_text(values[key], dictionary)
        redacted[key] = outcome.text
        for rule, count in outcome.applied.items():
            applied[rule] = applied.get(rule, 0) + count
    return redacted, applied