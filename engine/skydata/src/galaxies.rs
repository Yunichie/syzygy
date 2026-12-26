use std::ops::Range;

use crate::deep_sky::{self, RECORD_LEN};
use crate::{
    DeepSkyObject, MANIFEST, PackError, Tile, bad_section, read_names, read_sources, sections,
    tiles,
};

const GALAXY_TILES: u32 = 29;
const GALAXIES: u32 = 30;
const GALAXY_NAMES: u32 = 31;
const GALAXY_NAME_STYLES: u32 = 32;
const NAME_LEN: usize = 8;
const STYLE_SHIFT: u32 = 50;
const MAX_STYLES: usize = 1 << 14;
const DIGIT: char = '#';

#[derive(Clone, Debug)]
pub struct Galaxies<B> {
    bytes: B,
    tiles: Vec<Tile>,
    galaxies: Range<usize>,
    names: Range<usize>,
    styles: Vec<Box<str>>,
    credits: Vec<(Box<str>, Box<str>)>,
}

impl<B: AsRef<[u8]>> Galaxies<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(
            pack,
            &[
                MANIFEST,
                GALAXY_TILES,
                GALAXIES,
                GALAXY_NAMES,
                GALAXY_NAME_STYLES,
            ],
        )?;
        let credits = read_sources(section(MANIFEST)?)?
            .iter()
            .map(|source| (source.title.into(), source.credit.into()))
            .collect();
        let (galaxies, names) = (section(GALAXIES)?, section(GALAXY_NAMES)?);
        let (records, remainder) = galaxies.as_chunks::<RECORD_LEN>();
        if !remainder.is_empty()
            || !records
                .iter()
                .all(|each| deep_sky::read_object(each).is_some())
        {
            return Err(bad_section(GALAXIES, "a record is cut off or out of range"));
        }
        let tiles = tiles::read_tiles(
            GALAXY_TILES,
            section(GALAXY_TILES)?,
            records,
            deep_sky::display_mmag,
        )?;
        let styles: Vec<Box<str>> =
            read_names(GALAXY_NAME_STYLES, section(GALAXY_NAME_STYLES)?, MAX_STYLES)?
                .into_iter()
                .map(|(_, style)| style.into())
                .collect();
        let (codes, remainder) = names.as_chunks::<NAME_LEN>();
        let ends: Vec<u64> = styles
            .iter()
            .map(|style| 10_u64.saturating_pow(digit_count(style)))
            .collect();
        let fits = |code: &[u8; NAME_LEN]| {
            let (style, digits) = split(*code);
            ends.get(style).is_some_and(|end| digits < *end)
        };
        if codes.len() != records.len() || !remainder.is_empty() || !codes.iter().all(fits) {
            return Err(bad_section(GALAXY_NAMES, "not a name for every galaxy"));
        }
        let range = |section: &[u8]| {
            let range = pack.subslice_range(section).ok_or(PackError::Truncated)?;
            Ok::<Range<usize>, PackError>(range.into())
        };
        let (galaxies, names) = (range(galaxies)?, range(names)?);
        drop(section);
        Ok(Self {
            tiles,
            galaxies,
            names,
            styles,
            credits,
            bytes,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn credits(&self) -> &[(Box<str>, Box<str>)] {
        &self.credits
    }

    pub fn galaxy_count(&self) -> usize {
        self.galaxies.len() / RECORD_LEN
    }

    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    pub fn tile_to(&self, tile: usize, limit_mag: f64) -> Range<usize> {
        let records = self.records();
        tiles::tile_to(
            &self.tiles,
            tile,
            records,
            deep_sky::display_mmag,
            limit_mag,
        )
    }

    pub fn galaxy(&self, index: usize) -> Option<DeepSkyObject> {
        self.records().get(index).and_then(deep_sky::read_object)
    }

    pub fn name(&self, index: usize) -> Option<String> {
        let (style, digits) = split(*self.codes().get(index)?);
        let style = self.styles.get(style)?;
        let width = usize::try_from(digit_count(style)).ok()?;
        let digits = format!("{digits:0width$}");
        let mut digits = digits.chars();
        Some(
            style
                .chars()
                .map(|each| {
                    (each == DIGIT)
                        .then(|| digits.next())
                        .flatten()
                        .unwrap_or(each)
                })
                .collect(),
        )
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        let name: String = folded(name).collect();
        let rest = name.trim_start_matches(|each: char| each.is_ascii_digit());
        let number_at = if rest.starts_with(|each: char| each.is_ascii_alphabetic()) {
            name.len() - rest.len()
        } else {
            0
        };
        let (prefix, rest) = name.split_at(number_at);
        let style = prefix.to_owned() + &rest.replace(|each: char| each.is_ascii_digit(), "#");
        let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
        let digits: u64 = digits.parse().unwrap_or(0);
        let codes: Vec<u64> = (0..)
            .zip(&self.styles)
            .filter_map(|(index, each): (u64, _)| {
                let digits = if folded(each).eq(style.chars()) {
                    digits
                } else if folded(each).eq(name.chars()) {
                    0
                } else {
                    return None;
                };
                (digits >> STYLE_SHIFT == 0).then_some(index << STYLE_SHIFT | digits)
            })
            .collect();
        if codes.is_empty() {
            return None;
        }
        self.codes()
            .iter()
            .position(|code| codes.contains(&u64::from_le_bytes(*code)))
    }

    fn records(&self) -> &[[u8; RECORD_LEN]] {
        let records = self.bytes.as_ref().get(self.galaxies.clone());
        records.unwrap_or_default().as_chunks().0
    }

    fn codes(&self) -> &[[u8; NAME_LEN]] {
        let codes = self.bytes.as_ref().get(self.names.clone());
        codes.unwrap_or_default().as_chunks().0
    }
}

fn split(code: [u8; NAME_LEN]) -> (usize, u64) {
    let code = u64::from_le_bytes(code);
    let style = usize::try_from(code >> STYLE_SHIFT).unwrap_or(usize::MAX);
    (style, code & ((1 << STYLE_SHIFT) - 1))
}

fn digit_count(style: &str) -> u32 {
    style.chars().filter(|each| *each == DIGIT).map(|_| 1).sum()
}

fn folded(name: &str) -> impl Iterator<Item = char> {
    name.chars()
        .filter(|each| !each.is_whitespace())
        .map(|each| each.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Magnitude;
    use crate::tests::{assert_near, resealed, section_patched};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-galaxies.syzp");
    const NAMES: [&str; 4] = [
        "The Exemplar",
        "2MASX J10022400-3012000",
        "PGC 101",
        "WISEA J100004.80+100100.0",
    ];

    #[test]
    fn reads_the_golden_galaxies() {
        let pack = Galaxies::open(GOLDEN).unwrap();
        assert_eq!((pack.galaxy_count(), pack.tiles().len()), (4, 2));
        assert_eq!(
            [0, 1, 2, 3, 4].map(|index| pack.name(index)),
            [
                Some(NAMES[0].into()),
                Some(NAMES[1].into()),
                Some(NAMES[2].into()),
                Some(NAMES[3].into()),
                None
            ]
        );
        assert_eq!(&*pack.credits()[0].1, "Syzygy");
        let galaxy = pack.galaxy(2).unwrap();
        assert_near(galaxy.ra_rad.to_degrees(), 150.0, 1e-6);
        assert_near(galaxy.dec_rad.to_degrees(), 10.0, 1e-6);
        assert_near(galaxy.major_rad.unwrap().to_degrees() * 60.0, 1.5, 1e-9);
        assert_eq!(galaxy.magnitude, Some(Magnitude::Visual(14.0)));
        assert_eq!(pack.galaxy(3).unwrap().major_rad, None);
        assert_eq!(pack.galaxy(4), None);
        assert_eq!([pack.tile_to(0, 99.0), pack.tile_to(1, 14.0)], [0..2, 2..3]);
    }

    #[test]
    fn finds_a_galaxy_by_any_spelling_of_its_name() {
        let pack = Galaxies::open(GOLDEN).unwrap();
        for (index, name) in NAMES.iter().enumerate() {
            assert_eq!(pack.find(name), Some(index));
        }
        for (name, index) in [
            ("pgc101", Some(2)),
            ("wisea j100004.80 +100100.0", Some(3)),
            ("the exemplar", Some(0)),
            ("2masxj10022400-3012000", Some(1)),
            ("3MASX J10022400-3012000", None),
            ("PGC 0101", None),
            ("PGC 103", None),
            ("101", None),
            ("PGC", None),
            ("", None),
            ("PGC 99999999999999999999999", None),
        ] {
            assert_eq!(pack.find(name), index, "{name}");
        }
    }

    #[test]
    fn cut_off_packs_are_refused() {
        for length in 0..GOLDEN.len() {
            assert!(Galaxies::open(&GOLDEN[..length]).is_err(), "{length}");
        }
    }

    #[test]
    fn flipped_bytes_never_panic() {
        for index in 0..GOLDEN.len() {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            for entry in 0..5 {
                let sealed = if index < 152 {
                    pack.clone()
                } else {
                    resealed(pack.clone(), entry)
                };
                if let Ok(galaxies) = Galaxies::open(sealed) {
                    for galaxy in 0..galaxies.galaxy_count() {
                        assert!(
                            galaxies.galaxy(galaxy).is_some() && galaxies.name(galaxy).is_some()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn values_out_of_range_are_refused() {
        for (entry, offset, bytes) in [
            (1, 12, &f32::NAN.to_le_bytes()[..]),
            (1, 36, &4_u32.to_le_bytes()[..]),
            (2, 4, &i32::MIN.to_le_bytes()[..]),
            (2, 14, &i16::MAX.to_le_bytes()[..]),
            (3, 0, &u64::MAX.to_le_bytes()[..]),
            (3, 0, &1_u64.to_le_bytes()[..]),
        ] {
            let result = Galaxies::open(section_patched(GOLDEN, entry, offset, bytes));
            assert!(
                matches!(result, Err(PackError::BadSection { .. })),
                "{entry} {offset}"
            );
        }
    }
}
