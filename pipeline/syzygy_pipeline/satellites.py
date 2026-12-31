import csv
import io
import math
import statistics
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from datetime import datetime, timedelta
from decimal import Decimal
from enum import IntEnum
from pathlib import Path

ELEMENTS = (
    *("MEAN_MOTION", "ECCENTRICITY", "INCLINATION"),
    *("RA_OF_ASC_NODE", "ARG_OF_PERICENTER", "MEAN_ANOMALY"),
)
STATIONS = (25544, 48274)
MIN_COUNT, MIN_BRIGHT_COUNT = 10_000, 100
MAX_AGE = timedelta(days=3)
SAME_INCLINATION_DEG, SAME_TURNS_PER_DAY, SAME_PLACE_DEG = 0.01, 0.01, 10
SUN_MAG = -26.74
STANDARD_DISTANCE_M = 1e6
HALF_LIT_SPHERE = 2 / (3 * math.pi**2)


class Kind(IntEnum):
    STATION = 1
    ROCKET = 2
    OTHER = 3


REFLECTED = {Kind.STATION: 0.20, Kind.ROCKET: 0.27, Kind.OTHER: 0.20}


@dataclass(frozen=True)
class Satellite:
    number: int
    name: str
    launch_year: int
    launch_number: int
    kind: Kind
    is_bright: bool
    standard_mag: float
    epoch: datetime
    elements: tuple[Decimal, ...]
    drag: Decimal


def _read_orbits(data: bytes) -> dict[int, dict[str, str]]:
    rows = csv.DictReader(io.StringIO(data.decode()))
    if "NORAD_CAT_ID" not in (rows.fieldnames or ()):
        raise SystemExit(f"no orbits in the answer: {data[:200]!r}")
    return {int(row["NORAD_CAT_ID"]): row for row in rows}


def _read_objects(data: bytes) -> dict[int, dict[str, str]]:
    header, _, *lines = data.decode().splitlines()
    columns = header.split("\t")
    rows = (
        dict(zip(columns, map(str.strip, line.split("\t")), strict=True)) for line in lines if line
    )
    return {int(row["Satcat"]): row for row in rows if row["Satcat"].isdigit()}


def _shares_orbit(row: Mapping[str, str], station: Mapping[str, str]) -> bool:
    motion, _, inclination, *angles = (float(row[name]) for name in ELEMENTS)
    station_motion, _, station_inclination, *station_angles = (
        float(station[name]) for name in ELEMENTS
    )
    since = datetime.fromisoformat(station["EPOCH"]) - datetime.fromisoformat(row["EPOCH"])
    moved_deg = motion * 360 * (since / timedelta(days=1))
    apart_deg = math.remainder(sum(angles) + moved_deg - sum(station_angles), 360)
    return (
        abs(inclination - station_inclination) < SAME_INCLINATION_DEG
        and abs(motion - station_motion) < SAME_TURNS_PER_DAY
        and abs(apart_deg) < SAME_PLACE_DEG
    )


def _kind(number: int, name: str, object_type: str) -> Kind:
    if number in STATIONS:
        return Kind.STATION
    return Kind.ROCKET if "R/B" in name or object_type.startswith("R") else Kind.OTHER


def _is_match(row: Mapping[str, str], number: int, name: str, bus: str) -> bool:
    match row["field"]:
        case "number":
            return row["match"] == str(number)
        case "bus":
            return row["match"] == bus
        case _:
            return name.startswith(row["match"])


def _size_mag(kind: Kind, length_m: str, diameter_m: str) -> float | None:
    try:
        area_m2 = float(length_m) * float(diameter_m)
    except ValueError:
        return None
    if area_m2 <= 0:
        return None
    light = REFLECTED[kind] * area_m2 * HALF_LIT_SPHERE / STANDARD_DISTANCE_M**2
    return SUN_MAG - 2.5 * math.log10(light)


def choose(active: bytes, visual: bytes, satcat: bytes, magnitudes: Path) -> list[Satellite]:
    orbits, bright = _read_orbits(active), _read_orbits(visual)
    for number, row in bright.items():
        if number not in orbits or row["EPOCH"] > orbits[number]["EPOCH"]:
            orbits[number] = row
    stations = [orbits[number] for number in STATIONS if number in orbits]
    orbits = {
        number: row
        for number, row in sorted(orbits.items())
        if number in STATIONS or not any(_shares_orbit(row, station) for station in stations)
    }
    objects = _read_objects(satcat)
    with magnitudes.open(newline="") as file:
        table = list(csv.DictReader(file))

    kinds: dict[int, Kind] = {}
    measured: dict[int, float | None] = {}
    sized: dict[int, float | None] = {}
    for number, row in orbits.items():
        known = objects.get(number, {"Type": "", "Bus": "", "Length": "", "Diameter": ""})
        name = row["OBJECT_NAME"]
        kinds[number] = _kind(number, name, known["Type"])
        matches = (row for row in table if _is_match(row, number, name, known["Bus"]))
        measured[number] = next((float(match["magnitude"]) for match in matches), None)
        sized[number] = _size_mag(kinds[number], known["Length"], known["Diameter"])
    typical = {
        kind: statistics.median(mags)
        for kind in Kind
        if (
            mags := [
                mag for number, mag in sized.items() if mag is not None and kinds[number] == kind
            ]
        )
    }

    def standard_mag(number: int) -> float:
        for mag in (measured[number], sized[number]):
            if mag is not None:
                return mag
        return typical[kinds[number]]

    return [
        Satellite(
            number=number,
            name=row["OBJECT_NAME"].split(" R/B")[0],
            launch_year=int(row["OBJECT_ID"][:4]),
            launch_number=int(row["OBJECT_ID"][5:8]),
            kind=kinds[number],
            is_bright=number in bright,
            standard_mag=round(standard_mag(number), 2),
            epoch=datetime.fromisoformat(row["EPOCH"]),
            elements=tuple(Decimal(row[name]) for name in ELEMENTS),
            drag=Decimal(row["BSTAR"]),
        )
        for number, row in orbits.items()
    ]


def _is_possible(satellite: Satellite, now: datetime) -> bool:
    turns_per_day, eccentricity, inclination_deg, *angles_deg = satellite.elements
    return (
        0 < turns_per_day <= 17
        and 0 <= eccentricity < 1
        and 0 <= inclination_deg <= 180
        and all(0 <= angle_deg <= 360 for angle_deg in angles_deg)
        and abs(satellite.drag) < 10
        and satellite.epoch <= now + timedelta(days=1)
        and -5 <= satellite.standard_mag <= 15
        and 1957 <= satellite.launch_year <= now.year
    )


def check(satellites: Sequence[Satellite], now: datetime) -> None:
    bright_count = sum(each.is_bright for each in satellites)
    if len(satellites) < MIN_COUNT or bright_count < MIN_BRIGHT_COUNT:
        raise SystemExit(f"only {len(satellites)} satellites, {bright_count} of them bright")
    if missing := set(STATIONS) - {each.number for each in satellites}:
        raise SystemExit(f"no orbit for the stations {sorted(missing)}")
    if now - (newest := max(each.epoch for each in satellites)) >= MAX_AGE:
        raise SystemExit(f"the newest orbit is from {newest}")
    if impossible := [each for each in satellites if not _is_possible(each, now)]:
        raise SystemExit(f"impossible values: {impossible[:5]}")
