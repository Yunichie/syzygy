use std::f64::consts::PI;
use std::ops::Range;

use crate::bits::Bits;
use crate::{
    MANIFEST, Names, PackError, bad_section, range_in, read_names, read_sources, sections,
};

const ASTEROIDS: u32 = 26;
const ASTEROID_ORBITS: u32 = 27;
const ASTEROID_NAMES: u32 = 28;
const ASTEROID_CORRECTIONS: u32 = 35;
const ASTEROID_GAPS: u32 = 36;
const ASTEROID_LEN: usize = 8;
const ORBIT_LEN: usize = 36;
const GAP_LEN: usize = 4;
const LOW_WIDTH: u32 = 4;
const CORRECTION_RAD: f64 = 0.1 / 3600.0 * (PI / 180.0);
const START_JD: f64 = 2_451_544.5;
const YEAR_DAYS: f64 = 365.25;
pub const ASTEROID_YEARS: u16 = 51;
pub const ASTEROID_BASE_YEAR: u16 = 27;
pub const ASTEROID_FIRST_MIDDLE_JD: f64 = START_JD + YEAR_DAYS / 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asteroid {
    pub number: u32,
    pub h_mag: f64,
    pub g: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BaseOrbit {
    pub elements: [f64; 6],
    pub drift_rad: [f64; 2],
    pub margin_rad: f64,
    pub margin_mag: f64,
}

#[derive(Clone, Debug)]
pub struct Corrections<'a> {
    bits: Bits<'a>,
    low_bits: [u32; 6],
}

#[derive(Clone, Debug)]
pub struct Asteroids<B> {
    bytes: B,
    asteroids: Range<usize>,
    names: Range<usize>,
    orbits: Range<usize>,
    corrections: Range<usize>,
    gaps: Range<usize>,
    credits: Vec<(Box<str>, Box<str>)>,
}

impl<B: AsRef<[u8]>> Asteroids<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(
            pack,
            &[
                MANIFEST,
                ASTEROIDS,
                ASTEROID_ORBITS,
                ASTEROID_NAMES,
                ASTEROID_CORRECTIONS,
                ASTEROID_GAPS,
            ],
        )?;
        let credits = read_sources(section(MANIFEST)?)?
            .iter()
            .map(|source| (source.title.into(), source.credit.into()))
            .collect();
        let (asteroids, remainder) = section(ASTEROIDS)?.as_chunks::<ASTEROID_LEN>();
        if asteroids.is_empty() || !remainder.is_empty() {
            return Err(bad_section(
                ASTEROIDS,
                "length is not a whole number of records",
            ));
        }
        read_names(ASTEROID_NAMES, section(ASTEROID_NAMES)?, asteroids.len())?;
        if asteroids.len().checked_mul(ORBIT_LEN) != Some(section(ASTEROID_ORBITS)?.len()) {
            return Err(bad_section(
                ASTEROID_ORBITS,
                "not an orbit for every asteroid",
            ));
        }
        if !section(ASTEROID_GAPS)?.len().is_multiple_of(GAP_LEN) {
            return Err(bad_section(
                ASTEROID_GAPS,
                "length is not a whole number of records",
            ));
        }
        let range = |kind| range_in(pack, section(kind)?);
        let [asteroids, names, orbits, corrections, gaps] = [
            range(ASTEROIDS)?,
            range(ASTEROID_NAMES)?,
            range(ASTEROID_ORBITS)?,
            range(ASTEROID_CORRECTIONS)?,
            range(ASTEROID_GAPS)?,
        ];
        drop(section);
        Ok(Self {
            asteroids,
            names,
            orbits,
            corrections,
            gaps,
            credits,
            bytes,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn asteroid_count(&self) -> usize {
        self.asteroids.len() / ASTEROID_LEN
    }

    pub fn asteroid(&self, index: usize) -> Option<Asteroid> {
        let records = self.section(&self.asteroids).as_chunks().0;
        records.get(index).map(read_asteroid)
    }

    pub fn find(&self, number: u32) -> Option<usize> {
        let records = self.section(&self.asteroids).as_chunks::<ASTEROID_LEN>().0;
        let mut numbers = records.iter().map(|&[n0, n1, n2, n3, ..]| [n0, n1, n2, n3]);
        numbers.position(|each| u32::from_le_bytes(each) == number)
    }

    pub fn names(&self) -> Names<'_> {
        Names::of_section(self.section(&self.names))
    }

    pub fn credits(&self) -> &[(Box<str>, Box<str>)] {
        &self.credits
    }

    pub fn name(&self, index: usize) -> Option<&str> {
        self.names().of(index).next()
    }

    fn section(&self, range: &Range<usize>) -> &[u8] {
        let section = self.bytes.as_ref().get(range.clone());
        section.unwrap_or_default()
    }

    pub fn is_hidden(&self, index: usize, year: u16) -> bool {
        let gaps = self.section(&self.gaps).as_chunks().0;
        gaps.iter().any(|&[i0, i1, y0, y1]| {
            usize::from(u16::from_le_bytes([i0, i1])) == index
                && u16::from_le_bytes([y0, y1]) == year
        })
    }

    pub fn orbit(&self, index: usize) -> Option<BaseOrbit> {
        let record = self.orbit_record(index)?;
        let (elements, rest) = record.split_first_chunk::<24>()?;
        let mut base = [0.0; 6];
        for (element, bytes) in base.iter_mut().zip(elements.as_chunks::<4>().0) {
            *element = f64::from(f32::from_le_bytes(*bytes));
        }
        let (&[a0, a1, b0, b1, d0, d1, m0, m1], _) = rest.split_first_chunk()?;
        let drift = [[a0, a1], [b0, b1]].map(i16::from_le_bytes);
        Some(BaseOrbit {
            elements: base,
            drift_rad: drift.map(|turn| (f64::from(turn) / 100.0).to_radians()),
            margin_rad: (f64::from(u16::from_le_bytes([d0, d1])) / 100.0).to_radians(),
            margin_mag: f64::from(u16::from_le_bytes([m0, m1])) / 1000.0,
        })
    }

    pub fn corrections_rad(&self, index: usize) -> Option<Corrections<'_>> {
        let start = u32::from_le_bytes(*self.orbit_record(index)?.last_chunk()?);
        let mut bits = Bits::new(
            self.section(&self.corrections),
            usize::try_from(start).ok()?,
        );
        let mut low_bits = [0; 6];
        for width in &mut low_bits {
            *width = bits.take(LOW_WIDTH)?;
        }
        Some(Corrections { bits, low_bits })
    }

    fn orbit_record(&self, index: usize) -> Option<&[u8; ORBIT_LEN]> {
        self.section(&self.orbits).as_chunks().0.get(index)
    }
}

impl Iterator for Corrections<'_> {
    type Item = [f64; 6];

    fn next(&mut self) -> Option<Self::Item> {
        let mut values = [0.0; 6];
        for (value, width) in values.iter_mut().zip(self.low_bits) {
            let high = self.bits.take_zeros()?;
            let folded = u64::from(high) << width | u64::from(self.bits.take(width)?);
            let size = u32::try_from(folded.div_ceil(2)).ok()?;
            let sign = if folded % 2 == 1 { -1.0 } else { 1.0 };
            *value = sign * f64::from(size) * CORRECTION_RAD;
        }
        Some(values)
    }
}

pub fn asteroid_year(tdb_jd: f64) -> Option<u16> {
    let years = (tdb_jd - START_JD) / YEAR_DAYS;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole years below ASTEROID_YEARS"
    )]
    (0.0..f64::from(ASTEROID_YEARS))
        .contains(&years)
        .then_some(years as u16)
}

fn read_asteroid(&[n0, n1, n2, n3, h0, h1, g0, g1]: &[u8; ASTEROID_LEN]) -> Asteroid {
    Asteroid {
        number: u32::from_le_bytes([n0, n1, n2, n3]),
        h_mag: f64::from(i16::from_le_bytes([h0, h1])) / 1000.0,
        g: f64::from(i16::from_le_bytes([g0, g1])) / 1000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{assert_near, resealed};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-asteroids.syzp");

    #[test]
    fn reads_the_golden_asteroids() {
        let pack = Asteroids::open(GOLDEN).unwrap();
        let ceres = pack.asteroid(0).unwrap();
        assert_eq!((ceres.number, pack.asteroid_count()), (1, 3));
        assert_eq!(pack.asteroid(3), None);
        for index in 0..3 {
            let number = pack.asteroid(index).unwrap().number;
            assert_eq!(pack.find(number), Some(index));
        }
        assert_eq!(pack.find(0), None);
        assert_eq!(pack.names().get(1), Some((1, "Test Éros")));
        assert_near(ceres.h_mag, 3.34, 1e-9);
        assert_near(pack.asteroid(2).unwrap().g, -0.12, 1e-9);
        assert_eq!(
            [0, 1, 2, 3].map(|index| pack.name(index)),
            [Some("Ceres"), Some("Test Éros"), None, None]
        );
        assert_eq!(&*pack.credits()[0].1, "Syzygy");
        let base = pack.orbit(0).unwrap();
        for (value, expected) in base.elements.iter().zip([2.77, 0.03, 0.07, 0.05, 0.2]) {
            assert_near(*value, expected, 1e-6);
        }
        assert_near(base.margin_rad.to_degrees(), 0.1, 0.02);
        assert_near(base.margin_mag, 0.05, 0.02);
        let drifting = pack.orbit(2).unwrap();
        assert_near(drifting.drift_rad[1].to_degrees(), -0.31, 0.011);
        assert_eq!(pack.orbit(3), None);
        assert!(pack.corrections_rad(3).is_none());
        let whole = pack.corrections_rad(1).unwrap().take(50);
        assert_eq!(whole.count(), 50);
        let units = |index: usize| {
            let first = pack.corrections_rad(index).unwrap().next().unwrap();
            first.map(|value| (value / CORRECTION_RAD).round())
        };
        assert_eq!(units(0), [241.0, -18.0, -1197.0, 765.0, 1080.0, 251.0]);
    }

    #[test]
    fn years_run_from_2000_to_2050() {
        let pack = Asteroids::open(GOLDEN).unwrap();
        let end_jd = START_JD + 51.0 * YEAR_DAYS;
        for (jd, expected) in [
            (START_JD - 0.001, None),
            (START_JD, Some(0)),
            (START_JD + 26.1 * YEAR_DAYS, Some(26)),
            (end_jd - 0.001, Some(50)),
            (end_jd, None),
            (f64::NAN, None),
            (f64::INFINITY, None),
        ] {
            assert_eq!(asteroid_year(jd), expected, "{jd}");
        }
        for (index, year, expected) in [(1, 25, false), (1, 26, true), (2, 26, false)] {
            assert_eq!(pack.is_hidden(index, year), expected, "{index} {year}");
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
            let entries = if index < 176 { 0..0 } else { 0..6 };
            for entry in entries {
                if let Ok(asteroids) = Asteroids::open(resealed(pack.clone(), entry)) {
                    for index in 0..asteroids.asteroid_count() {
                        let _ = (asteroids.orbit(index), asteroids.name(index));
                        let _ = asteroids.is_hidden(index, 0);
                        if let Some(corrections_rad) = asteroids.corrections_rad(index) {
                            assert!(corrections_rad.count() <= GOLDEN.len() * 2);
                        }
                    }
                }
            }
        }
        assert!(unnoticed < 50, "{unnoticed}");
    }
}
