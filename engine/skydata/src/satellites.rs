use std::ops::Range;

use crate::table::Table;
use crate::{
    MANIFEST, Names, PackError, bad_section, range_in, read_counted_names, read_sources, sections,
};

const SATELLITES: u32 = 37;
const SATELLITE_NAMES: u32 = 38;
const COLUMNS: usize = 14;
const YEAR_2000_UNIX_S: i64 = 946_684_800;
const MINUTE_US: i32 = 60_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SatelliteKind {
    Station,
    RocketBody,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SatelliteElements {
    pub epoch_unix_us: i64,
    pub mean_motion_turns_per_day: f64,
    pub eccentricity: f64,
    pub inclination_deg: f64,
    pub node_deg: f64,
    pub perigee_deg: f64,
    pub mean_anomaly_deg: f64,
    pub drag_per_earth_radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Satellite {
    pub number: u32,
    pub launch_year: u16,
    pub kind: SatelliteKind,
    pub is_bright: bool,
    pub standard_mag: f64,
    pub elements: SatelliteElements,
}

#[derive(Clone, Debug)]
pub struct Satellites<B> {
    bytes: B,
    satellites: Range<usize>,
    names: Range<usize>,
    newest_epoch_unix_us: i64,
    credits: Vec<(Box<str>, Box<str>)>,
}

impl<B: AsRef<[u8]>> Satellites<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(pack, &[MANIFEST, SATELLITES, SATELLITE_NAMES])?;
        let credits = read_sources(section(MANIFEST)?)?
            .iter()
            .map(|source| (source.title.into(), source.credit.into()))
            .collect();
        let bad = |reason| bad_section(SATELLITES, reason);
        let table = Table::whole(section(SATELLITES)?).ok_or_else(|| bad("not a whole table"))?;
        let newest_epoch_unix_us = newest_epoch_unix_us((0..table.len()).map(|row| table.get(row)))
            .ok_or_else(|| bad("a value is out of range"))?;
        let (_, named) =
            read_counted_names(SATELLITE_NAMES, section(SATELLITE_NAMES)?, table.len())?;
        if named != table.len() {
            return Err(bad_section(SATELLITE_NAMES, "a satellite has no name"));
        }
        let [satellites, names] = [
            range_in(pack, section(SATELLITES)?)?,
            range_in(pack, section(SATELLITE_NAMES)?)?,
        ];
        drop(section);
        Ok(Self {
            satellites,
            names,
            newest_epoch_unix_us,
            credits,
            bytes,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn satellite_count(&self) -> usize {
        self.table().unwrap_or_default().len()
    }

    pub fn satellite(&self, index: usize) -> Option<Satellite> {
        read_satellite(self.table()?.get(index)?)
    }

    pub fn find(&self, number: u32) -> Option<usize> {
        let wanted = i32::try_from(number).ok()?;
        let table = self.table()?;
        let index = table.first_at_least(wanted);
        let [found, ..] = table.get::<COLUMNS>(index)?;
        (found == wanted).then_some(index)
    }

    pub fn names(&self) -> Names<'_> {
        Names::of_section(self.section(&self.names))
    }

    pub fn name(&self, index: usize) -> Option<&str> {
        self.names().of(index).next()
    }

    pub fn newest_epoch_unix_ms(&self) -> i64 {
        self.newest_epoch_unix_us / 1_000
    }

    pub fn credits(&self) -> &[(Box<str>, Box<str>)] {
        &self.credits
    }

    fn table(&self) -> Option<Table<'_>> {
        Table::whole(self.section(&self.satellites))
    }

    fn section(&self, range: &Range<usize>) -> &[u8] {
        let section = self.bytes.as_ref().get(range.clone());
        section.unwrap_or_default()
    }
}

fn newest_epoch_unix_us(rows: impl Iterator<Item = Option<[i32; COLUMNS]>>) -> Option<i64> {
    let (mut previous, mut newest) = (None, None);
    for row in rows {
        let satellite = read_satellite(row?)?;
        if previous >= Some(satellite.number) {
            return None;
        }
        previous = Some(satellite.number);
        newest = newest.max(Some(satellite.elements.epoch_unix_us));
    }
    newest
}

fn read_satellite(row: [i32; COLUMNS]) -> Option<Satellite> {
    let [
        number,
        epoch_minute,
        epoch_us,
        motion,
        eccentricity,
        inclination,
        node,
        perigee,
        mean_anomaly,
        drag,
        drag_scale,
        launch,
        magnitude,
        flags,
    ] = row;
    let is_possible = (0..MINUTE_US).contains(&epoch_us)
        && (1..=1_700_000_000).contains(&motion)
        && (0..100_000_000).contains(&eccentricity)
        && (0..=1_800_000).contains(&inclination)
        && [node, perigee, mean_anomaly]
            .iter()
            .all(|angle| (0..=3_600_000).contains(angle))
        && (0..=20).contains(&drag_scale);
    let kind = match flags >> 1 {
        1 => SatelliteKind::Station,
        2 => SatelliteKind::RocketBody,
        3 => SatelliteKind::Other,
        _ => return None,
    };
    let degrees = |angle| f64::from(angle) / 1e4;
    is_possible.then_some(Satellite {
        number: u32::try_from(number).ok()?,
        launch_year: u16::try_from(launch / 1_000).ok()?,
        kind,
        is_bright: flags & 1 == 1,
        standard_mag: f64::from(magnitude) / 100.0,
        elements: SatelliteElements {
            epoch_unix_us: (YEAR_2000_UNIX_S + i64::from(epoch_minute) * 60) * 1_000_000
                + i64::from(epoch_us),
            mean_motion_turns_per_day: f64::from(motion) / 1e8,
            eccentricity: f64::from(eccentricity) / 1e8,
            inclination_deg: degrees(inclination),
            node_deg: degrees(node),
            perigee_deg: degrees(perigee),
            mean_anomaly_deg: degrees(mean_anomaly),
            drag_per_earth_radius: f64::from(drag) / 10_f64.powi(drag_scale),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{assert_near, resealed};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-satellites.syzp");
    const EPOCH_UNIX_US: i64 = 1_796_731_200_000_000;

    fn golden_rows() -> Vec<[i32; COLUMNS]> {
        let pack = Satellites::open(GOLDEN).unwrap();
        let table = pack.table().unwrap();
        (0..table.len())
            .map(|row| table.get(row).unwrap())
            .collect()
    }

    #[test]
    fn golden_satellites_read_back() {
        let pack = Satellites::open(GOLDEN).unwrap();
        assert_eq!(pack.satellite_count(), 5);
        let station = pack.satellite(0).unwrap();
        assert_eq!((station.number, station.launch_year), (25_544, 1998));
        assert_eq!(
            (station.kind, station.is_bright),
            (SatelliteKind::Station, true)
        );
        assert_near(station.standard_mag, -1.8, 1e-9);
        assert_eq!(station.elements.epoch_unix_us, EPOCH_UNIX_US);
        let elements = station.elements;
        for (value, expected) in [
            (elements.mean_motion_turns_per_day, 15.5),
            (elements.eccentricity, 0.0005),
            (elements.inclination_deg, 51.64),
            (elements.node_deg, 267.0),
            (elements.perigee_deg, 90.0),
            (elements.mean_anomaly_deg, 207.0),
            (elements.drag_per_earth_radius, 1e-4),
        ] {
            assert_near(value, expected, 1e-12);
        }
        assert_eq!(pack.satellite(2).unwrap().kind, SatelliteKind::RocketBody);
        assert_eq!(pack.satellite(3).unwrap().kind, SatelliteKind::Other);
        assert!(!pack.satellite(3).unwrap().is_bright);
        assert_eq!(pack.satellite(5), None);
        let names = [0, 1, 2, 3, 4, 5].map(|index| pack.name(index));
        assert_eq!(names[..2], [Some("ISS (ZARYA)"), Some("CSS (TIANHE)")]);
        assert_eq!(
            names[2..],
            [Some("TEST-1"), Some("TEST SAT"), Some("TEST FAR"), None]
        );
        assert_eq!(&*pack.credits()[0].1, "Syzygy");
    }

    #[test]
    fn six_digit_numbers_are_found() {
        let pack = Satellites::open(GOLDEN).unwrap();
        for (number, expected) in [
            (25_544, Some(0)),
            (90_002, Some(3)),
            (100_003, Some(4)),
            (1, None),
            (90_003, None),
            (u32::MAX, None),
        ] {
            assert_eq!(pack.find(number), expected, "{number}");
        }
    }

    #[test]
    fn the_newest_orbit_sets_the_age() {
        let pack = Satellites::open(GOLDEN).unwrap();
        assert_eq!(pack.newest_epoch_unix_ms(), EPOCH_UNIX_US / 1_000);
        let mut rows = golden_rows();
        rows[2][1] += 60;
        assert_eq!(
            newest_epoch_unix_us(rows.into_iter().map(Some)),
            Some(EPOCH_UNIX_US + 3_600_000_000)
        );
    }

    #[test]
    fn impossible_orbits_are_refused() {
        let newest = |rows: &[[i32; COLUMNS]]| newest_epoch_unix_us(rows.iter().copied().map(Some));
        assert!(newest(&golden_rows()).is_some());
        assert_eq!(newest(&[]), None);
        for (column, value) in [
            (0, -1),
            (0, 100_004),
            (2, 60_000_000),
            (3, 0),
            (3, 1_700_000_001),
            (4, 100_000_000),
            (4, -1),
            (5, 1_800_001),
            (6, 3_600_001),
            (10, -1),
            (10, 21),
            (13, 1),
            (13, 8),
        ] {
            let mut rows = golden_rows();
            rows[1][column] = value;
            assert_eq!(newest(&rows), None, "{column} {value}");
        }
    }

    #[test]
    fn damaged_packs_never_panic() {
        for length in 0..GOLDEN.len() {
            assert!(Satellites::open(&GOLDEN[..length]).is_err(), "{length}");
        }
        let mut unnoticed = 0;
        for index in 0..GOLDEN.len() {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            unnoticed += usize::from(Satellites::open(&*pack).is_ok());
            let entries = if index < 104 { 0..0 } else { 0..3 };
            for entry in entries {
                if let Ok(satellites) = Satellites::open(resealed(pack.clone(), entry)) {
                    for index in 0..satellites.satellite_count() {
                        assert!(satellites.satellite(index).is_some());
                        assert!(satellites.name(index).is_some());
                    }
                }
            }
        }
        assert!(unnoticed < 50, "{unnoticed}");
    }
}
