import argparse
import csv
import warnings
from collections.abc import Sequence
from datetime import UTC, datetime, timedelta
from pathlib import Path

import astropy.units as u
import erfa
from astropy.coordinates import AltAz, EarthLocation, SkyCoord
from astropy.time import Time
from astropy.utils import iers
from astropy.utils.exceptions import AstropyWarning

TIMES = ("1950-06-01T22:00:00", "2026-12-08T20:00:00", "2090-03-15T03:30:00")
OBSERVERS_DEG = ((51.4769, -0.0005), (-33.8568, 151.2153), (0.0, -78.5), (78.2232, 15.6267))
DIRECTIONS_DEG = tuple((ra, dec) for dec in (30.0, -45.0) for ra in (0.0, 90.0, 180.0, 270.0))
UNIX_EPOCH = datetime(1970, 1, 1, tzinfo=UTC)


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


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="astro_reference")
    parser.add_argument("--out", type=Path, required=True)
    arguments = parser.parse_args(argv)
    iers.conf.auto_download = False
    iers.conf.iers_degraded_accuracy = "warn"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", AstropyWarning)
        warnings.simplefilter("ignore", erfa.ErfaWarning)
        table = rows()
    with arguments.out.open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(
            ["unix_ms", "lat_deg", "lon_east_deg", "ra_deg", "dec_deg", "alt_deg", "az_deg"]
        )
        writer.writerows(table)


if __name__ == "__main__":
    main()
