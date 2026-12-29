use std::f64::consts::{FRAC_PI_2, PI};

use astro::{multiply, rotate};

use crate::atmosphere;
use crate::bodies::{BODY_COUNT, Bodies, BodyPlace};
use crate::camera::{Camera, rotate_back};
use crate::fades::{Fades, Layer};
use crate::{STAR_EPOCH_JD, StarEpoch, deep_sky};

const MAX_CATALOGUE_OFFSET_RAD: f64 = PI / 90.0;
const MAX_REFRACTION_RAD: f64 = PI / 270.0;
const MAX_ABERRATION_RAD: f64 = 1.1e-4;
const FASTEST_STAR_RAD_PER_YEAR: f64 = 6e-5;

const DUSK_SUN_RAD: f64 = PI / 60.0;
const DARK_SUN_RAD: f64 = -PI / 9.0;

const BRIGHTEST_DEEP_SKY_MAG: f64 = -1.0;

const FULL_BRIGHTNESS_MAG: f64 = 6.0;
const WIDEST_ZOOMED_FOV_RAD: f64 = PI / 4.0;
const DEEPEST_ZOOM_GAIN_MAG: f64 = 4.3;
const DEEPEST_ASTEROID_GAIN_MAG: f64 = 8.0;
const SHOWN_MARGIN_MAG: f64 = 0.5;

const REFRACTION_ROUNDS: usize = 8;

#[derive(Debug)]
pub(crate) struct Scene {
    pub horizontal_from_icrs: [[f64; 3]; 3],
    pub vantage: astro::Vantage,
    pub epoch: StarEpoch,
    pub places: [Option<BodyPlace>; BODY_COUNT],
    pub sun_altitude_rad: f64,
    pub sun_horizontal: Option<[f64; 3]>,
    pub limit_mag: f64,
    pub ground_level: f64,
    pub layers: Fades,
}

impl Scene {
    pub(crate) fn new(
        bodies: &Bodies,
        utc: astro::Utc,
        observer: astro::Observer,
        layers: Fades,
    ) -> Self {
        let atmosphere = layers.amount(Layer::Atmosphere);
        let vantage = bodies.ephemeris().vantage(utc, observer);
        let horizontal_from_icrs = vantage.horizontal_from_icrs;
        let places = bodies.places(&vantage);
        let sun = places[0]
            .filter(|_| atmosphere > 0.0)
            .map(|sun| rotate(horizontal_from_icrs, sun.direction));
        let sun_altitude_rad = sun.map_or(-FRAC_PI_2, |sun| {
            let altitude_rad = sun[2].clamp(-1.0, 1.0).asin();
            let dusk_rad = altitude_rad.min(DUSK_SUN_RAD);
            let dark_rad = altitude_rad.min(DARK_SUN_RAD);
            dark_rad
                + (dusk_rad - dark_rad) * atmosphere
                + (altitude_rad - dusk_rad) * atmosphere.powi(8)
        });
        let is_day = atmosphere::daylight(sun_altitude_rad) > 0.0;
        Self {
            horizontal_from_icrs,
            vantage,
            epoch: StarEpoch {
                years: astro::julian_years_since(STAR_EPOCH_JD, utc),
                earth_beta: vantage.earth_beta().unwrap_or([0.0; 3]),
            },
            places,
            sun_altitude_rad,
            sun_horizontal: sun.filter(|_| is_day).map(apparent_horizontal),
            limit_mag: atmosphere::display_limit(sun_altitude_rad),
            ground_level: ((layers.amount(Layer::Ground) - 1.0) * FRAC_PI_2).sin(),
            layers,
        }
    }

    pub(crate) fn near(
        &self,
        camera: &Camera,
        centre_px: [f64; 2],
        radius_px: f64,
    ) -> impl Fn([f64; 3]) -> bool + use<> {
        let cone = self
            .catalogue_cone(camera, centre_px, radius_px)
            .map(|(centre, reach_rad)| (centre, reach_rad.cos()));
        move |direction| {
            cone.is_some_and(|(centre, cos_reach)| astro::dot(centre, direction) >= cos_reach)
        }
    }

    pub(crate) fn cone(
        &self,
        camera: &Camera,
        centre_px: [f64; 2],
        radius_px: f64,
    ) -> Option<([f64; 3], f64)> {
        let centre = camera.unproject(centre_px)?;
        let reach_rad = 2.0 * radius_px / camera.pixels_per_unit()? + MAX_CATALOGUE_OFFSET_RAD;
        let centre_icrs = rotate_back(&self.horizontal_from_icrs, centre);
        Some((centre_icrs, reach_rad.min(PI)))
    }

    pub(crate) fn catalogue_cone(
        &self,
        camera: &Camera,
        centre_px: [f64; 2],
        radius_px: f64,
    ) -> Option<([f64; 3], f64)> {
        let (centre, _) = self.cone(camera, centre_px, radius_px)?;
        let shown_rad = 2.0 * radius_px / camera.pixels_per_unit()?;
        let offset_rad = self.most_offset_rad(camera, centre_px, shown_rad)?;
        Some((centre, (shown_rad + offset_rad).min(PI)))
    }

    fn most_offset_rad(&self, camera: &Camera, centre_px: [f64; 2], shown_rad: f64) -> Option<f64> {
        let altitude_rad = camera.unproject(centre_px)?[2].clamp(-1.0, 1.0).asin();
        let lowest_rad = altitude_rad - shown_rad - MAX_REFRACTION_RAD;
        Some(
            astro::refraction_rad(lowest_rad)
                + MAX_ABERRATION_RAD
                + FASTEST_STAR_RAD_PER_YEAR * self.epoch.years.abs(),
        )
    }

    pub(crate) fn may_be_on_screen(
        &self,
        camera: &Camera,
    ) -> Option<impl Fn([f64; 3]) -> bool + use<>> {
        let pixels_per_unit = camera.pixels_per_unit()?;
        let centre_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
        let half = centre_px.map(|half_px| half_px / pixels_per_unit);
        let shown_rad = 2.0 * half[0].hypot(half[1]);
        let offset = self.most_offset_rad(camera, centre_px, shown_rad)?;
        let view_from_icrs = multiply(camera.view_from_horizontal(), self.horizontal_from_icrs);
        Some(move |direction| {
            let [x, y, z] = rotate(view_from_icrs, direction);
            let depth = 1.0 - z + offset;
            x.abs() <= half[0] * depth + offset && y.abs() <= half[1] * depth + offset
        })
    }

    pub(crate) fn visible(&self, icrs: [f64; 3], v_mag: f64) -> bool {
        self.dimmed_mag(icrs, v_mag) < self.limit_mag
    }

    pub(crate) fn dimmed_mag(&self, icrs: [f64; 3], v_mag: f64) -> f64 {
        if self.layers.amount(Layer::Atmosphere) <= 0.0 {
            return v_mag;
        }
        self.dimmed_mag_at(self.drawn_horizontal(icrs), v_mag)
    }

    pub(crate) fn is_brighter_at(&self, horizontal: [f64; 3], v_mag: f64, limit_mag: f64) -> bool {
        let atmosphere = self.layers.amount(Layer::Atmosphere);
        v_mag + atmosphere * astro::most_extinction_mag(horizontal[2]) < limit_mag
            || self.dimmed_mag_at(horizontal, v_mag) < limit_mag
    }

    fn dimmed_mag_at(&self, horizontal: [f64; 3], v_mag: f64) -> f64 {
        let atmosphere = self.layers.amount(Layer::Atmosphere);
        if atmosphere <= 0.0 {
            return v_mag;
        }
        let altitude_rad = horizontal[2].clamp(-1.0, 1.0).asin();
        v_mag + atmosphere * astro::extinction_mag(altitude_rad.abs())
    }

    pub(crate) fn star_limit_mag(&self, fov_rad: f64) -> f64 {
        self.limit_mag + self.zoom_gain_mag(fov_rad)
    }

    pub(crate) fn asteroid_limit_mag(&self, fov_rad: f64) -> f64 {
        self.limit_mag
            + (5.0 * (WIDEST_ZOOMED_FOV_RAD / fov_rad).log10())
                .clamp(0.0, DEEPEST_ASTEROID_GAIN_MAG)
    }

    pub(crate) fn full_brightness_mag(&self, fov_rad: f64) -> f64 {
        FULL_BRIGHTNESS_MAG + self.zoom_gain_mag(fov_rad)
    }

    pub(crate) fn fov_showing_rad(&self, icrs: [f64; 3], v_mag: f64) -> f64 {
        self.fov_gaining_rad(icrs, v_mag, DEEPEST_ZOOM_GAIN_MAG)
    }

    pub(crate) fn fov_showing_asteroid_rad(&self, icrs: [f64; 3], v_mag: f64) -> f64 {
        self.fov_gaining_rad(icrs, v_mag, DEEPEST_ASTEROID_GAIN_MAG)
    }

    fn fov_gaining_rad(&self, icrs: [f64; 3], v_mag: f64, most_mag: f64) -> f64 {
        let gain_mag = self.dimmed_mag(icrs, v_mag) - self.limit_mag + SHOWN_MARGIN_MAG;
        WIDEST_ZOOMED_FOV_RAD / 10.0_f64.powf(gain_mag.clamp(0.0, most_mag) / 5.0)
    }

    pub(crate) fn moved(&self, star: &astro::StarVectors) -> [f64; 3] {
        astro::moved_direction(star, self.epoch.years, self.epoch.earth_beta)
    }

    fn zoom_gain_mag(&self, fov_rad: f64) -> f64 {
        self.layers.amount(Layer::FaintStars)
            * (5.0 * (WIDEST_ZOOMED_FOV_RAD / fov_rad).log10()).clamp(0.0, DEEPEST_ZOOM_GAIN_MAG)
    }

    pub(crate) fn line_alpha(&self) -> f64 {
        if self.layers.shows(Layer::Constellations) {
            atmosphere::line_alpha(self.limit_mag)
        } else {
            0.0
        }
    }

    pub(crate) fn deep_sky_alpha(&self) -> f64 {
        if self.layers.shows(Layer::DeepSky) {
            atmosphere::darkness(self.limit_mag)
        } else {
            0.0
        }
    }

    pub(crate) fn deep_sky_limit_mag(&self, fov_rad: f64) -> f64 {
        let limit_mag = deep_sky::limit_mag(fov_rad);
        BRIGHTEST_DEEP_SKY_MAG
            + (limit_mag - BRIGHTEST_DEEP_SKY_MAG) * self.layers.amount(Layer::DeepSky)
    }

    pub(crate) fn is_under_ground(&self, horizontal: [f64; 3]) -> bool {
        horizontal[2] < self.ground_level
    }

    pub(crate) fn sky_luminance(&self, icrs: [f64; 3]) -> f64 {
        self.sun_horizontal.map_or(0.0, |sun| {
            let horizontal = self.drawn_horizontal(icrs);
            atmosphere::luminance(render::sky_at(
                atmosphere::sky_linear(self.sun_altitude_rad),
                atmosphere::low_sun(self.sun_altitude_rad),
                horizontal[2],
                (0..3).map(|axis| horizontal[axis] * sun[axis]).sum(),
            ))
        })
    }

    pub(crate) fn drawn_horizontal(&self, icrs: [f64; 3]) -> [f64; 3] {
        apparent_horizontal(rotate(self.horizontal_from_icrs, icrs))
    }

    pub(crate) fn screen_px(&self, camera: &Camera, icrs: [f64; 3]) -> Option<[f64; 2]> {
        self.screen_px_at(camera, self.drawn_horizontal(icrs))
    }

    pub(crate) fn screen_px_at(&self, camera: &Camera, horizontal: [f64; 3]) -> Option<[f64; 2]> {
        if self.is_under_ground(horizontal) {
            return None;
        }
        camera.project(horizontal)
    }
}

pub(crate) fn apparent_horizontal(horizontal: [f64; 3]) -> [f64; 3] {
    raised(
        horizontal,
        astro::refraction_rad(horizontal[2].clamp(-1.0, 1.0).asin()),
    )
}

pub(crate) fn true_horizontal(apparent: [f64; 3]) -> [f64; 3] {
    let apparent_rad = apparent[2].clamp(-1.0, 1.0).asin();
    let refraction_rad = (0..REFRACTION_ROUNDS).fold(0.0, |refraction_rad, _| {
        astro::refraction_rad(apparent_rad - refraction_rad)
    });
    raised(apparent, -refraction_rad)
}

fn raised(horizontal: [f64; 3], by_rad: f64) -> [f64; 3] {
    let zenith = [0.0, 0.0, 1.0];
    let sin_alt = horizontal[2];
    if 1.0 - sin_alt.abs() < 1e-6 {
        return horizontal;
    }
    let cos_alt = (1.0 - sin_alt * sin_alt).sqrt();
    let (sin_r, cos_r) = by_rad.sin_cos();
    [0, 1, 2].map(|axis| {
        horizontal[axis] * cos_r + (zenith[axis] - sin_alt * horizontal[axis]) / cos_alt * sin_r
    })
}
