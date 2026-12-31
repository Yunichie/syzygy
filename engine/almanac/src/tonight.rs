use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::iter::successors;

use astro::{
    Body, Ephemeris, Observer, Utc, Vantage, extinction_mag, magnitude, naked_eye_limit,
    refraction_rad, sky_brightness,
};

use crate::{
    ALTITUDE, ASTRONOMICAL_RAD, Crossing, STEP_MS, SUN_MOON_RISE_RAD, Sight, WEST, WINDOW_MS,
    altitude_and_west, altitude_west, bisect, events, sight_crossing, sun_crossing,
};

pub(crate) const DAY_MS: i64 = 86_400_000;
const SUN: Sight = Sight::Body(Body::Sun);
const MOON: Sight = Sight::Body(Body::Moon);
const PLANETS: [Body; 7] = [
    Body::Mercury,
    Body::Venus,
    Body::Mars,
    Body::Jupiter,
    Body::Saturn,
    Body::Uranus,
    Body::Neptune,
];
pub(crate) const MIN_ALTITUDE_RAD: f64 = 10.0_f64.to_radians();
pub(crate) const MIN_SPELL_MS: i64 = 600_000;
pub(crate) const OPTICAL_AID_MAG: f64 = 4.0;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanetNight {
    pub body: Body,
    pub seen: Span,
    pub best_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Night {
    pub window: Span,
    pub sun_down: Option<Span>,
    pub dark: Option<Span>,
    pub moon: MoonNight,
    pub planets: Vec<PlanetNight>,
}

pub fn night(ephemeris: &Ephemeris, observer: Observer, shown_ms: i64) -> Option<Night> {
    let (window, _) = window(ephemeris, observer, shown_ms)?;
    let sun_down = sun_below(ephemeris, observer, SUN_MOON_RISE_RAD, window);
    Some(Night {
        window,
        sun_down,
        dark: sun_below(ephemeris, observer, ASTRONOMICAL_RAD, window),
        moon: moon_night(ephemeris, observer, window, sun_down)?,
        planets: planet_nights(ephemeris, observer, sun_down)?,
    })
}

pub fn night_window(ephemeris: &Ephemeris, observer: Observer, shown_ms: i64) -> Option<Span> {
    Some(window(ephemeris, observer, shown_ms)?.0)
}

pub(crate) fn window(
    ephemeris: &Ephemeris,
    observer: Observer,
    shown_ms: i64,
) -> Option<(Span, Span)> {
    let transit = |from_ms, until_ms| solar_noon(ephemeris, observer, from_ms, until_ms);
    let until_ms = transit(shown_ms, shown_ms.saturating_add(WINDOW_MS))?;
    let from_ms = solar_noon_near(ephemeris, observer, until_ms - DAY_MS)?;
    let sunrise_ms = sun_crossing(
        ephemeris,
        observer,
        SUN_MOON_RISE_RAD,
        Crossing::Rising,
        from_ms,
    );
    if let Some(sunrise_ms) = sunrise_ms.filter(|&sunrise_ms| sunrise_ms <= shown_ms) {
        let next = Span {
            from_ms: until_ms,
            until_ms: transit(until_ms, until_ms + WINDOW_MS)?,
        };
        let morning = Span {
            from_ms: sunrise_ms,
            until_ms,
        };
        return Some((next, morning));
    }
    let until_sunrise = Span {
        from_ms,
        until_ms: sunrise_ms.map_or(until_ms, |sunrise_ms| sunrise_ms.min(until_ms)),
    };
    Some((Span { from_ms, until_ms }, until_sunrise))
}

fn solar_noon(
    ephemeris: &Ephemeris,
    observer: Observer,
    from_ms: i64,
    until_ms: i64,
) -> Option<i64> {
    let search = Span { from_ms, until_ms };
    sight_crossing(
        ephemeris,
        SUN,
        observer,
        WEST,
        0.0,
        Crossing::Rising,
        search,
    )
}

pub(crate) fn solar_noon_near(
    ephemeris: &Ephemeris,
    observer: Observer,
    unix_ms: i64,
) -> Option<i64> {
    solar_noon(ephemeris, observer, unix_ms - STEP_MS, unix_ms + STEP_MS)
}

pub(crate) fn sun_below(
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
    let up_ms = sun_down.and_then(|sun_down| {
        let at_sunset = altitude_and_west(ephemeris, MOON, observer, sun_down.from_ms)?;
        if at_sunset[ALTITUDE] >= SUN_MOON_RISE_RAD {
            return Some(sun_down.from_ms);
        }
        sight_crossing(
            ephemeris,
            MOON,
            observer,
            ALTITUDE,
            SUN_MOON_RISE_RAD,
            Crossing::Rising,
            sun_down,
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

pub fn tonights_moon_phase(
    ephemeris: &Ephemeris,
    observer: Observer,
    shown_ms: i64,
) -> Option<MoonPhase> {
    moon_phase(ephemeris, window(ephemeris, observer, shown_ms)?.0)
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

pub(crate) struct NightSky {
    pub(crate) unix_ms: i64,
    pub(crate) vantage: Vantage,
    limit_mag: f64,
}

impl NightSky {
    fn at(ephemeris: &Ephemeris, observer: Observer, unix_ms: i64) -> Option<Self> {
        let vantage = ephemeris.vantage(Utc::from_unix_ms(unix_ms)?, observer);
        let sun = ephemeris.apparent_at(Body::Sun, &vantage).ok()?;
        let [sun_altitude_rad, _] = altitude_west(vantage.horizontal_from_icrs, sun.direction);
        Some(NightSky {
            unix_ms,
            vantage,
            limit_mag: naked_eye_limit(sky_brightness(sun_altitude_rad)),
        })
    }
}

pub(crate) struct Sighting {
    pub(crate) unix_ms: i64,
    pub(crate) direction: [f64; 3],
    pub(crate) distance_au: f64,
    pub(crate) dimmed_mag: f64,
    altitude_rad: f64,
    margin: f64,
}

impl Sighting {
    fn is_visible(&self) -> bool {
        self.margin >= 0.0
    }
}

pub(crate) fn skies(
    ephemeris: &Ephemeris,
    observer: Observer,
    Span { from_ms, until_ms }: Span,
) -> Option<Vec<NightSky>> {
    successors(Some(from_ms), |unix_ms| {
        Some((unix_ms.div_euclid(STEP_MS) + 1) * STEP_MS)
    })
    .take_while(|&unix_ms| unix_ms < until_ms)
    .chain([until_ms])
    .map(|unix_ms| NightSky::at(ephemeris, observer, unix_ms))
    .collect()
}

pub(crate) fn sightings_and_spells(
    ephemeris: &Ephemeris,
    observer: Observer,
    body: Body,
    skies: &[NightSky],
) -> Option<(Vec<Sighting>, Vec<Span>)> {
    let sightings = skies
        .iter()
        .map(|sky| sighting(ephemeris, body, sky))
        .collect::<Option<Vec<_>>>()?;
    let spells = spells(&sightings, |unix_ms| {
        sighting_at(ephemeris, observer, body, unix_ms)
    })?;
    Some((sightings, spells))
}

fn planet_nights(
    ephemeris: &Ephemeris,
    observer: Observer,
    sun_down: Option<Span>,
) -> Option<Vec<PlanetNight>> {
    let Some(sun_down) = sun_down else {
        return Some(Vec::new());
    };
    let skies = skies(ephemeris, observer, sun_down)?;
    let mut planets = Vec::new();
    for body in PLANETS {
        let (sightings, spells) = sightings_and_spells(ephemeris, observer, body, &skies)?;
        let Some(seen) = longest_spell(spells) else {
            continue;
        };
        let edge = |unix_ms| sighting_at(ephemeris, observer, body, unix_ms);
        let edges = [edge(seen.from_ms)?, edge(seen.until_ms)?];
        let highest = sightings
            .iter()
            .filter(|sighting| (seen.from_ms..=seen.until_ms).contains(&sighting.unix_ms))
            .chain(&edges)
            .max_by(|a, b| a.altitude_rad.total_cmp(&b.altitude_rad))?;
        planets.push(PlanetNight {
            body,
            seen,
            best_ms: highest.unix_ms,
        });
    }
    planets.sort_by_key(|planet| match planet.body {
        Body::Uranus | Body::Neptune => i64::MAX,
        _ => planet.seen.from_ms,
    });
    Some(planets)
}

pub(crate) fn sighting_at(
    ephemeris: &Ephemeris,
    observer: Observer,
    body: Body,
    unix_ms: i64,
) -> Option<Sighting> {
    let sky = NightSky::at(ephemeris, observer, unix_ms)?;
    sighting(ephemeris, body, &sky)
}

fn sighting(ephemeris: &Ephemeris, body: Body, sky: &NightSky) -> Option<Sighting> {
    let planet = ephemeris.apparent_at(body, &sky.vantage).ok()?;
    let [true_altitude_rad, _] = altitude_west(sky.vantage.horizontal_from_icrs, planet.direction);
    let altitude_rad = true_altitude_rad + refraction_rad(true_altitude_rad);
    let aid_mag = match body {
        Body::Uranus | Body::Neptune => OPTICAL_AID_MAG,
        _ => 0.0,
    };
    let dimmed_mag = magnitude(body, &planet) + extinction_mag(altitude_rad);
    Some(Sighting {
        unix_ms: sky.unix_ms,
        direction: planet.direction,
        distance_au: planet.distance_au,
        dimmed_mag,
        altitude_rad,
        margin: (altitude_rad - MIN_ALTITUDE_RAD).min(sky.limit_mag + aid_mag - dimmed_mag),
    })
}

fn spells(
    sightings: &[Sighting],
    sighting_at: impl Fn(i64) -> Option<Sighting>,
) -> Option<Vec<Span>> {
    let end_ms = |end: Option<&Sighting>| end.filter(|end| end.is_visible()).map(|end| end.unix_ms);
    let mut edges_ms = Vec::from_iter(end_ms(sightings.first()));
    for [before, after] in sightings.array_windows() {
        if before.is_visible() != after.is_visible() {
            let starts = after.is_visible();
            let sign = if starts { 1.0 } else { -1.0 };
            let signed = |unix_ms| Some(sign * sighting_at(unix_ms)?.margin);
            let [lo_ms, hi_ms] = bisect(&signed, before.unix_ms, after.unix_ms)?;
            edges_ms.push(if starts { hi_ms } else { lo_ms });
        }
    }
    edges_ms.extend(end_ms(sightings.last()));
    let (edges_ms, _) = edges_ms.as_chunks();
    Some(
        edges_ms
            .iter()
            .map(|&[from_ms, until_ms]| Span { from_ms, until_ms })
            .collect(),
    )
}

fn longest_spell(spells: Vec<Span>) -> Option<Span> {
    let length_ms = |spell: &Span| spell.until_ms - spell.from_ms;
    spells
        .into_iter()
        .rev()
        .filter(|spell| length_ms(spell) >= MIN_SPELL_MS)
        .max_by_key(length_ms)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::{case_ephemeris, case_series};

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

    pub(crate) struct Case {
        pub(crate) name: &'static str,
        pub(crate) ephemeris: Ephemeris,
        pub(crate) observer: Observer,
        pub(crate) shown_ms: i64,
        pub(crate) expected: Night,
    }

    impl Case {
        pub(crate) fn night(&self, shown_ms: i64) -> Night {
            night(&self.ephemeris, self.observer, shown_ms).unwrap()
        }
    }

    pub(crate) fn body_named(name: &str) -> Body {
        Body::ALL
            .into_iter()
            .find(|body| format!("{body:?}").to_lowercase() == name)
            .unwrap()
    }

    fn expected_planets(case: &str) -> Vec<PlanetNight> {
        include_str!("../tests/data/tonight-planets.csv")
            .lines()
            .skip(1)
            .map(|line| line.split(',').collect::<Vec<_>>())
            .filter(|cells| cells[0] == case)
            .map(|cells| {
                let time = |index: usize| cells[index].parse::<i64>().unwrap();
                PlanetNight {
                    body: body_named(cells[1]),
                    seen: Span {
                        from_ms: time(2),
                        until_ms: time(3),
                    },
                    best_ms: time(4),
                }
            })
            .collect()
    }

    pub(crate) fn cases() -> Vec<Case> {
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
                        planets: expected_planets(cells[0]),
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

    fn assert_planets_close(
        found: &Night,
        expected: &Night,
        edge_tolerance_ms: i64,
        best_tolerance_ms: i64,
    ) -> [i64; 2] {
        let bodies = |night: &Night| -> Vec<Body> {
            night.planets.iter().map(|planet| planet.body).collect()
        };
        assert_eq!(bodies(found), bodies(expected));
        let mut largest_ms = [0, 0];
        for (found, expected) in found.planets.iter().zip(&expected.planets) {
            let from_error_ms = (found.seen.from_ms - expected.seen.from_ms).abs();
            let until_error_ms = (found.seen.until_ms - expected.seen.until_ms).abs();
            let edge_error_ms = from_error_ms.max(until_error_ms);
            let best_error_ms = (found.best_ms - expected.best_ms).abs();
            assert!(
                edge_error_ms <= edge_tolerance_ms && best_error_ms <= best_tolerance_ms,
                "{found:?}, expected {expected:?}"
            );
            largest_ms = [
                largest_ms[0].max(edge_error_ms),
                largest_ms[1].max(best_error_ms),
            ];
        }
        largest_ms
    }

    fn assert_same_night(found: &Night, expected: &Night) {
        assert_close(found, expected, 1_000);
        assert_planets_close(found, expected, 1_000, 1_000);
    }

    fn planet(night: &Night, body: Body) -> Option<PlanetNight> {
        night
            .planets
            .iter()
            .copied()
            .find(|planet| planet.body == body)
    }

    pub(crate) fn is_visible(case: &Case, body: Body, unix_ms: i64) -> bool {
        sighting_at(&case.ephemeris, case.observer, body, unix_ms)
            .unwrap()
            .is_visible()
    }

    fn altitude_deg(case: &Case, body: Body, unix_ms: i64) -> f64 {
        altitude_and_west(&case.ephemeris, Sight::Body(body), case.observer, unix_ms).unwrap()
            [ALTITUDE]
            .to_degrees()
    }

    #[test]
    fn nights_match_astropy() {
        let cases = cases();
        assert_eq!(cases.len(), 23);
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
        let [late_moonset, late_moonrise, late_sunrise] = &cases[10..13] else {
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
            assert_same_night(&case.night(midnight_ms + hours * HOUR_MS), &tonight);
        }
        let next = case.night(midnight_ms + 9 * HOUR_MS);
        assert!((next.window.from_ms - tonight.window.until_ms).abs() <= 1_000);
        assert!((next.window.until_ms - next.window.from_ms - 24 * HOUR_MS).abs() <= 60_000);
        assert_same_night(&case.night(midnight_ms + 20 * HOUR_MS), &next);

        let sunrise_ms = tonight.sun_down.unwrap().until_ms;
        let noon_ms = tonight.window.until_ms;
        assert_same_night(&case.night(sunrise_ms - 1_000), &tonight);
        for shown_ms in [
            sunrise_ms + 1_000,
            noon_ms - 1_000,
            noon_ms,
            noon_ms + 1_000,
        ] {
            assert_same_night(&case.night(shown_ms), &next);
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
        assert_eq!(found.planets, []);
    }

    #[test]
    fn polar_night_fills_the_window() {
        let case = &cases()[2];
        let found = case.night(case.shown_ms);
        assert_eq!(found.sun_down, Some(found.window));
        let dark = found.dark.unwrap();
        assert!(dark.from_ms > found.window.from_ms && dark.until_ms < found.window.until_ms);
        for shown_ms in [found.window.from_ms + 1_000, found.window.until_ms - 1_000] {
            assert_same_night(&case.night(shown_ms), &found);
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

    #[test]
    fn planets_match_the_reference() {
        let mut planets = 0;
        for case in cases() {
            let found = case.night(case.shown_ms);
            let half_step_ms = STEP_MS / 2 + 30_000;
            let [edge_ms, best_ms] =
                assert_planets_close(&found, &case.expected, 60_000, half_step_ms);
            println!("case {}: edges {edge_ms} ms, best {best_ms} ms", case.name);
            planets += found.planets.len();
        }
        assert_eq!(planets, 107);
    }

    #[test]
    fn uranus_and_neptune_come_last() {
        let cases = cases();
        let from_ms = |night: &Night, body| planet(night, body).unwrap().seen.from_ms;
        let december = cases[0].night(cases[0].shown_ms);
        assert!(from_ms(&december, Body::Neptune) < from_ms(&december, Body::Jupiter));

        let quito_in_june =
            night(&cases[3].ephemeris, cases[4].observer, cases[3].shown_ms).unwrap();
        assert!(from_ms(&quito_in_june, Body::Neptune) < from_ms(&quito_in_june, Body::Uranus));

        for found in [december, quito_in_june] {
            let [bright @ .., uranus, neptune] = found.planets.as_slice() else {
                panic!("{found:?}");
            };
            assert_eq!((uranus.body, neptune.body), (Body::Uranus, Body::Neptune));
            assert!(bright.len() > 1);
            assert!(bright.is_sorted_by_key(|planet| planet.seen.from_ms));
        }
    }

    #[test]
    fn uranus_needs_a_darker_sky_than_jupiter() {
        let case = &cases()[0];
        let found = case.night(case.shown_ms);
        let dusk_ms = planet(&found, Body::Uranus).unwrap().seen.from_ms;
        let dawn_ms = planet(&found, Body::Jupiter).unwrap().seen.until_ms;
        assert!(altitude_deg(case, Body::Uranus, dusk_ms) > 15.0);
        assert!(altitude_deg(case, Body::Jupiter, dawn_ms) > 15.0);
        let sun_at_dusk_deg = altitude_deg(case, Body::Sun, dusk_ms);
        let sun_at_dawn_deg = altitude_deg(case, Body::Sun, dawn_ms);
        assert!(
            sun_at_dusk_deg < sun_at_dawn_deg - 2.0,
            "{sun_at_dusk_deg}, {sun_at_dawn_deg}"
        );
    }

    #[test]
    fn planet_lost_in_twilight_is_left_out() {
        let case = &cases()[4];
        let found = case.night(case.shown_ms);
        let sunrise_ms = found.sun_down.unwrap().until_ms;
        assert!(altitude_deg(case, Body::Mars, sunrise_ms) > 12.0);
        assert_eq!(planet(&found, Body::Mars), None);
        assert!(planet(&found, Body::Venus).is_some());
    }

    #[test]
    fn best_time_is_inside_the_spell() {
        let mut places = [0; 3];
        for case in cases() {
            let Night {
                sun_down, planets, ..
            } = case.night(case.shown_ms);
            for PlanetNight {
                body,
                seen,
                best_ms,
            } in planets
            {
                assert!((seen.from_ms..=seen.until_ms).contains(&best_ms));
                let sun_down = sun_down.unwrap();
                assert!(sun_down.from_ms <= seen.from_ms && seen.until_ms <= sun_down.until_ms);
                let best_deg = altitude_deg(&case, body, best_ms);
                for edge_ms in [seen.from_ms, seen.until_ms] {
                    assert!(altitude_deg(&case, body, edge_ms) <= best_deg);
                }
                let place = if best_ms == seen.from_ms {
                    0
                } else if best_ms == seen.until_ms {
                    1
                } else {
                    2
                };
                places[place] += 1;
            }
        }
        assert!(places.iter().all(|&count| count > 0), "{places:?}");
    }

    #[test]
    fn spells_are_cut_at_the_ends_of_the_night() {
        let case = &cases()[13];
        let found = case.night(case.shown_ms);
        let sun_down = found.sun_down.unwrap();
        assert_eq!(planet(&found, Body::Uranus).unwrap().seen, sun_down);
        for unix_ms in [sun_down.from_ms, sun_down.until_ms] {
            assert!(altitude_deg(case, Body::Jupiter, unix_ms) > 10.0);
        }
        let jupiter = planet(&found, Body::Jupiter).unwrap().seen;
        assert!(jupiter.from_ms > sun_down.from_ms + HOUR_MS);
        assert_eq!(jupiter.until_ms, sun_down.until_ms);
    }

    #[test]
    fn short_spells_are_left_out() {
        let mut case = cases().swap_remove(4);
        case.observer.longitude_east_rad += 1.0_f64.to_radians();
        let found = case.night(case.shown_ms);
        let Span { from_ms, until_ms } = found.sun_down.unwrap();
        let visible_ms: Vec<i64> = (from_ms / 60_000 + 1..=until_ms / 60_000)
            .map(|minute| minute * 60_000)
            .filter(|&unix_ms| is_visible(&case, Body::Mercury, unix_ms))
            .collect();
        assert!((6..=8).contains(&visible_ms.len()), "{visible_ms:?}");
        assert!(visible_ms.iter().any(|unix_ms| unix_ms % STEP_MS == 0));
        assert_eq!(planet(&found, Body::Mercury), None);
    }

    #[test]
    fn the_longest_spell_wins_and_the_earlier_of_two_equals() {
        let spell = |from_ms, until_ms| Span { from_ms, until_ms };
        let ten_minutes = spell(0, 600_000);
        assert_eq!(longest_spell(vec![]), None);
        assert_eq!(longest_spell(vec![spell(0, 599_999)]), None);
        assert_eq!(longest_spell(vec![ten_minutes]), Some(ten_minutes));
        let equal = spell(1_000_000, 1_600_000);
        assert_eq!(longest_spell(vec![ten_minutes, equal]), Some(ten_minutes));
        let longer = spell(1_000_000, 1_600_001);
        assert_eq!(longest_spell(vec![ten_minutes, longer]), Some(longer));
        let shorter = spell(2_000_000, 2_600_000);
        assert_eq!(longest_spell(vec![longer, shorter]), Some(longer));
    }

    #[test]
    fn a_planet_without_data_leaves_no_night() {
        let case = &cases()[0];
        let (ratio, mut series) = case_series(case.name);
        let neptune = series
            .iter_mut()
            .find(|entry| entry.naif_id == Body::Neptune.naif_id())
            .unwrap();
        neptune.start_jd += 1_000.0;
        let ephemeris = Ephemeris::new(ratio, series).unwrap();
        assert_eq!(night(&ephemeris, case.observer, case.shown_ms), None);
    }

    #[test]
    fn planets_are_visible_from_the_first_moment_to_the_last() {
        for case in cases() {
            for planet in case.night(case.shown_ms).planets {
                for unix_ms in [planet.seen.from_ms, planet.seen.until_ms, planet.best_ms] {
                    assert!(
                        is_visible(&case, planet.body, unix_ms),
                        "case {} {planet:?} at {unix_ms}",
                        case.name
                    );
                }
            }
        }
    }

    #[test]
    fn best_time_does_not_depend_on_the_shown_time() {
        let case = &cases()[0];
        for latitude_deg in [17.04_f64, 20.60] {
            let observer = Observer {
                latitude_rad: latitude_deg.to_radians(),
                ..case.observer
            };
            let night_at = |shown_ms| night(&case.ephemeris, observer, shown_ms).unwrap();
            assert_same_night(
                &night_at(case.shown_ms - 3 * 60_000),
                &night_at(case.shown_ms),
            );
        }
    }
}
