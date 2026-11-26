"""Map the 5x5 world grid to 25 subcatchments of the 10 km2 watershed.

20 x 50 watershed cells / 5 x 5 world cells = 4 x 10 cells per block.
Each world cell therefore owns 40 watershed cells (0.4 km2).
This is a spatial mapping for P0, not a calibrated hydrological model.
"""
from __future__ import annotations

from dataclasses import dataclass

from .watershed import CELL_M, GRID_X, GRID_Y, STORM_RUNOFF_COEFF, WatershedCell

WORLD_N = 5
BLOCK_X = GRID_X // WORLD_N  # 4
BLOCK_Y = GRID_Y // WORLD_N  # 10
CELLS_PER_BLOCK = BLOCK_X * BLOCK_Y  # 40


@dataclass(frozen=True)
class Subcatchment:
    x: int
    y: int
    cells: tuple[WatershedCell, ...]

    @property
    def area_m2(self) -> float:
        return len(self.cells) * CELL_M * CELL_M


class SubcatchmentMap:
    def __init__(self, cells: list[WatershedCell]) -> None:
        blocks: dict[tuple[int, int], list[WatershedCell]] = {}
        for cell in cells:
            blocks.setdefault((cell.x // BLOCK_X, cell.y // BLOCK_Y), []).append(cell)
        self.blocks: dict[tuple[int, int], Subcatchment] = {
            key: Subcatchment(x=key[0], y=key[1], cells=tuple(value))
            for key, value in blocks.items()
        }
        if len(self.blocks) != WORLD_N * WORLD_N or any(len(s.cells) != CELLS_PER_BLOCK for s in self.blocks.values()):
            raise ValueError("subcatchment map must cover exactly 25 blocks of 40 cells")

    def inflow_for_cell(
        self,
        rain_mm: float,
        x: int,
        y: int,
        share: float = 0.0005,
        cap_m3: float | None = 0.24,
        runoff_coeff: float = STORM_RUNOFF_COEFF,
    ) -> float:
        if rain_mm <= 0 or share <= 0 or (cap_m3 is not None and cap_m3 < 0):
            return 0.0
        block = self.blocks[(x, y)]
        runoff_m3 = rain_mm * runoff_coeff * block.area_m2 / 1000.0
        raw = runoff_m3 * share
        return raw if cap_m3 is None else min(raw, cap_m3)

    def inflow_by_cell(
        self,
        rain_mm: float,
        share: float = 0.0005,
        cap_m3: float | None = 0.24,
        runoff_coeff: float = STORM_RUNOFF_COEFF,
    ) -> dict[tuple[int, int], float]:
        return {
            (x, y): self.inflow_for_cell(rain_mm, x, y, share=share, cap_m3=cap_m3, runoff_coeff=runoff_coeff)
            for y in range(WORLD_N)
            for x in range(WORLD_N)
        }
