import re
import struct
import zlib
from collections import Counter
from collections.abc import Sequence
from itertools import pairwise

import numpy as np

from syzygy_pipeline import pack
from syzygy_pipeline.deep_sky import DeepSkyObject
from syzygy_pipeline.prefix_codes import code_lengths, codewords, encode, pack_bits, split

RA_CELLS_PER_S, DEC_CELLS_PER_ARCSEC = 200, 20
RA_CELLS = 86_400 * RA_CELLS_PER_S
DEC_CELLS = 648_000 * DEC_CELLS_PER_ARCSEC
TILE = struct.Struct("<IIIIIhHH2x")
PADDING = bytes(8)
MAGNITUDE_TABLES, SIZE_TABLES = 6, 25
SHORT_ANGLES = 2**8 - 180
COORDINATES = re.compile(r"(.*J)(\d{6}(?:\.?\d{1,2})?)([+-])(\d{6}(?:\.?\d)?)")
FARTHEST_NAME_CELLS = 2_000
SHORT_NUMBER_DIGITS, LONG_NUMBER_DIGITS = 7, 15
SHORT_NUMBER_BYTES, LONG_NUMBER_BYTES = 3, 7
STYLE_BITS = 11
KINDS = 16
OTHER_KIND = KINDS - 1
LONGEST_KIND_CODE = 8
EXACT = 2**15
NO_KIND = 2**16 - 1


def cells_per_band(bands: int) -> np.ndarray:
    height = -(-DEC_CELLS // bands)
    middles = np.radians((np.arange(bands) + 0.5) * 180 / bands - 90)
    square = RA_CELLS / (2 * bands * np.cos(middles))
    widest = 2 ** np.round(np.log2(square * height)).astype(int) // height
    return -(-RA_CELLS // widest)


def _sexagesimal(digits: str, first_end: int) -> tuple[int, int] | None:
    first, minutes, seconds = int(digits[:2]), int(digits[2:4]), int(digits[4:6])
    if first >= first_end or minutes >= 60 or seconds >= 60:
        return None
    parts = 10 ** (len(digits) - 6)
    return ((first * 60 + minutes) * 60 + seconds) * parts + int(digits[6:] or 0), parts


def _read_place(name: str, ra: int, dec: int) -> tuple[str, int, int] | None:
    match = COORDINATES.fullmatch(name)
    is_south = dec < DEC_CELLS // 2
    if match is None or is_south != (match[3] == "-"):
        return None
    ra_named = _sexagesimal(match[2].replace(".", ""), 24)
    dec_named = _sexagesimal(match[4].replace(".", ""), 90)
    if ra_named is None or dec_named is None:
        return None
    ra_unit, dec_unit = RA_CELLS_PER_S // ra_named[1], DEC_CELLS_PER_ARCSEC // dec_named[1]
    turn = RA_CELLS // ra_unit
    from_equator = DEC_CELLS // 2 - 1 - dec if is_south else dec - DEC_CELLS // 2
    ra_apart = ra_named[0] - (ra + ra_unit // 2) // ra_unit
    ra_apart = (ra_apart + turn // 2) % turn - turn // 2
    dec_apart = dec_named[0] - (from_equator + dec_unit // 2) // dec_unit
    if max(abs(ra_apart) * ra_unit, abs(dec_apart) * dec_unit) > FARTHEST_NAME_CELLS:
        return None
    return match[1] + re.sub(r"\d", "#", f"{match[2]}±{match[4]}"), ra_apart, dec_apart


def _read_number(name: str) -> tuple[str, str]:
    prefix, rest = re.fullmatch(r"(\d+(?=[A-Za-z]))?(.*)", name, re.DOTALL).groups()
    digits = "".join(filter(str.isdigit, rest))
    if len(digits) > LONG_NUMBER_DIGITS:
        return name, ""
    return (prefix or "") + re.sub(r"\d", "#", rest), digits


def _by_count(values: Sequence) -> list:
    counts = Counter(values)
    return sorted(counts, key=lambda value: (-counts[value], value))


class Names:
    def __init__(self, names: Sequence[str], ra: np.ndarray, dec: np.ndarray) -> None:
        if set("#±") & set().union(*names):
            raise ValueError("a galaxy name holds a sign that stands for a digit or a sign")
        places = list(map(_read_place, names, ra.tolist(), dec.tolist()))
        numbers = [
            None if place else _read_number(name) for name, place in zip(names, places, strict=True)
        ]
        texts = [(place or number)[0] for place, number in zip(places, numbers, strict=True)]
        self.styles = _by_count(texts)
        if len(self.styles) > 2**STYLE_BITS:
            raise ValueError(f"{len(self.styles)} name styles, at most {2**STYLE_BITS}")
        if not all(map(pack.is_printable, self.styles)):
            raise ValueError("a galaxy name is too long or not printable")
        number_of = {style: number for number, style in enumerate(self.styles)}
        style = np.array([number_of[text] for text in texts])
        is_place = np.array([place is not None for place in places])
        self.is_long = np.array(
            [number is not None and len(number[1]) > SHORT_NUMBER_DIGITS for number in numbers]
        )
        self.is_short = ~is_place & ~self.is_long
        self.numbers = [
            None if number is None else int(number[1] or number_of[number[0]]) for number in numbers
        ]

        apart = np.array([place[1:] if place else (0, 0) for place in places])
        is_exact = is_place & (apart == 0).all(axis=1)
        mostly_exact = np.bincount(style, is_exact) * 2 > np.bincount(style)
        meaning = style + EXACT * (is_exact & mostly_exact[style])
        common = _by_count(meaning.tolist())[:OTHER_KIND]
        self.kind = np.full(len(names), OTHER_KIND)
        for kind, each in enumerate(common):
            self.kind[meaning == each] = kind
        kinds = common + [NO_KIND] * (OTHER_KIND - len(common))
        self.kinds = struct.pack(f"<{OTHER_KIND}H", *kinds)

        is_other = self.kind == OTHER_KIND
        self.words = np.zeros((len(names), 5), dtype=int)
        self.widths = np.zeros((len(names), 5), dtype=int)
        self.words[is_other, 0] = style[is_other]
        self.widths[is_other, 0] = STYLE_BITS
        is_apart = is_place & (is_other | (meaning < EXACT))
        self.tables = b""
        zigzag = np.where(apart < 0, -2 * apart - 1, 2 * apart)[is_apart]
        for axis, columns in enumerate((slice(1, 3), slice(3, 5))):
            tables, words, widths = encode(zigzag[:, axis], self.kind[is_apart], KINDS)
            self.tables += tables
            self.words[is_apart, columns] = words
            self.widths[is_apart, columns] = widths

    def encode_tile(self, rows: slice) -> bytes:
        kinds = self.kind[rows]
        counts = np.bincount(kinds, minlength=KINDS).tolist()
        lengths = np.array(code_lengths(counts, LONGEST_KIND_CODE))
        words = np.array(codewords(lengths.tolist()))
        return pack_bits(lengths, np.full(KINDS, 4)) + pack_bits(
            np.column_stack([words[kinds], self.words[rows]]),
            np.column_stack([lengths[kinds], self.widths[rows]]),
        )

    def encode_numbers(self) -> bytes:
        data = b""
        for is_kept, length in (
            (self.is_short, SHORT_NUMBER_BYTES),
            (self.is_long, LONG_NUMBER_BYTES),
        ):
            rows = np.flatnonzero(is_kept).tolist()
            data += b"".join(self.numbers[row].to_bytes(length, "little") for row in rows)
        return data


def _size_table(sizes: np.ndarray) -> np.ndarray:
    return np.minimum(split(sizes, 3)[0], SIZE_TABLES - 1)


def _encode_sizes(
    major: np.ndarray,
    minor: np.ndarray,
    angle_deg: np.ndarray,
    magnitude: np.ndarray,
    is_brighter: np.ndarray,
) -> tuple[bytes, np.ndarray, np.ndarray]:
    previous = np.roll(major, 1)
    by_magnitude = np.clip(magnitude // 100 - 12, 0, MAGNITUDE_TABLES - 1)
    major_tables, major_words, major_widths = encode(
        np.where(is_brighter, major, previous - major),
        np.where(is_brighter, by_magnitude, MAGNITUDE_TABLES + _size_table(previous)),
        MAGNITUDE_TABLES + SIZE_TABLES,
    )
    minor_tables, minor_words, minor_widths = encode(major - minor, _size_table(major), SIZE_TABLES)
    is_short = angle_deg < SHORT_ANGLES
    return (
        major_tables + minor_tables,
        np.column_stack(
            [major_words, minor_words, np.where(is_short, angle_deg, angle_deg + SHORT_ANGLES)]
        ),
        np.column_stack(
            [
                major_widths,
                np.where((major == 0)[:, None], 0, minor_widths),
                np.where(major == minor, 0, np.where(is_short, 7, 8)),
            ]
        ),
    )


def _integers(values: Sequence[float | None], per_unit: int, limits: tuple[int, int]) -> np.ndarray:
    numbers = np.round([(value or 0) * per_unit for value in values])
    is_kept = (limits[0] <= numbers) & (numbers <= limits[1])
    is_kept |= [value is None for value in values]
    if not is_kept.all():
        raise ValueError(f"{values[np.argmin(is_kept)]} times {per_unit} is outside {limits}")
    return numbers.astype(int)


def encode_galaxies(galaxies: Sequence[DeepSkyObject], bands: int) -> list[tuple[int, bytes]]:
    ra_deg, dec_deg = np.array([(each.ra_deg, each.dec_deg) for each in galaxies]).T
    if not (np.isfinite(ra_deg) & (np.abs(dec_deg) <= 90)).all():
        raise ValueError("a galaxy is not on the sky")
    ra = np.minimum((ra_deg % 360 / 360 * RA_CELLS).astype(int), RA_CELLS - 1)
    dec = np.minimum(((dec_deg + 90) / 180 * DEC_CELLS).astype(int), DEC_CELLS - 1)
    cells = cells_per_band(bands)
    band = dec * bands // DEC_CELLS
    column = ra * cells[band] // RA_CELLS
    tile_of = (np.cumsum(cells) - cells)[band] + column
    height = -(-DEC_CELLS // bands)
    place = (ra + -column * RA_CELLS // cells[band]) * height + dec + -band * DEC_CELLS // bands
    place_bits = np.frexp(-(-RA_CELLS // cells[band]) * height - 1)[1]
    major, minor = (
        _integers(sizes, 100, pack.DEEP_SKY_SIZES)
        for sizes in (
            [each.major_arcmin for each in galaxies],
            [each.minor_arcmin for each in galaxies],
        )
    )
    if (minor > major).any():
        raise ValueError("a galaxy is wider than it is long")
    angles = [each.position_angle_deg for each in galaxies]
    angle_deg = _integers(angles, 1, pack.POSITION_ANGLES)
    if any(angles[row] is None for row in np.flatnonzero(major != minor)):
        raise ValueError("a galaxy that is not round has no angle")
    thousandths = _integers([each.display_mag for each in galaxies], 1_000, pack.I16)
    magnitude = np.round(thousandths / 10).astype(int)

    order = np.lexsort((-major, magnitude, tile_of))
    tile_of, place, place_bits, magnitude = (
        each[order] for each in (tile_of, place, place_bits, magnitude)
    )
    starts_tile = np.diff(tile_of, prepend=-1) > 0
    steps = np.where(starts_tile, 0, np.diff(magnitude, prepend=0))
    size_tables, size_words, size_widths = _encode_sizes(
        *(each[order] for each in (major, minor, angle_deg)),
        magnitude,
        starts_tile | (steps > 0),
    )
    names = Names([galaxies[row].designations[0] for row in order], ra[order], dec[order])
    shorts, longs = (
        np.concatenate([[0], np.cumsum(each)]) for each in (names.is_short, names.is_long)
    )
    index = struct.pack(f"<{bands + 1}H", bands, *cells)
    tiles = bytearray()
    firsts = np.searchsorted(tile_of, np.arange(cells.sum() + 1)).tolist()
    for first, last in pairwise(firsts):
        start, sizes_end = len(tiles), 0
        if first < last:
            rows = slice(first, last)
            tiles += pack_bits(
                np.concatenate([steps[rows] * 0 + 1, place[rows], size_words[rows].ravel()]),
                np.concatenate([steps[rows] + 1, place_bits[rows], size_widths[rows].ravel()]),
            )
            sizes_end = len(tiles) - start
            tiles += names.encode_tile(rows)
        brightest, faintest = magnitude[[first, last - 1]] if first < last else (0, 0)
        index += TILE.pack(
            *(first, start, shorts[first], longs[first], zlib.crc32(tiles[start:])),
            *(brightest, faintest - brightest, sizes_end),
        )
    count = len(galaxies)
    numbers = names.encode_numbers()
    index += TILE.pack(
        *(count, len(tiles), shorts[count], longs[count], zlib.crc32(numbers), 0, 0, 0)
    )
    return [
        (pack.GALAXY_TILES, index),
        (pack.GALAXY_CODES, names.kinds + size_tables + names.tables),
        (pack.GALAXY_NAME_STYLES, "\n".join(names.styles).encode()),
        (pack.GALAXY_NUMBERS, numbers),
        (pack.GALAXIES, bytes(tiles) + PADDING),
    ]
