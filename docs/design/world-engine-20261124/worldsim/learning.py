"""Learning equation and skill bookkeeping."""
from __future__ import annotations

import math
from dataclasses import dataclass, field


SKILLS = ("foraging", "farming", "hunting", "crafting", "trading", "cooking", "social")


@dataclass
class SkillSet:
    levels: dict[str, float] = field(default_factory=lambda: {s: 0.05 for s in SKILLS})
    last_practiced: dict[str, int] = field(default_factory=dict)

    def get(self, skill: str) -> float:
        return self.levels.get(skill, 0.0)

    def add(self, skill: str, delta: float) -> float:
        old = self.get(skill)
        new = max(0.0, min(1.0, old + delta))
        self.levels[skill] = new
        return new - old

    def decay(self, day: int, idle_days: int = 7, rate: float = 0.004) -> dict[str, float]:
        changes = {}
        for skill, level in self.levels.items():
            last = self.last_practiced.get(skill, day)
            idle = max(0, day - last - idle_days)
            if idle > 0 and level > 0:
                delta = min(level, rate * idle)
                self.levels[skill] = level - delta
                changes[skill] = -delta
        return changes


@dataclass(frozen=True)
class TalentProfile:
    """Genetic predisposition, not skill. Values are 0..1 design defaults."""
    potentials: dict[str, float]

    def for_skill(self, skill: str) -> float:
        return self.potentials.get(skill, 0.35)


def learn(
    skills: SkillSet,
    skill: str,
    day: int,
    talent: TalentProfile,
    attention: float,
    feedback_quality: float,
    challenge: float,
    age_factor: float = 1.0,
    k_base: float = 0.06,
    delta: float = 0.004,
    l_max: float = 1.0,
) -> float:
    """One practice bout. No practice means no gain; high talent only raises rate."""
    attention = max(0.0, min(1.0, attention))
    feedback_quality = max(0.0, min(1.0, feedback_quality))
    challenge = max(0.0, min(1.0, challenge))
    level = skills.get(skill)
    k = k_base * age_factor * (0.5 + 0.5 * talent.for_skill(skill))
    gain = k * attention * feedback_quality * challenge * max(0.0, 1.0 - level / l_max)
    loss = delta * level
    net = gain - loss
    skills.add(skill, net)
    skills.last_practiced[skill] = day
    return net


def learning_rate(talent: TalentProfile, skill: str, age_factor: float = 1.0) -> float:
    return 0.06 * age_factor * (0.5 + 0.5 * talent.for_skill(skill))
