import argparse
from collections import defaultdict
from collections.abc import Sequence
from datetime import timedelta
from pathlib import Path

import numpy as np
from sgp4.api import WGS72, Satrec

from syzygy_pipeline.pack import ELEMENT_UNITS, SATELLITE_EPOCH, SATELLITES
from syzygy_pipeline.satellites import Kind
from tests.test_pack import sections, table_rows

Row = tuple[int, ...]
AGES_DAYS = (1, 3, 5, 7, 10)
DAY_MINUTES = 1_440
SGP4_EPOCH_DAYS = 18_263
EARTH_KM = 6_378.137
SEEN_AT_RAD = np.pi / 4


def read(path: Path) -> dict[int, Row]:
    data = path.read_bytes()
    offset, length = next(
        (offset, length) for kind, _, offset, length in sections(data) if kind == SATELLITES
    )
    return {row[0]: row for row in table_rows(data[offset : offset + length])}


def epoch_minutes(row: Row) -> float:
    return row[1] + row[2] / 6e7


def orbit(row: Row) -> Satrec:
    turns_per_day, eccentricity, *angles_deg = (
        value / float(unit) for value, unit in zip(row[3:9], ELEMENT_UNITS, strict=True)
    )
    inclination, node, perigee, mean_anomaly = np.radians(angles_deg)
    satellite = Satrec()
    satellite.sgp4init(
        *(WGS72, "i", 0, SGP4_EPOCH_DAYS + epoch_minutes(row) / DAY_MINUTES),
        *(row[9] / 10 ** row[10], 0, 0, eccentricity, perigee, inclination, mean_anomaly),
        *(turns_per_day * 2 * np.pi / DAY_MINUTES, node),
    )
    return satellite


def apart(
    old: Satrec, new: Satrec, old_minutes: float, new_minutes: float
) -> tuple[float, float] | None:
    old_error, old_km, _ = old.sgp4_tsince(old_minutes)
    new_error, new_km, km_per_s = new.sgp4_tsince(new_minutes)
    if old_error or new_error:
        return None
    apart_km, km_per_s = np.subtract(old_km, new_km), np.array(km_per_s)
    seconds = abs(apart_km @ km_per_s) / (km_per_s @ km_per_s)
    down_km = EARTH_KM * np.sin(SEEN_AT_RAD)
    away_km = np.sqrt(down_km**2 + np.dot(new_km, new_km) - EARTH_KM**2) - down_km
    return float(seconds), float(np.degrees(np.linalg.norm(apart_km) / away_km))


def group(row: Row) -> str:
    if row[-1] // 2 == Kind.STATION:
        return "stations"
    turns_per_day = row[3] / float(ELEMENT_UNITS[0])
    height_km = (398_600.4418 * (86_400 / turns_per_day / 2 / np.pi) ** 2) ** (1 / 3) - EARTH_KM
    if height_km < 450:
        return "below 450 km"
    return "450 to 700 km" if height_km < 700 else "higher"


def summary(
    files: Sequence[dict[int, Row]], newest: dict[int, Row]
) -> tuple[list[tuple], int, int]:
    errors, seen, missing, refused = defaultdict(list), set(), 0, 0
    for rows in files:
        for number, row in rows.items():
            if row[:3] in seen:
                continue
            seen.add(row[:3])
            if number not in newest:
                missing += 1
                continue
            minutes = epoch_minutes(newest[number]) - epoch_minutes(row)
            age = next((age for age in AGES_DAYS if abs(minutes / DAY_MINUTES - age) < 0.5), None)
            if age is None:
                continue
            if error := apart(orbit(row), orbit(newest[number]), minutes, 0):
                errors[group(newest[number]), age].append(error)
            else:
                refused += 1
    lines = [
        (*key, len(each), *np.percentile(each, 50, axis=0), *np.percentile(each, 95, axis=0))
        for key, each in sorted(errors.items())
    ]
    return lines, missing, refused


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="satellite_age")
    parser.add_argument("folder", type=Path, help="daily satellite packs, at any depth")
    folder = parser.parse_args(argv).folder
    files = [read(path) for path in sorted(folder.rglob("*.syzp"))]
    files.sort(key=lambda rows: max(map(epoch_minutes, rows.values())))
    for rows in files:
        newest = SATELLITE_EPOCH + timedelta(minutes=max(map(epoch_minutes, rows.values())))
        print(f"{newest:%Y-%m-%d %H:%M} UTC, {len(rows)} satellites")
    lines, missing, refused = summary(files[:-1], files[-1])
    print(f"left out: {missing} orbits not in the newest file, {refused} refused by SGP4")
    print(f"{'':14} days  count  median s   deg     95% s   deg")
    for name, age, count, median_s, median_deg, most_s, most_deg in lines:
        errors = f"{median_s:8.1f} {median_deg:5.2f} {most_s:9.1f} {most_deg:5.2f}"
        print(f"{name:14} {age:4} {count:6} {errors}")


if __name__ == "__main__":
    main()
