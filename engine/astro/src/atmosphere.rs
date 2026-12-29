const EXTINCTION_MAG_PER_AIRMASS: f64 = 0.25;
pub const NIGHT_SKY_MAG: f64 = 21.6;
pub const DAY_SKY_MAG: f64 = 4.0;
const TWILIGHT: [(f64, f64); 5] = [
    (-18.0, NIGHT_SKY_MAG),
    (-12.0, 19.7),
    (-6.0, 13.3),
    (0.0, 7.5),
    (10.0, DAY_SKY_MAG),
];

pub fn refraction_rad(true_altitude_rad: f64) -> f64 {
    let h = true_altitude_rad.to_degrees().max(-1.0);
    let arcmin = 1.02 / (h + 10.3 / (h + 5.11)).to_radians().tan() + 0.001_927_9;
    (arcmin / 60.0).to_radians()
}

pub(crate) fn airmass(apparent_altitude_rad: f64) -> f64 {
    let z = 90.0 - apparent_altitude_rad.to_degrees().max(0.0);
    1.0 / (z.to_radians().cos() + 0.505_72 * (96.079_95 - z).powf(-1.6364))
}

pub fn sky_brightness(sun_altitude_rad: f64) -> f64 {
    let degrees = sun_altitude_rad.to_degrees();
    TWILIGHT
        .windows(2)
        .find_map(|pair| match *pair {
            [(from_deg, from_mag), (to_deg, to_mag)] if degrees <= to_deg => {
                let share = ((degrees - from_deg) / (to_deg - from_deg)).max(0.0);
                Some(from_mag + (to_mag - from_mag) * share)
            }
            _ => None,
        })
        .unwrap_or(DAY_SKY_MAG)
}

pub fn naked_eye_limit(sky_mag_arcsec2: f64) -> f64 {
    7.93 - 5.0 * (10.0_f64.powf(4.316 - sky_mag_arcsec2 / 5.0) + 1.0).log10()
}

pub fn extinction_mag(apparent_altitude_rad: f64) -> f64 {
    EXTINCTION_MAG_PER_AIRMASS * (airmass(apparent_altitude_rad) - 1.0)
}

pub fn most_extinction_mag(sin_altitude: f64) -> f64 {
    EXTINCTION_MAG_PER_AIRMASS * (1.0 / sin_altitude.abs() - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sun(degrees: f64) -> f64 {
        degrees.to_radians()
    }

    #[test]
    fn extinction_grows_from_the_zenith_to_the_horizon() {
        for (degrees, expected) in [(90.0_f64, 0.0), (30.0, 0.248), (10.0, 1.146)] {
            let actual = extinction_mag(degrees.to_radians());
            assert!((actual - expected).abs() <= 2e-3, "{actual} at {degrees}");
        }
    }

    #[test]
    fn extinction_stays_below_its_quick_estimate() {
        for hundredth in 0..=9_000 {
            let altitude_rad = f64::from(hundredth).to_radians() / 100.0;
            let (actual, most) = (
                extinction_mag(altitude_rad),
                most_extinction_mag(altitude_rad.sin()),
            );
            assert!(actual < most, "{actual} at {altitude_rad}, at most {most}");
        }
    }

    #[test]
    fn sky_brightness_follows_the_table() {
        for (degrees, expected) in [
            (-30.0, 21.6),
            (-18.0, 21.6),
            (-9.0, 16.5),
            (5.0, 5.75),
            (30.0, 4.0),
        ] {
            let actual = sky_brightness(sun(degrees));
            assert!(
                (actual - expected).abs() <= 1e-9,
                "Sun at {degrees}° gave {actual}"
            );
        }
    }

    #[test]
    fn limits_match_hand_values() {
        for (sky_mag, expected) in [(21.6, 6.434_827), (15.0, 1.247_560), (4.0, -9.650_662)] {
            let actual = naked_eye_limit(sky_mag);
            assert!(
                (actual - expected).abs() <= 1e-5,
                "sky {sky_mag} gave {actual}"
            );
        }
    }

    #[test]
    fn brightness_is_continuous() {
        let steps = (-250..=150).map(|tenth| sun(f64::from(tenth) / 10.0));
        let pairs = steps.clone().zip(steps.skip(1));
        for (before, after) in pairs {
            let step = (sky_brightness(after) - sky_brightness(before)).abs();
            assert!(step <= 0.13, "{step} mag at {}°", before.to_degrees());
        }
    }

    #[test]
    fn sky_physics_is_finite_everywhere() {
        for half in -180..=180 {
            let altitude = sun(f64::from(half) / 2.0);
            assert!(
                [
                    sky_brightness(altitude),
                    naked_eye_limit(sky_brightness(altitude)),
                    extinction_mag(altitude),
                ]
                .iter()
                .all(|value| value.is_finite()),
                "{}°",
                altitude.to_degrees()
            );
        }
    }
}
