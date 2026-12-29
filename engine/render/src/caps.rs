use std::ops::Range;

use crate::{DrawList, view::projection_scale};

const REACH_DP: f32 = 9.0;
const REFRACTION_AND_ABERRATION_RAD: f32 = 0.0116;
const MAG_MARGIN: f32 = 1e-3;
const LEAST_DEPTH: f32 = 0.05;
const CURVE_SIDE: u32 = 256;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    pub direction: [f32; 3],
    pub reach_rad: f32,
    pub motion_rad_per_year: [f32; 3],
    pub mag: f32,
}

#[derive(Clone, Copy, Debug)]
struct Cap {
    centre: [f32; 3],
    sin_radius: f32,
    cos_radius: f32,
    fastest_rad_per_year: f32,
    brightest_mag: f32,
}

#[derive(Debug)]
pub(crate) struct Caps {
    caps: Vec<Cap>,
    on_screen: Vec<u32>,
    count: u32,
    chunk: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    view_from_icrs: [[f32; 3]; 3],
    zenith_view: [f32; 3],
    least: [f32; 2],
    most: [f32; 2],
    corner_z: f32,
    least_sin_altitude: f32,
    years: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn octahedral([x, y, z]: [f32; 3]) -> [f32; 2] {
    let size = x.abs() + y.abs() + z.abs();
    let (x, y) = (x / size, y / size);
    if z >= 0.0 {
        [x, y]
    } else {
        [(1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)]
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a coordinate is from -1 to 1 and 256 by 256 places fit in 16 bits"
)]
pub(crate) fn place_on_curve(direction: [f32; 3]) -> u16 {
    let [mut x, mut y] =
        octahedral(direction).map(|part| ((part + 1.0) * 0.5 * (CURVE_SIDE - 1) as f32) as u32);
    let mut place = 0;
    let mut side = CURVE_SIDE / 2;
    while side > 0 {
        let [right, top] = [x, y].map(|part| u32::from(part & side > 0));
        place = place * 4 + ((3 * right) ^ top);
        let turn = ((x ^ y) ^ (right * (CURVE_SIDE - 1))) * (1 - top);
        (x, y) = (x ^ turn, y ^ turn);
        side /= 2;
    }
    place as u16
}

impl Cap {
    fn around(chunk: &[Placed]) -> Self {
        let mut sum = [0.0; 3];
        for each in chunk {
            sum = [0, 1, 2].map(|axis| sum[axis] + each.direction[axis]);
        }
        let length = dot(sum, sum).sqrt().max(1e-6);
        let centre = sum.map(|part| part / length);
        let [mut widest, mut farthest, mut fastest] = [0.0_f32; 3];
        let mut brightest_mag = f32::INFINITY;
        for each in chunk {
            let apart = [0, 1, 2].map(|axis| each.direction[axis] - centre[axis]);
            let motion = each.motion_rad_per_year;
            farthest = farthest.max(dot(apart, apart));
            widest = widest.max(each.reach_rad);
            fastest = fastest.max(dot(motion, motion));
            brightest_mag = brightest_mag.min(each.mag);
        }
        let radius_rad = 2.0 * (0.5 * farthest.sqrt()).min(1.0).asin() + widest;
        Self {
            centre,
            sin_radius: radius_rad.sin(),
            cos_radius: radius_rad.cos(),
            fastest_rad_per_year: fastest.sqrt(),
            brightest_mag,
        }
    }
}

impl Caps {
    pub(crate) fn new(count: u32, chunk: u32, placed: impl Iterator<Item = Placed>) -> Self {
        let mut placed = placed.fuse();
        let mut each = Vec::with_capacity(chunk as usize);
        let caps = std::iter::from_fn(|| {
            each.clear();
            each.extend(placed.by_ref().take(chunk as usize));
            (!each.is_empty()).then(|| Cap::around(&each))
        })
        .collect();
        Self {
            caps,
            on_screen: Vec::new(),
            count,
            chunk,
        }
    }

    pub(crate) fn look(&mut self, screen: &Window, limit_mag: f32) {
        let caps = (0..).zip(&self.caps);
        let on_screen = caps.filter(|(_, cap)| screen.sees(cap, limit_mag));
        self.on_screen.clear();
        self.on_screen.extend(on_screen.map(|(index, _)| index));
    }

    pub(crate) fn seen(
        &self,
        strip: &Window,
        limit_mag: f32,
        widest_gap: u32,
    ) -> impl Iterator<Item = Range<u32>> {
        let first_of = |cap: u32| (cap * self.chunk).min(self.count);
        let is_seen = move |&index: &u32| {
            let cap = self.caps.get(index as usize);
            cap.is_some_and(|cap| strip.sees(cap, limit_mag))
        };
        let mut seen = self.on_screen.iter().copied().filter(is_seen).peekable();
        std::iter::from_fn(move || {
            let start = seen.next()?;
            let mut end = start + 1;
            while let Some(next) = seen.next_if(|&next| next - end <= widest_gap) {
                end = next + 1;
            }
            Some(first_of(start)..first_of(end))
        })
    }
}

fn corner_z([half_width, half_height]: [f32; 2]) -> f32 {
    let corner = half_width * half_width + half_height * half_height;
    (corner - 1.0) / (corner + 1.0)
}

impl Window {
    pub(crate) fn new(
        size_px: [u32; 2],
        rows: &Range<u32>,
        pixels_per_dp: f32,
        draw: &DrawList,
    ) -> Self {
        let camera = &draw.camera;
        let scale = projection_scale(size_px, camera.fov_rad);
        let reach = [0, 1].map(|axis| {
            2.0 * REACH_DP * pixels_per_dp / (size_px[axis].max(1) as f32 * scale[axis])
        });
        let half_size = [0, 1].map(|axis| 1.0 / scale[axis] + reach[axis]);
        let height_at = |row: u32| (1.0 - 2.0 * row as f32 / size_px[1].max(1) as f32) / scale[1];
        let [top, bottom] = [rows.start, rows.end].map(height_at);
        Self {
            view_from_icrs: camera.view_from_icrs,
            zenith_view: camera.zenith_view,
            least: [-half_size[0], bottom - reach[1]],
            most: [half_size[0], top + reach[1]],
            corner_z: corner_z(half_size),
            least_sin_altitude: draw.ground_level - 2.0 * reach[0].max(reach[1]),
            years: draw.star_motion.years.abs(),
        }
    }

    fn sees(&self, cap: &Cap, limit_mag: f32) -> bool {
        if cap.brightest_mag > limit_mag + MAG_MARGIN {
            return false;
        }
        let drift_rad = REFRACTION_AND_ABERRATION_RAD + cap.fastest_rad_per_year * self.years;
        let sin_radius = cap.sin_radius + cap.cos_radius * drift_rad;
        let cos_radius = cap.cos_radius - cap.sin_radius * drift_rad;
        if cos_radius < LEAST_DEPTH {
            return true;
        }
        let centre = self.view_from_icrs.map(|row| dot(row, cap.centre));
        let depth = cos_radius - centre[2];
        let is_ahead = depth >= LEAST_DEPTH;
        let is_beside = |axis: usize| {
            centre[axis] - sin_radius > self.most[axis] * depth
                || centre[axis] + sin_radius < self.least[axis] * depth
        };
        if is_ahead && (is_beside(0) || is_beside(1)) {
            return false;
        }
        let sin_altitude = dot(centre, self.zenith_view);
        let cos_altitude = (1.0 - sin_altitude * sin_altitude).max(0.0).sqrt();
        let highest = sin_altitude * cos_radius + cos_altitude * sin_radius;
        if highest < self.least_sin_altitude && sin_altitude < cos_radius {
            return false;
        }
        let aside = (1.0 - centre[2] * centre[2]).max(0.0).sqrt();
        is_ahead || centre[2] * cos_radius - aside * sin_radius <= self.corner_z
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT_MAG: f32 = 6.0;

    fn window(fov_rad: f32, ground_level: f32) -> Window {
        let half_size = projection_scale([1080, 2400], fov_rad).map(|side| 1.0 / side);
        Window {
            view_from_icrs: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            zenith_view: [0.0, 1.0, 0.0],
            least: half_size.map(|side| -side),
            most: half_size,
            corner_z: corner_z(half_size),
            least_sin_altitude: ground_level,
            years: 0.0,
        }
    }

    fn sphere(count: u16) -> Vec<Placed> {
        (0..count)
            .map(|index| {
                let z = 1.0 - (2.0 * f32::from(index) + 1.0) / f32::from(count);
                let (sin, cos) = (2.399_963 * f32::from(index)).sin_cos();
                let across = (1.0 - z * z).sqrt();
                Placed {
                    direction: [across * cos, across * sin, z],
                    reach_rad: 0.0,
                    motion_rad_per_year: [0.0; 3],
                    mag: f32::from(index % 10),
                }
            })
            .collect()
    }

    fn facing(direction: [f32; 3]) -> [[f32; 3]; 3] {
        let [x, y, z] = direction.map(|part| -part);
        let across = x.hypot(y);
        let right = [-y / across, x / across, 0.0];
        let up = [-z * right[1], z * right[0], x * right[1] - y * right[0]];
        [right, up, [x, y, z]]
    }

    fn is_on_screen(window: &Window, [x, y, z]: [f32; 3]) -> bool {
        let at = [x, y].map(|side| side / (1.0 - z));
        let is_within =
            |axis: usize| window.least[axis] <= at[axis] && at[axis] <= window.most[axis];
        z < 0.99 && is_within(0) && is_within(1)
    }

    #[test]
    fn every_object_on_the_screen_is_in_a_seen_range() {
        let mut placed = sphere(20_000);
        placed.sort_by_key(|each| place_on_curve(each.direction));
        let mut caps = Caps::new(20_000, 64, placed.iter().copied());
        for (fov_rad, most_share) in [(3.1, 1.0), (1.5, 0.75), (0.5, 0.12), (0.05, 0.02)] {
            let window = window(fov_rad, -2.0);
            caps.look(&window, 99.0);
            let seen: Vec<_> = caps.seen(&window, 99.0, 0).collect();
            assert!(seen.is_sorted_by(|a, b| a.end < b.start), "{seen:?}");
            let joined: Vec<_> = caps.seen(&window, 99.0, 2).collect();
            assert!(
                joined.is_sorted_by(|a, b| a.end + 128 < b.start),
                "{joined:?}"
            );
            assert!(seen.iter().all(|range| {
                let holds = |all: &Range<u32>| all.start <= range.start && range.end <= all.end;
                joined.iter().any(holds)
            }));
            let ends = |ranges: &[Range<u32>]| (ranges[0].start, ranges[ranges.len() - 1].end);
            assert_eq!(ends(&seen), ends(&joined));
            for (index, each) in (0..).zip(&placed) {
                assert!(
                    !is_on_screen(&window, each.direction)
                        || seen.iter().any(|range| range.contains(&index)),
                    "{index} at {fov_rad}"
                );
            }
            let sent: usize = seen.iter().map(ExactSizeIterator::len).sum();
            assert!(sent as f32 <= most_share * 20_000.0, "{sent} at {fov_rad}");
        }
    }

    #[test]
    fn a_strip_of_the_screen_sees_all_of_its_objects_and_few_others() {
        let mut placed = sphere(20_000);
        placed.sort_by_key(|each| place_on_curve(each.direction));
        let mut caps = Caps::new(20_000, 64, placed.iter().copied());
        for fov_rad in [3.1, 1.5, 0.5] {
            let whole = window(fov_rad, -2.0);
            let side = whole.most[1];
            caps.look(&whole, 99.0);
            let sent = |window: &Window| -> usize {
                let seen = caps.seen(window, 99.0, 0);
                seen.map(|range| range.len()).sum()
            };
            for [bottom, top] in [[0.8, 1.0], [-1.0, -0.7], [-0.1, 0.1]] {
                let strip = Window {
                    least: [whole.least[0], bottom * side],
                    most: [whole.most[0], top * side],
                    ..whole
                };
                let seen: Vec<_> = caps.seen(&strip, 99.0, 0).collect();
                for (index, each) in (0..).zip(&placed) {
                    assert!(
                        !is_on_screen(&strip, each.direction)
                            || seen.iter().any(|range| range.contains(&index)),
                        "{index} at {fov_rad} from {bottom} to {top}"
                    );
                }
                assert!(
                    sent(&strip) * 2 < sent(&whole),
                    "{fov_rad}: {bottom} to {top}"
                );
            }
        }
    }

    #[test]
    fn a_few_objects_all_over_the_sky_are_all_seen() {
        for fov_rad in [3.0, 0.5, 0.01] {
            for chunk in [2, 3, 8] {
                let placed = sphere(24);
                let mut caps = Caps::new(24, chunk, placed.iter().copied());
                let window = window(fov_rad, -2.0);
                for (index, each) in (0..).zip(&placed) {
                    let towards = Window {
                        view_from_icrs: facing(each.direction),
                        ..window
                    };
                    caps.look(&towards, 99.0);
                    assert!(
                        caps.seen(&towards, 99.0, 0)
                            .any(|range| range.contains(&index)),
                        "{index} of {chunk} at {fov_rad}"
                    );
                }
            }
        }
    }

    #[test]
    fn caps_too_faint_or_under_the_ground_are_skipped() {
        let below = |mag| Placed {
            direction: [0.0, -0.6, -0.8],
            reach_rad: 0.0,
            motion_rad_per_year: [0.0; 3],
            mag,
        };
        let count = |mag, ground_level| {
            let mut caps = Caps::new(1, 64, std::iter::once(below(mag)));
            let window = window(3.0, ground_level);
            caps.look(&window, LIMIT_MAG);
            caps.seen(&window, LIMIT_MAG, 0).count()
        };
        assert_eq!(
            [count(5.0, -2.0), count(7.0, -2.0), count(5.0, 0.0)],
            [1, 0, 0]
        );
    }

    #[test]
    fn a_fast_star_widens_its_cap() {
        let mover = Placed {
            direction: [0.6, 0.0, -0.8],
            reach_rad: 0.0,
            motion_rad_per_year: [-0.004, 0.0, -0.003],
            mag: 0.0,
        };
        let mut caps = Caps::new(1, 64, std::iter::once(mover));
        let mut sees = |years| {
            let window = Window {
                years,
                ..window(1.0, -2.0)
            };
            caps.look(&window, LIMIT_MAG);
            caps.seen(&window, LIMIT_MAG, 0).count()
        };
        assert_eq!([sees(0.0), sees(100.0)], [0, 1]);
    }
}
