"""P0 world simulation constants.

All numeric values are design defaults, not calibrated measurements.
They are deliberately conservative: the goal is a closed, reproducible loop,
not a physically accurate Earth.
"""
from __future__ import annotations

from dataclasses import dataclass


GRID_N = 5
CELL_COUNT = GRID_N * GRID_N
DAYS = 365
N_NPCS = 5
MEMORY_PACKET_CHARS = 800
MEMORY_RETENTION_DAYS = 30

# Biomass units are abstract "kg biomass"; water is "m3"; soil is "kg nutrient".
INITIAL_CELL_WATER = 120.0
INITIAL_CELL_SOIL = 80.0
INITIAL_GRASS = 25.0
INITIAL_INSECT = 4.0
INITIAL_WOLF = 0.8

INITIAL_NPC_FOOD = 18.0
INITIAL_NPC_WATER = 8.0
INITIAL_NPC_WOOD = 4.0
INITIAL_NPC_MONEY = 12.0

INITIAL_MARKET_FOOD = 80.0
INITIAL_MARKET_WATER = 60.0
INITIAL_MARKET_WOOD = 30.0
INITIAL_BANK_MONEY = 200.0

MAX_GRASS_PER_CELL = 80.0
MAX_INSECT_PER_CELL = 30.0
MAX_WOLF_PER_CELL = 6.0
GRASS_CAPACITY_PER_SOIL = 1.0

# Runtime budget, P0 (5 NPC, 365 days).
MAX_MODEL_CALLS_P0 = 0          # P0 has no LLM calls; all decisions are rule-based.
MAX_THOUGHTS_P0 = N_NPCS * DAYS * 3
MAX_TOKENS_P0 = 0
MAX_CPU_SECONDS_P0 = 30.0
MAX_P95_STEP_MS_P0 = 50.0

# Watershed -> settlement coupling (P0 defaults, not final values).
# These are explicit World parameters, not locked constants:
# - cell_area_m2=None keeps the legacy abstract water unit;
# - set cell_area_m2 to convert rainfall mm into m3 for a chosen cell area;
# - watershed_share and watershed_cap_m3 can be overridden per run;
# - cap_m3=None disables the daily cap and exposes the uncapped inflow.
WATERSHED_SHARE = 0.0005
WATERSHED_INFLOW_CAP_M3 = 6.0
CELL_RAIN_CAPTURE_FRACTION = 0.55

# Ledger tolerance.
EPS = 1e-9


@dataclass(frozen=True)
class Scenario:
    name: str
    rain_factor: float
    drought_day: int | None = None
    drought_factor: float = 1.0
    epidemic_day: int | None = None
    epidemic_mortality: float = 0.0

    def rain_multiplier(self, day: int) -> float:
        if self.drought_day is not None and day >= self.drought_day:
            return self.rain_factor * self.drought_factor
        return self.rain_factor

    def health_shock(self, day: int) -> float:
        if self.epidemic_day is not None and day == self.epidemic_day:
            return self.epidemic_mortality
        return 0.0


SCENARIOS = {
    "normal": Scenario("normal", rain_factor=1.0),
    "drought": Scenario("drought", rain_factor=1.0, drought_day=60, drought_factor=0.35),
    "epidemic": Scenario("epidemic", rain_factor=1.0, epidemic_day=120, epidemic_mortality=0.35),
}
