#![forbid(unsafe_code)]

mod highlights;
mod passes;
mod tonight;

use astro::{
    Body, Ephemeris, Observer, Orbit, StarVectors, Utc, Vantage, julian_years_since,
    moved_direction, rotate,
};

pub use highlights::{Candidate, Highlight, Shower, highlights};
pub use passes::{Pass, PassSearch};
pub use tonight::{
    MoonNight, MoonPhase, Night, PlanetNight, Span, night, night_window, tonights_moon_phase,
};

pub const WINDOW_MS: i64 = 95_040_000;
const STEP_MS: i64 = 600_000;
const PRECISION_MS: i64 = 500;
const HALF_DAY_MS: i64 = 43_200_000;
pub const CURVE_POINTS: usize = 61;
pub const SUN_MOON_RISE_RAD: f64 = (-50.0_f64 / 60.0).to_radians();
pub const RISE_RAD: f64 = (-34.0_f64 / 60.0).to_radians();
pub const ASTRONOMICAL_RAD: f64 = (-18.0_f64).to_radians();

const ALTITUDE: usize = 0;
const WEST: usize = 1;
const EARTH_TURN_RAD_PER_MS: f64 = 7.292_115_9e-8;
const BODY_SPEED_SHARE: f64 = 0.07;
const ORBIT_SPEED_SHARE: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crossing {
    Rising,
    Setting,
}

impl Crossing {
    fn sign(self) -> f64 {
        match self {
            Crossing::Rising => 1.0,
            Crossing::Setting => -1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sight {
    Body(Body),
    Star { star: StarVectors, epoch_jd: f64 },
    Orbit(Orbit),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub rise_ms: Option<i64>,
    pub transit_ms: Option<i64>,
    pub set_ms: Option<i64>,
}

pub fn events(ephemeris: &Ephemeris, sight: Sight, observer: Observer, from_ms: i64) -> Events {
    let window = Span {
        from_ms,
        until_ms: from_ms.saturating_add(WINDOW_MS),
    };
    let first = |axis, level, crossing| {
        sight_crossing(ephemeris, sight, observer, axis, level, crossing, window)
    };
    let rise_rad = rise_level_rad(sight);
    Events {
        rise_ms: first(ALTITUDE, rise_rad, Crossing::Rising),
        transit_ms: first(WEST, 0.0, Crossing::Rising),
        set_ms: first(ALTITUDE, rise_rad, Crossing::Setting),
    }
}

pub fn highest(
    ephemeris: &Ephemeris,
    sight: Sight,
    observer: Observer,
    from_ms: i64,
) -> Option<i64> {
    let transit_ms = events(ephemeris, sight, observer, from_ms).transit_ms?;
    let altitude_rad = altitude_and_west(ephemeris, sight, observer, transit_ms)?[ALTITUDE];
    (altitude_rad > rise_level_rad(sight)).then_some(transit_ms)
}

pub fn pass(ephemeris: &Ephemeris, sight: Sight, observer: Observer, shown_ms: i64) -> Events {
    let from = |from_ms| events(ephemeris, sight, observer, from_ms);
    let next = from(shown_ms);
    let is_up = altitude_and_west(ephemeris, sight, observer, shown_ms)
        .is_some_and(|seen| seen[ALTITUDE] >= rise_level_rad(sight));
    if !is_up {
        return match next.rise_ms {
            Some(rise_ms) if next.set_ms.is_some_and(|set_ms| set_ms > rise_ms) => next,
            Some(rise_ms) => Events {
                rise_ms: Some(rise_ms),
                ..from(rise_ms)
            },
            None => Events::default(),
        };
    }
    let mut pass = next;
    pass.rise_ms = None;
    let mut found = from(shown_ms.saturating_sub(WINDOW_MS));
    while let Some(rise_ms) = found.rise_ms.filter(|&rise_ms| rise_ms <= shown_ms) {
        found = from(rise_ms);
        pass.rise_ms = Some(rise_ms);
        pass.transit_ms = found.transit_ms;
    }
    pass.transit_ms = pass
        .transit_ms
        .filter(|&transit_ms| pass.set_ms.is_none_or(|set_ms| transit_ms < set_ms));
    pass
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub span: Span,
    pub fits: Span,
    pub altitudes_rad: [f64; CURVE_POINTS],
}

pub fn curve(
    ephemeris: &Ephemeris,
    sight: Sight,
    observer: Observer,
    shown_ms: i64,
) -> Option<Curve> {
    let (noons, day_and_night) = tonight::window(ephemeris, observer, shown_ms)?;
    let night = (sight != Sight::Body(Body::Sun))
        .then(|| tonight::sun_below(ephemeris, observer, SUN_MOON_RISE_RAD, noons))
        .flatten();
    let (span, fits) = night.map_or_else(
        || {
            let is_morning = shown_ms - noons.from_ms > HALF_DAY_MS;
            let noon_ms = if is_morning {
                noons.until_ms
            } else {
                noons.from_ms
            };
            let day = Span {
                from_ms: noon_ms - HALF_DAY_MS,
                until_ms: noon_ms + HALF_DAY_MS,
            };
            (day, day)
        },
        |night| (night, day_and_night),
    );
    let mut altitudes_rad = [0.0; CURVE_POINTS];
    for (index, altitude_rad) in (0..).zip(&mut altitudes_rad) {
        let last = CURVE_POINTS as i64 - 1;
        let unix_ms = span.from_ms + (span.until_ms - span.from_ms) * index / last;
        *altitude_rad = altitude_and_west(ephemeris, sight, observer, unix_ms)?[ALTITUDE];
    }
    Some(Curve {
        span,
        fits,
        altitudes_rad,
    })
}

pub fn sun_crossing(
    ephemeris: &Ephemeris,
    observer: Observer,
    level_rad: f64,
    crossing: Crossing,
    from_ms: i64,
) -> Option<i64> {
    let window = Span {
        from_ms,
        until_ms: from_ms.saturating_add(WINDOW_MS),
    };
    let sun = Sight::Body(Body::Sun);
    sight_crossing(
        ephemeris, sun, observer, ALTITUDE, level_rad, crossing, window,
    )
}

fn sight_crossing(
    ephemeris: &Ephemeris,
    sight: Sight,
    observer: Observer,
    axis: usize,
    level: f64,
    crossing: Crossing,
    Span { from_ms, until_ms }: Span,
) -> Option<i64> {
    let turn_share = if axis == ALTITUDE {
        observer.latitude_rad.cos()
    } else {
        1.0
    };
    let own_share = match sight {
        Sight::Body(_) | Sight::Star { .. } => BODY_SPEED_SHARE,
        Sight::Orbit(_) => ORBIT_SPEED_SHARE,
    };
    next_crossing(
        |unix_ms| Some(altitude_and_west(ephemeris, sight, observer, unix_ms)?[axis]),
        EARTH_TURN_RAD_PER_MS * (turn_share + own_share),
        level,
        crossing,
        from_ms,
        until_ms,
    )
}

pub fn rise_level_rad(sight: Sight) -> f64 {
    match sight {
        Sight::Body(Body::Sun | Body::Moon) => SUN_MOON_RISE_RAD,
        Sight::Body(_) | Sight::Star { .. } | Sight::Orbit(_) => RISE_RAD,
    }
}

fn altitude_and_west(
    ephemeris: &Ephemeris,
    sight: Sight,
    observer: Observer,
    unix_ms: i64,
) -> Option<[f64; 2]> {
    let vantage = ephemeris.vantage(Utc::from_unix_ms(unix_ms)?, observer);
    let direction = direction(ephemeris, sight, &vantage)?;
    Some(altitude_west(vantage.horizontal_from_icrs, direction))
}

fn direction(ephemeris: &Ephemeris, sight: Sight, vantage: &Vantage) -> Option<[f64; 3]> {
    Some(match sight {
        Sight::Body(body) => ephemeris.apparent_at(body, vantage).ok()?.direction,
        Sight::Orbit(orbit) => ephemeris.apparent_orbit_at(&orbit, vantage).ok()?.direction,
        Sight::Star { star, epoch_jd } => moved_direction(
            &star,
            julian_years_since(epoch_jd, vantage.utc),
            vantage.earth_beta().ok()?,
        ),
    })
}

fn altitude_west(horizontal_from_icrs: [[f64; 3]; 3], direction: [f64; 3]) -> [f64; 2] {
    let [_, west, up] = rotate(horizontal_from_icrs, direction);
    [up.asin(), west]
}

fn next_crossing(
    value: impl Fn(i64) -> Option<f64>,
    fastest_per_ms: f64,
    level: f64,
    crossing: Crossing,
    from_ms: i64,
    until_ms: i64,
) -> Option<i64> {
    let sign = crossing.sign();
    let signed = |t: i64| value(t).map(|v| sign * (v - level));
    let mut t0 = from_ms;
    let mut d0 = signed(t0);
    while t0 < until_ms {
        let clear_steps = d0.map_or(0, |d0| clear_steps(d0, fastest_per_ms));
        let t1 = t0
            .saturating_add(STEP_MS.saturating_mul(clear_steps.max(1)))
            .min(until_ms);
        let d1 = signed(t1);
        if let (Some(a), Some(b)) = (d0, d1)
            && a < 0.0
            && b >= 0.0
            && let Some([_, t]) = bisect(&signed, t0, t1)
        {
            return Some(t);
        }
        t0 = t1;
        d0 = d1;
    }
    None
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "too many steps saturate and stop at the end of the search"
)]
fn clear_steps(distance: f64, fastest_per_ms: f64) -> i64 {
    (distance.abs() / fastest_per_ms / STEP_MS as f64) as i64
}

fn bisect(signed: &impl Fn(i64) -> Option<f64>, mut lo: i64, mut hi: i64) -> Option<[i64; 2]> {
    while hi - lo > PRECISION_MS {
        let mid = lo + (hi - lo) / 2;
        if signed(mid)? >= 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some([lo, hi])
}

#[cfg(test)]
mod tests {
    use super::*;
    use astro::{CatalogueStar, ChebyshevSeries};
    use std::sync::Arc;

    const DAY: i64 = 86_400_000;

    fn next_crossing(
        value: impl Fn(i64) -> Option<f64>,
        level: f64,
        crossing: Crossing,
        from_ms: i64,
        until_ms: i64,
    ) -> Option<i64> {
        super::next_crossing(value, f64::INFINITY, level, crossing, from_ms, until_ms)
    }

    fn wave(t: i64) -> Option<f64> {
        Some((std::f64::consts::TAU * t as f64 / DAY as f64).sin())
    }

    fn near(found: Option<i64>, want: i64, tol: i64) -> bool {
        found.is_some_and(|t| (t - want).abs() <= tol)
    }

    #[test]
    fn finds_rising_and_setting_zeros() {
        let from = DAY / 4;
        let rising = next_crossing(wave, 0.0, Crossing::Rising, from, from + WINDOW_MS);
        let setting = next_crossing(wave, 0.0, Crossing::Setting, from, from + WINDOW_MS);
        assert!(near(rising, DAY, 1_000), "{rising:?}");
        assert!(near(setting, DAY / 2, 1_000), "{setting:?}");
    }

    #[test]
    fn stepping_over_clear_hours_finds_the_same_crossings() {
        let fastest_per_ms = std::f64::consts::TAU / DAY as f64;
        for step in 0..500_i64 {
            let from = step * 7_654_321;
            let level = (step as f64).sin();
            for crossing in [Crossing::Rising, Crossing::Setting] {
                let until = from + WINDOW_MS;
                assert_eq!(
                    super::next_crossing(wave, fastest_per_ms, level, crossing, from, until),
                    next_crossing(wave, level, crossing, from, until),
                    "{level} {from}"
                );
            }
        }
    }

    #[test]
    fn finds_a_level() {
        let first = next_crossing(wave, 0.5, Crossing::Rising, 0, WINDOW_MS);
        assert!(near(first, DAY / 12, 1_000), "{first:?}");
        let from = DAY / 6;
        let next = next_crossing(wave, 0.5, Crossing::Rising, from, from + WINDOW_MS);
        assert!(near(next, DAY + DAY / 12, 1_000), "{next:?}");
    }

    #[test]
    fn no_crossing_in_the_window() {
        let flat = |_| Some(-1.0);
        assert_eq!(
            next_crossing(flat, 0.0, Crossing::Rising, 0, WINDOW_MS),
            None
        );
        assert_eq!(
            next_crossing(flat, 0.0, Crossing::Setting, 0, WINDOW_MS),
            None
        );
    }

    #[test]
    fn search_stops_where_values_stop() {
        let clipped = |t: i64| if t >= DAY / 3 { None } else { wave(t) };
        assert_eq!(
            next_crossing(clipped, 0.0, Crossing::Setting, 0, WINDOW_MS),
            None
        );
    }

    #[test]
    fn precision_is_half_a_second() {
        let exact = 12_345_678;
        let steep = |t: i64| Some((t - exact) as f64);
        let found = next_crossing(steep, 0.0, Crossing::Rising, 0, WINDOW_MS);
        assert!(near(found, exact, 500), "{found:?}");
    }

    #[test]
    fn empty_and_extreme_ranges() {
        assert_eq!(next_crossing(wave, 0.0, Crossing::Rising, 10, 10), None);
        assert_eq!(next_crossing(wave, 0.0, Crossing::Rising, 10, 0), None);
        let ramp = |t: i64| Some(if t < i64::MAX - 5 { -1.0 } else { 1.0 });
        let found = next_crossing(ramp, 0.0, Crossing::Rising, i64::MAX - 1_000_000, i64::MAX);
        assert!(near(found, i64::MAX - 5, 1_000), "{found:?}");
        let low = next_crossing(wave, 2.0, Crossing::Rising, i64::MIN, i64::MIN + 3_000_000);
        assert_eq!(low, None);
    }

    #[test]
    fn a_gap_inside_a_bracket_is_skipped() {
        let hour = 3_600_000.0;
        let gappy = |t: i64| {
            (t != 300_000)
                .then(|| (std::f64::consts::TAU * (t - 100_000) as f64 / (2.0 * hour)).sin())
        };
        let found = next_crossing(gappy, 0.0, Crossing::Rising, 0, WINDOW_MS);
        assert!(near(found, 7_300_000, 500), "{found:?}");
    }

    #[test]
    fn searching_again_from_a_result_moves_on() {
        for crossing in [Crossing::Rising, Crossing::Setting] {
            let first = next_crossing(wave, 0.0, crossing, 1, WINDOW_MS).unwrap_or(0);
            let want = if crossing == Crossing::Rising {
                DAY
            } else {
                DAY / 2
            };
            assert!(near(Some(first), want, 500), "{crossing:?} {first}");
            let again = next_crossing(wave, 0.0, crossing, first, first + WINDOW_MS);
            assert!(near(again, want + DAY, 1_000), "{crossing:?} {again:?}");
        }
    }

    pub(crate) fn case_ephemeris(case: &str) -> Ephemeris {
        let (ratio, series) = case_series(case);
        Ephemeris::new(ratio, series).unwrap()
    }

    pub(crate) fn case_series(case: &str) -> (f64, Vec<ChebyshevSeries>) {
        let mut ratio = 0.0;
        let mut series = Vec::new();
        for line in [
            include_str!("../tests/data/events-series.csv"),
            include_str!("../tests/data/tonight-series.csv"),
            include_str!("../tests/data/satellite-passes-series.csv"),
        ]
        .into_iter()
        .flat_map(|file| file.lines().skip(1))
        {
            let cells: Vec<&str> = line.split(',').collect();
            if cells[0] != case {
                continue;
            }
            ratio = cells[1].parse().unwrap();
            series.push(ChebyshevSeries {
                naif_id: cells[2].parse().unwrap(),
                start_jd: cells[3].parse().unwrap(),
                interval_days: cells[4].parse().unwrap(),
                degree: cells[5].parse().unwrap(),
                coefficients: Arc::new(
                    cells[6]
                        .split(' ')
                        .map(|value| value.parse().unwrap())
                        .collect::<Vec<f64>>(),
                ),
            });
        }
        (ratio, series)
    }

    fn southern_star() -> Sight {
        let star = CatalogueStar {
            ra_rad: 90.0_f64.to_radians(),
            dec_rad: (-80.0_f64).to_radians(),
            pm_ra_cosdec_rad_per_year: 0.0,
            pm_dec_rad_per_year: 0.0,
        };
        Sight::Star {
            star: star.vectors(),
            epoch_jd: 2_457_389.0,
        }
    }

    fn sirius() -> Sight {
        let line = include_str!("../../astro/tests/data/stars.csv")
            .lines()
            .find(|line| line.split(',').nth(1) == Some("Sirius"))
            .unwrap();
        let cells: Vec<&str> = line.split(',').collect();
        let [
            ra_deg,
            dec_deg,
            pm_ra_cosdec_mas_per_year,
            pm_dec_mas_per_year,
        ]: [f64; 4] = std::array::from_fn(|index| cells[index + 2].parse().unwrap());
        let star = CatalogueStar {
            ra_rad: ra_deg.to_radians(),
            dec_rad: dec_deg.to_radians(),
            pm_ra_cosdec_rad_per_year: (pm_ra_cosdec_mas_per_year / 3_600_000.0).to_radians(),
            pm_dec_rad_per_year: (pm_dec_mas_per_year / 3_600_000.0).to_radians(),
        };
        Sight::Star {
            star: star.vectors(),
            epoch_jd: 2_457_389.0,
        }
    }

    #[test]
    fn a_pass_holds_the_shown_moment_or_comes_next() {
        let ephemeris = case_ephemeris("0");
        let hour = 3_600_000;
        for sight in [
            sirius(),
            Sight::Body(Body::Moon),
            Sight::Body(Body::Jupiter),
        ] {
            for step in 0..60 {
                let shown_ms = CASE_MS + step * hour;
                let Events {
                    rise_ms: Some(rise_ms),
                    transit_ms: Some(transit_ms),
                    set_ms: Some(set_ms),
                } = pass(&ephemeris, sight, GREENWICH, shown_ms)
                else {
                    panic!("{sight:?} has no pass at {shown_ms}");
                };
                let is_up = altitude_and_west(&ephemeris, sight, GREENWICH, shown_ms).unwrap()
                    [ALTITUDE]
                    >= rise_level_rad(sight);
                assert_eq!(rise_ms <= shown_ms, is_up, "{sight:?} {step}");
                assert!(
                    rise_ms < transit_ms && transit_ms < set_ms,
                    "{sight:?} {step}"
                );
                assert!(
                    shown_ms < set_ms && set_ms - rise_ms < 20 * hour,
                    "{sight:?} {step}"
                );
            }
        }
    }

    #[test]
    fn a_circumpolar_star_has_no_rise_or_set() {
        let ephemeris = case_ephemeris("0");
        let south = Observer {
            latitude_rad: -1.2,
            ..GREENWICH
        };
        let up = pass(&ephemeris, southern_star(), south, CASE_MS);
        assert!(up.rise_ms.is_none() && up.set_ms.is_none() && up.transit_ms.is_some());
        let never = pass(&ephemeris, southern_star(), GREENWICH, CASE_MS);
        assert_eq!(never, Events::default());
    }

    #[test]
    fn the_curve_covers_the_night() {
        let ephemeris = case_ephemeris("0");
        let night = night(&ephemeris, GREENWICH, CASE_MS).unwrap();
        let Curve {
            span,
            fits,
            altitudes_rad,
        } = curve(&ephemeris, sirius(), GREENWICH, CASE_MS).unwrap();
        assert_eq!(Some(span), night.sun_down);
        assert!((fits.from_ms..fits.until_ms).contains(&CASE_MS));
        let pass = pass(&ephemeris, sirius(), GREENWICH, CASE_MS);
        let highest = altitudes_rad.iter().copied().fold(f64::MIN, f64::max);
        let top = altitude_and_west(&ephemeris, sirius(), GREENWICH, pass.transit_ms.unwrap());
        assert!((highest - top.unwrap()[ALTITUDE]).abs() < 0.01);
    }

    #[test]
    fn a_curve_is_worked_out_twice_a_day_at_most() {
        let ephemeris = case_ephemeris("0");
        for latitude_deg in [-35.0_f64, 0.0, 51.5, 69.6, 85.0] {
            let observer = Observer {
                latitude_rad: latitude_deg.to_radians(),
                longitude_east_rad: 0.3,
            };
            for sight in [sirius(), Sight::Body(Body::Moon), Sight::Body(Body::Sun)] {
                let mut known: Option<Curve> = None;
                let mut changes = 0;
                for hour in 0..96 {
                    let shown_ms = CASE_MS + hour * 3_600_000;
                    let inside = |span: Span| (span.from_ms..span.until_ms).contains(&shown_ms);
                    let now = curve(&ephemeris, sight, observer, shown_ms).unwrap();
                    assert!(inside(now.fits), "{latitude_deg} {sight:?} {hour} {now:?}");
                    if let Some(known) = known.filter(|known| inside(known.fits)) {
                        assert!((known.span.from_ms - now.span.from_ms).abs() < 2_000);
                    } else {
                        changes += 1;
                    }
                    known = Some(now);
                }
                assert!(changes <= 10, "{latitude_deg} {sight:?} {changes}");
            }
        }
    }

    #[test]
    fn highest_belongs_to_the_pass_that_is_up() {
        let ephemeris = case_ephemeris("0");
        let mut long_passes = 0;
        for latitude_deg in 60..70 {
            let observer = Observer {
                latitude_rad: f64::from(latitude_deg).to_radians(),
                ..GREENWICH
            };
            for step in 0..48 {
                let shown_ms = CASE_MS + step * 7_200_000;
                let pass = pass(&ephemeris, Sight::Body(Body::Moon), observer, shown_ms);
                long_passes += usize::from(pass.rise_ms.is_none() && pass.set_ms.is_some());
                if let (Some(transit_ms), Some(set_ms)) = (pass.transit_ms, pass.set_ms) {
                    assert!(transit_ms < set_ms, "{latitude_deg} {step} {pass:?}");
                }
            }
        }
        assert!(long_passes > 0);
    }

    #[test]
    fn midsummer_and_the_sun_get_a_day_around_noon() {
        let ephemeris = case_ephemeris("0");
        let antarctic = Observer {
            latitude_rad: -1.4,
            ..GREENWICH
        };
        for (body, observer) in [(Body::Moon, antarctic), (Body::Sun, GREENWICH)] {
            for hour in 0..24 {
                let shown_ms = CASE_MS + hour * 3_600_000;
                let sight = Sight::Body(body);
                let Curve { span, fits, .. } =
                    curve(&ephemeris, sight, observer, shown_ms).unwrap();
                assert_eq!(span, fits);
                assert_eq!(span.until_ms - span.from_ms, 86_400_000);
                assert!((span.from_ms - 60_000..=span.until_ms + 60_000).contains(&shown_ms));
                let noon_ms = span.from_ms + HALF_DAY_MS;
                let seen = altitude_and_west(&ephemeris, Sight::Body(Body::Sun), observer, noon_ms);
                assert!(seen.unwrap()[WEST].abs() < 1e-3);
            }
        }
    }

    const CASE_MS: i64 = 1_797_811_200_000;
    const GREENWICH: Observer = Observer {
        latitude_rad: 0.898_441_3,
        longitude_east_rad: 0.0,
    };

    struct EventRow {
        case: &'static str,
        observer: Observer,
        from_ms: i64,
        target: &'static str,
        event: &'static str,
        expected_ms: Option<i64>,
    }

    impl EventRow {
        fn sight(&self) -> Sight {
            match self.target {
                "sun" => Sight::Body(Body::Sun),
                "moon" => Sight::Body(Body::Moon),
                "jupiter" => Sight::Body(Body::Jupiter),
                "sirius" => sirius(),
                target => panic!("unknown target {target}"),
            }
        }
    }

    fn event_rows() -> Vec<EventRow> {
        include_str!("../tests/data/events.csv")
            .lines()
            .skip(1)
            .map(|line| {
                let cells: Vec<&str> = line.split(',').collect();
                EventRow {
                    case: cells[0],
                    observer: Observer {
                        latitude_rad: cells[1].parse::<f64>().unwrap().to_radians(),
                        longitude_east_rad: cells[2].parse::<f64>().unwrap().to_radians(),
                    },
                    from_ms: cells[3].parse().unwrap(),
                    target: cells[4],
                    event: cells[5],
                    expected_ms: (!cells[6].is_empty()).then(|| cells[6].parse().unwrap()),
                }
            })
            .collect()
    }

    #[test]
    fn events_match_astropy() {
        let rows = event_rows();
        assert_eq!(rows.len(), 75);
        let mut failures = Vec::new();
        let mut largest_ms = std::collections::BTreeMap::new();
        for row in &rows {
            let ephemeris = case_ephemeris(row.case);
            let sight = row.sight();
            let found = events(&ephemeris, sight, row.observer, row.from_ms);
            let dusk = |level_rad| {
                sun_crossing(
                    &ephemeris,
                    row.observer,
                    level_rad,
                    Crossing::Setting,
                    row.from_ms,
                )
            };
            let found_ms = match row.event {
                "rise" => found.rise_ms,
                "transit" => found.transit_ms,
                "set" => found.set_ms,
                "civil_dusk" => dusk((-6.0_f64).to_radians()),
                "nautical_dusk" => dusk((-12.0_f64).to_radians()),
                "astronomical_dusk" => dusk(ASTRONOMICAL_RAD),
                event => panic!("unknown event {event}"),
            };
            let matches = match (found_ms, row.expected_ms) {
                (Some(found_ms), Some(expected_ms)) => {
                    let difference_ms = found_ms - expected_ms;
                    let largest = largest_ms.entry((row.target, row.event)).or_insert(0);
                    if difference_ms.abs() > i64::abs(*largest) {
                        *largest = difference_ms;
                    }
                    difference_ms.abs() <= 10_000
                }
                (None, None) => true,
                _ => false,
            };
            if !matches {
                failures.push(format!(
                    "case {} {} {}: {found_ms:?}, expected {:?}",
                    row.case, row.target, row.event, row.expected_ms
                ));
            }
        }
        println!("{largest_ms:?}");
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn transit_is_upper_culmination() {
        let mut transits = 0;
        for row in event_rows() {
            if (row.target, row.event) != ("sirius", "transit") {
                continue;
            }
            let ephemeris = case_ephemeris(row.case);
            let altitude_rad = |unix_ms| {
                altitude_and_west(&ephemeris, sirius(), row.observer, unix_ms).unwrap()[0]
            };
            let transit_ms = events(&ephemeris, sirius(), row.observer, row.from_ms)
                .transit_ms
                .unwrap();
            assert!(altitude_rad(transit_ms) > altitude_rad(transit_ms + 43_082_045));
            transits += 1;
        }
        assert_eq!(transits, 5);
    }

    #[test]
    fn times_outside_the_range_have_no_events() {
        let ephemeris = case_ephemeris("0");
        let observer = event_rows()[0].observer;
        for from_ms in [i64::MIN, Utc::RANGE_UNIX_MS.end - 1, i64::MAX] {
            let found = events(&ephemeris, Sight::Body(Body::Sun), observer, from_ms);
            assert_eq!(found, Events::default());
        }
    }

    #[test]
    fn highest_matches_astropy_transits_above_the_horizon() {
        let mut transits = 0;
        for row in event_rows() {
            if row.event != "transit" {
                continue;
            }
            let ephemeris = case_ephemeris(row.case);
            let found_ms = highest(&ephemeris, row.sight(), row.observer, row.from_ms);
            if (row.case, row.target) == ("2", "sun") {
                assert_eq!(found_ms, None, "the December Sun at Tromso");
            } else {
                assert!(
                    near(found_ms, row.expected_ms.unwrap(), 10_000),
                    "case {} {}: {found_ms:?}, expected {:?}",
                    row.case,
                    row.target,
                    row.expected_ms
                );
            }
            transits += 1;
        }
        assert_eq!(transits, 20);
    }

    #[test]
    fn highest_is_none_for_a_star_that_never_rises() {
        let ephemeris = case_ephemeris("0");
        let EventRow {
            observer, from_ms, ..
        } = event_rows()[0];
        let found = events(&ephemeris, southern_star(), observer, from_ms);
        assert!(found.transit_ms.is_some(), "{found:?}");
        assert_eq!(
            highest(&ephemeris, southern_star(), observer, from_ms),
            None
        );
    }

    #[test]
    fn highest_uses_the_rise_level_of_the_sight() {
        let ephemeris = case_ephemeris("0");
        let from_ms = event_rows()[0].from_ms;
        for (sight, latitude_deg, is_up) in [
            (Sight::Body(Body::Sun), 67.23_f64, true),
            (southern_star(), 10.667, false),
        ] {
            let observer = Observer {
                latitude_rad: latitude_deg.to_radians(),
                longitude_east_rad: 0.0,
            };
            let transit_ms = events(&ephemeris, sight, observer, from_ms)
                .transit_ms
                .unwrap();
            let [altitude_rad, _] =
                altitude_and_west(&ephemeris, sight, observer, transit_ms).unwrap();
            assert!(
                (SUN_MOON_RISE_RAD..RISE_RAD).contains(&altitude_rad),
                "{} deg",
                altitude_rad.to_degrees()
            );
            assert_eq!(
                highest(&ephemeris, sight, observer, from_ms),
                is_up.then_some(transit_ms)
            );
        }
    }

    #[test]
    fn a_window_past_the_end_of_the_series_keeps_the_covered_events() {
        let ephemeris = case_ephemeris("0");
        let sun = Sight::Body(Body::Sun);
        let observer = event_rows()[0].observer;
        let end_ms = 1_798_243_200_000;
        let from_ms = end_ms - 39_600_000;
        assert!(altitude_and_west(&ephemeris, sun, observer, from_ms).is_some());
        for unix_ms in [end_ms, from_ms + WINDOW_MS] {
            assert_eq!(altitude_and_west(&ephemeris, sun, observer, unix_ms), None);
        }
        let found = events(&ephemeris, sun, observer, from_ms);
        let set_ms = found.set_ms.unwrap();
        assert!((from_ms..end_ms).contains(&set_ms), "{set_ms}");
        let [altitude_rad, _] = altitude_and_west(&ephemeris, sun, observer, set_ms).unwrap();
        assert!(
            (altitude_rad - SUN_MOON_RISE_RAD).to_degrees().abs() <= 0.01,
            "{} deg at sunset",
            altitude_rad.to_degrees()
        );
        assert_eq!((found.rise_ms, found.transit_ms), (None, None));
        assert_eq!(highest(&ephemeris, sun, observer, from_ms), None);
        let crossing =
            |crossing| sun_crossing(&ephemeris, observer, SUN_MOON_RISE_RAD, crossing, from_ms);
        assert!(near(crossing(Crossing::Setting), set_ms, 500));
        assert_eq!(crossing(Crossing::Rising), None);
        assert_eq!(events(&ephemeris, sun, observer, end_ms), Events::default());
    }
}
