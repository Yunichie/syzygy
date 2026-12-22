import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline.merge import propagate
from syzygy_pipeline.pack import StarRecord
from syzygy_pipeline.stars import (
    GaiaRow,
    HipparcosRow,
    TychoRow,
    missing_bright_stars,
    read_gaia_rows,
    read_hipparcos_rows,
    read_tycho_rows,
    v_from_g,
)


def star(source_id: int, v_mag: float, ra_deg: float = 0.0, dec_deg: float = 0.0) -> StarRecord:
    return StarRecord(source_id, ra_deg, dec_deg, None, None, v_mag, None)


class VFromGTest(unittest.TestCase):
    def test_v_from_g_matches_riello_table_c2(self) -> None:
        self.assertAlmostEqual(v_from_g(5.0, 1.0), 5.21414, delta=1e-5)

    def test_bp_rp_beyond_relation_is_clamped(self) -> None:
        self.assertEqual(v_from_g(5.0, 7.0), v_from_g(5.0, 5.0))

    def test_missing_bp_rp_uses_g(self) -> None:
        self.assertEqual(v_from_g(6.0, None), 6.0)


def write_csv(directory: str, text: str) -> Path:
    path = Path(directory) / "rows.csv"
    path.write_text(text)
    return path


GAIA_HEADER = (
    "source_id,ra,dec,pmra,pmdec,parallax,phot_g_mean_mag,bp_rp,ruwe,"
    "hip,hip_angular_distance,tyc,tyc_angular_distance\n"
)
HIPPARCOS_HEADER = (
    "hip,vmag,b_v,hpmag,new_ra,new_de,new_plx,new_pmra,new_pmde,ra,de,plx,pmra,pmde\n"
)
TYCHO_HEADER = "id,ra_mdeg,de_mdeg,pm_ra,pm_de,bt_mag,vt_mag\n"


class ReadRowsTest(unittest.TestCase):
    def test_reads_gaia_rows_with_crossmatch_ids(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            rows = read_gaia_rows(
                write_csv(
                    directory,
                    GAIA_HEADER
                    + "7,10.5,-20.25,1.5,-2.5,3.0,5.0,1.0,0.9,32349,0.0018,1631-432-1,0.25\n",
                )
            )
        self.assertEqual(
            rows,
            [
                GaiaRow(
                    7,
                    10.5,
                    -20.25,
                    1.5,
                    -2.5,
                    5.0,
                    1.0,
                    0.9,
                    32349,
                    "1631-432-1",
                )
            ],
        )

    def test_reads_hipparcos_prefers_new_reduction_astrometry(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            rows = read_hipparcos_rows(
                write_csv(
                    directory,
                    HIPPARCOS_HEADER
                    + "32349,-1.44,0.009,-1.0876,101.28854,-16.71314,379.21,-546.01,-1223.07,"
                    "101.28715539,-16.71611582,380.0,-547.0,-1223.08\n",
                )
            )
        self.assertEqual(
            rows,
            [HipparcosRow(32349, 101.28854, -16.71314, -546.01, -1223.07, -1.44, 0.009)],
        )

    def test_reads_hipparcos_falls_back_to_original_astrometry(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            rows = read_hipparcos_rows(
                write_csv(
                    directory,
                    HIPPARCOS_HEADER
                    + "5,7.0,0.5,7.1,,,,,,20.5,-30.25,4.0,10.0,-20.0\n"
                    + "78727,3.79,0.606,3.8731,,,,,,,,,,\n",
                )
            )
        self.assertEqual(rows, [HipparcosRow(5, 20.5, -30.25, 10.0, -20.0, 7.0, 0.5)])

    def test_places_the_bright_double_hipparcos_left_without_a_position(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            rows = read_hipparcos_rows(
                write_csv(directory, HIPPARCOS_HEADER + "55203,3.79,0.606,3.8731,,,,,,,,,,\n")
            )
        self.assertEqual([(row.hip, row.v_mag) for row in rows], [(55203, 3.79)])
        ra_deg, dec_deg = propagate(
            rows[0].ra_deg,
            rows[0].dec_deg,
            rows[0].pm_ra_cosdec_mas_per_yr,
            rows[0].pm_dec_mas_per_yr,
            1991.25,
            2000.0,
        )
        self.assertAlmostEqual(ra_deg, 169.54548201, places=5)
        self.assertAlmostEqual(dec_deg, 31.52919433, places=5)

    def test_reads_tycho_rows_and_counts_dropped(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            rows, dropped = read_tycho_rows(
                write_csv(
                    directory,
                    TYCHO_HEADER
                    + "1000-9-1,263.50428216,12.51239084,-32.7,-47.6,9.557,7.987\n"
                    + "1001-1673-1,,,,,10.18,8.207\n",
                )
            )
        self.assertEqual(
            rows, [TychoRow("1000-9-1", 263.50428216, 12.51239084, -32.7, -47.6, 9.557, 7.987)]
        )
        self.assertEqual(dropped, 1)

    def test_empty_cells_become_none(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            gaia = read_gaia_rows(write_csv(directory, GAIA_HEADER + "8,11.0,21.0,,,,6.0,,,,,,\n"))
            hipparcos = read_hipparcos_rows(
                write_csv(directory, HIPPARCOS_HEADER + "9,,,8.2,,,,,,30.0,40.0,,,\n")
            )
            tycho, _ = read_tycho_rows(write_csv(directory, TYCHO_HEADER + "1-2-3,1.0,2.0,,,,\n"))
        self.assertEqual(
            gaia,
            [GaiaRow(8, 11.0, 21.0, None, None, 6.0, None, None, None, None)],
        )
        self.assertEqual(hipparcos, [HipparcosRow(9, 30.0, 40.0, None, None, None, None)])
        self.assertEqual(tycho, [TychoRow("1-2-3", 1.0, 2.0, None, None, None, None)])


class BrightStarReportTest(unittest.TestCase):
    def test_reports_stars_without_a_close_match(self) -> None:
        core = [star(1, 0.5, ra_deg=100.0, dec_deg=10.0), star(2, 3.0, ra_deg=200.0)]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "bright.csv"
            path.write_text(
                "name,wikidata,ra_deg,dec_deg,v_mag\n"
                "Near,Q1,100.01,10.0,0.9\n"
                "Far,Q2,100.03,10.0,0.5\n"
                "Dim,Q3,200.0,0.0,1.9\n"
            )
            self.assertEqual(missing_bright_stars(core, path), ["Far", "Dim"])


if __name__ == "__main__":
    unittest.main()
