use std::f64::consts::{PI, TAU};

use astro::{AU_KM, Body, Ephemeris, Observer, Utc};

use crate::tonight::{
    DAY_MS, MIN_ALTITUDE_RAD, MIN_SPELL_MS, Sighting, sighting_at, sightings_and_spells, skies,
    solar_noon_near, sun_below,
};
use crate::{
    ALTITUDE, ASTRONOMICAL_RAD, Night, STEP_MS, SUN_MOON_RISE_RAD, Sight, Span, altitude_and_west,
    altitude_west,
};

const MEETING_BODIES: [Body; 6] = [
    Body::Moon,
    Body::Mercury,
    Body::Venus,
    Body::Mars,
    Body::Jupiter,
    Body::Saturn,
];
const MOON_MEETING_RAD: f64 = 5.0_f64.to_radians();
const PLANET_MEETING_RAD: f64 = 2.0_f64.to_radians();
const MOON_RADIUS_KM: f64 = 1_737.4;
const TOP_HOURLY_RATE: f64 = 100.0;
const MAX_HIGHLIGHTS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shower {
    pub direction: [f64; 3],
    pub peak_longitude_rad: f64,
    pub zenithal_hourly_rate: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Highlight {
    Meeting {
        bodies: [Body; 2],
        separation_rad: f64,
        covered: bool,
        best_ms: i64,
    },
    Shower {
        index: usize,
        hourly_rate: f64,
        moonlit: bool,
        best_ms: i64,
    },
}

impl Highlight {
    fn best_ms(&self) -> i64 {
        match *self {
            Highlight::Meeting { best_ms, .. } | Highlight::Shower { best_ms, .. } => best_ms,
        }
    }

    fn score(&self) -> f64 {
        match *self {
            Highlight::Meeting {
                bodies,
                separation_rad,
                ..
            } => 1.0 - separation_rad / meeting_limit_rad(bodies),
            Highlight::Shower { hourly_rate, .. } => (hourly_rate / TOP_HOURLY_RATE).min(1.0),
        }
    }
}

pub fn highlights(
    ephemeris: &Ephemeris,
    observer: Observer,
    night: &Night,
    showers: &[Shower],
) -> Vec<Highlight> {
    let mut found = night
        .sun_down
        .and_then(|sun_down| meetings(ephemeris, observer, sun_down))
        .unwrap_or_default();
    found.extend(
        showers
            .iter()
            .enumerate()
            .filter_map(|(index, shower)| peak(ephemeris, observer, night, index, shower)),
    );
    found.sort_by(|a, b| {
        let best_first = b.score().total_cmp(&a.score());
        best_first.then(a.best_ms().cmp(&b.best_ms()))
    });
    found.truncate(MAX_HIGHLIGHTS);
    found
}

fn meetings(ephemeris: &Ephemeris, observer: Observer, sun_down: Span) -> Option<Vec<Highlight>> {
    let skies = skies(ephemeris, observer, sun_down)?;
    let seen = MEETING_BODIES
        .into_iter()
        .map(|body| sightings_and_spells(ephemeris, observer, body, &skies))
        .collect::<Option<Vec<_>>>()?;
    let bodies = || MEETING_BODIES.into_iter().zip(&seen).enumerate();
    let mut meetings = Vec::new();
    for (index, (first, (first_sightings, first_spells))) in bodies() {
        for (_, (second, (second_sightings, second_spells))) in bodies().skip(index + 1) {
            let spells = shared_spells(first_spells, second_spells);
            let edges = spells
                .iter()
                .flat_map(|spell| [spell.from_ms, spell.until_ms])
                .map(|unix_ms| {
                    let sighting = |body| sighting_at(ephemeris, observer, body, unix_ms);
                    Some((sighting(first)?, sighting(second)?))
                })
                .collect::<Option<Vec<_>>>()?;
            let shared = |sighting: &Sighting| {
                spells
                    .iter()
                    .any(|spell| (spell.from_ms..=spell.until_ms).contains(&sighting.unix_ms))
            };
            let closest = first_sightings
                .iter()
                .zip(second_sightings)
                .filter(|(sighting, _)| shared(sighting))
                .chain(edges.iter().map(|(a, b)| (a, b)))
                .map(|(a, b)| (separation_rad(a.direction, b.direction), a, b))
                .min_by(|(a_rad, ..), (b_rad, ..)| a_rad.total_cmp(b_rad));
            let Some((separation_rad, a, b)) = closest else {
                continue;
            };
            let bodies = if first == Body::Moon || b.dimmed_mag < a.dimmed_mag {
                [second, first]
            } else {
                [first, second]
            };
            if separation_rad <= meeting_limit_rad(bodies) {
                meetings.push(Highlight::Meeting {
                    bodies,
                    separation_rad,
                    covered: first == Body::Moon && separation_rad < moon_radius_rad(a.distance_au),
                    best_ms: a.unix_ms,
                });
            }
        }
    }
    Some(meetings)
}

fn meeting_limit_rad(bodies: [Body; 2]) -> f64 {
    if bodies.contains(&Body::Moon) {
        MOON_MEETING_RAD
    } else {
        PLANET_MEETING_RAD
    }
}

fn moon_radius_rad(distance_au: f64) -> f64 {
    (MOON_RADIUS_KM / (distance_au * AU_KM)).asin()
}

fn shared_spells(first: &[Span], second: &[Span]) -> Vec<Span> {
    first
        .iter()
        .flat_map(|a| {
            second.iter().map(|b| Span {
                from_ms: a.from_ms.max(b.from_ms),
                until_ms: a.until_ms.min(b.until_ms),
            })
        })
        .filter(|spell| spell.until_ms - spell.from_ms >= MIN_SPELL_MS)
        .collect()
}

fn separation_rad(a: [f64; 3], b: [f64; 3]) -> f64 {
    let chord_squared: f64 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
    2.0 * (chord_squared.sqrt() / 2.0).min(1.0).asin()
}

fn peak(
    ephemeris: &Ephemeris,
    observer: Observer,
    night: &Night,
    index: usize,
    shower: &Shower,
) -> Option<Highlight> {
    let past_peak_rad = |unix_ms| {
        let longitude_rad = ephemeris
            .geocentric_longitude_rad(Body::Sun, Utc::from_unix_ms(unix_ms)?)
            .ok()?;
        Some((longitude_rad - shower.peak_longitude_rad + PI).rem_euclid(TAU) - PI)
    };
    let peaks_between =
        |from_ms, until_ms| Some(past_peak_rad(from_ms)? < 0.0 && past_peak_rad(until_ms)? >= 0.0);
    let Span { from_ms, until_ms } = night.window;
    if !peaks_between(from_ms - DAY_MS, until_ms + DAY_MS)? {
        return None;
    }
    let best_moment =
        |from_ms, until_ms| best_moment(ephemeris, observer, from_ms, until_ms, shower.direction);
    let (best_ms, altitude_rad) = best_moment(from_ms, until_ms)?;
    let noon_before_ms = solar_noon_near(ephemeris, observer, from_ms - DAY_MS)?;
    let noon_after_ms = solar_noon_near(ephemeris, observer, until_ms + DAY_MS)?;
    let nearest_from_ms = best_moment(noon_before_ms, from_ms)
        .map_or(best_ms - DAY_MS, |(before_ms, _)| {
            i64::midpoint(before_ms, best_ms)
        });
    let nearest_until_ms = best_moment(until_ms, noon_after_ms)
        .map_or(best_ms + DAY_MS, |(after_ms, _)| {
            i64::midpoint(best_ms, after_ms)
        });
    if altitude_rad < MIN_ALTITUDE_RAD || !peaks_between(nearest_from_ms, nearest_until_ms)? {
        return None;
    }
    let moon = altitude_and_west(ephemeris, Sight::Body(Body::Moon), observer, best_ms)?;
    Some(Highlight::Shower {
        index,
        hourly_rate: shower.zenithal_hourly_rate * altitude_rad.sin(),
        moonlit: moon[ALTITUDE] >= SUN_MOON_RISE_RAD && night.moon.illuminated > 0.5,
        best_ms,
    })
}

fn best_moment(
    ephemeris: &Ephemeris,
    observer: Observer,
    from_ms: i64,
    until_ms: i64,
    direction: [f64; 3],
) -> Option<(i64, f64)> {
    let search = Span {
        from_ms: (from_ms.div_euclid(STEP_MS) + 1) * STEP_MS,
        until_ms,
    };
    let dark = sun_below(ephemeris, observer, ASTRONOMICAL_RAD, search)?;
    skies(ephemeris, observer, dark)?
        .iter()
        .map(|sky| {
            let place = altitude_west(sky.horizontal_from_icrs, direction);
            (sky.unix_ms, place[ALTITUDE])
        })
        .max_by(|(_, a_rad), (_, b_rad)| a_rad.total_cmp(b_rad))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::case_series;
    use crate::tonight::tests::{Case, body_named, cases, is_visible};
    use astro::{ChebyshevSeries, horizontal_from_icrs};

    const HOUR_MS: i64 = 3_600_000;
    const MINUTE_MS: i64 = 60_000;
    const VENUS_MARS_CASE: usize = 18;
    const PERSEIDS_CASE: usize = 20;
    const PERSEIDS_AFTER_A_BRIGHT_NIGHT_CASE: usize = 22;

    fn found(case: &Case, showers: &[Shower]) -> Vec<Highlight> {
        let night = case.night(case.shown_ms);
        highlights(&case.ephemeris, case.observer, &night, showers)
    }

    fn meetings(case: &Case) -> Vec<([Body; 2], f64, bool, i64)> {
        found(case, &[])
            .into_iter()
            .map(|highlight| match highlight {
                Highlight::Meeting {
                    bodies,
                    separation_rad,
                    covered,
                    best_ms,
                } => (bodies, separation_rad, covered, best_ms),
                Highlight::Shower { .. } => panic!("{highlight:?}"),
            })
            .collect()
    }

    fn sun_longitude_rad(case: &Case, unix_ms: i64) -> f64 {
        let utc = Utc::from_unix_ms(unix_ms).unwrap();
        case.ephemeris
            .geocentric_longitude_rad(Body::Sun, utc)
            .unwrap()
    }

    fn culminating(
        case: &Case,
        unix_ms: i64,
        altitude_deg: f64,
        zenithal_hourly_rate: f64,
    ) -> Shower {
        let utc = Utc::from_unix_ms(unix_ms).unwrap();
        let [north, _, up] = horizontal_from_icrs(utc, case.observer);
        let (sin, cos) = altitude_deg.to_radians().sin_cos();
        let poleward = case.observer.latitude_rad.signum();
        Shower {
            direction: std::array::from_fn(|axis| sin * up[axis] - poleward * cos * north[axis]),
            peak_longitude_rad: sun_longitude_rad(case, unix_ms),
            zenithal_hourly_rate,
        }
    }

    fn dark_middle_ms(case: &Case) -> i64 {
        let dark = case.expected.dark.unwrap();
        (dark.from_ms + dark.until_ms) / 2
    }

    fn with_series_copied(case: &str, from: Body, to: Body) -> Ephemeris {
        let (ratio, mut series) = case_series(case);
        let mut copy = series
            .iter()
            .find(|entry| entry.naif_id == from.naif_id())
            .unwrap()
            .clone();
        copy.naif_id = to.naif_id();
        series.retain(|entry| entry.naif_id != to.naif_id());
        series.push(copy);
        Ephemeris::new(ratio, series).unwrap()
    }

    fn with_body_beside_jupiter(
        case: &Case,
        body: Body,
        distance_au: f64,
        offset_deg: f64,
    ) -> Ephemeris {
        const EARTH_POLAR_RADIUS_KM: f64 = 6_356.752;
        let unix_ms = dark_middle_ms(case);
        let utc = Utc::from_unix_ms(unix_ms).unwrap();
        let still = |naif_id, position_km: [f64; 3]| ChebyshevSeries {
            naif_id,
            start_jd: 2_440_587.5 + unix_ms as f64 / 86_400_000.0 - 100.0,
            interval_days: 200.0,
            degree: 0,
            coefficients: position_km.to_vec(),
        };
        let apparent = |body| case.ephemeris.apparent(body, utc, case.observer).unwrap();
        let [x, y, z] = apparent(Body::Jupiter).direction;
        let (sin, cos) = offset_deg.to_radians().sin_cos();
        let across = [y / x.hypot(y), -x / x.hypot(y), 0.0];
        let earth_moon_barycentre = still(3, [0.0; 3]);
        let mut series = vec![earth_moon_barycentre];
        let [_, _, up] = horizontal_from_icrs(utc, case.observer);
        series.extend(Body::ALL.map(|entry| {
            let (direction, distance_au) = if entry == body {
                let beside = |axis| cos * [x, y, z][axis] + sin * across[axis];
                (std::array::from_fn(beside), distance_au)
            } else {
                let place = apparent(entry);
                (place.direction, place.distance_au)
            };
            let position_km = |axis: usize| {
                up[axis] * EARTH_POLAR_RADIUS_KM + direction[axis] * distance_au * AU_KM
            };
            still(entry.naif_id(), std::array::from_fn(position_km))
        }));
        Ephemeris::new(1e12, series).unwrap()
    }

    #[test]
    fn meetings_are_within_two_degrees_or_five_from_the_moon() {
        let real = &cases()[0];
        let case = &mut cases()[0];
        for (body, limit_deg) in [(Body::Mars, 2.0), (Body::Moon, 5.0)] {
            for (offset_deg, is_close) in [(limit_deg - 0.01, true), (limit_deg + 0.01, false)] {
                case.ephemeris = with_body_beside_jupiter(real, body, 1.0, offset_deg);
                for other in [Body::Jupiter, body] {
                    assert!(is_visible(case, other, dark_middle_ms(case)), "{other:?}");
                }
                let found = meetings(case);
                assert_eq!(
                    found.len(),
                    usize::from(is_close),
                    "{offset_deg}: {found:?}"
                );
                for (bodies, separation_rad, ..) in found {
                    assert!(bodies.contains(&Body::Jupiter) && bodies.contains(&body));
                    let error_deg = separation_rad.to_degrees() - offset_deg;
                    assert!(error_deg.abs() <= 0.005, "{error_deg}");
                }
            }
        }
    }

    #[test]
    fn a_planet_behind_the_moon_is_covered() {
        let moon_distance_au = 0.0025;
        let moon_radius_deg = 0.266_17;
        let real = &mut cases()[0];
        real.observer.latitude_rad = std::f64::consts::FRAC_PI_2;
        let case = &mut cases()[0];
        case.observer = real.observer;
        for (offset_deg, is_covered) in [
            (moon_radius_deg - 0.0005, true),
            (moon_radius_deg + 0.0005, false),
        ] {
            case.ephemeris =
                with_body_beside_jupiter(real, Body::Moon, moon_distance_au, offset_deg);
            let [(bodies, separation_rad, covered, _)] = meetings(case)[..] else {
                panic!("{offset_deg}");
            };
            assert_eq!(bodies, [Body::Jupiter, Body::Moon]);
            assert!((separation_rad.to_degrees() - offset_deg).abs() <= 0.0002);
            assert_eq!(covered, is_covered, "{offset_deg}");
        }
        case.ephemeris = with_body_beside_jupiter(real, Body::Mars, moon_distance_au, 0.0);
        assert!(!meetings(case)[0].2);
    }

    #[test]
    fn meetings_match_astropy() {
        let mut moon_meetings = 0;
        let mut planet_meetings = 0;
        let mut at_an_edge = 0;
        let covered_rows: Vec<Vec<&str>> = include_str!("../tests/data/tonight-covered.csv")
            .lines()
            .skip(1)
            .map(|line| line.split(',').collect())
            .collect();
        assert_eq!(covered_rows.len(), 1);
        for case in cases() {
            let mut expected: Vec<_> = include_str!("../tests/data/tonight-meetings.csv")
                .lines()
                .skip(1)
                .map(|line| line.split(',').collect::<Vec<_>>())
                .filter(|cells| cells[0] == case.name)
                .collect();
            let mut found = meetings(&case);
            let bodies = |cells: &Vec<&str>| [body_named(cells[1]), body_named(cells[2])];
            found.sort_by_key(|(bodies, ..)| bodies.map(Body::naif_id));
            expected.sort_by_key(|cells| bodies(cells).map(Body::naif_id));
            assert_eq!(found.len(), expected.len(), "case {}: {found:?}", case.name);
            for ((found_bodies, separation_rad, covered, best_ms), cells) in
                found.iter().zip(&expected)
            {
                let is_covered = covered_rows.iter().any(|row| row[..2] == cells[..2]);
                assert_eq!(*covered, is_covered, "{cells:?}");
                assert_eq!(*found_bodies, bodies(cells));
                let separation_error_deg =
                    separation_rad.to_degrees() - cells[3].parse::<f64>().unwrap();
                let time_error_ms = best_ms - cells[4].parse::<i64>().unwrap();
                println!("{cells:?}: {separation_error_deg} deg, {time_error_ms} ms");
                assert!(separation_error_deg.abs() <= 0.05, "{cells:?}");
                assert!(time_error_ms.abs() <= 10 * MINUTE_MS, "{cells:?}");
                if found_bodies[1] == Body::Moon {
                    moon_meetings += 1;
                } else {
                    planet_meetings += 1;
                }
                let both_visible = |unix_ms| {
                    found_bodies
                        .iter()
                        .all(|&body| is_visible(&case, body, unix_ms))
                };
                assert!(both_visible(*best_ms));
                if !(both_visible(best_ms - MINUTE_MS) && both_visible(best_ms + MINUTE_MS)) {
                    at_an_edge += 1;
                }
            }
        }
        assert!(moon_meetings > 0 && planet_meetings > 0);
        assert_eq!(at_an_edge, 3);
    }

    #[test]
    fn uranus_and_neptune_have_no_meetings() {
        let case = &mut cases()[0];
        for body in [Body::Uranus, Body::Neptune] {
            case.ephemeris = with_series_copied(case.name, Body::Jupiter, body);
            let dark_ms = dark_middle_ms(case);
            assert!([Body::Jupiter, body].map(|body| is_visible(case, body, dark_ms)) == [true; 2]);
            assert_eq!(meetings(case), []);
        }
    }

    #[test]
    fn the_brighter_planet_comes_first() {
        let case = &mut cases()[0];
        case.ephemeris = with_series_copied(case.name, Body::Jupiter, Body::Mars);
        let found = meetings(case);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, [Body::Jupiter, Body::Mars]);
    }

    #[test]
    fn meetings_need_ten_minutes_together() {
        let spell = |from_ms, until_ms| Span { from_ms, until_ms };
        let evening = spell(0, 2_000_000);
        let short = spell(1_400_001, 3_000_000);
        let long_enough = spell(1_400_000, 3_000_000);
        assert_eq!(shared_spells(&[evening], &[short]), []);
        assert_eq!(
            shared_spells(&[evening], &[long_enough]),
            [spell(1_400_000, 2_000_000)]
        );
        let morning = spell(5_000_000, 6_000_000);
        assert_eq!(
            shared_spells(&[evening, morning], &[short, morning]),
            [morning]
        );
        assert_eq!(
            shared_spells(&[evening, morning], &[long_enough, morning]),
            [spell(1_400_000, 2_000_000), morning]
        );
    }

    #[test]
    fn showers_match_astropy() {
        let rows: Vec<(&str, [f64; 5])> = include_str!("../tests/data/tonight-showers.csv")
            .lines()
            .skip(1)
            .map(|line| {
                let (case, cells) = line.split_once(',').unwrap();
                let mut cells = cells.split(',').map(|cell| cell.parse().unwrap());
                (case, std::array::from_fn(|_| cells.next().unwrap()))
            })
            .collect();
        let showers = [
            [271.0_f64, 219.9, 75.4],
            [0.0, 180.0, 0.0],
            [140.19, 48.2, 58.1],
            [140.22, 48.2, 58.1],
            [140.25, 48.2, 58.1],
        ];
        let mut listed = 0;
        for case in cases() {
            let night = case.night(case.shown_ms);
            for [peak_deg, ra_deg, dec_deg] in showers {
                let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
                let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
                let shower = Shower {
                    direction: [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec],
                    peak_longitude_rad: peak_deg.to_radians(),
                    zenithal_hourly_rate: 100.0,
                };
                let expected = rows.iter().find(|(name, [peak, .., altitude_deg])| {
                    *name == case.name && (peak - peak_deg).abs() < 1e-9 && *altitude_deg >= 10.0
                });
                let found = peak(&case.ephemeris, case.observer, &night, 0, &shower);
                assert_eq!(
                    found.is_some(),
                    expected.is_some(),
                    "case {}, peak {peak_deg}",
                    case.name
                );
                let (
                    Some(Highlight::Shower {
                        hourly_rate,
                        best_ms,
                        ..
                    }),
                    Some((_, [.., highest_ms, altitude_deg])),
                ) = (found, expected)
                else {
                    continue;
                };
                let rate_error = hourly_rate - 100.0 * altitude_deg.to_radians().sin();
                assert!(rate_error.abs() <= 0.1, "{rate_error}");
                let time_error_ms = best_ms as f64 - highest_ms;
                assert!(time_error_ms.abs() <= 330_000.0, "{time_error_ms}");
                listed += 1;
            }
        }
        assert_eq!(listed, 8);
    }

    #[test]
    fn a_shower_peaks_on_one_night_a_year() {
        let case = &cases()[PERSEIDS_CASE];
        let nights_asked_at = |hours: i64| -> Vec<Night> {
            (-1..=2)
                .map(|days| case.night(case.shown_ms + (24 * days + hours) * HOUR_MS))
                .collect()
        };
        let evenings = nights_asked_at(0);
        let mornings = nights_asked_at(5);
        let noon_ms = evenings[1].window.until_ms;
        for (highest_ms, altitude_deg) in [
            (noon_ms - 12 * HOUR_MS, 60.0),
            (noon_ms - 7 * HOUR_MS, 80.0),
            (noon_ms, 115.0),
            (noon_ms + 2 * MINUTE_MS, 115.0),
        ] {
            let listed = |nights: &[Night], peak_longitude_rad| -> Vec<(usize, i64)> {
                let shower = Shower {
                    peak_longitude_rad,
                    ..culminating(case, highest_ms, altitude_deg, 100.0)
                };
                let best_ms = |night| {
                    let found = peak(&case.ephemeris, case.observer, night, 0, &shower)?;
                    Some(found.best_ms())
                };
                nights
                    .iter()
                    .enumerate()
                    .filter_map(|(index, night)| Some((index, best_ms(night)?)))
                    .collect()
            };
            let listed_at = |peak_ms| {
                let longitude_rad = sun_longitude_rad(case, peak_ms);
                let found = listed(&evenings, longitude_rad);
                assert_eq!(found, listed(&mornings, longitude_rad), "{peak_ms}");
                assert_eq!(found.len(), 1, "{peak_ms}: {found:?}");
                assert_eq!(listed(&evenings, longitude_rad + PI), []);
                found[0]
            };
            let first = listed_at(noon_ms - 12 * HOUR_MS);
            let second = listed_at(noon_ms + 12 * HOUR_MS);
            assert_eq!([first.0, second.0], [1, 2]);
            let middle_ms = i64::midpoint(first.1, second.1);
            for (peak_ms, expected) in [
                (middle_ms - MINUTE_MS, first),
                (middle_ms - 400, first),
                (middle_ms - 10, first),
                (middle_ms, first),
                (middle_ms + 10, second),
                (middle_ms + 400, second),
                (middle_ms + MINUTE_MS, second),
            ] {
                assert_eq!(listed_at(peak_ms), expected, "{}", peak_ms - middle_ms);
            }
        }
    }

    #[test]
    fn a_shower_is_listed_within_a_day_of_its_peak() {
        let cases = &mut cases();
        cases[VENUS_MARS_CASE].observer.latitude_rad = (-51.4_f64).to_radians();
        for (index, days_to_bright_night) in [
            (PERSEIDS_AFTER_A_BRIGHT_NIGHT_CASE, -1),
            (VENUS_MARS_CASE, 1),
        ] {
            let case = &cases[index];
            let night = case.night(case.shown_ms);
            let bright_night = case.night(case.shown_ms + days_to_bright_night * 24 * HOUR_MS);
            assert_eq!(bright_night.dark, None);
            let dark = night.dark.unwrap();
            let middle_ms = i64::midpoint(dark.from_ms, dark.until_ms);
            let shower = culminating(case, middle_ms, 90.0, 100.0);
            for (hours, is_listed) in [(25, false), (23, true), (13, true), (0, true)] {
                let peak_ms = middle_ms + days_to_bright_night * hours * HOUR_MS;
                let shower = Shower {
                    peak_longitude_rad: sun_longitude_rad(case, peak_ms),
                    ..shower
                };
                let found = |night| peak(&case.ephemeris, case.observer, night, 0, &shower);
                assert_eq!(found(&night).is_some(), is_listed, "case {index}, {hours}");
                assert_eq!(found(&bright_night), None);
            }
        }
    }

    #[test]
    fn the_best_moment_is_inside_a_dark_polar_day() {
        let case = &mut cases()[2];
        case.observer.latitude_rad = 88.0_f64.to_radians();
        let night = case.night(case.shown_ms);
        assert_eq!(night.dark, Some(night.window));
        let Span { from_ms, until_ms } = night.window;
        let sample_before_ms = from_ms.div_euclid(STEP_MS) * STEP_MS;
        let direction = culminating(case, sample_before_ms, 60.0, 100.0).direction;
        let (best_ms, _) =
            best_moment(&case.ephemeris, case.observer, from_ms, until_ms, direction).unwrap();
        assert!((from_ms..=until_ms).contains(&best_ms));
    }

    #[test]
    fn the_best_moment_is_inside_a_night_that_starts_after_noon() {
        let case = &mut cases()[0];
        case.observer.latitude_rad = 84.566_f64.to_radians();
        let night = case.night(case.shown_ms);
        let dark = night.dark.unwrap();
        let (ra_sin, ra_cos) = 113.5_f64.to_radians().sin_cos();
        let (dec_sin, dec_cos) = 32.3_f64.to_radians().sin_cos();
        let geminids = [dec_cos * ra_cos, dec_cos * ra_sin, dec_sin];
        let Span { from_ms, until_ms } = night.window;
        let (best_ms, altitude_rad) =
            best_moment(&case.ephemeris, case.observer, from_ms, until_ms, geminids).unwrap();
        assert!(
            (from_ms..=until_ms).contains(&best_ms),
            "{}",
            best_ms - from_ms
        );
        let first_mark_ms = (dark.from_ms.div_euclid(STEP_MS) + 1) * STEP_MS;
        for unix_ms in (first_mark_ms..=dark.until_ms).step_by(usize::try_from(STEP_MS).unwrap()) {
            let utc = Utc::from_unix_ms(unix_ms).unwrap();
            let [_, _, up] = horizontal_from_icrs(utc, case.observer);
            let sine: f64 = up.iter().zip(geminids).map(|(up, to)| up * to).sum();
            assert!(sine.asin() <= altitude_rad + 1e-9, "{unix_ms}");
        }
    }

    #[test]
    fn a_radiant_that_stays_low_is_left_out() {
        for case in [&cases()[0], &cases()[1]] {
            let middle_ms = dark_middle_ms(case);
            let low = culminating(case, middle_ms, 9.9, 100.0);
            let high = culminating(case, middle_ms, 10.1, 100.0);
            let found = found(case, &[low, high]);
            let [
                Highlight::Shower {
                    index: 1,
                    hourly_rate,
                    ..
                },
            ] = found[..]
            else {
                panic!("{found:?}");
            };
            assert!((hourly_rate - 17.54).abs() <= 0.02, "{hourly_rate}");
        }
    }

    #[test]
    fn moonlight_is_reported() {
        let cases = cases();
        let moonlit = |case: &Case, unix_ms| {
            let shower = culminating(case, unix_ms, 90.0, 100.0);
            found(case, &[shower])
                .into_iter()
                .find_map(|highlight| match highlight {
                    Highlight::Shower { moonlit, .. } => Some(moonlit),
                    Highlight::Meeting { .. } => None,
                })
        };
        let half = &cases[6];
        let moonset_ms = half.expected.moon.set_ms.unwrap();
        assert!(half.expected.moon.illuminated > 0.5);
        assert_eq!(moonlit(half, moonset_ms - HOUR_MS), Some(true));
        assert_eq!(moonlit(half, moonset_ms + HOUR_MS), Some(false));

        let crescent = &cases[17];
        let moonset_ms = crescent.expected.moon.set_ms.unwrap();
        assert!(crescent.expected.moon.illuminated < 0.5);
        assert!(crescent.expected.dark.unwrap().from_ms < moonset_ms - 10 * MINUTE_MS);
        assert_eq!(moonlit(crescent, moonset_ms - 10 * MINUTE_MS), Some(false));
    }

    #[test]
    fn at_most_five_best_first() {
        let case = &cases()[9];
        let middle_ms = dark_middle_ms(case);
        let shower = |hours: i64, rate| culminating(case, middle_ms + hours * HOUR_MS, 90.0, rate);
        let showers = [
            shower(0, 20.0),
            shower(2, 150.0),
            shower(1, 90.0),
            shower(-2, 120.0),
            shower(3, 30.0),
        ];
        let order: Vec<Option<usize>> = found(case, &showers)
            .into_iter()
            .map(|highlight| match highlight {
                Highlight::Meeting { .. } => None,
                Highlight::Shower { index, .. } => Some(index),
            })
            .collect();
        assert_eq!(order, [Some(3), Some(1), Some(2), None, Some(4)]);
    }

    #[test]
    fn no_darkness_no_showers() {
        let cases = cases();
        for case in [&cases[3], &cases[12]] {
            let window = case.expected.window;
            let middle_ms = (window.from_ms + window.until_ms) / 2;
            let shower = culminating(case, middle_ms, 90.0, 100.0);
            assert_eq!(case.expected.dark, None);
            assert_eq!(found(case, &[shower]), []);
        }
    }
}
