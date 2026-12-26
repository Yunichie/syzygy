use skydata::{CitiesPack, PackError};

use crate::search::{Name, fold};

const MAX_HITS: usize = 20;
const MAX_CHARS: usize = 64;
const NEAR_KM: f64 = 50.0;
const EARTH_RADIUS_KM: f64 = 6_371.0;

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: Box<str>,
    pub region: Option<Box<str>>,
    pub country_code: Box<str>,
    pub latitude_deg: f64,
    pub longitude_east_deg: f64,
    pub time_zone: Box<str>,
    pub population: u32,
}

#[derive(Debug)]
pub struct Cities {
    cities: Vec<City>,
    titles: Vec<Name>,
    other_names: Vec<Name>,
    zones: Vec<(Box<str>, [f64; 3])>,
}

impl Cities {
    pub fn open(bytes: &[u8]) -> Result<Self, PackError> {
        let pack = CitiesPack::open(bytes)?;
        let mut cities = Vec::with_capacity(pack.city_count());
        let mut titles = Vec::with_capacity(pack.city_count());
        let mut other_names = Vec::new();
        let names: Vec<(usize, &str)> = pack.names().iter().collect();
        for names in names.chunk_by(|a, b| a.0 == b.0) {
            let [(index, title), others @ ..] = names else {
                continue;
            };
            let Some((id, city)) = u32::try_from(*index).ok().zip(pack.city(*index)) else {
                continue;
            };
            titles.push(Name::new(id, title));
            other_names.extend(others.iter().map(|(_, name)| Name::new(id, name)));
            cities.push(City {
                name: (*title).into(),
                region: city.region.map(Into::into),
                country_code: city.country_code.into(),
                latitude_deg: city.latitude_deg,
                longitude_east_deg: city.longitude_east_deg,
                time_zone: city.time_zone.into(),
                population: city.population,
            });
        }
        Ok(Self {
            cities,
            titles,
            other_names,
            zones: pack
                .zones()
                .map(|(name, latitude, longitude)| (name.into(), direction(latitude, longitude)))
                .collect(),
        })
    }

    pub fn search(&self, text: &str) -> Vec<&City> {
        let cut: String = text.chars().take(MAX_CHARS).collect();
        let folded = fold(&cut);
        let found = self.named(&folded, false, |_| true);
        if !found.is_empty() {
            return found;
        }
        folded
            .rmatch_indices(' ')
            .map(|(end, _)| (&folded[..end], &folded[end + 1..]))
            .find_map(|(name, area)| {
                let there = self.named(name, true, |city| is_in(city, area));
                let found = if there.is_empty() {
                    self.named(name, true, |_| true)
                } else {
                    there
                };
                (!found.is_empty()).then_some(found)
            })
            .unwrap_or_default()
    }

    fn named(&self, folded: &str, whole: bool, wanted: impl Fn(&City) -> bool) -> Vec<&City> {
        let words = folded.split(' ').count();
        let query = folded.replace(' ', "");
        if query.is_empty() {
            return Vec::new();
        }
        let rank = |name: &Name| {
            let same_words = name.word_starts.len() == words;
            match name.start_rank(&query)? {
                1.. if whole => None,
                0 if !same_words => Some(1),
                rank => Some(rank),
            }
        };
        let titles = self.titles.iter().map(|name| (false, name));
        let others = self.other_names.iter().map(|name| (true, name));
        let mut hits: Vec<(usize, bool, u32)> = titles
            .chain(others)
            .filter_map(|(is_other, name)| Some((rank(name)?, is_other, name.id)))
            .collect();
        hits.sort_unstable();
        let mut found: Vec<u32> = Vec::new();
        let mut cities = Vec::new();
        for (_, _, id) in hits {
            if found.len() == MAX_HITS {
                break;
            }
            let city = usize::try_from(id).ok().and_then(|id| self.cities.get(id));
            if let Some(city) = city.filter(|city| !found.contains(&id) && wanted(city)) {
                found.push(id);
                cities.push(city);
            }
        }
        cities
    }

    pub fn near(&self, latitude_deg: f64, longitude_east_deg: f64) -> Option<&City> {
        let place = direction(latitude_deg.to_radians(), longitude_east_deg.to_radians());
        let (city, cosine) = self.nearest(place)?;
        let distance_km = cosine.clamp(-1.0, 1.0).acos() * EARTH_RADIUS_KM;
        (distance_km <= NEAR_KM).then_some(city)
    }

    pub fn time_zone(&self, latitude_deg: f64, longitude_east_deg: f64) -> Option<&str> {
        let place = direction(latitude_deg.to_radians(), longitude_east_deg.to_radians());
        let (city, cosine) = self.nearest(place)?;
        self.zones
            .iter()
            .map(|(name, there)| (&**name, astro::dot(place, *there)))
            .chain([(&*city.time_zone, cosine)])
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(name, _)| name)
    }

    fn nearest(&self, place: [f64; 3]) -> Option<(&City, f64)> {
        self.cities
            .iter()
            .map(|city| {
                let there = direction(
                    city.latitude_deg.to_radians(),
                    city.longitude_east_deg.to_radians(),
                );
                (city, astro::dot(place, there))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
}

fn is_in(city: &City, area: &str) -> bool {
    city.country_code.eq_ignore_ascii_case(area)
        || city
            .region
            .as_deref()
            .is_some_and(|region| fold(region).starts_with(area))
}

fn direction(latitude_rad: f64, longitude_east_rad: f64) -> [f64; 3] {
    let (sin_latitude, cos_latitude) = latitude_rad.sin_cos();
    let (sin_longitude, cos_longitude) = longitude_east_rad.sin_cos();
    [
        cos_latitude * cos_longitude,
        cos_latitude * sin_longitude,
        sin_latitude,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-cities.syzp");

    fn golden() -> Cities {
        Cities::open(GOLDEN).unwrap()
    }

    fn found(cities: &Cities, text: &str) -> Vec<String> {
        let found = cities.search(text);
        let title = |city: &&City| format!("{} {}", city.name, city.country_code);
        found.iter().map(title).collect()
    }

    #[test]
    fn a_city_is_found_by_any_of_its_names() {
        let cities = golden();
        for text in ["cologne", "KOLN", "köln", " Köln ", "colon"] {
            assert_eq!(found(&cities, text), ["Köln DE"], "{text}");
        }
        assert_eq!(found(&cities, "wien"), ["Vienna AT"]);
        for text in ["", "  ", "xyzzy", "öln", "\u{0}", &"a".repeat(1_000)] {
            assert!(cities.search(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn the_largest_of_equal_matches_comes_first() {
        let cities = golden();
        assert_eq!(found(&cities, "paris"), ["Paris FR", "Paris US"]);
        assert_eq!(found(&cities, "san jo"), ["San Jose US", "San José CR"]);
        assert_eq!(found(&cities, "jose"), ["San Jose US", "San José CR"]);
        assert_eq!(found(&cities, "vienne"), ["Vienna AT"]);
    }

    #[test]
    fn own_names_and_whole_words_come_first() {
        let mut cities = golden();
        cities.titles[7] = Name::new(7, "Viborg");
        assert_eq!(found(&cities, "vi"), ["Vienna AT", "Alert CA"]);
        cities.titles[7] = Name::new(7, "Lutetia Nova");
        assert_eq!(found(&cities, "lutet"), ["Alert CA", "Paris FR"]);
        cities.titles[7] = Name::new(7, "Sanjō");
        assert_eq!(
            found(&cities, "san jo"),
            ["San Jose US", "San José CR", "Alert CA"]
        );
        assert_eq!(found(&cities, "sanjo")[0], "Alert CA");
    }

    #[test]
    fn a_region_or_country_may_follow_the_name() {
        let cities = golden();
        for text in ["paris, texas", "Paris Tex", "paris US"] {
            assert_eq!(found(&cities, text), ["Paris US"], "{text}");
        }
        assert_eq!(found(&cities, "san jose, cr"), ["San José CR"]);
        assert_eq!(found(&cities, "wien at"), ["Vienna AT"]);
        assert_eq!(found(&cities, "paris, france"), ["Paris FR", "Paris US"]);
        assert!(found(&cities, "san francisco").is_empty());
    }

    #[test]
    fn a_city_carries_its_place_and_zone() {
        let cities = golden();
        let city = cities.search("san jose")[1];
        assert_eq!((&*city.country_code, &city.region), ("CR", &None));
        assert_eq!(&*city.time_zone, "America/Costa_Rica");
        assert!((city.longitude_east_deg + 84.08).abs() < 1e-9);
    }

    #[test]
    fn the_nearest_city_is_found_everywhere() {
        let cities = golden();
        let near = |latitude, longitude| cities.near(latitude, longitude).map(|city| &*city.name);
        assert_eq!(near(50.8, 7.1), Some("Köln"));
        assert_eq!(near(50.93 + 0.44, 6.95), Some("Köln"));
        assert_eq!(near(50.93 + 0.46, 6.95), None);
        assert_eq!(near(0.0, -30.0), None);
        assert_eq!(near(64.5, -165.41), None);
        for (latitude, longitude, zone) in [
            (-18.0, -179.9, "Pacific/Fiji"),
            (90.0, 0.0, "America/Iqaluit"),
            (90.0, 170.0, "America/Iqaluit"),
            (48.0, 3.0, "Europe/Paris"),
            (64.51, -165.42, "America/Nome"),
            (1.85, -157.4, "Pacific/Kiritimati"),
        ] {
            assert_eq!(cities.time_zone(latitude, longitude), Some(zone));
        }
    }

    #[test]
    fn a_damaged_pack_is_refused() {
        assert!(Cities::open(&GOLDEN[..GOLDEN.len() - 1]).is_err());
        assert!(Cities::open(b"").is_err());
    }
}
