#![forbid(unsafe_code)]

mod crc32;

use crc32::crc32;
use std::f64::consts::{PI, TAU};

const MAGIC: &[u8] = b"SYZP";
const HEADER_LEN: usize = 32;
const TOC_ENTRY_LEN: usize = 24;
const STAR_LEN: usize = 24;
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
const MANIFEST: u32 = 1;
const STARS: u32 = 2;
const STAR_COLOURS: u32 = 3;
const EPHEMERIS: u32 = 4;
const TIME_ZONES: u32 = 5;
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
    pub v_mag: f64,
    pub b_v_mag: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneCentre {
    pub latitude_rad: f64,
    pub longitude_east_rad: f64,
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

#[derive(Clone, Debug)]
pub struct Pack<'a> {
    stars: &'a [[u8; STAR_LEN]],
    colour_start_mag: f64,
    colour_step_mag: f64,
    colours: Vec<[f64; 3]>,
    earth_moon_mass_ratio: f64,
    series: Vec<Series<'a>>,
    zones: &'a [[u8; ZONE_LEN]],
}

impl<'a> Pack<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, PackError> {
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
        let mut stars = None;
        let mut colours = None;
        let mut ephemeris = None;
        let mut zones = None;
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

            let slot = match kind {
                MANIFEST => None,
                STARS => Some(&mut stars),
                STAR_COLOURS => Some(&mut colours),
                EPHEMERIS => Some(&mut ephemeris),
                TIME_ZONES => Some(&mut zones),
                _ => continue,
            };
            if crc32(section) != u32::from_le_bytes(field(entry, 4)?) {
                return Err(PackError::BadChecksum { kind });
            }
            if let Some(slot) = slot
                && slot.replace(section).is_some()
            {
                return Err(PackError::DuplicateSection { kind });
            }
        }

        let stars = stars.ok_or(PackError::MissingSection { kind: STARS })?;
        let colours = colours.ok_or(PackError::MissingSection { kind: STAR_COLOURS })?;
        let ephemeris = ephemeris.ok_or(PackError::MissingSection { kind: EPHEMERIS })?;
        let zones = zones.ok_or(PackError::MissingSection { kind: TIME_ZONES })?;
        let (stars, remainder) = stars.as_chunks::<STAR_LEN>();
        if !remainder.is_empty() {
            return Err(bad_section(
                STARS,
                "length is not a whole number of records",
            ));
        }
        if stars.iter().any(|record| {
            i32::from_le_bytes([record[4], record[5], record[6], record[7]]).unsigned_abs()
                > 1 << 30
        }) {
            return Err(bad_section(STARS, "a declination is past a pole"));
        }
        let (colour_start_mag, colour_step_mag, colours) = read_colours(colours)?;
        let (earth_moon_mass_ratio, series) = read_ephemeris(ephemeris)?;
        let zones = read_zones(zones)?;
        Ok(Self {
            stars,
            colour_start_mag,
            colour_step_mag,
            colours,
            earth_moon_mass_ratio,
            series,
            zones,
        })
    }

    pub fn stars(&self) -> impl ExactSizeIterator<Item = Star> + use<'a> {
        self.stars.iter().map(read_star)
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

    pub fn star_colour(&self, b_v_mag: Option<f64>) -> [f64; 3] {
        let last_row = self.colours.len().saturating_sub(1);
        let position = ((b_v_mag.filter(|mag| !mag.is_nan()).unwrap_or(SUN_B_V_MAG)
            - self.colour_start_mag)
            / self.colour_step_mag)
            .clamp(0.0, last_row as f64);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "position is clamped to the row range"
        )]
        let lower = (position as usize).min(last_row.saturating_sub(1));
        let fraction = position - lower as f64;
        let Some(&[from, to]) = self.colours.get(lower..lower + 2) else {
            return [1.0; 3];
        };
        [0, 1, 2].map(|channel| from[channel] + (to[channel] - from[channel]) * fraction)
    }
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

fn read_star(record: &[u8; STAR_LEN]) -> Star {
    let ra = u32::from_le_bytes([record[0], record[1], record[2], record[3]]);
    let dec = i32::from_le_bytes([record[4], record[5], record[6], record[7]]);
    let v = i16::from_le_bytes([record[20], record[21]]);
    let b_v = i16::from_le_bytes([record[22], record[23]]);
    Star {
        ra_rad: f64::from(ra) * RAD_PER_UNIT,
        dec_rad: f64::from(dec) * RAD_PER_UNIT,
        v_mag: f64::from(v) / 1000.0,
        b_v_mag: (b_v != UNKNOWN_B_V).then(|| f64::from(b_v) / 1000.0),
    }
}

fn read_colours(section: &[u8]) -> Result<(f64, f64, Vec<[f64; 3]>), PackError> {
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
    Ok((start_mag, step_mag, values.as_chunks::<3>().0.to_vec()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden.syzp");
    const STARS_ENTRY_KIND: usize = 32 + 24;
    const COLOURS_ENTRY_KIND: usize = 32 + 2 * 24;
    const STARS_ENTRY_LENGTH: usize = STARS_ENTRY_KIND + 16;
    const COLOURS_ENTRY_OFFSET: usize = COLOURS_ENTRY_KIND + 8;
    const STAR_RECORDS: usize = 0x100;
    const COLOURS: usize = 0x160;
    const UNKNOWN_SECTION: usize = 0x198;
    const EPHEMERIS_SECTION: usize = 424;
    const EPHEMERIS_ENTRY_KIND: usize = 32 + 4 * 24;
    const TIME_ZONES_SECTION: usize = 880;
    const TIME_ZONES_ENTRY_KIND: usize = 32 + 5 * 24;
    const SERIES_LEN: usize = 44;

    fn assert_near(actual: f64, expected: f64, tolerance: f64) {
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

    fn resealed(mut pack: Vec<u8>, entry: usize) -> Vec<u8> {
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

        assert_near(stars[2].ra_rad, 0.0, 1e-9);
        assert_near(stars[2].dec_rad, FRAC_PI_2, 1e-9);

        assert_near(stars[3].ra_rad, PI, 1e-9);
        assert_near(stars[3].dec_rad, -FRAC_PI_2, 1e-9);
        assert_eq!(stars[3].b_v_mag, None);
    }

    #[test]
    fn colour_lookup_interpolates_and_clamps() {
        let pack = Pack::open(GOLDEN).unwrap();
        assert_colour_near(pack.star_colour(Some(0.0)), [0.0, 0.5, 0.5]);
        assert_colour_near(pack.star_colour(Some(-5.0)), [0.0, 0.0, 1.0]);
        assert_colour_near(pack.star_colour(Some(9.0)), [1.0, 0.0, 0.0]);
        assert_colour_near(pack.star_colour(None), [0.15, 0.85, 0.0]);
        assert_colour_near(pack.star_colour(Some(f64::NAN)), [0.15, 0.85, 0.0]);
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
            let pack = if index >= TIME_ZONES_SECTION {
                resealed(pack, 5)
            } else if index >= EPHEMERIS_SECTION {
                resealed(pack, 4)
            } else {
                pack
            };
            let Ok(pack) = Pack::open(&pack) else {
                continue;
            };
            for star in pack.stars() {
                assert!(star.ra_rad.is_finite() && star.dec_rad.is_finite());
                assert!(star.v_mag.is_finite());
                assert!(star.b_v_mag.is_none_or(f64::is_finite));
                let colour = pack.star_colour(star.b_v_mag);
                assert!(colour.iter().all(|channel| (0.0..=1.0).contains(channel)));
            }
            for b_v_mag in [None, Some(-1e9), Some(0.0), Some(1e9)] {
                let colour = pack.star_colour(b_v_mag);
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
                patched(COLOURS_ENTRY_OFFSET, &0x164_u64.to_le_bytes()),
                Some(bad_layout("section 3 is not 8-byte aligned")),
            ),
            (
                patched(COLOURS_ENTRY_OFFSET, &0x158_u64.to_le_bytes()),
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
