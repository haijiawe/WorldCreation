import unittest

from worldsim.subcatchment import CELLS_PER_BLOCK, SubcatchmentMap
from worldsim.watershed import Watershed


class SubcatchmentMapTests(unittest.TestCase):
    def test_covers_25_blocks_of_40_cells(self):
        mapping = SubcatchmentMap(Watershed().cells)
        self.assertEqual(len(mapping.blocks), 25)
        self.assertEqual(sum(len(block.cells) for block in mapping.blocks.values()), 1000)
        self.assertTrue(all(len(block.cells) == CELLS_PER_BLOCK for block in mapping.blocks.values()))

    def test_inflow_is_per_cell_and_capped(self):
        mapping = SubcatchmentMap(Watershed().cells)
        inflow = mapping.inflow_by_cell(80.0, share=0.0005, cap_m3=0.24)
        self.assertEqual(len(inflow), 25)
        self.assertTrue(all(value > 0 for value in inflow.values()))
        self.assertAlmostEqual(sum(inflow.values()), 6.0, places=6)

    def test_no_rain_no_inflow(self):
        mapping = SubcatchmentMap(Watershed().cells)
        inflow = mapping.inflow_by_cell(0.0)
        self.assertEqual(sum(inflow.values()), 0.0)
