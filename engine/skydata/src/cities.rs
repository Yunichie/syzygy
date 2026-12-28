use std::ops::Range;

use crate::{
    CITIES, CITY_NAMES, CITY_REGIONS, CITY_ZONES, MANIFEST, Names, PackError, RAD_PER_ARCSEC,
    TIME_ZONES, bad_section, range_in, read_counted_names, read_names, read_zones, sections,
    table::Table, zone_arcsec, zone_name,
};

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
pub struct CitiesPack<B> {
    bytes: B,
    cities: Range<usize>,
    names: Range<usize>,
    regions: Range<usize>,
    city_zones: Range<usize>,
    zones: Range<usize>,
}

impl<B: AsRef<[u8]>> CitiesPack<B> {
    pub fn open(bytes: B) -> Result<Self, PackError> {
        let known = [
            MANIFEST,
            CITIES,
            CITY_NAMES,
            CITY_REGIONS,
            CITY_ZONES,
            TIME_ZONES,
        ];
        let pack = bytes.as_ref();
        let section = sections(pack, &known)?;
        let texts = |kind| read_names(kind, section(kind)?, usize::from(u16::MAX));
        let city_count = check_cities(section(CITIES)?, texts(CITY_REGIONS)?, texts(CITY_ZONES)?)?;
        let (_, named) = read_counted_names(CITY_NAMES, section(CITY_NAMES)?, city_count)?;
        if named != city_count {
            return Err(bad_section(CITY_NAMES, "a city has no name"));
        }
        read_zones(section(TIME_ZONES)?)?;
        let range = |kind| range_in(pack, section(kind)?);
        let [cities, names, regions, city_zones, zones] = [
            range(CITIES)?,
            range(CITY_NAMES)?,
            range(CITY_REGIONS)?,
            range(CITY_ZONES)?,
            range(TIME_ZONES)?,
        ];
        drop(section);
        Ok(Self {
            cities,
            names,
            regions,
            city_zones,
            zones,
            bytes,
        })
    }

    pub fn city(&self, index: usize) -> Option<City<'_>> {
        let row = self.table()?.get(index)?;
        let texts = |range| Names::of_section(self.section(range));
        read_city(row, texts(&self.regions), texts(&self.city_zones))
    }

    pub fn places(&self) -> impl Iterator<Item = [f64; 2]> {
        let cities = self.table().unwrap_or_default();
        (0..cities.len()).filter_map(move |index| {
            let [latitude, longitude, ..] = cities.get::<5>(index)?;
            Some([latitude, longitude].map(degrees))
        })
    }

    fn table(&self) -> Option<Table<'_>> {
        Table::whole(self.section(&self.cities))
    }

    pub fn names(&self) -> Names<'_> {
        Names::of_section(self.section(&self.names))
    }

    pub fn zones(&self) -> impl Iterator<Item = (&str, f64, f64)> {
        let zones = self.section(&self.zones).as_chunks().0;
        zones.iter().filter_map(|zone| {
            let (latitude_arcsec, longitude_east_arcsec) = zone_arcsec(zone);
            Some((
                str::from_utf8(zone_name(zone)).ok()?,
                f64::from(latitude_arcsec) * RAD_PER_ARCSEC,
                f64::from(longitude_east_arcsec) * RAD_PER_ARCSEC,
            ))
        })
    }

    fn section(&self, range: &Range<usize>) -> &[u8] {
        let section = self.bytes.as_ref().get(range.clone());
        section.unwrap_or_default()
    }
}

fn check_cities(section: &[u8], regions: Names<'_>, zones: Names<'_>) -> Result<usize, PackError> {
    let bad = |reason| bad_section(CITIES, reason);
    let cities = Table::whole(section)
        .filter(|cities| cities.len() > 0)
        .ok_or_else(|| bad("not a table of cities"))?;
    if !regions.iter().all(|(_, region)| region.is_char_boundary(2)) {
        return Err(bad("a region has no country"));
    }
    let population = |index| {
        let [latitude, longitude, population, region, zone] = cities.get(index)?;
        let is_on_earth =
            latitude.unsigned_abs() <= MAX_LATITUDE && longitude.unsigned_abs() <= MAX_LONGITUDE;
        let has_texts = usize::try_from(region).ok()? < regions.len()
            && usize::try_from(zone).ok()? < zones.len();
        let population = u32::try_from(population).ok()?;
        (is_on_earth && has_texts).then_some(population)
    };
    let mut last = u32::MAX;
    for index in 0..cities.len() {
        let population = population(index).ok_or_else(|| bad("a value is out of range"))?;
        if population > last {
            return Err(bad("cities are not sorted by population"));
        }
        last = population;
    }
    Ok(cities.len())
}

fn degrees(units: i32) -> f64 {
    f64::from(units) / UNITS_PER_DEGREE
}

fn read_city<'a>(
    [latitude, longitude, population, region, zone]: [i32; 5],
    regions: Names<'a>,
    zones: Names<'a>,
) -> Option<City<'a>> {
    if latitude.unsigned_abs() > MAX_LATITUDE || longitude.unsigned_abs() > MAX_LONGITUDE {
        return None;
    }
    let (_, region) = regions.get(usize::try_from(region).ok()?)?;
    let (country_code, region) = region.split_at_checked(2)?;
    let (_, time_zone) = zones.get(usize::try_from(zone).ok()?)?;
    Some(City {
        latitude_deg: degrees(latitude),
        longitude_east_deg: degrees(longitude),
        population: u32::try_from(population).ok()?,
        country_code,
        region: region.strip_prefix(' '),
        time_zone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{resealed, section_at, table_of, with_last_object};

    const GOLDEN: &[u8] = include_bytes!("../tests/data/golden-cities.syzp");

    #[test]
    fn reads_the_golden_cities() {
        let pack = CitiesPack::open(GOLDEN).unwrap();
        let places: Vec<_> = pack.places().collect();
        assert_eq!((places.len(), places[2]), (8, [50.93, 6.95]));
        assert_eq!(
            pack.city(2),
            Some(City {
                latitude_deg: 50.93,
                longitude_east_deg: 6.95,
                population: 1_000_000,
                country_code: "DE",
                region: Some("Rhine"),
                time_zone: "Europe/Berlin",
            })
        );
        let city = pack.city(4).unwrap();
        assert_eq!((city.country_code, city.region), ("CR", None));
        assert_eq!(pack.city(8), None);
        assert_eq!(
            pack.names().iter().collect::<Vec<_>>()[5..8],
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
        let texts = [table_of(&[[0, 0, 2]]), b"FR".to_vec()].concat();
        let texts = read_names(CITY_REGIONS, &texts, 1).unwrap();
        let check = |rows: &[[i32; 5]]| check_cities(&table_of(rows), texts, texts);
        let good = [9_000_000, -18_000_000, 7, 0, 0];
        assert_eq!(check(&[good, good]), Ok(2));
        for (column, value) in [
            (0, 9_000_001),
            (0, i32::MIN),
            (1, -18_000_001),
            (2, -1),
            (3, 1),
            (3, -1),
            (4, 1),
        ] {
            let mut row = good;
            row[column] = value;
            assert_eq!(
                check(&[row]).err(),
                Some(bad_section(CITIES, "a value is out of range")),
                "{column} {value}"
            );
        }
        let mut larger = good;
        larger[2] = 8;
        assert_eq!(
            check(&[good, larger]).err(),
            Some(bad_section(CITIES, "cities are not sorted by population"))
        );
        for region in ["F", "F\u{e9}"] {
            let len = i32::try_from(region.len()).unwrap();
            let short = [&table_of(&[[0, 0, len]]), region.as_bytes()].concat();
            let short = read_names(CITY_REGIONS, &short, 1).unwrap();
            assert_eq!(
                check_cities(&table_of(&[good]), short, texts).err(),
                Some(bad_section(CITIES, "a region has no country"))
            );
        }
        for section in [&b""[..], &[0; 16], &table_of(&[[0; 4]])] {
            assert!(check_cities(section, texts, texts).is_err());
        }
        assert_eq!(
            CitiesPack::open(&with_last_object(GOLDEN, 2, 6)).err(),
            Some(bad_section(CITY_NAMES, "a city has no name"))
        );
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
                if index >= section_at(GOLDEN, section) {
                    pack = resealed(pack, section);
                }
            }
            let Ok(pack) = CitiesPack::open(&pack) else {
                continue;
            };
            for city in (0..pack.places().count()).filter_map(|index| pack.city(index)) {
                assert!(city.latitude_deg.abs() <= 90.0 && city.longitude_east_deg.abs() <= 180.0);
                assert_eq!(city.country_code.len(), 2);
            }
            assert!(
                pack.names()
                    .iter()
                    .all(|(at, _)| at < pack.places().count())
            );
        }
    }
}
