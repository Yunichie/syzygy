#![forbid(unsafe_code)]

mod asteroids;
mod bits;
mod cities;
mod crc32;
mod deep_sky;
mod faint;
mod galaxies;
mod prefix_codes;
mod table;
mod tiles;

pub use asteroids::{
    ASTEROID_BASE_YEAR, ASTEROID_FIRST_MIDDLE_JD, ASTEROID_YEARS, Asteroid, Asteroids, BaseOrbit,
    Corrections, asteroid_year,
};
pub use cities::{CitiesPack, City};
pub use crc32::crc32;
pub use deep_sky::{DeepSkyKind, DeepSkyObject, DeepSkyPack, Magnitude};
pub use faint::{FaintStar, FaintStars};
pub use galaxies::{Galaxies, GalaxyPlace};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Range;
use table::Table;
pub use tiles::Tile;

const MAGIC: &[u8] = b"SYZP";
const HEADER_LEN: usize = 32;
const TOC_ENTRY_LEN: usize = 24;
const COLOURS_HEADER_LEN: usize = 16;
const COLOUR_ROW_LEN: usize = 12;
const AROUND_MARGIN_RAD: f64 = 1e-9;
const HIPPARCOS: i32 = 1;
const TYCHO2: i32 = 2;
const GAIA_DR3: i32 = 3;
const RA_ZONE: u32 = 1 << 27;
const DEC_ZONE: u32 = 1 << 28;
const DEC_ZONES: u32 = 8;
const QUARTER_TURN: u32 = 1 << 30;
const EPHEMERIS_HEADER_LEN: usize = 16;
const SERIES_HEADER_LEN: usize = 32;
const MAX_SERIES: usize = 64;
const MAX_DEGREE: usize = 63;
const ZONE_LEN: usize = 40;
const ZONE_NAME_LEN: usize = 32;
const MAX_LATITUDE_ARCSEC: u32 = 324_000;
const MAX_LONGITUDE_ARCSEC: u32 = 648_000;
const MAX_NAME_LEN: usize = 64;
const LINE_LEN: usize = 12;
const MAX_LINES: usize = 4_096;
const CONSTELLATION_LEN: usize = 36;
const CONSTELLATION_NAME_LEN: usize = 24;
const BOUNDARY_LEN: usize = 12;
const MAX_BOUNDARIES: usize = 4_096;
const METEOR_SHOWER_LEN: usize = 40;
const METEOR_SHOWER_NAME_LEN: usize = 24;
const MAX_METEOR_SHOWERS: usize = 64;
const MAPS_HEADER_LEN: usize = 8;
const MAP_ENTRY_LEN: usize = 8;
const MAX_MAPS: usize = 16;
const MAX_MAP_LEN: usize = 1 << 20;
const DAY_S: u32 = 86_400;
const POLE_ARCMIN: i16 = 5_400;
const MAX_HIPPARCOS: u32 = 120_416;
const MAX_TYCHO_REGION: u16 = 9_537;
const MAX_GAIA_DR3: u64 = (1 << 63) - 1;
const MAX_HD: u32 = 359_083;
const MAX_SAO: u32 = 258_997;
const MAX_HR: u16 = 9_110;
const MANIFEST: u32 = 1;
const STARS: u32 = 2;
const STAR_COLOURS: u32 = 3;
const EPHEMERIS: u32 = 4;
const TIME_ZONES: u32 = 5;
const DESIGNATIONS: u32 = 6;
const NAMES: u32 = 7;
const CONSTELLATION_LINES: u32 = 8;
const CONSTELLATIONS: u32 = 9;
const CONSTELLATION_BOUNDARIES: u32 = 10;
const NICKNAMES: u32 = 11;
const METEOR_SHOWERS: u32 = 12;
const BODY_MAPS: u32 = 13;
const DEEP_SKY: u32 = 14;
const DEEP_SKY_DESIGNATIONS: u32 = 15;
const STAR_FACTS: u32 = 16;
const SPECTRAL_TYPES: u32 = 17;
const STAR_DESIGNATIONS: u32 = 18;
const CITIES: u32 = 19;
const CITY_NAMES: u32 = 20;
const CITY_REGIONS: u32 = 21;
const CITY_ZONES: u32 = 22;
const TILES: u32 = 23;
const STAR_NUMBERS: u32 = 24;
const FAINT_STARS: u32 = 25;
const GALAXIES: u32 = 30;
const GALAXY_NUMBERS: u32 = 31;
const STAR_NUMBER_EXCEPTIONS: u32 = 33;
const CHECKED_IN_PARTS: [u32; 4] = [FAINT_STARS, STAR_NUMBERS, GALAXIES, GALAXY_NUMBERS];
const UNKNOWN_B_V: i16 = i16::MIN;
const SUN_B_V_MAG: f64 = 0.65;
const RAD_PER_UNIT: f64 = TAU / 4_294_967_296.0;
const RAD_PER_ARCSEC: f64 = PI / 648_000.0;

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum PackError {
    #[error("not a sky data pack")]
    NotAPack,
    #[error("unsupported pack format {major}")]
    UnsupportedFormat { major: u16 },
    #[error("pack is truncated")]
    Truncated,
    #[error("bad pack layout: {reason}")]
    BadLayout { reason: String },
    #[error("section {kind} fails its checksum")]
    BadChecksum { kind: u32 },
    #[error("section {kind} is missing")]
    MissingSection { kind: u32 },
    #[error("section {kind} appears more than once")]
    DuplicateSection { kind: u32 },
    #[error("bad section {kind}: {reason}")]
    BadSection { kind: u32, reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub pm_ra_cosdec_mas_per_yr: f64,
    pub pm_dec_mas_per_yr: f64,
    pub v_mag: f64,
    pub b_v_mag: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneCentre {
    pub latitude_rad: f64,
    pub longitude_east_rad: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Designation {
    Hipparcos(u32),
    Tycho2 {
        region: u16,
        number: u16,
        component: u8,
    },
    GaiaDr3(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct Series {
    pub naif_id: u32,
    pub start_jd: f64,
    pub interval_days: f64,
    pub degree: usize,
    pub segment_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source<'a> {
    pub title: &'a str,
    pub credit: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constellation<'a> {
    pub abbreviation: &'a str,
    pub name: &'a str,
    pub ra_rad: f64,
    pub dec_rad: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub stars: [usize; 2],
    pub constellation: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundaryRow {
    pub ra_from_s: u32,
    pub ra_to_s: u32,
    pub dec_arcmin: i16,
    pub constellation: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeteorShower<'a> {
    pub name: &'a str,
    pub radiant_ra_rad: f64,
    pub radiant_dec_rad: f64,
    pub peak_solar_longitude_rad: f64,
    pub zenithal_hourly_rate: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StarFacts {
    pub hd: u32,
    pub sao: u32,
    pub hr: u16,
    pub distance_ly: Option<f32>,
    pub exact: bool,
    pub spectral_type: Option<u16>,
}

#[derive(Clone, Copy, Debug)]
pub enum StarCatalogue {
    HenryDraper,
    Sao,
    BrightStar,
}

#[derive(Clone, Debug)]
pub struct StarColours {
    start_mag: f64,
    step_mag: f64,
    rows: Vec<[f64; 3]>,
}

impl StarColours {
    pub fn linear(&self, b_v_mag: Option<f64>) -> [f64; 3] {
        let last_row = self.rows.len().saturating_sub(1);
        let position = ((b_v_mag.filter(|mag| !mag.is_nan()).unwrap_or(SUN_B_V_MAG)
            - self.start_mag)
            / self.step_mag)
            .clamp(0.0, last_row as f64);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "position is clamped to the row range"
        )]
        let lower = (position as usize).min(last_row.saturating_sub(1));
        let fraction = position - lower as f64;
        let Some(&[from, to]) = self.rows.get(lower..lower + 2) else {
            return [1.0; 3];
        };
        [0, 1, 2].map(|channel| from[channel] + (to[channel] - from[channel]) * fraction)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    entries: Table<'a>,
    texts: &'a [u8],
}

impl<'a> Names<'a> {
    fn of_section(section: &'a [u8]) -> Self {
        let (entries, texts) = Table::split(section).unwrap_or_default();
        Self { entries, texts }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, at: usize) -> Option<(usize, &'a str)> {
        let (object, text) = self.entry(at)?;
        Some((object, std::str::from_utf8(self.texts.get(text)?).ok()?))
    }

    pub fn iter(self) -> impl Iterator<Item = (usize, &'a str)> + use<'a> {
        (0..self.len()).filter_map(move |at| self.get(at))
    }

    pub fn of(self, object: usize) -> impl Iterator<Item = &'a str> + use<'a> {
        let (mut first, mut end) = (0, self.len());
        while first < end {
            let middle = usize::midpoint(first, end);
            if self.entry(middle).is_some_and(|(of, _)| of < object) {
                first = middle + 1;
            } else {
                end = middle;
            }
        }
        (first..self.len())
            .map_while(move |at| self.get(at))
            .take_while(move |&(of, _)| of == object)
            .map(|(_, text)| text)
    }

    fn entry(&self, at: usize) -> Option<(usize, Range<usize>)> {
        let [object, start, len] = self.entries.get(at)?;
        let (start, len) = (usize::try_from(start).ok()?, usize::try_from(len).ok()?);
        Some((
            usize::try_from(object).ok()?,
            start..start.checked_add(len)?,
        ))
    }
}

const CORE_SECTIONS: [u32; 16] = [
    MANIFEST,
    STARS,
    STAR_COLOURS,
    EPHEMERIS,
    TIME_ZONES,
    DESIGNATIONS,
    NAMES,
    CONSTELLATION_LINES,
    CONSTELLATIONS,
    CONSTELLATION_BOUNDARIES,
    NICKNAMES,
    METEOR_SHOWERS,
    BODY_MAPS,
    STAR_FACTS,
    SPECTRAL_TYPES,
    STAR_DESIGNATIONS,
];

#[derive(Clone, Debug)]
pub struct Pack<B> {
    bytes: B,
    sections: BTreeMap<u32, Range<usize>>,
    stars: Range<usize>,
    star_zones: Vec<u8>,
    designations: Range<usize>,
    star_facts: Range<usize>,
    star_colours: StarColours,
    earth_moon_mass_ratio: f64,
    series: Vec<Series>,
    coefficients: Vec<(f64, Range<usize>)>,
    lines: Vec<Line>,
    boundaries: Vec<BoundaryRow>,
    body_maps: Vec<(u32, Range<usize>)>,
}

impl<B: AsRef<[u8]>> Pack<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(pack, &CORE_SECTIONS)?;
        let range = |kind| range_in(pack, section(kind)?);
        let star_zones = star_zones(section(STARS)?)?;
        let star_count = star_zones.len();
        let (earth_moon_mass_ratio, series) = read_ephemeris(section(EPHEMERIS)?)?;
        let (series, coefficients): (_, Vec<_>) = series.into_iter().unzip();
        let coefficients = coefficients
            .into_iter()
            .map(|(step_km, part)| Ok((step_km, range_in(pack, part)?)))
            .collect::<Result<_, PackError>>()?;
        read_zones(section(TIME_ZONES)?)?;
        check_designations(section(DESIGNATIONS)?, star_count)?;
        let names = read_names(NAMES, section(NAMES)?, star_count)?;
        if !names.iter().is_sorted_by(|a, b| a.0 < b.0) {
            return Err(bad_section(NAMES, "a star has two names"));
        }
        let constellation_count = read_constellations(section(CONSTELLATIONS)?)?.len();
        let lines = read_lines(
            section(CONSTELLATION_LINES)?,
            star_count,
            constellation_count,
        )?;
        let boundaries = read_boundaries(section(CONSTELLATION_BOUNDARIES)?, constellation_count)?;
        read_names(
            NICKNAMES,
            section(NICKNAMES)?,
            star_count + constellation_count,
        )?;
        let spectral_types = read_spectral_types(section(SPECTRAL_TYPES)?)?;
        read_sources(section(MANIFEST)?)?;
        let star_colours = read_colours(section(STAR_COLOURS)?)?;
        read_meteor_showers(section(METEOR_SHOWERS)?)?;
        let body_maps = read_body_maps(section(BODY_MAPS)?)?
            .into_iter()
            .map(|(id, map)| Ok((id, range_in(pack, map)?)))
            .collect::<Result<_, PackError>>()?;
        check_star_facts(section(STAR_FACTS)?, star_count, spectral_types.len())?;
        read_names(STAR_DESIGNATIONS, section(STAR_DESIGNATIONS)?, star_count)?;
        let sections = CORE_SECTIONS
            .into_iter()
            .map(|kind| Ok((kind, range(kind)?)))
            .collect::<Result<_, PackError>>()?;
        let [stars, designations, star_facts] =
            [range(STARS)?, range(DESIGNATIONS)?, range(STAR_FACTS)?];
        drop(section);
        Ok(Self {
            sections,
            stars,
            star_zones,
            designations,
            star_facts,
            star_colours,
            earth_moon_mass_ratio,
            series,
            coefficients,
            lines,
            boundaries,
            body_maps,
            bytes,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    fn section(&self, kind: u32) -> &[u8] {
        let section = self.sections.get(&kind);
        section
            .and_then(|range| self.bytes.as_ref().get(range.clone()))
            .unwrap_or_default()
    }

    pub fn sources(&self) -> Vec<Source<'_>> {
        read_sources(self.section(MANIFEST)).unwrap_or_default()
    }

    pub fn star_count(&self) -> usize {
        self.table(&self.stars).map_or(0, |stars| stars.len())
    }

    pub fn star(&self, index: usize) -> Option<Star> {
        read_core_star(self.table(&self.stars)?.get(index)?)
    }

    pub fn stars_around(
        &self,
        [x, y, z]: [f64; 3],
        reach_rad: f64,
        limit_mag: f64,
    ) -> impl Iterator<Item = (usize, Star)> {
        let (ra_rad, dec_rad) = (y.atan2(x), z.atan2(x.hypot(y)));
        let reach_rad = reach_rad + AROUND_MARGIN_RAD;
        let ra_reach_rad = if reach_rad < FRAC_PI_2 - dec_rad.abs() {
            (reach_rad.sin() / dec_rad.cos()).min(1.0).asin()
        } else {
            PI
        };
        let centre = [ra_rad, dec_rad].map(turn_units);
        let reach = [ra_reach_rad, reach_rad].map(|reach_rad| reach_rad / RAD_PER_UNIT);
        let is_near = move |place: [i32; 2], margin: [u32; 2]| {
            (0..2).all(|axis: usize| {
                let apart = place[axis].wrapping_sub(centre[axis]).unsigned_abs();
                f64::from(apart) - f64::from(margin[axis]) <= reach[axis]
            })
        };
        let mut zones = [false; 256];
        for (zone, is_touched) in (0..=u8::MAX).zip(&mut zones) {
            *is_touched = is_near(middle_of_zone(zone), [RA_ZONE / 2, DEC_ZONE / 2]);
        }
        let stars = self.table(&self.stars);
        (0..)
            .zip(&self.star_zones)
            .filter(move |(_, zone)| zones[usize::from(**zone)])
            .filter_map(move |(index, _)| Some((index, stars?.get::<6>(index)?)))
            .take_while(move |&(_, [.., v, _])| star_v_mag(v) <= limit_mag)
            .filter(move |&(_, [ra, dec, ..])| is_near([ra, dec], [1; 2]))
            .filter_map(|(index, row)| Some((index, read_core_star(row)?)))
    }

    pub fn designation(&self, index: usize) -> Option<Designation> {
        let section = self.bytes.as_ref().get(self.designations.clone())?;
        let (designations, long) = Table::split(section)?;
        read_designation(designations.get(index)?, long)
    }

    pub fn find_star(&self, wanted: Designation) -> Option<usize> {
        let section = self.bytes.as_ref().get(self.designations.clone())?;
        let (designations, long) = Table::split(section)?;
        let (catalogue, number) = match wanted {
            Designation::Hipparcos(number) => (HIPPARCOS, usize::try_from(number).ok()?),
            Designation::Tycho2 {
                region,
                number,
                component,
            } => {
                if component > 9 {
                    return None;
                }
                let number =
                    u64::from(region) * 1_000_000 + u64::from(number) * 10 + u64::from(component);
                (TYCHO2, position_of(number, long)?)
            }
            Designation::GaiaDr3(number) => (GAIA_DR3, position_of(number, long)?),
        };
        designations.find([catalogue, i32::try_from(number).ok()?])
    }

    pub fn star_facts(&self, index: usize) -> Option<StarFacts> {
        self.fact_tables()?.get(index)
    }

    pub fn find_catalogue_star(&self, catalogue: StarCatalogue, number: u32) -> Option<usize> {
        let tables = self.fact_tables()?;
        let numbers = match catalogue {
            StarCatalogue::HenryDraper => tables.hd,
            StarCatalogue::Sao => tables.sao,
            StarCatalogue::BrightStar => tables.hr,
        };
        numbers.find([i32::try_from(number).ok()?])
    }

    fn fact_tables(&self) -> Option<FactTables<'_>> {
        FactTables::split(self.bytes.as_ref().get(self.star_facts.clone())?)
    }

    fn table(&self, range: &Range<usize>) -> Option<Table<'_>> {
        Table::whole(self.bytes.as_ref().get(range.clone())?)
    }

    pub fn names(&self) -> Names<'_> {
        Names::of_section(self.section(NAMES))
    }

    pub fn spectral_types(&self) -> Names<'_> {
        Names::of_section(self.section(SPECTRAL_TYPES))
    }

    pub fn star_designations(&self) -> Names<'_> {
        Names::of_section(self.section(STAR_DESIGNATIONS))
    }

    pub fn nicknames(&self) -> Names<'_> {
        Names::of_section(self.section(NICKNAMES))
    }

    pub fn meteor_showers(&self) -> Vec<MeteorShower<'_>> {
        read_meteor_showers(self.section(METEOR_SHOWERS)).unwrap_or_default()
    }

    pub fn body_maps(&self) -> impl Iterator<Item = (u32, &[u8])> {
        self.body_maps
            .iter()
            .filter_map(|(id, map)| Some((*id, self.bytes.as_ref().get(map.clone())?)))
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn constellations(&self) -> Vec<Constellation<'_>> {
        read_constellations(self.section(CONSTELLATIONS)).unwrap_or_default()
    }

    pub fn boundaries(&self) -> &[BoundaryRow] {
        &self.boundaries
    }

    pub fn earth_moon_mass_ratio(&self) -> f64 {
        self.earth_moon_mass_ratio
    }

    pub fn series(&self) -> &[Series] {
        &self.series
    }

    pub fn series_segment(&self, series: usize, segment: usize, out: &mut [f64]) -> Option<()> {
        let (step_km, coefficients) = self.coefficients.get(series)?;
        let coefficients = self.table(coefficients)?;
        if out.len() != coefficients.columns() {
            return None;
        }
        for (out, steps) in out.iter_mut().zip(coefficients.read(segment)?) {
            *out = f64::from(steps?) * step_km;
        }
        Some(())
    }

    pub fn time_zone(&self, name: &str) -> Option<ZoneCentre> {
        let zones = self.section(TIME_ZONES).as_chunks().0;
        let index = zones
            .binary_search_by(|zone| zone_name(zone).cmp(name.as_bytes()))
            .ok()?;
        let (latitude_arcsec, longitude_east_arcsec) = zone_arcsec(zones.get(index)?);
        Some(ZoneCentre {
            latitude_rad: f64::from(latitude_arcsec) * RAD_PER_ARCSEC,
            longitude_east_rad: f64::from(longitude_east_arcsec) * RAD_PER_ARCSEC,
        })
    }

    pub fn star_colours(&self) -> &StarColours {
        &self.star_colours
    }
}

fn range_in(pack: &[u8], part: &[u8]) -> Result<Range<usize>, PackError> {
    let range = pack.subslice_range(part).ok_or(PackError::Truncated)?;
    Ok(range.into())
}

fn sections<'a>(
    bytes: &'a [u8],
    known: &[u32],
) -> Result<impl Fn(u32) -> Result<&'a [u8], PackError> + use<'a>, PackError> {
    if bytes.get(..MAGIC.len()) != Some(MAGIC) {
        return Err(PackError::NotAPack);
    }
    let major = u16::from_le_bytes(field(bytes, 4)?);
    if major != 0 {
        return Err(PackError::UnsupportedFormat { major });
    }
    let section_count = usize::try_from(u32::from_le_bytes(field(bytes, 28)?))
        .map_err(|_| bad_layout("section count does not fit in memory"))?;
    let toc_end = section_count
        .checked_mul(TOC_ENTRY_LEN)
        .and_then(|toc_len| toc_len.checked_add(HEADER_LEN))
        .ok_or_else(|| bad_layout("table of contents is too long"))?;
    let toc = bytes.get(HEADER_LEN..toc_end).ok_or(PackError::Truncated)?;

    let mut previous_end = toc_end;
    let mut sections = BTreeMap::new();
    for entry in toc.as_chunks::<TOC_ENTRY_LEN>().0 {
        let kind = u32::from_le_bytes(field(entry, 0)?);
        let offset = usize::try_from(u64::from_le_bytes(field(entry, 8)?))
            .map_err(|_| bad_layout("section offset does not fit in memory"))?;
        let length = usize::try_from(u64::from_le_bytes(field(entry, 16)?))
            .map_err(|_| bad_layout("section length does not fit in memory"))?;
        if offset % 8 != 0 {
            return Err(bad_layout(format!("section {kind} is not 8-byte aligned")));
        }
        if offset < previous_end {
            return Err(bad_layout(format!(
                "section {kind} overlaps its predecessor"
            )));
        }
        let end = offset
            .checked_add(length)
            .ok_or_else(|| bad_layout(format!("section {kind} is too long")))?;
        let section = bytes.get(offset..end).ok_or(PackError::Truncated)?;
        previous_end = end;

        if !known.contains(&kind) {
            continue;
        }
        if !CHECKED_IN_PARTS.contains(&kind)
            && crc32(section) != u32::from_le_bytes(field(entry, 4)?)
        {
            return Err(PackError::BadChecksum { kind });
        }
        if sections.insert(kind, section).is_some() {
            return Err(PackError::DuplicateSection { kind });
        }
    }
    Ok(move |kind| {
        sections
            .get(&kind)
            .copied()
            .ok_or(PackError::MissingSection { kind })
    })
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], PackError> {
    bytes
        .get(offset..)
        .and_then(<[u8]>::first_chunk)
        .copied()
        .ok_or(PackError::Truncated)
}

fn bad_layout(reason: impl Into<String>) -> PackError {
    PackError::BadLayout {
        reason: reason.into(),
    }
}

fn bad_section(kind: u32, reason: &str) -> PackError {
    PackError::BadSection {
        kind,
        reason: reason.to_owned(),
    }
}

fn star_zones(section: &[u8]) -> Result<Vec<u8>, PackError> {
    let bad = |reason| bad_section(STARS, reason);
    let stars = Table::whole(section).ok_or_else(|| bad("not a whole table"))?;
    let zone = |index| {
        let row = stars.get(index)?;
        read_core_star(row)?;
        zone_of(row)
    };
    (0..stars.len())
        .map(|index| zone(index).ok_or_else(|| bad("a value is out of range")))
        .collect()
}

fn zone_of([ra, dec, ..]: [i32; 6]) -> Option<u8> {
    let from_pole = dec.wrapping_add_unsigned(QUARTER_TURN).cast_unsigned();
    let dec_zone = (from_pole / DEC_ZONE).min(DEC_ZONES - 1);
    u8::try_from(ra.cast_unsigned() / RA_ZONE * DEC_ZONES + dec_zone).ok()
}

fn middle_of_zone(zone: u8) -> [i32; 2] {
    let (ra_zone, dec_zone) = (u32::from(zone) / DEC_ZONES, u32::from(zone) % DEC_ZONES);
    let ra = ra_zone * RA_ZONE + RA_ZONE / 2;
    let dec = dec_zone * DEC_ZONE + DEC_ZONE / 2;
    [ra, dec.wrapping_sub(QUARTER_TURN)].map(u32::cast_signed)
}

#[expect(clippy::cast_possible_truncation, reason = "a turn fits in 33 bits")]
fn turn_units(angle_rad: f64) -> i32 {
    ((angle_rad % TAU / RAD_PER_UNIT).round() as i64 as u32).cast_signed()
}

fn star_v_mag(v: i32) -> f64 {
    f64::from(v) / 1000.0
}

fn read_core_star([ra, dec, pm_ra, pm_dec, v, b_v]: [i32; 6]) -> Option<Star> {
    (dec.unsigned_abs() <= 1 << 30).then(|| Star {
        ra_rad: f64::from(ra.cast_unsigned()) * RAD_PER_UNIT,
        dec_rad: f64::from(dec) * RAD_PER_UNIT,
        pm_ra_cosdec_mas_per_yr: f64::from(pm_ra) / 100.0,
        pm_dec_mas_per_yr: f64::from(pm_dec) / 100.0,
        v_mag: star_v_mag(v),
        b_v_mag: (b_v != i32::from(UNKNOWN_B_V)).then(|| f64::from(b_v) / 1000.0),
    })
}

fn read_colours(section: &[u8]) -> Result<StarColours, PackError> {
    let (header, rows) = section
        .split_at_checked(COLOURS_HEADER_LEN)
        .ok_or_else(|| bad_section(STAR_COLOURS, "shorter than its header"))?;
    let start_mag = f64::from(f32::from_le_bytes(field(header, 0)?));
    let step_mag = f64::from(f32::from_le_bytes(field(header, 4)?));
    let count = u32::from_le_bytes(field(header, 8)?);
    if count < 2 {
        return Err(bad_section(STAR_COLOURS, "fewer than two rows"));
    }
    if usize::try_from(count)
        .ok()
        .and_then(|count| count.checked_mul(COLOUR_ROW_LEN))
        != Some(rows.len())
    {
        return Err(bad_section(
            STAR_COLOURS,
            "length does not match the row count",
        ));
    }
    if !start_mag.is_finite() || !step_mag.is_finite() || step_mag <= 0.0 {
        return Err(bad_section(STAR_COLOURS, "start or step is not usable"));
    }
    let values: Vec<f64> = rows
        .as_chunks::<4>()
        .0
        .iter()
        .map(|value| f64::from(f32::from_le_bytes(*value)))
        .collect();
    if !values.iter().all(|value| (0.0..=1.0).contains(value)) {
        return Err(bad_section(STAR_COLOURS, "a value is outside [0, 1]"));
    }
    Ok(StarColours {
        start_mag,
        step_mag,
        rows: values.as_chunks::<3>().0.to_vec(),
    })
}

type Ephemeris<'a> = (f64, Vec<(Series, (f64, &'a [u8]))>);

fn read_ephemeris(section: &[u8]) -> Result<Ephemeris<'_>, PackError> {
    let bad = |reason| bad_section(EPHEMERIS, reason);
    let (header, mut rest) = section
        .split_at_checked(EPHEMERIS_HEADER_LEN)
        .ok_or_else(|| bad("shorter than its header"))?;
    let ratio = f64::from_le_bytes(field(header, 0)?);
    let count = usize::try_from(u32::from_le_bytes(field(header, 8)?))
        .map_err(|_| bad("series count does not fit in memory"))?;
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err(bad("mass ratio is not usable"));
    }
    if count > MAX_SERIES {
        return Err(bad("too many series"));
    }
    let mut series = Vec::with_capacity(count);
    for _ in 0..count {
        let (header, body) = rest
            .split_at_checked(SERIES_HEADER_LEN)
            .ok_or_else(|| bad("series is truncated"))?;
        let naif_id = u32::from_le_bytes(field(header, 0)?);
        let [start_jd, interval_days, step_km] =
            [field(header, 8)?, field(header, 16)?, field(header, 24)?].map(f64::from_le_bytes);
        if !start_jd.is_finite()
            || !interval_days.is_finite()
            || interval_days <= 0.0
            || !step_km.is_finite()
            || step_km <= 0.0
        {
            return Err(bad("start, interval or step is not usable"));
        }
        if series
            .iter()
            .any(|(other, _): &(Series, _)| other.naif_id == naif_id)
        {
            return Err(bad("duplicate body id"));
        }
        let (coefficients, tail) = Table::split(body).ok_or_else(|| bad("series is truncated"))?;
        let segment_count = coefficients.len();
        let terms = coefficients.columns() / 3;
        if !(1..=MAX_DEGREE + 1).contains(&terms)
            || coefficients.columns() % 3 != 0
            || !(0..segment_count).all(|segment| is_whole(coefficients, segment))
            || segment_count == 0
        {
            return Err(bad("coefficients are not usable"));
        }
        let series_item = Series {
            naif_id,
            start_jd,
            interval_days,
            degree: terms - 1,
            segment_count,
        };
        let bytes = body.len() - tail.len();
        let table = body.get(..bytes).ok_or(PackError::Truncated)?;
        series.push((series_item, (step_km, table)));
        rest = tail;
    }
    if !rest.is_empty() {
        return Err(bad("trailing bytes after the last series"));
    }
    Ok((ratio, series))
}

fn zone_name(zone: &[u8; ZONE_LEN]) -> &[u8] {
    let name = &zone[..ZONE_NAME_LEN];
    let length = name
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(ZONE_NAME_LEN);
    &name[..length]
}

fn zone_arcsec(zone: &[u8; ZONE_LEN]) -> (i32, i32) {
    (
        i32::from_le_bytes([zone[32], zone[33], zone[34], zone[35]]),
        i32::from_le_bytes([zone[36], zone[37], zone[38], zone[39]]),
    )
}

fn read_zones(section: &[u8]) -> Result<&[[u8; ZONE_LEN]], PackError> {
    let bad = |reason| bad_section(TIME_ZONES, reason);
    let (zones, remainder) = section.as_chunks::<ZONE_LEN>();
    if zones.is_empty() || !remainder.is_empty() {
        return Err(bad("length is not a positive whole number of records"));
    }
    for zone in zones {
        let name = zone_name(zone);
        if name.is_empty()
            || !name.iter().all(|byte| (0x21..=0x7E).contains(byte))
            || zone[name.len()..ZONE_NAME_LEN]
                .iter()
                .any(|&byte| byte != 0)
        {
            return Err(bad("a name is not padded printable ASCII"));
        }
        let (latitude_arcsec, longitude_east_arcsec) = zone_arcsec(zone);
        if latitude_arcsec.unsigned_abs() > MAX_LATITUDE_ARCSEC
            || longitude_east_arcsec.unsigned_abs() > MAX_LONGITUDE_ARCSEC
        {
            return Err(bad("a coordinate is out of range"));
        }
    }
    if !zones
        .array_windows()
        .all(|[before, after]| zone_name(before) < zone_name(after))
    {
        return Err(bad("names are not strictly ascending"));
    }
    Ok(zones)
}

fn is_whole(table: Table<'_>, row: usize) -> bool {
    table
        .read(row)
        .is_some_and(|mut values| values.all(|value| value.is_some()))
}

fn check_designations(section: &[u8], star_count: usize) -> Result<(), PackError> {
    let bad = |reason| bad_section(DESIGNATIONS, reason);
    let (designations, long) = Table::split(section)
        .filter(|(table, _)| table.len() == star_count)
        .ok_or_else(|| bad("not a designation for every star"))?;
    let read = |star| read_designation(designations.get(star)?, long);
    if !(0..star_count).all(|star| read(star).is_some()) {
        return Err(bad("a designation is out of range"));
    }
    Ok(())
}

fn position_of(number: u64, long: &[u8]) -> Option<usize> {
    let mut numbers = long.as_chunks().0.iter();
    numbers.position(|bytes| u64::from_le_bytes(*bytes) == number)
}

fn read_designation([catalogue, number]: [i32; 2], long: &[u8]) -> Option<Designation> {
    if catalogue == HIPPARCOS {
        return u32::try_from(number)
            .ok()
            .filter(|number| (1..=MAX_HIPPARCOS).contains(number))
            .map(Designation::Hipparcos);
    }
    let number = long.as_chunks().0.get(usize::try_from(number).ok()?)?;
    let number = u64::from_le_bytes(*number);
    match catalogue {
        TYCHO2 => Some(Designation::Tycho2 {
            region: u16::try_from(number / 1_000_000)
                .ok()
                .filter(|region| (1..=MAX_TYCHO_REGION).contains(region))?,
            number: u16::try_from(number % 1_000_000 / 10)
                .ok()
                .filter(|&number| number != 0)?,
            component: u8::try_from(number % 10)
                .ok()
                .filter(|&component| component != 0)?,
        }),
        GAIA_DR3 => (1..=MAX_GAIA_DR3)
            .contains(&number)
            .then_some(Designation::GaiaDr3(number)),
        _ => None,
    }
}

fn read_spectral_types(section: &[u8]) -> Result<Names<'_>, PackError> {
    let types = read_names(SPECTRAL_TYPES, section, usize::from(u16::MAX))?;
    if types.iter().enumerate().any(|(at, (index, _))| at != index) {
        return Err(bad_section(
            SPECTRAL_TYPES,
            "types are not numbered in order",
        ));
    }
    Ok(types)
}

fn check_star_facts(section: &[u8], star_count: usize, type_count: usize) -> Result<(), PackError> {
    let bad = |reason| bad_section(STAR_FACTS, reason);
    let tables = FactTables::split(section)
        .filter(|tables| tables.len() == Some(star_count))
        .ok_or_else(|| bad("not a row for every star"))?;
    let in_range = |star| {
        tables.get(star).is_some_and(|facts| {
            facts.hd <= MAX_HD
                && facts.sao <= MAX_SAO
                && facts.hr <= MAX_HR
                && facts
                    .spectral_type
                    .is_none_or(|index| usize::from(index) < type_count)
        })
    };
    if !(0..star_count).all(in_range) {
        return Err(bad("a value is out of range"));
    }
    Ok(())
}

struct FactTables<'a> {
    hd: Table<'a>,
    sao: Table<'a>,
    hr: Table<'a>,
    others: Table<'a>,
}

impl<'a> FactTables<'a> {
    fn split(section: &'a [u8]) -> Option<Self> {
        let (hd, rest) = Table::split(section)?;
        let (sao, rest) = Table::split(rest)?;
        let (hr, rest) = Table::split(rest)?;
        let others = Table::whole(rest)?;
        Some(Self {
            hd,
            sao,
            hr,
            others,
        })
    }

    fn len(&self) -> Option<usize> {
        let numbers = [self.hd, self.sao, self.hr];
        let len = self.others.len();
        numbers
            .iter()
            .all(|table| table.len() == len)
            .then_some(len)
    }

    fn get(&self, star: usize) -> Option<StarFacts> {
        let [hd] = self.hd.get(star)?;
        let [sao] = self.sao.get(star)?;
        let [hr] = self.hr.get(star)?;
        let [distance, exact, spectral_type] = self.others.get(star)?;
        let distance_ly = f32::from_bits(u32::try_from(distance).ok()?);
        let exact = exact != 0;
        if !distance_ly.is_finite() || (exact && distance_ly == 0.0) {
            return None;
        }
        Some(StarFacts {
            hd: u32::try_from(hd).ok()?,
            sao: u32::try_from(sao).ok()?,
            hr: u16::try_from(hr).ok()?,
            distance_ly: (distance_ly > 0.0).then_some(distance_ly),
            exact,
            spectral_type: u16::try_from(spectral_type).ok()?.checked_sub(1),
        })
    }
}

fn read_constellations(section: &[u8]) -> Result<Vec<Constellation<'_>>, PackError> {
    let bad = |reason| bad_section(CONSTELLATIONS, reason);
    let (records, remainder) = section.as_chunks::<CONSTELLATION_LEN>();
    if records.is_empty() || records.len() > usize::from(u8::MAX) || !remainder.is_empty() {
        return Err(bad("length is not 1 to 255 whole records"));
    }
    let mut constellations: Vec<Constellation<'_>> = Vec::with_capacity(records.len());
    for record in records {
        let text = |bytes| {
            padded_text(bytes).ok_or_else(|| bad("a name is not zero-padded printable UTF-8"))
        };
        let abbreviation = text(&record[..4])?;
        let name = text(&record[4..4 + CONSTELLATION_NAME_LEN])?;
        if abbreviation.len() != 3 {
            return Err(bad("an abbreviation is not three letters"));
        }
        if constellations
            .last()
            .is_some_and(|previous| previous.abbreviation >= abbreviation)
        {
            return Err(bad("abbreviations are not strictly ascending"));
        }
        let dec = i32::from_le_bytes(field(record, 32)?);
        if dec.unsigned_abs() > 1 << 30 {
            return Err(bad("a declination is past a pole"));
        }
        constellations.push(Constellation {
            abbreviation,
            name,
            ra_rad: f64::from(u32::from_le_bytes(field(record, 28)?)) * RAD_PER_UNIT,
            dec_rad: f64::from(dec) * RAD_PER_UNIT,
        });
    }
    Ok(constellations)
}

fn padded_text(bytes: &[u8]) -> Option<&str> {
    let length = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    let (text, padding) = bytes.split_at(length);
    std::str::from_utf8(text).ok().filter(|text| {
        !text.is_empty()
            && !text.chars().any(char::is_control)
            && padding.iter().all(|&byte| byte == 0)
    })
}

fn read_boundaries(
    section: &[u8],
    constellation_count: usize,
) -> Result<Vec<BoundaryRow>, PackError> {
    let bad = |reason| bad_section(CONSTELLATION_BOUNDARIES, reason);
    let (records, remainder) = section.as_chunks::<BOUNDARY_LEN>();
    if records.len() > MAX_BOUNDARIES || !remainder.is_empty() {
        return Err(bad("length is not a usable whole number of records"));
    }
    let mut rows: Vec<BoundaryRow> = Vec::with_capacity(records.len());
    for record in records {
        let row = BoundaryRow {
            ra_from_s: u32::from_le_bytes(field(record, 0)?),
            ra_to_s: u32::from_le_bytes(field(record, 4)?),
            dec_arcmin: i16::from_le_bytes(field(record, 8)?),
            constellation: usize::from(record[10]),
        };
        if row.ra_from_s >= row.ra_to_s
            || row.ra_to_s > DAY_S
            || !(-POLE_ARCMIN..=POLE_ARCMIN).contains(&row.dec_arcmin)
            || row.constellation >= constellation_count
        {
            return Err(bad("a row is out of range"));
        }
        if rows.last().is_some_and(|last| {
            last.dec_arcmin < row.dec_arcmin
                || last.dec_arcmin == row.dec_arcmin && last.ra_to_s > row.ra_from_s
        }) {
            return Err(bad("rows are not sorted from north to south"));
        }
        rows.push(row);
    }
    if !rows.last().is_some_and(|last| {
        (last.ra_from_s, last.ra_to_s, last.dec_arcmin) == (0, DAY_S, -POLE_ARCMIN)
    }) {
        return Err(bad("the rows do not reach the south pole"));
    }
    Ok(rows)
}

fn read_body_maps(section: &[u8]) -> Result<Vec<(u32, &[u8])>, PackError> {
    let bad = |reason| bad_section(BODY_MAPS, reason);
    let (header, rest) = section
        .split_at_checked(MAPS_HEADER_LEN)
        .ok_or_else(|| bad("header is cut short"))?;
    let count = usize::try_from(u32::from_le_bytes(field(header, 0)?))
        .ok()
        .filter(|&count| count <= MAX_MAPS)
        .ok_or_else(|| bad("too many maps"))?;
    let (entries, mut data) = rest
        .split_at_checked(count * MAP_ENTRY_LEN)
        .ok_or_else(|| bad("entries are cut short"))?;
    let mut maps: Vec<(u32, &[u8])> = Vec::with_capacity(count);
    for entry in entries.as_chunks::<MAP_ENTRY_LEN>().0 {
        let id = u32::from_le_bytes(field(entry, 0)?);
        if maps.last().is_some_and(|&(previous, _)| previous >= id) {
            return Err(bad("map ids do not ascend"));
        }
        let length = usize::try_from(u32::from_le_bytes(field(entry, 4)?))
            .ok()
            .filter(|length| (1..=MAX_MAP_LEN).contains(length))
            .ok_or_else(|| bad("a map is empty or too long"))?;
        let (map, remainder) = data
            .split_at_checked(length)
            .ok_or_else(|| bad("a map is cut short"))?;
        maps.push((id, map));
        data = remainder;
    }
    if !data.is_empty() {
        return Err(bad("data follows the last map"));
    }
    Ok(maps)
}

fn read_meteor_showers(section: &[u8]) -> Result<Vec<MeteorShower<'_>>, PackError> {
    let bad = |reason| bad_section(METEOR_SHOWERS, reason);
    let (records, remainder) = section.as_chunks::<METEOR_SHOWER_LEN>();
    if !remainder.is_empty() {
        return Err(bad("length is not a whole number of records"));
    }
    if records.len() > MAX_METEOR_SHOWERS {
        return Err(bad("too many meteor showers"));
    }
    let mut showers = Vec::with_capacity(records.len());
    for record in records {
        let name = padded_text(&record[..METEOR_SHOWER_NAME_LEN])
            .ok_or_else(|| bad("a name is not zero-padded printable UTF-8"))?;
        let dec = i32::from_le_bytes(field(record, 28)?);
        if dec.unsigned_abs() > 1 << 30 {
            return Err(bad("a declination is past a pole"));
        }
        let zenithal_hourly_rate = u16::from_le_bytes(field(record, 36)?);
        if zenithal_hourly_rate == 0 {
            return Err(bad("an hourly rate is zero"));
        }
        showers.push(MeteorShower {
            name,
            radiant_ra_rad: f64::from(u32::from_le_bytes(field(record, 24)?)) * RAD_PER_UNIT,
            radiant_dec_rad: f64::from(dec) * RAD_PER_UNIT,
            peak_solar_longitude_rad: f64::from(u32::from_le_bytes(field(record, 32)?))
                * RAD_PER_UNIT,
            zenithal_hourly_rate,
        });
    }
    Ok(showers)
}

fn read_sources(section: &[u8]) -> Result<Vec<Source<'_>>, PackError> {
    let bad = |reason| bad_section(MANIFEST, reason);
    let text = std::str::from_utf8(section).map_err(|_| bad("not UTF-8"))?;
    let mut sources = Vec::new();
    let mut title = None;
    for line in text.lines() {
        let (key, value) = line
            .split_once(": ")
            .ok_or_else(|| bad("a line has no key"))?;
        match (key, title.take()) {
            ("credit", Some(title)) => sources.push(Source {
                title,
                credit: value,
            }),
            ("credit", None) => return Err(bad("a credit has no source")),
            (_, Some(_)) => return Err(bad("a source has no credit")),
            ("source", None) => title = Some(value),
            _ => {}
        }
    }
    if title.is_some() {
        return Err(bad("a source has no credit"));
    }
    Ok(sources)
}

fn has_control(text: &str) -> bool {
    let bytes = text.as_bytes();
    let is_control = |found: bool, byte: &u8| found | byte.is_ascii_control();
    let pairs = bytes.iter().zip(bytes.iter().skip(1));
    bytes.iter().fold(false, is_control)
        || pairs.fold(false, |found, pair| {
            found | (*pair.0 == 0xC2) & (*pair.1 < 0xA0)
        })
}

fn read_names(kind: u32, section: &[u8], object_count: usize) -> Result<Names<'_>, PackError> {
    Ok(read_counted_names(kind, section, object_count)?.0)
}

fn read_counted_names(
    kind: u32,
    section: &[u8],
    object_count: usize,
) -> Result<(Names<'_>, usize), PackError> {
    let bad = |reason| bad_section(kind, reason);
    let (entries, texts) = Table::split(section).ok_or_else(|| bad("entries are truncated"))?;
    let names = Names { entries, texts };
    let printable = std::str::from_utf8(texts)
        .ok()
        .filter(|texts| !has_control(texts))
        .ok_or_else(|| bad("a name is not printable UTF-8"))?;
    let (mut previous, mut blob_end, mut named) = (0, 0, 0);
    for at in 0..names.len() {
        let (index, text) = names
            .entry(at)
            .ok_or_else(|| bad("an entry is out of range"))?;
        if index >= object_count || index < previous {
            return Err(bad("objects are not ascending below the object count"));
        }
        if text.start != blob_end || !(1..=MAX_NAME_LEN).contains(&text.len()) {
            return Err(bad("names do not tile the blob"));
        }
        named += usize::from(at == 0 || index != previous);
        (previous, blob_end) = (index, text.end);
        if blob_end > texts.len() {
            return Err(bad("a name is past the blob"));
        }
        if !printable.is_char_boundary(blob_end) {
            return Err(bad("a name is not printable UTF-8"));
        }
    }
    if blob_end != names.texts.len() {
        return Err(bad("names do not tile the blob"));
    }
    Ok((names, named))
}

fn read_lines(
    section: &[u8],
    star_count: usize,
    constellation_count: usize,
) -> Result<Vec<Line>, PackError> {
    let bad = |reason| bad_section(CONSTELLATION_LINES, reason);
    let (records, remainder) = section.as_chunks::<LINE_LEN>();
    if !remainder.is_empty() {
        return Err(bad("length is not a whole number of records"));
    }
    if records.len() > MAX_LINES {
        return Err(bad("too many lines"));
    }
    let mut lines: Vec<Line> = Vec::with_capacity(records.len());
    for record in records {
        let read = |at| -> Result<usize, PackError> {
            usize::try_from(u32::from_le_bytes(field(record, at)?))
                .map_err(|_| bad("a star index does not fit in memory"))
        };
        let stars = [read(0)?, read(4)?];
        if stars[0] >= stars[1] || stars[1] >= star_count {
            return Err(bad("a line does not join two stars in order"));
        }
        if lines.last().is_some_and(|previous| previous.stars >= stars) {
            return Err(bad("lines are not strictly ascending"));
        }
        let [constellation, 0, 0, 0] = field(record, 8)? else {
            return Err(bad("a line has padding that is not zero"));
        };
        let constellation = usize::from(constellation);
        if constellation >= constellation_count {
            return Err(bad("a line belongs to no constellation"));
        }
        lines.push(Line {
            stars,
            constellation,
        });
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden.syzp");
    const MANIFEST_ENTRY_KIND: usize = 32;
    const STARS_ENTRY_KIND: usize = 32 + 24;
    const COLOURS_ENTRY_KIND: usize = 32 + 2 * 24;
    const COLOURS_ENTRY_OFFSET: usize = COLOURS_ENTRY_KIND + 8;
    const COLOURS: usize = section_at(GOLDEN, 2);
    const UNKNOWN_SECTION: usize = section_at(GOLDEN, 3);
    const EPHEMERIS_SECTION: usize = section_at(GOLDEN, 4);
    const EPHEMERIS_ENTRY_KIND: usize = 32 + 4 * 24;
    const TIME_ZONES_SECTION: usize = section_at(GOLDEN, 5);
    const TIME_ZONES_ENTRY_KIND: usize = 32 + 5 * 24;
    const DESIGNATIONS_ENTRY_KIND: usize = 32 + 6 * 24;
    const NAMES_ENTRY_KIND: usize = 32 + 7 * 24;
    const LINES_SECTION: usize = section_at(GOLDEN, 8);
    const LINES_ENTRY_KIND: usize = 32 + 8 * 24;
    const CONSTELLATIONS_SECTION: usize = section_at(GOLDEN, 9);
    const CONSTELLATIONS_ENTRY_KIND: usize = 32 + 9 * 24;
    const BOUNDARIES_SECTION: usize = section_at(GOLDEN, 10);
    const BOUNDARIES_ENTRY_KIND: usize = 32 + 10 * 24;
    const NICKNAMES_SECTION: usize = section_at(GOLDEN, 11);
    const NICKNAMES_ENTRY_KIND: usize = 32 + 11 * 24;
    const METEOR_SHOWERS_SECTION: usize = section_at(GOLDEN, 12);
    const METEOR_SHOWERS_ENTRY_KIND: usize = 32 + 12 * 24;
    const BODY_MAPS_SECTION: usize = section_at(GOLDEN, 13);
    const BODY_MAPS_ENTRY_KIND: usize = 32 + 13 * 24;
    const STAR_FACTS_ENTRY_KIND: usize = 32 + 14 * 24;
    const SPECTRAL_TYPES_ENTRY_KIND: usize = 32 + 15 * 24;
    const STAR_DESIGNATIONS_ENTRY_KIND: usize = 32 + 16 * 24;
    const SERIES_LEN: usize = 32 + 16 + 4 + 3 * 5;

    pub const fn section_at(pack: &[u8], entry: usize) -> usize {
        let at = 32 + 24 * entry + 8;
        pack[at] as usize | (pack[at + 1] as usize) << 8
    }

    pub fn with_last_object(pack: &[u8], entry: usize, object: u8) -> Vec<u8> {
        let start = section_at(pack, entry);
        let table = &pack[start..];
        let row_width: usize = table[32..35].iter().map(|&width| usize::from(width)).sum();
        let first_bit = (usize::from(table[0]) - 1) * row_width;
        let mut pack = pack.to_vec();
        for place in 0..usize::from(table[32]) {
            let (bit, is_set) = (first_bit + place, object >> place & 1);
            let byte = &mut pack[start + 35 + bit / 8];
            *byte = *byte & !(1 << (bit % 8)) | is_set << (bit % 8);
        }
        resealed(pack, entry)
    }

    pub fn table_of<const N: usize>(rows: &[[i32; N]]) -> Vec<u8> {
        let count = |count: usize| u32::try_from(count).unwrap().to_le_bytes();
        let mut table = [count(rows.len()), count(1), count(N), count(0)].concat();
        for row in rows {
            table.extend([0; 4]);
            table.extend(row.iter().flat_map(|value| value.to_le_bytes()));
            table.extend([0; N]);
        }
        table
    }

    pub fn assert_near(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} is not within {tolerance} of {expected}"
        );
    }

    pub fn all(names: Names<'_>) -> Vec<(usize, &str)> {
        names.iter().collect()
    }

    fn assert_colour_near(actual: [f64; 3], expected: [f64; 3]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert_near(actual, expected, 1e-9);
        }
    }

    fn patched(offset: usize, bytes: &[u8]) -> Vec<u8> {
        let mut pack = GOLDEN.to_vec();
        pack[offset..offset + bytes.len()].copy_from_slice(bytes);
        pack
    }

    pub fn section_patched(pack: &[u8], entry: usize, offset: usize, bytes: &[u8]) -> Vec<u8> {
        let mut pack = pack.to_vec();
        let section: u64 = u64::from_le_bytes(field(&pack, 32 + 24 * entry + 8).unwrap());
        let start = usize::try_from(section).unwrap() + offset;
        pack[start..start + bytes.len()].copy_from_slice(bytes);
        resealed(pack, entry)
    }

    pub fn resealed(mut pack: Vec<u8>, entry: usize) -> Vec<u8> {
        let entry = 32 + 24 * entry;
        let read =
            |at: usize| usize::try_from(u64::from_le_bytes(field(&pack, at).unwrap())).unwrap();
        let (offset, length) = (read(entry + 8), read(entry + 16));
        let crc = crc32(&pack[offset..offset + length]);
        pack[entry + 4..entry + 8].copy_from_slice(&crc.to_le_bytes());
        pack
    }

    #[test]
    fn stars_around_a_place_are_the_ones_a_full_scan_finds() {
        let pack = Pack::open(GOLDEN).unwrap();
        let stars: Vec<_> = (0..).map_while(|index| pack.star(index)).collect();
        assert_eq!(stars.len(), pack.star_count());
        let place = |ra_rad: f64, dec_rad: f64| {
            let (sin, cos) = dec_rad.sin_cos();
            [ra_rad.cos() * cos, ra_rad.sin() * cos, sin]
        };
        let mut found_count = 0;
        for step in 0..2_000 {
            let step = f64::from(step);
            let centre = place(step * 2.4, (step / 1_000.0 - 1.0).asin());
            let reach_rad = step % 40.0 * 0.05;
            let around: Vec<_> = pack
                .stars_around(centre, reach_rad, f64::INFINITY)
                .collect();
            for (index, star) in stars.iter().enumerate() {
                let at = place(star.ra_rad, star.dec_rad);
                let cos_apart: f64 = (0..3).map(|axis| at[axis] * centre[axis]).sum();
                if cos_apart >= reach_rad.cos() {
                    found_count += 1;
                    assert!(around.contains(&(index, *star)), "{index} {step}");
                }
            }
        }
        assert!(found_count > 1_000, "{found_count}");
        let nearest = |reach_rad, limit_mag| {
            let centre = place(stars[0].ra_rad, stars[0].dec_rad);
            let mut around = pack.stars_around(centre, reach_rad, limit_mag);
            (around.next().map(|(index, _)| index), around.count())
        };
        assert_eq!(nearest(1e-6, f64::INFINITY), (Some(0), 0));
        assert_eq!(nearest(PI, f64::INFINITY), (Some(0), stars.len() - 1));
        assert_eq!(nearest(PI, stars[0].v_mag - 1.0), (None, 0));
    }

    #[test]
    fn reads_golden_pack() {
        let pack = Pack::open(GOLDEN).unwrap();
        let stars: Vec<Star> = (0..).map_while(|index| pack.star(index)).collect();
        assert_eq!((stars.len(), pack.star_count()), (4, 4));
        for (star, v_mag) in stars.iter().zip([-1.46, -1.0, 3.5, 8.0]) {
            assert_near(star.v_mag, v_mag, 1e-3);
        }

        assert_near(stars[0].ra_rad, 101.2875_f64.to_radians(), 1e-9);
        assert_near(stars[0].dec_rad, (-16.7161_f64).to_radians(), 1e-9);
        assert_near(stars[0].b_v_mag.unwrap(), -0.03, 1e-3);
        assert_near(stars[0].pm_ra_cosdec_mas_per_yr, -546.01, 1e-3);
        assert_near(stars[0].pm_dec_mas_per_yr, -1223.07, 1e-3);

        assert_near(stars[2].ra_rad, 0.0, 1e-9);
        assert_near(stars[2].dec_rad, FRAC_PI_2, 1e-9);

        assert_near(stars[3].ra_rad, PI, 1e-9);
        assert_near(stars[3].dec_rad, -FRAC_PI_2, 1e-9);
        assert_eq!(stars[3].b_v_mag, None);
    }

    #[test]
    fn reads_star_facts() {
        let pack = Pack::open(GOLDEN).unwrap();
        let nothing = StarFacts::default();
        assert_eq!(
            [0, 1, 2, 3].map(|index| pack.star_facts(index).unwrap()),
            [
                StarFacts {
                    hd: 48_915,
                    sao: 151_881,
                    hr: 2_491,
                    distance_ly: Some(8.5),
                    exact: true,
                    spectral_type: Some(0),
                },
                StarFacts {
                    distance_ly: Some(500.0),
                    spectral_type: Some(1),
                    ..nothing
                },
                StarFacts {
                    hd: 7,
                    spectral_type: Some(0),
                    ..nothing
                },
                nothing,
            ]
        );
        assert_eq!(pack.star_facts(4), None);
        assert_eq!(all(pack.spectral_types()), [(0, "A0m"), (1, "M4")]);
        assert_eq!(all(pack.star_designations()), [(0, "α CMa"), (0, "9 CMa")]);
        assert_eq!(pack.star_designations().of(0).count(), 2);
        assert_eq!(pack.star_designations().of(1).count(), 0);
        assert_eq!(pack.star_designations().get(1), Some((0, "9 CMa")));
    }

    #[test]
    fn rejects_bad_star_facts() {
        let bad = |reason: &str| Some(bad_section(STAR_FACTS, reason));
        let good = [
            48_915,
            151_881,
            8.5_f32.to_bits().cast_signed(),
            1,
            2_491,
            1,
        ];
        let tables = |[hd, sao, distance, exact, hr, spectral_type]: [i32; 6], count: usize| {
            let numbers = [hd, sao, hr].map(|number| table_of(&vec![[number]; count]));
            let others = table_of(&vec![[distance, exact, spectral_type]; count]);
            [numbers.concat(), others].concat()
        };
        let check = |row: [i32; 6]| check_star_facts(&tables(row, 4), 4, 2);
        assert_eq!(check(good), Ok(()));
        for (column, value) in [
            (0, 359_084),
            (0, -1),
            (1, 258_998),
            (2, -1),
            (2, 0),
            (2, f32::INFINITY.to_bits().cast_signed()),
            (2, f32::NAN.to_bits().cast_signed()),
            (4, 9_111),
            (5, 3),
            (5, -1),
        ] {
            let mut row = good;
            row[column] = value;
            assert_eq!(
                check(row).err(),
                bad("a value is out of range"),
                "{column} {value}"
            );
        }
        assert_eq!(
            check_star_facts(&tables(good, 3), 4, 2).err(),
            bad("not a row for every star")
        );
        let uneven = [
            table_of(&[[1]; 3]),
            tables(good, 4)[table_of(&[[1]; 4]).len()..].to_vec(),
        ];
        assert_eq!(
            check_star_facts(&uneven.concat(), 4, 2).err(),
            bad("not a row for every star")
        );
        let gap = [table_of(&[[0, 0, 1], [2, 1, 1]]), b"AB".to_vec()].concat();
        assert_eq!(
            read_spectral_types(&gap).err(),
            Some(bad_section(
                SPECTRAL_TYPES,
                "types are not numbered in order"
            ))
        );
        for (entry, kind) in [
            (STAR_FACTS_ENTRY_KIND, STAR_FACTS),
            (SPECTRAL_TYPES_ENTRY_KIND, SPECTRAL_TYPES),
            (STAR_DESIGNATIONS_ENTRY_KIND, STAR_DESIGNATIONS),
        ] {
            assert_eq!(
                Pack::open(&patched(entry, &98_u32.to_le_bytes())).err(),
                Some(PackError::MissingSection { kind })
            );
        }
    }

    #[test]
    fn colour_lookup_interpolates_and_clamps() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_colour_near(pack.star_colours().linear(Some(0.0)), [0.0, 0.5, 0.5]);
        assert_colour_near(pack.star_colours().linear(Some(-5.0)), [0.0, 0.0, 1.0]);
        assert_colour_near(pack.star_colours().linear(Some(9.0)), [1.0, 0.0, 0.0]);
        assert_colour_near(pack.star_colours().linear(None), [0.15, 0.85, 0.0]);
        assert_colour_near(
            pack.star_colours().linear(Some(f64::NAN)),
            [0.15, 0.85, 0.0],
        );
    }

    #[test]
    fn every_truncation_is_rejected() {
        for length in 0..GOLDEN.len() {
            assert!(Pack::open(&GOLDEN[..length]).is_err(), "length {length}");
        }
    }

    #[test]
    fn flipped_bytes_never_panic() {
        for (index, byte) in GOLDEN.iter().enumerate() {
            let pack = patched(index, &[byte ^ 0xFF]);
            let section = (4..17).rfind(|&entry| index >= section_at(GOLDEN, entry));
            let pack = match section {
                Some(entry) => resealed(pack, entry),
                None => pack,
            };
            let Ok(pack) = Pack::open(&pack) else {
                continue;
            };
            for row in pack.boundaries() {
                assert!(row.ra_from_s < row.ra_to_s && row.constellation < 2);
            }
            for constellation in pack.constellations() {
                assert!(!constellation.name.is_empty() && constellation.dec_rad.abs() <= 1.571);
            }
            for star in (0..pack.star_count()).filter_map(|index| pack.star(index)) {
                assert!(star.ra_rad.is_finite() && star.dec_rad.is_finite());
                assert!(star.v_mag.is_finite());
                assert!(star.b_v_mag.is_none_or(f64::is_finite));
                let colour = pack.star_colours().linear(star.b_v_mag);
                assert!(colour.iter().all(|channel| (0.0..=1.0).contains(channel)));
            }
            let count = pack.star_count();
            assert!((0..count).all(|index| pack.designation(index).is_some()));
            for index in 0..count {
                let facts = pack.star_facts(index).unwrap();
                assert!(
                    facts
                        .distance_ly
                        .is_none_or(|distance| distance.is_finite())
                );
                let types = pack.spectral_types();
                assert!(
                    facts
                        .spectral_type
                        .is_none_or(|index| usize::from(index) < types.len())
                );
            }
            for (star, name) in pack.star_designations().iter() {
                assert!(star < count && !name.is_empty());
            }
            for (star, name) in pack.names().iter() {
                assert!(star < count && !name.is_empty());
            }
            for (object, name) in pack.nicknames().iter() {
                assert!(object < count + 2 && !name.is_empty());
            }
            for shower in pack.meteor_showers() {
                assert!(!shower.name.is_empty() && shower.zenithal_hourly_rate > 0);
                assert!(shower.radiant_dec_rad.abs() <= 1.571);
                assert!((0.0..TAU).contains(&shower.radiant_ra_rad));
                assert!((0.0..TAU).contains(&shower.peak_solar_longitude_rad));
            }
            for (_, map) in pack.body_maps() {
                assert!(!map.is_empty());
            }
            for line in pack.lines() {
                assert!(line.stars[0] < line.stars[1] && line.stars[1] < count);
                assert!(line.constellation < pack.constellations().len());
            }
            for b_v_mag in [None, Some(-1e9), Some(0.0), Some(1e9)] {
                let colour = pack.star_colours().linear(b_v_mag);
                assert!(
                    colour.iter().all(|channel| (0.0..=1.0).contains(channel)),
                    "byte {index}: {colour:?}"
                );
            }
        }
    }

    #[test]
    fn rejects_invalid_section_contents() {
        let bad_colours = |reason: &str| Some(bad_section(STAR_COLOURS, reason));
        let cases = [
            (
                resealed(patched(COLOURS + 4, &0.0_f32.to_le_bytes()), 2),
                bad_colours("start or step is not usable"),
            ),
            (
                resealed(patched(COLOURS + 8, &1_u32.to_le_bytes()), 2),
                bad_colours("fewer than two rows"),
            ),
            (
                resealed(patched(COLOURS + 8, &4_u32.to_le_bytes()), 2),
                bad_colours("length does not match the row count"),
            ),
            (
                resealed(patched(COLOURS + 16, &2.0_f32.to_le_bytes()), 2),
                bad_colours("a value is outside [0, 1]"),
            ),
            (
                resealed(patched(COLOURS + 16, &f32::NAN.to_le_bytes()), 2),
                bad_colours("a value is outside [0, 1]"),
            ),
            (
                patched(COLOURS_ENTRY_OFFSET, &(COLOURS as u64 + 4).to_le_bytes()),
                Some(bad_layout("section 3 is not 8-byte aligned")),
            ),
            (
                patched(COLOURS_ENTRY_OFFSET, &(COLOURS as u64 - 16).to_le_bytes()),
                Some(bad_layout("section 3 overlaps its predecessor")),
            ),
        ];
        for (pack, expected) in cases {
            assert_eq!(Pack::open(&pack).err(), expected);
        }
        let star = |dec| [0, dec, 0, 0, 0, 0];
        assert_eq!(star_zones(&table_of(&[star(-(1 << 30))])), Ok(vec![0]));
        assert_eq!(
            star_zones(&table_of(&[star((1 << 30) + 1)])).err(),
            Some(bad_section(STARS, "a value is out of range"))
        );
        assert_eq!(
            star_zones(&[table_of(&[star(0)]), vec![0]].concat()).err(),
            Some(bad_section(STARS, "not a whole table"))
        );
    }

    #[test]
    fn reads_golden_ephemeris() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_near(pack.earth_moon_mass_ratio(), 81.3, 1e-12);
        let ids: Vec<u32> = pack.series().iter().map(|series| series.naif_id).collect();
        assert_eq!(ids, [10, 1, 2, 3, 4, 5, 6, 7, 8, 301]);
        for series in pack.series() {
            assert_eq!((series.degree, series.segment_count), (0, 1));
        }
        let emb = &pack.series()[3];
        assert_near(emb.start_jd, 2_415_018.5, 1e-9);
        assert_near(emb.interval_days, 73_418.0, 1e-9);
        let mut coefficients = [0.0; 3];
        assert_eq!(pack.series_segment(3, 0, &mut coefficients), Some(()));
        assert_eq!(pack.series_segment(3, 0, &mut [0.0; 2]), None);
        for (series, segment) in [(3, 1), (3, usize::MAX), (10, 0)] {
            let out = &mut [0.0; 3];
            assert_eq!(pack.series_segment(series, segment, out), None);
        }
        for (actual, expected) in coefficients.into_iter().zip([149_597_870.7, 0.0, 0.0]) {
            assert_near(actual, expected, 8.0);
        }
    }

    #[test]
    fn rejects_invalid_ephemeris() {
        let series = EPHEMERIS_SECTION + 16;
        let table = series + 9 * SERIES_LEN + 32;
        let cases = [
            (
                patched(table + 8, &2_u32.to_le_bytes()),
                "coefficients are not usable",
            ),
            (
                patched(table, &0_u32.to_le_bytes()),
                "coefficients are not usable",
            ),
            (
                patched(EPHEMERIS_SECTION + 8, &65_u32.to_le_bytes()),
                "too many series",
            ),
            (
                patched(series + SERIES_LEN, &10_u32.to_le_bytes()),
                "duplicate body id",
            ),
            (
                patched(EPHEMERIS_SECTION + 8, &9_u32.to_le_bytes()),
                "trailing bytes after the last series",
            ),
            (
                patched(series + 16, &0.0_f64.to_le_bytes()),
                "start, interval or step is not usable",
            ),
            (
                patched(series + 24, &f64::NAN.to_le_bytes()),
                "start, interval or step is not usable",
            ),
            (
                patched(EPHEMERIS_SECTION + 8, &11_u32.to_le_bytes()),
                "series is truncated",
            ),
            (
                patched(table + 12, &1_u32.to_le_bytes()),
                "series is truncated",
            ),
            (
                patched(EPHEMERIS_ENTRY_KIND + 16, &8_u64.to_le_bytes()),
                "shorter than its header",
            ),
            (
                patched(EPHEMERIS_ENTRY_KIND + 16, &26_u64.to_le_bytes()),
                "series is truncated",
            ),
        ];
        for (pack, reason) in cases {
            assert_eq!(
                Pack::open(&resealed(pack, 4)).err(),
                Some(bad_section(EPHEMERIS, reason))
            );
        }
        let one_series = |coefficients: Vec<u8>| {
            let headers = &GOLDEN[EPHEMERIS_SECTION..series + 32];
            let mut section = [headers, &coefficients].concat();
            section[8] = 1;
            read_ephemeris(&section).map(|(_, series)| series[0].0.degree)
        };
        assert_eq!(one_series(table_of(&[[0; 3 * 64]])), Ok(MAX_DEGREE));
        for bad in [table_of(&[[0; 3 * 65]]), table_of(&[[0; 4]])] {
            assert_eq!(
                one_series(bad),
                Err(bad_section(EPHEMERIS, "coefficients are not usable"))
            );
        }
    }

    #[test]
    fn rejects_pack_without_ephemeris() {
        let pack = patched(EPHEMERIS_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 4 })
        );
    }

    #[test]
    fn reads_golden_time_zones() {
        let pack = Pack::open(GOLDEN).unwrap();
        let london = pack.time_zone("Europe/London").unwrap();
        assert_near(london.latitude_rad, 185_430.0 * PI / 648_000.0, 1e-12);
        assert_near(london.longitude_east_rad, -451.0 * PI / 648_000.0, 1e-12);
        assert_eq!(
            pack.time_zone("Asia/Calcutta"),
            pack.time_zone("Asia/Kolkata")
        );
        for name in ["Etc/UTC", "", "europe/london", &"A/".repeat(100)] {
            assert_eq!(pack.time_zone(name), None, "{name}");
        }
    }

    #[test]
    fn rejects_invalid_time_zones() {
        let first = TIME_ZONES_SECTION;
        let second = first + 40;
        let cases = [
            patched(first, &[0x7F]),
            patched(first + 3, &[0]),
            patched(first, b"Zzz\0\0\0\0\0\0\0\0\0\0"),
            patched(second, &GOLDEN[first..first + 32]),
            patched(first, &[0; 32]),
            patched(first + 32, &324_001_i32.to_le_bytes()),
            patched(first + 36, &(-648_001_i32).to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 5)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 5, .. })),
                "case {index}: {error:?}"
            );
        }
    }

    #[test]
    fn rejects_pack_without_time_zones() {
        let pack = patched(TIME_ZONES_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 5 })
        );
    }

    #[test]
    fn reads_golden_designations_and_names() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_eq!(
            [0, 1, 2, 3].map(|index| pack.designation(index).unwrap()),
            [
                Designation::Hipparcos(32349),
                Designation::Hipparcos(87937),
                Designation::Tycho2 {
                    region: 4628,
                    number: 237,
                    component: 1
                },
                Designation::GaiaDr3(3),
            ]
        );
        for index in 0..4 {
            assert_eq!(
                pack.find_star(pack.designation(index).unwrap()),
                Some(index)
            );
        }
        for unknown in [
            Designation::Hipparcos(1),
            Designation::GaiaDr3(4),
            Designation::GaiaDr3(4_628_002_371),
            Designation::Tycho2 {
                region: 4628,
                number: 236,
                component: 11,
            },
        ] {
            assert_eq!(pack.find_star(unknown), None, "{unknown:?}");
        }
        assert_eq!(
            all(pack.names()),
            [(0, "Sirius"), (1, "Barnard\u{2019}s Star")]
        );
    }

    #[test]
    fn rejects_invalid_designations() {
        let check = |row: [i32; 2], number: u64| {
            check_designations(&[&table_of(&[row])[..], &number.to_le_bytes()].concat(), 1)
        };
        let good_long = [
            ([2, 0], 4_628_002_371),
            ([3, 0], 3),
            ([3, 0], (1 << 63) - 1),
        ];
        for (row, number) in [([1, 1], 0), ([1, 120_416], 0)]
            .into_iter()
            .chain(good_long)
        {
            assert_eq!(check(row, number), Ok(()), "{row:?} {number}");
        }
        for (row, number) in [
            ([0, 1], 1),
            ([4, 0], 1),
            ([1, 0], 1),
            ([1, 120_417], 1),
            ([2, 1], 4_628_002_371),
            ([2, -1], 4_628_002_371),
            ([2, 0], 4_628_002_370),
            ([2, 0], 4_628_000_001),
            ([2, 0], 9_538_002_371),
            ([3, 0], 0),
            ([3, 0], 1 << 63),
        ] {
            assert_eq!(
                check(row, number).err(),
                Some(bad_section(DESIGNATIONS, "a designation is out of range")),
                "{row:?} {number}"
            );
        }
        assert_eq!(
            check_designations(&table_of(&[[1, 1]; 3]), 4).err(),
            Some(bad_section(
                DESIGNATIONS,
                "not a designation for every star"
            ))
        );
    }

    #[test]
    fn rejects_invalid_names() {
        let read = |rows: &[[i32; 3]], texts: &[u8]| {
            let section = [&table_of(rows), texts].concat();
            read_names(NAMES, &section, 5).map(|names| names.len())
        };
        assert_eq!(read(&[[0, 0, 3], [0, 3, 2], [4, 5, 1]], b"abcdef"), Ok(3));
        let long = [b'a'; MAX_NAME_LEN + 1];
        assert_eq!(read(&[[0, 0, 64]], &long[1..]), Ok(1));
        assert_eq!(read(&[[0, 0, 2], [0, 2, 2]], b"\xC2\xA0\xC3\x85"), Ok(2));
        let cases: [(&[[i32; 3]], &[u8]); 13] = [
            (&[[5, 0, 1]], b"a"),
            (&[[-1, 0, 1]], b"a"),
            (&[[1, 0, 1], [0, 1, 1]], b"ab"),
            (&[[0, 1, 1]], b"ab"),
            (&[[0, 0, 0]], b""),
            (&[[0, 0, 65]], &long),
            (&[[0, 0, 1]], b"\xFF"),
            (&[[0, 0, 1]], b"\n"),
            (&[[0, 0, 3]], b"a\xC2\x85"),
            (&[[0, 0, 1], [0, 1, 1]], b"\xC3\xA9"),
            (&[[0, 0, 1], [0, 1, 1]], b"a"),
            (&[[0, 0, 2]], b"a"),
            (&[[0, 0, 1]], b"ab"),
        ];
        for (rows, texts) in cases {
            let error = read(rows, texts);
            assert!(
                matches!(error, Err(PackError::BadSection { kind: 7, .. })),
                "{rows:?}: {error:?}"
            );
        }
    }

    #[test]
    fn rejects_pack_without_designations_or_names() {
        for (entry, kind) in [(DESIGNATIONS_ENTRY_KIND, 6), (NAMES_ENTRY_KIND, 7)] {
            let pack = patched(entry, &98_u32.to_le_bytes());
            assert_eq!(
                Pack::open(&pack).err(),
                Some(PackError::MissingSection { kind })
            );
        }
    }

    #[test]
    fn reads_golden_nicknames() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_eq!(all(pack.nicknames()), [(0, "Dog Star"), (5, "Hunter")]);
        let twice = [&table_of(&[[0, 0, 8], [0, 8, 6]]), &b"Dog StarHunter"[..]].concat();
        let names = read_names(NICKNAMES, &twice, 6).unwrap();
        assert_eq!(all(names), [(0, "Dog Star"), (0, "Hunter")]);
    }

    #[test]
    fn rejects_invalid_nicknames() {
        let first_low = NICKNAMES_SECTION + 16 + 4;
        let pack = patched(first_low, &1_i32.to_le_bytes());
        assert_eq!(
            Pack::open(&resealed(pack, 11)).err(),
            Some(bad_section(
                NICKNAMES,
                "objects are not ascending below the object count"
            ))
        );
        let pack = patched(NICKNAMES_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 11 })
        );
    }

    #[test]
    fn reads_golden_meteor_showers() {
        let pack = Pack::open(GOLDEN).unwrap();
        let [lyrids, aquariids] = pack.meteor_showers()[..] else {
            panic!("{:?}", pack.meteor_showers());
        };
        assert_eq!((lyrids.name, lyrids.zenithal_hourly_rate), ("Lyrids", 21));
        assert_near(lyrids.radiant_ra_rad, 270.0_f64.to_radians(), 1e-9);
        assert_near(lyrids.radiant_dec_rad, 30.0_f64.to_radians(), 1e-9);
        assert_near(lyrids.peak_solar_longitude_rad, FRAC_PI_4, 1e-9);
        assert_eq!(aquariids.name.len(), METEOR_SHOWER_NAME_LEN);
        assert_eq!(
            (aquariids.name, aquariids.zenithal_hourly_rate),
            ("Southern Delta Aquariids", 30)
        );
        assert_near(aquariids.radiant_ra_rad, 315.0_f64.to_radians(), 1e-9);
        assert_near(aquariids.radiant_dec_rad, -FRAC_PI_4, 1e-9);
        assert_near(
            aquariids.peak_solar_longitude_rad,
            120.0_f64.to_radians(),
            1e-9,
        );
    }

    #[test]
    fn rejects_invalid_meteor_showers() {
        let first = METEOR_SHOWERS_SECTION;
        let cases = [
            patched(METEOR_SHOWERS_ENTRY_KIND + 16, &79_u64.to_le_bytes()),
            patched(first, &[0; 24]),
            patched(first, &[0xFF]),
            patched(first, &[0x07]),
            patched(first + 23, b"x"),
            patched(first + 28, &(2_i32.pow(30) + 1).to_le_bytes()),
            patched(first + 28, &(-(2_i32.pow(30)) - 1).to_le_bytes()),
            patched(first + 36, &0_u16.to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 12)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 12, .. })),
                "case {index}: {error:?}"
            );
        }
        let record = &GOLDEN[first..first + METEOR_SHOWER_LEN];
        assert!(read_meteor_showers(&record.repeat(MAX_METEOR_SHOWERS)).is_ok());
        assert_eq!(
            read_meteor_showers(&record.repeat(MAX_METEOR_SHOWERS + 1)).err(),
            Some(bad_section(METEOR_SHOWERS, "too many meteor showers"))
        );
        let pack = patched(METEOR_SHOWERS_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 12 })
        );
    }

    #[test]
    fn reads_golden_maps() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_eq!(
            pack.body_maps().collect::<Vec<_>>(),
            [(4, b"Jupiter".as_slice()), (9, b"ring".as_slice())]
        );
    }

    #[test]
    fn rejects_invalid_maps() {
        let first = BODY_MAPS_SECTION;
        let cases = [
            patched(BODY_MAPS_ENTRY_KIND + 16, &7_u64.to_le_bytes()),
            patched(BODY_MAPS_ENTRY_KIND + 16, &34_u64.to_le_bytes()),
            patched(first, &1_u32.to_le_bytes()),
            patched(first, &3_u32.to_le_bytes()),
            patched(first, &17_u32.to_le_bytes()),
            patched(first, &u32::MAX.to_le_bytes()),
            patched(first + 8, &9_u32.to_le_bytes()),
            patched(first + 8, &10_u32.to_le_bytes()),
            patched(first + 12, &0_u32.to_le_bytes()),
            patched(first + 12, &6_u32.to_le_bytes()),
            patched(first + 12, &8_u32.to_le_bytes()),
            patched(first + 20, &u32::MAX.to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 13)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 13, .. })),
                "case {index}: {error:?}"
            );
        }
        let large = |length: u32| {
            let header = [1_u32, 0, 4, length].map(u32::to_le_bytes).concat();
            let map = vec![0; usize::try_from(length).unwrap()];
            read_body_maps(&[header, map].concat()).map(|maps| maps.len())
        };
        assert_eq!(large(1 << 20), Ok(1));
        assert!(large((1 << 20) + 1).is_err());
    }

    #[test]
    fn rejects_pack_without_maps() {
        let pack = patched(BODY_MAPS_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 13 })
        );
    }

    #[test]
    fn reads_golden_lines() {
        let line = |stars, constellation| Line {
            stars,
            constellation,
        };
        assert_eq!(
            Pack::open(GOLDEN).unwrap().lines(),
            [line([0, 1], 1), line([1, 2], 0)]
        );
    }

    #[test]
    fn rejects_invalid_lines() {
        let second = LINES_SECTION + LINE_LEN;
        let cases = [
            patched(LINES_ENTRY_KIND + 16, &23_u64.to_le_bytes()),
            patched(second + 8, &[2]),
            patched(second + 9, &[1]),
            patched(second + 4, &4_u32.to_le_bytes()),
            patched(second + 4, &1_u32.to_le_bytes()),
            patched(second + 4, &0_u32.to_le_bytes()),
            patched(LINES_SECTION, &[0; 8]),
            patched(second, &GOLDEN[LINES_SECTION..second - 4]),
            patched(LINES_SECTION, &[1, 0, 0, 0, 3, 0, 0, 0]),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 8)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 8, .. })),
                "case {index}: {error:?}"
            );
        }
    }

    #[test]
    fn rejects_too_many_lines() {
        let section = [0; (MAX_LINES + 1) * LINE_LEN];
        assert_eq!(
            read_lines(&section, 4, 1).err(),
            Some(bad_section(CONSTELLATION_LINES, "too many lines"))
        );
    }

    #[test]
    fn rejects_pack_without_lines() {
        let pack = patched(LINES_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 8 })
        );
    }

    #[test]
    fn reads_golden_constellations() {
        let pack = Pack::open(GOLDEN).unwrap();
        let [bootes, orion] = pack.constellations()[..] else {
            panic!("{:?}", pack.constellations());
        };
        assert_eq!((bootes.abbreviation, bootes.name), ("Boo", "Boötes"));
        assert_eq!((orion.abbreviation, orion.name), ("Ori", "Orion"));
        assert_near(bootes.ra_rad, 0.0, 1e-9);
        assert_near(orion.ra_rad, FRAC_PI_2, 1e-9);
        assert_near(orion.dec_rad, 0.0, 1e-9);
        assert_eq!(
            pack.boundaries(),
            [
                BoundaryRow {
                    ra_from_s: 0,
                    ra_to_s: 86_400,
                    dec_arcmin: 0,
                    constellation: 0,
                },
                BoundaryRow {
                    ra_from_s: 0,
                    ra_to_s: 86_400,
                    dec_arcmin: -5_400,
                    constellation: 1,
                },
            ]
        );
    }

    #[test]
    fn rejects_invalid_constellations() {
        let second = CONSTELLATIONS_SECTION + CONSTELLATION_LEN;
        let cases = [
            patched(CONSTELLATIONS_SECTION + 4, &[0xFF]),
            patched(CONSTELLATIONS_SECTION + 4, &[0x07]),
            patched(CONSTELLATIONS_SECTION + 4 + 20, b"x"),
            patched(CONSTELLATIONS_SECTION + 4, &[0; 24]),
            patched(CONSTELLATIONS_SECTION, &[0; 4]),
            patched(CONSTELLATIONS_SECTION + 3, b"t"),
            patched(second, b"Boo"),
            patched(second + 32, &(2_i32.pow(30) + 1).to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 9)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 9, .. })),
                "case {index}: {error:?}"
            );
        }
        let pack = patched(CONSTELLATIONS_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 9 })
        );
    }

    #[test]
    fn rejects_invalid_boundaries() {
        let second = BOUNDARIES_SECTION + BOUNDARY_LEN;
        let cases = [
            patched(BOUNDARIES_SECTION, &86_400_u32.to_le_bytes()),
            patched(BOUNDARIES_SECTION + 4, &86_401_u32.to_le_bytes()),
            patched(BOUNDARIES_SECTION + 8, &5_401_i16.to_le_bytes()),
            patched(BOUNDARIES_SECTION + 8, &(-5_401_i16).to_le_bytes()),
            patched(BOUNDARIES_SECTION + 10, &[2]),
            patched(second + 8, &0_i16.to_le_bytes()),
            patched(second + 8, &(-5_399_i16).to_le_bytes()),
            patched(second, &1_u32.to_le_bytes()),
            patched(second + 4, &86_399_u32.to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 10)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 10, .. })),
                "case {index}: {error:?}"
            );
        }
        let pack = patched(BOUNDARIES_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 10 })
        );
    }

    #[test]
    fn reads_golden_sources() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_eq!(
            pack.sources(),
            [Source {
                title: "Test stars, CC0 1.0",
                credit: "Syzygy",
            }]
        );
    }

    #[test]
    fn rejects_invalid_manifests() {
        let sections: [&[u8]; 7] = [
            b"source: \xff\ncredit: b\n",
            b"source: a\n",
            b"source: a\nsource: b\ncredit: c\n",
            b"source: a\npack: b\ncredit: c\n",
            b"credit: a\n",
            b"source: a\ncredit: b\ncredit: c\n",
            b"source a\n",
        ];
        for section in sections {
            let error = read_sources(section).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 1, .. })),
                "{section:?}: {error:?}"
            );
        }
        let pack = patched(MANIFEST_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 1 })
        );
    }

    #[test]
    fn rejects_newer_major_version() {
        let pack = patched(4, &[1]);
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::UnsupportedFormat { major: 1 })
        );
    }

    #[test]
    fn ignores_unknown_sections() {
        assert!(Pack::open(GOLDEN).is_ok());
        let pack = patched(UNKNOWN_SECTION, b"IGNORE");
        assert!(Pack::open(&pack).is_ok());
    }

    #[test]
    fn rejects_missing_and_duplicate_sections() {
        let missing = patched(STARS_ENTRY_KIND, &99_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&missing).err(),
            Some(PackError::MissingSection { kind: 2 })
        );
        let duplicate = patched(COLOURS_ENTRY_KIND, &2_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&duplicate).err(),
            Some(PackError::DuplicateSection { kind: 2 })
        );
    }
}
