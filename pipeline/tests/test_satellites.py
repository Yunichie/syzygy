import csv
import io
import tempfile
import unittest
from dataclasses import replace
from datetime import datetime, timedelta
from decimal import Decimal
from pathlib import Path
from unittest import mock

from syzygy_pipeline.__main__ import SATELLITE_MAGNITUDES, build_satellites, main
from syzygy_pipeline.pack import encode_satellites
from syzygy_pipeline.satellites import Kind, Satellite, check, choose

CHECKED_IN = Path(__file__).parents[2] / "engine/skydata/tests/data"
NOW = datetime(2026, 12, 8, 18)
ORBIT = {
    "OBJECT_NAME": "TEST",
    "OBJECT_ID": "2020-001A",
    "EPOCH": "2026-12-08T12:00:00.000000",
    "MEAN_MOTION": "15.06000000",
    "ECCENTRICITY": ".0002",
    "INCLINATION": "53.05",
    "RA_OF_ASC_NODE": "100",
    "ARG_OF_PERICENTER": "20",
    "MEAN_ANOMALY": "30",
    "NORAD_CAT_ID": "1",
    "BSTAR": ".1E-3",
}


def orbit(number: int, name: str = "TEST", **changes: str) -> dict[str, str]:
    return ORBIT | {"NORAD_CAT_ID": str(number), "OBJECT_NAME": name} | changes


def orbits(*rows: dict[str, str]) -> bytes:
    text = io.StringIO()
    writer = csv.DictWriter(text, list(ORBIT), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return text.getvalue().encode()


def objects(*rows: tuple[int | str, str, str, str, str]) -> bytes:
    lines = ["#JCAT\tSatcat\tType\tBus\tLength\tDiameter", "# Updated 2026 Dec 8"]
    lines += [f"S{row[0]}\t" + "\t".join(map(str, row)) for row in rows]
    return "\n".join(lines).encode()


def chosen(active: bytes, visual: bytes = b"", satcat: bytes = b"") -> list[Satellite]:
    return choose(active, visual or orbits(), satcat or objects(), SATELLITE_MAGNITUDES)


class ChooseTest(unittest.TestCase):
    def test_both_lists_become_one(self) -> None:
        later = "2026-12-08T13:00:00.000000"
        active = orbits(orbit(2), orbit(1), orbit(4, EPOCH=later))
        visual = orbits(orbit(3), orbit(2, EPOCH=later), orbit(4))
        known = chosen(active, visual, objects((1, "P", "-", "3.0", "2.0")))
        self.assertEqual([each.number for each in known], [1, 2, 3, 4])
        self.assertEqual([each.is_bright for each in known], [False, True, True, True])
        self.assertEqual({known[1].epoch, known[3].epoch}, {datetime.fromisoformat(later)})
        self.assertEqual((known[0].launch_year, known[0].launch_number), (2020, 1))
        self.assertEqual(known[0].elements[0], Decimal("15.06"))
        self.assertEqual(known[0].drag, Decimal("0.0001"))

    def test_rocket_bodies_are_named_without_their_suffix(self) -> None:
        sizes = objects((1, "R2", "-", "10.4", "3.9"), (2, "R", "-", "9.0", "3.0"))
        rows = orbits(orbit(1, "SL-16 R/B"), orbit(2, "BREEZE-M"), orbit(3, "SL-12 R/B(2)"))
        known = chosen(rows, satcat=sizes)
        self.assertEqual([each.name for each in known], ["SL-16", "BREEZE-M", "SL-12"])
        self.assertEqual({each.kind for each in known}, {Kind.ROCKET})

    def test_parts_and_visitors_of_a_station_are_left_out(self) -> None:
        station = orbit(25544, "ISS (ZARYA)", MEAN_MOTION="15.5", INCLINATION="51.64")
        module = station | {
            "OBJECT_NAME": "ISS (NAUKA)",
            "NORAD_CAT_ID": "49044",
            "MEAN_MOTION": "15.500023",
            "EPOCH": "2026-12-08T06:00:00.000000",
            "MEAN_ANOMALY": "75",
        }
        older = module | {
            "NORAD_CAT_ID": "49045",
            "EPOCH": "2026-12-06T12:00:00.000000",
            "RA_OF_ASC_NODE": "109.9",
            "ARG_OF_PERICENTER": "12.6",
            "MEAN_ANOMALY": "30",
        }
        boosted = station | {"NORAD_CAT_ID": "49046", "MEAN_MOTION": "15.5034"}
        other = module | {"OBJECT_NAME": "PROVES", "NORAD_CAT_ID": "3", "MEAN_MOTION": "15.5148"}
        behind = module | {"OBJECT_NAME": "BEHIND", "NORAD_CAT_ID": "4", "MEAN_ANOMALY": "95"}
        sizes = objects((3, "P", "-", "3.0", "2.0"))
        known = chosen(orbits(station, module, older, boosted, other, behind), satcat=sizes)
        self.assertEqual([each.name for each in known], ["PROVES", "BEHIND", "ISS (ZARYA)"])
        self.assertEqual(known[-1].kind, Kind.STATION)

    def test_brightness_comes_from_the_table_first(self) -> None:
        station = orbit(25544, "ISS (ZARYA)", INCLINATION="51.64")
        rows = orbits(station, orbit(1, "STARLINK-1"), orbit(2, "STARLINK-2"))
        sizes = objects((25544, "P", "-", "12.6", "4.2"), (1, "P", "Starlink V2MD", "3", "2"))
        magnitudes = [each.standard_mag for each in chosen(rows, satcat=sizes)]
        self.assertEqual(magnitudes, [6.47, 7.15, -1.8])

    def test_a_misleading_size_gives_way_to_the_table(self) -> None:
        sizes = objects((694, "P A", "AC R&D", "0.6", "1.5"), (59588, "P", "Cubesat", "0.3", "0.2"))
        known = chosen(orbits(orbit(694, "ATLAS CENTAUR 2"), orbit(59588, "ACS3")), satcat=sizes)
        self.assertEqual([each.standard_mag for each in known], [2.7, 2.0])

    def test_brightness_follows_from_size(self) -> None:
        sizes = objects((1, "R3", "-", "12.4", "3.0"), (2, "P", "-", "12.4", "3.0"))
        rocket, other = chosen(orbits(orbit(1, "CZ-3B R/B"), orbit(2)), satcat=sizes)
        self.assertAlmostEqual(rocket.standard_mag, 3.68, delta=0.01)
        self.assertAlmostEqual(other.standard_mag, 4.01, delta=0.01)

    def test_a_satellite_without_a_size_gets_the_typical_brightness(self) -> None:
        sizes = objects(
            (1, "P", "-", "1", "1"), (2, "P", "-", "5", "1"), (3, "P", "-", "50", "2"),
            (4, "P", "-", "-", "?"), ("NNA", "P", "-", "90", "9"),
            (6, "R1", "-", "50", "5"), (7, "R1", "-", "60", "5"),
        )  # fmt: skip
        known = chosen(orbits(*(orbit(number) for number in range(1, 8))), satcat=sizes)
        self.assertEqual([each.standard_mag for each in known[3:5]], [known[1].standard_mag] * 2)

    def test_an_answer_without_orbits_is_refused(self) -> None:
        with self.assertRaises(SystemExit):
            chosen(b"GP data has not updated since your last download")


class CheckTest(unittest.TestCase):
    def setUp(self) -> None:
        usual = chosen(orbits(orbit(1)), satcat=objects((1, "P", "-", "3", "2")))[0]
        self.known = [replace(usual, number=n, is_bright=n <= 100) for n in range(1, 10_001)]
        self.known += [replace(usual, number=n, kind=Kind.STATION) for n in (25544, 48274)]

    def refuses(self, known: list[Satellite], now: datetime = NOW) -> None:
        with self.assertRaises(SystemExit):
            check(known, now)

    def test_a_usual_list_is_published(self) -> None:
        check(self.known, NOW)

    def test_short_lists_are_not_published(self) -> None:
        self.refuses([*self.known[:100], *self.known[103:]])
        self.refuses([replace(self.known[0], is_bright=False), *self.known[1:]])
        self.refuses([*self.known[:-1], replace(self.known[0], number=48275)])

    def test_old_orbits_are_not_published(self) -> None:
        check(self.known, NOW + timedelta(days=2))
        self.refuses(self.known, NOW + timedelta(days=3))

    def test_impossible_values_are_not_published(self) -> None:
        usual = self.known[0]
        for place, value in (
            *((0, "0"), (0, "17.1"), (1, "1"), (2, "180.1"), (2, "-0.1")),
            *((3, "360.1"), (3, "-0.1"), (5, "360.1")),
        ):
            elements = list(usual.elements)
            elements[place] = Decimal(value)
            with self.subTest(place=place, value=value):
                self.refuses([replace(usual, elements=tuple(elements)), *self.known[1:]])
        for change in (
            *({"standard_mag": 15.1}, {"standard_mag": -5.1}),
            *({"launch_year": 1956}, {"launch_year": 2027}),
            *({"drag": Decimal("10")}, {"epoch": NOW + timedelta(days=2)}),
        ):
            with self.subTest(change):
                self.refuses([replace(usual, **change), *self.known[1:]])


class PackTest(unittest.TestCase):
    def test_golden_packs_are_reproducible(self) -> None:
        for name, which in (("", "first"), ("-next", "next"), ("-many", "many")):
            with self.subTest(which), tempfile.TemporaryDirectory() as directory:
                out = Path(directory, "golden.syzp")
                main(["golden-satellites", "--which", which, "--out", str(out)])
                self.assertEqual(
                    out.read_bytes(), (CHECKED_IN / f"golden-satellites{name}.syzp").read_bytes()
                )

    def test_values_that_would_be_rounded_are_refused(self) -> None:
        for changes in ({"INCLINATION": "53.05001"}, {"MEAN_MOTION": "15.060000001"}):
            known = chosen(orbits(orbit(1, **changes)), satcat=objects((1, "P", "-", "3", "2")))
            with self.subTest(changes), self.assertRaises(ValueError):
                encode_satellites(known)

    def test_satellites_are_built_from_downloaded_lists(self) -> None:
        stations = [
            orbit(25544, INCLINATION="51.64", OBJECT_ID="1998-067A"),
            orbit(48274, INCLINATION="41.47", OBJECT_ID="2021-035A"),
        ]
        usual = [orbit(number) for number in range(1, 10_001)]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            lists = [root / name for name in ("active", "visual", "satcat")]
            lists[1].write_bytes(orbits(*usual[:100]))
            lists[2].write_bytes(objects((1, "P", "-", "3", "2")))
            built = []
            for name in ("first", "second"):
                lists[0].write_bytes(orbits(*usual, *stations))
                out = root / name / "satellites.syzp"
                with mock.patch("syzygy_pipeline.__main__.download", side_effect=lists):
                    build_satellites(root, out, NOW)
                built.append(out.read_bytes())
            self.assertEqual(*built)
            lists[0].write_bytes(orbits(*usual[:100], *usual[103:], *stations))
            out = root / "short.syzp"
            with (
                mock.patch("syzygy_pipeline.__main__.download", side_effect=lists),
                self.assertRaises(SystemExit),
            ):
                build_satellites(root, out, NOW)
            self.assertFalse(out.exists())
