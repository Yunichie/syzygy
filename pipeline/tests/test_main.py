import csv
import dataclasses
import unittest

from syzygy_pipeline.__main__ import (
    BRIGHT_STARS,
    CONSTELLATION_LINES,
    NICKNAMES,
    PIPELINE,
    STAR_NAMES,
    _validate,
    read_lines,
    read_stars,
)
from syzygy_pipeline.merge import MergeReport
from syzygy_pipeline.names import read_nicknames, read_star_names
from syzygy_pipeline.pack import StarRecord

with BRIGHT_STARS.open(newline="") as file:
    CORE = [
        StarRecord(
            i,
            float(row["ra_deg"]),
            float(row["dec_deg"]),
            None,
            None,
            float(row["v_mag"]),
            None,
            hip=1,
        )
        for i, row in enumerate(csv.DictReader(file))
    ]
CORE += [StarRecord(99, 0.0, 0.0, None, None, 8.0, None, hip=1)] * (41_000 - len(CORE))
REPORT = MergeReport(
    stars_per_combination={"gaia+hipparcos": 1, "tycho2": 1},
    joined_by_id={},
    joined_by_position={},
    sources_per_field={},
    gaia_hipparcos_separation_median_mas=25.0,
    gaia_hipparcos_separation_p95_mas=None,
    hipparcos_minus_gaia_v_median_mag=None,
    hipparcos_minus_gaia_v_abs_median_mag=0.013,
    hipparcos_minus_gaia_v_abs_p95_mag=None,
    fit_coefficients=None,
    fit_star_count=0,
    fit_rms_mag=None,
    brightest_v_mag=None,
    faintest_v_mag=None,
    suspected_duplicates=1,
    brightest_suspected_duplicates=[(6.91, "HIP 63081", 1)],
)


class ValidateTest(unittest.TestCase):
    def test_passing_inputs_do_not_exit(self) -> None:
        _validate(CORE, [(0.5, 0.5, 0.5)], REPORT)

    def test_each_broken_condition_exits(self) -> None:
        for change in (
            {"gaia_hipparcos_separation_median_mas": 51.0},
            {"hipparcos_minus_gaia_v_abs_median_mag": 0.06},
            {"brightest_suspected_duplicates": [(6.0, "HIP 1", 1)]},
            {"stars_per_combination": {"gaia+hipparcos": 1}},
        ):
            with self.subTest(change), self.assertRaises(SystemExit):
                _validate(CORE, [(0.5, 0.5, 0.5)], dataclasses.replace(REPORT, **change))
        with self.assertRaises(SystemExit):
            _validate(
                [dataclasses.replace(CORE[0], hip=None), *CORE[1:]], [(0.5, 0.5, 0.5)], REPORT
            )


class ReadStarsTest(unittest.TestCase):
    def test_golden_stars_keep_their_identities(self) -> None:
        stars = read_stars(PIPELINE / "tests" / "data" / "golden-stars.csv")
        self.assertEqual(
            [(star.source_id, star.hip, star.tyc) for star in stars],
            [(1, 87937, None), (2, None, "4628-237-1"), (3, None, None), (4, 32349, None)],
        )


class StarNamesTest(unittest.TestCase):
    def test_core_reads_the_reference_star_names(self) -> None:
        self.assertEqual(read_star_names(STAR_NAMES)[32349], "Sirius")


class NicknamesTest(unittest.TestCase):
    def test_core_reads_the_reference_nicknames(self) -> None:
        nicknames = read_nicknames(NICKNAMES)
        self.assertIn(("HIP 11767", "North Star"), nicknames)
        self.assertIn(("UMa", "Big Dipper"), nicknames)


class ConstellationLinesTest(unittest.TestCase):
    def test_core_reads_the_reference_lines(self) -> None:
        self.assertIn(("ORI", 24436, 25281), read_lines(CONSTELLATION_LINES))


if __name__ == "__main__":
    unittest.main()
