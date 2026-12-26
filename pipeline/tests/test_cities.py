import tempfile
import unittest
import zipfile
from dataclasses import replace
from pathlib import Path

from syzygy_pipeline import cities, pack
from syzygy_pipeline.__main__ import main
from syzygy_pipeline.cities import City

KOLN = City(
    "Köln",
    "North Rhine-Westphalia",
    "DE",
    "50.93333",
    "6.95",
    1_024_621,
    "Europe/Berlin",
    ("Cologne", "Colonia"),
)
DOWNLOADED = Path(__file__).parent.parent / "build" / "cache"
GOLDEN = Path(__file__).parent.parent.parent / "engine/skydata/tests/data/golden-cities.syzp"
REFERENCE = Path(__file__).parent.parent / "reference" / "cities.csv"


def geonames_row(**change: str) -> str:
    row = {
        "id": "2886242",
        "name": "Köln",
        "ascii": "Koeln",
        "others": "CGN,Cologne,KOELN,Koln,Kölle,Кёльн,cologne,Colonia,Köln",
        "latitude": "50.93333",
        "longitude": "6.95",
        "class": "P",
        "code": "PPLA2",
        "country": "DE",
        "cc2": "",
        "region": "07",
        "admin2": "",
        "admin3": "",
        "admin4": "",
        "population": "1024621",
        "elevation": "",
        "dem": "58",
        "zone": "Europe/Berlin",
        "changed": "2026-01-01",
    }
    return "\t".join((row | change).values())


class ReadTest(unittest.TestCase):
    def read(self, *rows: str) -> list[City]:
        with tempfile.TemporaryDirectory() as directory:
            archive, regions = Path(directory, "cities.zip"), Path(directory, "regions.txt")
            with zipfile.ZipFile(archive, "w") as file:
                file.writestr("cities15000.txt", "\n".join(rows))
            regions.write_text("DE.07\tNorth Rhine-Westphalia\tx\t1\n", encoding="utf-8")
            return cities.read_geonames(archive, regions)

    def test_a_city_has_its_region_and_other_latin_names(self) -> None:
        self.assertEqual(
            self.read(geonames_row()),
            [replace(KOLN, other_names=("Cologne", "KOELN", "Kölle", "Colonia"))],
        )

    def test_small_cities_have_no_other_names(self) -> None:
        self.assertEqual(self.read(geonames_row(population="29999"))[0].other_names, ())

    def test_neighbourhoods_are_left_out(self) -> None:
        rows = [geonames_row(code=code) for code in ("PPLX", "PPLH", "PPLQ", "PPLW", "PPLCH")]
        self.assertEqual(self.read(*rows), [])

    def test_districts_and_junk_are_left_out(self) -> None:
        rows = [
            geonames_row(name="Paris 15 Vaugirard"),
            geonames_row(name="Marseille 01"),
            geonames_row(name="Seen (Kreis 3)"),
            geonames_row(name="Someone's home", population="999"),
            geonames_row(id="7259466"),
        ]
        self.assertEqual(self.read(*rows), [])
        self.assertEqual(len(self.read(geonames_row(code="PPLC", population="0"))), 1)

    def test_zones_have_names_that_old_phones_know(self) -> None:
        for zone, known in (
            ("Europe/Kyiv", "Europe/Kiev"),
            ("America/Nuuk", "America/Godthab"),
            ("America/Ciudad_Juarez", "America/Denver"),
            ("America/Coyhaique", "America/Punta_Arenas"),
        ):
            with self.subTest(zone):
                self.assertEqual(self.read(geonames_row(zone=zone))[0].zone, known)

    def test_the_largest_comes_first(self) -> None:
        found = self.read(
            geonames_row(name="Small", population="20000", region="99"), geonames_row()
        )
        self.assertEqual([city.name for city in found], ["Köln", "Small"])
        self.assertEqual(found[1].region, "")


class ReferenceTest(unittest.TestCase):
    def test_cities_survive_the_csv(self) -> None:
        small = replace(KOLN, name='A "b", c', region="", population=7, other_names=())
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory, "cities.csv")
            cities.write_cities([KOLN, small], path)
            self.assertEqual(cities.read_cities(path), [KOLN, small])

    def test_the_committed_cities_are_complete(self) -> None:
        known = cities.read_cities(REFERENCE)
        cities.validate(known, {city.zone for city in known})
        self.assertEqual(known, sorted(known, key=cities.order))
        places = {(city.name, city.country, city.latitude, city.longitude) for city in known}
        self.assertEqual(len(places), len(known))
        self.assertLessEqual(max(len(city.name.encode()) for city in known), 64)
        self.assertEqual([city for city in known if cities.DISTRICT.match(city.name)], [])
        self.assertFalse(any("http" in city.name for city in known))
        self.assertFalse({city.zone for city in known} & set(cities.OLDER_ZONES))
        with self.assertRaisesRegex(SystemExit, "time zones"):
            cities.validate(known, {"Europe/Berlin"})
        with self.assertRaisesRegex(SystemExit, "cities"):
            cities.validate(known[:100], {city.zone for city in known})

    def test_smaller_famous_places_have_their_local_names(self) -> None:
        others = {
            (name, city.name, city.country)
            for city in cities.read_cities(REFERENCE)
            for name in city.other_names
        }
        for known in (
            ("Venezia", "Venice", "IT"),
            ("Rodos", "Rhodes", "GR"),
            ("Lucerne", "Luzern", "CH"),
        ):
            with self.subTest(known):
                self.assertIn(known, others)

    @unittest.skipUnless((DOWNLOADED / "geonames-cities15000.zip").exists(), "not downloaded")
    def test_cities_are_reproducible(self) -> None:
        found = cities.read_geonames(
            DOWNLOADED / "geonames-cities15000.zip", DOWNLOADED / "geonames-admin1.txt"
        )
        self.assertEqual(found, cities.read_cities(REFERENCE))


class PackTest(unittest.TestCase):
    def test_checked_in_golden_matches_generator(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory, "golden.syzp")
            main(["golden-cities", "--out", str(out)])
            self.assertEqual(out.read_bytes(), GOLDEN.read_bytes())

    def test_sections(self) -> None:
        singapore = City("Singapore", "", "SG", "1.28967", "103.85007", 5, "Asia/Singapore", ())
        sections = dict(
            pack.encode_cities([KOLN, singapore], [("America/Nome", 232_204, -595_465)])
        )
        self.assertEqual(
            sections[pack.CITIES],
            pack.encode_table(
                [(5_093_333, 695_000, 1_024_621, 0, 1), (128_967, 10_385_007, 5, 1, 0)]
            ),
        )
        self.assertEqual(
            sections[pack.CITY_NAMES],
            pack.encode_labels([("Köln", "Cologne", "Colonia"), ("Singapore",)]),
        )
        self.assertEqual(
            sections[pack.TIME_ZONES], pack.encode_zones([("America/Nome", 232_204, -595_465)])
        )
        self.assertEqual(
            sections[pack.CITY_REGIONS],
            pack.encode_labels([("DE North Rhine-Westphalia",), ("SG",)]),
        )
        self.assertEqual(
            sections[pack.CITY_ZONES], pack.encode_labels([("Asia/Singapore",), ("Europe/Berlin",)])
        )

    def test_places_out_of_range_are_refused(self) -> None:
        for change in ({"latitude": "90.1"}, {"longitude": "-180.1"}, {"country": "D"}):
            with self.subTest(change), self.assertRaises(ValueError):
                pack.encode_cities([replace(KOLN, **change)], [])


if __name__ == "__main__":
    unittest.main()
