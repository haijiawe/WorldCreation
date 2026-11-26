"""P0 world: one settlement, one watershed, five NPCs, one year.

This is a reference implementation of the design's P0 closure. It is not a
full Earth model: it prioritizes determinism, ledger consistency, explicit
source/sink accounting and a runnable benchmark over physical fidelity.
"""
from __future__ import annotations

import math
import random
import time
import hashlib
from dataclasses import dataclass, field

from .budget import RuntimeBudget
from .config import (
    CELL_COUNT,
    DAYS,
    GRID_N,
    INITIAL_BANK_MONEY,
    INITIAL_CELL_SOIL,
    INITIAL_CELL_WATER,
    INITIAL_GRASS,
    INITIAL_INSECT,
    INITIAL_MARKET_FOOD,
    INITIAL_MARKET_WATER,
    INITIAL_MARKET_WOOD,
    INITIAL_NPC_FOOD,
    INITIAL_NPC_MONEY,
    INITIAL_NPC_WATER,
    INITIAL_NPC_WOOD,
    INITIAL_WOLF,
    MAX_GRASS_PER_CELL,
    MAX_INSECT_PER_CELL,
    MAX_MODEL_CALLS_P0,
    MAX_P95_STEP_MS_P0,
    MAX_THOUGHTS_P0,
    MAX_TOKENS_P0,
    MAX_WOLF_PER_CELL,
    MEMORY_PACKET_CHARS,
    SCENARIOS,
    WATERSHED_INFLOW_CAP_M3,
    WATERSHED_SHARE,
    CELL_RAIN_CAPTURE_FRACTION,
    Scenario,
)
from .ecology import evapotranspiration, grass_growth, insect_growth, wolf_growth
from .feedback import LoopMonitor
from .learning import learn
from .ledger import Ledger
from .memory import MemoryBank
from .npc import NPC, make_population
from .rng import SeedTree
from .scale import default_registry
from .subcatchment import SubcatchmentMap
from .watershed import Watershed


def _clamp(value: float, low: float = 0.0, high: float = 1.0) -> float:
    return max(low, min(high, value))


@dataclass
class Cell:
    index: int
    x: int
    y: int
    elevation: float
    settlement: bool = False
    water: float = INITIAL_CELL_WATER
    soil: float = INITIAL_CELL_SOIL
    grass: float = INITIAL_GRASS
    insect: float = INITIAL_INSECT
    wolf: float = INITIAL_WOLF

    @property
    def capacity(self) -> float:
        return min(MAX_GRASS_PER_CELL, 20.0 + 0.8 * self.soil)


@dataclass
class WorldReport:
    scenario: str
    seed: int
    days: int
    day: int
    metrics: dict
    ledger: dict
    feedback: dict
    budget: dict
    scale: dict
    npcs: list[dict]
    market: dict
    events: list[dict]
    daily: list[dict]
    deterministic_digest: str


@dataclass
class World:
    seed: int = 42
    scenario_name: str = "normal"
    grid_n: int = GRID_N
    n_npcs: int = 5
    days: int = DAYS
    watershed_coupling: bool = True
    watershed_mode: str = "grid"
    # Explicit water parameters. None = legacy abstract water unit for cell_area_m2;
    # None cap = no daily cap (use with care; exposes uncapped inflow).
    cell_area_m2: float | None = None
    watershed_share: float = WATERSHED_SHARE
    watershed_cap_m3: float | None = WATERSHED_INFLOW_CAP_M3

    cells: list[Cell] = field(init=False)
    npcs: list[NPC] = field(init=False)
    ledger: Ledger = field(init=False)
    feedback: LoopMonitor = field(init=False)
    budget: RuntimeBudget = field(init=False)
    scale: object = field(init=False)
    scenario: Scenario = field(init=False)
    rng_weather: random.Random = field(init=False)
    rng_npc: random.Random = field(init=False)
    rng_ecology: random.Random = field(init=False)
    rng_event: random.Random = field(init=False)
    day: int = 0
    market: dict = field(init=False)
    events: list[dict] = field(init=False)
    daily: list[dict] = field(init=False)
    watershed: Watershed = field(init=False)
    subcatchments: SubcatchmentMap = field(init=False)
    watershed_inflow_total: float = 0.0

    def __post_init__(self) -> None:
        self.scenario = SCENARIOS[self.scenario_name]
        tree = SeedTree(self.seed)
        self.rng_weather = tree.stream("weather")
        self.rng_npc = tree.stream("npc")
        self.rng_ecology = tree.stream("ecology")
        self.rng_event = tree.stream("event")
        self.ledger = Ledger()
        self.feedback = LoopMonitor()
        self.budget = RuntimeBudget(
            max_model_calls=MAX_MODEL_CALLS_P0,
            max_thoughts=MAX_THOUGHTS_P0,
            max_tokens=MAX_TOKENS_P0,
            max_cpu_seconds=30.0,
            max_p95_step_ms=MAX_P95_STEP_MS_P0,
        )
        self.scale = default_registry()
        if self.watershed_mode not in ("grid", "settlement"):
            raise ValueError("watershed_mode must be 'grid' or 'settlement'")
        if self.cell_area_m2 is not None and self.cell_area_m2 <= 0:
            raise ValueError("cell_area_m2 must be positive when set")
        if not 0.0 <= self.watershed_share <= 1.0:
            raise ValueError("watershed_share must be within [0, 1]")
        if self.watershed_cap_m3 is not None and self.watershed_cap_m3 < 0:
            raise ValueError("watershed_cap_m3 must be non-negative or None")
        self.watershed = Watershed()
        self.subcatchments = SubcatchmentMap(self.watershed.cells)
        self.watershed_inflow_total = 0.0
        self.events = []
        self.daily = []
        self._build_cells()
        self.npcs = make_population(self.rng_npc, self.n_npcs)
        self.market = {
            "food": INITIAL_MARKET_FOOD,
            "water": INITIAL_MARKET_WATER,
            "wood": INITIAL_MARKET_WOOD,
            "goods": 20.0,
            "cash": 40.0,
            "price_food": 1.0,
            "price_water": 0.5,
            "price_wood": 0.8,
            "price_goods": 2.0,
        }
        self._seed_ledger()
        self._event("world_initialized", seed=self.seed, scenario=self.scenario_name, grid_n=self.grid_n)

    # ---------- setup ----------
    def _build_cells(self) -> None:
        self.cells = []
        for y in range(self.grid_n):
            for x in range(self.grid_n):
                idx = y * self.grid_n + x
                elevation = 10.0 + 2.0 * x + 0.5 * y
                self.cells.append(Cell(index=idx, x=x, y=y, elevation=elevation))
        # P0 settlement sits in the lowest cell (valley/water access), not the geometric center.
        lowest = min(self.cells, key=lambda c: (c.elevation, c.index))
        lowest.settlement = True

    def _seed_ledger(self) -> None:
        for cell in self.cells:
            self.ledger.mint("water", cell_account(cell.index, "water"), cell.water, "initial", 0)
            self.ledger.mint("soil", cell_account(cell.index, "soil"), cell.soil, "initial", 0)
            for kind, value in (("grass", cell.grass), ("insect", cell.insect), ("wolf", cell.wolf)):
                self.ledger.mint("biomass", cell_account(cell.index, kind), value, "initial", 0)
        for npc in self.npcs:
            self.ledger.mint("biomass", npc_account(npc, "food"), npc.food, "initial", 0)
            self.ledger.mint("water", npc_account(npc, "water"), npc.water, "initial", 0)
            self.ledger.mint("wood", npc_account(npc, "wood"), npc.wood, "initial", 0)
        self.ledger.mint("money", "bank:reserve", INITIAL_BANK_MONEY + INITIAL_NPC_MONEY * len(self.npcs), "initial", 0)
        for npc in self.npcs:
            self.ledger.transfer("money", "bank:reserve", npc_account(npc, "money"), INITIAL_NPC_MONEY, "initial:cash", 0)
        for resource, amount in (
            ("biomass", INITIAL_MARKET_FOOD),
            ("water", INITIAL_MARKET_WATER),
            ("wood", INITIAL_MARKET_WOOD),
            ("goods", 20.0),
        ):
            self.ledger.mint(resource, market_account(resource if resource != "biomass" else "food"), amount, "initial:market", 0)
        self.ledger.transfer("money", "bank:reserve", market_account("cash"), self.market["cash"], "initial:market_cash", 0)

    # ---------- accounting helpers ----------
    def _npc_stock(self, npc: NPC, resource: str) -> float:
        return getattr(npc, resource)

    def _set_npc_stock(self, npc: NPC, resource: str, value: float) -> None:
        setattr(npc, resource, value)

    def _add_npc(self, npc: NPC, resource: str, delta: float, reason: str) -> None:
        if delta > 0:
            self.ledger.mint(resource, npc_account(npc, resource), delta, reason, self.day)
        elif delta < 0:
            amount = min(-delta, self._npc_stock(npc, resource))
            if amount > 0:
                self.ledger.burn(resource, npc_account(npc, resource), amount, reason, self.day)
                delta = -amount
        self._set_npc_stock(npc, resource, max(0.0, self._npc_stock(npc, resource) + delta))

    def _add_cell(self, cell: Cell, resource: str, delta: float, reason: str) -> None:
        stock = getattr(cell, resource)
        ledger_resource = "biomass" if resource in ("grass", "insect", "wolf") else resource
        if delta > 0:
            self.ledger.mint(ledger_resource, cell_account(cell.index, resource), delta, reason, self.day)
        elif delta < 0:
            amount = min(-delta, stock)
            if amount > 0:
                self.ledger.burn(ledger_resource, cell_account(cell.index, resource), amount, reason, self.day)
                delta = -amount
        setattr(cell, resource, max(0.0, stock + delta))

    def _transfer_cell_to_npc(self, cell: Cell, cell_kind: str, npc: NPC, npc_kind: str, amount: float, efficiency: float, reason: str) -> float:
        amount = min(amount, getattr(cell, cell_kind))
        if amount <= 0:
            return 0.0
        out = amount * efficiency
        loss = amount - out
        self.ledger.post("biomass", cell_account(cell.index, cell_kind), npc_account(npc, npc_kind), amount, reason, self.day)
        if loss > 1e-9:
            self.ledger.post("biomass", npc_account(npc, npc_kind), f"env:sink:biomass:loss", loss, f"{reason}:loss", self.day)
        setattr(cell, cell_kind, getattr(cell, cell_kind) - amount)
        self._set_npc_stock(npc, npc_kind, self._npc_stock(npc, npc_kind) + out)
        return out

    def _transfer_npc_to_market(self, npc: NPC, resource: str, amount: float, reason: str, price: float) -> bool:
        if amount <= 0 or self._npc_stock(npc, resource) < amount:
            return False
        ledger_resource = "biomass" if resource == "food" else resource
        self.ledger.transfer(ledger_resource, npc_account(npc, resource), market_account(resource), amount, reason, self.day)
        self._set_npc_stock(npc, resource, self._npc_stock(npc, resource) - amount)
        self.market[resource] += amount
        gain = amount * price
        self._transfer_money("market:cash", npc_account(npc, "money"), gain, reason)
        npc.money += gain
        self.market["cash"] -= gain
        return True

    def _transfer_market_to_npc(self, npc: NPC, resource: str, amount: float, reason: str, price: float) -> bool:
        if amount <= 0 or self.market.get(resource, 0.0) < amount:
            return False
        cost = amount * price
        if npc.money < cost or self.market["cash"] < cost:
            return False
        ledger_resource = "biomass" if resource == "food" else resource
        self.ledger.transfer(ledger_resource, market_account(resource), npc_account(npc, resource), amount, reason, self.day)
        self.market[resource] -= amount
        self._set_npc_stock(npc, resource, self._npc_stock(npc, resource) + amount)
        self._transfer_money(npc_account(npc, "money"), "market:cash", cost, reason)
        npc.money -= cost
        self.market["cash"] += cost
        return True

    def _transfer_money(self, debit: str, credit: str, amount: float, reason: str) -> None:
        if amount <= 0:
            return
        self.ledger.post("money", debit, credit, amount, reason, self.day)

    # ---------- weather and water ----------
    def _temperature(self) -> float:
        # Northern-hemisphere-like seasonal cycle, no real geography.
        return 12.0 + 12.0 * math.sin(2.0 * math.pi * (self.day - 80) / 365.0)

    def _rain(self) -> float:
        base = 2.2 + 1.2 * max(0.0, math.sin(2.0 * math.pi * (self.day - 40) / 365.0))
        varied = base * self.rng_weather.uniform(0.6, 1.4)
        return varied * self.scenario.rain_multiplier(self.day)

    def _water_step(self) -> None:
        rain = self._rain()
        temp = self._temperature()
        rain_volume = rain * CELL_RAIN_CAPTURE_FRACTION
        if self.cell_area_m2 is not None:
            # Convert mm over the declared cell area to m3, then apply capture fraction.
            rain_volume = rain * self.cell_area_m2 / 1000.0 * CELL_RAIN_CAPTURE_FRACTION
        for cell in self.cells:
            if rain > 0:
                self._add_cell(cell, "water", rain_volume, "rain")
            evap = evapotranspiration(cell.water, temp)
            if evap > 0:
                self._add_cell(cell, "water", -evap, "evapotranspiration")
        # Watershed inflow: grid mode routes a capped share to each 5x5 cell's subcatchment.
        if self.watershed_coupling:
            if self.watershed_mode == "grid":
                per_cell_cap = None if self.watershed_cap_m3 is None else self.watershed_cap_m3 / CELL_COUNT
                for cell in self.cells:
                    inflow = self.subcatchments.inflow_for_cell(
                        rain,
                        cell.x,
                        cell.y,
                        share=self.watershed_share,
                        cap_m3=per_cell_cap,
                        runoff_coeff=self.watershed.runoff_coeff,
                    )
                    if inflow > 0:
                        self._add_cell(cell, "water", inflow, "watershed_inflow")
                        self.watershed_inflow_total += inflow
            else:
                inflow = self.watershed.stream_inflow_m3(
                    rain,
                    share=self.watershed_share,
                    cap_m3=self.watershed_cap_m3,
                )
                if inflow > 0:
                    self._add_cell(self._settlement_cell(), "water", inflow, "watershed_inflow")
                    self.watershed_inflow_total += inflow

        # River flow: move a small fraction from higher to the lowest neighbour.
        for cell in sorted(self.cells, key=lambda c: -c.elevation):
            neighbors = self._neighbors(cell)
            if not neighbors:
                continue
            lowest = min(neighbors, key=lambda c: c.elevation)
            if lowest.elevation >= cell.elevation:
                continue
            flow = min(cell.water * 0.02, 1.2)
            if flow <= 0:
                continue
            self.ledger.transfer("water", cell_account(cell.index, "water"), cell_account(lowest.index, "water"), flow, "river_flow", self.day)
            cell.water -= flow
            lowest.water += flow

    def _neighbors(self, cell: Cell) -> list[Cell]:
        result = []
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            x, y = cell.x + dx, cell.y + dy
            if 0 <= x < self.grid_n and 0 <= y < self.grid_n:
                result.append(self.cells[y * self.grid_n + x])
        return result

    # ---------- ecology ----------
    def _ecology_step(self) -> None:
        temp = self._temperature()
        for cell in self.cells:
            capacity = cell.capacity
            growth = grass_growth(cell.grass, cell.water, cell.soil, temp, capacity)
            if growth > 0:
                self._add_cell(cell, "grass", growth, "grass_growth")
                water_cost = min(cell.water, growth * 0.05)
                soil_cost = min(cell.soil, growth * 0.01)
                if water_cost:
                    self._add_cell(cell, "water", -water_cost, "grass_transpiration")
                if soil_cost:
                    self._add_cell(cell, "soil", -soil_cost, "grass_nutrient_uptake")

            net_insect = insect_growth(cell.insect, cell.grass, MAX_INSECT_PER_CELL)
            if net_insect > 0:
                need = net_insect / 0.30
                amount = min(cell.grass, need)
                if amount > 0:
                    out = amount * 0.30
                    self.ledger.post("biomass", cell_account(cell.index, "grass"), cell_account(cell.index, "insect"), amount, "insect_grazing", self.day)
                    loss = amount - out
                    if loss > 1e-9:
                        self.ledger.post("biomass", cell_account(cell.index, "insect"), "env:sink:biomass:loss", loss, "insect_grazing:loss", self.day)
                    cell.grass -= amount
                    cell.insect += out
            elif net_insect < 0:
                self._add_cell(cell, "insect", net_insect, "insect_death")

            net_wolf = wolf_growth(cell.wolf, cell.insect, MAX_WOLF_PER_CELL)
            if net_wolf > 0:
                need = net_wolf / 0.30
                amount = min(cell.insect, need)
                if amount > 0:
                    out = amount * 0.30
                    self.ledger.post("biomass", cell_account(cell.index, "insect"), cell_account(cell.index, "wolf"), amount, "wolf_predation", self.day)
                    loss = amount - out
                    if loss > 1e-9:
                        self.ledger.post("biomass", cell_account(cell.index, "wolf"), "env:sink:biomass:loss", loss, "wolf_predation:loss", self.day)
                    cell.insect -= amount
                    cell.wolf += out
            elif net_wolf < 0:
                self._add_cell(cell, "wolf", net_wolf, "wolf_death")

            # Erosion: exposed soil loses a small amount; grass cover reduces it.
            cover = min(1.0, cell.grass / max(1.0, capacity))
            erosion = min(cell.soil, 0.01 * (1.0 - cover) * (1.0 + max(0.0, temp) / 30.0))
            if erosion > 0:
                self._add_cell(cell, "soil", -erosion, "erosion")

    # ---------- NPC actions ----------
    def _settlement_cell(self) -> Cell:
        return next(c for c in self.cells if c.settlement)

    def _best_grass_cell(self) -> Cell:
        return max(self.cells, key=lambda c: c.grass)

    def _best_wolf_cell(self) -> Cell:
        return max(self.cells, key=lambda c: c.wolf)

    def _drink(self, npc: NPC) -> tuple[bool, str]:
        if npc.water <= 0:
            if self._transfer_market_to_npc(npc, "water", min(1.0, self.market["water"]), "buy_water", self.market["price_water"]):
                npc.needs.satisfy_drink(0.8)
                return True, "从市场买水"
            cell = self._settlement_cell()
            amount = min(1.2, cell.water)
            if amount <= 0:
                return False, "没有水"
            self.ledger.transfer("water", cell_account(cell.index, "water"), npc_account(npc, "water"), amount, "drink", self.day)
            cell.water -= amount
            npc.water += amount
        amount = min(1.0, npc.water)
        if amount <= 0:
            return False, "没有水"
        self.ledger.burn("water", npc_account(npc, "water"), amount, "metabolism", self.day)
        npc.water -= amount
        npc.needs.satisfy_drink(1.0)
        npc.apply_health(0.005)
        return True, "喝水"

    def _eat(self, npc: NPC) -> tuple[bool, str]:
        if npc.food <= 0:
            if self._transfer_market_to_npc(npc, "food", min(1.0, self.market["food"]), "buy_food", self.market["price_food"]):
                npc.needs.satisfy_eat(0.8)
                return True, "从市场买食物"
            return False, "没有食物"
        amount = min(1.0, npc.food)
        self.ledger.burn("biomass", npc_account(npc, "food"), amount, "metabolism", self.day)
        npc.food -= amount
        npc.needs.satisfy_eat(1.0)
        npc.apply_health(0.005)
        return True, "吃饭"

    def _forage(self, npc: NPC) -> tuple[bool, str]:
        cell = self._best_grass_cell()
        skill = npc.skills.get("foraging")
        amount = min(2.0 + 6.0 * skill, cell.grass)
        if amount <= 0:
            return False, "附近没有可采食物"
        out = self._transfer_cell_to_npc(cell, "grass", npc, "food", amount, 0.20 + 0.55 * skill, "forage")
        npc.apply_health(-0.005)
        return True, f"采集到 {out:.2f} 食物"

    def _farm(self, npc: NPC) -> tuple[bool, str]:
        cell = self._settlement_cell()
        skill = npc.skills.get("farming")
        water_factor = min(1.0, cell.water / 30.0)
        soil_factor = min(1.0, cell.soil / 50.0)
        if water_factor <= 0.05 or soil_factor <= 0.05:
            return False, "水或土不足"
        yield_ = min(4.0, (1.0 + 5.0 * skill) * water_factor * soil_factor)
        self.ledger.mint("biomass", npc_account(npc, "food"), yield_, "farm", self.day)
        npc.food += yield_
        water_cost = min(cell.water, 1.0 + yield_ * 0.3)
        soil_cost = min(cell.soil, 0.15 + yield_ * 0.05)
        self._add_cell(cell, "water", -water_cost, "irrigation")
        self._add_cell(cell, "soil", -soil_cost, "harvest_nutrient")
        npc.apply_health(-0.008)
        return True, f"种出 {yield_:.2f} 食物"

    def _hunt(self, npc: NPC) -> tuple[bool, str]:
        cell = self._best_wolf_cell()
        skill = npc.skills.get("hunting")
        amount = min(0.8 + 2.0 * skill, cell.wolf)
        if amount <= 0:
            return False, "没有猎物"
        out = self._transfer_cell_to_npc(cell, "wolf", npc, "food", amount, 0.20 + 0.45 * skill, "hunt")
        risk = max(0.0, 0.20 - 0.15 * skill)
        if self.rng_event.random() < risk:
            npc.apply_health(-0.08)
            return True, f"猎到 {out:.2f} 食物，受伤"
        npc.apply_health(-0.02)
        return True, f"猎到 {out:.2f} 食物"

    def _craft(self, npc: NPC) -> tuple[bool, str]:
        if npc.wood < 0.4:
            return False, "没有木料"
        skill = npc.skills.get("crafting")
        amount = min(0.4, npc.wood)
        out = amount * (0.8 + 0.4 * skill)
        self.ledger.post("wood", npc_account(npc, "wood"), "env:sink:wood:craft", amount, "craft", self.day)
        npc.wood -= amount
        self.ledger.mint("goods", npc_account(npc, "goods"), out, "craft_output", self.day)
        npc.goods += out
        npc.apply_health(-0.005)
        return True, f"做出 {out:.2f} 货物"

    def _trade(self, npc: NPC) -> tuple[bool, str]:
        if npc.food > 8.0:
            amount = min(2.0, npc.food - 6.0)
            if self._transfer_npc_to_market(npc, "food", amount, "sell_food", self.market["price_food"]):
                return True, f"卖出 {amount:.2f} 食物"
        if npc.food < 3.0 and npc.money >= self.market["price_food"]:
            if self._transfer_market_to_npc(npc, "food", 2.0, "buy_food", self.market["price_food"]):
                return True, "买入食物"
        if npc.goods > 1.0:
            amount = min(1.0, npc.goods)
            if self._transfer_npc_to_market(npc, "goods", amount, "sell_goods", self.market["price_goods"]):
                return True, f"卖出 {amount:.2f} 货物"
        return False, "没有可成交的买卖"

    def _socialize(self, npc: NPC) -> tuple[bool, str]:
        npc.needs.satisfy_social()
        npc.mood = _clamp(npc.mood + 0.03)
        npc.stress = _clamp(npc.stress - 0.02)
        return True, "和邻居聊了一会儿"

    def _rest(self, npc: NPC) -> tuple[bool, str]:
        npc.needs.satisfy_rest()
        npc.apply_health(0.01)
        return True, "休息"

    def execute(self, npc: NPC, action: str) -> tuple[bool, str]:
        if action == "drink":
            return self._drink(npc)
        if action == "eat":
            return self._eat(npc)
        if action == "forage":
            return self._forage(npc)
        if action == "farm":
            return self._farm(npc)
        if action == "hunt":
            return self._hunt(npc)
        if action == "craft":
            return self._craft(npc)
        if action == "trade":
            return self._trade(npc)
        if action == "socialize":
            return self._socialize(npc)
        if action == "rest":
            return self._rest(npc)
        return False, "未知动作"

    def _npc_step(self) -> None:
        for npc in self.npcs:
            if not npc.alive:
                continue
            if self.scenario.epidemic_day is not None and self.day == self.scenario.epidemic_day:
                shock = self.scenario.health_shock(self.day) * self.rng_event.uniform(0.6, 1.2)
                npc.apply_health(-shock)
                npc.memory.add(self.day, "episodic", "疫病爆发，身体很难受", importance=0.9, emotion=-0.8, source="experienced")
                if not npc.alive:
                    npc.death_day = self.day
                    self._event("death", who=npc.name, cause="epidemic", npc_role=npc.role)
                    continue
            action, reason = npc.choose_action(self.rng_npc, has_market=True)
            success, detail = self.execute(npc, action)
            npc.act_count(action)
            self.budget.record_thought(model_call=False, tokens=0)
            work = 0.8 if action in ("forage", "farm", "hunt", "craft") else 0.15
            npc.needs.step(work=work, stress=npc.stress)
            if npc.needs.hunger > 0.82 or npc.needs.thirst > 0.82:
                npc.apply_health(-0.02)
            if npc.health <= 0:
                npc.death_day = self.day
                self._event("death", who=npc.name, cause="deprivation", npc_role=npc.role)
                continue
            skill = action_skill(action)
            if skill:
                gain = learn(
                    npc.skills,
                    skill,
                    self.day,
                    npc.talent,
                    attention=0.7 if success else 0.4,
                    feedback_quality=0.65 if success else 0.25,
                    challenge=0.55,
                    age_factor=1.0 if npc.age < 50 else 0.8,
                )
                npc.skill_gain_total += max(0.0, gain)
            importance = 0.65 if not success else 0.35
            emotion = -0.4 if not success else 0.1
            npc.memory.add(
                self.day,
                "episodic",
                f"{action}:{detail}",
                importance=importance,
                emotion=emotion,
                confidence=0.9,
            )
            if action in ("forage", "farm", "hunt"):
                npc.memory.add(
                    self.day,
                    "procedural",
                    f"{action} 第 {npc.action_counts.get(action, 0)} 次练习",
                    importance=0.4,
                    confidence=0.7,
                )
            npc.memory.consolidate(self.day)
            npc.last_action = action

    # ---------- market ----------
    def _market_step(self) -> None:
        for key, target, base in (
            ("food", 80.0, 1.0),
            ("water", 60.0, 0.5),
            ("wood", 30.0, 0.8),
            ("goods", 20.0, 2.0),
        ):
            stock = max(1.0, self.market[key])
            price = base * _clamp(target / stock, 0.5, 3.0)
            self.market[f"price_{key}"] = price

    # ---------- feedback ----------
    def _record_feedback(self) -> None:
        grass = sum(c.grass for c in self.cells)
        water = sum(c.water for c in self.cells)
        food = sum(n.food for n in self.npcs if n.alive)
        skill = sum(sum(n.skills.levels.values()) for n in self.npcs if n.alive) / max(1, sum(1 for n in self.npcs if n.alive))
        self.feedback.record("L1_grass_grazing", grass)
        self.feedback.record("L2_water_grass", water)
        self.feedback.record("L3_food_health", food)
        self.feedback.record("L4_price_supply", self.market["price_food"])
        self.feedback.record("L5_skill_output", skill)

    # ---------- events / state ----------
    def _event(self, kind: str, **payload: object) -> None:
        self.events.append(
            {
                "seq": len(self.events) + 1,
                "day": self.day,
                "type": kind,
                **payload,
            }
        )

    def _digest(self) -> str:
        payload = "|".join(
            f"{t.tx_id}:{t.resource}:{t.debit}:{t.credit}:{t.amount:.6f}:{t.reason}"
            for t in self.ledger.transactions[-50:]
        )
        return hashlib.sha256(payload.encode("utf-8")).hexdigest()[:16]

    def snapshot(self) -> dict:
        """JSON-serializable inspection state for agents.

        This is a read-only state view, not a replayable savegame: RNG and
        pending action state are not included. For bit-exact replay, rerun the
        same seed from day 0.
        """
        return {
            "schema_version": "worldsim-p0/1",
            "seed": self.seed,
            "scenario": self.scenario_name,
            "day": self.day,
            "grid": {
                "n": self.grid_n,
                "cells": [
                    {
                        "index": c.index,
                        "x": c.x,
                        "y": c.y,
                        "elevation": round(c.elevation, 3),
                        "settlement": c.settlement,
                        "water": round(c.water, 4),
                        "soil": round(c.soil, 4),
                        "grass": round(c.grass, 4),
                        "insect": round(c.insect, 4),
                        "wolf": round(c.wolf, 4),
                    }
                    for c in self.cells
                ],
            },
            "npcs": [n.as_dict(self.day) for n in self.npcs],
            "market": {k: round(v, 4) if isinstance(v, float) else v for k, v in self.market.items()},
            "watershed": {
                "enabled": self.watershed_coupling,
                "mode": self.watershed_mode,
                "area_km2": self.watershed.area_km2,
                "inflow_total_m3": round(self.watershed_inflow_total, 4),
                "share": self.watershed_share,
                "daily_cap_m3": self.watershed_cap_m3,
                "cap_enabled": self.watershed_cap_m3 is not None,
                "cell_area_m2": self.cell_area_m2,
                "water_unit": "m3_area_based" if self.cell_area_m2 is not None else "abstract_m3",
                "runoff_coeff": round(self.watershed.runoff_coeff, 4),
                "subcatchments": len(self.subcatchments.blocks),
                "cells_per_subcatchment": 40,
            },
            "ledger": self.ledger.snapshot(),
            "events": self.events,
            "digest": self._digest(),
        }

    # ---------- run ----------
    def step(self) -> None:
        started = time.perf_counter()
        self.day += 1
        if self.scenario.drought_day == self.day:
            self._event("drought_started", rain_factor=self.scenario.rain_factor, drought_factor=self.scenario.drought_factor)
        if self.scenario.epidemic_day == self.day:
            self._event("epidemic_outbreak", mortality=self.scenario.epidemic_mortality)
        self._water_step()
        self._ecology_step()
        self._npc_step()
        self._market_step()
        self._record_feedback()
        if self.day % 30 == 0:
            summary = {
                "day": self.day,
                "alive": sum(1 for n in self.npcs if n.alive),
                "grass": round(sum(c.grass for c in self.cells), 3),
                "water": round(sum(c.water for c in self.cells), 3),
                "food": round(sum(n.food for n in self.npcs if n.alive), 3),
                "price_food": round(self.market["price_food"], 3),
            }
            self.daily.append(summary)
            self._event("monthly_summary", **summary)
        self.budget.record_step((time.perf_counter() - started) * 1000.0)

    def run(self, days: int | None = None) -> WorldReport:
        total = self.days if days is None else days
        self.days = total
        for _ in range(total):
            self.step()
        return self.report()

    def report(self) -> WorldReport:
        alive = [n for n in self.npcs if n.alive]
        biomass = self.ledger.resource_total("biomass")
        water = self.ledger.resource_total("water")
        soil = self.ledger.resource_total("soil")
        money = self.ledger.resource_total("money")
        metrics = {
            "alive": len(alive),
            "deaths": len(self.npcs) - len(alive),
            "biomass": round(biomass, 4),
            "water": round(water, 4),
            "soil": round(soil, 4),
            "money": round(money, 4),
            "mean_skill": round(sum(sum(n.skills.levels.values()) for n in alive) / max(1, len(alive)), 4),
            "min_grass": round(min((c.grass for c in self.cells), default=0.0), 4),
            "min_water": round(min((c.water for c in self.cells), default=0.0), 4),
            "market_food": round(self.market["food"], 4),
            "price_food": round(self.market["price_food"], 4),
            "watershed_inflow": round(self.watershed_inflow_total, 4),
        }
        ledger_check = self.ledger.check()
        feedback = self.feedback.evaluate()
        budget = self.budget.check()
        digest = self._digest()
        return WorldReport(
            scenario=self.scenario_name,
            seed=self.seed,
            days=self.days,
            day=self.day,
            metrics=metrics,
            ledger=ledger_check,
            feedback=feedback,
            budget=budget,
            scale={"missing": self.scale.validate(), "table": self.scale.as_table()},
            npcs=[n.as_dict(self.day) for n in self.npcs],
            market={k: round(v, 4) if isinstance(v, float) else v for k, v in self.market.items()},
            events=self.events,
            daily=self.daily,
            deterministic_digest=digest,
        )


def cell_account(index: int, kind: str) -> str:
    return f"cell:{index}:{kind}"


def npc_account(npc: NPC, kind: str) -> str:
    return f"npc:{npc.name}:{kind}"


def market_account(kind: str) -> str:
    return f"market:{kind}"


def action_skill(action: str) -> str | None:
    return {
        "forage": "foraging",
        "farm": "farming",
        "hunt": "hunting",
        "craft": "crafting",
        "trade": "trading",
        "drink": "cooking",
        "eat": "cooking",
        "socialize": "social",
    }.get(action)
