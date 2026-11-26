import unittest

from worldsim.world import World


class P0DeterminismTests(unittest.TestCase):
    def test_same_seed_same_digest(self):
        a = World(seed=42).run(30)
        b = World(seed=42).run(30)
        self.assertEqual(a.deterministic_digest, b.deterministic_digest)
        self.assertEqual(a.metrics, b.metrics)
        self.assertEqual(a.daily, b.daily)

    def test_different_seed_differs(self):
        a = World(seed=42).run(30)
        b = World(seed=43).run(30)
        self.assertNotEqual(a.deterministic_digest, b.deterministic_digest)

    def test_no_negative_stocks(self):
        w = World(seed=42)
        w.run(365)
        for cell in w.cells:
            self.assertGreaterEqual(cell.water, 0.0)
            self.assertGreaterEqual(cell.soil, 0.0)
            self.assertGreaterEqual(cell.grass, 0.0)
            self.assertGreaterEqual(cell.insect, 0.0)
            self.assertGreaterEqual(cell.wolf, 0.0)
        for npc in w.npcs:
            self.assertGreaterEqual(npc.food, 0.0)
            self.assertGreaterEqual(npc.water, 0.0)
            self.assertGreaterEqual(npc.money, 0.0)

    def test_ledger_is_balanced(self):
        w = World(seed=42)
        w.run(365)
        report = w.report()
        self.assertEqual(report.ledger["negative"], [])
        for resource, delta in report.ledger["conservation"].items():
            self.assertLess(abs(delta), 1e-6, f"{resource} conservation drift {delta}")

    def test_normal_year_keeps_all_npcs_alive(self):
        report = World(seed=42).run(365)
        self.assertEqual(report.metrics["alive"], 5)
        self.assertEqual(report.metrics["deaths"], 0)

    def test_drought_reduces_total_water(self):
        normal = World(seed=42, scenario_name="normal").run(365)
        drought = World(seed=42, scenario_name="drought").run(365)
        self.assertLess(drought.metrics["water"], normal.metrics["water"])

    def test_runtime_budget(self):
        report = World(seed=42).run(365)
        self.assertTrue(report.budget["ok"])
        self.assertLess(report.budget["cpu_seconds"], 30.0)
        self.assertLess(report.budget["p95_step_ms"], 50.0)


if __name__ == "__main__":
    unittest.main()


class SnapshotTests(unittest.TestCase):
    def test_snapshot_covers_state_and_is_json_serializable(self):
        import json
        from worldsim.world import World

        world = World(seed=7, scenario_name="normal", n_npcs=5, days=30)
        world.run(30)
        snap = world.snapshot()
        json.dumps(snap, ensure_ascii=False, allow_nan=False)
        self.assertEqual(snap["schema_version"], "worldsim-p0/1")
        self.assertEqual(snap["day"], 30)
        self.assertEqual(len(snap["grid"]["cells"]), 25)
        self.assertEqual(len(snap["npcs"]), 5)
        self.assertIn("balances", snap["ledger"])
        self.assertIn("events", snap)
        self.assertTrue(snap["events"])
        self.assertEqual(snap["events"][0]["type"], "world_initialized")
        self.assertEqual(snap["events"][0]["seq"], 1)

    def test_snapshot_digest_matches_report(self):
        from worldsim.world import World

        world = World(seed=11, scenario_name="normal", n_npcs=5, days=30)
        report = world.run(30)
        self.assertEqual(world.snapshot()["digest"], report.deterministic_digest)


class ContractTests(unittest.TestCase):
    def test_snapshot_matches_schema(self):
        import json
        from pathlib import Path
        from jsonschema import validate
        from worldsim.world import World

        schema_path = Path(__file__).resolve().parents[1] / "contracts" / "world_state.schema.json"
        schema = json.loads(schema_path.read_text(encoding="utf-8"))
        world = World(seed=3, scenario_name="normal", n_npcs=5, days=30)
        world.run(30)
        validate(instance=world.snapshot(), schema=schema)


class WatershedCouplingTests(unittest.TestCase):
    def test_coupling_adds_capped_inflow(self):
        world = World(seed=42, scenario_name="normal", n_npcs=5, days=30)
        report = world.run(30)
        self.assertGreater(report.metrics["watershed_inflow"], 0.0)
        self.assertLessEqual(report.metrics["watershed_inflow"], 6.0 * 30)
        self.assertGreater(world.snapshot()["watershed"]["inflow_total_m3"], 0.0)

    def test_coupling_can_be_disabled(self):
        world = World(seed=42, scenario_name="normal", n_npcs=5, days=30, watershed_coupling=False)
        report = world.run(30)
        self.assertEqual(report.metrics["watershed_inflow"], 0.0)
        self.assertFalse(world.snapshot()["watershed"]["enabled"])

    def test_cap_can_be_disabled_and_cell_area_is_explicit(self):
        capped = World(seed=42, scenario_name="normal", n_npcs=5, days=30).run(30)
        uncapped = World(seed=42, scenario_name="normal", n_npcs=5, days=30, watershed_cap_m3=None).run(30)
        self.assertGreater(uncapped.metrics["watershed_inflow"], capped.metrics["watershed_inflow"])
        world = World(seed=42, scenario_name="normal", n_npcs=5, days=1, cell_area_m2=400000.0)
        world.run(1)
        self.assertEqual(world.snapshot()["watershed"]["water_unit"], "m3_area_based")
        self.assertEqual(world.snapshot()["watershed"]["cell_area_m2"], 400000.0)


class GridCouplingTests(unittest.TestCase):
    def test_default_mode_maps_25_cells_to_25_subcatchments(self):
        world = World(seed=42, scenario_name="normal", n_npcs=5, days=30)
        world.run(30)
        snap = world.snapshot()
        self.assertEqual(snap["watershed"]["mode"], "grid")
        self.assertEqual(snap["watershed"]["subcatchments"], 25)
        self.assertEqual(snap["watershed"]["cells_per_subcatchment"], 40)
        self.assertGreater(snap["watershed"]["inflow_total_m3"], 0.0)
