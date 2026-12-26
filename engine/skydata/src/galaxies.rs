use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Range;
use std::slice::ChunksExact;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::deep_sky::RAD_PER_SIZE_UNIT;
use crate::prefix_codes::{BITS, Bits, PrefixCode, kept_symbol};
use crate::{
    DeepSkyKind, DeepSkyObject, GALAXIES, GALAXY_NUMBERS, MANIFEST, MAX_NAME_LEN, Magnitude,
    PackError, bad_section, crc32, field, read_sources, sections,
};

const GALAXY_TILES: u32 = 29;
const GALAXY_NAME_STYLES: u32 = 32;
const GALAXY_CODES: u32 = 34;
const TILE_LEN: usize = 28;
const MAX_BANDS: usize = 1_000;
const RA_CELLS_PER_S: u64 = 200;
const DEC_CELLS_PER_ARCSEC: u64 = 20;
const RA_CELLS: u64 = 86_400 * RA_CELLS_PER_S;
const DEC_CELLS: u64 = 648_000 * DEC_CELLS_PER_ARCSEC;
const EQUATOR: u64 = DEC_CELLS / 2;
const RAD_PER_RA_CELL: f64 = TAU / 17_280_000.0;
const RAD_PER_DEC_CELL: f64 = PI / 12_960_000.0;
const FARTHEST_NAME_CELLS: u64 = 2_000;
const MAGNITUDE_CODES: usize = 6;
const SIZE_CODES: usize = 25;
const PREVIOUS_SIZE: usize = MAGNITUDE_CODES;
const MINOR_SIZE: usize = PREVIOUS_SIZE + SIZE_CODES;
const NAME_APART: [usize; 2] = [MINOR_SIZE + SIZE_CODES, MINOR_SIZE + SIZE_CODES + KINDS];
const CODES: usize = NAME_APART[1] + KINDS;
const SHORT_ANGLES: u64 = 256 - 180;
const KINDS: usize = 16;
const OTHER_KIND: usize = KINDS - 1;
const KIND_CODE_LEN: usize = KINDS / 2;
const STYLE_BITS: u32 = 11;
const EXACT: u16 = 1 << 15;
const NO_KIND: u16 = u16::MAX;
const SHORT_NUMBER_DIGITS: usize = 7;
const LONG_NUMBER_DIGITS: usize = 15;
const SHORT_NUMBER_LEN: usize = 3;
const LONG_NUMBER_LEN: usize = 7;
const DIGIT: char = '#';
const SIGN: char = '±';

#[derive(Debug)]
pub struct Galaxies<B> {
    bytes: B,
    credits: Vec<(Box<str>, Box<str>)>,
    bands: Vec<Band>,
    tiles: Range<usize>,
    galaxies: Range<usize>,
    numbers: Range<usize>,
    styles: Range<usize>,
    style_forms: Vec<Form>,
    codes: Vec<PrefixCode>,
    kinds: Vec<u16>,
    sound: Vec<AtomicU32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GalaxyPlace {
    pub index: usize,
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub v_mag: f64,
}

#[derive(Clone, Copy, Debug)]
struct Band {
    columns: u64,
    first_tile: usize,
    place_bits: u32,
}

#[derive(Clone, Copy, Debug)]
struct Tile {
    first: usize,
    start: usize,
    shorts: usize,
    longs: usize,
    crc: u32,
    brightest: i32,
    span: usize,
    names_at: usize,
}

#[derive(Clone, Copy, Debug)]
struct OpenTile<'a> {
    tile: Tile,
    bytes: &'a [u8],
    count: usize,
    corner: [u64; 2],
    height: u64,
    place_bits: u32,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    index: usize,
    ra: u64,
    dec: u64,
    magnitude: i32,
}

#[derive(Clone, Copy, Debug)]
struct Patch {
    ra: u64,
    ra_cells: u64,
    dec: [u64; 2],
}

#[derive(Clone, Copy, Debug)]
struct Layout {
    ra_parts: u64,
    dec_parts: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Place,
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    Apart([i64; 2]),
    Number(usize),
}

impl<B: AsRef<[u8]>> Galaxies<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(
            pack,
            &[
                MANIFEST,
                GALAXY_TILES,
                GALAXY_CODES,
                GALAXY_NAME_STYLES,
                GALAXY_NUMBERS,
                GALAXIES,
            ],
        )?;
        let credits = read_sources(section(MANIFEST)?)?
            .iter()
            .map(|source| (source.title.into(), source.credit.into()))
            .collect();
        let (bands, tiles) = read_bands(section(GALAXY_TILES)?)?;
        let style_forms = read_styles(section(GALAXY_NAME_STYLES)?)?;
        let (kinds, codes) = read_codes(section(GALAXY_CODES)?, style_forms.len())
            .ok_or_else(|| bad_section(GALAXY_CODES, "a code is cut off or out of range"))?;
        let (numbers, galaxies) = (section(GALAXY_NUMBERS)?, section(GALAXIES)?);
        if !are_tiles_in_order(&bands, tiles, numbers.len(), galaxies.len()) {
            return Err(bad_section(
                GALAXY_TILES,
                "tiles do not divide the galaxies",
            ));
        }
        let range = |section: &[u8]| {
            let range = pack.subslice_range(section).ok_or(PackError::Truncated)?;
            Ok::<Range<usize>, PackError>(range.into())
        };
        let sound = (0..tiles.len().div_ceil(32)).map(|_| AtomicU32::new(0));
        let (sound, tiles) = (sound.collect(), range(tiles.as_flattened())?);
        let (galaxies, numbers) = (range(galaxies)?, range(numbers)?);
        let styles = range(section(GALAXY_NAME_STYLES)?)?;
        drop(section);
        Ok(Self {
            credits,
            bands,
            tiles,
            galaxies,
            numbers,
            styles,
            style_forms,
            codes,
            kinds,
            sound,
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
        let last = self.tiles().last().and_then(read_tile);
        last.map_or(0, |tile| tile.first)
    }

    pub fn places_around(
        &self,
        centre: [f64; 3],
        reach_rad: f64,
        limit_mag: f64,
    ) -> impl Iterator<Item = GalaxyPlace> {
        let patch = Patch::around(centre, reach_rad);
        self.tiles_in(patch)
            .flat_map(move |tile| tile.rows_to(limit_mag))
            .filter(move |row| patch.holds(row))
            .map(|row| row.place())
    }

    pub fn galaxies_around(
        &self,
        centre: [f64; 3],
        reach_rad: f64,
        limit_mag: f64,
    ) -> impl Iterator<Item = DeepSkyObject> {
        let patch = Patch::around(centre, reach_rad);
        self.tiles_in(patch)
            .flat_map(move |tile| self.objects(tile, limit_mag))
            .filter(move |(row, _)| patch.holds(row))
            .map(|(_, object)| object)
    }

    pub fn place(&self, index: usize) -> Option<GalaxyPlace> {
        let tile = self.tile_of(index)?;
        let row = tile.rows().nth(index - tile.tile.first)?;
        Some(row.place())
    }

    pub fn galaxy(&self, index: usize) -> Option<DeepSkyObject> {
        let tile = self.tile_of(index)?;
        let (_, object) = self
            .objects(tile, f64::INFINITY)
            .nth(index - tile.tile.first)?;
        Some(object)
    }

    pub fn name(&self, index: usize) -> Option<String> {
        let tile = self.tile_of(index)?;
        let row = index - tile.tile.first;
        let (style, detail) = self.names(tile).nth(row)?;
        let text = self.styles().nth(style)?;
        match detail {
            Detail::Apart(apart) => {
                let layout = Layout::of(text)?;
                Some(layout.fill(text, &tile.rows().nth(row)?, apart))
            }
            Detail::Number(rank) => {
                let number = self.numbers(*self.style_forms.get(style)?).nth(rank)?;
                Some(filled(text, read_number(number), SIGN))
            }
        }
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        let name: String = folded(name).collect();
        (0..)
            .zip(self.styles().zip(&self.style_forms))
            .filter_map(|(style, (text, form))| {
                let (digits, is_south) = digits_in(text, &name)?;
                match form {
                    Form::Place => self.find_place(Layout::of(text)?, digits, is_south, &name),
                    Form::Short | Form::Long => {
                        let number = if text.contains(DIGIT) {
                            digits
                        } else {
                            u64::try_from(style).ok()?
                        };
                        self.find_number(style, *form, number)
                    }
                }
            })
            .min()
    }

    fn find_place(&self, layout: Layout, digits: u64, is_south: bool, name: &str) -> Option<usize> {
        let patch = layout.patch(digits, is_south)?;
        self.tiles_in(patch)
            .flat_map(|tile| tile.rows())
            .filter(|row| patch.holds(row))
            .find(|row| {
                self.name(row.index)
                    .is_some_and(|each| folded(&each).eq(name.chars()))
            })
            .map(|row| row.index)
    }

    fn find_number(&self, style: usize, form: Form, number: u64) -> Option<usize> {
        self.numbers(form)
            .enumerate()
            .filter(|(_, each)| read_number(each) == number)
            .find_map(|(rank, _)| {
                let tile = self.last_tile(|tile| tile.rank(form) <= rank)?;
                let row = self
                    .names(tile)
                    .position(|name| name == (style, Detail::Number(rank)))?;
                Some(tile.tile.first + row)
            })
    }

    fn numbers(&self, form: Form) -> ChunksExact<'_, u8> {
        let numbers = self.bytes.as_ref().get(self.numbers.clone());
        let numbers = numbers.unwrap_or_default();
        let last = self.tiles().last().and_then(read_tile);
        let (shorts, longs) = last
            .filter(|tile| self.is_sound(self.tiles().len() - 1, tile.crc, numbers))
            .and_then(|tile| numbers.split_at_checked(tile.shorts * SHORT_NUMBER_LEN))
            .unwrap_or_default();
        match form {
            Form::Short => shorts.chunks_exact(SHORT_NUMBER_LEN),
            Form::Place | Form::Long => longs.chunks_exact(LONG_NUMBER_LEN),
        }
    }

    fn styles(&self) -> impl Iterator<Item = &str> {
        let styles = self.bytes.as_ref().get(self.styles.clone());
        let styles = std::str::from_utf8(styles.unwrap_or_default());
        styles.unwrap_or_default().split('\n')
    }

    fn tiles(&self) -> &[[u8; TILE_LEN]] {
        let tiles = self.bytes.as_ref().get(self.tiles.clone());
        tiles.unwrap_or_default().as_chunks().0
    }

    fn tiles_in(&self, patch: Patch) -> impl Iterator<Item = OpenTile<'_>> {
        let [from, to] = patch
            .dec
            .map(|dec| band_at(dec, self.bands.len()).unwrap_or(0));
        self.bands
            .iter()
            .take(to + 1)
            .skip(from)
            .flat_map(move |band| {
                let column = |ra: u64| ra * band.columns / RA_CELLS;
                let first = column(patch.ra);
                let last = column(patch.ra + patch.ra_cells).min(first + band.columns - 1);
                (first..=last).filter_map(|column| {
                    let column = usize::try_from(column % band.columns).ok()?;
                    self.tile(band.first_tile + column)
                })
            })
    }

    fn tile_of(&self, index: usize) -> Option<OpenTile<'_>> {
        self.last_tile(|tile| tile.first <= index)
    }

    fn last_tile(&self, is_before: impl Fn(Tile) -> bool) -> Option<OpenTile<'_>> {
        let after = self
            .tiles()
            .partition_point(|record| read_tile(record).is_some_and(&is_before));
        self.tile(after.checked_sub(1)?)
    }

    fn tile(&self, number: usize) -> Option<OpenTile<'_>> {
        let [tile, next] = self.tiles().get(number..number + 2)? else {
            return None;
        };
        let (tile, next) = (read_tile(tile)?, read_tile(next)?);
        let bytes = self.bytes.as_ref().get(self.galaxies.clone())?;
        if !self.is_sound(number, tile.crc, bytes.get(tile.start..next.start)?) {
            return None;
        }
        let after = self.bands.partition_point(|band| band.first_tile <= number);
        let row = after.checked_sub(1)?;
        let band = self.bands.get(row)?;
        let column = u64::try_from(number - band.first_tile).ok()?;
        let (row, bands) = (
            u64::try_from(row).ok()?,
            u64::try_from(self.bands.len()).ok()?,
        );
        Some(OpenTile {
            tile,
            bytes: bytes.get(tile.start..)?,
            count: next.first - tile.first,
            corner: [
                (column * RA_CELLS).div_ceil(band.columns),
                (row * DEC_CELLS).div_ceil(bands),
            ],
            height: DEC_CELLS.div_ceil(bands),
            place_bits: band.place_bits,
        })
    }

    fn is_sound(&self, part: usize, crc: u32, bytes: &[u8]) -> bool {
        let Some(sound) = self.sound.get(part / 32) else {
            return false;
        };
        let bit = 1 << (part % 32);
        if sound.load(Ordering::Relaxed) & bit == 0 {
            if crc32(bytes) != crc {
                return false;
            }
            sound.fetch_or(bit, Ordering::Relaxed);
        }
        true
    }

    fn read(&self, code: usize, bits: &mut Bits) -> u32 {
        self.codes.get(code).map_or(0, |code| code.value(bits))
    }

    fn objects<'a>(
        &'a self,
        tile: OpenTile<'a>,
        limit_mag: f64,
    ) -> impl Iterator<Item = (Row, DeepSkyObject)> {
        let mut at = tile.sizes_at();
        let mut previous = (i32::MIN, 0);
        tile.rows_to(limit_mag).map(move |row| {
            let mut bits = Bits::at(tile.bytes, at);
            let major = if previous.0 == row.magnitude {
                let code = PREVIOUS_SIZE + size_code(previous.1);
                previous.1.saturating_sub(self.read(code, &mut bits))
            } else {
                self.read(magnitude_code(row.magnitude), &mut bits)
            };
            previous = (row.magnitude, major);
            let minor = if major == 0 {
                0
            } else {
                major.saturating_sub(self.read(MINOR_SIZE + size_code(major), &mut bits))
            };
            let angle = (minor != major).then(|| read_angle(&mut bits));
            at += bits.used();
            (row, row.object(major, minor, angle))
        })
    }

    fn names(&self, tile: OpenTile<'_>) -> impl Iterator<Item = (usize, Detail)> {
        let mut at = 8 * (tile.tile.names_at + KIND_CODE_LEN);
        let lengths = tile.bytes.get(tile.tile.names_at..at / 8);
        let kinds = lengths.and_then(PrefixCode::new);
        let mut ranks = [tile.tile.shorts, tile.tile.longs];
        (0..tile.count).map_while(move |_| {
            let mut bits = Bits::at(tile.bytes, at);
            let kind = kinds.as_ref()?.symbol(&mut bits);
            let style = match self.kinds.get(kind) {
                Some(&style) => style,
                None => u16::try_from(bits.take(STYLE_BITS)).ok()?,
            };
            at += bits.used();
            let is_exact = style & EXACT != 0;
            let style = usize::from(style & !EXACT);
            let detail = match self.style_forms.get(style)? {
                Form::Place if is_exact => Detail::Apart([0; 2]),
                Form::Place => Detail::Apart(NAME_APART.map(|codes| {
                    let mut bits = Bits::at(tile.bytes, at);
                    let zigzag = i64::from(self.read(codes + kind, &mut bits));
                    at += bits.used();
                    (zigzag >> 1) ^ -(zigzag & 1)
                })),
                form => {
                    let rank = &mut ranks[usize::from(*form == Form::Long)];
                    *rank += 1;
                    Detail::Number(*rank - 1)
                }
            };
            Some((style, detail))
        })
    }
}

impl Tile {
    fn rank(&self, form: Form) -> usize {
        match form {
            Form::Short => self.shorts,
            Form::Place | Form::Long => self.longs,
        }
    }
}

impl<'a> OpenTile<'a> {
    fn places_at(&self) -> usize {
        self.count + self.tile.span
    }

    fn sizes_at(&self) -> usize {
        self.places_at() + self.count * self.place_bits as usize
    }

    fn rows(self) -> impl Iterator<Item = Row> + use<'a> {
        let mut at = 0;
        let mut magnitude = self.tile.brightest;
        (0..self.count).map_while(move |row| {
            loop {
                let zeros = Bits::at(self.bytes, at).zeros();
                at += zeros as usize;
                magnitude += zeros.cast_signed();
                if zeros < BITS {
                    break;
                }
                if at > self.places_at() {
                    return None;
                }
            }
            at += 1;
            let place_at = self.places_at() + row * self.place_bits as usize;
            let place = Bits::at(self.bytes, place_at).take(self.place_bits);
            Some(Row {
                index: self.tile.first + row,
                ra: self.corner[0] + place / self.height,
                dec: self.corner[1] + place % self.height,
                magnitude,
            })
        })
    }

    fn rows_to(self, limit_mag: f64) -> impl Iterator<Item = Row> + use<'a> {
        self.rows().take_while(move |row| row.v_mag() <= limit_mag)
    }
}

impl Row {
    fn v_mag(&self) -> f64 {
        f64::from(self.magnitude) / 100.0
    }

    fn place(&self) -> GalaxyPlace {
        GalaxyPlace {
            index: self.index,
            ra_rad: (self.ra as f64 + 0.5) * RAD_PER_RA_CELL,
            dec_rad: (self.dec as f64 + 0.5) * RAD_PER_DEC_CELL - FRAC_PI_2,
            v_mag: self.v_mag(),
        }
    }

    fn object(&self, major: u32, minor: u32, angle_deg: Option<u32>) -> DeepSkyObject {
        let size = |units: u32| (units != 0).then(|| f64::from(units) * RAD_PER_SIZE_UNIT);
        let place = self.place();
        DeepSkyObject {
            ra_rad: place.ra_rad,
            dec_rad: place.dec_rad,
            kind: DeepSkyKind::Galaxy,
            major_rad: size(major),
            minor_rad: size(minor),
            position_angle_rad: angle_deg.map(|angle| f64::from(angle).to_radians()),
            magnitude: Some(Magnitude::Visual(place.v_mag)),
            display_mag: place.v_mag,
        }
    }
}

impl Patch {
    fn around([x, y, z]: [f64; 3], reach_rad: f64) -> Self {
        let (ra_rad, dec_rad) = (y.atan2(x), z.clamp(-1.0, 1.0).asin());
        let half_rad = if dec_rad.abs() + reach_rad < FRAC_PI_2 {
            (reach_rad.sin() / dec_rad.cos()).min(1.0).asin()
        } else {
            PI
        };
        let dec = [dec_rad - reach_rad, dec_rad + reach_rad]
            .map(|dec_rad| cell((dec_rad + FRAC_PI_2) / RAD_PER_DEC_CELL, DEC_CELLS));
        Self {
            ra: cell(
                (ra_rad - half_rad).rem_euclid(TAU) / RAD_PER_RA_CELL,
                RA_CELLS,
            ),
            ra_cells: cell(2.0 * half_rad / RAD_PER_RA_CELL + 1.0, RA_CELLS),
            dec,
        }
    }

    fn holds(&self, row: &Row) -> bool {
        let before = if row.ra < self.ra { RA_CELLS } else { 0 };
        row.ra + before - self.ra <= self.ra_cells && (self.dec[0]..=self.dec[1]).contains(&row.dec)
    }
}

impl Layout {
    fn of(text: &str) -> Option<Self> {
        let (ra, dec) = text.split_once(SIGN)?;
        let parts = |text: &str, most: u32| {
            let fraction_digits = text.matches(DIGIT).count().checked_sub(6)?;
            let fraction_digits = u32::try_from(fraction_digits).ok()?;
            (fraction_digits <= most).then(|| 10_u64.pow(fraction_digits))
        };
        Some(Self {
            ra_parts: parts(ra, 2)?,
            dec_parts: parts(dec, 1)?,
        })
    }

    fn cells(self) -> [u64; 2] {
        [
            RA_CELLS_PER_S / self.ra_parts,
            DEC_CELLS_PER_ARCSEC / self.dec_parts,
        ]
    }

    fn fill(self, text: &str, row: &Row, apart: [i64; 2]) -> String {
        let [ra_cells, dec_cells] = self.cells();
        let is_south = row.dec < EQUATOR;
        let from_equator = if is_south {
            EQUATOR - 1 - row.dec
        } else {
            row.dec - EQUATOR
        };
        let ra = (row.ra + ra_cells / 2) / ra_cells + RA_CELLS / ra_cells;
        let dec = (from_equator + dec_cells / 2) / dec_cells;
        let ra = ra.saturating_add_signed(apart[0]) % (RA_CELLS / ra_cells);
        let dec = dec.saturating_add_signed(apart[1]);
        let digits = to_sexagesimal(ra, self.ra_parts) * self.dec_parts * 1_000_000
            + to_sexagesimal(dec, self.dec_parts);
        filled(text, digits, if is_south { '-' } else { '+' })
    }

    fn patch(self, digits: u64, is_south: bool) -> Option<Patch> {
        let [ra_cells, dec_cells] = self.cells();
        let dec_end = self.dec_parts * 1_000_000;
        let ra = ra_cells * from_sexagesimal(digits / dec_end, self.ra_parts, 24)?;
        let from_equator = dec_cells * from_sexagesimal(digits % dec_end, self.dec_parts, 90)?;
        let dec = if is_south {
            EQUATOR - 1 - from_equator
        } else {
            EQUATOR + from_equator
        };
        let reach = FARTHEST_NAME_CELLS + RA_CELLS_PER_S;
        Some(Patch {
            ra: (ra + RA_CELLS - reach) % RA_CELLS,
            ra_cells: 2 * reach,
            dec: [dec.saturating_sub(reach), (dec + reach).min(DEC_CELLS - 1)],
        })
    }
}

fn to_sexagesimal(number: u64, parts: u64) -> u64 {
    let seconds = number / parts;
    let whole = (seconds / 3_600 * 100 + seconds / 60 % 60) * 100 + seconds % 60;
    whole * parts + number % parts
}

fn from_sexagesimal(digits: u64, parts: u64, first_end: u64) -> Option<u64> {
    let whole = digits / parts;
    let (first, minutes, seconds) = (whole / 10_000, whole / 100 % 100, whole % 100);
    (first < first_end && minutes < 60 && seconds < 60)
        .then_some(((first * 60 + minutes) * 60 + seconds) * parts + digits % parts)
}

fn filled(text: &str, digits: u64, sign: char) -> String {
    let width = text.matches(DIGIT).count();
    let digits = format!("{digits:0width$}");
    let mut digits = digits.chars();
    let fill = |each| match each {
        DIGIT => digits.next().unwrap_or(DIGIT),
        SIGN => sign,
        _ => each,
    };
    text.chars().map(fill).collect()
}

fn folded(name: &str) -> impl Iterator<Item = char> {
    name.chars()
        .filter(|each| !each.is_whitespace())
        .map(|each| each.to_ascii_uppercase())
}

fn digits_in(text: &str, name: &str) -> Option<(u64, bool)> {
    let mut name = name.chars();
    let (mut digits, mut is_south) = (0, false);
    for each in folded(text) {
        let given = name.next()?;
        match (each, given) {
            (DIGIT, _) => digits = 10 * digits + u64::from(given.to_digit(10)?),
            (SIGN, '+' | '-') => is_south = given == '-',
            _ if each == given => {}
            _ => return None,
        }
    }
    name.next().is_none().then_some((digits, is_south))
}

fn cell(cells: f64, end: u64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is clamped to the cells there are"
    )]
    let cell = cells.clamp(0.0, (end - 1) as f64) as u64;
    cell
}

fn band_at(dec: u64, bands: usize) -> Option<usize> {
    usize::try_from(dec * u64::try_from(bands).ok()? / DEC_CELLS).ok()
}

fn magnitude_code(magnitude: i32) -> usize {
    usize::try_from(magnitude / 100 - 12)
        .unwrap_or(0)
        .min(MAGNITUDE_CODES - 1)
}

fn size_code(size: u32) -> usize {
    kept_symbol(size).min(SIZE_CODES - 1)
}

fn read_number(bytes: &[u8]) -> u64 {
    let bytes = bytes.iter().rev();
    bytes.fold(0, |number, byte| number << 8 | u64::from(*byte))
}

fn read_angle(bits: &mut Bits) -> u32 {
    let mut angle = bits.take(7);
    if angle >= SHORT_ANGLES {
        angle = 2 * angle + bits.take(1) - SHORT_ANGLES;
    }
    u32::try_from(angle).unwrap_or(0)
}

fn read_tile(record: &[u8; TILE_LEN]) -> Option<Tile> {
    let [first, start, shorts, longs, crc, light, names] = *record.as_chunks::<4>().0 else {
        return None;
    };
    let [first, start, shorts, longs] =
        [first, start, shorts, longs].map(|value| usize::try_from(u32::from_le_bytes(value)));
    Some(Tile {
        first: first.ok()?,
        start: start.ok()?,
        shorts: shorts.ok()?,
        longs: longs.ok()?,
        crc: u32::from_le_bytes(crc),
        brightest: i16::from_le_bytes([light[0], light[1]]).into(),
        span: u16::from_le_bytes([light[2], light[3]]).into(),
        names_at: u16::from_le_bytes([names[0], names[1]]).into(),
    })
}

fn read_bands(section: &[u8]) -> Result<(Vec<Band>, &[[u8; TILE_LEN]]), PackError> {
    let bad = |reason| bad_section(GALAXY_TILES, reason);
    let count = usize::from(u16::from_le_bytes(field(section, 0)?));
    let (columns, tiles) = section
        .get(2..)
        .and_then(|rest| rest.split_at_checked(2 * count))
        .filter(|_| (1..=MAX_BANDS).contains(&count))
        .ok_or_else(|| bad("bands are cut off or out of range"))?;
    let height = DEC_CELLS.div_ceil(count as u64);
    let mut bands = Vec::with_capacity(count);
    let mut first_tile = 0;
    for columns in columns.as_chunks::<2>().0 {
        let columns = u16::from_le_bytes(*columns);
        if columns == 0 {
            return Err(bad("a band has no tiles"));
        }
        let places = RA_CELLS.div_ceil(columns.into()) * height;
        bands.push(Band {
            columns: columns.into(),
            first_tile,
            place_bits: u64::BITS - (places - 1).leading_zeros(),
        });
        first_tile += usize::from(columns);
    }
    let (tiles, remainder) = tiles.as_chunks::<TILE_LEN>();
    if !remainder.is_empty() || tiles.len() != first_tile + 1 {
        return Err(bad("not a record for every tile"));
    }
    Ok((bands, tiles))
}

fn are_tiles_in_order(
    bands: &[Band],
    tiles: &[[u8; TILE_LEN]],
    numbers_len: usize,
    galaxies_len: usize,
) -> bool {
    let bits = bands
        .iter()
        .flat_map(|band| (0..band.columns).map(|_| band.place_bits as usize));
    let fits = |(pair, bits): (&[[u8; TILE_LEN]], usize)| {
        let (Some(tile), Some(next)) = (read_tile(&pair[0]), read_tile(&pair[1])) else {
            return false;
        };
        tile.first <= next.first
            && tile.shorts <= next.shorts
            && tile.longs <= next.longs
            && tile
                .start
                .checked_add(tile.names_at)
                .is_some_and(|end| end <= next.start)
            && (next.first - tile.first)
                .checked_mul(bits + 1)
                .is_some_and(|bits| bits + tile.span <= 8 * tile.names_at)
    };
    let ends = |tile: Tile| {
        let shorts_len = tile.shorts.checked_mul(SHORT_NUMBER_LEN)?;
        let longs_len = tile.longs.checked_mul(LONG_NUMBER_LEN)?;
        Some((shorts_len.checked_add(longs_len)?, tile.start))
    };
    tiles.windows(2).zip(bits).all(fits)
        && tiles
            .first()
            .and_then(read_tile)
            .is_some_and(|tile| (tile.first, tile.start, tile.shorts, tile.longs) == (0, 0, 0, 0))
        && tiles
            .last()
            .and_then(read_tile)
            .and_then(ends)
            .is_some_and(|(numbers, start)| numbers == numbers_len && start <= galaxies_len)
}

fn read_styles(section: &[u8]) -> Result<Vec<Form>, PackError> {
    let styles = std::str::from_utf8(section).ok().and_then(|styles| {
        styles
            .split('\n')
            .map(|text| {
                let digits = text.matches(DIGIT).count();
                let is_text = (1..=MAX_NAME_LEN).contains(&text.len())
                    && digits <= LONG_NUMBER_DIGITS
                    && !text.chars().any(char::is_control);
                is_text.then_some(())?;
                if text.contains(SIGN) {
                    Layout::of(text).map(|_| Form::Place)
                } else if digits <= SHORT_NUMBER_DIGITS {
                    Some(Form::Short)
                } else {
                    Some(Form::Long)
                }
            })
            .collect()
    });
    styles.ok_or_else(|| bad_section(GALAXY_NAME_STYLES, "a style is out of range"))
}

fn read_codes(section: &[u8], style_count: usize) -> Option<(Vec<u16>, Vec<PrefixCode>)> {
    let (kinds, mut rest) = section.split_at_checked(2 * OTHER_KIND)?;
    let kinds: Vec<u16> = kinds
        .as_chunks::<2>()
        .0
        .iter()
        .map(|kind| u16::from_le_bytes(*kind))
        .collect();
    let is_known = |&kind: &u16| kind == NO_KIND || usize::from(kind & !EXACT) < style_count;
    let codes = (0..CODES)
        .map(|_| PrefixCode::read(&mut rest))
        .collect::<Option<_>>()?;
    (rest.is_empty() && kinds.iter().all(is_known)).then_some((kinds, codes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{assert_near, resealed, section_patched};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-galaxies.syzp");
    const NAMES: [&str; 6] = [
        "The Exemplar",
        "2MASX J10022400-3012000",
        "PGC 101",
        "WISEA J100004.80+100100.0",
        "LCRS B195803.4+395200",
        "UGC 12",
    ];
    const TILES: usize = 1;
    const CODES: usize = 2;
    const STYLES: usize = 3;
    const NUMBERS: usize = 4;
    const GALAXIES: usize = 5;
    const FIRST_TILE: usize = 2 + 2 * 2;
    const NORTH: [f64; 3] = [0.0, 0.0, 1.0];

    fn open(bytes: &[u8]) -> Galaxies<&[u8]> {
        Galaxies::open(bytes).unwrap()
    }

    fn found(pack: &Galaxies<&[u8]>, centre: [f64; 3], reach_deg: f64, mag: f64) -> Vec<usize> {
        let reach_rad = reach_deg.to_radians();
        let places = pack.places_around(centre, reach_rad, mag);
        let mut found: Vec<usize> = places.map(|place| place.index).collect();
        found.sort_unstable();
        found
    }

    fn start(pack: &[u8], entry: usize) -> usize {
        let start = u64::from_le_bytes(field(pack, 32 + 24 * entry + 8).unwrap());
        usize::try_from(start).unwrap()
    }

    fn with_tiles_resealed(mut pack: Vec<u8>) -> Vec<u8> {
        let (records, galaxies) = (start(GOLDEN, TILES) + FIRST_TILE, start(GOLDEN, GALAXIES));
        for record in (records..start(GOLDEN, CODES) - 2 * TILE_LEN).step_by(TILE_LEN) {
            let [from, to] = [record, record + TILE_LEN].map(|record| {
                let start = u32::from_le_bytes(field(GOLDEN, record + 4).unwrap());
                galaxies + usize::try_from(start).unwrap()
            });
            let crc = crc32(&pack[from..to]);
            pack[record + 16..record + 20].copy_from_slice(&crc.to_le_bytes());
        }
        resealed(pack, TILES)
    }

    #[test]
    fn reads_the_golden_galaxies() {
        let pack = open(GOLDEN);
        assert_eq!(pack.galaxy_count(), 6);
        for (index, name) in NAMES.iter().enumerate() {
            assert_eq!(pack.name(index).as_deref(), Some(*name));
        }
        assert_eq!(&*pack.credits()[0].1, "Syzygy");
        for (index, ra_deg, dec_deg, mag, sizes, angle_deg) in [
            (0, 150.5, -30.0, 11.0, Some((2.0, 2.0)), None),
            (1, 150.6, -30.2, 16.0, Some((0.4, 0.2)), Some(90.0)),
            (2, 150.0, 10.0, 14.0, Some((1.5, 0.5)), Some(30.0)),
            (3, 150.02, 10.0167, 17.5, None, None),
            (4, 300.1, 40.0, 15.0, Some((1.2, 1.2)), None),
            (5, 300.0, 40.0, 15.0, Some((0.8, 0.4)), Some(120.0)),
        ] {
            let galaxy = pack.galaxy(index).unwrap();
            assert_near(
                galaxy.ra_rad,
                f64::to_radians(ra_deg),
                0.51 * RAD_PER_RA_CELL,
            );
            assert_near(
                galaxy.dec_rad,
                f64::to_radians(dec_deg),
                0.51 * RAD_PER_DEC_CELL,
            );
            assert_eq!(galaxy.kind, DeepSkyKind::Galaxy);
            assert_eq!(galaxy.magnitude, Some(Magnitude::Visual(mag)));
            let known = |arcmin: Option<f64>| arcmin.map(|size| (size / 60.0).to_radians());
            for (actual, expected) in [
                (galaxy.major_rad, known(sizes.map(|each| each.0))),
                (galaxy.minor_rad, known(sizes.map(|each| each.1))),
                (galaxy.position_angle_rad, angle_deg.map(f64::to_radians)),
            ] {
                assert_eq!(actual.is_some(), expected.is_some(), "{index}");
                assert_near(actual.unwrap_or(0.0), expected.unwrap_or(0.0), 1e-9);
            }
            let place = pack.place(index).unwrap();
            assert_eq!(place.index, index);
            assert_near(place.ra_rad, galaxy.ra_rad, 1e-12);
            assert_near(place.dec_rad, galaxy.dec_rad, 1e-12);
            assert_near(place.v_mag, mag, 1e-12);
        }
        assert_eq!(
            (pack.galaxy(6), pack.place(6), pack.name(6)),
            (None, None, None)
        );
    }

    #[test]
    fn finds_what_is_around_a_place() {
        let pack = open(GOLDEN);
        let pgc_101 = direction(150.0, 10.0);
        for (centre, reach_deg, mag, expected) in [
            (pgc_101, 0.1, 18.0, vec![2, 3]),
            (pgc_101, 0.1, 17.49, vec![2]),
            (pgc_101, 0.1, 13.99, vec![]),
            (pgc_101, 0.01, 18.0, vec![2]),
            (direction(150.5, -29.0), 0.9, 18.0, vec![]),
            (direction(150.5, -29.0), 1.1, 18.0, vec![0]),
            (direction(359.0, 40.0), 49.0, 18.0, vec![4, 5]),
            (direction(60.0, 40.0), 49.0, 18.0, vec![]),
            (direction(120.0, 60.0), 50.0, 18.0, vec![2, 3, 4, 5]),
            (NORTH, 60.0, 18.0, vec![4, 5]),
            (NORTH, 180.0, 18.0, vec![0, 1, 2, 3, 4, 5]),
        ] {
            assert_eq!(
                found(&pack, centre, reach_deg, mag),
                expected,
                "{reach_deg} {mag}"
            );
            let galaxies = pack.galaxies_around(centre, reach_deg.to_radians(), mag);
            let expected: Vec<_> = pack
                .places_around(centre, reach_deg.to_radians(), mag)
                .map(|place| pack.galaxy(place.index).unwrap())
                .collect();
            assert_eq!(galaxies.collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn finds_a_galaxy_by_any_spelling_of_its_name() {
        let pack = open(GOLDEN);
        for (index, name) in NAMES.iter().enumerate() {
            assert_eq!(pack.find(name), Some(index));
        }
        for (name, index) in [
            ("pgc101", Some(2)),
            ("wisea j100004.80 +100100.0", Some(3)),
            ("the exemplar", Some(0)),
            ("2masxj10022400-3012000", Some(1)),
            ("lcrsb195803.4+395200", Some(4)),
            ("3MASX J10022400-3012000", None),
            ("2MASX J10022400+3012000", None),
            ("2MASX J10026400-3012000", None),
            ("WISEA J100004.81+100100.0", None),
            ("PGC 0101", None),
            ("PGC 12", None),
            ("UGC 101", None),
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
    fn a_damaged_tile_counts_as_empty() {
        let mut bytes = GOLDEN.to_vec();
        let galaxies = start(GOLDEN, GALAXIES);
        bytes[galaxies] ^= 1;
        let pack = open(&bytes);
        assert_eq!(pack.galaxy_count(), 6);
        assert_eq!(
            (pack.galaxy(0), pack.place(1), pack.name(0)),
            (None, None, None)
        );
        assert_eq!(pack.find("The Exemplar"), None);
        assert_eq!(found(&pack, NORTH, 180.0, 18.0), [2, 3, 4, 5]);
        assert_eq!(pack.name(2).as_deref(), Some("PGC 101"));
    }

    #[test]
    fn damaged_numbers_leave_the_galaxies() {
        let mut bytes = GOLDEN.to_vec();
        let numbers = start(GOLDEN, NUMBERS);
        bytes[numbers] ^= 1;
        let pack = open(&bytes);
        assert_eq!((pack.name(2), pack.find("PGC 101")), (None, None));
        assert_eq!(pack.find(NAMES[3]), Some(3));
        assert_eq!(found(&pack, NORTH, 180.0, 18.0), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn flipped_bytes_never_panic() {
        for index in 0..GOLDEN.len() {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            let sealed = (0..6).map(|entry| {
                if index < 32 + 24 * 6 {
                    pack.clone()
                } else if entry == GALAXIES {
                    with_tiles_resealed(pack.clone())
                } else {
                    resealed(pack.clone(), entry)
                }
            });
            for bytes in sealed {
                let Ok(pack) = Galaxies::open(&*bytes) else {
                    continue;
                };
                for galaxy in pack.galaxies_around(NORTH, 4.0, 99.0) {
                    assert!(galaxy.ra_rad.is_finite() && galaxy.dec_rad.abs() < 3.0);
                    assert!(galaxy.minor_rad.unwrap_or(0.0) <= galaxy.major_rad.unwrap_or(0.0));
                }
                for (index, name) in NAMES.iter().enumerate() {
                    assert!(
                        pack.galaxy(index)
                            .is_none_or(|each| each.display_mag.is_finite())
                    );
                    assert!(pack.name(index).is_none_or(|each| !each.is_empty()));
                    assert!(
                        pack.find(name)
                            .is_none_or(|each| each < pack.galaxy_count())
                    );
                }
            }
        }
    }

    #[test]
    fn values_out_of_range_are_refused() {
        let last_code = start(GOLDEN, STYLES) - start(GOLDEN, CODES);
        for (entry, offset, bytes) in [
            (TILES, 0, &0_u16.to_le_bytes()[..]),
            (TILES, 0, &1_u16.to_le_bytes()[..]),
            (TILES, 2, &0_u16.to_le_bytes()[..]),
            (TILES, 4, &9_u16.to_le_bytes()[..]),
            (TILES, FIRST_TILE, &1_u32.to_le_bytes()[..]),
            (TILES, FIRST_TILE + TILE_LEN, &7_u32.to_le_bytes()[..]),
            (
                TILES,
                FIRST_TILE + 2 * TILE_LEN + 4,
                &u32::MAX.to_le_bytes()[..],
            ),
            (
                TILES,
                FIRST_TILE + 2 * TILE_LEN + 8,
                &9_u32.to_le_bytes()[..],
            ),
            (TILES, FIRST_TILE + TILE_LEN + 24, &1_u16.to_le_bytes()[..]),
            (CODES, 0, &6_u16.to_le_bytes()[..]),
            (CODES, 2 * OTHER_KIND, &[200][..]),
            (CODES, last_code - 8, &[9][..]),
            (STYLES, 0, &[0xFF][..]),
            (STYLES, 0, b"\n"),
            (STYLES, 0, &[7][..]),
        ] {
            let result = Galaxies::open(section_patched(GOLDEN, entry, offset, bytes));
            assert!(
                matches!(result, Err(PackError::BadSection { .. })),
                "{entry} {offset} {bytes:?}"
            );
        }
    }

    fn direction(ra_deg: f64, dec_deg: f64) -> [f64; 3] {
        let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
        let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
        [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
    }
}
