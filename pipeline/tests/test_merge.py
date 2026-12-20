import math
import unittest

from syzygy_pipeline.merge import fit_b_v_from_bp_rp, merge, propagate
from syzygy_pipeline.stars import GaiaRow, HipparcosRow, TychoRow, v_from_g

ARCSEC = 1 / 3600


def gaia_row(source_id: int, **fields: object) -> GaiaRow:
    defaults = {
        "ra_deg": 10.0,
        "dec_deg": 20.0,
        "pm_ra_cosdec_mas_per_yr": None,
        "pm_dec_mas_per_yr": None,
        "parallax_mas": None,
        "g_mag": 6.0,
        "bp_rp_mag": None,
        "ruwe": 1.0,
        "hip": None,
        "tyc": None,
    }
    return GaiaRow(source_id=source_id, **(defaults | fields))


def hipparcos_row(hip: int, **fields: object) -> HipparcosRow:
    defaults = {
        "ra_deg": 10.0,
        "dec_deg": 20.0,
        "pm_ra_cosdec_mas_per_yr": None,
        "pm_dec_mas_per_yr": None,
        "parallax_mas": None,
        "v_mag": 6.0,
        "b_v_mag": None,
    }
    return HipparcosRow(hip=hip, **(defaults | fields))


def tycho_row(tyc: str, **fields: object) -> TychoRow:
    defaults = {
        "ra_deg": 10.0,
        "dec_deg": 20.0,
        "pm_ra_cosdec_mas_per_yr": None,
        "pm_dec_mas_per_yr": None,
        "bt_mag": None,
        "vt_mag": 6.0,
    }
    return TychoRow(tyc=tyc, **(defaults | fields))


class PropagateTest(unittest.TestCase):
    def test_propagation_moves_by_proper_motion(self) -> None:
        ra, dec = propagate(10.0, 0.0, 1000.0, 0.0, 2006.0, 2016.0)
        self.assertAlmostEqual(ra, 10.0 + 10 * ARCSEC, delta=1e-12)
        self.assertAlmostEqual(dec, 0.0, delta=1e-12)
        ra, dec = propagate(10.0, 60.0, 1000.0, 0.0, 2006.0, 2016.0)
        self.assertAlmostEqual(ra, 10.0 + 20 * ARCSEC, delta=1e-12)
        _, dec = propagate(10.0, 60.0, 0.0, -1000.0, 2006.0, 2016.0)
        self.assertAlmostEqual(dec, 60.0 - 10 * ARCSEC, delta=1e-12)
        ra, _ = propagate(0.001, 0.0, -1000.0, 0.0, 2006.0, 2016.0)
        self.assertAlmostEqual(ra, 360.001 - 10 * ARCSEC, delta=1e-9)
        ra, _ = propagate(359.999, 0.0, 1000.0, 0.0, 2006.0, 2016.0)
        self.assertAlmostEqual(ra, 10 * ARCSEC - 0.001, delta=1e-9)
        self.assertEqual(propagate(10.0, 20.0, None, None, 1991.25, 2016.0), (10.0, 20.0))

    def test_ra_stays_below_360(self) -> None:
        ra, _ = propagate(0.0, 0.0, -1e-15, 0.0, 2015.0, 2016.0)
        self.assertTrue(0.0 <= ra < 360.0)


class FitTest(unittest.TestCase):
    def test_fit_recovers_a_known_cubic(self) -> None:
        pairs = [
            (x, 0.1 + 0.8 * x - 0.05 * x**2 + 0.01 * x**3)
            for x in (step * 0.25 - 0.5 for step in range(17))
        ]
        for fitted, expected in zip(
            fit_b_v_from_bp_rp(pairs), (0.1, 0.8, -0.05, 0.01), strict=True
        ):
            self.assertAlmostEqual(fitted, expected, delta=1e-9)


class MergeTest(unittest.TestCase):
    def test_crossmatch_ids_join_rows(self) -> None:
        stars, report = merge(
            [gaia_row(1, hip=7, bp_rp_mag=1.0, parallax_mas=5.0)],
            [hipparcos_row(7, ra_deg=10.0001, v_mag=6.1, b_v_mag=0.9, parallax_mas=4.0)],
            [],
            8.0,
        )
        self.assertEqual(len(stars), 1)
        star = stars[0]
        self.assertEqual((star.source_id, star.ra_deg, star.parallax_mas), (1, 10.0, 5.0))
        self.assertEqual((star.v_mag, star.b_v_mag), (6.1, 0.9))
        self.assertEqual(report.stars_per_combination, {"gaia+hipparcos": 1})

    def test_bad_gaia_astrometry_falls_back_to_hipparcos(self) -> None:
        stars, report = merge(
            [gaia_row(1, hip=7, ruwe=2.0, dec_deg=0.0)],
            [hipparcos_row(7, dec_deg=0.0, pm_ra_cosdec_mas_per_yr=1000.0, parallax_mas=4.0)],
            [],
            8.0,
        )
        self.assertAlmostEqual(stars[0].ra_deg, 10.0 + 24.75 * ARCSEC, delta=1e-12)
        self.assertEqual(stars[0].parallax_mas, 4.0)
        self.assertEqual(report.sources_per_field["astrometry"], {"hipparcos": 1})

    def test_bright_hipparcos_only_star_keeps_its_v(self) -> None:
        stars, _ = merge([], [hipparcos_row(32349, v_mag=-1.46, b_v_mag=0.009)], [], 8.0)
        self.assertEqual(len(stars), 1)
        self.assertEqual((stars[0].v_mag, stars[0].b_v_mag), (-1.46, 0.009))
        self.assertEqual(stars[0].source_id, 10**19 + 32349)

    def test_duplicate_id_claim_raises(self) -> None:
        with self.assertRaises(ValueError):
            merge([gaia_row(1, hip=7), gaia_row(2, hip=7)], [hipparcos_row(7)], [], 8.0)
        with self.assertRaises(ValueError):
            merge([gaia_row(1, tyc="1-2-1"), gaia_row(2, tyc="1-2-1")], [], [], 8.0)
        with self.assertRaises(ValueError):
            merge([gaia_row(1), gaia_row(1, ra_deg=50.0)], [], [], 8.0)

    def test_unlinked_rows_join_by_position(self) -> None:
        stars, report = merge(
            [
                gaia_row(2, ra_deg=10.0, dec_deg=ARCSEC, g_mag=7.0),
                gaia_row(1, ra_deg=10.0, dec_deg=-ARCSEC, g_mag=7.0),
            ],
            [],
            [
                tycho_row(
                    "1-1-1",
                    ra_deg=10.0 - 5 * ARCSEC,
                    dec_deg=0.0,
                    pm_ra_cosdec_mas_per_yr=375.0,
                    bt_mag=7.7,
                    vt_mag=7.2,
                )
            ],
            8.0,
        )
        self.assertEqual(len(stars), 2)
        self.assertEqual(report.stars_per_combination, {"gaia": 1, "gaia+tycho2": 1})
        self.assertEqual(
            [(star.source_id, star.b_v_mag) for star in stars], [(2, None), (1, 0.425)]
        )
        self.assertEqual(report.joined_by_id, {"hipparcos": 0, "tycho2": 0})
        self.assertEqual(report.joined_by_position, {"hipparcos": 0, "tycho2": 1})

    def test_far_or_mismatched_rows_stay_separate(self) -> None:
        stars, report = merge(
            [
                gaia_row(1, ra_deg=10.0, dec_deg=0.0, g_mag=7.0),
                gaia_row(2, ra_deg=20.0, dec_deg=0.0, g_mag=7.0),
            ],
            [hipparcos_row(5, ra_deg=20.0, dec_deg=ARCSEC, v_mag=8.0)],
            [tycho_row("1-2-1", ra_deg=10.0 + 4 * ARCSEC, dec_deg=0.0, vt_mag=7.2)],
            8.0,
        )
        self.assertEqual(len(stars), 4)
        self.assertEqual(report.joined_by_position, {"hipparcos": 0, "tycho2": 0})

    def test_position_join_prefers_brighter_and_fills_one_slot(self) -> None:
        stars, report = merge(
            [gaia_row(1, ra_deg=10.0, dec_deg=0.0, g_mag=7.0)],
            [hipparcos_row(5, ra_deg=10.0 + ARCSEC, dec_deg=0.0, v_mag=7.1)],
            [
                tycho_row("1-2-1", ra_deg=10.0 - ARCSEC, dec_deg=0.0, vt_mag=7.0),
                tycho_row("1-1-1", ra_deg=10.0 + ARCSEC / 2, dec_deg=0.0, vt_mag=7.3),
            ],
            8.0,
        )
        self.assertEqual(report.stars_per_combination, {"gaia+hipparcos+tycho2": 1, "tycho2": 1})
        self.assertEqual(report.joined_by_position, {"hipparcos": 1, "tycho2": 1})
        self.assertEqual(stars[0].v_mag, 7.1)
        self.assertEqual(stars[1].source_id, 2 * 10**19 + 1_000_011)
        self.assertEqual([(s.hip, s.tyc) for s in stars], [(5, "1-2-1"), (None, "1-1-1")])

    def test_near_coincident_rows_join_despite_v_difference(self) -> None:
        stars, report = merge(
            [gaia_row(1, ra_deg=10.0, dec_deg=0.0, g_mag=8.0)],
            [hipparcos_row(5, ra_deg=10.0 + ARCSEC / 10, dec_deg=0.0, v_mag=6.0)],
            [],
            8.0,
        )
        self.assertEqual([(star.source_id, star.v_mag) for star in stars], [(1, 6.0)])
        self.assertEqual(report.joined_by_position, {"hipparcos": 1, "tycho2": 0})

    def test_suspected_duplicates_are_reported(self) -> None:
        _, report = merge(
            [
                gaia_row(1, ra_deg=10.0, dec_deg=0.0, g_mag=7.0),
                gaia_row(2, ra_deg=20.0, dec_deg=0.0, g_mag=7.0),
                gaia_row(3, ra_deg=30.0, dec_deg=0.0, g_mag=7.0),
            ],
            [],
            [
                tycho_row("1-1-1", ra_deg=10.0 + 4 * ARCSEC, dec_deg=0.0, vt_mag=7.2),
                tycho_row("1-2-1", ra_deg=20.0 + 6 * ARCSEC, dec_deg=0.0, vt_mag=7.0),
                tycho_row("1-3-1", ra_deg=30.0 + 1 * ARCSEC, dec_deg=0.0, vt_mag=8.0),
            ],
            8.0,
        )
        self.assertEqual(report.suspected_duplicates, 1)
        self.assertEqual(report.brightest_suspected_duplicates, [(7.2, "TYC 1-1-1", 1)])

    def test_missing_fields_fall_through(self) -> None:
        stars, report = merge(
            [
                gaia_row(1, hip=5, g_mag=6.0, bp_rp_mag=1.0),
                gaia_row(2, g_mag=6.5, ruwe=None),
            ],
            [
                hipparcos_row(5, v_mag=None, b_v_mag=0.5),
                hipparcos_row(6, ra_deg=50.0, v_mag=5.0),
            ],
            [tycho_row("9-9-1", ra_deg=70.0, vt_mag=7.5)],
            8.0,
        )
        by_id = {star.source_id: star for star in stars}
        self.assertEqual(by_id[1].v_mag, v_from_g(6.0, 1.0))
        self.assertEqual(by_id[1].b_v_mag, 0.5)
        self.assertEqual((by_id[2].v_mag, by_id[2].b_v_mag), (6.5, None))
        self.assertEqual((by_id[10**19 + 6].v_mag, by_id[10**19 + 6].b_v_mag), (5.0, None))
        tycho = by_id[2 * 10**19 + 9_000_091]
        self.assertEqual((tycho.v_mag, tycho.b_v_mag, tycho.parallax_mas), (7.5, None, 0.0))
        for star in stars:
            for value in vars(star).values():
                self.assertTrue(value is None or isinstance(value, str) or math.isfinite(value))
        self.assertEqual(report.sources_per_field["v"]["gaia_g"], 1)

    def test_tycho_conversions_match_esa(self) -> None:
        stars, _ = merge(
            [],
            [],
            [
                tycho_row("1-1-1", bt_mag=9.0, vt_mag=8.5),
                tycho_row("1-2-1", ra_deg=50.0, bt_mag=10.0, vt_mag=7.0),
            ],
            9.0,
        )
        clamped, ordinary = stars
        self.assertAlmostEqual(ordinary.v_mag, 8.455, delta=1e-12)
        self.assertAlmostEqual(ordinary.b_v_mag, 0.425, delta=1e-12)
        self.assertAlmostEqual(clamped.v_mag, 7.0 - 0.090 * 1.8, delta=1e-12)
        self.assertAlmostEqual(clamped.b_v_mag, 0.850 * 1.8, delta=1e-12)

    def test_gaia_b_v_comes_from_the_overlap_fit(self) -> None:
        linked = [
            (gaia_row(hip, hip=hip, bp_rp_mag=x), hipparcos_row(hip, b_v_mag=0.1 + 0.8 * x))
            for hip, x in ((1, 0.0), (2, 0.5), (3, 1.0), (4, 2.0), (5, 3.0), (6, 3.6))
        ]
        stars, report = merge(
            [gaia for gaia, _ in linked]
            + [gaia_row(10, bp_rp_mag=1.5), gaia_row(11, g_mag=4.0, bp_rp_mag=5.0)],
            [hipparcos for _, hipparcos in linked],
            [],
            8.0,
        )
        by_id = {star.source_id: star for star in stars}
        self.assertAlmostEqual(by_id[10].b_v_mag, 1.3, delta=1e-9)
        self.assertAlmostEqual(by_id[11].b_v_mag, 2.9, delta=1e-9)
        self.assertEqual(report.fit_star_count, 5)
        self.assertAlmostEqual(report.fit_rms_mag, 0.0, delta=1e-9)

    def test_merge_is_deterministic_and_sorted(self) -> None:
        gaia = [
            gaia_row(i, ra_deg=i, hip=i if i % 3 == 0 else None, g_mag=5 + i % 4)
            for i in range(1, 20)
        ]
        hipparcos = [hipparcos_row(i, ra_deg=i, v_mag=5.0 + i % 4) for i in range(3, 40, 3)]
        tycho = [tycho_row(f"{i}-{i}-1", ra_deg=100 + i, vt_mag=5.0 + i % 4) for i in range(1, 9)]
        expected = merge(gaia, hipparcos, tycho, 8.0)
        self.assertEqual(merge(gaia[::-1], hipparcos[::-1], tycho[::-1], 8.0), expected)
        keys = [(star.v_mag, star.source_id) for star in expected[0]]
        self.assertEqual(keys, sorted(keys))

    def test_v_limit_applies_to_merged_v(self) -> None:
        stars, _ = merge([gaia_row(1, hip=7, g_mag=7.9)], [hipparcos_row(7, v_mag=8.1)], [], 8.0)
        self.assertEqual(stars, [])

    def test_stars_keep_their_joined_hipparcos_and_tycho_ids(self) -> None:
        stars, _ = merge(
            [gaia_row(1, hip=7, tyc="1-1-1"), gaia_row(2, ra_deg=50.0)],
            [hipparcos_row(7)],
            [tycho_row("1631-432-1", ra_deg=100.0)],
            8.0,
        )
        self.assertEqual(
            {star.source_id: (star.hip, star.tyc) for star in stars},
            {1: (7, None), 2: (None, None), 2 * 10**19 + 1_631_004_321: (None, "1631-432-1")},
        )

    def test_gaia_row_of_an_unfetched_hipparcos_star_is_dropped(self) -> None:
        stars, _ = merge([gaia_row(1, hip=7, g_mag=7.9)], [], [], 8.0)
        self.assertEqual(stars, [])


if __name__ == "__main__":
    unittest.main()
