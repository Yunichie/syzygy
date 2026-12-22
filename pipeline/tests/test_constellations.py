import unittest
from collections import Counter

import numpy as np

from syzygy_pipeline import pack
from syzygy_pipeline.constellations import (
    BoundaryRow,
    read_boundaries,
    read_constellations,
)
from tools.constellation_charts import holder, unit_vectors


def constellation_at(rows: list[BoundaryRow], ra_s: int, dec_arcmin: float) -> str:
    return next(
        row.abbreviation
        for row in rows
        if row.ra_from_s <= ra_s < row.ra_to_s and row.dec_arcmin <= dec_arcmin
    )


class ReferenceTest(unittest.TestCase):
    def test_rows_cover_the_sky(self) -> None:
        rows = read_boundaries()
        self.assertEqual(rows, sorted(rows, key=lambda row: (-row.dec_arcmin, row.ra_from_s)))
        found = Counter(
            constellation_at(rows, hour * 3600 + 1800, 60 * dec_deg)
            for hour in range(24)
            for dec_deg in range(90, -91, -1)
        )
        everywhere = found.keys() | {
            constellation_at(rows, ra_s, 30 * step + 15)
            for ra_s in range(450, 86400, 900)
            for step in range(-180, 180)
        }
        self.assertEqual(len(everywhere), 88)

    def test_names_keep_their_accents(self) -> None:
        constellations = read_constellations()
        names = [name for _, name, _, _ in constellations]
        self.assertEqual((len(names), len(set(names))), (88, 88))
        self.assertIn("Boötes", names)
        self.assertLessEqual(max(len(name.encode()) for name in names), 24)
        abbreviations = [abbreviation for abbreviation, *_ in constellations]
        self.assertEqual(abbreviations, sorted(abbreviations))
        self.assertEqual(abbreviations, sorted({row.abbreviation for row in read_boundaries()}))

    def test_labels_sit_in_their_constellation(self) -> None:
        rows = read_boundaries()
        outside = [
            name
            for abbreviation, name, ra_deg, dec_deg in read_constellations()
            if holder(rows, unit_vectors(np.array([ra_deg]), np.array([dec_deg]))[0])
            != abbreviation
        ]
        self.assertEqual(outside, [])

    def test_labels_sit_near_their_figure(self) -> None:
        labels = {name: (ra, dec) for _, name, ra, dec in read_constellations()}
        for name, ra_deg, dec_deg in (
            ("Orion", 83, 3),
            ("Serpens", 236, 9),
            ("Mensa", 84, -77),
            ("Ursa Major", 165, 53),
            ("Pisces", 8, 11),
        ):
            with self.subTest(name):
                self.assertLess(abs((labels[name][0] - ra_deg + 180) % 360 - 180), 8)
                self.assertLess(abs(labels[name][1] - dec_deg), 5)


class EncodeTest(unittest.TestCase):
    def test_encodes_names_and_rows(self) -> None:
        data = pack.encode_constellations([("Boo", "Boötes", 90.0, -45.0)])
        self.assertEqual(len(data), 36)
        self.assertEqual(data[:28], b"Boo\0" + "Boötes".encode() + bytes(17))
        self.assertEqual(data[28:], (2**30).to_bytes(4, "little") + b"\0\0\0\xe0")
        rows = pack.encode_boundaries([BoundaryRow(1, 86400, -2, "Ori")], ["Boo", "Ori"])
        self.assertEqual(rows, bytes([1, 0, 0, 0, 0x80, 0x51, 1, 0, 0xFE, 0xFF, 1, 0]))

    def test_refuses_what_does_not_fit(self) -> None:
        with self.assertRaises(ValueError):
            pack.encode_constellations([("Boo", "ö" * 12 + "x", 0.0, 0.0)])
        with self.assertRaises(ValueError):
            pack.encode_constellations([("Ori", "Orion", 0.0, 0.0), ("Boo", "Boötes", 0.0, 0.0)])


if __name__ == "__main__":
    unittest.main()
