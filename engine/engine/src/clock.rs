const RANGE: std::ops::Range<i64> = astro::Utc::RANGE_UNIX_MS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeState {
    pub unix_ms: i64,
    pub rate: f64,
    pub live: bool,
    pub at_limit: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    anchor_wall_ms: i64,
    anchor_sky_ms: i64,
    rate: f64,
    live: bool,
    at_limit: bool,
    last_wall_ms: i64,
    pending: Option<Pending>,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    base: Base,
    shift_ms: i64,
    rate: f64,
    live: bool,
}

#[derive(Clone, Copy, Debug)]
enum Base {
    Shown,
    At(i64),
    Wall,
}

impl Clock {
    pub(crate) fn new(wall_unix_ms: i64) -> Self {
        let mut clock = Self {
            anchor_wall_ms: wall_unix_ms,
            anchor_sky_ms: wall_unix_ms,
            rate: 1.0,
            live: true,
            at_limit: false,
            last_wall_ms: wall_unix_ms,
            pending: None,
        };
        clock.advance(wall_unix_ms);
        clock
    }

    fn pending(&mut self) -> &mut Pending {
        self.pending.get_or_insert(Pending {
            base: Base::Shown,
            shift_ms: 0,
            rate: self.rate,
            live: self.live,
        })
    }

    pub(crate) fn set_time(&mut self, unix_ms: i64) {
        let pending = self.pending();
        pending.base = Base::At(unix_ms);
        pending.shift_ms = 0;
        pending.live = false;
    }

    pub(crate) fn shift(&mut self, by_ms: i64) {
        let pending = self.pending();
        pending.shift_ms = pending.shift_ms.saturating_add(by_ms);
        pending.live = false;
    }

    pub(crate) fn set_rate(&mut self, rate: f64) {
        let pending = self.pending();
        pending.rate = rate;
        pending.live = pending.live && is_one(rate);
    }

    pub(crate) fn follow_wall(&mut self) {
        self.pending = Some(Pending {
            base: Base::Wall,
            shift_ms: 0,
            rate: 1.0,
            live: true,
        });
    }

    pub(crate) fn advance(&mut self, wall_unix_ms: i64) -> i64 {
        if let Some(pending) = self.pending.take() {
            let base_ms = match pending.base {
                Base::Shown => self.shown_at(wall_unix_ms),
                Base::At(unix_ms) => unix_ms,
                Base::Wall => wall_unix_ms,
            };
            self.anchor_wall_ms = wall_unix_ms;
            self.anchor_sky_ms = base_ms.saturating_add(pending.shift_ms);
            self.rate = pending.rate;
            self.live = pending.live;
            self.at_limit = false;
        }
        self.last_wall_ms = wall_unix_ms;
        let shown_ms = self.shown_at(wall_unix_ms);
        if RANGE.contains(&shown_ms) {
            return shown_ms;
        }
        let clamped_ms = shown_ms.clamp(RANGE.start, RANGE.end - 1);
        self.anchor_wall_ms = wall_unix_ms;
        self.anchor_sky_ms = clamped_ms;
        self.rate = 0.0;
        self.live = false;
        self.at_limit = true;
        clamped_ms
    }

    pub(crate) fn state(&self) -> TimeState {
        let mut clock = *self;
        let unix_ms = clock.advance(self.last_wall_ms);
        TimeState {
            unix_ms,
            rate: clock.rate,
            live: clock.live,
            at_limit: clock.at_limit,
        }
    }

    fn shown_at(&self, wall_unix_ms: i64) -> i64 {
        let elapsed_ms = wall_unix_ms.saturating_sub(self.anchor_wall_ms);
        if is_one(self.rate) {
            return self.anchor_sky_ms.saturating_add(elapsed_ms);
        }
        whole_ms(self.anchor_sky_ms as f64 + self.rate * elapsed_ms as f64)
    }
}

fn is_one(rate: f64) -> bool {
    rate.total_cmp(&1.0).is_eq()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the cast saturates, and advance clamps the result to the supported range"
)]
fn whole_ms(ms: f64) -> i64 {
    ms.round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALL_MS: i64 = 1_797_885_000_000;

    fn assert_state(clock: &Clock, unix_ms: i64, rate: f64, live: bool, at_limit: bool) {
        let state = clock.state();
        assert!(
            state.unix_ms == unix_ms
                && (state.rate - rate).abs() <= 1e-12
                && state.live == live
                && state.at_limit == at_limit,
            "{state:?}"
        );
    }

    #[test]
    fn live_clock_follows_the_wall() {
        let mut clock = Clock::new(WALL_MS);
        assert_eq!(clock.advance(WALL_MS + 60_000), WALL_MS + 60_000);
        assert_state(&clock, WALL_MS + 60_000, 1.0, true, false);
    }

    #[test]
    fn shift_keeps_running() {
        let mut clock = Clock::new(WALL_MS);
        clock.shift(3_600_000);
        assert_eq!(clock.advance(WALL_MS), WALL_MS + 3_600_000);
        assert_eq!(clock.advance(WALL_MS + 60_000), WALL_MS + 3_660_000);
        assert_state(&clock, WALL_MS + 3_660_000, 1.0, false, false);
    }

    #[test]
    fn pause_holds_the_time() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_rate(0.0);
        clock.advance(WALL_MS);
        assert_eq!(clock.advance(WALL_MS + 600_000), WALL_MS);
        assert_state(&clock, WALL_MS, 0.0, false, false);
    }

    #[test]
    fn rates_scale_and_reverse() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_rate(3600.0);
        clock.advance(WALL_MS);
        let fast_ms = clock.advance(WALL_MS + 1000);
        assert_eq!(fast_ms, WALL_MS + 3_600_000);
        clock.set_rate(-60.0);
        clock.advance(WALL_MS + 1000);
        assert_eq!(clock.advance(WALL_MS + 2000), fast_ms - 60_000);
        assert_state(&clock, fast_ms - 60_000, -60.0, false, false);
    }

    #[test]
    fn now_returns_to_the_wall() {
        let mut clock = Clock::new(WALL_MS);
        clock.shift(-86_400_000);
        clock.set_rate(0.0);
        let later_ms = WALL_MS + 30_000;
        clock.advance(later_ms);
        clock.follow_wall();
        assert_eq!(clock.advance(later_ms + 5000), later_ms + 5000);
        assert_state(&clock, later_ms + 5000, 1.0, true, false);
    }

    #[test]
    fn time_stops_at_the_supported_range() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_time(RANGE.end - 1000);
        clock.set_rate(3600.0);
        clock.advance(WALL_MS);
        assert_eq!(clock.advance(WALL_MS + 1000), RANGE.end - 1);
        assert_state(&clock, RANGE.end - 1, 0.0, false, true);
        assert_eq!(clock.advance(WALL_MS + 60_000), RANGE.end - 1);
        clock.set_time(RANGE.start - 5);
        assert_eq!(clock.advance(WALL_MS + 60_000), RANGE.start);
        assert_state(&clock, RANGE.start, 0.0, false, true);
        clock.set_time(WALL_MS);
        assert_state(&clock, WALL_MS, 0.0, false, false);
    }

    #[test]
    fn live_clock_is_no_longer_live_at_the_end_of_the_range() {
        let mut clock = Clock::new(RANGE.end - 1000);
        assert_state(&clock, RANGE.end - 1000, 1.0, true, false);
        assert_eq!(clock.advance(RANGE.end + 5000), RANGE.end - 1);
        assert_state(&clock, RANGE.end - 1, 0.0, false, true);
    }

    #[test]
    fn huge_shifts_saturate() {
        let mut clock = Clock::new(WALL_MS);
        clock.shift(i64::MAX);
        assert_eq!(clock.advance(WALL_MS), RANGE.end - 1);
        assert!(clock.state().at_limit);
        clock.shift(i64::MIN);
        assert_eq!(clock.advance(WALL_MS), RANGE.start);
        assert!(clock.state().at_limit);
    }

    #[test]
    fn rate_change_after_a_pause_starts_from_the_paused_time() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_rate(0.0);
        clock.advance(WALL_MS);
        clock.set_rate(3600.0);
        assert_eq!(clock.advance(WALL_MS + 600_000), WALL_MS);
        assert_eq!(clock.advance(WALL_MS + 601_000), WALL_MS + 3_600_000);
    }

    #[test]
    fn rate_change_while_live_does_not_jump() {
        let mut clock = Clock::new(WALL_MS);
        clock.advance(WALL_MS);
        clock.set_rate(3600.0);
        assert_eq!(clock.advance(WALL_MS + 5_000), WALL_MS + 5_000);
    }

    #[test]
    fn pause_holds_the_time_at_the_moment_it_is_applied() {
        let mut clock = Clock::new(WALL_MS);
        clock.advance(WALL_MS);
        clock.set_rate(0.0);
        assert_eq!(clock.advance(WALL_MS + 5_000), WALL_MS + 5_000);
        assert_eq!(clock.advance(WALL_MS + 65_000), WALL_MS + 5_000);
    }

    #[test]
    fn shift_after_idle_is_relative_to_now() {
        let mut clock = Clock::new(WALL_MS);
        clock.advance(WALL_MS);
        clock.shift(3_600_000);
        assert_eq!(clock.advance(WALL_MS + 10_000), WALL_MS + 3_610_000);
    }
}
