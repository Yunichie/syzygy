import math
import unittest

from syzygy_pipeline.colours import colour_table, linear_srgb_from_teff, teff_from_b_v


class ColourTest(unittest.TestCase):
    def test_hotter_is_bluer(self) -> None:
        hot_red, _, hot_blue = linear_srgb_from_teff(10000.0)
        cool_red, _, cool_blue = linear_srgb_from_teff(4000.0)
        self.assertGreater(hot_blue / hot_red, cool_blue / cool_red)

    def test_blackbody_6500_k_is_near_white(self) -> None:
        for channel in linear_srgb_from_teff(6500.0):
            self.assertGreater(channel, 0.9)

    def test_sun_is_warm_white(self) -> None:
        red, _, blue = linear_srgb_from_teff(5772.0)
        self.assertEqual(red, 1.0)
        self.assertTrue(0.65 < blue < 0.95, blue)

    def test_ballesteros_gives_the_sun_for_its_b_v(self) -> None:
        self.assertTrue(5600 < teff_from_b_v(0.65) < 5900)

    def test_ballesteros_gives_hot_stars_for_blue_b_v(self) -> None:
        self.assertGreater(teff_from_b_v(-0.3), 15000)

    def test_table_rows_are_normalised(self) -> None:
        start_mag, step_mag, rows = colour_table()
        self.assertEqual((start_mag, step_mag), (-0.4, 0.02))
        self.assertEqual(len(rows), 121)
        for row in rows:
            self.assertTrue(all(math.isfinite(channel) for channel in row))
            self.assertAlmostEqual(max(row), 1.0, delta=1e-9)

    def test_table_blue_stars_are_bluer_than_red_stars(self) -> None:
        start_mag, step_mag, rows = colour_table()
        blue_red, _, blue_blue = rows[round((-0.3 - start_mag) / step_mag)]
        red_red, _, red_blue = rows[round((1.5 - start_mag) / step_mag)]
        self.assertGreater(blue_blue / blue_red, red_blue / red_red)


if __name__ == "__main__":
    unittest.main()
