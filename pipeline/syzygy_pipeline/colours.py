import math

PLANCK_J_S = 6.62607015e-34
LIGHT_SPEED_M_PER_S = 299792458.0
BOLTZMANN_J_PER_K = 1.380649e-23
XYZ_LOBES = (
    (
        (0.362, 442.0, 0.0624, 0.0374),
        (1.056, 599.8, 0.0264, 0.0323),
        (-0.065, 501.1, 0.0490, 0.0382),
    ),
    ((0.821, 568.8, 0.0213, 0.0247), (0.286, 530.9, 0.0613, 0.0322)),
    ((1.217, 437.0, 0.0845, 0.0278), (0.681, 459.0, 0.0385, 0.0725)),
)
SRGB_FROM_XYZ = (
    (3.2406, -1.5372, -0.4986),
    (-0.9689, 1.8758, 0.0415),
    (0.0557, -0.2040, 1.0570),
)


def teff_from_b_v(b_v_mag: float) -> float:
    return 4600 * (1 / (0.92 * b_v_mag + 1.7) + 1 / (0.92 * b_v_mag + 0.62))


def _matching(wavelength_nm: float, lobes: tuple[tuple[float, float, float, float], ...]) -> float:
    total = 0.0
    for amplitude, centre_nm, below, above in lobes:
        t = (wavelength_nm - centre_nm) * (below if wavelength_nm < centre_nm else above)
        total += amplitude * math.exp(-0.5 * t * t)
    return total


def _planck(wavelength_nm: float, teff_k: float) -> float:
    wavelength_m = wavelength_nm * 1e-9
    exponent = PLANCK_J_S * LIGHT_SPEED_M_PER_S / (wavelength_m * BOLTZMANN_J_PER_K * teff_k)
    return 1 / (wavelength_m**5 * math.expm1(exponent))


def linear_srgb_from_teff(teff_k: float) -> tuple[float, float, float]:
    xyz = [0.0, 0.0, 0.0]
    for wavelength_nm in range(380, 781, 5):
        radiance = _planck(wavelength_nm, teff_k)
        for index, lobes in enumerate(XYZ_LOBES):
            xyz[index] += radiance * _matching(wavelength_nm, lobes)
    red, green, blue = (
        max(0.0, sum(m * c for m, c in zip(row, xyz, strict=True))) for row in SRGB_FROM_XYZ
    )
    largest = max(red, green, blue)
    return red / largest, green / largest, blue / largest


def colour_table() -> tuple[float, float, list[tuple[float, float, float]]]:
    start_mag, step_mag = -0.4, 0.02
    rows = [
        linear_srgb_from_teff(teff_from_b_v(start_mag + index * step_mag)) for index in range(121)
    ]
    return start_mag, step_mag, rows
