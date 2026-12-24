use astro::{DAY_SKY_MAG, NIGHT_SKY_MAG, naked_eye_limit, sky_brightness};

pub(crate) const GROUND_NIGHT_LINEAR: [f64; 3] = [0.012, 0.010, 0.008];
const GROUND_DAY_LINEAR: [f64; 3] = [0.10, 0.09, 0.07];
const SKY_DAY_LINEAR: [f64; 3] = [0.16, 0.32, 0.75];
const BLACK_LABEL_SKY_LUMINANCE: f64 = 0.18;
const WHITE_LABEL_DAYLIGHT: f64 = 0.2;
pub(crate) const NIGHT_LIMIT_MAG: f64 = 8.0;
const LINE_ALPHA: f64 = 0.6;
const LINES_FROM_LIMIT_MAG: f64 = 4.0;
const MILKY_WAY_ALPHA: f64 = 0.16;
const DARK_FROM_LIMIT_MAG: f64 = 6.0;
const TEXT_CONTRAST: f64 = 4.5;
const QUIET_TEXT_ALPHA: f64 = 0.74;
const GLASS_SHADE_SRGB: [f64; 3] = [0.055, 0.053, 0.05];
const GLASS_LIFT_SRGB: f64 = 0.028;

pub(crate) fn display_limit(sun_altitude_rad: f64) -> f64 {
    NIGHT_LIMIT_MAG + naked_eye_limit(sky_brightness(sun_altitude_rad))
        - naked_eye_limit(NIGHT_SKY_MAG)
}

pub(crate) fn line_alpha(limit_mag: f64) -> f64 {
    LINE_ALPHA * ((limit_mag - LINES_FROM_LIMIT_MAG) / 2.0).clamp(0.0, 1.0)
}

pub(crate) fn darkness(limit_mag: f64) -> f64 {
    ((limit_mag - DARK_FROM_LIMIT_MAG) / 2.0).clamp(0.0, 1.0)
}

pub(crate) fn milky_way_alpha(limit_mag: f64, fov_rad: f64) -> f64 {
    let wide = ((fov_rad.to_degrees() - 5.0) / 15.0).clamp(0.0, 1.0);
    MILKY_WAY_ALPHA * darkness(limit_mag) * wide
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

pub(crate) fn glass_shade(sky_linear: [f64; 3], ground_linear: [f64; 3], night: bool) -> f64 {
    (0..=100)
        .map(|percent| f64::from(percent) / 100.0)
        .find(|&shade| {
            [sky_linear, ground_linear]
                .iter()
                .all(|&behind| text_contrast(behind, shade, night) >= TEXT_CONTRAST)
        })
        .unwrap_or(1.0)
}

fn text_contrast(behind_linear: [f64; 3], shade: f64, night: bool) -> f64 {
    let glass = [0, 1, 2].map(|axis| {
        let behind = linear_to_srgb(behind_linear[axis]);
        behind + (GLASS_SHADE_SRGB[axis] - behind) * shade + GLASS_LIFT_SRGB
    });
    let text = glass.map(|channel| channel + (1.0 - channel) * QUIET_TEXT_ALPHA);
    let [mut glass, mut text] = [glass, text].map(|color| luminance(color.map(srgb_to_linear)));
    if night {
        text = luminance([1.0, 0.0, 0.0]);
        glass *= text;
    }
    (text + 0.05) / (glass + 0.05)
}

fn linear_to_srgb(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labels::{BODY_LABEL_LINEAR, STAR_LABEL_LINEAR};
    use crate::sky::RING_LINEAR;

    fn sun(degrees: f64) -> f64 {
        degrees.to_radians()
    }

    #[test]
    fn display_limits_match_hand_values() {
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
    fn the_limit_never_rises_as_the_sun_climbs() {
        let steps = (-250..=150).map(|tenth| sun(f64::from(tenth) / 10.0));
        let pairs = steps.clone().zip(steps.skip(1));
        for (before, after) in pairs {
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
                [display_limit(altitude), daylight(altitude)]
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
    fn night_glass_has_no_shade() {
        let night = sun(-18.0);
        for red in [false, true] {
            assert!(glass_shade(sky_linear(night), ground_linear(night), red) <= 0.0);
        }
    }

    #[test]
    fn text_on_glass_is_readable_at_every_sun_height() {
        for degrees in -18..=90 {
            let altitude = sun(f64::from(degrees));
            let (sky, ground) = (sky_linear(altitude), ground_linear(altitude));
            for (night, most) in [(false, 0.6), (true, 0.8)] {
                let shade = glass_shade(sky, ground, night);
                for behind in [sky, ground] {
                    let contrast = text_contrast(behind, shade, night);
                    assert!(
                        contrast >= 4.5,
                        "{degrees}° {night}: {contrast}:1 at {shade}"
                    );
                }
                assert!(shade < most, "{degrees}° {night}: {shade}");
            }
        }
    }

    #[test]
    fn milky_way_alpha_follows_the_sky_and_the_zoom() {
        for (limit_mag, fov_deg, expected) in [
            (8.0, 90.0, 0.16),
            (7.0, 90.0, 0.08),
            (6.0, 90.0, 0.0),
            (-8.0, 90.0, 0.0),
            (8.0, 20.0, 0.16),
            (8.0, 12.5, 0.08),
            (8.0, 5.0, 0.0),
            (8.0, 0.05, 0.0),
        ] {
            let actual = milky_way_alpha(limit_mag, f64::to_radians(fov_deg));
            assert!(
                (actual - expected).abs() <= 1e-9,
                "{limit_mag} {fov_deg}: {actual}"
            );
        }
        assert!(milky_way_alpha(display_limit(sun(-6.0)), 1.5) <= 0.0);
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
