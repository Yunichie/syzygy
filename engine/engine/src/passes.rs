use std::iter::successors;
use std::sync::Arc;

use almanac::{Pass, PassSearch, Span, night_window};
use astro::{Ephemeris, Observer};
use skydata::{Satellite, SatelliteKind};

use crate::satellites::{SatellitePack, orbit};
use crate::sky::Sky;

const FAINTEST_MAG: f64 = 3.5;
const TONIGHT_ROWS: usize = 5;
const NIGHTS_AHEAD: usize = 5;
const DAY_MS: i64 = 86_400_000;
const MAX_AGE_MS: i64 = 9 * DAY_MS;

#[derive(Clone, Debug, PartialEq)]
pub enum PassNews {
    Passes(Vec<(usize, Pass)>),
    NoData,
    Old { days: u32 },
    TooFar,
}

#[derive(Clone, Debug)]
pub struct PassFinder {
    pack: Option<Arc<SatellitePack>>,
    ephemeris: Ephemeris,
    observer: Observer,
    shown_ms: i64,
    now_ms: i64,
}

impl Sky {
    pub fn pass_finder(&self, now_ms: i64) -> PassFinder {
        let satellites = self.core().satellites.as_ref();
        PassFinder {
            pack: satellites.map(|satellites| Arc::clone(satellites.pack())),
            ephemeris: self.core().bodies.ephemeris().clone(),
            observer: self.observer(),
            shown_ms: self.heading_unix_ms(),
            now_ms,
        }
    }
}

impl PassFinder {
    pub fn satellite(&self, index: usize) -> Option<(Satellite, &str)> {
        let pack = self.pack.as_ref()?;
        Some((pack.satellite(index)?, pack.name(index)?))
    }

    pub fn tonight(&self) -> PassNews {
        let Some(pack) = &self.pack else {
            return PassNews::NoData;
        };
        let newest_ms = pack.newest_epoch_unix_ms();
        let night = self.night(self.shown_ms).filter(|night| {
            night.from_ms - newest_ms <= MAX_AGE_MS && newest_ms - night.until_ms <= MAX_AGE_MS
        });
        let Some(night) = night else {
            let age_ms = self.now_ms - newest_ms;
            if age_ms <= MAX_AGE_MS {
                return PassNews::TooFar;
            }
            let days = u32::try_from(age_ms / DAY_MS).unwrap_or(u32::MAX);
            return PassNews::Old { days };
        };
        let search = PassSearch::new(&self.ephemeris, self.observer, night);
        let bright = (0..pack.satellite_count())
            .filter_map(|index| Some((index, pack.satellite(index)?)))
            .filter(|(_, satellite)| satellite.is_bright);
        let passes = bright.flat_map(|(index, satellite)| {
            let is_station = satellite.kind == SatelliteKind::Station;
            let passes = self.passes(&search, &satellite).into_iter();
            passes.map(move |pass| (is_station, index, pass))
        });
        PassNews::Passes(chosen(passes.collect()))
    }

    pub fn next(&self, number: u32) -> Option<(usize, Pass)> {
        let index = self.pack.as_ref()?.find(number)?;
        let (satellite, _) = self.satellite(index)?;
        successors(self.night(self.shown_ms), |night| {
            self.night(night.until_ms)
        })
        .take(NIGHTS_AHEAD)
        .find_map(|night| {
            let search = PassSearch::new(&self.ephemeris, self.observer, night);
            Some((index, *self.passes(&search, &satellite).first()?))
        })
    }

    fn night(&self, unix_ms: i64) -> Option<Span> {
        night_window(&self.ephemeris, self.observer, unix_ms)
    }

    fn passes(&self, search: &PassSearch, satellite: &Satellite) -> Vec<Pass> {
        let mut passes = orbit(&satellite.elements)
            .map(|orbit| search.passes(&orbit, satellite.standard_mag))
            .unwrap_or_default();
        passes.retain(|pass| pass.until_ms > self.shown_ms);
        passes
    }
}

fn chosen(mut passes: Vec<(bool, usize, Pass)>) -> Vec<(usize, Pass)> {
    passes.retain(|(.., pass)| pass.brightest_mag <= FAINTEST_MAG);
    passes.sort_by(|(.., a), (.., b)| a.brightest_mag.total_cmp(&b.brightest_mag));
    let (stations, others): (Vec<_>, Vec<_>) =
        passes.into_iter().partition(|&(is_station, ..)| is_station);
    let mut rows: Vec<(usize, Pass)> = stations
        .into_iter()
        .map(|(_, index, pass)| (index, pass))
        .collect();
    for (_, index, pass) in others {
        if rows.len() < TONIGHT_ROWS && rows.iter().all(|&(listed, _)| listed != index) {
            rows.push((index, pass));
        }
    }
    rows.sort_by_key(|(_, pass)| pass.from_ms);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::satellites::tests::{EPOCH_MS, TOP_MS, sky_at, with_satellites};

    const STATION: u32 = 25_544;

    fn pass(from_ms: i64, brightest_mag: f64) -> Pass {
        Pass {
            from_ms,
            until_ms: from_ms + 60_000,
            highest_ms: from_ms,
            highest_rad: 1.0,
            from_azimuth_rad: 0.0,
            highest_azimuth_rad: 0.0,
            brightest_mag,
            ends_in_shadow: false,
        }
    }

    fn numbers(news: &PassNews, finder: &PassFinder) -> Vec<(u32, Pass)> {
        let PassNews::Passes(passes) = news else {
            panic!("{news:?}");
        };
        let number = |index| finder.satellite(index).unwrap().0.number;
        passes
            .iter()
            .map(|&(index, pass)| (number(index), pass))
            .collect()
    }

    #[test]
    fn stations_come_first_and_then_the_brightest() {
        let stations = [(10, 7), (3, 7), (6, 8)].map(|(at, index)| (true, index, pass(at, 3.0)));
        let others = [
            (1, 0, 1.1),
            (2, 0, 1.0),
            (9, 1, 1.5),
            (4, 2, 1.2),
            (5, 3, 3.6),
        ];
        let others = others.map(|(at, index, mag)| (false, index, pass(at, mag)));
        let faint_station = (true, 7, pass(0, 3.6));
        let all: Vec<_> = stations
            .into_iter()
            .chain(others)
            .chain([faint_station])
            .collect();
        let starts = |all| -> Vec<(i64, usize)> {
            chosen(all)
                .iter()
                .map(|(index, pass)| (pass.from_ms, *index))
                .collect()
        };
        assert_eq!(
            starts(all.clone()),
            [(2, 0), (3, 7), (4, 2), (6, 8), (10, 7)]
        );
        let many = (0..7).map(|at| (true, 7, pass(at, 0.0))).chain(all);
        assert_eq!(starts(many.collect()).len(), 10);
    }

    #[test]
    fn past_passes_are_left_out() {
        let sky = with_satellites(TOP_MS - 7_200_000);
        let finder = sky.pass_finder(EPOCH_MS);
        let evening = numbers(&finder.tonight(), &finder)
            .into_iter()
            .find(|(number, _)| *number == STATION)
            .unwrap()
            .1;
        assert!((evening.from_ms..evening.until_ms).contains(&TOP_MS));
        for (unix_ms, is_listed) in [(TOP_MS, true), (evening.until_ms + 1_000, false)] {
            let sky = with_satellites(unix_ms);
            let finder = sky.pass_finder(unix_ms);
            let found = numbers(&finder.tonight(), &finder);
            let is_evening = |pass: &Pass| (pass.until_ms - evening.until_ms).abs() < 1_000;
            assert_eq!(found.iter().any(|(_, pass)| is_evening(pass)), is_listed);
            let (_, next) = finder.next(STATION).unwrap();
            assert_eq!(is_evening(&next), is_listed);
        }
    }

    #[test]
    fn far_nights_are_not_guessed() {
        let news = |shown_days: i64, now_days: i64| {
            let sky = with_satellites(EPOCH_MS + shown_days * DAY_MS);
            let finder = sky.pass_finder(EPOCH_MS + now_days * DAY_MS);
            assert_eq!(finder.next(STATION).is_some(), shown_days == 0);
            finder.tonight()
        };
        assert!(matches!(news(0, 0), PassNews::Passes(_)));
        assert!(matches!(news(0, 12), PassNews::Passes(_)));
        for (shown_days, now_days) in [(10, 0), (30, 0), (-30, 0), (30, 9)] {
            assert_eq!(news(shown_days, now_days), PassNews::TooFar);
        }
        assert_eq!(news(10, 10), PassNews::Old { days: 10 });
        assert_eq!(news(30, 12), PassNews::Old { days: 12 });
        let without = sky_at(TOP_MS).pass_finder(TOP_MS);
        assert_eq!(without.tonight(), PassNews::NoData);
        assert_eq!(without.next(STATION), None);
    }

    #[test]
    fn a_night_without_orbits_is_not_called_empty() {
        let mut last_known_ms = 0;
        for shown_ms in (0..48).map(|quarter| EPOCH_MS + quarter * DAY_MS / 4) {
            let finder = with_satellites(shown_ms).pass_finder(shown_ms);
            let night = finder.night(shown_ms).unwrap();
            if let PassNews::Passes(_) = finder.tonight() {
                last_known_ms = night.until_ms - EPOCH_MS;
            }
        }
        assert!(
            (9 * DAY_MS..=10 * DAY_MS).contains(&last_known_ms),
            "{last_known_ms}"
        );
    }

    #[test]
    fn the_next_pass_is_found_days_ahead() {
        let mut finder = with_satellites(EPOCH_MS).pass_finder(EPOCH_MS);
        let mut longest_wait_ms = 0;
        for index in 0..5 {
            let (satellite, _) = finder.satellite(index).unwrap();
            let orbit = orbit(&satellite.elements).unwrap();
            let mut expected = Vec::new();
            let mut night = finder.night(EPOCH_MS).unwrap();
            for _ in 0..NIGHTS_AHEAD {
                let search = PassSearch::new(&finder.ephemeris, finder.observer, night);
                expected.extend(search.passes(&orbit, satellite.standard_mag));
                night = finder.night(night.until_ms).unwrap();
            }
            finder.shown_ms = EPOCH_MS;
            for expected in expected {
                let (_, found) = finder.next(satellite.number).unwrap();
                assert!((found.from_ms - expected.from_ms).abs() < 1_000, "{index}");
                longest_wait_ms = longest_wait_ms.max(expected.from_ms - finder.shown_ms);
                finder.shown_ms = expected.until_ms + 1_000;
            }
        }
        assert!(longest_wait_ms > DAY_MS, "{longest_wait_ms}");
    }

    #[test]
    fn a_finder_works_beside_the_sky() {
        let mut sky = with_satellites(TOP_MS);
        let finder = sky.pass_finder(TOP_MS);
        let search = std::thread::spawn(move || finder.tonight());
        sky.add_satellites(crate::satellites::tests::golden());
        assert!(sky.frame(1, TOP_MS).is_some());
        assert!(matches!(search.join().unwrap(), PassNews::Passes(_)));
    }
}
