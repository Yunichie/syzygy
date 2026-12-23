import io
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

from syzygy_pipeline.maps import MAPS, prepare, prepare_ring


def saved(pixels: np.ndarray) -> Path:
    path = Path(tempfile.mkdtemp()) / "map.png"
    Image.fromarray(pixels).save(path)
    return path


def opened(data: bytes) -> np.ndarray:
    image = Image.open(io.BytesIO(data))
    if image.format != "WEBP":
        raise AssertionError(image.format)
    return np.asarray(image).astype(int)


class MapsTest(unittest.TestCase):
    def test_map_keeps_its_orientation_and_has_no_alpha(self) -> None:
        pixels = np.zeros((128, 256, 3), np.uint8)
        pixels[:64, 128:] = (255, 0, 0)
        pixels[64:, :128] = (0, 0, 255)
        result = opened(prepare(saved(pixels), (128, 64)))
        self.assertEqual(result.shape, (64, 128, 3))
        for row, column, expected in (
            (16, 96, (255, 0, 0)),
            (48, 32, (0, 0, 255)),
            (16, 32, (0, 0, 0)),
        ):
            self.assertLess(abs(result[row, column] - expected).max(), 12)

    def test_ring_covers_the_drawn_radii(self) -> None:
        pixels = np.full((125, 2048, 4), 200, np.uint8)
        kilometres = np.linspace(70_337, 140_648, 2048)
        pixels[..., 3] = np.where((kilometres > 80_000) & (kilometres < 130_000), 255, 0)
        result = opened(prepare_ring(saved(pixels), (1024, 8)))
        self.assertEqual(result.shape, (8, 1024, 4))
        columns = np.flatnonzero(result[4, :, 3] > 127)
        kilometres_per_column = (136_775 - 74_500) / 1024
        self.assertAlmostEqual(74_500 + columns[0] * kilometres_per_column, 80_000, delta=100)
        self.assertAlmostEqual(74_500 + columns[-1] * kilometres_per_column, 130_000, delta=100)

    def test_ring_is_brightened_to_white_and_keeps_its_opacity(self) -> None:
        pixels = np.full((125, 2048, 4), (120, 110, 100, 200), np.uint8)
        result = opened(prepare_ring(saved(pixels), (1024, 8)))
        self.assertLess(abs(result[4, 100] - (255, 233, 212, 200)).max(), 6)

    def test_same_input_gives_the_same_bytes(self) -> None:
        path = saved(np.arange(64 * 128 * 3, dtype=np.uint8).reshape(64, 128, 3))
        self.assertEqual(prepare(path, (64, 32)), prepare(path, (64, 32)))

    def test_ids_ascend_from_mercury_to_the_ring(self) -> None:
        self.assertEqual([map_id for map_id, _ in MAPS.values()], list(range(1, 10)))
