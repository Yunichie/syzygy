import argparse
import csv
import math
import re
from collections.abc import Sequence
from datetime import UTC, datetime
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import urlopen

API = "https://ssd.jpl.nasa.gov/api/horizons.api"
UNIX_EPOCH_JD = 2_440_587.5
CASES = (
    "1975-06-01T00:00",
    "2000-01-01T12:00",
    "2026-12-12T20:00",
    "2090-03-15T03:30",
)
SITE = "-0.0005,51.4769,0"
BODIES = {
    "sun": 10,
    "mercury": 199,
    "venus": 299,
    "mars": 499,
    "jupiter": 599,
    "saturn": 699,
    "uranus": 799,
    "neptune": 899,
    "moon": 301,
}
HEADER = [
    "case",
    "body",
    "unix_ms",
    "diameter_arcsec",
    "observer_lon_deg",
    "observer_lat_deg",
    "sun_lon_deg",
    "sun_lat_deg",
    "pole_angle_deg",
]


def unix_ms(case: str) -> int:
    return round(datetime.fromisoformat(case).replace(tzinfo=UTC).timestamp() * 1000)


def fetch(horizons_id: int) -> str:
    times = (UNIX_EPOCH_JD + unix_ms(case) / 86_400_000 for case in CASES)
    query = {
        "format": "text",
        "COMMAND": f"'{horizons_id}'",
        "OBJ_DATA": "'NO'",
        "EPHEM_TYPE": "'OBSERVER'",
        "CENTER": "'coord@399'",
        "COORD_TYPE": "'GEODETIC'",
        "SITE_COORD": f"'{SITE}'",
        "TLIST": " ".join(f"'{jd:.9f}'" for jd in times),
        "QUANTITIES": "'13,14,15,17'",
        "CSV_FORMAT": "'YES'",
        "EXTRA_PREC": "'YES'",
    }
    with urlopen(f"{API}?{urlencode(query)}", timeout=60) as response:  # noqa: S310
        return response.read().decode()


def rows(body: str, answer: str) -> list[list[str]]:
    frame = re.search(r"Target pole/equ.*\{(West|East)-longitude positive\}", answer)
    radii = re.search(r"Target radii\s*:\s*([\d.]+), [\d.]+, ([\d.]+) km", answer)
    if frame is None or radii is None:
        raise SystemExit(f"Horizons did not describe {body}")
    east = 1 if frame[1] == "East" else -1
    centric = (float(radii[2]) / float(radii[1])) ** 2
    lines = answer.split("$$SOE\n")[1].split("$$EOE")[0].splitlines()
    table = []
    for case, line in enumerate(lines):
        diameter, *angles = (field.strip() for field in line.split(",")[3:9])
        observer_lon, observer_lat, sun_lon, sun_lat, pole = (
            math.nan if angle == "n.a." else float(angle) for angle in angles
        )
        table.append(
            [str(case), body, str(unix_ms(CASES[case])), diameter]
            + [
                f"{value:.6f}"
                for value in (
                    east * observer_lon % 360,
                    math.degrees(math.atan(centric * math.tan(math.radians(observer_lat)))),
                    east * sun_lon % 360,
                    math.degrees(math.atan(centric * math.tan(math.radians(sun_lat)))),
                    pole,
                )
            ]
        )
    return table


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="orientation_reference")
    parser.add_argument("--out", type=Path, required=True)
    arguments = parser.parse_args(argv)
    table = [row for body, horizons_id in BODIES.items() for row in rows(body, fetch(horizons_id))]
    with arguments.out.open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(HEADER)
        writer.writerows(table)


if __name__ == "__main__":
    main()
