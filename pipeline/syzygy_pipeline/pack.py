import math
import operator
import struct
import unicodedata
import zlib
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from datetime import datetime, timedelta
from decimal import Decimal
from pathlib import Path

import numpy as np

from syzygy_pipeline.asteroids import BASE_YEAR, YEARS, Asteroid, StoredOrbits
from syzygy_pipeline.cities import City
from syzygy_pipeline.constellations import BoundaryRow
from syzygy_pipeline.deep_sky import B_BAND, GALAXY, GALAXY_B_V, NO_BAND, DeepSkyObject
from syzygy_pipeline.satellites import Satellite
from syzygy_pipeline.showers import MeteorShower

MANIFEST, STARS, STAR_COLOURS, EPHEMERIS, TIME_ZONES = 1, 2, 3, 4, 5
DESIGNATIONS, NAMES, CONSTELLATION_LINES = 6, 7, 8
CONSTELLATIONS, CONSTELLATION_BOUNDARIES, NICKNAMES = 9, 10, 11
METEOR_SHOWERS, BODY_MAPS = 12, 13
DEEP_SKY, DEEP_SKY_DESIGNATIONS = 14, 15
STAR_FACTS, SPECTRAL_TYPES, STAR_DESIGNATIONS = 16, 17, 18
CITIES, CITY_NAMES, CITY_REGIONS, CITY_ZONES = 19, 20, 21, 22
TILES, STAR_NUMBERS, FAINT_STARS = 23, 24, 25
ASTEROIDS, ASTEROID_ORBITS, ASTEROID_NAMES = 26, 27, 28
GALAXY_TILES, GALAXIES, GALAXY_NUMBERS = 29, 30, 31
GALAXY_NAME_STYLES, STAR_NUMBER_EXCEPTIONS, GALAXY_CODES = 32, 33, 34
ASTEROID_CORRECTIONS, ASTEROID_GAPS = 35, 36
SATELLITES, SATELLITE_NAMES = 37, 38
HIPPARCOS, TYCHO2, GAIA_DR3 = 1, 2, 3
UNKNOWN_B_V = UNKNOWN_MAG = -32768
UNKNOWN_ANGLE = 255

HEADER = struct.Struct("<4sHH16sII")
TOC_ENTRY = struct.Struct("<IIQQ")
TABLE_HEADER = struct.Struct("<IIII")
ROWS_PER_BLOCK = (32, 64, 128, 256, 512, 4096)
COLOURS_HEADER = struct.Struct("<ffII")
COLOUR_ROW = struct.Struct("<fff")
EPHEMERIS_HEADER = struct.Struct("<dI4x")
SERIES_HEADER = struct.Struct("<I4xddd")
ZONE = struct.Struct("<32sii")
LONG_DESIGNATION = struct.Struct("<Q")
LINE = struct.Struct("<IIB3x")
CONSTELLATION = struct.Struct("<4s24sIi")
BOUNDARY = struct.Struct("<IIhBx")
METEOR_SHOWER = struct.Struct("<24sIiIH2x")
MAPS_HEADER = struct.Struct("<I4x")
MAP_ENTRY = struct.Struct("<II")
ASTEROID = struct.Struct("<Ihh")
ASTEROID_ORBIT = struct.Struct("<6f2h2HI")
ASTEROID_GAP = struct.Struct("<HH")
LOW_BITS_WIDTH = 4
CITY_UNITS_PER_DEGREE = 100_000
SATELLITE_EPOCH = datetime(2000, 1, 1)
ELEMENT_UNITS = (10**8, 10**8, 10**4, 10**4, 10**4, 10**4)
MAX_MAPS, MAX_MAP_BYTES = 16, 2**20
MAX_NAME_BYTES = 64
FULL_TURN = 2**32
I16, I32 = (-(2**15), 2**15 - 1), (-(2**31), 2**31 - 1)
LATITUDE_ARCSEC, LONGITUDE_ARCSEC = (-324_000, 324_000), (-648_000, 648_000)
HOURLY_RATES = (1, 2**16 - 1)
DEEP_SKY_SIZES, DEEP_SKY_KINDS, POSITION_ANGLES = (1, 2**16 - 1), (1, 10), (0, 179)
HD_NUMBERS, SAO_NUMBERS, HR_NUMBERS = (0, 359_083), (0, 258_997), (0, 9_110)
PLACE_UNITS = 25_920_000
GALAXY_B_V_CMAG = round(GALAXY_B_V * 100)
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
    step_km: float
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


def _b_v(star: StarRecord) -> int:
    if star.b_v_mag is None:
        return UNKNOWN_B_V
    return _integer(star.b_v_mag * 1000, (UNKNOWN_B_V + 1, I16[1]))


def encode_table(rows: Sequence[Sequence[int]] | np.ndarray) -> bytes:
    table = np.asarray(rows, np.int64)
    if table.size == 0:
        return TABLE_HEADER.pack(0, 1, 0, 0)
    if table.ndim != 2 or table.min() < I32[0] or table.max() > I32[1]:
        raise ValueError("a table needs rows of equally many 32-bit integers")
    return min((_encode_blocks(table, size) for size in ROWS_PER_BLOCK), key=len)


def _encode_blocks(table: np.ndarray, rows_per_block: int) -> bytes:
    firsts = np.arange(0, len(table), rows_per_block)
    lows = np.minimum.reduceat(table, firsts)
    spans = np.maximum.reduceat(table, firsts) - lows
    widths = sum((spans >> place > 0).astype(np.uint8) for place in range(32))
    lowest = lows + spans - (1 << widths.astype(np.int64)) + 1
    for block in range(1, len(lows)):
        lows[block] = np.clip(lows[block - 1], lowest[block], lows[block])
    block_of = np.arange(len(table)) // rows_per_block
    counts = np.diff(np.append(firsts, len(table)))
    ends = np.cumsum(counts * widths.sum(axis=1))
    layout = [("start", "<u4"), ("lows", "<i4", lows.shape[1:]), ("widths", "u1", lows.shape[1:])]
    blocks = np.zeros(len(firsts), layout)
    blocks["start"][1:], blocks["lows"], blocks["widths"] = ends[:-1], lows, widths
    data = _pack_bits((table - lows[block_of]).ravel(), widths[block_of].ravel())
    header = TABLE_HEADER.pack(len(table), rows_per_block, table.shape[1], len(data))
    return header + blocks.tobytes() + data


def _star_row(star: StarRecord) -> tuple[int, ...]:
    ra, dec = _direction(star.ra_deg, star.dec_deg)
    return (
        ra if ra <= I32[1] else ra - FULL_TURN,
        dec,
        _integer((star.pm_ra_cosdec_mas_per_yr or 0) * 100, I32),
        _integer((star.pm_dec_mas_per_yr or 0) * 100, I32),
        _integer(star.v_mag * 1000, I16),
        _b_v(star),
    )


def encode_stars(stars: Iterable[StarRecord]) -> bytes:
    return encode_table([_star_row(star) for star in core_order(stars)])


def encode_asteroids(
    asteroids: Sequence[Asteroid], stored: StoredOrbits
) -> list[tuple[int, bytes]]:
    records = b"".join(
        ASTEROID.pack(each.number, _thousandths(each.h_mag), _thousandths(each.g))
        for each in asteroids
    )
    if stored.orbits.shape != (YEARS, len(asteroids), 6) or not np.isfinite(stored.orbits).all():
        raise ValueError("every asteroid needs six finite elements for each year")
    corrections, starts = _encode_corrections(stored.corrections)
    orbits = b"".join(
        ASTEROID_ORBIT.pack(
            *stored.base[index],
            *(round(turn * 100) for turn in stored.drift_deg[index]),
            math.ceil(stored.margin_deg[index] * 100),
            math.ceil(stored.margin_mag[index] * 1000),
            start,
        )
        for index, start in enumerate(starts)
    )
    gaps = b"".join(ASTEROID_GAP.pack(*gap) for gap in np.argwhere(stored.hidden.T).tolist())
    return [
        (ASTEROIDS, records),
        (ASTEROID_ORBITS, orbits),
        (ASTEROID_CORRECTIONS, corrections),
        (ASTEROID_GAPS, gaps),
        (ASTEROID_NAMES, encode_labels((each.name,) if each.name else () for each in asteroids)),
    ]


def _whole(value: Decimal) -> int:
    if value != value.to_integral_value():
        raise ValueError(f"{value} would be rounded")
    return int(value)


def _satellite_row(satellite: Satellite) -> tuple[int, ...]:
    minute, rest = divmod(satellite.epoch - SATELLITE_EPOCH, timedelta(minutes=1))
    drag_scale = -int(satellite.drag.as_tuple().exponent)
    return (
        satellite.number,
        minute,
        rest // timedelta(microseconds=1),
        *map(_whole, map(operator.mul, satellite.elements, ELEMENT_UNITS)),
        _whole(satellite.drag.scaleb(drag_scale)),
        drag_scale,
        satellite.launch_year * 1000 + satellite.launch_number,
        _integer(satellite.standard_mag * 100, I16),
        satellite.kind * 2 + satellite.is_bright,
    )


def encode_satellites(satellites: Sequence[Satellite]) -> list[tuple[int, bytes]]:
    return [
        (SATELLITES, encode_table([_satellite_row(each) for each in satellites])),
        (SATELLITE_NAMES, encode_labels([each.name] for each in satellites)),
    ]


def _encode_corrections(corrections: np.ndarray) -> tuple[bytes, list[int]]:
    walked = np.r_[BASE_YEAR + 1 : YEARS, BASE_YEAR - 1 : -1 : -1]
    values = corrections[walked].transpose(1, 0, 2)
    folded = np.where(values < 0, -2 * values - 1, 2 * values)
    costs = [((folded >> low) + low).sum(axis=1) for low in range(2**LOW_BITS_WIDTH)]
    low = np.argmin(costs, axis=0)
    low_of = np.broadcast_to(low[:, None], folded.shape)
    ones = np.ones_like(folded)
    fields = np.stack([0 * folded, ones, folded & (1 << low_of) - 1], axis=-1)
    widths = np.stack([folded >> low_of, ones, low_of], axis=-1)
    count = len(folded)
    fields = np.concatenate([low, fields.reshape(count, -1)], axis=1)
    widths = np.concatenate([np.full_like(low, LOW_BITS_WIDTH), widths.reshape(count, -1)], axis=1)
    starts = np.cumsum(widths.sum(axis=1)) - widths.sum(axis=1)
    return _pack_bits(fields.ravel(), widths.ravel()), starts.tolist()


def _pack_bits(values: np.ndarray, widths: np.ndarray) -> bytes:
    ends = np.cumsum(widths)
    begins = ends - widths
    bits = np.zeros(ends[-1], np.uint8)
    for place in range(int(values.max()).bit_length()):
        here = widths > place
        bits[begins[here] + place] = values[here] >> place & 1
    return np.packbits(bits, bitorder="little").tobytes()


def tycho_number(tyc: str) -> int:
    region, number, component = map(int, tyc.split("-"))
    if not (1 <= region <= 9_537 and 1 <= number <= 65_535 and 1 <= component <= 9):
        raise ValueError(f"TYC {tyc} is outside the Tycho-2 ranges")
    return region * 1_000_000 + number * 10 + component


def encode_designations(stars: Iterable[StarRecord]) -> bytes:
    rows, long = [], bytearray()
    for star in core_order(stars):
        if star.hip is not None:
            rows.append((HIPPARCOS, _integer(star.hip, HIP_NUMBERS)))
            continue
        is_tycho = star.tyc is not None
        rows.append((TYCHO2 if is_tycho else GAIA_DR3, len(long) // LONG_DESIGNATION.size))
        long += LONG_DESIGNATION.pack(
            tycho_number(star.tyc) if is_tycho else _integer(star.source_id, GAIA_DR3_IDS)
        )
    return encode_table(rows) + long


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
        entries.append((index, len(blob), len(data)))
        blob += data
    return encode_table(entries) + blob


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


def _deep_sky_sizes(each: DeepSkyObject) -> tuple[int, int]:
    major, minor = (
        0 if size is None else _integer(size * 100, DEEP_SKY_SIZES)
        for size in (each.major_arcmin, each.minor_arcmin)
    )
    if minor > major:
        raise ValueError(f"{each.designations[0]} is wider than it is long")
    return major, minor


def _position_angle(each: DeepSkyObject) -> int:
    angle = each.position_angle_deg
    return UNKNOWN_ANGLE if angle is None else _integer(angle, POSITION_ANGLES)


def _deep_sky_row(each: DeepSkyObject) -> tuple[int, ...]:
    display_cmag = _integer(each.display_mag * 100, I16)
    fainter_cmag = GALAXY_B_V_CMAG if (each.kind, each.band) == (GALAXY, B_BAND) else 0
    if each.mag is not None and _integer(each.mag * 100, I16) != display_cmag + fainter_cmag:
        raise ValueError(f"{each.designations[0]} is drawn at an unexpected magnitude")
    if (each.mag is None) != (each.band == NO_BAND):
        raise ValueError(f"{each.designations[0]} has a magnitude or a band, not both")
    return (
        _integer(each.ra_deg / 360 * PLACE_UNITS, (0, PLACE_UNITS)) % PLACE_UNITS,
        _integer(each.dec_deg / 360 * PLACE_UNITS, (-PLACE_UNITS // 4, PLACE_UNITS // 4)),
        *_deep_sky_sizes(each),
        display_cmag,
        _integer(each.kind, DEEP_SKY_KINDS),
        each.band,
        _position_angle(each),
    )


def encode_deep_sky(objects: Iterable[DeepSkyObject]) -> bytes:
    return encode_table([_deep_sky_row(each) for each in objects])


def encode_labels(rows: Iterable[Sequence[str]]) -> bytes:
    return _encode_name_entries((index, name) for index, row in enumerate(rows) for name in row)


def _float_bits(value: float) -> int:
    if not 0 <= value < math.inf:
        raise ValueError(f"{value} is negative or not finite")
    return int.from_bytes(struct.pack("<f", value), "little")


def encode_star_facts(facts: Sequence[StarFacts]) -> list[tuple[int, bytes]]:
    types = sorted({each.spectral_type for each in facts} - {""})
    index_of = {"": 0} | {name: index for index, name in enumerate(types, 1)}
    tables = [
        [(_integer(each.hd, HD_NUMBERS),) for each in facts],
        [(_integer(each.sao, SAO_NUMBERS),) for each in facts],
        [(_integer(each.hr, HR_NUMBERS),) for each in facts],
        [
            (_float_bits(each.distance_ly), int(each.exact), index_of[each.spectral_type])
            for each in facts
        ],
    ]
    return [
        (STAR_FACTS, b"".join(map(encode_table, tables))),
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
    rows = []
    for city in cities:
        latitude_deg, longitude_deg = float(city.latitude), float(city.longitude)
        if abs(latitude_deg) > 90 or abs(longitude_deg) > 180 or len(city.country) != 2:
            raise ValueError(f"{city} is out of range")
        rows.append(
            (
                round(latitude_deg * CITY_UNITS_PER_DEGREE),
                round(longitude_deg * CITY_UNITS_PER_DEGREE),
                city.population,
                region_of[f"{city.country} {city.region}".rstrip()],
                zone_of[city.zone],
            )
        )
    return [
        (CITIES, encode_table(rows)),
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
            coefficients.dtype != np.int32
            or coefficients.ndim != 3
            or coefficients.shape[1] != 3
            or 0 in coefficients.shape
            or not math.isfinite(record.start_jd)
            or not 0 < record.interval_days < math.inf
            or not 0 < record.step_km < math.inf
        ):
            raise ValueError(f"series {record.naif_id} is not int32 of shape (n, 3, d)")
        parts.append(
            SERIES_HEADER.pack(
                record.naif_id, record.start_jd, record.interval_days, record.step_km
            )
        )
        parts.append(encode_table(coefficients.reshape(len(coefficients), -1)))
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
