import csv
from dataclasses import dataclass
from pathlib import Path

from syzygy_pipeline.constellations import REFERENCE

MAX_NAME_CHARACTERS = 24


@dataclass(frozen=True)
class MeteorShower:
    name: str
    peak_solar_longitude_deg: float
    radiant_ra_deg: float
    radiant_dec_deg: float
    zenithal_hourly_rate: float
    source: str


def _is_valid(shower: MeteorShower) -> bool:
    return (
        1 <= len(shower.name) <= MAX_NAME_CHARACTERS
        and shower.name.isascii()
        and shower.name.isprintable()
        and 0 <= shower.peak_solar_longitude_deg < 360
        and 0 <= shower.radiant_ra_deg < 360
        and -90 <= shower.radiant_dec_deg <= 90
        and 10 <= shower.zenithal_hourly_rate <= 1000
        and bool(shower.source.strip())
    )


def read_showers(path: Path = REFERENCE / "meteor-showers.csv") -> list[MeteorShower]:
    with path.open(newline="", encoding="utf-8") as file:
        showers = [
            MeteorShower(
                row["name"],
                float(row["peak_solar_longitude_deg"]),
                float(row["radiant_ra_deg"]),
                float(row["radiant_dec_deg"]),
                float(row["zenithal_hourly_rate"]),
                row["source"],
            )
            for row in csv.DictReader(file)
        ]
    for shower in showers:
        if not _is_valid(shower):
            raise SystemExit(f"invalid meteor shower {shower}")
    if len({shower.name for shower in showers}) != len(showers):
        raise SystemExit("two meteor showers share a name")
    if showers != sorted(showers, key=lambda shower: shower.peak_solar_longitude_deg):
        raise SystemExit("meteor showers are not in order of solar longitude")
    return showers
