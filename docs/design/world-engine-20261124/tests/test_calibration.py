import statistics
import unittest

from worldsim.calibration import load_annual, load_event_a, summarize
from worldsim.watershed import DESIGN_RUNOFF_COEFF, STORM_RUNOFF_COEFF


class CalibrationTests(unittest.TestCase):
    def test_annual_dataset_is_real_and_complete(self):
        records = load_annual()
        self.assertGreaterEqual(len(records), 40)
        self.assertTrue(all(r.days >= 300 for r in records))
        self.assertTrue(all(0.0 < r.runoff_coeff < 1.2 for r in records))

    def test_median_matches_model_default(self):
        result = summarize(DESIGN_RUNOFF_COEFF)
        self.assertAlmostEqual(result.median_coeff, STORM_RUNOFF_COEFF, places=3)
        self.assertGreater(result.delta, 0.15)

    def test_event_a_is_close_to_annual(self):
        event = load_event_a()
        result = summarize(DESIGN_RUNOFF_COEFF)
        self.assertAlmostEqual(event["runoff_coeff"], 0.7551, places=3)
        self.assertLess(abs(event["runoff_coeff"] - result.median_coeff), 0.05)


if __name__ == "__main__":
    unittest.main()
