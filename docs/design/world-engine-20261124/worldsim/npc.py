"""NPCs, traits, genomes and rule-based decisions for the P0 slice."""
from __future__ import annotations

import random
from dataclasses import dataclass, field

from .config import (
    INITIAL_NPC_FOOD,
    INITIAL_NPC_MONEY,
    INITIAL_NPC_WATER,
    INITIAL_NPC_WOOD,
    MEMORY_PACKET_CHARS,
)
from .learning import SKILLS, SkillSet, TalentProfile
from .memory import MemoryBank


LOCI_COUNT = 16
ROLES = ("forager", "farmer", "hunter", "craftsman", "trader")


def clamp(value: float, low: float = 0.0, high: float = 1.0) -> float:
    return max(low, min(high, value))


@dataclass
class Genome:
    """Compressed polygenic model: 16 additive loci, not a real genome."""
    loci: list[float]

    @classmethod
    def random(cls, rng: random.Random) -> "Genome":
        return cls([rng.uniform(0.05, 0.95) for _ in range(LOCI_COUNT)])

    def potentials(self) -> dict[str, float]:
        result = {}
        for i, skill in enumerate(SKILLS):
            vals = [self.loci[(i * 2 + j) % LOCI_COUNT] for j in range(3)]
            result[skill] = clamp(0.15 + 0.75 * (sum(vals) / len(vals)), 0.05, 0.95)
        return result

    def talent(self) -> TalentProfile:
        return TalentProfile(self.potentials())

    def child_with(self, other: "Genome", rng: random.Random, mutation_sigma: float = 0.06) -> "Genome":
        child = []
        for a, b in zip(self.loci, other.loci):
            base = (a + b) / 2.0
            child.append(clamp(base + rng.gauss(0.0, mutation_sigma), 0.01, 0.99))
        return Genome(child)


@dataclass
class Needs:
    hunger: float = 0.35
    thirst: float = 0.30
    energy: float = 0.65
    social: float = 0.40

    def step(self, work: float = 0.0, stress: float = 0.0) -> None:
        self.hunger = clamp(self.hunger + 0.025 + work * 0.05)
        self.thirst = clamp(self.thirst + 0.035 + work * 0.04)
        self.energy = clamp(self.energy - 0.020 - work * 0.08 + 0.01)
        self.social = clamp(self.social + 0.012 + stress * 0.01)

    def satisfy_eat(self, amount: float = 1.0) -> None:
        self.hunger = clamp(self.hunger - 0.35 * amount)

    def satisfy_drink(self, amount: float = 1.0) -> None:
        self.thirst = clamp(self.thirst - 0.45 * amount)

    def satisfy_rest(self) -> None:
        self.energy = clamp(self.energy + 0.35)

    def satisfy_social(self) -> None:
        self.social = clamp(self.social - 0.30)


@dataclass
class NPC:
    name: str
    age: int
    sex: str
    role: str
    genome: Genome
    traits: dict[str, float]
    needs: Needs = field(default_factory=Needs)
    skills: SkillSet = field(default_factory=SkillSet)
    memory: MemoryBank = field(init=False)
    food: float = INITIAL_NPC_FOOD
    water: float = INITIAL_NPC_WATER
    wood: float = INITIAL_NPC_WOOD
    goods: float = 0.0
    money: float = INITIAL_NPC_MONEY
    health: float = 1.0
    alive: bool = True
    death_day: int | None = None
    mood: float = 0.55
    stress: float = 0.20
    last_action: str = "none"
    action_counts: dict[str, int] = field(default_factory=dict)
    skill_gain_total: float = 0.0

    def __post_init__(self) -> None:
        self.memory = MemoryBank(self.name, packet_budget=MEMORY_PACKET_CHARS)

    @property
    def talent(self) -> TalentProfile:
        return self.genome.talent()

    def act_count(self, action: str, amount: int = 1) -> None:
        self.action_counts[action] = self.action_counts.get(action, 0) + amount

    def choose_action(self, rng: random.Random, has_market: bool = True) -> tuple[str, str]:
        if not self.alive:
            return "dead", "not alive"
        if self.health < 0.25:
            return "rest", "low health"
        if self.needs.thirst > 0.68:
            return "drink", "thirst"
        if self.needs.hunger > 0.62:
            return "eat", "hunger"
        if self.needs.energy < 0.22:
            return "rest", "low energy"
        if self.needs.social > 0.72:
            return "socialize", "social need"

        role_action = {
            "forager": "forage",
            "farmer": "farm",
            "hunter": "hunt",
            "craftsman": "craft",
            "trader": "trade",
        }[self.role]
        # Traits change the probability, not the legality.
        conscientious = self.traits["conscientiousness"]
        openness = self.traits["openness"]
        if role_action == "trade" and not has_market:
            role_action = "forage"
        if role_action == "craft" and self.wood < 0.5:
            role_action = "forage"
        if role_action == "hunt" and self.health < 0.55:
            role_action = "forage"
        if rng.random() < 0.55 + 0.25 * conscientious:
            return role_action, f"role:{self.role}"
        if rng.random() < 0.35 + 0.25 * openness:
            return "forage", "fallback:forage"
        return "rest", "fallback:rest"

    def apply_health(self, delta: float) -> None:
        self.health = clamp(self.health + delta, 0.0, 1.0)
        if self.health <= 0.0 and self.alive:
            self.alive = False

    def as_dict(self, now_day: int = 0) -> dict:
        return {
            "name": self.name,
            "age": self.age,
            "sex": self.sex,
            "role": self.role,
            "alive": self.alive,
            "death_day": self.death_day,
            "health": round(self.health, 4),
            "food": round(self.food, 4),
            "water": round(self.water, 4),
            "wood": round(self.wood, 4),
            "goods": round(self.goods, 4),
            "money": round(self.money, 4),
            "needs": {k: round(v, 4) for k, v in self.needs.__dict__.items()},
            "traits": {k: round(v, 4) for k, v in self.traits.items()},
            "skills": {k: round(v, 4) for k, v in self.skills.levels.items()},
            "last_action": self.last_action,
            "action_counts": dict(self.action_counts),
            "skill_gain_total": round(self.skill_gain_total, 4),
            "memory_count": len(self.memory.memories),
            "memory_status": self.memory.forget_step(now_day),
        }


def make_population(rng: random.Random, count: int = 5) -> list[NPC]:
    names = ["阿禾", "阿石", "阿岚", "阿木", "阿川", "阿星", "阿土", "阿火"]
    roles = list(ROLES)
    npcs: list[NPC] = []
    for i in range(count):
        role = roles[i % len(roles)]
        traits = {
            "openness": rng.uniform(0.25, 0.85),
            "conscientiousness": rng.uniform(0.25, 0.85),
            "extraversion": rng.uniform(0.20, 0.80),
            "agreeableness": rng.uniform(0.25, 0.85),
            "neuroticism": rng.uniform(0.15, 0.75),
        }
        npc = NPC(
            name=names[i % len(names)],
            age=rng.randint(18, 55),
            sex="female" if i % 2 == 0 else "male",
            role=role,
            genome=Genome.random(rng),
            traits=traits,
        )
        # Starting skill differs by role, but it is still a starting point.
        npc.skills.add(role_skill_for(role), rng.uniform(0.12, 0.28))
        npcs.append(npc)
    return npcs


def role_skill_for(role: str) -> str:
    return {
        "forager": "foraging",
        "farmer": "farming",
        "hunter": "hunting",
        "craftsman": "crafting",
        "trader": "trading",
    }[role]
