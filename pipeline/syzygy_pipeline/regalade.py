import hashlib
import re
from collections.abc import Mapping, Sequence
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

from syzygy_pipeline.constellations import unit_vectors
from syzygy_pipeline.deep_sky import GALAXY, KINDS, V_BAND, DeepSkyObject
from syzygy_pipeline.faint import ABERRATION_MARGIN_RAD
from syzygy_pipeline.fetch import get_range, save
from syzygy_pipeline.pack import Tile

ROW = np.dtype(
    {
        "names": ["name", "ra_deg", "dec_deg", "major", "minor", "angle_deg", "shape_from"]
        + ["g_mag", "r_mag", "mag_from", "unreliable"],
        "formats": ["S31", ">f4", ">f4", ">f4", ">f4", ">f4", ">i4", ">f4", ">f4", ">i4", "u1"],
        "offsets": [0, 31, 35, 79, 83, 87, 91, 99, 103, 123, 143],
        "itemsize": 162,
    }
)
KEPT = np.dtype([(name, ROW[name].newbyteorder("<")) for name in ROW.names])
DOWNLOADS_AT_ONCE = 4
KEPT_V_MAG = 18.1
HECATE_MAG, GLADE_MAG = 5, 7
MADE_UP_HALF_LENGTH_ARCSEC = 3.0
SAME_GALAXY_ARCSEC = 10.0
TWIN_ARCSEC, TWIN_OF_EQUAL_LIGHT_ARCSEC = 5.0, 10.0
HIDES_GALAXIES = {KINDS[code] for code in ("G", "PN", "GCl")}
STRETCH = 1.3
THINNEST_ARCMIN = 0.01
LARGE_ARCMIN = 1.0
BANDS = 49


def visual_mag(g_mag: np.ndarray, r_mag: np.ndarray) -> np.ndarray:
    return g_mag - 0.59 * (g_mag - r_mag) - 0.01


def _bright(data: bytes) -> bytes:
    rows = np.frombuffer(data, ROW)
    v_mag = visual_mag(rows["g_mag"], rows["r_mag"])
    return rows[v_mag <= KEPT_V_MAG].astype(KEPT).tobytes()


def download(source: Mapping[str, str], cache_dir: Path) -> np.ndarray:
    path = cache_dir / source["file"]
    if not path.exists():
        firsts = np.linspace(0, source["rows"], source["parts"] + 1, dtype=int).tolist()

        def read_part(part: int) -> bytes:
            part_path = cache_dir / f"{source['file']}-parts" / f"{part}"
            if not part_path.exists():
                first, last = firsts[part], firsts[part + 1]
                start = source["first_row_at"] + first * ROW.itemsize
                data = get_range(source["url"], start, (last - first) * ROW.itemsize)
                save(part_path, _bright(data))
            return part_path.read_bytes()

        with ThreadPoolExecutor(DOWNLOADS_AT_ONCE) as pool:
            save(path, b"".join(pool.map(read_part, range(source["parts"]))))
    data = path.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != source["sha256"]:
        raise SystemExit(
            f"{path}: sha256 {digest} does not match pinned {source['sha256']!r};"
            f" delete it and {path}-parts to download it again"
        )
    return np.frombuffer(data, KEPT)


def tidy_name(raw: str) -> str:
    name = " ".join(raw.split()).removeprefix("NAME ")
    if " " not in name:
        name = re.sub(r"^(\d?[A-Za-z]+?)((?:[BJ](?=\d))?[-+]?\d)", r"\1 \2", name)
    name = re.sub(r"^([A-Z]+) 0+(?=\d+$)", r"\1 ", name)
    return re.sub(r"^LEDA (?=\d+$)", "PGC ", name)


def _in_openngc(ra_deg: np.ndarray, dec_deg: np.ndarray, openngc: Sequence[DeepSkyObject]) -> set:
    by_dec = np.argsort(dec_deg, kind="stable")
    sorted_dec = dec_deg[by_dec]
    directions = unit_vectors(ra_deg, dec_deg)
    found = set()
    for each in openngc:
        half_arcsec = 30 * (each.major_arcmin or 0)
        reach_arcsec = max(half_arcsec, SAME_GALAXY_ARCSEC)
        band_deg = reach_arcsec / 3600
        low, high = np.searchsorted(sorted_dec, [each.dec_deg - band_deg, each.dec_deg + band_deg])
        near = by_dec[low:high]
        ra, dec = np.radians(each.ra_deg), np.radians(each.dec_deg)
        east = np.array([-np.sin(ra), np.cos(ra), 0])
        north = np.array([-np.sin(dec) * np.cos(ra), -np.sin(dec) * np.sin(ra), np.cos(dec)])
        forward = directions[near] @ unit_vectors(each.ra_deg, each.dec_deg) > 0
        x = np.degrees(directions[near] @ east) * 3600
        y = np.degrees(directions[near] @ north) * 3600
        inside = np.hypot(x, y) <= SAME_GALAXY_ARCSEC
        if half_arcsec > 30 * LARGE_ARCMIN:
            angle = np.radians(each.position_angle_deg or 0)
            along = x * np.sin(angle) + y * np.cos(angle)
            across = x * np.cos(angle) - y * np.sin(angle)
            ratio = (each.minor_arcmin or each.major_arcmin) / each.major_arcmin
            inside |= np.hypot(along, across / ratio) <= half_arcsec
        found.update(near[inside & forward].tolist())
    return found


def _twins(ra_deg: np.ndarray, dec_deg: np.ndarray, light: np.ndarray) -> np.ndarray:
    by_dec = np.argsort(dec_deg, kind="stable")
    ra, dec = ra_deg[by_dec], dec_deg[by_dec]
    light = light[by_dec]
    twins = []
    for shift in range(1, len(dec)):
        dec_apart = dec[shift:] - dec[:-shift]
        if dec_apart.min() > TWIN_OF_EQUAL_LIGHT_ARCSEC / 3600:
            break
        ra_apart = (ra[shift:] - ra[:-shift] + 180) % 360 - 180
        apart = np.hypot(dec_apart, ra_apart * np.cos(np.radians(dec[shift:])))
        same_light = light[shift:] == light[:-shift]
        limit = np.where(same_light, TWIN_OF_EQUAL_LIGHT_ARCSEC, TWIN_ARCSEC)
        close = apart * 3600 <= limit
        twins.append(np.maximum(by_dec[shift:][close], by_dec[:-shift][close]))
    return np.concatenate(twins) if twins else np.empty(0, dtype=int)


def _galaxy(row: np.void, name: str, v_mag: float) -> DeepSkyObject:
    major, minor = (float(row[name]) / 30 / STRETCH for name in ("major", "minor"))
    known = row["major"] > MADE_UP_HALF_LENGTH_ARCSEC and minor >= THINNEST_ARCMIN
    return DeepSkyObject(
        ra_deg=float(row["ra_deg"]),
        dec_deg=float(row["dec_deg"]),
        kind=GALAXY,
        major_arcmin=major if known else None,
        minor_arcmin=min(major, minor) if known else None,
        position_angle_deg=round(float(row["angle_deg"])) % 180 if known else None,
        mag=v_mag,
        band=V_BAND,
        display_mag=v_mag,
        designations=(name,),
        names=(),
        constellation="",
    )


def choose(rows: np.ndarray, openngc: Sequence[DeepSkyObject], count: int) -> list[DeepSkyObject]:
    rows = rows[(rows["unreliable"] == 0) & ~np.isin(rows["mag_from"], (HECATE_MAG, GLADE_MAG))]
    v_mag = visual_mag(rows["g_mag"].astype(float), rows["r_mag"].astype(float)).round(3)
    order = np.argsort(v_mag, kind="stable")
    rows, v_mag = rows[order], v_mag[order]
    names = [tidy_name(name.decode("ascii")) for name in rows["name"].tolist()]
    ra_deg, dec_deg = rows["ra_deg"].astype(float), rows["dec_deg"].astype(float)
    _, firsts = np.unique(names, return_index=True)
    kept = np.zeros(len(rows), dtype=bool)
    kept[firsts] = True
    taken = {name for each in openngc for name in each.designations}
    kept[[index for index, name in enumerate(names) if name in taken]] = False
    kept[_twins(ra_deg, dec_deg, rows[["g_mag", "r_mag"]])] = False
    hiding = [each for each in openngc if each.kind in HIDES_GALAXIES]
    kept[list(_in_openngc(ra_deg, dec_deg, hiding))] = False
    return [
        _galaxy(rows[index], names[index], float(v_mag[index]))
        for index in np.flatnonzero(kept)[:count]
    ]


def in_tiles(galaxies: Sequence[DeepSkyObject]) -> tuple[list[DeepSkyObject], list[Tile]]:
    ra_deg, dec_deg = np.array([(each.ra_deg, each.dec_deg) for each in galaxies]).T
    bands = np.minimum(((dec_deg + 90) / 180 * BANDS).astype(int), BANDS - 1)
    middles = np.radians((np.arange(BANDS) + 0.5) * 180 / BANDS - 90)
    cells = np.ceil(2 * BANDS * np.cos(middles)).astype(int)
    cell = (ra_deg % 360 / 360 * cells[bands]).astype(int)
    _, tile_of = np.unique((np.cumsum(cells) - cells)[bands] + cell, return_inverse=True)
    directions = unit_vectors(ra_deg, dec_deg)
    centres = np.zeros((tile_of.max() + 1, 3))
    np.add.at(centres, tile_of, directions)
    centres /= np.linalg.norm(centres, axis=1)[:, None]
    radii_rad = np.zeros(len(centres))
    cosines = np.clip(np.sum(directions * centres[tile_of], axis=1), -1, 1)
    np.maximum.at(radii_rad, tile_of, np.arccos(cosines))
    order = np.lexsort(([each.display_mag for each in galaxies], tile_of))
    firsts = np.searchsorted(tile_of[order], range(len(centres)))
    tiles = [
        Tile(tuple(centre), radius_rad + ABERRATION_MARGIN_RAD, int(first))
        for centre, radius_rad, first in zip(centres, radii_rad, firsts, strict=True)
    ]
    return [galaxies[index] for index in order], tiles
