use std::ops::Range;

use crate::{MANIFEST, PackError, bad_section, read_names, read_sources, sections};

const ASTEROIDS: u32 = 26;
const ASTEROID_ORBITS: u32 = 27;
const ASTEROID_NAMES: u32 = 28;
const ASTEROID_LEN: usize = 8;
const ORBIT_LEN: usize = 24;
const START_JD: f64 = 2_451_544.5;
const YEAR_DAYS: f64 = 365.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asteroid {
    pub number: u32,
    pub h_mag: f64,
    pub g: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YearlyOrbit {
    pub epoch_jd: f64,
    pub elements: [f64; 6],
}

#[derive(Clone, Debug)]
pub struct Asteroids<B> {
    bytes: B,
    asteroids: Vec<Asteroid>,
    names: Vec<(usize, Box<str>)>,
    orbits: Range<usize>,
    credits: Vec<(Box<str>, Box<str>)>,
}

impl<B: AsRef<[u8]>> Asteroids<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(
            pack,
            &[MANIFEST, ASTEROIDS, ASTEROID_ORBITS, ASTEROID_NAMES],
        )?;
        let credits = read_sources(section(MANIFEST)?)?
            .iter()
            .map(|source| (source.title.into(), source.credit.into()))
            .collect();
        let asteroids = read_asteroids(section(ASTEROIDS)?)?;
        let names = read_names(ASTEROID_NAMES, section(ASTEROID_NAMES)?, asteroids.len())?
            .into_iter()
            .map(|(index, name)| (index, name.into()))
            .collect();
        let orbits = section(ASTEROID_ORBITS)?;
        let year_len = asteroids.len().checked_mul(ORBIT_LEN);
        if orbits.is_empty() || !year_len.is_some_and(|len| orbits.len().is_multiple_of(len)) {
            return Err(bad_section(
                ASTEROID_ORBITS,
                "not an orbit for every asteroid and year",
            ));
        }
        let orbits = pack.subslice_range(orbits).ok_or(PackError::Truncated)?;
        drop(section);
        Ok(Self {
            asteroids,
            names,
            orbits: orbits.into(),
            credits,
            bytes,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn asteroids(&self) -> &[Asteroid] {
        &self.asteroids
    }

    pub fn names(&self) -> &[(usize, Box<str>)] {
        &self.names
    }

    pub fn credits(&self) -> &[(Box<str>, Box<str>)] {
        &self.credits
    }

    pub fn name(&self, index: usize) -> Option<&str> {
        let at = self
            .names
            .binary_search_by_key(&index, |(asteroid, _)| *asteroid);
        self.names.get(at.ok()?).map(|(_, name)| &**name)
    }

    pub fn orbit(&self, index: usize, tdb_jd: f64) -> Option<YearlyOrbit> {
        let years = (tdb_jd - START_JD) / YEAR_DAYS;
        if index >= self.asteroids.len() || !(0.0..f64::from(u16::MAX)).contains(&years) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole years below the range of u16"
        )]
        let year = years as usize;
        let records = self.bytes.as_ref().get(self.orbits.clone())?;
        let record = records
            .as_chunks::<ORBIT_LEN>()
            .0
            .get(year.checked_mul(self.asteroids.len())?.checked_add(index)?)?;
        let mut elements = [0.0; 6];
        for (element, bytes) in elements.iter_mut().zip(record.as_chunks::<4>().0) {
            *element = f64::from(f32::from_le_bytes(*bytes));
        }
        (elements[0] > 0.0).then_some(YearlyOrbit {
            epoch_jd: START_JD + (year as f64 + 0.5) * YEAR_DAYS,
            elements,
        })
    }
}

fn read_asteroids(section: &[u8]) -> Result<Vec<Asteroid>, PackError> {
    let (records, remainder) = section.as_chunks::<ASTEROID_LEN>();
    if records.is_empty() || !remainder.is_empty() {
        return Err(bad_section(
            ASTEROIDS,
            "length is not a whole number of records",
        ));
    }
    Ok(records
        .iter()
        .map(|&[n0, n1, n2, n3, h0, h1, g0, g1]| Asteroid {
            number: u32::from_le_bytes([n0, n1, n2, n3]),
            h_mag: f64::from(i16::from_le_bytes([h0, h1])) / 1000.0,
            g: f64::from(i16::from_le_bytes([g0, g1])) / 1000.0,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{assert_near, resealed};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-asteroids.syzp");

    #[test]
    fn reads_the_golden_asteroids() {
        let pack = Asteroids::open(GOLDEN).unwrap();
        let ceres = pack.asteroids()[0];
        assert_eq!((ceres.number, pack.asteroids().len()), (1, 3));
        assert_near(ceres.h_mag, 3.34, 1e-9);
        assert_near(pack.asteroids()[2].g, -0.12, 1e-9);
        assert_eq!(
            [0, 1, 2, 3].map(|index| pack.name(index)),
            [Some("Ceres"), Some("Test Éros"), None, None]
        );
        assert_eq!(&*pack.credits()[0].1, "Syzygy");
        let first = pack.orbit(0, START_JD).unwrap();
        assert_near(first.epoch_jd, START_JD + 182.625, 1e-9);
        for (value, expected) in first
            .elements
            .iter()
            .zip([2.77, 0.03, 0.07, 0.05, 0.2, 1.0])
        {
            assert_near(*value, expected, 1e-6);
        }
    }

    #[test]
    fn there_is_an_orbit_only_from_2000_to_2050() {
        let pack = Asteroids::open(GOLDEN).unwrap();
        let end_jd = START_JD + 51.0 * YEAR_DAYS;
        for (index, jd, known) in [
            (0, START_JD - 0.001, false),
            (0, end_jd - 0.001, true),
            (0, end_jd, false),
            (0, f64::NAN, false),
            (0, f64::INFINITY, false),
            (3, START_JD, false),
            (1, START_JD + 25.9 * YEAR_DAYS, true),
            (1, START_JD + 26.1 * YEAR_DAYS, false),
            (2, START_JD + 26.1 * YEAR_DAYS, true),
        ] {
            assert_eq!(pack.orbit(index, jd).is_some(), known, "{index} {jd}");
        }
    }

    #[test]
    fn cut_off_packs_are_refused() {
        for length in 0..GOLDEN.len() {
            assert!(Asteroids::open(&GOLDEN[..length]).is_err(), "{length}");
        }
    }

    #[test]
    fn flipped_bytes_are_refused() {
        let mut unnoticed = 0;
        for index in 0..GOLDEN.len() {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            unnoticed += usize::from(Asteroids::open(&*pack).is_ok());
            let entries = if index < 128 { 0..0 } else { 0..4 };
            for entry in entries {
                if let Ok(asteroids) = Asteroids::open(resealed(pack.clone(), entry)) {
                    for index in 0..asteroids.asteroids().len() {
                        let _ = (asteroids.orbit(index, START_JD), asteroids.name(index));
                    }
                }
            }
        }
        assert!(unnoticed < 50, "{unnoticed}");
    }
}
