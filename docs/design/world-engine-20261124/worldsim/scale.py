"""Scale registry: one place to declare each module's grid, step and LOD rule."""
from __future__ import annotations

from dataclasses import dataclass


REQUIRED_MODULES = ("climate", "water", "soil", "ecology", "npc", "economy")


@dataclass(frozen=True)
class ScaleEntry:
    module: str
    grid_id: str
    dt_days: float
    aggregation: str
    conservation_fix: str
    lod_rule: str


class ScaleRegistry:
    def __init__(self) -> None:
        self._entries: dict[str, ScaleEntry] = {}

    def register(self, entry: ScaleEntry) -> None:
        if entry.module in self._entries:
            raise ValueError(f"module already registered: {entry.module}")
        self._entries[entry.module] = entry

    def get(self, module: str) -> ScaleEntry:
        return self._entries[module]

    def validate(self) -> list[str]:
        missing = [m for m in REQUIRED_MODULES if m not in self._entries]
        return missing

    def as_table(self) -> list[dict]:
        return [entry.__dict__.copy() for entry in self._entries.values()]


def default_registry() -> ScaleRegistry:
    registry = ScaleRegistry()
    registry.register(ScaleEntry("climate", "grid_5x5", 1.0, "cell_mean", "water_balance", "coarse_if_far"))
    registry.register(ScaleEntry("water", "grid_5x5", 1.0, "cell_sum", "river_conservation", "coarse_if_far"))
    registry.register(ScaleEntry("soil", "grid_5x5", 1.0, "cell_sum", "nutrient_balance", "coarse_if_far"))
    registry.register(ScaleEntry("ecology", "grid_5x5", 1.0, "functional_group_sum", "biomass_balance", "coarse_if_far"))
    registry.register(ScaleEntry("npc", "agent", 1.0, "individual", "ledger_post", "none"))
    registry.register(ScaleEntry("economy", "settlement", 1.0, "market_clearing", "money_conservation", "coarse_if_far"))
    return registry
