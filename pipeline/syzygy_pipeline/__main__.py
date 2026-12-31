import argparse
import csv
import math
import tomllib
from collections.abc import Sequence
from dataclasses import replace
from datetime import UTC, datetime
from decimal import Decimal
from pathlib import Path

import numpy as np

from syzygy_pipeline import (
    asteroids,
    cities,
    colours,
    constellations,
    deep_sky,
    ephemeris,
    faint,
    galaxy_pack,
    merge,
    names,
    pack,
    regalade,
    satellites,
    star_facts,
    stars,
    zones,
)
from syzygy_pipeline.fetch import download, fetch
from syzygy_pipeline.maps import MAPS, RING, prepare, prepare_ring
from syzygy_pipeline.milky_way import (
    MILKY_WAY,
    MILKY_WAY_MAP_ID,
    encode_picture,
    picture,
    read_light,
)
from syzygy_pipeline.showers import MeteorShower, read_showers

PIPELINE = Path(__file__).parent.parent
BRIGHT_STARS = PIPELINE / "reference" / "bright-stars.csv"
STAR_NAMES = PIPELINE / "reference" / "star-names.csv"
STAR_NUMBERS = PIPELINE / "reference" / "star-numbers.csv"
CITIES = PIPELINE / "reference" / "cities.csv"
ASTEROIDS = PIPELINE / "reference" / "asteroids.csv"
SATELLITE_MAGNITUDES = PIPELINE / "reference" / "satellite-magnitudes.csv"
NICKNAMES = PIPELINE / "reference" / "nicknames.csv"
CONSTELLATION_LINES = PIPELINE / "reference" / "constellation-lines.csv"
V_LIMIT_MAG = 8.0
CORE_STAR_COUNT = range(40_000, 60_001)
FAINT_V_LIMIT_MAG = 12.3
FAINT_STAR_COUNT = range(2_900_000, 3_100_001)
GALAXY_COUNT = 2_300_000
GALAXY_BANDS = 49
SOURCES = {
    "gaia_dr3_bright": "Gaia DR3 (ESA/Gaia/DPAC), stars and Milky Way",
    "hipparcos": "Hipparcos (ESA)",
    "tycho2": "Tycho-2 (ESA)",
}
CELESTRAK = "https://celestrak.org/NORAD/elements/gp.php?FORMAT=csv&GROUP="
GCAT = "https://planet4589.org/space/gcat/tsv/cat/satcat.tsv"
CELESTRAK_MAX_AGE_S, GCAT_MAX_AGE_S = 2 * 3600, 7 * 86_400
SHOWER_SOURCES = {
    "jenniskens_1994": "Meteor shower peaks and hourly rates",
    "jenniskens_2016": "Meteor shower radiants and one peak",
}


def read_stars(path: Path) -> list[pack.StarRecord]:
    with path.open(newline="") as file:
        return [
            pack.StarRecord(
                source_id=int(row["source_id"]),
                ra_deg=float(row["ra_deg"]),
                dec_deg=float(row["dec_deg"]),
                pm_ra_cosdec_mas_per_yr=stars.optional_float(row["pm_ra_cosdec_mas_per_yr"]),
                pm_dec_mas_per_yr=stars.optional_float(row["pm_dec_mas_per_yr"]),
                v_mag=float(row["v_mag"]),
                b_v_mag=stars.optional_float(row["b_v_mag"]),
                hip=int(row["hip"]) if row["hip"] else None,
                tyc=row["tyc"] or None,
            )
            for row in csv.DictReader(file)
        ]


def read_lines(path: Path) -> list[tuple[str, int, int]]:
    with path.open(newline="") as file:
        return [
            (row["constellation"], int(row["hip_a"]), int(row["hip_b"]))
            for row in csv.DictReader(file)
        ]


def _golden_series() -> list[pack.SeriesRecord]:
    places_km = {10: (0.0, 0.0, 0.0), 3: (149_597_870.7, 0.0, 0.0), 301: (384_400.0, 0.0, 0.0)}

    def at_km(naif_id: int) -> tuple[float, float, float]:
        return places_km.get(naif_id, (0.0, 1e8 * naif_id, 0.0))

    return [
        pack.SeriesRecord(
            naif_id,
            ephemeris.START_JD,
            ephemeris.END_JD - ephemeris.START_JD,
            1.0,
            np.array([[[round(axis)] for axis in at_km(naif_id)]], np.int32),
        )
        for naif_id in ephemeris.ORDER
    ]


def golden(stars: Path, out: Path) -> None:
    records = read_stars(stars)
    pack.write_pack(
        out,
        "golden",
        1,
        [
            (
                pack.MANIFEST,
                pack.encode_manifest(
                    [
                        ("pack", "golden"),
                        ("licence", "CC0-1.0"),
                        ("source", "Test stars, CC0 1.0"),
                        ("credit", "Syzygy"),
                    ]
                ),
            ),
            (pack.STARS, pack.encode_stars(records)),
            (pack.STAR_COLOURS, pack.encode_colours(-0.5, 1.0, [(0, 0, 1), (0, 1, 0), (1, 0, 0)])),
            (99, b"ignore me"),
            (pack.EPHEMERIS, pack.encode_ephemeris(81.3, _golden_series())),
            (
                pack.TIME_ZONES,
                pack.encode_zones(
                    [
                        ("Asia/Calcutta", 81120, 318120),
                        ("Asia/Kolkata", 81120, 318120),
                        ("Australia/Sydney", -121920, 544380),
                        ("Europe/London", 185430, -451),
                    ]
                ),
            ),
            (pack.DESIGNATIONS, pack.encode_designations(records)),
            (pack.NAMES, pack.encode_names(records, {87937: "Barnard’s Star", 32349: "Sirius"})),
            (pack.CONSTELLATION_LINES, pack.LINE.pack(0, 1, 1) + pack.LINE.pack(1, 2, 0)),
            (
                pack.CONSTELLATIONS,
                pack.encode_constellations([("Boo", "Boötes", 0, 0), ("Ori", "Orion", 90, 0)]),
            ),
            (
                pack.CONSTELLATION_BOUNDARIES,
                pack.encode_boundaries(
                    [
                        constellations.BoundaryRow(0, 86_400, 0, "Boo"),
                        constellations.BoundaryRow(0, 86_400, -5_400, "Ori"),
                    ],
                    ["Boo", "Ori"],
                ),
            ),
            (
                pack.NICKNAMES,
                pack.encode_nicknames(
                    records, ["Boo", "Ori"], [("HIP 32349", "Dog Star"), ("Ori", "Hunter")]
                ),
            ),
            (
                pack.METEOR_SHOWERS,
                pack.encode_showers(
                    [
                        MeteorShower("Lyrids", 45, 270, 30, 20.8, "Test"),
                        MeteorShower("Southern Delta Aquariids", 120, 315, -45, 30.4, "Test"),
                    ]
                ),
            ),
            (pack.BODY_MAPS, pack.encode_maps([(4, b"Jupiter"), (9, b"ring")])),
            *pack.encode_star_facts(
                [
                    pack.StarFacts(48915, 2491, 151881, 8.5, True, "A0m", ("α CMa", "9 CMa")),
                    pack.StarFacts(distance_ly=500.0, spectral_type="M4"),
                    pack.StarFacts(hd=7, spectral_type="A0m"),
                    pack.StarFacts(),
                ]
            ),
        ],
    )


def _write_cities(
    out: Path,
    pack_id: str,
    manifest: Sequence[tuple[str, str]],
    known: Sequence[cities.City],
    zone_places: Sequence[tuple[str, int, int]],
) -> None:
    sections = [
        (pack.MANIFEST, pack.encode_manifest(manifest)),
        *pack.encode_cities(known, zone_places),
    ]
    pack.write_pack(out, pack_id, 1, sections)


def _write_deep_sky(
    out: Path,
    pack_id: str,
    manifest: Sequence[tuple[str, str]],
    objects: Sequence[deep_sky.DeepSkyObject],
) -> None:
    pack.write_pack(
        out,
        pack_id,
        1,
        [
            (pack.MANIFEST, pack.encode_manifest(manifest)),
            (pack.DEEP_SKY, pack.encode_deep_sky(objects)),
            (
                pack.DEEP_SKY_DESIGNATIONS,
                pack.encode_labels(each.designations for each in objects),
            ),
            (pack.NAMES, pack.encode_labels(each.names for each in objects)),
        ],
    )


def golden_deep_sky(out: Path) -> None:
    _write_deep_sky(
        out,
        "golden-deep-sky",
        [
            ("pack", "golden-deep-sky"),
            ("licence", "CC0-1.0"),
            ("source", "Test objects, CC0 1.0"),
            ("credit", "Syzygy"),
        ],
        [
            deep_sky.DeepSkyObject(*row, constellation="")
            for row in (
                (60, 20, 3, 100, None, None, 2.0, 1, 2.0, ("M 201", "NGC 9001"), ("Test Cluster",)),
                (
                    *(10, 40, 1, 180, 60, 35, 3.5, 1, 3.5),
                    ("M 202", "NGC 9002", "M 203"),
                    ("Test Galaxy",),
                ),
                (200, -30, 4, 20, 20, None, 6.0, 1, 6.0, ("NGC 9003",), ()),
                (85, -2, 9, None, None, None, None, 0, 8.0, ("B 901",), ("Test Darkness",)),
                (190, 12, 1, 2, 1, 90, 12.76, 2, 12.0, ("NGC 9004",), ()),
            )
        ],
    )


def _write_faint_stars(
    out: Path,
    pack_id: str,
    manifest: Sequence[tuple[str, str]],
    known: Sequence[pack.StarRecord],
) -> None:
    sections = [
        (pack.MANIFEST, pack.encode_manifest(manifest)),
        *faint.encode(known),
    ]
    pack.write_pack(out, pack_id, 1, sections)


def golden_faint_stars(out: Path) -> None:
    _write_faint_stars(
        out,
        "golden-faint",
        [
            ("pack", "golden-faint"),
            ("licence", "CC0-1.0"),
            ("source", "Test faint stars, CC0 1.0"),
            ("credit", "Syzygy"),
        ],
        [
            pack.StarRecord(5 << 51 | 31249 << 35, 60, 20, None, None, 12.0, 0.65),
            pack.StarRecord(5 << 51 | 1 << 32 | 7 << 7, 61, 21, -20, 30, 8.5, None),
            pack.StarRecord(5 << 51 | 9 << 32 | 123_456 << 7, 67, 20, 0, 0, 10.25, 1.5),
            pack.StarRecord(9 << 51, 269.45, 4.74, -801.551, 10362.394, 9.54, 1.57, hip=87937),
            pack.StarRecord(10**19 + 4, 270, 5, None, None, 11.0, 0.0, hip=4),
        ],
    )


def _validate(
    core: Sequence[pack.StarRecord],
    rows: Sequence[tuple[float, ...]],
    report: merge.MergeReport,
) -> None:
    if len(core) not in CORE_STAR_COUNT:
        raise SystemExit(f"{len(core)} core stars, expected 40000-60000")
    for star in core:
        values = [value for value in vars(star).values() if isinstance(value, float)]
        if not all(map(math.isfinite, values)) or star.v_mag > V_LIMIT_MAG:
            raise SystemExit(f"invalid star {star}")
    hipparcos_stars = sum(star.hip is not None for star in core)
    if hipparcos_stars < 41_000:
        raise SystemExit(f"{hipparcos_stars} core stars with a HIP number, expected 41000+")
    if not all(math.isfinite(channel) for row in rows for channel in row):
        raise SystemExit("non-finite colour row")
    missing = stars.missing_bright_stars(core, BRIGHT_STARS)
    if missing:
        raise SystemExit(f"missing bright stars: {', '.join(missing)}")
    contributing = {name for key in report.stars_per_combination for name in key.split("+")}
    if contributing != {"gaia", "hipparcos", "tycho2"}:
        raise SystemExit(f"only {sorted(contributing)} contribute stars")
    separation_mas = report.gaia_hipparcos_separation_median_mas
    if separation_mas is None or separation_mas > 50:
        raise SystemExit(f"median Gaia-Hipparcos separation {separation_mas} mas, above 50")
    v_difference_mag = report.hipparcos_minus_gaia_v_abs_median_mag
    if v_difference_mag is None or v_difference_mag > 0.05:
        raise SystemExit(f"median |Hipparcos V - Gaia V| {v_difference_mag} mag, above 0.05")
    bright_duplicates = [pair for pair in report.brightest_suspected_duplicates if pair[0] < 6.5]
    if bright_duplicates:
        raise SystemExit(f"suspected duplicates brighter than V 6.5: {bright_duplicates}")


def _sources() -> dict:
    with (PIPELINE / "sources.toml").open("rb") as file:
        return tomllib.load(file)


def write_names(cache: Path, out: Path) -> None:
    sources = _sources()
    wikidata_names, several = names.read_names(fetch(sources["wikidata_star_names"], cache))
    iau_names = names.read_iau_names(fetch(sources["iau_star_names"], cache))
    print(
        f"{len(iau_names)} IAU names, {len(wikidata_names)} Wikidata names,"
        f" {several} HIP numbers with several Wikidata candidates"
    )
    names.write_star_names(out, wikidata_names | iau_names)


def _merged_stars(sources: dict, cache: Path) -> tuple[list[pack.StarRecord], merge.MergeReport]:
    gaia, hipparcos, tycho = (fetch(sources[name], cache) for name in SOURCES)
    tycho_rows, dropped_tycho = stars.read_tycho_rows(tycho)
    print(f"dropped_tycho2_rows: {dropped_tycho}")
    return merge.merge(
        stars.read_gaia_rows(gaia), stars.read_hipparcos_rows(hipparcos), tycho_rows, V_LIMIT_MAG
    )


def write_star_numbers(cache: Path, out: Path) -> None:
    sources = _sources()
    codes = [
        *star_facts.read_iau_codes(fetch(sources["iau_star_names"], cache)),
        *star_facts.read_wikidata_codes(fetch(sources["wikidata_star_numbers"], cache)),
    ]
    core, _ = _merged_stars(sources, cache)
    known = {star.hip for star in core}
    chosen = list(dict.fromkeys(code for code in codes if code[0] in known))
    star_facts.write_codes(out, chosen)
    print(f"{len(chosen)} star numbers, {out}")


def write_milky_way(cache: Path, out: Path) -> None:
    sources = _sources()
    _, report = _merged_stars(sources, cache)
    light = read_light(fetch(sources["gaia_dr3_light"], cache))
    out.write_bytes(encode_picture(picture(light, report.fit_coefficients)))


def build_core(cache: Path, out: Path) -> None:
    sources = _sources()
    core, report = _merged_stars(sources, cache)
    for name, value in vars(report).items():
        print(f"{name}: {value}")
    start_mag, step_mag, rows = colours.colour_table()
    _validate(core, rows, report)
    star_names = names.read_star_names(STAR_NAMES)
    print(f"{sum(star.hip in star_names for star in core)} named core stars")
    for difference in names.validate(core, star_names, BRIGHT_STARS):
        print(f"name differs: {difference}")
    nicknames = names.read_nicknames(NICKNAMES)
    lines = read_lines(CONSTELLATION_LINES)
    print(f"{len(lines)} constellation lines")
    sky_names = constellations.read_constellations()
    abbreviations = [abbreviation for abbreviation, *_ in sky_names]
    rows_1875 = constellations.read_boundaries()
    print(f"{len(sky_names)} constellations, {len(rows_1875)} boundary rows")
    showers = read_showers()
    print(f"{len(showers)} meteor showers")
    time_zones = zones.read_tzdata(fetch(sources["tzdata"], cache))
    zones.validate(time_zones)
    print(f"{len(time_zones)} time zones")
    ratio, series, fit_report = ephemeris.fit_ephemeris(fetch(sources["de440s"], cache))
    for naif_id, interval_days, degree, size, error in fit_report:
        unit = "km" if naif_id == ephemeris.EMB else "arcsec"
        print(
            f"ephemeris {naif_id}: {interval_days:g} d, degree {degree}, {size} bytes,"
            f" max error {error:.3f} {unit}"
        )
    maps = [
        (map_id, (prepare_ring if size == RING else prepare)(fetch(sources[name], cache), size))
        for name, (map_id, size) in MAPS.items()
    ]
    maps.append((MILKY_WAY_MAP_ID, MILKY_WAY.read_bytes()))
    ordered = pack.core_order(core)
    boundaries = constellations.read_boundaries()
    homes = {
        star.hip: constellations.holder(
            boundaries, constellations.unit_vectors(star.ra_deg, star.dec_deg)
        )
        for star in ordered
        if star.hip
    }
    facts = star_facts.join(
        ordered,
        star_facts.read_gaia_parallaxes(fetch(sources["gaia_dr3_parallaxes"], cache)),
        {
            row.source_id
            for row in stars.read_gaia_rows(fetch(sources["gaia_dr3_bright"], cache))
            if merge.is_well_measured(row)
        },
        star_facts.read_hipparcos_facts(fetch(sources["hipparcos_facts"], cache)),
        star_facts.star_numbers(star_facts.read_codes(STAR_NUMBERS), homes),
    )
    star_facts.validate(ordered, facts)
    print(f"{sum(each.distance_ly > 0 for each in facts)} stars with a distance")
    print(f"{len(maps)} maps, {sum(len(data) for _, data in maps)} bytes")
    manifest = [("pack", "core"), ("licence", "CC BY-NC 4.0")]
    for name, title in SOURCES.items():
        manifest += [
            ("source", f"{title}, {sources[name]['licence']}"),
            ("credit", sources[name]["credit"]),
        ]
    manifest += [
        ("source", "JPL DE440 (NASA/JPL-Caltech), fitted by Syzygy"),
        ("credit", "NASA/JPL-Caltech"),
        ("source", "IANA Time Zone Database, public domain"),
        ("credit", "IANA Time Zone Database"),
        ("source", "Wikidata, CC0 1.0"),
        ("credit", "Wikidata"),
        ("source", "IAU Catalog of Star Names (WGSN), public domain"),
        ("credit", "IAU Working Group on Star Names"),
        (
            "source",
            "Constellation figures, names and boundaries adapted from the IAU and Sky & Telescope"
            " charts (Roger Sinnott, Rick Fienberg, Alan MacRobert),"
            " CC BY 4.0, creativecommons.org/licenses/by/4.0",
        ),
        ("credit", sources["iau_constellations"]["credit"]),
        ("source", "Moon map: CGI Moon Kit, resized, public domain"),
        ("credit", sources["moon_map"]["credit"]),
        (
            "source",
            "Planet maps and Saturn's rings, resized, CC BY 4.0,"
            " creativecommons.org/licenses/by/4.0",
        ),
        ("credit", sources["jupiter_map"]["credit"]),
    ]
    for name, title in SHOWER_SOURCES.items():
        manifest += [
            ("source", f"{title}. {sources[name]['licence']}"),
            ("credit", sources[name]["credit"]),
        ]
    out.parent.mkdir(parents=True, exist_ok=True)
    pack.write_pack(
        out,
        "core",
        1,
        [
            (pack.MANIFEST, pack.encode_manifest(manifest)),
            (pack.STARS, pack.encode_stars(core)),
            (pack.STAR_COLOURS, pack.encode_colours(start_mag, step_mag, rows)),
            (pack.EPHEMERIS, pack.encode_ephemeris(ratio, series)),
            (pack.TIME_ZONES, pack.encode_zones(time_zones)),
            (pack.DESIGNATIONS, pack.encode_designations(core)),
            (pack.NAMES, pack.encode_names(core, star_names)),
            (pack.CONSTELLATION_LINES, pack.encode_lines(core, abbreviations, lines)),
            (pack.CONSTELLATIONS, pack.encode_constellations(sky_names)),
            (pack.CONSTELLATION_BOUNDARIES, pack.encode_boundaries(rows_1875, abbreviations)),
            (pack.NICKNAMES, pack.encode_nicknames(core, abbreviations, nicknames)),
            (pack.METEOR_SHOWERS, pack.encode_showers(showers)),
            (pack.BODY_MAPS, pack.encode_maps(maps)),
            *pack.encode_star_facts(facts),
        ],
    )
    print(f"{len(core)} stars, V {core[0].v_mag:.3f} to {core[-1].v_mag:.3f}, {out}")


def build_faint_stars(cache: Path, out: Path) -> None:
    sources = _sources()
    gaia, hipparcos = (
        fetch(sources[name], cache) for name in ("gaia_dr3_faint", "hipparcos_faint")
    )
    core, _ = _merged_stars(sources, cache)
    found, report = merge.merge(
        stars.read_gaia_rows(gaia), stars.read_hipparcos_rows(hipparcos), [], FAINT_V_LIMIT_MAG
    )
    for name, value in vars(report).items():
        print(f"{name}: {value}")
    known = faint.without_core(found, core)
    if len(known) not in FAINT_STAR_COUNT:
        raise SystemExit(f"{len(known)} faint stars, expected 2900000-3100000")
    manifest = [("pack", "faint-stars"), ("licence", "CC BY-NC 4.0")]
    for name, title in (
        ("gaia_dr3_faint", "Gaia DR3 (ESA/Gaia/DPAC)"),
        ("hipparcos_faint", "Hipparcos (ESA)"),
    ):
        manifest += [
            ("source", f"{title}, {sources[name]['licence']}"),
            ("credit", sources[name]["credit"]),
        ]
    out.parent.mkdir(parents=True, exist_ok=True)
    _write_faint_stars(out, "faint-stars", manifest, known)
    print(
        f"{len(known)} stars, V {known[0].v_mag:.3f} to {known[-1].v_mag:.3f},"
        f" {out.stat().st_size} bytes, {out}"
    )


def _write_asteroids(
    out: Path,
    pack_id: str,
    manifest: Sequence[tuple[str, str]],
    known: Sequence[asteroids.Asteroid],
    stored: asteroids.StoredOrbits,
) -> None:
    sections = [
        (pack.MANIFEST, pack.encode_manifest(manifest)),
        *pack.encode_asteroids(known, stored),
    ]
    pack.write_pack(out, pack_id, 1, sections)


def golden_asteroids(out: Path) -> None:
    known = [
        asteroids.Asteroid(1, "Ceres", 0, 3.34, 0.12, (2.77, 0.03, 0.07, 0.05, 0.2, 1.0)),
        asteroids.Asteroid(433, "Test Éros", 0, 10.4, 0.46, (1.46, -0.2, 0.1, 0.1, -0.05, 2.0)),
        asteroids.Asteroid(5000, "", 0, 8.5, -0.12, (3.1, 0.0, 0.0, 0.0, 0.0, 3.0)),
    ]
    orbits = np.repeat([[each.elements for each in known]], asteroids.YEARS, axis=0)
    orbits[:, 2, 0] *= 1 + 1e-5 * np.arange(asteroids.YEARS)
    turned = asteroids.YEAR_DAYS * np.sqrt(asteroids.GM[0] / orbits[:, :, 0] ** 3)
    orbits[1:, :, 5] += np.cumsum((turned[1:] + turned[:-1]) / 2, axis=0)
    orbits[:, :, 5] = np.remainder(orbits[:, :, 5], 2 * np.pi)
    orbits[26, 1] = 0
    _write_asteroids(
        out,
        "golden-asteroids",
        [
            ("pack", "golden-asteroids"),
            ("licence", "CC0-1.0"),
            ("source", "Test asteroids, CC0 1.0"),
            ("credit", "Syzygy"),
        ],
        known,
        asteroids.store_orbits(orbits, ephemeris.stored_planets(81.3, _golden_series())),
    )


def write_asteroids(cache: Path, out: Path) -> None:
    found = asteroids.choose_asteroids(fetch(_sources()["jpl_asteroids"], cache))
    asteroids.write_asteroids(found, out)
    print(f"{len(found)} asteroids, {out}")


def build_asteroids(cache: Path, out: Path) -> None:
    sources = _sources()
    known = asteroids.read_asteroids(ASTEROIDS)
    kernel = fetch(sources["de440s"], cache)
    orbits, errors = asteroids.yearly_orbits(known, kernel)
    median, most, worst = np.percentile(errors, [50, 99, 100])
    print(f"stored orbits miss by {median:.3f}' (median), {most:.3f}' (99%), {worst:.3f}' (worst)")
    for year, index in np.argwhere(errors > asteroids.MAX_ERROR_ARCMIN):
        print(f"hidden: {known[index].number} {known[index].name} in {2000 + year}")
    ratio, series, _ = ephemeris.fit_ephemeris(kernel)
    stored = asteroids.store_orbits(orbits, ephemeris.stored_planets(ratio, series))
    print(f"at most {asteroids.validate(known, stored.orbits, kernel):.3f}' from JPL Horizons")
    out.parent.mkdir(parents=True, exist_ok=True)
    manifest = [
        ("pack", "asteroids"),
        ("licence", "CC BY-NC 4.0"),
        ("source", "Asteroids: JPL Small-Body Database (NASA/JPL-Caltech), paths by Syzygy"),
        ("credit", sources["jpl_asteroids"]["credit"]),
    ]
    _write_asteroids(out, "asteroids", manifest, known, stored)
    print(f"{len(known)} asteroids, {out.stat().st_size} bytes, {out}")


def golden_orbits() -> list[satellites.Satellite]:
    station, rocket, other = satellites.Kind
    return [
        satellites.Satellite(
            number,
            name,
            launch_year,
            1,
            kind,
            is_bright,
            standard_mag,
            datetime(2026, 12, 8, 12),
            tuple(map(Decimal, elements.split())),
            Decimal(drag),
        )
        for number, name, launch_year, kind, is_bright, standard_mag, elements, drag in (
            (
                25544,
                "ISS (ZARYA)",
                1998,
                station,
                True,
                -1.8,
                "15.5 .0005 51.64 267 90 207",
                "1E-4",
            ),
            (48274, "CSS (TIANHE)", 2021, station, True, 0, "15.61 .0008 41.47 80 30 10", "1E-4"),
            (90001, "TEST-1", 1990, rocket, True, 3.7, "14.2 .001 98.6 250 120 200", "1E-4"),
            (90002, "TEST SAT", 2020, other, False, 5.5, "15.06 .0002 53.05 280 0 100", "1E-4"),
            (100003, "TEST FAR", 2026, other, False, 9, "2.006 .7 63.4 150 270 180", "0"),
        )
    ]


def next_golden_orbits() -> list[satellites.Satellite]:
    _, station, rocket, other, far = golden_orbits()
    renumbered = [replace(rocket, number=90), replace(other, number=433, name="STAR SAT 1")]
    return [*renumbered, station, far]


def many_golden_orbits() -> list[satellites.Satellite]:
    far = golden_orbits()[-1]
    return [
        replace(
            far,
            number=number,
            name=f"TEST {number}",
            standard_mag=1 + number * 37 % 60 / 10,
            elements=(
                Decimal(900 + number * 89 % 650) / 100,
                Decimal("0.001"),
                Decimal(number * 71 % 180),
                *(Decimal(number * step % 360) for step in (101, 223, 157)),
            ),
        )
        for number in range(1, 1_201)
    ]


GOLDEN_ORBITS = {"first": golden_orbits, "next": next_golden_orbits, "many": many_golden_orbits}


def golden_satellites(out: Path, which: str) -> None:
    manifest = [
        ("pack", "golden-satellites"),
        ("licence", "CC0-1.0"),
        ("source", "Test satellites, CC0 1.0"),
        ("credit", "Syzygy"),
    ]
    _write_satellites(out, manifest, GOLDEN_ORBITS[which]())


def build_satellites(cache: Path, out: Path, now: datetime) -> None:
    active, visual, satcat = (
        download(url, cache / name, max_age_s).read_bytes()
        for url, name, max_age_s in (
            (CELESTRAK + "active", "celestrak-active.csv", CELESTRAK_MAX_AGE_S),
            (CELESTRAK + "visual", "celestrak-visual.csv", CELESTRAK_MAX_AGE_S),
            (GCAT, "satcat.tsv", GCAT_MAX_AGE_S),
        )
    )
    known = satellites.choose(active, visual, satcat, SATELLITE_MAGNITUDES)
    satellites.check(known, now)
    manifest = [
        ("pack", "satellites"),
        ("licence", "see the credits"),
        ("source", "Satellite orbits"),
        ("credit", "US Space Command through Space-Track.org and CelesTrak"),
        ("source", "Satellite sizes, adapted"),
        ("credit", "J. McDowell, GCAT, planet4589.org/space/gcat, CC BY 4.0"),
        ("source", "Satellite brightness"),
        (
            "credit",
            "Heavens-Above; Mallama, Cole and others;"
            " RoBo6 (Kyselica and others) from Mini-MegaTORTORA data",
        ),
    ]
    out.parent.mkdir(parents=True, exist_ok=True)
    _write_satellites(out, manifest, known)
    print(
        f"{len(known)} satellites, {sum(each.is_bright for each in known)} bright,"
        f" newest orbit {max(each.epoch for each in known)}, {out.stat().st_size} bytes, {out}"
    )


def _write_satellites(
    out: Path, manifest: Sequence[tuple[str, str]], known: Sequence[satellites.Satellite]
) -> None:
    sections = [(pack.MANIFEST, pack.encode_manifest(manifest)), *pack.encode_satellites(known)]
    pack.write_pack(out, "satellites", 1, sections)


def _write_galaxies(
    out: Path,
    pack_id: str,
    manifest: Sequence[tuple[str, str]],
    galaxies: Sequence[deep_sky.DeepSkyObject],
    bands: int,
) -> None:
    sections = [
        (pack.MANIFEST, pack.encode_manifest(manifest)),
        *galaxy_pack.encode_galaxies(galaxies, bands),
    ]
    pack.write_pack(out, pack_id, 1, sections)


def golden_galaxies(out: Path) -> None:
    known = [
        ("PGC 101", 150, 10, 1.5, 0.5, 30, 14.0),
        ("WISEA J100004.80+100100.0", 150.02, 10.0167, None, None, None, 17.5),
        ("The Exemplar", 150.5, -30, 2.0, 2.0, 0, 11.0),
        ("2MASX J10022400-3012000", 150.6, -30.2, 0.4, 0.2, 90, 16.0),
        ("UGC 12", 300, 40, 0.8, 0.4, 120, 15.0),
        ("LCRS B195803.4+395200", 300.1, 40, 1.2, 1.2, 10, 15.0),
    ]
    galaxies = [
        deep_sky.DeepSkyObject(
            *(ra_deg, dec_deg, deep_sky.GALAXY, major, minor, angle),
            *(v_mag, deep_sky.V_BAND, v_mag, (name,), (), ""),
        )
        for name, ra_deg, dec_deg, major, minor, angle, v_mag in known
    ]
    _write_galaxies(
        out,
        "golden-galaxies",
        [
            ("pack", "golden-galaxies"),
            ("licence", "CC0-1.0"),
            ("source", "Test galaxies, CC0 1.0"),
            ("credit", "Syzygy"),
        ],
        galaxies,
        bands=2,
    )


def build_galaxies(cache: Path, out: Path) -> None:
    sources = _sources()
    known, _ = deep_sky.read_objects(
        [fetch(sources[name], cache) for name in ("openngc", "openngc_addendum")]
    )
    rows = regalade.download(sources["regalade"], cache)
    galaxies = regalade.choose(rows, known, GALAXY_COUNT)
    if len(galaxies) < GALAXY_COUNT:
        raise SystemExit(f"{len(galaxies)} galaxies, expected {GALAXY_COUNT}")
    out.parent.mkdir(parents=True, exist_ok=True)
    manifest = [
        ("pack", "galaxies"),
        ("licence", "None yet: not to be passed on until the authors of REGALADE agree"),
        ("source", "Galaxies: REGALADE"),
        ("credit", sources["regalade"]["credit"]),
    ]
    _write_galaxies(out, "galaxies", manifest, galaxies, GALAXY_BANDS)
    print(
        f"{len(galaxies)} galaxies, V {galaxies[0].mag:.3f} to {galaxies[-1].mag:.3f},"
        f" {out.stat().st_size} bytes, {out}"
    )


def build_deep_sky(cache: Path, out: Path) -> None:
    sources = _sources()
    objects, left_over = deep_sky.read_objects(
        [fetch(sources[name], cache) for name in ("openngc", "openngc_addendum")]
    )
    deep_sky.validate(objects, left_over)
    out.parent.mkdir(parents=True, exist_ok=True)
    _write_deep_sky(
        out,
        "deep-sky",
        [
            ("pack", "deep-sky"),
            ("licence", sources["openngc"]["licence"]),
            (
                "source",
                "Galaxies, nebulae and clusters: OpenNGC (github.com/mattiaverga/OpenNGC),"
                " adapted, CC BY-SA 4.0, creativecommons.org/licenses/by-sa/4.0",
            ),
            ("credit", sources["openngc"]["credit"]),
        ],
        objects,
    )
    print(f"{len(objects)} objects, second names without one: {left_over}, {out}")


def write_cities(cache: Path, out: Path) -> None:
    sources = _sources()
    found = cities.read_geonames(
        *(fetch(sources[name], cache) for name in ("geonames_cities", "geonames_regions"))
    )
    cities.write_cities(found, out)
    print(f"{len(found)} cities, {out}")


def build_cities(cache: Path, out: Path) -> None:
    sources = _sources()
    known = cities.read_cities(CITIES)
    time_zones = zones.read_tzdata(fetch(sources["tzdata"], cache))
    cities.validate(known, {name for name, *_ in time_zones})
    licence = sources["geonames_cities"]["licence"]
    out.parent.mkdir(parents=True, exist_ok=True)
    _write_cities(
        out,
        "cities",
        [
            ("pack", "cities"),
            ("licence", licence),
            (
                "source",
                "Cities and their time zones: GeoNames (geonames.org), adapted,"
                f" {licence}, creativecommons.org/licenses/by/4.0",
            ),
            ("credit", sources["geonames_cities"]["credit"]),
        ],
        known,
        [row for row in time_zones if row[0] not in cities.OLDER_ZONES],
    )
    print(f"{len(known)} cities, {out.stat().st_size} bytes, {out}")


def golden_cities(out: Path) -> None:
    _write_cities(
        out,
        "golden-cities",
        [
            ("pack", "golden-cities"),
            ("licence", "CC0-1.0"),
            ("source", "Test cities, CC0 1.0"),
            ("credit", "Syzygy"),
        ],
        [
            cities.City(*row)
            for row in (
                ("Paris", "North", "FR", "48.85", "2.35", 2_000_000, "Europe/Paris", ("Lutetia",)),
                (
                    *("Vienna", "Vienna", "AT", "48.2", "16.37", 1_700_000, "Europe/Vienna"),
                    ("Wien", "Vienne"),
                ),
                (
                    *("Köln", "Rhine", "DE", "50.93", "6.95", 1_000_000, "Europe/Berlin"),
                    ("Cologne", "Colonia"),
                ),
                (
                    "San Jose",
                    "California",
                    "US",
                    "37.34",
                    "-121.89",
                    990_000,
                    "America/Los_Angeles",
                    (),
                ),
                ("San José", "", "CR", "9.93", "-84.08", 335_000, "America/Costa_Rica", ()),
                ("Suva", "Central", "FJ", "-18.14", "178.44", 77_000, "Pacific/Fiji", ()),
                ("Paris", "Texas", "US", "33.66", "-95.56", 25_000, "America/Chicago", ()),
                ("Alert", "Nunavut", "CA", "82.5", "-62.35", 60, "America/Iqaluit", ()),
            )
        ],
        [("America/Nome", 232_204, -595_465), ("Pacific/Kiritimati", 6_720, -566_400)],
    )


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="syzygy_pipeline")
    commands = parser.add_subparsers(dest="command", required=True)
    golden_parser = commands.add_parser("golden", help="write the tiny golden test pack")
    golden_parser.add_argument("--stars", type=Path, required=True)
    golden_parser.add_argument("--out", type=Path, required=True)
    core_parser = commands.add_parser(
        "build-core", help="build the core pack: stars from ESA catalogues, ephemeris from DE440s"
    )
    core_parser.add_argument("--cache", type=Path, required=True)
    core_parser.add_argument("--out", type=Path, required=True)
    names_parser = commands.add_parser(
        "names", help="write the star names from the IAU and Wikidata to a CSV"
    )
    names_parser.add_argument("--cache", type=Path, required=True)
    names_parser.add_argument("--out", type=Path, required=True)
    numbers_parser = commands.add_parser(
        "star-numbers", help="write the star numbers from the IAU and Wikidata to a CSV"
    )
    numbers_parser.add_argument("--cache", type=Path, required=True)
    numbers_parser.add_argument("--out", type=Path, required=True)
    milky_way_parser = commands.add_parser(
        "milky-way", help="draw the Milky Way from Gaia's faint stars"
    )
    milky_way_parser.add_argument("--cache", type=Path, required=True)
    milky_way_parser.add_argument("--out", type=Path, required=True)
    faint_parser = commands.add_parser(
        "build-faint-stars", help="build the faint star pack from Gaia and Hipparcos"
    )
    faint_parser.add_argument("--cache", type=Path, required=True)
    faint_parser.add_argument("--out", type=Path, required=True)
    commands.add_parser(
        "golden-faint-stars", help="write the tiny golden faint star pack"
    ).add_argument("--out", type=Path, required=True)
    asteroids_parser = commands.add_parser(
        "asteroids", help="write the asteroids that get brightest from JPL's table to a CSV"
    )
    asteroids_parser.add_argument("--cache", type=Path, required=True)
    asteroids_parser.add_argument("--out", type=Path, required=True)
    asteroid_pack_parser = commands.add_parser("build-asteroids", help="build the asteroid pack")
    asteroid_pack_parser.add_argument("--cache", type=Path, required=True)
    asteroid_pack_parser.add_argument("--out", type=Path, required=True)
    commands.add_parser(
        "golden-asteroids", help="write the tiny golden asteroid pack"
    ).add_argument("--out", type=Path, required=True)
    galaxies_parser = commands.add_parser(
        "build-galaxies", help="build the galaxy pack from REGALADE"
    )
    galaxies_parser.add_argument("--cache", type=Path, required=True)
    galaxies_parser.add_argument("--out", type=Path, required=True)
    commands.add_parser("golden-galaxies", help="write the tiny golden galaxy pack").add_argument(
        "--out", type=Path, required=True
    )
    satellites_parser = commands.add_parser(
        "build-satellites", help="build the satellite pack from today's orbits"
    )
    satellites_parser.add_argument("--cache", type=Path, required=True)
    satellites_parser.add_argument("--out", type=Path, required=True)
    golden_satellites_parser = commands.add_parser(
        "golden-satellites", help="write the tiny golden satellite pack"
    )
    golden_satellites_parser.add_argument("--out", type=Path, required=True)
    golden_satellites_parser.add_argument(
        "--which", choices=GOLDEN_ORBITS, default="first", help="which of the test packs to write"
    )
    deep_sky_parser = commands.add_parser(
        "build-deep-sky", help="build the deep-sky pack from OpenNGC"
    )
    deep_sky_parser.add_argument("--cache", type=Path, required=True)
    deep_sky_parser.add_argument("--out", type=Path, required=True)
    commands.add_parser("golden-deep-sky", help="write the tiny golden deep-sky pack").add_argument(
        "--out", type=Path, required=True
    )
    cities_parser = commands.add_parser("cities", help="write the cities from GeoNames to a CSV")
    cities_parser.add_argument("--cache", type=Path, required=True)
    cities_parser.add_argument("--out", type=Path, required=True)
    cities_pack_parser = commands.add_parser("build-cities", help="build the cities pack")
    cities_pack_parser.add_argument("--cache", type=Path, required=True)
    cities_pack_parser.add_argument("--out", type=Path, required=True)
    commands.add_parser("golden-cities", help="write the tiny golden cities pack").add_argument(
        "--out", type=Path, required=True
    )
    arguments = parser.parse_args(argv)
    if arguments.command == "golden":
        golden(arguments.stars, arguments.out)
    elif arguments.command == "names":
        write_names(arguments.cache, arguments.out)
    elif arguments.command == "star-numbers":
        write_star_numbers(arguments.cache, arguments.out)
    elif arguments.command == "milky-way":
        write_milky_way(arguments.cache, arguments.out)
    elif arguments.command == "build-faint-stars":
        build_faint_stars(arguments.cache, arguments.out)
    elif arguments.command == "golden-faint-stars":
        golden_faint_stars(arguments.out)
    elif arguments.command == "asteroids":
        write_asteroids(arguments.cache, arguments.out)
    elif arguments.command == "build-asteroids":
        build_asteroids(arguments.cache, arguments.out)
    elif arguments.command == "golden-asteroids":
        golden_asteroids(arguments.out)
    elif arguments.command == "build-galaxies":
        build_galaxies(arguments.cache, arguments.out)
    elif arguments.command == "golden-galaxies":
        golden_galaxies(arguments.out)
    elif arguments.command == "build-satellites":
        now = datetime.now(UTC).replace(tzinfo=None)
        build_satellites(arguments.cache, arguments.out, now)
    elif arguments.command == "golden-satellites":
        golden_satellites(arguments.out, arguments.which)
    elif arguments.command == "build-deep-sky":
        build_deep_sky(arguments.cache, arguments.out)
    elif arguments.command == "golden-deep-sky":
        golden_deep_sky(arguments.out)
    elif arguments.command == "cities":
        write_cities(arguments.cache, arguments.out)
    elif arguments.command == "build-cities":
        build_cities(arguments.cache, arguments.out)
    elif arguments.command == "golden-cities":
        golden_cities(arguments.out)
    else:
        build_core(arguments.cache, arguments.out)


if __name__ == "__main__":
    main()
