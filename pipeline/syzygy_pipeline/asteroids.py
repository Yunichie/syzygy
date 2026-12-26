import csv
import json
import math
import os
from collections.abc import Callable, Sequence
from concurrent.futures import ProcessPoolExecutor
from dataclasses import dataclass
from functools import partial
from pathlib import Path

import numpy as np
from jplephem.spk import SPK

COUNT = 10_000
START_JD, YEAR_DAYS, YEARS = 2_451_544.5, 365.25, 51
SAMPLES_PER_YEAR = 146
AU_KM = 149_597_870.7
EARTH, MOON, EARTH_MOON = 399, 301, 3
GM_KM3_PER_S2 = {
    10: 132712440041.27942,
    1: 22031.868551400003,
    2: 324858.592,
    EARTH: 398600.43550702266,
    MOON: 4902.8001184575496,
    4: 42828.375815756102,
    5: 126712764.09999998,
    6: 37940584.841799997,
    7: 5794556.3999999985,
    8: 6836527.1005803989,
}
GM = np.array(list(GM_KM3_PER_S2.values())) * 86_400**2 / AU_KM**3
OBLIQUITY_RAD = math.radians(84_381.448 / 3_600)
DEFAULT_G = 0.15
PLUTO_H_MAG = -1.1
PLUTO = 134_340
EARTH_APHELION_AU = 1.017
CHUNK = 100
STEP_SHARE = 0.35
ROUNDS = 12
SETTLED_AU = 1e-15
FIT_ROUNDS = 4
MAX_ERROR_ARCMIN = 5.0
MAX_HORIZONS_ARCMIN = 1.0
BASE_YEAR = 27
CORRECTION_RAD = math.radians(0.1 / 3600)
PULLING = (2, EARTH, 4, 5, 6)
GUIDE_YEARS = 25
MARGIN_SHARE, MARGIN_DEG, MARGIN_MAG = 1.2, 0.1, 0.05
HORIZONS = Path(__file__).parent.parent / "reference" / "horizons-asteroids.csv"

ORDER = 8
POWERS = np.arange(ORDER)
NODES = (np.polynomial.legendre.leggauss(ORDER)[0] + 1) / 2
NODE_SHARES = np.polynomial.legendre.leggauss(ORDER)[1] / 2
TO_POWERS = np.linalg.inv(np.vander(NODES, increasing=True))

COLUMNS = (
    *("number", "name", "epoch_jd", "h_mag", "g"),
    *("a_au", "h", "k", "p", "q", "mean_longitude_rad"),
)

Bodies = Callable[[np.ndarray], np.ndarray]


@dataclass(frozen=True)
class Asteroid:
    number: int
    name: str
    epoch_jd: float
    h_mag: float
    g: float
    elements: tuple[float, ...]


@dataclass(frozen=True)
class StoredOrbits:
    orbits: np.ndarray
    base: np.ndarray
    corrections: np.ndarray
    hidden: np.ndarray
    drift_deg: np.ndarray
    margin_deg: np.ndarray
    margin_mag: np.ndarray


@dataclass(frozen=True)
class YearPull:
    fit: np.ndarray
    first_half: np.ndarray
    second_half: np.ndarray
    factor: np.ndarray


def _velocity_weights(theta: np.ndarray) -> np.ndarray:
    return theta[:, None] ** (POWERS + 1) / (POWERS + 1) @ TO_POWERS


def _position_weights(theta: np.ndarray) -> np.ndarray:
    return theta[:, None] ** (POWERS + 2) / ((POWERS + 1) * (POWERS + 2)) @ TO_POWERS


NODE_WEIGHTS = _position_weights(NODES)


PULL_DAYS = (NODES - 0.5) * YEAR_DAYS
FIRST_HALF = YEAR_DAYS * _velocity_weights(np.array([0.5]))
SINCE_MIDDLE = YEAR_DAYS * _velocity_weights(NODES) - FIRST_HALF
SECOND_HALF = YEAR_DAYS * _velocity_weights(np.ones(1)) - FIRST_HALF


def brightest_reachable_mag(
    h_mag: np.ndarray, perihelion_au: np.ndarray, moid_au: np.ndarray
) -> np.ndarray:
    nearest_au = np.maximum(perihelion_au - EARTH_APHELION_AU, moid_au)
    return h_mag + 5 * np.log10(perihelion_au * nearest_au)


def choose_asteroids(path: Path, count: int = COUNT) -> list[Asteroid]:
    table = json.loads(path.read_bytes())
    rows = [dict(zip(table["fields"], row, strict=True)) for row in table["data"]]
    column = {
        name: np.array([float(row[name]) for row in rows])
        for name in ("epoch", "e", "q", "i", "om", "w", "ma", "H", "moid")
    }
    column["H"][[row["pdes"] == str(PLUTO) for row in rows]] = PLUTO_H_MAG
    brightest = brightest_reachable_mag(column["H"], column["q"], column["moid"])
    a_au = column["q"] / (1 - column["e"])
    node, tilt = np.radians(column["om"]), np.tan(np.radians(column["i"]) / 2)
    perihelion = node + np.radians(column["w"])
    elements = np.stack(
        [
            a_au,
            column["e"] * np.sin(perihelion),
            column["e"] * np.cos(perihelion),
            tilt * np.sin(node),
            tilt * np.cos(node),
            perihelion + np.radians(column["ma"]),
        ],
        axis=1,
    )
    chosen = sorted(np.argsort(brightest, kind="stable")[:count], key=lambda at: column["H"][at])
    return [
        Asteroid(
            int(rows[at]["pdes"]),
            rows[at]["name"] or "",
            float(column["epoch"][at]),
            float(column["H"][at]),
            float(rows[at]["G"] or DEFAULT_G),
            tuple(map(float, elements[at])),
        )
        for at in chosen
    ]


def write_asteroids(asteroids: Sequence[Asteroid], path: Path) -> None:
    with path.open("w", newline="", encoding="utf-8") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(COLUMNS)
        writer.writerows(
            (each.number, each.name, each.epoch_jd, each.h_mag, each.g, *each.elements)
            for each in asteroids
        )


def read_asteroids(path: Path) -> list[Asteroid]:
    with path.open(newline="", encoding="utf-8") as file:
        header, *rows = csv.reader(file)
    if tuple(header) != COLUMNS:
        raise ValueError(f"{path} has other columns")
    return [
        Asteroid(int(number), name, *map(float, values[:3]), tuple(map(float, values[3:])))
        for number, name, *values in rows
    ]


def states(elements: np.ndarray, days: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    a_au, h, k, p, q, mean_longitude = np.moveaxis(np.asarray(elements, float), -1, 0)[..., None]
    e, perihelion = np.hypot(h, k), np.arctan2(h, k)
    motion = np.sqrt(GM[0] / a_au**3)
    mean = np.remainder(mean_longitude - perihelion + motion * days + np.pi, 2 * np.pi) - np.pi
    side, mean = np.sign(mean), np.abs(mean)
    anomaly = np.minimum(np.pi, np.minimum(mean / (1 - e), mean + e))
    for _ in range(50):
        change = (anomaly - e * np.sin(anomaly) - mean) / (1 - e * np.cos(anomaly))
        anomaly = anomaly - change
        if np.abs(change).max() < 1e-14:
            break
    sin_e, cos_e, minor = side * np.sin(anomaly), np.cos(anomaly), np.sqrt(1 - e**2)
    scale = 1 + p**2 + q**2
    f = np.stack([1 - p**2 + q**2, 2 * p * q, -2 * p], axis=-1) / scale[..., None]
    g = np.stack([2 * p * q, 1 + p**2 - q**2, 2 * q], axis=-1) / scale[..., None]
    sin_w, cos_w = np.sin(perihelion)[..., None], np.cos(perihelion)[..., None]
    along, across = cos_w * f + sin_w * g, cos_w * g - sin_w * f
    position = (a_au * (cos_e - e))[..., None] * along + (a_au * minor * sin_e)[..., None] * across
    speed = a_au * motion / (1 - e * cos_e)
    velocity = (speed * minor * cos_e)[..., None] * across - (speed * sin_e)[..., None] * along
    return position, velocity


def elements_of(position: np.ndarray, velocity: np.ndarray) -> np.ndarray:
    def dot(a: np.ndarray, b: np.ndarray) -> np.ndarray:
        return np.sum(a * b, axis=-1)

    spin = np.cross(position, velocity)
    pole = spin / np.linalg.norm(spin, axis=-1, keepdims=True)
    p, q = pole[..., 0] / (1 + pole[..., 2]), -pole[..., 1] / (1 + pole[..., 2])
    scale = (1 + p**2 + q**2)[..., None]
    f = np.stack([1 - p**2 + q**2, 2 * p * q, -2 * p], axis=-1) / scale
    g = np.stack([2 * p * q, 1 + p**2 - q**2, 2 * q], axis=-1) / scale
    distance = np.linalg.norm(position, axis=-1)
    a_au = 1 / (2 / distance - dot(velocity, velocity) / GM[0])
    towards = np.cross(velocity, spin) / GM[0] - position / distance[..., None]
    h, k, x, y = dot(towards, g), dot(towards, f), dot(position, f), dot(position, g)
    minor = np.sqrt(1 - h**2 - k**2)
    b = 1 / (1 + minor)
    cos_f = k + ((1 - k**2 * b) * x - h * k * b * y) / (a_au * minor)
    sin_f = h + ((1 - h**2 * b) * y - h * k * b * x) / (a_au * minor)
    longitude = np.arctan2(sin_f, cos_f) + h * cos_f - k * sin_f
    return np.stack([a_au, h, k, p, q, longitude], axis=-1)


def planets(kernel: SPK) -> Bodies:
    def positions(jd: np.ndarray) -> np.ndarray:
        middle = kernel[0, EARTH_MOON].compute(jd)
        rows = [
            middle + kernel[EARTH_MOON, naif_id].compute(jd)
            if naif_id in (EARTH, MOON)
            else kernel[0, naif_id].compute(jd)
            for naif_id in GM_KM3_PER_S2
        ]
        return np.moveaxis(np.stack(rows), -1, 0) / AU_KM

    return positions


def _step_days(position: np.ndarray, velocity: np.ndarray, jd: float, bodies: Bodies) -> float:
    before, after = bodies(np.array([jd, jd + 0.01]))
    distance = np.linalg.norm(position[:, None] - before, axis=-1)
    speed = np.linalg.norm(velocity[:, None] - (after - before) / 0.01, axis=-1)
    return STEP_SHARE * min((distance**1.5 / np.sqrt(GM)).min(), (distance / speed).min())


def _moved(
    position: np.ndarray,
    velocity: np.ndarray,
    pulls: np.ndarray,
    step: float,
    theta: np.ndarray,
) -> tuple[np.ndarray, np.ndarray]:
    gained = step * np.tensordot(_velocity_weights(theta), pulls, 1)
    pulled = step**2 * np.tensordot(_position_weights(theta), pulls, 1)
    return position + theta[:, None, None] * step * velocity + pulled, velocity + gained


def integrate(
    position: np.ndarray, velocity: np.ndarray, jd: float, times: np.ndarray, bodies: Bodies
) -> tuple[np.ndarray, np.ndarray]:
    def pull(path: np.ndarray, at: np.ndarray) -> np.ndarray:
        apart = at[:, None] - path[:, :, None]
        return np.einsum("tnbx,tnb,b->tnx", apart, np.sum(apart**2, axis=-1) ** -1.5, GM)

    positions, velocities = np.empty((2, len(times), *position.shape))
    done = 0
    while done < len(times):
        step = math.copysign(_step_days(position, velocity, jd, bodies), times[-1] - jd)
        at = bodies(jd + NODES * step)
        drift = position + NODES[:, None, None] * step * velocity
        pulls = pull(drift, at)
        for _ in range(ROUNDS):
            last, pulls = pulls, pull(drift + step**2 * np.tensordot(NODE_WEIGHTS, pulls, 1), at)
            if np.abs(pulls - last).max() * step**2 < SETTLED_AU:
                break
        theta = (times[done:] - jd) / step
        theta = theta[theta <= 1]
        if len(theta):
            inside = slice(done, done + len(theta))
            positions[inside], velocities[inside] = _moved(position, velocity, pulls, step, theta)
            done += len(theta)
        (position,), (velocity,) = _moved(position, velocity, pulls, step, np.ones(1))
        jd += step
    return positions, velocities


def _fit(guess: np.ndarray, days: np.ndarray, path: np.ndarray, earth: np.ndarray) -> np.ndarray:
    weight = 1 / np.linalg.norm(path - earth, axis=-1, keepdims=True)
    scale = np.maximum(np.abs(guess), 0.1) * 1e-6
    elements = guess
    for _ in range(FIT_ROUNDS):
        here = states(elements, days)[0]
        slopes = [
            (states(elements + scale * (np.arange(6) == axis), days)[0] - here)
            / scale[:, axis, None, None]
            for axis in range(6)
        ]
        slope = (np.stack(slopes, axis=-1) * weight[..., None]).reshape(len(guess), -1, 6)
        miss = ((path - here) * weight).reshape(len(guess), -1, 1)
        across = slope.transpose(0, 2, 1)
        elements = elements + np.linalg.solve(across @ slope, across @ miss)[..., 0]
    return elements


def _error_arcmin(
    elements: np.ndarray, days: np.ndarray, path: np.ndarray, earth: np.ndarray
) -> np.ndarray:
    true, stored = path - earth, states(elements, days)[0] - earth
    angle = np.arctan2(
        np.linalg.norm(np.cross(true, stored), axis=-1), np.sum(true * stored, axis=-1)
    )
    return np.degrees(angle.max(axis=-1)) * 60


def validate(asteroids: Sequence[Asteroid], orbits: np.ndarray, kernel_path: Path) -> float:
    index_of = {each.number: index for index, each in enumerate(asteroids)}
    worst_arcmin = 0.0
    with HORIZONS.open(newline="") as file, SPK.open(str(kernel_path)) as kernel:
        bodies = planets(kernel)
        for row in csv.DictReader(file):
            jd = float(row["jd_tdb"])
            year = int((jd - START_JD) // YEAR_DAYS)
            orbit = orbits[year, [index_of[int(row["number"])]]]
            if orbit[0, 0] == 0:
                continue
            days = np.array([jd - START_JD - (year + 0.5) * YEAR_DAYS])
            path = np.array([[[float(row[axis]) for axis in ("x_au", "y_au", "z_au")]]])
            at = bodies(np.array([jd]))[0]
            earth = at[list(GM_KM3_PER_S2).index(EARTH)] - at[0]
            error_arcmin = float(_error_arcmin(orbit, days, path, earth)[0])
            if error_arcmin > MAX_HORIZONS_ARCMIN:
                raise SystemExit(f"asteroid {row['number']} is {error_arcmin:.2f}' off at {jd}")
            worst_arcmin = max(worst_arcmin, error_arcmin)
    return worst_arcmin


def sample_times() -> np.ndarray:
    steps = np.arange(YEARS * SAMPLES_PER_YEAR + 1)
    return START_JD + steps * YEAR_DAYS / SAMPLES_PER_YEAR


def heliocentric_paths(
    asteroids: Sequence[Asteroid], times: np.ndarray, bodies: Bodies
) -> tuple[np.ndarray, np.ndarray]:
    epoch_jd = asteroids[0].epoch_jd
    sun, later = bodies(np.array([epoch_jd - 0.01, epoch_jd + 0.01]))[:, 0]
    sin_tilt, cos_tilt = math.sin(OBLIQUITY_RAD), math.cos(OBLIQUITY_RAD)
    from_ecliptic = np.array([[1, 0, 0], [0, cos_tilt, sin_tilt], [0, -sin_tilt, cos_tilt]])
    position, velocity = (
        value[:, 0] @ from_ecliptic
        for value in states(np.array([each.elements for each in asteroids]), np.zeros(1))
    )
    position = position + (sun + later) / 2
    velocity = velocity + (later - sun) / 0.02
    split = np.searchsorted(times, epoch_jd)
    parts = [
        integrate(position, velocity, epoch_jd, part, bodies)
        for part in (times[:split][::-1], times[split:])
        if len(part)
    ]
    if split:
        parts[0] = tuple(part[::-1] for part in parts[0])
    positions, velocities = (np.concatenate(values) for values in zip(*parts, strict=True))
    before, sun, later = (bodies(times + days)[:, :1] for days in (-0.01, 0, 0.01))
    return positions - sun, velocities - (later - before) / 0.02


def _orbits_of(asteroids: Sequence[Asteroid], kernel_path: Path) -> tuple[np.ndarray, np.ndarray]:
    with SPK.open(str(kernel_path)) as kernel:
        bodies = planets(kernel)
        times = sample_times()
        paths, velocities = heliocentric_paths(asteroids, times, bodies)
        at = bodies(times)
    earth = at[:, list(GM_KM3_PER_S2).index(EARTH)] - at[:, 0]
    return fit_years(times, paths, velocities, earth)


def fit_years(
    times: np.ndarray, paths: np.ndarray, velocities: np.ndarray, earth: np.ndarray
) -> tuple[np.ndarray, np.ndarray]:
    orbits = np.empty((YEARS, paths.shape[1], 6), np.float32)
    errors = np.empty((YEARS, paths.shape[1]))
    for year in range(YEARS):
        inside = slice(year * SAMPLES_PER_YEAR, (year + 1) * SAMPLES_PER_YEAR + 1)
        middle = year * SAMPLES_PER_YEAR + SAMPLES_PER_YEAR // 2
        days, path = times[inside] - times[middle], paths[inside].transpose(1, 0, 2)
        fitted = _fit(elements_of(paths[middle], velocities[middle]), days, path, earth[inside])
        fitted[:, 5] = np.remainder(fitted[:, 5], 2 * np.pi)
        orbits[year] = fitted
        errors[year] = _error_arcmin(orbits[year], days, path, earth[inside])
    orbits[errors > MAX_ERROR_ARCMIN] = 0
    return orbits, errors


def yearly_orbits(
    asteroids: Sequence[Asteroid], kernel_path: Path
) -> tuple[np.ndarray, np.ndarray]:
    def rank(at: int) -> tuple[float, float]:
        a_au, h, k = asteroids[at].elements[:3]
        return asteroids[at].epoch_jd, a_au * (1 - math.hypot(h, k))

    order = sorted(range(len(asteroids)), key=rank)
    chunks: list[list[int]] = []
    for at in order:
        if (
            not chunks
            or len(chunks[-1]) == CHUNK
            or asteroids[chunks[-1][0]].epoch_jd != asteroids[at].epoch_jd
        ):
            chunks.append([])
        chunks[-1].append(at)
    orbits = np.empty((YEARS, len(asteroids), 6), np.float32)
    errors = np.empty((YEARS, len(asteroids)))
    with ProcessPoolExecutor(max(1, (os.cpu_count() or 1) // 2)) as pool:
        work = pool.map(
            partial(_orbits_of, kernel_path=kernel_path),
            [[asteroids[at] for at in chunk] for chunk in chunks],
        )
        for chunk, (chunk_orbits, chunk_errors) in zip(chunks, work, strict=True):
            orbits[:, chunk], errors[:, chunk] = chunk_orbits, chunk_errors
    return orbits, errors


def _partials(elements: np.ndarray, days: np.ndarray) -> tuple[np.ndarray, ...]:
    a, h, k, p, q, _ = np.moveaxis(elements, -1, 0)[..., None]
    f, g, w = _axes(elements)
    position, velocity = states(elements, days)
    (x, y), (u, v) = (
        (np.einsum("ntx,nx->nt", value, f), np.einsum("ntx,nx->nt", value, g))
        for value in (position, velocity)
    )
    motion, minor = np.sqrt(GM[0] / a**3), np.sqrt(1 - h**2 - k**2)
    turn, tilt = 1 / (motion * (1 + minor)), 2 / (1 + p**2 + q**2)
    along, level = 1 / (motion * a * minor), 0 * x
    by_element = [
        [x / a - 1.5 * days / a * u, y / a - 1.5 * days / a * v, level],
        [y * v * along - k * u * turn, -x * v * along - k * v * turn - a, level],
        [y * u * along + h * u * turn - a, -x * u * along + h * v * turn, level],
        [q * y * tilt, -q * x * tilt, -x * tilt],
        [-p * y * tilt, p * x * tilt, y * tilt],
        [u / motion, v / motion, level],
    ]
    slopes = np.moveaxis(np.array(by_element), (0, 1), (-1, -2))
    return position, slopes, np.stack([f, g, w], axis=1)


def _axes(elements: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    p, q = elements[:, 3], elements[:, 4]
    scale = (1 + p**2 + q**2)[:, None]
    f = np.stack([1 - p**2 + q**2, 2 * p * q, -2 * p], axis=-1) / scale
    g = np.stack([2 * p * q, 1 + p**2 - q**2, 2 * q], axis=-1) / scale
    return f, g, np.stack([2 * p, -2 * q, 1 - p**2 - q**2], axis=-1) / scale


def _brackets(elements: np.ndarray) -> np.ndarray:
    a, h, k, p, q, _ = elements.T
    minor, scale = np.sqrt(1 - h**2 - k**2), 1 + p**2 + q**2
    area = np.sqrt(GM[0] * a)
    turn, tilt = minor / (area * (1 + minor)), scale / (2 * area * minor)
    brackets = np.zeros((len(elements), 6, 6))
    for row, column, value in (
        (0, 5, 2 * a / area),
        (1, 2, minor / area),
        (1, 3, k * p * tilt),
        (1, 4, k * q * tilt),
        (1, 5, -h * turn),
        (2, 3, -h * p * tilt),
        (2, 4, -h * q * tilt),
        (2, 5, -k * turn),
        (3, 4, scale * tilt / 2),
        (3, 5, -p * tilt),
        (4, 5, -q * tilt),
    ):
        brackets[:, row, column], brackets[:, column, row] = value, -value
    return brackets


def _pulling(bodies: Bodies, year: int) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
    at = bodies(START_JD + (year + 0.5) * YEAR_DAYS + PULL_DAYS)
    order = list(GM_KM3_PER_S2)
    earth, moon = order.index(EARTH), order.index(MOON)
    masses, places = GM.copy(), at - at[:, :1]
    earth_au = places[:, earth].copy()
    masses[earth] += GM[moon]
    places[:, earth] += (places[:, moon] - earth_au) * GM[moon] / masses[earth]
    chosen = [order.index(naif_id) for naif_id in PULLING]
    masses, places = masses[chosen], places[:, chosen]
    sun = np.einsum("tbx,tb,b->tx", places, np.sum(places**2, axis=-1) ** -1.5, masses)
    return masses, places, sun, earth_au


def _year_pull(elements: np.ndarray, bodies: Bodies, year: int) -> YearPull:
    masses, places, sun, earth = _pulling(bodies, year)
    position, slopes, axes = _partials(elements, PULL_DAYS)
    apart = places - position[:, :, None]
    pull = np.einsum("ntbx,ntb,b->ntx", apart, np.sum(apart**2, axis=-1) ** -1.5, masses) - sun
    work = np.einsum("ntxe,nxy,nty->nte", slopes, axes, pull)
    changes = np.einsum("nef,ntf->nte", _brackets(elements), work)
    weight = NODE_SHARES / np.sum((position - earth) ** 2, axis=-1)
    since = np.einsum("st,nte->nse", SINCE_MIDDLE, changes)
    moved = np.einsum("nsxe,nse->nsx", slopes, since)
    normal = np.einsum("nsxe,nsxf,ns->nef", slopes, slopes, weight)
    across = np.einsum("nsxe,nsx,ns->ne", slopes, moved, weight)
    return YearPull(
        np.linalg.solve(normal, across[..., None])[..., 0],
        (FIRST_HALF @ changes)[:, 0],
        (SECOND_HALF @ changes)[:, 0],
        np.linalg.cholesky(normal),
    )


def _advanced(elements: np.ndarray, years: np.ndarray | int) -> np.ndarray:
    turned = years * YEAR_DAYS * np.sqrt(GM[0] / elements[:, 0] ** 3)
    return np.concatenate([elements[:, :5], (elements[:, 5] + turned)[:, None]], axis=1)


def _base_orbits(orbits: np.ndarray, hidden: np.ndarray) -> np.ndarray:
    away = np.where(hidden, YEARS, np.abs(np.arange(YEARS)[:, None] - BASE_YEAR))
    nearest = away.argmin(axis=0)
    if away.min(axis=0).max() == YEARS:
        raise ValueError("an asteroid is hidden in every year")
    base = orbits[nearest, np.arange(orbits.shape[1])].astype(float)
    return _advanced(base, BASE_YEAR - nearest).astype(np.float32).astype(float)


def store_orbits(orbits: np.ndarray, bodies: Bodies) -> StoredOrbits:
    hidden = orbits[:, :, 0] == 0
    base = _base_orbits(orbits, hidden)
    corrections, stored = np.zeros(orbits.shape, np.int64), np.empty(orbits.shape)
    stored[BASE_YEAR] = base
    for side in (1, -1):
        elements, pull = base, _year_pull(base, bodies, BASE_YEAR)
        for year in range(BASE_YEAR + side, YEARS if side > 0 else -1, side):
            leaving = pull.second_half if side > 0 else -pull.first_half
            edge = _advanced(elements - pull.fit + leaving, side)
            pull = _year_pull(edge, bodies, year)
            entering = pull.first_half if side > 0 else -pull.second_half
            guess = edge + entering + pull.fit
            miss = orbits[year] - guess
            miss[:, 5] = np.remainder(miss[:, 5] + np.pi, 2 * np.pi) - np.pi
            miss[hidden[year]] = 0
            units = np.einsum("nfe,nf->ne", pull.factor, miss) / CORRECTION_RAD
            corrections[year] = np.rint(units)
            change = np.linalg.solve(pull.factor.transpose(0, 2, 1), corrections[year][..., None])
            elements = stored[year] = guess + CORRECTION_RAD * change[..., 0]
    drift_deg = _drift_deg(stored)
    margins = _margins(stored, hidden, drift_deg, bodies)
    stored[hidden] = 0
    return StoredOrbits(stored, base, corrections, hidden, drift_deg, *margins)


def _drift_deg(stored: np.ndarray) -> np.ndarray:
    years = np.arange(YEARS) - BASE_YEAR
    steady = np.stack([_advanced(stored[BASE_YEAR], year)[:, 5] for year in years])
    ahead = np.unwrap(stored[:, :, 5] - steady, axis=0)
    ahead -= np.rint(ahead[BASE_YEAR] / (2 * np.pi)) * 2 * np.pi
    powers = (years / GUIDE_YEARS)[:, None] ** (1, 2)
    fitted = np.linalg.lstsq(powers, np.degrees(ahead), rcond=None)[0].T
    return np.rint(fitted * 100).clip(-32_767, 32_767) / 100


def _margins(
    stored: np.ndarray, hidden: np.ndarray, drift_deg: np.ndarray, bodies: Bodies
) -> tuple[np.ndarray, np.ndarray]:
    times = sample_times()
    places = bodies(times)
    earth = places[:, list(GM_KM3_PER_S2).index(EARTH)] - places[:, 0]
    base = stored[BASE_YEAR]
    motion = np.sqrt(GM[0] / base[:, :1] ** 3)
    margin_deg, margin_mag = np.zeros((2, len(base)))
    for year in range(YEARS):
        inside = slice(year * SAMPLES_PER_YEAR, (year + 1) * SAMPLES_PER_YEAR + 1)
        days = times[inside] - START_JD - (year + 0.5) * YEAR_DAYS
        since = days + (year - BASE_YEAR) * YEAR_DAYS
        share = since / YEAR_DAYS / GUIDE_YEARS
        guide = np.repeat(base[:, None], len(days), axis=1)
        guide[:, :, 5] += motion * since + np.radians(drift_deg @ [share, share**2])
        guided = states(guide.reshape(-1, 6), np.zeros(1))[0].reshape(*guide.shape[:2], 3)
        true = states(stored[year], days)[0]
        angle, fainter = _apart(guided, true, earth[inside])
        shown = ~hidden[year]
        margin_deg[shown] = np.maximum(margin_deg, angle.max(axis=1))[shown]
        margin_mag[shown] = np.maximum(margin_mag, fainter.max(axis=1))[shown]
    margin_deg = np.minimum(margin_deg * MARGIN_SHARE + MARGIN_DEG, 180)
    return margin_deg, margin_mag * MARGIN_SHARE + MARGIN_MAG


def _apart(guided: np.ndarray, true: np.ndarray, earth: np.ndarray) -> tuple[np.ndarray, ...]:
    a, b = guided - earth, true - earth
    angle = np.arctan2(np.linalg.norm(np.cross(a, b), axis=-1), np.sum(a * b, axis=-1))
    product = [
        np.linalg.norm(from_sun, axis=-1) * np.linalg.norm(from_earth, axis=-1)
        for from_sun, from_earth in ((guided, a), (true, b))
    ]
    return np.degrees(angle), 5 * np.log10(product[0] / product[1])
