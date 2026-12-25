pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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
mod grids;
mod labels;
mod maps;
mod pointing;
mod scene;
mod search;
mod select;
mod sky;

pub use almanac::{Curve, Events, Highlight, MoonNight, MoonPhase, Night, PlanetNight, Span};
use bodies::{BODY_COUNT, Bodies};
pub use cities::{Cities, City};
pub use clock::TimeState;
use constellations::Constellations;
use deep_sky::DeepSky;
pub use deep_sky::DeepSkyIdentity;
pub use details::{Details, Distance};
pub use fades::Layer;
pub use grids::GridMark;
pub use labels::{LabelStyle, LabelText};
pub use select::{Hit, Selected, Target, Visible};
pub use sky::{Command, Sky, TimeJump};
pub use skydata::{DeepSkyKind, Designation, Magnitude, PackError};

use render::{LineInstance, PointInstance};
use skydata::{DeepSkyPack, Pack, Source, StarFacts};

pub const DEFAULT_OBSERVER: astro::Observer = astro::Observer {
    latitude_rad: 51.4769_f64.to_radians(),
    longitude_east_rad: (-0.0005_f64).to_radians(),
};

const STAR_EPOCH_JD: f64 = 2_457_389.0;
const FULL_BRIGHTNESS_MAG: f64 = 6.0;
const RAD_PER_MAS: f64 = std::f64::consts::PI / 648_000_000.0;

#[derive(Debug)]
pub struct Core {
    star_points: Vec<PointInstance>,
    lines: Vec<LineInstance>,
    stars: Vec<astro::StarVectors>,
    v_mags: Vec<f32>,
    bodies: Bodies,
    designations: Vec<Designation>,
    names: Vec<(usize, Box<str>)>,
    nicknames: Vec<(usize, Box<str>)>,
    star_designations: Vec<(usize, Box<str>)>,
    star_facts: Vec<StarFacts>,
    spectral_types: Vec<Box<str>>,
    constellations: Constellations,
    shower_names: Vec<Box<str>>,
    showers: Vec<almanac::Shower>,
    sources: Vec<(Box<str>, Box<str>)>,
    maps: [Box<[u8]>; maps::COUNT],
    deep_sky: DeepSky,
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
    pub fn add_deep_sky(&mut self, pack: &[u8]) -> Result<(), PackError> {
        let pack = DeepSkyPack::open(pack)?;
        self.sources.extend(credits(pack.sources()));
        self.deep_sky = DeepSky::from_pack(&pack);
        Ok(())
    }

    pub fn star(&self, index: usize) -> Option<StarIdentity<'_>> {
        let designation = *self.designations.get(index)?;
        let name = self
            .names
            .binary_search_by_key(&index, |(star, _)| *star)
            .ok()
            .map(|found| &*self.names[found].1);
        Some(StarIdentity { designation, name })
    }

    pub(crate) fn target(&self, id: u32) -> Option<Target> {
        let index = usize::try_from(id).ok()?;
        let Some(star) = index.checked_sub(BODY_COUNT) else {
            return astro::Body::ALL.get(index).copied().map(Target::Body);
        };
        let Some(constellation) = star.checked_sub(self.star_count()) else {
            return Some(Target::Star(star));
        };
        match constellation.checked_sub(self.constellations.names.len()) {
            None => Some(Target::Constellation(constellation)),
            Some(index) => (index < self.deep_sky.objects.len()).then_some(Target::DeepSky(index)),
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
        self.stars.len()
    }

    pub(crate) fn star_direction(&self, index: usize, epoch: &StarEpoch) -> Option<[f64; 3]> {
        let star = self.stars.get(index)?;
        Some(astro::moved_direction(star, epoch.years, epoch.earth_beta))
    }

    pub(crate) fn star_v_mag(&self, index: usize) -> Option<f64> {
        self.v_mags.get(index).copied().map(f64::from)
    }
}

pub fn open_core(
    core_pack: &[u8],
    time_zone: &str,
) -> Result<(Core, Option<astro::Observer>), PackError> {
    let pack = Pack::open(core_pack)?;
    let bodies = bodies::from_pack(&pack)?;
    let pack_stars = pack.stars();
    let mut star_points = Vec::with_capacity(pack_stars.len());
    let mut stars = Vec::with_capacity(pack_stars.len());
    let mut v_mags = Vec::with_capacity(pack_stars.len());
    for star in pack_stars {
        let vectors = astro::CatalogueStar {
            ra_rad: star.ra_rad,
            dec_rad: star.dec_rad,
            pm_ra_cosdec_rad_per_year: star.pm_ra_cosdec_mas_per_yr * RAD_PER_MAS,
            pm_dec_rad_per_year: star.pm_dec_mas_per_yr * RAD_PER_MAS,
        }
        .vectors();
        let (size_dp, brightness) = appearance(star.v_mag);
        star_points.push(PointInstance {
            direction: vectors.position.map(to_f32),
            size_dp,
            color_linear: pack
                .star_colour(star.b_v_mag)
                .map(|channel| to_f32(channel * brightness)),
            motion_rad_per_year: vectors.motion_rad_per_year.map(to_f32),
            moves: true,
            v_mag: to_f32(star.v_mag),
        });
        stars.push(vectors);
        v_mags.push(to_f32(star.v_mag));
    }
    let lines = pack
        .lines()
        .iter()
        .filter_map(|line| {
            let [from, to] = line.stars;
            let (from, to) = (star_points.get(from)?, star_points.get(to)?);
            Some(LineInstance {
                from: from.direction,
                from_motion_rad_per_year: from.motion_rad_per_year,
                to: to.direction,
                to_motion_rad_per_year: to.motion_rad_per_year,
                constellation: u32::try_from(line.constellation).ok()?,
            })
        })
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
    let mut maps: [Box<[u8]>; maps::COUNT] = Default::default();
    for &(id, image) in pack.body_maps() {
        if let Some(map) = usize::try_from(id).ok().and_then(|id| maps.get_mut(id)) {
            *map = image.into();
        }
    }
    let observer = pack.time_zone(time_zone).map(|centre| astro::Observer {
        latitude_rad: centre.latitude_rad,
        longitude_east_rad: centre.longitude_east_rad,
    });
    Ok((
        Core {
            star_points,
            lines,
            stars,
            v_mags,
            bodies,
            designations: pack.designations().collect(),
            names: owned(pack.names()),
            nicknames: owned(pack.nicknames()),
            star_designations: owned(pack.star_designations()),
            star_facts: pack.star_facts().to_vec(),
            spectral_types: pack
                .spectral_types()
                .iter()
                .map(|&name| name.into())
                .collect(),
            constellations: Constellations::from_pack(&pack),
            shower_names,
            showers,
            sources: credits(pack.sources()).collect(),
            maps,
            deep_sky: DeepSky::default(),
        },
        observer,
    ))
}

pub(crate) fn owned(names: &[(usize, &str)]) -> Vec<(usize, Box<str>)> {
    names
        .iter()
        .map(|&(object, name)| (object, name.into()))
        .collect()
}

fn credits(sources: &[Source<'_>]) -> impl Iterator<Item = (Box<str>, Box<str>)> {
    sources
        .iter()
        .map(|source| (source.title.into(), source.credit.into()))
}

fn appearance(v_mag: f64) -> (f32, f64) {
    let flux = 10.0_f64.powf(-0.4 * (v_mag - FULL_BRIGHTNESS_MAG));
    (to_f32(flux.powf(0.25).clamp(1.0, 6.0)), flux.min(1.0))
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
    fn appearance_follows_magnitude() {
        let cases = [
            (6.0, 1.0, 1e-6, 1.0, 1e-9),
            (8.0, 1.0, 1e-6, 0.1585, 1e-4),
            (0.0, 3.981, 1e-3, 1.0, 1e-9),
            (-1.46, 5.57, 0.01, 1.0, 1e-9),
            (-5.0, 6.0, 1e-6, 1.0, 1e-9),
        ];
        for (v_mag, size_dp, size_tolerance, brightness, brightness_tolerance) in cases {
            let (actual_size_dp, actual_brightness) = appearance(v_mag);
            assert!(
                (actual_size_dp - size_dp).abs() <= size_tolerance
                    && (actual_brightness - brightness).abs() <= brightness_tolerance,
                "V {v_mag} gave ({actual_size_dp}, {actual_brightness})"
            );
        }
    }

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden.syzp");

    #[test]
    fn open_core_reads_stars_bodies_and_zone() {
        let Ok((core, Some(sydney))) = open_core(GOLDEN, "Australia/Sydney") else {
            panic!("Sydney did not read");
        };
        assert_eq!(core.star_points.len(), 4);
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
        assert_eq!(core.add_deep_sky(b"nope"), Err(PackError::NotAPack));
        assert_eq!(core.sources.len(), 1);
        assert_eq!(core.add_deep_sky(GOLDEN_DEEP_SKY), Ok(()));
        assert_eq!(
            core.sources.last(),
            Some(&("Test objects, CC0 1.0".into(), "Syzygy".into()))
        );
        assert_eq!(core.deep_sky.instances.len(), 5);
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
        let ends = |from: usize, to: usize, constellation| {
            let (from, to) = (core.star_points[from], core.star_points[to]);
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
        let points = core.star_points;
        assert_eq!(points.len(), 4);
        assert!((points[0].size_dp - 5.57).abs() <= 0.01, "{:?}", points[0]);
        for point in points {
            let [x, y, z] = point.direction.map(f64::from);
            assert!(
                ((x * x + y * y + z * z).sqrt() - 1.0).abs() <= 1e-6,
                "{point:?}"
            );
        }
    }
}
