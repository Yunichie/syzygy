#![forbid(unsafe_code)]

mod asteroids;
mod cities;
mod crc32;
mod deep_sky;
mod faint;
mod galaxies;
mod tiles;

pub use asteroids::{Asteroid, Asteroids, YearlyOrbit};
pub use cities::{CitiesPack, City};
pub use crc32::crc32;
pub use deep_sky::{DeepSkyKind, DeepSkyObject, DeepSkyPack, Magnitude};
pub use faint::FaintStars;
pub use galaxies::Galaxies;
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
pub use tiles::Tile;

const MAGIC: &[u8] = b"SYZP";
const HEADER_LEN: usize = 32;
const TOC_ENTRY_LEN: usize = 24;
const STAR_LEN: usize = 20;
const COLOURS_HEADER_LEN: usize = 16;
const COLOUR_ROW_LEN: usize = 12;
const EPHEMERIS_HEADER_LEN: usize = 16;
const SERIES_HEADER_LEN: usize = 32;
const MAX_SERIES: usize = 64;
const MAX_DEGREE: usize = 63;
const ZONE_LEN: usize = 40;
const ZONE_NAME_LEN: usize = 32;
const MAX_LATITUDE_ARCSEC: u32 = 324_000;
const MAX_LONGITUDE_ARCSEC: u32 = 648_000;
const DESIGNATION_LEN: usize = 12;
const NAMES_HEADER_LEN: usize = 8;
const NAME_ENTRY_LEN: usize = 12;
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
const STAR_FACTS_LEN: usize = 16;
const MAX_HD: u32 = 359_083;
const MAX_SAO: u32 = 258_997;
const MAX_HR: u16 = 9_110;
const EXACT_DISTANCE: u16 = 1 << 15;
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

#[derive(Clone, Debug)]
pub struct Series<'a> {
    pub naif_id: u32,
    pub start_jd: f64,
    pub interval_days: f64,
    pub degree: usize,
    pub segment_count: usize,
    coefficients: &'a [u8],
}

impl Series<'_> {
    pub fn coefficients(&self) -> impl ExactSizeIterator<Item = f64> + '_ {
        self.coefficients
            .as_chunks::<4>()
            .0
            .iter()
            .map(|value| f64::from(f32::from_le_bytes(*value)))
    }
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

#[derive(Clone, Debug)]
pub struct Pack<'a> {
    sources: Vec<Source<'a>>,
    stars: &'a [[u8; STAR_LEN]],
    star_colours: StarColours,
    earth_moon_mass_ratio: f64,
    series: Vec<Series<'a>>,
    zones: &'a [[u8; ZONE_LEN]],
    designations: &'a [[u8; DESIGNATION_LEN]],
    names: Vec<(usize, &'a str)>,
    lines: Vec<Line>,
    constellations: Vec<Constellation<'a>>,
    boundaries: Vec<BoundaryRow>,
    nicknames: Vec<(usize, &'a str)>,
    meteor_showers: Vec<MeteorShower<'a>>,
    body_maps: Vec<(u32, &'a [u8])>,
    star_facts: Vec<StarFacts>,
    spectral_types: Vec<&'a str>,
    star_designations: Vec<(usize, &'a str)>,
}

impl<'a> Pack<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, PackError> {
        let section = sections(
            bytes,
            &[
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
            ],
        )?;
        let stars = star_records(section(STARS)?)?;
        let (earth_moon_mass_ratio, series) = read_ephemeris(section(EPHEMERIS)?)?;
        let zones = read_zones(section(TIME_ZONES)?)?;
        let designations = read_designations(section(DESIGNATIONS)?, stars.len())?;
        let names = read_names(NAMES, section(NAMES)?, stars.len())?;
        if names.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(bad_section(NAMES, "a star has two names"));
        }
        let constellations = read_constellations(section(CONSTELLATIONS)?)?;
        let lines = read_lines(
            section(CONSTELLATION_LINES)?,
            stars.len(),
            constellations.len(),
        )?;
        let boundaries = read_boundaries(section(CONSTELLATION_BOUNDARIES)?, constellations.len())?;
        let nicknames = read_names(
            NICKNAMES,
            section(NICKNAMES)?,
            stars.len() + constellations.len(),
        )?;
        let spectral_types = read_spectral_types(section(SPECTRAL_TYPES)?)?;
        Ok(Self {
            sources: read_sources(section(MANIFEST)?)?,
            stars,
            star_colours: read_colours(section(STAR_COLOURS)?)?,
            earth_moon_mass_ratio,
            series,
            zones,
            designations,
            names,
            lines,
            constellations,
            boundaries,
            nicknames,
            meteor_showers: read_meteor_showers(section(METEOR_SHOWERS)?)?,
            body_maps: read_body_maps(section(BODY_MAPS)?)?,
            star_facts: read_star_facts(section(STAR_FACTS)?, stars.len(), spectral_types.len())?,
            spectral_types,
            star_designations: read_names(
                STAR_DESIGNATIONS,
                section(STAR_DESIGNATIONS)?,
                stars.len(),
            )?,
        })
    }

    pub fn sources(&self) -> &[Source<'a>] {
        &self.sources
    }

    pub fn stars(&self) -> impl ExactSizeIterator<Item = Star> + use<'a> {
        self.stars.iter().map(read_star)
    }

    pub fn designations(&self) -> impl ExactSizeIterator<Item = Designation> + use<'a> {
        self.designations
            .iter()
            .map(|record| read_designation(record).unwrap_or(Designation::GaiaDr3(0)))
    }

    pub fn names(&self) -> &[(usize, &'a str)] {
        &self.names
    }

    pub fn star_facts(&self) -> &[StarFacts] {
        &self.star_facts
    }

    pub fn spectral_types(&self) -> &[&'a str] {
        &self.spectral_types
    }

    pub fn star_designations(&self) -> &[(usize, &'a str)] {
        &self.star_designations
    }

    pub fn nicknames(&self) -> &[(usize, &'a str)] {
        &self.nicknames
    }

    pub fn meteor_showers(&self) -> &[MeteorShower<'a>] {
        &self.meteor_showers
    }

    pub fn body_maps(&self) -> &[(u32, &'a [u8])] {
        &self.body_maps
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn constellations(&self) -> &[Constellation<'a>] {
        &self.constellations
    }

    pub fn boundaries(&self) -> &[BoundaryRow] {
        &self.boundaries
    }

    pub fn earth_moon_mass_ratio(&self) -> f64 {
        self.earth_moon_mass_ratio
    }

    pub fn series(&self) -> &[Series<'a>] {
        &self.series
    }

    pub fn time_zone(&self, name: &str) -> Option<ZoneCentre> {
        let index = self
            .zones
            .binary_search_by(|zone| zone_name(zone).cmp(name.as_bytes()))
            .ok()?;
        let (latitude_arcsec, longitude_east_arcsec) = zone_arcsec(self.zones.get(index)?);
        Some(ZoneCentre {
            latitude_rad: f64::from(latitude_arcsec) * RAD_PER_ARCSEC,
            longitude_east_rad: f64::from(longitude_east_arcsec) * RAD_PER_ARCSEC,
        })
    }

    pub fn star_colours(&self) -> &StarColours {
        &self.star_colours
    }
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
        if crc32(section) != u32::from_le_bytes(field(entry, 4)?) {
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

fn star_records(section: &[u8]) -> Result<&[[u8; STAR_LEN]], PackError> {
    let (stars, remainder) = section.as_chunks::<STAR_LEN>();
    if !remainder.is_empty() {
        return Err(bad_section(
            STARS,
            "length is not a whole number of records",
        ));
    }
    if stars.iter().any(|record| {
        i32::from_le_bytes([record[4], record[5], record[6], record[7]]).unsigned_abs() > 1 << 30
    }) {
        return Err(bad_section(STARS, "a declination is past a pole"));
    }
    Ok(stars)
}

fn read_star(record: &[u8; STAR_LEN]) -> Star {
    let ra = u32::from_le_bytes([record[0], record[1], record[2], record[3]]);
    let dec = i32::from_le_bytes([record[4], record[5], record[6], record[7]]);
    let pm_ra = i32::from_le_bytes([record[8], record[9], record[10], record[11]]);
    let pm_dec = i32::from_le_bytes([record[12], record[13], record[14], record[15]]);
    let v = i16::from_le_bytes([record[16], record[17]]);
    let b_v = i16::from_le_bytes([record[18], record[19]]);
    Star {
        ra_rad: f64::from(ra) * RAD_PER_UNIT,
        dec_rad: f64::from(dec) * RAD_PER_UNIT,
        pm_ra_cosdec_mas_per_yr: f64::from(pm_ra) / 1000.0,
        pm_dec_mas_per_yr: f64::from(pm_dec) / 1000.0,
        v_mag: f64::from(v) / 1000.0,
        b_v_mag: (b_v != UNKNOWN_B_V).then(|| f64::from(b_v) / 1000.0),
    }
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

fn read_ephemeris(section: &[u8]) -> Result<(f64, Vec<Series<'_>>), PackError> {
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
        let degree = usize::try_from(u32::from_le_bytes(field(header, 4)?))
            .map_err(|_| bad("degree does not fit in memory"))?;
        let segment_count = usize::try_from(u32::from_le_bytes(field(header, 8)?))
            .map_err(|_| bad("segment count does not fit in memory"))?;
        let start_jd = f64::from_le_bytes(field(header, 16)?);
        let interval_days = f64::from_le_bytes(field(header, 24)?);
        if degree > MAX_DEGREE || segment_count == 0 {
            return Err(bad("degree or segment count is not usable"));
        }
        if !start_jd.is_finite() || !interval_days.is_finite() || interval_days <= 0.0 {
            return Err(bad("start or interval is not usable"));
        }
        if series.iter().any(|other: &Series| other.naif_id == naif_id) {
            return Err(bad("duplicate body id"));
        }
        let byte_len = segment_count
            .checked_mul(3 * (degree + 1) * 4)
            .ok_or_else(|| bad("series is too long"))?;
        let (coefficients, tail) = body
            .split_at_checked(byte_len)
            .ok_or_else(|| bad("series is truncated"))?;
        let series_item = Series {
            naif_id,
            start_jd,
            interval_days,
            degree,
            segment_count,
            coefficients,
        };
        if !series_item.coefficients().all(f64::is_finite) {
            return Err(bad("a coefficient is not finite"));
        }
        series.push(series_item);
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

fn read_designations(
    section: &[u8],
    star_count: usize,
) -> Result<&[[u8; DESIGNATION_LEN]], PackError> {
    let (records, remainder) = section.as_chunks::<DESIGNATION_LEN>();
    if records.len() != star_count || !remainder.is_empty() {
        return Err(bad_section(
            DESIGNATIONS,
            "length does not match the star count",
        ));
    }
    if !records
        .iter()
        .all(|record| read_designation(record).is_some())
    {
        return Err(bad_section(DESIGNATIONS, "a designation is out of range"));
    }
    Ok(records)
}

fn read_designation(record: &[u8; DESIGNATION_LEN]) -> Option<Designation> {
    let [catalogue, 0, 0, 0, number @ ..] = *record else {
        return None;
    };
    let number = u64::from_le_bytes(number);
    match catalogue {
        1 => u32::try_from(number)
            .ok()
            .filter(|number| (1..=MAX_HIPPARCOS).contains(number))
            .map(Designation::Hipparcos),
        2 => Some(Designation::Tycho2 {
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
        3 => (1..=MAX_GAIA_DR3)
            .contains(&number)
            .then_some(Designation::GaiaDr3(number)),
        _ => None,
    }
}

fn read_spectral_types(section: &[u8]) -> Result<Vec<&str>, PackError> {
    let types = read_names(SPECTRAL_TYPES, section, usize::from(u16::MAX))?;
    if types
        .iter()
        .enumerate()
        .any(|(at, &(index, _))| at != index)
    {
        return Err(bad_section(
            SPECTRAL_TYPES,
            "types are not numbered in order",
        ));
    }
    Ok(types.into_iter().map(|(_, name)| name).collect())
}

fn read_star_facts(
    section: &[u8],
    star_count: usize,
    type_count: usize,
) -> Result<Vec<StarFacts>, PackError> {
    let (records, remainder) = section.as_chunks::<STAR_FACTS_LEN>();
    if records.len() != star_count || !remainder.is_empty() {
        return Err(bad_section(
            STAR_FACTS,
            "length does not match the star count",
        ));
    }
    records
        .iter()
        .map(|record| {
            let hr = u16::from_le_bytes(field(record, 12)?);
            let distance_ly = f32::from_le_bytes(field(record, 8)?);
            let facts = StarFacts {
                hd: u32::from_le_bytes(field(record, 0)?),
                sao: u32::from_le_bytes(field(record, 4)?),
                hr: hr & !EXACT_DISTANCE,
                distance_ly: (distance_ly > 0.0).then_some(distance_ly),
                exact: hr & EXACT_DISTANCE != 0,
                spectral_type: u16::from_le_bytes(field(record, 14)?).checked_sub(1),
            };
            let in_range = facts.hd <= MAX_HD
                && facts.sao <= MAX_SAO
                && facts.hr <= MAX_HR
                && distance_ly.is_finite()
                && distance_ly >= 0.0
                && (facts.distance_ly.is_some() || !facts.exact)
                && facts
                    .spectral_type
                    .is_none_or(|index| usize::from(index) < type_count);
            in_range
                .then_some(facts)
                .ok_or_else(|| bad_section(STAR_FACTS, "a value is out of range"))
        })
        .collect()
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

fn read_names(
    kind: u32,
    section: &[u8],
    object_count: usize,
) -> Result<Vec<(usize, &str)>, PackError> {
    let bad = |reason| bad_section(kind, reason);
    let (header, rest) = section
        .split_at_checked(NAMES_HEADER_LEN)
        .ok_or_else(|| bad("shorter than its header"))?;
    let count = usize::try_from(u32::from_le_bytes(field(header, 0)?))
        .map_err(|_| bad("name count does not fit in memory"))?;
    let (entries, blob) = count
        .checked_mul(NAME_ENTRY_LEN)
        .and_then(|length| rest.split_at_checked(length))
        .ok_or_else(|| bad("entries are truncated"))?;
    let mut names: Vec<(usize, &str)> = Vec::with_capacity(count);
    let mut blob_end = 0;
    for entry in entries.as_chunks::<NAME_ENTRY_LEN>().0 {
        let read = |at| -> Result<usize, PackError> {
            usize::try_from(u32::from_le_bytes(field(entry, at)?))
                .map_err(|_| bad("an entry does not fit in memory"))
        };
        let (index, offset, length) = (read(0)?, read(4)?, read(8)?);
        if index >= object_count || names.last().is_some_and(|&(previous, _)| index < previous) {
            return Err(bad("objects are not ascending below the object count"));
        }
        if offset != blob_end || !(1..=MAX_NAME_LEN).contains(&length) {
            return Err(bad("names do not tile the blob"));
        }
        blob_end = offset
            .checked_add(length)
            .ok_or_else(|| bad("a name is past the blob"))?;
        let name = blob
            .get(offset..blob_end)
            .ok_or_else(|| bad("a name is past the blob"))?;
        let name = std::str::from_utf8(name)
            .ok()
            .filter(|name| !name.chars().any(char::is_control))
            .ok_or_else(|| bad("a name is not printable UTF-8"))?;
        names.push((index, name));
    }
    if blob_end != blob.len() {
        return Err(bad("names do not tile the blob"));
    }
    Ok(names)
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
    const STARS_ENTRY_LENGTH: usize = STARS_ENTRY_KIND + 16;
    const COLOURS_ENTRY_OFFSET: usize = COLOURS_ENTRY_KIND + 8;
    const STAR_RECORDS: usize = 0x208;
    const COLOURS: usize = 0x258;
    const UNKNOWN_SECTION: usize = 0x290;
    const EPHEMERIS_SECTION: usize = 672;
    const EPHEMERIS_ENTRY_KIND: usize = 32 + 4 * 24;
    const TIME_ZONES_SECTION: usize = 1128;
    const TIME_ZONES_ENTRY_KIND: usize = 32 + 5 * 24;
    const DESIGNATIONS_SECTION: usize = 1288;
    const DESIGNATIONS_ENTRY_KIND: usize = 32 + 6 * 24;
    const NAMES_SECTION: usize = 1336;
    const NAMES_ENTRY_KIND: usize = 32 + 7 * 24;
    const LINES_SECTION: usize = 1392;
    const LINES_ENTRY_KIND: usize = 32 + 8 * 24;
    const CONSTELLATIONS_SECTION: usize = 1416;
    const CONSTELLATIONS_ENTRY_KIND: usize = 32 + 9 * 24;
    const BOUNDARIES_SECTION: usize = 1488;
    const BOUNDARIES_ENTRY_KIND: usize = 32 + 10 * 24;
    const NICKNAMES_SECTION: usize = 1512;
    const NICKNAMES_ENTRY_KIND: usize = 32 + 11 * 24;
    const METEOR_SHOWERS_SECTION: usize = 1560;
    const METEOR_SHOWERS_ENTRY_KIND: usize = 32 + 12 * 24;
    const BODY_MAPS_SECTION: usize = 1640;
    const BODY_MAPS_ENTRY_KIND: usize = 32 + 13 * 24;
    const STAR_FACTS_SECTION: usize = 1680;
    const STAR_FACTS_ENTRY_KIND: usize = 32 + 14 * 24;
    const SPECTRAL_TYPES_SECTION: usize = 1744;
    const SPECTRAL_TYPES_ENTRY_KIND: usize = 32 + 15 * 24;
    const STAR_DESIGNATIONS_SECTION: usize = 1784;
    const STAR_DESIGNATIONS_ENTRY_KIND: usize = 32 + 16 * 24;
    const SERIES_LEN: usize = 44;

    pub fn assert_near(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} is not within {tolerance} of {expected}"
        );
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
    fn reads_golden_pack() {
        let pack = Pack::open(GOLDEN).unwrap();
        let stars: Vec<Star> = pack.stars().collect();
        assert_eq!(pack.stars().len(), 4);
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
            pack.star_facts(),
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
        assert_eq!(pack.spectral_types(), ["A0m", "M4"]);
        assert_eq!(pack.star_designations(), [(0, "α CMa"), (0, "9 CMa")]);
    }

    #[test]
    fn rejects_bad_star_facts() {
        let bad = |reason: &str| Some(bad_section(STAR_FACTS, reason));
        let record = STAR_FACTS_SECTION;
        for bytes in [
            (record, 359_084_u32.to_le_bytes()),
            (record + 4, 258_998_u32.to_le_bytes()),
            (record + 8, f32::NAN.to_le_bytes()),
            (record + 8, (-1.0_f32).to_le_bytes()),
            (record + 8, 0.0_f32.to_le_bytes()),
            (record + 12, [0x97, 0x23, 0, 0]),
            (record + 12, [0, 0, 3, 0]),
        ] {
            let pack = resealed(patched(bytes.0, &bytes.1), 14);
            assert_eq!(
                Pack::open(&pack).err(),
                bad("a value is out of range"),
                "{bytes:?}"
            );
        }
        let short = patched(STAR_FACTS_ENTRY_KIND + 16, &48_u64.to_le_bytes());
        assert_eq!(
            Pack::open(&resealed(short, 14)).err(),
            bad("length does not match the star count")
        );
        let gap = patched(SPECTRAL_TYPES_SECTION + 8, &1_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&resealed(gap, 15)).err(),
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
            let pack = if index >= STAR_DESIGNATIONS_SECTION {
                resealed(pack, 16)
            } else if index >= SPECTRAL_TYPES_SECTION {
                resealed(pack, 15)
            } else if index >= STAR_FACTS_SECTION {
                resealed(pack, 14)
            } else if index >= BODY_MAPS_SECTION {
                resealed(pack, 13)
            } else if index >= METEOR_SHOWERS_SECTION {
                resealed(pack, 12)
            } else if index >= NICKNAMES_SECTION {
                resealed(pack, 11)
            } else if index >= BOUNDARIES_SECTION {
                resealed(pack, 10)
            } else if index >= CONSTELLATIONS_SECTION {
                resealed(pack, 9)
            } else if index >= LINES_SECTION {
                resealed(pack, 8)
            } else if index >= NAMES_SECTION {
                resealed(pack, 7)
            } else if index >= DESIGNATIONS_SECTION {
                resealed(pack, 6)
            } else if index >= TIME_ZONES_SECTION {
                resealed(pack, 5)
            } else if index >= EPHEMERIS_SECTION {
                resealed(pack, 4)
            } else {
                pack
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
            for star in pack.stars() {
                assert!(star.ra_rad.is_finite() && star.dec_rad.is_finite());
                assert!(star.v_mag.is_finite());
                assert!(star.b_v_mag.is_none_or(f64::is_finite));
                let colour = pack.star_colours().linear(star.b_v_mag);
                assert!(colour.iter().all(|channel| (0.0..=1.0).contains(channel)));
            }
            assert_eq!(pack.designations().len(), pack.stars().len());
            assert_eq!(pack.star_facts().len(), pack.stars().len());
            for facts in pack.star_facts() {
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
            for &(star, name) in pack.star_designations() {
                assert!(star < pack.stars().len() && !name.is_empty());
            }
            for &(star, name) in pack.names() {
                assert!(star < pack.stars().len() && !name.is_empty());
            }
            for &(object, name) in pack.nicknames() {
                assert!(object < pack.stars().len() + 2 && !name.is_empty());
            }
            for shower in pack.meteor_showers() {
                assert!(!shower.name.is_empty() && shower.zenithal_hourly_rate > 0);
                assert!(shower.radiant_dec_rad.abs() <= 1.571);
                assert!((0.0..TAU).contains(&shower.radiant_ra_rad));
                assert!((0.0..TAU).contains(&shower.peak_solar_longitude_rad));
            }
            for &(_, map) in pack.body_maps() {
                assert!(!map.is_empty());
            }
            for line in pack.lines() {
                assert!(line.stars[0] < line.stars[1] && line.stars[1] < pack.stars().len());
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
                resealed(patched(STARS_ENTRY_LENGTH, &23_u64.to_le_bytes()), 1),
                Some(bad_section(
                    STARS,
                    "length is not a whole number of records",
                )),
            ),
            (
                resealed(
                    patched(STAR_RECORDS + 4, &(2_i32.pow(30) + 1).to_le_bytes()),
                    1,
                ),
                Some(bad_section(STARS, "a declination is past a pole")),
            ),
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
                patched(COLOURS_ENTRY_OFFSET, &0x244_u64.to_le_bytes()),
                Some(bad_layout("section 3 is not 8-byte aligned")),
            ),
            (
                patched(COLOURS_ENTRY_OFFSET, &0x238_u64.to_le_bytes()),
                Some(bad_layout("section 3 overlaps its predecessor")),
            ),
        ];
        for (pack, expected) in cases {
            assert_eq!(Pack::open(&pack).err(), expected);
        }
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
        let coefficients: Vec<f64> = emb.coefficients().collect();
        assert_eq!(coefficients.len(), 3);
        for (actual, expected) in coefficients.into_iter().zip([149_597_870.7, 0.0, 0.0]) {
            assert_near(actual, expected, 8.0);
        }
    }

    #[test]
    fn rejects_invalid_ephemeris() {
        let series = EPHEMERIS_SECTION + 16;
        let last_series = series + 9 * SERIES_LEN;
        let cases = [
            (
                patched(series + 4, &64_u32.to_le_bytes()),
                "degree or segment count is not usable",
            ),
            (
                patched(series + 8, &0_u32.to_le_bytes()),
                "degree or segment count is not usable",
            ),
            (
                patched(series + 32, &f32::NAN.to_le_bytes()),
                "a coefficient is not finite",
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
                patched(series + 24, &0.0_f64.to_le_bytes()),
                "start or interval is not usable",
            ),
            (
                patched(EPHEMERIS_SECTION + 8, &11_u32.to_le_bytes()),
                "series is truncated",
            ),
            (
                patched(last_series + 4, &1_u32.to_le_bytes()),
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
            pack.designations().collect::<Vec<_>>(),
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
        assert_eq!(pack.names(), [(0, "Sirius"), (1, "Barnard\u{2019}s Star")]);
    }

    #[test]
    fn rejects_invalid_designations() {
        let first = DESIGNATIONS_SECTION;
        let tycho = first + 2 * 12;
        let gaia = first + 3 * 12;
        let cases = [
            patched(first, &[0]),
            patched(first, &[4]),
            patched(first + 4, &0_u64.to_le_bytes()),
            patched(first + 4, &120_417_u64.to_le_bytes()),
            patched(first + 1, &[1]),
            patched(tycho + 4, &4_628_002_370_u64.to_le_bytes()),
            patched(gaia + 4, &(1_u64 << 63).to_le_bytes()),
            patched(DESIGNATIONS_ENTRY_KIND + 16, &36_u64.to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 6)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 6, .. })),
                "case {index}: {error:?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_names() {
        let first = NAMES_SECTION + 8;
        let second = first + 12;
        let blob = second + 12;
        let cases = [
            patched(NAMES_SECTION, &3_u32.to_le_bytes()),
            patched(second, &4_u32.to_le_bytes()),
            patched(second, &0_u32.to_le_bytes()),
            patched(first, &3_u32.to_le_bytes()),
            patched(first + 4, &1_u32.to_le_bytes()),
            patched(first + 8, &0_u32.to_le_bytes()),
            patched(first + 8, &65_u32.to_le_bytes()),
            patched(blob, &[0xFF]),
            patched(blob, b"\n"),
            patched(second + 8, &17_u32.to_le_bytes()),
            patched(second + 8, &15_u32.to_le_bytes()),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 7)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 7, .. })),
                "case {index}: {error:?}"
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
        assert_eq!(pack.nicknames(), [(0, "Dog Star"), (5, "Hunter")]);
        let second = NICKNAMES_SECTION + 8 + 12;
        let pack = resealed(patched(second, &0_u32.to_le_bytes()), 11);
        let pack = Pack::open(&pack).unwrap();
        assert_eq!(pack.nicknames(), [(0, "Dog Star"), (0, "Hunter")]);
    }

    #[test]
    fn rejects_invalid_nicknames() {
        let first = NICKNAMES_SECTION + 8;
        let second = first + 12;
        let cases = [
            patched(NICKNAMES_SECTION, &3_u32.to_le_bytes()),
            patched(second, &6_u32.to_le_bytes()),
            patched(first, &6_u32.to_le_bytes()),
            patched(first + 8, &7_u32.to_le_bytes()),
            patched(second + 12, &[0xFF]),
        ];
        for (index, pack) in cases.into_iter().enumerate() {
            let error = Pack::open(&resealed(pack, 11)).err();
            assert!(
                matches!(error, Some(PackError::BadSection { kind: 11, .. })),
                "case {index}: {error:?}"
            );
        }
        let pack = patched(NICKNAMES_ENTRY_KIND, &98_u32.to_le_bytes());
        assert_eq!(
            Pack::open(&pack).err(),
            Some(PackError::MissingSection { kind: 11 })
        );
    }

    #[test]
    fn reads_golden_meteor_showers() {
        let pack = Pack::open(GOLDEN).unwrap();
        let [lyrids, aquariids] = pack.meteor_showers() else {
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
            pack.body_maps(),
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
        let [bootes, orion] = pack.constellations() else {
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
