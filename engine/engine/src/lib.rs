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

#[derive(Debug)]
pub struct Core {
    star_points: Vec<PointInstance>,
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
}

pub fn open_core(
    core_pack: &[u8],
    time_zone: &str,
) -> Result<(Core, Option<astro::Observer>), PackError> {
    let pack = Pack::open(core_pack)?;
    let stars = pack.stars();
    let mut star_points = Vec::with_capacity(stars.len());
    for star in stars {
        let (sin_ra, cos_ra) = star.ra_rad.sin_cos();
        let (sin_dec, cos_dec) = star.dec_rad.sin_cos();
        let (size_dp, brightness) = appearance(star.v_mag);
        star_points.push(PointInstance {
            direction: [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec].map(sky::to_f32),
            size_dp,
            color_linear: pack
                .star_colour(star.b_v_mag)
                .map(|channel| sky::to_f32(channel * brightness)),
        });
    }
    let observer = pack.time_zone(time_zone).map(|centre| astro::Observer {
        latitude_rad: centre.latitude_rad,
        longitude_east_rad: centre.longitude_east_rad,
    });
    Ok((
        Core {
            star_points,
            bodies: bodies::from_pack(&pack)?,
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
    fn star_points_read_the_golden_pack() {
        let Ok((core, _)) = open_core(GOLDEN, "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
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
