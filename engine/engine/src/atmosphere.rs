const EXTINCTION_MAG_PER_AIRMASS: f64 = 0.25;
pub(crate) const GROUND_NIGHT_LINEAR: [f64; 3] = [0.012, 0.010, 0.008];
const GROUND_DAY_LINEAR: [f64; 3] = [0.10, 0.09, 0.07];
const SKY_DAY_LINEAR: [f64; 3] = [0.16, 0.32, 0.75];
const BLACK_LABEL_SKY_LUMINANCE: f64 = 0.18;
const WHITE_LABEL_DAYLIGHT: f64 = 0.2;
const NIGHT_SKY_MAG: f64 = 21.6;
const DAY_SKY_MAG: f64 = 4.0;
pub(crate) const NIGHT_LIMIT_MAG: f64 = 8.0;
const LINE_ALPHA: f64 = 0.6;
const LINES_FROM_LIMIT_MAG: f64 = 4.0;
const TWILIGHT: [(f64, f64); 5] = [
    (-18.0, NIGHT_SKY_MAG),
    (-12.0, 19.7),
    (-6.0, 13.3),
    (0.0, 7.5),
    (10.0, DAY_SKY_MAG),
];

pub(crate) fn sky_brightness(sun_altitude_rad: f64) -> f64 {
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

pub(crate) fn naked_eye_limit(sky_mag_arcsec2: f64) -> f64 {
    7.93 - 5.0 * (10.0_f64.powf(4.316 - sky_mag_arcsec2 / 5.0) + 1.0).log10()
}

pub(crate) fn display_limit(sun_altitude_rad: f64) -> f64 {
    NIGHT_LIMIT_MAG + naked_eye_limit(sky_brightness(sun_altitude_rad))
        - naked_eye_limit(NIGHT_SKY_MAG)
}

pub(crate) fn line_alpha(limit_mag: f64) -> f64 {
    LINE_ALPHA * ((limit_mag - LINES_FROM_LIMIT_MAG) / 2.0).clamp(0.0, 1.0)
}

pub(crate) fn daylight(sun_altitude_rad: f64) -> f64 {
    ((NIGHT_SKY_MAG - sky_brightness(sun_altitude_rad)) / (NIGHT_SKY_MAG - DAY_SKY_MAG))
        .clamp(0.0, 1.0)
        .powf(2.2)
}

pub(crate) fn sky_linear(sun_altitude_rad: f64) -> [f64; 3] {
    let t = daylight(sun_altitude_rad);
    SKY_DAY_LINEAR.map(|channel| channel * t)
}

pub(crate) fn ground_linear(sun_altitude_rad: f64) -> [f64; 3] {
    let t = daylight(sun_altitude_rad);
    [0, 1, 2].map(|axis| {
        GROUND_NIGHT_LINEAR[axis] + (GROUND_DAY_LINEAR[axis] - GROUND_NIGHT_LINEAR[axis]) * t
    })
}

fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) fn label_linear(night_linear: [f64; 3], sun_altitude_rad: f64) -> [f64; 3] {
    if luminance(sky_linear(sun_altitude_rad)) > BLACK_LABEL_SKY_LUMINANCE {
        return [0.0; 3];
    }
    let share = (daylight(sun_altitude_rad) / WHITE_LABEL_DAYLIGHT).min(1.0);
    night_linear.map(|channel| channel + (1.0 - channel) * share)
}

pub(crate) fn extinction_mag(apparent_altitude_rad: f64) -> f64 {
    EXTINCTION_MAG_PER_AIRMASS * (astro::airmass(apparent_altitude_rad) - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labels::{BODY_LABEL_LINEAR, STAR_LABEL_LINEAR};
    use crate::sky::RING_LINEAR;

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
        for (degrees, expected) in [
            (-20.0, 8.0),
            (-6.0, 1.167_748),
            (0.0, -4.588_142),
            (30.0, -8.085_489),
        ] {
            let actual = display_limit(sun(degrees));
            assert!(
                (actual - expected).abs() <= 1e-5,
                "Sun at {degrees}° gave {actual}"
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
            assert!(
                display_limit(after) <= display_limit(before),
                "the limit rose at {}°",
                before.to_degrees()
            );
        }
    }

    #[test]
    fn atmosphere_is_finite_everywhere() {
        for half in -180..=180 {
            let altitude = sun(f64::from(half) / 2.0);
            let sky = sky_linear(altitude);
            let ground = ground_linear(altitude);
            assert!(
                [
                    sky_brightness(altitude),
                    naked_eye_limit(sky_brightness(altitude)),
                    display_limit(altitude),
                    daylight(altitude),
                    extinction_mag(altitude),
                ]
                .iter()
                .all(|value| value.is_finite())
                    && sky
                        .iter()
                        .chain(&ground)
                        .all(|channel| (0.0..=1.0).contains(channel)),
                "{}° gave sky {sky:?}, ground {ground:?}",
                altitude.to_degrees()
            );
        }
    }

    #[test]
    fn night_is_unchanged() {
        let night = sun(-20.0);
        assert!(
            sky_linear(night)
                .iter()
                .all(|channel| channel.abs() <= 1e-12)
                && ground_linear(night)
                    .iter()
                    .zip(GROUND_NIGHT_LINEAR)
                    .all(|(actual, expected)| (actual - expected).abs() <= 1e-12)
                && (display_limit(night) - 8.0).abs() <= 1e-12,
            "{:?} {:?} {}",
            sky_linear(night),
            ground_linear(night),
            display_limit(night)
        );
    }

    #[test]
    fn labels_stand_out_from_the_sky() {
        for quarter in -72..=60 {
            let altitude = sun(f64::from(quarter) / 4.0);
            let sky = luminance(sky_linear(altitude));
            for night_linear in [BODY_LABEL_LINEAR, STAR_LABEL_LINEAR, RING_LINEAR] {
                let label = luminance(label_linear(night_linear, altitude));
                let contrast = (label.max(sky) + 0.05) / (label.min(sky) + 0.05);
                assert!(
                    contrast >= 4.5,
                    "{night_linear:?} has {contrast}:1 at {}°",
                    altitude.to_degrees()
                );
            }
        }
    }

    #[test]
    fn line_alpha_follows_the_limit() {
        for (limit_mag, expected) in [(8.0, 0.6), (6.0, 0.6), (5.0, 0.3), (4.0, 0.0), (-8.09, 0.0)]
        {
            let actual = line_alpha(limit_mag);
            assert!((actual - expected).abs() <= 1e-9, "{limit_mag}: {actual}");
        }
    }

    #[test]
    fn night_labels_keep_their_colours() {
        for degrees in [-18.0, -30.0, -90.0] {
            for night_linear in [BODY_LABEL_LINEAR, STAR_LABEL_LINEAR] {
                let label = label_linear(night_linear, sun(degrees));
                assert!(
                    label
                        .iter()
                        .zip(night_linear)
                        .all(|(actual, expected)| (actual - expected).abs() <= 1e-6),
                    "{night_linear:?} became {label:?} at {degrees}°"
                );
            }
        }
    }
}
