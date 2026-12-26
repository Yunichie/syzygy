import struct
import tempfile
import unittest
import zlib
from dataclasses import replace
from itertools import pairwise
from pathlib import Path

import numpy as np

from syzygy_pipeline import galaxy_pack
from syzygy_pipeline.__main__ import main
from syzygy_pipeline.deep_sky import GALAXY, DeepSkyObject

CHECKED_IN = Path(__file__).parents[2] / "engine/skydata/tests/data/golden-galaxies.syzp"
CELL_DEG = 360 / galaxy_pack.RA_CELLS


class Bits:
    def __init__(self, data: bytes) -> None:
        self.bits = "".join(f"{byte:08b}" for byte in data)
        self.at = 0

    def take(self, count: int) -> int:
        self.at += count
        return int(self.bits[self.at - count : self.at] or "0", 2)

    def symbol(self, lengths: list[int]) -> int:
        codes, code = {}, 0
        for length in range(1, 10):
            for symbol, each in enumerate(lengths):
                if each == length:
                    codes[f"{code:0{length}b}"] = symbol
                    code += 1
            code *= 2
        for length in range(1, 10):
            if self.bits[self.at : self.at + length] in codes:
                self.at += length
                return codes[self.bits[self.at - length : self.at]]
        raise AssertionError("not a code")

    def value(self, lengths: list[int]) -> int:
        symbol = self.symbol(lengths)
        if symbol < 16:
            return symbol
        dropped = symbol // 8 - 1
        return (symbol % 8 + 8 << dropped) + self.take(dropped)


def read_lengths(data: bytes) -> list[list[int]]:
    tables, at = [], 0
    while at < len(data):
        end = at + 1 + data[at]
        tables.append([half for byte in data[at + 1 : end] for half in (byte >> 4, byte & 15)])
        at = end
    return tables


def size_table(size: int) -> int:
    dropped = max(size.bit_length() - 3, 0)
    return min((size >> dropped) + 4 * dropped, 24)


def read_pack(sections: list[tuple[int, bytes]]) -> list[tuple]:
    index, codes, styles, numbers, data = (section for _, section in sections)
    bands = struct.unpack_from("<H", index)[0]
    cells = struct.unpack_from(f"<{bands}H", index, 2)
    tiles = list(struct.iter_unpack("<IIIIIhHHxx", index[2 + 2 * bands :]))
    kinds, tables = struct.unpack_from("<15H", codes), read_lengths(codes[30:])
    styles = styles.decode().split("\n")
    height = -(-galaxy_pack.DEC_CELLS // bands)
    corners = [(band, count, cell) for band, count in enumerate(cells) for cell in range(count)]
    shorts_end = 3 * tiles[-1][2]
    check = unittest.TestCase()
    check.assertEqual(zlib.crc32(numbers), tiles[-1][4])
    found = []
    for (band, columns, column), (tile, following) in zip(corners, pairwise(tiles), strict=True):
        first, start, short, long, crc, magnitude, span, names_at = tile
        blob, count = data[start : following[1]], following[0] - first
        check.assertEqual(zlib.crc32(blob), crc)
        width = -(-galaxy_pack.RA_CELLS // columns)
        place_bits = (width * height - 1).bit_length()
        steps, places, sizes = (Bits(blob) for _ in range(3))
        places.at = count + span
        sizes.at = places.at + count * place_bits
        names = Bits(blob[names_at:])
        kind_lengths = [names.take(4) for _ in range(16)] if count else []
        previous = None
        for _ in range(count):
            while not steps.take(1):
                magnitude += 1
            from_west, from_south = divmod(places.take(place_bits), height)
            ra = -(-column * galaxy_pack.RA_CELLS // columns) + from_west
            dec = -(-band * galaxy_pack.DEC_CELLS // bands) + from_south
            if previous and previous[0] == magnitude:
                major = previous[1] - sizes.value(tables[6 + size_table(previous[1])])
            else:
                major = sizes.value(tables[min(max(magnitude // 100 - 12, 0), 5)])
            previous = (magnitude, major)
            minor = major - sizes.value(tables[31 + size_table(major)]) if major else 0
            angle = None
            if minor != major:
                angle = sizes.take(7)
                angle = angle if angle < 76 else 2 * angle + sizes.take(1) - 76
            kind = names.symbol(kind_lengths)
            style = kinds[kind] if kind < 15 else names.take(11)
            text = styles[style % 2**15]
            if "±" in text:
                apart = [0, 0]
                if style < 2**15:
                    apart = [names.value(tables[56 + 16 * axis + kind]) for axis in range(2)]
                    apart = [-(each + 1) // 2 if each % 2 else each // 2 for each in apart]
                name = (text, *apart)
            elif text.count("#") <= 7:
                name = (text, int.from_bytes(numbers[3 * short : 3 * short + 3], "little"))
                short += 1
            else:
                at = shorts_end + 7 * long
                name = (text, int.from_bytes(numbers[at : at + 7], "little"))
                long += 1
            found.append((ra, dec, magnitude, major, minor, angle, name))
        check.assertEqual((short, long), following[2:4])
    return found


def galaxy(name: str, ra_deg: float, dec_deg: float, mag: float, size: tuple = ()) -> DeepSkyObject:
    major, minor, angle = size or (None, None, None)
    return DeepSkyObject(
        *(ra_deg, dec_deg, GALAXY, major, minor, angle, mag, 1, mag, (name,), (), "")
    )


def many(count: int) -> list[DeepSkyObject]:
    generator = np.random.default_rng(1)
    galaxies = []
    for number in range(count):
        ra_deg = generator.uniform(0, 360)
        dec_deg = float(np.degrees(np.arcsin(generator.uniform(-1, 1))))
        major = int(generator.integers(1, 3_000))
        minor = int(generator.integers(1, major + 1))
        known = (major / 100, minor / 100, int(generator.integers(0, 180)))
        mag = round(float(generator.uniform(11, 18)), 3)
        galaxies.append(galaxy(f"PGC {number}", ra_deg, dec_deg, mag, known if number % 9 else ()))
    return galaxies


class GalaxyPackTest(unittest.TestCase):
    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory, "golden.syzp")
            main(["golden-galaxies", "--out", str(out)])
            self.assertEqual(out.read_bytes(), CHECKED_IN.read_bytes())

    def test_every_galaxy_reads_back(self) -> None:
        galaxies = many(2_000)
        found = read_pack(galaxy_pack.encode_galaxies(galaxies, 5))
        self.assertEqual(sorted(row[6][1] for row in found), list(range(2_000)))
        for ra, dec, magnitude, major, minor, angle, (_, number) in found:
            each = galaxies[number]
            self.assertAlmostEqual((ra + 0.5) * CELL_DEG, each.ra_deg, delta=0.51 * CELL_DEG)
            dec_deg = (dec + 0.5) / 72_000 - 90
            self.assertAlmostEqual(dec_deg, each.dec_deg, delta=0.51 / 72_000)
            self.assertEqual(magnitude, round(round(each.display_mag * 1000) / 10))
            sizes = [round(100 * (size or 0)) for size in (each.major_arcmin, each.minor_arcmin)]
            self.assertEqual([major, minor], sizes)
            is_round = sizes[0] == sizes[1]
            self.assertEqual(angle, None if is_round else each.position_angle_deg)

    def test_the_brightest_come_first_and_the_largest_of_equals(self) -> None:
        galaxies = [
            galaxy("PGC 1", 10, 20, 15.0, (0.5, 0.4, 1)),
            galaxy("PGC 2", 10, 20, 15.0, (0.9, 0.4, 1)),
            galaxy("PGC 3", 10, 20, 14.9, (0.1, 0.1, 1)),
            galaxy("PGC 4", 10, 20, 15.0),
        ]
        found = read_pack(galaxy_pack.encode_galaxies(galaxies, 2))
        self.assertEqual([row[6][1] for row in found], [3, 2, 1, 4])

    def test_bands_fill_the_bits_of_a_place(self) -> None:
        height = -(-galaxy_pack.DEC_CELLS // 49)
        cells = galaxy_pack.cells_per_band(49)
        places = -(-galaxy_pack.RA_CELLS // cells) * height
        bits = np.array([(count - 1).bit_length() for count in places.tolist()])
        self.assertGreater((places * cells).sum() / (cells << bits).sum(), 0.96)

    def test_a_name_that_holds_the_place_keeps_only_what_differs(self) -> None:
        for name, ra_deg, dec_deg, expected in [
            ("WISEA J100004.80+100100.0", 150.02, 10 + 1 / 60, ("WISEA J######.##±######.#", 0, 0)),
            ("WISE J100004.81-100059.9", 150.02, -10 - 1 / 60, ("WISE J######.##±######.#", 1, -1)),
            ("2MASX J00000001+3000000", 359.99995, 30, ("2MASX J########±#######", 2, 0)),
            ("NVSS J100005+100102", 150.02, 10 + 1 / 60, ("NVSS J######±######", 0, 2)),
            ("[RGK2003]J052004.32+043256.9", 80.018, 4.549, ("[RGK2003]J######.##±######.#", 0, 5)),
        ]:
            with self.subTest(name):
                (row,) = read_pack(
                    galaxy_pack.encode_galaxies([galaxy(name, ra_deg, dec_deg, 15.0)], 3)
                )
                self.assertEqual(row[6], expected)

    def test_other_names_keep_their_digits(self) -> None:
        for name, expected in {
            "PGC 7": ("PGC #", 7),
            "ESO 012-045": ("ESO ###-###", 12_045),
            "2MFGC 123": ("2MFGC ###", 123),
            "LCRS B195803.4+395200": ("LCRS B######.#+######", 1_958_034_395_200),
            "UX Psc": ("UX Psc", 0),
            "ABCD 1234567890123456": ("ABCD 1234567890123456", 0),
            "WISEA J100004.80-100100.0": ("WISEA J######.##-######.#", 100_004_801_001_000),
            "WISEA J100064.80+100100.0": ("WISEA J######.##+######.#", 100_064_801_001_000),
            "WISEA J110004.80+100100.0": ("WISEA J######.##+######.#", 110_004_801_001_000),
        }.items():
            with self.subTest(name):
                (row,) = read_pack(
                    galaxy_pack.encode_galaxies([galaxy(name, 150.02, 10 + 1 / 60, 15.0)], 3)
                )
                self.assertEqual(row[6], expected)

    def test_rare_styles_are_spelled_out(self) -> None:
        galaxies = [
            galaxy(f"{chr(65 + number % 26)}{'X' * (number // 26)} {number}", number, 0, 15.0)
            for number in range(100, 360)
        ]
        found = read_pack(galaxy_pack.encode_galaxies(galaxies, 3))
        names = {text.replace("###", str(number)) for text, number in (row[6] for row in found)}
        self.assertEqual(names, {each.designations[0] for each in galaxies})

    def test_unusable_galaxies_are_refused(self) -> None:
        usable = galaxy("PGC 1", 10, 20, 15.0, (0.5, 0.4, 1))
        for change in (
            {"minor_arcmin": 0.6},
            {"major_arcmin": 655.36},
            {"minor_arcmin": 0.001},
            {"position_angle_deg": None},
            {"position_angle_deg": 180},
            {"display_mag": float("nan")},
            {"dec_deg": 91},
            {"designations": ("X" * 65,)},
            {"designations": ("PGC\n1",)},
        ):
            with self.subTest(change), self.assertRaises(ValueError):
                galaxy_pack.encode_galaxies([replace(usable, **change)], 2)

    def test_too_many_styles_are_refused(self) -> None:
        galaxies = [
            galaxy(f"{chr(0x4E00 + number)}", 10, 20, 15.0)
            for number in range(2**galaxy_pack.STYLE_BITS + 1)
        ]
        with self.assertRaises(ValueError):
            galaxy_pack.encode_galaxies(galaxies, 2)


if __name__ == "__main__":
    unittest.main()
