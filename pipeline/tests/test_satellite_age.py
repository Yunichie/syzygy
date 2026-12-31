import tempfile
import unittest
from importlib.util import find_spec
from pathlib import Path

from syzygy_pipeline.__main__ import main

if find_spec("sgp4") is None:
    raise unittest.SkipTest("needs the reference group")

from tools.satellite_age import apart, orbit, read, summary

DAY_MINUTES = 1_440


def golden(which: str = "first") -> dict[int, tuple[int, ...]]:
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory, "golden.syzp")
        main(["golden-satellites", "--which", which, "--out", str(out)])
        return read(out)


def older(rows: dict[int, tuple[int, ...]], days: int) -> dict[int, tuple[int, ...]]:
    return {number: (row[0], row[1] - days * DAY_MINUTES, *row[2:]) for number, row in rows.items()}


class SatelliteAgeTest(unittest.TestCase):
    def test_equal_files_have_no_error(self) -> None:
        for row in golden().values():
            self.assertEqual(apart(orbit(row), orbit(row), 0, 0), (0, 0))

    def test_a_known_drift_is_measured(self) -> None:
        row = golden()[90002]
        faster = (*row[:3], row[3] + 100_000, *row[4:])
        minutes = 5 * DAY_MINUTES
        seconds, seen_deg = apart(orbit(row), orbit(faster), minutes, minutes)
        turn_s = 86_400 / 15.06
        self.assertAlmostEqual(seconds / turn_s * 360, 1.8, delta=0.018)
        self.assertGreater(seen_deg, 1.8)

    def test_stations_are_listed_on_their_own(self) -> None:
        rows = golden()
        groups = {
            (group, age): count for group, age, count, *_ in summary([older(rows, 5)], rows)[0]
        }
        self.assertEqual(groups, {("stations", 5): 2, ("450 to 700 km", 5): 1, ("higher", 5): 2})

    def test_missing_satellites_are_counted(self) -> None:
        rows = golden()
        fewer = {number: row for number, row in rows.items() if number not in (90001, 100003)}
        lines, missing, _ = summary([older(rows, 3)], fewer)
        self.assertEqual(missing, 2)
        self.assertEqual(sum(count for _, _, count, *_ in lines), 3)

    def test_an_orbit_in_several_files_counts_once(self) -> None:
        rows = golden()
        lines, *_ = summary([older(rows, 3), older(rows, 3)], rows)
        self.assertEqual(sum(count for _, _, count, *_ in lines), len(rows))

    def test_refused_orbits_are_counted(self) -> None:
        rows = golden()
        old = older(rows, 5)
        old[90002] = (*old[90002][:9], 9_999, 0, *old[90002][11:])
        lines, _, refused = summary([old], rows)
        self.assertEqual(refused, 1)
        self.assertEqual(sum(count for _, _, count, *_ in lines), len(rows) - 1)


if __name__ == "__main__":
    unittest.main()
