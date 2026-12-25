import math
import re
import struct
import unicodedata
import zlib
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from syzygy_pipeline.asteroids import Asteroid
from syzygy_pipeline.cities import City
from syzygy_pipeline.constellations import BoundaryRow
from syzygy_pipeline.deep_sky import DeepSkyObject
from syzygy_pipeline.showers import MeteorShower

MANIFEST, STARS, STAR_COLOURS, EPHEMERIS, TIME_ZONES = 1, 2, 3, 4, 5
DESIGNATIONS, NAMES, CONSTELLATION_LINES = 6, 7, 8
CONSTELLATIONS, CONSTELLATION_BOUNDARIES, NICKNAMES = 9, 10, 11
METEOR_SHOWERS, BODY_MAPS = 12, 13
DEEP_SKY, DEEP_SKY_DESIGNATIONS = 14, 15
STAR_FACTS, SPECTRAL_TYPES, STAR_DESIGNATIONS = 16, 17, 18
CITIES, CITY_NAMES, CITY_REGIONS, CITY_ZONES = 19, 20, 21, 22
TILES, STAR_NUMBERS = 23, 24
ASTEROIDS, ASTEROID_ORBITS, ASTEROID_NAMES = 26, 27, 28
GALAXY_TILES, GALAXIES, GALAXY_NAMES, GALAXY_NAME_STYLES = 29, 30, 31, 32
HIPPARCOS, TYCHO2, GAIA_DR3 = 1, 2, 3
UNKNOWN_B_V = UNKNOWN_MAG = -32768
UNKNOWN_ANGLE = 255

HEADER = struct.Struct("<4sHH16sII")
TOC_ENTRY = struct.Struct("<IIQQ")
STAR = struct.Struct("<Iiiihh")
COLOURS_HEADER = struct.Struct("<ffII")
COLOUR_ROW = struct.Struct("<fff")
EPHEMERIS_HEADER = struct.Struct("<dI4x")
SERIES_HEADER = struct.Struct("<IIIIdd")
ZONE = struct.Struct("<32sii")
DESIGNATION = struct.Struct("<B3xQ")
NAMES_HEADER = struct.Struct("<I4x")
NAME_ENTRY = struct.Struct("<III")
LINE = struct.Struct("<IIB3x")
CONSTELLATION = struct.Struct("<4s24sIi")
BOUNDARY = struct.Struct("<IIhBx")
METEOR_SHOWER = struct.Struct("<24sIiIH2x")
STAR_FACT = struct.Struct("<IIfHH")
MAPS_HEADER = struct.Struct("<I4x")
MAP_ENTRY = struct.Struct("<II")
DEEP_SKY_RECORD = struct.Struct("<IiHHhhBBBx")
CITY = struct.Struct("<iiIHH")
TILE = struct.Struct("<ffffI")
STAR_NUMBER = struct.Struct("<Q")
GALAXY_NAME = struct.Struct("<Q")
STYLE_SHIFT = 50
MAX_STYLES = 2**14
MAX_NAME_DIGITS = 15
ASTEROID = struct.Struct("<Ihh")
CITY_UNITS_PER_DEGREE = 100_000
MAX_MAPS, MAX_MAP_BYTES = 16, 2**20
MAX_NAME_BYTES = 64
FULL_TURN = 2**32
I16, I32 = (-(2**15), 2**15 - 1), (-(2**31), 2**31 - 1)
LATITUDE_ARCSEC, LONGITUDE_ARCSEC = (-324_000, 324_000), (-648_000, 648_000)
HOURLY_RATES = (1, 2**16 - 1)
DEEP_SKY_SIZES, DEEP_SKY_KINDS, POSITION_ANGLES = (1, 2**16 - 1), (1, 10), (0, 179)
HD_NUMBERS, SAO_NUMBERS, HR_NUMBERS = (0, 359_083), (0, 258_997), (0, 9_110)
EXACT_DISTANCE = 2**15
HIP_NUMBERS, GAIA_DR3_IDS = (1, 120_416), (1, 2**63 - 1)


@dataclass(frozen=True)
class StarRecord:
    source_id: int
    ra_deg: float
    dec_deg: float
    pm_ra_cosdec_mas_per_yr: float | None
    pm_dec_mas_per_yr: float | None
    v_mag: float
    b_v_mag: float | None
    hip: int | None = None
    tyc: str | None = None


@dataclass(frozen=True)
class Tile:
    centre: tuple[float, float, float]
    radius_rad: float
    first: int


@dataclass(frozen=True)
class StarFacts:
    hd: int = 0
    hr: int = 0
    sao: int = 0
    distance_ly: float = 0.0
    exact: bool = False
    spectral_type: str = ""
    names: tuple[str, ...] = ()


@dataclass(frozen=True)
class SeriesRecord:
    naif_id: int
    start_jd: float
    interval_days: float
    coefficients: np.ndarray


def _integer(value: float, limits: tuple[int, int]) -> int:
    if not math.isfinite(value):
        raise ValueError(f"{value} is not finite")
    result = round(value)
    if not limits[0] <= result <= limits[1]:
        raise ValueError(f"{value} rounds to {result}, outside {limits}")
    return result


def _thousandths(value: float | None) -> int:
    return 0 if value is None else _integer(value * 1000, I32)


def core_order(stars: Iterable[StarRecord]) -> list[StarRecord]:
    return sorted(stars, key=lambda star: (_integer(star.v_mag * 1000, I16), star.source_id))


def _turn(angle_deg: float) -> int:
    return _integer(angle_deg / 360 * FULL_TURN, (0, FULL_TURN)) % FULL_TURN


def _direction(ra_deg: float, dec_deg: float) -> tuple[int, int]:
    return (
        _turn(ra_deg),
        _integer(dec_deg / 360 * FULL_TURN, (-(2**30), 2**30)),
    )


def _encode_star(star: StarRecord) -> bytes:
    b_v = (
        UNKNOWN_B_V
        if star.b_v_mag is None
        else _integer(star.b_v_mag * 1000, (UNKNOWN_B_V + 1, I16[1]))
    )
    return STAR.pack(
        *_direction(star.ra_deg, star.dec_deg),
        _thousandths(star.pm_ra_cosdec_mas_per_yr),
        _thousandths(star.pm_dec_mas_per_yr),
        _integer(star.v_mag * 1000, I16),
        b_v,
    )


def encode_stars(stars: Iterable[StarRecord]) -> bytes:
    return b"".join(map(_encode_star, core_order(stars)))


def encode_faint_stars(
    stars: Sequence[StarRecord], tiles: Sequence[Tile]
) -> list[tuple[int, bytes]]:
    return [
        (TILES, _encode_tiles(tiles)),
        (STARS, b"".join(map(_encode_star, stars))),
        (STAR_NUMBERS, b"".join(STAR_NUMBER.pack(star.hip or star.source_id) for star in stars)),
    ]


def encode_asteroids(asteroids: Sequence[Asteroid], orbits: np.ndarray) -> list[tuple[int, bytes]]:
    records = b"".join(
        ASTEROID.pack(each.number, _thousandths(each.h_mag), _thousandths(each.g))
        for each in asteroids
    )
    if orbits.shape[1:] != (len(asteroids), 6) or not np.isfinite(orbits).all():
        raise ValueError("every asteroid needs six finite elements for each year")
    return [
        (ASTEROIDS, records),
        (ASTEROID_ORBITS, orbits.astype("<f4").tobytes()),
        (ASTEROID_NAMES, encode_labels((each.name,) if each.name else () for each in asteroids)),
    ]


def tycho_number(tyc: str) -> int:
    region, number, component = map(int, tyc.split("-"))
    if not (1 <= region <= 9_537 and 1 <= number <= 65_535 and 1 <= component <= 9):
        raise ValueError(f"TYC {tyc} is outside the Tycho-2 ranges")
    return region * 1_000_000 + number * 10 + component


def _designation(star: StarRecord) -> bytes:
    if star.hip is not None:
        return DESIGNATION.pack(HIPPARCOS, _integer(star.hip, HIP_NUMBERS))
    if star.tyc is not None:
        return DESIGNATION.pack(TYCHO2, tycho_number(star.tyc))
    return DESIGNATION.pack(GAIA_DR3, _integer(star.source_id, GAIA_DR3_IDS))


def encode_designations(stars: Iterable[StarRecord]) -> bytes:
    return b"".join(map(_designation, core_order(stars)))


def is_printable(name: str) -> bool:
    return 1 <= len(name.encode()) <= MAX_NAME_BYTES and not any(
        unicodedata.category(character).startswith("C") for character in name
    )


def _encode_name_entries(rows: Iterable[tuple[int, str]]) -> bytes:
    entries, blob = [], bytearray()
    for index, name in rows:
        data = name.encode()
        if not is_printable(name):
            raise ValueError(
                f"name {name!r} must be 1-{MAX_NAME_BYTES} bytes without control characters"
            )
        entries.append(NAME_ENTRY.pack(index, len(blob), len(data)))
        blob += data
    return NAMES_HEADER.pack(len(entries)) + b"".join(entries) + blob


def encode_names(stars: Iterable[StarRecord], names: Mapping[int, str]) -> bytes:
    return _encode_name_entries(
        (index, names[star.hip])
        for index, star in enumerate(core_order(stars))
        if star.hip in names
    )


def encode_nicknames(
    stars: Iterable[StarRecord], abbreviations: Sequence[str], rows: Sequence[tuple[str, str]]
) -> bytes:
    objects = [f"HIP {star.hip}" if star.hip else None for star in core_order(stars)]
    index_of = {name: index for index, name in enumerate([*objects, *abbreviations]) if name}
    unknown = [row for row in rows if row[0] not in index_of]
    if unknown:
        raise ValueError(f"nicknames for objects that are not in the pack: {unknown}")
    if len({name for _, name in rows}) != len(rows):
        raise ValueError("a nickname must belong to one object")
    return _encode_name_entries(
        sorted(((index_of[name], nickname) for name, nickname in rows), key=lambda row: row[0])
    )


def encode_lines(
    stars: Iterable[StarRecord], abbreviations: Sequence[str], rows: Iterable[tuple[str, int, int]]
) -> bytes:
    index_of = {star.hip: index for index, star in enumerate(core_order(stars)) if star.hip}
    figures = [abbreviation.upper() for abbreviation in abbreviations]
    lines = {}
    for figure, *pair in rows:
        missing = [hip for hip in pair if hip not in index_of]
        if missing:
            raise ValueError(f"constellation line {pair} needs HIP {missing}, not in the pack")
        first, second = sorted(index_of[hip] for hip in pair)
        if first == second or (first, second) in lines:
            raise ValueError("constellation lines must be unique and join two different stars")
        lines[first, second] = figures.index(figure)
    return b"".join(LINE.pack(*ends, figure) for ends, figure in sorted(lines.items()))


def encode_constellations(rows: Sequence[tuple[str, str, float, float]]) -> bytes:
    abbreviations = [abbreviation for abbreviation, *_ in rows]
    if abbreviations != sorted(set(abbreviations)):
        raise ValueError("constellations must be unique and sorted by abbreviation")
    data = b""
    for abbreviation, name, ra_deg, dec_deg in rows:
        if not 1 <= len(name.encode()) <= 24 or len(abbreviation.encode()) != 3:
            raise ValueError(f"{abbreviation!r} {name!r} does not fit its record")
        data += CONSTELLATION.pack(
            abbreviation.encode(), name.encode(), *_direction(ra_deg, dec_deg)
        )
    return data


def encode_boundaries(rows: Sequence[BoundaryRow], abbreviations: Sequence[str]) -> bytes:
    index_of = {abbreviation: index for index, abbreviation in enumerate(abbreviations)}
    return b"".join(
        BOUNDARY.pack(row.ra_from_s, row.ra_to_s, row.dec_arcmin, index_of[row.abbreviation])
        for row in rows
    )


def encode_showers(showers: Sequence[MeteorShower]) -> bytes:
    if len(showers) > 64:
        raise ValueError(f"{len(showers)} meteor showers, expected at most 64")
    data = b""
    for shower in showers:
        if not is_printable(shower.name) or len(shower.name.encode()) > 24:
            raise ValueError(f"{shower.name!r} must be 1-24 bytes without control characters")
        data += METEOR_SHOWER.pack(
            shower.name.encode(),
            *_direction(shower.radiant_ra_deg, shower.radiant_dec_deg),
            _turn(shower.peak_solar_longitude_deg),
            _integer(shower.zenithal_hourly_rate, HOURLY_RATES),
        )
    return data


def encode_maps(maps: Sequence[tuple[int, bytes]]) -> bytes:
    ids = [map_id for map_id, _ in maps]
    if len(maps) > MAX_MAPS or ids != sorted(set(ids)):
        raise ValueError(f"map ids {ids} must ascend, at most {MAX_MAPS}")
    if any(not 0 < len(data) <= MAX_MAP_BYTES for _, data in maps):
        raise ValueError(f"each map must be 1-{MAX_MAP_BYTES} bytes")
    entries = [MAP_ENTRY.pack(map_id, len(data)) for map_id, data in maps]
    return MAPS_HEADER.pack(len(maps)) + b"".join(entries + [data for _, data in maps])


def _encode_deep_sky(each: DeepSkyObject) -> bytes:
    major, minor = (
        0 if size is None else _integer(size * 100, DEEP_SKY_SIZES)
        for size in (each.major_arcmin, each.minor_arcmin)
    )
    if minor > major:
        raise ValueError(f"{each.designations[0]} is wider than it is long")
    return DEEP_SKY_RECORD.pack(
        *_direction(each.ra_deg, each.dec_deg),
        major,
        minor,
        UNKNOWN_MAG if each.mag is None else _integer(each.mag * 1000, (UNKNOWN_MAG + 1, I16[1])),
        _integer(each.display_mag * 1000, I16),
        _integer(each.kind, DEEP_SKY_KINDS),
        each.band,
        UNKNOWN_ANGLE
        if each.position_angle_deg is None
        else _integer(each.position_angle_deg, POSITION_ANGLES),
    )


def encode_deep_sky(objects: Iterable[DeepSkyObject]) -> bytes:
    return b"".join(map(_encode_deep_sky, objects))


def _encode_tiles(tiles: Iterable[Tile]) -> bytes:
    return b"".join(TILE.pack(*tile.centre, tile.radius_rad, tile.first) for tile in tiles)


def encode_galaxy_names(names: Iterable[str]) -> tuple[list[str], list[int]]:
    numbers: dict[str, int] = {}
    codes = []
    for name in names:
        prefix, rest = re.fullmatch(r"(\d+(?=[A-Za-z]))?(.*)", name).groups()
        digits = "".join(filter(str.isdigit, rest))
        style = (prefix or "") + re.sub(r"\d", "#", rest)
        if len(digits) > MAX_NAME_DIGITS:
            style, digits = name, ""
        number = numbers.setdefault(style, len(numbers))
        codes.append(number << STYLE_SHIFT | int(digits or 0))
    if len(numbers) > MAX_STYLES:
        raise ValueError(f"{len(numbers)} name styles, at most {MAX_STYLES}")
    return list(numbers), codes


def encode_galaxies(
    galaxies: Sequence[DeepSkyObject], tiles: Iterable[Tile]
) -> list[tuple[int, bytes]]:
    styles, codes = encode_galaxy_names(each.designations[0] for each in galaxies)
    return [
        (GALAXY_TILES, _encode_tiles(tiles)),
        (GALAXIES, encode_deep_sky(galaxies)),
        (GALAXY_NAMES, b"".join(map(GALAXY_NAME.pack, codes))),
        (GALAXY_NAME_STYLES, encode_labels((style,) for style in styles)),
    ]


def encode_labels(rows: Iterable[Sequence[str]]) -> bytes:
    return _encode_name_entries((index, name) for index, row in enumerate(rows) for name in row)


def encode_star_facts(facts: Sequence[StarFacts]) -> list[tuple[int, bytes]]:
    types = sorted({each.spectral_type for each in facts} - {""})
    index_of = {"": 0} | {name: index for index, name in enumerate(types, 1)}
    records = b"".join(
        STAR_FACT.pack(
            _integer(each.hd, HD_NUMBERS),
            _integer(each.sao, SAO_NUMBERS),
            each.distance_ly,
            _integer(each.hr, HR_NUMBERS) | (EXACT_DISTANCE if each.exact else 0),
            index_of[each.spectral_type],
        )
        for each in facts
    )
    return [
        (STAR_FACTS, records),
        (SPECTRAL_TYPES, encode_labels((name,) for name in types)),
        (STAR_DESIGNATIONS, encode_labels(each.names for each in facts)),
    ]


def encode_cities(
    cities: Sequence[City], zone_places: Sequence[tuple[str, int, int]]
) -> list[tuple[int, bytes]]:
    regions = list(dict.fromkeys(f"{city.country} {city.region}".rstrip() for city in cities))
    zones = sorted({city.zone for city in cities})
    region_of = {region: index for index, region in enumerate(regions)}
    zone_of = {zone: index for index, zone in enumerate(zones)}
    records = bytearray()
    for city in cities:
        latitude_deg, longitude_deg = float(city.latitude), float(city.longitude)
        if abs(latitude_deg) > 90 or abs(longitude_deg) > 180 or len(city.country) != 2:
            raise ValueError(f"{city} is out of range")
        records += CITY.pack(
            round(latitude_deg * CITY_UNITS_PER_DEGREE),
            round(longitude_deg * CITY_UNITS_PER_DEGREE),
            city.population,
            region_of[f"{city.country} {city.region}".rstrip()],
            zone_of[city.zone],
        )
    return [
        (CITIES, bytes(records)),
        (CITY_NAMES, encode_labels((city.name, *city.other_names) for city in cities)),
        (CITY_REGIONS, encode_labels((region,) for region in regions)),
        (CITY_ZONES, encode_labels((zone,) for zone in zones)),
        (TIME_ZONES, encode_zones(zone_places)),
    ]


def encode_colours(
    start_mag: float, step_mag: float, rows: Sequence[tuple[float, float, float]]
) -> bytes:
    if any(max(row) != 1 for row in rows):
        raise ValueError("each colour row's largest channel must be 1")
    header = COLOURS_HEADER.pack(start_mag, step_mag, len(rows), 0)
    return header + b"".join(COLOUR_ROW.pack(*row) for row in rows)


def encode_ephemeris(earth_moon_mass_ratio: float, series: Sequence[SeriesRecord]) -> bytes:
    if not math.isfinite(earth_moon_mass_ratio):
        raise ValueError(f"{earth_moon_mass_ratio} is not finite")
    parts = [EPHEMERIS_HEADER.pack(earth_moon_mass_ratio, len(series))]
    for record in series:
        coefficients = record.coefficients
        if (
            coefficients.dtype != np.float32
            or coefficients.ndim != 3
            or coefficients.shape[1] != 3
            or 0 in coefficients.shape
            or not np.isfinite(coefficients).all()
            or not math.isfinite(record.start_jd)
            or not math.isfinite(record.interval_days)
            or record.interval_days <= 0
        ):
            raise ValueError(f"series {record.naif_id} is not finite float32 of shape (n, 3, d)")
        parts.append(
            SERIES_HEADER.pack(
                record.naif_id,
                coefficients.shape[2] - 1,
                len(coefficients),
                0,
                record.start_jd,
                record.interval_days,
            )
        )
        parts.append(coefficients.astype("<f4").tobytes())
    return b"".join(parts)


def encode_zones(rows: Sequence[tuple[str, int, int]]) -> bytes:
    names = [name.encode("ascii") for name, _, _ in rows]
    if names != sorted(set(names)):
        raise ValueError("zone names must be strictly ascending")
    if any(not 1 <= len(name) <= 32 or min(name) < 0x21 or max(name) > 0x7E for name in names):
        raise ValueError("zone names must be 1-32 bytes of printable ASCII without spaces")
    return b"".join(
        ZONE.pack(name, _integer(latitude, LATITUDE_ARCSEC), _integer(longitude, LONGITUDE_ARCSEC))
        for name, (_, latitude, longitude) in zip(names, rows, strict=True)
    )


def encode_manifest(lines: Sequence[tuple[str, str]]) -> bytes:
    if any("\n" in key + value for key, value in lines):
        raise ValueError("manifest keys and values must not contain newlines")
    return "".join(f"{key}: {value}\n" for key, value in lines).encode()


def write_pack(
    path: Path, pack_id: str, pack_version: int, sections: Sequence[tuple[int, bytes]]
) -> None:
    pack_id_bytes = pack_id.encode("ascii")
    if len(pack_id_bytes) > 16:
        raise ValueError(f"pack_id {pack_id!r} is longer than 16 bytes")
    body = bytearray()
    toc = bytearray()
    offset = HEADER.size + TOC_ENTRY.size * len(sections)
    for kind, data in sections:
        padding = -(offset + len(body)) % 8
        body += bytes(padding)
        toc += TOC_ENTRY.pack(kind, zlib.crc32(data), offset + len(body), len(data))
        body += data
    header = HEADER.pack(b"SYZP", 0, 9, pack_id_bytes, pack_version, len(sections))
    path.write_bytes(header + toc + body)
