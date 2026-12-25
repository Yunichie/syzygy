import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

from syzygy_pipeline import pack
from syzygy_pipeline.__main__ import main
from syzygy_pipeline.constellations import unit_vectors
from syzygy_pipeline.faint import in_tiles, without_core
from syzygy_pipeline.merge import GAIA_EPOCH, propagate
from syzygy_pipeline.pack import StarRecord

ARCSEC = 1 / 3600
LONE_HIPPARCOS = 10**19
CHECKED_IN = Path(__file__).parents[2] / "engine/skydata/tests/data/golden-faint-stars.syzp"


def star(source_id: int, **fields: object) -> StarRecord:
    defaults = {
        "ra_deg": 10.0,
        "dec_deg": 20.0,
        "pm_ra_cosdec_mas_per_yr": None,
        "pm_dec_mas_per_yr": None,
        "v_mag": 9.0,
        "b_v_mag": None,
    }
    return StarRecord(source_id=source_id, **(defaults | fields))


class WithoutCoreTest(unittest.TestCase):
    def test_a_star_with_a_core_number_is_dropped(self) -> None:
        core = [star(1), star(LONE_HIPPARCOS + 7, hip=7, dec_deg=50.0)]
        kept = star(3, dec_deg=-40.0)
        self.assertEqual(
            without_core([star(1), star(2, hip=7, dec_deg=50.0), kept], core),
            [kept],
        )

    def test_a_core_star_known_only_by_place_is_dropped(self) -> None:
        core = [star(2 * 10**19, tyc="1-2-1", v_mag=7.95)]
        same = star(1, dec_deg=20 + 2 * ARCSEC, v_mag=8.05)
        faint_neighbour = star(2, dec_deg=20 + 2 * ARCSEC, v_mag=11.0)
        far = star(3, dec_deg=20 + 9 * ARCSEC, v_mag=8.05)
        beside = star(4, ra_deg=11.0, v_mag=8.05)
        self.assertEqual(
            without_core([same, faint_neighbour, far, beside], core),
            [faint_neighbour, far, beside],
        )

    def test_a_star_at_the_very_place_of_a_core_star_is_dropped(self) -> None:
        core = [star(2 * 10**19, tyc="1-2-1", dec_deg=20.5 - 0.1 * ARCSEC, v_mag=7.0)]
        same = star(1, dec_deg=20.5 + 0.2 * ARCSEC, v_mag=8.6)
        self.assertEqual(without_core([same], core), [])

    def test_a_close_pair_keeps_its_second_star(self) -> None:
        second = star(2, dec_deg=20 + 2 * ARCSEC, v_mag=8.1)
        self.assertEqual(without_core([star(1, v_mag=7.9), second], [star(1, v_mag=7.9)]), [second])


class InTilesTest(unittest.TestCase):
    def test_each_tile_is_brightest_first(self) -> None:
        stars, tiles = in_tiles(
            [
                star(9 << 51, v_mag=9.0),
                star(5 << 51, v_mag=12.0),
                star((5 << 51) + 1, v_mag=8.5),
                star((9 << 51) + 1, v_mag=8.1),
            ]
        )
        self.assertEqual([each.v_mag for each in stars], [8.5, 12.0, 8.1, 9.0])
        self.assertEqual([tile.first for tile in tiles], [0, 2])

    def test_a_star_without_a_gaia_number_joins_the_nearest_tile(self) -> None:
        lone = star(LONE_HIPPARCOS + 4, hip=4, ra_deg=99.0, v_mag=10.0)
        stars, tiles = in_tiles([lone, star(1, ra_deg=100.0), star(1 << 51, ra_deg=200.0)])
        self.assertEqual(stars[1], lone)
        self.assertEqual([tile.first for tile in tiles], [0, 2])

    def test_a_tile_covers_its_stars_from_1900_to_2101(self) -> None:
        fast = star(1, ra_deg=359.99, pm_ra_cosdec_mas_per_yr=9e3, pm_dec_mas_per_yr=-4e3)
        leaving = star(2, ra_deg=1.0, dec_deg=21.0, pm_ra_cosdec_mas_per_yr=9e3)
        _, (tile,) = in_tiles([fast, leaving])
        self.assertAlmostEqual(math.hypot(*tile.centre), 1.0)
        for year in (1900, 2101):
            for motion in ((359.99, 20.0, 9e3, -4e3), (1.0, 21.0, 9e3, None)):
                place = propagate(*motion, GAIA_EPOCH, year)
                apart_rad = math.acos(float(np.dot(unit_vectors(*place), tile.centre)))
                self.assertLess(apart_rad, tile.radius_rad)
        self.assertLess(math.degrees(tile.radius_rad), 1.5)


class FaintStarSectionsTest(unittest.TestCase):
    def test_sections_keep_the_order_and_the_numbers(self) -> None:
        stars = [star(77, v_mag=12.0), star(LONE_HIPPARCOS + 4, hip=4, v_mag=9.0)]
        tiles = [pack.Tile((1.0, 0.0, 0.0), 0.5, 0)]
        sections = dict(pack.encode_faint_stars(stars, tiles))
        magnitudes = [record[4] for record in pack.STAR.iter_unpack(sections[pack.STARS])]
        self.assertEqual(magnitudes, [12_000, 9_000])
        numbers = [
            number for (number,) in pack.STAR_NUMBER.iter_unpack(sections[pack.STAR_NUMBERS])
        ]
        self.assertEqual(numbers, [77, 4])
        self.assertEqual(pack.TILE.unpack(sections[pack.TILES]), (1.0, 0.0, 0.0, 0.5, 0))

    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory, "golden.syzp")
            main(["golden-faint-stars", "--out", str(out)])
            self.assertEqual(out.read_bytes(), CHECKED_IN.read_bytes())


if __name__ == "__main__":
    unittest.main()
