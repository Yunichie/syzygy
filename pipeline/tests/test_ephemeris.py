import math
import unittest

import numpy as np

from syzygy_pipeline import ephemeris
from syzygy_pipeline.ephemeris import END_JD, START_JD
from syzygy_pipeline.pack import SeriesRecord

COARSE_GRID = np.linspace(START_JD, END_JD, 2_000)
PLANET_SCALE = 2.5e4


def cubic(jd: np.ndarray) -> np.ndarray:
    t = (jd - (START_JD + END_JD) / 2) / 1000
    return PLANET_SCALE * np.array([t**3, 2 * t, np.full_like(t, 5.0)])


def circle(jd: np.ndarray) -> np.ndarray:
    phase = 2 * np.pi * (jd - START_JD) / 50
    return 1e8 * np.array([np.cos(phase), np.sin(phase), np.zeros_like(phase)])


class EphemerisTest(unittest.TestCase):
    def test_fit_reproduces_a_cubic(self) -> None:
        series = ephemeris.fit_series(1, cubic, 512.0, 7)
        jd = np.random.default_rng(1).uniform(START_JD, END_JD, 1_000)
        fitted = ephemeris.evaluate(series, jd)
        np.testing.assert_allclose(fitted, cubic(jd), rtol=1e-6, atol=1e-4 * PLANET_SCALE)

    def test_coefficients_that_do_not_fit_are_refused(self) -> None:
        with self.assertRaises(ValueError):
            ephemeris.fit_series(301, lambda jd: 1e6 * circle(jd), 512.0, 7)

    def test_segment_boundaries_use_the_right_segment(self) -> None:
        constants = np.array([[[1]] * 3, [[2]] * 3, [[3]] * 3], dtype=np.int32)
        series = SeriesRecord(1, START_JD, 10.0, 1.0, constants)
        jd = np.array([START_JD, START_JD + 10, START_JD + 20, START_JD + 30])
        np.testing.assert_array_equal(ephemeris.evaluate(series, jd)[0], [1.0, 2.0, 3.0, 3.0])

    def test_cheapest_prefers_fewer_bytes(self) -> None:
        def error(series: SeriesRecord, step: int) -> float:
            grid = COARSE_GRID[::step]
            return ephemeris.max_angle_arcsec(circle(grid), ephemeris.evaluate(series, grid))

        passing = [
            (series.coefficients.nbytes, -interval_days, degree)
            for degree in ephemeris.DEGREES
            for interval_days in ephemeris.INTERVALS_DAYS
            if error(series := ephemeris.fit_series(1, circle, interval_days, degree), 1) <= 0.5
        ]
        chosen = ephemeris.cheapest(1, circle, error, 0.5)
        shape = chosen.coefficients.shape
        self.assertEqual(
            (chosen.coefficients.nbytes, -chosen.interval_days, shape[2] - 1), min(passing)
        )

    def test_no_fit_within_budget_exits(self) -> None:
        with self.assertRaises(SystemExit):
            ephemeris.cheapest(1, circle, lambda series, step: 1.0, 0.0)

    def test_max_angle_arcsec(self) -> None:
        angle = math.pi / 648_000
        truth = np.array([[1.0], [0.0], [0.0]])
        approx = np.array([[math.cos(angle)], [math.sin(angle)], [0.0]])
        self.assertAlmostEqual(ephemeris.max_angle_arcsec(truth, approx), 1.0, delta=1e-9)


if __name__ == "__main__":
    unittest.main()
