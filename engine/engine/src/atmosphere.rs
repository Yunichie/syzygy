use std::f64::consts::PI;

use astro::{DAY_SKY_MAG, NIGHT_SKY_MAG, naked_eye_limit, sky_brightness};

pub(crate) const GROUND_NIGHT_LINEAR: [f64; 3] = [0.012, 0.010, 0.008];
const GROUND_DAY_LINEAR: [f64; 3] = [0.10, 0.09, 0.07];
const SKY_DAY_LINEAR: [f64; 3] = [0.16, 0.32, 0.75];
const LOW_SUN_RAD: f64 = PI / 18.0;
const BLACK_LABEL_SKY_LUMINANCE: f64 = 0.18;
const WHITE_LABEL_DAYLIGHT: f64 = 0.2;
pub(crate) const NIGHT_LIMIT_MAG: f64 = 8.0;
const LINES_FROM_LIMIT_MAG: f64 = 4.0;
const MILKY_WAY_ALPHA: f64 = 0.16;
const DARK_FROM_LIMIT_MAG: f64 = 6.0;
const TEXT_CONTRAST: f64 = 4.5;
const QUIET_TEXT_ALPHA: f64 = 0.74;
const DAY_TEXT_SRGB: f64 = 0.067;
const QUIET_DAY_TEXT_ALPHA: f64 = 0.85;
const GLASS_SHADE_SRGB: [f64; 3] = [0.055, 0.053, 0.05];
const GLASS_LIFT_SRGB: f64 = 0.028;

pub(crate) fn display_limit(sun_altitude_rad: f64) -> f64 {
    NIGHT_LIMIT_MAG + naked_eye_limit(sky_brightness(sun_altitude_rad))
        - naked_eye_limit(NIGHT_SKY_MAG)
}

pub(crate) fn line_alpha(limit_mag: f64) -> f64 {
    ((limit_mag - LINES_FROM_LIMIT_MAG) / 2.0).clamp(0.0, 1.0)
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

pub(crate) fn low_sun(sun_altitude_rad: f64) -> f64 {
    (1.0 - sun_altitude_rad.abs() / LOW_SUN_RAD).max(0.0)
}

fn darkest_sky_linear(sun_altitude_rad: f64) -> [f64; 3] {
    render::sky_at(
        sky_linear(sun_altitude_rad),
        low_sun(sun_altitude_rad),
        1.0,
        -1.0,
    )
}

fn brightest_sky_linear(sun_altitude_rad: f64) -> [f64; 3] {
    render::sky_at(
        sky_linear(sun_altitude_rad),
        low_sun(sun_altitude_rad),
        sun_altitude_rad.sin(),
        1.0,
    )
}

pub(crate) fn ground_linear(sun_altitude_rad: f64) -> [f64; 3] {
    let t = daylight(sun_altitude_rad);
    [0, 1, 2].map(|axis| {
        GROUND_NIGHT_LINEAR[axis] + (GROUND_DAY_LINEAR[axis] - GROUND_NIGHT_LINEAR[axis]) * t
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Veil {
    pub shade: f64,
    pub frost: f64,
}

pub(crate) fn glass_veil(sun_altitude_rad: f64, night: bool) -> Veil {
    let behind = [
        brightest_sky_linear(sun_altitude_rad),
        darkest_sky_linear(sun_altitude_rad),
        ground_linear(sun_altitude_rad),
    ];
    let least = |veil: fn(f64) -> Veil| {
        (0..=100)
            .map(|percent| veil(f64::from(percent) / 100.0))
            .find(|&veil| {
                behind
                    .iter()
                    .all(|&behind| text_contrast(behind, veil, night) >= TEXT_CONTRAST)
            })
            .unwrap_or(veil(1.0))
    };
    let shaded = least(|shade| Veil { shade, frost: 0.0 });
    if night || shaded.shade <= 0.0 {
        return shaded;
    }
    let frosted = least(|frost| Veil { shade: 0.0, frost });
    if frosted.frost <= shaded.shade {
        frosted
    } else {
        shaded
    }
}

fn text_contrast(behind_linear: [f64; 3], veil: Veil, night: bool) -> f64 {
    let is_light = veil.frost > 0.0;
    let glass = [0, 1, 2].map(|axis| {
        let behind = linear_to_srgb(behind_linear[axis]);
        let shaded = behind + (GLASS_SHADE_SRGB[axis] - behind) * veil.shade;
        (shaded + (1.0 - shaded) * veil.frost + GLASS_LIFT_SRGB).min(1.0)
    });
    let (ink, alpha) = if is_light {
        (DAY_TEXT_SRGB, QUIET_DAY_TEXT_ALPHA)
    } else {
        (1.0, QUIET_TEXT_ALPHA)
    };
    let text = glass.map(|channel| channel + (ink - channel) * alpha);
    let [mut glass, mut text] = [glass, text].map(|color| luminance(color.map(srgb_to_linear)));
    if night {
        text = luminance([1.0, 0.0, 0.0]);
        glass *= text;
    }
    (glass.max(text) + 0.05) / (glass.min(text) + 0.05)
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

pub(crate) fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) fn grid_alpha(night_strength: f64, sun_altitude_rad: f64) -> f64 {
    let alpha = srgb_to_linear(night_strength);
    alpha + (night_strength - alpha) * daylight(sun_altitude_rad)
}

pub(crate) fn label_ink(night_strength: f64, sky_luminance: f64) -> (f64, f64) {
    if sky_luminance > BLACK_LABEL_SKY_LUMINANCE {
        return (0.0, 1.0);
    }
    let day_luminance = luminance(SKY_DAY_LINEAR);
    let share = (sky_luminance / day_luminance / WHITE_LABEL_DAYLIGHT).min(1.0);
    let alpha = srgb_to_linear(night_strength);
    (1.0, alpha + (1.0 - alpha) * share)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labels::{
        CHOSEN_CONSTELLATION_NAME, CONSTELLATION_INK_LINEAR, CONSTELLATION_NAME, FAINTEST_NAME,
        star_strength,
    };

    fn whole_sky(sun_altitude_rad: f64) -> impl Iterator<Item = [f64; 3]> {
        let (sun_sin, sun_cos) = sun_altitude_rad.sin_cos();
        (-30..=30).flat_map(move |step| {
            let (sin, cos) = sun(f64::from(step) * 3.0).sin_cos();
            (0..=36).map(move |step| {
                let aside = sun(f64::from(step) * 5.0).cos();
                render::sky_at(
                    sky_linear(sun_altitude_rad),
                    low_sun(sun_altitude_rad),
                    sin,
                    sin * sun_sin + cos * sun_cos * aside,
                )
            })
        })
    }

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
    fn names_stand_out_everywhere_in_the_sky() {
        for quarter in -72..=360 {
            let altitude = sun(f64::from(quarter) / 4.0);
            for sky in whole_sky(altitude).map(luminance) {
                for strength in [1.0, FAINTEST_NAME] {
                    let (ink, alpha) = label_ink(strength, sky);
                    let label = sky + (ink - sky) * alpha;
                    let contrast = (label.max(sky) + 0.05) / (label.min(sky) + 0.05);
                    assert!(
                        contrast >= 4.5,
                        "{strength} has {contrast}:1 on {sky} at {}°",
                        altitude.to_degrees()
                    );
                }
            }
        }
    }

    #[test]
    fn constellations_are_readable() {
        let twilight = (-72..=0).map(|quarter| sun(f64::from(quarter) / 4.0));
        for altitude in twilight.filter(|&sun| line_alpha(display_limit(sun)) > 0.0) {
            for sky in whole_sky(altitude).map(luminance) {
                for strength in [CONSTELLATION_NAME, CHOSEN_CONSTELLATION_NAME] {
                    let (ink, alpha) = label_ink(strength, sky);
                    let ink = luminance(CONSTELLATION_INK_LINEAR) * ink;
                    let contrast = (sky + (ink - sky) * alpha + 0.05) / (sky + 0.05);
                    assert!(
                        contrast >= 4.5,
                        "{strength} has {contrast}:1 at {}°",
                        altitude.to_degrees()
                    );
                }
            }
        }
    }

    #[test]
    fn night_glass_has_no_veil() {
        for red in [false, true] {
            let veil = glass_veil(sun(-18.0), red);
            assert!(veil.shade <= 0.0 && veil.frost <= 0.0, "{veil:?}");
        }
    }

    #[test]
    fn day_glass_is_lightly_frosted_and_never_dark() {
        for degrees in 0..=90 {
            let veil = glass_veil(sun(f64::from(degrees)), false);
            assert!(
                veil.shade <= 0.0 && (0.2..0.35).contains(&veil.frost),
                "{degrees}° {veil:?}"
            );
        }
    }

    #[test]
    fn text_on_glass_is_readable_at_every_sun_height() {
        for half_degrees in -36..=180 {
            let altitude = sun(f64::from(half_degrees) / 2.0);
            for (night, most) in [(false, 0.5), (true, 0.85)] {
                let veil = glass_veil(altitude, night);
                for behind in whole_sky(altitude).chain([ground_linear(altitude)]) {
                    let contrast = text_contrast(behind, veil, night);
                    assert!(
                        contrast >= 4.5,
                        "{half_degrees}/2° {night}: {contrast}:1 at {veil:?}"
                    );
                }
                assert!(
                    veil.shade.max(veil.frost) < most && veil.shade.min(veil.frost) <= 0.0,
                    "{half_degrees}/2° {night}: {veil:?}"
                );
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
        for (limit_mag, expected) in [(8.0, 1.0), (6.0, 1.0), (5.0, 0.5), (4.0, 0.0), (-8.09, 0.0)]
        {
            let actual = line_alpha(limit_mag);
            assert!((actual - expected).abs() <= 1e-9, "{limit_mag}: {actual}");
        }
    }

    #[test]
    fn night_names_keep_their_strength() {
        for (v_mag, strength) in [(-4.0, 0.92), (0.6, 0.92), (1.6, 0.7), (6.0, FAINTEST_NAME)] {
            assert!((star_strength(v_mag) - strength).abs() <= 1e-9, "{v_mag}");
            let (ink, alpha) = label_ink(strength, 0.0);
            assert!((ink - 1.0).abs() <= 1e-9 && (linear_to_srgb(alpha) - strength).abs() <= 1e-3);
        }
    }
}
