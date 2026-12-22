import argparse
import csv
import gzip
import itertools
import math
import re
import time
import zlib
from collections import defaultdict
from collections.abc import Callable, Mapping, Sequence
from concurrent.futures import ProcessPoolExecutor
from dataclasses import astuple
from pathlib import Path
from typing import NamedTuple

import numpy as np

from syzygy_pipeline.constellations import BoundaryRow
from syzygy_pipeline.fetch import fetch
from syzygy_pipeline.stars import read_hipparcos_rows

FETCH_INTERVAL_S = 4
FIGURE_CMYK = (0.32, 0.0, 0.5, 0.0)
STAR_CMYK = (0.0, 0.0, 0.0, 1.0)
PAGE_PT = (595.28, 841.89)
PAGE_CENTRE_PT = (298.0, 436.0)
SMALLEST_FRAME_PT = 150.0
FAINTEST_V_MAG = 6.6
SEARCH_DEG = 5.0
POLAR_FROM_DEG = 45.0
TURNED_FROM_DEG = 75.0
WIDEST_DEG = 75.0
END_TOLERANCE_PT = 1.0
BEND_LIMIT_DEG = 10.0
CLOUD_POINTS = 12
LONGEST_LABEL_GAP_PT = 60.0
BEND_SNAP_PT = 4.0
ASIDE_PT = 1.5
B1875_JD = 2405889.25855
DRAWN_BESIDE_THEIR_STARS = {
    (28614, 29434): {(28614, 29038), (28614, 29426)},
    (77516, 79195): {(77516, 79593)},
}
DAY_S = 86_400
SOUTH_POLE_ARCMIN = -5_400
AROUND_NORTH_POLE, AROUND_SOUTH_POLE = "UMi", "Oct"
OFF_GRID_ARCSEC = 1.5
OPHIUCHUS_SLIPS = {(66318, 270): (66330, 270), (66318, 180): (66330, 180)}
SERPENS_HEAD_ENDS_DEG = 255
BOUNDARIES = {"sercp": "ser1", "sercd": "ser2"}

Point = tuple[float, float]
Stroke = tuple[Point, Point]
Matrix = tuple[float, float, float, float, float, float]
Placement = Callable[[np.ndarray], np.ndarray]


class Page(NamedTuple):
    discs: np.ndarray
    strokes: list[Stroke]
    frame: tuple[float, float, float, float] | None


class Catalogue(NamedTuple):
    hips: np.ndarray
    directions: np.ndarray
    v_mag: np.ndarray


def unit_vectors(ra_deg: np.ndarray, dec_deg: np.ndarray) -> np.ndarray:
    ra, dec = np.radians(ra_deg), np.radians(dec_deg)
    return np.stack([np.cos(dec) * np.cos(ra), np.cos(dec) * np.sin(ra), np.sin(dec)], -1)


def _on_chart(
    directions: np.ndarray, ra_deg: float, dec_deg: float, polar: bool, quarter_turns: int
) -> tuple[np.ndarray, np.ndarray]:
    side = math.copysign(1.0, dec_deg)
    centre_dec = math.radians(dec_deg)
    cone = side if polar else side * max(abs(math.sin(centre_dec)), 1e-3)
    apex = side * math.pi / 2 - centre_dec if polar else 1 / math.tan(math.asin(cone))
    ra = np.arctan2(directions[:, 1], directions[:, 0]) - math.radians(ra_deg)
    angle = cone * ((ra + math.pi) % math.tau - math.pi)
    radius = apex + centre_dec - np.arcsin(np.clip(directions[:, 2], -1, 1))
    plane = np.stack([-radius * np.sin(angle), apex - radius * np.cos(angle)], -1)
    for _ in range(quarter_turns):
        plane = np.stack([-plane[:, 1], plane[:, 0]], -1)
    return plane, directions @ unit_vectors(ra_deg, dec_deg) > math.cos(math.radians(WIDEST_DEG))


def _content(pdf: bytes) -> bytes:
    objects = {
        int(match[1]): match[2]
        for match in re.finditer(rb"(?:^|[\r\n])(\d+) 0 obj(.*?)endobj", pdf, re.DOTALL)
    }
    page = next(body for body in objects.values() if re.search(rb"/Type\s*/Page\b", body))
    contents = re.search(rb"/Contents\s*(\[.*?\]|\d+ 0 R)", page, re.DOTALL)[1]
    streams = []
    for number in re.findall(rb"(\d+) 0 R", contents):
        body = objects[int(number)]
        start = re.search(rb"stream\r?\n", body).end()
        streams.append(zlib.decompressobj().decompress(body[start:]))
    return re.sub(rb"\((?:\\.|[^\\)])*\)|<[0-9A-Fa-f\s]*>", b" ", b"\n".join(streams))


def _multiply(m: Matrix, n: Matrix) -> Matrix:
    return (
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    )


def read_page(pdf: bytes) -> Page:
    if re.search(rb"/Subtype\s*/Image", pdf):
        raise SystemExit("the chart is a scan, not a vector drawing")
    matrix: Matrix = (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    stroke_colour = fill_colour = None
    saved, operands, path = [], [], []
    discs, strokes, closed, frame = [], [], [], None
    for token in _content(pdf).split():
        if re.fullmatch(rb"[-+]?\d*\.?\d+", token):
            operands.append(float(token))
            continue
        operator = token.decode("latin1")
        if operator == "q":
            saved.append((matrix, stroke_colour, fill_colour))
        elif operator == "Q":
            matrix, stroke_colour, fill_colour = saved.pop()
        elif operator == "cm":
            matrix = _multiply(tuple(operands[-6:]), matrix)
        elif operator == "K":
            stroke_colour = operands[-4:]
        elif operator == "k":
            fill_colour = operands[-4:]
        elif operator in ("m", "l", "c", "v", "y"):
            x, y = operands[-2:]
            a, b, c, d, e, f = matrix
            path.append((operator, (x * a + y * c + e, x * b + y * d + f)))
        elif operator == "re":
            x, y, width, height = operands[-4:]
            a, _, _, d, e, f = matrix
            path = [
                ("re", (x * a + e, y * d + f)),
                ("re", ((x + width) * a + e, (y + height) * d + f)),
            ]
        elif operator in ("S", "s", "f", "f*", "F", "B", "B*", "b", "b*", "n"):
            if operator in ("S", "s") and [kind for kind, _ in path] == ["re", "re"]:
                (_, (x0, y0)), (_, (x1, y1)) = path
                if min(abs(x1 - x0), abs(y1 - y0)) > SMALLEST_FRAME_PT:
                    frame = (min(x0, x1), min(y0, y1), max(x0, x1), max(y0, y1))
            elif operator in ("S", "s") and _is(stroke_colour, FIGURE_CMYK):
                points = [point for _, point in path]
                if len(points) >= CLOUD_POINTS and math.dist(points[0], points[-1]) < 0.5:
                    closed.append(path)
                    path = []
                strokes += _segments(path)
            elif operator not in ("S", "s", "n") and _is(fill_colour, STAR_CMYK):
                discs += _disc(path)
            path = []
        operands = []
    stars = np.array(discs).reshape(-1, 3)
    for path in closed:
        if sum(_on_disc(point, stars) for _, point in path) > len(path) / 2:
            strokes += _segments(path)
    return Page(stars, strokes, frame)


def _segments(path: Sequence[tuple[str, Point]]) -> list[Stroke]:
    return [
        (start, end)
        for (_, start), (kind, end) in itertools.pairwise(path)
        if kind == "l" and math.dist(start, end) > 0.5
    ]


def _is(colour: Sequence[float] | None, expected: Sequence[float]) -> bool:
    return colour is not None and math.dist(colour, expected) < 1e-6


def _disc(path: Sequence[tuple[str, Point]]) -> list[tuple[float, float, float]]:
    if [kind for kind, _ in path] != ["m", "c", "c", "c", "c"]:
        return []
    points = np.array([point for _, point in path])
    width, height = np.ptp(points, axis=0)
    if abs(width - height) > 0.02 * max(width, height) + 0.02:
        return []
    x, y = (points.max(0) + points.min(0)) / 2
    return [(x, y, width)]


def _on_disc(point: Point, discs: np.ndarray) -> bool:
    distance = np.hypot(discs[:, 0] - point[0], discs[:, 1] - point[1])
    return bool((distance <= discs[:, 2] / 2 + END_TOLERANCE_PT).any())


def merge_bends(strokes: Sequence[Stroke], discs: np.ndarray) -> list[Stroke]:
    merged = list(strokes)
    while True:
        for stroke in merged:
            for far, bend in (stroke, stroke[::-1]):
                joined = [
                    other
                    for other in merged
                    if other != stroke and min(math.dist(bend, end) for end in other) < 0.5
                ]
                if len(joined) != 1 or _on_disc(bend, discs):
                    continue
                other_far = max(joined[0], key=lambda end: math.dist(bend, end))
                turn = math.atan2(bend[1] - far[1], bend[0] - far[0]) - math.atan2(
                    other_far[1] - bend[1], other_far[0] - bend[0]
                )
                if abs(math.degrees(math.remainder(turn, math.tau))) > BEND_LIMIT_DEG:
                    continue
                place = min(merged.index(stroke), merged.index(joined[0]))
                merged = [other for other in merged if other not in (stroke, joined[0])]
                merged.insert(place, (far, other_far))
                break
            else:
                continue
            break
        else:
            return merged


def _nearest(points: np.ndarray, targets: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    distance = np.hypot(
        points[:, None, 0] - targets[None, :, 0], points[:, None, 1] - targets[None, :, 1]
    )
    index = distance.argmin(1)
    return distance[np.arange(len(points)), index], index


def _terms(plane: np.ndarray) -> np.ndarray:
    x, y = plane.T
    return np.stack([x ** (n - k) * y**k for n in range(4) for k in range(n + 1)], -1)


def register(discs: np.ndarray, centre_deg: tuple[float, float], catalogue: Catalogue) -> Placement:
    by_size = discs[np.argsort(-discs[:, 2])]
    bright = catalogue.directions[catalogue.v_mag < 4.6]
    best = (math.inf, 0.0, (0.0, 0.0, False, 0))
    for scale in np.geomspace(200, 1500, 68):
        offsets = np.arange(-SEARCH_DEG, SEARCH_DEG + 0.1, 360 / scale)
        for dec_offset in offsets:
            dec_deg = min(89.0, max(-89.0, centre_deg[1] + dec_offset))
            for ra_offset in offsets:
                ra_deg = centre_deg[0] + ra_offset / max(math.cos(math.radians(dec_deg)), 0.15)
                shapes = [(False, 0)]
                if abs(dec_deg) > POLAR_FROM_DEG:
                    shapes.append((True, 0))
                if abs(dec_deg) > TURNED_FROM_DEG:
                    shapes += [(True, 1), (True, 2), (True, 3)]
                for shape in shapes:
                    aim = (ra_deg, dec_deg, *shape)
                    plane, near = _on_chart(bright, *aim)
                    distance, _ = _nearest(by_size[:25, :2], plane[near] * scale + PAGE_CENTRE_PT)
                    misfit = float(np.minimum(distance, 12).mean())
                    if misfit < best[0]:
                        best = (misfit, float(scale), aim)
    _, scale, aim = best
    drawn = catalogue.v_mag < FAINTEST_V_MAG
    plane, near = _on_chart(catalogue.directions[drawn], *aim)
    basis, v_mag = _terms(plane[near]), catalogue.v_mag[drawn][near]
    coefficients = np.zeros((10, 2))
    coefficients[:3] = [PAGE_CENTRE_PT, (scale, 0), (0, scale)]
    for radius, order, count, faintest in (
        (12, 3, 40, 4.6),
        (8, 6, 60, 4.8),
        (6, 6, 80, 5.0),
        (4, 10, 80, 5.0),
        (3, 10, 150, 5.5),
        (2, 10, None, FAINTEST_V_MAG),
        (1.5, 10, None, FAINTEST_V_MAG),
        (1, 10, None, FAINTEST_V_MAG),
        (1, 10, None, FAINTEST_V_MAG),
    ):
        stars = basis[v_mag < faintest]
        distance, index = _nearest(by_size[:count, :2], stars @ coefficients)
        close = distance < radius
        solution, *_ = np.linalg.lstsq(
            stars[index[close]][:, :order], by_size[:count, :2][close], rcond=None
        )
        coefficients = np.zeros((10, 2))
        coefficients[:order] = solution

    def place(directions: np.ndarray) -> np.ndarray:
        plane, near = _on_chart(directions, *aim)
        page = _terms(plane) @ coefficients
        page[~near] = 1e9
        return page

    return place


def read_catalogue(path: Path) -> Catalogue:
    rows = [row for row in read_hipparcos_rows(path) if row.v_mag is not None]
    return Catalogue(
        np.array([row.hip for row in rows]),
        unit_vectors([row.ra_deg for row in rows], [row.dec_deg for row in rows]),
        np.array([row.v_mag for row in rows]),
    )


def read_boundary(path: Path) -> tuple[str, np.ndarray]:
    corners, name = [], ""
    for line in path.read_text().splitlines():
        if "|" in line:
            ra, dec, name = line.split("|")
            hours, minutes, seconds = map(float, ra.split())
            corners.append((15 * (hours + minutes / 60 + seconds / 3600), float(dec)))
    return name.strip()[:3], unit_vectors(*np.array(corners).T)


def b1875_rotation() -> np.ndarray:
    centuries = (B1875_JD - 2451545.0) / 36525
    zeta, z, theta = (
        math.radians((a + (b + c * centuries) * centuries) * centuries / 3600)
        for a, b, c in (
            (2306.2181, 0.30188, 0.017998),
            (2306.2181, 1.09468, 0.018203),
            (2004.3109, -0.42665, -0.041833),
        )
    )

    def about_z(angle: float) -> np.ndarray:
        c, s = math.cos(angle), math.sin(angle)
        return np.array([[c, s, 0], [-s, c, 0], [0, 0, 1]])

    c, s = math.cos(theta), math.sin(theta)
    return about_z(-z) @ np.array([[c, 0, -s], [0, 1, 0], [s, 0, c]]) @ about_z(-zeta)


def snap_to_1875(corners: np.ndarray) -> list[tuple[int, int]]:
    old = corners @ b1875_rotation().T
    ra_s = np.degrees(np.arctan2(old[:, 1], old[:, 0])) % 360 * 240
    dec_arcmin = np.degrees(np.arcsin(old[:, 2])) * 60
    off_ra = np.abs(ra_s - ra_s.round()) * 15 * np.hypot(old[:, 0], old[:, 1])
    off_dec = np.abs(dec_arcmin - dec_arcmin.round()) * 60
    if max(off_ra.max(), off_dec.max()) > OFF_GRID_ARCSEC:
        raise SystemExit(f"a corner is {max(off_ra.max(), off_dec.max()):.2f} arcsec off the grid")
    snapped = [
        (int(ra) % DAY_S, int(dec))
        for ra, dec in zip(ra_s.round(), dec_arcmin.round(), strict=True)
        if abs(dec) < -SOUTH_POLE_ARCMIN
    ]
    for (ra, dec), (next_ra, next_dec) in zip(snapped, [*snapped[1:], snapped[0]], strict=True):
        if ra != next_ra and dec != next_dec:
            raise SystemExit(f"slanted edge from {ra, dec} to {next_ra, next_dec}")
    return snapped


Polygon = Sequence[tuple[int, int]]


def _edges(polygon: Polygon) -> list[tuple[int, int, int]]:
    edges = []
    for (ra_s, dec), (next_ra_s, next_dec) in zip(polygon, [*polygon[1:], polygon[0]], strict=True):
        if dec != next_dec or ra_s == next_ra_s:
            continue
        eastward = (next_ra_s - ra_s) % DAY_S
        start, length = (ra_s, eastward) if eastward <= DAY_S / 2 else (next_ra_s, DAY_S - eastward)
        end = start + length
        edges.append((dec, start, min(end, DAY_S)))
        if end > DAY_S:
            edges.append((dec, 0, end - DAY_S))
    return edges


def boundary_rows(polygons: Mapping[str, Sequence[Polygon]]) -> list[BoundaryRow]:
    parts = [
        (abbreviation, _edges(polygon))
        for abbreviation, shapes in polygons.items()
        for polygon in shapes
    ]
    spans = defaultdict(set)
    for _, edges in parts:
        for dec, start, end in edges:
            spans[dec].add((start, end))

    def above(ra_s: float, dec: int) -> str:
        holders = [
            abbreviation
            for abbreviation, edges in parts
            if sum(north > dec and start <= ra_s < end for north, start, end in edges) % 2
            != (abbreviation == AROUND_NORTH_POLE)
        ]
        if len(holders) != 1:
            raise ValueError(f"{holders} hold RA {ra_s} s above {dec}'")
        return holders[0]

    rows = []
    for dec in sorted(spans, reverse=True):
        cuts = sorted({ra_s for span in spans[dec] for ra_s in span})
        for start, end in itertools.pairwise(cuts):
            middle = (start + end) / 2
            if not any(low < middle < high for low, high in spans[dec]):
                continue
            row = BoundaryRow(start, end, dec, above(middle, dec))
            last = rows[-1] if rows else None
            if last and (last.dec_arcmin, last.ra_to_s, last.abbreviation) == (
                dec,
                start,
                row.abbreviation,
            ):
                row = BoundaryRow(rows.pop().ra_from_s, end, dec, row.abbreviation)
            rows.append(row)
    return [*rows, BoundaryRow(0, DAY_S, SOUTH_POLE_ARCMIN, AROUND_SOUTH_POLE)]


def outline(corners: np.ndarray) -> np.ndarray:
    rotation = b1875_rotation()
    old = corners @ rotation.T
    ra, dec = np.arctan2(old[:, 1], old[:, 0]), np.arcsin(old[:, 2])
    points = []
    for index in range(len(old)):
        following = (index + 1) % len(old)
        span = math.remainder(ra[following] - ra[index], math.tau)
        steps = np.arange(0, 1, 1 / max(1, math.ceil(abs(math.degrees(span)))))
        points.append(
            np.degrees(
                [ra[index] + steps * span, dec[index] + steps * (dec[following] - dec[index])]
            )
        )
    return unit_vectors(*np.hstack(points)) @ rotation


def _inside(point: Point, polygon: np.ndarray) -> bool:
    x, y = point
    following = np.roll(polygon, -1, axis=0)
    crosses = (polygon[:, 1] > y) != (following[:, 1] > y)
    a, b = polygon[crosses], following[crosses]
    return bool(np.sum(x < a[:, 0] + (y - a[:, 1]) * (b[:, 0] - a[:, 0]) / (b[:, 1] - a[:, 1])) % 2)


class Stars(NamedTuple):
    page: np.ndarray
    hips: np.ndarray
    v_mag: np.ndarray
    discs: np.ndarray

    def at(self, end: Point) -> int | None:
        distance = np.hypot(*(self.page - end).T)
        close = np.flatnonzero((self.discs > 0) & (distance <= self.discs / 2 + END_TOLERANCE_PT))
        return int(close[self.v_mag[close].argmin()]) if len(close) else None

    def beyond(self, start: Point, end: Point) -> int | None:
        direction = np.subtract(end, start) / math.dist(start, end)
        offset = self.page - end
        ahead = offset @ direction
        aside = np.abs(offset @ np.array([-direction[1], direction[0]]))
        close = np.flatnonzero(
            (self.discs > 0) & (ahead > 0) & (ahead < LONGEST_LABEL_GAP_PT) & (aside < ASIDE_PT)
        )
        return int(close[ahead[close].argmin()]) if len(close) else None

    def beside(self, bend: Point) -> int | None:
        distance = np.hypot(*(self.page - bend).T)
        close = np.flatnonzero((self.discs > 0) & (distance <= BEND_SNAP_PT))
        return int(close[self.v_mag[close].argmin()]) if len(close) else None


Note = tuple[str, Point, Point]


def _covers(start: np.ndarray, end: np.ndarray, stroke: Stroke) -> bool:
    length = math.dist(start, end)
    if length < 1:
        return False
    direction = (end - start) / length
    offsets = np.subtract(stroke, start)
    ahead, aside = offsets @ direction, offsets @ np.array([-direction[1], direction[0]])
    return bool(
        (np.abs(aside) < ASIDE_PT).all() and (ahead > -1).all() and (ahead < length + 1).all()
    )


def resolve(strokes: Sequence[Stroke], stars: Stars) -> tuple[set[tuple[int, int]], list[Note]]:
    ends = [end for stroke in strokes for end in stroke]
    links, notes = set(), []
    for stroke in strokes:
        found = []
        for near, far in (stroke[::-1], stroke):
            star = stars.at(far)
            if star is None:
                bend = sum(math.dist(far, end) < 0.5 for end in ends) > 1
                star = stars.beside(far) if bend else stars.beyond(near, far)
                kind = "no star" if star is None else "snapped" if bend else "extended"
                notes.append((kind, near, far))
            found.append(star)
        if None not in found and found[0] != found[1]:
            links.add(tuple(found))
    pairs = {tuple(sorted((int(stars.hips[a]), int(stars.hips[b])))) for a, b in links}
    return pairs, unexplained(notes, stars, pairs)


def unexplained(notes: Sequence[Note], stars: Stars, pairs: set[tuple[int, int]]) -> list[Note]:
    position = dict(zip(stars.hips.tolist(), stars.page, strict=True))
    lines = [(position[a], position[b]) for a, b in pairs if a in position and b in position]
    return [
        note
        for note in notes
        if note[0] != "no star" or not any(_covers(a, b, note[1:]) for a, b in lines)
    ]


class Figure(NamedTuple):
    pairs: list[tuple[int, int]]
    notes: list[Note]
    stars: Stars
    boundary: np.ndarray


def read_figure(pdf: Path, boundary: Path, catalogue: Catalogue) -> Figure:
    page = read_page(pdf.read_bytes())
    if page.frame is None:
        raise SystemExit(f"{pdf}: no chart frame")
    left, bottom, right, top = page.frame
    x, y = page.discs[:, 0], page.discs[:, 1]
    discs = page.discs[(x > left) & (x < right) & (y > bottom) & (y < top)]
    _, corners = read_boundary(boundary)
    edge = outline(corners)
    following = np.roll(edge, -1, axis=0)
    middle = ((edge + following) * np.linalg.norm(following - edge, axis=1)[:, None]).sum(0)
    centre_deg = (
        math.degrees(math.atan2(middle[1], middle[0])) % 360,
        math.degrees(math.atan2(middle[2], math.hypot(middle[0], middle[1]))),
    )
    place = register(discs, centre_deg, catalogue)
    drawn = catalogue.v_mag < FAINTEST_V_MAG
    star_page = place(catalogue.directions[drawn])
    distance, index = _nearest(star_page, discs[:, :2])
    sizes = np.where(distance < 1.5, discs[index, 2], 0.0)
    stars = Stars(star_page, catalogue.hips[drawn], catalogue.v_mag[drawn], sizes)
    polygon = place(edge)
    strokes = []
    for start, end in page.strokes:
        if not any(
            min(
                math.dist(start, a) + math.dist(end, b),
                math.dist(start, b) + math.dist(end, a),
            )
            < 0.5
            for a, b in strokes
        ):
            strokes.append((start, end))
    own = [
        stroke
        for stroke in merge_bends(strokes, discs)
        if any(_inside(end, polygon) for end in stroke)
    ]
    pairs, notes = resolve(own, stars)
    for drawn_pair, meant in DRAWN_BESIDE_THEIR_STARS.items():
        if drawn_pair in pairs:
            pairs = (pairs - {drawn_pair}) | meant
    return Figure(sorted(pairs), notes, stars, polygon)


def fetch_all(pins: Path, cache: Path) -> None:
    with pins.open(newline="") as file:
        sources = list(csv.DictReader(file))
    for source in sources:
        held = (cache / source["file"]).exists()
        path = fetch(source, cache)
        if path.suffix == ".pdf":
            read_page(path.read_bytes())
        if not held:
            time.sleep(FETCH_INTERVAL_S)


def review_svg(figure: Figure) -> str:
    height = PAGE_PT[1]
    position = dict(zip(figure.stars.hips.tolist(), figure.stars.page.tolist(), strict=True))
    marks = [
        f'<circle cx="{x:.1f}" cy="{height - y:.1f}" r="{size / 2 + 1.5:.1f}" stroke="red"/>'
        for (x, y), size in zip(figure.stars.page, figure.stars.discs, strict=True)
        if size > 0
    ]
    for pair in figure.pairs:
        (x1, y1), (x2, y2) = (position[hip] for hip in pair)
        marks.append(
            f'<line x1="{x1:.1f}" y1="{height - y1:.1f}" x2="{x2:.1f}" y2="{height - y2:.1f}"'
            ' stroke="magenta" stroke-width="1.2"/>'
        )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {PAGE_PT[0]} {height}"'
        f' fill="none" stroke-width="0.4">\n{"\n".join(marks)}\n</svg>\n'
    )


def write_figures(cache: Path, hipparcos: Path, out: Path, review: Path) -> None:
    catalogue = read_catalogue(hipparcos)
    review.mkdir(parents=True, exist_ok=True)
    charts = sorted(cache.glob("*.pdf"))
    boundaries = [cache / f"{BOUNDARIES.get(chart.stem, chart.stem)}.txt" for chart in charts]
    with ProcessPoolExecutor(6) as executor:
        figures = list(executor.map(read_figure, charts, boundaries, itertools.repeat(catalogue)))
    owners: dict[tuple[int, int], str] = {}
    for chart, boundary, figure in zip(charts, boundaries, figures, strict=True):
        name, _ = read_boundary(boundary)
        (review / f"{chart.stem}.svg").write_text(review_svg(figure))
        position = dict(zip(figure.stars.hips.tolist(), figure.stars.page, strict=True))
        for pair in figure.pairs:
            middle = (position[pair[0]] + position[pair[1]]) / 2
            if pair not in owners or _inside(middle, figure.boundary):
                owners[pair] = name
    open_ends = 0
    for chart, figure in zip(charts, figures, strict=True):
        for kind, near, far in unexplained(figure.notes, figure.stars, set(owners)):
            open_ends += kind == "no star"
            place = "({:.0f}, {:.0f}) from ({:.0f}, {:.0f})".format(*far, *near)
            print(f"{chart.stem}: {kind} {place}")
        position = dict(zip(figure.stars.hips.tolist(), figure.stars.page, strict=True))
        for pair in sorted(set(owners) - set(figure.pairs)):
            if any(hip in position and _inside(position[hip], figure.boundary) for hip in pair):
                print(f"{chart.stem}: lacks {pair}, found on another chart")
    rows = sorted((name, *pair) for pair, name in owners.items())
    with out.open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(("constellation", "hip_a", "hip_b"))
        writer.writerows(rows)
    print(f"{len(rows)} lines in {len({name for name, *_ in rows})} constellations, {out}")
    if open_ends:
        raise SystemExit(f"{open_ends} line ends have no star")


def read_latin_names(page: Path) -> dict[str, str]:
    text = gzip.decompress(page.read_bytes()).decode()
    entries = re.findall(
        r'>\s*([^<>]+?)\s*<a name="\w+"></a>.*?<td[^>]*>(\w{3})</td>', text, re.DOTALL
    )
    return {abbreviation: name for name, abbreviation in entries}


def holder(rows: Sequence[BoundaryRow], direction: np.ndarray) -> str:
    x, y, z = b1875_rotation() @ direction
    ra_s = math.degrees(math.atan2(y, x)) % 360 * 240
    dec_arcmin = math.degrees(math.atan2(z, math.hypot(x, y))) * 60
    return next(
        row.abbreviation
        for row in rows
        if row.ra_from_s <= ra_s < row.ra_to_s and row.dec_arcmin <= dec_arcmin
    )


def write_boundaries(
    cache: Path, lines: Path, hipparcos: Path, out_names: Path, out_boundaries: Path
) -> None:
    names = read_latin_names(cache / "constellations.html.gz")
    abbreviation_of = {abbreviation.upper(): abbreviation for abbreviation in names}
    corners = defaultdict(list)
    for path in sorted(cache.glob("*.txt")):
        name, part = read_boundary(path)
        corners[abbreviation_of[name]].append(part)
    if len(names) != 88 or corners.keys() != names.keys():
        raise SystemExit(f"{len(names)} names and {len(corners)} boundaries, expected the same 88")
    polygons = {
        abbreviation: [
            [OPHIUCHUS_SLIPS.get(corner, corner) for corner in snap_to_1875(part)] for part in parts
        ]
        for abbreviation, parts in corners.items()
    }
    rows = boundary_rows(polygons)
    catalogue = read_catalogue(hipparcos)
    direction = dict(zip(catalogue.hips.tolist(), catalogue.directions, strict=True))
    figure_stars = defaultdict(set)
    with lines.open(newline="") as file:
        for row in csv.DictReader(file):
            figure_stars[abbreviation_of[row["constellation"]]] |= {
                int(row["hip_a"]),
                int(row["hip_b"]),
            }
    with (
        out_names.open("w", newline="", encoding="utf-8") as names_file,
        out_boundaries.open("w", newline="") as boundaries_file,
    ):
        names_writer = csv.writer(names_file, lineterminator="\n")
        names_writer.writerow(("abbreviation", "name", "label_ra_deg", "label_dec_deg"))
        boundaries_writer = csv.writer(boundaries_file, lineterminator="\n")
        boundaries_writer.writerow(("ra_from_s", "ra_to_s", "dec_arcmin", "abbreviation"))
        boundaries_writer.writerows(map(astuple, rows))
        for abbreviation, name in sorted(names.items()):
            points = [direction[hip] for hip in figure_stars[abbreviation]]
            points = np.array(points or np.vstack(corners[abbreviation]))
            ra_deg = np.degrees(np.arctan2(points[:, 1], points[:, 0])) % 360
            if abbreviation == "Ser":
                points = points[ra_deg < SERPENS_HEAD_ENDS_DEG]
            middle = points.sum(axis=0) / np.linalg.norm(points.sum(axis=0))
            if holder(rows, middle) != abbreviation:
                middle = points[np.argmax(points @ middle)]
            x, y, z = middle
            label = (
                math.degrees(math.atan2(y, x)) % 360,
                math.degrees(math.atan2(z, math.hypot(x, y))),
            )
            names_writer.writerow((abbreviation, name, *(f"{angle:.3f}" for angle in label)))


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="constellation_charts")
    commands = parser.add_subparsers(dest="command", required=True)
    fetch_parser = commands.add_parser("fetch", help="download the pinned IAU files")
    fetch_parser.add_argument("--pins", type=Path, required=True)
    fetch_parser.add_argument("--cache", type=Path, required=True)
    figures_parser = commands.add_parser("figures", help="read the figures as pairs of HIP numbers")
    figures_parser.add_argument("--cache", type=Path, required=True)
    figures_parser.add_argument("--hipparcos", type=Path, required=True)
    figures_parser.add_argument("--out", type=Path, required=True)
    figures_parser.add_argument("--review", type=Path, required=True)
    boundaries_parser = commands.add_parser(
        "boundaries", help="read the names, label positions and boundaries"
    )
    for option in ("cache", "lines", "hipparcos", "out-names", "out-boundaries"):
        boundaries_parser.add_argument(f"--{option}", type=Path, required=True)
    arguments = parser.parse_args(argv)
    if arguments.command == "fetch":
        fetch_all(arguments.pins, arguments.cache)
    elif arguments.command == "boundaries":
        write_boundaries(
            arguments.cache,
            arguments.lines,
            arguments.hipparcos,
            arguments.out_names,
            arguments.out_boundaries,
        )
    else:
        write_figures(arguments.cache, arguments.hipparcos, arguments.out, arguments.review)


if __name__ == "__main__":
    main()
