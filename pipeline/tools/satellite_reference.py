import argparse
from collections.abc import Sequence
from datetime import UTC, datetime, timedelta
from math import degrees
from pathlib import Path

from skyfield.api import EarthSatellite, Loader, wgs84
from skyfield.functions import angle_between
from skyfield.timelib import Timescale

from syzygy_pipeline.__main__ import golden_orbits
from syzygy_pipeline.satellites import ELEMENTS, Satellite
from tools.ephemeris_reference import write

UNIX_EPOCH = datetime(1970, 1, 1, tzinfo=UTC)
TT_MINUS_UTC_S = 69.184
OBSERVERS_DEG = ((51.4769, -0.0005), (0.0, -78.5), (-33.8568, 151.2153), (78.2232, 15.6267))
HOURS_FROM_EPOCH = (-216, -24, 0, 1, 7.3, 72, 237.6)
UNUSED_FIELDS = {
    "MEAN_MOTION_DOT": "0",
    "MEAN_MOTION_DDOT": "0",
    "ELEMENT_SET_NO": "1",
    "EPHEMERIS_TYPE": "0",
    "CLASSIFICATION_TYPE": "U",
    "REV_AT_EPOCH": "1",
}
HEADER = (
    *("number", "epoch_unix_us", "turns_per_day", "eccentricity", "inclination_deg", "node_deg"),
    *("perigee_deg", "mean_anomaly_deg", "drag", "unix_ms", "lat_deg", "lon_east_deg"),
    *("x_km", "y_km", "z_km", "sun_x", "sun_y", "sun_z"),
    *("altitude_deg", "azimuth_deg", "distance_km", "height_km", "is_sunlit"),
    "phase_deg",
)


def propagator(satellite: Satellite, timescale: Timescale) -> EarthSatellite:
    return EarthSatellite.from_omm(
        timescale,
        UNUSED_FIELDS
        | {
            "OBJECT_NAME": satellite.name,
            "OBJECT_ID": f"{satellite.launch_year}-{satellite.launch_number:03}A",
            "NORAD_CAT_ID": str(satellite.number),
            "EPOCH": satellite.epoch.isoformat(timespec="microseconds"),
            "BSTAR": str(satellite.drag),
        }
        | dict(zip(ELEMENTS, map(str, satellite.elements), strict=True)),
    )


def place_rows(cache: Path) -> list[list[str]]:
    load = Loader(cache)
    kernel = load("de440s.bsp")
    timescale = load.timescale(delta_t=TT_MINUS_UTC_S)
    output = []
    for satellite in golden_orbits():
        epoch = satellite.epoch.replace(tzinfo=UTC)
        orbit = propagator(satellite, timescale)
        fields = [str(satellite.number), str((epoch - UNIX_EPOCH) // timedelta(microseconds=1))]
        fields += [*map(str, satellite.elements), str(satellite.drag)]
        for hours in HOURS_FROM_EPOCH:
            instant = epoch + timedelta(hours=hours)
            time = timescale.from_datetime(instant)
            error, position_km, _ = orbit.model.sgp4_tsince(hours * 60)
            if error:
                raise SystemExit(f"{satellite.name} after {hours} h: error {error}")
            sun_km = kernel["earth"].at(time).observe(kernel["sun"]).position.km
            sun = sun_km / (sun_km @ sun_km) ** 0.5
            seen = orbit.at(time)
            for lat_deg, lon_east_deg in OBSERVERS_DEG:
                place = wgs84.latlon(lat_deg, lon_east_deg)
                altitude, azimuth, distance = (orbit - place).at(time).altaz()
                to_place_km = (place - orbit).at(time).position.km
                phase_rad = angle_between(sun_km - seen.position.km, to_place_km)
                output.append(
                    [
                        *fields,
                        str((instant - UNIX_EPOCH) // timedelta(milliseconds=1)),
                        repr(lat_deg),
                        repr(lon_east_deg),
                        *(f"{axis:.6f}" for axis in position_km),
                        *(f"{axis:.9f}" for axis in sun),
                        f"{altitude.degrees:.6f}",
                        f"{azimuth.degrees:.6f}",
                        f"{distance.km:.6f}",
                        f"{wgs84.height_of(seen).km:.6f}",
                        str(int(seen.is_sunlit(kernel))),
                        f"{degrees(phase_rad):.4f}",
                    ]
                )
    return output


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="satellite_reference")
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    arguments = parser.parse_args(argv)
    write(arguments.out_dir / "satellites.csv", list(HEADER), place_rows(arguments.cache))


if __name__ == "__main__":
    main()
