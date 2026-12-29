import csv
import math
import re
import unicodedata
from collections.abc import Container, Iterable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

from syzygy_pipeline.names import read_iau_table
from syzygy_pipeline.pack import StarFacts, StarRecord
from syzygy_pipeline.stars import optional_float

LIGHT_YEARS_TIMES_MAS = 3261.563777
WORST_ERROR = 0.2
EXACT_ERROR, EXACT_LIGHT_YEARS = 0.02, 100.0
HIPPARCOS = re.compile(r"HIP ([1-9][0-9]*)")
NUMBER = re.compile(r"(HR|SAO) ([1-9][0-9]*)")
NAME = re.compile(r"(?:([1-9][0-9]{0,2})|([α-ω][¹²³⁴⁵⁶⁷⁸⁹]?)) ([A-Z][A-Za-z]{2})")
IAU_NAME = re.compile(
    r"(?:([1-9][0-9]{0,2})|([α-ω])([1-9]?))\s+(?:([A-Z][A-Za-z]{2})\b|\w+)(?: [A-Z])?"
)
INDEX = re.compile("[¹²³⁴⁵⁶⁷⁸⁹]")
RAISED = str.maketrans("123456789", "¹²³⁴⁵⁶⁷⁸⁹")
B_V_MAG = {
    "O": (-0.5, 0.3),
    "B": (-0.5, 0.3),
    "A": (-0.3, 0.6),
    "F": (0.1, 0.85),
    "G": (0.35, 1.25),
    "K": (0.6, 1.8),
    "M": (1.1, math.inf),
}
DUST_MAG_PER_LIGHT_YEAR = 1 / 3_000

Parallax = tuple[float, float]


@dataclass(frozen=True)
class HipparcosFacts:
    hd: int
    spectral_type: str
    parallax: Parallax | None


def distance(parallaxes: Iterable[Parallax | None]) -> tuple[float, bool]:
    known = [
        (error / parallax, parallax)
        for parallax, error in filter(None, parallaxes)
        if parallax > 0 and error > 0
    ]
    if not known or min(known)[0] > WORST_ERROR:
        return 0.0, False
    relative_error, parallax = min(known)
    light_years = LIGHT_YEARS_TIMES_MAS / parallax
    return light_years, relative_error <= EXACT_ERROR and light_years < EXACT_LIGHT_YEARS


def _parallax(value: str, error: str) -> Parallax | None:
    pair = optional_float(value), optional_float(error)
    return None if None in pair else pair


def read_gaia_parallaxes(path: Path) -> dict[int, Parallax]:
    with path.open(newline="") as file:
        return {
            int(row["source_id"]): (float(row["parallax"]), float(row["parallax_error"]))
            for row in csv.DictReader(file)
        }


def read_hipparcos_facts(path: Path) -> dict[int, HipparcosFacts]:
    with path.open(newline="") as file:
        return {
            int(row["hip"]): HipparcosFacts(
                int(row["hd"] or 0),
                row["sptype"].strip().rstrip("."),
                _parallax(row["new_plx"], row["new_e_plx"]) or _parallax(row["plx"], row["e_plx"]),
            )
            for row in csv.DictReader(file)
        }


def read_wikidata_codes(path: Path) -> list[tuple[int, str]]:
    with path.open(newline="", encoding="utf-8") as file:
        rows = [(HIPPARCOS.fullmatch(row["star"]), row["code"]) for row in csv.DictReader(file)]
    return [(int(star[1]), code) for star, code in rows if star]


def read_iau_codes(path: Path) -> list[tuple[int, str]]:
    codes = []
    for entry in read_iau_table(path):
        if not re.fullmatch("[1-9][0-9]*", entry["HIP"]):
            continue
        hip = int(entry["HIP"])
        if match := IAU_NAME.fullmatch(unicodedata.normalize("NFKC", entry["Bayer ID"])):
            number, letter, index, constellation = match.groups("")
            constellation = constellation or entry["Constellation"]
            codes.append((hip, f"{number}{letter}{index.translate(RAISED)} {constellation}"))
        if NUMBER.fullmatch(entry["Designation"]):
            codes.append((hip, entry["Designation"]))
    return codes


def write_codes(path: Path, codes: Iterable[tuple[int, str]]) -> None:
    with path.open("w", newline="", encoding="utf-8") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(["hip", "code"])
        writer.writerows(codes)


def read_codes(path: Path) -> list[tuple[int, str]]:
    with path.open(newline="", encoding="utf-8") as file:
        return [(int(row["hip"]), row["code"]) for row in csv.DictReader(file)]


def star_numbers(
    codes: Iterable[tuple[int, str]], homes: Mapping[int, str]
) -> dict[int, dict[str, str]]:
    constellations = set(homes.values())
    stars: dict[int, dict[str, str]] = {}
    for hip, code in codes:
        numbers = stars.setdefault(hip, {})
        if match := NUMBER.fullmatch(code):
            numbers.setdefault(match[1], match[2])
        elif (match := NAME.fullmatch(code)) and match[3] in constellations:
            kind = "Flamsteed" if match[1] else "Bayer"
            home = homes.get(hip)
            known = numbers.setdefault(kind, code)
            if (match[3] == home and not known.endswith(home)) or known == INDEX.sub("", code):
                numbers[kind] = code
    return stars


def plausible_type(spectral_type: str, b_v_mag: float | None, light_years: float) -> str:
    if spectral_type.startswith("D"):
        return ""
    bluest, reddest = B_V_MAG.get(spectral_type[:1], (-math.inf, math.inf))
    if light_years:
        reddest += light_years * DUST_MAG_PER_LIGHT_YEAR
    else:
        reddest = math.inf
    return spectral_type if b_v_mag is None or bluest <= b_v_mag <= reddest else ""


def join(
    stars: Iterable[StarRecord],
    gaia: Mapping[int, Parallax],
    well_measured: Container[int],
    hipparcos: Mapping[int, HipparcosFacts],
    numbers: Mapping[int, Mapping[str, str]],
) -> list[StarFacts]:
    nothing = HipparcosFacts(0, "", None)
    facts = []
    for star in stars:
        own = hipparcos.get(star.hip, nothing)
        codes = numbers.get(star.hip, {})
        seen = gaia.get(star.source_id)
        trusted = seen if star.source_id in well_measured else None
        light_years, exact = distance([trusted, own.parallax])
        if not light_years:
            light_years = distance([seen])[0]
        facts.append(
            StarFacts(
                own.hd,
                int(codes.get("HR", 0)),
                int(codes.get("SAO", 0)),
                light_years,
                exact,
                plausible_type(own.spectral_type, star.b_v_mag, light_years),
                tuple(codes[kind] for kind in ("Bayer", "Flamsteed") if kind in codes),
            )
        )
    return facts


def validate(stars: Sequence[StarRecord], facts: Sequence[StarFacts]) -> None:
    bright = [
        each for star, each in zip(stars, facts, strict=True) if star.hip and star.v_mag <= 6.5
    ]
    typed = sum(bool(each.spectral_type) for each in bright) / len(bright)
    numbered = sum(each.hr > 0 for each in bright) / len(bright)
    if typed < 0.99 or numbered < 0.85:
        raise SystemExit(f"{typed:.1%} of bright stars have a type, {numbered:.1%} an HR number")
    of = {star.hip: each for star, each in zip(stars, facts, strict=True) if star.hip}
    for hip, hd, spectral_type, light_years in (
        (27989, 39801, "M2Ib", (493, 503)),
        (32349, 48915, "A0m", (8.55, 8.65)),
    ):
        each = of[hip]
        if (each.hd, each.spectral_type) != (hd, spectral_type) or not (
            light_years[0] <= each.distance_ly <= light_years[1]
        ):
            raise SystemExit(f"HIP {hip} has {each}")
    for hip, name in ((80763, "α Sco"), (95947, "β Cyg"), (89642, "η Sgr")):
        if name not in of[hip].names:
            raise SystemExit(f"HIP {hip} is {of[hip].names}, not {name}")
    if of[24608].spectral_type.startswith("M"):
        raise SystemExit("Capella is not a red star")
