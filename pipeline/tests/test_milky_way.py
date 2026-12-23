import io
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

from syzygy_pipeline.milky_way import (
    CELLS,
    MILKY_WAY,
    cells_at,
    picture,
    read_light,
    smoothed,
)

GAIA_STARS = (
    (132667245587072, 45.0728, 0.97),
    (502710979808684672, 80.5167, 75.1953),
    (576702683516956416, 135.2757, 1.2802),
    (1079936717325036160, 169.2916, 75.3529),
    (1152985692893961600, 225.4331, 0.7149),
    (1655815656179114496, 268.6111, 75.1715),
    (1729598276586129792, 315.2669, 1.035),
    (2232348941893483520, 358.1114, 75.5447),
    (2305958908907032832, 0.1353, -40.6905),
    (2882393204213179392, 89.3998, -41.1047),
    (3458856567856703488, 179.5842, -40.9472),
    (4035245096041719424, 269.9202, -41.4871),
    (4611896132524676480, 72.2617, -88.2711),
    (4629074455519836032, 57.0489, -74.694),
    (5188150893900488576, 149.1341, -89.7824),
    (5205029672996886016, 156.0985, -74.0317),
    (5764614467999340032, 218.8646, -89.7718),
    (5781459673335143680, 245.0719, -74.3059),
    (6341181494973204096, 317.2017, -88.9565),
    (6357796249539200384, 335.301, -74.9676),
)
FIT = (0.0, 1.0, 0.0, 0.0)


def texel(ra_deg: float, dec_deg: float) -> tuple[int, int]:
    return int((90 - dec_deg) / 180 * 512), int((ra_deg + 180) % 360 / 360 * 1024)


class CellsTest(unittest.TestCase):
    def test_cells_match_gaia_ids(self) -> None:
        source_ids, ra_deg, dec_deg = zip(*GAIA_STARS, strict=True)
        cells = cells_at(np.array(ra_deg), np.array(dec_deg))
        self.assertEqual(cells.tolist(), [source_id >> 45 for source_id in source_ids])


class LightTest(unittest.TestCase):
    def read(self, cells: list[int]) -> np.ndarray:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "light.csv"
            rows = (f"{cell},1,{cell}.0,2.0,3.0" for cell in cells)
            path.write_text("\n".join(["hpx,n,g,bp,rp", *rows, ""]))
            return read_light(path)

    def test_read_light_keeps_the_three_fluxes(self) -> None:
        light = self.read(list(range(CELLS)))
        self.assertEqual(light.shape, (CELLS, 3))
        self.assertEqual(light[7].tolist(), [7, 2, 3])

    def test_read_light_needs_every_cell(self) -> None:
        cells = list(range(CELLS))
        for wrong in (cells[:-1], [0, 0, *cells[2:]], [*cells[:-1], CELLS]):
            with self.assertRaises(ValueError):
                self.read(wrong)


class PictureTest(unittest.TestCase):
    def test_even_light_gives_an_even_picture(self) -> None:
        result = picture(np.full((CELLS, 3), 1000.0), FIT)
        self.assertEqual(result.shape, (512, 1024, 3))
        self.assertLess(np.ptp(result, axis=(0, 1)).max(), 1e-6)
        self.assertAlmostEqual(result.max(), 1)

    def test_one_bright_cell_lands_at_its_position(self) -> None:
        light = np.full((CELLS, 3), 1.0)
        light[cells_at(np.array([83.8]), np.array([-5.4]))] = 1000
        brightness = smoothed(light)[..., 0]
        row, column = np.unravel_index(brightness.argmax(), brightness.shape)
        self.assertLessEqual(abs(90 - (row + 0.5) / 512 * 180 + 5.4), 0.5)
        self.assertLessEqual(abs((column + 0.5) / 1024 * 360 - 180 - 83.8), 0.5)

    def test_red_light_gives_a_red_picture(self) -> None:
        red, blue = (
            picture(np.tile([1.0, bp, 1.0], (CELLS, 1)), FIT)[256, 512] for bp in (0.3, 3.0)
        )
        self.assertGreater(red[0], red[2])
        self.assertGreater(blue[2], blue[0])


class CommittedPictureTest(unittest.TestCase):
    def test_landmarks_are_where_they_belong(self) -> None:
        with Image.open(io.BytesIO(MILKY_WAY.read_bytes())) as image:
            self.assertEqual((image.format, image.mode, image.size), ("WEBP", "RGB", (1024, 512)))
            srgb = np.asarray(image) / 255
        linear = np.where(srgb <= 0.04045, srgb / 12.92, ((srgb + 0.055) / 1.055) ** 2.4)

        def light(ra_deg: float, dec_deg: float) -> float:
            row, column = texel(ra_deg, dec_deg)
            return float(linear[row - 1 : row + 2, column - 1 : column + 2].mean())

        self.assertGreater(light(270, -29), 10 * light(192.9, 27.1))
        self.assertGreater(light(80.9, -69.8), 2 * light(80.9, -59.8))
        self.assertGreater(light(13.2, -72.8), 2 * light(13.2, -62.8))
        self.assertLess(light(187.8, -62.4), light(201, -62))
        self.assertLess(light(187.8, -62.4), light(175, -61.5))


if __name__ == "__main__":
    unittest.main()
