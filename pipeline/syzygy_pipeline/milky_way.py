from pathlib import Path

import numpy as np
from PIL import Image

from syzygy_pipeline.colours import linear_srgb_from_teff, teff_from_b_v
from syzygy_pipeline.maps import PLANET, webp
from syzygy_pipeline.merge import FIT_RANGE_MAG

MILKY_WAY = Path(__file__).parent.parent / "reference" / "milky-way.webp"
MILKY_WAY_MAP_ID = 10
ORDER = 7
SIDE = 2**ORDER
CELLS = 12 * SIDE**2
BLUR_DEG = 0.4
BP_ZERO_MAG, RP_ZERO_MAG = 25.3385, 24.7479


def cells_at(ra_deg: np.ndarray, dec_deg: np.ndarray) -> np.ndarray:
    z = np.sin(np.radians(dec_deg))
    turn = ra_deg % 360 / 90
    rising = np.floor(SIDE * (0.5 + turn - 0.75 * z)).astype(int)
    falling = np.floor(SIDE * (0.5 + turn + 0.75 * z)).astype(int)
    base_rising, base_falling = rising >> ORDER, falling >> ORDER
    belt_base = np.where(
        base_rising == base_falling,
        base_rising % 4 + 4,
        np.where(base_rising < base_falling, base_rising % 4, base_falling % 4 + 8),
    )

    quarter = np.minimum(turn.astype(int), 3)
    from_pole = SIDE * np.sqrt(3 * (1 - np.abs(z)))
    along = np.minimum(((turn - quarter) * from_pole).astype(int), SIDE - 1)
    back = np.minimum(((1 - turn + quarter) * from_pole).astype(int), SIDE - 1)

    belt, north = np.abs(z) <= 2 / 3, z >= 0
    base = np.where(belt, belt_base, np.where(north, quarter, quarter + 8))
    x = np.where(belt, falling % SIDE, np.where(north, SIDE - 1 - back, along))
    y = np.where(belt, SIDE - 1 - rising % SIDE, np.where(north, SIDE - 1 - along, back))
    cell = base * SIDE**2
    for bit in range(ORDER):
        cell += (x >> bit & 1) << 2 * bit | (y >> bit & 1) << 2 * bit + 1
    return cell


def read_light(path: Path) -> np.ndarray:
    rows = np.loadtxt(path, delimiter=",", skiprows=1)
    if not np.array_equal(rows[:, 0], np.arange(CELLS)):
        raise ValueError(f"{path} must list cells 0 to {CELLS - 1} in order")
    return rows[:, 2:]


def smoothed(light: np.ndarray) -> np.ndarray:
    width, height = PLANET
    ra = np.radians((np.arange(width) + 0.5) / width * 360 - 180)
    dec = np.radians(90 - (np.arange(height) + 0.5) / height * 180)
    ra, dec = np.meshgrid(ra, dec)
    centre = np.stack([np.cos(dec) * np.cos(ra), np.cos(dec) * np.sin(ra), np.sin(dec)], -1)
    east = np.stack([-np.sin(ra), np.cos(ra), np.zeros_like(ra)], -1)
    north = np.cross(centre, east)
    total, weights = np.zeros((height, width, 3)), 0.0
    for right in range(-2, 3):
        for up in range(-2, 3):
            x, y, z = np.moveaxis(
                centre + np.radians(BLUR_DEG) * (right * east + up * north), -1, 0
            )
            cells = cells_at(
                np.degrees(np.arctan2(y, x)), np.degrees(np.arctan2(z, np.hypot(x, y)))
            )
            weight = np.exp(-(right**2 + up**2) / 2)
            total += weight * light[cells]
            weights += weight
    return total / weights


def picture(light: np.ndarray, b_v_from_bp_rp: tuple[float, float, float, float]) -> np.ndarray:
    g, bp, rp = np.moveaxis(smoothed(light), -1, 0)
    bp_rp = -2.5 * np.log10(bp / rp) + BP_ZERO_MAG - RP_ZERO_MAG
    b_v = np.polynomial.polynomial.polyval(np.clip(bp_rp, *FIT_RANGE_MAG), b_v_from_bp_rp)
    b_v_steps = np.linspace(-0.4, 2, 121)
    table = np.array([linear_srgb_from_teff(teff_from_b_v(step)) for step in b_v_steps])
    colour = np.stack([np.interp(b_v, b_v_steps, channel) for channel in table.T], -1)
    return np.minimum(g / np.percentile(g, 99.9), 1)[..., None] * colour


def encode_picture(linear: np.ndarray) -> bytes:
    srgb = np.where(linear <= 0.0031308, 12.92 * linear, 1.055 * linear ** (1 / 2.4) - 0.055)
    return webp(Image.fromarray(np.rint(srgb * 255).astype(np.uint8)))
