import csv
import re
from collections import Counter
from collections.abc import Sequence
from dataclasses import dataclass, replace
from pathlib import Path

from syzygy_pipeline.constellations import holder, read_boundaries, unit_vectors

NO_BAND, V_BAND, B_BAND = 0, 1, 2
GALAXY, STAR_GROUP = 1, 10
KINDS = {
    "G": GALAXY,
    "GPair": 2,
    "GTrpl": 2,
    "GGroup": 2,
    "OCl": 3,
    "GCl": 4,
    "Cl+N": 5,
    "Neb": 6,
    "HII": 6,
    "EmN": 6,
    "RfN": 6,
    "PN": 7,
    "SNR": 8,
    "DrkN": 9,
    "*Ass": STAR_GROUP,
}
LEFT_OUT = {"*", "**", "Other", "NonEx", "Nova"}
CATALOGUES = {"C": "Caldwell", "H": "Harvard", "Cl": "Collinder"}
GALAXY_B_V = 0.76
KNOWN_MAG, OBSCURE_MAG = 8.0, 12.0
OBJECT_COUNT = range(12_000, 12_501)
MAX_LEFT_OVER = 5


@dataclass(frozen=True)
class DeepSkyObject:
    ra_deg: float
    dec_deg: float
    kind: int
    major_arcmin: float | None
    minor_arcmin: float | None
    position_angle_deg: int | None
    mag: float | None
    band: int
    display_mag: float
    designations: tuple[str, ...]
    names: tuple[str, ...]
    constellation: str


def _number(text: str) -> float | None:
    return float(text) if text else None


def _sexagesimal(text: str) -> float:
    whole, minutes, seconds = text.split(":")
    size = abs(float(whole)) + float(minutes) / 60 + float(seconds) / 3600
    return -size if whole.startswith("-") else size


def designation(name: str) -> str:
    catalogue, number = re.fullmatch(r"([A-Za-z]+)0*(\d.*)", name).groups()
    return f"{CATALOGUES.get(catalogue, catalogue)} {number}"


def _object(row: dict[str, str]) -> DeepSkyObject:
    if row["Type"] in LEFT_OUT:
        kind = STAR_GROUP
    elif row["Type"] in KINDS:
        kind = KINDS[row["Type"]]
    else:
        raise ValueError(f"{row['Name']} has an unknown type {row['Type']!r}")
    names = tuple(
        name.strip().removeprefix("the ") for name in row["Common names"].split(",") if name.strip()
    )
    v_mag, b_mag = _number(row["V-Mag"]), _number(row["B-Mag"])
    if v_mag is not None:
        mag, band, display_mag = v_mag, V_BAND, v_mag
    elif b_mag is not None:
        mag, band = b_mag, B_BAND
        display_mag = b_mag - GALAXY_B_V if kind == GALAXY else b_mag
    else:
        mag, band = None, NO_BAND
        display_mag = KNOWN_MAG if row["M"] or names else OBSCURE_MAG
    angle = _number(row["PosAng"])
    messier = [f"M {int(row['M'])}"] if row["M"] else []
    return DeepSkyObject(
        ra_deg=15 * _sexagesimal(row["RA"]),
        dec_deg=_sexagesimal(row["Dec"]),
        kind=kind,
        major_arcmin=_number(row["MajAx"]),
        minor_arcmin=_number(row["MinAx"]),
        position_angle_deg=None if angle is None else round(angle) % 180,
        mag=mag,
        band=band,
        display_mag=display_mag,
        designations=tuple(dict.fromkeys([*messier, designation(row["Name"])])),
        names=names,
        constellation="Ser" if row["Const"] in ("Se1", "Se2") else row["Const"],
    )


def _original(row: dict[str, str]) -> str:
    if row["M"]:
        return f"M {int(row['M'])}"
    return designation(f"NGC{row['NGC']}" if row["NGC"] else f"IC{row['IC']}")


def read_objects(paths: Sequence[Path]) -> tuple[list[DeepSkyObject], list[str]]:
    objects, second_names = [], []
    for path in paths:
        with path.open(newline="", encoding="utf-8") as file:
            for row in csv.DictReader(file, delimiter=";"):
                if row["Type"] == "Dup":
                    second_names.append((designation(row["Name"]), _original(row)))
                elif row["Type"] not in LEFT_OUT or row["M"]:
                    objects.append((row["Name"], _object(row)))
    objects = [each for _, each in sorted(objects, key=lambda row: (row[1].display_mag, row[0]))]
    index_of = {name: index for index, each in enumerate(objects) for name in each.designations}
    left_over = []
    for name, original in second_names:
        if original in index_of:
            index = index_of[original]
            objects[index] = replace(
                objects[index], designations=(*objects[index].designations, name)
            )
        else:
            left_over.append(name)
    return objects, left_over


def validate(objects: Sequence[DeepSkyObject], left_over: Sequence[str]) -> None:
    if len(objects) not in OBJECT_COUNT:
        raise SystemExit(f"{len(objects)} objects, expected {OBJECT_COUNT}")
    if len(left_over) > MAX_LEFT_OVER:
        raise SystemExit(f"second names without an object: {left_over}")
    uses = Counter(name for each in objects for name in each.designations)
    repeated = [name for name, count in uses.items() if count > 1]
    missing = [number for number in range(1, 111) if f"M {number}" not in uses]
    if repeated or missing:
        raise SystemExit(f"repeated designations {repeated}, missing Messier numbers {missing}")
    boundaries = read_boundaries()
    for each in objects:
        found = holder(boundaries, unit_vectors(each.ra_deg, each.dec_deg))
        if found != each.constellation:
            raise SystemExit(f"{each.designations[0]} is in {found}, not {each.constellation}")
