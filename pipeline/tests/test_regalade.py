import hashlib
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from unittest import mock

import numpy as np

from syzygy_pipeline import pack, regalade
from syzygy_pipeline.__main__ import main
from syzygy_pipeline.constellations import unit_vectors
from syzygy_pipeline.deep_sky import GALAXY, KINDS, DeepSkyObject

CHECKED_IN = Path(__file__).parents[2] / "engine/skydata/tests/data/golden-galaxies.syzp"


def catalogue(rows: list[dict]) -> np.ndarray:
    table = np.zeros(len(rows), regalade.ROW)
    for name, value in {"g_mag": 15.0, "r_mag": 14.5, "major": 10.0, "minor": 5.0}.items():
        table[name] = value
    for index, row in enumerate(rows):
        for name, value in row.items():
            table[name][index] = value
    return table


def source(count: int, sha256: str) -> dict:
    return {
        "url": "https://example.org/catalogue",
        "file": "bright.bin",
        "sha256": sha256,
        "first_row_at": 7,
        "rows": count,
        "parts": 3,
    }


class DownloadTest(unittest.TestCase):
    def setUp(self) -> None:
        rows = [{"name": f"PGC{index}", "ra_deg": index} for index in range(10)]
        rows[4] |= {"g_mag": 21.0, "r_mag": 20.0}
        rows[7] |= {"g_mag": np.nan}
        table = catalogue(rows)
        self.file = b"header:" + table.tobytes()
        self.expected = table[[0, 1, 2, 3, 5, 6, 8, 9]].astype(regalade.KEPT)
        self.source = source(10, hashlib.sha256(self.expected.tobytes()).hexdigest())

    def read(self, _: str, first: int, length: int) -> bytes:
        return self.file[first : first + length]

    def test_rows_split_across_pieces_are_read_once(self) -> None:
        with (
            tempfile.TemporaryDirectory() as cache,
            mock.patch.object(regalade, "get_range", side_effect=self.read),
        ):
            rows = regalade.download(self.source, Path(cache))
        self.assertEqual(rows["name"].tolist(), self.expected["name"].tolist())
        self.assertEqual(rows["ra_deg"].tolist(), [0, 1, 2, 3, 5, 6, 8, 9])

    def test_a_broken_download_resumes(self) -> None:
        broken = {"yet": False}

        def read_or_break(url: str, first: int, length: int) -> bytes:
            if first > 7 and not broken["yet"]:
                broken["yet"] = True
                raise OSError("connection lost")
            return self.read(url, first, length)

        with (
            tempfile.TemporaryDirectory() as cache,
            mock.patch.object(regalade, "get_range", side_effect=read_or_break) as get,
        ):
            with self.assertRaises(OSError):
                regalade.download(self.source, Path(cache))
            regalade.download(self.source, Path(cache))
            self.assertEqual(get.call_count, 4)
            regalade.download(self.source, Path(cache))
            self.assertEqual(get.call_count, 4)

    def test_a_changed_catalogue_is_refused(self) -> None:
        with (
            tempfile.TemporaryDirectory() as cache,
            mock.patch.object(regalade, "get_range", side_effect=self.read),
            self.assertRaises(SystemExit),
        ):
            regalade.download(self.source | {"sha256": "0" * 64}, Path(cache))


def known(ra_deg: float, dec_deg: float, major_arcmin: float | None) -> DeepSkyObject:
    minor = major_arcmin and major_arcmin / 4
    return DeepSkyObject(
        *(ra_deg, dec_deg, GALAXY, major_arcmin, minor, 0, 9.0, 1, 9.0, ("NGC 1",), (), "")
    )


class ChooseTest(unittest.TestCase):
    def names(self, rows: list[dict], openngc: tuple = (), count: int = 9) -> list[str]:
        table = catalogue([{"name": "WISE J1"} | row for row in rows]).astype(regalade.KEPT)
        return [each.designations[0] for each in regalade.choose(table, openngc, count)]

    def test_the_brightest_come_first_and_the_rest_is_left_out(self) -> None:
        rows = [
            {"name": f"PGC{index}", "ra_deg": index, "g_mag": g_mag}
            for index, g_mag in enumerate((16.0, 14.0, 15.0, 17.0), 1)
        ]
        self.assertEqual(self.names(rows, count=3), ["PGC 2", "PGC 3", "PGC 1"])

    def test_unclear_brightness_is_left_out(self) -> None:
        rows = [
            {"name": f"PGC{index}", "ra_deg": index} | row
            for index, row in enumerate(
                ({"mag_from": 5}, {"mag_from": 7}, {"mag_from": 6}, {"unreliable": 1}), 1
            )
        ]
        self.assertEqual(self.names(rows), ["PGC 3"])

    def test_nothing_sits_inside_a_large_openngc_galaxy(self) -> None:
        rows = [
            {"name": f"PGC{index}", "ra_deg": 10 + east_arcmin / 60, "dec_deg": north_arcmin / 60}
            for index, (east_arcmin, north_arcmin) in enumerate(
                ((0, 0), (0, 9), (0, 11), (2, 0), (3, 0)), 1
            )
        ]
        self.assertEqual(self.names(rows, (known(10, 0, 20),)), ["PGC 3", "PGC 5"])

    def test_a_tilted_galaxy_and_a_planetary_nebula_hide_what_they_cover(self) -> None:
        rows = [
            {"name": f"PGC{index}", "ra_deg": 10 + east_arcmin / 60, "dec_deg": north_arcmin / 60}
            for index, (east_arcmin, north_arcmin) in enumerate(((5, 5), (5, -5)), 1)
        ]
        for code, kept in {
            "G": ["PGC 2"],
            "PN": ["PGC 2"],
            "GCl": ["PGC 2"],
            "Neb": ["PGC 1", "PGC 2"],
        }.items():
            tilted = replace(known(10, 0, 20), position_angle_deg=45, kind=KINDS[code])
            self.assertEqual(self.names(rows, (tilted,)), kept)

    def test_an_openngc_galaxy_is_not_repeated(self) -> None:
        rows = [
            {"name": "PGC1", "ra_deg": 359.9995, "dec_deg": 60},
            {"name": "PGC2", "ra_deg": 0.01, "dec_deg": 60},
        ]
        self.assertEqual(self.names(rows, (known(0.0005, 60, None),)), ["PGC 2"])

    def test_an_openngc_name_is_not_used_again(self) -> None:
        rows = [{"name": "NGC0001", "ra_deg": 50}, {"name": "NGC2", "ra_deg": 60}]
        pair = replace(known(10, 0, None), kind=KINDS["GPair"])
        self.assertEqual(self.names(rows, (pair,)), ["NGC 2"])

    def test_no_galaxy_appears_twice(self) -> None:
        rows = [
            {"name": "PGC1", "ra_deg": 10.0},
            {"name": "PGC2", "ra_deg": 10.0005, "g_mag": 14.0},
            {"name": "PGC3", "ra_deg": 20.0},
            {"name": "PGC3", "ra_deg": 30.0},
        ]
        self.assertEqual(self.names(rows), ["PGC 2", "PGC 3"])

    def test_twins_are_found_by_place_and_by_light(self) -> None:
        def apart(arcsec: float, g_mag: float) -> list[str]:
            half_deg = arcsec / 7200 / np.cos(np.radians(60))
            rows = [
                {"name": "PGC1", "ra_deg": 360 - half_deg, "dec_deg": 60},
                {"name": "PGC2", "ra_deg": half_deg, "dec_deg": 60, "g_mag": g_mag},
            ]
            return self.names(rows)

        self.assertEqual(apart(4.5, 15.2), ["PGC 1"])
        self.assertEqual(apart(5.5, 15.2), ["PGC 1", "PGC 2"])
        self.assertEqual(apart(9.5, 15.0), ["PGC 1"])
        self.assertEqual(apart(10.5, 15.0), ["PGC 1", "PGC 2"])

    def test_the_whole_length_is_kept_and_a_made_up_shape_is_not(self) -> None:
        rows = [
            {"name": "PGC1", "major": 39.0, "minor": 19.5, "angle_deg": -10.0, "ra_deg": 1},
            {"name": "PGC2", "major": 39.0, "minor": 41.0, "ra_deg": 2},
            {"name": "PGC3", "major": 3.0, "minor": 3.0, "angle_deg": 90.0, "ra_deg": 3},
            {"name": "PGC4", "major": 39.0, "minor": 0.3, "ra_deg": 4},
        ]
        table = catalogue(rows).astype(regalade.KEPT)
        real, round_one, *unknown = regalade.choose(table, (), 4)
        self.assertEqual(
            (real.major_arcmin, real.minor_arcmin, real.position_angle_deg), (1.0, 0.5, 170)
        )
        self.assertEqual((round_one.major_arcmin, round_one.minor_arcmin), (1.0, 1.0))
        for each in unknown:
            self.assertEqual(
                (each.major_arcmin, each.minor_arcmin, each.position_angle_deg), (None, None, None)
            )

    def test_brightness_follows_jester(self) -> None:
        (each,) = regalade.choose(catalogue([{"name": "PGC1"}]).astype(regalade.KEPT), (), 1)
        self.assertAlmostEqual(each.mag, 15.0 - 0.59 * 0.5 - 0.01, places=3)


class NameTest(unittest.TestCase):
    def test_names_are_tidied(self) -> None:
        for raw, tidy in {
            "PGC1254758": "PGC 1254758",
            "LEDA   12345": "PGC 12345",
            "SDSSJ123456.78+123456.7": "SDSS J123456.78+123456.7",
            "WISEA J000549.49+102237.7": "WISEA J000549.49+102237.7",
            "2MASX J17564336+4956237": "2MASX J17564336+4956237",
            "MCG-01-02-003": "MCG -01-02-003",
            "ESO123-045": "ESO 123-045",
            "Z  12-34": "Z 12-34",
            "V Zw 123": "V Zw 123",
            "NAME Teacup AGN": "Teacup AGN",
            "PGC 017323": "PGC 17323",
            "UGC02936": "UGC 2936",
        }.items():
            self.assertEqual(regalade.tidy_name(raw), tidy)

    def test_every_name_survives_packing(self) -> None:
        names = ["PGC 7", "PGC 12", "WISEA J000549.49+102237.7", "2MASX J17564336-0956237"]
        names += ["V Zw 123", "PGC 34", "UX Psc", "[RGK2003]J052004.32+043256.9"]
        styles, codes = pack.encode_galaxy_names(names)
        self.assertEqual(
            styles,
            ["PGC #", "PGC ##", "WISEA J######.##+######.#", "2MASX J########-#######"]
            + ["V Zw ###", "UX Psc", "[RGK2003]J052004.32+043256.9"],
        )
        for name, code in zip(names, codes, strict=True):
            style, digits = styles[code >> pack.STYLE_SHIFT], code % 2**pack.STYLE_SHIFT
            filled = iter(f"{digits:0{style.count('#')}}")
            self.assertEqual("".join(next(filled) if c == "#" else c for c in style), name)

    def test_too_many_styles_are_refused(self) -> None:
        with self.assertRaises(ValueError):
            pack.encode_galaxy_names("X" * length for length in range(1, pack.MAX_STYLES + 2))


class TileTest(unittest.TestCase):
    def test_tiles_hold_their_galaxies_brightest_first(self) -> None:
        generator = np.random.default_rng(1)
        galaxies = [
            replace(known(ra_deg, dec_deg, None), display_mag=float(mag))
            for ra_deg, dec_deg, mag in zip(
                generator.uniform(0, 360, 20_000),
                np.degrees(np.arcsin(generator.uniform(-1, 1, 20_000))),
                generator.uniform(10, 18, 20_000).round(3),
                strict=True,
            )
        ]
        ordered, tiles = regalade.in_tiles(galaxies)
        self.assertEqual(len(ordered), len(galaxies))
        self.assertIn(len(tiles), range(2_900, 3_200))
        lasts = [tile.first for tile in tiles[1:]] + [len(ordered)]
        for tile, last in zip(tiles, lasts, strict=True):
            members = ordered[tile.first : last]
            self.assertEqual(members, sorted(members, key=lambda each: each.display_mag))
            directions = unit_vectors(*np.array([(m.ra_deg, m.dec_deg) for m in members]).T)
            angles = np.arccos(np.clip(directions @ np.array(tile.centre), -1, 1))
            self.assertLessEqual(angles.max(), tile.radius_rad)
            self.assertLess(tile.radius_rad, np.radians(4))


class PackTest(unittest.TestCase):
    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory, "golden.syzp")
            main(["golden-galaxies", "--out", str(out)])
            self.assertEqual(out.read_bytes(), CHECKED_IN.read_bytes())


if __name__ == "__main__":
    unittest.main()
