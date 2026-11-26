"""M2 10 km² watershed slice: deterministic daily water balance.

This is intentionally small and explicit:
- 20 x 50 cells at 100 m = 1,000 cells = 10 km².
- One soil bucket per cell (mm).
- One storm day (80 mm) plus a simple 6-hour peak-flow estimate.
- No GIS import, no external data, no hidden randomness.

The runoff coefficient is calibrated against Alptal/Erlenbach (0.735); all other
numbers are design defaults, not calibrated measurements of a 10 km² basin.
"""
from __future__ import annotations

import hashlib
import json
import math
from dataclasses import dataclass, field


CELL_M = 100.0
GRID_X = 20
GRID_Y = 50
CELL_COUNT = GRID_X * GRID_Y
AREA_M2 = CELL_COUNT * CELL_M * CELL_M
SOIL_CAPACITY_MM = 150.0
INITIAL_SOIL_MM = 60.0
CHANNEL_WIDTH_M = 8.5
CHANNEL_SLOPE = 0.002
MANNING_N = 0.030
FLOOD_DEPTH_M = 1.5
DESIGN_RUNOFF_COEFF = 0.53
CALIBRATED_RUNOFF_COEFF = 0.735  # Alptal/Erlenbach 1978-2025 median; see calibration.py
STORM_RUNOFF_COEFF = CALIBRATED_RUNOFF_COEFF
STORM_PEAK_FACTOR = 2.5


@dataclass
class WatershedCell:
    x: int
    y: int
    elevation_m: float
    soil_mm: float = INITIAL_SOIL_MM
    is_channel: bool = False


@dataclass
class WatershedReport:
    area_km2: float
    cells: int
    rain_mm: float
    runoff_mm: float
    et_mm: float
    infiltration_mm: float
    deep_percolation_mm: float
    soil_start_mm: float
    soil_end_mm: float
    soil_after_storm_mm: float
    runoff_m3: float
    average_flow_m3s: float
    peak_flow_6h_m3s: float
    river_depth_m: float
    flood: bool
    water_balance_error_mm: float
    runoff_coeff: float
    state_hash: str
    daily: list[dict] = field(default_factory=list)


def _elevation(x: int, y: int) -> float:
    # A shallow valley with a channel near x=10. Pure design terrain.
    base = 100.0 - 1.5 * y
    ridge = 2.0 * math.sin(x / 4.0)
    channel = -1.5 if x == 10 else 0.0
    return base + ridge + channel


def _state_hash(cells: list[WatershedCell]) -> str:
    payload = [
        {"x": c.x, "y": c.y, "e": round(c.elevation_m, 6), "s": round(c.soil_mm, 6), "ch": c.is_channel}
        for c in cells
    ]
    return hashlib.sha256(json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()).hexdigest()[:16]


def manning_depth(flow_m3s: float, width_m: float = CHANNEL_WIDTH_M, slope: float = CHANNEL_SLOPE, n: float = MANNING_N) -> float:
    """Normal depth for a wide rectangular channel, Q = (1/n) * width * d^(5/3) * sqrt(slope)."""
    if flow_m3s <= 0:
        return 0.0
    return ((flow_m3s * n) / (width_m * math.sqrt(slope))) ** (3.0 / 5.0)


class Watershed:
    def __init__(self, runoff_coeff: float = STORM_RUNOFF_COEFF) -> None:
        if not 0.0 <= runoff_coeff <= 1.0:
            raise ValueError("runoff_coeff must be within [0, 1]")
        self.runoff_coeff = runoff_coeff
        self.cells: list[WatershedCell] = []
        for y in range(GRID_Y):
            for x in range(GRID_X):
                self.cells.append(
                    WatershedCell(
                        x=x,
                        y=y,
                        elevation_m=_elevation(x, y),
                        is_channel=(x == 10),
                    )
                )

    @property
    def area_km2(self) -> float:
        return AREA_M2 / 1_000_000.0

    def _storm_step(self, rain_mm: float) -> tuple[float, float, float, float]:
        """Apply one storm day. Returns runoff, et, infiltration, deep percolation (mm)."""
        # Wet soil + storm: use the design runoff coefficient. ET is higher on a wet day.
        runoff_mm = rain_mm * self.runoff_coeff
        infiltration_mm = max(0.0, rain_mm - runoff_mm)
        et_target = min(5.0, 2.0 + 3.0 * (rain_mm / 80.0))

        deep_percolation_mm = 0.0
        actual_et_mm = 0.0
        for cell in self.cells:
            cell.soil_mm += infiltration_mm
            loss = min(cell.soil_mm, et_target)
            cell.soil_mm -= loss
            actual_et_mm += loss
            if cell.soil_mm > SOIL_CAPACITY_MM:
                deep_percolation_mm += cell.soil_mm - SOIL_CAPACITY_MM
                cell.soil_mm = SOIL_CAPACITY_MM
        # ET and deep percolation are reported as areal averages.
        actual_et_mm /= len(self.cells)
        deep_percolation_mm /= len(self.cells)
        return runoff_mm, actual_et_mm, infiltration_mm, deep_percolation_mm

    def _dry_step(self, et_mm: float = 2.0) -> tuple[float, float, float, float]:
        runoff_mm = 0.0
        actual_et = 0.0
        for cell in self.cells:
            loss = min(cell.soil_mm, et_mm)
            cell.soil_mm -= loss
            actual_et += loss
        actual_et /= len(self.cells)
        return runoff_mm, actual_et, 0.0, 0.0

    def stream_inflow_m3(self, rain_mm: float, share: float = 0.0005, cap_m3: float | None = 6.0) -> float:
        """Boundary inflow routed to a settlement.

        P0 abstraction: take a small share of the 10 km2 runoff, capped per day.
        The runoff coefficient is calibrated; share/cap are still P0 abstractions and
this is not a calibrated withdrawal model.
        """
        if rain_mm <= 0 or share <= 0 or (cap_m3 is not None and cap_m3 < 0):
            return 0.0
        runoff_m3 = rain_mm * self.runoff_coeff * AREA_M2 / 1000.0
        raw = runoff_m3 * share
        return raw if cap_m3 is None else min(raw, cap_m3)

    def run_storm_event(self, rain_mm: float = 80.0, days: int = 30, storm_day: int = 1) -> WatershedReport:
        if days < storm_day:
            raise ValueError("days must be >= storm_day")
        soil_start = sum(c.soil_mm for c in self.cells) / len(self.cells)
        total_rain = 0.0
        total_runoff = 0.0
        total_et = 0.0
        total_infiltration = 0.0
        total_deep = 0.0
        soil_after_storm = soil_start
        daily: list[dict] = []

        for day in range(1, days + 1):
            if day == storm_day:
                r, e, i, d = self._storm_step(rain_mm)
                total_rain += rain_mm
                soil_after_storm = sum(c.soil_mm for c in self.cells) / len(self.cells)
            else:
                r, e, i, d = self._dry_step()
            total_runoff += r
            total_et += e
            total_infiltration += i
            total_deep += d
            if day in (1, storm_day - 1, storm_day, storm_day + 1, days):
                daily.append({
                    "day": day,
                    "rain_mm": round(rain_mm if day == storm_day else 0.0, 3),
                    "soil_mean_mm": round(sum(c.soil_mm for c in self.cells) / len(self.cells), 3),
                    "runoff_mm": round(r, 3),
                    "et_mm": round(e, 3),
                })

        soil_end = sum(c.soil_mm for c in self.cells) / len(self.cells)
        runoff_m3 = total_runoff * AREA_M2 / 1000.0
        average_flow = runoff_m3 / 86400.0
        peak_flow = (runoff_m3 / (6 * 3600.0)) * STORM_PEAK_FACTOR
        depth = manning_depth(peak_flow)
        # Areal water balance: rain = runoff + ET + delta soil + deep percolation.
        balance = total_rain - (total_runoff + total_et + (soil_end - soil_start) + total_deep)
        return WatershedReport(
            area_km2=self.area_km2,
            cells=len(self.cells),
            rain_mm=round(total_rain, 3),
            runoff_mm=round(total_runoff, 3),
            et_mm=round(total_et, 3),
            infiltration_mm=round(total_infiltration, 3),
            deep_percolation_mm=round(total_deep, 3),
            soil_start_mm=round(soil_start, 3),
            soil_end_mm=round(soil_end, 3),
            soil_after_storm_mm=round(soil_after_storm, 3),
            runoff_m3=round(runoff_m3, 1),
            average_flow_m3s=round(average_flow, 3),
            peak_flow_6h_m3s=round(peak_flow, 3),
            river_depth_m=round(depth, 3),
            flood=depth >= FLOOD_DEPTH_M,
            water_balance_error_mm=round(balance, 6),
            runoff_coeff=round(self.runoff_coeff, 4),
            state_hash=_state_hash(self.cells),
            daily=daily,
        )
