use astro::{Apparent, Body, ChebyshevSeries, Ephemeris};
use render::PointInstance;
use skydata::{Pack, PackError};

pub const BODY_COUNT: usize = 9;
const EPHEMERIS_KIND: u32 = 4;
const FIT_FIRST_JD: f64 = 2_415_018.5;
const FIT_END_JD: f64 = 2_488_436.5;
const MOON_MEAN_DISTANCE_AU: f64 = 0.002_569_55;
const SATURN_POLE: [f64; 3] = [0.085_478_83, 0.073_235_76, 0.993_644_75];

#[derive(Clone, Copy, Debug)]
pub(crate) struct BodyPlace {
    pub direction: [f64; 3],
    pub v_mag: f64,
}

#[derive(Debug)]
pub struct Bodies {
    ephemeris: Ephemeris,
    colours_linear: [[f64; 3]; BODY_COUNT],
}

pub(crate) fn from_pack(pack: &Pack) -> Result<Bodies, PackError> {
    Ok(Bodies {
        ephemeris: ephemeris_from(
            pack.earth_moon_mass_ratio(),
            pack.series().iter().map(chebyshev).collect(),
        )?,
        colours_linear: Body::ALL.map(|body| pack.star_colour(Some(b_v_mag(body)))),
    })
}

fn chebyshev(series: &skydata::Series) -> ChebyshevSeries {
    ChebyshevSeries {
        naif_id: series.naif_id,
        start_jd: series.start_jd,
        interval_days: series.interval_days,
        degree: series.degree,
        coefficients: series.coefficients().collect(),
    }
}

fn ephemeris_from(
    earth_moon_mass_ratio: f64,
    series: Vec<ChebyshevSeries>,
) -> Result<Ephemeris, PackError> {
    let bad_section = |reason| PackError::BadSection {
        kind: EPHEMERIS_KIND,
        reason,
    };
    let ephemeris = Ephemeris::new(earth_moon_mass_ratio, series)
        .map_err(|error| bad_section(format!("{error:?}")))?;
    if ephemeris.covers(FIT_FIRST_JD, FIT_END_JD) {
        Ok(ephemeris)
    } else {
        Err(bad_section(format!(
            "the series do not cover JD {FIT_FIRST_JD} to {FIT_END_JD}"
        )))
    }
}

impl Bodies {
    pub(crate) fn ephemeris(&self) -> &Ephemeris {
        &self.ephemeris
    }

    pub(crate) fn earth_beta(&self, utc: astro::Utc) -> [f64; 3] {
        self.ephemeris.earth_beta(utc).unwrap_or([0.0; 3])
    }

    pub(crate) fn places(
        &self,
        utc: astro::Utc,
        observer: astro::Observer,
    ) -> [Option<BodyPlace>; BODY_COUNT] {
        Body::ALL.map(|body| {
            let apparent = self.ephemeris.apparent(body, utc, observer).ok()?;
            Some(BodyPlace {
                direction: apparent.direction,
                v_mag: magnitude(body, &apparent),
            })
        })
    }

    pub(crate) fn points(
        &self,
        places: &[Option<BodyPlace>; BODY_COUNT],
    ) -> [PointInstance; BODY_COUNT] {
        std::array::from_fn(|index| {
            let Some(place) = places[index] else {
                return PointInstance {
                    direction: [0.0; 3],
                    size_dp: 0.0,
                    color_linear: [0.0; 3],
                    motion_rad_per_year: [0.0; 3],
                    moves: false,
                    v_mag: 0.0,
                };
            };
            let (size_dp, brightness) = crate::appearance(place.v_mag);
            PointInstance {
                direction: place.direction.map(crate::sky::to_f32),
                size_dp,
                color_linear: self.colours_linear[index]
                    .map(|channel| crate::sky::to_f32(channel * brightness)),
                motion_rad_per_year: [0.0; 3],
                moves: false,
                v_mag: crate::sky::to_f32(place.v_mag),
            }
        })
    }
}

fn magnitude(body: Body, apparent: &Apparent) -> f64 {
    let distance_au = apparent.distance_au;
    let phase_deg = apparent.phase_angle_rad().to_degrees();
    let absolute_mag = match body {
        Body::Sun => return -26.74 + 5.0 * distance_au.log10(),
        Body::Moon => {
            -12.73 + 0.026 * phase_deg + 4e-9 * phase_deg.powi(4)
                - 5.0 * MOON_MEAN_DISTANCE_AU.log10()
        }
        Body::Mercury => {
            -0.613 + 6.3280e-2 * phase_deg - 1.6336e-3 * phase_deg.powi(2)
                + 3.3644e-5 * phase_deg.powi(3)
                - 3.4265e-7 * phase_deg.powi(4)
                + 1.6893e-9 * phase_deg.powi(5)
                - 3.0334e-12 * phase_deg.powi(6)
        }
        Body::Venus if phase_deg < 163.7 => {
            -4.384 - 1.044e-3 * phase_deg + 3.687e-4 * phase_deg.powi(2)
                - 2.814e-6 * phase_deg.powi(3)
                + 8.938e-9 * phase_deg.powi(4)
        }
        Body::Venus => 236.05828 - 2.81914 * phase_deg + 8.39034e-3 * phase_deg.powi(2),
        Body::Mars if phase_deg <= 50.0 => {
            -1.601 + 2.267e-2 * phase_deg - 1.302e-4 * phase_deg.powi(2)
        }
        Body::Mars => -0.367 - 0.02573 * phase_deg + 3.445e-4 * phase_deg.powi(2),
        Body::Jupiter => -9.395 - 3.7e-4 * phase_deg + 6.16e-4 * phase_deg.powi(2),
        Body::Saturn => {
            let latitude_deg = |v: [f64; 3]| {
                v.iter()
                    .zip(SATURN_POLE)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
                    .asin()
                    .to_degrees()
            };
            let ring_sin = (latitude_deg(apparent.from_sun) * latitude_deg(apparent.direction))
                .max(0.0)
                .sqrt()
                .to_radians()
                .sin();
            -8.914 - 1.825 * ring_sin + 0.026 * phase_deg
                - 0.378 * ring_sin * (-2.25 * phase_deg).exp()
        }
        Body::Uranus => -7.110,
        Body::Neptune => -7.00,
    };
    absolute_mag + 5.0 * (apparent.sun_distance_au * distance_au).log10()
}

fn b_v_mag(body: Body) -> f64 {
    match body {
        Body::Sun => 0.65,
        Body::Moon => 0.92,
        Body::Mercury => 0.93,
        Body::Venus => 0.82,
        Body::Mars => 1.36,
        Body::Jupiter => 0.83,
        Body::Saturn => 1.04,
        Body::Uranus => 0.56,
        Body::Neptune => 0.41,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden.syzp");

    fn golden() -> Bodies {
        let Ok(bodies) = Pack::open(GOLDEN).and_then(|pack| from_pack(&pack)) else {
            panic!("the golden pack did not read");
        };
        bodies
    }

    fn utc(unix_ms: i64) -> astro::Utc {
        let Some(utc) = astro::Utc::from_unix_ms(unix_ms) else {
            panic!("{unix_ms} ms is out of range");
        };
        utc
    }

    fn seen_at(phase_deg: f64, sun_distance_au: f64, distance_au: f64) -> Apparent {
        let phase_rad = phase_deg.to_radians();
        Apparent {
            direction: [1.0, 0.0, 0.0],
            distance_au,
            sun_distance_au,
            from_sun: [phase_rad.cos(), phase_rad.sin(), 0.0],
        }
    }

    #[test]
    fn magnitudes_match_hand_values() {
        let cases = [
            (Body::Jupiter, 0.0, 5.2, 4.2, -2.69, 0.01),
            (Body::Neptune, 0.0, 30.07, 29.07, 7.71, 0.01),
            (Body::Sun, 0.0, 0.0, 1.0, -26.74, 0.01),
            (Body::Moon, 0.0, 1.0, 0.002_569_55, -12.73, 0.01),
            (Body::Moon, 90.0, 1.0, 0.002_569_55, -10.128, 0.01),
            (Body::Moon, 40.0, 1.0, 0.002_569_55, -11.680, 0.01),
            (Body::Mercury, 60.0, 1.0, 1.0, 1.301, 0.01),
            (Body::Mercury, 100.0, 1.0, 1.0, 2.618, 0.01),
            (Body::Venus, 100.0, 1.0, 1.0, -2.722, 0.01),
            (Body::Venus, 170.0, 1.0, 1.0, -0.715, 0.01),
            (Body::Venus, 117.0, 0.723, 0.40, -4.99, 0.02),
            (Body::Mars, 40.0, 1.5, 1.0, -0.022, 0.01),
            (Body::Mars, 60.0, 1.0, 1.0, -0.671, 0.01),
            (Body::Jupiter, 10.0, 1.0, 1.0, -9.337, 0.01),
        ];
        for (body, phase_deg, sun_distance_au, distance_au, expected, tolerance) in cases {
            let actual = magnitude(body, &seen_at(phase_deg, sun_distance_au, distance_au));
            assert!(
                (actual - expected).abs() <= tolerance,
                "{body:?} at {phase_deg}° gave {actual}, expected {expected}"
            );
        }
    }

    #[test]
    fn phase_laws_join_at_their_branch_points() {
        for (body, below_deg, above_deg) in
            [(Body::Venus, 163.6, 163.8), (Body::Mars, 49.99, 50.01)]
        {
            let below = magnitude(body, &seen_at(below_deg, 1.0, 1.0));
            let above = magnitude(body, &seen_at(above_deg, 1.0, 1.0));
            assert!(
                (above - below).abs() <= 0.01,
                "{body:?} jumped from {below} to {above}"
            );
        }
    }

    #[test]
    fn magnitudes_are_finite_over_every_phase() {
        for body in Body::ALL {
            for phase in 0..=180 {
                let mut apparent = seen_at(f64::from(phase), 1.0, 1.0);
                if body == Body::Sun {
                    apparent.sun_distance_au = 0.0;
                    apparent.from_sun = [0.0; 3];
                }
                let actual = magnitude(body, &apparent);
                assert!(actual.is_finite(), "{body:?} at {phase}° gave {actual}");
            }
        }
    }

    fn from_saturn_pole(polar_deg: f64, azimuth_rad: f64) -> [f64; 3] {
        let [x, y, z] = SATURN_POLE;
        let across = (x * x + z * z).sqrt();
        let first = [z / across, 0.0, -x / across];
        let second = [y * first[2], z * first[0] - x * first[2], -y * first[0]];
        let (sin_polar, cos_polar) = polar_deg.to_radians().sin_cos();
        let (sin_azimuth, cos_azimuth) = azimuth_rad.sin_cos();
        std::array::from_fn(|index| {
            cos_polar * SATURN_POLE[index]
                + sin_polar * (cos_azimuth * first[index] + sin_azimuth * second[index])
        })
    }

    #[test]
    fn saturn_is_dimmest_with_the_rings_edge_on() {
        let (sin_open, cos_open) = 64f64.to_radians().sin_cos();
        let six_deg_apart =
            ((6f64.to_radians().cos() - cos_open * cos_open) / (sin_open * sin_open)).acos();
        let cases = [
            (
                from_saturn_pole(64.0, 0.0),
                from_saturn_pole(64.0, six_deg_apart),
                -9.558,
            ),
            (
                from_saturn_pole(90.0, 0.0),
                from_saturn_pole(90.0, 0.0),
                -8.914,
            ),
            (
                from_saturn_pole(91.5, 0.0),
                from_saturn_pole(88.5, 0.0),
                -8.836,
            ),
        ];
        for (from_sun, direction, expected) in cases {
            let apparent = Apparent {
                direction,
                distance_au: 1.0,
                sun_distance_au: 1.0,
                from_sun,
            };
            let actual = magnitude(Body::Saturn, &apparent);
            assert!(
                (actual - expected).abs() <= 0.01,
                "Saturn gave {actual}, expected {expected}"
            );
        }
    }

    #[test]
    fn bodies_read_the_golden_pack() {
        let bodies = golden();
        let points = bodies.points(&bodies.places(utc(1_797_105_600_000), crate::DEFAULT_OBSERVER));
        let [x, y, z] = points[0].direction.map(f64::from);
        assert!(
            (x + 1.0).abs() <= 1e-4 && y.abs() <= 1e-4 && z.abs() <= 1e-4,
            "{:?}",
            points[0]
        );
        assert!((points[0].size_dp - 6.0).abs() <= 1e-6, "{:?}", points[0]);
        for point in &points {
            let [x, y, z] = point.direction.map(f64::from);
            assert!(
                ((x * x + y * y + z * z).sqrt() - 1.0).abs() <= 1e-6,
                "{point:?}"
            );
        }
    }

    #[test]
    fn bodies_place_at_the_edges_of_the_supported_years() {
        let bodies = golden();
        for unix_ms in [-2_208_988_800_000, 4_133_980_799_999] {
            for point in bodies.points(&bodies.places(utc(unix_ms), crate::DEFAULT_OBSERVER)) {
                assert!(point.size_dp > 0.0, "{point:?} at {unix_ms} ms");
            }
        }
    }

    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }

    #[test]
    fn flipped_ephemeris_bytes_never_panic() {
        let read = |at: usize| {
            let mut field = [0; 8];
            field.copy_from_slice(&GOLDEN[at..at + 8]);
            usize::try_from(u64::from_le_bytes(field)).unwrap_or(usize::MAX)
        };
        let entry = 32 + 24 * 4;
        let (offset, length) = (read(entry + 8), read(entry + 16));
        for index in offset..offset + length {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            let crc = crc32(&pack[offset..offset + length]);
            pack[entry + 4..entry + 8].copy_from_slice(&crc.to_le_bytes());
            let Ok(bodies) = Pack::open(&pack).and_then(|pack| from_pack(&pack)) else {
                continue;
            };
            for unix_ms in [-2_208_988_800_000, 4_133_980_799_999] {
                bodies.places(utc(unix_ms), crate::DEFAULT_OBSERVER);
            }
        }
    }

    #[test]
    fn short_or_missing_series_are_rejected() {
        let Ok(pack) = Pack::open(GOLDEN) else {
            panic!("the golden pack did not open");
        };
        let golden_series = || pack.series().iter().map(chebyshev).collect::<Vec<_>>();
        let ratio = pack.earth_moon_mass_ratio();
        let without_moon = golden_series()
            .into_iter()
            .filter(|series| series.naif_id != Body::Moon.naif_id())
            .collect();
        let late = golden_series()
            .into_iter()
            .map(|series| ChebyshevSeries {
                start_jd: series.start_jd + 1.0,
                ..series
            })
            .collect();
        for series in [without_moon, late] {
            assert!(matches!(
                ephemeris_from(ratio, series),
                Err(PackError::BadSection { kind: 4, .. })
            ));
        }
    }
}
