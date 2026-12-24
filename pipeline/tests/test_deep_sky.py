import dataclasses
import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline.deep_sky import DeepSkyObject, designation, read_objects, validate

COLUMNS = "Name;Type;RA;Dec;Const;MajAx;MinAx;PosAng;B-Mag;V-Mag;M;NGC;IC;Common names"
GALAXY = "NGC9002;G;12:40:30;+12:15:00;Vir;120.5;40.25;35;4.5;3.75;202;;;Test Galaxy"


def read(*rows: str) -> tuple[list[DeepSkyObject], list[str]]:
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "rows.csv"
        path.write_text("\n".join([COLUMNS, *rows]), encoding="utf-8")
        return read_objects([path])


def row(name: str, kind: str = "G", dec: str = "+12:00:00", rest: str = ";;;;;;;;") -> str:
    return f"{name};{kind};12:40:00;{dec};Vir;{rest}"


class ReadObjectsTest(unittest.TestCase):
    def test_every_field_is_read(self) -> None:
        [found], left_over = read(GALAXY)
        self.assertAlmostEqual(found.ra_deg, 190.125)
        self.assertAlmostEqual(found.dec_deg, 12.25)
        self.assertEqual(
            dataclasses.replace(found, ra_deg=0, dec_deg=0),
            DeepSkyObject(
                ra_deg=0,
                dec_deg=0,
                kind=1,
                major_arcmin=120.5,
                minor_arcmin=40.25,
                position_angle_deg=35,
                mag=3.75,
                band=1,
                display_mag=3.75,
                designations=("M 202", "NGC 9002"),
                names=("Test Galaxy",),
                constellation="Vir",
            ),
        )
        self.assertEqual(left_over, [])

    def test_display_magnitudes(self) -> None:
        for kind, rest, expected in (
            ("G", ";;;4.5;3.75;;;;", (3.75, 1, 3.75)),
            ("G", ";;;12.76;;;;;", (12.76, 2, 12.0)),
            ("Neb", ";;;5.0;;;;;", (5.0, 2, 5.0)),
            ("OCl", ";;;;;;;;Hyades", (None, 0, 8.0)),
            ("OCl", ";;;;;007;;;", (None, 0, 8.0)),
            ("OCl", ";;;;;;;;", (None, 0, 12.0)),
        ):
            with self.subTest(rest):
                [found], _ = read(row("NGC0001", kind, rest=rest))
                self.assertEqual((found.mag, found.band, round(found.display_mag, 9)), expected)

    def test_designations_are_readable(self) -> None:
        for name, expected in (
            ("NGC0224", "NGC 224"),
            ("NGC0055A", "NGC 55A"),
            ("IC0080 NED01", "IC 80 NED01"),
            ("ESO056-115", "ESO 56-115"),
            ("C014", "Caldwell 14"),
            ("H05", "Harvard 5"),
            ("Cl399", "Collinder 399"),
            ("Mel022", "Mel 22"),
        ):
            with self.subTest(name):
                self.assertEqual(designation(name), expected)

    def test_second_names_join_their_object(self) -> None:
        found, left_over = read(
            row("NGC5457", rest=";;;;7.9;101;;;"),
            row("NGC0281", "Neb", rest=";;;;8.0;;;;"),
            row("M102", "Dup", rest=";;;;;101;;;"),
            row("IC0011", "Dup", rest=";;;;;;0281;;"),
            row("IC0973", "Dup", rest=";;;;;;5467;;"),
        )
        self.assertEqual(
            [each.designations for each in found],
            [("M 101", "NGC 5457", "M 102"), ("NGC 281", "IC 11")],
        )
        self.assertEqual(left_over, ["IC 973"])

    def test_minus_zero_degrees_is_south(self) -> None:
        [found], _ = read(row("NGC0001", dec="-00:30:00"))
        self.assertEqual(found.dec_deg, -0.5)

    def test_what_is_left_out(self) -> None:
        kinds = ("*", "**", "Other", "NonEx", "Nova")
        found, _ = read(
            *(row(f"NGC000{index}", kind) for index, kind in enumerate(kinds, 1)),
            row("M040", "**", rest=";;;;8.4;040;;;"),
        )
        self.assertEqual([(each.kind, each.designations) for each in found], [(10, ("M 40",))])

    def test_an_unknown_type_stops_the_build(self) -> None:
        with self.assertRaisesRegex(ValueError, "NGC0001"):
            read(row("NGC0001", "Quasar"))

    def test_shapes_and_names_are_tidied(self) -> None:
        [found], _ = read(row("IC2118", "RfN", rest="180.00;;180;;;;;;the Witch Head Nebula, Rim"))
        self.assertEqual(
            (found.major_arcmin, found.minor_arcmin, found.position_angle_deg, found.names),
            (180.0, None, 0, ("Witch Head Nebula", "Rim")),
        )

    def test_brightest_first_then_by_name(self) -> None:
        found, _ = read(
            row("NGC0003", rest=";;;;9.0;;;;"),
            row("NGC0002", rest=";;;;9.0;;;;"),
            row("NGC0004", rest=";;;;1.0;;;;"),
        )
        self.assertEqual([each.designations[0] for each in found], ["NGC 4", "NGC 2", "NGC 3"])


class ValidateTest(unittest.TestCase):
    def setUp(self) -> None:
        [galaxy], _ = read(GALAXY)
        self.objects = [
            dataclasses.replace(
                galaxy, designations=(f"M {number}" if number <= 110 else f"NGC {number}",)
            )
            for number in range(1, 12_101)
        ]

    def test_a_complete_catalogue_passes(self) -> None:
        validate(self.objects, ["IC 973"] * 5)

    def test_each_broken_condition_exits(self) -> None:
        first, *rest = self.objects
        for objects, left_over in (
            (self.objects[:11_999], []),
            (self.objects, ["IC 973"] * 6),
            ([dataclasses.replace(first, designations=("NGC 1",)), *rest], []),
            ([dataclasses.replace(first, designations=("M 1", "M 2")), *rest], []),
            ([dataclasses.replace(first, constellation="Ori"), *rest], []),
            ([dataclasses.replace(first, dec_deg=-41.0), *rest], []),
        ):
            with self.subTest(objects[0]), self.assertRaises(SystemExit):
                validate(objects, left_over)


if __name__ == "__main__":
    unittest.main()
