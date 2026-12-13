import io
import tarfile
import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline import zones

ZONE_TAB = "IN\t+2232+08822\tAsia/Kolkata\n"
BACKWARD = (
    "# links\n"
    "Link\tAsia/Kolkata\t\tAsia/Calcutta\n"
    "Link Asia/Calcutta Old/Name  # comment\n"
    "Link Nowhere/Zone Other/Name\n"
)
LINKED = [
    ("Asia/Calcutta", 81120, 318120),
    ("Asia/Kolkata", 81120, 318120),
    ("Old/Name", 81120, 318120),
]
REQUIRED = [
    ("America/New_York", 146571, -266423),
    ("America/Sao_Paulo", -84720, -167820),
    ("Asia/Calcutta", 81120, 318120),
    ("Asia/Kolkata", 81120, 318120),
    ("Australia/Sydney", -121920, 544380),
    ("Europe/London", 185430, -451),
]


def padded(rows: list[tuple[str, int, int]]) -> list[tuple[str, int, int]]:
    return rows + [(f"Zone/{index:03}", 0, 0) for index in range(400 - len(rows))]


class ZonesTest(unittest.TestCase):
    def test_parse_coordinates(self) -> None:
        self.assertEqual(zones.parse_coordinates("+513030-0000731"), (185430, -451))
        self.assertEqual(zones.parse_coordinates("-3352+15113"), (-121920, 544380))
        for text in ("+51-000", "513030-0000731"):
            with self.subTest(text), self.assertRaises(ValueError):
                zones.parse_coordinates(text)

    def test_read_zone_tab_skips_comments(self) -> None:
        text = (
            "# country\tcoordinates\tTZ\tcomments\n"
            "GB\t+513030-0000731\tEurope/London\n"
            "AU\t-3352+15113\tAustralia/Sydney\tNew South Wales (most areas)\n"
        )
        self.assertEqual(
            zones.read_zone_tab(text),
            {"Europe/London": (185430, -451), "Australia/Sydney": (-121920, 544380)},
        )

    def test_links_follow_chains_to_a_listed_zone(self) -> None:
        self.assertEqual(zones.zone_table(ZONE_TAB, BACKWARD), LINKED)

    def test_read_tzdata_reads_the_tarball(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            tarball = Path(directory) / "tzdata.tar.gz"
            with tarfile.open(tarball, "w:gz") as archive:
                for name, text in (("zone.tab", ZONE_TAB), ("backward", BACKWARD)):
                    data = text.encode()
                    info = tarfile.TarInfo(name)
                    info.size = len(data)
                    archive.addfile(info, io.BytesIO(data))
            self.assertEqual(zones.read_tzdata(tarball), LINKED)

    def test_validate_rejects_missing_or_moved_zones(self) -> None:
        without_london = [row for row in REQUIRED if row[0] != "Europe/London"]
        moved_london = [*without_london, ("Europe/London", 52 * 3600, -451)]
        for rows in (padded(without_london), padded(moved_london)):
            with self.subTest(len(rows)), self.assertRaises(SystemExit):
                zones.validate(rows)
        zones.validate(padded(REQUIRED))


if __name__ == "__main__":
    unittest.main()
