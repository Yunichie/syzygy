import io
import math
import struct
import tempfile
import unittest
import zlib
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from syzygy_pipeline import pack
from syzygy_pipeline.__main__ import main
from syzygy_pipeline.constellations import unit_vectors
from syzygy_pipeline.faint import TILE, _pixels, encode, without_core
from syzygy_pipeline.merge import GAIA_EPOCH, MAS_PER_DEG, propagate
from syzygy_pipeline.pack import StarRecord

ARCSEC = 1 / 3600
LONE_HIPPARCOS = 10**19
PLACES_OF_GAIA_NUMBERS = (
    (170.45022, 87.638512, 1_151_693_835_451_136_128),
    (134.228147, 65.525975, 1_044_770_109_221_453_312),
    (148.068425, 49.190478, 826_522_617_385_730_304),
    (251.043973, 23.517556, 1_299_541_551_976_279_168),
    (106.000206, -4.623495, 3_101_555_180_496_270_976),
    (273.759121, -20.87122, 4_093_954_309_671_969_664),
    (168.514345, -43.68922, 5_376_727_690_802_540_288),
    (153.41782, -60.26322, 5_254_958_186_820_493_440),
    (134.163815, -85.663001, 5_190_163_485_512_230_400),
)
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


@dataclass(frozen=True)
class ReadStar:
    number: int
    direction: np.ndarray
    motion_mas_per_yr: np.ndarray
    v_mag: float
    colour: int


@dataclass(frozen=True)
class ReadTile:
    number: int
    centre: np.ndarray
    radius_rad: float
    stars: list[ReadStar]


def bits_at(data: bytes, first: int, count: int) -> int:
    return int.from_bytes(data, "little") >> first & (1 << count) - 1


def signed(value: int, bits: int) -> int:
    return value - (value >> bits - 1 << bits)


def gaia_id(tile: int, pixel: int = 0, run: int = 0, centre: int = 0) -> int:
    return tile << 51 | pixel << 35 | centre << 32 | run << 7


class EncodeTest(unittest.TestCase):
    def read_tiles(self, stars: list[StarRecord]) -> list[ReadTile]:
        sections = dict(encode(stars))
        blocks = io.BytesIO(sections[pack.FAINT_STARS])
        number_blocks = io.BytesIO(sections[pack.STAR_NUMBERS])
        exceptions = io.BytesIO(sections[pack.STAR_NUMBER_EXCEPTIONS])
        tiles = []
        for record in TILE.iter_unpack(sections[pack.TILES]):
            plane = np.array(record[:3] + record[4:10]).reshape(3, 3)
            block_crc, number_crc, number, count, brightest, faintest = record[10:16]
            fast_count, exception_count, tail_bits, number_words = record[16:]
            words = blocks.read(8 * count)
            marks = blocks.read(-(-(count + faintest - brightest) // 64) * 8)
            speeds = blocks.read(-(-fast_count // 4) * 8)
            tails = number_blocks.read(8 * number_words)
            self.assertEqual(zlib.crc32(words + marks + speeds), block_crc)
            self.assertEqual(zlib.crc32(tails), number_crc)
            ones = [at for at in range(8 * len(marks)) if bits_at(marks, at, 1)]
            self.assertEqual(len(ones), count)
            own = defaultdict(list)
            for (entry,) in struct.iter_unpack("<I", exceptions.read(4 * exception_count)):
                own[entry >> 18].append(entry % 2**18)
            read, slot, fast = [], 0, 0
            for at in range(count):
                word = bits_at(words, 64 * at, 64)
                u, v = signed(word % 2**20, 20), signed(word >> 20 & 0xFFFFF, 20)
                speed = [word >> 40 & 0xFF, word >> 48 & 0xFF]
                if word >> 63:
                    speed = [low | speeds[fast + axis] << 8 for axis, low in enumerate(speed)]
                    fast += 2
                speed = [signed(each, 16 if word >> 63 else 8) / 32 for each in speed]
                place = np.array([1, u, v]) @ plane
                length = np.linalg.norm(place)
                hip = next((value for value in own[at] if value < 2**17), None)
                if hip is None:
                    pixel = int(_pixels((place / length)[None])[0])
                    pixel = next((x - 2**17 for x in own[at] if 2**17 <= x < 3 * 2**16), pixel)
                    high = next((x - 3 * 2**16 for x in own[at] if x >= 3 * 2**16), 0)
                    tail = bits_at(tails, slot * tail_bits, tail_bits) | high << tail_bits
                    hip = number << 51 | pixel << 35 | (tail & 1) << 32 | tail >> 1 << 7
                    slot += 1
                read.append(
                    ReadStar(
                        hip,
                        place / length,
                        np.degrees(np.array([0, *speed]) @ plane / length) * MAS_PER_DEG,
                        (brightest + ones[at] - at) / 100,
                        word >> 56 & 127,
                    )
                )
            tiles.append(ReadTile(number, plane[0], record[3], read))
        self.assertEqual(blocks.read() + number_blocks.read() + exceptions.read(), b"")
        return tiles

    def test_each_tile_is_brightest_first(self) -> None:
        near, far = self.read_tiles(
            [
                star(gaia_id(9), v_mag=9.0),
                star(gaia_id(5), v_mag=12.0),
                star(gaia_id(5, run=1), v_mag=8.5),
                star(gaia_id(9, run=1), v_mag=8.1),
            ]
        )
        self.assertEqual([near.number, far.number], [5, 9])
        self.assertEqual([each.v_mag for each in near.stars], [8.5, 12.0])
        self.assertEqual([each.v_mag for each in far.stars], [8.1, 9.0])

    def test_a_star_without_a_gaia_number_joins_the_nearest_tile(self) -> None:
        lone = star(LONE_HIPPARCOS + 4, hip=4, ra_deg=99.0, v_mag=10.0)
        near, far = self.read_tiles(
            [lone, star(gaia_id(0), ra_deg=100.0), star(gaia_id(1), ra_deg=200.0)]
        )
        self.assertEqual([each.number for each in near.stars], [gaia_id(0), 4])
        self.assertEqual([each.number for each in far.stars], [gaia_id(1)])

    def test_a_tile_covers_its_stars_from_1900_to_2101(self) -> None:
        moving = ((359.99, 20.0, 9e3, -4e3), (1.0, 21.0, 9e3, None))
        (tile,) = self.read_tiles(
            [
                star(
                    gaia_id(0, run=run),
                    ra_deg=ra_deg,
                    dec_deg=dec_deg,
                    pm_ra_cosdec_mas_per_yr=pm_ra,
                    pm_dec_mas_per_yr=pm_dec,
                )
                for run, (ra_deg, dec_deg, pm_ra, pm_dec) in enumerate(moving)
            ]
        )
        self.assertAlmostEqual(float(np.linalg.norm(tile.centre)), 1.0)
        for year in (1900, 2101):
            for motion in moving:
                place = propagate(*motion, GAIA_EPOCH, year)
                apart_rad = math.acos(float(np.dot(unit_vectors(*place), tile.centre)))
                self.assertLess(apart_rad, tile.radius_rad)
        self.assertLess(math.degrees(tile.radius_rad), 1.5)

    def test_a_crowded_tile_keeps_every_star(self) -> None:
        random = np.random.default_rng(7)
        count = 700
        stars = [
            star(
                gaia_id(77, int(pixel), int(run), int(centre)),
                ra_deg=float(ra_deg) % 360,
                dec_deg=float(dec_deg),
                pm_ra_cosdec_mas_per_yr=float(pm_ra),
                pm_dec_mas_per_yr=float(pm_dec),
                v_mag=float(v_mag),
                b_v_mag=None if at % 50 == 0 else float(b_v_mag),
                hip=at + 1 if at % 9 == 0 else None,
            )
            for at, (
                pixel,
                run,
                centre,
                ra_deg,
                dec_deg,
                pm_ra,
                pm_dec,
                v_mag,
                b_v_mag,
            ) in enumerate(
                zip(
                    random.integers(0, 2**16, count),
                    (2 ** random.uniform(0, 25, count)).astype(int),
                    random.integers(0, 2, count),
                    random.uniform(-1.9, 1.9, count),
                    random.uniform(-1.8, 1.8, count),
                    random.standard_cauchy(count).clip(-600, 600) * 15,
                    random.standard_cauchy(count).clip(-600, 600) * 15,
                    random.uniform(8, 12.3, count),
                    random.uniform(-0.7, 2.5, count),
                    strict=True,
                )
            )
        ]
        (tile,) = self.read_tiles(stars)
        by_number = {each.number: each for each in tile.stars}
        self.assertEqual(len(by_number), count)
        mags = [each.v_mag for each in tile.stars]
        self.assertEqual(mags, sorted(mags))
        for each in stars:
            read = by_number[each.hip or each.source_id]
            direction = unit_vectors(each.ra_deg, each.dec_deg)
            self.assertLess(np.degrees(np.linalg.norm(read.direction - direction)) * 3.6e6, 12)
            ra, dec = np.radians(each.ra_deg), np.radians(each.dec_deg)
            east = np.array([-np.sin(ra), np.cos(ra), 0])
            north = np.array([-np.sin(dec) * np.cos(ra), -np.sin(dec) * np.sin(ra), np.cos(dec)])
            for axis, speed in (
                (east, each.pm_ra_cosdec_mas_per_yr),
                (north, each.pm_dec_mas_per_yr),
            ):
                self.assertAlmostEqual(float(read.motion_mas_per_yr @ axis), speed, delta=0.5)
            self.assertAlmostEqual(read.v_mag, each.v_mag, delta=0.0055)
            if each.b_v_mag is None:
                self.assertEqual(read.colour, 127)
            else:
                shown = min(max(each.b_v_mag, -0.4), 2.0)
                self.assertAlmostEqual(read.colour * 0.02 - 0.4, shown, delta=0.0101)

    def test_a_magnitude_ending_in_five_rounds_to_even_like_the_card(self) -> None:
        for v_mag, shown in ((9.005, 9.0), (9.015, 9.02), (8.125, 8.12), (8.1251, 8.12)):
            (tile,) = self.read_tiles([star(gaia_id(3), v_mag=v_mag)])
            self.assertEqual(tile.stars[0].v_mag, shown)

    def test_a_number_that_is_not_from_gaia_dr3_is_refused(self) -> None:
        for source_id in (gaia_id(3) + 1, gaia_id(3, centre=2)):
            with self.assertRaises(ValueError):
                encode([star(source_id)])


class PixelsTest(unittest.TestCase):
    def test_pixels_match_gaia_numbers(self) -> None:
        for ra_deg, dec_deg, source_id in PLACES_OF_GAIA_NUMBERS:
            pixel = _pixels(unit_vectors(ra_deg, dec_deg)[None])[0]
            self.assertEqual(pixel, source_id >> 35 & 0xFFFF)


class GoldenTest(unittest.TestCase):
    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory, "golden.syzp")
            main(["golden-faint-stars", "--out", str(out)])
            self.assertEqual(out.read_bytes(), CHECKED_IN.read_bytes())


if __name__ == "__main__":
    unittest.main()
