import math
import struct
import tempfile
import unittest
import zlib
from dataclasses import replace
from pathlib import Path

import numpy as np

from syzygy_pipeline import pack
from syzygy_pipeline.__main__ import main, read_stars
from syzygy_pipeline.constellations import read_constellations
from syzygy_pipeline.deep_sky import DeepSkyObject
from syzygy_pipeline.showers import MeteorShower

GOLDEN_STARS = Path(__file__).parent / "data" / "golden-stars.csv"
CHECKED_IN_GOLDEN = (
    Path(__file__).parent / ".." / ".." / "engine" / "skydata" / "tests" / "data" / "golden.syzp"
)
CHECKED_IN_DEEP_SKY = CHECKED_IN_GOLDEN.with_name("golden-deep-sky.syzp")


def build_golden(directory: Path, name: str = "golden.syzp") -> bytes:
    out = directory / name
    main(["golden", "--stars", str(GOLDEN_STARS), "--out", str(out)])
    return out.read_bytes()


def sections(data: bytes) -> list[tuple[int, int, int, int]]:
    count = struct.unpack_from("<I", data, 28)[0]
    return [struct.unpack_from("<IIQQ", data, 32 + 24 * index) for index in range(count)]


def split_table(data: bytes) -> tuple[list[tuple[int, ...]], bytes]:
    row_count, rows_per_block, columns, data_len = struct.unpack_from("<IIII", data)
    block = struct.Struct(f"<I{columns}i{columns}B")
    end = 16 + math.ceil(row_count / rows_per_block) * block.size
    rows = []
    for row in range(row_count):
        start, *rest = block.unpack_from(data, 16 + row // rows_per_block * block.size)
        lows, widths = rest[:columns], rest[columns:]
        at, values = start + row % rows_per_block * sum(widths), []
        for low, width in zip(lows, widths, strict=True):
            packed = data[end + at // 8 : end + (at + width) // 8 + 1]
            values.append(low + (int.from_bytes(packed, "little") >> at % 8) % 2**width)
            at += width
        rows.append(tuple(values))
    return rows, data[end + data_len :]


def table_rows(data: bytes) -> list[tuple[int, ...]]:
    rows, rest = split_table(data)
    if rest:
        raise ValueError(f"{len(rest)} bytes after the table")
    return rows


def star_records(data: bytes) -> list[tuple[int, ...]]:
    _, _, offset, length = sections(data)[1]
    return table_rows(data[offset : offset + length])


class TableTest(unittest.TestCase):
    def test_rows_come_back(self) -> None:
        random = np.random.default_rng(1)
        wide = random.integers(-(2**31), 2**31, (300, 3))
        steady = np.stack([np.arange(300), random.integers(0, 9, 300), np.full(300, -7)], axis=1)
        for rows in (wide, steady, wide[:1], wide[:32], wide[:33]):
            with self.subTest(len(rows)):
                self.assertEqual(table_rows(pack.encode_table(rows)), list(map(tuple, rows)))
        self.assertLess(len(pack.encode_table(steady)), 300 * 2)
        self.assertEqual(split_table(pack.encode_table([]) + b"rest"), ([], b"rest"))

    def test_neighbouring_blocks_share_their_lowest_value(self) -> None:
        rows = [(low + 5 * (row % 2),) for low in (10, 11, 9, 200) for row in range(4)]
        encoded = pack._encode_blocks(np.array(rows, np.int64), 4)
        blocks = struct.iter_unpack("<IiB", encoded[pack.TABLE_HEADER.size :][: 4 * 9])
        self.assertEqual([low for _, low, _ in blocks], [10, 10, 9, 198])
        self.assertEqual(table_rows(encoded), rows)

    def test_rows_out_of_range_are_refused(self) -> None:
        for rows in ([(2**31,)], [(-(2**31) - 1,)], [1, 2]):
            with self.subTest(rows), self.assertRaises(ValueError):
                pack.encode_table(rows)


class GoldenPackTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.data = build_golden(Path(self.directory.name))

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_golden_is_byte_identical_across_runs(self) -> None:
        self.assertEqual(self.data, build_golden(Path(self.directory.name), "again.syzp"))

    def test_checked_in_golden_matches_generator(self) -> None:
        self.assertEqual(self.data, CHECKED_IN_GOLDEN.read_bytes())

    def test_header_and_toc_layout(self) -> None:
        magic, major, minor, pack_id = struct.unpack_from("<4sHH16s", self.data, 0)
        self.assertEqual((magic, major, minor), (b"SYZP", 0, 9))
        self.assertEqual(pack_id, b"golden" + 10 * b"\0")
        entries = sections(self.data)
        self.assertEqual(
            [kind for kind, _, _, _ in entries],
            [
                pack.MANIFEST,
                pack.STARS,
                pack.STAR_COLOURS,
                99,
                pack.EPHEMERIS,
                pack.TIME_ZONES,
                pack.DESIGNATIONS,
                pack.NAMES,
                pack.CONSTELLATION_LINES,
                pack.CONSTELLATIONS,
                pack.CONSTELLATION_BOUNDARIES,
                pack.NICKNAMES,
                pack.METEOR_SHOWERS,
                pack.BODY_MAPS,
                pack.STAR_FACTS,
                pack.SPECTRAL_TYPES,
                pack.STAR_DESIGNATIONS,
            ],
        )
        self.assertEqual(pack.METEOR_SHOWERS, 12)
        self.assertEqual(pack.CONSTELLATION_LINES, 8)
        self.assertEqual((pack.DESIGNATIONS, pack.NAMES), (6, 7))
        for _, crc, offset, length in entries:
            self.assertEqual(offset % 8, 0)
            self.assertLessEqual(offset + length, len(self.data))
            self.assertEqual(crc, zlib.crc32(self.data[offset : offset + length]))

    def test_stars_sorted_by_v_then_source_id(self) -> None:
        self.assertEqual(
            [record[4] for record in star_records(self.data)], [-1460, -1000, 3500, 8000]
        )

    def test_edge_values_encode_without_overflow(self) -> None:
        _, _, pole_north, pole_south = star_records(self.data)
        self.assertEqual(pole_north[0], 0)
        self.assertEqual(pole_north[1], 2**30)
        self.assertEqual(pole_south[1], -(2**30))

    def test_missing_fields_become_defaults(self) -> None:
        _, _, star_2, star_3 = star_records(self.data)
        self.assertEqual(star_2[2:4], (0, 0))
        self.assertEqual(star_3[5], pack.UNKNOWN_B_V)
        self.assertEqual(pack.UNKNOWN_B_V, -32768)


class EncodeStarsTest(unittest.TestCase):
    def test_out_of_range_value_raises(self) -> None:
        star = pack.StarRecord(1, 0.0, 0.0, None, None, 40.0, None)
        with self.assertRaises(ValueError):
            pack.encode_stars([star])


class DesignationsSectionTest(unittest.TestCase):
    def test_tycho_number(self) -> None:
        self.assertEqual(pack.tycho_number("4628-237-1"), 4_628_002_371)
        self.assertEqual(pack.tycho_number("9537-65535-9"), 9_537_655_359)
        for tyc in ("1-2", "0-1-1", "1-1-10", "9538-1-1", "1-65536-1", "a-b-c"):
            with self.subTest(tyc), self.assertRaises(ValueError):
                pack.tycho_number(tyc)

    def test_encode_designations_layout(self) -> None:
        data = pack.encode_designations(read_stars(GOLDEN_STARS))
        self.assertEqual(
            split_table(data),
            ([(1, 32349), (1, 87937), (2, 0), (3, 1)], struct.pack("<QQ", 4_628_002_371, 3)),
        )

    def test_designations_reject_synthetic_keys(self) -> None:
        star = pack.StarRecord(10**19 + 5, 0.0, 0.0, None, None, 5.0, None)
        with self.assertRaises(ValueError):
            pack.encode_designations([star])

    def test_designations_reject_hip_outside_range(self) -> None:
        for hip in (0, 120_417):
            star = pack.StarRecord(1, 0.0, 0.0, None, None, 5.0, None, hip=hip)
            with self.subTest(hip), self.assertRaises(ValueError):
                pack.encode_designations([star])

    def test_sections_share_core_order(self) -> None:
        stars = [
            pack.StarRecord(source_id, float(source_id), 0.0, None, None, v_mag, None)
            for source_id, v_mag in [(9, 5.0001), (3, 5.0004), (6, 4.9996)]
        ]
        designations = pack.encode_designations(stars)
        self.assertEqual(
            split_table(designations), ([(3, 0), (3, 1), (3, 2)], struct.pack("<QQQ", 3, 6, 9))
        )
        records = pack.encode_stars(stars)
        self.assertEqual(
            [record[0] for record in table_rows(records)],
            [35_791_394, 71_582_788, 107_374_182],
        )
        self.assertEqual([star.source_id for star in pack.core_order(stars)], [3, 6, 9])


class NamesSectionTest(unittest.TestCase):
    def test_encode_names_layout(self) -> None:
        data = pack.encode_names(
            read_stars(GOLDEN_STARS), {87937: "Barnard’s Star", 32349: "Sirius"}
        )
        self.assertEqual(
            split_table(data), ([(0, 0, 6), (1, 6, 16)], "SiriusBarnard’s Star".encode())
        )

    def test_encode_names_rejects_bad_names(self) -> None:
        stars = read_stars(GOLDEN_STARS)
        for name in ("", "x" * 65, "A\nB", "A\u202eB"):
            with self.subTest(name), self.assertRaises(ValueError):
                pack.encode_names(stars, {32349: name})


class NicknamesSectionTest(unittest.TestCase):
    def test_objects_are_numbered_stars_then_constellations(self) -> None:
        data = pack.encode_nicknames(
            read_stars(GOLDEN_STARS),
            ["Boo", "Ori"],
            [("Ori", "Hunter"), ("HIP 32349", "Dog Star"), ("Ori", "Giant")],
        )
        self.assertEqual(
            split_table(data), ([(0, 0, 8), (5, 8, 6), (5, 14, 5)], b"Dog StarHunterGiant")
        )

    def test_bad_nicknames_are_rejected(self) -> None:
        stars = read_stars(GOLDEN_STARS)
        for rows in (
            [("HIP 1", "Nowhere")],
            [("Xyz", "Nowhere")],
            [("Ori", "")],
            [("Ori", "Hunter"), ("Boo", "Hunter")],
        ):
            with self.subTest(rows), self.assertRaises(ValueError):
                pack.encode_nicknames(stars, ["Boo", "Ori"], rows)


class ShowersSectionTest(unittest.TestCase):
    def test_encode_showers_layout(self) -> None:
        data = pack.encode_showers(
            [
                MeteorShower("Lyrids", 45.0, 270.0, 30.0, 20.8, "A paper"),
                MeteorShower("Southern Delta Aquariids", 120.0, 315.0, -45.0, 30.4, "A paper"),
            ]
        )
        self.assertEqual(
            [struct.unpack_from("<24sIiIH2x", data, offset) for offset in (0, 40)],
            [
                (b"Lyrids" + 18 * b"\0", 3 * 2**30, 357_913_941, 2**29, 21),
                (b"Southern Delta Aquariids", 7 * 2**29, -(2**29), 1_431_655_765, 30),
            ],
        )
        self.assertEqual(len(data), 80)

    def test_encode_showers_rejects_bad_rows(self) -> None:
        good = MeteorShower("Lyrids", 45.0, 270.0, 30.0, 20.8, "A paper")
        for showers in (
            [replace(good, name="")],
            [replace(good, name="L" * 25)],
            [replace(good, name="Lyr\nids")],
            [replace(good, radiant_dec_deg=90.1)],
            [replace(good, peak_solar_longitude_deg=-1.0)],
            [replace(good, zenithal_hourly_rate=0.4)],
            [replace(good, zenithal_hourly_rate=65_536.0)],
            [good] * 65,
        ):
            with self.subTest(showers[0]), self.assertRaises(ValueError):
                pack.encode_showers(showers)


class MapsSectionTest(unittest.TestCase):
    def test_encode_maps_layout(self) -> None:
        self.assertEqual(
            pack.encode_maps([(4, b"abc"), (9, b"de")]),
            struct.pack("<I4xIIII", 2, 4, 3, 9, 2) + b"abcde",
        )

    def test_encode_maps_rejects(self) -> None:
        for maps in (
            [(9, b"a"), (4, b"a")],
            [(4, b"a"), (4, b"a")],
            [(4, b"")],
            [(4, bytes(2**20 + 1))],
            [(map_id, b"a") for map_id in range(17)],
        ):
            with self.subTest(len(maps)), self.assertRaises(ValueError):
                pack.encode_maps(maps)


class StarFactsSectionTest(unittest.TestCase):
    FACTS = pack.StarFacts(39801, 2061, 113271, 497.5, False, "M2Ib", ("α Ori", "58 Ori"))

    def test_encode_star_facts_layout(self) -> None:
        near = replace(self.FACTS, distance_ly=8.5, exact=True, spectral_type="A0m", names=())
        facts, types, names = pack.encode_star_facts([self.FACTS, pack.StarFacts(), near])
        self.assertEqual((facts[0], types[0], names[0]), (16, 17, 18))
        numbers, rest = [], facts[1]
        for _ in range(3):
            rows, rest = split_table(rest)
            numbers.append(rows)
        self.assertEqual(numbers, [[(n,), (0,), (n,)] for n in (39801, 113271, 2061)])
        self.assertEqual(
            table_rows(rest),
            [
                (*struct.unpack("<i", struct.pack("<f", 497.5)), 0, 2),
                (0, 0, 0),
                (*struct.unpack("<i", struct.pack("<f", 8.5)), 1, 1),
            ],
        )
        self.assertEqual(split_table(types[1]), ([(0, 0, 3), (1, 3, 4)], b"A0mM2Ib"))
        self.assertEqual(split_table(names[1]), ([(0, 0, 6), (0, 6, 6)], "α Ori58 Ori".encode()))

    def test_encode_star_facts_rejects(self) -> None:
        for change in (
            {"hd": 359_084},
            {"sao": -1},
            {"hr": 9_111},
            {"spectral_type": "x" * 65},
            {"distance_ly": -1.0},
            {"distance_ly": float("nan")},
            {"distance_ly": float("inf")},
        ):
            with self.subTest(change), self.assertRaises(ValueError):
                pack.encode_star_facts([replace(self.FACTS, **change)])


class DeepSkySectionTest(unittest.TestCase):
    GALAXY = DeepSkyObject(90, -45, 1, 120.5, 40.25, 35, 3.75, 1, 3.75, ("M 202",), (), "Vir")

    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "golden.syzp"
            main(["golden-deep-sky", "--out", str(out)])
            self.assertEqual(out.read_bytes(), CHECKED_IN_DEEP_SKY.read_bytes())

    def test_encode_deep_sky_layout(self) -> None:
        unknown = replace(
            self.GALAXY,
            kind=9,
            major_arcmin=None,
            minor_arcmin=None,
            position_angle_deg=None,
            mag=None,
            band=0,
            display_mag=8.0,
        )
        blue = replace(self.GALAXY, mag=4.51, band=2)
        self.assertEqual(
            table_rows(pack.encode_deep_sky([self.GALAXY, blue, unknown])),
            [
                (6_480_000, -3_240_000, 12050, 4025, 375, 1, 1, 35),
                (6_480_000, -3_240_000, 12050, 4025, 375, 1, 2, 35),
                (6_480_000, -3_240_000, 0, 0, 800, 9, 0, 255),
            ],
        )

    def test_encode_deep_sky_rejects(self) -> None:
        for change in (
            {"major_arcmin": 655.36},
            {"minor_arcmin": 180.0},
            {"major_arcmin": None},
            {"position_angle_deg": 180},
            {"kind": 0},
            {"kind": 11},
            {"display_mag": float("nan")},
            {"display_mag": 3.76},
            {"band": 2},
            {"band": 0},
            {"mag": None},
        ):
            with self.subTest(change), self.assertRaises(ValueError):
                pack.encode_deep_sky([replace(self.GALAXY, **change)])

    def test_labels_keep_their_object(self) -> None:
        self.assertEqual(
            split_table(pack.encode_labels([("M 31", "NGC 224"), (), ("B 33",)])),
            ([(0, 0, 4), (0, 4, 7), (2, 11, 4)], b"M 31NGC 224B 33"),
        )


class LinesSectionTest(unittest.TestCase):
    def test_lines_use_core_order(self) -> None:
        stars = [
            pack.StarRecord(hip, 0.0, 0.0, None, None, v_mag, None, hip=hip)
            for hip, v_mag in ((10, 5.0), (20, 1.0), (30, 3.0))
        ]
        self.assertEqual(
            pack.encode_lines(
                stars, ["Pup", "Vel"], [("PUP", 10, 30), ("VEL", 10, 20), ("PUP", 30, 20)]
            ),
            struct.pack("<IIB3xIIB3xIIB3x", 0, 1, 0, 0, 2, 1, 1, 2, 0),
        )

    def test_lines_carry_their_constellation(self) -> None:
        abbreviations = [abbreviation for abbreviation, *_ in read_constellations()]
        stars = [
            pack.StarRecord(hip, 0.0, 0.0, None, None, 1.0, None, hip=hip) for hip in (39429, 39757)
        ]
        data = pack.encode_lines(stars, abbreviations, [("PUP", 39429, 39757)])
        self.assertEqual(abbreviations[pack.LINE.unpack(data)[2]], "Pup")

    def test_lines_reject_bad_pairs(self) -> None:
        stars = read_stars(GOLDEN_STARS)
        for lines in (
            [("ORI", 1, 32349)],
            [("ORI", 32349, 32349)],
            [("ORI", 32349, 87937), ("ORI", 87937, 32349)],
            [("ORI", 32349, 87937), ("CMA", 87937, 32349)],
            [("XYZ", 32349, 87937)],
        ):
            with self.subTest(lines), self.assertRaises(ValueError):
                pack.encode_lines(stars, ["CMa", "Ori"], lines)


class EphemerisSectionTest(unittest.TestCase):
    def test_ephemeris_section_layout(self) -> None:
        first = np.arange(12, dtype=np.int32).reshape(2, 3, 2)
        second = np.array([[[7], [-8], [9]]], dtype=np.int32)
        data = pack.encode_ephemeris(
            81.3,
            [
                pack.SeriesRecord(301, 2_415_018.5, 32.0, 0.5, first),
                pack.SeriesRecord(10, 2_415_018.5, 73_053.0, 2.0, second),
            ],
        )
        self.assertEqual(struct.unpack_from("<dI4x", data, 0), (81.3, 2))
        self.assertEqual(struct.unpack_from("<I4xddd", data, 16), (301, 2_415_018.5, 32.0, 0.5))
        rows, rest = split_table(data[48:])
        self.assertEqual(rows, [(0, 1, 2, 3, 4, 5), (6, 7, 8, 9, 10, 11)])
        self.assertEqual(struct.unpack_from("<I4xddd", rest), (10, 2_415_018.5, 73_053.0, 2.0))
        self.assertEqual(table_rows(rest[32:]), [(7, -8, 9)])

    def test_ephemeris_rejects_bad_input(self) -> None:
        good = np.zeros((1, 3, 1), dtype=np.int32)
        for ratio, interval_days, step_km, coefficients in [
            (81.3, 1.0, 1.0, np.zeros((1, 3, 1))),
            (81.3, 1.0, 1.0, np.zeros((1, 2, 1), dtype=np.int32)),
            (81.3, 1.0, 1.0, np.zeros((0, 3, 1), dtype=np.int32)),
            (81.3, 1.0, 1.0, np.zeros((1, 3, 0), dtype=np.int32)),
            (81.3, 0.0, 1.0, good),
            (81.3, -1.0, 1.0, good),
            (81.3, 1.0, 0.0, good),
            (81.3, 1.0, float("nan"), good),
            (float("inf"), 1.0, 1.0, good),
        ]:
            with self.assertRaises(ValueError):
                series = pack.SeriesRecord(10, 2_415_018.5, interval_days, step_km, coefficients)
                pack.encode_ephemeris(ratio, [series])


class ZonesSectionTest(unittest.TestCase):
    def test_encode_zones_layout(self) -> None:
        data = pack.encode_zones([("Asia/Kolkata", 81120, 318120), ("Europe/London", 185430, -451)])
        self.assertEqual(len(data), 80)
        self.assertEqual(
            pack.ZONE.unpack_from(data, 0), (b"Asia/Kolkata" + 20 * b"\0", 81120, 318120)
        )
        self.assertEqual(
            pack.ZONE.unpack_from(data, 40), (b"Europe/London" + 19 * b"\0", 185430, -451)
        )

    def test_encode_zones_rejects_bad_rows(self) -> None:
        for rows in (
            [("Europe/London", 0, 0), ("Asia/Kolkata", 0, 0)],
            [("Europe/London", 0, 0), ("Europe/London", 0, 0)],
            [("A" * 33, 0, 0)],
            [("Zürich", 0, 0)],
            [("", 0, 0)],
            [("Europe/London", 324001, 0)],
            [("Europe/London", 0, -648001)],
        ):
            with self.subTest(rows), self.assertRaises(ValueError):
                pack.encode_zones(rows)


if __name__ == "__main__":
    unittest.main()
