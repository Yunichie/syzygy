use std::f64::consts::FRAC_PI_2;
use std::ops::Range;
use std::sync::OnceLock;

use crate::{
    Designation, FAINT_STARS, MANIFEST, MAX_HIPPARCOS, PackError, STAR_NUMBER_EXCEPTIONS,
    STAR_NUMBERS, TILES, Tile, bad_section, crc32, read_sources, sections,
};

const TILE_LEN: usize = 64;
const TILE_COUNT: u16 = 3_072;
const MOST_STARS_IN_TILE: usize = 1 << 14;
const WORD_LEN: usize = 8;
const EXCEPTION_LEN: usize = 4;
const LARGEST_STEP: f64 = 1e-6;
const STEPS_PER_PLACE: f64 = 32.0;
const MOST_TAIL_BITS: u32 = 26;
const VALUE_BITS: u32 = 18;
const PIXEL_EXCEPTION: u32 = 1 << 17;
const TAIL_EXCEPTION: u32 = PIXEL_EXCEPTION + (1 << 16);
const PIXELS_PER_FACE_SIDE: f64 = 4_096.0;
const IS_FAST: u8 = 0x80;
const REDDEST_COLOUR: u8 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaintStar {
    pub direction: [f64; 3],
    pub motion_rad_per_year: [f64; 3],
    pub v_mag: f64,
    pub colour: u8,
}

impl FaintStar {
    pub fn b_v_mag(colour: u8) -> Option<f64> {
        (colour <= REDDEST_COLOUR).then(|| f64::from(colour) / 50.0 - 0.4)
    }
}

#[derive(Debug)]
pub struct FaintStars<B> {
    bytes: B,
    tiles: Vec<Tile>,
    blocks: Vec<Block>,
    star_count: usize,
}

#[derive(Debug)]
struct Block {
    across: [f64; 3],
    along: [f64; 3],
    brightest_centimag: i16,
    number: u16,
    tail_bits: u32,
    star_count: usize,
    mark_count: usize,
    stars: Checked,
    numbers: Checked,
    exceptions: Range<usize>,
}

#[derive(Debug)]
struct Checked {
    range: Range<usize>,
    crc: u32,
    is_sound: OnceLock<bool>,
}

impl Checked {
    fn read<'a>(&self, pack: &'a [u8]) -> &'a [u8] {
        let bytes = pack.get(self.range.clone()).unwrap_or_default();
        let is_sound = self.is_sound.get_or_init(|| crc32(bytes) == self.crc);
        if *is_sound { bytes } else { &[] }
    }
}

impl<B: AsRef<[u8]>> FaintStars<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(
            pack,
            &[
                MANIFEST,
                TILES,
                FAINT_STARS,
                STAR_NUMBERS,
                STAR_NUMBER_EXCEPTIONS,
            ],
        )?;
        read_sources(section(MANIFEST)?)?;
        let range = |kind| {
            let range = pack.subslice_range(section(kind)?);
            range.map(Range::from).ok_or(PackError::Truncated)
        };
        let mut rest = [
            range(FAINT_STARS)?,
            range(STAR_NUMBERS)?,
            range(STAR_NUMBER_EXCEPTIONS)?,
        ];
        let (records, remainder) = section(TILES)?.as_chunks::<TILE_LEN>();
        let bad = |reason| bad_section(TILES, reason);
        if !remainder.is_empty() || records.is_empty() {
            return Err(bad("length is not a whole number of records"));
        }
        let mut tiles = Vec::with_capacity(records.len());
        let mut blocks: Vec<Block> = Vec::with_capacity(records.len());
        let mut star_count = 0;
        for record in records {
            let (tile, block) = read_tile(record, star_count, &mut rest)
                .ok_or_else(|| bad("a value is out of range"))?;
            if blocks
                .last()
                .is_some_and(|last| last.number >= block.number)
            {
                return Err(bad("tiles are not in order"));
            }
            star_count += block.star_count;
            tiles.push(tile);
            blocks.push(block);
        }
        if !rest.iter().all(Range::is_empty) {
            return Err(bad("tiles do not divide the stars"));
        }
        drop(section);
        Ok(Self {
            bytes,
            tiles,
            blocks,
            star_count,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn star_count(&self) -> usize {
        self.star_count
    }

    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    pub fn stars_to(
        &self,
        tile: usize,
        limit_mag: f64,
    ) -> impl Iterator<Item = (usize, FaintStar)> {
        let tile = self.tiles.get(tile).zip(self.blocks.get(tile));
        tile.map(|(tile, block)| Stars {
            index: tile.first,
            limit_mag,
            records: self.records(block),
            plane: block.plane(tile),
        })
        .into_iter()
        .flatten()
    }

    pub fn star(&self, index: usize) -> Option<FaintStar> {
        let (tile, block) = self.tile_of(index)?;
        let record = self.records(block).nth(index - tile.first)?;
        Some(block.plane(tile).star(record))
    }

    pub fn designation(&self, index: usize) -> Option<Designation> {
        let (tile, block) = self.tile_of(index)?;
        let position = index - tile.first;
        let exceptions = || self.exceptions(&block.exceptions);
        let own = |values: Range<u32>| {
            let found = exceptions().find(|(at, value)| *at == position && values.contains(value));
            found.map(|(_, value)| value - values.start)
        };
        if let Some(hip) = own(0..PIXEL_EXCEPTION) {
            return Some(Designation::Hipparcos(hip));
        }
        let pixel = match own(PIXEL_EXCEPTION..TAIL_EXCEPTION) {
            Some(pixel) => pixel,
            None => pixel_in_tile(self.star(index)?.direction)?,
        };
        let hipparcos_before = exceptions()
            .filter(|&(at, value)| at < position && value < PIXEL_EXCEPTION)
            .count();
        let high_tail = own(TAIL_EXCEPTION..u32::MAX).unwrap_or(0);
        let tail = u64::from(high_tail) << block.tail_bits
            | self.tail(block, position.checked_sub(hipparcos_before)?)?;
        Some(Designation::GaiaDr3(
            u64::from(block.number) << 51
                | u64::from(pixel) << 35
                | (tail & 1) << 32
                | (tail >> 1) << 7,
        ))
    }

    pub fn find(&self, designation: Designation) -> Option<usize> {
        let id = match designation {
            Designation::Hipparcos(hip) if hip <= MAX_HIPPARCOS => return self.find_hipparcos(hip),
            Designation::GaiaDr3(id) => id,
            Designation::Hipparcos(_) | Designation::Tycho2 { .. } => return None,
        };
        let number = u16::try_from(id >> 51).ok()?;
        let tile = self
            .blocks
            .binary_search_by_key(&number, |block| block.number)
            .ok()?;
        let (first, block) = (self.tiles.get(tile)?.first, self.blocks.get(tile)?);
        let tail = (id >> 7 & 0x1FF_FFFF) << 1 | id >> 32 & 1;
        let low_tail = tail & low_bits(block.tail_bits);
        (0..block.star_count)
            .filter(|&slot| self.tail(block, slot) == Some(low_tail))
            .map(|slot| {
                self.exceptions(&block.exceptions)
                    .filter(|&(_, value)| value < PIXEL_EXCEPTION)
                    .fold(first + slot, |at, (hipparcos, _)| {
                        at + usize::from(first + hipparcos <= at)
                    })
            })
            .find(|&index| self.designation(index) == Some(designation))
    }

    fn find_hipparcos(&self, hip: u32) -> Option<usize> {
        let mut tiles = self.tiles.iter().zip(&self.blocks);
        tiles.find_map(|(tile, block)| {
            let mut exceptions = self.exceptions(&block.exceptions);
            let (position, _) = exceptions.find(|&(_, value)| value == hip)?;
            Some(tile.first + position)
        })
    }

    fn tile_of(&self, index: usize) -> Option<(&Tile, &Block)> {
        let tile = self.tiles.partition_point(|tile| tile.first <= index) - 1;
        self.tiles.get(tile).zip(self.blocks.get(tile))
    }

    fn records(&self, block: &Block) -> Records<'_> {
        let bytes = block.stars.read(self.bytes.as_ref());
        let words = bytes.as_chunks().0;
        let (words, rest) = words.split_at_checked(block.star_count).unwrap_or_default();
        let (marks, rest) = rest.split_at_checked(block.mark_count).unwrap_or_default();
        Records {
            words: words.iter(),
            marks: marks.iter(),
            speeds: rest.as_flattened().as_chunks().0.iter(),
            ones: 0,
            centimag: i32::from(block.brightest_centimag) - 64,
        }
    }

    fn exceptions(&self, range: &Range<usize>) -> impl Iterator<Item = (usize, u32)> {
        let bytes = self.bytes.as_ref().get(range.clone()).unwrap_or_default();
        let entries = bytes.as_chunks::<EXCEPTION_LEN>().0.iter();
        entries.filter_map(|entry| {
            let entry = u32::from_le_bytes(*entry);
            let position = usize::try_from(entry >> VALUE_BITS).ok()?;
            Some((position, entry & ((1 << VALUE_BITS) - 1)))
        })
    }

    fn tail(&self, block: &Block, slot: usize) -> Option<u64> {
        let words = block.numbers.read(self.bytes.as_ref()).as_chunks().0;
        let word = |at: usize| words.get(at).map(|word| u64::from_le_bytes(*word));
        let bit = slot * usize::try_from(block.tail_bits).ok()?;
        let (at, shift) = (bit / 64, bit % 64);
        let next = word(at + 1)
            .unwrap_or(0)
            .checked_shl(64 - u32::try_from(shift).ok()?);
        Some((word(at)? >> shift | next.unwrap_or(0)) & low_bits(block.tail_bits))
    }
}

struct Record {
    place: [i32; 2],
    motion: [i16; 2],
    colour: u8,
    centimag: i32,
}

struct Records<'a> {
    words: std::slice::Iter<'a, [u8; WORD_LEN]>,
    marks: std::slice::Iter<'a, [u8; WORD_LEN]>,
    speeds: std::slice::Iter<'a, [u8; 2]>,
    ones: u64,
    centimag: i32,
}

impl Iterator for Records<'_> {
    type Item = Record;

    fn next(&mut self) -> Option<Record> {
        while self.ones == 0 {
            self.ones = u64::from_le_bytes(*self.marks.next()?);
            self.centimag += 64;
        }
        let word = u64::from_le_bytes(*self.words.next()?);
        let centimag = self.centimag + i32::try_from(self.ones.trailing_zeros()).ok()?;
        self.ones &= self.ones - 1;
        self.centimag -= 1;
        let [a, b, c, d, e, across, along, colour] = word.to_le_bytes();
        let motion = if colour < IS_FAST {
            [across, along].map(|low| i16::from(i8::from_le_bytes([low])))
        } else {
            let [high_across, high_along] = *self.speeds.next()?;
            [[across, high_across], [along, high_along]].map(i16::from_le_bytes)
        };
        Some(Record {
            place: [
                i32::from_le_bytes([a, b, c, d]) << 12 >> 12,
                i32::from_le_bytes([b, c, d, e]) >> 12,
            ],
            motion,
            colour: colour & !IS_FAST,
            centimag,
        })
    }
}

struct Stars<'a> {
    index: usize,
    limit_mag: f64,
    plane: Plane,
    records: Records<'a>,
}

impl Iterator for Stars<'_> {
    type Item = (usize, FaintStar);

    fn next(&mut self) -> Option<(usize, FaintStar)> {
        let star = self.plane.star(self.records.next()?);
        self.index += 1;
        (star.v_mag <= self.limit_mag).then_some((self.index - 1, star))
    }

    fn fold<T, F: FnMut(T, Self::Item) -> T>(self, start: T, mut join: F) -> T {
        let mut total = start;
        for (index, record) in (self.index..).zip(self.records) {
            let star = self.plane.star(record);
            if star.v_mag > self.limit_mag {
                break;
            }
            total = join(total, (index, star));
        }
        total
    }
}

impl Block {
    fn plane(&self, tile: &Tile) -> Plane {
        Plane {
            centre: tile.centre,
            across: self.across,
            along: self.along,
        }
    }
}

struct Plane {
    centre: [f64; 3],
    across: [f64; 3],
    along: [f64; 3],
}

impl Plane {
    fn star(&self, record: Record) -> FaintStar {
        let sum = |[across, along]: [f64; 2]| {
            [0, 1, 2].map(|axis| across * self.across[axis] + along * self.along[axis])
        };
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let offset = sum(record.place.map(f64::from));
        let place = [0, 1, 2].map(|axis| self.centre[axis] + offset[axis]);
        let scale = 1.0 / dot(place, place).sqrt();
        let direction = place.map(|axis| axis * scale);
        let motion = sum(record
            .motion
            .map(|steps| f64::from(steps) / STEPS_PER_PLACE));
        let outward = dot(motion, direction);
        FaintStar {
            direction,
            motion_rad_per_year: [0, 1, 2]
                .map(|axis| scale * (motion[axis] - outward * direction[axis])),
            v_mag: f64::from(record.centimag) / 100.0,
            colour: record.colour,
        }
    }
}

fn low_bits(count: u32) -> u64 {
    (1 << count) - 1
}

fn pixel_in_tile([x, y, z]: [f64; 3]) -> Option<u32> {
    let quarter = (y.atan2(x) / FRAC_PI_2).rem_euclid(4.0);
    let from_pole = (3.0 * (1.0 - z.abs())).sqrt();
    let (right, up) = if from_pole < 1.0 {
        let middle = quarter.floor() + 0.5;
        let right = middle + (quarter - middle) * from_pole;
        (right, (1.0 - from_pole / 2.0).copysign(z))
    } else {
        (quarter, 0.75 * z)
    };
    let row = |side: f64| to_u32(((0.5 + right + side) * PIXELS_PER_FACE_SIDE).floor());
    let (rising, falling) = (row(up)?, !row(-up)?);
    Some((0..8).fold(0, |pixel, bit| {
        pixel | (rising >> bit & 1) << (2 * bit) | (falling >> bit & 1) << (2 * bit + 1)
    }))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a whole number that was checked to fit"
)]
fn to_u32(value: f64) -> Option<u32> {
    (0.0..=f64::from(u32::MAX))
        .contains(&value)
        .then_some(value as u32)
}

fn read_tile(
    record: &[u8; TILE_LEN],
    first: usize,
    rest: &mut [Range<usize>; 3],
) -> Option<(Tile, Block)> {
    let (words, _) = record.as_chunks::<4>();
    let (floats, rest_of_words) = words.split_first_chunk::<10>()?;
    let [cx, cy, cz, radius_rad, ax, ay, az, bx, by, bz] =
        floats.map(|value| f64::from(f32::from_le_bytes(value)));
    let [stars_crc, numbers_crc, count, mags, more, last] = *rest_of_words else {
        return None;
    };
    let pair = |[a, b, c, d]: [u8; 4]| [[a, b], [c, d]].map(u16::from_le_bytes);
    let [number, star_count] = pair(count);
    let [fast_count, exception_count] = pair(more).map(usize::from);
    let [tail_bits, number_words] = pair(last);
    let [brightest, faintest] = [[mags[0], mags[1]], [mags[2], mags[3]]].map(i16::from_le_bytes);
    let (star_count, tail_bits) = (usize::from(star_count), u32::from(tail_bits));
    let steps = [ax, ay, az, bx, by, bz];
    if !steps.iter().all(|step| step.abs() < LARGEST_STEP)
        || !(1..=MOST_STARS_IN_TILE).contains(&star_count)
        || tail_bits > MOST_TAIL_BITS
        || number >= TILE_COUNT
    {
        return None;
    }
    let mag_count = usize::try_from(i32::from(faintest) - i32::from(brightest)).ok()?;
    let mark_count = (star_count + mag_count).div_ceil(64);
    let mut take = |part: usize, length: usize, crc: [u8; 4]| {
        let rest = rest.get_mut(part)?;
        let end = rest
            .start
            .checked_add(length)
            .filter(|end| *end <= rest.end)?;
        let range = rest.start..end;
        rest.start = end;
        Some(Checked {
            range,
            crc: u32::from_le_bytes(crc),
            is_sound: OnceLock::new(),
        })
    };
    let star_words = star_count + mark_count + (2 * fast_count).div_ceil(WORD_LEN);
    let block = Block {
        across: [ax, ay, az],
        along: [bx, by, bz],
        brightest_centimag: brightest,
        number,
        tail_bits,
        star_count,
        mark_count,
        stars: take(0, star_words * WORD_LEN, stars_crc)?,
        numbers: take(1, usize::from(number_words) * WORD_LEN, numbers_crc)?,
        exceptions: take(2, exception_count * EXCEPTION_LEN, [0; 4])?.range,
    };
    Some((Tile::new([cx, cy, cz], radius_rad, first)?, block))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{assert_near, resealed, section_patched};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-faint-stars.syzp");
    const TILE_ENTRY: usize = 1;
    const STARS_ENTRY: usize = 2;
    const NUMBERS_ENTRY: usize = 3;
    const EXCEPTIONS_ENTRY: usize = 4;
    const PLACE_TOLERANCE_DEG: f64 = 5e-6;
    const RAD_PER_MAS: f64 = std::f64::consts::PI / 648_000_000.0;

    fn stars<B: AsRef<[u8]>>(faint: &FaintStars<B>, limit_mag: f64) -> Vec<(usize, FaintStar)> {
        let tiles = 0..=faint.tiles().len();
        tiles
            .flat_map(|tile| faint.stars_to(tile, limit_mag))
            .collect()
    }

    #[test]
    fn reads_the_golden_faint_stars() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        assert_eq!(faint.star_count(), 5);
        let firsts: Vec<usize> = faint.tiles().iter().map(|tile| tile.first).collect();
        assert_eq!(firsts, [0, 3]);
        let all = stars(&faint, 99.0);
        let expected = [
            (61.0, 21.0, -20.0, 30.0, 8.5, None),
            (67.0, 20.0, 0.0, 0.0, 10.25, Some(1.5)),
            (60.0, 20.0, 0.0, 0.0, 12.0, Some(0.64)),
            (269.45, 4.74, -801.551, 10_362.394, 9.54, Some(1.58)),
            (270.0, 5.0, 0.0, 0.0, 11.0, Some(0.0)),
        ];
        assert_eq!(all.len(), expected.len());
        for (at, (index, star)) in all.into_iter().enumerate() {
            let (ra_deg, dec_deg, pm_ra, pm_dec, v_mag, b_v_mag) = expected[at];
            let (sin_ra, cos_ra) = f64::to_radians(ra_deg).sin_cos();
            let (sin_dec, cos_dec) = f64::to_radians(dec_deg).sin_cos();
            let place = [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec];
            let east = [-sin_ra, cos_ra, 0.0];
            let north = [-sin_dec * cos_ra, -sin_dec * sin_ra, cos_dec];
            for axis in 0..3 {
                let motion = (pm_ra * east[axis] + pm_dec * north[axis]) * RAD_PER_MAS;
                let tolerance = PLACE_TOLERANCE_DEG.to_radians();
                assert_near(star.direction[axis], place[axis], tolerance);
                assert_near(star.motion_rad_per_year[axis], motion, 0.5 * RAD_PER_MAS);
            }
            assert_near(star.v_mag, v_mag, 1e-9);
            match (FaintStar::b_v_mag(star.colour), b_v_mag) {
                (Some(actual), Some(expected)) => assert_near(actual, expected, 1e-9),
                (actual, expected) => assert_eq!(actual, expected),
            }
            assert_eq!(index, at);
            assert_eq!(faint.star(index), Some(star));
        }
        assert_eq!(faint.star(5), None);
    }

    #[test]
    fn a_tile_holds_its_stars() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        for (tile, place) in faint.tiles().iter().enumerate() {
            assert_near(place.centre.map(|axis| axis * axis).iter().sum(), 1.0, 1e-6);
            for (_, star) in faint.stars_to(tile, 99.0) {
                let apart: f64 = (0..3)
                    .map(|axis| place.centre[axis] * star.direction[axis])
                    .sum();
                assert!(apart.acos() < place.radius_rad, "{tile}");
            }
        }
    }

    #[test]
    fn stars_to_stops_at_the_limit() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        let indices = |tile, limit_mag| {
            let (mut stepped, mut folded) = (vec![], vec![]);
            for star in faint.stars_to(tile, limit_mag) {
                stepped.push(star);
            }
            faint
                .stars_to(tile, limit_mag)
                .for_each(|star| folded.push(star));
            assert_eq!(stepped, folded);
            stepped.iter().map(|star| star.0).collect::<Vec<_>>()
        };
        assert_eq!(indices(0, 8.0), []);
        assert_eq!(indices(0, 10.25), [0, 1]);
        assert_eq!(indices(1, 9.6), [3]);
        assert_eq!(indices(2, 99.0), []);
    }

    #[test]
    fn finds_by_hip_and_gaia_number() {
        let faint = FaintStars::open(GOLDEN).unwrap();
        for (index, designation) in [
            (0, Designation::GaiaDr3(5 << 51 | 1 << 32 | 7 << 7)),
            (1, Designation::GaiaDr3(5 << 51 | 9 << 32 | 123_456 << 7)),
            (2, Designation::GaiaDr3(5 << 51 | 31_249 << 35)),
            (3, Designation::Hipparcos(87_937)),
            (4, Designation::Hipparcos(4)),
        ] {
            assert_eq!(faint.find(designation), Some(index));
            assert_eq!(faint.designation(index), Some(designation));
        }
        for missing in [
            Designation::Hipparcos(5),
            Designation::Hipparcos(0),
            Designation::Hipparcos(PIXEL_EXCEPTION + 1),
            Designation::GaiaDr3(87_937),
            Designation::GaiaDr3(5 << 51 | 31_249 << 35 | 1),
            Designation::GaiaDr3(5 << 51 | 31_250 << 35),
            Designation::GaiaDr3(6 << 51),
            Designation::GaiaDr3(u64::MAX),
        ] {
            assert_eq!(faint.find(missing), None, "{missing:?}");
        }
        assert_eq!(faint.designation(5), None);
    }

    #[test]
    fn cut_off_packs_are_refused() {
        for length in 0..GOLDEN.len() {
            assert!(FaintStars::open(&GOLDEN[..length]).is_err(), "{length}");
        }
    }

    fn section_range(entry: usize) -> Range<usize> {
        let read = |at: usize| {
            let bytes = GOLDEN[32 + 24 * entry + at..].first_chunk().unwrap();
            usize::try_from(u64::from_le_bytes(*bytes)).unwrap()
        };
        read(8)..read(8) + read(16)
    }

    #[test]
    fn a_damaged_tile_counts_as_empty() {
        let whole = FaintStars::open(GOLDEN).unwrap();
        let first_tile = whole.blocks[0].stars.range.clone();
        for index in section_range(STARS_ENTRY) {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0x10;
            let faint = FaintStars::open(pack).unwrap();
            let is_first = first_tile.contains(&index);
            let left = if is_first { 3..5 } else { 0..3 };
            let indices: Vec<usize> = stars(&faint, 99.0).iter().map(|star| star.0).collect();
            assert_eq!(indices, left.collect::<Vec<_>>(), "{index}");
            assert_eq!(faint.star(0).is_none(), is_first);
        }
        for index in section_range(NUMBERS_ENTRY) {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0x10;
            let faint = FaintStars::open(pack).unwrap();
            assert_eq!(faint.designation(1), None, "{index}");
            assert_eq!(faint.find(Designation::Hipparcos(4)), Some(4));
        }
    }

    fn resealed_tiles(mut pack: Vec<u8>) -> Vec<u8> {
        let tiles = section_range(TILE_ENTRY);
        let whole = FaintStars::open(GOLDEN).unwrap();
        for (tile, block) in whole.blocks.iter().enumerate() {
            for (part, at) in [(&block.stars, 40), (&block.numbers, 44)] {
                let crc = crc32(&pack[part.range.clone()]).to_le_bytes();
                let at = tiles.start + tile * TILE_LEN + at;
                pack[at..at + 4].copy_from_slice(&crc);
            }
        }
        resealed(resealed(pack, TILE_ENTRY), EXCEPTIONS_ENTRY)
    }

    #[test]
    fn flipped_bytes_never_panic() {
        let mut opened = 0;
        for index in 0..GOLDEN.len() {
            for flip in [0x01, 0x80, 0xFF] {
                let mut pack = GOLDEN.to_vec();
                pack[index] ^= flip;
                let is_header = index < section_range(TILE_ENTRY).start;
                let packs = if is_header {
                    vec![pack]
                } else {
                    vec![resealed(pack.clone(), TILE_ENTRY), resealed_tiles(pack)]
                };
                for pack in packs {
                    let Ok(faint) = FaintStars::open(pack) else {
                        continue;
                    };
                    opened += 1;
                    for (index, star) in stars(&faint, 99.0) {
                        let length: f64 = star.direction.iter().map(|axis| axis * axis).sum();
                        assert_near(length, 1.0, 1e-9);
                        assert!(
                            star.motion_rad_per_year
                                .iter()
                                .all(|axis| axis.abs() < 1e-2)
                        );
                        assert_eq!(faint.star(index), Some(star));
                    }
                    for index in 0..=faint.star_count() {
                        if let Some(designation) = faint.designation(index) {
                            faint.find(designation);
                        }
                    }
                }
            }
        }
        assert!(opened > 500, "{opened}");
    }

    #[test]
    fn values_out_of_range_are_refused() {
        let nan = f32::NAN.to_le_bytes();
        for (offset, bytes) in [
            (0, &nan[..]),
            (12, &nan[..]),
            (12, &(-1.0_f32).to_le_bytes()[..]),
            (16, &nan[..]),
            (28, &0.1_f32.to_le_bytes()[..]),
            (48, &9_u16.to_le_bytes()[..]),
            (48, &TILE_COUNT.to_le_bytes()[..]),
            (50, &0_u16.to_le_bytes()[..]),
            (50, &2_u16.to_le_bytes()[..]),
            (50, &u16::MAX.to_le_bytes()[..]),
            (54, &0_i16.to_le_bytes()[..]),
            (56, &u16::MAX.to_le_bytes()[..]),
            (58, &u16::MAX.to_le_bytes()[..]),
            (58, &0_u16.to_le_bytes()[..]),
            (60, &27_u16.to_le_bytes()[..]),
            (62, &0_u16.to_le_bytes()[..]),
        ] {
            let result = FaintStars::open(section_patched(GOLDEN, TILE_ENTRY, offset, bytes));
            assert!(
                matches!(result, Err(PackError::BadSection { .. })),
                "{offset}"
            );
        }
    }

    #[test]
    fn more_exceptions_than_stars_are_refused() {
        let end = section_range(EXCEPTIONS_ENTRY).len();
        let pack = section_patched(
            GOLDEN,
            EXCEPTIONS_ENTRY,
            end - EXCEPTION_LEN,
            &4_u32.to_le_bytes(),
        );
        let faint = FaintStars::open(pack).unwrap();
        assert_eq!(faint.designation(4), None);
        assert_eq!(faint.find(Designation::Hipparcos(4)), Some(3));
    }
}
