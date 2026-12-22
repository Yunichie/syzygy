import csv
import math
import unittest
import zlib
from collections import defaultdict
from pathlib import Path

import numpy as np

from syzygy_pipeline.constellations import BoundaryRow
from tools.constellation_charts import (
    Catalogue,
    Stars,
    boundary_rows,
    merge_bends,
    read_boundary,
    read_page,
    register,
    resolve,
    snap_to_1875,
    unexplained,
    unit_vectors,
)

LINES = Path(__file__).parent.parent / "reference" / "constellation-lines.csv"
FIGURE = b".32 0 .5 0 K"


def pdf(*streams: bytes, extra: bytes = b"") -> bytes:
    contents = b" ".join(b"%d 0 R" % (number + 2) for number in range(len(streams)))
    objects = [b"1 0 obj <</Type /Page /Contents [%s]>> endobj" % contents]
    for number, stream in enumerate(streams, 2):
        body = zlib.compress(stream)
        objects.append(b"%d 0 obj <<>> stream\n%s\nendstream endobj" % (number, body))
    return b"%PDF-1.4\n" + b"\n".join(objects) + extra + b"\n%%EOF\n"


def circle(x: float, y: float, r: float) -> bytes:
    curves = [
        f"{x + a * r} {y + b * r} {x + c * r} {y + d * r} {x + e * r} {y + f * r} c"
        for a, b, c, d, e, f in (
            (1, 0.55, 0.55, 1, 0, 1),
            (-0.55, 1, -1, 0.55, -1, 0),
            (-1, -0.55, -0.55, -1, 0, -1),
            (0.55, -1, 1, -0.55, 1, 0),
        )
    ]
    return f"{x + r} {y} m {' '.join(curves)} f".encode()


class ReadPageTest(unittest.TestCase):
    def test_reads_strokes_through_nested_transforms(self) -> None:
        page = read_page(pdf(b"q 2 0 0 2 10 20 cm " + FIGURE, b"0 0 m 5 0 l S Q"))
        self.assertEqual(page.strokes, [((10.0, 20.0), (20.0, 20.0))])

    def test_ignores_other_colours(self) -> None:
        self.assertEqual(read_page(pdf(b"0 0 0 1 K 0 0 m 5 0 l S")).strokes, [])

    def test_does_not_join_separate_strokes_of_one_path(self) -> None:
        page = read_page(pdf(FIGURE + b" 0 0 m 5 0 l 0 9 m 5 9 l S"))
        self.assertEqual(page.strokes, [((0.0, 0.0), (5.0, 0.0)), ((0.0, 9.0), (5.0, 9.0))])

    def test_ignores_a_closed_cloud_outline(self) -> None:
        points = [(100 + 20 * math.cos(a / 3), 100 + 20 * math.sin(a / 3)) for a in range(19)]
        points.append(points[0])
        cloud = " ".join(f"{x} {y} {'l' if i else 'm'}" for i, (x, y) in enumerate(points))
        triangle = b" 0 0 m 5 0 l 5 5 l 0 0 l S"
        page = read_page(pdf(FIGURE + b" " + cloud.encode() + b" S" + triangle))
        self.assertEqual(len(page.strokes), 3)

    def test_keeps_a_long_closed_figure_whose_corners_are_stars(self) -> None:
        points = [(100 + 60 * math.cos(a / 2), 100 + 60 * math.sin(a / 2)) for a in range(12)]
        points.append(points[0])
        figure = " ".join(f"{x} {y} {'l' if i else 'm'}" for i, (x, y) in enumerate(points))
        stars = b" ".join(circle(x, y, 2) for x, y in points[:-1])
        page = read_page(pdf(FIGURE + b" " + figure.encode() + b" S 0 0 0 1 k " + stars))
        self.assertEqual(len(page.strokes), 12)

    def test_reads_black_discs_only(self) -> None:
        page = read_page(
            pdf(b"0 0 0 1 k " + circle(30, 40, 2) + b" 1 0 0 0 k " + circle(60, 40, 2))
        )
        np.testing.assert_allclose(page.discs, [[30, 40, 4]], atol=1e-9)

    def test_reads_the_chart_frame(self) -> None:
        page = read_page(pdf(b"0 0 0 1 K 0 0 595 842 re W n 89 177 419 524 re S 0 0 9 9 re S"))
        self.assertEqual(page.frame, (89.0, 177.0, 508.0, 701.0))

    def test_refuses_a_scanned_chart(self) -> None:
        scan = pdf(b"0 0 m", extra=b"\n9 0 obj <</Subtype /Image>> endobj")
        with self.assertRaises(SystemExit):
            read_page(scan)


class MergeBendsTest(unittest.TestCase):
    def test_merges_a_starless_bend_but_not_a_star(self) -> None:
        strokes = [((0.0, 0.0), (10.0, 0.0)), ((10.0, 0.0), (20.0, 0.5))]
        far = np.array([[50.0, 50.0, 4.0]])
        self.assertEqual(merge_bends(strokes, far), [((0.0, 0.0), (20.0, 0.5))])
        self.assertEqual(merge_bends(strokes, np.array([[10.0, 0.0, 4.0]])), strokes)

    def test_keeps_a_corner_and_a_junction(self) -> None:
        far = np.array([[50.0, 50.0, 4.0]])
        corner = [((0.0, 0.0), (10.0, 0.0)), ((10.0, 0.0), (10.0, 10.0))]
        self.assertEqual(merge_bends(corner, far), corner)
        junction = [
            ((0.0, 0.0), (10.0, 0.0)),
            ((10.0, 0.0), (20.0, 0.0)),
            ((10.0, 0.0), (10.0, 10.0)),
        ]
        self.assertEqual(merge_bends(junction, far), junction)


def chart_stars(*rows: tuple[int, float, float, float]) -> Stars:
    hips, x, y, v_mag = np.array(rows, dtype=float).T
    return Stars(np.stack([x, y], -1), hips.astype(int), v_mag, 9 - v_mag)


class ResolveTest(unittest.TestCase):
    def test_joins_stars_at_the_ends(self) -> None:
        stars = chart_stars((7, 0, 0, 2), (3, 50, 0, 3), (5, 25, 0, 4))
        self.assertEqual(resolve([((0.2, 0.0), (49.9, 0.3))], stars), ({(3, 7)}, []))

    def test_extends_a_line_cut_short_by_a_label(self) -> None:
        stars = chart_stars((1, 0, 0, 2), (2, 50, 0, 2), (3, 45, 6, 2))
        pairs, notes = resolve([((0.0, 0.0), (30.0, 0.0))], stars)
        self.assertEqual(pairs, {(1, 2)})
        self.assertEqual([note[0] for note in notes], ["extended"])

    def test_a_bend_between_two_stars_goes_to_the_brighter(self) -> None:
        stars = chart_stars((1, 0, 0, 2), (2, 60, 30, 2), (8, 30, 4.5, 6.2), (9, 30, -3.5, 5.5))
        pairs, notes = resolve([((0.0, 0.0), (30.0, 0.0)), ((30.0, 0.0), (60.0, 30.0))], stars)
        self.assertEqual(pairs, {(1, 9), (2, 9)})
        self.assertEqual({note[0] for note in notes}, {"snapped"})

    def test_a_line_broken_by_a_gap_is_one_pair(self) -> None:
        stars = chart_stars((1, 0, 0, 2), (2, 200, 0, 2))
        pairs, notes = resolve([((0.0, 0.0), (40.0, 0.0)), ((55.0, 0.0), (200.0, 0.0))], stars)
        self.assertEqual(pairs, {(1, 2)})
        self.assertNotIn("no star", [note[0] for note in notes])

    def test_reports_an_end_without_a_star(self) -> None:
        pairs, notes = resolve([((0.0, 0.0), (30.0, 0.0))], chart_stars((1, 0, 0, 2)))
        self.assertEqual((pairs, [note[0] for note in notes]), (set(), ["no star"]))

    def test_an_undrawn_star_does_not_end_a_line(self) -> None:
        stars = chart_stars((1, 0, 0, 2), (2, 50, 0, 2), (3, 44, 0, 6.5))
        stars.discs[2] = 0
        pairs, _ = resolve([((0.0, 0.0), (44.0, 0.0))], stars)
        self.assertEqual(pairs, {(1, 2)})

    def test_a_line_cut_by_the_frame_is_explained_by_another_chart(self) -> None:
        stars = chart_stars((1, 0, 0, 2), (2, 500, 0, 0), (3, 0, 500, 0))
        _, notes = resolve([((0.0, 0.0), (30.0, 0.0))], stars)
        self.assertEqual(unexplained(notes, stars, {(1, 2), (1, 9)}), [])
        self.assertEqual(unexplained(notes, stars, {(1, 3), (1, 9)}), notes)


def stereographic(directions: np.ndarray, centre: np.ndarray) -> np.ndarray:
    east = np.cross([0.0, 0.0, 1.0], centre)
    east /= np.linalg.norm(east)
    scale = (2 / (1 + directions @ centre))[:, None]
    return scale * np.stack([-(directions @ east), directions @ np.cross(centre, east)], -1)


class RegisterTest(unittest.TestCase):
    def test_registers_a_synthetic_chart(self) -> None:
        random = np.random.default_rng(15)
        ra_deg = 84 + random.uniform(-14, 14, 300)
        dec_deg = 3 + random.uniform(-14, 14, 300)
        v_mag = np.sort(6.6 - 5.5 * random.uniform(0, 1, 300) ** 2)
        catalogue = Catalogue(np.arange(1, 301), unit_vectors(ra_deg, dec_deg), v_mag)
        page = stereographic(catalogue.directions, unit_vectors(84, 3)) * 480 + np.array(
            [303.0, 443.0]
        )
        discs = np.column_stack([page, 12 - 1.6 * v_mag])
        placed = register(discs, (82, 5), catalogue)(catalogue.directions)
        self.assertLess(np.hypot(*(placed - page).T).max(), 0.2)

    def test_registers_a_chart_turned_around_the_pole(self) -> None:
        random = np.random.default_rng(16)
        ra_deg = random.uniform(0, 360, 300)
        dec_deg = -90 + 25 * np.sqrt(random.uniform(0, 1, 300))
        v_mag = np.sort(6.6 - 5.5 * random.uniform(0, 1, 300) ** 2)
        catalogue = Catalogue(np.arange(1, 301), unit_vectors(ra_deg, dec_deg), v_mag)
        radius, angle = 500 * np.radians(90 + dec_deg), np.radians(ra_deg)
        page = np.stack([240 + radius * np.cos(angle), 436 + radius * np.sin(angle)], -1)
        discs = np.column_stack([page, 12 - 1.6 * v_mag])
        centre = (0.0, -90 + math.degrees(58 / 500))
        placed = register(discs, centre, catalogue)(catalogue.directions)
        self.assertLess(np.hypot(*(placed - page).T).max(), 0.2)


class BoundaryRowsTest(unittest.TestCase):
    def test_rows_name_the_constellation_above(self) -> None:
        cap = [(0, 3000), (28800, 3000), (57600, 3000)]
        upper = [(3600, 1200), (7200, 1200), (7200, 3000), (3600, 3000)]
        lower = [(3600, 0), (7200, 0), (7200, 1200), (3600, 1200)]
        rows = boundary_rows({"UMi": [cap], "Aaa": [upper], "Bbb": [lower]})
        self.assertEqual(
            rows,
            [
                BoundaryRow(0, 86400, 3000, "UMi"),
                BoundaryRow(3600, 7200, 1200, "Aaa"),
                BoundaryRow(3600, 7200, 0, "Bbb"),
                BoundaryRow(0, 86400, -5400, "Oct"),
            ],
        )

    def test_a_corner_above_the_middle_of_an_edge_counts_once(self) -> None:
        cap = [(0, 3100), (200, 3100), (200, 3000), (28800, 3000), (57600, 3000), (0, 3000)]
        stepped = [(0, 2000), (300, 2000), (300, 3000), (200, 3000), (200, 3100), (0, 3100)]
        below = [(100, 1000), (300, 1000), (300, 2000), (100, 2000)]
        rows = boundary_rows({"UMi": [cap], "Aaa": [stepped], "Bbb": [below]})
        self.assertIn(BoundaryRow(100, 300, 1000, "Bbb"), rows)

    def test_a_box_across_0h_gives_two_rows(self) -> None:
        box = [(82800, 0), (3600, 0), (3600, 600), (82800, 600)]
        rows = boundary_rows({"UMi": [[(0, 600), (28800, 600), (57600, 600)]], "Psc": [box]})
        self.assertEqual(
            [row for row in rows if row.abbreviation == "Psc"],
            [BoundaryRow(0, 3600, 0, "Psc"), BoundaryRow(82800, 86400, 0, "Psc")],
        )


class SnapTest(unittest.TestCase):
    def setUp(self) -> None:
        _, self.corners = read_boundary(Path(__file__).parent / "data" / "iau-ori.txt")

    def test_precesses_and_snaps_to_1875(self) -> None:
        corners = snap_to_1875(self.corners)
        self.assertEqual(len(corners), 28)
        self.assertEqual(corners[:3], [(16620, 0), (16620, 930), (17880, 930)])

    def test_refuses_an_off_grid_corner(self) -> None:
        self.corners[3] += np.array([0.0, 0.0, math.radians(3 / 3600)])
        with self.assertRaises(SystemExit):
            snap_to_1875(self.corners)

    def test_refuses_a_slanted_edge(self) -> None:
        with self.assertRaises(SystemExit):
            snap_to_1875(np.delete(self.corners, 1, axis=0))


class ReferenceLinesTest(unittest.TestCase):
    def setUp(self) -> None:
        with LINES.open(newline="") as file:
            self.rows = [
                (row["constellation"], int(row["hip_a"]), int(row["hip_b"]))
                for row in csv.DictReader(file)
            ]
        self.pairs = defaultdict(set)
        for constellation, hip_a, hip_b in self.rows:
            self.pairs[constellation].add((hip_a, hip_b))

    def test_well_known_figures(self) -> None:
        self.assertLessEqual(
            {(24436, 25281), (25281, 25930), (25930, 26311), (26311, 26727), (26207, 27989)},
            self.pairs["ORI"],
        )
        self.assertLessEqual(
            {
                (53910, 54061),
                (53910, 58001),
                (58001, 59774),
                (59774, 62956),
                (62956, 65378),
                (65378, 67301),
            },
            self.pairs["UMA"],
        )

    def test_figures_close_where_the_charts_leave_a_gap(self) -> None:
        pairs = {row[1:] for row in self.rows}
        square_of_pegasus = {(677, 1067), (677, 113881), (1067, 113963), (113881, 113963)}
        orions_club = {(28614, 29038), (28614, 29426)}
        self.assertLessEqual(square_of_pegasus | orions_club | {(77516, 79593)}, pairs)

    def test_rows_are_unique_sorted_and_complete(self) -> None:
        self.assertEqual(self.rows, sorted(self.rows))
        pairs = [row[1:] for row in self.rows]
        self.assertEqual(len(set(pairs)), len(pairs))
        self.assertTrue(all(hip_a < hip_b for hip_a, hip_b in pairs))
        self.assertTrue(500 <= len(pairs) <= 1000, len(pairs))
        self.assertGreaterEqual(len(self.pairs), 86)


if __name__ == "__main__":
    unittest.main()
