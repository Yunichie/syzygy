import math
from collections import Counter, defaultdict
from collections.abc import Sequence
from dataclasses import dataclass
from statistics import median

from syzygy_pipeline.pack import StarRecord
from syzygy_pipeline.stars import GaiaRow, HipparcosRow, TychoRow, _separation_deg, v_from_g

GAIA_EPOCH, HIPPARCOS_EPOCH, TYCHO_EPOCH = 2016.0, 1991.25, 2000.0
MAS_PER_DEG = 3_600_000
FIT_RANGE_MAG = (-0.5, 3.5)
TYCHO_RANGE_MAG = (-0.2, 1.8)
POSITION_MATCH_RADIUS_DEG = 3 / 3600
DUPLICATE_RADIUS_DEG = 5 / 3600
COINCIDENT_RADIUS_DEG = 0.5 / 3600
POSITION_MATCH_MAG = 0.75


Group = list[GaiaRow | HipparcosRow | TychoRow | None]
Merged = tuple[StarRecord, dict[str, str], Group]


@dataclass(frozen=True)
class MergeReport:
    stars_per_combination: dict[str, int]
    joined_by_id: dict[str, int]
    joined_by_position: dict[str, int]
    sources_per_field: dict[str, dict[str, int]]
    gaia_hipparcos_separation_median_mas: float | None
    gaia_hipparcos_separation_p95_mas: float | None
    hipparcos_minus_gaia_v_median_mag: float | None
    hipparcos_minus_gaia_v_abs_median_mag: float | None
    hipparcos_minus_gaia_v_abs_p95_mag: float | None
    fit_coefficients: tuple[float, float, float, float] | None
    fit_star_count: int
    fit_rms_mag: float | None
    brightest_v_mag: float | None
    faintest_v_mag: float | None
    suspected_duplicates: int
    brightest_suspected_duplicates: list[tuple[float, str, int]]


def propagate(
    ra_deg: float,
    dec_deg: float,
    pm_ra_cosdec_mas_per_yr: float | None,
    pm_dec_mas_per_yr: float | None,
    from_year: float,
    to_year: float,
) -> tuple[float, float]:
    years = to_year - from_year
    dec_deg += (pm_dec_mas_per_yr or 0.0) * years / MAS_PER_DEG
    ra_deg += (
        (pm_ra_cosdec_mas_per_yr or 0.0) * years / MAS_PER_DEG / math.cos(math.radians(dec_deg))
    )
    ra_deg %= 360.0
    return (0.0 if ra_deg == 360.0 else ra_deg), dec_deg


def fit_b_v_from_bp_rp(
    pairs: Sequence[tuple[float, float]],
) -> tuple[float, float, float, float]:
    rows = [
        [sum(x ** (i + j) for x, _ in pairs) for j in range(4)] + [sum(y * x**i for x, y in pairs)]
        for i in range(4)
    ]
    for pivot in range(4):
        for row in range(4):
            if row != pivot:
                factor = rows[row][pivot] / rows[pivot][pivot]
                rows[row] = [a - factor * b for a, b in zip(rows[row], rows[pivot], strict=True)]
    c0, c1, c2, c3 = (rows[i][4] / rows[i][i] for i in range(4))
    return c0, c1, c2, c3


def _cubic(coefficients: Sequence[float], x: float) -> float:
    return sum(c * x**power for power, c in enumerate(coefficients))


def _clamp(value: float, limits: tuple[float, float]) -> float:
    return min(max(value, limits[0]), limits[1])


def _tycho_key(tyc: str) -> int:
    region, number, component = map(int, tyc.split("-"))
    return 2 * 10**19 + region * 10**6 + number * 10 + component


def _median_and_p95(values: Sequence[float]) -> tuple[float | None, float | None]:
    if not values:
        return None, None
    ordered = sorted(values)
    return median(ordered), ordered[math.ceil(0.95 * len(ordered)) - 1]


def _star(
    gaia: GaiaRow | None,
    hipparcos: HipparcosRow | None,
    tycho: TychoRow | None,
    fit: tuple[float, float, float, float] | None,
) -> tuple[StarRecord, dict[str, str]]:
    if gaia and gaia.ruwe is not None and gaia.ruwe < 1.4 and gaia.g_mag >= 3.0:
        astrometry, best, epoch = "gaia", gaia, GAIA_EPOCH
    elif hipparcos:
        astrometry, best, epoch = "hipparcos", hipparcos, HIPPARCOS_EPOCH
    elif tycho:
        astrometry, best, epoch = "tycho2", tycho, TYCHO_EPOCH
    else:
        astrometry, best, epoch = "gaia_any", gaia, GAIA_EPOCH
    ra_deg, dec_deg = propagate(
        best.ra_deg,
        best.dec_deg,
        best.pm_ra_cosdec_mas_per_yr,
        best.pm_dec_mas_per_yr,
        epoch,
        GAIA_EPOCH,
    )
    tycho_colour = (
        _clamp(tycho.bt_mag - tycho.vt_mag, TYCHO_RANGE_MAG)
        if tycho and tycho.bt_mag is not None and tycho.vt_mag is not None
        else None
    )

    if hipparcos and hipparcos.v_mag is not None:
        v_source, v_mag = "hipparcos", hipparcos.v_mag
    elif gaia and gaia.bp_rp_mag is not None:
        v_source, v_mag = "gaia", v_from_g(gaia.g_mag, gaia.bp_rp_mag)
    elif tycho and tycho_colour is not None:
        v_source, v_mag = "tycho2", tycho.vt_mag - 0.090 * tycho_colour
    elif gaia:
        v_source, v_mag = "gaia_g", gaia.g_mag
    elif tycho and tycho.vt_mag is not None:
        v_source, v_mag = "tycho2_vt", tycho.vt_mag
    else:
        v_source, v_mag = "none", math.inf

    if hipparcos and hipparcos.b_v_mag is not None:
        b_v_source, b_v_mag = "hipparcos", hipparcos.b_v_mag
    elif gaia and gaia.bp_rp_mag is not None and fit:
        b_v_source, b_v_mag = "gaia", _cubic(fit, _clamp(gaia.bp_rp_mag, FIT_RANGE_MAG))
    elif tycho_colour is not None:
        b_v_source, b_v_mag = "tycho2", 0.850 * tycho_colour
    else:
        b_v_source, b_v_mag = "none", None

    if gaia:
        key = gaia.source_id
    elif hipparcos:
        key = 10**19 + hipparcos.hip
    else:
        key = _tycho_key(tycho.tyc)
    star = StarRecord(
        source_id=key,
        ra_deg=ra_deg,
        dec_deg=dec_deg,
        pm_ra_cosdec_mas_per_yr=best.pm_ra_cosdec_mas_per_yr,
        pm_dec_mas_per_yr=best.pm_dec_mas_per_yr,
        parallax_mas=0.0 if astrometry == "tycho2" else best.parallax_mas,
        v_mag=v_mag,
        b_v_mag=b_v_mag,
        hip=hipparcos.hip if hipparcos else None,
        tyc=tycho.tyc if tycho else None,
    )
    combination = "+".join(
        name for name, row in (("gaia", gaia), ("hipparcos", hipparcos), ("tycho2", tycho)) if row
    )
    return star, {
        "combination": combination,
        "astrometry": astrometry,
        "v": v_source,
        "b_v": b_v_source,
    }


def _bands(groups: Sequence[Group]) -> defaultdict[int, list[Group]]:
    bands = defaultdict(list)
    for group in groups:
        bands[math.floor(group[0].dec_deg * 10)].append(group)
    return bands


def _nearby(bands: defaultdict[int, list[Group]], dec_deg: float) -> list[Group]:
    band = math.floor(dec_deg * 10)
    return bands[band - 1] + bands[band] + bands[band + 1]


def _join_by_position(
    bands: defaultdict[int, list[Group]], lone_groups: Sequence[Group], slot: int
) -> list[Group]:
    left = []
    for star, group in sorted(
        ((_star(*group, None)[0], group) for group in lone_groups),
        key=lambda item: (item[0].v_mag, item[0].source_id),
    ):
        candidates = []
        for gaia in _nearby(bands, star.dec_deg):
            separation_deg = _separation_deg(
                star.ra_deg, star.dec_deg, gaia[0].ra_deg, gaia[0].dec_deg
            )
            gaia_v_mag = v_from_g(gaia[0].g_mag, gaia[0].bp_rp_mag)
            if (
                gaia[slot] is None
                and separation_deg <= POSITION_MATCH_RADIUS_DEG
                and (
                    separation_deg <= COINCIDENT_RADIUS_DEG
                    or abs(star.v_mag - gaia_v_mag) <= POSITION_MATCH_MAG
                )
            ):
                candidates.append((separation_deg, gaia[0].source_id, gaia))
        if candidates:
            min(candidates)[2][slot] = group[slot]
        else:
            left.append(group)
    return left


def _suspected_duplicates(merged: Sequence[Merged]) -> list[tuple[float, str, int]]:
    bands = _bands([[star] for star, _, group in merged if group[0]])
    pairs = []
    for star, _, (gaia, hipparcos, tycho) in merged:
        if gaia:
            continue
        for (other,) in _nearby(bands, star.dec_deg):
            separation_deg = _separation_deg(star.ra_deg, star.dec_deg, other.ra_deg, other.dec_deg)
            if separation_deg <= DUPLICATE_RADIUS_DEG and (
                separation_deg <= COINCIDENT_RADIUS_DEG
                or abs(star.v_mag - other.v_mag) <= POSITION_MATCH_MAG
            ):
                name = f"HIP {hipparcos.hip}" if hipparcos else f"TYC {tycho.tyc}"
                pairs.append((star.v_mag, name, other.source_id))
                break
    return sorted(pairs)


def merge(
    gaia: Sequence[GaiaRow],
    hipparcos: Sequence[HipparcosRow],
    tycho: Sequence[TychoRow],
    v_limit_mag: float,
) -> tuple[list[StarRecord], MergeReport]:
    for claimed in (
        [row.source_id for row in gaia],
        [row.hip for row in gaia if row.hip is not None],
        [row.tyc for row in gaia if row.tyc is not None],
    ):
        if len(claimed) != len(set(claimed)):
            raise ValueError("a source, HIP or TYC identifier appears in two Gaia rows")
    hipparcos_by_id = {row.hip: row for row in hipparcos}
    gaia = [row for row in gaia if row.hip is None or row.hip in hipparcos_by_id]
    tycho_by_id = {row.tyc: row for row in tycho}
    groups = [
        [row, hipparcos_by_id.get(row.hip), tycho_by_id.get(row.tyc)]
        for row in sorted(gaia, key=lambda row: row.source_id)
    ]
    joined_hip = {row.hip for _, row, _ in groups if row}
    joined_tyc = {row.tyc for _, _, row in groups if row}
    joined_by_id = {"hipparcos": len(joined_hip), "tycho2": len(joined_tyc)}
    bands = _bands(groups)
    lone_hipparcos = _join_by_position(
        bands, [[None, row, None] for row in hipparcos if row.hip not in joined_hip], 1
    )
    lone_tycho = _join_by_position(
        bands, [[None, None, row] for row in tycho if row.tyc not in joined_tyc], 2
    )
    joined_by_position = {
        "hipparcos": len(hipparcos) - len(joined_hip) - len(lone_hipparcos),
        "tycho2": len(tycho) - len(joined_tyc) - len(lone_tycho),
    }
    groups += lone_hipparcos + lone_tycho

    fit_pairs = [
        (gaia_row.bp_rp_mag, hipparcos_row.b_v_mag)
        for gaia_row, hipparcos_row, _ in groups
        if gaia_row
        and hipparcos_row
        and gaia_row.bp_rp_mag is not None
        and hipparcos_row.b_v_mag is not None
        and FIT_RANGE_MAG[0] <= gaia_row.bp_rp_mag <= FIT_RANGE_MAG[1]
    ]
    fit = fit_b_v_from_bp_rp(fit_pairs) if len(fit_pairs) >= 4 else None

    merged = sorted(
        ((*_star(*group, fit), group) for group in groups),
        key=lambda item: (item[0].v_mag, item[0].source_id),
    )
    merged = [item for item in merged if item[0].v_mag <= v_limit_mag]
    stars = [star for star, _, _ in merged]
    separations_mas, v_differences_mag = [], []
    for _, _, (gaia_row, hipparcos_row, _) in merged:
        if not (gaia_row and hipparcos_row):
            continue
        ra_deg, dec_deg = propagate(
            hipparcos_row.ra_deg,
            hipparcos_row.dec_deg,
            hipparcos_row.pm_ra_cosdec_mas_per_yr,
            hipparcos_row.pm_dec_mas_per_yr,
            HIPPARCOS_EPOCH,
            GAIA_EPOCH,
        )
        separations_mas.append(
            _separation_deg(gaia_row.ra_deg, gaia_row.dec_deg, ra_deg, dec_deg) * MAS_PER_DEG
        )
        if hipparcos_row.v_mag is not None:
            v_differences_mag.append(
                hipparcos_row.v_mag - v_from_g(gaia_row.g_mag, gaia_row.bp_rp_mag)
            )
    separation_median_mas, separation_p95_mas = _median_and_p95(separations_mas)
    v_abs_median_mag, v_abs_p95_mag = _median_and_p95([abs(d) for d in v_differences_mag])
    duplicates = _suspected_duplicates(merged)
    report = MergeReport(
        stars_per_combination=dict(sorted(Counter(s["combination"] for _, s, _ in merged).items())),
        joined_by_id=joined_by_id,
        joined_by_position=joined_by_position,
        sources_per_field={
            field: dict(sorted(Counter(s[field] for _, s, _ in merged).items()))
            for field in ("astrometry", "v", "b_v")
        },
        gaia_hipparcos_separation_median_mas=separation_median_mas,
        gaia_hipparcos_separation_p95_mas=separation_p95_mas,
        hipparcos_minus_gaia_v_median_mag=median(v_differences_mag) if v_differences_mag else None,
        hipparcos_minus_gaia_v_abs_median_mag=v_abs_median_mag,
        hipparcos_minus_gaia_v_abs_p95_mag=v_abs_p95_mag,
        fit_coefficients=fit,
        fit_star_count=len(fit_pairs),
        fit_rms_mag=math.sqrt(sum((y - _cubic(fit, x)) ** 2 for x, y in fit_pairs) / len(fit_pairs))
        if fit
        else None,
        brightest_v_mag=stars[0].v_mag if stars else None,
        faintest_v_mag=stars[-1].v_mag if stars else None,
        suspected_duplicates=len(duplicates),
        brightest_suspected_duplicates=duplicates[:10],
    )
    return stars, report
