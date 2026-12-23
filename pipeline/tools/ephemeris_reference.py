import argparse
import csv
import warnings
from collections.abc import Callable, Sequence
from functools import partial
from itertools import combinations
from pathlib import Path

import astropy.units as u
import erfa
import numpy as np
from astropy.constants import c
from astropy.coordinates import (
    TETE,
    AltAz,
    CartesianRepresentation,
    EarthLocation,
    GeocentricMeanEcliptic,
    HADec,
    SkyCoord,
    get_body,
    get_body_barycentric,
    solar_system_ephemeris,
)
from astropy.time import Time
from astropy.utils import iers
from astropy.utils.exceptions import AstropyWarning
from jplephem.spk import SPK

YEARS = range(1900, 2101, 10)
TT_MINUS_UT1_DAYS = 69.184 / 86_400.0
CASES = ("1975-06-01T00:00", "2000-01-01T12:00", "2026-12-12T20:00", "2090-03-15T03:30")
OBSERVERS = ((51.4769, -0.0005), (-33.8568, 151.2153))
BODIES = (
    "sun",
    "mercury",
    "venus",
    "mars",
    "jupiter",
    "saturn",
    "uranus",
    "neptune",
    "moon",
)
BARYCENTRIC_IDS = (10, 1, 2, 3, 4, 5, 6, 7, 8)
MARGIN_DAYS = 1.0
SERIES_HEADER = [
    "case",
    "ratio",
    "naif_id",
    "start_jd",
    "interval_days",
    "degree",
    "coefficients",
]
STARS_CSV = Path(__file__).parents[2] / "engine/astro/tests/data/stars.csv"
STAR_EPOCH = Time(2_457_389.0, format="jd", scale="tt")
EVENT_CASES = (
    ("2026-12-21T00:00", 51.4769, -0.0005),
    ("2026-12-20T13:00", -33.8568, 151.2153),
    ("2026-12-21T00:00", 69.6492, 18.9553),
    ("2026-06-21T00:00", 69.6492, 18.9553),
    ("2026-03-20T00:00", -0.1807, -78.4678),
)
EVENT_WINDOW_S = 95_040
EVENT_STEP_S = 60
EVENT_SERIES_END_DAYS = 2.2
DUSKS_DEG = (("civil_dusk", -6.0), ("nautical_dusk", -12.0), ("astronomical_dusk", -18.0))
SUN_MOON_RISE_DEG = -50 / 60
DAY_MS = 86_400_000
NIGHT_SLACK_MS = 600_000
NIGHT_CASES = (
    *EVENT_CASES,
    ("2027-01-07T20:00", 51.4769, -0.0005),
    ("2027-01-15T20:00", 51.4769, -0.0005),
    ("2027-01-22T09:00", 51.4769, -0.0005),
    ("2027-01-29T02:00", 51.4769, -0.0005),
)
NIGHTS_SHARING_SERIES = (
    (7, "2027-01-23T09:00", 51.4769, -0.0005),
    (8, "2027-01-30T02:00", -0.1807, -78.4678),
    (6, "2027-01-15T20:00", -0.1807, -78.4678),
    (4, "2026-03-18T00:00", 90.0, -0.0005),
    (2, "2026-12-21T00:00", 84.0, 18.9553),
    (7, "2027-01-24T02:00", -0.1807, -78.4678),
    (0, "2026-12-22T20:00", 51.4769, -0.0005),
    (0, "2026-12-23T10:00", -33.8568, 151.2153),
    (4, "2026-03-21T02:00", -0.1807, -78.4678),
)
LATER_NIGHT_CASES = (
    ("2027-11-24T10:00", -33.8568, 151.2153),
    ("2027-03-19T10:00", -33.8568, 151.2153),
)
PERSEIDS_SERIES_MIDDLE = "2027-08-13T12:00"
PERSEIDS_MARGIN_DAYS = 3.1
PERSEIDS_NIGHTS = (
    ("2027-08-12T22:00", 51.4769, -0.0005),
    ("2027-08-13T22:00", 51.4769, -0.0005),
    ("2027-08-13T22:00", 57.3, -0.0005),
)
PRINCIPAL_PHASES = ("new", "first_quarter", "full", "last_quarter")
PLANETS = BODIES[1:-1]
MEETING_BODIES = ("moon", "mercury", "venus", "mars", "jupiter", "saturn")
MOON_MEETING_DEG = 5.0
PLANET_MEETING_DEG = 2.0
MOON_MEAN_DISTANCE_AU = 0.00256955
URSIDS = (271.0, 219.9, 75.4)
PEAK_AT_ZERO_LONGITUDE = (0.0, 180.0, 0.0)
PERSEIDS = (140.19, 48.2, 58.1)
PERSEIDS_BEFORE_THE_MIDPOINT = (140.22, 48.2, 58.1)
PERSEIDS_AFTER_THE_MIDPOINT = (140.25, 48.2, 58.1)
SHOWERS = (
    URSIDS,
    PEAK_AT_ZERO_LONGITUDE,
    PERSEIDS,
    PERSEIDS_BEFORE_THE_MIDPOINT,
    PERSEIDS_AFTER_THE_MIDPOINT,
)
MOON_RADIUS_KM = 1737.4
OPTICAL_AID_MAG = {"uranus": 4.0, "neptune": 4.0}
PLANET_MIN_ALTITUDE_DEG = 10.0
PLANET_MIN_SPELL_MS = 600_000
BEST_STEP_MS = 10_000
SUN_ALTITUDES_DEG = (-18.0, -12.0, -6.0, 0.0, 10.0)
SKY_MAG_ARCSEC2 = (21.6, 19.7, 13.3, 7.5, 4.0)
EXTINCTION_MAG_PER_AIRMASS = 0.25
SATURN_POLE = SkyCoord(ra=40.589 * u.deg, dec=83.537 * u.deg).cartesian
PHASES_BETWEEN = ("waxing_crescent", "waxing_gibbous", "waning_gibbous", "waning_crescent")


def tt_jds() -> list[float]:
    return [float(sum(erfa.cal2jd(year, 1, 1))) for year in YEARS]


def nutation_rows() -> list[list[str]]:
    return [
        [repr(tt_jd), *(repr(float(value)) for value in erfa.nut06a(tt_jd, 0.0))]
        for tt_jd in tt_jds()
    ]


def gast_rows() -> list[list[str]]:
    output = []
    for tt_jd in tt_jds():
        ut1_jd = tt_jd - TT_MINUS_UT1_DAYS
        output.append(
            [repr(ut1_jd), repr(tt_jd), repr(float(erfa.gst06a(ut1_jd, 0.0, tt_jd, 0.0)))]
        )
    return output


def covering_records(
    start_jd: float,
    interval_days: float,
    coefficients: np.ndarray,
    first_jd: float,
    end_jd: float,
) -> tuple[float, np.ndarray]:
    first = int((first_jd - start_jd) // interval_days)
    end = int((end_jd - start_jd) // interval_days) + 1
    return start_jd + first * interval_days, coefficients[:, first:end, :].transpose(1, 0, 2)


def series_row(
    case: int,
    ratio: float,
    naif_id: int,
    start_jd: float,
    interval_days: float,
    records: np.ndarray,
) -> list[str]:
    return [
        str(case),
        repr(ratio),
        str(naif_id),
        repr(float(start_jd)),
        repr(float(interval_days)),
        str(records.shape[2] - 1),
        " ".join(repr(float(value)) for value in records.ravel()),
    ]


def series_rows(
    kernel: SPK, starts: Sequence[str], before_days: float, after_days: float
) -> list[list[str]]:
    moon_start, moon_interval, moon = kernel[3, 301].load_array()
    earth_start, earth_interval, earth = kernel[3, 399].load_array()
    if (moon_start, moon_interval, moon.shape) != (earth_start, earth_interval, earth.shape):
        raise SystemExit("3->301 and 3->399 record grids differ")
    output = []
    for case, iso in enumerate(starts):
        jd = float(Time(iso, scale="utc").jd)
        span = (jd - before_days, jd + after_days)
        start_jd, records = covering_records(moon_start, moon_interval, moon - earth, *span)
        midpoints = start_jd + moon_interval * (np.arange(len(records)) + 0.5)
        ratio = float(
            np.median(
                np.linalg.norm(kernel[3, 301].compute(midpoints), axis=0)
                / np.linalg.norm(kernel[3, 399].compute(midpoints), axis=0)
            )
        )
        for naif_id in BARYCENTRIC_IDS:
            segment_start, interval_days, coefficients = kernel[0, naif_id].load_array()
            first_jd, covering = covering_records(segment_start, interval_days, coefficients, *span)
            output.append(series_row(case, ratio, naif_id, first_jd, interval_days, covering))
        output.append(series_row(case, ratio, 301, start_jd, moon_interval, records))
    return output


def to_sun_and_observer(
    body: str, time: Time, location: EarthLocation, distance: u.Quantity
) -> tuple[CartesianRepresentation, CartesianRepresentation]:
    observer = get_body_barycentric("earth", time) + location.get_gcrs_posvel(time)[0]
    emitted = time - distance / c
    target = get_body_barycentric(body, emitted)
    return get_body_barycentric("sun", emitted) - target, observer - target


def angle_between_deg(a: CartesianRepresentation, b: CartesianRepresentation) -> np.ndarray:
    return np.arctan2(a.cross(b).norm(), a.dot(b)).to_value(u.deg)


def phase_angle_deg(body: str, time: Time, location: EarthLocation, distance: u.Quantity) -> float:
    return float(angle_between_deg(*to_sun_and_observer(body, time, location, distance)))


def apparent_rows(kernel_path: Path) -> list[list[str]]:
    output = []
    with solar_system_ephemeris.set(str(kernel_path)):
        for case, iso in enumerate(CASES):
            time = Time(iso, scale="utc")
            unix_ms = round(float(time.unix) * 1000)
            for lat_deg, lon_east_deg in OBSERVERS:
                location = EarthLocation.from_geodetic(lon_east_deg * u.deg, lat_deg * u.deg, 0)
                for body in BODIES:
                    place = get_body(body, time, location).transform_to(
                        TETE(obstime=time, location=location)
                    )
                    phase_deg = (
                        0.0
                        if body == "sun"
                        else phase_angle_deg(body, time, location, place.distance)
                    )
                    output.append(
                        [
                            str(case),
                            str(unix_ms),
                            repr(lat_deg),
                            repr(lon_east_deg),
                            body,
                            repr(float(place.ra.deg)),
                            repr(float(place.dec.deg)),
                            repr(float(place.distance.to_value(u.au))),
                            repr(phase_deg),
                        ]
                    )
    return output


def geocentric_longitude_deg(body: str, time: Time) -> float:
    ecliptic = GeocentricMeanEcliptic(equinox="J2000", obstime=time)
    return float(get_body(body, time).transform_to(ecliptic).lon.deg)


def geocentric_longitude_rows(kernel_path: Path) -> list[list[str]]:
    output = []
    with solar_system_ephemeris.set(str(kernel_path)):
        for case, iso in enumerate(CASES):
            time = Time(iso, scale="utc")
            unix_ms = round(float(time.unix) * 1000)
            for body in ("sun", "moon"):
                longitude_deg = geocentric_longitude_deg(body, time)
                output.append([str(case), str(unix_ms), body, repr(longitude_deg)])
    return output


def sirius() -> SkyCoord:
    with STARS_CSV.open(newline="") as file:
        row = next(row for row in csv.DictReader(file) if row["name"] == "Sirius")
    return SkyCoord(
        ra=float(row["ra_deg"]) * u.deg,
        dec=float(row["dec_deg"]) * u.deg,
        pm_ra_cosdec=float(row["pm_ra_cosdec_mas_per_yr"]) * u.mas / u.yr,
        pm_dec=float(row["pm_dec_mas_per_yr"]) * u.mas / u.yr,
        distance=1e9 * u.pc,
        radial_velocity=0 * u.km / u.s,
        obstime=STAR_EPOCH,
        frame="icrs",
    )


def event_value_deg(
    target: str | SkyCoord,
    event: str,
    start: Time,
    location: EarthLocation,
    offsets_s: np.ndarray,
) -> np.ndarray:
    times = start + offsets_s * u.s
    if isinstance(target, str):
        place = get_body(target, times, location)
    elif target.obstime is None:
        place = target
    else:
        place = target.apply_space_motion(new_obstime=times)
    if event == "transit":
        hour_angle = place.transform_to(HADec(obstime=times, location=location)).ha
        return hour_angle.wrap_at(180 * u.deg).deg
    return place.transform_to(AltAz(obstime=times, location=location, pressure=0 * u.hPa)).alt.deg


def first_bracket_s(
    value_deg: Callable[[np.ndarray], np.ndarray],
    level_deg: float,
    sign: int,
    offsets_s: np.ndarray,
) -> tuple[float, float] | None:
    signed = sign * (value_deg(offsets_s) - level_deg)
    hits = np.flatnonzero((signed[:-1] < 0) & (signed[1:] >= 0))
    return (float(offsets_s[hits[0]]), float(offsets_s[hits[0] + 1])) if hits.size else None


def first_crossing_s(
    value_deg: Callable[[np.ndarray], np.ndarray], level_deg: float, sign: int
) -> float | None:
    window_s = np.arange(0.0, EVENT_WINDOW_S + EVENT_STEP_S, EVENT_STEP_S)
    coarse = first_bracket_s(value_deg, level_deg, sign, window_s)
    if coarse is None:
        return None
    tenths_s = np.linspace(*coarse, 10 * EVENT_STEP_S + 1)
    fine = first_bracket_s(value_deg, level_deg, sign, tenths_s)
    if fine is None:
        raise SystemExit(f"crossing lost between {coarse[0]} s and {coarse[1]} s")
    return fine[1]


def event_rows(kernel_path: Path) -> list[list[str]]:
    star = sirius()
    targets = (("sun", "sun"), ("moon", "moon"), ("jupiter", "jupiter"), ("sirius", star))
    output = []
    with solar_system_ephemeris.set(str(kernel_path)):
        for case, (iso, lat_deg, lon_east_deg) in enumerate(EVENT_CASES):
            start = Time(iso, scale="utc")
            from_unix_ms = round(float(start.unix) * 1000)
            location = EarthLocation.from_geodetic(lon_east_deg * u.deg, lat_deg * u.deg, 0)
            for name, target in targets:
                rise_deg = SUN_MOON_RISE_DEG if name in ("sun", "moon") else -34 / 60
                events = [("rise", rise_deg, 1), ("transit", 0.0, 1), ("set", rise_deg, -1)]
                if name == "sun":
                    events += [(dusk, level_deg, -1) for dusk, level_deg in DUSKS_DEG]
                for event, level_deg, sign in events:
                    value_deg = partial(event_value_deg, target, event, start, location)
                    found_s = first_crossing_s(value_deg, level_deg, sign)
                    output.append(
                        [
                            str(case),
                            repr(lat_deg),
                            repr(lon_east_deg),
                            str(from_unix_ms),
                            name,
                            event,
                            "" if found_s is None else str(from_unix_ms + round(found_s * 1000)),
                        ]
                    )
    return output


def time_at(unix_ms: int) -> Time:
    return Time(unix_ms / 1000, format="unix", scale="utc")


def altitude_deg(body: str, location: EarthLocation, unix_ms: int) -> float:
    return float(event_value_deg(body, "rise", time_at(unix_ms), location, np.zeros(1))[0])


def crossing_ms(
    body: str, event: str, level_deg: float, location: EarthLocation, from_ms: int
) -> int | None:
    value_deg = partial(event_value_deg, body, event, time_at(from_ms), location)
    found_s = first_crossing_s(value_deg, level_deg, -1 if event == "set" else 1)
    return None if found_s is None else from_ms + round(found_s * 1000)


def sun_transit_ms(location: EarthLocation, from_ms: int) -> int:
    found_ms = crossing_ms("sun", "transit", 0.0, location, from_ms)
    if found_ms is None:
        raise SystemExit(f"no transit after {from_ms}")
    return found_ms


def night_window_ms(location: EarthLocation, shown_ms: int) -> tuple[int, int]:
    until_ms = sun_transit_ms(location, shown_ms)
    from_ms = sun_transit_ms(location, until_ms - DAY_MS - NIGHT_SLACK_MS)
    sunrise_ms = crossing_ms("sun", "rise", SUN_MOON_RISE_DEG, location, from_ms)
    if sunrise_ms is not None and sunrise_ms <= min(shown_ms, until_ms):
        return until_ms, sun_transit_ms(location, until_ms)
    return from_ms, until_ms


def sun_below_ms(
    location: EarthLocation, level_deg: float, from_ms: int, until_ms: int
) -> tuple[int, int] | None:
    below_ms: int | None = from_ms
    if altitude_deg("sun", location, from_ms) >= level_deg:
        below_ms = crossing_ms("sun", "set", level_deg, location, from_ms)
    if below_ms is None or below_ms > until_ms:
        return None
    above_ms = crossing_ms("sun", "rise", level_deg, location, below_ms)
    return below_ms, until_ms if above_ms is None else min(above_ms, until_ms)


def moon_up_ms(location: EarthLocation, sun_down: tuple[int, int] | None) -> int | None:
    if sun_down is None:
        return None
    from_ms, until_ms = sun_down
    if altitude_deg("moon", location, from_ms) >= SUN_MOON_RISE_DEG:
        return from_ms
    rise_ms = crossing_ms("moon", "rise", SUN_MOON_RISE_DEG, location, from_ms)
    return rise_ms if rise_ms is not None and rise_ms <= until_ms else None


def moon_phase(from_ms: int, until_ms: int) -> str:
    first, last = (
        int(
            (
                geocentric_longitude_deg("moon", time_at(unix_ms))
                - geocentric_longitude_deg("sun", time_at(unix_ms))
            )
            % 360
            // 90
        )
        for unix_ms in (from_ms, until_ms)
    )
    return PHASES_BETWEEN[first] if first == last else PRINCIPAL_PHASES[last]


def moon_illuminated(location: EarthLocation, unix_ms: int) -> float:
    time = time_at(unix_ms)
    distance = get_body("moon", time, location).distance
    return (1 + float(np.cos(np.radians(phase_angle_deg("moon", time, location, distance))))) / 2


def planet_magnitude(body: str, times: Time, location: EarthLocation) -> np.ndarray:
    distance = get_body(body, times, location).distance
    to_sun, to_observer = to_sun_and_observer(body, times, location, distance)
    phase_deg = angle_between_deg(to_sun, to_observer)
    if body == "moon":
        near = np.polynomial.Polynomial((-12.73, 0.026, 0, 0, 4e-9))
        unit_mag = near(phase_deg) - 5 * np.log10(MOON_MEAN_DISTANCE_AU)
    elif body == "mercury":
        terms = (-0.613, 6.3280e-2, -1.6336e-3, 3.3644e-5, -3.4265e-7, 1.6893e-9, -3.0334e-12)
        unit_mag = np.polynomial.Polynomial(terms)(phase_deg)
    elif body == "venus":
        near = np.polynomial.Polynomial((-4.384, -1.044e-3, 3.687e-4, -2.814e-6, 8.938e-9))
        far = np.polynomial.Polynomial((236.05828, -2.81914, 8.39034e-3))
        unit_mag = np.where(phase_deg < 163.7, near(phase_deg), far(phase_deg))
    elif body == "mars":
        near = np.polynomial.Polynomial((-1.601, 2.267e-2, -1.302e-4))
        far = np.polynomial.Polynomial((-0.367, -0.02573, 3.445e-4))
        unit_mag = np.where(phase_deg <= 50, near(phase_deg), far(phase_deg))
    elif body == "jupiter":
        unit_mag = np.polynomial.Polynomial((-9.395, -3.7e-4, 6.16e-4))(phase_deg)
    elif body == "saturn":
        sun_deg, observer_deg = (
            90 - angle_between_deg(SATURN_POLE, towards) for towards in (to_sun, to_observer)
        )
        ring_sin = np.sin(np.radians(np.sqrt(np.maximum(sun_deg * observer_deg, 0))))
        ring_mag = -ring_sin * (1.825 + 0.378 * np.exp(-2.25 * phase_deg))
        unit_mag = -8.914 + 0.026 * phase_deg + ring_mag
    else:
        unit_mag = {"uranus": -7.110, "neptune": -7.00}[body]
    distances_au = to_sun.norm().to_value(u.au) * to_observer.norm().to_value(u.au)
    return unit_mag + 5 * np.log10(distances_au)


def refracted_deg(true_deg: np.ndarray) -> np.ndarray:
    clamped_deg = np.maximum(true_deg, -1.0)
    return true_deg + 1.02 / 60 / np.tan(np.radians(clamped_deg + 10.3 / (clamped_deg + 5.11)))


def airmass(apparent_deg: np.ndarray) -> np.ndarray:
    clamped_deg = np.maximum(apparent_deg, 0.0)
    return 1 / (np.sin(np.radians(clamped_deg)) + 0.50572 * (clamped_deg + 6.07995) ** -1.6364)


def dimming_mag(apparent_deg: np.ndarray) -> np.ndarray:
    return EXTINCTION_MAG_PER_AIRMASS * (airmass(apparent_deg) - 1)


def naked_eye_limit_mag(sun_deg: np.ndarray) -> np.ndarray:
    sky_mag_arcsec2 = np.interp(sun_deg, SUN_ALTITUDES_DEG, SKY_MAG_ARCSEC2)
    return 7.93 - 5 * np.log10(10 ** (4.316 - sky_mag_arcsec2 / 5) + 1)


def planet_margin(
    body: str, start: Time, location: EarthLocation, offsets_s: np.ndarray
) -> np.ndarray:
    apparent_deg = refracted_deg(event_value_deg(body, "rise", start, location, offsets_s))
    limit_mag = naked_eye_limit_mag(event_value_deg("sun", "rise", start, location, offsets_s))
    undimmed_mag = planet_magnitude(body, start + offsets_s * u.s, location)
    seen_mag = undimmed_mag + dimming_mag(apparent_deg)
    return np.minimum(
        apparent_deg - PLANET_MIN_ALTITUDE_DEG,
        limit_mag + OPTICAL_AID_MAG.get(body, 0.0) - seen_mag,
    )


def shared_margin(
    bodies: Sequence[str], start: Time, location: EarthLocation, offsets_s: np.ndarray
) -> np.ndarray:
    return np.min([planet_margin(body, start, location, offsets_s) for body in bodies], axis=0)


def offsets_between_ms(from_ms: int, until_ms: int) -> np.ndarray:
    return np.append(np.arange(0, until_ms - from_ms, BEST_STEP_MS), until_ms - from_ms)


def long_spells_ms(
    bodies: Sequence[str], location: EarthLocation, from_ms: int, until_ms: int
) -> list[tuple[int, int]]:
    spells = []
    while from_ms < until_ms:
        margin = partial(shared_margin, bodies, time_at(from_ms), location)
        if margin(np.zeros(1))[0] < 0:
            found_s = first_crossing_s(margin, 0.0, 1)
            if found_s is None:
                break
            from_ms += round(found_s * 1000)
            continue
        found_s = first_crossing_s(margin, 0.0, -1)
        end_ms = until_ms if found_s is None else min(from_ms + round(found_s * 1000), until_ms)
        if end_ms - from_ms >= PLANET_MIN_SPELL_MS:
            spells.append((from_ms, end_ms))
        from_ms = end_ms
    return spells


def highest(
    target: str | SkyCoord, location: EarthLocation, from_ms: int, until_ms: int
) -> tuple[int, float]:
    offsets_ms = offsets_between_ms(from_ms, until_ms)
    altitudes_deg = event_value_deg(target, "rise", time_at(from_ms), location, offsets_ms / 1000)
    best = np.argmax(altitudes_deg)
    return from_ms + int(offsets_ms[best]), float(altitudes_deg[best])


def planet_rows(case: int, location: EarthLocation, down_ms: int, up_ms: int) -> list[list[str]]:
    seen = []
    for body in PLANETS:
        spells = long_spells_ms([body], location, down_ms, up_ms)
        if spells:
            seen.append((body, *max(spells, key=lambda span: span[1] - span[0])))
    seen.sort(key=lambda planet: np.inf if planet[0] in OPTICAL_AID_MAG else planet[1])
    return [
        [
            str(case),
            body,
            str(from_ms),
            str(until_ms),
            str(highest(body, location, from_ms, until_ms)[0]),
        ]
        for body, from_ms, until_ms in seen
    ]


def closest(
    bodies: Sequence[str], location: EarthLocation, from_ms: int, until_ms: int
) -> tuple[float, int]:
    offsets_ms = offsets_between_ms(from_ms, until_ms)
    times = time_at(from_ms) + offsets_ms / 1000 * u.s
    first, second = (get_body(body, times, location) for body in bodies)
    separations_deg = first.separation(second).deg
    best = np.argmin(separations_deg)
    return float(separations_deg[best]), from_ms + int(offsets_ms[best])


def seen_magnitude(body: str, location: EarthLocation, unix_ms: int) -> float:
    apparent_deg = refracted_deg(np.array(altitude_deg(body, location, unix_ms)))
    undimmed_mag = planet_magnitude(body, time_at(unix_ms), location)
    return float(undimmed_mag + dimming_mag(apparent_deg))


def meeting_rows(case: int, location: EarthLocation, down_ms: int, up_ms: int) -> list[list[str]]:
    output = []
    for bodies in combinations(MEETING_BODIES, 2):
        limit_deg = MOON_MEETING_DEG if "moon" in bodies else PLANET_MEETING_DEG
        if closest(bodies, location, down_ms, up_ms)[0] > limit_deg:
            continue
        spells = long_spells_ms(bodies, location, down_ms, up_ms)
        if not spells:
            continue
        separation_deg, unix_ms = min(closest(bodies, location, *spell) for spell in spells)
        if separation_deg <= limit_deg:
            seen_mags = {body: seen_magnitude(body, location, unix_ms) for body in bodies}
            brightest_first = sorted(bodies, key=seen_mags.__getitem__)
            planet_first = sorted(brightest_first, key=lambda body: body == "moon")
            output.append([str(case), *planet_first, repr(separation_deg), str(unix_ms)])
    return output


def covered_rows(location: EarthLocation, meetings: list[list[str]]) -> list[list[str]]:
    output = []
    for case, body, other_body, separation_deg, unix_ms in meetings:
        if other_body != "moon":
            continue
        distance = get_body("moon", time_at(int(unix_ms)), location).distance
        radius_deg = float(np.degrees(np.arcsin(MOON_RADIUS_KM / distance.to_value(u.km))))
        if float(separation_deg) < radius_deg:
            output.append([case, body, repr(radius_deg)])
    return output


def shower_peak_ms(peak_deg: float, from_ms: int, until_ms: int) -> float | None:
    times_ms = np.linspace(from_ms, until_ms, 41)
    past_peak_deg = [
        (geocentric_longitude_deg("sun", time_at(unix_ms)) - peak_deg + 180) % 360 - 180
        for unix_ms in times_ms
    ]
    if past_peak_deg[0] > 0 or past_peak_deg[-1] < 0:
        return None
    return float(np.interp(0.0, past_peak_deg, times_ms))


def dark_nights_around(
    location: EarthLocation, window: tuple[int, int]
) -> dict[int, tuple[int, int]]:
    noons_ms = {0: window[0], 1: window[1]}
    for day in (-1, -2):
        noons_ms[day] = sun_transit_ms(location, noons_ms[day + 1] - DAY_MS - NIGHT_SLACK_MS)
    for day in (2, 3):
        noons_ms[day] = sun_transit_ms(location, noons_ms[day - 1] + DAY_MS - NIGHT_SLACK_MS)
    level_deg = dict(DUSKS_DEG)["astronomical_dusk"]
    nights = {
        day: sun_below_ms(location, level_deg, noons_ms[day], noons_ms[day + 1])
        for day in range(-2, 3)
    }
    return {day: dark for day, dark in nights.items() if dark is not None}


def shower_rows(case: int, location: EarthLocation, window: tuple[int, int]) -> list[list[str]]:
    output = []
    for peak_deg, ra_deg, dec_deg in SHOWERS:
        peak_ms = shower_peak_ms(peak_deg, window[0] - 2 * DAY_MS, window[1] + 2 * DAY_MS)
        if peak_ms is None:
            continue
        radiant = SkyCoord(ra=ra_deg * u.deg, dec=dec_deg * u.deg)
        best = {
            day: highest(radiant, location, *dark)
            for day, dark in dark_nights_around(location, window).items()
        }
        if 0 not in best:
            continue
        nearest = min(sorted(best), key=lambda day: abs(best[day][0] - peak_ms))
        best_ms, altitude_deg = best[0]
        if nearest == 0 and abs(best_ms - peak_ms) <= DAY_MS:
            row = (peak_deg, ra_deg, dec_deg, best_ms, altitude_deg)
            output.append([str(case), *map(repr, row)])
    return output


def night_rows(kernel_path: Path) -> tuple[list[list[str]], ...]:
    output = []
    planets = []
    meetings = []
    covered = []
    showers = []
    nights = [(series, *night) for series, night in enumerate(NIGHT_CASES)]
    nights += NIGHTS_SHARING_SERIES
    nights += [(series, *night) for series, night in enumerate(LATER_NIGHT_CASES, len(NIGHT_CASES))]
    perseids_series = len(NIGHT_CASES + LATER_NIGHT_CASES)
    nights += [(perseids_series, *night) for night in PERSEIDS_NIGHTS]
    with solar_system_ephemeris.set(str(kernel_path)):
        for case, (series, iso, lat_deg, lon_east_deg) in enumerate(nights):
            shown_ms = round(float(Time(iso, scale="utc").unix) * 1000)
            location = EarthLocation.from_geodetic(lon_east_deg * u.deg, lat_deg * u.deg, 0)
            from_ms, until_ms = night_window_ms(location, shown_ms)
            sun_down = sun_below_ms(location, SUN_MOON_RISE_DEG, from_ms, until_ms)
            dark = sun_below_ms(location, dict(DUSKS_DEG)["astronomical_dusk"], from_ms, until_ms)
            moon_ms = [
                crossing_ms("moon", event, SUN_MOON_RISE_DEG, location, from_ms)
                for event in ("rise", "set")
            ]
            times_ms = [
                from_ms,
                until_ms,
                *(sun_down or (None, None)),
                *(dark or (None, None)),
                *(None if ms is None or ms > until_ms else ms for ms in moon_ms),
                moon_up_ms(location, sun_down),
            ]
            output.append(
                [
                    str(case),
                    repr(lat_deg),
                    repr(lon_east_deg),
                    str(shown_ms),
                    *("" if ms is None else str(ms) for ms in times_ms),
                    moon_phase(from_ms, until_ms),
                    repr(moon_illuminated(location, (from_ms + until_ms) // 2)),
                    str(series),
                ]
            )
            if sun_down is not None:
                planets += planet_rows(case, location, *sun_down)
                tonight_meetings = meeting_rows(case, location, *sun_down)
                meetings += tonight_meetings
                covered += covered_rows(location, tonight_meetings)
            showers += shower_rows(case, location, (from_ms, until_ms))
    return output, planets, meetings, covered, showers


def write(path: Path, header: list[str], table: list[list[str]]) -> None:
    with path.open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(header)
        writer.writerows(table)


def write_events(kernel_path: Path, out_dir: Path) -> None:
    with SPK.open(str(kernel_path)) as kernel:
        starts = [iso for iso, _, _ in EVENT_CASES]
        series = series_rows(kernel, starts, MARGIN_DAYS, EVENT_SERIES_END_DAYS)
    write(out_dir / "events-series.csv", SERIES_HEADER, series)
    write(
        out_dir / "events.csv",
        [
            "case",
            "latitude_deg",
            "longitude_east_deg",
            "from_unix_ms",
            "target",
            "event",
            "unix_ms",
        ],
        event_rows(kernel_path),
    )


def write_tonight(kernel_path: Path, out_dir: Path) -> None:
    with SPK.open(str(kernel_path)) as kernel:
        starts = [iso for iso, _, _ in NIGHT_CASES + LATER_NIGHT_CASES]
        series = series_rows(kernel, starts, MARGIN_DAYS, MARGIN_DAYS)
        starts.append(PERSEIDS_SERIES_MIDDLE)
        wide_series = series_rows(kernel, starts, PERSEIDS_MARGIN_DAYS, PERSEIDS_MARGIN_DAYS)
    new_series = [row for row in series if int(row[0]) >= len(EVENT_CASES)]
    new_series += [row for row in wide_series if int(row[0]) == len(starts) - 1]
    nights, planets, meetings, covered, showers = night_rows(kernel_path)
    write(out_dir / "tonight-series.csv", SERIES_HEADER, new_series)
    write(
        out_dir / "tonight.csv",
        [
            "case",
            "latitude_deg",
            "longitude_east_deg",
            "shown_unix_ms",
            "from_unix_ms",
            "until_unix_ms",
            "sun_down_from_unix_ms",
            "sun_down_until_unix_ms",
            "dark_from_unix_ms",
            "dark_until_unix_ms",
            "moon_rise_unix_ms",
            "moon_set_unix_ms",
            "moon_up_unix_ms",
            "phase",
            "illuminated",
            "series",
        ],
        nights,
    )
    write(
        out_dir / "tonight-planets.csv",
        ["case", "body", "seen_from_unix_ms", "seen_until_unix_ms", "highest_unix_ms"],
        planets,
    )
    write(
        out_dir / "tonight-meetings.csv",
        ["case", "body", "other_body", "separation_deg", "closest_unix_ms"],
        meetings,
    )
    write(out_dir / "tonight-covered.csv", ["case", "body", "moon_radius_deg"], covered)
    write(
        out_dir / "tonight-showers.csv",
        [
            "case",
            "peak_longitude_deg",
            "radiant_ra_deg",
            "radiant_dec_deg",
            "highest_unix_ms",
            "altitude_deg",
        ],
        showers,
    )


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="ephemeris_reference")
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--events", action="store_true")
    parser.add_argument("--tonight", action="store_true")
    arguments = parser.parse_args(argv)
    iers.conf.auto_download = False
    iers.conf.iers_degraded_accuracy = "warn"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", AstropyWarning)
        warnings.simplefilter("ignore", erfa.ErfaWarning)
        if arguments.events:
            write_events(arguments.kernel, arguments.out_dir)
            return
        if arguments.tonight:
            write_tonight(arguments.kernel, arguments.out_dir)
            return
        nutation = nutation_rows()
        gast = gast_rows()
        with SPK.open(str(arguments.kernel)) as kernel:
            series = series_rows(kernel, CASES, MARGIN_DAYS, MARGIN_DAYS)
        apparent = apparent_rows(arguments.kernel)
        geocentric_longitudes = geocentric_longitude_rows(arguments.kernel)
    write(arguments.out_dir / "nutation.csv", ["tt_jd", "dpsi_rad", "deps_rad"], nutation)
    write(arguments.out_dir / "gast.csv", ["ut1_jd", "tt_jd", "gast_rad"], gast)
    write(arguments.out_dir / "ephemeris-series.csv", SERIES_HEADER, series)
    write(
        arguments.out_dir / "apparent.csv",
        [
            "case",
            "unix_ms",
            "lat_deg",
            "lon_east_deg",
            "body",
            "ra_deg",
            "dec_deg",
            "distance_au",
            "phase_angle_deg",
        ],
        apparent,
    )
    write(
        arguments.out_dir / "geocentric-longitude.csv",
        ["case", "unix_ms", "body", "longitude_deg"],
        geocentric_longitudes,
    )


if __name__ == "__main__":
    main()
