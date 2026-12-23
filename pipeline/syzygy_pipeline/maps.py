import io
from pathlib import Path

from PIL import Image

PLANET, RING = (1024, 512), (1024, 8)
MAPS = {
    "mercury_map": (1, PLANET),
    "venus_map": (2, PLANET),
    "mars_map": (3, PLANET),
    "jupiter_map": (4, PLANET),
    "saturn_map": (5, PLANET),
    "uranus_map": (6, PLANET),
    "neptune_map": (7, PLANET),
    "moon_map": (8, (2048, 1024)),
    "saturn_ring_map": (9, RING),
}
RING_IMAGE_KM = (70_337, 140_648)
RING_DRAWN_KM = (74_500, 136_775)


def _webp(image: Image.Image) -> bytes:
    data = io.BytesIO()
    image.save(data, "WEBP", quality=80, method=6)
    return data.getvalue()


def prepare(path: Path, size: tuple[int, int]) -> bytes:
    with Image.open(path) as image:
        return _webp(image.convert("RGB").resize(size, Image.Resampling.LANCZOS))


def prepare_ring(path: Path, size: tuple[int, int]) -> bytes:
    with Image.open(path) as image:
        first_km, last_km = RING_IMAGE_KM
        left, right = (
            (radius_km - first_km) / (last_km - first_km) * image.width
            for radius_km in RING_DRAWN_KM
        )
        box = (left, 0, right, image.height)
        ring = image.convert("RGBA").resize(size, Image.Resampling.LANCZOS, box)
    *colour, alpha = ring.split()
    brightest = max(band.getextrema()[1] for band in colour)
    lit = [band.point([value * 255 // brightest for value in range(256)]) for band in colour]
    return _webp(Image.merge("RGBA", (*lit, alpha)))
