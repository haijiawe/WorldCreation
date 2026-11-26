"""Bounded NPC memory bank.

The bank itself is never placed in a prompt. Retrieval returns a fixed-budget
``memory_packet`` assembled from ranked fragments. Forgetting changes retrieval
strength, not the audit log.
"""
from __future__ import annotations

import math
import re
from dataclasses import dataclass, field


_TOKEN_RE = re.compile(r"[\w\u4e00-\u9fff]+")


def _tokens(text: str) -> set[str]:
    return {t.lower() for t in _TOKEN_RE.findall(text)}


@dataclass
class Memory:
    memory_id: str
    day: int
    kind: str
    text: str
    importance: float = 0.5
    emotion: float = 0.0
    confidence: float = 0.8
    source: str = "experienced"
    decay_rate: float = 0.01
    access_count: int = 0
    last_access_day: int = 0
    ttl_days: int | None = None

    def age(self, now_day: int) -> int:
        return max(0, now_day - self.day)

    def strength(self, now_day: int) -> float:
        age = self.age(now_day)
        if self.ttl_days is not None and age > self.ttl_days:
            return 0.0
        base = self.importance * self.confidence
        decay = math.exp(-self.decay_rate * age)
        boost = 1.0 + 0.15 * self.access_count
        return max(0.0, min(1.0, base * decay * boost))

    def status(self, now_day: int) -> str:
        s = self.strength(now_day)
        if s >= 0.35:
            return "active"
        if s >= 0.12:
            return "dormant"
        return "archive"


class MemoryBank:
    def __init__(self, owner: str, packet_budget: int = 800):
        self.owner = owner
        self.packet_budget = packet_budget
        self.memories: list[Memory] = []
        self._next = 0

    def add(
        self,
        day: int,
        kind: str,
        text: str,
        importance: float = 0.5,
        emotion: float = 0.0,
        confidence: float = 0.8,
        source: str = "experienced",
        decay_rate: float = 0.01,
        ttl_days: int | None = None,
    ) -> Memory:
        self._next += 1
        memory = Memory(
            memory_id=f"m{self._next:04d}",
            day=day,
            kind=kind,
            text=text,
            importance=max(0.0, min(1.0, importance)),
            emotion=max(-1.0, min(1.0, emotion)),
            confidence=max(0.0, min(1.0, confidence)),
            source=source,
            decay_rate=max(0.0, decay_rate),
            ttl_days=ttl_days,
        )
        self.memories.append(memory)
        return memory

    def retrieve(self, query: str, now_day: int, limit: int = 8) -> list[Memory]:
        q = _tokens(query)
        ranked: list[tuple[float, Memory]] = []
        for memory in self.memories:
            strength = memory.strength(now_day)
            if strength <= 0:
                continue
            relevance = 1.0 if not q else len(q & _tokens(memory.text)) / max(1, len(q))
            recency = math.exp(-0.02 * memory.age(now_day))
            emotion = abs(memory.emotion) * 0.3
            score = (
                0.35 * relevance
                + 0.20 * recency
                + 0.20 * memory.importance
                + 0.10 * memory.confidence
                + 0.10 * emotion
                + 0.05 * strength
            )
            ranked.append((score, memory))
        ranked.sort(key=lambda pair: (-pair[0], pair[1].memory_id))
        chosen = [m for _, m in ranked[:limit]]
        for m in chosen:
            m.access_count += 1
            m.last_access_day = now_day
        return chosen

    def memory_packet(self, query: str, now_day: int, limit: int = 8) -> str:
        lines: list[str] = []
        used = 0
        for memory in self.retrieve(query, now_day, limit=limit):
            line = f"[{memory.kind}|{memory.day}|{memory.confidence:.2f}] {memory.text}"
            if used + len(line) + 1 > self.packet_budget:
                remaining = self.packet_budget - used - 1
                if remaining <= 8:
                    break
                line = line[:remaining]
            lines.append(line)
            used += len(line) + 1
        return "\n".join(lines)

    def forget_step(self, now_day: int) -> dict:
        counts = {"active": 0, "dormant": 0, "archive": 0}
        for memory in self.memories:
            counts[memory.status(now_day)] += 1
        return counts

    def consolidate(self, now_day: int, max_active: int = 24) -> None:
        """Nightly compression: keep the strongest active memories, demote the rest."""
        active = [m for m in self.memories if m.status(now_day) == "active"]
        active.sort(key=lambda m: -m.strength(now_day))
        for m in active[max_active:]:
            m.decay_rate = max(m.decay_rate, 0.03)

    def as_dict(self) -> dict:
        return {
            "owner": self.owner,
            "packet_budget": self.packet_budget,
            "count": len(self.memories),
            "memories": [m.__dict__.copy() for m in self.memories],
        }
