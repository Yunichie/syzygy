import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline.showers import MeteorShower, read_showers

HEADER = (
    "name,peak_solar_longitude_deg,radiant_ra_deg,radiant_dec_deg,zenithal_hourly_rate,source\n"
)
LYRIDS = "Lyrids,32,272.0,33.4,12.8,A paper\n"
PERSEIDS = "Perseids,140,48.2,58.1,84,A paper\n"


def read(rows: str) -> list[MeteorShower]:
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "showers.csv"
        path.write_text(HEADER + rows, encoding="utf-8")
        return read_showers(path)


class ShowersTest(unittest.TestCase):
    def test_table_keeps_the_published_values(self) -> None:
        published = {
            "Lyrids": (32.40, 272.0, 33.4, 12.8),
            "Eta Aquariids": (46.50, 338.1, -0.8, 36.7),
            "Southern Delta Aquariids": (128.0, 341.3, -15.7, 11.4),
            "Perseids": (140.19, 48.2, 58.1, 84.0),
            "Orionids": (208.60, 95.9, 15.7, 25.0),
            "Leonids": (235.10, 153.8, 21.8, 23.0),
            "Geminids": (262.10, 113.5, 32.3, 88.0),
            "Ursids": (271.00, 219.9, 75.4, 11.8),
            "Quadrantids": (283.32, 230.2, 49.5, 133.0),
        }
        showers = read_showers()
        self.assertEqual([shower.name for shower in showers], list(published))
        for shower in showers:
            values = (
                shower.peak_solar_longitude_deg,
                shower.radiant_ra_deg,
                shower.radiant_dec_deg,
                shower.zenithal_hourly_rate,
            )
            for value, expected in zip(values, published[shower.name], strict=True):
                with self.subTest(shower.name, expected=expected):
                    self.assertAlmostEqual(value, expected, delta=0.001)

    def test_row_keeps_its_values(self) -> None:
        self.assertEqual(
            read(LYRIDS + PERSEIDS),
            [
                MeteorShower("Lyrids", 32.0, 272.0, 33.4, 12.8, "A paper"),
                MeteorShower("Perseids", 140.0, 48.2, 58.1, 84.0, "A paper"),
            ],
        )

    def test_bad_rows_are_refused(self) -> None:
        for problem, rows in {
            "longitude": "Lyrids,360,272.0,33.4,12.8,A paper\n",
            "right ascension": "Lyrids,32,-1,33.4,12.8,A paper\n",
            "declination": "Lyrids,32,272.0,90.1,12.8,A paper\n",
            "weak shower": "Lyrids,32,272.0,33.4,9.9,A paper\n",
            "not a number": "Lyrids,32,272.0,33.4,nan,A paper\n",
            "no source": "Lyrids,32,272.0,33.4,12.8,\n",
            "blank source": "Lyrids,32,272.0,33.4,12.8, \n",
            "no name": ",32,272.0,33.4,12.8,A paper\n",
            "long name": f"{'L' * 25},32,272.0,33.4,12.8,A paper\n",
            "accented name": "Boötids,32,272.0,33.4,12.8,A paper\n",
            "repeated name": LYRIDS + LYRIDS,
            "out of order": PERSEIDS + LYRIDS,
        }.items():
            with self.subTest(problem), self.assertRaises(SystemExit):
                read(rows)

    def test_text_in_a_number_column_is_refused(self) -> None:
        with self.assertRaises(ValueError):
            read("Lyrids,32,272.0,33.4,many,A paper\n")
