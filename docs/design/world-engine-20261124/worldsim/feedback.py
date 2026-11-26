"""Five feedback loops and a simple stability monitor."""
from __future__ import annotations

from dataclasses import dataclass, field
from statistics import mean, pstdev


@dataclass(frozen=True)
class LoopSpec:
    loop_id: str
    nodes: tuple[str, ...]
    polarity: str
    gain: float
    delay_days: int
    damping: float
    tipping_threshold: float | None = None


LOOPS = (
    LoopSpec("L1_grass_grazing", ("grass", "insect", "wolf"), "negative", 0.45, 3, 0.35, 3.0),
    LoopSpec("L2_water_grass", ("water", "soil", "grass"), "positive", 0.30, 5, 0.40, 5.0),
    LoopSpec("L3_food_health", ("food", "health", "labor"), "positive", 0.35, 2, 0.30, 0.25),
    LoopSpec("L4_price_supply", ("price", "supply", "demand"), "negative", 0.50, 1, 0.45, None),
    LoopSpec("L5_skill_output", ("skill", "output", "income"), "positive", 0.40, 10, 0.25, None),
)


@dataclass
class LoopMonitor:
    history: dict[str, list[float]] = field(default_factory=dict)
    warnings: list[str] = field(default_factory=list)

    def record(self, loop_id: str, value: float) -> None:
        self.history.setdefault(loop_id, []).append(float(value))

    def evaluate(self) -> dict:
        report = {}
        for spec in LOOPS:
            values = self.history.get(spec.loop_id, [])
            if not values:
                report[spec.loop_id] = {"n": 0, "ok": False}
                continue
            tail = values[-30:]
            m = mean(tail)
            sd = pstdev(tail) if len(tail) > 1 else 0.0
            bounded = all(-10.0 <= v <= 10.0 for v in values)
            tipping = spec.tipping_threshold is not None and tail[-1] < spec.tipping_threshold
            if not bounded:
                self.warnings.append(f"{spec.loop_id}: out of bounds")
            if tipping:
                self.warnings.append(f"{spec.loop_id}: below tipping threshold")
            report[spec.loop_id] = {
                "n": len(values),
                "last": round(values[-1], 4),
                "mean": round(m, 4),
                "sd": round(sd, 4),
                "bounded": bounded,
                "tipping": tipping,
            }
        return report

    def as_dict(self) -> dict:
        return {"history": self.history, "warnings": self.warnings, "report": self.evaluate()}
