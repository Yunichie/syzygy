use std::f64::consts::TAU;

use astro::{
    Ephemeris, Observer, SatelliteOrbit, SatellitePlace, SatelliteView, Utc, Vantage,
    extinction_mag, refraction_rad, rotate,
};

use crate::tonight::{MIN_ALTITUDE_RAD, sun_below};
use crate::{PRECISION_MS, Span, bisect};

const HIGHEST_SUN_RAD: f64 = (-6.0_f64).to_radians();
const LEAST_LIT: f64 = 0.5;
const SHORTEST_MS: i64 = 60_000;
const SEARCH_STEP_MS: usize = 30_000;
const COARSE_STEP_MS: usize = 10_000;
const TOP_MARGIN_MS: i64 = 10_000;
const FINE_STEP_MS: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub from_ms: i64,
    pub until_ms: i64,
    pub highest_ms: i64,
    pub highest_rad: f64,
    pub from_azimuth_rad: f64,
    pub highest_azimuth_rad: f64,
    pub brightest_mag: f64,
    pub ends_in_shadow: bool,
}

pub struct PassSearch<'a> {
    ephemeris: &'a Ephemeris,
    observer: Observer,
    views: Vec<(i64, SatelliteView)>,
}

struct Sighting {
    unix_ms: i64,
    azimuth_rad: f64,
    place: SatellitePlace,
}

impl<'a> PassSearch<'a> {
    pub fn new(ephemeris: &'a Ephemeris, observer: Observer, window: Span) -> Self {
        let views = sun_below(ephemeris, observer, HIGHEST_SUN_RAD, window)
            .into_iter()
            .flat_map(|dark| steps(dark, SEARCH_STEP_MS))
            .filter_map(|unix_ms| Some((unix_ms, view(ephemeris, observer, unix_ms)?.1)))
            .collect();
        Self {
            ephemeris,
            observer,
            views,
        }
    }

    pub fn passes(&self, orbit: &SatelliteOrbit, standard_mag: f64) -> Vec<Pass> {
        let mut passes = Vec::new();
        let mut started_ms = None;
        let mut previous_ms = self.views.first().map_or(0, |&(unix_ms, _)| unix_ms);
        for &(unix_ms, view) in &self.views {
            let is_seen = view.place(orbit).is_some_and(|place| is_seen(&place));
            let is_edge = is_seen == started_ms.is_none();
            if is_edge {
                let [before_ms, after_ms] = self.edge(orbit, previous_ms, unix_ms, is_seen);
                match started_ms.take() {
                    None => started_ms = Some(after_ms),
                    Some(from_ms) => {
                        passes.extend(self.pass(orbit, standard_mag, from_ms, before_ms));
                    }
                }
            }
            previous_ms = unix_ms;
        }
        if let Some(from_ms) = started_ms {
            passes.extend(self.pass(orbit, standard_mag, from_ms, previous_ms));
        }
        passes
    }

    fn edge(&self, orbit: &SatelliteOrbit, from_ms: i64, until_ms: i64, starts: bool) -> [i64; 2] {
        let side = |unix_ms| {
            let sighting = self.sighting(orbit, unix_ms);
            let is_seen = sighting.is_some_and(|sighting| is_seen(&sighting.place));
            Some(if is_seen == starts { 1.0 } else { -1.0 })
        };
        bisect(&side, from_ms, until_ms).unwrap_or([from_ms, until_ms])
    }

    fn pass(
        &self,
        orbit: &SatelliteOrbit,
        standard_mag: f64,
        from_ms: i64,
        until_ms: i64,
    ) -> Option<Pass> {
        if until_ms - from_ms < SHORTEST_MS {
            return None;
        }
        let sightings = |span, step_ms| {
            steps(span, step_ms).filter_map(|unix_ms| self.sighting(orbit, unix_ms))
        };
        let coarse: Vec<Sighting> = sightings(Span { from_ms, until_ms }, COARSE_STEP_MS).collect();
        let brightest_mag = coarse
            .iter()
            .filter_map(|sighting| {
                let altitude_rad = sighting.place.altitude_rad;
                let dimming_mag = extinction_mag(altitude_rad + refraction_rad(altitude_rad));
                Some(sighting.place.magnitude(standard_mag)? + dimming_mag)
            })
            .fold(f64::INFINITY, f64::min);
        let near_ms = highest(coarse.into_iter())?.unix_ms;
        let near_top = Span {
            from_ms: from_ms.max(near_ms - TOP_MARGIN_MS),
            until_ms: until_ms.min(near_ms + TOP_MARGIN_MS),
        };
        let top = highest(sightings(near_top, FINE_STEP_MS))?;
        let after = self.sighting(orbit, until_ms + PRECISION_MS);
        Some(Pass {
            from_ms,
            until_ms,
            highest_ms: top.unix_ms,
            highest_rad: top.place.altitude_rad,
            from_azimuth_rad: self.sighting(orbit, from_ms)?.azimuth_rad,
            highest_azimuth_rad: top.azimuth_rad,
            brightest_mag,
            ends_in_shadow: after.is_some_and(|after| {
                after.place.altitude_rad >= MIN_ALTITUDE_RAD && after.place.lit < LEAST_LIT
            }),
        })
    }

    fn sighting(&self, orbit: &SatelliteOrbit, unix_ms: i64) -> Option<Sighting> {
        let (vantage, view) = view(self.ephemeris, self.observer, unix_ms)?;
        let place = view.place(orbit)?;
        let [north, west, _] = rotate(vantage.horizontal_from_icrs, place.direction);
        Some(Sighting {
            unix_ms,
            azimuth_rad: (-west).atan2(north).rem_euclid(TAU),
            place,
        })
    }
}

fn highest(sightings: impl Iterator<Item = Sighting>) -> Option<Sighting> {
    sightings.max_by(|a, b| a.place.altitude_rad.total_cmp(&b.place.altitude_rad))
}

fn is_seen(place: &SatellitePlace) -> bool {
    place.altitude_rad >= MIN_ALTITUDE_RAD && place.lit >= LEAST_LIT
}

fn view(
    ephemeris: &Ephemeris,
    observer: Observer,
    unix_ms: i64,
) -> Option<(Vantage, SatelliteView)> {
    let vantage = ephemeris.vantage(Utc::from_unix_ms(unix_ms)?, observer);
    let view = SatelliteView::new(ephemeris, &vantage).ok()?;
    Some((vantage, view))
}

fn steps(span: Span, step_ms: usize) -> impl Iterator<Item = i64> {
    (span.from_ms..span.until_ms)
        .step_by(step_ms)
        .chain([span.until_ms])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::case_ephemeris;
    use astro::SatelliteElements;

    const DAY_MS: i64 = 86_400_000;
    const STATION: &str = "25544";
    const STATION_STANDARD_MAG: f64 = -1.8;
    const FASTEST_DEG_PER_S: f64 = 1.2;

    struct Row {
        number: &'static str,
        observer: Observer,
        noon_ms: i64,
        pass: Pass,
    }

    fn rows() -> Vec<Row> {
        let read = |line: &'static str| {
            let cells: Vec<&str> = line.split(',').collect();
            let angle_rad = |at: usize| cells[at].parse::<f64>().unwrap().to_radians();
            let unix_ms = |at: usize| cells[at].parse::<i64>().unwrap();
            Row {
                number: cells[0],
                observer: Observer {
                    latitude_rad: angle_rad(1),
                    longitude_east_rad: angle_rad(2),
                },
                noon_ms: unix_ms(3),
                pass: Pass {
                    from_ms: unix_ms(4),
                    until_ms: unix_ms(5),
                    highest_ms: unix_ms(6),
                    highest_rad: angle_rad(7),
                    from_azimuth_rad: angle_rad(8),
                    highest_azimuth_rad: angle_rad(9),
                    brightest_mag: 0.0,
                    ends_in_shadow: cells[10] == "1",
                },
            }
        };
        let lines = include_str!("../tests/data/satellite-passes.csv").lines();
        let rows: Vec<Row> = lines.skip(1).map(read).collect();
        assert_eq!(rows.len(), 159);
        rows
    }

    fn orbit(number: &str) -> SatelliteOrbit {
        let line = include_str!("../../astro/tests/data/satellites.csv")
            .lines()
            .find(|line| line.split(',').next() == Some(number))
            .unwrap();
        let cells: Vec<&str> = line.split(',').collect();
        let value = |at: usize| cells[at].parse::<f64>().unwrap();
        SatelliteOrbit::new(&SatelliteElements {
            epoch_unix_us: cells[1].parse().unwrap(),
            mean_motion_turns_per_day: value(2),
            eccentricity: value(3),
            inclination_deg: value(4),
            node_deg: value(5),
            perigee_deg: value(6),
            mean_anomaly_deg: value(7),
            drag_per_earth_radius: value(8),
        })
        .unwrap()
    }

    fn day_from(noon_ms: i64) -> Span {
        Span {
            from_ms: noon_ms,
            until_ms: noon_ms + DAY_MS,
        }
    }

    fn length_ms(pass: &Pass) -> i64 {
        pass.until_ms - pass.from_ms
    }

    #[test]
    fn passes_match_skyfield() {
        let ephemeris = case_ephemeris("passes");
        let rows = rows();
        let nights: Vec<&Row> = rows
            .chunk_by(|a, b| a.observer == b.observer && a.noon_ms == b.noon_ms)
            .filter_map(|night| night.first())
            .collect();
        assert_eq!(nights.len(), 20);
        for night in nights {
            let search = PassSearch::new(&ephemeris, night.observer, day_from(night.noon_ms));
            for number in [STATION, "48274", "90001", "90002", "100003"] {
                let expected: Vec<&Pass> = rows
                    .iter()
                    .filter(|row| {
                        row.number == number
                            && row.observer == night.observer
                            && row.noon_ms == night.noon_ms
                    })
                    .map(|row| &row.pass)
                    .filter(|pass| length_ms(pass) >= 60_000)
                    .collect();
                let found = search.passes(&orbit(number), 0.0);
                assert_eq!(found.len(), expected.len(), "{number} {}", night.noon_ms);
                for (found, expected) in found.iter().zip(expected) {
                    let near = |a: i64, b: i64| (a - b).abs() <= 5_000;
                    let apart_deg = |a: f64, b: f64, altitude_rad: f64| {
                        ((a - b).sin() * altitude_rad.cos()).abs().to_degrees()
                    };
                    let from_apart_deg =
                        apart_deg(found.from_azimuth_rad, expected.from_azimuth_rad, 0.0);
                    let highest_apart_deg = apart_deg(
                        found.highest_azimuth_rad,
                        expected.highest_azimuth_rad,
                        expected.highest_rad,
                    );
                    assert!(
                        near(found.from_ms, expected.from_ms)
                            && near(found.until_ms, expected.until_ms)
                            && near(found.highest_ms, expected.highest_ms)
                            && (found.highest_rad - expected.highest_rad)
                                .abs()
                                .to_degrees()
                                <= FASTEST_DEG_PER_S
                            && from_apart_deg <= 0.5
                            && highest_apart_deg <= FASTEST_DEG_PER_S
                            && found.ends_in_shadow == expected.ends_in_shadow,
                        "{number} {found:?} {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_short_pass_is_left_out() {
        let ephemeris = case_ephemeris("passes");
        for (seconds, is_listed) in [(50..60, false), (60..70, true)] {
            let rows = rows();
            let short = rows
                .iter()
                .find(|row| seconds.contains(&(length_ms(&row.pass) / 1_000)))
                .unwrap();
            let search = PassSearch::new(&ephemeris, short.observer, day_from(short.noon_ms));
            let found = search.passes(&orbit(short.number), 0.0);
            let is_found = |pass: &Pass| (pass.from_ms - short.pass.from_ms).abs() <= 5_000;
            assert_eq!(found.iter().any(is_found), is_listed, "{seconds:?}");
        }
    }

    #[test]
    fn a_bright_night_has_no_passes() {
        let ephemeris = case_ephemeris("passes");
        let noon_ms = rows()[0].noon_ms;
        for (latitude_deg, is_dark) in [(78.2_f64, true), (-78.2, false)] {
            let observer = Observer {
                latitude_rad: latitude_deg.to_radians(),
                longitude_east_rad: 0.0,
            };
            let search = PassSearch::new(&ephemeris, observer, day_from(noon_ms));
            let found = search.passes(&orbit("90001"), 0.0);
            assert_eq!(!found.is_empty(), is_dark, "{latitude_deg}");
        }
    }

    #[test]
    fn a_station_gets_as_bright_as_expected() {
        let ephemeris = case_ephemeris("passes");
        let rows = rows();
        let evening = rows.iter().find(|row| row.number == STATION).unwrap();
        let search = PassSearch::new(&ephemeris, evening.observer, day_from(evening.noon_ms));
        let found = search.passes(&orbit(STATION), STATION_STANDARD_MAG);
        let brightest_mag = found[0].brightest_mag;
        assert!((-4.5..-2.0).contains(&brightest_mag), "{brightest_mag}");
    }
}
