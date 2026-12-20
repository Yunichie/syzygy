import csv
import math
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from pathlib import Path

from syzygy_pipeline.pack import StarRecord

MATCH_RADIUS_DEG = 60 / 3600
MATCH_MAG = 1.0


def v_from_g(g_mag: float, bp_rp_mag: float | None) -> float:
    if bp_rp_mag is None:
        return g_mag
    x = min(max(bp_rp_mag, -0.5), 5.0)
    return g_mag - (-0.02704 + 0.01424 * x - 0.2156 * x**2 + 0.01426 * x**3)


def _optional(cell: str) -> float | None:
    return float(cell) if cell else None


@dataclass(frozen=True)
class GaiaRow:
    source_id: int
    ra_deg: float
    dec_deg: float
    pm_ra_cosdec_mas_per_yr: float | None
    pm_dec_mas_per_yr: float | None
    parallax_mas: float | None
    g_mag: float
    bp_rp_mag: float | None
    ruwe: float | None
    hip: int | None
    tyc: str | None


@dataclass(frozen=True)
class HipparcosRow:
    hip: int
    ra_deg: float
    dec_deg: float
    pm_ra_cosdec_mas_per_yr: float | None
    pm_dec_mas_per_yr: float | None
    parallax_mas: float | None
    v_mag: float | None
    b_v_mag: float | None


@dataclass(frozen=True)
class TychoRow:
    tyc: str
    ra_deg: float
    dec_deg: float
    pm_ra_cosdec_mas_per_yr: float | None
    pm_dec_mas_per_yr: float | None
    bt_mag: float | None
    vt_mag: float | None


def _read_csv(path: Path) -> list[dict[str, str]]:
    with path.open(newline="") as file:
        return list(csv.DictReader(file))


def read_gaia_rows(path: Path) -> list[GaiaRow]:
    return [
        GaiaRow(
            source_id=int(row["source_id"]),
            ra_deg=float(row["ra"]),
            dec_deg=float(row["dec"]),
            pm_ra_cosdec_mas_per_yr=_optional(row["pmra"]),
            pm_dec_mas_per_yr=_optional(row["pmdec"]),
            parallax_mas=_optional(row["parallax"]),
            g_mag=float(row["phot_g_mean_mag"]),
            bp_rp_mag=_optional(row["bp_rp"]),
            ruwe=_optional(row["ruwe"]),
            hip=int(row["hip"]) if row["hip"] else None,
            tyc=row["tyc"] or None,
        )
        for row in _read_csv(path)
    ]


def read_hipparcos_rows(path: Path) -> list[HipparcosRow]:
    rows = []
    for row in _read_csv(path):
        prefix = "new_" if row["new_ra"] else ""
        if not row[f"{prefix}ra"]:
            continue
        rows.append(
            HipparcosRow(
                hip=int(row["hip"]),
                ra_deg=float(row[f"{prefix}ra"]),
                dec_deg=float(row[f"{prefix}de"]),
                pm_ra_cosdec_mas_per_yr=_optional(row[f"{prefix}pmra"]),
                pm_dec_mas_per_yr=_optional(row[f"{prefix}pmde"]),
                parallax_mas=_optional(row[f"{prefix}plx"]),
                v_mag=_optional(row["vmag"]),
                b_v_mag=_optional(row["b_v"]),
            )
        )
    return rows


def read_tycho_rows(path: Path) -> tuple[list[TychoRow], int]:
    all_rows = _read_csv(path)
    rows = [
        TychoRow(
            tyc=row["id"],
            ra_deg=float(row["ra_mdeg"]),
            dec_deg=float(row["de_mdeg"]),
            pm_ra_cosdec_mas_per_yr=_optional(row["pm_ra"]),
            pm_dec_mas_per_yr=_optional(row["pm_de"]),
            bt_mag=_optional(row["bt_mag"]),
            vt_mag=_optional(row["vt_mag"]),
        )
        for row in all_rows
        if row["ra_mdeg"]
    ]
    return rows, len(all_rows) - len(rows)


def _separation_deg(ra1_deg: float, dec1_deg: float, ra2_deg: float, dec2_deg: float) -> float:
    ra1, dec1, ra2, dec2 = map(math.radians, (ra1_deg, dec1_deg, ra2_deg, dec2_deg))
    haversine = (
        math.sin((dec2 - dec1) / 2) ** 2
        + math.cos(dec1) * math.cos(dec2) * math.sin((ra2 - ra1) / 2) ** 2
    )
    return math.degrees(2 * math.asin(math.sqrt(min(haversine, 1.0))))


def match_reference(core: Sequence[StarRecord], reference: Path) -> dict[str, StarRecord | None]:
    return {
        row["name"]: next(
            (
                star
                for star in core
                if abs(star.dec_deg - float(row["dec_deg"])) <= MATCH_RADIUS_DEG
                and abs(star.v_mag - float(row["v_mag"])) <= MATCH_MAG
                and _separation_deg(
                    star.ra_deg, star.dec_deg, float(row["ra_deg"]), float(row["dec_deg"])
                )
                <= MATCH_RADIUS_DEG
            ),
            None,
        )
        for row in _read_csv(reference)
    }


def missing_bright_stars(core: Iterable[StarRecord], reference: Path) -> list[str]:
    return [name for name, star in match_reference(list(core), reference).items() if star is None]
