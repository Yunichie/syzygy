import re
import tarfile
from collections.abc import Sequence
from pathlib import Path

REQUIRED_DEG = {
    "Europe/London": (51.508, -0.125),
    "America/New_York": (40.714, -74.006),
    "Asia/Kolkata": (22.533, 88.367),
    "Asia/Calcutta": (22.533, 88.367),
    "Australia/Sydney": (-33.867, 151.217),
    "America/Sao_Paulo": (-23.533, -46.617),
}
ZONE_COUNT = range(350, 1_001)
LINK_HOPS = 8
TOLERANCE_DEG = 0.1
COORDINATES = re.compile(r"([+-])(\d\d)(\d\d)(\d\d)?([+-])(\d{3})(\d\d)(\d\d)?", re.ASCII)


def _arcsec(sign: str, degrees: str, minutes: str, seconds: str | None) -> int:
    value = int(degrees) * 3600 + int(minutes) * 60 + int(seconds or 0)
    return -value if sign == "-" else value


def parse_coordinates(text: str) -> tuple[int, int]:
    match = COORDINATES.fullmatch(text)
    if match is None:
        raise ValueError(f"{text!r} is not ISO 6709 coordinates")
    fields = match.groups()
    return _arcsec(*fields[:4]), _arcsec(*fields[4:])


def read_zone_tab(text: str) -> dict[str, tuple[int, int]]:
    zones = {}
    for line in text.splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        _, coordinates, name, *_ = line.split("\t")
        if name in zones:
            raise ValueError(f"duplicate zone {name}")
        zones[name] = parse_coordinates(coordinates)
    return zones


def read_links(text: str) -> dict[str, str]:
    links = {}
    for line in text.splitlines():
        fields = line.split("#", 1)[0].split()
        if fields[:1] == ["Link"]:
            _, target, name = fields
            links[name] = target
    return links


def zone_table(zone_tab: str, backward: str) -> list[tuple[str, int, int]]:
    zones = read_zone_tab(zone_tab)
    links = read_links(backward)
    places = dict(zones)
    for name, target in links.items():
        for _ in range(LINK_HOPS):
            if target in zones:
                places.setdefault(name, zones[target])
                break
            target = links.get(target)
    return sorted((name, *place) for name, place in places.items())


def read_tzdata(tarball: Path) -> list[tuple[str, int, int]]:
    with tarfile.open(tarball, "r:gz") as archive:
        zone_tab, backward = (
            archive.extractfile(name).read().decode() for name in ("zone.tab", "backward")
        )
    return zone_table(zone_tab, backward)


def validate(rows: Sequence[tuple[str, int, int]]) -> None:
    if len(rows) not in ZONE_COUNT:
        raise SystemExit(f"{len(rows)} time zones, expected {ZONE_COUNT.start}-{ZONE_COUNT[-1]}")
    places = {name: place for name, *place in rows}
    for name, expected_deg in REQUIRED_DEG.items():
        if name not in places:
            raise SystemExit(f"missing time zone {name}")
        if any(
            abs(arcsec / 3600 - degrees) > TOLERANCE_DEG
            for arcsec, degrees in zip(places[name], expected_deg, strict=True)
        ):
            raise SystemExit(f"{name} is at {places[name]} arcsec, expected {expected_deg} deg")
