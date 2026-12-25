use crate::{Apparent, Body};

const MOON_MEAN_DISTANCE_AU: f64 = 0.002_569_55;
const SATURN_POLE: [f64; 3] = [0.085_478_83, 0.073_235_76, 0.993_644_75];

pub fn asteroid_magnitude(h_mag: f64, g: f64, apparent: &Apparent) -> f64 {
    let half_phase = (apparent.phase_angle_rad() / 2.0).tan();
    let dimming = |scale: f64, power: f64| (-scale * half_phase.powf(power)).exp();
    let share = (1.0 - g) * dimming(3.33, 0.63) + g * dimming(1.87, 1.22);
    h_mag + 5.0 * (apparent.sun_distance_au * apparent.distance_au).log10() - 2.5 * share.log10()
}

pub fn magnitude(body: Body, apparent: &Apparent) -> f64 {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
