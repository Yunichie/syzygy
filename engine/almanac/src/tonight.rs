use std::f64::consts::{FRAC_PI_2, PI, TAU};

use astro::{Body, Ephemeris, Observer, Utc};

use crate::{
    ALTITUDE, ASTRONOMICAL_RAD, Crossing, STEP_MS, SUN_MOON_RISE_RAD, Sight, WEST, WINDOW_MS,
    altitude_and_west, events, next_crossing, sun_crossing,
};

const DAY_MS: i64 = 86_400_000;
const SUN: Sight = Sight::Body(Body::Sun);
const MOON: Sight = Sight::Body(Body::Moon);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from_ms: i64,
    pub until_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoonPhase {
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonNight {
    pub phase: MoonPhase,
    pub illuminated: f64,
    pub rise_ms: Option<i64>,
    pub set_ms: Option<i64>,
    pub up_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Night {
    pub window: Span,
    pub sun_down: Option<Span>,
    pub dark: Option<Span>,
    pub moon: MoonNight,
}

pub fn night(ephemeris: &Ephemeris, observer: Observer, shown_ms: i64) -> Option<Night> {
    let window = window(ephemeris, observer, shown_ms)?;
    let sun_down = sun_below(ephemeris, observer, SUN_MOON_RISE_RAD, window);
    Some(Night {
        window,
        sun_down,
        dark: sun_below(ephemeris, observer, ASTRONOMICAL_RAD, window),
        moon: moon_night(ephemeris, observer, window, sun_down)?,
    })
}

fn window(ephemeris: &Ephemeris, observer: Observer, shown_ms: i64) -> Option<Span> {
    let transit = |from_ms, until_ms| {
        let west = |unix_ms| Some(altitude_and_west(ephemeris, SUN, observer, unix_ms)?[WEST]);
        next_crossing(west, 0.0, Crossing::Rising, from_ms, until_ms)
    };
    let until_ms = transit(shown_ms, shown_ms.saturating_add(WINDOW_MS))?;
    let day_before_ms = until_ms - DAY_MS;
    let from_ms = transit(day_before_ms - STEP_MS, day_before_ms + STEP_MS)?;
    let sunrise_ms = sun_crossing(
        ephemeris,
        observer,
        SUN_MOON_RISE_RAD,
        Crossing::Rising,
        from_ms,
    );
    if sunrise_ms.is_some_and(|sunrise_ms| sunrise_ms <= shown_ms) {
        return Some(Span {
            from_ms: until_ms,
            until_ms: transit(until_ms, until_ms + WINDOW_MS)?,
        });
    }
    Some(Span { from_ms, until_ms })
}

fn sun_below(
    ephemeris: &Ephemeris,
    observer: Observer,
    level_rad: f64,
    window: Span,
) -> Option<Span> {
    let crossing = |crossing| {
        sun_crossing(ephemeris, observer, level_rad, crossing, window.from_ms)
            .filter(|&unix_ms| unix_ms < window.until_ms)
    };
    let from_ms =
        if altitude_and_west(ephemeris, SUN, observer, window.from_ms)?[ALTITUDE] < level_rad {
            window.from_ms
        } else {
            crossing(Crossing::Setting)?
        };
    Some(Span {
        from_ms,
        until_ms: crossing(Crossing::Rising).unwrap_or(window.until_ms),
    })
}

fn moon_night(
    ephemeris: &Ephemeris,
    observer: Observer,
    window: Span,
    sun_down: Option<Span>,
) -> Option<MoonNight> {
    let middle_ms = window.from_ms + (window.until_ms - window.from_ms) / 2;
    let moon = ephemeris
        .apparent(Body::Moon, Utc::from_unix_ms(middle_ms)?, observer)
        .ok()?;
    let found = events(ephemeris, MOON, observer, window.from_ms);
    let inside = |unix_ms: &i64| *unix_ms <= window.until_ms;
    let altitude_rad =
        |unix_ms| Some(altitude_and_west(ephemeris, MOON, observer, unix_ms)?[ALTITUDE]);
    let up_ms = sun_down.and_then(|Span { from_ms, until_ms }| {
        if altitude_rad(from_ms)? >= SUN_MOON_RISE_RAD {
            return Some(from_ms);
        }
        next_crossing(
            altitude_rad,
            SUN_MOON_RISE_RAD,
            Crossing::Rising,
            from_ms,
            until_ms,
        )
    });
    Some(MoonNight {
        phase: moon_phase(ephemeris, window)?,
        illuminated: (1.0 + moon.phase_angle_rad().cos()) / 2.0,
        rise_ms: found.rise_ms.filter(inside),
        set_ms: found.set_ms.filter(inside),
        up_ms,
    })
}

fn moon_phase(ephemeris: &Ephemeris, window: Span) -> Option<MoonPhase> {
    let elongation_rad = |unix_ms| {
        let utc = Utc::from_unix_ms(unix_ms)?;
        let longitude_rad = |body| ephemeris.geocentric_longitude_rad(body, utc).ok();
        Some((longitude_rad(Body::Moon)? - longitude_rad(Body::Sun)?).rem_euclid(TAU))
    };
    let until_rad = elongation_rad(window.until_ms)?;
    let gained_rad = (until_rad - elongation_rad(window.from_ms)?).rem_euclid(TAU);
    let (principal, after) = if until_rad < FRAC_PI_2 {
        (MoonPhase::New, MoonPhase::WaxingCrescent)
    } else if until_rad < PI {
        (MoonPhase::FirstQuarter, MoonPhase::WaxingGibbous)
    } else if until_rad < PI + FRAC_PI_2 {
        (MoonPhase::Full, MoonPhase::WaningGibbous)
    } else {
        (MoonPhase::LastQuarter, MoonPhase::WaningCrescent)
    };
    let since_principal_rad = until_rad.rem_euclid(FRAC_PI_2);
    Some(if since_principal_rad < gained_rad {
        principal
    } else {
        after
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::case_ephemeris;

    const HOUR_MS: i64 = 3_600_000;
    const PHASES: [(&str, MoonPhase); 8] = [
        ("new", MoonPhase::New),
        ("waxing_crescent", MoonPhase::WaxingCrescent),
        ("first_quarter", MoonPhase::FirstQuarter),
        ("waxing_gibbous", MoonPhase::WaxingGibbous),
        ("full", MoonPhase::Full),
        ("waning_gibbous", MoonPhase::WaningGibbous),
        ("last_quarter", MoonPhase::LastQuarter),
        ("waning_crescent", MoonPhase::WaningCrescent),
    ];

    struct Case {
        name: &'static str,
        ephemeris: Ephemeris,
        observer: Observer,
        shown_ms: i64,
        expected: Night,
    }

    impl Case {
        fn night(&self, shown_ms: i64) -> Night {
            night(&self.ephemeris, self.observer, shown_ms).unwrap()
        }
    }

    fn cases() -> Vec<Case> {
        include_str!("../tests/data/tonight.csv")
            .lines()
            .skip(1)
            .map(|line| {
                let cells: Vec<&str> = line.split(',').collect();
                let time = |index: usize| {
                    (!cells[index].is_empty()).then(|| cells[index].parse::<i64>().unwrap())
                };
                let span = |index: usize| {
                    Some(Span {
                        from_ms: time(index)?,
                        until_ms: time(index + 1)?,
                    })
                };
                let angle_rad = |index: usize| cells[index].parse::<f64>().unwrap().to_radians();
                Case {
                    name: cells[0],
                    ephemeris: case_ephemeris(cells[15]),
                    observer: Observer {
                        latitude_rad: angle_rad(1),
                        longitude_east_rad: angle_rad(2),
                    },
                    shown_ms: time(3).unwrap(),
                    expected: Night {
                        window: span(4).unwrap(),
                        sun_down: span(6),
                        dark: span(8),
                        moon: MoonNight {
                            rise_ms: time(10),
                            set_ms: time(11),
                            up_ms: time(12),
                            phase: PHASES
                                .iter()
                                .find(|(name, _)| *name == cells[13])
                                .unwrap()
                                .1,
                            illuminated: cells[14].parse().unwrap(),
                        },
                    },
                }
            })
            .collect()
    }

    fn assert_close(found: &Night, expected: &Night, tolerance_ms: i64) -> i64 {
        let times = |night: &Night| {
            let span = |span: Option<Span>| [span.map(|s| s.from_ms), span.map(|s| s.until_ms)];
            let moon = night.moon;
            [
                span(Some(night.window)),
                span(night.sun_down),
                span(night.dark),
                [moon.rise_ms, moon.set_ms],
                [moon.up_ms, None],
            ]
            .concat()
        };
        let mut largest_ms = 0;
        for pair in times(found).into_iter().zip(times(expected)) {
            match pair {
                (Some(a), Some(b)) => largest_ms = largest_ms.max((a - b).abs()),
                (a, b) => assert_eq!(a, b, "{found:?}, expected {expected:?}"),
            }
        }
        assert!(
            largest_ms <= tolerance_ms,
            "{found:?}, expected {expected:?}"
        );
        assert_eq!(found.moon.phase, expected.moon.phase);
        let illuminated_error = (found.moon.illuminated - expected.moon.illuminated).abs();
        assert!(illuminated_error <= 1e-4, "{illuminated_error}");
        largest_ms
    }

    #[test]
    fn nights_match_astropy() {
        let cases = cases();
        assert_eq!(cases.len(), 13);
        for (name, phase) in PHASES {
            let covered = |case: &Case| case.expected.moon.phase == phase;
            assert!(cases.iter().any(covered), "no {name} night");
        }
        for case in &cases {
            let largest_ms = assert_close(&case.night(case.shown_ms), &case.expected, 10_000);
            println!("case {}: {largest_ms} ms", case.name);
        }
    }

    #[test]
    fn events_past_the_window_are_left_out() {
        let cases = cases();
        let past_the_end = |case: &Case, found_ms: Option<i64>| {
            let past_ms = found_ms.unwrap() - case.expected.window.until_ms;
            assert!(past_ms > 60_000, "case {}: {past_ms} ms", case.name);
        };
        let moon_events = |case: &Case| {
            let from_ms = case.expected.window.from_ms;
            events(&case.ephemeris, MOON, case.observer, from_ms)
        };
        let [late_moonset, late_moonrise, late_sunrise] = &cases[10..] else {
            panic!("expected three cases");
        };
        past_the_end(late_moonset, moon_events(late_moonset).set_ms);
        let found = late_moonset.night(late_moonset.shown_ms);
        assert_eq!(found.moon.set_ms, None);

        past_the_end(late_moonrise, moon_events(late_moonrise).rise_ms);
        let found = late_moonrise.night(late_moonrise.shown_ms);
        assert_eq!(found.moon.rise_ms, None);

        let sunrise_ms = sun_crossing(
            &late_sunrise.ephemeris,
            late_sunrise.observer,
            SUN_MOON_RISE_RAD,
            Crossing::Rising,
            late_sunrise.expected.window.from_ms,
        );
        past_the_end(late_sunrise, sunrise_ms);
        let found = late_sunrise.night(late_sunrise.shown_ms);
        assert_eq!(found.sun_down, Some(found.window));
    }

    #[test]
    fn one_night_from_noon_to_noon() {
        let case = &cases()[0];
        let midnight_ms = case.shown_ms;
        let tonight = case.night(midnight_ms - 4 * HOUR_MS);
        for hours in [2, 5] {
            assert_close(&case.night(midnight_ms + hours * HOUR_MS), &tonight, 1_000);
        }
        let next = case.night(midnight_ms + 9 * HOUR_MS);
        assert!((next.window.from_ms - tonight.window.until_ms).abs() <= 1_000);
        assert!((next.window.until_ms - next.window.from_ms - 24 * HOUR_MS).abs() <= 60_000);
        assert_close(&case.night(midnight_ms + 20 * HOUR_MS), &next, 1_000);

        let sunrise_ms = tonight.sun_down.unwrap().until_ms;
        let noon_ms = tonight.window.until_ms;
        assert_close(&case.night(sunrise_ms - 1_000), &tonight, 1_000);
        for shown_ms in [
            sunrise_ms + 1_000,
            noon_ms - 1_000,
            noon_ms,
            noon_ms + 1_000,
        ] {
            assert_close(&case.night(shown_ms), &next, 1_000);
        }
    }

    #[test]
    fn moon_up_time_is_never_in_daylight() {
        for case in cases() {
            let Night { sun_down, moon, .. } = case.night(case.shown_ms);
            let sunset_ms = sun_down.map(|span| span.from_ms);
            match case.name {
                "0" => {
                    assert!(moon.rise_ms.unwrap() < sunset_ms.unwrap());
                    assert_eq!(moon.up_ms, sunset_ms);
                }
                "5" => {
                    assert!(moon.set_ms.unwrap() < sunset_ms.unwrap());
                    assert!(moon.rise_ms.unwrap() > sun_down.unwrap().until_ms);
                    assert_eq!(moon.up_ms, None);
                }
                _ => {}
            }
            let Some(up_ms) = moon.up_ms else { continue };
            for (body, is_up) in [(Body::Sun, false), (Body::Moon, true)] {
                let sight = Sight::Body(body);
                let altitude_rad = altitude_and_west(&case.ephemeris, sight, case.observer, up_ms)
                    .unwrap()[ALTITUDE];
                assert_eq!(
                    altitude_rad >= SUN_MOON_RISE_RAD,
                    is_up,
                    "case {}",
                    case.name
                );
            }
        }
    }

    #[test]
    fn midnight_sun_has_no_night() {
        let case = &cases()[3];
        let found = case.night(case.shown_ms);
        assert_eq!((found.sun_down, found.dark), (None, None));
        assert_eq!(found.moon.up_ms, None);
        assert!(found.moon.rise_ms.is_some());
    }

    #[test]
    fn polar_night_fills_the_window() {
        let case = &cases()[2];
        let found = case.night(case.shown_ms);
        assert_eq!(found.sun_down, Some(found.window));
        let dark = found.dark.unwrap();
        assert!(dark.from_ms > found.window.from_ms && dark.until_ms < found.window.until_ms);
        for shown_ms in [found.window.from_ms + 1_000, found.window.until_ms - 1_000] {
            assert_close(&case.night(shown_ms), &found, 1_000);
        }
    }

    #[test]
    fn nights_past_the_supported_years_are_none() {
        let case = &cases()[0];
        let covered = |shown_ms| night(&case.ephemeris, case.observer, shown_ms).is_some();
        let day_ms = 24 * HOUR_MS;
        let evening_ms = case.shown_ms - 4 * HOUR_MS;
        let morning_ms = case.shown_ms + 9 * HOUR_MS;
        assert!(covered(evening_ms + 4 * day_ms));
        assert!(!covered(morning_ms + 4 * day_ms));
        assert!(!covered(evening_ms + 5 * day_ms));
        assert!(covered(evening_ms - 2 * day_ms));
        assert!(!covered(evening_ms - 3 * day_ms));
        assert!(!covered(morning_ms - 3 * day_ms));
        for shown_ms in [i64::MIN, i64::MAX] {
            assert!(!covered(shown_ms));
        }
    }
}
