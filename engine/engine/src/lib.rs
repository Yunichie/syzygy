pub const VERSION: &str = env!("CARGO_PKG_VERSION");

mod asteroids;
mod atmosphere;
mod bodies;
mod camera;
mod cities;
mod clock;
mod constellations;
mod deep_sky;
mod details;
mod discs;
mod fades;
mod faint;
mod galaxies;
mod grids;
mod labels;
mod maps;
mod passes;
mod pointing;
mod satellites;
mod scene;
mod search;
mod select;
mod sky;
mod tiles;

pub use almanac::{Curve, Events, Highlight, MoonNight, MoonPhase, Night, Pass, PlanetNight, Span};
pub use asteroids::AsteroidPack;
use asteroids::Asteroids;
use bodies::{BODY_COUNT, Bodies};
use camera::Camera;
pub use cities::{Cities, City};
pub use clock::TimeState;
use constellations::Constellations;
use deep_sky::DeepSky;
pub use deep_sky::DeepSkyIdentity;
pub use details::{Details, Distance, SatelliteFacts};
pub use fades::Layer;
pub use faint::FaintPack;
pub use galaxies::GalaxyPack;
pub use grids::GridMark;
pub use labels::{LabelStyle, LabelText};
pub use passes::{PassFinder, PassNews};
pub use satellites::SatellitePack;
use satellites::Satellites;
use scene::Scene;
pub use select::{Hit, Selected, Target, Visible};
pub use sky::{Command, Sky, TimeJump};
pub use skydata::{
    DeepSkyKind, DeepSkyObject, Designation, Magnitude, PackError, Satellite, SatelliteKind,
};

use std::sync::Arc;

use memmap2::Mmap;
use render::{LineInstance, PointInstance};
use skydata::{DeepSkyPack, FaintStar, Pack, Source, Star, StarColours, StarFacts};

pub const DEFAULT_OBSERVER: astro::Observer = astro::Observer {
    latitude_rad: 51.4769_f64.to_radians(),
    longitude_east_rad: (-0.0005_f64).to_radians(),
};

const FIRST_FAINT_STAR: usize = 1 << 24;
const FIRST_ASTEROID: usize = 1 << 25;
const FIRST_GALAXY: usize = 1 << 26;
const FIRST_SATELLITE: usize = 1 << 27;
const STAR_EPOCH_JD: f64 = 2_457_389.0;
const RAD_PER_MAS: f64 = std::f64::consts::PI / 648_000_000.0;

#[derive(Debug)]
pub struct Core {
    pack: Arc<Pack<Mmap>>,
    lines: Vec<LineInstance>,
    named_stars: Vec<NamedStar>,
    bodies: Bodies,
    constellations: Constellations,
    shower_names: Vec<Box<str>>,
    showers: Vec<almanac::Shower>,
    sources: Vec<(Box<str>, Box<str>)>,
    deep_sky: DeepSky,
    faint: Option<Arc<FaintPack>>,
    asteroids: Option<Asteroids>,
    galaxies: Option<Arc<GalaxyPack>>,
    satellites: Option<Satellites>,
    #[cfg(test)]
    edited_stars: std::collections::BTreeMap<usize, Star>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NamedStar {
    pub index: usize,
    pub v_mag: f32,
    pub direction: [f64; 3],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StarEpoch {
    pub years: f64,
    pub earth_beta: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarIdentity<'a> {
    pub designation: Designation,
    pub name: Option<&'a str>,
}

impl Core {
    pub fn add_deep_sky(&mut self, pack: Mmap) -> Result<(), PackError> {
        let pack = DeepSkyPack::open(pack)?;
        self.sources.extend(credits(&pack.sources()));
        self.deep_sky = DeepSky::new(pack);
        Ok(())
    }

    pub fn pack_maps(&self) -> impl Iterator<Item = &Mmap> {
        let asteroids = self
            .asteroids
            .iter()
            .map(|asteroids| asteroids.pack().bytes());
        let satellites = self.satellites.iter();
        let satellites = satellites.map(|satellites| satellites.pack().bytes());
        [self.pack.bytes()]
            .into_iter()
            .chain(self.deep_sky.bytes())
            .chain(asteroids)
            .chain(self.faint.iter().map(|pack| pack.bytes()))
            .chain(self.galaxies.iter().map(|pack| pack.bytes()))
            .chain(satellites)
    }

    pub fn star(&self, index: usize) -> Option<StarIdentity<'_>> {
        Some(StarIdentity {
            designation: self.pack.designation(index)?,
            name: self.pack.names().of(index).next(),
        })
    }

    pub fn asteroid(&self, index: usize) -> Option<(u32, Option<&str>)> {
        let pack = self.asteroids.as_ref()?.pack();
        Some((pack.asteroid(index)?.number, pack.name(index)))
    }

    pub fn faint_designation(&self, index: usize) -> Option<Designation> {
        self.faint.as_ref()?.designation(index)
    }

    pub fn galaxy(&self, index: usize) -> Option<DeepSkyObject> {
        self.galaxies.as_ref()?.galaxy(index)
    }

    pub fn galaxy_name(&self, index: usize) -> Option<String> {
        self.galaxies.as_ref()?.name(index)
    }

    pub fn satellite(&self, index: usize) -> Option<(Satellite, &str)> {
        let pack = self.satellites.as_ref()?.pack();
        Some((pack.satellite(index)?, pack.name(index)?))
    }

    pub(crate) fn faint_star(&self, index: usize) -> Option<FaintStar> {
        self.faint.as_ref()?.star(index)
    }

    pub(crate) fn find_star(&self, wanted: Designation) -> Option<Target> {
        match self.pack.find_star(wanted) {
            Some(index) => Some(Target::Star(index)),
            None => self.faint.as_ref()?.find(wanted).map(Target::FaintStar),
        }
    }

    pub(crate) fn target(&self, id: u32) -> Option<Target> {
        let index = usize::try_from(id).ok()?;
        if let Some(number) = index.checked_sub(FIRST_SATELLITE) {
            let pack = self.satellites.as_ref()?.pack();
            return pack.find(number.try_into().ok()?).map(Target::Satellite);
        }
        if let Some(galaxy) = index.checked_sub(FIRST_GALAXY) {
            let count = self.galaxies.as_ref()?.galaxy_count();
            return (galaxy < count).then_some(Target::Galaxy(galaxy));
        }
        if let Some(asteroid) = index.checked_sub(FIRST_ASTEROID) {
            let count = self.asteroids.as_ref()?.pack().asteroid_count();
            return (asteroid < count).then_some(Target::Asteroid(asteroid));
        }
        if let Some(star) = index.checked_sub(FIRST_FAINT_STAR) {
            let count = self.faint.as_ref()?.star_count();
            return (star < count).then_some(Target::FaintStar(star));
        }
        let Some(star) = index.checked_sub(BODY_COUNT) else {
            return astro::Body::ALL.get(index).copied().map(Target::Body);
        };
        let Some(constellation) = star.checked_sub(self.star_count()) else {
            return Some(Target::Star(star));
        };
        match constellation.checked_sub(self.constellations.names.len()) {
            None => Some(Target::Constellation(constellation)),
            Some(index) => (index < self.deep_sky.object_count()).then_some(Target::DeepSky(index)),
        }
    }

    pub(crate) fn id(&self, target: Target) -> Option<u32> {
        let index = match target {
            Target::Body(body) => astro::Body::ALL.iter().position(|&each| each == body)?,
            Target::Star(index) => BODY_COUNT + index,
            Target::Constellation(index) => BODY_COUNT + self.star_count() + index,
            Target::DeepSky(index) => {
                BODY_COUNT + self.star_count() + self.constellations.names.len() + index
            }
            Target::FaintStar(index) => FIRST_FAINT_STAR + index,
            Target::Asteroid(index) => FIRST_ASTEROID + index,
            Target::Galaxy(index) => FIRST_GALAXY + index,
            Target::Satellite(index) => return satellite_id(self.satellite(index)?.0.number),
        };
        u32::try_from(index).ok()
    }

    pub fn constellation_name(&self, index: usize) -> Option<&str> {
        self.constellations.name(index)
    }

    pub fn candidate_object(&self, index: usize) -> Option<usize> {
        self.deep_sky.candidate_objects.get(index).copied()
    }

    pub fn deep_sky(&self, index: usize) -> Option<DeepSkyIdentity<'_>> {
        self.deep_sky.identity(index)
    }

    pub fn shower(&self, index: usize) -> Option<(&str, usize)> {
        let name = self.shower_names.get(index)?;
        let radiant = self.showers.get(index)?.direction;
        Some((name, self.constellations.at(radiant)?))
    }

    pub fn star_count(&self) -> usize {
        self.pack.star_count()
    }

    pub(crate) fn catalogue_star(&self, index: usize) -> Option<Star> {
        #[cfg(test)]
        if let Some(&star) = self.edited_stars.get(&index) {
            return Some(star);
        }
        self.pack.star(index)
    }

    pub(crate) fn stars_around(
        &self,
        centre: [f64; 3],
        reach_rad: f64,
        limit_mag: f64,
    ) -> impl Iterator<Item = (usize, Star)> {
        let stars = self.pack.stars_around(centre, reach_rad, limit_mag);
        #[cfg(test)]
        let stars = stars
            .filter(|(index, _)| !self.edited_stars.contains_key(index))
            .chain(
                self.edited_stars
                    .iter()
                    .map(|(&index, &star)| (index, star)),
            );
        stars
    }

    pub(crate) fn star_vectors(&self, index: usize) -> Option<astro::StarVectors> {
        Some(vectors(&self.catalogue_star(index)?))
    }

    pub(crate) fn star_direction(&self, index: usize, epoch: &StarEpoch) -> Option<[f64; 3]> {
        let star = self.star_vectors(index)?;
        Some(astro::moved_direction(&star, epoch.years, epoch.earth_beta))
    }

    pub(crate) fn star_v_mag(&self, index: usize) -> Option<f64> {
        Some(shown_v_mag(&self.catalogue_star(index)?).into())
    }

    pub(crate) fn star_facts(&self, index: usize) -> Option<StarFacts> {
        self.pack.star_facts(index)
    }

    pub(crate) fn star_colours(&self) -> &StarColours {
        self.pack.star_colours()
    }

    pub(crate) fn star_points(&self) -> Vec<PointInstance> {
        star_points(&self.pack)
    }

    pub(crate) fn map_image(&self, id: usize) -> Option<&[u8]> {
        let mut images = self.pack.body_maps();
        images
            .find(|&(of, _)| usize::try_from(of) == Ok(id))
            .map(|(_, image)| image)
    }
}

fn star_points(pack: &Pack<Mmap>) -> Vec<PointInstance> {
    let colours = pack.star_colours();
    (0..pack.star_count())
        .filter_map(|index| pack.star(index))
        .map(|star| star_point(&star, &vectors(&star), colours))
        .collect()
}

pub fn satellite_id(number: u32) -> Option<u32> {
    u32::try_from(FIRST_SATELLITE + usize::try_from(number).ok()?).ok()
}

pub fn open_core(
    core_pack: Mmap,
    time_zone: &str,
) -> Result<(Core, Option<astro::Observer>), PackError> {
    let pack = Arc::new(Pack::open(core_pack)?);
    let bodies = bodies::from_pack(&pack)?;
    let line_end = |index| {
        let star = pack.star(index)?;
        Some(star_point(&star, &vectors(&star), pack.star_colours()))
    };
    let lines = pack
        .lines()
        .iter()
        .filter_map(|line| {
            let [from, to] = line.stars;
            let (from, to) = (line_end(from)?, line_end(to)?);
            Some(LineInstance {
                from: from.direction,
                from_motion_rad_per_year: from.motion_rad_per_year,
                to: to.direction,
                to_motion_rad_per_year: to.motion_rad_per_year,
                constellation: u32::try_from(line.constellation).ok()?,
            })
        })
        .collect();
    let named_stars = pack
        .names()
        .iter()
        .filter_map(|(index, _)| Some(named_star(index, &pack.star(index)?)))
        .collect();
    let (shower_names, showers) = pack
        .meteor_showers()
        .iter()
        .map(|shower| {
            let values = almanac::Shower {
                direction: constellations::direction(shower.radiant_ra_rad, shower.radiant_dec_rad),
                peak_longitude_rad: shower.peak_solar_longitude_rad,
                zenithal_hourly_rate: f64::from(shower.zenithal_hourly_rate),
            };
            (shower.name.into(), values)
        })
        .unzip();
    let observer = pack.time_zone(time_zone).map(|centre| astro::Observer {
        latitude_rad: centre.latitude_rad,
        longitude_east_rad: centre.longitude_east_rad,
    });
    Ok((
        Core {
            lines,
            named_stars,
            bodies,
            constellations: Constellations::from_pack(&pack),
            shower_names,
            showers,
            sources: credits(&pack.sources()).collect(),
            deep_sky: DeepSky::default(),
            faint: None,
            asteroids: None,
            galaxies: None,
            satellites: None,
            #[cfg(test)]
            edited_stars: std::collections::BTreeMap::new(),
            pack,
        },
        observer,
    ))
}

pub(crate) fn named_star(index: usize, star: &Star) -> NamedStar {
    NamedStar {
        index,
        v_mag: shown_v_mag(star),
        direction: vectors(star).position,
    }
}

pub(crate) fn shown_v_mag(star: &Star) -> f32 {
    to_f32(star.v_mag)
}

fn credits(sources: &[Source<'_>]) -> impl Iterator<Item = (Box<str>, Box<str>)> {
    sources
        .iter()
        .map(|source| (source.title.into(), source.credit.into()))
}

fn vectors(star: &Star) -> astro::StarVectors {
    astro::CatalogueStar {
        ra_rad: star.ra_rad,
        dec_rad: star.dec_rad,
        pm_ra_cosdec_rad_per_year: star.pm_ra_cosdec_mas_per_yr * RAD_PER_MAS,
        pm_dec_rad_per_year: star.pm_dec_mas_per_yr * RAD_PER_MAS,
    }
    .vectors()
}

fn star_point(star: &Star, vectors: &astro::StarVectors, colours: &StarColours) -> PointInstance {
    PointInstance {
        direction: vectors.position.map(to_f32),
        color_linear: colours.linear(star.b_v_mag).map(to_f32),
        motion_rad_per_year: vectors.motion_rad_per_year.map(to_f32),
        moves: true,
        v_mag: shown_v_mag(star),
    }
}

const SMALLEST_DOT_DP: f64 = 1.0;

fn dot_radius_px(scene: &Scene, camera: &Camera, v_mag: f64) -> f64 {
    let brighter_mag = scene.full_brightness_mag(camera.fov_rad) - v_mag;
    let size_dp = 10.0_f64.powf(0.1 * brighter_mag);
    size_dp.clamp(SMALLEST_DOT_DP, 6.0) / 2.0 * camera.pixels_per_dp
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the renderer takes f32 unit vectors, angles, sizes and colours"
)]
pub(crate) fn to_f32(value: f64) -> f32 {
    value as f32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "whole arcminutes within a few turns"
)]
pub(crate) fn to_i32(value: f64) -> i32 {
    value as i32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn dots_follow_magnitude_and_zoom() {
        let mut layers = fades::Fades::new();
        layers.set(Layer::FaintStars, true, false);
        let core = sky::tests::golden_core();
        let utc = sky::tests::utc(1_796_760_000_000);
        let scene = Scene::new(&core.bodies, utc, DEFAULT_OBSERVER, layers);
        let mut camera = Camera::new(1080, 2400, 2.0);
        for (fov_deg, v_mag, size_dp) in [
            (90.0, 6.0, 1.0),
            (90.0, 8.0, 1.0),
            (90.0, 0.0, 3.981),
            (90.0, -1.46, 5.57),
            (90.0, -5.0, 6.0),
            (4.5, 8.0, 1.698),
            (4.5, 0.0, 6.0),
        ] {
            camera.fov_rad = f64::to_radians(fov_deg);
            let actual_dp = dot_radius_px(&scene, &camera, v_mag);
            assert!(
                (actual_dp - size_dp).abs() <= 0.01,
                "{fov_deg} V {v_mag}: {actual_dp}"
            );
        }
    }

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden.syzp");

    pub(crate) fn mapped(bytes: &[u8]) -> Mmap {
        let Ok(mut map) = memmap2::MmapMut::map_anon(bytes.len()) else {
            panic!("no memory to map");
        };
        map.copy_from_slice(bytes);
        let Ok(map) = map.make_read_only() else {
            panic!("the map stayed writable");
        };
        map
    }

    fn open_core(
        pack: &[u8],
        time_zone: &str,
    ) -> Result<(Core, Option<astro::Observer>), PackError> {
        super::open_core(mapped(pack), time_zone)
    }

    #[test]
    fn open_core_reads_stars_bodies_and_zone() {
        let Ok((core, Some(sydney))) = open_core(GOLDEN, "Australia/Sydney") else {
            panic!("Sydney did not read");
        };
        assert_eq!(core.star_points().len(), 4);
        let radians_per_arcsec = std::f64::consts::PI / 648_000.0;
        assert!(
            (sydney.latitude_rad - -121_920.0 * radians_per_arcsec).abs() <= 1e-12
                && (sydney.longitude_east_rad - 544_380.0 * radians_per_arcsec).abs() <= 1e-12,
            "{sydney:?}"
        );
        assert!(matches!(open_core(GOLDEN, "Etc/UTC"), Ok((_, None))));
        assert!(matches!(
            open_core(b"nope", "Etc/UTC"),
            Err(PackError::NotAPack)
        ));
    }

    pub(crate) const GOLDEN_DEEP_SKY: &[u8] =
        include_bytes!("../../skydata/tests/data/golden-deep-sky.syzp");

    #[test]
    fn deep_sky_adds_its_credit() {
        let Ok((mut core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        assert_eq!(core.add_deep_sky(mapped(b"nope")), Err(PackError::NotAPack));
        assert_eq!(core.sources.len(), 1);
        assert_eq!(core.add_deep_sky(mapped(GOLDEN_DEEP_SKY)), Ok(()));
        assert_eq!(
            core.sources.last(),
            Some(&("Test objects, CC0 1.0".into(), "Syzygy".into()))
        );
        assert_eq!(core.deep_sky.instances().len(), 5);
    }

    #[test]
    fn core_knows_star_identities() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        assert_eq!(
            core.star(0),
            Some(StarIdentity {
                designation: Designation::Hipparcos(32349),
                name: Some("Sirius"),
            })
        );
        assert_eq!(
            core.star(1),
            Some(StarIdentity {
                designation: Designation::Hipparcos(87937),
                name: Some("Barnard’s Star"),
            })
        );
        assert_eq!(
            core.star(3),
            Some(StarIdentity {
                designation: Designation::GaiaDr3(3),
                name: None,
            })
        );
        assert_eq!(core.star(4), None);
    }

    #[test]
    fn showers_read_the_golden_pack() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        assert_eq!(
            [0, 1, 2].map(|index| core.shower(index)),
            [
                Some(("Lyrids", 0)),
                Some(("Southern Delta Aquariids", 1)),
                None,
            ]
        );
        let expected = [
            ([0.0, -0.75_f64.sqrt(), 0.5], 45.0_f64, 21.0),
            ([0.5, -0.5, -0.5_f64.sqrt()], 120.0, 30.0),
        ];
        assert_eq!(core.showers.len(), expected.len());
        for (shower, ([x, y, z], peak_deg, hourly_rate)) in core.showers.iter().zip(expected) {
            let errors = [
                shower.direction[0] - x,
                shower.direction[1] - y,
                shower.direction[2] - z,
                shower.peak_longitude_rad - peak_deg.to_radians(),
                shower.zenithal_hourly_rate - hourly_rate,
            ];
            assert!(errors.iter().all(|error| error.abs() <= 1e-9), "{shower:?}");
        }
    }

    #[test]
    fn a_shower_points_at_the_constellation_around_its_radiant() {
        let Ok((mut core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        (_, core.constellations) = constellations::tests::real();
        for (ra_deg, dec_deg, expected) in [
            (113.5, 32.3, "Gemini"),
            (95.9, 15.7, "Orion"),
            (219.9, 75.4, "Ursa Minor"),
            (230.2, 49.5, "Boötes"),
            (48.2, 58.1, "Cassiopeia"),
            (272.0, 33.4, "Hercules"),
        ] {
            core.showers[0].direction = constellations::tests::direction_at_deg(ra_deg, dec_deg);
            let found = core
                .shower(0)
                .and_then(|(_, constellation)| core.constellation_name(constellation));
            assert_eq!(found, Some(expected));
        }
    }

    #[test]
    fn core_builds_a_line_per_pair() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        let points = core.star_points();
        let ends = |from: usize, to: usize, constellation| {
            let (from, to) = (points[from], points[to]);
            LineInstance {
                from: from.direction,
                from_motion_rad_per_year: from.motion_rad_per_year,
                to: to.direction,
                to_motion_rad_per_year: to.motion_rad_per_year,
                constellation,
            }
        };
        assert_eq!(core.lines, [ends(0, 1, 1), ends(1, 2, 0)]);
    }

    #[test]
    fn star_points_read_the_golden_pack() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        assert_eq!(core.star_count(), 4);
        assert!(
            core.star_v_mag(0)
                .is_some_and(|v_mag| (v_mag + 1.46).abs() <= 1e-3)
        );
        assert_eq!(core.star_v_mag(4), None);
        let points = core.star_points();
        assert_eq!(points.len(), 4);
        assert!((points[0].v_mag + 1.46).abs() <= 1e-3, "{:?}", points[0]);
        for point in points {
            let [x, y, z] = point.direction.map(f64::from);
            assert!(
                ((x * x + y * y + z * z).sqrt() - 1.0).abs() <= 1e-6,
                "{point:?}"
            );
        }
    }
}
