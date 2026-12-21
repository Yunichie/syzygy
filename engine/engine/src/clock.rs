use crate::Command;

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
        };
        clock.advance(wall_unix_ms);
        clock
    }

    pub(crate) fn handle(&mut self, command: Command) {
        let shown_ms = self.shown_at(self.last_wall_ms);
        let (anchor_sky_ms, rate, live) = match command {
            Command::SetTime { unix_ms } => (unix_ms, self.rate, false),
            Command::ShiftTime { by_ms } => (shown_ms.saturating_add(by_ms), self.rate, false),
            Command::SetRate { rate } => (shown_ms, rate, self.live && is_one(rate)),
            Command::Now => (self.last_wall_ms, 1.0, true),
            _ => return,
        };
        self.live = live;
        self.anchor_wall_ms = self.last_wall_ms;
        self.anchor_sky_ms = anchor_sky_ms;
        self.rate = rate;
        self.at_limit = false;
        self.advance(self.last_wall_ms);
    }

    pub(crate) fn advance(&mut self, wall_unix_ms: i64) -> i64 {
        self.last_wall_ms = wall_unix_ms;
        let shown_ms = self.shown_at(wall_unix_ms);
        if RANGE.contains(&shown_ms) {
            return shown_ms;
        }
        let clamped_ms = shown_ms.clamp(RANGE.start, RANGE.end - 1);
        self.anchor_wall_ms = wall_unix_ms;
        self.anchor_sky_ms = clamped_ms;
        self.rate = 0.0;
        self.at_limit = true;
        clamped_ms
    }

    pub(crate) fn state(&self) -> TimeState {
        TimeState {
            unix_ms: self.shown_at(self.last_wall_ms),
            rate: self.rate,
            live: self.live,
            at_limit: self.at_limit,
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
        clock.handle(Command::ShiftTime { by_ms: 3_600_000 });
        assert_eq!(clock.advance(WALL_MS), WALL_MS + 3_600_000);
        assert_eq!(clock.advance(WALL_MS + 60_000), WALL_MS + 3_660_000);
        assert_state(&clock, WALL_MS + 3_660_000, 1.0, false, false);
    }

    #[test]
    fn pause_holds_the_time() {
        let mut clock = Clock::new(WALL_MS);
        clock.handle(Command::SetRate { rate: 0.0 });
        assert_eq!(clock.advance(WALL_MS + 600_000), WALL_MS);
        assert_state(&clock, WALL_MS, 0.0, false, false);
    }

    #[test]
    fn rates_scale_and_reverse() {
        let mut clock = Clock::new(WALL_MS);
        clock.handle(Command::SetRate { rate: 3600.0 });
        let fast_ms = clock.advance(WALL_MS + 1000);
        assert_eq!(fast_ms, WALL_MS + 3_600_000);
        clock.handle(Command::SetRate { rate: -60.0 });
        assert_eq!(clock.advance(WALL_MS + 2000), fast_ms - 60_000);
        assert_state(&clock, fast_ms - 60_000, -60.0, false, false);
    }

    #[test]
    fn now_returns_to_the_wall() {
        let mut clock = Clock::new(WALL_MS);
        clock.handle(Command::ShiftTime { by_ms: -86_400_000 });
        clock.handle(Command::SetRate { rate: 0.0 });
        let later_ms = WALL_MS + 30_000;
        clock.advance(later_ms);
        clock.handle(Command::Now);
        assert_eq!(clock.advance(later_ms + 5000), later_ms + 5000);
        assert_state(&clock, later_ms + 5000, 1.0, true, false);
    }

    #[test]
    fn time_stops_at_the_supported_range() {
        let mut clock = Clock::new(WALL_MS);
        clock.handle(Command::SetTime {
            unix_ms: RANGE.end - 1000,
        });
        clock.handle(Command::SetRate { rate: 3600.0 });
        assert_eq!(clock.advance(WALL_MS + 1000), RANGE.end - 1);
        assert_state(&clock, RANGE.end - 1, 0.0, false, true);
        assert_eq!(clock.advance(WALL_MS + 60_000), RANGE.end - 1);
        clock.handle(Command::SetTime {
            unix_ms: RANGE.start - 5,
        });
        assert_eq!(clock.advance(WALL_MS + 60_000), RANGE.start);
        assert_state(&clock, RANGE.start, 0.0, false, true);
        clock.handle(Command::SetTime { unix_ms: WALL_MS });
        assert_state(&clock, WALL_MS, 0.0, false, false);
    }

    #[test]
    fn huge_shifts_saturate() {
        let mut clock = Clock::new(WALL_MS);
        clock.handle(Command::ShiftTime { by_ms: i64::MAX });
        assert_eq!(clock.advance(WALL_MS), RANGE.end - 1);
        assert!(clock.state().at_limit);
        clock.handle(Command::ShiftTime { by_ms: i64::MIN });
        assert_eq!(clock.advance(WALL_MS), RANGE.start);
        assert!(clock.state().at_limit);
    }
}
