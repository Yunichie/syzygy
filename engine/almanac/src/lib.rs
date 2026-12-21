#![forbid(unsafe_code)]

pub const WINDOW_MS: i64 = 95_040_000;
pub const STEP_MS: i64 = 600_000;
pub const PRECISION_MS: i64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crossing {
    Rising,
    Setting,
}

pub fn next_crossing(
    value: impl Fn(i64) -> Option<f64>,
    level: f64,
    crossing: Crossing,
    from_ms: i64,
    until_ms: i64,
) -> Option<i64> {
    let sign = match crossing {
        Crossing::Rising => 1.0,
        Crossing::Setting => -1.0,
    };
    let signed = |t: i64| value(t).map(|v| sign * (v - level));
    let mut t0 = from_ms;
    let mut d0 = signed(t0);
    while t0 < until_ms {
        let t1 = t0.saturating_add(STEP_MS).min(until_ms);
        let d1 = signed(t1);
        if let (Some(a), Some(b)) = (d0, d1)
            && a < 0.0
            && b >= 0.0
            && let Some(t) = bisect(&signed, t0, t1)
        {
            return Some(t);
        }
        t0 = t1;
        d0 = d1;
    }
    None
}

fn bisect(signed: &impl Fn(i64) -> Option<f64>, mut lo: i64, mut hi: i64) -> Option<i64> {
    while hi - lo > PRECISION_MS {
        let mid = lo + (hi - lo) / 2;
        if signed(mid)? >= 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;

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
}
