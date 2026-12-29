use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use almanac::Candidate;
use memmap2::Mmap;
use render::{DeepSkyInstance, DeepSkyShape};
use skydata::{DeepSkyKind, DeepSkyObject, DeepSkyPack, Magnitude};

use crate::camera::Camera;
use crate::constellations::direction;
use crate::scene::Scene;
use crate::tiles::Area;
use crate::{StarEpoch, to_f32};

const LIMIT_MAG_AT_90_DEG: f64 = 6.0;
const GALAXY_LINEAR: [f64; 3] = [1.0, 0.88, 0.72];
const NEBULA_LINEAR: [f64; 3] = [0.72, 1.0, 0.90];
const SYMBOL_LINEAR: [f64; 3] = [0.22; 3];
const UNKNOWN_SIZE_RAD: f64 = 1e-6;
const UNKNOWN_SIZE_STRENGTH: f64 = 0.06;
const SMALLEST_RADIUS_DP: f64 = 7.0;
const EASY_V_MAG: f64 = 7.0;
const EASY_SURFACE_BRIGHTNESS: f64 = 14.0;

pub(crate) struct Seen {
    pub index: usize,
    pub icrs: [f64; 3],
    pub horizontal: [f64; 3],
    pub mag: f64,
}

#[derive(Debug, Default)]
pub(crate) struct DeepSky {
    pack: Option<DeepSkyPack<Mmap>>,
    pub directions: Vec<[f32; 3]>,
    pub candidates: Vec<Candidate>,
    pub candidate_objects: Vec<usize>,
    #[cfg(test)]
    pub edited: Vec<(DeepSkyObject, &'static str)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeepSkyIdentity<'a> {
    pub object: DeepSkyObject,
    pub name: Option<&'a str>,
    pub designations: Vec<&'a str>,
}

impl DeepSky {
    pub(crate) fn new(pack: DeepSkyPack<Mmap>) -> Self {
        let mut deep_sky = Self {
            directions: (0..pack.object_count())
                .filter_map(|index| Some(place(&pack.object(index)?)))
                .collect(),
            pack: Some(pack),
            ..Self::default()
        };
        let is_bright = |&index: &usize| {
            let object = deep_sky.object(index);
            object.is_some_and(|object| object.display_mag <= EASY_V_MAG)
        };
        (deep_sky.candidate_objects, deep_sky.candidates) = (0..deep_sky.object_count())
            .take_while(is_bright)
            .filter_map(|index| Some((index, candidate(&deep_sky.identity(index)?)?)))
            .unzip();
        deep_sky
    }

    pub(crate) fn bytes(&self) -> Option<&Mmap> {
        self.pack.as_ref().map(DeepSkyPack::bytes)
    }

    pub(crate) fn object_count(&self) -> usize {
        self.directions.len()
    }

    pub(crate) fn object(&self, index: usize) -> Option<DeepSkyObject> {
        #[cfg(test)]
        if let Some(&(object, _)) = self.edited.get(index) {
            return Some(object);
        }
        self.pack.as_ref()?.object(index)
    }

    pub(crate) fn instances(&self) -> Vec<DeepSkyInstance> {
        (0..self.object_count())
            .filter_map(|index| Some(instance(&self.object(index)?)))
            .collect()
    }

    pub(crate) fn drawn_count(&self, scene: &Scene, limit_mag: f64) -> usize {
        if scene.deep_sky_alpha() <= 0.0 {
            return 0;
        }
        let (mut drawn, mut end) = (0, self.object_count());
        while drawn < end {
            let middle = usize::midpoint(drawn, end);
            let object = self.object(middle);
            if object.is_some_and(|object| object.display_mag <= limit_mag) {
                drawn = middle + 1;
            } else {
                end = middle;
            }
        }
        drawn
    }

    pub(crate) fn visible(
        &self,
        scene: &Scene,
        limit_mag: f64,
        among: impl Iterator<Item = usize>,
        near: impl Fn([f64; 3]) -> bool,
    ) -> impl Iterator<Item = Seen> {
        let drawn = self.drawn_count(scene, limit_mag);
        among
            .take_while(move |&index| index < drawn)
            .filter_map(move |index| {
                self.vectors(index).filter(|star| near(star.position))?;
                let icrs = self.direction(index, &scene.epoch)?;
                Some(Seen {
                    index,
                    icrs,
                    horizontal: scene.drawn_horizontal(icrs),
                    mag: self.object(index)?.display_mag,
                })
            })
            .filter(move |seen| {
                scene.is_brighter_at(seen.horizontal, seen.mag, limit_mag.next_up())
            })
    }

    pub(crate) fn within(&self, area: Area) -> impl Iterator<Item = usize> {
        let holds = area.holds();
        let directions = self.directions.iter().enumerate();
        directions
            .filter(move |(_, direction)| holds(direction.map(f64::from)))
            .map(|(index, _)| index)
    }

    pub(crate) fn identity(&self, index: usize) -> Option<DeepSkyIdentity<'_>> {
        let pack = self.pack.as_ref()?;
        Some(DeepSkyIdentity {
            object: self.object(index)?,
            name: pack.names().of(index).next(),
            designations: pack.designations().of(index).collect(),
        })
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = (usize, &str)> {
        let packs = self.pack.iter();
        packs.flat_map(|pack| pack.names().iter().chain(pack.designations().iter()))
    }

    pub(crate) fn title(&self, index: usize) -> Option<&str> {
        #[cfg(test)]
        if let Some(&(_, title)) = self.edited.get(index) {
            return Some(title);
        }
        let pack = self.pack.as_ref()?;
        let mut texts = pack.names().of(index).chain(pack.designations().of(index));
        texts.next()
    }

    pub(crate) fn vectors(&self, index: usize) -> Option<astro::StarVectors> {
        Some(astro::StarVectors {
            position: self.directions.get(index)?.map(f64::from),
            motion_rad_per_year: [0.0; 3],
        })
    }

    pub(crate) fn direction(&self, index: usize, epoch: &StarEpoch) -> Option<[f64; 3]> {
        let star = self.vectors(index)?;
        Some(astro::moved_direction(&star, epoch.years, epoch.earth_beta))
    }
}

fn candidate(identity: &DeepSkyIdentity<'_>) -> Option<Candidate> {
    let DeepSkyIdentity {
        object,
        name,
        designations,
    } = identity;
    let Some(Magnitude::Visual(v_mag)) = object.magnitude else {
        return None;
    };
    let known = name.is_some() || designations.iter().any(|text| text.starts_with("M "));
    let major_rad = object.major_rad?;
    let glows = !matches!(
        object.kind,
        DeepSkyKind::OpenCluster | DeepSkyKind::StarGroup | DeepSkyKind::GlobularCluster
    );
    let brightness = surface_brightness(v_mag, major_rad, object.minor_rad.unwrap_or(major_rad));
    (known
        && v_mag <= EASY_V_MAG
        && object.kind != DeepSkyKind::DarkNebula
        && !(glows && brightness > EASY_SURFACE_BRIGHTNESS))
        .then_some(Candidate {
            direction: direction(object.ra_rad, object.dec_rad),
            v_mag,
            glows,
        })
}

fn place(object: &DeepSkyObject) -> [f32; 3] {
    direction(object.ra_rad, object.dec_rad).map(to_f32)
}

pub(crate) fn vectors(object: &DeepSkyObject) -> astro::StarVectors {
    astro::StarVectors {
        position: direction(object.ra_rad, object.dec_rad),
        motion_rad_per_year: [0.0; 3],
    }
}

pub(crate) fn radius_px(scene: &Scene, camera: &Camera, object: &DeepSkyObject) -> f64 {
    let true_px = object.major_rad.and_then(|major_rad| {
        let icrs = vectors(object).position;
        let centre_px = camera.project(scene.drawn_horizontal(icrs))?;
        Some(major_rad / 2.0 * camera.px_per_rad_at(centre_px)?)
    });
    true_px
        .unwrap_or(0.0)
        .max(SMALLEST_RADIUS_DP * camera.pixels_per_dp)
}

pub(crate) fn limit_mag(fov_rad: f64) -> f64 {
    LIMIT_MAG_AT_90_DEG + 5.0 * (FRAC_PI_2 / fov_rad).log10()
}

pub(crate) fn fov_showing_rad(v_mag: f64) -> f64 {
    FRAC_PI_2 / 10.0_f64.powf((v_mag + 1.0 - LIMIT_MAG_AT_90_DEG) / 5.0)
}

fn surface_brightness(display_mag: f64, major_rad: f64, minor_rad: f64) -> f64 {
    let area_arcmin2 = FRAC_PI_4 * major_rad.to_degrees() * minor_rad.to_degrees() * 3_600.0;
    display_mag + 2.5 * area_arcmin2.log10()
}

fn strength(surface_brightness: f64) -> f64 {
    (0.10 * 10.0_f64.powf(-0.2 * (surface_brightness - 13.0))).clamp(0.04, 0.35)
}

pub(crate) fn instance(object: &DeepSkyObject) -> DeepSkyInstance {
    let major_rad = object.major_rad.unwrap_or(UNKNOWN_SIZE_RAD);
    let minor_rad = object.minor_rad.unwrap_or(major_rad);
    let glow = object.major_rad.map_or(UNKNOWN_SIZE_STRENGTH, |_| {
        strength(surface_brightness(object.display_mag, major_rad, minor_rad))
    });
    let (shape, color_linear) = match object.kind {
        DeepSkyKind::OpenCluster | DeepSkyKind::StarGroup => {
            (DeepSkyShape::OpenCluster, SYMBOL_LINEAR)
        }
        DeepSkyKind::GlobularCluster => (DeepSkyShape::GlobularCluster, SYMBOL_LINEAR),
        DeepSkyKind::Galaxy | DeepSkyKind::GalaxyGroup => (
            DeepSkyShape::Glow,
            GALAXY_LINEAR.map(|channel| channel * glow),
        ),
        DeepSkyKind::DarkNebula => (DeepSkyShape::Glow, [0.0; 3]),
        DeepSkyKind::ClusterWithNebula
        | DeepSkyKind::Nebula
        | DeepSkyKind::PlanetaryNebula
        | DeepSkyKind::SupernovaRemnant => (
            DeepSkyShape::Glow,
            NEBULA_LINEAR.map(|channel| channel * glow),
        ),
    };
    let north = direction(object.ra_rad, object.dec_rad + FRAC_PI_2);
    let east = direction(object.ra_rad + FRAC_PI_2, 0.0);
    let axis = |angle_rad: f64, half_rad: f64| {
        let (sin, cos) = angle_rad.sin_cos();
        [0, 1, 2].map(|i| to_f32((north[i] * cos + east[i] * sin) * half_rad))
    };
    let angle_rad = object.position_angle_rad.unwrap_or(0.0);
    DeepSkyInstance {
        direction: place(object),
        major: axis(angle_rad, major_rad / 2.0),
        minor: axis(angle_rad + FRAC_PI_2, minor_rad / 2.0),
        color_linear: color_linear.map(to_f32),
        display_mag: to_f32(object.display_mag),
        shape,
    }
}

#[cfg(test)]
mod tests {
    use skydata::{DeepSkyKind, DeepSkyObject};

    use super::*;

    fn assert_near(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} is not within {tolerance} of {expected}"
        );
    }

    fn arcmin(size: f64) -> f64 {
        (size / 60.0).to_radians()
    }

    fn galaxy(ra_deg: f64, dec_deg: f64, angle_deg: Option<f64>) -> DeepSkyObject {
        DeepSkyObject {
            ra_rad: ra_deg.to_radians(),
            dec_rad: dec_deg.to_radians(),
            kind: DeepSkyKind::Galaxy,
            major_rad: Some(0.2),
            minor_rad: Some(0.1),
            position_angle_rad: angle_deg.map(f64::to_radians),
            magnitude: None,
            display_mag: 5.0,
        }
    }

    #[test]
    fn limits_match_hand_values() {
        for (fov_deg, expected) in [(90.0, 6.0), (9.0, 11.0), (180.0, 4.495)] {
            assert_near(limit_mag(f64::to_radians(fov_deg)), expected, 1e-3);
        }
    }

    #[test]
    fn surface_brightness_matches_hand_values() {
        for (mag, major, minor, expected, expected_strength) in [
            (3.44, 177.83, 69.66, 13.41, 0.083),
            (8.8, 1.27, 1.27, 9.06, 0.35),
            (6.0, 600.0, 600.0, 19.63, 0.04),
        ] {
            let actual = surface_brightness(mag, arcmin(major), arcmin(minor));
            assert_near(actual, expected, 0.01);
            assert_near(strength(actual), expected_strength, 1e-3);
        }
    }

    #[test]
    fn axes_follow_the_position_angle() {
        let half = [0.0, 0.0, 0.1];
        let east = [0.0, 0.1, 0.0];
        for (angle_deg, expected) in [(Some(0.0), half), (Some(90.0), east), (None, half)] {
            let major = instance(&galaxy(0.0, 0.0, angle_deg)).major;
            for (actual, expected) in major.into_iter().zip(expected) {
                assert_near(f64::from(actual), expected, 1e-6);
            }
        }
        let [_, _, down] = instance(&galaxy(0.0, 0.0, Some(90.0))).minor;
        assert_near(f64::from(down).abs(), 0.05, 1e-6);
        let pole = instance(&galaxy(30.0, 90.0, Some(20.0)));
        let length = pole
            .major
            .map(f64::from)
            .iter()
            .map(|axis| axis * axis)
            .sum::<f64>();
        assert_near(length.sqrt(), 0.1, 1e-6);
    }

    #[test]
    fn missing_shapes_have_defaults() {
        let round = instance(&DeepSkyObject {
            minor_rad: None,
            ..galaxy(0.0, 0.0, None)
        });
        assert_near(f64::from(round.minor[1]).abs(), 0.1, 1e-6);
        let unsized_galaxy = DeepSkyObject {
            major_rad: None,
            minor_rad: None,
            ..galaxy(0.0, 0.0, None)
        };
        let speck = instance(&unsized_galaxy);
        assert!(speck.major[2] > 0.0 && speck.major[2] < 1e-5);
        assert_near(f64::from(speck.color_linear[0]), 0.06, 1e-6);
        let dark = instance(&DeepSkyObject {
            kind: DeepSkyKind::DarkNebula,
            ..unsized_galaxy
        });
        assert!(dark.color_linear.iter().all(|channel| *channel <= 0.0));
    }

    #[test]
    fn clusters_are_symbols_and_the_rest_glow() {
        for (kind, shape) in [
            (DeepSkyKind::OpenCluster, DeepSkyShape::OpenCluster),
            (DeepSkyKind::StarGroup, DeepSkyShape::OpenCluster),
            (DeepSkyKind::GlobularCluster, DeepSkyShape::GlobularCluster),
            (DeepSkyKind::ClusterWithNebula, DeepSkyShape::Glow),
            (DeepSkyKind::Galaxy, DeepSkyShape::Glow),
            (DeepSkyKind::PlanetaryNebula, DeepSkyShape::Glow),
        ] {
            let object = DeepSkyObject {
                kind,
                ..galaxy(0.0, 0.0, None)
            };
            assert_eq!(instance(&object).shape, shape, "{kind:?}");
        }
    }

    #[test]
    fn candidates_are_easy_objects() {
        let pack = crate::tests::mapped(crate::tests::GOLDEN_DEEP_SKY);
        let deep_sky = DeepSky::new(DeepSkyPack::open(pack).unwrap());
        assert_eq!(deep_sky.candidate_objects, [0, 1]);
        let easy = |mag, major, kind, name: Option<&str>, text: &str| {
            let object = DeepSkyObject {
                kind,
                major_rad: major,
                minor_rad: None,
                magnitude: mag,
                ..galaxy(0.0, 0.0, None)
            };
            let identity = DeepSkyIdentity {
                object,
                name,
                designations: vec![text],
            };
            candidate(&identity).map(|candidate| candidate.glows)
        };
        let seven = Some(Magnitude::Visual(7.0));
        let (small, wide) = (Some(arcmin(20.0)), Some(arcmin(40.0)));
        let (cluster, glow) = (DeepSkyKind::OpenCluster, DeepSkyKind::Galaxy);
        for (found, expected) in [
            (easy(seven, small, cluster, None, "M 1"), Some(false)),
            (easy(seven, small, glow, None, "M 1"), Some(true)),
            (easy(seven, small, glow, Some("Swirl"), "NGC 1"), Some(true)),
            (easy(seven, wide, cluster, None, "M 1"), Some(false)),
            (easy(seven, wide, glow, None, "M 1"), None),
            (easy(seven, small, glow, None, "NGC 1"), None),
            (easy(seven, None, cluster, None, "M 1"), None),
            (
                easy(Some(Magnitude::Visual(7.1)), small, cluster, None, "M 1"),
                None,
            ),
            (
                easy(Some(Magnitude::Blue(6.0)), small, cluster, None, "M 1"),
                None,
            ),
            (easy(None, small, cluster, None, "M 1"), None),
            (
                easy(seven, small, DeepSkyKind::DarkNebula, None, "M 1"),
                None,
            ),
        ] {
            assert_eq!(found, expected);
        }
    }
}
