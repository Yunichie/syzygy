import argparse
import csv
import warnings
from collections.abc import Sequence
from datetime import UTC, datetime, timedelta
from pathlib import Path

import astropy.units as u
import erfa
import numpy as np
from astropy.coordinates import AltAz, EarthLocation, SkyCoord, get_constellation
from astropy.time import Time
from astropy.utils import iers
from astropy.utils.exceptions import AstropyWarning
from ephemeris_reference import CASES, write

TIMES = ("1950-06-01T22:00:00", "2026-12-08T20:00:00", "2090-03-15T03:30:00")
OBSERVERS_DEG = ((51.4769, -0.0005), (-33.8568, 151.2153), (0.0, -78.5), (78.2232, 15.6267))
DIRECTIONS_DEG = tuple((ra, dec) for dec in (30.0, -45.0) for ra in (0.0, 90.0, 180.0, 270.0))
UNIX_EPOCH = datetime(1970, 1, 1, tzinfo=UTC)
HIPPARCOS_EPOCH = Time("J1991.25", scale="tt")
STAR_EPOCH = Time(2_457_389.0, format="jd", scale="tt")
REFERENCE_STARS = (
    ("Sirius", 32349),
    ("Arcturus", 69673),
    ("Polaris", 11767),
    ("61 Cyg A", 104214),
    ("Groombridge 1830", 57939),
    ("epsilon Indi", 108870),
)
B1875_JD = 2_405_889.25855
GRID_STEP_DEG = 4
EDGE_MARGIN_DEG = 1 / 60
STAR_OBSERVERS_DEG = ((51.4769, -0.0005), (-33.867, 151.217))


def rows() -> list[list[str]]:
    output = []
    for iso in TIMES:
        instant = datetime.fromisoformat(iso).replace(tzinfo=UTC)
        unix_ms = (instant - UNIX_EPOCH) // timedelta(milliseconds=1)
        obstime = Time(iso, format="isot", scale="utc")
        for lat_deg, lon_east_deg in OBSERVERS_DEG:
            location = EarthLocation.from_geodetic(lon_east_deg * u.deg, lat_deg * u.deg, 0 * u.m)
            frame = AltAz(obstime=obstime, location=location, pressure=0 * u.hPa)
            for ra_deg, dec_deg in DIRECTIONS_DEG:
                horizontal = SkyCoord(ra_deg * u.deg, dec_deg * u.deg, frame="icrs").transform_to(
                    frame
                )
                output.append(
                    [
                        str(unix_ms),
                        repr(lat_deg),
                        repr(lon_east_deg),
                        repr(ra_deg),
                        repr(dec_deg),
                        f"{horizontal.alt.deg:.9f}",
                        f"{horizontal.az.deg:.9f}",
                    ]
                )
    return output


def star_rows(hipparcos: Path) -> list[list[str]]:
    with hipparcos.open(newline="") as file:
        catalogue = {int(row["hip"]): row for row in csv.DictReader(file)}
    output = []
    for name, hip in REFERENCE_STARS:
        if hip not in catalogue:
            raise SystemExit(f"HIP {hip} is missing from {hipparcos}")
        row = catalogue[hip]
        star = SkyCoord(
            ra=float(row["new_ra"]) * u.deg,
            dec=float(row["new_de"]) * u.deg,
            pm_ra_cosdec=float(row["new_pmra"]) * u.mas / u.yr,
            pm_dec=float(row["new_pmde"]) * u.mas / u.yr,
            distance=1e9 * u.pc,
            radial_velocity=0 * u.km / u.s,
            obstime=HIPPARCOS_EPOCH,
            frame="icrs",
        ).apply_space_motion(new_obstime=STAR_EPOCH)
        inputs = [
            name,
            repr(float(star.ra.deg)),
            repr(float(star.dec.deg)),
            repr(float(star.pm_ra_cosdec.to_value(u.mas / u.yr))),
            repr(float(star.pm_dec.to_value(u.mas / u.yr))),
        ]
        for case, iso in enumerate(CASES):
            time = Time(iso, scale="utc")
            unix_ms = round(float(time.unix) * 1000)
            time.delta_ut1_utc = 0.0
            moved = star.apply_space_motion(new_obstime=time)
            for lat_deg, lon_east_deg in STAR_OBSERVERS_DEG:
                location = EarthLocation.from_geodetic(lon_east_deg * u.deg, lat_deg * u.deg, 0)
                horizontal = moved.transform_to(
                    AltAz(obstime=time, location=location, pressure=0 * u.hPa)
                )
                output.append(
                    [
                        str(case),
                        *inputs,
                        str(unix_ms),
                        repr(lat_deg),
                        repr(lon_east_deg),
                        repr(float(horizontal.alt.deg)),
                        repr(float(horizontal.az.deg)),
                    ]
                )
    return output


def b1875_rows() -> list[list[str]]:
    matrix = erfa.pmat76(B1875_JD, 0.0)
    return [
        [repr(ra_deg), repr(dec_deg), *(f"{part:.15f}" for part in matrix @ direction)]
        for ra_deg, dec_deg in DIRECTIONS_DEG
        for direction in [erfa.s2c(np.radians(ra_deg), np.radians(dec_deg))]
    ]


def constellation_rows() -> list[list[str]]:
    points = np.array(
        [
            (ra_deg, dec_deg)
            for dec_deg in range(-88, 89, GRID_STEP_DEG)
            for ra_deg in range(0, 360, GRID_STEP_DEG)
        ],
        dtype=float,
    )
    corners = np.stack(
        [
            points
            + np.stack([ra / np.cos(np.radians(points[:, 1])), np.full(len(points), dec)], -1)
            for ra in (-EDGE_MARGIN_DEG, 0, EDGE_MARGIN_DEG)
            for dec in (-EDGE_MARGIN_DEG, 0, EDGE_MARGIN_DEG)
        ]
    )
    ra_deg, dec_deg = corners.reshape(-1, 2).T * u.deg
    names = get_constellation(SkyCoord(ra_deg, dec_deg), short_name=True).reshape(9, -1)
    return [
        [f"{ra_deg:g}", f"{dec_deg:g}", str(around[4])]
        for (ra_deg, dec_deg), around in zip(points, names.T, strict=True)
        if len(set(around)) == 1
    ]


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="astro_reference")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("horizontal").add_argument("out", type=Path)
    stars = commands.add_parser("stars")
    stars.add_argument("hipparcos", type=Path)
    stars.add_argument("out", type=Path)
    commands.add_parser("b1875").add_argument("out", type=Path)
    commands.add_parser("constellations").add_argument("out", type=Path)
    arguments = parser.parse_args(argv)
    iers.conf.auto_download = False
    iers.conf.iers_degraded_accuracy = "warn"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", AstropyWarning)
        warnings.simplefilter("ignore", erfa.ErfaWarning)
        if arguments.command == "horizontal":
            write(
                arguments.out,
                ["unix_ms", "lat_deg", "lon_east_deg", "ra_deg", "dec_deg", "alt_deg", "az_deg"],
                rows(),
            )
        elif arguments.command == "b1875":
            write(arguments.out, ["ra_deg", "dec_deg", "x", "y", "z"], b1875_rows())
        elif arguments.command == "constellations":
            write(arguments.out, ["ra_deg", "dec_deg", "abbreviation"], constellation_rows())
        else:
            write(
                arguments.out,
                [
                    "case",
                    "name",
                    "ra_deg",
                    "dec_deg",
                    "pm_ra_cosdec_mas_per_yr",
                    "pm_dec_mas_per_yr",
                    "unix_ms",
                    "latitude_deg",
                    "longitude_east_deg",
                    "alt_deg",
                    "az_deg",
                ],
                star_rows(arguments.hipparcos),
            )


if __name__ == "__main__":
    main()
