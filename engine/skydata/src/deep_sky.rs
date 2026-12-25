use crate::{
    DEEP_SKY, DEEP_SKY_DESIGNATIONS, MANIFEST, NAMES, PackError, RAD_PER_UNIT, Source, bad_section,
    read_names, read_sources, sections,
};

pub(crate) const RECORD_LEN: usize = 20;
const RAD_PER_SIZE_UNIT: f64 = std::f64::consts::PI / 1_080_000.0;
const UNKNOWN_MAG: i16 = i16::MIN;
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
pub struct DeepSkyPack<'a> {
    sources: Vec<Source<'a>>,
    objects: Vec<DeepSkyObject>,
    designations: Vec<(usize, &'a str)>,
    names: Vec<(usize, &'a str)>,
}

impl<'a> DeepSkyPack<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, PackError> {
        let section = sections(bytes, &[MANIFEST, DEEP_SKY, DEEP_SKY_DESIGNATIONS, NAMES])?;
        let objects = read_objects(section(DEEP_SKY)?)?;
        let designations = read_names(
            DEEP_SKY_DESIGNATIONS,
            section(DEEP_SKY_DESIGNATIONS)?,
            objects.len(),
        )?;
        if designations.chunk_by(|a, b| a.0 == b.0).count() != objects.len() {
            return Err(bad_section(
                DEEP_SKY_DESIGNATIONS,
                "an object has no designation",
            ));
        }
        Ok(Self {
            sources: read_sources(section(MANIFEST)?)?,
            names: read_names(NAMES, section(NAMES)?, objects.len())?,
            objects,
            designations,
        })
    }

    pub fn sources(&self) -> &[Source<'a>] {
        &self.sources
    }

    pub fn objects(&self) -> &[DeepSkyObject] {
        &self.objects
    }

    pub fn designations(&self) -> &[(usize, &'a str)] {
        &self.designations
    }

    pub fn names(&self) -> &[(usize, &'a str)] {
        &self.names
    }
}

fn read_objects(section: &[u8]) -> Result<Vec<DeepSkyObject>, PackError> {
    let bad = |reason| bad_section(DEEP_SKY, reason);
    let (records, remainder) = section.as_chunks::<RECORD_LEN>();
    if !remainder.is_empty() {
        return Err(bad("length is not a whole number of records"));
    }
    let objects = records
        .iter()
        .map(read_object)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| bad("a value is out of range"))?;
    if !objects.is_sorted_by(|a, b| a.display_mag <= b.display_mag) {
        return Err(bad("objects are not sorted by brightness"));
    }
    Ok(objects)
}

pub(crate) fn display_mmag(record: &[u8; RECORD_LEN]) -> i16 {
    i16::from_le_bytes([record[14], record[15]])
}

pub(crate) fn read_object(record: &[u8; RECORD_LEN]) -> Option<DeepSkyObject> {
    let ra = u32::from_le_bytes([record[0], record[1], record[2], record[3]]);
    let dec = i32::from_le_bytes([record[4], record[5], record[6], record[7]]);
    let major = u16::from_le_bytes([record[8], record[9]]);
    let minor = u16::from_le_bytes([record[10], record[11]]);
    let mag = i16::from_le_bytes([record[12], record[13]]);
    let (kind, band, angle) = (record[16], record[17], record[18]);
    if dec.unsigned_abs() > 1 << 30 || minor > major || (angle >= 180 && angle != UNKNOWN_ANGLE) {
        return None;
    }
    let size = |units: u16| (units != 0).then(|| f64::from(units) * RAD_PER_SIZE_UNIT);
    Some(DeepSkyObject {
        ra_rad: f64::from(ra) * RAD_PER_UNIT,
        dec_rad: f64::from(dec) * RAD_PER_UNIT,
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
            (0, UNKNOWN_MAG) => None,
            (0, _) | (_, UNKNOWN_MAG) => return None,
            (1, _) => Some(Magnitude::Visual(f64::from(mag) / 1000.0)),
            (2, _) => Some(Magnitude::Blue(f64::from(mag) / 1000.0)),
            _ => return None,
        },
        display_mag: f64::from(display_mmag(record)) / 1000.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{assert_near, resealed};
    use crate::{Pack, Source};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-deep-sky.syzp");
    const CORE: &[u8] = include_bytes!("../tests/data/golden.syzp");
    const RECORDS: usize = 216;
    const DESIGNATIONS_SECTION: usize = 320;
    const NAMES_SECTION: usize = 480;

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
        assert_eq!(pack.objects().len(), expected.len());
        for (object, ((ra, dec, kind), (major, minor, angle), (magnitude, display_mag))) in
            pack.objects().iter().zip(expected)
        {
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
            pack.designations(),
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
            pack.names(),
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
        let second = RECORDS + 20;
        let shorter = {
            let mut pack = GOLDEN.to_vec();
            pack[32 + 24 + 16] = 99;
            resealed(pack, 1)
        };
        for (name, pack) in [
            ("length", shorter),
            (
                "south of the pole",
                patched(RECORDS + 4, &i32::MIN.to_le_bytes()),
            ),
            (
                "wider than long",
                patched(second + 10, &18_001_u16.to_le_bytes()),
            ),
            ("magnitude without a band", patched(second + 17, &[0])),
            ("band without a magnitude", patched(RECORDS + 60 + 17, &[1])),
            ("unknown band", patched(second + 17, &[3])),
            ("kind 0", patched(RECORDS + 16, &[0])),
            ("kind 11", patched(RECORDS + 16, &[11])),
            ("angle", patched(second + 18, &[180])),
            ("order", patched(RECORDS + 14, &4_000_i16.to_le_bytes())),
        ] {
            assert!(
                matches!(
                    DeepSkyPack::open(&pack),
                    Err(PackError::BadSection { kind: 14, .. })
                ),
                "{name}"
            );
        }
        let unnamed = patched(DESIGNATIONS_SECTION + 8 + 5 * 12, &1_u32.to_le_bytes());
        assert!(matches!(
            DeepSkyPack::open(&unnamed),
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
            let count = pack.objects().len();
            for object in pack.objects() {
                assert!(object.ra_rad.is_finite() && object.dec_rad.abs() <= 1.571);
                assert!(object.display_mag.is_finite());
            }
            for (object, text) in pack.designations().iter().chain(pack.names()) {
                assert!(*object < count && !text.is_empty());
            }
        }
    }
}
