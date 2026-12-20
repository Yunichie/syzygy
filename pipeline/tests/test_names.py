import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline.names import (
    is_name,
    read_iau_names,
    read_names,
    read_star_names,
    validate,
    write_star_names,
)
from syzygy_pipeline.pack import StarRecord

ENTITY = "http://www.wikidata.org/entity/"


def star(hip: int, ra_deg: float = 0.0, dec_deg: float = 0.0, v_mag: float = 8.0) -> StarRecord:
    return StarRecord(hip, ra_deg, dec_deg, None, None, None, v_mag, None, hip=hip)


SIRIUS = star(32349, 101.287155333, -16.716115861, -1.46)
OTHERS = [star(hip) for hip in range(1, 201)]


class IsNameTest(unittest.TestCase):
    def test_is_name(self) -> None:
        for label in ("Sirius", "Alpha Centauri", "Barnard’s Star", "61 Cygni", "R Doradus"):
            with self.subTest(label):
                self.assertTrue(is_name(label))
        for label in (
            "HD 12345",
            "Theta1 Orionis C",
            "",
            "Bad\u0007Name",
            "x" * 65,
            "Gliese 581",
            "V* AF Pyx",
            "mu. CrA",
            "NY Vel",
            "eps Equ C",
            "163 Car",
        ):
            with self.subTest(label):
                self.assertFalse(is_name(label))


class ReadNamesTest(unittest.TestCase):
    def test_read_names_picks_one_per_hip(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "names.csv"
            path.write_text(
                "hip,item,label,lang\n"
                f"32349,{ENTITY}Q3409,Sirius,en\n"
                f"32349,{ENTITY}Q1000000,Sirius A,en\n"
                f"71683,{ENTITY}Q12176,Alpha Centauri,en\n"
                f"71683,{ENTITY}Q5,HIP 71683,en\n"
                f"x,{ENTITY}Q1,Bad,en\n"
                f"37826,{ENTITY}Q13028,Pollux,mul\n"
                f"21421,{ENTITY}Q12170,Alpha Tauri,mul\n"
                f"21421,{ENTITY}Q12170,Aldebaran,en\n"
                f"24436,{ENTITY}Q12126,Rigel,en\n"
                f"24436,{ENTITY}Q12126,Beta Orionis,mul\n"
            )
            self.assertEqual(
                read_names(path),
                (
                    {
                        32349: "Sirius",
                        71683: "Alpha Centauri",
                        37826: "Pollux",
                        21421: "Aldebaran",
                        24436: "Rigel",
                    },
                    2,
                ),
            )


class StarNamesFileTest(unittest.TestCase):
    def test_star_names_round_trip(self) -> None:
        names = {87937: "Barnard’s Star", 32349: "Sirius", 1: "A, B"}
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "star-names.csv"
            write_star_names(path, names)
            self.assertEqual(
                path.read_text(encoding="utf-8"),
                'hip,name\n1,"A, B"\n32349,Sirius\n87937,Barnard’s Star\n',
            )
            self.assertEqual(read_star_names(path), names)


IAU_PAGE = """<html><body>
<table id="table_1">
<thead><tr><th>proper names</th><th>HIP</th><th>Date of Adoption</th></tr></thead>
<tbody>
<tr><td>Pulcherrima</td><td>72105</td><td>2026/04/15</td></tr>
<tr><td>Barnard&#039;s Star</td><td>87937</td><td>2017/02/01</td></tr>
<tr><td>Mpingo</td><td></td><td>2019/12/17</td></tr>
<tr><td>Izar</td><td>72105</td><td>2016/08/21</td></tr>
<tr><td><b>Sirius</b></td><td>32349</td><td>2016/06/30</td></tr>
</tbody>
<tfoot><tr><th>proper names</th><th>HIP</th><th>Date of Adoption</th></tr></tfoot></table>
<table id="wp-calendar"><tr><td>1</td><td>2</td><td>3</td></tr></table>
</body></html>
"""


class ReadIauNamesTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.path = Path(self.directory.name) / "iau.html"
        self.path.write_text(IAU_PAGE)

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_read_iau_names_keeps_the_first_adopted_name_per_hip(self) -> None:
        self.assertEqual(
            read_iau_names(self.path), {32349: "Sirius", 72105: "Izar", 87937: "Barnard's Star"}
        )


class ValidateTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.reference = Path(self.directory.name) / "bright.csv"
        self.reference.write_text(
            "name,wikidata,ra_deg,dec_deg,v_mag\nSirius,Q3409,101.287155333,-16.716115861,-1.46\n"
        )
        self.core = [SIRIUS, *OTHERS]

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_validate_names(self) -> None:
        others = {hip: "Star" for hip in range(1, 199)}
        with self.assertRaises(SystemExit):
            validate(self.core, {**others, 32349: "Sirius"}, self.reference)
        with self.assertRaises(SystemExit):
            validate(self.core, {**others, 199: "Star", 200: "Star"}, self.reference)
        self.assertEqual(
            validate(self.core, {**others, 199: "Star", 32349: "Sirius A"}, self.reference),
            ["Sirius → Sirius A"],
        )
