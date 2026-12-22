import csv
from dataclasses import dataclass
from pathlib import Path

REFERENCE = Path(__file__).parent.parent / "reference"


@dataclass(frozen=True)
class BoundaryRow:
    ra_from_s: int
    ra_to_s: int
    dec_arcmin: int
    abbreviation: str


def read_boundaries(path: Path = REFERENCE / "constellation-boundaries.csv") -> list[BoundaryRow]:
    with path.open(newline="") as file:
        return [
            BoundaryRow(
                int(row["ra_from_s"]),
                int(row["ra_to_s"]),
                int(row["dec_arcmin"]),
                row["abbreviation"],
            )
            for row in csv.DictReader(file)
        ]


def read_constellations(
    path: Path = REFERENCE / "constellations.csv",
) -> list[tuple[str, str, float, float]]:
    with path.open(newline="", encoding="utf-8") as file:
        return [
            (
                row["abbreviation"],
                row["name"],
                float(row["label_ra_deg"]),
                float(row["label_dec_deg"]),
            )
            for row in csv.DictReader(file)
        ]
