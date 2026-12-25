use crate::camera::smooth;

const GLIDE_MS: i64 = 1500;
const SIDEREAL_DAY_MS: i64 = 86_164_091;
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
    glide: Option<Glide>,
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    offset_ms: i64,
    from_wall_ms: i64,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    base: Base,
    shift_ms: i64,
    rate: f64,
    live: bool,
    animated: bool,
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
            glide: None,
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
            animated: false,
        })
    }

    pub(crate) fn set_time(&mut self, unix_ms: i64, animated: bool) {
        let pending = self.pending();
        pending.base = Base::At(unix_ms);
        pending.shift_ms = 0;
        pending.live = false;
        pending.animated = animated;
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

    pub(crate) fn follow_wall(&mut self, animated: bool) {
        self.pending = Some(Pending {
            base: Base::Wall,
            shift_ms: 0,
            rate: 1.0,
            live: true,
            animated,
        });
    }

    pub(crate) fn advance(&mut self, wall_unix_ms: i64) -> i64 {
        let shown_ms = self.shown_at(wall_unix_ms);
        if let Some(pending) = self.pending.take() {
            let base_ms = match pending.base {
                Base::Shown => self.heading_at(wall_unix_ms),
                Base::At(unix_ms) => unix_ms,
                Base::Wall => wall_unix_ms,
            };
            self.anchor_wall_ms = wall_unix_ms;
            self.anchor_sky_ms = base_ms.saturating_add(pending.shift_ms);
            self.rate = pending.rate;
            self.live = pending.live;
            self.at_limit = false;
            if !matches!(pending.base, Base::Shown) {
                self.glide = pending.animated.then(|| Glide {
                    offset_ms: (shown_ms - self.anchor_sky_ms.clamp(RANGE.start, RANGE.end - 1))
                        % SIDEREAL_DAY_MS,
                    from_wall_ms: wall_unix_ms,
                });
            }
        }
        self.last_wall_ms = wall_unix_ms;
        let heading_ms = self.heading_at(wall_unix_ms);
        if !RANGE.contains(&heading_ms) {
            self.anchor_wall_ms = wall_unix_ms;
            self.anchor_sky_ms = heading_ms.clamp(RANGE.start, RANGE.end - 1);
            self.rate = 0.0;
            self.live = false;
            self.at_limit = true;
        }
        self.glide = self.glide.filter(|glide| glide.left_ms(wall_unix_ms) != 0);
        self.shown_at(wall_unix_ms)
    }

    pub(crate) fn is_gliding(&self) -> bool {
        self.glide.is_some()
    }

    pub(crate) fn heading_ms(&self) -> i64 {
        let mut clock = *self;
        clock.advance(self.last_wall_ms);
        clock.heading_at(self.last_wall_ms)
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
        let left_ms = self.glide.map_or(0, |glide| glide.left_ms(wall_unix_ms));
        (self.heading_at(wall_unix_ms).saturating_add(left_ms)).clamp(RANGE.start, RANGE.end - 1)
    }

    fn heading_at(&self, wall_unix_ms: i64) -> i64 {
        let elapsed_ms = wall_unix_ms.saturating_sub(self.anchor_wall_ms);
        if is_one(self.rate) {
            return self.anchor_sky_ms.saturating_add(elapsed_ms);
        }
        whole_ms(self.anchor_sky_ms as f64 + self.rate * elapsed_ms as f64)
    }
}

impl Glide {
    fn left_ms(self, wall_unix_ms: i64) -> i64 {
        let elapsed_ms = wall_unix_ms.saturating_sub(self.from_wall_ms);
        if !(-GLIDE_MS..GLIDE_MS).contains(&elapsed_ms) {
            return 0;
        }
        let left = 1.0 - smooth(elapsed_ms as f64 / GLIDE_MS as f64);
        whole_ms(self.offset_ms as f64 * left)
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
        clock.follow_wall(false);
        assert_eq!(clock.advance(later_ms + 5000), later_ms + 5000);
        assert_state(&clock, later_ms + 5000, 1.0, true, false);
    }

    #[test]
    fn time_stops_at_the_supported_range() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_time(RANGE.end - 1000, false);
        clock.set_rate(3600.0);
        clock.advance(WALL_MS);
        assert_eq!(clock.advance(WALL_MS + 1000), RANGE.end - 1);
        assert_state(&clock, RANGE.end - 1, 0.0, false, true);
        assert_eq!(clock.advance(WALL_MS + 60_000), RANGE.end - 1);
        clock.set_time(RANGE.start - 5, false);
        assert_eq!(clock.advance(WALL_MS + 60_000), RANGE.start);
        assert_state(&clock, RANGE.start, 0.0, false, true);
        clock.set_time(WALL_MS, false);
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

    #[test]
    fn an_animated_jump_moves_there_and_keeps_running() {
        let mut clock = Clock::new(WALL_MS);
        let to_ms = WALL_MS + 36_000_000;
        clock.set_time(to_ms, true);
        assert_eq!(clock.advance(WALL_MS), WALL_MS);
        let middle_ms = clock.advance(WALL_MS + GLIDE_MS / 2);
        assert!(
            (middle_ms - (WALL_MS + to_ms) / 2).abs() < 1000,
            "{middle_ms}"
        );
        assert_eq!(clock.heading_ms(), to_ms + GLIDE_MS / 2);
        assert!(clock.is_gliding());
        assert_eq!(clock.advance(WALL_MS + GLIDE_MS), to_ms + GLIDE_MS);
        assert!(!clock.is_gliding());
    }

    #[test]
    fn a_far_jump_turns_the_sky_less_than_once() {
        for years in [-20, 20] {
            let mut clock = Clock::new(WALL_MS);
            let to_ms = WALL_MS + years * 31_557_600_000;
            clock.set_time(to_ms, true);
            let first_ms = clock.advance(WALL_MS);
            assert!((first_ms - to_ms).abs() < SIDEREAL_DAY_MS);
            assert_eq!((first_ms - WALL_MS) % SIDEREAL_DAY_MS, 0);
            assert_eq!(clock.advance(WALL_MS + GLIDE_MS), to_ms + GLIDE_MS);
        }
    }

    #[test]
    fn a_shift_during_an_animated_jump_counts_from_its_end() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_rate(0.0);
        let to_ms = WALL_MS + 36_000_000;
        clock.set_time(to_ms, true);
        clock.advance(WALL_MS);
        let shown_ms = clock.advance(WALL_MS + GLIDE_MS / 2);
        clock.shift(1000);
        assert_eq!(clock.advance(WALL_MS + GLIDE_MS / 2), shown_ms + 1000);
        assert_eq!(clock.advance(WALL_MS + GLIDE_MS), to_ms + 1000);
    }

    #[test]
    fn a_frame_timed_slightly_early_does_not_end_an_animated_jump() {
        let mut clock = Clock::new(WALL_MS);
        clock.set_time(WALL_MS + 36_000_000, true);
        assert_eq!(clock.advance(WALL_MS), WALL_MS);
        let shown_ms = clock.advance(WALL_MS - 2);
        assert!((shown_ms - WALL_MS).abs() < 1000, "{shown_ms}");
        assert!(clock.is_gliding());
    }

    #[test]
    fn a_new_speed_does_not_stop_an_animated_jump() {
        let mut clock = Clock::new(WALL_MS);
        let to_ms = WALL_MS + 36_000_000;
        clock.set_time(to_ms, true);
        clock.advance(WALL_MS);
        clock.set_rate(0.0);
        clock.advance(WALL_MS);
        assert!(clock.is_gliding());
        assert_eq!(clock.advance(WALL_MS + GLIDE_MS), to_ms);
    }

    #[test]
    fn an_animated_return_to_now_lands_on_the_wall() {
        let mut clock = Clock::new(WALL_MS);
        clock.shift(-36_000_000);
        clock.advance(WALL_MS);
        clock.follow_wall(true);
        assert_eq!(clock.advance(WALL_MS), WALL_MS - 36_000_000);
        assert_state(&clock, WALL_MS - 36_000_000, 1.0, true, false);
        assert_eq!(clock.advance(WALL_MS + GLIDE_MS), WALL_MS + GLIDE_MS);
    }

    #[test]
    fn an_animated_jump_stays_in_the_supported_range() {
        let mut clock = Clock::new(RANGE.end - 1000);
        clock.set_time(i64::MAX, true);
        for step in 0..=20 {
            let shown_ms = clock.advance(RANGE.end - 1000 + step * GLIDE_MS / 10);
            assert!(RANGE.contains(&shown_ms), "{shown_ms}");
        }
        assert_state(&clock, RANGE.end - 1, 0.0, false, true);
    }
}
