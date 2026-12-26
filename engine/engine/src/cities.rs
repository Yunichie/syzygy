use std::sync::OnceLock;

use skydata::{CitiesPack, PackError};

use crate::search::{Name, Names, fold};

const MAX_HITS: usize = 20;
const MAX_CHARS: usize = 64;
const NEAR_KM: f64 = 50.0;
const EARTH_RADIUS_KM: f64 = 6_371.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct City<'a> {
    pub name: &'a str,
    pub region: Option<&'a str>,
    pub country_code: &'a str,
    pub latitude_deg: f64,
    pub longitude_east_deg: f64,
    pub time_zone: &'a str,
    pub population: u32,
}

#[derive(Debug)]
pub struct Cities {
    pack: CitiesPack<Vec<u8>>,
    index: OnceLock<Index>,
}

#[derive(Debug)]
struct Index {
    titles: Names,
    other_names: Names,
}

impl Index {
    fn of(pack: &CitiesPack<Vec<u8>>) -> Self {
        let names = pack.names();
        let is_title = |at: usize| {
            let before = at.checked_sub(1).and_then(|before| names.get(before));
            before.map(|(id, _)| id) != names.get(at).map(|(id, _)| id)
        };
        let which = |wanted: bool| {
            (0..names.len())
                .filter(move |&at| is_title(at) == wanted)
                .filter_map(|at| names.get(at))
                .filter_map(|(id, name)| Some((u32::try_from(id).ok()?, name)))
        };
        Self {
            titles: Names::of(which(true)),
            other_names: Names::of(which(false)),
        }
    }
}

impl Cities {
    pub fn open(bytes: Vec<u8>) -> Result<Self, PackError> {
        Ok(Self {
            pack: CitiesPack::open(bytes)?,
            index: OnceLock::new(),
        })
    }

    fn city(&self, index: usize) -> Option<City<'_>> {
        let city = self.pack.city(index)?;
        Some(City {
            name: self.pack.names().of(index).next()?,
            region: city.region,
            country_code: city.country_code,
            latitude_deg: city.latitude_deg,
            longitude_east_deg: city.longitude_east_deg,
            time_zone: city.time_zone,
            population: city.population,
        })
    }

    pub fn search(&self, text: &str) -> Vec<City<'_>> {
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

    fn named(
        &self,
        folded: &str,
        whole: bool,
        wanted: impl Fn(&City<'_>) -> bool,
    ) -> Vec<City<'_>> {
        let words = folded.split(' ').count();
        let query = folded.replace(' ', "");
        if query.is_empty() {
            return Vec::new();
        }
        let rank = |name: &Name| {
            let same_words = name.word_count() == words;
            match name.start_rank(&query)? {
                1.. if whole => None,
                0 if !same_words => Some(1),
                rank => Some(rank),
            }
        };
        let index = self.index.get_or_init(|| Index::of(&self.pack));
        let titles = index.titles.iter().map(|name| (false, name));
        let others = index.other_names.iter().map(|name| (true, name));
        let mut hits: Vec<(usize, bool, u32)> = titles
            .chain(others)
            .filter_map(|(is_other, name)| Some((rank(&name)?, is_other, name.id)))
            .collect();
        hits.sort_unstable();
        let mut found: Vec<u32> = Vec::new();
        let mut cities = Vec::new();
        for (_, _, id) in hits {
            if found.len() == MAX_HITS {
                break;
            }
            let city = usize::try_from(id).ok().and_then(|id| self.city(id));
            if let Some(city) = city.filter(|city| !found.contains(&id) && wanted(city)) {
                found.push(id);
                cities.push(city);
            }
        }
        cities
    }

    pub fn near(&self, latitude_deg: f64, longitude_east_deg: f64) -> Option<City<'_>> {
        let place = direction(latitude_deg.to_radians(), longitude_east_deg.to_radians());
        let (index, cosine) = self.nearest(place)?;
        let distance_km = cosine.clamp(-1.0, 1.0).acos() * EARTH_RADIUS_KM;
        self.city(index).filter(|_| distance_km <= NEAR_KM)
    }

    pub fn time_zone(&self, latitude_deg: f64, longitude_east_deg: f64) -> Option<&str> {
        let place = direction(latitude_deg.to_radians(), longitude_east_deg.to_radians());
        let (index, cosine) = self.nearest(place)?;
        let zones = self.pack.zones();
        zones
            .map(|(name, latitude, longitude)| {
                (name, astro::dot(place, direction(latitude, longitude)))
            })
            .chain([(self.pack.city(index)?.time_zone, cosine)])
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(name, _)| name)
    }

    fn nearest(&self, place: [f64; 3]) -> Option<(usize, f64)> {
        (0..self.pack.city_count())
            .filter_map(|index| {
                let city = self.pack.city(index)?;
                let there = direction(
                    city.latitude_deg.to_radians(),
                    city.longitude_east_deg.to_radians(),
                );
                Some((index, astro::dot(place, there)))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
}

fn is_in(city: &City<'_>, area: &str) -> bool {
    city.country_code.eq_ignore_ascii_case(area)
        || city
            .region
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
        Cities::open(GOLDEN.to_vec()).unwrap()
    }

    fn found(cities: &Cities, text: &str) -> Vec<String> {
        let found = cities.search(text);
        let title = |city: &City<'_>| format!("{} {}", city.name, city.country_code);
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

    fn renamed(id: u32, name: &str) -> Cities {
        let cities = golden();
        let titles = (0..).zip((0..8).filter_map(|index| Some(cities.city(index)?.name)));
        let titles = titles.map(|(at, title)| (at, if at == id { name } else { title }));
        let index = Index {
            titles: Names::of(titles),
            ..Index::of(&cities.pack)
        };
        Cities {
            index: index.into(),
            ..golden()
        }
    }

    #[test]
    fn own_names_and_whole_words_come_first() {
        let cities = renamed(7, "Viborg");
        assert_eq!(found(&cities, "vi"), ["Vienna AT", "Alert CA"]);
        let cities = renamed(7, "Lutetia Nova");
        assert_eq!(found(&cities, "lutet"), ["Alert CA", "Paris FR"]);
        let cities = renamed(7, "Sanjō");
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
        assert_eq!((city.country_code, city.region), ("CR", None));
        assert_eq!(city.time_zone, "America/Costa_Rica");
        assert!((city.longitude_east_deg + 84.08).abs() < 1e-9);
    }

    #[test]
    fn the_nearest_city_is_found_everywhere() {
        let cities = golden();
        let near = |latitude, longitude| cities.near(latitude, longitude).map(|city| city.name);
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
        assert!(Cities::open(GOLDEN[..GOLDEN.len() - 1].to_vec()).is_err());
        assert!(Cities::open(Vec::new()).is_err());
    }
}
