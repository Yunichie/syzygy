use std::f64::consts::PI;
use std::ops::Range;

use crate::{
    Designation, MANIFEST, MAX_GAIA_DR3, MAX_HIPPARCOS, PackError, STAR_LEN, STAR_NUMBERS, STARS,
    Star, TILES, bad_section, read_sources, read_star, sections, star_records,
};

const TILE_LEN: usize = 20;
const NUMBER_LEN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub centre: [f64; 3],
    pub radius_rad: f64,
    first: usize,
}

#[derive(Clone, Debug)]
pub struct FaintStars<B> {
    bytes: B,
    tiles: Vec<Tile>,
    stars: Range<usize>,
    numbers: Range<usize>,
}

impl<B: AsRef<[u8]>> FaintStars<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let (tiles, stars, numbers) = read_layout(bytes.as_ref())?;
        Ok(Self {
            bytes,
            tiles,
            stars,
            numbers,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn star_count(&self) -> usize {
        self.stars.len() / STAR_LEN
    }

    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    pub fn tile_to(&self, tile: usize, limit_mag: f64) -> Range<usize> {
        let range = tile_range(&self.tiles, tile, self.star_count());
        let stars = self.records().get(range.clone()).unwrap_or_default();
        let count = stars.partition_point(|star| f64::from(v_mmag(star)) / 1000.0 <= limit_mag);
        range.start..range.start + count
    }

    pub fn star(&self, index: usize) -> Option<Star> {
        self.records().get(index).map(read_star)
    }

    pub fn designation(&self, index: usize) -> Option<Designation> {
        let number = u64::from_le_bytes(*self.numbers().get(index)?);
        Some(match u32::try_from(number) {
            Ok(hip) if hip <= MAX_HIPPARCOS => Designation::Hipparcos(hip),
            _ => Designation::GaiaDr3(number),
        })
    }

    pub fn find(&self, designation: Designation) -> Option<usize> {
        let number = match designation {
            Designation::Hipparcos(hip) => u64::from(hip),
            Designation::GaiaDr3(id) if id > u64::from(MAX_HIPPARCOS) => id,
            Designation::GaiaDr3(_) | Designation::Tycho2 { .. } => return None,
        };
        let number = number.to_le_bytes();
        self.numbers().iter().position(|each| *each == number)
    }

    fn records(&self) -> &[[u8; STAR_LEN]] {
        let stars = self.bytes.as_ref().get(self.stars.clone());
        stars.unwrap_or_default().as_chunks().0
    }

    fn numbers(&self) -> &[[u8; NUMBER_LEN]] {
        let numbers = self.bytes.as_ref().get(self.numbers.clone());
        numbers.unwrap_or_default().as_chunks().0
    }
}

type Layout = (Vec<Tile>, Range<usize>, Range<usize>);

fn read_layout(pack: &[u8]) -> Result<Layout, PackError> {
    let section = sections(pack, &[MANIFEST, TILES, STARS, STAR_NUMBERS])?;
    read_sources(section(MANIFEST)?)?;
    let (stars, numbers) = (section(STARS)?, section(STAR_NUMBERS)?);
    let records = star_records(stars)?;
    let tiles = read_tiles(section(TILES)?, records.len())?;
    let is_sorted = (0..tiles.len()).all(|tile| {
        records
            .get(tile_range(&tiles, tile, records.len()))
            .is_some_and(|tile| tile.is_sorted_by_key(v_mmag))
    });
    if !is_sorted {
        return Err(bad_section(STARS, "a tile is not sorted by brightness"));
    }
    let (number_records, remainder) = numbers.as_chunks::<NUMBER_LEN>();
    if number_records.len() != records.len() || !remainder.is_empty() {
        return Err(bad_section(
            STAR_NUMBERS,
            "length does not match the star count",
        ));
    }
    if !number_records
        .iter()
        .all(|number| (1..=MAX_GAIA_DR3).contains(&u64::from_le_bytes(*number)))
    {
        return Err(bad_section(STAR_NUMBERS, "a number is out of range"));
    }
    let range = |section: &[u8]| {
        let range = pack.subslice_range(section).ok_or(PackError::Truncated)?;
        Ok::<Range<usize>, PackError>(range.into())
    };
    Ok((tiles, range(stars)?, range(numbers)?))
}

fn v_mmag(star: &[u8; STAR_LEN]) -> i16 {
    i16::from_le_bytes([star[16], star[17]])
}

fn tile_range(tiles: &[Tile], tile: usize, star_count: usize) -> Range<usize> {
    let first = |index: usize| tiles.get(index).map(|tile| tile.first);
    first(tile).map_or(0..0, |start| start..first(tile + 1).unwrap_or(star_count))
}

fn read_tiles(section: &[u8], star_count: usize) -> Result<Vec<Tile>, PackError> {
    let bad = |reason| bad_section(TILES, reason);
    let (records, remainder) = section.as_chunks::<TILE_LEN>();
    if !remainder.is_empty() {
        return Err(bad("length is not a whole number of records"));
    }
    let tiles = records
        .iter()
        .map(|record| {
            let [x, y, z, radius, first] = *record.as_chunks::<4>().0 else {
                return None;
            };
            let [x, y, z, radius_rad] =
                [x, y, z, radius].map(|value| f64::from(f32::from_le_bytes(value)));
            let length = x.hypot(y).hypot(z);
            ((length - 1.0).abs() < 1e-3 && (0.0..=PI).contains(&radius_rad)).then_some(Tile {
                centre: [x, y, z],
                radius_rad,
                first: usize::try_from(u32::from_le_bytes(first)).ok()?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| bad("a value is out of range"))?;
    if tiles.first().is_none_or(|tile| tile.first != 0)
        || !tiles.is_sorted_by(|a, b| a.first < b.first)
        || tiles.last().is_some_and(|tile| tile.first >= star_count)
    {
        return Err(bad("tiles do not divide the stars"));
    }
    Ok(tiles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Designation;
    use crate::tests::{assert_near, resealed};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-faint-stars.syzp");
    const TILE_ENTRY: usize = 1;
    const STARS_ENTRY: usize = 2;
    const NUMBERS_ENTRY: usize = 3;

    fn patched(entry: usize, offset: usize, bytes: &[u8]) -> Vec<u8> {
        let mut pack = GOLDEN.to_vec();
        let at = 32 + 24 * entry + 8;
        let start = usize::try_from(u64::from_le_bytes(pack[at..at + 8].try_into().unwrap()));
        let start = start.unwrap() + offset;
        pack[start..start + bytes.len()].copy_from_slice(bytes);
        resealed(pack, entry)
    }

    #[test]
    fn reads_the_golden_faint_stars() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        assert_eq!(faint.star_count(), 5);
        assert_eq!(faint.tiles().len(), 2);
        assert_eq!(faint.tile_to(0, 99.0), 0..3);
        assert_eq!(faint.tile_to(1, 99.0), 3..5);
        let barnard = faint.star(3).unwrap();
        assert_near(barnard.ra_rad.to_degrees(), 269.45, 1e-6);
        assert_near(barnard.dec_rad.to_degrees(), 4.74, 1e-6);
        assert_near(barnard.pm_ra_cosdec_mas_per_yr, -801.551, 1e-3);
        assert_near(barnard.pm_dec_mas_per_yr, 10_362.394, 1e-3);
        assert_near(barnard.v_mag, 9.54, 1e-9);
        assert_eq!(barnard.b_v_mag, Some(1.57));
        assert_eq!(faint.star(0).unwrap().b_v_mag, None);
        assert_eq!(faint.star(5), None);
        for tile in faint.tiles() {
            assert_near(tile.centre.map(|axis| axis * axis).iter().sum(), 1.0, 1e-6);
            assert!((0.001..0.1).contains(&tile.radius_rad));
        }
    }

    #[test]
    fn tile_to_stops_at_the_limit() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        assert_eq!(faint.tile_to(0, 8.0), 0..0);
        assert_eq!(faint.tile_to(0, 10.25), 0..2);
        assert_eq!(faint.tile_to(1, 9.6), 3..4);
        assert_eq!(faint.tile_to(2, 99.0), 0..0);
    }

    #[test]
    fn finds_by_hip_and_gaia_number() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        for (index, designation) in [
            (2, Designation::GaiaDr3(5 << 51)),
            (3, Designation::Hipparcos(87_937)),
            (4, Designation::Hipparcos(4)),
        ] {
            assert_eq!(faint.find(designation), Some(index));
            assert_eq!(faint.designation(index), Some(designation));
        }
        assert_eq!(faint.find(Designation::Hipparcos(5)), None);
        assert_eq!(faint.find(Designation::GaiaDr3(87_937)), None);
        assert_eq!(faint.designation(5), None);
    }

    #[test]
    fn cut_off_packs_are_refused() {
        for length in 0..GOLDEN.len() {
            assert!(FaintStars::open(&GOLDEN[..length]).is_err(), "{length}");
        }
    }

    #[test]
    fn flipped_bytes_never_panic() {
        for index in 0..GOLDEN.len() {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            for entry in [TILE_ENTRY, STARS_ENTRY, NUMBERS_ENTRY] {
                let sealed = if index < 128 {
                    pack.clone()
                } else {
                    resealed(pack.clone(), entry)
                };
                if let Ok(faint) = FaintStars::open(sealed) {
                    for tile in 0..faint.tiles().len() {
                        for star in faint.tile_to(tile, 99.0) {
                            assert!(
                                faint.star(star).is_some() && faint.designation(star).is_some()
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn values_out_of_range_are_refused() {
        let nan = f32::NAN.to_le_bytes();
        for (entry, offset, bytes) in [
            (TILE_ENTRY, 0, &nan[..]),
            (TILE_ENTRY, 12, &nan[..]),
            (TILE_ENTRY, 12, &(-1.0_f32).to_le_bytes()[..]),
            (TILE_ENTRY, 16, &1_u32.to_le_bytes()[..]),
            (TILE_ENTRY, 36, &0_u32.to_le_bytes()[..]),
            (TILE_ENTRY, 36, &6_u32.to_le_bytes()[..]),
            (STARS_ENTRY, 4, &i32::MIN.to_le_bytes()[..]),
            (STARS_ENTRY, 16, &i16::MAX.to_le_bytes()[..]),
            (NUMBERS_ENTRY, 0, &0_u64.to_le_bytes()[..]),
            (NUMBERS_ENTRY, 0, &u64::MAX.to_le_bytes()[..]),
        ] {
            let result = FaintStars::open(patched(entry, offset, bytes));
            assert!(
                matches!(result, Err(PackError::BadSection { .. })),
                "{entry} {offset}"
            );
        }
    }
}
