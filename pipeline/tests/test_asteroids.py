import csv
import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

from syzygy_pipeline import asteroids
from syzygy_pipeline.__main__ import main

CHECKED_IN = Path(__file__).parents[2] / "engine/skydata/tests/data/golden-asteroids.syzp"
KERNEL = Path(__file__).parents[1] / "build/cache/de440s.bsp"
ARCSEC = np.radians(1 / 3600)
ORDER = list(asteroids.GM_KM3_PER_S2)
EARTH, MOON, JUPITER = (ORDER.index(naif_id) for naif_id in (399, 301, 5))
FIFTY_YEARS = np.array([50 * asteroids.YEAR_DAYS])
ORBITS = np.array(
    [
        [2.77, 0.03, 0.07, 0.05, 0.2, 1.0],
        [1.08, 0.7, -0.44, 0.1, -0.17, 5.0],
        [5.2, 0.0, 0.0, 0.0, 0.0, 0.0],
    ]
)


def lone_sun(jd: np.ndarray) -> np.ndarray:
    places = np.full((len(jd), len(asteroids.GM), 3), 1e7)
    places[:, 0] = 0
    return places


def sun_and_jupiter(jd: np.ndarray) -> np.ndarray:
    places = lone_sun(jd)
    turned = 2 * np.pi * jd / 4332.6 + 2
    places[:, JUPITER] = 5.2 * np.stack([np.cos(turned), np.sin(turned), 0 * jd], axis=1)
    return places


def earth_and_jupiter(jd: np.ndarray) -> np.ndarray:
    places = sun_and_jupiter(jd)
    turned = 2 * np.pi * jd / asteroids.YEAR_DAYS
    places[:, EARTH] = np.stack([np.cos(turned), np.sin(turned), 0 * jd], axis=1)
    places[:, MOON] = places[:, EARTH] + [0.0026, 0, 0]
    moving = [EARTH, MOON, JUPITER]
    sun = -np.einsum("b,tbx->tx", asteroids.GM[moving], places[:, moving]) / asteroids.GM.sum()
    return places + sun[:, None]


def angle(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    return np.arctan2(np.linalg.norm(np.cross(a, b), axis=-1), np.sum(a * b, axis=-1))


def turn(a: np.ndarray, b: np.ndarray) -> float:
    apart = np.linalg.norm(a - b, axis=-1) / np.linalg.norm(b, axis=-1)
    return float(apart.max())


class PathTest(unittest.TestCase):
    def start(self) -> tuple[np.ndarray, np.ndarray]:
        position, velocity = asteroids.states(ORBITS, np.zeros(1))
        return position[:, 0], velocity[:, 0]

    def test_elements_and_states_are_inverse(self) -> None:
        days = np.linspace(-4000, 4000, 37)
        position, velocity = asteroids.states(ORBITS, days)
        elements = asteroids.elements_of(position, velocity)
        np.testing.assert_allclose(elements[..., :5] - ORBITS[:, None, :5], 0, atol=1e-9)
        motion = np.sqrt(asteroids.GM[0] / ORBITS[:, 0] ** 3)
        expected = ORBITS[:, 5:] + motion[:, None] * days
        np.testing.assert_allclose(np.sin(elements[..., 5] - expected), 0, atol=1e-9)

    def test_a_very_long_orbit_converges(self) -> None:
        orbit = np.array([[2.5, 0.0, 0.97, 0.0, 0.0, 0.0]])
        days = np.linspace(-800, 800, 4001)
        position, velocity = asteroids.states(orbit, days)
        distance = np.linalg.norm(position, axis=-1)
        energy = np.sum(velocity**2, axis=-1) / 2 - asteroids.GM[0] / distance
        np.testing.assert_allclose(energy, -asteroids.GM[0] / 5, rtol=1e-9)
        self.assertAlmostEqual(distance.min(), 0.075, places=6)

    def test_two_bodies_follow_kepler(self) -> None:
        for times in (FIFTY_YEARS, -FIFTY_YEARS):
            path, speed = asteroids.integrate(*self.start(), 0.0, times, lone_sun)
            position, velocity = asteroids.states(ORBITS, times)
            self.assertLess(turn(path[0], position[:, 0]), 0.1 * ARCSEC)
            self.assertLess(turn(speed[0], velocity[:, 0]), 0.1 * ARCSEC)

    def test_there_and_back_returns_home(self) -> None:
        start = self.start()
        times = np.linspace(100, FIFTY_YEARS[0], 7)
        out, speed = asteroids.integrate(*start, 0.0, times, sun_and_jupiter)
        self.assertGreater(turn(out[-1], asteroids.states(ORBITS, FIFTY_YEARS)[0][:, 0]), 0.001)
        back, _ = asteroids.integrate(
            out[-1, :2], speed[-1, :2], times[-1], np.zeros(1), sun_and_jupiter
        )
        self.assertLess(turn(back[0], start[0][:2]), 0.1 * ARCSEC)

    def test_a_time_inside_a_step_is_as_good_as_its_end(self) -> None:
        times = np.linspace(1, 400, 300)
        path, _ = asteroids.integrate(*self.start(), 0.0, times, lone_sun)
        expected = asteroids.states(ORBITS, times)[0].transpose(1, 0, 2)
        self.assertLess(turn(path, expected), 0.1 * ARCSEC)

    def test_a_year_that_no_orbit_fits_is_hidden(self) -> None:
        times = asteroids.sample_times()
        days = times - times[0]
        paths, speeds = (each.transpose(1, 0, 2) for each in asteroids.states(ORBITS[::2], days))
        paths[26 * asteroids.SAMPLES_PER_YEAR + 40 :, 1] += 0.05
        turned = 2 * np.pi * days[:, None] / asteroids.YEAR_DAYS
        earth = np.hstack([np.cos(turned), np.sin(turned), 0 * turned])
        orbits, errors = asteroids.fit_years(times, paths, speeds, earth)
        self.assertEqual(np.argwhere(orbits[:, :, 0] == 0).tolist(), [[26, 1]])
        self.assertGreater(errors[26, 1], asteroids.MAX_ERROR_ARCMIN)
        np.testing.assert_allclose(orbits[:, 0, :5], ORBITS[[0] * asteroids.YEARS, :5], atol=1e-6)
        self.assertLess(errors[:, 0].max(), 0.01)

    def test_stored_orbits_need_only_small_corrections(self) -> None:
        times = asteroids.sample_times()
        known = [asteroids.Asteroid(1, "", times[0], 0, 0, tuple(each)) for each in ORBITS]
        paths, speeds = asteroids.heliocentric_paths(known, times, earth_and_jupiter)
        places = earth_and_jupiter(times)
        orbits, _ = asteroids.fit_years(times, paths, speeds, places[:, EARTH] - places[:, 0])
        orbits[30, 1] = 0
        stored = asteroids.store_orbits(orbits, earth_and_jupiter)
        self.assertEqual(np.argwhere(stored.hidden).tolist(), [[30, 1]])
        self.assertFalse(stored.orbits[30, 1].any())
        self.assertLess(np.abs(stored.corrections[:, [0, 2]]).max(), 20)
        for year in range(asteroids.YEARS):
            shown = ~stored.hidden[year]
            jd = times[0] + (year + np.linspace(0, 1, 40)) * asteroids.YEAR_DAYS
            places = earth_and_jupiter(jd)
            earth = places[:, EARTH] - places[:, 0]
            days = jd - times[0] - (year + 0.5) * asteroids.YEAR_DAYS
            fitted, kept = (
                asteroids.states(each[year, shown], days)[0] - earth
                for each in (orbits, stored.orbits)
            )
            self.assertLess(angle(kept, fitted).max(), ARCSEC)
            guided = self.guided(stored, jd - times[0])[shown] - earth
            margin = np.radians(stored.margin_deg[shown])
            self.assertTrue((angle(guided, kept).max(axis=1) < margin).all())

    def guided(self, stored: asteroids.StoredOrbits, days: np.ndarray) -> np.ndarray:
        since = days - (asteroids.BASE_YEAR + 0.5) * asteroids.YEAR_DAYS
        paths = []
        for since_days in since:
            share = since_days / asteroids.YEAR_DAYS / asteroids.GUIDE_YEARS
            orbits = stored.base.copy()
            orbits[:, 5] += np.radians(stored.drift_deg @ [share, share**2])
            paths.append(asteroids.states(orbits, np.array([since_days]))[0][:, 0])
        return np.stack(paths, axis=1)

    @unittest.skipUnless(KERNEL.exists(), "needs JPL's DE440s in build/cache")
    def test_paths_match_horizons(self) -> None:
        with asteroids.HORIZONS.open(newline="") as file:
            checked = {int(row["number"]) for row in csv.DictReader(file)}
        reference = asteroids.HORIZONS.with_name("asteroids.csv")
        known = [each for each in asteroids.read_asteroids(reference) if each.number in checked]
        orbits, _ = asteroids.yearly_orbits(known, KERNEL)
        self.assertLess(asteroids.validate(known, orbits, KERNEL), 0.5)
        orbits[:, :, 5] += 0.001
        with self.assertRaises(SystemExit):
            asteroids.validate(known, orbits, KERNEL)


class ChoiceTest(unittest.TestCase):
    def test_those_that_get_brightest_are_kept_largest_first(self) -> None:
        fields = ["pdes", "name", "epoch", "e", "q", "i", "om", "w", "ma", "H", "G", "moid"]
        shared = ["2461200.5", ".1"]
        rows = [
            ["10", None, *shared, "2.5", "3", "10", "20", "30", "12.0", None, "1.5"],
            ["11", "Far", *shared, "5.0", "3", "10", "20", "30", "11.9", "0.2", "4.0"],
            ["12", "Near", *shared, "0.9", "3", "10", "20", "30", "17.0", None, "0.02"],
        ]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory, "table.json")
            path.write_text(json.dumps({"fields": fields, "data": rows}))
            chosen = asteroids.choose_asteroids(path, 2)
            table = Path(directory, "asteroids.csv")
            asteroids.write_asteroids(chosen, table)
            self.assertEqual(asteroids.read_asteroids(table), chosen)
        self.assertEqual([(each.number, each.name) for each in chosen], [(10, ""), (12, "Near")])
        self.assertEqual(chosen[0].g, 0.15)
        position, _ = asteroids.states(np.array([chosen[0].elements]), np.zeros(1))
        self.assertLess(np.linalg.norm(position), 2.5 * 1.1 / 0.9)

    def choose(self, *rows: list[str | None]) -> list[asteroids.Asteroid]:
        fields = ["pdes", "name", "epoch", "e", "q", "i", "om", "w", "ma", "H", "G", "moid"]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory, "table.json")
            path.write_text(json.dumps({"fields": fields, "data": rows}))
            return asteroids.choose_asteroids(path)

    def test_jpl_elements_give_the_place_horizons_gives(self) -> None:
        vesta = ["4", "Vesta", "2461200.5", ".09020374382834395", "2.148361914524259"]
        vesta += ["7.143925545058711", "103.701293265032", "151.4686478221564"]
        vesta += ["81.19015607686903", "3.25", "0.32", "1.13603"]
        eros = ["433", "Eros", "2461200.5", ".2228779627700761", "1.133233327946397"]
        eros += ["10.82854410314273", "304.2679713350896", "178.9181319135911"]
        eros += ["62.51145501986792", "10.40", "0.46", ".148798"]
        chosen = self.choose(vesta, eros)
        times = np.array([2461200.5])
        path, _ = asteroids.heliocentric_paths(chosen, times, lone_sun)
        expected = [
            [2.269028147398455, -0.3956778436169538, -0.4550899314906932],
            [-1.158993982497945, -0.5306759952015061, -0.5107638781319018],
        ]
        np.testing.assert_allclose(path[0], expected, atol=2e-6)

    def test_pluto_is_as_bright_as_horizons_says(self) -> None:
        shared = ["2457588.5", ".25", "29.6", "17", "110", "113", "38"]
        (pluto,) = self.choose(["134340", "Pluto", *shared, "-0.55", None, "28.6"])
        self.assertEqual(pluto.h_mag, asteroids.PLUTO_H_MAG)


class PackTest(unittest.TestCase):
    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory, "golden.syzp")
            main(["golden-asteroids", "--out", str(out)])
            self.assertEqual(out.read_bytes(), CHECKED_IN.read_bytes())
