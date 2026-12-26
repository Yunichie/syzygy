import struct
import zlib
from collections import defaultdict
from collections.abc import Sequence

import numpy as np

from syzygy_pipeline.constellations import unit_vectors
from syzygy_pipeline.merge import (
    COINCIDENT_RADIUS_DEG,
    DUPLICATE_RADIUS_DEG,
    GAIA_EPOCH,
    MAS_PER_DEG,
)
from syzygy_pipeline.pack import (
    FAINT_STARS,
    I16,
    STAR_NUMBER_EXCEPTIONS,
    STAR_NUMBERS,
    TILES,
    StarRecord,
)
from syzygy_pipeline.stars import angular_separation_deg

SAME_STAR_MAG = 1.0
SOURCE_IDS_PER_TILE = 2**51
END_OF_GAIA_IDS = 2**63
YEARS = (1900.0, 2101.0)
ABERRATION_MARGIN_RAD = np.radians(30 / 3600)
TILE = struct.Struct("<3ff3f3fIIHHhhHHHH")
PLACES_PER_AXIS = 2**20
PLACES_PER_MOTION = 32
SMALLEST_WIDTH = 0.06
EDGE_ANGLES = np.radians(np.arange(0, 180, 2))
SMALLEST_CORNER_SINE = 0.2
COLOUR_START_MAG, COLOUR_STEP_MAG, REDDEST_COLOUR, UNKNOWN_COLOUR = -0.4, 0.02, 120, 127
PIXELS_PER_FACE_SIDE, PIXELS_PER_TILE_SIDE = 2**12, 2**8
RUNNING_NUMBER_BITS = 25
EXCEPTION_VALUE_BITS = 18
MOST_STARS_IN_TILE = 2**14
PIXEL_EXCEPTION, NUMBER_EXCEPTION = 2**17, 2**17 + 2**16


def without_core(stars: Sequence[StarRecord], core: Sequence[StarRecord]) -> list[StarRecord]:
    core_ids = {star.source_id for star in core}
    core_hips = {star.hip for star in core} - {None}
    dropped = {star.source_id for star in stars if star.source_id in core_ids}
    dropped |= {star.source_id for star in stars if star.hip in core_hips}
    hips = {star.hip for star in stars}
    bands = defaultdict(list)
    for star in core:
        if star.source_id not in dropped and (star.hip is None or star.hip not in hips):
            bands[round(star.dec_deg)].append(star)
    for star in stars:
        band = round(star.dec_deg)
        if any(
            abs(star.dec_deg - other.dec_deg) <= DUPLICATE_RADIUS_DEG
            and angular_separation_deg(star.ra_deg, star.dec_deg, other.ra_deg, other.dec_deg)
            <= (
                DUPLICATE_RADIUS_DEG
                if abs(star.v_mag - other.v_mag) <= SAME_STAR_MAG
                else COINCIDENT_RADIUS_DEG
            )
            for near in (band - 1, band, band + 1)
            for other in bands.get(near, ())
        ):
            dropped.add(star.source_id)
    return [star for star in stars if star.source_id not in dropped]


def _tile_numbers(ids: np.ndarray, directions: np.ndarray) -> np.ndarray:
    from_gaia = ids < END_OF_GAIA_IDS
    known, tile_of = np.unique(ids[from_gaia] // SOURCE_IDS_PER_TILE, return_inverse=True)
    centres = np.zeros((len(known), 3))
    np.add.at(centres, tile_of, directions[from_gaia])
    centres /= np.linalg.norm(centres, axis=1)[:, None]
    numbers = ids // SOURCE_IDS_PER_TILE
    numbers[~from_gaia] = known[np.argmax(directions[~from_gaia] @ centres.T, axis=1)]
    return numbers.astype(int)


def _motions(stars: Sequence[StarRecord]) -> np.ndarray:
    ra, dec = np.radians([(star.ra_deg, star.dec_deg) for star in stars]).T
    east = np.stack([-np.sin(ra), np.cos(ra), np.zeros(len(ra))], -1)
    north = np.stack([-np.sin(dec) * np.cos(ra), -np.sin(dec) * np.sin(ra), np.cos(dec)], -1)
    pm_ra, pm_dec = (
        np.radians(
            [(star.pm_ra_cosdec_mas_per_yr or 0.0, star.pm_dec_mas_per_yr or 0.0) for star in stars]
        ).T
        / MAS_PER_DEG
    )
    return pm_ra[:, None] * east + pm_dec[:, None] * north


def _plane(directions: np.ndarray) -> np.ndarray:
    centre = directions.mean(axis=0)
    centre /= np.linalg.norm(centre)
    east = np.cross((0.0, 0.0, 1.0), centre)
    east /= np.linalg.norm(east)
    axes = np.stack([east, np.cross(centre, east)])
    flat = directions @ axes.T / (directions @ centre)[:, None]
    normals = np.stack([np.cos(EDGE_ANGLES), np.sin(EDGE_ANGLES)], -1)
    lows, highs = (flat @ normals.T).min(axis=0), (flat @ normals.T).max(axis=0)
    widths = np.maximum(highs - lows, SMALLEST_WIDTH)
    corners = np.abs(np.sin(EDGE_ANGLES[:, None] - EDGE_ANGLES))
    areas = np.outer(widths, widths) / np.where(corners < SMALLEST_CORNER_SINE, 1e-9, corners)
    pair = list(np.unravel_index(np.argmin(areas.round(12)), areas.shape))
    edges = np.linalg.inv(normals[pair]).T @ axes
    middle = (lows + highs)[pair] / 2 @ edges
    steps = widths[pair] / (PLACES_PER_AXIS - 4)
    plane = np.vstack([centre + middle, steps[:, None] * edges])
    plane = (plane / np.linalg.norm(plane[0])).round(20) + 0.0
    return plane.astype("<f4").astype(float)


def _pixels(directions: np.ndarray) -> np.ndarray:
    quarter = np.mod(np.arctan2(directions[:, 1], directions[:, 0]) / (np.pi / 2), 4)
    z = directions[:, 2]
    from_pole = np.sqrt(3 * (1 - np.abs(z)))
    is_polar = from_pole < 1
    middle = np.floor(quarter) + 0.5
    x = np.where(is_polar, middle + (quarter - middle) * from_pole, quarter)
    y = np.where(is_polar, np.copysign(1 - from_pole / 2, z), 0.75 * z)
    rising, falling = (
        np.floor((0.5 + x + side) * PIXELS_PER_FACE_SIDE).astype(int) for side in (y, -y)
    )
    bits = np.arange(PIXELS_PER_TILE_SIDE.bit_length() - 1)
    pair = (rising[:, None] >> bits & 1) | (~falling[:, None] >> bits & 1) << 1
    return (pair << 2 * bits).sum(axis=1)


def _bytes(bits: np.ndarray) -> bytes:
    return _padded(np.packbits(bits, bitorder="little").tobytes())


def _padded(data: bytes) -> bytes:
    return data + bytes(-len(data) % 8)


def _encode_places(
    plane: np.ndarray, directions: np.ndarray, motions: np.ndarray, colours: np.ndarray
) -> tuple[bytes, bytes, np.ndarray]:
    solve = np.linalg.inv(plane)
    scaled, moving = directions @ solve, motions @ solve
    flat = scaled[:, 1:] / scaled[:, :1]
    speeds = (moving[:, 1:] - flat * moving[:, :1]) / scaled[:, :1]
    places = np.rint(flat).astype(int)
    steps = np.rint(speeds * PLACES_PER_MOTION).astype(int)
    if np.abs(places).max() >= PLACES_PER_AXIS // 2 or np.abs(steps).max() > I16[1]:
        raise ValueError("a star is outside its tile or too fast")
    continues = (np.abs(steps + 0.5) > 128).any(axis=1)
    fields = np.column_stack([places % PLACES_PER_AXIS, steps % 256, colours, continues])
    words = (fields.astype("<u8") << np.array([0, 20, 40, 48, 56, 63], dtype="<u8")).sum(axis=1)
    kept = np.column_stack([np.ones(len(places)), places]) @ plane
    kept /= np.linalg.norm(kept, axis=1)[:, None]
    return words.tobytes(), (steps[continues] >> 8).astype("i1").tobytes(), kept


def _encode_numbers(
    tile_number: int, ids: np.ndarray, hips: np.ndarray, places: np.ndarray
) -> tuple[bytes, int, np.ndarray]:
    from_gaia = hips == 0
    pixels = (ids >> 35).astype(int) % 2**16
    centres, runs = (ids >> 32).astype(int) % 8, (ids >> 7).astype(int) % 2**25
    rebuilt = tile_number << 51 | pixels << 35 | centres << 32 | runs << 7
    if ((rebuilt != ids) | (centres > 1))[from_gaia].any():
        raise ValueError(f"tile {tile_number} holds a number that is not from Gaia DR3")
    tails = runs << 1 | centres
    widths = np.arange(max(1, int(tails.max()).bit_length() - 15), 27)
    longer = (tails[from_gaia, None] >> widths > 0).sum(axis=0)
    width = int(widths[np.argmin(from_gaia.sum() * widths + 32 * longer)])
    exceptions = [
        np.column_stack([np.flatnonzero(chosen), values[chosen]])
        for chosen, values in (
            (~from_gaia, hips),
            (from_gaia & (pixels != _pixels(places)), PIXEL_EXCEPTION + pixels),
            (from_gaia & (tails >> width > 0), NUMBER_EXCEPTION + (tails >> width)),
        )
    ]
    positions, values = np.concatenate(exceptions).T
    exceptions = np.sort(positions << EXCEPTION_VALUE_BITS | values).astype("<u4")
    return _bytes(tails[from_gaia, None] >> np.arange(width) & 1), width, exceptions


def encode(stars: Sequence[StarRecord]) -> list[tuple[int, bytes]]:
    ids = np.array([star.source_id for star in stars], dtype=np.uint64)
    hips = np.array([star.hip or 0 for star in stars])
    mmags = np.rint([star.v_mag * 1000 for star in stars]).astype(int)
    centimags = np.rint(mmags / 10).astype(int)
    colours = np.array(
        [
            UNKNOWN_COLOUR
            if star.b_v_mag is None
            else min(
                max(round((star.b_v_mag - COLOUR_START_MAG) / COLOUR_STEP_MAG), 0), REDDEST_COLOUR
            )
            for star in stars
        ]
    )
    directions = unit_vectors(*np.array([(star.ra_deg, star.dec_deg) for star in stars]).T)
    motions = _motions(stars)
    tile_numbers = _tile_numbers(ids, directions)
    order = np.lexsort((ids, mmags, tile_numbers))
    numbers, firsts = np.unique(tile_numbers[order], return_index=True)
    tiles, blocks, number_blocks, all_exceptions = [], [], [], []
    for number, tile in zip(numbers.tolist(), np.split(order, firsts[1:]), strict=True):
        if len(tile) > MOST_STARS_IN_TILE:
            raise ValueError(f"{len(tile)} stars in tile {number}, at most {MOST_STARS_IN_TILE}")
        plane = _plane(directions[tile])
        words, rest, places = _encode_places(plane, directions[tile], motions[tile], colours[tile])
        steps = centimags[tile] - centimags[tile[0]]
        marks = np.zeros(len(tile) + steps[-1], dtype=bool)
        marks[np.arange(len(tile)) + steps] = True
        block = words + _bytes(marks) + _padded(rest)
        number_block, width, exceptions = _encode_numbers(number, ids[tile], hips[tile], places)
        moved = np.stack([places + (year - GAIA_EPOCH) * motions[tile] for year in YEARS])
        cosines = moved @ plane[0] / np.linalg.norm(moved, axis=2)
        radius_rad = np.arccos(min(np.min(cosines), 1)) + ABERRATION_MARGIN_RAD
        tiles.append(
            TILE.pack(
                *plane[0],
                radius_rad,
                *plane[1:].flat,
                zlib.crc32(block),
                zlib.crc32(number_block),
                number,
                len(tile),
                centimags[tile[0]],
                centimags[tile[-1]],
                len(rest) // 2,
                len(exceptions),
                width,
                len(number_block) // 8,
            )
        )
        blocks.append(block)
        number_blocks.append(number_block)
        all_exceptions.append(exceptions.tobytes())
    return [
        (TILES, b"".join(tiles)),
        (FAINT_STARS, b"".join(blocks)),
        (STAR_NUMBERS, b"".join(number_blocks)),
        (STAR_NUMBER_EXCEPTIONS, b"".join(all_exceptions)),
    ]
