import unittest

from worldsim.watershed import Watershed, FLOOD_DEPTH_M, manning_depth


class WatershedTests(unittest.TestCase):
    def test_area_is_ten_km2(self):
        w = Watershed()
        self.assertEqual(len(w.cells), 1000)
        self.assertAlmostEqual(w.area_km2, 10.0, places=6)

    def test_storm_water_balance_and_targets(self):
        r = Watershed().run_storm_event()
        self.assertAlmostEqual(r.runoff_mm, 58.8, places=1)
        self.assertAlmostEqual(r.runoff_m3, 588000.0, places=0)
        self.assertAlmostEqual(r.soil_after_storm_mm, 76.2, places=1)
        self.assertLessEqual(abs(r.water_balance_error_mm), 0.01)
        self.assertAlmostEqual(r.average_flow_m3s, 6.806, places=2)
        self.assertGreater(r.peak_flow_6h_m3s, 67.0)
        self.assertLess(r.peak_flow_6h_m3s, 69.0)
        self.assertGreaterEqual(r.river_depth_m, FLOOD_DEPTH_M)
        self.assertTrue(r.flood)

    def test_design_coefficient_reference(self):
        from worldsim.watershed import DESIGN_RUNOFF_COEFF

        r = Watershed(runoff_coeff=DESIGN_RUNOFF_COEFF).run_storm_event()
        self.assertAlmostEqual(r.runoff_mm, 42.4, places=1)
        self.assertAlmostEqual(r.runoff_m3, 424000.0, places=0)

    def test_same_input_same_hash(self):
        a = Watershed().run_storm_event()
        b = Watershed().run_storm_event()
        self.assertEqual(a.state_hash, b.state_hash)
        self.assertEqual(a.daily, b.daily)

    def test_no_rain_no_runoff(self):
        r = Watershed().run_storm_event(rain_mm=0.0, days=30, storm_day=1)
        self.assertEqual(r.runoff_mm, 0.0)
        self.assertEqual(r.runoff_m3, 0.0)
        self.assertFalse(r.flood)
        self.assertLessEqual(abs(r.water_balance_error_mm), 0.01)

    def test_manning_depth_monotonic(self):
        self.assertEqual(manning_depth(0.0), 0.0)
        self.assertGreater(manning_depth(10.0), manning_depth(5.0))


if __name__ == "__main__":
    unittest.main()


class StreamInflowTests(unittest.TestCase):
    def test_share_then_cap(self):
        from worldsim.watershed import Watershed

        w = Watershed()
        self.assertGreater(w.stream_inflow_m3(1.0), 0.0)
        self.assertEqual(w.stream_inflow_m3(80.0, share=0.0005, cap_m3=6.0), 6.0)
        self.assertEqual(w.stream_inflow_m3(0.0), 0.0)

