pub const VERSION: &str = env!("CARGO_PKG_VERSION");

mod bodies;
mod sky;

use bodies::{BODY_COUNT, Bodies};
pub use sky::{Command, Sky};
pub use skydata::{Designation, PackError};

use render::PointInstance;
use skydata::Pack;

pub const DEFAULT_OBSERVER: astro::Observer = astro::Observer {
    latitude_rad: 51.4769_f64.to_radians(),
    longitude_east_rad: (-0.0005_f64).to_radians(),
};

const STAR_EPOCH_JD: f64 = 2_457_389.0;
const RAD_PER_MAS: f64 = std::f64::consts::PI / 648_000_000.0;

#[derive(Debug)]
pub struct Core {
    star_points: Vec<PointInstance>,
    directions: Vec<[f64; 3]>,
    #[cfg_attr(not(test), expect(dead_code, reason = "star selection reads it"))]
    v_mags: Vec<f32>,
    bodies: Bodies,
    designations: Vec<Designation>,
    names: Vec<(usize, Box<str>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarIdentity<'a> {
    pub designation: Designation,
    pub name: Option<&'a str>,
}

impl Core {
    pub fn star(&self, index: usize) -> Option<StarIdentity<'_>> {
        let designation = *self.designations.get(index)?;
        let name = self
            .names
            .binary_search_by_key(&index, |(star, _)| *star)
            .ok()
            .map(|found| &*self.names[found].1);
        Some(StarIdentity { designation, name })
    }

    pub fn star_count(&self) -> usize {
        self.directions.len()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "star selection reads it"))]
    pub(crate) fn star_direction(&self, index: usize) -> Option<[f64; 3]> {
        self.directions.get(index).copied()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "star selection reads it"))]
    pub(crate) fn star_v_mag(&self, index: usize) -> Option<f64> {
        self.v_mags.get(index).copied().map(f64::from)
    }
}

pub fn open_core(
    core_pack: &[u8],
    time_zone: &str,
    utc: astro::Utc,
) -> Result<(Core, Option<astro::Observer>), PackError> {
    let pack = Pack::open(core_pack)?;
    let bodies = bodies::from_pack(&pack)?;
    let earth_beta = bodies.earth_beta(utc);
    let stars = pack.stars();
    let mut star_points = Vec::with_capacity(stars.len());
    let mut directions = Vec::with_capacity(stars.len());
    let mut v_mags = Vec::with_capacity(stars.len());
    for star in stars {
        let direction = astro::star_direction(
            &astro::CatalogueStar {
                ra_rad: star.ra_rad,
                dec_rad: star.dec_rad,
                pm_ra_cosdec_rad_per_year: star.pm_ra_cosdec_mas_per_yr * RAD_PER_MAS,
                pm_dec_rad_per_year: star.pm_dec_mas_per_yr * RAD_PER_MAS,
            },
            STAR_EPOCH_JD,
            utc,
            earth_beta,
        );
        let (size_dp, brightness) = appearance(star.v_mag);
        star_points.push(PointInstance {
            direction: direction.map(sky::to_f32),
            size_dp,
            color_linear: pack
                .star_colour(star.b_v_mag)
                .map(|channel| sky::to_f32(channel * brightness)),
        });
        directions.push(direction);
        v_mags.push(sky::to_f32(star.v_mag));
    }
    let observer = pack.time_zone(time_zone).map(|centre| astro::Observer {
        latitude_rad: centre.latitude_rad,
        longitude_east_rad: centre.longitude_east_rad,
    });
    Ok((
        Core {
            star_points,
            directions,
            v_mags,
            bodies,
            designations: pack.designations().collect(),
            names: pack
                .names()
                .iter()
                .map(|&(star, name)| (star, name.into()))
                .collect(),
        },
        observer,
    ))
}

fn appearance(v_mag: f64) -> (f32, f64) {
    let flux = 10.0_f64.powf(-0.4 * (v_mag - 6.0));
    (sky::to_f32(flux.powf(0.25).clamp(1.0, 6.0)), flux.min(1.0))
}

#[cfg(test)]
mod tests {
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

    fn utc(unix_ms: i64) -> astro::Utc {
        let Some(utc) = astro::Utc::from_unix_ms(unix_ms) else {
            panic!("{unix_ms} ms is out of range");
        };
        utc
    }

    const OPEN_MS: i64 = 1_796_760_000_000;

    #[test]
    fn open_core_reads_stars_bodies_and_zone() {
        let Ok((core, Some(sydney))) = open_core(GOLDEN, "Australia/Sydney", utc(OPEN_MS)) else {
            panic!("Sydney did not read");
        };
        assert_eq!(core.star_points.len(), 4);
        let radians_per_arcsec = std::f64::consts::PI / 648_000.0;
        assert!(
            (sydney.latitude_rad - -121_920.0 * radians_per_arcsec).abs() <= 1e-12
                && (sydney.longitude_east_rad - 544_380.0 * radians_per_arcsec).abs() <= 1e-12,
            "{sydney:?}"
        );
        assert!(matches!(
            open_core(GOLDEN, "Etc/UTC", utc(OPEN_MS)),
            Ok((_, None))
        ));
        assert!(matches!(
            open_core(b"nope", "Etc/UTC", utc(OPEN_MS)),
            Err(PackError::NotAPack)
        ));
    }

    #[test]
    fn core_knows_star_identities() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC", utc(OPEN_MS)) else {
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
    fn stars_move_with_proper_motion() {
        let direction_at = |unix_ms| {
            let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC", utc(unix_ms)) else {
                panic!("the golden pack did not read");
            };
            let Some(direction) = core.star_direction(0) else {
                panic!("core index 0 has no direction");
            };
            direction
        };
        let [from, to] = [1_451_649_600_000, 3_976_257_600_000].map(direction_at);
        let cross = [
            from[1] * to[2] - from[2] * to[1],
            from[2] * to[0] - from[0] * to[2],
            from[0] * to[1] - from[1] * to[0],
        ];
        let sin = cross.iter().map(|c| c * c).sum::<f64>().sqrt();
        let cos = from.iter().zip(to).map(|(a, b)| a * b).sum::<f64>();
        let arcsec = sin.atan2(cos).to_degrees() * 3600.0;
        assert!((arcsec - 107.15).abs() <= 0.5, "moved {arcsec}″");
    }

    #[test]
    fn star_points_read_the_golden_pack() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC", utc(OPEN_MS)) else {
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
