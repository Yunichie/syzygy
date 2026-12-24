import csv
import re
from collections.abc import Mapping, Sequence
from html.parser import HTMLParser
from pathlib import Path

from syzygy_pipeline.pack import StarRecord, is_printable
from syzygy_pipeline.stars import match_reference

NAMED_STAR_COUNT = range(200, 20_001)


def is_name(label: str) -> bool:
    if (
        not is_printable(label)
        or re.search("[*.]", label)
        or re.search(" [A-Z][a-z]{2}( [A-Z])?$", label)
    ):
        return False
    return not re.search("[0-9]", label) or bool(re.fullmatch("[0-9]{1,3} [A-Z][a-z]+", label))


def read_names(path: Path) -> tuple[dict[int, str], int]:
    candidates: dict[int, dict[int, str]] = {}
    with path.open(newline="", encoding="utf-8") as file:
        for row in csv.DictReader(file):
            if re.fullmatch("[1-9][0-9]*", row["hip"]):
                item = int(row["item"].rpartition("Q")[2])
                labels = candidates.setdefault(int(row["hip"]), {})
                if row["lang"] == "en" or item not in labels:
                    labels[item] = row["label"]
    names = {}
    for hip, labels in candidates.items():
        passing = [labels[item] for item in sorted(labels) if is_name(labels[item])]
        if passing:
            names[hip] = passing[0]
    return names, sum(len(labels) > 1 for labels in candidates.values())


def read_star_names(path: Path) -> dict[int, str]:
    with path.open(newline="", encoding="utf-8") as file:
        return {int(row["hip"]): row["name"] for row in csv.DictReader(file)}


def read_nicknames(path: Path) -> list[tuple[str, str]]:
    with path.open(newline="", encoding="utf-8") as file:
        return [(row["object"], row["name"]) for row in csv.DictReader(file)]


def write_star_names(path: Path, names: Mapping[int, str]) -> None:
    with path.open("w", newline="", encoding="utf-8") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(["hip", "name"])
        writer.writerows(sorted(names.items()))


class _Tables(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.tables: list[list[list[str]]] = []
        self.cell: list[str] | None = None

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag == "table":
            self.tables.append([])
        elif tag == "tr":
            self.tables[-1].append([])
        elif tag in ("td", "th"):
            self.cell = []

    def handle_endtag(self, tag: str) -> None:
        if tag in ("td", "th") and self.cell is not None:
            self.tables[-1][-1].append("".join(self.cell).strip())
            self.cell = None

    def handle_data(self, data: str) -> None:
        if self.cell is not None:
            self.cell.append(data)


def read_iau_table(path: Path) -> list[dict[str, str]]:
    parser = _Tables()
    parser.feed(path.read_text(encoding="utf-8"))
    header, *rows = next(rows for rows in parser.tables if "proper names" in rows[0])
    return [dict(zip(header, row, strict=True)) for row in rows if len(row) == len(header)]


def read_iau_names(path: Path) -> dict[int, str]:
    entries = read_iau_table(path)
    names: dict[int, str] = {}
    for entry in sorted(entries, key=lambda entry: entry["Date of Adoption"]):
        if re.fullmatch("[1-9][0-9]*", entry["HIP"]):
            names.setdefault(int(entry["HIP"]), entry["proper names"])
    return names


def validate(core: Sequence[StarRecord], names: Mapping[int, str], reference: Path) -> list[str]:
    named = sum(star.hip in names for star in core)
    if named not in NAMED_STAR_COUNT:
        raise SystemExit(f"{named} named core stars, expected 200-20000")
    differences = []
    for reference_name, star in match_reference(core, reference).items():
        if star is None:
            continue
        name = names.get(star.hip)
        if name is None:
            raise SystemExit(f"bright star {reference_name} has no name")
        if name != reference_name:
            differences.append(f"{reference_name} → {name}")
    return differences
