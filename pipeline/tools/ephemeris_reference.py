import argparse
import csv
import warnings
from collections.abc import Sequence
from pathlib import Path

import astropy.units as u
import erfa
import numpy as np
from astropy.constants import c
from astropy.coordinates import (
    TETE,
    EarthLocation,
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
    start_jd: float, interval_days: float, coefficients: np.ndarray, jd: float
) -> tuple[float, np.ndarray]:
    first = int((jd - MARGIN_DAYS - start_jd) // interval_days)
    end = int((jd + MARGIN_DAYS - start_jd) // interval_days) + 1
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


def series_rows(kernel: SPK) -> list[list[str]]:
    moon_start, moon_interval, moon = kernel[3, 301].load_array()
    earth_start, earth_interval, earth = kernel[3, 399].load_array()
    if (moon_start, moon_interval, moon.shape) != (earth_start, earth_interval, earth.shape):
        raise SystemExit("3->301 and 3->399 record grids differ")
    output = []
    for case, iso in enumerate(CASES):
        jd = float(Time(iso, scale="utc").jd)
        start_jd, records = covering_records(moon_start, moon_interval, moon - earth, jd)
        midpoints = start_jd + moon_interval * (np.arange(len(records)) + 0.5)
        ratio = float(
            np.median(
                np.linalg.norm(kernel[3, 301].compute(midpoints), axis=0)
                / np.linalg.norm(kernel[3, 399].compute(midpoints), axis=0)
            )
        )
        for naif_id in BARYCENTRIC_IDS:
            segment_start, interval_days, coefficients = kernel[0, naif_id].load_array()
            first_jd, covering = covering_records(segment_start, interval_days, coefficients, jd)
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


def write(path: Path, header: list[str], table: list[list[str]]) -> None:
    with path.open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(header)
        writer.writerows(table)


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="ephemeris_reference")
    parser.add_argument("--kernel", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    arguments = parser.parse_args(argv)
    iers.conf.auto_download = False
    iers.conf.iers_degraded_accuracy = "warn"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", AstropyWarning)
        warnings.simplefilter("ignore", erfa.ErfaWarning)
        nutation = nutation_rows()
        gast = gast_rows()
        with SPK.open(str(arguments.kernel)) as kernel:
            series = series_rows(kernel)
        apparent = apparent_rows(arguments.kernel)
    write(arguments.out_dir / "nutation.csv", ["tt_jd", "dpsi_rad", "deps_rad"], nutation)
    write(arguments.out_dir / "gast.csv", ["ut1_jd", "tt_jd", "gast_rad"], gast)
    write(
        arguments.out_dir / "ephemeris-series.csv",
        ["case", "ratio", "naif_id", "start_jd", "interval_days", "degree", "coefficients"],
        series,
    )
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


if __name__ == "__main__":
    main()
