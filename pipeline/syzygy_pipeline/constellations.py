import csv
import math
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np

REFERENCE = Path(__file__).parent.parent / "reference"
B1875_JD = 2405889.25855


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


def unit_vectors(ra_deg: np.ndarray, dec_deg: np.ndarray) -> np.ndarray:
    ra, dec = np.radians(ra_deg), np.radians(dec_deg)
    return np.stack([np.cos(dec) * np.cos(ra), np.cos(dec) * np.sin(ra), np.sin(dec)], -1)


def b1875_rotation() -> np.ndarray:
    centuries = (B1875_JD - 2451545.0) / 36525
    zeta, z, theta = (
        math.radians((a + (b + c * centuries) * centuries) * centuries / 3600)
        for a, b, c in (
            (2306.2181, 0.30188, 0.017998),
            (2306.2181, 1.09468, 0.018203),
            (2004.3109, -0.42665, -0.041833),
        )
    )

    def about_z(angle: float) -> np.ndarray:
        c, s = math.cos(angle), math.sin(angle)
        return np.array([[c, s, 0], [-s, c, 0], [0, 0, 1]])

    c, s = math.cos(theta), math.sin(theta)
    return about_z(-z) @ np.array([[c, 0, -s], [0, 1, 0], [s, 0, c]]) @ about_z(-zeta)


def holder(rows: Sequence[BoundaryRow], direction: np.ndarray) -> str:
    x, y, z = b1875_rotation() @ direction
    ra_s = math.degrees(math.atan2(y, x)) % 360 * 240
    dec_arcmin = math.degrees(math.atan2(z, math.hypot(x, y))) * 60
    return next(
        row.abbreviation
        for row in rows
        if row.ra_from_s <= ra_s < row.ra_to_s and row.dec_arcmin <= dec_arcmin
    )
