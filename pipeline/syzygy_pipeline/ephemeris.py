import math
from collections.abc import Callable, Sequence
from pathlib import Path

import numpy as np
from jplephem.spk import SPK

from syzygy_pipeline.asteroids import AU_KM, EARTH, GM_KM3_PER_S2, Bodies
from syzygy_pipeline.pack import SeriesRecord

START_JD, END_JD = 2_415_018.5, 2_488_436.5
GRID_STEP_DAYS = 0.173
COARSE_STEP = 64
DEGREES = (7, 9, 11, 13, 15, 17, 19, 23, 27)
INTERVALS_DAYS = tuple(2.0**power for power in range(12))
SEARCH_BUDGET_ARCSEC = 0.5
MOON_SEARCH_BUDGET_ARCSEC = 1.0
EMB_BUDGET_KM = 20.0
FINAL_BUDGET_ARCSEC = 1.0
MOON_FINAL_BUDGET_ARCSEC = 2.0
ARCSEC_RAD = math.pi / 648_000
STEP_ARCSEC = 0.0025
NEAREST_AU = {10: 0.98, 1: 0.55, 2: 0.26, 3: 0.26, 4: 0.37}
NEAREST_AU |= {5: 3.9, 6: 7.9, 7: 17.2, 8: 28.7, 301: 0.00235}
EMB, MOON = 3, 301
ORDER = (10, 1, 2, 3, 4, 5, 6, 7, 8, 301)

Position = Callable[[np.ndarray], np.ndarray]


def _segment_count(interval_days: float) -> int:
    return math.ceil((END_JD - START_JD) / interval_days)


def fit_series(naif_id: int, position: Position, interval_days: float, degree: int) -> SeriesRecord:
    count = _segment_count(interval_days)
    nodes = np.cos(np.pi * (np.arange(degree + 1) + 0.5) / (degree + 1))
    starts = START_JD + interval_days * np.arange(count)
    jd = starts[:, None] + (nodes[None, :] + 1) / 2 * interval_days
    values = position(jd.ravel()).reshape(3, count, degree + 1)
    coefficients = np.polynomial.chebyshev.chebfit(
        nodes, values.transpose(2, 1, 0).reshape(degree + 1, -1), degree
    )
    step_km = STEP_ARCSEC * ARCSEC_RAD * NEAREST_AU[naif_id] * AU_KM
    steps = np.rint(coefficients.reshape(degree + 1, count, 3).transpose(1, 2, 0) / step_km)
    if np.abs(steps).max() >= 2**31:
        raise ValueError(f"a coefficient of {naif_id} does not fit in 32 bits")
    return SeriesRecord(naif_id, START_JD, interval_days, step_km, steps.astype(np.int32))


def evaluate(series: SeriesRecord, jd: np.ndarray) -> np.ndarray:
    coefficients = series.coefficients * series.step_km
    offset = jd - series.start_jd
    index = np.clip((offset // series.interval_days).astype(int), 0, len(coefficients) - 1)
    x = (2 * (offset - index * series.interval_days) / series.interval_days - 1)[:, None]
    current = np.zeros((len(jd), 3))
    previous = np.zeros((len(jd), 3))
    for k in range(coefficients.shape[2] - 1, 0, -1):
        term = coefficients[index, :, k]
        current, previous = 2 * x * current - previous + term, current
    return (x * current - previous + coefficients[index, :, 0]).T


def stored_planets(earth_moon_mass_ratio: float, series: Sequence[SeriesRecord]) -> Bodies:
    def places(jd: np.ndarray) -> np.ndarray:
        at = {record.naif_id: evaluate(record, jd) for record in series}
        at[EARTH] = at[EMB] - at[MOON] / (1 + earth_moon_mass_ratio)
        at[MOON] += at[EARTH]
        return np.stack([at[naif_id] for naif_id in GM_KM3_PER_S2]).transpose(2, 0, 1) / AU_KM

    return places


def max_angle_arcsec(truth: np.ndarray, approx: np.ndarray) -> float:
    cross = np.linalg.norm(np.cross(truth, approx, axis=0), axis=0)
    dot = np.sum(truth * approx, axis=0)
    return float(np.arctan2(cross, dot).max() / ARCSEC_RAD)


def cheapest(
    naif_id: int, position: Position, error: Callable[[SeriesRecord, int], float], budget: float
) -> SeriesRecord:
    by_size = sorted(
        (_segment_count(interval_days) * (degree + 1), -interval_days, degree)
        for degree in DEGREES
        for interval_days in INTERVALS_DAYS
    )
    for _, negative_interval_days, degree in by_size:
        series = fit_series(naif_id, position, -negative_interval_days, degree)
        if error(series, COARSE_STEP) <= budget and error(series, 1) <= budget:
            return series
    raise SystemExit(f"no fit for {naif_id} within {budget}")


def fit_ephemeris(
    kernel_path: Path,
) -> tuple[float, list[SeriesRecord], list[tuple[int, float, int, int, float]]]:
    with SPK.open(str(kernel_path)) as kernel:

        def barycentric(naif_id: int) -> Position:
            return lambda jd: kernel[0, naif_id].compute(jd)

        def moon(jd: np.ndarray) -> np.ndarray:
            return kernel[3, 301].compute(jd) - kernel[3, 399].compute(jd)

        positions = {naif_id: barycentric(naif_id) for naif_id in ORDER if naif_id != MOON}
        positions[MOON] = moon
        grid = np.arange(START_JD, END_JD, GRID_STEP_DAYS)
        ratios = np.linalg.norm(kernel[3, 301].compute(grid), axis=0) / np.linalg.norm(
            kernel[3, 399].compute(grid), axis=0
        )
        ratio = float(np.median(ratios))
        if (ratios.max() - ratios.min()) / ratio > 1e-9:
            raise SystemExit(f"Earth-Moon mass ratio varies: {ratios.min()} to {ratios.max()}")
        truth = {naif_id: position(grid) for naif_id, position in positions.items()}
        earth = truth[EMB] - truth[MOON] / (1 + ratio)

        def search_error(naif_id: int) -> Callable[[SeriesRecord, int], float]:
            def error(series: SeriesRecord, step: int) -> float:
                fitted = evaluate(series, grid[::step])
                known = truth[naif_id][:, ::step]
                if naif_id == EMB:
                    return float(np.linalg.norm(fitted - known, axis=0).max())
                if naif_id == MOON:
                    return max_angle_arcsec(known, fitted)
                return max_angle_arcsec(known - earth[:, ::step], fitted - earth[:, ::step])

            return error

        budgets = {EMB: EMB_BUDGET_KM, MOON: MOON_SEARCH_BUDGET_ARCSEC}
        series = {
            naif_id: cheapest(
                naif_id,
                positions[naif_id],
                search_error(naif_id),
                budgets.get(naif_id, SEARCH_BUDGET_ARCSEC),
            )
            for naif_id in ORDER
        }
        fitted_earth = evaluate(series[EMB], grid) - evaluate(series[MOON], grid) / (1 + ratio)
        report = []
        for naif_id in ORDER:
            fitted = evaluate(series[naif_id], grid)
            if naif_id == EMB:
                error = float(np.linalg.norm(fitted - truth[EMB], axis=0).max())
            elif naif_id == MOON:
                error = max_angle_arcsec(truth[MOON], fitted)
                if error > MOON_FINAL_BUDGET_ARCSEC:
                    raise SystemExit(f"Moon misses {MOON_FINAL_BUDGET_ARCSEC}″: {error}″")
            else:
                error = max_angle_arcsec(truth[naif_id] - earth, fitted - fitted_earth)
                if error > FINAL_BUDGET_ARCSEC:
                    raise SystemExit(f"{naif_id} misses {FINAL_BUDGET_ARCSEC}″: {error}″")
            chosen = series[naif_id]
            report.append(
                (
                    naif_id,
                    chosen.interval_days,
                    chosen.coefficients.shape[2] - 1,
                    chosen.coefficients.nbytes,
                    error,
                )
            )
        return ratio, [series[naif_id] for naif_id in ORDER], report
