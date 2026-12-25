from collections import defaultdict
from collections.abc import Sequence

import numpy as np

from syzygy_pipeline.constellations import unit_vectors
from syzygy_pipeline.merge import COINCIDENT_RADIUS_DEG, DUPLICATE_RADIUS_DEG, GAIA_EPOCH, propagate
from syzygy_pipeline.pack import StarRecord, Tile
from syzygy_pipeline.stars import angular_separation_deg

SAME_STAR_MAG = 1.0
SOURCE_IDS_PER_TILE = 2**51
END_OF_GAIA_IDS = 2**63
YEARS = (1900.0, 2101.0)
ABERRATION_MARGIN_RAD = np.radians(30 / 3600)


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


def in_tiles(stars: Sequence[StarRecord]) -> tuple[list[StarRecord], list[Tile]]:
    directions = unit_vectors(*np.array([(star.ra_deg, star.dec_deg) for star in stars]).T)
    from_gaia = np.array([star.source_id < END_OF_GAIA_IDS for star in stars])
    tile_of = np.zeros(len(stars), dtype=int)
    numbers, tile_of[from_gaia] = np.unique(
        [
            star.source_id // SOURCE_IDS_PER_TILE
            for star in stars
            if star.source_id < END_OF_GAIA_IDS
        ],
        return_inverse=True,
    )
    centres = np.zeros((len(numbers), 3))
    np.add.at(centres, tile_of[from_gaia], directions[from_gaia])
    centres /= np.linalg.norm(centres, axis=1)[:, None]
    tile_of[~from_gaia] = np.argmax(directions[~from_gaia] @ centres.T, axis=1)
    radii_rad = np.zeros(len(numbers))
    for year in YEARS:
        places = [
            propagate(
                star.ra_deg,
                star.dec_deg,
                star.pm_ra_cosdec_mas_per_yr,
                star.pm_dec_mas_per_yr,
                GAIA_EPOCH,
                year,
            )
            for star in stars
        ]
        cosines = np.sum(unit_vectors(*np.array(places).T) * centres[tile_of], axis=1)
        np.maximum.at(radii_rad, tile_of, np.arccos(np.clip(cosines, -1, 1)))
    order = sorted(
        range(len(stars)),
        key=lambda i: (tile_of[i], round(stars[i].v_mag * 1000), stars[i].source_id),
    )
    firsts = np.searchsorted(tile_of[order], range(len(numbers)))
    tiles = [
        Tile(tuple(centre), radius_rad + ABERRATION_MARGIN_RAD, int(first))
        for centre, radius_rad, first in zip(centres, radii_rad, firsts, strict=True)
    ]
    return [stars[i] for i in order], tiles
