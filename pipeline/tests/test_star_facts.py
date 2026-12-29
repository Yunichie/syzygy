import dataclasses
import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline import star_facts
from syzygy_pipeline.pack import StarFacts, StarRecord
from syzygy_pipeline.star_facts import HipparcosFacts, distance


def written(text: str) -> Path:
    with tempfile.NamedTemporaryFile("w", delete=False, encoding="utf-8") as file:
        file.write(text)
    return Path(file.name)


class DistanceTest(unittest.TestCase):
    def test_the_better_parallax_wins(self) -> None:
        self.assertAlmostEqual(distance([(6.55, 0.83), (5.0, 0.9)])[0], 497.95, 2)
        self.assertAlmostEqual(distance([(5.0, 0.9), (6.55, 0.83)])[0], 497.95, 2)
        self.assertAlmostEqual(distance([None, (379.21, 1.58)])[0], 8.601, 3)

    def test_poor_and_negative_parallaxes_are_left_out(self) -> None:
        for parallaxes in ([], [None], [(1.0, 0.21)], [(-3.0, 0.1)], [(0.0, 0.1)], [(3.0, 0.0)]):
            with self.subTest(parallaxes):
                self.assertEqual(distance(parallaxes), (0.0, False))
        self.assertAlmostEqual(distance([(-3.0, 0.1), (10.0, 2.0)])[0], 326.156, 3)

    def test_only_near_and_well_measured_stars_are_exact(self) -> None:
        self.assertTrue(distance([(379.21, 1.58)])[1])
        self.assertFalse(distance([(40.0, 0.9)])[1])
        self.assertFalse(distance([(30.0, 0.1)])[1])


class ReadTest(unittest.TestCase):
    def test_hipparcos_prefers_the_new_reduction(self) -> None:
        path = written(
            "hip,hd,sptype,plx,e_plx,new_plx,new_e_plx\n"
            "27989,39801,M2Ib,7.63,1.64,6.55,0.83\n"
            "32349,48915,A0m...,379.21,1.58,,\n"
            "7,,,,,,\n"
        )
        self.assertEqual(
            star_facts.read_hipparcos_facts(path),
            {
                27989: HipparcosFacts(39801, "M2Ib", (6.55, 0.83)),
                32349: HipparcosFacts(48915, "A0m", (379.21, 1.58)),
                7: HipparcosFacts(0, "", None),
            },
        )

    def test_only_plain_wikidata_codes_are_read(self) -> None:
        path = written("star,code\nHIP 27989,58 Ori\nHIP 6A,HR 8\nNGC 5,HR 9\n")
        self.assertEqual(star_facts.read_wikidata_codes(path), [(27989, "58 Ori")])

    def test_iau_codes_are_spelled_alike(self) -> None:
        header = "proper names|HIP|Bayer ID|Designation|Constellation"
        rows = (
            "Antares|80763|α Sco|HR 6134|Sco",
            "Okab|93506|κ1  Tau|* kap Tau|Tau",
            "Kuma|2|ν2 Draconis|HR 5 A|Dra",
            "Sarin|3|ϵ Her|HD 9|Her",
            "Atlas|4|27 Tauri||Tau",
            "Garnet|8|\u00b5 Cep||Cep",
            "Moved|6|2 UMi A||Cep",
            "Nobody|_|α Ori|HR 1|Ori",
        )
        table = "".join(
            f"<tr>{''.join(f'<td>{cell}</td>' for cell in row.split('|'))}</tr>"
            for row in (header, *rows)
        )
        self.assertEqual(
            star_facts.read_iau_codes(written(f"<table>{table}</table>")),
            [
                (80763, "α Sco"),
                (80763, "HR 6134"),
                (93506, "κ¹ Tau"),
                (2, "ν² Dra"),
                (3, "ε Her"),
                (4, "27 Tau"),
                (8, "\u03bc Cep"),
                (6, "2 UMi"),
            ],
        )

    def test_written_codes_read_back_in_order(self) -> None:
        codes = [(27989, "HD 39801"), (27989, "* alf Ori"), (32349, "HR 2491")]
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "codes.csv"
            star_facts.write_codes(path, codes)
            self.assertEqual(star_facts.read_codes(path), codes)

    def test_numbers_keep_the_first_code_and_the_right_constellation(self) -> None:
        codes = [
            (27989, "58 Ori"),
            (27989, "HR 2061"),
            (27989, "SAO 113271"),
            (27989, "α Ori"),
            *((5, code) for code in ("HR Car", "HR 4796A", "184 Carinae", "α Cen A", "β Xyz")),
            *((7, code) for code in ("α Cen", "α¹ Cen", "β Cen", "2 Cen", "22 Cen")),
            *((5, code) for code in ("π³ Ori", "HR 7", "HR 9", "η Sgr", "β Ori")),
        ]
        self.assertEqual(
            star_facts.star_numbers(codes, {27989: "Ori", 5: "Sgr", 7: "Cen"}),
            {
                27989: {"Flamsteed": "58 Ori", "HR": "2061", "SAO": "113271", "Bayer": "α Ori"},
                5: {"Bayer": "η Sgr", "HR": "7"},
                7: {"Bayer": "α¹ Cen", "Flamsteed": "2 Cen"},
            },
        )


class SpectralTypeTest(unittest.TestCase):
    def test_types_that_contradict_the_colour_are_left_out(self) -> None:
        for spectral_type, b_v_mag, light_years in (
            ("M1: comp", 0.80, 42.9),
            ("F7V", 1.06, 123.6),
            ("A0", 0.97, 203.0),
            ("A3m", 1.38, 845.0),
            ("DAn", 0.1, 300.0),
        ):
            with self.subTest(spectral_type):
                self.assertEqual(star_facts.plausible_type(spectral_type, b_v_mag, light_years), "")

    def test_dust_and_missing_colours_leave_a_type_alone(self) -> None:
        for spectral_type, b_v_mag, light_years in (
            ("M2Ib", 1.5, 498.0),
            ("A5II", 0.84, 880.0),
            ("B1Ib", 0.9, 3000.0),
            ("B1Ib", 0.9, 0.0),
            ("G2V", None, 4.4),
            ("C7", 3.0, 900.0),
            ("", 0.5, 10.0),
        ):
            with self.subTest(spectral_type):
                self.assertEqual(
                    star_facts.plausible_type(spectral_type, b_v_mag, light_years), spectral_type
                )


class JoinTest(unittest.TestCase):
    def test_facts_follow_the_order_of_the_stars(self) -> None:
        star = StarRecord(9, 0.0, 0.0, None, None, 0.45, 1.5, hip=27989)
        facts = star_facts.join(
            [dataclasses.replace(star, source_id=5, hip=None), star],
            {5: (100.0, 1.0)},
            {5},
            {27989: HipparcosFacts(39801, "M2Ib", (6.55, 0.83))},
            {27989: {"Flamsteed": "58 Ori", "HR": "2061", "SAO": "113271", "Bayer": "α Ori"}},
        )
        self.assertEqual(facts[0], StarFacts(distance_ly=32.61563777, exact=True))
        self.assertEqual((facts[1].hd, facts[1].hr, facts[1].sao), (39801, 2061, 113271))
        self.assertEqual(facts[1].names, ("α Ori", "58 Ori"))
        self.assertAlmostEqual(facts[1].distance_ly, 497.95, 2)
        self.assertFalse(facts[1].exact)

    def test_a_poor_gaia_fit_is_a_last_resort_and_never_exact(self) -> None:
        star = StarRecord(5, 0.0, 0.0, None, None, 2.9, None, hip=63125)
        gaia = {5: (32.7, 0.1)}

        def join(own: tuple[float, float] | None) -> StarFacts:
            return star_facts.join([star], gaia, set(), {63125: HipparcosFacts(1, "", own)}, {})[0]

        self.assertAlmostEqual(join((28.41, 0.9)).distance_ly, 114.8, 1)
        for unusable in (None, (1.0, 0.9)):
            self.assertAlmostEqual(join(unusable).distance_ly, 99.7, 1)
            self.assertFalse(join(unusable).exact)


if __name__ == "__main__":
    unittest.main()
