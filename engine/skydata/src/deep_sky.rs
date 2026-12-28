use std::f64::consts::{PI, TAU};
use std::ops::Range;

use crate::{
    DEEP_SKY, DEEP_SKY_DESIGNATIONS, MANIFEST, NAMES, Names, PackError, Source, bad_section,
    range_in, read_counted_names, read_names, read_sources, sections, table::Table,
};

const PLACE_UNITS: i32 = 25_920_000;
const RAD_PER_PLACE_UNIT: f64 = TAU / 25_920_000.0;
pub(crate) const RAD_PER_SIZE_UNIT: f64 = PI / 1_080_000.0;
const GALAXY_B_V_CMAG: i32 = 76;
const UNKNOWN_ANGLE: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepSkyKind {
    Galaxy,
    GalaxyGroup,
    OpenCluster,
    GlobularCluster,
    ClusterWithNebula,
    Nebula,
    PlanetaryNebula,
    SupernovaRemnant,
    DarkNebula,
    StarGroup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Magnitude {
    Visual(f64),
    Blue(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeepSkyObject {
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub kind: DeepSkyKind,
    pub major_rad: Option<f64>,
    pub minor_rad: Option<f64>,
    pub position_angle_rad: Option<f64>,
    pub magnitude: Option<Magnitude>,
    pub display_mag: f64,
}

#[derive(Clone, Debug)]
pub struct DeepSkyPack<B> {
    bytes: B,
    manifest: Range<usize>,
    objects: Range<usize>,
    designations: Range<usize>,
    names: Range<usize>,
}

impl<B: AsRef<[u8]>> DeepSkyPack<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let pack = bytes.as_ref();
        let section = sections(pack, &[MANIFEST, DEEP_SKY, DEEP_SKY_DESIGNATIONS, NAMES])?;
        read_sources(section(MANIFEST)?)?;
        let object_count = check_objects(section(DEEP_SKY)?)?;
        let (_, named) = read_counted_names(
            DEEP_SKY_DESIGNATIONS,
            section(DEEP_SKY_DESIGNATIONS)?,
            object_count,
        )?;
        if named != object_count {
            return Err(bad_section(
                DEEP_SKY_DESIGNATIONS,
                "an object has no designation",
            ));
        }
        read_names(NAMES, section(NAMES)?, object_count)?;
        let range = |kind| range_in(pack, section(kind)?);
        let [manifest, objects, designations, names] = [
            range(MANIFEST)?,
            range(DEEP_SKY)?,
            range(DEEP_SKY_DESIGNATIONS)?,
            range(NAMES)?,
        ];
        drop(section);
        Ok(Self {
            manifest,
            objects,
            designations,
            names,
            bytes,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    pub fn sources(&self) -> Vec<Source<'_>> {
        read_sources(self.section(&self.manifest)).unwrap_or_default()
    }

    pub fn object_count(&self) -> usize {
        self.table().map_or(0, |objects| objects.len())
    }

    pub fn object(&self, index: usize) -> Option<DeepSkyObject> {
        read_row(self.table()?.get(index)?)
    }

    fn table(&self) -> Option<Table<'_>> {
        Table::whole(self.section(&self.objects))
    }

    pub fn designations(&self) -> Names<'_> {
        Names::of_section(self.section(&self.designations))
    }

    pub fn names(&self) -> Names<'_> {
        Names::of_section(self.section(&self.names))
    }

    fn section(&self, range: &Range<usize>) -> &[u8] {
        let section = self.bytes.as_ref().get(range.clone());
        section.unwrap_or_default()
    }
}

fn check_objects(section: &[u8]) -> Result<usize, PackError> {
    let bad = |reason| bad_section(DEEP_SKY, reason);
    let objects = Table::whole(section).ok_or_else(|| bad("not a whole table"))?;
    let mut brightest = i32::MIN;
    for index in 0..objects.len() {
        let row: [i32; 8] = objects
            .get(index)
            .filter(|&row| read_row(row).is_some())
            .ok_or_else(|| bad("a value is out of range"))?;
        if row[4] < brightest {
            return Err(bad("objects are not sorted by brightness"));
        }
        brightest = row[4];
    }
    Ok(objects.len())
}

fn read_row(row: [i32; 8]) -> Option<DeepSkyObject> {
    let [ra, dec, major, minor, display_cmag, kind, band, angle] = row;
    if !(0..PLACE_UNITS).contains(&ra) || dec.abs_diff(0) > PLACE_UNITS.unsigned_abs() / 4 {
        return None;
    }
    let (kind, band) = (u8::try_from(kind).ok()?, u8::try_from(band).ok()?);
    let mag_cmag = match (kind, band) {
        (_, 0) => None,
        (1, 2) => Some(display_cmag.checked_add(GALAXY_B_V_CMAG)?),
        _ => Some(display_cmag),
    };
    object(
        [ra, dec].map(|units| f64::from(units) * RAD_PER_PLACE_UNIT),
        [u16::try_from(major).ok()?, u16::try_from(minor).ok()?],
        mag_cmag.map(|mag| f64::from(mag) / 100.0),
        f64::from(display_cmag) / 100.0,
        [kind, band, u8::try_from(angle).ok()?],
    )
}

fn object(
    [ra_rad, dec_rad]: [f64; 2],
    [major, minor]: [u16; 2],
    mag: Option<f64>,
    display_mag: f64,
    [kind, band, angle]: [u8; 3],
) -> Option<DeepSkyObject> {
    if minor > major || (angle >= 180 && angle != UNKNOWN_ANGLE) {
        return None;
    }
    let size = |units: u16| (units != 0).then(|| f64::from(units) * RAD_PER_SIZE_UNIT);
    Some(DeepSkyObject {
        ra_rad,
        dec_rad,
        kind: match kind {
            1 => DeepSkyKind::Galaxy,
            2 => DeepSkyKind::GalaxyGroup,
            3 => DeepSkyKind::OpenCluster,
            4 => DeepSkyKind::GlobularCluster,
            5 => DeepSkyKind::ClusterWithNebula,
            6 => DeepSkyKind::Nebula,
            7 => DeepSkyKind::PlanetaryNebula,
            8 => DeepSkyKind::SupernovaRemnant,
            9 => DeepSkyKind::DarkNebula,
            10 => DeepSkyKind::StarGroup,
            _ => return None,
        },
        major_rad: size(major),
        minor_rad: size(minor),
        position_angle_rad: (angle != UNKNOWN_ANGLE).then(|| f64::from(angle).to_radians()),
        magnitude: match (band, mag) {
            (0, None) => None,
            (1, Some(mag)) => Some(Magnitude::Visual(mag)),
            (2, Some(mag)) => Some(Magnitude::Blue(mag)),
            _ => return None,
        },
        display_mag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{all, assert_near, resealed, section_at, table_of, with_last_object};
    use crate::{Pack, Source};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-deep-sky.syzp");
    const CORE: &[u8] = include_bytes!("../tests/data/golden.syzp");
    const RECORDS: usize = section_at(GOLDEN, 1);
    const DESIGNATIONS_SECTION: usize = section_at(GOLDEN, 2);
    const NAMES_SECTION: usize = section_at(GOLDEN, 3);

    fn patched(offset: usize, bytes: &[u8]) -> Vec<u8> {
        let mut pack = GOLDEN.to_vec();
        pack[offset..offset + bytes.len()].copy_from_slice(bytes);
        let section = match offset {
            NAMES_SECTION.. => 3,
            DESIGNATIONS_SECTION.. => 2,
            RECORDS.. => 1,
            _ => return pack,
        };
        resealed(pack, section)
    }

    fn arcmin(size: f64) -> Option<f64> {
        Some((size / 60.0).to_radians())
    }

    #[test]
    fn golden_deep_sky_reads_back() {
        let pack = DeepSkyPack::open(GOLDEN).unwrap();
        let expected = [
            (
                (60.0, 20.0, DeepSkyKind::OpenCluster),
                (arcmin(100.0), None, None),
                (Some(Magnitude::Visual(2.0)), 2.0),
            ),
            (
                (10.0, 40.0, DeepSkyKind::Galaxy),
                (arcmin(180.0), arcmin(60.0), Some(35_f64.to_radians())),
                (Some(Magnitude::Visual(3.5)), 3.5),
            ),
            (
                (200.0, -30.0, DeepSkyKind::GlobularCluster),
                (arcmin(20.0), arcmin(20.0), None),
                (Some(Magnitude::Visual(6.0)), 6.0),
            ),
            (
                (85.0, -2.0, DeepSkyKind::DarkNebula),
                (None, None, None),
                (None, 8.0),
            ),
            (
                (190.0, 12.0, DeepSkyKind::Galaxy),
                (arcmin(2.0), arcmin(1.0), Some(90_f64.to_radians())),
                (Some(Magnitude::Blue(12.76)), 12.0),
            ),
        ];
        assert_eq!(pack.object_count(), expected.len());
        for (index, ((ra, dec, kind), (major, minor, angle), (magnitude, display_mag))) in
            expected.into_iter().enumerate()
        {
            let object = pack.object(index).unwrap();
            assert_near(object.ra_rad, f64::to_radians(ra), 1e-9);
            assert_near(object.dec_rad, f64::to_radians(dec), 1e-9);
            assert_eq!(object.kind, kind);
            for (actual, expected) in [
                (object.major_rad, major),
                (object.minor_rad, minor),
                (object.position_angle_rad, angle),
            ] {
                assert_eq!(actual.is_some(), expected.is_some());
                assert_near(actual.unwrap_or(0.0), expected.unwrap_or(0.0), 1e-9);
            }
            assert_eq!(object.magnitude, magnitude);
            assert_near(object.display_mag, display_mag, 1e-9);
        }
        assert_eq!(
            all(pack.designations()),
            [
                (0, "M 201"),
                (0, "NGC 9001"),
                (1, "M 202"),
                (1, "NGC 9002"),
                (1, "M 203"),
                (2, "NGC 9003"),
                (3, "B 901"),
                (4, "NGC 9004"),
            ]
        );
        assert_eq!(
            all(pack.names()),
            [
                (0, "Test Cluster"),
                (1, "Test Galaxy"),
                (3, "Test Darkness")
            ]
        );
        assert_eq!(
            pack.sources(),
            [Source {
                title: "Test objects, CC0 1.0",
                credit: "Syzygy",
            }]
        );
    }

    #[test]
    fn packs_are_not_mistaken_for_each_other() {
        assert_eq!(
            DeepSkyPack::open(CORE).err(),
            Some(PackError::MissingSection { kind: 14 })
        );
        assert_eq!(
            Pack::open(GOLDEN).err(),
            Some(PackError::MissingSection { kind: 2 })
        );
    }

    #[test]
    fn bad_deep_sky_records_are_refused() {
        let good = [0, 6_480_000, 200, 100, 350, 1, 1, 179];
        for (column, values) in [
            (0, &[25_919_999][..]),
            (1, &[-6_480_000]),
            (2, &[65_535]),
            (3, &[0, 200]),
            (5, &[10]),
            (6, &[0, 2]),
            (7, &[0, 255]),
        ] {
            for &value in values {
                let mut row = good;
                row[column] = value;
                assert_eq!(check_objects(&table_of(&[row])), Ok(1), "{column} {value}");
            }
        }
        for (column, values) in [
            (0, &[-1, 25_920_000][..]),
            (1, &[6_480_001, -6_480_001, i32::MIN]),
            (2, &[-1, 65_536, 99]),
            (3, &[-1, 201]),
            (5, &[0, 11, 256]),
            (6, &[-1, 3]),
            (7, &[-1, 180, 256]),
        ] {
            for &value in values {
                let mut row = good;
                row[column] = value;
                assert_eq!(
                    check_objects(&table_of(&[row])).err(),
                    Some(bad_section(DEEP_SKY, "a value is out of range")),
                    "{column} {value}"
                );
            }
        }
        let mut brighter = good;
        brighter[4] = 349;
        assert_eq!(
            check_objects(&table_of(&[good, brighter])).err(),
            Some(bad_section(
                DEEP_SKY,
                "objects are not sorted by brightness"
            ))
        );
        assert!(check_objects(&table_of(&[[0; 7]])).is_err());
        assert!(check_objects(b"").is_err());
        assert!(matches!(
            DeepSkyPack::open(&with_last_object(GOLDEN, 2, 3)),
            Err(PackError::BadSection { kind: 15, .. })
        ));
    }

    #[test]
    fn damaged_deep_sky_packs_never_panic() {
        for length in 0..GOLDEN.len() {
            assert!(DeepSkyPack::open(&GOLDEN[..length]).is_err(), "{length}");
        }
        for (index, byte) in GOLDEN.iter().enumerate() {
            let pack = patched(index, &[byte ^ 0xFF]);
            let Ok(pack) = DeepSkyPack::open(&pack) else {
                continue;
            };
            let count = pack.object_count();
            for index in 0..count {
                let object = pack.object(index).unwrap();
                assert!(object.ra_rad.is_finite() && object.dec_rad.abs() <= 1.571);
                assert!(object.display_mag.is_finite());
            }
            for (object, text) in pack.designations().iter().chain(pack.names().iter()) {
                assert!(object < count && !text.is_empty());
            }
        }
    }
}
