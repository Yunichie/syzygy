use std::f64::consts::TAU;

use skydata::{BoundaryRow, Pack};

const DAY_S: f64 = 86_400.0;

#[derive(Debug)]
pub(crate) struct Constellations {
    pub(crate) names: Vec<Box<str>>,
    pub(crate) label_directions: Vec<[f64; 3]>,
    pub(crate) rows: Vec<BoundaryRow>,
}

impl Constellations {
    pub(crate) fn from_pack(pack: &Pack<'_>) -> Self {
        Self {
            names: pack
                .constellations()
                .iter()
                .map(|each| each.name.into())
                .collect(),
            label_directions: pack
                .constellations()
                .iter()
                .map(|each| {
                    let (sin_ra, cos_ra) = each.ra_rad.sin_cos();
                    let (sin_dec, cos_dec) = each.dec_rad.sin_cos();
                    [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
                })
                .collect(),
            rows: pack.boundaries().to_vec(),
        }
    }

    pub(crate) fn at(&self, icrs: [f64; 3]) -> Option<usize> {
        let [x, y, z] = astro::b1875_from_icrs(icrs);
        let ra_s = (y.atan2(x) / TAU * DAY_S).rem_euclid(DAY_S) % DAY_S;
        let dec_arcmin = z.atan2(x.hypot(y)).to_degrees() * 60.0;
        self.rows
            .iter()
            .find(|row| {
                (f64::from(row.ra_from_s)..f64::from(row.ra_to_s)).contains(&ra_s)
                    && f64::from(row.dec_arcmin) <= dec_arcmin
            })
            .map(|row| row.constellation)
    }

    pub(crate) fn name(&self, index: usize) -> Option<&str> {
        self.names.get(index).map(|name| &**name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direction(ra_deg: f64, dec_deg: f64) -> [f64; 3] {
        let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
        let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
        [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
    }

    fn real() -> (Vec<&'static str>, Constellations) {
        let names = include_str!("../../../pipeline/reference/constellations.csv");
        let rows = include_str!("../../../pipeline/reference/constellation-boundaries.csv");
        let (abbreviations, names): (Vec<&str>, Vec<Box<str>>) = names
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut cells = line.split(',');
                Some((cells.next()?, cells.next()?.into()))
            })
            .unzip();
        let rows = rows
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut cells = line.split(',');
                Some(BoundaryRow {
                    ra_from_s: cells.next()?.parse().ok()?,
                    ra_to_s: cells.next()?.parse().ok()?,
                    dec_arcmin: cells.next()?.parse().ok()?,
                    constellation: abbreviations.binary_search(&cells.next()?).ok()?,
                })
            })
            .collect::<Vec<_>>();
        assert_eq!((names.len(), rows.len()), (88, 364));
        let constellations = Constellations {
            names,
            label_directions: Vec::new(),
            rows,
        };
        (abbreviations, constellations)
    }

    #[test]
    fn every_grid_point_matches_astropy() {
        let (abbreviations, constellations) = real();
        let grid = include_str!("../tests/data/constellations.csv");
        let mut checked = 0;
        for line in grid.lines().skip(1) {
            let [ra_deg, dec_deg, expected] = line.split(',').collect::<Vec<_>>()[..] else {
                panic!("{line}");
            };
            let (Ok(ra_deg), Ok(dec_deg)) = (ra_deg.parse(), dec_deg.parse()) else {
                panic!("{line}");
            };
            let found = constellations.at(direction(ra_deg, dec_deg));
            assert_eq!(
                found.map(|index| abbreviations[index]),
                Some(expected),
                "{line}"
            );
            checked += 1;
        }
        assert_eq!(checked, 4035);
    }

    #[test]
    fn known_places_are_in_their_constellations() {
        let (_, constellations) = real();
        for (ra_deg, dec_deg, expected) in [
            (37.95, 89.26, "Ursa Minor"),
            (317.2, -88.96, "Octans"),
            (359.9, 5.0, "Pisces"),
            (0.1, 5.0, "Pisces"),
            (88.79, 7.41, "Orion"),
            (2.1, 29.09, "Andromeda"),
            (0.0, 90.0, "Ursa Minor"),
            (0.0, -90.0, "Octans"),
        ] {
            let found = constellations.at(direction(ra_deg, dec_deg));
            assert_eq!(
                found.and_then(|index| constellations.name(index)),
                Some(expected),
                "{ra_deg} {dec_deg}"
            );
        }
        assert_eq!(constellations.name(88), None);
    }
}
