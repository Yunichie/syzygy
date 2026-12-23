import argparse
import csv
import warnings
from collections.abc import Callable, Sequence
from functools import partial
from pathlib import Path

import astropy.units as u
import erfa
import numpy as np
from astropy.constants import c
from astropy.coordinates import (
    TETE,
    AltAz,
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


def apparent_rows(kernel_path: Path) -> list[list[str]]:
    output = []
    with solar_system_ephemeris.set(str(kernel_path)):
        for case, iso in enumerate(CASES):
            time = Time(iso, scale="utc")
            unix_ms = round(float(time.unix) * 1000)
            for lat_deg, lon_east_deg in OBSERVERS:
                location = EarthLocation.from_geodetic(lon_east_deg * u.deg, lat_deg * u.deg, 0)
                observer = get_body_barycentric("earth", time) + location.get_gcrs_posvel(time)[0]
                for body in BODIES:
                    place = get_body(body, time, location).transform_to(
                        TETE(obstime=time, location=location)
                    )
                    emitted = time - place.distance / c
                    target = get_body_barycentric(body, emitted)
                    to_sun = get_body_barycentric("sun", emitted) - target
                    to_observer = observer - target
                    phase_angle = np.arctan2(
                        to_sun.cross(to_observer).norm(), to_sun.dot(to_observer)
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
                            repr(0.0 if body == "sun" else float(phase_angle.to_value(u.deg))),
                        ]
                    )
    return output


def geocentric_longitude_rows(kernel_path: Path) -> list[list[str]]:
    output = []
    with solar_system_ephemeris.set(str(kernel_path)):
        for case, iso in enumerate(CASES):
            time = Time(iso, scale="utc")
            unix_ms = round(float(time.unix) * 1000)
            for body in ("sun", "moon"):
                place = get_body(body, time).transform_to(
                    GeocentricMeanEcliptic(equinox="J2000", obstime=time)
                )
                output.append([str(case), str(unix_ms), body, repr(float(place.lon.deg))])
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
                rise_deg = -50 / 60 if name in ("sun", "moon") else -34 / 60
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


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="ephemeris_reference")
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--events", action="store_true")
    arguments = parser.parse_args(argv)
    iers.conf.auto_download = False
    iers.conf.iers_degraded_accuracy = "warn"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", AstropyWarning)
        warnings.simplefilter("ignore", erfa.ErfaWarning)
        if arguments.events:
            write_events(arguments.kernel, arguments.out_dir)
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
