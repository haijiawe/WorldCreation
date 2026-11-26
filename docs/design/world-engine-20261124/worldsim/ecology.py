"""Reduced ecology equations used by the P0 world.

These are design heuristics, not calibrated ecological models. They are
deliberately simple and monotone so the ledger and conservation checks can be
verified first.
"""
from __future__ import annotations

import math


def evapotranspiration(water: float, temperature_c: float) -> float:
    if water <= 0:
        return 0.0
    heat = max(0.0, temperature_c) / 30.0
    return min(water, 0.015 * water * (1.0 + heat))


def grass_growth(grass: float, water: float, soil: float, temperature_c: float, capacity: float) -> float:
    if grass <= 0 or capacity <= grass or soil <= 0 or water <= 0:
        return 0.0
    water_factor = min(1.0, water / 40.0)
    temp_factor = math.exp(-((temperature_c - 18.0) / 18.0) ** 2)
    soil_factor = min(1.0, soil / 60.0)
    growth = 0.08 * grass * (1.0 - grass / capacity) * water_factor * temp_factor * soil_factor
    return max(0.0, min(capacity - grass, growth))


def insect_growth(insect: float, grass: float, max_insect: float) -> float:
    if insect <= 0 or grass <= 0 or max_insect <= insect:
        return 0.0
    food_factor = min(1.0, grass / 20.0)
    births = 0.12 * insect * (1.0 - insect / max_insect) * food_factor
    deaths = 0.03 * insect
    return births - deaths


def wolf_growth(wolf: float, insect: float, max_wolf: float) -> float:
    if wolf <= 0 or insect <= 0 or max_wolf <= wolf:
        return 0.0
    food_factor = min(1.0, insect / 10.0)
    births = 0.06 * wolf * (1.0 - wolf / max_wolf) * food_factor
    deaths = 0.02 * wolf
    return births - deaths
