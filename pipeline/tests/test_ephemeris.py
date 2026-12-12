import math
import unittest

import numpy as np

from syzygy_pipeline import ephemeris
from syzygy_pipeline.ephemeris import END_JD, START_JD
from syzygy_pipeline.pack import SeriesRecord

COARSE_GRID = np.linspace(START_JD, END_JD, 2_000)


def cubic(jd: np.ndarray) -> np.ndarray:
    t = (jd - START_JD) / 1000
    return np.array([t**3, 2 * t, np.full_like(t, 5.0)])


def circle(jd: np.ndarray) -> np.ndarray:
    phase = 2 * np.pi * (jd - START_JD) / 50
    return 1e8 * np.array([np.cos(phase), np.sin(phase), np.zeros_like(phase)])


class EphemerisTest(unittest.TestCase):
    def test_fit_reproduces_a_cubic(self) -> None:
        series = ephemeris.fit_series(1, cubic, 512.0, 7)
        jd = np.random.default_rng(1).uniform(START_JD, END_JD, 1_000)
        np.testing.assert_allclose(ephemeris.evaluate(series, jd), cubic(jd), rtol=1e-6, atol=1e-4)

    def test_segment_boundaries_use_the_right_segment(self) -> None:
        constants = np.array([[[1.0]] * 3, [[2.0]] * 3, [[3.0]] * 3], dtype=np.float32)
        series = SeriesRecord(1, START_JD, 10.0, constants)
        jd = np.array([START_JD, START_JD + 10, START_JD + 20, START_JD + 30])
        np.testing.assert_array_equal(ephemeris.evaluate(series, jd)[0], [1.0, 2.0, 3.0, 3.0])

    def test_cheapest_prefers_fewer_bytes(self) -> None:
        candidates = []

        def error(series: SeriesRecord) -> float:
            value = ephemeris.max_angle_arcsec(
                circle(COARSE_GRID), ephemeris.evaluate(series, COARSE_GRID)
            )
            candidates.append((series.coefficients.nbytes, value))
            return value

        chosen = ephemeris.cheapest(1, circle, error, 0.5)
        self.assertEqual(
            len(candidates), len(ephemeris.DEGREES) * len(ephemeris.INTERVALS_DAYS)
        )
        self.assertEqual(
            chosen.coefficients.nbytes, min(size for size, value in candidates if value <= 0.5)
        )

    def test_no_fit_within_budget_exits(self) -> None:
        with self.assertRaises(SystemExit):
            ephemeris.cheapest(1, circle, lambda series: 1.0, 0.0)

    def test_max_angle_arcsec(self) -> None:
        angle = math.pi / 648_000
        truth = np.array([[1.0], [0.0], [0.0]])
        approx = np.array([[math.cos(angle)], [math.sin(angle)], [0.0]])
        self.assertAlmostEqual(ephemeris.max_angle_arcsec(truth, approx), 1.0, delta=1e-9)


if __name__ == "__main__":
    unittest.main()
