import csv
import re
import unicodedata
import zipfile
from collections.abc import Collection, Iterable, Sequence
from dataclasses import astuple, dataclass, fields
from pathlib import Path

LEFT_OUT = {"PPLX", "PPLH", "PPLQ", "PPLW", "PPLCH"}
LEFT_OUT_IDS = {"7259466", "1431383", "1431384", "13734198"}
DISTRICT = re.compile(r"(Paris|Marseille) \d\d\b|.*\(Kreis \d+\)")
SMALLEST = 1_000
OLDER_ZONES = {
    "Europe/Kyiv": "Europe/Kiev",
    "America/Nuuk": "America/Godthab",
    "America/Ciudad_Juarez": "America/Denver",
    "America/Coyhaique": "America/Punta_Arenas",
}
CITY_COUNT = range(30_000, 35_001)
OTHER_NAMES_FROM = 100_000
SEPARATOR = "|"
LATIN = re.compile(r"[A-Za-zÀ-ɏḀ-ỿ' ’.-]{3,40}")
CODE = re.compile(r"[A-Z]{3,4}")


@dataclass(frozen=True)
class City:
    name: str
    region: str
    country: str
    latitude: str
    longitude: str
    population: int
    zone: str
    other_names: tuple[str, ...]


def order(city: City) -> tuple[int, tuple]:
    return -city.population, astuple(city)


def fold(text: str) -> str:
    letters = unicodedata.normalize("NFKD", text.casefold())
    return "".join(letter for letter in letters if letter.isalnum())


def other_names(name: str, names: Iterable[str]) -> tuple[str, ...]:
    known = {fold(name): name}
    for other in names:
        if LATIN.fullmatch(other) and other[0].isupper() and not CODE.fullmatch(other):
            known.setdefault(fold(other), other)
    return tuple(list(known.values())[1:])


def read_geonames(cities: Path, regions: Path) -> list[City]:
    region_names = {
        code: name
        for code, name, *_ in (
            line.split("\t") for line in regions.read_text(encoding="utf-8").splitlines()
        )
    }
    with zipfile.ZipFile(cities) as archive:
        rows = [line.split("\t") for line in archive.read("cities15000.txt").decode().splitlines()]
    found = [
        City(
            row[1],
            region_names.get(f"{row[8]}.{row[10]}", ""),
            row[8],
            row[4],
            row[5],
            int(row[14]),
            OLDER_ZONES.get(row[17], row[17]),
            other_names(row[1], row[3].split(",")) if int(row[14]) >= OTHER_NAMES_FROM else (),
        )
        for row in rows
        if row[7] not in LEFT_OUT
        and row[0] not in LEFT_OUT_IDS
        and not DISTRICT.match(row[1])
        and (int(row[14]) >= SMALLEST or row[7] == "PPLC")
    ]
    return sorted(found, key=order)


def write_cities(cities: Sequence[City], path: Path) -> None:
    with path.open("w", newline="", encoding="utf-8") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(field.name for field in fields(City))
        writer.writerows((*astuple(city)[:-1], SEPARATOR.join(city.other_names)) for city in cities)


def read_cities(path: Path) -> list[City]:
    with path.open(newline="", encoding="utf-8") as file:
        return [
            City(
                **row
                | {
                    "population": int(row["population"]),
                    "other_names": tuple(filter(None, row["other_names"].split(SEPARATOR))),
                }
            )
            for row in csv.DictReader(file)
        ]


def validate(cities: Sequence[City], zones: Collection[str]) -> None:
    if len(cities) not in CITY_COUNT:
        raise SystemExit(f"{len(cities)} cities, expected {CITY_COUNT.start}-{CITY_COUNT[-1]}")
    unknown = sorted({city.zone for city in cities} - set(zones))
    if unknown:
        raise SystemExit(f"time zones we do not have: {unknown}")
