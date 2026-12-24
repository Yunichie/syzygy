use crate::{
    CITIES, CITY_NAMES, CITY_REGIONS, CITY_ZONES, MANIFEST, PackError, RAD_PER_ARCSEC, TIME_ZONES,
    ZONE_LEN, bad_section, read_names, read_zones, sections, zone_arcsec, zone_name,
};

const RECORD_LEN: usize = 16;
const MAX_LATITUDE: u32 = 9_000_000;
const MAX_LONGITUDE: u32 = 18_000_000;
const UNITS_PER_DEGREE: f64 = 100_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct City<'a> {
    pub latitude_deg: f64,
    pub longitude_east_deg: f64,
    pub population: u32,
    pub country_code: &'a str,
    pub region: Option<&'a str>,
    pub time_zone: &'a str,
}

#[derive(Clone, Debug)]
pub struct CitiesPack<'a> {
    cities: Vec<City<'a>>,
    names: Vec<(usize, &'a str)>,
    zones: &'a [[u8; ZONE_LEN]],
}

impl<'a> CitiesPack<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, PackError> {
        let known = [
            MANIFEST,
            CITIES,
            CITY_NAMES,
            CITY_REGIONS,
            CITY_ZONES,
            TIME_ZONES,
        ];
        let section = sections(bytes, &known)?;
        let texts = |kind| read_names(kind, section(kind)?, usize::from(u16::MAX));
        let cities = read_cities(section(CITIES)?, &texts(CITY_REGIONS)?, &texts(CITY_ZONES)?)?;
        let names = read_names(CITY_NAMES, section(CITY_NAMES)?, cities.len())?;
        if names.chunk_by(|a, b| a.0 == b.0).count() != cities.len() {
            return Err(bad_section(CITY_NAMES, "a city has no name"));
        }
        let zones = read_zones(section(TIME_ZONES)?)?;
        Ok(Self {
            cities,
            names,
            zones,
        })
    }

    pub fn cities(&self) -> &[City<'a>] {
        &self.cities
    }

    pub fn names(&self) -> &[(usize, &'a str)] {
        &self.names
    }

    pub fn zones(&self) -> impl Iterator<Item = (&'a str, f64, f64)> {
        self.zones.iter().filter_map(|zone| {
            let (latitude_arcsec, longitude_east_arcsec) = zone_arcsec(zone);
            Some((
                str::from_utf8(zone_name(zone)).ok()?,
                f64::from(latitude_arcsec) * RAD_PER_ARCSEC,
                f64::from(longitude_east_arcsec) * RAD_PER_ARCSEC,
            ))
        })
    }
}

fn read_cities<'a>(
    section: &[u8],
    regions: &[(usize, &'a str)],
    zones: &[(usize, &'a str)],
) -> Result<Vec<City<'a>>, PackError> {
    let bad = |reason| bad_section(CITIES, reason);
    let (records, remainder) = section.as_chunks::<RECORD_LEN>();
    if records.is_empty() || !remainder.is_empty() {
        return Err(bad("length is not a whole number of records"));
    }
    let cities = records
        .iter()
        .map(|record| read_city(record, regions, zones))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| bad("a value is out of range"))?;
    if !cities.is_sorted_by(|a, b| a.population >= b.population) {
        return Err(bad("cities are not sorted by population"));
    }
    Ok(cities)
}

fn read_city<'a>(
    record: &[u8; RECORD_LEN],
    regions: &[(usize, &'a str)],
    zones: &[(usize, &'a str)],
) -> Option<City<'a>> {
    let latitude = i32::from_le_bytes([record[0], record[1], record[2], record[3]]);
    let longitude = i32::from_le_bytes([record[4], record[5], record[6], record[7]]);
    let population = u32::from_le_bytes([record[8], record[9], record[10], record[11]]);
    let region = u16::from_le_bytes([record[12], record[13]]);
    let zone = u16::from_le_bytes([record[14], record[15]]);
    if latitude.unsigned_abs() > MAX_LATITUDE || longitude.unsigned_abs() > MAX_LONGITUDE {
        return None;
    }
    let (_, region) = regions.get(usize::from(region))?;
    let (country_code, region) = region.split_at_checked(2)?;
    let (_, time_zone) = zones.get(usize::from(zone))?;
    Some(City {
        latitude_deg: f64::from(latitude) / UNITS_PER_DEGREE,
        longitude_east_deg: f64::from(longitude) / UNITS_PER_DEGREE,
        population,
        country_code,
        region: region.strip_prefix(' '),
        time_zone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::resealed;

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-cities.syzp");

    fn section_start(entry: usize) -> usize {
        let at = 32 + 24 * entry + 8;
        usize::try_from(u64::from_le_bytes(GOLDEN[at..at + 8].try_into().unwrap())).unwrap()
    }

    fn patched(section: usize, offset: usize, bytes: &[u8]) -> Vec<u8> {
        let mut pack = GOLDEN.to_vec();
        let start = section_start(section) + offset;
        pack[start..start + bytes.len()].copy_from_slice(bytes);
        resealed(pack, section)
    }

    #[test]
    fn reads_the_golden_cities() {
        let pack = CitiesPack::open(GOLDEN).unwrap();
        assert_eq!(pack.cities().len(), 8);
        assert_eq!(
            pack.cities()[2],
            City {
                latitude_deg: 50.93,
                longitude_east_deg: 6.95,
                population: 1_000_000,
                country_code: "DE",
                region: Some("Rhine"),
                time_zone: "Europe/Berlin",
            }
        );
        assert_eq!(pack.cities()[4].region, None);
        assert_eq!(pack.cities()[4].country_code, "CR");
        assert_eq!(
            pack.names()[5..8],
            [(2, "Köln"), (2, "Cologne"), (2, "Colonia")]
        );
        let zones: Vec<_> = pack.zones().collect();
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].0, "America/Nome");
        assert!((zones[0].1.to_degrees() - 64.5).abs() < 0.01);
        assert!((zones[0].2.to_degrees() + 165.4).abs() < 0.01);
    }

    #[test]
    fn rejects_bad_cities() {
        let (region, zone) = (12, 14);
        for (name, pack) in [
            ("latitude", patched(1, 0, &9_000_001_i32.to_le_bytes())),
            ("longitude", patched(1, 4, &(-18_000_001_i32).to_le_bytes())),
            ("order", patched(1, 8, &1_u32.to_le_bytes())),
            ("region", patched(1, region, &8_u16.to_le_bytes())),
            ("zone", patched(1, zone, &8_u16.to_le_bytes())),
        ] {
            assert!(
                matches!(
                    CitiesPack::open(&pack),
                    Err(PackError::BadSection { kind: CITIES, .. })
                ),
                "{name}"
            );
        }
        let last = CitiesPack::open(GOLDEN).unwrap().names().len() - 1;
        let unnamed = patched(2, 8 + 12 * last, &6_u32.to_le_bytes());
        assert!(matches!(
            CitiesPack::open(&unnamed),
            Err(PackError::BadSection {
                kind: CITY_NAMES,
                ..
            })
        ));
    }

    #[test]
    fn damaged_city_packs_never_panic() {
        for length in 0..GOLDEN.len() {
            assert!(CitiesPack::open(&GOLDEN[..length]).is_err(), "{length}");
        }
        for (index, byte) in GOLDEN.iter().enumerate() {
            let mut pack = GOLDEN.to_vec();
            pack[index] = byte ^ 0xFF;
            for section in 0..6 {
                if index >= section_start(section) {
                    pack = resealed(pack, section);
                }
            }
            let Ok(pack) = CitiesPack::open(&pack) else {
                continue;
            };
            for city in pack.cities() {
                assert!(city.latitude_deg.abs() <= 90.0 && city.longitude_east_deg.abs() <= 180.0);
                assert_eq!(city.country_code.len(), 2);
            }
            assert!(pack.names().iter().all(|&(at, _)| at < pack.cities().len()));
        }
    }
}
