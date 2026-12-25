use std::f64::consts::{FRAC_PI_2, PI};

use astro::rotate;

use crate::atmosphere;
use crate::bodies::{BODY_COUNT, Bodies, BodyPlace};
use crate::camera::{Camera, rotate_back};
use crate::{STAR_EPOCH_JD, StarEpoch};

const MAX_CATALOGUE_OFFSET_RAD: f64 = PI / 90.0;

const REFRACTION_ROUNDS: usize = 8;

#[derive(Debug)]
pub(crate) struct Scene {
    pub horizontal_from_icrs: [[f64; 3]; 3],
    pub utc: astro::Utc,
    pub epoch: StarEpoch,
    pub places: [Option<BodyPlace>; BODY_COUNT],
    pub sun_altitude_rad: f64,
    pub sun_horizontal: Option<[f64; 3]>,
    pub limit_mag: f64,
    pub switches: Switches,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Switches {
    pub atmosphere: bool,
    pub ground: bool,
    pub constellations: bool,
    pub milky_way: bool,
    pub deep_sky: bool,
    pub names: bool,
    pub azimuthal_grid: bool,
    pub equatorial_grid: bool,
}

impl Scene {
    pub(crate) fn new(
        bodies: &Bodies,
        utc: astro::Utc,
        observer: astro::Observer,
        switches: Switches,
    ) -> Self {
        let horizontal_from_icrs = astro::horizontal_from_icrs(utc, observer);
        let places = bodies.places(utc, observer);
        let sun = places[0]
            .filter(|_| switches.atmosphere)
            .map(|sun| rotate(horizontal_from_icrs, sun.direction));
        let sun_altitude_rad = sun.map_or(-FRAC_PI_2, |sun| sun[2].clamp(-1.0, 1.0).asin());
        let is_day = atmosphere::daylight(sun_altitude_rad) > 0.0;
        Self {
            horizontal_from_icrs,
            utc,
            epoch: StarEpoch {
                years: astro::julian_years_since(STAR_EPOCH_JD, utc),
                earth_beta: bodies.earth_beta(utc),
            },
            places,
            sun_altitude_rad,
            sun_horizontal: sun.filter(|_| is_day).map(apparent_horizontal),
            limit_mag: atmosphere::display_limit(sun_altitude_rad),
            switches,
        }
    }

    pub(crate) fn near(
        &self,
        camera: &Camera,
        centre_px: [f64; 2],
        radius_px: f64,
    ) -> impl Fn([f64; 3]) -> bool + use<> {
        let cone = camera
            .unproject(centre_px)
            .zip(camera.pixels_per_unit())
            .map(|(centre, pixels_per_unit)| {
                let reach_rad = 2.0 * radius_px / pixels_per_unit + MAX_CATALOGUE_OFFSET_RAD;
                let centre_icrs = rotate_back(&self.horizontal_from_icrs, centre);
                (centre_icrs, reach_rad.min(PI).cos())
            });
        move |direction| {
            cone.is_some_and(|(centre, cos_reach)| astro::dot(centre, direction) >= cos_reach)
        }
    }

    pub(crate) fn visible(&self, icrs: [f64; 3], v_mag: f64) -> bool {
        self.dimmed_mag(icrs, v_mag) < self.limit_mag
    }

    pub(crate) fn dimmed_mag(&self, icrs: [f64; 3], v_mag: f64) -> f64 {
        let extinction_mag = if self.switches.atmosphere {
            let altitude_rad = self.drawn_horizontal(icrs)[2].clamp(-1.0, 1.0).asin();
            astro::extinction_mag(altitude_rad.abs())
        } else {
            0.0
        };
        v_mag + extinction_mag
    }

    pub(crate) fn line_alpha(&self) -> f64 {
        if self.switches.constellations {
            atmosphere::line_alpha(self.limit_mag)
        } else {
            0.0
        }
    }

    pub(crate) fn deep_sky_alpha(&self) -> f64 {
        if self.switches.deep_sky {
            atmosphere::darkness(self.limit_mag)
        } else {
            0.0
        }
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
        let horizontal = rotate(self.horizontal_from_icrs, icrs);
        if self.switches.atmosphere {
            apparent_horizontal(horizontal)
        } else {
            horizontal
        }
    }

    pub(crate) fn horizontal_at(&self, camera: &Camera, px: [f64; 2]) -> Option<[f64; 3]> {
        let apparent = camera.unproject(px)?;
        Some(if self.switches.atmosphere {
            true_horizontal(apparent)
        } else {
            apparent
        })
    }

    pub(crate) fn screen_px(&self, camera: &Camera, icrs: [f64; 3]) -> Option<[f64; 2]> {
        let horizontal = self.drawn_horizontal(icrs);
        if self.switches.ground && horizontal[2] < 0.0 {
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

fn true_horizontal(apparent: [f64; 3]) -> [f64; 3] {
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
